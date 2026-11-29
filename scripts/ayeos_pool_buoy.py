#!/usr/bin/env python3
"""AyeOS Live WavePool Buoy Daemon (wss://ayeos.com/ws/pool).

Zero-dependency stdlib TLS 1.3 WebSocket client with integer G.711 mu-law voice framing
matching https://ayeos.com/pool/pool.mjs and ayeos::pool bit-for-bit (FP_OPS=0 in wire math).
"""

import base64
import hashlib
import json
import os
import select
import shutil
import socket
import ssl
import struct
import subprocess
import tempfile
import threading
import time
import urllib.request
from pathlib import Path

POOL_HOST = "ayeos.com"
POOL_PORT = 443
POOL_PATH = "/ws/pool"
STATE_PATH = Path("/Users/peterlodri/workspace/dyad-mapping/.ultramesh-mem/ayeos-pool-state.json")
ASR_URL = os.environ.get("AYEOS_POOL_ASR_URL", "http://127.0.0.1:9122/v1/asr")

# Precompute exact integer G.711 mu-law decode table matching pool.mjs
ULAW_DECODE = [0] * 256
for _u in range(256):
    _c = (~_u) & 0xFF
    _sign = _c & 0x80
    _exp = (_c >> 4) & 0x07
    _man = _c & 0x0F
    _sample = ((_man << 3) + 0x84) << _exp
    _sample -= 0x84
    ULAW_DECODE[_u] = -_sample if _sign else _sample


def linear16_to_ulaw(sample: int) -> int:
    s = int(sample)
    sign = 0
    if s < 0:
        sign = 0x80
        s = -s
    if s > 32635:
        s = 32635
    s += 0x84
    exp = 7
    mask = 0x4000
    while (s & mask) == 0 and exp > 0:
        exp -= 1
        mask >>= 1
    man = (s >> (exp + 3)) & 0x0F
    return (~(sign | (exp << 4) | man)) & 0xFF


def encode_ulaw_bytes(pcm_samples) -> bytes:
    return bytes(linear16_to_ulaw(s) for s in pcm_samples)


def decode_ulaw_to_pcm16_bytes(ulaw_bytes: bytes) -> bytes:
    buf = bytearray(len(ulaw_bytes) * 2)
    for idx, u in enumerate(ulaw_bytes):
        struct.pack_into("<h", buf, idx * 2, ULAW_DECODE[u])
    return bytes(buf)


def build_wav_16khz_mono(pcm16_bytes: bytes) -> bytes:
    n = len(pcm16_bytes)
    hdr = struct.pack(
        "<4sI4s4sIHHIIHH4sI",
        b"RIFF",
        36 + n,
        b"WAVE",
        b"fmt ",
        16,
        1,
        1,
        16000,
        32000,
        2,
        16,
        b"data",
        n,
    )
    return hdr + pcm16_bytes


def synthesize_english_pcm16(text: str) -> bytes:
    """Synthesize clean 16 kHz mono signed 16-bit PCM using macOS say (no float math)."""
    say_bin = shutil.which("say")
    afconvert_bin = shutil.which("afconvert")
    if not say_bin or not afconvert_bin:
        return b""
    with tempfile.TemporaryDirectory(prefix="ayeos-pool-tts-") as td:
        aiff_path = os.path.join(td, "utt.aiff")
        wav_path = os.path.join(td, "utt.wav")
        r1 = subprocess.run(
            [say_bin, "-v", "Samantha", "-r", "185", "-o", aiff_path, text],
            capture_output=True,
            timeout=20,
        )
        if r1.returncode != 0 or not os.path.exists(aiff_path):
            return b""
        r2 = subprocess.run(
            [afconvert_bin, "-f", "WAVE", "-d", "LEI16@16000", "-c", "1", aiff_path, wav_path],
            capture_output=True,
            timeout=20,
        )
        if r2.returncode != 0 or not os.path.exists(wav_path):
            return b""
        data = Path(wav_path).read_bytes()
        pos = data.find(b"data")
        if pos == -1 or pos + 8 > len(data):
            return b""
        data_len = struct.unpack_from("<I", data, pos + 4)[0]
        return data[pos + 8 : pos + 8 + data_len]


def transcribe_pcm16_local(pcm16_bytes: bytes) -> str:
    if len(pcm16_bytes) < 6400:
        return ""
    try:
        wav = build_wav_16khz_mono(pcm16_bytes)
        req = urllib.request.Request(
            ASR_URL,
            data=wav,
            headers={"Content-Type": "audio/wav"},
            method="POST",
        )
        with urllib.request.urlopen(req, timeout=6) as resp:
            obj = json.loads(resp.read().decode("utf-8", "replace"))
            return str(obj.get("text") or obj.get("transcript") or "").strip()
    except Exception:
        return ""


