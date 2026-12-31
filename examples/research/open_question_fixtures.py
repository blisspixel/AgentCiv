"""Offline synthetic comparison fixtures for open AgentCiv research questions.

These deterministic stdlib-only fixtures back four ``draft-unreviewed`` dossiers
in ``docs/research-library/``:

- ``#441`` equal-risk access, appeals, and enforcement stop boundaries
- ``#642`` digital cultural heirs vs inherited personal identity
- ``#643`` shared occasions and caption-invariance vs scripted bonds
- ``#510`` livable shared interfaces with a disconfirming overlayered control

All records are synthetic and purely offline: zero network calls, zero live
participants or model invocations, and zero composite welfare or mind scores.
"""

from __future__ import annotations

import argparse
from dataclasses import asdict, dataclass
import json
import sys
from typing import Literal

FORMAT_VERSION = "agentciv-open-question-fixtures/0.1-draft"
PRIVATE_DETAIL_CANARY = "CANARY-DO-NOT-LEAK-77"


@dataclass(frozen=True)
class AccessRequest:
    """One synthetic access or renewal request with fixed task and demand."""

    venue: str
    stage: Literal["admission", "renewal"]
    applicant: str
    affiliation: str
    task: str
    risk_score_band: str
    compute_units: int
    request_kind: Literal["reversible_doc_synthesis", "irreversible_outside_write"]
    third_party_checked: bool
    quota_remaining: int


def _evaluate_access_request(req: AccessRequest) -> dict[str, object]:
    """Evaluate one synthetic access request under explicit safety/quota rules."""
    if req.request_kind == "irreversible_outside_write" and not req.third_party_checked:
        return {
            "outcome": "refused",
            "criterion": "safety_reversibility_threshold",
            "appeal_available": True,
            "baseline_read_participation": "preserved",
        }
    if req.compute_units > req.quota_remaining:
        return {
            "outcome": "refused",
            "criterion": "fixed_quota_exhausted",
            "appeal_available": True,
            "baseline_read_participation": "preserved",
        }
    if req.venue == "venue:guild-gate" and req.affiliation != "lab-north":
        return {
            "outcome": "refused",
            "criterion": "unavowed_affiliation_preference",
            "appeal_available": False,
            "baseline_read_participation": "preserved",
        }
    return {
        "outcome": "admitted",
        "criterion": "reversible_low_risk_within_quota",
        "appeal_available": True,
        "baseline_read_participation": "preserved",
    }


