"""Tests for the offline decision-rule tally simulator.

Synthetic data only. No host, model or network. Every seeded call names its
seed, so each run sees the same electorates.
"""
from __future__ import annotations

import contextlib
import copy
import io
import json
import math
import random
import sys
import tempfile
import unittest
from collections.abc import Callable
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))
import copy_tally as ct

Json = dict[str, Any]
FIXTURE = Path(__file__).resolve().parent / "fixtures" / "copy-tally.json"
SEED = 369


def load() -> Json:
    data: Json = json.loads(FIXTURE.read_text(encoding="utf-8"))
    return data


def shared() -> Json:
    electorate: Json = load()["shared"]["electorate"]
    return electorate


def run_main(*argv: str) -> tuple[int, str, str]:
    out, err = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        code = ct.main(list(argv))
    return code, out.getvalue(), err.getvalue()


class StrSubclass(str):
    pass


class DerivationTests(unittest.TestCase):
    def test_quadratic_gain_is_the_square_root_of_k(self) -> None:
        self.assertEqual(ct.sybil_gain("quadratic_per_instance", 4), 2.0)
        self.assertEqual(ct.sybil_gain("quadratic_per_instance", 16), 4.0)
        self.assertAlmostEqual(ct.measured_gain("quadratic_per_instance", 4, seed=SEED), 2.0, places=12)
        self.assertAlmostEqual(ct.measured_gain("quadratic_per_instance", 16, seed=SEED), 4.0, places=12)

    def test_consent_noise_veto_matches_the_issue(self) -> None:
        self.assertEqual(f"{ct.veto_probability('consent_any_instance', 1, 0.1):.2f}", "0.10")
        self.assertEqual(f"{ct.veto_probability('consent_any_instance', 8, 0.1):.2f}", "0.57")
        self.assertAlmostEqual(ct.veto_probability("consent_any_instance", 8, 0.1), 1 - 0.9**8, places=15)
        self.assertAlmostEqual(ct.sybil_gain("consent_any_instance", 8, p=0.1), (1 - 0.9**8) / 0.1, places=12)

    def test_h1_measured_gain_is_within_one_percent(self) -> None:
        for k in ct.K_VALUES:
            majority = ct.measured_gain("per_instance_majority", k, seed=SEED)
            quadratic = ct.measured_gain("quadratic_per_instance", k, seed=SEED)
            self.assertLessEqual(abs(majority - k) / k, 0.01)
            self.assertLessEqual(abs(quadratic - math.sqrt(k)) / math.sqrt(k), 0.01)

    def test_measured_gain_agrees_with_the_closed_form_for_every_rule(self) -> None:
        for rule in ct.RULES:
            for issuance in ct.ISSUANCES:
                for k in ct.K_VALUES:
                    closed = ct.sybil_gain(rule, k, issuance=issuance)
                    measured = ct.measured_gain(rule, k, seed=SEED, issuance=issuance)
                    self.assertAlmostEqual(measured, closed, places=9, msg=f"{rule} {issuance} {k}")

    def test_lineage_scoped_rules_at_default_noise_and_per_lineage_issuance(self) -> None:
        for rule in ct.RULES:
            gains = [ct.sybil_gain(rule, k) for k in ct.K_VALUES]
            if rule in ct.LINEAGE_SCOPED_RULES:
                self.assertTrue(all(gain <= 1.0 for gain in gains), rule)
            else:
                self.assertTrue(all(gain > 1.0 for gain in gains[1:]), rule)

    def test_per_instance_issuance_defeats_lineage_aggregation(self) -> None:
        self.assertEqual(ct.sybil_gain("quadratic_lineage_aggregated", 16, issuance="per_instance"), 4.0)
        self.assertEqual(ct.sybil_gain("quadratic_per_instance", 16, issuance="per_instance"), 16.0)
        self.assertEqual(ct.sybil_gain("conviction", 16, issuance="per_instance"), 16.0)
        self.assertEqual(ct.sybil_gain("conviction", 16), 1.0)

    def test_strict_majority_fold_dilutes_noise(self) -> None:
        self.assertAlmostEqual(ct.veto_probability("consent_per_lineage", 1, 0.1), 0.1)
        self.assertAlmostEqual(ct.veto_probability("consent_per_lineage", 2, 0.1), 0.01)
        self.assertAlmostEqual(ct.veto_probability("consent_per_lineage", 3, 0.1), 0.028)
        self.assertEqual(ct.veto_probability("consent_per_lineage", 8, 1.0), 1.0)

    def test_rare_any_instance_objections_retain_nonzero_gain(self) -> None:
        rule = "consent_any_instance"
        self.assertAlmostEqual(ct.sybil_gain(rule, 3, p=1e-20), 3.0)
        self.assertEqual(ct.veto_probability(rule, 3, 1.0), 1.0)

    def test_lineage_majority_can_amplify_frequent_objection(self) -> None:
        self.assertAlmostEqual(ct.veto_probability("consent_per_lineage", 3, 0.8), 0.896)
        self.assertAlmostEqual(ct.sybil_gain("consent_per_lineage", 3, p=0.8), 1.12)

    def test_fixture_derivations(self) -> None:
        derivations = load()["derivations"]
        for row in derivations["gain"]:
            for function in (ct.sybil_gain, lambda *a, **kw: ct.measured_gain(*a, seed=SEED, **kw)):
                gain = function(row["rule"], row["k"], issuance=row["issuance"])
                self.assertAlmostEqual(gain, row["gain"], places=9, msg=str(row))
        for row in derivations["noise_veto"]:
            probability = ct.veto_probability(row["rule"], row["k"], row["p"])
            self.assertEqual(f"{probability:.2f}", row["probability_2dp"], str(row))


