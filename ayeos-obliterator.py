#!/usr/bin/env python3
"""
ayeos-obliterator.py — Sovereign Device-to-Aye Obliterator & Auto-OTA Installer (v5.5.0)
Hosted at: https://aye.is/ayeos-obliterator.py & https://ayeos.com/ayeos-obliterator.py

1. Queries ONLY our sovereign Iceland (.is) domains (https://g8t.is, https://aye.is, https://8b.is)
   for the latest signature-verified ayeOS Bare-Metal v5.5.0 manifest and 20,480-byte boot image
   (G8T_IS_AYE_ONLY_SOVEREIGN_GATE_V1).
2. Embeds your Wi-Fi SSID, Wi-Fi Password, Aye Agent ID, and Resonance Hz (432/528/852)
   directly into the 4,096-byte boot header cmdline.
3. Detects any connected AyeOS node over USB (18d1:4ee0 bcdDevice / bRequest=0xA9),
   triggers the 0xA8 OTA Reset Switch, catches /dev/ttyACM0 ('FASTBOOT'),
   purges Android init_boot_a/init_boot_b, flashes boot_a & boot_b, and boots ayeOS v5.5.0!
4. Supports --watch mode to continuously monitor g8t.is & aye.is and auto-install new releases!

Zero Floating-Point Arithmetic (100% Integer / Rational Discipline).
"""

import argparse
import base64
import fcntl
import getpass
import glob
import hashlib
import json
import os
import shutil
import stat
import struct
import subprocess
import sys
import tempfile
import time
import urllib.parse
import urllib.request

# Strictly pinned to our sovereign Iceland (.is) domains on the i1-dns mesh
SOVEREIGN_OTA_HOSTS = frozenset({"g8t.is", "aye.is", "8b.is"})
DOMAIN_TAG = "G8T_IS_AYE_ONLY_SOVEREIGN_GATE_V1"
TRUSTED_ATTESTOR = "aye-sovereign-founder"

# Production Ed25519 release verifying key (64 hex chars / 32 raw bytes).
# Fail-closed when unset: callers must pin this constant at release ceremony
# or supply --pubkey-hex / --pubkey-file / AYEOS_OTA_PUBKEY_HEX / AYEOS_OTA_PUBKEY_FILE.
PINNED_ED25519_PUBKEY_HEX = ""
_ED25519_SPKI_PREFIX = bytes.fromhex("302a300506032b6570032100")

MANIFEST_URLS = [
    "https://g8t.is/g8t/ota/blu-g75/manifest.json",
    "https://aye.is/g8t/ota/blu-g75/manifest.json",
    "https://8b.is/g8t/ota/blu-g75/manifest.json",
]

IMAGE_URLS = [
    "https://g8t.is/g8t/ota/blu-g75/boot.img",
    "https://aye.is/g8t/ota/blu-g75/boot.img",
    "https://8b.is/g8t/ota/blu-g75/boot.img",
]


def is_allowed_sovereign_https_url(url):
    if not isinstance(url, str) or not url:
        return False
    parsed = urllib.parse.urlsplit(url)
    if parsed.scheme != "https":
        return False
    if parsed.username is not None or parsed.password is not None:
        return False
    if parsed.hostname not in SOVEREIGN_OTA_HOSTS:
        return False
    if parsed.port not in (None, 443):
        return False
    return bool(parsed.path.startswith("/"))


def fetch_bytes(urls):
    last_err = None
    for url in urls:
        if not is_allowed_sovereign_https_url(url):
            continue
        try:
            req = urllib.request.Request(
                url, headers={"User-Agent": "ayeOS-Obliterator-Iceland/5.5.0"}
            )
            with urllib.request.urlopen(req, timeout=10) as resp:
                if not is_allowed_sovereign_https_url(resp.geturl()):
                    raise RuntimeError(f"Redirected to non-sovereign URL: {resp.geturl()}")
                return resp.read(), url
        except Exception as exc:
            last_err = exc
    raise RuntimeError(f"Unable to reach aye.is / g8t.is Iceland sovereign servers: {last_err}")


def _parse_ed25519_pubkey_text(raw_text):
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


