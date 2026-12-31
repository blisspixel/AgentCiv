"""Offline cross-checks for the draft evidence comparison."""
from __future__ import annotations

from contextlib import redirect_stdout
from io import StringIO
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import claim_trace as trace


class ClaimTraceTests(unittest.TestCase):
    def test_one_trial_and_one_direct_test_of_deference(self) -> None:
        result = trace.report(trace.ROOT, [])
        self.assertEqual(result["editorial_status"], "draft")
        self.assertEqual(result["independent_comparison_reviews"], 0)
        self.assertEqual(result["input_state"], "matched")
        self.assertEqual((result["distinct_works"], result["distinct_editions"]), (3, 5))
        self.assertEqual(set(result["evidence"]), {"F1", "F2", "F3", "L", "D", "S", "A"})
        trial = {r["Edition"] for r in result["evidence"].values() if r["Work"] == "trial"}
        self.assertEqual(trial, {f"arXiv:2503.17473v{i}" for i in range(1, 4)})
        self.assertEqual(result["claims"]["precision"]["roles"]["Qualifies"], ["D", "F3"])
        self.assertEqual(result["claims"]["timing"]["roles"]["Supports"], ["F2"])
        behavior = result["claims"]["behavior"]
        self.assertEqual(behavior["direct_work_ids"], ["advice"])
        self.assertEqual(behavior["roles"]["Context"], ["S"])
        self.assertEqual(behavior["roles"]["Challenges"], ["A"])
        self.assertEqual(result["evidence"]["A"]["Edition"], "PMC12104094.2")
        self.assertIn("Fig. 1C", result["evidence"]["A"]["Read depth and locator"])

    def test_change_impacts_follow_the_edition_and_all_roles(self) -> None:
        for key, affected in [
            ("F1", ["timing"]),
            ("F2", ["timing", "precision"]),
            ("F3", ["timing", "precision"]),
            ("L", ["timing", "precision"]),
            ("D", ["timing", "precision"]),
            ("A", ["behavior"]),
            ("S", ["rating", "behavior"]),
        ]:
            with self.subTest(key=key):
                changed = trace.report(trace.ROOT, ["--revised", key])
                self.assertEqual(changed["input_state"], "needs_review")
                self.assertEqual(changed["withheld_claims"], affected)
                self.assertNotIn(key, changed["evidence"])
                self.assertTrue(set(affected).isdisjoint(changed["claims"]))
        for kind, key in [("--withdrawn", "advice"), ("--added", "behavior")]:
            partial = trace.report(trace.ROOT, [kind, key])
            self.assertEqual(partial["withheld_claims"], ["behavior"])
            self.assertNotIn("A", partial["evidence"])
            self.assertIn("S", partial["evidence"])
        rest = trace.report(trace.ROOT, ["--withdrawn", "trial"])
        self.assertEqual(rest["withheld_claims"], ["timing", "precision"])
        self.assertEqual(set(rest["evidence"]), {"S", "A"})
        self.assertEqual((rest["distinct_works"], rest["distinct_editions"]), (2, 2))
        self.assertEqual(trace.report(trace.ROOT, [])["withheld_claims"], [])

    def test_reject_unknown_notices_without_echo(self) -> None:
        for args in [["private-marker"], ["--revised", "private-marker"],
                     ["--withdrawn", "private-marker"], ["--added", "private-marker"]]:
            self.assert_held(args)

    def assert_held(self, args: list[str]) -> None:
        with redirect_stdout(StringIO()) as out:
            self.assertEqual(trace.main(args), 1)
        self.assertEqual(json.loads(out.getvalue()), {"input_state": "needs_review", "usage": trace.USAGE})

    def test_recheck_catalog_before_reading_and_hold_stale_inputs(self) -> None:
        with TemporaryDirectory() as temp:
            root = Path(temp).resolve()
            for rel in [trace.SOURCE, trace.GUIDE, "website/research-library.json"]:
                file = root / rel
                file.parent.mkdir(parents=True, exist_ok=True)
                file.write_bytes(trace.read(trace.ROOT, rel).replace(b"\n", b"\r\n"))
            library = root / "website/research-library.json"
            catalog = json.loads(library.read_bytes())
            catalog["entries"].reverse()
            library.write_text(json.dumps(catalog), encoding="utf-8")
            expected = trace.report(trace.ROOT, [])
            with patch.object(trace, "ROOT", root):
                with redirect_stdout(StringIO()) as out:
                    self.assertEqual(trace.main([]), 0)
                self.assertEqual(json.loads(out.getvalue()), expected)
                for source in [root / trace.GUIDE, root / trace.SOURCE]:
                    before = source.read_bytes()
                    source.write_bytes(before + b"private-marker")
                    self.assert_held([])
                    source.write_bytes(before)
                entries = catalog["entries"]
                chosen = next(e for e in entries if e["slug"] == trace.SLUG)
                others = [e for e in entries if e is not chosen]
                for broken in [others, entries + [chosen], others + [dict(chosen, source="private-marker")],
                               others + [dict(chosen, reviewed=None)]]:
                    library.write_text(json.dumps(dict(catalog, entries=broken)), encoding="utf-8")
                    with patch.object(trace, "read", side_effect=AssertionError("opened text")):
                        self.assert_held([])
                for version in [True, "1", 2]:
                    library.write_text(json.dumps(dict(catalog, schema_version=version)), encoding="utf-8")
                    self.assert_held([])
                library.write_text('{"entries":[],"private-marker":0,"private-marker":1}', encoding="utf-8")
                self.assert_held([])
                library.unlink()
                self.assert_held([])
                library.mkdir()
                self.assert_held([])
