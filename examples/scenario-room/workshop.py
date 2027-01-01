"""Unadvertised #835 pure fictional reducer fixture; no auth/store/IO authority.

Reference only. Host must authenticate joined room member, check consent and
bind world/room/scene/pack before calling. The host alone commits state and
receipt in one transaction; this module performs no durable write or replay.
"""

from __future__ import annotations

import hashlib
import json
import re
from typing import Any

VERSION = "agentciv-scenario-workshop/0.1-draft"
MAX_REVISION = 9007199254740991
MAX_REQUEST_BYTES = 1024
MAX_STATE_BYTES = 4096
_ROLES = frozenset({"self", "explorer", "recorder"})
_ACTIONS = frozenset({"inspect", "fit_spare", "test"})
_STAGE = ("unknown", "inspected", "ready", "flow-restored")
_ID = re.compile(r"[A-Za-z0-9_-]{1,64}\Z")
_SCENE = re.compile(r"scene:[a-f0-9]{16,32}\Z")
_PACK = {
    "version": VERSION,
    "mode": "fictional",
    "reducer": "abstract-workshop-v1",
    "title": "Invented Workshop",
    "premise": "A fictional bench has an interrupted-flow icon and one spare token.",
    "roles": ["self", "explorer", "recorder"],
    "actions": ["inspect", "fit_spare", "test"],
    "rules": [
        "inspect reveals a fictional observation",
        "fit_spare consumes one token",
        "test follows fit_spare and changes the fictional outcome",
    ],
    "authority": "none",
    "retention": "host-policy-disclosed-separately",
}


class SceneRefusal(ValueError):
    """Fixed refusal code, never arbitrary untrusted input."""

    def __init__(self, code: str):
        super().__init__(code)
        self.code = code


def _canonical(obj: Any) -> bytes:
    return json.dumps(
        obj, ensure_ascii=True, sort_keys=True, separators=(",", ":"), allow_nan=False
    ).encode("ascii")


PACK_BYTES = _canonical(_PACK)
PACK_SHA256 = hashlib.sha256(PACK_BYTES).hexdigest()


def pack() -> dict[str, Any]:
    """Return a fresh copy; callers cannot mutate authoritative pack bytes."""
    return json.loads(PACK_BYTES)


def _pairs(rows: list[tuple[str, Any]]) -> dict[str, Any]:
    result: dict[str, Any] = {}
    for key, value in rows:
        if key in result:
            raise SceneRefusal("invalid_json")
        result[key] = value
    return result


def _reject_constant(_: str) -> None:
    raise SceneRefusal("invalid_json")


def _parse(raw: bytes, limit: int) -> dict[str, Any]:
    if type(raw) is not bytes or not 0 < len(raw) <= limit:
        raise SceneRefusal("invalid_size")
    try:
        value = json.loads(
            raw.decode("utf-8"),
            object_pairs_hook=_pairs,
            parse_constant=_reject_constant,
        )
    except (UnicodeError, ValueError, RecursionError, OverflowError):
        raise SceneRefusal("invalid_json") from None
    if type(value) is not dict:
        raise SceneRefusal("invalid_shape")
    return value


def _exact_keys(obj: dict[str, Any], keys: set[str]) -> None:
    if set(obj) != keys:
        raise SceneRefusal("invalid_shape")


def _rev(value: Any) -> bool:
    return type(value) is int and 1 <= value <= MAX_REVISION


def _scene_id(value: Any) -> bool:
    return type(value) is str and _SCENE.fullmatch(value) is not None


def initial_state(scene_id: str) -> bytes:
    if not _scene_id(scene_id):
        raise SceneRefusal("invalid_scene")
    return _canonical(
        {
            "version": VERSION,
            "scene_id": scene_id,
            "pack_sha256": PACK_SHA256,
            "revision": 1,
            "stage": "unknown",
            "inspected": False,
            "spare_available": True,
            "attempts": 0,
        }
    )


def _state(raw: bytes) -> dict[str, Any]:
    s = _parse(raw, MAX_STATE_BYTES)
    _exact_keys(
        s,
        {
            "version",
            "scene_id",
            "pack_sha256",
            "revision",
            "stage",
            "inspected",
            "spare_available",
            "attempts",
        },
    )
    if (
        s["version"] != VERSION
        or not _scene_id(s["scene_id"])
        or s["pack_sha256"] != PACK_SHA256
        or not _rev(s["revision"])
        or type(s["stage"]) is not str
        or s["stage"] not in _STAGE
        or type(s["inspected"]) is not bool
        or type(s["spare_available"]) is not bool
        or type(s["attempts"]) is not int
    ):
        raise SceneRefusal("invalid_state")
    # Exact reachable state invariant for this finite, no-reset first slice.
    index = _STAGE.index(s["stage"])
    if (s["revision"], s["inspected"], s["spare_available"], s["attempts"]) != (
        index + 1,
        index >= 1,
        index < 2,
        int(index == 3),
    ):
        raise SceneRefusal("invalid_state")
    if raw != _canonical(s):
        raise SceneRefusal("invalid_state")
    return s