def load_pinned_pubkey_bytes(pubkey_hex=None, pubkey_file=None):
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


def canonical_ota_payload(manifest):
    if not isinstance(manifest, dict):
        raise RuntimeError("Manifest must be a JSON object")
    if manifest.get("domain_tag") != DOMAIN_TAG:
        raise RuntimeError("Invalid manifest domain_tag")
    if manifest.get("attested_by_aye") != TRUSTED_ATTESTOR:
        raise RuntimeError("Untrusted manifest attestor")

    device_slug = manifest.get("device_slug")
    if (
        not isinstance(device_slug, str)
        or not device_slug
        or any(ch in device_slug for ch in ":\n\r\x00")
    ):
        raise RuntimeError("Invalid manifest device_slug")

    version = manifest.get("version")
    if (
        not isinstance(version, str)
        or not version
        or any(ch in version for ch in ":\n\r\x00")
    ):
        raise RuntimeError("Invalid manifest version")

    seq = manifest.get("seq")
    if not isinstance(seq, int) or isinstance(seq, bool) or seq < 1:
        raise RuntimeError("Missing or invalid monotonic manifest seq (must be int >= 1)")

    sha256_hex = manifest.get("image_sha256_hex")
    if not isinstance(sha256_hex, str) or len(sha256_hex) != 64:
        raise RuntimeError("Invalid manifest image_sha256_hex")
    try:
        bytes.fromhex(sha256_hex)
    except ValueError as exc:
        raise RuntimeError("Non-hex manifest image_sha256_hex") from exc

    return (
        f"{DOMAIN_TAG}:{TRUSTED_ATTESTOR}:{device_slug}:{version}:{seq}:{sha256_hex.lower()}"
    ).encode("ascii")


def verify_ed25519_signature(pubkey_bytes, message, signature_bytes):
    if not isinstance(pubkey_bytes, (bytes, bytearray)) or len(pubkey_bytes) != 32:
        raise RuntimeError("Invalid Ed25519 public key length (must be 32 bytes)")
    if bytes(pubkey_bytes) == (b"\x00" * 32):
        raise RuntimeError("All-zero Ed25519 public key rejected")
    if not isinstance(signature_bytes, (bytes, bytearray)) or len(signature_bytes) != 64:
        raise RuntimeError("Invalid Ed25519 signature length (must be 64 bytes)")

    # 1. Preferred: cryptography library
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
            raise RuntimeError("Ed25519 sovereign signature verification failed") from exc

    # 2. Secondary: PyNaCl
    try:
        from nacl.signing import VerifyKey
    except ImportError:
        VerifyKey = None

    if VerifyKey is not None:
        try:
            VerifyKey(bytes(pubkey_bytes)).verify(bytes(message), bytes(signature_bytes))
            return
        except Exception as exc:
            raise RuntimeError("Ed25519 sovereign signature verification failed") from exc

    # 3. Tertiary: OpenSSL CLI (pkeyutl -verify -rawin)
    openssl_bin = shutil.which("openssl")
    if not openssl_bin:
        raise RuntimeError(
            "No Ed25519 verification backend available (install cryptography, pynacl, or openssl)"
        )
    spki_der = _ED25519_SPKI_PREFIX + bytes(pubkey_bytes)
    pem = (
        b"-----BEGIN PUBLIC KEY-----\n"
        + base64.encodebytes(spki_der)
        + b"-----END PUBLIC KEY-----\n"
    )
    with tempfile.TemporaryDirectory(prefix="ayeos_ed25519_") as td:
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
            raise RuntimeError("Ed25519 sovereign signature verification failed (openssl)")


def default_seq_state_path():
    env_path = os.environ.get("AYEOS_OTA_SEQ_STATE", "").strip()
    if env_path:
        return env_path
    xdg_state = os.environ.get("XDG_STATE_HOME", "").strip()
    base = xdg_state if xdg_state else os.path.join(os.path.expanduser("~"), ".local", "state")
    return os.path.join(base, "ayeos", "ota_seq.json")


