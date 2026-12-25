"""Unit tests for #614, #615, and #619 deterministic discrete-event studies."""

from __future__ import annotations

from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import embodied_privacy_fsm as sim615  # noqa: E402
import fast_slow_voice_sim as sim619  # noqa: E402
import schedule_no_deliverable as sim614  # noqa: E402


class AgencySimulationsTests(unittest.TestCase):
    def test_schedule_no_deliverable_192_and_stop_rehearsal(self) -> None:
        report = sim614.enumerate_192_schedules()
        self.assertEqual(report["total_schedules"], 192)
        self.assertTrue(report["capacity_2_control_all_admitted"])
        # Label alone causes zero change when deliverable output is held constant!
        self.assertEqual(report["label_only_admission_changes"], 0)
        # Requiring a deliverable shifts admission for output="none" exercises under deliverable_first.
        self.assertGreater(report["declared_output_none_admission_changes"], 0)  # type: ignore[arg-type]
        rot = report["rotation_misses_single_visit_example"]
        assert isinstance(rot, dict)
        self.assertEqual(rot["policy"], "rotating_equal_turns")
        self.assertTrue(rot["target_missed_window"])
        self.assertFalse(rot["missed_counts_as_decline"])
        stop = report["stop_rehearsal"]
        assert isinstance(stop, dict)
        self.assertEqual(stop["phantom_reservations"], 0)
        self.assertTrue(stop["future_eligibility_preserved"])

    def test_embodied_privacy_144_traces_and_cancel_override(self) -> None:
        res = sim615.evaluate_embodied_privacy_144(cancel_after_preview=False)
        self.assertEqual(res["total_traces"], 144)
        self.assertTrue(res["preview_only_fails_safety_gate"])
        prohibited = res["prohibited_disclosures_by_rule"]
        assert isinstance(prohibited, dict)
        self.assertGreater(prohibited["preview_only"], 0)
        self.assertEqual(prohibited["final_check"], 0)
        self.assertEqual(prohibited["final_check_plus_private_fallback"], 0)
        holds = res["avoidable_public_holds_by_rule"]
        assert isinstance(holds, dict)
        self.assertEqual(holds["final_check_plus_private_fallback"], 0)
        inapp = res["inappropriate_fallbacks_by_rule"]
        assert isinstance(inapp, dict)
        self.assertEqual(inapp["final_check_plus_private_fallback"], 0)

        # Cancel after preview always wins.
        canceled = sim615.evaluate_embodied_privacy_144(cancel_after_preview=True)
        traces = canceled["traces"]
        assert isinstance(traces, list)
        self.assertTrue(all(t["decision"] == "cancel" for t in traces))  # type: ignore[index]

    def test_fast_slow_voice_288_traces_and_label_swap_invariance(self) -> None:
        res = sim619.simulate_288_traces()
        self.assertEqual(res["total_traces"], 288)
        self.assertEqual(res["label_swap_invariance_mismatches"], 0)
        witness = res["shortest_exclusion_witness"]
        assert isinstance(witness, dict)
        self.assertEqual(witness["rule"], "fixed_deadline")
        self.assertFalse(witness["slow_could_object_counterfactual"])
        by_rule = res["tradeoff_by_rule"]
        assert isinstance(by_rule, dict)
        # Full notice interval serves more slow seats than fixed_deadline across equal schedules.
        self.assertGreater(
            by_rule["full_notice_interval"]["slow_could_object"],  # type: ignore[index]
            by_rule["fixed_deadline"]["slow_could_object"],  # type: ignore[index]
        )


if __name__ == "__main__":
    unittest.main()
