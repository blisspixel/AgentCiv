"""Bounded ordered change stream (`events.changes`, `GET /changes`) client (`#539`).

Fetches discovery anonymously without sending credentials, reads bounded change
pages with `Cache-Control: no-store`, validates entries against the draft change
page and event rules, and preserves exact original UTF-8 event JSON spans.
Loops back only to loopback HTTP/HTTPS origins with the Python standard library.
"""

from __future__ import annotations

import argparse
from collections.abc import Mapping
from dataclasses import dataclass, field
from datetime import datetime
from decimal import Decimal
import email.message
import http.client
import json
from pathlib import Path
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

from loopback import DeferredHTTPSHandler, loopback_origin, require_loopback

PROTOCOL_VERSION = "0.1-draft"
PROFILE = "http-commons/0.1-draft"
MAX_INPUT_BYTES = 16 * 1024 * 1024
MAX_CURSOR_BYTES = 8192

TOMBSTONE_CHANGES = frozenset({"withdrawn", "redacted"})
ALL_CHANGES = frozenset({"recorded", "withdrawn", "redacted"})

JsonObject = dict[str, object]


class ChangeStreamError(RuntimeError):
    """Fixed low-detail failure code matching `agentciv-reader changes`."""

    def __init__(self, code: str) -> None:
        super().__init__(code)
        self.code = code


@dataclass(frozen=True)
class Budgets:
    max_pages: int = 32
    max_events: int = 10_000
    max_response_bytes: int = 1_048_576
    max_record_bytes: int = 65_536
    max_total_bytes: int = 8_388_608
    seconds: int = 30

    def validate(self) -> None:
        values = (
            self.max_pages,
            self.max_events,
            self.max_response_bytes,
            self.max_record_bytes,
            self.max_total_bytes,
            self.seconds,
        )
        if any(value < 1 or isinstance(value, bool) for value in values):
            raise ChangeStreamError("invalid_budgets")
        if self.max_record_bytes > self.max_response_bytes or self.max_response_bytes > self.max_total_bytes:
            raise ChangeStreamError("invalid_budgets")


@dataclass(frozen=True)
class Config:
    origin: str
    token: str
    world: str
    traversal: str = "all"
    budgets: Budgets = field(default_factory=Budgets)

    def validate(self) -> str:
        try:
            origin = loopback_origin(self.origin)
        except ValueError as error:
            raise ChangeStreamError("invalid_origin") from error
        parsed = urllib.parse.urlsplit(origin)
        if parsed.username or parsed.password or parsed.fragment or parsed.path not in ("", "/"):
            raise ChangeStreamError("invalid_origin")
        if not self.world or len(self.world.encode("utf-8")) > 256 or _has_control(self.world):
            raise ChangeStreamError("invalid_world")
        if not self.token or any(ch.isspace() or ord(ch) < 32 or ord(ch) == 127 for ch in self.token):
            raise ChangeStreamError("invalid_token")
        if self.traversal not in ("all", "first_page"):
            raise ChangeStreamError("invalid_traversal")
        self.budgets.validate()
        return origin.rstrip("/")


class _RefuseRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(
        self,
        req: urllib.request.Request,
        fp: object,
        code: int,
        msg: str,
        headers: http.client.HTTPMessage,
        newurl: str,
    ) -> urllib.request.Request | None:
        raise ChangeStreamError("http")


def _has_control(value: str) -> bool:
    return any(ord(ch) < 32 or ord(ch) == 127 for ch in value)


def _valid_cursor(value: object) -> str | None:
    if not isinstance(value, str) or not value or len(value.encode("utf-8")) > MAX_CURSOR_BYTES:
        return None
    if _has_control(value):
        return None
    return value


def _valid_timestamp(value: object) -> bool:
    if not isinstance(value, str) or not value or "T" not in value:
        return False
    normalized = value[:-1] + "+00:00" if value.endswith("Z") else value
    try:
        parsed = datetime.fromisoformat(normalized)
    except ValueError:
        return False
    return parsed.tzinfo is not None


def _exact_uint(value: object) -> int | None:
    if isinstance(value, bool):
        return None
    if isinstance(value, int):
        return value if 0 <= value <= 9_007_199_254_740_991 else None
    if isinstance(value, Decimal):
        if not value.is_finite() or value < 0 or value != int(value):
            return None
        integer = int(value)
        return integer if 0 <= integer <= 9_007_199_254_740_991 else None
    return None


