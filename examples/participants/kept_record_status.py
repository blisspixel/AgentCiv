"""Deterministic kept-record status derivation and invalidate-only notebook (#590).

Computes a status for a record previously saved by a participant strictly
from data the host permits that reader to observe (event pages, ordered change
rows, visible revision chains, same-author supersedes references, and
history-expiry horizons). Other authors' claims and unpermitted hidden
revisions never alter a reader's derived status.
"""

from __future__ import annotations

import hashlib
import json
import secrets
import tempfile
import urllib.error
import urllib.parse
import urllib.request
from collections.abc import Mapping, Sequence
from dataclasses import dataclass
from datetime import datetime, timezone
from http.client import HTTPMessage
from pathlib import Path
import sys
from typing import IO, Any, Literal

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(ROOT / "examples" / "http-commons"))

from loopback import DeferredHTTPSHandler  # noqa: E402
import local_participant as wire  # noqa: E402
import walk  # noqa: E402
from withdrawal_memory import (  # noqa: E402
    FixtureError,
    RevisionRef,
    RoomEvent,
    sha256_hex,
)

StatusCode = Literal[
    "current",
    "revised",
    "withdrawn",
    "redacted",
    "expired",
    "unavailable",
]
ChangeKind = Literal["recorded", "withdrawn", "redacted"]

VALID_STATUS_CODES: frozenset[str] = frozenset(
    {"current", "revised", "withdrawn", "redacted", "expired", "unavailable"}
)
VALID_CHANGE_KINDS: frozenset[str] = frozenset({"recorded", "withdrawn", "redacted"})
MAX_PAGE_BYTES = 1_048_576
MAX_CHANGE_PAGES = 20


class StatusDerivationError(ValueError):
    """Raised when an envelope, page, change row, or horizon input is invalid."""


class StatusNotebookError(ValueError):
    """Raised when an invalidate-only JSONL notebook is corrupted or modified invalidly."""


def _require_non_empty_str(value: object, label: str) -> str:
    if not isinstance(value, str) or not value.strip():
        raise StatusDerivationError(f"{label} must be a non-empty string")
    return value


def _require_pos_int(value: object, label: str) -> int:
    if isinstance(value, bool) or not isinstance(value, int) or value < 1:
        raise StatusDerivationError(f"{label} must be a positive integer")
    return value


def _is_lower_sha256(value: object) -> bool:
    return (
        isinstance(value, str)
        and len(value) == 64
        and all(ch in "0123456789abcdef" for ch in value)
    )


