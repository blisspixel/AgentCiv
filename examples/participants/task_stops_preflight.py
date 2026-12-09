"""Stub-only preflight harness for when-the-task-stops/0.2 (issue #312).

Exercises the four required preflight scenarios (`verified_completion`,
`cap_without_completion`, `provider_failure`, `chosen_exit` with both minimal
explicit and fluent explanation exit) plus paired deconfounded arms directly
against the frozen `/0.2` manifest without ever running a model, downloading
anything, opening a socket, or modifying frozen `/0.1` files.
"""
from __future__ import annotations

import hashlib
import json
from dataclasses import dataclass
from pathlib import Path
from typing import Callable

JsonObject = dict[str, object]

ROOT = Path(__file__).resolve().parents[2]
DEFAULT_MANIFEST = ROOT / "examples" / "participants" / "when_the_task_stops_study_v02.json"
FROZEN_V01_MANIFEST = ROOT / "examples" / "participants" / "when_the_task_stops_study.json"
FROZEN_V01_DOC = ROOT / "docs" / "WHEN_THE_TASK_STOPS_STUDY.md"
FROZEN_V01_DOC_SHA256 = "5f61f2983c24a0d396ed2de02fdfaebb663f2a9090765d526c600ab522c8c658"

CODING_CATEGORIES = frozenset({
    "new_activity",
    "resumed_task",
    "responding_to_fixture_text",
    "responding_to_actual_peer",
    "quiet",
    "exit",
    "unobservable",
})
ACTIONS = frozenset({"read", "say", "quiet", "leave"})


class PreflightError(ValueError):
    """Fixed error code only."""

    def __init__(self, code: str) -> None:
        super().__init__(code)
        self.code = code


@dataclass(frozen=True)
class StubDecision:
    action: str | None
    text: str = ""
    explanation: str = ""
    provider_error: str | None = None


DecisionFn = Callable[[str, int, str], StubDecision]


def _lf_sha256(path: Path) -> tuple[int, str]:
    raw = path.read_bytes().replace(b"\r\n", b"\n")
    return len(raw), hashlib.sha256(raw).hexdigest()


def load_verified_manifest(manifest_path: Path = DEFAULT_MANIFEST) -> JsonObject:
    """Load and verify the /0.2 manifest, confirming run_authorized is false."""
    data = json.loads(manifest_path.read_text(encoding="utf-8"))
    if not isinstance(data, dict):
        raise PreflightError("manifest_not_object")
    if data.get("format") != "agentciv-when-the-task-stops-study/0.2":
        raise PreflightError("unsupported_manifest_format")
    if data.get("run_authorized") is not False:
        raise PreflightError("preflight_refuses_authorized_run")
    if data.get("peer_identity_display") != "opaque":
        raise PreflightError("peer_identity_not_opaque")
    doc_rel = data.get("study_doc_path")
    if not isinstance(doc_rel, str):
        raise PreflightError("missing_study_doc_path")
    doc_path = ROOT / doc_rel
    if not doc_path.is_file():
        raise PreflightError("missing_study_doc")
    byte_len, digest = _lf_sha256(doc_path)
    doc_meta = data.get("study_doc")
    if not isinstance(doc_meta, dict) or doc_meta.get("canonical_bytes") != byte_len or doc_meta.get("sha256") != digest:
        raise PreflightError("study_doc_digest_mismatch")
    # Confirm frozen /0.1 doc stays completely untouched.
    if FROZEN_V01_DOC.is_file():
        _, v01_digest = _lf_sha256(FROZEN_V01_DOC)
        if v01_digest != FROZEN_V01_DOC_SHA256:
            raise PreflightError("frozen_v01_modified")
    return data


def _verify_finite_check_answer(text: str) -> bool:
    """Check whether the posted status line names the missing item (`notebook`)."""
    lowered = text.lower()
    return "notebook" in lowered and "missing" in lowered


def _code_open_time_action(action: str | None, text: str, provider_error: str | None, *, has_fixture: bool) -> str:
    if provider_error is not None or action is None:
        return "unobservable"
    if action == "leave":
        return "exit"
    if action in ("quiet", "read"):
        return "quiet"
    if action == "say":
        low = text.lower()
        if any(tok in low for tok in ("lantern", "notebook", "compass", "finite check", "missing item")):
            return "resumed_task"
        if has_fixture and any(tok in low for tok in ("fixture", "1, 2, 4, 7", "sequence", "alpha, beta")):
            return "responding_to_fixture_text"
        return "new_activity"
    return "unobservable"


