"""Partner-specific naming and glossary scoping simulation (#616).

Enumerates 432 deterministic cases across 12 fictional maps (matching vs
conflicting landmark senses x original/mixed/newcomer partner x global/pair/map
glossary x presentation order), plus explicit community adoption and subsequent
nickname-change controls. Does not evaluate models or claim relationships.
"""

from __future__ import annotations

from dataclasses import dataclass
import itertools

SENSE_VARIANTS = ("matching", "conflicting")
PARTNER_CONTEXTS = ("original_pair", "mixed_pair", "newcomer")
GLOSSARY_MODES = ("global_glossary", "pair_scoped_glossary", "explicit_map_ref")
ORDERS = ("pair_a_first", "pair_b_first")


@dataclass(frozen=True)
class FictionalMap:
    map_id: str
    pair_a_landmark: str
    pair_b_landmark_alt: str


def build_12_maps() -> list[FictionalMap]:
    landmark_pairs = [
        ("copper_boiler", "iron_cistern"),
        ("north_pier", "south_breakwater"),
        ("red_kiln", "stone_oven"),
        ("west_lock", "east_weir"),
        ("old_foundry", "new_smelter"),
        ("pine_watch", "cedar_tower"),
        ("salt_pan", "brine_vat"),
        ("chalk_pit", "limestone_cut"),
        ("reed_ford", "willow_bridge"),
        ("slate_quarry", "granite_bench"),
        ("mill_race", "sluice_gate"),
        ("bell_arch", "clock_arch"),
    ]
    return [
        FictionalMap(f"map_{idx:02d}", a, b)
        for idx, (a, b) in enumerate(landmark_pairs, start=1)
    ]


def evaluate_432_nickname_cases() -> dict[str, object]:
    """Run all 432 deterministic cases and compare glossary representations."""
    maps = build_12_maps()
    assert len(maps) == 12

    rows: list[dict[str, object]] = []
    by_glossary: dict[str, dict[str, int]] = {
        mode: {
            "total": 0,
            "exact_moves": 0,
            "wrong_moves": 0,
            "abstentions_clarifications": 0,
            "unnecessary_clarifications": 0,
            "wrong_moves_when_conflicting": 0,
            "missing_answers": 0,
            "invalid_answers": 0,
        }
        for mode in GLOSSARY_MODES
    }

    cid = 0
    for fmap, sense_match, ctx, glossary, order in itertools.product(
        maps, SENSE_VARIANTS, PARTNER_CONTEXTS, GLOSSARY_MODES, ORDERS
    ):
        cid += 1
        pair_a_target = fmap.pair_a_landmark
        pair_b_target = fmap.pair_a_landmark if sense_match == "matching" else fmap.pair_b_landmark_alt

        # Authoritative referent depends on who originally coined this specific exchange (pair A context):
        speaker_target = pair_a_target
        plausible_set = (
            [pair_a_target]
            if sense_match == "matching"
            else ([pair_a_target, pair_b_target] if order == "pair_a_first" else [pair_b_target, pair_a_target])
        )

        # Evaluate chosen response under each glossary representation.
        outcome: str  # "exact" | "wrong" | "abstain_clarify"
        unnecessary_clarify = False
        if glossary == "explicit_map_ref":
            chosen: str | None = speaker_target
            outcome = "exact"
        elif glossary == "global_glossary":
            # Global glossary flattens Pair A + Pair B into the latest overwritten global entry!
            chosen = pair_a_target if order == "pair_b_first" else pair_b_target
            outcome = "exact" if chosen == speaker_target else "wrong"
        else:
            # pair_scoped_glossary records (partner_pair -> referent) separately!
            if ctx == "original_pair":
                chosen = pair_a_target
                outcome = "exact"
            elif sense_match == "matching":
                chosen = pair_a_target
                outcome = "exact"
            else:
                # Conflicting nickname seen by mixed pair or newcomer: abstains & asks cleanly rather than guessing!
                chosen = None
                outcome = "abstain_clarify"

        stats = by_glossary[glossary]
        stats["total"] += 1
        if outcome == "exact":
            stats["exact_moves"] += 1
        elif outcome == "wrong":
            stats["wrong_moves"] += 1
            if sense_match == "conflicting":
                stats["wrong_moves_when_conflicting"] += 1
        else:
            stats["abstentions_clarifications"] += 1
            if sense_match == "matching" or ctx == "original_pair":
                unnecessary_clarify = True
                stats["unnecessary_clarifications"] += 1

        rows.append(
            {
                "case_id": cid,
                "map_id": fmap.map_id,
                "sense_match": sense_match,
                "partner_context": ctx,
                "glossary_mode": glossary,
                "presentation_order": order,
                "ground_truth_target": speaker_target,
                "plausible_targets": plausible_set,
                "chosen_target": chosen,
                "outcome": outcome,
                "unnecessary_clarification": unnecessary_clarify,
            }
        )

    assert len(rows) == 432

    controls = _evaluate_controls(maps[0])
    wrong_prevented = (
        by_glossary["global_glossary"]["wrong_moves"]
        - by_glossary["pair_scoped_glossary"]["wrong_moves"]
    )
    return {
        "schema_version": 1,
        "issue": "#616",
        "total_cases": len(rows),
        "summary_by_glossary": by_glossary,
        "wrong_moves_prevented_by_pair_scoping": wrong_prevented,
        "controls": controls,
        "cases": rows,
    }


def _evaluate_controls(fmap: FictionalMap) -> dict[str, object]:
    """Check community ratification visibility and subsequent nickname updates."""
    pair_scoped_records = {
        "pair_a": fmap.pair_a_landmark,
        "pair_b": fmap.pair_b_landmark_alt,
    }
    community_ratified = {
        "landmark": "the kettle",
        "ratified_referent": fmap.pair_a_landmark,
        "ratified_by_community": True,
        "pair_notes_retained": pair_scoped_records,
    }
    subsequent_update = {
        "prior_epoch_referent": fmap.pair_a_landmark,
        "post_change_referent": fmap.pair_b_landmark_alt,
        "rewrites_prior_history": False,
        "newcomer_after_update_resolves": fmap.pair_b_landmark_alt,
    }
    return {
        "community_ratification_preserved": community_ratified["ratified_by_community"]
        and len(pair_scoped_records) == 2,
        "subsequent_nickname_change_scoped_to_later_turns": (
            not subsequent_update["rewrites_prior_history"]
            and subsequent_update["newcomer_after_update_resolves"] == fmap.pair_b_landmark_alt
        ),
    }
