"""Independent in-process fixture controls for offline recomputation."""

from __future__ import annotations

from contextlib import closing, redirect_stderr, redirect_stdout
import io
import json
from pathlib import Path
import sqlite3
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import audit_prefix  # noqa: E402
import host  # noqa: E402
from test_host import config, frozen_clock, message  # noqa: E402


class OfflineAudit(unittest.TestCase):
    def setUp(self) -> None:
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name)
        self.path = self.folder / "earlier.json"
        self.config = config(self.folder, visibility="addressed")
        self.db = self.config.database_path
        self.store = host.Store(self.config)
        self.store.clock = frozen_clock(1000)
        for i, recipient in enumerate(("agent:two", "agent:reader")):
            self.store.submit("agent:abc123", message(
                f"message:fixture{i}", "agent:abc123", recipients=[recipient], text=f"private-{i} \u00e9"
            ))
        self.page = self.store.read_page("agent:reader", None, True, True)
        self.anchor = dict(world="civ:local", principal="agent:reader",
                           next_cursor=self.page["next_cursor"], prefix_sha256=self.page["prefix_sha256"])
        self.path.write_text(json.dumps(self.anchor), encoding="utf-8")

    def check(self, code: str) -> None:
        self.assertEqual(audit_prefix.audit(self.db, self.path), code)

    def test_hidden_edit_append_and_visible_edit(self) -> None:
        self.check("match")
        self.store.submit("agent:abc123", message(
            "message:later", "agent:abc123", recipients=["agent:reader"]))
        with closing(sqlite3.connect(self.db, isolation_level=None)) as db:
            for seq, result in [(1, "match"), (3, "match"), (2, "prefix_mismatch")]:
                db.execute("UPDATE events SET event_json=replace(event_json,'private-','other-') "
                           "WHERE sequence=?", (seq,))
                self.check(result)

    def test_expiry_boundary(self) -> None:
        self.assertEqual(self.store.expire(1059), 0)
        self.check("match")
        self.assertEqual(self.store.expire(1060), 2)
        self.check("history_unavailable")

    def test_failed_binding_and_expiry(self) -> None:
        with closing(sqlite3.connect(self.db, isolation_level=None)) as db:
            db.execute("INSERT OR REPLACE INTO meta(key,value) VALUES ('expired_through_sequence','1')")
            self.check("history_unavailable")
            db.execute("DELETE FROM meta WHERE key='expired_through_sequence'")
            db.execute("UPDATE cursor_owners SET view_revision=view_revision+1")
            self.check("stale_view")
            db.execute("DELETE FROM cursors")
            self.check("anchor_unavailable")

    def test_noncanonical_view_is_stale_before_host_reopens(self) -> None:
        with closing(sqlite3.connect(self.db, isolation_level=None)) as db:
            db.execute("UPDATE cursor_owners SET view_fingerprint = ? WHERE principal = ?",
                       ('["addressed",60.0,true]', "agent:reader"))
        self.check("stale_view")
        reopened = host.Store(self.config)
        with self.assertRaises(host.CursorExpired):
            reopened.read_page("agent:reader", str(self.page["next_cursor"]), True, True)

    def test_anchor_required_and_scoped(self) -> None:
        for change, code in [
            ({"principal": "agent:two"}, "anchor_unavailable"),
            ({"world": "civ:other"}, "scope_mismatch"),
            ({"prefix_sha256": "a" * 64}, "anchor_mismatch"),
            ({"token": "sensitive"}, "invalid_anchor"),
            ({"next_cursor": ""}, "invalid_anchor"),
        ]:
            self.path.write_text(json.dumps({**self.anchor, **change}), encoding="utf-8")
            self.check(code)
        for content in (b'{"world":1,"world":2}', b" " * 8193, b"\xff"):
            self.path.write_bytes(content)
            self.check("invalid_anchor")
        self.path.unlink()
        self.check("invalid_anchor")

    def test_no_details_and_read_only(self) -> None:
        out, err = io.StringIO(), io.StringIO()
        missing = self.folder / "missing.sqlite"
        with redirect_stdout(out), redirect_stderr(err):
            self.assertEqual(audit_prefix.main([]), 2)
            self.assertEqual(audit_prefix.main([str(missing), str(self.path)]), 1)
            self.assertEqual(audit_prefix.main([str(self.db), str(self.path)]), 0)
        self.assertEqual(out.getvalue().splitlines(),
                         ['{"prefix_audit": "invalid_snapshot"}', '{"prefix_audit": "match"}'])
        self.assertNotIn(str(self.folder), err.getvalue())
        self.assertFalse(missing.exists())

    def test_snapshot_isolation_and_scope(self) -> None:
        def edit(statement: str) -> None:
            if statement.startswith("SELECT sequence, actor"):
                with closing(sqlite3.connect(self.db, isolation_level=None)) as writer:
                    writer.execute("DELETE FROM events WHERE sequence=2")

        with closing(sqlite3.connect(self.db)) as reader:
            reader.set_trace_callback(edit)
            self.assertEqual(audit_prefix.compare(reader, audit_prefix.read_anchor(self.path)), "match")
            with self.assertRaises(sqlite3.OperationalError):
                reader.execute("DELETE FROM events")
        self.check("prefix_mismatch")
