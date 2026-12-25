"""Offline headless Night Station and Workshop spatial room equivalent (#492).

Pure-stdlib Python 3.11+ companion matching ``tools/agentciv-room``:
- two authored visual themes over identical station/worktable/exit geometry
- three scope tiers (civic_fabric, common_workshop, personal_draft)
- preview vs idempotent atomic apply with SHA-256 request receipts
- optimistic scene/revision conflict checks and collision-checked non-destructive undo
- bounded delta log with gap detection (`resnapshot_required`)
- public vs private export scopes and Decision Gate 1 thread-vs-room comparison
"""

from __future__ import annotations

import copy
from dataclasses import dataclass
import hashlib
import json
import math
import os
from pathlib import Path
import sys
from typing import Any

ROOM_FORMAT = "agentciv-spatial-room/0.1-draft"
DEFAULT_MAX_RETAINED_DELTAS = 64
MAX_OBJECTS = 128

ROOM_MIN = (0.0, 0.0, 0.0)
ROOM_MAX = (20.0, 20.0, 6.0)
EXIT_CLEARANCE_X = (0.0, 3.0)
EXIT_CLEARANCE_Y = (0.0, 3.0)
PROP_SIZE_MIN = 0.1
PROP_SIZE_MAX = 2.0

VALID_THEMES = {
    "rain-lit-station": {
        "theme": "rain-lit-station",
        "summary": "Rain-lit night concourse with warm platform lanterns and a readable departures board.",
        "lighting": "cool_rain_indigo_with_warm_sodium_pools",
        "contrast_note": "high_contrast_signage_and_clear_exit_silhouette",
    },
    "quiet-observatory": {
        "theme": "quiet-observatory",
        "summary": "Concrete and warm-light observatory annex with quiet reading bench and worktable.",
        "lighting": "warm_amber_desk_lamps_on_matte_concrete",
        "contrast_note": "low_glare_warm_stone_with_clear_exit_silhouette",
    },
}

VALID_PRIMITIVES = {"box", "lantern", "plinth", "frame", "sign", "bench", "table", "archway"}
VALID_EXPORT_SCOPES = {"room_only", "public_cleared"}
URL_SCHEMES = ("http://", "https://", "ftp://", "data:", "file://")
DISALLOWED_CONTROL_CHARS = {0x061C, 0xFEFF}


@dataclass(frozen=True)
class RoomError(Exception):
    """Typed refusal matching the Rust ``agentciv-room`` error contract."""

    code: str
    detail: dict[str, Any]

    def to_dict(self) -> dict[str, Any]:
        return {"code": self.code, **self.detail}


def validate_identifier(raw: str, field: str) -> None:
    """Validate identifier as bounded safe printable ASCII."""
    if not isinstance(raw, str) or not raw or len(raw) > 96 or raw in (".", ".."):
        raise RoomError("invalid_identifier", {"detail": f"invalid {field}"})
    allowed = set("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_:.@")
    if not all(ch in allowed for ch in raw):
        raise RoomError("invalid_identifier", {"detail": f"invalid {field}"})


def _is_disallowed_text_char(ch: str) -> bool:
    code = ord(ch)
    if code < 32 or code == 127 or (0x80 <= code <= 0x9F):
        return True
    if code in DISALLOWED_CONTROL_CHARS:
        return True
    if 0x200B <= code <= 0x200F or 0x2028 <= code <= 0x202E or 0x2060 <= code <= 0x206F:
        return True
    return False


def validate_safe_label(field: str, raw: str) -> None:
    """Reject external URLs, empty text, control sequences, or bidi overrides."""
    if not isinstance(raw, str) or not raw.strip() or len(raw.encode("utf-8")) > 120:
        raise RoomError("unsafe_text_refused", {"field": field})
    lower = raw.lower()
    if any(scheme in lower for scheme in URL_SCHEMES):
        raise RoomError("external_url_refused", {"field": field})
    if any(_is_disallowed_text_char(ch) for ch in raw):
        raise RoomError("unsafe_text_refused", {"field": field})


def validate_tint(value: str) -> None:
    """Require strict #RRGGBB hex string."""
    if (
        not isinstance(value, str)
        or len(value) != 7
        or not value.startswith("#")
        or not all(ch in "0123456789abcdefABCDEF" for ch in value[1:])
    ):
        raise RoomError("invalid_tint", {"value": value})


