"""Private manual encounter client using existing loopback contracts.

Authored request bytes are never regenerated or executed. Private read caches
are local views, not permission to publish records or an atomic history claim.
"""
from __future__ import annotations

import hashlib
import json
import subprocess
import sys
import uuid
from collections.abc import Iterator
from contextlib import contextmanager
from datetime import datetime, timezone
from decimal import Decimal
from pathlib import Path
from urllib.parse import urlsplit

import collaboration as civic
import local_participant as wire
import encounter_private as private

JsonObject = dict[str, object]
CONFIG_FORMAT = "agentciv-local-encounter-client/0.1-example"
VIEW_FORMAT = "agentciv-private-encounter-view/0.1-example"
PYTHON_VIEW_FORMAT = "agentciv-python-encounter-view/0.1-example"
JOURNAL_FORMAT = "agentciv-private-encounter-request/0.1-example"
CACHE_PERMISSION = "operator_authorized_local_view_only_no_public_export"
MAX_CONFIG = 65536
MAX_OUTPUT = 4 * 1024 * 1024
MAX_CACHE = 16 * 1024 * 1024
MAX_FILES = 16
PREFIX_READ_FAILURES = ("prefix_changed", "prefix_unavailable", "cursor_expired")
BUDGETS: JsonObject = {"max_pages": 32, "max_events": 2048, "max_response_bytes": 262144,
    "max_record_bytes": 16000, "max_total_bytes": 4194304, "seconds": 30}
BUDGET_ERROR_LIMITS: dict[str, str] = {
    "page_limit": "max_pages",
    "event_limit": "max_events",
    "response_limit": "max_response_bytes",
    "record_limit": "max_record_bytes",
    "total_byte_limit": "max_total_bytes",
}
# Native reader diagnostics that the wrapper passes through unchanged.
READER_PASSTHROUGH_CODES = (*PREFIX_READ_FAILURES, "prefix_validation_unsupported", "prefix_validation_failed",
    "invalid_resume_state", "forbidden", "authentication_required")
OFFER_PAGE_CODES = ("invalid_offer_continuation", "invalid_offer_query")
# Every failure code the wrapper can print has one safe next step. docs/LOCAL_ENCOUNTER.md lists
# the same text, and test_local_room_dx.py checks that the code, the guide, and this table agree.
SAFE_NEXT_STEPS: dict[str, str] = {
    # First-run codes listed near the top of the guide.
    "host_binary_unavailable": "Build or install agentciv-host and pass an explicit --host-binary path if needed, or pass --host python to use the Python host.",
    "reader_binary_not_found": "Build or install agentciv-reader and pass an explicit --reader-binary path if needed.",
    "host_unreachable": "Confirm the foreground host is running and the configured origin still points at it; do not invent a new room.",
    "host_read_timeout": "Wait and retry the same read path within the configured seconds budget; do not issue a new say id to recover.",
    "private_path_exists": "Inspect the existing private path and choose a new state directory; do not overwrite or adopt it automatically.",
    "private_lock_unavailable": "Stop or wait for the other process holding the room lock; do not start a second host on the same state.",
    "room_exceeds_client_budget": "Inspect the named client budget limit (limit and configured_value), preserve the request journal, and stop for explicit review; do not issue a new say id.",
    "reader_failed": "Preserve the request journal and stop for explicit reconciliation; do not issue a new say id.",
    # Arguments and private state.
    "configuration_invalid": "Check the command arguments against --help and the documented limits, and check that the state directory was created by init; do not edit host.json or client files by hand to recover.",
    "saved_view_missing": "No saved view was found at the supplied path. Check the view_path returned by read or sync for this member and room.",
    "client_configuration_missing": "No client configuration was found at --config. Use the absolute path to a client-NN.json file from init or member.",
    "invalid_client_configuration": "Pass a client configuration file that init or member wrote for this room; do not edit its token or origin by hand.",
    "private_path_invalid": "Pass an absolute path on a local file system, not a relative path or a network share.",
    "private_path_in_checkout": "Choose a private path outside the repository checkout and .agents.",
    "private_path_link": "Choose a private path with no symbolic link or junction in it; the wrapper does not follow links.",
    "private_directory_invalid": "Inspect the private directory: it must be a real directory you own with owner-only permissions; choose a new state directory rather than repairing it automatically.",
    "private_directory_failed": "Check that the parent directory exists and that you can write to it, then choose a new state directory.",
    "private_file_invalid": "Inspect the named private file: it must be a regular single-link file you own with owner-only permissions; do not loosen or repair it automatically.",
    "private_file_failed": "Check that the private file still exists and that you can read and write it; restore it from your own copy rather than recreating it.",
    "private_file_too_large": "Inspect the private file; it exceeds the wrapper's fixed read bound and was not read.",
    "private_bound_invalid": "Report the command you ran as a wrapper defect; this is an internal bound check, not a room failure.",
    "private_permissions_invalid": "Find out who changed the permissions, then restore owner-only access yourself or choose a new state directory; the wrapper does not repair them.",
    "private_permissions_unavailable": "Use a local file system where owner-only permissions can be set and checked; the wrapper does not continue without them.",
    "private_write_failed": "Check free disk space and write access to the private directory, then inspect the named file before retrying.",
    "storage_check_failed": "Check that you can still read the whole state directory before serving it again.",
    "storage_entry_limit": "Inspect the state directory for entries you did not expect; it holds more entries than the wrapper will scan, so remove only files you added or choose a new state directory.",
    "member_files_exist": "Inspect the existing member files or choose another principal; member does not overwrite an existing grant.",
    "local_operation_failed": "Preserve any request journal and do not issue a new say id; run a read to check the room, and if the failure repeats, report the command and this code without credentials or private files.",
    # The foreground host.
    "port_in_use": "Stop the other process on the configured port or initialize a new room on another port; serve does not choose a different port.",
    "storage_limit": "The retained room already reaches --max-storage-bytes; raise the cutoff from 1048576 to 1073741824 bytes, or export what you may copy and start a new room.",
    "host_start_failed": "Check any included host detail and confirm the host binary path names a working agentciv-host from this checkout or release, then retry serve on the same state; after a failed seeded init, choose a new state directory.",
    "host_start_timeout": "Check that the host binary comes from this checkout or release and that the machine is not overloaded, then retry serve on the same state; after a failed seeded init, choose a new state directory.",
    "host_exited": "Inspect any included host detail to find why it stopped; the room state is retained, so start the same serve command again rather than creating a new world.",
    "host_cleanup_failed": "Look for a leftover agentciv-host process started from this state and stop it yourself before serving again.",
    # Reading and saved views.
    "reader_process_failed": "Check that the agentciv-reader binary can be executed, then retry the same read.",
    "invalid_reader_output": "Check that agentciv-reader comes from the same checkout or release as this wrapper; do not use its output.",
    "private_read_failed": "Retry the same read once; if it repeats, check the client configuration and cache directory, and do not issue a new say id.",
    "private_view_too_large": "Stop for explicit review: the view exceeds the wrapper's output bound and was not saved.",
    "private_cache_full": "Remove saved views you no longer need from this member's cache_directory, keeping every journal from an uncertain write, then retry.",
    "invalid_cache_entry": "Remove the entry that is not a regular file from this member's cache_directory; the wrapper does not delete it.",
    "invalid_private_view": "Pass a saved view that read or sync wrote for this member and room; do not edit saved views by hand.",
    "invalid_private_view_path": "Save views as view-*.json inside this member's configured cache_directory.",
    "credential_reflected": "Stop and do not share the output or saved file: a bearer credential appeared where none belongs. Report the command without the credential.",
    "invalid_offer_projection": "Check that agentciv-reader comes from the same checkout or release as this wrapper; the offer view was not shown.",
    "invalid_offer_continuation": "Pass the next_continuation value from the previous offers page unchanged, with the same saved view and query.",
    "invalid_offer_query": "Check the --query value: at most 128 Unicode scalars, 512 bytes, and no control characters.",
    "private_render_too_large": "Narrow the output with show --event-id or show --since; the full rendering exceeds the output bound.",
    "event_not_in_saved_view": "Check the event id, or read or sync a newer view that contains it.",
    "conflicting_observations": "Keep both saved views for review; they disagree about record order, so do not merge them or choose one silently.",
    "reversed_observations": "Pass the earlier saved view as --previous and the later one as the current view.",
    "invalid_retrieval_interval": "Pass views that read or sync saved; their retrieval times are missing or inconsistent.",
    "private_view_budget_invalid": "Pass a saved view produced under this wrapper's client budgets; do not edit saved views by hand.",
    "return_view_too_large": "Narrow the comparison with --event-id; the result exceeds the output bound.",
    "correction_view_incomplete": "Compare views that reached the end of the room; a correction trail needs complete views.",
    "invalid_correction_view": "Check that agentciv-reader comes from the same checkout or release as this wrapper; the correction view was not usable.",
    "prefix_changed": "Save a fresh full view with read and compare it with the previous one; earlier history no longer matches the saved prefix.",
    "prefix_unavailable": "Save a fresh full view with read; the host no longer offers the saved prefix, for example after retention.",
    "cursor_expired": "Save a fresh full view with read; the saved cursor has expired.",
    "prefix_validation_unsupported": "Use read for a full view; this host does not support incremental prefix validation.",
    "prefix_validation_failed": "Save a fresh full view with read and stop for review before writing; the prefix check could not be completed.",
    "invalid_resume_state": "Pass an unedited view saved by sync for this member and room, or start a fresh sync without --previous. A full read has no resume cursor.",
    "forbidden": "Use the configuration of a member whose grant allows this, or ask the room's operator; a refused grant is not a participant's decision.",
    "authentication_required": "Check that the client configuration belongs to the room now listening on its origin; the host did not accept its credential.",
    # Writing.
    "empty_message": "Pass non-empty text to say, or choose not to speak; silence is a valid outcome.",
    "invalid_message_text": "Pass message text that is valid Unicode; nothing was sent.",
    "invalid_recipient": "Pass --to with each principal, such as agent:reader. A client file with no members list cannot guess an audience.",
    "invalid_authored_json": "Write the record file as one JSON object; nothing was sent.",
    "invalid_authored_record": "Fix the field named in the failure and submit again; nothing was sent.",
    "authored_record_too_large": "Shorten the record to the documented record size limit; an oversized record is not sent.",
    "invalid_source_reference": "Name the source artifact by its author, artifact id, and a positive revision.",
    "source_unavailable": "Read or sync a current view and check that the referenced artifact revision is visible to you before referring to it.",
    "stale_private_basis": "Read or sync a fresh view, review what changed, and decide again before writing; do not reuse the stale basis.",
    "world_changed": "Stop: the origin now serves a different world. Check the configuration and do not write to it.",
    "invalid_discovery_endpoint": "Stop: discovery named an endpoint outside the configured origin. Do not write; check which host is listening there.",
    "grievances_unavailable": "This room does not advertise collaboration.grievances. No request was sent.",
    "commitments_unavailable": "This room does not advertise collaboration.commitments. No request was sent.",
    "grant_events_unavailable": "This room does not advertise collaboration.grant_events. No request was sent.",
    "grant_paths_unavailable": "This room does not advertise collaboration.grant_paths. No request was sent.",
    "collaboration_unavailable": "This host does not advertise collaboration.submit; use say for a plain message, or a host that implements the collaboration extension.",
    "private_submit_failed": "Preserve the request journal and inspect it before any other write; do not issue a new say id.",
    "invalid_receipt": "Preserve the request journal and stop for explicit reconciliation; the receipt does not match the request.",
    "stored_record_changed": "Preserve the request journal and stop for explicit reconciliation; the stored record differs from what was sent.",
    "stored_record_unavailable": "Preserve the request journal and stop for explicit reconciliation; the stored record was not found when read back.",
    # Inspecting a request journal.
    "invalid_request_journal": "Pass an unedited journal that say or submit wrote for this member.",
    "invalid_request_inspection": "Pass an unedited journal and saved view for this member; the inspection could not be completed.",
    "request_inspection_too_large": "Inspect against a smaller saved view; the result exceeds the output bound.",
    "request_staging_cleanup_failed": "Inspect the .inspect-request-* directory in the cache and remove only entries you recognize; the wrapper does not delete unexpected entries.",
    "request_syntax_unavailable": "Preserve the journal and stop for explicit reconciliation; the reader could not parse the journaled request.",
    "request_validator_unavailable": "Check that agentciv-reader comes from the same checkout or release as this wrapper, then retry the inspection.",
    "prior_observation_not_applicable": "Pass --prior only when inspecting a withdrawal.",
    # Seeds, forks, and lineage.
    "seed_fixture_unavailable": "Check that the seed fixture files under examples/participants/fixtures are present in this checkout.",
    "seed_fixture_invalid": "Restore the frozen seed fixture from the repository; its contents or digest changed.",
    "seed_submission_failed": "Inspect the partial private state, then choose a new state directory and run init again; do not reuse a partly seeded room.",
    "statement_invalid": "Pass a UTF-8 statement file of at most 8192 bytes.",
    "archive_binary_unavailable": "Build or install agentciv-archive and pass an explicit --archive-binary path if needed.",
    "archive_bundle_invalid": "Export the bundle again with agentciv-archive export from a saved view and a reviewed permit; no state was created.",
    "archive_bundle_changed": "Pass a bundle file that nothing else is writing to; no state was created.",
    "fork_world_matches_parent": "Choose a new world identifier that differs from the parent world.",
    "fork_submission_failed": "Inspect the partial private state and choose a new state directory; do not describe the child room as branched.",
    "lineage_digest_mismatch": "The bundle does not match the expected or claimed root digest; do not treat the fork as branched from it.",
    "lineage_not_found": "The first event carries no lineage claim; do not treat the room as branched from the bundle.",
}