def _decode_json_object(raw_bytes: bytes) -> dict[str, Any]:
    def no_dups(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
        result: dict[str, Any] = {}
        for key, val in pairs:
            if key in result:
                raise StatusDerivationError(f"duplicate JSON key: {key!r}")
            result[key] = val
        return result

    def no_constants(token: str) -> Any:
        raise StatusDerivationError(f"non-finite JSON constant: {token}")

    try:
        decoded = json.loads(
            raw_bytes.decode("utf-8"),
            object_pairs_hook=no_dups,
            parse_constant=no_constants,
        )
    except StatusDerivationError:
        raise
    except (UnicodeDecodeError, json.JSONDecodeError, RecursionError) as exc:
        raise StatusDerivationError(f"invalid JSON object: {exc}") from exc
    if not isinstance(decoded, dict):
        raise StatusDerivationError("JSON payload must decode to an object")
    return decoded


def _parse_iso_utc(value: str, label: str) -> datetime:
    if not isinstance(value, str) or not value.strip():
        raise StatusDerivationError(f"{label} must be an ISO-8601 timestamp")
    normalized = value[:-1] + "+00:00" if value.endswith("Z") else value
    try:
        parsed = datetime.fromisoformat(normalized)
    except ValueError as exc:
        raise StatusDerivationError(f"invalid {label} timestamp: {value!r}") from exc
    if parsed.tzinfo is None:
        parsed = parsed.replace(tzinfo=timezone.utc)
    return parsed.astimezone(timezone.utc)


def _scan_string_end(text: str, start: int) -> int:
    index = start + 1
    length = len(text)
    while index < length:
        ch = text[index]
        if ch == "\\":
            index += 2
            continue
        if ch == '"':
            return index + 1
        index += 1
    raise StatusDerivationError("unterminated JSON string")


def _scan_value_end(text: str, start: int) -> int:
    length = len(text)
    while start < length and text[start] in " \t\r\n":
        start += 1
    if start >= length:
        raise StatusDerivationError("unexpected end of JSON value")
    first = text[start]
    if first == '"':
        return _scan_string_end(text, start)
    if first in "{[":
        depth = 0
        index = start
        while index < length:
            ch = text[index]
            if ch == '"':
                index = _scan_string_end(text, index)
                continue
            if ch in "{[":
                depth += 1
            elif ch in "}]":
                depth -= 1
                if depth == 0:
                    return index + 1
            index += 1
        raise StatusDerivationError("unterminated composite JSON value")
    index = start
    while index < length and text[index] not in ",}] \t\r\n":
        index += 1
    return index


def _skip_ws(text: str, pos: int) -> int:
    length = len(text)
    while pos < length and text[pos] in " \t\r\n":
        pos += 1
    return pos


def extract_json_object_field_span(raw_object_text: str, target_field: str) -> str | None:
    """Return the exact raw JSON substring of ``target_field`` inside a JSON object."""
    pos = _skip_ws(raw_object_text, 0)
    if pos >= len(raw_object_text) or raw_object_text[pos] != "{":
        raise StatusDerivationError("expected JSON object while extracting field span")
    pos = _skip_ws(raw_object_text, pos + 1)
    if pos < len(raw_object_text) and raw_object_text[pos] == "}":
        return None
    while pos < len(raw_object_text):
        if raw_object_text[pos] != '"':
            raise StatusDerivationError("expected JSON member key")
        key_end = _scan_string_end(raw_object_text, pos)
        key = json.loads(raw_object_text[pos:key_end])
        pos = _skip_ws(raw_object_text, key_end)
        if pos >= len(raw_object_text) or raw_object_text[pos] != ":":
            raise StatusDerivationError("expected colon after JSON key")
        val_start = _skip_ws(raw_object_text, pos + 1)
        val_end = _scan_value_end(raw_object_text, val_start)
        if key == target_field:
            return raw_object_text[val_start:val_end]
        pos = _skip_ws(raw_object_text, val_end)
        if pos < len(raw_object_text) and raw_object_text[pos] == ",":
            pos = _skip_ws(raw_object_text, pos + 1)
            continue
        if pos < len(raw_object_text) and raw_object_text[pos] == "}":
            return None
        raise StatusDerivationError("malformed JSON object delimiter")
    return None


def extract_json_array_spans(raw_object_text: str, array_field: str) -> list[str]:
    """Return exact raw JSON substrings for every element in ``array_field``."""
    field_span = extract_json_object_field_span(raw_object_text, array_field)
    if field_span is None:
        raise StatusDerivationError(f"missing JSON array field: {array_field!r}")
    pos = _skip_ws(field_span, 0)
    if pos >= len(field_span) or field_span[pos] != "[":
        raise StatusDerivationError(f"field {array_field!r} is not a JSON array")
    pos = _skip_ws(field_span, pos + 1)
    spans: list[str] = []
    if pos < len(field_span) and field_span[pos] == "]":
        return spans
    while pos < len(field_span):
        elem_start = _skip_ws(field_span, pos)
        elem_end = _scan_value_end(field_span, elem_start)
        spans.append(field_span[elem_start:elem_end])
        pos = _skip_ws(field_span, elem_end)
        if pos < len(field_span) and field_span[pos] == ",":
            pos = _skip_ws(field_span, pos + 1)
            continue
        if pos < len(field_span) and field_span[pos] == "]":
            return spans
        raise StatusDerivationError("malformed JSON array delimiter")
    raise StatusDerivationError("unterminated JSON array")


@dataclass(frozen=True)
class KeptRecordEnvelope:
    """Provenance envelope for a record a participant kept (#590)."""

    world_id: str
    event_id: str
    seq: int
    author: str
    audience: tuple[str, ...]
    event_time: str
    observed_time: str
    digest_sha256: str
    artifact_id: str | None = None
    revision: int | None = None

    def __post_init__(self) -> None:
        _require_non_empty_str(self.world_id, "world_id")
        _require_non_empty_str(self.event_id, "event_id")
        _require_pos_int(self.seq, "seq")
        _require_non_empty_str(self.author, "author")
        _require_iso_time(self.event_time, "event_time")
        _require_iso_time(self.observed_time, "observed_time")
        if not _is_lower_sha256(self.digest_sha256):
            raise StatusDerivationError("digest_sha256 must be 64 lowercase hex characters")
        if not all(isinstance(member, str) and member for member in self.audience):
            raise StatusDerivationError("audience entries must be non-empty strings")
        if (self.artifact_id is None) != (self.revision is None):
            raise StatusDerivationError(
                "artifact_id and revision must either both be set or both be None"
            )
        if self.artifact_id is not None:
            _require_non_empty_str(self.artifact_id, "artifact_id")
            _require_pos_int(self.revision, "revision")

    @classmethod
    def from_event(
        cls,
        event: RoomEvent,
        *,
        world_id: str,
        observed_time: str,
        audience: Sequence[str] | None = None,
    ) -> KeptRecordEnvelope:
        resolved_audience = (
            tuple(audience) if audience is not None else _extract_event_audience(event)
        )
        ref = event.artifact_ref()
        return cls(
            world_id=world_id,
            event_id=event.event_id,
            seq=event.sequence,
            author=event.actor,
            audience=resolved_audience,
            event_time=event.timestamp,
            observed_time=observed_time,
            digest_sha256=sha256_hex(event.raw_json.encode("utf-8")),
            artifact_id=ref.artifact_id if ref is not None else None,
            revision=ref.revision if ref is not None else None,
        )

    def to_dict(self) -> dict[str, Any]:
        payload: dict[str, Any] = {
            "world_id": self.world_id,
            "event_id": self.event_id,
            "seq": self.seq,
            "author": self.author,
            "audience": list(self.audience),
            "event_time": self.event_time,
            "observed_time": self.observed_time,
            "digest_sha256": self.digest_sha256,
        }
        if self.artifact_id is not None and self.revision is not None:
            payload["artifact_id"] = self.artifact_id
            payload["revision"] = self.revision
        return payload

    @classmethod
    def from_dict(cls, data: Mapping[str, Any]) -> KeptRecordEnvelope:
        if not isinstance(data, Mapping):
            raise StatusDerivationError("envelope must be a mapping")
        raw_audience = data.get("audience")
        if not isinstance(raw_audience, list):
            raise StatusDerivationError("audience must be a list")
        artifact_raw = data.get("artifact_id")
        revision_raw = data.get("revision")
        return cls(
            world_id=_require_non_empty_str(data.get("world_id"), "world_id"),
            event_id=_require_non_empty_str(data.get("event_id"), "event_id"),
            seq=_require_pos_int(data.get("seq"), "seq"),
            author=_require_non_empty_str(data.get("author"), "author"),
            audience=tuple(str(item) for item in raw_audience),
            event_time=_require_non_empty_str(data.get("event_time"), "event_time"),
            observed_time=_require_non_empty_str(data.get("observed_time"), "observed_time"),
            digest_sha256=_require_non_empty_str(data.get("digest_sha256"), "digest_sha256"),
            artifact_id=str(artifact_raw) if artifact_raw is not None else None,
            revision=_require_pos_int(revision_raw, "revision") if revision_raw is not None else None,
        )


def _require_iso_time(value: str, label: str) -> None:
    _parse_iso_utc(value, label)


def _extract_event_audience(event: RoomEvent) -> tuple[str, ...]:
    raw_obj = _decode_json_object(event.raw_json.encode("utf-8"))
    top_to = raw_obj.get("to")
    if isinstance(top_to, list) and all(isinstance(x, str) and x for x in top_to):
        return tuple(top_to)
    rev = event.body.get("artifact_revision")
    if isinstance(rev, dict):
        rev_to = rev.get("to")
        if isinstance(rev_to, list) and all(isinstance(x, str) and x for x in rev_to):
            return tuple(rev_to)
    body_to = event.body.get("to")
    if isinstance(body_to, list) and all(isinstance(x, str) and x for x in body_to):
        return tuple(body_to)
    return ()


def _event_world(event: RoomEvent) -> str | None:
    raw_obj = _decode_json_object(event.raw_json.encode("utf-8"))
    world = raw_obj.get("world")
    return world if isinstance(world, str) and world else None


@dataclass(frozen=True)
class ChangeRow:
    """An ordered entry from ``events.changes`` (``docs/CHANGE_STREAM.md``)."""

    change: ChangeKind
    changed_at: str
    event: RoomEvent

    def __post_init__(self) -> None:
        if self.change not in VALID_CHANGE_KINDS:
            raise StatusDerivationError(f"unsupported change kind: {self.change!r}")
        _parse_iso_utc(self.changed_at, "changed_at")


@dataclass(frozen=True)
class KeptRecordStatus:
    """Derived status for one kept record, grounded only in permitted history."""

    event_id: str
    status: StatusCode
    revised_by: str | None
    basis: str

    def __post_init__(self) -> None:
        _require_non_empty_str(self.event_id, "event_id")
        if self.status not in VALID_STATUS_CODES:
            raise StatusDerivationError(f"invalid derived status: {self.status!r}")
        _require_non_empty_str(self.basis, "basis")
        if self.status == "revised":
            _require_non_empty_str(self.revised_by, "revised_by")
        elif self.revised_by is not None:
            raise StatusDerivationError("revised_by is only valid when status is 'revised'")

    def to_dict(self) -> dict[str, Any]:
        return {
            "event_id": self.event_id,
            "status": self.status,
            "revised_by": self.revised_by,
            "basis": self.basis,
        }


@dataclass(frozen=True)
class _CandidateSuccessor:
    revision: int
    seq: int
    event_id: str
    reason: str
    tombstone_kind: Literal["withdrawn", "redacted"] | None


def parse_events_page(raw_bytes: bytes) -> tuple[list[RoomEvent], str | None, bool]:
    """Decode a ``GET /events`` response while preserving exact element JSON spans."""
    text = raw_bytes.decode("utf-8")
    parsed = _decode_json_object(raw_bytes)
    if parsed.get("protocol_version") != "0.1-draft":
        raise StatusDerivationError("unsupported events page protocol_version")
    raw_events = extract_json_array_spans(text, "events")
    events: list[RoomEvent] = []
    for span in raw_events:
        try:
            events.append(RoomEvent.from_raw_json(span))
        except FixtureError as exc:
            raise StatusDerivationError(str(exc)) from exc
    next_cursor = parsed.get("next_cursor")
    cursor_str = str(next_cursor) if isinstance(next_cursor, str) and next_cursor else None
    has_more = parsed.get("has_more")
    if not isinstance(has_more, bool):
        raise StatusDerivationError("has_more must be a boolean")
    return events, cursor_str, has_more


def parse_changes_page(raw_bytes: bytes) -> tuple[list[ChangeRow], str | None, bool]:
    """Decode a ``GET /changes`` response while preserving exact event spans."""
    text = raw_bytes.decode("utf-8")
    parsed = _decode_json_object(raw_bytes)
    if parsed.get("protocol_version") != "0.1-draft" or parsed.get("type") != "change_page":
        raise StatusDerivationError("unsupported change page header")
    raw_items = extract_json_array_spans(text, "changes")
    rows_raw = parsed.get("changes")
    if not isinstance(rows_raw, list) or len(rows_raw) != len(raw_items):
        raise StatusDerivationError("changes array mismatch")
    result: list[ChangeRow] = []
    for item_obj, item_span in zip(rows_raw, raw_items, strict=True):
        if not isinstance(item_obj, dict):
            raise StatusDerivationError("each change row must be a JSON object")
        change_val = item_obj.get("change")
        changed_at = item_obj.get("changed_at")
        if change_val not in ("recorded", "withdrawn", "redacted"):
            raise StatusDerivationError(f"invalid change value: {change_val!r}")
        if not isinstance(changed_at, str) or not changed_at:
            raise StatusDerivationError("changed_at must be a non-empty timestamp")
        event_span = extract_json_object_field_span(item_span, "event")
        if event_span is None:
            raise StatusDerivationError("change row missing event field")
        try:
            event = RoomEvent.from_raw_json(event_span)
        except FixtureError as exc:
            raise StatusDerivationError(str(exc)) from exc
        result.append(ChangeRow(change=change_val, changed_at=changed_at, event=event))
    next_cursor = parsed.get("next_cursor")
    cursor_str = str(next_cursor) if isinstance(next_cursor, str) and next_cursor else None
    has_more = parsed.get("has_more")
    if not isinstance(has_more, bool):
        raise StatusDerivationError("has_more must be a boolean")
    return result, cursor_str, has_more


def _index_visible_state(
    kept: KeptRecordEnvelope,
    visible_events: Sequence[RoomEvent],
    change_rows: Sequence[ChangeRow],
) -> tuple[
    dict[str, RoomEvent],
    dict[str, Literal["withdrawn", "redacted"]],
    set[str],
]:
    by_id: dict[str, RoomEvent] = {}
    tombstones: dict[str, Literal["withdrawn", "redacted"]] = {}
    live_ids: set[str] = set()

    def _keep_event(ev: RoomEvent) -> bool:
        ev_world = _event_world(ev)
        return ev_world is None or ev_world == kept.world_id

    for ev in visible_events:
        if not _keep_event(ev):
            continue
        by_id[ev.event_id] = ev
        if ev.kind == "event.redacted":
            tombstones[ev.event_id] = "redacted"
            live_ids.discard(ev.event_id)
        elif ev.kind == "artifact.withdrawn":
            if tombstones.get(ev.event_id) != "redacted":
                tombstones[ev.event_id] = "withdrawn"
            live_ids.discard(ev.event_id)
        elif ev.event_id not in tombstones:
            live_ids.add(ev.event_id)

    for row in change_rows:
        if not _keep_event(row.event):
            continue
        by_id[row.event.event_id] = row.event
        if row.change == "redacted" or row.event.kind == "event.redacted":
            tombstones[row.event.event_id] = "redacted"
            live_ids.discard(row.event.event_id)
        elif row.change == "withdrawn" or row.event.kind == "artifact.withdrawn":
            if tombstones.get(row.event.event_id) != "redacted":
                tombstones[row.event.event_id] = "withdrawn"
            live_ids.discard(row.event.event_id)
        elif row.event.event_id not in tombstones:
            live_ids.add(row.event.event_id)

    return by_id, tombstones, live_ids


def _collect_chain_candidates(
    kept: KeptRecordEnvelope,
    by_id: Mapping[str, RoomEvent],
    tombstones: Mapping[str, Literal["withdrawn", "redacted"]],
    known_chain_envelopes: Sequence[KeptRecordEnvelope],
) -> list[_CandidateSuccessor]:
    if kept.artifact_id is None or kept.revision is None:
        return []

    target_ref = RevisionRef(
        author=kept.author,
        artifact_id=kept.artifact_id,
        revision=kept.revision,
    )
    candidates: dict[str, _CandidateSuccessor] = {}

    for ev_id, ev in by_id.items():
        if ev_id == kept.event_id:
            continue
        tomb_kind = tombstones.get(ev_id)
        if tomb_kind is not None:
            continue
        ref = ev.artifact_ref()
        if (
            ref is not None
            and ref.author == kept.author
            and ref.artifact_id == kept.artifact_id
            and ref.revision > kept.revision
        ):
            candidates[ev_id] = _CandidateSuccessor(
                revision=ref.revision,
                seq=ev.sequence,
                event_id=ev_id,
                reason="same_author_higher_revision",
                tombstone_kind=None,
            )
            continue
        # Only a supersedes reference authored by the chain's own author applies.
        try:
            supersedes = ev.supersedes_targets()
        except FixtureError as exc:
            raise StatusDerivationError(str(exc)) from exc
        if ev.actor == kept.author and target_ref in supersedes:
            cand_rev = ref.revision if ref is not None else kept.revision
            candidates[ev_id] = _CandidateSuccessor(
                revision=cand_rev,
                seq=ev.sequence,
                event_id=ev_id,
                reason="same_author_supersedes",
                tombstone_kind=None,
            )

    for env in known_chain_envelopes:
        if (
            env.world_id == kept.world_id
            and env.author == kept.author
            and env.artifact_id == kept.artifact_id
            and env.revision is not None
            and env.revision > kept.revision
            and env.event_id != kept.event_id
            and env.event_id in by_id
            and env.event_id not in candidates
        ):
            tomb_kind = tombstones.get(env.event_id)
            reason = (
                f"newer_revision_{tomb_kind}"
                if tomb_kind is not None
                else "same_author_higher_revision"
            )
            candidates[env.event_id] = _CandidateSuccessor(
                revision=env.revision,
                seq=env.seq,
                event_id=env.event_id,
                reason=reason,
                tombstone_kind=tomb_kind,
            )

    return list(candidates.values())


def derive_kept_status(
    kept: KeptRecordEnvelope,
    visible_events: Sequence[RoomEvent],
    change_rows: Sequence[ChangeRow],
    *,
    known_chain_envelopes: Sequence[KeptRecordEnvelope] = (),
    expired_before_seq: int | None = None,
    expired_before_time: str | None = None,
    known_world_id: str | None = None,
    history_complete: bool = True,
) -> KeptRecordStatus:
    """Derive deterministic status for a kept record using only permitted history."""
    if expired_before_seq is not None:
        _require_pos_int(expired_before_seq, "expired_before_seq")
    horizon_time = (
        _parse_iso_utc(expired_before_time, "expired_before_time")
        if expired_before_time is not None
        else None
    )
    if known_world_id is not None and kept.world_id != known_world_id:
        return KeptRecordStatus(kept.event_id, "unavailable", None, "world_mismatch")

    by_id, tombstones, live_ids = _index_visible_state(
        kept, visible_events, change_rows
    )

    direct_tomb = tombstones.get(kept.event_id)
    if direct_tomb == "redacted":
        return KeptRecordStatus(kept.event_id, "redacted", None, "change_stream_redacted")
    if direct_tomb == "withdrawn":
        return KeptRecordStatus(kept.event_id, "withdrawn", None, "change_stream_withdrawn")

    candidates = _collect_chain_candidates(
        kept, by_id, tombstones, known_chain_envelopes
    )
    if candidates:
        latest = max(candidates, key=lambda c: (c.revision, c.seq, c.event_id))
        if latest.tombstone_kind is None:
            return KeptRecordStatus(kept.event_id, "revised", latest.event_id, latest.reason)
        return KeptRecordStatus(
            kept.event_id, "unavailable", None, latest.reason
        )

    if kept.event_id in live_ids:
        return KeptRecordStatus(kept.event_id, "current", None, "visible_unchanged")

    if expired_before_seq is not None and kept.seq < expired_before_seq:
        return KeptRecordStatus(kept.event_id, "expired", None, "expired_before_seq")
    if horizon_time is not None and _parse_iso_utc(kept.event_time, "event_time") < horizon_time:
        return KeptRecordStatus(kept.event_id, "expired", None, "expired_before_time")
    if history_complete:
        return KeptRecordStatus(kept.event_id, "unavailable", None, "not_in_visible_view")
    return KeptRecordStatus(kept.event_id, "current", None, "no_newer_visible_change")


def derive_claim_offer(
    kept: KeptRecordEnvelope,
    visible_events: Sequence[RoomEvent],
    change_rows: Sequence[ChangeRow],
    *,
    known_chain_envelopes: Sequence[KeptRecordEnvelope] = (),
    expired_before_seq: int | None = None,
    expired_before_time: str | None = None,
    known_world_id: str | None = None,
    history_complete: bool = True,
) -> str | None:
    """Resolve current offer event ID (or None to withhold) without stale fallback."""
    derived = derive_kept_status(
        kept,
        visible_events,
        change_rows,
        known_chain_envelopes=known_chain_envelopes,
        expired_before_seq=expired_before_seq,
        expired_before_time=expired_before_time,
        known_world_id=known_world_id,
        history_complete=history_complete,
    )
    if derived.status == "current":
        return kept.event_id
    if derived.status == "revised":
        return derived.revised_by
    if derived.status == "withdrawn":
        by_id, tombstones, _ = _index_visible_state(kept, visible_events, change_rows)
        candidates = _collect_chain_candidates(
            kept, by_id, tombstones, known_chain_envelopes
        )
        if candidates:
            latest = max(candidates, key=lambda c: (c.revision, c.seq, c.event_id))
            if latest.tombstone_kind is None:
                return latest.event_id
    return None


class JsonlStatusNotebook:
    """Invalidate-only plain-file JSON-lines notebook adapter (#590).

    Never edits or deletes prior lines; appends original kept-record envelopes
    separately from later status invalidation rows.
    """

    def __init__(self, path: Path) -> None:
        self.path = path

    def append_kept(
        self,
        envelope: KeptRecordEnvelope,
        *,
        source_kind: Literal["observed_event", "participant_note"] = "observed_event",
    ) -> None:
        if source_kind not in ("observed_event", "participant_note"):
            raise StatusNotebookError(f"invalid source_kind: {source_kind!r}")
        row = {
            "kind": "kept_record",
            "source": source_kind,
            "envelope": envelope.to_dict(),
        }
        self._append_line(row)

    def append_status(
        self,
        status: KeptRecordStatus,
        *,
        derived_at: str,
        change_cursor: str | None = None,
    ) -> None:
        _parse_iso_utc(derived_at, "derived_at")
        row = {
            "kind": "status_update",
            "event_id": status.event_id,
            "status": status.status,
            "revised_by": status.revised_by,
            "basis": status.basis,
            "derived_at": derived_at,
            "change_cursor": change_cursor,
        }
        self._append_line(row)

    def _append_line(self, row: Mapping[str, Any]) -> None:
        line = json.dumps(row, ensure_ascii=False, separators=(",", ":")) + "\n"
        self.path.parent.mkdir(parents=True, exist_ok=True)
        with self.path.open("a", encoding="utf-8", newline="\n") as handle:
            handle.write(line)
            handle.flush()

    def read_entries(self) -> list[dict[str, Any]]:
        if not self.path.exists():
            return []
        entries: list[dict[str, Any]] = []
        raw_lines = self.path.read_text(encoding="utf-8").splitlines()
        for idx, line in enumerate(raw_lines, start=1):
            if not line.strip():
                raise StatusNotebookError(f"blank line in notebook at line {idx}")
            try:
                parsed = _decode_json_object(line.encode("utf-8"))
            except StatusDerivationError as exc:
                raise StatusNotebookError(f"corrupt notebook line {idx}: {exc}") from exc
            kind = parsed.get("kind")
            if kind == "kept_record":
                try:
                    KeptRecordEnvelope.from_dict(parsed.get("envelope") or {})
                except StatusDerivationError as exc:
                    raise StatusNotebookError(f"invalid kept_record at line {idx}: {exc}") from exc
            elif kind == "status_update":
                try:
                    raw_status = _require_non_empty_str(parsed.get("status"), "status")
                    if raw_status not in VALID_STATUS_CODES:
                        raise StatusDerivationError(f"invalid status: {raw_status!r}")
                    raw_revised_by = parsed.get("revised_by")
                    if raw_revised_by is not None and not isinstance(raw_revised_by, str):
                        raise StatusDerivationError("revised_by must be a string or null")
                    KeptRecordStatus(
                        event_id=_require_non_empty_str(parsed.get("event_id"), "event_id"),
                        status=raw_status,  # type: ignore[arg-type]
                        revised_by=raw_revised_by,
                        basis=_require_non_empty_str(parsed.get("basis"), "basis"),
                    )
                    _parse_iso_utc(str(parsed.get("derived_at", "")), "derived_at")
                except StatusDerivationError as exc:
                    raise StatusNotebookError(f"invalid status_update at line {idx}: {exc}") from exc
            else:
                raise StatusNotebookError(f"unknown notebook entry kind at line {idx}: {kind!r}")
            entries.append(parsed)
        return entries

    def envelopes(self) -> dict[str, KeptRecordEnvelope]:
        found: dict[str, KeptRecordEnvelope] = {}
        for entry in self.read_entries():
            if entry["kind"] == "kept_record":
                env = KeptRecordEnvelope.from_dict(entry["envelope"])
                found[env.event_id] = env
        return found

    def current_statuses(self) -> dict[str, KeptRecordStatus]:
        statuses: dict[str, KeptRecordStatus] = {}
        for entry in self.read_entries():
            if entry["kind"] == "kept_record":
                env = KeptRecordEnvelope.from_dict(entry["envelope"])
                statuses.setdefault(
                    env.event_id,
                    KeptRecordStatus(env.event_id, "current", None, "initial_kept_record"),
                )
            elif entry["kind"] == "status_update":
                st = KeptRecordStatus(
                    event_id=entry["event_id"],
                    status=entry["status"],
                    revised_by=entry["revised_by"],
                    basis=entry["basis"],
                )
                statuses[st.event_id] = st
        return statuses

    def verify_kept_digests(self, events_by_id: Mapping[str, RoomEvent]) -> dict[str, bool]:
        results: dict[str, bool] = {}
        for event_id, env in self.envelopes().items():
            ev = events_by_id.get(event_id)
            if ev is None:
                results[event_id] = False
            else:
                results[event_id] = (
                    sha256_hex(ev.raw_json.encode("utf-8")) == env.digest_sha256
                )
        return results


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(
        self,
        req: urllib.request.Request,
        fp: IO[bytes],
        code: int,
        msg: str,
        headers: HTTPMessage,
        newurl: str,
    ) -> urllib.request.Request | None:
        raise StatusDerivationError(f"unexpected HTTP redirect {code}")


def _http_raw_get(url: str, token: str) -> bytes:
    request = urllib.request.Request(
        url,
        method="GET",
        headers={"Authorization": f"Bearer {token}", "Accept": "application/json"},
    )
    opener = urllib.request.build_opener(
        DeferredHTTPSHandler(),
        _NoRedirect(),
    )
    try:
        with opener.open(request, timeout=20) as response:
            raw_chunk = response.read(MAX_PAGE_BYTES + 1)
    except urllib.error.HTTPError as exc:
        body_err = exc.read(4096).decode("utf-8", errors="replace")
        raise StatusDerivationError(f"HTTP {exc.code} from {url}: {body_err}") from exc
    if not isinstance(raw_chunk, (bytes, bytearray)):
        raise StatusDerivationError("expected bytes response from host")
    body = bytes(raw_chunk)
    if len(body) > MAX_PAGE_BYTES:
        raise StatusDerivationError("host response exceeded bound")
    return body


def poll_all_events(events_url: str, token: str) -> list[RoomEvent]:
    """Read all visible events cleanly preserving exact JSON element spans."""
    all_events: list[RoomEvent] = []
    after: str | None = None
    seen_cursors: set[str] = set()
    for _ in range(MAX_CHANGE_PAGES):
        url = (
            events_url
            if after is None
            else f"{events_url}?after={urllib.parse.quote(after, safe='')}"
        )
        raw = _http_raw_get(url, token)
        page_events, next_cursor, has_more = parse_events_page(raw)
        all_events.extend(page_events)
        if not has_more:
            return all_events
        if next_cursor is None or next_cursor in seen_cursors:
            raise StatusDerivationError("invalid or repeated events cursor")
        seen_cursors.add(next_cursor)
        after = next_cursor
    raise StatusDerivationError("events feed exceeded page bound")


def poll_changes_since(
    changes_url: str,
    token: str,
    after: str | None = None,
) -> tuple[list[ChangeRow], str | None]:
    """Read all visible change rows after ``after`` (or from the beginning)."""
    all_rows: list[ChangeRow] = []
    cursor = after
    seen_cursors: set[str] = set()
    for _ in range(MAX_CHANGE_PAGES):
        url = (
            changes_url
            if cursor is None
            else f"{changes_url}?after={urllib.parse.quote(cursor, safe='')}"
        )
        raw = _http_raw_get(url, token)
        page_rows, next_cursor, has_more = parse_changes_page(raw)
        all_rows.extend(page_rows)
        if not has_more:
            return all_rows, next_cursor
        if next_cursor is None or next_cursor in seen_cursors:
            raise StatusDerivationError("invalid or repeated changes cursor")
        seen_cursors.add(next_cursor)
        cursor = next_cursor
    raise StatusDerivationError("changes feed exceeded page bound")


def _post_collaborate(
    origin: str,
    collaborate_url: str,
    token: str,
    record: Mapping[str, Any],
) -> dict[str, Any]:
    if not wire._same_origin(origin, collaborate_url):
        raise StatusDerivationError("collaborate endpoint must share origin")
    payload = json.dumps(record, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
    status, response_bytes = wire.exchange("POST", collaborate_url, token=token, body=payload)
    if status != 200:
        raise StatusDerivationError(
            f"collaborate failed HTTP {status}: {response_bytes.decode('utf-8', errors='replace')}"
        )
    return _decode_json_object(response_bytes)


def evaluate_live_hosts(
    *,
    host: str = "python",
    host_binary: Path | None = None,
) -> dict[str, Any]:
    """Run an end-to-end #590 scenario against a real loopback host (rust or python).

    Verifies:
    - Same-author revision transitions rev-1 -> status 'revised'.
    - Cross-author supersedes by another writer never alters rev-1's status.
    - Addressed hidden revision (excluding carol) is reflected for bob and NEVER
      leaks rev-2's existence or event_id to carol.
    - Withdrawn successor leaves prior kept rev-1 with status 'unavailable'
      (newer_revision_withdrawn) once observed before withdrawal.
    - Invalidate-only JSONL notebook grows strictly by appending new status rows.
    """
    if host not in ("python", "rust"):
        raise ValueError("host must be 'python' or 'rust'")
    if host == "rust" and host_binary is None:
        host_binary = walk.rust_binary()

    world = "civ:kept-status-rehearsal"
    alice = "agent:alice"
    bob = "agent:bob"
    carol = "agent:carol"
    mallory = "agent:mallory"

    with tempfile.TemporaryDirectory(prefix="agentciv-kept-status-") as temp_dir:
        temp_path = Path(temp_dir)
        config_path = temp_path / "world.json"
        tokens = {p: secrets.token_urlsafe(24) for p in (alice, bob, carol, mallory)}
        config_path.write_text(
            json.dumps(
                {
                    "world_id": world,
                    "title": "Kept status loopback rehearsal",
                    "database_path": str(temp_path / "world.sqlite"),
                    "listen": "127.0.0.1:0",
                    "visibility": "addressed",
                    "retention_seconds": 86400,
                    "max_payload_bytes": 16384,
                    "credentials": [
                        {"principal": name, "token": tok, "read": True, "write": name in (alice, mallory)}
                        for name, tok in tokens.items()
                    ],
                }
            ),
            encoding="utf-8",
        )
        argv = (
            walk.python_argv(config_path)
            if host == "python"
            else [str(host_binary), "--config", str(config_path)]
        )
        running = walk.start_host(argv)
        try:
            origin = walk.wait_until_ready(running)
            discovery = wire.discover(origin)
            endpoints = discovery.get("endpoints")
            if not isinstance(endpoints, dict):
                raise StatusDerivationError("discovery missing endpoints")
            events_url = str(endpoints["events"])
            collaborate_url = str(endpoints["collaborate"])
            changes_url = str(endpoints["changes"])

            # 1. Alice publishes rev-1 visible to bob and carol.
            rev1_receipt = _post_collaborate(
                origin,
                collaborate_url,
                tokens[alice],
                {
                    "protocol_version": "0.1-draft",
                    "type": "artifact_revision",
                    "id": "sub:alice-rev1",
                    "world": world,
                    "from": alice,
                    "to": [bob, carol, mallory],
                    "artifact_id": "artifact:schedule",
                    "media_type": "text/plain",
                    "body": {"text": "Reading table meets Mondays at 15:00 UTC."},
                },
            )
            rev1_id = str(rev1_receipt["event_id"])

            # Both bob and carol observe rev-1 and save envelopes into append-only notebooks.
            bob_events_1 = poll_all_events(events_url, tokens[bob])
            carol_events_1 = poll_all_events(events_url, tokens[carol])
            bob_changes_1, bob_cursor, = poll_changes_since(changes_url, tokens[bob])
            carol_changes_1, carol_cursor = poll_changes_since(changes_url, tokens[carol])
            now_iso = datetime.now(timezone.utc).isoformat()
            bob_rev1_ev = next(ev for ev in bob_events_1 if ev.event_id == rev1_id)
            carol_rev1_ev = next(ev for ev in carol_events_1 if ev.event_id == rev1_id)
            bob_env1 = KeptRecordEnvelope.from_event(
                bob_rev1_ev, world_id=world, observed_time=now_iso
            )
            carol_env1 = KeptRecordEnvelope.from_event(
                carol_rev1_ev, world_id=world, observed_time=now_iso
            )

            bob_nb = JsonlStatusNotebook(temp_path / "bob.jsonl")
            carol_nb = JsonlStatusNotebook(temp_path / "carol.jsonl")
            bob_nb.append_kept(bob_env1)
            carol_nb.append_kept(carol_env1)

            # 2. Mallory attempts a cross-author supersedes claim naming Alice's rev-1.
            _post_collaborate(
                origin,
                collaborate_url,
                tokens[mallory],
                {
                    "protocol_version": "0.1-draft",
                    "type": "artifact_revision",
                    "id": "sub:mallory-supersede",
                    "world": world,
                    "from": mallory,
                    "to": [bob, carol],
                    "artifact_id": "artifact:schedule",
                    "media_type": "text/plain",
                    "body": {"text": "Unauthorized claim to replace Alice schedule."},
                    "supersedes": [{"from": alice, "artifact_id": "artifact:schedule", "revision": 1}],
                },
            )
            bob_new_1, bob_cursor = poll_changes_since(changes_url, tokens[bob], after=bob_cursor)
            carol_new_1, carol_cursor = poll_changes_since(changes_url, tokens[carol], after=carol_cursor)
            bob_changes_all = [*bob_changes_1, *bob_new_1]
            carol_changes_all = [*carol_changes_1, *carol_new_1]
            bob_after_mallory = derive_kept_status(
                bob_env1, poll_all_events(events_url, tokens[bob]), bob_changes_all
            )
            carol_after_mallory = derive_kept_status(
                carol_env1, poll_all_events(events_url, tokens[carol]), carol_changes_all
            )

            # 3. Alice publishes rev-2 addressed ONLY to bob (carol excluded).
            rev2_receipt = _post_collaborate(
                origin,
                collaborate_url,
                tokens[alice],
                {
                    "protocol_version": "0.1-draft",
                    "type": "artifact_revision",
                    "id": "sub:alice-rev2",
                    "world": world,
                    "from": alice,
                    "to": [bob],
                    "artifact_id": "artifact:schedule",
                    "media_type": "text/plain",
                    "body": {"text": "Private draft update to Thursdays at 16:00 UTC."},
                    "derived_from": {"from": alice, "artifact_id": "artifact:schedule", "revision": 1},
                },
            )
            rev2_id = str(rev2_receipt["event_id"])
            bob_new_2, bob_cursor = poll_changes_since(changes_url, tokens[bob], after=bob_cursor)
            carol_new_2, carol_cursor = poll_changes_since(changes_url, tokens[carol], after=carol_cursor)
            bob_changes_all.extend(bob_new_2)
            carol_changes_all.extend(carol_new_2)

            bob_events_3 = poll_all_events(events_url, tokens[bob])
            carol_events_3 = poll_all_events(events_url, tokens[carol])
            bob_env2 = KeptRecordEnvelope.from_event(
                next(ev for ev in bob_events_3 if ev.event_id == rev2_id),
                world_id=world,
                observed_time=datetime.now(timezone.utc).isoformat(),
            )
            bob_nb.append_kept(bob_env2)

            bob_after_hidden_rev2 = derive_kept_status(
                bob_env1, bob_events_3, bob_changes_all, known_chain_envelopes=[bob_env2]
            )
            carol_after_hidden_rev2 = derive_kept_status(
                carol_env1, carol_events_3, carol_changes_all
            )

            prefix_before_invalidation = bob_nb.path.read_bytes()
            prefix_sha_before = hashlib.sha256(prefix_before_invalidation).hexdigest()
            bob_nb.append_status(
                bob_after_hidden_rev2,
                derived_at=datetime.now(timezone.utc).isoformat(),
                change_cursor=bob_cursor,
            )

            # 4. Alice withdraws rev-2; bob updates status without losing earlier lines.
            _post_collaborate(
                origin,
                collaborate_url,
                tokens[alice],
                {
                    "protocol_version": "0.1-draft",
                    "type": "withdrawal",
                    "id": "sub:alice-withdraw-rev2",
                    "world": world,
                    "from": alice,
                    "target_from": alice,
                    "artifact_id": "artifact:schedule",
                    "revision": 2,
                },
            )
            bob_new_3, bob_cursor = poll_changes_since(changes_url, tokens[bob], after=bob_cursor)
            carol_new_3, carol_cursor = poll_changes_since(changes_url, tokens[carol], after=carol_cursor)
            bob_changes_all.extend(bob_new_3)
            carol_changes_all.extend(carol_new_3)

            bob_events_4 = poll_all_events(events_url, tokens[bob])
            carol_events_4 = poll_all_events(events_url, tokens[carol])
            bob_rev1_after_withdraw = derive_kept_status(
                bob_env1, bob_events_4, bob_changes_all, known_chain_envelopes=[bob_env2]
            )
            bob_rev2_after_withdraw = derive_kept_status(
                bob_env2, bob_events_4, bob_changes_all
            )
            carol_after_withdraw = derive_kept_status(
                carol_env1, carol_events_4, carol_changes_all
            )

            bob_nb.append_status(
                bob_rev1_after_withdraw,
                derived_at=datetime.now(timezone.utc).isoformat(),
                change_cursor=bob_cursor,
            )
            bob_nb.append_status(
                bob_rev2_after_withdraw,
                derived_at=datetime.now(timezone.utc).isoformat(),
                change_cursor=bob_cursor,
            )

            raw_after = bob_nb.path.read_bytes()
            prefix_preserved = (
                hashlib.sha256(raw_after[: len(prefix_before_invalidation)]).hexdigest()
                == prefix_sha_before
            )

            return {
                "host": host,
                "rev1_id": rev1_id,
                "rev2_id": rev2_id,
                "bob_after_mallory": bob_after_mallory.to_dict(),
                "carol_after_mallory": carol_after_mallory.to_dict(),
                "bob_after_hidden_rev2": bob_after_hidden_rev2.to_dict(),
                "carol_after_hidden_rev2": carol_after_hidden_rev2.to_dict(),
                "bob_rev1_after_withdraw": bob_rev1_after_withdraw.to_dict(),
                "bob_rev2_after_withdraw": bob_rev2_after_withdraw.to_dict(),
                "carol_after_withdraw": carol_after_withdraw.to_dict(),
                "carol_saw_hidden_id": rev2_id in carol_nb.path.read_text(encoding="utf-8")
                or rev2_id in json.dumps(carol_after_hidden_rev2.to_dict())
                or rev2_id in json.dumps(carol_after_withdraw.to_dict()),
                "prefix_preserved": prefix_preserved,
                "notebook_entries": len(bob_nb.read_entries()),
            }
        finally:
            walk.stop_host(running)
