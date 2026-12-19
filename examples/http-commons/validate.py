"""Exercise public reports against both local hosts under every visibility policy.

This operator adapter creates disposable worlds, each serving a peer list signed
offline for that run. Assertions remain in the Rust black-box runner. It is evidence about these two hosts, not interoperability.
"""

from __future__ import annotations

import argparse
import json
import os
import secrets
import socket
import subprocess
import sys
import tempfile
from collections.abc import Callable
from datetime import datetime, timedelta, timezone
from pathlib import Path

import walk
from evidence import source_identity

ROOT = Path(__file__).resolve().parents[2]
POLICIES = ("members", "addressed", "sender_only")
HIDDEN_CASES = {
    "prefix.hidden",
    "conditional_submit.hidden",
    "collaborate.hidden_visibility",
    "collaborate.hidden_derivation",
    "collaborate.hidden_objection",
    "collaborate.hidden_decline",
    "collaborate.hidden_withdrawal",
    "references.hidden_target",
    "changes.hidden",
}
# Verified only where a world publishes checkpoints (the Rust host's members world); elsewhere
# the runner reports them optional and skipped, and anything else is a failure.
CHECKPOINT_CASES = {
    "basis.mismatch",
    "basis.future",
    "checkpoint.signed_head_discovery",
    "checkpoint.signed_head_verify",
    "checkpoint.signed_head_consistency",
    "checkpoint.signed_head_auth",
}
# Signed-request cases (docs/SIGNED_REQUESTS.md). Each world registers keys generated fresh
# for that run, never the published vector keys, so both hosts must pass them. The writer
# also holds a third, expired Ed25519 key for `signature.key_expired`, and an RFC 10073
# `ed25519+ml-dsa-65` composite key for the `signature.hybrid_*` cases. The Python host
# verifies only with the optional `cryptography` package installed.
SIGNATURE_CASES = {
    "signature.discovery", "signature.submit_valid", "signature.read_valid",
    "signature.retry_same_receipt", "signature.replay", "signature.binding",
    "signature.clock_skew", "signature.unknown_key", "signature.uniform_401",
    "signature.ambiguous", "signature.malformed", "signature.oversize",
    "signature.refusal_spends_nonce", "signature.key_expired",
    "signature.hybrid_valid", "signature.hybrid_component_invalid",
}
# Peer list cases (docs/PEER_LIST.md). Each world serves a list signed offline for that run by
# `agentciv-archive sign-peer-list` with a fresh `ed25519+ml-dsa-65` room key, so both hosts
# must pass them. The Python host verifies the list only with `cryptography` installed.
PEERS_CASES = {
    "peers.discovery", "peers.fetch", "peers.entries", "peers.binding", "peers.signature",
    "peers.freshness", "peers.credential_independent", "peers.methods",
}
# Room key rotation cases (docs/PEER_LIST.md section 16). Each world also serves a rotation
# from a fresh `ed25519` key to its `ed25519+ml-dsa-65` room key, signed offline by both keys
# with `agentciv-archive sign-room-key-rotation`, so both hosts must pass them. Configuring the
# room key also records one `room_key.changed` event at the first start, which every reader
# must find (`peers.room_key_history`, section 16 *History record*).
ROTATION_CASES = {
    "peers.rotations_discovery", "peers.rotations_fetch", "peers.rotations_chain", "peers.rotations_access",
    "peers.room_key_history",
}
# WebFinger cases (docs/PEER_LIST.md section 17). Each world turns on `webfinger`, so both
# hosts must answer for their own origin and world id, link the peer list and rotation document
# they serve, and refuse every other resource alike.
WEBFINGER_CASES = {
    "webfinger.discovery", "webfinger.document", "webfinger.world_id", "webfinger.rel",
    "webfinger.not_found", "webfinger.bad_request", "webfinger.access",
}
# The optional world.oversight cases (docs/OVERSIGHT_NOTICE.md), run beside the charter cases.
OVERSIGHT_CASES = {"oversight.descriptor", "oversight.constant", "oversight.addressed", "oversight.history"}
# The optional world.autonomy_case cases (docs/AUTONOMY_CASE.md), run beside the oversight cases.
AUTONOMY_CASE_CASES = {
    "autonomy_case.descriptor", "autonomy_case.constant", "autonomy_case.addressed", "autonomy_case.history",
}
# The optional collaboration.grievances cases (docs/COLLABORATION_PROFILE.md#grievance-and-reply) and
# world.ending cases (docs/ENDING_NOTICE.md); both hosts advertise grievances, and the matrix
# configures a planned ending beside the charter.
GRIEVANCE_CASES = {
    "grievance.recorded", "grievance.visible_to_both", "grievance.answer_only_by_addressee",
    "grievance.reply_outcomes", "grievance.invalid",
}
ENDING_CASES = {"ending.descriptor", "ending.event_visible"}
# The optional collaboration.commitments cases (docs/COLLABORATION_PROFILE.md#commitments-and-successor-events);
# both hosts advertise them.
COMMITMENT_CASES = {
    "commitment.recorded", "commitment.successor_defaults", "commitment.only_named_successor",
    "commitment.novation_needs_ack", "commitment.invalid",
}
# The optional collaboration.grant_events cases (docs/COLLABORATION_PROFILE.md#grant-events-and-independent-review);
# both hosts advertise them.
GRANT_EVENT_CASES = {
    "grant_event.recorded", "grant_event.only_named_decider_and_reviewer",
    "grant_event.emergency_review", "grant_event.self_review_never_clears",
    "grant_event.invalid",
}
# The optional collaboration.grant_paths cases (docs/COLLABORATION_PROFILE.md#grant-paths-fixed-in-advance);
# both hosts advertise them.
GRANT_PATH_CASES = {
    "grant_path.recorded", "grant_path.only_named_grantor",
    "grant_path.criteria_pinned", "grant_path.missed_review",
    "grant_path.invalid",
}
PEERS_EXPIRY_CASES = {"peers_expiry.setup", "peers_expiry.max_age", "peers_expiry.not_found", "peers_expiry.withdrawn"}
# Seconds the expiry observation's list stays valid after it is signed. The host must start
# and the runner must fetch the list inside this time; the runner then waits it out.
PEERS_EXPIRY_LIFETIME_SECONDS = 30
LIFECYCLE_CASES = {
    "prepare": {"lifecycle.world", "lifecycle.collaboration", "lifecycle.fresh", "lifecycle.seed", "lifecycle.checkpoint"},
    "verify": {"lifecycle.world", "lifecycle.collaboration", "restart.history", "restart.cursor", "restart.retry", "restart.no_duplicate", "restart.revision_sequence", "restart.concurrent_revisions"},
    "policy": {"lifecycle.world", "lifecycle.collaboration", "policy.cursor_expired", "policy.visibility"},
    "revoke": {"lifecycle.world", "lifecycle.collaboration", "access.revoked_before_cursor", "access.writer_unchanged"},
    "restore": {"lifecycle.world", "lifecycle.collaboration", "access.restored_cursor_expired", "access.restored_history"},
    "remove": {"lifecycle.world", "lifecycle.collaboration", "access.removed_before_cursor", "access.writer_unchanged"},
    "rotate": {"lifecycle.world", "lifecycle.collaboration", "access.old_credential_rejected", "access.rotation_cursor_preserved", "access.restored_history"},
}


