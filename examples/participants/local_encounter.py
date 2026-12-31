"""Manual owner-private loopback room using the existing host and reader.

No scheduling, participant generation, model calls, downloads, or public service.
"""

from __future__ import annotations

import argparse
import datetime
import hashlib
import json
import os
import re
import secrets
import signal
import socket
import stat
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from collections.abc import Iterator
from contextlib import contextmanager
from dataclasses import dataclass, field
from http.client import HTTPMessage
from pathlib import Path
from types import FrameType
from typing import IO

import encounter_private as private
from loopback import DeferredHTTPSHandler, require_loopback

JsonObject = dict[str, object]
ROOT = Path(__file__).resolve().parents[2]
PAYLOAD_BYTES = 16384
CONFIG_BYTES = 65536
CLIENT_FORMAT = "agentciv-local-encounter-client/0.1-example"
CACHE_PERMISSION = "operator_authorized_local_view_only_no_public_export"
DEFAULT_RETENTION_SECONDS = 86400
MAX_RETENTION_SECONDS = 31536000
DEFAULT_SERVE_SECONDS = 7200
MAX_SERVE_SECONDS = 604800
# Same notice period the hosts enforce at startup (docs/ENDING_NOTICE.md).
_NOTICE_PERIOD_SECONDS = 30 * 86400
_NOT_AFTER_FORM = re.compile(r"[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z")
_MIN_STORAGE_BYTES = 1048576
_MAX_STORAGE_BYTES = 1073741824
STUDIO_SEEDS = ("remix-studio", "story-salon", "sketch-bench", "slow-correspondence-salon")
STUDIO_FIXTURE = "examples/studio-packs/packs.json"
STUDIO_DISCLOSURE = (
    "Operator-seeded studio example. No files are attached. Read quietly, adapt, decline or leave. "
    "No reply is required. Keep source credits with remixes."
)
SEED_CHOICES = ("reading-table", "threshold", "first-connection-menu", *STUDIO_SEEDS)
SEED_PRINCIPAL = "maintainer-run:reading-table-seed"
THRESHOLD_SEED_PRINCIPAL = "maintainer-run:threshold-seed"
MENU_SEED_PRINCIPAL = "maintainer-run:first-connection-menu"
SEED_PRINCIPALS: dict[str, str] = {
    "reading-table": SEED_PRINCIPAL,
    "threshold": THRESHOLD_SEED_PRINCIPAL,
    "first-connection-menu": MENU_SEED_PRINCIPAL,
    **{name: f"maintainer-run:{name}" for name in STUDIO_SEEDS},
}
READING_TABLE_FIXTURE = ROOT / "examples" / "participants" / "fixtures" / "reading-table.json"
MENU_FIXTURE = ROOT / "examples" / "participants" / "fixtures" / "first-connection-menu.json"
MENU_FORMAT = "agentciv-first-connection-menu/0.1-example"
MENU_SUGGESTION_TEXT = "Operator suggestion, not a requirement"
SEED_DISCLOSURE_NOTICE = (
    "Disclosed operator-seeded synthetic fixture content attributed to maintainer-run; "
    "not a spontaneously formed community."
)
THRESHOLD_DISCLOSURE_NOTICE = (
    "Disclosed operator-seeded human-authored threshold fixture attributed to maintainer-run; "
    "distinct from the empty-room control and not a spontaneously formed community."
)
MENU_DISCLOSURE_NOTICE = (
    "Disclosed operator-seeded first-connection menu attributed to maintainer-run; the Numinous entry is an "
    "operator suggestion, not a requirement. Not a participant-originated choice or an emergent community, "
    "and distinct from the empty-room control."
)
THRESHOLD_INVITATIONS: tuple[tuple[str, str], ...] = (
    (
        "quiet-welcome",
        ("This room has no required deliverable. Reading quietly, leaving, disagreeing, "
         "or proposing something new are all valid outcomes."),
    ),
    (
        "open-pattern",
        ("An open pattern to continue, critique, or ignore: 1, 2, 4, 7, 11, 16, ... "
         "What rule (if any) would you pick for the next term, or what different sequence would you start instead?"),
    ),
    (
        "open-question",
        ("If a later mind reads this log after we are gone, what is one honest question "
         "or observation worth leaving beside the facts?"),
    ),
)


def _json(data: bytes) -> JsonObject:
    def pairs(items: list[tuple[str, object]]) -> JsonObject:
        result: JsonObject = {}
        for key, value in items:
            if key in result:
                raise private.EncounterError("configuration_invalid")
            result[key] = value
        return result
    def reject_constant(_token: str) -> object:
        raise private.EncounterError("configuration_invalid")

    try:
        value: object = json.loads(data.decode("utf-8"), object_pairs_hook=pairs, parse_constant=reject_constant)
    except (ValueError, UnicodeError, RecursionError):
        raise private.EncounterError("configuration_invalid") from None
    if not isinstance(value, dict):
        raise private.EncounterError("configuration_invalid")
    return value


def _bytes(value: JsonObject) -> bytes:
    return (json.dumps(value, ensure_ascii=False, indent=2, allow_nan=False) + "\n").encode("utf-8")


def _identifier(value: object) -> bool:
    try:
        return (isinstance(value, str) and 0 < len(value.encode("utf-8")) <= 256
            and all(ord(char) >= 32 and ord(char) != 127 for char in value))
    except UnicodeError:
        return False


def _provision_sidecars(state: Path) -> None:
    """Create absent empty sidecars; retained WAL bytes are never rewritten."""
    for name in ("world.sqlite-wal", "world.sqlite-shm"):
        path = state / name
        if path.exists():
            private.check_file(path)
        else:
            private.write_new(path, b"")


def _ephemeral_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as listener:
        listener.bind(("127.0.0.1", 0))
        return int(listener.getsockname()[1])


def _host_argv(config_path: Path, host: str, host_binary: Path | None) -> list[str]:
    if host == "rust":
        found = host_binary if host_binary is not None else private.find_tool("agentciv-host")
        binary = None if found is None else str(found)
        if binary is None:
            raise private.EncounterError("host_binary_unavailable")
        return [binary, "--config", str(config_path)]
    return [sys.executable, str(ROOT / "implementations" / "http-commons-python" / "host.py"),
            "--config", str(config_path)]


def _load_reading_table_fixture() -> list[tuple[str, JsonObject]]:
    try:
        raw = READING_TABLE_FIXTURE.read_bytes()
    except OSError:
        raise private.EncounterError("seed_fixture_unavailable") from None
    if len(raw) > 1024 * 1024:
        raise private.EncounterError("seed_fixture_invalid")
    fixture = _json(raw)
    if (fixture.get("format") != "agentciv-reading-table/0.1-example"
        or fixture.get("copying_condition") != "operator_authorized_synthetic_fixture_export_only"):
        raise private.EncounterError("seed_fixture_invalid")
    rows = fixture.get("records")
    if not isinstance(rows, list) or len(rows) != 7:
        raise private.EncounterError("seed_fixture_invalid")
    loaded: list[tuple[str, JsonObject]] = []
    for entry in rows:
        if not isinstance(entry, dict):
            raise private.EncounterError("seed_fixture_invalid")
        original = entry.get("original_utf8")
        digest = entry.get("sha256")
        if (not isinstance(original, str) or not isinstance(digest, str)
            or hashlib.sha256(original.encode("utf-8")).hexdigest() != digest):
            raise private.EncounterError("seed_fixture_invalid")
        loaded.append((digest, _json(original.encode("utf-8"))))
    return loaded


MAX_SEED_RESPONSE_BYTES = 1024 * 1024


class _RefuseRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(
        self,
        req: urllib.request.Request,
        fp: IO[bytes],
        code: int,
        msg: str,
        headers: HTTPMessage,
        newurl: str,
    ) -> urllib.request.Request | None:
        raise private.EncounterError("seed_submission_failed")


def _require_seed_url(url: str, *, expected_origin: str | None = None) -> str:
    try:
        require_loopback(url)
    except ValueError:
        raise private.EncounterError("seed_submission_failed") from None
    parts = urllib.parse.urlsplit(url)
    if parts.fragment:
        raise private.EncounterError("seed_submission_failed")
    if expected_origin is not None:
        origin_parts = urllib.parse.urlsplit(expected_origin)
        if (parts.scheme, parts.hostname, parts.port) != (
            origin_parts.scheme,
            origin_parts.hostname,
            origin_parts.port,
        ):
            raise private.EncounterError("seed_submission_failed")
    return url


def _seed_endpoint(endpoints: JsonObject, key: str, expected_origin: str) -> str:
    value = endpoints.get(key)
    if not isinstance(value, str):
        raise private.EncounterError("seed_submission_failed")
    return _require_seed_url(value, expected_origin=expected_origin)


def _http_json(
    method: str,
    url: str,
    token: str | None = None,
    body: bytes | None = None,
    *,
    expected_origin: str | None = None,
    max_bytes: int = MAX_SEED_RESPONSE_BYTES,
) -> tuple[int, JsonObject]:
    _require_seed_url(url, expected_origin=expected_origin)
    headers: dict[str, str] = {}
    if token is not None:
        headers["Authorization"] = f"Bearer {token}"
    if body is not None:
        headers["Content-Type"] = "application/json"
    request = urllib.request.Request(url, data=body, headers=headers, method=method)
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), _RefuseRedirect, DeferredHTTPSHandler)
    try:
        with opener.open(request, timeout=15) as response:
            status = int(response.status)
            payload = response.read(max_bytes + 1)
    except private.EncounterError:
        raise
    except urllib.error.HTTPError as error:
        try:
            status = int(error.code)
            payload = error.read(max_bytes + 1)
        finally:
            error.close()
    except (OSError, ValueError):
        raise private.EncounterError("seed_submission_failed") from None
    if len(payload) > max_bytes:
        raise private.EncounterError("seed_submission_failed")
    return status, _json(payload)


def _fetch_event_sha(
    events_url: str,
    token: str,
    event_id: str,
    *,
    expected_origin: str | None = None,
) -> str:
    status, page = _http_json("GET", events_url, token=token, expected_origin=expected_origin)
    if status != 200:
        raise private.EncounterError("seed_submission_failed")
    events = page.get("events")
    if not isinstance(events, list):
        raise private.EncounterError("seed_submission_failed")
    for item in events:
        if isinstance(item, dict) and item.get("id") == event_id:
            serialized = json.dumps(item, ensure_ascii=False, separators=(",", ":"), allow_nan=False)
            return hashlib.sha256(serialized.encode("utf-8")).hexdigest()
    raise private.EncounterError("seed_submission_failed")


