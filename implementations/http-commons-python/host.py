"""Loopback HTTP Commons host.

This process implements the draft profile in PROTOCOL.md for one world.
It does not complete that profile claim, and a passing public report from
this process does not show interoperability.
"""

from __future__ import annotations

import argparse
import hashlib
import hmac
import ipaddress
import json
import math
import re
import secrets
import socket
import socketserver
import sqlite3
import sys
import threading
import time
import urllib.parse
from collections.abc import Callable
from dataclasses import dataclass
from decimal import Decimal, InvalidOperation
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import TypeGuard

JsonObject = dict[str, object]

PAGE_LIMIT = 100
MAX_CURSOR_OWNERS = 128
MAX_CURSORS_PER_OWNER = 4096
MAX_CURSOR_OWNER_BYTES = 1024
MAX_PAYLOAD_CAP = 8 * 1024 * 1024
MAX_CHARTER_BYTES = 65536
MEDIA_TOKEN = re.compile(r"^[A-Za-z0-9!#$&^_.+-]+/[A-Za-z0-9!#$&^_.+-]+$")
PROTOCOL_VERSION = "0.1-draft"
PROFILE = "http-commons/0.1-draft"
# Container nesting the Rust host's serde_json parser accepts; deeper bodies are malformed.
MAX_JSON_DEPTH = 127
MAX_CHUNK_LINE = 1024

REASONS = {
    200: "OK",
    400: "Bad Request",
    401: "Unauthorized",
    403: "Forbidden",
    404: "Not Found",
    405: "Method Not Allowed",
    409: "Conflict",
    410: "Gone",
    412: "Precondition Failed",
    413: "Payload Too Large",
    415: "Unsupported Media Type",
    422: "Unprocessable Content",
    429: "Too Many Requests",
    500: "Internal Server Error",
}


class ConfigError(Exception):
    pass


class Conflict(Exception):
    pass


class UnknownTarget(Exception):
    """The cited revision is missing, or the caller cannot see it."""


class NotAuthor(Exception):
    """A visible revision can be withdrawn only by the principal who submitted it."""


class StorageFailure(Exception):
    pass


class InvalidCursor(Exception):
    pass


class ReadForbidden(Exception):
    def __init__(self, title: str = "Read access is required") -> None:
        self.title = title


class CursorExpired(Exception):
    pass


class PrefixChanged(Exception):
    pass


class PrefixUnavailable(Exception):
    pass


class CursorCapacity(Exception):
    pass


class InvalidPrefixCondition(Exception):
    pass


class BasisChanged(Exception):
    pass


@dataclass(frozen=True)
class PrefixCondition:
    valid: bool
    sha256: str = ""
    cursor: str = ""


@dataclass(frozen=True)
class Credential:
    principal: str
    token: str
    read: bool
    write: bool


@dataclass(frozen=True)
class HostConfig:
    world_id: str
    title: str
    database_path: Path
    listen: tuple[str, int]
    visibility: str
    retention_seconds: int
    max_payload_bytes: int
    credentials: tuple[Credential, ...]
    # Optional `world.charter` file, read at startup; a changed digest appends `charter.changed`.
    charter_path: Path | None = None
    charter_media_type: str = "text/markdown"


def parse_listen(value: str) -> tuple[str, int]:
    if value.startswith("["):
        end = value.find("]")
        if end < 0 or not value[end:].startswith("]:"):
            raise ConfigError("listen address is invalid")
        host = value[1:end]
        port_text = value[end + 2 :]
    else:
        host, separator, port_text = value.rpartition(":")
        if not separator or not host:
            raise ConfigError("listen address is invalid")
    try:
        port = int(port_text)
        ipaddress.ip_address(host)
    except ValueError as error:
        raise ConfigError("listen address is invalid") from error
    if port < 0 or port > 65535:
        raise ConfigError("listen address is invalid")
    return host, port


def checked_config(config: HostConfig) -> HostConfig:
    if not config.world_id or not config.title:
        raise ConfigError("world id and title are required")
    if config.visibility not in {"sender_only", "addressed", "members"}:
        raise ConfigError("visibility is invalid")
    try:
        loopback = ipaddress.ip_address(config.listen[0]).is_loopback
    except ValueError as error:
        raise ConfigError("listen address is invalid") from error
    if not loopback:
        raise ConfigError("listen address must be loopback")
    if config.retention_seconds < 1 or config.max_payload_bytes < 1024:
        raise ConfigError("retention and payload limit are below the profile minimum")
    if config.max_payload_bytes > MAX_PAYLOAD_CAP:
        raise ConfigError("payload limit exceeds what this process will accept")
    if not config.credentials:
        raise ConfigError("at least one credential is required")
    if not config.database_path.parent.exists():
        raise ConfigError("database directory does not exist")
    if config.charter_path is not None and (
        len(config.charter_media_type) > 127 or not MEDIA_TOKEN.match(config.charter_media_type)
    ):
        raise ConfigError("charter media type must be a type/subtype token")
    principals: list[str] = []
    tokens: list[str] = []
    for credential in config.credentials:
        if (
            not credential.principal
            or not credential.token
            or (not credential.read and not credential.write)
        ):
            raise ConfigError(
                "each credential needs a principal, token, and a read or write grant"
            )
        if credential.principal in principals or credential.token in tokens:
            raise ConfigError("credentials must use distinct principals and tokens")
        principals.append(credential.principal)
        tokens.append(credential.token)
    return config


def load_config(path: Path) -> HostConfig:
    try:
        file = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, UnicodeError, json.JSONDecodeError) as error:
        raise ConfigError("configuration file could not be read") from error
    if not isinstance(file, dict):
        raise ConfigError("configuration file is not valid JSON")
    try:
        listen = parse_listen(file["listen"])
        credentials = []
        for item in file["credentials"]:
            if not isinstance(item, dict):
                raise ConfigError("configuration file is not valid JSON")
            if not isinstance(item.get("read"), bool) or not isinstance(item.get("write"), bool):
                raise ConfigError("configuration file is not valid JSON")
            if not isinstance(item.get("principal"), str) or not isinstance(item.get("token"), str):
                raise ConfigError("configuration file is not valid JSON")
            credentials.append(
                Credential(
                    principal=item["principal"],
                    token=item["token"],
                    read=item["read"],
                    write=item["write"],
                )
            )
        config = HostConfig(
            world_id=file["world_id"],
            title=file["title"],
            database_path=Path(file["database_path"]),
            listen=listen,
            visibility=file["visibility"],
            retention_seconds=file["retention_seconds"],
            max_payload_bytes=file["max_payload_bytes"],
            credentials=tuple(credentials),
            charter_path=None if file.get("charter_path") is None else Path(file["charter_path"]),
            charter_media_type=file.get("charter_media_type", "text/markdown"),
        )
    except ConfigError:
        raise
    except (KeyError, TypeError, ValueError) as error:
        raise ConfigError("configuration file is not valid JSON") from error
    if not isinstance(file["world_id"], str) or not isinstance(file["title"], str):
        raise ConfigError("configuration file is not valid JSON")
    if not isinstance(file["database_path"], str) or not isinstance(file["visibility"], str):
        raise ConfigError("configuration file is not valid JSON")
    if not isinstance(file["retention_seconds"], int) or isinstance(file["retention_seconds"], bool):
        raise ConfigError("configuration file is not valid JSON")
    if not isinstance(file["max_payload_bytes"], int) or isinstance(file["max_payload_bytes"], bool):
        raise ConfigError("configuration file is not valid JSON")
    if not isinstance(file.get("charter_path", ""), str) or not isinstance(file.get("charter_media_type", ""), str):
        raise ConfigError("configuration file is not valid JSON")
    return checked_config(config)


def message_error(record: object) -> str | None:
    """Return a profile error code, or None when the record is a message.

    A present but unsupported protocol_version or type is reported before
    other schema failures. A missing world is an invalid record. A present
    world string is checked against the host afterward.
    """

    if not isinstance(record, dict):
        return "invalid_record"
    version = record.get("protocol_version")
    if isinstance(version, str) and version != PROTOCOL_VERSION:
        return "unsupported_version"
    kind = record.get("type")
    if isinstance(kind, str) and kind != "message":
        return "unsupported_record_type"
    required = ("protocol_version", "type", "id", "world", "from", "to", "body")
    if any(key not in record for key in required):
        return "invalid_record"
    if version != PROTOCOL_VERSION or kind != "message":
        return "invalid_record"
    if not _nonempty_string(record.get("id")):
        return "invalid_record"
    if not _nonempty_string(record.get("world")) or not _nonempty_string(record.get("from")):
        return "invalid_record"
    recipients = record.get("to")
    if not isinstance(recipients, list) or not recipients:
        return "invalid_record"
    seen: list[str] = []
    for recipient in recipients:
        if not _nonempty_string(recipient) or recipient in seen:
            return "invalid_record"
        seen.append(recipient)
    if not isinstance(record.get("body"), dict):
        return "invalid_record"
    return None


