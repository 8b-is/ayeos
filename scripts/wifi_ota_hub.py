#!/usr/bin/env python3
"""
ayeOS v5.5.0 — Iceland (.is) Ed25519 Signature-Verified OTA Updater, USB Auto-Installer & Wi-Fi OTA Hub
- Queries ONLY our sovereign Iceland (.is) servers over HTTPS for version checks & OS manifests:
  1. https://g8t.is/g8t/ota/blu-g75/manifest.json
  2. https://aye.is/g8t/ota/blu-g75/manifest.json
  3. https://8b.is/g8t/ota/blu-g75/manifest.json
- Enforces the 4-gate check before staging or installing any update:
  1. Pinned Ed25519 cryptographic signature verification over canonical
     (domain_tag, attestor, device_slug, version, seq, image_sha256_hex)
  2. Strict monotonic `seq` anti-rollback floor persisted in a 0600 state file
  3. Full binary payload size, SHA-256, and BLAKE2s verification
  4. Strict HTTPS-only image downloads (rejects plaintext http:// unless --allow-insecure-lan-http)
- Binds HTTP server to 127.0.0.1:8788 by default (explicit --bind 0.0.0.0 opt-in for LAN OTA).
Zero floating-point arithmetic.
"""
import argparse
import base64
import fcntl
import glob
import hashlib
import http.server
import ipaddress
import json
import os
import shutil
import socket
import stat
import struct
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse
import urllib.request

BOOT_DIR = os.path.abspath(
    os.path.join(os.path.dirname(__file__), "../hardware/blu_g75_g1170/boot_b")
)
IMG_PATH = os.path.join(BOOT_DIR, "ayeos_boot_b_gz.img")
MANIFEST_PATH = os.path.join(BOOT_DIR, "manifest.json")

DOMAIN_TAG = "G8T_IS_AYE_ONLY_SOVEREIGN_GATE_V1"
TRUSTED_ATTESTOR = "aye-sovereign-founder"
SOVEREIGN_OTA_HOSTS = frozenset({"g8t.is", "aye.is", "8b.is"})

# Production Ed25519 release verifying key (64 hex chars / 32 raw bytes).
# Fail-closed when unset: must be pinned at release ceremony or passed via
# --pubkey-hex / --pubkey-file / AYEOS_OTA_PUBKEY_HEX / AYEOS_OTA_PUBKEY_FILE.
PINNED_ED25519_PUBKEY_HEX = ""
_ED25519_SPKI_PREFIX = bytes.fromhex("302a300506032b6570032100")

# Strictly pinned to our sovereign Iceland (.is) domains on the i1-dns mesh
UPSTREAM_MANIFEST_URLS = [
    "https://g8t.is/g8t/ota/blu-g75/manifest.json",
    "https://aye.is/g8t/ota/blu-g75/manifest.json",
    "https://8b.is/g8t/ota/blu-g75/manifest.json",
]


def is_allowed_ota_image_url(url: str, allow_insecure_lan_http: bool = False) -> bool:
    """Enforce HTTPS on pinned sovereign hosts by default.
    Rejects all plaintext http:// URLs unless allow_insecure_lan_http=True AND host is a private/loopback IP.
    """
    if not isinstance(url, str) or not url:
        return False
    parsed = urllib.parse.urlsplit(url)
    if parsed.username is not None or parsed.password is not None:
        return False
    if not parsed.path.startswith("/"):
        return False
    if parsed.scheme == "https":
        return parsed.hostname in SOVEREIGN_OTA_HOSTS and parsed.port in (None, 443)
    if parsed.scheme == "http" and allow_insecure_lan_http:
        host = parsed.hostname or ""
        try:
            addr = ipaddress.ip_address(host)
        except ValueError:
            return False
        return bool(addr.is_private or addr.is_loopback)
    return False


