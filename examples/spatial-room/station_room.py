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
VALID_RENDER_FORMATS = {"ascii", "svg"}
URL_SCHEMES = ("http://", "https://", "ftp://", "data:", "file://")
DISALLOWED_CONTROL_CHARS = {0x061C, 0xFEFF}
SVG_WIDTH = 860
SVG_BASE_HEIGHT = 620
MAP_X = 40.0
MAP_Y = 70.0
MAP_PX_PER_M = 24.0

THEME_PALETTES: dict[str, dict[str, str]] = {
    "rain-lit-station": {
        "bg": "#0B132B",
        "floor": "#1C2541",
        "grid": "#2A3B63",
        "panel": "#111C38",
        "border": "#3A506B",
        "text": "#F8FAFC",
        "muted": "#CBD5E1",
        "exit_fill": "#1E3A8A",
        "exit_stroke": "#60A5FA",
        "object_stroke": "#E2E8F0",
        "ascii_floor": ".",
    },
    "quiet-observatory": {
        "bg": "#1C1917",
        "floor": "#292524",
        "grid": "#44403C",
        "panel": "#231F1D",
        "border": "#57534E",
        "text": "#FAF5F0",
        "muted": "#D6D3D1",
        "exit_fill": "#365314",
        "exit_stroke": "#A3E635",
        "object_stroke": "#F5F5F4",
        "ascii_floor": " ",
    },
}

SCOPE_SHORT = {
    "civic_fabric": "civic",
    "common_workshop": "workshop",
    "personal_draft": "draft",
}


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


def _fmt1(val: float) -> str:
    rounded = math.floor(val * 10.0 + 0.5) / 10.0 if val >= 0.0 else math.ceil(val * 10.0 - 0.5) / 10.0
    clean = 0.0 if rounded == 0.0 else rounded
    return f"{clean:.1f}"


def _xml_escape(raw: str) -> str:
    return (
        raw.replace("&", "&amp;")
        .replace("<", "&lt;")
        .replace(">", "&gt;")
        .replace('"', "&quot;")
        .replace("'", "&#39;")
    )


def _validate_render_object(obj: dict[str, Any]) -> None:
    validate_identifier(str(obj["id"]), "object_id")
    validate_identifier(str(obj["author"]), "author")
    validate_tint(str(obj["tint"]))
    label = str(obj["label"])
    if not label.strip():
        raise RoomError("unsafe_text_refused", {"field": "label"})
    lower = label.lower()
    if any(scheme in lower for scheme in URL_SCHEMES):
        raise RoomError("external_url_refused", {"field": "label"})
    if any(_is_disallowed_text_char(ch) for ch in label):
        raise RoomError("unsafe_text_refused", {"field": "label"})


def _ascii_marker(obj: dict[str, Any]) -> str:
    obj_id = str(obj["id"])
    if obj_id == "exit:concourse-gate":
        return "E"
    if obj_id == "landmark:departures-board":
        return "B"
    if obj_id == "landmark:quiet-seat":
        return "S"
    if obj_id == "surface:worktable":
        return "T"
    scope = str(obj["scope"])
    if scope == "civic_fabric":
        return "L"
    if scope == "common_workshop":
        return "W"
    return "D"


def _cell_coord(val: float) -> int:
    return int(max(0.0, min(19.0, math.floor(val))))


def _footprint_range(center: float, size: float) -> tuple[int, int]:
    min_c = _cell_coord(center - size * 0.5)
    max_c = max(min_c, _cell_coord(center + size * 0.5 - 1e-9))
    return min_c, max_c


def _validate_request_shape(req: Any) -> dict[str, Any]:
    if not isinstance(req, dict):
        raise RoomError("invalid_identifier", {"detail": "request must be an object"})
    op_id = req.get("op_id")
    principal = req.get("principal")
    if not isinstance(op_id, str) or not isinstance(principal, str):
        raise RoomError("invalid_identifier", {"detail": "op_id and principal must be strings"})
    validate_identifier(op_id, "op_id")
    validate_identifier(principal, "principal")
    expected_ver = req.get("expected_scene_version")
    if expected_ver is not None and (type(expected_ver) is not int or expected_ver < 0):
        raise RoomError("invalid_identifier", {"detail": "expected_scene_version must be an integer"})
    op = req.get("operation")
    if not isinstance(op, dict) or not isinstance(op.get("kind"), str):
        raise RoomError("invalid_identifier", {"detail": "operation.kind must be a string"})
    return req