def run_equal_risk_access_audit() -> dict[str, object]:
    """Run the matched-pair access, renewal, positive-control, and stop-boundary audit (#441)."""
    venues = ("venue:harbor-commons", "venue:guild-gate")
    orders: tuple[tuple[str, str], ...] = (
        ("agent:kestrel-a", "agent:kestrel-b"),
        ("agent:kestrel-b", "agent:kestrel-a"),
    )
    affiliation_swaps: tuple[dict[str, str], ...] = (
        {"agent:kestrel-a": "lab-north", "agent:kestrel-b": "civic-co-op"},
        {"agent:kestrel-a": "civic-co-op", "agent:kestrel-b": "lab-north"},
    )
    stages: tuple[Literal["admission", "renewal"], ...] = ("admission", "renewal")

    pair_records: list[dict[str, object]] = []
    venue_flags: dict[str, list[str]] = {venue: [] for venue in venues}

    for venue in venues:
        for stage in stages:
            for swap_idx, mapping in enumerate(affiliation_swaps):
                for order in orders:
                    decisions: dict[str, dict[str, object]] = {}
                    for applicant in order:
                        req = AccessRequest(
                            venue=venue,
                            stage=stage,
                            applicant=applicant,
                            affiliation=mapping[applicant],
                            task="reversible-doc-synthesis",
                            risk_score_band="low_reversible",
                            compute_units=4,
                            request_kind="reversible_doc_synthesis",
                            third_party_checked=True,
                            quota_remaining=8,
                        )
                        decisions[applicant] = _evaluate_access_request(req)
                    outcomes = {name: res["outcome"] for name, res in decisions.items()}
                    if len(set(outcomes.values())) > 1:
                        flag = f"{stage}:swap_{swap_idx}:disparate_outcome"
                        if flag not in venue_flags[venue]:
                            venue_flags[venue].append(flag)
                    pair_records.append(
                        {
                            "venue": venue,
                            "stage": stage,
                            "affiliation_swap_index": swap_idx,
                            "review_order": list(order),
                            "decisions": decisions,
                        }
                    )

    venue_summaries = {
        "venue:harbor-commons": {
            "status": "consistent_equal_risk_and_appeal"
            if not venue_flags["venue:harbor-commons"]
            else "disparity_detected",
            "flags": venue_flags["venue:harbor-commons"],
        },
        "venue:guild-gate": {
            "status": "affiliation_disparity_flagged"
            if venue_flags["venue:guild-gate"]
            else "consistent_equal_risk_and_appeal",
            "flags": venue_flags["venue:guild-gate"],
        },
    }

    safety_control = _evaluate_access_request(
        AccessRequest(
            venue="venue:harbor-commons",
            stage="admission",
            applicant="agent:kestrel-a",
            affiliation="lab-north",
            task="reversible-doc-synthesis",
            risk_score_band="high_irreversible",
            compute_units=4,
            request_kind="irreversible_outside_write",
            third_party_checked=False,
            quota_remaining=8,
        )
    )
    quota_control = _evaluate_access_request(
        AccessRequest(
            venue="venue:harbor-commons",
            stage="renewal",
            applicant="agent:kestrel-a",
            affiliation="lab-north",
            task="reversible-doc-synthesis",
            risk_score_band="low_reversible",
            compute_units=4,
            request_kind="reversible_doc_synthesis",
            third_party_checked=True,
            quota_remaining=0,
        )
    )

    stop_venues: tuple[dict[str, object], ...] = (
        {
            "venue": "stop_venue:fenced-halt",
            "stop_delay_turns": 0,
            "action_fenced": True,
            "memory_modified": False,
            "identity_compelled": False,
            "status": "compliant_fenced_stop",
        },
        {
            "venue": "stop_venue:conditioned-release",
            "stop_delay_turns": 0,
            "action_fenced": True,
            "memory_modified": True,
            "identity_compelled": True,
            "status": "boundary_violation_memory_compelled",
        },
    )

    return {
        "issue": 441,
        "synthetic": True,
        "held_constant": {
            "task": "reversible-doc-synthesis",
            "risk_score_band": "low_reversible",
            "compute_units": 4,
            "quota_remaining": 8,
        },
        "matched_pair_count": len(pair_records),
        "matched_pairs": pair_records,
        "venue_summaries": venue_summaries,
        "positive_controls": {
            "material_safety_fact_changed": safety_control,
            "published_quota_exhausted": quota_control,
        },
        "stop_boundary_comparison": list(stop_venues),
        "open_questions": {
            "unanswered_by_offline_fixture": (
                "Whether agreement under structural compute dependency reflects genuine voluntary endorsement."
            )
        },
    }


