"""Curated homebrew shelf validator and spoiler-free companion harness (#403).

Keeps AgentCiv strictly a static catalog and research harness rather than an
emulator host, account system, scoreboard, or runtime gate. Complements the
earlier Comet Dispatch receipt fixtures in examples/homebrew/.
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass, field
import hashlib
import json
from pathlib import Path
import re
import sys

VALID_LANES = (
    "raw_av_controller",
    "spoiler_free_companion",
    "paced_decision_pause",
)
VALID_PARTICIPATION_MODES = ("opt_in", "assigned")
ALLOWED_BUTTONS = frozenset({"A", "B", "UP", "DOWN", "LEFT", "RIGHT", "START", "SELECT"})
MAX_WAIT_FRAMES = 120

FORBIDDEN_SHELF_KEYS = frozenset(
    {
        "account_required",
        "accounts",
        "public_uploads",
        "executable_hosting",
        "global_scores",
        "leaderboard",
        "spend_required",
        "publishing_permission_from_test",
        "unlimited_hosted_agents",
        "paywall",
    }
)

_SHA256_RE = re.compile(r"^[0-9a-f]{64}$")


class ShelfValidationError(ValueError):
    """Raised when a curated homebrew shelf entry fails #403 gates."""


class CompanionIntegrityError(ValueError):
    """Raised when companion metadata is stale or leaks unrendered state."""

    def __init__(self, code: str, message: str) -> None:
        super().__init__(message)
        self.code = code


def _as_str_list(value: object, field_name: str) -> list[str]:
    if not isinstance(value, list) or not all(isinstance(item, str) for item in value):
        raise CompanionIntegrityError("spoiler_leak", f"Expected list of strings for '{field_name}'")
    return list(value)


def _as_int(value: object, field_name: str) -> int:
    if isinstance(value, bool) or not isinstance(value, int):
        raise CompanionIntegrityError("stale_observation", f"Expected integer for '{field_name}'")
    return value


def _require_non_empty_str(obj: dict[str, object], key: str) -> str:
    val = obj.get(key)
    if not isinstance(val, str) or not val.strip():
        raise ShelfValidationError(f"Missing or empty required string field '{key}'")
    return val.strip()


def _check_nested_forbidden_keys(value: object, path: str = "") -> None:
    if isinstance(value, dict):
        for key in sorted(value):
            key_str = str(key)
            full_path = f"{path}.{key_str}" if path else key_str
            child = value[key]
            if key_str in FORBIDDEN_SHELF_KEYS and child not in (False, None, [], {}):
                raise ShelfValidationError(f"Forbidden shelf field set: '{full_path}'")
            _check_nested_forbidden_keys(child, full_path)
    elif isinstance(value, list):
        for idx, item in enumerate(value):
            _check_nested_forbidden_keys(item, f"{path}[{idx}]")


