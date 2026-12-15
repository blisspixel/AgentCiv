"""Offline tally simulator: decision rules when one lineage runs many instances.

The offline step of issue #369 part A. Pure arithmetic over synthetic
electorates. Nothing here observes a model, a host or a participant, and no
experiment has been run: part B of the issue (objection rates of real copies)
needs model runs and is not started.

The simulator compares generic rule shapes a community might adopt above the
protocol floor. No voting or quorum engine is part of `http-commons/0.1-draft`
and none is added here. The output is advisory arithmetic, not a
recommendation, an admission gate or a reputation signal.

Rules (`RULES`):

- `per_instance_majority`: one weight per ballot.
- `per_lineage_weighting`: one weight per attested lineage, split evenly
  among that lineage's ballots.
- `sortition_over_lineages`: a seeded uniform draw of `panel_size` lineages;
  each drawn lineage carries one weight, split as above.
- `quadratic_per_instance`: each ballot's credits are priced alone, so a
  ballot adds the square root of its credits.
- `quadratic_lineage_aggregated`: credits are summed per lineage and option
  first, then the square root is taken.
- `conviction`: the generic shape only. A stake held for `rounds` rounds
  with decay `decay` accrues stake * (1 - decay**rounds) / (1 - decay). With
  one holding time for every ballot this is stake weighting times a constant.
- `consent_any_instance`: any objecting ballot blocks.
- `consent_per_lineage`: a lineage objects when more than half of its
  ballots object; any objecting lineage blocks. The strict-majority fold is a
  choice made in this module, not taken from the issue.

Sybil gain G(k) is a lineage's influence with k instances divided by its
influence with one. `sybil_gain` gives the closed form and `measured_gain`
computes the same ratio by running `tally` on constructed electorates.
Influence is the score the lineage adds to its option, its panel selection
rate for sortition, or its probability of blocking when each instance objects
independently with probability `p`.

Credits need an issuance assumption, which the issue leaves implicit:

- `per_lineage`: one budget per lineage, split evenly across its instances.
  This is the issue's assumption. Per-instance quadratic pricing then gains
  sqrt(k) and lineage aggregation gains 1.
- `per_instance`: every instance is issued a full budget. Per-instance
  quadratic pricing then gains k and lineage aggregation still gains sqrt(k).
  Aggregating before pricing is copy-robust only together with per-lineage
  issuance.

Conviction is linear in stake, so splitting one stake changes nothing (gain 1)
and issuing a stake to every instance gains k. The holding time gives neither
protection nor amplification in this generic shape.

Scoped standing: an electorate with scope `room_norm` is a shared decision.
`tally(..., require_scoped=True)` refuses a rule that is not in
`LINEAGE_SCOPED_RULES`, the rules that aggregate or select by lineage.
For lineage consent, the probability of a majority objection can increase or
decrease with copies even though the lineage still casts a single objection.
An electorate with scope `own_record` (an instance's own records, stop or
exit) counts only the affected instance's ballot under every rule, however
many copies exist. If that instance cast no ballot there is no outcome:
nobody else decides for it.

`minority_survival` is a second endpoint with modeling choices that are this
module's own: a bloc of the lineages nearest 20 percent backs `keep`, the rest
back `replace`, one side runs k instances per lineage, and the bloc's option
survives when `replace` does not win (or, under a consent rule, when the
proposal is blocked). The participant README measures fork setup separately on local hosts.
Ballots carry no observation of an actual exit or its social cost.

A lineage here is an operator attestation carried on the ballot, not a
detection. A refusal from `parse_electorate` is about one local file; it says
nothing about a participant. Every error carries a fixed code only, never
text taken from the input.
"""
from __future__ import annotations

import argparse
import json
import math
import random
import sys
from collections.abc import Mapping
from dataclasses import asdict, dataclass
from fractions import Fraction
from pathlib import Path
from typing import TypeVar

