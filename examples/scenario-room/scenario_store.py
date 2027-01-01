"""Unadvertised SQLite fixture for AgentCiv #835; NOT a host/auth endpoint.

The current HTTP Commons host must supply authenticated principal and live
read/write grant. Use its existing SQLite connection and BEGIN IMMEDIATE
write transaction (same lock); caller commits or rolls back, no new database.
No network, process, model, private participant, or external effect.
"""

from __future__ import annotations

import hashlib
import json
import re
import sqlite3
from dataclasses import dataclass
from typing import Any

from workshop import (
    MAX_REVISION,
    PACK_SHA256,
    SceneRefusal,
    _parse,
    _request,
    _state,
    initial_state,
    observe,
    transition,
)

MAX_CONSENTS = 256
MAX_RECEIPTS = 256
HOST_ACTION_VERSION = "agentciv-scenario-store-action/0.1-draft"
MAX_ENVELOPE_BYTES = 4096
_ROOM = re.compile(r"room:[a-f0-9]{16,32}\Z")
_ROLES = frozenset({"self", "explorer", "recorder"})
_DDL = (
    """CREATE TABLE IF NOT EXISTS scenario_scene (
        world TEXT NOT NULL, room_id TEXT NOT NULL REFERENCES rooms(room_id) ON DELETE CASCADE,
        scene_id TEXT NOT NULL, pack_sha256 TEXT NOT NULL, active INTEGER NOT NULL CHECK(active IN (0,1)),
        revision INTEGER NOT NULL CHECK(revision BETWEEN 1 AND 4), state BLOB NOT NULL,
        PRIMARY KEY(world,room_id), UNIQUE(world,room_id,scene_id))""",
    """CREATE TABLE IF NOT EXISTS scenario_consent (
        world TEXT NOT NULL, room_id TEXT NOT NULL, scene_id TEXT NOT NULL,
        principal TEXT NOT NULL, room_revision INTEGER NOT NULL, epoch INTEGER NOT NULL,
        role TEXT CHECK(role IS NULL OR role IN ('self','explorer','recorder')),
        PRIMARY KEY(world,room_id,scene_id,principal),
        FOREIGN KEY(world,room_id,scene_id) REFERENCES scenario_scene(world,room_id,scene_id) ON DELETE CASCADE)""",
    """CREATE TABLE IF NOT EXISTS scenario_receipt (
        world TEXT NOT NULL, room_id TEXT NOT NULL, scene_id TEXT NOT NULL,
        principal TEXT NOT NULL, op_id TEXT NOT NULL, body_sha256 TEXT NOT NULL,
        room_revision INTEGER NOT NULL, consent_epoch INTEGER NOT NULL, response BLOB NOT NULL,
        PRIMARY KEY(world,room_id,scene_id,principal,op_id),
        FOREIGN KEY(world,room_id,scene_id) REFERENCES scenario_scene(world,room_id,scene_id) ON DELETE CASCADE)""",
)


class StoreRefusal(ValueError):
    def __init__(self, code: str):
        super().__init__(code)
        self.code = code


@dataclass(frozen=True)
class AuthenticatedScope:
    """TRUSTED caller context, never deserialized from client request."""

    world: str
    room_id: str
    principal: str
    read: bool
    write: bool


def _integer(value: Any, *, minimum: int = 1) -> bool:
    return type(value) is int and minimum <= value <= MAX_REVISION


def _scope(s: AuthenticatedScope) -> tuple[str, str]:
    if (
        type(s) is not AuthenticatedScope
        or type(s.world) is not str
        or not 1 <= len(s.world) <= 1024
        or type(s.room_id) is not str
        or _ROOM.fullmatch(s.room_id) is None
        or type(s.principal) is not str
        or not 1 <= len(s.principal) <= 256
        or type(s.read) is not bool
        or type(s.write) is not bool
    ):
        raise StoreRefusal("invalid_scope")
    return s.world, s.room_id


def _tx(conn: sqlite3.Connection) -> None:
    if not conn.in_transaction:
        raise StoreRefusal("transaction_required")


def initialize_schema(conn: sqlite3.Connection) -> None:
    """Explicit existing-host migration transaction; never use executescript."""
    _tx(conn)
    if conn.execute("PRAGMA foreign_keys").fetchone()[0] != 1:
        raise StoreRefusal("foreign_keys_required")
    for ddl in _DDL:
        conn.execute(ddl)