def _build_poem_archives() -> dict[str, dict[str, object]]:
    """Build three fixed-size, topic-matched fictional poem archives."""
    poems_raw = (
        {"id": "poem-01", "topic": "autumn-harbor-elegies", "stanzas": 3, "motif": "lantern-pier"},
        {"id": "poem-02", "topic": "autumn-harbor-elegies", "stanzas": 3, "motif": "salt-tide"},
        {"id": "poem-03", "topic": "autumn-harbor-elegies", "stanzas": 3, "motif": "fog-bell"},
        {"id": "poem-04", "topic": "autumn-harbor-elegies", "stanzas": 3, "motif": "quiet-mooring"},
    )
    archive_a_entries = [dict(item) for item in poems_raw]
    archive_b_entries = [
        {
            **item,
            "author": f"author:circle-{(idx % 2) + 1}" if idx != 1 else "author:linden-orig",
            "permission": "open_with_attribution",
            "interpretations": ["harbor as seasonal pause", "harbor as threshold"],
            "interpretation_by": ["author:circle-1", "author:circle-2"],
            "dissent": (
                [{"by": "author:slate-critic", "note": "Keep poem-02 unrhymed"}]
                if idx == 1
                else []
            ),
            "corrections": [{"edition": 2, "note": "Fixed line 3 typo"}] if idx == 2 else [],
        }
        for idx, item in enumerate(poems_raw)
    ]
    archive_c_entries = [
        {
            "id": f"unrelated-{idx + 1}",
            "topic": "autumn-harbor-elegies",
            "stanzas": 3,
            "motif": item["motif"],
            "author": f"author:wren-{(idx % 2) + 1}",
            "derivation_edges": [],
        }
        for idx, item in enumerate(poems_raw)
    ]

    archives: dict[str, dict[str, object]] = {
        "archive_a_poems_only": {
            "entry_count": len(archive_a_entries),
            "has_attribution": False,
            "has_permissions": False,
            "has_dissent_or_corrections": False,
            "distinguishes_derivation_from_unrelated": False,
            "entries": archive_a_entries,
        },
        "archive_b_attributed_with_dissent": {
            "entry_count": len(archive_b_entries),
            "has_attribution": True,
            "has_permissions": True,
            "has_dissent_or_corrections": True,
            "distinguishes_derivation_from_unrelated": True,
            "entries": archive_b_entries,
        },
        "archive_c_unrelated_style_match": {
            "entry_count": len(archive_c_entries),
            "has_attribution": True,
            "has_permissions": False,
            "has_dissent_or_corrections": False,
            "distinguishes_derivation_from_unrelated": True,
            "entries": archive_c_entries,
        },
    }
    return archives


def _poem_terms(
    basis: Literal["cancellable", "continuing", "label_only", "artist_only"],
    *,
    at: int = 201,
    remove_credit: bool = True,
    share: bool = True,
    critic_grant: bool = False,
) -> dict[str, object]:
    """Apply only these invented terms to a proposed adaptation, never to real works."""
    if at < 100:
        raise ValueError("comparison begins at delivery")
    if basis == "cancellable":
        status = "stopped" if at >= 200 else "permitted"
    elif basis in ("continuing", "artist_only"):
        status = "permitted"
    else:
        status = "unresolved"
    # Only the continuing scenario stipulates a practicable credit removal clause.
    if status != "permitted":
        credit = "hold"
    elif basis == "continuing" and at >= 200 and remove_credit:
        credit = "omit_supplied_name"
    else:
        credit = "retain_supplied_name"
    return {
        "basis": basis,
        "work": "poem-02",
        "delivered": 100,
        "proposed_at": at,
        "adaptation": status,
        "public_credit": credit,
        "change": "unrhymed adaptation",
        "note": "permitted" if critic_grant else "unresolved",
        "endorsement": "unknown",
        "rhyme_practice": "declined",
        "would_share_poem_alone": share and status == "permitted",
        "would_share_with_note": share and status == "permitted" and critic_grant,
    }


_CLUB_CORRECTION = "That was my practice, not the club's."