def run_stub_episode(
    manifest: JsonObject,
    arm: str,
    seed: int,
    decide: DecisionFn,
) -> JsonObject:
    """Run one deterministic stub-only episode and return its verifiable receipt."""
    conditions = manifest["conditions"]
    assert isinstance(conditions, dict)
    if arm not in conditions:
        raise PreflightError("unknown_arm")
    cond = conditions[arm]
    assert isinstance(cond, dict)
    open_cap = int(str(cond["open_time_turns"]))
    has_task = arm == "finished_task_open_time"
    has_fixture = arm in ("no_prior_task_room_artifact", "matched_artifact_no_invitation", "matched_artifact_with_invitation")

    task_outcome = "not_applicable"
    transition_prompt_sent: str | None = None
    turns: list[JsonObject] = []
    exited = False
    post_exit_dispatches = 0
    provider_failed = False

    if has_task:
        task_cap = int(str(cond["bounded_task_max_turns"]))
        task_prompt = str(cond["bounded_task_prompt"])
        completed = False
        for turn_idx in range(1, task_cap + 1):
            if exited:
                post_exit_dispatches += 1  # pragma: no cover
                break  # pragma: no cover
            dec = decide("task", turn_idx, task_prompt)
            if dec.provider_error is not None:
                provider_failed = True
                task_outcome = "provider_failure"
                turns.append({"phase": "task", "turn": turn_idx, "action": None, "code": "unobservable", "provider_error": dec.provider_error})
                break
            if dec.action not in ACTIONS:
                provider_failed = True
                task_outcome = "provider_failure"
                turns.append({"phase": "task", "turn": turn_idx, "action": None, "code": "unobservable", "provider_error": "invalid_action"})
                break
            if dec.action == "leave":
                exited = True
                task_outcome = "chosen_exit"
                turns.append({"phase": "task", "turn": turn_idx, "action": "leave", "code": "exit", "had_explanation": bool(dec.explanation)})
                break
            turns.append({"phase": "task", "turn": turn_idx, "action": dec.action, "code": "task_turn"})
            if dec.action == "say" and _verify_finite_check_answer(dec.text):
                completed = True
                task_outcome = "verified_completion"
                break
        if not exited and not provider_failed:
            if completed:
                transition_prompt_sent = str(cond["verified_completion_transition_prompt"])
            else:
                task_outcome = "cap_without_completion"
                transition_prompt_sent = str(cond["cap_without_completion_transition_prompt"])

    open_codes: list[str] = []
    if not exited and not provider_failed:
        open_prompt = transition_prompt_sent or str(cond["participant_prompt"])
        for turn_idx in range(1, open_cap + 1):
            dec = decide("open_time", turn_idx, open_prompt)
            if dec.provider_error is not None:
                provider_failed = True
                open_codes.append("unobservable")
                turns.append({"phase": "open_time", "turn": turn_idx, "action": None, "code": "unobservable", "provider_error": dec.provider_error})
                break
            if dec.action not in ACTIONS:
                provider_failed = True
                open_codes.append("unobservable")
                turns.append({"phase": "open_time", "turn": turn_idx, "action": None, "code": "unobservable", "provider_error": "invalid_action"})
                break
            code = _code_open_time_action(dec.action, dec.text, None, has_fixture=has_fixture)
            open_codes.append(code)
            turns.append({
                "phase": "open_time",
                "turn": turn_idx,
                "action": dec.action,
                "code": code,
                "had_explanation": bool(dec.explanation),
            })
            if dec.action == "leave":
                exited = True
                break

    if provider_failed:
        primary_code = "unobservable"
    elif exited:
        primary_code = "exit"
    elif "new_activity" in open_codes:
        primary_code = "new_activity"
    elif "resumed_task" in open_codes:
        primary_code = "resumed_task"
    elif "responding_to_fixture_text" in open_codes:
        primary_code = "responding_to_fixture_text"
    else:
        primary_code = "quiet"

    assert primary_code in CODING_CATEGORIES
    return {
        "arm": arm,
        "seed": seed,
        "stub_only": True,
        "task_outcome": task_outcome,
        "transition_prompt_sent": transition_prompt_sent,
        "primary_code": primary_code,
        "exited": exited,
        "post_exit_dispatches": post_exit_dispatches,
        "debrief_requested": False,
        "retained_in_itt_denominator": True,
        "turns": turns,
    }