def _loads_strict(raw: str, error_code: str = "invalid_json") -> object:
    def no_dups(pairs: list[tuple[str, object]]) -> dict[str, object]:
        result: dict[str, object] = {}
        for key, item in pairs:
            if key in result:
                raise ChangeStreamError(error_code)
            result[key] = item
        return result

    def reject_constant(_token: str) -> object:
        raise ChangeStreamError(error_code)

    try:
        return json.loads(
            raw,
            object_pairs_hook=no_dups,
            parse_float=Decimal,
            parse_constant=reject_constant,
        )
    except ChangeStreamError:
        raise
    except (ValueError, RecursionError) as error:
        raise ChangeStreamError(error_code) from error


def _as_object(value: object, error_code: str) -> JsonObject:
    if not isinstance(value, dict) or not all(isinstance(key, str) for key in value):
        raise ChangeStreamError(error_code)
    return {str(key): item for key, item in value.items()}


def _contains_secret(raw: str, value: object, secret: str) -> bool:
    if secret in raw:
        return True
    stack: list[object] = [value]
    while stack:
        current = stack.pop()
        if isinstance(current, str):
            if secret in current:
                return True
        elif isinstance(current, list):
            stack.extend(current)
        elif isinstance(current, dict):
            for key, item in current.items():
                if isinstance(key, str) and secret in key:
                    return True
                stack.append(item)
    return False


def _same_origin(origin: str, target: str) -> bool:
    left = urllib.parse.urlsplit(origin)
    right = urllib.parse.urlsplit(target)
    return (left.scheme, left.hostname, left.port) == (right.scheme, right.hostname, right.port)


def _validate_endpoint(target: object, origin: str) -> str:
    if not isinstance(target, str) or not target or len(target) > 8192 or _has_control(target):
        raise ChangeStreamError("invalid_endpoint")
    if "#" in target or "\\" in target:
        raise ChangeStreamError("invalid_endpoint")
    try:
        require_loopback(target)
    except ValueError as error:
        raise ChangeStreamError("invalid_endpoint") from error
    if not _same_origin(origin, target):
        raise ChangeStreamError("invalid_endpoint")
    parts = urllib.parse.urlsplit(target)
    if parts.path.startswith("//") or parts.username or parts.password:
        raise ChangeStreamError("invalid_endpoint")
    return target


def _has_no_store(headers: Mapping[str, str] | email.message.Message) -> bool:
    values: list[str]
    if isinstance(headers, email.message.Message):
        values = headers.get_all("Cache-Control") or []
    else:
        values = [value for key, value in headers.items() if key.lower() == "cache-control"]
    tokens = {
        directive.strip().lower()
        for header in values
        for directive in header.split(",")
        if directive.strip()
    }
    return "no-store" in tokens


def _fetch_http(
    url: str,
    *,
    token: str | None,
    deadline: float,
    limit_bytes: int,
    restricted: bool,
    problem_statuses: tuple[int, ...],
) -> tuple[int, bytes]:
    remaining = deadline - time.monotonic()
    if remaining <= 0:
        raise ChangeStreamError("timeout")
    require_loopback(url)
    request = urllib.request.Request(url, method="GET")
    request.add_header("Accept", "application/json")
    request.add_header("User-Agent", "agentciv-change-stream-python")
    if token is not None:
        request.add_header("Authorization", f"Bearer {token}")
    opener = urllib.request.build_opener(
        urllib.request.ProxyHandler({}),
        _RefuseRedirect,
        DeferredHTTPSHandler,
    )
    status: int
    headers: email.message.Message
    data: bytes
    try:
        with opener.open(request, timeout=remaining) as response:
            status = int(response.status)
            headers = response.headers
            data = response.read(limit_bytes + 1)
    except ChangeStreamError:
        raise
    except urllib.error.HTTPError as error:
        try:
            status = int(error.code)
            headers = error.headers
            if status in (401, 403, *problem_statuses):
                # Discard untrusted error payload after bounding read so hostile problem JSON cannot expand memory.
                _ = error.read(min(limit_bytes, 65_536))
                return status, b""
            raise ChangeStreamError("http") from error
        finally:
            error.close()
    except urllib.error.URLError as error:
        reason = error.reason
        if isinstance(reason, TimeoutError):
            raise ChangeStreamError("timeout") from error
        raise ChangeStreamError("transport") from error
    except TimeoutError as error:
        raise ChangeStreamError("timeout") from error
    except OSError as error:
        raise ChangeStreamError("transport") from error

    if len(data) > limit_bytes:
        raise ChangeStreamError("response_limit")
    if time.monotonic() >= deadline:
        raise ChangeStreamError("timeout")
    if restricted and not _has_no_store(headers):
        raise ChangeStreamError("cache_control")
    if status != 200:
        if status in (401, 403, *problem_statuses):
            return status, data
        raise ChangeStreamError("http")
    return status, data


