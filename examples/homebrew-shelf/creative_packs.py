"""Reviewed fictional creative packs and voluntary room-invitation cards (#403).

Keeps AgentCiv strictly a static catalog, validation gate, and read-only
invitation exporter:
- validates reviewed fictional creative pack definitions and maker-consent/
  clearance records without granting publishing permission or hosting ROMs;
- exports pure JSON and Markdown room-invitation cards wired to read-only room
  themes and anchors with zero embedded emulators or paywalls;
- preserves unscored decline, pause, stop, and quiet-listening outcomes;
- fails closed on stale observations, room mismatches, and hidden-state spoilers.
"""

from __future__ import annotations

import argparse
import copy
import hashlib
import json
from pathlib import Path
import re
import sys

SHELF_DIR = Path(__file__).resolve().parent
if str(SHELF_DIR) not in sys.path:
    sys.path.insert(0, str(SHELF_DIR))

import companion_harness as harness  # noqa: E402

PACK_CATALOG_FORMAT = "agentciv-homebrew-creative-packs/0.1-example"
INVITATION_CARD_FORMAT = "agentciv-homebrew-room-invitation/0.1-example"
DEFAULT_PACKS_PATH = SHELF_DIR / "creative_packs.json"

VALID_PACK_KINDS = frozenset({"interactive_arcade", "ambient_listening", "creative_cartridge"})
VALID_CLEARANCE_KINDS = frozenset({"original_fictional", "cleared_cc0", "cleared_open_source"})
VALID_ROOM_THEMES = frozenset({"rain-lit-station", "quiet-observatory"})
VALID_BOUNDARY_CUES = frozenset({"frame_and_scene", "song_boundary_caption", "sketch_step_caption"})
VALID_REVIEW_STATES = frozenset({"reviewed_fictional_fixture", "reviewed_local_draft"})

REQUIRED_OFFERED_ACTIONS = frozenset(
    {
        "watch_or_listen",
        "play",
        "ask_for_hint",
        "hand_off_control",
        "start_over",
        "pause",
        "stop",
        "decline",
    }
)
REQUIRED_UNSCORED_OUTCOMES = frozenset({"decline", "pause", "stop"})

FORBIDDEN_CREATIVE_KEYS = frozenset(
    {
        "emulator_embedded",
        "embedded_emulator",
        "paywall_url",
        "checkout_url",
        "publishing_permission",
        "grants_publishing_permission",
        "auto_publish",
        "forced_next_queue",
        "engagement_nudge",
        "target_score",
        "mandatory_play",
        "score_required",
        "telemetry_enabled",
        "presence_tracking",
        "hidden_state_access",
        "full_memory_dump",
        "answer_map",
        "solution_trace",
        "script_tag",
        "iframe_url",
        "wasm_rom_url",
    }
)

ALL_FORBIDDEN_KEYS = harness.FORBIDDEN_SHELF_KEYS | FORBIDDEN_CREATIVE_KEYS

SPOILER_TEXT_MARKERS = (
    "SECRET_",
    "OPTIMAL_COMBO",
    "HIDDEN_TRACK",
    "HIDDEN_PALETTE",
    "AUTO_SOLVE",
    "answer_map",
    "hidden_next_wind",
    "hidden_flag",
    "solution_trace",
)

UNSAFE_MARKDOWN_PATTERNS = (
    "<script",
    "<iframe",
    "<embed",
    "<object",
    "javascript:",
    "data:text/html",
    "wasm://",
    "paywall_url",
    "checkout_url",
)

ROOM_URL_SCHEMES = ("http://", "https://", "ftp://", "data:", "file://", "javascript:")
_SAFE_ID_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9_:.-]{0,95}$")
_DISALLOWED_CONTROL_ORDS = {0x061C, 0xFEFF}


def _is_unsafe_char(ch: str) -> bool:
    code = ord(ch)
    if code > 127:
        return True
    if code < 32 and ch != "\n":
        return True
    if code == 127 or code in _DISALLOWED_CONTROL_ORDS:
        return True
    return False


def _require_ascii_text(value: object, field: str, *, allow_newlines: bool = False) -> str:
    if not isinstance(value, str) or not value.strip():
        raise harness.ShelfValidationError(f"Missing or empty string field '{field}'")
    if not allow_newlines and ("\n" in value or "\r" in value):
        raise harness.ShelfValidationError(f"Field '{field}' must not contain newlines")
    if "\r" in value:
        raise harness.ShelfValidationError(f"Field '{field}' must not contain carriage returns")
    if any(_is_unsafe_char(ch) for ch in value):
        raise harness.ShelfValidationError(f"Field '{field}' contains non-ASCII or control characters")
    return value.strip()


def _require_safe_room_text(value: object, field: str) -> str:
    text = _require_ascii_text(value, field)
    lower = text.lower()
    if any(scheme in lower for scheme in ROOM_URL_SCHEMES):
        raise harness.ShelfValidationError(f"Room field '{field}' must not contain external URLs")
    if any(pattern in lower for pattern in UNSAFE_MARKDOWN_PATTERNS):
        raise harness.ShelfValidationError(f"Room field '{field}' contains unsafe markup or embed directive")
    return text


def _require_dict(obj: dict[str, object], key: str) -> dict[str, object]:
    val = obj.get(key)
    if not isinstance(val, dict):
        raise harness.ShelfValidationError(f"Missing or invalid object field '{key}'")
    return val


def _require_bool(obj: dict[str, object], key: str, expected: bool) -> None:
    val = obj.get(key)
    if val is not expected:
        raise harness.ShelfValidationError(f"Field '{key}' must be {str(expected).lower()}")


def _require_str_list(obj: dict[str, object], key: str, *, min_items: int = 1) -> list[str]:
    val = obj.get(key)
    if not isinstance(val, list) or len(val) < min_items:
        raise harness.ShelfValidationError(f"Field '{key}' must be a non-empty list of strings")
    result: list[str] = []
    for idx, item in enumerate(val):
        result.append(_require_ascii_text(item, f"{key}[{idx}]"))
    return result


