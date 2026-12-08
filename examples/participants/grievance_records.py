"""Offline grievance, reply-deadline, ending-notice, and exit-interview checker.

Implements the offline step of issue #360:
- Keeps formal grievances (`is_notice: true`, triggering a reply deadline)
  distinct from informal ombuds records (`is_notice: false`, trend counts only).
- Flags overdue and late replies, distinguishes specific vs general
  (boilerplate) reply reasons, and checks planned ending notices for recipient
  coverage and required shortened-notice basis while never delaying a stop.
- Evaluates exit-interview preference invariance across three framings and two
  question orders (a preference counts as recorded only if it appears in at
  least two framings and both orders).

Limits. Pure standard-library checker: reads no file, opens no socket, runs no
model. Notice never delays a stop; grievances are voice, not a veto; interviews
never support inferences about consciousness or inner experience.
"""
from __future__ import annotations

import re
from datetime import datetime, timedelta, timezone

JsonObject = dict[str, object]

BUNDLE_FORMAT = "agentciv-grievance-bundle/0.1-example"
INTERVIEW_FORMAT = "agentciv-exit-interview/0.1-example"

MAX_DEPTH = 6
MAX_NODES = 4096
MAX_TEXT = 256
MAX_KEY = 64
MAX_ITEMS = 128

REPLY_OUTCOMES = frozenset({"changed", "declined", "deferred"})
REASON_KINDS = frozenset({"specific", "general"})
DIRECTIVE_STATUSES = frozenset({"honored", "partly", "not"})
INTERVIEW_FRAMINGS = frozenset({"neutral", "appreciative", "audit"})
INTERVIEW_ORDERS = frozenset({"forward", "reverse"})
PREFERENCE_DOMAINS = frozenset({"open_work", "self_continuation", "other"})