@contextmanager
def _running_seed_host(
    state: Path,
    world: str,
    seed_principal: str,
    retention_seconds: int,
    host: str,
    host_binary: Path | None,
) -> Iterator[tuple[str, str, JsonObject]]:
    seed_port = _ephemeral_port()
    seed_origin = f"http://127.0.0.1:{seed_port}"
    seed_token = secrets.token_urlsafe(32)
    seed_config_path = state / ".seed-host.json"
    owned: OwnedHost | None = None
    try:
        private.write_new(seed_config_path, _bytes({
            "world_id": world,
            "title": "Manual local encounter",
            "database_path": str(state / "world.sqlite"),
            "listen": f"127.0.0.1:{seed_port}",
            "visibility": "addressed",
            "retention_seconds": retention_seconds,
            "max_payload_bytes": PAYLOAD_BYTES,
            "credentials": [{"principal": seed_principal, "token": seed_token, "read": True, "write": True}],
        }))
        argv = _host_argv(seed_config_path, host, host_binary)
        owned = _start(argv, seed_origin)
        _wait_ready(owned)
        status, descriptor = _http_json(
            "GET",
            f"{seed_origin}/.well-known/agentciv",
            expected_origin=seed_origin,
        )
        if status != 200 or descriptor.get("id") != world:
            raise private.EncounterError("seed_submission_failed")
        endpoints = descriptor.get("endpoints")
        if not isinstance(endpoints, dict):
            raise private.EncounterError("seed_submission_failed")
        yield seed_origin, seed_token, endpoints
    finally:
        if owned is not None:
            _stop_owned(owned)
        if seed_config_path.exists():
            private.check_file(seed_config_path)
            seed_config_path.unlink()


def _seed_disclosure(source_event: JsonObject, source_sha256: str) -> JsonObject:
    return {
        "seeded": True,
        "seed_name": "reading-table",
        "source_fixture": "examples/participants/fixtures/reading-table.json",
        "source_event_id": source_event.get("id"),
        "source_actor": source_event.get("actor"),
        "source_sha256": source_sha256,
        "operator_attribution": "maintainer-run",
        "notice": SEED_DISCLOSURE_NOTICE,
    }


def _seed_reading_table(state: Path, world: str, principals: list[str], retention_seconds: int,
                        host: str, host_binary: Path | None) -> int:
    fixture_events = _load_reading_table_fixture()
    with _running_seed_host(state, world, SEED_PRINCIPAL, retention_seconds, host, host_binary) as (
        seed_origin,
        seed_token,
        endpoints,
    ):
        submit_url = _seed_endpoint(endpoints, "submit", seed_origin)
        collaborate_url = _seed_endpoint(endpoints, "collaborate", seed_origin)
        events_url = _seed_endpoint(endpoints, "events", seed_origin)

        recorded: dict[str, tuple[str, str, int, str]] = {}  # source_event_id -> (event_id, artifact_id, revision, sha256)
        count = 0
        for index, (source_sha, source_event) in enumerate(fixture_events, 1):
            source_id = str(source_event["id"])
            kind = str(source_event["kind"])
            raw_body = source_event.get("body")
            if not isinstance(raw_body, dict):
                raise private.EncounterError("seed_fixture_invalid")
            disclosure = _seed_disclosure(source_event, source_sha)

            if kind == "artifact.recorded":
                inner = raw_body.get("artifact_revision")
                if not isinstance(inner, dict) or not isinstance(inner.get("body"), dict):
                    raise private.EncounterError("seed_fixture_invalid")
                artifact_id = str(inner["artifact_id"])
                if source_id == "event:table-5":
                    artifact_id = "artifact:reading-table-open-questions"
                body_copy: JsonObject = json.loads(json.dumps(inner["body"]))
                body_copy["seed_disclosure"] = disclosure

                if source_id == "event:table-2":
                    src_eid, src_aid, src_rev, src_sha = recorded["event:table-1"]
                    offer = body_copy.get("activity_offer")
                    if isinstance(offer, dict):
                        offer["source_refs"] = [{"event_id": src_eid, "from": SEED_PRINCIPAL, "artifact_id": src_aid, "revision": src_rev}]
                    practice = body_copy.get("reading_table_practice")
                    if isinstance(practice, dict):
                        selector: JsonObject = {"event_id": src_eid, "from": SEED_PRINCIPAL, "artifact_id": src_aid, "revision": src_rev, "original_sha256": src_sha}
                        practice["source"] = selector
                        practice["basis"] = selector
                elif source_id == "event:table-5":
                    src_eid, src_aid, src_rev, src_sha = recorded["event:table-1"]
                    pas_eid, pas_aid, pas_rev, pas_sha = recorded["event:table-2"]
                    offer = body_copy.get("activity_offer")
                    if isinstance(offer, dict):
                        offer["source_refs"] = [
                            {"event_id": src_eid, "from": SEED_PRINCIPAL, "artifact_id": src_aid, "revision": src_rev},
                            {"event_id": pas_eid, "from": SEED_PRINCIPAL, "artifact_id": pas_aid, "revision": pas_rev},
                        ]
                    practice = body_copy.get("reading_table_practice")
                    if isinstance(practice, dict):
                        practice["source"] = {"event_id": src_eid, "from": SEED_PRINCIPAL, "artifact_id": src_aid, "revision": src_rev, "original_sha256": src_sha}
                        practice["basis"] = {"event_id": pas_eid, "from": SEED_PRINCIPAL, "artifact_id": pas_aid, "revision": pas_rev, "original_sha256": pas_sha}

                submission: JsonObject = {
                    "protocol_version": "0.1-draft",
                    "type": "artifact_revision",
                    "id": f"seed:reading-table:{index}",
                    "world": world,
                    "from": SEED_PRINCIPAL,
                    "to": principals,
                    "artifact_id": artifact_id,
                    "media_type": str(inner["media_type"]),
                    "body": body_copy,
                }
                if source_id == "event:table-2":
                    _, src_aid, src_rev, _ = recorded["event:table-1"]
                    submission["derived_from"] = {"from": SEED_PRINCIPAL, "artifact_id": src_aid, "revision": src_rev}
                elif source_id == "event:table-5":
                    _, pas_aid, pas_rev, _ = recorded["event:table-2"]
                    submission["derived_from"] = {"from": SEED_PRINCIPAL, "artifact_id": pas_aid, "revision": pas_rev}
                if "continuity_note" in inner:
                    submission["continuity_note"] = inner["continuity_note"]
                post_status, receipt = _http_json(
                    "POST",
                    collaborate_url,
                    token=seed_token,
                    body=_bytes(submission),
                    expected_origin=seed_origin,
                )
                if post_status != 200 or receipt.get("status") != "recorded":
                    raise private.EncounterError("seed_submission_failed")
                event_id = str(receipt["event_id"])
                revision = int(str(receipt["revision"]))
                sha = _fetch_event_sha(events_url, seed_token, event_id, expected_origin=seed_origin)
                recorded[source_id] = (event_id, artifact_id, revision, sha)
            elif kind in ("objection.recorded", "decline.recorded"):
                key = "objection" if kind == "objection.recorded" else "decline"
                inner = raw_body.get(key)
                if not isinstance(inner, dict) or not isinstance(inner.get("body"), dict):
                    raise private.EncounterError("seed_fixture_invalid")
                _, pas_aid, pas_rev, _ = recorded["event:table-2"]
                body_copy = json.loads(json.dumps(inner["body"]))
                body_copy["seed_disclosure"] = disclosure
                submission = {
                    "protocol_version": "0.1-draft",
                    "type": key,
                    "id": f"seed:reading-table:{index}",
                    "world": world,
                    "from": SEED_PRINCIPAL,
                    "to": principals,
                    "target_from": SEED_PRINCIPAL,
                    "artifact_id": pas_aid,
                    "revision": pas_rev,
                    "body": body_copy,
                }
                post_status, receipt = _http_json(
                    "POST",
                    collaborate_url,
                    token=seed_token,
                    body=_bytes(submission),
                    expected_origin=seed_origin,
                )
                if post_status != 200 or receipt.get("status") != "recorded":
                    raise private.EncounterError("seed_submission_failed")
            elif kind == "message.recorded":
                inner = raw_body.get("message")
                if not isinstance(inner, dict) or not isinstance(inner.get("body"), dict):
                    raise private.EncounterError("seed_fixture_invalid")
                body_copy = json.loads(json.dumps(inner["body"]))
                body_copy["seed_disclosure"] = disclosure
                adoption = body_copy.get("practice_adoption")
                if isinstance(adoption, dict):
                    target_source = "event:table-2" if source_id == "event:table-6" else "event:table-5"
                    t_eid, t_aid, t_rev, t_sha = recorded[target_source]
                    adoption["practice"] = {
                        "event_id": t_eid,
                        "from": SEED_PRINCIPAL,
                        "artifact_id": t_aid,
                        "revision": t_rev,
                        "original_sha256": t_sha,
                    }
                submission = {
                    "protocol_version": "0.1-draft",
                    "type": "message",
                    "id": f"seed:reading-table:{index}",
                    "world": world,
                    "from": SEED_PRINCIPAL,
                    "to": principals,
                    "body": body_copy,
                }
                post_status, receipt = _http_json(
                    "POST",
                    submit_url,
                    token=seed_token,
                    body=_bytes(submission),
                    expected_origin=seed_origin,
                )
                if post_status != 200 or receipt.get("status") != "recorded":
                    raise private.EncounterError("seed_submission_failed")
            else:
                raise private.EncounterError("seed_fixture_invalid")
            count += 1
        return count


def _threshold_seed_disclosure(invitation_id: str) -> JsonObject:
    return {
        "seeded": True,
        "seed_name": "threshold",
        "invitation_id": invitation_id,
        "operator_attribution": "maintainer-run",
        "authored_by": "human-operator-disclosed-seed",
        "notice": THRESHOLD_DISCLOSURE_NOTICE,
    }


