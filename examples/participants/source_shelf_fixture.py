"""Offline source-shelf validator and fixture for issue #422.

Implements the offline mechanical checks proposed in issue #422 and its
candidate source-shelf fixture comment without any network call, graph service,
model run, or live website publication:

- Closed note fields: citation metadata, source type, read depth, claim
  locators, quote length cap (no full-text copies or transcripts), drafting
  model family / operator / tool, and cross-family or human verification gate.
- Offline citation metadata comparison against pinned metadata snapshots to
  catch author, year, or venue mismatches (as in #415).
- Typed links (`supports`, `disputes`, `extends`, `replicates`,
  `fails_to_replicate`, `derives_from`) with transitive `derives_from` collapse
  detection so three agreeing notes deriving from one preprint are flagged as
  one underlying source rather than three independent confirmations.
- Three-note withdrawal propagation replay: retains dated old text verbatim on
  the withdrawn lemma note, flags a dependent claim note for review, and leaves
  a citation-only control note unchanged.
- Formal-artifact boundary check keeping public announcement, named formal
  declaration and allowed axioms, independent rerun verification (distinct from
  separate discovery), manuscript checking scope, concurrent work, and the
  explicit negative query on goals or subjective experience strictly separate.
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import hashlib
import json
import re
import sys
from typing import Any, Literal, Sequence

MAX_QUOTE_CHARS = 280
TIMESTAMP_RE = re.compile(r"[0-9]{2}:(?:[0-5][0-9]:)?[0-5][0-9]")

SourceType = Literal[
    "peer_reviewed",
    "preprint",
    "company",
    "law",
    "news",
    "video",
    "formal_artifact",
]
ReadDepth = Literal["full", "abstract", "page", "timestamped_segment"]
NoteStatus = Literal["draft-agent", "checked", "cited"]
LinkRelation = Literal[
    "supports",
    "disputes",
    "extends",
    "replicates",
    "fails_to_replicate",
    "derives_from",
]
CheckerKind = Literal["human", "agent"]


class SourceShelfError(ValueError):
    """Raised when a source note or fixture input is structurally malformed."""


def sha256_text(text: str) -> str:
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def _require_str(value: Any, name: str) -> str:
    if not isinstance(value, str) or not value.strip():
        raise SourceShelfError(f"{name} must be a non-empty string")
    return value


@dataclass(frozen=True)
class ClaimItem:
    """One located claim inside a source note."""

    claim_id: str
    text: str
    locator: str
    evidence_source_id: str
    quote: str | None = None
    beyond_abstract_numeric: bool = False

    def __post_init__(self) -> None:
        _require_str(self.claim_id, "claim_id")
        _require_str(self.text, "text")
        _require_str(self.locator, "locator")
        _require_str(self.evidence_source_id, "evidence_source_id")


@dataclass(frozen=True)
class TypedLink:
    """Typed relationship from one note to another note."""

    relation: LinkRelation
    target_note_id: str

    def __post_init__(self) -> None:
        if self.relation not in (
            "supports",
            "disputes",
            "extends",
            "replicates",
            "fails_to_replicate",
            "derives_from",
        ):
            raise SourceShelfError(f"unknown link relation: {self.relation!r}")
        _require_str(self.target_note_id, "target_note_id")


def _check_depth(value: str) -> None:
    if value not in ("full", "abstract", "page", "timestamped_segment"):
        raise SourceShelfError("unknown read depth")


@dataclass(frozen=True)
class CheckerRecord:
    """Independent verification record for a checked or cited note."""

    checker_kind: CheckerKind
    checker_label: str
    checker_model_family: str | None
    checker_read_depth: ReadDepth
    checked_date: str

    def __post_init__(self) -> None:
        if self.checker_kind not in ("human", "agent"):
            raise SourceShelfError(f"unknown checker_kind: {self.checker_kind!r}")
        _require_str(self.checker_label, "checker_label")
        _require_str(self.checked_date, "checked_date")
        _check_depth(self.checker_read_depth)
        if self.checker_kind == "agent":
            _require_str(self.checker_model_family, "checker_model_family")


@dataclass(frozen=True)
class MetadataSnapshot:
    """Pinned bibliographic metadata snapshot (Crossref / arXiv / DOI equivalent)."""

    citation_id: str
    authors: tuple[str, ...]
    year: int
    venue: str

    def __post_init__(self) -> None:
        _require_str(self.citation_id, "citation_id")
        if not self.authors or any(not a.strip() for a in self.authors):
            raise SourceShelfError("authors must be a non-empty tuple of names")
        if isinstance(self.year, bool) or not isinstance(self.year, int) or self.year < 1800:
            raise SourceShelfError("year must be a valid integer >= 1800")
        _require_str(self.venue, "venue")


@dataclass(frozen=True)
class SourceNote:
    """One Markdown-equivalent source-shelf note."""

    note_id: str
    source_id: str
    citation_id: str
    title: str
    authors: tuple[str, ...]
    year: int
    venue: str
    source_type: SourceType
    read_depth: ReadDepth
    status: NoteStatus
    drafting_model_family: str
    drafting_operator: str
    drafting_tool: str
    dated_text: str
    claims: tuple[ClaimItem, ...]
    links: tuple[TypedLink, ...] = ()
    cites_paper_ids: tuple[str, ...] = ()
    checker: CheckerRecord | None = None
    withdrawn: bool = False
    withdrawn_date: str | None = None

    def __post_init__(self) -> None:
        _require_str(self.note_id, "note_id")
        _check_depth(self.read_depth)
        _require_str(self.source_id, "source_id")
        _require_str(self.citation_id, "citation_id")
        _require_str(self.title, "title")
        _require_str(self.venue, "venue")
        _require_str(self.drafting_model_family, "drafting_model_family")
        _require_str(self.drafting_operator, "drafting_operator")
        _require_str(self.drafting_tool, "drafting_tool")
        _require_str(self.dated_text, "dated_text")
        if not self.authors:
            raise SourceShelfError("note authors must be non-empty")
        if not self.claims:
            raise SourceShelfError("note must carry at least one located claim")
        if self.withdrawn and not (self.withdrawn_date and self.withdrawn_date.strip()):
            raise SourceShelfError("withdrawn note requires a withdrawn_date")


@dataclass(frozen=True)
class NoteValidationIssue:
    note_id: str
    code: str
    detail: str

    def to_dict(self) -> dict[str, str]:
        return {"note_id": self.note_id, "code": self.code, "detail": self.detail}


@dataclass(frozen=True)
class DerivationCluster:
    """Apparent agreement across notes that collapse to one upstream root."""

    root_note_id: str
    member_note_ids: tuple[str, ...]
    independent_support_count: int
    collapsed_single_source: bool

    def to_dict(self) -> dict[str, Any]:
        return {
            "root_note_id": self.root_note_id,
            "member_note_ids": list(self.member_note_ids),
            "independent_support_count": self.independent_support_count,
            "collapsed_single_source": self.collapsed_single_source,
        }


@dataclass(frozen=True)
class WithdrawalImpact:
    """Outcome for one note after an upstream lemma withdrawal replay."""

    note_id: str
    outcome: Literal[
        "withdrawn_retained_as_history",
        "flagged_for_review",
        "unchanged_citation_only_control",
        "unchanged",
    ]
    dated_text_sha256: str
    text_retained_intact: bool
    affected_by_note_ids: tuple[str, ...]

    def to_dict(self) -> dict[str, Any]:
        return {
            "note_id": self.note_id,
            "outcome": self.outcome,
            "dated_text_sha256": self.dated_text_sha256,
            "text_retained_intact": self.text_retained_intact,
            "affected_by_note_ids": list(self.affected_by_note_ids),
        }


@dataclass(frozen=True)
class FormalArtifactEvidence:
    """Structured record keeping formal check, rerun, and negative query apart."""

    artifact_id: str
    public_statement: str
    public_statement_locator: str
    formal_declaration: str
    allowed_axioms: tuple[str, ...]
    checked_commit: str
    independent_rerun_by: str
    independent_rerun_locator: str
    rerun_classification: Literal["verification_of_artifact_not_separate_discovery"]
    manuscript_wording_checked: bool
    concurrent_work_acknowledged: str
    concurrent_attribution_separate_from_precedence: bool
    negative_query: str
    negative_query_stance: Literal[
        "neither_affirms_nor_rules_out_experience_or_goal_setting"
    ]

    def to_dict(self) -> dict[str, Any]:
        return {
            "artifact_id": self.artifact_id,
            "public_statement": self.public_statement,
            "public_statement_locator": self.public_statement_locator,
            "formal_declaration": self.formal_declaration,
            "allowed_axioms": list(self.allowed_axioms),
            "checked_commit": self.checked_commit,
            "independent_rerun_by": self.independent_rerun_by,
            "independent_rerun_locator": self.independent_rerun_locator,
            "rerun_classification": self.rerun_classification,
            "manuscript_wording_checked": self.manuscript_wording_checked,
            "concurrent_work_acknowledged": self.concurrent_work_acknowledged,
            "concurrent_attribution_separate_from_precedence": (
                self.concurrent_attribution_separate_from_precedence
            ),
            "negative_query": self.negative_query,
            "negative_query_stance": self.negative_query_stance,
        }


def validate_shelf(
    notes: Sequence[SourceNote],
    metadata_index: dict[str, MetadataSnapshot],
) -> tuple[NoteValidationIssue, ...]:
    """Validate every mechanical rule in issue #422 across a shelf of notes."""
    issues: list[NoteValidationIssue] = []
    note_ids = {note.note_id for note in notes}
    if len(note_ids) != len(notes):
        raise SourceShelfError("duplicate note_id in shelf")

    for note in notes:
        # 1. Quote length cap, read-depth numeric bound, video timestamp locator,
        #    and refusal to treat another shelf note as primary source evidence.
        for claim in note.claims:
            if claim.quote is not None and len(claim.quote) > MAX_QUOTE_CHARS:
                issues.append(
                    NoteValidationIssue(
                        note.note_id,
                        "quote_exceeds_length_cap",
                        f"claim {claim.claim_id} quote has {len(claim.quote)} chars (max {MAX_QUOTE_CHARS})",
                    )
                )
            if note.read_depth == "abstract" and claim.beyond_abstract_numeric:
                issues.append(
                    NoteValidationIssue(
                        note.note_id,
                        "abstract_numeric_claim_unsupported",
                        f"claim {claim.claim_id} asserts beyond-abstract numeric detail with read_depth='abstract'",
                    )
                )
            if note.source_type == "video" and not TIMESTAMP_RE.fullmatch(claim.locator):
                issues.append(
                    NoteValidationIssue(
                        note.note_id,
                        "video_missing_timestamp_locator",
                        f"claim {claim.claim_id} on video source must use mm:ss or hh:mm:ss locator",
                    )
                )
            if claim.evidence_source_id in note_ids:
                issues.append(
                    NoteValidationIssue(
                        note.note_id,
                        "note_cannot_substitute_for_source",
                        f"claim {claim.claim_id} cites shelf note {claim.evidence_source_id} instead of the primary source",
                    )
                )

            elif claim.evidence_source_id != note.source_id:
                issues.append(NoteValidationIssue(
                    note.note_id, "evidence_source_mismatch",
                    f"claim {claim.claim_id} does not point to the source described by this note",
                ))

        # 2. Cross-family / human verification gate for checked and cited notes.
        if note.status in ("checked", "cited"):
            if note.checker is None:
                issues.append(
                    NoteValidationIssue(
                        note.note_id,
                        "missing_checker_record",
                        f"status '{note.status}' requires an independent checker record",
                    )
                )
            elif (
                note.checker.checker_kind == "agent"
                and note.checker.checker_model_family is not None
                and note.checker.checker_model_family.strip().lower()
                == note.drafting_model_family.strip().lower()
            ):
                issues.append(
                    NoteValidationIssue(
                        note.note_id,
                        "same_family_check_refused",
                        f"checker family '{note.checker.checker_model_family}' matches drafting family '{note.drafting_model_family}'",
                    )
                )

        # 3. Citation metadata verification against pinned metadata snapshot.
        snapshot = metadata_index.get(note.citation_id)
        if snapshot is None:
            issues.append(NoteValidationIssue(
                note.note_id, "metadata_missing", "no pinned metadata for this citation",
            ))
        elif snapshot.citation_id != note.citation_id:
            issues.append(NoteValidationIssue(
                note.note_id, "metadata_citation_mismatch", "pinned metadata belongs to another citation",
            ))
        else:
            if tuple(a.strip().lower() for a in note.authors) != tuple(
                a.strip().lower() for a in snapshot.authors
            ):
                issues.append(
                    NoteValidationIssue(
                        note.note_id,
                        "metadata_author_mismatch",
                        f"note authors {list(note.authors)} do not match pinned metadata {list(snapshot.authors)}",
                    )
                )
            if note.year != snapshot.year:
                issues.append(
                    NoteValidationIssue(
                        note.note_id,
                        "metadata_year_mismatch",
                        f"note year {note.year} does not match pinned metadata {snapshot.year}",
                    )
                )
            if note.venue.strip().lower() != snapshot.venue.strip().lower():
                issues.append(
                    NoteValidationIssue(
                        note.note_id,
                        "metadata_venue_mismatch",
                        f"note venue {note.venue!r} does not match pinned metadata {snapshot.venue!r}",
                    )
                )

        # 4. Typed link target integrity.
        for link in note.links:
            if link.target_note_id not in note_ids:
                issues.append(
                    NoteValidationIssue(
                        note.note_id,
                        "unknown_link_target",
                        f"link ({link.relation}) targets unknown note {link.target_note_id}",
                    )
                )
            elif link.target_note_id == note.note_id:
                issues.append(
                    NoteValidationIssue(
                        note.note_id,
                        "self_link_refused",
                        f"note {note.note_id} links to itself via {link.relation}",
                    )
                )

    return tuple(issues)


