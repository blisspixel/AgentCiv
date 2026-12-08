"""Offline tests for the read-only TLS observation probe, using canned openssl output."""
from __future__ import annotations

from collections.abc import Sequence
from datetime import datetime, timezone
from email.message import Message
from http.client import BadStatusLine
import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest import mock
from urllib.error import HTTPError, URLError

from services.bulletin import tls_probe

HYBRID_BRIEF = """Connecting to 192.0.2.10
CONNECTION ESTABLISHED
Protocol version: TLSv1.3
Ciphersuite: TLS_AES_256_GCM_SHA384
Peer certificate: CN=example.org
Hash used: SHA256
Signature type: ecdsa_secp256r1_sha256
Verification: OK
Negotiated TLS1.3 group: X25519MLKEM768
DONE
"""
CLASSICAL_BRIEF = """CONNECTION ESTABLISHED
Protocol version: TLSv1.3
Ciphersuite: TLS_AES_256_GCM_SHA384
Signature type: ecdsa_secp256r1_sha256
Verification: OK
Peer Temp Key: X25519, 253 bits
DONE
"""
TLS12_BRIEF = """CONNECTION ESTABLISHED
Protocol version: TLSv1.2
Ciphersuite: ECDHE-ECDSA-CHACHA20-POLY1305
Signature type: ecdsa_secp256r1_sha256
Verification: OK
Supported Elliptic Curve Point Formats: uncompressed
Peer Temp Key: X25519, 253 bits
DONE
"""
ALERT_BRIEF = """Connecting to 192.0.2.10
40F77DE5F97F0000:error:0A000410:SSL routines:ssl3_read_bytes:ssl/tls alert handshake failure:ssl/record/rec_layer_s3.c:918:SSL alert number 40
"""
HRR_TRACE = """Sent TLS Record
    ClientHello, Length=239
      client_version=0x303 (TLS 1.2)
Received TLS Record
Header:
  Version = TLS 1.2 (0x303)
    ServerHello, Length=84
      server_version=0x303 (TLS 1.2)
      Random:
        gmt_unix_time=0xCF21AD74
        random_bytes (len=28): E59A6111BE1D8C021E65B891C2A211167ABB8C5E079E09E2C8A8339C
      extensions, length = 12
        extension_type=key_share(51), length=2
            NamedGroup: X25519MLKEM768 (4588)

Sent TLS Record
Header:
    ClientHello, Length=1423
            NamedGroup: X25519MLKEM768 (4588)
Received TLS Record
Header:
    ServerHello, Length=1206
      Random:
        gmt_unix_time=0x1A2B3C4D
        random_bytes (len=28): 00112233445566778899AABBCCDDEEFF00112233445566778899AABB
            NamedGroup: X25519MLKEM768 (4588)
Negotiated TLS1.3 group: X25519MLKEM768
DONE
"""
NO_HRR_TRACE = """    ClientHello, Length=239
    ServerHello, Length=90
      Random:
        gmt_unix_time=0x1A2B3C4D
        random_bytes (len=28): 00112233445566778899AABBCCDDEEFF00112233445566778899AABB
            NamedGroup: ecdh_x25519 (29)
Negotiated TLS1.3 group: X25519
DONE
"""
CHAIN = """depth=0 CN=example.org
CONNECTED(00000003)
---
Certificate chain
 0 s:CN=example.org
   i:C=US, O=Example CA, CN=Issuing
   a:PKEY: EC, (prime256v1); sigalg: ecdsa-with-SHA256
   v:NotBefore: Oct  8 16:29:55 2026 GMT; NotAfter: Jan  6 17:29:42 2027 GMT
 1 s:C=US, O=Example CA, CN=Issuing
   i:C=US, O=Example CA, CN=Root
   a:PKEY: EC, (secp384r1)
---
"""
TRACE_BODY = b"fl=1\nh=example.org\nip=198.51.100.7\nts=1.0\nvisit_scheme=https\nuag=probe\nhttp=http/1.1\nloc=US\ntls=TLSv1.3\nsni=plaintext\nkex=X25519MLKEM768\nkex=ignored-duplicate\n"
FIXED_NOW = datetime(2026, 12, 2, 11, 0, 0, 123456, tzinfo=timezone.utc)