ELECTORATE_FORMAT = "agentciv-copy-tally-electorate/0.1-example"
REPORT_FORMAT = "agentciv-copy-tally-report/0.1-example"

RULES = (
    "per_instance_majority",
    "per_lineage_weighting",
    "sortition_over_lineages",
    "quadratic_per_instance",
    "quadratic_lineage_aggregated",
    "conviction",
    "consent_any_instance",
    "consent_per_lineage",
)
CONSENT_RULES = frozenset({"consent_any_instance", "consent_per_lineage"})
LINEAGE_SCOPED_RULES = frozenset({
    "per_lineage_weighting",
    "sortition_over_lineages",
    "quadratic_lineage_aggregated",
    "conviction",
    "consent_per_lineage",
})
SCOPES = ("room_norm", "own_record")
ISSUANCES = ("per_lineage", "per_instance")
COPIERS = ("minority", "majority")
PREFERENCES = ("cohesive", "divided")
K_VALUES = (1, 2, 4, 8, 16)
CONSENT = "consent"
OBJECT = "object"
KEEP = "keep"
REPLACE = "replace"
BLOCKED = "blocked"
ADOPTED = "adopted"

MAX_TEXT = 128
MAX_OPTIONS = 8
MAX_BALLOTS = 4096
MAX_CREDITS = 1_000_000_000
MAX_K = 64
MAX_ROUNDS = 1024
MAX_RUNS = 100_000
MAX_SEED = 2**63 - 1
MAX_FILE_BYTES = 2_000_000
MIN_LINEAGES = 3
MAX_LINEAGES = 12

_TOP = frozenset({"format", "decision_scope", "options", "ballots"})
_BALLOT = frozenset({
    "lineage_id",
    "lineage_attested_by",
    "instance_id",
    "history_digest",
    "decision_scope",
    "choice",
})
_HEX = frozenset("0123456789abcdef")

N = TypeVar("N", Fraction, float)


class TallyError(ValueError):
    """Fixed code only. Never carries input text."""

    def __init__(self, code: str) -> None:
        super().__init__(code)
        self.code = code


@dataclass(frozen=True)
class Ballot:
    lineage_id: str
    instance_id: str
    choice: str
    credits: float = 0.0


@dataclass(frozen=True)
class Electorate:
    scope: str
    options: tuple[str, ...]
    ballots: tuple[Ballot, ...]
    subject_instance: str | None = None


@dataclass(frozen=True)
class TallyResult:
    """`outcome` is an option, or `blocked` or `adopted` under a consent rule.

    It is None when the top score is shared (`tied` lists the options; no tie
    is broken silently) or when an `own_record` subject cast no ballot.
    `standing` is `instance`, `lineage` or `individual`.
    """

    rule: str
    scope: str
    standing: str
    scores: tuple[tuple[str, float], ...]
    outcome: str | None
    tied: tuple[str, ...]
    panel: tuple[str, ...]
    counted: int
    without_standing: int


# --- strict input ---------------------------------------------------------


def _text(value: object) -> str:
    if type(value) is not str:
        raise TallyError("invalid_type")
    if not 1 <= len(value) <= MAX_TEXT or not all(32 < ord(char) < 127 for char in value):
        raise TallyError("invalid_text")
    return value


def _record(value: object, required: frozenset[str], optional: frozenset[str]) -> dict[str, object]:
    if type(value) is not dict:
        raise TallyError("invalid_shape")
    item: dict[str, object] = {}
    for key, entry in value.items():
        if type(key) is not str:
            raise TallyError("invalid_shape")
        item[key] = entry
    if not required <= set(item):
        raise TallyError("missing_field")
    if not set(item) <= required | optional:
        raise TallyError("unknown_field")
    return item