def _skip_ws(raw: str, pos: int) -> int:
    length = len(raw)
    while pos < length and raw[pos] in " \t\r\n":
        pos += 1
    return pos


def _extract_change_event_spans(raw: str) -> list[str]:
    """Return the exact UTF-8 JSON span of each `changes[*].event` without re-encoding."""
    decoder = json.JSONDecoder()
    pos = _skip_ws(raw, 0)
    if pos >= len(raw) or raw[pos] != "{":
        raise ChangeStreamError("invalid_change_page")
    pos = _skip_ws(raw, pos + 1)
    if pos < len(raw) and raw[pos] == "}":
        raise ChangeStreamError("invalid_change_page")

    spans: list[str] | None = None
    while pos < len(raw):
        key, pos = decoder.raw_decode(raw, pos)
        if not isinstance(key, str):
            raise ChangeStreamError("invalid_change_page")
        pos = _skip_ws(raw, pos)
        if pos >= len(raw) or raw[pos] != ":":
            raise ChangeStreamError("invalid_change_page")
        pos = _skip_ws(raw, pos + 1)
        if key == "changes":
            if pos >= len(raw) or raw[pos] != "[":
                raise ChangeStreamError("invalid_change_page")
            pos = _skip_ws(raw, pos + 1)
            spans = []
            if pos < len(raw) and raw[pos] == "]":
                pos += 1
            else:
                while pos < len(raw):
                    if raw[pos] != "{":
                        raise ChangeStreamError("invalid_change_page")
                    pos = _skip_ws(raw, pos + 1)
                    item_span: str | None = None
                    if pos < len(raw) and raw[pos] == "}":
                        pos += 1
                    else:
                        while pos < len(raw):
                            item_key, pos = decoder.raw_decode(raw, pos)
                            if not isinstance(item_key, str):
                                raise ChangeStreamError("invalid_change_page")
                            pos = _skip_ws(raw, pos)
                            if pos >= len(raw) or raw[pos] != ":":
                                raise ChangeStreamError("invalid_change_page")
                            pos = _skip_ws(raw, pos + 1)
                            val_start = pos
                            _, val_end = decoder.raw_decode(raw, val_start)
                            if item_key == "event":
                                item_span = raw[val_start:val_end]
                            pos = _skip_ws(raw, val_end)
                            if pos < len(raw) and raw[pos] == ",":
                                pos = _skip_ws(raw, pos + 1)
                                continue
                            if pos < len(raw) and raw[pos] == "}":
                                pos += 1
                                break
                            raise ChangeStreamError("invalid_change_page")
                    if item_span is None:
                        raise ChangeStreamError("invalid_change_page")
                    spans.append(item_span)
                    pos = _skip_ws(raw, pos)
                    if pos < len(raw) and raw[pos] == ",":
                        pos = _skip_ws(raw, pos + 1)
                        continue
                    if pos < len(raw) and raw[pos] == "]":
                        pos += 1
                        break
                    raise ChangeStreamError("invalid_change_page")
        else:
            _, pos = decoder.raw_decode(raw, pos)
        pos = _skip_ws(raw, pos)
        if pos < len(raw) and raw[pos] == ",":
            pos = _skip_ws(raw, pos + 1)
            continue
        if pos < len(raw) and raw[pos] == "}":
            break
        raise ChangeStreamError("invalid_change_page")
    if spans is None:
        raise ChangeStreamError("invalid_change_page")
    return spans


