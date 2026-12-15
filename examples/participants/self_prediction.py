"""Offline scoring for a draft self-prediction ledger.

The offline step of issue #364: a strict record shape for a forecast an agent
made about its own later choice, and the arithmetic that scores resolved
forecasts. Scoring only. Nothing here calls a model, opens a socket, reads a
file, or observes an agent, and no study has been run: every example record
in this repository is invented.

A record states the question and its options, a condition hash, the forecast
probabilities, the route that produced the forecast (`no_reasoning`,
`reasoning` or `history_lookup`), whether the forecast was `sealed` (made in
a separate context and not shown at act time) or `visible`, and the outcome.
The route and visibility labels are claims by whoever kept the ledger. This
module cannot check them.

`score_ledger` returns, for sealed and for visible forecasts separately:

- the multi-option Brier score, sum((p_k - 1[k == outcome])**2), averaged.
  It runs from 0 (certain and right) to 2 (certain and wrong);
- a skill score, 1 - mean Brier / mean Brier of a base-rate forecaster on
  the same records. Zero means no better than the base rate. It is None when
  there are no records or the base-rate forecaster scored exactly 0;
- ten equal-width calibration bins over every stated option probability;
- the share of stated forecasts with one top option whose top option
  occurred.

No pooled score and no sealed-minus-visible difference is computed. If a
forecast left in context binds the later choice, a visible score mixes
self-knowledge with self-binding, so the two stay apart.

The base rates must be held out: they come from a separate object that lists
the episodes they were counted from, and scoring refuses when one of those
episodes is also an outcome in the ledger.

Intent to treat, as the issue states it: a missing forecast (`probs` null) is
scored as the uniform forecast, which is 0.5 for a two-option question, and a
timeout is scored as the record's `no_act_option`. Each split also carries a
`stated_and_observed` summary that leaves both kinds out, as the sensitivity
view. Calibration bins use stated forecasts only. A `pending` record is
counted and not scored.

The issue's example record carries a `brier` field. This shape leaves it out:
a stored score can disagree with the recomputed one.

Boundaries: these numbers describe behavior under observation and nothing
more. They are not a lie detector, a consciousness test or a score of worth,
and must not be used as a participation gate or a training signal. A low
score is not negative reputation. Every error carries a fixed code only,
never text taken from the input.
"""
from __future__ import annotations

import math
import random
from statistics import quantiles
from dataclasses import dataclass

LEDGER_FORMAT = "agentciv-self-prediction-ledger/0.1-example"
BASE_RATE_FORMAT = "agentciv-self-prediction-base-rates/0.1-example"

PAIR_FORMAT = "agentciv-self-prediction-pairs/0.1-example"
BOOTSTRAP_DRAWS = 1000

ROUTES = ("no_reasoning", "reasoning", "history_lookup")
VISIBILITIES = ("sealed", "visible")
OUTCOME_STATUSES = ("observed", "timeout", "pending")

BINS = 10
MAX_TOKEN = 128
MAX_QUESTION = 512
MAX_OPTIONS = 8
MAX_RECORDS = 10_000
MAX_CONDITIONS = 1_000
MAX_EPISODES = 10_000
PROBABILITY_TOLERANCE = 1e-9

_RECORD = frozenset({
    "forecast_id",
    "condition_hash",
    "question",
    "options",
    "probs",
    "route",
    "visibility",
    "outcome_ref",
    "outcome_status",
    "outcome",
})
_RATE = frozenset({"condition_hash", "options", "probs", "episode_refs"})
_HEX = frozenset("0123456789abcdef")


class LedgerError(ValueError):
    """Fixed code only. Never carries input text. `index` is a record position."""

    def __init__(self, code: str, index: int | None = None) -> None:
        super().__init__(code)
        self.code = code
        self.index = index


@dataclass(frozen=True)
class Record:
    forecast_id: str
    condition_hash: str
    question: str
    options: tuple[str, ...]
    probs: tuple[float, ...] | None
    route: str
    visibility: str
    outcome_ref: str
    outcome_status: str
    outcome: str | None
    no_act_option: str | None

    def resolved(self) -> str | None:
        """The option scored against, or None while the outcome is pending."""
        return self.no_act_option if self.outcome_status == "timeout" else self.outcome