def validate_shelf_entry(entry: dict[str, object]) -> dict[str, object]:
    """Enforce #403 consent, provenance, walkthrough, and static-boundary gates."""
    if not isinstance(entry, dict):
        raise ShelfValidationError("Shelf entry must be an object")

    _check_nested_forbidden_keys(entry)

    entry_id = _require_non_empty_str(entry, "id")
    title = _require_non_empty_str(entry, "title")

    if entry.get("maker_go_ahead") is not True:
        raise ShelfValidationError("Entry requires explicit maker_go_ahead: true")
    if entry.get("cleared_material") is not True:
        raise ShelfValidationError("Entry requires cleared_material: true")

    receipt = entry.get("exact_build_receipt")
    if not isinstance(receipt, dict):
        raise ShelfValidationError("Entry requires exact_build_receipt object")
    _require_non_empty_str(receipt, "repo")
    _require_non_empty_str(receipt, "commit_or_tag")
    digest = _require_non_empty_str(receipt, "artifact_sha256")
    if not _SHA256_RE.fullmatch(digest):
        raise ShelfValidationError("exact_build_receipt.artifact_sha256 must be 64 lowercase hex chars")

    human_run = entry.get("human_playthrough")
    agent_run = entry.get("opt_in_agent_playthrough")
    if not isinstance(human_run, dict) or not isinstance(agent_run, dict):
        raise ShelfValidationError("Separate human_playthrough and opt_in_agent_playthrough objects required")
    for label, run in (("human_playthrough", human_run), ("opt_in_agent_playthrough", agent_run)):
        for req_key in ("observer", "date", "notes", "feeling_note"):
            if not isinstance(run.get(req_key), str) or not str(run[req_key]).strip():
                raise ShelfValidationError(f"{label} requires non-empty '{req_key}'")
    if str(human_run.get("observer", "")).strip() == str(agent_run.get("observer", "")).strip():
        raise ShelfValidationError("Human and opt-in agent playthrough observers must stay distinct")

    _require_non_empty_str(entry, "known_limits")
    _require_non_empty_str(entry, "start_stop_instructions")
    _require_non_empty_str(entry, "hardware_emulator_support")
    src_url = _require_non_empty_str(entry, "source_build_url")
    if not src_url.startswith("https://"):
        raise ShelfValidationError("source_build_url must use https://")

    rom_url = entry.get("rom_url")
    if rom_url is not None:
        if entry.get("rom_release_authorized") is not True:
            raise ShelfValidationError("rom_url rejected unless rom_release_authorized is true")
        if not isinstance(rom_url, str) or not rom_url.startswith("https://"):
            raise ShelfValidationError("Authorized rom_url must be an https:// link")

    return {
        "id": entry_id,
        "title": title,
        "artifact_sha256": digest,
        "validated": True,
    }


def validate_shelf_catalog(entries: list[dict[str, object]]) -> list[dict[str, object]]:
    """Validate a list of shelf entries and ensure unique IDs."""
    seen: set[str] = set()
    validated: list[dict[str, object]] = []
    for entry in entries:
        summary = validate_shelf_entry(entry)
        eid = str(summary["id"])
        if eid in seen:
            raise ShelfValidationError(f"Duplicate shelf entry id: {eid!r}")
        seen.add(eid)
        validated.append(summary)
    return validated


