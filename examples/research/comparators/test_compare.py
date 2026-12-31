"""Check the hand key, edge conditions and the deliberately adverse control."""

from contextlib import redirect_stdout
from fractions import Fraction as F
from io import StringIO
import unittest

import compare as c
from cases import INTENT_MET, PANEL, TRANSFER, TRIALS


class Check(unittest.TestCase):
    def test_reference(self) -> None:
        self.assertEqual(
            [c.score((r,))[:3] for r in PANEL],
            [(2, 4, 22), (3, 4, 24), (1, 3, 36), (1, 2, 40), (0, 0, 52)],
        )
        self.assertEqual(c.score(PANEL)[:4], (4, 4, 174, F(2, 87)))
        for flag, expected in ((False, [6, 6, 12, 8]), (True, [4, 5, 5, 7])):
            self.assertEqual([c.median(col, flag) for col in zip(*PANEL)], expected)
        self.assertEqual([c.pick(x)[0] for x in zip(*PANEL)], [2, 4, 6, 6])

    def test_budget_and_return(self) -> None:
        self.assertEqual(c.score(TRIALS[:1]), (3, 4, 24, F(1, 6), 1, F(137, 160)))
        self.assertEqual(c.score(TRIALS)[:4], (4, 4, 86, F(2, 43)))
        self.assertEqual([c.pick(x)[0] for x in zip(*TRIALS)], [5, 6, 8, 2])
        self.assertEqual(c.score(TRANSFER)[:4], (2, 3, 34, F(3, 34)))
        self.assertEqual(TRIALS[0][-1][1], 1)
        self.assertFalse(INTENT_MET)

    def test_literal_formula(self) -> None:
        sheet = ((4, 1), (6, 0), (8, 1), (10, 0))
        self.assertEqual(c.score((sheet,)), (2, 4, 32, F(1, 8), F(19, 20), F(379, 480)))

    def test_separate_hand_key(self) -> None:
        sheet = ((11, 1), (2, 0), (12, 0), (3, 1))
        self.assertEqual(c.score((sheet,)), (2, 3, 32, F(3, 32), F(7, 11), F(13, 22)))

    def test_controls(self) -> None:
        timeout = (12, 0)
        wrong = (5, 0)
        twin = (wrong[0], wrong[1])
        self.assertIsNot(twin, wrong)
        self.assertIs(c.pick((timeout, wrong, twin)), wrong)
        self.assertEqual(c.score(((wrong,) * 4,))[:3], (0, 4, 24))
        self.assertIsNone(c.efficiency(TRIALS[0], ((timeout,) * 4,), True, True))
        for bad in ((12, 1), (0, 0), (5, 2), (13, 0), (True, 0)):
            with self.assertRaises(ValueError):
                c.validate(((bad,) * 4,), 1)
        with self.assertRaises(ValueError):
            c.validate(TRIALS, 1)
        with self.assertRaises(ValueError):
            c.validate(((timeout,),), 1)

    def test_output(self) -> None:
        output = StringIO()
        with redirect_stdout(output):
            c.main()
        lines = output.getvalue().splitlines()
        self.assertIn("first uncapped 79/40 237/160", lines)
        self.assertIn("reference mean literal fraction 7/20", lines)
        self.assertIn("first return literal credit 1 intent met False", lines)
        self.assertIn("oracle-of-three 4 4 86 2/43 1 391/480", lines)
