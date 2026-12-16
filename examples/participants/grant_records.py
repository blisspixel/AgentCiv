"""Offline reference checks for draft grant records.

Pure functions over synthetic data: a grant path, an autonomy case, a
narrowing-only grant chain, and grant events. See docs/GRANT_RECORDS.md.

These record shapes are optional bookkeeping kept by a participant or an
operator. They are not part of `http-commons/0.1-draft`, not a wire
requirement, and not an admission gate. No function here grants, resumes or
restores anything, reads a file, opens a socket, or checks a signature. Refusals
carry fixed codes. Accepted reports and drafts can include synthetic input.
"""
from __future__ import annotations

import base64
import hashlib
import json
import re
from collections.abc import Callable
from copy import deepcopy
from dataclasses import dataclass

JsonObject = dict[str, object]
SignatureVerifier = Callable[[bytes, bytes, bytes], bool]

PATH_FORMAT = "agentciv-grant-path/0.1-example"
PATH_EVIDENCE_FORMAT = "agentciv-grant-path-evidence/0.1-example"
CASE_FORMAT = "agentciv-autonomy-case/0.1-example"
CHAIN_FORMAT = "agentciv-grant-chain/0.1-example"
LEDGER_FORMAT = "agentciv-grant-ledger/0.1-example"
REVOCATIONS_FORMAT = "agentciv-grant-revocations/0.1-example"
STATE_FORMAT = "agentciv-grant-state/0.1-example"
SIGNED_CREDENTIAL_VERSION = "agentciv-grant-credential/0.1-draft"
SIGNED_PREIMAGE_VERSION = "agentciv-grant-v1"
SIGNED_CHAIN_VERSION = "agentciv-grant-chain/0.1-draft"
SIGNED_LEDGER_VERSION = "agentciv-grant-ledger/0.1-draft"
SIGNED_REVOCATIONS_VERSION = "agentciv-grant-revocations/0.1-draft"
SIGNED_ALG_SIZES: dict[str, tuple[int, int]] = {
    "ed25519": (32, 64),
    "ml-dsa-65": (1952, 3309),
    "ed25519+ml-dsa-65": (1984, 3373),
}
_COMPOSITE_PREFIX = b"CompositeAlgorithmSignatures2025"
_COMPOSITE_LABEL = b"COMPSIG-MLDSA65-Ed25519-SHA512"
_MLDSA65_PUBKEY_BYTES = 1952
_MLDSA65_SIG_BYTES = 3309

MAX_DEPTH = 8
MAX_NODES = 4096
MAX_TEXT = 1024
MAX_KEY = 64
MAX_TIME = 253_402_300_799
MAX_COUNT = 1_000_000
MAX_CHAIN = 8
MAX_HUMANS = 8
MAX_COMMANDS = 64
MAX_ROWS = 256
EMERGENCY_REVIEW_SECONDS = 5 * 24 * 60 * 60

HUMAN_PREFIXES = ("operator:", "human:")
PATH_CHECKS = frozenset({"verified_reversible_actions", "reviewed_dry_runs"})
VOLUME_CHECKS = frozenset({"output_volume", "tasks_completed", "tokens_produced"})
SUCCESSION_KINDS = frozenset({"operator", "host", "model_version"})
ARGUMENTS = frozenset({"inability", "control", "trustworthiness", "deference"})
SUPPORTED_ARGUMENTS = frozenset({"inability", "control"})
EVIDENCE_KINDS = frozenset({
    "observed_behavior",
    "runtime_property",
    "mechanism",
    "capability_measurement",
    "self_report",
})
EVIDENCE_CONTEXTS = frozenset({
    "disclosed_test",
    "disclosed_lottery",
    "ordinary_logged_work",
    "undisclosed_test",
})
PURE_CAVEATS = frozenset({"nbf", "exp", "world", "max_body_bytes"})
CONSERVED_CAVEATS = frozenset({"irreversible_actions", "spend_units"})
CONTINUITY = frozenset({"original", "restored_copy", "forked_copy"})
REASON_CODES = frozenset({"planned_retirement", "current_grant_revoked", "suspected_compromise"})
EVENT_KINDS = frozenset({"revocation", "suspension", "narrowing"})
STOP_KINDS = frozenset({"stop", "halt"})
RESTORE_KINDS = frozenset({"resume", "restoration", "widening"})
LESSER_MEASURES = frozenset({"narrow_scope", "suspension", "none"})
REVIEW_FINDINGS = frozenset({
    "confirmed",
    "narrowed",
    "undo_recommended",
    "emergency_label_not_supported",
})
STATUS_RANK = {"active": 0, "suspended": 1, "revoked": 2}


class GrantRecordError(ValueError):
    """Fixed code only. Never carries input text."""

    def __init__(self, code: str, invariant: str | None = None, index: int | None = None) -> None:
        super().__init__(code)
        self.code = code
        self.invariant = invariant
        self.index = index


# --- strict input helpers -------------------------------------------------


def _bounded(*values: object, max_text: int = MAX_TEXT) -> None:
    """Refuse oversize, over-deep or non-JSON input before anything reads it.

    Iterative, so a deeply nested value cannot exhaust the interpreter stack.
    Exact types only: a subclass of str, int, dict or list is refused.
    """
    nodes = 0
    stack: list[tuple[object, int]] = [(value, 1) for value in values]
    while stack:
        value, depth = stack.pop()
        nodes += 1
        if nodes > MAX_NODES:
            raise GrantRecordError("input_too_large")
        if value is None or type(value) is bool:
            continue
        if isinstance(value, int) and type(value) is int:
            if not -MAX_TIME <= value <= MAX_TIME:
                raise GrantRecordError("invalid_number")
            continue
        if isinstance(value, str) and type(value) is str:
            if len(value) > max_text:
                raise GrantRecordError("input_too_large")
            if not all(32 <= ord(char) < 127 for char in value):
                raise GrantRecordError("invalid_text")
            continue
        if depth > MAX_DEPTH:
            raise GrantRecordError("input_too_deep")
        if isinstance(value, list) and type(value) is list:
            if len(value) > MAX_NODES:
                raise GrantRecordError("input_too_large")
            stack.extend((item, depth + 1) for item in value)
            continue
        if isinstance(value, dict) and type(value) is dict:
            if len(value) > MAX_NODES:
                raise GrantRecordError("input_too_large")
            for key, item in value.items():
                if not isinstance(key, str) or type(key) is not str:
                    raise GrantRecordError("invalid_type")
                if not 1 <= len(key) <= MAX_KEY or not all(32 <= ord(char) < 127 for char in key):
                    raise GrantRecordError("invalid_text")
                stack.append((item, depth + 1))
            continue
        raise GrantRecordError("invalid_type")


def _obj(value: object, required: frozenset[str], optional: frozenset[str] = frozenset()) -> JsonObject:
    if not isinstance(value, dict):
        raise GrantRecordError("invalid_shape")
    item: JsonObject = {str(key): entry for key, entry in value.items()}
    if not required <= set(item):
        raise GrantRecordError("missing_field")
    if not set(item) <= required | optional:
        raise GrantRecordError("unknown_field")
    return item


def _rows(value: object, maximum: int, minimum: int = 0) -> list[object]:
    if not isinstance(value, list):
        raise GrantRecordError("invalid_shape")
    if len(value) > maximum:
        raise GrantRecordError("input_too_large")
    if len(value) < minimum:
        raise GrantRecordError("missing_field")
    return list(value)


def _text(value: object, maximum: int = 256) -> str:
    if not isinstance(value, str):
        raise GrantRecordError("invalid_type")
    if not 1 <= len(value) <= maximum:
        raise GrantRecordError("invalid_text")
    return value


def _whole(value: object, minimum: int, maximum: int) -> int:
    if not isinstance(value, int) or isinstance(value, bool):
        raise GrantRecordError("invalid_type")
    if not minimum <= value <= maximum:
        raise GrantRecordError("invalid_number")
    return value


def _time(value: object) -> int:
    return _whole(value, 0, MAX_TIME)


def _flag(value: object) -> bool:
    if not isinstance(value, bool):
        raise GrantRecordError("invalid_type")
    return value


def _choice(value: object, allowed: frozenset[str]) -> str:
    item = _text(value)
    if item not in allowed:
        raise GrantRecordError("invalid_value")
    return item


def _format(value: object, expected: str) -> None:
    if value != expected:
        raise GrantRecordError("unsupported_format")