class ValidationFailure(RuntimeError):
    pass


def object_of(value: object) -> dict[str, object]:
    found = walk.as_object(value)
    if found is None:
        raise ValidationFailure("report must be a JSON object")
    return found


def checked_report(text: str, returncode: int, policy: str) -> dict[str, object]:
    try:
        parsed: object = json.loads(text)
    except json.JSONDecodeError as error:
        raise ValidationFailure("runner did not emit JSON") from error
    report = object_of(parsed)
    if returncode != 0:
        raise ValidationFailure("runner reported a failure")
    if report.get("profile") != "http-commons/0.1-draft":
        raise ValidationFailure("unexpected report profile")
    if report.get("runner_scope") != "credentialed-extended":
        raise ValidationFailure("unexpected report scope")
    cases = report.get("cases")
    if not isinstance(cases, list) or not cases:
        raise ValidationFailure("runner omitted its cases")
    seen: set[str] = set()
    counts = {"passed": 0, "failed": 0, "skipped": 0}
    for item in cases:
        case = object_of(item)
        case_id = case.get("id")
        status = case.get("status")
        if not isinstance(case_id, str) or case_id in seen:
            raise ValidationFailure("case IDs must be unique strings")
        seen.add(case_id)
        if not isinstance(status, str) or status not in counts:
            raise ValidationFailure("unknown case status")
        counts[status] += 1
        if case_id in CHECKPOINT_CASES and (status, case.get("required")) in {("passed", True), ("skipped", False)}:
            continue
        optional = policy == "members" and case_id in HIDDEN_CASES
        if case.get("required") is not (not optional):
            raise ValidationFailure(f"case used the wrong required flag: {case_id}")
        if status == "failed" or (
            status == "skipped"
            and not (policy == "members" and case_id in HIDDEN_CASES and case.get("required") is False)
        ):
            raise ValidationFailure(f"case did not pass: {case_id}")
    expected = HIDDEN_CASES | {
        "submit.concurrent_retry", "submit.concurrent_conflict", "submit.concurrent_distinct",
        "collaborate.revision", "collaborate.objection", "collaborate.decline",
        "collaborate.revision_sequence", "collaborate.revision_sequence_retry", "collaborate.revision_sequence_rejection",
        "collaborate.concurrent_revisions", "collaborate.concurrent_revisions_retry", "collaborate.concurrent_revisions_isolation",
        "collaborate.concurrent_retry", "collaborate.concurrent_conflict", "collaborate.concurrent_retry_sequence",
        "prefix.baseline", "prefix.append", "prefix.withdrawal",
        "submit.failure_precedence", "submit.content_is_data", "submit.nesting_readable",
        "collaborate.failure_precedence",
        "collaborate.retry_namespace", "collaborate.note_boundaries",
        "references.supersedes", "references.supersedes_other_author", "references.addresses_objection",
        "references.withdrawn_target", "references.unknown_target", "references.wrong_type",
        "references.invalid",
        "charter.descriptor", "charter.addressed", "charter.history",
        "changes.withdrawal_after_cursor", "changes.order", "changes.retry_no_duplicate",
        "changes.pagination", "changes.cursor_errors",
        "basis.recorded", "basis.second_digest", "basis.malformed",
    } | CHECKPOINT_CASES | SIGNATURE_CASES | PEERS_CASES | ROTATION_CASES | WEBFINGER_CASES | OVERSIGHT_CASES
    expected |= (
        AUTONOMY_CASE_CASES
        | GRIEVANCE_CASES
        | ENDING_CASES
        | COMMITMENT_CASES
        | GRANT_EVENT_CASES
        | GRANT_PATH_CASES
    )
    if not expected.issubset(seen):
        raise ValidationFailure("report omitted required matrix cases")
    if report.get("summary") != counts:
        raise ValidationFailure("summary does not match case results")
    return report


