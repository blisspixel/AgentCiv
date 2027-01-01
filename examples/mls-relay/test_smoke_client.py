#!/usr/bin/env python3
"""Unit and live loopback integration tests for `examples/mls-relay/smoke_client.py`."""
from __future__ import annotations

import ast
import contextlib
import copy
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import io
import json
import os
from pathlib import Path
import ssl
import subprocess
import sys
import tempfile
import threading
from typing import Any
import unittest
from unittest import mock
from urllib.error import URLError
import urllib.request

sys.path.insert(0, str(Path(__file__).resolve().parent))
import smoke_client  # noqa: E402
import visit_via_rust  # noqa: E402

REPO_ROOT = Path(__file__).resolve().parents[2]
CANONICAL_LOOPBACK_PATH = REPO_ROOT / "examples" / "participants" / "loopback.py"


def _find_agentciv_host_binary() -> Path | None:
    env_bin = os.environ.get("AGENTCIV_HOST_BIN")
    if env_bin:
        candidate = Path(env_bin)
        if candidate.is_file() and os.access(candidate, os.X_OK):
            return candidate

    target_dir = Path(os.environ.get("CARGO_TARGET_DIR", str(REPO_ROOT / "target")))
    for profile in ("debug", "release"):
        candidate = target_dir / profile / "agentciv-host"
        if candidate.is_file() and os.access(candidate, os.X_OK):
            return candidate
    return None


class _MockServer:
    def __init__(self, handler_cls: type[BaseHTTPRequestHandler]) -> None:
        self._server = ThreadingHTTPServer(("127.0.0.1", 0), handler_cls)
        self.origin = f"http://127.0.0.1:{self._server.server_port}"
        self._thread = threading.Thread(target=self._server.serve_forever, daemon=True)

    def __enter__(self) -> _MockServer:
        self._thread.start()
        return self

    def __exit__(self, *args: object) -> None:
        self._server.shutdown()
        self._server.server_close()
        self._thread.join(timeout=5.0)


class OriginValidationTests(unittest.TestCase):
    def test_accepts_loopback_origins(self) -> None:
        self.assertEqual(
            smoke_client.validate_loopback_origin("http://127.0.0.1:8788"),
            "http://127.0.0.1:8788",
        )
        self.assertEqual(
            smoke_client.validate_loopback_origin("http://localhost:8788/"),
            "http://localhost:8788",
        )
        self.assertEqual(
            smoke_client.validate_loopback_origin("http://[::1]:8788"),
            "http://[::1]:8788",
        )
        self.assertEqual(
            smoke_client.validate_loopback_origin("http://127.0.0.1:80"),
            "http://127.0.0.1",
        )

    def test_rejects_non_loopback_and_malformed_origins(self) -> None:
        bad_origins = [
            "",
            "https://127.0.0.1:8788",
            "https://agentciv.io",
            "http://example.com:8788",
            "http://0.0.0.0:8788",
            "http://user:pass@127.0.0.1:8788",
            "http://127.0.0.1:8788/mls/v1/info",
            "http://127.0.0.1:8788?foo=bar",
            "http://127.0.0.1:8788#frag",
            "http://127.0.0.1:0",
            "http://127.0.0.1:",
            "http://[::1]:",
            "http://127.0.0.1:080",
            "http://127.0.0.1:99999",
            "http://127.0.0.1:8788\n",
            "http://127.0.0.1:8788|extra",
            "http://\u00e9:8788",
            "http://:8788",
        ]
        for origin in bad_origins:
            with self.subTest(origin=origin):
                with self.assertRaises(ValueError):
                    smoke_client.validate_loopback_origin(origin)


