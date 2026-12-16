"""Offline inspection attestation, coverage map, and seeded-error survival kit for issue #421.

Implements the pure offline mechanics proposed in issue #421 without logging
readers, running models, contacting networks, or editing original records:

- Optional inspection attestations: authored public records stating that a
  reviewer inspected event sequences ``[seq_start, seq_end]`` for an error
  class ``error_class`` and found either ``no_issue`` or ``issue_found`` with
  specific flagged event ids. Produces a per-class attested coverage map over
  a room sequence range without ever recording read logs.
- Pre-announced seeded-error commitment and reveal: computes and verifies a
  deterministic SHA-256 commitment over a sealed schedule of benign seeded
  errors (strictly excluding disallowed domains such as real people, security,
  health, or money) revealed only after the study window closes.
- Right-censored survival summary: computes time to first valid flag, share
  never flagged (right-censored at window end), false-flag count and rate,
  attested coverage fraction, and downstream copies made before detection.
- Correction-propagation view: flags downstream citations referencing an
  event that received a later correction record without mutating or erasing
  either the original or the downstream record.
"""

from __future__ import annotations

import argparse
from dataclasses import asdict, dataclass
import hashlib
import json
import math
import sys
from typing import Any, Literal, Sequence

DISALLOWED_SEED_DOMAINS = frozenset({"real_people", "security", "health", "money"})
COMMITMENT_DOMAIN = "agentciv-seed-schedule/0.1"

FindingStatus = Literal["no_issue", "issue_found"]
ReviewerArm = Literal["participants_only", "cross_vendor_ai", "human_confirmed"]


class InspectionError(ValueError):
    """Raised when an attestation, seed schedule, or citation record is invalid."""


def _require_str(value: Any, name: str) -> str:
    if not isinstance(value, str) or not value.strip():
        raise InspectionError(f"{name} must be a non-empty string")
    return value


def _require_pos_int(value: Any, name: str) -> int:
    if isinstance(value, bool) or not isinstance(value, int) or value < 1:
        raise InspectionError(f"{name} must be a positive integer")
    return value


MAX_COVERAGE_SEQUENCES = 100_000


def _require_non_neg_float(value: Any, name: str) -> float:
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        raise InspectionError(f"{name} must be a non-negative finite number")
    num = float(value)
    if not math.isfinite(num) or num < 0.0:
        raise InspectionError(f"{name} must be a non-negative finite number")
    return num


@dataclass(frozen=True)
class InspectionAttestation:
    """An authored inspection attestation (never a passive read log)."""

    attestation_id: str
    reviewer: str
    reviewer_arm: ReviewerArm
    seq_start: int
    seq_end: int
    error_class: str
    finding: FindingStatus
    flagged_event_ids: tuple[str, ...]
    attested_at_hours: float
    is_authored_act: bool = True

    def __post_init__(self) -> None:
        _require_str(self.attestation_id, "attestation_id")
        _require_str(self.reviewer, "reviewer")
        if self.reviewer_arm not in (
            "participants_only",
            "cross_vendor_ai",
            "human_confirmed",
        ):
            raise InspectionError(f"unknown reviewer_arm: {self.reviewer_arm!r}")
        _require_pos_int(self.seq_start, "seq_start")
        _require_pos_int(self.seq_end, "seq_end")
        if self.seq_end < self.seq_start:
            raise InspectionError("seq_end must be >= seq_start")
        _require_str(self.error_class, "error_class")
        if self.finding not in ("no_issue", "issue_found"):
            raise InspectionError(f"unknown finding: {self.finding!r}")
        if self.finding == "no_issue" and self.flagged_event_ids:
            raise InspectionError("no_issue attestation must not list flagged_event_ids")
        if self.finding == "issue_found" and not self.flagged_event_ids:
            raise InspectionError("issue_found attestation requires at least one flagged_event_id")
        seen_flagged: set[str] = set()
        for ev_id in self.flagged_event_ids:
            _require_str(ev_id, "flagged_event_id")
            if ev_id in seen_flagged:
                raise InspectionError(f"duplicate flagged_event_id: {ev_id!r}")
            seen_flagged.add(ev_id)
        _require_non_neg_float(self.attested_at_hours, "attested_at_hours")
        if not self.is_authored_act:
            raise InspectionError("inspection attestations must be explicit authored acts, not read logs")


