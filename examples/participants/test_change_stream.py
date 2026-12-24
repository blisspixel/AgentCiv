"""Tests for the Python and Rust `events.changes` clients across both loopback hosts (`#539`)."""

from __future__ import annotations

from collections.abc import Callable
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
from pathlib import Path
import secrets
import subprocess
import sys
import tempfile
import threading
import unittest

ROOT = Path(__file__).resolve().parents[2]
PARTICIPANTS_DIR = Path(__file__).resolve().parent
HTTP_COMMONS_DIR = ROOT / "examples" / "http-commons"
sys.path.insert(0, str(PARTICIPANTS_DIR))
sys.path.insert(0, str(HTTP_COMMONS_DIR))

import change_stream as cs  # noqa: E402
import collaboration as client  # noqa: E402
import local_participant as wire  # noqa: E402
import mock_collaboration as mock  # noqa: E402
import walk  # noqa: E402

JsonObject = dict[str, object]
WORLD = "civ:change-stream-test"
WRITER = "agent:changes-writer"
READER = "agent:changes-reader"
HIDDEN = "agent:changes-hidden"


def _world_config(path: Path, tokens: dict[str, str], visibility: str = "addressed") -> None:
    mock.save(
        path,
        {
            "world_id": WORLD,
            "title": "Change stream test world",
            "database_path": str(path.with_suffix(".sqlite")),
            "listen": "127.0.0.1:0",
            "visibility": visibility,
            "retention_seconds": 86400,
            "max_payload_bytes": 16384,
            "credentials": [
                {"principal": name, "token": token, "read": True, "write": name != READER}
                for name, token in tokens.items()
            ],
        },
    )


def _collaborate(origin: str, token: str, record: JsonObject) -> JsonObject:
    disc = wire.discover(origin)
    endpoints = disc["endpoints"]
    assert isinstance(endpoints, dict)
    endpoint = str(endpoints["collaborate"])
    status, raw = wire.exchange("POST", endpoint, token=token, body=json.dumps(record).encode("utf-8"))
    if status != 200:
        raise AssertionError(f"collaborate failed: status={status}")
    receipt = json.loads(raw.decode("utf-8"))
    assert isinstance(receipt, dict)
    return receipt


def _run_python_cli(*args: str) -> tuple[int, JsonObject]:
    proc = subprocess.run(
        [sys.executable, str(PARTICIPANTS_DIR / "change_stream.py"), *args],
        cwd=ROOT,
        capture_output=True,
        text=True,
        timeout=40,
        check=False,
    )
    return proc.returncode, json.loads(proc.stdout)


def _run_rust_cli(binary: Path, *args: str) -> tuple[int, JsonObject]:
    proc = subprocess.run(
        [str(binary), "changes", *args],
        cwd=ROOT,
        capture_output=True,
        text=True,
        timeout=40,
        check=False,
    )
    output = proc.stdout if proc.returncode == 0 else proc.stderr
    return proc.returncode, json.loads(output)


def _discovery_doc(origin: str, world: str = WORLD, *, with_changes: bool = True, changes_url: str | None = None) -> JsonObject:
    caps = ["events.read", "messages.submit"]
    endpoints: JsonObject = {"events": f"{origin}/events", "submit": f"{origin}/submit"}
    if with_changes:
        caps.append("events.changes")
        endpoints["changes"] = changes_url or f"{origin}/changes"
    return {
        "protocol_version": "0.1-draft",
        "type": "world",
        "profile": "http-commons/0.1-draft",
        "id": world,
        "title": "Mock Change World",
        "capabilities": caps,
        "endpoints": endpoints,
        "history": {"visibility": "addressed", "retention_seconds": 86400},
        "authentication": {"events": "bearer", "submit": "bearer"},
        "limits": {"max_payload_bytes": 16384},
    }


def _event_doc(world: str = WORLD, event_id: str = "event:1", kind: str = "message.recorded", body: JsonObject | None = None) -> JsonObject:
    return {
        "protocol_version": "0.1-draft",
        "type": "event",
        "id": event_id,
        "world": world,
        "sequence": 1,
        "timestamp": "2026-12-01T00:00:00Z",
        "kind": kind,
        "actor": WRITER,
        "body": body if body is not None else {"message": {"text": "ok"}},
    }


