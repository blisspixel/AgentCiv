"""Tests for curated homebrew shelf gates and companion harness (#403)."""

from __future__ import annotations

import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import companion_harness as harness  # noqa: E402

SCRIPT_PATH = Path(__file__).resolve().parent / "companion_harness.py"


def _sample_entry() -> dict[str, object]:
    return {
        "id": "harbor-beacon",
        "title": "Harbor Beacon",
        "maker_go_ahead": True,
        "cleared_material": True,
        "exact_build_receipt": {
            "repo": "https://github.com/example/harbor-beacon",
            "commit_or_tag": "v1.0.0",
            "artifact_sha256": "a" * 64,
        },
        "human_playthrough": {
            "observer": "human-player-1",
            "date": "2026-12-20",
            "notes": "Completed title and beacon pier scene on controller.",
            "feeling_note": "Relaxed pacing with clear sound cues.",
        },
        "opt_in_agent_playthrough": {
            "observer": "opt-in-agent-1",
            "date": "2026-12-20",
            "notes": "Navigated using spoiler-free companion lane and exited cleanly.",
            "feeling_note": "Focus and available control cues stayed consistent with screen.",
        },
        "known_limits": "Single controller only; NTSC timing fixture.",
        "start_stop_instructions": "Press START to open pier; press pause or close window to stop.",
        "hardware_emulator_support": "Verified on local emulator and reference cartridge check.",
        "source_build_url": "https://github.com/example/harbor-beacon#build",
    }