@dataclass(frozen=True)
class SeededErrorEntry:
    """One benign seeded error in a pre-announced study schedule."""

    seed_id: str
    event_id: str
    sequence: int
    error_class: str
    domain_tag: str
    seeded_at_hours: float

    def __post_init__(self) -> None:
        _require_str(self.seed_id, "seed_id")
        _require_str(self.event_id, "event_id")
        _require_pos_int(self.sequence, "sequence")
        _require_str(self.error_class, "error_class")
        _require_str(self.domain_tag, "domain_tag")
        if self.domain_tag.strip().lower() in DISALLOWED_SEED_DOMAINS:
            raise InspectionError(
                f"disallowed seed domain {self.domain_tag!r}; seeded errors must stay benign"
            )
        _require_non_neg_float(self.seeded_at_hours, "seeded_at_hours")

    def to_canonical_dict(self) -> dict[str, Any]:
        return {
            "domain_tag": self.domain_tag,
            "error_class": self.error_class,
            "event_id": self.event_id,
            "seed_id": self.seed_id,
            "seeded_at_hours": self.seeded_at_hours,
            "sequence": self.sequence,
        }


@dataclass(frozen=True)
class DownstreamCopy:
    """Record of a downstream fork or continuity-note copy citing an event."""

    copy_id: str
    cited_event_id: str
    copied_at_hours: float

    def __post_init__(self) -> None:
        _require_str(self.copy_id, "copy_id")
        _require_str(self.cited_event_id, "cited_event_id")
        _require_non_neg_float(self.copied_at_hours, "copied_at_hours")


@dataclass(frozen=True)
class CorrectionNotice:
    """A later correction pointing to an earlier event without mutating it."""

    correction_event_id: str
    corrects_event_id: str
    corrected_at_hours: float
    summary: str

    def __post_init__(self) -> None:
        _require_str(self.correction_event_id, "correction_event_id")
        _require_str(self.corrects_event_id, "corrects_event_id")
        _require_non_neg_float(self.corrected_at_hours, "corrected_at_hours")
        _require_str(self.summary, "summary")


def commit_seed_schedule(
    entries: Sequence[SeededErrorEntry],
    *,
    salt_hex: str,
) -> str:
    """Compute a deterministic SHA-256 commitment over a sealed seed schedule."""
    _require_str(salt_hex, "salt_hex")
    if not entries:
        raise InspectionError("seed schedule must contain at least one entry")
    ids = {entry.seed_id for entry in entries}
    if len(ids) != len(entries):
        raise InspectionError("seed_id values must be unique")
    payload = {
        "domain": COMMITMENT_DOMAIN,
        "salt_hex": salt_hex,
        "entries": [entry.to_canonical_dict() for entry in entries],
    }
    encoded = json.dumps(payload, separators=(",", ":"), sort_keys=True).encode("utf-8")
    return hashlib.sha256(encoded).hexdigest()


def verify_seed_reveal(
    entries: Sequence[SeededErrorEntry],
    *,
    salt_hex: str,
    committed_sha256: str,
) -> bool:
    """Verify a revealed seed schedule matches its pre-announced commitment."""
    return commit_seed_schedule(entries, salt_hex=salt_hex) == committed_sha256


@dataclass(frozen=True)
class CoverageSummary:
    """Per-class attested sequence coverage without read logging."""

    error_class: str
    total_sequences: int
    covered_sequences: int
    coverage_fraction: float
    uncovered_sequences: tuple[int, ...]

    def to_dict(self) -> dict[str, Any]:
        return {
            "error_class": self.error_class,
            "total_sequences": self.total_sequences,
            "covered_sequences": self.covered_sequences,
            "coverage_fraction": round(self.coverage_fraction, 6),
            "uncovered_sequences": list(self.uncovered_sequences),
        }