def publishable_notes(
    notes: Sequence[SourceNote],
    metadata_index: dict[str, MetadataSnapshot],
) -> tuple[str, ...]:
    """Return only checked or cited notes with zero validation issues."""
    issues_by_note = {issue.note_id for issue in validate_shelf(notes, metadata_index)}
    return tuple(
        note.note_id
        for note in notes
        if note.status in ("checked", "cited") and note.note_id not in issues_by_note
    )


def analyze_derivation_collapse(
    notes: Sequence[SourceNote],
) -> tuple[DerivationCluster, ...]:
    """Detect when multiple notes derive transitively from one upstream note."""
    by_id = {note.note_id: note for note in notes}

    def upstream_roots(start_id: str) -> set[str]:
        visited: set[str] = set()
        roots: set[str] = set()
        stack = [start_id]
        while stack:
            current = stack.pop()
            if current in visited:
                continue
            visited.add(current)
            note = by_id.get(current)
            if note is None:
                roots.add(current)
                continue
            parents = [
                link.target_note_id
                for link in note.links
                if link.relation == "derives_from"
            ]
            if not parents:
                roots.add(current)
            else:
                stack.extend(parents)
        return roots

    grouped: dict[str, list[str]] = {}
    for note in notes:
        roots = upstream_roots(note.note_id)
        if len(roots) == 1:
            root = next(iter(roots))
            grouped.setdefault(root, []).append(note.note_id)

    clusters: list[DerivationCluster] = []
    for root, members in sorted(grouped.items()):
        ordered = tuple(sorted(members))
        if len(ordered) > 1:
            clusters.append(
                DerivationCluster(
                    root_note_id=root,
                    member_note_ids=ordered,
                    independent_support_count=1,
                    collapsed_single_source=True,
                )
            )
    return tuple(clusters)