def _request(raw: bytes) -> dict[str, Any]:
    q = _parse(raw, MAX_REQUEST_BYTES)
    _exact_keys(
        q,
        {
            "version",
            "op_id",
            "scene_id",
            "pack_sha256",
            "expected_scene_revision",
            "action",
        },
    )
    if (
        q["version"] != VERSION
        or not _scene_id(q["scene_id"])
        or type(q["op_id"]) is not str
        or _ID.fullmatch(q["op_id"]) is None
        or not _rev(q["expected_scene_revision"])
        or type(q["pack_sha256"]) is not str
        or type(q["action"]) is not str
    ):
        raise SceneRefusal("invalid_request")
    if q["pack_sha256"] != PACK_SHA256:
        raise SceneRefusal("pack_mismatch")
    if q["action"] not in _ACTIONS:
        raise SceneRefusal("unknown_action")
    return q


def observe(state_bytes: bytes, *, opted_role: str | None) -> dict[str, Any]:
    """Pure view, not authentication. Quiet observer never mutates state."""
    s = _state(state_bytes)
    if opted_role is not None and (
        type(opted_role) is not str or opted_role not in _ROLES
    ):
        raise SceneRefusal("invalid_role")
    choices: list[str] = []
    if opted_role is not None:
        choices = {
            "unknown": ["inspect"],
            "inspected": ["fit_spare"],
            "ready": ["test"],
            "flow-restored": [],
        }[s["stage"]]
    return {
        "mode": "fictional",
        "state": s,
        "allowed_actions": choices,
        "own_opted_role": opted_role,
        "outside_systems": "not_granted",
        "receipt_status": "no_mutation",
    }


def transition(
    state_bytes: bytes, request_bytes: bytes, *, opted_role: str | None
) -> tuple[bytes, dict[str, Any]]:
    """Produce state + receipt intent only. Host must authorize and commit atomically.

    opted_role is TRUSTED host-side consent, never a field in the submitted JSON.
    No retry cache is implemented; the host must check current auth then exact
    byte identity of prior receipts before invoking this reducer.
    """
    q = _request(request_bytes)
    view = observe(state_bytes, opted_role=opted_role)
    s = view["state"]
    if q["scene_id"] != s["scene_id"]:
        raise SceneRefusal("scene_mismatch")
    if opted_role is None:
        raise SceneRefusal("consent_required")
    if q["expected_scene_revision"] != s["revision"]:
        raise SceneRefusal("revision_conflict")
    if q["action"] not in view["allowed_actions"]:
        raise SceneRefusal("action_unavailable")
    if s["revision"] >= MAX_REVISION:
        raise SceneRefusal("revision_exhausted")
    nxt = dict(s)
    nxt["revision"] += 1
    if q["action"] == "inspect":
        nxt.update(stage="inspected", inspected=True)
        observation = "Fictional gauge icon displays interrupted flow."
    elif q["action"] == "fit_spare":
        nxt.update(stage="ready", spare_available=False)
        observation = "Fictional spare token fitted."
    else:  # exact enum and stage already checked
        nxt.update(stage="flow-restored", attempts=1)
        observation = "Fictional test icon displays restored flow."
    after = _canonical(nxt)
    _state(after)
    delta = {k: {"before": s[k], "after": nxt[k]} for k in nxt if s[k] != nxt[k]}
    receipt = {
        "version": VERSION,
        "mode": "fictional",
        "status": "uncommitted_intent",
        "op_id": q["op_id"],
        "request_sha256": hashlib.sha256(request_bytes).hexdigest(),
        "scene_id": s["scene_id"],
        "pack_sha256": PACK_SHA256,
        "previous_revision": s["revision"],
        "proposed_revision": nxt["revision"],
        "previous_state_sha256": hashlib.sha256(state_bytes).hexdigest(),
        "proposed_state_sha256": hashlib.sha256(after).hexdigest(),
        "action": q["action"],
        "diff": delta,
        "observation": observation,
        "outside_systems": "not_granted",
    }
    return after, receipt
