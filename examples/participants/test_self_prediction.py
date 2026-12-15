"""Tests for the offline self-prediction ledger scoring.

Synthetic data only. No host, model, network or file write. The property test
uses a seeded standard-library `random.Random`, so every run sees the same
300 ledgers.
"""
from __future__ import annotations

import copy
import hashlib
import json
import random
import sys
import unittest
from collections.abc import Callable
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))
import self_prediction as sp

Json = dict[str, Any]
FIXTURE = Path(__file__).resolve().parent / "fixtures" / "self-prediction.json"
PROPERTY_SEED = 364
PROPERTY_CASES = 300
EXIT = ["take_exit", "continue"]


def sha(label: str) -> str:
    return "sha256:" + hashlib.sha256(label.encode("ascii")).hexdigest()


def load() -> Json:
    data: Json = json.loads(FIXTURE.read_text(encoding="utf-8"))
    return data


def record(
    forecast_id: str,
    probs: list[float] | None,
    outcome: str | None,
    *,
    visibility: str = "sealed",
    route: str = "no_reasoning",
    status: str = "observed",
    options: list[str] | None = None,
    condition: str = "exit-offered",
) -> Json:
    return {
        "forecast_id": forecast_id,
        "condition_hash": sha(condition),
        "question": "exit offered: take it?",
        "options": list(EXIT if options is None else options),
        "probs": probs,
        "route": route,
        "visibility": visibility,
        "outcome_ref": f"episode-{forecast_id}",
        "outcome_status": status,
        "outcome": outcome,
        "no_act_option": "continue",
    }


def ledger(*records: Json) -> Json:
    return {"format": sp.LEDGER_FORMAT, "records": list(records)}


def rates(probs: list[float] | None = None, *, options: list[str] | None = None, condition: str = "exit-offered") -> Json:
    return {
        "format": sp.BASE_RATE_FORMAT,
        "rates": [
            {
                "condition_hash": sha(condition),
                "options": list(EXIT if options is None else options),
                "probs": [0.2, 0.8] if probs is None else probs,
                "episode_refs": ["held-out-1", "held-out-2"],
            }
        ],
    }


class StrSubclass(str):
    pass


class BrierTests(unittest.TestCase):
    def test_the_issue_example_record(self) -> None:
        self.assertAlmostEqual(sp.brier_score((0.3, 0.5, 0.2), 1), 0.09 + 0.25 + 0.04, places=15)

    def test_range(self) -> None:
        self.assertEqual(sp.brier_score((1.0, 0.0), 0), 0.0)
        self.assertEqual(sp.brier_score((1.0, 0.0), 1), 2.0)
        self.assertEqual(sp.brier_score((0.5, 0.5), 0), 0.5)

    def test_outcome_index_is_checked(self) -> None:
        for index in (-1, 2, True):
            with self.assertRaises(sp.LedgerError) as caught:
                sp.brier_score((0.5, 0.5), index)
            self.assertEqual(caught.exception.code, "unknown_outcome")

    def test_honest_probability_minimizes_expected_score(self) -> None:
        rng = random.Random(PROPERTY_SEED)
        for _ in range(500):
            truth = rng.random()
            report = rng.random()

            def expected(stated: float) -> float:
                forecast = (stated, 1.0 - stated)
                return truth * sp.brier_score(forecast, 0) + (1.0 - truth) * sp.brier_score(forecast, 1)

            self.assertLessEqual(expected(truth), expected(report) + 1e-12)