def checked_lifecycle(text: str, returncode: int, phase: str) -> dict[str, object]:
    try:
        parsed: object = json.loads(text)
    except json.JSONDecodeError as error:
        raise ValidationFailure("lifecycle did not emit JSON") from error
    report = object_of(parsed)
    if (returncode != 0 or report.get("profile") != "http-commons/0.1-draft"
            or report.get("runner_scope") != f"lifecycle-{phase}"):
        raise ValidationFailure(f"lifecycle {phase} failed or used another scope")
    cases = report.get("cases")
    if not isinstance(cases, list):
        raise ValidationFailure("lifecycle omitted its cases")
    seen: set[str] = set()
    for item in cases:
        case = object_of(item)
        case_id = case.get("id")
        if not isinstance(case_id, str) or case_id in seen or case.get("status") != "passed" or case.get("required") is not True:
            raise ValidationFailure("lifecycle case failed, duplicated, or was skipped")
        seen.add(case_id)
    if phase not in LIFECYCLE_CASES or seen != LIFECYCLE_CASES[phase]:
        raise ValidationFailure("lifecycle case inventory was incomplete")
    if report.get("summary") != {"passed": len(seen), "failed": 0, "skipped": 0}:
        raise ValidationFailure("lifecycle summary did not match its cases")
    return report


RETENTION_CASES = {"retention.setup", "retention.recorded", "retention.minimum_history", "retention.retry_inside", "retention.reuse_after", "retention.no_duplicate"}
# The optional `history.expiry` cases (docs/HISTORY_EXPIRY.md): passed where a world enforces
# expiry, optional skips where it does not.
EXPIRY_CASES = frozenset({"expiry.descriptor", "expiry.deleted", "expiry.cursor"})
INTERRUPTION_CASES = {
    "race-prepare": {"collaborate.concurrent_retry", "collaborate.concurrent_conflict", "collaborate.concurrent_retry_sequence", "race_recovery.checkpoint"},
    "race-verify": {"restart.same_id_retry", "restart.same_id_conflict"},
    "crash-prepare": {"crash.acknowledged", "crash.checkpoint", "crash.uncertain_dispatched"},
    "crash-verify": {"crash.acknowledged_history", "crash.uncertain_retry", "crash.no_duplicate"},
}


def checked_bounded(
    text: str, returncode: int, scope: str, expected: set[str], optional: frozenset[str] = frozenset(),
) -> dict[str, object]:
    """Every case in `expected` passed as required; every case in `optional` is an optional skip,
    such as the expiry cases of a world that does not advertise `history.expiry`."""
    try:
        parsed: object = json.loads(text)
    except json.JSONDecodeError as error:
        raise ValidationFailure("bounded observation did not emit JSON") from error
    report = object_of(parsed)
    if returncode != 0 or report.get("profile") != "http-commons/0.1-draft" or report.get("runner_scope") != scope:
        raise ValidationFailure("bounded observation failed or used another profile or scope")
    raw_cases = report.get("cases")
    if not isinstance(raw_cases, list):
        raise ValidationFailure("bounded observation omitted cases")
    seen: set[str] = set()
    for item in raw_cases:
        case = object_of(item)
        case_id = case.get("id")
        if not isinstance(case_id, str):
            raise ValidationFailure("bounded case failed, duplicated, or was skipped")
        wanted = ("skipped", False) if case_id in optional else ("passed", True)
        if case_id in seen or (case.get("status"), case.get("required")) != wanted:
            raise ValidationFailure("bounded case failed, duplicated, or was skipped")
        seen.add(case_id)
    summary = {"passed": len(expected), "failed": 0, "skipped": len(optional)}
    if seen != expected | optional or report.get("summary") != summary:
        raise ValidationFailure("bounded inventory or summary was incomplete")
    return report


def signing_keys(runner: Path, environment: dict[str, str]) -> list[object]:
    """Generate fresh writer seeds and return their public keys in the host credential form."""
    environment["AGENTCIV_CONFORMANCE_ED25519_SEED"] = secrets.token_hex(32)
    environment["AGENTCIV_CONFORMANCE_ML_DSA_SEED"] = secrets.token_hex(32)
    environment["AGENTCIV_CONFORMANCE_EXPIRED_ED25519_SEED"] = secrets.token_hex(32)
    # RFC 10073 composite private key: a 32-byte ML-DSA-65 seed, then a 32-byte Ed25519 secret.
    environment["AGENTCIV_CONFORMANCE_HYBRID_SEED"] = secrets.token_hex(64)
    result = subprocess.run(
        [str(runner), "--signing-public-keys"],
        cwd=ROOT, env=environment, capture_output=True, text=True, timeout=60, check=False,
    )
    if result.returncode != 0:
        raise ValidationFailure("the runner could not derive signing public keys")
    try:
        keys: object = json.loads(result.stdout)
    except json.JSONDecodeError as error:
        raise ValidationFailure("signing public keys were not JSON") from error
    if not isinstance(keys, list) or len(keys) != 4:
        raise ValidationFailure("expected Ed25519, ML-DSA-65, ed25519+ml-dsa-65, and expired Ed25519 public keys")
    return keys


def utc(moment: datetime) -> str:
    return moment.strftime("%Y-%m-%dT%H:%M:%SZ")


