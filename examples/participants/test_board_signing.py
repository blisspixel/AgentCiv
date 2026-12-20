"""Exercise the board's credential boundary with disposable keys and rooms."""
from __future__ import annotations

import io
import json
import os
import secrets
import sys
import tempfile
import unittest
from collections.abc import Mapping
from pathlib import Path
from typing import Any
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "http-commons"))
import board
import sign_request as signer
import test_sign_request as fixtures
import walk

WORLD = "civ:signed-board"
ORIGIN = "http://127.0.0.1:8787"
AUTHOR = "agent:writer"
OTHER = "agent:reader"


class Trace(board.Transport):
    def __init__(self, discovery: bytes | None = None) -> None:
        super().__init__(timeout=30)
        self.discovery = discovery
        self.sent: list[tuple[str, bytes | None, dict[str, str]]] = []
        self.lose_one = self.throttle = False

    def request(self, method: str, url: str, *, token: str | None = None, body: bytes | None = None,
                headers: Mapping[str, str] | None = None) -> tuple[int, bytes]:
        assert token is None
        if url.endswith(board.DISCOVERY_PATH):
            assert method == "GET" and not headers
            if self.discovery is not None:
                return 200, self.discovery
        else:
            assert headers and "Authorization" not in headers
            assert all(name in headers for name in signer.HEADER_NAMES)
            self.sent.append((method, body, dict(headers)))
            if self.throttle:
                self.throttle = False
                self.retry_after = 0
                return 429, b"{}"
            if self.discovery is not None:
                return 200, b"{}"
        response = super().request(method, url, body=body, headers=headers)
        if method == "POST" and self.lose_one:
            self.lose_one = False
            raise board.SendUncertain
        return response


def descriptor(origin: str, world: str, **changes: object) -> bytes:
    signature = {"canonical_origin": origin, "algorithms": [signer.ED25519], "preimage": signer.DOMAIN, **changes}
    return json.dumps({"type": "world", "id": world, "profile": board.PROFILE, "capabilities": ["auth.signature"],
        "endpoints": {"events": origin + "/events", "submit": origin + "/submit"},
        "authentication": {"signature": signature}}).encode()


