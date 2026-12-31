"""Editorial inventory tests. No remote discovery or manuscript publication."""
from __future__ import annotations

import json
import re
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch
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

    def test_missing_perspectives_and_index_rows(self) -> None:
        for index, pattern, replacement in [
            (2, r"^62\. \*\*.*", ""),
            (2, r"(?s)^62\. .*", ""),
            (2, r"^ +- \*Research question:\*.*", ""),
            (2, r"^ +- \*Research question:\*.*", "   - *Research question:* "),
            (3, r"\(q01-[a-z0-9-]+\.md\)", "(q01-absent-target.md)"),
            (3, r"^\| \[q01:.*", ""),
            (4, r"^\| \[.*draft-unreviewed.*", ""),
            (4, r"^\| \[.*`reviewed` \|.*", ""),
        ]:
            with self.subTest(pattern=pattern, replacement=replacement):
                files = ci.read_inputs()
                key = ci.INPUTS[index]
                files[key], hits = re.subn(pattern, replacement, files[key], count=1, flags=re.M)
                self.assertEqual(hits, 1)
                with self.assertRaises(ValueError):
                    ci.inventory(files)

    def test_swapped_public_sources(self) -> None:
        files = ci.read_inputs()
        key = ci.INPUTS[5]
        library = json.loads(files[key])
        a, b = library["entries"][:2]
        a["source"], b["source"] = b["source"], a["source"]
        files[key] = json.dumps(library)
        with self.assertRaisesRegex(ValueError, "source and slug"):
            ci.inventory(files)

    def test_membership_never_opens_or_reports_unindexed_manuscripts(self) -> None:
        with TemporaryDirectory() as tmp:
            folder = Path(tmp)
            name = "q01-fixture.md"
            target = folder / name
            pattern = r"[qr]\d+-[a-z0-9-]+\.md"
            (folder / "README.md").touch()
            target.write_bytes(b"\xff")
            with patch.object(Path, "open", side_effect=AssertionError):
                ci.check_members(folder, pattern, {name})
            extra = folder / "q02-unlisted.md"
            extra.touch()
            with self.assertRaises(ValueError) as error:
                ci.check_members(folder, pattern, {name})
            self.assertNotIn(extra.name, str(error.exception))
            extra.unlink()
            target.unlink()
            with self.assertRaises(ValueError):
                ci.check_members(folder, pattern, {name})
            target.mkdir()
            with self.assertRaisesRegex(ValueError, "invalid manuscript target"):
                ci.check_members(folder, pattern, {name})