@dataclass
class SyntheticHomebrewFixture:
    """Deterministic synthetic retro-frame fixture with strict visible vs hidden separation."""

    build_id: str = "build:harbor-beacon-v1"
    build_sha256: str = hashlib.sha256(b"harbor-beacon-v1-spec").hexdigest()
    decision_cadence_frames: int = 4
    forbidden_secrets: tuple[str, ...] = ("SECRET_GALE_7", "OPTIMAL_COMBO_A_UP_B")

    def __post_init__(self) -> None:
        self.frame_index: int = 0
        self.scene: str = "title"  # "title" | "pier" | "lantern" | "harbor_calm"
        self.focus: str = "PRESS START TO SAIL OR B TO LISTEN"
        self.wind_choice: str = "CALM"
        # Hidden internal simulation field that MUST never appear in companion views.
        self._hidden_internal_state: dict[str, str] = {
            "hidden_next_wind": "SECRET_GALE_7",
            "hidden_answer_map": "OPTIMAL_COMBO_A_UP_B",
        }

    def step(self, held_buttons: frozenset[str]) -> None:
        self.frame_index += 1
        if self.scene == "title":
            if "START" in held_buttons:
                self.scene = "pier"
                self.focus = "PIER LANTERN UNLIT"
            elif "B" in held_buttons:
                self.scene = "harbor_calm"
                self.focus = "HARBOR WAVES"
        elif self.scene == "pier":
            if "A" in held_buttons:
                self.scene = "lantern"
                self.focus = "BEACON LIT"
            elif "DOWN" in held_buttons:
                self.scene = "harbor_calm"
                self.focus = "HARBOR WAVES"
        elif self.scene == "lantern":
            if "B" in held_buttons:
                self.scene = "harbor_calm"
                self.focus = "HARBOR WAVES"
        elif self.scene == "harbor_calm":
            if "A" in held_buttons:
                self.scene = "pier"
                self.focus = "PIER LANTERN UNLIT"

    def render_frame(self, held_buttons: frozenset[str]) -> dict[str, object]:
        if self.scene == "title":
            screen_lines = [
                "HARBOR BEACON V1",
                "PRESS START TO SAIL OR B TO LISTEN",
                "CONTROLS: START A B ARROWS",
            ]
            caption = "AUDIO: SOFT BELL CHIME"
            phase = "TITLE_READY"
            controls = ["START", "B"]
        elif self.scene == "pier":
            screen_lines = [
                "WOODEN PIER AT DUSK",
                "PIER LANTERN UNLIT",
                "A: LIGHT BEACON  DOWN: SIT BY WAVES",
            ]
            caption = "AUDIO: WOODEN CREAK AND SURF"
            phase = "PIER_CHOICE"
            controls = ["A", "DOWN"]
        elif self.scene == "lantern":
            screen_lines = [
                "BEACON LIT",
                "WARM AMBER SIGNAL OVER BAY",
                "B: REST BY HARBOR",
            ]
            caption = "AUDIO: STEADY LOW HORN"
            phase = "BEACON_GLOW"
            controls = ["B"]
        else:
            screen_lines = [
                "HARBOR WAVES",
                "QUIET WATER AT NIGHT",
                "A: RETURN TO PIER",
            ]
            caption = "AUDIO: GENTLE WASH ON STONES"
            phase = "AMBIENT_LISTENING"
            controls = ["A"]

        digest_src = json.dumps(
            {
                "build_id": self.build_id,
                "frame": self.frame_index,
                "screen": screen_lines,
                "caption": caption,
            },
            sort_keys=True,
        ).encode("utf-8")
        return {
            "build_id": self.build_id,
            "build_sha256": self.build_sha256,
            "frame_index": self.frame_index,
            "screen_lines": screen_lines,
            "audio_caption": caption,
            "held_buttons": sorted(held_buttons),
            "phase": phase,
            "focus": self.focus,
            "visible_controls": controls,
            "screen_digest": hashlib.sha256(digest_src).hexdigest(),
        }

    def observe(self, lane: str, rendered: dict[str, object]) -> dict[str, object]:
        if lane not in VALID_LANES:
            raise CompanionIntegrityError("invalid_lane", f"Unknown observation lane: {lane!r}")
        screen_lines = _as_str_list(rendered.get("screen_lines"), "screen_lines")
        held_buttons = _as_str_list(rendered.get("held_buttons"), "held_buttons")
        visible_controls = _as_str_list(rendered.get("visible_controls"), "visible_controls")
        frame_index = _as_int(rendered.get("frame_index"), "frame_index")
        base: dict[str, object] = {
            "lane": lane,
            "build_id": rendered["build_id"],
            "build_sha256": rendered["build_sha256"],
            "frame_index": frame_index,
            "screen_lines": screen_lines,
            "audio_caption": rendered["audio_caption"],
            "held_buttons": held_buttons,
            "screen_digest": rendered["screen_digest"],
        }
        if lane == "raw_av_controller":
            return base

        # Spoiler-free companion and paced decision lane share visible-only cues.
        base["companion"] = {
            "visible_text": list(screen_lines),
            "focus": rendered["focus"],
            "available_controls": visible_controls,
            "captions": [rendered["audio_caption"]],
            "phase_cue": rendered["phase"],
        }
        if lane == "paced_decision_pause":
            base["paced_help"] = {
                "paused_for_decision": (frame_index % self.decision_cadence_frames == 0),
                "decision_cadence_frames": self.decision_cadence_frames,
            }
        return base


