"""Behavior and Rust parity tests for optional persistent rooms (`rooms.v1`, #678)."""

from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
import unittest
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PY_DIR = Path(__file__).resolve().parent
HTTP_COMMONS_DIR = ROOT / "examples" / "http-commons"
for directory in (PY_DIR, HTTP_COMMONS_DIR):
    if str(directory) not in sys.path:
        sys.path.insert(0, str(directory))

import host  # noqa: E402


def _http_json(
    method: str,
    url: str,
    *,
    token: str | None = None,
    payload: object | None = None,
    raw_bytes: bytes | None = None,
    content_type: str = "application/json",
) -> tuple[int, dict[str, object]]:
    body = raw_bytes
    if body is None and payload is not None:
        body = json.dumps(payload, separators=(",", ":")).encode("utf-8")
    headers: dict[str, str] = {}
    if token is not None:
        headers["Authorization"] = f"Bearer {token}"
    if body is not None:
        headers["Content-Type"] = content_type
    req = urllib.request.Request(url, data=body, method=method, headers=headers)
    try:
        with urllib.request.urlopen(req, timeout=10) as resp:
            parsed = json.loads(resp.read().decode("utf-8"))
            assert isinstance(parsed, dict)
            return resp.status, parsed
    except urllib.error.HTTPError as err:
        try:
            parsed = json.loads(err.read().decode("utf-8"))
            assert isinstance(parsed, dict)
            return err.code, parsed
        finally:
            err.close()


def _prebuilt_rust_host_bin() -> Path | None:
    target_root = Path(os.environ.get("CARGO_TARGET_DIR") or (ROOT / "target"))
    exe = "agentciv-host.exe" if os.name == "nt" else "agentciv-host"
    for profile in ("debug", "release"):
        candidate = target_root / profile / exe
        if candidate.is_file():
            return candidate
    return None


def _base_config(
    directory: Path,
    *,
    world_id: str = "civ:py-rooms",
    visibility: str = "addressed",
    enable_rooms: bool = True,
) -> host.HostConfig:
    return host.HostConfig(
        world_id=world_id,
        title="Rooms Test World",
        database_path=directory / "world.sqlite",
        listen=("127.0.0.1", 0),
        visibility=visibility,
        retention_seconds=3600,
        max_payload_bytes=8192,
        enable_rooms=enable_rooms,
        credentials=(
            host.Credential("agent:alice", "tok-alice", True, True),
            host.Credential("agent:bob", "tok-bob", True, True),
            host.Credential("agent:carol", "tok-carol", True, True),
            host.Credential("agent:eve", "tok-eve", True, True),
            host.Credential("agent:readonly", "tok-ro", True, False),
            host.Credential("agent:writeonly", "tok-wo", False, True),
        ),
    )