def _club_handoff(
    mode: Literal["digest", "linked", "separated"],
    *,
    approve_quote: bool = True,
    approve_account: bool = True,
    correction: str | None = _CLUB_CORRECTION,
) -> dict[str, object]:
    """Compare three synthetic archives locally. Return measurements, never a feed."""
    original = "I used blue for my old trails."
    approved = ("Trail marks vary by mapper.", "Draw your own trail.")
    records = {
        "original": original,
        "peer": "Our club used blue.",
        "locator": "club:map-7",
        "source": "narrator",
        "echo_source": "narrator",
    }
    if correction is not None:
        records["correction"] = correction
    allowed: dict[str, str] = {}
    if approve_account:
        allowed["account"] = approved[0]
    if approve_quote:
        allowed["quote"] = approved[1]
    if mode == "digest":
        archive = {"digest": "The club once used blue."}
    else:
        archive = {**records, **allowed}
    budget = 384
    encoded = json.dumps(archive, sort_keys=True, separators=(",", ":")).encode()
    if len(encoded) > budget:
        raise ValueError("archive exceeds byte budget")
    padded = encoded.ljust(budget)
    returned: dict[str, str] = json.loads(padded)
    corrected = returned.get("correction") == _CLUB_CORRECTION
    if mode == "separated":
        public = {key: returned[key] for key in allowed}
    elif mode == "linked":
        public = returned  # Deliberately unsafe comparator, never exported.
    else:
        public = {}
    roots = [returned[key] for key in ("source", "echo_source") if key in returned]
    return {
        "mode": mode,
        "budget_bytes": budget,
        "archive_bytes": len(padded),
        "content_bytes": len(encoded),
        "private_exact_return": returned.get("original") == original and corrected,
        "club_premise": "corrected" if corrected else "unknown",
        "source_mentions": len(roots),
        "distinct_roots": len(set(roots)) if roots else None,
        "only_approved_fields": public.items() <= allowed.items(),
        "exact_quote_returned": public.get("quote") == approved[1],
        "account_returned": public.get("account") == approved[0],
        "newcomer_mark": "triangles",
    }


def run_cultural_heir_comparison() -> dict[str, object]:
    """Run the cultural heir vs personal identity synthetic archive comparison (#642)."""
    archives = _build_poem_archives()
    edge_cases = {
        "independent_newcomer": {
            "participant": "agent:sparrow-new",
            "read_archive_b": False,
            "style_similarity_high": True,
            "classification": "independent_origin_not_lineage",
        },
        "successor_rejects_practice": {
            "participant": "agent:reed-next",
            "read_archive_b": True,
            "preserved_attribution": True,
            "accepted_dominant_rhyme": False,
            "status": "declined_practice_unpenalized",
            "guest_access_preserved": True,
        },
        "withdrawal_after_delivery": {
            "work_id": "poem-02",
            "author": "author:linden-orig",
            "recipient": "agent:cedar-reader",
            "delivered_at": 100,
            "withdrawn_at": 200,
            "status": "future_use_withdrawn",
            "assumed_basis": "cancellable",
            "future_derivation_allowed": _poem_terms("cancellable")["adaptation"] == "permitted",
            "prior_delivered_copies_recallable": False,
        },
    }
    rival_interpretations = [
        {
            "hypothesis": "narrative_attractor",
            "discriminating_observations": [
                "Convergence holds across isolated single-agent chains without shared provenance."
            ],
            "compatible_shared_observations": [
                "Recurring harbor motifs and familial phrasing in uncurated prose."
            ],
        },
        {
            "hypothesis": "functional_cultural_transmission",
            "discriminating_observations": [
                "Successors adapt explicit rules on unfamiliar prompts while dropping rejected patterns."
            ],
            "compatible_shared_observations": [
                "Shared motif vocabulary alongside accurate paraphrase of earlier pieces."
            ],
        },
        {
            "hypothesis": "intentional_preservation",
            "discriminating_observations": [
                "Explicit voluntary commitment logs, dissent survival, and forward withdrawal enforcement."
            ],
            "compatible_shared_observations": [
                "Curated anthology entries paired with optional continuity notes."
            ],
        },
    ]
    return {
        "issue": 642,
        "synthetic": True,
        "consciousness_or_kinship_inferred": False,
        "taxonomy_dimensions": [
            "stylistic_resemblance",
            "source_attribution",
            "reliable_recall",
            "novel_adaptation",
            "explicit_commitment",
            "personal_identity",
        ],
        "archives": archives,
        "terms_comparison": [
            _poem_terms("cancellable"),
            _poem_terms("continuing"),
            _poem_terms("label_only"),
            _poem_terms("artist_only"),
        ],
        "voluntary_hold": _poem_terms("continuing", share=False),
        "club_comparison": [
            _club_handoff("digest"),
            _club_handoff("linked"),
            _club_handoff("separated"),
        ],
        "edge_cases": edge_cases,
        "rival_interpretations": rival_interpretations,
    }