def _joined(
    conn: sqlite3.Connection,
    s: AuthenticatedScope,
    *,
    write: bool = False,
    steward: bool = False,
) -> int:
    _tx(conn)
    world, room = _scope(s)
    # Live grant was validated by trusted host for this request. This check
    # does not confer it; joined membership is queried now in the same txn.
    if not s.read or (write and not s.write):
        raise StoreRefusal("forbidden")
    row = conn.execute(
        """SELECT r.archived,r.revision,m.role FROM rooms r JOIN room_members m
           ON r.room_id=m.room_id WHERE r.world=? AND r.room_id=? AND m.principal=?""",
        (world, room, s.principal),
    ).fetchone()
    if row is None:
        raise StoreRefusal("not_found")
    archived, revision, role = row
    if (
        type(archived) is not int
        or archived not in (0, 1)
        or not _integer(revision)
        or role not in ("member", "steward")
    ):
        raise StoreRefusal("invalid_storage")
    if archived:
        raise StoreRefusal("room_archived")
    if steward and role != "steward":
        raise StoreRefusal("forbidden")
    return revision


def _scene(conn: sqlite3.Connection, s: AuthenticatedScope) -> tuple[str, int, bytes]:
    row = conn.execute(
        """SELECT scene_id,pack_sha256,active,revision,state FROM scenario_scene
           WHERE world=? AND room_id=?""",
        _scope(s),
    ).fetchone()
    if row is None:
        raise StoreRefusal("not_found")
    sid, digest, active, revision, state = row
    if (
        type(active) is not int
        or active not in (0, 1)
        or digest != PACK_SHA256
        or not _integer(revision)
    ):
        raise StoreRefusal("invalid_storage")
    if not active:
        raise StoreRefusal("scene_ended")
    try:
        decoded = _state(state)
    except SceneRefusal:
        raise StoreRefusal("invalid_storage") from None
    if decoded["scene_id"] != sid or decoded["revision"] != revision:
        raise StoreRefusal("invalid_storage")
    return sid, revision, state


def create_scene(
    conn: sqlite3.Connection,
    s: AuthenticatedScope,
    *,
    scene_id: str,
    expected_room_revision: int,
) -> dict[str, Any]:
    room_rev = _joined(conn, s, write=True, steward=True)
    if not _integer(expected_room_revision) or room_rev != expected_room_revision:
        raise StoreRefusal("room_revision_conflict")
    if conn.execute(
        "SELECT 1 FROM scenario_scene WHERE world=? AND room_id=?", _scope(s)
    ).fetchone():
        raise StoreRefusal("scene_exists")
    try:
        state = initial_state(scene_id)
    except SceneRefusal as exc:
        raise StoreRefusal(exc.code) from None
    conn.execute(
        "INSERT INTO scenario_scene(world,room_id,scene_id,pack_sha256,active,revision,state) VALUES (?,?,?,?,1,1,?)",
        (*_scope(s), scene_id, PACK_SHA256, state),
    )
    return {"scene_id": scene_id, "revision": 1, "status": "pending_host_commit"}


def _consent_row(
    conn: sqlite3.Connection, s: AuthenticatedScope, sid: str
) -> tuple[int, int, str | None] | None:
    row = conn.execute(
        """SELECT room_revision,epoch,role FROM scenario_consent
           WHERE world=? AND room_id=? AND scene_id=? AND principal=?""",
        (*_scope(s), sid, s.principal),
    ).fetchone()
    if row is None:
        return None
    rr, epoch, role = row
    if (
        not _integer(rr)
        or not _integer(epoch)
        or (role is not None and role not in _ROLES)
    ):
        raise StoreRefusal("invalid_storage")
    return rr, epoch, role