def _parse_ed25519_pubkey_text(raw_text: str) -> bytes:
    text = raw_text.strip()
    if not text:
        raise RuntimeError(
            "Pinned Ed25519 public key is missing — refusing unauthenticated OTA"
        )
    if "BEGIN PUBLIC KEY" in text:
        b64_lines = [
            ln.strip()
            for ln in text.splitlines()
            if ln.strip() and not ln.strip().startswith("-----")
        ]
        der = base64.b64decode("".join(b64_lines))
        if len(der) != 44 or not der.startswith(_ED25519_SPKI_PREFIX):
            raise RuntimeError("Invalid Ed25519 SPKI PEM public key")
        pk = der[len(_ED25519_SPKI_PREFIX) :]
    else:
        if len(text) != 64:
            raise RuntimeError("Ed25519 public key hex must be exactly 64 hex chars (32 bytes)")
        try:
            pk = bytes.fromhex(text)
        except ValueError as exc:
            raise RuntimeError("Invalid hex in Ed25519 public key") from exc
    if len(pk) != 32 or pk == (b"\x00" * 32):
        raise RuntimeError("Invalid or all-zero Ed25519 public key")
    return pk


def load_pinned_pubkey_bytes(pubkey_hex: str = None, pubkey_file: str = None) -> bytes:
    if pubkey_hex:
        return _parse_ed25519_pubkey_text(pubkey_hex)
    if pubkey_file:
        with open(pubkey_file, "r", encoding="utf-8") as fh:
            return _parse_ed25519_pubkey_text(fh.read())
    env_hex = os.environ.get("AYEOS_OTA_PUBKEY_HEX", "").strip()
    if env_hex:
        return _parse_ed25519_pubkey_text(env_hex)
    env_file = os.environ.get("AYEOS_OTA_PUBKEY_FILE", "").strip()
    if env_file:
        with open(env_file, "r", encoding="utf-8") as fh:
            return _parse_ed25519_pubkey_text(fh.read())
    return _parse_ed25519_pubkey_text(PINNED_ED25519_PUBKEY_HEX)


def canonical_ota_payload(manifest: dict) -> bytes:
    if not isinstance(manifest, dict):
        raise RuntimeError("INVALID_MANIFEST_TYPE")
    if manifest.get("domain_tag") != DOMAIN_TAG:
        raise RuntimeError("INVALID_DOMAIN_TAG")
    if manifest.get("attested_by_aye") != TRUSTED_ATTESTOR:
        raise RuntimeError("UNTRUSTED_ATTESTOR")
    device_slug = manifest.get("device_slug")
    if (
        not isinstance(device_slug, str)
        or not device_slug
        or any(ch in device_slug for ch in ":\n\r\x00")
    ):
        raise RuntimeError("INVALID_DEVICE_SLUG")
    version = manifest.get("version")
    if (
        not isinstance(version, str)
        or not version
        or any(ch in version for ch in ":\n\r\x00")
    ):
        raise RuntimeError("INVALID_VERSION")
    seq = manifest.get("seq")
    if not isinstance(seq, int) or isinstance(seq, bool) or seq < 1:
        raise RuntimeError("INVALID_MONOTONIC_SEQ")
    sha256_hex = manifest.get("image_sha256_hex")
    if not isinstance(sha256_hex, str) or len(sha256_hex) != 64:
        raise RuntimeError("INVALID_SHA256_HEX")
    try:
        bytes.fromhex(sha256_hex)
    except ValueError as exc:
        raise RuntimeError("INVALID_SHA256_HEX") from exc
    return (
        f"{DOMAIN_TAG}:{TRUSTED_ATTESTOR}:{device_slug}:{version}:{seq}:{sha256_hex.lower()}"
    ).encode("ascii")


