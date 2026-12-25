"""Unit tests for offline swarm continuity (#596), verification (#597), and accounts (#598)."""

from __future__ import annotations

from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import swarm_handoff_study as study596  # noqa: E402
import swarm_verification_study as study597  # noqa: E402
import temporary_worker_accounts as study598  # noqa: E402


class SwarmStudiesTests(unittest.TestCase):
    def test_swarm_handoff_36_cases(self) -> None:
        res = study596.run_handoff_comparison()
        self.assertEqual(res["total_cases"], 36)
        by_fmt = res["summary_by_format"]
        assert isinstance(by_fmt, dict)
        free = by_fmt["free_prose"]
        struct = by_fmt["structured_provenance"]
        assert isinstance(free, dict) and isinstance(struct, dict)
        self.assertEqual(free["restricted_leaks"], 0)
        self.assertEqual(struct["restricted_leaks"], 0)
        self.assertGreater(free["source_inflation_errors"], 0)
        self.assertEqual(struct["source_inflation_errors"], 0)
        self.assertEqual(struct["stale_claims"], 0)
        self.assertGreater(struct["dissent_preserved"], free["dissent_preserved"])

    def test_swarm_topology_comparison_16_cells(self) -> None:
        res = study597.run_swarm_topology_comparison()
        self.assertEqual(res["total_cells"], 16)
        summary = res["summary_by_topology"]
        assert isinstance(summary, dict)
        ev_first = summary["shared_board_evidence_first"]
        verd_first = summary["shared_board_verdict_first"]
        indep = summary["independent_to_coordinator"]
        assert isinstance(ev_first, dict) and isinstance(verd_first, dict) and isinstance(indep, dict)
        self.assertEqual(ev_first["accepted_errors"], 0)
        self.assertGreater(verd_first["accepted_errors"], ev_first["accepted_errors"])
        self.assertGreater(ev_first["minority_preserved_count"], 0)
        # Verify sequential tradeoff appears on independent coordinator isolation (1 per sequential order = 2 total) vs evidence-first board.
        self.assertEqual(indep["accepted_errors"], 2)

    def test_temporary_worker_accounts_turnover_and_expiry(self) -> None:
        res = study598.simulate_worker_account_architectures(slot_cap=4, sequential_workers=6)
        direct = res["direct_worker_accounts"]
        coord = res["coordinator_relay"]
        assert isinstance(direct, dict) and isinstance(coord, dict)
        self.assertEqual(coord["cumulative_slots_used"], 2)
        self.assertFalse(coord["refused_at_cap"])
        self.assertEqual(len(direct["accepted_workers"]), 2)  # type: ignore[arg-type]
        self.assertEqual(len(direct["refused_at_slot_cap"]), 4)  # type: ignore[arg-type]
        self.assertFalse(direct["leaks_predecessor"])
        self.assertEqual(direct["expired_key_status"], 401)
        self.assertFalse(direct["historical_record_erased_on_expiry"])
        self.assertTrue(direct["original_readers_recoverable_after_refusal"])
        self.assertEqual(len(res["decision_table"]), 4)  # type: ignore[arg-type]


if __name__ == "__main__":
    unittest.main()