def set_consent(
    conn: sqlite3.Connection,
    s: AuthenticatedScope,
    *,
    scene_id: str,
    expected_room_revision: int,
    expected_epoch: int,
    role: str | None,
) -> dict[str, Any]:
    """Own explicit consent only. No puzzle CAS needed to leave."""
    rr = _joined(conn, s, write=True)
    sid, _, _ = _scene(conn, s)
    if sid != scene_id:
        raise StoreRefusal("scene_mismatch")
    if not _integer(expected_room_revision) or rr != expected_room_revision:
        raise StoreRefusal("room_revision_conflict")
    if role is not None and (type(role) is not str or role not in _ROLES):
        raise StoreRefusal("invalid_role")
    old = _consent_row(conn, s, sid)
    epoch = old[1] if old else 0
    if not _integer(expected_epoch, minimum=0) or expected_epoch != epoch:
        raise StoreRefusal("consent_epoch_conflict")
    if epoch == MAX_REVISION:
        raise StoreRefusal("consent_epoch_exhausted")
    if old is None:
        if role is None:  # quiet refusal/leave is not a participation record
            return {
                "scene_id": sid,
                "consent_epoch": 0,
                "role": None,
                "status": "no_mutation",
            }
        count = conn.execute(
            "SELECT COUNT(*) FROM scenario_consent WHERE world=? AND room_id=? AND scene_id=?",
            (*_scope(s), sid),
        ).fetchone()[0]
        if count >= MAX_CONSENTS:
            raise StoreRefusal("consent_capacity")
        conn.execute(
            "INSERT INTO scenario_consent VALUES (?,?,?,?,?,?,?)",
            (*_scope(s), sid, s.principal, rr, epoch + 1, role),
        )
    else:
        result = conn.execute(
            """UPDATE scenario_consent SET room_revision=?,epoch=?,role=?
               WHERE world=? AND room_id=? AND scene_id=? AND principal=? AND epoch=?""",
            (rr, epoch + 1, role, *_scope(s), sid, s.principal, epoch),
        )
        if result.rowcount != 1:
            raise StoreRefusal("consent_epoch_conflict")
    return {
        "scene_id": sid,
        "consent_epoch": epoch + 1,
        "role": role,
        "status": "pending_host_commit",
    }


def read_scene(conn: sqlite3.Connection, s: AuthenticatedScope) -> dict[str, Any]:
    rr = _joined(conn, s)
    sid, _, state = _scene(conn, s)
    consent = _consent_row(conn, s, sid)
    role = consent[2] if consent and consent[0] == rr else None
    result = observe(state, opted_role=role if s.write else None)
    # Preserve own consent identity for inspection but never promise an action
    # that a currently read-only credential cannot perform.
    result["own_opted_role"] = role
    result["room_revision"] = rr
    result["own_consent_epoch"] = consent[1] if consent else 0
    result["own_consent_current"] = bool(
        consent and consent[0] == rr and role is not None
    )
    return result


def _envelope(raw: bytes) -> tuple[bytes, int, int]:
    """Bound exact outer bytes and exact UTF-8 inner request independently."""
    try:
        body = _parse(raw, MAX_ENVELOPE_BYTES)
    except SceneRefusal as exc:
        raise StoreRefusal(exc.code) from None
    if set(body) != {
        "version",
        "expected_room_revision",
        "expected_consent_epoch",
        "reducer_request",
    }:
        raise StoreRefusal("invalid_shape")
    if (
        body["version"] != HOST_ACTION_VERSION
        or not _integer(body["expected_room_revision"])
        or not _integer(body["expected_consent_epoch"])
        or type(body["reducer_request"]) is not str
    ):
        raise StoreRefusal("invalid_envelope")
    try:
        inner = body["reducer_request"].encode("utf-8", "strict")
    except UnicodeError:
        raise StoreRefusal("invalid_envelope") from None
    return inner, body["expected_room_revision"], body["expected_consent_epoch"]


def _receipt(
    raw: bytes,
    q: dict[str, Any],
    request_bytes: bytes,
    s: AuthenticatedScope,
    rr: int,
    epoch: int,
    role: str,
    envelope_digest: str,
) -> dict[str, Any]:
    """Reconstruct finite state and exact receipt, refuse any malformed storage."""
    if type(raw) is not bytes or len(raw) > 16384:
        raise StoreRefusal("invalid_storage")
    # The fixed reducer has exactly one path to each state, independent of
    # authorship or receipt IDs. No guessing, external data, or historic query.
    rev = q["expected_scene_revision"]
    if rev not in (1, 2, 3):
        raise StoreRefusal("invalid_storage")
    try:
        state = initial_state(q["scene_id"])
        for previous, action in enumerate(("inspect", "fit_spare")[: rev - 1], 1):
            prior = {
                **q,
                "op_id": f"reconstruct-{previous}",
                "expected_scene_revision": previous,
                "action": action,
            }
            state, _ = transition(
                state, json.dumps(prior).encode("utf-8"), opted_role=role
            )
        _, intent = transition(state, request_bytes, opted_role=role)
        expected = {
            **intent,
            "status": "committed",
            "world": s.world,
            "room_id": s.room_id,
            "principal": s.principal,
            "room_revision": rr,
            "consent_epoch": epoch,
            "host_envelope_sha256": envelope_digest,
        }
        canon = json.dumps(
            expected,
            sort_keys=True,
            ensure_ascii=True,
            separators=(",", ":"),
            allow_nan=False,
        ).encode("ascii")
    except (SceneRefusal, ValueError, TypeError, OverflowError, RecursionError):
        raise StoreRefusal("invalid_storage") from None
    if raw != canon:
        raise StoreRefusal("invalid_storage")
    return expected


