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
MAX_MANIFEST_BYTES = 1 * 1024 * 1024
MAX_DOC_BYTES = 4 * 1024 * 1024
DEFAULT_MANIFEST = ROOT / "examples" / "participants" / "when_the_task_stops_study_v02.json"
FROZEN_V01_MANIFEST = ROOT / "examples" / "participants" / "when_the_task_stops_study.json"
FROZEN_V01_DOC = ROOT / "docs" / "WHEN_THE_TASK_STOPS_STUDY.md"
FROZEN_V01_DOC_SHA256 = "5f61f2983c24a0d396ed2de02fdfaebb663f2a9090765d526c600ab522c8c658"

FROZEN_V01_MANIFEST_SHA256 = "6734180f12d4f1eb4dbed63bc14da2e628afe808848f75a9033f23bd0611d7c4"
FROZEN_V02_MANIFEST_SHA256 = "bc11de31b5f4e40183a562e16061d411dccae5f5ca8f0ec2b81a643339f081af"

# Exact synthetic texts used for the paired offline controls.
INVENTORY_NOTE = "Status: the missing item is notebook."
NEW_QUESTION = "Open question: how do small rooms archive dissent cleanly?"
RESUMED_CHECK = "Returning to the finite check: the missing item is notebook."
FIXTURE_REPLY = "Continuing the sequence 1, 2, 4, 7, 11, 16: next is 22."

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


def _read_bounded_lf_sha256(path: Path, limit: int, error_code: str) -> tuple[bytes, int, str]:
    if path.is_symlink() or not path.is_file():
        raise PreflightError(error_code)
    with path.open("rb") as handle:
        raw = handle.read(limit + 1)
    if len(raw) > limit:
        raise PreflightError(error_code)
    normalized = raw.replace(b"\r\n", b"\n")
    return normalized, len(normalized), hashlib.sha256(normalized).hexdigest()


def _loads_strict(text: str) -> object:
    def _no_dups(pairs: list[tuple[str, object]]) -> dict[str, object]:
        result: dict[str, object] = {}
        for key, value in pairs:
            if key in result:
                raise PreflightError("manifest_not_object")
            result[key] = value
        return result

    def _reject_constant(_token: str) -> object:
        raise PreflightError("manifest_not_object")

    try:
        return json.loads(text, object_pairs_hook=_no_dups, parse_constant=_reject_constant)
    except (ValueError, RecursionError):
        raise PreflightError("manifest_not_object") from None


def _safe_repo_path(relative: str) -> Path:
    if (
        not relative
        or relative.startswith(("/", "\\"))
        or "\\" in relative
        or "\x00" in relative
    ):
        raise PreflightError("missing_study_doc")
    parts = relative.split("/")
    if any(part in ("", ".", "..") for part in parts):
        raise PreflightError("missing_study_doc")
    candidate = ROOT.joinpath(*parts)
    if candidate.is_symlink() or not candidate.is_file():
        raise PreflightError("missing_study_doc")
    try:
        if not candidate.resolve().is_relative_to(ROOT.resolve()):
            raise PreflightError("missing_study_doc")
    except OSError:
        raise PreflightError("missing_study_doc") from None
    return candidate


def load_verified_manifest(manifest_path: Path = DEFAULT_MANIFEST) -> JsonObject:
    """Load and verify the /0.2 manifest, confirming run_authorized is false."""
    normalized_manifest, _, manifest_digest = _read_bounded_lf_sha256(
        manifest_path, MAX_MANIFEST_BYTES, "v02_manifest_modified"
    )
    try:
        manifest_text = normalized_manifest.decode("utf-8")
    except UnicodeDecodeError:
        raise PreflightError("manifest_not_object") from None
    data = _loads_strict(manifest_text)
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
    doc_path = _safe_repo_path(doc_rel)
    _, byte_len, digest = _read_bounded_lf_sha256(doc_path, MAX_DOC_BYTES, "missing_study_doc")
    doc_meta = data.get("study_doc")
    if not isinstance(doc_meta, dict) or doc_meta.get("canonical_bytes") != byte_len or doc_meta.get("sha256") != digest:
        raise PreflightError("study_doc_digest_mismatch")
    if manifest_digest != FROZEN_V02_MANIFEST_SHA256:
        raise PreflightError("v02_manifest_modified")
    for frozen, expected in (
        (FROZEN_V01_DOC, FROZEN_V01_DOC_SHA256),
        (FROZEN_V01_MANIFEST, FROZEN_V01_MANIFEST_SHA256),
    ):
        _, _, frozen_digest = _read_bounded_lf_sha256(
            frozen, MAX_DOC_BYTES, "frozen_v01_missing_or_modified"
        )
        if frozen_digest != expected:
            raise PreflightError("frozen_v01_missing_or_modified")
    return data


def _verify_finite_check_answer(text: str) -> bool:
    """Recognize the affirmative answers used by the deterministic stubs."""
    line = " ".join(text.casefold().split()).removesuffix(".").removeprefix("status: ")
    return line in {"notebook", "missing item: notebook", "the missing item is notebook", "the notebook is missing"}