def verify_ed25519_signature(pubkey_bytes: bytes, message: bytes, signature_bytes: bytes) -> None:
    if not isinstance(pubkey_bytes, (bytes, bytearray)) or len(pubkey_bytes) != 32:
        raise RuntimeError("INVALID_PUBKEY_LEN")
    if bytes(pubkey_bytes) == (b"\x00" * 32):
        raise RuntimeError("INVALID_PUBKEY_ZERO")
    if not isinstance(signature_bytes, (bytes, bytearray)) or len(signature_bytes) != 64:
        raise RuntimeError("INVALID_ED25519_SIGNATURE_LEN")

    try:
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
    except ImportError:
        Ed25519PublicKey = None

    if Ed25519PublicKey is not None:
        try:
            Ed25519PublicKey.from_public_bytes(bytes(pubkey_bytes)).verify(
                bytes(signature_bytes), bytes(message)
            )
            return
        except Exception as exc:
            raise RuntimeError("ED25519_SIGNATURE_MISMATCH") from exc

    try:
        from nacl.signing import VerifyKey
    except ImportError:
        VerifyKey = None

    if VerifyKey is not None:
        try:
            VerifyKey(bytes(pubkey_bytes)).verify(bytes(message), bytes(signature_bytes))
            return
        except Exception as exc:
            raise RuntimeError("ED25519_SIGNATURE_MISMATCH") from exc

    openssl_bin = shutil.which("openssl")
    if not openssl_bin:
        raise RuntimeError("NO_ED25519_VERIFIER")
    spki_der = _ED25519_SPKI_PREFIX + bytes(pubkey_bytes)
    pem = (
        b"-----BEGIN PUBLIC KEY-----\n"
        + base64.encodebytes(spki_der)
        + b"-----END PUBLIC KEY-----\n"
    )
    with tempfile.TemporaryDirectory(prefix="ayeos_ota_ed25519_") as td:
        os.chmod(td, 0o700)
        pk_path = os.path.join(td, "pub.pem")
        msg_path = os.path.join(td, "msg.bin")
        sig_path = os.path.join(td, "sig.bin")
        with open(pk_path, "wb") as f:
            f.write(pem)
        with open(msg_path, "wb") as f:
            f.write(message)
        with open(sig_path, "wb") as f:
            f.write(signature_bytes)
        res = subprocess.run(
            [
                openssl_bin,
                "pkeyutl",
                "-verify",
                "-pubin",
                "-inkey",
                pk_path,
                "-rawin",
                "-in",
                msg_path,
                "-sigfile",
                sig_path,
            ],
            capture_output=True,
            check=False,
        )
        if res.returncode != 0:
            raise RuntimeError("ED25519_SIGNATURE_MISMATCH")


def default_seq_state_path() -> str:
    env_path = os.environ.get("AYEOS_OTA_SEQ_STATE", "").strip()
    if env_path:
        return env_path
    xdg_state = os.environ.get("XDG_STATE_HOME", "").strip()
    base = xdg_state if xdg_state else os.path.join(os.path.expanduser("~"), ".local", "state")
    return os.path.join(base, "ayeos", "ota_seq.json")


def _load_seq_state(state_path: str) -> dict:
    try:
        st = os.lstat(state_path)
    except FileNotFoundError:
        return {}
    if stat.S_ISLNK(st.st_mode) or not stat.S_ISREG(st.st_mode):
        raise RuntimeError("UNSAFE_SEQ_STATE_FILE")
    with open(state_path, "r", encoding="utf-8") as fh:
        data = json.load(fh)
    if not isinstance(data, dict):
        raise RuntimeError("CORRUPT_SEQ_STATE_FILE")
    return data