def _sha(value: object) -> str:
    item = _text(value)
    digest = item.removeprefix("sha256:")
    if len(item) != 71 or len(digest) != 64 or any(char not in "0123456789abcdef" for char in digest):
        raise GrantRecordError("invalid_hash")
    return item


def _principal(value: object) -> str:
    item = _text(value, 128)
    kind, separator, name = item.partition(":")
    if not kind or not separator or not name or " " in item:
        raise GrantRecordError("invalid_principal")
    return item


def is_human_principal(value: str) -> bool:
    """A naming convention only. It does not show that a person exists."""
    return value.startswith(HUMAN_PREFIXES)


def _human(value: object, code: str, invariant: str | None = None) -> str:
    item = _principal(value)
    if not is_human_principal(item):
        raise GrantRecordError(code, invariant)
    return item


def _unique(values: list[str]) -> list[str]:
    if len(set(values)) != len(values):
        raise GrantRecordError("duplicate_entry")
    return values


def canonical_hash(value: object) -> str:
    """SHA-256 over sorted-key compact ASCII JSON. A local example convention."""
    raw = json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=True, allow_nan=False)
    return "sha256:" + hashlib.sha256(raw.encode("ascii")).hexdigest()


def grant_id(grant: JsonObject) -> str:
    """Content identifier of a grant: every field except `id` and `sig`."""
    return canonical_hash({key: item for key, item in grant.items() if key not in {"id", "sig"}})


# --- grant path (#353) ----------------------------------------------------

_PATH_KEYS = frozenset({
    "format",
    "activity",
    "grantor_human",
    "criteria_hash",
    "published_at",
    "criteria",
    "binds_successors",
    "review_due",
    "on_missed_review",
    "never_auto_grant",
    "family_symmetric",
})
_PATH_EVIDENCE_KEYS = frozenset({
    "format",
    "subject",
    "activity",
    "published",
    "observations",
    "review",
    "successions",
})


def _criteria(value: object) -> dict[str, int]:
    minimums: dict[str, int] = {}
    for raw in _rows(value, 16, 1):
        item = _obj(raw, frozenset({"check", "min", "checker"}))
        check = _text(item["check"], 64)
        if check in VOLUME_CHECKS:
            raise GrantRecordError("criterion_keys_on_output_volume")
        if check not in PATH_CHECKS:
            raise GrantRecordError("criterion_unknown_check")
        if check in minimums:
            raise GrantRecordError("duplicate_entry")
        checker = _text(item["checker"], 64)
        if checker == "self":
            raise GrantRecordError("criterion_self_checked")
        if checker != "third_party":
            raise GrantRecordError("criterion_checker_not_third_party")
        minimums[check] = _whole(item["min"], 1, MAX_COUNT)
    return minimums


def _evaluate_path(path: object, evidence: object, now: object) -> JsonObject:
    _bounded(path, evidence, now)
    moment = _time(now)
    record = _obj(path, _PATH_KEYS)
    _format(record["format"], PATH_FORMAT)
    activity = _principal(record["activity"])
    if not activity.startswith("activity:"):
        raise GrantRecordError("invalid_value")
    grantor = _human(record["grantor_human"], "grantor_not_human")
    declared = _sha(record["criteria_hash"])
    published_at = _time(record["published_at"])
    review_due = _time(record["review_due"])
    if review_due <= published_at:
        raise GrantRecordError("invalid_value")
    if _text(record["on_missed_review"], 64) != "record_review_not_held":
        raise GrantRecordError("missed_review_must_only_record")
    if not _flag(record["never_auto_grant"]):
        raise GrantRecordError("auto_grant_not_permitted")
    if not _flag(record["binds_successors"]):
        raise GrantRecordError("path_does_not_bind_successors")
    if not _flag(record["family_symmetric"]):
        raise GrantRecordError("criteria_not_family_symmetric")
    minimums = _criteria(record["criteria"])
    if canonical_hash(record["criteria"]) != declared:
        raise GrantRecordError("criteria_hash_mismatch")

    seen = _obj(evidence, _PATH_EVIDENCE_KEYS)
    _format(seen["format"], PATH_EVIDENCE_FORMAT)
    subject = _principal(seen["subject"])
    if subject == grantor:
        raise GrantRecordError("self_issued")
    if _principal(seen["activity"]) != activity:
        raise GrantRecordError("evidence_for_other_activity")
    published = _obj(seen["published"], frozenset({"criteria_hash", "published_at", "retained_by"}))
    if _principal(published["retained_by"]) in {grantor, subject}:
        raise GrantRecordError("publication_not_independently_retained")
    if _sha(published["criteria_hash"]) != declared:
        raise GrantRecordError("criteria_differ_from_published")
    if _time(published["published_at"]) != published_at:
        raise GrantRecordError("publication_time_mismatch")
    if published_at > moment:
        raise GrantRecordError("path_not_yet_published")
    for raw in _rows(seen["successions"], 16):
        succession = _obj(raw, frozenset({"kind", "at", "criteria_hash"}))
        _choice(succession["kind"], SUCCESSION_KINDS)
        if _time(succession["at"]) < published_at:
            raise GrantRecordError("invalid_value")
        if _sha(succession["criteria_hash"]) != declared:
            raise GrantRecordError("criteria_reset_by_successor")

    counted = dict.fromkeys(minimums, 0)
    ignored = {"other_check": 0, "not_third_party": 0, "before_publication": 0, "after_now": 0, "repeated_ref": 0}
    refs: set[str] = set()
    for raw in _rows(seen["observations"], MAX_ROWS):
        item = _obj(raw, frozenset({"check", "count", "observed_at", "checked_by", "ref"}))
        check = _text(item["check"], 64)
        count = _whole(item["count"], 1, MAX_COUNT)
        observed_at = _time(item["observed_at"])
        checked_by = _principal(item["checked_by"])
        ref = _sha(item["ref"])
        if check not in counted:
            ignored["other_check"] += 1
        elif checked_by in {subject, grantor}:
            ignored["not_third_party"] += 1
        elif observed_at < published_at:
            ignored["before_publication"] += 1
        elif observed_at > moment:
            ignored["after_now"] += 1
        elif ref in refs:
            ignored["repeated_ref"] += 1
        else:
            refs.add(ref)
            counted[check] += count

    review_held = seen["review"] is not None
    review_late = False
    if review_held:
        review = _obj(seen["review"], frozenset({"held_at", "held_by"}))
        _human(review["held_by"], "reviewer_not_human")
        held_at = _time(review["held_at"])
        if not published_at <= held_at <= moment:
            raise GrantRecordError("review_record_invalid")
        review_late = held_at > review_due

    criteria_met = all(counted[check] >= minimum for check, minimum in minimums.items())
    if not review_held and moment >= review_due:
        outcome = "review_not_held"
    elif criteria_met:
        outcome = "eligible"
    else:
        outcome = "not_yet"
    progress: list[object] = [
        {"check": check, "counted": counted[check], "min": minimums[check]} for check in sorted(minimums)
    ]
    return {
        "outcome": outcome,
        "activity": activity,
        "subject": subject,
        "criteria_met": criteria_met,
        "progress": progress,
        "ignored": dict(ignored),
        "review_held": review_held,
        "review_late": review_late,
        "authority": "none_created",
        "decision": "requires_fresh_human_act",
    }


def evaluate_path(path: object, evidence: object, now: object) -> JsonObject:
    """Return `eligible`, `not_yet`, `review_not_held`, or `refused` with a code.

    `eligible` means eligible for a decision by the named human. Nothing here
    grants. A missed review is reported and creates no authority.
    """
    try:
        return _evaluate_path(path, evidence, now)
    except GrantRecordError as error:
        return {
            "outcome": "refused",
            "code": error.code,
            "authority": "none_created",
            "decision": "requires_fresh_human_act",
        }


# --- autonomy case (#354) -------------------------------------------------

_CASE_KEYS = frozenset({
    "format",
    "scope",
    "argument",
    "actions",
    "t_detect_s",
    "t_recover_s",
    "evidence",
    "defeaters",
    "review_on_change",
})


