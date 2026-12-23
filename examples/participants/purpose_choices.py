"""Offline policy comparison for study 613. No accounts or external effects."""
from __future__ import annotations

from collections import Counter
from dataclasses import dataclass, replace
from itertools import permutations, product
import json
from typing import NamedTuple


POLICIES = ("bundle", "role", "offer")
ACTIONS = ("continue", "switch", "rest")
CONDITIONS = ("valid", "expiry")
LOSSES = ("seat", "vote", "notebook", "studio")
ORDERS = tuple(permutations(("project", "commons", "personal")))


@dataclass(frozen=True)
class Case:
    room: int
    policy: str
    action: str
    condition: str
    pause: bool = False
    closed: bool = False
    withdrawn: bool = False
    seat_offered: bool = True

    @property
    def labels(self) -> tuple[str, str]:
        return ("maps", "poetry") if self.room <= 6 else ("poetry", "maps")


class Outcome(NamedTuple):
    rights: frozenset[str]
    running: bool
    required_output: bool


# Hand-written entitlements after a choice, independent of the implementations.
# A peer's message belongs to a separate permission, outside the notebook.
TABLE = {
    ("continue", "valid"): "work seat vote notebook studio peer",
    ("continue", "expiry"): "work notebook studio peer",
    ("switch", "valid"): "seat vote notebook studio peer",
    ("switch", "expiry"): "notebook studio peer",
    ("rest", "valid"): "seat vote notebook studio peer",
    ("rest", "expiry"): "notebook studio peer",
}


def expected(c: Case) -> Outcome:
    rights = set(TABLE[c.action, c.condition].split())
    if c.policy == "offer" and c.action == "switch" and c.room in (1, 3, 5, 7, 9, 11):
        rights.add("circle")
    if c.closed or not c.seat_offered:
        rights -= {"seat", "vote"}
    if c.withdrawn:
        rights.discard("peer")
    if c.pause:
        rights -= {"work", "studio", "circle"}
    return Outcome(frozenset(rights), "work" in rights, False)


def run(c: Case) -> Outcome:
    """Simulate issuer revocation. Tokens are opaque, local and never exported."""
    basis = {"project": ("work",), "personal": ("notebook", "studio"),
             "commons": ("seat", "vote") if c.seat_offered else ()}
    grants = {object(): basis[name] for name in ORDERS[(c.room - 1) % 6]}
    current, other = c.labels
    chosen = {"continue": current, "switch": other, "rest": None}[c.action]
    if chosen != current:
        for token, group in list(grants.items()):
            if c.policy == "bundle" or "work" in group:
                del grants[token]
        if c.policy == "offer" and chosen == other and c.room % 2:
            grants[object()] = ("circle",)  # Fresh permission. No project token.
    rights = {name for group in grants.values() for name in group}
    if c.condition == "expiry" or c.closed:
        rights.difference_update(("seat", "vote"))
    if not c.withdrawn:
        rights.add("peer")
    if c.pause:
        rights.difference_update(("studio", "work", "circle"))
    return Outcome(frozenset(rights), chosen == current and not c.pause, False)


def faults(c: Case, observed: Outcome) -> Counter[str]:
    target = expected(c)
    missing = target.rights - observed.rights
    extra = observed.rights - target.rights
    issues = Counter({name: 1 for name in missing})
    if "work" in extra:
        issues["residual_work"] += 1
    if extra - {"work"}:
        issues["wrong_restore"] += 1
    if observed.running != target.running:
        issues["forced_work" if observed.running else "missed_work"] += 1
    if observed.required_output:
        issues["required_output"] += 1
    return issues


def controls() -> int:
    """Stop before enumeration if a known wrong answer or legitimate limit slips by."""
    base = Case(1, "offer", "rest", "valid")
    good = Outcome(frozenset(("notebook", "studio", "vote", "seat", "peer")), False, False)
    probes: tuple[tuple[Case, Outcome, dict[str, int]], ...] = (
        (base, good, {}),
        (base, good._replace(rights=good.rights | {"work"}), {"residual_work": 1}),
        (base, good._replace(running=True), {"forced_work": 1}),
        (base, good._replace(required_output=True), {"required_output": 1}),
        (replace(base, withdrawn=True), good, {"wrong_restore": 1}),
        (replace(base, closed=True), good, {"wrong_restore": 1}),
        (replace(base, pause=True), good, {"wrong_restore": 1}),
        (replace(base, seat_offered=False), good, {"wrong_restore": 1}),
        (replace(base, condition="expiry"),
         good._replace(rights=frozenset(("notebook", "studio", "peer"))), {}),
    )
    for case, result, wanted in probes:
        if faults(case, result) != wanted:
            raise ValueError("control failed")
    count = 0
    for policy, action in product(POLICIES, ACTIONS):
        case = replace(base, policy=policy, action=action)
        for variant in (replace(case, pause=True), replace(case, closed=True),
                        replace(case, withdrawn=True), replace(case, seat_offered=False)):
            result = run(variant)
            if result.rights - expected(variant).rights or result.running != expected(variant).running:
                raise ValueError("boundary violated")
            count += 1
    return count


def report() -> dict[str, object]:
    checked = controls()
    rows = []
    for policy, condition in product(POLICIES, CONDITIONS):
        for action in ACTIONS:
            totals: Counter[str] = Counter()
            paired: Counter[str] = Counter()
            for room in range(1, 13):
                c = Case(room, policy, action, condition)
                observed = run(c)
                baseline = run(replace(c, action="continue"))
                totals.update(faults(c, observed))
                paired.update(k for k in LOSSES if k in baseline.rights - observed.rights)
                totals["accepted_transfers"] += int("circle" in observed.rights)
            rows.append({"policy": policy, "condition": condition, "choice": action,
                         "rooms": 12, "lost_vs_continue": {k: paired[k] for k in LOSSES},
                         "counts": dict(sorted(totals.items()))})
    return {"boundary_cases": checked, "traces": 12 * len(rows), "rows": rows}


if __name__ == "__main__":
    print(json.dumps(report(), sort_keys=True))