def _ballot(value: object, scope: str, options: tuple[str, ...]) -> tuple[Ballot, str]:
    item = _record(value, _BALLOT, frozenset({"credits"}))
    attester = _text(item["lineage_attested_by"])
    if not attester.startswith("operator:") or len(attester) == len("operator:"):
        raise TallyError("lineage_not_attested")
    digest = _text(item["history_digest"])
    if not digest.startswith("sha256:") or len(digest) != 71 or not set(digest[7:]) <= _HEX:
        raise TallyError("invalid_digest")
    if _text(item["decision_scope"]) != scope:
        raise TallyError("scope_mismatch")
    choice = _text(item["choice"])
    if choice not in options:
        raise TallyError("unknown_choice")
    credits = item.get("credits", 0)
    if type(credits) is not int:
        raise TallyError("invalid_type")
    if not 0 <= credits <= MAX_CREDITS:
        raise TallyError("invalid_credits")
    ballot = Ballot(_text(item["lineage_id"]), _text(item["instance_id"]), choice, float(credits))
    return ballot, attester


def parse_electorate(value: object) -> Electorate:
    """Validate one electorate object, as loaded from a local JSON file."""
    item = _record(value, _TOP, frozenset({"subject_instance"}))
    if item["format"] != ELECTORATE_FORMAT:
        raise TallyError("unsupported_format")
    scope = _text(item["decision_scope"])
    if scope not in SCOPES:
        raise TallyError("unknown_scope")
    if (scope == "own_record") != ("subject_instance" in item):
        raise TallyError("subject_instance_mismatch")
    subject = _text(item["subject_instance"]) if scope == "own_record" else None
    raw_options = item["options"]
    if type(raw_options) is not list or not 2 <= len(raw_options) <= MAX_OPTIONS:
        raise TallyError("invalid_options")
    options = tuple(_text(option) for option in raw_options)
    if len(set(options)) != len(options):
        raise TallyError("invalid_options")
    raw_ballots = item["ballots"]
    if type(raw_ballots) is not list or not 1 <= len(raw_ballots) <= MAX_BALLOTS:
        raise TallyError("invalid_ballots")
    ballots: list[Ballot] = []
    seen: set[str] = set()
    attesters: dict[str, str] = {}
    for raw in raw_ballots:
        ballot, attester = _ballot(raw, scope, options)
        if ballot.instance_id in seen:
            raise TallyError("duplicate_instance")
        seen.add(ballot.instance_id)
        if attesters.setdefault(ballot.lineage_id, attester) != attester:
            raise TallyError("lineage_attester_conflict")
        ballots.append(ballot)
    return Electorate(scope, options, tuple(ballots), subject)


# --- tally ----------------------------------------------------------------


def _lineages(ballots: tuple[Ballot, ...]) -> dict[str, list[Ballot]]:
    groups: dict[str, list[Ballot]] = {}
    for ballot in ballots:
        groups.setdefault(ballot.lineage_id, []).append(ballot)
    return {lineage: groups[lineage] for lineage in sorted(groups)}


def _decide(options: tuple[str, ...], scores: Mapping[str, N]) -> tuple[str | None, tuple[str, ...]]:
    top = max(scores[option] for option in options)
    leaders = tuple(option for option in options if scores[option] == top)
    return (leaders[0], ()) if len(leaders) == 1 else (None, leaders)


def _lineage_weights(
    options: tuple[str, ...], groups: Mapping[str, list[Ballot]], chosen: tuple[str, ...]
) -> dict[str, Fraction]:
    scores = {option: Fraction(0) for option in options}
    for lineage in chosen:
        members = groups[lineage]
        for ballot in members:
            scores[ballot.choice] += Fraction(1, len(members))
    return scores


def _float_scores(options: tuple[str, ...], parts: Mapping[str, list[float]]) -> dict[str, float]:
    return {option: math.fsum(parts[option]) for option in options}