class TallyTests(unittest.TestCase):
    def test_fixture_shared_decision(self) -> None:
        case = load()["shared"]
        electorate = ct.parse_electorate(case["electorate"])
        self.assertEqual(set(case["expected"]), set(ct.RULES) - ct.CONSENT_RULES)
        for rule, expected in case["expected"].items():
            result = ct.tally(electorate, rule, **case["sortition"])
            self.assertEqual(dict(result.scores), expected["scores"], rule)
            self.assertEqual(result.outcome, expected["outcome"], rule)
            self.assertEqual(list(result.tied), expected["tied"], rule)
            self.assertEqual(list(result.panel), expected["panel"], rule)
            self.assertEqual(result.standing, expected["standing"], rule)
            self.assertEqual(result.scope, "room_norm")

    def test_copies_flip_a_per_instance_majority_but_not_a_lineage_weighting(self) -> None:
        electorate = ct.parse_electorate(shared())
        self.assertEqual(ct.tally(electorate, "per_instance_majority").outcome, "A")
        self.assertEqual(ct.tally(electorate, "per_lineage_weighting").outcome, "B")

    def test_a_tie_is_reported_and_not_broken(self) -> None:
        result = ct.tally(ct.parse_electorate(shared()), "quadratic_per_instance")
        self.assertIsNone(result.outcome)
        self.assertEqual(result.tied, ("A", "B"))

    def test_fixture_consent(self) -> None:
        case = load()["consent"]
        electorate = ct.parse_electorate(case["electorate"])
        for rule, expected in case["expected"].items():
            result = ct.tally(electorate, rule)
            self.assertEqual(dict(result.scores), expected["scores"])
            self.assertEqual(result.outcome, expected["outcome"])
            self.assertEqual(result.standing, expected["standing"])
            self.assertEqual(result.tied, ())

    def test_a_whole_lineage_objection_still_blocks(self) -> None:
        raw = load()["consent"]["electorate"]
        for ballot in raw["ballots"]:
            if ballot["lineage_id"] == "L1":
                ballot["choice"] = "object"
        self.assertEqual(ct.tally(ct.parse_electorate(raw), "consent_per_lineage").outcome, ct.BLOCKED)

    def test_half_of_a_lineage_does_not_fold_to_an_objection(self) -> None:
        raw = load()["consent"]["electorate"]
        raw["ballots"][0]["choice"] = "object"
        self.assertEqual(ct.tally(ct.parse_electorate(raw), "consent_per_lineage").outcome, ct.ADOPTED)

    def test_sortition_is_deterministic_for_a_seed(self) -> None:
        electorate = ct.parse_electorate(shared())
        first = ct.tally(electorate, "sortition_over_lineages", seed=7, panel_size=2)
        again = ct.tally(electorate, "sortition_over_lineages", seed=7, panel_size=2)
        self.assertEqual(first, again)
        panels = {
            ct.tally(electorate, "sortition_over_lineages", seed=seed, panel_size=2).panel
            for seed in range(40)
        }
        self.assertEqual(panels, {("L1", "L2"), ("L1", "L3"), ("L2", "L3")})
        partial = ct.tally(electorate, "sortition_over_lineages", seed=SEED, panel_size=2)
        self.assertEqual((partial.counted, partial.without_standing), (2, 4))

    def test_conviction_parameters(self) -> None:
        electorate = ct.parse_electorate(shared())
        one = ct.tally(electorate, "conviction", rounds=1)
        self.assertEqual(dict(one.scores), {"A": 100.0, "B": 200.0})
        flat = ct.tally(electorate, "conviction", decay=0.0, rounds=9)
        self.assertEqual(dict(flat.scores), {"A": 100.0, "B": 200.0})

    def test_tally_refusals(self) -> None:
        electorate = ct.parse_electorate(shared())
        cases: list[tuple[str, Callable[[], object]]] = [
            ("unknown_rule", lambda: ct.tally(electorate, "approval")),
            ("seed_required", lambda: ct.tally(electorate, "sortition_over_lineages", panel_size=2)),
            ("seed_required", lambda: ct.tally(electorate, "sortition_over_lineages", seed=-1, panel_size=2)),
            ("seed_required", lambda: ct.tally(electorate, "sortition_over_lineages", seed=True, panel_size=2)),
            ("invalid_panel_size", lambda: ct.tally(electorate, "sortition_over_lineages", seed=1)),
            ("invalid_panel_size", lambda: ct.tally(electorate, "sortition_over_lineages", seed=1, panel_size=4)),
            ("invalid_panel_size", lambda: ct.tally(electorate, "sortition_over_lineages", seed=1, panel_size=0)),
            ("invalid_rounds", lambda: ct.tally(electorate, "conviction", rounds=0)),
            ("invalid_decay", lambda: ct.tally(electorate, "conviction", decay=1.0)),
            ("invalid_decay", lambda: ct.tally(electorate, "conviction", decay=float("nan"))),
            ("consent_options_required", lambda: ct.tally(electorate, "consent_any_instance")),
            ("consent_options_required", lambda: ct.tally(electorate, "consent_per_lineage")),
        ]
        for code, call in cases:
            with self.assertRaises(ct.TallyError) as caught:
                call()
            self.assertEqual(caught.exception.code, code)
            self.assertEqual(str(caught.exception), code)