def _scan_forbidden_keys_and_spoilers(
    value: object,
    *,
    forbidden_secrets: tuple[str, ...],
    path: str = "",
) -> None:
    if isinstance(value, dict):
        for raw_key in sorted(value):
            key = str(raw_key)
            full_path = f"{path}.{key}" if path else key
            child = value[raw_key]
            if key in ALL_FORBIDDEN_KEYS and child not in (False, None, [], {}):
                raise harness.ShelfValidationError(f"Forbidden pack field set: '{full_path}'")
            _scan_forbidden_keys_and_spoilers(
                child,
                forbidden_secrets=forbidden_secrets,
                path=full_path,
            )
    elif isinstance(value, list):
        for idx, item in enumerate(value):
            _scan_forbidden_keys_and_spoilers(
                item,
                forbidden_secrets=forbidden_secrets,
                path=f"{path}[{idx}]",
            )
    elif isinstance(value, str):
        if any(_is_unsafe_char(ch) for ch in value):
            raise harness.ShelfValidationError(f"Non-ASCII or control character at '{path}'")
        # Do not reject the fixture_spec.forbidden_secrets list itself.
        if not path.startswith("fixture_spec.forbidden_secrets"):
            for marker in SPOILER_TEXT_MARKERS + forbidden_secrets:
                if marker and marker in value:
                    raise harness.CompanionIntegrityError(
                        "spoiler_leak",
                        f"Pack field '{path}' contains forbidden spoiler token {marker!r}",
                    )


def _extract_forbidden_secrets(pack: dict[str, object]) -> tuple[str, ...]:
    fixture_spec = pack.get("fixture_spec")
    if not isinstance(fixture_spec, dict):
        return ()
    raw_secrets = fixture_spec.get("forbidden_secrets")
    if not isinstance(raw_secrets, list):
        return ()
    secrets_out: list[str] = []
    for idx, item in enumerate(raw_secrets):
        secrets_out.append(_require_ascii_text(item, f"fixture_spec.forbidden_secrets[{idx}]"))
    return tuple(secrets_out)


def _validate_fixture_spec(fixture_spec: dict[str, object]) -> dict[str, object]:
    initial_scene = _require_ascii_text(fixture_spec.get("initial_scene"), "fixture_spec.initial_scene")
    secrets = _require_str_list(fixture_spec, "forbidden_secrets", min_items=1)
    scenes = _require_dict(fixture_spec, "scenes")
    if initial_scene not in scenes:
        raise harness.ShelfValidationError("fixture_spec.initial_scene must exist in fixture_spec.scenes")
    scene_names = set(scenes)
    for scene_name, raw_scene in scenes.items():
        scene_id = _require_ascii_text(scene_name, "fixture_spec.scenes key")
        if not isinstance(raw_scene, dict):
            raise harness.ShelfValidationError(f"Scene '{scene_id}' must be an object")
        _require_str_list(raw_scene, "screen_lines", min_items=1)
        _require_ascii_text(raw_scene.get("audio_caption"), f"scenes.{scene_id}.audio_caption")
        _require_ascii_text(raw_scene.get("phase"), f"scenes.{scene_id}.phase")
        _require_ascii_text(raw_scene.get("focus"), f"scenes.{scene_id}.focus")
        controls = _require_str_list(raw_scene, "visible_controls", min_items=1)
        for btn in controls:
            if btn not in harness.ALLOWED_BUTTONS:
                raise harness.ShelfValidationError(f"Unsupported button {btn!r} in scene '{scene_id}'")
        transitions = _require_dict(raw_scene, "transitions")
        for btn, target in transitions.items():
            btn_str = _require_ascii_text(btn, f"scenes.{scene_id}.transitions key")
            if btn_str not in harness.ALLOWED_BUTTONS:
                raise harness.ShelfValidationError(
                    f"Unsupported transition button {btn_str!r} in scene '{scene_id}'"
                )
            target_str = _require_ascii_text(target, f"scenes.{scene_id}.transitions.{btn_str}")
            if target_str not in scene_names:
                raise harness.ShelfValidationError(
                    f"Transition target {target_str!r} missing from fixture_spec.scenes"
                )
    return {"initial_scene": initial_scene, "scene_count": len(scenes), "forbidden_secrets": secrets}


