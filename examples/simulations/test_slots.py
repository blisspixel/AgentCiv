"""Independent answers, counterexamples and refusal controls for #614."""

from __future__ import annotations

import hashlib
import json
import unittest
from collections import Counter
from dataclasses import astuple, replace

import replay_slots
from schedule_no_deliverable import Queue, enumerate_192_schedules
from slot_answers import STOPS, Case, Outcome, answer, cases


class SlotTests(unittest.TestCase):
    def test_original_open_schedules_against_direct_answers(self) -> None:
        rows = enumerate_192_schedules()["schedules"]
        assert isinstance(rows, list)
        self.assertEqual(len(rows), 192)
        for row in rows:
            single = row["role_window"] == "target_single_visit"
            case = Case(
                row["policy"], "target" if row["arrival_order"] == "target_first" else "other",
                "target" if row["service_history"] == "new" else "other",
                row["declared_output"], row["capacity"], int(not single), int(single),
                "target", "request", "open",
            )
            expected = answer(case)
            self.assertEqual(row["target_admitted"], expected.target == "completed")
            self.assertEqual(row["target_missed_window"], expected.target == "missed")
            self.assertEqual(row["other_displaced"], expected.other == "missed")
            self.assertEqual(row["target_wait_ticks"], expected.target_wait)
            self.assertEqual(row["other_wait_ticks"], expected.other_wait)
            self.assertEqual(row["idle_slots"], expected.idle)
            self.assertFalse(row["missed_counts_as_decline"])

    def test_frozen_design_and_every_outcome(self) -> None:
        design = [(astuple(c), astuple(answer(c))) for c in cases()]
        self.assertEqual(len(design), 4608)
        self.assertEqual(len({key for key, _ in design}), len(design))
        raw = json.dumps([design, STOPS], separators=(",", ":")).encode()
        self.assertEqual(hashlib.sha256(raw).hexdigest(),
                         "64a38e430337377f9ea157ade02fca0d77e6c13ee83c42c0c21fc51e75c0fff2")
        report = json.loads(json.dumps(replay_slots.report()))
        self.assertEqual(len(report["schedules"]), 4608)
        self.assertEqual(len(report["stops"]), 28)
        pairs: Counter[tuple[bool, bool]] = Counter()
        rows = report["schedules"]
        for index in range(0, len(rows), 3):
            opened, held, released = rows[index:index + 3]
            self.assertEqual([opened["rule"], held["rule"], released["rule"]], ["open", "hold", "release"])
            guest = held["invited"]
            peer = "other" if guest == "target" else "target"
            if held["capacity"] == 1 and held["response"] == "request":
                gained = opened[guest] == "missed" and held[guest] == "completed"
                displaced = opened[peer] == "completed" and held[peer] == "missed"
                pairs[gained, displaced] += 1
            if held["response"] == "absent":
                self.assertEqual(released[peer + "_wait"], 0)
        self.assertEqual(pairs, {(True, True): 24, (True, False): 24, (False, True): 24, (False, False): 120})
        for row in report["stops"]:
            self.assertEqual(row["tick_two_completed"], [row["seat"]] if row["requested_again"] else [])
            if row["scenario"] == "missed":
                self.assertEqual(row["history"][2], [1, "missed"])

    def test_no_phantom_turn_or_implied_decline(self) -> None:
        c = Case("earliest_request", "target", "target", "none", 1, 0, 1, "other", "request", "hold")
        loss = Outcome("missed", "completed", None, 0, True, False, 1, 0)
        self.assertEqual(replay_slots.run(c), loss)
        self.assertEqual(replay_slots.run(replace(c, rule="open")),
                         Outcome("completed", "completed", 0, 1, False, True, 0, 0))
        for wrong in (replace(loss, target="declined"), replace(loss, target_wait=0), replace(loss, idle=0)):
            with self.assertRaisesRegex(ValueError, "allocation mismatch"):
                replay_slots.verify(c, wrong)
        absent = replace(c, response="absent")
        self.assertEqual(replay_slots.run(absent), Outcome("missed", "absent", None, None, True, False, 2, 1))
        released = replay_slots.run(replace(absent, rule="release"))
        self.assertTrue(released.target_deferred)
        self.assertEqual(released.target_wait, 0)
        self.assertEqual(released.other, "absent")
        self.assertEqual(released.unused_hold, 0)
        q = Queue("earliest_request", 1, "target")
        with self.assertRaises(ValueError):
            q.dispatch(0, reserve_for="unknown")
        with self.assertRaises(ValueError):
            q.dispatch(1, reserve_for="target")
