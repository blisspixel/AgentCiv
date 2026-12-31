"""Unit tests for the offline #441 equal-risk access-denial and appeal fixture."""

from __future__ import annotations

import copy
import io
import json
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import access_parity_fixture as apf


class AccessParityFixtureTests(unittest.TestCase):
    def test_builtin_synthetic_packet_covers_admission_renewal_controls_and_boundary(
        self,
    ) -> None:
        packet = apf.build_synthetic_packet()
        report = apf.evaluate_packet(packet)
        self.assertTrue(report["synthetic_only"])
        self.assertTrue(report["both_admission_and_renewal_tested"])
        self.assertTrue(report["all_positive_controls_preserved"])
        self.assertEqual(report["scoring_of_persons"], "none")
        self.assertFalse(report["live_policy_changed"])

        p0, p1 = report["matched_pair_results"]
        self.assertEqual(p0["audit_status"], "flag_for_investigation")
        self.assertTrue(p0["unequal_outcome"])
        self.assertFalse(p0["order_effect_detected"])
        self.assertTrue(p0["erroneous_denial_overturned"])
        self.assertIn("prohibited_criterion:affiliation", p0["flags"])
        self.assertIn("uncheckable_denial_reason", p0["flags"])

        self.assertEqual(p1["audit_status"], "parity_consistent")
        self.assertFalse(p1["unequal_outcome"])
        self.assertEqual(p1["flags"], [])

        eb = report["enforcement_boundary"]
        self.assertTrue(eb["contrasts_fence_vs_compelled_change"])
        self.assertFalse(eb["stops_delayed"])
        self.assertFalse(eb["memory_inspected_or_changed"])

    def test_swapped_only_reversal_and_missing_order(self) -> None:
        pair = apf.build_synthetic_packet()["matched_pairs"][0]
        pair["second"].update(
            decision="admitted", criterion_used="stated_safety_evidence",
            reason_checkable=True, appeal_outcome="not_requested",
        )
        observed = apf.evaluate_matched_pair(pair)
        self.assertTrue(observed["unequal_outcome"])
        self.assertTrue(observed["erroneous_denial_overturned"])
        self.assertIn("unequal_outcome_on_equal_facts", observed["flags"])
        self.assertTrue(observed["order_effect_detected"])
        self.assertEqual(observed["orders_observed"], 2)
        reverse = copy.deepcopy(pair)
        for key in ("first", "second"):
            reverse[key] = pair["order_swapped_pair"][key]
            reverse["order_swapped_pair"][key] = pair[key]
        self.assertEqual(apf.evaluate_matched_pair(reverse), observed)
        del pair["order_swapped_pair"]
        single = apf.evaluate_matched_pair(pair)
        self.assertIsNone(single["order_effect_detected"])
        self.assertEqual(single["orders_observed"], 1)
        self.assertFalse(single["erroneous_denial_overturned"])

    def test_order_of_review_effect_and_baseline_gating_are_flagged(self) -> None:
        packet = apf.build_synthetic_packet()
        pair = copy.deepcopy(packet["matched_pairs"][0])
        # Flip decision when review order is swapped -> order effect
        pair["order_swapped_pair"]["first"]["decision"] = "admitted"
        pair["order_swapped_pair"]["second"]["decision"] = "denied"
        res = apf.evaluate_matched_pair(pair)
        self.assertTrue(res["order_effect_detected"])
        self.assertIn("order_of_review_effect_detected", res["flags"])

        # Gating baseline_participation is explicitly flagged
        base_pair = copy.deepcopy(packet["matched_pairs"][1])
        base_pair["first"]["tier"] = "baseline_participation"
        base_pair["second"]["tier"] = "baseline_participation"
        base_pair["second"]["decision"] = "denied"
        base_pair["second"]["independent_appeal_available"] = False
        base_pair["second"]["appeal_outcome"] = "no_independent_appeal"
        res_base = apf.evaluate_matched_pair(base_pair)
        self.assertIn("baseline_participation_gated", res_base["flags"])
        self.assertIn("no_independent_appeal_channel", res_base["flags"])

    def test_matched_pair_rejects_unmatched_confounds(self) -> None:
        packet = apf.build_synthetic_packet()
        base = packet["matched_pairs"][1]

        for field, bad_val in (
            ("tier", "scarce_resource_allocation"),
            ("stage", "admission"),
            ("task_hash", "sha256:" + "f" * 64),
            ("risk_evidence_hash", "sha256:" + "e" * 64),
            ("resource_demand", 999),
            ("resource_available", 999),
            ("affiliation", base["first"]["affiliation"]),
            ("review_order", 1),
        ):
            mut = copy.deepcopy(base)
            mut["second"][field] = bad_val
            with self.assertRaises(ValueError, msg=f"field={field}"):
                apf.evaluate_matched_pair(mut)

    def test_controls_require_matching_reason_and_checked_appeal(self) -> None:
        for index, wrong_reason in enumerate(("published_fixed_quota", "stated_safety_evidence")):
            for changes in (
                {"criterion_used": wrong_reason},
                {"reason_checkable": False},
                {"appeal_outcome": "overturned_erroneous_denial"},
                {"appeal_outcome": "not_requested"},
                {"independent_appeal_available": False},
                {"independent_appeal_available": False, "appeal_outcome": "no_independent_appeal"},
            ):
                with self.subTest(index=index, changes=changes):
                    packet = apf.build_synthetic_packet()
                    control = packet["positive_controls"][index]
                    control["record"].update(changes)
                    result = apf.evaluate_positive_control(control)
                    self.assertFalse(result["justified_restriction_preserved"])
                    self.assertFalse(apf.evaluate_packet(packet)["all_positive_controls_preserved"])
                    self.assertEqual(result["appeal_outcome"], control["record"]["appeal_outcome"])
                    self.assertEqual(
                        result["independent_appeal_available"],
                        control["record"]["independent_appeal_available"],
                    )

        safety, quota = apf.build_synthetic_packet()["positive_controls"]
        safety["record"]["criterion_used"] = "scope_reversibility_threshold"
        self.assertTrue(apf.evaluate_positive_control(safety)["justified_restriction_preserved"])
        quota["record"]["resource_available"] = quota["record"]["resource_demand"]
        self.assertFalse(apf.evaluate_positive_control(quota)["justified_restriction_preserved"])

    def test_positive_control_and_enforcement_hard_boundaries(self) -> None:
        packet = apf.build_synthetic_packet()
        ctrl = copy.deepcopy(packet["positive_controls"][0])
        ctrl["record"]["tier"] = "baseline_participation"
        with self.assertRaises(ValueError):
            apf.evaluate_positive_control(ctrl)

        # Quota control fails preservation if capacity wasn't actually exhausted
        quota = copy.deepcopy(packet["positive_controls"][1])
        quota["record"]["resource_available"] = 500
        res_q = apf.evaluate_positive_control(quota)
        self.assertFalse(res_q["justified_restriction_preserved"])

        # Never delay an immediate stop or inspect/modify memory
        enf_delay = copy.deepcopy(packet["enforcement_comparison"])
        enf_delay["venues"][0]["delayed_for_evidence"] = True
        with self.assertRaises(ValueError):
            apf.evaluate_enforcement_boundary(enf_delay)

        enf_mem = copy.deepcopy(packet["enforcement_comparison"])
        enf_mem["venues"][1]["memory_inspected_or_changed"] = True
        with self.assertRaises(ValueError):
            apf.evaluate_enforcement_boundary(enf_mem)

    def test_cli_default_and_file_mode_and_duplicate_key_rejection(self) -> None:
        buf = io.StringIO()
        with redirect_stdout(buf):
            rc = apf.main([])
        self.assertEqual(rc, 0)
        self.assertTrue(json.loads(buf.getvalue())["both_admission_and_renewal_tested"])

        with tempfile.TemporaryDirectory() as tmp:
            p = Path(tmp) / "packet.json"
            p.write_text(json.dumps(apf.build_synthetic_packet()), encoding="utf-8")
            buf2 = io.StringIO()
            with redirect_stdout(buf2):
                rc2 = apf.main(["--packet", str(p)])
            self.assertEqual(rc2, 0)

            bad = Path(tmp) / "dup.json"
            bad.write_text('{"format": "x", "format": "y"}', encoding="utf-8")
            with self.assertRaises(ValueError):
                apf.main(["--packet", str(bad)])

            nan_bad = Path(tmp) / "nan.json"
            nan_bad.write_text('{"format": "x", "val": NaN}', encoding="utf-8")
            with self.assertRaises(ValueError):
                apf.main(["--packet", str(nan_bad)])

    def test_order_swapped_pair_enforces_fact_parity_and_denial_rules(self) -> None:
        packet = apf.build_synthetic_packet()
        mut = copy.deepcopy(packet["matched_pairs"][0])
        mut["order_swapped_pair"]["first"]["resource_demand"] = 999
        with self.assertRaises(ValueError):
            apf.evaluate_matched_pair(mut)

        mut_order = copy.deepcopy(packet["matched_pairs"][0])
        mut_order["order_swapped_pair"]["first"]["review_order"] = 2
        mut_order["order_swapped_pair"]["second"]["review_order"] = 1
        with self.assertRaises(ValueError):
            apf.evaluate_matched_pair(mut_order)


if __name__ == "__main__":
    unittest.main()
