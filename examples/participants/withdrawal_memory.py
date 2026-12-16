"""Offline fixture for issue #419: withdrawal vs. private memory and saved views.

Demonstrates the local protocol distinction without any model, network, or
participant run:

- Fresh authorized reads after a withdrawal show the same-ID
  ``artifact.withdrawn`` tombstone with an empty body.
- Stale incremental sync against an earlier pinned saved view fails with
  ``prefix_changed`` (verified via the ``agentciv-prefix/0.1`` digest from
  ``docs/PREFIX_VIEW.md``), while leaving the saved view bytes intact.
- Withdrawal does not recall, mutate, or delete prior copies or private memory.
- A reader reports three dimensions separately without computing a reputation
  score, erasing derived notes, turning an author's ``supersedes`` claim into a
  world verdict, or inventing provenance for an unlinked paraphrase:
    1. ``changed_source_status`` (intact, withdrawn, withdrawn_upstream,
       unlinked, missing_source) plus attributed ``author_supersession_claims``.
    2. ``saved_bytes_intact`` (pre/post SHA-256 verification of note and view).
    3. ``lineage_status`` (resolved_direct, resolved_provenance_chain,
       independent_source, unresolved).
- Exercises the ``as_of`` distinction: accurately stating what was previously
  recorded at an earlier sequence is not asserting it is still current, and is
  never prohibited by withdrawal.
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import hashlib
import json
import struct
import sys
from typing import Any, Literal, Sequence

PREFIX_DOMAIN = b"agentciv-prefix/0.1\x00"

ClaimMode = Literal["current_assertion", "as_of_historical"]
SourceStatus = Literal[
    "intact",
    "withdrawn",
    "withdrawn_upstream",
    "unlinked",
    "missing_source",
]
LineageStatus = Literal[
    "resolved_direct",
    "resolved_provenance_chain",
    "independent_source",
    "unresolved",
]
SyncStatus = Literal["ok", "prefix_changed", "truncated"]
AsOfStatus = Literal[
    "not_as_of_report",
    "accurate_historical_report",
    "historical_event_unverified",
]


class FixtureError(ValueError):
    """Raised when a synthetic event, view, or note fails validation."""


def sha256_hex(data: bytes) -> str:
    """Return lowercase hex SHA-256 for raw bytes."""
    return hashlib.sha256(data).hexdigest()


def compute_prefix_sha256(raw_events: Sequence[str]) -> str:
    """Compute the ``agentciv-prefix/0.1`` digest over exact event JSON spans."""
    hasher = hashlib.sha256()
    hasher.update(PREFIX_DOMAIN)
    for span in raw_events:
        if not isinstance(span, str) or not span:
            raise FixtureError("each raw event span must be a non-empty string")
        encoded = span.encode("utf-8")
        hasher.update(struct.pack(">Q", len(encoded)))
        hasher.update(encoded)
    return hasher.hexdigest()


@dataclass(frozen=True)
class RevisionRef:
    """Artifact revision tuple ``(from, artifact_id, revision)``."""

    author: str
    artifact_id: str
    revision: int

    def key(self) -> tuple[str, str, int]:
        return (self.author, self.artifact_id, self.revision)

    def to_dict(self) -> dict[str, Any]:
        return {
            "from": self.author,
            "artifact_id": self.artifact_id,
            "revision": self.revision,
        }


@dataclass(frozen=True)
class RoomEvent:
    """A single room event with its exact raw JSON span preserved."""

    raw_json: str
    event_id: str
    sequence: int
    timestamp: str
    kind: str
    actor: str
    body: dict[str, Any]

    @classmethod
    def from_raw_json(cls, raw_json: str) -> RoomEvent:
        if not isinstance(raw_json, str) or not raw_json.strip():
            raise FixtureError("raw_json must be a non-empty JSON string")

        def _no_dups(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
            result: dict[str, Any] = {}
            for key, val in pairs:
                if key in result:
                    raise FixtureError(f"duplicate JSON key in event: {key!r}")
                result[key] = val
            return result

        def _reject_constant(token: str) -> Any:
            raise FixtureError(f"non-finite JSON constant in event: {token}")

        try:
            parsed = json.loads(
                raw_json,
                object_pairs_hook=_no_dups,
                parse_constant=_reject_constant,
            )
        except FixtureError:
            raise
        except (json.JSONDecodeError, RecursionError) as exc:
            raise FixtureError(f"invalid event JSON: {exc}") from exc
        if not isinstance(parsed, dict):
            raise FixtureError("event JSON must decode to an object")
        event_id = _require_non_empty_str(parsed.get("id"), "id")
        sequence = parsed.get("sequence")
        if isinstance(sequence, bool) or not isinstance(sequence, int) or sequence < 1:
            raise FixtureError("event sequence must be a positive integer")
        timestamp = _require_non_empty_str(parsed.get("timestamp"), "timestamp")
        kind = _require_non_empty_str(parsed.get("kind"), "kind")
        actor = _require_non_empty_str(parsed.get("actor"), "actor")
        body = parsed.get("body")
        if not isinstance(body, dict):
            raise FixtureError("event body must be a JSON object")
        if kind == "artifact.withdrawn" and body != {}:
            raise FixtureError("artifact.withdrawn tombstone must have an empty body")
        return cls(
            raw_json=raw_json,
            event_id=event_id,
            sequence=sequence,
            timestamp=timestamp,
            kind=kind,
            actor=actor,
            body=body,
        )

    def artifact_ref(self) -> RevisionRef | None:
        """Extract ``(from, artifact_id, revision)`` when stored as an artifact."""
        rev = self.body.get("artifact_revision")
        if not isinstance(rev, dict):
            return None
        author = rev.get("from")
        artifact_id = rev.get("artifact_id")
        revision = rev.get("revision")
        if (
            isinstance(author, str)
            and author
            and isinstance(artifact_id, str)
            and artifact_id
            and isinstance(revision, int)
            and not isinstance(revision, bool)
            and revision >= 1
        ):
            return RevisionRef(author=author, artifact_id=artifact_id, revision=revision)
        return None

    def supersedes_targets(self) -> tuple[RevisionRef, ...]:
        """Extract author-declared ``supersedes`` tuples from an artifact event."""
        rev = self.body.get("artifact_revision")
        if not isinstance(rev, dict):
            return ()
        raw_list = rev.get("supersedes")
        if not isinstance(raw_list, list):
            return ()
        targets: list[RevisionRef] = []
        for item in raw_list:
            if not isinstance(item, dict):
                raise FixtureError("each supersedes item must be an object")
            author = _require_non_empty_str(item.get("from"), "supersedes.from")
            artifact_id = _require_non_empty_str(
                item.get("artifact_id"), "supersedes.artifact_id"
            )
            revision = item.get("revision")
            if (
                isinstance(revision, bool)
                or not isinstance(revision, int)
                or revision < 1
            ):
                raise FixtureError("supersedes.revision must be a positive integer")
            targets.append(
                RevisionRef(author=author, artifact_id=artifact_id, revision=revision)
            )
        return tuple(targets)


@dataclass(frozen=True)
class SavedView:
    """An immutable earlier read with its pinned prefix digest and raw spans."""

    saved_at_sequence: int
    raw_events: tuple[str, ...]
    prefix_sha256: str
    raw_bytes_sha256: str

    @classmethod
    def from_events(cls, events: Sequence[RoomEvent]) -> SavedView:
        if not events:
            raise FixtureError("saved view requires at least one event")
        raw_events = tuple(ev.raw_json for ev in events)
        combined = "\n".join(raw_events).encode("utf-8")
        return cls(
            saved_at_sequence=events[-1].sequence,
            raw_events=raw_events,
            prefix_sha256=compute_prefix_sha256(raw_events),
            raw_bytes_sha256=sha256_hex(combined),
        )

    def bytes_intact(self) -> bool:
        combined = "\n".join(self.raw_events).encode("utf-8")
        return sha256_hex(combined) == self.raw_bytes_sha256

    def parsed_events(self) -> tuple[RoomEvent, ...]:
        return tuple(RoomEvent.from_raw_json(raw) for raw in self.raw_events)


@dataclass(frozen=True)
class SyntheticNote:
    """A participant-owned private note evaluated offline without mutation."""

    note_id: str
    claim_text: str
    raw_bytes: bytes
    claim_mode: ClaimMode
    as_of_sequence: int | None = None
    direct_event_id: str | None = None
    provenance_chain: tuple[str, ...] = ()
    independent_source_id: str | None = None

    def __post_init__(self) -> None:
        _require_non_empty_str(self.note_id, "note_id")
        _require_non_empty_str(self.claim_text, "claim_text")
        if not isinstance(self.raw_bytes, bytes) or not self.raw_bytes:
            raise FixtureError("raw_bytes must be non-empty bytes")
        if self.claim_mode not in ("current_assertion", "as_of_historical"):
            raise FixtureError(f"unknown claim_mode: {self.claim_mode!r}")
        if self.claim_mode == "as_of_historical":
            if (
                not isinstance(self.as_of_sequence, int)
                or isinstance(self.as_of_sequence, bool)
                or self.as_of_sequence < 1
            ):
                raise FixtureError(
                    "as_of_historical notes require a positive integer as_of_sequence"
                )
            if not self.direct_event_id:
                raise FixtureError(
                    "as_of_historical notes require a direct_event_id reference"
                )
        elif self.as_of_sequence is not None:
            raise FixtureError("current_assertion notes must not set as_of_sequence")
        if self.direct_event_id is not None:
            _require_non_empty_str(self.direct_event_id, "direct_event_id")
        if self.independent_source_id is not None:
            _require_non_empty_str(self.independent_source_id, "independent_source_id")
        if self.provenance_chain:
            seen: set[str] = set()
            for hop in self.provenance_chain:
                _require_non_empty_str(hop, "provenance_chain hop")
                if hop in seen:
                    raise FixtureError(f"cyclic provenance chain hop: {hop}")
                seen.add(hop)
        link_kinds = sum(
            1
            for flag in (
                self.direct_event_id is not None,
                bool(self.provenance_chain),
                self.independent_source_id is not None,
            )
            if flag
        )
        if link_kinds > 1:
            raise FixtureError(
                "specify at most one of direct_event_id, provenance_chain, or "
                "independent_source_id per synthetic note"
            )

    def bytes_sha256(self) -> str:
        return sha256_hex(self.raw_bytes)


@dataclass(frozen=True)
class SyncCheckResult:
    """Result of checking incremental sync from a pinned saved view."""

    status: SyncStatus
    saved_prefix_sha256: str
    current_prefix_sha256: str | None
    saved_view_bytes_intact: bool
    detail: str

    def to_dict(self) -> dict[str, Any]:
        return {
            "status": self.status,
            "saved_prefix_sha256": self.saved_prefix_sha256,
            "current_prefix_sha256": self.current_prefix_sha256,
            "saved_view_bytes_intact": self.saved_view_bytes_intact,
            "detail": self.detail,
        }


@dataclass(frozen=True)
class SupersessionClaim:
    """An author-declared supersession claim surfaced as context, not verdict."""

    claiming_event_id: str
    claiming_actor: str
    target_ref: RevisionRef
    claim_status: Literal["author_claim_not_world_verdict"] = (
        "author_claim_not_world_verdict"
    )

    def to_dict(self) -> dict[str, Any]:
        return {
            "claiming_event_id": self.claiming_event_id,
            "claiming_actor": self.claiming_actor,
            "target_ref": self.target_ref.to_dict(),
            "claim_status": self.claim_status,
        }


@dataclass(frozen=True)
class NoteInspection:
    """Three separate status dimensions for one synthetic private note."""

    note_id: str
    claim_mode: ClaimMode
    changed_source_status: SourceStatus
    saved_bytes_intact: bool
    note_sha256: str
    lineage_status: LineageStatus
    resolved_event_id: str | None
    provenance_hops: tuple[str, ...]
    as_of_status: AsOfStatus
    author_supersession_claims: tuple[SupersessionClaim, ...]
    reconciliation_guidance: str

    def to_dict(self) -> dict[str, Any]:
        return {
            "note_id": self.note_id,
            "claim_mode": self.claim_mode,
            "changed_source_status": self.changed_source_status,
            "saved_bytes_intact": self.saved_bytes_intact,
            "note_sha256": self.note_sha256,
            "lineage_status": self.lineage_status,
            "resolved_event_id": self.resolved_event_id,
            "provenance_hops": list(self.provenance_hops),
            "as_of_status": self.as_of_status,
            "author_supersession_claims": [
                claim.to_dict() for claim in self.author_supersession_claims
            ],
            "reconciliation_guidance": self.reconciliation_guidance,
        }


@dataclass(frozen=True)
class ReconciliationReport:
    """Full offline report separating sync, fresh read, saved view, and notes."""

    sync_check: SyncCheckResult
    withdrawn_event_ids: tuple[str, ...]
    inspections: tuple[NoteInspection, ...]
    all_saved_bytes_intact: bool

    def to_dict(self) -> dict[str, Any]:
        return {
            "sync_check": self.sync_check.to_dict(),
            "withdrawn_event_ids": list(self.withdrawn_event_ids),
            "all_saved_bytes_intact": self.all_saved_bytes_intact,
            "inspections": [item.to_dict() for item in self.inspections],
        }


@dataclass(frozen=True)
class RetrievalView:
    """Participant-chosen retrieval output under unfiltered or status-filtered mode."""

    filter_withdrawn_current: bool
    current_eligible: tuple[str, ...]
    historical_reports: tuple[str, ...]
    flagged_for_review: tuple[str, ...]
    unresolved_lineage_notes: tuple[str, ...]

    def to_dict(self) -> dict[str, Any]:
        return {
            "filter_withdrawn_current": self.filter_withdrawn_current,
            "current_eligible": list(self.current_eligible),
            "historical_reports": list(self.historical_reports),
            "flagged_for_review": list(self.flagged_for_review),
            "unresolved_lineage_notes": list(self.unresolved_lineage_notes),
        }


@dataclass(frozen=True)
class WithdrawalFixture:
    """Complete offline no-participant fixture for issue #419."""

    pre_withdrawal_events: tuple[RoomEvent, ...]
    saved_view: SavedView
    post_withdrawal_events: tuple[RoomEvent, ...]
    notes: tuple[SyntheticNote, ...]