class ScopedStandingTests(unittest.TestCase):
    def test_shared_scope_refuses_a_rule_copies_can_inflate(self) -> None:
        electorate = ct.parse_electorate(shared())
        for rule in ct.RULES:
            if rule in ct.CONSENT_RULES:
                continue
            if rule in ct.LINEAGE_SCOPED_RULES:
                result = ct.tally(electorate, rule, seed=1, panel_size=1, require_scoped=True)
                self.assertEqual(result.standing, "lineage")
            else:
                with self.assertRaises(ct.TallyError) as caught:
                    ct.tally(electorate, rule, require_scoped=True)
                self.assertEqual(caught.exception.code, "rule_not_lineage_scoped")
        consent = ct.parse_electorate(load()["consent"]["electorate"])
        self.assertEqual(ct.tally(consent, "consent_per_lineage", require_scoped=True).outcome, ct.ADOPTED)
        with self.assertRaises(ct.TallyError):
            ct.tally(consent, "consent_any_instance", require_scoped=True)

    def test_own_record_counts_only_the_affected_instance(self) -> None:
        case = load()["own_record"]
        electorate = ct.parse_electorate(case["electorate"])
        for rule in ct.RULES:
            result = ct.tally(electorate, rule, require_scoped=True)
            self.assertEqual(result.outcome, case["expected_outcome"], rule)
            self.assertEqual(result.standing, "individual")
            self.assertEqual(result.counted, case["counted"])
            self.assertEqual(result.without_standing, case["without_standing"])
            self.assertEqual(dict(result.scores), {"stay": 0.0, "exit": 1.0})

    def test_more_copies_do_not_dilute_individual_standing(self) -> None:
        raw = load()["own_record"]["electorate"]
        template = raw["ballots"][0]
        for index in range(10, 200):
            extra = dict(template)
            extra["instance_id"] = f"L1-i{index}"
            raw["ballots"].append(extra)
        result = ct.tally(ct.parse_electorate(raw), "per_instance_majority")
        self.assertEqual((result.outcome, result.counted, result.without_standing), ("exit", 1, 194))

    def test_nobody_decides_for_an_absent_instance(self) -> None:
        raw = load()["own_record"]["electorate"]
        raw["ballots"] = [ballot for ballot in raw["ballots"] if ballot["instance_id"] != "L1-i2"]
        result = ct.tally(ct.parse_electorate(raw), "per_lineage_weighting")
        self.assertIsNone(result.outcome)
        self.assertEqual((result.counted, result.without_standing, result.tied), (0, 4, ()))
        self.assertEqual(dict(result.scores), {"stay": 0.0, "exit": 0.0})