def validate_geometry(position: list[float], size: list[float]) -> None:
    """Verify room bounds, prop size limits, and unobstructed main exit clearance."""
    if len(position) != 3 or len(size) != 3:
        raise RoomError("out_of_bounds_refused", {"detail": "expected 3D coordinates and size"})
    for idx, (pos, dim) in enumerate(zip(position, size, strict=True)):
        if (
            not isinstance(pos, (int, float))
            or isinstance(pos, bool)
            or not isinstance(dim, (int, float))
            or isinstance(dim, bool)
            or not math.isfinite(float(pos))
            or not math.isfinite(float(dim))
            or not (PROP_SIZE_MIN <= float(dim) <= PROP_SIZE_MAX)
        ):
            raise RoomError(
                "out_of_bounds_refused",
                {"detail": f"axis {idx} has non-finite or out-of-range size"},
            )
        half = float(dim) * 0.5
        if float(pos) - half < ROOM_MIN[idx] or float(pos) + half > ROOM_MAX[idx]:
            raise RoomError(
                "out_of_bounds_refused",
                {"detail": f"axis {idx} extends outside room bounds"},
            )
    overlap_x = (float(position[0]) - float(size[0]) * 0.5) < EXIT_CLEARANCE_X[1] and (
        float(position[0]) + float(size[0]) * 0.5
    ) > EXIT_CLEARANCE_X[0]
    overlap_y = (float(position[1]) - float(size[1]) * 0.5) < EXIT_CLEARANCE_Y[1] and (
        float(position[1]) + float(size[1]) * 0.5
    ) > EXIT_CLEARANCE_Y[0]
    if overlap_x and overlap_y:
        raise RoomError("exit_blocked_refused", {"exit_id": "exit:concourse-gate"})


def _default_civic_landmarks() -> dict[str, dict[str, Any]]:
    items: list[dict[str, Any]] = [
        {
            "id": "exit:concourse-gate",
            "label": "Concourse Main Exit Gate",
            "scope": "civic_fabric",
            "primitive": "archway",
            "position": [1.5, 1.5, 0.0],
            "size": [2.0, 2.0, 3.0],
            "tint": "#3B82F6",
            "author": "civic:steward",
            "revision": 1,
            "copy_permitted": False,
            "export_scope": "room_only",
            "audience": [],
            "affordances": ["inspect", "leave_immediately"],
            "history": [
                {
                    "revision": 1,
                    "op_id": "civic-init-1",
                    "actor": "civic:steward",
                    "action": "authored_landmark",
                    "derived_from": None,
                }
            ],
        },
        {
            "id": "landmark:departures-board",
            "label": "Departures and Rules Board",
            "scope": "civic_fabric",
            "primitive": "sign",
            "position": [6.0, 1.5, 1.5],
            "size": [2.0, 0.4, 2.0],
            "tint": "#F59E0B",
            "author": "civic:steward",
            "revision": 1,
            "copy_permitted": False,
            "export_scope": "room_only",
            "audience": [],
            "affordances": ["inspect", "read_notices"],
            "history": [
                {
                    "revision": 1,
                    "op_id": "civic-init-2",
                    "actor": "civic:steward",
                    "action": "authored_landmark",
                    "derived_from": None,
                }
            ],
        },
        {
            "id": "landmark:quiet-seat",
            "label": "Quiet Concourse Bench",
            "scope": "civic_fabric",
            "primitive": "bench",
            "position": [15.0, 3.0, 0.0],
            "size": [2.0, 0.8, 0.6],
            "tint": "#64748B",
            "author": "civic:steward",
            "revision": 1,
            "copy_permitted": False,
            "export_scope": "room_only",
            "audience": [],
            "affordances": ["inspect", "rest_quietly"],
            "history": [
                {
                    "revision": 1,
                    "op_id": "civic-init-3",
                    "actor": "civic:steward",
                    "action": "authored_landmark",
                    "derived_from": None,
                }
            ],
        },
        {
            "id": "surface:worktable",
            "label": "Common Workshop Build Table",
            "scope": "civic_fabric",
            "primitive": "table",
            "position": [10.0, 10.0, 0.0],
            "size": [2.0, 2.0, 0.8],
            "tint": "#A16207",
            "author": "civic:steward",
            "revision": 1,
            "copy_permitted": False,
            "export_scope": "room_only",
            "audience": [],
            "affordances": ["inspect", "place_prop"],
            "history": [
                {
                    "revision": 1,
                    "op_id": "civic-init-4",
                    "actor": "civic:steward",
                    "action": "authored_landmark",
                    "derived_from": None,
                }
            ],
        },
    ]
    return {item["id"]: item for item in items}


def _can_access_draft(obj: dict[str, Any], principal: str) -> bool:
    return obj["author"] == principal or principal in obj.get("audience", [])


def _delta_visible_to(delta: dict[str, Any], principal: str) -> bool:
    return (
        delta["scope"] != "personal_draft"
        or delta["actor"] == principal
        or principal in delta.get("audience", [])
    )


def _request_hash(req: dict[str, Any]) -> str:
    canonical = json.dumps(req, sort_keys=True, separators=(",", ":")).encode("utf-8")
    return hashlib.sha256(canonical).hexdigest()


