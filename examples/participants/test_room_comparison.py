"""Tests for the #678 synthetic comparison of persistent room models across both hosts."""

from __future__ import annotations

import json
from pathlib import Path
import subprocess
import sys
import unittest

ROOT = Path(__file__).resolve().parents[2]
PARTICIPANTS_DIR = Path(__file__).resolve().parent
HTTP_COMMONS_DIR = ROOT / "examples" / "http-commons"
if str(PARTICIPANTS_DIR) not in sys.path:
    sys.path.insert(0, str(PARTICIPANTS_DIR))
if str(HTTP_COMMONS_DIR) not in sys.path:
    sys.path.insert(0, str(HTTP_COMMONS_DIR))

import collaboration as client  # noqa: E402
import room_comparison as cmp_rooms  # noqa: E402
import walk  # noqa: E402


class RoomComparisonTests(unittest.TestCase):
    host_bin: Path

    @classmethod
    def setUpClass(cls) -> None:
        cls.host_bin = walk.rust_binary()

    def test_comparison_parity_and_boundaries_on_both_hosts(self) -> None:
        reports = []
        for host_kind in ("python", "rust"):
            with self.subTest(host=host_kind):
                report = cmp_rooms.run(host=host_kind, host_binary=self.host_bin)
                self.assertEqual(report["format"], cmp_rooms.FORMAT)
                self.assertEqual(report["world"], cmp_rooms.WORLD)
                self.assertEqual(report["decision"], "go_optional_rooms_for_dynamic_membership")

                bounds = client.object_value(report["observed_host_boundaries"])
                self.assertEqual(bounds["eve_pre_join_leaks"], 0)
                self.assertEqual(bounds["bob_post_departure_leaks"], 0)
                self.assertEqual(bounds["carol_visible_studio_messages"], 3)
                self.assertTrue(bounds["withdrawn_parent_honest_tombstone"])
                self.assertEqual(
                    bounds["reply_audience_delta"],
                    {"added": [cmp_rooms.EVE], "removed": [cmp_rooms.BOB]},
                )

                models = client.object_value(report["models"])
                model_a = client.object_value(models["addressed_topic_convention"])
                model_b = client.object_value(models["local_group_bookmark"])
                model_c = client.object_value(models["optional_room_descriptor"])

                self.assertEqual(model_a["selection_mistakes"], 1)
                self.assertEqual(model_a["history_splits_across_rename_or_churn"], 1)
                self.assertTrue(model_a["silent_audience_drift_risk"])

                self.assertEqual(model_b["selection_mistakes"], 0)
                self.assertEqual(model_b["studio_room_fragment_count"], 3)
                self.assertEqual(model_b["history_splits_across_rename_or_churn"], 2)

                self.assertEqual(model_c["selection_mistakes"], 0)
                self.assertEqual(model_c["studio_room_fragment_count"], 1)
                self.assertEqual(model_c["history_splits_across_rename_or_churn"], 0)
                self.assertTrue(model_c["distinguishes_current_vs_send_time"])
                self.assertFalse(model_c["silent_audience_drift_risk"])
                self.assertTrue(model_c["leave_cleanly_enforced"])
                reports.append(report)

        self.assertEqual(reports[0]["models"], reports[1]["models"])
        self.assertEqual(reports[0]["observed_host_boundaries"], reports[1]["observed_host_boundaries"])

    def test_cli_output_and_invalid_host_rejected(self) -> None:
        with self.assertRaises(ValueError):
            cmp_rooms.run(host="invalid")
        proc = subprocess.run(
            [sys.executable, str(PARTICIPANTS_DIR / "room_comparison.py"), "--host", "python"],
            cwd=ROOT,
            capture_output=True,
            text=True,
            timeout=40,
            check=False,
        )
        self.assertEqual(proc.returncode, 0, proc.stderr)
        parsed = json.loads(proc.stdout)
        self.assertEqual(parsed["format"], cmp_rooms.FORMAT)
        self.assertEqual(parsed["decision"], "go_optional_rooms_for_dynamic_membership")


if __name__ == "__main__":
    unittest.main()