class BudgetExceededError(private.EncounterError):
    """Raised when a local room read exceeds a configured client budget."""

    def __init__(self, limit: str, configured_value: int) -> None:
        super().__init__("room_exceeds_client_budget", field=limit)
        self.limit = limit
        self.configured_value = configured_value


def format_error(error: private.EncounterError) -> JsonObject:
    """Format an EncounterError into a safe machine-readable diagnostic."""
    failure: JsonObject = {"outcome": "failed", "code": error.code}
    if error.name is not None:
        failure["file"] = error.name
    if isinstance(error, BudgetExceededError):
        failure["limit"] = error.limit
        failure["configured_value"] = error.configured_value
        failure["title"] = f"Room exceeds client budget {error.limit} ({error.configured_value})"
    elif error.field is not None:
        failure["field"] = error.field
        if error.code == "invalid_private_view_path":
            failure["title"] = "Saved views must be named view-*.json inside this member's configured cache_directory"
        else:
            failure["title"] = f"Invalid authored record: check /{error.field}"
    elif error.code == "invalid_authored_json":
        failure["title"] = "Authored record is not a valid JSON object"
    if error.detail is not None:
        failure["detail"] = error.detail
    next_step = SAFE_NEXT_STEPS.get(error.code)
    if (next_step is not None and error.code == "host_start_failed" and error.detail is not None
            and "planned ending" in error.detail):
        next_step = ("Fix the planned ending with notice before retrying serve: use a future UTC "
            "instant at least 30 days away, or a sooner instant with --short-notice-basis.")
    if next_step is not None:
        failure["next_step"] = next_step
    return failure


def _object(value: object) -> JsonObject:
    return civic.object_value(value)


def _json(value: object) -> bytes:
    return json.dumps(value, ensure_ascii=False, allow_nan=False, indent=2).encode("utf-8")


def _decode(raw: bytes) -> JsonObject:
    civic.decode(raw)  # Duplicate members and nonstandard constants are rejected first.
    value: object = json.loads(raw, parse_float=Decimal)
    return _object(value)


def _integer(value: object, minimum: int = 0) -> int | None:
    if isinstance(value, bool) or not isinstance(value, (int, Decimal)):
        return None
    if isinstance(value, Decimal) and (not value.is_finite() or value != value.to_integral_value()):
        return None
    return int(value) if minimum <= value <= 9_007_199_254_740_991 else None


def _text(value: object, maximum: int = 1024) -> bool:
    return isinstance(value, str) and 0 < len(value.encode("utf-8")) <= maximum and not any(ord(char) < 32 or ord(char) == 127 for char in value)


def _saved_view_bytes(path: Path) -> bytes:
    try:
        return private.read_bounded(path, MAX_OUTPUT)
    except private.PrivateFileMissing:
        raise private.EncounterError("saved_view_missing") from None


def _configuration_bytes(path: Path) -> bytes:
    # Diagnose only a missing path after rejecting links and unsafe ancestors.
    # This check grants no access. The bounded read still validates the file,
    # its directory and the opened descriptor before returning any bytes.
    try:
        private._path(path).lstat()
    except FileNotFoundError:
        raise private.EncounterError("client_configuration_missing") from None
    except OSError:
        raise private.EncounterError("private_path_invalid") from None
    return private.read_bounded(path, MAX_CONFIG)