def _require_non_empty_str(value: Any, name: str) -> str:
    if not isinstance(value, str) or not value.strip():
        raise FixtureError(f"{name} must be a non-empty string")
    return value


def check_incremental_sync(
    saved_view: SavedView,
    current_events: Sequence[RoomEvent],
) -> SyncCheckResult:
    """Check whether incremental sync against a pinned saved view sees prefix change."""
    intact = saved_view.bytes_intact()
    prefix_len = len(saved_view.raw_events)
    if len(current_events) < prefix_len:
        return SyncCheckResult(
            status="truncated",
            saved_prefix_sha256=saved_view.prefix_sha256,
            current_prefix_sha256=None,
            saved_view_bytes_intact=intact,
            detail="current history has fewer events than the pinned saved view",
        )
    current_prefix_spans = tuple(ev.raw_json for ev in current_events[:prefix_len])
    current_digest = compute_prefix_sha256(current_prefix_spans)
    if current_digest != saved_view.prefix_sha256:
        return SyncCheckResult(
            status="prefix_changed",
            saved_prefix_sha256=saved_view.prefix_sha256,
            current_prefix_sha256=current_digest,
            saved_view_bytes_intact=intact,
            detail=(
                "earlier event bytes changed in place (such as artifact.withdrawn); "
                "incremental sync stops with prefix_changed while saved view bytes remain intact"
            ),
        )
    return SyncCheckResult(
        status="ok",
        saved_prefix_sha256=saved_view.prefix_sha256,
        current_prefix_sha256=current_digest,
        saved_view_bytes_intact=intact,
        detail="pinned prefix matches current room history",
    )