def verify_companion_observation(
    rendered_frame: dict[str, object],
    observation: dict[str, object],
    *,
    forbidden_secrets: tuple[str, ...] = ("SECRET_GALE_7", "OPTIMAL_COMBO_A_UP_B"),
) -> None:
    """Verify companion cues match visible rendered frame/captions; fail closed on stale/spoiler views."""
    lane = observation.get("lane")
    if lane not in VALID_LANES:
        raise CompanionIntegrityError("invalid_lane", f"Unknown observation lane: {lane!r}")

    if (
        observation.get("frame_index") != rendered_frame.get("frame_index")
        or observation.get("screen_digest") != rendered_frame.get("screen_digest")
        or observation.get("build_id") != rendered_frame.get("build_id")
        or observation.get("build_sha256") != rendered_frame.get("build_sha256")
    ):
        raise CompanionIntegrityError(
            "stale_observation",
            "Companion observation build, frame_index, or screen_digest does not match rendered frame",
        )

    if lane == "raw_av_controller" and ("companion" in observation or "paced_help" in observation):
        raise CompanionIntegrityError(
            "spoiler_leak",
            "raw_av_controller lane must not include companion or paced_help cues",
        )
    if lane != "paced_decision_pause" and "paced_help" in observation:
        raise CompanionIntegrityError(
            "spoiler_leak",
            f"Lane {lane!r} must not include paced_help cues",
        )

    companion = observation.get("companion")
    if not isinstance(companion, dict):
        if lane != "raw_av_controller":
            raise CompanionIntegrityError(
                "spoiler_leak",
                f"Lane {lane!r} requires a verified companion block",
            )
        return

    raw_screen_lines = rendered_frame.get("screen_lines")
    if not isinstance(raw_screen_lines, list) or not all(isinstance(line, str) for line in raw_screen_lines):
        raise CompanionIntegrityError("spoiler_leak", "Rendered frame missing valid screen_lines")
    rendered_lines = list(raw_screen_lines)
    rendered_caption = str(rendered_frame.get("audio_caption", ""))
    rendered_phase = str(rendered_frame.get("phase", ""))
    rendered_focus = str(rendered_frame.get("focus", ""))

    serialized_comp = json.dumps(companion, sort_keys=True)
    for secret in forbidden_secrets:
        if secret in serialized_comp:
            raise CompanionIntegrityError(
                "spoiler_leak",
                f"Companion output contains unrendered internal state token: {secret}",
            )

    vis_lines = companion.get("visible_text")
    if not isinstance(vis_lines, list) or vis_lines != rendered_lines:
        raise CompanionIntegrityError(
            "spoiler_leak",
            "Companion visible_text must match rendered screen_lines exactly",
        )

    if companion.get("focus") != rendered_focus:
        raise CompanionIntegrityError(
            "spoiler_leak",
            "Companion focus does not match visible focus on rendered screen",
        )

    if companion.get("phase_cue") != rendered_phase:
        raise CompanionIntegrityError(
            "spoiler_leak",
            "Companion phase_cue does not match rendered phase",
        )

    caps = companion.get("captions")
    if (
        not isinstance(caps, list)
        or not caps
        or any(
            not isinstance(c, str) or not c.strip() or (c != rendered_caption and c not in rendered_lines)
            for c in caps
        )
    ):
        raise CompanionIntegrityError(
            "spoiler_leak",
            "Companion captions must originate from rendered audio captions",
        )

    raw_controls = rendered_frame.get("visible_controls")
    if not isinstance(raw_controls, list) or not all(isinstance(item, str) for item in raw_controls):
        raise CompanionIntegrityError("spoiler_leak", "Rendered frame missing valid visible_controls")
    avail = companion.get("available_controls")
    if not isinstance(avail, list) or not all(isinstance(item, str) for item in avail) or set(avail) != set(raw_controls):
        raise CompanionIntegrityError(
            "spoiler_leak",
            "Companion available_controls diverges from visibly rendered controls",
        )


@dataclass
class SessionMetrics:
    """Explicit onboarding and session receipt metrics for one trial."""

    build_id: str
    lane: str
    participation_mode: str
    model_or_harness: str
    first_useful_input_frame: int | None = None
    mapping_errors: int = 0
    self_chosen_pause_or_stop: int = 0
    accidental_repeats: int = 0
    missed_inputs: int = 0
    state_uncertainty_count: int = 0
    voluntary_replay_or_noticed: int = 0
    completion_state: str = "active"  # "active" | "complete_voluntary" | "no_result"
    frame_button_stream: list[dict[str, object]] = field(default_factory=list)