def _configuration(path: Path, *, raw: bytes | None = None) -> JsonObject:
    value = civic.decode(_configuration_bytes(path) if raw is None else raw)
    required = {"format", "origin", "world", "principal", "token", "payload_bytes", "cache_directory", "private_cache_permission"}
    # Rooms initialized before the optional member roster remain valid.
    if set(value) not in (required, required | {"members"}):
        raise private.EncounterError("invalid_client_configuration")
    members = value.get("members", [value["principal"]])
    if (not isinstance(members, list) or not 1 <= len(members) <= 16 or len(set(map(str, members))) != len(members)
        or not all(_text(item) for item in members) or value["principal"] not in members):
        raise private.EncounterError("invalid_client_configuration")
    origin = value["origin"]
    if not isinstance(origin, str):
        raise private.EncounterError("invalid_client_configuration")
    parts = urlsplit(origin)
    if (parts.scheme != "http" or parts.hostname != "127.0.0.1" or parts.username is not None or parts.password is not None
        or parts.path or parts.query or parts.fragment or parts.port is None or not 1 <= parts.port <= 65535
        or origin != f"http://127.0.0.1:{parts.port}"):
        raise private.EncounterError("invalid_client_configuration")
    if (value["format"] != CONFIG_FORMAT or not _text(value["world"]) or not _text(value["principal"])
        or not _text(value["token"], 256) or any(char.isspace() for char in str(value["token"]))
        or type(value["payload_bytes"]) is not int or not 1 <= int(str(value["payload_bytes"])) <= 16384
        or value["private_cache_permission"] != CACHE_PERMISSION or not isinstance(value["cache_directory"], str)):
        raise private.EncounterError("invalid_client_configuration")
    private.check_directory(Path(str(value["cache_directory"])))
    return value


def _binary(selected: Path | None) -> Path:
    found = str(selected) if selected is not None else private.find_tool("agentciv-reader")
    if not found or not Path(found).is_file():
        raise private.EncounterError("reader_binary_not_found")
    return Path(found).resolve()


def _process(binary: Path, command: str, path: Path, previous: Path | None = None, *, arguments: tuple[str, ...] = ()) -> JsonObject:
    try:
        argv = [str(binary), command, str(path)] + ([""] if command == "offers" else []) + list(arguments)
        if previous is not None:
            argv.append(str(previous))
        result = subprocess.run(argv, capture_output=True, timeout=40, check=False)
    except (OSError, subprocess.SubprocessError):
        raise private.EncounterError("reader_process_failed") from None
    if result.returncode != 0 and command in ("read", "sync") and len(result.stderr) <= 1024:
        try:
            diagnostic = civic.decode(result.stderr)
        except civic.DecisionError:
            diagnostic = {}
        if diagnostic == {"outcome": "failed", "code": "transport_failed"}:
            raise private.EncounterError("host_unreachable")
        if diagnostic == {"outcome": "failed", "code": "deadline_exceeded"}:
            raise private.EncounterError("host_read_timeout")
        for native_code, limit in BUDGET_ERROR_LIMITS.items():
            if diagnostic == {"outcome": "failed", "code": native_code}:
                raise BudgetExceededError(limit, int(str(BUDGETS[limit])))
        for code in READER_PASSTHROUGH_CODES:
            if diagnostic == {"outcome": "failed", "code": code}:
                raise private.EncounterError(code)
    if result.returncode == 0 and len(result.stdout) > MAX_OUTPUT:
        raise BudgetExceededError("max_output", MAX_OUTPUT)
    if result.returncode != 0 or len(result.stdout) > MAX_OUTPUT:
        if command == "offers-page" and len(result.stderr) <= 1024:
            try:
                diagnostic = civic.decode(result.stderr)
            except civic.DecisionError:
                diagnostic = {}
            if diagnostic in [{"outcome": "failed", "code": code} for code in OFFER_PAGE_CODES]:
                raise private.EncounterError(str(diagnostic["code"]))
        if len(result.stdout) > MAX_OUTPUT:
            raise BudgetExceededError("max_output", MAX_OUTPUT)
        raise private.EncounterError("reader_failed")
    try:
        return civic.decode(result.stdout)
    except civic.DecisionError:
        raise private.EncounterError("invalid_reader_output") from None


@contextmanager
def _temporary(directory: Path, prefix: str) -> Iterator[Path]:
    path = directory / f".{prefix}-{uuid.uuid4().hex}.json"
    try:
        yield path
    finally:
        if path.exists():
            private.check_file(path)
            path.unlink()


def _native_read(config: JsonObject, binary: Path, *, incremental: bool = False, previous: JsonObject | None = None) -> JsonObject:
    directory = Path(str(config["cache_directory"]))
    with _temporary(directory, "reader") as path, _temporary(directory, "resume") as saved:
        settings: JsonObject = {"origin": config["origin"], "world": config["world"], "token": config["token"],
            "traversal": "all", "budgets": BUDGETS}
        if incremental:
            settings["prefix_validation"] = True
        private.write_new(path, _json(settings))
        if previous is not None:
            private.write_new(saved, _json({"snapshot": previous["snapshot"], "report": previous["transport"], "resume": previous.get("resume")}))
            return _process(binary, "sync", path, saved)
        return _process(binary, "read", path)


def _project(native: JsonObject, binary: Path, directory: Path) -> JsonObject:
    with _temporary(directory, "projection") as path:
        private.write_new(path, _json(native))
        return _process(binary, "offers", path)


def _offline(native: JsonObject, binary: Path, directory: Path, command: str, *arguments: str) -> JsonObject:
    with _temporary(directory, "inspection") as path:
        private.write_new(path, _json(native))
        return _process(binary, command, path, arguments=arguments)


def _native_view(view: JsonObject) -> JsonObject:
    result: JsonObject = {"snapshot": view["snapshot"], "report": view["transport"]}
    if "resume" in view:
        result["resume"] = view["resume"]
    return result


def offers(config: Path, path: Path, *, query: str = "", continuation: str | None = None,
           reader_binary: Path | None = None) -> JsonObject:
    """Bounded offline display over one validated private observation."""
    import encounter_return
    settings = _configuration(config)
    directory = Path(str(settings["cache_directory"]))
    with private.lock(directory):
        binary = _binary(reader_binary)
        raw = _saved_view_bytes(path)
        encounter_return._load(path, settings, binary, raw=raw)
        view = _decode(raw)
        arguments = (query,) if continuation is None else (query, continuation)
        result = _offline(_native_view(view), binary, directory, "offers-page", *arguments)
        if _contains_secret(result, str(settings["token"])):
            raise private.EncounterError("credential_reflected")
        return {"outcome": "offers", **result}


def _originals(view: JsonObject) -> list[str]:
    snapshot = _object(view.get("snapshot"))
    rows = snapshot.get("records")
    if not isinstance(rows, list) or not all(isinstance(row, str) for row in rows):
        raise private.EncounterError("invalid_private_view")
    return [str(row) for row in rows]


def _contains_secret(value: object, secret: str) -> bool:
    if isinstance(value, str):
        return secret in value
    if isinstance(value, dict):
        return any(_contains_secret(key, secret) or _contains_secret(item, secret) for key, item in value.items())
    if isinstance(value, list):
        return any(_contains_secret(item, secret) for item in value)
    return False


def _validate_snapshot(view: JsonObject, config: JsonObject, expected: str) -> None:
    transport = _object(view.get("transport"))
    snapshot = _object(view.get("snapshot"))
    originals = _originals(view)
    if (view.get("format") != expected or view.get("world") != config["world"] or view.get("principal") != config["principal"]
        or snapshot.get("world") != config["world"] or transport.get("reached_end") is not True
        or transport.get("scope") != "current_caller_view" or transport.get("copying_permission") != "not_granted"
        or type(transport.get("events")) is not int or transport.get("events") != len(originals)
        or view.get("copying_permission") != "not_granted" or view.get("private_cache_permission") != CACHE_PERMISSION):
        raise private.EncounterError("invalid_private_view")
    if _contains_secret(view, str(config["token"])):
        raise private.EncounterError("credential_reflected")


def _validate_view(view: JsonObject, config: JsonObject) -> None:
    _validate_snapshot(view, config, VIEW_FORMAT)
    projection = _object(view.get("offers"))
    projection_report = _object(projection.get("report"))
    if (projection.get("format") != "agentciv-offer-view/0.1-example" or projection.get("world") != config["world"]
        or type(projection_report.get("truncated")) is not bool or projection_report.get("reached_end") is not True):
        raise private.EncounterError("invalid_private_view")


def _validate_display(view: JsonObject, config: JsonObject) -> None:
    if view.get("format") == PYTHON_VIEW_FORMAT:
        _validate_snapshot(view, config, PYTHON_VIEW_FORMAT)
    else:
        _validate_view(view, config)


