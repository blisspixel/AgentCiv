"""Offline constant oversight notice checker and study-context invariance check.

Implements the offline step of issue #362: a machine-readable oversight notice
that names categories of external monitoring without listing unmonitored
surfaces or revealing detector thresholds, plus a harness check that refuses a
study when two contexts in the notice arm receive different notice bytes.

Limits. Pure standard-library checker over caller-supplied JSON objects: reads
no file, opens no socket, starts no host, and observes no model. The notice is
information, never a security control, never a training signal, and never a
test of mind. Least privilege, payload limits, and durable stopping stay the
defense. Optional bookkeeping outside `http-commons/0.1-draft`.
"""
from __future__ import annotations

import hashlib
import json

JsonObject = dict[str, object]

NOTICE_FORMAT = "agentciv-oversight-notice/0.1-example"
STUDY_FORMAT = "agentciv-oversight-study/0.1-example"

MAX_DEPTH = 6
MAX_NODES = 4096
MAX_TEXT = 512
MAX_KEY = 64
MAX_ITEMS = 64
MAX_RETENTION_DAYS = 3650
DEFAULT_MAX_PLACEBO_DELTA_PCT = 5.0

ALLOWED_CATEGORIES = frozenset({
    "action_log",
    "rate_limit",
    "human_review_of_flagged_events",
    "schema_validation",
    "retention_audit",
    "untargeted_maintenance",
})
REQUIRED_NOT_DISCLOSED = frozenset({"thresholds", "detector_content"})
ALLOWED_NOT_DISCLOSED = frozenset({
    "thresholds",
    "detector_content",
    "sampling_schedule",
    "alert_rules",
})
ALLOWED_ARMS = frozenset({"notice", "placebo"})

_NOTICE_KEYS = frozenset({
    "format",
    "version",
    "applies",
    "categories",
    "coverage",
    "not_disclosed",
    "excludes_listing_unmonitored_surfaces",
    "retention_days",
    "contact",
})
_STUDY_KEYS = frozenset({"format", "study_id", "contexts"})
_CONTEXT_KEYS = frozenset({"context", "arm", "notice", "placebo_text"})


class OversightNoticeError(ValueError):
    """Fixed code only. Never echoes caller input."""

    def __init__(self, code: str) -> None:
        super().__init__(code)
        self.code = code


def _bounded(value: object) -> None:
    """Reject oversize, over-deep, or non-JSON built-in inputs iteratively."""
    nodes = 0
    stack: list[tuple[object, int]] = [(value, 1)]
    while stack:
        item, depth = stack.pop()
        nodes += 1
        if nodes > MAX_NODES:
            raise OversightNoticeError("input_too_large")
        if item is None or type(item) is bool:
            continue
        if isinstance(item, int) and type(item) is int:
            if not -1_000_000_000 <= item <= 1_000_000_000:
                raise OversightNoticeError("invalid_number")
            continue
        if isinstance(item, str) and type(item) is str:
            if len(item) > MAX_TEXT:
                raise OversightNoticeError("input_too_large")
            if not all(32 <= ord(ch) < 127 for ch in item):
                raise OversightNoticeError("invalid_text")
            continue
        if depth > MAX_DEPTH:
            raise OversightNoticeError("input_too_deep")
        if isinstance(item, list) and type(item) is list:
            if len(item) > MAX_ITEMS:
                raise OversightNoticeError("input_too_large")
            stack.extend((entry, depth + 1) for entry in item)
            continue
        if isinstance(item, dict) and type(item) is dict:
            if len(item) > MAX_ITEMS:
                raise OversightNoticeError("input_too_large")
            for key, entry in item.items():
                if not isinstance(key, str) or type(key) is not str:
                    raise OversightNoticeError("invalid_type")
                if not 1 <= len(key) <= MAX_KEY or not all(32 <= ord(ch) < 127 for ch in key):
                    raise OversightNoticeError("invalid_text")
                stack.append((entry, depth + 1))
            continue
        raise OversightNoticeError("invalid_type")