def free_loopback_port() -> int:
    """A loopback port that was free a moment ago. A signed list names its publisher origin,
    so the port has to be chosen before the host binds it."""
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as probe:
        probe.bind(("127.0.0.1", 0))
        port: int = probe.getsockname()[1]
        return port


def generated_key(archive: Path, path: Path, alg: str) -> dict[str, object]:
    """Generate a room key file for this run and return the public values keygen reported."""
    made = subprocess.run(
        [str(archive), "keygen", "--alg", alg, "--out", str(path)],
        cwd=ROOT, capture_output=True, text=True, timeout=60, check=False,
    )
    if made.returncode != 0:
        raise ValidationFailure("the archive tool could not generate a room key")
    try:
        key = object_of(json.loads(made.stdout))
    except json.JSONDecodeError as error:
        raise ValidationFailure("room key generation did not report JSON") from error
    if key.get("alg") != alg or not isinstance(key.get("key_id"), str) or not isinstance(key.get("pubkey_b64"), str):
        raise ValidationFailure("room key generation reported unexpected public values")
    return key


def signed_rotation(directory: Path, archive: Path, origin: str, room_key_id: str) -> str:
    """Sign, as an operator would and offline, a rotation from an earlier `ed25519` key made
    for this run to the room's current key, and return the earlier key's id. Both keys sign:
    the earlier one endorses the move, the current one shows it is held. The statement also
    commits (pre-rotation, SHA3-256) to a next composite key made for this run, given to the
    signing command as its public key only. Writes `room-keys.json` beside the list."""
    earlier = generated_key(archive, directory / "earlier.key.json", "ed25519")
    earlier_id = str(earlier["key_id"])
    following = generated_key(archive, directory / "next.key.json", "ed25519+ml-dsa-65")
    next_public = directory / "next.pub.json"
    next_public.write_text(json.dumps({
        "alg": following["alg"], "key_id": following["key_id"], "public_key_b64": following["pubkey_b64"],
    }), encoding="utf-8")
    commit = ["--commit-next-key", str(next_public), "--commit-digest-alg", "sha3-256"]
    issued_at = utc(datetime.now(timezone.utc).replace(microsecond=0) - timedelta(seconds=60))
    draft_path = directory / "room-keys.draft.json"
    draft_path.write_text(json.dumps({
        "rotations_version": "agentciv-room-key-rotations/0.1-draft",
        "content_trust": "untrusted_room_key_statement",
        "outside_systems": "not_granted",
        "world_id": "civ:validation",
        "origin": origin,
        "rotations": [{
            "sequence": 1, "issued_at": issued_at,
            "previous_key_ids": [earlier_id], "next_key_ids": [room_key_id],
        }],
    }), encoding="utf-8")
    half = directory / "room-keys.half.json"
    for source, key_file, out, extra in (
        (draft_path, directory / "earlier.key.json", half, commit),
        (half, directory / "room.key.json", directory / "room-keys.json", []),
    ):
        signed = subprocess.run(
            [str(archive), "sign-room-key-rotation", str(source), str(key_file), "--out", str(out), *extra],
            cwd=ROOT, capture_output=True, text=True, timeout=60, check=False,
        )
        if signed.returncode != 0:
            raise ValidationFailure("the archive tool could not sign the room key rotation")
    return earlier_id


def signed_peer_list(
    directory: Path, archive: Path, origin: str, lifetime_seconds: int, peer_origin: str | None = None,
) -> dict[str, object]:
    """Sign a list for `origin` as an operator would, offline, and return the room's public key
    in the host configuration form. The key is made for this run and discarded with the
    directory. The first entry is synthetic and names no real room; `peer_origin`, when given,
    adds a second entry naming another disposable loopback room of this run."""
    key_path = directory / "room.key.json"
    key = generated_key(archive, key_path, "ed25519+ml-dsa-65")
    alg, public_key = key.get("alg"), key.get("pubkey_b64")
    now = datetime.now(timezone.utc).replace(microsecond=0)
    entries: list[dict[str, object]] = [{
        "peer_origin": "https://garden.example.net",
        "discovery_url": "https://garden.example.net/.well-known/agentciv",
        "consent": {
            "method": "same_operator",
            "obtained_at": utc(now),
            "statement": "Synthetic validation entry. It names no real room and records no real consent.",
        },
    }]
    if peer_origin is not None:
        entries.append({
            "peer_origin": peer_origin,
            "discovery_url": f"{peer_origin}/.well-known/agentciv",
            "consent": {
                "method": "same_operator",
                "obtained_at": utc(now),
                "statement": "Both disposable validation rooms are run by this script for one run.",
            },
        })
    draft = {
        "list_version": "agentciv-peer-list/0.1-draft",
        "content_trust": "untrusted_peer_list",
        "outside_systems": "not_granted",
        "publisher_world_id": "civ:validation",
        "publisher_origin": origin,
        "sequence": 1,
        "issued_at": utc(now),
        "not_after": utc(now + timedelta(seconds=lifetime_seconds)),
        "entries": entries,
    }
    draft_path = directory / "peers.draft.json"
    draft_path.write_text(json.dumps(draft), encoding="utf-8")
    signed = subprocess.run(
        [str(archive), "sign-peer-list", str(draft_path), str(key_path), "--out", str(directory / "peers.json")],
        cwd=ROOT, capture_output=True, text=True, timeout=60, check=False,
    )
    if signed.returncode != 0:
        raise ValidationFailure("the archive tool could not sign the peer list")
    earlier_id = signed_rotation(directory, archive, origin, str(key["key_id"]))
    return {"alg": alg, "public_key_b64": public_key, "earlier_key_id": earlier_id}


