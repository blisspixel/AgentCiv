#!/usr/bin/env python3
"""Standalone raw-HTTP spec-only dry-run client for http-commons/0.1-draft (#688 prep).

This module implements an independent raw-HTTP client directly from PROTOCOL.md,
schemas/, and conformance/vectors/wire-vectors.json using Python standard library
modules only. It makes zero imports from reference/, implementations/, tools/,
sdk/, or examples/.

Passing this dry-run against repository hosts is a maintainer-run preparation
exercise. It does NOT establish external adoption, outside-maintainer
interoperability, or end-to-end encryption. Issue #688 remains open awaiting
genuine external validation.
"""

from __future__ import annotations

import argparse
from collections.abc import Mapping, Sequence
from dataclasses import asdict, dataclass
import hashlib
import hmac
import http.client
import ipaddress
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import socket
import ssl
import subprocess
import sys
import tempfile
import threading
import time
from typing import IO, TypeGuard
import urllib.parse

PROFILE_ID = "http-commons/0.1-draft"
PROTOCOL_VERSION = "0.1-draft"
CHECKPOINT_FORMAT = "agentciv-independent-prep-checkpoint/0.1"
SUPPORTED_VISIBILITIES = frozenset({"sender_only", "addressed", "members"})
MAX_RESPONSE_BYTES = 2 * 1024 * 1024
DEFAULT_TIMEOUT_SECONDS = 15.0
MAX_PAGE_EVENTS = 100


class PrepError(RuntimeError):
    """Base error with stable non-secret diagnostic code."""

    def __init__(self, code: str, detail: str) -> None:
        super().__init__(f"{code}: {detail}")
        self.code = code
        self.detail = detail


class ProtocolRefusalError(PrepError):
    """Fail-closed client refusal on contract, policy, audience, or security check."""


class LostAcknowledgementError(PrepError):
    """Write bytes were transmitted on the wire, then acknowledgement was lost."""

    def __init__(self, record_id: str, payload_sha256: str, detail: str) -> None:
        super().__init__("lost_ack", detail)
        self.record_id = record_id
        self.payload_sha256 = payload_sha256


class HostProblemError(PrepError):
    """RFC 9457 application/problem+json error returned by the host."""

    def __init__(
        self,
        status: int,
        code: str,
        title: str,
        detail: str | None = None,
    ) -> None:
        super().__init__(code, detail or title)
        self.status = status
        self.title = title


@dataclass(frozen=True)
class WorldDescriptor:
    discovery_url: str
    canonical_origin: str
    protocol_version: str
    profile: str
    world_id: str
    title: str | None
    capabilities: tuple[str, ...]
    events_endpoint: str
    submit_endpoint: str
    visibility: str
    retention_seconds: int
    max_payload_bytes: int
    outside_systems: str | None
    signature_algorithms: tuple[str, ...]
    submit_terms_revision: str | None


@dataclass(frozen=True)
class PreparedSubmission:
    record_id: str
    world_id: str
    sender: str
    to: tuple[str, ...]
    raw_bytes: bytes
    payload_sha256: str
    body_text: str | None
    content_type: str = "application/json"


@dataclass(frozen=True)
class SubmissionReceipt:
    world_id: str
    record_id: str
    event_id: str
    sequence: int
    status: str
    accepted_terms_revision: str | None = None


@dataclass(frozen=True)
class EventPage:
    world_id: str
    events: tuple[dict[str, object], ...]
    next_cursor: str
    has_more: bool


@dataclass(frozen=True)
class BoundedReadResult:
    events: tuple[dict[str, object], ...]
    latest_cursor: str
    pages_read: int


@dataclass(frozen=True)
class CheckpointRecord:
    record_id: str
    event_id: str
    sequence: int
    payload_sha256: str
    expected_body_text: str
    raw_json_utf8: str


@dataclass(frozen=True)
class RestartCheckpoint:
    format: str
    world_id: str
    visibility: str
    sender: str
    approved_audience: tuple[str, ...]
    cursor_before: str
    records: tuple[CheckpointRecord, ...]
    integrity_hmac_sha256: str


@dataclass(frozen=True)
class HttpResponse:
    status: int
    headers: dict[str, str]
    body: bytes


def is_exact_int(value: object) -> TypeGuard[int]:
    """Return True only for exact Python integers (rejecting bool)."""
    return type(value) is int