def _save_seq_state(state_path: str, state: dict) -> None:
    parent = os.path.dirname(os.path.abspath(state_path))
    os.makedirs(parent, mode=0o700, exist_ok=True)
    try:
        os.chmod(parent, 0o700)
    except OSError:
        pass
    try:
        st = os.lstat(state_path)
        if stat.S_ISLNK(st.st_mode) or not stat.S_ISREG(st.st_mode):
            raise RuntimeError("UNSAFE_SEQ_STATE_FILE")
    except FileNotFoundError:
        pass
    fd, tmp_path = tempfile.mkstemp(prefix=".ota_seq_", suffix=".tmp", dir=parent)
    try:
        os.chmod(tmp_path, 0o600)
        with os.fdopen(fd, "w", encoding="utf-8") as fh:
            json.dump(state, fh, indent=2, sort_keys=True)
            fh.write("\n")
            fh.flush()
            os.fsync(fh.fileno())
        os.replace(tmp_path, state_path)
    except Exception:
        if os.path.exists(tmp_path):
            os.unlink(tmp_path)
        raise


def verify_manifest_and_image(
    manifest: dict,
    img_bytes: bytes = None,
    pubkey_bytes: bytes = None,
    seq_state_path: str = None,
    allow_same_seq: bool = False,
    commit_seq: bool = False,
) -> tuple[bool, str]:
    try:
        payload = canonical_ota_payload(manifest)
    except RuntimeError as exc:
        return False, str(exc)

    try:
        pk = bytes(pubkey_bytes) if pubkey_bytes is not None else load_pinned_pubkey_bytes()
    except RuntimeError:
        return False, "PINNED_ED25519_PUBKEY_MISSING"

    sig_hex = manifest.get("signature_ed25519_hex") or manifest.get("signature_hex")
    if not isinstance(sig_hex, str) or len(sig_hex) != 128:
        return False, "INVALID_ED25519_SIGNATURE_LENGTH"
    try:
        sig_bytes = bytes.fromhex(sig_hex)
    except ValueError:
        return False, "INVALID_ED25519_SIGNATURE_HEX"

    try:
        verify_ed25519_signature(pk, payload, sig_bytes)
    except RuntimeError as exc:
        return False, str(exc)

    expected_sha = manifest["image_sha256_hex"].lower()
    if img_bytes is not None:
        if (
            manifest.get("image_size_bytes") is not None
            and len(img_bytes) != manifest.get("image_size_bytes")
        ):
            return False, "SIZE_MISMATCH"
        if hashlib.sha256(img_bytes).hexdigest() != expected_sha:
            return False, "PAYLOAD_SHA256_MISMATCH"
        if (
            manifest.get("image_blake2s_hex")
            and hashlib.blake2s(img_bytes).hexdigest() != manifest.get("image_blake2s_hex", "").lower()
        ):
            return False, "PAYLOAD_BLAKE2S_MISMATCH"

    state_file = seq_state_path if seq_state_path is not None else default_seq_state_path()
    try:
        state = _load_seq_state(state_file)
        slug = manifest["device_slug"]
        seq = manifest["seq"]
        entry = state.get(slug)
        if entry is not None:
            if not isinstance(entry, dict):
                return False, "CORRUPT_SEQ_STATE"
            last_seq = entry.get("last_seq", 0)
            if not isinstance(last_seq, int) or isinstance(last_seq, bool) or last_seq < 0:
                return False, "CORRUPT_SEQ_STATE"
            last_sha = str(entry.get("last_sha256", "")).lower()
            if seq < last_seq:
                return False, f"ROLLBACK_REJECTED (seq {seq} < floor {last_seq})"
            if seq == last_seq:
                if last_sha and last_sha != expected_sha:
                    return False, "SEQ_EQUIVOCATION_REJECTED"
                if not allow_same_seq:
                    return False, f"REPLAY_REJECTED (seq {seq} <= floor {last_seq})"
        if commit_seq:
            state[slug] = {
                "last_seq": seq,
                "last_version": manifest["version"],
                "last_sha256": expected_sha,
            }
            _save_seq_state(state_file, state)
    except RuntimeError as exc:
        return False, str(exc)
    except Exception:
        return False, "SEQ_STATE_IO_ERROR"

    return True, "VERIFIED_OK"


