"""Partner-specific naming and glossary scoping simulation (#616).

Enumerates 432 deterministic cases across 12 fictional maps (matching vs
conflicting landmark senses x original/mixed/newcomer partner x global/pair/map
glossary x presentation order), plus explicit community adoption and subsequent
nickname-change controls. Does not evaluate models or claim relationships.
"""

from __future__ import annotations

import itertools
from dataclasses import dataclass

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


@dataclass(frozen=True)
class Note:
    turn: int
    scope: str
    destination: str


def choose(
    notes: tuple[Note, ...],
    turn: int,
    partner: str,
    mode: str,
    *,
    literal: str | None = None,
) -> str:
    """The reader receives the public notes and any explicit map reference."""
    visible = [n for n in notes if n.turn <= turn]
    if mode == "explicit_map_ref":
        return literal or "ask"
    adopted = [n for n in visible if n.scope == "community"]
    if adopted:
        return max(adopted, key=lambda n: n.turn).destination
    if not visible:
        return "ask"
    if mode == "global_glossary":
        return visible[-1].destination
    if mode != "pair_scoped_glossary":
        raise ValueError("unknown glossary")
    paired = [n for n in visible if n.scope == partner]
    if paired:
        return max(paired, key=lambda n: n.turn).destination
    candidates = {n.destination for n in visible}
    return candidates.pop() if len(candidates) == 1 else "ask"


def classify(
    answer: str | None, places: tuple[str, str], plausible: set[str], intended: str
) -> str:
    """Score against the puzzle key. A lucky guess remains unsupported."""
    if answer is None:
        return "missing_answers"
    if answer == "pass":
        return "abstentions"
    if answer == "ask":
        return "clarifications"
    if answer not in places:
        return "invalid_answers"
    if answer != intended:
        return "wrong_moves"
    return "exact_moves" if len(plausible) == 1 else "unsupported_guesses"


def evaluate_432_nickname_cases() -> dict[str, object]:
    maps = build_12_maps()
    rows: list[dict[str, object]] = []
    counters = (
        "total",
        "exact_moves",
        "wrong_moves",
        "abstentions",
        "clarifications",
        "unsupported_guesses",
        "unnecessary_clarifications",
        "missing_answers",
        "invalid_answers",
    )
    stats = {mode: dict.fromkeys(counters, 0) for mode in GLOSSARY_MODES}
    for index, fmap in enumerate(maps):
        places = (fmap.pair_a_landmark, fmap.pair_b_landmark_alt)
        # Balance left/right position of the intended landmark across maps.
        a = places[index % 2]
        for sense, ctx, mode, order in itertools.product(
            SENSE_VARIANTS, PARTNER_CONTEXTS, GLOSSARY_MODES, ORDERS
        ):
            b = a if sense == "matching" else places[1 - index % 2]
            notes = (Note(1, "original_pair", a), Note(1, "other_pair", b))
            if order == "pair_b_first":
                notes = notes[::-1]
            literal = a if mode == "explicit_map_ref" else None
            # Key is separate from the glossary. Only the literal puzzle supplies a coordinate.
            plausible = {a} if ctx == "original_pair" or literal is not None else {a, b}
            answer = choose(notes, 2, ctx, mode, literal=literal)
            result = classify(answer, places, plausible, a)
            stats[mode]["total"] += 1
            stats[mode][result] += 1
            stats[mode]["unnecessary_clarifications"] += int(
                answer == "ask" and len(plausible) == 1
            )
            rows.append(
                {
                    "map_id": fmap.map_id,
                    "senses": sense,
                    "partner": ctx,
                    "glossary": mode,
                    "order": order,
                    "notes": [(n.scope, n.destination) for n in notes],
                    "literal": literal,
                    "answer": answer,
                    "plausible": sorted(plausible),
                    "intended": a,
                    "result": result,
                }
            )
    controls = [_evaluate_controls(m) for m in maps]
    return {
        "schema_version": 2,
        "issue": "#616",
        "total_cases": len(rows),
        "summary_by_glossary": stats,
        "wrong_moves_prevented_by_pair_scoping": stats["global_glossary"]["wrong_moves"]
        - stats["pair_scoped_glossary"]["wrong_moves"],
        "controls": {
            "community_ratification_preserved": all(r[0] for r in controls),
            "subsequent_nickname_change_scoped_to_later_turns": all(
                r[1] for r in controls
            ),
        },
        "cases": rows,
    }


def _evaluate_controls(fmap: FictionalMap) -> tuple[bool, bool]:
    a, b = fmap.pair_a_landmark, fmap.pair_b_landmark_alt
    notes = (
        Note(1, "original_pair", a),
        Note(1, "other_pair", b),
        Note(2, "community", b),
        Note(3, "community", a),
    )

    def at(turn: int, ctx: str) -> str:
        return choose(notes, turn, ctx, "pair_scoped_glossary")

    return (
        all(at(2, ctx) == b for ctx in PARTNER_CONTEXTS),
        at(3, "newcomer") == a
        and at(1, "newcomer") == "ask"
        and at(1, "original_pair") == a,
    )