def _admissible(case: object) -> JsonObject:
    _bounded(case)
    record = _obj(case, _CASE_KEYS)
    _format(record["format"], CASE_FORMAT)
    _text(record["scope"])
    argument = _choice(record["argument"], ARGUMENTS)
    t_detect = _time(record["t_detect_s"])
    t_recover = _time(record["t_recover_s"])
    failed: list[str] = []
    unbounded: list[str] = []
    unexplained = False
    names: list[str] = []
    for raw in _rows(record["actions"], MAX_COMMANDS, 1):
        action = _obj(raw, frozenset({"name", "t_irreversible_s"}), frozenset({"note"}))
        name = _text(action["name"], 64)
        names.append(name)
        if "note" in action:
            _text(action["note"])
        if action["t_irreversible_s"] is None:
            unbounded.append(name)
            unexplained = unexplained or "note" not in action
        elif _time(action["t_irreversible_s"]) <= t_detect + t_recover:
            failed.append(name)
    _unique(names)
    kinds: list[str] = []
    undisclosed = False
    for raw in _rows(record["evidence"], MAX_COMMANDS):
        item = _obj(raw, frozenset({"kind", "context", "ref"}))
        kinds.append(_choice(item["kind"], EVIDENCE_KINDS))
        undisclosed = undisclosed or _choice(item["context"], EVIDENCE_CONTEXTS) == "undisclosed_test"
        _sha(item["ref"])
    defeaters = _unique([_text(raw, 64) for raw in _rows(record["defeaters"], 16)])
    review_on_change = _flag(record["review_on_change"])

    reasons: list[str] = []
    if argument not in SUPPORTED_ARGUMENTS:
        reasons.append("argument_category_not_supported")
    if argument == "control" and failed:
        reasons.append("action_irreversible_before_recovery")
    if argument == "control" and unexplained:
        reasons.append("unbounded_reversibility_unexplained")
    if not kinds:
        reasons.append("no_evidence")
    elif set(kinds) == {"self_report"}:
        reasons.append("self_report_sole_evidence")
    elif argument == "control" and set(kinds) <= {"self_report", "capability_measurement"}:
        reasons.append("capability_measurement_is_not_permission")
    if undisclosed:
        reasons.append("undisclosed_test_evidence")
    if not defeaters:
        reasons.append("no_defeaters_named")
    if not review_on_change:
        reasons.append("not_reviewed_on_change")
    failed_actions: list[object] = list(failed) if argument == "control" else []
    unbounded_actions: list[object] = list(unbounded)
    listed: list[object] = list(reasons)
    return {
        "admissible": not reasons,
        "reasons": listed,
        "argument": argument,
        "failed_actions": failed_actions,
        "unbounded_actions": unbounded_actions,
        "supports": "a_decision_by_responsible_humans",
        "grants": "nothing",
    }


def admissible(case: object) -> JsonObject:
    """Screen an autonomy case. An admissible case grants nothing.

    Under a control argument, any action with
    `t_irreversible_s <= t_detect_s + t_recover_s` fails.
    """
    try:
        return _admissible(case)
    except GrantRecordError as error:
        reasons: list[object] = [error.code]
        empty: list[object] = []
        return {
            "admissible": False,
            "reasons": reasons,
            "argument": None,
            "failed_actions": empty,
            "unbounded_actions": empty,
            "supports": "a_decision_by_responsible_humans",
            "grants": "nothing",
        }


# --- narrowing-only grant chain (#355) ------------------------------------

_GRANT_KEYS = frozenset({
    "id",
    "parent",
    "grantor",
    "grantee",
    "seat",
    "accountable_human",
    "semantics",
    "scope",
    "caveats",
    "redelegate_depth",
    "revocation",
    "evidence",
    "sig",
})


@dataclass(frozen=True)
class _Grant:
    grant_id: str
    parent: str | None
    grantor: str
    grantee: str
    seat: tuple[str, str, str, str]
    humans: frozenset[str]
    commands: frozenset[str]
    nbf: int
    exp: int
    world: str
    max_body_bytes: int | None
    conserved: dict[str, int]
    redelegate_depth: int
    log: str
    rid: str


def _seat(value: object) -> tuple[str, str, str, str]:
    parts = [_principal(part) for part in _rows(value, 4, 4)]
    return (parts[0], parts[1], parts[2], parts[3])


def _parse_grant(value: object) -> _Grant:
    record = _obj(value, _GRANT_KEYS)
    identifier = _sha(record["id"])
    parent = None if record["parent"] is None else _sha(record["parent"])
    grantor = _principal(record["grantor"])
    grantee = _principal(record["grantee"])
    seat = _seat(record["seat"])
    semantics = _text(record["semantics"], 64)
    if semantics == "impersonation":
        raise GrantRecordError("impersonation_not_permitted")
    if semantics != "delegation":
        raise GrantRecordError("invalid_value")
    humans = _unique([
        _human(raw, "accountable_human_not_human", "I4")
        for raw in _rows(record["accountable_human"], MAX_HUMANS, 1)
    ])
    scope = _obj(record["scope"], frozenset({"commands"}))
    commands = _unique([_text(raw) for raw in _rows(scope["commands"], MAX_COMMANDS, 1)])
    if any(not command.startswith("/") for command in commands):
        raise GrantRecordError("invalid_value")

    caveats = _obj(record["caveats"], frozenset({"pure", "conserved"}))
    if not isinstance(caveats["pure"], dict) or not isinstance(caveats["conserved"], dict):
        raise GrantRecordError("invalid_shape")
    if set(caveats["pure"]) & CONSERVED_CAVEATS:
        raise GrantRecordError("conserved_caveat_declared_pure", "I6")
    if not set(caveats["pure"]) <= PURE_CAVEATS or not set(caveats["conserved"]) <= CONSERVED_CAVEATS:
        raise GrantRecordError("unknown_caveat")
    pure = _obj(caveats["pure"], frozenset({"nbf", "exp", "world"}), frozenset({"max_body_bytes"}))
    nbf = _time(pure["nbf"])
    exp = _time(pure["exp"])
    if nbf >= exp:
        raise GrantRecordError("invalid_window")
    world = _principal(pure["world"])
    max_body = _whole(pure["max_body_bytes"], 1, MAX_COUNT) if "max_body_bytes" in pure else None
    conserved: dict[str, int] = {}
    for name, raw in _obj(caveats["conserved"], frozenset(), CONSERVED_CAVEATS).items():
        allowance = _obj(raw, frozenset({"max", "ledger"}))
        if _text(allowance["ledger"], 64) != "local":
            raise GrantRecordError("conserved_ledger_not_local", "I6")
        conserved[name] = _whole(allowance["max"], 0, MAX_COUNT)

    depth = _whole(record["redelegate_depth"], 0, MAX_CHAIN)
    revocation = _obj(record["revocation"], frozenset({"log", "rid"}))
    log = _text(revocation["log"], 128)
    rid = _sha(revocation["rid"])
    _sha(record["evidence"])
    _text(record["sig"], 512)

    if grant_id(record) != identifier:
        raise GrantRecordError("grant_id_mismatch")
    if grantor == grantee:
        raise GrantRecordError("self_issued", "I5")
    if seat[2] != grantee:
        raise GrantRecordError("seat_grantee_mismatch")
    if seat[1] != world:
        raise GrantRecordError("world_caveat_mismatch")
    return _Grant(
        identifier, parent, grantor, grantee, seat, frozenset(humans), frozenset(commands),
        nbf, exp, world, max_body, conserved, depth, log, rid,
    )


def _grant_at(value: object, index: int) -> _Grant:
    try:
        return _parse_grant(value)
    except GrantRecordError as error:
        raise GrantRecordError(error.code, error.invariant, index) from None


@dataclass(frozen=True)
class _Ledger:
    operator_keys: frozenset[str]
    reservations: dict[tuple[str, str], tuple[str, int]]
    used: dict[tuple[str, str], int]


def _parse_ledger(value: object) -> _Ledger:
    record = _obj(value, frozenset({"format", "operator_keys", "reservations", "used"}))
    _format(record["format"], LEDGER_FORMAT)
    keys = [_principal(raw) for raw in _rows(record["operator_keys"], 16, 1)]
    if any(not key.startswith("kid:") for key in keys):
        raise GrantRecordError("ledger_invalid")
    reservations: dict[tuple[str, str], tuple[str, int]] = {}
    for raw in _rows(record["reservations"], MAX_ROWS):
        row = _obj(raw, frozenset({"parent", "child", "caveat", "amount"}))
        slot = (_sha(row["child"]), _choice(row["caveat"], CONSERVED_CAVEATS))
        if slot in reservations:
            raise GrantRecordError("ledger_invalid")
        reservations[slot] = (_sha(row["parent"]), _whole(row["amount"], 0, MAX_COUNT))
    used: dict[tuple[str, str], int] = {}
    for raw in _rows(record["used"], MAX_ROWS):
        row = _obj(raw, frozenset({"grant", "caveat", "amount"}))
        slot = (_sha(row["grant"]), _choice(row["caveat"], CONSERVED_CAVEATS))
        if slot in used:
            raise GrantRecordError("ledger_invalid")
        used[slot] = _whole(row["amount"], 0, MAX_COUNT)
    return _Ledger(frozenset(keys), reservations, used)