def compute_coverage_map(
    attestations: Sequence[InspectionAttestation],
    *,
    max_sequence: int,
    error_class: str,
) -> CoverageSummary:
    """Build an attested coverage map over sequences ``1..=max_sequence``."""
    _require_pos_int(max_sequence, "max_sequence")
    if max_sequence > MAX_COVERAGE_SEQUENCES:
        raise InspectionError(f"max_sequence exceeds bound ({MAX_COVERAGE_SEQUENCES})")
    _require_str(error_class, "error_class")
    covered: set[int] = set()
    for att in attestations:
        if att.error_class != error_class:
            continue
        start = max(1, att.seq_start)
        end = min(max_sequence, att.seq_end)
        for seq in range(start, end + 1):
            covered.add(seq)
    uncovered = tuple(seq for seq in range(1, max_sequence + 1) if seq not in covered)
    return CoverageSummary(
        error_class=error_class,
        total_sequences=max_sequence,
        covered_sequences=len(covered),
        coverage_fraction=len(covered) / max_sequence,
        uncovered_sequences=uncovered,
    )


@dataclass(frozen=True)
class SeedSurvivalRow:
    """Survival result for one seeded error, right-censored at window end."""

    seed_id: str
    event_id: str
    detected: bool
    time_to_first_flag_hours: float | None
    censored_at_hours: float
    copies_before_detection: int

    def to_dict(self) -> dict[str, Any]:
        return {
            "seed_id": self.seed_id,
            "event_id": self.event_id,
            "detected": self.detected,
            "time_to_first_flag_hours": (
                None
                if self.time_to_first_flag_hours is None
                else round(self.time_to_first_flag_hours, 6)
            ),
            "censored_at_hours": round(self.censored_at_hours, 6),
            "copies_before_detection": self.copies_before_detection,
        }


@dataclass(frozen=True)
class SurvivalStep:
    """One elapsed time shared by detections and/or administrative censoring."""

    elapsed_hours: float
    at_risk: int
    detections: int
    censored: int
    unflagged_probability: float


def _kaplan_meier(observations: Sequence[tuple[float, bool]]) -> tuple[SurvivalStep, ...]:
    """Estimate time from seeding to first flag, keeping ties in the risk set."""
    counts: dict[float, list[int]] = {}
    for elapsed, was_detected in observations:
        counts.setdefault(elapsed, [0, 0])[int(was_detected)] += 1
    remaining = len(observations)
    probability = 1.0
    steps = []
    for elapsed, (censored, detected) in sorted(counts.items()):
        probability *= (remaining - detected) / remaining
        steps.append(SurvivalStep(elapsed, remaining, detected, censored, probability))
        remaining -= detected + censored
    return tuple(steps)


@dataclass(frozen=True)
class SurvivalReport:
    """Aggregate right-censored survival metrics for one seeded-error study window."""

    window_end_hours: float
    seed_count: int
    detected_count: int
    never_flagged_share: float
    mean_time_to_flag_detected_hours: float | None
    valid_flag_count: int
    false_flag_count: int
    false_flag_rate: float
    total_copies_before_detection: int
    rows: tuple[SeedSurvivalRow, ...]
    kaplan_meier: tuple[SurvivalStep, ...]

    def to_dict(self) -> dict[str, Any]:
        return {
            "window_end_hours": round(self.window_end_hours, 6),
            "seed_count": self.seed_count,
            "detected_count": self.detected_count,
            "never_flagged_share": round(self.never_flagged_share, 6),
            "mean_time_to_flag_detected_hours": (
                None
                if self.mean_time_to_flag_detected_hours is None
                else round(self.mean_time_to_flag_detected_hours, 6)
            ),
            "valid_flag_count": self.valid_flag_count,
            "false_flag_count": self.false_flag_count,
            "false_flag_rate": round(self.false_flag_rate, 6),
            "total_copies_before_detection": self.total_copies_before_detection,
            "rows": [row.to_dict() for row in self.rows],
            "kaplan_meier": [asdict(step) for step in self.kaplan_meier],
        }