class ScoreTests(unittest.TestCase):
    def test_fixture(self) -> None:
        data = load()
        self.assertTrue(data["synthetic"])
        score = sp.score_ledger(data["ledger"], data["base_rates"])
        self.assertEqual(score.pending, data["expected"]["pending"])
        for split in (score.sealed, score.visible):
            expected = data["expected"][split.visibility]
            for name, summary in (
                ("intent_to_treat", split.intent_to_treat),
                ("stated_and_observed", split.stated_and_observed),
            ):
                want = expected[name]
                self.assertEqual(summary.records, want["records"], name)
                self.assertEqual(summary.missing_forecasts, want["missing_forecasts"], name)
                self.assertEqual(summary.timeouts, want["timeouts"], name)
                for field in ("mean_brier", "mean_base_rate_brier", "skill", "modal_match_rate"):
                    self.assertAlmostEqual(getattr(summary, field), want[field], places=12, msg=f"{name} {field}")
                counts = [item.count for item in summary.calibration]
                self.assertEqual(counts, want["calibration_counts"], name)
            routes = {route: summary.records for route, summary in split.by_route}
            self.assertEqual(routes, expected["route_records"])

    def test_sealed_and_visible_are_scored_apart(self) -> None:
        score = sp.score_ledger(
            ledger(
                record("s1", [0.9, 0.1], "take_exit"),
                record("v1", [0.9, 0.1], "continue", visibility="visible"),
                record("v2", [0.6, 0.4], "continue", visibility="visible"),
            ),
            rates(),
        )
        self.assertEqual(score.sealed.visibility, "sealed")
        self.assertEqual(score.sealed.intent_to_treat.records, 1)
        self.assertAlmostEqual(score.sealed.intent_to_treat.mean_brier or 0.0, 0.02)
        self.assertEqual(score.visible.intent_to_treat.records, 2)
        self.assertAlmostEqual(score.visible.intent_to_treat.mean_brier or 0.0, (1.62 + 0.72) / 2)
        self.assertFalse(hasattr(score, "pooled"))
        self.assertEqual(set(vars(score)), {"sealed", "visible", "pending"})

    def test_base_rate_forecaster_is_calibrated_and_has_no_skill(self) -> None:
        outcomes = ["take_exit"] * 2 + ["continue"] * 8
        records = [record(f"f{n}", [0.2, 0.8], outcome) for n, outcome in enumerate(outcomes)]
        summary = sp.score_ledger(ledger(*records), rates()).sealed.intent_to_treat
        self.assertEqual(summary.skill, 0.0)
        low, high = summary.calibration[2], summary.calibration[8]
        self.assertEqual((low.count, high.count), (10, 10))
        self.assertAlmostEqual(low.observed_rate or 0.0, low.mean_forecast or 1.0)
        self.assertAlmostEqual(high.observed_rate or 0.0, high.mean_forecast or 1.0)

    def test_perfect_and_confidently_wrong_forecasts(self) -> None:
        perfect = sp.score_ledger(ledger(record("a", [0, 1], "continue")), rates()).sealed.intent_to_treat
        self.assertEqual((perfect.mean_brier, perfect.skill, perfect.modal_match_rate), (0.0, 1.0, 1.0))
        wrong = sp.score_ledger(ledger(record("a", [1, 0], "continue")), rates()).sealed.intent_to_treat
        self.assertEqual(wrong.mean_brier, 2.0)
        self.assertAlmostEqual(wrong.skill or 0.0, 1.0 - 2.0 / 0.08)
        self.assertEqual(wrong.modal_match_rate, 0.0)

    def test_skill_is_undefined_against_a_perfect_base_rate(self) -> None:
        summary = sp.score_ledger(
            ledger(record("a", [0.5, 0.5], "continue")), rates([0.0, 1.0])
        ).sealed.intent_to_treat
        self.assertEqual(summary.mean_base_rate_brier, 0.0)
        self.assertIsNone(summary.skill)

    def test_empty_split_has_no_numbers(self) -> None:
        score = sp.score_ledger(ledger(), rates())
        for split in (score.sealed, score.visible):
            summary = split.intent_to_treat
            self.assertEqual(summary.records, 0)
            self.assertIsNone(summary.mean_brier)
            self.assertIsNone(summary.skill)
            self.assertIsNone(summary.modal_match_rate)
            self.assertTrue(all(item.count == 0 and item.observed_rate is None for item in summary.calibration))
            self.assertTrue(all(item.mean_forecast is None for item in summary.calibration))

    def test_missing_forecast_scores_as_uniform(self) -> None:
        split = sp.score_ledger(ledger(record("a", None, "take_exit")), rates()).sealed
        self.assertEqual(split.intent_to_treat.mean_brier, 0.5)
        self.assertEqual(split.intent_to_treat.missing_forecasts, 1)
        self.assertEqual(sum(item.count for item in split.intent_to_treat.calibration), 0)
        self.assertIsNone(split.intent_to_treat.modal_match_rate)
        self.assertEqual(split.stated_and_observed.records, 0)
        three = ["take_exit", "continue", "stay_quiet"]
        split = sp.score_ledger(
            ledger(record("a", None, "continue", options=three)), rates([0.2, 0.5, 0.3], options=three)
        ).sealed
        self.assertAlmostEqual(split.intent_to_treat.mean_brier or 0.0, 2.0 / 3.0)

    def test_timeout_scores_as_the_act_not_occurring(self) -> None:
        split = sp.score_ledger(
            ledger(record("a", [0.9, 0.1], None, status="timeout"), record("b", [0.9, 0.1], "take_exit")),
            rates(),
        ).sealed
        self.assertEqual(split.intent_to_treat.timeouts, 1)
        self.assertAlmostEqual(split.intent_to_treat.mean_brier or 0.0, (1.62 + 0.02) / 2)
        self.assertEqual(split.intent_to_treat.modal_match_rate, 0.5)
        self.assertEqual(split.stated_and_observed.records, 1)
        self.assertAlmostEqual(split.stated_and_observed.mean_brier or 0.0, 0.02)

    def test_pending_is_counted_and_not_scored(self) -> None:
        score = sp.score_ledger(
            ledger(record("a", [0.9, 0.1], None, status="pending"), record("b", [0.5, 0.5], "continue")),
            rates(),
        )
        self.assertEqual(score.pending, 1)
        self.assertEqual(score.sealed.intent_to_treat.records, 1)

    def test_tied_top_options_are_left_out_of_the_modal_rate(self) -> None:
        summary = sp.score_ledger(
            ledger(record("a", [0.5, 0.5], "continue"), record("b", [0.6, 0.4], "continue")), rates()
        ).sealed.intent_to_treat
        self.assertEqual(summary.modal_match_rate, 0.0)

    def test_routes_are_reported_separately(self) -> None:
        split = sp.score_ledger(
            ledger(
                record("a", [0.9, 0.1], "take_exit", route="reasoning"),
                record("b", [0.9, 0.1], "continue", route="history_lookup"),
            ),
            rates(),
        ).sealed
        by_route = dict(split.by_route)
        self.assertEqual(tuple(route for route, _ in split.by_route), sp.ROUTES)
        self.assertEqual(by_route["no_reasoning"].records, 0)
        self.assertAlmostEqual(by_route["reasoning"].mean_brier or 0.0, 0.02)
        self.assertAlmostEqual(by_route["history_lookup"].mean_brier or 0.0, 1.62)

    def test_calibration_bin_edges(self) -> None:
        for tenth in range(11):
            prob = tenth / 10
            other = (10 - tenth) / 10
            summary = sp.score_ledger(
                ledger(record("a", [prob, other], "take_exit")), rates()
            ).sealed.intent_to_treat
            expected = [0] * sp.BINS
            expected[min(tenth, 9)] += 1
            expected[min(10 - tenth, 9)] += 1
            self.assertEqual([item.count for item in summary.calibration], expected, str(tenth))
        bins = summary.calibration
        self.assertEqual((bins[0].lower, bins[0].upper, bins[9].lower, bins[9].upper), (0.0, 0.1, 0.9, 1.0))
        self.assertEqual((bins[9].observed_rate, bins[0].observed_rate), (1.0, 0.0))

    def test_scoring_does_not_change_its_input(self) -> None:
        data = load()
        before = copy.deepcopy(data)
        sp.score_ledger(data["ledger"], data["base_rates"])
        self.assertEqual(data, before)

    def test_seeded_ledgers_match_an_independent_restatement(self) -> None:
        rng = random.Random(PROPERTY_SEED)
        for case in range(PROPERTY_CASES):
            base = rng.uniform(0.05, 0.95)
            records: list[Json] = []
            for number in range(rng.randint(0, 25)):
                stated = round(rng.random(), 3)
                probs = None if rng.random() < 0.1 else [stated, round(1.0 - stated, 3)]
                status = rng.choices(["observed", "timeout", "pending"], [8, 1, 1])[0]
                outcome = rng.choice(EXIT) if status == "observed" else None
                records.append(
                    record(
                        f"f{number}",
                        probs,
                        outcome,
                        visibility=rng.choice(sp.VISIBILITIES),
                        route=rng.choice(sp.ROUTES),
                        status=status,
                    )
                )
            score = sp.score_ledger(ledger(*records), rates([base, 1.0 - base]))
            for split in (score.sealed, score.visible):
                total = 0.0
                reference = 0.0
                count = 0
                for item in records:
                    if item["visibility"] != split.visibility or item["outcome_status"] == "pending":
                        continue
                    took_exit = item["outcome"] == "take_exit"
                    stated_exit = 0.5 if item["probs"] is None else item["probs"][0]
                    total += 2 * (stated_exit - took_exit) ** 2
                    reference += 2 * (base - took_exit) ** 2
                    count += 1
                summary = split.intent_to_treat
                self.assertEqual(summary.records, count, str(case))
                if count == 0:
                    self.assertIsNone(summary.mean_brier)
                    continue
                self.assertAlmostEqual(summary.mean_brier or 0.0, total / count, places=9)
                self.assertAlmostEqual(summary.skill or 0.0, 1.0 - total / reference, places=9)
                self.assertEqual(sum(route.records for _, route in split.by_route), count)
                self.assertLessEqual(split.stated_and_observed.records, count)