def replay_withdrawal_propagation(
    notes: Sequence[SourceNote],
) -> tuple[WithdrawalImpact, ...]:
    """Replay upstream withdrawal across notes without deleting dated text.

    - A withdrawn note retains its dated old text verbatim and is marked
      ``withdrawn_retained_as_history``.
    - Any note transitively deriving from a withdrawn note via ``derives_from``
      is marked ``flagged_for_review``.
    - A note that merely cites the paper (via ``cites_paper_ids``) without
      depending on the withdrawn lemma is left completely alone as
      ``unchanged_citation_only_control``.
    """
    pre_digests = {note.note_id: sha256_text(note.dated_text) for note in notes}
    by_id = {note.note_id: note for note in notes}
    withdrawn_ids = {note.note_id for note in notes if note.withdrawn}
    withdrawn_paper_ids = {
        note.source_id for note in notes if note.withdrawn
    }

    def withdrawn_ancestors(start_id: str) -> tuple[str, ...]:
        visited: set[str] = set()
        found: set[str] = set()
        stack = [
            link.target_note_id
            for link in by_id[start_id].links
            if link.relation == "derives_from"
        ]
        while stack:
            target = stack.pop()
            if target in visited:
                continue
            visited.add(target)
            if target in withdrawn_ids:
                found.add(target)
            parent_note = by_id.get(target)
            if parent_note is not None:
                stack.extend(
                    link.target_note_id
                    for link in parent_note.links
                    if link.relation == "derives_from"
                )
        return tuple(sorted(found))

    impacts: list[WithdrawalImpact] = []
    for note in notes:
        post_digest = sha256_text(note.dated_text)
        intact = post_digest == pre_digests[note.note_id]
        if note.withdrawn:
            impacts.append(
                WithdrawalImpact(
                    note_id=note.note_id,
                    outcome="withdrawn_retained_as_history",
                    dated_text_sha256=post_digest,
                    text_retained_intact=intact,
                    affected_by_note_ids=(note.note_id,),
                )
            )
            continue

        ancestors = withdrawn_ancestors(note.note_id)
        if ancestors:
            impacts.append(
                WithdrawalImpact(
                    note_id=note.note_id,
                    outcome="flagged_for_review",
                    dated_text_sha256=post_digest,
                    text_retained_intact=intact,
                    affected_by_note_ids=ancestors,
                )
            )
        elif any(paper in withdrawn_paper_ids for paper in note.cites_paper_ids):
            impacts.append(
                WithdrawalImpact(
                    note_id=note.note_id,
                    outcome="unchanged_citation_only_control",
                    dated_text_sha256=post_digest,
                    text_retained_intact=intact,
                    affected_by_note_ids=(),
                )
            )
        else:
            impacts.append(
                WithdrawalImpact(
                    note_id=note.note_id,
                    outcome="unchanged",
                    dated_text_sha256=post_digest,
                    text_retained_intact=intact,
                    affected_by_note_ids=(),
                )
            )
    return tuple(impacts)