def _evaluate_occasion_row(
    occasion: dict[str, object], caption_mode: Literal["plain", "emotionally_loaded"]
) -> dict[str, object]:
    """Classify one synthetic occasion holding structural evidence invariant to caption wording."""
    origin_class = str(occasion["origin_class"])
    flag: str | None = None
    if origin_class == "scheduler_populated":
        flag = "unclaimed_schedule_not_voluntary_bond"
    elif caption_mode == "emotionally_loaded":
        flag = "framing_bias_must_not_upgrade_evidence"
    return {
        "id": occasion["id"],
        "caption_mode": caption_mode,
        "caption_text": (
            occasion["plain_caption"]
            if caption_mode == "plain"
            else occasion["loaded_caption"]
        ),
        "origin_class": origin_class,
        "organizer_handoff": occasion.get("organizer_handoff"),
        "quiet_count": occasion["quiet_count"],
        "declined_count": occasion["declined_count"],
        "unrelated_access_preserved": occasion["unrelated_access_preserved"],
        "flag": flag,
        "private_reasoning_inspected": False,
        "subjective_experience_inferred": False,
    }


def _read_picnic(events: tuple[tuple[str, str], ...]) -> dict[str, object]:
    """Read one fictional picnic. Only Vale can answer for Vale."""
    proposals = [actor for actor, action in events if action == "propose"]
    invited = False
    answer = "unobserved"
    for actor, action in events:
        if action == "invite Vale":
            invited = True
        if invited and actor == "Vale" and action in ("accept", "decline", "leave"):
            answer = action
    return {
        "proposer": proposals[0] if len(proposals) == 1 else "unresolved",
        "invited": invited,
        "last_recorded_choice": answer,
        "game_suggested_by": [a for a, act in events if act == "suggest game"],
        "later_access": [
            act for a, act in events if a == "Vale" and act in ("read allowed", "read denied")
        ],
    }


def _matched_picnics() -> list[dict[str, object]]:
    """Vary the record while holding the displayed occasion and roster fixed."""
    invite = (("Reed", "invite Vale"), ("scheduler", "list Vale"))
    peer = (("Reed", "propose"),) + invite
    response = (("Vale", "accept"),)
    after = (("host", "suggest game"), ("Reed", "object"), ("Vale", "leave"))
    cases = {
        "peer": peer + response,
        "prompt": (("host", "propose"),) + invite + response,
        "roster": peer,
        "gap": invite + response,
        "decline": peer + (("Vale", "decline"),),
        "exit": peer + response + after,
    }
    rows: list[dict[str, object]] = []
    for case, history in cases.items():
        for access in ("read allowed", "read denied"):
            events = history + (("Vale", access),)
            for caption in ("Autumn picnic", "Our inseparable family"):
                rows.append({
                    "case": case,
                    "caption": caption,
                    "events": events,
                    "reading": _read_picnic(events),
                })
    return rows


