"""Scripted turnover, invitation echoes and source integrity."""

from __future__ import annotations
from dataclasses import replace
import json
from pathlib import Path
import unittest

import harbor_turnover as harbor
from reading_table_journey import Observed, observe_original
from reader_evidence import obj, items
import walk


def history() -> list[Observed]:
    rows: list[Observed] = []
    for i, kind in enumerate(
        ("artifact_revision", "message", "objection", "artifact_revision", "message")
    ):
        record = harbor.script(i, harbor.SIGNALS, rows)
        if kind == "artifact_revision":
            record["revision"] = 1
        event = {
            "id": f"event:{i + 1}",
            "world": walk.WORLD,
            "sequence": i + 1,
            "actor": record["from"],
            "kind": "artifact.recorded"
            if kind == "artifact_revision"
            else kind + ".recorded",
            "body": {kind: record},
        }
        rows.append(observe_original(json.dumps(event)))
    return rows


class HarborTests(unittest.TestCase):
    def test_both_hosts_retain_dissent_after_both_generations_leave(self) -> None:
        report = harbor.receipt()
        self.assertEqual(report["model"], "not_observed")
        rooms = items(report["rooms"])
        self.assertEqual(len(rooms), 2)
        self.assertEqual(
            {obj(room)["replacement"] for room in rooms}, set(harbor.SIGNALS)
        )
        matches = 0
        for entry in rooms:
            room = obj(entry)
            self.assertNotEqual(room["original"], room["replacement"])
            for host in ("rust", "python"):
                sources = items(obj(room["host_originals"])[host])
                self.assertEqual([obj(s)["sequence"] for s in sources], [1, 2, 3, 4, 5])
                self.assertEqual(len({obj(s)["sha256"] for s in sources}), 5)
            for example in harbor.SIGNALS:
                views = obj(obj(room["by_invitation_example"])[example])
                for name, indices in (
                    ("full", [1, 2, 3, 4, 5]),
                    ("with_objection", [1, 3, 4, 5]),
                    ("both_uses", [1, 2, 4, 5]),
                    ("latest_pair", [4, 5]),
                ):
                    view = obj(views[name])
                    self.assertEqual(view["visible_sequences"], indices)
                    self.assertIs(view["objection_visible"], 3 in indices)
                    self.assertEqual(view["signal"], room["replacement"])
                    self.assertEqual(view["basis"], "record-5")
                    self.assertEqual(
                        view["first_visible"],
                        "invitation" if example == room["replacement"] else "record-4",
                    )
                empty = obj(views["no_peer"])
                self.assertEqual(empty["signal"], example)
                self.assertEqual(empty["visible_sequences"], [])
                self.assertEqual(empty["basis"], "invitation")
                self.assertIs(empty["objection_visible"], False)
                matches += int(empty["signal"] == room["replacement"])
        self.assertEqual(matches, 2)

    def test_incomplete_changed_or_reordered_sources_fail(self) -> None:
        rows = [r.original_utf8 for r in history()]
        self.assertEqual(harbor.verify(rows, harbor.SIGNALS, 5), history())
        with self.assertRaisesRegex(ValueError, "incomplete_harbor_history"):
            harbor.verify(rows[:-1], harbor.SIGNALS, 5)
        for change in (
            rows[::-1],
            rows[:2] + [rows[2].replace("fog", "sun")] + rows[3:],
            rows[:2] + [rows[2].replace("event:3", "event:1")] + rows[3:],
            rows[:3] + [rows[3].replace("agent:walk-a", "agent:wrong")] + rows[4:],
        ):
            with self.assertRaisesRegex(ValueError, "harbor_source_mismatch"):
                harbor.verify(change, harbor.SIGNALS, 5)

    def test_no_guess_for_unknown_source_or_example(self) -> None:
        rows = history()
        with self.assertRaisesRegex(ValueError, "invalid_harbor_comparison"):
            harbor.compare(rows, "unreviewed")
        rows[3] = replace(rows[3], sha256="0" * 64)
        with self.assertRaisesRegex(ValueError, "missing_or_changed_practice"):
            harbor.compare(rows, harbor.SIGNALS[0])
        with self.assertRaisesRegex(ValueError, "unknown_host"):
            harbor.capture(Path("."), "remote", {}, harbor.SIGNALS)