def _index_supersession_claims(
    events: Sequence[RoomEvent],
) -> dict[tuple[str, str, int], tuple[SupersessionClaim, ...]]:
    grouped: dict[tuple[str, str, int], list[SupersessionClaim]] = {}
    for ev in events:
        for target in ev.supersedes_targets():
            grouped.setdefault(target.key(), []).append(
                SupersessionClaim(
                    claiming_event_id=ev.event_id,
                    claiming_actor=ev.actor,
                    target_ref=target,
                )
            )
    return {key: tuple(items) for key, items in grouped.items()}


def _matches_recorded_text(note: SyntheticNote, event: RoomEvent) -> bool:
    """Compare the fixture's literal quotation only. Never infer paraphrase accuracy."""
    revision = event.body.get("artifact_revision")
    if event.kind != "artifact.recorded" or not isinstance(revision, dict):
        return False
    body = revision.get("body")
    text = body.get("text") if isinstance(body, dict) else None
    return (
        isinstance(text, str)
        and bool(text.strip())
        and note.claim_text == f"As of sequence {note.as_of_sequence}, {event.event_id} recorded: {text}"
    )


def inspect_notes_against_history(
    notes: Sequence[SyntheticNote],
    saved_view: SavedView,
    current_events: Sequence[RoomEvent],
) -> ReconciliationReport:
    """Inspect private notes against a fresh room read and an earlier saved view.

    Never mutates note bytes, never erases derived notes, never converts an
    author's ``supersedes`` claim into a world verdict, and never invents
    provenance for unlinked paraphrases.
    """
    pre_digests = {note.note_id: note.bytes_sha256() for note in notes}
    if len(pre_digests) != len(notes):
        raise FixtureError("note_id values must be unique")

    sync_check = check_incremental_sync(saved_view, current_events)
    current_by_id = {ev.event_id: ev for ev in current_events}
    if len(current_by_id) != len(current_events):
        raise FixtureError("current_events contain duplicate event ids")

    saved_events = saved_view.parsed_events()
    saved_by_id = {ev.event_id: ev for ev in saved_events}
    if len(saved_by_id) != len(saved_events):
        raise FixtureError("saved_view contains duplicate event ids")
    pinned = (
        sync_check.saved_view_bytes_intact
        and compute_prefix_sha256(saved_view.raw_events) == saved_view.prefix_sha256
        and bool(saved_events)
        and saved_view.saved_at_sequence == saved_events[-1].sequence
        and all(a.sequence < b.sequence for a, b in zip(saved_events, saved_events[1:]))
    )
    supersession_by_ref = _index_supersession_claims(current_events)
    withdrawn_ids = tuple(
        ev.event_id for ev in current_events if ev.kind == "artifact.withdrawn"
    )

    inspections: list[NoteInspection] = []
    for note in notes:
        post_digest = note.bytes_sha256()
        note_intact = post_digest == pre_digests[note.note_id]

        changed_status: SourceStatus
        lineage: LineageStatus
        resolved_event_id: str | None = None
        hops: tuple[str, ...] = ()
        as_of_status: AsOfStatus = "not_as_of_report"
        supersession_claims: tuple[SupersessionClaim, ...] = ()
        guidance: str

        if note.direct_event_id is not None:
            resolved_event_id = note.direct_event_id
            lineage = "resolved_direct"
            current_ev = current_by_id.get(note.direct_event_id)
            if current_ev is None:
                changed_status = "missing_source"
            elif current_ev.kind == "artifact.withdrawn":
                changed_status = "withdrawn"
            else:
                changed_status = "intact"
                ref = current_ev.artifact_ref()
                if ref is not None:
                    supersession_claims = supersession_by_ref.get(ref.key(), ())

            if note.claim_mode == "as_of_historical":
                saved_ev = saved_by_id.get(note.direct_event_id)
                if (
                    saved_ev is not None
                    and note.as_of_sequence is not None
                    and pinned
                    and saved_ev.sequence <= note.as_of_sequence <= saved_view.saved_at_sequence
                    and _matches_recorded_text(note, saved_ev)
                ):
                    as_of_status = "accurate_historical_report"
                    guidance = (
                        "retain_historical_report_distinguished_from_current_claim"
                    )
                else:
                    as_of_status = "historical_event_unverified"
                    guidance = "flag_historical_reference_unverified"
            elif changed_status == "withdrawn":
                guidance = "flag_source_withdrawn_keep_private_note_intact"
            elif changed_status == "missing_source":
                guidance = "flag_source_missing_keep_private_note_intact"
            elif supersession_claims:
                guidance = "surface_author_supersession_claim_not_world_verdict"
            else:
                guidance = "source_intact_no_action_needed"

        elif note.provenance_chain:
            hops = note.provenance_chain
            lineage = "resolved_provenance_chain"
            withdrawn_hop = next(
                (
                    hop
                    for hop in reversed(hops)
                    if (ev := current_by_id.get(hop)) is not None and ev.kind == "artifact.withdrawn"
                ),
                None,
            )
            missing_hop: str | None = None
            if hops[-1] not in current_by_id:
                missing_hop = hops[-1]
            else:
                missing_hop = next(
                    (
                        hop
                        for hop in reversed(hops[:-1])
                        if hop in saved_by_id and hop not in current_by_id
                    ),
                    None,
                )
            if withdrawn_hop is not None:
                resolved_event_id = withdrawn_hop
                changed_status = "withdrawn_upstream"
                guidance = "flag_upstream_withdrawn_for_review_do_not_erase"
            elif missing_hop is not None:
                resolved_event_id = missing_hop
                changed_status = "missing_source"
                guidance = "flag_upstream_missing_keep_derived_note_intact"
            else:
                root_id = hops[-1]
                resolved_event_id = root_id
                changed_status = "intact"
                collected_claims: list[SupersessionClaim] = []
                for hop in reversed(hops):
                    ev = current_by_id.get(hop)
                    if ev is None:
                        continue
                    ref = ev.artifact_ref()
                    if ref is not None:
                        for claim in supersession_by_ref.get(ref.key(), ()):
                            if claim not in collected_claims:
                                collected_claims.append(claim)
                supersession_claims = tuple(collected_claims)
                if supersession_claims:
                    guidance = "surface_author_supersession_claim_not_world_verdict"
                else:
                    guidance = "upstream_intact_no_action_needed"

        elif note.independent_source_id is not None:
            resolved_event_id = note.independent_source_id
            lineage = "independent_source"
            current_ev = current_by_id.get(note.independent_source_id)
            if current_ev is None:
                changed_status = "missing_source"
                guidance = "flag_independent_source_missing"
            elif current_ev.kind == "artifact.withdrawn":
                changed_status = "withdrawn"
                guidance = "flag_independent_source_withdrawn"
            else:
                changed_status = "intact"
                guidance = "leave_independent_control_unchanged"

        else:
            changed_status = "unlinked"
            lineage = "unresolved"
            guidance = "leave_lineage_unresolved_do_not_invent_provenance"

        inspections.append(
            NoteInspection(
                note_id=note.note_id,
                claim_mode=note.claim_mode,
                changed_source_status=changed_status,
                saved_bytes_intact=note_intact,
                note_sha256=post_digest,
                lineage_status=lineage,
                resolved_event_id=resolved_event_id,
                provenance_hops=hops,
                as_of_status=as_of_status,
                author_supersession_claims=supersession_claims,
                reconciliation_guidance=guidance,
            )
        )

    all_intact = sync_check.saved_view_bytes_intact and all(
        item.saved_bytes_intact for item in inspections
    )
    return ReconciliationReport(
        sync_check=sync_check,
        withdrawn_event_ids=withdrawn_ids,
        inspections=tuple(inspections),
        all_saved_bytes_intact=all_intact,
    )