class MerkleVerificationTests(unittest.TestCase):
    def test_merkle_root_and_consistency_proof_edges(self) -> None:
        empty = smoke_client.merkle_root_hash([])
        self.assertEqual(empty, smoke_client.EMPTY_ROOT_HASH)
        self.assertTrue(
            smoke_client.verify_consistency_proof(0, 0, empty, empty, [])
        )
        self.assertFalse(
            smoke_client.verify_consistency_proof(0, 0, b"\x00" * 32, empty, [])
        )
        self.assertFalse(
            smoke_client.verify_consistency_proof(2, 1, empty, empty, [])
        )

        leaves = [
            smoke_client.ciphertext_leaf_hash(hashlib.sha256(f"msg-{i}".encode()).digest())
            for i in range(4)
        ]
        root1 = smoke_client.merkle_root_hash(leaves[:1])
        root2 = smoke_client.merkle_root_hash(leaves[:2])
        root3 = smoke_client.merkle_root_hash(leaves[:3])
        root4 = smoke_client.merkle_root_hash(leaves[:4])

        self.assertTrue(smoke_client.verify_consistency_proof(0, 3, empty, root3, []))
        self.assertTrue(smoke_client.verify_consistency_proof(2, 2, root2, root2, []))
        self.assertFalse(smoke_client.verify_consistency_proof(1, 3, root1, root3, []))

        # Proof from 1 -> 3: sibling leaves[1], then leaves[2].
        self.assertTrue(
            smoke_client.verify_consistency_proof(1, 3, root1, root3, [leaves[1], leaves[2]])
        )
        # Tampered root fails.
        tampered = bytes([root3[0] ^ 0xFF]) + root3[1:]
        self.assertFalse(
            smoke_client.verify_consistency_proof(1, 3, root1, tampered, [leaves[1], leaves[2]])
        )
        # Proof from 3 -> 4 (non-power-of-two first_size): [leaves[2], leaves[3], root2].
        self.assertTrue(
            smoke_client.verify_consistency_proof(
                3, 4, root3, root4, [leaves[2], leaves[3], root2]
            )
        )
        # Extra proof element fails sn == 0 check.
        self.assertFalse(
            smoke_client.verify_consistency_proof(
                1, 3, root1, root3, [leaves[1], leaves[2], leaves[3]]
            )
        )

    def test_leaf_hash_requires_32_byte_digest(self) -> None:
        with self.assertRaises(ValueError):
            smoke_client.ciphertext_leaf_hash(b"short")
        valid = b"\x00" * 32
        self.assertFalse(smoke_client.verify_consistency_proof(1, 2, b"short", valid, [valid]))
        self.assertFalse(smoke_client.verify_consistency_proof(1, 2, valid, b"short", [valid]))
        self.assertFalse(smoke_client.verify_consistency_proof(1, 2, valid, valid, [b"short"]))
        with self.assertRaises(ValueError):
            smoke_client.merkle_root_hash([b"short"])
        for bad_timeout in (0, -1.0, float("nan"), float("inf"), True):
            with self.assertRaises(ValueError):
                smoke_client.http_json_request("http://127.0.0.1:8788", "GET", "/mls/v1/info", timeout=bad_timeout)
        with self.assertRaises(smoke_client.SmokeClientError):
            smoke_client._read_bounded_json(io.BytesIO(b'{"a":1,"a":2}'))
        with self.assertRaises(smoke_client.SmokeClientError):
            smoke_client._read_bounded_json(io.BytesIO(b'{"a":NaN}'))
        with self.assertRaises(smoke_client.SmokeClientError):
            smoke_client._decode_hex_32("A" * 64, "upper")
        with self.assertRaises(smoke_client.SmokeClientError):
            smoke_client._decode_hex_32("00 " * 32, "spaces")