class RoomState:
    """Headless authoritative spatial room state matching ``agentciv-room``."""

    def __init__(self, theme: str = "rain-lit-station") -> None:
        if theme not in VALID_THEMES:
            raise RoomError("invalid_identifier", {"detail": f"unknown theme: {theme}"})
        self.format = ROOM_FORMAT
        self.theme = theme
        self.scene_version = 1
        self.max_retained_deltas = DEFAULT_MAX_RETAINED_DELTAS
        self.objects: dict[str, dict[str, Any]] = _default_civic_landmarks()
        self.receipts: dict[str, dict[str, Any]] = {}
        self.deltas: list[dict[str, Any]] = []

    def with_max_retained_deltas(self, limit: int) -> None:
        """Adjust delta history capacity and trim older retained deltas if needed."""
        self.max_retained_deltas = max(1, limit)
        self._trim_deltas()

    def _trim_deltas(self) -> None:
        if len(self.deltas) > self.max_retained_deltas:
            excess = len(self.deltas) - self.max_retained_deltas
            del self.deltas[0:excess]

    def to_dict(self) -> dict[str, Any]:
        return {
            "format": self.format,
            "theme": self.theme,
            "scene_version": self.scene_version,
            "max_retained_deltas": self.max_retained_deltas,
            "objects": self.objects,
            "receipts": self.receipts,
            "deltas": self.deltas,
        }

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> RoomState:
        if data.get("format") != ROOM_FORMAT:
            raise RoomError("io_error", {"detail": f"unexpected room format: {data.get('format')}"})
        state = cls(str(data["theme"]))
        state.scene_version = int(data["scene_version"])
        state.max_retained_deltas = int(data.get("max_retained_deltas", DEFAULT_MAX_RETAINED_DELTAS))
        state.objects = copy.deepcopy(data["objects"])
        state.receipts = copy.deepcopy(data["receipts"])
        state.deltas = copy.deepcopy(data["deltas"])
        return state

    def _ensure_new_slot(self, object_id: str) -> None:
        validate_identifier(object_id, "object_id")
        if object_id in self.objects:
            raise RoomError("object_already_exists", {"object_id": object_id})
        if len(self.objects) >= MAX_OBJECTS:
            raise RoomError("room_capacity_exceeded", {})

    def _require_mutable(
        self, object_id: str, principal: str, expected_rev: int
    ) -> dict[str, Any]:
        validate_identifier(object_id, "object_id")
        existing = self.objects.get(object_id)
        if existing is None:
            raise RoomError("object_not_found", {"object_id": object_id})
        if existing["scope"] == "civic_fabric":
            raise RoomError("civic_fabric_immutable", {"object_id": object_id})
        if existing["scope"] == "personal_draft" and not _can_access_draft(existing, principal):
            raise RoomError("draft_audience_forbidden", {"object_id": object_id})
        if int(existing["revision"]) != expected_rev:
            raise RoomError(
                "revision_conflict",
                {"object_id": object_id, "expected": expected_rev, "actual": existing["revision"]},
            )
        return copy.deepcopy(existing)

    def _plan_transition(self, req: dict[str, Any]) -> dict[str, Any]:
        op_id = str(req["op_id"])
        principal = str(req["principal"])
        op = req["operation"]
        kind = op["kind"]

        if kind == "place_prop":
            obj_id = str(op["id"])
            self._ensure_new_slot(obj_id)
            validate_safe_label("label", str(op["label"]))
            if op["primitive"] not in VALID_PRIMITIVES:
                raise RoomError("invalid_identifier", {"detail": "invalid primitive"})
            if op["export_scope"] not in VALID_EXPORT_SCOPES:
                raise RoomError("invalid_identifier", {"detail": "invalid export_scope"})
            validate_tint(str(op["tint"]))
            pos = [float(x) for x in op["position"]]
            size = [float(x) for x in op["size"]]
            validate_geometry(pos, size)
            after = {
                "id": obj_id,
                "label": str(op["label"]),
                "scope": "common_workshop",
                "primitive": op["primitive"],
                "position": pos,
                "size": size,
                "tint": str(op["tint"]),
                "author": principal,
                "revision": 1,
                "copy_permitted": bool(op["copy_permitted"]),
                "export_scope": op["export_scope"],
                "audience": [],
                "affordances": ["move", "tint", "inspect"],
                "history": [
                    {
                        "revision": 1,
                        "op_id": op_id,
                        "actor": principal,
                        "action": "place_prop",
                        "derived_from": None,
                    }
                ],
            }
            return {
                "action": "place_prop",
                "target_id": obj_id,
                "before": None,
                "after": after,
                "delta_scope": "common_workshop",
                "delta_audience": [],
                "mark_reverted": None,
            }

        if kind == "move_prop":
            obj_id = str(op["id"])
            existing = self._require_mutable(obj_id, principal, int(op["expected_object_revision"]))
            pos = [float(x) for x in op["position"]]
            validate_geometry(pos, existing["size"])
            next_rev = int(existing["revision"]) + 1
            updated = copy.deepcopy(existing)
            updated["position"] = pos
            updated["author"] = principal
            updated["revision"] = next_rev
            updated["history"].append(
                {
                    "revision": next_rev,
                    "op_id": op_id,
                    "actor": principal,
                    "action": "move_prop",
                    "derived_from": None,
                }
            )
            return {
                "action": "move_prop",
                "target_id": obj_id,
                "before": existing,
                "after": updated,
                "delta_scope": updated["scope"],
                "delta_audience": list(updated["audience"]),
                "mark_reverted": None,
            }

        if kind == "tint_prop":
            obj_id = str(op["id"])
            existing = self._require_mutable(obj_id, principal, int(op["expected_object_revision"]))
            tint = str(op["tint"])
            validate_tint(tint)
            next_rev = int(existing["revision"]) + 1
            updated = copy.deepcopy(existing)
            updated["tint"] = tint
            updated["author"] = principal
            updated["revision"] = next_rev
            updated["history"].append(
                {
                    "revision": next_rev,
                    "op_id": op_id,
                    "actor": principal,
                    "action": "tint_prop",
                    "derived_from": None,
                }
            )
            return {
                "action": "tint_prop",
                "target_id": obj_id,
                "before": existing,
                "after": updated,
                "delta_scope": updated["scope"],
                "delta_audience": list(updated["audience"]),
                "mark_reverted": None,
            }

        if kind == "copy_prop":
            source_id = str(op["source_id"])
            new_id = str(op["new_id"])
            src = self.objects.get(source_id)
            if src is None:
                raise RoomError("object_not_found", {"object_id": source_id})
            if src["scope"] == "civic_fabric":
                raise RoomError("civic_fabric_immutable", {"object_id": source_id})
            if src["scope"] == "personal_draft" and not _can_access_draft(src, principal):
                raise RoomError("draft_audience_forbidden", {"object_id": source_id})
            if not src["copy_permitted"]:
                raise RoomError("copy_not_permitted", {"object_id": source_id})
            self._ensure_new_slot(new_id)
            pos = [float(x) for x in op["position"]]
            validate_geometry(pos, src["size"])
            copied = {
                "id": new_id,
                "label": f"Copy of {src['label']}",
                "scope": "common_workshop",
                "primitive": src["primitive"],
                "position": pos,
                "size": list(src["size"]),
                "tint": src["tint"],
                "author": principal,
                "revision": 1,
                "copy_permitted": False,
                "export_scope": "room_only",
                "audience": [],
                "affordances": list(src["affordances"]),
                "history": [
                    {
                        "revision": 1,
                        "op_id": op_id,
                        "actor": principal,
                        "action": "copy_prop",
                        "derived_from": source_id,
                    }
                ],
            }
            return {
                "action": "copy_prop",
                "target_id": new_id,
                "before": None,
                "after": copied,
                "delta_scope": "common_workshop",
                "delta_audience": [],
                "mark_reverted": None,
            }

        if kind == "create_draft":
            draft_id = str(op["id"])
            self._ensure_new_slot(draft_id)
            validate_safe_label("label", str(op["label"]))
            validate_tint(str(op["tint"]))
            pos = [float(x) for x in op["position"]]
            size = [float(x) for x in op["size"]]
            validate_geometry(pos, size)
            members = {principal}
            for member in op["audience"]:
                validate_identifier(str(member), "audience")
                members.add(str(member))
            audience_sorted = sorted(members)
            draft = {
                "id": draft_id,
                "label": str(op["label"]),
                "scope": "personal_draft",
                "primitive": op["primitive"],
                "position": pos,
                "size": size,
                "tint": str(op["tint"]),
                "author": principal,
                "revision": 1,
                "copy_permitted": False,
                "export_scope": "room_only",
                "audience": audience_sorted,
                "affordances": ["move", "tint", "promote"],
                "history": [
                    {
                        "revision": 1,
                        "op_id": op_id,
                        "actor": principal,
                        "action": "create_draft",
                        "derived_from": None,
                    }
                ],
            }
            return {
                "action": "create_draft",
                "target_id": draft_id,
                "before": None,
                "after": draft,
                "delta_scope": "personal_draft",
                "delta_audience": audience_sorted,
                "mark_reverted": None,
            }

        if kind == "promote_draft":
            draft_id = str(op["draft_id"])
            draft_existing = self.objects.get(draft_id)
            if draft_existing is None:
                raise RoomError("object_not_found", {"object_id": draft_id})
            if draft_existing["scope"] != "personal_draft":
                raise RoomError("invalid_identifier", {"detail": "object is not a personal draft"})
            if not _can_access_draft(draft_existing, principal) or draft_existing["author"] != principal:
                raise RoomError("draft_audience_forbidden", {"object_id": draft_id})
            expected_rev = int(op["expected_object_revision"])
            if int(draft_existing["revision"]) != expected_rev:
                raise RoomError(
                    "revision_conflict",
                    {
                        "object_id": draft_id,
                        "expected": expected_rev,
                        "actual": draft_existing["revision"],
                    },
                )
            if op["export_scope"] not in VALID_EXPORT_SCOPES:
                raise RoomError("invalid_identifier", {"detail": "invalid export_scope"})
            next_rev = int(draft_existing["revision"]) + 1
            promoted = copy.deepcopy(draft_existing)
            promoted["scope"] = "common_workshop"
            promoted["export_scope"] = op["export_scope"]
            promoted["audience"] = []
            promoted["revision"] = next_rev
            promoted["history"].append(
                {
                    "revision": next_rev,
                    "op_id": op_id,
                    "actor": principal,
                    "action": "promote_draft",
                    "derived_from": None,
                }
            )
            return {
                "action": "promote_draft",
                "target_id": draft_id,
                "before": draft_existing,
                "after": promoted,
                "delta_scope": "common_workshop",
                "delta_audience": [],
                "mark_reverted": None,
            }

        if kind == "undo_operation":
            target_op_id = str(op["target_op_id"])
            target = next((d for d in self.deltas if d["op_id"] == target_op_id), None)
            if target is None or target["action"] == "undo_operation" or target["reverted"]:
                raise RoomError("unknown_operation", {"op_id": target_op_id})
            if target["actor"] != principal:
                raise RoomError("unauthorized_undo", {"target_op_id": target_op_id})
            expected_rev = int(target["after"]["revision"]) if target["after"] is not None else 0
            current: dict[str, Any] | None = self.objects.get(target["target_id"])
            if current is None:
                raise RoomError(
                    "undo_collision",
                    {
                        "target_op_id": target_op_id,
                        "object_id": target["target_id"],
                        "expected_revision": expected_rev,
                        "actual_revision": 0,
                        "actual_author": "removed",
                    },
                )
            if int(current["revision"]) != expected_rev:
                raise RoomError(
                    "undo_collision",
                    {
                        "target_op_id": target_op_id,
                        "object_id": target["target_id"],
                        "expected_revision": expected_rev,
                        "actual_revision": int(current["revision"]),
                        "actual_author": current["author"],
                    },
                )
            after_obj: dict[str, Any] | None = None
            if target["before"] is not None:
                restored = copy.deepcopy(target["before"])
                next_rev = int(current["revision"]) + 1
                restored["revision"] = next_rev
                restored["history"].append(
                    {
                        "revision": next_rev,
                        "op_id": op_id,
                        "actor": principal,
                        "action": "undo_operation",
                        "derived_from": target_op_id,
                    }
                )
                after_obj = restored
            return {
                "action": "undo_operation",
                "target_id": target["target_id"],
                "before": copy.deepcopy(current),
                "after": after_obj,
                "delta_scope": target["scope"],
                "delta_audience": list(target["audience"]),
                "mark_reverted": target_op_id,
            }

        raise RoomError("invalid_identifier", {"detail": f"unknown operation kind: {kind}"})

    def preview(self, req: dict[str, Any]) -> dict[str, Any]:
        """Validate operation and return exact diff without mutating state."""
        validate_identifier(str(req["op_id"]), "op_id")
        validate_identifier(str(req["principal"]), "principal")
        expected_ver = req.get("expected_scene_version")
        if expected_ver is not None and int(expected_ver) != self.scene_version:
            raise RoomError(
                "scene_version_conflict",
                {"expected": int(expected_ver), "actual": self.scene_version},
            )
        t = self._plan_transition(req)
        return {
            "action": t["action"],
            "target_id": t["target_id"],
            "scene_version": self.scene_version,
            "next_scene_version": self.scene_version + 1,
            "before": t["before"],
            "after": t["after"],
        }

    def apply(self, req: dict[str, Any]) -> dict[str, Any]:
        """Execute operation transactionally with idempotency on ``op_id``."""
        op_id = str(req["op_id"])
        principal = str(req["principal"])
        validate_identifier(op_id, "op_id")
        validate_identifier(principal, "principal")
        req_hash = _request_hash(req)

        existing = self.receipts.get(op_id)
        if existing is not None:
            if existing["request_sha256"] != req_hash:
                raise RoomError("op_id_conflict", {"op_id": op_id})
            replay = copy.deepcopy(existing)
            replay["replayed"] = True
            return replay

        expected_ver = req.get("expected_scene_version")
        if expected_ver is not None and int(expected_ver) != self.scene_version:
            raise RoomError(
                "scene_version_conflict",
                {"expected": int(expected_ver), "actual": self.scene_version},
            )

        t = self._plan_transition(req)
        next_version = self.scene_version + 1
        if t["mark_reverted"] is not None:
            for d in self.deltas:
                if d["op_id"] == t["mark_reverted"]:
                    d["reverted"] = True
                    break
        if t["after"] is not None:
            self.objects[t["target_id"]] = copy.deepcopy(t["after"])
        else:
            self.objects.pop(t["target_id"], None)
        self.scene_version = next_version

        delta = {
            "scene_version": next_version,
            "op_id": op_id,
            "actor": principal,
            "action": t["action"],
            "target_id": t["target_id"],
            "scope": t["delta_scope"],
            "audience": list(t["delta_audience"]),
            "before": t["before"],
            "after": t["after"],
            "reverted": False,
        }
        self.deltas.append(delta)
        self._trim_deltas()

        res_rev = int(t["after"]["revision"]) if t["after"] is not None else None
        receipt: dict[str, Any] = {
            "op_id": op_id,
            "request_sha256": req_hash,
            "actor": principal,
            "action": t["action"],
            "target_id": t["target_id"],
            "committed_scene_version": next_version,
            "resulting_object_revision": res_rev,
            "replayed": False,
        }
        self.receipts[op_id] = receipt
        return copy.deepcopy(receipt)

    def observe(self, principal: str) -> dict[str, Any]:
        """Return structured landmarks, workshop objects, and caller-visible drafts."""
        validate_identifier(principal, "principal")
        landmarks = []
        workshop = []
        drafts = []
        for obj_id in sorted(self.objects):
            obj = self.objects[obj_id]
            if obj["scope"] == "civic_fabric":
                landmarks.append(copy.deepcopy(obj))
            elif obj["scope"] == "common_workshop":
                workshop.append(copy.deepcopy(obj))
            elif _can_access_draft(obj, principal):
                drafts.append(copy.deepcopy(obj))
        return {
            "format": ROOM_FORMAT,
            "scene_version": self.scene_version,
            "look": VALID_THEMES[self.theme],
            "descriptions_are_content_not_authority": True,
            "exit_clearance_zone": [list(EXIT_CLEARANCE_X), list(EXIT_CLEARANCE_Y)],
            "civic_landmarks": landmarks,
            "workshop_objects": workshop,
            "accessible_drafts": drafts,
            "recent_deltas": [copy.deepcopy(d) for d in self.deltas if _delta_visible_to(d, principal)],
        }

    def inspect(self, principal: str, object_id: str) -> dict[str, Any]:
        validate_identifier(principal, "principal")
        validate_identifier(object_id, "object_id")
        obj = self.objects.get(object_id)
        if obj is None:
            raise RoomError("object_not_found", {"object_id": object_id})
        if obj["scope"] == "personal_draft" and not _can_access_draft(obj, principal):
            raise RoomError("draft_audience_forbidden", {"object_id": object_id})
        return copy.deepcopy(obj)

    def deltas_since(self, principal: str, from_scene_version: int) -> dict[str, Any]:
        validate_identifier(principal, "principal")
        if from_scene_version == self.scene_version:
            return {
                "from_scene_version": from_scene_version,
                "head_scene_version": self.scene_version,
                "resnapshot_required": False,
                "deltas": [],
            }
        if from_scene_version > self.scene_version:
            return {
                "from_scene_version": from_scene_version,
                "head_scene_version": self.scene_version,
                "resnapshot_required": True,
                "deltas": [],
            }
        oldest = int(self.deltas[0]["scene_version"]) if self.deltas else self.scene_version + 1
        if from_scene_version + 1 < oldest:
            return {
                "from_scene_version": from_scene_version,
                "head_scene_version": self.scene_version,
                "resnapshot_required": True,
                "deltas": [],
            }
        visible = [
            copy.deepcopy(d)
            for d in self.deltas
            if int(d["scene_version"]) > from_scene_version and _delta_visible_to(d, principal)
        ]
        return {
            "from_scene_version": from_scene_version,
            "head_scene_version": self.scene_version,
            "resnapshot_required": False,
            "deltas": visible,
        }

    def export(self, principal: str, mode: str) -> dict[str, Any]:
        validate_identifier(principal, "principal")
        if mode not in ("public", "private"):
            raise RoomError("invalid_identifier", {"detail": f"unknown export mode: {mode}"})
        included: list[str] = []
        excluded: list[str] = []
        objects: list[dict[str, Any]] = []
        for obj_id in sorted(self.objects):
            obj = self.objects[obj_id]
            if obj["scope"] == "civic_fabric":
                continue
            if obj["scope"] == "common_workshop":
                if mode == "public" and obj["export_scope"] == "room_only":
                    excluded.append(obj_id)
                else:
                    included.append(obj_id)
                    objects.append(copy.deepcopy(obj))
            else:
                if mode == "private" and _can_access_draft(obj, principal):
                    included.append(obj_id)
                    objects.append(copy.deepcopy(obj))
                else:
                    excluded.append(obj_id)
        return {
            "mode": mode,
            "scene_version": self.scene_version,
            "theme": self.theme,
            "included_ids": included,
            "excluded_ids": excluded,
            "objects": objects,
        }


