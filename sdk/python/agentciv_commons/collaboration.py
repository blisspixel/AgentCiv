"""Collaboration extension (`collaboration.submit`) data types and payload builders."""

from __future__ import annotations

from dataclasses import dataclass, field
from typing import Any

from .sanitize import clean_single_line
from .wire import SdkError

PROTOCOL_VERSION = "0.1-draft"
MAX_CITED_REFERENCES = 16


@dataclass(frozen=True)
class ArtifactCitation:
    from_principal: str
    artifact_id: str
    revision: int

    def to_json(self) -> dict[str, Any]:
        if (
            not clean_single_line(self.from_principal, 1024)
            or not clean_single_line(self.artifact_id, 1024)
            or type(self.revision) is not int
            or self.revision < 1
        ):
            raise SdkError(
                "invalid_citation",
                "Citation requires non-empty from_principal, artifact_id, and integer revision >= 1.",
            )
        return {
            "from": self.from_principal,
            "artifact_id": self.artifact_id,
            "revision": self.revision,
        }


@dataclass(frozen=True)
class ContinuityNote:
    aim: str
    resume_hint: str


@dataclass(frozen=True)
class CheckpointBasis:
    checkpoint_root_sha256: str
    max_sequence: int


@dataclass(frozen=True)
class ArtifactRevisionDraft:
    artifact_id: str
    to: list[str]
    media_type: str
    body: dict[str, Any]
    record_id: str | None = None
    continuity_note: ContinuityNote | None = None
    derived_from: ArtifactCitation | None = None
    supersedes: list[ArtifactCitation] = field(default_factory=list)
    basis: CheckpointBasis | None = None
    addresses_objection: list[str] = field(default_factory=list)


@dataclass(frozen=True)
class ObjectionDraft:
    artifact_id: str
    target_from: str
    revision: int
    to: list[str]
    body: dict[str, Any]
    record_id: str | None = None


@dataclass(frozen=True)
class DeclineDraft:
    artifact_id: str
    target_from: str
    revision: int
    to: list[str]
    body: dict[str, Any]
    record_id: str | None = None


@dataclass(frozen=True)
class WithdrawalDraft:
    artifact_id: str
    target_from: str
    revision: int
    body: dict[str, Any] | None = None
    record_id: str | None = None


def _validate_recipients(to: list[str]) -> list[str]:
    if not to or any(not clean_single_line(item, 1024) for item in to):
        raise SdkError(
            "invalid_recipients",
            "Recipients (`to`) must be a non-empty list of clean principal identifiers.",
        )
    if len(set(to)) != len(to):
        raise SdkError("invalid_recipients", "Recipients (`to`) must be distinct.")
    return list(to)


def build_artifact_revision_payload(
    record_id: str,
    world: str,
    from_principal: str,
    draft: ArtifactRevisionDraft,
) -> dict[str, Any]:
    if not clean_single_line(draft.artifact_id, 1024) or not clean_single_line(
        draft.media_type, 256
    ):
        raise SdkError(
            "invalid_draft",
            "artifact_revision requires non-empty artifact_id and media_type.",
        )
    if not isinstance(draft.body, dict):
        raise SdkError("invalid_draft", "artifact_revision body must be a JSON object.")
    recipients = _validate_recipients(draft.to)

    obj: dict[str, Any] = {
        "protocol_version": PROTOCOL_VERSION,
        "type": "artifact_revision",
        "id": record_id,
        "artifact_id": draft.artifact_id,
        "world": world,
        "from": from_principal,
        "to": recipients,
        "media_type": draft.media_type,
        "body": draft.body,
    }
    if draft.continuity_note is not None:
        aim_len = len(draft.continuity_note.aim.encode("utf-8"))
        hint_len = len(draft.continuity_note.resume_hint.encode("utf-8"))
        if not (1 <= aim_len <= 1024 and 1 <= hint_len <= 1024):
            raise SdkError(
                "invalid_continuity_note",
                "continuity_note aim and resume_hint must be 1..=1024 bytes.",
            )
        obj["continuity_note"] = {
            "aim": draft.continuity_note.aim,
            "resume_hint": draft.continuity_note.resume_hint,
        }
    if draft.derived_from is not None:
        obj["derived_from"] = draft.derived_from.to_json()
    if draft.supersedes:
        if len(draft.supersedes) > MAX_CITED_REFERENCES:
            raise SdkError("invalid_supersedes", "supersedes allows at most 16 citations.")
        obj["supersedes"] = [c.to_json() for c in draft.supersedes]
    if draft.basis is not None:
        root = draft.basis.checkpoint_root_sha256
        if (
            len(root) != 64
            or any(ch not in "0123456789abcdef" for ch in root)
            or type(draft.basis.max_sequence) is not int
            or draft.basis.max_sequence < 1
        ):
            raise SdkError(
                "invalid_basis",
                "basis requires 64-hex checkpoint_root_sha256 and integer max_sequence >= 1.",
            )
        obj["basis"] = {
            "checkpoint_root_sha256": root,
            "max_sequence": draft.basis.max_sequence,
        }
    if draft.addresses_objection:
        if len(draft.addresses_objection) > MAX_CITED_REFERENCES or any(
            not clean_single_line(ev_id, 1024) for ev_id in draft.addresses_objection
        ):
            raise SdkError(
                "invalid_addresses_objection",
                "addresses_objection must cite 1..=16 valid event_ids.",
            )
        obj["addresses_objection"] = [
            {"event_id": ev_id} for ev_id in draft.addresses_objection
        ]
    return obj


def build_target_act_payload(
    kind: str,
    record_id: str,
    world: str,
    from_principal: str,
    artifact_id: str,
    target_from: str,
    revision: int,
    *,
    to: list[str] | None = None,
    body: dict[str, Any] | None = None,
) -> dict[str, Any]:
    if (
        not clean_single_line(artifact_id, 1024)
        or not clean_single_line(target_from, 1024)
        or type(revision) is not int
        or revision < 1
    ):
        raise SdkError(
            "invalid_target",
            "Target collaboration act requires artifact_id, target_from, and integer revision >= 1.",
        )
    obj: dict[str, Any] = {
        "protocol_version": PROTOCOL_VERSION,
        "type": kind,
        "id": record_id,
        "world": world,
        "from": from_principal,
        "artifact_id": artifact_id,
        "target_from": target_from,
        "revision": revision,
    }
    if to is not None:
        obj["to"] = _validate_recipients(to)
    if body is not None:
        if not isinstance(body, dict):
            raise SdkError("invalid_draft", "Collaboration act body must be a JSON object.")
        obj["body"] = body
    return obj