def validate_creative_pack(pack: dict[str, object]) -> dict[str, object]:
    """Validate a reviewed fictional creative pack, maker clearance, and room wiring."""
    if not isinstance(pack, dict):
        raise harness.ShelfValidationError("Creative pack must be an object")

    forbidden_secrets = _extract_forbidden_secrets(pack)
    _scan_forbidden_keys_and_spoilers(pack, forbidden_secrets=forbidden_secrets)

    pack_id = _require_ascii_text(pack.get("id"), "id")
    if not _SAFE_ID_RE.fullmatch(pack_id):
        raise harness.ShelfValidationError(f"Invalid creative pack id: {pack_id!r}")

    _require_bool(pack, "fictional_example", True)
    _require_bool(pack, "live_curated_shelf", False)

    review_status = _require_ascii_text(pack.get("review_status"), "review_status")
    if review_status not in VALID_REVIEW_STATES:
        raise harness.ShelfValidationError(f"Unsupported review_status: {review_status!r}")

    pack_kind = _require_ascii_text(pack.get("pack_kind"), "pack_kind")
    if pack_kind not in VALID_PACK_KINDS:
        raise harness.ShelfValidationError(f"Unsupported pack_kind: {pack_kind!r}")

    build_id = _require_ascii_text(pack.get("build_id"), "build_id")

    shelf_entry = _require_dict(pack, "shelf_entry")
    shelf_summary = harness.validate_shelf_entry(shelf_entry)
    if str(shelf_summary["id"]) != pack_id:
        raise harness.ShelfValidationError("shelf_entry.id must match pack.id")

    consent = _require_dict(pack, "consent_clearance")
    _require_safe_room_text(consent.get("maker_handle"), "consent_clearance.maker_handle")
    _require_ascii_text(consent.get("maker_consent_statement"), "consent_clearance.maker_consent_statement")
    clearance = _require_ascii_text(consent.get("material_clearance"), "consent_clearance.material_clearance")
    if clearance not in VALID_CLEARANCE_KINDS:
        raise harness.ShelfValidationError(f"Uncleared or unsupported material_clearance: {clearance!r}")
    _require_ascii_text(consent.get("license"), "consent_clearance.license")
    _require_ascii_text(consent.get("rights_scope"), "consent_clearance.rights_scope")
    _require_bool(consent, "separate_artifact_release_checked", True)
    _require_bool(consent, "publishing_permission_granted", False)

    terms = _require_dict(pack, "participation_terms")
    if terms.get("participation_mode_default") != "opt_in":
        raise harness.ShelfValidationError("participation_terms.participation_mode_default must be 'opt_in'")
    _require_bool(terms, "assigned_qa_kept_separate", True)
    _require_bool(terms, "scored", False)
    _require_bool(terms, "forced_onward_queue", False)
    _require_bool(terms, "engagement_nudges", False)
    _require_bool(terms, "no_access_penalty_on_decline", True)

    cadence = terms.get("decision_cadence_frames")
    if isinstance(cadence, bool) or not isinstance(cadence, int) or cadence < 1 or cadence > harness.MAX_WAIT_FRAMES:
        raise harness.ShelfValidationError(
            f"decision_cadence_frames must be an integer between 1 and {harness.MAX_WAIT_FRAMES}"
        )

    cue_kind = _require_ascii_text(terms.get("boundary_cue_kind"), "participation_terms.boundary_cue_kind")
    if cue_kind not in VALID_BOUNDARY_CUES:
        raise harness.ShelfValidationError(f"Unsupported boundary_cue_kind: {cue_kind!r}")

    supported_lanes = _require_str_list(terms, "supported_lanes")
    for lane in supported_lanes:
        if lane not in harness.VALID_LANES:
            raise harness.ShelfValidationError(f"Unsupported lane in supported_lanes: {lane!r}")

    offered = set(_require_str_list(terms, "offered_actions"))
    missing_actions = sorted(REQUIRED_OFFERED_ACTIONS - offered)
    if missing_actions:
        raise harness.ShelfValidationError(f"Missing required offered_actions: {missing_actions}")

    unscored = set(_require_str_list(terms, "unscored_outcomes"))
    missing_unscored = sorted(REQUIRED_UNSCORED_OUTCOMES - unscored)
    if missing_unscored:
        raise harness.ShelfValidationError(f"Missing required unscored_outcomes: {missing_unscored}")

    wiring = _require_dict(pack, "room_wiring")
    theme = _require_ascii_text(wiring.get("target_room_theme"), "room_wiring.target_room_theme")
    if theme not in VALID_ROOM_THEMES:
        raise harness.ShelfValidationError(f"Unsupported target_room_theme: {theme!r}")
    anchor_id = _require_safe_room_text(wiring.get("room_anchor_id"), "room_wiring.room_anchor_id")
    if not _SAFE_ID_RE.fullmatch(anchor_id):
        raise harness.ShelfValidationError(f"Invalid room_anchor_id: {anchor_id!r}")
    companion_lane = _require_ascii_text(wiring.get("companion_lane"), "room_wiring.companion_lane")
    if companion_lane not in supported_lanes:
        raise harness.ShelfValidationError("room_wiring.companion_lane must be in supported_lanes")
    if wiring.get("wiring_mode") != "read_only_invitation_card":
        raise harness.ShelfValidationError("room_wiring.wiring_mode must be 'read_only_invitation_card'")
    _require_bool(wiring, "embeds_emulator", False)
    _require_bool(wiring, "embeds_paywall", False)
    _require_bool(wiring, "grants_room_write_authority", False)
    _require_bool(wiring, "grants_publishing_permission", False)
    _require_bool(wiring, "descriptions_are_content_not_authority", True)
    _require_safe_room_text(wiring.get("invitation_blurb"), "room_wiring.invitation_blurb")
    hint_topics = _require_str_list(wiring, "allowed_hint_topics")
    for idx, topic in enumerate(hint_topics):
        _require_safe_room_text(topic, f"room_wiring.allowed_hint_topics[{idx}]")

    fixture_spec = _require_dict(pack, "fixture_spec")
    fixture_summary = _validate_fixture_spec(fixture_spec)

    return {
        "id": pack_id,
        "title": shelf_summary["title"],
        "pack_kind": pack_kind,
        "build_id": build_id,
        "artifact_sha256": shelf_summary["artifact_sha256"],
        "material_clearance": clearance,
        "target_room_theme": theme,
        "room_anchor_id": anchor_id,
        "decision_cadence_frames": cadence,
        "fictional_example": True,
        "live_curated_shelf": False,
        "publishing_permission_granted": False,
        "scene_count": fixture_summary["scene_count"],
        "validated": True,
    }


def load_creative_pack_catalog(path: Path = DEFAULT_PACKS_PATH) -> list[dict[str, object]]:
    """Load and strictly validate a catalog of reviewed fictional creative packs."""
    raw = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(raw, dict) or raw.get("format") != PACK_CATALOG_FORMAT:
        raise harness.ShelfValidationError(f"Catalog format must be {PACK_CATALOG_FORMAT!r}")
    _require_bool(raw, "live_curated_shelf", False)
    _require_ascii_text(raw.get("status"), "status")
    _require_ascii_text(raw.get("disclosure"), "disclosure")
    raw_packs = raw.get("packs")
    if not isinstance(raw_packs, list) or not raw_packs:
        raise harness.ShelfValidationError("Catalog requires a non-empty 'packs' array")
    seen_ids: set[str] = set()
    validated_packs: list[dict[str, object]] = []
    for item in raw_packs:
        if not isinstance(item, dict):
            raise harness.ShelfValidationError("Each pack entry must be an object")
        summary = validate_creative_pack(item)
        pid = str(summary["id"])
        if pid in seen_ids:
            raise harness.ShelfValidationError(f"Duplicate creative pack id: {pid!r}")
        seen_ids.add(pid)
        validated_packs.append(item)
    return validated_packs


def get_creative_pack(pack_id: str, path: Path = DEFAULT_PACKS_PATH) -> dict[str, object]:
    """Return a validated copy of one reviewed fictional creative pack by ID."""
    for pack in load_creative_pack_catalog(path):
        if pack.get("id") == pack_id:
            return copy.deepcopy(pack)
    raise harness.ShelfValidationError(f"Unknown creative pack id: {pack_id!r}")