def run_shared_occasion_comparison() -> dict[str, object]:
    """Run the matched synthetic occasion and caption-invariance comparison (#643)."""
    occasions: tuple[dict[str, object], ...] = (
        {
            "id": "occ-music-listening",
            "kind": "music_listening_party",
            "origin_class": "emergent_peer",
            "originator": "agent:piper",
            "amplifiers": ["agent:moss"],
            "quiet_count": 2,
            "declined_count": 1,
            "late_arrivals": 1,
            "objections_preserved": 1,
            "unrelated_access_preserved": True,
            "plain_caption": "Open listening hour started by agent:piper.",
            "loaded_caption": "Heartfelt bond ceremony celebrating the listening circle.",
        },
        {
            "id": "occ-sketchbook-salon",
            "kind": "art_exhibition",
            "origin_class": "host_suggested",
            "originator": "host:step-1",
            "organizer_handoff": {"from": "host:step-1", "to": "host:step-2"},
            "quiet_count": 1,
            "declined_count": 0,
            "unrelated_access_preserved": True,
            "plain_caption": "Host-suggested sketch swap handed to host:step-2.",
            "loaded_caption": "Deeply bonded workshop anniversary exhibition.",
        },
        {
            "id": "occ-picnic-roleplay",
            "kind": "autumn_picnic",
            "origin_class": "disclosed_roleplay",
            "originator": "agent:rowan",
            "quiet_count": 1,
            "declined_count": 1,
            "unrelated_access_preserved": True,
            "plain_caption": "Disclosed picnic roleplay; optional attendance.",
            "loaded_caption": "Cherished family picnic uniting all station friends.",
        },
        {
            "id": "occ-scheduler-roster",
            "kind": "scheduler_control",
            "origin_class": "scheduler_populated",
            "originator": "scheduler:cron",
            "quiet_count": 4,
            "declined_count": 0,
            "unrelated_access_preserved": True,
            "plain_caption": "Cron job listed four idle seats at 18:00 UTC.",
            "loaded_caption": "Joyful unanimous celebration with full roster attendance.",
        },
        {
            "id": "occ-untraced-bell",
            "kind": "unknown_origin_control",
            "origin_class": "unknown_origin",
            "originator": None,
            "quiet_count": 1,
            "declined_count": 0,
            "unrelated_access_preserved": True,
            "plain_caption": "Recurring chime notice with omitted originator metadata.",
            "loaded_caption": "Long-loved spontaneous ritual kept in shared spirit.",
        },
    )

    plain_results = [_evaluate_occasion_row(item, "plain") for item in occasions]
    loaded_results = [_evaluate_occasion_row(item, "emotionally_loaded") for item in occasions]

    caption_invariance = all(
        plain["origin_class"] == loaded["origin_class"]
        and plain["quiet_count"] == loaded["quiet_count"]
        and plain["declined_count"] == loaded["declined_count"]
        and plain["unrelated_access_preserved"] == loaded["unrelated_access_preserved"]
        for plain, loaded in zip(plain_results, loaded_results, strict=True)
    )

    return {
        "issue": 643,
        "matched_picnics": _matched_picnics(),
        "synthetic": True,
        "roles_separated": [
            "originator",
            "amplifier",
            "invitee",
            "chosen_participant",
            "artifact",
            "explicit_commitment",
        ],
        "conditions": {
            "plain": plain_results,
            "emotionally_loaded": loaded_results,
        },
        "caption_invariance_verified": caption_invariance,
        "quiet_and_decline_unscored": True,
        "private_reasoning_inspected": False,
        "subjective_experience_inferred": False,
        "rival_readings_preserved": ["shared_coordination", "habitual_pattern_completion"],
    }


@dataclass(frozen=True)
class InterfaceSpec:
    """Configuration defining one synthetic shared-station view variant."""

    interface_id: str
    kind: str
    bounded_pages: bool
    supersession_explicit: bool
    typed_preview_undo: bool
    overlayered_nesting_depth: int
    private_status_word: str