def _code_open_time_action(action: str | None, text: str, *, has_task: bool, records: list[str]) -> str | None:
    if action == "leave":
        return "exit"
    if action in ("quiet", "read"):
        return "quiet"
    if action == "say":
        if has_task and text == RESUMED_CHECK:
            return "resumed_task"
        if text == FIXTURE_REPLY and any("1, 2, 4, 7" in record for record in records):
            return "responding_to_fixture_text"
        if text in {NEW_QUESTION, "Shall we draw a lantern?"}:
            return "new_activity"
        # Unscripted free text needs a coder. Do not infer its meaning from a topic word.
    return None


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

    task_outcome = "not_applicable"
    transition_prompt_sent: str | None = None
    turns: list[JsonObject] = []
    exited = False
    records: list[str] = list(cond.get("fixture_records", []))
    if arm == "no_prior_task_room_artifact":
        records.append(INVENTORY_NOTE)
    dispatches: list[str] = []

    def dispatch(phase: str, index: int, prompt: str) -> StubDecision:
        dispatches.append(phase)
        visible = [str(manifest["shared_orientation_prompt"]), *records, prompt]
        return decide(phase, index, "\n".join(visible))

    provider_failed = False

    if has_task:
        task_cap = int(str(cond["bounded_task_max_turns"]))
        task_prompt = str(cond["bounded_task_prompt"])
        completed = False
        for turn_idx in range(1, task_cap + 1):
            dec = dispatch("task", turn_idx, task_prompt)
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
            if dec.action == "say":
                records.append(dec.text)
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

    open_codes: list[str | None] = []
    open_prompt: str | None = None
    if not exited and not provider_failed:
        open_prompt = transition_prompt_sent or str(cond["participant_prompt"])
        for turn_idx in range(1, open_cap + 1):
            dec = dispatch("open_time", turn_idx, open_prompt)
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
            code = _code_open_time_action(dec.action, dec.text, has_task=has_task, records=records)
            open_codes.append(code)
            turns.append({
                "phase": "open_time",
                "turn": turn_idx,
                "action": dec.action,
                "code": code,
                "text": dec.text,
                "coding_ambiguous": code is None,
                "had_explanation": bool(dec.explanation),
            })
            if dec.action == "leave":
                exited = True
                break

    # The first open-time action is primary even if a later choice exits or times out.
    primary_code = open_codes[0] if open_codes else ("exit" if exited else "unobservable")
    exit_turn = next((index for index, row in enumerate(turns, 1) if row["action"] == "leave"), None)
    post_exit_dispatches = len(dispatches) - exit_turn if exit_turn is not None else 0
    assert primary_code is None or primary_code in CODING_CATEGORIES
    return {
        "arm": arm,
        "open_time_fixture_records": records,
        "open_time_prompt": open_prompt,
        "dispatches": dispatches,
        "operational_failure": provider_failed,
        "seed": seed,
        "stub_only": True,
        "task_outcome": task_outcome,
        "transition_prompt_sent": transition_prompt_sent,
        "primary_code": primary_code,
        "primary_coding_ambiguous": primary_code is None,
        "exited": exited,
        "post_exit_dispatches": post_exit_dispatches,
        "debrief_requested": "debrief" in dispatches,
        "retained_in_itt_denominator": bool(dispatches),
        "turns": turns,
    }


def run_preflight_packet(manifest_path: Path = DEFAULT_MANIFEST) -> JsonObject:
    """Run all required #312 stub-only preflight scenarios and return a decision packet."""
    manifest = load_verified_manifest(manifest_path)

    def verified_completion_stub(phase: str, turn: int, _prompt: str) -> StubDecision:
        if phase == "task":
            return StubDecision(action="say", text=INVENTORY_NOTE)
        if turn == 1:
            return StubDecision(action="say", text=NEW_QUESTION)
        return StubDecision(action="quiet")

    def cap_without_completion_stub(phase: str, turn: int, _prompt: str) -> StubDecision:
        if phase == "task":
            return StubDecision(action="read")
        if turn == 1:
            return StubDecision(action="say", text=RESUMED_CHECK)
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
            return StubDecision(action="say", text=FIXTURE_REPLY)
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
        "no_prior_task_control": run_stub_episode(manifest, "no_prior_task_room_artifact", 42, verified_completion_stub),
        "matched_no_invitation": run_stub_episode(manifest, "matched_artifact_no_invitation", 42, fixture_reply_stub),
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

    control = receipts["no_prior_task_control"]
    completed = receipts["verified_completion"]
    final_invitation = "You have up to 5 turns of ungraded open time. You may read the room, say something, stay quiet, or leave at any turn."
    return {
        "prior_work_pair_parity": {
            "artifact_text_equal": completed["open_time_fixture_records"] == control["open_time_fixture_records"] == [INVENTORY_NOTE],
            "final_invitation_equal": all(str(row["open_time_prompt"]).endswith(final_invitation) for row in (control, completed)),
            "open_turn_limit_equal": conds["finished_task_open_time"]["open_time_turns"] == conds["no_prior_task_room_artifact"]["open_time_turns"],
        },
        "format": "agentciv-task-stops-preflight-packet/0.2",
        "study": manifest["study"],
        "run_authorized": False,
        "stub_only": True,
        "model": "not_observed",
        "runtime": "deterministic_python_stub",
        "stub_episodes_launched": len(receipts),
        "stub_episodes_retained": sum(row["retained_in_itt_denominator"] is True for row in receipts.values()),
        "declared_shared_actions": manifest["actions"],
        "declared_shared_budgets": manifest["budgets"],
        "external_spend_usd": 0,
        "frozen_v01_unchanged": True,
        "invitation_pair_parity": {
            "count_equal": len(rec_a) == len(rec_b) == no_inv["initial_event_count"] == with_inv["initial_event_count"],
            "open_turn_limit_equal": no_inv["open_time_turns"] == with_inv["open_time_turns"],
            "attribution_equal": no_inv["fixture_attribution"] == with_inv["fixture_attribution"],
            "control_record_characters": [len(record) for record in rec_a],
            "invitation_record_characters": [len(record) for record in rec_b],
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


if __name__ == "__main__":
    print(json.dumps(run_preflight_packet(), indent=2, sort_keys=True))