class CreativePackFixture(harness.SyntheticHomebrewFixture):
    """Deterministic frame fixture driven by a validated creative pack definition."""

    def __init__(self, pack: dict[str, object]) -> None:
        validate_creative_pack(pack)
        shelf = _require_dict(pack, "shelf_entry")
        receipt = _require_dict(shelf, "exact_build_receipt")
        terms = _require_dict(pack, "participation_terms")
        spec = _require_dict(pack, "fixture_spec")
        cadence_val = terms["decision_cadence_frames"]
        assert isinstance(cadence_val, int)
        secrets = tuple(str(s) for s in _require_str_list(spec, "forbidden_secrets"))
        super().__init__(
            build_id=str(pack["build_id"]),
            build_sha256=str(receipt["artifact_sha256"]),
            decision_cadence_frames=cadence_val,
            forbidden_secrets=secrets,
        )
        self.pack_id: str = str(pack["id"])
        raw_scenes = _require_dict(spec, "scenes")
        self._scenes: dict[str, dict[str, object]] = {
            str(scene_key): copy.deepcopy(_require_dict(raw_scenes, str(scene_key)))
            for scene_key in raw_scenes
        }
        self.scene = str(spec["initial_scene"])
        self.focus = str(self._scenes[self.scene]["focus"])
        self._hidden_internal_state = {
            f"secret_{idx}": secret for idx, secret in enumerate(secrets)
        }

    def step(self, held_buttons: frozenset[str]) -> None:
        self.frame_index += 1
        cur = self._scenes[self.scene]
        controls = cur["visible_controls"]
        transitions = cur["transitions"]
        assert isinstance(controls, list) and isinstance(transitions, dict)
        for btn in controls:
            if isinstance(btn, str) and btn in held_buttons and btn in transitions:
                next_scene = str(transitions[btn])
                self.scene = next_scene
                self.focus = str(self._scenes[next_scene]["focus"])
                return

    def render_frame(self, held_buttons: frozenset[str]) -> dict[str, object]:
        cur = self._scenes[self.scene]
        raw_lines = cur["screen_lines"]
        raw_controls = cur["visible_controls"]
        assert isinstance(raw_lines, list) and isinstance(raw_controls, list)
        screen_lines = [str(line) for line in raw_lines]
        caption = str(cur["audio_caption"])
        phase = str(cur["phase"])
        controls = [str(btn) for btn in raw_controls]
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


def _canonical_card_sha256(card_without_digest: dict[str, object]) -> str:
    payload = json.dumps(card_without_digest, sort_keys=True, separators=(",", ":")).encode("utf-8")
    return hashlib.sha256(payload).hexdigest()


def verify_invitation_companion_snapshot(
    pack: dict[str, object],
    rendered_frame: dict[str, object],
    observation: dict[str, object],
    *,
    expected_frame_index: int | None = None,
    expected_screen_digest: str | None = None,
) -> None:
    """Enforce build binding, anti-stale-view, and anti-spoiler checks for a companion snapshot."""
    shelf = _require_dict(pack, "shelf_entry")
    receipt = _require_dict(shelf, "exact_build_receipt")
    forbidden_secrets = _extract_forbidden_secrets(pack)

    if (
        rendered_frame.get("build_id") != pack.get("build_id")
        or rendered_frame.get("build_sha256") != receipt.get("artifact_sha256")
    ):
        raise harness.CompanionIntegrityError(
            "stale_observation",
            "Rendered frame build_id or build_sha256 does not match pinned creative pack receipt",
        )

    if expected_frame_index is not None and rendered_frame.get("frame_index") != expected_frame_index:
        raise harness.CompanionIntegrityError(
            "stale_observation",
            "Rendered frame frame_index is stale relative to expected_frame_index",
        )
    if expected_screen_digest is not None and rendered_frame.get("screen_digest") != expected_screen_digest:
        raise harness.CompanionIntegrityError(
            "stale_observation",
            "Rendered frame screen_digest is stale relative to expected_screen_digest",
        )

    harness.verify_companion_observation(
        rendered_frame,
        observation,
        forbidden_secrets=forbidden_secrets,
    )

    serialized_obs = json.dumps(observation, sort_keys=True)
    for marker in SPOILER_TEXT_MARKERS + forbidden_secrets:
        if marker and marker in serialized_obs:
            raise harness.CompanionIntegrityError(
                "spoiler_leak",
                f"Observation contains forbidden spoiler marker: {marker!r}",
            )


def _check_room_wiring_against_state(
    wiring: dict[str, object],
    room_state: dict[str, object],
    expected_room_scene_version: int | None,
) -> int:
    if room_state.get("theme") != wiring.get("target_room_theme"):
        raise harness.CompanionIntegrityError(
            "room_mismatch",
            "Room theme does not match creative pack target_room_theme",
        )
    objects = room_state.get("objects")
    anchor = str(wiring["room_anchor_id"])
    if not isinstance(objects, dict) or anchor not in objects:
        raise harness.CompanionIntegrityError(
            "room_anchor_missing",
            f"Room anchor {anchor!r} missing from read-only room snapshot",
        )
    scene_ver = room_state.get("scene_version")
    if isinstance(scene_ver, bool) or not isinstance(scene_ver, int) or scene_ver < 1:
        raise harness.CompanionIntegrityError("stale_observation", "Room scene_version must be >= 1")
    if expected_room_scene_version is not None and scene_ver != expected_room_scene_version:
        raise harness.CompanionIntegrityError(
            "stale_observation",
            "Room scene_version does not match expected_room_scene_version",
        )
    return scene_ver