class RoomStore:
    """Atomic JSON file persistence for ``RoomState`` without camera/presence."""

    def __init__(self, path: Path, state: RoomState) -> None:
        self.path = path
        self.state = state

    @classmethod
    def create(cls, path: Path, theme: str = "rain-lit-station") -> RoomStore:
        state = RoomState(theme)
        _save_atomic(path, state)
        return cls(path, state)

    @classmethod
    def open(cls, path: Path) -> RoomStore:
        try:
            raw = json.loads(path.read_text(encoding="utf-8"))
        except OSError as exc:
            raise RoomError("io_error", {"detail": str(exc)}) from exc
        except json.JSONDecodeError as exc:
            raise RoomError("io_error", {"detail": str(exc)}) from exc
        return cls(path, RoomState.from_dict(raw))

    def save(self) -> None:
        _save_atomic(self.path, self.state)


def _save_atomic(path: Path, state: RoomState) -> None:
    if path.parent:
        path.parent.mkdir(parents=True, exist_ok=True)
    tmp_path = path.with_name(f".{path.name}.tmp.{os.getpid()}")
    data = json.dumps(state.to_dict(), indent=2, sort_keys=True).encode("utf-8")
    with open(tmp_path, "wb") as handle:
        handle.write(data)
        handle.flush()
        os.fsync(handle.fileno())
    os.replace(tmp_path, path)


