"""Explicit standard-library reader for initialized loopback rooms, with no offer projection."""
from __future__ import annotations

import http.client
import json
import time
from datetime import datetime, timezone
from decimal import Decimal
from pathlib import Path
from urllib.parse import parse_qsl, urlencode, urlsplit

import collaboration as civic
import encounter_client as client
import encounter_private as private
import local_participant as wire

JsonObject = dict[str, object]


def _limit(key: str) -> int:
    return int(str(client.BUDGETS[key]))


def _check(key: str, count: int) -> None:
    if count > _limit(key):
        raise client.BudgetExceededError(key, _limit(key))


def _spans(raw: str) -> list[str]:
    """Walk an already checked, unique-key JSON object. Never search for braces or re-encode."""
    decoder = json.JSONDecoder(parse_float=Decimal)

    def skip(offset: int) -> int:
        while raw[offset] in " \n\r\t":
            offset += 1
        return offset

    pos = skip(skip(0) + 1)
    while True:
        key, end = decoder.raw_decode(raw, pos)
        start = skip(skip(end) + 1)
        if key == "events":
            pos = skip(start + 1)
            break
        _, end = decoder.raw_decode(raw, start)
        pos = skip(skip(end) + 1)
    spans: list[str] = []
    while raw[pos] != "]":
        _, end = decoder.raw_decode(raw, pos)
        spans.append(raw[pos:end])
        pos = skip(end)
        if raw[pos] == ",":
            pos = skip(pos + 1)
    return spans


class _History:
    def __init__(self, world: str, token: str):
        self.world = world
        self.token = token
        self.rows: list[str] = []
        self.ids: set[str] = set()
        self.revisions: set[tuple[str, str, int]] = set()
        self.sequence: int | None = None

    def extend(self, spans: list[str]) -> None:
        _check("max_events", len(self.rows) + len(spans))
        for row in spans:
            encoded = row.encode("utf-8")
            _check("max_record_bytes", len(encoded))
            value = client._decode(encoded)
            if self.token in row or client._contains_secret(value, self.token):
                raise private.EncounterError("credential_reflected")
            # Decimal avoids rounding a written fractional sequence into an integer.
            sequence = client._integer(value.get("sequence"))
            if sequence is None:
                raise private.EncounterError("invalid_private_view")
            value["sequence"] = sequence
            if value.get("kind") == "artifact.recorded":
                body = civic.object_value(value.get("body"))
                revision = civic.object_value(body.get("artifact_revision"))
                number = client._integer(revision.get("revision"), 1)
                if number is None:
                    raise private.EncounterError("invalid_private_view")
                revision["revision"] = number
                value["body"] = {**body, "artifact_revision": revision}
                identity = (str(revision.get("from")), str(revision.get("artifact_id")), number)
                if identity in self.revisions:
                    raise private.EncounterError("invalid_private_view")
                self.revisions.add(identity)
            if value.get("kind") == "event.redacted" and value.get("body") != {}:
                raise private.EncounterError("invalid_private_view")
            _, self.sequence = civic.history_event(value, self.world, self.ids, self.sequence)
            self.rows.append(row)

    def resume(self, prior: JsonObject, settings: JsonObject, origin: str) -> str:
        client._validate_display(prior, settings)
        self.extend(client._originals(prior))
        saved = civic.object_value(prior.get("resume"))
        cursor = saved.get("cursor")
        if (civic.object_value(prior.get("transport")).get("prefix_validated") is not True
            or saved.get("world") != self.world or saved.get("origin") != origin
            or not isinstance(cursor, str) or not client._text(cursor, 8192)
            or saved.get("prefix_sha256") != client._prefix_digest(self.rows)):
            raise private.EncounterError("invalid_resume_state")
        return cursor

    def append_page(self, page: JsonObject, raw: str, sync: bool) -> tuple[str, bool]:
        events, cursor, more = page.get("events"), page.get("next_cursor"), page.get("has_more")
        if (page.get("world") != self.world or page.get("protocol_version") != "0.1-draft"
            or page.get("type") != "event_page" or not isinstance(events, list) or len(events) > 100
            or not isinstance(cursor, str) or not client._text(cursor, 8192) or not isinstance(more, bool)):
            raise private.EncounterError("private_read_failed")
        if sync and (page.get("prefix_validation") != "prefix-view/0.1-experimental"
                     or page.get("validated_prefix_sha256") != client._prefix_digest(self.rows)):
            raise private.EncounterError("prefix_validation_failed")
        self.extend(_spans(raw))
        if sync and page.get("prefix_sha256") != client._prefix_digest(self.rows):
            raise private.EncounterError("prefix_validation_failed")
        return cursor, more