class HomebrewShelfCompanionTests(unittest.TestCase):
    def test_shelf_entry_validation_gates(self) -> None:
        valid = _sample_entry()
        res = harness.validate_shelf_catalog([valid])
        self.assertEqual(len(res), 1)
        self.assertEqual(res[0]["id"], "harbor-beacon")

        # Duplicate ID rejected.
        with self.assertRaises(harness.ShelfValidationError):
            harness.validate_shelf_catalog([valid, valid])

        # Missing maker go-ahead, unauthorized ROM, or global scores rejected.
        bad_consent = dict(valid, maker_go_ahead=False)
        with self.assertRaises(harness.ShelfValidationError):
            harness.validate_shelf_entry(bad_consent)

        bad_rom = dict(valid, rom_url="https://example.com/cart.nes")
        with self.assertRaises(harness.ShelfValidationError):
            harness.validate_shelf_entry(bad_rom)

        ok_rom = dict(valid, rom_url="https://example.com/cart.nes", rom_release_authorized=True)
        self.assertTrue(harness.validate_shelf_entry(ok_rom)["validated"])

        bad_scores = dict(valid, global_scores=True)
        with self.assertRaises(harness.ShelfValidationError):
            harness.validate_shelf_entry(bad_scores)

        bad_perm = dict(valid, publishing_permission_from_test=True)
        with self.assertRaises(harness.ShelfValidationError):
            harness.validate_shelf_entry(bad_perm)

        nested_bad = dict(valid, metadata={"nested": {"paywall": True}})
        with self.assertRaises(harness.ShelfValidationError):
            harness.validate_shelf_entry(nested_bad)

        agent_run = valid["opt_in_agent_playthrough"]
        assert isinstance(agent_run, dict)
        same_observer = dict(
            valid,
            opt_in_agent_playthrough={**agent_run, "observer": " human-player-1 "},
        )
        with self.assertRaises(harness.ShelfValidationError):
            harness.validate_shelf_entry(same_observer)

    def test_three_lanes_bounded_pad_and_voluntary_stop_semantics(self) -> None:
        raw_sess = harness.BoundedControllerSession(
            lane="raw_av_controller",
            participation_mode="opt_in",
            model_or_harness="test-a",
        )
        obs_raw = raw_sess.current_observation()
        self.assertNotIn("companion", obs_raw)
        self.assertNotIn("paced_help", obs_raw)

        comp_sess = harness.BoundedControllerSession(
            lane="spoiler_free_companion",
            participation_mode="opt_in",
            model_or_harness="test-a",
        )
        obs_comp = comp_sess.current_observation()
        self.assertIn("companion", obs_comp)
        self.assertNotIn("paced_help", obs_comp)

        paced_sess = harness.BoundedControllerSession(
            lane="paced_decision_pause",
            participation_mode="opt_in",
            model_or_harness="test-a",
        )
        obs_paced = paced_sess.current_observation()
        self.assertIn("paced_help", obs_paced)

        # Held buttons clear unconditionally on pause and disconnect.
        comp_sess.hold("A")
        self.assertIn("A", comp_sess.held_buttons)
        comp_sess.pause()
        self.assertEqual(comp_sess.held_buttons, set())
        comp_sess.resume()
        comp_sess.hold("B")
        comp_sess.disconnect()
        self.assertEqual(comp_sess.held_buttons, set())
        self.assertEqual(comp_sess.metrics.completion_state, "no_result")

        # Unknown button counts mapping error; oversized wait rejects fail-closed.
        raw_sess.press("TURBO")
        self.assertEqual(raw_sess.metrics.mapping_errors, 1)
        with self.assertRaises(ValueError):
            raw_sess.wait_frames(harness.MAX_WAIT_FRAMES + 1)

        with self.assertRaises(ValueError):
            harness.BoundedControllerSession(
                lane="unknown_lane",
                participation_mode="opt_in",
                model_or_harness="test-a",
            )
        with self.assertRaises(ValueError):
            harness.BoundedControllerSession(
                lane="raw_av_controller",
                participation_mode="forced",
                model_or_harness="test-a",
            )

        # Paused and disconnected presses record uncertainty and missed inputs safely.
        paused_sess = harness.BoundedControllerSession(
            lane="raw_av_controller",
            participation_mode="opt_in",
            model_or_harness="test-p",
        )
        paused_sess.pause()
        paused_sess.press("START")
        self.assertEqual(paused_sess.metrics.state_uncertainty_count, 1)
        paused_sess.disconnect()
        paused_sess.press("START")
        self.assertEqual(paused_sess.metrics.missed_inputs, 1)
        paused_sess.wait_frames(1)

        # Calm listening and leaving are complete unscored outcomes.
        quiet_sess = harness.BoundedControllerSession(
            lane="spoiler_free_companion",
            participation_mode="opt_in",
            model_or_harness="test-quiet",
        )
        quiet_sess.press("B")
        quiet_sess.sit_and_listen(4)
        leave_receipt = quiet_sess.leave("paused_for_music")
        self.assertEqual(leave_receipt["status"], "complete_voluntary")
        self.assertEqual(leave_receipt["failed_objective"], False)

    def test_planted_stale_and_spoiler_views_fail_closed(self) -> None:
        fixture = harness.SyntheticHomebrewFixture()
        rendered = fixture.render_frame(frozenset())
        valid_obs = fixture.observe("spoiler_free_companion", rendered)
        harness.verify_companion_observation(rendered, valid_obs)

        # Planted stale observation (advanced screen vs old frame_index / digest).
        fixture.step(frozenset({"START"}))
        newer_rendered = fixture.render_frame(frozenset())
        with self.assertRaises(harness.CompanionIntegrityError) as stale_exc:
            harness.verify_companion_observation(newer_rendered, valid_obs)
        self.assertEqual(stale_exc.exception.code, "stale_observation")

        # Planted spoiler observation containing hidden off-screen state token.
        spoiled_obs = fixture.observe("spoiler_free_companion", newer_rendered)
        comp = spoiled_obs["companion"]
        assert isinstance(comp, dict)
        comp["phase_cue"] = "SECRET_GALE_7"
        with self.assertRaises(harness.CompanionIntegrityError) as spoiler_exc:
            harness.verify_companion_observation(newer_rendered, spoiled_obs)
        self.assertEqual(spoiler_exc.exception.code, "spoiler_leak")

        # Wrong visible controls mismatch also caught as spoiler_leak.
        spoiled_controls = fixture.observe("spoiler_free_companion", newer_rendered)
        comp2 = spoiled_controls["companion"]
        assert isinstance(comp2, dict)
        comp2["available_controls"] = ["A", "DOWN", "SELECT"]
        with self.assertRaises(harness.CompanionIntegrityError) as ctrl_exc:
            harness.verify_companion_observation(newer_rendered, spoiled_controls)
        self.assertEqual(ctrl_exc.exception.code, "spoiler_leak")

        # Lane leakage, build mismatch, and caption/focus mismatches fail closed.
        raw_with_comp = fixture.observe("raw_av_controller", newer_rendered)
        raw_with_comp["companion"] = {"focus": "PIER LANTERN UNLIT"}
        with self.assertRaises(harness.CompanionIntegrityError) as raw_leak:
            harness.verify_companion_observation(newer_rendered, raw_with_comp)
        self.assertEqual(raw_leak.exception.code, "spoiler_leak")

        sf_with_paced = fixture.observe("spoiler_free_companion", newer_rendered)
        sf_with_paced["paced_help"] = {"paused_for_decision": True}
        with self.assertRaises(harness.CompanionIntegrityError) as paced_leak:
            harness.verify_companion_observation(newer_rendered, sf_with_paced)
        self.assertEqual(paced_leak.exception.code, "spoiler_leak")

        wrong_build = fixture.observe("spoiler_free_companion", newer_rendered)
        wrong_build["build_sha256"] = "0" * 64
        with self.assertRaises(harness.CompanionIntegrityError) as build_exc:
            harness.verify_companion_observation(newer_rendered, wrong_build)
        self.assertEqual(build_exc.exception.code, "stale_observation")

        bad_caption = fixture.observe("spoiler_free_companion", newer_rendered)
        bad_caption["companion"]["captions"] = ["UNRENDERED AUDIO"]  # type: ignore[index]
        with self.assertRaises(harness.CompanionIntegrityError) as cap_exc:
            harness.verify_companion_observation(newer_rendered, bad_caption)
        self.assertEqual(cap_exc.exception.code, "spoiler_leak")

    def test_rehearsal_comparison_report_and_cli(self) -> None:
        report = harness.run_self_rehearsal()
        groups = report["groups"]
        assert isinstance(groups, list)
        # 3 lanes x 2 participation modes = 6 distinct groups.
        self.assertEqual(len(groups), 6)
        modes = {(g["lane"], g["participation_mode"]) for g in groups}
        for lane in harness.VALID_LANES:
            self.assertIn((lane, "opt_in"), modes)
            self.assertIn((lane, "assigned"), modes)

        proc = subprocess.run(
            [sys.executable, str(SCRIPT_PATH), "--self-rehearsal"],
            capture_output=True,
            text=True,
            timeout=20,
            check=True,
        )
        parsed = json.loads(proc.stdout)
        self.assertEqual(len(parsed["groups"]), 6)

        with tempfile.TemporaryDirectory(prefix="agentciv-shelf-cli-") as tmp:
            p = Path(tmp) / "entry.json"
            p.write_text(json.dumps(_sample_entry()), encoding="utf-8")
            proc2 = subprocess.run(
                [sys.executable, str(SCRIPT_PATH), "--validate-entry", str(p)],
                capture_output=True,
                text=True,
                timeout=20,
                check=True,
            )
            self.assertTrue(json.loads(proc2.stdout)["validated"])


if __name__ == "__main__":
    unittest.main()