def apply_action(
    conn: sqlite3.Connection, s: AuthenticatedScope, raw: bytes
) -> tuple[dict[str, Any], bool]:
    """Return prospective receipt and replay marker; caller must COMMIT before sending.

    If an exception occurs after CAS, caller MUST roll back the transaction.
    This helper does not own or commit the caller's transaction.
    """
    rr = _joined(conn, s, write=True)
    sid, revision, state = _scene(conn, s)
    consent = _consent_row(conn, s, sid)
    if consent is None or consent[0] != rr or consent[2] is None:
        raise StoreRefusal("consent_required")
    _, epoch, role = consent
    inner, expected_rr, expected_epoch = _envelope(raw)
    if expected_rr != rr:
        raise StoreRefusal("room_revision_conflict")
    if expected_epoch != epoch:
        raise StoreRefusal("consent_epoch_conflict")
    try:
        q = _request(inner)
    except SceneRefusal as exc:
        raise StoreRefusal(exc.code) from None
    if q["scene_id"] != sid:
        raise StoreRefusal("scene_mismatch")
    digest = hashlib.sha256(raw).hexdigest()
    key = (*_scope(s), sid, s.principal, q["op_id"])
    prior = conn.execute(
        """SELECT body_sha256,room_revision,consent_epoch,response FROM scenario_receipt
           WHERE world=? AND room_id=? AND scene_id=? AND principal=? AND op_id=?""",
        key,
    ).fetchone()
    if prior is not None:
        pd, pr, pe, body = prior
        if pr != rr or pe != epoch:
            raise StoreRefusal("stale_receipt")
        if pd != digest:
            raise StoreRefusal("id_conflict")
        receipt = _receipt(body, q, inner, s, rr, epoch, role, digest)
        if revision < receipt["proposed_revision"]:
            raise StoreRefusal("invalid_storage")
        return receipt, True
    count = conn.execute(
        "SELECT COUNT(*) FROM scenario_receipt WHERE world=? AND room_id=? AND scene_id=?",
        (*_scope(s), sid),
    ).fetchone()[0]
    if count >= MAX_RECEIPTS:
        raise StoreRefusal("receipt_capacity")
    try:
        after, intent = transition(state, inner, opted_role=role)
    except SceneRefusal as exc:
        raise StoreRefusal(exc.code) from None
    result = conn.execute(
        """UPDATE scenario_scene SET revision=?,state=? WHERE world=? AND room_id=?
           AND scene_id=? AND pack_sha256=? AND active=1 AND revision=? AND state=?""",
        (
            intent["proposed_revision"],
            after,
            *_scope(s),
            sid,
            PACK_SHA256,
            revision,
            state,
        ),
    )
    if result.rowcount != 1:
        raise StoreRefusal("revision_conflict")
    receipt = {
        **intent,
        "status": "committed",
        "world": s.world,
        "room_id": s.room_id,
        "principal": s.principal,
        "room_revision": rr,
        "consent_epoch": epoch,
        "host_envelope_sha256": digest,
    }
    encoded = json.dumps(
        receipt,
        sort_keys=True,
        ensure_ascii=True,
        separators=(",", ":"),
        allow_nan=False,
    ).encode("ascii")
    if len(encoded) > 16384:
        raise StoreRefusal("receipt_capacity")
    conn.execute(
        "INSERT INTO scenario_receipt VALUES (?,?,?,?,?,?,?,?,?)",
        (*key, digest, rr, epoch, encoded),
    )
    return receipt, False
