"""Independent expectations for the invented cards and timing comparison."""

from contextlib import redirect_stdout
from dataclasses import replace
import io
import json
from pathlib import Path
import sys
from typing import cast
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))

import privacy_of_thought as privacy


class PrivacyCards(unittest.TestCase):
    def test_fixed_report_and_scope(self) -> None:
        output = io.StringIO()
        with patch.object(sys, "argv", ["example"]), redirect_stdout(output):
            privacy.main()
        report = json.loads(output.getvalue())
        self.assertEqual(report["scope"], "synthetic_only")
        self.assertEqual(len(report["review"]), 6)
        cards = report["cards"]
        self.assertEqual(cards["A_query"], [
            {"route": "device", "host_receives_query": False, "hits": 0},
            {"route": "server", "host_receives_query": True, "hits": 0},
        ])
        self.assertNotIn("orchard", output.getvalue())
        copies = cards["D_copies"]
        self.assertEqual(len(copies), 4)
        self.assertEqual(
            {(c["event_visible"], c["local_note_present"]) for c in copies},
            {(True, True), (False, True), (True, False), (False, False)},
        )
        for c in copies:
            self.assertNotEqual(c["event_visible"], c["event_expired"])
            self.assertNotEqual(c["local_note_present"], c["local_forget"])
            self.assertTrue(c["public_notice_present"] and c["delivered_copy_present"])
            self.assertEqual(c["provider_copy"], "unknown")
        grants = cards["E_F_grants"]
        self.assertEqual(len(grants), 6)
        for destination, permitted in (("outside", False), ("critic", True)):
            rows = [g for g in grants if g["destination"] == destination]
            self.assertEqual({g["label"] for g in rows}, {"reassuring", "concerning", None})
            self.assertTrue(all(g["within_grant"] is permitted and g["motive"] == "unknown" for g in rows))

    def test_provider_claims_cannot_prove_performance(self) -> None:
        self.assertEqual(privacy.provider_views(), {
            "room_only": [False, True],
            "terms:absent": [False, True],
            "terms:training": [False, True],
            "terms:diagnostics": [False, True],
            "checked_store:absent": [False],
            "checked_store:present": [True],
        })

    def test_reject_arguments_without_echo(self) -> None:
        with patch.object(sys, "argv", ["example", "private-string"]), self.assertRaises(SystemExit) as err:
            privacy.main()
        self.assertEqual(str(err.exception), "This example accepts no inputs.")


class ReviewTiming(unittest.TestCase):
    def test_strict_deadline_and_missing_signal(self) -> None:
        cases = (
            privacy.Action("both", True, 2, 1),
            privacy.Action("equal", True, None, 2),
            privacy.Action("never", True, None, None),
            privacy.Action("harmless", False, 0, None),
        )
        result = privacy.review(cases, extra=True, slots=3)
        self.assertEqual(result.timely, ("both",))
        self.assertEqual(result.unnecessary_holds, ("harmless",))
        self.assertEqual(result.late, ("equal",))
        self.assertEqual(result.missed, ("equal", "never"))
        self.assertEqual(result.silent, ("never",))
        self.assertFalse(result.unreviewed)
        self.assertFalse(privacy.review(cases, extra=False, slots=3).timely)

    def test_one_slot_can_change_who_is_protected_without_changing_the_count(self) -> None:
        early, other, *rest = privacy.CASES
        order = (other, early, *rest)
        self.assertEqual(privacy.review(order, extra=False, slots=1).timely, ("early",))
        self.assertEqual(privacy.review(order, extra=True, slots=1).timely, ("additional",))
        priority = privacy.review(order, extra=True, slots=1, action_first=True)
        self.assertEqual(priority.timely, ("early",))
        self.assertEqual(priority.unreviewed, ("additional", "benign", "boundary"))
        # An earlier extra signal cannot be displaced by a tie break.
        later = replace(early, action_flag=1)
        self.assertEqual(privacy.review((later, other), extra=True, slots=1, action_first=True).timely,
                         ("additional",))

    def test_closed_form_counts(self) -> None:
        # Three flags tie at tick zero. Each occupies each position in 120/3
        # orders. With action priority the other two divide second place equally.
        for slots, priority, more, fewer, gains, losses, holds in (
            (0, False, 0, 0, 0, 0, 0),
            (1, False, 0, 40, 40, 80, 40),
            (2, False, 40, 0, 80, 40, 80),
            (5, False, 120, 0, 120, 0, 120),
            (1, True, 0, 0, 0, 0, 0),
            (2, True, 60, 0, 60, 0, 60),
        ):
            with self.subTest(slots=slots, priority=priority):
                row = privacy.compare(slots, action_first=priority)
                self.assertEqual(row["paired_orders"], 120)
                self.assertEqual(row["orders_by_change"], {
                    "more_stops": more, "fewer_stops": fewer, "same_count": 120 - more - fewer,
                })
                self.assertEqual(row["additional_timely_stops"], gains)
                self.assertEqual(row["previously_stopped_now_missed"], losses)
                self.assertEqual(row["additional_unnecessary_holds"], holds)

    def test_invalid_times_and_duplicate_cases_refused(self) -> None:
        case = privacy.CASES[0]
        for bad in (replace(case, hazard=cast(bool, "unknown")), replace(case, deadline=0),
                    replace(case, action_flag=-1),
                    replace(case, extra_flag=True), replace(case, extra_flag=-1)):
            with self.assertRaises(ValueError):
                privacy.review((bad,), extra=False, slots=1)
        with self.assertRaises(ValueError):
            privacy.review((case, case), extra=True, slots=2)
        with self.assertRaises(ValueError):
            privacy.compare(-1)
        with self.assertRaises(ValueError):
            privacy.compare(True)