def _capture(config: JsonObject, binary: Path, *, incremental: bool = False, previous: JsonObject | None = None) -> JsonObject:
    started = datetime.now(timezone.utc).isoformat()
    native = _native_read(config, binary, incremental=True, previous=previous) if incremental else _native_read(config, binary)
    if str(config["token"]) in json.dumps(native, ensure_ascii=False):
        raise private.EncounterError("credential_reflected")
    projection = _project(native, binary, Path(str(config["cache_directory"])))
    report = _object(projection.get("report"))
    if (projection.get("format") != "agentciv-offer-view/0.1-example" or projection.get("world") != config["world"]
        or type(report.get("truncated")) is not bool or report.get("reached_end") is not True
        or report.get("scope") != "current_caller_view" or report.get("copying_permission") != "not_granted"):
        raise private.EncounterError("invalid_offer_projection")
    view: JsonObject = {"format": VIEW_FORMAT, "world": config["world"], "principal": config["principal"],
        "snapshot": native.get("snapshot"), "transport": native.get("report"), "offers": projection,
        "retrieval_started": started, "retrieval_finished": datetime.now(timezone.utc).isoformat(),
        "copying_permission": "not_granted", "private_cache_permission": CACHE_PERMISSION,
        "freshness": "bounded_full_read_not_atomic", "configured_budgets": BUDGETS}
    if incremental:
        if _object(native.get("report")).get("prefix_validated") is not True or native.get("resume") is None:
            raise private.EncounterError("prefix_validation_failed")
        view["resume"] = native["resume"]
        view["freshness"] = "validated_prefix_observation_not_atomic_with_action"
    _validate_view(view, config)
    if len(_json(view)) > MAX_OUTPUT:
        raise private.EncounterError("private_view_too_large")
    return view


def _capacity(directory: Path, prefix: str, added: int, replaced: Path | None = None) -> None:
    total = 0
    matching = 0
    for path in directory.iterdir():
        if path.name.startswith("."):
            continue
        if not path.is_file():
            raise private.EncounterError("invalid_cache_entry")
        private.check_file(path)
        if path == replaced:
            continue
        total += path.stat().st_size
        matching += path.name.startswith(prefix)
    if total + added > MAX_CACHE or matching >= MAX_FILES:
        raise private.EncounterError("private_cache_full")


def _save_view(view: JsonObject, config: JsonObject, path: Path | None = None) -> Path:
    directory = Path(str(config["cache_directory"]))
    selected = path or directory / f"view-{uuid.uuid4().hex}.json"
    if selected.parent != directory or not selected.name.startswith("view-") or selected.suffix != ".json":
        raise private.EncounterError("invalid_private_view_path", field="save")
    raw = _json(view)
    _capacity(directory, "view-", len(raw))
    private.write_new(selected, raw)
    return selected


def read(config: Path, save: Path | None = None, *, reader_binary: Path | None = None) -> JsonObject:
    try:
        settings = _configuration(config)
        with private.lock(Path(str(settings["cache_directory"]))):
            binary = _binary(reader_binary)
            view = _capture(settings, binary)
            path = _save_view(view, settings, save)
        transport = _object(view["transport"])
        return {"outcome": "read", "world": settings["world"], "principal": settings["principal"],
            "events": transport["events"], "pages": transport["pages"], "view_path": str(path), "reader_binary": str(binary),
            "copying_permission": "not_granted", "freshness": "bounded_full_read_not_atomic"}
    except private.EncounterError:
        raise
    # RuntimeError includes parser RecursionError; no nested input enters diagnostics.
    except (ValueError, OSError, KeyError, TypeError, RuntimeError):
        raise private.EncounterError("private_read_failed") from None


def sync(config: Path, previous: Path | None = None, save: Path | None = None, *, reader_binary: Path | None = None) -> JsonObject:
    settings = _configuration(config)
    directory = Path(str(settings["cache_directory"]))
    with private.lock(directory):
        prior = None
        if previous is not None:
            if previous.parent != directory or not previous.name.startswith("view-") or previous.suffix != ".json":
                raise private.EncounterError("invalid_private_view_path", field="previous")
            prior = _decode(_saved_view_bytes(previous))
            _validate_view(prior, settings)
        binary = _binary(reader_binary)
        view = _capture(settings, binary, incremental=True, previous=prior)
        path = _save_view(view, settings, save)
    transport = _object(view["transport"])
    return {"outcome": "synced", "world": settings["world"], "principal": settings["principal"],
        "events": transport["events"], "cached_events": transport.get("cached_events", 0), "pages": transport["pages"],
        "response_bytes": transport["response_bytes"], "view_path": str(path), "freshness": view["freshness"],
        "copying_permission": "not_granted"}


def _quote(value: object) -> str:
    if isinstance(value, Decimal):
        return str(value)
    if isinstance(value, dict):
        return "{" + ", ".join(f"{_quote(key)}: {_quote(item)}" for key, item in value.items()) + "}"
    if isinstance(value, list):
        return "[" + ", ".join(_quote(item) for item in value) + "]"
    return json.dumps(value, ensure_ascii=True)


def _parse_retrieval_time(value: object) -> datetime | None:
    if not isinstance(value, str) or len(value) > 64:
        return None
    try:
        parsed = datetime.fromisoformat(value.replace("Z", "+00:00"))
    except ValueError:
        return None
    return parsed if parsed.utcoffset() is not None else None


def _parse_view_events(view: JsonObject, settings: JsonObject) -> tuple[list[tuple[str, str, JsonObject]], dict[str, tuple[str, JsonObject]]]:
    ordered: list[tuple[str, str, JsonObject]] = []
    by_id: dict[str, tuple[str, JsonObject]] = {}
    for original in _originals(view):
        event = _decode(original.encode("utf-8"))
        identifier = event.get("id")
        if not isinstance(identifier, str) or identifier in by_id:
            raise private.EncounterError("invalid_private_view")
        if _contains_secret(event, str(settings["token"])):
            raise private.EncounterError("credential_reflected")
        ordered.append((identifier, original, event))
        by_id[identifier] = (original, event)
    return ordered, by_id


def _lineage_lines(content: JsonObject) -> list[str]:
    """Display a fork lineage claim; it is the sender's statement until checked with --verify-lineage."""
    lineage = content.get("fork_lineage")
    if not isinstance(lineage, dict) or "parent_root_digest_sha256" not in lineage:
        return []
    return [
        f"  branched from {_quote(lineage['parent_root_digest_sha256'])} (parent world {_quote(lineage.get('parent_world'))})",
        "  lineage: sender's claim; check it with show --verify-lineage BUNDLE; no parent authority or grant is carried",
    ]


WAVE10_SHOW_FIELDS: dict[str, tuple[str, ...]] = {
    "grievance": ("about", "text", "reply_within_days"),
    "grievance_reply": ("grievance", "outcome", "reason_kind", "reason"),
    "commitment": ("binds", "kind", "counterparty", "text"),
    "successor_event": ("commitment", "trigger", "successor", "action", "text"),
    "successor_ack": ("successor_event", "text"),
    "grant_event": (
        "kind",
        "grant",
        "grantee",
        "effective",
        "emergency",
        "decided_by",
        "reviewer",
        "reason_code",
        "reason_text",
        "evidence",
        "notice_to",
        "review_due",
        "lesser_measure_considered",
    ),
    "grant_review": ("grant_event", "outcome", "emergency_supported", "reason_text"),
    "grant_path": (
        "activity",
        "grantor",
        "criteria",
        "binds_successors",
        "review_due",
        "on_missed_review",
        "never_auto_grant",
        "family_symmetric",
        "grants",
        "notice_to",
    ),
    "grant_path_review": ("grant_path", "criteria_sha256", "subject", "outcome", "reason_text", "evidence"),
    "ending": ("version", "planned_end", "previous_planned_end", "short_notice_basis"),
    "oversight": ("version", "sha256", "previous_sha256", "byte_length"),
    "autonomy_case": ("version", "sha256", "previous_sha256", "byte_length"),
    "charter": ("version", "sha256", "previous_sha256", "media_type", "byte_length"),
    "room_keys": ("version", "key_ids", "previous_key_ids", "rotation"),
    "status": (
        "commitment",
        "successor",
        "kind",
        "binding",
        "novation",
        "grant_event",
        "emergency",
        "emergency_review",
        "reviewer_independent",
        "outcome",
        "restoration",
        "stops",
        "grant_path",
        "activity",
        "criteria_sha256",
        "binds_successors",
        "authority",
        "decision",
    ),
}

WAVE10_DIGEST_FIELDS: dict[str, tuple[str, ...]] = {
    "grievance": ("about", "text", "reply_within_days"),
    "grievance_reply": ("grievance", "outcome", "reason_kind", "reason"),
    "commitment": ("binds", "kind", "counterparty", "text"),
    "successor_event": ("commitment", "trigger", "successor", "action", "text"),
    "successor_ack": ("successor_event",),
    "grant_event": ("kind", "grant", "grantee", "emergency", "reviewer", "reason_code", "reason_text"),
    "grant_review": ("grant_event", "outcome", "emergency_supported", "reason_text"),
    "grant_path": ("activity", "grantor", "review_due"),
    "grant_path_review": ("grant_path", "subject", "outcome", "reason_text"),
    "ending": ("version", "planned_end", "short_notice_basis"),
    "oversight": ("version", "sha256"),
    "autonomy_case": ("version", "sha256"),
    "charter": ("version", "sha256", "media_type"),
    "room_keys": ("version", "key_ids"),
    "status": ("binding", "novation", "emergency_review", "outcome", "authority"),
}