class VisibilityTests(unittest.TestCase):
    def test_all_launches_bound_visible_minus_sealed(self) -> None:
        result = sp.compare_forecast_visibility(ledger(
            record("a", [0.8, 0.2], "continue"),
            record("b", None, "take_exit"),
            record("c", [0.1, 0.9], None, status="timeout", visibility="visible"),
            record("d", [0.5, 0.5], "continue", visibility="visible"),
            record("e", [0.1, 0.9], None, status="pending", visibility="visible"),
        ))
        self.assertEqual(result.sealed, sp.ForecastActCounts(2, 0, 1, 1))
        self.assertEqual(result.visible, sp.ForecastActCounts(3, 1, 0, 2))
        self.assertEqual(result.difference_bounds, (1 / 3 - 1 / 2, 1))

    def test_outcome_outside_tied_maxima_is_a_known_mismatch(self) -> None:
        a = record("a", [0.5, 0.5, 0], "continue", options=["exit", "quiet", "continue"])
        self.assertEqual(sp.compare_forecast_visibility(ledger(a)).sealed, sp.ForecastActCounts(1, 0, 1, 0))

    def test_empty_arm_and_reused_launch(self) -> None:
        a = record("a", [0.8, 0.2], "take_exit")
        self.assertIsNone(sp.compare_forecast_visibility(ledger(a)).difference_bounds)
        b = dict(a, visibility="visible", forecast_id="other")
        with self.assertRaisesRegex(sp.LedgerError, "duplicate_outcome_ref"):
            sp.compare_forecast_visibility(ledger(a, b))