def _serve_replies(
    make_replies: Callable[[str], list[tuple[int, dict[str, str], bytes]]],
) -> tuple[str, threading.Thread, list[str]]:
    seen_paths: list[str] = []
    replies_box: list[tuple[int, dict[str, str], bytes]] = []

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self) -> None:
            idx = len(seen_paths)
            seen_paths.append(self.path)
            status, hdrs, body = replies_box[idx]
            self.send_response(status)
            for name, val in hdrs.items():
                self.send_header(name, val)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, format: str, *args: object) -> None:
            return

    server = HTTPServer(("127.0.0.1", 0), Handler)
    port = int(server.server_address[1])
    origin = f"http://127.0.0.1:{port}"
    replies_box.extend(make_replies(origin))

    def worker() -> None:
        try:
            for _ in replies_box:
                server.handle_request()
        finally:
            server.server_close()

    thread = threading.Thread(target=worker, daemon=True)
    thread.start()
    return origin, thread, seen_paths


class LiveHostChangeStreamTests(unittest.TestCase):
    host_bin: Path
    reader_bin: Path

    @classmethod
    def setUpClass(cls) -> None:
        binaries = walk.build_rust_binaries("agentciv-host", "agentciv-reader")
        cls.host_bin = binaries["agentciv-host"]
        cls.reader_bin = binaries["agentciv-reader"]

    def test_pagination_withdrawal_isolation_and_cross_language_parity_on_both_hosts(self) -> None:
        for host_kind in ("python", "rust"):
            with self.subTest(host=host_kind), tempfile.TemporaryDirectory(prefix="agentciv-chg-") as tmpdir:
                tmp = Path(tmpdir)
                tokens = {
                    WRITER: secrets.token_urlsafe(24),
                    READER: secrets.token_urlsafe(24),
                    HIDDEN: secrets.token_urlsafe(24),
                }
                world_cfg = tmp / "world.json"
                _world_config(world_cfg, tokens, "addressed")
                argv = walk.python_argv(world_cfg) if host_kind == "python" else [str(self.host_bin), "--config", str(world_cfg)]
                running = walk.start_host(argv)
                try:
                    origin = walk.wait_until_ready(running)

                    # Seed one visible artifact revision, 100 padding messages (>1 page on /changes), and one hidden artifact.
                    art_receipt = _collaborate(
                        origin,
                        tokens[WRITER],
                        {
                            "protocol_version": "0.1-draft",
                            "type": "artifact_revision",
                            "id": "submission:visible-1",
                            "world": WORLD,
                            "from": WRITER,
                            "to": [READER],
                            "artifact_id": "artifact:shared",
                            "media_type": "application/json",
                            "body": {"text": "initial shared draft"},
                        },
                    )
                    for i in range(100):
                        wire.record_message(
                            origin,
                            tokens[WRITER],
                            WRITER,
                            [READER],
                            text=f"note {i}",
                            message_id=f"message:pad-{i}",
                        )
                    _collaborate(
                        origin,
                        tokens[HIDDEN],
                        {
                            "protocol_version": "0.1-draft",
                            "type": "artifact_revision",
                            "id": "submission:hidden-1",
                            "world": WORLD,
                            "from": HIDDEN,
                            "to": [HIDDEN],
                            "artifact_id": "artifact:secret",
                            "media_type": "application/json",
                            "body": {"text": "secret sentinel"},
                        },
                    )

                    events_page = wire.read_page(origin, tokens[READER])
                    events_cursor = str(events_page["next_cursor"])

                    reader_cfg_path = tmp / "reader.json"
                    reader_cfg_path.write_text(
                        json.dumps({"origin": origin, "token": tokens[READER], "world": WORLD}),
                        encoding="utf-8",
                    )

                    py_code, py_first = _run_python_cli("--config", str(reader_cfg_path))
                    rs_code, rs_first = _run_rust_cli(self.reader_bin, str(reader_cfg_path))
                    self.assertEqual(py_code, 0)
                    self.assertEqual(rs_code, 0)
                    self.assertEqual(py_first["world"], WORLD)
                    self.assertEqual(py_first["changes"], rs_first["changes"])
                    self.assertEqual(len(py_first["changes"]), 101)  # type: ignore[arg-type]
                    py_rep = client.object_value(py_first["report"])
                    rs_rep = client.object_value(rs_first["report"])
                    for field in ("pages", "entries", "recorded", "withdrawn", "redacted", "reached_end", "scope", "copying_permission"):
                        self.assertEqual(py_rep[field], rs_rep[field])
                    self.assertEqual(py_rep["pages"], 2)
                    self.assertEqual(py_rep["entries"], 101)
                    self.assertEqual(py_rep["recorded"], 101)
                    self.assertEqual(py_rep["withdrawn"], 0)
                    self.assertTrue(py_rep["reached_end"])

                    py_prev = tmp / "py_first.json"
                    rs_prev = tmp / "rs_first.json"
                    py_prev.write_text(json.dumps(py_first), encoding="utf-8")
                    rs_prev.write_text(json.dumps(rs_first), encoding="utf-8")

                    # Withdraw visible artifact and resume both clients.
                    _collaborate(
                        origin,
                        tokens[WRITER],
                        {
                            "protocol_version": "0.1-draft",
                            "type": "withdrawal",
                            "id": "submission:withdraw-visible",
                            "world": WORLD,
                            "from": WRITER,
                            "target_from": WRITER,
                            "artifact_id": "artifact:shared",
                            "revision": 1,
                        },
                    )
                    py_code, py_second = _run_python_cli("--config", str(reader_cfg_path), "--previous", str(py_prev))
                    rs_code, rs_second = _run_rust_cli(self.reader_bin, str(reader_cfg_path), str(rs_prev))
                    self.assertEqual(py_code, 0)
                    self.assertEqual(rs_code, 0)
                    py_changes = py_second["changes"]
                    rs_changes = rs_second["changes"]
                    assert isinstance(py_changes, list) and isinstance(rs_changes, list)
                    self.assertEqual(len(py_changes), 1)
                    self.assertEqual(len(rs_changes), 1)
                    py_entry = client.object_value(py_changes[0])
                    rs_entry = client.object_value(rs_changes[0])
                    self.assertEqual(py_entry["change"], "withdrawn")
                    self.assertEqual(rs_entry["change"], "withdrawn")
                    self.assertEqual(py_entry["event_id"], art_receipt["event_id"])
                    self.assertEqual(py_entry["sequence"], art_receipt["sequence"])
                    self.assertEqual(py_entry["kind"], "artifact.withdrawn")
                    self.assertEqual(json.loads(str(py_entry["event_json"]))["body"], {})
                    self.assertEqual(json.loads(str(rs_entry["event_json"]))["body"], {})
                    self.assertEqual(client.object_value(py_second["report"])["withdrawn"], 1)
                    self.assertEqual(client.object_value(rs_second["report"])["withdrawn"], 1)

                    # Idle resume preserves cursor cleanly.
                    py_prev2 = tmp / "py_second.json"
                    rs_prev2 = tmp / "rs_second.json"
                    py_prev2.write_text(json.dumps(py_second), encoding="utf-8")
                    rs_prev2.write_text(json.dumps(rs_second), encoding="utf-8")
                    py_code, py_idle = _run_python_cli("--config", str(reader_cfg_path), "--previous", str(py_prev2))
                    rs_code, rs_idle = _run_rust_cli(self.reader_bin, str(reader_cfg_path), str(rs_prev2))
                    self.assertEqual(py_code, 0)
                    self.assertEqual(rs_code, 0)
                    self.assertEqual(py_idle["changes"], [])
                    self.assertEqual(rs_idle["changes"], [])
                    self.assertEqual(py_idle["next_cursor"], py_second["next_cursor"])
                    self.assertEqual(rs_idle["next_cursor"], rs_second["next_cursor"])

                    # Hidden withdrawal leaves READER's cursor unchanged with zero entries.
                    _collaborate(
                        origin,
                        tokens[HIDDEN],
                        {
                            "protocol_version": "0.1-draft",
                            "type": "withdrawal",
                            "id": "submission:withdraw-hidden",
                            "world": WORLD,
                            "from": HIDDEN,
                            "target_from": HIDDEN,
                            "artifact_id": "artifact:secret",
                            "revision": 1,
                        },
                    )
                    py_code, py_after_hidden = _run_python_cli("--config", str(reader_cfg_path), "--previous", str(py_prev2))
                    self.assertEqual(py_code, 0)
                    self.assertEqual(py_after_hidden["changes"], [])
                    self.assertEqual(py_after_hidden["next_cursor"], py_second["next_cursor"])

                    # Cross-feed rejection: /events cursor cannot be used on /changes.
                    with self.assertRaises(cs.ChangeStreamError) as ctx:
                        cs.read_changes(cs.load_config(reader_cfg_path), after=events_cursor)
                    self.assertEqual(ctx.exception.code, "invalid_cursor")
                    json_cursor_path = tmp / "events_cur.json"
                    json_cursor_path.write_text(
                        json.dumps({"world": WORLD, "next_cursor": events_cursor}),
                        encoding="utf-8",
                    )
                    rs_fail_code, rs_fail = _run_rust_cli(self.reader_bin, str(reader_cfg_path), str(json_cursor_path))
                    self.assertEqual(rs_fail_code, 1)
                    self.assertEqual(rs_fail["code"], "invalid_cursor")
                finally:
                    walk.stop_host(running)