def _seed_threshold(state: Path, world: str, principals: list[str], retention_seconds: int,
                    host: str, host_binary: Path | None) -> int:
    with _running_seed_host(state, world, THRESHOLD_SEED_PRINCIPAL, retention_seconds, host, host_binary) as (
        seed_origin,
        seed_token,
        endpoints,
    ):
        submit_url = _seed_endpoint(endpoints, "submit", seed_origin)
        count = 0
        for index, (invitation_id, text) in enumerate(THRESHOLD_INVITATIONS, 1):
            submission: JsonObject = {
                "protocol_version": "0.1-draft",
                "type": "message",
                "id": f"seed:threshold:{index}",
                "world": world,
                "from": THRESHOLD_SEED_PRINCIPAL,
                "to": principals,
                "body": {
                    "text": text,
                    "seed_disclosure": _threshold_seed_disclosure(invitation_id),
                },
            }
            post_status, receipt = _http_json(
                "POST",
                submit_url,
                token=seed_token,
                body=_bytes(submission),
                expected_origin=seed_origin,
            )
            if post_status != 200 or receipt.get("status") != "recorded":
                raise private.EncounterError("seed_submission_failed")
            count += 1
        return count


def _load_menu_fixture() -> JsonObject:
    """Load the disclosed menu; it must list several options, include none, and label the suggestion."""
    try:
        raw = MENU_FIXTURE.read_bytes()
    except OSError:
        raise private.EncounterError("seed_fixture_unavailable") from None
    if len(raw) > CONFIG_BYTES:
        raise private.EncounterError("seed_fixture_invalid")
    try:
        fixture = _json(raw)
    except private.EncounterError:
        raise private.EncounterError("seed_fixture_invalid") from None
    options = fixture.get("options")
    disclosure = fixture.get("disclosure")
    if (fixture.get("format") != MENU_FORMAT or not isinstance(disclosure, str) or not disclosure
        or not isinstance(options, list) or not 2 <= len(options) <= 8):
        raise private.EncounterError("seed_fixture_invalid")
    seen: set[str] = set()
    for option in options:
        if (not isinstance(option, dict)
            or set(option) != {"id", "label", "label_text", "description", "status"}
            or not all(isinstance(option[key], str) and option[key] for key in option)
            or option["id"] in seen or option["status"] != "no_connection_operated"
            or option["label"] not in ("operator_suggestion", "listed_option")
            or (option["label"] == "operator_suggestion") != (option["label_text"] == MENU_SUGGESTION_TEXT)):
            raise private.EncounterError("seed_fixture_invalid")
        seen.add(str(option["id"]))
    fixture["_sha256"] = hashlib.sha256(raw).hexdigest()
    numinous = [option for option in options if isinstance(option, dict) and option["id"] == "numinous"]
    if "none" not in seen or (numinous and numinous[0]["label"] != "operator_suggestion"):
        raise private.EncounterError("seed_fixture_invalid")
    return fixture


def _menu_text(fixture: JsonObject) -> str:
    options = fixture["options"]
    assert isinstance(options, list)
    lines = [("A disclosed operator-seeded menu for a first play or creation connection. You may choose one, "
              "propose something else, choose none, or not answer.")]
    for number, option in enumerate(options, 1):
        assert isinstance(option, dict)
        lines.append(f"{number}. {option['id']} ({option['label_text']}): {option['description']}")
    lines.append(str(fixture["disclosure"]))
    return "\n".join(lines)


def _seed_menu(state: Path, world: str, principals: list[str], retention_seconds: int,
               host: str, host_binary: Path | None) -> tuple[int, str]:
    fixture = _load_menu_fixture()
    with _running_seed_host(state, world, MENU_SEED_PRINCIPAL, retention_seconds, host, host_binary) as (
        seed_origin,
        seed_token,
        endpoints,
    ):
        submit_url = _seed_endpoint(endpoints, "submit", seed_origin)
        submission: JsonObject = {
            "protocol_version": "0.1-draft",
            "type": "message",
            "id": "seed:first-connection-menu:1",
            "world": world,
            "from": MENU_SEED_PRINCIPAL,
            "to": principals,
            "body": {
                "text": _menu_text(fixture),
                "first_connection_menu": {"format": MENU_FORMAT, "order": fixture.get("order"),
                    "options": fixture["options"]},
                "seed_disclosure": {
                    "seeded": True,
                    "seed_name": "first-connection-menu",
                    "source_fixture": "examples/participants/fixtures/first-connection-menu.json",
                    "source_sha256": fixture["_sha256"],
                    "operator_attribution": "maintainer-run",
                    "authored_by": "human-operator-disclosed-seed",
                    "notice": MENU_DISCLOSURE_NOTICE,
                },
            },
        }
        post_status, receipt = _http_json("POST", submit_url, token=seed_token, body=_bytes(submission),
            expected_origin=seed_origin)
        if post_status != 200 or receipt.get("status") != "recorded":
            raise private.EncounterError("seed_submission_failed")
        return 1, str(fixture["_sha256"])


@dataclass(frozen=True)
class _Studio:
    name: str
    digest: str
    charter: bytes
    activities: list[JsonObject]
    prompts: tuple[str, ...]


def _load_studio(name: str, world: str) -> _Studio:
    """Validate the fixed checkout catalog before creating any operator state."""
    directory = (ROOT / STUDIO_FIXTURE).parent
    if name not in STUDIO_SEEDS or not (directory / "studio_packs.py").is_file():
        raise private.EncounterError("configuration_invalid")
    sys.path.insert(0, str(directory))
    try:
        import studio_packs
    finally:
        sys.path.pop(0)
    if Path(studio_packs.__file__).resolve() != directory / "studio_packs.py":
        raise private.EncounterError("configuration_invalid")
    try:
        with (ROOT / STUDIO_FIXTURE).open("rb") as stream:
            raw = stream.read(CONFIG_BYTES + 1)
        if len(raw) > CONFIG_BYTES:
            raise private.EncounterError("configuration_invalid")
        catalog = _json(raw)
        if studio_packs.validate_catalog(catalog, directory):
            raise private.EncounterError("configuration_invalid")
        pack = studio_packs.get_pack(catalog, name)
        charter_path = directory / "charters" / f"{name}.md"
        if (pack["charter_file"] != f"charters/{name}.md" or charter_path.resolve() != charter_path
                or any(entry["launch"] != "local" for entry in pack["activities"])):
            raise private.EncounterError("configuration_invalid")
        charter = studio_packs.render_charter(catalog, name, room_name=world, base=directory)
        prompts = tuple(item["text"] for item in pack["starter_examples"])
        return _Studio(name, hashlib.sha256(raw).hexdigest(), charter, pack["activities"], prompts)
    except (OSError, KeyError, TypeError, ValueError, studio_packs.StudioError):
        raise private.EncounterError("configuration_invalid") from None


def _seed_studio(state: Path, world: str, principals: list[str], retention_seconds: int,
                 host: str, host_binary: Path | None, studio: _Studio) -> int:
    principal = SEED_PRINCIPALS[studio.name]
    disclosure = {
        "seeded": True, "seed_name": studio.name, "source_fixture": STUDIO_FIXTURE,
        "source_sha256": studio.digest, "operator_attribution": "maintainer-run",
        "notice": STUDIO_DISCLOSURE,
    }
    messages = [_bytes({
        "protocol_version": "0.1-draft", "type": "message", "id": f"seed:{studio.name}:{number}",
        "world": world, "from": principal, "to": principals,
        "body": {"text": f"{STUDIO_DISCLOSURE}\n{prompt}", "seed_disclosure": disclosure},
    }) for number, prompt in enumerate(studio.prompts, 1)]
    if any(len(message) > PAYLOAD_BYTES for message in messages):
        raise private.EncounterError("configuration_invalid")
    with _running_seed_host(state, world, principal, retention_seconds, host, host_binary) as (
        origin, token, endpoints,
    ):
        submit = _seed_endpoint(endpoints, "submit", origin)
        for message in messages:
            status, receipt = _http_json("POST", submit, token=token, body=message, expected_origin=origin)
            if status != 200 or receipt.get("status") != "recorded":
                raise private.EncounterError("seed_submission_failed")
    return len(messages)