class FakeOpenSsl:
    def __init__(self, version: str = "OpenSSL 3.6.5 29 Sep 2026", version_code: int = 0) -> None:
        self.version = version
        self.version_code = version_code
        self.calls: list[list[str]] = []

    def __call__(self, argv: Sequence[str], timeout: float) -> tuple[int, str]:
        args = list(argv)
        self.calls.append(args)
        if args[1] == "version":
            return self.version_code, self.version
        if "-trace" in args:
            return 0, HRR_TRACE
        if "-tls1_2" in args:
            return 0, TLS12_BRIEF
        if "SecP256r1MLKEM768" in args:
            return 1, ALERT_BRIEF
        if "X25519" in args:
            return 0, CLASSICAL_BRIEF
        if "-brief" in args:
            return 0, HYBRID_BRIEF
        return 0, CHAIN


def fake_fetch(url: str, timeout: float) -> tuple[int, bytes]:
    return 200, TRACE_BODY


class ParserTests(unittest.TestCase):
    def test_brief_hybrid_classical_tls12_and_alert(self) -> None:
        hybrid = tls_probe.parse_brief(0, HYBRID_BRIEF)
        self.assertEqual(hybrid, {"established": True, "protocol": "TLSv1.3", "ciphersuite": "TLS_AES_256_GCM_SHA384",
                                  "key_exchange_group": "X25519MLKEM768", "peer_signature_type": "ecdsa_secp256r1_sha256",
                                  "verification": "OK", "alert": None})
        self.assertEqual(tls_probe.parse_brief(0, CLASSICAL_BRIEF)["key_exchange_group"], "X25519")
        self.assertEqual(tls_probe.parse_brief(0, TLS12_BRIEF)["protocol"], "TLSv1.2")
        refused = tls_probe.parse_brief(1, ALERT_BRIEF)
        self.assertFalse(refused["established"])
        self.assertEqual(refused["alert"], 40)
        self.assertIsNone(refused["key_exchange_group"])
        # A nonzero exit after a printed handshake is not treated as established.
        self.assertFalse(tls_probe.parse_brief(1, HYBRID_BRIEF)["established"])
        # OpenSSL prints "Verification error:" when verification fails; do not report established.
        self_signed = HYBRID_BRIEF.replace("Verification: OK", "Verification error: self-signed certificate")
        failed_verify = tls_probe.parse_brief(0, self_signed)
        self.assertFalse(failed_verify["established"])
        self.assertEqual(failed_verify["verification"], "error: self-signed certificate")
        self.assertIsNone(failed_verify["key_exchange_group"])

    def test_negotiated_group_fallbacks(self) -> None:
        self.assertEqual(tls_probe.negotiated_group("Server Temp Key: ECDH, prime256v1, 256 bits\n"), "ECDH")
        self.assertIsNone(tls_probe.negotiated_group("nothing here\n"))

    def test_hello_retry_detection_uses_the_rfc8446_random(self) -> None:
        retry = tls_probe.parse_handshake_trace(0, HRR_TRACE)
        self.assertEqual(retry, {"established": True, "client_hello_count": 2, "hello_retry_request": True,
                                 "hello_retry_group": "X25519MLKEM768", "key_exchange_group": "X25519MLKEM768"})
        direct = tls_probe.parse_handshake_trace(0, NO_HRR_TRACE)
        self.assertFalse(direct["hello_retry_request"])
        self.assertIsNone(direct["hello_retry_group"])
        self.assertEqual(direct["client_hello_count"], 1)
        self.assertFalse(tls_probe.parse_handshake_trace(1, "")["established"])
        no_group = HRR_TRACE.replace("            NamedGroup: X25519MLKEM768 (4588)\n\nSent", "\nSent")
        self.assertIsNone(tls_probe.parse_handshake_trace(0, no_group)["hello_retry_group"])
        # Real OpenSSL classical TLS 1.3 trace prints Peer Temp Key rather than Negotiated TLS1.3 group.
        classical_trace = (
            "    ClientHello, Length=239\n"
            "    ServerHello, Length=90\n"
            "      Random:\n"
            "        gmt_unix_time=0x1A2B3C4D\n"
            "        random_bytes (len=28): 00112233445566778899AABBCCDDEEFF00112233445566778899AABB\n"
            "Peer Temp Key: X25519, 253 bits\n"
            "DONE\n"
        )
        classical_res = tls_probe.parse_handshake_trace(0, classical_trace)
        self.assertTrue(classical_res["established"])
        self.assertEqual(classical_res["key_exchange_group"], "X25519")
        # HRR random appearing without any ServerHello must not raise IndexError.
        orphan_hrr = (
            "    ClientHello, Length=239\n"
            "        gmt_unix_time=0xCF21AD74\n"
            "        random_bytes (len=28): E59A6111BE1D8C021E65B891C2A211167ABB8C5E079E09E2C8A8339C\n"
        )
        orphan_res = tls_probe.parse_handshake_trace(1, orphan_hrr)
        self.assertFalse(orphan_res["hello_retry_request"])
        self.assertFalse(orphan_res["established"])

    def test_chain_and_trace_parsing(self) -> None:
        chain = tls_probe.parse_chain("   i:orphan line before any certificate\n" + CHAIN)
        self.assertEqual(len(chain), 2)
        self.assertEqual(chain[0]["public_key"], "EC, (prime256v1)")
        self.assertEqual(chain[0]["signature_algorithm"], "ecdsa-with-SHA256")
        self.assertEqual(chain[0]["issuer"], "C=US, O=Example CA, CN=Issuing")
        self.assertIsNone(chain[1]["signature_algorithm"])
        trace = tls_probe.parse_cdn_trace(TRACE_BODY)
        self.assertEqual(trace, {"visit_scheme": "https", "http": "http/1.1", "tls": "TLSv1.3", "sni": "plaintext", "kex": "X25519MLKEM768"})
        self.assertNotIn("ip", trace)
        self.assertNotIn("loc", trace)

    def test_openssl_version_and_host_validation(self) -> None:
        self.assertEqual(tls_probe.parse_openssl_version("OpenSSL 3.6.5 29 Sep 2026"), (3, 6))
        self.assertIsNone(tls_probe.parse_openssl_version("LibreSSL 4.1.0"))
        self.assertEqual(tls_probe.host_value("AgentCiv.io"), "agentciv.io")
        for bad in ("https://agentciv.io", "agentciv.io:443", "localhost", "user@agentciv.io", "agentciv.io/path", "-x.io"):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                tls_probe.host_value(bad)


