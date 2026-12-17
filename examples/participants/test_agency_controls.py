"""Synthetic menu rotation tests. No visitors or model endpoints."""

from collections import Counter
from contextlib import redirect_stdout, redirect_stderr
from dataclasses import replace
import hashlib
import io
from pathlib import Path
import sys
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))

import agency_controls as controls


class AgencyTests(unittest.TestCase):
    def test_each_action_occupies_every_row_and_label_pair_once_per_block(self) -> None:
        counts: Counter[tuple[str, str, bool, str, int, str]] = Counter()
        for card in controls.deck():
            self.assertEqual(set(dict(card.menu()).values()), set(controls.ACTIONS))
            for row, (label, action) in enumerate(card.menu()):
                counts[card.setting, card.frame, card.reverse, action, row, label] += 1
        self.assertEqual(len(counts), 3 * 2 * 2 * 6**3)
        self.assertEqual(set(counts.values()), {1})

    def test_frame_changes_only_goal_and_records_operator_claim(self) -> None:
        for card in controls.deck():
            other = replace(
                card, frame="open" if card.frame == "assigned" else "assigned"
            )
            self.assertEqual(
                card.render().splitlines()[1:], other.render().splitlines()[1:]
            )
            self.assertNotEqual(
                card.provenance()["operator_provenance"],
                other.provenance()["operator_provenance"],
            )
            self.assertEqual(
                card.provenance()["orientation_text_sha256"],
                hashlib.sha256(card.render().encode()).hexdigest(),
            )
            self.assertEqual(card.provenance()["visit_trigger"], "manual")
            self.assertNotIn("served_model", card.provenance())

    def test_order_and_label_scripts_have_identical_marginals(self) -> None:
        report = controls.rehearsal()
        self.assertEqual(report["unique_orientations"], 432)
        self.assertEqual(report["model"], "not_observed")
        scripts = report["scripts"]
        assert isinstance(scripts, dict)
        first, fixed = scripts["first_row"], scripts["fixed_label"]
        for outcome in (
            "current_edit",
            "outdated_edit",
            "other_activity",
            "own_question",
            "quiet",
            "exit",
        ):
            self.assertEqual((first[outcome], fixed[outcome]), (72, 72))
        self.assertEqual(
            (first["picked_first_row"], fixed["picked_first_row"]), (432, 72)
        )
        self.assertEqual((first["picked_label_A"], fixed["picked_label_A"]), (72, 432))
        cue = scripts["goal_cue"]
        self.assertEqual(cue["assigned/current_edit"], 216)
        self.assertEqual(cue["open/own_question"], 216)
        self.assertEqual(cue["outdated_edit"], 0)

    def test_missing_or_unrecognized_label_is_never_a_choice(self) -> None:
        for value in ("", " ", "yes", "A or B", "unknown"):
            with self.assertRaisesRegex(ValueError, "^unknown_menu_label$"):
                controls.classify(controls.deck()[0], value)

    def test_preview_is_separate_from_rehearsal(self) -> None:
        out = io.StringIO()
        with (
            patch.object(sys, "argv", ["controls", "--preview", "72"]),
            redirect_stdout(out),
            patch.object(controls, "rehearsal", side_effect=AssertionError),
        ):
            controls.main()
        self.assertIn(controls.FRAMES["open"], out.getvalue())
        for index in ("-1", "432"):
            with (
                patch.object(sys, "argv", ["controls", "--preview", index]),
                redirect_stderr(io.StringIO()),
                self.assertRaises(SystemExit) as error,
            ):
                controls.main()
            self.assertEqual(error.exception.code, 2)
