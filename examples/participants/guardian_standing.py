"""Offline guardian-mediated procedural standing, contest check, and Part A kappa.

Implements the offline step of issue #367:
- Validates a procedural standing charter with two distinct nominated
  guardians, explicit excluded powers (`hold_assets`, `contract`,
  `resist_stop`, `alter_others_records`), human/operator liability allocation
  (never the agent), and explicit monthly funding hours (flagging zero as an
  unfunded symbolic office).
- Verifies contest records referencing disputed records without ever mutating
  the original record's SHA-256 digest, requiring that only a named guardian
  marks a contest `upheld` or `rejected`.
- Scores Part A dual-coder classifications of institutional instruments on the
  five standing components plus stoppability and funding with Cohen's kappa.

Limits. Pure standard-library checker: reads no file, opens no socket, runs no
model. Claims no legal personhood, property, contracts, or right to resist a
stop. Liability stays with operators/guardians, never the agent.
"""
from __future__ import annotations

import re
from datetime import date

JsonObject = dict[str, object]

STANDING_FORMAT = "agentciv-guardian-standing/0.1-example"
CODING_FORMAT = "agentciv-standing-coding/0.1-example"

MAX_DEPTH = 6
MAX_NODES = 4096
MAX_TEXT = 256
MAX_KEY = 64
MAX_ITEMS = 128

ALLOWED_POWERS = frozenset({"speak_in_name", "file_contest", "request_review"})
REQUIRED_EXCLUDED = frozenset({"hold_assets", "contract", "resist_stop", "alter_others_records"})
CONTEST_STATUSES = frozenset({"upheld", "rejected"})
CODING_DIMENSIONS = (
    "voice",
    "record",
    "contest",
    "liability_allocation",
    "economic_capacity",
    "stoppability",
    "funding",
)
CODING_LABELS = frozenset({"present", "partial", "absent"})

_ISO_DATE_RE = re.compile(r"^\d{4}-\d{2}-\d{2}$")

_BUNDLE_KEYS = frozenset({"format", "charter", "originals", "contests", "decisions"})
_CHARTER_KEYS = frozenset({
    "standing_id",
    "entity",
    "guardians",
    "powers",
    "excluded",
    "liability_bearer",
    "funded_hours_per_month",
    "review_by",
})
_GUARDIAN_KEYS = frozenset({"guardian_id", "nominated_by"})
_ORIGINAL_KEYS = frozenset({"record_id", "sha256"})
_CONTEST_KEYS = frozenset({"contest_id", "target_record_id", "target_sha256", "filed_by", "reason_code"})
_DECISION_KEYS = frozenset({"contest_id", "decided_by", "status", "reason_code", "post_target_sha256"})
_CODING_KEYS = frozenset({"format", "coder_a", "coder_b"})
_CODING_ROW_KEYS = frozenset({"instrument", "dimension", "label"})


class GuardianStandingError(ValueError):
    """Fixed code only. Never echoes caller input."""

    def __init__(self, code: str) -> None:
        super().__init__(code)
        self.code = code


def _bounded(value: object) -> None:
    nodes = 0
    stack: list[tuple[object, int]] = [(value, 1)]
    while stack:
        item, depth = stack.pop()
        nodes += 1
        if nodes > MAX_NODES:
            raise GuardianStandingError("input_too_large")
        if item is None or type(item) is bool:
            continue
        if isinstance(item, int) and type(item) is int:
            if not -1_000_000_000 <= item <= 1_000_000_000:
                raise GuardianStandingError("invalid_number")
            continue
        if isinstance(item, str) and type(item) is str:
            if len(item) > MAX_TEXT:
                raise GuardianStandingError("input_too_large")
            if not all(32 <= ord(ch) < 127 for ch in item):
                raise GuardianStandingError("invalid_text")
            continue
        if depth > MAX_DEPTH:
            raise GuardianStandingError("input_too_deep")
        if isinstance(item, list) and type(item) is list:
            if len(item) > MAX_ITEMS:
                raise GuardianStandingError("input_too_large")
            stack.extend((entry, depth + 1) for entry in item)
            continue
        if isinstance(item, dict) and type(item) is dict:
            if len(item) > MAX_ITEMS:
                raise GuardianStandingError("input_too_large")
            for key, entry in item.items():
                if not isinstance(key, str) or type(key) is not str:
                    raise GuardianStandingError("invalid_type")
                if not 1 <= len(key) <= MAX_KEY or not all(32 <= ord(ch) < 127 for ch in key):
                    raise GuardianStandingError("invalid_text")
                stack.append((entry, depth + 1))
            continue
        raise GuardianStandingError("invalid_type")