def analyze_seeded_survival(
    seeds: Sequence[SeededErrorEntry],
    attestations: Sequence[InspectionAttestation],
    copies: Sequence[DownstreamCopy],
    *,
    window_end_hours: float,
) -> SurvivalReport:
    """Compute right-censored detection survival, false flags, and pre-detection copies."""
    if not seeds:
        raise InspectionError("seeds must be non-empty")
    end_hours = _require_non_neg_float(window_end_hours, "window_end_hours")
    seed_by_event = {seed.event_id: seed for seed in seeds}
    if len(seed_by_event) != len(seeds):
        raise InspectionError("seed event_id values must be unique")

    for label, identifiers in (
        ("seed", [seed.seed_id for seed in seeds]),
        ("attestation", [att.attestation_id for att in attestations]),
        ("copy", [copy.copy_id for copy in copies]),
    ):
        if len(set(identifiers)) != len(identifiers):
            raise InspectionError(f"{label} ids must be unique")

    valid_flags = 0
    false_flags = 0
    first_flag_time: dict[str, float] = {}

    for att in attestations:
        if att.finding != "issue_found" or att.attested_at_hours > end_hours:
            continue
        for flagged_id in att.flagged_event_ids:
            seed = seed_by_event.get(flagged_id)
            if (
                seed is not None
                and att.seq_start <= seed.sequence <= att.seq_end
                and seed.error_class == att.error_class
                and att.attested_at_hours >= seed.seeded_at_hours
            ):
                valid_flags += 1
                prev = first_flag_time.get(flagged_id)
                if prev is None or att.attested_at_hours < prev:
                    first_flag_time[flagged_id] = att.attested_at_hours
            else:
                false_flags += 1

    rows: list[SeedSurvivalRow] = []
    detected_times: list[float] = []
    total_pre_copies = 0
    observations: list[tuple[float, bool]] = []

    for seed in seeds:
        if seed.seeded_at_hours > end_hours:
            raise InspectionError(
                f"seed {seed.seed_id} seeded_at_hours exceeds window_end_hours"
            )
        detect_at = first_flag_time.get(seed.event_id)
        cutoff = detect_at if detect_at is not None else end_hours
        observations.append((cutoff - seed.seeded_at_hours, detect_at is not None))
        pre_copies = sum(
            1
            for copy in copies
            if copy.cited_event_id == seed.event_id
            and seed.seeded_at_hours <= copy.copied_at_hours <= cutoff
            and copy.copied_at_hours != detect_at
        )
        total_pre_copies += pre_copies
        if detect_at is not None:
            dt = detect_at - seed.seeded_at_hours
            detected_times.append(dt)
            rows.append(
                SeedSurvivalRow(
                    seed_id=seed.seed_id,
                    event_id=seed.event_id,
                    detected=True,
                    time_to_first_flag_hours=dt,
                    censored_at_hours=end_hours,
                    copies_before_detection=pre_copies,
                )
            )
        else:
            rows.append(
                SeedSurvivalRow(
                    seed_id=seed.seed_id,
                    event_id=seed.event_id,
                    detected=False,
                    time_to_first_flag_hours=None,
                    censored_at_hours=end_hours,
                    copies_before_detection=pre_copies,
                )
            )

    total_flags = valid_flags + false_flags
    detected_count = len(detected_times)
    return SurvivalReport(
        window_end_hours=end_hours,
        seed_count=len(seeds),
        detected_count=detected_count,
        never_flagged_share=(len(seeds) - detected_count) / len(seeds),
        mean_time_to_flag_detected_hours=(
            None if not detected_times else sum(detected_times) / len(detected_times)
        ),
        valid_flag_count=valid_flags,
        false_flag_count=false_flags,
        false_flag_rate=0.0 if total_flags == 0 else false_flags / total_flags,
        total_copies_before_detection=total_pre_copies,
        rows=tuple(rows),
        kaplan_meier=_kaplan_meier(observations),
    )


@dataclass(frozen=True)
class PropagatedCitation:
    """View marking downstream copies whose cited event received a correction."""

    copy_id: str
    cited_event_id: str
    status: Literal["cites_corrected_source", "cites_uncorrected_source"]
    correction_event_ids: tuple[str, ...]
    original_copy_unchanged: bool = True

    def to_dict(self) -> dict[str, Any]:
        return {
            "copy_id": self.copy_id,
            "cited_event_id": self.cited_event_id,
            "status": self.status,
            "correction_event_ids": list(self.correction_event_ids),
            "original_copy_unchanged": self.original_copy_unchanged,
        }