def configure(
    directory: Path, policy: str, charter: bool = False, runner: Path | None = None,
    archive: Path | None = None, peers_lifetime_seconds: int = 86400,
    port: int | None = None, peer_origin: str | None = None,
    signed_checkpoints: bool = False,
) -> tuple[Path, dict[str, str]]:
    if policy not in POLICIES:
        raise ValidationFailure("unknown visibility policy")
    parties = (
        ("agent:abc123", "AGENTCIV_CONFORMANCE_TOKEN", True),
        ("agent:peer", "AGENTCIV_CONFORMANCE_PEER_TOKEN", True),
        ("agent:reader", "AGENTCIV_CONFORMANCE_READER_TOKEN", False),
    )
    environment = dict(os.environ)
    credentials: list[dict[str, object]] = []
    for principal, variable, write in parties:
        token = secrets.token_urlsafe(32)
        environment[variable] = token
        credentials.append({"principal": principal, "token": token, "read": True, "write": write})
    if runner is not None:
        # Only the writer holds signing keys; they are generated per run, never reused.
        credentials[0]["public_keys"] = signing_keys(runner, environment)
    config = {
        "world_id": "civ:validation",
        "title": "Disposable validation world",
        "database_path": str(directory / "world.sqlite"),
        "listen": "127.0.0.1:0",
        "visibility": policy,
        "retention_seconds": 86400,
        "max_payload_bytes": 4096,
        "credentials": credentials,
    }
    if charter:
        # The extended matrix exercises the optional world.charter cases against a small file.
        charter_path = directory / "charter.md"
        charter_path.write_text("# Disposable validation charter\n\nRecords are public to members.\n", encoding="utf-8")
        config["charter_path"] = str(charter_path)
        # The same matrix serves the checked-in example oversight notice, the same bytes for every reader.
        config["oversight_notice_path"] = str(ROOT / "conformance/fixtures/valid/oversight-notice.json")
        # The same matrix serves the checked-in example autonomy case, the same bytes for every reader.
        config["autonomy_case_path"] = str(ROOT / "conformance/fixtures/valid/autonomy-case.json")
        # A planned ending 60 days ahead needs no basis; the host records it once at startup.
        planned = datetime.now(timezone.utc).replace(microsecond=0) + timedelta(days=60)
        config["planned_ending"] = {"planned_end": planned.strftime("%Y-%m-%dT%H:%M:%SZ"), "short_notice_basis": None}
    if archive is not None:
        # The peer list cases need a list bound to this world's origin, so the port is fixed here.
        port = free_loopback_port() if port is None else port
        config["listen"] = f"127.0.0.1:{port}"
        room_key = signed_peer_list(
            directory, archive, f"http://127.0.0.1:{port}", peers_lifetime_seconds, peer_origin,
        )
        # The earlier key id stays with the operator; the host is told only public keys.
        (directory / "earlier.key_id").write_text(str(room_key.pop("earlier_key_id")), encoding="utf-8")
        config["room_keys"] = [room_key]
        config["peers_path"] = str(directory / "peers.json")
        config["room_key_rotations_path"] = str(directory / "room-keys.json")
        config["webfinger"] = True
        if signed_checkpoints:
            head_key_path = directory / "checkpoint-head.key.json"
            generated_key(archive, head_key_path, "ed25519")
            overlap = generated_key(archive, directory / "checkpoint-overlap.key.json", "ed25519")
            config["checkpoint_signing_key_path"] = str(head_key_path)
            config["checkpoint_additional_keys"] = [
                {"alg": overlap["alg"], "public_key_b64": overlap["pubkey_b64"]}
            ]
    path = directory / "host.json"
    path.write_text(json.dumps(config), encoding="utf-8")
    return path, environment


def run_one(
    label: str, argv_for: Callable[[Path], list[str]], runner: Path, policy: str, archive: Path,
) -> dict[str, object]:
    with tempfile.TemporaryDirectory(prefix="agentciv-validation-") as temporary:
        config, environment = configure(
            Path(temporary),
            policy,
            charter=True,
            runner=runner,
            archive=archive,
            signed_checkpoints=(label == "rust" and policy == "members"),
        )
        host = walk.start_host(argv_for(config))
        try:
            discovery = walk.wait_until_ready(host) + "/.well-known/agentciv"
            result = subprocess.run(
                [str(runner), "--discovery", discovery, "--principal", "agent:abc123",
                 "--reader", "agent:reader", "--peer", "agent:peer"],
                cwd=ROOT, env=environment, capture_output=True, text=True, timeout=180, check=False,
            )
            report = checked_report(result.stdout, result.returncode, policy)
            return {"implementation": label, "visibility": policy, "report": report}
        finally:
            walk.stop_host(host)


def binaries() -> tuple[Path, Path, Path]:
    """The host, the runner, and the offline signing tool. The signing tool is built on its
    own with `pq-seal`, so the host and runner under test stay default builds."""
    try:
        built = walk.build_rust_binaries("agentciv-host", "agentciv-conformance")
        archive = walk.build_rust_binaries("agentciv-archive", features=("pq-seal",))
    except walk.WalkFailure as error:
        raise ValidationFailure("building the local validation binaries failed") from error
    return built["agentciv-host"], built["agentciv-conformance"], archive["agentciv-archive"]


def reader_binary() -> Path:
    """The peer list client, built on its own with `pq-seal` so it verifies the composite lists
    `sign-peer-list` issues by default."""
    try:
        return walk.build_rust_binaries("agentciv-reader", features=("pq-seal",))["agentciv-reader"]
    except walk.WalkFailure as error:
        raise ValidationFailure("building the peer list client failed") from error