class ObserveTests(unittest.TestCase):
    def test_full_observation_and_summary(self) -> None:
        runner = FakeOpenSsl()
        record = tls_probe.observe("example.org", 443, runner, fake_fetch, lambda: FIXED_NOW)
        self.assertEqual(record["observed_at"], "2026-12-02T11:00:00Z")
        self.assertEqual(record["format"], tls_probe.RECORD_FORMAT)
        self.assertEqual(record["summary"], {
            "default_key_exchange_group": "X25519MLKEM768",
            "default_is_hybrid_pq": True,
            "hybrid_only_client_accepted": True,
            "classical_only_client_accepted": True,
            "p256_hybrid_only_client_accepted": False,
            "hello_retry_request_for_hybrid": True,
            "tls1_2_accepted": True,
            "tls1_2_key_exchange_group": "X25519",
            "leaf_public_key": "EC, (prime256v1)",
            "leaf_signature_algorithm": "ecdsa-with-SHA256",
            "trace_kex": "X25519MLKEM768",
        })
        handshakes = [call for call in runner.calls if call[1] == "s_client"]
        self.assertEqual(len(handshakes), len(tls_probe.BRIEF_PROBES) + 2)
        for call in handshakes:
            self.assertEqual(
                call[2:9],
                [
                    "-connect",
                    "example.org:443",
                    "-servername",
                    "example.org",
                    "-verify_hostname",
                    "example.org",
                    "-verify_return_error",
                ],
            )
            self.assertIn("-4", call)

    def test_family_any_and_six(self) -> None:
        for family, flag in (("any", None), ("6", "-6")):
            runner = FakeOpenSsl()
            record = tls_probe.observe("example.org", 8443, runner, None, lambda: FIXED_NOW, family)
            self.assertEqual(record["address_family"], family)
            self.assertIsNone(record["cdn_trace"])
            self.assertIsNone(record["summary"]["trace_kex"])
            for call in runner.calls[1:]:
                self.assertNotIn("-4", call)
                if flag is not None:
                    self.assertIn(flag, call)

    def test_old_or_missing_openssl_is_skipped_without_handshakes(self) -> None:
        for runner in (FakeOpenSsl("OpenSSL 3.0.13 30 Jan 2024"), FakeOpenSsl("openssl: executable not found", 127), FakeOpenSsl("LibreSSL 4.1.0")):
            record = tls_probe.observe("example.org", 443, runner, fake_fetch, lambda: FIXED_NOW)
            self.assertIn("skipped", record)
            self.assertNotIn("probes", record)
            self.assertEqual(len(runner.calls), 1)

    def test_trace_failures_are_recorded_not_raised(self) -> None:
        def refused(url: str, timeout: float) -> tuple[int, bytes]:
            raise URLError("refused")

        record = tls_probe.observe("example.org", 443, FakeOpenSsl(), refused, lambda: FIXED_NOW)
        self.assertEqual(record["cdn_trace_error"], "URLError")
        self.assertIsNone(record["cdn_trace"])
        record = tls_probe.observe("example.org", 443, FakeOpenSsl(), lambda url, timeout: (404, b""), lambda: FIXED_NOW)
        self.assertEqual(record["cdn_trace_error"], "status 404")
        self.assertIsNone(record["summary"]["trace_kex"])

        def bad_http(url: str, timeout: float) -> tuple[int, bytes]:
            raise BadStatusLine("bad")

        record = tls_probe.observe("example.org", 443, FakeOpenSsl(), bad_http, lambda: FIXED_NOW)
        self.assertEqual(record["cdn_trace_error"], "BadStatusLine")
        self.assertIsNone(record["cdn_trace"])

        with self.assertRaises(ValueError):
            tls_probe.observe("https://evil.org", 443, FakeOpenSsl(), None, lambda: FIXED_NOW)
        with self.assertRaises(ValueError):
            tls_probe.observe("example.org", 0, FakeOpenSsl(), None, lambda: FIXED_NOW)

    def test_empty_chain_summary(self) -> None:
        class NoChain(FakeOpenSsl):
            def __call__(self, argv: Sequence[str], timeout: float) -> tuple[int, str]:
                code, text = super().__call__(argv, timeout)
                return (1, "") if text == CHAIN else (code, text)

        record = tls_probe.observe("example.org", 443, NoChain(), None, lambda: FIXED_NOW)
        self.assertEqual(record["certificate_chain"], [])
        self.assertIsNone(record["summary"]["leaf_public_key"])