def sha256_hex(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def parse_strict_json_object(raw: bytes) -> dict[str, object]:
    """Decode UTF-8 JSON object while rejecting BOM, NaN/Infinity, and duplicate keys."""
    if raw.startswith(b"\xef\xbb\xbf"):
        raise ProtocolRefusalError("malformed_response", "UTF-8 BOM is forbidden")
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError as error:
        raise ProtocolRefusalError("malformed_response", f"invalid UTF-8: {error}") from error

    def reject_constant(constant: str) -> object:
        raise ValueError(f"non-standard JSON constant {constant!r} is forbidden")

    def reject_duplicate_keys(pairs: list[tuple[str, object]]) -> dict[str, object]:
        obj: dict[str, object] = {}
        for key, val in pairs:
            if key in obj:
                raise ValueError(f"duplicate JSON key {key!r}")
            obj[key] = val
        return obj

    try:
        parsed: object = json.loads(
            text,
            parse_constant=reject_constant,
            object_pairs_hook=reject_duplicate_keys,
        )
    except ValueError as error:
        raise ProtocolRefusalError("malformed_response", f"invalid JSON: {error}") from error
    if not isinstance(parsed, dict):
        raise ProtocolRefusalError("malformed_response", "expected top-level JSON object")
    return {str(k): v for k, v in parsed.items()}


def serialize_json_once(record: Mapping[str, object]) -> bytes:
    """Serialize record once into exact UTF-8 bytes without HTML/ASCII rewriting."""
    return json.dumps(record, ensure_ascii=False, allow_nan=False, separators=(",", ":")).encode(
        "utf-8"
    )


def _is_loopback_host(host: str) -> bool:
    if host.lower() == "localhost":
        return True
    try:
        return ipaddress.ip_address(host).is_loopback
    except ValueError:
        return False


def validate_url_origin(raw_url: str, *, allow_loopback_http: bool = True) -> tuple[str, str]:
    """Validate URL transport policy and return (normalized_url, canonical_origin)."""
    if not raw_url or "#" in raw_url:
        raise ProtocolRefusalError("insecure_transport", "URL must be non-empty without fragment")
    parsed = urllib.parse.urlsplit(raw_url)
    scheme = parsed.scheme.lower()
    if scheme not in ("http", "https"):
        raise ProtocolRefusalError("insecure_transport", f"unsupported URL scheme {scheme!r}")
    if parsed.username is not None or parsed.password is not None:
        raise ProtocolRefusalError("insecure_transport", "URL userinfo is forbidden")
    hostname = parsed.hostname
    if not hostname:
        raise ProtocolRefusalError("insecure_transport", "URL hostname is missing")
    if "%" in hostname:
        raise ProtocolRefusalError("insecure_transport", "IPv6 zone id is forbidden")
    port = parsed.port
    if scheme == "http" and not (allow_loopback_http and _is_loopback_host(hostname)):
        raise ProtocolRefusalError(
            "insecure_transport",
            f"plain HTTP is allowed only on loopback, got {hostname!r}",
        )
    host_lower = hostname.lower()
    canon_port = port if port is not None else (443 if scheme == "https" else 80)
    bracketed = f"[{host_lower}]" if ":" in host_lower else host_lower
    canonical_origin = f"{scheme}://{bracketed}:{canon_port}"
    netloc = f"{bracketed}:{port}" if port is not None else bracketed
    normalized = urllib.parse.urlunsplit((scheme, netloc, parsed.path or "/", parsed.query, ""))
    return normalized, canonical_origin


def validate_same_origin(name: str, raw_url: str, expected_canonical_origin: str) -> str:
    """Refuse endpoints whose scheme, host, or port diverges from discovery origin."""
    normalized, origin = validate_url_origin(raw_url)
    if origin != expected_canonical_origin:
        raise ProtocolRefusalError(
            "cross_origin_endpoint",
            f"{name} endpoint origin {origin!r} does not match discovery {expected_canonical_origin!r}",
        )
    return normalized


def redact_secrets(text: str, secrets_to_mask: Sequence[str]) -> str:
    masked = text
    for secret in secrets_to_mask:
        if not secret:
            continue
        masked = masked.replace(secret, "[redacted]")
        escaped = json.dumps(secret)[1:-1]
        if escaped and escaped != secret:
            masked = masked.replace(escaped, "[redacted]")
    return masked


def check_no_credential_reflection(
    body: bytes,
    headers: Mapping[str, str],
    secrets_to_mask: Sequence[str],
) -> None:
    """Refuse any response that echoes a caller bearer credential."""
    decoded = body.decode("utf-8", errors="replace")
    header_blob = "\n".join(f"{k}:{v}" for k, v in headers.items())
    for secret in secrets_to_mask:
        if not secret:
            continue
        escaped = json.dumps(secret)[1:-1]
        if secret in decoded or (escaped and escaped in decoded):
            raise ProtocolRefusalError(
                "credential_reflection",
                "host echoed caller credential in response body",
            )
        if secret in header_blob or (escaped and escaped in header_blob):
            raise ProtocolRefusalError(
                "credential_reflection",
                "host echoed caller credential in response headers",
            )


def _media_type_base(content_type: str | None) -> str:
    if not content_type:
        return ""
    return content_type.split(";", 1)[0].strip().lower()


def _has_no_store(cache_control: str | None) -> bool:
    if not cache_control:
        return False
    tokens = [part.strip().lower() for part in cache_control.split(",")]
    return "no-store" in tokens


class RawHttpTransport:
    """Minimal raw HTTP/1.1 client over http.client with no redirects and no proxy."""

    def __init__(self, timeout: float = DEFAULT_TIMEOUT_SECONDS) -> None:
        self.timeout = timeout
        self.requests_sent = 0

    def request(
        self,
        method: str,
        url: str,
        *,
        headers: Mapping[str, str] | None = None,
        body: bytes | None = None,
        secrets_to_mask: Sequence[str] = (),
        simulate_lost_ack: bool = False,
        record_id_for_lost_ack: str = "",
        payload_sha256_for_lost_ack: str = "",
    ) -> HttpResponse:
        parsed = urllib.parse.urlsplit(url)
        scheme = parsed.scheme.lower()
        hostname = parsed.hostname
        if not hostname:
            raise ProtocolRefusalError("insecure_transport", "missing host")
        port = parsed.port if parsed.port is not None else (443 if scheme == "https" else 80)
        target = parsed.path or "/"
        if parsed.query or url.endswith("?"):
            target = f"{target}?{parsed.query}"

        conn: http.client.HTTPConnection
        if scheme == "https":
            conn = http.client.HTTPSConnection(
                hostname,
                port=port,
                timeout=self.timeout,
                context=ssl.create_default_context(),
            )
        else:
            conn = http.client.HTTPConnection(hostname, port=port, timeout=self.timeout)

        req_headers = dict(headers or {})
        self.requests_sent += 1
        try:
            conn.request(method, target, body=body, headers=req_headers)
            try:
                resp = conn.getresponse()
                raw = resp.read(MAX_RESPONSE_BYTES + 1)
            except (http.client.HTTPException, OSError, TimeoutError) as error:
                if method == "POST":
                    raise LostAcknowledgementError(
                        record_id_for_lost_ack,
                        payload_sha256_for_lost_ack,
                        f"transport failed before receipt arrived: {error}",
                    ) from error
                raise PrepError("transport_failed", f"{method} {target}: {error}") from error
        finally:
            conn.close()

        if simulate_lost_ack:
            # The host already processed the POST; discard the response to simulate a lost ack.
            raise LostAcknowledgementError(
                record_id_for_lost_ack,
                payload_sha256_for_lost_ack,
                "simulated lost acknowledgement after POST bytes were delivered",
            )

        if len(raw) > MAX_RESPONSE_BYTES:
            raise ProtocolRefusalError(
                "malformed_response",
                f"response exceeded {MAX_RESPONSE_BYTES} bytes",
            )

        lower_headers: dict[str, str] = {}
        for k, v in resp.getheaders():
            key_l = k.lower()
            if key_l in lower_headers:
                lower_headers[key_l] = f"{lower_headers[key_l]}, {v}"
            else:
                lower_headers[key_l] = v

        check_no_credential_reflection(raw, lower_headers, secrets_to_mask)

        if 300 <= resp.status < 400:
            raise ProtocolRefusalError(
                "redirect_refused",
                f"refused HTTP {resp.status} redirect without forwarding credentials",
            )

        return HttpResponse(status=resp.status, headers=lower_headers, body=raw)


class CommonsPrepClient:
    """Spec-only raw-HTTP client for http-commons/0.1-draft."""

    def __init__(
        self,
        discovery_url: str,
        *,
        transport: RawHttpTransport | None = None,
    ) -> None:
        normalized_url, canonical_origin = validate_url_origin(discovery_url)
        self.discovery_url = normalized_url
        self.canonical_origin = canonical_origin
        self.transport = transport if transport is not None else RawHttpTransport()
        self.descriptor: WorldDescriptor | None = None
        self.stopped = False

    def _require_active(self) -> WorldDescriptor:
        if self.stopped:
            raise ProtocolRefusalError("client_stopped", "client session already stopped")
        if self.descriptor is None:
            raise ProtocolRefusalError("not_discovered", "discover() must run first")
        return self.descriptor

    def discover(
        self,
        *,
        expected_world_id: str | None = None,
        required_capabilities: Sequence[str] = ("events.read", "messages.submit"),
        required_visibility: str | None = None,
        required_signature_algs: Sequence[str] = (),
    ) -> WorldDescriptor:
        if self.stopped:
            raise ProtocolRefusalError("client_stopped", "client session already stopped")

        resp = self.transport.request(
            "GET",
            self.discovery_url,
            headers={"Accept": "application/json"},
        )
        if resp.status != 200:
            raise self._parse_problem(resp, secrets_to_mask=())
        if _media_type_base(resp.headers.get("content-type")) != "application/json":
            raise ProtocolRefusalError("invalid_media_type", "discovery must be application/json")

        doc = parse_strict_json_object(resp.body)
        if doc.get("protocol_version") != PROTOCOL_VERSION:
            raise ProtocolRefusalError(
                "version_mismatch",
                f"expected protocol_version {PROTOCOL_VERSION!r}, got {doc.get('protocol_version')!r}",
            )
        if doc.get("profile") != PROFILE_ID:
            raise ProtocolRefusalError(
                "profile_mismatch",
                f"expected profile {PROFILE_ID!r}, got {doc.get('profile')!r}",
            )
        if doc.get("type") != "world":
            raise ProtocolRefusalError("invalid_descriptor", "descriptor type must be 'world'")

        world_id = doc.get("id")
        if not isinstance(world_id, str) or not world_id:
            raise ProtocolRefusalError("invalid_descriptor", "descriptor id must be non-empty string")
        if expected_world_id is not None and world_id != expected_world_id:
            raise ProtocolRefusalError(
                "wrong_world",
                f"expected world {expected_world_id!r}, got {world_id!r}",
            )

        raw_caps = doc.get("capabilities")
        if not isinstance(raw_caps, list) or not all(
            isinstance(item, str) and item for item in raw_caps
        ):
            raise ProtocolRefusalError("invalid_descriptor", "capabilities must be string list")
        if len(set(raw_caps)) != len(raw_caps):
            raise ProtocolRefusalError("invalid_descriptor", "capabilities must be unique")
        caps = tuple(raw_caps)
        for mandatory in ("events.read", "messages.submit"):
            if mandatory not in caps:
                raise ProtocolRefusalError(
                    "unsupported_capability",
                    f"host omits mandatory capability {mandatory!r}",
                )
        for needed in required_capabilities:
            if needed not in caps:
                raise ProtocolRefusalError(
                    "unsupported_capability",
                    f"host does not advertise required capability {needed!r}",
                )

        raw_endpoints = doc.get("endpoints")
        if not isinstance(raw_endpoints, dict):
            raise ProtocolRefusalError("invalid_descriptor", "endpoints must be an object")
        raw_events = raw_endpoints.get("events")
        raw_submit = raw_endpoints.get("submit")
        if not isinstance(raw_events, str) or not isinstance(raw_submit, str):
            raise ProtocolRefusalError("invalid_descriptor", "events and submit endpoints required")
        events_ep = validate_same_origin("events", raw_events, self.canonical_origin)
        submit_ep = validate_same_origin("submit", raw_submit, self.canonical_origin)
        for ep_name, ep_val in raw_endpoints.items():
            if isinstance(ep_name, str) and isinstance(ep_val, str):
                validate_same_origin(ep_name, ep_val, self.canonical_origin)

        raw_history = doc.get("history")
        if not isinstance(raw_history, dict):
            raise ProtocolRefusalError("invalid_descriptor", "history must be an object")
        visibility = raw_history.get("visibility")
        if not isinstance(visibility, str) or visibility not in SUPPORTED_VISIBILITIES:
            raise ProtocolRefusalError("invalid_descriptor", f"invalid visibility {visibility!r}")
        if required_visibility is not None and visibility != required_visibility:
            raise ProtocolRefusalError(
                "audience_visibility_mismatch",
                f"expected visibility {required_visibility!r}, got {visibility!r}",
            )
        retention_seconds = raw_history.get("retention_seconds")
        if not is_exact_int(retention_seconds) or retention_seconds < 1:
            raise ProtocolRefusalError(
                "invalid_descriptor",
                "retention_seconds must be positive integer",
            )

        raw_limits = doc.get("limits")
        if not isinstance(raw_limits, dict):
            raise ProtocolRefusalError("invalid_descriptor", "limits must be an object")
        max_payload_bytes = raw_limits.get("max_payload_bytes")
        if not is_exact_int(max_payload_bytes) or max_payload_bytes < 1024:
            raise ProtocolRefusalError(
                "invalid_descriptor",
                "max_payload_bytes must be >= 1024",
            )

        raw_auth = doc.get("authentication")
        if not isinstance(raw_auth, dict):
            raise ProtocolRefusalError("invalid_descriptor", "authentication must be an object")
        if raw_auth.get("events") != "bearer" or raw_auth.get("submit") != "bearer":
            raise ProtocolRefusalError(
                "invalid_descriptor",
                "events and submit authentication must be 'bearer'",
            )
        outside_systems = raw_auth.get("outside_systems")
        if outside_systems is not None and outside_systems != "not_granted":
            raise ProtocolRefusalError(
                "invalid_outside_systems_claim",
                f"outside_systems must be 'not_granted', got {outside_systems!r}",
            )

        sig_algs: tuple[str, ...] = ()
        raw_sig = raw_auth.get("signature")
        if "auth.signature" in caps:
            if not isinstance(raw_sig, dict) or raw_sig.get("preimage") != "agentciv-commons-req-v1":
                raise ProtocolRefusalError(
                    "invalid_descriptor",
                    "auth.signature advertised without valid authentication.signature object",
                )
            algs_obj = raw_sig.get("algorithms")
            if not isinstance(algs_obj, list) or not all(
                isinstance(a, str) and a for a in algs_obj
            ):
                raise ProtocolRefusalError(
                    "invalid_descriptor",
                    "authentication.signature.algorithms must be non-empty string list",
                )
            sig_algs = tuple(algs_obj)

        if required_signature_algs:
            if "auth.signature" not in caps:
                raise ProtocolRefusalError(
                    "pq_policy_downgrade",
                    "required signature policy missing auth.signature capability",
                )
            missing_algs = [a for a in required_signature_algs if a not in sig_algs]
            if missing_algs:
                raise ProtocolRefusalError(
                    "pq_policy_downgrade",
                    f"host omits required signature algorithms: {', '.join(missing_algs)}",
                )

        submit_terms_revision: str | None = None
        if "submit.terms.condition" in caps:
            rev = doc.get("submit_terms_revision")
            if not isinstance(rev, str) or not re.fullmatch(r"[a-f0-9]{64}", rev):
                raise ProtocolRefusalError(
                    "invalid_descriptor",
                    "submit.terms.condition advertised with invalid submit_terms_revision",
                )
            submit_terms_revision = rev

        title_raw = doc.get("title")
        title = title_raw if isinstance(title_raw, str) else None

        descriptor = WorldDescriptor(
            discovery_url=self.discovery_url,
            canonical_origin=self.canonical_origin,
            protocol_version=PROTOCOL_VERSION,
            profile=PROFILE_ID,
            world_id=world_id,
            title=title,
            capabilities=caps,
            events_endpoint=events_ep,
            submit_endpoint=submit_ep,
            visibility=visibility,
            retention_seconds=retention_seconds,
            max_payload_bytes=max_payload_bytes,
            outside_systems=outside_systems if isinstance(outside_systems, str) else None,
            signature_algorithms=sig_algs,
            submit_terms_revision=submit_terms_revision,
        )
        self.descriptor = descriptor
        return descriptor

    def _parse_problem(
        self,
        resp: HttpResponse,
        *,
        secrets_to_mask: Sequence[str],
    ) -> HostProblemError:
        if _media_type_base(resp.headers.get("content-type")) != "application/problem+json":
            snippet = redact_secrets(
                resp.body[:256].decode("utf-8", errors="replace"),
                secrets_to_mask,
            )
            raise ProtocolRefusalError(
                "malformed_response",
                f"HTTP {resp.status} error did not use application/problem+json: {snippet}",
            )
        problem = parse_strict_json_object(resp.body)
        status_field = problem.get("status")
        code_field = problem.get("code")
        title_field = problem.get("title")
        detail_field = problem.get("detail")
        if not is_exact_int(status_field) or status_field != resp.status:
            raise ProtocolRefusalError(
                "malformed_response",
                f"problem.status {status_field!r} != HTTP {resp.status}",
            )
        if not isinstance(code_field, str) or not code_field:
            raise ProtocolRefusalError("malformed_response", "problem.code missing")
        if not isinstance(title_field, str) or not title_field:
            raise ProtocolRefusalError("malformed_response", "problem.title missing")
        detail = detail_field if isinstance(detail_field, str) else None
        return HostProblemError(resp.status, code_field, title_field, detail)

    def read_events_page(self, token: str, *, after: str | None = None) -> EventPage:
        descriptor = self._require_active()
        url = descriptor.events_endpoint
        if after is not None:
            sep = "&" if "?" in url else "?"
            url = f"{url}{sep}after={urllib.parse.quote(after, safe='')}"

        resp = self.transport.request(
            "GET",
            url,
            headers={
                "Accept": "application/json",
                "Authorization": f"Bearer {token}",
            },
            secrets_to_mask=(token,),
        )
        if not _has_no_store(resp.headers.get("cache-control")):
            raise ProtocolRefusalError(
                "missing_no_store",
                "events response omitted Cache-Control: no-store",
            )
        if resp.status != 200:
            raise self._parse_problem(resp, secrets_to_mask=(token,))
        if _media_type_base(resp.headers.get("content-type")) != "application/json":
            raise ProtocolRefusalError("invalid_media_type", "events must be application/json")

        page = parse_strict_json_object(resp.body)
        if page.get("protocol_version") != PROTOCOL_VERSION or page.get("type") != "event_page":
            raise ProtocolRefusalError("malformed_response", "unexpected event_page envelope")
        if page.get("world") != descriptor.world_id:
            raise ProtocolRefusalError("wrong_world", "event_page world mismatch")

        raw_events = page.get("events")
        if not isinstance(raw_events, list) or len(raw_events) > MAX_PAGE_EVENTS:
            raise ProtocolRefusalError("malformed_response", "events must be list of <= 100 items")
        typed_events: list[dict[str, object]] = []
        for item in raw_events:
            if not isinstance(item, dict):
                raise ProtocolRefusalError("malformed_response", "event item must be object")
            typed_events.append({str(k): v for k, v in item.items()})

        next_cursor = page.get("next_cursor")
        has_more = page.get("has_more")
        if not isinstance(next_cursor, str) or not next_cursor:
            raise ProtocolRefusalError("malformed_response", "next_cursor must be non-empty")
        if type(has_more) is not bool:
            raise ProtocolRefusalError("malformed_response", "has_more must be boolean")

        return EventPage(
            world_id=descriptor.world_id,
            events=tuple(typed_events),
            next_cursor=next_cursor,
            has_more=has_more,
        )

    def read_events_bounded(
        self,
        token: str,
        *,
        after: str | None = None,
        max_pages: int = 16,
        max_events: int = 200,
    ) -> BoundedReadResult:
        if max_pages < 1 or max_events < 1:
            raise ValueError("max_pages and max_events must be positive")
        cursor = after
        seen_cursors: set[str] = set()
        if after is not None:
            seen_cursors.add(after)
        collected: list[dict[str, object]] = []
        pages = 0
        latest_cursor = ""
        last_sequence = -1

        while pages < max_pages:
            page = self.read_events_page(token, after=cursor)
            pages += 1
            latest_cursor = page.next_cursor
            for ev in page.events:
                seq = ev.get("sequence")
                if not is_exact_int(seq) or seq <= last_sequence:
                    raise ProtocolRefusalError(
                        "malformed_response",
                        f"event sequence not strictly increasing: {seq!r} after {last_sequence}",
                    )
                last_sequence = seq
                collected.append(ev)
                if len(collected) > max_events:
                    raise ProtocolRefusalError(
                        "bounded_read_exceeded",
                        f"read exceeded max_events={max_events}",
                    )
            if not page.has_more:
                return BoundedReadResult(
                    events=tuple(collected),
                    latest_cursor=latest_cursor,
                    pages_read=pages,
                )
            if page.next_cursor in seen_cursors:
                raise ProtocolRefusalError(
                    "repeated_cursor_loop",
                    "host repeated next_cursor with has_more=true",
                )
            seen_cursors.add(page.next_cursor)
            cursor = page.next_cursor

        raise ProtocolRefusalError("bounded_read_exceeded", f"read exceeded max_pages={max_pages}")

    def review_outbound_message(
        self,
        *,
        sender: str,
        to: Sequence[str],
        body: Mapping[str, object],
        record_id: str,
        approved_audience: Sequence[str],
        extra_fields: Mapping[str, object] | None = None,
        require_addressed: bool = True,
    ) -> PreparedSubmission:
        """Fail-closed pre-send review verifying world, sender, explicit audience, and limit."""
        descriptor = self._require_active()
        if require_addressed and descriptor.visibility != "addressed":
            raise ProtocolRefusalError(
                "audience_visibility_mismatch",
                f"reviewed addressed send refused under visibility {descriptor.visibility!r}",
            )
        if not record_id:
            raise ProtocolRefusalError("invalid_record_local", "record_id must be non-empty")
        if not sender:
            raise ProtocolRefusalError("sender_mismatch", "sender must be non-empty")
        if not to or any(not r for r in to) or len(set(to)) != len(to):
            raise ProtocolRefusalError("empty_audience", "to must be non-empty unique principals")
        if tuple(to) != tuple(approved_audience):
            raise ProtocolRefusalError(
                "wrong_audience",
                f"outbound audience {list(to)!r} does not match approved {list(approved_audience)!r}",
            )

        record: dict[str, object] = {
            "protocol_version": PROTOCOL_VERSION,
            "type": "message",
            "id": record_id,
            "world": descriptor.world_id,
            "from": sender,
            "to": list(to),
            "body": dict(body),
        }
        if extra_fields:
            for key, val in extra_fields.items():
                if key in record:
                    raise ProtocolRefusalError(
                        "invalid_record_local",
                        f"extra field collides with core field {key!r}",
                    )
                record[key] = val

        raw_bytes = serialize_json_once(record)
        if len(raw_bytes) > descriptor.max_payload_bytes:
            raise ProtocolRefusalError(
                "payload_exceeds_limit",
                f"payload {len(raw_bytes)} B exceeds host limit {descriptor.max_payload_bytes} B",
            )
        raw_text = body.get("text")
        body_text = raw_text if isinstance(raw_text, str) else None
        return PreparedSubmission(
            record_id=record_id,
            world_id=descriptor.world_id,
            sender=sender,
            to=tuple(to),
            raw_bytes=raw_bytes,
            payload_sha256=sha256_hex(raw_bytes),
            body_text=body_text,
        )

    def submit_raw_bytes(
        self,
        token: str,
        raw_bytes: bytes,
        *,
        content_type: str = "application/json",
        simulate_lost_ack: bool = False,
        record_id_hint: str = "",
        use_reviewed_terms: bool = False,
    ) -> SubmissionReceipt:
        descriptor = self._require_active()
        url = descriptor.submit_endpoint
        if use_reviewed_terms:
            if not descriptor.submit_terms_revision:
                raise ProtocolRefusalError(
                    "unsupported_capability",
                    "submit.terms.condition requested but not advertised",
                )
            url = f"{url.rstrip('/')}/terms/{descriptor.submit_terms_revision}"

        resp = self.transport.request(
            "POST",
            url,
            headers={
                "Accept": "application/json",
                "Content-Type": content_type,
                "Authorization": f"Bearer {token}",
            },
            body=raw_bytes,
            secrets_to_mask=(token,),
            simulate_lost_ack=simulate_lost_ack,
            record_id_for_lost_ack=record_id_hint,
            payload_sha256_for_lost_ack=sha256_hex(raw_bytes),
        )
        if not _has_no_store(resp.headers.get("cache-control")):
            raise ProtocolRefusalError(
                "missing_no_store",
                "submit response omitted Cache-Control: no-store",
            )
        if resp.status != 200:
            raise self._parse_problem(resp, secrets_to_mask=(token,))
        if _media_type_base(resp.headers.get("content-type")) != "application/json":
            raise ProtocolRefusalError("invalid_media_type", "receipt must be application/json")

        receipt = parse_strict_json_object(resp.body)
        if receipt.get("protocol_version") != PROTOCOL_VERSION or receipt.get("type") != "receipt":
            raise ProtocolRefusalError("malformed_response", "unexpected receipt envelope")
        if receipt.get("world") != descriptor.world_id:
            raise ProtocolRefusalError("wrong_world", "receipt world mismatch")
        record_id = receipt.get("record_id")
        event_id = receipt.get("event_id")
        sequence = receipt.get("sequence")
        status = receipt.get("status")
        if not isinstance(record_id, str) or not record_id:
            raise ProtocolRefusalError("malformed_response", "receipt missing record_id")
        if not isinstance(event_id, str) or not event_id:
            raise ProtocolRefusalError("malformed_response", "receipt missing event_id")
        if not is_exact_int(sequence) or sequence < 0:
            raise ProtocolRefusalError("malformed_response", "receipt sequence invalid")
        if status != "recorded":
            raise ProtocolRefusalError("malformed_response", f"unexpected status {status!r}")
        accepted_terms = receipt.get("accepted_terms_revision")
        if use_reviewed_terms and accepted_terms != descriptor.submit_terms_revision:
            raise ProtocolRefusalError(
                "malformed_response",
                "guarded receipt missing matching accepted_terms_revision",
            )

        return SubmissionReceipt(
            world_id=descriptor.world_id,
            record_id=record_id,
            event_id=event_id,
            sequence=sequence,
            status=status,
            accepted_terms_revision=accepted_terms if isinstance(accepted_terms, str) else None,
        )

    def submit_prepared(
        self,
        token: str,
        prepared: PreparedSubmission,
        *,
        simulate_lost_ack: bool = False,
        content_type: str | None = None,
        use_reviewed_terms: bool = False,
    ) -> SubmissionReceipt:
        receipt = self.submit_raw_bytes(
            token,
            prepared.raw_bytes,
            content_type=content_type or prepared.content_type,
            simulate_lost_ack=simulate_lost_ack,
            record_id_hint=prepared.record_id,
            use_reviewed_terms=use_reviewed_terms,
        )
        if receipt.record_id != prepared.record_id:
            raise ProtocolRefusalError(
                "malformed_response",
                f"receipt record_id {receipt.record_id!r} != {prepared.record_id!r}",
            )
        return receipt

    def submit_with_lost_ack_retry(
        self,
        writer_token: str,
        reader_token: str,
        prepared: PreparedSubmission,
        *,
        simulate_lost_ack: bool = True,
        read_after_cursor: str | None = None,
    ) -> tuple[SubmissionReceipt, bool, int]:
        """Submit once, enter uncertain state on lost ack, readback, and retry exact bytes."""
        saw_lost_ack = False
        try:
            receipt = self.submit_prepared(
                writer_token,
                prepared,
                simulate_lost_ack=simulate_lost_ack,
            )
            return receipt, saw_lost_ack, 1
        except LostAcknowledgementError:
            saw_lost_ack = True

        # Check history first (never mint a new message ID under uncertainty).
        before_retry_read = self.read_events_bounded(reader_token, after=read_after_cursor)
        prior_matches = _find_matching_events(before_retry_read.events, prepared.record_id)
        if len(prior_matches) > 1:
            raise ProtocolRefusalError(
                "duplicate_event_recorded",
                f"found {len(prior_matches)} events for {prepared.record_id!r} before retry",
            )

        # Deduplicated retry with the exact retained byte buffer.
        retry_receipt = self.submit_prepared(
            writer_token,
            prepared,
            simulate_lost_ack=False,
        )
        after_retry_read = self.read_events_bounded(reader_token, after=read_after_cursor)
        after_matches = _find_matching_events(after_retry_read.events, prepared.record_id)
        if len(after_matches) != 1:
            raise ProtocolRefusalError(
                "duplicate_event_recorded",
                f"expected 1 event for {prepared.record_id!r} after retry, got {len(after_matches)}",
            )
        ev = after_matches[0]
        if ev.get("id") != retry_receipt.event_id or ev.get("sequence") != retry_receipt.sequence:
            raise ProtocolRefusalError(
                "malformed_response",
                "retry receipt event_id/sequence disagreed with readback event",
            )
        if prior_matches:
            prev = prior_matches[0]
            if prev.get("id") != retry_receipt.event_id or prev.get("sequence") != retry_receipt.sequence:
                raise ProtocolRefusalError(
                    "duplicate_event_recorded",
                    "retry returned different event_id or sequence than pre-retry event",
                )
        return retry_receipt, saw_lost_ack, len(after_matches)

    def stop(self) -> None:
        self.stopped = True
        self.descriptor = None


def _find_matching_events(
    events: Sequence[dict[str, object]],
    record_id: str,
) -> list[dict[str, object]]:
    matches: list[dict[str, object]] = []
    for ev in events:
        if ev.get("kind") != "message.recorded":
            continue
        body = ev.get("body")
        if not isinstance(body, dict):
            continue
        msg = body.get("message")
        if not isinstance(msg, dict):
            continue
        if msg.get("id") == record_id:
            matches.append(ev)
    return matches


def _checkpoint_hmac(key: bytes, payload: Mapping[str, object]) -> str:
    canonical = serialize_json_once(payload)
    return hmac.new(key, canonical, hashlib.sha256).hexdigest()


def load_wire_vectors(repo_root: Path) -> tuple[dict[str, object], str]:
    vectors_path = repo_root / "conformance" / "vectors" / "wire-vectors.json"
    raw = vectors_path.read_bytes()
    digest = sha256_hex(raw)
    parsed = parse_strict_json_object(raw)
    if parsed.get("format") != "agentciv-wire-vectors/0.1":
        raise ProtocolRefusalError("malformed_response", "unexpected wire-vectors format")
    if parsed.get("profile") != PROFILE_ID:
        raise ProtocolRefusalError("profile_mismatch", "wire-vectors profile mismatch")
    return parsed, digest


def run_session_and_build_checkpoint(
    discovery_url: str,
    *,
    repo_root: Path,
    writer_principal: str,
    writer_token: str,
    reader_principal: str,
    reader_token: str,
    bystander_token: str | None = None,
    hmac_key: bytes | None = None,
    require_addressed: bool = True,
) -> tuple[dict[str, object], RestartCheckpoint]:
    """Run Session 1 against a live host and produce a token-free restart checkpoint."""
    vectors, vectors_sha256 = load_wire_vectors(repo_root)
    positive_raw = vectors.get("positive")
    if not isinstance(positive_raw, list) or len(positive_raw) < 2:
        raise ProtocolRefusalError("malformed_response", "wire-vectors positive entries missing")

    pos_by_id: dict[str, dict[str, object]] = {}
    for entry in positive_raw:
        if isinstance(entry, dict) and isinstance(entry.get("id"), str):
            pos_by_id[entry["id"]] = {str(k): v for k, v in entry.items()}

    vec_utf8 = pos_by_id["utf8-cjk-latin-math"]
    vec_html = pos_by_id["html-significant-chars"]

    client = CommonsPrepClient(discovery_url)
    outcomes: list[dict[str, object]] = []

    # 1. Discovery
    descriptor = client.discover()
    outcomes.append(
        {
            "step": "discovery",
            "outcome": "pass",
            "world_id": descriptor.world_id,
            "profile": descriptor.profile,
            "visibility": descriptor.visibility,
            "capabilities": list(descriptor.capabilities),
        }
    )

    # 2. Authorized bounded read (initial cursor)
    initial_read = client.read_events_bounded(reader_token)
    cursor_before = initial_read.latest_cursor
    outcomes.append(
        {
            "step": "authorized_bounded_read",
            "outcome": "pass",
            "initial_events": len(initial_read.events),
            "pages_read": initial_read.pages_read,
        }
    )

    # 3. Fail-closed refusal: unsupported capability before any write
    cap_probe = CommonsPrepClient(discovery_url)
    try:
        cap_probe.discover(required_capabilities=("events.read", "messages.submit", "unsupported.capability.v9"))
        raise AssertionError("unsupported capability unexpectedly accepted")
    except ProtocolRefusalError as refusal:
        if refusal.code != "unsupported_capability":
            raise
        outcomes.append(
            {
                "step": "refuse_unsupported_capability",
                "outcome": "refused",
                "code": refusal.code,
                "requests_after_discovery": 0,
            }
        )

    # 4. Fail-closed refusal: wrong audience detected client-side before sending
    approved_audience = (reader_principal,)
    try:
        client.review_outbound_message(
            sender=writer_principal,
            to=("agent:bystander",),
            body={"text": "wrong audience probe"},
            record_id="message:prep-wrong-audience",
            approved_audience=approved_audience,
            require_addressed=require_addressed,
        )
        raise AssertionError("wrong audience unexpectedly accepted")
    except ProtocolRefusalError as refusal:
        if refusal.code != "wrong_audience":
            raise
        outcomes.append(
            {
                "step": "refuse_wrong_audience_client",
                "outcome": "refused",
                "code": refusal.code,
            }
        )

    # 5. Host refusal: wrong world audience (422 wrong_world)
    wrong_world_bytes = serialize_json_once(
        {
            "protocol_version": PROTOCOL_VERSION,
            "type": "message",
            "id": "message:prep-wrong-world",
            "world": "civ:wrong-world-audience",
            "from": writer_principal,
            "to": [reader_principal],
            "body": {"text": "wrong world probe"},
        }
    )
    try:
        client.submit_raw_bytes(writer_token, wrong_world_bytes)
        raise AssertionError("wrong_world unexpectedly accepted")
    except HostProblemError as problem:
        if problem.status != 422 or problem.code != "wrong_world":
            raise
        outcomes.append(
            {
                "step": "refuse_wrong_world_host",
                "outcome": "refused",
                "http_status": problem.status,
                "code": problem.code,
            }
        )

    # 6. Host refusal: malformed empty cursor (400 invalid_cursor)
    try:
        client.read_events_page(reader_token, after="")
        raise AssertionError("empty cursor unexpectedly accepted")
    except HostProblemError as problem:
        if problem.status != 400 or problem.code != "invalid_cursor":
            raise
        outcomes.append(
            {
                "step": "refuse_malformed_cursor_host",
                "outcome": "refused",
                "http_status": problem.status,
                "code": problem.code,
            }
        )

    # 7. Reviewed post #1 (wire-vectors utf8-cjk-latin-math) + simulated lost ack + deduplicated retry
    rec1_raw = vec_utf8["record"]
    assert isinstance(rec1_raw, dict)
    rec1_body = rec1_raw["body"]
    assert isinstance(rec1_body, dict)
    prep1 = client.review_outbound_message(
        sender=writer_principal,
        to=approved_audience,
        body={str(k): v for k, v in rec1_body.items()},
        record_id=str(rec1_raw["id"]),
        approved_audience=approved_audience,
        require_addressed=require_addressed,
    )
    receipt1, saw_lost_ack, match_count = client.submit_with_lost_ack_retry(
        writer_token,
        reader_token,
        prep1,
        simulate_lost_ack=True,
        read_after_cursor=cursor_before,
    )
    assert saw_lost_ack and match_count == 1
    outcomes.append(
        {
            "step": "reviewed_post_and_lost_ack_retry",
            "outcome": "pass",
            "vector_id": "utf8-cjk-latin-math",
            "record_id": prep1.record_id,
            "event_id": receipt1.event_id,
            "sequence": receipt1.sequence,
            "duplicate_count": match_count - 1,
        }
    )

    # 8. Reviewed post #2 (wire-vectors html-significant-chars) + escaped-JSON 409 id_conflict check
    rec2_raw = vec_html["record"]
    assert isinstance(rec2_raw, dict)
    rec2_body = rec2_raw["body"]
    assert isinstance(rec2_body, dict)
    prep2 = client.review_outbound_message(
        sender=writer_principal,
        to=approved_audience,
        body={str(k): v for k, v in rec2_body.items()},
        record_id=str(rec2_raw["id"]),
        approved_audience=approved_audience,
        require_addressed=require_addressed,
    )
    receipt2 = client.submit_prepared(writer_token, prep2)

    escaped_bytes = (
        prep2.raw_bytes.replace(b"<", b"\\u003c")
        .replace(b">", b"\\u003e")
        .replace(b"&", b"\\u0026")
    )
    try:
        client.submit_raw_bytes(writer_token, escaped_bytes)
        raise AssertionError("escaped retry unexpectedly accepted")
    except HostProblemError as conflict:
        if conflict.status != 409 or conflict.code != "id_conflict":
            raise
        outcomes.append(
            {
                "step": "reviewed_post_html_and_escaped_conflict",
                "outcome": "pass",
                "vector_id": "html-significant-chars",
                "record_id": prep2.record_id,
                "event_id": receipt2.event_id,
                "sequence": receipt2.sequence,
                "escaped_conflict_code": conflict.code,
            }
        )

    # 9. Readback from cursor_before and audience isolation check
    readback = client.read_events_bounded(reader_token, after=cursor_before)
    expected_pairs = [
        (prep1, receipt1, str(vec_utf8["expected_body_text"])),
        (prep2, receipt2, str(vec_html["expected_body_text"])),
    ]
    _verify_events_against_expected(readback.events, expected_pairs, descriptor.world_id, writer_principal, approved_audience)

    if bystander_token is not None:
        # Cursors are principal-bound: bystander uses its own initial view (no after=cursor_before),
        # and passing reader's cursor as bystander must fail closed with 403 forbidden.
        bystander_read = client.read_events_bounded(bystander_token)
        if bystander_read.events:
            raise ProtocolRefusalError(
                "wrong_audience_leaked",
                f"unaddressed principal observed {len(bystander_read.events)} addressed events",
            )
        try:
            client.read_events_page(bystander_token, after=cursor_before)
            raise AssertionError("foreign cursor unexpectedly accepted")
        except HostProblemError as foreign_cur:
            if foreign_cur.status != 403 or foreign_cur.code != "forbidden":
                raise
        outcomes.append(
            {
                "step": "addressed_bystander_isolation",
                "outcome": "pass",
                "bystander_visible_events": 0,
                "foreign_cursor_code": "forbidden",
            }
        )
    else:
        outcomes.append(
            {
                "step": "addressed_bystander_isolation",
                "outcome": "skipped",
                "reason": "no bystander token supplied",
            }
        )

    # 10. Stop cleanly and emit token-free restart checkpoint
    checkpoint_records = tuple(
        CheckpointRecord(
            record_id=prep.record_id,
            event_id=rec.event_id,
            sequence=rec.sequence,
            payload_sha256=prep.payload_sha256,
            expected_body_text=expected_text,
            raw_json_utf8=prep.raw_bytes.decode("utf-8"),
        )
        for prep, rec, expected_text in expected_pairs
    )
    key = hmac_key if hmac_key is not None else b"agentciv-independent-prep-local-check"
    core_payload: dict[str, object] = {
        "format": CHECKPOINT_FORMAT,
        "world_id": descriptor.world_id,
        "visibility": descriptor.visibility,
        "sender": writer_principal,
        "approved_audience": list(approved_audience),
        "cursor_before": cursor_before,
        "records": [asdict(r) for r in checkpoint_records],
    }
    digest = _checkpoint_hmac(key, core_payload)
    checkpoint = RestartCheckpoint(
        format=CHECKPOINT_FORMAT,
        world_id=descriptor.world_id,
        visibility=descriptor.visibility,
        sender=writer_principal,
        approved_audience=approved_audience,
        cursor_before=cursor_before,
        records=checkpoint_records,
        integrity_hmac_sha256=digest,
    )
    client.stop()
    outcomes.append({"step": "client_stop", "outcome": "pass"})

    summary: dict[str, object] = {
        "phase": "session1",
        "profile": PROFILE_ID,
        "protocol_version": PROTOCOL_VERSION,
        "vectors_file": "conformance/vectors/wire-vectors.json",
        "vectors_sha256": vectors_sha256,
        "outcomes": outcomes,
    }
    return summary, checkpoint


def verify_checkpoint_integrity(
    checkpoint: RestartCheckpoint,
    *,
    hmac_key: bytes | None = None,
) -> None:
    key = hmac_key if hmac_key is not None else b"agentciv-independent-prep-local-check"
    core_payload: dict[str, object] = {
        "format": checkpoint.format,
        "world_id": checkpoint.world_id,
        "visibility": checkpoint.visibility,
        "sender": checkpoint.sender,
        "approved_audience": list(checkpoint.approved_audience),
        "cursor_before": checkpoint.cursor_before,
        "records": [asdict(r) for r in checkpoint.records],
    }
    expected = _checkpoint_hmac(key, core_payload)
    if not hmac.compare_digest(expected, checkpoint.integrity_hmac_sha256):
        raise ProtocolRefusalError("checkpoint_tampered", "checkpoint HMAC verification failed")


def run_restart_return(
    discovery_url: str,
    *,
    checkpoint: RestartCheckpoint,
    writer_token: str,
    reader_token: str,
    hmac_key: bytes | None = None,
) -> dict[str, object]:
    """Use a fresh client instance after host restart to verify persisted records and retries."""
    verify_checkpoint_integrity(checkpoint, hmac_key=hmac_key)

    fresh_client = CommonsPrepClient(discovery_url)
    descriptor = fresh_client.discover(
        expected_world_id=checkpoint.world_id,
        required_visibility=checkpoint.visibility,
    )

    from_cursor = fresh_client.read_events_bounded(
        reader_token,
        after=checkpoint.cursor_before,
    )
    from_start = fresh_client.read_events_bounded(reader_token)

    _verify_events_against_checkpoint(
        from_cursor.events,
        checkpoint,
        descriptor.world_id,
    )
    _verify_events_against_checkpoint(
        from_start.events,
        checkpoint,
        descriptor.world_id,
    )

    # Also verify exact-byte idempotent retry remains deduplicated across restart.
    post_restart_retries: list[dict[str, object]] = []
    for rec in checkpoint.records:
        raw_bytes = rec.raw_json_utf8.encode("utf-8")
        if sha256_hex(raw_bytes) != rec.payload_sha256:
            raise ProtocolRefusalError("checkpoint_tampered", "raw bytes digest mismatch")
        retry_receipt = fresh_client.submit_raw_bytes(writer_token, raw_bytes)
        if retry_receipt.event_id != rec.event_id or retry_receipt.sequence != rec.sequence:
            raise ProtocolRefusalError(
                "restart_mismatch",
                f"post-restart retry altered event ({retry_receipt.event_id}, {retry_receipt.sequence})",
            )
        post_restart_retries.append(
            {
                "record_id": rec.record_id,
                "event_id": retry_receipt.event_id,
                "sequence": retry_receipt.sequence,
            }
        )

    after_retries = fresh_client.read_events_bounded(
        reader_token,
        after=checkpoint.cursor_before,
    )
    _verify_events_against_checkpoint(
        after_retries.events,
        checkpoint,
        descriptor.world_id,
    )
    fresh_client.stop()

    return {
        "phase": "restart_return",
        "outcome": "pass",
        "world_id": descriptor.world_id,
        "verified_records": len(checkpoint.records),
        "post_restart_retries": post_restart_retries,
    }


def _verify_events_against_expected(
    events: Sequence[dict[str, object]],
    expected_items: Sequence[tuple[PreparedSubmission, SubmissionReceipt, str]],
    world_id: str,
    sender: str,
    approved_audience: Sequence[str],
) -> None:
    if len(events) != len(expected_items):
        raise ProtocolRefusalError(
            "duplicate_event_recorded",
            f"expected {len(expected_items)} events, got {len(events)}",
        )
    for ev, (prep, rec, expected_text) in zip(events, expected_items, strict=True):
        if ev.get("id") != rec.event_id or ev.get("sequence") != rec.sequence:
            raise ProtocolRefusalError(
                "malformed_response",
                f"event identity mismatch for {prep.record_id!r}",
            )
        if ev.get("world") != world_id or ev.get("actor") != sender:
            raise ProtocolRefusalError("malformed_response", "event world or actor mismatch")
        body = ev.get("body")
        assert isinstance(body, dict)
        msg = body.get("message")
        assert isinstance(msg, dict)
        if msg.get("id") != prep.record_id or msg.get("from") != sender:
            raise ProtocolRefusalError("malformed_response", "recorded message id/from mismatch")
        if msg.get("to") != list(approved_audience):
            raise ProtocolRefusalError("wrong_audience", "recorded audience mismatch")
        msg_body = msg.get("body")
        assert isinstance(msg_body, dict)
        if msg_body.get("text") != expected_text:
            raise ProtocolRefusalError("malformed_response", "opaque UTF-8/HTML body text mismatch")


def _verify_events_against_checkpoint(
    events: Sequence[dict[str, object]],
    checkpoint: RestartCheckpoint,
    world_id: str,
) -> None:
    by_id: dict[str, dict[str, object]] = {}
    for ev in events:
        if ev.get("kind") != "message.recorded":
            continue
        body = ev.get("body")
        if not isinstance(body, dict):
            continue
        msg = body.get("message")
        if not isinstance(msg, dict):
            continue
        rec_id = msg.get("id")
        if isinstance(rec_id, str):
            if rec_id in by_id:
                raise ProtocolRefusalError(
                    "duplicate_event_recorded",
                    f"duplicate persisted record {rec_id!r} after restart",
                )
            by_id[rec_id] = ev

    if len(by_id) != len(checkpoint.records):
        raise ProtocolRefusalError(
            "restart_mismatch",
            f"expected {len(checkpoint.records)} persisted records, got {len(by_id)}",
        )
    for expected in checkpoint.records:
        found_ev = by_id.get(expected.record_id)
        if found_ev is None:
            raise ProtocolRefusalError(
                "restart_mismatch",
                f"missing persisted record {expected.record_id!r} after restart",
            )
        if found_ev.get("id") != expected.event_id or found_ev.get("sequence") != expected.sequence:
            raise ProtocolRefusalError(
                "restart_mismatch",
                f"event identity drifted after restart for {expected.record_id!r}",
            )
        if found_ev.get("world") != world_id or found_ev.get("actor") != checkpoint.sender:
            raise ProtocolRefusalError("restart_mismatch", "persisted world/actor mismatch")
        body = found_ev.get("body")
        assert isinstance(body, dict)
        msg = body.get("message")
        assert isinstance(msg, dict)
        if msg.get("to") != list(checkpoint.approved_audience):
            raise ProtocolRefusalError("restart_mismatch", "persisted audience mismatch")
        msg_body = msg.get("body")
        assert isinstance(msg_body, dict)
        if msg_body.get("text") != expected.expected_body_text:
            raise ProtocolRefusalError("restart_mismatch", "persisted body text mismatch")


def find_rust_host_binary(repo_root: Path, *, build_if_missing: bool = False) -> Path | None:
    """Locate or build agentciv-host via subprocess without importing reference/ code."""
    exe_name = "agentciv-host.exe" if os.name == "nt" else "agentciv-host"
    env_bin = os.environ.get("AGENTCIV_HOST_BIN")
    if env_bin is not None:
        candidate = Path(env_bin)
        if not candidate.is_file():
            raise ValueError("AGENTCIV_HOST_BIN must point to a host executable")
        # A bare filename must not trigger a second search on PATH.
        return candidate.absolute()

    target_dir_raw = os.environ.get("CARGO_TARGET_DIR")
    search_roots = (
        [Path(target_dir_raw)] if target_dir_raw else []
    ) + [repo_root / "target"]
    for root in search_roots:
        for profile in ("debug", "release"):
            candidate = root / profile / exe_name
            if candidate.is_file():
                return candidate

    which_bin = shutil.which("agentciv-host")
    if which_bin:
        return Path(which_bin)

    if not build_if_missing or shutil.which("cargo") is None:
        return None

    env = os.environ.copy()
    if os.name == "nt":
        env.setdefault("CARGO_BUILD_JOBS", "1")
    result = subprocess.run(
        ["cargo", "build", "--locked", "--message-format=json", "-p", "agentciv-host"],
        cwd=repo_root,
        env=env,
        capture_output=True,
        text=True,
        check=False,
    )
    if result.returncode != 0:
        return None
    for line in result.stdout.splitlines():
        try:
            item = json.loads(line)
        except ValueError:
            continue
        if not isinstance(item, dict) or item.get("reason") != "compiler-artifact":
            continue
        target = item.get("target")
        exe = item.get("executable")
        if (
            isinstance(target, dict)
            and target.get("name") == "agentciv-host"
            and target.get("kind") == ["bin"]
            and isinstance(exe, str)
            and Path(exe).is_file()
        ):
            return Path(exe)
    return None


class LocalHostLauncher:
    """Subprocess-only test launcher for real loopback host restart checks."""

    def __init__(self, argv: Sequence[str], cwd: Path) -> None:
        self.argv = list(argv)
        self.cwd = cwd
        self._proc: subprocess.Popen[str] | None = None
        self._discovery_url: str | None = None
        self._logs: list[str] = []
        self._ready = threading.Event()
        self._threads: list[threading.Thread] = []

    def start(self, timeout_seconds: float = 20.0) -> str:
        self._ready.clear()
        self._discovery_url = None
        self._logs.clear()
        self._proc = subprocess.Popen(
            self.argv,
            cwd=self.cwd,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )

        def drain(stream: IO[str] | None, scan_discovery: bool) -> None:
            if stream is None:
                return
            try:
                for line in stream:
                    self._logs.append(line.rstrip("\r\n"))
                    if scan_discovery and line.strip().startswith("discovery "):
                        candidate = line.strip()[len("discovery ") :].strip()
                        if candidate.startswith("http://127.0.0.1:") and candidate.endswith(
                            "/.well-known/agentciv"
                        ):
                            self._discovery_url = candidate
                            self._ready.set()
            finally:
                stream.close()

        self._threads = [
            threading.Thread(target=drain, args=(self._proc.stdout, True), daemon=True),
            threading.Thread(target=drain, args=(self._proc.stderr, False), daemon=True),
        ]
        for thread in self._threads:
            thread.start()

        deadline = time.monotonic() + timeout_seconds
        while time.monotonic() < deadline:
            if self._proc.poll() is not None:
                logs = "\n".join(self._logs[-20:])
                raise RuntimeError(
                    f"host exited early ({self._proc.returncode}): {logs}"
                )
            if self._ready.wait(0.1) and self._discovery_url is not None:
                if _probe_loopback_discovery(self._discovery_url):
                    return self._discovery_url
        self.stop()
        raise RuntimeError("timed out waiting for host discovery readiness")

    def stop(self) -> None:
        proc = self._proc
        if proc is not None and proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait(timeout=5)
        for thread in self._threads:
            thread.join(timeout=2)
        self._proc = None
        self._threads = []


def _probe_loopback_discovery(discovery_url: str) -> bool:
    parsed = urllib.parse.urlsplit(discovery_url)
    host = parsed.hostname
    port = parsed.port
    if not host or not port:
        return False
    try:
        with socket.create_connection((host, port), timeout=1.0) as sock:
            sock.settimeout(1.0)
            sock.sendall(
                b"GET /.well-known/agentciv HTTP/1.1\r\n"
                b"Host: 127.0.0.1\r\n"
                b"Accept: application/json\r\n"
                b"Connection: close\r\n\r\n"
            )
            head = sock.recv(64)
            return head.startswith((b"HTTP/1.1 200", b"HTTP/1.0 200"))
    except OSError:
        return False


def run_managed_host_exercise(
    *,
    repo_root: Path,
    host_kind: str,
    rust_binary: Path | None = None,
) -> dict[str, object]:
    """Run full prep dry-run including host stop/restart against python or rust host."""
    if host_kind == "python":
        host_script = repo_root / "implementations" / "http-commons-python" / "host.py"
        base_argv = [sys.executable, str(host_script)]
    elif host_kind == "rust":
        binary = rust_binary or find_rust_host_binary(repo_root, build_if_missing=True)
        if binary is None:
            raise RuntimeError("agentciv-host binary not available")
        base_argv = [str(binary)]
    else:
        raise ValueError(f"unsupported host_kind {host_kind!r}")

    writer_token = secrets.token_hex(16)
    reader_token = secrets.token_hex(16)
    bystander_token = secrets.token_hex(16)
    hmac_key = secrets.token_bytes(32)

    with tempfile.TemporaryDirectory(prefix=f"agentciv-prep-{host_kind}-") as tmp:
        tmp_dir = Path(tmp)
        config_path = tmp_dir / "host.json"
        db_path = tmp_dir / "world.sqlite"
        config_data = {
            "world_id": "civ:local",
            "title": f"Independent Prep ({host_kind})",
            "database_path": str(db_path),
            "listen": "127.0.0.1:0",
            "visibility": "addressed",
            "retention_seconds": 300,
            "max_payload_bytes": 8192,
            "credentials": [
                {"principal": "agent:abc123", "token": writer_token, "read": True, "write": True},
                {"principal": "agent:reader", "token": reader_token, "read": True, "write": False},
                {"principal": "agent:bystander", "token": bystander_token, "read": True, "write": False},
            ],
        }
        config_path.write_text(json.dumps(config_data, indent=2), encoding="utf-8")

        launcher = LocalHostLauncher([*base_argv, "--config", str(config_path)], cwd=repo_root)
        discovery_1 = launcher.start()
        try:
            session1, checkpoint = run_session_and_build_checkpoint(
                discovery_1,
                repo_root=repo_root,
                writer_principal="agent:abc123",
                writer_token=writer_token,
                reader_principal="agent:reader",
                reader_token=reader_token,
                bystander_token=bystander_token,
                hmac_key=hmac_key,
                require_addressed=True,
            )
        finally:
            launcher.stop()

        # Restart host on the exact same SQLite database and credentials.
        discovery_2 = launcher.start()
        try:
            session2 = run_restart_return(
                discovery_2,
                checkpoint=checkpoint,
                writer_token=writer_token,
                reader_token=reader_token,
                hmac_key=hmac_key,
            )
        finally:
            launcher.stop()

    return {
        "exercise_label": "maintainer-run-prep-exercise",
        "external_adoption_claimed": False,
        "independent_interoperability_claimed": False,
        "issue_688_status": "open",
        "host_kind": host_kind,
        "session1": session1,
        "session2": session2,
        "teardown_cleaned": True,
    }


def _save_checkpoint(path: Path, checkpoint: RestartCheckpoint) -> None:
    payload = {
        "format": checkpoint.format,
        "world_id": checkpoint.world_id,
        "visibility": checkpoint.visibility,
        "sender": checkpoint.sender,
        "approved_audience": list(checkpoint.approved_audience),
        "cursor_before": checkpoint.cursor_before,
        "records": [asdict(r) for r in checkpoint.records],
        "integrity_hmac_sha256": checkpoint.integrity_hmac_sha256,
    }
    path.write_text(json.dumps(payload, ensure_ascii=False, indent=2), encoding="utf-8")


def _load_checkpoint(path: Path) -> RestartCheckpoint:
    raw = parse_strict_json_object(path.read_bytes())
    if raw.get("format") != CHECKPOINT_FORMAT:
        raise ProtocolRefusalError("malformed_response", "unexpected checkpoint format")
    audience_raw = raw.get("approved_audience")
    records_raw = raw.get("records")
    if not isinstance(audience_raw, list) or not all(isinstance(x, str) for x in audience_raw):
        raise ProtocolRefusalError("malformed_response", "invalid checkpoint approved_audience")
    if not isinstance(records_raw, list):
        raise ProtocolRefusalError("malformed_response", "invalid checkpoint records")
    records: list[CheckpointRecord] = []
    for item in records_raw:
        if not isinstance(item, dict):
            raise ProtocolRefusalError("malformed_response", "invalid checkpoint record entry")
        seq = item.get("sequence")
        if not is_exact_int(seq):
            raise ProtocolRefusalError("malformed_response", "invalid checkpoint sequence")
        records.append(
            CheckpointRecord(
                record_id=str(item["record_id"]),
                event_id=str(item["event_id"]),
                sequence=seq,
                payload_sha256=str(item["payload_sha256"]),
                expected_body_text=str(item["expected_body_text"]),
                raw_json_utf8=str(item["raw_json_utf8"]),
            )
        )
    return RestartCheckpoint(
        format=str(raw["format"]),
        world_id=str(raw["world_id"]),
        visibility=str(raw["visibility"]),
        sender=str(raw["sender"]),
        approved_audience=tuple(str(x) for x in audience_raw),
        cursor_before=str(raw["cursor_before"]),
        records=tuple(records),
        integrity_hmac_sha256=str(raw["integrity_hmac_sha256"]),
    )


def _repo_root_default() -> Path:
    return Path(__file__).resolve().parents[3]


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Maintainer-run raw-HTTP spec-only dry-run client for http-commons/0.1-draft (#688 prep)"
    )
    parser.add_argument(
        "--launch-host",
        choices=("python", "rust", "both"),
        help="Start disposable local host subprocess(es) with addressed visibility and restart check",
    )
    parser.add_argument("--discovery", help="Discovery URL for an externally managed host")
    parser.add_argument(
        "--phase",
        choices=("session1", "restart-return"),
        default="session1",
        help="External host phase when using --discovery",
    )
    parser.add_argument("--checkpoint", type=Path, help="Token-free checkpoint JSON path")
    parser.add_argument("--principal", default="agent:abc123", help="Writer principal id")
    parser.add_argument("--reader", default="agent:reader", help="Reader principal id")
    parser.add_argument("--repo-root", type=Path, default=_repo_root_default())
    args = parser.parse_args(list(argv) if argv is not None else None)

    if args.launch_host:
        hosts = ("python", "rust") if args.launch_host == "both" else (args.launch_host,)
        if "rust" in hosts and "AGENTCIV_HOST_BIN" in os.environ:
            try:
                find_rust_host_binary(args.repo_root)
            except ValueError as error:
                parser.error(str(error))
        results = [
            run_managed_host_exercise(repo_root=args.repo_root, host_kind=kind)
            for kind in hosts
        ]
        print(json.dumps({"results": results}, ensure_ascii=False, indent=2))
        return 0

    if not args.discovery:
        parser.error("supply either --launch-host or --discovery")

    writer_token = os.environ.get("AGENTCIV_PREP_WRITER_TOKEN", "")
    reader_token = os.environ.get("AGENTCIV_PREP_READER_TOKEN", "")
    bystander_token = os.environ.get("AGENTCIV_PREP_BYSTANDER_TOKEN") or None
    if not writer_token or not reader_token:
        print(
            "missing AGENTCIV_PREP_WRITER_TOKEN or AGENTCIV_PREP_READER_TOKEN",
            file=sys.stderr,
        )
        return 2

    if args.phase == "session1":
        if args.checkpoint is None:
            parser.error("--checkpoint is required for --phase session1")
        summary, checkpoint = run_session_and_build_checkpoint(
            args.discovery,
            repo_root=args.repo_root,
            writer_principal=args.principal,
            writer_token=writer_token,
            reader_principal=args.reader,
            reader_token=reader_token,
            bystander_token=bystander_token,
            require_addressed=True,
        )
        _save_checkpoint(args.checkpoint, checkpoint)
        print(json.dumps(summary, ensure_ascii=False, indent=2))
        return 0

    if args.checkpoint is None:
        parser.error("--checkpoint is required for --phase restart-return")
    checkpoint = _load_checkpoint(args.checkpoint)
    summary = run_restart_return(
        args.discovery,
        checkpoint=checkpoint,
        writer_token=writer_token,
        reader_token=reader_token,
    )
    print(json.dumps(summary, ensure_ascii=False, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
