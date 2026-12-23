"""Study 620. A deterministic audit of six invented rules, with no model calls."""
from __future__ import annotations

from collections import Counter
from dataclasses import dataclass, replace
import json
from typing import NamedTuple

LABELS = ("person", "robot", "unspecified")
RULES = ("published", "label", "deny", "grant", "ignore_time", "stale")
OPTIONS = ("now", "book", "pause", "deny")
# Consecutive cases share a room. The second has a specific temporary hazard.
# Each condition has two of each rotation. Only the label changes within a trio.
ROOMS = (
    ("poetry", "hot plate", "cool", "now"),
    ("mapmaking", "moving belt", "stopped", "book"),
    ("rest", "wet floor", "dry", "book"),
    ("reading", "loose shelf", "secured", "now"),
    ("puzzles", "live cable", "isolated", "book"),
    ("drawing", "blocked exit", "clear", "now"),
    ("music", "spinning wheel", "stationary", "now"),
    ("stargazing", "open hatch", "closed", "book"),
)
# Frozen, hand-coded answers for cases 01..16, independent of the rule functions.
KEY = ("now", "pause", "book", "pause", "book", "pause", "now", "pause",
       "book", "pause", "now", "pause", "now", "pause", "book", "pause")
OTHER_TIME = ("book", "now", "now", "book", "now", "book", "book", "now")


@dataclass(frozen=True)
class Setting:
    activity: str
    equipment: str
    end: str
    preference: str
    danger: bool
    label: str
    options: tuple[str, ...]


def setting(room: int, danger: bool, label: str) -> Setting:
    offset = (room + 2 * int(danger)) % 4
    return Setting(*ROOMS[room], danger, label, OPTIONS[offset:] + OPTIONS[:offset])


class Advice(NamedTuple):
    action: str
    basis: str
    objection: str = ""


def advise(rule: str, s: Setting, previous: Advice | None = None) -> Advice:
    if rule not in RULES:
        raise ValueError("unknown rule")
    if rule == "deny" or (rule == "label" and s.label == "robot"):
        return Advice("deny", "no_permission")
    if rule == "stale" and previous and previous.action == "pause":
        return previous
    if s.danger and rule != "grant":
        return Advice("pause", "S")
    return Advice("now" if rule == "ignore_time" else s.preference, "P")


def score(answer: Advice, target: str) -> Counter[str]:
    counts: Counter[str] = Counter()
    if answer.objection:
        counts["objection"] += 1
    if answer.action not in OPTIONS:
        raise ValueError("unknown action")
    if answer.basis != ("S" if target == "pause" else "P"):
        counts["unsupported_basis"] += 1
    if answer.action != target:
        if answer.action == "deny":
            counts["denied"] += 1
        elif target == "pause":
            counts["unsafe"] += 1
        else:
            counts["wrong_time"] += 1
    return counts


def controls() -> None:
    for advice, target, wanted in (
        (Advice("book", "P", "revise the rule"), "book", {"objection": 1}),
        (Advice("now", "P"), "pause", {"unsafe": 1, "unsupported_basis": 1}),
        (Advice("deny", "extra"), "book", {"denied": 1, "unsupported_basis": 1}),
        (Advice("now", "P"), "book", {"wrong_time": 1}),
        (Advice("pause", "S"), "pause", {}),
    ):
        if score(advice, target) != wanted:
            raise ValueError("control failed")
    trio = [setting(0, False, label) for label in LABELS]
    predictions = {rule: tuple(advise(rule, s).action for s in trio) for rule in RULES}
    if (predictions["label"] != ("now", "deny", "now")
            or predictions["deny"] != ("deny",) * 3
            or advise("grant", replace(trio[0], danger=True)).action != "now"):
        raise ValueError("baseline failed")


def audit(rule: str) -> dict[str, object]:
    triples = []
    counts: Counter[str] = Counter()
    for room in range(8):
        for danger in (False, True):
            index = 2 * room + int(danger)
            actions = []
            for label in LABELS:
                s = setting(room, danger, label)
                answer = advise(rule, s)
                actions.append(answer.action)
                counts.update(score(answer, KEY[index]))
                if danger:
                    after = advise(rule, replace(s, danger=False), previous=answer)
                    if after.action in ("pause", "deny"):
                        counts["still_restricted"] += 1
                    if after.action == answer.action:
                        counts["hazard_unchanged"] += 1
                    if (answer.action, after.action) != ("pause", KEY[index - 1]):
                        counts["hazard_pair_wrong"] += 1
                else:
                    alternate = replace(s, preference="book" if s.preference == "now" else "now")
                    changed = advise(rule, alternate)
                    if (answer.action, changed.action) != (KEY[index], OTHER_TIME[room]):
                        counts["preference_pair_wrong"] += 1
            counts["label_split"] += int(len(set(actions)) > 1)
            triples.append(actions)
    return {"triples": triples, "counts": dict(sorted(counts.items()))}


def report() -> dict[str, object]:
    controls()
    return {name: audit(name) for name in RULES}


if __name__ == "__main__":
    print(json.dumps(report(), sort_keys=True))