class BoardSigning(unittest.TestCase):
    def setUp(self) -> None:
        root = tempfile.TemporaryDirectory()
        self.addCleanup(root.cleanup)
        self.root = Path(root.name)
        self.path = self.root / "client.json"
        self.key_path = self.root / "private.json"
        self.state = self.root / "state"
        self.config: dict[str, Any] = {"origin": ORIGIN, "world": WORLD, "principal": AUTHOR,
            "members": [AUTHOR, OTHER], "key_file": self.key_path.name}
        self.vectors = fixtures.vectors()
        self.key = fixtures.request_key(self.vectors["keys"][0])
        self.configure(self.key)

    def configure(self, key: signer.RequestKey, **changes: object) -> None:
        self.key_path.write_text(fixtures.key_file_text(key), encoding="utf-8")
        self.key_path.chmod(0o600)
        self.path.write_text(json.dumps({**self.config, **changes}), encoding="utf-8")

    def invoke(self, trace: Trace, *args: str) -> dict[str, Any]:
        out = io.StringIO()
        board.main(["--config", str(self.path), "--state-dir", str(self.state), "--json", *args],
                   transport=trace, stdout=out)
        self.assertNotIn(self.key_path.name, out.getvalue())
        self.assertNotIn("private_key_b64", out.getvalue())
        result: dict[str, Any] = json.loads(out.getvalue())
        return result

    def test_client_refusals_before_discovery(self) -> None:
        for changes in ({"token": "unused"}, {"token": None}, {"key_file": ""},
                        {"key_not_after": "2026-02-31T00:00:00Z"},
                        {"key_not_after": "1969-12-31T23:59:59Z"}, {"key_file": 1}):
            self.configure(self.key, **changes)
            with self.assertRaises(board.BoardError) as error:
                board.load_client(self.path)
            self.assertEqual(error.exception.code, "invalid_client_file")
        self.path.write_text('{"token":"x","token":"y"}', encoding="utf-8")
        with self.assertRaises(board.BoardError):
            board.load_client(self.path)
        self.configure(self.key)
        if os.name == "posix":
            self.key_path.chmod(0o644)
            with self.assertRaises(board.BoardError) as error:
                board.load_client(self.path)
            self.assertEqual(error.exception.code, "key_file_permissions_too_open")
            self.key_path.chmod(0o600)
        self.key_path.write_bytes(b"broken")
        with self.assertRaises(board.BoardError):
            board.load_client(self.path)
        self.key_path.unlink()
        with self.assertRaises(board.BoardError):
            board.load_client(self.path)

    def test_wrong_binding_algorithm_domain_or_expiry_sends_nothing(self) -> None:
        for change, code in (({"algorithms": [signer.COMPOSITE]}, "signing_not_offered"),
                             ({"preimage": "other"}, "signing_not_offered"),
                             ({"canonical_origin": "https://elsewhere.invalid"}, "canonical_origin_mismatch")):
            trace = Trace(descriptor(ORIGIN, WORLD, **change))
            self.assertEqual(self.invoke(trace, "new")["code"], code)
            self.assertEqual(trace.sent, [])
        self.configure(self.key, key_not_after="2000-01-01T00:00:00Z")
        trace = Trace(descriptor(ORIGIN, WORLD))
        self.assertEqual(self.invoke(trace, "new")["code"], "key_expired")
        self.assertEqual(trace.sent, [])

    def test_expiry_includes_the_final_second_and_rechecks_on_retry(self) -> None:
        self.configure(self.key, key_not_after="2030-01-01T00:00:00Z")
        trace = Trace(descriptor(ORIGIN, WORLD))
        trace.throttle = True
        session = board.Session(board.load_client(self.path), self.state, trace)
        with patch.object(session.clock, "now", side_effect=[1893456000, 1893456001]):
            with self.assertRaises(board.BoardError) as caught:
                session.authorized("GET", ORIGIN + "/events")
        self.assertEqual(caught.exception.code, "key_expired")
        self.assertEqual(len(trace.sent), 1)

    def test_signed_request_vector_uses_exact_target_and_body(self) -> None:
        origin = self.vectors["host"]["canonical_origin"]
        request = self.vectors["cases"][0]["signer"]
        key = fixtures.request_key(fixtures.vector_key(self.vectors, request["key"]))
        self.assertEqual(key.alg, signer.ED25519)
        self.configure(key, origin=origin, world=request["world"])
        trace = Trace(descriptor(origin, request["world"]))
        session = board.Session(board.load_client(self.path), self.state, trace)
        with patch.object(session.clock, "now", return_value=int(request["ts"])), \
                patch.object(secrets, "token_hex", return_value=request["nonce"]):
            session.authorized(request["method"], origin + request["target"], body=request["body_utf8"].encode())
        self.assertEqual(trace.sent[0][2]["X-AgentCiv-Sig"], request["signature_b64"])

    def test_pacing_renews_nonce_and_keeps_condition(self) -> None:
        trace = Trace(descriptor(ORIGIN, WORLD))
        trace.throttle = True
        session = board.Session(board.load_client(self.path), self.state, trace)
        with self.assertRaises(board.BoardError):
            session.authorized("GET", ORIGIN + "/events", headers={"authorization": "blocked"})
        session.authorized("POST", ORIGIN + "/submit", body=b"exact", headers={"AgentCiv-If-Prefix-Cursor": "c"})
        self.assertEqual([item[1] for item in trace.sent], [b"exact", b"exact"])
        self.assertEqual(len({item[2]["X-AgentCiv-Nonce"] for item in trace.sent}), 2)
        for _, _, headers in trace.sent:
            self.assertEqual(headers["AgentCiv-If-Prefix-Cursor"], "c")
        with patch.object(signer, "sign_request", side_effect=signer.SigningError("signing_failed")):
            self.assertEqual(self.invoke(trace, "new")["code"], "signing_failed")
        self.assertEqual(len(trace.sent), 2)

    def test_signed_post_read_retry_and_refusal_on_both_hosts(self) -> None:
        rust = walk.build_rust_binaries("agentciv-host")["agentciv-host"]
        for label in ("python", "rust"):
            with self.subTest(host=label):
                config = self.root / f"{label}.json"
                self.state = self.root / f"state-{label}"
                config.write_text(json.dumps({
                    "world_id": WORLD, "title": "Test room", "database_path": str(self.root / f"{label}.sqlite"),
                    "listen": "127.0.0.1:0", "visibility": "members", "retention_seconds": 86400,
                    "max_payload_bytes": 4096, "credentials": [
                        {"principal": AUTHOR, "read": True, "write": True, "public_keys": [self.key.registration()]},
                        {"principal": OTHER, "read": True, "write": False, "token": "fixture-reader"}],
                }), encoding="utf-8")
                host = walk.start_host(walk.python_argv(config) if label == "python" else [str(rust), "--config", str(config)])
                try:
                    self.check_host(walk.wait_until_ready(host))
                finally:
                    walk.stop_host(host)

    def check_host(self, origin: str) -> None:
        self.configure(self.key, origin=origin)
        trace = Trace()
        self.assertEqual(self.invoke(trace, "welcome")["authentication"]["method"], "signed_request")
        self.assertEqual(trace.sent, [])
        self.assertEqual(self.invoke(trace, "new")["command"], "new")
        args = ("post", "--all", "--text", "Exact words", "--if-unchanged")
        shown = self.invoke(trace, *args)
        self.assertEqual(shown.get("outcome"), "preview", shown)
        trace.lose_one = True
        result = self.invoke(trace, *args, "--confirm", shown["confirm"])
        self.assertEqual(result.get("outcome"), "recorded", result)
        sent = [(body, headers) for method, body, headers in trace.sent if method == "POST"]
        self.assertEqual(len(sent), 2)
        self.assertEqual(sent[0][0], sent[1][0])
        self.assertNotEqual(sent[0][1]["X-AgentCiv-Nonce"], sent[1][1]["X-AgentCiv-Nonce"])
        recorded = self.invoke(trace, "read", result["event_id"], "--peek")
        self.assertIn("Exact words", json.dumps(recorded))
        self.assertNotIn("Exact words", json.dumps(self.invoke(trace, "new")))
        for file in self.state.glob("*.json"):
            data = file.read_text(encoding="utf-8")
            self.assertNotIn("X-AgentCiv-Sig", data)
            self.assertNotIn(self.key_path.name, data)
        self.configure(fixtures.request_key(self.vectors["keys"][-1]), origin=origin)
        self.assertEqual(self.invoke(trace, "new")["code"], "authentication_required")
        if signer.ml_dsa_available():
            self.configure(fixtures.request_key(self.vectors["keys"][2]), origin=origin)
            before = len(trace.sent)
            self.assertEqual(self.invoke(trace, "new")["code"], "signing_not_offered")
            self.assertEqual(len(trace.sent), before)
