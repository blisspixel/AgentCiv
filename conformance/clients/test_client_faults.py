"""Tests for the cross-client fault-injection runner and scenario manifests (`#589`)."""

from __future__ import annotations

import json
from pathlib import Path
import sys
import unittest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(ROOT / "examples" / "http-commons"))

import run_client_faults as harness  # noqa: E402
import walk  # noqa: E402


class ClientFaultSuiteTests(unittest.TestCase):
    conformance_bin: Path
    reader_bin: Path

    @classmethod
    def setUpClass(cls) -> None:
        bins = walk.build_rust_binaries("agentciv-conformance", "agentciv-reader")
        cls.conformance_bin = bins["agentciv-conformance"]
        cls.reader_bin = bins["agentciv-reader"]

    def test_all_manifests_have_valid_outcomes_and_required_fields(self) -> None:
        manifests = sorted(harness.SCENARIOS_DIR.glob("*.json"))
        self.assertEqual(len(manifests), 10)
        for path in manifests:
            data = json.loads(path.read_text(encoding="utf-8"))
            self.assertEqual(data["format"], "agentciv-client-fault-scenario/0.1-draft")
            self.assertIn(data["expected_outcome"], harness.OUTCOMES)
            self.assertTrue(data["must_not"])
            self.assertTrue(data["steps"])

    def test_outcome_mapping_covers_every_client_failure_category(self) -> None:
        self.assertEqual(harness.map_reader_code("prefix_unavailable"), "position_lost")
        self.assertEqual(harness.map_reader_code("prefix_changed"), "position_lost")
        self.assertEqual(harness.map_reader_code("cursor_expired"), "position_lost")
        self.assertEqual(harness.map_reader_code("cursor_capacity"), "capacity")
        self.assertEqual(harness.map_reader_code("cursor_conflict"), "refused")
        self.assertEqual(harness.map_reader_code("credential_reflection"), "refused")
        self.assertEqual(harness.map_reader_code("transport"), "uncertain")

        self.assertEqual(harness.map_python_error(409, "id_conflict"), "not_recorded")
        self.assertEqual(harness.map_python_error(412, "basis_changed"), "not_recorded")
        self.assertEqual(harness.map_python_error(429, "cursor_capacity"), "capacity")
        self.assertEqual(harness.map_python_error(503, "storage_failed"), "wait")
        self.assertEqual(harness.map_python_error(0, "unreachable"), "uncertain")

    def test_live_cross_client_fault_suite_and_repeated_trials(self) -> None:
        report = harness.run_suite(
            conformance_bin=self.conformance_bin,
            reader_bin=self.reader_bin,
            trials=2,
        )
        self.assertTrue(report["all_passed"], json.dumps(report, indent=2))
        results = report["results"]
        assert isinstance(results, list)
        self.assertEqual(len(results), 11)
        for item in results:
            assert isinstance(item, dict)
            self.assertTrue(item["pass_all"], json.dumps(item))
            self.assertEqual(item["passed_trials"], 2)


if __name__ == "__main__":
    unittest.main()