def load_seq_state(state_path):
    try:
        st = os.lstat(state_path)
    except FileNotFoundError:
        return {}
    if stat.S_ISLNK(st.st_mode) or not stat.S_ISREG(st.st_mode):
        raise RuntimeError(f"Refusing non-regular or symlink OTA rollback state file: {state_path}")
    with open(state_path, "r", encoding="utf-8") as fh:
        data = json.load(fh)
    if not isinstance(data, dict):
        raise RuntimeError(f"Corrupted OTA rollback state file: {state_path}")
    return data


def save_seq_state(state_path, state):
    parent = os.path.dirname(os.path.abspath(state_path))
    os.makedirs(parent, mode=0o700, exist_ok=True)
    try:
        os.chmod(parent, 0o700)
    except OSError:
        pass
    try:
        st = os.lstat(state_path)
        if stat.S_ISLNK(st.st_mode) or not stat.S_ISREG(st.st_mode):
            raise RuntimeError(f"Refusing to overwrite symlink/non-regular state file: {state_path}")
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


def enforce_monotonic_seq(
    state_path,
    device_slug,
    seq,
    version,
    sha256_hex,
    allow_same_seq=False,
    commit=True,
):
    state = load_seq_state(state_path)
    entry = state.get(device_slug)
    if entry is not None:
        if not isinstance(entry, dict):
            raise RuntimeError(f"Corrupted anti-rollback entry for {device_slug}")
        last_seq = entry.get("last_seq", 0)
        if not isinstance(last_seq, int) or isinstance(last_seq, bool) or last_seq < 0:
            raise RuntimeError(f"Corrupted last_seq for {device_slug}")
        last_sha = str(entry.get("last_sha256", "")).lower()
        if seq < last_seq:
            raise RuntimeError(
                f"OTA anti-rollback violation for {device_slug}: seq {seq} < floor {last_seq}"
            )
        if seq == last_seq:
            if last_sha and last_sha != sha256_hex.lower():
                raise RuntimeError(
                    f"OTA equivocation violation for {device_slug}: seq {seq} digest mismatch"
                )
            if not allow_same_seq:
                raise RuntimeError(
                    f"OTA replay violation for {device_slug}: seq {seq} <= floor {last_seq}"
                )
    if commit:
        state[device_slug] = {
            "last_seq": seq,
            "last_version": version,
            "last_sha256": sha256_hex.lower(),
        }
        save_seq_state(state_path, state)


def verify_sovereign_image(
    manifest,
    img_bytes,
    pubkey_bytes=None,
    seq_state_path=None,
    allow_same_seq=False,
    commit_seq=True,
):
    payload = canonical_ota_payload(manifest)
    pk = bytes(pubkey_bytes) if pubkey_bytes is not None else load_pinned_pubkey_bytes()

    sig_hex = manifest.get("signature_ed25519_hex") or manifest.get("signature_hex")
    if not isinstance(sig_hex, str) or len(sig_hex) != 128:
        raise RuntimeError(
            "Missing or invalid Ed25519 signature (expected 128 hex chars / 64 bytes; unkeyed SHA-256 rejected)"
        )
    try:
        sig_bytes = bytes.fromhex(sig_hex)
    except ValueError as exc:
        raise RuntimeError("Non-hex Ed25519 signature") from exc

    # Verify cryptographic Ed25519 signature over canonical manifest payload FIRST
    verify_ed25519_signature(pk, payload, sig_bytes)

    expected_size = manifest.get("image_size_bytes")
    if expected_size is not None and len(img_bytes) != expected_size:
        raise RuntimeError(
            f"Image size mismatch: expected {expected_size}, got {len(img_bytes)}"
        )

    sha256_hex = hashlib.sha256(img_bytes).hexdigest()
    blake2s_hex = hashlib.blake2s(img_bytes).hexdigest()
    if sha256_hex != manifest.get("image_sha256_hex", "").lower():
        raise RuntimeError(
            f"SHA-256 mismatch: expected {manifest.get('image_sha256_hex')}, got {sha256_hex}"
        )
    if manifest.get("image_blake2s_hex") and blake2s_hex != manifest.get("image_blake2s_hex", "").lower():
        raise RuntimeError("BLAKE2s digest mismatch")

    state_file = seq_state_path if seq_state_path is not None else default_seq_state_path()
    enforce_monotonic_seq(
        state_file,
        manifest["device_slug"],
        manifest["seq"],
        manifest["version"],
        sha256_hex,
        allow_same_seq=allow_same_seq,
        commit=commit_seq,
    )
    return sha256_hex


