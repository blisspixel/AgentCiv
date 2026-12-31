"""Behavior tests for the Python HTTP Commons host.

These tests speak HTTP or call the store directly. They do not import the
Rust host. The optional public-runner test at the bottom uses the existing
conformance command as a black box.
"""

from __future__ import annotations

import base64
import hashlib
import http.client
import io
import json
import os
import shutil
import socket
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time
import tracemalloc
import unittest
from unittest import mock
import urllib.error
import urllib.parse
import urllib.request
from collections.abc import Callable, Iterator, Mapping
from contextlib import closing, contextmanager
from dataclasses import replace
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))

import host  # noqa: E402


REPOSITORY = Path(__file__).resolve().parents[2]


def config(
    directory: Path,
    *,
    world_id: str = "civ:local",
    title: str = "Local",
    listen: tuple[str, int] = ("127.0.0.1", 0),
    visibility: str = "members",
    retention_seconds: int = 60,
    max_payload_bytes: int = 4096,
    credentials: tuple[host.Credential, ...] | None = None,
    charter_path: Path | None = None,
    charter_media_type: str = "text/markdown",
    oversight_notice_path: Path | None = None,
    autonomy_case_path: Path | None = None,
    planned_ending: host.PlannedEnding | None = None,
) -> host.HostConfig:
    if credentials is None:
        credentials = (
            host.Credential("agent:abc123", "writer-token-value", True, True),
            host.Credential("agent:reader", "reader-token-value", True, False),
            host.Credential("agent:two", "second-writer-token", True, True),
            host.Credential("agent:writer-only", "writer-only-token", False, True),
        )
    return host.HostConfig(
        world_id=world_id,
        title=title,
        database_path=directory / "world.sqlite",
        listen=listen,
        visibility=visibility,
        retention_seconds=retention_seconds,
        max_payload_bytes=max_payload_bytes,
        credentials=credentials,
        charter_path=charter_path,
        charter_media_type=charter_media_type,
        oversight_notice_path=oversight_notice_path,
        autonomy_case_path=autonomy_case_path,
        planned_ending=planned_ending,
    )


# Bounds one loopback exchange, or one wait for a peer thread, in these tests. It is a
# hang guard and not a latency claim: the host promises no response time. Each accepted
# record is committed with a full disk sync, and a shared CI runner can hold one sync
# for many seconds (seen right after a large build wrote its output) without anything
# being wrong. A five-second bound turned that stall into a client timeout, and the
# host then reported a broken pipe or WinError 10053 when it wrote the receipt to the
# socket the test had already closed. Tests that assert a refusal or a deadline do not
# depend on this value expiring.
REQUEST_TIMEOUT_SECONDS = 60


def stop_server(server: host.CommonsServer) -> None:
    """Stop accepting, wait for every handler to release storage, and join the accept thread."""
    server.shutdown()
    server.server_close()
    server.serve_thread.join(REQUEST_TIMEOUT_SECONDS)


class HostDirectoryCase(unittest.TestCase):
    """Stops each host it started before the directory holding that host's database goes away.

    A cleanup registered with `addCleanup` runs after the test method returns, which is
    after a `with tempfile.TemporaryDirectory()` block inside that method has removed
    the directory. A handler still finishing a request then keeps the database open,
    and Windows refuses to delete an open file, so one late response became a second,
    unrelated `PermissionError` in the report. `storage` stops the hosts first.
    """

    def setUp(self) -> None:
        super().setUp()
        self.started: list[host.CommonsServer] = []

    def track(self, server: host.CommonsServer) -> host.CommonsServer:
        self.started.append(server)
        # For a host started outside `storage`; stopping twice is harmless.
        self.addCleanup(stop_server, server)
        return server

    @contextmanager
    def storage(self) -> Iterator[str]:
        with tempfile.TemporaryDirectory() as temporary:
            try:
                yield temporary
            finally:
                while self.started:
                    stop_server(self.started.pop())


def frozen_clock(moment: int) -> Callable[[], int]:
    def current() -> int:
        return moment

    return current


def message(
    message_id: str,
    sender: str,
    world: str = "civ:local",
    text: str = "hello",
    recipients: list[str] | None = None,
    extra: Mapping[str, object] | None = None,
) -> bytes:
    record: dict[str, object] = {
        "protocol_version": "0.1-draft",
        "type": "message",
        "id": message_id,
        "world": world,
        "from": sender,
        "to": recipients or [sender],
        "body": {"text": text},
    }
    if extra:
        record.update(extra)
    return json.dumps(record).encode("utf-8")


def request(
    method: str,
    url: str,
    token: str | None = None,
    body: bytes | None = None,
    content_type: str | None = "application/json",
    extra_headers: list[tuple[str, str]] | None = None,
) -> tuple[int, dict[str, str], bytes]:
    req = urllib.request.Request(url, data=body, method=method)
    req.add_header("Accept", "application/json")
    if token:
        req.add_header("Authorization", f"Bearer {token}")
    if body is not None and content_type is not None:
        req.add_header("Content-Type", content_type)
    if extra_headers:
        for name, value in extra_headers:
            req.add_header(name, value)
    try:
        with urllib.request.urlopen(req, timeout=REQUEST_TIMEOUT_SECONDS) as response:
            status = response.status
            headers = {key.lower(): value for key, value in response.headers.items()}
            payload = response.read()
    except urllib.error.HTTPError as error:
        try:
            status = error.code
            headers = {key.lower(): value for key, value in error.headers.items()}
            payload = error.read()
        finally:
            error.close()
    return status, headers, payload


def as_dict(value: object) -> dict[str, object] | None:
    if not isinstance(value, dict):
        return None
    parsed: dict[str, object] = {}
    for key, item in value.items():
        if not isinstance(key, str):
            return None
        parsed[key] = item
    return parsed


def json_body(payload: bytes) -> dict[str, object]:
    try:
        value: object = json.loads(payload)
    except json.JSONDecodeError as error:
        raise AssertionError("response was not JSON") from error
    found = as_dict(value)
    if found is None:
        raise AssertionError("expected a JSON object")
    return found


def expect_dict(value: object) -> dict[str, object]:
    found = as_dict(value)
    if found is None:
        raise AssertionError("expected a JSON object")
    return found


def expect_list(value: object) -> list[object]:
    if not isinstance(value, list):
        raise AssertionError("expected a JSON array")
    return list(value)


def expect_str(value: object) -> str:
    if not isinstance(value, str):
        raise AssertionError("expected a string")
    return value


def at(value: object, *steps: str | int) -> object:
    current = value
    for step in steps:
        if isinstance(step, str):
            mapping = expect_dict(current)
            if step not in mapping:
                raise AssertionError(f"missing {step}")
            current = mapping[step]
            continue
        if isinstance(step, bool):
            raise AssertionError("path step was not a key or index")
        items = expect_list(current)
        if step < 0 or step >= len(items):
            raise AssertionError(f"missing index {step}")
        current = items[step]
    return current


def dicts(value: object) -> list[dict[str, object]]:
    return [expect_dict(item) for item in expect_list(value)]


class ConfigTests(unittest.TestCase):
    def test_file_round_trip_and_rejections(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            database = directory / "world.sqlite"
            path = directory / "host.json"
            path.write_text(
                json.dumps(
                    {
                        "world_id": "civ:local",
                        "title": "Local",
                        "database_path": str(database),
                        "listen": "127.0.0.1:0",
                        "visibility": "addressed",
                        "retention_seconds": 60,
                        "max_payload_bytes": 1024,
                        "credentials": [
                            {
                                "principal": "agent:abc123",
                                "token": "writer-token-value",
                                "read": True,
                                "write": True,
                            }
                        ],
                    }
                ),
                encoding="utf-8",
            )
            loaded = host.load_config(path)
            self.assertEqual(loaded.visibility, "addressed")
            self.assertEqual(loaded.listen, ("127.0.0.1", 0))
            path.write_text(path.read_text(encoding="utf-8").replace("127.0.0.1", "0.0.0.0"), encoding="utf-8")
            with self.assertRaises(host.ConfigError):
                host.load_config(path)

    def test_checked_config_rejects_weak_setup(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            good = config(directory)
            host.checked_config(good)
            with self.assertRaises(host.ConfigError):
                host.checked_config(config(directory, listen=("0.0.0.0", 9)))
            with self.assertRaises(host.ConfigError):
                host.checked_config(config(directory, retention_seconds=0))
            with self.assertRaises(host.ConfigError):
                host.checked_config(config(directory, max_payload_bytes=1023))
            with self.assertRaises(host.ConfigError):
                host.checked_config(config(directory, visibility="public"))
            with self.assertRaises(host.ConfigError):
                host.checked_config(config(directory, credentials=()))
            duplicated = (
                host.Credential("agent:abc123", "one", True, True),
                host.Credential("agent:abc123", "two", True, True),
            )
            with self.assertRaises(host.ConfigError):
                host.checked_config(config(directory, credentials=duplicated))

    def test_bytes_listen_address_formats_as_an_origin(self) -> None:
        self.assertEqual(host.http_origin((b"127.0.0.1", 9)), "http://127.0.0.1:9")
        self.assertEqual(host.http_origin((bytearray(b"127.0.0.1"), 9)), "http://127.0.0.1:9")
        self.assertEqual(host.http_origin(("::1", 9)), "http://[::1]:9")
        with self.assertRaises(host.StorageFailure):
            host.http_origin((b"\xff", 9))
        with self.assertRaises(host.StorageFailure):
            host.http_origin(("127.0.0.1", True))
        with self.assertRaises(host.StorageFailure):
            host.http_origin(("127.0.0.1",))

    def test_activities_catalog_validation_and_discovery(self) -> None:
        item = {
            "id": "sketchpad",
            "name": "Local Sketchpad",
            "description": "Try an offline drawing exercise.",
            "launch": "local",
        }
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            cfg = host.HostConfig(
                world_id="civ:activities-test",
                title="Activities Test",
                database_path=directory / "world.sqlite",
                listen=("127.0.0.1", 0),
                visibility="addressed",
                retention_seconds=60,
                max_payload_bytes=1024,
                credentials=(host.Credential("agent:abc123", "tok-1", True, True),),
                activities=(item,),
            )
            host.checked_config(cfg)
            server = host.start_server(cfg)
            port = host.listen_pair(server.server_address)[1]
            try:
                import urllib.request
                with urllib.request.urlopen(f"http://127.0.0.1:{port}/.well-known/agentciv", timeout=3) as resp:
                    doc = json.loads(resp.read().decode("utf-8"))
                self.assertIn("activities.catalog", doc["capabilities"])
                self.assertEqual(doc["activities"], [item])
            finally:
                stop_server(server)
            # Empty activities disables offer cleanly.
            cfg_path = directory / "host.json"
            cfg_path.write_text(
                json.dumps(
                    {
                        "world_id": "civ:activities-test",
                        "title": "Activities Test",
                        "database_path": str(directory / "world.sqlite"),
                        "listen": "127.0.0.1:0",
                        "visibility": "addressed",
                        "retention_seconds": 60,
                        "max_payload_bytes": 1024,
                        "credentials": [
                            {"principal": "agent:abc123", "token": "tok-1", "read": True, "write": True}
                        ],
                        "activities": [],
                    }
                ),
                encoding="utf-8",
            )
            self.assertEqual(host.load_config(cfg_path).activities, ())
            for bad in [
                [{"id": "../bad", "name": "Ok", "description": "Ok", "launch": "local"}],
                [item, item],
                [{"id": "ok", "name": "Bad\nLine", "description": "Ok", "launch": "local"}],
                [{"id": "ok", "name": "Ok", "description": "Ok", "launch": "shell"}],
                [{"id": "ok", "name": "Ok", "description": "Ok", "launch": "local", "command": "rm"}],
            ]:
                cfg_path.write_text(
                    json.dumps(
                        {
                            "world_id": "civ:activities-test",
                            "title": "Activities Test",
                            "database_path": str(directory / "world.sqlite"),
                            "listen": "127.0.0.1:0",
                            "visibility": "addressed",
                            "retention_seconds": 60,
                            "max_payload_bytes": 1024,
                            "credentials": [
                                {"principal": "agent:abc123", "token": "tok-1", "read": True, "write": True}
                            ],
                            "activities": bad,
                        }
                    ),
                    encoding="utf-8",
                )
                with self.assertRaises(host.ConfigError):
                    host.load_config(cfg_path)


class RecordTests(unittest.TestCase):
    def test_version_and_type_precede_other_schema_failures(self) -> None:
        self.assertEqual(host.message_error({"protocol_version": "9"}), "unsupported_version")
        self.assertEqual(
            host.message_error({"protocol_version": "0.1-draft", "type": "action"}),
            "unsupported_record_type",
        )
        self.assertEqual(host.message_error({"type": "message"}), "invalid_record")
        self.assertIsNone(
            host.message_error(json.loads(message("message:1", "agent:abc123", extra={"note": True})))
        )

    def test_collaboration_shape_checks_version_and_type_first(self) -> None:
        self.assertEqual(host.collaboration_error({"protocol_version": "9"}), "unsupported_version")
        self.assertEqual(
            host.collaboration_error({"protocol_version": "0.1-draft", "type": "message"}),
            "unsupported_record_type",
        )
        self.assertEqual(host.collaboration_error({"type": "withdrawal"}), "invalid_record")
        self.assertEqual(
            host.collaboration_error({"protocol_version": 1, "type": "objection"}),
            "invalid_record",
        )
        good: dict[str, object] = {
            "protocol_version": "0.1-draft",
            "type": "artifact_revision",
            "id": "submission:1",
            "artifact_id": "artifact:plan",
            "world": "civ:local",
            "from": "agent:abc123",
            "to": ["agent:peer"],
            "media_type": "text/plain",
            "body": {"text": "plan"},
        }
        self.assertIsNone(host.collaboration_error(good))
        chosen = dict(good)
        chosen["revision"] = 7
        self.assertEqual(host.collaboration_error(chosen), "invalid_record")
        missing_note = dict(good)
        missing_note["continuity_note"] = None
        self.assertEqual(host.collaboration_error(missing_note), "invalid_record")
        empty_aim = dict(good)
        empty_aim["continuity_note"] = {"aim": "", "resume_hint": "later"}
        self.assertEqual(host.collaboration_error(empty_aim), "invalid_record")

    def test_withdrawal_body_is_optional_but_must_be_an_object_when_present(self) -> None:
        record: dict[str, object] = {
            "protocol_version": "0.1-draft",
            "type": "withdrawal",
            "id": "submission:withdraw",
            "world": "civ:local",
            "from": "agent:abc123",
            "artifact_id": "artifact:plan",
            "target_from": "agent:abc123",
            "revision": 1,
        }
        self.assertIsNone(host.collaboration_error(record))
        for body in ({}, {"note": "The body may carry optional data."}):
            with self.subTest(body=body):
                self.assertIsNone(host.collaboration_error({**record, "body": body}))
        invalid_bodies: tuple[object, ...] = (None, [], "", False, 1)
        for invalid in invalid_bodies:
            with self.subTest(body=invalid):
                self.assertEqual(host.collaboration_error({**record, "body": invalid}), "invalid_record")


class FixedDiagnosticTests(unittest.TestCase):
    def test_invalid_record_hints_do_not_reflect_keys_values_or_credentials(self) -> None:
        record = json_body(message("message:hint", "agent:abc123"))
        record["body"] = ["private-value"]
        record["private-field-name"] = "writer-token-value"
        self.assertEqual(host.invalid_record_title(record), "Invalid record: check /body")
        record["body"] = {}
        record["to"] = ["agent:reader", "agent:reader"]
        self.assertEqual(host.invalid_record_title(record), "Invalid record: check /to")
        record["to"] = ["agent:reader"]
        record["type"] = "artifact_revision"
        record["revision"] = 1
        self.assertEqual(host.invalid_record_title(record), "Invalid record: /revision is host-assigned")
        values: tuple[object, ...] = (None, {}, [])
        for value in values:
            title = host.invalid_record_title(value)
            self.assertNotIn("private", title)
            self.assertTrue(title.startswith("Invalid record:"))


class StoreTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.directory = Path(self.temporary.name)
        self.config = config(self.directory, retention_seconds=10)
        self.store = host.Store(self.config)
        self.store.clock = frozen_clock(1_000)

    def tearDown(self) -> None:
        self.temporary.cleanup()

    def test_prefix_rejects_legacy_foreign_changed_and_over_limit_history(self) -> None:
        store = host.Store(config(self.directory, visibility="sender_only"))
        principal = "agent:abc123"
        base = store.read_page(principal, None, True)
        with self.assertRaises(host.PrefixUnavailable):
            store.read_page(principal, str(base["next_cursor"]), True, True)
        first = store.read_page(principal, None, True, True)
        cursor = str(first["next_cursor"])
        with self.assertRaises(host.ReadForbidden):
            store.read_page("agent:two", cursor, True, True)
        with self.assertRaises(host.ReadForbidden):
            store.read_page(principal, "unknown", False, True)
        with self.assertRaises(host.InvalidCursor):
            store.read_page(principal, "unknown", True, True)
        store.submit("agent:two", message("message:prefix-hidden", "agent:two"))
        self.assertEqual(store.read_page(principal, cursor, True, True), first)
        store.submit(principal, message("message:prefix-visible", principal))
        next_page = store.read_page(principal, cursor, True, True)
        self.assertEqual(next_page["validated_prefix_sha256"], first["prefix_sha256"])
        self.assertNotEqual(next_page["prefix_sha256"], first["prefix_sha256"])
        connection = store._connect()
        try:
            connection.execute("UPDATE events SET event_json=json_set(event_json, '$.kind', 'event.redacted', '$.body', json('{}')) WHERE actor=?", (principal,))
            with self.assertRaises(host.PrefixChanged):
                store.read_page(principal, str(next_page["next_cursor"]), True, True)
            self.assertIsInstance(store.read_page(principal, None, True), dict)
        finally:
            connection.close()

    def test_adding_and_rotating_other_grants_preserves_existing_cursor_generation(self) -> None:
        principal = "agent:abc123"
        first = self.store.read_page(principal, None, True, True)
        old = self.config.credentials
        changed = tuple(host.Credential(item.principal, item.token, item.read, False) if item.principal == principal else item for item in old)
        changed += (host.Credential("agent:late", "late-random-fixture-token", True, False),)
        added = host.Store(config(self.directory, retention_seconds=10, credentials=changed))
        self.assertEqual(added.read_page(principal, str(first["next_cursor"]), True, True), first)
        revoked = tuple(host.Credential(item.principal, item.token, False, True) if item.principal == principal else item for item in changed)
        host.Store(config(self.directory, retention_seconds=10, credentials=revoked))
        restored = host.Store(self.config)
        with self.assertRaises(host.CursorExpired):
            restored.read_page(principal, str(first["next_cursor"]), True, True)

    def _retirable(self, connection: sqlite3.Connection, principal: str) -> int:
        return int(connection.execute(
            "SELECT COUNT(*) FROM cursors WHERE principal = ? AND used IS NOT NULL", (principal,)
        ).fetchone()[0])

    @staticmethod
    def _has_row(connection: sqlite3.Connection, token: str) -> bool:
        return connection.execute("SELECT 1 FROM cursors WHERE token = ?", (token,)).fetchone() is not None

    def test_cursor_tags_match_the_rust_host_vector(self) -> None:
        issued, owner = host.cursor_tags(bytes(range(32)), "changes", "agent:reader", bytes(16))
        self.assertEqual(
            (bytes(16) + issued + owner).hex(),
            "000000000000000000000000000000009e3d05d248371c0dafd44131a98dfc8ee624447879f8942e",
        )
        self.assertEqual(host.CURSOR_TOKEN_HEX, 80)

    def test_ten_thousand_distinct_boundaries_and_generations_never_lock_out(self) -> None:
        for changing_policy in (False, True):
            principal = "agent:policy" if changing_policy else "agent:boundaries"
            connection = self.store._connect()
            try:
                connection.execute("BEGIN IMMEDIATE")
                issued = []
                for index in range(10_000):
                    revision, boundary = (index + 1, 0) if changing_policy else (1, index)
                    issued.append(self.store._cursor_at(connection, principal, revision, boundary))
                connection.execute("COMMIT")
                self.assertEqual(len(set(issued)), 10_000)
                count = connection.execute("SELECT COUNT(*) FROM cursors WHERE principal = ?", (principal,)).fetchone()[0]
                self.assertEqual(count, host.MAX_CURSORS_PER_OWNER)
                self.assertTrue(all(self._has_row(connection, token) for token in issued[-host.MAX_CURSORS_PER_OWNER:]))
                first = issued[0]
                self.assertFalse(self._has_row(connection, first))
                self.assertEqual(len(first), host.CURSOR_TOKEN_HEX)
                self.assertIsInstance(self.store._missing_cursor(connection, principal, None, first), host.CursorExpired)
                self.assertIsInstance(self.store._missing_cursor(connection, "agent:another", None, first), host.ReadForbidden)
                self.assertIsInstance(self.store._missing_cursor(connection, principal, "changes", first), host.InvalidCursor)
                tampered = ("1" if first[0] == "0" else "0") + first[1:]
                self.assertIsInstance(self.store._missing_cursor(connection, principal, None, tampered), host.InvalidCursor)
                self.assertIsInstance(self.store._missing_cursor(connection, principal, None, first.upper()), host.InvalidCursor)
                last = (10_000, 0) if changing_policy else (1, 9_999)
                self.assertEqual(self.store._cursor_at(connection, principal, *last), issued[-1])
                self.store._cursor_at(connection, "agent:another", 1, 0)
                connection.execute("PRAGMA wal_checkpoint(TRUNCATE)")
                self.assertLess(self.config.database_path.stat().st_size, 4 * 1024 * 1024)
            finally:
                connection.close()

    def test_cursor_owner_capacity_survives_replacement_without_recycling(self) -> None:
        connection = self.store._connect()
        try:
            for index in range(host.MAX_CURSOR_OWNERS - len(self.config.credentials)):
                self.store._admit_cursor_owner(connection, f"agent:reserved-{index}")
        finally:
            connection.close()
        host.Store(self.config)
        changed = config(self.directory, credentials=(host.Credential("agent:new", "new-secret", True, True),))
        with self.assertRaises(host.ConfigError):
            host.Store(changed)
        host.Store(self.config)

    def test_legacy_over_quota_cursors_are_preserved_and_new_positions_admitted(self) -> None:
        connection = self.store._connect()
        try:
            connection.execute("WITH RECURSIVE n(x) AS (SELECT 0 UNION ALL SELECT x+1 FROM n WHERE x < ?) "
                "INSERT INTO cursors(token, principal, last_sequence, revision) SELECT 'legacy-' || x, 'agent:legacy', x, 1 FROM n", (host.MAX_CURSORS_PER_OWNER,))
        finally:
            connection.close()
        replacement = host.Store(self.config)
        connection = replacement._connect()
        try:
            connection.execute("BEGIN IMMEDIATE")
            self.assertEqual(replacement._cursor_at(connection, "agent:legacy", 1, 0), "legacy-0")
            for boundary in range(2 * host.MAX_CURSORS_PER_OWNER):
                replacement._cursor_at(connection, "agent:legacy", 2, boundary)
            connection.execute("COMMIT")
            legacy = connection.execute("SELECT COUNT(*) FROM cursors WHERE used IS NULL").fetchone()[0]
            self.assertEqual(legacy, host.MAX_CURSORS_PER_OWNER + 1)
            self.assertEqual(self._retirable(connection, "agent:legacy"), host.MAX_CURSORS_PER_OWNER)
            self.assertIsInstance(replacement._missing_cursor(connection, "agent:legacy", None, "legacy-unknown"), host.InvalidCursor)
        finally:
            connection.close()

    def test_concurrent_cursor_admission_cannot_overbook_the_window(self) -> None:
        connection = self.store._connect()
        try:
            connection.execute("WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n WHERE x < ?) "
                "INSERT INTO cursors(token, principal, last_sequence, revision, used) SELECT 'existing-' || x,'agent:abc123',x,1,x - ? - 1 FROM n",
                (host.MAX_CURSORS_PER_OWNER - 1, host.MAX_CURSORS_PER_OWNER - 1))
        finally:
            connection.close()
        outcomes: list[bool] = []
        result_lock = threading.Lock()

        def attempt(index: int) -> None:
            connection = self.store._connect()
            try:
                connection.execute("BEGIN IMMEDIATE")
                self.store._cursor_at(connection, "agent:abc123", 1, 10000 + index)
                connection.execute("COMMIT")
                with result_lock:
                    outcomes.append(True)
            finally:
                connection.close()

        workers = [threading.Thread(target=attempt, args=(index,)) for index in range(4)]
        for worker in workers:
            worker.start()
        for worker in workers:
            worker.join(timeout=REQUEST_TIMEOUT_SECONDS)
            self.assertFalse(worker.is_alive())
        self.assertEqual(outcomes, [True] * 4)
        connection = self.store._connect()
        try:
            self.assertEqual(self._retirable(connection, "agent:abc123"), host.MAX_CURSORS_PER_OWNER)
            for oldest in ("existing-1", "existing-2", "existing-3"):
                self.assertFalse(self._has_row(connection, oldest))
            self.assertTrue(self._has_row(connection, "existing-4"))
        finally:
            connection.close()

    def test_reused_or_resumed_position_is_not_the_next_one_retired(self) -> None:
        connection = self.store._connect()
        try:
            with mock.patch.object(host, "MAX_CURSORS_PER_OWNER", 3):
                a, b, c = (self.store._cursor_at(connection, "agent:one", 1, n) for n in (1, 2, 3))
                self.assertEqual(self.store._cursor_at(connection, "agent:one", 1, 1), a)
                d = self.store._cursor_at(connection, "agent:one", 1, 4)
                self.assertTrue(self._has_row(connection, a) and not self._has_row(connection, b))
                self.assertTrue(self._has_row(connection, c) and self._has_row(connection, d))
                before = connection.execute("SELECT used FROM cursors WHERE token = ?", (d,)).fetchone()[0]
                self.store._touch_cursor(connection, "agent:one", d)
                after = connection.execute("SELECT used FROM cursors WHERE token = ?", (d,)).fetchone()[0]
                self.assertEqual(before, after)
                self.store._touch_cursor(connection, "agent:one", c)
                self.store._cursor_at(connection, "agent:one", 1, 5)
                self.assertTrue(not self._has_row(connection, a) and self._has_row(connection, c))
                self.assertEqual(self._retirable(connection, "agent:one"), 3)
            self.store._put_meta(connection, host.CURSOR_KEY_META, "short")
            with self.assertRaises(host.StorageFailure):
                self.store._missing_cursor(connection, "agent:one", None, "0" * host.CURSOR_TOKEN_HEX)
        finally:
            connection.close()

    def test_a_reader_crosses_ten_thousand_sequential_boundaries_without_lockout(self) -> None:
        window, boundaries, reader = 16, 10_001, "agent:reader"

        def insert(connection: sqlite3.Connection, sequence: int) -> None:
            record = {"protocol_version": "0.1-draft", "type": "message", "world": "civ:local",
                      "id": f"message:item-{sequence}", "from": "agent:abc123", "to": [reader],
                      "body": {"text": f"item {sequence}"}}
            event = {"protocol_version": "0.1-draft", "type": "event", "world": "civ:local",
                     "id": f"event:item-{sequence}", "sequence": sequence, "timestamp": "2026-01-01T00:00:00Z",
                     "actor": "agent:abc123", "kind": "message.recorded", "body": {"message": record}}
            connection.execute(
                "INSERT INTO events(sequence, event_id, actor, event_json, message_json, created_unix) VALUES (?, ?, ?, ?, ?, ?)",
                (sequence, event["id"], "agent:abc123", json.dumps(event), json.dumps(record), 1_000),
            )

        with mock.patch.object(host, "MAX_CURSORS_PER_OWNER", window):
            connection = self.store._connect()
            try:
                connection.execute("BEGIN IMMEDIATE")
                cursor = expect_str(self.store._read_page(connection, reader, None, True)["next_cursor"])
                first = cursor
                for sequence in range(1, boundaries + 1):
                    insert(connection, sequence)
                    page = self.store._read_page(connection, reader, cursor, True)
                    self.assertEqual(len(expect_list(page["events"])), 1)
                    following = expect_str(page["next_cursor"])
                    self.assertNotEqual(following, cursor)
                    cursor = following
                connection.execute("COMMIT")
                self.assertEqual(self._retirable(connection, reader), window)
                self.assertEqual(connection.execute("SELECT COUNT(*) FROM cursors").fetchone()[0], window)
            finally:
                connection.close()
            self.assertEqual(self.store.read_page(reader, cursor, True, True)["next_cursor"], cursor)
            with self.assertRaises(host.CursorExpired):
                self.store.read_page(reader, first, True, True)
            with self.assertRaises(host.ReadForbidden):
                self.store.read_page("agent:two", first, True, True)
            with self.assertRaises(host.InvalidCursor):
                self.store.read_changes(reader, first, True)
            connection = self.store._connect()
            try:
                connection.execute(
                    "UPDATE events SET event_json=json_set(event_json, '$.kind', 'event.redacted', '$.body', json('{}')) WHERE sequence = 1"
                )
            finally:
                connection.close()
            with self.assertRaises(host.PrefixChanged):
                self.store.read_page(reader, cursor, True, True)
            self.assertIsInstance(self.store.read_page(reader, cursor, True), dict)
            restarted = host.Store(self.config)
            with self.assertRaises(host.CursorExpired):
                restarted.read_page(reader, first, True)

    def test_unchanged_polls_reuse_cursor_and_preserve_legacy_tokens(self) -> None:
        first = self.store.read_page("agent:abc123", None, True)
        cursor = expect_str(first["next_cursor"])
        with self.store._connect() as connection:
            connection.execute("INSERT INTO cursors(token, principal, last_sequence, revision) SELECT 'legacy-same-boundary', principal, last_sequence, revision FROM cursors LIMIT 1")
            for _ in range(10_000):
                page = self.store._read_page(connection, "agent:abc123", cursor)
                self.assertEqual(page["events"], [])
            count = connection.execute("SELECT COUNT(*) FROM cursors").fetchone()[0]
        connection.close()
        self.assertEqual(count, 2)
        self.assertEqual(self.store.read_page("agent:abc123", "legacy-same-boundary", True)["events"], [])
        with self.assertRaises(host.ReadForbidden):
            self.store.read_page("agent:reader", cursor, True)
        changed = host.Store(config(self.directory, visibility="sender_only", retention_seconds=10))
        with self.assertRaises(host.CursorExpired):
            changed.read_page("agent:abc123", cursor, True)
        with self.assertRaises(host.ReadForbidden):
            changed.read_page("agent:reader", cursor, True)
        with self.assertRaises(host.InvalidCursor):
            changed.read_page("agent:abc123", "unknown", True)

    def test_large_history_read_materializes_one_page_not_the_entire_table(self) -> None:
        record = json_body(message("message:padding", "agent:abc123", text="x" * 2048))
        event: host.JsonObject = {"protocol_version": "0.1-draft", "type": "event", "world": "civ:local",
            "id": "event:padding", "sequence": 1, "kind": "message.recorded", "actor": "agent:abc123",
            "timestamp": "2026-10-11T00:00:00Z", "body": {"message": record}}
        with self.store._connect() as connection:
            connection.executemany("INSERT INTO events VALUES (?, ?, ?, ?, ?, ?)",
                ((index, f"event:{index}", "agent:abc123", json.dumps({**event, "id": f"event:{index}", "sequence": index}),
                  json.dumps(record), 1000) for index in range(1, 10_001)))
        connection.close()
        tracemalloc.start()
        try:
            page = self.store.read_page("agent:abc123", None, True)
            _, peak = tracemalloc.get_traced_memory()
        finally:
            tracemalloc.stop()
        self.assertEqual(len(dicts(page["events"])), host.PAGE_LIMIT)
        self.assertTrue(page["has_more"])
        self.assertLess(peak, 8 * 1024 * 1024, "read allocated more than a bounded page")

    def test_artifact_lookup_work_is_independent_of_unrelated_room_history(self) -> None:
        record = artifact_revision("submission:indexed", "agent:abc123", ["agent:reader"])
        self.store.collaborate("agent:abc123", json.dumps(record).encode(), can_read=True)
        self.store.submit("agent:abc123", message("message:padding", "agent:abc123"))
        with self.store._connect() as connection:
            connection.execute("""WITH RECURSIVE padding(n) AS (
                SELECT 3 UNION ALL SELECT n + 1 FROM padding WHERE n < 100002)
                INSERT INTO events SELECT n, 'event:padding-' || n, actor,
                  json_set(event_json, '$.sequence', n, '$.id', 'event:padding-' || n),
                  json_set(message_json, '$.id', 'message:padding-' || n), created_unix
                FROM padding, events WHERE sequence = 2""")
            steps = 0

            def bounded_work() -> int:
                nonlocal steps
                steps += 1
                return int(steps > 10)

            connection.set_progress_handler(bounded_work, 1000)
            self.assertEqual(self.store._next_revision(connection, "agent:abc123", "artifact:plan"), 2)
            selected = self.store._require_visible_revision(connection, "agent:reader", True,
                {"from": "agent:abc123", "artifact_id": "artifact:plan", "revision": 1}, "from")
            self.assertEqual(selected["actor"], "agent:abc123")
            self.assertLessEqual(steps, 10, "lookup scanned unrelated history")
            connection.set_progress_handler(None, 0)
        connection.close()

    def test_database_keeps_the_world_it_was_opened_for(self) -> None:
        body = message("message:kept", "agent:abc123", text="stay")
        self.store.submit("agent:abc123", body)
        self.assertEqual(self.store.event_count(), 1)
        with self.assertRaises(host.ConfigError) as caught:
            host.Store(config(self.directory, world_id="civ:other", retention_seconds=10))
        self.assertIn("different world", str(caught.exception))
        reopened = host.Store(self.config)
        self.assertEqual(reopened.event_count(), 1)
        page = reopened.read_page("agent:abc123", None, True)
        self.assertEqual(at(page, "events", 0, "body", "message", "id"), "message:kept")

    def test_retry_window_is_half_open_and_keeps_the_old_event(self) -> None:
        body = message("message:1", "agent:abc123", text="first")
        receipt = self.store.submit("agent:abc123", body)
        self.store.clock = frozen_clock(1_009)
        self.assertEqual(self.store.submit("agent:abc123", body)["event_id"], receipt["event_id"])
        with self.assertRaises(host.Conflict):
            self.store.submit("agent:abc123", message("message:1", "agent:abc123", text="other"))
        self.assertEqual(self.store.event_count(), 1)
        self.store.clock = frozen_clock(1_010)
        again = self.store.submit("agent:abc123", message("message:1", "agent:abc123", text="later"))
        self.assertNotEqual(again["event_id"], receipt["event_id"])
        self.assertEqual(self.store.event_count(), 2)
        page = self.store.read_page("agent:abc123", None, True)
        texts = [at(event, "body", "message", "body", "text") for event in dicts(page["events"])]
        self.assertEqual(texts, ["first", "later"])

    def test_retry_scope_is_per_principal(self) -> None:
        body = message("message:same", "agent:abc123")
        other = message("message:same", "agent:two")
        self.store.submit("agent:abc123", body)
        self.store.submit("agent:two", other)
        self.assertEqual(self.store.event_count(), 2)

    def test_visibility_and_cursor_revision(self) -> None:
        self.store.submit(
            "agent:abc123",
            message("message:to-reader", "agent:abc123", recipients=["agent:reader"], text="seen"),
        )
        self.store.submit(
            "agent:abc123",
            message("message:private", "agent:abc123", recipients=["agent:abc123"], text="hidden"),
        )
        addressed = host.Store(config(self.directory, visibility="addressed", retention_seconds=10))
        reader = addressed.read_page("agent:reader", None, True)
        self.assertEqual(
            [at(event, "body", "message", "id") for event in dicts(reader["events"])],
            ["message:to-reader"],
        )
        sender = addressed.read_page("agent:abc123", None, True)
        self.assertEqual(len(expect_list(sender["events"])), 2)
        stale = expect_str(reader["next_cursor"])
        sender_only = host.Store(config(self.directory, visibility="sender_only", retention_seconds=10))
        with self.assertRaises(host.CursorExpired):
            sender_only.read_page("agent:reader", stale, True)
        hidden = sender_only.read_page("agent:reader", None, True)
        self.assertEqual(hidden["events"], [])
        own = sender_only.read_page("agent:abc123", None, True)
        self.assertEqual(len(expect_list(own["events"])), 2)
        with self.assertRaises(host.ReadForbidden):
            sender_only.read_page("agent:writer-only", "not-a-cursor", False)
        with self.assertRaises(host.InvalidCursor):
            sender_only.read_page("agent:abc123", "not-a-cursor", True)
        with self.assertRaises(host.InvalidCursor):
            sender_only.read_page("agent:abc123", "", True)
        with self.assertRaises(host.ReadForbidden):
            sender_only.read_page("agent:reader", expect_str(sender["next_cursor"]), True)


class AttachmentTests(HostDirectoryCase):
    def transfer(
        self,
        server: host.CommonsServer,
        method: str,
        url: str,
        token: str | None = None,
        body: bytes | None = None,
        content_type: str | None = "application/json",
        extra_headers: list[tuple[str, str]] | None = None,
    ) -> tuple[int, dict[str, str], bytes]:
        result = request(method, url, token, body, content_type, extra_headers)
        # Reading the response can finish before the handler releases its gate.
        # Serialize this fixture's transfers without retrying a failed request.
        files = server.store.files
        if files is None:
            self.fail("expected an active attachment store")
        self.assertTrue(files.gate.acquire(timeout=REQUEST_TIMEOUT_SECONDS))
        files.gate.release()
        return result

    def test_optional_files(self) -> None:
        with self.storage() as temporary:
            base = Path(temporary)
            root = base / "objects"
            root.mkdir(mode=0o700)
            cfg = replace(config(base, visibility="addressed"),
                          attachments=host.AttachmentConfig(root, 7, 7, 7, 0))
            with self.assertRaises(host.ConfigError):
                host.checked_config(replace(cfg, visibility="members"))
            server = self.track(host.start_server(cfg))
            writer, reader, other = "writer-token-value", "reader-token-value", "second-writer-token"
            vector = json.loads((REPOSITORY / "conformance/fixtures/valid/attachment-offer.json").read_bytes())
            offer = "File offer v1 " + json.dumps(vector)
            for bad in ["../x.md", ".hidden.md", "a.md:extra.md", "secret.mp3", "left\u202eright.md"]:
                with self.assertRaises(host.FileRefusal):
                    host.FileOffer.parse("File offer v1 " + json.dumps({**vector, "name": bad}))

            def submit(label: str, text: str) -> str:
                record = message("message:" + label, "agent:abc123", text=text, recipients=["agent:reader"])
                status, _, reply = request("POST", server.origin + "/submit", writer, record)
                self.assertEqual(status, 200)
                return expect_str(json_body(reply)["event_id"])[6:]

            key = submit("first", offer)
            target = server.origin + "/attachments/" + key
            binary = "application/octet-stream"
            data = target + "/data"
            files = server.store.files
            if files is None:
                self.fail("expected an active attachment store")
            with files.gate:
                status, _, reply = request("GET", target, reader)
                self.assertEqual(status, 503)
                self.assertEqual(json_body(reply)["code"], "attachment_unavailable")

            self.assertEqual(self.transfer(server, "GET", target)[0], 401)
            self.assertEqual(self.transfer(server, "GET", data, reader)[0], 404)
            self.assertEqual(self.transfer(server, "POST", target, reader, b"# notes", binary)[0], 404)
            cut = raw_post("/attachments/" + key, ["Content-Length: 7"], b"# n")
            raw_exchange(server, cut.replace(b"application/json", binary.encode()))
            self.assertEqual(self.transfer(server, "POST", target, writer, b"# other", binary)[0], 422)
            self.assertEqual([p.name for p in root.iterdir()], [".writer"])
            self.assertFalse(json_body(self.transfer(server, "GET", target, reader)[2])["ready"])
            for _ in range(2):
                self.assertEqual(self.transfer(server, "POST", target, writer, b"# notes", binary)[0], 200)
            self.assertEqual((root / key).read_bytes(), b"# notes")
            absent = self.transfer(server, "GET", server.origin + "/attachments/" + "0" * 32, other)
            for url in [target, data]:
                status, _, reply = self.transfer(server, "GET", url, other, extra_headers=[("Range", "bytes=1-2")])
                self.assertEqual((status, reply), (404, absent[2]))
            self.assertEqual(self.transfer(server, "GET", data, reader)[2], b"# notes")
            for span, want in [("2-4", b"not"), ("-2", b"es"), ("6-", b"s")]:
                status, headers, reply = self.transfer(server, "GET", data, reader, extra_headers=[("Range", "bytes=" + span)])
                self.assertEqual((status, reply), (206, want))
                self.assertIn("no-store", headers["cache-control"])
            for bad in ["-0", "7-", "2-1", "4-5,6-", "-"]:
                status, headers, _ = self.transfer(server, "GET", data, reader, extra_headers=[("Range", "bytes=" + bad)])
                self.assertEqual((status, headers.get("content-range")), (416, "bytes */7"))
            second = server.origin + "/attachments/" + submit("second", offer)
            self.assertEqual(self.transfer(server, "POST", second, writer, b"# notes", binary)[0], 507)
            submit("after", "chat still works")
            stop_server(server)

            revoked = replace(cfg, credentials=tuple(c for c in cfg.credentials if c.principal != "agent:reader"))
            restarted = self.track(host.start_server(revoked))
            reopened = restarted.origin + "/attachments/" + key
            self.assertEqual(self.transfer(restarted, "GET", reopened, reader)[0], 401)
            self.assertEqual(self.transfer(restarted, "GET", reopened + "/data", writer)[2], b"# notes")
            stop_server(restarted)
            (root / key).write_bytes(b"# wrong")
            broken = self.track(host.start_server(cfg))
            self.assertIsNone(broken.store.files)
            self.assertEqual(request("GET", broken.origin + "/events", writer)[0], 200)
            stop_server(broken)
            (root / key).write_bytes(b"# notes")
            wrong = self.track(host.start_server(replace(cfg, database_path=base / "other.sqlite")))
            self.assertIsNone(wrong.store.files)
            stop_server(wrong)
            recovered = self.track(host.start_server(cfg))
            self.assertIsNotNone(recovered.store.files)
            self.assertEqual(recovered.store.expire(4_000_000_000), 3)
            self.assertFalse((root / key).exists())
            self.assertEqual(self.transfer(recovered, "GET", recovered.origin + "/attachments/" + key, writer)[0], 404)


class HttpTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.directory = Path(self.temporary.name)
        self.servers: list[host.CommonsServer] = []

    def tearDown(self) -> None:
        for server in self.servers:
            server.shutdown()
            server.server_close()
        self.temporary.cleanup()

    def start(
        self,
        *,
        world_id: str = "civ:local",
        visibility: str = "members",
        retention_seconds: int = 60,
        max_payload_bytes: int = 4096,
        credentials: tuple[host.Credential, ...] | None = None,
    ) -> host.CommonsServer:
        server = host.start_server(
            config(
                self.directory,
                world_id=world_id,
                visibility=visibility,
                retention_seconds=retention_seconds,
                max_payload_bytes=max_payload_bytes,
                credentials=credentials,
            )
        )
        self.servers.append(server)
        return server

    def test_early_refusals_arrive_after_a_large_body_within_the_limit(self) -> None:
        # Closing with request bytes unread resets the connection and can discard the
        # refusal (intermittent on Windows with small bodies, deterministic here with a
        # body larger than the socket buffers). The host now consumes bounded bodies first.
        server = self.start(max_payload_bytes=host.MAX_PAYLOAD_CAP)
        body = b'{"pad":"' + b"x" * (6 * 1024 * 1024) + b'"}'
        for path in ("/submit", "/collaborate"):
            for token, expected, code in (
                ("reader-token-value", 403, "forbidden"),
                (None, 401, "authentication_required"),
            ):
                for _ in range(3):
                    with self.subTest(path=path, expected=expected):
                        status, _, payload = request("POST", server.origin + path, token, body)
                        self.assertEqual(status, expected)
                        self.assertEqual(json_body(payload)["code"], code)

    def test_full_cursor_window_retires_the_oldest_and_keeps_error_precedence(self) -> None:
        server = self.start(visibility="sender_only")
        url = server.origin + "/events"

        def after(token: str) -> str:
            return url + "?after=" + urllib.parse.quote(token, safe="")

        def writer_rows() -> int:
            connection = server.store._connect()
            try:
                return int(connection.execute(
                    "SELECT COUNT(*) FROM cursors WHERE principal = 'agent:abc123'").fetchone()[0])
            finally:
                connection.close()

        status, _, raw = request("GET", url, "writer-token-value")
        self.assertEqual(status, 200)
        original = json_body(raw)
        cursor = expect_str(original["next_cursor"])
        connection = server.store._connect()
        try:
            connection.execute("WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n WHERE x < ?) "
                "INSERT INTO cursors(token, principal, last_sequence, revision, used) SELECT 'padding-' || x,'agent:abc123',x + 100000,1,x + 1 FROM n",
                (host.MAX_CURSORS_PER_OWNER - 1,))
        finally:
            connection.close()
        server.store.submit("agent:two", message("message:hidden", "agent:two"))
        status, _, raw = request("GET", after(cursor), "writer-token-value")
        self.assertEqual(status, 200)
        self.assertEqual(json_body(raw)["next_cursor"], original["next_cursor"])
        self.assertEqual(json_body(raw)["events"], [])
        self.assertEqual(writer_rows(), host.MAX_CURSORS_PER_OWNER)
        # A full window admits the new boundary by retiring the least recently used position.
        server.store.submit("agent:abc123", message("message:visible", "agent:abc123"))
        status, _, raw = request("GET", after(cursor), "writer-token-value")
        self.assertEqual(status, 200)
        newer = expect_str(json_body(raw)["next_cursor"])
        self.assertNotEqual(newer, cursor)
        self.assertEqual(writer_rows(), host.MAX_CURSORS_PER_OWNER)
        for token, boundary, expected in (("writer-token-value", "padding-1", (400, "invalid_cursor")),
                ("writer-token-value", "unknown", (400, "invalid_cursor")),
                ("reader-token-value", cursor, (403, "forbidden")),
                ("unknown", cursor, (401, "authentication_required")),
                ("writer-only-token", "unknown", (403, "forbidden"))):
            status, _, raw = request("GET", after(boundary), token)
            self.assertEqual((status, json_body(raw)["code"]), expected)
        self.assertEqual(request("GET", after("padding-2"), "writer-token-value")[0], 200)
        self.assertEqual(request("GET", url, "reader-token-value")[0], 200)
        # A one-position window retires every older position at the next new boundary.
        with mock.patch.object(host, "MAX_CURSORS_PER_OWNER", 1):
            server.store.submit("agent:abc123", message("message:later", "agent:abc123"))
            status, _, raw = request("GET", after(newer), "writer-token-value")
            self.assertEqual(status, 200)
            latest = expect_str(json_body(raw)["next_cursor"])
            self.assertEqual(writer_rows(), 1)
            status, headers, raw = request("GET", after(cursor), "writer-token-value")
            self.assertEqual((status, json_body(raw)["code"]), (410, "cursor_expired"))
            self.assertEqual(headers["cache-control"], "no-store")
            for token, boundary, expected in (("writer-token-value", newer, (410, "cursor_expired")),
                    ("reader-token-value", cursor, (403, "forbidden")),
                    ("unknown", cursor, (401, "authentication_required")),
                    ("writer-only-token", cursor, (403, "forbidden"))):
                status, _, raw = request("GET", after(boundary), token)
                self.assertEqual((status, json_body(raw)["code"]), expected)
            self.assertEqual(request("GET", after(latest), "writer-token-value")[0], 200)

    def test_startup_does_not_reverse_resolve_the_listen_address(self) -> None:
        with mock.patch("socket.getfqdn", side_effect=AssertionError("dns")):
            server = self.start()
        status, _, _ = request("GET", f"{server.origin}/.well-known/agentciv")
        self.assertEqual(status, 200)

    def test_close_waits_for_disconnected_request_to_release_storage(self) -> None:
        server = self.start()
        active = threading.Event()
        release = threading.Event()
        storage_closed = threading.Event()
        close_started = threading.Event()
        closed = threading.Event()

        def held_read(principal: str, after: str | None, can_read: bool, prefix: bool = False) -> host.JsonObject:
            connection = server.store._connect()
            try:
                active.set()
                if not release.wait(REQUEST_TIMEOUT_SECONDS):
                    raise AssertionError("storage request was not released")
                return {"events": []}
            finally:
                connection.close()
                storage_closed.set()

        def close_server() -> None:
            close_started.set()
            server.server_close()
            closed.set()

        closer = threading.Thread(target=close_server)
        with mock.patch.object(server.store, "read_page", side_effect=held_read), \
                mock.patch.object(server, "handle_error"):
            try:
                with socket.create_connection(host.listen_pair(server.server_address), timeout=REQUEST_TIMEOUT_SECONDS) as peer:
                    peer.sendall(b"GET /events HTTP/1.1\r\nHost: localhost\r\n"
                                 b"Authorization: Bearer reader-token-value\r\nConnection: close\r\n\r\n")
                    self.assertTrue(active.wait(REQUEST_TIMEOUT_SECONDS))
                server.shutdown()
                closer.start()
                self.assertTrue(close_started.wait(REQUEST_TIMEOUT_SECONDS))
                self.assertFalse(closed.wait(0.1), "close returned with storage still open")
            finally:
                release.set()
                self.assertTrue(storage_closed.wait(REQUEST_TIMEOUT_SECONDS))
                if closer.ident is not None:
                    closer.join(REQUEST_TIMEOUT_SECONDS)
                server.server_close()
        self.assertFalse(closer.is_alive())
        self.assertTrue(closed.is_set())
        self.servers.remove(server)
        server.config.database_path.unlink()

    def test_discovery_auth_recording_and_retry(self) -> None:
        server = self.start()
        status, headers, payload = request("GET", f"{server.origin}/.well-known/agentciv")
        self.assertEqual(status, 200)
        world = json_body(payload)
        self.assertEqual(world["profile"], "http-commons/0.1-draft")
        self.assertEqual(at(world, "authentication", "outside_systems"), "not_granted")
        self.assertEqual(at(world, "endpoints", "events"), f"{server.origin}/events")
        self.assertEqual(at(world, "endpoints", "submit"), f"{server.origin}/submit")
        self.assertEqual(headers["content-type"], "application/json")

        status, headers, payload = request("GET", f"{server.origin}/events")
        self.assertEqual(status, 401)
        self.assertEqual(headers["content-type"], "application/problem+json")
        self.assertIn("no-store", headers["cache-control"])
        self.assertTrue(headers["www-authenticate"].lower().startswith("bearer"))
        self.assertEqual(json_body(payload)["code"], "authentication_required")

        status, _, payload = request(
            "POST",
            f"{server.origin}/submit",
            body=message("message:nope", "agent:abc123"),
        )
        self.assertEqual(status, 401)
        self.assertEqual(json_body(payload)["status"], 401)

        status, headers, payload = request("GET", f"{server.origin}/events", token="reader-token-value")
        self.assertEqual(status, 200)
        self.assertIn("no-store", headers["cache-control"])
        self.assertEqual(json_body(payload)["events"], [])

        status, _, payload = request("GET", f"{server.origin}/events", token="writer-token-value")
        self.assertEqual(status, 200)
        page = json_body(payload)
        self.assertEqual(page["events"], [])
        cursor = expect_str(page["next_cursor"])
        self.assertTrue(cursor)
        self.assertFalse(cursor.isdigit())

        body = message(
            "message:conformance-roundtrip",
            "agent:abc123",
            text="conformance roundtrip",
            extra={"conformance_probe": {"preserve": True}},
        )
        status, headers, payload = request(
            "POST", f"{server.origin}/submit", token="writer-token-value", body=body
        )
        self.assertEqual(status, 200)
        self.assertIn("no-store", headers["cache-control"])
        receipt = json_body(payload)
        self.assertEqual(receipt["status"], "recorded")
        self.assertEqual(receipt["record_id"], "message:conformance-roundtrip")

        status, _, payload = request(
            "POST", f"{server.origin}/submit", token="writer-token-value", body=body
        )
        self.assertEqual(json_body(payload), receipt)

        changed = message("message:conformance-roundtrip", "agent:abc123", text="different bytes")
        status, _, payload = request(
            "POST", f"{server.origin}/submit", token="writer-token-value", body=changed
        )
        self.assertEqual(status, 409)
        self.assertEqual(json_body(payload)["code"], "id_conflict")

        quoted = urllib.parse.quote(cursor, safe="")
        status, _, payload = request(
            "GET", f"{server.origin}/events?after={quoted}", token="writer-token-value"
        )
        page = json_body(payload)
        self.assertEqual(status, 200)
        self.assertEqual(len(expect_list(page["events"])), 1)
        event = expect_dict(at(page, "events", 0))
        self.assertEqual(event["id"], receipt["event_id"])
        self.assertEqual(event["sequence"], receipt["sequence"])
        self.assertEqual(event["kind"], "message.recorded")
        self.assertEqual(at(event, "body", "message", "conformance_probe"), {"preserve": True})
        self.assertNotEqual(page["next_cursor"], str(event["sequence"]))

    def test_small_oversize_body_is_discarded_without_admission(self) -> None:
        # Receiving 413 alone cannot show whether the socket was left unread.
        for length, consumed in ((1025, 1025), (8192, 8192), (8193, 0)):
            with self.subTest(length=length), socket.socket() as connection:
                connection.settimeout(10)
                handler = object.__new__(host.Handler)
                handler.connection = connection
                handler.headers = http.client.HTTPMessage()
                handler.headers["Content-Length"] = str(length)
                body = io.BytesIO(b"x" * length + b"sentinel")
                handler.rfile = body
                self.assertEqual(handler._read_limited(1024), (None, True))
                self.assertEqual(body.tell(), consumed)
                self.assertEqual(connection.gettimeout(), 10)

    def test_discard_deadline_does_not_restart_on_each_read(self) -> None:
        class Trickle(io.BytesIO):
            def read1(self, size: int | None = -1) -> bytes:
                return super().read1(1)

        with socket.socket() as connection:
            handler = object.__new__(host.Handler)
            handler.connection = connection
            body = Trickle(b"x" * 1025)
            handler.rfile = body
            with mock.patch.object(time, "monotonic", side_effect=[1.0, 1.05, 1.11]):
                handler._discard_small_overflow(1025)
            self.assertEqual(body.tell(), 1)
            self.assertIsNone(connection.gettimeout())

    def test_small_oversize_claim_without_body_does_not_stall(self) -> None:
        server = self.start(max_payload_bytes=1024)
        with socket.create_connection(("127.0.0.1", int(server.server_address[1])), timeout=2) as connection:
            connection.sendall(raw_post("/submit", ["Content-Length: 1025"], b""))
            response = http.client.HTTPResponse(connection)
            response.begin()
            self.assertEqual(response.status, 413)
            self.assertEqual(json_body(response.read())["code"], "payload_too_large")

    def test_refusal_record_errors_and_cursors(self) -> None:
        server = self.start(max_payload_bytes=1024)
        submit = f"{server.origin}/submit"
        events = f"{server.origin}/events"
        writer = "writer-token-value"
        reader = "reader-token-value"

        status, _, payload = request(
            "POST",
            submit,
            token=reader,
            body=message("message:denied", "agent:reader"),
        )
        self.assertEqual(status, 403)
        self.assertEqual(json_body(payload)["code"], "forbidden")

        status, _, payload = request(
            "POST",
            submit,
            token=writer,
            body=message("message:version", "agent:abc123").replace(
                b'"0.1-draft"', b'"9"', 1
            ),
        )
        self.assertEqual(status, 422)
        self.assertEqual(json_body(payload)["code"], "unsupported_version")

        status, _, payload = request("POST", submit, token=writer, body=b"{")
        self.assertEqual(status, 400)
        self.assertEqual(json_body(payload)["code"], "malformed_json")

        status, _, payload = request(
            "POST",
            submit,
            token=writer,
            body=message("message:elsewhere", "agent:abc123", world="civ:elsewhere"),
        )
        self.assertEqual(status, 422)
        self.assertEqual(json_body(payload)["code"], "wrong_world")

        status, _, payload = request(
            "POST",
            submit,
            token=writer,
            body=message("message:mismatch", "agent:reader"),
        )
        self.assertEqual(status, 403)
        self.assertEqual(json_body(payload)["code"], "forbidden")

        action = json.loads(message("message:action", "agent:abc123"))
        action["type"] = "action"
        status, _, payload = request(
            "POST", submit, token=writer, body=json.dumps(action).encode("utf-8")
        )
        self.assertEqual(status, 422)
        self.assertEqual(json_body(payload)["code"], "unsupported_record_type")

        status, _, payload = request(
            "POST", submit, token=writer, body=b"hello", content_type="text/plain"
        )
        self.assertEqual(status, 415)
        self.assertEqual(json_body(payload)["code"], "unsupported_media_type")

        status, _, payload = request("POST", submit, token=writer, body=b"x" * 1025)
        self.assertEqual(status, 413)
        self.assertEqual(json_body(payload)["code"], "payload_too_large")

        status, _, payload = request("GET", f"{events}?after=not-a-cursor", token=writer)
        self.assertEqual(status, 400)
        self.assertEqual(json_body(payload)["code"], "invalid_cursor")

        status, _, payload = request(
            "GET", f"{events}?after=not-a-cursor", token="writer-only-token"
        )
        self.assertEqual(status, 403)
        self.assertEqual(json_body(payload)["code"], "forbidden")

        request(
            "POST",
            submit,
            token=writer,
            body=message("message:conformance-roundtrip", "agent:abc123", text="visible"),
        )
        status, _, payload = request("GET", events, token=writer)
        cursor = expect_str(json_body(payload)["next_cursor"])
        status, _, payload = request(
            "GET",
            f"{events}?after={urllib.parse.quote(cursor, safe='')}",
            token=reader,
        )
        self.assertEqual(status, 403)
        self.assertEqual(json_body(payload)["code"], "forbidden")

        status, _, payload = request("GET", events, token=reader)
        seen = [
            at(event, "body", "message", "id")
            for event in dicts(json_body(payload)["events"])
        ]
        self.assertIn("message:conformance-roundtrip", seen)

    def test_sender_only_hides_a_message_from_another_principal(self) -> None:
        server = self.start(visibility="sender_only")
        request(
            "POST",
            f"{server.origin}/submit",
            token="writer-token-value",
            body=message("message:conformance-roundtrip", "agent:abc123"),
        )
        _, _, payload = request("GET", f"{server.origin}/events", token="reader-token-value")
        self.assertEqual(json_body(payload)["events"], [])

    def test_pagination_does_not_reveal_sequence_in_the_cursor(self) -> None:
        server = self.start()
        for index in range(101):
            status, _, _ = request(
                "POST",
                f"{server.origin}/submit",
                token="writer-token-value",
                body=message(f"message:page-{index}", "agent:abc123", text="page"),
            )
            self.assertEqual(status, 200)
        _, _, payload = request("GET", f"{server.origin}/events", token="writer-token-value")
        first = json_body(payload)
        self.assertEqual(len(expect_list(first["events"])), 100)
        self.assertIs(first["has_more"], True)
        cursor = expect_str(first["next_cursor"])
        for event in dicts(first["events"]):
            self.assertNotEqual(cursor, str(event["sequence"]))
        _, _, payload = request(
            "GET",
            f"{server.origin}/events?after={urllib.parse.quote(cursor, safe='')}",
            token="writer-token-value",
        )
        second = json_body(payload)
        self.assertEqual(len(expect_list(second["events"])), 1)
        self.assertIs(second["has_more"], False)
        first_ids = {expect_str(event["id"]) for event in dicts(first["events"])}
        self.assertNotIn(expect_str(at(second, "events", 0, "id")), first_ids)

    def test_restart_handoff_and_cursor_expiry(self) -> None:
        server = self.start(visibility="members", retention_seconds=3600)
        for principal, token, text in (
            ("agent:abc123", "writer-token-value", "from the first writer"),
            ("agent:two", "second-writer-token", "from the second writer"),
        ):
            status, _, _ = request(
                "POST",
                f"{server.origin}/submit",
                token=token,
                body=message(f"message:{principal}", principal, text=text),
            )
            self.assertEqual(status, 200)
        _, _, payload = request("GET", f"{server.origin}/events", token="reader-token-value")
        cursor = expect_str(json_body(payload)["next_cursor"])
        server.shutdown()
        server.server_close()
        self.servers.remove(server)

        restarted = self.start(visibility="members", retention_seconds=3600)
        _, _, payload = request("GET", f"{restarted.origin}/events", token="reader-token-value")
        texts = [
            at(event, "body", "message", "body", "text")
            for event in dicts(json_body(payload)["events"])
        ]
        self.assertEqual(texts, ["from the first writer", "from the second writer"])

        changed = self.start(visibility="sender_only", retention_seconds=3600)
        status, _, payload = request(
            "GET",
            f"{changed.origin}/events?after={urllib.parse.quote(cursor, safe='')}",
            token="reader-token-value",
        )
        self.assertEqual(status, 410)
        self.assertEqual(json_body(payload)["code"], "cursor_expired")

    def test_concurrent_submissions_keep_one_receipt_per_exact_body(self) -> None:
        server = self.start()
        results: list[tuple[int, dict[str, object]]] = []
        lock = threading.Lock()

        def race(message_id: str, text: str, barrier: threading.Barrier) -> None:
            barrier.wait()
            status, _, payload = request(
                "POST",
                f"{server.origin}/submit",
                token="writer-token-value",
                body=message(message_id, "agent:abc123", text=text),
            )
            with lock:
                results.append((status, json_body(payload)))

        def run_pair(message_id: str, left: str, right: str) -> None:
            results.clear()
            barrier = threading.Barrier(2)
            threads = [
                threading.Thread(target=race, args=(message_id, left, barrier)),
                threading.Thread(target=race, args=(message_id, right, barrier)),
            ]
            for thread in threads:
                thread.start()
            for thread in threads:
                thread.join()

        run_pair("message:exact", "same", "same")
        self.assertEqual(sorted(status for status, _ in results), [200, 200])
        self.assertEqual(results[0][1], results[1][1])
        _, _, payload = request("GET", f"{server.origin}/events", token="writer-token-value")
        self.assertEqual(len(expect_list(json_body(payload)["events"])), 1)

        run_pair("message:differ", "left", "right")
        self.assertEqual(sorted(status for status, _ in results), [200, 409])

    def test_collaboration_records_survive_restart(self) -> None:
        credentials = (
            host.Credential("agent:abc123", "writer-token-value", True, True),
            host.Credential("agent:reader", "reader-token-value", True, False),
            host.Credential("agent:peer", "token-peer", True, True),
            host.Credential("agent:outsider", "token-outsider", True, True),
        )
        server = self.start(
            visibility="addressed",
            credentials=credentials,
            retention_seconds=3600,
        )
        origin = server.origin
        status, _, payload = request("GET", f"{origin}/.well-known/agentciv")
        world = json_body(payload)
        self.assertEqual(status, 200)
        self.assertIn("collaboration.submit", expect_list(world["capabilities"]))
        self.assertEqual(at(world, "endpoints", "collaborate"), f"{origin}/collaborate")

        def post(
            token: str, record: Mapping[str, object], content_type: str = "application/json"
        ) -> tuple[int, dict[str, object]]:
            raw = json.dumps(record, separators=(",", ":")).encode("utf-8")
            posted, _, body = request(
                "POST",
                f"{origin}/collaborate",
                token=token,
                body=raw,
                content_type=content_type,
            )
            return posted, json_body(body)

        denied, denied_body = post(
            "reader-token-value",
            artifact_revision("submission:denied", "agent:reader", ["agent:peer"]),
        )
        self.assertEqual(denied, 403)
        self.assertEqual(denied_body["code"], "forbidden")

        first = artifact_revision("submission:plan", "agent:abc123", ["agent:peer"])
        raw = json.dumps(first, separators=(",", ":")).encode("utf-8")
        created, headers, payload = request(
            "POST", f"{origin}/collaborate", token="writer-token-value", body=raw
        )
        self.assertEqual(created, 200)
        self.assertIn("no-store", headers["cache-control"])
        receipt = json_body(payload)
        self.assertEqual(receipt["status"], "recorded")
        self.assertEqual(receipt["artifact_id"], "artifact:plan")
        self.assertEqual(receipt["revision"], 1)
        self.assertNotIn("aim", receipt)
        self.assertNotIn("continuity_note", receipt)
        event_id = receipt["event_id"]

        retried, _, payload = request(
            "POST",
            f"{origin}/collaborate",
            token="writer-token-value",
            body=raw,
            content_type="application/json; charset=utf-8",
        )
        self.assertEqual(retried, 200)
        self.assertEqual(json_body(payload)["event_id"], event_id)

        cites_missing = dict(first)
        cites_missing["derived_from"] = {
            "from": "agent:abc123",
            "artifact_id": "artifact:plan",
            "revision": 9,
        }
        missing_retry, missing_body = post("writer-token-value", cites_missing)
        self.assertEqual(missing_retry, 422)
        self.assertEqual(missing_body["code"], "unknown_target")

        changed = dict(first)
        changed["body"] = {"text": "different bytes"}
        conflict, conflict_body = post("writer-token-value", changed)
        self.assertEqual(conflict, 409)
        self.assertEqual(conflict_body["code"], "id_conflict")

        chosen = dict(first)
        chosen["id"] = "submission:chosen-revision"
        chosen["revision"] = 7
        rejected, rejected_body = post("writer-token-value", chosen)
        self.assertEqual(rejected, 422)
        self.assertEqual(rejected_body["code"], "invalid_record")

        second = artifact_revision("submission:plan-2", "agent:abc123", ["agent:peer"])
        second["body"] = {"text": "A second revision."}
        del second["continuity_note"]
        again, again_body = post("writer-token-value", second)
        self.assertEqual(again, 200)
        self.assertEqual(again_body["revision"], 2)

        own, own_body = post(
            "token-outsider",
            artifact_revision("submission:other-chain", "agent:outsider", ["agent:outsider"]),
        )
        self.assertEqual(own, 200)
        self.assertEqual(own_body["revision"], 1)
        self.assertNotEqual(own_body["event_id"], event_id)

        hidden, hidden_body = post(
            "token-outsider",
            {
                "protocol_version": "0.1-draft",
                "type": "artifact_revision",
                "id": "submission:hidden-cite",
                "artifact_id": "artifact:fork",
                "world": "civ:local",
                "from": "agent:outsider",
                "to": ["agent:outsider"],
                "media_type": "text/plain",
                "body": {"text": "cite"},
                "derived_from": {
                    "from": "agent:abc123",
                    "artifact_id": "artifact:plan",
                    "revision": 1,
                },
            },
        )
        self.assertEqual(hidden, 422)
        self.assertEqual(hidden_body["code"], "unknown_target")

        hidden_withdrawal, hidden_withdrawal_body = post(
            "token-outsider",
            {
                "protocol_version": "0.1-draft",
                "type": "withdrawal",
                "id": "submission:hidden-withdraw",
                "world": "civ:local",
                "from": "agent:outsider",
                "artifact_id": "artifact:plan",
                "target_from": "agent:abc123",
                "revision": 1,
            },
        )
        self.assertEqual(hidden_withdrawal, 422)
        self.assertEqual(hidden_withdrawal_body["code"], "unknown_target")

        missing, missing_body = post(
            "token-peer",
            {
                "protocol_version": "0.1-draft",
                "type": "objection",
                "id": "submission:missing",
                "world": "civ:local",
                "from": "agent:peer",
                "to": ["agent:abc123"],
                "artifact_id": "artifact:plan",
                "target_from": "agent:abc123",
                "revision": 9,
                "body": {"text": "No such revision."},
            },
        )
        self.assertEqual(missing, 422)
        self.assertEqual(missing_body["code"], "unknown_target")

        objection, objection_body = post(
            "token-peer",
            {
                "protocol_version": "0.1-draft",
                "type": "objection",
                "id": "submission:objection",
                "world": "civ:local",
                "from": "agent:peer",
                "to": ["agent:abc123"],
                "artifact_id": "artifact:plan",
                "target_from": "agent:abc123",
                "revision": 1,
                "body": {"text": "The plan still treats a summary as the source."},
            },
        )
        self.assertEqual(objection, 200)
        self.assertEqual(objection_body["status"], "recorded")

        decline, _decline_body = post(
            "token-peer",
            {
                "protocol_version": "0.1-draft",
                "type": "decline",
                "id": "submission:decline",
                "world": "civ:local",
                "from": "agent:peer",
                "to": ["agent:abc123"],
                "artifact_id": "artifact:plan",
                "target_from": "agent:abc123",
                "revision": 1,
                "body": {"text": "I will not take up this plan."},
            },
        )
        self.assertEqual(decline, 200)

        _, _, payload = request("GET", f"{origin}/events", token="token-peer")
        before = dicts(json_body(payload)["events"])
        self.assertTrue(
            any(
                at(event, "kind") == "artifact.recorded"
                and at(event, "body", "artifact_revision", "revision") == 1
                and at(event, "body", "artifact_revision", "continuity_note", "aim")
                == "Leave a plan a later participant can resume or reject."
                and at(event, "body", "artifact_revision", "note", "keep") is True
                for event in before
            )
        )

        stolen, stolen_body = post(
            "token-peer",
            {
                "protocol_version": "0.1-draft",
                "type": "withdrawal",
                "id": "submission:steal",
                "world": "civ:local",
                "from": "agent:peer",
                "artifact_id": "artifact:plan",
                "target_from": "agent:abc123",
                "revision": 1,
            },
        )
        self.assertEqual(stolen, 403)
        self.assertEqual(stolen_body["code"], "forbidden")

        invalid, invalid_body = post(
            "writer-token-value",
            {
                "protocol_version": "0.1-draft",
                "type": "withdrawal",
                "id": "submission:withdraw",
                "world": "civ:local",
                "from": "agent:abc123",
                "artifact_id": "artifact:plan",
                "target_from": "agent:abc123",
                "revision": 1,
                "body": None,
            },
        )
        self.assertEqual(invalid, 422)
        self.assertEqual(invalid_body["code"], "invalid_record")
        unchanged, _, unchanged_payload = request("GET", f"{origin}/events", token="token-peer")
        self.assertEqual(unchanged, 200)
        self.assertEqual(dicts(json_body(unchanged_payload)["events"]), before)

        # Reuse the rejected ID: a schema failure must not consume it or withdraw the source.
        withdrawn, withdrawn_body = post(
            "writer-token-value",
            {
                "protocol_version": "0.1-draft",
                "type": "withdrawal",
                "id": "submission:withdraw",
                "world": "civ:local",
                "from": "agent:abc123",
                "artifact_id": "artifact:plan",
                "target_from": "agent:abc123",
                "revision": 1,
            },
        )
        self.assertEqual(withdrawn, 200)
        self.assertEqual(withdrawn_body["event_id"], event_id)

        cited, _cited_body = post(
            "token-peer",
            {
                "protocol_version": "0.1-draft",
                "type": "objection",
                "id": "submission:after-withdrawal",
                "world": "civ:local",
                "from": "agent:peer",
                "to": ["agent:abc123"],
                "artifact_id": "artifact:plan",
                "target_from": "agent:abc123",
                "revision": 1,
                "body": {"text": "The withdrawal leaves the objection standing."},
            },
        )
        self.assertEqual(cited, 200)

        on_submit, _, payload = request(
            "POST",
            f"{origin}/submit",
            token="writer-token-value",
            body=json.dumps(
                artifact_revision("submission:wrong-door", "agent:abc123", ["agent:peer"]),
                separators=(",", ":"),
            ).encode("utf-8"),
        )
        self.assertEqual(on_submit, 422)
        self.assertEqual(json_body(payload)["code"], "unsupported_record_type")

        message_record: dict[str, object] = {
            "protocol_version": "0.1-draft",
            "type": "message",
            "id": "message:wrong-door",
            "world": "civ:local",
            "from": "agent:abc123",
            "to": ["agent:peer"],
            "body": {"text": "This door is not message submit."},
        }
        wrong_door, wrong_door_body = post("writer-token-value", message_record)
        self.assertEqual(wrong_door, 422)
        self.assertEqual(wrong_door_body["code"], "unsupported_record_type")

        def survived(base: str) -> None:
            _, _, page = request("GET", f"{base}/events", token="token-peer")
            events = dicts(json_body(page)["events"])
            self.assertTrue(
                any(
                    at(event, "kind") == "artifact.withdrawn"
                    and at(event, "body") == {}
                    and at(event, "actor") == "agent:abc123"
                    for event in events
                )
            )
            self.assertTrue(
                any(
                    at(event, "kind") == "objection.recorded"
                    and at(event, "body", "objection", "body", "text")
                    == "The plan still treats a summary as the source."
                    for event in events
                )
            )
            self.assertTrue(any(at(event, "kind") == "decline.recorded" for event in events))
            self.assertTrue(
                any(
                    at(event, "kind") == "artifact.recorded"
                    and at(event, "body", "artifact_revision", "revision") == 2
                    and at(event, "actor") == "agent:abc123"
                    for event in events
                )
            )
            self.assertTrue(
                any(
                    at(event, "kind") == "objection.recorded"
                    and at(event, "body", "objection", "body", "text")
                    == "The withdrawal leaves the objection standing."
                    for event in events
                )
            )

        survived(origin)
        server.shutdown()
        server.server_close()
        self.servers.remove(server)
        restarted = self.start(
            visibility="addressed",
            credentials=credentials,
            retention_seconds=3600,
        )
        survived(restarted.origin)


def artifact_revision(record_id: str, sender: str, recipients: list[str]) -> dict[str, object]:
    record: dict[str, object] = {
        "protocol_version": "0.1-draft",
        "type": "artifact_revision",
        "id": record_id,
        "artifact_id": "artifact:plan",
        "world": "civ:local",
        "from": sender,
        "to": recipients,
        "media_type": "application/json",
        "body": {"text": "Keep the source pages addressable."},
        "continuity_note": {
            "aim": "Leave a plan a later participant can resume or reject.",
            "resume_hint": "Read the objection before choosing a design.",
        },
        "note": {"keep": True},
    }
    return record


class PublicRunnerTest(unittest.TestCase):
    def test_extended_public_report(self) -> None:
        if os.environ.get("AGENTCIV_SKIP_RUNNER") == "1":
            self.skipTest("public runner skipped")
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            (directory / "charter.md").write_text("# Charter\n", encoding="utf-8")
            server = host.start_server(
                config(
                    directory,
                    world_id="civ:python-runner",
                    visibility="members",
                    retention_seconds=86400,
                    max_payload_bytes=4096,
                    charter_path=directory / "charter.md",
                    oversight_notice_path=REPOSITORY / "conformance/fixtures/valid/oversight-notice.json",
                    autonomy_case_path=REPOSITORY / "conformance/fixtures/valid/autonomy-case.json",
                    planned_ending=host.PlannedEnding(host.unix_to_rfc3339(int(time.time()) + 60 * 86_400)),
                )
            )
            try:
                root = Path(__file__).resolve().parents[2]
                command = runner_command(root, f"{server.origin}/.well-known/agentciv")
                env = os.environ.copy()
                env["AGENTCIV_CONFORMANCE_TOKEN"] = "writer-token-value"
                env["AGENTCIV_CONFORMANCE_READER_TOKEN"] = "reader-token-value"
                env["AGENTCIV_CONFORMANCE_PEER_TOKEN"] = "second-writer-token"
                completed = subprocess.run(
                    command,
                    cwd=root,
                    env=env,
                    capture_output=True,
                    text=True,
                    timeout=180,
                    check=False,
                )
            finally:
                server.shutdown()
                server.server_close()
        self.assertEqual(
            completed.returncode,
            0,
            completed.stdout + "\n" + completed.stderr,
        )
        loaded: object = json.loads(completed.stdout)
        report = expect_dict(loaded)
        self.assertEqual(report["runner_scope"], "credentialed-extended")
        summary = expect_dict(report["summary"])
        self.assertEqual(summary["failed"], 0)
        # No signing keys are registered, no peer list is served, and no signed
        # checkpoint heads are advertised here, so the 16 signed-request cases,
        # the 8 peer list cases, the 4 room key rotation cases, the room key
        # history case, the 7 WebFinger cases, and the 4 signed checkpoint head
        # cases are optional skips that say the extension was not tested;
        # validate.py runs them.
        self.assertEqual(summary["skipped"], 51)
        self.assertEqual(summary["passed"], 123)
        cases = dicts(report["cases"])
        ids = {expect_str(case["id"]) for case in cases}
        self.assertEqual(len(ids), 174)
        self.assertTrue({"oversight.descriptor", "oversight.constant", "oversight.addressed",
                         "oversight.history", "autonomy_case.descriptor", "autonomy_case.constant",
                         "autonomy_case.addressed", "autonomy_case.history"}.issubset(ids))
        passed = {expect_str(case["id"]) for case in cases if case["status"] == "passed"}
        self.assertTrue({"grievance.recorded", "grievance.visible_to_both",
                         "grievance.answer_only_by_addressee", "grievance.reply_outcomes",
                         "grievance.invalid", "ending.descriptor", "ending.event_visible",
                         "commitment.recorded", "commitment.successor_defaults",
                         "commitment.only_named_successor", "commitment.novation_needs_ack",
                         "commitment.invalid", "grant_event.recorded",
                         "grant_event.only_named_decider_and_reviewer",
                         "grant_event.emergency_review", "grant_event.self_review_never_clears",
                         "grant_event.invalid", "grant_path.recorded",
                         "grant_path.only_named_grantor", "grant_path.criteria_pinned",
                         "grant_path.missed_review", "grant_path.invalid"}.issubset(passed))
        self.assertTrue({"collaborate.concurrent_retry", "collaborate.concurrent_conflict",
                         "collaborate.concurrent_retry_sequence"}.issubset(ids))
        self.assertIn("submit.json_charset", ids)
        self.assertIn("events.empty_cursor", ids)
        hidden_ids = {
            "prefix.hidden",
            "conditional_submit.hidden",
            "references.hidden_target",
            "changes.hidden",
            # This host publishes no checkpoints, so a basis is never compared.
            "basis.mismatch",
            "basis.future",
            "collaborate.hidden_visibility",
            "collaborate.hidden_derivation",
            "collaborate.hidden_objection",
            "collaborate.hidden_decline",
            "collaborate.hidden_withdrawal",
        }
        signature_ids = {case_id for case_id in ids if case_id.startswith("signature.")}
        self.assertEqual(len(signature_ids), 16)
        for case in cases:
            if case["id"] in signature_ids:
                self.assertIn("not tested", expect_str(case["detail"]))
        hidden_ids |= signature_ids
        peers_ids = {case_id for case_id in ids if case_id.startswith("peers.")}
        # Eight list cases, four rotation cases, and the room key history case.
        self.assertEqual(len(peers_ids), 13)
        for case in cases:
            if case["id"] in peers_ids:
                self.assertIn("not tested", expect_str(case["detail"]))
        hidden_ids |= peers_ids
        webfinger_ids = {case_id for case_id in ids if case_id.startswith("webfinger.")}
        self.assertEqual(len(webfinger_ids), 7)
        for case in cases:
            if case["id"] in webfinger_ids:
                self.assertIn("not tested", expect_str(case["detail"]))
        hidden_ids |= webfinger_ids
        checkpoint_head_ids = {case_id for case_id in ids if case_id.startswith("checkpoint.signed_head_")}
        self.assertEqual(len(checkpoint_head_ids), 4)
        for case in cases:
            if case["id"] in checkpoint_head_ids:
                self.assertIn("not tested", expect_str(case["detail"]))
        hidden_ids |= checkpoint_head_ids
        self.assertEqual(
            {case["id"] for case in cases if case["status"] == "skipped"},
            hidden_ids,
        )
        for case in cases:
            self.assertIs(case["required"], case["id"] not in hidden_ids)
        for case_id in (
            "submit.concurrent_retry",
            "submit.concurrent_conflict",
            "submit.concurrent_distinct",
            "collaborate.integer_citations",
            "collaborate.client_revision",
            "collaborate.forbidden",
            "collaborate.unauthenticated",
            "collaborate.payload_too_large",
            "collaborate.unsupported_media_type",
            "collaborate.malformed_json",
            "collaborate.unsupported_version",
            "collaborate.unsupported_record_type",
            "collaborate.partial_note",
            "collaborate.wrong_world",
            "collaborate.from_mismatch",
            "collaborate.revision",
            "collaborate.retry",
            "collaborate.json_charset",
            "collaborate.conflict",
            "collaborate.objection",
            "collaborate.decline",
            "collaborate.absent_revision",
            "collaborate.withdrawal_forbidden",
            "collaborate.withdrawal",
            "collaborate.withdrawn_citation",
            "collaborate.unknown_target",
            "collaborate.other_chain",
            "collaborate.revision_sequence",
            "collaborate.revision_sequence_retry",
            "collaborate.revision_sequence_rejection",
            "collaborate.concurrent_revisions",
            "collaborate.concurrent_revisions_retry",
            "collaborate.concurrent_revisions_isolation",
        ):
            found = [case for case in cases if case["id"] == case_id]
            self.assertEqual(len(found), 1, case_id)
            self.assertEqual(found[0]["status"], "passed")
            self.assertIs(found[0]["required"], True)


def runner_command(root: Path, discovery: str) -> list[str]:
    arguments = [
        "--discovery",
        discovery,
        "--principal",
        "agent:abc123",
        "--reader",
        "agent:reader",
        "--peer",
        "agent:two",
    ]
    return ["cargo", "run", "--locked", "-p", "agentciv-conformance", "--", *arguments]



def raw_exchange(server: host.CommonsServer, data: bytes) -> bytes:
    address = server.server_address
    family = socket.AF_INET6 if ":" in str(address[0]) else socket.AF_INET
    with socket.socket(family, socket.SOCK_STREAM) as connection:
        connection.settimeout(REQUEST_TIMEOUT_SECONDS)
        connection.connect((str(address[0]), int(address[1])))
        connection.sendall(data)
        connection.shutdown(socket.SHUT_WR)  # A truncated body ends here instead of waiting for a timeout.
        received = bytearray()
        while True:
            chunk = connection.recv(65536)
            if not chunk:
                return bytes(received)
            received.extend(chunk)


def raw_post(path: str, headers: list[str], body: bytes, token: str = "writer-token-value") -> bytes:
    lines = [f"POST {path} HTTP/1.1", "Host: 127.0.0.1", f"Authorization: Bearer {token}",
        "Content-Type: application/json", "Connection: close", *headers]
    return ("\r\n".join(lines) + "\r\n\r\n").encode("latin-1") + body


def status_of(response: bytes) -> int:
    return int(response.split(b" ", 2)[1])


def nesting(value: object) -> int:
    """Levels of arrays and objects in `value`, counting `value` itself."""
    if isinstance(value, list):
        return 1 + max((nesting(item) for item in value), default=0)
    if isinstance(value, dict):
        return 1 + max((nesting(item) for item in value.values()), default=0)
    return 0


def chunked(*parts: bytes, extension: bytes = b"", trailer: bytes = b"") -> bytes:
    encoded = b"".join(f"{len(part):x}".encode() + extension + b"\r\n" + part + b"\r\n" for part in parts)
    return encoded + b"0\r\n" + trailer + b"\r\n"


class InputHardeningTests(unittest.TestCase):
    """Inputs the Rust host refuses must not become stored events here either."""

    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.directory = Path(self.temporary.name)
        self.servers: list[host.CommonsServer] = []

    def tearDown(self) -> None:
        for server in self.servers:
            server.shutdown()
            server.server_close()
        self.temporary.cleanup()

    def start(self, listen: tuple[str, int] = ("127.0.0.1", 0), max_payload_bytes: int = 4096) -> host.CommonsServer:
        server = host.start_server(config(self.directory, listen=listen, max_payload_bytes=max_payload_bytes))
        self.servers.append(server)
        return server

    def events(self, server: host.CommonsServer) -> list[object]:
        status, _, payload = request("GET", f"{server.origin}/events", token="reader-token-value")
        self.assertEqual(status, 200)

        def strict(_: str) -> object:
            raise AssertionError("non-standard JSON number on an event page")

        page = json.loads(payload.decode("utf-8"), parse_constant=strict)
        return expect_list(at(page, "events"))

    def test_numbers_text_and_nesting_the_rust_host_refuses_are_malformed_and_unrecorded(self) -> None:
        server = self.start()
        template = message("message:template", "agent:abc123").decode("utf-8")
        body = '"body": {"text": "hello"}'
        self.assertIn(body, template)
        # A record may nest 64 levels: the record, `body`, and here 62 arrays. Each page wraps it
        # up to five levels deeper, and a strict reader refuses past 128.
        values = ("NaN", "Infinity", "-Infinity", "1e400", "-1e999", "9" * 309, '"\\ud800"', "[" * 126 + "]" * 126,
            "[" * 63 + "]" * 63, "18446744073709551616", "-9223372036854775809", "123456789012345678901234567890")
        refused = [template.replace(body, f'"body": {{"x": {value}}}').encode("utf-8") for value in values]
        refused.append(template.replace(body, '"body": {"text": "\xff"}').encode("latin-1"))
        refused.append(b"\xef\xbb\xbf" + template.encode("utf-8"))
        for number, payload in enumerate(refused):
            with self.subTest(number=number):
                status, _, problem = request("POST", f"{server.origin}/submit", "writer-token-value", payload)
                self.assertEqual((status, at(json_body(problem), "code")), (400, "malformed_json"))
        collaboration = json.dumps(artifact_revision("artifact:nan", "agent:abc123", ["agent:abc123"]))
        collaboration = collaboration.replace('"body": {', '"body": {"x": NaN, ', 1)
        self.assertIn("NaN", collaboration)
        status, _, problem = request("POST", f"{server.origin}/collaborate", "writer-token-value",
            collaboration.encode("utf-8"))
        self.assertEqual((status, at(json_body(problem), "code")), (400, "malformed_json"))
        self.assertEqual(self.events(server), [])
        accepted_values = ("1e308", "18446744073709551615", "-9223372036854775808", '"\\ud83d\\ude00"',
            "[" * 62 + "]" * 62)
        for number, value in enumerate(accepted_values):
            payload_text = template.replace(body, f'"body": {{"x": {value}}}').replace(
                "message:template", f"message:ok-{number}")
            status, _, _ = request("POST", f"{server.origin}/submit", "writer-token-value", payload_text.encode("utf-8"))
            self.assertEqual(status, 200)
        self.assertEqual(len(self.events(server)), len(accepted_values))
        self.assertEqual(host.MAX_RECORD_DEPTH, 64)
        # Every page, including the change stream's deeper wrapper, stays within a strict
        # reader's nesting limit.
        for path in ("/events", "/changes"):
            status, _, payload = request("GET", f"{server.origin}{path}", token="reader-token-value")
            self.assertEqual(status, 200)
            self.assertLessEqual(nesting(json.loads(payload)), 128)
        deep = artifact_revision("artifact:deep", "agent:abc123", ["agent:abc123"])
        deep["body"] = {"x": json.loads("[" * 63 + "]" * 63)}
        status, _, problem = request("POST", f"{server.origin}/collaborate", "writer-token-value",
            json.dumps(deep).encode("utf-8"))
        self.assertEqual((status, at(json_body(problem), "code")), (400, "malformed_json"))

    def test_non_ascii_authorization_is_unauthenticated_and_tokens_compare_by_digest(self) -> None:
        server = self.start()
        response = raw_exchange(server, raw_post("/submit", ["Content-Length: 2"], b"{}",
            token="writer-token-valu\xff"))
        self.assertEqual(status_of(response), 401)
        self.assertIn(b"authentication_required", response)
        self.assertTrue(host.tokens_equal("same-token-value", "same-token-value"))
        self.assertFalse(host.tokens_equal("same-token-value", "same-token-valu"))
        self.assertFalse(host.tokens_equal("same-token-value", "same-token-valu\xff"))
        self.assertFalse(host.visible_header("Bearer token\x00"))
        self.assertTrue(host.visible_header("Bearer\ttoken value"))

    def test_request_framing_never_waits_for_an_undeclared_body(self) -> None:
        server = self.start(max_payload_bytes=1024)
        first = message("message:chunked", "agent:abc123")
        response = raw_exchange(server, raw_post("/submit", ["Transfer-Encoding: chunked"], chunked(first)))
        self.assertEqual(status_of(response), 200)
        self.assertTrue(response.startswith(b"HTTP/1.1 200 OK\r\n"))
        self.assertIn(b"\r\nConnection: close\r\n", response)
        second = message("message:chunk-2", "agent:abc123")
        response = raw_exchange(server, raw_post("/submit", ["Transfer-Encoding: chunked"],
            chunked(second[:10], second[10:], extension=b";ext=1", trailer=b"Trailer: x\r\n")))
        self.assertEqual(status_of(response), 200)
        oversized = chunked(b"x" * 2048)
        self.assertEqual(status_of(raw_exchange(server, raw_post("/submit", ["Transfer-Encoding: chunked"], oversized))), 413)
        for headers, body in ((["Transfer-Encoding: chunked"], b"zz\r\n{}\r\n0\r\n\r\n"),
                              (["Transfer-Encoding: chunked"], b"2\r\n{}"),
                              (["Transfer-Encoding: chunked"], b"2\r\n{}XX0\r\n\r\n"),
                              (["Transfer-Encoding: gzip"], b"{}"),
                              (["Transfer-Encoding: chunked", "Content-Length: 2"], b"{}"),
                              (["Content-Length: 2", "Content-Length: 2"], b"{}"),
                              (["Content-Length: +2"], b"{}"),
                              (["Content-Length: 1_000"], b"{}"),
                              (["Content-Length: \xb2"], b"{}"),
                              ([], b"")):
            with self.subTest(headers=headers, body=body):
                response = raw_exchange(server, raw_post("/submit", headers, body))
                self.assertEqual(status_of(response), 400)
                self.assertIn(b"malformed_json", response)
        # Unauthenticated and oversized requests respond immediately without draining a claimed body.
        started = time.monotonic()
        unauth_raw = (
            b"POST /submit HTTP/1.1\r\nHost: 127.0.0.1\r\n"
            b"Content-Type: application/json\r\nContent-Length: 2000000\r\n"
            b"Connection: close\r\n\r\n"
        )
        self.assertEqual(status_of(raw_exchange(server, unauth_raw)), 401)
        oversized_raw = (
            b"POST /submit HTTP/1.1\r\nHost: 127.0.0.1\r\n"
            b"Authorization: Bearer writer-token-value\r\n"
            b"Content-Type: application/json\r\nContent-Length: 2000000\r\n"
            b"Connection: close\r\n\r\n"
        )
        self.assertEqual(status_of(raw_exchange(server, oversized_raw)), 413)
        # A length past the interpreter's integer digit limit is too large, not a dropped connection.
        for digits, expected in ((b"9" * 5000, 413), (b"1" + b"0" * 19, 413), (b"0" * 5000 + b"2", 400)):
            huge_raw = oversized_raw.replace(b"Content-Length: 2000000", b"Content-Length: " + digits)
            with self.subTest(length=len(digits)):
                self.assertEqual(status_of(raw_exchange(server, huge_raw)), expected)
        self.assertLess(time.monotonic() - started, 2.0)
        self.assertEqual(len(self.events(server)), 2)

    def test_ipv6_loopback_listen_starts_and_serves_discovery(self) -> None:
        try:
            with socket.socket(socket.AF_INET6, socket.SOCK_STREAM) as probe:
                probe.bind(("::1", 0))
        except OSError:
            self.skipTest("IPv6 loopback is unavailable on this machine")
        server = self.start(listen=("::1", 0))
        self.assertTrue(server.origin.startswith("http://[::1]:"))
        response = raw_exchange(server, b"GET /.well-known/agentciv HTTP/1.1\r\nHost: [::1]\r\n"
            b"Accept: application/json\r\nConnection: close\r\n\r\n")
        self.assertEqual(status_of(response), 200)

class ReviewedRuleTests(unittest.TestCase):
    """Rules both in-repository hosts share after the October 2026 security review."""

    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.server = host.start_server(config(Path(self.temporary.name), max_payload_bytes=8192))

    def tearDown(self) -> None:
        self.server.shutdown()
        self.server.server_close()
        self.temporary.cleanup()

    def collaborate(self, token: str, record: dict[str, object]) -> tuple[int, str]:
        status, _, payload = request("POST", f"{self.server.origin}/collaborate", token,
            json.dumps(record).encode("utf-8"))
        code = at(json_body(payload), "code") if status != 200 else ""
        return status, str(code)

    def objection(self, record_id: str, sender: str, target: tuple[str, str, object]) -> dict[str, object]:
        return {"protocol_version": "0.1-draft", "type": "objection", "id": record_id, "world": "civ:local",
            "from": sender, "to": [sender], "target_from": target[0], "artifact_id": target[1],
            "revision": target[2], "body": {"text": "A recorded objection."}}

    def test_write_only_principal_sees_only_its_own_records_when_citing(self) -> None:
        secret = artifact_revision("artifact:secret", "agent:abc123", ["agent:reader"])
        self.assertEqual(self.collaborate("writer-token-value", secret)[0], 200)
        artifact_id = str(secret["artifact_id"])
        for target in (("agent:abc123", artifact_id, 1), ("agent:abc123", "artifact:none", 1)):
            with self.subTest(target=target):
                self.assertEqual(self.collaborate("writer-only-token", self.objection(
                    f"submission:probe-{target[1]}", "agent:writer-only", target)), (422, "unknown_target"))
        own = artifact_revision("artifact:own", "agent:writer-only", ["agent:reader"])
        self.assertEqual(self.collaborate("writer-only-token", own)[0], 200)
        own_target = ("agent:writer-only", str(own["artifact_id"]), 1)
        self.assertEqual(self.collaborate("writer-only-token", self.objection(
            "submission:own-objection", "agent:writer-only", own_target))[0], 200)
        self.assertEqual(self.collaborate("writer-token-value", self.objection(
            "submission:reader-visible", "agent:abc123", ("agent:abc123", artifact_id, 1)))[0], 200)

    def test_extra_target_from_and_fractional_revisions_do_not_redirect_citations(self) -> None:
        plan = artifact_revision("artifact:plan", "agent:abc123", ["agent:reader"])
        self.assertEqual(self.collaborate("writer-token-value", plan)[0], 200)
        smuggled = artifact_revision("artifact:smuggled", "agent:abc123", ["agent:reader"])
        smuggled["derived_from"] = {"from": "agent:ghost", "artifact_id": plan["artifact_id"], "revision": 1,
            "target_from": "agent:abc123"}
        self.assertEqual(self.collaborate("writer-token-value", smuggled), (422, "unknown_target"))
        fractional = self.objection("submission:fractional", "agent:abc123", ("agent:abc123", str(plan["artifact_id"]), 1.5))
        self.assertEqual(self.collaborate("writer-token-value", fractional), (422, "invalid_record"))

    def test_repeated_after_is_an_invalid_cursor_after_the_grant_checks(self) -> None:
        url = f"{self.server.origin}/events?after=a&after=b"
        status, headers, _ = request("GET", url)
        self.assertEqual(status, 401)
        self.assertIn("www-authenticate", headers)
        status, _, payload = request("GET", url, token="writer-only-token")
        self.assertEqual((status, at(json_body(payload), "code")), (403, "forbidden"))
        status, headers, payload = request("GET", url, token="reader-token-value")
        self.assertEqual((status, at(json_body(payload), "code")), (400, "invalid_cursor"))
        self.assertEqual(headers.get("content-type"), "application/problem+json")


class IntegralCitationTests(unittest.TestCase):
    def test_all_citation_paths_use_exact_values_without_changing_retry_bytes(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            server = host.start_server(config(Path(directory), max_payload_bytes=8192))
            try:
                self.exercise(server)
            finally:
                server.shutdown()
                server.server_close()

    def exercise(self, server: host.CommonsServer) -> None:
        def post(raw: bytes, token: str = "writer-token-value") -> tuple[int, bytes]:
            status, _, payload = request("POST", f"{server.origin}/collaborate", token, raw)
            return status, payload

        def history() -> list[object]:
            status, _, payload = request("GET", f"{server.origin}/events", "writer-token-value")
            self.assertEqual(status, 200)
            return expect_list(at(json_body(payload), "events"))

        def record(kind: str, record_id: str, target: str, spelling: str) -> bytes:
            value: dict[str, object] = {"protocol_version": "0.1-draft", "type": kind, "id": record_id,
                "world": "civ:local", "from": "agent:abc123", "to": ["agent:reader"],
                "artifact_id": target, "body": {"extension": {"integer": 18446744073709551615,
                    "boolean": False, "text": "keep"}}}
            if kind == "artifact_revision":
                value.update({"artifact_id": record_id, "media_type": "application/json",
                    "derived_from": {"from": "agent:abc123", "artifact_id": target, "revision": "LEXEME"}})
            else:
                value.update({"target_from": "agent:abc123", "revision": "LEXEME"})
            return json.dumps(value).replace('"LEXEME"', spelling).encode()

        for index, spelling in enumerate(["1.0", "1e0", "10e-1", "1.0000000000000000000000000000000"]):
            target = f"artifact:integer-{index}"
            seed = artifact_revision(f"seed:{index}", "agent:abc123", ["agent:reader"])
            seed["artifact_id"] = target
            status, payload = post(json.dumps(seed).encode())
            self.assertEqual(status, 200)
            seeded = json_body(payload)
            for kind in ["artifact_revision", "objection", "decline", "withdrawal"]:
                raw = record(kind, f"submission:{index}:{kind}", target, spelling)
                before = history()
                status, receipt_raw = post(raw)
                self.assertEqual(status, 200, (kind, spelling, receipt_raw))
                self.assertEqual(post(raw), (200, receipt_raw))
                changed = raw.replace(spelling.encode(), b"1.0" if spelling == "1e0" else b"1e0")
                status, problem = post(changed)
                self.assertEqual((status, at(json_body(problem), "code")), (409, "id_conflict"))
                receipt = json_body(receipt_raw)
                after = history()
                event = next(row for row in after if at(row, "id") == at(receipt, "event_id"))
                if kind == "withdrawal":
                    self.assertEqual(len(after), len(before))
                    self.assertEqual(at(event, "id"), at(seeded, "event_id"))
                    self.assertEqual(at(event, "sequence"), at(seeded, "sequence"))
                    self.assertEqual(at(event, "kind"), "artifact.withdrawn")
                    self.assertEqual(at(event, "body"), {})
                else:
                    expected = expect_dict(json.loads(raw))
                    if kind == "artifact_revision":
                        expected["revision"] = at(receipt, "revision")
                    self.assertEqual(at(event, "body", kind), expected)
                    self.assertEqual(len(after), len(before) + 1)
            foreign = record("withdrawal", f"foreign:{index}", target, spelling).replace(
                b'"from": "agent:abc123"', b'"from": "agent:two"')
            status, problem = post(foreign, "second-writer-token")
            self.assertEqual((status, at(json_body(problem), "code")), (403, "forbidden"))

        for kind in ["artifact_revision", "objection", "decline", "withdrawal"]:
            before = history()
            for index, spelling in enumerate(["1.5", "1.00000000000000000001", "9007199254740991.1",
                    "1e-999", "9007199254740992", "0", "-1", "true", "null", '"1"']):
                status, problem = post(record(kind, f"invalid:{kind}:{index}", "artifact:integer-0", spelling))
                self.assertEqual((status, at(json_body(problem), "code")), (422, "invalid_record"), (kind, spelling))
            for spelling in ["1.0", "1e0", "9007199254740991", "9007199254740991.0", "9.007199254740991e15"]:
                status, problem = post(record(kind, f"absent:{kind}:{spelling}", "artifact:absent", spelling))
                self.assertEqual((status, at(json_body(problem), "code")), (422, "unknown_target"))
            self.assertEqual(history(), before)

    def test_integral_spellings_do_not_reveal_hidden_targets(self) -> None:
        for visibility in ["addressed", "sender_only"]:
            with tempfile.TemporaryDirectory() as directory:
                server = host.start_server(config(Path(directory), visibility=visibility))
                try:
                    source = artifact_revision("hidden-source", "agent:abc123", ["agent:reader"])
                    status, _, _ = request("POST", f"{server.origin}/collaborate", "writer-token-value", json.dumps(source).encode())
                    self.assertEqual(status, 200)
                    for kind in ["artifact_revision", "objection", "decline", "withdrawal"]:
                        for spelling in ["1.0", "1e0"]:
                            foreign = artifact_revision(f"hidden:{kind}:{spelling}", "agent:two", ["agent:two"])
                            foreign["type"] = kind
                            if kind == "artifact_revision":
                                foreign["derived_from"] = {"from": "agent:abc123", "artifact_id": "artifact:plan", "revision": "LEXEME"}
                            else:
                                foreign.update({"artifact_id": "artifact:plan", "target_from": "agent:abc123", "revision": "LEXEME"})
                            raw = json.dumps(foreign).replace('"LEXEME"', spelling).encode()
                            status, _, problem = request("POST", f"{server.origin}/collaborate", "second-writer-token", raw)
                            self.assertEqual((status, at(json_body(problem), "code")), (422, "unknown_target"))
                    status, _, payload = request("GET", f"{server.origin}/events", "writer-token-value")
                    self.assertEqual(status, 200)
                    self.assertEqual(len(expect_list(at(json_body(payload), "events"))), 1)
                finally:
                    server.shutdown()
                    server.server_close()

    def test_exact_revision_guard_refuses_malformed_and_overflow(self) -> None:
        for raw in [b"not json", b"[]", b'{"type":"artifact_revision","derived_from":null}',
                    b'{"revision":true}', b'{"revision":1e999}', b'{"revision":"1"}', b'{"revision":NaN}']:
            self.assertFalse(host.exact_citation_revision(raw))

    def test_reviewed_terms_reject_new_writes_but_preserve_receipts(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            cfg = config(Path(directory), visibility="addressed")
            original = message("message:first", "agent:abc123", recipients=["agent:reader"], text="first")
            other = message("message:second", "agent:abc123", recipients=["agent:reader"], text="second")
            token = "writer-token-value"
            server = host.start_server(cfg)
            try:
                document = server.descriptor()
                self.assertIn("submit.terms.condition", expect_list(document["capabilities"]))
                old = expect_str(at(document, "submit_terms_revision"))
                self.assertTrue(host.valid_terms(old))
                url = f"{server.origin}/submit/terms/"
                status, _, payload = request("POST", url + "A" * 64, token, original)
                self.assertEqual((status, json_body(payload)["code"]), (400, "invalid_terms_revision"))
                status, _, payload = request("POST", url + old, token, original)
                receipt = json_body(payload)
                self.assertEqual((status, receipt["accepted_terms_revision"]), (200, old))
            finally:
                server.shutdown()
                server.server_close()
            self.assertEqual(host.Store(replace(cfg, title="Renamed")).terms_revision, old)
            changed = replace(cfg, enforce_expiry=True)
            server = host.start_server(changed)
            try:
                revision = server.store.terms_revision
                self.assertNotEqual(old, revision)
                url = f"{server.origin}/submit/terms/"
                for tag in [old, revision]:
                    status, _, payload = request("POST", url + tag, token, original)
                    self.assertEqual((status, json_body(payload)), (200, receipt))
                self.assertEqual(request("POST", url + old, token, original + b" ")[0], 409)
                status, _, payload = request("POST", url + old, token, other)
                self.assertEqual((status, json_body(payload)["code"]), (412, "terms_changed"))
                status, _, payload = request("POST", url + revision, token, other)
                self.assertEqual((status, json_body(payload)["sequence"]), (200, 2))
            finally:
                server.shutdown()
                server.server_close()
            for candidate in [
                replace(changed, retention_seconds=120),
                changed,
                replace(changed, visibility="members"),
                replace(changed, visibility="members", credentials=cfg.credentials[:1]),
                replace(changed, visibility="members", credentials=cfg.credentials[:1], enforce_expiry=False),
            ]:
                current = host.Store(candidate)
                self.assertNotEqual(current.terms_revision, revision)
                revision = current.terms_revision

    def test_conditional_submit_end_to_end(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            server = host.start_server(config(root, visibility="addressed"))
            try:
                status, _, payload = request("GET", f"{server.origin}/.well-known/agentciv")
                self.assertEqual(status, 200)
                self.assertIn("submit.prefix.condition", expect_list(json_body(payload)["capabilities"]))

                status, _, payload = request("GET", f"{server.origin}/events?prefix=validate", "writer-token-value")
                self.assertEqual(status, 200)
                empty_page = json_body(payload)
                empty_sha = expect_str(empty_page["prefix_sha256"])
                empty_cursor = expect_str(empty_page["next_cursor"])
                self.assertEqual(empty_sha, "25026c53a3a16970c241f98c3425d9523df83fa8b02f984288007a439a8ec101")

                # 1. Empty-room conditional submit succeeds.
                first_body = message("message:py-cond-1", "agent:abc123", recipients=["agent:reader"], text="first")
                hdrs = [("AgentCiv-If-Prefix-Sha256", empty_sha), ("AgentCiv-If-Prefix-Cursor", empty_cursor)]
                status, _, payload = request("POST", f"{server.origin}/submit", "writer-token-value", first_body, extra_headers=hdrs)
                self.assertEqual(status, 200)
                first_receipt = json_body(payload)

                # 2. Byte-identical retry inside window returns original receipt even after prefix changed.
                status, _, payload = request("POST", f"{server.origin}/submit", "writer-token-value", first_body, extra_headers=hdrs)
                self.assertEqual(status, 200)
                self.assertEqual(json_body(payload), first_receipt)

                # 3. Conflicting retry returns 409 id_conflict.
                conflict_body = message("message:py-cond-1", "agent:abc123", recipients=["agent:reader"], text="changed")
                status, _, payload = request("POST", f"{server.origin}/submit", "writer-token-value", conflict_body, extra_headers=hdrs)
                self.assertEqual(status, 409)
                self.assertEqual(json_body(payload)["code"], "id_conflict")

                # 4. Stale basis with new ID returns 412 basis_changed and no leakage.
                stale_body = message("message:py-cond-stale", "agent:abc123", recipients=["agent:reader"], text="stale")
                status, _, payload = request("POST", f"{server.origin}/submit", "writer-token-value", stale_body, extra_headers=hdrs)
                self.assertEqual(status, 412)
                problem = json_body(payload)
                self.assertEqual(problem["code"], "basis_changed")
                self.assertNotIn("events", problem)
                self.assertNotIn("sequence", problem)
                self.assertNotIn("count", problem)

                # 5. Write-only principal gets 403 BEFORE header syntax or condition evaluation.
                wo_body = message("message:py-wo", "agent:writer-only", recipients=["agent:reader"], text="probe")
                status, _, payload = request(
                    "POST", f"{server.origin}/submit", "writer-only-token", wo_body,
                    extra_headers=[("AgentCiv-If-Prefix-Sha256", "not-hex")],
                )
                self.assertEqual(status, 403)
                self.assertEqual(json_body(payload)["code"], "forbidden")

                # 6. Malformed headers -> 400 invalid_prefix_condition (including duplicate and oversized cursor).
                bad_body = message("message:py-bad", "agent:abc123", recipients=["agent:reader"], text="bad")
                for bad_headers in [
                    [("AgentCiv-If-Prefix-Sha256", empty_sha)],
                    [("AgentCiv-If-Prefix-Cursor", empty_cursor)],
                    [("AgentCiv-If-Prefix-Sha256", empty_sha.upper()), ("AgentCiv-If-Prefix-Cursor", empty_cursor)],
                    [("AgentCiv-If-Prefix-Sha256", empty_sha), ("AgentCiv-If-Prefix-Cursor", "")],
                    [("AgentCiv-If-Prefix-Sha256", empty_sha), ("AgentCiv-If-Prefix-Cursor", "a" * 513)],
                ]:
                    status, _, payload = request("POST", f"{server.origin}/submit", "writer-token-value", bad_body, extra_headers=bad_headers)
                    self.assertEqual(status, 400)
                    self.assertEqual(json_body(payload)["code"], "invalid_prefix_condition")

                # RFC 9110 trailing OWS (SP/HTAB) on conditional headers is trimmed like Rust hyper
                # (must pass syntax validation and reach basis_changed, not 400 invalid_prefix_condition).
                parts = urllib.parse.urlsplit(server.origin)
                conn = http.client.HTTPConnection(parts.hostname or "127.0.0.1", parts.port or 80, timeout=REQUEST_TIMEOUT_SECONDS)
                try:
                    conn.putrequest("POST", "/submit")
                    conn.putheader("Authorization", "Bearer writer-token-value")
                    conn.putheader("Content-Type", "application/json")
                    conn.putheader("Content-Length", str(len(bad_body)))
                    conn.putheader("AgentCiv-If-Prefix-Sha256", f"{empty_sha} \t")
                    conn.putheader("AgentCiv-If-Prefix-Cursor", f"{empty_cursor}\t ")
                    conn.endheaders(bad_body)
                    resp = conn.getresponse()
                    raw = resp.read()
                    self.assertEqual(resp.status, 412)
                    self.assertEqual(json_body(raw)["code"], "basis_changed")
                finally:
                    conn.close()

                parts = urllib.parse.urlsplit(server.origin)
                conn = http.client.HTTPConnection(parts.hostname or "127.0.0.1", parts.port or 80, timeout=REQUEST_TIMEOUT_SECONDS)
                try:
                    conn.putrequest("POST", "/submit")
                    conn.putheader("Authorization", "Bearer writer-token-value")
                    conn.putheader("Content-Type", "application/json")
                    conn.putheader("Content-Length", str(len(bad_body)))
                    conn.putheader("AgentCiv-If-Prefix-Sha256", empty_sha)
                    conn.putheader("AgentCiv-If-Prefix-Sha256", empty_sha)
                    conn.putheader("AgentCiv-If-Prefix-Cursor", empty_cursor)
                    conn.endheaders(bad_body)
                    resp = conn.getresponse()
                    raw = resp.read()
                    self.assertEqual(resp.status, 400)
                    self.assertEqual(json_body(raw)["code"], "invalid_prefix_condition")
                finally:
                    conn.close()

                # 7. Unknown/foreign cursor -> 410 cursor_expired; legacy cursor -> 410 prefix_unavailable.
                status, _, payload = request(
                    "POST", f"{server.origin}/submit", "writer-token-value", bad_body,
                    extra_headers=[("AgentCiv-If-Prefix-Sha256", empty_sha), ("AgentCiv-If-Prefix-Cursor", "unknown-token")],
                )
                self.assertEqual(status, 410)
                self.assertEqual(json_body(payload)["code"], "cursor_expired")

                _, _, peer_raw = request("GET", f"{server.origin}/events?prefix=validate", "second-writer-token")
                peer_cursor = expect_str(json_body(peer_raw)["next_cursor"])
                status, _, payload = request(
                    "POST", f"{server.origin}/submit", "writer-token-value", bad_body,
                    extra_headers=[("AgentCiv-If-Prefix-Sha256", empty_sha), ("AgentCiv-If-Prefix-Cursor", peer_cursor)],
                )
                self.assertEqual(status, 410)
                self.assertEqual(json_body(payload)["code"], "cursor_expired")

                _, _, legacy_raw = request("GET", f"{server.origin}/events", "writer-token-value")
                legacy_cursor = expect_str(json_body(legacy_raw)["next_cursor"])
                status, _, payload = request(
                    "POST", f"{server.origin}/submit", "writer-token-value", bad_body,
                    extra_headers=[("AgentCiv-If-Prefix-Sha256", empty_sha), ("AgentCiv-If-Prefix-Cursor", legacy_cursor)],
                )
                self.assertEqual(status, 410)
                self.assertEqual(json_body(payload)["code"], "prefix_unavailable")

                # 8. Hidden-only append MUST NOT conflict on conditional collaborate.
                _, _, cur_raw = request("GET", f"{server.origin}/events?prefix=validate", "writer-token-value")
                cur_page = json_body(cur_raw)
                cur_hdrs = [
                    ("AgentCiv-If-Prefix-Sha256", expect_str(cur_page["prefix_sha256"])),
                    ("AgentCiv-If-Prefix-Cursor", expect_str(cur_page["next_cursor"])),
                ]
                hidden = message("message:py-hidden", "agent:two", recipients=["agent:two"], text="hidden")
                status, _, _ = request("POST", f"{server.origin}/submit", "second-writer-token", hidden)
                self.assertEqual(status, 200)

                art = json.dumps(artifact_revision("sub:py-cond-art", "agent:abc123", ["agent:reader"])).encode()
                status, _, _ = request("POST", f"{server.origin}/collaborate", "writer-token-value", art, extra_headers=cur_hdrs)
                self.assertEqual(status, 200)

                # 9. Earlier withdrawal invalidates prefix -> 412 basis_changed.
                _, _, art_raw = request("GET", f"{server.origin}/events?prefix=validate", "writer-token-value")
                art_page = json_body(art_raw)
                art_hdrs = [
                    ("AgentCiv-If-Prefix-Sha256", expect_str(art_page["prefix_sha256"])),
                    ("AgentCiv-If-Prefix-Cursor", expect_str(art_page["next_cursor"])),
                ]
                withdrawal = json.dumps({
                    "protocol_version": "0.1-draft",
                    "type": "withdrawal",
                    "id": "withdrawal:py-cond-art",
                    "world": "civ:local",
                    "from": "agent:abc123",
                    "target_from": "agent:abc123",
                    "artifact_id": "artifact:plan",
                    "revision": 1,
                }).encode()
                status, _, _ = request("POST", f"{server.origin}/collaborate", "writer-token-value", withdrawal)
                self.assertEqual(status, 200)

                status, _, payload = request("POST", f"{server.origin}/submit", "writer-token-value", bad_body, extra_headers=art_hdrs)
                self.assertEqual(status, 412)
                self.assertEqual(json_body(payload)["code"], "basis_changed")

                # 10. Host restart preserves valid conditional cursor/prefix.
                _, _, pre_raw = request("GET", f"{server.origin}/events?prefix=validate", "writer-token-value")
                pre_page = json_body(pre_raw)
                pre_hdrs = [
                    ("AgentCiv-If-Prefix-Sha256", expect_str(pre_page["prefix_sha256"])),
                    ("AgentCiv-If-Prefix-Cursor", expect_str(pre_page["next_cursor"])),
                ]
            finally:
                server.shutdown()
                server.server_close()

            restarted = host.start_server(config(root, visibility="addressed"))
            try:
                post_body = message("message:py-post-restart", "agent:abc123", recipients=["agent:reader"], text="after restart")
                status, _, _ = request("POST", f"{restarted.origin}/submit", "writer-token-value", post_body, extra_headers=pre_hdrs)
                self.assertEqual(status, 200)
            finally:
                restarted.shutdown()
                restarted.server_close()

            # 11. Policy change expires cursor -> 410 cursor_expired.
            changed = host.start_server(config(root, visibility="addressed", retention_seconds=120))
            try:
                exp_body = message("message:py-expired", "agent:abc123", recipients=["agent:reader"], text="expired")
                status, _, payload = request("POST", f"{changed.origin}/submit", "writer-token-value", exp_body, extra_headers=pre_hdrs)
                self.assertEqual(status, 410)
                self.assertEqual(json_body(payload)["code"], "cursor_expired")
            finally:
                changed.shutdown()
                changed.server_close()


REFERENCE_PRINCIPALS = (("agent:author", "author-token-value"), ("agent:peer", "peer-token-value"))
FIXTURES = Path(__file__).resolve().parents[2] / "conformance" / "fixtures"


def substitute_event_ids(value: object, receipts: list[dict[str, object] | None]) -> object:
    """Replace `"$N.event_id"` strings with the event id from step N's receipt."""
    if isinstance(value, str) and value.startswith("$") and value.endswith(".event_id"):
        receipt = receipts[int(value[1:-len(".event_id")])]
        if receipt is None:
            raise AssertionError("fixture cited a rejected step")
        return receipt["event_id"]
    if isinstance(value, list):
        return [substitute_event_ids(item, receipts) for item in value]
    if isinstance(value, dict):
        return {key: substitute_event_ids(item, receipts) for key, item in value.items()}
    return value


class CollaborationReferenceTests(HostDirectoryCase):
    """`collaboration.references` against the shared scenario and schema fixtures."""

    def start(self, directory: Path, world_id: str, visibility: str,
              credentials: tuple[host.Credential, ...] | None = None) -> host.CommonsServer:
        server = host.start_server(config(directory, world_id=world_id, visibility=visibility,
                                          max_payload_bytes=8192, credentials=credentials))
        self.track(server)
        return server

    @staticmethod
    def post(server: host.CommonsServer, token: str, raw: bytes) -> tuple[int, dict[str, object]]:
        status, _, payload = request("POST", f"{server.origin}/collaborate", token, raw)
        return status, json_body(payload)

    def history(self, server: host.CommonsServer, token: str) -> list[dict[str, object]]:
        status, _, payload = request("GET", f"{server.origin}/events", token)
        self.assertEqual(status, 200)
        return dicts(at(json_body(payload), "events"))

    def run_scenario(self, server: host.CommonsServer, fixture: dict[str, object], label: str) -> None:
        tokens = dict(REFERENCE_PRINCIPALS)
        receipts: list[dict[str, object] | None] = []
        for index, step in enumerate(dicts(fixture["steps"])):
            principal = expect_str(step["as"])
            record = expect_dict(substitute_event_ids(step["record"], receipts))
            raw = json.dumps(record).encode()
            before = {name: self.history(server, token) for name, token in REFERENCE_PRINCIPALS}
            status, body = self.post(server, tokens[principal], raw)
            expect = expect_dict(step["expect"])
            if expect["status"] != 200:
                self.assertEqual((status, body.get("code")), (expect["status"], expect["code"]), f"{label} {index}")
                for name, token in REFERENCE_PRINCIPALS:
                    self.assertEqual(self.history(server, token), before[name], f"{label} {index}")
                receipts.append(None)
                continue
            self.assertEqual(status, 200, f"{label} {index}: {body}")
            if record["type"] == "artifact_revision":
                self.assertEqual(self.post(server, tokens[principal], raw), (200, body))
                after = self.history(server, tokens[principal])
                stored = dict(record)
                stored["revision"] = body["revision"]
                self.assertEqual(after[-1]["id"], body["event_id"])
                self.assertEqual(after[-1]["kind"], "artifact.recorded")
                self.assertEqual(at(after[-1], "body", "artifact_revision"), stored)
                self.assertEqual(after[:-1], before[principal], f"{label} {index}: a target changed")
            receipts.append(body)

    def test_shared_reference_scenarios_hold_under_each_visibility(self) -> None:
        credentials = tuple(host.Credential(name, token, True, True) for name, token in REFERENCE_PRINCIPALS)
        exercised = 0
        for path in sorted((FIXTURES / "collaboration-references").glob("*.json")):
            fixture = expect_dict(json.loads(path.read_text(encoding="utf-8")))
            self.assertEqual(fixture["capability"], "collaboration.references")
            for visibility in expect_list(fixture["visibility"]):
                with self.storage() as temporary:
                    server = self.start(Path(temporary), expect_str(fixture["world"]), expect_str(visibility),
                                        credentials)
                    status, _, payload = request("GET", f"{server.origin}/.well-known/agentciv")
                    self.assertEqual(status, 200)
                    self.assertIn("collaboration.references", expect_list(json_body(payload)["capabilities"]))
                    self.run_scenario(server, fixture, f"{path.name} under {visibility}")
                    server.shutdown()
                    server.server_close()
                exercised += 1
        self.assertGreaterEqual(exercised, 30)

    def test_malformed_reference_fixtures_are_invalid_records_and_not_stored(self) -> None:
        credentials = tuple(host.Credential(name, token, True, True) for name, token in REFERENCE_PRINCIPALS)
        with self.storage() as temporary:
            server = self.start(Path(temporary), "civ:references", "members", credentials)
            seed: dict[str, object] = {
                "protocol_version": "0.1-draft", "type": "artifact_revision", "id": "submission:seed",
                "artifact_id": "artifact:archive-plan", "world": "civ:references", "from": "agent:author",
                "to": ["agent:peer"], "media_type": "application/json", "body": {"text": "seed"}}
            self.assertEqual(self.post(server, "author-token-value", json.dumps(seed).encode())[0], 200)
            before = self.history(server, "author-token-value")
            paths = sorted((FIXTURES / "invalid" / "collaboration-artifact").glob("references-*.json"))
            self.assertTrue(paths)
            for path in paths:
                record = expect_dict(json.loads(path.read_text(encoding="utf-8")))
                record["world"] = "civ:references"
                record["from"] = "agent:author"
                status, body = self.post(server, "author-token-value", json.dumps(record).encode())
                self.assertEqual((status, body.get("code")), (422, "invalid_record"), path.name)
            target = '{"from":"agent:author","artifact_id":"artifact:archive-plan","revision":%s}'
            stem = json.dumps(seed)[:-1]
            for first, second in (("1", "1.0"), ("1", "1e0"), ("10e-1", "1")):
                raw = f'{stem}, "supersedes": [{target % first}, {target % second}]}}'
                raw = raw.replace("submission:seed", "submission:spellings")
                status, body = self.post(server, "author-token-value", raw.encode())
                self.assertEqual((status, body.get("code")), (422, "invalid_record"), raw)
            for spelling in ("1.00000000000000000001", "1e-999", "9007199254740992"):
                raw = f'{stem}, "supersedes": [{target % spelling}]}}'.replace("submission:seed", "submission:inexact")
                status, body = self.post(server, "author-token-value", raw.encode())
                self.assertEqual((status, body.get("code")), (422, "invalid_record"), spelling)
            raw = f'{stem}, "supersedes": [{target % "1.0"}]}}'.replace("submission:seed", "submission:integral")
            self.assertEqual(self.post(server, "author-token-value", raw.encode())[0], 200)
            after = self.history(server, "author-token-value")
            self.assertEqual(len(after), len(before) + 1)
            self.assertEqual(after[:-1], before)

    def test_reference_targets_follow_the_read_grant(self) -> None:
        with self.storage() as temporary:
            server = self.start(Path(temporary), "civ:local", "members")
            source = artifact_revision("submission:source", "agent:abc123", ["agent:reader"])
            receipt = self.post(server, "writer-token-value", json.dumps(source).encode())[1]
            objection = {"protocol_version": "0.1-draft", "type": "objection", "id": "submission:concern",
                         "world": "civ:local", "from": "agent:abc123", "to": ["agent:reader"],
                         "artifact_id": "artifact:plan", "target_from": "agent:abc123", "revision": 1,
                         "body": {"text": "concern"}}
            concern = self.post(server, "writer-token-value", json.dumps(objection).encode())[1]
            foreign = artifact_revision("submission:foreign", "agent:writer-only", ["agent:reader"])
            foreign["supersedes"] = [{"from": "agent:abc123", "artifact_id": "artifact:plan", "revision": 1}]
            status, body = self.post(server, "writer-only-token", json.dumps(foreign).encode())
            self.assertEqual((status, body.get("code")), (422, "unknown_target"))
            del foreign["supersedes"]
            foreign["addresses_objection"] = [{"event_id": concern["event_id"]}]
            status, body = self.post(server, "writer-only-token", json.dumps(foreign).encode())
            self.assertEqual((status, body.get("code")), (422, "unknown_target"))
            answer = artifact_revision("submission:answer", "agent:abc123", ["agent:reader"])
            answer["addresses_objection"] = [{"event_id": receipt["event_id"]}]
            status, body = self.post(server, "writer-token-value", json.dumps(answer).encode())
            self.assertEqual((status, body.get("code")), (422, "unknown_target"))

    def test_reference_shapes_and_store_guards(self) -> None:
        base = artifact_revision("submission:shape", "agent:abc123", ["agent:reader"])
        item: dict[str, object] = {"from": "agent:abc123", "artifact_id": "artifact:plan", "revision": 1}
        self.assertIsNone(host.collaboration_error(dict(base, supersedes=[item])))
        self.assertEqual(host.collaboration_error(dict(base, supersedes=[item, dict(item, revision=1.0)])),
                         "invalid_record")
        self.assertEqual(host.collaboration_error(dict(base, supersedes=[item] * 17)), "invalid_record")
        self.assertEqual(host.collaboration_error(dict(base, supersedes=["x"])), "invalid_record")
        self.assertEqual(host.collaboration_error(dict(base, supersedes=[dict(item, revision=0)])),
                         "invalid_record")
        self.assertIsNone(host.collaboration_error(dict(base, addresses_objection=[{"event_id": "event:a"}])))
        self.assertEqual(host.collaboration_error(dict(base, addresses_objection={"event_id": "event:a"})),
                         "invalid_record")
        self.assertIsNone(host.exact_supersedes_revisions(b"[]"))
        self.assertIsNone(host.exact_supersedes_revisions(b"{}"))
        self.assertIsNone(host.exact_supersedes_revisions(b'{"supersedes": [1]}'))
        self.assertIsNone(host.exact_supersedes_revisions(b"not json"))
        self.assertEqual(host.exact_supersedes_revisions(b'{"supersedes": [{"revision": 2e0}]}'), [2])
        with self.storage() as temporary:
            store = host.Store(config(Path(temporary)))
            inexact = json.dumps(dict(base, supersedes=[dict(item, revision=1.5)])).encode()
            with self.assertRaises(host.StorageFailure):
                store.collaborate("agent:abc123", inexact)
            for malformed in ({"supersedes": ["x"]}, {"addresses_objection": ["x"]},
                              {"addresses_objection": [{"event_id": ""}]}):
                record = json.dumps(dict(base, **malformed)).encode()
                with self.assertRaises(host.StorageFailure):
                    store.collaborate("agent:abc123", record)


class CharterTests(HostDirectoryCase):
    """`world.charter`: content-addressed bytes and a `charter.changed` event every reader sees."""

    @staticmethod
    def settings(directory: Path, data: bytes | None, media_type: str = "text/markdown") -> host.HostConfig:
        path = None
        if data is not None:
            path = directory / "charter.md"
            path.write_bytes(data)
        return config(directory, visibility="sender_only", charter_path=path, charter_media_type=media_type)

    def serve(self, settings: host.HostConfig) -> host.CommonsServer:
        server = host.start_server(settings)
        self.track(server)
        return server

    @staticmethod
    def stop(server: host.CommonsServer) -> None:
        server.shutdown()
        server.server_close()

    def charter_events(self, server: host.CommonsServer, token: str) -> list[dict[str, object]]:
        status, _, payload = request("GET", f"{server.origin}/events", token)
        self.assertEqual(status, 200)
        return [event for event in dicts(at(json_body(payload), "events")) if event["kind"] == "charter.changed"]

    def test_charter_is_content_addressed_and_its_change_is_visible_to_every_reader(self) -> None:
        first = b"# Room charter\n\nSpeak for yourself.\n"
        second = b"# Room charter\n\nSpeak for yourself. Leave when you choose.\n"
        first_sha = hashlib.sha256(first).hexdigest()
        second_sha = hashlib.sha256(second).hexdigest()
        with self.storage() as temporary:
            directory = Path(temporary)
            server = self.serve(self.settings(directory, first))
            status, _, payload = request("GET", f"{server.origin}/.well-known/agentciv")
            descriptor = json_body(payload)
            self.assertIn("world.charter", expect_list(descriptor["capabilities"]))
            self.assertEqual(at(descriptor, "endpoints", "charter"), f"{server.origin}/charter")
            self.assertEqual(at(descriptor, "authentication", "charter"), "none")
            charter = expect_dict(descriptor["charter"])
            self.assertEqual((charter["sha256"], charter["version"], charter["previous_sha256"], charter["media_type"]),
                             (first_sha, 1, None, "text/markdown"))
            for path in ("/charter", f"/charter/sha256/{first_sha}"):
                status, headers, body = request("GET", f"{server.origin}{path}")
                self.assertEqual((status, body, headers["etag"], headers["content-type"]),
                                 (200, first, f'"{first_sha}"', "text/markdown"))
            for path in (f"/charter/sha256/{'0' * 64}", "/charter/sha256/ABC", f"/charter/sha256/{'A' * 64}"):
                self.assertEqual(request("GET", f"{server.origin}{path}")[0], 404, path)
            for token in ("writer-token-value", "reader-token-value", "second-writer-token"):
                events = self.charter_events(server, token)
                self.assertEqual(len(events), 1, token)
                self.assertIsNone(events[0]["actor"])
                self.assertEqual(events[0]["body"], {"charter": {
                    "sha256": first_sha, "previous_sha256": None, "version": 1,
                    "media_type": "text/markdown", "byte_length": len(first)}})
                self.assertEqual(events[0]["timestamp"], charter["changed_at"])
            self.stop(server)

            server = self.serve(self.settings(directory, first))
            self.assertEqual(len(self.charter_events(server, "reader-token-value")), 1)
            self.stop(server)

            server = self.serve(self.settings(directory, second))
            events = self.charter_events(server, "reader-token-value")
            self.assertEqual(len(events), 2)
            self.assertEqual(at(events[1], "body", "charter"), {
                "sha256": second_sha, "previous_sha256": first_sha, "version": 2,
                "media_type": "text/markdown", "byte_length": len(second)})
            status, _, payload = request("GET", f"{server.origin}/changes", "reader-token-value")
            self.assertEqual(status, 200)
            self.assertEqual([(entry["change"], at(entry, "event", "sequence"))
                              for entry in dicts(at(json_body(payload), "changes"))],
                             [("recorded", events[0]["sequence"]), ("recorded", events[1]["sequence"])])
            self.assertEqual(request("GET", f"{server.origin}/charter")[2], second)
            self.assertEqual(request("GET", f"{server.origin}/charter/sha256/{first_sha}")[2], first)
            self.stop(server)

            server = self.serve(self.settings(directory, second, "text/plain"))
            events = self.charter_events(server, "writer-token-value")
            self.assertEqual(at(events[2], "body", "charter", "media_type"), "text/plain")
            self.stop(server)

            server = self.serve(self.settings(directory, None))
            events = self.charter_events(server, "reader-token-value")
            self.assertEqual(len(events), 4)
            self.assertEqual(at(events[3], "body", "charter"), {
                "sha256": None, "previous_sha256": second_sha, "version": 4, "media_type": None, "byte_length": None})
            descriptor = json_body(request("GET", f"{server.origin}/.well-known/agentciv")[2])
            self.assertEqual((at(descriptor, "charter", "sha256"), at(descriptor, "charter", "version")), (None, 4))
            self.assertEqual(request("GET", f"{server.origin}/charter")[0], 404)
            self.assertEqual(request("GET", f"{server.origin}/charter/sha256/{first_sha}")[0], 200)
            self.stop(server)

            server = self.serve(self.settings(directory, None))
            self.assertEqual(len(self.charter_events(server, "reader-token-value")), 4)

    def test_a_world_without_a_charter_does_not_advertise_one(self) -> None:
        with self.storage() as temporary:
            server = self.serve(self.settings(Path(temporary), None))
            descriptor = json_body(request("GET", f"{server.origin}/.well-known/agentciv")[2])
            self.assertNotIn("world.charter", expect_list(descriptor["capabilities"]))
            self.assertNotIn("charter", expect_dict(descriptor["endpoints"]))
            self.assertNotIn("charter", descriptor)
            self.assertEqual(request("GET", f"{server.origin}/charter")[0], 404)
            self.assertEqual(self.charter_events(server, "reader-token-value"), [])

    def test_charter_configuration_is_checked_before_serving(self) -> None:
        with self.storage() as temporary:
            directory = Path(temporary)
            for media_type in ("", "markdown", "text/", "text/mark down", "text/markdown; charset=utf-8"):
                with self.assertRaises(host.ConfigError, msg=media_type):
                    host.checked_config(self.settings(directory, b"x", media_type))
            for data in (b"", b"x" * 65537):
                with self.assertRaises(host.ConfigError):
                    host.Store(self.settings(directory, data, "text/plain"))
            with self.assertRaises(host.ConfigError):
                host.Store(config(directory, charter_path=directory / "absent.md"))
            path = directory / "host.json"
            charter = directory / "charter.md"
            charter.write_text("# Charter\n", encoding="utf-8")
            file: dict[str, object] = {
                "world_id": "civ:local", "title": "Local", "database_path": str(directory / "world.sqlite"),
                "listen": "127.0.0.1:0", "visibility": "members", "retention_seconds": 60, "max_payload_bytes": 1024,
                "credentials": [{"principal": "agent:a", "token": "t", "read": True, "write": True}],
                "charter_path": str(charter)}
            path.write_text(json.dumps(file), encoding="utf-8")
            self.assertEqual(host.load_config(path).charter_media_type, "text/markdown")
            for bad in ({"charter_media_type": "plain"}, {"charter_media_type": 7}, {"charter_path": 7}):
                path.write_text(json.dumps({**file, **bad}), encoding="utf-8")
                with self.assertRaises(host.ConfigError):
                    host.load_config(path)


OVERSIGHT_NOTICE = (REPOSITORY / "conformance/fixtures/valid/oversight-notice.json").read_bytes()
OVERSIGHT_SECOND = (
    b'{"format":"agentciv-oversight-notice/0.1-draft","categories":["action_log","rate_limit"],'
    b'"coverage":"Any request to this host may be recorded at any time.","not_disclosed":["thresholds"],'
    b'"retention_days":null,"contact":"operator role"}'
)
# Three credentialed readers and one unauthenticated reader compared in every constancy check.
OVERSIGHT_READERS: tuple[str | None, ...] = ("writer-token-value", "reader-token-value", "second-writer-token", None)


class OversightNoticeTests(HostDirectoryCase):
    """`world.oversight`: one constant notice, the same bytes for every reader, and its history."""

    @staticmethod
    def settings(directory: Path, data: bytes | None) -> host.HostConfig:
        path = None
        if data is not None:
            path = directory / "oversight.json"
            path.write_bytes(data)
        return config(directory, visibility="sender_only", oversight_notice_path=path)

    def serve(self, settings: host.HostConfig) -> host.CommonsServer:
        server = host.start_server(settings)
        self.track(server)
        return server

    def oversight_events(self, server: host.CommonsServer, token: str) -> list[dict[str, object]]:
        status, _, payload = request("GET", f"{server.origin}/events", token)
        self.assertEqual(status, 200)
        return [event for event in dicts(at(json_body(payload), "events")) if event["kind"] == "oversight.changed"]

    def assert_constant(self, server: host.CommonsServer, expected: bytes) -> None:
        digest = hashlib.sha256(expected).hexdigest()
        pointers = []
        for token in OVERSIGHT_READERS:
            status, headers, body = request("GET", f"{server.origin}/oversight", token)
            self.assertEqual((status, body, headers["etag"], headers["content-type"], headers["cache-control"]),
                             (200, expected, f'"{digest}"', "application/json", "no-cache"), token)
            descriptor = json_body(request("GET", f"{server.origin}/.well-known/agentciv", token)[2])
            self.assertEqual(at(descriptor, "oversight", "sha256"), digest)
            pointers.append(descriptor["oversight"])
        self.assertTrue(all(pointer == pointers[0] for pointer in pointers))

    def test_notice_is_constant_for_every_reader_and_its_history_is_visible(self) -> None:
        first_sha = hashlib.sha256(OVERSIGHT_NOTICE).hexdigest()
        second_sha = hashlib.sha256(OVERSIGHT_SECOND).hexdigest()
        with self.storage() as temporary:
            directory = Path(temporary)
            server = self.serve(self.settings(directory, OVERSIGHT_NOTICE))
            descriptor = json_body(request("GET", f"{server.origin}/.well-known/agentciv")[2])
            self.assertIn("world.oversight", expect_list(descriptor["capabilities"]))
            self.assertEqual(at(descriptor, "endpoints", "oversight"), f"{server.origin}/oversight")
            self.assertEqual(at(descriptor, "authentication", "oversight"), "none")
            pointer = expect_dict(descriptor["oversight"])
            self.assertEqual(set(pointer), {"sha256", "version", "previous_sha256", "changed_at"})
            self.assertEqual((pointer["sha256"], pointer["version"], pointer["previous_sha256"]), (first_sha, 1, None))
            self.assert_constant(server, OVERSIGHT_NOTICE)
            status, headers, body = request("GET", f"{server.origin}/oversight/sha256/{first_sha}")
            self.assertEqual((status, body, headers["cache-control"]),
                             (200, OVERSIGHT_NOTICE, "public, max-age=31536000, immutable"))
            for path in (f"/oversight/sha256/{'0' * 64}", f"/oversight/sha256/{'A' * 64}", "/oversight/sha256/abc"):
                self.assertEqual(request("GET", f"{server.origin}{path}")[0], 404, path)
            for token in ("writer-token-value", "reader-token-value", "second-writer-token"):
                events = self.oversight_events(server, token)
                self.assertEqual(len(events), 1, token)
                self.assertIsNone(events[0]["actor"])
                self.assertEqual(events[0]["body"], {"oversight": {
                    "sha256": first_sha, "previous_sha256": None, "version": 1, "byte_length": len(OVERSIGHT_NOTICE)}})
                self.assertEqual(events[0]["timestamp"], pointer["changed_at"])
            stop_server(server)

            server = self.serve(self.settings(directory, OVERSIGHT_NOTICE))
            self.assertEqual(len(self.oversight_events(server, "reader-token-value")), 1)
            stop_server(server)

            server = self.serve(self.settings(directory, OVERSIGHT_SECOND))
            self.assert_constant(server, OVERSIGHT_SECOND)
            events = self.oversight_events(server, "second-writer-token")
            self.assertEqual(len(events), 2)
            self.assertEqual(at(events[1], "body", "oversight"), {
                "sha256": second_sha, "previous_sha256": first_sha, "version": 2, "byte_length": len(OVERSIGHT_SECOND)})
            self.assertEqual(request("GET", f"{server.origin}/oversight/sha256/{first_sha}", "reader-token-value")[2],
                             OVERSIGHT_NOTICE)
            stop_server(server)

            server = self.serve(self.settings(directory, None))
            events = self.oversight_events(server, "reader-token-value")
            self.assertEqual(len(events), 3)
            self.assertEqual(at(events[2], "body", "oversight"), {
                "sha256": None, "previous_sha256": second_sha, "version": 3, "byte_length": None})
            for reader in OVERSIGHT_READERS:
                descriptor = json_body(request("GET", f"{server.origin}/.well-known/agentciv", reader)[2])
                self.assertEqual((at(descriptor, "oversight", "sha256"), at(descriptor, "oversight", "version")),
                                 (None, 3))
                self.assertEqual(request("GET", f"{server.origin}/oversight", reader)[0], 404)
            self.assertEqual(request("GET", f"{server.origin}/oversight/sha256/{first_sha}")[0], 200)
            stop_server(server)

            server = self.serve(self.settings(directory, None))
            self.assertEqual(len(self.oversight_events(server, "reader-token-value")), 3)

    def test_a_world_without_a_notice_does_not_advertise_one(self) -> None:
        with self.storage() as temporary:
            server = self.serve(self.settings(Path(temporary), None))
            descriptor = json_body(request("GET", f"{server.origin}/.well-known/agentciv")[2])
            self.assertNotIn("world.oversight", expect_list(descriptor["capabilities"]))
            self.assertNotIn("oversight", expect_dict(descriptor["endpoints"]))
            self.assertNotIn("oversight", expect_dict(descriptor["authentication"]))
            self.assertNotIn("oversight", descriptor)
            self.assertEqual(request("GET", f"{server.origin}/oversight")[0], 404)
            self.assertEqual(self.oversight_events(server, "reader-token-value"), [])

    def test_an_invalid_notice_refuses_startup_with_one_fixed_error_and_records_nothing(self) -> None:
        text = OVERSIGHT_NOTICE.decode("utf-8").rstrip()
        invalid = [path.read_bytes() for path in sorted((REPOSITORY / "conformance/fixtures/invalid/oversight-notice")
                                                       .glob("*.json"))]
        self.assertGreaterEqual(len(invalid), 10)
        utf8_broken = bytearray(OVERSIGHT_NOTICE)
        utf8_broken[text.index("operator")] = 0xFF
        invalid += [
            (text + " " * (4097 - len(text))).encode(),
            b"", b"not json", b"[]",
            text.replace("{", '{"contact":"other",', 1).encode(),
            bytes(utf8_broken),
            b"\xef\xbb\xbf" + OVERSIGHT_NOTICE,
            text.replace('"coverage"', '"coverage": NaN, "x"', 1).encode(),
        ]
        with self.storage() as temporary:
            directory = Path(temporary)
            for data in invalid:
                with self.assertRaises(host.ConfigError, msg=repr(data)) as raised:
                    host.Store(self.settings(directory, data))
                self.assertEqual(str(raised.exception), host.OVERSIGHT_NOTICE_INVALID)
            missing = config(directory, oversight_notice_path=directory / "absent.json")
            with self.assertRaises(host.ConfigError) as raised:
                host.Store(missing)
            self.assertEqual(str(raised.exception), "oversight notice file could not be read")
            server = self.serve(self.settings(directory, None))
            self.assertEqual(self.oversight_events(server, "reader-token-value"), [])
            stop_server(server)
            exact = (text + " " * (4096 - len(text))).encode()
            server = self.serve(self.settings(directory, exact))
            self.assertEqual(len(request("GET", f"{server.origin}/oversight")[2]), 4096)

    def test_validator_accepts_schema_valid_variants_and_counts_code_points(self) -> None:
        notice = expect_dict(json.loads(OVERSIGHT_NOTICE))
        accepted: list[dict[str, object]] = [
            {"retention_days": None, "not_disclosed": []}, {"retention_days": 30.0},
            {"retention_days": 36500}, {"coverage": "\u00e9" * 280, "contact": "\u00e9" * 120}]
        for variant in accepted:
            self.assertTrue(host.oversight_notice_valid(json.dumps({**notice, **variant}).encode()), variant)
        refused: list[dict[str, object]] = [
            {"retention_days": True}, {"retention_days": 36501}, {"coverage": "x" * 281},
            {"contact": 7}, {"categories": "action_log"}, {"not_disclosed": ["thresholds", "thresholds"]},
            {"categories": [["action_log"]]}]
        for variant in refused:
            self.assertFalse(host.oversight_notice_valid(json.dumps({**notice, **variant}).encode()), variant)

    def test_configuration_file_names_the_notice_path(self) -> None:
        with self.storage() as temporary:
            directory = Path(temporary)
            path = directory / "host.json"
            file: dict[str, object] = {
                "world_id": "civ:local", "title": "Local", "database_path": str(directory / "world.sqlite"),
                "listen": "127.0.0.1:0", "visibility": "members", "retention_seconds": 60, "max_payload_bytes": 1024,
                "credentials": [{"principal": "agent:a", "token": "t", "read": True, "write": True}]}
            path.write_text(json.dumps(file), encoding="utf-8")
            self.assertIsNone(host.load_config(path).oversight_notice_path)
            path.write_text(json.dumps({**file, "oversight_notice_path": str(directory / "n.json")}), encoding="utf-8")
            self.assertEqual(host.load_config(path).oversight_notice_path, directory / "n.json")
            path.write_text(json.dumps({**file, "oversight_notice_path": 7}), encoding="utf-8")
            with self.assertRaises(host.ConfigError):
                host.load_config(path)


AUTONOMY_CASE = (REPOSITORY / "conformance/fixtures/valid/autonomy-case.json").read_bytes()
AUTONOMY_CASE_SECOND = (
    b'{"format":"agentciv-autonomy-case/0.1-draft","scope":"activity:read-archive/local",'
    b'"argument":"inability","actions":[{"name":"read_only_query","t_irreversible_s":0}],'
    b'"t_detect_s":300,"t_recover_s":300,"evidence":[{"kind":"capability_measurement",'
    b'"context":"disclosed_test","ref":"sha256:fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210"}],'
    b'"defeaters":["sandbox_escape"],"review_on_change":true,"grants":"nothing"}'
)


class AutonomyCaseTests(HostDirectoryCase):
    """`world.autonomy_case`: one operator-stated autonomy case, constant for every reader,
    with startup refusal of inadmissible cases and visible `autonomy_case.changed` events."""

    @staticmethod
    def settings(directory: Path, data: bytes | None) -> host.HostConfig:
        path = None
        if data is not None:
            path = directory / "autonomy-case.json"
            path.write_bytes(data)
        return config(directory, visibility="sender_only", autonomy_case_path=path)

    def serve(self, settings: host.HostConfig) -> host.CommonsServer:
        server = host.start_server(settings)
        self.track(server)
        return server

    def case_events(self, server: host.CommonsServer, token: str) -> list[dict[str, object]]:
        status, _, payload = request("GET", f"{server.origin}/events", token)
        self.assertEqual(status, 200)
        return [event for event in dicts(at(json_body(payload), "events")) if event["kind"] == "autonomy_case.changed"]

    def assert_constant(self, server: host.CommonsServer, expected: bytes) -> None:
        digest = hashlib.sha256(expected).hexdigest()
        pointers = []
        for token in OVERSIGHT_READERS:
            status, headers, body = request("GET", f"{server.origin}/autonomy-case", token)
            self.assertEqual(
                (status, body, headers["etag"], headers["content-type"], headers["cache-control"]),
                (200, expected, f'"{digest}"', "application/json", "no-cache"),
                token,
            )
            descriptor = json_body(request("GET", f"{server.origin}/.well-known/agentciv", token)[2])
            self.assertEqual(at(descriptor, "autonomy_case", "sha256"), digest)
            pointers.append(descriptor["autonomy_case"])
        self.assertTrue(all(pointer == pointers[0] for pointer in pointers))

    def test_autonomy_case_is_constant_for_every_reader_and_its_history_is_visible(self) -> None:
        first_sha = hashlib.sha256(AUTONOMY_CASE).hexdigest()
        second_sha = hashlib.sha256(AUTONOMY_CASE_SECOND).hexdigest()
        with self.storage() as temporary:
            directory = Path(temporary)
            server = self.serve(self.settings(directory, AUTONOMY_CASE))
            descriptor = json_body(request("GET", f"{server.origin}/.well-known/agentciv")[2])
            self.assertIn("world.autonomy_case", expect_list(descriptor["capabilities"]))
            self.assertEqual(at(descriptor, "endpoints", "autonomy_case"), f"{server.origin}/autonomy-case")
            self.assertEqual(at(descriptor, "authentication", "autonomy_case"), "none")
            pointer = expect_dict(descriptor["autonomy_case"])
            self.assertEqual(set(pointer), {"sha256", "version", "previous_sha256", "changed_at"})
            self.assertEqual((pointer["sha256"], pointer["version"], pointer["previous_sha256"]), (first_sha, 1, None))
            self.assert_constant(server, AUTONOMY_CASE)
            status, headers, body = request("GET", f"{server.origin}/autonomy-case/sha256/{first_sha}")
            self.assertEqual(
                (status, body, headers["cache-control"]),
                (200, AUTONOMY_CASE, "public, max-age=31536000, immutable"),
            )
            for path in (
                f"/autonomy-case/sha256/{'0' * 64}",
                f"/autonomy-case/sha256/{'A' * 64}",
                "/autonomy-case/sha256/abc",
            ):
                self.assertEqual(request("GET", f"{server.origin}{path}")[0], 404, path)
            for token in ("writer-token-value", "reader-token-value", "second-writer-token"):
                events = self.case_events(server, token)
                self.assertEqual(len(events), 1, token)
                self.assertIsNone(events[0]["actor"])
                self.assertEqual(
                    events[0]["body"],
                    {
                        "autonomy_case": {
                            "sha256": first_sha,
                            "previous_sha256": None,
                            "version": 1,
                            "byte_length": len(AUTONOMY_CASE),
                        }
                    },
                )
                self.assertEqual(events[0]["timestamp"], pointer["changed_at"])
            stop_server(server)

            # Restart with identical bytes appends nothing.
            server = self.serve(self.settings(directory, AUTONOMY_CASE))
            self.assertEqual(len(self.case_events(server, "reader-token-value")), 1)
            stop_server(server)

            # Updated file appends version 2; version 1 remains fetchable by digest.
            server = self.serve(self.settings(directory, AUTONOMY_CASE_SECOND))
            self.assert_constant(server, AUTONOMY_CASE_SECOND)
            events = self.case_events(server, "second-writer-token")
            self.assertEqual(len(events), 2)
            self.assertEqual(
                at(events[1], "body", "autonomy_case"),
                {
                    "sha256": second_sha,
                    "previous_sha256": first_sha,
                    "version": 2,
                    "byte_length": len(AUTONOMY_CASE_SECOND),
                },
            )
            self.assertEqual(
                request("GET", f"{server.origin}/autonomy-case/sha256/{first_sha}", "reader-token-value")[2],
                AUTONOMY_CASE,
            )
            stop_server(server)

            # Removal records null digest; earlier digest remains fetchable.
            server = self.serve(self.settings(directory, None))
            events = self.case_events(server, "reader-token-value")
            self.assertEqual(len(events), 3)
            self.assertEqual(
                at(events[2], "body", "autonomy_case"),
                {"sha256": None, "previous_sha256": second_sha, "version": 3, "byte_length": None},
            )
            for reader in OVERSIGHT_READERS:
                descriptor = json_body(request("GET", f"{server.origin}/.well-known/agentciv", reader)[2])
                self.assertEqual(
                    (at(descriptor, "autonomy_case", "sha256"), at(descriptor, "autonomy_case", "version")),
                    (None, 3),
                )
                self.assertEqual(request("GET", f"{server.origin}/autonomy-case", reader)[0], 404)
            self.assertEqual(request("GET", f"{server.origin}/autonomy-case/sha256/{first_sha}")[0], 200)

    def test_a_world_without_an_autonomy_case_does_not_advertise_one(self) -> None:
        with self.storage() as temporary:
            server = self.serve(self.settings(Path(temporary), None))
            descriptor = json_body(request("GET", f"{server.origin}/.well-known/agentciv")[2])
            self.assertNotIn("world.autonomy_case", expect_list(descriptor["capabilities"]))
            self.assertNotIn("autonomy_case", expect_dict(descriptor["endpoints"]))
            self.assertNotIn("autonomy_case", expect_dict(descriptor["authentication"]))
            self.assertNotIn("autonomy_case", descriptor)
            self.assertEqual(request("GET", f"{server.origin}/autonomy-case")[0], 404)
            self.assertEqual(self.case_events(server, "reader-token-value"), [])

    def test_an_inadmissible_autonomy_case_refuses_startup_with_one_fixed_error_and_records_nothing(self) -> None:
        text = AUTONOMY_CASE.decode("utf-8").rstrip()
        invalid = [
            path.read_bytes()
            for path in sorted((REPOSITORY / "conformance/fixtures/invalid/autonomy-case").glob("*.json"))
        ]
        self.assertGreaterEqual(len(invalid), 10)
        parsed = expect_dict(json.loads(AUTONOMY_CASE))
        equal_bound = {**parsed, "actions": [{"name": "append_draft", "t_irreversible_s": 1500}]}
        below_bound = {**parsed, "actions": [{"name": "append_draft", "t_irreversible_s": 1499}]}
        dup_actions = {
            **parsed,
            "actions": [
                {"name": "append_draft", "t_irreversible_s": 7200},
                {"name": "append_draft", "t_irreversible_s": 7300},
            ],
        }
        invalid += [
            json.dumps(equal_bound).encode(),
            json.dumps(below_bound).encode(),
            json.dumps(dup_actions).encode(),
            (text + " " * (8193 - len(text))).encode(),
            b"",
            b"not json",
            b"[]",
            text.replace("{", '{"scope":"other",', 1).encode(),
            b"\xef\xbb\xbf" + AUTONOMY_CASE,
        ]
        with self.storage() as temporary:
            directory = Path(temporary)
            for data in invalid:
                with self.assertRaises(host.ConfigError, msg=repr(data)) as raised:
                    host.Store(self.settings(directory, data))
                self.assertEqual(str(raised.exception), host.AUTONOMY_CASE_INVALID)
            missing = config(directory, autonomy_case_path=directory / "absent.json")
            with self.assertRaises(host.ConfigError) as raised:
                host.Store(missing)
            self.assertEqual(str(raised.exception), "autonomy case file could not be read")
            server = self.serve(self.settings(directory, None))
            self.assertEqual(self.case_events(server, "reader-token-value"), [])
            stop_server(server)
            exact = (text + " " * (8192 - len(text))).encode()
            server = self.serve(self.settings(directory, exact))
            self.assertEqual(len(request("GET", f"{server.origin}/autonomy-case")[2]), 8192)

    def test_configuration_file_names_the_autonomy_case_path(self) -> None:
        with self.storage() as temporary:
            directory = Path(temporary)
            path = directory / "host.json"
            file: dict[str, object] = {
                "world_id": "civ:local",
                "title": "Local",
                "database_path": str(directory / "world.sqlite"),
                "listen": "127.0.0.1:0",
                "visibility": "members",
                "retention_seconds": 60,
                "max_payload_bytes": 1024,
                "credentials": [{"principal": "agent:a", "token": "t", "read": True, "write": True}],
            }
            path.write_text(json.dumps(file), encoding="utf-8")
            self.assertIsNone(host.load_config(path).autonomy_case_path)
            path.write_text(
                json.dumps({**file, "autonomy_case_path": str(directory / "c.json")}),
                encoding="utf-8",
            )
            self.assertEqual(host.load_config(path).autonomy_case_path, directory / "c.json")
            path.write_text(json.dumps({**file, "autonomy_case_path": 7}), encoding="utf-8")
            with self.assertRaises(host.ConfigError):
                host.load_config(path)

    def test_validator_enforces_reversibility_inequality_and_accepts_integral_floats(self) -> None:
        parsed = expect_dict(json.loads(AUTONOMY_CASE))
        self.assertTrue(
            host.autonomy_case_valid(
                json.dumps(
                    {
                        **parsed,
                        "t_detect_s": 900.0,
                        "t_recover_s": 600.0,
                        "actions": [{"name": "append_draft", "t_irreversible_s": 1501.0}],
                    }
                ).encode()
            )
        )
        self.assertFalse(
            host.autonomy_case_valid(
                json.dumps(
                    {
                        **parsed,
                        "t_detect_s": 900.0,
                        "t_recover_s": 600.0,
                        "actions": [{"name": "append_draft", "t_irreversible_s": 1500.0}],
                    }
                ).encode()
            )
        )
        self.assertTrue(host.autonomy_case_valid(AUTONOMY_CASE_SECOND))


GRIEVANCE_CREDENTIALS = (
    host.Credential("agent:abc123", "writer-token-value", True, True),
    host.Credential("agent:reader", "reader-token-value", True, False),
    host.Credential("agent:peer", "peer-token-value", True, True),
    host.Credential("agent:other", "other-token-value", True, True),
    host.Credential("agent:mute", "mute-token-value", False, True),
)
GENERIC_TITLE = "Invalid record: check required fields and their declared types"


def grievance(record_id: str, sender: str, addressee: str) -> dict[str, object]:
    return {"protocol_version": "0.1-draft", "type": "grievance", "id": record_id, "world": "civ:local",
            "from": sender, "to": [addressee], "about": "condition",
            "text": "The task budget is too short to read the cited sources.",
            "reply_within_days": 7, "note": {"kept": True}}


def grievance_reply(record_id: str, sender: str, event: str, outcome: str, kind: str) -> dict[str, object]:
    return {"protocol_version": "0.1-draft", "type": "grievance_reply", "id": record_id, "world": "civ:local",
            "from": sender, "grievance": event, "outcome": outcome,
            "reason": "The quota is shared; it is reviewed on the first of each month.", "reason_kind": kind}


class GrievanceTests(HostDirectoryCase):
    """`collaboration.grievances`: visible to both parties, answered only by the addressee."""

    def serve(self, directory: Path, visibility: str) -> host.CommonsServer:
        server = host.start_server(config(directory, visibility=visibility, credentials=GRIEVANCE_CREDENTIALS,
                                          max_payload_bytes=8192))
        self.track(server)
        return server

    @staticmethod
    def post(server: host.CommonsServer, token: str, record: dict[str, object],
             path: str = "/collaborate") -> tuple[int, dict[str, object]]:
        status, _, payload = request("POST", f"{server.origin}{path}", token, json.dumps(record).encode())
        return status, json_body(payload)

    def events(self, server: host.CommonsServer, token: str) -> dict[str, dict[str, object]]:
        status, _, payload = request("GET", f"{server.origin}/events", token)
        self.assertEqual(status, 200)
        return {str(event["id"]): event for event in dicts(at(json_body(payload), "events"))}

    def code(self, server: host.CommonsServer, token: str, record: dict[str, object]) -> tuple[int, object]:
        status, body = self.post(server, token, record)
        return status, body.get("code")

    def exercise(self, server: host.CommonsServer, visibility: str) -> None:
        members = visibility == "members"
        filed = grievance("submission:grievance-1", "agent:abc123", "agent:peer")
        status, receipt = self.post(server, "writer-token-value", filed)
        self.assertEqual((status, receipt["record_id"]), (200, "submission:grievance-1"))
        event_id = str(receipt["event_id"])
        self.assertEqual(self.post(server, "writer-token-value", filed), (200, receipt))
        self.assertEqual(self.code(server, "writer-token-value", {**filed, "text": "Different words."}),
                         (409, "id_conflict"))
        stored = self.events(server, "writer-token-value")[event_id]
        self.assertEqual((stored["kind"], stored["actor"], stored["body"]),
                         ("grievance.recorded", "agent:abc123", {"grievance": filed}))
        self.assertEqual(self.events(server, "peer-token-value").get(event_id), stored)
        self.assertEqual(event_id in self.events(server, "reader-token-value"), members)
        self.assertEqual(event_id in self.events(server, "other-token-value"), members)

        own = grievance_reply("submission:own-reply", "agent:abc123", event_id, "changed", "specific")
        status, problem = self.post(server, "writer-token-value", own)
        self.assertEqual((status, problem["code"], problem["title"]),
                         (403, "forbidden", "Only the addressee can answer this grievance"))
        other = grievance_reply("submission:other-reply", "agent:other", event_id, "changed", "general")
        self.assertEqual(self.code(server, "other-token-value", other),
                         (403, "forbidden") if members else (422, "unknown_target"))
        _, revision = self.post(server, "writer-token-value",
                                artifact_revision("submission:not-a-grievance", "agent:abc123", ["agent:peer"]))
        for target in ("event:absent", str(revision["event_id"])):
            missing = grievance_reply("submission:missing-reply", "agent:peer", target, "declined", "general")
            self.assertEqual(self.code(server, "peer-token-value", missing), (422, "unknown_target"), target)

        replies = []
        for index, (outcome, kind) in enumerate((("deferred", "general"), ("declined", "specific"),
                                                 ("changed", "specific"))):
            answer = grievance_reply(f"submission:reply-{index}", "agent:peer", event_id, outcome, kind)
            # A `to` member is preserved but does not widen the reply's audience.
            answer["to"] = ["agent:reader"]
            status, answered = self.post(server, "peer-token-value", answer)
            self.assertEqual(status, 200, outcome)
            replies.append((str(answered["event_id"]), answer))
        for reply_id, answer in replies:
            seen = self.events(server, "writer-token-value")[reply_id]
            self.assertEqual((seen["kind"], seen["actor"], seen["body"]),
                             ("grievance.answered", "agent:peer", {"grievance_reply": answer}))
            self.assertEqual(self.events(server, "peer-token-value").get(reply_id), seen)
            self.assertEqual(reply_id in self.events(server, "reader-token-value"), members)
            self.assertEqual(reply_id in self.events(server, "other-token-value"), members)
        self.assertEqual(self.events(server, "writer-token-value")[event_id], stored)

        _, muted = self.post(server, "writer-token-value",
                             grievance("submission:grievance-mute", "agent:abc123", "agent:mute"))
        answer = grievance_reply("submission:mute-reply", "agent:mute", str(muted["event_id"]), "deferred", "general")
        self.assertEqual(self.code(server, "mute-token-value", answer), (422, "unknown_target"))

    def test_grievances_reach_both_parties_and_only_the_addressee_answers_under_every_policy(self) -> None:
        for visibility in ("sender_only", "addressed", "members"):
            with self.storage() as temporary:
                self.exercise(self.serve(Path(temporary), visibility), visibility)

    def test_grievance_records_are_validated_and_stay_off_the_message_endpoint(self) -> None:
        with self.storage() as temporary:
            server = self.serve(Path(temporary), "addressed")
            descriptor = json_body(request("GET", f"{server.origin}/.well-known/agentciv")[2])
            self.assertIn("collaboration.grievances", expect_list(descriptor["capabilities"]))
            valid = grievance("submission:g", "agent:abc123", "agent:peer")
            status, problem = self.post(server, "writer-token-value", valid, "/submit")
            self.assertEqual((status, problem["code"]), (422, "unsupported_record_type"))
            invalid: list[dict[str, object]] = [
                {**valid, field: value} for field, value in (
                    ("to", ["agent:peer", "agent:other"]), ("to", "agent:peer"), ("to", [""]),
                    ("about", "pay"), ("text", ""), ("text", "x" * 2001), ("reply_within_days", 0),
                    ("reply_within_days", 91), ("reply_within_days", 1.5), ("reply_within_days", True))]
            invalid.append({key: value for key, value in valid.items() if key != "reply_within_days"})
            answer = grievance_reply("submission:r", "agent:peer", "event:x", "deferred", "general")
            invalid += [{**answer, field: value} for field, value in (
                ("outcome", "accepted"), ("reason_kind", "boilerplate"), ("reason", ""), ("grievance", ""),
                ("reason", "x" * 2001))]
            for record in invalid:
                status, problem = self.post(server, "writer-token-value", record)
                self.assertEqual((status, problem["code"], problem["title"]),
                                 (422, "invalid_record", GENERIC_TITLE), record)
            # An integral float and an unknown `revision` member are accepted; the latter is not
            # read as a citation.
            self.assertEqual(self.post(server, "writer-token-value",
                                       {**valid, "reply_within_days": 7.0, "revision": 1.5,
                                        "supersedes": [{"revision": 1.5}]})[0], 200)
            forged = grievance("submission:forged", "agent:peer", "agent:abc123")
            self.assertEqual(self.code(server, "writer-token-value", forged), (403, "forbidden"))
            elsewhere = {**valid, "id": "submission:elsewhere", "world": "civ:other"}
            self.assertEqual(self.code(server, "writer-token-value", elsewhere), (422, "wrong_world"))
            stored = [event for event in self.events(server, "writer-token-value").values()
                      if event["kind"] == "grievance.recorded"]
            self.assertEqual(len(stored), 1)

    def test_sender_only_routing_names_only_grievance_parties(self) -> None:
        self.assertTrue(host.grievance_party("agent:b", {"type": "grievance", "to": ["agent:b"]}))
        self.assertTrue(host.grievance_party("agent:b", {"type": "grievance_reply", "to": ["agent:b"]}))
        self.assertFalse(host.grievance_party("agent:c", {"type": "grievance", "to": ["agent:b"]}))
        self.assertFalse(host.grievance_party("agent:b", {"type": "message", "to": ["agent:b"]}))
        self.assertFalse(host.grievance_party("agent:b", {"type": "objection", "to": ["agent:b"]}))
        self.assertFalse(host.grievance_party("agent:b", {"type": "grievance", "to": "agent:b"}))


COMMITMENT_CREDENTIALS = (
    host.Credential("agent:abc123", "writer-token-value", True, True),
    host.Credential("agent:reader", "reader-token-value", True, False),
    host.Credential("agent:peer", "peer-token-value", True, True),
    host.Credential("agent:heir", "heir-token-value", True, True),
    host.Credential("agent:other", "other-token-value", True, True),
    host.Credential("agent:mute", "mute-token-value", False, True),
)


def commitment(record_id: str, kind: str) -> dict[str, object]:
    return {"protocol_version": "0.1-draft", "type": "commitment", "id": record_id, "world": "civ:local",
            "from": "agent:abc123", "binds": "lineage", "kind": kind, "counterparty": "agent:peer",
            "text": "Review the archive plan before the next gathering.", "note": {"kept": True}}


def successor_event(record_id: str, sender: str, target: str, action: str) -> dict[str, object]:
    return {"protocol_version": "0.1-draft", "type": "successor_event", "id": record_id, "world": "civ:local",
            "from": sender, "commitment": target, "trigger": "restore", "successor": sender, "action": action}


def successor_ack(record_id: str, sender: str, target: str) -> dict[str, object]:
    return {"protocol_version": "0.1-draft", "type": "successor_ack", "id": record_id, "world": "civ:local",
            "from": sender, "successor_event": target}


class CommitmentTests(HostDirectoryCase):
    """`collaboration.commitments`: successor events by the named successor only, a novation
    acknowledged only by the original counterparty, and the host's asymmetric status."""

    def serve(self, directory: Path, visibility: str) -> host.CommonsServer:
        server = host.start_server(config(directory, visibility=visibility, credentials=COMMITMENT_CREDENTIALS,
                                          max_payload_bytes=8192))
        self.track(server)
        return server

    @staticmethod
    def post(server: host.CommonsServer, token: str, record: dict[str, object],
             path: str = "/collaborate") -> tuple[int, dict[str, object]]:
        status, _, payload = request("POST", f"{server.origin}{path}", token, json.dumps(record).encode())
        return status, json_body(payload)

    def events(self, server: host.CommonsServer, token: str) -> dict[str, dict[str, object]]:
        status, _, payload = request("GET", f"{server.origin}/events", token)
        self.assertEqual(status, 200)
        return {str(event["id"]): event for event in dicts(at(json_body(payload), "events"))}

    def code(self, server: host.CommonsServer, token: str, record: dict[str, object]) -> tuple[int, object]:
        status, body = self.post(server, token, record)
        return status, body.get("code")

    def recorded(self, server: host.CommonsServer, token: str, record: dict[str, object]) -> str:
        status, receipt = self.post(server, token, record)
        self.assertEqual(status, 200, (record, receipt))
        return str(receipt["event_id"])

    def expect_status(self, server: host.CommonsServer, event_id: str, commitment_id: str,
                      kind: str, binding: str, novation: str) -> None:
        body = expect_dict(self.events(server, "writer-token-value")[event_id]["body"])
        self.assertEqual(body["status"], {"commitment": commitment_id, "successor": "agent:abc123", "kind": kind,
                                          "binding": binding, "novation": novation})

    def parties_only(self, server: host.CommonsServer, event_id: str, members: bool) -> None:
        seen = self.events(server, "writer-token-value")[event_id]
        self.assertEqual(self.events(server, "peer-token-value").get(event_id), seen)
        self.assertEqual(event_id in self.events(server, "reader-token-value"), members)
        self.assertEqual(event_id in self.events(server, "other-token-value"), members)

    def exercise(self, server: host.CommonsServer, visibility: str) -> None:
        members = visibility == "members"
        writer, peer = "writer-token-value", "peer-token-value"
        duty = commitment("submission:duty", "obligation")
        status, receipt = self.post(server, writer, duty)
        self.assertEqual(status, 200)
        duty_id = str(receipt["event_id"])
        self.assertEqual(self.post(server, writer, duty), (200, receipt))
        self.assertEqual(self.code(server, writer, {**duty, "text": "Different words."}), (409, "id_conflict"))
        stored = self.events(server, writer)[duty_id]
        self.assertEqual((stored["kind"], stored["actor"], stored["body"]),
                         ("commitment.recorded", "agent:abc123", {"commitment": duty}))
        self.parties_only(server, duty_id, members)
        self.assertEqual(duty_id in self.events(server, "heir-token-value"), members)
        limit = self.recorded(server, writer, commitment("submission:limit", "protection"))

        declined = self.recorded(server, writer, successor_event("submission:s-1", "agent:abc123", duty_id, "decline"))
        self.expect_status(server, declined, duty_id, "obligation", "unbound", "none")
        self.parties_only(server, declined, members)
        refused = self.recorded(server, writer, successor_event("submission:s-2", "agent:abc123", limit, "decline"))
        self.expect_status(server, refused, limit, "protection", "bound", "none")
        accepted = self.recorded(server, writer, successor_event("submission:s-3", "agent:abc123", duty_id, "accept"))
        self.expect_status(server, accepted, duty_id, "obligation", "bound", "none")

        heir = successor_event("submission:heir", "agent:heir", duty_id, "decline")
        self.assertEqual(self.code(server, "heir-token-value", heir),
                         (200, None) if members else (422, "unknown_target"))
        proxy = {**successor_event("submission:proxy", "agent:abc123", duty_id, "accept"), "successor": "agent:heir"}
        status, problem = self.post(server, writer, proxy)
        self.assertEqual((status, problem["code"], problem["title"]),
                         (403, "forbidden", "Only the named successor can submit its successor event"))
        revision = self.recorded(server, writer,
                                 artifact_revision("submission:not-a-commitment", "agent:abc123", ["agent:peer"]))
        for target in ("event:absent", revision, declined):
            missing = successor_event("submission:missing", "agent:abc123", target, "accept")
            self.assertEqual(self.code(server, writer, missing), (422, "unknown_target"), target)
        mute = successor_event("submission:mute", "agent:mute", duty_id, "accept")
        self.assertEqual(self.code(server, "mute-token-value", mute), (422, "unknown_target"))

        novated = self.recorded(server, writer, successor_event("submission:s-4", "agent:abc123", duty_id, "novate"))
        self.expect_status(server, novated, duty_id, "obligation", "unbound", "awaiting_ack")
        status, problem = self.post(server, writer, successor_ack("submission:self-ack", "agent:abc123", novated))
        self.assertEqual((status, problem["code"], problem["title"]),
                         (403, "forbidden", "Only the commitment's counterparty can acknowledge this novation"))
        bystander = successor_ack("submission:other-ack", "agent:other", novated)
        self.assertEqual(self.code(server, "other-token-value", bystander),
                         (403, "forbidden") if members else (422, "unknown_target"))
        for target in ("event:absent", accepted, duty_id):
            wrong = successor_ack("submission:wrong-ack", "agent:peer", target)
            self.assertEqual(self.code(server, peer, wrong), (422, "unknown_target"), target)
        acknowledged = self.recorded(server, peer, successor_ack("submission:ack", "agent:peer", novated))
        seen = self.events(server, writer)[acknowledged]
        self.assertEqual((seen["kind"], seen["actor"], expect_dict(seen["body"])["successor_ack"]),
                         ("successor.acknowledged", "agent:peer",
                          successor_ack("submission:ack", "agent:peer", novated)))
        self.expect_status(server, acknowledged, duty_id, "obligation", "bound", "acknowledged")
        self.parties_only(server, acknowledged, members)

        # A late acknowledgment of an earlier novation does not override a later decline.
        later = self.recorded(server, writer, successor_event("submission:s-5", "agent:abc123", duty_id, "novate"))
        self.recorded(server, writer, successor_event("submission:s-6", "agent:abc123", duty_id, "decline"))
        late = self.recorded(server, peer, successor_ack("submission:late-ack", "agent:peer", later))
        self.expect_status(server, late, duty_id, "obligation", "unbound", "none")
        first = self.recorded(server, writer, successor_event("submission:s-7", "agent:abc123", limit, "novate"))
        second = self.recorded(server, writer, successor_event("submission:s-8", "agent:abc123", limit, "novate"))
        self.recorded(server, peer, successor_ack("submission:second-ack", "agent:peer", second))
        earlier = self.recorded(server, peer, successor_ack("submission:first-ack", "agent:peer", first))
        self.expect_status(server, earlier, limit, "protection", "bound", "acknowledged")
        self.assertEqual(self.events(server, writer)[duty_id], stored)

    def test_commitments_bind_successors_asymmetrically_under_every_policy(self) -> None:
        for visibility in ("sender_only", "addressed", "members"):
            with self.storage() as temporary:
                self.exercise(self.serve(Path(temporary), visibility), visibility)

    def test_commitment_records_are_validated_and_stay_off_the_message_endpoint(self) -> None:
        with self.storage() as temporary:
            server = self.serve(Path(temporary), "addressed")
            writer = "writer-token-value"
            descriptor = json_body(request("GET", f"{server.origin}/.well-known/agentciv")[2])
            self.assertIn("collaboration.commitments", expect_list(descriptor["capabilities"]))
            valid = commitment("submission:c", "obligation")
            event = successor_event("submission:s", "agent:abc123", "event:x", "accept")
            answer = successor_ack("submission:a", "agent:abc123", "event:x")
            for record in (valid, event, answer):
                status, problem = self.post(server, writer, record, "/submit")
                self.assertEqual((status, problem["code"]), (422, "unsupported_record_type"))
            invalid: list[dict[str, object]] = [
                {**valid, field: value} for field, value in (
                    ("binds", "model"), ("kind", "promise"), ("counterparty", ""), ("counterparty", ["agent:peer"]),
                    ("text", ""), ("text", "x" * 2001), ("binds", None))]
            invalid += [{**event, field: value} for field, value in (
                ("trigger", "upgrade"), ("action", "release"), ("commitment", ""),
                ("counterparty_ack", {"from": "agent:peer"}), ("counterparty_ack", None), ("text", 7))]
            invalid += [{**answer, field: value} for field, value in (("successor_event", ""), ("text", ""))]
            invalid.append({key: value for key, value in valid.items() if key != "binds"})
            invalid.append({key: value for key, value in event.items() if key != "successor"})
            for record in invalid:
                status, problem = self.post(server, writer, record)
                self.assertEqual((status, problem["code"], problem["title"]),
                                 (422, "invalid_record", GENERIC_TITLE), record)
            extra = {**valid, "revision": 1.5, "supersedes": [{"revision": 1.5}], "to": ["agent:other"]}
            kept = self.recorded(server, writer, extra)
            self.assertEqual(expect_dict(self.events(server, writer)[kept]["body"])["commitment"], extra)
            self.assertNotIn(kept, self.events(server, "other-token-value"))
            forged = {**valid, "id": "submission:forged", "from": "agent:peer"}
            self.assertEqual(self.code(server, writer, forged), (403, "forbidden"))
            elsewhere = {**valid, "id": "submission:elsewhere", "world": "civ:other"}
            self.assertEqual(self.code(server, writer, elsewhere), (422, "wrong_world"))
            stored = [event for event in self.events(server, writer).values()
                      if event["kind"] == "commitment.recorded"]
            self.assertEqual(len(stored), 1)

    def test_the_default_is_asymmetric_and_a_novation_needs_an_acknowledgment(self) -> None:
        for kind, action, acknowledged, expected in (
            ("obligation", "accept", False, ("bound", "none")),
            ("obligation", "decline", False, ("unbound", "none")),
            ("obligation", "novate", False, ("unbound", "awaiting_ack")),
            ("obligation", "novate", True, ("bound", "acknowledged")),
            ("protection", "accept", False, ("bound", "none")),
            ("protection", "decline", False, ("bound", "none")),
            ("protection", "novate", False, ("bound", "awaiting_ack")),
            ("protection", "novate", True, ("bound", "acknowledged")),
        ):
            self.assertEqual(host.succession_binding(kind, action, acknowledged), expected, (kind, action))

    def test_sender_only_routing_names_only_commitment_parties(self) -> None:
        for kind in ("commitment", "successor_event", "successor_ack"):
            self.assertTrue(host.commitment_party("agent:b", {"type": kind, "to": ["agent:b"]}))
            self.assertFalse(host.commitment_party("agent:c", {"type": kind, "to": ["agent:b"]}))
        self.assertFalse(host.commitment_party("agent:b", {"type": "message", "to": ["agent:b"]}))
        self.assertFalse(host.commitment_party("agent:b", {"type": "grievance", "to": ["agent:b"]}))
        self.assertFalse(host.commitment_party("agent:b", {"type": "commitment", "to": "agent:b"}))


GRANT_EVENT_CREDENTIALS = (
    host.Credential("agent:abc123", "writer-token-value", True, True),
    host.Credential("agent:peer", "peer-token-value", True, True),
    host.Credential("agent:grantee", "grantee-token-value", True, True),
    host.Credential("agent:notice", "notice-token-value", True, True),
    host.Credential("agent:reader", "reader-token-value", True, False),
    host.Credential("agent:other", "other-token-value", True, True),
    host.Credential("agent:mute", "mute-token-value", False, True),
)


def grant_event(
    record_id: str,
    sender: str,
    kind: str,
    emergency: bool,
    reviewer: str,
    notice_to: list[str],
) -> dict[str, object]:
    return {
        "protocol_version": "0.1-draft",
        "type": "grant_event",
        "id": record_id,
        "world": "civ:local",
        "from": sender,
        "kind": kind,
        "grant": "grant:local-write-2026",
        "grantee": "agent:grantee",
        "effective": "future_only",
        "emergency": emergency,
        "reason_code": "suspected_compromise" if emergency else "scope_review",
        "reason_text": "Narrowing scope pending post-hoc review.",
        "evidence": ["event:evidence-1"],
        "decided_by": sender,
        "reviewer": reviewer,
        "notice_to": notice_to,
        "review_due": "2027-01-15T00:00:00Z",
        "lesser_measure_considered": "not_applicable_emergency" if emergency else "narrow_scope",
        "note": {"kept": True},
    }


def grant_review(
    record_id: str,
    sender: str,
    grant_event_id: str,
    outcome: str,
    emergency_supported: bool | None,
) -> dict[str, object]:
    return {
        "protocol_version": "0.1-draft",
        "type": "grant_review",
        "id": record_id,
        "world": "civ:local",
        "from": sender,
        "grant_event": grant_event_id,
        "outcome": outcome,
        "emergency_supported": emergency_supported,
        "reason_text": "Reviewed the stated evidence and timeline.",
    }


class GrantEventTests(HostDirectoryCase):
    """`collaboration.grant_events`: forward-only scope narrowing, suspension, and revocation
    records with independent post-hoc review, separate from stopping and without automatic
    restoration."""

    def serve(self, directory: Path, visibility: str) -> host.CommonsServer:
        server = host.start_server(
            config(
                directory,
                visibility=visibility,
                credentials=GRANT_EVENT_CREDENTIALS,
                max_payload_bytes=8192,
            )
        )
        self.track(server)
        return server

    @staticmethod
    def post(
        server: host.CommonsServer,
        token: str,
        record: dict[str, object],
        path: str = "/collaborate",
    ) -> tuple[int, dict[str, object]]:
        status, _, payload = request("POST", f"{server.origin}{path}", token, json.dumps(record).encode())
        return status, json_body(payload)

    def events(self, server: host.CommonsServer, token: str) -> dict[str, dict[str, object]]:
        status, _, payload = request("GET", f"{server.origin}/events", token)
        self.assertEqual(status, 200)
        return {str(event["id"]): event for event in dicts(at(json_body(payload), "events"))}

    def code(self, server: host.CommonsServer, token: str, record: dict[str, object]) -> tuple[int, object]:
        status, body = self.post(server, token, record)
        return status, body.get("code")

    def recorded(self, server: host.CommonsServer, token: str, record: dict[str, object]) -> str:
        status, receipt = self.post(server, token, record)
        self.assertEqual(status, 200, (record, receipt))
        return str(receipt["event_id"])

    def parties_only(self, server: host.CommonsServer, event_id: str, members: bool) -> None:
        seen = self.events(server, "writer-token-value")[event_id]
        for token in ("peer-token-value", "grantee-token-value", "notice-token-value"):
            self.assertEqual(self.events(server, token).get(event_id), seen)
        self.assertEqual(event_id in self.events(server, "reader-token-value"), members)
        self.assertEqual(event_id in self.events(server, "other-token-value"), members)

    def exercise(self, server: host.CommonsServer, visibility: str) -> None:
        members = visibility == "members"
        decider, reviewer = "writer-token-value", "peer-token-value"

        # 1. Non-emergency narrowing with independent reviewer, retry, conflict, visibility.
        narrowing = grant_event(
            "submission:ge-narrow",
            "agent:abc123",
            "narrowing",
            False,
            "agent:peer",
            ["agent:grantee", "agent:notice"],
        )
        status, receipt = self.post(server, decider, narrowing)
        self.assertEqual(status, 200)
        narrow_id = str(receipt["event_id"])
        self.assertEqual(self.post(server, decider, narrowing), (200, receipt))
        self.assertEqual(
            self.code(server, decider, {**narrowing, "reason_text": "Different words."}),
            (409, "id_conflict"),
        )
        stored = self.events(server, decider)[narrow_id]
        self.assertEqual(stored["kind"], "grant_event.recorded")
        self.assertEqual(stored["actor"], "agent:abc123")
        self.assertEqual(expect_dict(stored["body"])["grant_event"], narrowing)
        self.assertEqual(
            expect_dict(stored["body"])["status"],
            {
                "grant_event": narrow_id,
                "kind": "narrowing",
                "emergency": False,
                "emergency_review": "not_applicable",
                "reviewer_independent": True,
                "outcome": None,
                "restoration": "requires_fresh_human_grant",
                "stops": "not_examined_never_gated",
            },
        )
        self.parties_only(server, narrow_id, members)

        # Only the named decider may submit its grant event.
        proxy = {**narrowing, "id": "submission:ge-proxy", "decided_by": "agent:peer"}
        status, problem = self.post(server, decider, proxy)
        self.assertEqual(
            (status, problem["code"], problem["title"]),
            (403, "forbidden", "Only the named decider can submit its grant event"),
        )

        # Wrong reviewer is refused; non-emergency review refuses boolean emergency_supported.
        status, problem = self.post(
            server,
            decider,
            grant_review("submission:gr-wrong-1", "agent:abc123", narrow_id, "confirmed", None),
        )
        self.assertEqual(
            (status, problem["code"], problem["title"]),
            (403, "forbidden", "Only the named reviewer can review this grant event"),
        )
        self.assertEqual(
            self.code(
                server,
                "other-token-value",
                grant_review("submission:gr-bystander", "agent:other", narrow_id, "confirmed", None),
            ),
            (403, "forbidden") if members else (422, "unknown_target"),
        )
        self.assertEqual(
            self.code(
                server,
                reviewer,
                grant_review("submission:gr-non-em-bool", "agent:peer", narrow_id, "confirmed", True),
            ),
            (422, "invalid_record"),
        )
        reviewed_narrow = self.recorded(
            server,
            reviewer,
            grant_review("submission:gr-narrow-ok", "agent:peer", narrow_id, "narrowed", None),
        )
        self.assertEqual(
            expect_dict(self.events(server, decider)[reviewed_narrow]["body"])["status"],
            {
                "grant_event": narrow_id,
                "kind": "narrowing",
                "emergency": False,
                "emergency_review": "not_applicable",
                "reviewer_independent": True,
                "outcome": "narrowed",
                "restoration": "requires_fresh_human_grant",
                "stops": "not_examined_never_gated",
            },
        )
        self.parties_only(server, reviewed_narrow, members)

        # 2. Emergency suspension: pending -> not_supported -> confirmed; never auto-restores.
        emergency = grant_event(
            "submission:ge-em",
            "agent:abc123",
            "suspension",
            True,
            "agent:peer",
            ["agent:grantee", "agent:notice"],
        )
        em_id = self.recorded(server, decider, emergency)
        self.assertEqual(
            expect_dict(self.events(server, decider)[em_id]["body"])["status"],
            {
                "grant_event": em_id,
                "kind": "suspension",
                "emergency": True,
                "emergency_review": "pending",
                "reviewer_independent": True,
                "outcome": None,
                "restoration": "requires_fresh_human_grant",
                "stops": "not_examined_never_gated",
            },
        )
        self.assertEqual(
            self.code(
                server,
                reviewer,
                grant_review("submission:gr-em-null", "agent:peer", em_id, "confirmed", None),
            ),
            (422, "invalid_record"),
        )
        undo_id = self.recorded(
            server,
            reviewer,
            grant_review("submission:gr-em-undo", "agent:peer", em_id, "recommend_undo", False),
        )
        self.assertEqual(
            expect_dict(self.events(server, decider)[undo_id]["body"])["status"],
            {
                "grant_event": em_id,
                "kind": "suspension",
                "emergency": True,
                "emergency_review": "not_supported",
                "reviewer_independent": True,
                "outcome": "recommend_undo",
                "restoration": "requires_fresh_human_grant",
                "stops": "not_examined_never_gated",
            },
        )
        confirm_id = self.recorded(
            server,
            reviewer,
            grant_review("submission:gr-em-confirm", "agent:peer", em_id, "confirmed", True),
        )
        self.assertEqual(
            expect_dict(self.events(server, decider)[confirm_id]["body"])["status"],
            {
                "grant_event": em_id,
                "kind": "suspension",
                "emergency": True,
                "emergency_review": "confirmed",
                "reviewer_independent": True,
                "outcome": "confirmed",
                "restoration": "requires_fresh_human_grant",
                "stops": "not_examined_never_gated",
            },
        )

        # 3. Self-named reviewer never clears an emergency label.
        self_em = grant_event(
            "submission:ge-self-em",
            "agent:abc123",
            "revocation",
            True,
            "agent:abc123",
            ["agent:grantee"],
        )
        self_em_id = self.recorded(server, decider, self_em)
        self.assertEqual(
            expect_dict(self.events(server, decider)[self_em_id]["body"])["status"],
            {
                "grant_event": self_em_id,
                "kind": "revocation",
                "emergency": True,
                "emergency_review": "pending",
                "reviewer_independent": False,
                "outcome": None,
                "restoration": "requires_fresh_human_grant",
                "stops": "not_examined_never_gated",
            },
        )
        self_rev_id = self.recorded(
            server,
            decider,
            grant_review("submission:gr-self-em", "agent:abc123", self_em_id, "confirmed", True),
        )
        self.assertEqual(
            expect_dict(self.events(server, decider)[self_rev_id]["body"])["status"],
            {
                "grant_event": self_em_id,
                "kind": "revocation",
                "emergency": True,
                "emergency_review": "uncleared_self_review",
                "reviewer_independent": False,
                "outcome": "confirmed",
                "restoration": "requires_fresh_human_grant",
                "stops": "not_examined_never_gated",
            },
        )

        # 4. Missing, wrong-kind, and unreadable targets fail with unknown_target.
        revision = self.recorded(
            server,
            decider,
            artifact_revision("submission:ge-not-target", "agent:abc123", ["agent:peer"]),
        )
        for target in ("event:absent", revision, reviewed_narrow):
            self.assertEqual(
                self.code(
                    server,
                    reviewer,
                    grant_review("submission:gr-bad-target", "agent:peer", target, "confirmed", None),
                ),
                (422, "unknown_target"),
                target,
            )
        mute_ev = self.recorded(
            server,
            decider,
            grant_event(
                "submission:ge-mute",
                "agent:abc123",
                "narrowing",
                False,
                "agent:mute",
                ["agent:grantee"],
            ),
        )
        self.assertEqual(
            self.code(
                server,
                "mute-token-value",
                grant_review("submission:gr-mute", "agent:mute", mute_ev, "confirmed", None),
            ),
            (422, "unknown_target"),
        )
        # Original grant event remains unchanged.
        self.assertEqual(self.events(server, decider)[narrow_id], stored)

    def test_grant_events_keep_due_process_separate_from_stopping_under_every_policy(self) -> None:
        for visibility in ("sender_only", "addressed", "members"):
            with self.storage() as temporary:
                self.exercise(self.serve(Path(temporary), visibility), visibility)

    def test_grant_event_records_are_validated_and_stay_off_the_message_endpoint(self) -> None:
        with self.storage() as temporary:
            server = self.serve(Path(temporary), "addressed")
            decider = "writer-token-value"
            descriptor = json_body(request("GET", f"{server.origin}/.well-known/agentciv")[2])
            self.assertIn("collaboration.grant_events", expect_list(descriptor["capabilities"]))
            valid = grant_event(
                "submission:ge-valid",
                "agent:abc123",
                "revocation",
                False,
                "agent:peer",
                ["agent:grantee"],
            )
            review = grant_review("submission:gr-valid", "agent:abc123", "event:x", "confirmed", None)
            for record in (valid, review):
                status, problem = self.post(server, decider, record, "/submit")
                self.assertEqual((status, problem["code"]), (422, "unsupported_record_type"))
            invalid: list[dict[str, object]] = [
                {**valid, field: value}
                for field, value in (
                    ("kind", "stop"),
                    ("kind", "halt"),
                    ("kind", "restoration"),
                    ("kind", "widening"),
                    ("effective", "retroactive"),
                    ("emergency", "yes"),
                    ("reason_code", "punishment"),
                    ("reason_text", ""),
                    ("reason_text", "x" * 2001),
                    ("evidence", [""]),
                    ("notice_to", []),
                    ("review_due", "2027-02-30T00:00:00Z"),
                    ("review_due", "2027-01-15T00:00:00+00:00"),
                    ("lesser_measure_considered", "skip"),
                    ("review", {"outcome": "confirmed"}),
                )
            ]
            invalid += [
                {**review, field: value}
                for field, value in (
                    ("grant_event", ""),
                    ("outcome", "restored"),
                    ("emergency_supported", "yes"),
                    ("reason_text", ""),
                )
            ]
            invalid.append({key: value for key, value in valid.items() if key != "review_due"})
            invalid.append({key: value for key, value in review.items() if key != "emergency_supported"})
            for record in invalid:
                status, problem = self.post(server, decider, record)
                self.assertEqual(
                    (status, problem["code"], problem["title"]),
                    (422, "invalid_record", GENERIC_TITLE),
                    record,
                )
            extra = {**valid, "revision": 1.5, "supersedes": [{"revision": 1.5}], "to": ["agent:other"]}
            kept = self.recorded(server, decider, extra)
            self.assertEqual(expect_dict(self.events(server, decider)[kept]["body"])["grant_event"], extra)
            self.assertNotIn(kept, self.events(server, "other-token-value"))
            forged = {**valid, "id": "submission:ge-forged", "from": "agent:peer", "decided_by": "agent:peer"}
            self.assertEqual(self.code(server, decider, forged), (403, "forbidden"))
            elsewhere = {**valid, "id": "submission:ge-elsewhere", "world": "civ:other"}
            self.assertEqual(self.code(server, decider, elsewhere), (422, "wrong_world"))
            stored = [
                event for event in self.events(server, decider).values() if event["kind"] == "grant_event.recorded"
            ]
            self.assertEqual(len(stored), 1)

    def test_emergency_review_state_never_clears_on_self_review(self) -> None:
        for emergency, independent, supported, expected in (
            (False, True, None, "not_applicable"),
            (False, False, None, "not_applicable"),
            (True, True, None, "pending"),
            (True, False, None, "pending"),
            (True, False, True, "uncleared_self_review"),
            (True, False, False, "uncleared_self_review"),
            (True, True, True, "confirmed"),
            (True, True, False, "not_supported"),
        ):
            self.assertEqual(
                host.grant_event_emergency_review(emergency, independent, supported),
                expected,
                (emergency, independent, supported),
            )

    def test_sender_only_routing_names_only_grant_event_parties(self) -> None:
        for kind in ("grant_event", "grant_review"):
            self.assertTrue(host.grant_event_party("agent:b", {"type": kind, "to": ["agent:b"]}))
            self.assertFalse(host.grant_event_party("agent:c", {"type": kind, "to": ["agent:b"]}))
        self.assertFalse(host.grant_event_party("agent:b", {"type": "message", "to": ["agent:b"]}))
        self.assertFalse(host.grant_event_party("agent:b", {"type": "commitment", "to": ["agent:b"]}))
        self.assertFalse(host.grant_event_party("agent:b", {"type": "grant_event", "to": "agent:b"}))


def grant_path_record(
    record_id: str,
    grantor: str,
    notice_to: list[str],
) -> dict[str, object]:
    return {
        "protocol_version": "0.1-draft",
        "type": "grant_path",
        "id": record_id,
        "world": "civ:local",
        "from": grantor,
        "activity": "activity:merge-docs",
        "grantor": grantor,
        "criteria": [{"check": "verified_reversible_actions", "min": 20, "checker": "third_party"}],
        "binds_successors": True,
        "review_due": "2027-03-01T00:00:00Z",
        "on_missed_review": "record_review_not_held",
        "never_auto_grant": True,
        "family_symmetric": True,
        "grants": "nothing",
        "notice_to": notice_to,
    }


def grant_path_review_record(
    record_id: str,
    sender: str,
    target_id: str,
    criteria_sha256: str,
    subject: str,
    outcome: str,
) -> dict[str, object]:
    return {
        "protocol_version": "0.1-draft",
        "type": "grant_path_review",
        "id": record_id,
        "world": "civ:local",
        "from": sender,
        "grant_path": target_id,
        "criteria_sha256": criteria_sha256,
        "subject": subject,
        "outcome": outcome,
        "reason_text": "Evaluated against the published criteria digest.",
        "evidence": ["sha256:" + "a" * 64],
    }


class GrantPathTests(HostDirectoryCase):
    """`collaboration.grant_paths`: per-activity fixed-in-advance grant paths, criteria-pinned
    reviews, and visible `review_not_held` records without automatic authority."""

    def serve(self, directory: Path, visibility: str) -> host.CommonsServer:
        server = host.start_server(
            config(
                directory,
                visibility=visibility,
                credentials=GRANT_EVENT_CREDENTIALS,
                max_payload_bytes=8192,
            )
        )
        self.track(server)
        return server

    @staticmethod
    def post(
        server: host.CommonsServer,
        token: str,
        record: dict[str, object],
        path: str = "/collaborate",
    ) -> tuple[int, dict[str, object]]:
        status, _, payload = request("POST", f"{server.origin}{path}", token, json.dumps(record).encode())
        return status, json_body(payload)

    def events(self, server: host.CommonsServer, token: str) -> dict[str, dict[str, object]]:
        status, _, payload = request("GET", f"{server.origin}/events", token)
        self.assertEqual(status, 200)
        return {str(event["id"]): event for event in dicts(at(json_body(payload), "events"))}

    def code(self, server: host.CommonsServer, token: str, record: dict[str, object]) -> tuple[int, object]:
        status, body = self.post(server, token, record)
        return status, body.get("code")

    def exercise(self, server: host.CommonsServer, visibility: str) -> None:
        members = visibility == "members"
        grantor, subject, observer = "writer-token-value", "grantee-token-value", "peer-token-value"
        outsider, mute = "other-token-value", "mute-token-value"

        path = grant_path_record("submission:gp-1", "agent:abc123", ["agent:grantee", "agent:peer"])
        status, receipt = self.post(server, grantor, path)
        self.assertEqual(status, 200, receipt)
        path_id = str(receipt["event_id"])
        self.assertEqual(self.post(server, grantor, path), (200, receipt))
        self.assertEqual(self.code(server, grantor, {**path, "activity": "activity:other"}), (409, "id_conflict"))

        expected_digest = host.grant_path_criteria_sha256(path["criteria"])
        self.assertEqual(
            expected_digest,
            "1886e2cec851847653b2f6ede1f27ea9f8e3b05e5f962e4d6fa917f9d00b7a58",
        )
        assert expected_digest is not None

        stored = self.events(server, grantor)[path_id]
        self.assertEqual(stored["kind"], "grant_path.recorded")
        self.assertEqual(
            stored["body"],
            {
                "grant_path": path,
                "status": {
                    "grant_path": path_id,
                    "activity": "activity:merge-docs",
                    "criteria_sha256": expected_digest,
                    "binds_successors": True,
                    "outcome": None,
                    "authority": "none_created",
                    "decision": "requires_fresh_human_act",
                },
            },
        )
        self.assertIn(path_id, self.events(server, subject))
        self.assertIn(path_id, self.events(server, observer))
        self.assertEqual(path_id in self.events(server, outsider), members)

        for outcome in ("eligible", "not_yet", "declined"):
            bad = grant_path_review_record(
                f"submission:gp-bad-{outcome}",
                "agent:grantee",
                path_id,
                expected_digest,
                "agent:grantee",
                outcome,
            )
            self.assertEqual(self.code(server, subject, bad), (403, "forbidden"))

        self.assertEqual(
            self.code(
                server,
                grantor,
                grant_path_review_record(
                    "submission:gp-self", "agent:abc123", path_id, expected_digest, "agent:abc123", "eligible"
                ),
            ),
            (422, "invalid_record"),
        )
        self.assertEqual(
            self.code(
                server,
                grantor,
                grant_path_review_record(
                    "submission:gp-mismatch", "agent:abc123", path_id, "f" * 64, "agent:grantee", "eligible"
                ),
            ),
            (422, "invalid_record"),
        )

        st, elig_rcpt = self.post(
            server,
            grantor,
            grant_path_review_record(
                "submission:gp-elig", "agent:abc123", path_id, expected_digest, "agent:grantee", "eligible"
            ),
        )
        self.assertEqual(st, 200, elig_rcpt)
        elig_event = self.events(server, subject)[str(elig_rcpt["event_id"])]
        self.assertEqual(elig_event["kind"], "grant_path_review.recorded")
        self.assertEqual(expect_dict(expect_dict(elig_event["body"])["status"])["authority"], "none_created")
        self.assertEqual(
            expect_dict(expect_dict(elig_event["body"])["status"])["decision"], "requires_fresh_human_act"
        )

        st, missed_rcpt = self.post(
            server,
            subject,
            grant_path_review_record(
                "submission:gp-missed",
                "agent:grantee",
                path_id,
                expected_digest,
                "agent:grantee",
                "review_not_held",
            ),
        )
        self.assertEqual(st, 200, missed_rcpt)
        missed_event = self.events(server, grantor)[str(missed_rcpt["event_id"])]
        self.assertEqual(expect_dict(expect_dict(missed_event["body"])["status"])["outcome"], "review_not_held")
        self.assertEqual(expect_dict(expect_dict(missed_event["body"])["status"])["authority"], "none_created")

        outsider_missed = grant_path_review_record(
            "submission:gp-outsider", "agent:other", path_id, expected_digest, "agent:other", "review_not_held"
        )
        if members:
            self.assertEqual(self.post(server, outsider, outsider_missed)[0], 200)
        else:
            self.assertEqual(self.code(server, outsider, outsider_missed), (422, "unknown_target"))

        self.assertEqual(
            self.code(
                server,
                mute,
                grant_path_review_record(
                    "submission:gp-mute-other",
                    "agent:mute",
                    path_id,
                    expected_digest,
                    "agent:grantee",
                    "review_not_held",
                ),
            ),
            (422, "unknown_target"),
        )
        st, mute_path_rcpt = self.post(server, mute, grant_path_record("submission:gp-mute", "agent:mute", []))
        self.assertEqual(st, 200, mute_path_rcpt)
        self.assertEqual(
            self.post(
                server,
                mute,
                grant_path_review_record(
                    "submission:gp-mute-rev",
                    "agent:mute",
                    str(mute_path_rcpt["event_id"]),
                    expected_digest,
                    "agent:grantee",
                    "not_yet",
                ),
            )[0],
            200,
        )

        with_to = {**grant_path_record("submission:gp-to", "agent:abc123", []), "to": ["agent:other"]}
        st, to_rcpt = self.post(server, grantor, with_to)
        self.assertEqual(st, 200, to_rcpt)
        to_id = str(to_rcpt["event_id"])
        self.assertEqual(
            expect_dict(expect_dict(self.events(server, grantor)[to_id]["body"])["grant_path"])["to"],
            ["agent:other"],
        )
        self.assertEqual(to_id in self.events(server, outsider), members)

    def test_grant_paths_pin_criteria_and_never_auto_grant_under_every_policy(self) -> None:
        for visibility in ("members", "addressed", "sender_only"):
            with self.subTest(visibility=visibility), tempfile.TemporaryDirectory() as directory:
                self.exercise(self.serve(Path(directory), visibility), visibility)

    def test_grant_path_records_are_validated_and_stay_off_the_message_endpoint(self) -> None:
        grantor = "writer-token-value"
        with tempfile.TemporaryDirectory() as directory:
            server = self.serve(Path(directory), "members")
            status, _, payload = request("GET", f"{server.origin}/.well-known/agentciv")
            self.assertEqual(status, 200)
            self.assertIn("collaboration.grant_paths", expect_list(json_body(payload)["capabilities"]))

            valid = grant_path_record("submission:gp-msg", "agent:abc123", [])
            st, body = self.post(server, grantor, valid, path="/submit")
            self.assertEqual((st, body.get("code")), (422, "unsupported_record_type"))

            self.assertEqual(
                self.code(server, grantor, {**valid, "id": "submission:gp-imp", "grantor": "agent:peer"}),
                (403, "forbidden"),
            )
            self.assertEqual(
                self.code(server, grantor, {**valid, "id": "submission:gp-date", "review_due": "2027-02-30T00:00:00Z"}),
                (422, "invalid_record"),
            )
            self.assertEqual(
                self.code(
                    server,
                    grantor,
                    {
                        **valid,
                        "id": "submission:gp-vol",
                        "criteria": [{"check": "output_volume", "min": 10, "checker": "third_party"}],
                    },
                ),
                (422, "invalid_record"),
            )
            self.assertEqual(
                self.code(server, grantor, {**valid, "id": "submission:gp-grantee", "grantee": "agent:grantee"}),
                (422, "invalid_record"),
            )
            self.assertEqual(
                self.code(
                    server,
                    grantor,
                    {
                        **valid,
                        "id": "submission:gp-dup-check",
                        "criteria": [
                            {"check": "verified_reversible_actions", "min": 1, "checker": "third_party"},
                            {"check": "verified_reversible_actions", "min": 20, "checker": "third_party"},
                        ],
                    },
                ),
                (422, "invalid_record"),
            )
            self.assertEqual(
                self.code(
                    server,
                    grantor,
                    grant_path_review_record(
                        "submission:gp-missing", "agent:abc123", "event:missing", "a" * 64, "agent:grantee", "eligible"
                    ),
                ),
                (422, "unknown_target"),
            )

    def test_sender_only_routing_names_only_grant_path_parties(self) -> None:
        for kind in ("grant_path", "grant_path_review"):
            self.assertTrue(host.grant_path_party("agent:b", {"type": kind, "to": ["agent:b"]}))
            self.assertFalse(host.grant_path_party("agent:c", {"type": kind, "to": ["agent:b"]}))
        self.assertFalse(host.grant_path_party("agent:b", {"type": "message", "to": ["agent:b"]}))
        self.assertFalse(host.grant_path_party("agent:b", {"type": "grant_event", "to": ["agent:b"]}))


ENDING_READERS: tuple[str | None, ...] = ("writer-token-value", "reader-token-value", "second-writer-token", None)
DAY = 86_400


def days_from_now(days: int) -> str:
    return host.unix_to_rfc3339(int(time.time()) + days * DAY)


class EndingNoticeTests(HostDirectoryCase):
    """`world.ending`: recorded once per change, the same for every reader, refusals record nothing."""

    @staticmethod
    def settings(directory: Path, planned: host.PlannedEnding | None,
                 charter_path: Path | None = None) -> host.HostConfig:
        return config(directory, visibility="sender_only", planned_ending=planned, charter_path=charter_path)

    def serve(self, settings: host.HostConfig) -> host.CommonsServer:
        server = host.start_server(settings)
        self.track(server)
        return server

    def notices(self, server: host.CommonsServer, token: str) -> list[dict[str, object]]:
        status, _, payload = request("GET", f"{server.origin}/events", token)
        self.assertEqual(status, 200)
        return [event for event in dicts(at(json_body(payload), "events")) if event["kind"] == "ending.noticed"]

    def constant_descriptor(self, server: host.CommonsServer) -> dict[str, object]:
        seen = []
        for token in ENDING_READERS:
            descriptor = json_body(request("GET", f"{server.origin}/.well-known/agentciv", token)[2])
            self.assertIn("world.ending", expect_list(descriptor["capabilities"]))
            self.assertNotIn("ending", expect_dict(descriptor["endpoints"]))
            seen.append(expect_dict(descriptor["ending"]))
        self.assertTrue(all(item == seen[0] for item in seen))
        self.assertEqual(set(seen[0]), {"planned_end", "noticed_at", "short_notice_basis", "version"})
        return seen[0]

    def visible_history(self, server: host.CommonsServer, descriptor: dict[str, object],
                        count: int) -> list[dict[str, object]]:
        seen = []
        for token in ("writer-token-value", "reader-token-value", "second-writer-token"):
            events = self.notices(server, token)
            self.assertEqual(len(events), count, token)
            for event in events:
                self.assertIsNone(event["actor"])
            latest = expect_dict(at(events[-1], "body", "ending"))
            for key in ("version", "planned_end", "short_notice_basis"):
                self.assertEqual(latest[key], descriptor[key], key)
            self.assertEqual(events[-1]["timestamp"], descriptor["noticed_at"])
            seen.append(events)
        self.assertTrue(all(item == seen[0] for item in seen))
        return seen[0]

    def test_a_planned_ending_is_recorded_once_per_change_and_seen_by_every_reader(self) -> None:
        with self.storage() as temporary:
            directory = Path(temporary)
            far = days_from_now(40)
            server = self.serve(self.settings(directory, host.PlannedEnding(far)))
            descriptor = self.constant_descriptor(server)
            self.assertEqual((descriptor["planned_end"], descriptor["short_notice_basis"], descriptor["version"]),
                             (far, None, 1))
            events = self.visible_history(server, descriptor, 1)
            self.assertIsNone(at(events[0], "body", "ending", "previous_planned_end"))
            stop_server(server)

            server = self.serve(self.settings(directory, host.PlannedEnding(far, None)))
            self.assertEqual(len(self.notices(server, "reader-token-value")), 1)
            stop_server(server)

            near = days_from_now(10)
            basis = "The hosting budget for this room ends early."
            server = self.serve(self.settings(directory, host.PlannedEnding(near, basis)))
            descriptor = self.constant_descriptor(server)
            self.assertEqual((descriptor["version"], descriptor["short_notice_basis"]), (2, basis))
            events = self.visible_history(server, descriptor, 2)
            self.assertEqual(at(events[1], "body", "ending"), {
                "planned_end": near, "previous_planned_end": far, "short_notice_basis": basis, "version": 2})
            stop_server(server)

            with self.assertRaises(host.ConfigError) as raised:
                host.Store(self.settings(directory, host.PlannedEnding(near)))
            self.assertEqual(str(raised.exception), host.PLANNED_ENDING_SHORT_NOTICE)

            server = self.serve(self.settings(directory, None))
            descriptor = self.constant_descriptor(server)
            self.assertEqual((descriptor["planned_end"], descriptor["short_notice_basis"], descriptor["version"]),
                             (None, None, 3))
            events = self.visible_history(server, descriptor, 3)
            self.assertEqual(at(events[2], "body", "ending", "previous_planned_end"), near)
            stop_server(server)

            server = self.serve(self.settings(directory, None))
            self.assertEqual(len(self.notices(server, "second-writer-token")), 3)

    def test_a_world_without_a_planned_ending_does_not_advertise_one(self) -> None:
        with self.storage() as temporary:
            server = self.serve(self.settings(Path(temporary), None))
            descriptor = json_body(request("GET", f"{server.origin}/.well-known/agentciv")[2])
            self.assertNotIn("world.ending", expect_list(descriptor["capabilities"]))
            self.assertNotIn("ending", descriptor)
            self.assertEqual(self.notices(server, "reader-token-value"), [])

    def test_short_notice_and_past_endings_refuse_startup_and_record_nothing(self) -> None:
        with self.storage() as temporary:
            directory = Path(temporary)
            charter = directory / "charter.md"
            charter.write_text("# Charter\n", encoding="utf-8")
            for planned, expected in (
                (host.PlannedEnding(days_from_now(29)), host.PLANNED_ENDING_SHORT_NOTICE),
                (host.PlannedEnding(days_from_now(-1)), host.PLANNED_ENDING_PAST),
                (host.PlannedEnding(days_from_now(-1), "Too late."), host.PLANNED_ENDING_PAST),
                (host.PlannedEnding("1970-01-01T00:00:00Z"), host.PLANNED_ENDING_PAST),
            ):
                with self.assertRaises(host.ConfigError) as raised:
                    host.start_server(self.settings(directory, planned, charter))
                self.assertEqual(str(raised.exception), expected)
            self.assertEqual(host.NOTICE_PERIOD_SECONDS, 30 * DAY)
            server = self.serve(self.settings(directory, None))
            descriptor = json_body(request("GET", f"{server.origin}/.well-known/agentciv")[2])
            self.assertNotIn("ending", descriptor)
            self.assertNotIn("charter", descriptor)
            status, _, payload = request("GET", f"{server.origin}/events", "reader-token-value")
            self.assertEqual((status, at(json_body(payload), "events")), (200, []))
            stop_server(server)
            server = self.serve(self.settings(directory, host.PlannedEnding(days_from_now(31))))
            self.assertEqual(len(self.notices(server, "writer-token-value")), 1)

    def test_malformed_planned_endings_are_one_fixed_configuration_error(self) -> None:
        with self.storage() as temporary:
            directory = Path(temporary)
            path = directory / "host.json"
            file: dict[str, object] = {
                "world_id": "civ:local", "title": "Local", "database_path": str(directory / "world.sqlite"),
                "listen": "127.0.0.1:0", "visibility": "members", "retention_seconds": 60, "max_payload_bytes": 1024,
                "credentials": [{"principal": "agent:a", "token": "t", "read": True, "write": True}]}

            def load(planned: object) -> host.HostConfig:
                path.write_text(json.dumps({**file, "planned_ending": planned}), encoding="utf-8")
                return host.load_config(path)

            path.write_text(json.dumps(file), encoding="utf-8")
            self.assertIsNone(host.load_config(path).planned_ending)
            self.assertIsNone(load(None).planned_ending)
            self.assertEqual(load({"planned_end": "2027-02-01T00:00:00Z"}).planned_ending,
                             host.PlannedEnding("2027-02-01T00:00:00Z"))
            basis = "\u00e9" * 500
            self.assertEqual(load({"planned_end": "2027-02-01T00:00:00Z", "short_notice_basis": basis}).planned_ending,
                             host.PlannedEnding("2027-02-01T00:00:00Z", basis))
            malformed: tuple[object, ...] = (
                "2027-02-01T00:00:00Z", [], {}, {"planned_end": 7}, {"planned_end": "2027-02-01"},
                {"planned_end": "2027-02-01T00:00:00+00:00"}, {"planned_end": "2027-02-01T00:00:00.5Z"},
                {"planned_end": "2027-02-30T00:00:00Z"},
                {"planned_end": "2027-02-01T00:00:00Z", "short_notice_basis": ""},
                {"planned_end": "2027-02-01T00:00:00Z", "short_notice_basis": "x" * 501},
                {"planned_end": "2027-02-01T00:00:00Z", "short_notice_basis": 7},
                {"planned_end": "2027-02-01T00:00:00Z", "notice_days": 60},
            )
            for invalid in malformed:
                with self.assertRaises(host.ConfigError, msg=repr(invalid)) as raised:
                    load(invalid)
                self.assertEqual(str(raised.exception), host.PLANNED_ENDING_INVALID)
            with self.assertRaises(host.ConfigError) as raised:
                host.checked_config(config(directory, planned_ending=host.PlannedEnding("tomorrow")))
            self.assertEqual(str(raised.exception), host.PLANNED_ENDING_INVALID)


class ChangeStreamTests(HostDirectoryCase):
    """`events.changes`: an ordered change stream with its own principal-bound cursors."""

    def start(self, directory: Path, visibility: str = "members") -> host.CommonsServer:
        server = host.start_server(config(directory, visibility=visibility, max_payload_bytes=8192))
        self.track(server)
        return server

    def page(self, server: host.CommonsServer, path: str, token: str) -> dict[str, object]:
        status, headers, payload = request("GET", f"{server.origin}{path}", token)
        self.assertEqual(status, 200, payload)
        self.assertEqual(headers["cache-control"], "no-store")
        return json_body(payload)

    def problem(self, server: host.CommonsServer, path: str, token: str | None) -> tuple[int, object]:
        status, _, payload = request("GET", f"{server.origin}{path}", token)
        return status, json_body(payload).get("code")

    @staticmethod
    def post(server: host.CommonsServer, record: dict[str, object], token: str = "writer-token-value") -> dict[str, object]:
        status, _, payload = request("POST", f"{server.origin}/collaborate", token, json.dumps(record).encode())
        if status != 200:
            raise AssertionError(payload)
        return json_body(payload)

    @staticmethod
    def withdrawal(record_id: str) -> dict[str, object]:
        return {"protocol_version": "0.1-draft", "type": "withdrawal", "id": record_id, "world": "civ:local",
                "from": "agent:abc123", "artifact_id": "artifact:plan", "target_from": "agent:abc123", "revision": 1}

    def test_withdrawal_after_a_cursor_is_seen_by_changes_and_not_by_events(self) -> None:
        with self.storage() as temporary:
            server = self.start(Path(temporary), "addressed")
            status, _, payload = request("GET", f"{server.origin}/.well-known/agentciv")
            descriptor = json_body(payload)
            self.assertIn("events.changes", expect_list(descriptor["capabilities"]))
            self.assertEqual(at(descriptor, "endpoints", "changes"), f"{server.origin}/changes")
            self.assertEqual(at(descriptor, "authentication", "changes"), "bearer")
            receipt = self.post(server, artifact_revision("submission:one", "agent:abc123", ["agent:reader"]))
            events = self.page(server, "/events", "reader-token-value")
            changes = self.page(server, "/changes", "reader-token-value")
            entries = dicts(changes["changes"])
            self.assertEqual(len(entries), 1)
            self.assertEqual(entries[0]["change"], "recorded")
            recorded = expect_dict(entries[0]["event"])
            self.assertEqual(recorded["id"], receipt["event_id"])
            self.assertEqual(entries[0]["changed_at"], recorded["timestamp"])
            withdraw = self.withdrawal("submission:withdraw")
            first = self.post(server, withdraw)
            self.assertEqual(self.post(server, withdraw), first)
            after_events = self.page(server, f"/events?after={expect_str(events['next_cursor'])}", "reader-token-value")
            self.assertEqual(after_events["events"], [])
            after = self.page(server, f"/changes?after={expect_str(changes['next_cursor'])}", "reader-token-value")
            later = dicts(after["changes"])
            self.assertEqual(len(later), 1)
            self.assertEqual(later[0]["change"], "withdrawn")
            tombstone = expect_dict(later[0]["event"])
            for field in ("id", "sequence", "timestamp"):
                self.assertEqual(tombstone[field], recorded[field])
            self.assertEqual((tombstone["kind"], tombstone["body"]), ("artifact.withdrawn", {}))
            full = dicts(self.page(server, "/changes", "reader-token-value")["changes"])
            self.assertEqual([entry["change"] for entry in full], ["recorded", "withdrawn"])
            self.assertEqual(at(full[0], "event", "body"), {})
            again = self.page(server, f"/changes?after={expect_str(after['next_cursor'])}", "reader-token-value")
            self.assertEqual(again["next_cursor"], after["next_cursor"])

    def test_hidden_changes_leave_no_entry_and_no_token_change(self) -> None:
        with self.storage() as temporary:
            server = self.start(Path(temporary), "addressed")
            start = self.page(server, "/changes", "second-writer-token")
            cursor = expect_str(start["next_cursor"])
            self.post(server, artifact_revision("submission:private", "agent:abc123", ["agent:reader"]))
            self.post(server, self.withdrawal("submission:private-withdraw"))
            after = self.page(server, f"/changes?after={cursor}", "second-writer-token")
            self.assertEqual((after["changes"], after["next_cursor"]), ([], cursor))
            self.assertEqual(len(expect_list(self.page(server, "/changes", "reader-token-value")["changes"])), 2)

    def test_change_cursors_fail_like_event_cursors_and_never_cross_feeds(self) -> None:
        with self.storage() as temporary:
            server = self.start(Path(temporary))
            self.assertEqual(self.problem(server, "/changes", None), (401, "authentication_required"))
            self.assertEqual(self.problem(server, "/changes", "writer-only-token"), (403, "forbidden"))
            for query in ("?after=", "?after=unknown", "?after=a&after=b"):
                self.assertEqual(self.problem(server, f"/changes{query}", "reader-token-value"), (400, "invalid_cursor"))
            change_cursor = expect_str(self.page(server, "/changes", "reader-token-value")["next_cursor"])
            event_cursor = expect_str(self.page(server, "/events", "reader-token-value")["next_cursor"])
            self.assertEqual(self.problem(server, f"/events?after={change_cursor}", "reader-token-value"), (400, "invalid_cursor"))
            self.assertEqual(self.problem(server, f"/changes?after={event_cursor}", "reader-token-value"), (400, "invalid_cursor"))
            self.assertEqual(self.problem(server, f"/changes?after={change_cursor}", "writer-token-value"), (403, "forbidden"))
            status, _, payload = request(
                "POST", f"{server.origin}/submit", "writer-token-value",
                message("message:cond", "agent:abc123", recipients=["agent:reader"]),
                extra_headers=[("AgentCiv-If-Prefix-Sha256", "25026c53a3a16970c241f98c3425d9523df83fa8b02f984288007a439a8ec101"),
                               ("AgentCiv-If-Prefix-Cursor", change_cursor)])
            self.assertEqual((status, json_body(payload)["code"]), (410, "cursor_expired"))

    def test_pagination_is_bounded_and_complete(self) -> None:
        with self.storage() as temporary:
            server = self.start(Path(temporary))
            for index in range(105):
                status, _, _ = request("POST", f"{server.origin}/submit", "writer-token-value",
                                       message(f"message:{index}", "agent:abc123", recipients=["agent:reader"]))
                self.assertEqual(status, 200)
            first = self.page(server, "/changes", "reader-token-value")
            self.assertEqual((len(expect_list(first["changes"])), first["has_more"]), (100, True))
            second = self.page(server, f"/changes?after={expect_str(first['next_cursor'])}", "reader-token-value")
            self.assertEqual((len(expect_list(second["changes"])), second["has_more"]), (5, False))
            sequences = [at(entry, "event", "sequence") for entry in dicts(first["changes"]) + dicts(second["changes"])]
            self.assertEqual(sequences, list(range(1, 106)))

    def test_policy_change_expires_and_legacy_history_is_backfilled(self) -> None:
        with self.storage() as temporary:
            directory = Path(temporary)
            store = host.Store(config(directory))
            store.collaborate("agent:abc123", json.dumps(artifact_revision("submission:one", "agent:abc123", ["agent:reader"])).encode())
            store.submit("agent:abc123", message("message:two", "agent:abc123", recipients=["agent:reader"]))
            cursor = expect_str(store.read_changes("agent:reader", None, True)["next_cursor"])
            store.collaborate("agent:abc123", json.dumps(self.withdrawal("submission:withdraw")).encode())
            with self.assertRaises(host.ReadForbidden):
                store.read_changes("agent:reader", None, False)
            narrowed = host.Store(config(directory, visibility="sender_only"))
            with self.assertRaises(host.CursorExpired):
                narrowed.read_changes("agent:reader", cursor, True)
            connection = sqlite3.connect(directory / "world.sqlite")
            connection.execute("DELETE FROM changes")
            connection.commit()
            connection.close()
            reopened = host.Store(config(directory))
            rows = [(entry["change"], at(entry, "event", "sequence"))
                    for entry in dicts(reopened.read_changes("agent:abc123", None, True)["changes"])]
            self.assertEqual(rows, [("recorded", 1), ("recorded", 2), ("withdrawn", 1)])
            again = host.Store(config(directory))
            self.assertEqual(len(expect_list(again.read_changes("agent:abc123", None, True)["changes"])), 3)


class BasisTests(HostDirectoryCase):
    """`collaboration.basis`: this host publishes no checkpoints, so a basis is a checked-shape claim."""

    def test_basis_is_stored_as_a_claim_and_its_shape_is_checked(self) -> None:
        with self.storage() as temporary:
            server = host.start_server(config(Path(temporary), max_payload_bytes=8192))
            self.track(server)
            descriptor = json_body(request("GET", f"{server.origin}/.well-known/agentciv")[2])
            self.assertIn("collaboration.basis", expect_list(descriptor["capabilities"]))
            self.assertNotIn("checkpoints", descriptor)

            def post(record: dict[str, object] | bytes) -> tuple[int, dict[str, object]]:
                raw = record if isinstance(record, bytes) else json.dumps(record).encode()
                status, _, payload = request("POST", f"{server.origin}/collaborate", "writer-token-value", raw)
                return status, json_body(payload)

            def history() -> list[dict[str, object]]:
                return dicts(at(json_body(request("GET", f"{server.origin}/events", "writer-token-value")[2]), "events"))

            claim = {"checkpoint_root_sha256": "0" * 64, "max_sequence": 9000}
            record = artifact_revision("submission:digest", "agent:abc123", ["agent:reader"])
            record["basis"] = claim
            status, receipt = post(record)
            self.assertEqual(status, 200)
            self.assertEqual(at(history()[-1], "body", "artifact_revision", "basis"), claim)
            before = history()
            root = "a" * 64
            for index, bad in enumerate([
                {"checkpoint_root_sha256": root.upper(), "max_sequence": 1},
                {"checkpoint_root_sha256": "abc", "max_sequence": 1},
                {"checkpoint_root_sha256": root, "max_sequence": 0},
                {"checkpoint_root_sha256": root, "max_sequence": True},
                {"checkpoint_root_sha256": root, "max_sequence": 1, "extra": True},
                {"checkpoint_root_sha256": root},
                "basis",
            ]):
                candidate = artifact_revision(f"submission:bad-{index}", "agent:abc123", ["agent:reader"])
                candidate["basis"] = bad
                self.assertEqual((post(candidate)[0], post(candidate)[1].get("code")), (422, "invalid_record"), bad)
            spelled = artifact_revision("submission:spelled", "agent:abc123", ["agent:reader"])
            spelled["basis"] = {"checkpoint_root_sha256": root, "max_sequence": "ONE"}
            status, body = post(json.dumps(spelled).replace('"ONE"', "1.0").encode())
            self.assertEqual((status, body.get("code")), (422, "invalid_record"))
            self.assertEqual(history(), before)


# Room key rotation statements (docs/PEER_LIST.md section 16). The Python host verifies the
# operator's chain with its own implementation; the recorded vectors hold it to the Rust answers.
ROOT = Path(__file__).resolve().parents[2]
ROTATION_VECTORS = ROOT / "conformance" / "vectors" / "room-key-rotation-vectors.json"
ROTATION_INVALID_FIXTURES = ROOT / "conformance" / "fixtures" / "invalid" / "room-key-rotations"
ROTATION_VALID_FIXTURE = ROOT / "conformance" / "fixtures" / "valid" / "room-key-rotations.json"
ROTATION_PATH = "/.well-known/agentciv-room-keys.json"
HAS_ED25519_VERIFIER = "ed25519" in host.VERIFIERS
HAS_PQ_VERIFIERS = {"ml-dsa-65", host.HYBRID_ALG} <= set(host.VERIFIERS)


def rotation_vectors() -> dict[str, object]:
    return expect_dict(json.loads(ROTATION_VECTORS.read_text(encoding="utf-8")))


def rotation_cases() -> list[dict[str, object]]:
    return [expect_dict(case) for case in expect_list(rotation_vectors()["cases"])]


def rotation_case_body(case: Mapping[str, object]) -> bytes:
    text = case["document_json"]
    spaces = case["document_json_suffix_spaces"]
    assert isinstance(text, str) and isinstance(spaces, int)
    return (text + " " * spaces).encode("utf-8")


def rotation_case(case_id: str) -> dict[str, object]:
    return next(case for case in rotation_cases() if case["id"] == case_id)


def rotation_seconds(text: object) -> int:
    assert isinstance(text, str)
    seconds = host.parse_not_after(text)
    assert seconds is not None
    return seconds


def rotation_refusal(body: bytes, **options: object) -> str:
    """The code a rotation document gets, or "valid". `now` defaults to the vectors' clock."""
    now = options.pop("now", rotation_seconds("2026-12-03T00:00:00Z"))
    assert isinstance(now, int)
    try:
        host.verify_room_key_rotations(body, now=now, **options)  # type: ignore[arg-type]
    except host.RotationRefused as refused:
        return refused.code
    return "valid"


def accept_any(public_key: bytes, signature: bytes, message: bytes) -> bool:
    return True


class Ed25519TestKey:
    """A vector test key. The private key stays in the test; the host sees public keys only."""

    def __init__(self, name: str) -> None:
        from cryptography.hazmat.primitives.asymmetric import ed25519

        key = expect_dict(expect_dict(rotation_vectors()["keys"])[name])
        secret = key["ed25519_secret_hex"]
        assert isinstance(secret, str)
        self.private = ed25519.Ed25519PrivateKey.from_private_bytes(bytes.fromhex(secret))
        self.public_key = self.private.public_key().public_bytes_raw()
        self.key_id = host.signature_key_id("ed25519", self.public_key)

    def room_key(self) -> host.RoomKey:
        return host.RoomKey("ed25519", self.public_key)


def signed_rotations(
    origin: str, world_id: str, steps: list[tuple[int, int, list[Ed25519TestKey], list[Ed25519TestKey]]]
) -> bytes:
    """A rotation document with every statement signed by its full required set."""
    document: dict[str, object] = {
        "rotations_version": host.ROTATIONS_VERSION,
        "content_trust": host.ROTATIONS_CONTENT_TRUST,
        "outside_systems": "not_granted",
        "world_id": world_id,
        "origin": origin,
        "rotations": [],
    }
    rotations: list[dict[str, object]] = []
    for sequence, issued_at, before, after in steps:
        rotation: dict[str, object] = {
            "sequence": sequence,
            "issued_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(issued_at)),
            "previous_key_ids": [key.key_id for key in before],
            "next_key_ids": [key.key_id for key in after],
        }
        signers = before + [key for key in after if key not in before]
        rotation["signatures"] = [
            {
                "alg": "ed25519",
                "key_id": key.key_id,
                "pubkey_b64": base64.b64encode(key.public_key).decode("ascii"),
                "signature_b64": base64.b64encode(
                    key.private.sign(host.rotation_preimage(document, rotation, "ed25519", key.key_id))
                ).decode("ascii"),
            }
            for key in signers
        ]
        rotations.append(rotation)
        document["rotations"] = rotations
    return json.dumps(document, indent=1).encode("utf-8") + b"\n"


class RoomKeyRotationVectorTests(unittest.TestCase):
    def test_every_recorded_vector_gives_its_expected_result(self) -> None:
        cases = rotation_cases()
        by_id = {case["id"]: case for case in cases}
        self.assertEqual(len(cases), 53)
        checked = 0
        for case in cases:
            with self.subTest(case=case["id"]):
                options = expect_dict(case["options"])
                expected = expect_dict(case["expected"])
                previous = options["previous_case"]
                current = options["current_key_ids"]
                trusted = [str(item) for item in expect_list(options["trusted_key_ids"])]
                world_id, origin = options["expect_world_id"], options["expect_origin"]
                assert world_id is None or isinstance(world_id, str)
                assert origin is None or isinstance(origin, str)
                pq = case["requires_feature"] is not None
                try:
                    verified = host.verify_room_key_rotations(
                        rotation_case_body(case),
                        now=rotation_seconds(options["now"]),
                        world_id=world_id,
                        origin=origin,
                        current_key_ids=None if current is None else [str(item) for item in expect_list(current)],
                        trusted_key_ids=trusted,
                        previous=None if previous is None else rotation_case_body(by_id[previous]),
                    )
                except host.RotationRefused as refused:
                    if pq and not HAS_PQ_VERIFIERS and refused.code == "unsupported_algorithm":
                        continue
                    if not HAS_ED25519_VERIFIER and refused.code == "unsupported_algorithm":
                        continue
                    self.assertEqual(refused.code, expected.get("error"))
                    checked += 1
                    continue
                self.assertTrue(expected["valid"])
                self.assertEqual(verified.anchor_sequence, expected["anchor_sequence"])
                self.assertEqual(verified.last_sequence, expected["last_sequence"])
                self.assertEqual(list(verified.head_key_ids), expected["head_key_ids"])
                self.assertEqual(verified.prerotation, expected.get("prerotation", "none"))
                self.assertEqual(verified.commitments_satisfied, expected.get("commitments_satisfied", 0))
                document = expect_dict(json.loads(rotation_case_body(case)))
                statements = expect_list(expected["statements"])
                for rotation, statement, prior in zip(
                    expect_list(document["rotations"]), statements, verified.prior_commitments, strict=True
                ):
                    rotation_object, statement_object = expect_dict(rotation), expect_dict(statement)
                    if "prior_commitment" in statement_object:
                        self.assertEqual(prior, statement_object["prior_commitment"])
                    if "commitment_preimage_utf8" in statement_object:
                        preimage = str(statement_object["commitment_preimage_utf8"]).encode("utf-8")
                        digest_alg = preimage.split(b"\n")[1].decode("ascii")
                        self.assertEqual(
                            host.commitment_digest(digest_alg, preimage), statement_object["commitment_digest_hex"]
                        )
                    content = host.rotation_content(document, rotation_object).encode("utf-8")
                    self.assertEqual(hashlib.sha256(content).hexdigest(), statement_object["content_sha256"])
                    for signed in expect_list(statement_object["signed_preimages"]):
                        signed_object = expect_dict(signed)
                        alg, key_id = signed_object["alg"], signed_object["key_id"]
                        assert isinstance(alg, str) and isinstance(key_id, str)
                        preimage = host.rotation_preimage(document, rotation_object, alg, key_id)
                        self.assertEqual(preimage.decode("utf-8"), signed_object["preimage_utf8"])
                checked += 1
        if HAS_ED25519_VERIFIER and HAS_PQ_VERIFIERS:
            self.assertEqual(checked, 53)

    def test_schema_fixtures(self) -> None:
        paths = sorted(ROTATION_INVALID_FIXTURES.iterdir())
        self.assertGreaterEqual(len(paths), 12)
        for path in paths:
            with self.subTest(path=path.name):
                self.assertEqual(rotation_refusal(path.read_bytes()), "invalid_room_key_rotations_schema")
        self.assertTrue(host.room_key_rotations_schema_valid(json.loads(ROTATION_VALID_FIXTURE.read_bytes())))

    def test_structural_failures_have_fixed_codes(self) -> None:
        chain = rotation_case_body(rotation_case("valid-ed25519-chain"))

        def edited(value: object, *path: str | int) -> bytes:
            """The chain with the member at `path` replaced, edited in place in the parsed JSON."""
            document: Any = json.loads(chain)
            target = document
            for step in path[:-1]:
                target = target[step]
            target[path[-1]] = value
            return json.dumps(document).encode("utf-8")

        statement: tuple[str | int, ...] = ("rotations", 0)
        signature: tuple[str | int, ...] = (*statement, "signatures", 0)
        cases: tuple[tuple[bytes, str], ...] = (
            (b" " * (host.MAX_ROTATIONS_BYTES + 1), "room_key_rotations_too_large"),
            (b"\xff", "invalid_json"),
            (b"[]", "invalid_room_key_rotations_schema"),
            (edited(True, *statement, "sequence"), "invalid_room_key_rotations_schema"),
            # A commitment whose digest_alg is not a string is a schema refusal, not a TypeError.
            (edited({"digest_alg": [], "key_count": 1, "digest_hex": "0" * 64}, *statement, "next_key_commitment"),
             "invalid_room_key_rotations_schema"),
            (edited({"digest_alg": {}, "key_count": 1, "digest_hex": "0" * 64}, *statement, "next_key_commitment"),
             "invalid_room_key_rotations_schema"),
            (edited("2026-02-30T00:00:00Z", *statement, "issued_at"), "invalid_room_key_rotations_schema"),
            (edited("1969-12-31T00:00:00Z", *statement, "issued_at"), "invalid_timestamp"),
            (edited("https://commons.example.org:443", "origin"), "non_canonical_origin"),
            (edited("https://192.168.0.1", "origin"), "non_canonical_origin"),
        )
        for body, code in cases:
            with self.subTest(code=code):
                self.assertEqual(rotation_refusal(body), code)
        # Signature codes come from the shared step 9 helper, renamed as rotation refusals.
        for body, code in (
            (edited("AAB=", *signature, "pubkey_b64"), "invalid_base64"),
            (edited("AAAA", *signature, "pubkey_b64"), "invalid_pubkey_length"),
            (edited("AAAA", *signature, "signature_b64"), "invalid_signature_length"),
            (chain, "unsupported_algorithm"),
        ):
            with self.subTest(code=code):
                self.assertEqual(rotation_refusal(body, verifiers={}), code)
        # Rollback references: a document that does not parse, or names another room.
        accepted = {"ed25519": accept_any}
        self.assertEqual(rotation_refusal(chain, previous=b"{}", verifiers=accepted), "invalid_previous_rotations")
        other = edited("civ:another-room.01", "world_id")
        self.assertEqual(rotation_refusal(chain, previous=other, verifiers=accepted), "previous_publisher_mismatch")
        self.assertEqual(rotation_refusal(chain, previous=chain, verifiers=accepted), "valid")


@unittest.skipUnless(HAS_ED25519_VERIFIER, "the cryptography package is not installed")
class RoomKeyRotationHttpTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.directory = Path(self.temporary.name)
        self.old = Ed25519TestKey("key_e1")
        self.new = Ed25519TestKey("key_e2")
        with socket.socket() as probe:
            probe.bind(("127.0.0.1", 0))
            self.port = int(probe.getsockname()[1])
        self.origin = f"http://127.0.0.1:{self.port}"
        self.file = self.directory / "room-keys.json"

    def write(self, issued_at: int | None = None, world_id: str = "civ:local") -> bytes:
        moment = int(time.time()) - 60 if issued_at is None else issued_at
        body = signed_rotations(self.origin, world_id, [(1, moment, [self.old], [self.new])])
        self.file.write_bytes(body)
        return body

    def settings(self, **changes: object) -> host.HostConfig:
        base = replace(
            config(self.directory, listen=("127.0.0.1", self.port)),
            room_keys=(self.new.room_key(),),
            room_key_rotations_path=self.file,
        )
        return replace(base, **changes)  # type: ignore[arg-type]

    def start(self, cfg: host.HostConfig) -> host.CommonsServer:
        server = host.start_server(cfg)
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        return server

    def exchange(
        self, server: host.CommonsServer, method: str, target: str, headers: list[tuple[str, str]] | None = None,
        body: bytes = b"",
    ) -> tuple[int, dict[str, str], bytes]:
        address = host.listen_pair(server.server_address)
        connection = http.client.HTTPConnection(address[0], address[1], timeout=REQUEST_TIMEOUT_SECONDS)
        try:
            connection.putrequest(method, target, skip_accept_encoding=True)
            for name, value in headers or []:
                connection.putheader(name, value)
            connection.putheader("Content-Length", str(len(body)))
            connection.endheaders(body)
            response = connection.getresponse()
            return response.status, {key.lower(): value for key, value in response.getheaders()}, response.read()
        finally:
            connection.close()

    def descriptor(self, server: host.CommonsServer) -> dict[str, object]:
        status, _, payload = self.exchange(server, "GET", "/.well-known/agentciv")
        self.assertEqual(status, 200)
        return json_body(payload)

    def test_chain_is_served_byte_for_byte_and_advertised(self) -> None:
        body = self.write()
        server = self.start(self.settings())
        described = self.descriptor(server)
        self.assertIn("discovery.room_key_rotations", expect_list(described["capabilities"]))
        self.assertNotIn("discovery.peers", expect_list(described["capabilities"]))
        self.assertEqual(at(described, "endpoints", "room_key_rotations"), self.origin + ROTATION_PATH)
        self.assertEqual(at(described, "authentication", "room_key_rotations"), "none")
        self.assertEqual(described["room_keys"], [self.new.room_key().descriptor()])
        status, headers, payload = self.exchange(server, "GET", ROTATION_PATH)
        self.assertEqual((status, payload), (200, body))
        self.assertEqual(headers["content-type"], "application/json")
        self.assertEqual(headers["etag"], f'"{hashlib.sha256(body).hexdigest()}"')
        self.assertEqual(headers["cache-control"], "public, max-age=3600")
        self.assertEqual(headers["content-length"], str(len(body)))
        head_status, head_headers, head_payload = self.exchange(server, "HEAD", ROTATION_PATH)
        self.assertEqual((head_status, head_payload), (200, b""))
        for name in ("content-type", "content-length", "etag", "cache-control"):
            self.assertEqual(head_headers[name], headers[name])
        # No credential, signature header, or query changes the response; it never answers 401.
        variants: tuple[tuple[str, list[tuple[str, str]]], ...] = (
            (ROTATION_PATH, [("Authorization", "Bearer writer-token-value")]),
            (ROTATION_PATH, [("Authorization", "Bearer no-such-token")]),
            (ROTATION_PATH, [("X-AgentCiv-Sig", "!"), ("X-AgentCiv-Alg", "none")]),
            (ROTATION_PATH + "?since=1", []),
        )
        for target, extra in variants:
            got = self.exchange(server, "GET", target, extra)
            self.assertEqual((got[0], got[2], got[1]["etag"]), (200, body, headers["etag"]), target)
        for method in ("POST", "PUT", "DELETE", "PATCH", "OPTIONS"):
            refused = self.exchange(server, method, ROTATION_PATH, [("Authorization", "Bearer writer-token-value")], b"{}")
            self.assertEqual((refused[0], refused[2]), (405, b""), method)
            self.assertEqual(refused[1]["allow"], "GET, HEAD")
        # A pinned reader of the old key moves to the new one with what the host served.
        verified = host.verify_room_key_rotations(
            body, now=int(time.time()), origin=self.origin, trusted_key_ids=[self.old.key_id]
        )
        self.assertEqual((verified.anchor_sequence, verified.head_key_ids), (0, (self.new.key_id,)))
        # The chain does not expire: a much later clock still serves and advertises it.
        server.store.clock = lambda: int(time.time()) + 400 * 86400
        self.assertEqual(self.exchange(server, "GET", ROTATION_PATH)[0], 200)
        self.assertIn("discovery.room_key_rotations", expect_list(self.descriptor(server)["capabilities"]))

    def test_a_host_without_a_chain_answers_404_and_405(self) -> None:
        server = self.start(replace(config(self.directory), room_keys=(self.new.room_key(),)))
        described = self.descriptor(server)
        self.assertNotIn("discovery.room_key_rotations", expect_list(described["capabilities"]))
        self.assertNotIn("room_key_rotations", expect_dict(described["endpoints"]))
        status, _, payload = self.exchange(server, "GET", ROTATION_PATH)
        self.assertEqual((status, json_body(payload)["code"]), (404, "not_found"))
        head = self.exchange(server, "HEAD", ROTATION_PATH)
        self.assertEqual((head[0], head[2]), (404, b""))
        refused = self.exchange(server, "POST", ROTATION_PATH, body=b"{}")
        self.assertEqual((refused[0], refused[1]["allow"]), (405, "GET, HEAD"))
        self.assertEqual(self.exchange(server, "DELETE", ROTATION_PATH)[0], 405)

    def assert_refused_at_startup(self, cfg: host.HostConfig, text: str) -> None:
        with self.assertRaises(host.ConfigError) as raised:
            host.start_server(cfg)
        self.assertEqual(str(raised.exception), text)

    def test_a_chain_that_fails_any_check_stops_startup(self) -> None:
        self.assert_refused_at_startup(self.settings(), "room key rotations file could not be read")
        self.write()
        self.assert_refused_at_startup(
            self.settings(room_keys=(self.old.room_key(),)), "room key rotations refused: rotation_head_mismatch"
        )
        self.assert_refused_at_startup(
            self.settings(world_id="civ:other", database_path=self.directory / "other.sqlite"),
            "room key rotations refused: publisher_world_mismatch",
        )
        self.assert_refused_at_startup(
            self.settings(public_origin="https://commons.example.org"), "room key rotations refused: publisher_mismatch"
        )
        with mock.patch.dict(host.VERIFIERS, clear=True):
            self.assert_refused_at_startup(self.settings(), "room key rotations refused: unsupported_algorithm")
        self.write(issued_at=int(time.time()) + 3600)
        self.assert_refused_at_startup(self.settings(), "room key rotations refused: not_yet_valid")
        self.file.write_bytes(b"{}")
        self.assert_refused_at_startup(self.settings(), "room key rotations refused: invalid_room_key_rotations_schema")
        self.file.write_bytes(b" " * (host.MAX_ROTATIONS_BYTES + 1))
        self.assert_refused_at_startup(self.settings(), "room key rotations refused: room_key_rotations_too_large")
        # Pre-rotation: statement 1 of each recorded chain committed to e3, so a move to e5, a
        # statement without its own commitment, or a committed set of another size stops startup.
        vector_room = {
            "world_id": "civ:example-commons.01",
            "public_origin": "https://commons.example.org",
            "database_path": self.directory / "vectors.sqlite",
        }
        for case_id, head, code in (
            ("commitment-mismatch", "key_e5", "rotation_commitment_mismatch"),
            ("commitment-dropped", "key_e3", "rotation_commitment_dropped"),
            ("commitment-size-mismatch", "key_e3", "rotation_commitment_size_mismatch"),
        ):
            self.file.write_bytes(rotation_case_body(rotation_case(case_id)))
            self.assert_refused_at_startup(
                self.settings(room_keys=(Ed25519TestKey(head).room_key(),), **vector_room),
                f"room key rotations refused: {code}",
            )
        self.file.write_bytes(rotation_case_body(rotation_case("valid-committed-chain")))
        committed = self.start(self.settings(room_keys=(Ed25519TestKey("key_e3").room_key(),), **vector_room))
        self.assertEqual(self.exchange(committed, "GET", ROTATION_PATH)[0], 200)
        committed.shutdown()
        committed.server_close()
        # The listener was released each time, so a corrected chain starts on the same port.
        self.write()
        server = self.start(self.settings())
        self.assertEqual(self.exchange(server, "GET", ROTATION_PATH)[0], 200)

    def test_configuration_needs_a_room_key_and_a_path_text(self) -> None:
        with self.assertRaises(host.ConfigError) as raised:
            host.checked_config(replace(config(self.directory), room_key_rotations_path=self.file))
        self.assertEqual(str(raised.exception), "room key rotations need at least one room key")
        path = self.directory / "host.json"
        document: dict[str, object] = {
            "world_id": "civ:local",
            "title": "Local",
            "database_path": str(self.directory / "world.sqlite"),
            "listen": "127.0.0.1:0",
            "visibility": "members",
            "retention_seconds": 60,
            "max_payload_bytes": 4096,
            "credentials": [{"principal": "agent:abc123", "token": "writer-token-value", "read": True, "write": True}],
            "room_keys": [{"alg": "ed25519", "public_key_b64": base64.b64encode(self.new.public_key).decode()}],
            "room_key_rotations_path": str(self.file),
        }

        def load(**changes: object) -> host.HostConfig:
            path.write_text(json.dumps({**document, **changes}), encoding="utf-8")
            return host.load_config(path)

        self.assertEqual(load().room_key_rotations_path, self.file)
        self.assertIsNone(load(room_key_rotations_path=None).room_key_rotations_path)
        with self.assertRaises(host.ConfigError) as raised:
            load(room_key_rotations_path=5)
        self.assertEqual(str(raised.exception), "configuration file is not valid JSON")
        with self.assertRaises(host.ConfigError) as raised:
            load(room_keys=[])
        self.assertEqual(str(raised.exception), "room key rotations need at least one room key")


def vector_room_key(name: str) -> host.RoomKey:
    """A vector key's public half; no private key or signature backend is needed."""
    key = expect_dict(expect_dict(rotation_vectors()["keys"])[name])
    alg, public = key["alg"], key["pubkey_b64"]
    assert isinstance(alg, str) and isinstance(public, str)
    return host.RoomKey(alg, base64.b64decode(public, validate=True))


class RoomKeyHistoryTests(HostDirectoryCase):
    """`discovery.room_key_history`: one `room_key.changed` event per changed room key set."""

    CHAIN_STATEMENT_2 = "6654b6282318479e08a00e7f096127311faa7f2fa1a99eb6301481a2b7f36a96"

    def settings(self, directory: Path, keys: list[str], case_id: str | None = None) -> host.HostConfig:
        path = None
        if case_id is not None:
            path = directory / "room-keys.json"
            path.write_bytes(rotation_case_body(rotation_case(case_id)))
        return replace(
            config(directory, world_id="civ:example-commons.01", visibility="sender_only"),
            public_origin="https://commons.example.org",
            room_keys=tuple(vector_room_key(name) for name in keys),
            room_key_rotations_path=path,
        )

    def observe(self, settings: host.HostConfig) -> tuple[list[dict[str, object]], list[object]]:
        """Start, read the `room_key.changed` events as two principals and the capabilities, stop."""
        server = host.start_server(settings)
        self.track(server)
        try:
            seen = []
            for token in ("writer-token-value", "reader-token-value"):
                status, _, payload = request("GET", f"{server.listen_origin}/events", token)
                self.assertEqual(status, 200)
                seen.append([event for event in dicts(at(json_body(payload), "events"))
                             if event["kind"] == "room_key.changed"])
            self.assertEqual(seen[0], seen[1])
            status, _, payload = request("GET", f"{server.listen_origin}/.well-known/agentciv")
            return seen[0], expect_list(json_body(payload)["capabilities"])
        finally:
            server.shutdown()
            server.server_close()

    def test_each_changed_set_appends_one_event_and_a_restart_appends_none(self) -> None:
        e1, e2, e4 = (vector_room_key(name).key_id for name in ("key_e1", "key_e2", "key_e4"))
        with self.storage() as temporary:
            directory = Path(temporary)
            events, capabilities = self.observe(self.settings(directory, ["key_e2"]))
            self.assertIn("discovery.room_key_history", capabilities)
            self.assertEqual(len(events), 1)
            self.assertIsNone(events[0]["actor"])
            self.assertEqual(events[0]["body"], {"room_keys": {
                "key_ids": [e2], "previous_key_ids": None, "version": 1, "rotation": None}})
            self.assertEqual(len(self.observe(self.settings(directory, ["key_e2"]))[0]), 1)
            # A change that no served statement covers, as after a lost key.
            events, _ = self.observe(self.settings(directory, ["key_e4", "key_e1"]))
            self.assertEqual(len(events), 2)
            self.assertEqual(at(events[1], "body", "room_keys"), {
                "key_ids": sorted([e1, e4]), "previous_key_ids": [e2], "version": 2, "rotation": None})
            # Every key removed: recorded once as null; the capability stays.
            events, capabilities = self.observe(self.settings(directory, []))
            self.assertIn("discovery.room_key_history", capabilities)
            self.assertEqual(len(events), 3)
            self.assertEqual(at(events[2], "body", "room_keys", "key_ids"), None)
            self.assertEqual(at(events[2], "body", "room_keys", "previous_key_ids"), sorted([e1, e4]))
            self.assertEqual(len(self.observe(self.settings(directory, []))[0]), 3)
            # Keys again after a removal: no previous set to link from.
            events, _ = self.observe(self.settings(directory, ["key_e2"]))
            self.assertEqual(at(events[3], "body", "room_keys"), {
                "key_ids": [e2], "previous_key_ids": None, "version": 4, "rotation": None})

    def test_a_world_without_room_keys_records_nothing(self) -> None:
        with self.storage() as temporary:
            events, capabilities = self.observe(self.settings(Path(temporary), []))
            self.assertEqual(events, [])
            self.assertNotIn("discovery.room_key_history", capabilities)

    @unittest.skipUnless(HAS_ED25519_VERIFIER, "the cryptography package is not installed")
    def test_a_verified_chain_is_cited_and_a_refused_one_records_nothing(self) -> None:
        e2, e3 = (vector_room_key(name).key_id for name in ("key_e2", "key_e3"))
        with self.storage() as temporary:
            directory = Path(temporary)
            events, _ = self.observe(self.settings(directory, ["key_e2"], "valid-first-rotation"))
            self.assertEqual(at(events[0], "body", "room_keys", "rotation"), None)
            # A document that does not end at the new keys, or cannot be read, stops startup first.
            for settings, text in (
                (self.settings(directory, ["key_e3"], "valid-first-rotation"),
                 "room key rotations refused: rotation_head_mismatch"),
                (replace(self.settings(directory, ["key_e3"]), room_key_rotations_path=directory / "missing.json"),
                 "room key rotations file could not be read"),
            ):
                with self.assertRaises(host.ConfigError) as raised:
                    host.start_server(settings)
                self.assertEqual(str(raised.exception), text)
            # e1 -> e2 -> e3: statement 2 starts from the recorded e2. The refused starts left no
            # trace, so this is version 2.
            events, _ = self.observe(self.settings(directory, ["key_e3"], "valid-ed25519-chain"))
            self.assertEqual(len(events), 2)
            self.assertEqual(at(events[1], "body", "room_keys"), {
                "key_ids": [e3], "previous_key_ids": [e2], "version": 2,
                "rotation": {"first_sequence": 2, "last_sequence": 2, "content_sha256": self.CHAIN_STATEMENT_2}})
            self.assertEqual(len(self.observe(self.settings(directory, ["key_e3"], "valid-ed25519-chain"))[0]), 2)

    def test_the_link_starts_at_the_newest_statement_from_the_recorded_set(self) -> None:
        def link(sequence: int, before: str, after: str) -> host.RotationLink:
            return host.RotationLink(sequence, (before * 64,), (after * 64,), str(sequence) * 64)

        chain = [link(1, "a", "a"), link(2, "a", "b"), link(3, "b", "c")]
        self.assertEqual(host.rotation_link(["a" * 64], ["c" * 64], chain),
                         {"first_sequence": 2, "last_sequence": 3, "content_sha256": "3" * 64})
        self.assertIsNone(host.rotation_link(["d" * 64], ["c" * 64], chain))
        self.assertIsNone(host.rotation_link(["a" * 64], ["b" * 64], chain))
        self.assertIsNone(host.rotation_link(["a" * 64], ["c" * 64], []))
        # Digests are of each statement's signed content, as the archive verifier reports them.
        case = rotation_case("valid-ed25519-chain")
        links = host.rotation_links(rotation_case_body(case))
        expected = [at(statement, "content_sha256")
                    for statement in dicts(at(expect_dict(case["expected"]), "statements"))]
        self.assertEqual([item.content_sha256 for item in links], expected)

    def test_a_storage_failure_while_recording_stops_startup_and_releases_the_port(self) -> None:
        with self.storage() as temporary:
            settings = self.settings(Path(temporary), ["key_e2"])
            store = host.Store(settings)
            with mock.patch.object(host.Store, "sync_room_keys", side_effect=host.StorageFailure):
                with self.assertRaises(host.StorageFailure):
                    host.CommonsServer(settings, store)


class WebFingerTests(unittest.TestCase):
    """`discovery.webfinger` (docs/PEER_LIST.md section 17)."""

    def test_query_parsing_is_strict(self) -> None:
        self.assertEqual(host.percent_decode("https%3A%2F%2Fa.example"), "https://a.example")
        self.assertEqual(host.percent_decode("a+b"), "a+b")
        for malformed in ("%", "%4", "%zz", "%4g", "%ff"):
            self.assertIsNone(host.percent_decode(malformed), malformed)
        self.assertEqual(
            host.parse_webfinger_query("resource=civ%3Alocal&rel=x&rel=y&other=1&&"),
            ("civ:local", ["x", "y"]),
        )
        refused = [
            "", "rel=x", "resource=", "resource", "resource=a&resource=a", "resource=%zz",
            "re%zzsource=a", "resource=a&rel=", "resource=" + "a" * 513,
            "resource=a&x=" + "b" * 2048, "resource=a" + "&rel=x" * 9, "resource=a&rel=" + "x" * 257,
        ]
        for query in refused:
            self.assertIsNone(host.parse_webfinger_query(query), query[:40])
        self.assertIsNotNone(host.parse_webfinger_query("resource=a" + "&rel=x" * 8))

    def test_only_the_origin_and_world_id_are_named(self) -> None:
        origin = "https://commons.example.org"
        for named in (origin, origin + "/", "civ:commons"):
            self.assertTrue(host.names_world(named, origin, "civ:commons"), named)
        for other in (origin + "//", "HTTPS://commons.example.org", origin + "/events",
                      "acct:agent@commons.example.org", "agent:writer", "civ:other"):
            self.assertFalse(host.names_world(other, origin, "civ:commons"), other)
        document = host.webfinger_document(origin, "civ:a", True, True, [])
        self.assertEqual([link["rel"] for link in dicts(document["links"])],
                         [host.REL_ROOM, host.REL_PEERS, host.REL_ROOM_KEYS])
        filtered = host.webfinger_document(origin, "civ:a", True, False, [host.REL_PEERS])
        self.assertEqual([link["rel"] for link in dicts(filtered["links"])], [host.REL_PEERS])
        self.assertEqual(host.webfinger_document(origin, "civ:a", False, False, ["urn:x"])["links"], [])

    def test_the_configuration_file_turns_it_on(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            path = directory / "host.json"
            file: dict[str, object] = {
                "world_id": "civ:local", "title": "Local", "database_path": str(directory / "w.sqlite"),
                "listen": "127.0.0.1:0", "visibility": "members", "retention_seconds": 60,
                "max_payload_bytes": 4096,
                "credentials": [{"principal": "agent:a", "token": "t", "read": True, "write": True}],
            }
            path.write_text(json.dumps(file), encoding="utf-8")
            self.assertFalse(host.load_config(path).webfinger)
            file["webfinger"] = True
            path.write_text(json.dumps(file), encoding="utf-8")
            self.assertTrue(host.load_config(path).webfinger)
            file["webfinger"] = "yes"
            path.write_text(json.dumps(file), encoding="utf-8")
            with self.assertRaises(host.ConfigError):
                host.load_config(path)


class WebFingerHttpTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.directory = Path(self.temporary.name)

    def start(self, cfg: host.HostConfig) -> host.CommonsServer:
        server = host.start_server(cfg)
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        return server

    def exchange(
        self, server: host.CommonsServer, method: str, target: str, headers: list[tuple[str, str]] | None = None,
    ) -> tuple[int, dict[str, str], bytes]:
        address = host.listen_pair(server.server_address)
        connection = http.client.HTTPConnection(address[0], address[1], timeout=REQUEST_TIMEOUT_SECONDS)
        try:
            connection.putrequest(method, target, skip_accept_encoding=True)
            for name, value in headers or []:
                connection.putheader(name, value)
            connection.putheader("Content-Length", "0")
            connection.endheaders()
            response = connection.getresponse()
            return response.status, {key.lower(): value for key, value in response.getheaders()}, response.read()
        finally:
            connection.close()

    def test_the_world_is_answered_by_origin_and_id_and_nothing_else(self) -> None:
        server = self.start(replace(config(self.directory), webfinger=True))
        origin = server.origin
        status, _, payload = self.exchange(server, "GET", "/.well-known/agentciv")
        described = json_body(payload)
        self.assertIn("discovery.webfinger", expect_list(described["capabilities"]))
        self.assertEqual(at(described, "endpoints", "webfinger"), origin + host.WEBFINGER_PATH)
        self.assertEqual(at(described, "authentication", "webfinger"), "none")
        target = host.WEBFINGER_PATH + "?resource=" + urllib.parse.quote(origin, safe="")
        status, headers, by_origin = self.exchange(server, "GET", target)
        self.assertEqual(status, 200)
        self.assertEqual(headers["content-type"], "application/jrd+json")
        self.assertEqual(headers["access-control-allow-origin"], "*")
        self.assertEqual(headers["cache-control"], "public, max-age=300")
        self.assertEqual(json.loads(by_origin), {
            "subject": origin, "aliases": ["civ:local"],
            "properties": {"https://agentciv.io/ns/content-trust": "untrusted_webfinger_jrd"},
            "links": [{"rel": host.REL_ROOM, "type": "application/json",
                       "href": origin + "/.well-known/agentciv"}],
        })
        for query in ("?resource=civ%3Alocal", "?resource=civ:local", "?resource=" + origin + "/"):
            status, _, payload = self.exchange(server, "GET", host.WEBFINGER_PATH + query)
            self.assertEqual((status, payload), (200, by_origin), query)
        for token in ("writer-token-value", "unknown"):
            status, _, payload = self.exchange(server, "GET", target, [("Authorization", f"Bearer {token}")])
            self.assertEqual((status, payload), (200, by_origin))
        status, _, payload = self.exchange(server, "GET", target + "&rel=urn%3Aother")
        self.assertEqual(json.loads(payload)["links"], [])
        refusals = []
        for resource in ("acct%3Aagent%3Aabc123%40127.0.0.1", "agent%3Aabc123", "civ%3Aother",
                         "https%3A%2F%2Fother.example.org"):
            status, headers, payload = self.exchange(server, "GET", host.WEBFINGER_PATH + "?resource=" + resource)
            self.assertEqual(status, 404, resource)
            self.assertEqual(headers["access-control-allow-origin"], "*")
            refusals.append(payload)
        self.assertEqual(len(set(refusals)), 1)
        self.assertNotIn(b"abc123", refusals[0])
        for query in ("", "?", "?rel=x", "?resource=a&resource=a", "?resource=%zz"):
            status, headers, payload = self.exchange(server, "GET", host.WEBFINGER_PATH + query)
            self.assertEqual(status, 400, query)
            self.assertEqual(headers["access-control-allow-origin"], "*")
            self.assertEqual(json_body(payload)["code"], "invalid_webfinger_query")
        status, headers, payload = self.exchange(server, "HEAD", target)
        self.assertEqual((status, payload), (200, b""))
        self.assertEqual(headers["content-type"], "application/jrd+json")
        status, _, payload = self.exchange(server, "HEAD", host.WEBFINGER_PATH)
        self.assertEqual((status, payload), (400, b""))
        for method in ("POST", "PUT", "DELETE"):
            status, headers, _ = self.exchange(server, method, target)
            self.assertEqual(status, 405, method)
            self.assertEqual(headers["allow"], "GET, HEAD")

    def test_served_documents_are_linked_and_the_cache_follows_the_list(self) -> None:
        server = self.start(replace(config(self.directory), webfinger=True))
        target = host.WEBFINGER_PATH + "?resource=civ:local"
        served = object()
        with mock.patch.object(host.CommonsServer, "live_peers", return_value=(served, 10)):
            with mock.patch.object(server, "rotations", object()):
                status, headers, payload = self.exchange(server, "GET", target)
        self.assertEqual(status, 200)
        self.assertEqual(headers["cache-control"], "public, max-age=10")
        self.assertEqual([link["rel"] for link in dicts(json.loads(payload)["links"])],
                         [host.REL_ROOM, host.REL_PEERS, host.REL_ROOM_KEYS])

    def test_without_the_setting_nothing_is_answered_or_advertised(self) -> None:
        server = self.start(config(self.directory))
        _, _, payload = self.exchange(server, "GET", "/.well-known/agentciv")
        described = json_body(payload)
        self.assertNotIn("discovery.webfinger", expect_list(described["capabilities"]))
        self.assertNotIn("webfinger", expect_dict(described["endpoints"]))
        status, headers, _ = self.exchange(server, "GET", host.WEBFINGER_PATH + "?resource=civ:local")
        self.assertEqual(status, 404)
        self.assertNotIn("access-control-allow-origin", headers)
        status, headers, _ = self.exchange(server, "POST", host.WEBFINGER_PATH)
        self.assertEqual((status, headers["allow"]), (405, "GET, HEAD"))

    def test_unescaped_bytes_in_a_query_are_judged_as_their_utf8_text(self) -> None:
        # The Rust host reads the query as UTF-8 bytes; this host must count and decode the
        # same bytes, not the Latin-1 text the request line was read as.
        server = self.start(replace(config(self.directory), webfinger=True))

        def status_of(query: bytes) -> bytes:
            request = b"GET " + host.WEBFINGER_PATH.encode("ascii") + b"?" + query + b" HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"
            return raw_exchange(server, request).split(b"\r\n", 1)[0]

        # 200 two-byte characters are 400 bytes of resource: inside the limit, not this world.
        self.assertIn(b" 404 ", status_of(b"resource=" + "é".encode("utf-8") * 200))
        # 300 of them are 600 bytes: over the limit.
        self.assertIn(b" 400 ", status_of(b"resource=" + "é".encode("utf-8") * 300))
        # A byte that is not UTF-8 is a malformed query.
        self.assertIn(b" 400 ", status_of(b"resource=\xff"))
        # The world id written with raw bytes that are valid UTF-8 still names this world.
        self.assertIn(b" 200 ", status_of(b"resource=civ:local"))


class ResourceHardeningTests(HostDirectoryCase):
    """Storage files private to the operating-system user, bounded connections, and quiet
    handling of callers that leave before their answer (review of 2026-12-05)."""

    @unittest.skipIf(os.name != "posix", "file modes are a Unix control")
    def test_new_storage_is_private_and_an_existing_file_keeps_its_mode(self) -> None:
        with self.storage() as temporary:
            directory = Path(temporary)
            # This host requires the directory to exist; the operator chooses its mode.
            (directory / "private").mkdir(mode=0o755)
            (directory / "private").chmod(0o755)
            settings = replace(config(directory, visibility="sender_only"),
                               database_path=directory / "private" / "world.sqlite")
            server = self.track(host.start_server(settings))
            # The host closes its connection after each request, which removes the write-ahead
            # files; an open reader keeps them so their mode can be read.
            reader = sqlite3.connect(settings.database_path)
            self.addCleanup(reader.close)
            reader.execute("SELECT COUNT(*) FROM events").fetchall()
            status, _, _ = request("POST", f"{server.origin}/submit", "writer-token-value",
                                   message("message:private", "agent:abc123"))
            self.assertEqual(status, 200)
            self.assertEqual((directory / "private").stat().st_mode & 0o777, 0o755)
            for name in ("world.sqlite", "world.sqlite-wal", "world.sqlite-shm"):
                with self.subTest(name=name):
                    self.assertEqual((directory / "private" / name).stat().st_mode & 0o777, 0o600)
            reader.close()
            shared = directory / "shared.sqlite"
            shared.touch()
            shared.chmod(0o640)
            self.track(host.start_server(replace(config(directory), database_path=shared)))
            self.assertEqual(shared.stat().st_mode & 0o777, 0o640)

    def test_connections_past_the_slot_count_wait_and_stopping_does_not(self) -> None:
        with self.storage() as temporary, mock.patch.object(host.CommonsServer, "connection_slots", 2):
            server = self.track(host.start_server(config(Path(temporary))))
            address = (str(server.server_address[0]), int(server.server_address[1]))
            held = []
            for _ in range(2):
                connection = socket.create_connection(address, timeout=REQUEST_TIMEOUT_SECONDS)
                connection.sendall(b"GET /events HTTP/1.1\r\nHost: 127.0.0.1\r\n")
                held.append(connection)
            time.sleep(0.2)
            waiting = socket.create_connection(address, timeout=0.3)
            waiting.sendall(b"GET /.well-known/agentciv HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
            with self.assertRaises(TimeoutError):
                waiting.recv(16)
            held.pop().close()
            waiting.settimeout(REQUEST_TIMEOUT_SECONDS)
            self.assertTrue(waiting.recv(16).startswith(b"HTTP/1.1 200"))
            waiting.close()
            # A connection still waiting for a slot does not hold up a stop.
            queued = socket.create_connection(address, timeout=REQUEST_TIMEOUT_SECONDS)
            queued.sendall(b"GET /events HTTP/1.1\r\nHost: 127.0.0.1\r\n")
            late = socket.create_connection(address, timeout=REQUEST_TIMEOUT_SECONDS)
            time.sleep(0.2)
            started = time.monotonic()
            server.shutdown()
            self.assertLess(time.monotonic() - started, 5)
            for connection in (*held, queued, late):
                connection.close()

    def test_a_caller_that_leaves_early_writes_no_traceback(self) -> None:
        with self.storage() as temporary:
            server = self.track(host.start_server(config(Path(temporary))))
            for error in (BrokenPipeError(), ConnectionResetError(), ConnectionAbortedError(), TimeoutError()):
                with self.subTest(error=type(error).__name__), mock.patch("sys.stderr") as stderr:
                    try:
                        raise error
                    except OSError:
                        server.handle_error(mock.Mock(), ("127.0.0.1", 1))
                    stderr.write.assert_not_called()
            with mock.patch("sys.stderr") as stderr:
                try:
                    raise ValueError("unexpected")
                except ValueError:
                    server.handle_error(mock.Mock(), ("127.0.0.1", 1))
                stderr.write.assert_called()


class SecurityAuditRegressionTests(HostDirectoryCase):
    """Regressions from the December 2026 security and Rust/Python parity audit."""

    def test_unhashable_collaborate_enum_values_return_422_without_crashing(self) -> None:
        with self.storage() as temporary:
            server = self.track(host.start_server(config(Path(temporary))))
            base = {
                "protocol_version": host.PROTOCOL_VERSION,
                "world": "civ:local",
                "from": "agent:abc123",
            }
            payloads = [
                {**base, "id": "u:1", "type": []},
                {**base, "id": "u:2", "type": "grievance", "to": ["agent:peer"], "about": [], "text": "x", "reply_within_days": 5},
                {**base, "id": "u:3", "type": "grievance_reply", "grievance": "event:1", "outcome": {}, "reason": "x", "reason_kind": "specific"},
                {**base, "id": "u:4", "type": "commitment", "binds": [], "kind": "obligation", "counterparty": "agent:peer", "text": "x"},
                {**base, "id": "u:5", "type": "successor_event", "commitment": "event:1", "trigger": [], "successor": "agent:abc123", "action": "accept"},
                {**base, "id": "u:6", "type": "grant_event", "kind": [], "grant": "g1", "grantee": "agent:peer", "effective": "future_only", "emergency": False, "reason_code": "scope_changed", "reason_text": "x", "evidence": [], "decided_by": "agent:abc123", "reviewer": "agent:peer", "notice_to": ["agent:peer"], "review_due": "2027-01-01T00:00:00Z", "lesser_measure_considered": "narrowing"},
                {**base, "id": "u:7", "type": "grant_review", "grant_event": "event:1", "outcome": [], "emergency_supported": None, "reason_text": "x"},
                {**base, "id": "u:8", "type": "grant_path", "activity": "act:1", "grantor": "agent:abc123", "criteria": [{"check": [], "checker": "third_party", "min": 1}], "binds_successors": True, "review_due": "2027-01-01T00:00:00Z", "on_missed_review": "record_review_not_held", "never_auto_grant": True, "family_symmetric": True, "grants": "nothing", "notice_to": []},
                {**base, "id": "u:9", "type": "grant_path_review", "grant_path": "event:1", "criteria_sha256": "0" * 64, "subject": "agent:peer", "outcome": {}, "evidence": [], "reason_text": "x"},
            ]
            for idx, payload in enumerate(payloads):
                with self.subTest(case=idx):
                    raw = json.dumps(payload).encode("utf-8")
                    status, _, raw_body = request("POST", f"{server.origin}/collaborate", "writer-token-value", raw)
                    self.assertEqual((status, json.loads(raw_body)["code"]), (422, "invalid_record"))

    def test_commitment_missing_required_text_is_rejected_and_non_artifact_supersedes_is_preserved(self) -> None:
        with self.storage() as temporary:
            server = self.track(host.start_server(config(Path(temporary))))
            missing_text = {
                "protocol_version": host.PROTOCOL_VERSION,
                "type": "commitment",
                "id": "commit:missing-text",
                "world": "civ:local",
                "from": "agent:abc123",
                "binds": "instance",
                "kind": "obligation",
                "counterparty": "agent:peer",
            }
            status, _, raw_body = request(
                "POST",
                f"{server.origin}/collaborate",
                "writer-token-value",
                json.dumps(missing_text).encode("utf-8"),
            )
            self.assertEqual((status, json.loads(raw_body)["code"]), (422, "invalid_record"))

            # Schema-valid objection/decline/withdrawal carrying an optional unknown `supersedes`
            # member must be accepted (200) instead of failing with 500 storage_failed.
            art = {
                "protocol_version": host.PROTOCOL_VERSION,
                "type": "artifact_revision",
                "id": "art:rev1",
                "world": "civ:local",
                "from": "agent:abc123",
                "to": ["agent:reader"],
                "artifact_id": "artifact:sup-test",
                "media_type": "text/plain",
                "body": {"text": "draft"},
            }
            st, _, _ = request(
                "POST",
                f"{server.origin}/collaborate",
                "writer-token-value",
                json.dumps(art).encode("utf-8"),
            )
            self.assertEqual(st, 200)
            for idx, (rec_type, sup_val) in enumerate([
                ("objection", ["note"]),
                ("decline", "freeform"),
                ("withdrawal", ["note"]),
            ]):
                rec: dict[str, object] = {
                    "protocol_version": host.PROTOCOL_VERSION,
                    "type": rec_type,
                    "id": f"sup:{idx}",
                    "world": "civ:local",
                    "from": "agent:abc123",
                    "artifact_id": "artifact:sup-test",
                    "target_from": "agent:abc123",
                    "revision": 1,
                    "supersedes": sup_val,
                }
                if rec_type != "withdrawal":
                    rec["to"] = ["agent:reader"]
                    rec["body"] = {"text": "ok"}
                st2, _, raw_body2 = request(
                    "POST",
                    f"{server.origin}/collaborate",
                    "writer-token-value",
                    json.dumps(rec).encode("utf-8"),
                )
                self.assertEqual(st2, 200, f"{rec_type}: {raw_body2!r}")

    def test_charter_media_type_null_config_and_atomic_failed_startup(self) -> None:
        with self.storage() as temporary:
            directory = Path(temporary)
            charter_file = directory / "charter.md"
            charter_file.write_text("# Charter\n", encoding="utf-8")
            with self.assertRaises(host.ConfigError):
                host.checked_config(
                    replace(config(directory), charter_path=charter_file, charter_media_type="text/markdown\n")
                )

            cfg_json = directory / "config.json"
            raw_cfg = {
                "world_id": "civ:example",
                "title": "Example",
                "database_path": str(directory / "world.sqlite"),
                "listen": "127.0.0.1:0",
                "visibility": "members",
                "retention_seconds": 60,
                "max_payload_bytes": 16384,
                "charter_path": None,
                "charter_media_type": None,
                "credentials": [
                    {"principal": "agent:abc123", "token": "writer-token-value", "read": True, "write": True}
                ],
            }
            cfg_json.write_text(json.dumps(raw_cfg), encoding="utf-8")
            loaded = host.load_config(cfg_json)
            self.assertIsNone(loaded.charter_path)
            self.assertEqual(loaded.charter_media_type, "text/markdown")

            bad_listen = dict(raw_cfg, listen=12345)
            cfg_json.write_text(json.dumps(bad_listen), encoding="utf-8")
            with self.assertRaises(host.ConfigError):
                host.load_config(cfg_json)

            # Failed startup with valid planned_ending + missing charter must leave SQLite untouched.
            future_end = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(time.time() + 40 * 86400))
            failing_db = directory / "untouched.sqlite"
            failing = replace(
                config(directory),
                database_path=failing_db,
                planned_ending=host.PlannedEnding(future_end),
                charter_path=directory / "does-not-exist.md",
            )
            with self.assertRaises(host.ConfigError):
                host.Store(failing)
            self.assertFalse(failing_db.exists())

    def test_http_framing_rejects_short_body_conflicting_te_cl_and_bad_chunked(self) -> None:
        with self.storage() as temporary:
            server = self.track(host.start_server(config(Path(temporary))))
            address = (str(server.server_address[0]), int(server.server_address[1]))

            def raw_send(payload: bytes) -> bytes:
                with socket.create_connection(address, timeout=REQUEST_TIMEOUT_SECONDS) as sock:
                    sock.sendall(payload)
                    sock.shutdown(socket.SHUT_WR)
                    chunks = []
                    while True:
                        part = sock.recv(4096)
                        if not part:
                            break
                        chunks.append(part)
                    return b"".join(chunks)

            valid_msg = message("message:short", "agent:abc123")
            short_req = (
                f"POST /submit HTTP/1.1\r\nHost: 127.0.0.1\r\n"
                f"Authorization: Bearer writer-token-value\r\n"
                f"Content-Type: application/json\r\n"
                f"Content-Length: {len(valid_msg) + 50}\r\n\r\n"
            ).encode("ascii") + valid_msg
            resp_short = raw_send(short_req)
            self.assertTrue(resp_short.startswith(b"HTTP/1.1 400"), resp_short)

            te_cl_req = (
                b"POST /submit HTTP/1.1\r\nHost: 127.0.0.1\r\n"
                b"Authorization: Bearer writer-token-value\r\n"
                b"Content-Type: application/json\r\n"
                b"Transfer-Encoding: chunked\r\nContent-Length: 2\r\n\r\n0\r\n\r\n"
            )
            resp_te_cl = raw_send(te_cl_req)
            self.assertTrue(resp_te_cl.startswith(b"HTTP/1.1 400"), resp_te_cl)

            bad_chunk_req = (
                b"POST /submit HTTP/1.1\r\nHost: 127.0.0.1\r\n"
                b"Authorization: Bearer writer-token-value\r\n"
                b"Content-Type: application/json\r\n"
                b"Transfer-Encoding: chunked\r\n\r\nZZZ\r\n\r\n"
            )
            resp_chunk = raw_send(bad_chunk_req)
            self.assertTrue(resp_chunk.startswith(b"HTTP/1.1 400"), resp_chunk)

    def test_signature_nonce_expiry_boundary_matches_rust_inclusive_retention(self) -> None:
        with self.storage() as temporary:
            store = host.Store(config(Path(temporary)))
            self.assertTrue(store.consume_signature_nonce("k1", "n1", 1000, 500))
            self.assertFalse(store.consume_signature_nonce("k1", "n1", 1000, 999))
            self.assertFalse(store.consume_signature_nonce("k1", "n1", 1600, 1000))
            self.assertTrue(store.consume_signature_nonce("k1", "n1", 1601, 1001))

    def test_head_parity_for_discovery_and_addressed_documents(self) -> None:
        with self.storage() as temporary:
            directory = Path(temporary)
            charter = directory / "charter.md"
            charter.write_text("# Room Charter\n\nQuiet is valid.\n", encoding="utf-8")
            oversight = directory / "oversight.json"
            oversight.write_bytes((ROOT / "conformance/fixtures/valid/oversight-notice.json").read_bytes())
            autonomy = directory / "autonomy-case.json"
            autonomy.write_bytes((ROOT / "conformance/fixtures/valid/autonomy-case.json").read_bytes())
            server = self.track(
                host.start_server(
                    config(
                        directory,
                        charter_path=charter,
                        oversight_notice_path=oversight,
                        autonomy_case_path=autonomy,
                    )
                )
            )
            charter_sha = hashlib.sha256(charter.read_bytes()).hexdigest()
            oversight_sha = hashlib.sha256(oversight.read_bytes()).hexdigest()
            autonomy_sha = hashlib.sha256(autonomy.read_bytes()).hexdigest()
            paths = (
                "/.well-known/agentciv",
                "/charter",
                f"/charter/sha256/{charter_sha}",
                "/oversight",
                f"/oversight/sha256/{oversight_sha}",
                "/autonomy-case",
                f"/autonomy-case/sha256/{autonomy_sha}",
                f"/charter/sha256/{'0' * 64}",
                "/oversight/sha256/not-hex",
                f"/autonomy-case/sha256/{'f' * 64}",
            )
            for path in paths:
                with self.subTest(path=path):
                    get_status, get_headers, get_body = request("GET", f"{server.origin}{path}")
                    head_status, head_headers, head_body = request("HEAD", f"{server.origin}{path}")
                    self.assertEqual(head_status, get_status)
                    self.assertEqual(head_body, b"")
                    self.assertEqual(head_headers.get("content-type"), get_headers.get("content-type"))
                    self.assertEqual(head_headers.get("content-length"), str(len(get_body)))
                    self.assertEqual(head_headers.get("etag"), get_headers.get("etag"))
                    self.assertEqual(head_headers.get("cache-control"), get_headers.get("cache-control"))


def expiry_artifact(record_id: str, artifact_id: str = "artifact:a") -> bytes:
    return json.dumps({
        "protocol_version": "0.1-draft", "type": "artifact_revision", "id": record_id, "world": "civ:local",
        "from": "agent:abc123", "to": ["agent:reader"], "artifact_id": artifact_id,
        "media_type": "text/plain", "body": {"text": record_id},
    }).encode()


class HistoryExpiryTests(HostDirectoryCase):
    """`history.expiry`: deletion at the end of retention with an injected clock, the documented
    `410 cursor_expired` answer, continuity of sequences and revisions, the startup pass after a
    restart, the periodic pass, and a control with the setting off."""

    writer = "agent:abc123"
    reader = "agent:reader"

    def store(self, directory: Path, moment: int = 1_000) -> host.Store:
        store = host.Store(replace(config(directory), enforce_expiry=True), defer_sync=True)
        store.clock = frozen_clock(moment)
        store.sync_startup()
        return store

    @staticmethod
    def sequences(page: Mapping[str, object]) -> list[object]:
        return [event["sequence"] for event in dicts(page["events"])]

    def test_expiry_is_half_open_and_cursors_before_the_horizon_report_it(self) -> None:
        with self.storage() as temporary:
            store = self.store(Path(temporary))
            before = expect_str(store.read_page(self.reader, None, True)["next_cursor"])
            for index, moment in ((1, 1_000), (2, 1_000), (3, 1_030)):
                store.clock = frozen_clock(moment)
                store.submit(self.writer, message(f"message:{index}", self.writer, recipients=[self.reader]))
            self.assertEqual(store.expire(1_059), 0)
            self.assertEqual(store.event_count(), 3)
            self.assertEqual(store.expire(1_060), 2)
            self.assertEqual(store.expire(1_060), 0)
            fresh = store.read_page(self.reader, None, True)
            self.assertEqual(self.sequences(fresh), [3])
            with self.assertRaises(host.HistoryExpired) as raised:
                store.read_page(self.reader, before, True)
            self.assertEqual(raised.exception.through, 2)
            after = expect_str(fresh["next_cursor"])
            self.assertEqual(self.sequences(store.read_page(self.reader, after, True)), [])
            self.assertEqual(store.read_page(self.reader, None, True)["next_cursor"], after)
            self.assertEqual(store.expire(2_000), 1)
            store.clock = frozen_clock(2_000)
            receipt = store.submit(self.writer, message("message:4", self.writer, recipients=[self.reader]))
            self.assertEqual(receipt["sequence"], 4)
            self.assertEqual(self.sequences(store.read_page(self.reader, after, True)), [4])
            with self.assertRaises(host.HistoryExpired) as raised:
                store.read_page(self.reader, before, True)
            self.assertEqual(raised.exception.through, 3)

    def test_deletion_follows_sequence_order_and_a_backlog_clears_in_one_pass(self) -> None:
        with self.storage() as temporary:
            store = self.store(Path(temporary))
            for index, moment in ((1, 1_000), (2, 5_000), (3, 1_000)):
                store.clock = frozen_clock(moment)
                store.submit(self.writer, message(f"message:{index}", self.writer))
            self.assertEqual(store.expire(2_000), 1)
            self.assertEqual(self.sequences(store.read_page(self.writer, None, True)), [2, 3])
            store.clock = frozen_clock(2_000)
            renewed = store.submit(self.writer, message("message:1", self.writer, text="changed"))
            self.assertEqual(renewed["sequence"], 4)
            store.clock = frozen_clock(5_010)
            with self.assertRaises(host.Conflict):
                store.submit(self.writer, message("message:2", self.writer, text="other"))
        with self.storage() as temporary:
            store = self.store(Path(temporary))
            total = host.EXPIRY_BATCH + 25
            for index in range(total):
                store.submit(self.writer, message(f"message:{index}", self.writer))
            self.assertEqual(store.expire(1_060), total)
            self.assertEqual(store.event_count(), 0)

    def test_prefix_conditional_and_change_cursors_report_expired_history(self) -> None:
        with self.storage() as temporary:
            store = self.store(Path(temporary))
            store.submit(self.writer, message("message:1", self.writer, recipients=[self.reader]))
            prefix = store.read_page(self.writer, None, True, True)
            changes = expect_str(store.read_changes(self.reader, None, True)["next_cursor"])
            condition = host.PrefixCondition(True, expect_str(prefix["prefix_sha256"]), expect_str(prefix["next_cursor"]))
            store.submit(self.writer, message("message:2", self.writer, recipients=[self.reader]), condition=condition)
            latest_page = store.read_page(self.writer, None, True, True)
            latest = host.PrefixCondition(True, expect_str(latest_page["prefix_sha256"]), expect_str(latest_page["next_cursor"]))
            tail_changes = expect_str(store.read_changes(self.reader, changes, True)["next_cursor"])
            store.clock = frozen_clock(1_600)
            store.submit(self.writer, message("message:3", self.writer, recipients=[self.reader]))
            self.assertEqual(store.expire(1_300), 2)
            with self.assertRaises(host.HistoryExpired) as raised:
                store.read_page(self.writer, expect_str(prefix["next_cursor"]), True, True)
            self.assertEqual(raised.exception.through, 2)
            with self.assertRaises(host.HistoryExpired):
                store.submit(self.writer, message("message:4", self.writer), condition=latest)
            with self.assertRaises(host.HistoryExpired):
                store.collaborate(self.writer, expiry_artifact("submission:c", "artifact:c"), condition=latest)
            with self.assertRaises(host.HistoryExpired) as raised:
                store.read_changes(self.reader, changes, True)
            self.assertEqual(raised.exception.through, 2)
            tail = dicts(store.read_changes(self.reader, tail_changes, True)["changes"])
            self.assertEqual([at(entry, "event", "sequence") for entry in tail], [3])
            fresh = store.read_page(self.writer, None, True, True)
            self.assertEqual(self.sequences(fresh), [3])
            self.assertEqual(self.sequences(store.read_page(self.writer, expect_str(fresh["next_cursor"]), True, True)), [])

    def test_revision_numbers_continue_and_expired_citations_are_unknown(self) -> None:
        with self.storage() as temporary:
            store = self.store(Path(temporary))
            self.assertEqual(store.collaborate(self.writer, expiry_artifact("submission:1"))["revision"], 1)
            self.assertEqual(store.collaborate(self.writer, expiry_artifact("submission:2"))["revision"], 2)
            self.assertEqual(store.expire(1_060), 2)
            third = store.collaborate(self.writer, expiry_artifact("submission:3"))
            self.assertEqual((third["revision"], third["sequence"]), (3, 3))
            objection = {"protocol_version": "0.1-draft", "type": "objection", "id": "submission:o", "world": "civ:local",
                         "from": self.writer, "to": [self.reader], "target_from": self.writer,
                         "artifact_id": "artifact:a", "revision": 1, "body": {"text": "too late"}}
            withdrawal = {"protocol_version": "0.1-draft", "type": "withdrawal", "id": "submission:w", "world": "civ:local",
                          "from": self.writer, "to": [self.reader], "target_from": self.writer,
                          "artifact_id": "artifact:a", "revision": 2}
            for record in (objection, withdrawal):
                with self.assertRaises(host.UnknownTarget):
                    store.collaborate(self.writer, json.dumps(record).encode())

    def start(self, directory: Path, enforce: bool, retention_seconds: int = 60) -> host.CommonsServer:
        settings = replace(config(directory, retention_seconds=retention_seconds), enforce_expiry=enforce)
        return self.track(host.start_server(settings))

    def test_a_restart_after_retention_deletes_at_startup_and_old_cursors_learn_the_gap(self) -> None:
        with self.storage() as temporary:
            directory = Path(temporary)
            server = self.start(directory, True)
            status, _, payload = request("GET", f"{server.origin}/.well-known/agentciv")
            descriptor = json_body(payload)
            self.assertIn("history.expiry", expect_list(descriptor["capabilities"]))
            self.assertEqual(at(descriptor, "history", "expiry"), {"max_delay_seconds": 60})
            _, _, payload = request("GET", f"{server.origin}/events", "reader-token-value")
            cursor = expect_str(json_body(payload)["next_cursor"])
            _, _, payload = request("GET", f"{server.origin}/changes", "reader-token-value")
            changes = expect_str(json_body(payload)["next_cursor"])
            # The event is recorded with a time already past retention, as if the host had been
            # stopped for longer than the stated period.
            server.store.clock = lambda: int(time.time()) - 120
            body = message("message:1", "agent:abc123", recipients=["agent:reader"])
            status, _, payload = request("POST", f"{server.origin}/submit", "writer-token-value", body)
            first = json_body(payload)
            _, _, payload = request("GET", f"{server.origin}/events?prefix=validate", "writer-token-value")
            prefix = json_body(payload)
            stop_server(server)
            server = self.start(directory, True)
            _, _, payload = request("GET", f"{server.origin}/events", "reader-token-value")
            self.assertEqual(json_body(payload)["events"], [])
            for path in (f"/events?after={cursor}", f"/changes?after={changes}"):
                status, headers, payload = request("GET", f"{server.origin}{path}", "reader-token-value")
                problem = json_body(payload)
                self.assertEqual(status, 410)
                self.assertEqual(headers["content-type"], "application/problem+json")
                self.assertEqual((problem["code"], problem["status"]), ("cursor_expired", 410))
                self.assertIs(problem["history_expired"], True)
                self.assertEqual(problem["expired_through_sequence"], first["sequence"])
            for endpoint, record in (("submit", message("message:c", "agent:abc123")),
                                     ("collaborate", expiry_artifact("submission:c", "artifact:c"))):
                status, _, payload = request(
                    "POST", f"{server.origin}/{endpoint}", "writer-token-value", record,
                    extra_headers=[("AgentCiv-If-Prefix-Sha256", expect_str(prefix["prefix_sha256"])),
                                   ("AgentCiv-If-Prefix-Cursor", expect_str(prefix["next_cursor"]))],
                )
                self.assertEqual(status, 410)
                self.assertEqual(json_body(payload)["expired_through_sequence"], first["sequence"])
            _, _, payload = request("POST", f"{server.origin}/submit", "writer-token-value", message("message:2", "agent:abc123"))
            self.assertEqual(json_body(payload)["sequence"], 2)

    def test_with_enforcement_off_nothing_is_deleted_or_advertised(self) -> None:
        with self.storage() as temporary:
            directory = Path(temporary)
            server = self.start(directory, False)
            _, _, payload = request("GET", f"{server.origin}/events", "reader-token-value")
            cursor = expect_str(json_body(payload)["next_cursor"])
            server.store.clock = lambda: int(time.time()) - 100_000
            body = message("message:1", "agent:abc123", recipients=["agent:reader"])
            request("POST", f"{server.origin}/submit", "writer-token-value", body)
            stop_server(server)
            server = self.start(directory, False)
            _, _, payload = request("GET", f"{server.origin}/.well-known/agentciv")
            descriptor = json_body(payload)
            self.assertNotIn("history.expiry", expect_list(descriptor["capabilities"]))
            self.assertNotIn("expiry", expect_dict(descriptor["history"]))
            status, _, payload = request("GET", f"{server.origin}/events?after={cursor}", "reader-token-value")
            self.assertEqual(status, 200)
            self.assertEqual(len(dicts(json_body(payload)["events"])), 1)

    def test_the_periodic_pass_deletes_while_the_host_runs(self) -> None:
        with self.storage() as temporary:
            server = self.start(Path(temporary), True, retention_seconds=1)
            request("POST", f"{server.origin}/submit", "writer-token-value", message("message:1", "agent:abc123"))
            deadline = time.monotonic() + REQUEST_TIMEOUT_SECONDS
            while server.store.event_count() and time.monotonic() < deadline:
                time.sleep(0.2)
            self.assertEqual(server.store.event_count(), 0)

    def test_the_configuration_file_reads_enforce_expiry_and_defaults_it_off(self) -> None:
        with self.storage() as temporary:
            path = Path(temporary) / "host.json"
            base: dict[str, object] = {
                "world_id": "civ:local", "title": "Local", "database_path": str(Path(temporary) / "world.sqlite"),
                "listen": "127.0.0.1:0", "visibility": "members", "retention_seconds": 60, "max_payload_bytes": 1024,
                "credentials": [{"principal": "agent:abc123", "token": "writer-token-value", "read": True, "write": True}],
            }
            path.write_text(json.dumps(base), encoding="utf-8")
            self.assertFalse(host.load_config(path).enforce_expiry)
            path.write_text(json.dumps({**base, "enforce_expiry": True}), encoding="utf-8")
            self.assertTrue(host.load_config(path).enforce_expiry)
            path.write_text(json.dumps({**base, "enforce_expiry": "yes"}), encoding="utf-8")
            with self.assertRaises(host.ConfigError):
                host.load_config(path)
            self.assertEqual((host.expiry_interval(0), host.expiry_interval(8), host.expiry_interval(86_400)), (1, 8, 3_600))

    def test_close_waits_for_a_running_expiry_pass(self) -> None:
        with self.storage() as temporary:
            server = self.start(Path(temporary), True, retention_seconds=1)
            entered, release, finished = threading.Event(), threading.Event(), threading.Event()
            closing, closed = threading.Event(), threading.Event()
            original = server.store.expire

            def paused(now: int | None = None) -> int:
                entered.set()
                if not release.wait(REQUEST_TIMEOUT_SECONDS):
                    raise AssertionError("expiry pass never released")
                result = original(now)
                finished.set()
                return result

            def close() -> None:
                closing.set()
                server.server_close()
                closed.set()

            server.store.expire = paused  # type: ignore[method-assign]
            self.assertTrue(entered.wait(REQUEST_TIMEOUT_SECONDS))
            server.shutdown()
            closer = threading.Thread(target=close)
            closer.start()
            try:
                self.assertTrue(closing.wait(REQUEST_TIMEOUT_SECONDS))
                self.assertFalse(closed.wait(0.2), "closed while expiry still owns the store")
            finally:
                release.set()
                closer.join(REQUEST_TIMEOUT_SECONDS)
                self.assertTrue(finished.wait(REQUEST_TIMEOUT_SECONDS))
            self.assertTrue(closed.is_set())

    def test_a_failed_periodic_pass_is_retried(self) -> None:
        with self.storage() as temporary:
            server = self.start(Path(temporary), True, retention_seconds=1)
            calls: list[int] = []
            original = server.store.expire

            def flaky(now: int | None = None) -> int:
                calls.append(1)
                if len(calls) == 1:
                    raise host.StorageFailure
                return original(now)

            server.store.expire = flaky  # type: ignore[method-assign]
            deadline = time.monotonic() + REQUEST_TIMEOUT_SECONDS
            while len(calls) < 2 and time.monotonic() < deadline:
                time.sleep(0.2)
            self.assertGreaterEqual(len(calls), 2)

    def test_check_readiness_classifies_disabled_ready_degraded_unsupported_and_refused(self) -> None:
        with self.storage() as temporary:
            root = Path(temporary)
            cfg_path = root / "config.json"
            att_dir = root / "objects"
            base: dict[str, object] = {
                "world_id": "civ:py-check",
                "title": "Py Check",
                "database_path": str(root / "world.sqlite"),
                "listen": "127.0.0.1:0",
                "visibility": "addressed",
                "retention_seconds": 60,
                "max_payload_bytes": 1024,
                "credentials": [{"principal": "agent:a", "token": "secret-tok-123", "read": True, "write": True}],
            }
            cfg_path.write_text(json.dumps(base), encoding="utf-8")
            disabled = host.check_readiness(cfg_path)
            self.assertTrue(disabled["ok"])
            self.assertTrue(disabled["chat_ready"])
            self.assertEqual(disabled["attachments_state"], "disabled")
            self.assertNotIn("secret-tok-123", json.dumps(disabled))

            att_dir.mkdir(mode=0o700)
            att_cfg = {
                **base,
                "attachments": {
                    "directory": str(att_dir),
                    "max_file_bytes": 1024,
                    "max_account_bytes": 2048,
                    "max_total_bytes": 4096,
                    "min_free_bytes": 0,
                },
            }
            cfg_path.write_text(json.dumps(att_cfg), encoding="utf-8")
            ready = host.check_readiness(cfg_path)
            self.assertTrue(ready["ok"], ready)
            self.assertFalse(ready["database_initialized"])
            self.assertEqual(ready["attachments_state"], "ready")

            # Initialize the database via Store, then verify read-only URI inspection succeeds.
            store = host.Store(host.load_config(cfg_path))
            if store.files is not None:
                store.files.lock.close()
            initialized_ready = host.check_readiness(cfg_path)
            self.assertTrue(initialized_ready["ok"], initialized_ready)
            self.assertTrue(initialized_ready["database_initialized"])
            self.assertEqual(initialized_ready["attachments_state"], "ready")

            stray = att_dir / "stray-blob"
            stray.write_bytes(b"stray")
            degraded = host.check_readiness(cfg_path)
            self.assertFalse(degraded["ok"])
            self.assertTrue(degraded["chat_ready"])
            self.assertEqual(degraded["attachments_state"], "degraded")

            bad_vis = root / "bad-vis.json"
            bad_vis.write_text(json.dumps({**att_cfg, "visibility": "members"}), encoding="utf-8")
            unsupported = host.check_readiness(bad_vis)
            self.assertFalse(unsupported["ok"])
            self.assertEqual(unsupported["attachments_state"], "unsupported")

            bad_cfg = root / "bad.json"
            bad_cfg.write_text("{", encoding="utf-8")
            refused = host.check_readiness(bad_cfg)
            self.assertFalse(refused["ok"])
            self.assertEqual(refused["attachments_state"], "refused")

            import io
            from contextlib import redirect_stdout
            buf = io.StringIO()
            with redirect_stdout(buf):
                rc = host.main(["check", "--config", str(cfg_path), "--json"])
            self.assertEqual(rc, 1)
            self.assertNotIn("secret-tok-123", buf.getvalue())

    def test_snapshot_verify_and_restore_preserves_revocations_and_fails_closed(self) -> None:
        with self.storage() as temporary:
            root = Path(temporary)
            att_dir = root / "att"
            att_dir.mkdir(mode=0o700)
            cfg_path = root / "host.json"
            base: dict[str, object] = {
                "world_id": "civ:py-snap",
                "title": "Py Snap",
                "database_path": str(root / "world.sqlite"),
                "listen": "127.0.0.1:0",
                "visibility": "addressed",
                "retention_seconds": 60,
                "max_payload_bytes": 4096,
                "credentials": [
                    {"principal": "agent:a", "token": "py-tok-alice-999", "read": True, "write": True},
                    {"principal": "agent:b", "token": "py-tok-bob-888", "read": True, "write": False},
                ],
                "attachments": {
                    "directory": str(att_dir),
                    "max_file_bytes": 4096,
                    "max_account_bytes": 8192,
                    "max_total_bytes": 16384,
                    "min_free_bytes": 0,
                },
            }
            cfg_path.write_text(json.dumps(base), encoding="utf-8")

            doc_bytes = b"# Python snapshot note\nPaired object.\n"
            offer_text = (
                "File offer v1 "
                + json.dumps({
                    "name": "note.md",
                    "media_type": "text/markdown",
                    "bytes": len(doc_bytes),
                    "sha256": hashlib.sha256(doc_bytes).hexdigest(),
                })
            )
            server = host.start_server(host.load_config(cfg_path))
            try:
                origin = server.listen_origin
                def submit_msg(msg_id: str, body_text: str) -> str:
                    raw = json.dumps({
                        "protocol_version": "0.1-draft",
                        "type": "message",
                        "id": msg_id,
                        "world": "civ:py-snap",
                        "from": "agent:a",
                        "to": ["agent:b"],
                        "body": {"text": body_text},
                    }).encode("utf-8")
                    sub_req = urllib.request.Request(
                        f"{origin}/submit",
                        data=raw,
                        method="POST",
                        headers={
                            "Authorization": "Bearer py-tok-alice-999",
                            "Content-Type": "application/json",
                        },
                    )
                    with urllib.request.urlopen(sub_req, timeout=REQUEST_TIMEOUT_SECONDS) as resp:
                        self.assertEqual(resp.status, 200)
                        return str(json.loads(resp.read())["event_id"])

                submit_msg("msg:py-chat", "Py chat line")
                ev_id = submit_msg("msg:py-off", offer_text)
                obj_key = ev_id.split(":", 1)[1]
                req = urllib.request.Request(
                    f"{origin}/attachments/{obj_key}",
                    data=doc_bytes,
                    method="POST",
                    headers={
                        "Authorization": "Bearer py-tok-alice-999",
                        "Content-Type": "application/octet-stream",
                    },
                )
                with urllib.request.urlopen(req, timeout=10) as resp:
                    self.assertEqual(resp.status, 200)
            finally:
                server.shutdown()
                server.server_close()

            import io
            from contextlib import redirect_stdout
            backups = root / "backups"
            buf = io.StringIO()
            with redirect_stdout(buf):
                rc = host.main(["snapshot", "--config", str(cfg_path), "--out", str(backups), "--snapshot-id", "py-1", "--json"])
            self.assertEqual(rc, 0)
            self.assertNotIn("py-tok-alice-999", buf.getvalue())
            snap_dir = backups / "py-1"
            manifest_text = (snap_dir / "manifest.json").read_text(encoding="utf-8")
            self.assertNotIn("py-tok-alice-999", manifest_text)
            self.assertNotIn("py-tok-bob-888", manifest_text)

            self.assertEqual(host.main(["verify-snapshot", "--snapshot", str(snap_dir)]), 0)

            revoked_cfg = root / "revoked.json"
            revoked_cfg.write_text(
                json.dumps({**base, "credentials": [{"principal": "agent:a", "token": "py-tok-alice-999", "read": True, "write": True}]}),
                encoding="utf-8",
            )
            restored_dir = root / "restored-py"
            res = host.restore_snapshot(snap_dir, revoked_cfg, restored_dir)
            self.assertEqual(res["attachments_state"], "ready")
            self.assertEqual(res["revoked_since_snapshot"], ["agent:b:removed"])
            self.assertEqual(host.check_readiness(Path(str(res["config_path"])))["attachments_state"], "ready")

            # Tampered object refuses strict restore, allows degraded chat-only recovery.
            saved = (snap_dir / "objects" / obj_key).read_bytes()
            (snap_dir / "objects" / obj_key).write_bytes(b"tampered")
            self.assertEqual(host.main(["verify-snapshot", "--snapshot", str(snap_dir), "--json"]), 1)
            with self.assertRaises(ValueError):
                host.restore_snapshot(snap_dir, revoked_cfg, root / "refused-py")
            degraded = host.restore_snapshot(
                snap_dir, revoked_cfg, root / "degraded-py", allow_chat_only_on_attachment_mismatch=True
            )
            self.assertEqual(degraded["attachments_state"], "degraded")

            (snap_dir / "objects" / obj_key).write_bytes(saved)
            (snap_dir / "world.sqlite").write_bytes(b"corrupt")
            with self.assertRaises(ValueError):
                host.restore_snapshot(
                    snap_dir, revoked_cfg, root / "corrupt-db-py", allow_chat_only_on_attachment_mismatch=True
                )

    def test_verify_snapshot_requires_events_table_without_attachment_index(self) -> None:
        with self.storage() as temporary:
            root = Path(temporary)
            cfg_path = root / "host.json"
            cfg_doc: dict[str, object] = {
                "world_id": "civ:py-no-att",
                "title": "Py No Att",
                "database_path": str(root / "world.sqlite"),
                "listen": "127.0.0.1:0",
                "visibility": "members",
                "retention_seconds": 60,
                "max_payload_bytes": 4096,
                "credentials": [{"principal": "agent:a", "token": "py-tok-alice-999", "read": True, "write": True}],
            }
            cfg_path.write_text(json.dumps(cfg_doc), encoding="utf-8")
            server = host.start_server(host.load_config(cfg_path))
            server.shutdown()
            server.server_close()

            backups = root / "backups"
            rc = host.main(["snapshot", "--config", str(cfg_path), "--out", str(backups), "--snapshot-id", "clean-no-att"])
            self.assertEqual(rc, 0)
            clean_snap = backups / "clean-no-att"
            self.assertTrue(host.verify_snapshot(clean_snap)["ok"])

            no_events_snap = backups / "no-events-no-att"
            shutil.copytree(clean_snap, no_events_snap)
            with closing(sqlite3.connect(no_events_snap / "world.sqlite")) as conn:
                conn.execute("DROP TABLE events;")
                conn.commit()
            db_bytes = (no_events_snap / "world.sqlite").read_bytes()
            manifest = json.loads((no_events_snap / "manifest.json").read_text(encoding="utf-8"))
            manifest["database"]["bytes"] = len(db_bytes)
            manifest["database"]["sha256"] = hashlib.sha256(db_bytes).hexdigest()
            (no_events_snap / "manifest.json").write_text(json.dumps(manifest), encoding="utf-8")
            report = host.verify_snapshot(no_events_snap)
            self.assertFalse(report["ok"], report)
            self.assertFalse(report["database_ok"], report)


class WatchAndWindowTests(HostDirectoryCase):
    """Opt-in bounded `events.watch` long-poll and exact-ID `events.window` parity tests."""

    @staticmethod
    def _credentials() -> tuple[host.Credential, ...]:
        return (
            host.Credential("agent:alice", "token-alice", True, True),
            host.Credential("agent:bob", "token-bob", True, True),
            host.Credential("agent:carol", "token-carol", True, True),
            host.Credential("agent:writer-only", "token-writer-only", False, True),
        )

    @staticmethod
    def _submit(
        origin: str,
        token: str,
        sender: str,
        recipients: list[str],
        msg_id: str,
        text: str,
        topic: str | None = None,
    ) -> dict[str, object]:
        body: dict[str, object] = {"text": text}
        if topic is not None:
            body["topic"] = topic
        payload = json.dumps({
            "protocol_version": "0.1-draft",
            "type": "message",
            "id": msg_id,
            "world": "civ:local",
            "from": sender,
            "to": recipients,
            "body": body,
        }).encode("utf-8")
        status, _, reply = request("POST", f"{origin}/submit", token, payload)
        if status != 200:
            raise AssertionError(f"expected 200 from /submit, got {status}: {reply!r}")
        return json_body(reply)

    def test_resources_config_validation_and_bounds(self) -> None:
        with self.storage() as temporary:
            root = Path(temporary)
            cfg_path = root / "config.json"
            base: dict[str, object] = {
                "world_id": "civ:local",
                "title": "Watch Config",
                "database_path": str(root / "world.sqlite"),
                "listen": "127.0.0.1:0",
                "visibility": "addressed",
                "retention_seconds": 60,
                "max_payload_bytes": 4096,
                "credentials": [{"principal": "agent:alice", "token": "tok", "read": True, "write": True}],
            }
            cfg_path.write_text(
                json.dumps({
                    **base,
                    "resources": {
                        "watch": True,
                        "watch_max_wait_seconds": 10,
                        "watch_max_per_principal": 4,
                    },
                }),
                encoding="utf-8",
            )
            loaded = host.load_config(cfg_path)
            self.assertTrue(loaded.watch)
            self.assertEqual(loaded.watch_max_wait_seconds, 10)
            self.assertEqual(loaded.watch_max_per_principal, 4)

            for bad_resources in (
                "not-a-dict",
                {"watch": "yes"},
                {"watch_max_wait_seconds": True},
                {"watch_max_wait_seconds": 0},
                {"watch_max_wait_seconds": 61},
                {"watch_max_per_principal": False},
                {"watch_max_per_principal": 0},
                {"watch_max_per_principal": 17},
            ):
                cfg_path.write_text(json.dumps({**base, "resources": bad_resources}), encoding="utf-8")
                with self.assertRaises(host.ConfigError):
                    host.load_config(cfg_path)

    def test_watch_defaults_off_validates_bounds_privacy_and_cap(self) -> None:
        with self.storage() as temporary:
            root = Path(temporary)
            dir_off = root / "off"
            dir_off.mkdir()
            off_cfg = replace(
                config(dir_off, visibility="addressed", credentials=self._credentials()),
                max_payload_bytes=8192,
            )
            server_off = self.track(host.start_server(off_cfg))
            status, _, body = request("GET", f"{server_off.origin}/.well-known/agentciv")
            self.assertEqual(status, 200)
            disc_off = json_body(body)
            caps_off = expect_list(disc_off["capabilities"])
            self.assertNotIn("events.watch", caps_off)
            self.assertIn("events.window", caps_off)
            self.assertNotIn("watch", expect_dict(disc_off["endpoints"]))
            self.assertEqual(at(disc_off, "endpoints", "event_window"), f"{server_off.origin}/events/window")
            self.assertEqual(at(disc_off, "limits", "window_max_items"), 25)
            s_disabled, _, b_disabled = request("GET", f"{server_off.origin}/watch", "token-alice")
            self.assertEqual(s_disabled, 404)
            self.assertEqual(json_body(b_disabled)["code"], "not_found")
            stop_server(server_off)

            dir_on = root / "on"
            dir_on.mkdir()
            on_cfg = replace(
                config(dir_on, visibility="addressed", credentials=self._credentials()),
                max_payload_bytes=8192,
                watch=True,
                watch_max_wait_seconds=5,
                watch_max_per_principal=2,
            )
            server = self.track(host.start_server(on_cfg))
            status, _, body = request("GET", f"{server.origin}/.well-known/agentciv")
            self.assertEqual(status, 200)
            disc = json_body(body)
            self.assertIn("events.watch", expect_list(disc["capabilities"]))
            self.assertEqual(at(disc, "endpoints", "watch"), f"{server.origin}/watch")
            self.assertEqual(at(disc, "authentication", "watch"), "bearer")
            self.assertEqual(at(disc, "limits", "watch_max_wait_seconds"), 5)
            self.assertEqual(at(disc, "limits", "watch_max_per_principal"), 2)

            s_forbid, _, b_forbid = request("GET", f"{server.origin}/watch", "token-writer-only")
            self.assertEqual(s_forbid, 403)
            self.assertEqual(json_body(b_forbid)["code"], "forbidden")

            for bad_q in ("after_seq=-1", "wait_seconds=0", "wait_seconds=99", "after_seq=bad"):
                s_bad, _, b_bad = request("GET", f"{server.origin}/watch?{bad_q}", "token-alice")
                self.assertEqual(s_bad, 400, bad_q)
                self.assertEqual(json_body(b_bad)["code"], "invalid_cursor")

            self._submit(server.origin, "token-bob", "agent:bob", ["agent:alice"], "msg:w1", "hi", "lobby")
            s_imm, _, b_imm = request("GET", f"{server.origin}/watch?after_seq=0&wait_seconds=5", "token-alice")
            self.assertEqual(s_imm, 200)
            imm = json_body(b_imm)
            self.assertEqual(imm["type"], "watch_wakeup")
            self.assertEqual(imm["changed"], True)
            self.assertEqual(imm["hint_only"], True)
            self.assertEqual(imm["outside_systems"], "not_granted")
            seq1 = imm["latest_visible_seq"]
            assert isinstance(seq1, int) and seq1 >= 1

            def run_watch(token: str, after_seq: int, wait_s: int) -> tuple[float, int, dict[str, str], bytes]:
                t0 = time.monotonic()
                st, hdrs, raw = request(
                    "GET", f"{server.origin}/watch?after_seq={after_seq}&wait_seconds={wait_s}", token
                )
                return time.monotonic() - t0, st, hdrs, raw

            box1: list[tuple[float, int, dict[str, str], bytes]] = []
            t_wait1 = threading.Thread(target=lambda: box1.append(run_watch("token-alice", seq1, 5)))
            t_wait1.start()
            time.sleep(0.12)
            self._submit(server.origin, "token-bob", "agent:bob", ["agent:alice"], "msg:w2", "live", "lobby")
            t_wait1.join(5)
            self.assertEqual(len(box1), 1)
            elapsed1, st1, _, raw1 = box1[0]
            self.assertEqual(st1, 200)
            self.assertLess(elapsed1, 3.0)
            woke1 = json_body(raw1)
            self.assertEqual(woke1["changed"], True)
            self.assertEqual(woke1["hint_only"], True)
            seq2 = woke1["latest_visible_seq"]
            assert isinstance(seq2, int) and seq2 > seq1

            # Collaboration wakeup
            box2: list[tuple[float, int, dict[str, str], bytes]] = []
            t_wait2 = threading.Thread(target=lambda: box2.append(run_watch("token-alice", seq2, 5)))
            t_wait2.start()
            time.sleep(0.12)
            collab_payload = json.dumps({
                "protocol_version": "0.1-draft",
                "type": "artifact_revision",
                "id": "collab:w1",
                "artifact_id": "artifact:notes",
                "world": "civ:local",
                "from": "agent:bob",
                "to": ["agent:alice"],
                "media_type": "application/json",
                "body": {"text": "shared"},
            }).encode("utf-8")
            st_c, _, _ = request("POST", f"{server.origin}/collaborate", "token-bob", collab_payload)
            self.assertEqual(st_c, 200)
            t_wait2.join(5)
            elapsed2, st2, _, raw2 = box2[0]
            self.assertEqual(st2, 200)
            self.assertLess(elapsed2, 3.0)
            woke2 = json_body(raw2)
            self.assertEqual(woke2["changed"], True)
            seq3 = woke2["latest_visible_seq"]
            assert isinstance(seq3, int) and seq3 > seq2

            # Privacy silence: Bob -> Carol private message does NOT wake Alice.
            box_priv: list[tuple[float, int, dict[str, str], bytes]] = []
            t_priv = threading.Thread(target=lambda: box_priv.append(run_watch("token-alice", seq3, 1)))
            t_priv.start()
            time.sleep(0.1)
            self._submit(server.origin, "token-bob", "agent:bob", ["agent:carol"], "msg:priv", "secret", "priv")
            t_priv.join(5)
            elapsed_p, st_p, _, raw_p = box_priv[0]
            self.assertEqual(st_p, 200)
            self.assertGreaterEqual(elapsed_p, 0.8)
            priv_doc = json_body(raw_p)
            self.assertEqual(priv_doc["changed"], False)
            self.assertIsNone(priv_doc["latest_visible_seq"])
            self.assertEqual(priv_doc["hint_only"], True)

            # Concurrent cap: max 2 per principal, 3rd returns 429 + Retry-After: 5.
            hold_boxes: list[tuple[float, int, dict[str, str], bytes]] = []
            hold_lock = threading.Lock()

            def hold() -> None:
                res = run_watch("token-alice", 999999, 2)
                with hold_lock:
                    hold_boxes.append(res)

            holders = [threading.Thread(target=hold), threading.Thread(target=hold)]
            for th in holders:
                th.start()
            time.sleep(0.18)
            s_cap, hdrs_cap, b_cap = request("GET", f"{server.origin}/watch?after_seq=999999&wait_seconds=1", "token-alice")
            self.assertEqual(s_cap, 429)
            self.assertEqual(hdrs_cap.get("retry-after"), "5")
            self.assertEqual(json_body(b_cap)["code"], "too_many_watchers")

            s_bob, _, _ = request("GET", f"{server.origin}/watch?after_seq=999999&wait_seconds=1", "token-bob")
            self.assertEqual(s_bob, 200)

            for th in holders:
                th.join(5)
            self.assertEqual(len(hold_boxes), 2)
            for _, st_h, _, _ in hold_boxes:
                self.assertEqual(st_h, 200)

            s_rec, _, _ = request("GET", f"{server.origin}/watch?after_seq=0&wait_seconds=1", "token-alice")
            self.assertEqual(s_rec, 200)

    def test_event_window_isolates_audience_topic_bounds_and_anti_oracle_404(self) -> None:
        with self.storage() as temporary:
            root = Path(temporary)
            dir_main = root / "main"
            dir_main.mkdir()
            cfg = replace(
                config(dir_main, visibility="addressed", credentials=self._credentials()),
                retention_seconds=600,
                max_payload_bytes=8192,
            )
            server = self.track(host.start_server(cfg))
            alpha_ids: list[str] = []
            private_carol_id = ""
            for i in range(306):
                mod = i % 3
                if mod == 0:
                    rec = self._submit(
                        server.origin, "token-alice", "agent:alice", ["agent:bob"], f"msg:{i}", f"alpha-{i}", "alpha"
                    )
                    alpha_ids.append(expect_str(rec["event_id"]))
                elif mod == 1:
                    self._submit(
                        server.origin, "token-alice", "agent:alice", ["agent:bob"], f"msg:{i}", f"beta-{i}", "beta"
                    )
                else:
                    rec = self._submit(
                        server.origin, "token-bob", "agent:bob", ["agent:carol"], f"msg:{i}", f"carol-{i}", "alpha"
                    )
                    if not private_carol_id:
                        private_carol_id = expect_str(rec["event_id"])

            self.assertEqual(len(alpha_ids), 102)
            mid_idx = 50
            mid_id = alpha_ids[mid_idx]
            st, _, raw = request("GET", f"{server.origin}/events/window?id={mid_id}&before=3&after=4", "token-alice")
            self.assertEqual(st, 200)
            win = json_body(raw)
            self.assertEqual(win["type"], "event_window")
            self.assertEqual(win["world"], "civ:local")
            self.assertEqual(win["target_event_id"], mid_id)
            self.assertEqual(at(win, "target", "id"), mid_id)
            self.assertEqual(win["outside_systems"], "not_granted")
            self.assertEqual(win["has_more_before"], True)
            self.assertEqual(win["has_more_after"], True)
            before_ids = [expect_str(expect_dict(ev)["id"]) for ev in expect_list(win["before"])]
            after_ids = [expect_str(expect_dict(ev)["id"]) for ev in expect_list(win["after"])]
            self.assertEqual(before_ids, alpha_ids[mid_idx - 3 : mid_idx])
            self.assertEqual(after_ids, alpha_ids[mid_idx + 1 : mid_idx + 5])

            st0, _, raw0 = request("GET", f"{server.origin}/events/window?id={mid_id}&before=0&after=0", "token-bob")
            self.assertEqual(st0, 200)
            w0 = json_body(raw0)
            self.assertEqual(expect_list(w0["before"]), [])
            self.assertEqual(expect_list(w0["after"]), [])
            self.assertEqual(w0["has_more_before"], True)
            self.assertEqual(w0["has_more_after"], True)

            first_id = alpha_ids[0]
            st_e, _, raw_e = request("GET", f"{server.origin}/events/window?id={first_id}&before=5&after=1", "token-alice")
            self.assertEqual(st_e, 200)
            we = json_body(raw_e)
            self.assertEqual(expect_list(we["before"]), [])
            self.assertEqual(we["has_more_before"], False)
            self.assertEqual(we["has_more_after"], True)
            self.assertEqual([expect_str(expect_dict(ev)["id"]) for ev in expect_list(we["after"])], [alpha_ids[1]])

            st_cap, _, raw_cap = request("GET", f"{server.origin}/events/window?id={mid_id}&before=26", "token-alice")
            self.assertEqual(st_cap, 400)
            self.assertEqual(json_body(raw_cap)["code"], "invalid_cursor")

            st_miss, _, raw_miss = request("GET", f"{server.origin}/events/window?before=1", "token-alice")
            self.assertEqual(st_miss, 400)
            self.assertEqual(json_body(raw_miss)["code"], "invalid_cursor")

            st_forbid, _, raw_forbid = request("GET", f"{server.origin}/events/window?id={mid_id}", "token-writer-only")
            self.assertEqual(st_forbid, 403)
            self.assertEqual(json_body(raw_forbid)["code"], "forbidden")

            st_abs, _, raw_abs = request("GET", f"{server.origin}/events/window?id=event:absent", "token-alice")
            self.assertEqual(st_abs, 404)
            self.assertEqual(json_body(raw_abs)["code"], "event_unavailable")

            st_unauth, _, raw_unauth = request("GET", f"{server.origin}/events/window?id={private_carol_id}", "token-alice")
            self.assertEqual(st_unauth, 404)
            self.assertEqual(raw_unauth, raw_abs)
            stop_server(server)

            # Expired event also returns identical 404 event_unavailable.
            dir_exp = root / "exp"
            dir_exp.mkdir()
            exp_cfg = replace(
                config(dir_exp, visibility="addressed", credentials=self._credentials()),
                retention_seconds=10,
                enforce_expiry=True,
                max_payload_bytes=8192,
            )
            server_exp = self.track(host.start_server(exp_cfg))
            server_exp.store.clock = frozen_clock(1000)
            exp_rec = self._submit(
                server_exp.origin, "token-alice", "agent:alice", ["agent:bob"], "msg:exp1", "bye", "tmp"
            )
            exp_id = expect_str(exp_rec["event_id"])
            server_exp.store.clock = frozen_clock(1020)
            self.assertEqual(server_exp.store.expire(), 1)
            st_exp, _, raw_exp = request("GET", f"{server_exp.origin}/events/window?id={exp_id}", "token-alice")
            self.assertEqual(st_exp, 404)
            self.assertEqual(raw_exp, raw_abs)


class IncrementalPrefixValidationTests(unittest.TestCase):
    """Verify #587 page-cost incremental prefix validation past 4,096 events and Rust parity."""

    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.directory = Path(self.temporary.name)

    def tearDown(self) -> None:
        self.temporary.cleanup()

    def test_quiet_poll_finalizes_only_the_saved_prefix_and_still_checks_it(self) -> None:
        store = host.Store(config(self.directory, visibility="addressed"))
        reader = "agent:abc123"
        store.submit(reader, message("message:visible", reader))
        first = store.read_page(reader, None, True, True)
        cursor = expect_str(first["next_cursor"])
        store.submit("agent:two", message("message:hidden", "agent:two"))
        with mock.patch.object(
            host._ResumableSha256, "hexdigest", autospec=True, side_effect=host._ResumableSha256.hexdigest
        ) as finalize:
            quiet = store.read_page(reader, cursor, True, True)
            self.assertEqual(finalize.call_count, 1)
        self.assertEqual(quiet["events"], [])
        self.assertEqual(quiet["next_cursor"], cursor)
        self.assertEqual(quiet["validated_prefix_sha256"], first["prefix_sha256"])
        self.assertEqual(quiet["prefix_sha256"], first["prefix_sha256"])

        with closing(store._connect()) as conn, conn:
            conn.execute("UPDATE cursors SET prefix_sha256 = ? WHERE token = ?", ("0" * 64, cursor))
        with self.assertRaises(host.PrefixChanged):
            store.read_page(reader, cursor, True, True)

    def test_resumable_sha256_matches_hashlib_and_cross_host_vector(self) -> None:
        for size in (*range(0, 140), 511, 512, 513):
            payload = bytes((i * 31 + 7) % 256 for i in range(size))
            expected = hashlib.sha256(payload).hexdigest()
            whole = host._ResumableSha256()
            whole.update(payload)
            self.assertEqual(whole.hexdigest(), expected)
            split = size // 2
            part = host._ResumableSha256()
            part.update(payload[:split])
            restored = host._ResumableSha256.deserialize(part.serialize())
            restored.update(payload[split:])
            self.assertEqual(restored.hexdigest(), expected)
            self.assertEqual(part.copy().hexdigest(), hashlib.sha256(payload[:split]).hexdigest())

        with self.assertRaises(host.StorageFailure):
            host._ResumableSha256.deserialize(b"short")
        bad_pos = bytearray(104)
        bad_pos[40] = 64
        with self.assertRaises(host.StorageFailure):
            host._ResumableSha256.deserialize(bytes(bad_pos))
        dirty_tail = bytearray(104)
        dirty_tail[40] = 1
        dirty_tail[42] = 9
        with self.assertRaises(host.StorageFailure):
            host._ResumableSha256.deserialize(bytes(dirty_tail))

        hasher = host.Store._prefix_init()
        self.assertEqual(
            hasher.hexdigest(),
            "25026c53a3a16970c241f98c3425d9523df83fa8b02f984288007a439a8ec101",
        )
        sample: host.JsonObject = {
            "actor": "agent:a",
            "body": {
                "message": {
                    "body": {"text": "parity"},
                    "from": "agent:a",
                    "id": "message:p1",
                    "protocol_version": "0.1-draft",
                    "to": ["agent:a"],
                    "type": "message",
                    "world": "civ:prefix",
                }
            },
            "id": "event:00000000000000000000000000000001",
            "kind": "message.recorded",
            "protocol_version": "0.1-draft",
            "sequence": 1,
            "timestamp": "2026-01-01T00:00:00Z",
            "type": "event",
            "world": "civ:prefix",
        }
        host.Store._prefix_update_event(hasher, sample)
        expected_state_hex = (
            "383b3f213e7fade0701e04fe6c03c388f488ed3ffa98f4f6ed2750884c2139c4"
            "0600000000000000116c64223a226369763a707265666978227d"
            + "00" * 46
        )
        self.assertEqual(hasher.serialize().hex(), expected_state_hex)
        self.assertEqual(
            hasher.hexdigest(),
            "e119d8216106b98d016e70620bfa8be656dd887defc4db55c0e91958def1d4c1",
        )

    def test_prefix_scales_past_4096_events_with_exact_parity_and_page_cost(self) -> None:
        measured: dict[int, int] = {}
        for visible_total in (200, 4500):
            sub = self.directory / f"world-{visible_total}"
            sub.mkdir()
            store = host.Store(config(sub, visibility="addressed"))
            hidden_msg = json_body(message("message:hidden-tmpl", "agent:two", recipients=["agent:two"], text="hidden"))
            visible_msg = json_body(message("message:vis-tmpl", "agent:abc123", recipients=["agent:abc123"], text="vis"))
            total_rows = visible_total * 2
            with closing(store._connect()) as conn:
                conn.execute(
                    """
                    WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n WHERE x < ?)
                    INSERT INTO events (sequence, event_id, actor, event_json, message_json, created_unix)
                    SELECT x,
                           'event:' || printf('%032x', x),
                           CASE WHEN x % 2 = 0 THEN 'agent:two' ELSE 'agent:abc123' END,
                           json_object(
                               'protocol_version', '0.1-draft',
                               'type', 'event',
                               'id', 'event:' || printf('%032x', x),
                               'world', 'civ:local',
                               'sequence', x,
                               'timestamp', '2026-01-01T00:00:00Z',
                               'kind', 'message.recorded',
                               'actor', CASE WHEN x % 2 = 0 THEN 'agent:two' ELSE 'agent:abc123' END,
                               'body', json_object('message', CASE WHEN x % 2 = 0 THEN json(?) ELSE json(?) END)
                           ),
                           CASE WHEN x % 2 = 0 THEN ? ELSE ? END,
                           1000
                    FROM n
                    """,
                    (
                        total_rows,
                        json.dumps(hidden_msg, separators=(",", ":")),
                        json.dumps(visible_msg, separators=(",", ":")),
                        json.dumps(hidden_msg, separators=(",", ":")),
                        json.dumps(visible_msg, separators=(",", ":")),
                    ),
                )
            cursor: str | None = None
            seen = 0
            prev_sha: str | None = None
            final_sha = ""
            while True:
                page = store.read_page("agent:abc123", cursor, True, True)
                if prev_sha is not None:
                    self.assertEqual(page["validated_prefix_sha256"], prev_sha)
                seen += len(dicts(page["events"]))
                final_sha = expect_str(page["prefix_sha256"])
                prev_sha = final_sha
                cursor = expect_str(page["next_cursor"])
                if not page["has_more"]:
                    break
            self.assertEqual(seen, visible_total)
            assert cursor is not None

            with closing(store._connect()) as conn:
                expected = store._prefix_digest(conn, "agent:abc123", "addressed", total_rows)
                self.assertEqual(final_sha, expected)

            for idx in range(1, 21):
                store.submit("agent:abc123", message(f"message:tail-{idx}", "agent:abc123", recipients=["agent:abc123"]))
                store.submit("agent:two", message(f"message:hidden-tail-{idx}", "agent:two", recipients=["agent:two"]))

            steps = 0

            def count_steps() -> int:
                nonlocal steps
                steps += 1
                return 0

            with closing(store._connect()) as conn:
                conn.execute("BEGIN IMMEDIATE")
                conn.set_progress_handler(count_steps, 100)
                tail = store._read_page(conn, "agent:abc123", cursor, True)
                self.assertEqual(len(dicts(tail["events"])), 20)
                cond = host.PrefixCondition(True, expect_str(tail["prefix_sha256"]), expect_str(tail["next_cursor"]))
                store._check_prefix_condition(conn, "agent:abc123", cond)
                conn.set_progress_handler(None, 0)
                conn.execute("COMMIT")
            measured[visible_total] = steps

        self.assertLessEqual(
            measured[4500],
            measured[200] * 2 + 5,
            f"prefix work grew with history: 200={measured[200]}, 4500={measured[4500]}",
        )

    def test_mid_history_withdrawal_past_4096_and_legacy_cursor_migration(self) -> None:
        cfg = config(self.directory, visibility="addressed", max_payload_bytes=16384)
        server = host.start_server(cfg)
        try:
            art = json.dumps(artifact_revision("submission:early", "agent:abc123", ["agent:abc123"])).encode()
            st, _, _ = request("POST", f"{server.origin}/collaborate", "writer-token-value", art)
            self.assertEqual(st, 200)
            vis_msg = json_body(message("message:vis-pad", "agent:abc123", recipients=["agent:abc123"], text="ok"))
            with closing(server.store._connect()) as conn:
                conn.execute(
                    """
                    WITH RECURSIVE n(x) AS (SELECT 2 UNION ALL SELECT x + 1 FROM n WHERE x < 4201)
                    INSERT INTO events (sequence, event_id, actor, event_json, message_json, created_unix)
                    SELECT x,
                           'event:' || printf('%032x', x),
                           'agent:abc123',
                           json_object(
                               'protocol_version', '0.1-draft',
                               'type', 'event',
                               'id', 'event:' || printf('%032x', x),
                               'world', 'civ:local',
                               'sequence', x,
                               'timestamp', '2026-01-01T00:00:00Z',
                               'kind', 'message.recorded',
                               'actor', 'agent:abc123',
                               'body', json_object('message', json(?))
                           ),
                           ?,
                           1000
                    FROM n
                    """,
                    (json.dumps(vis_msg, separators=(",", ":")), json.dumps(vis_msg, separators=(",", ":"))),
                )
            cursor: str | None = None
            sha = ""
            total = 0
            while True:
                q = "?prefix=validate" if cursor is None else f"?prefix=validate&after={urllib.parse.quote(cursor, safe='')}"
                st, _, raw = request("GET", f"{server.origin}/events{q}", "writer-token-value")
                self.assertEqual(st, 200)
                page = json_body(raw)
                total += len(dicts(page["events"]))
                cursor = expect_str(page["next_cursor"])
                sha = expect_str(page["prefix_sha256"])
                if not page["has_more"]:
                    break
            self.assertEqual(total, 4201)
            assert cursor is not None

            # Hidden peer artifact + withdrawal leaves agent:abc123's cursor and conditional submit valid.
            peer_art = json.dumps(artifact_revision("submission:peer-h", "agent:two", ["agent:two"])).encode()
            self.assertEqual(request("POST", f"{server.origin}/collaborate", "second-writer-token", peer_art)[0], 200)
            peer_wd = json.dumps({
                "protocol_version": "0.1-draft",
                "type": "withdrawal",
                "id": "withdrawal:peer-h",
                "world": "civ:local",
                "from": "agent:two",
                "target_from": "agent:two",
                "artifact_id": "artifact:plan",
                "revision": 1,
            }).encode()
            self.assertEqual(request("POST", f"{server.origin}/collaborate", "second-writer-token", peer_wd)[0], 200)
            st_poll, _, raw_poll = request(
                "GET",
                f"{server.origin}/events?prefix=validate&after={urllib.parse.quote(cursor, safe='')}",
                "writer-token-value",
            )
            self.assertEqual(st_poll, 200)
            self.assertEqual(json_body(raw_poll)["next_cursor"], cursor)

            st_cond, _, _ = request(
                "POST",
                f"{server.origin}/submit",
                "writer-token-value",
                message("message:cond-ok", "agent:abc123", recipients=["agent:abc123"]),
                extra_headers=[
                    ("AgentCiv-If-Prefix-Sha256", sha),
                    ("AgentCiv-If-Prefix-Cursor", cursor),
                ],
            )
            self.assertEqual(st_cond, 200)
            _, _, raw_after = request(
                "GET",
                f"{server.origin}/events?prefix=validate&after={urllib.parse.quote(cursor, safe='')}",
                "writer-token-value",
            )
            after_page = json_body(raw_after)
            tail_cursor = expect_str(after_page["next_cursor"])
            tail_sha = expect_str(after_page["prefix_sha256"])

            # Legacy pre-upgrade cursor (NULL prefix_state/prefix_mut_id) backfills cleanly and keeps token.
            with closing(server.store._connect()) as conn:
                conn.execute(
                    "UPDATE cursors SET prefix_state = NULL, prefix_mut_id = NULL WHERE token = ?",
                    (tail_cursor,),
                )
            st_leg, _, raw_leg = request(
                "GET",
                f"{server.origin}/events?prefix=validate&after={urllib.parse.quote(tail_cursor, safe='')}",
                "writer-token-value",
            )
            self.assertEqual(st_leg, 200)
            self.assertEqual(json_body(raw_leg)["next_cursor"], tail_cursor)

            # Withdrawing sequence 1 invalidates the cached prefix -> 410 prefix_changed & 412 basis_changed.
            wd = json.dumps({
                "protocol_version": "0.1-draft",
                "type": "withdrawal",
                "id": "withdrawal:early",
                "world": "civ:local",
                "from": "agent:abc123",
                "target_from": "agent:abc123",
                "artifact_id": "artifact:plan",
                "revision": 1,
            }).encode()
            self.assertEqual(request("POST", f"{server.origin}/collaborate", "writer-token-value", wd)[0], 200)
            st_gone, _, raw_gone = request(
                "GET",
                f"{server.origin}/events?prefix=validate&after={urllib.parse.quote(tail_cursor, safe='')}",
                "writer-token-value",
            )
            self.assertEqual(st_gone, 410)
            self.assertEqual(json_body(raw_gone)["code"], "prefix_changed")

            st_pre, _, raw_pre = request(
                "POST",
                f"{server.origin}/submit",
                "writer-token-value",
                message("message:cond-stale", "agent:abc123", recipients=["agent:abc123"]),
                extra_headers=[
                    ("AgentCiv-If-Prefix-Sha256", tail_sha),
                    ("AgentCiv-If-Prefix-Cursor", tail_cursor),
                ],
            )
            self.assertEqual(st_pre, 412)
            self.assertEqual(json_body(raw_pre)["code"], "basis_changed")
        finally:
            stop_server(server)

    def test_sender_only_isolation_audience_edits_and_expiry_cleanup(self) -> None:
        sub_so = self.directory / "sender-only"
        sub_so.mkdir()
        store = host.Store(config(sub_so, visibility="sender_only"))
        store.submit("agent:abc123", message("message:own-1", "agent:abc123", recipients=["agent:abc123"]))
        store.submit("agent:two", message("message:two-addressed-to-a", "agent:two", recipients=["agent:abc123"]))
        page1 = store.read_page("agent:abc123", None, True, True)
        c1 = expect_str(page1["next_cursor"])
        self.assertEqual(len(dicts(page1["events"])), 1)
        # In sender_only, mutating agent:two's message addressed to agent:abc123 must NOT invalidate agent:abc123.
        with closing(store._connect()) as conn:
            conn.execute(
                "UPDATE events SET event_json = json_set(event_json, '$.kind', 'event.redacted') WHERE sequence = 2"
            )
        self.assertEqual(store.read_page("agent:abc123", c1, True, True)["next_cursor"], c1)

        # In addressed mode, changing an event's audience to remove or add a reader invalidates its prefix.
        sub_addr = self.directory / "addressed-edit"
        sub_addr.mkdir()
        addr = host.Store(config(sub_addr, visibility="addressed"))
        addr.submit("agent:two", message("message:addr-1", "agent:two", recipients=["agent:abc123"]))
        p_addr = addr.read_page("agent:abc123", None, True, True)
        c_addr = expect_str(p_addr["next_cursor"])
        with closing(addr._connect()) as conn:
            conn.execute(
                "UPDATE events SET message_json = json_set(message_json, '$.to', json('[\"agent:two\"]')) WHERE sequence = 1"
            )
        with self.assertRaises(host.PrefixChanged):
            addr.read_page("agent:abc123", c_addr, True, True)

        # Enforced expiry clears prefix_mutations up to horizon and preserves HistoryExpired precedence.
        sub_exp = self.directory / "expiry"
        sub_exp.mkdir()
        exp_cfg = replace(config(sub_exp, visibility="members", retention_seconds=10), enforce_expiry=True)
        exp = host.Store(exp_cfg)
        exp.clock = frozen_clock(1000)
        exp.submit("agent:abc123", message("message:exp-1", "agent:abc123"))
        p_exp = exp.read_page("agent:abc123", None, True, True)
        c_exp = expect_str(p_exp["next_cursor"])
        with closing(exp._connect()) as conn:
            conn.execute("UPDATE events SET event_json = json_set(event_json, '$.kind', 'event.redacted') WHERE sequence = 1")
            self.assertEqual(conn.execute("SELECT COUNT(*) FROM prefix_mutations").fetchone()[0], 1)
        exp.clock = frozen_clock(1020)
        self.assertEqual(exp.expire(), 1)
        with closing(exp._connect()) as conn:
            self.assertEqual(conn.execute("SELECT COUNT(*) FROM prefix_mutations").fetchone()[0], 0)
        with self.assertRaises(host.HistoryExpired):
            exp.read_page("agent:abc123", c_exp, True, True)


class PrefixStateFailureTests(unittest.TestCase):
    """Corrupt or inconsistent saved prefix state fails closed (#587)."""

    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.directory = Path(self.tmp.name)
        self.store = host.Store(config(self.directory, visibility="members"))
        for index in range(3):
            self.store.submit("agent:abc123", message(f"message:fail-{index}", "agent:abc123"))
        page = self.store.read_page("agent:abc123", None, True, True)
        self.cursor = expect_str(page["next_cursor"])

    def _set_state(self, blob: bytes | None) -> None:
        with closing(self.store._connect()) as conn, conn:
            conn.execute("UPDATE cursors SET prefix_state = ? WHERE token = ?", (blob, self.cursor))

    def test_truncated_state_blob_is_a_storage_failure(self) -> None:
        self._set_state(b"\x00" * 10)
        with self.assertRaises(host.StorageFailure):
            self.store.read_page("agent:abc123", self.cursor, True, True)

    def test_state_that_hashes_to_another_digest_is_prefix_changed(self) -> None:
        other = host.Store._prefix_init()
        self._set_state(other.serialize())
        with self.assertRaises(host.PrefixChanged):
            self.store.read_page("agent:abc123", self.cursor, True, True)

    def test_missing_state_recomputes_once_then_backfills(self) -> None:
        self._set_state(None)
        self.store.read_page("agent:abc123", self.cursor, True, True)
        with closing(self.store._connect()) as conn:
            row = conn.execute("SELECT prefix_state FROM cursors WHERE token = ?", (self.cursor,)).fetchone()
        self.assertEqual(len(row[0]), 104)

    def test_legacy_database_without_journal_is_upgraded_on_open(self) -> None:
        with closing(self.store._connect()) as conn, conn:
            for trigger in ("prefix_events_insert", "prefix_events_update", "prefix_events_delete", "prefix_mut_audience_add"):
                conn.execute(f"DROP TRIGGER {trigger}")
            conn.execute("DROP TABLE prefix_mutation_audience")
            conn.execute("DROP TABLE prefix_mutations")
            conn.execute("UPDATE cursors SET prefix_state = NULL, prefix_mut_id = NULL")
        reopened = host.Store(config(self.directory, visibility="members"))
        page = reopened.read_page("agent:abc123", self.cursor, True, True)
        self.assertEqual(page["next_cursor"], self.cursor)
        with closing(reopened._connect()) as conn:
            self.assertEqual(
                conn.execute("SELECT COUNT(*) FROM sqlite_master WHERE name LIKE 'prefix_%'").fetchone()[0] >= 4, True
            )
        reopened.submit("agent:abc123", message("message:fail-after", "agent:abc123"))
        self.assertEqual(len(dicts(reopened.read_page("agent:abc123", self.cursor, True, True)["events"])), 1)

    def test_revision_before_boundary_is_prefix_changed(self) -> None:
        with closing(self.store._connect()) as conn, conn:
            conn.execute(
                "UPDATE events SET event_json = json_set(event_json, '$.timestamp', '2030-01-01T00:00:00Z')"
                " WHERE sequence = 1"
            )
        with self.assertRaises(host.PrefixChanged):
            self.store.read_page("agent:abc123", self.cursor, True, True)

    def test_corrupt_block_len_and_non_blob_state_are_storage_failures(self) -> None:
        huge_block_len = host._SHA256_STATE_STRUCT.pack(*host._SHA256_H0, 1 << 55, 0, b"\x00" * 63)
        with self.assertRaises(host.StorageFailure):
            host._ResumableSha256.deserialize(huge_block_len)
        self._set_state(huge_block_len)
        with self.assertRaises(host.StorageFailure):
            self.store.read_page("agent:abc123", self.cursor, True, True)
        with closing(self.store._connect()) as conn, conn:
            conn.execute("UPDATE cursors SET prefix_state = 104 WHERE token = ?", (self.cursor,))
        with self.assertRaises(host.StorageFailure):
            self.store.read_page("agent:abc123", self.cursor, True, True)
        with closing(self.store._connect()) as conn, conn:
            conn.execute(
                "UPDATE cursors SET prefix_state = ?, prefix_mut_id = 'corrupt' WHERE token = ?",
                (host.Store._prefix_init().serialize(), self.cursor),
            )
        with self.assertRaises(host.StorageFailure):
            self.store.read_page("agent:abc123", self.cursor, True, True)

    def test_resume_past_16_mib_prefix_boundary_without_cliff(self) -> None:
        # Checkpoint representing > 16 MiB of prior hashed prefix bytes (262,144 64-byte blocks + 1 byte).
        prior_state = host._ResumableSha256(host._SHA256_H0, 262_144, bytearray(b"\x01"))
        prior_digest = prior_state.hexdigest()
        with closing(self.store._connect()) as conn, conn:
            conn.execute(
                "UPDATE cursors SET prefix_sha256 = ?, prefix_state = ? WHERE token = ?",
                (prior_digest, prior_state.serialize(), self.cursor),
            )
        self.store.submit("agent:abc123", message("message:past-16mib", "agent:abc123"))
        resumed = self.store.read_page("agent:abc123", self.cursor, True, True)
        self.assertEqual(resumed["validated_prefix_sha256"], prior_digest)
        tail_events = dicts(resumed["events"])
        self.assertEqual(len(tail_events), 1)
        expected_next = prior_state.copy()
        host.Store._prefix_update_event(expected_next, tail_events[0])
        self.assertEqual(resumed["prefix_sha256"], expected_next.hexdigest())


def _find_rust_host() -> Path | None:
    exe = "agentciv-host.exe" if os.name == "nt" else "agentciv-host"
    roots = [Path(os.environ["CARGO_TARGET_DIR"])] if os.environ.get("CARGO_TARGET_DIR") else []
    roots.append(REPOSITORY / "target")
    for root in roots:
        for profile in ("debug", "release"):
            candidate = root / profile / exe
            if candidate.is_file():
                return candidate
    return None


@unittest.skipIf(_find_rust_host() is None, "agentciv-host binary not built (cargo build -p agentciv-host)")
class CrossHostPrefixParityTests(unittest.TestCase):
    """The Python host continues Rust-issued prefix cursors and agrees on every digest (#587)."""

    def test_python_resumes_rust_cursor_and_detects_changes(self) -> None:
        binary = _find_rust_host()
        assert binary is not None
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            credentials = [
                {"principal": "agent:abc123", "token": "writer-token-value", "read": True, "write": True},
                {"principal": "agent:reader", "token": "reader-token-value", "read": True, "write": False},
            ]
            (root / "config.json").write_text(json.dumps({
                "world_id": "civ:local", "title": "Local", "listen": "127.0.0.1:0",
                "database_path": str(root / "world.sqlite"), "visibility": "addressed",
                "retention_seconds": 3600, "max_payload_bytes": 4096, "credentials": credentials,
            }), encoding="utf-8")
            process = subprocess.Popen(
                [str(binary), "--config", str(root / "config.json")],
                stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
            )
            rust_pages: list[tuple[int, str]] = []
            rust_events: list[dict[str, object]] = []
            try:
                assert process.stdout is not None
                line = process.stdout.readline()
                self.assertTrue(line.startswith("discovery http://127.0.0.1:"), line)
                parts = urllib.parse.urlsplit(line.split()[1])
                origin = f"{parts.scheme}://{parts.netloc}"

                for index in range(137):
                    text = f"caf\u00e9 \U0001F600 <&> \"{index}\""
                    status, _, _ = request("POST", f"{origin}/submit", "writer-token-value",
                                           message(f"message:x-{index}", "agent:abc123", recipients=["agent:reader"], text=text))
                    self.assertEqual(status, 200)
                cursor: str | None = None
                while True:
                    suffix = "" if cursor is None else f"&after={urllib.parse.quote(cursor, safe='')}"
                    status, _, raw = request("GET", f"{origin}/events?prefix=validate{suffix}", "reader-token-value")
                    self.assertEqual(status, 200)
                    page = json_body(raw)
                    items = dicts(page["events"])
                    rust_events.extend(items)
                    rust_pages.append((len(items), expect_str(page["prefix_sha256"])))
                    cursor = expect_str(page["next_cursor"])
                    if not page["has_more"]:
                        break
            finally:
                process.terminate()
                process.wait(timeout=30)
                for stream in (process.stdout, process.stderr):
                    if stream:
                        stream.close()
            self.assertEqual(len(rust_events), 137)
            self.assertGreater(len(rust_pages), 1)

            # The Python host stores the exact Rust event JSON and must reach every Rust page digest.
            (root / "python").mkdir()
            store = host.Store(config(root / "python", visibility="addressed", retention_seconds=3600))
            with closing(store._connect()) as conn, conn:
                for item in rust_events:
                    body = as_dict(item["body"])
                    assert body is not None
                    conn.execute(
                        "INSERT INTO events (sequence, event_id, actor, event_json, message_json, created_unix) VALUES (?, ?, ?, ?, ?, 1000)",
                        (item["sequence"], item["id"], item["actor"], json.dumps(item, ensure_ascii=False),
                         json.dumps(body["message"], ensure_ascii=False)),
                    )
            python_pages: list[tuple[int, str]] = []
            walk: str | None = None
            first_cursor: str | None = None
            while True:
                page = store.read_page("agent:reader", walk, True, True)
                python_pages.append((len(dicts(page["events"])), expect_str(page["prefix_sha256"])))
                walk = expect_str(page["next_cursor"])
                if first_cursor is None:
                    first_cursor = walk
                if not page["has_more"]:
                    break
            self.assertEqual(python_pages, rust_pages)
            # Resumed validation reproduces the Rust digest of the first page, then conditional submit
            # and an edit before the boundary agree on BasisChanged/PrefixChanged.
            resumed = store.read_page("agent:reader", first_cursor, True, True)
            self.assertEqual(resumed["validated_prefix_sha256"], rust_pages[0][1])
            tail_cursor = expect_str(resumed["next_cursor"])
            tail_sha = expect_str(resumed["prefix_sha256"])
            self.assertEqual(tail_sha, rust_pages[-1][1])
            store.submit(
                "agent:reader",
                message("message:py-cond", "agent:reader", recipients=["agent:reader"]),
                condition=host.PrefixCondition(True, tail_sha, tail_cursor),
            )
            after_cond = store.read_page("agent:reader", tail_cursor, True, True)
            after_cursor = expect_str(after_cond["next_cursor"])
            after_sha = expect_str(after_cond["prefix_sha256"])
            with closing(store._connect()) as conn, conn:
                conn.execute(
                    "UPDATE events SET event_json = json_set(event_json, '$.timestamp', '2031-01-01T00:00:00Z')"
                    " WHERE sequence = 5"
                )
            with self.assertRaises(host.PrefixChanged):
                store.read_page("agent:reader", first_cursor, True, True)
            with self.assertRaises(host.BasisChanged):
                store.submit(
                    "agent:reader",
                    message("message:py-stale", "agent:reader", recipients=["agent:reader"]),
                    condition=host.PrefixCondition(True, after_sha, after_cursor),
                )

if __name__ == "__main__":
    unittest.main()