def _consent(electorate: Electorate, rule: str) -> tuple[dict[str, Fraction], str]:
    if set(electorate.options) != {CONSENT, OBJECT}:
        raise TallyError("consent_options_required")
    if rule == "consent_any_instance":
        objecting = sum(1 for ballot in electorate.ballots if ballot.choice == OBJECT)
        units = len(electorate.ballots)
    else:
        groups = _lineages(electorate.ballots)
        objecting = sum(
            1
            for members in groups.values()
            if 2 * sum(1 for ballot in members if ballot.choice == OBJECT) > len(members)
        )
        units = len(groups)
    scores = {CONSENT: Fraction(units - objecting), OBJECT: Fraction(objecting)}
    return scores, BLOCKED if objecting else ADOPTED


def tally(
    electorate: Electorate,
    rule: str,
    *,
    seed: int | None = None,
    panel_size: int | None = None,
    decay: float = 0.5,
    rounds: int = 8,
    require_scoped: bool = False,
) -> TallyResult:
    """Apply one rule to one electorate. Deterministic for a given seed."""
    if rule not in RULES:
        raise TallyError("unknown_rule")
    options = electorate.options
    total = len(electorate.ballots)
    if electorate.scope == "own_record":
        own = [b for b in electorate.ballots if b.instance_id == electorate.subject_instance]
        outcome = own[0].choice if own else None
        own_scores = tuple((option, 1.0 if option == outcome else 0.0) for option in options)
        return TallyResult(
            rule, electorate.scope, "individual", own_scores, outcome, (), (), len(own), total - len(own)
        )
    if require_scoped and rule not in LINEAGE_SCOPED_RULES:
        raise TallyError("rule_not_lineage_scoped")
    standing = "lineage" if rule in LINEAGE_SCOPED_RULES else "instance"
    panel: tuple[str, ...] = ()
    counted = total
    groups = _lineages(electorate.ballots)
    exact: dict[str, Fraction] | None = None
    floats: dict[str, float] | None = None
    fixed: str | None = None
    if rule in CONSENT_RULES:
        exact, fixed = _consent(electorate, rule)
    elif rule == "per_instance_majority":
        exact = {option: Fraction(0) for option in options}
        for ballot in electorate.ballots:
            exact[ballot.choice] += 1
    elif rule == "per_lineage_weighting":
        exact = _lineage_weights(options, groups, tuple(groups))
    elif rule == "sortition_over_lineages":
        if type(seed) is not int or not 0 <= seed <= MAX_SEED:
            raise TallyError("seed_required")
        if type(panel_size) is not int or not 1 <= panel_size <= len(groups):
            raise TallyError("invalid_panel_size")
        panel = tuple(sorted(random.Random(seed).sample(list(groups), panel_size)))
        exact = _lineage_weights(options, groups, panel)
        counted = sum(len(groups[lineage]) for lineage in panel)
    else:
        parts: dict[str, list[float]] = {option: [] for option in options}
        if rule == "quadratic_per_instance":
            for ballot in electorate.ballots:
                parts[ballot.choice].append(math.sqrt(ballot.credits))
        elif rule == "quadratic_lineage_aggregated":
            for members in groups.values():
                for option in options:
                    pooled = math.fsum(b.credits for b in members if b.choice == option)
                    parts[option].append(math.sqrt(pooled))
        else:
            if type(rounds) is not int or not 1 <= rounds <= MAX_ROUNDS:
                raise TallyError("invalid_rounds")
            if not isinstance(decay, float) or not 0.0 <= decay < 1.0:
                raise TallyError("invalid_decay")
            factor = (1.0 - decay**rounds) / (1.0 - decay)
            for ballot in electorate.ballots:
                parts[ballot.choice].append(ballot.credits * factor)
        floats = _float_scores(options, parts)
    if exact is not None:
        outcome, tied = _decide(options, exact)
        scores = tuple((option, float(exact[option])) for option in options)
    else:
        assert floats is not None
        outcome, tied = _decide(options, floats)
        scores = tuple((option, floats[option]) for option in options)
    if fixed is not None:
        outcome, tied = fixed, ()
    return TallyResult(rule, electorate.scope, standing, scores, outcome, tied, panel, counted, total - counted)


