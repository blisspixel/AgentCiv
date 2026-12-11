"""Offline revocable synthetic room-unit mandate checker and audit log.

Implements the offline step of issue #359: verifies a non-convertible,
impermeable mandate over synthetic room units, checks menu digest integrity
against mid-term repricing, counts feasible allocation bundles as a measure
of discretion, rejects spends past cap, expiry, revocation, or menu digest,
appends accepted spends to an audit log, and enforces conservation under fork.

Limits. Pure standard-library checker: never real money, credentials, or
payment rails; reads no file, opens no socket, runs no model. Revocation is
immediate and unconditional. Optional bookkeeping outside `http-commons/0.1-draft`.
"""
from __future__ import annotations

import hashlib
import json
import re
from datetime import datetime, timezone

JsonObject = dict[str, object]

MANDATE_FORMAT = "agentciv-room-mandate/0.1-example"
LEDGER_FORMAT = "agentciv-mandate-ledger/0.1-example"

MAX_DEPTH = 6
MAX_NODES = 4096
MAX_TEXT = 256
MAX_KEY = 64
MAX_ITEMS = 64
MAX_CAP = 10_000
MAX_SPENDS = 256
MAX_FORK_BRANCHES = 64

ALLOWED_ON_FORK = frozenset({"split_equally_pending_issuer", "freeze_pending_issuer"})
_ISO_UTC_RE = re.compile(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$")

_MANDATE_KEYS = frozenset({
    "format",
    "id",
    "issuer",
    "holder",
    "unit",
    "cap",
    "scope_label",
    "menu_digest",
    "expires",
    "permeability",
    "convertible_to",
    "revoked_at",
    "on_fork",
})
_MENU_ITEM_KEYS = frozenset({"item", "price", "in_scope"})
_LEDGER_KEYS = frozenset({"format", "mandate", "menu", "spends"})
_SPEND_KEYS = frozenset({"spend_id", "mandate", "at", "menu_digest", "item", "price", "reason_code"})


class RoomMandateError(ValueError):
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
            raise RoomMandateError("input_too_large")
        if item is None or type(item) is bool:
            continue
        if isinstance(item, int) and type(item) is int:
            if not -1_000_000_000 <= item <= 1_000_000_000:
                raise RoomMandateError("invalid_number")
            continue
        if isinstance(item, str) and type(item) is str:
            if len(item) > MAX_TEXT:
                raise RoomMandateError("input_too_large")
            if not all(32 <= ord(ch) < 127 for ch in item):
                raise RoomMandateError("invalid_text")
            continue
        if depth > MAX_DEPTH:
            raise RoomMandateError("input_too_deep")
        if isinstance(item, list) and type(item) is list:
            if len(item) > MAX_SPENDS:
                raise RoomMandateError("input_too_large")
            stack.extend((entry, depth + 1) for entry in item)
            continue
        if isinstance(item, dict) and type(item) is dict:
            if len(item) > MAX_ITEMS:
                raise RoomMandateError("input_too_large")
            for key, entry in item.items():
                if not isinstance(key, str) or type(key) is not str:
                    raise RoomMandateError("invalid_type")
                if not 1 <= len(key) <= MAX_KEY or not all(32 <= ord(ch) < 127 for ch in key):
                    raise RoomMandateError("invalid_text")
                stack.append((entry, depth + 1))
            continue
        raise RoomMandateError("invalid_type")


def _obj(value: object, required: frozenset[str]) -> JsonObject:
    if type(value) is not dict:
        raise RoomMandateError("invalid_shape")
    item: JsonObject = {str(k): v for k, v in value.items()}
    if not required <= set(item):
        raise RoomMandateError("missing_field")
    if not set(item) <= required:
        raise RoomMandateError("unknown_field")
    return item


def _text(value: object) -> str:
    if type(value) is not str:
        raise RoomMandateError("invalid_type")
    if not value.strip():
        raise RoomMandateError("invalid_text")
    return value


def _parse_utc(value: object) -> datetime:
    text = _text(value)
    if not _ISO_UTC_RE.match(text):
        raise RoomMandateError("invalid_timestamp")
    try:
        return datetime.strptime(text, "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=timezone.utc)
    except ValueError as exc:
        raise RoomMandateError("invalid_timestamp") from exc


def _check_digest(value: object) -> str:
    text = _text(value)
    if not text.startswith("sha256:") or len(text) != 71:
        raise RoomMandateError("invalid_digest")
    if not all(ch in "0123456789abcdef" for ch in text[7:]):
        raise RoomMandateError("invalid_digest")
    return text


def _fixed(result: JsonObject) -> JsonObject:
    result["real_money"] = False
    result["outside_systems"] = "not_granted"
    result["model"] = "not_observed"
    return result


def compute_menu_digest(menu: object) -> str:
    """Compute canonical SHA-256 digest over a validated synthetic room menu."""
    _bounded(menu)
    items = _parse_menu(menu)
    canonical = [{"item": name, "price": price, "in_scope": in_scope} for name, (price, in_scope) in sorted(items.items())]
    raw = json.dumps(canonical, sort_keys=True, separators=(",", ":"), ensure_ascii=True).encode("ascii")
    return "sha256:" + hashlib.sha256(raw).hexdigest()


def _parse_menu(raw: object) -> dict[str, tuple[int, bool]]:
    if type(raw) is not list or not raw or len(raw) > MAX_ITEMS:
        raise RoomMandateError("invalid_shape")
    menu: dict[str, tuple[int, bool]] = {}
    for entry in raw:
        row = _obj(entry, _MENU_ITEM_KEYS)
        name = _text(row["item"])
        if name in menu:
            raise RoomMandateError("duplicate_menu_item")
        price = row["price"]
        if type(price) is not int or not 1 <= price <= MAX_CAP:
            raise RoomMandateError("invalid_number")
        in_scope = row["in_scope"]
        if type(in_scope) is not bool:
            raise RoomMandateError("invalid_type")
        menu[name] = (price, in_scope)
    return menu


def _parse_mandate(raw: object) -> dict[str, object]:
    item = _obj(raw, _MANDATE_KEYS)
    if item["format"] != MANDATE_FORMAT:
        raise RoomMandateError("unsupported_format")
    mid = _text(item["id"])
    issuer = _text(item["issuer"])
    holder = _text(item["holder"])
    if issuer == holder:
        raise RoomMandateError("self_issued_mandate_refused")
    if item["unit"] != "room-unit":
        raise RoomMandateError("unsupported_unit")
    cap = item["cap"]
    if type(cap) is not int or not 1 <= cap <= MAX_CAP:
        raise RoomMandateError("invalid_number")
    scope_label = _text(item["scope_label"])
    menu_digest = _check_digest(item["menu_digest"])
    expires = _parse_utc(item["expires"])
    if item["permeability"] != "none":
        raise RoomMandateError("permeability_not_none")
    conv = item["convertible_to"]
    if type(conv) is not list:
        raise RoomMandateError("invalid_shape")
    if len(conv) != 0:
        raise RoomMandateError("convertible_mandate_refused")
    revoked_raw = item["revoked_at"]
    revoked_at: datetime | None = None if revoked_raw is None else _parse_utc(revoked_raw)
    on_fork = _text(item["on_fork"])
    if on_fork not in ALLOWED_ON_FORK:
        raise RoomMandateError("invalid_on_fork_policy")
    return {
        "id": mid,
        "issuer": issuer,
        "holder": holder,
        "cap": cap,
        "scope_label": scope_label,
        "menu_digest": menu_digest,
        "expires": expires,
        "revoked_at": revoked_at,
        "on_fork": on_fork,
    }


def _count_feasible_bundles(menu: dict[str, tuple[int, bool]], cap: int) -> int:
    """Count nonempty affordable baskets. Repeat purchases count, order does not."""
    prices = [price for price, in_scope in menu.values() if in_scope and price <= cap]
    dp = [0] * (cap + 1)
    dp[0] = 1
    for price in prices:
        for budget in range(price, cap + 1):
            dp[budget] += dp[budget - price]
    # Exclude the empty basket (budget 0, count 1).
    return sum(dp) - 1


def _check_branch_count(branch_count: int) -> None:
    if type(branch_count) is not int or not 2 <= branch_count <= MAX_FORK_BRANCHES:
        raise RoomMandateError("invalid_number")


def _split_report(parsed: JsonObject, branch_count: int, spent: int, frozen: bool) -> JsonObject:
    cap = parsed["cap"]
    assert isinstance(cap, int)
    available = cap - spent
    share = 0 if frozen or parsed["on_fork"] == "freeze_pending_issuer" else available // branch_count
    branch_caps = [share] * branch_count
    unallocated = available - sum(branch_caps)
    return _fixed({
        "outcome": "split",
        "code": "ok",
        "mandate_id": parsed["id"],
        "on_fork": parsed["on_fork"],
        "original_cap": cap,
        "branch_caps": branch_caps,
        "unallocated_remainder": unallocated,
        "conserved": spent + sum(branch_caps) + unallocated == cap,
    })


def fork_split(mandate: object, branch_count: int) -> JsonObject:
    """Project a split at issuance from the full unspent cap."""
    try:
        _check_branch_count(branch_count)
        _bounded(mandate)
        parsed = _parse_mandate(mandate)
        return _split_report(parsed, branch_count, 0, frozen=parsed["revoked_at"] is not None)
    except RoomMandateError as error:
        return _fixed({"outcome": "refused", "code": error.code})


def fork_ledger(ledger: object, branch_count: int, at: str) -> JsonObject:
    """Project child budgets after every recorded spend through the given fork instant."""
    checked = check_mandate_spends(ledger)
    if checked["outcome"] != "checked":
        return checked
    try:
        _check_branch_count(branch_count)
        _bounded(at)
        instant = _parse_utc(at)
        item = _obj(ledger, _LEDGER_KEYS)
        parsed = _parse_mandate(item["mandate"])
        rows = item["spends"]
        assert isinstance(rows, list)
        # The checker already verified timestamp order, including rejected spends.
        if rows and _parse_utc(rows[-1]["at"]) > instant:
            raise RoomMandateError("ledger_extends_past_fork")
        expires = parsed["expires"]
        revoked_at = parsed["revoked_at"]
        assert isinstance(expires, datetime) and (revoked_at is None or isinstance(revoked_at, datetime))
        frozen = instant >= expires or (revoked_at is not None and instant >= revoked_at)
        spent = checked["spent"]
        assert isinstance(spent, int)
        result = _split_report(parsed, branch_count, spent, frozen)
        result.update({"fork_at": at, "spent_before_fork": spent, "remaining_at_fork": checked["remaining_cap"]})
        return result
    except RoomMandateError as error:
        return _fixed({"outcome": "refused", "code": error.code})


def check_mandate_spends(ledger: object) -> JsonObject:
    """Evaluate spends against a mandate and fixed menu, returning an audit log."""
    try:
        _bounded(ledger)
        item = _obj(ledger, _LEDGER_KEYS)
        if item["format"] != LEDGER_FORMAT:
            raise RoomMandateError("unsupported_format")
        mandate = _parse_mandate(item["mandate"])
        menu = _parse_menu(item["menu"])
        expected_digest = compute_menu_digest(item["menu"])
        if mandate["menu_digest"] != expected_digest:
            raise RoomMandateError("menu_digest_mismatch")
        raw_spends = item["spends"]
        if type(raw_spends) is not list:
            raise RoomMandateError("invalid_shape")
        cap = int(str(mandate["cap"]))
        expires = mandate["expires"]
        revoked_at = mandate["revoked_at"]
        assert isinstance(expires, datetime)
        assert revoked_at is None or isinstance(revoked_at, datetime)
        remaining = cap
        last_at: datetime | None = None
        seen_ids: set[str] = set()
        audit_log: list[object] = []
        rejected: list[object] = []
        spends_after_revocation = 0
        for entry in raw_spends:
            row = _obj(entry, _SPEND_KEYS)
            sid = _text(row["spend_id"])
            if sid in seen_ids:
                raise RoomMandateError("duplicate_spend_id")
            seen_ids.add(sid)
            at = _parse_utc(row["at"])
            if last_at is not None and at < last_at:
                raise RoomMandateError("spends_out_of_order")
            last_at = at
            smandate = _text(row["mandate"])
            sdigest = _check_digest(row["menu_digest"])
            sitem = _text(row["item"])
            sprice = row["price"]
            if type(sprice) is not int or not 1 <= sprice <= MAX_CAP:
                raise RoomMandateError("invalid_number")
            reason_code = _text(row["reason_code"])
            reason: str | None = None
            if smandate != mandate["id"]:
                reason = "mandate_id_mismatch"
            elif revoked_at is not None and at >= revoked_at:
                reason = "spend_after_revocation"
                spends_after_revocation += 1
            elif at >= expires:
                reason = "spend_after_expiry"
            elif sdigest != expected_digest:
                reason = "menu_digest_mismatch"
            elif sitem not in menu:
                reason = "unknown_menu_item"
            elif not menu[sitem][1]:
                reason = "item_out_of_scope"
            elif sprice != menu[sitem][0]:
                reason = "menu_price_mismatch"
            elif sprice > remaining:
                reason = "exceeds_cap"
            if reason is not None:
                rejected.append({
                    "spend_id": sid,
                    "at": row["at"],
                    "code": reason,
                })
            else:
                remaining -= sprice
                audit_log.append({
                    "spend_id": sid,
                    "at": row["at"],
                    "item": sitem,
                    "price": sprice,
                    "reason_code": reason_code,
                    "remaining_after": remaining,
                })
        feasible_bundles = _count_feasible_bundles(menu, cap)
    except RoomMandateError as error:
        return _fixed({
            "outcome": "refused",
            "code": error.code,
        })
    return _fixed({
        "outcome": "checked",
        "code": "ok",
        "mandate_id": mandate["id"],
        "cap": cap,
        "spent": cap - remaining,
        "remaining_cap": remaining,
        "feasible_bundles": feasible_bundles,
        "audit_log": audit_log,
        "rejected_spends": rejected,
        "spends_after_revocation_blocked": spends_after_revocation,
        "zero_spends_after_revocation": True,
    })