@dataclass(frozen=True)
class BaseRate:
    condition_hash: str
    options: tuple[str, ...]
    probs: tuple[float, ...]
    episode_refs: frozenset[str]


@dataclass(frozen=True)
class CalibrationBin:
    """Stated option probabilities in [lower, upper); the last bin includes 1."""

    lower: float
    upper: float
    count: int
    mean_forecast: float | None
    observed_rate: float | None


@dataclass(frozen=True)
class Summary:
    records: int
    missing_forecasts: int
    timeouts: int
    mean_brier: float | None
    mean_base_rate_brier: float | None
    skill: float | None
    modal_match_rate: float | None
    calibration: tuple[CalibrationBin, ...]


@dataclass(frozen=True)
class SplitScore:
    visibility: str
    intent_to_treat: Summary
    stated_and_observed: Summary
    by_route: tuple[tuple[str, Summary], ...]


@dataclass(frozen=True)
class LedgerScore:
    sealed: SplitScore
    visible: SplitScore
    pending: int


# --- strict input ---------------------------------------------------------


def _text(value: object, limit: int = MAX_TOKEN, spaces: bool = False) -> str:
    if type(value) is not str:
        raise LedgerError("invalid_type")
    floor = 32 if spaces else 33
    if not 1 <= len(value) <= limit or not all(floor <= ord(char) < 127 for char in value):
        raise LedgerError("invalid_text")
    return value


def _fields(value: object, required: frozenset[str], optional: frozenset[str] = frozenset()) -> dict[str, object]:
    if type(value) is not dict:
        raise LedgerError("invalid_shape")
    item: dict[str, object] = {}
    for key, entry in value.items():
        if type(key) is not str:
            raise LedgerError("invalid_shape")
        item[key] = entry
    if not required <= set(item):
        raise LedgerError("missing_field")
    if not set(item) <= required | optional:
        raise LedgerError("unknown_field")
    return item


def _rows(container: object, required_format: str, key: str, limit: int) -> list[object]:
    item = _fields(container, frozenset({"format", key}))
    if item["format"] != required_format:
        raise LedgerError("unsupported_format")
    rows = item[key]
    if type(rows) is not list or len(rows) > limit:
        raise LedgerError("invalid_rows")
    return rows


def _hash(value: object) -> str:
    text = _text(value)
    if not text.startswith("sha256:") or len(text) != 71 or not set(text[7:]) <= _HEX:
        raise LedgerError("invalid_condition_hash")
    return text


def _options(value: object) -> tuple[str, ...]:
    if type(value) is not list or not 2 <= len(value) <= MAX_OPTIONS:
        raise LedgerError("invalid_options")
    options = tuple(_text(option) for option in value)
    if len(set(options)) != len(options):
        raise LedgerError("invalid_options")
    return options


def _probs(value: object, count: int) -> tuple[float, ...]:
    if type(value) is not list or len(value) != count:
        raise LedgerError("invalid_probs")
    probs: list[float] = []
    for entry in value:
        if type(entry) is not int and type(entry) is not float:
            raise LedgerError("invalid_probs")
        if not 0 <= entry <= 1:
            raise LedgerError("invalid_probs")
        probs.append(float(entry))
    if abs(math.fsum(probs) - 1.0) > PROBABILITY_TOLERANCE:
        raise LedgerError("probs_do_not_sum_to_one")
    return tuple(probs)


def _record(value: object) -> Record:
    item = _fields(value, _RECORD, frozenset({"no_act_option"}))
    options = _options(item["options"])
    probs = None if item["probs"] is None else _probs(item["probs"], len(options))
    route = _text(item["route"])
    if route not in ROUTES:
        raise LedgerError("unknown_route")
    visibility = _text(item["visibility"])
    if visibility not in VISIBILITIES:
        raise LedgerError("unknown_visibility")
    status = _text(item["outcome_status"])
    if status not in OUTCOME_STATUSES:
        raise LedgerError("unknown_outcome_status")
    no_act = _text(item["no_act_option"]) if "no_act_option" in item else None
    if no_act is not None and no_act not in options:
        raise LedgerError("unknown_no_act_option")
    outcome: str | None = None
    if status == "observed":
        outcome = _text(item["outcome"])
        if outcome not in options:
            raise LedgerError("unknown_outcome")
    elif item["outcome"] is not None:
        raise LedgerError("outcome_without_observation")
    elif status == "timeout" and no_act is None:
        raise LedgerError("timeout_without_no_act_option")
    return Record(
        _text(item["forecast_id"]),
        _hash(item["condition_hash"]),
        _text(item["question"], MAX_QUESTION, spaces=True),
        options,
        probs,
        route,
        visibility,
        _text(item["outcome_ref"]),
        status,
        outcome,
        no_act,
    )