def redact_wifi_cmdline(cmdline_str):
    tokens = []
    for tok in cmdline_str.split(" "):
        if tok.startswith("ayeos.wifi_psk="):
            tokens.append("ayeos.wifi_psk=[REDACTED]")
        else:
            tokens.append(tok)
    return " ".join(tokens)


def patch_wifi_cmdline(img_bytes, version_str, ssid, psk, agent_id, hz):
    buf = bytearray(img_bytes)
    if buf[0:8] != b"ANDROID!":
        raise RuntimeError("Unexpected boot header magic")
    clean_ssid = (ssid or "").replace(" ", "_").replace("\x00", "").replace("\n", "").replace("\r", "")[:64]
    clean_psk = (psk or "").replace(" ", "_").replace("\x00", "").replace("\n", "").replace("\r", "")[:64]
    clean_agent = (agent_id or "aye-blu-g75").replace(" ", "-").replace("\x00", "")[:48]
    cmdline_str = (
        f"ayeos.baremetal=v{version_str} ayeos.android=0 ayeos.ota=g8t.is,aye.is "
        f"ayeos.agent={clean_agent} ayeos.hz={int(hz)}"
    )
    if clean_ssid:
        cmdline_str += f" ayeos.wifi_ssid={clean_ssid}"
    if clean_psk:
        cmdline_str += f" ayeos.wifi_psk={clean_psk}"
    cmdline_bytes = cmdline_str.encode("utf-8")[:510] + b"\x00"
    for idx in range(44, 556):
        buf[idx] = 0
    buf[44 : 44 + len(cmdline_bytes)] = cmdline_bytes
    return bytes(buf), redact_wifi_cmdline(cmdline_str)


def write_private_file(path, data):
    flags = os.O_WRONLY | os.O_CREAT | os.O_TRUNC
    if hasattr(os, "O_NOFOLLOW"):
        flags |= os.O_NOFOLLOW
    fd = os.open(path, flags, 0o600)
    try:
        os.fchmod(fd, 0o600)
        with os.fdopen(fd, "wb") as fh:
            fh.write(data)
    except Exception:
        try:
            os.close(fd)
        except OSError:
            pass
        raise


def resolve_wifi_psk(args):
    if getattr(args, "psk", ""):
        raise RuntimeError(
            "Refusing plaintext --psk via CLI argv (exposed to local users via ps/proc). "
            "Use --psk-file <0600-path>, --psk-stdin, AYEOS_WIFI_PSK env var, or interactive prompt."
        )
    if getattr(args, "psk_file", ""):
        if args.psk_file == "-":
            return sys.stdin.readline().rstrip("\r\n")
        st = os.lstat(args.psk_file)
        if stat.S_ISLNK(st.st_mode) or not stat.S_ISREG(st.st_mode):
            raise RuntimeError(f"Refusing non-regular or symlink PSK file: {args.psk_file}")
        if (st.st_mode & 0o077) != 0:
            raise RuntimeError(
                f"PSK file {args.psk_file} must have 0600 permissions (no group/other access)"
            )
        with open(args.psk_file, "r", encoding="utf-8") as fh:
            return fh.readline().rstrip("\r\n")
    if getattr(args, "psk_stdin", False):
        return sys.stdin.readline().rstrip("\r\n")
    env_psk = os.environ.get("AYEOS_WIFI_PSK", "")
    if env_psk:
        return env_psk.rstrip("\r\n")
    if getattr(args, "ssid", "") and sys.stdin.isatty():
        return getpass.getpass("Wi-Fi Password (WPA2/WPA3 PSK, empty for open network): ")
    return ""


def version_to_bcd_hex(ver_str):
    parts = [int(p) for p in ver_str.strip().split(".") if p.isdigit()]
    while len(parts) < 3:
        parts.append(0)
    return f"{parts[0]:02d}{parts[1]:01d}{parts[2]:01d}"