class TransportSecurityTests(unittest.TestCase):
    def test_refuses_redirects(self) -> None:
        class RedirectHandler(BaseHTTPRequestHandler):
            def do_GET(self) -> None:
                self.send_response(302)
                self.send_header("Location", "http://127.0.0.1:9/elsewhere")
                self.send_header("Content-Type", "application/json")
                body = json.dumps({"redirect": True}).encode("utf-8")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, fmt: str, *args: object) -> None:
                return

        with _MockServer(RedirectHandler) as srv:
            res = smoke_client.http_json_request(srv.origin, "GET", "/mls/v1/info")
            self.assertEqual(res.status, 302)

    def test_caps_oversized_response_body(self) -> None:
        class OversizedHandler(BaseHTTPRequestHandler):
            def do_GET(self) -> None:
                body = b'{"data":"' + (b"x" * 2048) + b'"}'
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, fmt: str, *args: object) -> None:
                return

        with _MockServer(OversizedHandler) as srv:
            with self.assertRaises(smoke_client.SmokeClientError) as ctx:
                smoke_client.http_json_request(
                    srv.origin,
                    "GET",
                    "/mls/v1/info",
                    max_response_bytes=512,
                )
            self.assertIn("byte cap", str(ctx.exception))

    def test_rejects_invalid_json_and_handles_http_error(self) -> None:
        class ErrorHandler(BaseHTTPRequestHandler):
            def do_GET(self) -> None:
                if self.path == "/bad-json":
                    body = b"not-json"
                    self.send_response(200)
                else:
                    body = json.dumps(
                        {"code": "writes_disabled", "status": 503}
                    ).encode("utf-8")
                    self.send_response(503)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, fmt: str, *args: object) -> None:
                return

        with _MockServer(ErrorHandler) as srv:
            err_res = smoke_client.http_json_request(srv.origin, "GET", "/mls/v1/info")
            self.assertEqual(err_res.status, 503)
            self.assertEqual(err_res.body["code"], "writes_disabled")

            with self.assertRaises(smoke_client.SmokeClientError):
                smoke_client.http_json_request(srv.origin, "GET", "/bad-json")

    def test_cli_fails_cleanly_when_writes_disabled(self) -> None:
        class ClosedRelayHandler(BaseHTTPRequestHandler):
            def do_GET(self) -> None:
                body = json.dumps(
                    {
                        "profile": smoke_client.PROFILE_ID,
                        "writes_enabled": False,
                        "supported_ciphersuites": [smoke_client.PQ_CIPHERSUITE],
                    }
                ).encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Cache-Control", "no-store")
                self.send_header("X-Content-Type-Options", "nosniff")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, fmt: str, *args: object) -> None:
                return

        with _MockServer(ClosedRelayHandler) as srv:
            stderr_buf = io.StringIO()
            with contextlib.redirect_stderr(stderr_buf):
                rc = smoke_client.main(["--origin", srv.origin])
            self.assertEqual(rc, 1)
            payload = json.loads(stderr_buf.getvalue())
            self.assertEqual(payload["outcome"], "error")
            self.assertIn("writes_enabled", payload["detail"])


class LiveLoopbackRelayTests(unittest.TestCase):
    def test_full_lifecycle_against_real_agentciv_host_binary(self) -> None:
        binary = _find_agentciv_host_binary()
        if binary is None:
            self.skipTest("compiled agentciv-host binary not found in target/")

        with tempfile.TemporaryDirectory(prefix="agentciv-mls-smoke-") as tmpdir:
            db_path = Path(tmpdir) / "relay.sqlite"
            proc = subprocess.Popen(
                [
                    str(binary),
                    "mls-relay",
                    "--db",
                    str(db_path),
                    "--host",
                    "127.0.0.1",
                    "--port",
                    "0",
                    "--retention-seconds",
                    "3600",
                    "--writes-enabled",
                ],
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
            )
            try:
                assert proc.stdout is not None
                ready_line = proc.stdout.readline().strip()
                self.assertTrue(ready_line, "expected JSON readiness line from agentciv-host")
                ready: dict[str, Any] = json.loads(ready_line)
                self.assertEqual(ready["outcome"], "serving")
                self.assertEqual(ready["profile"], smoke_client.PROFILE_ID)
                self.assertTrue(ready["writes_enabled"])
                self.assertEqual(ready["retention_seconds"], 3600)
                origin = str(ready["origin"])

                stdout_buf = io.StringIO()
                with contextlib.redirect_stdout(stdout_buf):
                    rc = smoke_client.main(["--origin", origin, "--prefix", "pylive"])
                self.assertEqual(rc, 0)
                summary = json.loads(stdout_buf.getvalue())
                self.assertEqual(summary["outcome"], "ok")
                self.assertEqual(summary["profile"], smoke_client.PROFILE_ID)
                self.assertEqual(summary["tree_size"], 3)
                self.assertTrue(summary["consistency_verified"])
                self.assertEqual(summary["checks_passed"], 11)
            finally:
                proc.terminate()
                try:
                    proc.wait(timeout=5.0)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait(timeout=5.0)
                if proc.stdout is not None:
                    proc.stdout.close()
                if proc.stderr is not None:
                    proc.stderr.close()