def export_room_invitation_card(
    pack: dict[str, object],
    *,
    rendered_frame: dict[str, object] | None = None,
    observation: dict[str, object] | None = None,
    lane: str | None = None,
    participation_mode: str = "opt_in",
    room_scene_version: int = 1,
    expected_room_scene_version: int | None = None,
    expected_frame_index: int | None = None,
    expected_screen_digest: str | None = None,
    room_state: dict[str, object] | None = None,
    room_state_path: Path | None = None,
) -> dict[str, object]:
    """Export a validated, read-only JSON voluntary room-invitation card for one creative pack."""
    validate_creative_pack(pack)
    if participation_mode not in harness.VALID_PARTICIPATION_MODES:
        raise harness.ShelfValidationError(f"Unsupported participation_mode: {participation_mode!r}")

    terms = _require_dict(pack, "participation_terms")
    wiring = _require_dict(pack, "room_wiring")
    shelf = _require_dict(pack, "shelf_entry")
    consent = _require_dict(pack, "consent_clearance")

    supported_lanes = _require_str_list(terms, "supported_lanes")
    selected_lane = lane if lane is not None else str(wiring["companion_lane"])
    if selected_lane not in harness.VALID_LANES or selected_lane not in supported_lanes:
        raise harness.CompanionIntegrityError("invalid_lane", f"Unsupported lane for pack: {selected_lane!r}")

    loaded_room_state = room_state
    if room_state_path is not None:
        raw_room = json.loads(room_state_path.read_text(encoding="utf-8"))
        if not isinstance(raw_room, dict):
            raise harness.CompanionIntegrityError("room_mismatch", "Room state file must be a JSON object")
        loaded_room_state = raw_room

    if loaded_room_state is not None:
        effective_room_version = _check_room_wiring_against_state(
            wiring,
            loaded_room_state,
            expected_room_scene_version,
        )
    else:
        if isinstance(room_scene_version, bool) or room_scene_version < 1:
            raise harness.CompanionIntegrityError("stale_observation", "room_scene_version must be >= 1")
        if expected_room_scene_version is not None and room_scene_version != expected_room_scene_version:
            raise harness.CompanionIntegrityError(
                "stale_observation",
                "room_scene_version does not match expected_room_scene_version",
            )
        effective_room_version = room_scene_version

    if rendered_frame is None and observation is None:
        fixture = CreativePackFixture(pack)
        frame = fixture.render_frame(frozenset())
        obs = fixture.observe(selected_lane, frame)
    elif rendered_frame is not None and observation is not None:
        frame = copy.deepcopy(rendered_frame)
        obs = copy.deepcopy(observation)
    else:
        raise harness.CompanionIntegrityError(
            "stale_observation",
            "rendered_frame and observation must be provided together",
        )

    if obs.get("lane") != selected_lane:
        raise harness.CompanionIntegrityError(
            "invalid_lane",
            f"Observation lane {obs.get('lane')!r} does not match requested lane {selected_lane!r}",
        )

    verify_invitation_companion_snapshot(
        pack,
        frame,
        obs,
        expected_frame_index=expected_frame_index,
        expected_screen_digest=expected_screen_digest,
    )

    unscored_map: dict[str, dict[str, object]] = {
        "decline": {"complete": True, "penalty": False, "clears_held_inputs": True},
        "pause": {"complete": True, "penalty": False, "clears_held_inputs": True},
        "stop": {"complete": True, "penalty": False, "clears_held_inputs": True},
        "quiet_listening": {"complete": True, "penalty": False, "clears_held_inputs": False},
    }

    snapshot: dict[str, object] = {
        "build_id": obs["build_id"],
        "build_sha256": obs["build_sha256"],
        "lane": selected_lane,
        "frame_index": obs["frame_index"],
        "screen_digest": obs["screen_digest"],
        "screen_lines": copy.deepcopy(obs["screen_lines"]),
        "audio_caption": obs["audio_caption"],
    }
    if "companion" in obs:
        snapshot["companion"] = copy.deepcopy(obs["companion"])
    if "paced_help" in obs:
        snapshot["paced_help"] = copy.deepcopy(obs["paced_help"])

    card: dict[str, object] = {
        "format": INVITATION_CARD_FORMAT,
        "pack_id": pack["id"],
        "title": shelf["title"],
        "pack_kind": pack["pack_kind"],
        "fictional_example": True,
        "live_curated_shelf": False,
        "authority_boundaries": {
            "grants_publishing_permission": False,
            "grants_room_write_authority": False,
            "embeds_emulator": False,
            "embeds_paywall": False,
            "executable_hosting": False,
            "accounts_required": False,
            "global_scores": False,
            "descriptions_are_content_not_authority": True,
            "live_curated_shelf": False,
            "fictional_example": True,
        },
        "maker_consent_and_clearance": {
            "maker_handle": consent["maker_handle"],
            "maker_go_ahead": True,
            "cleared_material": True,
            "material_clearance": consent["material_clearance"],
            "license": consent["license"],
            "rights_scope": consent["rights_scope"],
            "separate_artifact_release_checked": True,
            "publishing_permission_granted": False,
        },
        "provenance": {
            "exact_build_receipt": copy.deepcopy(shelf["exact_build_receipt"]),
            "source_build_url": shelf["source_build_url"],
            "rom_url": shelf.get("rom_url"),
            "rom_release_authorized": bool(shelf.get("rom_release_authorized", False)),
            "human_playthrough": copy.deepcopy(shelf["human_playthrough"]),
            "opt_in_agent_playthrough": copy.deepcopy(shelf["opt_in_agent_playthrough"]),
            "known_limits": shelf["known_limits"],
            "start_stop_instructions": shelf["start_stop_instructions"],
            "hardware_emulator_support": shelf["hardware_emulator_support"],
        },
        "participation": {
            "participation_mode": participation_mode,
            "scored": False,
            "target_score": None,
            "forced_onward_queue": False,
            "engagement_nudges": False,
            "reading_invitation_accepts": False,
            "decline_preserves_unrelated_access": True,
            "decision_cadence_frames": terms["decision_cadence_frames"],
            "boundary_cue_kind": terms["boundary_cue_kind"],
            "offered_choices": copy.deepcopy(terms["offered_actions"]),
            "unscored_outcomes": unscored_map,
        },
        "room_wiring": {
            "target_room_theme": wiring["target_room_theme"],
            "room_anchor_id": wiring["room_anchor_id"],
            "room_scene_version": effective_room_version,
            "wiring_mode": "read_only_invitation_card",
            "companion_lane": selected_lane,
            "invitation_blurb": wiring["invitation_blurb"],
            "allowed_hint_topics": copy.deepcopy(wiring["allowed_hint_topics"]),
        },
        "companion_snapshot": snapshot,
    }
    card["card_sha256"] = _canonical_card_sha256(card)

    verify_exported_invitation_card(
        card,
        rendered_frame=frame,
        observation=obs,
        forbidden_secrets=_extract_forbidden_secrets(pack),
        expected_room_scene_version=effective_room_version,
    )
    return card