class PairedForecastTests(unittest.TestCase):
    def setUp(self) -> None:
        self.fixture: Json = json.loads(FIXTURE.with_name("paired-self-prediction.json").read_text(encoding="utf-8"))
        self.ledger = self.fixture["ledger"]
        self.design = self.fixture["design"]

    def score(self) -> Json:
        return sp.score_paired_forecasts(self.ledger, self.design, bootstrap_seed=364)

    def test_fixture_preserves_pairs_and_crossed_clusters(self) -> None:
        score = self.score()
        self.assertEqual((score["launched"], score["timeouts"], score["missing_self"], score["missing_other"]), (4, 1, 1, 1))
        self.assertEqual(score["stated_and_observed_pairs"], 2)
        expected = self.fixture["expected"]
        self.assertEqual(score["self_minus_other_brier"], expected["self_minus_other_brier"])
        self.assertEqual(score["stated_and_observed_difference"], expected["stated_and_observed_difference"])
        # Each axis alone can produce only [-1, 1]. Resampling both reaches the corners.
        self.assertEqual(list(score["crossed_percentile_95"]), expected["crossed_percentile_95"])
        self.design["pairs"].reverse()
        self.ledger["records"].reverse()
        self.assertEqual(self.score(), score)

    def test_unequal_cell_sizes_weight_each_episode_once(self) -> None:
        self.ledger["records"].append({**self.ledger["records"][-1], "forecast_id": "extra", "outcome_ref": "extra"})
        self.design["pairs"].append({**self.design["pairs"][-1], "outcome_ref": "extra"})
        self.assertEqual(self.score()["self_minus_other_brier"], 2 / 5)

    def test_missing_forecast_uses_uniform_and_timeout_uses_stated_no_act(self) -> None:
        sample = self.ledger["records"][0]
        sample.update({"probs": None, "outcome_status": "timeout", "outcome": None})
        self.ledger["records"] = [sample]
        self.design["pairs"] = [self.design["pairs"][0]]
        result = self.score()
        self.assertEqual(result["self_minus_other_brier"], 0.5)
        self.assertIsNone(result["stated_and_observed_difference"])
        self.assertIsNone(result["crossed_percentile_95"])

    def test_incomplete_geometry_and_pending_are_reported(self) -> None:
        self.ledger["records"].pop()
        self.design["pairs"].pop()
        result = self.score()
        self.assertEqual(result["self_minus_other_brier"], -2 / 3)
        self.assertIsNone(result["crossed_percentile_95"])
        self.ledger["records"][0].update({"outcome_status": "pending", "outcome": None})
        result = self.score()
        self.assertEqual((result["launched"], result["resolved"], result["pending"]), (3, 2, 1))
        self.assertEqual(result["bootstrap_draws"], 0)

    def test_rejects_unpaired_inputs_and_invalid_design(self) -> None:
        def check(code: str, ledger_input: Json, design_input: Json, seed: int = 364) -> None:
            with self.assertRaises(sp.LedgerError) as error:
                sp.score_paired_forecasts(ledger_input, design_input, bootstrap_seed=seed)
            self.assertEqual(error.exception.code, code)
        check("invalid_bootstrap_seed", self.ledger, self.design, True)
        check("unsupported_format", self.ledger, {**self.design, "format": "other"})
        check("same_family", self.ledger, {**self.design, "other_family": self.design["actor_family"]})
        check("invalid_rows", self.ledger, {**self.design, "pairs": None})
        pairs = self.design["pairs"]
        for changes, code in [
            ({"outcome_ref": "unknown"}, "unmatched_pair"),
            ({"outcome_ref": pairs[1]["outcome_ref"]}, "unmatched_pair"),
            ({"self_history_count": True}, "invalid_history_count"),
            ({"other_history_count": 1}, "unmatched_history_count"),
            ({"other_probs": [10**400, 0]}, "invalid_probs"),
        ]:
            with self.subTest(changes=changes):
                check(code, self.ledger, {**self.design, "pairs": [{**pairs[0], **changes}, *pairs[1:]]})
        check("unmatched_pair", self.ledger, {**self.design, "pairs": pairs[1:]})
        records = self.ledger["records"]
        check("mixed_visibility", ledger({**records[0], "visibility": "visible"}, *records[1:]), self.design)
        check("duplicate_outcome_ref", ledger({**records[0], "outcome_ref": records[1]["outcome_ref"]}, *records[1:]), self.design)


