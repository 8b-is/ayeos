#!/usr/bin/env python3
"""Wave 0 Atombiztos security negative & regression tests for AyeOS Python/HTML surfaces.

Zero floating-point arithmetic.
Covers:
  - ayeos-obliterator.py: pinned Ed25519 verification, anti-rollback monotonic seq state,
    OpenSSL fallback, redaction of wifi_psk, rejection of --psk argv & insecure PSK files.
  - scripts/wifi_ota_hub.py: pinned Ed25519 verification, anti-rollback, HTTPS-by-default
    image URL policy (--allow-insecure-lan-http opt-in).
  - scripts/ayeos_debug_socket.py: 0600 private UNIX socket (not /tmp), symlink/regular-file
    unlink refusal, strict Origin + Content-Type + CSPRNG session token on POST /api/cmd,
    and --allow-hw-write gating of mmio_write/pmic_write/pa_write/spi_xfer/ota_reboot.
  - index.html: zero purple (#14082c / rgba(20, 8, 44)), no hardcoded personal SSID,
    POSIX single-quoted CLI preview without plaintext --psk.
"""
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import secrets
import stat
import sys
import tempfile
import unittest
from unittest import mock

from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

REPO_ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(REPO_ROOT / "scripts"))


def load_module(name, path):
    spec = importlib.util.spec_from_file_location(name, str(path))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


obliterator = load_module("ayeos_obliterator", REPO_ROOT / "ayeos-obliterator.py")
ota_hub = load_module("wifi_ota_hub", REPO_ROOT / "scripts" / "wifi_ota_hub.py")
dbg_sock = load_module("ayeos_debug_socket", REPO_ROOT / "scripts" / "ayeos_debug_socket.py")


def make_boot_image(payload_marker=b"AYEOS_KERNEL_TEST"):
    buf = bytearray(4096)
    buf[0:8] = b"ANDROID!"
    buf[600 : 600 + len(payload_marker)] = payload_marker
    return bytes(buf)


def sign_manifest(sk, img_bytes, version="5.5.0", seq=1, device_slug="blu-g75-g1170"):
    sha256_hex = hashlib.sha256(img_bytes).hexdigest()
    blake2s_hex = hashlib.blake2s(img_bytes).hexdigest()
    manifest = {
        "domain_tag": "G8T_IS_AYE_ONLY_SOVEREIGN_GATE_V1",
        "attested_by_aye": "aye-sovereign-founder",
        "device_slug": device_slug,
        "version": version,
        "seq": seq,
        "image_size_bytes": len(img_bytes),
        "image_sha256_hex": sha256_hex,
        "image_blake2s_hex": blake2s_hex,
        "primary_ota_urls": [
            "https://g8t.is/g8t/ota/blu-g75/boot.img",
            "http://192.168.151.14:8788/g8t/ota/blu-g75/boot.img",
        ],
    }
    payload = obliterator.canonical_ota_payload(manifest)
    manifest["signature_ed25519_hex"] = sk.sign(payload).hex()
    return manifest


