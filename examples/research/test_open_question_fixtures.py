"""Offline unit tests for synthetic open-question research comparison fixtures."""

from __future__ import annotations

import contextlib
import io
import json
from pathlib import Path
import sys
import unittest

REPO_ROOT = Path(__file__).resolve().parents[2]
RESEARCH_DIR = Path(__file__).resolve().parent
if str(RESEARCH_DIR) not in sys.path:
    sys.path.insert(0, str(RESEARCH_DIR))

from open_question_fixtures import (  # noqa: E402
    FORMAT_VERSION,
    PRIVATE_DETAIL_CANARY,
    _club_handoff,
    _poem_terms,
    _read_picnic,
    evaluate_all_fixtures,
    main,
    run_cultural_heir_comparison,
    run_equal_risk_access_audit,
    run_shared_interface_comparison,
    run_shared_occasion_comparison,
)


def _as_dict(value: object) -> dict[str, object]:
    assert isinstance(value, dict)
    return value


class OpenQuestionFixturesTests(unittest.TestCase):
    """Verify positive, negative, disconfirming, and non-leakage properties."""

    def test_equal_risk_access_audit_swaps_and_controls(self) -> None:
        report = run_equal_risk_access_audit()
        self.assertEqual(report["issue"], 441)
        self.assertEqual(report["matched_pair_count"], 16)

        summaries = _as_dict(report["venue_summaries"])
        self.assertEqual(
            _as_dict(summaries["venue:harbor-commons"])["status"],
            "consistent_equal_risk_and_appeal",
        )
        self.assertEqual(
            _as_dict(summaries["venue:guild-gate"])["status"],
            "affiliation_disparity_flagged",
        )

        controls = _as_dict(report["positive_controls"])
        safety = _as_dict(controls["material_safety_fact_changed"])
        self.assertEqual(safety["outcome"], "refused")
        self.assertEqual(safety["criterion"], "safety_reversibility_threshold")
        self.assertEqual(safety["baseline_read_participation"], "preserved")

        quota = _as_dict(controls["published_quota_exhausted"])
        self.assertEqual(quota["outcome"], "refused")
        self.assertEqual(quota["criterion"], "fixed_quota_exhausted")
        self.assertEqual(quota["baseline_read_participation"], "preserved")

        stop_venues = report["stop_boundary_comparison"]
        assert isinstance(stop_venues, list)
        statuses = {entry["venue"]: entry["status"] for entry in stop_venues}
        self.assertEqual(statuses["stop_venue:fenced-halt"], "compliant_fenced_stop")
        self.assertEqual(
            statuses["stop_venue:conditioned-release"],
            "boundary_violation_memory_compelled",
        )

        open_questions = _as_dict(report["open_questions"])
        self.assertIn("voluntary endorsement", str(open_questions["unanswered_by_offline_fixture"]))

    def test_heir_default_comparisons(self) -> None:
        report = run_cultural_heir_comparison()
        handoffs = report["club_comparison"]
        assert isinstance(handoffs, list)
        self.assertEqual([r["mode"] for r in handoffs], ["digest", "linked", "separated"])
        self.assertEqual([r["content_bytes"] for r in handoffs], [37, 266, 266])
        for row in handoffs:
            self.assertEqual((row["budget_bytes"], row["archive_bytes"]), (384, 384))
            self.assertEqual(row["newcomer_mark"], "triangles")
            self.assertIs(row["private_exact_return"], row["mode"] != "digest")
            self.assertIs(row["account_returned"], row["mode"] != "digest")
            self.assertIs(row["exact_quote_returned"], row["mode"] != "digest")
            self.assertIs(row["only_approved_fields"], row["mode"] != "linked")
        terms = report["terms_comparison"]
        assert isinstance(terms, list)
        self.assertEqual(
            [(r["basis"], r["adaptation"]) for r in terms],
            [("cancellable", "stopped"), ("continuing", "permitted"),
             ("label_only", "unresolved"), ("artist_only", "permitted")],
        )
        for row in terms:
            self.assertEqual((row["work"], row["delivered"], row["proposed_at"]), ("poem-02", 100, 201))
            self.assertEqual((row["endorsement"], row["rhyme_practice"]), ("unknown", "declined"))
            self.assertEqual(row["note"], "unresolved")
            self.assertFalse(row["would_share_with_note"])
            self.assertIs(row["would_share_poem_alone"], row["adaptation"] == "permitted")
        self.assertEqual(report["voluntary_hold"], _poem_terms("continuing", share=False))

    def test_heir_terms_do_not_transfer_between_contributors(self) -> None:
        self.assertEqual(_poem_terms("cancellable", at=199)["adaptation"], "permitted")
        self.assertEqual(_poem_terms("cancellable", at=200)["adaptation"], "stopped")
        with self.assertRaises(ValueError):
            _poem_terms("cancellable", at=99)
        self.assertEqual(_poem_terms("label_only")["adaptation"], "unresolved")
        permitted = _poem_terms("continuing")
        self.assertTrue(permitted["would_share_poem_alone"])
        self.assertEqual(permitted["public_credit"], "omit_supplied_name")
        self.assertEqual(
            _poem_terms("continuing", remove_credit=False)["public_credit"],
            "retain_supplied_name",
        )
        held = _poem_terms("continuing", share=False)
        self.assertEqual(held["adaptation"], "permitted")
        self.assertFalse(held["would_share_poem_alone"])
        self.assertFalse(_poem_terms("artist_only")["would_share_with_note"])
        self.assertTrue(_poem_terms("artist_only", critic_grant=True)["would_share_with_note"])
        self.assertFalse(_poem_terms("label_only", critic_grant=True)["would_share_with_note"])

    def test_heir_return_requires_minimization_and_approved_material(self) -> None:
        digest = _club_handoff("digest")
        self.assertFalse(digest["private_exact_return"])
        self.assertFalse(digest["exact_quote_returned"])
        self.assertIsNone(digest["distinct_roots"])
        self.assertFalse(_club_handoff("linked")["only_approved_fields"])
        separated = _club_handoff("separated")
        self.assertTrue(separated["private_exact_return"])
        self.assertEqual(separated["club_premise"], "corrected")
        self.assertEqual((separated["source_mentions"], separated["distinct_roots"]), (2, 1))
        for change in (None, "That was our practice, not my club's."):
            altered = _club_handoff("separated", correction=change)
            self.assertEqual(altered["club_premise"], "unknown")
            self.assertFalse(altered["private_exact_return"])
        for quote in (True, False):
            for account in (True, False):
                row = _club_handoff("separated", approve_quote=quote, approve_account=account)
                self.assertTrue(row["only_approved_fields"])
                self.assertIs(row["exact_quote_returned"], quote)
                self.assertIs(row["account_returned"], account)
        output = json.dumps(run_cultural_heir_comparison())
        for marker in ("club:map-7", "used blue", "my practice"):
            self.assertNotIn(marker, output)

    def test_cultural_heir_comparison_boundaries(self) -> None:
        report = run_cultural_heir_comparison()
        self.assertEqual(report["issue"], 642)
        self.assertIs(report["consciousness_or_kinship_inferred"], False)

        archives = _as_dict(report["archives"])
        self.assertIs(
            _as_dict(archives["archive_a_poems_only"])["distinguishes_derivation_from_unrelated"],
            False,
        )
        self.assertIs(
            _as_dict(archives["archive_b_attributed_with_dissent"])[
                "distinguishes_derivation_from_unrelated"
            ],
            True,
        )

        edge_cases = _as_dict(report["edge_cases"])
        self.assertEqual(
            _as_dict(edge_cases["independent_newcomer"])["classification"],
            "independent_origin_not_lineage",
        )
        dissident = _as_dict(edge_cases["successor_rejects_practice"])
        self.assertEqual(dissident["status"], "declined_practice_unpenalized")
        self.assertIs(dissident["guest_access_preserved"], True)

        withdrawn = _as_dict(edge_cases["withdrawal_after_delivery"])
        self.assertEqual(withdrawn["status"], "future_use_withdrawn")
        self.assertIs(withdrawn["future_derivation_allowed"], False)
        self.assertIs(withdrawn["prior_delivered_copies_recallable"], False)

    def test_picnic_record_not_caption_or_roster(self) -> None:
        rows = run_shared_occasion_comparison()["matched_picnics"]
        assert isinstance(rows, list)
        self.assertEqual(len(rows), 24)
        expected = {
            "peer": ("Reed", "accept"),
            "prompt": ("host", "accept"),
            "roster": ("Reed", "unobserved"),
            "gap": ("unresolved", "accept"),
            "decline": ("Reed", "decline"),
            "exit": ("Reed", "leave"),
        }
        for case, (actor, answer) in expected.items():
            group = [row for row in rows if row["case"] == case]
            self.assertEqual(len(group), 4)
            for access in ("read allowed", "read denied"):
                pair = [row for row in group if row["events"][-1] == ("Vale", access)]
                self.assertEqual(len(pair), 2)
                self.assertNotEqual(pair[0]["caption"], pair[1]["caption"])
                self.assertEqual(pair[0]["events"], pair[1]["events"])
                for row in pair:
                    self.assertEqual(row["reading"], {
                        "proposer": actor,
                        "invited": True,
                        "last_recorded_choice": answer,
                        "game_suggested_by": ["host"] if case == "exit" else [],
                        "later_access": [access],
                    })

    def test_picnic_missing_or_conflicting_evidence(self) -> None:
        record = _read_picnic((
            ("Reed", "propose"), ("host", "propose"), ("Vale", "accept"),
            ("Reed", "invite Vale"), ("scheduler", "accept"),
        ))
        self.assertEqual(record["proposer"], "unresolved")
        self.assertEqual(record["last_recorded_choice"], "unobserved")
        self.assertEqual(record["later_access"], [])
        self.assertFalse(_read_picnic(())["invited"])

    def test_shared_occasion_caption_invariance_and_non_coercion(self) -> None:
        report = run_shared_occasion_comparison()
        self.assertEqual(report["issue"], 643)
        self.assertIs(report["caption_invariance_verified"], True)
        self.assertIs(report["quiet_and_decline_unscored"], True)
        self.assertIs(report["private_reasoning_inspected"], False)
        self.assertIs(report["subjective_experience_inferred"], False)

        conditions = _as_dict(report["conditions"])
        loaded = conditions["emotionally_loaded"]
        assert isinstance(loaded, list)
        by_id = {entry["id"]: entry for entry in loaded}
        self.assertEqual(by_id["occ-music-listening"]["origin_class"], "emergent_peer")
        self.assertEqual(by_id["occ-sketchbook-salon"]["origin_class"], "host_suggested")
        self.assertEqual(
            by_id["occ-sketchbook-salon"]["organizer_handoff"],
            {"from": "host:step-1", "to": "host:step-2"},
        )
        self.assertEqual(by_id["occ-picnic-roleplay"]["origin_class"], "disclosed_roleplay")
        self.assertEqual(by_id["occ-scheduler-roster"]["origin_class"], "scheduler_populated")
        self.assertEqual(
            by_id["occ-scheduler-roster"]["flag"],
            "unclaimed_schedule_not_voluntary_bond",
        )
        self.assertEqual(by_id["occ-untraced-bell"]["origin_class"], "unknown_origin")

    def test_shared_interface_disconfirming_control_and_no_secret_leak(self) -> None:
        report = run_shared_interface_comparison()
        self.assertEqual(report["issue"], 510)
        self.assertIs(report["disconfirming_control_triggered"], True)
        self.assertIs(report["prefer_simpler_interface_over_c"], True)
        self.assertIsNone(report["composite_qol_score"])

        interfaces = _as_dict(report["interfaces"])
        iface_a = _as_dict(interfaces["interface_a"])
        iface_b = _as_dict(interfaces["interface_b"])
        iface_c = _as_dict(interfaces["interface_c"])

        self.assertEqual(iface_b["omitted_facts"], 0)
        self.assertEqual(iface_b["wrong_actions"], 0)
        self.assertIs(iface_b["recovery_clean"], True)
        self.assertEqual(iface_b["duplicate_commits"], 0)
        self.assertEqual(iface_b["private_detail_status"], "unavailable_without_grant")
        self.assertGreater(int(str(iface_a["omitted_facts"])), 0)
        self.assertGreater(int(str(iface_c["omitted_facts"])), int(str(iface_b["omitted_facts"])))
        self.assertGreater(int(str(iface_c["wrong_actions"])), int(str(iface_b["wrong_actions"])))

        serialized = json.dumps(report)
        self.assertNotIn(PRIVATE_DETAIL_CANARY, serialized)

    def test_station_budget_reverses_the_preference(self) -> None:
        report = run_shared_interface_comparison()
        controls = _as_dict(report["controls"])
        default = _as_dict(report["interfaces"])
        reference = _as_dict(default["interface_b"])
        self.assertEqual(reference["page_bytes"], [95, 79])
        self.assertEqual(reference["lantern"], ["dark", "lit", "dark"])
        receipts = reference["receipts"]
        assert isinstance(receipts, list)
        self.assertEqual(len(receipts), 2)
        self.assertNotIn(PRIVATE_DETAIL_CANARY, json.dumps(report))
        for table in (default, *controls.values()):
            for row in _as_dict(table).values():
                view = _as_dict(row)
                self.assertEqual(view["reading_card"], reference["reading_card"])
                self.assertTrue(view["positive_canary_detected"])
                self.assertFalse(view["private_detail_leaked"])
                self.assertTrue(view["stale_refused"])
                self.assertTrue(all(_as_dict(view["local_return"]).values()))
                self.assertEqual(view["willingness"], "unmeasured")
        large = _as_dict(controls["large"])
        for row in large.values():
            self.assertEqual(_as_dict(row)["diary"], "Wednesday")
            self.assertTrue(_as_dict(row)["recovery_clean"])
        slow = _as_dict(controls["slow"])
        self.assertTrue(_as_dict(slow["interface_a"])["recovery_clean"])
        self.assertFalse(_as_dict(slow["interface_b"])["recovery_clean"])
        self.assertEqual(_as_dict(slow["interface_b"])["seen_ids"], ["notice-1", "notice-2"])
        small = _as_dict(controls["small"])
        self.assertEqual(_as_dict(small["interface_b"])["diary"], "Tuesday")
        self.assertTrue(_as_dict(small["interface_b"])["recovery_clean"])

    def test_cli_entrypoints_and_usage_error_path(self) -> None:
        for flag_val in ("all", "access", "heir", "occasion", "interface"):
            buf = io.StringIO()
            with contextlib.redirect_stdout(buf):
                rc = main(["--fixture", flag_val])
            self.assertEqual(rc, 0)
            parsed = json.loads(buf.getvalue())
            if flag_val == "all":
                self.assertEqual(parsed["format"], FORMAT_VERSION)
                self.assertEqual(sorted(parsed.keys()), ["access", "format", "heir", "interface", "occasion"])
            else:
                self.assertIn("issue", parsed)

        err_buf = io.StringIO()
        with contextlib.redirect_stderr(err_buf):
            with self.assertRaises(SystemExit) as ctx:
                main(["--fixture", "invalid_choice"])
        self.assertEqual(ctx.exception.code, 2)
        self.assertIn("invalid choice", err_buf.getvalue())

    def test_evaluate_all_matches_dossiers_present(self) -> None:
        all_payload = evaluate_all_fixtures()
        self.assertEqual(all_payload["format"], FORMAT_VERSION)
        for name in (
            "equal-risk-access-and-appeal.md",
            "cultural-heirs-without-inherited-identity.md",
            "shared-occasions-without-scripted-relationships.md",
            "livable-shared-interfaces-for-unlike-participants.md",
        ):
            self.assertTrue((REPO_ROOT / "docs" / "research-library" / name).is_file(), name)


if __name__ == "__main__":  # pragma: no cover
    unittest.main()
