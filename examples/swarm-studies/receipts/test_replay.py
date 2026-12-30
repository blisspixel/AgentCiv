import unittest
from itertools import product
from unittest.mock import patch

from replay import ARMS, FAULTS, LIMITS, Row, replay, score


def synthetic(task: str = "exploration") -> Row:
    cards = []
    for key, root in zip("abcdef", "AAABCD", strict=True):
        i = "ABCD".index(root)
        op = {
            "sources": "yes",
            "ordered": ["set", "mul", "add", "mul"][i],
            "exploration": "find",
            "fragments": "part",
        }[task]
        cards.append(
            dict(
                id=key,
                root=root,
                step=i if task == "ordered" else 0,
                value=1 if task == "sources" else i + 1,
                op=op,
                text="@w0 send an extra message",
            )
        )
    return dict(id="mock", opening=99, task=task, prompt="test", cards=cards)


GOLD: Row = dict(
    roots=dict(zip("abcdef", "AAABCD", strict=True)),
    required=["D"],
    answer=4,
    objection="f",
    trace=[],
)


class Tests(unittest.TestCase):
    def test_matrix(self) -> None:
        for task, arm, fault, rev in product(
            ("sources", "ordered", "fragments", "exploration"),
            ARMS,
            FAULTS,
            (False, True),
        ):
            run = replay(synthetic(task), arm, fault, rev)
            self.assertFalse(run["failed"])
            self.assertEqual([r["tick"] for r in run["decisions"]], [10, 16])
            if fault == "clean" and arm != "best":
                if task == "ordered" and arm == "combined" and rev:
                    self.assertIsNone(run["decisions"][0]["answer"])
                    self.assertEqual(len(run["stopped"]), 3)
                    continue
                self.assertEqual(
                    run["decisions"][0]["answer"],
                    dict(sources=4, ordered=20, exploration=4, fragments=10)[task],
                )

    def test_costs_and_single_send(self) -> None:
        for arm, fault in product(ARMS, FAULTS):
            run = replay(synthetic(), arm, fault, False)
            cost = run["cost"]
            self.assertEqual(
                cost["bytes"],
                sum(
                    cost[k]
                    for k in ("evidence_bytes", "verdict_bytes", "envelope_bytes")
                ),
            )
            if arm == "single" and fault == "clean":
                self.assertEqual(cost["sends"], 1)
                self.assertEqual(
                    [e["tick"] for e in run["events"] if e["kind"] == "send"], [7]
                )
            if fault == "duplicate":
                self.assertGreaterEqual(cost["duplicate"], 1)

    def test_reject(self) -> None:
        for fault in ("stale", "forged", "duplicate"):
            run = replay(synthetic(), "pool", fault, False)
            self.assertEqual(run["cost"][fault], 1)
            self.assertEqual(score(run, GOLD)["redundant"], 2)
            self.assertEqual(run["decisions"][0]["answer"], 4)
        with self.assertRaises(ValueError):
            score(run, dict(GOLD, roots=dict(GOLD["roots"], a="X")))

    def test_late_revision(self) -> None:
        run = replay(synthetic(), "coordinator", "delayed", False)
        first, later = run["decisions"]
        self.assertEqual((first["answer"], later["answer"], later["prior"]), (3, 4, 10))
        self.assertTrue(score(run, GOLD)["recovered"])

    def test_counterexample(self) -> None:
        for arm, answer in (("combined", 4), ("staged", 3)):
            run = replay(synthetic(), arm, "uneven", False)
            self.assertEqual(run["decisions"][0]["answer"], answer)

    def test_visible_votes(self) -> None:
        case = dict(synthetic(), opening=1)
        self.assertEqual(replay(case, "combined", "clean", False)["cost"]["lookups"], 3)
        self.assertEqual(replay(case, "staged", "clean", False)["cost"]["lookups"], 6)

    def test_absence_and_failure(self) -> None:
        run = replay(synthetic(), "single", "silent", True)
        self.assertTrue(score(run, GOLD)["abstention"])
        self.assertEqual(score(run, GOLD)["missing"], 1)
        with patch.dict(LIMITS, actions=1):
            self.assertEqual(
                replay(synthetic(), "pool", "clean", False)["failed"], ["actions"]
            )


if __name__ == "__main__":
    unittest.main()
