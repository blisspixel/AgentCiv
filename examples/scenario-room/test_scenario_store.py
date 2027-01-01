"""Proposed native SQLite fixture tests; no real room or host activation."""

import hashlib
import json
import sqlite3
import tempfile
import unittest
from contextlib import contextmanager
from pathlib import Path
from unittest import mock

import scenario_store as store
from workshop import PACK_SHA256, VERSION, initial_state

WORLD = "civ:synthetic"
ROOM = "room:0123456789abcdef"
SCENE = "scene:0123456789abcdef"
ALICE = store.AuthenticatedScope(WORLD, ROOM, "agent:alice", True, True)
BOB = store.AuthenticatedScope(WORLD, ROOM, "agent:bob", True, True)
INVITED = store.AuthenticatedScope(WORLD, ROOM, "agent:invited", True, True)
READ_ONLY = store.AuthenticatedScope(WORLD, ROOM, "agent:bob", True, False)
WRONG_WORLD = store.AuthenticatedScope("civ:other", ROOM, "agent:alice", True, True)

# Exact relevant table shape from host.py blob6eb21683..., lines4257–4281.
ROOM_DDL = (
    """CREATE TABLE rooms (
      room_id TEXT PRIMARY KEY, world TEXT NOT NULL, name TEXT NOT NULL,
      description TEXT, history_visibility TEXT NOT NULL, archived INTEGER NOT NULL DEFAULT 0,
      created_by TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL, revision INTEGER NOT NULL)""",
    """CREATE TABLE room_members (
      room_id TEXT NOT NULL REFERENCES rooms(room_id) ON DELETE CASCADE, principal TEXT NOT NULL,
      role TEXT NOT NULL, PRIMARY KEY(room_id,principal))""",
    """CREATE TABLE room_invitations (
      room_id TEXT NOT NULL REFERENCES rooms(room_id) ON DELETE CASCADE, principal TEXT NOT NULL,
      invited_by TEXT NOT NULL, invited_at TEXT NOT NULL, PRIMARY KEY(room_id,principal))""",
)


def req(action, rev, op="op1", *, room_rev=1, epoch=1, **extra):
    d = {
        "version": VERSION,
        "scene_id": SCENE,
        "pack_sha256": PACK_SHA256,
        "expected_scene_revision": rev,
        "op_id": op,
        "action": action,
    }
    d.update(extra)
    return json.dumps(
        {
            "version": store.HOST_ACTION_VERSION,
            "expected_room_revision": room_rev,
            "expected_consent_epoch": epoch,
            "reducer_request": json.dumps(d),
        }
    ).encode()


@contextmanager
def tx(conn):
    conn.execute("BEGIN IMMEDIATE")
    try:
        yield conn
    except BaseException:
        conn.execute("ROLLBACK")
        raise
    else:
        conn.execute("COMMIT")


class ScenarioStoreTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.path = Path(self.tmp.name) / "synthetic.sqlite"
        self.conn = self.connect()
        with tx(self.conn) as c:
            for ddl in ROOM_DDL:
                c.execute(ddl)
            c.execute(
                "INSERT INTO rooms VALUES (?,?,?,?,?,0,?,?,?,1)",
                (
                    ROOM,
                    WORLD,
                    "Synthetic",
                    None,
                    "addressed_at_send_time",
                    ALICE.principal,
                    "t",
                    "t",
                ),
            )
            c.executemany(
                "INSERT INTO room_members VALUES (?,?,?)",
                [(ROOM, ALICE.principal, "steward"), (ROOM, BOB.principal, "member")],
            )
            c.execute(
                "INSERT INTO room_invitations VALUES (?,?,?,?)",
                (ROOM, INVITED.principal, ALICE.principal, "t"),
            )
            store.initialize_schema(c)
        with tx(self.conn) as c:
            store.create_scene(c, ALICE, scene_id=SCENE, expected_room_revision=1)

    def tearDown(self):
        self.conn.close()
        self.tmp.cleanup()

    def connect(self):
        c = sqlite3.connect(self.path, isolation_level=None, timeout=3)
        c.execute("PRAGMA foreign_keys=ON")
        return c

    def consent(self, who=ALICE, room_rev=1, epoch=0, role="self"):
        with tx(self.conn) as c:
            return store.set_consent(
                c,
                who,
                scene_id=SCENE,
                expected_room_revision=room_rev,
                expected_epoch=epoch,
                role=role,
            )

    def action(self, who, raw):
        with tx(self.conn) as c:
            return store.apply_action(c, who, raw)

    def view(self, who=ALICE):
        with tx(self.conn) as c:
            return store.read_scene(c, who)

    def refuse(self, code, fn):
        with self.assertRaises(store.StoreRefusal) as got:
            fn()
        self.assertEqual(code, got.exception.code)

    def counts(self):
        return tuple(
            self.conn.execute(f"SELECT COUNT(*) FROM {table}").fetchone()[0]
            for table in ("scenario_receipt", "scenario_consent")
        )

    def test_joined_consent_and_reopen(self):
        self.assertEqual((0, 0), self.counts())
        self.assertEqual([], self.view()["allowed_actions"])
        self.assertEqual([], self.view(READ_ONLY)["allowed_actions"])
        self.refuse("not_found", lambda: self.view(INVITED))
        self.refuse("not_found", lambda: self.view(WRONG_WORLD))
        self.refuse("consent_required", lambda: self.action(ALICE, req("inspect", 1)))
        self.refuse("forbidden", lambda: self.consent(READ_ONLY))
        self.assertEqual("no_mutation", self.consent(role=None)["status"])
        self.assertEqual((0, 0), self.counts())
        self.consent()
        self.consent(BOB)
        raw = req("inspect", 1)
        result, replayed = self.action(ALICE, raw)
        self.assertFalse(replayed)
        self.assertEqual("committed", result["status"])
        self.assertEqual(
            hashlib.sha256(raw).hexdigest(), result["host_envelope_sha256"]
        )
        self.assertEqual(
            hashlib.sha256(json.loads(raw)["reducer_request"].encode()).hexdigest(),
            result["request_sha256"],
        )
        self.assertEqual([], self.view(READ_ONLY)["allowed_actions"])
        self.assertEqual("self", self.view(READ_ONLY)["own_opted_role"])
        self.assertEqual(2, self.view()["state"]["revision"])
        self.conn.close()
        self.conn = self.connect()
        self.assertEqual((result, True), self.action(ALICE, raw))
        self.refuse("id_conflict", lambda: self.action(ALICE, req("fit_spare", 2)))
        self.refuse("revision_conflict", lambda: self.action(BOB, raw))
        self.action(BOB, req("fit_spare", 2, "op2"))
        self.action(ALICE, req("test", 3, "op3"))
        self.assertEqual((3, 2), self.counts())
        self.assertEqual("flow-restored", self.view()["state"]["stage"])
        self.assertEqual((result, True), self.action(ALICE, raw))
        # A later action's committed receipt must also reconstruct exactly.
        self.assertTrue(self.action(ALICE, req("test", 3, "op3"))[1])
        self.assertEqual((3, 2), self.counts())

    def test_rollback_injected_receipt_failure(self):
        self.consent()
        with tx(self.conn) as c:
            c.execute("""CREATE TRIGGER reject_receipt BEFORE INSERT ON scenario_receipt
                         BEGIN SELECT RAISE(ABORT, 'synthetic'); END""")
        with self.assertRaises(sqlite3.IntegrityError):
            self.action(ALICE, req("inspect", 1))
        self.assertEqual(1, self.view()["state"]["revision"])
        self.assertEqual((0, 1), self.counts())
        with tx(self.conn) as c:
            c.execute("DROP TRIGGER reject_receipt")
        self.assertFalse(self.action(ALICE, req("inspect", 1))[1])

    def test_epoch_rejoin_and_grants(self):
        self.consent()
        raw = req("inspect", 1)
        self.action(ALICE, raw)
        self.refuse(
            "forbidden",
            lambda: self.action(
                store.AuthenticatedScope(WORLD, ROOM, ALICE.principal, True, False), raw
            ),
        )
        self.consent(epoch=1, role=None)
        self.refuse("consent_required", lambda: self.action(ALICE, raw))
        self.consent(epoch=2, role="recorder")
        self.refuse("consent_epoch_conflict", lambda: self.action(ALICE, raw))
        self.refuse(
            "stale_receipt", lambda: self.action(ALICE, req("inspect", 1, epoch=3))
        )
        with tx(self.conn) as c:
            c.execute(
                "DELETE FROM room_members WHERE room_id=? AND principal=?",
                (ROOM, ALICE.principal),
            )
            c.execute("UPDATE rooms SET revision=2 WHERE room_id=?", (ROOM,))
        self.refuse("not_found", lambda: self.action(ALICE, raw))
        with tx(self.conn) as c:
            c.execute(
                "INSERT INTO room_members VALUES (?,?,?)",
                (ROOM, ALICE.principal, "steward"),
            )
            c.execute("UPDATE rooms SET revision=3 WHERE room_id=?", (ROOM,))
        self.assertFalse(self.view()["own_consent_current"])
        self.refuse("consent_required", lambda: self.action(ALICE, raw))
        self.refuse("room_revision_conflict", lambda: self.consent(room_rev=1, epoch=3))
        self.consent(room_rev=3, epoch=3)
        self.refuse("room_revision_conflict", lambda: self.action(ALICE, raw))
        self.refuse(
            "stale_receipt",
            lambda: self.action(ALICE, req("inspect", 1, room_rev=3, epoch=4)),
        )
        with tx(self.conn) as c:
            c.execute("UPDATE rooms SET archived=1,revision=4 WHERE room_id=?", (ROOM,))
        self.refuse("room_archived", lambda: self.action(ALICE, raw))

    def test_strict_storage_and_two_connections(self):
        self.consent()
        self.consent(BOB)
        other = self.connect()
        try:
            with tx(other) as c:
                self.assertEqual(1, store.read_scene(c, BOB)["state"]["revision"])
            raw = req("inspect", 1)
            self.action(ALICE, raw)
            with self.assertRaises(store.StoreRefusal) as ex, tx(other) as c:
                store.apply_action(c, BOB, raw)
            self.assertEqual("revision_conflict", ex.exception.code)
        finally:
            other.close()
        with tx(self.conn) as c:
            c.execute("UPDATE scenario_receipt SET response=?", (b"{}",))
        self.refuse("invalid_storage", lambda: self.action(ALICE, raw))
        self.assertEqual(2, self.view()["state"]["revision"])
        self.refuse(
            "invalid_shape",
            lambda: self.action(BOB, req("fit_spare", 2, actor=ALICE.principal)),
        )
        self.refuse("transaction_required", lambda: store.read_scene(self.conn, ALICE))

    def test_delayed_first_delivery_and_corrupt_rollback(self):
        self.consent()
        old = req("inspect", 1, "never-delivered", epoch=1)
        self.consent(epoch=1, role=None)
        self.refuse("consent_required", lambda: self.action(ALICE, old))
        self.consent(epoch=2, role="recorder")
        self.refuse("consent_epoch_conflict", lambda: self.action(ALICE, old))
        old2 = req("inspect", 1, "another-uncommitted", epoch=3)
        self.consent(epoch=3, role="self")
        self.refuse("consent_epoch_conflict", lambda: self.action(ALICE, old2))
        before_rejoin = req("inspect", 1, "uncommitted-before-rejoin", epoch=4)
        with tx(self.conn) as c:
            c.execute(
                "DELETE FROM room_members WHERE room_id=? AND principal=?",
                (ROOM, ALICE.principal),
            )
            c.execute("UPDATE rooms SET revision=2 WHERE room_id=?", (ROOM,))
        with tx(self.conn) as c:
            c.execute(
                "INSERT INTO room_members VALUES (?,?,?)",
                (ROOM, ALICE.principal, "steward"),
            )
            c.execute("UPDATE rooms SET revision=3 WHERE room_id=?", (ROOM,))
        self.consent(room_rev=3, epoch=4)
        self.refuse("room_revision_conflict", lambda: self.action(ALICE, before_rejoin))
        self.assertEqual(1, self.view()["state"]["revision"])
        self.assertEqual((0, 1), self.counts())
        fresh = req("inspect", 1, "fresh", room_rev=3, epoch=5)
        self.action(ALICE, fresh)
        self.assertTrue(self.action(ALICE, fresh)[1])
        # Corrupt DB with a committed receipt but a valid-looking older state.
        with tx(self.conn) as c:
            c.execute(
                "UPDATE scenario_scene SET revision=1,state=?", (initial_state(SCENE),)
            )
        self.refuse("invalid_storage", lambda: self.action(ALICE, fresh))
        self.assertEqual((1, 1), self.counts())

    def test_strict_host_envelope_and_exact_bytes(self):
        self.consent()
        good = req("inspect", 1, "exact")
        obj = json.loads(good)

        def enc(**kw):
            return json.dumps({**obj, **kw}).encode("utf-8")

        self.refuse(
            "invalid_json",
            lambda: self.action(ALICE, b'{"version":"first","version":"second"}'),
        )
        self.refuse(
            "invalid_envelope",
            lambda: self.action(ALICE, enc(expected_room_revision=True)),
        )
        self.refuse(
            "invalid_envelope",
            lambda: self.action(ALICE, enc(expected_room_revision=1.0)),
        )
        self.refuse(
            "invalid_envelope",
            lambda: self.action(ALICE, enc(expected_consent_epoch=False)),
        )
        self.refuse(
            "invalid_envelope",
            lambda: self.action(ALICE, enc(expected_consent_epoch=1.0)),
        )
        self.refuse(
            "invalid_shape", lambda: self.action(ALICE, enc(actor=ALICE.principal))
        )
        # JSON dumps an actual unpaired surrogate as an escape; outer parser
        # accepts the JSON string but the inner strict UTF-8 encoding refuses it.
        self.refuse(
            "invalid_envelope",
            lambda: self.action(ALICE, enc(reducer_request=chr(0xD800))),
        )
        self.refuse("invalid_size", lambda: self.action(ALICE, b" " * 4097))
        self.refuse(
            "invalid_size", lambda: self.action(ALICE, enc(reducer_request=" " * 1025))
        )
        self.refuse(
            "invalid_json",
            lambda: self.action(
                ALICE, enc(reducer_request='{"action":"inspect","action":"test"}')
            ),
        )
        self.assertEqual((0, 1), self.counts())
        self.assertEqual(1, self.view()["state"]["revision"])
        first, replayed = self.action(ALICE, good)
        self.assertFalse(replayed)
        self.assertEqual((first, True), self.action(ALICE, good))
        reordered = json.dumps(obj, sort_keys=True).encode("utf-8")
        self.assertNotEqual(good, reordered)
        self.refuse("id_conflict", lambda: self.action(ALICE, reordered))
        # Semantically identical nested bytes but different outer formatting
        # must remain a conflict; no canonicalization of submitted envelope.
        compact = json.dumps(obj, separators=(",", ":")).encode("utf-8")
        self.refuse("id_conflict", lambda: self.action(ALICE, compact))
        self.assertEqual((1, 1), self.counts())

    def test_caps_control(self):
        self.consent()
        with mock.patch.object(store, "MAX_CONSENTS", 1):
            self.refuse("consent_capacity", lambda: self.consent(BOB))
        self.action(ALICE, req("inspect", 1))
        with mock.patch.object(store, "MAX_RECEIPTS", 1):
            self.refuse(
                "receipt_capacity",
                lambda: self.action(ALICE, req("fit_spare", 2, "op2")),
            )
            self.assertTrue(self.action(ALICE, req("inspect", 1))[1])
        self.assertEqual((1, 1), self.counts())


if __name__ == "__main__":
    unittest.main()