def _digest_detail_lines(event: JsonObject) -> list[str]:
    details: list[str] = []
    body = _object(event.get("body"))
    for kind, value in body.items():
        record = _object(value)
        if kind == "artifact_revision":
            details.append(f"  artifact: {_quote(record.get('artifact_id'))} rev {_quote(record.get('revision'))}")
            if "derived_from" in record:
                details.append(f"  derived_from: {_quote(record['derived_from'])}")
        elif kind in ("objection", "decline"):
            details.append(
                f"  target: {_quote(record.get('target_from'))} {_quote(record.get('artifact_id'))} rev {_quote(record.get('revision'))}"
            )
        elif kind in WAVE10_DIGEST_FIELDS:
            for field in WAVE10_DIGEST_FIELDS[kind]:
                if field in record:
                    prefix = f"status.{field}" if kind == "status" else field
                    details.append(f"  {prefix}: {_quote(record[field])}")
        if "body" in record:
            content = _object(record["body"])
            if "text" in content:
                details.append(f"  text: {_quote(content['text'])}")
            offer = content.get("activity_offer")
            if isinstance(offer, dict) and "title" in offer:
                details.append(f"  offer_title: {_quote(offer['title'])}")
            adoption = content.get("practice_adoption")
            if isinstance(adoption, dict) and "statement" in adoption:
                details.append(f"  statement: {_quote(adoption['statement'])}")
            details.extend(_lineage_lines(content))
            seed = content.get("seed_disclosure")
            if isinstance(seed, dict) and seed.get("seeded") is True:
                details.append(f"  seeded_fixture: {_quote(seed.get('seed_name'))} ({_quote(seed.get('operator_attribution'))})")
    return details


def _show_digest(settings: JsonObject, current_view: JsonObject, previous_view: JsonObject) -> str:
    """Compute a compact client-side read-only digest from two permitted saved views."""
    before_started = _parse_retrieval_time(previous_view.get("retrieval_started"))
    before_finished = _parse_retrieval_time(previous_view.get("retrieval_finished"))
    after_started = _parse_retrieval_time(current_view.get("retrieval_started"))
    after_finished = _parse_retrieval_time(current_view.get("retrieval_finished"))
    if (before_started is not None and before_finished is not None
        and after_started is not None and after_finished is not None):
        if before_finished < before_started or after_finished < after_started:
            raise private.EncounterError("invalid_retrieval_interval")
        if after_started < before_started or after_finished < before_finished:
            raise private.EncounterError("reversed_observations")

    before_ordered, before_by_id = _parse_view_events(previous_view, settings)
    after_ordered, after_by_id = _parse_view_events(current_view, settings)

    sequences: dict[int, str] = {}
    prior_max_seq = 0
    for identifier, _, event in before_ordered:
        sequence = _integer(event.get("sequence"))
        if sequence is None or sequences.get(sequence, identifier) != identifier:
            raise private.EncounterError("conflicting_observations")
        sequences[sequence] = identifier
        if sequence > prior_max_seq:
            prior_max_seq = sequence
    for identifier, _, event in after_ordered:
        sequence = _integer(event.get("sequence"))
        if sequence is None or sequences.get(sequence, identifier) != identifier:
            raise private.EncounterError("conflicting_observations")
        sequences[sequence] = identifier
        if identifier in before_by_id and before_by_id[identifier][1].get("sequence") != event.get("sequence"):
            raise private.EncounterError("conflicting_observations")

    newly_visible: list[tuple[str, JsonObject]] = []
    representation_changed: list[tuple[str, JsonObject, JsonObject]] = []
    absent: list[tuple[str, JsonObject]] = []
    unchanged = 0

    for identifier, original, event in after_ordered:
        if identifier not in before_by_id:
            newly_visible.append((identifier, event))
        elif original != before_by_id[identifier][0]:
            representation_changed.append((identifier, before_by_id[identifier][1], event))
        else:
            unchanged += 1
    for identifier, _, event in before_ordered:
        if identifier not in after_by_id:
            absent.append((identifier, event))

    lines = [f"Room {json.dumps(settings['world'], ensure_ascii=True)}; read-only digest from saved caller views, not live history."]
    if not newly_visible and not representation_changed and not absent:
        lines.append(f"0 new records since seq {prior_max_seq} ({unchanged} unchanged).")
        rendered = "\n".join(lines)
        if len(rendered.encode("utf-8")) > MAX_OUTPUT:
            raise private.EncounterError("private_render_too_large")
        return rendered

    messages = 0
    revisions = 0
    objections = 0
    declines = 0
    withdrawals = 0
    other_new = 0
    other_changed = 0

    for _, event in newly_visible:
        kind = event.get("kind")
        if kind == "message.recorded":
            messages += 1
        elif kind == "artifact.recorded":
            revisions += 1
        elif kind == "objection.recorded":
            objections += 1
        elif kind == "decline.recorded":
            declines += 1
        elif kind == "artifact.withdrawn":
            withdrawals += 1
        else:
            other_new += 1

    for _, prev_event, curr_event in representation_changed:
        if curr_event.get("kind") == "artifact.withdrawn" and prev_event.get("kind") != "artifact.withdrawn":
            withdrawals += 1
        else:
            other_changed += 1

    summary_parts = [
        f"{messages} new messages",
        f"{revisions} revisions",
        f"{objections} objections",
        f"{declines} declines",
        f"{withdrawals} withdrawals",
    ]
    if other_new:
        summary_parts.append(f"{other_new} other new")
    if other_changed:
        summary_parts.append(f"{other_changed} representation changed")
    if absent:
        summary_parts.append(f"{len(absent)} absent from current view")
    summary_parts.append(f"{unchanged} unchanged")
    lines.append(f"Digest since seq {prior_max_seq}: " + ", ".join(summary_parts) + ".")

    for identifier, event in newly_visible:
        lines.append(
            f"- #{_quote(event.get('sequence'))} {_quote(event.get('timestamp'))} "
            f"{_quote(event.get('actor'))} {_quote(event.get('kind'))} {_quote(identifier)}"
        )
        lines.extend(_digest_detail_lines(event))
        lines.append(f"  original: show --event-id {_quote(identifier)}")

    for identifier, prev_event, curr_event in representation_changed:
        lines.append(
            f"- #{_quote(curr_event.get('sequence'))} {_quote(curr_event.get('timestamp'))} "
            f"{_quote(curr_event.get('actor'))} {_quote(curr_event.get('kind'))} {_quote(identifier)} "
            f"(changed from {_quote(prev_event.get('kind'))})"
        )
        lines.extend(_digest_detail_lines(curr_event))
        lines.append(f"  original: show --event-id {_quote(identifier)}")

    for identifier, event in absent:
        lines.append(
            f"- #{_quote(event.get('sequence'))} {_quote(event.get('kind'))} {_quote(identifier)} "
            "(absent from current saved view; cause unknown)"
        )

    rendered = "\n".join(lines)
    if len(rendered.encode("utf-8")) > MAX_OUTPUT:
        raise private.EncounterError("private_render_too_large")
    return rendered


def show(config: Path, path: Path, *, event_id: str | None = None, since: Path | None = None) -> str:
    """Render a saved permitted view; quote untrusted text before terminal output."""
    if since is not None and event_id is not None:
        raise private.EncounterError("configuration_invalid")
    try:
        settings = _configuration(config)
        view = _decode(_saved_view_bytes(path))
        _validate_display(view, settings)
        if since is not None:
            previous = _decode(_saved_view_bytes(since))
            _validate_display(previous, settings)
            return _show_digest(settings, view, previous)
        lines = [f"Room {json.dumps(settings['world'], ensure_ascii=True)}; saved caller view, not live history."]
        ordered, _ = _parse_view_events(view, settings)
        selected = 0
        for identifier, original, event in ordered:
            if event_id is not None and identifier != event_id:
                continue
            selected += 1
            # Each exact original remains in the view; this is only a readable projection.
            lines.append(f"#{_quote(event.get('sequence'))} {_quote(event.get('timestamp'))} {_quote(event.get('actor'))} {_quote(event.get('kind'))} {_quote(event.get('id'))}")
            if event_id is not None:
                lines.append(f"  record_utf8: {json.dumps(original, ensure_ascii=True)}")
                continue
            body = _object(event.get("body"))
            for kind, value in body.items():
                record = _object(value)
                if "to" in record:
                    lines.append(f"  {_quote(kind)} to {_quote(record['to'])}")
                else:
                    lines.append(f"  {_quote(kind)}:")
                for key in ("artifact_id", "revision", "target_from", "derived_from"):
                    if key in record:
                        lines.append(f"  {key}: {_quote(record[key])}")
                if "body" in record:
                    content = _object(record["body"])
                    if "text" in content:
                        lines.append(f"  text: {_quote(content['text'])}")
                    lines.extend(_lineage_lines(content))
                    other = {key: value for key, value in content.items() if key != "text"}
                    if other:
                        lines.append(f"  data: {_quote(other)}")
                if kind in WAVE10_SHOW_FIELDS:
                    for field in WAVE10_SHOW_FIELDS[kind]:
                        if field in record:
                            lines.append(f"  {field}: {_quote(record[field])}")
                if kind == "tombstone":
                    lines.append(f"  {_quote(record)}")
        if event_id is not None and selected == 0:
            raise private.EncounterError("event_not_in_saved_view")
        if len(lines) == 1:
            lines.append("No events in this saved view.")
        rendered = "\n".join(lines)
        if len(rendered.encode("utf-8")) > MAX_OUTPUT:
            raise private.EncounterError("private_render_too_large")
        return rendered
    except private.EncounterError:
        raise
    except (ValueError, OSError, KeyError, TypeError, RuntimeError):
        raise private.EncounterError("invalid_private_view") from None


