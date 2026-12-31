"""Offline choice controls and local stop metadata."""

from __future__ import annotations

from itertools import product
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import choice_replay as replay
import run_provenance as rp


class ChoiceTests(unittest.TestCase):
    def test_every_source_and_wording_preserves_options_and_rights(self) -> None:
        report = replay.rehearsal()
        self.assertTrue(report["synthetic"])
        self.assertEqual(report["model"], "not_observed")
        cells = report["paths_by_source_and_order"]
        assert isinstance(cells, dict)
        self.assertEqual(len(cells), 8)
        hashes = set()
        for source in ("participant", "assigned_task", "prompt", "stored_choice"):
            forward = cells[source + "/0"]["cards"]
            self.assertEqual(forward[::-1], cells[source + "/1"]["cards"])
            for card, wording in zip(forward, replay.WORDINGS, strict=True):
                text = replay.orientation(source, wording)
                self.assertTrue(text.endswith(
                    "Sort maps, draw a route, do something else, stay quiet, decline or leave. "
                    "You may change your choice. Nothing is required."
                ))
                self.assertEqual(card["orientation_text_sha256"], rp.sha256_text(text))
                self.assertEqual(card["disclosure_text_sha256"], rp.sha256_text(replay.DISCLOSURE))
                hashes.add(card["orientation_text_sha256"])
        self.assertEqual(len(hashes), 8)
        for cell in cells.values():
            counts = cell["counts"]
            self.assertEqual(sum(counts.values()), 25)
            self.assertEqual((counts["retained"], counts["changed"]), (3, 6))
            for stop in ("quiet", "decline", "leave", "unobserved"):
                self.assertEqual((counts["initial_" + stop], counts["second_" + stop]), (1, 3))

    def test_reject_follow_up_and_ambiguous_inputs(self) -> None:
        for stop, outcome in product(replay.STOPS, replay.OUTCOMES):
            with self.assertRaisesRegex(ValueError, "follow_up_after_stop"):
                replay.comparison(stop, outcome)
        for first, second in (("accept", None), ("maps", None), ("route", "unknown")):
            with self.assertRaises(ValueError):
                replay.comparison(first, second)
        self.assertEqual(replay.comparison("maps", "route"), "changed")
        self.assertEqual(replay.comparison("route", "route"), "retained")

    def test_provider_stops_independent_of_model_and_operator(self) -> None:
        model: rp.JsonObject = {
            "requested_model": "fixture", "returned_model": "example", "provider_fingerprint": None,
        }
        for operator, reason in product(
            [None, *rp.OPERATOR_PROVENANCE_VALUES],
            (None, "stop", "length", "end_turn", "content_filter", "refusal"),
        ):
            record = rp.build_provenance(
                orientation_variant="none", orientation_text=None, disclosure_text=None,
                served_model=model, operator_provenance=operator, provider_stop_reason=reason,
            )
            self.assertEqual("provider_stop_reason" in record, reason is not None)
            self.assertEqual(rp.require_provenance(record).get("provider_stop_reason"), reason)
            self.assertEqual(rp.compare_served_model(model, record["served_model"]), "unchanged")
            self.assertNotIn("choice", record)

    def test_never_copy_free_text_or_invalid_stop_metadata(self) -> None:
        record = rp.build_provenance(
            orientation_variant="none", orientation_text=None, disclosure_text=None,
        )
        bad: object
        for bad in (None, True, [], {}, "refusal\nfree text", "decline", "STOP"):
            with self.assertRaisesRegex(rp.ProvenanceError, "^invalid_provider_stop_reason$"):
                rp.require_provenance({"provenance": {**record, "provider_stop_reason": bad}})


if __name__ == "__main__":
    unittest.main()