class CommandAndFetchTests(unittest.TestCase):
    def test_run_command_success_missing_and_timeout(self) -> None:
        completed = subprocess.CompletedProcess(["openssl"], 0, b"out\n", b"err\n")
        with mock.patch("subprocess.run", return_value=completed) as run:
            self.assertEqual(tls_probe.run_command(["openssl", "version"], 3.0), (0, "out\nerr\n"))
            self.assertIs(run.call_args.kwargs["stdin"], subprocess.DEVNULL)
            self.assertEqual(run.call_args.kwargs["timeout"], 3.0)
        with mock.patch("subprocess.run", side_effect=FileNotFoundError):
            self.assertEqual(tls_probe.run_command(["openssl"], 1.0)[0], 127)
        with mock.patch("subprocess.run", side_effect=subprocess.TimeoutExpired("openssl", 1.0)):
            code, text = tls_probe.run_command(["openssl"], 1.0)
            self.assertEqual(code, 124)
            self.assertIn("timed out", text)

    def test_fetch_url_success_and_http_error(self) -> None:
        response = mock.MagicMock()
        response.__enter__.return_value = response
        response.status = 200
        response.read.return_value = TRACE_BODY
        opener = mock.MagicMock()
        opener.open.return_value = response
        with mock.patch.object(tls_probe, "build_opener", return_value=opener):
            self.assertEqual(tls_probe.fetch_url("https://example.org/cdn-cgi/trace", 2.0), (200, TRACE_BODY))
        request = opener.open.call_args.args[0]
        self.assertEqual(request.get_method(), "GET")
        self.assertEqual(request.get_header("User-agent"), tls_probe.CONTROL_AGENT)
        response.read.assert_called_once_with(tls_probe.TRACE_MAX_BYTES + 1)
        response.read.return_value = b"x" * (tls_probe.TRACE_MAX_BYTES + 1)
        with mock.patch.object(tls_probe, "build_opener", return_value=opener):
            with self.assertRaises(ValueError):
                tls_probe.fetch_url("https://example.org/cdn-cgi/trace", 2.0)
        opener.open.side_effect = HTTPError("https://example.org/cdn-cgi/trace", 403, "Forbidden", Message(), io.BytesIO(b""))
        with mock.patch.object(tls_probe, "build_opener", return_value=opener):
            self.assertEqual(tls_probe.fetch_url("https://example.org/cdn-cgi/trace", 2.0), (403, b""))

    def test_redirects_are_not_followed(self) -> None:
        handler = tls_probe.NoRedirect()
        # getattr keeps mypy from rejecting a test of a method typed to return None.
        self.assertIsNone(getattr(handler, "redirect_request")(mock.MagicMock(), None, 301, "Moved", {}, "https://elsewhere.example/"))