class TestOtaEd25519AndRollback(unittest.TestCase):
    def setUp(self):
        self.sk = Ed25519PrivateKey.generate()
        self.pk_bytes = self.sk.public_key().public_bytes(
            serialization.Encoding.Raw, serialization.PublicFormat.Raw
        )
        self.other_sk = Ed25519PrivateKey.generate()
        self.tmpdir = tempfile.TemporaryDirectory(prefix="ayeos_wave0_ota_")
        self.seq_state = os.path.join(self.tmpdir.name, "state", "ota_seq.json")

    def tearDown(self):
        self.tmpdir.cleanup()

    def test_obliterator_rejects_missing_pubkey_unkeyed_sha256_and_forged_sigs(self):
        img = make_boot_image(b"V1")
        manifest = sign_manifest(self.sk, img, version="5.5.0", seq=1)

        # 1. Fail-closed when no pinned pubkey is configured
        with mock.patch.dict(os.environ, {}, clear=False):
            os.environ.pop("AYEOS_OTA_PUBKEY_HEX", None)
            os.environ.pop("AYEOS_OTA_PUBKEY_FILE", None)
            with self.assertRaises(RuntimeError):
                obliterator.verify_sovereign_image(manifest, img, seq_state_path=self.seq_state)

        # 2. Legacy unkeyed SHA-256 signature (64 hex chars) MUST be rejected
        legacy = dict(manifest)
        legacy.pop("signature_ed25519_hex")
        legacy["signature_hex"] = hashlib.sha256(b"fake").hexdigest()
        with self.assertRaises(RuntimeError):
            obliterator.verify_sovereign_image(
                legacy, img, pubkey_bytes=self.pk_bytes, seq_state_path=self.seq_state
            )

        # 3. Signature from wrong private key MUST be rejected
        wrong_key_manifest = sign_manifest(self.other_sk, img, version="5.5.0", seq=1)
        with self.assertRaises(RuntimeError):
            obliterator.verify_sovereign_image(
                wrong_key_manifest, img, pubkey_bytes=self.pk_bytes, seq_state_path=self.seq_state
            )

        # 4. Bit-flipped signature MUST be rejected
        bad_sig = dict(manifest)
        raw_sig = bytearray.fromhex(manifest["signature_ed25519_hex"])
        raw_sig[0] ^= 0x01
        bad_sig["signature_ed25519_hex"] = raw_sig.hex()
        with self.assertRaises(RuntimeError):
            obliterator.verify_sovereign_image(
                bad_sig, img, pubkey_bytes=self.pk_bytes, seq_state_path=self.seq_state
            )

        # 5. Tampered image bytes MUST be rejected
        tampered_img = bytearray(img)
        tampered_img[-1] ^= 0xFF
        with self.assertRaises(RuntimeError):
            obliterator.verify_sovereign_image(
                manifest, bytes(tampered_img), pubkey_bytes=self.pk_bytes, seq_state_path=self.seq_state
            )

    def test_obliterator_enforces_monotonic_seq_anti_rollback_and_0600_state(self):
        img5 = make_boot_image(b"RELEASE_SEQ_5")
        m5 = sign_manifest(self.sk, img5, version="5.5.0", seq=5)
        sha5 = obliterator.verify_sovereign_image(
            m5, img5, pubkey_bytes=self.pk_bytes, seq_state_path=self.seq_state
        )
        self.assertEqual(sha5, m5["image_sha256_hex"])
        mode = stat.S_IMODE(os.lstat(self.seq_state).st_mode)
        self.assertEqual(mode, 0o600)

        # Downgrade to seq=4 (even with valid Ed25519 signature!) MUST be rejected
        img4 = make_boot_image(b"RELEASE_SEQ_4")
        m4 = sign_manifest(self.sk, img4, version="5.4.0", seq=4)
        with self.assertRaises(RuntimeError):
            obliterator.verify_sovereign_image(
                m4, img4, pubkey_bytes=self.pk_bytes, seq_state_path=self.seq_state
            )

        # Replay of seq=5 without allow_same_seq MUST be rejected
        with self.assertRaises(RuntimeError):
            obliterator.verify_sovereign_image(
                m5, img5, pubkey_bytes=self.pk_bytes, seq_state_path=self.seq_state
            )

        # Equivocation (same seq=5, different image, even validly signed) MUST be rejected
        img5_alt = make_boot_image(b"EQUIVOCATION_SEQ_5")
        m5_alt = sign_manifest(self.sk, img5_alt, version="5.5.0", seq=5)
        with self.assertRaises(RuntimeError):
            obliterator.verify_sovereign_image(
                m5_alt,
                img5_alt,
                pubkey_bytes=self.pk_bytes,
                seq_state_path=self.seq_state,
                allow_same_seq=True,
            )

        # Upgrade to seq=6 succeeds and advances floor
        img6 = make_boot_image(b"RELEASE_SEQ_6")
        m6 = sign_manifest(self.sk, img6, version="5.6.0", seq=6)
        sha6 = obliterator.verify_sovereign_image(
            m6, img6, pubkey_bytes=self.pk_bytes, seq_state_path=self.seq_state
        )
        self.assertEqual(sha6, m6["image_sha256_hex"])

    def test_openssl_fallback_verifies_valid_and_rejects_forged(self):
        img = make_boot_image(b"OPENSSL_FALLBACK")
        manifest = sign_manifest(self.sk, img, version="5.5.1", seq=10)
        payload = obliterator.canonical_ota_payload(manifest)
        sig = bytes.fromhex(manifest["signature_ed25519_hex"])

        orig_import = __import__

        def block_python_crypto(name, *args, **kwargs):
            if name.startswith("cryptography") or name.startswith("nacl"):
                raise ImportError("blocked for openssl fallback test")
            return orig_import(name, *args, **kwargs)

        with mock.patch("builtins.__import__", side_effect=block_python_crypto):
            obliterator.verify_ed25519_signature(self.pk_bytes, payload, sig)
            bad = bytearray(sig)
            bad[3] ^= 0x80
            with self.assertRaises(RuntimeError):
                obliterator.verify_ed25519_signature(self.pk_bytes, payload, bytes(bad))

    def test_wifi_psk_redaction_and_argv_rejection(self):
        img = make_boot_image(b"WIFI_TEST")
        secret_psk = "SuperSecretWifiPass99"
        patched, display_cmdline = obliterator.patch_wifi_cmdline(
            img, "5.5.0", "MyNet", secret_psk, "aye-test", 432
        )
        self.assertNotIn(secret_psk, display_cmdline)
        self.assertIn("ayeos.wifi_psk=[REDACTED]", display_cmdline)
        # Real boot header bytes still hold the provisioned PSK for bare-metal Wi-Fi
        self.assertIn(f"ayeos.wifi_psk={secret_psk}".encode("utf-8"), patched[44:556])

        # Passing --psk on CLI argv MUST fail closed
        rc = obliterator.main(["--ssid", "MyNet", "--psk", secret_psk])
        self.assertEqual(rc, 2)

        # World-readable PSK file (0644) MUST be rejected
        bad_psk_file = os.path.join(self.tmpdir.name, "bad.psk")
        with open(bad_psk_file, "w", encoding="utf-8") as fh:
            fh.write(secret_psk + "\n")
        os.chmod(bad_psk_file, 0o644)
        parser = obliterator.build_arg_parser()
        args = parser.parse_args(["--psk-file", bad_psk_file])
        with self.assertRaises(RuntimeError):
            obliterator.resolve_wifi_psk(args)

        # 0600 PSK file succeeds
        os.chmod(bad_psk_file, 0o600)
        self.assertEqual(obliterator.resolve_wifi_psk(args), secret_psk)

    def test_wifi_ota_hub_ed25519_rollback_and_https_only_policy(self):
        # Default policy MUST reject all plaintext http:// URLs (including LAN IP)
        self.assertTrue(
            ota_hub.is_allowed_ota_image_url("https://g8t.is/g8t/ota/blu-g75/boot.img")
        )
        self.assertFalse(
            ota_hub.is_allowed_ota_image_url("http://192.168.151.14:8788/g8t/ota/blu-g75/boot.img")
        )
        self.assertFalse(
            ota_hub.is_allowed_ota_image_url("http://g8t.is/g8t/ota/blu-g75/boot.img")
        )
        self.assertFalse(
            ota_hub.is_allowed_ota_image_url("https://g8t.is.evil.com/boot.img")
        )
        self.assertFalse(
            ota_hub.is_allowed_ota_image_url("https://g8t.is@evil.com/boot.img")
        )
        # Explicit --allow-insecure-lan-http allows private RFC1918 IPv4, still rejects public HTTP
        self.assertTrue(
            ota_hub.is_allowed_ota_image_url(
                "http://192.168.151.14:8788/g8t/ota/blu-g75/boot.img",
                allow_insecure_lan_http=True,
            )
        )
        self.assertFalse(
            ota_hub.is_allowed_ota_image_url(
                "http://8.8.8.8:8788/boot.img",
                allow_insecure_lan_http=True,
            )
        )

        # Verify Ed25519 + anti-rollback in wifi_ota_hub
        img2 = make_boot_image(b"HUB_SEQ_2")
        m2 = sign_manifest(self.sk, img2, version="5.5.0", seq=2)
        ok, status = ota_hub.verify_manifest_and_image(
            m2, img2, pubkey_bytes=self.pk_bytes, seq_state_path=self.seq_state, commit_seq=True
        )
        self.assertTrue(ok, status)

        # Downgrade to seq=1 rejected
        img1 = make_boot_image(b"HUB_SEQ_1")
        m1 = sign_manifest(self.sk, img1, version="5.4.0", seq=1)
        ok_down, status_down = ota_hub.verify_manifest_and_image(
            m1, img1, pubkey_bytes=self.pk_bytes, seq_state_path=self.seq_state, commit_seq=True
        )
        self.assertFalse(ok_down)
        self.assertIn("ROLLBACK", status_down)

        # Forged signature rejected
        forged = dict(m2)
        forged["seq"] = 3
        ok_forge, _ = ota_hub.verify_manifest_and_image(
            forged, img2, pubkey_bytes=self.pk_bytes, seq_state_path=self.seq_state, commit_seq=True
        )
        self.assertFalse(ok_forge)