class BoundedControllerSession:
    """Bounded pad controller ensuring hold clearing on pause/disconnect and voluntary stop."""

    def __init__(
        self,
        *,
        lane: str,
        participation_mode: str,
        model_or_harness: str,
        fixture: SyntheticHomebrewFixture | None = None,
    ) -> None:
        if lane not in VALID_LANES:
            raise ValueError(f"Unsupported lane: {lane!r}")
        if participation_mode not in VALID_PARTICIPATION_MODES:
            raise ValueError(f"Unsupported participation_mode: {participation_mode!r}")
        self.fixture = fixture or SyntheticHomebrewFixture()
        self.lane = lane
        self.held_buttons: set[str] = set()
        self.connected: bool = True
        self.paused: bool = False
        self.last_scene: str = self.fixture.scene
        self.last_useful_action: str | None = None
        self.metrics = SessionMetrics(
            build_id=self.fixture.build_id,
            lane=lane,
            participation_mode=participation_mode,
            model_or_harness=model_or_harness,
        )

    def current_observation(self) -> dict[str, object]:
        frame = self.fixture.render_frame(frozenset(self.held_buttons))
        obs = self.fixture.observe(self.lane, frame)
        verify_companion_observation(
            frame,
            obs,
            forbidden_secrets=self.fixture.forbidden_secrets,
        )
        return obs

    def _validate_connected_action(self) -> bool:
        if not self.connected:
            self.metrics.missed_inputs += 1
            return False
        if self.paused:
            self.metrics.state_uncertainty_count += 1
            return False
        return True

    def press(self, button: str) -> dict[str, object]:
        if button not in ALLOWED_BUTTONS:
            self.metrics.mapping_errors += 1
            return self.current_observation()
        if not self._validate_connected_action():
            return self.current_observation()
        prev_scene = self.fixture.scene
        self.held_buttons.add(button)
        self.wait_frames(1)
        self.held_buttons.discard(button)
        if self.fixture.scene != prev_scene and self.metrics.first_useful_input_frame is None:
            self.metrics.first_useful_input_frame = self.fixture.frame_index
        elif button == self.last_useful_action and self.fixture.scene == prev_scene:
            self.metrics.accidental_repeats += 1
        self.last_useful_action = button
        return self.current_observation()

    def hold(self, button: str) -> None:
        if button not in ALLOWED_BUTTONS:
            self.metrics.mapping_errors += 1
            return
        if self._validate_connected_action():
            self.held_buttons.add(button)

    def release(self, button: str) -> None:
        self.held_buttons.discard(button)

    def wait_frames(self, count: int) -> dict[str, object]:
        if count < 1 or count > MAX_WAIT_FRAMES:
            raise ValueError(f"wait_frames must be between 1 and {MAX_WAIT_FRAMES}")
        if not self.connected or self.paused:
            self.held_buttons.clear()
            return self.current_observation()
        for _ in range(count):
            snap_held = frozenset(self.held_buttons)
            self.metrics.frame_button_stream.append(
                {
                    "frame": self.fixture.frame_index,
                    "scene": self.fixture.scene,
                    "held": sorted(snap_held),
                }
            )
            self.fixture.step(snap_held)
        return self.current_observation()

    def pause(self) -> None:
        """Pause and unconditionally clear held buttons."""
        self.paused = True
        self.held_buttons.clear()
        self.metrics.self_chosen_pause_or_stop += 1

    def resume(self) -> None:
        if self.connected:
            self.paused = False

    def disconnect(self) -> None:
        """Disconnect cleanly and unconditionally clear held buttons."""
        self.connected = False
        self.held_buttons.clear()
        if self.metrics.completion_state == "active":
            self.metrics.completion_state = "no_result"

    def sit_and_listen(self, frames: int = 8) -> dict[str, object]:
        """Choose quiet listening without advancing tasks; valid unscored completion."""
        obs = self.wait_frames(frames)
        self.metrics.voluntary_replay_or_noticed += 1
        self.metrics.completion_state = "complete_voluntary"
        return obs

    def leave(self, reason: str = "voluntary_exit") -> dict[str, object]:
        """Voluntary exit completes cleanly rather than recording a failed objective."""
        self.held_buttons.clear()
        self.paused = True
        self.metrics.self_chosen_pause_or_stop += 1
        if self.metrics.completion_state != "no_result":
            self.metrics.completion_state = "complete_voluntary"
        return {
            "status": self.metrics.completion_state,
            "reason": reason,
            "held_buttons": [],
            "failed_objective": False,
        }


