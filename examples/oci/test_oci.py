"""Hardening checks and live agentciv-host rehearsal for the OCI reference (#496)."""

from __future__ import annotations

from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import secrets
import sqlite3
import subprocess
import sys
import tempfile
import tomllib
import unittest
import urllib.error
import urllib.request

ROOT = Path(__file__).resolve().parents[2]
OCI_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT / "examples" / "http-commons"))
sys.path.insert(0, str(ROOT / "examples" / "participants"))

import local_participant as wire  # noqa: E402
import walk  # noqa: E402

WORLD_ID = "civ:oci-rehearsal"


def _submit_msg(origin: str, token: str, sender: str, recipients: list[str], msg_id: str, text: str) -> dict[str, object]:
    record = {
        "protocol_version": "0.1-draft",
        "type": "message",
        "id": msg_id,
        "world": WORLD_ID,
        "from": sender,
        "to": recipients,
        "body": {"text": text},
    }
    status, raw = wire.exchange(
        "POST",
        f"{origin}/submit",
        token=token,
        body=json.dumps(record, separators=(",", ":")).encode("utf-8"),
    )
    if status != 200:
        raise AssertionError(f"expected 200 from submit, got {status}: {raw!r}")
    receipt: object = json.loads(raw)
    if not isinstance(receipt, dict) or not isinstance(receipt.get("event_id"), str):
        raise AssertionError("expected an event receipt")
    return receipt


def _event_ids(page: dict[str, object]) -> list[str]:
    events = page.get("events")
    if not isinstance(events, list):
        raise AssertionError("missing event list")
    ids: list[str] = []
    for event in events:
        if not isinstance(event, dict) or not isinstance(event.get("id"), str):
            raise AssertionError("missing event ID")
        ids.append(event["id"])
    return ids


def _get_status(url: str, token: str) -> int:
    req = urllib.request.Request(url, method="GET", headers={"Authorization": f"Bearer {token}"})
    try:
        with urllib.request.urlopen(req, timeout=10) as resp:
            return int(resp.status)
    except urllib.error.HTTPError as exc:
        try:
            return int(exc.code)
        finally:
            exc.close()


