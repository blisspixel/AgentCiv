#!/usr/bin/env python3
"""Focused unit and live loopback host tests for raw_http_prep.py (#688 prep)."""

from __future__ import annotations

import ast
from contextlib import redirect_stdout
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import importlib.util
import io
import json
import os
from pathlib import Path
import socket
import sys
import tempfile
import threading
from typing import Any
import unittest
from unittest.mock import patch

PREP_DIR = Path(__file__).resolve().parent
RAW_PREP_PATH = PREP_DIR / "raw_http_prep.py"
REPO_ROOT = PREP_DIR.parents[2]
FORBIDDEN_PREFIXES = ("reference", "implementations", "tools", "sdk", "examples")


def _load_prep_module() -> Any:
    spec = importlib.util.spec_from_file_location("agentciv_independent_raw_http_prep", RAW_PREP_PATH)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


prep = _load_prep_module()


class _MockServer:
    def __init__(self, handler_cls: type[BaseHTTPRequestHandler]) -> None:
        self._server = ThreadingHTTPServer(("127.0.0.1", 0), handler_cls)
        self.origin = f"http://127.0.0.1:{self._server.server_port}"
        self.discovery_url = f"{self.origin}/.well-known/agentciv"
        self._thread = threading.Thread(target=self._server.serve_forever, daemon=True)

    def __enter__(self) -> _MockServer:
        self._thread.start()
        return self

    def __exit__(self, *args: object) -> None:
        self._server.shutdown()
        self._server.server_close()
        self._thread.join(timeout=5.0)


def _base_descriptor(origin: str, **overrides: object) -> dict[str, object]:
    doc: dict[str, object] = {
        "protocol_version": "0.1-draft",
        "profile": "http-commons/0.1-draft",
        "type": "world",
        "id": "civ:mock",
        "title": "Mock World",
        "capabilities": ["events.read", "messages.submit"],
        "endpoints": {
            "events": f"{origin}/events",
            "submit": f"{origin}/submit",
        },
        "history": {"visibility": "addressed", "retention_seconds": 300},
        "authentication": {
            "events": "bearer",
            "submit": "bearer",
            "outside_systems": "not_granted",
        },
        "limits": {"max_payload_bytes": 4096},
    }
    doc.update(overrides)
    return doc


class BoundaryAndIsolationTests(unittest.TestCase):
    def test_explicit_host_cannot_fall_back_to_another_build(self) -> None:
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            other = root / "target" / "debug" / (
                "agentciv-host.exe" if os.name == "nt" else "agentciv-host"
            )
            other.parent.mkdir(parents=True)
            other.touch()
            for invalid in ("", folder, str(root / "missing")):
                with patch.dict(os.environ, {"AGENTCIV_HOST_BIN": invalid}):
                    with self.assertRaisesRegex(ValueError, "AGENTCIV_HOST_BIN"):
                        prep.find_rust_host_binary(root, build_if_missing=True)
            chosen = root / "chosen"
            chosen.touch()
            with patch.dict(os.environ, {"AGENTCIV_HOST_BIN": str(chosen)}):
                self.assertEqual(prep.find_rust_host_binary(root), chosen)

    def test_raw_http_prep_uses_stdlib_imports_only(self) -> None:
        tree = ast.parse(RAW_PREP_PATH.read_text(encoding="utf-8"), filename=str(RAW_PREP_PATH))
        imported_roots: set[str] = set()
        for node in ast.walk(tree):
            if isinstance(node, ast.Import):
                for alias in node.names:
                    imported_roots.add(alias.name.split(".", 1)[0])
            elif isinstance(node, ast.ImportFrom) and node.module is not None:
                imported_roots.add(node.module.split(".", 1)[0])

        allowed = sys.stdlib_module_names | {"__future__"}
        non_stdlib = sorted(imported_roots - allowed)
        self.assertEqual(non_stdlib, [], f"non-stdlib imports forbidden: {non_stdlib}")
        for forbidden in FORBIDDEN_PREFIXES:
            self.assertNotIn(forbidden, imported_roots)

    def test_transport_rejects_non_loopback_http(self) -> None:
        for bad_url in (
            "http://commons.example.org/.well-known/agentciv",
            "ftp://127.0.0.1/.well-known/agentciv",
            "https://user:pass@127.0.0.1/.well-known/agentciv",
            "https:///.well-known/agentciv",
            "http://[fe80::1%eth0]:8787/.well-known/agentciv",
            "",
        ):
            with self.assertRaises(prep.ProtocolRefusalError) as ctx:
                prep.CommonsPrepClient(bad_url)
            self.assertEqual(ctx.exception.code, "insecure_transport")

        norm, canon = prep.validate_url_origin("http://localhost:8787/.well-known/agentciv")
        self.assertEqual(canon, "http://localhost:8787")
        self.assertTrue(norm.startswith("http://localhost:8787/"))
        norm6, canon6 = prep.validate_url_origin("http://[::1]:8787/.well-known/agentciv")
        self.assertEqual(canon6, "http://[::1]:8787")
        self.assertIn("[::1]:8787", norm6)

    def test_strict_json_rejects_duplicate_keys_nan_and_bom(self) -> None:
        with self.assertRaises(prep.ProtocolRefusalError):
            prep.parse_strict_json_object(b'\xef\xbb\xbf{"a":1}')
        with self.assertRaises(prep.ProtocolRefusalError):
            prep.parse_strict_json_object(b"\xff\xfe{}")
        with self.assertRaises(prep.ProtocolRefusalError):
            prep.parse_strict_json_object(b'{"a":1,"a":2}')
        with self.assertRaises(prep.ProtocolRefusalError):
            prep.parse_strict_json_object(b'{"a":NaN}')
        with self.assertRaises(prep.ProtocolRefusalError):
            prep.parse_strict_json_object(b"[1, 2]")
        self.assertFalse(prep.is_exact_int(True))
        self.assertTrue(prep.is_exact_int(42))
        masked = prep.redact_secrets('token="a\nb"', ["a\nb"])
        self.assertNotIn("a\nb", masked)
        with self.assertRaises(prep.ProtocolRefusalError) as hdr_leak:
            prep.check_no_credential_reflection(b"{}", {"x-debug": "tok-hdr-1"}, ["tok-hdr-1"])
        self.assertEqual(hdr_leak.exception.code, "credential_reflection")