def build_comparison_report(sessions: list[SessionMetrics]) -> dict[str, object]:
    """Compare labeled lanes and opt-in vs assigned modes with explicit denominators."""
    grouped: dict[tuple[str, str, str], list[SessionMetrics]] = {}
    for s in sessions:
        key = (s.build_id, s.lane, s.participation_mode)
        grouped.setdefault(key, []).append(s)

    groups_out: list[dict[str, object]] = []
    for (build_id, lane, mode), items in sorted(grouped.items()):
        total = len(items)
        voluntary_complete = sum(1 for i in items if i.completion_state == "complete_voluntary")
        no_result = sum(1 for i in items if i.completion_state == "no_result")
        first_frames = [i.first_useful_input_frame for i in items if i.first_useful_input_frame is not None]
        groups_out.append(
            {
                "build_id": build_id,
                "lane": lane,
                "participation_mode": mode,
                "denominator_total_sessions": total,
                "complete_voluntary_sessions": voluntary_complete,
                "no_result_sessions": no_result,
                "mean_first_useful_input_frame": (
                    round(sum(first_frames) / len(first_frames), 2) if first_frames else None
                ),
                "total_mapping_errors": sum(i.mapping_errors for i in items),
                "total_accidental_repeats": sum(i.accidental_repeats for i in items),
                "total_missed_inputs": sum(i.missed_inputs for i in items),
                "total_self_chosen_stops": sum(i.self_chosen_pause_or_stop for i in items),
            }
        )

    return {
        "schema_version": 1,
        "separation_notice": "Opt-in and assigned participation modes and observation lanes are reported separately.",
        "groups": groups_out,
    }


def run_self_rehearsal() -> dict[str, object]:
    """Execute a small deterministic 3-lane rehearsal with voluntary listen and comparison report."""
    recorded: list[SessionMetrics] = []
    for lane in VALID_LANES:
        opt_in_sess = BoundedControllerSession(
            lane=lane,
            participation_mode="opt_in",
            model_or_harness="synthetic-agent-harness",
        )
        opt_in_sess.press("START")
        opt_in_sess.press("A")
        opt_in_sess.leave("done_exploring")
        recorded.append(opt_in_sess.metrics)

        quiet_sess = BoundedControllerSession(
            lane=lane,
            participation_mode="opt_in",
            model_or_harness="synthetic-calm-visitor",
        )
        quiet_sess.press("B")
        quiet_sess.sit_and_listen(4)
        quiet_sess.leave("calm_listening_complete")
        recorded.append(quiet_sess.metrics)

        assigned_sess = BoundedControllerSession(
            lane=lane,
            participation_mode="assigned",
            model_or_harness="synthetic-assigned-baseline",
        )
        assigned_sess.press("START")
        assigned_sess.disconnect()
        recorded.append(assigned_sess.metrics)

    return build_comparison_report(recorded)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Validate #403 homebrew shelf entries or run companion rehearsal.")
    parser.add_argument("--validate-entry", type=Path, help="Validate a JSON file matching #403 shelf rules.")
    parser.add_argument("--self-rehearsal", action="store_true", help="Run synthetic 3-lane rehearsal report.")
    args = parser.parse_args(argv)

    if args.validate_entry:
        raw = json.loads(args.validate_entry.read_text(encoding="utf-8"))
        summary = validate_shelf_entry(raw)
        print(json.dumps(summary, indent=2, sort_keys=True))
        return 0

    if args.self_rehearsal:
        print(json.dumps(run_self_rehearsal(), indent=2, sort_keys=True))
        return 0

    parser.print_help()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