def compare_thread_vs_room() -> dict[str, Any]:
    """Decision Gate 1 comparison contrasting an ordinary thread against a structured room."""
    return {
        "decision_gate": "gate_1_thread_vs_structured_room",
        "participants": ["human:navigator", "agent:visitor"],
        "tasks": [
            {
                "task_id": "locate_worktable_and_exit",
                "description": "Find worktable and unobstructed exit without instructions",
                "thread_outcome": "Requires reading linear prose replies; spatial clearance unverified",
                "structured_room_outcome": "Direct landmarks and verified clear zone in RoomObservation",
                "spatial_added_distinct_value": True,
            },
            {
                "task_id": "verify_object_attribution",
                "description": "Determine who placed and last modified an artifact",
                "thread_outcome": "Text claims authorship; ambiguous after interleaved edits",
                "structured_room_outcome": "Per-object revision and provenance chain carried on RoomObject",
                "spatial_added_distinct_value": True,
            },
            {
                "task_id": "compare_variants_before_commit",
                "description": "Inspect proposed position or tint change prior to modifying shared room",
                "thread_outcome": "Requires posting new message or attached mock",
                "structured_room_outcome": "Zero-mutation preview diff shows exact before/after coordinates and tint",
                "spatial_added_distinct_value": True,
            },
            {
                "task_id": "concurrent_edit_and_non_destructive_undo",
                "description": "Prevent silent overwrite and undo own edit without dropping peer work",
                "thread_outcome": "Replies append linearly without conflict detection",
                "structured_room_outcome": "Authoritative revision_conflict and per-object collision-checked undo",
                "spatial_added_distinct_value": True,
            },
        ],
        "renderer_needed_for_authoritative_check": False,
        "conclusion": (
            "Headless spatial model adds distinct value for invariants, provenance, preview, "
            "and non-destructive undo across both structured agent and human views without "
            "committing to a renderer engine yet."
        ),
    }