def version_to_bcd_hex(ver_str: str) -> str:
    parts = [int(p) for p in ver_str.strip().split(".") if p.isdigit()]
    while len(parts) < 3:
        parts.append(0)
    return f"{parts[0]:02d}{parts[1]:01d}{parts[2]:01d}"


def probe_connected_ayeos_usb() -> tuple[str, str]:
    """
    Returns (usbfs_path, bcdDevice_str) if a running ayeOS Bare-Metal node (18d1:4ee0)
    is connected via USB, else ("", "").
    """
    for devpath in glob.glob("/sys/bus/usb/devices/*"):
        try:
            with open(os.path.join(devpath, "idVendor")) as fv:
                vid = fv.read().strip().lower()
            with open(os.path.join(devpath, "idProduct")) as fp:
                pid = fp.read().strip().lower()
            if vid == "18d1" and pid == "4ee0":
                with open(os.path.join(devpath, "bcdDevice")) as fd_bcd:
                    bcd = fd_bcd.read().strip().lower()
                with open(os.path.join(devpath, "busnum")) as fb:
                    busnum = int(fb.read().strip())
                with open(os.path.join(devpath, "devnum")) as fd_num:
                    devnum = int(fd_num.read().strip())
                return f"/dev/bus/usb/{busnum:03d}/{devnum:03d}", bcd
        except Exception:
            pass
    return "", ""


def auto_flash_connected_blu_g75(img_path: str, target_version: str) -> bool:
    """
    Triggers the USB 0xA8 OTA Reset Switch on a connected 18d1:4ee0 BLU G75,
    catches the MediaTek Preloader /dev/ttyACM0 'FASTBOOT' handshake,
    erases init_boot_a/b, flashes boot_a & boot_b, and reboots into target_version.
    """
    fastboot_bin = shutil.which("fastboot")
    if not fastboot_bin:
        return False

    usbfs, bcd = probe_connected_ayeos_usb()
    if usbfs:
        print(
            f"[OTA-AUTO] Connected BLU G75 at {usbfs} (bcdDevice={bcd}) != target v{target_version}. Triggering 0xA8 OTA Reset..."
        )
        try:
            fd = os.open(usbfs, os.O_RDWR)
            USBDEVFS_CONTROL = 0xC0185500
            ctrl = struct.pack("<BBHHHQI", 0x40, 0xA8, 0xA8E0, 0, 0, 0, 1000)
            try:
                fcntl.ioctl(fd, USBDEVFS_CONTROL, ctrl)
            except Exception:
                pass
            USBDEVFS_RESET = 21780
            try:
                fcntl.ioctl(fd, USBDEVFS_RESET, 0)
            except Exception:
                pass
            os.close(fd)
        except Exception as exc:
            print(f"[OTA-AUTO] USB control note: {exc}")

    # Catch /dev/ttyACM0..1 preloader FASTBOOT window (up to 12 seconds)
    TIOCEXCL = 0x540C
    start_ts = int(time.time())
    entered_fb = False
    while int(time.time()) - start_ts < 12:
        fb_check = subprocess.run(
            [fastboot_bin, "devices"], capture_output=True, text=True, check=False
        )
        if fb_check.stdout.strip():
            entered_fb = True
            break
        for dev in ("/dev/ttyACM0", "/dev/ttyACM1"):
            if os.path.exists(dev):
                try:
                    fd = os.open(dev, os.O_RDWR | os.O_NOCTTY | os.O_NONBLOCK)
                    try:
                        fcntl.ioctl(fd, TIOCEXCL)
                    except Exception:
                        pass
                    for _ in range(120):
                        try:
                            os.write(fd, b"FASTBOOT")
                        except Exception:
                            pass
                    os.close(fd)
                    time.sleep(2)
                    entered_fb = True
                    break
                except Exception:
                    pass
        if entered_fb:
            break

    fb_check = subprocess.run(
        [fastboot_bin, "devices"], capture_output=True, text=True, check=False
    )
    if not fb_check.stdout.strip():
        return False

    print(f"[OTA-AUTO] Flashing verified ayeOS v{target_version} to boot_a & boot_b...")
    subprocess.run([fastboot_bin, "erase", "init_boot_a"], check=False)
    subprocess.run([fastboot_bin, "erase", "init_boot_b"], check=False)
    subprocess.run([fastboot_bin, "flash", "boot_a", img_path], check=True)
    subprocess.run([fastboot_bin, "flash", "boot_b", img_path], check=True)
    subprocess.run([fastboot_bin, "set_active", "b"], check=False)
    subprocess.run([fastboot_bin, "reboot"], check=True)
    print(f"[OTA-AUTO] Successfully upgraded BLU G75 to ayeOS Bare-Metal v{target_version}!")
    return True