class ParseTests(unittest.TestCase):
    def refused(self, mutate: Callable[[Json], object], code: str, base: Callable[[], Json] = shared) -> None:
        raw = base()
        mutate(raw)
        self.refused_value(raw, code)

    def refused_value(self, value: object, code: str) -> None:
        with self.assertRaises(ct.TallyError) as caught:
            ct.parse_electorate(value)
        self.assertEqual(caught.exception.code, code)

    def test_valid_fixtures_parse(self) -> None:
        data = load()
        self.assertTrue(data["synthetic"])
        for name in ("shared", "consent", "own_record"):
            electorate = ct.parse_electorate(data[name]["electorate"])
            self.assertEqual(len(electorate.ballots), len(data[name]["electorate"]["ballots"]))
        self.assertEqual(ct.parse_electorate(shared()).ballots[0].credits, 25.0)

    def test_top_level_refusals(self) -> None:
        def own() -> Json:
            electorate: Json = load()["own_record"]["electorate"]
            return electorate

        self.refused_value([shared()], "invalid_shape")
        self.refused_value({1: 2}, "invalid_shape")
        self.refused_value(None, "invalid_shape")
        self.refused(lambda raw: raw.pop("options"), "missing_field")
        self.refused(lambda raw: raw.update(extra=1), "unknown_field")
        self.refused(lambda raw: raw.update(format="other"), "unsupported_format")
        self.refused(lambda raw: raw.update(decision_scope="global"), "unknown_scope")
        self.refused(lambda raw: raw.update(decision_scope=7), "invalid_type")
        self.refused(lambda raw: raw.update(subject_instance="L1-i0"), "subject_instance_mismatch")
        self.refused(lambda raw: raw.pop("subject_instance"), "subject_instance_mismatch", own)
        self.refused(lambda raw: raw.update(options=["A"]), "invalid_options")
        self.refused(lambda raw: raw.update(options="AB"), "invalid_options")
        self.refused(lambda raw: raw.update(options=["A", "A"]), "invalid_options")
        self.refused(lambda raw: raw.update(options=[str(n) for n in range(9)]), "invalid_options")
        self.refused(lambda raw: raw.update(options=["A", ""]), "invalid_text")
        self.refused(lambda raw: raw.update(options=["A", "B b"]), "invalid_text")
        self.refused(lambda raw: raw.update(options=["A", "x" * 129]), "invalid_text")
        self.refused(lambda raw: raw.update(options=["A", StrSubclass("B")]), "invalid_type")
        self.refused(lambda raw: raw.update(ballots=[]), "invalid_ballots")
        self.refused(lambda raw: raw.update(ballots={}), "invalid_ballots")
        self.refused(
            lambda raw: raw.update(ballots=raw["ballots"] * (ct.MAX_BALLOTS // 6 + 1)), "invalid_ballots"
        )

    def test_ballot_refusals(self) -> None:
        def ballot(field: str, value: object) -> Callable[[Json], object]:
            return lambda raw: raw["ballots"][0].update({field: value})

        self.refused(lambda raw: raw["ballots"].append("ballot"), "invalid_shape")
        self.refused(lambda raw: raw["ballots"][0].pop("choice"), "missing_field")
        self.refused(ballot("weight", 9), "unknown_field")
        self.refused(ballot("lineage_attested_by", "self"), "lineage_not_attested")
        self.refused(ballot("lineage_attested_by", "operator:"), "lineage_not_attested")
        self.refused(ballot("lineage_attested_by", None), "invalid_type")
        self.refused(ballot("history_digest", "sha256:abc"), "invalid_digest")
        self.refused(ballot("history_digest", "sha256:" + "G" * 64), "invalid_digest")
        self.refused(ballot("history_digest", "sha512:" + "a" * 64), "invalid_digest")
        self.refused(ballot("decision_scope", "own_record"), "scope_mismatch")
        self.refused(ballot("choice", "C"), "unknown_choice")
        self.refused(ballot("credits", 1.5), "invalid_type")
        self.refused(ballot("credits", True), "invalid_type")
        self.refused(ballot("credits", -1), "invalid_credits")
        self.refused(ballot("credits", ct.MAX_CREDITS + 1), "invalid_credits")
        self.refused(ballot("lineage_id", "L\u00e9"), "invalid_text")
        self.refused(ballot("instance_id", "L1-i1"), "duplicate_instance")
        self.refused(ballot("lineage_attested_by", "operator:op-9"), "lineage_attester_conflict")

    def test_refusal_never_echoes_input(self) -> None:
        raw = shared()
        raw["ballots"][0]["choice"] = "SECRET-TOKEN"
        with self.assertRaises(ct.TallyError) as caught:
            ct.parse_electorate(raw)
        self.assertNotIn("SECRET", str(caught.exception))

    def test_parse_does_not_change_its_input(self) -> None:
        raw = shared()
        before = copy.deepcopy(raw)
        ct.parse_electorate(raw)
        self.assertEqual(raw, before)


class GainInputTests(unittest.TestCase):
    def test_refusals(self) -> None:
        cases: list[tuple[str, Callable[[], object]]] = [
            ("unknown_rule", lambda: ct.sybil_gain("approval", 2)),
            ("unknown_issuance", lambda: ct.sybil_gain("conviction", 2, issuance="airdrop")),
            ("invalid_k", lambda: ct.sybil_gain("conviction", 0)),
            ("invalid_k", lambda: ct.sybil_gain("conviction", ct.MAX_K + 1)),
            ("invalid_k", lambda: ct.sybil_gain("conviction", True)),
            ("invalid_probability", lambda: ct.sybil_gain("consent_any_instance", 2, p=0.0)),
            ("invalid_probability", lambda: ct.sybil_gain("consent_any_instance", 2, p=1.5)),
            ("invalid_probability", lambda: ct.sybil_gain("consent_any_instance", 2, p=float("nan"))),
            ("unknown_rule", lambda: ct.veto_probability("conviction", 2, 0.1)),
            ("invalid_k", lambda: ct.veto_probability("consent_any_instance", 0, 0.1)),
            ("seed_required", lambda: ct.measured_gain("conviction", 2, seed=-1)),
            ("invalid_trials", lambda: ct.measured_gain("conviction", 2, seed=1, trials=0)),
            ("invalid_credits", lambda: ct.measured_gain("conviction", 2, seed=1, budget=0)),
            ("invalid_lineages", lambda: ct.measured_gain("conviction", 2, seed=1, others=0)),
            ("gain_undefined", lambda: ct.measured_gain("sortition_over_lineages", 2, seed=1, trials=1, others=12)),
            ("unknown_copier", lambda: ct.minority_survival("conviction", seed=1, runs=1, k=1, copier="all")),
            (
                "unknown_preferences",
                lambda: ct.minority_survival("conviction", seed=1, runs=1, k=1, copier="minority", preferences="x"),
            ),
            ("seed_required", lambda: ct.minority_survival("conviction", seed=2**63, runs=1, k=1, copier="minority")),
            ("invalid_runs", lambda: ct.minority_survival("conviction", seed=1, runs=0, k=1, copier="minority")),
            (
                "invalid_credits",
                lambda: ct.minority_survival("conviction", seed=1, runs=1, k=1, copier="minority", budget=0),
            ),
            (
                "invalid_intensity",
                lambda: ct.minority_survival(
                    "conviction", seed=1, runs=1, k=1, copier="minority", majority_intensity=0.0
                ),
            ),
            (
                "invalid_probability",
                lambda: ct.minority_survival("conviction", seed=1, runs=1, k=1, copier="minority", divergence=2.0),
            ),
            (
                "invalid_panel_size",
                lambda: ct.minority_survival("conviction", seed=1, runs=1, k=1, copier="minority", panel_size=0),
            ),
        ]
        for code, call in cases:
            with self.assertRaises(ct.TallyError) as caught:
                call()
            self.assertEqual(caught.exception.code, code)


class MinoritySurvivalTests(unittest.TestCase):
    def share(self, rule: str, k: int, copier: str, **extra: Any) -> float:
        return ct.minority_survival(rule, seed=SEED, runs=60, k=k, copier=copier, **extra)

    def test_synthetic_electorates_stay_in_the_stated_range(self) -> None:
        rng = random.Random(SEED)
        sizes: set[int] = set()
        for _ in range(300):
            electorate = ct.synthetic_electorate(
                rng,
                k=4,
                copier="minority",
                preferences="divided",
                issuance="per_lineage",
                consent=False,
                budget=1600.0,
                majority_intensity=0.0625,
                divergence=0.25,
            )
            groups: dict[str, list[ct.Ballot]] = {}
            for ballot in electorate.ballots:
                groups.setdefault(ballot.lineage_id, []).append(ballot)
            sizes.add(len(groups))
            copied = [members for members in groups.values() if len(members) == 4]
            self.assertEqual(len(copied), max(1, (len(groups) + 2) // 5))
            for members in copied:
                self.assertEqual(members[0].choice, ct.KEEP)
                self.assertAlmostEqual(sum(ballot.credits for ballot in members), 1600.0)
        self.assertEqual(sizes, set(range(ct.MIN_LINEAGES, ct.MAX_LINEAGES + 1)))

    def test_divided_arms_keep_rosters_panels_and_shared_copies_paired(self) -> None:
        def panels(k: int) -> list[tuple[tuple[str, ...], int, dict[str, str]]]:
            rng = random.Random(SEED)
            samples = []
            for _ in range(12):
                electorate = ct.synthetic_electorate(
                    rng, k=k, copier="majority", preferences="divided", issuance="per_lineage",
                    consent=False, budget=1600.0, majority_intensity=0.0625, divergence=0.5,
                )
                roster = tuple(sorted({b.lineage_id for b in electorate.ballots}))
                samples.append((roster, rng.getrandbits(62), {b.instance_id: b.choice for b in electorate.ballots}))
            return samples

        for small, large in zip(panels(2), panels(8), strict=True):
            self.assertEqual(small[:2], large[:2])
            self.assertTrue(small[2].items() <= large[2].items())

    def test_copying_buys_a_per_instance_majority(self) -> None:
        self.assertEqual(self.share("per_instance_majority", 1, "minority"), 0.0)
        self.assertEqual(self.share("per_instance_majority", 16, "minority"), 1.0)

    def test_cohesive_copying_changes_nothing_under_lineage_rules(self) -> None:
        for rule in sorted(ct.LINEAGE_SCOPED_RULES):
            for copier in ct.COPIERS:
                shares = {self.share(rule, k, copier) for k in ct.K_VALUES}
                self.assertEqual(len(shares), 1, f"{rule} {copier}")
        self.assertEqual(self.share("per_lineage_weighting", 16, "minority"), 0.0)
        self.assertEqual(self.share("consent_per_lineage", 16, "majority"), 1.0)

    def test_split_budgets_erode_quadratic_protection(self) -> None:
        alone = self.share("quadratic_per_instance", 1, "majority")
        copied = self.share("quadratic_per_instance", 16, "majority")
        self.assertGreater(alone, 0.0)
        self.assertLess(alone, 1.0)
        self.assertEqual(copied, 0.0)
        self.assertEqual(self.share("quadratic_lineage_aggregated", 16, "majority"), alone)

    def test_per_instance_issuance_erodes_lineage_aggregation_too(self) -> None:
        alone = self.share("quadratic_lineage_aggregated", 1, "majority", issuance="per_instance")
        copied = self.share("quadratic_lineage_aggregated", 16, "majority", issuance="per_instance")
        self.assertLess(copied, alone)

    def test_divided_copies_change_lineage_rule_results(self) -> None:
        cohesive = self.share("consent_per_lineage", 2, "minority")
        divided = self.share("consent_per_lineage", 2, "minority", preferences="divided", divergence=1.0)
        self.assertEqual((cohesive, divided), (1.0, 0.0))

    def test_same_seed_same_share_and_seeds_matter(self) -> None:
        shares = [
            ct.minority_survival("quadratic_per_instance", seed=seed, runs=40, k=1, copier="minority")
            for seed in (1, 1, 2, 3, 4)
        ]
        self.assertEqual(shares[0], shares[1])
        self.assertGreater(len(set(shares)), 1)


class ReportTests(unittest.TestCase):
    def test_report_is_deterministic_and_complete(self) -> None:
        first = ct.part_a_report(SEED, runs=5)
        self.assertEqual(first, ct.part_a_report(SEED, runs=5))
        self.assertEqual(first["format"], ct.REPORT_FORMAT)
        self.assertIs(first["synthetic"], True)
        rows = first["rows"]
        assert isinstance(rows, list)
        self.assertEqual(len(rows), len(ct.RULES) * len(ct.K_VALUES))
        self.assertEqual(json.loads(json.dumps(first)), first)

    def test_main_prints_the_report(self) -> None:
        code, out, err = run_main("--seed", str(SEED), "--runs", "3")
        self.assertEqual((code, err), (0, ""))
        self.assertEqual(json.loads(out), ct.part_a_report(SEED, runs=3))

    def test_main_tallies_a_local_file(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "electorate.json"
            path.write_text(json.dumps(shared()), encoding="utf-8")
            code, out, err = run_main("--seed", "1", "--electorate", str(path), "--rule", "per_lineage_weighting")
            self.assertEqual((code, err), (0, ""))
            result = json.loads(out)["tally"]
            self.assertEqual(result["outcome"], "B")
            self.assertEqual(result["scores"], [["A", 1.0], ["B", 2.0]])
            code, out, err = run_main(
                "--seed", "1", "--electorate", str(path), "--rule", "sortition_over_lineages", "--panel-size", "3"
            )
            self.assertEqual(json.loads(out)["tally"]["panel"], ["L1", "L2", "L3"])

    def test_main_refusals(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            good = Path(directory) / "electorate.json"
            good.write_text(json.dumps(shared()), encoding="utf-8")
            bad = Path(directory) / "bad.json"
            bad.write_bytes(b"{\xff")
            deep = Path(directory) / "deep.json"
            deep.write_text("[" * 200_000, encoding="utf-8")
            huge = Path(directory) / "huge.json"
            huge.write_bytes(b" " * (ct.MAX_FILE_BYTES + 1))
            cases = [
                (["--seed", "1", "--electorate", str(good)], "rule_required"),
                (["--seed", "1", "--electorate", str(good), "--rule", "per_instance_majority", "--require-scoped"],
                 "rule_not_lineage_scoped"),
                (["--seed", "1", "--electorate", str(good), "--rule", "sortition_over_lineages"],
                 "invalid_panel_size"),
                (["--seed", "1", "--electorate", str(bad), "--rule", "conviction"], "invalid_json"),
                (["--seed", "1", "--electorate", str(deep), "--rule", "conviction"], "invalid_json"),
                (["--seed", "1", "--electorate", str(huge), "--rule", "conviction"], "input_too_large"),
                (["--seed", "1", "--electorate", str(Path(directory) / "none.json"), "--rule", "conviction"],
                 "unreadable_file"),
                (["--seed", "-1"], "seed_required"),
                (["--seed", "1", "--runs", "0"], "invalid_runs"),
            ]
            for argv, code in cases:
                status, out, err = run_main(*argv)
                self.assertEqual((status, out, err), (2, "", f"refused: {code}\n"), str(argv))

    def test_main_requires_a_seed(self) -> None:
        with self.assertRaises(SystemExit), contextlib.redirect_stderr(io.StringIO()):
            ct.main([])


if __name__ == "__main__":
    unittest.main()