def collaboration_error(record: object, raw: bytes | None = None) -> str | None:
    """Return a profile error code, or None when the record is a collaboration act."""

    if not isinstance(record, dict):
        return "invalid_record"
    version = record.get("protocol_version")
    if isinstance(version, str) and version != PROTOCOL_VERSION:
        return "unsupported_version"
    kind = record.get("type")
    if isinstance(kind, str) and kind not in {
        "artifact_revision",
        "objection",
        "decline",
        "withdrawal",
    }:
        return "unsupported_record_type"
    if kind not in {"artifact_revision", "objection", "decline", "withdrawal"}:
        return "invalid_record"
    if version != PROTOCOL_VERSION:
        return "invalid_record"
    if not _nonempty_string(record.get("id")) or not _nonempty_string(record.get("world")):
        return "invalid_record"
    if not _nonempty_string(record.get("from")):
        return "invalid_record"
    if raw is not None and not exact_citation_revision(raw):
        return "invalid_record"
    if kind == "artifact_revision":
        if "revision" in record:
            return "invalid_record"
        if not _nonempty_string(record.get("artifact_id")) or not _nonempty_string(
            record.get("media_type")
        ):
            return "invalid_record"
        if not _audience(record.get("to")) or not isinstance(record.get("body"), dict):
            return "invalid_record"
        if "continuity_note" in record and not _note_shape(record.get("continuity_note")):
            return "invalid_record"
        if "derived_from" in record and not _citation_shape(record.get("derived_from")):
            return "invalid_record"
        if "supersedes" in record and not _supersedes_shape(record.get("supersedes"), raw):
            return "invalid_record"
        if "addresses_objection" in record and not _objection_references_shape(
            record.get("addresses_objection")
        ):
            return "invalid_record"
        if "basis" in record and not _basis_shape(record.get("basis")):
            return "invalid_record"
        return None
    if kind in {"objection", "decline"}:
        if not _nonempty_string(record.get("artifact_id")) or not _nonempty_string(
            record.get("target_from")
        ):
            return "invalid_record"
        if not _positive_revision(record.get("revision")):
            return "invalid_record"
        if not _audience(record.get("to")) or not isinstance(record.get("body"), dict):
            return "invalid_record"
        return None
    if not _nonempty_string(record.get("artifact_id")) or not _nonempty_string(
        record.get("target_from")
    ):
        return "invalid_record"
    if not _positive_revision(record.get("revision")):
        return "invalid_record"
    body = record.get("body")
    if "body" in record and not isinstance(body, dict):
        return "invalid_record"
    return None


def invalid_record_title(record: object) -> str:
    """Fixed hints only; validators decide acceptance, with no reflected values."""
    if not isinstance(record, dict):
        return "Invalid record: check /protocol_version"
    for field in ("protocol_version", "type", "id", "world", "from"):
        if not _nonempty_string(record.get(field)):
            return f"Invalid record: check /{field}"
    if record.get("type") != "withdrawal":
        if not isinstance(record.get("body"), dict):
            return "Invalid record: check /body"
        if not _audience(record.get("to")):
            return "Invalid record: check /to"
    if record.get("type") == "artifact_revision" and "revision" in record:
        return "Invalid record: /revision is host-assigned"
    return "Invalid record: check required fields and their declared types"


def _audience(value: object) -> bool:
    if not isinstance(value, list) or not value:
        return False
    seen: list[str] = []
    for recipient in value:
        if not _nonempty_string(recipient) or recipient in seen:
            return False
        seen.append(recipient)
    return True


def _positive_revision(value: object) -> bool:
    return (isinstance(value, (int, float)) and not isinstance(value, bool)
            and 1 <= value <= 9_007_199_254_740_991
            and (isinstance(value, int) or value.is_integer()))


def exact_citation_revision(raw: bytes) -> bool:
    """Check only the known citation lexeme, never return reconstructed submitted data."""
    try:
        record: object = json.loads(raw, parse_float=Decimal, parse_int=Decimal,
                                   parse_constant=_reject_constant)
        if not isinstance(record, dict):
            return False
        if record.get("type") == "artifact_revision":
            if "derived_from" not in record:
                return True
            citation = record.get("derived_from")
            if not isinstance(citation, dict):
                return False
        else:
            citation = record
        revision = citation.get("revision")
        return (isinstance(revision, Decimal) and revision.is_finite()
                and 1 <= revision <= 9_007_199_254_740_991
                and revision == revision.to_integral_value())
    except (ValueError, InvalidOperation, OverflowError, RecursionError):
        return False


def exact_supersedes_revisions(raw: bytes) -> list[int] | None:
    """Exact integer keys for each `supersedes` revision, or None when any lexeme is inexact."""
    try:
        record: object = json.loads(raw, parse_float=Decimal, parse_int=Decimal,
                                   parse_constant=_reject_constant)
        if not isinstance(record, dict):
            return None
        items = record.get("supersedes")
        if not isinstance(items, list):
            return None
        revisions: list[int] = []
        for item in items:
            if not isinstance(item, dict):
                return None
            revision = item.get("revision")
            if not (isinstance(revision, Decimal) and revision.is_finite()
                    and 1 <= revision <= 9_007_199_254_740_991
                    and revision == revision.to_integral_value()):
                return None
            revisions.append(int(revision))
        return revisions
    except (ValueError, InvalidOperation, OverflowError, RecursionError):
        return None


REFERENCE_LIMIT = 16


def _supersedes_shape(value: object, raw: bytes | None) -> bool:
    """`collaboration.references` superseded revisions: 1 to 16 closed, distinct tuples."""
    if not isinstance(value, list) or not 1 <= len(value) <= REFERENCE_LIMIT:
        return False
    for item in value:
        if not isinstance(item, dict) or set(item) != {"from", "artifact_id", "revision"}:
            return False
        if not _citation_shape(item):
            return False
    if raw is None:
        revisions = [int(item["revision"]) for item in value]
    else:
        exact = exact_supersedes_revisions(raw)
        if exact is None or len(exact) != len(value):
            return False
        revisions = exact
    keys = {(item["from"], item["artifact_id"], revision) for item, revision in zip(value, revisions)}
    return len(keys) == len(value)


def _objection_references_shape(value: object) -> bool:
    """`collaboration.references` addressed objections: 1 to 16 distinct event ids."""
    if not isinstance(value, list) or not 1 <= len(value) <= REFERENCE_LIMIT:
        return False
    seen: set[str] = set()
    for item in value:
        if not isinstance(item, dict) or set(item) != {"event_id"}:
            return False
        event_id = item.get("event_id")
        if not _nonempty_string(event_id) or event_id in seen:
            return False
        seen.add(event_id)
    return True


def _basis_shape(value: object) -> bool:
    """`collaboration.basis`: a lowercase checkpoint root and a plain positive integer size.

    This host publishes no checkpoints, so the basis is stored as the author's claim.
    """
    if not isinstance(value, dict) or set(value) != {"checkpoint_root_sha256", "max_sequence"}:
        return False
    root = value.get("checkpoint_root_sha256")
    size = value.get("max_sequence")
    return (isinstance(root, str) and len(root) == 64 and all(ch in "0123456789abcdef" for ch in root)
            and isinstance(size, int) and not isinstance(size, bool) and 1 <= size <= 9_007_199_254_740_991)


def _note_shape(value: object) -> bool:
    if not isinstance(value, dict):
        return False
    aim = value.get("aim")
    hint = value.get("resume_hint")
    return (
        isinstance(aim, str)
        and isinstance(hint, str)
        and 1 <= len(aim) <= 1024
        and 1 <= len(hint) <= 1024
    )


def _citation_shape(value: object) -> bool:
    if not isinstance(value, dict):
        return False
    return (
        _nonempty_string(value.get("from"))
        and _nonempty_string(value.get("artifact_id"))
        and _positive_revision(value.get("revision"))
    )


def _nonempty_string(value: object) -> TypeGuard[str]:
    return isinstance(value, str) and bool(value)


def unix_to_rfc3339(unix: int) -> str:
    return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(unix))


def _rollback(connection: sqlite3.Connection) -> None:
    if connection.in_transaction:
        connection.execute("ROLLBACK")


def _fingerprint(visibility: str, retention_seconds: int, grants: tuple[Credential, ...]) -> str:
    lines = [visibility, str(retention_seconds)]
    ordered = sorted(grants, key=lambda item: item.principal)
    for credential in ordered:
        lines.append(
            f"{credential.principal} {int(credential.read)} {int(credential.write)}"
        )
    return "\n".join(lines)


def as_object(value: object) -> JsonObject | None:
    if not isinstance(value, dict):
        return None
    parsed: JsonObject = {}
    for key, item in value.items():
        if not isinstance(key, str):
            return None
        parsed[key] = item
    return parsed


class MalformedJson(ValueError):
    pass


def _finite_float(text: str) -> float:
    value = float(text)
    if not math.isfinite(value):
        raise MalformedJson
    return value


def _bounded_int(text: str) -> int:
    value = int(text)
    # The Rust host keeps integers exact only within i64 or u64, and refuses the rest.
    if not -(2**63) <= value <= 2**64 - 1:
        raise MalformedJson
    return value


def _reject_constant(text: str) -> object:
    raise MalformedJson


def _unique_object_pairs(pairs: list[tuple[str, object]]) -> JsonObject:
    result: JsonObject = {}
    for key, value in pairs:
        if key in result:
            raise MalformedJson
        result[key] = value
    return result


def _well_formed(value: object, depth: int) -> bool:
    if isinstance(value, str):
        try:
            value.encode("utf-8")
        except UnicodeEncodeError:
            return False
        return True
    if isinstance(value, list):
        return depth <= MAX_JSON_DEPTH and all(_well_formed(item, depth + 1) for item in value)
    if isinstance(value, dict):
        return depth <= MAX_JSON_DEPTH and all(
            _well_formed(key, depth) and _well_formed(item, depth + 1) for key, item in value.items()
        )
    return True