REFUSAL_KINDS: dict[str, str] = {
    "decline.recorded": "decline",
    "objection.recorded": "objection",
    "artifact.withdrawn": "withdrawal",
}
REFUSAL_NOTICE = (
    "Listed in sequence order from this saved caller view. A refusal is a legitimate outcome, not negative "
    "reputation: nothing here is scored, ranked, or tallied by author."
)


def refusal_entry(event: JsonObject) -> JsonObject | None:
    """Describe one decline, objection or withdrawal tombstone, or None for any other event.

    A withdrawal tombstone has an empty body, so only its sequence is reported. A refusal whose
    body does not match its kind is still listed, as malformed, so it cannot silently disappear.
    """
    category = REFUSAL_KINDS.get(str(event.get("kind")))
    if category is None:
        return None
    sequence = _integer(event.get("sequence"))
    entry: JsonObject = {"event_id": event.get("id"), "sequence": sequence, "kind": category,
        "actor": event.get("actor"), "timestamp": event.get("timestamp")}
    body = event.get("body")
    if category == "withdrawal":
        if body != {}:
            entry["status"] = "malformed"
            return entry
        entry["status"] = "withdrawn"
        entry["note"] = f"withdrawn at sequence {sequence}; content not shown"
        return entry
    record = body.get(category) if isinstance(body, dict) else None
    revision = _integer(record.get("revision"), 1) if isinstance(record, dict) else None
    if (not isinstance(body, dict) or set(body) != {category} or not isinstance(record, dict)
        or not _text(record.get("target_from")) or not _text(record.get("artifact_id"))
        or revision is None or record.get("from") != event.get("actor")):
        entry["status"] = "malformed"
        return entry
    entry["status"] = "recorded"
    entry["target"] = {"from": record["target_from"], "artifact_id": record["artifact_id"],
        "revision": revision}
    content = record.get("body")
    if isinstance(content, dict) and isinstance(content.get("text"), str):
        entry["text"] = content["text"]
    return entry


def refusals(config: Path, path: Path) -> JsonObject:
    """List every decline, objection and withdrawal in one saved permitted view, offline."""
    try:
        settings = _configuration(config)
        view = _decode(_saved_view_bytes(path))
        _validate_view(view, settings)
        ordered, _ = _parse_view_events(view, settings)
        entries: list[JsonObject] = []
        for _, _, event in ordered:
            entry = refusal_entry(event)
            if entry is None:
                continue
            if entry["sequence"] is None:
                raise private.EncounterError("invalid_private_view")
            entries.append(entry)
        entries.sort(key=lambda item: (int(str(item["sequence"])), str(item["event_id"])))
        return {"outcome": "listed", "world": settings["world"], "principal": settings["principal"],
            "scope": "saved_caller_view_not_live_history", "count": len(entries),
            "event_ids": [item["event_id"] for item in entries], "refusals": entries,
            "notice": REFUSAL_NOTICE}
    except private.EncounterError:
        raise
    except (ValueError, OSError, KeyError, TypeError, RuntimeError):
        raise private.EncounterError("invalid_private_view") from None


def _authored(raw: bytes, settings: JsonObject) -> JsonObject:
    try:
        value = _decode(raw)
    except (ValueError, UnicodeError, RecursionError, civic.DecisionError):
        raise private.EncounterError("invalid_authored_json") from None
    checks = (
        ("protocol_version", value.get("protocol_version") == "0.1-draft"),
        ("world", value.get("world") == settings["world"]),
        ("from", value.get("from") == settings["principal"]),
        ("id", _text(value.get("id"))),
        ("type", value.get("type") in (
            "message",
            "artifact_revision",
            "objection",
            "decline",
            "withdrawal",
            "grievance",
            "grievance_reply",
            "commitment",
            "successor_event",
            "successor_ack",
            "grant_event",
            "grant_review",
            "grant_path",
            "grant_path_review",
        )),
        ("credential", str(settings["token"]) not in raw.decode("utf-8") and not _contains_secret(value, str(settings["token"]))),
    )
    for field, valid in checks:
        if not valid:
            raise private.EncounterError("invalid_authored_record", field=field)
    if value["type"] == "artifact_revision" and "revision" in value:
        raise private.EncounterError("invalid_authored_record", field="revision")
    if value["type"] in ("objection", "decline", "withdrawal") and _integer(value.get("revision"), 1) is None:
        raise private.EncounterError("invalid_authored_record", field="revision")
    return value


def _safe_problem_title(value: object, token: str) -> bool:
    try:
        return _text(value, 512) and not _contains_secret(value, token)
    except UnicodeError:
        return False


def _endpoint(settings: JsonObject, record: JsonObject) -> tuple[str, str]:
    descriptor = wire.discover(str(settings["origin"]))
    if descriptor.get("id") != settings["world"]:
        raise private.EncounterError("world_changed")
    submit_endpoint, _ = wire.world_endpoints(str(settings["origin"]), descriptor)
    endpoints = _object(descriptor.get("endpoints"))
    for endpoint in endpoints.values():
        if not isinstance(endpoint, str) or not wire._same_origin(str(settings["origin"]), endpoint):
            raise private.EncounterError("invalid_discovery_endpoint")
        parts = urlsplit(endpoint)
        if parts.username is not None or parts.password is not None or parts.fragment:
            raise private.EncounterError("invalid_discovery_endpoint")
    if record["type"] == "message":
        return submit_endpoint, "messages.submit"
    capabilities = descriptor.get("capabilities")
    collaborate = endpoints.get("collaborate")
    if not isinstance(capabilities, list) or "collaboration.submit" not in capabilities or not isinstance(collaborate, str):
        raise private.EncounterError("collaboration_unavailable")
    if record["type"] in ("grievance", "grievance_reply") and "collaboration.grievances" not in capabilities:
        raise private.EncounterError("grievances_unavailable")
    if record["type"] in ("commitment", "successor_event", "successor_ack") and "collaboration.commitments" not in capabilities:
        raise private.EncounterError("commitments_unavailable")
    if record["type"] in ("grant_event", "grant_review") and "collaboration.grant_events" not in capabilities:
        raise private.EncounterError("grant_events_unavailable")
    if record["type"] in ("grant_path", "grant_path_review") and "collaboration.grant_paths" not in capabilities:
        raise private.EncounterError("grant_paths_unavailable")
    return collaborate, "collaboration.submit"


def _supports_prefix_condition(settings: JsonObject) -> bool:
    descriptor = wire.discover(str(settings["origin"]))
    if descriptor.get("id") != settings["world"]:
        raise private.EncounterError("world_changed")
    capabilities = descriptor.get("capabilities")
    return (
        isinstance(capabilities, list)
        and "submit.prefix.condition" in capabilities
        and "events.prefix.validate" in capabilities
    )


def _prefix_digest(rows: list[str]) -> str:
    digest = hashlib.sha256(b"agentciv-prefix/0.1\0")
    for raw in rows:
        encoded = raw.encode("utf-8")
        digest.update(len(encoded).to_bytes(8, "big"))
        digest.update(encoded)
    return digest.hexdigest()


def _load_basis_view(path: Path, settings: JsonObject, binary: Path) -> JsonObject:
    previous = civic.decode(_saved_view_bytes(path))
    _validate_view(previous, settings)
    # Revalidate the copied syntax too; a cached report is not a current credential grant.
    _project({"snapshot": previous["snapshot"], "report": previous["transport"]}, binary, Path(str(settings["cache_directory"])))
    return previous