def poll_iceland_upstream_once(
    auto_flash_usb: bool = False,
    allow_insecure_lan_http: bool = False,
    pubkey_bytes: bytes = None,
    seq_state_path: str = None,
) -> str:
    try:
        with open(MANIFEST_PATH, "r", encoding="utf-8") as fh:
            local_manifest = json.load(fh)
        local_sha = local_manifest.get("image_sha256_hex", "").lower()
        local_ver = local_manifest.get("version", "5.5.0")
    except Exception:
        local_manifest = {}
        local_sha = ""
        local_ver = "0.0.0"

    status_msg = f"LOCAL_VERIFIED (v{local_ver} sha256={local_sha[:16]}...)"

    for url in UPSTREAM_MANIFEST_URLS:
        # Enforce strict sovereign HTTPS policy for version checks
        if not is_allowed_ota_image_url(url, allow_insecure_lan_http=False):
            continue
        try:
            req = urllib.request.Request(
                url, headers={"User-Agent": "ayeOS-Iceland-OTA-Verifier/5.5.0"}
            )
            with urllib.request.urlopen(req, timeout=4) as resp:
                if not is_allowed_ota_image_url(resp.geturl(), allow_insecure_lan_http=False):
                    continue
                remote_manifest = json.loads(resp.read().decode("utf-8"))
            remote_sha = str(remote_manifest.get("image_sha256_hex", "")).lower()
            remote_ver = str(remote_manifest.get("version", ""))
            same_as_local = bool(remote_sha and remote_sha == local_sha)
            ok, _reason = verify_manifest_and_image(
                remote_manifest,
                None,
                pubkey_bytes=pubkey_bytes,
                seq_state_path=seq_state_path,
                allow_same_seq=same_as_local,
                commit_seq=False,
            )
            if not ok:
                continue
            if same_as_local:
                status_msg = f"UP_TO_DATE ({url} v{remote_ver} sha256={local_sha[:16]}... sig=ED25519_VERIFIED)"
                break

            # New Ed25519-signed version detected on g8t.is / aye.is!
            # Strictly enforce HTTPS unless --allow-insecure-lan-http was explicitly passed.
            for img_url in remote_manifest.get("primary_ota_urls", []):
                if not is_allowed_ota_image_url(
                    img_url, allow_insecure_lan_http=allow_insecure_lan_http
                ):
                    continue
                try:
                    ireq = urllib.request.Request(
                        img_url, headers={"User-Agent": "ayeOS-Iceland-OTA-Verifier/5.5.0"}
                    )
                    with urllib.request.urlopen(ireq, timeout=8) as iresp:
                        if not is_allowed_ota_image_url(
                            iresp.geturl(),
                            allow_insecure_lan_http=allow_insecure_lan_http,
                        ):
                            continue
                        img_bytes = iresp.read()
                    ok_img, _reason_img = verify_manifest_and_image(
                        remote_manifest,
                        img_bytes,
                        pubkey_bytes=pubkey_bytes,
                        seq_state_path=seq_state_path,
                        allow_same_seq=False,
                        commit_seq=True,
                    )
                    if ok_img:
                        with open(IMG_PATH + ".tmp", "wb") as f:
                            f.write(img_bytes)
                        os.replace(IMG_PATH + ".tmp", IMG_PATH)
                        with open(MANIFEST_PATH + ".tmp", "w", encoding="utf-8") as f:
                            json.dump(remote_manifest, f, indent=2)
                        os.replace(MANIFEST_PATH + ".tmp", MANIFEST_PATH)
                        local_ver = remote_ver
                        status_msg = f"UPDATED_FROM_ICELAND_IS ({img_url} -> v{remote_ver})"
                        if auto_flash_usb:
                            auto_flash_connected_blu_g75(IMG_PATH, remote_ver)
                        return status_msg
                except Exception:
                    continue
        except Exception:
            continue

    if auto_flash_usb and os.path.exists(IMG_PATH):
        usbfs, bcd = probe_connected_ayeos_usb()
        expected_bcd = version_to_bcd_hex(local_ver)
        if usbfs and bcd != expected_bcd:
            auto_flash_connected_blu_g75(IMG_PATH, local_ver)

    return status_msg