class _Room:
    def __init__(self, config: JsonObject):
        # _configuration only accepts an explicit http://127.0.0.1:port origin.
        self.origin = str(config["origin"])
        self.port = urlsplit(self.origin).port
        self.resume_origin = ("http://127.0.0.1" if self.port == 80 else self.origin) + "/"
        self.token = str(config["token"])
        self.received = 0
        self.deadline = time.monotonic() + _limit("seconds")

    def remaining(self) -> float:
        seconds = self.deadline - time.monotonic()
        if seconds <= 0:
            raise private.EncounterError("host_read_timeout")
        return seconds

    def get(self, path: str, *, authenticated: bool) -> tuple[JsonObject, str]:
        # Direct origin-form requests only. No proxies, URL dispatch or redirects.
        connection = http.client.HTTPConnection("127.0.0.1", self.port, timeout=self.remaining())
        headers = {"Accept": "application/json"}
        if authenticated:
            headers["Authorization"] = "Bearer " + self.token
        try:
            connection.request("GET", path, headers=headers)
            with connection.getresponse() as response:
                if response.status == 401:
                    raise private.EncounterError("authentication_required")
                if response.status == 403:
                    raise private.EncounterError("forbidden")
                if response.status not in (200, 410) or response.getheader("Content-Encoding", "identity") != "identity":
                    raise private.EncounterError("private_read_failed")
                allowance = min(_limit("max_response_bytes"), _limit("max_total_bytes") - self.received)
                data = bytearray()
                while block := response.read1(allowance + 1 - len(data)):
                    self.remaining()
                    data.extend(block)
                    _check("max_response_bytes", len(data))
                    _check("max_total_bytes", self.received + len(data))
                if response.length:
                    raise private.EncounterError("private_read_failed")
                self.received += len(data)
                media = response.headers.get_content_type()
                if response.status == 410:
                    code = _gone(bytes(data), media)
                    raise private.EncounterError(code)
                if media != "application/json":
                    raise private.EncounterError("private_read_failed")
        except TimeoutError:
            raise private.EncounterError("host_read_timeout") from None
        except OSError:
            raise private.EncounterError("host_unreachable") from None
        finally:
            connection.close()
        self.remaining()
        raw = data.decode("utf-8")
        if not raw.lstrip(" \n\r\t").startswith("{"):
            raise private.EncounterError("private_read_failed")
        value = civic.decode(bytes(data))
        # Check numbers and Unicode without inflating deeply nested pages with indentation.
        json.dumps(value, ensure_ascii=False, allow_nan=False).encode("utf-8")
        if self.token in raw or client._contains_secret(value, self.token):
            raise private.EncounterError("credential_reflected")
        return value, raw

    def endpoint(self, world: str, sync: bool) -> str:
        info, _ = self.get("/.well-known/agentciv", authenticated=False)
        if info.get("id") != world:
            raise private.EncounterError("world_changed")
        _, events = wire.world_endpoints(self.origin, info)
        for target in civic.object_value(info.get("endpoints")).values():
            if (not isinstance(target, str) or not target.startswith(self.origin + "/")
                or not client._text(target, 8192) or "#" in target or "\\" in target):
                raise private.EncounterError("invalid_discovery_endpoint")
        path = events[len(self.origin):]
        if path.startswith("//") or any(k in ("after", "prefix") for k, _ in parse_qsl(urlsplit(events).query)):
            raise private.EncounterError("invalid_discovery_endpoint")
        capabilities = info.get("capabilities")
        if sync and (not isinstance(capabilities, list) or "events.prefix.validate" not in capabilities):
            raise private.EncounterError("prefix_validation_unsupported")
        return path


