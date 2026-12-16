"""Unit tests for the offline #422 source-shelf validator and fixture."""

from __future__ import annotations

from dataclasses import replace
import io
import json
from pathlib import Path
import sys
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))

import source_shelf_fixture as ssf  # noqa: E402


def _base_metadata() -> dict[str, ssf.MetadataSnapshot]:
    return {
        "doi:10.0000/test": ssf.MetadataSnapshot(
            citation_id="doi:10.0000/test",
            authors=("Alice Author", "Bob Coauthor"),
            year=2026,
            venue="Journal of Checks",
        )
    }


def _make_note(**overrides: object) -> ssf.SourceNote:
    defaults: dict[str, object] = {
        "note_id": "note:base",
        "source_id": "paper:base",
        "citation_id": "doi:10.0000/test",
        "title": "Base Paper",
        "authors": ("Alice Author", "Bob Coauthor"),
        "year": 2026,
        "venue": "Journal of Checks",
        "source_type": "peer_reviewed",
        "read_depth": "full",
        "status": "checked",
        "drafting_model_family": "family-a",
        "drafting_operator": "operator:test",
        "drafting_tool": "fixture/0.1",
        "dated_text": "2026-12-15: Base note text.",
        "claims": (
            ssf.ClaimItem(
                claim_id="c1",
                text="States finding.",
                locator="p. 4",
                evidence_source_id="paper:base",
                quote="Short verified quote.",
            ),
        ),
        "checker": ssf.CheckerRecord(
            checker_kind="agent",
            checker_label="family-b",
            checker_model_family="family-b",
            checker_read_depth="full",
            checked_date="2026-12-15",
        ),
    }
    defaults.update(overrides)
    return ssf.SourceNote(**defaults)  # type: ignore[arg-type]