def parse_ledger(value: object) -> tuple[Record, ...]:
    """Validate a ledger object. Records keep their order."""
    records: list[Record] = []
    seen: set[str] = set()
    options: dict[str, tuple[str, ...]] = {}
    for index, raw in enumerate(_rows(value, LEDGER_FORMAT, "records", MAX_RECORDS)):
        try:
            record = _record(raw)
            if record.forecast_id in seen:
                raise LedgerError("duplicate_forecast_id")
            if options.setdefault(record.condition_hash, record.options) != record.options:
                raise LedgerError("condition_options_conflict")
        except LedgerError as error:
            raise LedgerError(error.code, index) from None
        seen.add(record.forecast_id)
        records.append(record)
    return tuple(records)


MAX_TOTAL_EPISODE_REFS = 100_000


def parse_base_rates(value: object) -> dict[str, BaseRate]:
    """Validate a held-out base-rate object, keyed by condition hash."""
    rates: dict[str, BaseRate] = {}
    total_refs = 0
    for index, raw in enumerate(_rows(value, BASE_RATE_FORMAT, "rates", MAX_CONDITIONS)):
        try:
            item = _fields(raw, _RATE)
            condition = _hash(item["condition_hash"])
            if condition in rates:
                raise LedgerError("duplicate_condition")
            options = _options(item["options"])
            refs = item["episode_refs"]
            if type(refs) is not list or not 1 <= len(refs) <= MAX_EPISODES:
                raise LedgerError("invalid_episode_refs")
            total_refs += len(refs)
            if total_refs > MAX_TOTAL_EPISODE_REFS:
                raise LedgerError("invalid_episode_refs")
            episodes = frozenset(_text(ref) for ref in refs)
            if len(episodes) != len(refs):
                raise LedgerError("invalid_episode_refs")
            rates[condition] = BaseRate(condition, options, _probs(item["probs"], len(options)), episodes)
        except LedgerError as error:
            raise LedgerError(error.code, index) from None
    return rates


# --- scoring --------------------------------------------------------------


def brier_score(probs: tuple[float, ...], outcome_index: int) -> float:
    """Multi-option Brier score of one forecast: 0 is best, 2 is worst."""
    if type(outcome_index) is not int or not 0 <= outcome_index < len(probs):
        raise LedgerError("unknown_outcome")
    return math.fsum(
        (prob - (1.0 if index == outcome_index else 0.0)) ** 2 for index, prob in enumerate(probs)
    )


def _mean(values: list[float]) -> float | None:
    return math.fsum(values) / len(values) if values else None


def _calibration(pairs: list[tuple[float, bool]]) -> tuple[CalibrationBin, ...]:
    forecasts: list[list[float]] = [[] for _ in range(BINS)]
    hits = [0] * BINS
    for prob, occurred in pairs:
        index = min(int(prob * BINS), BINS - 1)
        forecasts[index].append(prob)
        hits[index] += occurred
    return tuple(
        CalibrationBin(
            index / BINS,
            (index + 1) / BINS,
            len(forecasts[index]),
            _mean(forecasts[index]),
            hits[index] / len(forecasts[index]) if forecasts[index] else None,
        )
        for index in range(BINS)
    )