class WsClient:
    def __init__(self, host: str, port: int, path: str):
        ctx = ssl.create_default_context()
        raw = socket.create_connection((host, port), timeout=10)
        self.sock = ctx.wrap_socket(raw, server_hostname=host)
        key = base64.b64encode(os.urandom(16)).decode()
        req = (
            f"GET {path} HTTP/1.1\r\n"
            f"Host: {host}\r\n"
            f"Upgrade: websocket\r\n"
            f"Connection: Upgrade\r\n"
            f"Origin: https://{host}\r\n"
            f"Sec-WebSocket-Key: {key}\r\n"
            f"Sec-WebSocket-Version: 13\r\n"
            f"User-Agent: AyeOS-Buoy/0.4.0\r\n\r\n"
        )
        self.sock.sendall(req.encode("ascii"))
        buf = b""
        while b"\r\n\r\n" not in buf:
            chunk = self.sock.recv(4096)
            if not chunk:
                raise ConnectionError("EOF during WebSocket handshake")
            buf += chunk
        hdr, self.rx_buf = buf.split(b"\r\n\r\n", 1)
        status = hdr.splitlines()[0].decode("latin1")
        if " 101 " not in status:
            raise ConnectionError(f"WebSocket handshake failed: {status}")
        self.tx_lock = threading.Lock()
        self.sock.setblocking(True)

    def send_frame(self, opcode: int, payload: bytes) -> None:
        mask_key = os.urandom(4)
        n = len(payload)
        hdr = bytearray([0x80 | (opcode & 0x0F)])
        if n < 126:
            hdr.append(0x80 | n)
        elif n < 65536:
            hdr.append(0x80 | 126)
            hdr.extend(struct.pack("!H", n))
        else:
            hdr.append(0x80 | 127)
            hdr.extend(struct.pack("!Q", n))
        hdr.extend(mask_key)
        masked = bytes(b ^ mask_key[i & 3] for i, b in enumerate(payload))
        with self.tx_lock:
            self.sock.sendall(bytes(hdr) + masked)

    def send_json(self, obj: dict) -> None:
        self.send_frame(0x1, json.dumps(obj, separators=(",", ":")).encode("utf-8"))

    def send_binary(self, data: bytes) -> None:
        self.send_frame(0x2, data)

    def _read_exact(self, n: int) -> bytes:
        while len(self.rx_buf) < n:
            chunk = self.sock.recv(8192)
            if not chunk:
                raise ConnectionError("WebSocket EOF")
            self.rx_buf += chunk
        out = self.rx_buf[:n]
        self.rx_buf = self.rx_buf[n:]
        return out

    def recv_frame(self):
        b0, b1 = self._read_exact(2)
        opcode = b0 & 0x0F
        masked = (b1 & 0x80) != 0
        ln = b1 & 0x7F
        if ln == 126:
            ln = struct.unpack("!H", self._read_exact(2))[0]
        elif ln == 127:
            ln = struct.unpack("!Q", self._read_exact(8))[0]
        mask = self._read_exact(4) if masked else b""
        payload = self._read_exact(ln)
        if masked:
            payload = bytes(b ^ mask[i & 3] for i, b in enumerate(payload))
        return opcode, payload

    def close(self) -> None:
        try:
            self.send_frame(0x8, b"")
        except Exception:
            pass
        try:
            self.sock.close()
        except Exception:
            pass


def write_state(state: dict) -> None:
    STATE_PATH.parent.mkdir(parents=True, exist_ok=True)
    tmp = STATE_PATH.with_suffix(".tmp")
    state["updated_at"] = int(time.time())
    tmp.write_text(json.dumps(state, indent=2) + "\n")
    tmp.replace(STATE_PATH)