class PythonRoomsTests(unittest.TestCase):
    def test_config_validation_and_disabled_default_returns_404(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            for vis in ("members", "sender_only"):
                with self.assertRaises(host.ConfigError) as ctx:
                    host.checked_config(_base_config(directory, visibility=vis, enable_rooms=True))
                self.assertIn("addressed visibility", str(ctx.exception))

            cfg_path = directory / "host.json"
            cfg_path.write_text(
                json.dumps(
                    {
                        "world_id": "civ:cfg-rooms",
                        "title": "Cfg",
                        "database_path": str(directory / "cfg.sqlite"),
                        "listen": "127.0.0.1:0",
                        "visibility": "addressed",
                        "retention_seconds": 60,
                        "max_payload_bytes": 4096,
                        "enable_rooms": True,
                        "credentials": [
                            {"principal": "agent:a", "token": "tok-a", "read": True, "write": True}
                        ],
                    }
                ),
                encoding="utf-8",
            )
            loaded = host.load_config(cfg_path)
            self.assertTrue(loaded.enable_rooms)

            disabled = host.start_server(_base_config(directory, enable_rooms=False))
            try:
                status, disc = _http_json("GET", f"{disabled.origin}/.well-known/agentciv")
                self.assertEqual(status, 200)
                caps = disc["capabilities"]
                assert isinstance(caps, list)
                self.assertNotIn("rooms.v1", caps)
                endpoints = disc["endpoints"]
                assert isinstance(endpoints, dict)
                self.assertNotIn("rooms", endpoints)
                self.assertEqual(_http_json("GET", f"{disabled.origin}/rooms", token="tok-alice")[0], 404)
                self.assertEqual(
                    _http_json(
                        "GET",
                        f"{disabled.origin}/rooms/room:0123456789abcdef01234567",
                        token="tok-alice",
                    )[0],
                    404,
                )
                st_post, post_err = _http_json(
                    "POST",
                    f"{disabled.origin}/rooms",
                    token="tok-alice",
                    payload={"version": "0.1-draft", "type": "room.create", "id": "op:off", "name": "X"},
                )
                self.assertEqual(st_post, 404)
                self.assertEqual(post_err["code"], "not_found")
            finally:
                disabled.shutdown()
                disabled.server_close()

    def test_room_lifecycle_restart_non_retroactive_history_and_guards(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            cfg = _base_config(directory, enable_rooms=True)
            room_id: str

            server1 = host.start_server(cfg)
            try:
                origin = server1.origin
                _, disc = _http_json("GET", f"{origin}/.well-known/agentciv")
                caps = disc["capabilities"]
                assert isinstance(caps, list)
                self.assertIn("rooms.v1", caps)
                endpoints = disc["endpoints"]
                assert isinstance(endpoints, dict)
                self.assertEqual(endpoints["rooms"], f"{origin}/rooms")
                auth = disc["authentication"]
                assert isinstance(auth, dict)
                self.assertEqual(auth["rooms"], "bearer")

                # Auth and read/write grants.
                self.assertEqual(_http_json("GET", f"{origin}/rooms")[0], 401)
                self.assertEqual(_http_json("GET", f"{origin}/rooms", token="tok-wo")[0], 403)
                self.assertEqual(
                    _http_json(
                        "POST",
                        f"{origin}/rooms",
                        token="tok-ro",
                        payload={"version": "0.1-draft", "type": "room.create", "id": "op:ro", "name": "X"},
                    )[0],
                    403,
                )

                create_op = {
                    "version": "0.1-draft",
                    "type": "room.create",
                    "id": "op:c1",
                    "name": "Studio",
                    "description": "Shared place",
                    "history_visibility": "addressed_at_send_time",
                }
                st_c, created = _http_json("POST", f"{origin}/rooms", token="tok-alice", payload=create_op)
                self.assertEqual(st_c, 201, created)
                room_obj = created["room"]
                assert isinstance(room_obj, dict)
                room_id = str(room_obj["room_id"])
                self.assertRegex(room_id, r"^room:[a-f0-9]{24}$")
                self.assertEqual(room_obj["revision"], 1)

                # Idempotent retry & conflict.
                st_rep, replayed = _http_json("POST", f"{origin}/rooms", token="tok-alice", payload=create_op)
                self.assertEqual(st_rep, 201)
                self.assertEqual(replayed, created)
                st_conf, conf_body = _http_json(
                    "POST",
                    f"{origin}/rooms",
                    token="tok-alice",
                    payload={**create_op, "name": "Changed"},
                )
                self.assertEqual(st_conf, 409)
                self.assertEqual(conf_body["code"], "id_conflict")

                # Non-member sees [] and 404.
                self.assertEqual(_http_json("GET", f"{origin}/rooms", token="tok-eve")[1], {"rooms": []})
                self.assertEqual(_http_json("GET", f"{origin}/rooms/{room_id}", token="tok-eve")[0], 404)

                # Invite Bob & Carol; Bob declines first -> 404.
                self.assertEqual(
                    _http_json(
                        "POST",
                        f"{origin}/rooms",
                        token="tok-alice",
                        payload={
                            "version": "0.1-draft",
                            "type": "room.invite",
                            "id": "op:ib1",
                            "room_id": room_id,
                            "target_principal": "agent:bob",
                        },
                    )[0],
                    200,
                )
                self.assertEqual(
                    _http_json(
                        "POST",
                        f"{origin}/rooms",
                        token="tok-alice",
                        payload={
                            "version": "0.1-draft",
                            "type": "room.invite",
                            "id": "op:ic1",
                            "room_id": room_id,
                            "target_principal": "agent:carol",
                        },
                    )[0],
                    200,
                )
                self.assertEqual(_http_json("GET", f"{origin}/rooms/{room_id}", token="tok-bob")[0], 200)
                self.assertEqual(
                    _http_json(
                        "POST",
                        f"{origin}/rooms",
                        token="tok-bob",
                        payload={
                            "version": "0.1-draft",
                            "type": "room.rename",
                            "id": "op:bren",
                            "room_id": room_id,
                            "name": "No",
                        },
                    )[0],
                    403,
                )
                st_dec, dec_body = _http_json(
                    "POST",
                    f"{origin}/rooms",
                    token="tok-bob",
                    payload={"version": "0.1-draft", "type": "room.decline", "id": "op:decb", "room_id": room_id},
                )
                self.assertEqual(st_dec, 200)
                self.assertTrue(dec_body["declined"])
                self.assertEqual(_http_json("GET", f"{origin}/rooms/{room_id}", token="tok-bob")[0], 404)

                # Re-invite Bob; Bob and Carol join; Carol promoted and renames.
                for tok, op in (
                    (
                        "tok-alice",
                        {
                            "version": "0.1-draft",
                            "type": "room.invite",
                            "id": "op:ib2",
                            "room_id": room_id,
                            "target_principal": "agent:bob",
                        },
                    ),
                    (
                        "tok-bob",
                        {
                            "version": "0.1-draft",
                            "type": "room.member_state",
                            "id": "op:jb",
                            "room_id": room_id,
                            "state": "joined",
                        },
                    ),
                    (
                        "tok-carol",
                        {
                            "version": "0.1-draft",
                            "type": "room.member_state",
                            "id": "op:jc",
                            "room_id": room_id,
                            "state": "joined",
                        },
                    ),
                    (
                        "tok-alice",
                        {
                            "version": "0.1-draft",
                            "type": "room.member_state",
                            "id": "op:promoc",
                            "room_id": room_id,
                            "state": "role_updated",
                            "target_principal": "agent:carol",
                            "role": "steward",
                        },
                    ),
                    (
                        "tok-carol",
                        {
                            "version": "0.1-draft",
                            "type": "room.rename",
                            "id": "op:renc",
                            "room_id": room_id,
                            "name": "Lantern Studio",
                        },
                    ),
                ):
                    self.assertEqual(_http_json("POST", f"{origin}/rooms", token=tok, payload=op)[0], 200)

                # Message before Eve joins.
                self.assertEqual(
                    _http_json(
                        "POST",
                        f"{origin}/submit",
                        token="tok-alice",
                        payload={
                            "protocol_version": "0.1-draft",
                            "type": "message",
                            "id": "msg:pre-eve",
                            "world": cfg.world_id,
                            "from": "agent:alice",
                            "to": ["agent:alice", "agent:bob", "agent:carol"],
                            "body": {"text": "Before Eve joined", "topic": room_id},
                        },
                    )[0],
                    200,
                )
                self.assertEqual(
                    _http_json(
                        "POST",
                        f"{origin}/submit",
                        token="tok-alice",
                        payload={
                            "protocol_version": "0.1-draft",
                            "type": "room.create",
                            "id": "op:badsub",
                            "world": cfg.world_id,
                            "from": "agent:alice",
                            "to": ["agent:alice"],
                            "body": {"name": "Invalid"},
                        },
                    )[0],
                    422,
                )
            finally:
                server1.shutdown()
                server1.server_close()

            # Restart preserves room_id, name, membership, and non-retroactive history.
            server2 = host.start_server(cfg)
            try:
                origin2 = server2.origin
                st_p, persisted = _http_json("GET", f"{origin2}/rooms/{room_id}", token="tok-carol")
                self.assertEqual(st_p, 200)
                self.assertEqual(persisted["name"], "Lantern Studio")

                self.assertEqual(
                    _http_json(
                        "POST",
                        f"{origin2}/rooms",
                        token="tok-alice",
                        payload={
                            "version": "0.1-draft",
                            "type": "room.invite",
                            "id": "op:ie",
                            "room_id": room_id,
                            "target_principal": "agent:eve",
                        },
                    )[0],
                    200,
                )
                self.assertEqual(
                    _http_json(
                        "POST",
                        f"{origin2}/rooms",
                        token="tok-eve",
                        payload={
                            "version": "0.1-draft",
                            "type": "room.member_state",
                            "id": "op:je",
                            "room_id": room_id,
                            "state": "joined",
                        },
                    )[0],
                    200,
                )
                _, eve_ev = _http_json("GET", f"{origin2}/events", token="tok-eve")
                self.assertEqual(eve_ev["events"], [])

                st_lv, lv = _http_json(
                    "POST",
                    f"{origin2}/rooms",
                    token="tok-bob",
                    payload={"version": "0.1-draft", "type": "room.leave", "id": "op:lb", "room_id": room_id},
                )
                self.assertEqual(st_lv, 200)
                self.assertTrue(lv["left"])
                self.assertEqual(_http_json("GET", f"{origin2}/rooms/{room_id}", token="tok-bob")[0], 404)

                self.assertEqual(
                    _http_json(
                        "POST",
                        f"{origin2}/submit",
                        token="tok-alice",
                        payload={
                            "protocol_version": "0.1-draft",
                            "type": "message",
                            "id": "msg:post-bob",
                            "world": cfg.world_id,
                            "from": "agent:alice",
                            "to": ["agent:alice", "agent:carol", "agent:eve"],
                            "body": {"text": "After Bob left", "topic": room_id},
                        },
                    )[0],
                    200,
                )

                def msg_ids(tok: str) -> list[str]:
                    events = _http_json("GET", f"{origin2}/events", token=tok)[1]["events"]
                    assert isinstance(events, list)
                    return [str(e["body"]["message"]["id"]) for e in events]

                self.assertEqual(msg_ids("tok-bob"), ["msg:pre-eve"])
                self.assertEqual(msg_ids("tok-eve"), ["msg:post-bob"])
                self.assertEqual(msg_ids("tok-carol"), ["msg:pre-eve", "msg:post-bob"])

                # Duplicate JSON keys, version mismatch, archiving, and leave-while-archived.
                self.assertEqual(
                    _http_json(
                        "POST",
                        f"{origin2}/rooms",
                        token="tok-alice",
                        raw_bytes=b'{"version":"0.1-draft","type":"room.create","id":"op:dup","name":"A","name":"B"}',
                    )[0],
                    400,
                )
                st_ver, ver_err = _http_json(
                    "POST",
                    f"{origin2}/rooms",
                    token="tok-alice",
                    payload={"version": "2.0", "type": "room.archive", "id": "op:ver", "room_id": room_id},
                )
                self.assertEqual((st_ver, ver_err["code"]), (400, "unsupported_version"))

                self.assertEqual(
                    _http_json(
                        "POST",
                        f"{origin2}/rooms",
                        token="tok-alice",
                        payload={"version": "0.1-draft", "type": "room.archive", "id": "op:arch", "room_id": room_id},
                    )[0],
                    200,
                )
                st_frozen, frozen = _http_json(
                    "POST",
                    f"{origin2}/rooms",
                    token="tok-alice",
                    payload={
                        "version": "0.1-draft",
                        "type": "room.rename",
                        "id": "op:renarch",
                        "room_id": room_id,
                        "name": "Frozen",
                    },
                )
                self.assertEqual((st_frozen, frozen["code"]), (409, "room_archived"))
                self.assertEqual(
                    _http_json(
                        "POST",
                        f"{origin2}/rooms",
                        token="tok-carol",
                        payload={"version": "0.1-draft", "type": "room.leave", "id": "op:larch", "room_id": room_id},
                    )[0],
                    200,
                )
            finally:
                server2.shutdown()
                server2.server_close()

    def test_two_host_rust_and_python_parity(self) -> None:
        rust_bin = _prebuilt_rust_host_bin()
        if rust_bin is None:
            self.skipTest("prebuilt agentciv-host binary not present for Python-only run")

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            py_dir = root / "py"
            rs_dir = root / "rs"
            py_dir.mkdir()
            rs_dir.mkdir()
            py_server = host.start_server(_base_config(py_dir, world_id="civ:parity", enable_rooms=True))
            rs_cfg = rs_dir / "host.json"
            rs_cfg.write_text(
                json.dumps(
                    {
                        "world_id": "civ:parity",
                        "title": "Rooms Test World",
                        "database_path": str(rs_dir / "world.sqlite"),
                        "listen": "127.0.0.1:0",
                        "visibility": "addressed",
                        "retention_seconds": 3600,
                        "max_payload_bytes": 8192,
                        "enable_rooms": True,
                        "credentials": [
                            {"principal": "agent:alice", "token": "tok-alice", "read": True, "write": True},
                            {"principal": "agent:bob", "token": "tok-bob", "read": True, "write": True},
                            {"principal": "agent:eve", "token": "tok-eve", "read": True, "write": True},
                        ],
                    }
                ),
                encoding="utf-8",
            )
            proc = subprocess.Popen(
                [str(rust_bin), "--config", str(rs_cfg)],
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
                encoding="utf-8",
            )
            try:
                assert proc.stdout is not None
                line = proc.stdout.readline().strip()
                if not line.startswith("discovery "):
                    self.fail(f"unexpected Rust host output: {line!r} {proc.stderr.read() if proc.stderr else ''}")
                rs_origin = line.split(" ", 1)[1].removesuffix("/.well-known/agentciv")
                origins = {"python": py_server.origin, "rust": rs_origin}

                summaries: dict[str, dict[str, object]] = {}
                for kind, origin in origins.items():
                    _, disc = _http_json("GET", f"{origin}/.well-known/agentciv")
                    caps = disc["capabilities"]
                    assert isinstance(caps, list)
                    self.assertIn("rooms.v1", caps)

                    st_c, created = _http_json(
                        "POST",
                        f"{origin}/rooms",
                        token="tok-alice",
                        payload={"version": "0.1-draft", "type": "room.create", "id": "op:p1", "name": "Commons"},
                    )
                    self.assertEqual(st_c, 201)
                    room = created["room"]
                    assert isinstance(room, dict)
                    rid = str(room["room_id"])

                    st_i, _ = _http_json(
                        "POST",
                        f"{origin}/rooms",
                        token="tok-alice",
                        payload={
                            "version": "0.1-draft",
                            "type": "room.invite",
                            "id": "op:p2",
                            "room_id": rid,
                            "target_principal": "agent:bob",
                        },
                    )
                    st_j, joined = _http_json(
                        "POST",
                        f"{origin}/rooms",
                        token="tok-bob",
                        payload={"version": "0.1-draft", "type": "room.member_state", "id": "op:p3", "room_id": rid, "state": "joined"},
                    )
                    st_m, _ = _http_json(
                        "POST",
                        f"{origin}/submit",
                        token="tok-alice",
                        payload={
                            "protocol_version": "0.1-draft",
                            "type": "message",
                            "id": "msg:p1",
                            "world": "civ:parity",
                            "from": "agent:alice",
                            "to": ["agent:alice", "agent:bob"],
                            "body": {"text": "Hi", "topic": rid},
                        },
                    )
                    st_eve = _http_json("GET", f"{origin}/rooms/{rid}", token="tok-eve")[0]
                    st_ren, renamed = _http_json(
                        "POST",
                        f"{origin}/rooms",
                        token="tok-alice",
                        payload={
                            "version": "0.1-draft",
                            "type": "room.rename",
                            "id": "op:p4",
                            "room_id": rid,
                            "name": "Lantern",
                        },
                    )
                    st_lv, _ = _http_json(
                        "POST",
                        f"{origin}/rooms",
                        token="tok-bob",
                        payload={"version": "0.1-draft", "type": "room.leave", "id": "op:p5", "room_id": rid},
                    )
                    st_bob_after = _http_json("GET", f"{origin}/rooms/{rid}", token="tok-bob")[0]
                    renamed_room = renamed["room"]
                    assert isinstance(renamed_room, dict)
                    joined_room = joined["room"]
                    assert isinstance(joined_room, dict)
                    summaries[kind] = {
                        "statuses": [st_c, st_i, st_j, st_m, st_eve, st_ren, st_lv, st_bob_after],
                        "members_after_join": joined_room["members"],
                        "renamed_name": renamed_room["name"],
                        "renamed_revision": renamed_room["revision"],
                    }
                self.assertEqual(summaries["python"], summaries["rust"])
            finally:
                proc.terminate()
                proc.wait(timeout=5)
                if proc.stdout is not None:
                    proc.stdout.close()
                if proc.stderr is not None:
                    proc.stderr.close()
                py_server.shutdown()
                py_server.server_close()


if __name__ == "__main__":
    unittest.main()