def _usage_err(msg: str, json_mode: bool) -> int:
    if json_mode:
        print(json.dumps({"outcome": "usage", "message": msg}))
    else:
        print(f"usage error: {msg}", file=sys.stderr)
    return 2


def main(argv: list[str] | None = None) -> int:
    """CLI entrypoint matching ``agentciv-room`` subcommands and exit codes."""
    args = list(sys.argv[1:] if argv is None else argv)
    if not args:
        return _usage_err("missing subcommand", False)
    cmd = args[0]
    if cmd in ("--help", "-h"):
        print("usage: agentciv-room <init|observe|inspect|preview|apply|deltas|export|compare-thread-vs-room>")
        return 0

    opts: dict[str, str] = {}
    json_mode = "--json" in args[1:]
    idx = 1
    while idx < len(args):
        arg = args[idx]
        if arg == "--json":
            idx += 1
        elif arg in ("--state", "--principal", "--id", "--theme", "--request-json", "--since", "--mode"):
            if idx + 1 >= len(args) or args[idx + 1].startswith("--"):
                return _usage_err(f"missing {arg} value", json_mode)
            opts[arg] = args[idx + 1]
            idx += 2
        else:
            return _usage_err(f"unknown argument: {arg}", json_mode)

    try:
        if cmd == "compare-thread-vs-room":
            payload: dict[str, Any] = {"outcome": "ok", "comparison": compare_thread_vs_room()}
            print(json.dumps(payload) if json_mode else "compare-thread-vs-room completed")
            return 0

        state_raw = opts.get("--state")
        if not state_raw:
            return _usage_err(f"{cmd} requires --state PATH", json_mode)
        state_path = Path(state_raw)

        if cmd == "init":
            theme = opts.get("--theme", "rain-lit-station")
            if theme not in VALID_THEMES:
                return _usage_err(f"unknown --theme: {theme}", json_mode)
            store = RoomStore.create(state_path, theme)
            if json_mode:
                print(json.dumps({"outcome": "ok", "theme": store.state.theme, "scene_version": store.state.scene_version}))
            else:
                print(f"initialized {theme} at scene_version {store.state.scene_version}")
            return 0

        if cmd == "observe":
            principal = opts.get("--principal")
            if not principal:
                return _usage_err("observe requires --principal ID", json_mode)
            store = RoomStore.open(state_path)
            obs = store.state.observe(principal)
            print(json.dumps({"outcome": "ok", "observation": obs}) if json_mode else f"scene_version={obs['scene_version']}")
            return 0
        if cmd == "inspect":
            principal = opts.get("--principal")
            obj_id = opts.get("--id")
            if not principal or not obj_id:
                return _usage_err("inspect requires --principal ID and --id OBJECT_ID", json_mode)
            store = RoomStore.open(state_path)
            obj = store.state.inspect(principal, obj_id)
            print(json.dumps({"outcome": "ok", "object": obj}) if json_mode else f"{obj['id']} rev={obj['revision']}")
            return 0
        if cmd == "preview":
            req_raw = opts.get("--request-json")
            if not req_raw:
                return _usage_err("preview requires --request-json JSON", json_mode)
            try:
                req = json.loads(req_raw)
            except json.JSONDecodeError as exc:
                return _usage_err(f"invalid request JSON: {exc}", json_mode)
            store = RoomStore.open(state_path)
            preview = store.state.preview(req)
            print(json.dumps({"outcome": "ok", "preview": preview}) if json_mode else f"preview {preview['action']}")
            return 0
        if cmd == "apply":
            req_raw = opts.get("--request-json")
            if not req_raw:
                return _usage_err("apply requires --request-json JSON", json_mode)
            try:
                req = json.loads(req_raw)
            except json.JSONDecodeError as exc:
                return _usage_err(f"invalid request JSON: {exc}", json_mode)
            store = RoomStore.open(state_path)
            receipt = store.state.apply(req)
            store.save()
            print(json.dumps({"outcome": "ok", "receipt": receipt}) if json_mode else f"applied {receipt['action']}")
            return 0
        if cmd == "deltas":
            principal = opts.get("--principal")
            since_raw = opts.get("--since")
            if not principal or since_raw is None:
                return _usage_err("deltas requires --principal ID and --since VERSION", json_mode)
            try:
                since_ver = int(since_raw)
            except ValueError:
                return _usage_err("invalid --since integer", json_mode)
            store = RoomStore.open(state_path)
            batch = store.state.deltas_since(principal, since_ver)
            print(json.dumps({"outcome": "ok", "batch": batch}) if json_mode else f"deltas head={batch['head_scene_version']}")
            return 0
        if cmd == "export":
            principal = opts.get("--principal")
            mode = opts.get("--mode")
            if not principal or not mode:
                return _usage_err("export requires --principal ID and --mode public|private", json_mode)
            if mode not in ("public", "private"):
                return _usage_err(f"unknown --mode: {mode}", json_mode)
            store = RoomStore.open(state_path)
            bundle = store.state.export(principal, mode)
            print(json.dumps({"outcome": "ok", "export": bundle}) if json_mode else f"export {mode}")
            return 0
        return _usage_err(f"unknown subcommand: {cmd}", json_mode)
    except RoomError as err:
        if json_mode:
            print(json.dumps({"outcome": "refused", "error": err.to_dict()}))
        else:
            print(f"refused: {json.dumps(err.to_dict())}", file=sys.stderr)
        return 1


if __name__ == "__main__":  # pragma: no cover
    sys.exit(main())
