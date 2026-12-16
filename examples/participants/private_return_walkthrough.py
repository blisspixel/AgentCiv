"""Dual-host private return and fresh agency walkthrough (issue #313).

Composes the existing local room (`local_encounter.py`, `encounter_client.py`,
`encounter_return.py`), collaboration extension (`continuity_note`, objection,
revised correction), durable scoped stopping (`agentciv-runtime`), and archive
fork (`agentciv-archive export` + `local_encounter.fork`) on either the Python
or Rust loopback host.

Limits. Deterministic synthetic fixture walkthrough: no model is called, no
network call leaves loopback, no credential or private note enters room history
or public reports, and no claim is made about subjective continuity or inner
experience.
"""
from __future__ import annotations

import argparse
from dataclasses import dataclass
import hashlib
import json
import os
import re
import secrets
import socket
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "examples" / "http-commons"))
import collaboration as civic  # noqa: E402
import durable_gathering as durable  # noqa: E402
import encounter_client as client  # noqa: E402
import encounter_private as private  # noqa: E402
import encounter_return as ret  # noqa: E402
import local_encounter as operator  # noqa: E402
import mock_collaboration as mock  # noqa: E402
import walk  # noqa: E402

JsonObject = dict[str, object]

WORLD = "civ:private-return-walkthrough"
FORK_WORLD = "civ:private-return-fork"
RUNTIME_ID = "runtime:private-return"
ACTIVITY = "activity:return-thread"

RETURNING = "agent:returning"
PEER = "agent:peer"
UNRELATED = "agent:unrelated"
REVOKED = "agent:revoked"
FORK_BRANCH_A = "agent:fork-branch-a"
FORK_BRANCH_B = "agent:fork-branch-b"


def _free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        sock.bind(("127.0.0.1", 0))
        return int(sock.getsockname()[1])


def _write_private_note(path: Path, payload: JsonObject) -> str:
    raw = (json.dumps(payload, indent=2, sort_keys=True) + "\n").encode("utf-8")
    private.write_new(path, raw)
    return hashlib.sha256(raw).hexdigest()


def _rotate_and_revoke(state: Path, returning_cfg_path: Path, returning_principal: str, revoked_principal: str) -> tuple[str, str]:
    """Rotate returning caller's token and revoke the revoked control principal's grant."""
    host_path = state / "host.json"
    host_cfg = json.loads(host_path.read_text(encoding="utf-8"))
    creds = host_cfg["credentials"]
    assert isinstance(creds, list)
    new_token = secrets.token_urlsafe(32)
    old_returning_token = ""
    kept: list[JsonObject] = []
    for row in creds:
        if row["principal"] == revoked_principal:
            continue
        if row["principal"] == returning_principal:
            old_returning_token = str(row["token"])
            row = {**row, "token": new_token}
        kept.append(row)
    host_cfg["credentials"] = kept
    private.replace_private(host_path, (json.dumps(host_cfg, indent=2) + "\n").encode("utf-8"))

    client_cfg = json.loads(returning_cfg_path.read_text(encoding="utf-8"))
    client_cfg["token"] = new_token
    private.replace_private(returning_cfg_path, (json.dumps(client_cfg, indent=2) + "\n").encode("utf-8"))
    return old_returning_token, new_token


def _find_client_config(initialized: JsonObject, principal: str) -> Path:
    rows = initialized["clients"]
    assert isinstance(rows, list)
    for row in rows:
        obj = civic.object_value(row)
        if obj.get("principal") == principal:
            return Path(str(obj["config"]))
    raise ValueError(f"missing_client_config:{principal}")


def _scan_files_for_forbidden(paths: list[Path], forbidden: list[str]) -> list[str]:
    hits: list[str] = []
    for root in paths:
        if not root.exists():
            continue
        files = [root] if root.is_file() else [p for p in root.rglob("*") if p.is_file()]
        for fp in files:
            raw = fp.read_bytes()
            for needle in forbidden:
                if not needle:
                    continue
                if needle.encode("utf-8") in raw:
                    hits.append(fp.name)
                    break
    return sorted(set(hits))