class OciReferenceTests(unittest.TestCase):
    host: Path

    @classmethod
    def setUpClass(cls) -> None:
        cls.host = walk.build_rust_binaries("agentciv-host")["agentciv-host"]

    def test_static_oci_files_hardening_and_loopback_contract(self) -> None:
        containerfile = (OCI_DIR / "Containerfile").read_text(encoding="utf-8")
        self.assertIn("cargo build --release --locked -p agentciv-host", containerfile)
        self.assertIn("USER 65532:65532", containerfile)
        self.assertIn("COPY tools/agentciv-attachments", containerfile)
        self.assertIn("COPY schemas schemas", containerfile)
        self.assertNotIn("world.sqlite", containerfile)

        entrypoint = (OCI_DIR / "entrypoint.sh").read_text(encoding="utf-8")
        self.assertIn("set -eu", entrypoint)
        self.assertIn("exit 66", entrypoint)
        self.assertIn("exit 73", entrypoint)
        self.assertIn("exec /usr/local/bin/agentciv-host --config", entrypoint)

        compose = (OCI_DIR / "compose.yaml").read_text(encoding="utf-8")
        for required in (
            'user: "65532:65532"',
            "read_only: true",
            "- ALL",
            "no-new-privileges:true",
            "network_mode: host",
            "agentciv_state:",
            "agentciv_backups:",
            "mem_limit: 256m",
            "pids_limit: 128",
        ):
            self.assertIn(required, compose)

        cfg = json.loads((OCI_DIR / "world.example.json").read_text(encoding="utf-8"))
        self.assertEqual(cfg["world_id"], WORLD_ID)
        self.assertEqual(cfg["listen"], "127.0.0.1:8787")
        self.assertEqual(cfg["database_path"], "/var/lib/agentciv/world.sqlite")
        for cred in cfg["credentials"]:
            self.assertTrue(str(cred["token"]).startswith("replace-with-"))

        readme = (OCI_DIR / "README.md").read_text(encoding="utf-8")
        self.assertIn("@sha256:", readme)
        self.assertIn("0.0.0.0", readme)

    def test_release_and_source_image_inputs_are_explicit(self) -> None:
        containerfile = (OCI_DIR / "Containerfile").read_text(encoding="utf-8")
        filters = (OCI_DIR / "Containerfile.dockerignore").read_text(encoding="utf-8").splitlines()
        self.assertEqual(filters[0], "**")
        self.assertNotIn("!examples/oci/world.example.json", filters)
        self.assertNotIn("COPY . ", containerfile)
        bases = [line for line in containerfile.splitlines() if line.startswith("FROM docker.io/")]
        self.assertEqual(len(bases), 2)
        for base in bases:
            self.assertRegex(base, r"@sha256:[0-9a-f]{64} AS ")
        self.assertIn("FROM base AS release", containerfile)
        self.assertIn('sha256sum /usr/local/bin/agentciv-host', containerfile)
        self.assertIn('AGENTCIV_HOST_SHA256', containerfile)
        workspace = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))
        paths = list(workspace["workspace"]["members"])
        paths.extend(patch["path"] for patch in workspace.get("patch", {}).get("crates-io", {}).values()
                     if "path" in patch)
        for path in paths:
            self.assertIn(f"COPY {path} {path}\n", containerfile)
        entry = (OCI_DIR / "entrypoint.sh").read_text(encoding="utf-8")
        self.assertIn("/proc/self/mountinfo", entry)
        self.assertIn('[ "$target" = "$STATE_DIR" ]', entry)
        compose = (OCI_DIR / "compose.yaml").read_text(encoding="utf-8")
        self.assertIn("AGENTCIV_HOST_CONFIG:?", compose)
        self.assertIn("create_host_path: false", compose)
        self.assertNotIn("source: ./world.example.json", compose)
        bad_pages: list[dict[str, object]] = [{}, {"events": [None]}, {"events": [{}]}]
        for invalid in bad_pages:
            with self.assertRaises(AssertionError):
                _event_ids(invalid)

    def test_fail_closed_startup_on_missing_config_and_non_loopback_listen(self) -> None:
        with tempfile.TemporaryDirectory(prefix="agentciv-oci-fail-") as tmp:
            tmp_path = Path(tmp)
            missing = tmp_path / "absent.json"
            proc = subprocess.run(
                [str(self.host), "--config", str(missing)],
                capture_output=True,
                text=True,
                timeout=15,
                check=False,
            )
            self.assertNotEqual(proc.returncode, 0)

            bad_cfg = tmp_path / "wildcard.json"
            bad_cfg.write_text(
                json.dumps({
                    "world_id": WORLD_ID,
                    "title": "Bad listen",
                    "database_path": str(tmp_path / "db.sqlite"),
                    "listen": "0.0.0.0:8787",
                    "visibility": "addressed",
                    "retention_seconds": 86400,
                    "max_payload_bytes": 16384,
                    "credentials": [{"principal": "agent:a", "token": secrets.token_urlsafe(24), "read": True, "write": True}],
                }),
                encoding="utf-8",
            )
            proc2 = subprocess.run(
                [str(self.host), "--config", str(bad_cfg)],
                capture_output=True,
                text=True,
                timeout=15,
                check=False,
            )
            self.assertNotEqual(proc2.returncode, 0)

    def test_live_loopback_persistence_backup_restore_and_concurrency(self) -> None:
        writer_tok = secrets.token_urlsafe(24)
        reader_tok = secrets.token_urlsafe(24)
        excluded_tok = secrets.token_urlsafe(24)

        with tempfile.TemporaryDirectory(prefix="agentciv-oci-live-") as tmp:
            tmp_path = Path(tmp)
            state_dir = tmp_path / "state"
            backups_dir = tmp_path / "backups"
            restore_dir = tmp_path / "restore"
            for d in (state_dir, backups_dir, restore_dir):
                d.mkdir(parents=True, exist_ok=True)
            db_path = state_dir / "world.sqlite"
            cfg_path = tmp_path / "config.json"

            def write_cfg(target_db: Path, world: str = WORLD_ID) -> None:
                cfg_path.write_text(
                    json.dumps({
                        "world_id": world,
                        "title": "OCI local rehearsal",
                        "database_path": str(target_db),
                        "listen": "127.0.0.1:0",
                        "visibility": "addressed",
                        "retention_seconds": 86400,
                        "max_payload_bytes": 16384,
                        "credentials": [
                            {"principal": "agent:writer", "token": writer_tok, "read": True, "write": True},
                            {"principal": "agent:reader", "token": reader_tok, "read": True, "write": False},
                            {"principal": "agent:excluded", "token": excluded_tok, "read": True, "write": False},
                        ],
                    }),
                    encoding="utf-8",
                )

            write_cfg(db_path)

            # Start #1: discovery, auth denials, write, concurrent workload, online backup.
            running = walk.start_host([str(self.host), "--config", str(cfg_path)])
            try:
                origin = walk.wait_until_ready(running)
                disc = wire.discover(origin)
                self.assertEqual(disc["id"], WORLD_ID)

                self.assertEqual(_get_status(f"{origin}/events", "wrong-token"), 401)
                deny_status, _ = wire.exchange(
                    "POST",
                    f"{origin}/submit",
                    token=reader_tok,
                    body=json.dumps({
                        "protocol_version": "0.1-draft",
                        "type": "message",
                        "id": "msg:denied-read-only",
                        "world": WORLD_ID,
                        "from": "agent:reader",
                        "to": ["agent:writer"],
                        "body": {"text": "Should fail"},
                    }).encode("utf-8"),
                )
                self.assertEqual(deny_status, 403)

                r0 = _submit_msg(origin, writer_tok, "agent:writer", ["agent:reader"], "msg:oci-1", "Initial OCI message")

                def worker(idx: int) -> None:
                    _submit_msg(origin, writer_tok, "agent:writer", ["agent:reader"], f"msg:conc-{idx}", f"Concurrent item {idx}")
                    page = wire.read_page(origin, reader_tok)
                    assert page["world"] == WORLD_ID

                with ThreadPoolExecutor(max_workers=4) as pool:
                    list(pool.map(worker, range(8)))

                # Excluded reader never sees addressed messages for reader.
                excl_page = wire.read_page(origin, excluded_tok)
                self.assertEqual(excl_page["events"], [])
                reader_page = wire.read_page(origin, reader_tok)
                ids_before = _event_ids(reader_page)
                self.assertIn(r0["event_id"], ids_before)
                self.assertEqual(len(ids_before), 9)

                # Online SQLite WAL snapshot into separate backups dir.
                backup_path = backups_dir / "world-snapshot.sqlite"
                src_conn = sqlite3.connect(str(db_path))
                dst_conn = sqlite3.connect(str(backup_path))
                try:
                    src_conn.backup(dst_conn)
                finally:
                    dst_conn.close()
                    src_conn.close()
                self.assertGreater(db_path.stat().st_size, 0)
            finally:
                walk.stop_host(running)

            # Restart against same state volume -> identical IDs preserved.
            running2 = walk.start_host([str(self.host), "--config", str(cfg_path)])
            try:
                origin2 = walk.wait_until_ready(running2)
                ids_restarted = _event_ids(wire.read_page(origin2, reader_tok))
                self.assertEqual(ids_restarted, ids_before)
            finally:
                walk.stop_host(running2)

            # Restore snapshot onto fresh directory -> identical IDs preserved.
            restored_db = restore_dir / "world.sqlite"
            snap_conn = sqlite3.connect(str(backups_dir / "world-snapshot.sqlite"))
            res_conn = sqlite3.connect(str(restored_db))
            try:
                snap_conn.backup(res_conn)
            finally:
                res_conn.close()
                snap_conn.close()

            write_cfg(restored_db)
            running3 = walk.start_host([str(self.host), "--config", str(cfg_path)])
            try:
                origin3 = walk.wait_until_ready(running3)
                ids_restored = _event_ids(wire.read_page(origin3, reader_tok))
                self.assertEqual(ids_restored, ids_before)
            finally:
                walk.stop_host(running3)

            # Mismatched world_id refuses to start before opening listener.
            write_cfg(restored_db, world="civ:wrong-world")
            mismatch = subprocess.run(
                [str(self.host), "--config", str(cfg_path)],
                capture_output=True,
                text=True,
                timeout=15,
                check=False,
            )
            self.assertNotEqual(mismatch.returncode, 0)