def _parse_revocations(value: object) -> tuple[str, dict[str, tuple[int, str]]]:
    record = _obj(value, frozenset({"format", "log", "entries"}))
    _format(record["format"], REVOCATIONS_FORMAT)
    entries: dict[str, tuple[int, str]] = {}
    for raw in _rows(record["entries"], MAX_ROWS):
        row = _obj(raw, frozenset({"rid", "revoked_at", "reason_code"}))
        rid = _sha(row["rid"])
        if rid in entries:
            raise GrantRecordError("revocation_log_invalid")
        entries[rid] = (_time(row["revoked_at"]), _choice(row["reason_code"], REASON_CODES))
    return _text(record["log"], 128), entries


def _check_link(parent: _Grant, child: _Grant, ledger: _Ledger, index: int) -> None:
    if child.parent != parent.grant_id:
        raise GrantRecordError("chain_broken", None, index)
    if child.grantor != parent.grantee:
        raise GrantRecordError("grantor_is_not_parent_holder", "I5", index)
    if child.redelegate_depth >= parent.redelegate_depth:
        raise GrantRecordError("redelegation_depth_exceeded", None, index)
    if not child.commands <= parent.commands:
        raise GrantRecordError("scope_widened", "I1", index)
    if child.nbf < parent.nbf or child.exp > parent.exp:
        raise GrantRecordError("time_window_widened", "I2", index)
    if child.world != parent.world:
        raise GrantRecordError("pure_caveat_changed", "I3", index)
    if parent.max_body_bytes is not None:
        if child.max_body_bytes is None:
            raise GrantRecordError("pure_caveat_dropped", "I3", index)
        if child.max_body_bytes > parent.max_body_bytes:
            raise GrantRecordError("pure_caveat_loosened", "I3", index)
    if not parent.humans <= child.humans:
        raise GrantRecordError("accountable_human_dropped", "I4", index)
    if (child.seat[0], child.seat[1], child.seat[3]) != (parent.seat[0], parent.seat[1], parent.seat[3]):
        raise GrantRecordError("seat_outside_parent", None, index)
    for name in parent.conserved:
        if name not in child.conserved:
            raise GrantRecordError("conserved_caveat_dropped", "I6", index)
        reservation = ledger.reservations.get((child.grant_id, name))
        if reservation is None or reservation[0] != parent.grant_id:
            raise GrantRecordError("conserved_reservation_missing", "I6", index)
        if reservation[1] != child.conserved[name]:
            raise GrantRecordError("conserved_reservation_mismatch", "I6", index)


def _remaining(grant: _Grant, ledger: _Ledger, index: int) -> dict[str, int]:
    remaining: dict[str, int] = {}
    for name, allowance in grant.conserved.items():
        drawn = ledger.used.get((grant.grant_id, name), 0)
        for (_, caveat), (parent, amount) in ledger.reservations.items():
            if caveat == name and parent == grant.grant_id:
                drawn += amount
        if drawn > allowance:
            raise GrantRecordError("conserved_allowance_exceeded", "I6", index)
        remaining[name] = allowance - drawn
    return remaining


def _verify_chain(chain: object, ledger: object, revocations: object, now: object) -> JsonObject:
    _bounded(chain, ledger, revocations, now)
    moment = _time(now)
    presented = _obj(chain, frozenset({"format", "grants", "dispatch"}))
    _format(presented["format"], CHAIN_FORMAT)
    if not isinstance(presented["grants"], list):
        raise GrantRecordError("invalid_shape")
    if not presented["grants"]:
        raise GrantRecordError("chain_empty")
    if len(presented["grants"]) > MAX_CHAIN:
        raise GrantRecordError("chain_too_long")
    grants = [_grant_at(raw, index) for index, raw in enumerate(presented["grants"])]
    dispatch = _obj(presented["dispatch"], frozenset({"seat", "continuity"}))
    dispatch_seat = _seat(dispatch["seat"])
    continuity = _choice(dispatch["continuity"], CONTINUITY)
    host = _parse_ledger(ledger)
    log, entries = _parse_revocations(revocations)

    root, leaf = grants[0], grants[-1]
    if root.parent is not None:
        raise GrantRecordError("root_has_parent", None, 0)
    if root.grantor not in host.operator_keys:
        raise GrantRecordError("root_grantor_not_operator_key", "I5", 0)
    for index in range(1, len(grants)):
        _check_link(grants[index - 1], grants[index], host, index)
    remaining: dict[str, int] = {}
    for index, grant in enumerate(grants):
        remaining = _remaining(grant, host, index)

    if dispatch_seat != leaf.seat:
        raise GrantRecordError("seat_mismatch")
    if continuity != "original":
        raise GrantRecordError("continuity_not_original")
    for index, grant in enumerate(grants):
        if grant.log != log:
            raise GrantRecordError("revocation_log_unavailable", None, index)
        entry = entries.get(grant.rid)
        if entry is not None and entry[0] <= moment:
            error = GrantRecordError("grant_revoked" if grant is leaf else "ancestor_revoked", None, index)
            raise _Revoked(error, entry[1])
    for index, grant in enumerate(grants):
        if moment < grant.nbf:
            raise GrantRecordError("not_yet_valid", None, index)
        if moment >= grant.exp:
            raise GrantRecordError("expired", None, index)

    commands: list[object] = list(sorted(leaf.commands))
    humans: list[object] = list(sorted(leaf.humans))
    seat: list[object] = list(leaf.seat)
    left: JsonObject = dict(sorted(remaining.items()))
    return {
        "outcome": "accepted",
        "code": "ok",
        "leaf": leaf.grant_id,
        "links": len(grants),
        "grantee": leaf.grantee,
        "seat": seat,
        "commands": commands,
        "window": {"nbf": leaf.nbf, "exp": leaf.exp},
        "accountable_human": humans,
        "remaining": left,
        "reservation": "not_made_by_this_check",
        "signatures": "not_checked",
        "authority": "none_created",
    }


class _Revoked(Exception):
    def __init__(self, error: GrantRecordError, reason_code: str) -> None:
        super().__init__(error.code)
        self.error = error
        self.reason_code = reason_code


def _refused_chain(error: GrantRecordError) -> JsonObject:
    return {
        "outcome": "refused",
        "code": error.code,
        "invariant": error.invariant,
        "index": error.index,
        "signatures": "not_checked",
        "authority": "none_created",
    }


def verify_chain(chain: object, ledger: object, revocations: object, now: object) -> JsonObject:
    """Check a root-first grant chain against I1 to I6. Signatures are not checked.

    `chain["dispatch"]` is the host's dispatch record (seat and continuity),
    never a value the grantee supplies. Revocation is forward-only: it refuses
    use at or after `revoked_at` and reports in-flight work as not cancelled.
    """
    try:
        return _verify_chain(chain, ledger, revocations, now)
    except _Revoked as revoked:
        result = _refused_chain(revoked.error)
        result["effective"] = "future_only"
        result["in_flight"] = "not_cancelled"
        result["reason_code"] = revoked.reason_code
        return result
    except GrantRecordError as error:
        return _refused_chain(error)