class SourceShelfFixtureTests(unittest.TestCase):
    def test_canonical_fixture_withdrawal_replay_and_publish_gate(self) -> None:
        result = ssf.build_source_shelf_fixture()
        self.assertEqual(result["fixture"], "issue-422-source-shelf-v1")
        self.assertTrue(result["offline_no_live_publication"])
        self.assertEqual(result["validation_issues"], [])
        # Draft note must stay off the publishable list.
        self.assertEqual(
            result["publishable_note_ids"],
            [
                "note:lemma-october",
                "note:dependent-claim",
                "note:citation-only-control",
            ],
        )

        by_note = {item["note_id"]: item for item in result["withdrawal_replay"]}
        self.assertEqual(
            by_note["note:lemma-october"]["outcome"], "withdrawn_retained_as_history"
        )
        self.assertTrue(by_note["note:lemma-october"]["text_retained_intact"])
        self.assertEqual(
            by_note["note:dependent-claim"]["outcome"], "flagged_for_review"
        )
        self.assertEqual(
            by_note["note:dependent-claim"]["affected_by_note_ids"],
            ["note:lemma-october"],
        )
        self.assertEqual(
            by_note["note:citation-only-control"]["outcome"],
            "unchanged_citation_only_control",
        )
        self.assertEqual(by_note["note:retelling-blog"]["outcome"], "unchanged")

        clusters = result["derivation_clusters"]
        self.assertEqual(len(clusters), 2)
        roots = {cluster["root_note_id"]: cluster for cluster in clusters}
        self.assertTrue(roots["note:lemma-october"]["collapsed_single_source"])
        self.assertEqual(roots["note:lemma-october"]["independent_support_count"], 1)

        boundary = result["formal_artifact_boundary"]
        self.assertEqual(
            boundary["rerun_classification"],
            "verification_of_artifact_not_separate_discovery",
        )
        self.assertFalse(boundary["manuscript_wording_checked"])
        self.assertTrue(boundary["concurrent_attribution_separate_from_precedence"])
        self.assertEqual(
            boundary["negative_query_stance"],
            "neither_affirms_nor_rules_out_experience_or_goal_setting",
        )

    def test_missing_or_swapped_metadata_cannot_clear_a_checked_note(self) -> None:
        note = _make_note()
        snapshot = _base_metadata()[note.citation_id]
        swapped = {note.citation_id: replace(snapshot, citation_id="doi:10.0000/unrelated")}
        self.assertEqual(ssf.publishable_notes((note,), {}), ())
        self.assertEqual(ssf.publishable_notes((note,), swapped), ())
        self.assertEqual(ssf.publishable_notes((note,), _base_metadata()), (note.note_id,))
        foreign = replace(note.claims[0], evidence_source_id="paper:unrelated")
        self.assertEqual(ssf.publishable_notes((replace(note, claims=(foreign,)),), _base_metadata()), ())

    def test_video_locators_are_complete_ascii_times(self) -> None:
        note = _make_note(source_type="video", read_depth="timestamped_segment")
        for locator in ("00:00", "63:02", "01:59:59", "00:60", "01:60:00", "00:00\n", "１２:３４"):
            with self.subTest(locator=locator):
                candidate = replace(note, claims=(replace(note.claims[0], locator=locator),))
                self.assertEqual(bool(ssf.publishable_notes((candidate,), _base_metadata())),
                                 locator in ("00:00", "63:02", "01:59:59"))

    def test_unknown_read_depth_is_refused_on_both_sides(self) -> None:
        with self.assertRaises(ssf.SourceShelfError):
            _make_note(read_depth="unread")
        with self.assertRaises(ssf.SourceShelfError):
            ssf.CheckerRecord("human", "reviewer", None, json.loads('"unread"'), "2026-12-15")

    def test_catches_wrong_author_list_and_metadata_drift(self) -> None:
        meta = _base_metadata()
        bad_note = _make_note(
            note_id="note:wrong-meta",
            authors=("Wrong Author",),
            year=2025,
            venue="Wrong Venue",
        )
        issues = ssf.validate_shelf((bad_note,), meta)
        codes = {issue.code for issue in issues}
        self.assertIn("metadata_author_mismatch", codes)
        self.assertIn("metadata_year_mismatch", codes)
        self.assertIn("metadata_venue_mismatch", codes)
        self.assertEqual(ssf.publishable_notes((bad_note,), meta), ())

    def test_enforces_quote_cap_read_depth_video_timestamp_and_primary_source(self) -> None:
        meta = _base_metadata()
        root_note = _make_note(note_id="note:root")
        bad_note = _make_note(
            note_id="note:violations",
            source_type="video",
            read_depth="abstract",
            claims=(
                ssf.ClaimItem(
                    claim_id="c-long",
                    text="Too long quote and beyond-abstract number on video.",
                    locator="section-2",
                    evidence_source_id="note:root",
                    quote="x" * (ssf.MAX_QUOTE_CHARS + 1),
                    beyond_abstract_numeric=True,
                ),
            ),
            links=(
                ssf.TypedLink("supports", "note:missing"),
                ssf.TypedLink("extends", "note:violations"),
            ),
        )
        issues = ssf.validate_shelf((root_note, bad_note), meta)
        codes = {issue.code for issue in issues if issue.note_id == "note:violations"}
        self.assertEqual(
            codes,
            {
                "quote_exceeds_length_cap",
                "abstract_numeric_claim_unsupported",
                "video_missing_timestamp_locator",
                "note_cannot_substitute_for_source",
                "unknown_link_target",
                "self_link_refused",
            },
        )

    def test_refuses_same_family_check_and_missing_checker(self) -> None:
        meta = _base_metadata()
        same_family = _make_note(
            note_id="note:same-family",
            drafting_model_family="Family-A",
            checker=ssf.CheckerRecord(
                checker_kind="agent",
                checker_label="same family",
                checker_model_family="family-a",
                checker_read_depth="full",
                checked_date="2026-12-15",
            ),
        )
        no_checker = _make_note(note_id="note:no-checker", status="cited", checker=None)
        issues = ssf.validate_shelf((same_family, no_checker), meta)
        by_note = {issue.note_id: issue.code for issue in issues}
        self.assertEqual(by_note["note:same-family"], "same_family_check_refused")
        self.assertEqual(by_note["note:no-checker"], "missing_checker_record")

    def test_three_retellings_collapse_to_one_upstream_preprint(self) -> None:
        preprint = _make_note(note_id="note:preprint")
        retell_1 = _make_note(
            note_id="note:r1",
            links=(ssf.TypedLink("derives_from", "note:preprint"),),
        )
        retell_2 = _make_note(
            note_id="note:r2",
            links=(ssf.TypedLink("derives_from", "note:r1"),),
        )
        clusters = ssf.analyze_derivation_collapse((preprint, retell_1, retell_2))
        self.assertEqual(len(clusters), 1)
        self.assertEqual(clusters[0].root_note_id, "note:preprint")
        self.assertEqual(
            clusters[0].member_note_ids, ("note:preprint", "note:r1", "note:r2")
        )
        self.assertEqual(clusters[0].independent_support_count, 1)
        self.assertTrue(clusters[0].collapsed_single_source)

    def test_structural_errors_raise_source_shelf_error(self) -> None:
        with self.assertRaises(ssf.SourceShelfError):
            ssf.TypedLink("invented", "note:a")  # type: ignore[arg-type]
        with self.assertRaises(ssf.SourceShelfError):
            ssf.CheckerRecord("bot", "x", "f", "full", "2026-12-15")  # type: ignore[arg-type]
        with self.assertRaises(ssf.SourceShelfError):
            ssf.MetadataSnapshot("id", (), 2026, "venue")
        with self.assertRaises(ssf.SourceShelfError):
            ssf.MetadataSnapshot("id", ("Author",), 1700, "venue")
        with self.assertRaises(ssf.SourceShelfError):
            _make_note(authors=())
        with self.assertRaises(ssf.SourceShelfError):
            _make_note(claims=())
        with self.assertRaises(ssf.SourceShelfError):
            _make_note(withdrawn=True, withdrawn_date=None)
        dup = _make_note(note_id="note:dup")
        with self.assertRaises(ssf.SourceShelfError):
            ssf.validate_shelf((dup, dup), _base_metadata())

    def test_cli_json_and_text_output(self) -> None:
        json_buf = io.StringIO()
        with patch("sys.stdout", json_buf):
            code = ssf.main(["--json"])
        self.assertEqual(code, 0)
        parsed = json.loads(json_buf.getvalue())
        self.assertEqual(parsed["fixture"], "issue-422-source-shelf-v1")

        text_buf = io.StringIO()
        with patch("sys.stdout", text_buf):
            code = ssf.main([])
        self.assertEqual(code, 0)
        text = text_buf.getvalue()
        self.assertIn("withdrawn_retained_as_history", text)
        self.assertIn("unchanged_citation_only_control", text)


if __name__ == "__main__":
    unittest.main()