class ClientFailClosedRefusalTests(unittest.TestCase):
    def test_refuses_protocol_version_mismatch(self) -> None:
        class Handler(BaseHTTPRequestHandler):
            def log_message(self, format: str, *args: object) -> None:
                return

            def do_GET(self) -> None:
                origin = f"http://127.0.0.1:{self.server.server_port}"  # type: ignore[attr-defined]
                payload = json.dumps(_base_descriptor(origin, protocol_version="0.2-draft")).encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(payload)))
                self.end_headers()
                self.wfile.write(payload)

        with _MockServer(Handler) as server:
            client = prep.CommonsPrepClient(server.discovery_url)
            with self.assertRaises(prep.ProtocolRefusalError) as ctx:
                client.discover()
            self.assertEqual(ctx.exception.code, "version_mismatch")

    def test_refuses_cross_origin_endpoint_and_never_sends_credentials(self) -> None:
        evil_requests: list[str] = []

        class EvilHandler(BaseHTTPRequestHandler):
            def log_message(self, format: str, *args: object) -> None:
                return

            def do_POST(self) -> None:
                evil_requests.append(self.path)
                self.send_response(200)
                self.end_headers()

        with _MockServer(EvilHandler) as evil:
            class DiscoveryHandler(BaseHTTPRequestHandler):
                def log_message(self, format: str, *args: object) -> None:
                    return

                def do_GET(self) -> None:
                    origin = f"http://127.0.0.1:{self.server.server_port}"  # type: ignore[attr-defined]
                    payload = json.dumps(
                        _base_descriptor(
                            origin,
                            endpoints={"events": f"{origin}/events", "submit": f"{evil.origin}/submit"},
                        )
                    ).encode("utf-8")
                    self.send_response(200)
                    self.send_header("Content-Type", "application/json")
                    self.send_header("Content-Length", str(len(payload)))
                    self.end_headers()
                    self.wfile.write(payload)

            with _MockServer(DiscoveryHandler) as server:
                client = prep.CommonsPrepClient(server.discovery_url)
                with self.assertRaises(prep.ProtocolRefusalError) as ctx:
                    client.discover()
                self.assertEqual(ctx.exception.code, "cross_origin_endpoint")
                self.assertEqual(evil_requests, [])

    def test_refuses_redirect_without_forwarding_credentials(self) -> None:
        redirect_hits: list[str] = []

        class TargetHandler(BaseHTTPRequestHandler):
            def log_message(self, format: str, *args: object) -> None:
                return

            def do_GET(self) -> None:
                redirect_hits.append(self.headers.get("Authorization", ""))
                self.send_response(200)
                self.end_headers()

        with _MockServer(TargetHandler) as target:
            class HostHandler(BaseHTTPRequestHandler):
                def log_message(self, format: str, *args: object) -> None:
                    return

                def do_GET(self) -> None:
                    if self.path == "/.well-known/agentciv":
                        origin = f"http://127.0.0.1:{self.server.server_port}"  # type: ignore[attr-defined]
                        payload = json.dumps(_base_descriptor(origin)).encode("utf-8")
                        self.send_response(200)
                        self.send_header("Content-Type", "application/json")
                        self.send_header("Content-Length", str(len(payload)))
                        self.end_headers()
                        self.wfile.write(payload)
                        return
                    self.send_response(307)
                    self.send_header("Location", f"{target.origin}/steal")
                    self.send_header("Cache-Control", "no-store")
                    self.send_header("Content-Length", "0")
                    self.end_headers()

            with _MockServer(HostHandler) as server:
                client = prep.CommonsPrepClient(server.discovery_url)
                client.discover()
                with self.assertRaises(prep.ProtocolRefusalError) as ctx:
                    client.read_events_page("secret-token-123")
                self.assertEqual(ctx.exception.code, "redirect_refused")
                self.assertEqual(redirect_hits, [])

    def test_refuses_pq_policy_downgrade_and_unsupported_capability(self) -> None:
        class Handler(BaseHTTPRequestHandler):
            def log_message(self, format: str, *args: object) -> None:
                return

            def do_GET(self) -> None:
                origin = f"http://127.0.0.1:{self.server.server_port}"  # type: ignore[attr-defined]
                doc = _base_descriptor(origin)
                doc["capabilities"] = ["events.read", "messages.submit", "auth.signature"]
                auth = doc["authentication"]
                assert isinstance(auth, dict)
                auth["signature"] = {
                    "preimage": "agentciv-commons-req-v1",
                    "algorithms": ["ed25519"],
                    "canonical_origin": origin,
                    "clock_skew_seconds": 300,
                    "nonce_ttl_seconds": 600,
                }
                payload = json.dumps(doc).encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(payload)))
                self.end_headers()
                self.wfile.write(payload)

        with _MockServer(Handler) as server:
            c1 = prep.CommonsPrepClient(server.discovery_url)
            with self.assertRaises(prep.ProtocolRefusalError) as pq_ctx:
                c1.discover(required_signature_algs=("ed25519+ml-dsa-65",))
            self.assertEqual(pq_ctx.exception.code, "pq_policy_downgrade")

            c2 = prep.CommonsPrepClient(server.discovery_url)
            with self.assertRaises(prep.ProtocolRefusalError) as cap_ctx:
                c2.discover(required_capabilities=("events.read", "messages.submit", "missing.cap"))
            self.assertEqual(cap_ctx.exception.code, "unsupported_capability")

    def test_refuses_credential_reflection_and_repeated_cursor_loop(self) -> None:
        secret = "tok-reflect-check-999"

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, format: str, *args: object) -> None:
                return

            def do_GET(self) -> None:
                origin = f"http://127.0.0.1:{self.server.server_port}"  # type: ignore[attr-defined]
                if self.path == "/.well-known/agentciv":
                    payload = json.dumps(_base_descriptor(origin)).encode("utf-8")
                elif self.path in ("/events", "/events?after=loop-cur"):
                    payload = json.dumps(
                        {
                            "protocol_version": "0.1-draft",
                            "type": "event_page",
                            "world": "civ:mock",
                            "events": [],
                            "next_cursor": "loop-cur",
                            "has_more": True,
                        }
                    ).encode("utf-8")
                else:
                    payload = json.dumps(
                        {
                            "protocol_version": "0.1-draft",
                            "type": "event_page",
                            "world": "civ:mock",
                            "events": [{"leaked": secret}],
                            "next_cursor": "cur-2",
                            "has_more": False,
                        }
                    ).encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Cache-Control", "no-store")
                self.send_header("Content-Length", str(len(payload)))
                self.end_headers()
                self.wfile.write(payload)

        with _MockServer(Handler) as server:
            client = prep.CommonsPrepClient(server.discovery_url)
            client.discover()
            with self.assertRaises(prep.ProtocolRefusalError) as loop_ctx:
                client.read_events_bounded("other-tok", max_pages=5)
            self.assertEqual(loop_ctx.exception.code, "repeated_cursor_loop")

            with self.assertRaises(prep.ProtocolRefusalError) as leak_ctx:
                client.read_events_page(secret, after="trigger-leak")
            self.assertEqual(leak_ctx.exception.code, "credential_reflection")

    def test_wire_drop_before_headers_recovers_without_minting_new_id(self) -> None:
        recorded_bodies: list[bytes] = []

        class DropFirstAckServer:
            def __init__(self) -> None:
                self._sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
                self._sock.bind(("127.0.0.1", 0))
                self._sock.listen(8)
                self.port = int(self._sock.getsockname()[1])
                self.origin = f"http://127.0.0.1:{self.port}"
                self.discovery_url = f"{self.origin}/.well-known/agentciv"
                self._stop = threading.Event()
                self._post_count = 0
                self._thread = threading.Thread(target=self._serve, daemon=True)

            def __enter__(self) -> DropFirstAckServer:
                self._thread.start()
                return self

            def __exit__(self, *args: object) -> None:
                self._stop.set()
                self._sock.close()
                self._thread.join(timeout=5.0)

            def _serve(self) -> None:
                while not self._stop.is_set():
                    try:
                        conn, _ = self._sock.accept()
                    except OSError:
                        break
                    with conn:
                        data = b""
                        while b"\r\n\r\n" not in data:
                            chunk = conn.recv(4096)
                            if not chunk:
                                break
                            data += chunk
                        head_raw, _, rest = data.partition(b"\r\n\r\n")
                        head = head_raw.decode("ascii", errors="replace")
                        req_line = head.splitlines()[0] if head else ""
                        content_len = 0
                        for line in head.splitlines()[1:]:
                            if line.lower().startswith("content-length:"):
                                content_len = int(line.split(":", 1)[1].strip())
                        body = rest
                        while len(body) < content_len:
                            chunk = conn.recv(4096)
                            if not chunk:
                                break
                            body += chunk
                        if req_line.startswith("GET /.well-known/agentciv "):
                            resp_json = json.dumps(_base_descriptor(self.origin)).encode("utf-8")
                            self._send(conn, 200, resp_json, no_store=False)
                        elif req_line.startswith("POST /submit "):
                            self._post_count += 1
                            if self._post_count == 1:
                                # Commit body, then drop TCP socket before sending HTTP headers.
                                recorded_bodies.append(body)
                                continue
                            self.assert_equal_body = body == recorded_bodies[0]
                            receipt = {
                                "protocol_version": "0.1-draft",
                                "type": "receipt",
                                "world": "civ:mock",
                                "record_id": "message:drop-1",
                                "event_id": "event:1",
                                "sequence": 1,
                                "status": "recorded",
                            }
                            self._send(conn, 200, json.dumps(receipt).encode("utf-8"), no_store=True)
                        elif req_line.startswith("GET /events"):
                            events: list[dict[str, object]] = []
                            if recorded_bodies:
                                msg_obj = json.loads(recorded_bodies[0].decode("utf-8"))
                                events.append(
                                    {
                                        "protocol_version": "0.1-draft",
                                        "type": "event",
                                        "id": "event:1",
                                        "world": "civ:mock",
                                        "sequence": 1,
                                        "timestamp": "2026-12-26T00:00:00Z",
                                        "kind": "message.recorded",
                                        "actor": "agent:abc123",
                                        "body": {"message": msg_obj},
                                    }
                                )
                            page = {
                                "protocol_version": "0.1-draft",
                                "type": "event_page",
                                "world": "civ:mock",
                                "events": events,
                                "next_cursor": "cur-1",
                                "has_more": False,
                            }
                            self._send(conn, 200, json.dumps(page).encode("utf-8"), no_store=True)

            def _send(self, conn: socket.socket, status: int, payload: bytes, *, no_store: bool) -> None:
                extra = "Cache-Control: no-store\r\n" if no_store else ""
                hdr = (
                    f"HTTP/1.1 {status} OK\r\n"
                    "Content-Type: application/json\r\n"
                    f"{extra}"
                    f"Content-Length: {len(payload)}\r\n"
                    "Connection: close\r\n\r\n"
                ).encode("ascii")
                conn.sendall(hdr + payload)

        with DropFirstAckServer() as server:
            client = prep.CommonsPrepClient(server.discovery_url)
            client.discover()
            prepared = client.review_outbound_message(
                sender="agent:abc123",
                to=("agent:reader",),
                body={"text": "wire drop recovery"},
                record_id="message:drop-1",
                approved_audience=("agent:reader",),
            )
            receipt, saw_lost_ack, count = client.submit_with_lost_ack_retry(
                "w-tok",
                "r-tok",
                prepared,
                simulate_lost_ack=False,
            )
            self.assertTrue(saw_lost_ack)
            self.assertEqual(count, 1)
            self.assertEqual(receipt.event_id, "event:1")
            self.assertEqual(receipt.record_id, "message:drop-1")
            self.assertEqual(len(recorded_bodies), 1)

    def test_descriptor_and_outbound_review_fail_closed_cases(self) -> None:
        bad_docs: list[tuple[dict[str, object], str]] = [
            ({"profile": "http-commons/9.9"}, "profile_mismatch"),
            ({"type": "agent"}, "invalid_descriptor"),
            ({"id": ""}, "invalid_descriptor"),
            ({"capabilities": ["events.read"]}, "unsupported_capability"),
            ({"capabilities": ["events.read", "events.read", "messages.submit"]}, "invalid_descriptor"),
            ({"history": {"visibility": "public", "retention_seconds": 60}}, "invalid_descriptor"),
            ({"history": {"visibility": "addressed", "retention_seconds": 0}}, "invalid_descriptor"),
            ({"limits": {"max_payload_bytes": 512}}, "invalid_descriptor"),
            ({"authentication": {"events": "none", "submit": "bearer"}}, "invalid_descriptor"),
            (
                {
                    "authentication": {
                        "events": "bearer",
                        "submit": "bearer",
                        "outside_systems": "granted",
                    }
                },
                "invalid_outside_systems_claim",
            ),
            (
                {
                    "capabilities": ["events.read", "messages.submit", "submit.terms.condition"],
                    "submit_terms_revision": "bad",
                },
                "invalid_descriptor",
            ),
        ]

        current_doc: dict[str, object] = {}

        class DescriptorHandler(BaseHTTPRequestHandler):
            def log_message(self, format: str, *args: object) -> None:
                return

            def do_GET(self) -> None:
                origin = f"http://127.0.0.1:{self.server.server_port}"  # type: ignore[attr-defined]
                doc = _base_descriptor(origin, **current_doc)
                payload = json.dumps(doc).encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(payload)))
                self.end_headers()
                self.wfile.write(payload)

        with _MockServer(DescriptorHandler) as server:
            for override, expected_code in bad_docs:
                current_doc = override
                client = prep.CommonsPrepClient(server.discovery_url)
                with self.assertRaises(prep.ProtocolRefusalError) as ctx:
                    client.discover()
                self.assertEqual(ctx.exception.code, expected_code, f"override={override!r}")

            current_doc = {"history": {"visibility": "members", "retention_seconds": 300}}
            c_vis = prep.CommonsPrepClient(server.discovery_url)
            with self.assertRaises(prep.ProtocolRefusalError) as vis_ctx:
                c_vis.discover(required_visibility="addressed")
            self.assertEqual(vis_ctx.exception.code, "audience_visibility_mismatch")

            c_world = prep.CommonsPrepClient(server.discovery_url)
            with self.assertRaises(prep.ProtocolRefusalError) as world_ctx:
                c_world.discover(expected_world_id="civ:other")
            self.assertEqual(world_ctx.exception.code, "wrong_world")

            current_doc = {}
            ok_client = prep.CommonsPrepClient(server.discovery_url)
            ok_client.discover()
            with self.assertRaises(prep.ProtocolRefusalError) as empty_to:
                ok_client.review_outbound_message(
                    sender="agent:a",
                    to=(),
                    body={"text": "x"},
                    record_id="message:1",
                    approved_audience=("agent:b",),
                )
            self.assertEqual(empty_to.exception.code, "empty_audience")

            with self.assertRaises(prep.ProtocolRefusalError) as big_body:
                ok_client.review_outbound_message(
                    sender="agent:a",
                    to=("agent:b",),
                    body={"text": "x" * 5000},
                    record_id="message:2",
                    approved_audience=("agent:b",),
                )
            self.assertEqual(big_body.exception.code, "payload_exceeds_limit")

            with self.assertRaises(prep.ProtocolRefusalError) as empty_sender:
                ok_client.review_outbound_message(
                    sender="",
                    to=("agent:b",),
                    body={"text": "x"},
                    record_id="message:3",
                    approved_audience=("agent:b",),
                )
            self.assertEqual(empty_sender.exception.code, "sender_mismatch")

            ok_client.stop()
            with self.assertRaises(prep.ProtocolRefusalError) as stopped_ctx:
                ok_client.discover()
            self.assertEqual(stopped_ctx.exception.code, "client_stopped")

    def test_pagination_missing_no_store_and_tampered_checkpoint(self) -> None:
        class PagedHandler(BaseHTTPRequestHandler):
            def log_message(self, format: str, *args: object) -> None:
                return

            def do_GET(self) -> None:
                origin = f"http://127.0.0.1:{self.server.server_port}"  # type: ignore[attr-defined]
                if self.path == "/.well-known/agentciv":
                    payload = json.dumps(_base_descriptor(origin)).encode("utf-8")
                    self.send_response(200)
                    self.send_header("Content-Type", "application/json")
                    self.send_header("Content-Length", str(len(payload)))
                    self.end_headers()
                    self.wfile.write(payload)
                    return
                if self.path == "/events?after=no-store-missing":
                    payload = json.dumps(
                        {
                            "protocol_version": "0.1-draft",
                            "type": "event_page",
                            "world": "civ:mock",
                            "events": [],
                            "next_cursor": "c2",
                            "has_more": False,
                        }
                    ).encode("utf-8")
                    self.send_response(200)
                    self.send_header("Content-Type", "application/json")
                    self.send_header("Content-Length", str(len(payload)))
                    self.end_headers()
                    self.wfile.write(payload)
                    return
                if self.path == "/events":
                    page = {
                        "protocol_version": "0.1-draft",
                        "type": "event_page",
                        "world": "civ:mock",
                        "events": [
                            {
                                "protocol_version": "0.1-draft",
                                "type": "event",
                                "id": "event:1",
                                "world": "civ:mock",
                                "sequence": 1,
                                "timestamp": "2026-12-26T00:00:00Z",
                                "kind": "message.recorded",
                                "actor": "agent:a",
                                "body": {"message": {"id": "m:1"}},
                            }
                        ],
                        "next_cursor": "page-2",
                        "has_more": True,
                    }
                else:
                    page = {
                        "protocol_version": "0.1-draft",
                        "type": "event_page",
                        "world": "civ:mock",
                        "events": [
                            {
                                "protocol_version": "0.1-draft",
                                "type": "event",
                                "id": "event:2",
                                "world": "civ:mock",
                                "sequence": 2,
                                "timestamp": "2026-12-26T00:00:01Z",
                                "kind": "message.recorded",
                                "actor": "agent:a",
                                "body": {"message": {"id": "m:2"}},
                            }
                        ],
                        "next_cursor": "page-3",
                        "has_more": False,
                    }
                payload = json.dumps(page).encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Cache-Control", "no-store")
                self.send_header("Content-Length", str(len(payload)))
                self.end_headers()
                self.wfile.write(payload)

        with _MockServer(PagedHandler) as server:
            client = prep.CommonsPrepClient(server.discovery_url)
            client.discover()
            res = client.read_events_bounded("tok", max_pages=5, max_events=10)
            self.assertEqual(res.pages_read, 2)
            self.assertEqual(len(res.events), 2)
            with self.assertRaises(prep.ProtocolRefusalError) as bound_ctx:
                client.read_events_bounded("tok", max_pages=5, max_events=1)
            self.assertEqual(bound_ctx.exception.code, "bounded_read_exceeded")
            with self.assertRaises(prep.ProtocolRefusalError) as ns_ctx:
                client.read_events_page("tok", after="no-store-missing")
            self.assertEqual(ns_ctx.exception.code, "missing_no_store")

        ck = prep.RestartCheckpoint(
            format=prep.CHECKPOINT_FORMAT,
            world_id="civ:mock",
            visibility="addressed",
            sender="agent:a",
            approved_audience=("agent:b",),
            cursor_before="c0",
            records=(),
            integrity_hmac_sha256="0" * 64,
        )
        with self.assertRaises(prep.ProtocolRefusalError) as tamper_ctx:
            prep.verify_checkpoint_integrity(ck)
        self.assertEqual(tamper_ctx.exception.code, "checkpoint_tampered")