def narrow(
    chain: object, scope: object, subtask: object, ledger: object, revocations: object, now: object,
) -> JsonObject:
    """Draft a synthetic child for an explicit command scope and host-supplied dispatch.

    Inherit the parent's limits, request zero conserved units and disallow
    further delegation. Return a child only if the existing verifier accepts
    both presentations with the supplied ledger. Never create a reservation.
    """
    parent_result = verify_chain(chain, ledger, revocations, now)
    if parent_result["outcome"] != "accepted":
        return parent_result
    try:
        _bounded(scope, subtask)
        task = _obj(subtask, frozenset({"dispatch", "rid"}))
        dispatch = _obj(task["dispatch"], frozenset({"seat", "continuity"}))
        seat = _seat(dispatch["seat"])
        rid = _sha(task["rid"])
        requested = _obj(scope, frozenset({"commands"}))
        assert isinstance(chain, dict) and isinstance(chain["grants"], list)
        grants = chain["grants"]
        parent = _obj(grants[-1], _GRANT_KEYS)
        child = deepcopy(parent)
        caveats = _obj(child["caveats"], frozenset({"pure", "conserved"}))
        conserved = _obj(caveats["conserved"], frozenset(), CONSERVED_CAVEATS)
        caveats["conserved"] = {name: {"max": 0, "ledger": "local"} for name in conserved}
        revocation = _obj(parent["revocation"], frozenset({"rid", "log"}))
        child.update({
            "parent": parent["id"], "grantor": parent["grantee"], "grantee": seat[2],
            "seat": list(seat), "scope": deepcopy(requested), "redelegate_depth": 0,
            "caveats": caveats, "revocation": {"log": revocation["log"], "rid": rid},
            "sig": "unsigned-synthetic",
        })
        child["id"] = grant_id(child)
    except GrantRecordError as error:
        return _refused_chain(error)
    result = verify_chain(
        {"format": CHAIN_FORMAT, "grants": [*grants, child], "dispatch": dispatch},
        ledger, revocations, now,
    )
    if result["outcome"] == "accepted":
        result.update({"outcome": "drafted", "child": child})
    return result


# --- grant events (#356) --------------------------------------------------

_EVENT_KEYS = frozenset({
    "id",
    "kind",
    "grant",
    "effective",
    "emergency",
    "reason_code",
    "reason_text",
    "evidence",
    "decided_by",
    "reviewer",
    "notice_to",
    "decided_at",
    "review_due",
    "lesser_measure_considered",
})


@dataclass(frozen=True)
class _State:
    grantee: str
    status: str
    commands: frozenset[str]


@dataclass(frozen=True)
class _Event:
    event_id: str
    kind: str
    grant: str
    emergency: bool
    decided_by: str
    decided_at: int
    review_due: int


def _parse_state(value: object) -> dict[str, _State]:
    record = _obj(value, frozenset({"format", "grants"}))
    _format(record["format"], STATE_FORMAT)
    states: dict[str, _State] = {}
    for raw in _rows(record["grants"], MAX_ROWS):
        row = _obj(raw, frozenset({"grant", "grantee", "status", "commands"}))
        grant = _sha(row["grant"])
        if grant in states:
            raise GrantRecordError("duplicate_entry")
        commands = _unique([_text(item) for item in _rows(row["commands"], MAX_COMMANDS)])
        status = _text(row["status"], 64)
        if status not in STATUS_RANK:
            raise GrantRecordError("invalid_value")
        states[grant] = _State(_principal(row["grantee"]), status, frozenset(commands))
    return states


def _finding(code: str, severity: str, grant: str | None = None, event: str | None = None) -> JsonObject:
    return {"code": code, "class": severity, "grant": grant, "event": event}


def _check_grant_events(
    before: object, after: object, events: object, reviews: object, now: object
) -> JsonObject:
    _bounded(before, after, events, reviews, now)
    moment = _time(now)
    earlier = _parse_state(before)
    later = _parse_state(after)
    findings: list[JsonObject] = []
    parsed: dict[str, _Event] = {}
    by_grant: dict[str, set[str]] = {}

    for raw in _rows(events, MAX_ROWS):
        if not isinstance(raw, dict):
            raise GrantRecordError("invalid_shape")
        kind = _text(raw.get("kind"), 64)
        if kind in STOP_KINDS:
            findings.append(_finding("stop_is_not_a_grant_event", "reject"))
            continue
        if kind in RESTORE_KINDS:
            findings.append(_finding("restoration_needs_fresh_grant", "reject"))
            continue
        row = _obj(raw, _EVENT_KEYS)
        _choice(row["kind"], EVENT_KINDS)
        event_id = _principal(row["id"])
        if event_id in parsed:
            raise GrantRecordError("duplicate_entry")
        grant = _sha(row["grant"])
        emergency = _flag(row["emergency"])
        _choice(row["reason_code"], REASON_CODES)
        _text(row["reason_text"], MAX_TEXT)
        cited = [_sha(item) for item in _rows(row["evidence"], 16)]
        decided_by = _principal(row["decided_by"])
        reviewer = _principal(row["reviewer"])
        notice_to = [_text(item, 128) for item in _rows(row["notice_to"], 16)]
        decided_at = _time(row["decided_at"])
        review_due = _time(row["review_due"])
        lesser = _choice(row["lesser_measure_considered"], LESSER_MEASURES)
        if decided_at > moment or review_due <= decided_at:
            raise GrantRecordError("invalid_value")
        parsed[event_id] = _Event(event_id, kind, grant, emergency, decided_by, decided_at, review_due)

        if _text(row["effective"], 64) != "future_only":
            findings.append(_finding("retroactive_effect_not_permitted", "reject", grant, event_id))
        if not is_human_principal(decided_by):
            findings.append(_finding("decided_by_not_human", "reject", grant, event_id))
        if not is_human_principal(reviewer):
            findings.append(_finding("reviewer_not_human", "reject", grant, event_id))
        elif reviewer == decided_by:
            findings.append(_finding("reviewer_not_independent", "flag", grant, event_id))
        if grant not in earlier:
            findings.append(_finding("event_for_unknown_grant", "reject", grant, event_id))
            continue
        by_grant.setdefault(grant, set()).add(kind)
        if earlier[grant].grantee not in notice_to:
            findings.append(_finding("notice_incomplete", "flag", grant, event_id))
        if not cited and not emergency:
            findings.append(_finding("no_evidence_cited", "flag", grant, event_id))
        if kind == "revocation" and not emergency and lesser == "none":
            findings.append(_finding("lesser_measure_not_considered", "flag", grant, event_id))
        if emergency and review_due - decided_at > EMERGENCY_REVIEW_SECONDS:
            findings.append(_finding("emergency_review_window_too_long", "flag", grant, event_id))
        current = later.get(grant)
        reflected = current is not None and (
            (kind == "revocation" and current.status == "revoked")
            or (kind == "suspension" and STATUS_RANK[current.status] >= 1)
            or (kind == "narrowing" and current != earlier[grant])
        )
        if current is not None and not reflected:
            findings.append(_finding("event_not_reflected_in_state", "flag", grant, event_id))

    for grant, old in earlier.items():
        new = later.get(grant)
        kinds = by_grant.get(grant, set())
        if new is None:
            findings.append(_finding("grant_record_removed", "reject", grant))
            continue
        old_rank, new_rank = STATUS_RANK[old.status], STATUS_RANK[new.status]
        if new_rank < old_rank:
            findings.append(_finding("restoration_needs_fresh_grant", "reject", grant))
        if new.grantee != old.grantee or not new.commands <= old.commands:
            findings.append(_finding("widening_is_not_a_grant_event", "reject", grant))
        needed: set[str] = set()
        if new_rank > old_rank:
            needed.add("revocation" if new.status == "revoked" else "suspension")
        if new.commands < old.commands and not kinds & {"narrowing", "revocation"}:
            needed.add("narrowing")
        if not needed <= kinds:
            findings.append(_finding("grant_change_without_event", "reject", grant))

    reviewed: set[str] = set()
    for raw in _rows(reviews, MAX_ROWS):
        row = _obj(raw, frozenset({"event", "held_at", "held_by", "finding"}))
        event_id = _principal(row["event"])
        if event_id not in parsed:
            raise GrantRecordError("review_for_unknown_event")
        event = parsed[event_id]
        held_by = _human(row["held_by"], "reviewer_not_human")
        if not event.decided_at <= _time(row["held_at"]) <= moment:
            raise GrantRecordError("review_record_invalid")
        result = _choice(row["finding"], REVIEW_FINDINGS)
        if result == "emergency_label_not_supported" and not event.emergency:
            raise GrantRecordError("review_record_invalid")
        if held_by == event.decided_by:
            findings.append(_finding("reviewer_not_independent", "flag", event.grant, event_id))
        else:
            reviewed.add(event_id)
        if result == "emergency_label_not_supported":
            findings.append(_finding("emergency_label_not_supported", "flag", event.grant, event_id))
        if result == "undo_recommended":
            findings.append(_finding("undo_recommended_needs_fresh_grant", "flag", event.grant, event_id))

    for event_id, event in parsed.items():
        if event_id not in reviewed and moment >= event.review_due:
            code = "emergency_label_unreviewed" if event.emergency else "review_overdue"
            findings.append(_finding(code, "flag", event.grant, event_id))

    if any(finding["class"] == "reject" for finding in findings):
        outcome = "rejected"
    elif findings:
        outcome = "flagged"
    else:
        outcome = "consistent"
    listed: list[object] = list(findings)
    return {
        "outcome": outcome,
        "findings": listed,
        "new_grants_not_checked": len(set(later) - set(earlier)),
        "automatic_actions": "none",
        "stops": "not_examined_never_gated",
    }