def _require_str_field(op: dict[str, Any], key: str) -> str:
    val = op.get(key)
    if not isinstance(val, str):
        raise RoomError("invalid_identifier", {"detail": f"missing or invalid {key}"})
    return val


def _require_int_field(op: dict[str, Any], key: str) -> int:
    val = op.get(key)
    if type(val) is not int:
        raise RoomError("invalid_identifier", {"detail": f"missing or invalid integer {key}"})
    return val


def _require_vec3_field(op: dict[str, Any], key: str) -> list[float]:
    val = op.get(key)
    if not isinstance(val, list) or len(val) != 3:
        raise RoomError("out_of_bounds_refused", {"detail": f"expected 3D coordinates for {key}"})
    out: list[float] = []
    for item in val:
        if not isinstance(item, (int, float)) or isinstance(item, bool):
            raise RoomError("out_of_bounds_refused", {"detail": f"non-numeric coordinate in {key}"})
        out.append(float(item))
    return out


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
            obj_id = _require_str_field(op, "id")
            self._ensure_new_slot(obj_id)
            label = _require_str_field(op, "label")
            validate_safe_label("label", label)
            primitive = _require_str_field(op, "primitive")
            if primitive not in VALID_PRIMITIVES:
                raise RoomError("invalid_identifier", {"detail": "invalid primitive"})
            export_scope = _require_str_field(op, "export_scope")
            if export_scope not in VALID_EXPORT_SCOPES:
                raise RoomError("invalid_identifier", {"detail": "invalid export_scope"})
            tint = _require_str_field(op, "tint")
            validate_tint(tint)
            pos = _require_vec3_field(op, "position")
            size = _require_vec3_field(op, "size")
            validate_geometry(pos, size)
            if type(op.get("copy_permitted")) is not bool:
                raise RoomError("invalid_identifier", {"detail": "copy_permitted must be a boolean"})
            after = {
                "id": obj_id,
                "label": label,
                "scope": "common_workshop",
                "primitive": primitive,
                "position": pos,
                "size": size,
                "tint": tint,
                "author": principal,
                "revision": 1,
                "copy_permitted": bool(op["copy_permitted"]),
                "export_scope": export_scope,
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
            obj_id = _require_str_field(op, "id")
            expected_rev = _require_int_field(op, "expected_object_revision")
            existing = self._require_mutable(obj_id, principal, expected_rev)
            pos = _require_vec3_field(op, "position")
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
            obj_id = _require_str_field(op, "id")
            expected_rev = _require_int_field(op, "expected_object_revision")
            existing = self._require_mutable(obj_id, principal, expected_rev)
            tint = _require_str_field(op, "tint")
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
            source_id = _require_str_field(op, "source_id")
            new_id = _require_str_field(op, "new_id")
            validate_identifier(source_id, "source_id")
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
            pos = _require_vec3_field(op, "position")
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
            draft_id = _require_str_field(op, "id")
            self._ensure_new_slot(draft_id)
            label = _require_str_field(op, "label")
            validate_safe_label("label", label)
            primitive = _require_str_field(op, "primitive")
            if primitive not in VALID_PRIMITIVES:
                raise RoomError("invalid_identifier", {"detail": "invalid primitive"})
            tint = _require_str_field(op, "tint")
            validate_tint(tint)
            pos = _require_vec3_field(op, "position")
            size = _require_vec3_field(op, "size")
            validate_geometry(pos, size)
            raw_audience = op.get("audience")
            if not isinstance(raw_audience, list):
                raise RoomError("invalid_identifier", {"detail": "audience must be a list"})
            members = {principal}
            for member in raw_audience:
                if not isinstance(member, str):
                    raise RoomError("invalid_identifier", {"detail": "invalid audience"})
                validate_identifier(member, "audience")
                members.add(member)
            audience_sorted = sorted(members)
            draft = {
                "id": draft_id,
                "label": label,
                "scope": "personal_draft",
                "primitive": primitive,
                "position": pos,
                "size": size,
                "tint": tint,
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
            draft_id = _require_str_field(op, "draft_id")
            validate_identifier(draft_id, "draft_id")
            draft_existing = self.objects.get(draft_id)
            if draft_existing is None:
                raise RoomError("object_not_found", {"object_id": draft_id})
            if draft_existing["scope"] != "personal_draft":
                raise RoomError("invalid_identifier", {"detail": "object is not a personal draft"})
            if not _can_access_draft(draft_existing, principal) or draft_existing["author"] != principal:
                raise RoomError("draft_audience_forbidden", {"object_id": draft_id})
            expected_rev = _require_int_field(op, "expected_object_revision")
            if int(draft_existing["revision"]) != expected_rev:
                raise RoomError(
                    "revision_conflict",
                    {
                        "object_id": draft_id,
                        "expected": expected_rev,
                        "actual": draft_existing["revision"],
                    },
                )
            export_scope = _require_str_field(op, "export_scope")
            if export_scope not in VALID_EXPORT_SCOPES:
                raise RoomError("invalid_identifier", {"detail": "invalid export_scope"})
            next_rev = int(draft_existing["revision"]) + 1
            promoted = copy.deepcopy(draft_existing)
            promoted["scope"] = "common_workshop"
            promoted["export_scope"] = export_scope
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
            target_op_id = _require_str_field(op, "target_op_id")
            validate_identifier(target_op_id, "target_op_id")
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
        validated = _validate_request_shape(req)
        op_id = str(validated["op_id"])
        req_hash = _request_hash(validated)
        existing = self.receipts.get(op_id)
        if existing is not None:
            if existing["request_sha256"] != req_hash:
                raise RoomError("op_id_conflict", {"op_id": op_id})
            return {
                "action": existing["action"],
                "target_id": existing["target_id"],
                "scene_version": self.scene_version,
                "next_scene_version": self.scene_version,
                "mutated": False,
                "already_committed": True,
                "before": None,
                "after": copy.deepcopy(self.objects.get(existing["target_id"])),
            }
        expected_ver = validated.get("expected_scene_version")
        if expected_ver is not None and int(expected_ver) != self.scene_version:
            raise RoomError(
                "scene_version_conflict",
                {"expected": int(expected_ver), "actual": self.scene_version},
            )
        t = self._plan_transition(validated)
        return {
            "action": t["action"],
            "target_id": t["target_id"],
            "scene_version": self.scene_version,
            "next_scene_version": self.scene_version + 1,
            "mutated": False,
            "already_committed": False,
            "before": t["before"],
            "after": t["after"],
        }

    def apply(self, req: dict[str, Any]) -> dict[str, Any]:
        """Execute operation transactionally with idempotency on ``op_id``."""
        validated = _validate_request_shape(req)
        op_id = str(validated["op_id"])
        principal = str(validated["principal"])
        req_hash = _request_hash(validated)

        existing = self.receipts.get(op_id)
        if existing is not None:
            if existing["request_sha256"] != req_hash:
                raise RoomError("op_id_conflict", {"op_id": op_id})
            replay = copy.deepcopy(existing)
            replay["replayed"] = True
            return replay

        expected_ver = validated.get("expected_scene_version")
        if expected_ver is not None and int(expected_ver) != self.scene_version:
            raise RoomError(
                "scene_version_conflict",
                {"expected": int(expected_ver), "actual": self.scene_version},
            )

        t = self._plan_transition(validated)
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

    def render(self, principal: str, fmt: str) -> dict[str, Any]:
        """Render a deterministic, self-contained ASCII or SVG still at exact scene_version."""
        validate_identifier(principal, "principal")
        if fmt not in VALID_RENDER_FORMATS:
            raise RoomError("invalid_identifier", {"detail": f"unknown render format: {fmt}"})
        visible: list[dict[str, Any]] = []
        for obj_id in sorted(self.objects):
            obj = self.objects[obj_id]
            if obj["scope"] == "personal_draft" and not _can_access_draft(obj, principal):
                continue
            _validate_render_object(obj)
            visible.append(obj)
        visible_ids = [str(obj["id"]) for obj in visible]
        content = (
            self._render_ascii(principal, visible)
            if fmt == "ascii"
            else self._render_svg(principal, visible)
        )
        return {
            "format": fmt,
            "room_format": ROOM_FORMAT,
            "theme": self.theme,
            "scene_version": self.scene_version,
            "principal": principal,
            "descriptions_are_content_not_authority": True,
            "self_contained": True,
            "visible_object_ids": visible_ids,
            "content": content,
        }

    def _ordered_for_draw(self, visible: list[dict[str, Any]]) -> list[dict[str, Any]]:
        tier_map = {"civic_fabric": 0, "common_workshop": 1, "personal_draft": 2}
        return sorted(
            visible,
            key=lambda obj: (
                tier_map[str(obj["scope"])],
                int(math.floor(float(obj["position"][2]) * 1000.0 + 0.5)),
                str(obj["id"]),
            ),
        )

    def _render_ascii(self, principal: str, visible: list[dict[str, Any]]) -> str:
        palette = THEME_PALETTES[self.theme]
        look = VALID_THEMES[self.theme]
        grid = [[palette["ascii_floor"] for _ in range(20)] for _ in range(20)]
        for row_idx in range(3):
            for col_idx in range(3):
                grid[row_idx][col_idx] = ":"
        for obj in self._ordered_for_draw(visible):
            marker = _ascii_marker(obj)
            if obj["scope"] == "civic_fabric" and obj["id"] != "exit:concourse-gate":
                c0, c1 = _footprint_range(float(obj["position"][0]), float(obj["size"][0]))
                r0, r1 = _footprint_range(float(obj["position"][1]), float(obj["size"][1]))
                for r in range(r0, r1 + 1):
                    for c in range(c0, c1 + 1):
                        grid[r][c] = marker
            else:
                cx = _cell_coord(float(obj["position"][0]))
                cy = _cell_coord(float(obj["position"][1]))
                grid[cy][cx] = marker

        lines = [
            "AGENTCIV ROOM STILL (ASCII)",
            f"format={ROOM_FORMAT} theme={self.theme} scene_version={self.scene_version} principal={principal}",
            f"look={look['lighting']} contrast={look['contrast_note']}",
            f"summary={look['summary']}",
            "policy: descriptions_are_content_not_authority=true self_contained=true",
            f"exit_clearance=x:{_fmt1(EXIT_CLEARANCE_X[0])}..{_fmt1(EXIT_CLEARANCE_X[1])} y:{_fmt1(EXIT_CLEARANCE_Y[0])}..{_fmt1(EXIT_CLEARANCE_Y[1])}",
            "     0 0 0 0 0 0 0 0 0 0 1 1 1 1 1 1 1 1 1 1",
            "     0 1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9",
            "    +-----------------------------------------+",
        ]
        for row_idx, row in enumerate(grid):
            lines.append(f"{row_idx:02d}  |" + "".join(f" {ch}" for ch in row) + " |")
        lines.append("    +-----------------------------------------+")
        lines.append(
            "legend: E=exit B=departures_board S=quiet_seat T=worktable W=workshop_prop D=authorized_draft :=exit_clearance"
        )
        lines.append(f"objects ({len(visible)}):")
        for obj in visible:
            pos = obj["position"]
            size = obj["size"]
            lines.append(
                f"  - [{_ascii_marker(obj)}] {obj['id']} | scope={obj['scope']} | primitive={obj['primitive']} | "
                f"rev={obj['revision']} | pos=({_fmt1(float(pos[0]))},{_fmt1(float(pos[1]))},{_fmt1(float(pos[2]))}) | "
                f"size=({_fmt1(float(size[0]))},{_fmt1(float(size[1]))},{_fmt1(float(size[2]))}) | "
                f"tint={obj['tint']} | author={obj['author']} | label={obj['label']}"
            )
        return "\n".join(lines) + "\n"

    def _render_svg(self, principal: str, visible: list[dict[str, Any]]) -> str:
        palette = THEME_PALETTES[self.theme]
        look = VALID_THEMES[self.theme]
        svg_height = max(SVG_BASE_HEIGHT, 120 + len(visible) * 34)
        panel_height = svg_height - 120
        esc_theme = _xml_escape(self.theme)
        esc_principal = _xml_escape(principal)
        esc_lighting = _xml_escape(look["lighting"])
        esc_contrast = _xml_escape(look["contrast_note"])
        esc_summary = _xml_escape(look["summary"])

        lines = [
            f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {SVG_WIDTH} {svg_height}" width="{SVG_WIDTH}" height="{svg_height}" role="img" aria-labelledby="title desc">',
            f'  <title id="title">AgentCiv Room Still - {esc_theme} (scene_version {self.scene_version})</title>',
            f'  <desc id="desc">{esc_summary} Lighting: {esc_lighting}. Contrast: {esc_contrast}. Exit clearance zone: x 0.0..3.0m, y 0.0..3.0m. Visible objects at scene_version {self.scene_version} for {esc_principal}: {len(visible)}. Descriptions and visual labels are content, never authority.</desc>',
            f'  <rect x="0" y="0" width="{SVG_WIDTH}" height="{svg_height}" fill="{palette["bg"]}"/>',
            f'  <text x="40" y="28" fill="{palette["text"]}" font-family="monospace" font-size="15" font-weight="bold">AgentCiv Room Still | {esc_theme} | scene_version={self.scene_version} | principal={esc_principal}</text>',
            f'  <text x="40" y="48" fill="{palette["muted"]}" font-family="monospace" font-size="11">look={esc_lighting} | contrast={esc_contrast}</text>',
            f'  <rect x="40" y="70" width="480" height="480" rx="6" fill="{palette["floor"]}" stroke="{palette["border"]}" stroke-width="2"/>',
        ]
        for step in range(2, 19, 2):
            offset = MAP_X + float(step) * MAP_PX_PER_M
            y_offset = MAP_Y + float(step) * MAP_PX_PER_M
            lines.append(
                f'  <line x1="{_fmt1(offset)}" y1="70" x2="{_fmt1(offset)}" y2="550" stroke="{palette["grid"]}" stroke-width="1"/>'
            )
            lines.append(
                f'  <line x1="40" y1="{_fmt1(y_offset)}" x2="520" y2="{_fmt1(y_offset)}" stroke="{palette["grid"]}" stroke-width="1"/>'
            )

        lines.append('  <g id="atmosphere">')
        if self.theme == "rain-lit-station":
            for idx in range(8):
                x1 = 68 + idx * 56
                x2 = x1 - 18
                y1 = 84 + (idx % 3) * 130
                y2 = y1 + 48
                lines.append(
                    f'    <line x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}" stroke="#3A506B" stroke-width="1.5" stroke-opacity="0.45"/>'
                )
            lines.append('    <circle cx="184.0" cy="106.0" r="42.0" fill="#F59E0B" fill-opacity="0.12"/>')
            lines.append('    <circle cx="280.0" cy="310.0" r="52.0" fill="#FFD166" fill-opacity="0.10"/>')
        else:
            lines.append('    <circle cx="280.0" cy="310.0" r="190.0" fill="none" stroke="#57534E" stroke-width="1" stroke-dasharray="6,6"/>')
            lines.append('    <circle cx="280.0" cy="310.0" r="110.0" fill="none" stroke="#57534E" stroke-width="1" stroke-dasharray="4,6"/>')
            lines.append('    <circle cx="280.0" cy="310.0" r="44.0" fill="#F59E0B" fill-opacity="0.14"/>')
            lines.append('    <circle cx="400.0" cy="142.0" r="32.0" fill="#FBBF24" fill-opacity="0.10"/>')
        lines.append("  </g>")

        lines.append(
            f'  <rect id="exit-clearance" x="40" y="70" width="72" height="72" fill="{palette["exit_fill"]}" fill-opacity="0.35" stroke="{palette["exit_stroke"]}" stroke-width="2" stroke-dasharray="6,4"/>'
        )
        lines.append(
            f'  <text x="46" y="84" fill="{palette["exit_stroke"]}" font-family="monospace" font-size="10">EXIT CLEAR</text>'
        )

        for obj in self._ordered_for_draw(visible):
            pos = obj["position"]
            size = obj["size"]
            w = max(10.0, float(size[0]) * MAP_PX_PER_M)
            h = max(10.0, float(size[1]) * MAP_PX_PER_M)
            cx = MAP_X + float(pos[0]) * MAP_PX_PER_M
            cy = MAP_Y + float(pos[1]) * MAP_PX_PER_M
            rx = cx - w * 0.5
            ry = cy - h * 0.5
            text_y = max(84.0, ry - 4.0)
            esc_id = _xml_escape(str(obj["id"]))
            esc_tint = _xml_escape(str(obj["tint"]))
            dash = ' stroke-dasharray="4,3"' if obj["scope"] == "personal_draft" else ""
            lines.append(
                f'  <g data-id="{esc_id}" data-scope="{obj["scope"]}" data-revision="{obj["revision"]}">'
            )
            if obj["primitive"] == "lantern":
                halo_r = max(w, h) * 1.1
                lines.append(
                    f'    <circle cx="{_fmt1(cx)}" cy="{_fmt1(cy)}" r="{_fmt1(halo_r)}" fill="{esc_tint}" fill-opacity="0.22"/>'
                )
            lines.append(
                f'    <rect x="{_fmt1(rx)}" y="{_fmt1(ry)}" width="{_fmt1(w)}" height="{_fmt1(h)}" rx="3" fill="{esc_tint}" fill-opacity="0.85" stroke="{palette["object_stroke"]}" stroke-width="1.5"{dash}/>'
            )
            lines.append(
                f'    <text x="{_fmt1(cx)}" y="{_fmt1(text_y)}" text-anchor="middle" fill="{palette["text"]}" font-family="monospace" font-size="10">{esc_id} r{obj["revision"]}</text>'
            )
            lines.append("  </g>")

        lines.append(
            f'  <rect x="538" y="70" width="302" height="{panel_height}" rx="6" fill="{palette["panel"]}" stroke="{palette["border"]}" stroke-width="1.5"/>'
        )
        lines.append(
            f'  <text x="552" y="92" fill="{palette["text"]}" font-family="monospace" font-size="12" font-weight="bold">OBJECTS AT REV {self.scene_version}</text>'
        )
        for idx, obj in enumerate(visible):
            ly = 118 + idx * 34
            pos = obj["position"]
            esc_id = _xml_escape(str(obj["id"]))
            esc_label = _xml_escape(str(obj["label"]))
            esc_tint = _xml_escape(str(obj["tint"]))
            scope_short = SCOPE_SHORT[str(obj["scope"])]
            lines.append(
                f'  <rect x="552" y="{ly - 10}" width="10" height="10" rx="2" fill="{esc_tint}" stroke="{palette["object_stroke"]}" stroke-width="1"/>'
            )
            lines.append(
                f'  <text x="570" y="{ly}" fill="{palette["text"]}" font-family="monospace" font-size="11">{esc_id} (rev {obj["revision"]}, {scope_short})</text>'
            )
            lines.append(
                f'  <text x="570" y="{ly + 13}" fill="{palette["muted"]}" font-family="monospace" font-size="10">{esc_label} @ ({_fmt1(float(pos[0]))},{_fmt1(float(pos[1]))},{_fmt1(float(pos[2]))})</text>'
            )
        lines.append(
            f'  <text x="40" y="{svg_height - 20}" fill="{palette["muted"]}" font-family="monospace" font-size="11">descriptions_are_content_not_authority=true | self_contained=true | camera=none | presence=none</text>'
        )
        lines.append("</svg>")
        return "\n".join(lines) + "\n"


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
        print("usage: agentciv-room <init|observe|inspect|render|preview|apply|deltas|export|compare-thread-vs-room>")
        return 0

    opts: dict[str, str] = {}
    json_mode = "--json" in args[1:]
    idx = 1
    while idx < len(args):
        arg = args[idx]
        if arg == "--json":
            idx += 1
        elif arg in ("--state", "--principal", "--id", "--theme", "--request-json", "--since", "--mode", "--format"):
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
        if cmd == "render":
            principal = opts.get("--principal")
            fmt = opts.get("--format")
            if not principal or not fmt:
                return _usage_err("render requires --state PATH --principal ID --format ascii|svg", json_mode)
            if fmt not in VALID_RENDER_FORMATS:
                return _usage_err(f"unknown --format: {fmt}", json_mode)
            store = RoomStore.open(state_path)
            still = store.state.render(principal, fmt)
            if json_mode:
                print(json.dumps({"outcome": "ok", "render": still}))
            else:
                sys.stdout.write(still["content"])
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