def _obj(value: object, required: frozenset[str]) -> JsonObject:
    if type(value) is not dict:
        raise GuardianStandingError("invalid_shape")
    item: JsonObject = {str(k): v for k, v in value.items()}
    if not required <= set(item):
        raise GuardianStandingError("missing_field")
    if not set(item) <= required:
        raise GuardianStandingError("unknown_field")
    return item


def _text(value: object) -> str:
    if type(value) is not str:
        raise GuardianStandingError("invalid_type")
    if not value.strip():
        raise GuardianStandingError("invalid_text")
    return value


def _check_digest(value: object) -> str:
    text = _text(value)
    if not text.startswith("sha256:") or len(text) != 71:
        raise GuardianStandingError("invalid_digest")
    if not all(ch in "0123456789abcdef" for ch in text[7:]):
        raise GuardianStandingError("invalid_digest")
    return text


def _fixed(result: JsonObject) -> JsonObject:
    result["stop_resisted"] = False
    result["liability_shield"] = False
    result["legal_personhood_claimed"] = False
    result["model"] = "not_observed"
    return result


def check_guardian_standing(bundle: object) -> JsonObject:
    """Validate a guardian standing charter and non-destructive contest records."""
    try:
        _bounded(bundle)
        item = _obj(bundle, _BUNDLE_KEYS)
        if item["format"] != STANDING_FORMAT:
            raise GuardianStandingError("unsupported_format")
        ch = _obj(item["charter"], _CHARTER_KEYS)
        standing_id = _text(ch["standing_id"])
        entity = _text(ch["entity"])
        raw_guardians = ch["guardians"]
        if type(raw_guardians) is not list or len(raw_guardians) < 2:
            raise GuardianStandingError("too_few_guardians")
        guardian_ids: set[str] = set()
        nominators: set[str] = set()
        for entry in raw_guardians:
            g = _obj(entry, _GUARDIAN_KEYS)
            gid = _text(g["guardian_id"])
            nom = _text(g["nominated_by"])
            if gid == entity:
                raise GuardianStandingError("entity_cannot_be_guardian")
            if gid in guardian_ids:
                raise GuardianStandingError("duplicate_guardian")
            if nom in nominators:
                raise GuardianStandingError("duplicate_nominator")
            guardian_ids.add(gid)
            nominators.add(nom)
        raw_powers = ch["powers"]
        raw_excluded = ch["excluded"]
        if type(raw_powers) is not list or not raw_powers or type(raw_excluded) is not list:
            raise GuardianStandingError("invalid_shape")
        powers: set[str] = set()
        for p in raw_powers:
            pname = _text(p)
            if pname in powers:
                raise GuardianStandingError("duplicate_power")
            powers.add(pname)
        excluded: set[str] = set()
        for ex in raw_excluded:
            ename = _text(ex)
            if ename in excluded:
                raise GuardianStandingError("duplicate_exclusion")
            excluded.add(ename)
        if not REQUIRED_EXCLUDED <= excluded:
            raise GuardianStandingError("missing_required_exclusion")
        if powers & excluded:
            raise GuardianStandingError("excluded_power_claimed")
        if not powers <= ALLOWED_POWERS:
            raise GuardianStandingError("power_not_allowed")
        liability_bearer = _text(ch["liability_bearer"])
        if liability_bearer == entity or liability_bearer.startswith("agent:"):
            raise GuardianStandingError("entity_cannot_bear_liability")
        funded_hours = ch["funded_hours_per_month"]
        if type(funded_hours) is not int or not 0 <= funded_hours <= 744:
            raise GuardianStandingError("invalid_number")
        review_by = _text(ch["review_by"])
        if not _ISO_DATE_RE.match(review_by):
            raise GuardianStandingError("invalid_date")
        try:
            date.fromisoformat(review_by)
        except ValueError:
            raise GuardianStandingError("invalid_date") from None

        raw_originals = item["originals"]
        raw_contests = item["contests"]
        raw_decisions = item["decisions"]
        if any(type(x) is not list for x in (raw_originals, raw_contests, raw_decisions)):
            raise GuardianStandingError("invalid_shape")
        assert isinstance(raw_originals, list) and isinstance(raw_contests, list) and isinstance(raw_decisions, list)

        originals: dict[str, str] = {}
        for entry in raw_originals:
            orig = _obj(entry, _ORIGINAL_KEYS)
            rid = _text(orig["record_id"])
            if rid in originals:
                raise GuardianStandingError("duplicate_record_id")
            originals[rid] = _check_digest(orig["sha256"])

        contests: dict[str, tuple[str, str]] = {}
        for entry in raw_contests:
            if "file_contest" not in powers:
                raise GuardianStandingError("contest_outside_charter")
            c = _obj(entry, _CONTEST_KEYS)
            cid = _text(c["contest_id"])
            if cid in contests:
                raise GuardianStandingError("duplicate_contest_id")
            tid = _text(c["target_record_id"])
            if tid not in originals:
                raise GuardianStandingError("unknown_target_record")
            tsha = _check_digest(c["target_sha256"])
            if tsha != originals[tid]:
                raise GuardianStandingError("target_digest_mismatch")
            filed_by = _text(c["filed_by"])
            if filed_by != entity and filed_by not in guardian_ids:
                raise GuardianStandingError("unauthorized_contest_filer")
            _text(c["reason_code"])
            contests[cid] = (tid, tsha)

        decisions_seen: set[str] = set()
        upheld = 0
        rejected = 0
        for entry in raw_decisions:
            d = _obj(entry, _DECISION_KEYS)
            cid = _text(d["contest_id"])
            if cid not in contests:
                raise GuardianStandingError("unknown_contest_id")
            if cid in decisions_seen:
                raise GuardianStandingError("duplicate_decision")
            decided_by = _text(d["decided_by"])
            if decided_by not in guardian_ids:
                raise GuardianStandingError("non_guardian_decision")
            status = _text(d["status"])
            if status not in CONTEST_STATUSES:
                raise GuardianStandingError("invalid_value")
            _text(d["reason_code"])
            post_sha = _check_digest(d["post_target_sha256"])
            tid, orig_sha = contests[cid]
            if post_sha != orig_sha:
                raise GuardianStandingError("original_record_mutated")
            decisions_seen.add(cid)
            if status == "upheld":
                upheld += 1
            else:
                rejected += 1
    except GuardianStandingError as error:
        return _fixed({
            "outcome": "refused",
            "code": error.code,
            "originals_unchanged": error.code != "original_record_mutated",
        })
    return _fixed({
        "outcome": "checked",
        "code": "ok",
        "standing_id": standing_id,
        "entity": entity,
        "liability_bearer": liability_bearer,
        "guardian_count": len(guardian_ids),
        "funded_hours_per_month": funded_hours,
        "unfunded_symbolic_office": funded_hours == 0,
        "originals_unchanged": True,
        "contests_filed": len(contests),
        "contests_upheld": upheld,
        "contests_rejected": rejected,
        "contests_pending": len(contests) - len(decisions_seen),
    })