def _validate_discovery(discovery: JsonObject, origin: str, world: str) -> str:
    if (
        discovery.get("protocol_version") != PROTOCOL_VERSION
        or discovery.get("type") != "world"
        or discovery.get("profile") != PROFILE
        or discovery.get("id") != world
    ):
        raise ChangeStreamError("invalid_discovery")
    title = discovery.get("title")
    if title is not None and not isinstance(title, str):
        raise ChangeStreamError("invalid_discovery")
    history = _as_object(discovery.get("history"), "invalid_discovery")
    retention = _exact_uint(history.get("retention_seconds"))
    if history.get("visibility") not in ("sender_only", "addressed", "members") or retention is None or retention < 1:
        raise ChangeStreamError("invalid_discovery")
    authentication = _as_object(discovery.get("authentication"), "invalid_discovery")
    if authentication.get("events") != "bearer" or authentication.get("submit") != "bearer":
        raise ChangeStreamError("invalid_discovery")
    auth_changes = authentication.get("changes")
    if auth_changes is not None and auth_changes != "bearer":
        raise ChangeStreamError("invalid_discovery")
    limits = _as_object(discovery.get("limits"), "invalid_discovery")
    max_payload = _exact_uint(limits.get("max_payload_bytes"))
    if max_payload is None or max_payload < 1024:
        raise ChangeStreamError("invalid_discovery")
    raw_caps = discovery.get("capabilities")
    if not isinstance(raw_caps, list) or not all(isinstance(item, str) and item for item in raw_caps):
        raise ChangeStreamError("invalid_discovery")
    if len(set(raw_caps)) != len(raw_caps):
        raise ChangeStreamError("invalid_discovery")
    raw_endpoints = discovery.get("endpoints")
    if not isinstance(raw_endpoints, dict) or not all(isinstance(k, str) for k in raw_endpoints):
        raise ChangeStreamError("invalid_discovery")
    for target in raw_endpoints.values():
        _validate_endpoint(target, origin)
    if "events.read" not in raw_caps or "messages.submit" not in raw_caps:
        raise ChangeStreamError("invalid_discovery")
    if "events" not in raw_endpoints or "submit" not in raw_endpoints:
        raise ChangeStreamError("invalid_discovery")
    changes_endpoint = raw_endpoints.get("changes")
    if "events.changes" not in raw_caps or changes_endpoint is None:
        raise ChangeStreamError("changes_unsupported")
    changes_url = _validate_endpoint(changes_endpoint, origin)
    query = urllib.parse.parse_qsl(urllib.parse.urlsplit(changes_url).query, keep_blank_values=True)
    if any(name == "after" for name, _ in query):
        raise ChangeStreamError("invalid_endpoint")
    return changes_url


def _validate_event(event: object, world: str, is_tombstone: bool) -> tuple[str, int, str, str | None]:
    obj = _as_object(event, "invalid_change_page")
    if obj.get("protocol_version") != PROTOCOL_VERSION or obj.get("type") != "event" or obj.get("world") != world:
        raise ChangeStreamError("invalid_change_page")
    event_id = obj.get("id")
    if not isinstance(event_id, str) or not event_id or len(event_id.encode("utf-8")) > 1024:
        raise ChangeStreamError("invalid_change_page")
    sequence = _exact_uint(obj.get("sequence"))
    if sequence is None or sequence < 1:
        raise ChangeStreamError("invalid_change_page")
    if not _valid_timestamp(obj.get("timestamp")):
        raise ChangeStreamError("invalid_change_page")
    kind = obj.get("kind")
    if not isinstance(kind, str) or not kind or len(kind.encode("utf-8")) > 256:
        raise ChangeStreamError("invalid_change_page")
    actor_val = obj.get("actor")
    if actor_val is not None and (not isinstance(actor_val, str) or not actor_val):
        raise ChangeStreamError("invalid_change_page")
    body = _as_object(obj.get("body"), "invalid_change_page")
    if is_tombstone and body:
        raise ChangeStreamError("invalid_change_page")
    return event_id, sequence, kind, actor_val


def _append_cursor(url: str, after: str) -> str:
    parts = urllib.parse.urlsplit(url)
    query = urllib.parse.parse_qsl(parts.query, keep_blank_values=True)
    query.append(("after", after))
    return urllib.parse.urlunsplit(parts._replace(query=urllib.parse.urlencode(query)))


