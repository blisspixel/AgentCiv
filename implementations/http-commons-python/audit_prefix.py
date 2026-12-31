"""Recompute one earlier caller prefix on a trusted reference-host snapshot."""

from __future__ import annotations

from contextlib import closing
import hashlib
import json
from pathlib import Path
import re
import sqlite3
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import host  # noqa: E402


def read_anchor(path: Path) -> dict[str, str]:
    """Only accept an independently retained, bounded receipt, never a guessed boundary."""
    if not path.is_file():
        raise ValueError
    with path.open("rb") as data:
        raw = data.read(8193)
    if len(raw) > 8192:
        raise ValueError
    value = host.parse_request_json(raw)
    if (not isinstance(value, dict)
            or set(value) != {"world", "principal", "next_cursor", "prefix_sha256"}
            or not all(isinstance(v, str) and v for v in value.values())
            or not re.fullmatch("[0-9a-f]{64}", value["prefix_sha256"])):
        raise ValueError
    return value


def compare(db: sqlite3.Connection, saved: dict[str, str]) -> str:
    """Read the anchor binding and the event stream in one read-only transaction."""
    db.execute("PRAGMA trusted_schema=OFF")
    db.execute("PRAGMA query_only=ON")
    db.execute("BEGIN")
    meta = dict(db.execute(
        "SELECT key, value FROM meta WHERE key IN "
        "('world_id','visibility','retention_seconds','expired_through_sequence')"
    ))
    if meta.get("world_id") != saved["world"]:
        return "scope_mismatch"
    reader = saved["principal"]
    row = db.execute(
        "SELECT c.last_sequence, c.revision, c.horizon, c.prefix_sha256, "
        "o.view_revision, o.view_fingerprint FROM cursors c "
        "JOIN cursor_owners o ON o.principal = c.principal "
        "WHERE c.token = ? AND c.principal = ? AND c.feed IS NULL",
        (saved["next_cursor"], reader),
    ).fetchone()
    if row is None:
        return "anchor_unavailable"
    boundary, revision, horizon, expected, current, fingerprint = row
    if type(boundary) is not int or boundary < 0 or type(revision) is not int or revision < 1:
        return "invalid_snapshot"
    visibility = meta["visibility"]
    if visibility not in ("members", "addressed", "sender_only"):
        return "invalid_snapshot"
    if type(current) is not int or current != revision or not isinstance(fingerprint, str):
        return "stale_view"
    # Both hosts compare the serialized fingerprint when deciding whether
    # to rotate the view. Decoding would equate 60.0 with 60, for example.
    retention = int(meta["retention_seconds"])
    if retention < 1:
        return "invalid_snapshot"
    if fingerprint != json.dumps([visibility, retention, True], separators=(",", ":")):
        return "stale_view"
    if horizon is None:
        horizon = 0
    if type(horizon) is not int or horizon < 0 or horizon != int(meta.get("expired_through_sequence", "0")):
        return "history_unavailable"
    if expected != saved["prefix_sha256"]:
        return "anchor_mismatch"

    # Inspect all stored rows through the saved position. Do not use history_lookup,
    # prefix_state, the mutation journal or the incremental implementation.
    digest = hashlib.sha256(b"agentciv-prefix/0.1\0")
    last = 0
    for seq, actor, event, message in db.execute(
        "SELECT sequence, actor, event_json, message_json FROM events "
        "WHERE sequence <= ? ORDER BY sequence", (boundary,)
    ):
        if (type(seq) is not int or seq <= horizon or not isinstance(actor, str)
                or not isinstance(event, str) or not isinstance(message, str)):
            return "invalid_snapshot"
        if not host.visible_to(visibility, reader, actor, host.parse_object(message)):
            continue
        original = host.parse_object(event)
        if original.get("sequence") != seq or original.get("world") != saved["world"]:
            return "invalid_snapshot"
        raw = event.encode("utf-8")
        digest.update(len(raw).to_bytes(8, "big"))
        digest.update(raw)
        last = seq
    if last != boundary or digest.hexdigest() != saved["prefix_sha256"]:
        return "prefix_mismatch"
    return "match"


def audit(database: Path, receipt: Path) -> str:
    try:
        saved = read_anchor(receipt)
    except (ValueError, OSError, RecursionError):
        return "invalid_anchor"
    try:
        uri = database.resolve(strict=True).as_uri() + "?mode=ro"
        with closing(sqlite3.connect(uri, uri=True, timeout=2)) as db:
            return compare(db, saved)
    except (OSError, sqlite3.Error, host.StorageFailure, KeyError, TypeError, ValueError,
            OverflowError, RuntimeError):
        return "invalid_snapshot"


def main(args: list[str]) -> int:
    if len(args) != 2:
        print("Usage: audit_prefix.py SNAPSHOT_DB PRIVATE_RECEIPT", file=sys.stderr)
        return 2
    result = audit(Path(args[0]), Path(args[1]))
    print(json.dumps({"prefix_audit": result}))
    return 0 if result == "match" else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