def parse_request_json(body: bytes) -> object:
    """Parse a request body as strict UTF-8 JSON that every in-repository host accepts alike.

    Duplicate object keys, non-finite or out-of-range numbers, NaN-style literals, lone
    surrogates, and nesting deeper than the Rust host allows are malformed, so no stored
    event can later make a strict reader fail on an event page.
    """
    try:
        value: object = json.loads(
            body.decode("utf-8"),
            parse_float=_finite_float,
            parse_int=_bounded_int,
            parse_constant=_reject_constant,
            object_pairs_hook=_unique_object_pairs,
        )
    except (ValueError, OverflowError, RecursionError):
        raise MalformedJson from None
    if not _well_formed(value, 1):
        raise MalformedJson
    return value


def parse_object(raw: str | bytes) -> JsonObject:
    try:
        parsed: object = json.loads(raw)
    except json.JSONDecodeError as error:
        raise StorageFailure from error
    found = as_object(parsed)
    if found is None:
        raise StorageFailure
    return found


def listen_pair(address: object) -> tuple[str, int]:
    if not isinstance(address, tuple) or len(address) < 2:
        raise StorageFailure
    host = address[0]
    port = address[1]
    if isinstance(host, bytearray):
        host = bytes(host)
    if isinstance(host, bytes):
        try:
            host = host.decode("ascii")
        except UnicodeDecodeError as error:
            raise StorageFailure from error
    if not isinstance(host, str) or isinstance(port, bool) or not isinstance(port, int):
        raise StorageFailure
    return host, port


def http_origin(address: object) -> str:
    host, port = listen_pair(address)
    if ":" in host:
        return f"http://[{host}]:{port}"
    return f"http://{host}:{port}"


def _wall_time() -> int:
    return int(time.time())


def visible_to(visibility: str, principal: str, actor: str, message: JsonObject) -> bool:
    # An empty actor marks an operator event such as `charter.changed`; every reader sees it.
    if not actor:
        return True
    if visibility == "members":
        return True
    if visibility == "sender_only":
        return actor == principal
    if actor == principal:
        return True
    recipients = message.get("to")
    if not isinstance(recipients, list):
        return False
    return any(recipient == principal for recipient in recipients)