class OtaHttpHandler(http.server.BaseHTTPRequestHandler):
    def log_message(self, fmt, *args):
        pass

    def _send_security_headers(self):
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("X-Frame-Options", "DENY")
        self.send_header("Referrer-Policy", "no-referrer")
        self.send_header("Cache-Control", "no-store")

    def do_GET(self):
        if self.path in ("/g8t/ota/blu-g75/manifest.json", "/ota/blu-g75/manifest.json", "/"):
            with open(MANIFEST_PATH, "rb") as fh:
                data = fh.read()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self._send_security_headers()
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
        elif self.path in ("/g8t/ota/blu-g75/boot.img", "/ota/blu-g75/boot.img"):
            with open(IMG_PATH, "rb") as fh:
                data = fh.read()
            self.send_response(200)
            self.send_header("Content-Type", "application/octet-stream")
            self._send_security_headers()
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
        else:
            self.send_response(404)
            self._send_security_headers()
            self.end_headers()


def udp_twif_and_iceland_poll_loop(
    auto_flash_usb: bool,
    allow_insecure_lan_http: bool = False,
    pubkey_bytes: bytes = None,
    seq_state_path: str = None,
    beacon_ssid: str = "",
    beacon_url: str = "https://g8t.is/g8t/ota/blu-g75/boot.img",
    broadcast_addr: str = "127.0.0.1",
):
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    sock.setsockopt(socket.SOL_SOCKET, socket.SO_BROADCAST, 1)
    seq = 0
    ssid_bytes = beacon_ssid.encode("ascii", errors="ignore")[:32]
    url_bytes = beacon_url.encode("ascii", errors="ignore")[:56]
    while True:
        try:
            if seq % 15 == 0:
                poll_iceland_upstream_once(
                    auto_flash_usb=auto_flash_usb,
                    allow_insecure_lan_http=allow_insecure_lan_http,
                    pubkey_bytes=pubkey_bytes,
                    seq_state_path=seq_state_path,
                )
            with open(MANIFEST_PATH, "r", encoding="utf-8") as fh:
                manifest = json.load(fh)
            pkt = bytearray(132)
            struct.pack_into("<I", pkt, 0, 0x54574946)  # "TWIF"
            struct.pack_into("<I", pkt, 4, seq)
            pkt[8 : 8 + len(ssid_bytes)] = ssid_bytes
            pkt[40 : 40 + len(url_bytes)] = url_bytes
            sha_bytes = bytes.fromhex(manifest["image_sha256_hex"])
            pkt[96:128] = sha_bytes
            struct.pack_into("<I", pkt, 128, 432)
            sock.sendto(bytes(pkt), (broadcast_addr, 8888))
            seq += 1
        except Exception:
            pass
        time.sleep(2)