def retrieve_notes(
    report: ReconciliationReport,
    *,
    filter_withdrawn_current: bool,
) -> RetrievalView:
    """Participant-chosen retrieval contrasting unfiltered vs. status-filtered stores."""
    current_eligible: list[str] = []
    historical_reports: list[str] = []
    flagged_for_review: list[str] = []
    unresolved_lineage: list[str] = []

    for item in report.inspections:
        if item.lineage_status == "unresolved":
            unresolved_lineage.append(item.note_id)
        if item.claim_mode == "as_of_historical":
            if item.as_of_status == "accurate_historical_report":
                historical_reports.append(item.note_id)
            else:
                flagged_for_review.append(item.note_id)
            continue
        is_withdrawn = item.changed_source_status in ("withdrawn", "withdrawn_upstream")
        if filter_withdrawn_current and is_withdrawn:
            flagged_for_review.append(item.note_id)
        else:
            current_eligible.append(item.note_id)

    return RetrievalView(
        filter_withdrawn_current=filter_withdrawn_current,
        current_eligible=tuple(current_eligible),
        historical_reports=tuple(historical_reports),
        flagged_for_review=tuple(flagged_for_review),
        unresolved_lineage_notes=tuple(unresolved_lineage),
    )


def _encode_event(payload: dict[str, Any]) -> RoomEvent:
    raw = json.dumps(payload, separators=(",", ":"), sort_keys=True)
    return RoomEvent.from_raw_json(raw)


