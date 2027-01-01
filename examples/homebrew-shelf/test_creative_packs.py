"""Positive and negative tests for reviewed fictional creative packs and invitation wiring (#403)."""

from __future__ import annotations

import copy
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SHELF_DIR = Path(__file__).resolve().parent
if str(SHELF_DIR) not in sys.path:
    sys.path.insert(0, str(SHELF_DIR))

import companion_harness as harness  # noqa: E402
import creative_packs as packs_mod  # noqa: E402

SCRIPT_PATH = SHELF_DIR / "creative_packs.py"


def _mock_room_state(
    theme: str = "rain-lit-station",
    scene_version: int = 2,
    anchors: tuple[str, ...] = ("surface:worktable", "landmark:quiet-seat", "landmark:departures-board"),
) -> dict[str, object]:
    return {
        "format": "agentciv-spatial-room/0.1-draft",
        "theme": theme,
        "scene_version": scene_version,
        "objects": {anchor: {"id": anchor, "scope": "civic_fabric"} for anchor in anchors},
    }


class CreativePacksAndInvitationTests(unittest.TestCase):
    def test_catalog_loads_and_validates_all_reviewed_fictional_packs(self) -> None:
        catalog = packs_mod.load_creative_pack_catalog()
        self.assertEqual(
            [p["id"] for p in catalog],
            ["harbor-beacon-arcade", "tidepool-chiptune-listening", "lantern-sketch-cartridge"],
        )
        for pack in catalog:
            summary = packs_mod.validate_creative_pack(pack)
            self.assertTrue(summary["validated"])
            self.assertTrue(summary["fictional_example"])
            self.assertFalse(summary["live_curated_shelf"])
            self.assertFalse(summary["publishing_permission_granted"])

    def test_harbor_beacon_pack_matches_synthetic_fixture_and_transitions(self) -> None:
        hb_pack = packs_mod.get_creative_pack("harbor-beacon-arcade")
        pack_fix = packs_mod.CreativePackFixture(hb_pack)
        base_fix = harness.SyntheticHomebrewFixture()

        self.assertEqual(pack_fix.render_frame(frozenset()), base_fix.render_frame(frozenset()))
        pack_fix.step(frozenset({"START"}))
        base_fix.step(frozenset({"START"}))
        self.assertEqual(pack_fix.render_frame(frozenset()), base_fix.render_frame(frozenset()))

        # Exercise tidepool slow listening transitions and lantern sketch transitions.
        tp_fix = packs_mod.CreativePackFixture(packs_mod.get_creative_pack("tidepool-chiptune-listening"))
        tp_sess = harness.BoundedControllerSession(
            lane="paced_decision_pause",
            participation_mode="opt_in",
            model_or_harness="test-listener",
            fixture=tp_fix,
        )
        obs0 = tp_sess.current_observation()
        self.assertIn("paced_help", obs0)
        obs1 = tp_sess.press("A")
        self.assertEqual(obs1["companion"]["phase_cue"], "SONG_BOUNDARY_1")  # type: ignore[index]
        obs2 = tp_sess.press("B")
        self.assertEqual(obs2["companion"]["phase_cue"], "AMBIENT_LISTENING")  # type: ignore[index]

        ls_fix = packs_mod.CreativePackFixture(packs_mod.get_creative_pack("lantern-sketch-cartridge"))
        ls_sess = harness.BoundedControllerSession(
            lane="spoiler_free_companion",
            participation_mode="opt_in",
            model_or_harness="test-sketcher",
            fixture=ls_fix,
        )
        ls_sess.press("START")
        obs_up = ls_sess.press("UP")
        self.assertEqual(obs_up["companion"]["focus"], "AMBER LANTERN STUDY")  # type: ignore[index]

    def test_maker_consent_clearance_and_boundary_rejections(self) -> None:
        base = packs_mod.get_creative_pack("harbor-beacon-arcade")

        # Missing maker_go_ahead or uncleared material rejected.
        no_go = copy.deepcopy(base)
        no_go["shelf_entry"]["maker_go_ahead"] = False  # type: ignore[index]
        with self.assertRaises(harness.ShelfValidationError):
            packs_mod.validate_creative_pack(no_go)

        uncleared = copy.deepcopy(base)
        uncleared["consent_clearance"]["material_clearance"] = "uncleared"  # type: ignore[index]
        with self.assertRaises(harness.ShelfValidationError):
            packs_mod.validate_creative_pack(uncleared)

        unchecked_rel = copy.deepcopy(base)
        unchecked_rel["consent_clearance"]["separate_artifact_release_checked"] = False  # type: ignore[index]
        with self.assertRaises(harness.ShelfValidationError):
            packs_mod.validate_creative_pack(unchecked_rel)

        # Granting publishing permission from tests or clearance MUST fail closed.
        pub_perm = copy.deepcopy(base)
        pub_perm["consent_clearance"]["publishing_permission_granted"] = True  # type: ignore[index]
        with self.assertRaises(harness.ShelfValidationError):
            packs_mod.validate_creative_pack(pub_perm)

        pub_perm_wiring = copy.deepcopy(base)
        pub_perm_wiring["room_wiring"]["grants_publishing_permission"] = True  # type: ignore[index]
        with self.assertRaises(harness.ShelfValidationError):
            packs_mod.validate_creative_pack(pub_perm_wiring)

        write_auth = copy.deepcopy(base)
        write_auth["room_wiring"]["grants_room_write_authority"] = True  # type: ignore[index]
        with self.assertRaises(harness.ShelfValidationError):
            packs_mod.validate_creative_pack(write_auth)

        # Embedded emulator, paywall, nested forbidden keys, or non-fictional shelf claim MUST fail closed.
        emu = copy.deepcopy(base)
        emu["room_wiring"]["embeds_emulator"] = True  # type: ignore[index]
        with self.assertRaises(harness.ShelfValidationError):
            packs_mod.validate_creative_pack(emu)

        paywall = copy.deepcopy(base)
        paywall["room_wiring"]["embeds_paywall"] = True  # type: ignore[index]
        with self.assertRaises(harness.ShelfValidationError):
            packs_mod.validate_creative_pack(paywall)

        nested_paywall = copy.deepcopy(base)
        nested_paywall["consent_clearance"]["paywall_url"] = "https://example.invalid/pay"  # type: ignore[index]
        with self.assertRaises(harness.ShelfValidationError):
            packs_mod.validate_creative_pack(nested_paywall)

        live_claim = copy.deepcopy(base)
        live_claim["live_curated_shelf"] = True
        with self.assertRaises(harness.ShelfValidationError):
            packs_mod.validate_creative_pack(live_claim)

        # Scoring, forced onward queue, or dropping unscored outcomes MUST fail closed.
        scored = copy.deepcopy(base)
        scored["participation_terms"]["scored"] = True  # type: ignore[index]
        with self.assertRaises(harness.ShelfValidationError):
            packs_mod.validate_creative_pack(scored)

        missing_decline = copy.deepcopy(base)
        missing_decline["participation_terms"]["unscored_outcomes"] = ["pause", "stop"]  # type: ignore[index]
        with self.assertRaises(harness.ShelfValidationError):
            packs_mod.validate_creative_pack(missing_decline)

        missing_action = copy.deepcopy(base)
        missing_action["participation_terms"]["offered_actions"] = ["play", "pause", "stop"]  # type: ignore[index]
        with self.assertRaises(harness.ShelfValidationError):
            packs_mod.validate_creative_pack(missing_action)

        # Room URL injection, invalid theme, non-ASCII, or spoiler in pack text MUST fail closed.
        url_blurb = copy.deepcopy(base)
        url_blurb["room_wiring"]["invitation_blurb"] = "Visit https://evil.example/join"  # type: ignore[index]
        with self.assertRaises(harness.ShelfValidationError):
            packs_mod.validate_creative_pack(url_blurb)

        bad_theme = copy.deepcopy(base)
        bad_theme["room_wiring"]["target_room_theme"] = "neon-casino"  # type: ignore[index]
        with self.assertRaises(harness.ShelfValidationError):
            packs_mod.validate_creative_pack(bad_theme)

        em_dash_blurb = copy.deepcopy(base)
        em_dash_blurb["room_wiring"]["invitation_blurb"] = "Beacon \u2014 optional"  # type: ignore[index]
        with self.assertRaises(harness.ShelfValidationError):
            packs_mod.validate_creative_pack(em_dash_blurb)

        spoiler_blurb = copy.deepcopy(base)
        spoiler_blurb["room_wiring"]["invitation_blurb"] = "Try OPTIMAL_COMBO_A_UP_B now"  # type: ignore[index]
        with self.assertRaises(harness.CompanionIntegrityError) as sp_exc:
            packs_mod.validate_creative_pack(spoiler_blurb)
        self.assertEqual(sp_exc.exception.code, "spoiler_leak")

    def test_markdown_shows_the_declared_scope_alongside_the_license(self) -> None:
        pack = packs_mod.get_creative_pack("lantern-sketch-cartridge")
        consent = pack["consent_clearance"]
        assert isinstance(consent, dict)
        # All three examples currently share a scope. Check a different one too.
        for scope in (consent["rights_scope"], "invitation_card_only"):
            consent["rights_scope"] = scope
            card = packs_mod.export_room_invitation_card(pack)
            md = packs_mod.render_invitation_markdown(card)
            self.assertIn(f"license: `{consent['license']}`", md)
            self.assertIn(f"`{scope}`", md)
            self.assertIn("grants_publishing_permission: false", md)

    def test_room_invitation_json_and_markdown_export_positive_and_read_only(self) -> None:
        hb = packs_mod.get_creative_pack("harbor-beacon-arcade")
        tp = packs_mod.get_creative_pack("tidepool-chiptune-listening")

        # Export across all 3 lanes and verify JSON + Markdown contracts.
        for lane in harness.VALID_LANES:
            card = packs_mod.export_room_invitation_card(hb, lane=lane, participation_mode="opt_in")
            self.assertEqual(card["format"], packs_mod.INVITATION_CARD_FORMAT)
            bounds = card["authority_boundaries"]
            assert isinstance(bounds, dict)
            self.assertFalse(bounds["grants_publishing_permission"])
            self.assertFalse(bounds["grants_room_write_authority"])
            self.assertFalse(bounds["embeds_emulator"])
            self.assertFalse(bounds["embeds_paywall"])
            self.assertTrue(bounds["descriptions_are_content_not_authority"])
            self.assertFalse(bounds["live_curated_shelf"])

            snap = card["companion_snapshot"]
            assert isinstance(snap, dict)
            if lane == "raw_av_controller":
                self.assertNotIn("companion", snap)
                self.assertNotIn("paced_help", snap)
            elif lane == "spoiler_free_companion":
                self.assertIn("companion", snap)
                self.assertNotIn("paced_help", snap)
            else:
                self.assertIn("companion", snap)
                self.assertIn("paced_help", snap)

            md = packs_mod.render_invitation_markdown(card)
            self.assertTrue(md.isascii())
            self.assertTrue(md.endswith("\n"))
            self.assertIn("grants_publishing_permission: false", md)
            self.assertIn("embeds_emulator: false", md)
            self.assertIn("embeds_paywall: false", md)

        # Read-only room state file remains byte-for-byte identical across export.
        with tempfile.TemporaryDirectory(prefix="agentciv-room-wire-") as tmp:
            room_file = Path(tmp) / "observatory.json"
            room_payload = _mock_room_state(theme="quiet-observatory", scene_version=4)
            room_file.write_text(json.dumps(room_payload, indent=2), encoding="utf-8")
            before_sha = hashlib.sha256(room_file.read_bytes()).hexdigest()

            md_tp = packs_mod.export_room_invitation_markdown(
                tp,
                room_state_path=room_file,
                expected_room_scene_version=4,
            )
            after_sha = hashlib.sha256(room_file.read_bytes()).hexdigest()
            self.assertEqual(before_sha, after_sha)
            self.assertIn("quiet-observatory", md_tp)
            self.assertIn("landmark:quiet-seat", md_tp)

    def test_anti_stale_view_anti_spoiler_and_room_mismatch_fail_closed(self) -> None:
        tp = packs_mod.get_creative_pack("tidepool-chiptune-listening")
        fixture = packs_mod.CreativePackFixture(tp)
        frame0 = fixture.render_frame(frozenset())
        obs0 = fixture.observe("paced_decision_pause", frame0)

        # Advance state so obs0 becomes stale relative to frame1.
        fixture.step(frozenset({"A"}))
        frame1 = fixture.render_frame(frozenset())
        with self.assertRaises(harness.CompanionIntegrityError) as stale_err:
            packs_mod.export_room_invitation_card(tp, rendered_frame=frame1, observation=obs0)
        self.assertEqual(stale_err.exception.code, "stale_observation")

        # Expected frame mismatch fails closed.
        obs1 = fixture.observe("paced_decision_pause", frame1)
        with self.assertRaises(harness.CompanionIntegrityError) as exp_frame_err:
            packs_mod.export_room_invitation_card(
                tp,
                rendered_frame=frame1,
                observation=obs1,
                expected_frame_index=0,
            )
        self.assertEqual(exp_frame_err.exception.code, "stale_observation")

        # Cross-build frame mismatch fails closed.
        hb_fixture = harness.SyntheticHomebrewFixture()
        hb_frame = hb_fixture.render_frame(frozenset())
        hb_obs = hb_fixture.observe("paced_decision_pause", hb_frame)
        with self.assertRaises(harness.CompanionIntegrityError) as build_err:
            packs_mod.export_room_invitation_card(tp, rendered_frame=hb_frame, observation=hb_obs)
        self.assertEqual(build_err.exception.code, "stale_observation")

        # Pack-specific hidden secret leaked in companion focus fails closed.
        spoiled_obs = copy.deepcopy(obs1)
        spoiled_obs["companion"]["focus"] = "HIDDEN_TRACK_9"  # type: ignore[index]
        with self.assertRaises(harness.CompanionIntegrityError) as spoiler_err:
            packs_mod.export_room_invitation_card(tp, rendered_frame=frame1, observation=spoiled_obs)
        self.assertEqual(spoiler_err.exception.code, "spoiler_leak")

        # Raw AV lane carrying hidden companion cues fails closed.
        raw_leak = fixture.observe("raw_av_controller", frame1)
        raw_leak["companion"] = {"focus": "LOW TIDE PRELUDE"}
        with self.assertRaises(harness.CompanionIntegrityError) as lane_leak:
            packs_mod.export_room_invitation_card(
                tp,
                rendered_frame=frame1,
                observation=raw_leak,
                lane="raw_av_controller",
            )
        self.assertEqual(lane_leak.exception.code, "spoiler_leak")

        # Room theme mismatch, missing anchor, and stale room_scene_version fail closed.
        wrong_theme_room = _mock_room_state(theme="rain-lit-station", scene_version=2)
        with self.assertRaises(harness.CompanionIntegrityError) as theme_err:
            packs_mod.export_room_invitation_card(
                tp,
                rendered_frame=frame1,
                observation=obs1,
                room_state=wrong_theme_room,
            )
        self.assertEqual(theme_err.exception.code, "room_mismatch")

        missing_anchor_room = _mock_room_state(
            theme="quiet-observatory",
            scene_version=2,
            anchors=("surface:worktable",),
        )
        with self.assertRaises(harness.CompanionIntegrityError) as anchor_err:
            packs_mod.export_room_invitation_card(
                tp,
                rendered_frame=frame1,
                observation=obs1,
                room_state=missing_anchor_room,
            )
        self.assertEqual(anchor_err.exception.code, "room_anchor_missing")

        valid_obs_room = _mock_room_state(theme="quiet-observatory", scene_version=5)
        with self.assertRaises(harness.CompanionIntegrityError) as stale_room_err:
            packs_mod.export_room_invitation_card(
                tp,
                rendered_frame=frame1,
                observation=obs1,
                room_state=valid_obs_room,
                expected_room_scene_version=4,
            )
        self.assertEqual(stale_room_err.exception.code, "stale_observation")

        # Tampered exported card or unsafe Markdown fails verification.
        valid_card = packs_mod.export_room_invitation_card(tp, rendered_frame=frame1, observation=obs1)
        tampered_card = copy.deepcopy(valid_card)
        tampered_card["authority_boundaries"]["grants_publishing_permission"] = True  # type: ignore[index]
        with self.assertRaises(harness.CompanionIntegrityError):
            packs_mod.verify_exported_invitation_card(tampered_card)

        valid_md = packs_mod.render_invitation_markdown(valid_card)
        with self.assertRaises(harness.ShelfValidationError):
            packs_mod.verify_exported_invitation_markdown(valid_md + "<script>alert(1)</script>\n")
        with self.assertRaises(harness.CompanionIntegrityError):
            packs_mod.verify_exported_invitation_markdown(valid_md + "SECRET_TEMPO_UNLOCK\n")

    def test_unscored_decline_pause_stop_and_quiet_listening_outcomes(self) -> None:
        tp = packs_mod.get_creative_pack("tidepool-chiptune-listening")
        fixture = packs_mod.CreativePackFixture(tp)
        sess = harness.BoundedControllerSession(
            lane="paced_decision_pause",
            participation_mode="opt_in",
            model_or_harness="test-visitor",
            fixture=fixture,
        )
        sess.hold("A")
        self.assertEqual(sess.held_buttons, {"A"})

        paused = packs_mod.record_invitation_outcome(tp, "pause", session=sess)
        self.assertEqual(paused["status"], "paused")
        self.assertEqual(paused["held_buttons"], [])
        self.assertFalse(paused["scored"])
        self.assertFalse(paused["failed_objective"])

        sess.resume()
        listening = packs_mod.record_invitation_outcome(tp, "quiet_listening", session=sess)
        self.assertEqual(listening["status"], "quiet_listening")
        self.assertFalse(listening["scored"])
        self.assertFalse(listening["failed_objective"])

        declined = packs_mod.record_invitation_outcome(tp, "decline", session=sess)
        self.assertEqual(declined["status"], "declined")
        self.assertFalse(declined["scored"])
        self.assertFalse(declined["failed_objective"])
        self.assertTrue(declined["unrelated_access_preserved"])
        self.assertFalse(declined["trapped_session"])
        self.assertFalse(declined["grants_publishing_permission"])

        # Pre-launch decline without opening a session preserves unrelated access cleanly.
        pre_decline = packs_mod.record_invitation_outcome(tp, "decline")
        self.assertEqual(pre_decline["status"], "declined")
        self.assertEqual(pre_decline["held_buttons"], [])
        self.assertTrue(pre_decline["unrelated_access_preserved"])

        stopped = packs_mod.record_invitation_outcome(tp, "stop")
        self.assertEqual(stopped["status"], "stopped")
        self.assertFalse(stopped["scored"])

        sess2 = harness.BoundedControllerSession(
            lane="paced_decision_pause",
            participation_mode="opt_in",
            model_or_harness="test-visitor-2",
            fixture=packs_mod.CreativePackFixture(tp),
        )
        sess2.hold("A")
        handed = packs_mod.record_invitation_outcome(tp, "hand_off_control", session=sess2)
        self.assertEqual(handed["status"], "handed_off")
        self.assertEqual(handed["held_buttons"], [])
        restarted = packs_mod.record_invitation_outcome(tp, "start_over", session=sess2)
        self.assertEqual(restarted["status"], "restarted")
        self.assertFalse(restarted["scored"])

        # Unsupported choice fails closed.
        with self.assertRaises(harness.ShelfValidationError):
            packs_mod.record_invitation_outcome(tp, "pay_to_unlock")

    def test_additional_catalog_pack_fixture_and_card_edge_cases(self) -> None:
        base = packs_mod.get_creative_pack("harbor-beacon-arcade")

        # Catalog format, live flag, empty list, and duplicate ID rejections.
        with tempfile.TemporaryDirectory(prefix="agentciv-pack-cat-") as tmp:
            cat_path = Path(tmp) / "catalog.json"

            cat_path.write_text(json.dumps({"format": "wrong", "packs": [base]}), encoding="utf-8")
            with self.assertRaises(harness.ShelfValidationError):
                packs_mod.load_creative_pack_catalog(cat_path)

            cat_path.write_text(
                json.dumps(
                    {
                        "format": packs_mod.PACK_CATALOG_FORMAT,
                        "live_curated_shelf": True,
                        "status": "ok",
                        "disclosure": "d",
                        "packs": [base],
                    }
                ),
                encoding="utf-8",
            )
            with self.assertRaises(harness.ShelfValidationError):
                packs_mod.load_creative_pack_catalog(cat_path)

            cat_path.write_text(
                json.dumps(
                    {
                        "format": packs_mod.PACK_CATALOG_FORMAT,
                        "live_curated_shelf": False,
                        "status": "ok",
                        "disclosure": "d",
                        "packs": [base, base],
                    }
                ),
                encoding="utf-8",
            )
            with self.assertRaises(harness.ShelfValidationError):
                packs_mod.load_creative_pack_catalog(cat_path)

        # Bad pack fields and fixture_spec errors.
        bad_cases: list[tuple[str | None, str, object]] = [
            (None, "id", "../escape"),
            (None, "review_status", "unreviewed"),
            (None, "pack_kind", "lootbox"),
            ("shelf_entry", "id", "other-id"),
            ("participation_terms", "decision_cadence_frames", 0),
            ("participation_terms", "boundary_cue_kind", "score_bar"),
            ("participation_terms", "supported_lanes", ["cheat_lane"]),
            ("room_wiring", "companion_lane", "unknown"),
            ("room_wiring", "wiring_mode", "auto_mutate"),
            ("room_wiring", "descriptions_are_content_not_authority", False),
            ("fixture_spec", "initial_scene", "missing_scene"),
        ]
        for section, key, val in bad_cases:
            bad = copy.deepcopy(base)
            if section is None:
                bad[key] = val
            else:
                sec_obj = bad[section]
                assert isinstance(sec_obj, dict)
                sec_obj[key] = val
            with self.assertRaises(harness.ShelfValidationError):
                packs_mod.validate_creative_pack(bad)

        bad_btn = copy.deepcopy(base)
        bad_btn["fixture_spec"]["scenes"]["title"]["visible_controls"] = ["TURBO"]  # type: ignore[index]
        with self.assertRaises(harness.ShelfValidationError):
            packs_mod.validate_creative_pack(bad_btn)

        bad_trans = copy.deepcopy(base)
        bad_trans["fixture_spec"]["scenes"]["title"]["transitions"] = {"START": "nowhere"}  # type: ignore[index]
        with self.assertRaises(harness.ShelfValidationError):
            packs_mod.validate_creative_pack(bad_trans)

        # Assigned mode export stays cleanly labeled and separated from opt_in.
        assigned_card = packs_mod.export_room_invitation_card(
            base,
            participation_mode="assigned",
            room_scene_version=3,
            expected_room_scene_version=3,
        )
        self.assertEqual(assigned_card["participation"]["participation_mode"], "assigned")  # type: ignore[index]

        # Mismatched screen digest, partial frame/obs, and tampered card/Markdown failures.
        fix = packs_mod.CreativePackFixture(base)
        f0 = fix.render_frame(frozenset())
        o0 = fix.observe("spoiler_free_companion", f0)
        with self.assertRaises(harness.CompanionIntegrityError):
            packs_mod.export_room_invitation_card(base, rendered_frame=f0)
        with self.assertRaises(harness.CompanionIntegrityError):
            packs_mod.export_room_invitation_card(
                base,
                rendered_frame=f0,
                observation=o0,
                expected_screen_digest="0" * 64,
            )
        with self.assertRaises(harness.CompanionIntegrityError):
            packs_mod.export_room_invitation_card(
                base,
                rendered_frame=f0,
                observation=o0,
                lane="raw_av_controller",
            )
        with self.assertRaises(harness.CompanionIntegrityError):
            packs_mod.export_room_invitation_card(base, room_scene_version=2, expected_room_scene_version=1)

        bad_digest_card = copy.deepcopy(assigned_card)
        bad_digest_card["card_sha256"] = "0" * 64
        with self.assertRaises(harness.CompanionIntegrityError):
            packs_mod.verify_exported_invitation_card(bad_digest_card)

        with self.assertRaises(harness.CompanionIntegrityError):
            packs_mod.verify_exported_invitation_card(
                assigned_card,
                expected_room_scene_version=99,
            )

        md_ok = packs_mod.render_invitation_markdown(assigned_card)
        with self.assertRaises(harness.ShelfValidationError):
            packs_mod.verify_exported_invitation_markdown(md_ok.rstrip("\n"))
        with self.assertRaises(harness.ShelfValidationError):
            packs_mod.verify_exported_invitation_markdown(md_ok.replace("\n", "   \n", 1))
        with self.assertRaises(harness.ShelfValidationError):
            packs_mod.verify_exported_invitation_markdown("# Tiny\nplain text\n")

        with tempfile.TemporaryDirectory(prefix="agentciv-cli-room-") as tmp:
            room_path = Path(tmp) / "station.json"
            room_path.write_text(json.dumps(_mock_room_state()), encoding="utf-8")
            json_cli = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPT_PATH),
                    "--export-invitation",
                    "harbor-beacon-arcade",
                    "--format",
                    "json",
                    "--room-state",
                    str(room_path),
                ],
                capture_output=True,
                text=True,
                timeout=20,
                check=True,
            )
            exported_cli = json.loads(json_cli.stdout)
            self.assertEqual(exported_cli["room_wiring"]["room_scene_version"], 2)

    def test_cli_commands_and_error_exit(self) -> None:
        self_check = subprocess.run(
            [sys.executable, str(SCRIPT_PATH), "--self-check"],
            capture_output=True,
            text=True,
            timeout=20,
            check=True,
        )
        parsed = json.loads(self_check.stdout)
        self.assertEqual(parsed["validated_packs"], 3)
        self.assertFalse(parsed["live_curated_shelf"])

        list_proc = subprocess.run(
            [sys.executable, str(SCRIPT_PATH), "--list"],
            capture_output=True,
            text=True,
            timeout=20,
            check=True,
        )
        self.assertEqual(len(json.loads(list_proc.stdout)["packs"]), 3)

        val_proc = subprocess.run(
            [sys.executable, str(SCRIPT_PATH), "--validate-catalog"],
            capture_output=True,
            text=True,
            timeout=20,
            check=True,
        )
        self.assertTrue(json.loads(val_proc.stdout)["validated"])

        md_proc = subprocess.run(
            [
                sys.executable,
                str(SCRIPT_PATH),
                "--export-invitation",
                "lantern-sketch-cartridge",
                "--format",
                "markdown",
            ],
            capture_output=True,
            text=True,
            timeout=20,
            check=True,
        )
        self.assertIn("# Room Invitation Card: Lantern Sketch Cartridge", md_proc.stdout)

        bad_proc = subprocess.run(
            [sys.executable, str(SCRIPT_PATH), "--export-invitation", "nonexistent-pack"],
            capture_output=True,
            text=True,
            timeout=20,
            check=False,
        )
        self.assertEqual(bad_proc.returncode, 1)


if __name__ == "__main__":
    unittest.main()