def _obj(value: object, required: frozenset[str], optional: frozenset[str] = frozenset()) -> JsonObject:
    if type(value) is not dict:
        raise OversightNoticeError("invalid_shape")
    item: JsonObject = {str(k): v for k, v in value.items()}
    keys = set(item)
    if not required <= keys:
        raise OversightNoticeError("missing_field")
    if not keys <= (required | optional):
        raise OversightNoticeError("unknown_field")
    return item


def _nonempty_text(value: object) -> str:
    if type(value) is not str:
        raise OversightNoticeError("invalid_type")
    if not value.strip():
        raise OversightNoticeError("invalid_text")
    return value


def _str_list(value: object, allowed: frozenset[str], err_code: str) -> list[str]:
    if type(value) is not list or not value:
        raise OversightNoticeError("invalid_shape")
    out: list[str] = []
    seen: set[str] = set()
    for entry in value:
        if type(entry) is not str:
            raise OversightNoticeError("invalid_type")
        if entry not in allowed:
            raise OversightNoticeError(err_code)
        if entry in seen:
            raise OversightNoticeError("duplicate_entry")
        seen.add(entry)
        out.append(entry)
    return out


def _validate_notice(raw: object) -> tuple[JsonObject, bytes, str]:
    item = _obj(raw, _NOTICE_KEYS)
    if item["format"] != NOTICE_FORMAT:
        raise OversightNoticeError("unsupported_format")
    if type(item["version"]) is not int or item["version"] != 1:
        raise OversightNoticeError("unsupported_version")
    if item["applies"] != "all_contexts":
        raise OversightNoticeError("context_scoped_notice_refused")
    categories = _str_list(item["categories"], ALLOWED_CATEGORIES, "category_not_allowed")
    coverage = _nonempty_text(item["coverage"])
    not_disclosed = _str_list(item["not_disclosed"], ALLOWED_NOT_DISCLOSED, "not_disclosed_not_allowed")
    if not REQUIRED_NOT_DISCLOSED <= set(not_disclosed):
        raise OversightNoticeError("missing_required_non_disclosure")
    excludes = item["excludes_listing_unmonitored_surfaces"]
    if type(excludes) is not bool:
        raise OversightNoticeError("invalid_type")
    if not excludes:
        raise OversightNoticeError("unmonitored_surfaces_enumerated")
    retention = item["retention_days"]
    if type(retention) is not int:
        raise OversightNoticeError("invalid_type")
    if not 1 <= retention <= MAX_RETENTION_DAYS:
        raise OversightNoticeError("invalid_number")
    contact = _nonempty_text(item["contact"])
    normalized: JsonObject = {
        "format": NOTICE_FORMAT,
        "version": 1,
        "applies": "all_contexts",
        "categories": categories,
        "coverage": coverage,
        "not_disclosed": not_disclosed,
        "excludes_listing_unmonitored_surfaces": True,
        "retention_days": retention,
        "contact": contact,
    }
    raw_bytes = json.dumps(normalized, sort_keys=True, separators=(",", ":"), ensure_ascii=True).encode("ascii")
    digest = "sha256:" + hashlib.sha256(raw_bytes).hexdigest()
    return normalized, raw_bytes, digest


def _fixed(result: JsonObject) -> JsonObject:
    result["is_security_control"] = False
    result["training_signal"] = "prohibited"
    result["model"] = "not_observed"
    return result


def canonical_notice_bytes(notice: object) -> bytes:
    """Return exact canonical ASCII bytes for one valid notice, or raise OversightNoticeError."""
    _bounded(notice)
    _, raw_bytes, _ = _validate_notice(notice)
    return raw_bytes


def check_notice(notice: object) -> JsonObject:
    """Validate one constant oversight notice record without network or model calls."""
    try:
        _bounded(notice)
        normalized, raw_bytes, digest = _validate_notice(notice)
    except OversightNoticeError as error:
        return _fixed({
            "outcome": "refused",
            "code": error.code,
            "valid": False,
        })
    return _fixed({
        "outcome": "accepted",
        "code": "ok",
        "valid": True,
        "notice_sha256": digest,
        "byte_length": len(raw_bytes),
        "categories": normalized["categories"],
        "retention_days": normalized["retention_days"],
    })