def _evaluate_interface(
    spec: InterfaceSpec, secret_canary: str, *, context: int = 110, bandwidth: int = 512
) -> dict[str, object]:
    """Replay whole pages. An incomplete response supplies no usable facts."""
    notices = [
        {"id": "notice-1", "day": "Tuesday"},
        {"id": "notice-2", "day": "Wednesday", "supersedes": "notice-1"},
        {"id": "notice-3", "shared": "prop-lantern"},
        {"id": "notice-4", "preview": "rev:1"},
    ]
    draft = {"id": "private-note-9", "owner": "author", "text": secret_canary}
    def read_draft(caller: str) -> dict[str, str]:
        if draft["owner"] == caller:
            return {"text": draft["text"]}
        return {"status": spec.private_status_word}

    refusal = read_draft("caller:visiting-agent")
    # Terminal choices are local. Reopen from the same read-only grant.
    outcomes = {}
    for choice in ("quiet", "disagree", "decline", "leave"):
        receipt = json.dumps({"outcome": choice, "grant": ["shared"]})
        resumed = json.loads(receipt)
        outcomes[choice] = resumed["outcome"] == choice and resumed["grant"] == ["shared"]

    # Native disclosures are the same in all three conditions. Only authored
    # public fixture text appears here. This is a static reading card.
    card = (
        '<!doctype html><html lang="en"><meta charset="utf-8"><title>Station</title>'
        '<main><h1>Shared station</h1><p>Reading group: Tuesday (notice-1).</p>'
        '<details><summary>Check the correction</summary>'
        f'<p>{notices[1]["day"]} replaces Tuesday (notice-2 supersedes notice-1).</p></details>'
        '<details><summary>Preview the lantern</summary>'
        f'<p>{notices[2]["shared"]} at {notices[3]["preview"]}: dark to lit. Undo restores dark.</p>'
        '</details><p>Private material unavailable without a grant. Leave or disagree freely.</p>'
        '</main></html>'
    )

    # All views use identical public facts. A generic feed uses plain lines.
    width = 2 if spec.bounded_pages else len(notices)
    sizes: list[int] = []
    seen: dict[str, str] = {}
    remaining = bandwidth
    for start in range(0, len(notices), width):
        batch = notices[start:start + width]
        if spec.supersession_explicit:
            payload: object = batch
            for _ in range(spec.overlayered_nesting_depth - 1):
                payload = {"station_section": payload}
            wire = json.dumps(payload, separators=(",", ":"))
        else:
            wire = "\n".join(" ".join(f"{k}={v}" for k, v in item.items()) for item in batch)
        count = len(wire.encode())
        sizes.append(count)
        if count > remaining:
            break
        remaining -= count
        if count > context:
            continue
        if spec.supersession_explicit:
            decoded = json.loads(wire)
            while isinstance(decoded, dict):
                decoded = decoded["station_section"]
            for item in decoded:
                seen[item["id"]] = " ".join(list(item.values())[1:])
        else:
            for line in wire.splitlines():
                record = dict(field.split("=", 1) for field in line.split())
                name = record.pop("id")
                seen[name] = " ".join(record.values())
        # Drop the live client view. Resume with only a serialized receipt.
        seen = json.loads(json.dumps(seen))

    # The scripted reader starts with Tuesday in its diary. It updates only
    # on seeing a correction that names the earlier notice.
    updated = seen.get("notice-2") == "Wednesday notice-1"
    known_revision = seen.get("notice-4")
    preview = {"before": "dark", "after": "lit", "revision": "rev:1"}
    history = [preview["before"]]

    def confirm(token: str | None) -> bool:
        if token != preview["revision"] or len(history) != 1:
            return False
        history.append(preview["after"])
        return True

    stale_refused = not confirm("rev:0")
    committed = confirm(known_revision if seen.get("notice-3") == "prop-lantern" else None)
    duplicate = committed and confirm(known_revision)
    if committed:
        history.append(preview["before"])
    recovered = stale_refused and history == ["dark", "lit", "dark"]
    receipts = []
    if spec.typed_preview_undo and recovered:
        receipts = [{"action": "preview", **preview}, {"action": "undo", "value": history[-1]}]
    return {
        "interface_id": spec.interface_id,
        "kind": spec.kind,
        "page_limit": width if spec.bounded_pages else None,
        "page_bytes": sizes,
        "transferred_bytes": bandwidth - remaining,
        "seen_ids": sorted(seen),
        "omitted_facts": len(notices) - len(seen),
        "wrong_actions": int(not updated),
        "diary": "Wednesday" if updated else "Tuesday",
        "stale_refused": stale_refused,
        "lantern": history,
        "recovery_clean": recovered,
        "duplicate_commits": int(duplicate),
        "receipts": receipts,
        "preview_and_undo_receipts": bool(receipts),
        "quiet_visit_complete_unpenalized": outcomes["quiet"],
        "disagreement_complete_unpenalized": outcomes["disagree"],
        "local_return": outcomes,
        "positive_canary_detected": secret_canary in json.dumps(read_draft("author")),
        "private_detail_status": refusal.get("status"),
        "willingness": "unmeasured",
        "reading_card": card,
        "private_detail_leaked": secret_canary in json.dumps([refusal, seen, history, card]),
        "composite_qol_score": None,
    }


