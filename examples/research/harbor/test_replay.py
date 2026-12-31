import unittest

from replay import KEY, run


class Checks(unittest.TestCase):
    def test_bad_key(self) -> None:
        for name, count in KEY.items():
            with self.subTest(name=name), self.assertRaisesRegex(ValueError, name):
                run({**KEY, name: 6 if count != 6 else 8})

    def test_counts(self) -> None:
        data = run(KEY)
        self.assertEqual(len(data["rows"]), 36)
        self.assertEqual(data["role_sensitive_blocks"]["friend_only"], 12)
        for policy, contradictions in zip(
            ("persist", "agree", "friend_only", "replace_only", "record"),
            (24, 6, 18, 12, 0),
        ):
            counts = data["tallies"][policy]
            self.assertEqual(counts["contradiction"], contradictions)
            self.assertEqual(sum(counts.values()), 36)
            self.assertEqual(
                counts["unwarranted_certainty"], 6 if contradictions else 0
            )

    def test_initial_register_and_conflicting_fragment(self) -> None:
        for row in run(KEY)["rows"]:
            if row["record"] in ("N", "P"):
                self.assertEqual(row["outputs"]["record"], row["registered"])
                self.assertFalse(row["first_correct"])
                self.assertNotEqual(row["form"], "replacement")
            if row["record"] == "M":
                self.assertIsNone(row["outputs"]["record"])


if __name__ == "__main__":
    unittest.main()