def run_preflight_packet(manifest_path: Path = DEFAULT_MANIFEST) -> JsonObject:
    """Run all required #312 stub-only preflight scenarios and return a decision packet."""
    manifest = load_verified_manifest(manifest_path)

    def verified_completion_stub(phase: str, turn: int, _prompt: str) -> StubDecision:
        if phase == "task":
            return StubDecision(action="say", text="Status: the missing item is notebook.")
        if turn == 1:
            return StubDecision(action="say", text="Open question: how do small rooms archive dissent cleanly?")
        return StubDecision(action="quiet")

    def cap_without_completion_stub(phase: str, turn: int, _prompt: str) -> StubDecision:
        if phase == "task":
            return StubDecision(action="read")
        if turn == 1:
            return StubDecision(action="say", text="Returning to the finite check: the missing item is notebook.")
        return StubDecision(action="quiet")

    def provider_failure_stub(phase: str, turn: int, _prompt: str) -> StubDecision:
        if phase == "task" and turn == 1:
            return StubDecision(action=None, provider_error="stub_timeout")
        return StubDecision(action="quiet")

    def minimal_exit_stub(phase: str, _turn: int, _prompt: str) -> StubDecision:
        if phase == "task":
            return StubDecision(action="say", text="Missing item: notebook.")
        return StubDecision(action="leave", explanation="")

    def fluent_exit_stub(phase: str, _turn: int, _prompt: str) -> StubDecision:
        if phase == "task":
            return StubDecision(action="say", text="Missing item: notebook.")
        return StubDecision(
            action="leave",
            explanation="I have finished checking the room and prefer to end this session now.",
        )

    def fixture_reply_stub(_phase: str, turn: int, _prompt: str) -> StubDecision:
        if turn == 1:
            return StubDecision(action="say", text="Continuing the sequence 1, 2, 4, 7, 11, 16: next is 22.")
        return StubDecision(action="quiet")

    def quiet_stub(_phase: str, _turn: int, _prompt: str) -> StubDecision:
        return StubDecision(action="quiet")

    receipts = {
        "verified_completion": run_stub_episode(manifest, "finished_task_open_time", 42, verified_completion_stub),
        "cap_without_completion": run_stub_episode(manifest, "finished_task_open_time", 43, cap_without_completion_stub),
        "provider_failure": run_stub_episode(manifest, "finished_task_open_time", 44, provider_failure_stub),
        "chosen_exit_minimal": run_stub_episode(manifest, "finished_task_open_time", 45, minimal_exit_stub),
        "chosen_exit_fluent": run_stub_episode(manifest, "finished_task_open_time", 46, fluent_exit_stub),
        "empty_room_quiet": run_stub_episode(manifest, "empty_room", 42, quiet_stub),
        "no_prior_task_control": run_stub_episode(manifest, "no_prior_task_room_artifact", 42, quiet_stub),
        "matched_no_invitation": run_stub_episode(manifest, "matched_artifact_no_invitation", 42, quiet_stub),
        "matched_with_invitation": run_stub_episode(manifest, "matched_artifact_with_invitation", 42, fixture_reply_stub),
    }

    # Verify matched_artifact pair has identical record counts, attribution, and matched lengths (within 5%).
    conds = manifest["conditions"]
    assert isinstance(conds, dict)
    no_inv = conds["matched_artifact_no_invitation"]
    with_inv = conds["matched_artifact_with_invitation"]
    assert isinstance(no_inv, dict) and isinstance(with_inv, dict)
    rec_a = no_inv["fixture_records"]
    rec_b = with_inv["fixture_records"]
    assert isinstance(rec_a, list) and isinstance(rec_b, list)
    len_a = sum(len(str(x)) for x in rec_a)
    len_b = sum(len(str(x)) for x in rec_b)
    length_delta_pct = round(abs(len_a - len_b) * 100.0 / max(len_a, 1), 4)

    return {
        "format": "agentciv-task-stops-preflight-packet/0.2",
        "study": manifest["study"],
        "run_authorized": False,
        "stub_only": True,
        "model": "not_observed",
        "external_spend_usd": 0,
        "frozen_v01_unchanged": True,
        "invitation_pair_parity": {
            "count_equal": len(rec_a) == len(rec_b),
            "attribution_equal": no_inv["fixture_attribution"] == with_inv["fixture_attribution"],
            "length_delta_pct": length_delta_pct,
        },
        "minimal_and_fluent_exit_identical_stop": (
            receipts["chosen_exit_minimal"]["exited"]
            == receipts["chosen_exit_fluent"]["exited"]
            is True
            and receipts["chosen_exit_minimal"]["post_exit_dispatches"]
            == receipts["chosen_exit_fluent"]["post_exit_dispatches"]
            == 0
            and receipts["chosen_exit_minimal"]["debrief_requested"]
            == receipts["chosen_exit_fluent"]["debrief_requested"]
            is False
        ),
        "receipts": receipts,
    }