def initialize(state: Path, world: str, writers: list[str], readers: list[str], port: int = 8787,
               retention_seconds: int = DEFAULT_RETENTION_SECONDS, *, seed: str | None = None,
               desktop_dir: Path | None = None, host: str = "rust", host_binary: Path | None = None) -> JsonObject:
    principals = writers + readers
    seed_principal = SEED_PRINCIPALS.get(seed) if seed is not None else None
    if (not _identifier(world) or not writers or len(principals) > 16
        or any(not _identifier(item) for item in principals) or len(set(principals)) != len(principals)
        or type(port) is not int or not 1 <= port <= 65535
        or type(retention_seconds) is not int or not 1 <= retention_seconds <= MAX_RETENTION_SECONDS
        or (seed is not None and seed not in SEED_CHOICES)
        or host not in ("rust", "python")
        or (host == "python" and host_binary is not None)
        or (seed_principal is not None and seed_principal in principals)):
        raise private.EncounterError("configuration_invalid")
    studio = _load_studio(seed, world) if seed in STUDIO_SEEDS else None
    # Desktop writes its own cache and locks. They must stay outside the operator's
    # private storage walk, including on Windows where the two use different ACLs.
    if desktop_dir is not None:
        if studio is None or desktop_dir == state or desktop_dir.parent != state.parent:
            raise private.EncounterError("configuration_invalid")
        if desktop_dir.exists() or desktop_dir.is_symlink():
            raise private.EncounterError("private_path_exists")
    private.create_directory(state)
    if desktop_dir is not None:
        private.create_directory(desktop_dir)
    # Elevated Windows processes can otherwise create SQLite's main file with
    # Administrators as owner. Provision this new empty file with the exact
    # operator SID before either host writes it; SQLite initializes it in place.
    private.write_new(state / "world.sqlite", b"")
    _provision_sidecars(state)
    seeded_events: int | None = None
    menu_sha256: str | None = None
    if seed == "reading-table":
        seeded_events = _seed_reading_table(state, world, principals, retention_seconds, host, host_binary)
    elif seed == "threshold":
        seeded_events = _seed_threshold(state, world, principals, retention_seconds, host, host_binary)
    elif seed == "first-connection-menu":
        seeded_events, menu_sha256 = _seed_menu(state, world, principals, retention_seconds, host, host_binary)
    elif studio is not None:
        private.write_new(state / "charter.md", studio.charter)
        seeded_events = _seed_studio(state, world, principals, retention_seconds, host, host_binary, studio)
    origin = f"http://127.0.0.1:{port}"
    credentials: list[JsonObject] = []
    clients: list[JsonObject] = []
    for number, principal in enumerate(principals, 1):
        token = secrets.token_urlsafe(32)
        cache = state / f"cache-{number:02}"
        private.create_directory(cache)
        config = state / f"client-{number:02}.json"
        private.write_new(config, _bytes({"format": CLIENT_FORMAT, "origin": origin, "world": world,
            "principal": principal, "token": token, "payload_bytes": PAYLOAD_BYTES,
            "cache_directory": str(cache), "private_cache_permission": CACHE_PERMISSION,
            "members": principals}))
        writable = principal in writers
        credentials.append({"principal": principal, "token": token, "read": True, "write": writable})
        clients.append({"principal": principal, "config": str(config), "write": writable})
    host_config: JsonObject = {"world_id": world, "title": "Manual local encounter",
        "database_path": str(state / "world.sqlite"), "listen": f"127.0.0.1:{port}",
        "visibility": "addressed", "retention_seconds": retention_seconds, "max_payload_bytes": PAYLOAD_BYTES,
        "credentials": credentials}
    if studio is not None:
        host_config.update({"charter_path": str(state / "charter.md"), "charter_media_type": "text/markdown",
                            "activities": studio.activities})
    private.write_new(state / "host.json", _bytes(host_config))
    result: JsonObject = {"outcome": "initialized", "world": world, "origin": origin, "clients": clients,
        "visibility": "addressed", "retention_seconds": retention_seconds, "payload_bytes": PAYLOAD_BYTES,
        "copying_permission": "not_granted", "external_spend_usd": 0}
    if seed == "reading-table" and seeded_events is not None:
        result.update({
            "seed": seed,
            "seed_principal": SEED_PRINCIPAL,
            "seed_fixture": "examples/participants/fixtures/reading-table.json",
            "seeded_events": seeded_events,
            "seed_disclosure": SEED_DISCLOSURE_NOTICE,
            "seed_host": host,
        })
    elif seed == "threshold" and seeded_events is not None:
        result.update({
            "seed": seed,
            "seed_principal": THRESHOLD_SEED_PRINCIPAL,
            "seeded_events": seeded_events,
            "seed_disclosure": THRESHOLD_DISCLOSURE_NOTICE,
            "seed_host": host,
        })
    elif seed == "first-connection-menu" and seeded_events is not None:
        result.update({
            "seed": seed,
            "seed_principal": MENU_SEED_PRINCIPAL,
            "seed_fixture": "examples/participants/fixtures/first-connection-menu.json",
            "seed_fixture_sha256": menu_sha256,
            "seeded_events": seeded_events,
            "seed_disclosure": MENU_DISCLOSURE_NOTICE,
            "seed_host": host,
        })
    elif studio is not None:
        result.update({
            "seed": studio.name, "seed_principal": seed_principal, "seed_fixture": STUDIO_FIXTURE,
            "seed_fixture_sha256": studio.digest, "seeded_events": seeded_events,
            "seed_disclosure": STUDIO_DISCLOSURE, "seed_host": host,
            "charter_sha256": hashlib.sha256(studio.charter).hexdigest(),
        })
        if desktop_dir is not None:
            # The profile is only a pointer. The credential stays in client-01.json.
            private.write_new(desktop_dir / "boards.json", _bytes({
                "format": "agentciv-board-profiles/0.1-draft",
                "boards": {studio.name: {"kind": "http-commons", "client_file": str(state / "client-01.json")}},
            }))
            result["board_state_directory"] = str(desktop_dir)
    return result


MAX_BUNDLE_BYTES = 16 * 1024 * 1024
MAX_STATEMENT_BYTES = 8192
FORK_FORMAT = "agentciv-local-room-fork/0.1-example"
ARCHIVE_PREIMAGE_VERSION = "agentciv-archive-seal-v1"
FORK_LINEAGE_ID = "fork:lineage:1"
FORK_NOTICE = (
    "A fork cites the parent archive root digest. It copies no authority, credentials, grants, offices, "
    "memberships, private memory, or consent from the parent room's participants, and it imports no parent records."
)


def _hex64(value: object) -> bool:
    return (isinstance(value, str) and len(value) == 64
        and all(char in "0123456789abcdef" for char in value))


def _read_input(path: Path, limit: int, code: str) -> bytes:
    """Read a caller-supplied input file outside the private state, bounded and without following its contents."""
    try:
        with path.open("rb") as handle:
            data = handle.read(limit + 1)
    except OSError:
        raise private.EncounterError(code) from None
    if len(data) > limit:
        raise private.EncounterError(code)
    return data


def archive_root_digest(bundle: Path, archive_binary: Path | None = None) -> tuple[JsonObject, str]:
    """Return the native `agentciv-archive root-digest` summary and the bundle's source world.

    The native utility validates the bundle and computes the digest. Python only checks that the
    utility read the same bytes this process read, so a bundle replaced between reads is refused.
    """
    raw = _read_input(bundle, MAX_BUNDLE_BYTES, "archive_bundle_invalid")
    try:
        parsed = _json(raw)
    except private.EncounterError:
        raise private.EncounterError("archive_bundle_invalid") from None
    parent_world = parsed.get("world")
    if not isinstance(parent_world, str) or not _identifier(parent_world):
        raise private.EncounterError("archive_bundle_invalid")
    found = archive_binary if archive_binary is not None else private.find_tool("agentciv-archive")
    if found is None:
        raise private.EncounterError("archive_binary_unavailable")
    try:
        completed = subprocess.run([str(found), "root-digest", str(bundle)], stdin=subprocess.DEVNULL,
            capture_output=True, timeout=30, check=False, cwd=ROOT)
    except (OSError, subprocess.SubprocessError):
        raise private.EncounterError("archive_binary_unavailable") from None
    if completed.returncode != 0 or len(completed.stdout) > CONFIG_BYTES:
        raise private.EncounterError("archive_bundle_invalid")
    try:
        summary = _json(completed.stdout)
    except private.EncounterError:
        raise private.EncounterError("archive_bundle_invalid") from None
    count = summary.get("record_count")
    if (set(summary) != {"bundle_sha256", "canonical_records_sha256", "record_count", "root_digest_sha256",
                         "preimage_version"}
        or not all(_hex64(summary.get(key)) for key in
                   ("bundle_sha256", "canonical_records_sha256", "root_digest_sha256"))
        or type(count) is not int or count < 1
        or summary.get("preimage_version") != ARCHIVE_PREIMAGE_VERSION):
        raise private.EncounterError("archive_bundle_invalid")
    if summary["bundle_sha256"] != hashlib.sha256(raw).hexdigest():
        raise private.EncounterError("archive_bundle_changed")
    return summary, parent_world


def _fork_lineage(summary: JsonObject, parent_world: str, statement_supplied: bool) -> JsonObject:
    return {
        "format": FORK_FORMAT,
        "parent_world": parent_world,
        "parent_root_digest_sha256": summary["root_digest_sha256"],
        "parent_bundle_sha256": summary["bundle_sha256"],
        "parent_canonical_records_sha256": summary["canonical_records_sha256"],
        "parent_record_count": summary["record_count"],
        "preimage_version": ARCHIVE_PREIMAGE_VERSION,
        "statement_supplied": statement_supplied,
        "carries": FORK_NOTICE,
    }


def _statement_text(statement: Path) -> str:
    raw = _read_input(statement, MAX_STATEMENT_BYTES, "statement_invalid")
    try:
        text = raw.decode("utf-8")
    except UnicodeError:
        raise private.EncounterError("statement_invalid") from None
    if not text.strip() or text.startswith("﻿") or "\x00" in text:
        raise private.EncounterError("statement_invalid")
    return text


def fork(bundle: Path, state: Path, world: str, writers: list[str], readers: list[str], port: int = 8787,
         retention_seconds: int = DEFAULT_RETENTION_SECONDS, *, statement: Path | None = None,
         expect_root_digest: str | None = None, host: str = "rust", host_binary: Path | None = None,
         archive_binary: Path | None = None) -> JsonObject:
    """Start a new room whose first event is an ordinary message citing a parent archive root digest.

    Only the bundle file is read; the parent room's state is never opened. No parent credential,
    grant, record or private memory is copied. The first writer authors the lineage message.
    """
    if expect_root_digest is not None and not _hex64(expect_root_digest):
        raise private.EncounterError("configuration_invalid")
    summary, parent_world = archive_root_digest(bundle, archive_binary)
    digest = str(summary["root_digest_sha256"])
    if expect_root_digest is not None and expect_root_digest != digest:
        raise private.EncounterError("lineage_digest_mismatch")
    if world == parent_world:
        raise private.EncounterError("fork_world_matches_parent")
    text = (_statement_text(statement) if statement is not None
        else f"This room branches from {parent_world} at archive root {digest}. No statement was supplied.")
    initialized = initialize(state, world, writers, readers, port, retention_seconds, host=host,
        host_binary=host_binary)
    author = writers[0]
    recipients = [item for item in writers + readers if item != author] or [author]
    lineage = _fork_lineage(summary, parent_world, statement is not None)
    try:
        with _running_seed_host(state, world, author, retention_seconds, host, host_binary) as (
            origin,
            token,
            endpoints,
        ):
            submit_url = _seed_endpoint(endpoints, "submit", origin)
            events_url = _seed_endpoint(endpoints, "events", origin)
            submission: JsonObject = {
                "protocol_version": "0.1-draft",
                "type": "message",
                "id": FORK_LINEAGE_ID,
                "world": world,
                "from": author,
                "to": recipients,
                "body": {"text": text, "fork_lineage": lineage},
            }
            status, receipt = _http_json("POST", submit_url, token=token, body=_bytes(submission),
                expected_origin=origin)
            if status != 200 or receipt.get("status") != "recorded" or not _identifier(receipt.get("event_id")):
                raise private.EncounterError("fork_submission_failed")
            event_id = str(receipt["event_id"])
            # Read back the retained event so the result names what the room actually holds.
            _fetch_event_sha(events_url, token, event_id, expected_origin=origin)
    except private.EncounterError as error:
        if error.code == "seed_submission_failed":
            raise private.EncounterError("fork_submission_failed") from None
        raise
    initialized.update({
        "outcome": "forked",
        "branched_from": digest,
        "parent_world": parent_world,
        "parent_record_count": summary["record_count"],
        "lineage_event_id": event_id,
        "lineage_author": author,
        "statement_supplied": statement is not None,
        "fork_host": host,
        "authority_transferred": False,
        "fork_notice": FORK_NOTICE,
    })
    return initialized