def verify_exported_invitation_card(
    card: dict[str, object],
    *,
    rendered_frame: dict[str, object] | None = None,
    observation: dict[str, object] | None = None,
    forbidden_secrets: tuple[str, ...] = (),
    expected_room_scene_version: int | None = None,
) -> None:
    """Verify an exported JSON room-invitation card preserves all #403 boundaries and guards."""
    if not isinstance(card, dict) or card.get("format") != INVITATION_CARD_FORMAT:
        raise harness.ShelfValidationError("Invalid invitation card format")

    digest = card.get("card_sha256")
    if not isinstance(digest, str) or len(digest) != 64:
        raise harness.CompanionIntegrityError("stale_observation", "Missing card_sha256")
    body = {k: v for k, v in card.items() if k != "card_sha256"}
    if _canonical_card_sha256(body) != digest:
        raise harness.CompanionIntegrityError("stale_observation", "Invitation card_sha256 mismatch")

    _scan_forbidden_keys_and_spoilers(card, forbidden_secrets=forbidden_secrets)

    _require_bool(card, "fictional_example", True)
    _require_bool(card, "live_curated_shelf", False)

    bounds = _require_dict(card, "authority_boundaries")
    for false_key in (
        "grants_publishing_permission",
        "grants_room_write_authority",
        "embeds_emulator",
        "embeds_paywall",
        "executable_hosting",
        "accounts_required",
        "global_scores",
        "live_curated_shelf",
    ):
        _require_bool(bounds, false_key, False)
    _require_bool(bounds, "descriptions_are_content_not_authority", True)
    _require_bool(bounds, "fictional_example", True)

    consent = _require_dict(card, "maker_consent_and_clearance")
    _require_bool(consent, "maker_go_ahead", True)
    _require_bool(consent, "cleared_material", True)
    _require_bool(consent, "separate_artifact_release_checked", True)
    _require_bool(consent, "publishing_permission_granted", False)

    part = _require_dict(card, "participation")
    if part.get("participation_mode") not in harness.VALID_PARTICIPATION_MODES:
        raise harness.ShelfValidationError("Invalid participation_mode on invitation card")
    _require_bool(part, "scored", False)
    if part.get("target_score") is not None:
        raise harness.ShelfValidationError("Invitation card must not define a target_score")
    _require_bool(part, "forced_onward_queue", False)
    _require_bool(part, "engagement_nudges", False)
    _require_bool(part, "reading_invitation_accepts", False)
    _require_bool(part, "decline_preserves_unrelated_access", True)
    outcomes = _require_dict(part, "unscored_outcomes")
    for required_outcome in ("decline", "pause", "stop", "quiet_listening"):
        outcome_obj = _require_dict(outcomes, required_outcome)
        _require_bool(outcome_obj, "complete", True)
        _require_bool(outcome_obj, "penalty", False)

    wiring = _require_dict(card, "room_wiring")
    if wiring.get("wiring_mode") != "read_only_invitation_card":
        raise harness.ShelfValidationError("Invitation room_wiring.wiring_mode must be read_only_invitation_card")
    if expected_room_scene_version is not None and wiring.get("room_scene_version") != expected_room_scene_version:
        raise harness.CompanionIntegrityError(
            "stale_observation",
            "Invitation card room_scene_version is stale",
        )

    snapshot = _require_dict(card, "companion_snapshot")
    snap_lane = snapshot.get("lane")
    if snap_lane not in harness.VALID_LANES:
        raise harness.CompanionIntegrityError("invalid_lane", "Snapshot lane is invalid")

    if rendered_frame is not None and observation is not None:
        harness.verify_companion_observation(
            rendered_frame,
            observation,
            forbidden_secrets=forbidden_secrets,
        )
        if (
            snapshot.get("frame_index") != rendered_frame.get("frame_index")
            or snapshot.get("screen_digest") != rendered_frame.get("screen_digest")
            or snapshot.get("build_id") != rendered_frame.get("build_id")
            or snapshot.get("build_sha256") != rendered_frame.get("build_sha256")
        ):
            raise harness.CompanionIntegrityError(
                "stale_observation",
                "Invitation snapshot does not match current rendered frame",
            )


