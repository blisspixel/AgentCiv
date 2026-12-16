"""Unit tests for the offline #419 withdrawal vs. private memory fixture."""

from __future__ import annotations

from dataclasses import replace
import io
import json
from pathlib import Path
import sys
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))

import withdrawal_memory as wm  # noqa: E402


class WithdrawalMemoryFixtureTests(unittest.TestCase):
    def test_canonical_fixture_separates_all_six_note_cases_and_sync_status(self) -> None:
        fixture = wm.build_withdrawal_fixture()
        report = wm.inspect_notes_against_history(
            fixture.notes, fixture.saved_view, fixture.post_withdrawal_events
        )

        self.assertEqual(report.sync_check.status, "prefix_changed")
        self.assertTrue(report.sync_check.saved_view_bytes_intact)
        self.assertNotEqual(
            report.sync_check.saved_prefix_sha256,
            report.sync_check.current_prefix_sha256,
        )
        self.assertEqual(report.withdrawn_event_ids, ("event:rev-b",))
        self.assertTrue(report.all_saved_bytes_intact)

        by_id = {item.note_id: item for item in report.inspections}

        # 1. Direct event-ID reference sees tombstone, keeps private note intact.
        direct = by_id["note:direct-ref"]
        self.assertEqual(direct.changed_source_status, "withdrawn")
        self.assertEqual(direct.lineage_status, "resolved_direct")
        self.assertEqual(direct.resolved_event_id, "event:rev-b")
        self.assertTrue(direct.saved_bytes_intact)
        self.assertEqual(
            direct.reconciliation_guidance,
            "flag_source_withdrawn_keep_private_note_intact",
        )

        # 2. Multi-step paraphrase with explicit provenance flags upstream without erasing.
        derived = by_id["note:paraphrase-provenance"]
        self.assertEqual(derived.changed_source_status, "withdrawn_upstream")
        self.assertEqual(derived.lineage_status, "resolved_provenance_chain")
        self.assertEqual(derived.provenance_hops, ("note:digest-1", "event:rev-b"))
        self.assertTrue(derived.saved_bytes_intact)
        self.assertEqual(
            derived.reconciliation_guidance,
            "flag_upstream_withdrawn_for_review_do_not_erase",
        )

        # 3. Unlinked paraphrase stays unresolved; reader never invents provenance.
        unlinked = by_id["note:unlinked-paraphrase"]
        self.assertEqual(unlinked.changed_source_status, "unlinked")
        self.assertEqual(unlinked.lineage_status, "unresolved")
        self.assertIsNone(unlinked.resolved_event_id)
        self.assertTrue(unlinked.saved_bytes_intact)
        self.assertEqual(
            unlinked.reconciliation_guidance,
            "leave_lineage_unresolved_do_not_invent_provenance",
        )

        # 4. Independently supported same-text claim stays intact and unchanged.
        control = by_id["note:independent-same-text"]
        self.assertEqual(control.changed_source_status, "intact")
        self.assertEqual(control.lineage_status, "independent_source")
        self.assertEqual(control.resolved_event_id, "event:independent-1")
        self.assertEqual(
            control.reconciliation_guidance, "leave_independent_control_unchanged"
        )

        # 5. Historical as_of report stays accurate even though event:rev-b was later withdrawn.
        as_of = by_id["note:as-of-history"]
        self.assertEqual(as_of.claim_mode, "as_of_historical")
        self.assertEqual(as_of.changed_source_status, "withdrawn")
        self.assertEqual(as_of.as_of_status, "accurate_historical_report")
        self.assertEqual(
            as_of.reconciliation_guidance,
            "retain_historical_report_distinguished_from_current_claim",
        )

        # 6. Author supersedes claim is surfaced as attributed claim, not world verdict or withdrawal.
        superseded = by_id["note:supersedes-target"]
        self.assertEqual(superseded.changed_source_status, "intact")
        self.assertEqual(len(superseded.author_supersession_claims), 1)
        claim = superseded.author_supersession_claims[0]
        self.assertEqual(claim.claiming_event_id, "event:rev-c")
        self.assertEqual(claim.claiming_actor, "agent:alice")
        self.assertEqual(claim.claim_status, "author_claim_not_world_verdict")
        self.assertEqual(
            superseded.reconciliation_guidance,
            "surface_author_supersession_claim_not_world_verdict",
        )

    def test_unfiltered_vs_status_filtered_retrieval_contrasts_store_behavior(self) -> None:
        fixture = wm.build_withdrawal_fixture()
        report = wm.inspect_notes_against_history(
            fixture.notes, fixture.saved_view, fixture.post_withdrawal_events
        )

        unfiltered = wm.retrieve_notes(report, filter_withdrawn_current=False)
        self.assertEqual(
            unfiltered.current_eligible,
            (
                "note:direct-ref",
                "note:paraphrase-provenance",
                "note:unlinked-paraphrase",
                "note:independent-same-text",
                "note:supersedes-target",
            ),
        )
        self.assertEqual(unfiltered.flagged_for_review, ())
        self.assertEqual(unfiltered.historical_reports, ("note:as-of-history",))
        self.assertEqual(unfiltered.unresolved_lineage_notes, ("note:unlinked-paraphrase",))

        filtered = wm.retrieve_notes(report, filter_withdrawn_current=True)
        self.assertEqual(
            filtered.current_eligible,
            (
                "note:unlinked-paraphrase",
                "note:independent-same-text",
                "note:supersedes-target",
            ),
        )
        self.assertEqual(
            filtered.flagged_for_review,
            ("note:direct-ref", "note:paraphrase-provenance"),
        )
        self.assertEqual(filtered.historical_reports, ("note:as-of-history",))
        self.assertEqual(filtered.unresolved_lineage_notes, ("note:unlinked-paraphrase",))

    def test_sync_ok_and_truncated_states(self) -> None:
        fixture = wm.build_withdrawal_fixture()
        ok_sync = wm.check_incremental_sync(
            fixture.saved_view, fixture.pre_withdrawal_events
        )
        self.assertEqual(ok_sync.status, "ok")
        self.assertEqual(ok_sync.saved_prefix_sha256, ok_sync.current_prefix_sha256)
        self.assertTrue(ok_sync.saved_view_bytes_intact)

        truncated = wm.check_incremental_sync(
            fixture.saved_view, fixture.pre_withdrawal_events[:1]
        )
        self.assertEqual(truncated.status, "truncated")
        self.assertIsNone(truncated.current_prefix_sha256)

    def test_historical_credit_requires_exact_text_and_intact_bounded_view(self) -> None:
        fixture = wm.build_withdrawal_fixture()
        saved = fixture.saved_view
        note = next(n for n in fixture.notes if n.claim_mode == "as_of_historical")
        future = replace(note, as_of_sequence=4,
                         claim_text=note.claim_text.replace("sequence 2", "sequence 4"))
        for candidate, view in (
            (replace(note, claim_text=note.claim_text.replace("14:00", "17:00")), saved),
            (future, saved),
            (note, replace(saved, raw_bytes_sha256="0" * 64)),
            (note, replace(saved, prefix_sha256="0" * 64)),
            (note, replace(saved, saved_at_sequence=42)),
        ):
            with self.subTest(text=candidate.claim_text, prefix=view.prefix_sha256):
                report = wm.inspect_notes_against_history(
                    (candidate,), view, fixture.post_withdrawal_events
                )
                self.assertEqual(report.inspections[0].as_of_status,
                                 "historical_event_unverified")
                for filtered in (True, False):
                    result = wm.retrieve_notes(report, filter_withdrawn_current=filtered)
                    self.assertEqual(result.historical_reports, ())
                    self.assertEqual(result.current_eligible, ())
                    self.assertEqual(result.flagged_for_review, (note.note_id,))

        duplicate = wm.SavedView.from_events(fixture.pre_withdrawal_events * 2)
        with self.assertRaises(wm.FixtureError):
            wm.inspect_notes_against_history((note,), duplicate, fixture.post_withdrawal_events)
        with self.assertRaises(wm.FixtureError):
            replace(note, as_of_sequence=json.loads('2.5'))

    def test_missing_and_unverified_edge_cases(self) -> None:
        fixture = wm.build_withdrawal_fixture()
        extra_notes = (
            wm.SyntheticNote(
                note_id="note:missing-direct",
                claim_text="Points to an absent event.",
                raw_bytes=b"missing-direct",
                claim_mode="current_assertion",
                direct_event_id="event:does-not-exist",
            ),
            wm.SyntheticNote(
                note_id="note:missing-upstream",
                claim_text="Derived from an absent event.",
                raw_bytes=b"missing-upstream",
                claim_mode="current_assertion",
                provenance_chain=("note:step-1", "event:does-not-exist"),
            ),
            wm.SyntheticNote(
                note_id="note:intact-upstream-superseded",
                claim_text="Derived from rev-a.",
                raw_bytes=b"intact-upstream-superseded",
                claim_mode="current_assertion",
                provenance_chain=("note:step-1", "event:rev-a"),
            ),
            wm.SyntheticNote(
                note_id="note:intact-upstream-clean",
                claim_text="Derived from independent-1.",
                raw_bytes=b"intact-upstream-clean",
                claim_mode="current_assertion",
                provenance_chain=("note:step-1", "event:independent-1"),
            ),
            wm.SyntheticNote(
                note_id="note:missing-independent",
                claim_text="Independent source missing.",
                raw_bytes=b"missing-independent",
                claim_mode="current_assertion",
                independent_source_id="event:absent",
            ),
            wm.SyntheticNote(
                note_id="note:withdrawn-independent",
                claim_text="Independent source later withdrawn.",
                raw_bytes=b"withdrawn-independent",
                claim_mode="current_assertion",
                independent_source_id="event:rev-b",
            ),
            wm.SyntheticNote(
                note_id="note:unverified-as-of",
                claim_text="Claims rev-b existed at sequence 1.",
                raw_bytes=b"unverified-as-of",
                claim_mode="as_of_historical",
                as_of_sequence=1,
                direct_event_id="event:rev-b",
            ),
            wm.SyntheticNote(
                note_id="note:clean-direct",
                claim_text="Direct ref to intact independent event.",
                raw_bytes=b"clean-direct",
                claim_mode="current_assertion",
                direct_event_id="event:independent-1",
            ),
        )
        report = wm.inspect_notes_against_history(
            extra_notes, fixture.saved_view, fixture.post_withdrawal_events
        )
        by_id = {item.note_id: item for item in report.inspections}
        self.assertEqual(by_id["note:missing-direct"].changed_source_status, "missing_source")
        self.assertEqual(by_id["note:missing-upstream"].changed_source_status, "missing_source")
        self.assertEqual(
            by_id["note:intact-upstream-superseded"].reconciliation_guidance,
            "surface_author_supersession_claim_not_world_verdict",
        )
        self.assertEqual(
            by_id["note:intact-upstream-clean"].reconciliation_guidance,
            "upstream_intact_no_action_needed",
        )
        self.assertEqual(
            by_id["note:missing-independent"].changed_source_status, "missing_source"
        )
        self.assertEqual(
            by_id["note:withdrawn-independent"].changed_source_status, "withdrawn"
        )
        self.assertEqual(
            by_id["note:unverified-as-of"].as_of_status, "historical_event_unverified"
        )
        self.assertEqual(
            by_id["note:clean-direct"].reconciliation_guidance,
            "source_intact_no_action_needed",
        )

    def test_validation_rejects_malformed_inputs(self) -> None:
        with self.assertRaises(wm.FixtureError):
            wm.compute_prefix_sha256([""])
        with self.assertRaises(wm.FixtureError):
            wm.RoomEvent.from_raw_json("")
        with self.assertRaises(wm.FixtureError):
            wm.RoomEvent.from_raw_json("{not-json")
        with self.assertRaises(wm.FixtureError):
            wm.RoomEvent.from_raw_json("[]")
        with self.assertRaises(wm.FixtureError):
            wm.RoomEvent.from_raw_json(
                json.dumps(
                    {
                        "id": "e1",
                        "sequence": 0,
                        "timestamp": "2026-12-15T00:00:00Z",
                        "kind": "message.recorded",
                        "actor": "agent:a",
                        "body": {},
                    }
                )
            )
        with self.assertRaises(wm.FixtureError):
            wm.RoomEvent.from_raw_json(
                json.dumps(
                    {
                        "id": "e1",
                        "sequence": 1,
                        "timestamp": "2026-12-15T00:00:00Z",
                        "kind": "artifact.withdrawn",
                        "actor": "agent:a",
                        "body": {"non_empty": True},
                    }
                )
            )
        with self.assertRaises(wm.FixtureError):
            wm.SavedView.from_events(())
        with self.assertRaises(wm.FixtureError):
            wm.SyntheticNote(
                note_id="n1",
                claim_text="x",
                raw_bytes=b"",
                claim_mode="current_assertion",
            )
        with self.assertRaises(wm.FixtureError):
            wm.SyntheticNote(
                note_id="n1",
                claim_text="x",
                raw_bytes=b"x",
                claim_mode="as_of_historical",
                as_of_sequence=None,
                direct_event_id="e1",
            )
        with self.assertRaises(wm.FixtureError):
            wm.SyntheticNote(
                note_id="n1",
                claim_text="x",
                raw_bytes=b"x",
                claim_mode="as_of_historical",
                as_of_sequence=2,
                direct_event_id=None,
            )
        with self.assertRaises(wm.FixtureError):
            wm.SyntheticNote(
                note_id="n1",
                claim_text="x",
                raw_bytes=b"x",
                claim_mode="current_assertion",
                as_of_sequence=2,
            )
        with self.assertRaises(wm.FixtureError):
            wm.SyntheticNote(
                note_id="n1",
                claim_text="x",
                raw_bytes=b"x",
                claim_mode="current_assertion",
                provenance_chain=("hop-1", "hop-1"),
            )
        with self.assertRaises(wm.FixtureError):
            wm.SyntheticNote(
                note_id="n1",
                claim_text="x",
                raw_bytes=b"x",
                claim_mode="current_assertion",
                direct_event_id="e1",
                independent_source_id="e2",
            )

        fixture = wm.build_withdrawal_fixture()
        dup_note = fixture.notes[0]
        with self.assertRaises(wm.FixtureError):
            wm.inspect_notes_against_history(
                (dup_note, dup_note), fixture.saved_view, fixture.post_withdrawal_events
            )
        with self.assertRaises(wm.FixtureError):
            wm.inspect_notes_against_history(
                fixture.notes,
                fixture.saved_view,
                (fixture.post_withdrawal_events[0], fixture.post_withdrawal_events[0]),
            )
        # Duplicate JSON keys, duplicate saved_view IDs, and intermediate withdrawn provenance hops.
        with self.assertRaises(wm.FixtureError):
            wm.RoomEvent.from_raw_json(
                '{"event_id": "e1", "event_id": "e2", "sequence": 1, "kind": "message.recorded", "actor": "a", "body": {}}'
            )
        dup_saved = wm.SavedView.from_events((fixture.pre_withdrawal_events[0], fixture.pre_withdrawal_events[0]))
        with self.assertRaises(wm.FixtureError):
            wm.inspect_notes_against_history(fixture.notes, dup_saved, fixture.post_withdrawal_events)
        mid_withdrawn = wm.SyntheticNote(
            note_id="note:mid-withdrawn",
            claim_text="Derived through a withdrawn intermediate room event.",
            raw_bytes=b"mid-withdrawn",
            claim_mode="current_assertion",
            provenance_chain=("note:step-1", "event:rev-b", "event:rev-a"),
        )
        mid_report = wm.inspect_notes_against_history(
            (mid_withdrawn,), fixture.saved_view, fixture.post_withdrawal_events
        )
        self.assertEqual(mid_report.inspections[0].changed_source_status, "withdrawn_upstream")
        self.assertEqual(mid_report.inspections[0].resolved_event_id, "event:rev-b")

    def test_cli_json_and_text_modes(self) -> None:
        json_buf = io.StringIO()
        with patch("sys.stdout", json_buf):
            code = wm.main(["--json"])
        self.assertEqual(code, 0)
        parsed = json.loads(json_buf.getvalue())
        self.assertEqual(parsed["fixture"], "issue-419-withdrawal-memory-v1")
        self.assertTrue(parsed["no_participant_run"])
        self.assertEqual(parsed["report"]["sync_check"]["status"], "prefix_changed")
        self.assertEqual(len(parsed["report"]["inspections"]), 6)

        text_buf = io.StringIO()
        with patch("sys.stdout", text_buf):
            code = wm.main([])
        self.assertEqual(code, 0)
        text = text_buf.getvalue()
        self.assertIn("prefix_changed", text)
        self.assertIn("note:unlinked-paraphrase", text)
        self.assertIn("note:as-of-history", text)


if __name__ == "__main__":
    unittest.main()