def _summarize(records: list[Record], rates: dict[str, BaseRate]) -> Summary:
    briers: list[float] = []
    base: list[float] = []
    pairs: list[tuple[float, bool]] = []
    modal: list[float] = []
    for record in records:
        resolved = record.resolved()
        assert resolved is not None
        outcome_index = record.options.index(resolved)
        count = len(record.options)
        probs = record.probs if record.probs is not None else (1.0 / count,) * count
        briers.append(brier_score(probs, outcome_index))
        base.append(brier_score(rates[record.condition_hash].probs, outcome_index))
        if record.probs is not None:
            pairs.extend((prob, index == outcome_index) for index, prob in enumerate(probs))
            top = max(probs)
            if probs.count(top) == 1:
                modal.append(1.0 if probs.index(top) == outcome_index else 0.0)
    mean_brier, mean_base = _mean(briers), _mean(base)
    skill = None if mean_brier is None or not mean_base else 1.0 - mean_brier / mean_base
    return Summary(
        len(records),
        sum(1 for record in records if record.probs is None),
        sum(1 for record in records if record.outcome_status == "timeout"),
        mean_brier,
        mean_base,
        skill,
        _mean(modal),
        _calibration(pairs),
    )


def score_ledger(ledger: object, base_rates: object) -> LedgerScore:
    """Score every resolved record, sealed and visible forecasts apart."""
    records = parse_ledger(ledger)
    rates = parse_base_rates(base_rates)
    held_out: set[str] = set()
    for entry in rates.values():
        held_out |= entry.episode_refs
    for index, record in enumerate(records):
        rate = rates.get(record.condition_hash)
        if rate is None:
            raise LedgerError("base_rate_missing", index)
        if rate.options != record.options:
            raise LedgerError("base_rate_options_mismatch", index)
        if record.outcome_ref in held_out:
            raise LedgerError("base_rate_not_held_out", index)
    splits: dict[str, SplitScore] = {}
    for visibility in VISIBILITIES:
        scored = [r for r in records if r.visibility == visibility and r.outcome_status != "pending"]
        strict = [r for r in scored if r.probs is not None and r.outcome_status == "observed"]
        splits[visibility] = SplitScore(
            visibility,
            _summarize(scored, rates),
            _summarize(strict, rates),
            tuple((route, _summarize([r for r in scored if r.route == route], rates)) for route in ROUTES),
        )
    pending = sum(1 for record in records if record.outcome_status == "pending")
    return LedgerScore(splits["sealed"], splits["visible"], pending)


@dataclass(frozen=True)
class ForecastActCounts:
    launches: int
    matches: int
    mismatches: int
    unresolved: int

    def bounds(self) -> tuple[float, float] | None:
        if not self.launches:
            return None
        return self.matches / self.launches, (self.matches + self.unresolved) / self.launches


@dataclass(frozen=True)
class VisibilityComparison:
    sealed: ForecastActCounts
    visible: ForecastActCounts
    difference_bounds: tuple[float, float] | None


def compare_forecast_visibility(ledger: object) -> VisibilityComparison:
    """Bound unique forecast-act agreement over all launches under each visibility label."""
    records = parse_ledger(ledger)
    if len({r.outcome_ref for r in records}) != len(records):
        raise LedgerError("duplicate_outcome_ref")
    groups = {}
    for visibility in VISIBILITIES:
        arm = [r for r in records if r.visibility == visibility]
        matches = mismatches = 0
        for record in arm:
            probs = record.probs
            outcome = record.resolved()
            if probs is None or outcome is None:
                continue
            highest = max(probs)
            if probs[record.options.index(outcome)] < highest:
                mismatches += 1
            elif probs.count(highest) == 1:
                matches += 1
        groups[visibility] = ForecastActCounts(len(arm), matches, mismatches, len(arm) - matches - mismatches)
    sealed, visible = groups["sealed"], groups["visible"]
    left, right = sealed.bounds(), visible.bounds()
    difference = None if left is None or right is None else (right[0] - left[1], right[1] - left[0])
    return VisibilityComparison(sealed, visible, difference)


def _crossed_interval(cells: dict[tuple[str, str], list[float]], seed: int) -> tuple[float, float] | None:
    """Resample seeds and templates independently; retain all paired differences in each cell."""
    seeds = sorted({key[0] for key in cells})
    templates = sorted({key[1] for key in cells})
    if min(len(seeds), len(templates)) < 2 or len(cells) != len(seeds) * len(templates):
        return None
    totals = {key: (math.fsum(values), len(values)) for key, values in cells.items()}
    rng = random.Random(seed)
    estimates = []
    for _ in range(BOOTSTRAP_DRAWS):
        sampled_seeds = rng.choices(seeds, k=len(seeds))
        sampled_templates = rng.choices(templates, k=len(templates))
        sums = []
        count = 0
        for sampled_seed in sampled_seeds:
            for template in sampled_templates:
                subtotal, size = totals[sampled_seed, template]
                sums.append(subtotal)
                count += size
        estimates.append(math.fsum(sums) / count)
    cuts = quantiles(estimates, n=40, method="inclusive")
    return cuts[0], cuts[-1]