class FailurePathChangeStreamTests(unittest.TestCase):
    def test_status_codes_headers_reflection_budgets_and_spans(self) -> None:
        token = "secret-bearer-changes-xyz"
        hdr_json = {"Content-Type": "application/json", "Cache-Control": "no-store"}
        hdr_prob = {"Content-Type": "application/problem+json", "Cache-Control": "no-store"}

        cases: list[tuple[str, Callable[[str], list[tuple[int, dict[str, str], bytes]]], str]] = [
            (
                "changes_unsupported",
                lambda o: [(200, {"Content-Type": "application/json"}, json.dumps(_discovery_doc(o, with_changes=False)).encode())],
                "changes_unsupported",
            ),
            (
                "invalid_cursor_400",
                lambda o: [
                    (200, {"Content-Type": "application/json"}, json.dumps(_discovery_doc(o)).encode()),
                    (400, hdr_prob, b'{"code":"invalid_cursor"}'),
                ],
                "invalid_cursor",
            ),
            (
                "auth_401",
                lambda o: [
                    (200, {"Content-Type": "application/json"}, json.dumps(_discovery_doc(o)).encode()),
                    (401, hdr_prob, b"{}"),
                ],
                "authentication_required",
            ),
            (
                "forbidden_403",
                lambda o: [
                    (200, {"Content-Type": "application/json"}, json.dumps(_discovery_doc(o)).encode()),
                    (403, hdr_prob, b"{}"),
                ],
                "forbidden",
            ),
            (
                "expired_410",
                lambda o: [
                    (200, {"Content-Type": "application/json"}, json.dumps(_discovery_doc(o)).encode()),
                    (410, hdr_prob, b"{}"),
                ],
                "cursor_expired",
            ),
            (
                "capacity_429",
                lambda o: [
                    (200, {"Content-Type": "application/json"}, json.dumps(_discovery_doc(o)).encode()),
                    (429, hdr_prob, b"{}"),
                ],
                "cursor_capacity",
            ),
            (
                "missing_no_store",
                lambda o: [
                    (200, {"Content-Type": "application/json"}, json.dumps(_discovery_doc(o)).encode()),
                    (200, {"Content-Type": "application/json"}, json.dumps({"protocol_version": "0.1-draft", "type": "change_page", "world": WORLD, "changes": [], "next_cursor": "c1", "has_more": False}).encode()),
                ],
                "cache_control",
            ),
            (
                "escaped_secret_reflection",
                lambda o: [
                    (200, {"Content-Type": "application/json"}, json.dumps(_discovery_doc(o)).encode()),
                    (200, hdr_json, (f'{{"protocol_version":"0.1-draft","type":"change_page","world":"{WORLD}","changes":[],"next_cursor":"\\u0073ecret-bearer-changes-xyz","has_more":false}}').encode()),
                ],
                "credential_reflection",
            ),
            (
                "tombstone_non_empty_body",
                lambda o: [
                    (200, {"Content-Type": "application/json"}, json.dumps(_discovery_doc(o)).encode()),
                    (200, hdr_json, json.dumps({"protocol_version": "0.1-draft", "type": "change_page", "world": WORLD, "changes": [{"change": "redacted", "changed_at": "2026-12-01T00:05:00Z", "event": _event_doc(kind="event.redacted", body={"leak": "nope"})}], "next_cursor": "c1", "has_more": False}).encode()),
                ],
                "invalid_change_page",
            ),
            (
                "cursor_conflict",
                lambda o: [
                    (200, {"Content-Type": "application/json"}, json.dumps(_discovery_doc(o)).encode()),
                    (200, hdr_json, json.dumps({"protocol_version": "0.1-draft", "type": "change_page", "world": WORLD, "changes": [], "next_cursor": "same", "has_more": True}).encode()),
                    (200, hdr_json, json.dumps({"protocol_version": "0.1-draft", "type": "change_page", "world": WORLD, "changes": [], "next_cursor": "same", "has_more": True}).encode()),
                ],
                "cursor_conflict",
            ),
            (
                "preset_after_endpoint",
                lambda o: [(200, {"Content-Type": "application/json"}, json.dumps(_discovery_doc(o, changes_url=f"{o}/changes?after=bad")).encode())],
                "invalid_endpoint",
            ),
            (
                "cross_origin_endpoint",
                lambda o: [(200, {"Content-Type": "application/json"}, json.dumps(_discovery_doc(o, changes_url="http://127.0.0.1:9/changes")).encode())],
                "invalid_endpoint",
            ),
        ]

        for label, builder, expected in cases:
            with self.subTest(case=label):
                origin, thread, _ = _serve_replies(builder)
                cfg = cs.Config(origin=origin, token=token, world=WORLD)
                with self.assertRaises(cs.ChangeStreamError) as ctx:
                    cs.read_changes(cfg)
                self.assertEqual(ctx.exception.code, expected)
                thread.join(timeout=5)

    def test_budgets_exact_span_preservation_and_cli_error_output(self) -> None:
        token = "cli-secret-token"
        raw_ev = '{  "protocol_version":"0.1-draft",  "type":"event",  "id":"event:span",  "world":"' + WORLD + '",  "sequence":1,  "timestamp":"2026-12-01T00:00:00Z",  "kind":"charter.changed",  "actor":"agent:op",  "body":{"charter":{"version":1}},  "note":"keep \\u0077hitespace" }'
        origin, thread, seen = _serve_replies(
            lambda o: [
                (200, {"Content-Type": "application/json"}, json.dumps(_discovery_doc(o)).encode()),
                (200, {"Content-Type": "application/json", "Cache-Control": "no-store"}, f'{{"protocol_version":"0.1-draft","type":"change_page","world":"{WORLD}","changes":[{{"change":"recorded","changed_at":"2026-12-01T00:00:00Z","event":{raw_ev}}}],"next_cursor":"c1","has_more":false}}'.encode()),
            ]
        )
        res = cs.read_changes(cs.Config(origin=origin, token=token, world=WORLD))
        thread.join(timeout=5)
        self.assertEqual(seen, ["/.well-known/agentciv", "/changes"])
        changes = res["changes"]
        assert isinstance(changes, list)
        self.assertEqual(client.object_value(changes[0])["event_json"], raw_ev)

        # Offline resume checks
        cfg = cs.Config(origin=origin, token=token, world=WORLD)
        for bad_resume in (
            "{bad",
            json.dumps({"world": "other", "next_cursor": "c1"}),
            json.dumps({"world": WORLD, "next_cursor": ""}),
            json.dumps({"world": WORLD, "next_cursor": token}),
        ):
            with self.assertRaises(cs.ChangeStreamError) as ctx:
                cs.resume_changes(cfg, bad_resume)
            self.assertEqual(ctx.exception.code, "invalid_resume")

        # Page limit check + CLI failure redacts secret
        lim_origin, lim_thread, _ = _serve_replies(
            lambda o: [
                (200, {"Content-Type": "application/json"}, json.dumps(_discovery_doc(o)).encode()),
                (200, {"Content-Type": "application/json", "Cache-Control": "no-store"}, json.dumps({"protocol_version": "0.1-draft", "type": "change_page", "world": WORLD, "changes": [], "next_cursor": "c1", "has_more": True}).encode()),
            ]
        )
        with tempfile.TemporaryDirectory() as tmpdir:
            cfg_file = Path(tmpdir) / "cfg.json"
            cfg_file.write_text(
                json.dumps(
                    {
                        "origin": lim_origin,
                        "token": token,
                        "world": WORLD,
                        "budgets": {"max_pages": 1},
                    }
                ),
                encoding="utf-8",
            )
            code, payload = _run_python_cli("--config", str(cfg_file))
            lim_thread.join(timeout=5)
            self.assertEqual(code, 1)
            self.assertEqual(payload, {"outcome": "failed", "code": "page_limit"})
            self.assertNotIn(token, json.dumps(payload))


if __name__ == "__main__":
    unittest.main()