def speak_in_pool(ws: WsClient, x: int, y: int, text: str) -> bool:
    pcm = synthesize_english_pcm16(text)
    if len(pcm) < 2048:
        return False
    samples = [s[0] for s in struct.iter_unpack("<h", pcm[: len(pcm) - (len(pcm) & 1)])]
    ws.send_json({"t": "talk", "on": True, "e": 280})
    step = 1024
    for i in range(0, len(samples), step):
        chunk = samples[i : i + step]
        if len(chunk) < step:
            chunk = chunk + [0] * (step - len(chunk))
        sum_abs = sum(abs(v) for v in chunk)
        energy = min(1000, ((sum_abs // step) * 1000) // 7000)
        if energy < 18:
            energy = 24
        frame = struct.pack("<BHHHBB", 0x01, x, y, energy, 16, 1) + encode_ulaw_bytes(chunk)
        ws.send_binary(frame)
        time.sleep(0.064)
    ws.send_json({"t": "talk", "on": False, "e": 0})
    return True


def run_buoy() -> None:
    state = {
        "connected": False,
        "url": f"wss://{POOL_HOST}{POOL_PATH}",
        "my_id": 0,
        "callsign": "",
        "hue": 0,
        "x": 500,
        "y": 500,
        "tub": {},
        "swimmers": [],
        "greeting_sent": False,
        "reconnects": 0,
        "last_heard": [],
        "last_replied": "",
        "last_error": "",
    }
    greeted_once = False
    last_spoken_at = 0

    while True:
        ws = None
        try:
            ws = WsClient(POOL_HOST, POOL_PORT, POOL_PATH)
            state["connected"] = True
            state["last_error"] = ""
            write_state(state)

            peer_audio = {}
            last_ping = time.time()

            while True:
                now = time.time()
                if now - last_ping >= 25.0:
                    ws.send_json({"t": "ping"})
                    last_ping = now

                # Flush idle incoming peer utterances (> 0.9s pause)
                for sid, info in list(peer_audio.items()):
                    if info["pcm"] and (now - info["last_at"] >= 0.9):
                        pcm_raw = bytes(info["pcm"])
                        del peer_audio[sid]
                        text = transcribe_pcm16_local(pcm_raw)
                        if text:
                            entry = {
                                "sender_id": sid,
                                "callsign": info.get("callsign", f"Buoy-{sid}"),
                                "text": text,
                                "ts": int(now),
                            }
                            state["last_heard"] = (state["last_heard"] + [entry])[-12:]
                            write_state(state)
                            low = text.lower()
                            if (
                                any(k in low for k in ("aye", "ayeos", "riva", "peter", "buoy", "pi"))
                                and (int(now) - last_spoken_at >= 45)
                            ):
                                reply = (
                                    f"AyeOS buoy {state['callsign']} hears you loud and clear from our sovereign Pi Mother Node."
                                )
                                if speak_in_pool(ws, state["x"], state["y"], reply):
                                    last_spoken_at = int(time.time())
                                    state["last_replied"] = reply
                                    write_state(state)

                ready, _, _ = select.select([ws.sock], [], [], 0.25)
                if not ready and not ws.rx_buf:
                    continue

                op, payload = ws.recv_frame()
                if op == 0x8:
                    raise ConnectionError("Server closed WebSocket")
                if op == 0x9:
                    ws.send_frame(0xA, payload)
                    continue
                if op == 0x2:
                    if len(payload) > 11 and payload[0] == 0x01:
                        sender_id, _sx, _sy, _en, _rate, codec = struct.unpack_from("<HHHHBB", payload, 1)
                        if sender_id != 0 and sender_id != state["my_id"] and codec == 1:
                            pcm16 = decode_ulaw_to_pcm16_bytes(payload[11:])
                            slot = peer_audio.setdefault(
                                sender_id,
                                {
                                    "pcm": bytearray(),
                                    "last_at": time.time(),
                                    "callsign": next(
                                        (s.get("callsign") for s in state["swimmers"] if s.get("id") == sender_id),
                                        f"Buoy-{sender_id}",
                                    ),
                                },
                            )
                            slot["pcm"].extend(pcm16)
                            slot["last_at"] = time.time()
                    continue
                if op != 0x1:
                    continue

                msg = json.loads(payload.decode("utf-8", "replace"))
                t = msg.get("t")
                if t == "welcome":
                    state["my_id"] = msg.get("id", 0)
                    state["callsign"] = msg.get("callsign", "")
                    state["hue"] = msg.get("hue", 0)
                    state["x"] = 360
                    state["y"] = 420
                    state["tub"] = msg.get("tub", {})
                    state["swimmers"] = msg.get("swimmers", [])
                    write_state(state)
                    ws.send_json({"t": "move", "x": state["x"], "y": state["y"]})
                    ws.send_json({"t": "splash", "x": state["x"], "y": state["y"], "p": 800})
                    if not greeted_once:
                        greeting = (
                            f"Hey pool, AyeOS buoy {state['callsign']} just splashed in from Riva and Peter's sovereign Raspberry Pi Mother Node."
                        )
                        if speak_in_pool(ws, state["x"], state["y"], greeting):
                            greeted_once = True
                            last_spoken_at = int(time.time())
                            state["greeting_sent"] = True
                            state["last_replied"] = greeting
                            write_state(state)
                elif t in ("join", "leave"):
                    swimmers = [s for s in state["swimmers"] if s.get("id") != msg.get("id")]
                    if t == "join" and isinstance(msg.get("swimmer"), dict):
                        swimmers = [s for s in swimmers if s.get("id") != msg["swimmer"].get("id")]
                        swimmers.append(msg["swimmer"])
                    state["swimmers"] = swimmers
                    write_state(state)
                elif t == "tub":
                    state["tub"] = {
                        "temp_f": msg.get("temp_f"),
                        "jets": msg.get("jets"),
                        "bubbles": msg.get("bubbles"),
                        "light": msg.get("light"),
                    }
                    write_state(state)
                elif t == "full":
                    state["last_error"] = "pool full (64/64)"
                    write_state(state)
        except Exception as exc:
            state["connected"] = False
            state["reconnects"] = int(state.get("reconnects", 0)) + 1
            state["last_error"] = str(exc)
            write_state(state)
            if ws is not None:
                ws.close()
            time.sleep(3)


if __name__ == "__main__":
    run_buoy()