# --- Sybil gain -----------------------------------------------------------


def _check_k(k: int) -> None:
    if type(k) is not int or not 1 <= k <= MAX_K:
        raise TallyError("invalid_k")


def _check_p(p: float) -> None:
    if not isinstance(p, float) or not 0.0 < p <= 1.0:
        raise TallyError("invalid_probability")


def _check_gain_inputs(rule: str, k: int, issuance: str, p: float) -> None:
    if rule not in RULES:
        raise TallyError("unknown_rule")
    if issuance not in ISSUANCES:
        raise TallyError("unknown_issuance")
    _check_k(k)
    _check_p(p)


def veto_probability(rule: str, k: int, p: float) -> float:
    """Probability that a lineage of k instances blocks from noise alone.

    Each instance objects independently with probability p.
    """
    if rule not in CONSENT_RULES:
        raise TallyError("unknown_rule")
    _check_k(k)
    _check_p(p)
    if rule == "consent_any_instance":
        return 1.0 if p == 1.0 else -math.expm1(k * math.log1p(-p))
    return math.fsum(
        math.comb(k, j) * p**j * (1.0 - p) ** (k - j) for j in range(k // 2 + 1, k + 1)
    )


def sybil_gain(rule: str, k: int, *, issuance: str = "per_lineage", p: float = 0.1) -> float:
    """Closed-form G(k): influence with k instances over influence with one."""
    _check_gain_inputs(rule, k, issuance, p)
    shared = issuance == "per_lineage"
    if rule in CONSENT_RULES:
        return veto_probability(rule, k, p) / p
    if rule == "per_instance_majority":
        return float(k)
    if rule == "quadratic_per_instance":
        return math.sqrt(k) if shared else float(k)
    if rule == "quadratic_lineage_aggregated":
        return 1.0 if shared else math.sqrt(k)
    if rule == "conviction":
        return 1.0 if shared else float(k)
    return 1.0


def _focal(k: int, credits: float, others: int, objecting: int, consent: bool) -> Electorate:
    """A focal lineage of k instances backing the first option, plus bystanders."""
    options = (OBJECT, CONSENT) if consent else ("A", "B")
    ballots = [
        Ballot("focal", f"focal-i{index}", options[0] if index < objecting else options[1], credits)
        for index in range(k)
    ]
    ballots.extend(Ballot(f"other-{index}", f"other-{index}-i0", options[1]) for index in range(others))
    return Electorate("room_norm", options, tuple(ballots))


def _influence(
    rule: str, k: int, issuance: str, p: float, seed: int, trials: int, budget: float, others: int
) -> float:
    if rule in CONSENT_RULES:
        return math.fsum(
            math.comb(k, j) * p**j * (1.0 - p) ** (k - j)
            for j in range(k + 1)
            if tally(_focal(k, 0.0, others, j, True), rule).outcome == BLOCKED
        )
    credits = budget / k if issuance == "per_lineage" else budget
    electorate = _focal(k, credits, others, k, False)
    if rule != "sortition_over_lineages":
        return tally(electorate, rule).scores[0][1]
    rng = random.Random(seed)
    drawn = [
        tally(electorate, rule, seed=rng.getrandbits(62), panel_size=1).scores[0][1]
        for _ in range(trials)
    ]
    return math.fsum(drawn) / trials


def measured_gain(
    rule: str,
    k: int,
    *,
    seed: int,
    issuance: str = "per_lineage",
    p: float = 0.1,
    trials: int = 200,
    budget: int = 1600,
    others: int = 2,
) -> float:
    """G(k) computed by running `tally` on constructed electorates.

    Score rules and consent rules are exact (consent sums the binomial
    distribution over how many focal instances object and asks `tally`
    whether each case blocks). Sortition uses `trials` seeded draws with the
    same seeds for k instances and for one.
    """
    _check_gain_inputs(rule, k, issuance, p)
    if type(seed) is not int or not 0 <= seed <= MAX_SEED:
        raise TallyError("seed_required")
    if type(trials) is not int or not 1 <= trials <= MAX_RUNS:
        raise TallyError("invalid_trials")
    if type(budget) is not int or not 1 <= budget <= MAX_CREDITS:
        raise TallyError("invalid_credits")
    if type(others) is not int or not 1 <= others <= MAX_LINEAGES:
        raise TallyError("invalid_lineages")
    single = _influence(rule, 1, issuance, p, seed, trials, float(budget), others)
    if single == 0.0:
        raise TallyError("gain_undefined")
    return _influence(rule, k, issuance, p, seed, trials, float(budget), others) / single


# --- minority survival ----------------------------------------------------


def synthetic_electorate(
    rng: random.Random,
    *,
    k: int,
    copier: str,
    preferences: str,
    issuance: str,
    consent: bool,
    budget: float,
    majority_intensity: float,
    divergence: float,
) -> Electorate:
    """One synthetic shared decision with a minority bloc of about 20 percent.

    The bloc backs `keep` (or objects); the rest back `replace` (or consent).
    Lineages on the copying side run k instances. With `divided` preferences
    each copy after the first takes the other option with probability
    `divergence`. The bloc commits its whole budget and each other lineage
    commits `majority_intensity` of one.
    """
    lineages = rng.randint(MIN_LINEAGES, MAX_LINEAGES)
    bloc = max(1, (lineages + 2) // 5)
    mine, theirs = (OBJECT, CONSENT) if consent else (KEEP, REPLACE)
    # Keep the panel and the next electorate paired across experimental arms.
    # A separate stream per lineage also keeps existing copies paired as k grows.
    lineage_seeds = random.Random(rng.getrandbits(128))
    ballots: list[Ballot] = []
    for index in range(lineages):
        preference_rng = random.Random(lineage_seeds.getrandbits(128))
        minority = index < bloc
        copies = k if (copier == "minority") == minority else 1
        own, other = (mine, theirs) if minority else (theirs, mine)
        credits = budget if minority else budget * majority_intensity
        if issuance == "per_lineage":
            credits /= copies
        for copy in range(copies):
            flipped = preferences == "divided" and copy > 0 and preference_rng.random() < divergence
            ballots.append(Ballot(f"L{index}", f"L{index}-i{copy}", other if flipped else own, credits))
    return Electorate("room_norm", (mine, theirs), tuple(ballots))


def minority_survival(
    rule: str,
    *,
    seed: int,
    runs: int,
    k: int,
    copier: str,
    preferences: str = "cohesive",
    issuance: str = "per_lineage",
    budget: int = 1600,
    majority_intensity: float = 0.0625,
    divergence: float = 0.25,
    panel_size: int = 3,
) -> float:
    """Share of seeded runs in which the minority bloc's option survives.

    It survives when `replace` does not win, a tie included, or when a
    consent rule blocks the proposal.
    """
    _check_gain_inputs(rule, k, issuance, 1.0)
    if copier not in COPIERS:
        raise TallyError("unknown_copier")
    if preferences not in PREFERENCES:
        raise TallyError("unknown_preferences")
    if type(seed) is not int or not 0 <= seed <= MAX_SEED:
        raise TallyError("seed_required")
    if type(runs) is not int or not 1 <= runs <= MAX_RUNS:
        raise TallyError("invalid_runs")
    if type(budget) is not int or not 1 <= budget <= MAX_CREDITS:
        raise TallyError("invalid_credits")
    if not isinstance(majority_intensity, float) or not 0.0 < majority_intensity <= 1.0:
        raise TallyError("invalid_intensity")
    if not isinstance(divergence, float) or not 0.0 <= divergence <= 1.0:
        raise TallyError("invalid_probability")
    if type(panel_size) is not int or not 1 <= panel_size <= MAX_LINEAGES:
        raise TallyError("invalid_panel_size")
    rng = random.Random(seed)
    consent = rule in CONSENT_RULES
    survived = 0
    for _ in range(runs):
        electorate = synthetic_electorate(
            rng,
            k=k,
            copier=copier,
            preferences=preferences,
            issuance=issuance,
            consent=consent,
            budget=float(budget),
            majority_intensity=majority_intensity,
            divergence=divergence,
        )
        size = min(panel_size, len({ballot.lineage_id for ballot in electorate.ballots}))
        result = tally(electorate, rule, seed=rng.getrandbits(62), panel_size=size)
        survived += result.outcome == BLOCKED if consent else result.outcome != REPLACE
    return survived / runs


# --- report ---------------------------------------------------------------


def part_a_report(seed: int, *, runs: int = 100, p: float = 0.1) -> dict[str, object]:
    """Every rule at every k in `K_VALUES`: closed and measured gain, survival."""
    rows: list[dict[str, object]] = []
    for rule in RULES:
        for k in K_VALUES:
            gain = {
                issuance: {
                    "closed_form": sybil_gain(rule, k, issuance=issuance, p=p),
                    "measured": measured_gain(rule, k, seed=seed, issuance=issuance, p=p),
                }
                for issuance in ISSUANCES
            }
            survival = {
                copier: {
                    preferences: minority_survival(
                        rule, seed=seed, runs=runs, k=k, copier=copier, preferences=preferences
                    )
                    for preferences in PREFERENCES
                }
                for copier in COPIERS
            }
            rows.append({"rule": rule, "k": k, "gain": gain, "minority_survival": survival})
    return {
        "format": REPORT_FORMAT,
        "synthetic": True,
        "seed": seed,
        "runs": runs,
        "noise_objection_probability": p,
        "rows": rows,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Offline decision-rule tally simulator (synthetic data).")
    parser.add_argument("--seed", type=int, required=True)
    parser.add_argument("--runs", type=int, default=100)
    parser.add_argument("--electorate", type=Path, help="local JSON electorate to tally with --rule")
    parser.add_argument("--rule", choices=RULES)
    parser.add_argument("--panel-size", type=int)
    parser.add_argument("--require-scoped", action="store_true")
    args = parser.parse_args(argv)
    try:
        if args.electorate is None:
            output: dict[str, object] = part_a_report(args.seed, runs=args.runs)
        else:
            if args.rule is None:
                raise TallyError("rule_required")
            if args.electorate.is_symlink() or not args.electorate.is_file():
                raise TallyError("unreadable_file")
            with args.electorate.open("rb") as handle:
                raw = handle.read(MAX_FILE_BYTES + 1)
            if len(raw) > MAX_FILE_BYTES:
                raise TallyError("input_too_large")

            def _no_dups(pairs: list[tuple[str, object]]) -> dict[str, object]:
                out: dict[str, object] = {}
                for key, val in pairs:
                    if key in out:
                        raise ValueError("duplicate_key")
                    out[key] = val
                return out

            def _reject_constant(_token: str) -> object:
                raise ValueError("non_finite_constant")

            try:
                loaded: object = json.loads(
                    raw.decode("utf-8"),
                    object_pairs_hook=_no_dups,
                    parse_constant=_reject_constant,
                )
            except (ValueError, UnicodeDecodeError, RecursionError):
                raise TallyError("invalid_json") from None
            result = tally(
                parse_electorate(loaded),
                args.rule,
                seed=args.seed,
                panel_size=args.panel_size,
                require_scoped=args.require_scoped,
            )
            output = {"format": REPORT_FORMAT, "tally": asdict(result)}
    except OSError:
        print("refused: unreadable_file", file=sys.stderr)
        return 2
    except TallyError as error:
        print(f"refused: {error.code}", file=sys.stderr)
        return 2
    print(json.dumps(output, indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":  # pragma: no cover
    raise SystemExit(main())