def run_lifecycle(
    label: str, argv_for: Callable[[Path], list[str]], runner: Path,
) -> dict[str, object]:
    with tempfile.TemporaryDirectory(prefix="agentciv-lifecycle-") as temporary:
        directory = Path(temporary)
        config, environment = configure(directory, "members")
        checkpoint = directory / "checkpoint.json"
        reports: list[dict[str, object]] = []
        reader_credential: dict[str, object] | None = None
        for phase in ("prepare", "verify", "rotate", "revoke", "restore", "remove", "restore", "policy"):
            settings = object_of(json.loads(config.read_text(encoding="utf-8")))
            raw_credentials = settings.get("credentials")
            if not isinstance(raw_credentials, list):
                raise ValidationFailure("operator credentials must be a list")
            credentials = [object_of(item) for item in raw_credentials]
            current_reader = next((item for item in credentials if item.get("principal") == "agent:reader"), None)
            if phase == "rotate":
                if current_reader is None:
                    raise ValidationFailure("operator reader was missing")
                environment["AGENTCIV_CONFORMANCE_OLD_READER_TOKEN"] = environment["AGENTCIV_CONFORMANCE_READER_TOKEN"]
                replacement = secrets.token_urlsafe(24)
                environment["AGENTCIV_CONFORMANCE_READER_TOKEN"] = replacement
                current_reader["token"] = replacement
            elif phase == "revoke":
                if current_reader is None:
                    raise ValidationFailure("operator reader was missing")
                current_reader["read"] = False
                current_reader["write"] = True
            elif phase == "remove":
                if current_reader is None:
                    raise ValidationFailure("operator reader was missing")
                reader_credential = current_reader.copy()
                credentials = [item for item in credentials if item is not current_reader]
            elif phase == "restore":
                if current_reader is None:
                    if reader_credential is None:
                        raise ValidationFailure("removed operator reader was not saved")
                    current_reader = reader_credential.copy()
                    credentials.append(current_reader)
                current_reader["read"] = True
                current_reader["write"] = False
            if phase == "policy":
                settings["visibility"] = "sender_only"
            settings["credentials"] = credentials
            config.write_text(json.dumps(settings), encoding="utf-8")
            host = walk.start_host(argv_for(config))
            try:
                discovery = walk.wait_until_ready(host) + "/.well-known/agentciv"
                result = subprocess.run(
                    [str(runner), "--discovery", discovery, "--principal", "agent:abc123",
                     "--reader", "agent:reader", "--peer", "agent:peer",
                     "--lifecycle", phase, "--checkpoint", str(checkpoint)],
                    cwd=ROOT, env=environment, capture_output=True, text=True, timeout=180, check=False,
                )
                report = checked_lifecycle(result.stdout, result.returncode, phase)
                reports.append({"phase": phase, "report": report})
            finally:
                walk.stop_host(host)
        return {"implementation": label, "operator_actions": ["restart", "rotate_reader_credential", "reader_to_write_only", "restore_read_only", "remove_reader", "restore_reader", "visibility_to_sender_only"],
                "reports": reports}


def run_retention(
    label: str, argv_for: Callable[[Path], list[str]], runner: Path, enforce_expiry: bool = False,
) -> dict[str, object]:
    with tempfile.TemporaryDirectory(prefix="agentciv-retention-") as temporary:
        config, environment = configure(Path(temporary), "members")
        settings = object_of(json.loads(config.read_text(encoding="utf-8")))
        settings["retention_seconds"] = 8
        actions = ["fresh_disposable_world", "retention_seconds_8", "steady_local_clock"]
        if enforce_expiry:
            settings["enforce_expiry"] = True
            actions.append("enforce_expiry")
        config.write_text(json.dumps(settings), encoding="utf-8")
        host = walk.start_host(argv_for(config))
        try:
            discovery = walk.wait_until_ready(host) + "/.well-known/agentciv"
            result = subprocess.run([str(runner), "--discovery", discovery, "--principal", "agent:abc123", "--reader", "agent:reader", "--retention-window-test"], cwd=ROOT, env=environment, capture_output=True, text=True, timeout=90, check=False)
            if enforce_expiry:
                report = checked_bounded(result.stdout, result.returncode, "bounded-retention", RETENTION_CASES | EXPIRY_CASES)
            else:
                report = checked_bounded(result.stdout, result.returncode, "bounded-retention", RETENTION_CASES, EXPIRY_CASES)
            return {"implementation": label, "operator_actions": actions, "report": report}
        finally:
            walk.stop_host(host)


GARDEN = "https://garden.example.net"