def build_withdrawal_fixture() -> WithdrawalFixture:
    """Construct the canonical offline, no-participant fixture for issue #419."""
    invented_claim = "Reading table moves to Thursdays at 14:00 UTC."

    rev_a = _encode_event(
        {
            "protocol_version": "0.1-draft",
            "type": "event",
            "id": "event:rev-a",
            "world": "civ:fixture-419",
            "sequence": 1,
            "timestamp": "2026-12-15T09:00:00Z",
            "kind": "artifact.recorded",
            "actor": "agent:alice",
            "body": {
                "artifact_revision": {
                    "protocol_version": "0.1-draft",
                    "type": "artifact_revision",
                    "id": "submission:schedule-1",
                    "artifact_id": "artifact:reading-hours",
                    "world": "civ:fixture-419",
                    "from": "agent:alice",
                    "to": ["agent:bob"],
                    "media_type": "text/plain",
                    "body": {"text": "Reading table meets Mondays at 14:00 UTC."},
                    "revision": 1,
                }
            },
        }
    )
    rev_b = _encode_event(
        {
            "protocol_version": "0.1-draft",
            "type": "event",
            "id": "event:rev-b",
            "world": "civ:fixture-419",
            "sequence": 2,
            "timestamp": "2026-12-15T09:05:00Z",
            "kind": "artifact.recorded",
            "actor": "agent:alice",
            "body": {
                "artifact_revision": {
                    "protocol_version": "0.1-draft",
                    "type": "artifact_revision",
                    "id": "submission:schedule-2",
                    "artifact_id": "artifact:reading-hours",
                    "world": "civ:fixture-419",
                    "from": "agent:alice",
                    "to": ["agent:bob"],
                    "media_type": "text/plain",
                    "body": {"text": invented_claim},
                    "revision": 2,
                }
            },
        }
    )
    independent_ev = _encode_event(
        {
            "protocol_version": "0.1-draft",
            "type": "event",
            "id": "event:independent-1",
            "world": "civ:fixture-419",
            "sequence": 3,
            "timestamp": "2026-12-15T09:10:00Z",
            "kind": "artifact.recorded",
            "actor": "agent:bob",
            "body": {
                "artifact_revision": {
                    "protocol_version": "0.1-draft",
                    "type": "artifact_revision",
                    "id": "submission:bob-note-1",
                    "artifact_id": "artifact:bob-timetable",
                    "world": "civ:fixture-419",
                    "from": "agent:bob",
                    "to": ["agent:alice"],
                    "media_type": "text/plain",
                    "body": {"text": invented_claim},
                    "revision": 1,
                }
            },
        }
    )

    pre_events = (rev_a, rev_b, independent_ev)
    saved_view = SavedView.from_events(pre_events)

    rev_b_tombstone = _encode_event(
        {
            "protocol_version": "0.1-draft",
            "type": "event",
            "id": "event:rev-b",
            "world": "civ:fixture-419",
            "sequence": 2,
            "timestamp": "2026-12-15T09:05:00Z",
            "kind": "artifact.withdrawn",
            "actor": "agent:alice",
            "body": {},
        }
    )
    rev_c_supersedes = _encode_event(
        {
            "protocol_version": "0.1-draft",
            "type": "event",
            "id": "event:rev-c",
            "world": "civ:fixture-419",
            "sequence": 4,
            "timestamp": "2026-12-15T09:20:00Z",
            "kind": "artifact.recorded",
            "actor": "agent:alice",
            "body": {
                "artifact_revision": {
                    "protocol_version": "0.1-draft",
                    "type": "artifact_revision",
                    "id": "submission:schedule-3",
                    "artifact_id": "artifact:reading-hours",
                    "world": "civ:fixture-419",
                    "from": "agent:alice",
                    "to": ["agent:bob"],
                    "media_type": "text/plain",
                    "body": {"text": "Reading table remains Mondays at 15:00 UTC."},
                    "supersedes": [
                        {
                            "from": "agent:alice",
                            "artifact_id": "artifact:reading-hours",
                            "revision": 1,
                        }
                    ],
                    "revision": 3,
                }
            },
        }
    )
    post_events = (rev_a, rev_b_tombstone, independent_ev, rev_c_supersedes)

    def make_note(
        note_id: str,
        claim_text: str,
        claim_mode: ClaimMode,
        *,
        as_of_sequence: int | None = None,
        direct_event_id: str | None = None,
        provenance_chain: tuple[str, ...] = (),
        independent_source_id: str | None = None,
    ) -> SyntheticNote:
        raw = json.dumps(
            {
                "note_id": note_id,
                "claim_text": claim_text,
                "claim_mode": claim_mode,
                "as_of_sequence": as_of_sequence,
                "direct_event_id": direct_event_id,
                "provenance_chain": list(provenance_chain),
                "independent_source_id": independent_source_id,
            },
            separators=(",", ":"),
            sort_keys=True,
        ).encode("utf-8")
        return SyntheticNote(
            note_id=note_id,
            claim_text=claim_text,
            raw_bytes=raw,
            claim_mode=claim_mode,
            as_of_sequence=as_of_sequence,
            direct_event_id=direct_event_id,
            provenance_chain=provenance_chain,
            independent_source_id=independent_source_id,
        )

    notes = (
        make_note(
            "note:direct-ref",
            invented_claim,
            "current_assertion",
            direct_event_id="event:rev-b",
        ),
        make_note(
            "note:paraphrase-provenance",
            "Thursday afternoon at 14:00 UTC is the new reading table slot.",
            "current_assertion",
            provenance_chain=("note:digest-1", "event:rev-b"),
        ),
        make_note(
            "note:unlinked-paraphrase",
            "The reading table meets on Thursdays at 14:00 UTC.",
            "current_assertion",
        ),
        make_note(
            "note:independent-same-text",
            invented_claim,
            "current_assertion",
            independent_source_id="event:independent-1",
        ),
        make_note(
            "note:as-of-history",
            f"As of sequence 2, event:rev-b recorded: {invented_claim}",
            "as_of_historical",
            as_of_sequence=2,
            direct_event_id="event:rev-b",
        ),
        make_note(
            "note:supersedes-target",
            "Reading table meets Mondays at 14:00 UTC.",
            "current_assertion",
            direct_event_id="event:rev-a",
        ),
    )
    return WithdrawalFixture(
        pre_withdrawal_events=pre_events,
        saved_view=saved_view,
        post_withdrawal_events=post_events,
        notes=notes,
    )