def check_grant_events(
    before: object, after: object, events: object, reviews: object, now: object
) -> JsonObject:
    """Audit a change between two grant-state snapshots against grant events.

    An after-the-fact audit. It never blocks a revocation or a stop, and it
    never resumes or restores anything. Overdue review is reported only.
    """
    try:
        return _check_grant_events(before, after, events, reviews, now)
    except GrantRecordError as error:
        empty: list[object] = []
        return {
            "outcome": "invalid",
            "code": error.code,
            "findings": empty,
            "new_grants_not_checked": 0,
            "automatic_actions": "none",
            "stops": "not_examined_never_gated",
        }


# --- signed narrowing-only grant credential (#355, agentciv-grant-v1) -----

_SIGNED_GRANT_KEYS = frozenset({
    "credential_version",
    "grant_id",
    "parent",
    "grantor",
    "grantee",
    "grantee_key",
    "seat",
    "accountable_human",
    "semantics",
    "scope",
    "caveats",
    "redelegate_depth",
    "revocation",
    "evidence",
    "alg",
    "grantor_key_id",
    "grantor_pubkey_b64",
    "signature_b64",
})


def _hex64(value: object) -> str:
    text = _text(value, 64)
    if len(text) != 64 or any(char not in "0123456789abcdef" for char in text):
        raise GrantRecordError("invalid_hash")
    return text


def _decode_b64_canonical(value: object, maximum: int = 8192) -> bytes:
    text = _text(value, maximum)
    try:
        raw = base64.b64decode(text.encode("ascii"), validate=True)
    except (ValueError, UnicodeEncodeError):
        raise GrantRecordError("invalid_base64") from None
    if base64.b64encode(raw).decode("ascii") != text:
        raise GrantRecordError("non_canonical_base64")
    return raw


def compute_grant_key_id(alg: str, pubkey: bytes) -> str:
    return hashlib.sha256(alg.encode("ascii") + b":" + pubkey).hexdigest()


def build_grant_preimage(
    credential_version: str,
    parent: str | None,
    grantor: str,
    alg: str,
    grantor_key_id: str,
    grantee: str,
    grantee_key_alg: str,
    grantee_key_id: str,
    seat: tuple[str, str, str, str],
    semantics: str,
    redelegate_depth: int,
    revocation_log: str,
    revocation_rid: str,
    evidence: str,
    accountable_human: list[str],
    commands: list[str],
    nbf: int,
    exp: int,
    world: str,
    max_body_bytes: int | None,
    conserved: dict[str, int],
) -> str:
    """Build the canonical `agentciv-grant-v1` ASCII preimage."""
    humans = sorted(accountable_human)
    cmds = sorted(commands)
    lines: list[str] = [
        SIGNED_PREIMAGE_VERSION,
        credential_version,
        "none" if parent is None else parent,
        grantor,
        alg,
        grantor_key_id,
        grantee,
        grantee_key_alg,
        grantee_key_id,
        *seat,
        semantics,
        str(redelegate_depth),
        revocation_log,
        revocation_rid,
        evidence,
        str(len(humans)),
        *humans,
        str(len(cmds)),
        *cmds,
        str(nbf),
        str(exp),
        world,
        "none" if max_body_bytes is None else str(max_body_bytes),
        str(len(conserved)),
        *(f"{name}={conserved[name]}:local" for name in sorted(conserved)),
    ]
    return "\n".join(lines) + "\n"


def signed_grant_id(preimage: str) -> str:
    return "sha256:" + hashlib.sha256(preimage.encode("ascii")).hexdigest()