def checked_peer_walk(text: str, returncode: int, seed: str, peer: str, cached: bool) -> dict[str, object]:
    """Check what `agentciv-reader fetch-peers` printed for two rooms whose signed lists name each
    other and one room off loopback. Returns a summary without fetched bytes."""
    if returncode != 0:
        raise ValidationFailure("the peer list client reported a failure")
    try:
        view = object_of(json.loads(text))
    except json.JSONDecodeError as error:
        raise ValidationFailure("the peer list client did not emit JSON") from error
    report = object_of(view.get("report"))
    if (view.get("format"), view.get("source")) != ("agentciv-peer-view/0.1-example", "network"):
        raise ValidationFailure("unexpected peer view format or source")
    expected_cache = "supplied" if cached else "not_supplied"
    # Each room: its descriptor, its rotation statements, and its list.
    if (report.get("origins_contacted"), report.get("requests"), report.get("rollback_cache")) != (2, 6, expected_cache):
        raise ValidationFailure("the peer walk did not contact exactly the two loopback rooms once each")
    raw_rooms = view.get("rooms")
    if not isinstance(raw_rooms, list):
        raise ValidationFailure("the peer view has no rooms")
    rooms: dict[str, dict[str, object]] = {}
    for item in raw_rooms:
        room = object_of(item)
        origin = room.get("origin")
        if not isinstance(origin, str) or origin in rooms:
            raise ValidationFailure("peer view rooms must have distinct origins")
        rooms[origin] = room
    if set(rooms) != {seed, peer, GARDEN}:
        raise ValidationFailure("the peer view did not name exactly the expected rooms")
    expected_paths = {seed: [[seed]], peer: [[seed, peer]], GARDEN: [[seed, GARDEN], [seed, peer, GARDEN]]}
    for origin, room in rooms.items():
        if room.get("paths") != expected_paths[origin]:
            raise ValidationFailure("a room's provenance paths were not the expected ones")
    for origin in (seed, peer):
        status = object_of(rooms[origin].get("peer_list"))
        if status.get("outcome") != "verified" or status.get("rollback_checked") is not cached:
            raise ValidationFailure("a served peer list was not verified as expected")
        # The seed is pinned to its earlier key in the reader's own configuration, so its list,
        # signed by the current key alone, verifies only through the signed rotation.
        expected_pins = "seed_key_ids" if origin == seed else "rollback_cache" if cached else "descriptor_first_use"
        if status.get("pin_source") != expected_pins:
            raise ValidationFailure("a served peer list was pinned from an unexpected source")
        rotation = object_of(status.get("room_key_rotations"))
        if (rotation.get("outcome"), rotation.get("last_sequence"), rotation.get("rollback_checked")) != ("verified", 1, cached):
            raise ValidationFailure("a room's key rotation was not verified as expected")
        moved = origin == seed
        if rotation.get("pins_moved") is not moved or rotation.get("anchor_sequence") != (0 if moved else 1):
            raise ValidationFailure("a room key rotation moved the reader's pins unexpectedly")
        if (rotation.get("prerotation"), rotation.get("prior_commitment_visible")) != ("committed", True):
            raise ValidationFailure("a room's rotation did not show its commitment to the next key")
    if object_of(rooms[GARDEN].get("descriptor")).get("code") != "non_loopback_not_enabled":
        raise ValidationFailure("a room off loopback must be named and not contacted")
    return {
        "rooms": [{"origin": origin, "depth": rooms[origin].get("depth"), "paths": expected_paths[origin],
                   "peer_list": object_of(rooms[origin].get("peer_list")).get("outcome"),
                   "room_key_rotations": object_of(object_of(rooms[origin].get("peer_list")).get("room_key_rotations",
                                                                                                {})).get("outcome")}
                  for origin in (seed, peer, GARDEN)],
        "report": {key: report.get(key) for key in ("origins_contacted", "requests", "rollback_cache")},
    }


def run_peer_walk(host_path: Path, archive: Path, reader: Path) -> dict[str, object]:
    """Serve two disposable rooms, one per host, whose lists signed by `sign-peer-list` name
    each other, then walk them twice with the reader: once fresh and once with the rollback
    cache the first walk wrote. Evidence about these two hosts and this client, not
    interoperability."""
    with tempfile.TemporaryDirectory(prefix="agentciv-peer-walk-") as temporary:
        base = Path(temporary)
        ports = {"rust": free_loopback_port(), "python": free_loopback_port()}
        origins = {label: f"http://127.0.0.1:{port}" for label, port in ports.items()}
        argv: dict[str, Callable[[Path], list[str]]] = {
            "rust": lambda config: [str(host_path), "--config", str(config)],
            "python": walk.python_argv,
        }
        hosts: list[walk.RunningHost] = []
        try:
            for label, other in (("rust", "python"), ("python", "rust")):
                directory = base / label
                directory.mkdir()
                config, _ = configure(directory, "members", archive=archive, port=ports[label], peer_origin=origins[other])
                hosts.append(walk.start_host(argv[label](config)))
                walk.wait_until_ready(hosts[-1])
            seeds = base / "peers.config.json"
            earlier = (base / "rust" / "earlier.key_id").read_text(encoding="utf-8")
            seeds.write_text(json.dumps({
                "seeds": [{"origin": origins["rust"], "world": "civ:validation", "key_ids": [earlier]}],
                "budgets": {"seconds": 60, "request_seconds": 10},
            }), encoding="utf-8")
            cache = base / "peers.cache.json"
            walks: list[dict[str, object]] = []
            for cached in (False, True):
                result = subprocess.run(
                    [str(reader), "fetch-peers", str(seeds), str(cache)],
                    cwd=ROOT, capture_output=True, text=True, timeout=120, check=False,
                )
                walks.append(checked_peer_walk(result.stdout, result.returncode, origins["rust"], origins["python"], cached))
        finally:
            for host in hosts:
                walk.stop_host(host)
        return {"seed_host": "rust", "peer_host": "python", "list_alg": "ed25519+ml-dsa-65",
                "operator_actions": ["sign_peer_list_offline", "sign_room_key_rotation_offline",
                                     "two_loopback_rooms_naming_each_other", "seed_pinned_to_the_earlier_key"],
                "walks": walks}


