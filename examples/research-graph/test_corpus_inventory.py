"""Editorial inventory tests. No remote discovery or manuscript publication."""
from __future__ import annotations

import json
import unittest

import corpus_inventory as ci


class InventoryTests(unittest.TestCase):
    def test_distinct_questions_and_draft_namespaces(self) -> None:
        files = ci.read_inputs()
        report = ci.inventory(files)
        self.assertEqual(report, ci.inventory(dict(reversed(list(files.items())))))
        methods = report["methods"]
        self.assertEqual(methods["Q06"]["public_record"], "aciv:q:continuity")
        self.assertEqual(methods["Q11"]["public_record"], "aciv:q:continuity")
        self.assertEqual(methods["Q08"]["public_record"], "aciv:q:swarm-independent-sources")
        self.assertIn("working-paper:q08", report["working_papers"])
        self.assertEqual(methods["Q35"]["field"], "Network mathematics")
        self.assertGreaterEqual(report["counts"]["methods"], 35)
        self.assertGreaterEqual(report["counts"]["working_papers"], 32)
        self.assertGreaterEqual(report["counts"]["perspective_prompts"], 62)
        self.assertGreaterEqual(report["counts"]["dossiers"], 17)
        self.assertEqual(report["perspective_prompts"][0]["number"], 1)
        self.assertIn("Ubuntu", report["perspective_prompts"][0]["title"])

    def test_refuse_drift(self) -> None:
        for index, old, new in (
            (0, "#q01)", "#q02)"),
            (0, "PRACTICE.md", "PRACTICEXmd"),
            (1, "### Q08", "### Q35"),
            (3, "(q01-", "(q02-"),
            (6, "public_static_record", "repository_only"),
            (6, "public_static_record", "local_runnable"),
            (1, "### Q08", "### Q99"),
            (2, "2. **Buddhist", "4. **Buddhist"),
            (3, "[q01:", "[q02:"),
            (4, "`draft-unreviewed` |", "`published` |"),
            (4, "`draft-unreviewed` |", "`invalid` |"),
            (6, "methods:Q35", "methods:Q08"),
            (6, "methods:Q35", "methods:Q99"),
        ):
            with self.subTest(old=old, new=new):
                files = ci.read_inputs()
                path = ci.INPUTS[index]
                self.assertIn(old, files[path])
                files[path] = files[path].replace(old, new)
                with self.assertRaises(ValueError):
                    ci.inventory(files)

    def test_repeated_allowlist_or_question(self) -> None:
        for index, key in [(5, "entries"), (6, "questions")]:
            files = ci.read_inputs()
            path = ci.INPUTS[index]
            catalog = json.loads(files[path])
            catalog[key].append(catalog[key][0])
            files[path] = json.dumps(catalog)
            with self.assertRaises(ValueError):
                ci.inventory(files)