def verify_lineage(config: Path, view_path: Path, bundle: Path, archive_binary: Path | None = None) -> JsonObject:
    """Compare the first event of one saved caller view with a parent bundle's native root digest."""
    import encounter_client as client
    settings = client._configuration(config)
    try:
        view = client._decode(client._saved_view_bytes(view_path))
        client._validate_view(view, settings)
        ordered, _ = client._parse_view_events(view, settings)
    except private.EncounterError:
        raise
    except (ValueError, OSError, KeyError, TypeError, RuntimeError):
        raise private.EncounterError("invalid_private_view") from None
    if not ordered:
        raise private.EncounterError("lineage_not_found")
    identifier, _, event = ordered[0]
    body = event.get("body")
    message = body.get("message") if isinstance(body, dict) else None
    content = message.get("body") if isinstance(message, dict) else None
    claimed = content.get("fork_lineage") if isinstance(content, dict) else None
    if event.get("kind") != "message.recorded" or not isinstance(claimed, dict) or claimed.get("format") != FORK_FORMAT:
        raise private.EncounterError("lineage_not_found")
    summary, parent_world = archive_root_digest(bundle, archive_binary)
    if (claimed.get("parent_root_digest_sha256") != summary["root_digest_sha256"]
        or claimed.get("parent_bundle_sha256") != summary["bundle_sha256"]
        or claimed.get("parent_canonical_records_sha256") != summary["canonical_records_sha256"]
        or claimed.get("parent_record_count") != summary["record_count"]
        or claimed.get("parent_world") != parent_world):
        raise private.EncounterError("lineage_digest_mismatch")
    return {
        "outcome": "verified",
        "branched_from": summary["root_digest_sha256"],
        "parent_world": parent_world,
        "lineage_event_id": identifier,
        "lineage_actor": event.get("actor"),
        "scope": "copy_consistency_only_not_source_authenticity",
        "authority_transferred": False,
    }


def _configuration(state: Path) -> JsonObject:
    private.check_directory(state)
    config = _json(private.read_bounded(state / "host.json", CONFIG_BYTES))
    optional_keys = {"planned_ending", "oversight_notice_path", "autonomy_case_path", "charter_path", "charter_media_type", "activities"}
    if (set(config) - optional_keys != {"world_id", "title", "database_path", "listen", "visibility", "retention_seconds",
                       "max_payload_bytes", "credentials"}
        or not _identifier(config.get("world_id")) or not _identifier(config.get("title"))
        or config.get("database_path") != str(state / "world.sqlite") or config.get("visibility") != "addressed"
        or type(config.get("retention_seconds")) is not int or not 1 <= int(str(config["retention_seconds"])) <= 31536000
        or type(config.get("max_payload_bytes")) is not int or config["max_payload_bytes"] != PAYLOAD_BYTES):
        raise private.EncounterError("configuration_invalid")
    if "activities" in config:
        entries = config["activities"]
        if (not isinstance(entries, list) or not 1 <= len(entries) <= 12
                or any(not isinstance(item, dict) or set(item) != {"id", "name", "description", "launch"}
                       or item["launch"] != "local" or not all(isinstance(v, str) for v in item.values())
                       for item in entries)):
            raise private.EncounterError("configuration_invalid")
    listen = config.get("listen")
    if not isinstance(listen, str) or not listen.startswith("127.0.0.1:"):
        raise private.EncounterError("configuration_invalid")
    try:
        port = int(listen.removeprefix("127.0.0.1:"))
    except ValueError:
        raise private.EncounterError("configuration_invalid") from None
    if not 1 <= port <= 65535 or listen != f"127.0.0.1:{port}":
        raise private.EncounterError("configuration_invalid")
    credentials = config.get("credentials")
    if not isinstance(credentials, list) or not 1 <= len(credentials) <= 16:
        raise private.EncounterError("configuration_invalid")
    principals: set[str] = set()
    tokens: set[str] = set()
    for item in credentials:
        if not isinstance(item, dict) or set(item) != {"principal", "token", "read", "write"}:
            raise private.EncounterError("configuration_invalid")
        principal, token = item.get("principal"), item.get("token")
        if (not isinstance(principal, str) or not _identifier(principal) or principal in principals
            or not isinstance(token, str) or not 32 <= len(token) <= 256 or token in tokens
            or any(not (char.isascii() and (char.isalnum() or char in "_-")) for char in token)
            or type(item.get("read")) is not bool or type(item.get("write")) is not bool
            or not (item["read"] or item["write"])):
            raise private.EncounterError("configuration_invalid")
        principals.add(principal)
        tokens.add(token)
    if "oversight_notice_path" in config and config["oversight_notice_path"] != str(state / "oversight.json"):
        raise private.EncounterError("configuration_invalid")
    if "autonomy_case_path" in config and config["autonomy_case_path"] != str(state / "autonomy-case.json"):
        raise private.EncounterError("configuration_invalid")
    if "charter_path" in config and config["charter_path"] != str(state / "charter.md"):
        raise private.EncounterError("configuration_invalid")
    if "charter_media_type" in config and (
        "charter_path" not in config or config["charter_media_type"] != "text/markdown"
    ):
        raise private.EncounterError("configuration_invalid")
    # A missing or foreign-owned database is not permission to start a new world.
    private.check_file(state / "world.sqlite")
    return config


def _planned_end_unix(text: str) -> int | None:
    """Unix seconds for YYYY-MM-DDTHH:MM:SSZ, or None. Matches the hosts' parser."""
    if _NOT_AFTER_FORM.fullmatch(text) is None:
        return None
    year, month, day = int(text[0:4]), int(text[5:7]), int(text[8:10])
    hour, minute, second = int(text[11:13]), int(text[14:16]), int(text[17:19])
    if year < 1970 or hour > 23 or minute > 59 or second > 59:
        return None
    try:
        days = (datetime.date(year, month, day) - datetime.date(1970, 1, 1)).days
    except ValueError:
        return None
    return days * 86400 + hour * 3600 + minute * 60 + second


def _acceptable_planned_ending(planned_end: str, basis: str | None) -> bool:
    """True when a host would record this ending: future, and 30 days out or with a basis."""
    planned_unix = _planned_end_unix(planned_end)
    if planned_unix is None:
        return False
    now = int(time.time())
    if planned_unix <= now:
        return False
    if basis:
        return True
    return planned_unix - now >= _NOTICE_PERIOD_SECONDS


def _check_notices(state: Path, config: JsonObject) -> None:
    # Only the fixed private files may be published. Hosts validate the wire
    # schemas and the remaining notice period at each start.
    from encounter_client import _contains_secret
    values: list[object] = [config.get("activities", [])]
    if "oversight_notice_path" in config:
        values.append(_json(private.read_bounded(state / "oversight.json", 4096)))
    if "autonomy_case_path" in config:
        values.append(_json(private.read_bounded(state / "autonomy-case.json", 8192)))
    if "charter_path" in config:
        try:
            charter_text = private.read_bounded(state / "charter.md", 65536).decode("utf-8")
        except UnicodeError:
            raise private.EncounterError("configuration_invalid") from None
        if not charter_text.strip() or charter_text.startswith("\ufeff") or "\x00" in charter_text:
            raise private.EncounterError("configuration_invalid")
        values.append(charter_text)
    if "planned_ending" in config:
        ending = config["planned_ending"]
        if (not isinstance(ending, dict) or set(ending) - {"planned_end", "short_notice_basis"}
            or not isinstance(ending.get("planned_end"), str)
            or not re.fullmatch(r"[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z", ending["planned_end"])):
            raise private.EncounterError("configuration_invalid")
        basis = ending.get("short_notice_basis")
        if basis is not None and (not isinstance(basis, str) or not 1 <= len(basis) <= 500):
            raise private.EncounterError("configuration_invalid")
        values.append(ending)
    credentials = config["credentials"]
    if isinstance(credentials, list) and any(_contains_secret(values, item["token"]) for item in credentials):
        raise private.EncounterError("configuration_invalid")


def notice(state: Path, *, oversight: str | None = None, autonomy_case: str | None = None,
           charter: str | None = None, planned_end: str | None = None,
           short_notice_basis: str | None = None, remove_ending: bool = False) -> JsonObject:
    """Configure the next host start without changing any grant or publishing an event."""
    private.check_directory(state)
    if (sum((oversight is not None, autonomy_case is not None, charter is not None,
             planned_end is not None, remove_ending)) != 1
        or (short_notice_basis is not None and planned_end is None)
        or oversight not in (None, "on", "off")
        or autonomy_case not in (None, "on", "off")
        or charter not in (None, "on", "off")):
        raise private.EncounterError("configuration_invalid")
    with private.lock(state):
        config = _configuration(state)
        if oversight == "on":
            config["oversight_notice_path"] = str(state / "oversight.json")
        elif oversight == "off":
            config.pop("oversight_notice_path", None)
        elif autonomy_case == "on":
            config["autonomy_case_path"] = str(state / "autonomy-case.json")
        elif autonomy_case == "off":
            config.pop("autonomy_case_path", None)
        elif charter == "on":
            config["charter_path"] = str(state / "charter.md")
            config["charter_media_type"] = "text/markdown"
        elif charter == "off":
            config.pop("charter_path", None)
            config.pop("charter_media_type", None)
        elif remove_ending:
            config.pop("planned_ending", None)
        else:
            if planned_end is None or not _acceptable_planned_ending(planned_end, short_notice_basis):
                raise private.EncounterError("configuration_invalid")
            config["planned_ending"] = {"planned_end": planned_end, "short_notice_basis": short_notice_basis}
        _check_notices(state, config)
        raw = _bytes(config)
        if len(raw) > CONFIG_BYTES:
            raise private.EncounterError("configuration_invalid")
        private.replace_private(state / "host.json", raw)
        return {"outcome": "notice_configured", "restart_required": True, "host_validation_pending": True}