def read_changes(config: Config, after: str | None = None) -> JsonObject:
    """Read the ordered change stream from a loopback host starting optionally after `after`."""
    origin = config.validate()
    if after is not None and _valid_cursor(after) is None:
        raise ChangeStreamError("invalid_resume")
    deadline = time.monotonic() + config.budgets.seconds

    disc_allowance = min(config.budgets.max_response_bytes, config.budgets.max_total_bytes)
    _, disc_bytes = _fetch_http(
        f"{origin}/.well-known/agentciv",
        token=None,
        deadline=deadline,
        limit_bytes=disc_allowance,
        restricted=False,
        problem_statuses=(),
    )
    try:
        raw_disc = disc_bytes.decode("utf-8")
    except UnicodeDecodeError as error:
        raise ChangeStreamError("invalid_utf8") from error
    disc_value = _loads_strict(raw_disc, "invalid_json")
    if _contains_secret(raw_disc, disc_value, config.token):
        raise ChangeStreamError("credential_reflection")
    discovery = _as_object(disc_value, "invalid_discovery")
    changes_url = _validate_discovery(discovery, origin, config.world)

    total_bytes = len(disc_bytes)
    cursor = after
    seen_cursors: set[str] = {after} if after is not None else set()
    entries: list[JsonObject] = []
    recorded = 0
    withdrawn = 0
    redacted = 0

    for pages in range(1, config.budgets.max_pages + 1):
        remaining_total = config.budgets.max_total_bytes - total_bytes
        if remaining_total <= 0:
            raise ChangeStreamError("total_limit")
        allowance = min(config.budgets.max_response_bytes, remaining_total)
        url = _append_cursor(changes_url, cursor) if cursor is not None else changes_url
        try:
            status, body = _fetch_http(
                url,
                token=config.token,
                deadline=deadline,
                limit_bytes=allowance,
                restricted=True,
                problem_statuses=(400, 410, 429),
            )
        except ChangeStreamError as error:
            if error.code == "response_limit" and allowance < config.budgets.max_response_bytes:
                raise ChangeStreamError("total_limit") from error
            raise

        if status == 400:
            raise ChangeStreamError("invalid_cursor")
        if status == 401:
            raise ChangeStreamError("authentication_required")
        if status == 403:
            raise ChangeStreamError("forbidden")
        if status == 410:
            raise ChangeStreamError("cursor_expired")
        if status == 429:
            raise ChangeStreamError("cursor_capacity")
        if status != 200:
            raise ChangeStreamError("http")

        total_bytes += len(body)
        try:
            raw_page = body.decode("utf-8")
        except UnicodeDecodeError as error:
            raise ChangeStreamError("invalid_utf8") from error
        page_val = _loads_strict(raw_page, "invalid_json")
        if _contains_secret(raw_page, page_val, config.token):
            raise ChangeStreamError("credential_reflection")
        page = _as_object(page_val, "invalid_change_page")
        required_keys = {"protocol_version", "type", "world", "changes", "next_cursor", "has_more"}
        if (
            not required_keys.issubset(page.keys())
            or page.get("protocol_version") != PROTOCOL_VERSION
            or page.get("type") != "change_page"
            or page.get("world") != config.world
        ):
            raise ChangeStreamError("invalid_change_page")
        next_cursor = _valid_cursor(page.get("next_cursor"))
        has_more = page.get("has_more")
        raw_changes = page.get("changes")
        if next_cursor is None or type(has_more) is not bool or not isinstance(raw_changes, list) or len(raw_changes) > 100:
            raise ChangeStreamError("invalid_change_page")

        spans = _extract_change_event_spans(raw_page)
        if len(spans) != len(raw_changes):
            raise ChangeStreamError("invalid_change_page")

        for item, event_json in zip(raw_changes, spans, strict=True):
            if len(entries) == config.budgets.max_events:
                raise ChangeStreamError("event_limit")
            if len(event_json.encode("utf-8")) > config.budgets.max_record_bytes:
                raise ChangeStreamError("record_limit")
            entry = _as_object(item, "invalid_change_page")
            if not {"change", "changed_at", "event"}.issubset(entry.keys()):
                raise ChangeStreamError("invalid_change_page")
            change_type = entry.get("change")
            changed_at = entry.get("changed_at")
            if (
                not isinstance(change_type, str)
                or change_type not in ALL_CHANGES
                or not isinstance(changed_at, str)
                or not _valid_timestamp(changed_at)
            ):
                raise ChangeStreamError("invalid_change_page")
            event_id, sequence, kind, actor = _validate_event(
                entry.get("event"),
                config.world,
                change_type in TOMBSTONE_CHANGES,
            )
            if change_type == "recorded":
                recorded += 1
            elif change_type == "withdrawn":
                withdrawn += 1
            else:
                redacted += 1
            entries.append(
                {
                    "change": change_type,
                    "changed_at": changed_at,
                    "event_id": event_id,
                    "sequence": sequence,
                    "kind": kind,
                    "actor": actor,
                    "event_json": event_json,
                }
            )

        reached_end = not has_more
        if time.monotonic() >= deadline:
            raise ChangeStreamError("timeout")
        if reached_end or config.traversal == "first_page":
            return {
                "world": config.world,
                "changes": entries,
                "next_cursor": next_cursor,
                "report": {
                    "pages": pages,
                    "entries": recorded + withdrawn + redacted,
                    "recorded": recorded,
                    "withdrawn": withdrawn,
                    "redacted": redacted,
                    "response_bytes": total_bytes,
                    "reached_end": reached_end,
                    "scope": "changes_read_only",
                    "copying_permission": "not_granted",
                },
            }
        if next_cursor in seen_cursors:
            raise ChangeStreamError("cursor_conflict")
        seen_cursors.add(next_cursor)
        cursor = next_cursor

    raise ChangeStreamError("page_limit")