class TestDebugSocketSecurity(unittest.TestCase):
    def setUp(self):
        self.tmpdir = tempfile.TemporaryDirectory(prefix="ayeos_wave0_dbg_")

    def tearDown(self):
        self.tmpdir.cleanup()

    def test_default_socket_not_in_tmp_and_0600_perms_and_refuses_symlinks(self):
        default_path = dbg_sock.default_unix_socket_path()
        self.assertFalse(default_path.startswith("/tmp/"))

        # Bind private socket and check 0600 mode
        sock_dir = os.path.join(self.tmpdir.name, "ayeos")
        sock_path = os.path.join(sock_dir, "ayeos-debug.sock")
        srv = dbg_sock.bind_private_unix_socket(sock_path)
        try:
            self.assertEqual(stat.S_IMODE(os.lstat(sock_path).st_mode), 0o600)
            self.assertEqual(stat.S_IMODE(os.lstat(sock_dir).st_mode), 0o700)
        finally:
            srv.close()
            dbg_sock.safe_unlink_unix_socket(sock_path)

        # Refuse to unlink a regular file
        reg_file = os.path.join(self.tmpdir.name, "victim.txt")
        with open(reg_file, "w", encoding="utf-8") as fh:
            fh.write("do-not-delete")
        with self.assertRaises(RuntimeError):
            dbg_sock.prepare_unix_socket_path(reg_file)
        self.assertTrue(os.path.exists(reg_file))

        # Refuse to unlink a symlink
        sym_path = os.path.join(self.tmpdir.name, "evil.sock")
        os.symlink(reg_file, sym_path)
        with self.assertRaises(RuntimeError):
            dbg_sock.prepare_unix_socket_path(sym_path)
        self.assertTrue(os.path.islink(sym_path))
        self.assertTrue(os.path.exists(reg_file))

    def test_http_cmd_requires_strict_origin_json_content_type_and_token(self):
        tok = secrets.token_hex(32)
        body = json.dumps({"cmd": "mmio_write", "addr": "0x1000", "val": "0x1"})

        def make_post(origin=None, ctype="application/json", token=tok, sec_fetch="same-origin"):
            lines = ["POST /api/cmd HTTP/1.1", "Host: 127.0.0.1:4380"]
            if origin is not None:
                lines.append(f"Origin: {origin}")
            if sec_fetch is not None:
                lines.append(f"Sec-Fetch-Site: {sec_fetch}")
            if ctype is not None:
                lines.append(f"Content-Type: {ctype}")
            if token is not None:
                lines.append(f"X-AyeOS-Token: {token}")
            lines.append(f"Content-Length: {len(body)}")
            return ("\r\n".join(lines) + "\r\n\r\n" + body).encode("utf-8")

        # 1. Missing Origin -> 403
        r_no_orig = dbg_sock.handle_http_request(
            make_post(origin=None), session_token=tok, http_port=4380
        )
        self.assertTrue(r_no_orig.startswith(b"HTTP/1.1 403 Forbidden"))

        # 2. Evil prefix Origin (localhost.evil.com) -> 403
        r_evil_orig = dbg_sock.handle_http_request(
            make_post(origin="http://localhost.evil.com:4380"), session_token=tok, http_port=4380
        )
        self.assertTrue(r_evil_orig.startswith(b"HTTP/1.1 403 Forbidden"))

        # 3. Wrong port loopback Origin -> 403
        r_bad_port = dbg_sock.handle_http_request(
            make_post(origin="http://127.0.0.1:9999"), session_token=tok, http_port=4380
        )
        self.assertTrue(r_bad_port.startswith(b"HTTP/1.1 403 Forbidden"))

        # 4. Cross-site Sec-Fetch-Site -> 403
        r_xsite = dbg_sock.handle_http_request(
            make_post(origin="http://127.0.0.1:4380", sec_fetch="cross-site"),
            session_token=tok,
            http_port=4380,
        )
        self.assertTrue(r_xsite.startswith(b"HTTP/1.1 403 Forbidden"))

        # 5. Non-JSON Content-Type -> 415
        r_bad_ct = dbg_sock.handle_http_request(
            make_post(origin="http://127.0.0.1:4380", ctype="text/plain"),
            session_token=tok,
            http_port=4380,
        )
        self.assertTrue(r_bad_ct.startswith(b"HTTP/1.1 415 Unsupported Media Type"))

        # 6. Missing / invalid session token -> 401
        r_no_tok = dbg_sock.handle_http_request(
            make_post(origin="http://127.0.0.1:4380", token=None),
            session_token=tok,
            http_port=4380,
        )
        self.assertTrue(r_no_tok.startswith(b"HTTP/1.1 401 Unauthorized"))

        # 7. Valid Origin + Content-Type + Token reaches execute_request, which STILL blocks hw write!
        r_gated = dbg_sock.handle_http_request(
            make_post(origin="http://127.0.0.1:4380"),
            session_token=tok,
            http_port=4380,
            allow_hw_write=False,
        )
        self.assertTrue(r_gated.startswith(b"HTTP/1.1 200 OK"))
        resp_json = json.loads(r_gated.split(b"\r\n\r\n", 1)[1].decode("utf-8"))
        self.assertFalse(resp_json["ok"])
        self.assertIn("--allow-hw-write", resp_json["error"])

    def test_dangerous_hw_write_commands_gated_by_default(self):
        for cmd in ("mmio_write", "pmic_write", "pa_write", "spi_xfer", "ota_reboot"):
            res = dbg_sock.execute_request({"cmd": cmd}, allow_hw_write=False)
            self.assertFalse(res["ok"], f"{cmd} must be blocked by default")
            self.assertEqual(res.get("blocked_command"), cmd)

        # Studio HTML contains zero innerHTML
        rendered = dbg_sock.render_qwave_studio_html("a" * 64, "/run/user/1000/ayeos-debug.sock")
        self.assertNotIn("innerHTML", rendered)
        self.assertIn("a" * 64, rendered)


class TestIndexHtmlHardening(unittest.TestCase):
    def test_index_html_zero_purple_no_hardcoded_ssid_no_shell_injection(self):
        text = (REPO_ROOT / "index.html").read_text(encoding="utf-8")
        self.assertNotIn("#14082c", text.lower())
        self.assertNotIn("rgba(20, 8, 44", text.lower())
        self.assertNotIn("224_5g_P3M8", text)
        self.assertIn("#0a1220", text.lower())
        self.assertIn("shellSingleQuote", text)
        self.assertNotIn('--psk "${safePskCli}"', text)


if __name__ == "__main__":
    unittest.main()