def _gone(data: bytes, media: str) -> str:
    if media == "application/problem+json":
        try:
            problem = client._decode(data)
            if (problem.get("status") == 410 and client._text(problem.get("title"))
                and urlsplit(str(problem.get("type"))).scheme and problem.get("code") in client.PREFIX_READ_FAILURES):
                return str(problem["code"])
        except (ValueError, RuntimeError):
            pass
    return "cursor_expired"


def _collect(settings: JsonObject, sync: bool, prior: JsonObject | None) -> JsonObject:
    started = datetime.now(timezone.utc).isoformat()
    room = _Room(settings)
    history = _History(str(settings["world"]), room.token)
    after = history.resume(prior, settings, room.resume_origin) if prior is not None else None
    cached = len(history.rows)
    path = room.endpoint(history.world, sync)
    cursors = {after} if after is not None else set()
    pages = 0
    while True:
        pages += 1
        _check("max_pages", pages)
        query = [("after", after)] if after is not None else []
        if sync:
            query.append(("prefix", "validate"))
        target = path + (("&" if "?" in path else "?") + urlencode(query) if query else "")
        page, raw = room.get(target, authenticated=True)
        after, more = history.append_page(page, raw, sync)
        if not more:
            break
        if after in cursors:
            raise private.EncounterError("private_read_failed")
        cursors.add(after)
    room.remaining()
    report: JsonObject = {"pages": pages, "events": len(history.rows), "response_bytes": room.received,
                          "reached_end": True, "scope": "current_caller_view", "copying_permission": "not_granted"}
    view: JsonObject = {
        "format": client.PYTHON_VIEW_FORMAT, "world": history.world, "principal": settings["principal"],
        "snapshot": {"world": history.world, "records": history.rows}, "transport": report,
        "retrieval_started": started, "retrieval_finished": datetime.now(timezone.utc).isoformat(),
        "freshness": "bounded_full_read_not_atomic", "copying_permission": "not_granted",
        "private_cache_permission": client.CACHE_PERMISSION, "configured_budgets": client.BUDGETS,
    }
    if sync:
        if cached:
            report["cached_events"] = cached
            report["cached_record_bytes"] = sum(len(row.encode()) for row in history.rows[:cached])
        report["prefix_validated"] = True
        view["resume"] = {"origin": room.resume_origin, "world": history.world, "cursor": after,
                          "prefix_sha256": client._prefix_digest(history.rows)}
        view["freshness"] = "validated_prefix_observation_not_atomic_with_action"
    client._validate_display(view, settings)
    if len(client._json(view)) > client.MAX_OUTPUT:
        raise private.EncounterError("private_view_too_large")
    return view


def read(config: Path, save: Path | None = None, *, sync: bool = False, previous: Path | None = None) -> JsonObject:
    try:
        settings = client._configuration(config)
        directory = Path(str(settings["cache_directory"]))
        with private.lock(directory):
            prior = None
            if previous is not None:
                if not sync or previous.parent != directory or not previous.name.startswith("view-") or previous.suffix != ".json":
                    raise private.EncounterError("invalid_private_view_path", field="previous")
                prior = client._decode(private.read_bounded(previous, client.MAX_OUTPUT))
            view = _collect(settings, sync, prior)
            path = client._save_view(view, settings, save)
        report = civic.object_value(view["transport"])
        return {"outcome": "synced" if sync else "read", "reader": "python", "view_path": str(path),
                "world": settings["world"], "principal": settings["principal"], "events": report["events"],
                "cached_events": report.get("cached_events", 0), "pages": report["pages"],
                "response_bytes": report["response_bytes"], "freshness": view["freshness"],
                "copying_permission": "not_granted"}
    except private.EncounterError:
        raise
    except (ValueError, OSError, KeyError, IndexError, TypeError, RuntimeError, http.client.HTTPException):
        raise private.EncounterError("private_read_failed") from None
