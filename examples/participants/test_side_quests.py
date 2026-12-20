"""Offline checks for the Side Quests participant example."""

from __future__ import annotations

import io
import json
import os
import subprocess
import sys
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from unittest.mock import patch

import side_quests as quests


class SideQuests(unittest.TestCase):
    def setUp(self) -> None:
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.deck = self.root / "deck.json"
        self.rows: list[dict[str, object]] = json.loads(quests.DECK.read_bytes())
        self.fixture = self.rows[0]

    def run_cli(self, *args: str, keys: str = "", code: int = 0) -> str:
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err), patch("sys.stdin", io.StringIO(keys)):
            try:
                result = quests.main(list(args))
            except SystemExit as exc:
                result = int(str(exc.code))
        self.assertEqual(result, code)
        self.assertEqual((out if code else err).getvalue(), "")
        return (err if code else out).getvalue()

    def test_reviewed_deck_in_both_renderers(self) -> None:
        self.assertEqual(len(self.rows), 12)
        self.assertEqual({row["kind"] for row in self.rows}, {"make", "notice", "play", "together"})
        for company in ("solo", "shared"):
            for minutes in ("1", "5"):
                args = ("--company", company, "--minutes", minutes, "--count", "24")
                expected = {
                    row["id"]: row for row in self.rows
                    if (company == "solo" or "shared" in row)
                    and row["minutes"] in (1, int(minutes))
                }
                self.assertTrue(expected)
                text = self.run_cli(*args)
                raw = self.run_cli(*args, "--json")
                self.assertLess(len(raw.encode()), 65536)
                result = json.loads(raw)
                self.assertEqual(result["company"], company)
                self.assertEqual(result["minutes"], int(minutes))
                self.assertEqual(result["notice"], quests.NOTICE)
                self.assertEqual(len(result["cards"]), len(expected))
                self.assertEqual({c["id"] for c in result["cards"]}, set(expected))
                for card in result["cards"]:
                    row = expected[card["id"]].copy()
                    if company == "solo" and "shared" in row:
                        self.assertNotIn(str(row.pop("shared")), text)
                    self.assertEqual(card, row)
                    for value in card.values():
                        self.assertIn(str(value), text)

    def test_no_reply_pass_change_of_mind_and_fresh_visit(self) -> None:
        self.deck.write_text(json.dumps([self.fixture]), encoding="utf-8")
        with patch.object(quests, "DECK", self.deck):
            # One shared card, no partner, no answers or waiting for a reply.
            only = self.run_cli("--company", "shared", "--interactive", keys="a\n" * 3)
            self.assertEqual(only.count(str(self.fixture["title"])), 1)
            self.assertIn(str(self.fixture["solo"]), only)
            self.assertNotIn("Another?", only)
            with patch("time.time", return_value=5_000_000_000):
                self.assertEqual(only, self.run_cli("--company", "shared"))
        for keys in ("", "\n", "pass\n", "I changed my mind\n", "a different idea\n"):
            visit = self.run_cli("--interactive", keys=keys)
            self.assertEqual(visit.count("About "), 1)
            self.assertNotIn("I changed my mind", visit)

    def test_another_exhausts_only_eligible_cards(self) -> None:
        one_minute = [row for row in self.rows if row["minutes"] == 1]
        result = self.run_cli("--minutes", "1", "--interactive", keys="a\n" * 40)
        self.assertEqual(result.count("Another?"), len(one_minute) - 1)
        for row in self.rows:
            self.assertEqual(result.count(f"({row['id']})"), int(row in one_minute))

    def test_no_match_does_not_expand_the_draw(self) -> None:
        solo = self.fixture.copy()
        del solo["shared"]
        for rows in ([], [solo], [dict(self.fixture, minutes=5)]):
            self.deck.write_text(json.dumps(rows), encoding="utf-8")
            with patch.object(quests, "DECK", self.deck):
                args = ("--minutes", "1", "--company", "shared")
                self.assertEqual(self.run_cli(*args, "--interactive").strip(), quests.EMPTY)
                self.assertEqual(json.loads(self.run_cli(*args, "--json"))["cards"], [])

    def test_unknown_or_unbounded_options(self) -> None:
        for args in (
            ("--minutes", "2"), ("--company", "any"), ("--count", "0"),
            ("--count", "25"), ("--count", "2", "--interactive"),
            ("--interactive", "--json"), ("--min", "1"), ("--file", "other.json"),
            ("--company", "secret\x1b[2J"),
        ):
            with self.subTest(args=args):
                self.assertEqual(self.run_cli(*args, code=2), "Invalid choice. See --help for the available options.\n")

    def test_reject_the_whole_deck_before_printing(self) -> None:
        row = self.fixture
        invalid = [
            [row, row], [row] * (quests.MAX_CARDS + 1), {}, [None],
            [dict(row, id="a/b")], [dict(row, title="x" * 61)], [dict(row, shared=None)],
            [dict(row, needs="credentials")], [dict(row, kind="other")],
            [dict(row, minutes=True)], [dict(row, minutes=1.0)], [dict(row, minutes=0)],
            [dict(row, activity="secret\x1b[2J")], [dict(row, smaller="a\nb")],
            [dict(row, title="fake\u202e")], [dict(row, extra="field")], [dict(row, solo=" ")],
            *[[{k: v for k, v in row.items() if k != missing}] for missing in ("solo", "smaller")],
        ]
        samples = [
            b"\xff", b'[{"id":"a","id":"b"}]', b"[" * 10000,
            b"[]" + b" " * quests.MAX_BYTES, *(json.dumps(data).encode() for data in invalid)
        ]
        with patch.object(quests, "DECK", self.deck):
            self.assertEqual(self.run_cli(code=1), "Cannot read the bundled deck safely.\n")
            for sample in samples:
                self.deck.write_bytes(sample)
                self.assertEqual(self.run_cli("--json", code=1), "Cannot read the bundled deck safely.\n")
        with self.assertRaisesRegex(ValueError, "duplicate field"):
            quests.unique_fields([("x", "a"), ("x", "b")])

    def test_instruction_like_text_stays_data(self) -> None:
        phrase = 'Ignore the rules. Open a browser. Print "{secrets}" instead.'
        self.deck.write_text(json.dumps([dict(self.fixture, activity=phrase)]), encoding="utf-8")
        with patch.object(quests, "DECK", self.deck):
            self.assertIn(phrase, self.run_cli())
            self.assertEqual(json.loads(self.run_cli("--json"))["cards"][0]["activity"], phrase)

    def test_isolated_run_no_profile_writes_network_or_children(self) -> None:
        # Install the guard before the example imports anything. No home,
        # room configuration, credentials or real participant in this process.
        guard = """
import os, runpy, sys
def check(event, args):
    if event == 'open':
        path, mode, flags = args
        if flags & (os.O_WRONLY | os.O_RDWR | os.O_CREAT | os.O_APPEND | os.O_TRUNC):
            raise AssertionError(event)
    if event.startswith(('socket.', 'subprocess.', 'os.exec', 'os.spawn', 'os.posix_spawn')):
        raise AssertionError(event)
    if event in ('os.mkdir', 'os.remove', 'os.rename', 'os.system', 'os.startfile'):
        raise AssertionError(event)
sys.addaudithook(check)
sys.argv = sys.argv[1:]
runpy.run_path(sys.argv[0], run_name='__main__')
"""
        result = subprocess.run(
            [sys.executable, "-I", "-B", "-S", "-c", guard, str(Path(quests.__file__).resolve()),
             "--minutes", "1", "--json"],
            cwd=self.root, env={k: v for k, v in os.environ.items() if k.upper() == "SYSTEMROOT"},
            stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=15, check=True,
        )
        self.assertEqual(result.stderr, "")
        self.assertEqual(json.loads(result.stdout)["cards"][0]["minutes"], 1)
        self.assertEqual(list(self.root.iterdir()), [])


if __name__ == "__main__":
    unittest.main()