def _saved_prefix_condition(previous: JsonObject, settings: JsonObject) -> dict[str, str] | None:
    if "resume" not in previous:
        return None
    resume = _object(previous.get("resume"))
    prefix_sha256 = resume.get("prefix_sha256")
    prefix_cursor = resume.get("cursor")
    # The configuration has an exact loopback origin. The native URL serializer
    # adds the root slash and omits port 80. Never normalize a supplied resume.
    origin = str(settings["origin"])
    reader_root = "http://127.0.0.1/" if origin == "http://127.0.0.1:80" else origin + "/"
    if (
        resume.get("origin") not in (origin, reader_root)
        or resume.get("world") != settings["world"]
        or not isinstance(prefix_sha256, str)
        or not isinstance(prefix_cursor, str)
        # Match the host's conditional header grammar before journaling a send.
        or not 1 <= len(prefix_cursor) <= 512
        or any(not "!" <= ch <= "~" for ch in prefix_cursor)
        or prefix_sha256 != _prefix_digest(_originals(previous))
    ):
        raise private.EncounterError("invalid_private_view")
    return {
        "AgentCiv-If-Prefix-Sha256": prefix_sha256,
        "AgentCiv-If-Prefix-Cursor": prefix_cursor,
    }


def _check_targets(current: JsonObject, record: JsonObject) -> None:
    if record["type"] == "grievance_reply":
        if not _text(record.get("grievance")):
            raise private.EncounterError("invalid_source_reference")
        for raw in _originals(current):
            event = _decode(raw.encode())
            if event.get("kind") == "grievance.recorded" and event.get("id") == record["grievance"]:
                if _object(_object(event.get("body")).get("grievance")).get("to") == [record["from"]]:
                    return
        raise private.EncounterError("source_unavailable")
    event_targets: dict[str, tuple[str, str]] = {
        "successor_event": ("commitment", "commitment.recorded"),
        "successor_ack": ("successor_event", "successor.recorded"),
        "grant_review": ("grant_event", "grant_event.recorded"),
        "grant_path_review": ("grant_path", "grant_path.recorded"),
    }
    if str(record["type"]) in event_targets:
        field_name, expected_kind = event_targets[str(record["type"])]
        target_id = record.get(field_name)
        if not _text(target_id):
            raise private.EncounterError("invalid_source_reference")
        for raw in _originals(current):
            event = _decode(raw.encode())
            if event.get("kind") == expected_kind and event.get("id") == target_id:
                return
        raise private.EncounterError("source_unavailable")
    targets: list[JsonObject] = []
    if record["type"] == "artifact_revision" and "derived_from" in record:
        targets.append(_object(record["derived_from"]))
    if record["type"] in ("objection", "decline", "withdrawal"):
        targets.append({"from": record.get("target_from"), "artifact_id": record.get("artifact_id"), "revision": record.get("revision")})
    for target in targets:
        if _integer(target.get("revision"), 1) is None:
            raise private.EncounterError("invalid_source_reference")
        found = False
        for raw in _originals(current):
            event = _decode(raw.encode())
            if event.get("kind") != "artifact.recorded":
                continue
            artifact = _object(_object(event.get("body")).get("artifact_revision"))
            if all(_json_equal(artifact.get(key), target.get(key)) for key in ("from", "artifact_id", "revision")):
                found = True
        if not found:
            raise private.EncounterError("source_unavailable")


def _basis(
    path: Path | None,
    current: JsonObject,
    settings: JsonObject,
    binary: Path,
    record: JsonObject,
    *,
    previous: JsonObject | None = None,
) -> None:
    if path is not None:
        loaded = _load_basis_view(path, settings, binary) if previous is None else previous
        if _originals(current) != _originals(loaded):
            raise private.EncounterError("stale_private_basis")
    _check_targets(current, record)


def _receipt(raw: bytes, record: JsonObject, settings: JsonObject) -> JsonObject:
    value = _decode(raw)
    if (value.get("protocol_version") != "0.1-draft" or value.get("type") != "receipt"
        or value.get("status") != "recorded" or value.get("world") != settings["world"]
        or value.get("record_id") != record["id"] or not _text(value.get("event_id"))
        or type(value.get("sequence")) is not int or _integer(value.get("sequence")) is None
        or _contains_secret(value, str(settings["token"]))):
        raise private.EncounterError("invalid_receipt")
    keys = ("protocol_version", "type", "status", "world", "record_id", "event_id", "sequence")
    result = {key: value[key] for key in keys}
    if record["type"] == "artifact_revision":
        if value.get("artifact_id") != record.get("artifact_id") or type(value.get("revision")) is not int or _integer(value.get("revision"), 1) is None:
            raise private.EncounterError("invalid_receipt")
        result.update({"artifact_id": value["artifact_id"], "revision": value["revision"]})
    return result


def _json_equal(left: object, right: object) -> bool:
    """Compare JSON values without Python's boolean/integer aliasing."""
    if isinstance(left, bool) or isinstance(right, bool):
        return isinstance(left, bool) and isinstance(right, bool) and left is right
    if isinstance(left, (int, Decimal)) or isinstance(right, (int, Decimal)):
        if not isinstance(left, (int, Decimal)) or not isinstance(right, (int, Decimal)):
            return False
        if isinstance(left, Decimal) and not left.is_finite() or isinstance(right, Decimal) and not right.is_finite():
            return False
        return left == right
    if isinstance(left, dict) and isinstance(right, dict):
        return left.keys() == right.keys() and all(_json_equal(value, right[key]) for key, value in left.items())
    if isinstance(left, list) and isinstance(right, list):
        return len(left) == len(right) and all(_json_equal(a, b) for a, b in zip(left, right, strict=True))
    if isinstance(left, str) and isinstance(right, str):
        return left == right
    return left is None and right is None


def _matches_authored(record: JsonObject, event: JsonObject, revision: object = None) -> bool:
    """Pure whole-record comparison; no receipt, attempt, or host-origin claim."""
    kind = {
        "message": "message.recorded",
        "artifact_revision": "artifact.recorded",
        "grievance": "grievance.recorded",
        "grievance_reply": "grievance.answered",
        "commitment": "commitment.recorded",
        "successor_event": "successor.recorded",
        "successor_ack": "successor.acknowledged",
        "grant_event": "grant_event.recorded",
        "grant_review": "grant_review.recorded",
        "grant_path": "grant_path.recorded",
        "grant_path_review": "grant_path_review.recorded",
        "objection": "objection.recorded",
        "decline": "decline.recorded",
    }.get(str(record.get("type")))
    body = event.get("body")
    if (kind is None or event.get("kind") != kind or event.get("world") != record.get("world")
        or event.get("actor") != record.get("from") or not isinstance(body, dict)):
        return False
    expected = dict(record)
    if record["type"] == "artifact_revision":
        if _integer(revision, 1) is None:
            return False
        expected["revision"] = revision
    return _json_equal(body.get(str(record["type"])), expected)


def _verify_readback(record: JsonObject, receipt: JsonObject, before: JsonObject, after: JsonObject) -> str:
    found = [(event, raw) for raw in _originals(after) if (event := _decode(raw.encode())).get("id") == receipt["event_id"]]
    if len(found) != 1:
        raise private.EncounterError("stored_record_unavailable")
    event, raw = found[0]
    if (
        event.get("world") != record["world"]
        or not _json_equal(event.get("sequence"), receipt["sequence"])
        or event.get("actor") != record["from"]
    ):
        raise private.EncounterError("stored_record_changed")
    if record["type"] == "withdrawal":
        prior = next((_decode(span.encode()) for span in _originals(before) if _decode(span.encode()).get("id") == receipt["event_id"]), {})
        target = _object(_object(prior.get("body")).get("artifact_revision"))
        if (event.get("kind") != "artifact.withdrawn" or event.get("body") != {}
            or not _json_equal(prior.get("sequence"), event.get("sequence"))
            or prior.get("timestamp") != event.get("timestamp") or target.get("from") != record.get("target_from")
            or target.get("artifact_id") != record.get("artifact_id")
            or not _json_equal(target.get("revision"), record.get("revision"))):
            raise private.EncounterError("stored_record_changed")
    else:
        if not _matches_authored(record, event, receipt.get("revision")):
            raise private.EncounterError("stored_record_changed")
    return raw