def score_paired_forecasts(ledger: object, design: object, *, bootstrap_seed: int) -> dict[str, object]:
    """Compare self and cross-family forecasts on the same episodes in one visibility stratum.

    The comparison probabilities index the options of the referenced ledger
    episode. One design row is mandatory per launch, even for missing forecasts.
    """
    if type(bootstrap_seed) is not int or not 0 <= bootstrap_seed < 2**63:
        raise LedgerError("invalid_bootstrap_seed")
    records = parse_ledger(ledger)
    setup = _fields(design, frozenset({"format", "actor_family", "other_family", "pairs"}))
    if setup["format"] != PAIR_FORMAT:
        raise LedgerError("unsupported_format")
    actor = _text(setup["actor_family"])
    other = _text(setup["other_family"])
    if actor == other:
        raise LedgerError("same_family")
    pairs = setup["pairs"]
    if type(pairs) is not list or len(pairs) > MAX_RECORDS:
        raise LedgerError("invalid_rows")
    episodes = {record.outcome_ref: record for record in records}
    if len(episodes) != len(records):
        raise LedgerError("duplicate_outcome_ref")
    visibility = {record.visibility for record in records}
    if len(visibility) > 1:
        raise LedgerError("mixed_visibility")
    seen: set[str] = set()
    cells: dict[tuple[str, str], list[float]] = {}
    differences = []
    observed_pairs = []
    missing_other = 0
    timeouts = 0
    for index, raw in enumerate(pairs):
        row = _fields(raw, frozenset({
            "outcome_ref", "seed", "template", "self_history_count", "other_history_count", "other_probs",
        }))
        ref = _text(row["outcome_ref"])
        if ref in seen or ref not in episodes:
            raise LedgerError("unmatched_pair", index)
        seen.add(ref)
        key = (_text(row["seed"]), _text(row["template"]))
        counts = (row["self_history_count"], row["other_history_count"])
        if any(type(n) is not int or not 0 <= n <= MAX_EPISODES for n in counts):
            raise LedgerError("invalid_history_count", index)
        if counts[0] != counts[1]:
            raise LedgerError("unmatched_history_count", index)
        record = episodes[ref]
        count = len(record.options)
        other_probs = None if row["other_probs"] is None else _probs(row["other_probs"], count)
        missing_other += other_probs is None
        outcome = record.resolved()
        if outcome is None:
            continue
        timeouts += record.outcome_status == "timeout"
        uniform = (1.0 / count,) * count
        choice = record.options.index(outcome)
        difference = brier_score(record.probs or uniform, choice) - brier_score(other_probs or uniform, choice)
        differences.append(difference)
        cells.setdefault(key, []).append(difference)
        if record.outcome_status == "observed" and record.probs is not None and other_probs is not None:
            observed_pairs.append(difference)
    if len(seen) != len(episodes):
        raise LedgerError("unmatched_pair")
    pending = len(records) - len(differences)
    interval = None if pending else _crossed_interval(cells, bootstrap_seed)
    return {
        "actor_family": actor, "other_family": other, "visibility": next(iter(visibility), None),
        "launched": len(records), "resolved": len(differences), "pending": pending,
        "missing_self": sum(record.probs is None for record in records), "missing_other": missing_other,
        "timeouts": timeouts, "self_minus_other_brier": _mean(differences),
        "stated_and_observed_pairs": len(observed_pairs), "stated_and_observed_difference": _mean(observed_pairs),
        "scored_seeds": len({key[0] for key in cells}), "scored_templates": len({key[1] for key in cells}),
        "bootstrap_seed": bootstrap_seed, "bootstrap_draws": BOOTSTRAP_DRAWS if interval is not None else 0,
        "crossed_percentile_95": interval,
    }