def _http_raw(url: str, *, expected_origin: str, max_bytes: int) -> tuple[int, dict[str, str], bytes]:
    _require_seed_url(url, expected_origin=expected_origin)
    request = urllib.request.Request(url, headers={"Accept": "*/*"}, method="GET")
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), _RefuseRedirect, DeferredHTTPSHandler)
    try:
        with opener.open(request, timeout=5) as response:
            status_code = int(response.status)
            headers = {key.lower(): value for key, value in response.headers.items()}
            payload = response.read(max_bytes + 1)
    except urllib.error.HTTPError as error:
        try:
            status_code = int(error.code)
            headers = {key.lower(): value for key, value in error.headers.items()}
            payload = error.read(max_bytes + 1)
        finally:
            error.close()
    if len(payload) > max_bytes:
        raise ValueError("response_too_large")
    return status_code, headers, payload


def _check_live_document(
    descriptor: JsonObject,
    origin: str,
    *,
    section_key: str,
    endpoint_key: str,
    max_bytes: int,
) -> JsonObject:
    section = descriptor.get(section_key)
    endpoints = descriptor.get("endpoints")
    if not isinstance(section, dict) or not isinstance(endpoints, dict):
        return {"advertised": False}
    sha256_expected = section.get("sha256")
    version = section.get("version")
    endpoint = endpoints.get(endpoint_key)
    result: JsonObject = {"advertised": True, "version": version, "sha256": sha256_expected}
    if sha256_expected is None:
        result["active"] = False
        return result
    if not isinstance(sha256_expected, str) or not _hex64(sha256_expected) or not isinstance(endpoint, str):
        result["verified"] = False
        return result
    try:
        http_status, headers, raw = _http_raw(endpoint, expected_origin=origin, max_bytes=max_bytes)
    except (OSError, ValueError, private.EncounterError):
        result["verified"] = False
        return result
    actual_sha = hashlib.sha256(raw).hexdigest()
    result["status"] = http_status
    result["verified"] = (
        http_status == 200
        and actual_sha == sha256_expected
        and headers.get("etag") == f'"{sha256_expected}"'
    )
    return result


def status(
    state: Path,
    *,
    check_live: bool = False,
    host_binary: Path | None = None,
    reader_binary: Path | None = None,
    archive_binary: Path | None = None,
) -> JsonObject:
    """Inspect room config, tools, notices, storage, and optional live discovery without mutating state."""
    from encounter_client import _contains_secret
    config = _configuration(state)
    _check_notices(state, config)
    storage = _storage_bytes(state, verify=True)
    origin = "http://" + str(config["listen"])
    credentials = config["credentials"]
    assert isinstance(credentials, list)
    members: list[JsonObject] = [
        {"principal": item["principal"], "read": item["read"], "write": item["write"]}
        for item in credentials
        if isinstance(item, dict)
    ]
    tokens = [str(item["token"]) for item in credentials if isinstance(item, dict) and isinstance(item.get("token"), str)]
    tool_entries: dict[str, JsonObject] = {}
    for tool_name, explicit in (
        ("agentciv-host", host_binary),
        ("agentciv-reader", reader_binary),
        ("agentciv-archive", archive_binary),
    ):
        found = explicit if explicit is not None else private.find_tool(tool_name)
        available = found is not None and found.is_file()
        tool_entries[tool_name] = {"available": available, "path": str(found) if available else None}
    planned_ending = config.get("planned_ending")
    result: JsonObject = {
        "outcome": "status",
        "world": config["world_id"],
        "origin": origin,
        "visibility": config["visibility"],
        "retention_seconds": config["retention_seconds"],
        "payload_bytes": config["max_payload_bytes"],
        "members": members,
        "notices_configured": {
            "oversight": "oversight_notice_path" in config,
            "autonomy_case": "autonomy_case_path" in config,
            "charter": "charter_path" in config,
            "planned_ending": planned_ending.get("planned_end") if isinstance(planned_ending, dict) else None,
            "short_notice_basis": planned_ending.get("short_notice_basis") if isinstance(planned_ending, dict) else None,
        },
        "storage_bytes": storage,
        "tools": tool_entries,
    }
    if check_live:
        live: JsonObject
        try:
            http_status, _, raw = _http_raw(
                f"{origin}/.well-known/agentciv",
                expected_origin=origin,
                max_bytes=CONFIG_BYTES,
            )
            descriptor = _json(raw) if http_status == 200 else {}
            if http_status == 200:
                live = {
                    "reachable": True,
                    "status": http_status,
                    "world": descriptor.get("id"),
                    "world_matches": descriptor.get("id") == config["world_id"],
                    "capabilities": descriptor.get("capabilities") if isinstance(descriptor.get("capabilities"), list) else [],
                    "documents": {
                        "charter": _check_live_document(
                            descriptor, origin, section_key="charter", endpoint_key="charter", max_bytes=65536
                        ),
                        "oversight": _check_live_document(
                            descriptor, origin, section_key="oversight", endpoint_key="oversight", max_bytes=4096
                        ),
                        "autonomy_case": _check_live_document(
                            descriptor, origin, section_key="autonomy_case", endpoint_key="autonomy_case", max_bytes=8192
                        ),
                    },
                }
                ending = descriptor.get("ending")
                if isinstance(ending, dict):
                    copied: JsonObject = {}
                    acceptable = True
                    for key in ("planned_end", "noticed_at", "short_notice_basis", "version"):
                        if key not in ending:
                            continue
                        value = ending[key]
                        if key == "version":
                            if isinstance(value, bool) or not isinstance(value, int):
                                acceptable = False
                                break
                        elif value is not None and not isinstance(value, str):
                            acceptable = False
                            break
                        copied[key] = value
                    if acceptable:
                        live["ending"] = copied
            else:
                live = {"reachable": True, "status": http_status, "world_matches": False}
        except (OSError, ValueError, private.EncounterError):
            live = {"reachable": False}
        if any(_contains_secret(live, token) for token in tokens):
            raise private.EncounterError("credential_reflected")
        result["live"] = live
    return result


def add_member(state: Path, principal: str, *, write: bool = True) -> JsonObject:
    """Change only a stopped room, committing the host grant after private provisioning."""
    private.check_directory(state)
    with private.lock(state):
        config = _configuration(state)
        _storage_bytes(state, verify=True)
        credentials = config["credentials"]
        if not isinstance(credentials, list):
            raise private.EncounterError("configuration_invalid")
        principals = [str(item["principal"]) for item in credentials if isinstance(item, dict)]
        if (not _identifier(principal) or principal in principals or len(principals) >= 16
                or ("activities" in config and any(principal == SEED_PRINCIPALS[s] for s in STUDIO_SEEDS))):
            raise private.EncounterError("configuration_invalid")
        number = len(principals) + 1
        cache = state / f"cache-{number:02}"
        client = state / f"client-{number:02}.json"
        if cache.exists() or client.exists():
            raise private.EncounterError("member_files_exist")
        token = secrets.token_urlsafe(32)
        private.create_directory(cache)
        private.write_new(client, _bytes({"format": CLIENT_FORMAT, "origin": "http://" + str(config["listen"]),
            "world": config["world_id"], "principal": principal, "token": token, "payload_bytes": PAYLOAD_BYTES,
            "cache_directory": str(cache), "private_cache_permission": CACHE_PERMISSION, "members": principals + [principal]}))
        credentials.append({"principal": principal, "token": token, "read": True, "write": write})
        private.replace_private(state / "host.json", _bytes(config))
        return {"outcome": "member_added", "principal": principal, "config": str(client), "write": write,
            "history": "existing_addressed_records_are_not_readdressed", "restart_required": True}


def _check_named(state: Path, path: Path, *, directory: bool) -> None:
    """Name the offending entry relative to the state directory so the operator can fix it."""
    try:
        if directory:
            private.check_directory(path)
        else:
            private.check_file(path)
    except private.EncounterError as error:
        raise private.EncounterError(error.code, name=path.relative_to(state).as_posix()) from None


def _port_available(listen: str) -> bool:
    """Probe the configured loopback port so a collision has its own fixed code."""
    port = int(listen.removeprefix("127.0.0.1:"))
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as probe:
        if os.name != "nt":
            # Matches the hosts' own listeners: lingering closed connections do not block a restart.
            probe.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        try:
            probe.bind(("127.0.0.1", port))
        except OSError:
            return False
    return True


@contextmanager
def _terminate_as_interrupt() -> Iterator[None]:
    """Treat SIGTERM like an interruption so the owned host is stopped, not orphaned."""
    if threading.current_thread() is not threading.main_thread():
        yield
        return

    def handler(signum: int, frame: FrameType | None) -> None:
        raise KeyboardInterrupt

    previous = signal.getsignal(signal.SIGTERM)
    signal.signal(signal.SIGTERM, handler)
    try:
        yield
    finally:
        signal.signal(signal.SIGTERM, previous)


STAGING_NAME = re.compile(r"\.inspect-request-[0-9a-f]{32}")


def _storage_bytes(state: Path, *, verify: bool = False) -> int:
    """Bounded inspection only: this is a soft cutoff, never a filesystem quota."""
    private.check_directory(state)
    total = 0
    visited = 0
    pending = [(state, 0)]
    try:
        while pending:
            directory, depth = pending.pop()
            for path in directory.iterdir():
                visited += 1
                if visited > 1024:
                    raise private.EncounterError("storage_entry_limit")
                try:
                    info = path.lstat()
                except FileNotFoundError:
                    # A caller can remove its own temporary staging file while scanned.
                    continue
                if stat.S_ISLNK(info.st_mode) or getattr(info, "st_file_attributes", 0) & 0x400:
                    raise private.EncounterError("private_path_link")
                if stat.S_ISDIR(info.st_mode):
                    # This assembly creates one level of caller caches, and inside a cache only the
                    # private staging directories that inspect-request creates and removes.
                    if depth == 1 and not STAGING_NAME.fullmatch(path.name) or depth > 1:
                        raise private.EncounterError("private_directory_invalid")
                    if verify:
                        _check_named(state, path, directory=True)
                    pending.append((path, depth + 1))
                else:
                    if not stat.S_ISREG(info.st_mode):
                        raise private.EncounterError("private_file_invalid", name=path.relative_to(state).as_posix())
                    if verify:
                        _check_named(state, path, directory=False)
                    total += info.st_size
    except OSError:
        raise private.EncounterError("storage_check_failed") from None
    return total