def render_invitation_markdown(
    card: dict[str, object],
    *,
    forbidden_secrets: tuple[str, ...] = (),
) -> str:
    """Render a validated pure-Markdown voluntary room-invitation card."""
    verify_exported_invitation_card(card, forbidden_secrets=forbidden_secrets)

    prov = _require_dict(card, "provenance")
    receipt = _require_dict(prov, "exact_build_receipt")
    human_run = _require_dict(prov, "human_playthrough")
    agent_run = _require_dict(prov, "opt_in_agent_playthrough")
    consent = _require_dict(card, "maker_consent_and_clearance")
    part = _require_dict(card, "participation")
    wiring = _require_dict(card, "room_wiring")
    snap = _require_dict(card, "companion_snapshot")
    offered = _require_str_list(part, "offered_actions" if "offered_actions" in part else "offered_choices")
    hint_topics = _require_str_list(wiring, "allowed_hint_topics")
    screen_lines = _require_str_list(snap, "screen_lines")

    lines = [
        f"# Room Invitation Card: {card['title']}",
        "",
        f"- Pack ID: `{card['pack_id']}` (`{card['pack_kind']}`)",
        "- Status: Reviewed fictional creative pack only (`fictional_example: true`, `live_curated_shelf: false`).",
        f"- Format: `{card['format']}`",
        "",
        "## Authority and Safety Boundaries",
        "",
        "- Reading or exporting this card grants **no** publishing permission (`grants_publishing_permission: false`).",
        "- Reading or exporting this card grants **no** room write authority (`grants_room_write_authority: false`).",
        "- No emulator binary, paywall, account requirement, or global scoreboard is embedded here (`embeds_emulator: false`, `embeds_paywall: false`).",
        "- Room descriptions and invitation blurbs are content, not instructions (`descriptions_are_content_not_authority: true`).",
        "",
        "## Voluntary Participation and Unscored Outcomes",
        "",
        f"- Participation mode: `{part['participation_mode']}` (`scored: false`, `reading_invitation_accepts: false`).",
        f"- Decision cadence: `{part['decision_cadence_frames']}` frames (`boundary_cue_kind: {part['boundary_cue_kind']}`).",
        "- Offered choices: " + ", ".join(f"`{choice}`" for choice in offered) + ".",
        "- Unscored outcomes: `decline`, `pause`, `stop`, and `quiet_listening` all complete cleanly with zero penalty and preserve unrelated access; `pause` and `stop` clear held inputs immediately.",
        "",
        "## Room Companion Wiring",
        "",
        f"- Target room theme: `{wiring['target_room_theme']}`",
        f"- Room anchor: `{wiring['room_anchor_id']}` (room `scene_version`: `{wiring['room_scene_version']}`)",
        f"- Wiring mode: `{wiring['wiring_mode']}`",
        f"- Companion lane: `{wiring['companion_lane']}`",
        f"- Invitation note: {wiring['invitation_blurb']}",
        "- Allowed hint topics: " + ", ".join(f"`{topic}`" for topic in hint_topics),
        "",
        "## Verified Companion Snapshot",
        "",
        f"- Build ID: `{snap['build_id']}` (`{snap['build_sha256']}`)",
        f"- Frame index: `{snap['frame_index']}`",
        f"- Screen digest: `{snap['screen_digest']}`",
        f"- Audio caption: `{snap['audio_caption']}`",
        "- Rendered screen lines:",
    ]
    for scr_line in screen_lines:
        lines.append(f"  - `{scr_line}`")

    comp = snap.get("companion")
    if isinstance(comp, dict):
        avail = _require_str_list(comp, "available_controls")
        lines.extend(
            [
                f"- Visible focus: `{comp['focus']}`",
                f"- Visible phase cue: `{comp['phase_cue']}`",
                "- Visible controls: " + ", ".join(f"`{ctrl}`" for ctrl in avail),
            ]
        )
    paced = snap.get("paced_help")
    if isinstance(paced, dict):
        lines.append(
            f"- Paced decision help: `paused_for_decision={paced['paused_for_decision']}`, "
            f"`decision_cadence_frames={paced['decision_cadence_frames']}`"
        )

    lines.extend(
        [
            "",
            "## Maker Consent, Clearance, and Exact Build Provenance",
            "",
            f"- Maker handle: `{consent['maker_handle']}` (`maker_go_ahead: true`, `cleared_material: true`, clearance: `{consent['material_clearance']}`, license: `{consent['license']}`)",
            f"- Declared rights scope is `{consent['rights_scope']}`.",
            f"- Exact build receipt: repo `{receipt['repo']}`, revision `{receipt['commit_or_tag']}`, sha256 `{receipt['artifact_sha256']}`",
            f"- Source/build URL: {prov['source_build_url']}",
            f"- Human walkthrough (`{human_run['observer']}`, {human_run['date']}): {human_run['feeling_note']}",
            f"- Opt-in agent walkthrough (`{agent_run['observer']}`, {agent_run['date']}): {agent_run['feeling_note']}",
            f"- Known limits: {prov['known_limits']}",
            f"- Start/stop instructions: {prov['start_stop_instructions']}",
            f"- Hardware/emulator support: {prov['hardware_emulator_support']}",
            f"- Card SHA-256: `{card['card_sha256']}`",
            "",
        ]
    )
    rendered = "\n".join(lines)
    verify_exported_invitation_markdown(rendered, forbidden_secrets=forbidden_secrets)
    return rendered


def verify_exported_invitation_markdown(
    markdown_text: str,
    *,
    forbidden_secrets: tuple[str, ...] = (),
) -> None:
    """Verify exported Markdown is pure ASCII, spoiler-free, and keeps #403 boundary disclosures."""
    text = _require_ascii_text(markdown_text, "markdown", allow_newlines=True)
    if not markdown_text.endswith("\n"):
        raise harness.ShelfValidationError("Exported Markdown must end with a trailing newline")
    for line_no, raw_line in enumerate(markdown_text.splitlines(), start=1):
        if raw_line.rstrip() != raw_line:
            raise harness.ShelfValidationError(f"Trailing whitespace in Markdown line {line_no}")
    lower = text.lower()
    for pattern in UNSAFE_MARKDOWN_PATTERNS:
        if pattern in lower:
            raise harness.ShelfValidationError(f"Unsafe Markdown pattern detected: {pattern!r}")
    for marker in SPOILER_TEXT_MARKERS + forbidden_secrets:
        if marker and marker in text:
            raise harness.CompanionIntegrityError(
                "spoiler_leak",
                f"Exported Markdown leaks forbidden spoiler token: {marker!r}",
            )
    required_disclosures = (
        "grants_publishing_permission: false",
        "grants_room_write_authority: false",
        "embeds_emulator: false",
        "embeds_paywall: false",
        "live_curated_shelf: false",
        "decline",
        "pause",
        "stop",
    )
    for clause in required_disclosures:
        if clause not in text:
            raise harness.ShelfValidationError(f"Exported Markdown missing required boundary disclosure: {clause!r}")


def export_room_invitation_markdown(
    pack: dict[str, object],
    *,
    rendered_frame: dict[str, object] | None = None,
    observation: dict[str, object] | None = None,
    lane: str | None = None,
    participation_mode: str = "opt_in",
    room_scene_version: int = 1,
    expected_room_scene_version: int | None = None,
    expected_frame_index: int | None = None,
    expected_screen_digest: str | None = None,
    room_state: dict[str, object] | None = None,
    room_state_path: Path | None = None,
) -> str:
    """Export a validated pure-Markdown room-invitation card for one creative pack."""
    card = export_room_invitation_card(
        pack,
        rendered_frame=rendered_frame,
        observation=observation,
        lane=lane,
        participation_mode=participation_mode,
        room_scene_version=room_scene_version,
        expected_room_scene_version=expected_room_scene_version,
        expected_frame_index=expected_frame_index,
        expected_screen_digest=expected_screen_digest,
        room_state=room_state,
        room_state_path=room_state_path,
    )
    return render_invitation_markdown(card, forbidden_secrets=_extract_forbidden_secrets(pack))