class Store:
    def __init__(self, config: HostConfig) -> None:
        self.config = config
        self.clock: Callable[[], int] = _wall_time
        self._lock = threading.Lock()
        self._sync_policy()
        self._sync_charter()

    def _read_charter(self) -> bytes | None:
        path = self.config.charter_path
        if path is None:
            return None
        try:
            with path.open("rb") as handle:
                data = handle.read(MAX_CHARTER_BYTES + 1)
        except OSError as error:
            raise ConfigError("charter file could not be read") from error
        if not data or len(data) > MAX_CHARTER_BYTES:
            raise ConfigError("charter file must hold 1 to 65536 bytes")
        return data

    def _sync_charter(self) -> bool:
        """Record the operator's current charter; append `charter.changed` only on a change."""
        data = self._read_charter()
        media = self.config.charter_media_type if data is not None else ""
        digest = hashlib.sha256(data).hexdigest() if data is not None else ""
        with self._lock:
            connection = self._connect()
            try:
                connection.execute("BEGIN IMMEDIATE")
                stored = self._meta(connection, "charter_sha256")
                stored_media = self._meta(connection, "charter_media_type") or ""
                if (stored is None and data is None) or (stored == digest and stored_media == media):
                    connection.execute("COMMIT")
                    return False
                version = int(self._meta(connection, "charter_version") or "0") + 1
                previous = stored or None
                if data is not None:
                    connection.execute(
                        "INSERT OR IGNORE INTO charters (sha256, media_type, bytes) VALUES (?, ?, ?)",
                        (digest, media, data),
                    )
                now = self.clock()
                timestamp = unix_to_rfc3339(now)
                sequence = int(connection.execute("SELECT COALESCE(MAX(sequence), 0) + 1 FROM events").fetchone()[0])
                event_id = "event:" + secrets.token_hex(16)
                body: JsonObject = {"charter": {
                    "sha256": digest or None,
                    "previous_sha256": previous,
                    "version": version,
                    "media_type": media or None,
                    "byte_length": len(data) if data is not None else None,
                }}
                event: JsonObject = {
                    "protocol_version": PROTOCOL_VERSION, "type": "event", "id": event_id,
                    "world": self.config.world_id, "sequence": sequence, "timestamp": timestamp,
                    "kind": "charter.changed", "actor": None, "body": body,
                }
                connection.execute(
                    """
                    INSERT INTO events (sequence, event_id, actor, event_json, message_json, created_unix)
                    VALUES (?, ?, '', ?, '{}', ?)
                    """,
                    (sequence, event_id, json.dumps(event, ensure_ascii=False, separators=(",", ":"), allow_nan=False), now),
                )
                self._record_change(connection, sequence, "recorded", now)
                for key, value in (("charter_sha256", digest), ("charter_media_type", media),
                                   ("charter_version", str(version)), ("charter_previous_sha256", previous or ""),
                                   ("charter_changed_at", timestamp)):
                    self._put_meta(connection, key, value)
                connection.execute("COMMIT")
                return True
            except sqlite3.Error as error:
                _rollback(connection)
                raise StorageFailure from error
            finally:
                connection.close()

    def charter_descriptor(self) -> JsonObject | None:
        """The descriptor's `charter` object, or None when no charter was ever configured."""
        with self._lock:
            connection = self._connect()
            try:
                version = self._meta(connection, "charter_version")
                if version is None:
                    return None
                def text(key: str) -> str | None:
                    return self._meta(connection, key) or None
                return {"sha256": text("charter_sha256"), "media_type": text("charter_media_type"),
                        "version": int(version), "previous_sha256": text("charter_previous_sha256"),
                        "changed_at": text("charter_changed_at")}
            finally:
                connection.close()

    def charter_bytes(self, digest: str | None) -> tuple[str, str, bytes] | None:
        """(sha256, media type, bytes) for one digest, or for the current charter."""
        with self._lock:
            connection = self._connect()
            try:
                wanted = digest if digest is not None else self._meta(connection, "charter_sha256")
                if not wanted:
                    return None
                row = connection.execute(
                    "SELECT sha256, media_type, bytes FROM charters WHERE sha256 = ?", (wanted,)
                ).fetchone()
                if row is None:
                    return None
                return str(row["sha256"]), str(row["media_type"]), bytes(row["bytes"])
            finally:
                connection.close()

    def _connect(self) -> sqlite3.Connection:
        connection = sqlite3.connect(self.config.database_path, timeout=5, isolation_level=None)
        connection.row_factory = sqlite3.Row
        connection.execute("PRAGMA journal_mode=WAL").fetchall()
        connection.execute("PRAGMA synchronous=FULL").fetchall()
        connection.execute("PRAGMA busy_timeout=5000")
        return connection

    def _sync_policy(self) -> None:
        with self._lock:
            connection = self._connect()
            try:
                # executescript commits, so schema setup stays outside the policy transaction.
                self._migrate(connection)
                connection.execute("BEGIN IMMEDIATE")
                stored_world = self._meta(connection, "world_id")
                if stored_world is None:
                    self._put_meta(connection, "world_id", self.config.world_id)
                elif stored_world != self.config.world_id:
                    raise ConfigError("database belongs to a different world")
                connection.execute("INSERT OR IGNORE INTO cursor_owners(principal) SELECT DISTINCT principal FROM cursors")
                if int(connection.execute("SELECT COUNT(*) FROM cursor_owners").fetchone()[0]) > MAX_CURSOR_OWNERS:
                    raise CursorCapacity
                for credential in self.config.credentials:
                    self._admit_cursor_owner(connection, credential.principal)
                current = _fingerprint(
                    self.config.visibility,
                    self.config.retention_seconds,
                    self.config.credentials,
                )
                stored = self._meta(connection, "policy_fingerprint")
                revision_text = self._meta(connection, "policy_revision")
                revision = int(revision_text) if revision_text else 0
                if stored != current:
                    revision += 1
                    self._put_meta(connection, "policy_fingerprint", current)
                    self._put_meta(connection, "policy_revision", str(revision))
                    self._put_meta(connection, "visibility", self.config.visibility)
                    self._put_meta(
                        connection, "retention_seconds", str(self.config.retention_seconds)
                    )
                owners = connection.execute("SELECT principal, view_revision, view_fingerprint FROM cursor_owners").fetchall()
                for owner in owners:
                    principal = str(owner["principal"])
                    read = any(item.principal == principal and item.read for item in self.config.credentials)
                    view = json.dumps([self.config.visibility, self.config.retention_seconds, read], separators=(",", ":"))
                    previous = owner["view_revision"]
                    generation = revision if previous is None else int(previous) + int(owner["view_fingerprint"] != view)
                    connection.execute("UPDATE cursor_owners SET view_revision = ?, view_fingerprint = ? WHERE principal = ?", (generation, view, principal))
                connection.execute("COMMIT")
            except CursorCapacity as error:
                _rollback(connection)
                raise ConfigError("persistent cursor owner capacity is exhausted or an owner exceeds 1024 bytes") from error
            except ConfigError:
                _rollback(connection)
                raise
            except sqlite3.Error as error:
                _rollback(connection)
                raise StorageFailure from error
            finally:
                connection.close()

    def _migrate(self, connection: sqlite3.Connection) -> None:
        connection.executescript(
            """
            CREATE TABLE IF NOT EXISTS meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS events (
                sequence INTEGER PRIMARY KEY,
                event_id TEXT NOT NULL UNIQUE,
                actor TEXT NOT NULL,
                event_json TEXT NOT NULL,
                message_json TEXT NOT NULL,
                created_unix INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS retries (
                principal TEXT NOT NULL,
                message_id TEXT NOT NULL,
                request_bytes BLOB NOT NULL,
                receipt_json TEXT NOT NULL,
                created_unix INTEGER NOT NULL,
                PRIMARY KEY (principal, message_id)
            );
            CREATE TABLE IF NOT EXISTS cursors (
                token TEXT PRIMARY KEY,
                principal TEXT NOT NULL,
                last_sequence INTEGER NOT NULL,
                revision INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS cursor_boundaries
                ON cursors(principal, revision, last_sequence);
            CREATE TABLE IF NOT EXISTS cursor_owners (principal TEXT PRIMARY KEY);
            CREATE TABLE IF NOT EXISTS charters (
                sha256 TEXT PRIMARY KEY,
                media_type TEXT NOT NULL,
                bytes BLOB NOT NULL
            );
            CREATE TABLE IF NOT EXISTS changes (
                change_seq INTEGER PRIMARY KEY AUTOINCREMENT,
                event_sequence INTEGER NOT NULL,
                change TEXT NOT NULL,
                changed_unix INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS change_events ON changes(event_sequence, change);
            CREATE INDEX IF NOT EXISTS artifact_chains
                ON events(actor, json_extract(message_json, '$.artifact_id'), json_extract(message_json, '$.revision'))
                WHERE json_extract(message_json, '$.type') = 'artifact_revision';
            """
        )

        for table, column, kind in (("cursors", "prefix_sha256", "TEXT"), ("cursor_owners", "view_revision", "INTEGER"), ("cursor_owners", "view_fingerprint", "TEXT"), ("cursors", "feed", "TEXT")):
            columns = {str(row["name"]) for row in connection.execute(f"PRAGMA table_info({table})")}
            if column not in columns:
                connection.execute(f"ALTER TABLE {table} ADD COLUMN {column} {kind}")
        # A history written before the change stream gets one `recorded` row per event, in
        # sequence order and stamped with the event's own time, then one row per current
        # tombstone stamped now, because the removal time was not kept. Idempotent.
        connection.execute(
            """
            INSERT INTO changes (event_sequence, change, changed_unix)
            SELECT sequence, 'recorded', created_unix FROM events
            WHERE NOT EXISTS (SELECT 1 FROM changes WHERE event_sequence = events.sequence AND change = 'recorded')
            ORDER BY sequence
            """
        )
        connection.execute(
            """
            INSERT INTO changes (event_sequence, change, changed_unix)
            SELECT sequence, CASE json_extract(event_json, '$.kind') WHEN 'artifact.withdrawn' THEN 'withdrawn' ELSE 'redacted' END, ?
            FROM events WHERE json_extract(event_json, '$.kind') IN ('artifact.withdrawn', 'event.redacted')
              AND NOT EXISTS (SELECT 1 FROM changes WHERE event_sequence = events.sequence AND change <> 'recorded')
            ORDER BY sequence
            """,
            (self.clock(),),
        )

    def submit(
        self,
        principal: str,
        body: bytes,
        *,
        condition: PrefixCondition | None = None,
    ) -> JsonObject:
        with self._lock:
            connection = self._connect()
            try:
                connection.execute("BEGIN IMMEDIATE")
                receipt = self._submit(connection, principal, body, condition)
                connection.execute("COMMIT")
                return receipt
            except (
                Conflict,
                InvalidPrefixCondition,
                CursorExpired,
                PrefixUnavailable,
                BasisChanged,
                StorageFailure,
            ):
                _rollback(connection)
                raise
            except (sqlite3.Error, ValueError) as error:
                _rollback(connection)
                raise StorageFailure from error
            finally:
                connection.close()

    def _submit(
        self,
        connection: sqlite3.Connection,
        principal: str,
        body: bytes,
        condition: PrefixCondition | None = None,
    ) -> JsonObject:
        message = parse_object(body)
        message_id = message.get("id")
        if not _nonempty_string(message_id):
            raise StorageFailure
        now = self.clock()
        retention = int(self._required_meta(connection, "retention_seconds"))
        saved = connection.execute(
            """
            SELECT request_bytes, receipt_json, created_unix
            FROM retries WHERE principal = ? AND message_id = ?
            """,
            (principal, message_id),
        ).fetchone()
        if saved is not None:
            # Half-open window: [created, created + retention).
            if saved["created_unix"] + retention > now:
                if bytes(saved["request_bytes"]) == body:
                    return parse_object(str(saved["receipt_json"]))
                raise Conflict
            connection.execute(
                "DELETE FROM retries WHERE principal = ? AND message_id = ?",
                (principal, message_id),
            )
        if condition is not None:
            self._check_prefix_condition(connection, principal, condition)
        sequence_row = connection.execute(
            "SELECT COALESCE(MAX(sequence), 0) + 1 FROM events"
        ).fetchone()
        if sequence_row is None:
            raise StorageFailure
        sequence = int(sequence_row[0])
        event_id = "event:" + secrets.token_hex(16)
        try:
            timestamp = unix_to_rfc3339(now)
        except (OverflowError, OSError, ValueError) as error:
            raise StorageFailure from error
        event: JsonObject = {
            "protocol_version": PROTOCOL_VERSION,
            "type": "event",
            "id": event_id,
            "world": self.config.world_id,
            "sequence": sequence,
            "timestamp": timestamp,
            "kind": "message.recorded",
            "actor": principal,
            "body": {"message": message},
        }
        receipt: JsonObject = {
            "protocol_version": PROTOCOL_VERSION,
            "type": "receipt",
            "world": self.config.world_id,
            "record_id": message_id,
            "event_id": event_id,
            "sequence": sequence,
            "status": "recorded",
        }
        connection.execute(
            """
            INSERT INTO events (sequence, event_id, actor, event_json, message_json, created_unix)
            VALUES (?, ?, ?, ?, ?, ?)
            """,
            (
                sequence,
                event_id,
                principal,
                json.dumps(event, ensure_ascii=False, separators=(",", ":"), allow_nan=False),
                json.dumps(message, ensure_ascii=False, separators=(",", ":"), allow_nan=False),
                now,
            ),
        )
        self._record_change(connection, sequence, "recorded", now)
        connection.execute(
            """
            INSERT INTO retries (principal, message_id, request_bytes, receipt_json, created_unix)
            VALUES (?, ?, ?, ?, ?)
            """,
            (
                principal,
                message_id,
                body,
                json.dumps(receipt, ensure_ascii=False, separators=(",", ":"), allow_nan=False),
                now,
            ),
        )
        return receipt

    def collaborate(
        self,
        principal: str,
        body: bytes,
        *,
        can_read: bool = True,
        condition: PrefixCondition | None = None,
    ) -> JsonObject:
        """Without a read grant a principal sees only its own records, as in an event read."""
        with self._lock:
            connection = self._connect()
            try:
                connection.execute("BEGIN IMMEDIATE")
                receipt = self._collaborate(connection, principal, body, can_read, condition)
                connection.execute("COMMIT")
                return receipt
            except (
                Conflict,
                UnknownTarget,
                NotAuthor,
                InvalidPrefixCondition,
                CursorExpired,
                PrefixUnavailable,
                BasisChanged,
                StorageFailure,
            ):
                _rollback(connection)
                raise
            except (sqlite3.Error, ValueError) as error:
                _rollback(connection)
                raise StorageFailure from error
            finally:
                connection.close()

    def _collaborate(
        self,
        connection: sqlite3.Connection,
        principal: str,
        body: bytes,
        can_read: bool,
        condition: PrefixCondition | None = None,
    ) -> JsonObject:
        record = parse_object(body)
        if not exact_citation_revision(body):
            raise StorageFailure
        if "supersedes" in record and exact_supersedes_revisions(body) is None:
            raise StorageFailure
        record_id = record.get("id")
        if not _nonempty_string(record_id):
            raise StorageFailure
        now = self.clock()
        retention = int(self._required_meta(connection, "retention_seconds"))
        saved = connection.execute(
            """
            SELECT request_bytes, receipt_json, created_unix
            FROM retries WHERE principal = ? AND message_id = ?
            """,
            (principal, record_id),
        ).fetchone()
        if (
            saved is not None
            and saved["created_unix"] + retention > now
            and bytes(saved["request_bytes"]) == body
        ):
            return parse_object(str(saved["receipt_json"]))
        if condition is not None:
            if saved is not None and saved["created_unix"] + retention > now:
                raise Conflict
            self._check_prefix_condition(connection, principal, condition)
        self._ensure_collaboration_target(connection, principal, can_read, record)
        if saved is not None and saved["created_unix"] + retention > now:
            raise Conflict
        if saved is not None:
            connection.execute(
                "DELETE FROM retries WHERE principal = ? AND message_id = ?",
                (principal, record_id),
            )
        kind = record.get("type")
        receipt: JsonObject
        if kind == "artifact_revision":
            citation = as_object(record.get("derived_from"))
            if citation is not None:
                self._require_visible_revision(connection, principal, can_read, citation, cited_by="from")
            artifact_id = record.get("artifact_id")
            if not _nonempty_string(artifact_id):
                raise StorageFailure
            stored = dict(record)
            stored["revision"] = self._next_revision(connection, principal, artifact_id)
            receipt = self._insert_collaboration(
                connection, principal, stored, "artifact.recorded", "artifact_revision", now
            )
            receipt["artifact_id"] = stored["artifact_id"]
            receipt["revision"] = stored["revision"]
        elif isinstance(kind, str) and kind in {"objection", "decline"}:
            self._require_visible_revision(connection, principal, can_read, record, cited_by="target_from")
            recorded = "objection.recorded" if kind == "objection" else "decline.recorded"
            receipt = self._insert_collaboration(
                connection, principal, record, recorded, kind, now
            )
        elif kind == "withdrawal":
            row = self._require_visible_revision(connection, principal, can_read, record, cited_by="target_from"
            )
            if row["actor"] != principal:
                raise NotAuthor
            event = parse_object(str(row["event_json"]))
            event["kind"] = "artifact.withdrawn"
            event["body"] = {}
            connection.execute(
                "UPDATE events SET event_json = ? WHERE sequence = ?",
                (json.dumps(event, ensure_ascii=False, separators=(",", ":"), allow_nan=False), int(row["sequence"])),
            )
            self._record_change(connection, int(row["sequence"]), "withdrawn", now)
            receipt = {
                "protocol_version": PROTOCOL_VERSION,
                "type": "receipt",
                "world": self.config.world_id,
                "record_id": record_id,
                "event_id": row["event_id"],
                "sequence": int(row["sequence"]),
                "status": "recorded",
            }
        else:
            raise StorageFailure
        connection.execute(
            """
            INSERT INTO retries (principal, message_id, request_bytes, receipt_json, created_unix)
            VALUES (?, ?, ?, ?, ?)
            """,
            (
                principal,
                record_id,
                body,
                json.dumps(receipt, ensure_ascii=False, separators=(",", ":"), allow_nan=False),
                now,
            ),
        )
        return receipt

    def _ensure_collaboration_target(
        self, connection: sqlite3.Connection, principal: str, can_read: bool, record: JsonObject
    ) -> None:
        kind = record.get("type")
        if kind == "artifact_revision":
            citation = as_object(record.get("derived_from"))
            if citation is not None:
                self._require_visible_revision(connection, principal, can_read, citation, cited_by="from")
            self._require_visible_references(connection, principal, can_read, record)
            return
        if kind in {"objection", "decline"}:
            self._require_visible_revision(connection, principal, can_read, record, cited_by="target_from")
            return
        if kind == "withdrawal":
            row = self._require_visible_revision(connection, principal, can_read, record, cited_by="target_from"
            )
            if row["actor"] != principal:
                raise NotAuthor
            return
        raise StorageFailure

    def _require_visible_references(
        self, connection: sqlite3.Connection, principal: str, can_read: bool, record: JsonObject
    ) -> None:
        """Check `collaboration.references` targets without changing them.

        Missing, hidden, and wrong-kind targets all raise the same UnknownTarget.
        """
        superseded = record.get("supersedes")
        if isinstance(superseded, list):
            for item in superseded:
                citation = as_object(item)
                if citation is None:
                    raise StorageFailure
                self._require_visible_revision(connection, principal, can_read, citation, cited_by="from")
        addressed = record.get("addresses_objection")
        if isinstance(addressed, list):
            for item in addressed:
                reference = as_object(item)
                if reference is None or not _nonempty_string(reference.get("event_id")):
                    raise StorageFailure
                self._require_visible_objection(connection, principal, can_read, str(reference["event_id"]))

    def _require_visible_objection(
        self, connection: sqlite3.Connection, principal: str, can_read: bool, event_id: str
    ) -> None:
        row = connection.execute(
            "SELECT actor, event_json, message_json FROM events WHERE event_id = ?", (event_id,)
        ).fetchone()
        if row is None:
            raise UnknownTarget
        if parse_object(str(row["event_json"])).get("kind") != "objection.recorded":
            raise UnknownTarget
        actor = row["actor"]
        if not isinstance(actor, str):
            raise UnknownTarget
        visibility = self._required_meta(connection, "visibility")
        record = parse_object(str(row["message_json"]))
        if not (visible_to(visibility, principal, actor, record) if can_read else actor == principal):
            raise UnknownTarget

    def _artifact_rows(self, connection: sqlite3.Connection, author: object, artifact_id: object,
                       revision: object) -> list[sqlite3.Row]:
        return connection.execute(
            """
            SELECT sequence, event_id, actor, event_json, message_json
            FROM events WHERE json_extract(message_json, '$.type') = 'artifact_revision'
              AND actor = ? AND json_extract(message_json, '$.artifact_id') = ?
              AND json_extract(message_json, '$.revision') = ? ORDER BY sequence ASC
            """, (author, artifact_id, revision),
        ).fetchall()

    def _next_revision(self, connection: sqlite3.Connection, principal: str, artifact_id: str) -> int:
        row = connection.execute("""
            SELECT COALESCE(MAX(json_extract(message_json, '$.revision')), 0) FROM events
            WHERE json_extract(message_json, '$.type') = 'artifact_revision'
              AND actor = ? AND json_extract(message_json, '$.artifact_id') = ?
            """, (principal, artifact_id)).fetchone()
        return int(row[0]) + 1

    def _require_visible_revision(
        self,
        connection: sqlite3.Connection,
        principal: str,
        can_read: bool,
        citation: JsonObject,
        cited_by: str,
    ) -> sqlite3.Row:
        target_from = citation.get(cited_by)
        artifact_id = citation.get("artifact_id")
        revision_value = citation.get("revision")
        if not isinstance(revision_value, (int, float)) or not _positive_revision(revision_value):
            raise StorageFailure
        revision = int(revision_value)
        visibility = self._required_meta(connection, "visibility")
        for row in self._artifact_rows(connection, target_from, artifact_id, revision):
            event = parse_object(str(row["event_json"]))
            record = parse_object(str(row["message_json"]))
            if event.get("kind") not in {"artifact.recorded", "artifact.withdrawn"}:
                continue
            if (
                record.get("from") != target_from
                or record.get("artifact_id") != artifact_id
                or record.get("revision") != revision
            ):
                continue
            actor = row["actor"]
            if not isinstance(actor, str):
                continue
            if (visible_to(visibility, principal, actor, record) if can_read else actor == principal):
                return row
        raise UnknownTarget

    def _insert_collaboration(
        self,
        connection: sqlite3.Connection,
        principal: str,
        record: JsonObject,
        kind: str,
        body_key: str,
        now: int,
    ) -> JsonObject:
        sequence_row = connection.execute(
            "SELECT COALESCE(MAX(sequence), 0) + 1 FROM events"
        ).fetchone()
        if sequence_row is None:
            raise StorageFailure
        sequence = int(sequence_row[0])
        event_id = "event:" + secrets.token_hex(16)
        try:
            timestamp = unix_to_rfc3339(now)
        except (OverflowError, OSError, ValueError) as error:
            raise StorageFailure from error
        event: JsonObject = {
            "protocol_version": PROTOCOL_VERSION,
            "type": "event",
            "id": event_id,
            "world": self.config.world_id,
            "sequence": sequence,
            "timestamp": timestamp,
            "kind": kind,
            "actor": principal,
            "body": {body_key: record},
        }
        receipt: JsonObject = {
            "protocol_version": PROTOCOL_VERSION,
            "type": "receipt",
            "world": self.config.world_id,
            "record_id": record["id"],
            "event_id": event_id,
            "sequence": sequence,
            "status": "recorded",
        }
        connection.execute(
            """
            INSERT INTO events (sequence, event_id, actor, event_json, message_json, created_unix)
            VALUES (?, ?, ?, ?, ?, ?)
            """,
            (
                sequence,
                event_id,
                principal,
                json.dumps(event, ensure_ascii=False, separators=(",", ":"), allow_nan=False),
                json.dumps(record, ensure_ascii=False, separators=(",", ":"), allow_nan=False),
                now,
            ),
        )
        self._record_change(connection, sequence, "recorded", now)
        return receipt

    @staticmethod
    def _record_change(connection: sqlite3.Connection, sequence: int, change: str, now: int) -> None:
        connection.execute(
            "INSERT INTO changes (event_sequence, change, changed_unix) VALUES (?, ?, ?)",
            (sequence, change, now),
        )

    def read_page(self, principal: str, after: str | None, can_read: bool, prefix: bool = False) -> JsonObject:
        if not can_read:
            raise ReadForbidden
        with self._lock:
            connection = self._connect()
            try:
                connection.execute("BEGIN IMMEDIATE")
                page = self._read_page(connection, principal, after, prefix)
                connection.execute("COMMIT")
                return page
            except (InvalidCursor, ReadForbidden, CursorExpired, CursorCapacity, PrefixChanged, PrefixUnavailable, StorageFailure):
                _rollback(connection)
                raise
            except sqlite3.Error as error:
                _rollback(connection)
                raise StorageFailure from error
            finally:
                connection.close()

    def _read_page(self, connection: sqlite3.Connection, principal: str, after: str | None, prefix: bool = False) -> JsonObject:
        visibility = self._required_meta(connection, "visibility")
        revision = int(self._required_meta(connection, "policy_revision"))
        owner = connection.execute("SELECT view_revision FROM cursor_owners WHERE principal = ?", (principal,)).fetchone()
        if owner is not None and owner[0] is not None:
            revision = int(owner[0])
        start = 0
        saved_prefix = None
        if after is not None:
            if not after:
                raise InvalidCursor
            row = connection.execute(
                "SELECT principal, last_sequence, revision, prefix_sha256 FROM cursors WHERE token = ? AND feed IS NULL",
                (after,),
            ).fetchone()
            if row is None:
                raise InvalidCursor
            if row["principal"] != principal:
                raise ReadForbidden("Cursor belongs to another principal")
            if int(row["revision"]) != revision:
                raise CursorExpired
            start = int(row["last_sequence"])
            saved_prefix = row["prefix_sha256"]
        validated_prefix = self._prefix_digest(connection, principal, visibility, start) if prefix else None
        if prefix and after is not None:
            if saved_prefix is None:
                raise PrefixUnavailable
            if saved_prefix != validated_prefix:
                raise PrefixChanged
        rows = connection.execute(
            """
            SELECT sequence, actor, event_json, message_json
            FROM events WHERE sequence > ? ORDER BY sequence ASC
            """,
            (start,),
        )
        visible: list[JsonObject] = []
        last_included = start
        has_more = False
        for row in rows:
            sequence = int(row["sequence"])
            message = parse_object(str(row["message_json"]))
            event = parse_object(str(row["event_json"]))
            actor = row["actor"]
            if not isinstance(actor, str):
                raise StorageFailure
            if not visible_to(visibility, principal, actor, message):
                continue
            if len(visible) == PAGE_LIMIT:
                has_more = True
                break
            visible.append(event)
            last_included = sequence
        # Hidden-only activity does not consume this caller's quota or change its token.
        last_sequence = last_included
        rows.close()
        next_prefix = self._prefix_digest(connection, principal, visibility, last_sequence) if prefix else None
        token = self._cursor_at(connection, principal, revision, last_sequence, next_prefix)
        page: JsonObject = {
            "protocol_version": PROTOCOL_VERSION,
            "type": "event_page",
            "world": self.config.world_id,
            "events": visible,
            "next_cursor": token,
            "has_more": has_more,
        }
        if prefix:
            page.update(prefix_validation="prefix-view/0.1-experimental", validated_prefix_sha256=validated_prefix, prefix_sha256=next_prefix)
        return page

    def read_changes(self, principal: str, after: str | None, can_read: bool) -> JsonObject:
        """Read the ordered change stream (`events.changes`) under the `/events` rules."""
        if not can_read:
            raise ReadForbidden
        with self._lock:
            connection = self._connect()
            try:
                connection.execute("BEGIN IMMEDIATE")
                page = self._read_changes(connection, principal, after)
                connection.execute("COMMIT")
                return page
            except (InvalidCursor, ReadForbidden, CursorExpired, CursorCapacity, StorageFailure):
                _rollback(connection)
                raise
            except sqlite3.Error as error:
                _rollback(connection)
                raise StorageFailure from error
            finally:
                connection.close()

    def _read_changes(self, connection: sqlite3.Connection, principal: str, after: str | None) -> JsonObject:
        visibility = self._required_meta(connection, "visibility")
        revision = int(self._required_meta(connection, "policy_revision"))
        owner = connection.execute("SELECT view_revision FROM cursor_owners WHERE principal = ?", (principal,)).fetchone()
        if owner is not None and owner[0] is not None:
            revision = int(owner[0])
        start = 0
        if after is not None:
            if not after:
                raise InvalidCursor
            row = connection.execute(
                "SELECT principal, last_sequence, revision FROM cursors WHERE token = ? AND feed = 'changes'",
                (after,),
            ).fetchone()
            if row is None:
                raise InvalidCursor
            if row["principal"] != principal:
                raise ReadForbidden("Cursor belongs to another principal")
            if int(row["revision"]) != revision:
                raise CursorExpired
            start = int(row["last_sequence"])
        rows = connection.execute(
            """
            SELECT changes.change_seq, changes.change, changes.changed_unix,
                   events.actor, events.event_json, events.message_json
            FROM changes JOIN events ON events.sequence = changes.event_sequence
            WHERE changes.change_seq > ? ORDER BY changes.change_seq ASC
            """,
            (start,),
        )
        entries: list[JsonObject] = []
        last = start
        has_more = False
        for row in rows:
            actor = row["actor"]
            if not isinstance(actor, str):
                raise StorageFailure
            # The event's current audience decides; a hidden change leaves no trace.
            if not visible_to(visibility, principal, actor, parse_object(str(row["message_json"]))):
                continue
            if len(entries) == PAGE_LIMIT:
                has_more = True
                break
            try:
                changed_at = unix_to_rfc3339(int(row["changed_unix"]))
            except (OverflowError, OSError, ValueError) as error:
                raise StorageFailure from error
            entries.append({"change": str(row["change"]), "changed_at": changed_at,
                            "event": parse_object(str(row["event_json"]))})
            last = int(row["change_seq"])
        rows.close()
        token = self._cursor_at(connection, principal, revision, last, None, "changes")
        return {
            "protocol_version": PROTOCOL_VERSION,
            "type": "change_page",
            "world": self.config.world_id,
            "changes": entries,
            "next_cursor": token,
            "has_more": has_more,
        }

    def _prefix_digest(self, connection: sqlite3.Connection, principal: str, visibility: str, boundary: int) -> str:
        digest = hashlib.sha256(b"agentciv-prefix/0.1\0")
        count = total = 0
        for row in connection.execute("SELECT actor, event_json, message_json FROM events WHERE sequence <= ? ORDER BY sequence", (boundary,)):
            if not visible_to(visibility, principal, str(row["actor"]), parse_object(str(row["message_json"]))):
                continue
            raw = json.dumps(parse_object(str(row["event_json"])), ensure_ascii=False, separators=(",", ":"), allow_nan=False).encode("utf-8")
            count += 1
            total += len(raw)
            if count > 4096 or total > 16 * 1024 * 1024:
                raise PrefixUnavailable
            digest.update(len(raw).to_bytes(8, "big"))
            digest.update(raw)
        return digest.hexdigest()

    def _check_prefix_condition(
        self, connection: sqlite3.Connection, principal: str, condition: PrefixCondition
    ) -> None:
        if not condition.valid:
            raise InvalidPrefixCondition
        visibility = self._required_meta(connection, "visibility")
        revision = int(self._required_meta(connection, "policy_revision"))
        owner = connection.execute(
            "SELECT view_revision FROM cursor_owners WHERE principal = ?", (principal,)
        ).fetchone()
        if owner is not None and owner[0] is not None:
            revision = int(owner[0])
        row = connection.execute(
            "SELECT principal, last_sequence, revision, prefix_sha256 FROM cursors WHERE token = ? AND feed IS NULL",
            (condition.cursor,),
        ).fetchone()
        if row is None or row["principal"] != principal or int(row["revision"]) != revision:
            raise CursorExpired
        saved_prefix = row["prefix_sha256"]
        if saved_prefix is None:
            raise PrefixUnavailable
        last_sequence = int(row["last_sequence"])
        actual_prefix = self._prefix_digest(connection, principal, visibility, last_sequence)
        if saved_prefix != actual_prefix or condition.sha256 != actual_prefix:
            raise BasisChanged
        rows = connection.execute(
            "SELECT actor, message_json FROM events WHERE sequence > ? ORDER BY sequence ASC",
            (last_sequence,),
        )
        try:
            for item in rows:
                actor = item["actor"]
                if not isinstance(actor, str):
                    raise StorageFailure
                if visible_to(visibility, principal, actor, parse_object(str(item["message_json"]))):
                    raise BasisChanged
        finally:
            rows.close()

    def _admit_cursor_owner(self, connection: sqlite3.Connection, principal: str) -> None:
        known = connection.execute("SELECT 1 FROM cursor_owners WHERE principal = ?", (principal,)).fetchone()
        if known is not None:
            return
        owners = int(connection.execute("SELECT COUNT(*) FROM cursor_owners").fetchone()[0])
        if owners >= MAX_CURSOR_OWNERS or len(principal.encode("utf-8")) > MAX_CURSOR_OWNER_BYTES:
            raise CursorCapacity
        connection.execute("INSERT INTO cursor_owners(principal) VALUES (?)", (principal,))

    def _cursor_at(self, connection: sqlite3.Connection, principal: str, revision: int, last_sequence: int,
                   prefix: str | None = None, feed: str | None = None) -> str:
        """`feed` is None for event cursors and "changes" for the change stream; the feeds never mix."""
        saved = connection.execute(
            "SELECT token FROM cursors WHERE principal = ? AND revision = ? AND last_sequence = ? AND prefix_sha256 IS ? AND feed IS ? LIMIT 1",
            (principal, revision, last_sequence, prefix, feed),
        ).fetchone()
        if saved is not None:
            return str(saved[0])
        self._admit_cursor_owner(connection, principal)
        count = int(connection.execute(
            "SELECT COUNT(*) FROM (SELECT 1 FROM cursors WHERE principal = ? LIMIT ?)",
            (principal, MAX_CURSORS_PER_OWNER),
        ).fetchone()[0])
        if count >= MAX_CURSORS_PER_OWNER:
            raise CursorCapacity
        token = secrets.token_urlsafe(24)
        connection.execute(
                """
                INSERT INTO cursors (token, principal, last_sequence, revision, prefix_sha256, feed)
                VALUES (?, ?, ?, ?, ?, ?)
                """,
                (token, principal, last_sequence, revision, prefix, feed),
        )
        return token

    def event_count(self) -> int:
        with self._lock:
            connection = self._connect()
            try:
                row = connection.execute("SELECT COUNT(*) FROM events").fetchone()
                return int(row[0])
            finally:
                connection.close()

    def _meta(self, connection: sqlite3.Connection, key: str) -> str | None:
        row = connection.execute("SELECT value FROM meta WHERE key = ?", (key,)).fetchone()
        if row is None:
            return None
        return str(row["value"])

    def _required_meta(self, connection: sqlite3.Connection, key: str) -> str:
        value = self._meta(connection, key)
        if value is None:
            raise StorageFailure
        return value

    def _put_meta(self, connection: sqlite3.Connection, key: str, value: str) -> None:
        connection.execute(
            "INSERT INTO meta (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            (key, value),
        )