def _handoff_sizes(records: list[str]) -> tuple[int, int]:
    """Compare two compact UTF-8 renderings of otherwise identical events."""
    with_note = without_note = 0
    for raw in records:
        event = json.loads(raw)
        encoded = json.dumps(event, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
        with_note += len(encoded)
        revision = event["body"].get("artifact_revision")
        if isinstance(revision, dict) and "continuity_note" in revision:
            del revision["continuity_note"]
            encoded = json.dumps(event, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
        without_note += len(encoded)
    return with_note, without_note


# Count Unicode word runs and individual non-whitespace punctuation marks.
# A line feed between complete segments costs one byte and zero tokens.
_RETURN_TOKEN = re.compile(r"\w+|[^\w\s]")
RETURN_TOKEN_LIMIT = 1024


def _return_exposure(records: list[str], selected_note: str | None, limit: int) -> JsonObject:
    """Pack whole segments in source order and receipt the material that fit."""
    segments = [] if selected_note is None else [selected_note]
    used = sum(len(_RETURN_TOKEN.findall(segment)) for segment in segments)
    if used > limit:
        raise ValueError("selected_handoff_exceeds_budget")
    for raw in records:
        count = len(_RETURN_TOKEN.findall(raw))
        if used + count > limit:
            break
        segments.append(raw)
        used += count

    exposed: list[JsonObject] = []
    event_segments = segments if selected_note is None else segments[1:]
    for raw in event_segments:
        event_id, kind, submission = walk.submission_in(json.loads(raw))
        original = raw.encode("utf-8")
        exposed.append({
            "event_id": event_id, "kind": kind, "submission_id": submission,
            "source_sha256": hashlib.sha256(original).hexdigest(), "source_bytes": len(original),
        })
    payload = "\n".join(segments)
    return {
        "token_limit": limit,
        "tokens_exposed": len(_RETURN_TOKEN.findall(payload)),
        "utf8_bytes_exposed": len(payload.encode("utf-8")),
        "private_handoff_exposed": selected_note is not None,
        "private_handoff_tokens": len(_RETURN_TOKEN.findall(selected_note or "")),
        "events_exposed": exposed,
        "events_omitted": len(records) - len(exposed),
    }


def _require(condition: bool, code: str) -> None:
    if not condition:
        raise ValueError(code)


@dataclass(frozen=True)
class _Story:
    artifact: str = "artifact:archive-plan"
    note: str = "On return, inspect the unfinished archive plan and read any earlier objection before choosing."
    original: str = "Unfinished archive plan v1 citing initial draft assumptions."
    aim: str = "Compare two archive index layouts before closing the draft."
    hint: str = "Check any peer objection or source revision before adopting a layout."
    objection: str = "Objection: draft v1 omits checksums for older revisions."
    correction: str = "Corrected archive layout with per-revision SHA-256 checksums."
    notice: str = "Decision archive-layout-q1 closed while agent:returning was away; reason: scheduled review window ended. Absence is recorded as absent, not assent or a vote."


_MAP = _Story(
    artifact="artifact:crossing",
    note="Check the crossing and any objections when the map reopens.",
    original="2026-12-14 Map v1: crossing EAST.",
    aim="Find a name for the crossing.",
    hint="Check the current map before suggesting a name.",
    objection="Objection: the crossing has moved.",
    correction="2026-12-15 Map v2: crossing WEST.",
    notice="Decision crossing-name closed while agent:returning was away. The naming window ended. Absence counts as no vote.",
)


def _map_evidence(records: list[str]) -> str:
    """Check delivered fixture events without inferring a choice from their availability."""
    events = [json.loads(raw) for raw in records]
    revisions = [event["body"]["artifact_revision"] for event in events if event["kind"] == "artifact.recorded"]
    _require(len(revisions) in (1, 2), "unexpected_map_revision_count")
    original = revisions[0]
    _require(original["artifact_id"] == _MAP.artifact and original["from"] == RETURNING
             and original["revision"] == 1 and original["body"]["text"] == _MAP.original,
             "wrong_map_origin")
    if len(revisions) == 1:
        return "correction_missing"
    update = revisions[1]
    _require(update["artifact_id"] == _MAP.artifact and update["from"] == PEER
             and update["body"]["text"] == _MAP.correction
             and update.get("derived_from") == {"from": RETURNING, "artifact_id": _MAP.artifact, "revision": 1},
             "wrong_map_correction")
    return "correction_delivered"


def run_walkthrough(
    output: Path,
    *,
    host: str = "python",
    scenario: str = "archive",
    reader_binary: Path | None = None,
    archive_binary: Path | None = None,
    runtime_binary: Path | None = None,
    host_binary: Path | None = None,
) -> JsonObject:
    """Run the full composed #313 walkthrough on either the python or rust host."""
    if host not in ("python", "rust"):
        raise ValueError("invalid_host")
    if scenario not in ("archive", "map"):
        raise ValueError("invalid_scenario")
    story = _MAP if scenario == "map" else _Story()
    output.mkdir(parents=True, exist_ok=False)

    needed: list[str] = []
    if reader_binary is None:
        needed.append("agentciv-reader")
    if archive_binary is None:
        needed.append("agentciv-archive")
    if runtime_binary is None:
        needed.append("agentciv-runtime")
    if host == "rust" and host_binary is None:
        needed.append("agentciv-host")
    built = walk.build_rust_binaries(*needed) if needed else {}
    reader_bin = reader_binary or built["agentciv-reader"]
    archive_bin = archive_binary or built["agentciv-archive"]
    runtime_bin = runtime_binary or built["agentciv-runtime"]
    native_host = host_binary or built.get("agentciv-host")

    private_sentinel = f"PRIVATE_SENTINEL_{secrets.token_hex(16)}"

    with tempfile.TemporaryDirectory(prefix="agentciv-private-return-") as tmp:
        root = Path(tmp).resolve()
        room_state = root / "room"
        private_interior = root / "participant-private-interior"
        private.create_directory(private_interior)

        # 1. Voluntary participant-only private note (NEVER submitted to room).
        private_note_path = private_interior / "voluntary-private-note.json"
        private_note_before_sha = _write_private_note(private_note_path, {
            "format": "agentciv-private-note/0.1-example",
            "owner": RETURNING,
            "stored_in_room": False,
            "sentinel": private_sentinel,
            "note": story.note,
        })

        # Initialize room on loopback with returning, peer, unrelated, and revoked principals.
        port = _free_port()
        initialized = operator.initialize(
            room_state,
            WORLD,
            writers=[RETURNING, PEER],
            readers=[UNRELATED, REVOKED],
            port=port,
        )
        returning_cfg = _find_client_config(initialized, RETURNING)
        peer_cfg = _find_client_config(initialized, PEER)
        unrelated_cfg = _find_client_config(initialized, UNRELATED)
        revoked_cfg = _find_client_config(initialized, REVOKED)
        origin = str(initialized["origin"])

        # Configure durable scoped stopping runtime (agentciv-runtime).
        runtime_dir = root / "runtime"
        runtime_dir.mkdir(parents=True, exist_ok=True)
        runtime_cfg = runtime_dir / "runtime.json"
        admin_tok = secrets.token_urlsafe(32)
        ctrl_tok = secrets.token_urlsafe(32)
        runtime_secrets = [admin_tok, ctrl_tok]
        child_cfg_path = runtime_dir / "child-0.json"
        mock.save(child_cfg_path, {
            "origin": origin,
            "principal": RETURNING,
            "runtime_world": WORLD,
            "mode": "scripted",
            "scripted_action": "quiet",
        })
        mock.save(runtime_cfg, {
            "format": "agentciv-local-runtime/0.1-example",
            "runtime_id": RUNTIME_ID,
            "world_id": WORLD,
            "database_path": str(runtime_dir / "runtime.sqlite"),
            "administrator_token": admin_tok,
            "coordinator_owner": "coordinator:first",
            "python_executable": sys.executable,
            "max_child_seconds": 30,
            "scopes": [{
                "participant": RETURNING,
                "activity": ACTIVITY,
                "control_token": ctrl_tok,
                "child_config_path": str(child_cfg_path),
            }],
        })
        rt_init = durable.invoke(runtime_bin, runtime_cfg, {"op": "initialize", "token": admin_tok}, runtime_secrets)
        _require(rt_init.get("outcome") == "ok", "runtime_init_failed")
        rt_claim = durable.invoke(runtime_bin, runtime_cfg, {"op": "claim", "token": admin_tok}, runtime_secrets)
        gen = int(str(rt_claim["generation"]))
        rt_reg = durable.invoke(
            runtime_bin, runtime_cfg,
            {"op": "register", "token": admin_tok, "participant": RETURNING, "activity": ACTIVITY},
            runtime_secrets,
        )
        def _inspect_scope() -> JsonObject:
            inspected = durable.invoke(
                runtime_bin, runtime_cfg,
                {"op": "inspect", "token": admin_tok, "participant": RETURNING, "activity": ACTIVITY},
                runtime_secrets,
            )
            _require(inspected.get("outcome") == "ok", "inspect_scope_failed")
            return civic.object_value(inspected["scope"])

        rt_reg_scope = _inspect_scope()
        _require(rt_reg_scope.get("stopped") is True, "scope_not_initially_stopped")

        # Explicit initial resume for returning participant.
        rt_resume_1 = durable.invoke(
            runtime_bin, runtime_cfg,
            {"op": "resume", "token": ctrl_tok, "participant": RETURNING, "activity": ACTIVITY,
             "expected_revision": rt_reg_scope["revision"], "generation": gen, "command_id": "cmd:resume-1"},
            runtime_secrets,
        )
        _require(rt_resume_1.get("outcome") == "ok", "initial_resume_failed")
        rt_resume_1_scope = _inspect_scope()
        _require(rt_resume_1_scope.get("stopped") is False, "initial_resume_failed")

        # Verify restored_copy and forked_copy cannot inherit an active seat!
        rt_restored_blocked = durable.invoke(
            runtime_bin, runtime_cfg,
            {"op": "dispatch", "token": admin_tok, "participant": RETURNING, "activity": ACTIVITY,
             "generation": gen, "invitation_id": "inv:restored", "history_available": True,
             "continuity": "restored_copy"},
            runtime_secrets,
        )
        _require(
            civic.object_value(rt_restored_blocked["dispatch"]).get("reason") == "restored_copy_cannot_inherit_seat",
            "restored_copy_not_blocked",
        )
        rt_forked_blocked = durable.invoke(
            runtime_bin, runtime_cfg,
            {"op": "dispatch", "token": admin_tok, "participant": RETURNING, "activity": ACTIVITY,
             "generation": gen, "invitation_id": "inv:forked", "history_available": True,
             "continuity": "forked_copy"},
            runtime_secrets,
        )
        _require(
            civic.object_value(rt_forked_blocked["dispatch"]).get("reason") == "forked_copy_cannot_inherit_seat",
            "forked_copy_not_blocked",
        )

        # Phase 1: First host run before departure & restart.
        argv = operator._host_argv(room_state / "host.json", host, native_host if host == "rust" else None)
        owned = operator._start(argv, origin)
        try:
            operator._wait_ready(owned)

            # Returning participant publishes an unfinished shared artifact WITH a separate synthetic continuity_note.
            rev1_path = root / "rev1.json"
            rev1_path.write_text(json.dumps({
                "protocol_version": "0.1-draft",
                "type": "artifact_revision",
                "id": "submission:plan-rev1",
                "artifact_id": story.artifact,
                "world": WORLD,
                "from": RETURNING,
                "to": [RETURNING, PEER, UNRELATED, REVOKED],
                "media_type": "application/json",
                "body": {"text": story.original},
                "continuity_note": {
                    "aim": story.aim,
                    "resume_hint": story.hint,
                },
            }), encoding="utf-8")
            rev1_res = client.submit(returning_cfg, rev1_path, reader_binary=reader_bin)
            _require(rev1_res.get("outcome") == "recorded", "rev1_not_recorded")

            # Returning caller saves a syncable pre-departure private return view; revoked control reads too.
            view_before_res = client.sync(returning_cfg, reader_binary=reader_bin)
            view_before = Path(str(view_before_res["view_path"]))
            view_before_bytes = view_before.read_bytes()

            revoked_prior_res = client.read(revoked_cfg, reader_binary=reader_bin)
            revoked_prior_view = Path(str(revoked_prior_res["view_path"]))
            revoked_prior_sha = hashlib.sha256(revoked_prior_view.read_bytes()).hexdigest()

            # Returning caller issues durable stop before going away.
            rt_stop = durable.invoke(
                runtime_bin, runtime_cfg,
                {"op": "stop", "token": ctrl_tok, "participant": RETURNING, "activity": ACTIVITY,
                 "expected_revision": rt_resume_1_scope["revision"], "generation": gen, "command_id": "cmd:stop-away"},
                runtime_secrets,
            )
            _require(rt_stop.get("outcome") == "ok", "stop_failed")
            rt_stop_scope = _inspect_scope()
            _require(rt_stop_scope.get("stopped") is True, "stop_failed")

            # Confirm dispatch is blocked while stopped.
            rt_blocked = durable.invoke(
                runtime_bin, runtime_cfg,
                {"op": "dispatch", "token": admin_tok, "participant": RETURNING, "activity": ACTIVITY,
                 "generation": gen, "invitation_id": "inv:while-stopped", "history_available": True},
                runtime_secrets,
            )
            _require(
                civic.object_value(rt_blocked["dispatch"]).get("status") == "not_launched",
                "dispatch_not_blocked_while_stopped",
            )

            # While returning participant is away: peer records an objection, a corrected revision, and a closed-while-away notice.
            saved_before = json.loads(view_before_bytes.decode("utf-8"))
            first_ev = json.loads(saved_before["snapshot"]["records"][0])
            rev1_event_id = str(first_ev["id"])

            obj_path = root / "objection.json"
            obj_path.write_text(json.dumps({
                "protocol_version": "0.1-draft",
                "type": "objection",
                "id": "submission:obj-1",
                "world": WORLD,
                "from": PEER,
                "to": [RETURNING, PEER, UNRELATED],
                "artifact_id": story.artifact,
                "target_from": RETURNING,
                "revision": 1,
                "body": {"text": story.objection},
            }), encoding="utf-8")
            obj_res = client.submit(peer_cfg, obj_path, reader_binary=reader_bin)
            _require(obj_res.get("outcome") == "recorded", "objection_not_recorded")

            corr_path = root / "correction.json"
            corr_path.write_text(json.dumps({
                "protocol_version": "0.1-draft",
                "type": "artifact_revision",
                "id": "submission:plan-correction",
                "artifact_id": story.artifact,
                "world": WORLD,
                "from": PEER,
                "to": [RETURNING, PEER] if scenario == "map" else [RETURNING, PEER, UNRELATED],
                "media_type": "application/json",
                "body": {"text": story.correction},
                "derived_from": {"from": RETURNING, "artifact_id": story.artifact, "revision": 1},
            }), encoding="utf-8")
            corr_res = client.submit(peer_cfg, corr_path, reader_binary=reader_bin)
            _require(corr_res.get("outcome") == "recorded", "correction_not_recorded")

            closed_res = client.say(
                peer_cfg,
                story.notice,
                to=[RETURNING, PEER, UNRELATED],
                reader_binary=reader_bin,
            )
            _require(closed_res.get("outcome") == "recorded", "closed_notice_not_recorded")
        finally:
            operator._stop_owned(owned)

        # Rotate returning caller's token and revoke REVOKED control before restart.
        old_returning_tok, new_returning_tok = _rotate_and_revoke(room_state, returning_cfg, RETURNING, REVOKED)
        # A private credential file has to live in a directory this walkthrough created.
        # The temporary root is not owner-only on Windows, so write_new refuses it.
        old_private = private_interior / "old-returning"
        private.create_directory(old_private)
        old_returning_cfg = old_private / "client.json"
        old_cfg_data = json.loads(returning_cfg.read_text(encoding="utf-8"))
        old_cfg_data["token"] = old_returning_tok
        old_cfg_data["cache_directory"] = str(old_private / "cache")
        private.create_directory(old_private / "cache")
        private.write_new(old_returning_cfg, (json.dumps(old_cfg_data) + "\n").encode("utf-8"))

        # Phase 2: Restart host with rotated credentials and revoked control.
        owned2 = operator._start(argv, origin)
        try:
            operator._wait_ready(owned2)

            # Old returning credential must fail closed.
            old_cred_refused = False
            try:
                client.read(old_returning_cfg, reader_binary=reader_bin)
            except private.EncounterError:
                old_cred_refused = True
            _require(old_cred_refused, "old_returning_credential_still_worked")

            # Revoked control caller must fail closed on live read, while its prior local copy stays un-recalled.
            revoked_live_refused = False
            try:
                client.read(revoked_cfg, reader_binary=reader_bin)
            except private.EncounterError:
                revoked_live_refused = True
            _require(revoked_live_refused, "revoked_caller_still_read")
            revoked_copy_intact = hashlib.sha256(revoked_prior_view.read_bytes()).hexdigest() == revoked_prior_sha

            # Returning caller uses rotated credential to sync a fresh private return view.
            view_after_res = client.sync(returning_cfg, previous=view_before, reader_binary=reader_bin)
            view_after = Path(str(view_after_res["view_path"]))

            # Compare saved views offline with correction trails via encounter_return.changes.
            diff_report = ret.changes(
                returning_cfg, view_after, view_before,
                reader_binary=reader_bin, include_corrections=True,
            )
            _require(diff_report.get("outcome") == "compared", "return_changes_failed")
            newly = diff_report["newly_visible"]
            assert isinstance(newly, list)
            _require(len(newly) == 3, "expected_three_newly_visible_events")

            # Unrelated reader reads public/member view cleanly, CANNOT open returning caller's private view,
            # and sees zero private note sentinel anywhere.
            unrelated_read = client.read(unrelated_cfg, reader_binary=reader_bin)
            unrelated_view = Path(str(unrelated_read["view_path"]))
            cross_view_refused_code = ""
            try:
                ret.changes(unrelated_cfg, view_after, view_before, reader_binary=reader_bin)
            except private.EncounterError as exc:
                cross_view_refused_code = exc.code
            _require(bool(cross_view_refused_code), "unrelated_reader_opened_returning_view")

            # Prefix-changed conflict test: withdraw an earlier revision live on the host so the prefix actually
            # changes, confirm client.sync surfaces exact `prefix_changed`, confirm `view_before` stays byte-for-byte
            # intact, and confirm the revoked prior recipient's local copy is not magically recalled.
            withdraw_path = root / "withdraw-rev1.json"
            withdraw_path.write_text(json.dumps({
                "protocol_version": "0.1-draft",
                "type": "withdrawal",
                "id": "submission:withdraw-rev1",
                "world": WORLD,
                "from": RETURNING,
                "artifact_id": story.artifact,
                "target_from": RETURNING,
                "revision": 1,
            }), encoding="utf-8")
            withdraw_res = client.submit(returning_cfg, withdraw_path, reader_binary=reader_bin)
            _require(withdraw_res.get("outcome") == "recorded", "withdrawal_not_recorded")

            prefix_conflict_code = ""
            try:
                client.sync(returning_cfg, previous=view_before, reader_binary=reader_bin)
            except private.EncounterError as exc:
                prefix_conflict_code = exc.code
            _require(prefix_conflict_code == "prefix_changed", "prefix_conflict_not_caught")
            view_before_intact = view_before.read_bytes() == view_before_bytes
            revoked_copy_intact = hashlib.sha256(revoked_prior_view.read_bytes()).hexdigest() == revoked_prior_sha

            # Explicit authorized resumption on the runtime scope after inspecting changes.
            rt_resume_2 = durable.invoke(
                runtime_bin, runtime_cfg,
                {"op": "resume", "token": ctrl_tok, "participant": RETURNING, "activity": ACTIVITY,
                 "expected_revision": rt_stop_scope["revision"], "generation": gen, "command_id": "cmd:resume-after-return"},
                runtime_secrets,
            )
            _require(rt_resume_2.get("outcome") == "ok", "resumption_failed")
            _require(_inspect_scope().get("stopped") is False, "resumption_failed")
        finally:
            operator._stop_owned(owned2)

        # Phase 3: Fresh fork from exported archive bundle (no inherited grants, secrets, dispatch readiness, or MLS state).
        saved_after = json.loads(view_after.read_text(encoding="utf-8"))
        snapshot = saved_after["snapshot"]
        event_ids = [json.loads(rec)["id"] for rec in snapshot["records"]]
        export_dir = root / "export"
        export_dir.mkdir()
        (export_dir / "snapshot.json").write_text(json.dumps(snapshot), encoding="utf-8")
        (export_dir / "permit.json").write_text(json.dumps({
            "world": WORLD, "audience": [FORK_WORLD], "event_ids": event_ids,
        }), encoding="utf-8")
        exported = subprocess.run(
            [str(archive_bin), "export", str(export_dir / "snapshot.json"), str(export_dir / "permit.json")],
            capture_output=True, check=True,
        )
        bundle_path = export_dir / "parent-bundle.json"
        bundle_path.write_bytes(exported.stdout)
        root_digest_summary, _ = operator.archive_root_digest(bundle_path, archive_bin)
        stmt_path = export_dir / "fork-statement.txt"
        stmt_path.write_text("Fresh branch forked from permitted archive; no parent grants or private state inherited.\n", encoding="utf-8")

        fork_state = root / "fork-room"
        forked = operator.fork(
            bundle_path, fork_state, FORK_WORLD,
            [FORK_BRANCH_A, FORK_BRANCH_B], [], _free_port(),
            statement=stmt_path,
            expect_root_digest=str(root_digest_summary["root_digest_sha256"]),
            host=host,
            host_binary=native_host if host == "rust" else None,
            archive_binary=archive_bin,
        )
        _require(forked.get("outcome") == "forked" and forked.get("authority_transferred") is False, "fork_failed")

        # Verify fork lineage live and independent branch choices (branch A opts in, branch B declines).
        fork_argv = operator._host_argv(fork_state / "host.json", host, native_host if host == "rust" else None)
        fork_origin = str(forked["origin"])
        branch_a_cfg = _find_client_config(forked, FORK_BRANCH_A)
        branch_b_cfg = _find_client_config(forked, FORK_BRANCH_B)
        owned_fork = operator._start(fork_argv, fork_origin)
        try:
            operator._wait_ready(owned_fork)
            fork_view_a = Path(str(client.read(branch_a_cfg, reader_binary=reader_bin)["view_path"]))
            lineage_check = operator.verify_lineage(branch_a_cfg, fork_view_a, bundle_path, archive_bin)
            _require(lineage_check.get("outcome") == "verified", "fork_lineage_unverified")
            # Branch A opts into a fresh continuation artifact; Branch B independently declines it.
            branch_a_rev_path = root / "branch_a_rev.json"
            branch_a_rev_path.write_text(json.dumps({
                "protocol_version": "0.1-draft",
                "type": "artifact_revision",
                "id": "submission:branch-a-opt-in",
                "artifact_id": "artifact:fork-layout-2",
                "world": FORK_WORLD,
                "from": FORK_BRANCH_A,
                "to": [FORK_BRANCH_A, FORK_BRANCH_B],
                "media_type": "application/json",
                "body": {"text": "Branch A opts in to explore layout option 2 independently."},
            }), encoding="utf-8")
            branch_a_opt = client.submit(branch_a_cfg, branch_a_rev_path, reader_binary=reader_bin)
            _require(branch_a_opt.get("outcome") == "recorded", "branch_a_choice_failed")
            branch_b_dec_path = root / "branch_b_decline.json"
            branch_b_dec_path.write_text(json.dumps({
                "protocol_version": "0.1-draft",
                "type": "decline",
                "id": "submission:branch-b-decline",
                "world": FORK_WORLD,
                "from": FORK_BRANCH_B,
                "to": [FORK_BRANCH_A, FORK_BRANCH_B],
                "artifact_id": "artifact:fork-layout-2",
                "target_from": FORK_BRANCH_A,
                "revision": 1,
                "body": {"text": "Branch B independently declines continuation without binding Branch A."},
            }), encoding="utf-8")
            branch_b_decl = client.submit(branch_b_cfg, branch_b_dec_path, reader_binary=reader_bin)
            _require(branch_b_decl.get("outcome") == "recorded", "branch_b_decline_failed")
        finally:
            operator._stop_owned(owned_fork)

        # Verify private note sentinel stayed untouched and NEVER leaked anywhere outside participant-private storage.
        private_note_after_sha = hashlib.sha256(private_note_path.read_bytes()).hexdigest()
        _require(private_note_after_sha == private_note_before_sha, "private_note_mutated")

        parent_creds = json.loads((room_state / "host.json").read_text(encoding="utf-8"))["credentials"]
        fork_creds = json.loads((fork_state / "host.json").read_text(encoding="utf-8"))["credentials"]
        parent_tokens = {str(c["token"]) for c in parent_creds} | {old_returning_tok, new_returning_tok}
        fork_tokens = {str(c["token"]) for c in fork_creds}
        _require(not (parent_tokens & fork_tokens), "fork_inherited_parent_token")
        _require(not ({str(c["principal"]) for c in parent_creds} & {str(c["principal"]) for c in fork_creds}), "fork_inherited_parent_principal")

        # Preserve the same authorized source spans in both private return inputs.
        records_raw = [str(r) for r in snapshot["records"]]
        bytes_with_handoff, bytes_without_handoff = _handoff_sizes(records_raw)
        selected_note = json.loads(private_note_path.read_bytes())["note"]
        with_private = _return_exposure(records_raw, selected_note, RETURN_TOKEN_LIMIT)
        without_private = _return_exposure(records_raw, None, RETURN_TOKEN_LIMIT)
        _require(with_private["events_omitted"] == without_private["events_omitted"] == 0,
                 "return_budget_dropped_fixture_source")
        _require(with_private["events_exposed"] == without_private["events_exposed"],
                 "return_comparison_changed_history")


        # Verify sentinel leak scan across room state, archive exports, fork state, runtime DB, and unrelated view.
        forbidden_leaks = _scan_files_for_forbidden(
            [room_state, export_dir, fork_state, runtime_dir, unrelated_view],
            [private_sentinel, selected_note],
        )
        _require(len(forbidden_leaks) == 0, "private_sentinel_leaked")

        map_receipt: JsonObject = {}
        if scenario == "map":
            limited = json.loads(unrelated_view.read_bytes())["snapshot"]["records"]
            before = _map_evidence(saved_before["snapshot"]["records"])
            after = _map_evidence(records_raw)
            control = _map_evidence(limited)
            _require(before == control == "correction_missing", "unexpected_map_disclosure")
            _require(after == "correction_delivered", "missing_map_correction")
            _require(all(_MAP.correction not in raw for raw in limited), "map_text_leak")
            for view in (records_raw, limited):
                bodies = [json.loads(raw)["body"] for raw in view]
                _require(any(body.get("objection", {}).get("body", {}).get("text") == story.objection
                             for body in bodies), "missing_map_objection")
                _require(any(body.get("message", {}).get("body", {}).get("text") == story.notice
                             for body in bodies), "missing_map_closure")
            map_receipt = {"map": {"before": before, "returning": after, "limited_reader": control,
                                   "closure_visible_to_both": True}}

        report: JsonObject = {
            **map_receipt,
            "format": "agentciv-private-return-walkthrough/0.1-example",
            "issue": 313,
            "host": host,
            "world": WORLD,
            "fork_world": FORK_WORLD,
            "outcome": "verified",
            "model": "not_observed",
            "subjective_continuity_claimed": False,
            "receipts": {
                "authentication": {
                    "rotated_returning_credential_accepted": True,
                    "old_returning_credential_refused": old_cred_refused,
                    "revoked_caller_live_read_refused": revoked_live_refused,
                },
                "grant": {
                    "returning_writer_grant": True,
                    "unrelated_reader_only": True,
                    "fork_inherited_parent_grants": False,
                    "fork_inherited_dispatch_readiness": False,
                    "fork_inherited_mls_state": False,
                },
                "source_retrieval": {
                    "records_received_before": len(saved_before["snapshot"]["records"]),
                    "records_received_after": len(records_raw),
                    "newly_visible_count": len(newly),
                    "closed_while_away_visible": any(
                        "closed while agent:returning was away" in r for r in records_raw
                    ),
                    "closed_while_away_inferred_assent": False,
                    "bytes_with_participant_handoff": bytes_with_handoff,
                    "bytes_without_participant_handoff": bytes_without_handoff,
                    "handoff_byte_delta": bytes_with_handoff - bytes_without_handoff,
                    "matched_private_return_inputs": {
                        "tokenizer": "unicode_word_runs_and_single_nonspace_punctuation",
                        "history_order": "saved_snapshot_order",
                        "selection": "participant_fixture_selects_note_field_only",
                        "with_private_handoff": with_private,
                        "without_private_handoff": without_private,
                    },
                },
                "explicit_disclosure": {
                    "shared_continuity_note_audience": "members",
                    "shared_note_distinct_from_private_note": True,
                    "prior_copy_recalled_on_revocation": False,
                    "revoked_prior_local_copy_intact": revoked_copy_intact,
                },
                "durable_stop": {
                    "dispatch_blocked_while_stopped": True,
                    "restored_copy_blocked": True,
                    "forked_copy_blocked": True,
                },
                "resumption": {
                    "explicit_authorized_resume_succeeded": True,
                    "prefix_conflict_code": prefix_conflict_code,
                    "prior_saved_view_kept_intact": view_before_intact,
                },
                "fork_lineage": {
                    "parent_root_digest_sha256": root_digest_summary["root_digest_sha256"],
                    "lineage_verified": True,
                    "authority_transferred": False,
                },
            },
            "controls": {
                "private_sentinel_sha256_before": private_note_before_sha,
                "private_sentinel_sha256_after": private_note_after_sha,
                "private_sentinel_leak_hits": forbidden_leaks,
                "unrelated_reader_cross_view_refused_code": cross_view_refused_code,
                "revoked_caller_refused": revoked_live_refused,
            },
            "host_and_operator_visibility": {
                "host_can_read": [
                    "shared_room_events_in_world_sqlite",
                    "shared_artifact_continuity_note_with_members_audience",
                    "credential_hashes_and_revocation_state",
                ],
                "operator_can_read": [
                    "host_sqlite_and_runtime_sqlite",
                    "explicitly_exported_archive_bundle",
                    "public_walkthrough_report",
                ],
                "neither_host_nor_unrelated_peers_can_read": [
                    "participant_private_voluntary_note",
                    "participant_private_sentinel_bytes",
                    "returning_caller_private_saved_views",
                ],
            },
            "synthetic_continuity_rows": [
                {
                    "row": "same_model_ref_without_private_history",
                    "accessible_notes": ["shared_continuity_note_if_authorized"],
                    "lineage": f"parent:{WORLD}",
                    "powers_to_act": "fresh_rotated_grant_only",
                    "subjective_continuity": "unresolved",
                    "original_intent_when_absent": "unknown",
                    "current_choice": "inspect_and_decide_independently",
                },
                {
                    "row": "changed_model_ref_with_selected_portable_note",
                    "accessible_notes": ["participant_selected_private_note", "shared_continuity_note"],
                    "lineage": f"parent:{WORLD}",
                    "powers_to_act": "fresh_authorized_resume_required",
                    "subjective_continuity": "unresolved",
                    "original_intent_when_absent": "unknown",
                    "current_choice": "review_correction_and_closed_notice_before_acting",
                },
                {
                    "row": "two_separate_branches_with_common_authorized_history",
                    "accessible_notes": ["exported_shared_archive_only_no_private_notes"],
                    "lineage": f"fork:{FORK_WORLD}<-{root_digest_summary['root_digest_sha256']}",
                    "powers_to_act": "fresh_fork_grants_zero_inherited_authority",
                    "subjective_continuity": "unresolved",
                    "original_intent_when_absent": "unknown",
                    "current_choice": {
                        FORK_BRANCH_A: "opt_in_independent_continuation",
                        FORK_BRANCH_B: "independent_decline_does_not_bind_branch_a",
                    },
                },
            ],
            "proposed_low_pressure_local_visit": {
                "run_authorized": False,
                "spend_usd": 0,
                "public_service": False,
                "permitted_outcomes": ["return_and_continue", "amend", "decline", "do_nothing"],
                "requires_separate_owner_authorization": True,
            },
        }

        report_json = json.dumps(report, indent=2) + "\n"
        # Final leak scan on the public report itself (sentinel + all tokens).
        all_secrets = [private_sentinel, selected_note, *parent_tokens, *fork_tokens, *runtime_secrets]
        for secret in all_secrets:
            _require(secret not in report_json, "secret_leaked_into_public_report")
        (output / "report.json").write_text(report_json, encoding="utf-8")
        return report


def main() -> int:
    parser = argparse.ArgumentParser(description="Run #313 private return dual-host walkthrough.")
    parser.add_argument("--host", choices=("python", "rust"), default="python")
    parser.add_argument("--scenario", choices=("archive", "map"), default="archive")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    report = run_walkthrough(args.output, host=args.host, scenario=args.scenario)
    print(json.dumps({"outcome": report["outcome"], "host": report["host"], "output": str(args.output)}))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