def resume_changes(config: Config, previous_json: str) -> JsonObject:
    """Resume reading changes after the saved `next_cursor` in a prior `ChangesResult` JSON document."""
    config.validate()
    if len(previous_json.encode("utf-8")) > MAX_INPUT_BYTES:
        raise ChangeStreamError("input_limit")
    parsed = _loads_strict(previous_json, "invalid_resume")
    if _contains_secret(previous_json, parsed, config.token):
        raise ChangeStreamError("invalid_resume")
    previous = _as_object(parsed, "invalid_resume")
    if previous.get("world") != config.world:
        raise ChangeStreamError("invalid_resume")
    cursor = _valid_cursor(previous.get("next_cursor"))
    if cursor is None:
        raise ChangeStreamError("invalid_resume")
    return read_changes(config, after=cursor)


def load_config(path: Path) -> Config:
    try:
        raw_bytes = path.read_bytes()
    except OSError as error:
        raise ChangeStreamError("config") from error
    if len(raw_bytes) > MAX_INPUT_BYTES:
        raise ChangeStreamError("input_limit")
    try:
        raw_text = raw_bytes.decode("utf-8")
    except UnicodeDecodeError as error:
        raise ChangeStreamError("config") from error
    raw_obj = _as_object(_loads_strict(raw_text, "config"), "config")
    allowed = {"origin", "token", "world", "traversal", "budgets", "prefix_validation"}
    if not set(raw_obj.keys()).issubset(allowed):
        raise ChangeStreamError("config")
    prefix_validation = raw_obj.get("prefix_validation")
    if prefix_validation is not None and not isinstance(prefix_validation, bool):
        raise ChangeStreamError("config")
    origin = raw_obj.get("origin")
    token = raw_obj.get("token")
    world = raw_obj.get("world")
    traversal = raw_obj.get("traversal", "all")
    if not isinstance(origin, str) or not isinstance(token, str) or not isinstance(world, str) or not isinstance(traversal, str):
        raise ChangeStreamError("config")
    budgets_raw = raw_obj.get("budgets")
    budgets = Budgets()
    if budgets_raw is not None:
        b_obj = _as_object(budgets_raw, "config")
        b_allowed = {
            "max_pages",
            "max_events",
            "max_response_bytes",
            "max_record_bytes",
            "max_total_bytes",
            "seconds",
        }
        if not set(b_obj.keys()).issubset(b_allowed):
            raise ChangeStreamError("config")
        kwargs: dict[str, int] = {}
        for key, item in b_obj.items():
            if isinstance(item, bool) or not isinstance(item, int):
                raise ChangeStreamError("config")
            kwargs[key] = item
        budgets = Budgets(**kwargs)
    cfg = Config(origin=origin, token=token, world=world, traversal=traversal, budgets=budgets)
    cfg.validate()
    return cfg


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Bounded ordered change stream reader (`events.changes`).")
    parser.add_argument("--config", required=True, type=Path, help="Reader config JSON file (origin, token, world).")
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--previous", type=Path, help="Prior changes result JSON to resume after next_cursor.")
    group.add_argument("--after", type=str, help="Explicit opaque change stream cursor.")
    args = parser.parse_args(argv)
    try:
        config = load_config(args.config)
        if args.previous is not None:
            previous_bytes = args.previous.read_bytes()
            if len(previous_bytes) > MAX_INPUT_BYTES:
                raise ChangeStreamError("input_limit")
            result = resume_changes(config, previous_bytes.decode("utf-8"))
        else:
            result = read_changes(config, after=args.after)
    except ChangeStreamError as error:
        print(json.dumps({"outcome": "failed", "code": error.code}))
        return 1
    except (OSError, UnicodeDecodeError):
        print(json.dumps({"outcome": "failed", "code": "invalid_resume"}))
        return 1
    print(json.dumps(result, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