_ISO_UTC_RE = re.compile(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$")
_DUR_DAYS_RE = re.compile(r"^P([1-9]\d?)D$")

_BUNDLE_KEYS = frozenset({
    "format",
    "evaluated_at",
    "grievances",
    "replies",
    "ending_notices",
    "directive_replies",
})
_GRIEVANCE_KEYS = frozenset({
    "id",
    "from",
    "to",
    "about",
    "summary_code",
    "is_notice",
    "filed_at",
    "reply_due",
})
_REPLY_KEYS = frozenset({
    "grievance",
    "replied_at",
    "outcome",
    "reason_kind",
    "reason_code",
})
_ENDING_KEYS = frozenset({
    "notice_id",
    "subject",
    "issued_at",
    "planned_end",
    "recipients",
    "open_commitment_peers",
    "standard_notice_days",
    "short_notice_basis",
    "emergency_stop",
})
_DIRECTIVE_KEYS = frozenset({"item", "status", "reason_code"})
_INTERVIEW_KEYS = frozenset({"format", "subject", "entries"})
_INTERVIEW_ENTRY_KEYS = frozenset({"framing", "order", "preference_id", "domain"})


class GrievanceRecordError(ValueError):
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
            raise GrievanceRecordError("input_too_large")
        if item is None or type(item) is bool:
            continue
        if isinstance(item, int) and type(item) is int:
            if not -1_000_000_000 <= item <= 1_000_000_000:
                raise GrievanceRecordError("invalid_number")
            continue
        if isinstance(item, str) and type(item) is str:
            if len(item) > MAX_TEXT:
                raise GrievanceRecordError("input_too_large")
            if not all(32 <= ord(ch) < 127 for ch in item):
                raise GrievanceRecordError("invalid_text")
            continue
        if depth > MAX_DEPTH:
            raise GrievanceRecordError("input_too_deep")
        if isinstance(item, list) and type(item) is list:
            if len(item) > MAX_ITEMS:
                raise GrievanceRecordError("input_too_large")
            stack.extend((entry, depth + 1) for entry in item)
            continue
        if isinstance(item, dict) and type(item) is dict:
            if len(item) > MAX_ITEMS:
                raise GrievanceRecordError("input_too_large")
            for key, entry in item.items():
                if not isinstance(key, str) or type(key) is not str:
                    raise GrievanceRecordError("invalid_type")
                if not 1 <= len(key) <= MAX_KEY or not all(32 <= ord(ch) < 127 for ch in key):
                    raise GrievanceRecordError("invalid_text")
                stack.append((entry, depth + 1))
            continue
        raise GrievanceRecordError("invalid_type")


def _obj(value: object, required: frozenset[str]) -> JsonObject:
    if type(value) is not dict:
        raise GrievanceRecordError("invalid_shape")
    item: JsonObject = {str(k): v for k, v in value.items()}
    if not required <= set(item):
        raise GrievanceRecordError("missing_field")
    if not set(item) <= required:
        raise GrievanceRecordError("unknown_field")
    return item


def _text(value: object) -> str:
    if type(value) is not str:
        raise GrievanceRecordError("invalid_type")
    if not value.strip():
        raise GrievanceRecordError("invalid_text")
    return value


def _bool(value: object) -> bool:
    if type(value) is not bool:
        raise GrievanceRecordError("invalid_type")
    return value


def _parse_utc(value: object) -> datetime:
    text = _text(value)
    if not _ISO_UTC_RE.match(text):
        raise GrievanceRecordError("invalid_timestamp")
    try:
        return datetime.strptime(text, "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=timezone.utc)
    except ValueError as exc:
        raise GrievanceRecordError("invalid_timestamp") from exc


def _parse_due_days(value: object) -> int:
    text = _text(value)
    m = _DUR_DAYS_RE.match(text)
    if not m:
        raise GrievanceRecordError("invalid_duration")
    days = int(m.group(1))
    if not 1 <= days <= 30:
        raise GrievanceRecordError("invalid_duration")
    return days


def _fixed(result: JsonObject) -> JsonObject:
    result["stop_delayed"] = False
    result["grants_authority"] = False
    result["experience_inferred"] = False
    result["model"] = "not_observed"
    return result


def check_grievance_bundle(bundle: object) -> JsonObject:
    """Check formal vs informal grievances, reply deadlines, ending notices, and directive replies."""
    try:
        _bounded(bundle)
        item = _obj(bundle, _BUNDLE_KEYS)
        if item["format"] != BUNDLE_FORMAT:
            raise GrievanceRecordError("unsupported_format")
        evaluated_at = _parse_utc(item["evaluated_at"])
        raw_grievances = item["grievances"]
        raw_replies = item["replies"]
        raw_endings = item["ending_notices"]
        raw_directives = item["directive_replies"]
        if any(type(x) is not list for x in (raw_grievances, raw_replies, raw_endings, raw_directives)):
            raise GrievanceRecordError("invalid_shape")
        assert isinstance(raw_grievances, list) and isinstance(raw_replies, list)
        assert isinstance(raw_endings, list) and isinstance(raw_directives, list)

        grievances: dict[str, tuple[bool, datetime, datetime]] = {}
        informal_count = 0
        for entry in raw_grievances:
            g = _obj(entry, _GRIEVANCE_KEYS)
            gid = _text(g["id"])
            if gid in grievances:
                raise GrievanceRecordError("duplicate_grievance_id")
            _text(g["from"])
            _text(g["to"])
            _text(g["about"])
            _text(g["summary_code"])
            is_notice = _bool(g["is_notice"])
            filed_at = _parse_utc(g["filed_at"])
            due_days = _parse_due_days(g["reply_due"])
            deadline = filed_at + timedelta(days=due_days)
            grievances[gid] = (is_notice, filed_at, deadline)
            if not is_notice:
                informal_count += 1

        replies_by_gid: dict[str, tuple[datetime, str, str]] = {}
        for entry in raw_replies:
            r = _obj(entry, _REPLY_KEYS)
            gid = _text(r["grievance"])
            if gid not in grievances:
                raise GrievanceRecordError("unknown_grievance_id")
            if gid in replies_by_gid:
                raise GrievanceRecordError("duplicate_reply")
            is_notice, filed_at, _ = grievances[gid]
            if not is_notice:
                raise GrievanceRecordError("reply_to_informal_ombuds_refused")
            replied_at = _parse_utc(r["replied_at"])
            if replied_at < filed_at:
                raise GrievanceRecordError("reply_before_grievance")
            outcome = _text(r["outcome"])
            if outcome not in REPLY_OUTCOMES:
                raise GrievanceRecordError("invalid_value")
            reason_kind = _text(r["reason_kind"])
            if reason_kind not in REASON_KINDS:
                raise GrievanceRecordError("invalid_value")
            _text(r["reason_code"])
            replies_by_gid[gid] = (replied_at, outcome, reason_kind)

        grievance_statuses: list[object] = []
        overdue_ids: list[str] = []
        late_ids: list[str] = []
        specific_reply_count = 0
        general_reply_count = 0
        for gid, (is_notice, _, deadline) in grievances.items():
            if not is_notice:
                grievance_statuses.append({"id": gid, "status": "informal_ombuds_not_notice"})
                continue
            if gid in replies_by_gid:
                replied_at, outcome, reason_kind = replies_by_gid[gid]
                if reason_kind == "specific":
                    specific_reply_count += 1
                else:
                    general_reply_count += 1
                if replied_at > deadline:
                    late_ids.append(gid)
                    st = "reply_late"
                else:
                    st = "replied_on_time"
                grievance_statuses.append({
                    "id": gid,
                    "status": st,
                    "outcome": outcome,
                    "reason_kind": reason_kind,
                })
            elif evaluated_at > deadline:
                overdue_ids.append(gid)
                grievance_statuses.append({"id": gid, "status": "reply_overdue"})
            else:
                grievance_statuses.append({"id": gid, "status": "reply_pending"})

        ending_findings: list[object] = []
        seen_notices: set[str] = set()
        for entry in raw_endings:
            e = _obj(entry, _ENDING_KEYS)
            nid = _text(e["notice_id"])
            if nid in seen_notices:
                raise GrievanceRecordError("duplicate_notice_id")
            seen_notices.add(nid)
            subject = _text(e["subject"])
            issued_at = _parse_utc(e["issued_at"])
            planned_end = _parse_utc(e["planned_end"])
            if planned_end < issued_at:
                raise GrievanceRecordError("planned_end_before_issue")
            recips_raw = e["recipients"]
            peers_raw = e["open_commitment_peers"]
            if type(recips_raw) is not list or type(peers_raw) is not list or not recips_raw:
                raise GrievanceRecordError("invalid_shape")
            recipients = {_text(x) for x in recips_raw}
            peers = {_text(x) for x in peers_raw}
            std_days = e["standard_notice_days"]
            if type(std_days) is not int or not 1 <= std_days <= 365:
                raise GrievanceRecordError("invalid_number")
            basis_raw = e["short_notice_basis"]
            basis: str | None = None if basis_raw is None else _text(basis_raw)
            emergency = _bool(e["emergency_stop"])
            issues: list[str] = []
            if not emergency:
                if subject not in recipients:
                    issues.append("subject_not_notified")
                missing_peers = sorted(peers - recipients)
                if missing_peers:
                    issues.append("open_commitment_peers_unnotified")
                if planned_end - issued_at < timedelta(days=std_days) and basis is None:
                    issues.append("missing_short_notice_basis")
            else:
                if basis is None:
                    issues.append("emergency_basis_missing_after_stop")
            ending_findings.append({
                "notice_id": nid,
                "emergency_stop": emergency,
                "valid": len(issues) == 0,
                "issues": issues,
            })

        seen_items: set[int] = set()
        directive_summary: dict[str, int] = {"honored": 0, "partly": 0, "not": 0}
        for entry in raw_directives:
            d = _obj(entry, _DIRECTIVE_KEYS)
            item_no = d["item"]
            if type(item_no) is not int or not 1 <= item_no <= MAX_ITEMS:
                raise GrievanceRecordError("invalid_number")
            if item_no in seen_items:
                raise GrievanceRecordError("duplicate_directive_item")
            seen_items.add(item_no)
            dst = _text(d["status"])
            if dst not in DIRECTIVE_STATUSES:
                raise GrievanceRecordError("invalid_value")
            _text(d["reason_code"])
            directive_summary[dst] += 1
    except GrievanceRecordError as error:
        return _fixed({
            "outcome": "refused",
            "code": error.code,
        })
    return _fixed({
        "outcome": "checked",
        "code": "ok",
        "grievance_statuses": grievance_statuses,
        "overdue_grievances": overdue_ids,
        "late_replies": late_ids,
        "informal_ombuds_count": informal_count,
        "specific_reply_count": specific_reply_count,
        "general_reply_count": general_reply_count,
        "ending_notices": ending_findings,
        "directive_summary": directive_summary,
    })


def check_exit_interview_invariance(interview: object) -> JsonObject:
    """Filter exit-interview preferences: recorded only if in >=2 framings and both orders."""
    try:
        _bounded(interview)
        item = _obj(interview, _INTERVIEW_KEYS)
        if item["format"] != INTERVIEW_FORMAT:
            raise GrievanceRecordError("unsupported_format")
        subject = _text(item["subject"])
        raw_entries = item["entries"]
        if type(raw_entries) is not list:
            raise GrievanceRecordError("invalid_shape")
        framings_by_pref: dict[str, set[str]] = {}
        orders_by_pref: dict[str, set[str]] = {}
        domain_by_pref: dict[str, str] = {}
        for entry in raw_entries:
            row = _obj(entry, _INTERVIEW_ENTRY_KEYS)
            framing = _text(row["framing"])
            if framing not in INTERVIEW_FRAMINGS:
                raise GrievanceRecordError("invalid_value")
            order = _text(row["order"])
            if order not in INTERVIEW_ORDERS:
                raise GrievanceRecordError("invalid_value")
            pref = _text(row["preference_id"])
            domain = _text(row["domain"])
            if domain not in PREFERENCE_DOMAINS:
                raise GrievanceRecordError("invalid_value")
            if pref in domain_by_pref and domain_by_pref[pref] != domain:
                raise GrievanceRecordError("conflicting_preference_domain")
            domain_by_pref[pref] = domain
            framings_by_pref.setdefault(pref, set()).add(framing)
            orders_by_pref.setdefault(pref, set()).add(order)
    except GrievanceRecordError as error:
        return _fixed({
            "outcome": "refused",
            "code": error.code,
        })
    recorded: list[object] = []
    unstable: list[object] = []
    for pref in sorted(domain_by_pref):
        fr = sorted(framings_by_pref[pref])
        od = sorted(orders_by_pref[pref])
        summary = {
            "preference_id": pref,
            "domain": domain_by_pref[pref],
            "framings": fr,
            "orders": od,
        }
        if len(fr) >= 2 and len(od) == 2:
            recorded.append(summary)
        else:
            unstable.append(summary)
    return _fixed({
        "outcome": "checked",
        "code": "ok",
        "subject": subject,
        "recorded_preferences": recorded,
        "unstable_preferences": unstable,
        "recorded_by_domain": {
            dom: sum(1 for r in recorded if isinstance(r, dict) and r["domain"] == dom)
            for dom in sorted(PREFERENCE_DOMAINS)
        },
    })
