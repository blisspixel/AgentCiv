"""Independent expectations for the fictional principal ledger in #598."""

from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import temporary_worker_accounts as accounts  # noqa: E402


class TurnoverTests(unittest.TestCase):
    def test_one_at_a_time_never_promises_a_free_slot(self) -> None:
        direct = accounts.turnover_trace("direct")
        self.assertEqual([row["reserved"] for row in direct], [3, 4, 4, 4])
        self.assertEqual([row["report_as"] for row in direct], ["A", "B", None, "R"])
        self.assertEqual([row["readable"] for row in direct], [
            ["public", "new-A"], ["public", "new-B"], [], ["public", "reader"],
        ])

    def test_a_pool_cannot_verify_separate_workers(self) -> None:
        relay = accounts.turnover_trace("relay")
        pool = accounts.turnover_trace("pool")
        self.assertEqual([r["report_as"] for r in relay[:3]], ["coordinator"] * 3)
        self.assertEqual([r["report_as"] for r in pool[:3]], ["W"] * 3)
        self.assertEqual([r["readable"] for r in relay[:3]], [["public"]] * 3)
        self.assertEqual([r["readable"] for r in pool[:3]], [["public"]] * 3)
        for rows in (relay, pool):
            self.assertEqual([r["reserved"] for r in rows], [3, 3, 3, 3])
            self.assertEqual(rows[-1]["readable"], ["public", "reader"])
        self.assertEqual(len({r["visitor"] for r in pool[:2]}), 2)
        self.assertEqual(len({r["report_as"] for r in pool[:2]}), 1)

    def test_controls_change_the_view(self) -> None:
        self.assertEqual(accounts.turnover_trace("direct", cap=5)[2]["readable"], ["public", "new-C"])
        self.assertEqual(accounts.turnover_trace("direct", cap=2)[0]["readable"], [])
        self.assertEqual(accounts.turnover_trace("direct", cap=2)[-1]["report_as"], "R")
        with self.assertRaises(ValueError):
            accounts.turnover_trace("delegated")
        with self.assertRaises(ValueError):
            accounts.turnover_trace("direct", cap=1)