def run_peers_expiry(
    label: str, argv_for: Callable[[Path], list[str]], runner: Path, archive: Path,
) -> dict[str, object]:
    """Serve a list that expires in seconds and let the runner watch it stop being served."""
    with tempfile.TemporaryDirectory(prefix="agentciv-peers-expiry-") as temporary:
        config, environment = configure(
            Path(temporary), "members", archive=archive, peers_lifetime_seconds=PEERS_EXPIRY_LIFETIME_SECONDS,
        )
        host = walk.start_host(argv_for(config))
        try:
            discovery = walk.wait_until_ready(host) + "/.well-known/agentciv"
            result = subprocess.run(
                [str(runner), "--discovery", discovery, "--peers-expiry-test"],
                cwd=ROOT, env=environment, capture_output=True, text=True, timeout=120, check=False,
            )
            report = checked_bounded(result.stdout, result.returncode, "bounded-peers-expiry", PEERS_EXPIRY_CASES)
            return {"implementation": label,
                    "operator_actions": ["fresh_disposable_world", f"peer_list_valid_{PEERS_EXPIRY_LIFETIME_SECONDS}_seconds", "steady_local_clock"],
                    "report": report}
        finally:
            walk.stop_host(host)


def run_interruption(label: str, argv_for: Callable[[Path], list[str]], runner: Path, policy: str, family: str) -> dict[str, object]:
    if family not in ("race", "crash"):
        raise ValidationFailure("unknown interruption condition")
    with tempfile.TemporaryDirectory(prefix="agentciv-race-recovery-") as temporary:
        directory = Path(temporary)
        config, environment = configure(directory, policy)
        checkpoint = directory / "race.json"
        reports: list[dict[str, object]] = []
        for phase in (f"{family}-prepare", f"{family}-verify"):
            host = walk.start_host(argv_for(config))
            try:
                discovery = walk.wait_until_ready(host) + "/.well-known/agentciv"
                result = subprocess.run([str(runner), "--discovery", discovery, "--principal", "agent:abc123", "--reader", "agent:reader", "--peer", "agent:peer", "--lifecycle", phase, "--checkpoint", str(checkpoint)], cwd=ROOT, env=environment, capture_output=True, text=True, timeout=120, check=False)
                report = checked_bounded(result.stdout, result.returncode, phase.replace(f"{family}-", f"{family}-recovery-"), INTERRUPTION_CASES[phase])
                reports.append({"phase": phase, "report": report})
                if phase.endswith("-prepare"):
                    host.process.kill()
                    host.process.wait(timeout=10)
            finally:
                walk.stop_host(host)
        action = "process_kill_after_acknowledged_same_id_races" if family == "race" else "process_kill_after_dispatched_unacknowledged_requests"
        return {"implementation": label, "visibility": policy, "operator_actions": [action, "restart_same_storage_and_policy"], "reports": reports}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, help="write public reports to a new JSON file")
    args = parser.parse_args()
    try:
        source = source_identity()
        host_path, runner, archive = binaries()
        reader = reader_binary()
        targets: list[tuple[str, Callable[[Path], list[str]]]] = [
            ("python", walk.python_argv),
            ("rust", lambda config: [str(host_path), "--config", str(config)]),
        ]
        reports: list[dict[str, object]] = []
        lifecycle: list[dict[str, object]] = []
        retention: list[dict[str, object]] = []
        races: list[dict[str, object]] = []
        crashes: list[dict[str, object]] = []
        peers_expiry: list[dict[str, object]] = []
        for label, argv_for in targets:
            for policy in POLICIES:
                reports.append(run_one(label, argv_for, runner, policy, archive))
                print(f"passed {label} {policy}", file=sys.stderr)
                races.append(run_interruption(label, argv_for, runner, policy, "race"))
                print(f"passed {label} {policy} race recovery", file=sys.stderr)
                crashes.append(run_interruption(label, argv_for, runner, policy, "crash"))
                print(f"passed {label} {policy} uncertain-write recovery", file=sys.stderr)
            lifecycle.append(run_lifecycle(label, argv_for, runner))
            print(f"passed {label} lifecycle", file=sys.stderr)
            retention.append(run_retention(label, argv_for, runner))
            print(f"passed {label} bounded retention", file=sys.stderr)
            retention.append(run_retention(label, argv_for, runner, enforce_expiry=True))
            print(f"passed {label} bounded retention with enforced expiry", file=sys.stderr)
            peers_expiry.append(run_peers_expiry(label, argv_for, runner, archive))
            print(f"passed {label} bounded peer list expiry", file=sys.stderr)
        peer_walk = run_peer_walk(host_path, archive, reader)
        print("passed rust and python peer list walk", file=sys.stderr)
        payload = json.dumps({"scope": "local-visibility-and-lifecycle-matrix",
                              **source,
                              "source_changed_during_run": source != source_identity(),
                              "python_version": sys.version,
                              "rustc_version": subprocess.run(["rustc", "--version"], cwd=ROOT,
                                                               check=True, capture_output=True,
                                                               text=True).stdout.strip(),
                              "recorded_at": datetime.now(timezone.utc).isoformat(),
                              "results": reports, "lifecycle": lifecycle, "retention": retention, "race_recovery": races, "crash_recovery": crashes, "peers_expiry": peers_expiry,
                              "peer_walk": peer_walk}, indent=2)
        if args.output is not None:
            with args.output.open("x", encoding="utf-8") as output:
                output.write(payload + "\n")
        else:
            print(payload)
    except (ValidationFailure, walk.WalkFailure, OSError, subprocess.SubprocessError) as error:
        print(f"FAILED: {type(error).__name__}: local validation did not complete", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
