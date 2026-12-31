"""Core client for `http-commons/0.1-draft` discovery, paging, conditional writes,
signed requests, and `collaboration.submit` acts."""

from __future__ import annotations

from dataclasses import dataclass, field
import json
from pathlib import Path
import secrets
import time
from typing import Any
from urllib.parse import urlencode

from .collaboration import (
    ArtifactRevisionDraft,
    DeclineDraft,
    ObjectionDraft,
    WithdrawalDraft,
    build_artifact_revision_payload,
    build_target_act_payload,
)
from .sanitize import CONTENT_TRUST_UNTRUSTED, OUTSIDE_SYSTEMS_NOT_GRANTED, clean_single_line
from .signing import RequestKey, SignatureOffer, load_signing_key, parse_rfc3339_utc, parse_signature_offer, sign_commons_request
from .wire import HttpWire, NotSentError, SdkError, UncertainError, UrllibTransport, checked_url, same_origin

DISCOVERY_PATH = "/.well-known/agentciv"
HTTP_COMMONS_PROFILE = "http-commons/0.1-draft"
PROTOCOL_VERSION = "0.1-draft"
MAX_CLIENT_FILE_BYTES = 65_536
MAX_MEMBERS = 512
MAX_WATCH_SEQUENCE = 9_007_199_254_740_991


