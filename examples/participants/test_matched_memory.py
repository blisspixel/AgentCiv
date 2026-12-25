"""Independent schedule counts and boundary checks for matched_memory."""

from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))

import matched_memory as memory


class MatchedMemoryTests(unittest.TestCase):
    def test_invalid_view(self) -> None:
        for gap, window in ((-1, 1), (0, 0), (0, -1)):
            with self.assertRaises(ValueError):
                memory.compare(memory.cases()[0], gap, window)

    def test_last_visible_slot_and_first_missing_slot(self) -> None:
        for case in memory.cases():
            for window in (4, 12, 24):
                visible = memory.compare(case, window - 1, window)
                self.assertEqual(set(visible.values()), {case.expected})
                hidden = memory.compare(case, window, window)
                self.assertIsNone(hidden["recent"])
                self.assertEqual(hidden["notebook"], case.note.event_id)
                self.assertEqual(hidden["status-derived"], case.expected)
                self.assertEqual(hidden["linked"], case.expected)
                if case.name == "unchanged":
                    self.assertEqual(hidden["version-check"], case.expected)
                else:
                    self.assertIsNone(hidden["version-check"])

    def test_same_id_marker_and_older_substitute(self) -> None:
        _, _, direct, older, later = memory.cases()
        self.assertEqual(direct.note.event_id, direct.latest.event_id)
        self.assertEqual(direct.latest.body, {})
        self.assertNotEqual(direct.note.body, {})
        self.assertIsNone(memory.compare(direct, 12, 12)["withdrawal-list"])
        self.assertEqual(
            memory.compare(older, 12, 12)["withdrawal-list"], "event:rev-a"
        )
        self.assertIsNone(memory.compare(older, 12, 12)["status-derived"])
        self.assertIsNone(memory.compare(later, 12, 12)["withdrawal-list"])
        self.assertEqual(memory.compare(later, 12, 12)["status-derived"], "event:rev-c")
        self.assertEqual(memory.compare(later, 12, 12)["linked"], "event:rev-c")

    def test_report_matches_explicit_row_windows(self) -> None:
        lines = memory.report().splitlines()[2:]
        self.assertEqual(len(lines), 15)
        for line in lines:
            width, name, *cells = line.split()
            self.assertEqual(len(cells), 6)
            for cell in cells:
                self.assertEqual(sum(map(int, cell.split("/"))), 10000)
            # Count row windows independently by constructing the five visits.
            # A same-ID replacement stays in the original position.
            rows = ["target"]
            visible = 0
            for n in range(10000):
                a, b, c, d = map(int, f"{n:04d}")
                view = rows + ["other"] * a
                if name not in ("unchanged", "withdrawn-note"):
                    view.append("target")
                view.extend(["other"] * (b + c + d))
                visible += "target" in view[-int(width) :]
            if name.startswith("withdrawn"):
                self.assertEqual(cells[1], f"0/{10000 - visible}/{visible}")
            else:
                self.assertEqual(cells[0], f"{visible}/0/{10000 - visible}")
            self.assertEqual(cells[3].split("/")[1], "0")
            self.assertEqual(cells[4].split("/")[1], "0")
            self.assertEqual(cells[4], cells[5])
        self.assertIn(
            "12 revised 3520/0/6480 3520/6480/0 3520/6480/0 3520/0/6480 10000/0/0 10000/0/0",
            lines,
        )
        self.assertIn(
            "12 withdrawn-latest 0/0/10000 0/6480/3520 0/6480/3520 0/0/10000 0/0/10000 0/0/10000",
            lines,
        )