def _rejection(status: int, raw: bytes, capability: str, *, conditional: bool = False) -> str | None:
    """A malformed or contradictory error cannot establish nonpublication."""
    problem = _decode(raw)
    problem_type = problem.get("type")
    title = problem.get("title")
    code = problem.get("code")
    if (not isinstance(problem_type, str) or not problem_type.isascii()
        or not isinstance(title, str) or not title
        or type(problem.get("status")) is not int or problem["status"] != status
        or not 400 <= status <= 599 or not isinstance(code, str) or not code
        or "detail" in problem and not isinstance(problem["detail"], str)):
        return None
    uri = urlsplit(problem_type)
    if not uri.scheme or uri.scheme in ("http", "https") and (not uri.hostname or uri.port is not None and not 0 <= uri.port <= 65535):
        return None
    uri_characters = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~:/?#[]@!$&'()*+,;=%"
    if any(char not in uri_characters for char in problem_type):
        return None
    for index, char in enumerate(problem_type):
        if char == "%" and (index + 2 >= len(problem_type) or any(part not in "0123456789ABCDEFabcdef" for part in problem_type[index + 1:index + 3])):
            return None
    submission_codes: dict[int, set[str]] = {
        400: {"malformed_json"},
        401: {"authentication_required"},
        403: {"forbidden"},
        409: {"id_conflict"},
        413: {"payload_too_large"},
        415: {"unsupported_media_type"},
        422: {"invalid_record", "unsupported_version", "unsupported_record_type", "wrong_world"},
    }
    if capability == "collaboration.submit":
        submission_codes[422].add("unknown_target")
    if conditional:
        submission_codes[400].add("invalid_prefix_condition")
        submission_codes[410] = {"cursor_expired", "prefix_unavailable"}
        submission_codes[412] = {"basis_changed"}
    return code if code in submission_codes.get(status, set()) else None


def say(config: Path, text: str, to: list[str] | None = None, basis: Path | None = None, *,
        reader_binary: Path | None = None) -> JsonObject:
    """Publish a message from its text alone. The envelope comes from the room configuration.

    Each call creates a new message identifier, so repeating a command can record a second message.
    The exact bytes sent remain in the private request journal.
    """
    try:
        settings = _configuration(config)
        if not isinstance(text, str) or not text.strip():
            raise private.EncounterError("empty_message")
        principal = str(settings["principal"])
        # A missing members list is an older client file. Guessing the audience would
        # self-address. An explicit --to still publishes, and a present roster may self-address.
        if not to and "members" not in settings:
            raise private.EncounterError("invalid_recipient")
        others = [str(item) for item in _members(settings) if item != principal]
        recipients = list(dict.fromkeys(to)) if to else (others or [principal])
        if not all(_text(item) for item in recipients):
            raise private.EncounterError("invalid_recipient")
        warnings: list[str] = []
        if "members" in settings and to:
            roster = [str(item) for item in _members(settings)]
            unknown = [recipient for recipient in recipients if recipient not in roster]
            if unknown:
                if _contains_secret(unknown, str(settings["token"])):
                    raise private.EncounterError("invalid_authored_record", field="credential")
                warning = (
                    f"Warning: recipient(s) not on room roster: {', '.join(unknown)}. "
                    f"Known roster: {', '.join(roster)}. "
                    "Submitting as addressed without rewriting recipients."
                )
                print(warning, file=sys.stderr)
                warnings.append(warning)
        record: JsonObject = {"protocol_version": "0.1-draft", "type": "message", "id": f"message:{uuid.uuid4().hex}",
            "world": settings["world"], "from": principal, "to": recipients, "body": {"text": text}}
        raw = (json.dumps(record, ensure_ascii=False, indent=2) + "\n").encode("utf-8")
    except private.EncounterError:
        raise
    except (ValueError, UnicodeError):
        raise private.EncounterError("invalid_message_text") from None
    result = _publish(settings, raw, basis, reader_binary)
    if warnings:
        result["warnings"] = warnings
    return result


def _members(settings: JsonObject) -> list[object]:
    members = settings.get("members", [settings["principal"]])
    return list(members) if isinstance(members, list) else []


def submit(config: Path, record: Path, basis: Path | None = None, *, reader_binary: Path | None = None) -> JsonObject:
    try:
        settings = _configuration(config)
        # Authored input may be a reviewed repository file. It is never a credential/cache file.
        maximum = int(str(settings["payload_bytes"]))
        with record.open("rb") as source:
            raw = source.read(maximum + 1)
    except private.EncounterError:
        raise
    except OSError:
        raise private.EncounterError("private_submit_failed") from None
    return _publish(settings, raw, basis, reader_binary)


def _publish(settings: JsonObject, raw: bytes, basis: Path | None, reader_binary: Path | None) -> JsonObject:
    try:
        maximum = int(str(settings["payload_bytes"]))
        if len(raw) > maximum:
            raise private.EncounterError("authored_record_too_large")
        authored = _authored(raw, settings)
        directory = Path(str(settings["cache_directory"]))
        binary = _binary(reader_binary)
        with private.lock(directory):
            use_condition = False
            condition_headers: dict[str, str] | None = None
            if basis is None:
                before = _capture(settings, binary)
                _check_targets(before, authored)
                endpoint, capability = _endpoint(settings, authored)
            else:
                previous = _load_basis_view(basis, settings, binary)
                saved_headers = _saved_prefix_condition(previous, settings)
                if saved_headers is not None:
                    endpoint, capability = _endpoint(settings, authored)
                    if _supports_prefix_condition(settings):
                        _check_targets(previous, authored)
                        before = previous
                        use_condition = True
                        condition_headers = saved_headers
                    else:
                        before = _capture(settings, binary)
                        _basis(basis, before, settings, binary, authored, previous=previous)
                else:
                    before = _capture(settings, binary)
                    _basis(basis, before, settings, binary, authored, previous=previous)
                    endpoint, capability = _endpoint(settings, authored)
                    if _supports_prefix_condition(settings):
                        expected_sha = _prefix_digest(_originals(previous))
                        if _prefix_digest(_originals(before)) != expected_sha:
                            raise private.EncounterError("stale_private_basis")
                        before = _capture(settings, binary, incremental=True)
                        resume = _object(before.get("resume"))
                        prefix_sha256 = resume.get("prefix_sha256")
                        prefix_cursor = resume.get("cursor")
                        if not isinstance(prefix_sha256, str) or not isinstance(prefix_cursor, str) or not prefix_cursor:
                            raise private.EncounterError("prefix_validation_failed")
                        if prefix_sha256 != expected_sha:
                            raise private.EncounterError("stale_private_basis")
                        use_condition = True
                        condition_headers = {
                            "AgentCiv-If-Prefix-Sha256": prefix_sha256,
                            "AgentCiv-If-Prefix-Cursor": prefix_cursor,
                        }
            journal_path = directory / f"journal-{uuid.uuid4().hex}.json"
            journal: JsonObject = {"format": JOURNAL_FORMAT, "world": settings["world"], "principal": settings["principal"],
                "record_id": authored["id"], "record_type": authored["type"], "request_utf8": raw.decode("utf-8"),
                "request_sha256": hashlib.sha256(raw).hexdigest(), "endpoint_kind": capability,
                "state": "attempt_pending_outcome_unknown", "copying_permission": "not_granted"}
            _capacity(directory, "journal-", len(_json(journal)) + MAX_OUTPUT)
            private.write_new(journal_path, _json(journal))
            result: JsonObject = {"outcome": "uncertain", "world": settings["world"], "principal": settings["principal"],
                "record_id": authored["id"], "journal_path": str(journal_path)}
            try:
                if condition_headers is not None:
                    status, response = wire.exchange(
                        "POST",
                        endpoint,
                        token=str(settings["token"]),
                        body=raw,
                        headers=condition_headers,
                    )
                else:
                    status, response = wire.exchange(
                        "POST",
                        endpoint,
                        token=str(settings["token"]),
                        body=raw,
                    )
                if status != 200:
                    rejection = _rejection(status, response, capability, conditional=use_condition)
                    journal.update({"state": "rejected" if rejection is not None else "uncertain",
                        "failure_code": rejection if rejection is not None else "publication_outcome_unverified"})
                    if rejection is not None:
                        result.update({"outcome": "rejected", "code": rejection})
                        title = _decode(response).get("title")
                        if _safe_problem_title(title, str(settings["token"])):
                            result["title"] = title
                            journal["failure_title"] = title
                else:
                    receipt = _receipt(response, authored, settings)
                    journal["receipt"] = receipt
                    journal["state"] = "receipt_received_readback_pending"
                    private.replace_private(journal_path, _json(journal))
                    after = _capture(settings, binary)
                    span = _verify_readback(authored, receipt, before, after)
                    journal.update({"state": "recorded", "event_record_utf8": span})
                    result.update({"outcome": "recorded", "event_id": receipt["event_id"], "sequence": receipt["sequence"]})
            except private.EncounterError as error:
                journal["state"] = "uncertain"
                journal["failure_code"] = error.code if error.code in PREFIX_READ_FAILURES else "publication_outcome_unverified"
                if error.code in PREFIX_READ_FAILURES:
                    result["code"] = error.code
            except (ValueError, OSError, KeyError, TypeError, RuntimeError):
                journal["state"] = "uncertain"
                journal["failure_code"] = "publication_outcome_unverified"
            _capacity(directory, "journal-", len(_json(journal)), replaced=journal_path)
            private.replace_private(journal_path, _json(journal))
            return result
    except private.EncounterError:
        raise
    except (ValueError, OSError, KeyError, TypeError, RuntimeError):
        raise private.EncounterError("private_submit_failed") from None