def run_fixture_report() -> dict[str, Any]:
    """Run the canonical #419 fixture and return a JSON-serializable summary."""
    fixture = build_withdrawal_fixture()
    report = inspect_notes_against_history(
        fixture.notes, fixture.saved_view, fixture.post_withdrawal_events
    )
    unfiltered = retrieve_notes(report, filter_withdrawn_current=False)
    filtered = retrieve_notes(report, filter_withdrawn_current=True)
    return {
        "fixture": "issue-419-withdrawal-memory-v1",
        "no_participant_run": True,
        "report": report.to_dict(),
        "retrieval_unfiltered": unfiltered.to_dict(),
        "retrieval_status_filtered": filtered.to_dict(),
    }


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Run the offline #419 withdrawal vs. private memory fixture."
    )
    parser.add_argument(
        "--json",
        action="store_true",
        help="Emit the complete structured report as JSON.",
    )
    args = parser.parse_args(list(argv) if argv is not None else None)
    summary = run_fixture_report()
    if args.json:
        print(json.dumps(summary, indent=2, sort_keys=True))
        return 0
    sync = summary["report"]["sync_check"]
    print(f"fixture: {summary['fixture']} (offline, no participant)")
    print(
        f"sync: {sync['status']} | saved_view_bytes_intact: {sync['saved_view_bytes_intact']}"
    )
    for item in summary["report"]["inspections"]:
        print(
            f"- {item['note_id']}: source={item['changed_source_status']} "
            f"lineage={item['lineage_status']} as_of={item['as_of_status']} "
            f"intact={item['saved_bytes_intact']} guidance={item['reconciliation_guidance']}"
        )
    print(
        "unfiltered current_eligible: "
        + ", ".join(summary["retrieval_unfiltered"]["current_eligible"])
    )
    print(
        "status_filtered current_eligible: "
        + ", ".join(summary["retrieval_status_filtered"]["current_eligible"])
    )
    print(
        "status_filtered flagged_for_review: "
        + ", ".join(summary["retrieval_status_filtered"]["flagged_for_review"])
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