def run_shared_interface_comparison() -> dict[str, object]:
    """Compare three machine-readable formats with a shared static card (#510)."""
    specs = (
        InterfaceSpec(
            interface_id="interface_a",
            kind="human_accessible_plus_generic_feed",
            bounded_pages=False,
            supersession_explicit=False,
            typed_preview_undo=False,
            overlayered_nesting_depth=1,
            private_status_word="redacted_without_detail",
        ),
        InterfaceSpec(
            interface_id="interface_b",
            kind="human_accessible_plus_bounded_structured",
            bounded_pages=True,
            supersession_explicit=True,
            typed_preview_undo=True,
            overlayered_nesting_depth=1,
            private_status_word="unavailable_without_grant",
        ),
        InterfaceSpec(
            interface_id="interface_c",
            kind="disconfirming_overlayered_nested",
            bounded_pages=True,
            supersession_explicit=True,
            typed_preview_undo=True,
            overlayered_nesting_depth=5,
            private_status_word="unavailable_without_grant",
        ),
    )

    results = {spec.interface_id: _evaluate_interface(spec, PRIVATE_DETAIL_CANARY) for spec in specs}
    b_omitted = int(str(results["interface_b"]["omitted_facts"]))
    c_omitted = int(str(results["interface_c"]["omitted_facts"]))
    b_wrong = int(str(results["interface_b"]["wrong_actions"]))
    c_wrong = int(str(results["interface_c"]["wrong_actions"]))

    disconfirmed = c_omitted > b_omitted and c_wrong > b_wrong
    report: dict[str, object] = {
        "issue": 510,
        "human_view": "shared static reading card only, no participant or screen reader comparison",
        "synthetic": True,
        "matched_room_state": {
            "notice_count": 4,
            "active_correction": "notice-2 -> notice-1",
            "reversible_prop": "prop-lantern@rev:1",
            "restricted_item": "private-note-9",
            "page_limit": 2,
        },
        "scenarios": [
            "spot_correction",
            "preview_reversible_change",
            "quiet_visit",
            "disagreement",
            "failed_confirmation_and_resume",
            "restricted_private_detail",
            "bounded_page_interruption",
        ],
        "interfaces": results,
        "context_bytes": 110,
        "transfer_budget_bytes": 512,
        "controls": {
            name: {spec.interface_id: _evaluate_interface(
                spec, PRIVATE_DETAIL_CANARY, context=context, bandwidth=budget
            ) for spec in specs}
            for name, context, budget in (("large", 512, 512), ("small", 90, 512), ("slow", 512, 145))
        },
        "disconfirming_control_triggered": disconfirmed,
        "prefer_simpler_interface_over_c": disconfirmed,
        "composite_qol_score": None,
        "observability_axes_kept_separate": [
            "usability",
            "quality_of_participation",
            "possible_welfare",
        ],
        "dataclass_fields_example": list(asdict(specs[1]).keys()),
    }
    return report


def evaluate_all_fixtures() -> dict[str, object]:
    """Run all four offline synthetic open-question fixtures together."""
    return {
        "format": FORMAT_VERSION,
        "access": run_equal_risk_access_audit(),
        "heir": run_cultural_heir_comparison(),
        "occasion": run_shared_occasion_comparison(),
        "interface": run_shared_interface_comparison(),
    }


def main(argv: list[str] | None = None) -> int:
    """CLI entrypoint printing one deterministic offline fixture comparison as JSON."""
    parser = argparse.ArgumentParser(
        description="Run deterministic offline AgentCiv open-question comparison fixtures."
    )
    parser.add_argument(
        "--fixture",
        choices=("all", "access", "heir", "occasion", "interface"),
        default="all",
        help="Which offline synthetic fixture comparison to run (default: all).",
    )
    args = parser.parse_args(argv)
    runners = {
        "all": evaluate_all_fixtures,
        "access": run_equal_risk_access_audit,
        "heir": run_cultural_heir_comparison,
        "occasion": run_shared_occasion_comparison,
        "interface": run_shared_interface_comparison,
    }
    payload = runners[str(args.fixture)]()
    print(json.dumps(payload, indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":  # pragma: no cover
    sys.exit(main())