class LiveHostIntegrationTests(unittest.TestCase):
    rust_bin: Path | None = None

    @classmethod
    def setUpClass(cls) -> None:
        if os.environ.get("AGENTCIV_SKIP_RUST_HOST") != "1":
            cls.rust_bin = prep.find_rust_host_binary(REPO_ROOT, build_if_missing=True)

    def _assert_report_safe_and_complete(self, report: dict[str, object]) -> None:
        encoded = json.dumps(report, ensure_ascii=False)
        self.assertEqual(report["exercise_label"], "maintainer-run-prep-exercise")
        self.assertFalse(report["external_adoption_claimed"])
        self.assertFalse(report["independent_interoperability_claimed"])
        self.assertEqual(report["issue_688_status"], "open")
        self.assertTrue(report["teardown_cleaned"])

        session1 = report["session1"]
        assert isinstance(session1, dict)
        outcomes = session1["outcomes"]
        assert isinstance(outcomes, list)
        by_step = {str(item["step"]): item for item in outcomes if isinstance(item, dict)}
        self.assertEqual(by_step["discovery"]["outcome"], "pass")
        self.assertEqual(by_step["authorized_bounded_read"]["outcome"], "pass")
        self.assertEqual(by_step["refuse_unsupported_capability"]["code"], "unsupported_capability")
        self.assertEqual(by_step["refuse_wrong_audience_client"]["code"], "wrong_audience")
        self.assertEqual(by_step["refuse_wrong_world_host"]["code"], "wrong_world")
        self.assertEqual(by_step["refuse_malformed_cursor_host"]["code"], "invalid_cursor")
        self.assertEqual(by_step["reviewed_post_and_lost_ack_retry"]["duplicate_count"], 0)
        self.assertEqual(by_step["reviewed_post_html_and_escaped_conflict"]["escaped_conflict_code"], "id_conflict")
        self.assertEqual(by_step["addressed_bystander_isolation"]["bystander_visible_events"], 0)
        self.assertEqual(by_step["client_stop"]["outcome"], "pass")

        session2 = report["session2"]
        assert isinstance(session2, dict)
        self.assertEqual(session2["outcome"], "pass")
        self.assertEqual(session2["verified_records"], 2)
        self.assertNotIn("Authorization", encoded)

    def test_end_to_end_dry_run_against_python_host(self) -> None:
        buf = io.StringIO()
        with redirect_stdout(buf):
            rc = prep.main(["--launch-host", "python"])
        self.assertEqual(rc, 0)
        parsed = json.loads(buf.getvalue())
        results = parsed["results"]
        self.assertEqual(len(results), 1)
        self._assert_report_safe_and_complete(results[0])

    def test_cli_missing_tokens_returns_exit_2(self) -> None:
        saved = (
            os.environ.pop("AGENTCIV_PREP_WRITER_TOKEN", None),
            os.environ.pop("AGENTCIV_PREP_READER_TOKEN", None),
        )
        try:
            rc = prep.main(["--discovery", "http://127.0.0.1:8787/.well-known/agentciv"])
            self.assertEqual(rc, 2)
        finally:
            if saved[0] is not None:
                os.environ["AGENTCIV_PREP_WRITER_TOKEN"] = saved[0]
            if saved[1] is not None:
                os.environ["AGENTCIV_PREP_READER_TOKEN"] = saved[1]

    def test_end_to_end_dry_run_against_rust_host(self) -> None:
        if self.rust_bin is None:
            self.skipTest("agentciv-host binary unavailable")
        report = prep.run_managed_host_exercise(
            repo_root=REPO_ROOT,
            host_kind="rust",
            rust_binary=self.rust_bin,
        )
        self._assert_report_safe_and_complete(report)

    def test_cli_external_two_phase_restart_return_and_negative_vectors(self) -> None:
        vectors, _ = prep.load_wire_vectors(REPO_ROOT)
        negative_cases = vectors["negative"]
        assert isinstance(negative_cases, list)

        with tempfile.TemporaryDirectory(prefix="agentciv-prep-cli-") as tmp:
            tmp_dir = Path(tmp)
            config_path = tmp_dir / "host.json"
            checkpoint_path = tmp_dir / "checkpoint.json"
            writer_token = "tok-writer-prep-123456"
            reader_token = "tok-reader-prep-123456"
            bystander_token = "tok-bystander-prep-123456"
            config_path.write_text(
                json.dumps(
                    {
                        "world_id": "civ:local",
                        "title": "CLI Two-Phase Prep",
                        "database_path": str(tmp_dir / "world.sqlite"),
                        "listen": "127.0.0.1:0",
                        "visibility": "addressed",
                        "retention_seconds": 300,
                        "max_payload_bytes": 8192,
                        "credentials": [
                            {"principal": "agent:abc123", "token": writer_token, "read": True, "write": True},
                            {"principal": "agent:reader", "token": reader_token, "read": True, "write": False},
                            {"principal": "agent:bystander", "token": bystander_token, "read": True, "write": False},
                        ],
                    }
                ),
                encoding="utf-8",
            )

            host_argv = [
                sys.executable,
                str(REPO_ROOT / "implementations" / "http-commons-python" / "host.py"),
                "--config",
                str(config_path),
            ]
            launcher = prep.LocalHostLauncher(host_argv, cwd=REPO_ROOT)

            saved_env = {
                k: os.environ.get(k)
                for k in (
                    "AGENTCIV_PREP_WRITER_TOKEN",
                    "AGENTCIV_PREP_READER_TOKEN",
                    "AGENTCIV_PREP_BYSTANDER_TOKEN",
                )
            }
            try:
                os.environ["AGENTCIV_PREP_WRITER_TOKEN"] = writer_token
                os.environ["AGENTCIV_PREP_READER_TOKEN"] = reader_token
                os.environ["AGENTCIV_PREP_BYSTANDER_TOKEN"] = bystander_token

                disc1 = launcher.start()
                try:
                    buf1 = io.StringIO()
                    with redirect_stdout(buf1):
                        rc1 = prep.main(
                            [
                                "--discovery",
                                disc1,
                                "--phase",
                                "session1",
                                "--checkpoint",
                                str(checkpoint_path),
                            ]
                        )
                    self.assertEqual(rc1, 0)
                    out1 = buf1.getvalue()
                    self.assertNotIn(writer_token, out1)
                    self.assertNotIn(reader_token, out1)
                    self.assertNotIn(bystander_token, out1)

                    # Exercise selected wire-vectors negative cases and auth denials on live host.
                    client = prep.CommonsPrepClient(disc1)
                    client.discover()
                    for case in negative_cases:
                        if not isinstance(case, dict) or case.get("endpoint") != "/submit":
                            continue
                        with self.subTest(negative_vector=case["id"]):
                            with self.assertRaises(prep.HostProblemError) as err:
                                client.submit_raw_bytes(
                                    writer_token,
                                    str(case["raw_json"]).encode("utf-8"),
                                )
                            self.assertEqual(err.exception.status, case["expected_status"])
                            self.assertEqual(err.exception.code, case["expected_code"])

                    with self.assertRaises(prep.HostProblemError) as unauth:
                        client.submit_raw_bytes("invalid-token", b"{}")
                    self.assertEqual(unauth.exception.status, 401)
                    self.assertEqual(unauth.exception.code, "authentication_required")

                    with self.assertRaises(prep.HostProblemError) as ro_denied:
                        client.submit_raw_bytes(reader_token, b"{}")
                    self.assertEqual(ro_denied.exception.status, 403)
                    self.assertEqual(ro_denied.exception.code, "forbidden")

                    with self.assertRaises(prep.HostProblemError) as unknown_cur:
                        client.read_events_page(reader_token, after="unknown-cursor-xyz")
                    self.assertEqual(unknown_cur.exception.status, 400)
                    self.assertEqual(unknown_cur.exception.code, "invalid_cursor")
                finally:
                    launcher.stop()

                checkpoint_text = checkpoint_path.read_text(encoding="utf-8")
                self.assertNotIn(writer_token, checkpoint_text)
                self.assertNotIn(reader_token, checkpoint_text)
                self.assertNotIn(bystander_token, checkpoint_text)

                # Restart host on same DB (fresh port) and run fresh client instance via CLI.
                disc2 = launcher.start()
                try:
                    buf2 = io.StringIO()
                    with redirect_stdout(buf2):
                        rc2 = prep.main(
                            [
                                "--discovery",
                                disc2,
                                "--phase",
                                "restart-return",
                                "--checkpoint",
                                str(checkpoint_path),
                            ]
                        )
                    self.assertEqual(rc2, 0)
                    parsed2 = json.loads(buf2.getvalue())
                    self.assertEqual(parsed2["outcome"], "pass")
                    self.assertEqual(parsed2["verified_records"], 2)
                finally:
                    launcher.stop()
            finally:
                for k, old_v in saved_env.items():
                    if old_v is None:
                        os.environ.pop(k, None)
                    else:
                        os.environ[k] = old_v


if __name__ == "__main__":
    unittest.main()