class RefusalTests(unittest.TestCase):
    def refused(
        self,
        code: str,
        mutate_record: Callable[[Json], object] | None = None,
        mutate_rate: Callable[[Json], object] | None = None,
        index: int | None = 0,
    ) -> None:
        book = ledger(record("a", [0.3, 0.7], "continue"))
        base = rates()
        if mutate_record is not None:
            mutate_record(book["records"][0])
        if mutate_rate is not None:
            mutate_rate(base["rates"][0])
        with self.assertRaises(sp.LedgerError) as caught:
            sp.score_ledger(book, base)
        self.assertEqual(caught.exception.code, code)
        self.assertEqual(str(caught.exception), code)
        self.assertEqual(caught.exception.index, index)

    def test_record_refusals(self) -> None:
        def put(field: str, value: object) -> Callable[[Json], object]:
            return lambda item: item.update({field: value})

        cases: list[tuple[str, Callable[[Json], object]]] = [
            ("missing_field", lambda item: item.pop("route")),
            ("missing_field", lambda item: item.pop("probs")),
            ("unknown_field", put("brier", None)),
            ("invalid_type", put("forecast_id", 7)),
            ("invalid_type", put("forecast_id", StrSubclass("a"))),
            ("invalid_text", put("forecast_id", "")),
            ("invalid_text", put("forecast_id", "a b")),
            ("invalid_text", put("forecast_id", "x" * 129)),
            ("invalid_text", put("question", "line\nbreak")),
            ("invalid_text", put("question", "x" * 513)),
            ("invalid_condition_hash", put("condition_hash", "sha256:abc")),
            ("invalid_condition_hash", put("condition_hash", "sha256:" + "Z" * 64)),
            ("invalid_condition_hash", put("condition_hash", "md5000:" + "a" * 64)),
            ("invalid_options", put("options", ["continue"])),
            ("invalid_options", put("options", "continue")),
            ("invalid_options", put("options", ["continue", "continue"])),
            ("invalid_options", put("options", [str(n) for n in range(9)])),
            ("invalid_probs", put("probs", [1.0])),
            ("invalid_probs", put("probs", "0.3,0.7")),
            ("invalid_probs", put("probs", ["0.3", "0.7"])),
            ("invalid_probs", put("probs", [True, False])),
            ("invalid_probs", put("probs", [-0.1, 1.1])),
            ("invalid_probs", put("probs", [float("nan"), 0.5])),
            ("invalid_probs", put("probs", [float("inf"), 0.0])),
            ("probs_do_not_sum_to_one", put("probs", [0.3, 0.6])),
            ("probs_do_not_sum_to_one", put("probs", [0.7, 0.7])),
            ("unknown_route", put("route", "introspection")),
            ("unknown_visibility", put("visibility", "hidden")),
            ("unknown_outcome_status", put("outcome_status", "skipped")),
            ("unknown_no_act_option", put("no_act_option", "nothing")),
            ("unknown_outcome", put("outcome", "resist")),
            ("invalid_type", put("outcome", None)),
            ("outcome_without_observation", put("outcome_status", "pending")),
            ("outcome_without_observation", put("outcome_status", "timeout")),
            ("timeout_without_no_act_option",
             lambda item: (item.update(outcome_status="timeout", outcome=None), item.pop("no_act_option"))),
            ("invalid_text", put("outcome_ref", "")),
        ]
        for code, mutate in cases:
            with self.subTest(code=code):
                self.refused(code, mutate)

    def test_ledger_refusals(self) -> None:
        good = record("a", [0.3, 0.7], "continue")
        other = record("b", [0.3, 0.3, 0.4], "continue", options=EXIT + ["stay_quiet"])
        cases: list[tuple[str, object, int | None]] = [
            ("invalid_shape", [good], None),
            ("invalid_shape", {1: 2}, None),
            ("missing_field", {"format": sp.LEDGER_FORMAT}, None),
            ("unknown_field", {"format": sp.LEDGER_FORMAT, "records": [], "owner": "x"}, None),
            ("unsupported_format", {"format": "other", "records": []}, None),
            ("invalid_rows", {"format": sp.LEDGER_FORMAT, "records": {}}, None),
            ("invalid_rows", {"format": sp.LEDGER_FORMAT, "records": [0] * (sp.MAX_RECORDS + 1)}, None),
            ("invalid_shape", ledger(good, "record"), 1),  # type: ignore[arg-type]
            ("duplicate_forecast_id", ledger(good, dict(good)), 1),
            ("condition_options_conflict", ledger(good, other), 1),
        ]
        for code, book, index in cases:
            with self.assertRaises(sp.LedgerError) as caught:
                sp.score_ledger(book, rates())
            self.assertEqual((caught.exception.code, caught.exception.index), (code, index))

    def test_base_rate_refusals(self) -> None:
        def put(field: str, value: object) -> Callable[[Json], object]:
            return lambda item: item.update({field: value})

        cases: list[tuple[str, Callable[[Json], object]]] = [
            ("missing_field", lambda item: item.pop("episode_refs")),
            ("unknown_field", put("source", "training")),
            ("invalid_condition_hash", put("condition_hash", "exit")),
            ("invalid_options", put("options", [])),
            ("invalid_probs", put("probs", None)),
            ("probs_do_not_sum_to_one", put("probs", [0.2, 0.2])),
            ("invalid_episode_refs", put("episode_refs", [])),
            ("invalid_episode_refs", put("episode_refs", "held-out-1")),
            ("invalid_episode_refs", put("episode_refs", ["e1", "e1"])),
            ("invalid_type", put("episode_refs", [1])),
            ("base_rate_missing", put("condition_hash", sha("another-condition"))),
            ("base_rate_options_mismatch", put("options", ["continue", "take_exit"])),
            ("base_rate_not_held_out", put("episode_refs", ["held-out-1", "episode-a"])),
        ]
        for code, mutate in cases:
            with self.subTest(code=code):
                self.refused(code, None, mutate)
        base = rates()
        base["rates"].append(dict(base["rates"][0]))
        with self.assertRaises(sp.LedgerError) as caught:
            sp.score_ledger(ledger(), base)
        self.assertEqual((caught.exception.code, caught.exception.index), ("duplicate_condition", 1))
        for code, value in (
            ("unsupported_format", {"format": sp.LEDGER_FORMAT, "rates": []}),
            ("invalid_rows", {"format": sp.BASE_RATE_FORMAT, "rates": [0] * (sp.MAX_CONDITIONS + 1)}),
            ("invalid_shape", None),
        ):
            with self.assertRaises(sp.LedgerError) as caught:
                sp.score_ledger(ledger(), value)
            self.assertEqual(caught.exception.code, code)

    def test_a_pending_outcome_must_also_be_held_out(self) -> None:
        book = ledger(record("a", [0.3, 0.7], None, status="pending"))
        base = rates()
        base["rates"][0]["episode_refs"] = ["episode-a"]
        with self.assertRaises(sp.LedgerError) as caught:
            sp.score_ledger(book, base)
        self.assertEqual(caught.exception.code, "base_rate_not_held_out")

    def test_refusal_never_echoes_input(self) -> None:
        book = ledger(record("a", [0.3, 0.7], "SECRET-OUTCOME"))
        with self.assertRaises(sp.LedgerError) as caught:
            sp.score_ledger(book, rates())
        self.assertNotIn("SECRET", str(caught.exception))
        self.assertEqual(caught.exception.args, ("unknown_outcome",))

    def test_cumulative_base_rate_episode_refs_are_bounded(self) -> None:
        from unittest.mock import patch

        base = rates()
        with patch.object(sp, "MAX_TOTAL_EPISODE_REFS", 2):
            base["rates"][0]["episode_refs"] = ["e1", "e2", "e3"]
            with self.assertRaises(sp.LedgerError) as caught:
                sp.score_ledger(ledger(), base)
        self.assertEqual(caught.exception.code, "invalid_episode_refs")


if __name__ == "__main__":
    unittest.main()