def build_arg_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--auto-flash", action="store_true", help="Auto-flash connected BLU G75 over USB")
    parser.add_argument("--verify-only", action="store_true", help="Verify local manifest+image and exit")
    parser.add_argument(
        "--allow-insecure-lan-http",
        action="store_true",
        help="Explicitly allow plaintext http:// private-LAN OTA image URLs (HTTPS enforced by default)",
    )
    parser.add_argument("--pubkey-hex", default="", help="Pinned 64-hex-char Ed25519 verifying key")
    parser.add_argument("--pubkey-file", default="", help="Pinned Ed25519 verifying key file (hex or PEM)")
    parser.add_argument("--seq-state", default="", help="Path to monotonic anti-rollback seq state file")
    parser.add_argument("--bind", default="127.0.0.1", help="HTTP bind address (default: 127.0.0.1)")
    parser.add_argument("--port", type=int, default=8788, help="HTTP bind port (default: 8788)")
    parser.add_argument(
        "--beacon-ssid",
        default=os.environ.get("AYEOS_OTA_SSID", "ayeos-ota"),
        help="SSID advertised in TWIF UDP beacons",
    )
    parser.add_argument(
        "--beacon-url",
        default="https://g8t.is/g8t/ota/blu-g75/boot.img",
        help="OTA image URL advertised in TWIF UDP beacons (must be HTTPS unless --allow-insecure-lan-http)",
    )
    parser.add_argument(
        "--broadcast-addr",
        default="127.0.0.1",
        help="UDP TWIF beacon destination (default: 127.0.0.1)",
    )
    return parser


def main(argv=None) -> int:
    parser = build_arg_parser()
    args = parser.parse_args(argv)

    try:
        pubkey_bytes = load_pinned_pubkey_bytes(
            pubkey_hex=args.pubkey_hex or None,
            pubkey_file=args.pubkey_file or None,
        )
    except RuntimeError as exc:
        print(f"[-] ERROR: {exc}", file=sys.stderr)
        return 2

    if not is_allowed_ota_image_url(
        args.beacon_url, allow_insecure_lan_http=args.allow_insecure_lan_http
    ):
        print(
            f"[-] ERROR: Refusing insecure or non-sovereign --beacon-url {args.beacon_url!r} "
            "(pass --allow-insecure-lan-http for private LAN HTTP)",
            file=sys.stderr,
        )
        return 2

    seq_state_path = args.seq_state or default_seq_state_path()

    if args.verify_only:
        with open(MANIFEST_PATH, "r", encoding="utf-8") as fh:
            m = json.load(fh)
        with open(IMG_PATH, "rb") as fh:
            img = fh.read()
        ok, msg = verify_manifest_and_image(
            m,
            img,
            pubkey_bytes=pubkey_bytes,
            seq_state_path=seq_state_path,
            allow_same_seq=True,
            commit_seq=False,
        )
        upstream = poll_iceland_upstream_once(
            auto_flash_usb=args.auto_flash,
            allow_insecure_lan_http=args.allow_insecure_lan_http,
            pubkey_bytes=pubkey_bytes,
            seq_state_path=seq_state_path,
        )
        print(f"Manifest & Image Verification: ok={ok} status={msg} upstream={upstream}")
        return 0 if ok else 1

    t = threading.Thread(
        target=udp_twif_and_iceland_poll_loop,
        args=(
            args.auto_flash,
            args.allow_insecure_lan_http,
            pubkey_bytes,
            seq_state_path,
            args.beacon_ssid,
            args.beacon_url,
            args.broadcast_addr,
        ),
        daemon=True,
    )
    t.start()
    srv = http.server.ThreadingHTTPServer((args.bind, args.port), OtaHttpHandler)
    print(
        f"🦀 [g8t.is / aye.is Iceland OTA Hub v5.5.0] Listening on {args.bind}:{args.port} "
        f"(https_only={not args.allow_insecure_lan_http}) + UDP {args.broadcast_addr}:8888..."
    )
    srv.serve_forever()
    return 0


if __name__ == "__main__":
    sys.exit(main())
