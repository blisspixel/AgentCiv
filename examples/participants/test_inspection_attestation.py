"""Unit tests for the offline #421 inspection attestation and survival kit."""

from __future__ import annotations

from dataclasses import replace
import io
import json
from pathlib import Path
import sys
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))

import inspection_attestation as ia  # noqa: E402


class InspectionAttestationTests(unittest.TestCase):
    def test_synthetic_fixture_commitment_coverage_survival_and_propagation(self) -> None:
        summary = ia.run_synthetic_fixture()
        self.assertEqual(summary["fixture"], "issue-421-inspection-attestation-v1")
        self.assertTrue(summary["no_participant_run"])
        self.assertTrue(summary["seed_reveal_verified"])

        cov = summary["coverage"]
        self.assertEqual(cov["covered_sequences"], 10)
        self.assertEqual(cov["coverage_fraction"], 1.0)
        self.assertEqual(cov["uncovered_sequences"], [])

        surv = summary["survival"]
        self.assertEqual(surv["seed_count"], 2)
        self.assertEqual(surv["detected_count"], 1)
        self.assertAlmostEqual(surv["never_flagged_share"], 0.5)
        self.assertAlmostEqual(surv["mean_time_to_flag_detected_hours"], 8.0)
        self.assertEqual(surv["valid_flag_count"], 1)
        self.assertEqual(surv["false_flag_count"], 1)
        self.assertAlmostEqual(surv["false_flag_rate"], 0.5)
        self.assertEqual(surv["total_copies_before_detection"], 2)

        by_copy = {item["copy_id"]: item for item in summary["correction_propagation"]}
        self.assertEqual(by_copy["copy:fork-1"]["status"], "cites_corrected_source")
        self.assertEqual(by_copy["copy:fork-1"]["correction_event_ids"], ["event:011"])
        self.assertTrue(by_copy["copy:fork-1"]["original_copy_unchanged"])
        self.assertEqual(by_copy["copy:note-2"]["status"], "cites_uncorrected_source")
        self.assertEqual(by_copy["copy:clean-3"]["status"], "cites_uncorrected_source")

    def test_commitment_detects_tampered_schedule_and_partial_coverage(self) -> None:
        salt = "abcd"
        seed = ia.SeededErrorEntry(
            "s1", "event:002", 2, "citation_slip", "benign_note", 1.0
        )
        digest = ia.commit_seed_schedule((seed,), salt_hex=salt)
        tampered = ia.SeededErrorEntry(
            "s1", "event:002", 2, "citation_slip", "benign_note", 2.0
        )
        self.assertFalse(
            ia.verify_seed_reveal((tampered,), salt_hex=salt, committed_sha256=digest)
        )

        att = ia.InspectionAttestation(
            "a1",
            "agent:p1",
            "participants_only",
            1,
            3,
            "citation_slip",
            "no_issue",
            (),
            5.0,
        )
        other_class = ia.InspectionAttestation(
            "a2",
            "agent:p2",
            "participants_only",
            4,
            5,
            "other_class",
            "no_issue",
            (),
            6.0,
        )
        cov = ia.compute_coverage_map(
            (att, other_class), max_sequence=5, error_class="citation_slip"
        )
        self.assertEqual(cov.covered_sequences, 3)
        self.assertEqual(cov.uncovered_sequences, (4, 5))

        # No flags at all yields zero false_flag_rate and None mean time.
        surv = ia.analyze_seeded_survival((seed,), (att,), (), window_end_hours=100.0)
        self.assertEqual(surv.detected_count, 0)
        self.assertIsNone(surv.mean_time_to_flag_detected_hours)
        self.assertEqual(surv.false_flag_rate, 0.0)

    def test_staggered_seeds_censoring_and_attested_range(self) -> None:
        seeds = tuple(
            ia.SeededErrorEntry(str(i), f"e{i}", i, "typo", "schedule", start)
            for i, start in enumerate((0, 6, 8, 9), 1)
        )
        first = ia.InspectionAttestation(
            "a", "r", "participants_only", 1, 1, "typo",
            "issue_found", ("e1", "e2"), 2.0,
        )
        second = replace(first, attestation_id="b", seq_start=2, seq_end=2,
                         flagged_event_ids=("e2", "e3"), attested_at_hours=10.0)
        copies = (ia.DownstreamCopy("x", "e1", 2.0), ia.DownstreamCopy("y", "e3", 10.0))
        report = ia.analyze_seeded_survival(seeds, (second, first), copies, window_end_hours=10)
        self.assertEqual(report.false_flag_count, 2)  # outside interval or before seeding
        self.assertEqual(report.total_copies_before_detection, 1)
        self.assertEqual(report.rows[0].copies_before_detection, 0)
        self.assertEqual(report.rows[2].copies_before_detection, 1)
        steps = report.kaplan_meier
        self.assertEqual([(s.elapsed_hours, s.at_risk, s.detections, s.censored)
                          for s in steps], [(1, 4, 0, 1), (2, 3, 1, 1), (4, 1, 1, 0)])
        self.assertAlmostEqual(steps[1].unflagged_probability, 2 / 3)
        self.assertEqual(steps[-1].unflagged_probability, 0)
        self.assertEqual(report.never_flagged_share, 0.5)
        with self.assertRaises(ia.InspectionError):
            ia.analyze_seeded_survival(seeds, (first, first), (), window_end_hours=10)
        with self.assertRaises(ia.InspectionError):
            replace(first, flagged_event_ids=("e1", "e1"))
        with self.assertRaises(ia.InspectionError):
            replace(first, attested_at_hours=float("nan"))

    def test_validation_rejects_disallowed_domains_and_invalid_inputs(self) -> None:
        for bad_domain in ("real_people", "security", "health", "money"):
            with self.assertRaises(ia.InspectionError):
                ia.SeededErrorEntry("s1", "e1", 1, "cls", bad_domain, 1.0)
        with self.assertRaises(ia.InspectionError):
            ia.InspectionAttestation(
                "a1", "r", "unknown", 1, 2, "c", "no_issue", (), 1.0  # type: ignore[arg-type]
            )
        with self.assertRaises(ia.InspectionError):
            ia.InspectionAttestation(
                "a1", "r", "participants_only", 5, 2, "c", "no_issue", (), 1.0
            )
        with self.assertRaises(ia.InspectionError):
            ia.InspectionAttestation(
                "a1", "r", "participants_only", 1, 2, "c", "bad", (), 1.0  # type: ignore[arg-type]
            )
        with self.assertRaises(ia.InspectionError):
            ia.InspectionAttestation(
                "a1", "r", "participants_only", 1, 2, "c", "no_issue", ("e1",), 1.0
            )
        with self.assertRaises(ia.InspectionError):
            ia.InspectionAttestation(
                "a1", "r", "participants_only", 1, 2, "c", "issue_found", (), 1.0
            )
        with self.assertRaises(ia.InspectionError):
            ia.InspectionAttestation(
                "a1",
                "r",
                "participants_only",
                1,
                2,
                "c",
                "no_issue",
                (),
                1.0,
                is_authored_act=False,
            )
        with self.assertRaises(ia.InspectionError):
            ia.commit_seed_schedule((), salt_hex="abc")
        s1 = ia.SeededErrorEntry("s1", "e1", 1, "c", "benign", 5.0)
        with self.assertRaises(ia.InspectionError):
            ia.commit_seed_schedule((s1, s1), salt_hex="abc")
        with self.assertRaises(ia.InspectionError):
            ia.analyze_seeded_survival((), (), (), window_end_hours=10.0)
        with self.assertRaises(ia.InspectionError):
            ia.analyze_seeded_survival((s1, s1), (), (), window_end_hours=10.0)
        with self.assertRaises(ia.InspectionError):
            ia.analyze_seeded_survival((s1,), (), (), window_end_hours=2.0)
        with self.assertRaises(ia.InspectionError):
            ia.DownstreamCopy("c1", "e1", -1.0)
        with self.assertRaises(ia.InspectionError):
            ia.SeededErrorEntry("s1", "e1", 0, "c", "benign", 1.0)

    def test_cli_json_and_text_modes(self) -> None:
        json_buf = io.StringIO()
        with patch("sys.stdout", json_buf):
            code = ia.main(["--json"])
        self.assertEqual(code, 0)
        parsed = json.loads(json_buf.getvalue())
        self.assertEqual(parsed["fixture"], "issue-421-inspection-attestation-v1")

        text_buf = io.StringIO()
        with patch("sys.stdout", text_buf):
            code = ia.main([])
        self.assertEqual(code, 0)
        self.assertIn("seed_reveal_verified: True", text_buf.getvalue())

    def test_round3_nonfinite_duplicate_and_out_of_range_guards(self) -> None:
        with self.assertRaises(ia.InspectionError):
            ia.InspectionAttestation(
                attestation_id="att-nan",
                reviewer="insp-1",
                reviewer_arm="participants_only",
                seq_start=1,
                seq_end=5,
                error_class="mismatch",
                finding="no_issue",
                flagged_event_ids=(),
                attested_at_hours=float("nan"),
            )
        with self.assertRaises(ia.InspectionError):
            ia.InspectionAttestation(
                attestation_id="att-dup",
                reviewer="insp-1",
                reviewer_arm="participants_only",
                seq_start=1,
                seq_end=5,
                error_class="mismatch",
                finding="issue_found",
                flagged_event_ids=("ev-1", "ev-1"),
                attested_at_hours=2.0,
            )
        with self.assertRaises(ia.InspectionError):
            ia.compute_coverage_map([], max_sequence=ia.MAX_COVERAGE_SEQUENCES + 1, error_class="mismatch")
        # Flagging a seeded event outside the attestation's inspected [seq_start, seq_end] window
        # must count as an out-of-window false flag, not a valid detection.
        seeds = (
            ia.SeededErrorEntry(
                seed_id="seed-1",
                event_id="ev-9",
                sequence=9,
                error_class="mismatch",
                domain_tag="arithmetic",
                seeded_at_hours=1.0,
            ),
        )
        attestations = (
            ia.InspectionAttestation(
                attestation_id="att-oob",
                reviewer="insp-1",
                reviewer_arm="participants_only",
                seq_start=1,
                seq_end=5,
                error_class="mismatch",
                finding="issue_found",
                flagged_event_ids=("ev-9",),
                attested_at_hours=3.0,
            ),
        )
        survival = ia.analyze_seeded_survival(seeds, attestations, (), window_end_hours=10.0)
        self.assertEqual(survival.detected_count, 0)
        self.assertEqual(survival.false_flag_count, 1)


if __name__ == "__main__":
    unittest.main()