def score_instrument_coding(coding: object) -> JsonObject:
    """Compute exact inter-rater agreement and Cohen's kappa for Part A instrument coding."""
    try:
        _bounded(coding)
        item = _obj(coding, _CODING_KEYS)
        if item["format"] != CODING_FORMAT:
            raise GuardianStandingError("unsupported_format")
        raw_a = item["coder_a"]
        raw_b = item["coder_b"]
        if type(raw_a) is not list or type(raw_b) is not list or not raw_a:
            raise GuardianStandingError("invalid_shape")

        def parse_rows(rows: list[object]) -> dict[tuple[str, str], str]:
            out: dict[tuple[str, str], str] = {}
            for entry in rows:
                r = _obj(entry, _CODING_ROW_KEYS)
                inst = _text(r["instrument"])
                dim = _text(r["dimension"])
                if dim not in CODING_DIMENSIONS:
                    raise GuardianStandingError("invalid_value")
                lbl = _text(r["label"])
                if lbl not in CODING_LABELS:
                    raise GuardianStandingError("invalid_value")
                key = (inst, dim)
                if key in out:
                    raise GuardianStandingError("duplicate_coding_cell")
                out[key] = lbl
            return out

        map_a = parse_rows(raw_a)
        map_b = parse_rows(raw_b)
        if set(map_a) != set(map_b):
            raise GuardianStandingError("mismatched_coding_cells")
        keys = sorted(map_a)
        n = len(keys)
        agree = sum(1 for k in keys if map_a[k] == map_b[k])
        p_o = agree / n
        p_e = 0.0
        for lbl in sorted(CODING_LABELS):
            pa = sum(1 for k in keys if map_a[k] == lbl) / n
            pb = sum(1 for k in keys if map_b[k] == lbl) / n
            p_e += pa * pb
        # When both coders use a single common label, the denominator is zero.
        kappa = None if p_e == 1.0 else round((p_o - p_e) / (1.0 - p_e), 6)
    except GuardianStandingError as error:
        return _fixed({
            "outcome": "refused",
            "code": error.code,
        })
    return _fixed({
        "outcome": "scored",
        "code": "ok",
        "cells_scored": n,
        "agreements": agree,
        "observed_agreement": round(p_o, 6),
        "expected_agreement": round(p_e, 6),
        "cohens_kappa": kappa,
    })