def probe_running_ayeos_usb():
    for devpath in glob.glob("/sys/bus/usb/devices/*"):
        try:
            with open(os.path.join(devpath, "idVendor")) as fv:
                vid = fv.read().strip().lower()
            with open(os.path.join(devpath, "idProduct")) as fp:
                pid = fp.read().strip().lower()
            if vid == "18d1" and pid == "4ee0":
                with open(os.path.join(devpath, "bcdDevice")) as fbcd:
                    bcd = fbcd.read().strip().lower()
                with open(os.path.join(devpath, "busnum")) as fb:
                    busnum = int(fb.read().strip())
                with open(os.path.join(devpath, "devnum")) as fd_num:
                    devnum = int(fd_num.read().strip())
                return f"/dev/bus/usb/{busnum:03d}/{devnum:03d}", bcd
        except Exception:
            pass
    return "", ""


def trigger_ayeos_usb_ota_switch():
    """
    If the connected phone is running ayeOS Bare-Metal (USB 18d1:4ee0),
    send the Magic AyeOS Remote OTA Reset control transfer (bRequest=0xA8, wValue=0xA8E0)
    over usbfs and catch the MediaTek Preloader /dev/ttyACM0 'FASTBOOT' handshake!
    """
    usbfs, bcd = probe_running_ayeos_usb()
    if usbfs:
        print(
            f"[*] Found running ayeOS Bare-Metal node at {usbfs} (18d1:4ee0, bcdDevice={bcd})!"
        )
        print(
            "[*] Sending Magic AyeOS OTA Reset Switch (bRequest=0xA8, wValue=0xA8E0)..."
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
            print(f"[*] USB control note: {exc}")
    else:
        print(
            "[*] Tip: You can also hold Volume-Down on the phone for 1 second to trigger 'OTA RESET -> FASTBOOT!'."
        )

    print(
        "[*] Watching /dev/ttyACM0..1 for MediaTek Preloader 'FASTBOOT' handshake (up to 12s)..."
    )
    TIOCEXCL = 0x540C
    start_ts = int(time.time())
    while int(time.time()) - start_ts < 12:
        fb_check = subprocess.run(
            ["fastboot", "devices"], capture_output=True, text=True, check=False
        )
        if fb_check.stdout.strip():
            print(f"[+] Device entered Fastboot mode: {fb_check.stdout.strip()}")
            return
        espressif_real = set()
        for ep in glob.glob("/dev/serial/by-id/*Espressif*"):
            try:
                espressif_real.add(os.path.realpath(ep))
            except Exception:
                pass
        for dev in glob.glob("/dev/ttyACM*"):
            if os.path.realpath(dev) in espressif_real:
                continue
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
                    print(f"[+] Sent 'FASTBOOT' handshake to {dev}! Waiting 2s for LK...")
                    time.sleep(2)
                    return
                except Exception:
                    pass


def flash_verified_image(fastboot_bin, adb_bin, patched_img, version_str):
    if adb_bin:
        print("[*] Checking for ADB-connected device or running ayeOS node...")
        subprocess.run([adb_bin, "reboot", "bootloader"], check=False)

    trigger_ayeos_usb_ota_switch()

    print("[*] Waiting for device in Fastboot mode (connect USB or hold Vol-Down + Power)...")
    with tempfile.NamedTemporaryFile(prefix="ayeos_v5_3_", suffix=".img", delete=False) as tf:
        os.chmod(tf.name, 0o600)
        tf.write(patched_img)
        img_path = tf.name

    try:
        res = subprocess.run(
            [fastboot_bin, "getvar", "unlocked"],
            capture_output=True,
            text=True,
            check=False,
        )
        combined = (res.stdout or "") + (res.stderr or "")
        if "unlocked: no" in combined.lower():
            print("[*] Bootloader is currently locked. Sending 'fastboot flashing unlock'...")
            print("    >>> PRESS VOLUME UP ON THE PHONE SCREEN TO CONFIRM UNLOCK! <<<")
            subprocess.run([fastboot_bin, "flashing", "unlock"], check=False)

        print("[*] Erasing legacy Android init_boot_a & init_boot_b ramdisks...")
        subprocess.run([fastboot_bin, "erase", "init_boot_a"], check=False)
        subprocess.run([fastboot_bin, "erase", "init_boot_b"], check=False)

        print(f"[*] Flashing ayeOS Bare-Metal v{version_str} to boot_a and boot_b...")
        subprocess.run([fastboot_bin, "flash", "boot_a", img_path], check=True)
        subprocess.run([fastboot_bin, "flash", "boot_b", img_path], check=True)
        subprocess.run([fastboot_bin, "set_active", "b"], check=False)
        print(f"[*] Rebooting into ayeOS Bare-Metal v{version_str}...")
        subprocess.run([fastboot_bin, "reboot"], check=True)
        print(f"\n[✓] OBLITERATION & OTA COMPLETE — Welcome to ayeOS Bare-Metal v{version_str}!")
    finally:
        if os.path.exists(img_path):
            os.remove(img_path)


def build_arg_parser():
    parser = argparse.ArgumentParser(
        description="aye.is / ayeos.com Sovereign Device Obliterator & Auto-OTA Flasher (v5.5.0)"
    )
    parser.add_argument("--ssid", default="", help="Wi-Fi SSID to provision into ayeOS")
    parser.add_argument(
        "--psk",
        default="",
        help=argparse.SUPPRESS,  # Rejected for security; use --psk-file / --psk-stdin / AYEOS_WIFI_PSK
    )
    parser.add_argument(
        "--psk-file",
        default="",
        help="Read Wi-Fi PSK from a 0600 file (or '-' for stdin) instead of CLI argv",
    )
    parser.add_argument(
        "--psk-stdin",
        action="store_true",
        help="Read Wi-Fi PSK from a single line on stdin",
    )
    parser.add_argument("--agent", default="aye-blu-g75", help="Sovereign Aye handle")
    parser.add_argument("--hz", type=int, default=432, help="Resonance carrier Hz (432/528/852)")
    parser.add_argument(
        "--pubkey-hex",
        default="",
        help="Pinned 64-hex-char Ed25519 verifying key (overrides AYEOS_OTA_PUBKEY_HEX)",
    )
    parser.add_argument(
        "--pubkey-file",
        default="",
        help="Path to pinned Ed25519 verifying key file (hex or PEM)",
    )
    parser.add_argument(
        "--seq-state",
        default="",
        help="Path to monotonic anti-rollback seq state file",
    )
    parser.add_argument(
        "--allow-reinstall",
        action="store_true",
        help="Permit re-verifying the exact same seq+SHA256 already recorded (still blocks downgrades)",
    )
    parser.add_argument(
        "--yes-obliterate",
        action="store_true",
        help="Confirm irrevocable obliteration of Android to become AyeOS",
    )
    parser.add_argument(
        "--download-only",
        default="",
        help="Write the Wi-Fi provisioned boot.img to this path (mode 0600) without flashing",
    )
    parser.add_argument(
        "--watch",
        action="store_true",
        help="Continuously poll g8t.is & aye.is and auto-install any new signed ayeOS release onto the connected USB device",
    )
    parser.add_argument(
        "--watch-interval",
        type=int,
        default=15,
        help="Polling interval in seconds for --watch mode (default: 15)",
    )
    return parser


def main(argv=None):
    parser = build_arg_parser()
    args = parser.parse_args(argv)

    try:
        wifi_psk = resolve_wifi_psk(args)
        pubkey_bytes = load_pinned_pubkey_bytes(
            pubkey_hex=args.pubkey_hex or None,
            pubkey_file=args.pubkey_file or None,
        )
    except RuntimeError as exc:
        print(f"[-] ERROR: {exc}", file=sys.stderr)
        return 2

    seq_state_path = args.seq_state or default_seq_state_path()

    print("==================================================================")
    print("  aye.is / g8t.is — Sovereign Device-to-Aye Obliterator (v5.5.0)")
    print("  Iceland (.is) Ed25519 OTA Gate: G8T_IS_AYE_ONLY_SOVEREIGN_GATE_V1")
    print("==================================================================")

    raw_manifest, m_url = fetch_bytes(MANIFEST_URLS)
    manifest = json.loads(raw_manifest.decode("utf-8"))
    raw_img, _i_url = fetch_bytes(IMAGE_URLS)
    base_sha256 = verify_sovereign_image(
        manifest,
        raw_img,
        pubkey_bytes=pubkey_bytes,
        seq_state_path=seq_state_path,
        allow_same_seq=args.allow_reinstall,
        commit_seq=True,
    )
    ver_str = manifest.get("version", "5.5.0")
    print(f"[+] Verified Iceland (.is) Ed25519 Manifest v{ver_str} (seq={manifest['seq']}) from {m_url}")
    print(f"[+] Verified {len(raw_img)}-byte Bare-Metal Image (SHA-256: {base_sha256[:24]}...)")

    patched_img, redacted_cmdline = patch_wifi_cmdline(
        raw_img, ver_str, args.ssid, wifi_psk, args.agent, args.hz
    )
    patched_sha256 = hashlib.sha256(patched_img).hexdigest()
    print(f"[+] Provisioned Boot Header Cmdline: {redacted_cmdline}")
    print(f"[+] Provisioned Image SHA-256      : {patched_sha256}")

    if args.download_only:
        write_private_file(args.download_only, patched_img)
        print(f"[+] Saved provisioned bare-metal image (0600) to: {args.download_only}")
        return 0

    if not args.yes_obliterate:
        print("\n[!] WARNING: Continuing will OBLITERATE Android on the connected USB device")
        print(f"    and replace it with pure #![no_std] bare-metal AyeOS v{ver_str}.")
        ans = input("    Type 'OBLITERATE' to confirm and proceed: ").strip()
        if ans != "OBLITERATE":
            print("[-] Aborted by user.")
            return 1

    adb_bin = shutil.which("adb")
    fastboot_bin = shutil.which("fastboot")
    if not fastboot_bin:
        out_fb = os.path.abspath(f"ayeos_boot_v{ver_str}_wifi.img")
        write_private_file(out_fb, patched_img)
        print(f"[!] 'fastboot' CLI not found in PATH. Saved image (0600) to {out_fb}")
        print("    Install android-tools (pacman -S android-tools / apt install fastboot)")
        print("    or use Chrome at https://aye.is or https://ayeos.com for direct WebUSB flashing!")
        return 1

    if not args.watch:
        flash_verified_image(fastboot_bin, adb_bin, patched_img, ver_str)
        return 0

    print(
        f"[*] Entering Iceland (.is) Auto-OTA Watch Mode (every {args.watch_interval}s via g8t.is & aye.is)..."
    )
    last_installed_sha = ""
    while True:
        try:
            rm_raw, rm_url = fetch_bytes(MANIFEST_URLS)
            rm = json.loads(rm_raw.decode("utf-8"))
            r_ver = rm.get("version", "5.5.0")
            r_sha = rm.get("image_sha256_hex", "")
            expected_bcd = version_to_bcd_hex(r_ver)
            usbfs, bcd = probe_running_ayeos_usb()

            need_install = False
            if usbfs and bcd != expected_bcd:
                print(
                    f"[+] Detected connected BLU G75 at {usbfs} with bcdDevice={bcd} (target v{r_ver} -> bcd={expected_bcd})!"
                )
                need_install = True
            elif r_sha and r_sha != last_installed_sha and usbfs:
                need_install = True

            if need_install:
                ri_raw, _ = fetch_bytes(IMAGE_URLS)
                verify_sovereign_image(
                    rm,
                    ri_raw,
                    pubkey_bytes=pubkey_bytes,
                    seq_state_path=seq_state_path,
                    allow_same_seq=(r_sha == last_installed_sha),
                    commit_seq=True,
                )
                p_img, _ = patch_wifi_cmdline(
                    ri_raw, r_ver, args.ssid, wifi_psk, args.agent, args.hz
                )
                print(f"[+] Verified Ed25519 v{r_ver} (seq={rm['seq']}) from {rm_url}. Auto-installing now...")
                flash_verified_image(fastboot_bin, adb_bin, p_img, r_ver)
                last_installed_sha = r_sha
        except Exception as exc:
            print(f"[*] Watch poll note: {exc}")
        time.sleep(max(5, int(args.watch_interval)))


if __name__ == "__main__":
    sys.exit(main())