def parse_unique_json(raw: bytes | str) -> dict[str, Any]:
    text = raw.decode("utf-8") if isinstance(raw, bytes) else raw

    def no_dups(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
        obj = dict(pairs)
        if len(obj) != len(pairs):
            raise ValueError("duplicate JSON member")
        return obj

    def bad_const(tok: str) -> Any:
        raise ValueError(f"non-standard constant {tok!r}")

    parsed = json.loads(text, object_pairs_hook=no_dups, parse_constant=bad_const)
    if not isinstance(parsed, dict):
        raise ValueError("expected JSON object")
    return parsed


def _check_origin_only(raw: object) -> str:
    if not clean_single_line(raw, 2048):
        raise SdkError("invalid_origin", "Origin must be a clean single-line string.")
    assert isinstance(raw, str)
    parts = checked_url(raw)
    if parts is None or raw.rstrip("/") != parts[3]:
        raise SdkError(
            "invalid_origin",
            "`origin` must be https:// or loopback IP http:// with no path, query, userinfo, or fragment.",
        )
    return parts[3]


def _is_hex64(value: object) -> bool:
    return isinstance(value, str) and len(value) == 64 and all(c in "0123456789abcdef" for c in value)


@dataclass(frozen=True)
class ClientProfile:
    origin: str
    world: str
    principal: str
    token: str | None = field(default=None, repr=False)
    key_file: Path | None = None
    key_not_after: int | None = None
    signing_key: RequestKey | None = field(default=None, repr=False)
    members: tuple[str, ...] = ()

    @classmethod
    def with_token(cls, origin: str, world: str, principal: str, token: str) -> ClientProfile:
        canonical = _check_origin_only(origin)
        if (
            not clean_single_line(world, 1024)
            or not clean_single_line(principal, 1024)
            or not clean_single_line(token, 4096)
            or any(c.isspace() for c in token)
        ):
            raise SdkError("invalid_client_profile", "Invalid world, principal, or token.")
        return cls(origin=canonical, world=world, principal=principal, token=token)

    @classmethod
    def with_signing_key(
        cls,
        origin: str,
        world: str,
        principal: str,
        signing_key: RequestKey,
        *,
        key_not_after: int | None = None,
    ) -> ClientProfile:
        canonical = _check_origin_only(origin)
        if not clean_single_line(world, 1024) or not clean_single_line(principal, 1024):
            raise SdkError("invalid_client_profile", "Invalid world or principal.")
        return cls(
            origin=canonical,
            world=world,
            principal=principal,
            signing_key=signing_key,
            key_not_after=key_not_after,
        )

    @classmethod
    def from_json_str(cls, text: str) -> ClientProfile:
        if len(text.encode("utf-8")) > MAX_CLIENT_FILE_BYTES:
            raise SdkError("invalid_client_file", "Client profile exceeds 64 KiB.")
        try:
            doc = parse_unique_json(text)
        except (ValueError, UnicodeDecodeError) as exc:
            raise SdkError("invalid_client_file", "Client profile is not valid unique-key JSON.") from exc
        origin = _check_origin_only(doc.get("origin"))
        world = doc.get("world")
        principal = doc.get("principal")
        if not clean_single_line(world, 1024) or not clean_single_line(principal, 1024):
            raise SdkError("invalid_client_file", "Missing or invalid world or principal.")
        assert isinstance(world, str) and isinstance(principal, str)

        raw_token = doc.get("token")
        raw_key = doc.get("key_file")
        if (raw_token is None) == (raw_key is None):
            raise SdkError("invalid_client_file", "Client profile must specify token OR key_file, never both.")
        token: str | None = None
        key_file: Path | None = None
        if raw_token is not None:
            if not clean_single_line(raw_token, 4096) or any(c.isspace() for c in str(raw_token)):
                raise SdkError("invalid_client_file", "Invalid token in client profile.")
            token = str(raw_token)
        else:
            if not clean_single_line(raw_key, 4096):
                raise SdkError("invalid_client_file", "Invalid key_file in client profile.")
            key_file = Path(str(raw_key))

        raw_exp = doc.get("key_not_after")
        key_not_after: int | None = None
        if raw_exp is not None:
            if key_file is None:
                raise SdkError("invalid_client_file", "key_not_after requires key_file.")
            key_not_after = parse_rfc3339_utc(raw_exp)
            if key_not_after is None:
                raise SdkError("invalid_client_file", "key_not_after must use YYYY-MM-DDTHH:MM:SSZ.")

        raw_members = doc.get("members")
        members: list[str] = []
        if raw_members is not None:
            if not isinstance(raw_members, list) or len(raw_members) > MAX_MEMBERS:
                raise SdkError("invalid_client_file", "Invalid members list.")
            for m in raw_members:
                if not clean_single_line(m, 1024):
                    raise SdkError("invalid_client_file", "Invalid principal in members.")
                if str(m) not in members:
                    members.append(str(m))

        return cls(
            origin=origin,
            world=world,
            principal=principal,
            token=token,
            key_file=key_file,
            key_not_after=key_not_after,
            members=tuple(members),
        )

    @classmethod
    def load(cls, path: Path) -> ClientProfile:
        try:
            raw = path.read_bytes()
        except OSError as exc:
            raise SdkError("client_file_unavailable", "Could not read client profile file.") from exc
        if len(raw) > MAX_CLIENT_FILE_BYTES:
            raise SdkError("invalid_client_file", "Client profile exceeds 64 KiB.")
        try:
            profile = cls.from_json_str(raw.decode("utf-8"))
        except UnicodeDecodeError as exc:
            raise SdkError("invalid_client_file", "Client profile is not UTF-8.") from exc
        if profile.key_file is not None:
            key_path = profile.key_file if profile.key_file.is_absolute() else path.parent / profile.key_file
            key = load_signing_key(key_path)
            return ClientProfile(
                origin=profile.origin,
                world=profile.world,
                principal=profile.principal,
                key_file=profile.key_file,
                key_not_after=profile.key_not_after,
                signing_key=key,
                members=profile.members,
            )
        return profile


@dataclass(frozen=True)
class Discovery:
    world: str
    title: str
    profile: str
    visibility: str
    retention_seconds: int | None
    max_payload_bytes: int | None
    capabilities: frozenset[str]
    events_url: str
    submit_url: str
    collaborate_url: str | None
    changes_url: str | None
    search_url: str | None
    submit_terms_revision: str | None
    signature: SignatureOffer | None
    raw: dict[str, Any]


@dataclass(frozen=True)
class PrefixCondition:
    sha256: str
    cursor: str


@dataclass(frozen=True)
class CommonsEvent:
    id: str
    sequence: int
    timestamp: str
    world: str
    kind: str
    actor: str
    content_trust: str
    body: dict[str, Any]
    raw: dict[str, Any]


@dataclass(frozen=True)
class EventPage:
    world: str
    events: list[CommonsEvent]
    next_cursor: str
    has_more: bool
    prefix_sha256: str | None
    condition: PrefixCondition | None
    outside_systems: str = OUTSIDE_SYSTEMS_NOT_GRANTED


@dataclass(frozen=True)
class MessageDraft:
    to: list[str]
    text: str
    topic: str | None = None
    re: str | None = None
    record_id: str | None = None


@dataclass(frozen=True)
class PreparedSubmission:
    kind: str  # "message" | "collaboration"
    record_type: str
    record_id: str
    payload_bytes: bytes


@dataclass(frozen=True)
class Receipt:
    world: str
    record_id: str
    event_id: str
    sequence: int
    revision: int | None = None
    accepted_terms_revision: str | None = None


@dataclass(frozen=True)
class SubmitOutcome:
    outcome: str  # "recorded" | "id_conflict" | "not_recorded" | "refused" | "not_sent" | "uncertain" | "unusable_receipt" | "unknown"
    receipt: Receipt | None = None
    code: str | None = None
    status: int | None = None
    message: str | None = None


def _parse_event(raw: object, expected_world: str) -> CommonsEvent:
    if not isinstance(raw, dict):
        raise SdkError("invalid_page", "Event record is not an object.")
    ev_id = raw.get("id")
    seq = raw.get("sequence")
    world = raw.get("world")
    kind = raw.get("kind")
    body = raw.get("body")
    if (
        not isinstance(ev_id, str)
        or not ev_id
        or type(seq) is not int
        or seq < 0
        or world != expected_world
        or not isinstance(kind, str)
        or not kind
        or not isinstance(body, dict)
    ):
        raise SdkError("invalid_page", "Event record missing required fields.")
    raw_actor = raw.get("actor")
    actor: str = raw_actor if isinstance(raw_actor, str) else ""
    raw_ts = raw.get("timestamp")
    ts: str = raw_ts if isinstance(raw_ts, str) else ""
    return CommonsEvent(
        id=ev_id,
        sequence=seq,
        timestamp=ts,
        world=expected_world,
        kind=kind,
        actor=actor,
        content_trust=CONTENT_TRUST_UNTRUSTED,
        body=body,
        raw=raw,
    )


def _problem_error(status: int, raw: bytes) -> SdkError:
    try:
        doc = parse_unique_json(raw)
        code_raw = doc.get("code")
        code = (
            code_raw
            if isinstance(code_raw, str)
            and 1 <= len(code_raw) <= 64
            and all(c.islower() or c.isdigit() or c == "_" for c in code_raw)
            else f"http_{status}"
        )
        msg_raw = doc.get("detail") or doc.get("title")
        msg = str(msg_raw) if isinstance(msg_raw, str) else f"Host returned HTTP {status}."
        return SdkError(code, msg, status=status)
    except (ValueError, UnicodeDecodeError):
        return SdkError(f"http_{status}", f"Host returned HTTP {status}.", status=status)


class CommonsClient:
    """Thin client for HTTP Commons rooms and `collaboration.submit`."""

    def __init__(self, profile: ClientProfile, *, wire: HttpWire | None = None) -> None:
        self.profile = profile
        self.wire: HttpWire = wire if wire is not None else UrllibTransport()
        self._discovered: Discovery | None = None
        self.read_only = False
        self._now_override: int | None = None

    def set_read_only(self, read_only: bool) -> None:
        self.read_only = read_only

    def set_now_unix(self, now_unix: int | None) -> None:
        self._now_override = now_unix

    def _current_unix(self) -> int:
        return int(time.time()) if self._now_override is None else self._now_override

    def discover(self) -> Discovery:
        if self._discovered is not None:
            return self._discovered
        url = f"{self.profile.origin}{DISCOVERY_PATH}"
        status, raw = self.wire.request("GET", url)
        if status != 200:
            raise SdkError("discovery_failed", f"Discovery returned HTTP {status}.", status=status)
        try:
            doc = parse_unique_json(raw)
        except (ValueError, UnicodeDecodeError) as exc:
            raise SdkError("discovery_invalid", "Discovery body is invalid JSON.") from exc
        if doc.get("type") != "world":
            raise SdkError("discovery_invalid", "Discovery type must equal 'world'.")
        if doc.get("id") != self.profile.world:
            raise SdkError("world_mismatch", "Discovery world id mismatches profile.")
        if doc.get("profile") != HTTP_COMMONS_PROFILE:
            raise SdkError("unsupported_profile", f"Expected profile {HTTP_COMMONS_PROFILE}.")

        endpoints = doc.get("endpoints")
        if not isinstance(endpoints, dict):
            raise SdkError("discovery_invalid", "Discovery missing endpoints map.")

        def check_ep(name: str) -> str | None:
            val = endpoints.get(name)
            if val is None:
                return None
            if not isinstance(val, str) or not same_origin(self.profile.origin, val):
                raise SdkError("endpoint_origin_mismatch", f"Endpoint {name} leaves configured origin.")
            parts = checked_url(val)
            if parts is None or "?" in parts[4]:
                raise SdkError("endpoint_origin_mismatch", f"Endpoint {name} has query or invalid form.")
            return val

        events_url = check_ep("events")
        submit_url = check_ep("submit")
        if events_url is None or submit_url is None:
            raise SdkError("discovery_invalid", "Discovery missing events or submit endpoint.")
        collaborate_url = check_ep("collaborate")
        changes_url = check_ep("changes")

        raw_caps = doc.get("capabilities")
        caps = frozenset(c for c in raw_caps if isinstance(c, str)) if isinstance(raw_caps, list) else frozenset()
        raw_rev = doc.get("submit_terms_revision")
        if ("submit.terms.condition" in caps) != _is_hex64(raw_rev):
            if "submit.terms.condition" in caps or raw_rev is not None:
                raise SdkError("invalid_terms_revision", "Inconsistent submit.terms.condition metadata.")
        terms_rev = str(raw_rev) if "submit.terms.condition" in caps else None
        search_url = f"{self.profile.origin}/events/search" if "events.search" in caps else None
        raw_limits = doc.get("limits")
        limits: dict[str, Any] = raw_limits if isinstance(raw_limits, dict) else {}
        max_payload = limits.get("max_payload_bytes") if type(limits.get("max_payload_bytes")) is int else None
        raw_history = doc.get("history")
        history: dict[str, Any] = raw_history if isinstance(raw_history, dict) else {}
        ret = history.get("retention_seconds") if type(history.get("retention_seconds")) is int else None

        self._discovered = Discovery(
            world=self.profile.world,
            title=str(doc.get("title") or ""),
            profile=HTTP_COMMONS_PROFILE,
            visibility=str(history.get("visibility") or ""),
            retention_seconds=ret,
            max_payload_bytes=max_payload,
            capabilities=caps,
            events_url=events_url,
            submit_url=submit_url,
            collaborate_url=collaborate_url,
            changes_url=changes_url,
            search_url=search_url,
            submit_terms_revision=terms_rev,
            signature=parse_signature_offer(doc),
            raw=doc,
        )
        return self._discovered

    def _authorized(
        self,
        method: str,
        url: str,
        *,
        body: bytes | None = None,
        headers: list[tuple[str, str]] | None = None,
    ) -> tuple[int, bytes]:
        if self.read_only and method != "GET":
            raise NotSentError("read_only_client", "Read-only mode refuses write operations.")
        if not same_origin(self.profile.origin, url):
            raise NotSentError("endpoint_origin_mismatch", "Refused sending credentials to non-profile origin.")
        disc = self.discover()
        extra = list(headers or [])

        if self.profile.signing_key is not None:
            key = self.profile.signing_key
            offer = disc.signature
            if offer is None:
                raise NotSentError("signed_requests_not_supported", "Host does not advertise auth.signature.")
            if key.alg not in offer.algorithms:
                raise NotSentError("unsupported_algorithm", f"Host does not advertise {key.alg}.")
            now = self._current_unix()
            if self.profile.key_not_after is not None and now >= self.profile.key_not_after:
                raise NotSentError("key_expired", "Local key_not_after reached. Nothing was sent.")
            sig_hdrs = sign_commons_request(
                key,
                offer.canonical_origin,
                self.profile.world,
                method,
                url,
                body or b"",
                ts=now,
            )
            return self.wire.request(method, url, body=body, headers=[*sig_hdrs, *extra])

        if self.profile.token is None:
            raise NotSentError("missing_credential", "No credential configured.")
        return self.wire.request(method, url, bearer_token=self.profile.token, body=body, headers=extra)

    def events(self, *, after: str | None = None, validate_prefix: bool = False) -> EventPage:
        disc = self.discover()
        params: list[tuple[str, str]] = []
        if after is not None:
            params.append(("after", after))
        if validate_prefix:
            params.append(("prefix", "validate"))
        url = disc.events_url if not params else f"{disc.events_url}?{urlencode(params)}"
        status, raw = self._authorized("GET", url)
        if status != 200:
            raise _problem_error(status, raw)
        try:
            page = parse_unique_json(raw)
        except (ValueError, UnicodeDecodeError) as exc:
            raise SdkError("invalid_page", "Host returned invalid event page JSON.") from exc
        if (
            page.get("type") != "event_page"
            or page.get("protocol_version") != PROTOCOL_VERSION
            or page.get("world") != self.profile.world
        ):
            raise SdkError("invalid_page", "Event page header mismatch.")
        next_cursor = page.get("next_cursor")
        if not isinstance(next_cursor, str) or not next_cursor:
            raise SdkError("invalid_page", "Event page missing next_cursor.")
        has_more = page.get("has_more") is True
        prefix_sha = page.get("prefix_sha256") if _is_hex64(page.get("prefix_sha256")) else None
        if validate_prefix and prefix_sha is None:
            raise SdkError("invalid_page", "Missing prefix_sha256 despite validate_prefix.")
        condition = (
            PrefixCondition(sha256=prefix_sha, cursor=next_cursor)
            if validate_prefix and prefix_sha is not None and not has_more
            else None
        )
        raw_events = page.get("events")
        if not isinstance(raw_events, list):
            raise SdkError("invalid_page", "Event page missing events list.")
        return EventPage(
            world=self.profile.world,
            events=[_parse_event(ev, self.profile.world) for ev in raw_events],
            next_cursor=next_cursor,
            has_more=has_more,
            prefix_sha256=prefix_sha,
            condition=condition,
        )

    def wait_for_events(
        self,
        *,
        after_seq: int,
        after: str | None = None,
        wait_seconds: int = 25,
        validate_prefix: bool = False,
    ) -> EventPage | None:
        """Wait once for a hint, then read one ordinary page. None means no wakeup."""
        if type(after_seq) is not int or not 0 <= after_seq <= MAX_WATCH_SEQUENCE:
            raise NotSentError("invalid_cursor", "Use the last verified visible event sequence or zero.")
        if type(wait_seconds) is not int or not 1 <= wait_seconds <= 25:
            raise NotSentError("invalid_wait", "SDK watch waits must be 1 to 25 seconds.")
        disc = self.discover()
        if "events.watch" not in disc.capabilities:
            return self.events(after=after, validate_prefix=validate_prefix)

        endpoints = disc.raw.get("endpoints")
        auth = disc.raw.get("authentication")
        limits = disc.raw.get("limits")
        url = endpoints.get("watch") if isinstance(endpoints, dict) else None
        maximum = limits.get("watch_max_wait_seconds") if isinstance(limits, dict) else None
        slots = limits.get("watch_max_per_principal") if isinstance(limits, dict) else None
        if url != self.profile.origin + "/watch":
            raise NotSentError("invalid_watch", "Expected the same-origin /watch endpoint.")
        if type(slots) is not int or not 1 <= slots <= 16:
            raise NotSentError("invalid_watch", "Missing or invalid watch slot limit.")
        if not isinstance(auth, dict) or auth.get("watch") != "bearer":
            raise NotSentError("invalid_watch", "Missing watch authentication metadata.")
        if type(maximum) is not int or not 1 <= maximum <= 60:
            raise NotSentError("invalid_watch", "Missing or invalid watch wait limit.")

        query = urlencode({"after_seq": after_seq, "wait_seconds": min(wait_seconds, maximum)})
        status, raw = self._authorized("GET", f"{url}?{query}")
        if status != 200:
            raise _problem_error(status, raw)
        try:
            hint = parse_unique_json(raw)
        except (ValueError, RecursionError) as exc:
            raise SdkError("invalid_watch", "Invalid watch JSON.") from exc
        latest = hint.get("latest_visible_seq")
        changed = hint.get("changed")
        if (
            hint.get("type") != "watch_wakeup"
            or hint.get("protocol_version") != PROTOCOL_VERSION
            or hint.get("world") != self.profile.world
            or hint.get("hint_only") is not True
            or hint.get("outside_systems") != OUTSIDE_SYSTEMS_NOT_GRANTED
            or type(changed) is not bool
            or "latest_visible_seq" not in hint
            or (changed and (type(latest) is not int or not after_seq < latest <= MAX_WATCH_SEQUENCE))
            or (not changed and latest is not None)
        ):
            raise SdkError("invalid_watch", "Invalid watch hint.")
        if not changed:
            return None
        # Never turn a host hint into a cursor, prefix condition or returned event.
        return self.events(after=after, validate_prefix=validate_prefix)

    def changes(self, *, after: str | None = None) -> dict[str, Any]:
        disc = self.discover()
        if disc.changes_url is None:
            raise SdkError("changes_unavailable", "Host does not advertise /changes.")
        url = disc.changes_url if after is None else f"{disc.changes_url}?{urlencode([('after', after)])}"
        status, raw = self._authorized("GET", url)
        if status != 200:
            raise _problem_error(status, raw)
        try:
            page = parse_unique_json(raw)
        except (ValueError, UnicodeDecodeError) as exc:
            raise SdkError("invalid_page", "Invalid /changes JSON.") from exc
        if (
            page.get("type") != "change_page"
            or page.get("protocol_version") != PROTOCOL_VERSION
            or page.get("world") != self.profile.world
        ):
            raise SdkError("invalid_page", "Change page header mismatch.")
        page["outside_systems"] = OUTSIDE_SYSTEMS_NOT_GRANTED
        return page

    def search(self, text: str, *, room: str | None = None, after: str | None = None) -> dict[str, Any]:
        disc = self.discover()
        if disc.search_url is None:
            raise SdkError("search_unavailable", "Host does not advertise events.search.")
        if (
            not clean_single_line(text, 256)
            or (room is not None and not clean_single_line(room, 256))
            or (after is not None and not clean_single_line(after, 1024))
            or (self.profile.token is not None and self.profile.token in text)
        ):
            raise SdkError("invalid_search", "Invalid search query or credential reflection.")
        body = json.dumps({"text": text, "room": room, "after": after}, separators=(",", ":")).encode("utf-8")
        status, raw = self._authorized("POST", disc.search_url, body=body)
        if status != 200:
            raise _problem_error(status, raw)
        try:
            page = parse_unique_json(raw)
        except (ValueError, UnicodeDecodeError) as exc:
            raise SdkError("invalid_search_page", "Invalid search JSON response.") from exc
        if (
            page.get("type") != "search_page"
            or page.get("protocol_version") != PROTOCOL_VERSION
            or page.get("world") != self.profile.world
        ):
            raise SdkError("invalid_search_page", "Search page header mismatch.")
        raw_events = page.get("events")
        if not isinstance(raw_events, list):
            raise SdkError("invalid_search_page", "Missing events array in search response.")
        parsed = [_parse_event(ev, self.profile.world) for ev in raw_events]
        return {
            "world": self.profile.world,
            "events": parsed,
            "next": page.get("next"),
            "outside_systems": OUTSIDE_SYSTEMS_NOT_GRANTED,
        }

    def find_event_by_record_id(self, record_id: str, *, max_pages: int = 10) -> CommonsEvent | None:
        cursor: str | None = None
        for _ in range(max(1, max_pages)):
            page = self.events(after=cursor)
            for ev in page.events:
                for key in ("message", "artifact_revision", "objection", "decline", "withdrawal"):
                    sub = ev.body.get(key)
                    if isinstance(sub, dict) and sub.get("id") == record_id:
                        return ev
            if not page.has_more:
                return None
            cursor = page.next_cursor
        return None

    def prepare_message(self, draft: MessageDraft) -> PreparedSubmission:
        disc = self.discover()
        if "messages.submit" not in disc.capabilities:
            raise SdkError("submit_unavailable", "Host does not advertise messages.submit.")
        if not draft.to or any(not clean_single_line(t, 1024) for t in draft.to):
            raise SdkError("invalid_recipients", "Message requires valid recipients.")
        rec_id = draft.record_id if draft.record_id is not None else f"message:sdk-{secrets.token_hex(16)}"
        if not clean_single_line(rec_id, 512):
            raise SdkError("invalid_draft", "Invalid message record id.")
        body: dict[str, Any] = {"text": draft.text}
        if draft.topic is not None:
            body["topic"] = draft.topic
        if draft.re is not None:
            body["re"] = draft.re
        payload = json.dumps(
            {
                "protocol_version": PROTOCOL_VERSION,
                "type": "message",
                "id": rec_id,
                "world": self.profile.world,
                "from": self.profile.principal,
                "to": draft.to,
                "body": body,
            },
            ensure_ascii=False,
            separators=(",", ":"),
        ).encode("utf-8")
        if disc.max_payload_bytes is not None and len(payload) > disc.max_payload_bytes:
            raise SdkError("post_too_large", "Serialized message exceeds host limit.")
        return PreparedSubmission(kind="message", record_type="message", record_id=rec_id, payload_bytes=payload)

    def _finish_collab(self, rec_type: str, rec_id: str, obj: dict[str, Any]) -> PreparedSubmission:
        disc = self.discover()
        if "collaboration.submit" not in disc.capabilities or disc.collaborate_url is None:
            raise SdkError("collaboration_unavailable", "Host does not advertise collaboration.submit.")
        payload = json.dumps(obj, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
        if disc.max_payload_bytes is not None and len(payload) > disc.max_payload_bytes:
            raise SdkError("post_too_large", "Serialized collaboration act exceeds host limit.")
        return PreparedSubmission(kind="collaboration", record_type=rec_type, record_id=rec_id, payload_bytes=payload)

    def prepare_artifact_revision(self, draft: ArtifactRevisionDraft) -> PreparedSubmission:
        rec_id = draft.record_id or f"collab:rev-{secrets.token_hex(16)}"
        if not clean_single_line(rec_id, 512):
            raise SdkError("invalid_draft", "Invalid record id.")
        obj = build_artifact_revision_payload(rec_id, self.profile.world, self.profile.principal, draft)
        return self._finish_collab("artifact_revision", rec_id, obj)

    def prepare_objection(self, draft: ObjectionDraft) -> PreparedSubmission:
        rec_id = draft.record_id or f"collab:obj-{secrets.token_hex(16)}"
        if not clean_single_line(rec_id, 512):
            raise SdkError("invalid_draft", "Invalid record id.")
        obj = build_target_act_payload(
            "objection", rec_id, self.profile.world, self.profile.principal,
            draft.artifact_id, draft.target_from, draft.revision, to=draft.to, body=draft.body,
        )
        return self._finish_collab("objection", rec_id, obj)

    def prepare_decline(self, draft: DeclineDraft) -> PreparedSubmission:
        rec_id = draft.record_id or f"collab:dec-{secrets.token_hex(16)}"
        if not clean_single_line(rec_id, 512):
            raise SdkError("invalid_draft", "Invalid record id.")
        obj = build_target_act_payload(
            "decline", rec_id, self.profile.world, self.profile.principal,
            draft.artifact_id, draft.target_from, draft.revision, to=draft.to, body=draft.body,
        )
        return self._finish_collab("decline", rec_id, obj)

    def prepare_withdrawal(self, draft: WithdrawalDraft) -> PreparedSubmission:
        rec_id = draft.record_id or f"collab:wdr-{secrets.token_hex(16)}"
        if not clean_single_line(rec_id, 512):
            raise SdkError("invalid_draft", "Invalid record id.")
        obj = build_target_act_payload(
            "withdrawal", rec_id, self.profile.world, self.profile.principal,
            draft.artifact_id, draft.target_from, draft.revision, to=None, body=draft.body,
        )
        return self._finish_collab("withdrawal", rec_id, obj)

    def submit_message(
        self,
        prepared: PreparedSubmission,
        *,
        condition: PrefixCondition | None = None,
    ) -> SubmitOutcome:
        if prepared.kind != "message":
            return SubmitOutcome(
                outcome="not_sent",
                code="wrong_endpoint",
                message="Collaboration acts must never be posted to /submit.",
            )
        disc = self.discover()
        url = (
            f"{disc.submit_url.rstrip('/')}/terms/{disc.submit_terms_revision}"
            if disc.submit_terms_revision is not None
            else disc.submit_url
        )
        return self._execute_submit(url, prepared, condition=condition, expected_terms=disc.submit_terms_revision)

    def submit_collaboration(
        self,
        prepared: PreparedSubmission,
        *,
        condition: PrefixCondition | None = None,
    ) -> SubmitOutcome:
        if prepared.kind != "collaboration":
            return SubmitOutcome(
                outcome="not_sent",
                code="wrong_endpoint",
                message="Messages must use submit_message, not endpoints.collaborate.",
            )
        disc = self.discover()
        if "collaboration.submit" not in disc.capabilities or disc.collaborate_url is None:
            return SubmitOutcome(
                outcome="not_sent",
                code="collaboration_unavailable",
                message="Host does not advertise collaboration.submit.",
            )
        return self._execute_submit(disc.collaborate_url, prepared, condition=condition, expected_terms=None)

    def _execute_submit(
        self,
        url: str,
        prepared: PreparedSubmission,
        *,
        condition: PrefixCondition | None,
        expected_terms: str | None,
    ) -> SubmitOutcome:
        headers: list[tuple[str, str]] = []
        if condition is not None:
            headers.extend(
                [
                    ("AgentCiv-If-Prefix-Sha256", condition.sha256),
                    ("AgentCiv-If-Prefix-Cursor", condition.cursor),
                ]
            )
        try:
            status, raw = self._authorized("POST", url, body=prepared.payload_bytes, headers=headers)
        except NotSentError as exc:
            return SubmitOutcome(outcome="not_sent", code=exc.code, status=exc.status, message=exc.message)
        except UncertainError as exc:
            return SubmitOutcome(outcome="uncertain", code=exc.code, status=exc.status, message=exc.message)

        if status == 200:
            receipt = self._parse_receipt(raw, prepared.record_id, expected_terms)
            if receipt is None:
                return SubmitOutcome(outcome="unusable_receipt", status=200)
            return SubmitOutcome(outcome="recorded", receipt=receipt, status=200)

        err = _problem_error(status, raw)
        if status == 409 and err.code == "id_conflict":
            return SubmitOutcome(outcome="id_conflict", code=err.code, status=status, message=err.message)
        if status in (410, 412) and (
            condition is not None or (expected_terms is not None and err.code == "terms_changed")
        ):
            return SubmitOutcome(outcome="not_recorded", code=err.code, status=status, message=err.message)
        if status in (400, 401, 403, 413, 415, 422):
            return SubmitOutcome(outcome="refused", code=err.code, status=status, message=err.message)
        return SubmitOutcome(outcome="unknown", code=err.code, status=status, message=err.message)

    def _parse_receipt(
        self,
        raw: bytes,
        expected_record_id: str,
        expected_terms: str | None,
    ) -> Receipt | None:
        try:
            doc = parse_unique_json(raw)
        except (ValueError, UnicodeDecodeError):
            return None
        if expected_terms is not None and doc.get("accepted_terms_revision") != expected_terms:
            return None
        if (
            doc.get("type") != "receipt"
            or doc.get("status") != "recorded"
            or doc.get("world") != self.profile.world
            or doc.get("record_id") != expected_record_id
        ):
            return None
        ev_id = doc.get("event_id")
        seq = doc.get("sequence")
        if not isinstance(ev_id, str) or not ev_id or type(seq) is not int or seq < 0:
            return None
        rev = doc.get("revision") if type(doc.get("revision")) is int else None
        acc = doc.get("accepted_terms_revision")
        return Receipt(
            world=self.profile.world,
            record_id=expected_record_id,
            event_id=ev_id,
            sequence=seq,
            revision=rev,
            accepted_terms_revision=acc if isinstance(acc, str) else None,
        )