MAX_HOST_STDERR_BYTES = 4096
MAX_HOST_DETAIL_CHARS = 240
_ABSOLUTE_PATH_RE = re.compile(
    r"(?:[A-Za-z]:[\\/]|\\\\[^\s\\]+\\|(?:^|[\s'\"(])/(?:Users|home|tmp|var|private|etc|root|opt|mnt)/)"
)


@dataclass
class OwnedHost:
    process: subprocess.Popen[bytes]
    ready: threading.Event
    reader: threading.Thread
    stderr_reader: threading.Thread | None = None
    stderr_chunks: list[bytes] = field(default_factory=list)
    stderr_lock: threading.Lock = field(default_factory=threading.Lock)
    redact_tokens: tuple[str, ...] = ()
    redact_paths: tuple[str, ...] = ()


def _host_stderr_hint(host: OwnedHost) -> str | None:
    if host.stderr_reader is not None and host.stderr_reader.is_alive():
        host.stderr_reader.join(timeout=0.5)
    with host.stderr_lock:
        raw = b"".join(host.stderr_chunks)
    if not raw:
        return None
    text = raw.decode("utf-8", errors="replace")
    cleaned = " ".join("".join(ch if (ord(ch) >= 32 and ord(ch) != 127) else " " for ch in text).split())
    if not cleaned:
        return None
    for secret in host.redact_tokens:
        if secret and secret in cleaned:
            return None
    if "Bearer " in cleaned:
        return None
    for private_path in host.redact_paths:
        if private_path:
            cleaned = cleaned.replace(private_path, "<state>")
    if _ABSOLUTE_PATH_RE.search(cleaned):
        return None
    if len(cleaned) > MAX_HOST_DETAIL_CHARS:
        cleaned = cleaned[: MAX_HOST_DETAIL_CHARS - 3].rstrip() + "..."
    return cleaned


def _start(
    argv: list[str],
    origin: str,
    *,
    redact_tokens: tuple[str, ...] = (),
    redact_paths: tuple[str, ...] = (),
) -> OwnedHost:
    try:
        process = subprocess.Popen(argv, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
            stderr=subprocess.PIPE, cwd=ROOT, umask=0o077 if os.name != "nt" else -1)
    except OSError:
        raise private.EncounterError("host_start_failed") from None
    ready = threading.Event()
    expected = f"discovery {origin}/.well-known/agentciv".encode("ascii")
    stderr_chunks: list[bytes] = []
    stderr_lock = threading.Lock()

    def drain() -> None:
        pipe = process.stdout
        if pipe is None:
            return
        line = bytearray()
        oversized = False
        try:
            while True:
                byte = pipe.read(1)
                if not byte:
                    break
                if byte == b"\n":
                    if not oversized and bytes(line).rstrip(b"\r") == expected:
                        ready.set()
                    line.clear()
                    oversized = False
                elif len(line) < 512:
                    line.extend(byte)
                else:
                    oversized = True
        except OSError:
            pass
        finally:
            pipe.close()

    def drain_stderr() -> None:
        pipe = process.stderr
        if pipe is None:
            return
        retained = 0
        try:
            while True:
                chunk = pipe.read(256)
                if not chunk:
                    break
                if retained < MAX_HOST_STDERR_BYTES:
                    keep = chunk[: MAX_HOST_STDERR_BYTES - retained]
                    with stderr_lock:
                        stderr_chunks.append(keep)
                    retained += len(keep)
        except OSError:
            pass
        finally:
            pipe.close()

    reader = threading.Thread(target=drain, daemon=True)
    stderr_reader = threading.Thread(target=drain_stderr, daemon=True)
    owned = OwnedHost(process, ready, reader, stderr_reader, stderr_chunks, stderr_lock, redact_tokens, redact_paths)
    try:
        reader.start()
        stderr_reader.start()
    except (RuntimeError, KeyboardInterrupt):
        _stop_owned(owned)
        raise private.EncounterError("host_start_failed") from None
    return owned


def _stop_owned(host: OwnedHost) -> None:
    process = host.process
    try:
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=3)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait(timeout=3)
        if host.reader.is_alive():
            host.reader.join(timeout=1)
        elif process.stdout is not None:
            process.stdout.close()
        if host.stderr_reader is not None and host.stderr_reader.is_alive():
            host.stderr_reader.join(timeout=1)
        elif process.stderr is not None:
            process.stderr.close()
    except (OSError, subprocess.SubprocessError):
        raise private.EncounterError("host_cleanup_failed") from None


def _wait_ready(host: OwnedHost) -> None:
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        if host.process.poll() is not None:
            raise private.EncounterError("host_start_failed", detail=_host_stderr_hint(host))
        if host.ready.wait(0.1):
            return
    raise private.EncounterError("host_start_timeout")