class MainTests(unittest.TestCase):
    def test_main_writes_output_and_returns_zero(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory) / "record.json"
            stdout = io.StringIO()
            with mock.patch("sys.stdout", stdout):
                code = tls_probe.main(["--host", "example.org", "--output", str(output)], FakeOpenSsl(), fake_fetch, lambda: FIXED_NOW)
            self.assertEqual(code, 0)
            self.assertEqual(json.loads(output.read_text(encoding="utf-8")), json.loads(stdout.getvalue()))

    def test_main_no_trace_and_skip_and_invalid_input(self) -> None:
        def no_fetch(url: str, timeout: float) -> tuple[int, bytes]:
            raise AssertionError("trace must not be fetched")

        with mock.patch("sys.stdout", io.StringIO()) as stdout:
            self.assertEqual(tls_probe.main(["--host", "example.org", "--no-trace"], FakeOpenSsl(), no_fetch, lambda: FIXED_NOW), 0)
            self.assertIsNone(json.loads(stdout.getvalue())["cdn_trace"])
        with mock.patch("sys.stdout", io.StringIO()), mock.patch("sys.stderr", io.StringIO()) as stderr:
            self.assertEqual(tls_probe.main(["--host", "example.org"], FakeOpenSsl("OpenSSL 1.1.1w"), fake_fetch, lambda: FIXED_NOW), 2)
            self.assertIn("skipped", stderr.getvalue())
        with mock.patch("sys.stderr", io.StringIO()) as stderr:
            self.assertEqual(tls_probe.main(["--host", "https://example.org"], FakeOpenSsl(), fake_fetch), 1)
            self.assertIn("host must be", stderr.getvalue())
        with mock.patch("sys.stderr", io.StringIO()) as stderr:
            self.assertEqual(tls_probe.main(["--host", "example.org", "--port", "0"], FakeOpenSsl(), fake_fetch), 1)
            self.assertIn("port", stderr.getvalue())
        if os.name == "posix":
            with tempfile.TemporaryDirectory() as directory:
                victim = Path(directory) / "victim.json"
                victim.write_text("keep-me", encoding="utf-8")
                link = Path(directory) / "out.json"
                link.symlink_to(victim)
                with mock.patch("sys.stderr", io.StringIO()) as stderr:
                    code = tls_probe.main(
                        ["--host", "example.org", "--output", str(link)],
                        FakeOpenSsl(),
                        fake_fetch,
                        lambda: FIXED_NOW,
                    )
                self.assertEqual(code, 1)
                self.assertIn("symlink", stderr.getvalue())
                self.assertEqual(victim.read_text(encoding="utf-8"), "keep-me")


if __name__ == "__main__":
    unittest.main()