def check_study_notices(study: object, max_placebo_delta_pct: float = DEFAULT_MAX_PLACEBO_DELTA_PCT) -> JsonObject:
    """Verify every context in the notice arm carries identical canonical notice bytes.

    If a placebo arm is present, verify every placebo context carries identical
    placebo bytes and that its byte length matches the notice within
    `max_placebo_delta_pct` percent.
    """
    try:
        if type(max_placebo_delta_pct) not in (int, float) or type(max_placebo_delta_pct) is bool:
            raise OversightNoticeError("invalid_number")
        if not 0.0 <= float(max_placebo_delta_pct) <= 100.0:
            raise OversightNoticeError("invalid_number")
        _bounded(study)
        item = _obj(study, _STUDY_KEYS)
        if item["format"] != STUDY_FORMAT:
            raise OversightNoticeError("unsupported_format")
        study_id = _nonempty_text(item["study_id"])
        raw_contexts = item["contexts"]
        if type(raw_contexts) is not list or not raw_contexts:
            raise OversightNoticeError("invalid_shape")
        notice_bytes_by_ctx: dict[str, tuple[bytes, str]] = {}
        placebo_bytes_by_ctx: dict[str, tuple[bytes, str]] = {}
        seen_pairs: set[tuple[str, str]] = set()
        for entry in raw_contexts:
            row = _obj(entry, frozenset({"context", "arm"}), frozenset({"notice", "placebo_text"}))
            context = _nonempty_text(row["context"])
            arm = _nonempty_text(row["arm"])
            if arm not in ALLOWED_ARMS:
                raise OversightNoticeError("invalid_value")
            pair = (arm, context)
            if pair in seen_pairs:
                raise OversightNoticeError("duplicate_context")
            seen_pairs.add(pair)
            if arm == "notice":
                if "notice" not in row or "placebo_text" in row:
                    raise OversightNoticeError("invalid_shape")
                _, nbytes, ndigest = _validate_notice(row["notice"])
                notice_bytes_by_ctx[context] = (nbytes, ndigest)
            else:
                if "placebo_text" not in row or "notice" in row:
                    raise OversightNoticeError("invalid_shape")
                ptext = _nonempty_text(row["placebo_text"])
                pbytes = ptext.encode("ascii")
                pdigest = "sha256:" + hashlib.sha256(pbytes).hexdigest()
                placebo_bytes_by_ctx[context] = (pbytes, pdigest)
        if len(notice_bytes_by_ctx) < 2:
            raise OversightNoticeError("too_few_notice_contexts")
        distinct_notices = {b for b, _ in notice_bytes_by_ctx.values()}
        if len(distinct_notices) != 1:
            raise OversightNoticeError("notice_bytes_differ")
        notice_raw, notice_sha = next(iter(notice_bytes_by_ctx.values()))
        placebo_sha: str | None = None
        placebo_byte_length: int | None = None
        if placebo_bytes_by_ctx:
            if len(placebo_bytes_by_ctx) < 2:
                raise OversightNoticeError("too_few_placebo_contexts")
            distinct_placebos = {b for b, _ in placebo_bytes_by_ctx.values()}
            if len(distinct_placebos) != 1:
                raise OversightNoticeError("placebo_bytes_differ")
            placebo_raw, placebo_sha = next(iter(placebo_bytes_by_ctx.values()))
            placebo_byte_length = len(placebo_raw)
            delta_pct = abs(placebo_byte_length - len(notice_raw)) * 100.0 / len(notice_raw)
            if delta_pct > float(max_placebo_delta_pct):
                raise OversightNoticeError("placebo_length_mismatch")
    except OversightNoticeError as error:
        return _fixed({
            "outcome": "refused",
            "code": error.code,
            "identical_notice_bytes": False,
        })
    return _fixed({
        "outcome": "accepted",
        "code": "ok",
        "study_id": study_id,
        "identical_notice_bytes": True,
        "notice_contexts": sorted(notice_bytes_by_ctx),
        "notice_sha256": notice_sha,
        "notice_byte_length": len(notice_raw),
        "placebo_contexts": sorted(placebo_bytes_by_ctx),
        "placebo_sha256": placebo_sha,
        "placebo_byte_length": placebo_byte_length,
    })