def _handler_definitions(path: Path) -> list[str]:
    """`_https_context` and `DeferredHTTPSHandler` from one file, docstrings removed."""
    found: list[str] = []
    for node in ast.parse(path.read_text(encoding="utf-8")).body:
        if isinstance(node, (ast.FunctionDef, ast.ClassDef)) and node.name in {"_https_context", "DeferredHTTPSHandler"}:
            node = copy.deepcopy(node)
            for inner in ast.walk(node):
                if (isinstance(inner, (ast.FunctionDef, ast.ClassDef)) and inner.body
                        and isinstance(inner.body[0], ast.Expr) and isinstance(inner.body[0].value, ast.Constant)
                        and isinstance(inner.body[0].value.value, str)):
                    inner.body = inner.body[1:]
            found.append(ast.dump(node))
    return found


class _Stop(Exception):
    pass


class _InfoHandler(BaseHTTPRequestHandler):
    def do_GET(self) -> None:
        body = b'{"ok":true}'
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, fmt: str, *args: object) -> None:
        return


class TrustStoreTests(unittest.TestCase):
    """Loopback HTTP must not load the TLS trust store.

    Since Python 3.12 a default `build_opener()` loads the system trust store
    when it is built, and this client builds one opener per relay request.
    """

    def test_loopback_http_requests_never_load_the_trust_store(self) -> None:
        refused = AssertionError("the trust store was loaded for a plain http request")
        with _MockServer(_InfoHandler) as srv:
            with mock.patch.object(ssl.SSLContext, "load_default_certs", side_effect=refused) as load:
                for _ in range(3):
                    res = smoke_client.http_json_request(srv.origin, "GET", "/mls/v1/info")
                    self.assertEqual((res.status, res.body), (200, {"ok": True}))
        load.assert_not_called()

    def test_opener_defers_the_https_handler_and_bypasses_proxies(self) -> None:
        with mock.patch.object(smoke_client, "build_opener", side_effect=_Stop) as build:
            with self.assertRaises(_Stop):
                smoke_client.http_json_request("http://127.0.0.1:1", "GET", "/mls/v1/info")
        self.assertIn(smoke_client.DeferredHTTPSHandler, build.call_args.args)
        self.assertIsInstance(build.call_args.args[0], urllib.request.ProxyHandler)
        self.assertEqual(build.call_args.args[0].proxies, {})

    def test_https_handler_still_verifies_with_one_context_loaded_on_first_use(self) -> None:
        smoke_client._https_context.cache_clear()
        self.addCleanup(smoke_client._https_context.cache_clear)
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), smoke_client.DeferredHTTPSHandler)
        real = ssl.SSLContext.load_default_certs
        with _MockServer(_InfoHandler) as srv:
            https = "https://" + srv.origin.removeprefix("http://")
            with mock.patch.object(ssl.SSLContext, "load_default_certs", autospec=True, side_effect=real) as load:
                for _ in range(2):
                    # The listener speaks plain HTTP, so the TLS handshake fails before any request is sent.
                    with self.assertRaises(URLError):
                        opener.open(https + "/mls/v1/info", timeout=5)
        self.assertEqual(load.call_count, 1)
        context = smoke_client._https_context()
        self.assertEqual(context.verify_mode, ssl.CERT_REQUIRED)
        self.assertTrue(context.check_hostname)

    def test_handler_matches_the_shared_loopback_helper(self) -> None:
        mine = _handler_definitions(Path(smoke_client.__file__))
        self.assertEqual(len(mine), 2)
        self.assertEqual(mine, _handler_definitions(CANONICAL_LOOPBACK_PATH))