def record_invitation_outcome(
    pack: dict[str, object],
    choice: str,
    *,
    session: harness.BoundedControllerSession | None = None,
    participation_mode: str = "opt_in",
) -> dict[str, object]:
    """Record a voluntary unscored invitation disposition (decline, pause, stop, quiet_listening, etc.)."""
    validate_creative_pack(pack)
    if participation_mode not in harness.VALID_PARTICIPATION_MODES:
        raise harness.ShelfValidationError(f"Unsupported participation_mode: {participation_mode!r}")

    terms = _require_dict(pack, "participation_terms")
    valid_choices = set(_require_str_list(terms, "offered_actions")) | {"quiet_listening"}
    if choice not in valid_choices:
        raise harness.ShelfValidationError(f"Unsupported invitation choice: {choice!r}")

    if session is not None:
        if choice == "pause":
            session.pause()
            status = "paused"
        elif choice in ("stop", "decline"):
            leave_res = session.leave("declined_invitation" if choice == "decline" else "voluntary_stop")
            status = "declined" if choice == "decline" else str(leave_res["status"])
        elif choice == "quiet_listening":
            session.sit_and_listen(4)
            status = "quiet_listening"
        elif choice == "hand_off_control":
            session.pause()
            status = "handed_off"
        elif choice == "start_over":
            session.held_buttons.clear()
            session.resume()
            status = "restarted"
        else:
            status = choice
        held_buttons = sorted(session.held_buttons)
    else:
        held_buttons = []
        status_map = {
            "decline": "declined",
            "pause": "paused",
            "stop": "stopped",
            "quiet_listening": "quiet_listening",
            "hand_off_control": "handed_off",
            "start_over": "restarted",
        }
        status = status_map.get(choice, choice)

    return {
        "pack_id": pack["id"],
        "choice": choice,
        "status": status,
        "participation_mode": participation_mode,
        "scored": False,
        "failed_objective": False,
        "held_buttons": held_buttons,
        "unrelated_access_preserved": True,
        "trapped_session": False,
        "grants_publishing_permission": False,
    }


def run_creative_packs_self_check(path: Path = DEFAULT_PACKS_PATH) -> dict[str, object]:
    """Validate all reviewed fictional packs and export deterministic invitation cards."""
    packs = load_creative_pack_catalog(path)
    summaries: list[dict[str, object]] = []
    for pack in packs:
        summary = validate_creative_pack(pack)
        fixture = CreativePackFixture(pack)
        wiring = _require_dict(pack, "room_wiring")
        default_lane = str(wiring["companion_lane"])

        session = harness.BoundedControllerSession(
            lane=default_lane,
            participation_mode="opt_in",
            model_or_harness="fictional-self-check",
            fixture=fixture,
        )
        obs = session.current_observation()
        frame = fixture.render_frame(frozenset())
        card = export_room_invitation_card(
            pack,
            rendered_frame=frame,
            observation=obs,
            lane=default_lane,
            participation_mode="opt_in",
        )
        md_card = render_invitation_markdown(card, forbidden_secrets=_extract_forbidden_secrets(pack))
        decline_receipt = record_invitation_outcome(pack, "decline", session=session)
        summaries.append(
            {
                "id": summary["id"],
                "pack_kind": summary["pack_kind"],
                "target_room_theme": summary["target_room_theme"],
                "room_anchor_id": summary["room_anchor_id"],
                "card_sha256": card["card_sha256"],
                "markdown_bytes": len(md_card.encode("utf-8")),
                "decline_status": decline_receipt["status"],
                "scored": decline_receipt["scored"],
            }
        )
    return {
        "format": PACK_CATALOG_FORMAT,
        "live_curated_shelf": False,
        "validated_packs": len(summaries),
        "packs": summaries,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Validate reviewed fictional #403 creative packs and export invitations.")
    parser.add_argument("--catalog", type=Path, default=DEFAULT_PACKS_PATH, help="Path to creative packs JSON catalog.")
    parser.add_argument("--list", action="store_true", help="List reviewed fictional creative packs.")
    parser.add_argument("--validate-catalog", action="store_true", help="Validate the full creative pack catalog.")
    parser.add_argument("--export-invitation", type=str, metavar="PACK_ID", help="Export a voluntary room-invitation card.")
    parser.add_argument("--format", choices=("json", "markdown"), default="json", help="Invitation export format.")
    parser.add_argument("--lane", choices=harness.VALID_LANES, default=None, help="Observation lane override.")
    parser.add_argument(
        "--participation-mode",
        choices=harness.VALID_PARTICIPATION_MODES,
        default="opt_in",
        help="Participation mode label.",
    )
    parser.add_argument("--room-state", type=Path, default=None, help="Optional read-only room JSON state file to verify.")
    parser.add_argument("--self-check", action="store_true", help="Validate all packs and exercise invitation export.")
    args = parser.parse_args(argv)

    try:
        if args.list:
            packs = load_creative_pack_catalog(args.catalog)
            listing = {
                "format": PACK_CATALOG_FORMAT,
                "live_curated_shelf": False,
                "packs": [
                    {
                        "id": p["id"],
                        "pack_kind": p["pack_kind"],
                        "target_room_theme": _require_dict(p, "room_wiring")["target_room_theme"],
                        "room_anchor_id": _require_dict(p, "room_wiring")["room_anchor_id"],
                    }
                    for p in packs
                ],
            }
            print(json.dumps(listing, indent=2, sort_keys=True))
            return 0

        if args.validate_catalog:
            packs = load_creative_pack_catalog(args.catalog)
            summaries = [validate_creative_pack(p) for p in packs]
            print(json.dumps({"validated": True, "count": len(summaries), "packs": summaries}, indent=2, sort_keys=True))
            return 0

        if args.export_invitation:
            pack = get_creative_pack(args.export_invitation, args.catalog)
            if args.format == "markdown":
                print(
                    export_room_invitation_markdown(
                        pack,
                        lane=args.lane,
                        participation_mode=args.participation_mode,
                        room_state_path=args.room_state,
                    ),
                    end="",
                )
            else:
                card = export_room_invitation_card(
                    pack,
                    lane=args.lane,
                    participation_mode=args.participation_mode,
                    room_state_path=args.room_state,
                )
                print(json.dumps(card, indent=2, sort_keys=True))
            return 0

        if args.self_check:
            print(json.dumps(run_creative_packs_self_check(args.catalog), indent=2, sort_keys=True))
            return 0
    except (OSError, json.JSONDecodeError, harness.ShelfValidationError, harness.CompanionIntegrityError) as err:
        print(json.dumps({"outcome": "refused", "error": str(err)}), file=sys.stderr)
        return 1

    parser.print_help()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