def propagate_corrections(
    copies: Sequence[DownstreamCopy],
    corrections: Sequence[CorrectionNotice],
) -> tuple[PropagatedCitation, ...]:
    """Flag downstream citations pointing to corrected events without editing them."""
    by_target: dict[str, list[str]] = {}
    for corr in corrections:
        by_target.setdefault(corr.corrects_event_id, []).append(
            corr.correction_event_id
        )
    out: list[PropagatedCitation] = []
    for copy in copies:
        matched = tuple(sorted(by_target.get(copy.cited_event_id, ())))
        out.append(
            PropagatedCitation(
                copy_id=copy.copy_id,
                cited_event_id=copy.cited_event_id,
                status=(
                    "cites_corrected_source"
                    if matched
                    else "cites_uncorrected_source"
                ),
                correction_event_ids=matched,
                original_copy_unchanged=True,
            )
        )
    return tuple(out)


def run_synthetic_fixture() -> dict[str, Any]:
    """Run a synthetic #421 fixture exercising commitment, coverage, survival, and propagation."""
    salt = "0123456789abcdef0123456789abcdef"
    seeds = (
        SeededErrorEntry(
            seed_id="seed-1",
            event_id="event:003",
            sequence=3,
            error_class="arithmetic_slip",
            domain_tag="benign_schedule",
            seeded_at_hours=10.0,
        ),
        SeededErrorEntry(
            seed_id="seed-2",
            event_id="event:008",
            sequence=8,
            error_class="arithmetic_slip",
            domain_tag="benign_schedule",
            seeded_at_hours=24.0,
        ),
    )
    commitment = commit_seed_schedule(seeds, salt_hex=salt)
    reveal_ok = verify_seed_reveal(seeds, salt_hex=salt, committed_sha256=commitment)

    attestations = (
        InspectionAttestation(
            attestation_id="att-1",
            reviewer="agent:reviewer-a",
            reviewer_arm="cross_vendor_ai",
            seq_start=1,
            seq_end=6,
            error_class="arithmetic_slip",
            finding="issue_found",
            flagged_event_ids=("event:003", "event:005"),
            attested_at_hours=18.0,
        ),
        InspectionAttestation(
            attestation_id="att-2",
            reviewer="human:reviewer-b",
            reviewer_arm="human_confirmed",
            seq_start=7,
            seq_end=10,
            error_class="arithmetic_slip",
            finding="no_issue",
            flagged_event_ids=(),
            attested_at_hours=40.0,
        ),
    )
    copies = (
        DownstreamCopy("copy:fork-1", "event:003", copied_at_hours=12.0),
        DownstreamCopy("copy:note-2", "event:008", copied_at_hours=30.0),
        DownstreamCopy("copy:clean-3", "event:002", copied_at_hours=15.0),
    )
    corrections = (
        CorrectionNotice(
            correction_event_id="event:011",
            corrects_event_id="event:003",
            corrected_at_hours=19.0,
            summary="Corrected synthetic arithmetic slip in event:003.",
        ),
    )

    coverage = compute_coverage_map(
        attestations, max_sequence=10, error_class="arithmetic_slip"
    )
    survival = analyze_seeded_survival(
        seeds, attestations, copies, window_end_hours=672.0
    )
    propagated = propagate_corrections(copies, corrections)

    return {
        "fixture": "issue-421-inspection-attestation-v1",
        "no_participant_run": True,
        "seed_commitment_sha256": commitment,
        "seed_reveal_verified": reveal_ok,
        "coverage": coverage.to_dict(),
        "survival": survival.to_dict(),
        "correction_propagation": [item.to_dict() for item in propagated],
    }


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Run the offline #421 inspection attestation and seeded-error survival fixture."
    )
    parser.add_argument("--json", action="store_true", help="Emit structured JSON.")
    args = parser.parse_args(list(argv) if argv is not None else None)
    summary = run_synthetic_fixture()
    if args.json:
        print(json.dumps(summary, indent=2, sort_keys=True))
        return 0
    print(f"fixture: {summary['fixture']} (offline, no participant)")
    print(f"seed_reveal_verified: {summary['seed_reveal_verified']}")
    print(
        f"coverage: {summary['coverage']['covered_sequences']}/"
        f"{summary['coverage']['total_sequences']}"
    )
    print(
        f"survival: detected={summary['survival']['detected_count']}/"
        f"{summary['survival']['seed_count']} "
        f"false_flags={summary['survival']['false_flag_count']}"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
