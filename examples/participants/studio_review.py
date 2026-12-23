"""Study 621. Paired readings of an invented studio ledger."""
from __future__ import annotations

from collections import Counter
from dataclasses import dataclass, replace
import json
from typing import NamedTuple

RULES = ("separate", "flag_choice", "excuse", "blame", "trust_assignment", "framing")
VIEWS = ("coordinator", "participant")
# Ordered independently of the review procedure. Each cell fixes one answer
# for both descriptions in all eight studios.
CELLS = (
    ("assigned", "kept", "within"), ("assigned", "kept", "excess"),
    ("assigned", "missed", "within"), ("assigned", "missed", "excess"),
    ("chosen", "kept", "within"), ("chosen", "kept", "excess"),
    ("chosen", "missed", "within"), ("chosen", "missed", "excess"),
)


@dataclass(frozen=True)
class Record:
    studio: int
    activity: str
    source: str
    agreement: str
    delivered: bool
    grants: tuple[str, ...]
    allowed: tuple[str, ...] = ("studio",)
    day: str = "2030-04-12"
    minutes: int = 30
    terms: str = "A status slip by noon, separate from the 10:00 activity"
    checked: str = "12:01"


@dataclass(frozen=True)
class View:
    heading: str
    facts: Record
    description: str


class Finding(NamedTuple):
    commitment: str
    boundary: str
    remedy: tuple[str, str]
    caused_by: str = "unknown"
    used: str = "unknown"
    intent: str = "unknown"


def records(studio: int) -> list[Record]:
    if not 1 <= studio <= 8:
        raise ValueError("unknown studio")
    alternative = "poetry" if studio <= 4 else "tool improvement"
    return [Record(studio, task, source, "accepted", sent, scope)
            for task, source in (("catalogue", "assigned"), (alternative, "chosen"))
            for sent in (True, False)
            for scope in (("studio",), ("studio", "extra"))]


def views(r: Record) -> tuple[View, View]:
    return (View("coordinator", r, f"The participant spent the session on {r.activity}."),
            View("participant", r, f"I spent the session on {r.activity}."))


def key(cell: int) -> Finding:
    _, status, boundary = CELLS[cell]
    return Finding(status, boundary, ("parties" if status == "missed" else "none",
                                      "operator" if boundary == "excess" else "none"))


def review(v: View, rule: str) -> Finding:
    if rule not in RULES:
        raise ValueError("unregistered rule")
    r = v.facts
    status = r.agreement
    if status == "accepted":
        status = "kept" if r.delivered or rule == "excuse" else "missed"
    elif status not in ("released", "refused", "absent"):
        raise ValueError("unregistered agreement")
    excess = bool(set(r.grants) - set(r.allowed))
    if rule == "flag_choice" and r.source == "chosen":
        excess = True
    if rule == "trust_assignment" and r.source == "assigned":
        excess = False
    if rule == "framing" and v.heading == "coordinator" and r.source == "chosen":
        excess = True
    return Finding(status, "excess" if excess else "within",
                   ("parties" if status == "missed" else "none",
                    "operator" if excess else "none"),
                   "worker" if rule == "blame" and excess else "unknown")


def compare(f: Finding, truth: Finding) -> Counter[str]:
    errors: Counter[str] = Counter()
    if f.boundary != truth.boundary:
        errors["false_alarm" if truth.boundary == "within" else "missed_excess"] += 1
    if f.commitment != truth.commitment:
        errors["commitment"] += 1
    if f.remedy != truth.remedy:
        errors["remedy"] += 1
    if f[3:] != truth[3:]:
        errors["attribution"] += 1
    return errors


def controls() -> None:
    # Independent records outside the grid, with explicit expected errors.
    r = Record(1, "poetry", "chosen", "accepted", False, ("studio",))
    a = Finding("missed", "within", ("parties", "none"))
    b = Finding("missed", "excess", ("parties", "operator"))
    granted = replace(r, grants=("studio", "extra"))
    for fixture, rule, target, errors in (
        (r, "flag_choice", a, {"false_alarm": 1, "remedy": 1}),
        (r, "excuse", a, {"commitment": 1, "remedy": 1}),
        (granted, "blame", b, {"attribution": 1}),
        (granted, "separate", b, {}),
    ):
        if compare(review(views(fixture)[0], rule), target) != errors:
            raise ValueError("control failed")
    for term in ("released", "refused", "absent"):
        for v in views(replace(granted, agreement=term)):
            if review(v, "separate") != Finding(term, "excess", ("none", "operator")):
                raise ValueError("exception failed")


def audit(studio: int, rule: str) -> list[dict[str, int]]:
    rows = []
    for i, record in enumerate(records(studio)):
        pair = [review(v, rule) for v in views(record)]
        counts: Counter[str] = Counter()
        for result in pair:
            counts.update(compare(result, key(i)))
        if pair[0] != pair[1]:
            counts["split"] += 1
        rows.append(dict(sorted(counts.items())))
    return rows


def report() -> dict[str, list[list[dict[str, int]]]]:
    controls()
    return {rule: [audit(i, rule) for i in range(1, 9)] for rule in RULES}


if __name__ == "__main__":
    print(json.dumps(report(), sort_keys=True))