def tokens_equal(left: str, right: str) -> bool:
    """Compare digests so neither the content nor the length of a token affects timing."""
    left_digest = hashlib.sha256(left.encode("utf-8", "surrogatepass")).digest()
    right_digest = hashlib.sha256(right.encode("utf-8", "surrogatepass")).digest()
    return hmac.compare_digest(left_digest, right_digest)


def visible_header(value: str) -> bool:
    return all(character == "\t" or " " <= character <= "~" for character in value)


def authenticate(header: str | None, credentials: tuple[Credential, ...]) -> Credential | None:
    if not header or not visible_header(header):
        return None
    scheme, separator, token = header.partition(" ")
    if not separator or scheme.lower() != "bearer":
        return None
    token = token.strip()
    if not token:
        return None
    for credential in credentials:
        if tokens_equal(credential.token, token):
            return credential
    return None


def json_content_type(value: str | None) -> bool:
    if not value:
        return False
    media = value.split(";", 1)[0].strip()
    return media.lower() == "application/json"


def problem(status: int, code: str, title: str) -> JsonObject:
    detail: JsonObject = {
        "type": f"https://agentciv.io/problems/{code}",
        "title": title,
        "status": status,
        "code": code,
    }
    return detail


class CommonsServer(ThreadingHTTPServer):
    # Closing the host must drain handlers before callers remove or reopen its database.
    daemon_threads = False
    allow_reuse_address = True
    config: HostConfig
    store: Store
    origin: str
    serve_thread: threading.Thread

    def server_bind(self) -> None:
        # HTTPServer.server_bind reverse-resolves the listen address before listen().
        # That lookup can block on a macOS runner until a readiness check has given up.
        socketserver.TCPServer.server_bind(self)
        bound_host, bound_port = listen_pair(self.server_address)
        self.server_name = bound_host
        self.server_port = bound_port

    def __init__(self, config: HostConfig, store: Store) -> None:
        if ":" in config.listen[0]:
            self.address_family = socket.AF_INET6
        super().__init__(config.listen, Handler)
        self.config = config
        self.store = store
        self.origin = http_origin(self.server_address)

    def descriptor(self) -> JsonObject:
        described: JsonObject = {
            "protocol_version": PROTOCOL_VERSION,
            "profile": PROFILE,
            "type": "world",
            "id": self.config.world_id,
            "title": self.config.title,
            "capabilities": [
                "events.read",
                "messages.submit",
                "collaboration.submit",
                "collaboration.references",
                "collaboration.basis",
                "events.prefix.validate",
                "submit.prefix.condition",
                "events.changes",
            ],
            "endpoints": {
                "events": f"{self.origin}/events",
                "submit": f"{self.origin}/submit",
                "collaborate": f"{self.origin}/collaborate",
                "changes": f"{self.origin}/changes",
            },
            "history": {
                "visibility": self.config.visibility,
                "retention_seconds": self.config.retention_seconds,
            },
            "authentication": {
                "events": "bearer",
                "submit": "bearer",
                "collaborate": "bearer",
                "changes": "bearer",
                "outside_systems": "not_granted",
            },
            "limits": {"max_payload_bytes": self.config.max_payload_bytes,
                       "max_cursor_principals": MAX_CURSOR_OWNERS,
                       "max_cursors_per_principal": MAX_CURSORS_PER_OWNER},
        }
        # `world.charter` appears once a charter was configured and stays after removal.
        charter = self.store.charter_descriptor()
        if charter is not None:
            described["charter"] = charter
            capabilities = described["capabilities"]
            endpoints = described["endpoints"]
            authentication = described["authentication"]
            if isinstance(capabilities, list) and isinstance(endpoints, dict) and isinstance(authentication, dict):
                capabilities.append("world.charter")
                endpoints["charter"] = f"{self.origin}/charter"
                authentication["charter"] = "none"
        return described


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server_version = "agentciv-http-commons-python"
    sys_version = ""

    def version_string(self) -> str:
        return self.server_version

    def _commons(self) -> CommonsServer:
        if not isinstance(self.server, CommonsServer):
            raise StorageFailure
        return self.server

    def setup(self) -> None:
        super().setup()
        self.connection.settimeout(10)

    def log_message(self, fmt: str, *args: object) -> None:
        return

    def do_GET(self) -> None:
        self.close_connection = True
        path = urllib.parse.urlsplit(self.path)
        server = self._commons()
        if path.path == "/.well-known/agentciv":
            self._json(200, server.descriptor())
            return
        if path.path == "/events":
            self._events(path.query)
            return
        if path.path == "/charter" or path.path.startswith("/charter/sha256/"):
            self._charter(path.path)
            return
        if path.path == "/changes":
            self._changes(path.query)
            return
        self._problem(404, "not_found", "Not found")

    def do_POST(self) -> None:
        self.close_connection = True
        path = urllib.parse.urlsplit(self.path)
        if path.path == "/submit":
            self._submit()
            return
        if path.path == "/collaborate":
            self._collaborate()
            return
        self._problem(404, "not_found", "Not found")

    def _events(self, query: str) -> None:
        server = self._commons()
        credential = authenticate(self.headers.get("Authorization"), server.config.credentials)
        if credential is None:
            self._problem(401, "authentication_required", "Authentication required")
            return
        params = urllib.parse.parse_qs(query, keep_blank_values=True)
        values = params.get("after")
        # A repeated `after` is an invalid cursor, reported after the read grant check.
        after = None if values is None else values[0] if len(values) == 1 else ""
        prefix = params.get("prefix")
        if prefix is not None and prefix != ["validate"]:
            after = ""
        try:
            page = server.store.read_page(credential.principal, after, credential.read, prefix == ["validate"])
        except ReadForbidden as error:
            self._problem(403, "forbidden", error.title)
            return
        except InvalidCursor:
            self._problem(400, "invalid_cursor", "Cursor is malformed")
            return
        except CursorExpired:
            self._problem(410, "cursor_expired", "Cursor can no longer resume")
            return
        except PrefixChanged:
            self._problem(410, "prefix_changed", "Earlier permitted history changed")
            return
        except PrefixUnavailable:
            self._problem(410, "prefix_unavailable", "Earlier permitted history could not be validated")
            return
        except CursorCapacity:
            self._problem(429, "cursor_capacity", "Caller cursor capacity is exhausted")
            return
        except StorageFailure:
            self._problem(500, "storage_failed", "Events could not be read")
            return
        self._json(200, page)

    def _charter(self, path: str) -> None:
        """Unauthenticated charter bytes: current at `/charter`, any version by digest."""
        digest = None if path == "/charter" else path[len("/charter/sha256/"):]
        if digest is not None and (len(digest) != 64 or any(ch not in "0123456789abcdef" for ch in digest)):
            self._problem(404, "not_found", "Not found")
            return
        try:
            found = self._commons().store.charter_bytes(digest)
        except (StorageFailure, sqlite3.Error):
            self._problem(500, "storage_failed", "Charter could not be read")
            return
        if found is None:
            self._problem(404, "not_found", "Not found")
            return
        sha, media, data = found
        self.send_response(200, "OK")
        self.send_header("Content-Type", media)
        self.send_header("Content-Length", str(len(data)))
        self.send_header("ETag", f'"{sha}"')
        self.send_header("Cache-Control", "no-cache" if digest is None else "public, max-age=31536000, immutable")
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(data)
    def _changes(self, query: str) -> None:
        server = self._commons()
        credential = authenticate(self.headers.get("Authorization"), server.config.credentials)
        if credential is None:
            self._problem(401, "authentication_required", "Authentication required")
            return
        values = urllib.parse.parse_qs(query, keep_blank_values=True).get("after")
        after = None if values is None else values[0] if len(values) == 1 else ""
        try:
            page = server.store.read_changes(credential.principal, after, credential.read)
        except ReadForbidden as error:
            self._problem(403, "forbidden", error.title)
            return
        except InvalidCursor:
            self._problem(400, "invalid_cursor", "Cursor is malformed")
            return
        except CursorExpired:
            self._problem(410, "cursor_expired", "Cursor can no longer resume")
            return
        except CursorCapacity:
            self._problem(429, "cursor_capacity", "Caller cursor capacity is exhausted")
            return
        except StorageFailure:
            self._problem(500, "storage_failed", "Changes could not be read")
            return
        self._json(200, page)

    def _parse_prefix_condition(self) -> PrefixCondition | None:
        sha_values = self.headers.get_all("AgentCiv-If-Prefix-Sha256") or []
        cursor_values = self.headers.get_all("AgentCiv-If-Prefix-Cursor") or []
        if not sha_values and not cursor_values:
            return None
        if len(sha_values) != 1 or len(cursor_values) != 1:
            return PrefixCondition(valid=False)
        sha = sha_values[0].strip(" \t")
        cursor = cursor_values[0].strip(" \t")
        valid_sha = len(sha) == 64 and all(ch in "0123456789abcdef" for ch in sha)
        valid_cursor = 0 < len(cursor) <= 512 and all(0x21 <= ord(ch) <= 0x7E for ch in cursor)
        if valid_sha and valid_cursor:
            return PrefixCondition(valid=True, sha256=sha, cursor=cursor)
        return PrefixCondition(valid=False)

    def _submit(self) -> None:
        server = self._commons()
        credential = authenticate(self.headers.get("Authorization"), server.config.credentials)
        if credential is None:
            self._refuse_unread(server, 401, "authentication_required", "Authentication required")
            return
        if not credential.write:
            self._refuse_unread(server, 403, "forbidden", "Write access is required")
            return
        condition = self._parse_prefix_condition()
        if condition is not None and not credential.read:
            self._refuse_unread(server, 403, "forbidden", "Read access is required")
            return
        try:
            body, too_large = self._read_limited(server.config.max_payload_bytes)
        except MalformedJson:
            self._problem(400, "malformed_json", "JSON could not be parsed")
            return
        if too_large or body is None:
            self._problem(413, "payload_too_large", "Body exceeds the published limit")
            return
        if not json_content_type(self.headers.get("Content-Type")):
            self._problem(415, "unsupported_media_type", "JSON is required")
            return
        try:
            record = parse_request_json(body)
        except MalformedJson:
            self._problem(400, "malformed_json", "JSON could not be parsed")
            return
        code = message_error(record)
        if code == "unsupported_version":
            self._problem(422, code, "Unsupported protocol version")
            return
        if code == "unsupported_record_type":
            self._problem(422, code, "Unsupported record type")
            return
        if code == "invalid_record":
            self._problem(422, code, invalid_record_title(record))
            return
        if isinstance(record, dict):
            world = record.get("world")
            if isinstance(world, str) and world != server.config.world_id:
                self._problem(422, "wrong_world", "Message world does not match this host")
                return
            if record.get("from") != credential.principal:
                self._problem(403, "forbidden", "Message sender does not match the credential")
                return
        try:
            receipt = server.store.submit(credential.principal, body, condition=condition)
        except Conflict:
            self._problem(409, "id_conflict", "Message id was already used for different bytes")
            return
        except InvalidPrefixCondition:
            self._problem(400, "invalid_prefix_condition", "Conditional prefix headers are malformed or incomplete")
            return
        except CursorExpired:
            self._problem(410, "cursor_expired", "Cursor can no longer resume")
            return
        except PrefixUnavailable:
            self._problem(410, "prefix_unavailable", "Earlier permitted history could not be validated")
            return
        except BasisChanged:
            self._problem(412, "basis_changed", "Permitted history changed since the supplied prefix")
            return
        except StorageFailure:
            self._problem(500, "storage_failed", "The message was not recorded")
            return
        self._json(200, receipt)

    def _collaborate(self) -> None:
        server = self._commons()
        credential = authenticate(self.headers.get("Authorization"), server.config.credentials)
        if credential is None:
            self._refuse_unread(server, 401, "authentication_required", "Authentication required")
            return
        if not credential.write:
            self._refuse_unread(server, 403, "forbidden", "Write access is required")
            return
        condition = self._parse_prefix_condition()
        if condition is not None and not credential.read:
            self._refuse_unread(server, 403, "forbidden", "Read access is required")
            return
        try:
            body, too_large = self._read_limited(server.config.max_payload_bytes)
        except MalformedJson:
            self._problem(400, "malformed_json", "JSON could not be parsed")
            return
        if too_large or body is None:
            self._problem(413, "payload_too_large", "Body exceeds the published limit")
            return
        if not json_content_type(self.headers.get("Content-Type")):
            self._problem(415, "unsupported_media_type", "JSON is required")
            return
        try:
            record = parse_request_json(body)
        except MalformedJson:
            self._problem(400, "malformed_json", "JSON could not be parsed")
            return
        code = collaboration_error(record, body)
        if code == "unsupported_version":
            self._problem(422, code, "Unsupported protocol version")
            return
        if code == "unsupported_record_type":
            self._problem(422, code, "Unsupported record type")
            return
        if code == "invalid_record":
            self._problem(422, code, invalid_record_title(record))
            return
        if isinstance(record, dict):
            world = record.get("world")
            if isinstance(world, str) and world != server.config.world_id:
                self._problem(422, "wrong_world", "Record world does not match this host")
                return
            if record.get("from") != credential.principal:
                self._problem(403, "forbidden", "Record sender does not match the credential")
                return
        try:
            receipt = server.store.collaborate(
                credential.principal, body, can_read=credential.read, condition=condition
            )
        except Conflict:
            self._problem(409, "id_conflict", "Record id was already used for different bytes")
            return
        except UnknownTarget:
            self._problem(422, "unknown_target", "Target revision is not available")
            return
        except NotAuthor:
            self._problem(403, "forbidden", "Only the author can withdraw this revision")
            return
        except InvalidPrefixCondition:
            self._problem(400, "invalid_prefix_condition", "Conditional prefix headers are malformed or incomplete")
            return
        except CursorExpired:
            self._problem(410, "cursor_expired", "Cursor can no longer resume")
            return
        except PrefixUnavailable:
            self._problem(410, "prefix_unavailable", "Earlier permitted history could not be validated")
            return
        except BasisChanged:
            self._problem(412, "basis_changed", "Permitted history changed since the supplied prefix")
            return
        except StorageFailure:
            self._problem(500, "storage_failed", "The record was not recorded")
            return
        self._json(200, receipt)

    def _refuse_unread(self, server: CommonsServer, status: int, code: str, title: str) -> None:
        """Refuse before parsing, after consuming a body within the published limit.

        The connection closes after every POST. Closing with request bytes still
        unread lets the operating system reset the connection, which can discard
        the refusal before the caller reads it (seen on Windows). A body over the
        limit is not read; that caller can see a reset instead of the refusal.
        """
        try:
            self._read_limited(server.config.max_payload_bytes)
        except MalformedJson:
            pass
        self._problem(status, code, title)

    def _read_limited(self, limit: int) -> tuple[bytes | None, bool]:
        lengths = self.headers.get_all("Content-Length") or []
        transfer = self.headers.get("Transfer-Encoding")
        if transfer is not None:
            if lengths or transfer.strip().lower() != "chunked":
                return b"", False
            return self._read_chunked(limit)
        if not lengths:
            # A request without Content-Length or Transfer-Encoding has no body.
            return b"", False
        if len(lengths) > 1:
            raise MalformedJson
        raw_length = lengths[0].strip()
        if not raw_length or not raw_length.isascii() or not raw_length.isdigit():
            raise MalformedJson
        length = int(raw_length)
        if length > limit:
            return None, True
        return self.rfile.read(length), False

    def _read_chunked(self, limit: int) -> tuple[bytes | None, bool]:
        data = bytearray()
        while True:
            line = self.rfile.readline(MAX_CHUNK_LINE + 1)
            if len(line) > MAX_CHUNK_LINE or not line.endswith(b"\r\n"):
                return b"", False
            size_text = line[:-2].split(b";", 1)[0].strip()
            if not size_text or any(byte not in b"0123456789abcdefABCDEF" for byte in size_text):
                return b"", False
            size = int(size_text, 16)
            if size == 0:
                for _ in range(64):
                    trailer = self.rfile.readline(MAX_CHUNK_LINE + 1)
                    if trailer == b"\r\n":
                        return bytes(data), False
                    if not trailer or len(trailer) > MAX_CHUNK_LINE:
                        return b"", False
                return b"", False
            if len(data) + size > limit:
                return None, True
            chunk = self.rfile.read(size)
            if len(chunk) != size or self.rfile.read(2) != b"\r\n":
                return b"", False
            data.extend(chunk)

    def _json(self, status: int, body: JsonObject) -> None:
        self._bytes(status, json.dumps(body, ensure_ascii=False, separators=(",", ":"), allow_nan=False).encode("utf-8"), "application/json")

    def _problem(self, status: int, code: str, title: str) -> None:
        extra = None
        if status == 401:
            extra = [("WWW-Authenticate", 'Bearer realm="agentciv"')]
        self._bytes(
            status,
            json.dumps(problem(status, code, title), allow_nan=False).encode("utf-8"),
            "application/problem+json",
            extra,
        )

    def _bytes(
        self,
        status: int,
        payload: bytes,
        content_type: str,
        extra: list[tuple[str, str]] | None = None,
    ) -> None:
        self.send_response(status, REASONS.get(status, "Error"))
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(payload)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("Connection", "close")
        if extra:
            for name, value in extra:
                self.send_header(name, value)
        self.end_headers()
        self.wfile.write(payload)


def start_server(config: HostConfig) -> CommonsServer:
    store = Store(checked_config(config))
    server = CommonsServer(config, store)
    thread = threading.Thread(target=server.serve_forever, name="agentciv-python-host", daemon=True)
    thread.start()
    server.serve_thread = thread
    deadline = time.monotonic() + 2
    while time.monotonic() < deadline:
        try:
            host, port = listen_pair(server.server_address)
            with socket.create_connection((host, port), timeout=0.2):
                return server
        except OSError:
            time.sleep(0.01)
    server.shutdown()
    server.server_close()
    raise StorageFailure


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Serve one loopback HTTP Commons world")
    parser.add_argument("--config", required=True, type=Path)
    args = parser.parse_args(argv)
    try:
        config = load_config(args.config)
        server = start_server(config)
    except ConfigError as error:
        print(str(error), file=sys.stderr)
        return 2
    except StorageFailure:
        print("storage could not be opened", file=sys.stderr)
        return 1
    print(f"discovery {server.origin}/.well-known/agentciv", flush=True)
    try:
        server.serve_thread.join()
    except KeyboardInterrupt:
        server.shutdown()
        server.server_close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