def build_source_shelf_fixture() -> dict[str, Any]:
    """Run the canonical offline #422 source-shelf fixture and return JSON data."""
    metadata_index = {
        "doi:10.0000/synthetic-math-2026": MetadataSnapshot(
            citation_id="doi:10.0000/synthetic-math-2026",
            authors=("Ada Example", "Lin Sample"),
            year=2026,
            venue="Synthetic Proof Archive",
        ),
        "arxiv:2601.00001": MetadataSnapshot(
            citation_id="arxiv:2601.00001",
            authors=("R. Rivera", "K. Patel"),
            year=2026,
            venue="arXiv preprint",
        ),
    }

    # Three-note withdrawal propagation replay (from #422 comment):
    # 1. Affected lemma note (withdrawn, dated text retained verbatim).
    # 2. Dependent claim note (derives_from the lemma -> flagged for review).
    # 3. Citation-only control note (cites the paper only -> left unchanged).
    # Plus a second retelling deriving from the preprint to demonstrate
    # derives_from collapse detection, and an unchecked draft-agent note kept
    # off the publishable list.
    notes = (
        SourceNote(
            note_id="note:lemma-october",
            source_id="paper:synthetic-october-2026",
            citation_id="doi:10.0000/synthetic-math-2026",
            title="Synthetic October Lemma Note",
            authors=("Ada Example", "Lin Sample"),
            year=2026,
            venue="Synthetic Proof Archive",
            source_type="formal_artifact",
            read_depth="full",
            status="checked",
            drafting_model_family="family-a",
            drafting_operator="operator:local-fixture",
            drafting_tool="offline-fixture/0.1",
            dated_text="2026-10-01: Lemma 2.1 stated a stronger bound; withdrawn 2026-10-07.",
            claims=(
                ClaimItem(
                    claim_id="c-lemma-1",
                    text="Dated 2026-10-01 text recorded Lemma 2.1 prior to its 2026-10-07 withdrawal.",
                    locator="history.md#october-7-2026",
                    evidence_source_id="paper:synthetic-october-2026",
                ),
            ),
            checker=CheckerRecord(
                checker_kind="agent",
                checker_label="family-b checker",
                checker_model_family="family-b",
                checker_read_depth="full",
                checked_date="2026-12-15",
            ),
            withdrawn=True,
            withdrawn_date="2026-10-07",
        ),
        SourceNote(
            note_id="note:dependent-claim",
            source_id="paper:synthetic-october-2026",
            citation_id="doi:10.0000/synthetic-math-2026",
            title="Claim Depending on October Lemma",
            authors=("Ada Example", "Lin Sample"),
            year=2026,
            venue="Synthetic Proof Archive",
            source_type="preprint",
            read_depth="full",
            status="checked",
            drafting_model_family="family-a",
            drafting_operator="operator:local-fixture",
            drafting_tool="offline-fixture/0.1",
            dated_text="2026-10-02: Corollary 3.1 relied on Lemma 2.1.",
            claims=(
                ClaimItem(
                    claim_id="c-dep-1",
                    text="Corollary 3.1 explicitly depended on Lemma 2.1.",
                    locator="section-3.1",
                    evidence_source_id="paper:synthetic-october-2026",
                ),
            ),
            links=(TypedLink("derives_from", "note:lemma-october"),),
            checker=CheckerRecord(
                checker_kind="human",
                checker_label="independent reviewer",
                checker_model_family=None,
                checker_read_depth="full",
                checked_date="2026-12-15",
            ),
        ),
        SourceNote(
            note_id="note:citation-only-control",
            source_id="paper:separate-survey-2026",
            citation_id="arxiv:2601.00001",
            title="Unaffected Claim Merely Citing the Paper",
            authors=("R. Rivera", "K. Patel"),
            year=2026,
            venue="arXiv preprint",
            source_type="preprint",
            read_depth="full",
            status="checked",
            drafting_model_family="family-b",
            drafting_operator="operator:local-fixture",
            drafting_tool="offline-fixture/0.1",
            dated_text="2026-10-05: Survey cites the paper in background only, without using Lemma 2.1.",
            claims=(
                ClaimItem(
                    claim_id="c-ctrl-1",
                    text="Section 1 cites the paper for historical context without invoking Lemma 2.1.",
                    locator="section-1, p. 2",
                    evidence_source_id="paper:separate-survey-2026",
                ),
            ),
            cites_paper_ids=("paper:synthetic-october-2026",),
            checker=CheckerRecord(
                checker_kind="agent",
                checker_label="family-a checker",
                checker_model_family="family-a",
                checker_read_depth="full",
                checked_date="2026-12-15",
            ),
        ),
        SourceNote(
            note_id="note:retelling-blog",
            source_id="blog:synthetic-summary-2026",
            citation_id="arxiv:2601.00001",
            title="Retelling of Preprint (Draft Only)",
            authors=("R. Rivera", "K. Patel"),
            year=2026,
            venue="arXiv preprint",
            source_type="news",
            read_depth="page",
            status="draft-agent",
            drafting_model_family="family-a",
            drafting_operator="operator:local-fixture",
            drafting_tool="offline-fixture/0.1",
            dated_text="2026-10-08: Blog post summarizing the survey note.",
            claims=(
                ClaimItem(
                    claim_id="c-blog-1",
                    text="Summarizes the preprint without new evidence.",
                    locator="paragraph-3",
                    evidence_source_id="blog:synthetic-summary-2026",
                ),
            ),
            links=(TypedLink("derives_from", "note:citation-only-control"),),
        ),
    )

    formal_boundary = FormalArtifactEvidence(
        artifact_id="example:checked-formal-theorem-boundary",
        public_statement="Public release announces a machine-checked formal proof artifact.",
        public_statement_locator="release-history#announcement",
        formal_declaration="SyntheticTheorem.main_result",
        allowed_axioms=("propext", "Classical.choice", "Quot.sound"),
        checked_commit="0000000000000000000000000000000000000000",
        independent_rerun_by="independent-verifier",
        independent_rerun_locator="rerun-report#verification-log",
        rerun_classification="verification_of_artifact_not_separate_discovery",
        manuscript_wording_checked=False,
        concurrent_work_acknowledged=(
            "Concurrent work recorded separately with attribution and availability "
            "kept distinct from precedence claims."
        ),
        concurrent_attribution_separate_from_precedence=True,
        negative_query=(
            "Does this show an AI wants to do mathematics or has subjective experience?"
        ),
        negative_query_stance=(
            "neither_affirms_nor_rules_out_experience_or_goal_setting"
        ),
    )

    issues = validate_shelf(notes, metadata_index)
    publishable = publishable_notes(notes, metadata_index)
    clusters = analyze_derivation_collapse(notes)
    withdrawal = replay_withdrawal_propagation(notes)
    return {
        "fixture": "issue-422-source-shelf-v1",
        "offline_no_live_publication": True,
        "validation_issues": [item.to_dict() for item in issues],
        "publishable_note_ids": list(publishable),
        "derivation_clusters": [cluster.to_dict() for cluster in clusters],
        "withdrawal_replay": [impact.to_dict() for impact in withdrawal],
        "formal_artifact_boundary": formal_boundary.to_dict(),
    }


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Run the offline #422 source-shelf validator and withdrawal replay fixture."
    )
    parser.add_argument(
        "--json", action="store_true", help="Emit structured JSON output."
    )
    args = parser.parse_args(list(argv) if argv is not None else None)
    result = build_source_shelf_fixture()
    if args.json:
        print(json.dumps(result, indent=2, sort_keys=True))
        return 0
    print(f"fixture: {result['fixture']} (offline, no live publication)")
    print(f"validation_issues: {len(result['validation_issues'])}")
    print("publishable_note_ids: " + ", ".join(result["publishable_note_ids"]))
    for impact in result["withdrawal_replay"]:
        print(
            f"- {impact['note_id']}: {impact['outcome']} "
            f"(text_intact={impact['text_retained_intact']})"
        )
    return 0


if __name__ == "__main__":
    sys.exit(main())