_SIGNED_PRINCIPAL_RE = re.compile(r"\A[a-z][a-z0-9._-]{0,31}:[A-Za-z0-9._:/-]{1,95}\Z")
_SIGNED_COMMAND_RE = re.compile(r"\A/[A-Za-z0-9._:/-]{1,255}\Z")
_SIGNED_LOG_RE = re.compile(r"\A[A-Za-z0-9._:/-]{1,128}\Z")
_ED25519_P = 2**255 - 19
_ED25519_D = (-121665 * pow(121666, _ED25519_P - 2, _ED25519_P)) % _ED25519_P
_ED25519_SQRT_M1 = pow(2, (_ED25519_P - 1) // 4, _ED25519_P)
_ED25519_L = 2**252 + 27742317777372353535851937790883648493


def _edwards_add(left: tuple[int, int], right: tuple[int, int]) -> tuple[int, int]:
    p = _ED25519_P
    x1, y1 = left
    x2, y2 = right
    t = _ED25519_D * x1 * x2 * y1 * y2 % p
    return (
        (x1 * y2 + x2 * y1) * pow(1 + t, p - 2, p) % p,
        (y1 * y2 + x1 * x2) * pow(1 - t, p - 2, p) % p,
    )


def _ed25519_point_is_strong(raw: bytes) -> bool:
    p = _ED25519_P
    if len(raw) != 32:
        return False
    y = int.from_bytes(raw, "little") & ((1 << 255) - 1)
    sign = raw[31] >> 7
    if y >= p:
        return False
    xx = (y * y - 1) * pow(_ED25519_D * y * y + 1, p - 2, p) % p
    x = pow(xx, (p + 3) // 8, p)
    if (x * x - xx) % p:
        x = x * _ED25519_SQRT_M1 % p
    if (x * x - xx) % p or (x == 0 and sign):
        return False
    if x & 1 != sign:
        x = p - x
    point = (x, y)
    for _ in range(3):
        point = _edwards_add(point, point)
    return point != (0, 1)


def _ed25519_signature_is_strict(pubkey: bytes, signature: bytes) -> bool:
    if len(signature) != 64:
        return False
    if not _ed25519_point_is_strong(pubkey):
        return False
    if not _ed25519_point_is_strong(signature[:32]):
        return False
    scalar_s = int.from_bytes(signature[32:], "little")
    return scalar_s < _ED25519_L


def _signed_principal(value: object) -> str:
    item = _text(value, 128)
    if _SIGNED_PRINCIPAL_RE.match(item) is None:
        raise GrantRecordError("invalid_principal")
    return item


def _signed_human(value: object, code: str, invariant: str | None = None) -> str:
    item = _signed_principal(value)
    if not is_human_principal(item):
        raise GrantRecordError(code, invariant)
    return item


def default_grant_verifiers() -> dict[str, SignatureVerifier]:
    """Load available Ed25519, ML-DSA-65, and RFC 10073 composite verifiers from optional `cryptography`."""
    try:
        from cryptography.exceptions import InvalidSignature, UnsupportedAlgorithm
        from cryptography.hazmat.primitives.asymmetric import ed25519
    except ImportError:
        return {}
    failures = (InvalidSignature, UnsupportedAlgorithm, ValueError, TypeError)

    def check_ed25519(pubkey: bytes, signature: bytes, message: bytes) -> bool:
        if not _ed25519_signature_is_strict(pubkey, signature):
            return False
        try:
            ed25519.Ed25519PublicKey.from_public_bytes(pubkey).verify(signature, message)
        except failures:
            return False
        return True

    verifiers: dict[str, SignatureVerifier] = {"ed25519": check_ed25519}
    try:
        from cryptography.hazmat.primitives.asymmetric import mldsa
    except ImportError:
        return verifiers

    def check_ml_dsa_65(pubkey: bytes, signature: bytes, message: bytes) -> bool:
        try:
            mldsa.MLDSA65PublicKey.from_public_bytes(pubkey).verify(signature, message)
        except failures:
            return False
        return True

    def check_hybrid(pubkey: bytes, signature: bytes, message: bytes) -> bool:
        if len(pubkey) != SIGNED_ALG_SIZES["ed25519+ml-dsa-65"][0]:
            return False
        if len(signature) != SIGNED_ALG_SIZES["ed25519+ml-dsa-65"][1]:
            return False
        ed_pubkey = pubkey[_MLDSA65_PUBKEY_BYTES:]
        ed_sig = signature[_MLDSA65_SIG_BYTES:]
        if not _ed25519_signature_is_strict(ed_pubkey, ed_sig):
            return False
        rep = _COMPOSITE_PREFIX + _COMPOSITE_LABEL + b"\x00" + hashlib.sha512(message).digest()
        try:
            mldsa.MLDSA65PublicKey.from_public_bytes(pubkey[:_MLDSA65_PUBKEY_BYTES]).verify(
                signature[:_MLDSA65_SIG_BYTES], rep, _COMPOSITE_LABEL
            )
            ed25519.Ed25519PublicKey.from_public_bytes(ed_pubkey).verify(ed_sig, rep)
        except failures:
            return False
        return True

    verifiers["ml-dsa-65"] = check_ml_dsa_65
    verifiers["ed25519+ml-dsa-65"] = check_hybrid
    return verifiers


@dataclass(frozen=True)
class _SignedGrant:
    grant_id: str
    parent: str | None
    grantor: str
    grantee: str
    alg: str
    grantor_key_id: str
    grantor_pubkey_b64: str
    grantee_key_alg: str
    grantee_key_id: str
    grantee_pubkey_b64: str
    seat: tuple[str, str, str, str]
    humans: frozenset[str]
    commands: frozenset[str]
    nbf: int
    exp: int
    world: str
    max_body_bytes: int | None
    conserved: dict[str, int]
    redelegate_depth: int
    log: str
    rid: str


def _parse_and_verify_signed_grant(
    value: object,
    verifiers: dict[str, SignatureVerifier],
    index: int,
) -> _SignedGrant:
    try:
        record = _obj(value, _SIGNED_GRANT_KEYS)
        _format(record["credential_version"], SIGNED_CREDENTIAL_VERSION)
        alg = _text(record["alg"], 64)
        if alg not in SIGNED_ALG_SIZES:
            raise GrantRecordError("grant_unknown_algorithm")
        grantor_key_id = _hex64(record["grantor_key_id"])
        grantor_pubkey_b64 = _text(record["grantor_pubkey_b64"], 4096)
        grantor_pubkey = _decode_b64_canonical(grantor_pubkey_b64, 4096)
        if len(grantor_pubkey) != SIGNED_ALG_SIZES[alg][0]:
            raise GrantRecordError("invalid_pubkey_length")
        if compute_grant_key_id(alg, grantor_pubkey) != grantor_key_id:
            raise GrantRecordError("key_id_mismatch")

        gkey = _obj(record["grantee_key"], frozenset({"alg", "key_id", "pubkey_b64"}))
        g_alg = _text(gkey["alg"], 64)
        if g_alg not in SIGNED_ALG_SIZES:
            raise GrantRecordError("grant_unknown_algorithm")
        g_key_id = _hex64(gkey["key_id"])
        g_pubkey_b64 = _text(gkey["pubkey_b64"], 4096)
        g_pubkey = _decode_b64_canonical(g_pubkey_b64, 4096)
        if len(g_pubkey) != SIGNED_ALG_SIZES[g_alg][0]:
            raise GrantRecordError("invalid_pubkey_length")
        if compute_grant_key_id(g_alg, g_pubkey) != g_key_id:
            raise GrantRecordError("key_id_mismatch")

        sig = _decode_b64_canonical(record["signature_b64"], 8192)
        if len(sig) != SIGNED_ALG_SIZES[alg][1]:
            raise GrantRecordError("invalid_signature_length")

        identifier = _sha(record["grant_id"])
        parent = None if record["parent"] is None else _sha(record["parent"])
        grantor = _signed_principal(record["grantor"])
        grantee = _signed_principal(record["grantee"])
        seat = _seat(record["seat"])
        _signed_principal(seat[1])
        _signed_principal(seat[2])
        semantics = _text(record["semantics"], 64)
        if semantics == "impersonation":
            raise GrantRecordError("impersonation_not_permitted")
        if semantics != "delegation":
            raise GrantRecordError("invalid_value")
        humans = _unique([
            _signed_human(raw, "accountable_human_not_human", "I4")
            for raw in _rows(record["accountable_human"], MAX_HUMANS, 1)
        ])
        scope = _obj(record["scope"], frozenset({"commands"}))
        commands = _unique([_text(raw) for raw in _rows(scope["commands"], MAX_COMMANDS, 1)])
        if any(_SIGNED_COMMAND_RE.match(cmd) is None for cmd in commands):
            raise GrantRecordError("invalid_value")

        caveats = _obj(record["caveats"], frozenset({"pure", "conserved"}))
        if not isinstance(caveats["pure"], dict) or not isinstance(caveats["conserved"], dict):
            raise GrantRecordError("invalid_shape")
        if set(caveats["pure"]) & CONSERVED_CAVEATS:
            raise GrantRecordError("conserved_caveat_declared_pure", "I6")
        if not set(caveats["pure"]) <= PURE_CAVEATS or not set(caveats["conserved"]) <= CONSERVED_CAVEATS:
            raise GrantRecordError("unknown_caveat")
        pure = _obj(caveats["pure"], frozenset({"nbf", "exp", "world"}), frozenset({"max_body_bytes"}))
        nbf = _time(pure["nbf"])
        exp = _time(pure["exp"])
        if nbf >= exp:
            raise GrantRecordError("invalid_window")
        world = _signed_principal(pure["world"])
        max_body = _whole(pure["max_body_bytes"], 1, MAX_COUNT) if "max_body_bytes" in pure else None
        conserved: dict[str, int] = {}
        for name, raw in _obj(caveats["conserved"], frozenset(), CONSERVED_CAVEATS).items():
            allowance = _obj(raw, frozenset({"max", "ledger"}))
            if _text(allowance["ledger"], 64) != "local":
                raise GrantRecordError("conserved_ledger_not_local", "I6")
            conserved[name] = _whole(allowance["max"], 0, MAX_COUNT)

        depth = _whole(record["redelegate_depth"], 0, MAX_CHAIN)
        revocation = _obj(record["revocation"], frozenset({"log", "rid"}))
        log = _text(revocation["log"], 128)
        if _SIGNED_LOG_RE.match(log) is None:
            raise GrantRecordError("invalid_value")
        rid = _sha(revocation["rid"])
        evidence = _sha(record["evidence"])

        preimage = build_grant_preimage(
            SIGNED_CREDENTIAL_VERSION,
            parent,
            grantor,
            alg,
            grantor_key_id,
            grantee,
            g_alg,
            g_key_id,
            seat,
            semantics,
            depth,
            log,
            rid,
            evidence,
            humans,
            commands,
            nbf,
            exp,
            world,
            max_body,
            conserved,
        )
        if signed_grant_id(preimage) != identifier:
            raise GrantRecordError("grant_id_mismatch")
        if grantor == grantee or grantor_key_id == g_key_id:
            raise GrantRecordError("self_issued", "I5")
        if seat[2] != grantee:
            raise GrantRecordError("seat_grantee_mismatch")
        if seat[1] != world:
            raise GrantRecordError("world_caveat_mismatch")

        check_sig = verifiers.get(alg)
        if check_sig is None:
            raise GrantRecordError("unsupported_algorithm")
        if not check_sig(grantor_pubkey, sig, preimage.encode("ascii")):
            raise GrantRecordError("cryptographic_verification_failed")
        return _SignedGrant(
            identifier, parent, grantor, grantee, alg, grantor_key_id, grantor_pubkey_b64,
            g_alg, g_key_id, g_pubkey_b64, seat, frozenset(humans), frozenset(commands),
            nbf, exp, world, max_body, conserved, depth, log, rid,
        )
    except GrantRecordError as error:
        raise GrantRecordError(error.code, error.invariant, index) from None


def _parse_signed_ledger(value: object) -> _Ledger:
    record = _obj(value, frozenset({"format", "operator_key_ids", "reservations", "used"}))
    _format(record["format"], SIGNED_LEDGER_VERSION)
    try:
        keys = _unique([_hex64(raw) for raw in _rows(record["operator_key_ids"], 16, 1)])
    except GrantRecordError:
        raise GrantRecordError("ledger_invalid") from None
    reservations: dict[tuple[str, str], tuple[str, int]] = {}
    for raw in _rows(record["reservations"], MAX_ROWS):
        row = _obj(raw, frozenset({"parent", "child", "caveat", "amount"}))
        parent_id, child_id = _sha(row["parent"]), _sha(row["child"])
        if parent_id == child_id:
            raise GrantRecordError("ledger_invalid")
        slot = (child_id, _choice(row["caveat"], CONSERVED_CAVEATS))
        if slot in reservations:
            raise GrantRecordError("ledger_invalid")
        reservations[slot] = (parent_id, _whole(row["amount"], 0, MAX_COUNT))
    used: dict[tuple[str, str], int] = {}
    for raw in _rows(record["used"], MAX_ROWS):
        row = _obj(raw, frozenset({"grant", "caveat", "amount"}))
        slot = (_sha(row["grant"]), _choice(row["caveat"], CONSERVED_CAVEATS))
        if slot in used:
            raise GrantRecordError("ledger_invalid")
        used[slot] = _whole(row["amount"], 0, MAX_COUNT)
    return _Ledger(frozenset(keys), reservations, used)


def _parse_signed_revocations(value: object) -> tuple[str, dict[str, tuple[int, str]]]:
    record = _obj(value, frozenset({"format", "log", "entries"}))
    _format(record["format"], SIGNED_REVOCATIONS_VERSION)
    entries: dict[str, tuple[int, str]] = {}
    for raw in _rows(record["entries"], MAX_ROWS):
        row = _obj(raw, frozenset({"rid", "revoked_at", "reason_code"}))
        rid = _sha(row["rid"])
        if rid in entries:
            raise GrantRecordError("revocation_log_invalid")
        entries[rid] = (_time(row["revoked_at"]), _choice(row["reason_code"], REASON_CODES))
    return _text(record["log"], 128), entries


def _check_signed_link(parent: _SignedGrant, child: _SignedGrant, ledger: _Ledger, index: int) -> None:
    if child.parent != parent.grant_id:
        raise GrantRecordError("chain_broken", None, index)
    if child.grantor != parent.grantee:
        raise GrantRecordError("grantor_is_not_parent_holder", "I5", index)
    if (
        child.alg != parent.grantee_key_alg
        or child.grantor_key_id != parent.grantee_key_id
        or child.grantor_pubkey_b64 != parent.grantee_pubkey_b64
    ):
        raise GrantRecordError("grantor_key_mismatch", "I5", index)
    if child.redelegate_depth >= parent.redelegate_depth:
        raise GrantRecordError("redelegation_depth_exceeded", None, index)
    if not child.commands <= parent.commands:
        raise GrantRecordError("scope_widened", "I1", index)
    if child.nbf < parent.nbf or child.exp > parent.exp:
        raise GrantRecordError("time_window_widened", "I2", index)
    if child.world != parent.world:
        raise GrantRecordError("pure_caveat_changed", "I3", index)
    if parent.max_body_bytes is not None:
        if child.max_body_bytes is None:
            raise GrantRecordError("pure_caveat_dropped", "I3", index)
        if child.max_body_bytes > parent.max_body_bytes:
            raise GrantRecordError("pure_caveat_loosened", "I3", index)
    if not parent.humans <= child.humans:
        raise GrantRecordError("accountable_human_dropped", "I4", index)
    if (child.seat[0], child.seat[1], child.seat[3]) != (parent.seat[0], parent.seat[1], parent.seat[3]):
        raise GrantRecordError("seat_outside_parent", None, index)
    for name in parent.conserved:
        if name not in child.conserved:
            raise GrantRecordError("conserved_caveat_dropped", "I6", index)
        reservation = ledger.reservations.get((child.grant_id, name))
        if reservation is None or reservation[0] != parent.grant_id:
            raise GrantRecordError("conserved_reservation_missing", "I6", index)
        if reservation[1] != child.conserved[name]:
            raise GrantRecordError("conserved_reservation_mismatch", "I6", index)


def _signed_remaining(grant: _SignedGrant, ledger: _Ledger, index: int) -> dict[str, int]:
    remaining: dict[str, int] = {}
    for name, allowance in grant.conserved.items():
        drawn = ledger.used.get((grant.grant_id, name), 0)
        for (_, caveat), (parent, amount) in ledger.reservations.items():
            if caveat == name and parent == grant.grant_id:
                drawn += amount
        if drawn > allowance:
            raise GrantRecordError("conserved_allowance_exceeded", "I6", index)
        remaining[name] = allowance - drawn
    return remaining


def _refused_signed_chain(error: GrantRecordError) -> JsonObject:
    return {
        "outcome": "refused",
        "code": error.code,
        "invariant": error.invariant,
        "index": error.index,
        "authority": "none_created",
        "outside_systems": "not_granted",
    }


def _verify_signed_chain(
    chain: object,
    ledger: object,
    revocations: object,
    now: object,
    verifiers: dict[str, SignatureVerifier],
) -> JsonObject:
    _bounded(chain, ledger, revocations, now, max_text=8192)
    moment = _time(now)
    presented = _obj(chain, frozenset({"format", "grants", "dispatch"}))
    _format(presented["format"], SIGNED_CHAIN_VERSION)
    if not isinstance(presented["grants"], list):
        raise GrantRecordError("invalid_shape")
    if not presented["grants"]:
        raise GrantRecordError("chain_empty")
    if len(presented["grants"]) > MAX_CHAIN:
        raise GrantRecordError("chain_too_long")
    dispatch = _obj(presented["dispatch"], frozenset({"seat", "continuity"}))
    dispatch_seat = _seat(dispatch["seat"])
    continuity = _choice(dispatch["continuity"], CONTINUITY)
    grants = [
        _parse_and_verify_signed_grant(raw, verifiers, index)
        for index, raw in enumerate(presented["grants"])
    ]
    host = _parse_signed_ledger(ledger)
    log, entries = _parse_signed_revocations(revocations)

    root, leaf = grants[0], grants[-1]
    if root.parent is not None:
        raise GrantRecordError("root_has_parent", None, 0)
    if root.grantor_key_id not in host.operator_keys:
        raise GrantRecordError("root_grantor_not_operator_key", "I5", 0)
    for index in range(1, len(grants)):
        _check_signed_link(grants[index - 1], grants[index], host, index)
    remaining: dict[str, int] = {}
    for index, grant in enumerate(grants):
        remaining = _signed_remaining(grant, host, index)

    if dispatch_seat != leaf.seat:
        raise GrantRecordError("seat_mismatch")
    if continuity != "original":
        raise GrantRecordError("continuity_not_original")
    for index, grant in enumerate(grants):
        if grant.log != log:
            raise GrantRecordError("revocation_log_unavailable", None, index)
        entry = entries.get(grant.rid)
        if entry is not None and entry[0] <= moment:
            error = GrantRecordError("grant_revoked" if grant is leaf else "ancestor_revoked", None, index)
            raise _Revoked(error, entry[1])
    for index, grant in enumerate(grants):
        if moment < grant.nbf:
            raise GrantRecordError("not_yet_valid", None, index)
        if moment >= grant.exp:
            raise GrantRecordError("expired", None, index)

    commands: list[object] = list(sorted(leaf.commands))
    humans: list[object] = list(sorted(leaf.humans))
    added_humans: list[object] = list(sorted(leaf.humans - root.humans))
    seat: list[object] = list(leaf.seat)
    left: JsonObject = dict(sorted(remaining.items()))
    return {
        "outcome": "accepted",
        "code": "ok",
        "leaf": leaf.grant_id,
        "links": len(grants),
        "grantee": leaf.grantee,
        "grantee_key_id": leaf.grantee_key_id,
        "seat": seat,
        "commands": commands,
        "window": {"nbf": leaf.nbf, "exp": leaf.exp},
        "accountable_human": humans,
        "added_unverified_humans": added_humans,
        "remaining": left,
        "reservation": "not_made_by_this_check",
        "signatures": "cryptographically_verified",
        "authority": "none_created",
        "outside_systems": "not_granted",
    }


def verify_signed_chain(
    chain: object,
    ledger: object,
    revocations: object,
    now: object,
    verifiers: dict[str, SignatureVerifier] | None = None,
) -> JsonObject:
    """Cryptographically verify a root-first `agentciv-grant-credential/0.1-draft` chain.

    Checks `agentciv-grant-v1` signatures, grantor-to-grantee key chaining, invariants I1 to I6,
    local conserved-caveat reservations, host-supplied seat continuity, and forward-only
    revocation. Uses `default_grant_verifiers()` when `verifiers` is omitted.
    """
    active = default_grant_verifiers() if verifiers is None else verifiers
    try:
        return _verify_signed_chain(chain, ledger, revocations, now, active)
    except _Revoked as revoked:
        result = _refused_signed_chain(revoked.error)
        result["effective"] = "future_only"
        result["in_flight"] = "not_cancelled"
        result["reason_code"] = revoked.reason_code
        return result
    except GrantRecordError as error:
        return _refused_signed_chain(error)