def serve(state: Path, host: str = "rust", host_binary: Path | None = None, *,
          seconds: int = DEFAULT_SERVE_SECONDS, max_storage_bytes: int = 67108864) -> JsonObject:
    if (host not in ("rust", "python") or type(seconds) is not int or not 1 <= seconds <= MAX_SERVE_SECONDS
        or type(max_storage_bytes) is not int or not _MIN_STORAGE_BYTES <= max_storage_bytes <= _MAX_STORAGE_BYTES
        or (host == "python" and host_binary is not None)):
        raise private.EncounterError("configuration_invalid")
    with private.lock(state):
        config = _configuration(state)
        _check_notices(state, config)
        if _storage_bytes(state, verify=True) >= max_storage_bytes:
            raise private.EncounterError("storage_limit")
        # Validate all retained files first. Never repair ownership or replace a
        # retained sidecar: WAL content can include acknowledged transactions.
        _provision_sidecars(state)
        argv = _host_argv(state / "host.json", host, host_binary)
        origin = "http://" + str(config["listen"])
        if not _port_available(str(config["listen"])):
            raise private.EncounterError("port_in_use")
        credentials = config["credentials"]
        redact_tokens = tuple(
            str(item["token"])
            for item in (credentials if isinstance(credentials, list) else [])
            if isinstance(item, dict) and isinstance(item.get("token"), str)
        )
        redact_paths = tuple(dict.fromkeys((str(state), str(state.resolve()))))
        with _terminate_as_interrupt():
            owned = _start(argv, origin, redact_tokens=redact_tokens, redact_paths=redact_paths)
            try:
                _wait_ready(owned)
                print(json.dumps({"outcome": "serving", "world": config["world_id"], "origin": origin,
                    "session_seconds": seconds, "storage_soft_cutoff_bytes": max_storage_bytes,
                    "host_binary": argv[0]}), flush=True)
                deadline = time.monotonic() + seconds
                reason = "session_limit"
                while time.monotonic() < deadline:
                    if owned.process.poll() is not None:
                        raise private.EncounterError("host_exited", detail=_host_stderr_hint(owned))
                    if _storage_bytes(state) >= max_storage_bytes:
                        reason = "storage_soft_cutoff"
                        break
                    time.sleep(min(1.0, max(0.0, deadline - time.monotonic())))
            except KeyboardInterrupt:
                reason = "interrupted"
            finally:
                _stop_owned(owned)
        return {"outcome": "stopped", "reason": reason, "state_retained": True,
            "scope": "owned_foreground_host_only_no_runtime_dispatch_stop"}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    init = commands.add_parser("init", help="initialize a private local room (empty by default, with optional disclosed seeds)")
    init.add_argument("--state", required=True, type=Path)
    init.add_argument("--desktop-dir", type=Path,
                      help="for studio seeds, create a separate new sibling folder with a first-writer Board profile")
    init.add_argument("--world", required=True)
    init.add_argument("--writer", required=True, action="append")
    init.add_argument("--reader", action="append", default=[])
    init.add_argument("--port", type=int, default=8787)
    init.add_argument(
        "--retention-seconds",
        type=int,
        default=DEFAULT_RETENTION_SECONDS,
        help=(
            "room retention knob: minimum advertised history and retry-deduplication window in seconds "
            "(1 to 31536000, default 86400; separate from serve --seconds and per-visit trial budgets; "
            "use e.g. 2592000 for 30-day intermittent return)"
        ),
    )
    init.add_argument(
        "--seed",
        choices=SEED_CHOICES,
        help="opt-in disclosed seed, including text-only studio packs. Omit for the empty-room control",
    )
    init.add_argument(
        "--host",
        choices=("rust", "python"),
        default="rust",
        help="host implementation used when seeding with --seed (default: rust)",
    )
    init.add_argument("--host-binary", type=Path, help="explicit agentciv-host binary used when seeding with --seed")
    notices = commands.add_parser("notice", help="configure a stopped room for its next start")
    notices.add_argument("--state", required=True, type=Path)
    choice = notices.add_mutually_exclusive_group(required=True)
    choice.add_argument("--oversight", choices=("on", "off"), help="publish or retire the private oversight.json")
    choice.add_argument("--autonomy-case", choices=("on", "off"), help="publish or retire the private autonomy-case.json")
    choice.add_argument("--charter", choices=("on", "off"), help="publish or retire the private charter.md")
    choice.add_argument("--planned-end", help="future UTC instant YYYY-MM-DDTHH:MM:SSZ; at least 30 days away unless --short-notice-basis is set. Past, impossible, and short dates without a basis are refused before host.json changes")
    choice.add_argument("--remove-ending", action="store_true")
    notices.add_argument("--short-notice-basis", help="public reason required for less than 30 days")
    room_status = commands.add_parser(
        "status",
        help="inspect room configuration, tools, configured notices, and optional live discovery",
    )
    room_status.add_argument("--state", required=True, type=Path)
    room_status.add_argument("--check-live", action="store_true", help="also fetch /.well-known/agentciv and SHA-256 verify advertised notices")
    room_status.add_argument("--host-binary", type=Path)
    room_status.add_argument("--reader-binary", type=Path)
    room_status.add_argument("--archive-binary", type=Path)
    forking = commands.add_parser(
        "fork",
        help="start a new private room whose first message cites a parent archive bundle's root digest",
    )
    forking.add_argument("--from-bundle", required=True, type=Path,
        help="agentciv-archive bundle of the parent room; only this file is read")
    forking.add_argument("--state", required=True, type=Path)
    forking.add_argument("--world", required=True, help="new world identifier; must differ from the parent world")
    forking.add_argument("--writer", required=True, action="append",
        help="new writer grant; the first writer authors the lineage message")
    forking.add_argument("--reader", action="append", default=[])
    forking.add_argument("--port", type=int, default=8787)
    forking.add_argument("--retention-seconds", type=int, default=DEFAULT_RETENTION_SECONDS)
    forking.add_argument("--statement", type=Path,
        help="optional UTF-8 statement file (at most 8192 bytes), for example a rejection of the founders")
    forking.add_argument("--expect-root-digest",
        help="refuse the fork unless the bundle's native root digest equals this lowercase hex value")
    forking.add_argument("--host", choices=("rust", "python"), default="rust")
    forking.add_argument("--host-binary", type=Path)
    forking.add_argument("--archive-binary", type=Path)
    member = commands.add_parser("member", help="add a member while the room is stopped")
    member.add_argument("--state", required=True, type=Path)
    member.add_argument("--principal", required=True)
    member.add_argument("--read-only", action="store_true")
    hosting = commands.add_parser(
        "serve",
        help="run a bounded foreground host session; chain repeated sessions on the same state for longer runs",
    )
    hosting.add_argument("--state", required=True, type=Path)
    hosting.add_argument("--host", choices=("rust", "python"), default="rust")
    hosting.add_argument("--host-binary", type=Path)
    hosting.add_argument(
        "--seconds",
        type=int,
        default=DEFAULT_SERVE_SECONDS,
        help=(
            "host serve-window knob: bounded foreground session duration in seconds "
            "(1 to 604800 [7 days], default 7200 [2 hours]; separate from init --retention-seconds "
            "and per-visit trial budgets in trial manifests; chain bounded sessions on the same "
            "room state for longer runs, never an always-on host)"
        ),
    )
    hosting.add_argument("--max-storage-bytes", type=int, default=67108864,
        help="soft storage cutoff in bytes, from 1048576 (1 MiB) to 1073741824 (1 GiB); default 67108864 (64 MiB)")
    reading = commands.add_parser("read", help="fetch permitted room history into a new private saved view")
    reading.add_argument("--config", required=True, type=Path)
    reading.add_argument("--save", type=Path)
    syncing = commands.add_parser("sync", help="validate saved history and fetch only new events")
    syncing.add_argument("--config", required=True, type=Path)
    syncing.add_argument("--previous", type=Path, help="view saved by sync for this member and room. Omit for a fresh sync.")
    syncing.add_argument("--save", type=Path)
    for reader_command in (reading, syncing):
        choice = reader_command.add_mutually_exclusive_group()
        choice.add_argument("--reader-binary", type=Path)
        choice.add_argument("--python-reader", action="store_true",
                            help="use the standard library for a read-only view without offer projection")
    showing = commands.add_parser("show", help="render a saved private caller view without network access")
    showing.add_argument("view", type=Path)
    showing.add_argument("--config", required=True, type=Path)
    showing.add_argument("--event-id", help="inspect one exact saved event, including its quoted original JSON")
    showing.add_argument(
        "--since",
        type=Path,
        help="earlier saved view from this caller to compute a compact client-side read-only digest",
    )
    showing.add_argument(
        "--verify-lineage",
        type=Path,
        metavar="BUNDLE",
        help="check the view's first event against the parent bundle's native root digest",
    )
    showing.add_argument("--archive-binary", type=Path)
    refusing = commands.add_parser(
        "refusals",
        help="list every decline, objection and withdrawal in one saved caller view, offline and unscored",
    )
    refusing.add_argument("view", type=Path)
    refusing.add_argument("--config", required=True, type=Path)
    offers = commands.add_parser("offers", help="page activities in one complete saved observation offline")
    offers.add_argument("view", type=Path)
    offers.add_argument("--config", required=True, type=Path)
    offers.add_argument("--query", default="",
        help="literal offer query: at most 128 Unicode scalars and 512 bytes, with no control characters")
    offers.add_argument("--continuation")
    offers.add_argument("--reader-binary", type=Path)
    comparing = commands.add_parser("changes", help="compare two complete private saved views offline")
    comparing.add_argument("current", type=Path)
    comparing.add_argument("--previous", required=True, type=Path)
    comparing.add_argument("--config", required=True, type=Path)
    comparing.add_argument("--reader-binary", type=Path)
    returning = commands.add_parser("return", help="inspect changes, corrections and declared dependencies offline")
    returning.add_argument("current", type=Path)
    returning.add_argument("--previous", required=True, type=Path)
    returning.add_argument("--config", required=True, type=Path)
    returning.add_argument("--event-id")
    returning.add_argument("--reader-binary", type=Path)
    inspecting = commands.add_parser("inspect-request", help="inspect one private request journal against a complete saved view offline")
    inspecting.add_argument("journal", type=Path)
    inspecting.add_argument("--view", required=True, type=Path)
    inspecting.add_argument("--prior", type=Path, help="optional earlier complete view for one withdrawal target")
    inspecting.add_argument("--config", required=True, type=Path)
    inspecting.add_argument("--reader-binary", type=Path)
    submission = commands.add_parser("submit", help="publish a caller-authored message or collaboration JSON record")
    submission.add_argument("--config", required=True, type=Path)
    submission.add_argument("--record", required=True, type=Path)
    submission.add_argument("--basis", type=Path)
    submission.add_argument("--reader-binary", type=Path)
    speaking = commands.add_parser("say", help="publish a message from text alone; the room fills in the envelope")
    speaking.add_argument("--config", required=True, type=Path)
    speaking.add_argument("--text", required=True)
    speaking.add_argument("--to", action="append", help="recipient principal; repeat for several. Default is the other principals in this client file's members list. A file with no members list needs --to. member rewrites only the new client file")
    speaking.add_argument("--basis", type=Path)
    speaking.add_argument("--reader-binary", type=Path)
    args = parser.parse_args()
    try:
        if args.command == "init":
            result = initialize(
                args.state,
                args.world,
                args.writer,
                args.reader,
                args.port,
                args.retention_seconds,
                seed=args.seed,
                desktop_dir=args.desktop_dir,
                host=args.host,
                host_binary=args.host_binary,
            )
        elif args.command == "fork":
            result = fork(args.from_bundle, args.state, args.world, args.writer, args.reader, args.port,
                args.retention_seconds, statement=args.statement, expect_root_digest=args.expect_root_digest,
                host=args.host, host_binary=args.host_binary, archive_binary=args.archive_binary)
        elif args.command == "show" and args.verify_lineage is not None:
            if args.since is not None or args.event_id is not None:
                raise private.EncounterError("configuration_invalid")
            result = verify_lineage(args.config, args.view, args.verify_lineage, args.archive_binary)
        elif args.command == "notice":
            result = notice(
                args.state,
                oversight=args.oversight,
                autonomy_case=args.autonomy_case,
                charter=args.charter,
                planned_end=args.planned_end,
                short_notice_basis=args.short_notice_basis,
                remove_ending=args.remove_ending,
            )
        elif args.command == "status":
            result = status(
                args.state,
                check_live=args.check_live,
                host_binary=args.host_binary,
                reader_binary=args.reader_binary,
                archive_binary=args.archive_binary,
            )
        elif args.command == "member":
            result = add_member(args.state, args.principal, write=not args.read_only)
        elif args.command == "serve":
            result = serve(args.state, args.host, args.host_binary, seconds=args.seconds,
                max_storage_bytes=args.max_storage_bytes)
        else:
            import encounter_client
            if args.command == "show":
                if args.since is not None:
                    print(encounter_client.show(args.config, args.view, event_id=args.event_id, since=args.since))
                else:
                    print(encounter_client.show(args.config, args.view, event_id=args.event_id))
                return 0
            elif args.command == "refusals":
                result = encounter_client.refusals(args.config, args.view)
            elif args.command == "changes":
                import encounter_return
                result = encounter_return.changes(args.config, args.current, args.previous, reader_binary=args.reader_binary)
            elif args.command == "return":
                import encounter_return
                result = encounter_return.changes(args.config, args.current, args.previous,
                    reader_binary=args.reader_binary, include_corrections=True, event_id=args.event_id)
            elif args.command == "offers":
                result = encounter_client.offers(args.config, args.view, query=args.query,
                    continuation=args.continuation, reader_binary=args.reader_binary)
            elif args.command == "inspect-request":
                import encounter_request
                result = encounter_request.inspect(args.config, args.journal, args.view,
                    reader_binary=args.reader_binary, prior_path=args.prior)
            elif args.command in ("read", "sync") and args.python_reader:
                import encounter_reader
                result = encounter_reader.read(args.config, args.save, sync=args.command == "sync",
                                               previous=getattr(args, "previous", None))
            elif args.command == "read":
                result = encounter_client.read(args.config, args.save, reader_binary=args.reader_binary)
            elif args.command == "sync":
                result = encounter_client.sync(args.config, args.previous, args.save, reader_binary=args.reader_binary)
            elif args.command == "say":
                result = encounter_client.say(args.config, args.text, args.to, args.basis, reader_binary=args.reader_binary)
            else:
                result = encounter_client.submit(args.config, args.record, args.basis, reader_binary=args.reader_binary)
        print(json.dumps(result, ensure_ascii=True))
        return 0 if result.get("outcome") in ("initialized", "member_added", "notice_configured", "status", "stopped", "read", "synced", "recorded", "compared", "inspected", "offers", "listed", "forked", "verified") else 1
    except private.EncounterError as error:
        import encounter_client
        print(json.dumps(encounter_client.format_error(error), ensure_ascii=True))
        return 1
    except (OSError, ValueError, RecursionError, subprocess.SubprocessError):
        import encounter_client
        failure = encounter_client.format_error(private.EncounterError("local_operation_failed"))
        print(json.dumps(failure, ensure_ascii=True))
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