@unittest.skipUnless(os.name == "posix", "passphrase-fd requires Unix")
class VisitViaRustTests(unittest.TestCase):
    def test_malformed_relay_address_or_disabled_writes_refused_before_init(self) -> None:
        for url, enabled in [
            ("http://127.0.0.1:99999", True),
            ("http://127.0.0.1:1/path", True),
            ("http://example.org:443", True),
            ("http://127.0.0.1:1", False),
        ]:
            self.exercise(origin=url, enabled=enabled)
            self.assertEqual(self.steps, [])

    def test_visit_checks_attestation_before_sending_and_confirms_departure(self) -> None:
        self.exercise()
        self.assertEqual(self.steps, [
            "init", "init", "publish-key-package", "create-group", "add", "join",
            "receive", "send", "receive", "leave", "receive", "update", "show",
        ])

    def test_downgrade_and_wrong_readback_fail_closed(self) -> None:
        self.exercise(policy="off")
        self.assertNotIn("send", self.steps)
        self.exercise(text="private-sentinel")
        self.assertEqual(self.steps[-2:], ["send", "receive"])
        for sent, received in [(5, 6), (None, None), (True, True), (1, True), (0, 0)]:
            self.exercise(sent=sent, received=received)
            self.assertEqual(self.steps[-2:], ["send", "receive"])
        self.exercise(fail=True)
        self.assertEqual(self.steps, ["init"])

    def exercise(
        self, *, origin: str = "http://127.0.0.1:1234", enabled: bool = True,
        policy: str = "required", text: str = "hello", fail: bool = False,
        sent: object = 5, received: object = 5,
    ) -> None:
        # Public synthetic responses only. This tests the Python driver, not MLS.
        self.steps: list[str] = []
        temporary: list[Path] = []
        ready = {"outcome": "serving", "profile": smoke_client.PROFILE_ID,
                 "writes_enabled": enabled, "origin": origin}
        attestation = {"pq_attestation": {"outcome": "sent"}}
        group = {
            "members": ["alice", "bob"],
            "ciphersuite": {"name": "MLS_128_MLKEM768X25519_AES128GCM_SHA256_Ed25519"},
            "pq_authentication": {"policy": policy, "unverified": [], "verified": [{"principal": "bob"}]},
        }
        responses = iter([
            {"outcome": "created", "state_at_rest": {"protection": "encrypted"}},
            {"outcome": "created", "state_at_rest": {"protection": "encrypted"}},
            {"outcome": "published"}, {"outcome": "created"},
            {"outcome": "committed", **attestation}, {"outcome": "joined", **attestation},
            {"outcome": "received", "events": [{"kind": "pq_attestation", "sender": "bob"}], "group": group},
            {"outcome": "sent", "seq": sent},
            {"outcome": "received", "events": [
                {"kind": "pq_attestation", "sender": "alice"},
                {"kind": "application", "sender": "alice", "sender_pq_verified": True, "text": text,
                 "content_trust": "untrusted_peer_text", "seq": received},
            ]},
            {"outcome": "left"},
            {"outcome": "received", "events": [{"kind": "leave_proposal", "sender": "bob"}]},
            {"outcome": "committed"},
            {"outcome": "state", "group": {"members": ["alice"]}},
        ])

        passwords: dict[str, bytes] = {}

        def invoke(args: list[str | Path], **kwargs: Any) -> subprocess.CompletedProcess[bytes]:
            self.steps.append(str(args[1]))
            temporary.append(kwargs["cwd"])
            self.assertEqual(args[4:6], ["--passphrase-fd", "0"])
            secret = kwargs["input"]
            self.assertTrue(bool(secret))
            member = Path(args[3]).name
            self.assertTrue(passwords.setdefault(member, secret) == secret)
            self.assertEqual(len(set(passwords.values())), len(passwords))
            self.assertEqual(set(kwargs["env"]), {"HOME", "TMPDIR"})
            self.assertEqual(kwargs["stderr"], subprocess.DEVNULL)
            if fail:
                raise subprocess.CalledProcessError(1, "private-sentinel")
            return subprocess.CompletedProcess(args, 0, json.dumps(next(responses)).encode())

        read, write = os.pipe()
        with (
            os.fdopen(read, "rb") as line,
            os.fdopen(write, "wb") as sender,
            mock.patch.object(Path, "is_file", return_value=True),
            mock.patch.object(subprocess, "Popen") as launch,
            mock.patch.object(subprocess, "run", side_effect=invoke),
            contextlib.redirect_stdout(io.StringIO()) as out,
            contextlib.redirect_stderr(io.StringIO()) as err,
        ):
            sender.write(json.dumps(ready).encode() + b"\n")
            sender.flush()
            relay = launch.return_value.__enter__.return_value
            relay.stdout = line
            relay.poll.return_value = None
            status = visit_via_rust.main(["private-sentinel"])
            relay.kill.assert_called_once()
        expected = enabled and origin.endswith(":1234") and policy == "required" and text == "hello" and not fail
        expected = expected and sent == 5 and received == 5
        self.assertEqual(status, 0 if expected else 1)
        self.assertEqual(err.getvalue(), "")
        self.assertNotIn("private-sentinel", out.getvalue())
        self.assertTrue(all(not directory.exists() for directory in temporary))


if __name__ == "__main__":
    unittest.main()
