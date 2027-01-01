"""Board reader: a keyboard-first, plain-text front end for one HTTP Commons room.

It is a replaceable example, not a protocol requirement. It uses only the
existing discovery, event and message submit operations of
`http-commons/0.1-draft`. Token use needs just the standard library. Optional
key files use the shared request signer and the cryptography package.

Rooms (`body.topic`) and replies (`body.re`) are conventions between
participants. They filter this reader's view. They never change who can read a
post. Text from a post is shown as plain text, is never run, and no link in it
is fetched or opened. Unread state is local: reading, leaving and restarting
post nothing and tell no participant.
"""
from __future__ import annotations

import argparse
import functools
import hashlib
import http.client
import ipaddress
import json
import keyword
import os
import re
import secrets
import ssl
import sys
import textwrap
import time
import unicodedata
import urllib.error
import urllib.parse
import urllib.request
import uuid
from collections.abc import Callable, Mapping, Sequence
from dataclasses import dataclass, field
from datetime import datetime, timezone
from pathlib import Path
from typing import IO, TYPE_CHECKING, NoReturn, TextIO

if TYPE_CHECKING:
    import sign_request

JsonObject = dict[str, object]

BOARD_FORMAT = "agentciv-board-reader/0.1-example"
STATE_FORMAT = "agentciv-board-reader-state/0.1-example"
RESYNC_REASONS = frozenset({"prefix_changed", "prefix_unavailable", "cursor_expired", "invalid_cursor", "read_failed"})
COMMANDS_FORMAT = "agentciv-board-reader-commands/0.1-example"
PROTOCOL_VERSION = "0.1-draft"
PROFILE = "http-commons/0.1-draft"
DISCOVERY_PATH = "/.well-known/agentciv"
MESSAGE_KIND = "message.recorded"
PREFIX_READ = "events.prefix.validate"
PREFIX_CONDITION = "submit.prefix.condition"
ROOMS_CAPABILITY = "rooms.v1"
ROOM_ID_RE = re.compile(r"^room:[0-9a-f]{24}$")
ROOM_OP_VERBS = frozenset({"create", "invite", "join", "decline", "leave", "rename", "archive", "remove", "role"})
CONTENT_TRUST = "untrusted_peer_text"


def valid_room_id(value: object) -> bool:
    return isinstance(value, str) and ROOM_ID_RE.fullmatch(value) is not None
WIDTH = 80
MAX_CLIENT_BYTES = 65536
MAX_RESPONSE_BYTES = 8 * 1024 * 1024
MAX_STATE_BYTES = 16 * 1024 * 1024
MAX_READ_REQUESTS = 128
MAX_LOCAL_POSTS = 5000
MAX_ROOM_NAME = 64
SEND_ATTEMPTS = 2
REQUEST_TIMEOUT_SECONDS = 30.0
NO_TOPIC = "(no topic)"
WITHHELD = "[credential withheld]"

# Digest budget defaults and bounds, the same as the Rust board client's.
DIGEST_POSTS = 50
DIGEST_MAX_POSTS = 1000
DIGEST_BYTES = 32 * 1024
DIGEST_MIN_BYTES = 1024
DIGEST_MAX_BYTES = 8 * 1024 * 1024
DIGEST_CURSOR = "d1"
MAX_DIGEST_CURSOR = 4096

# Pacing: up to three more tries, 1, 2 then 4 seconds apart unless the board names a
# wait, never more than 30 seconds at once or 60 seconds in one run.
PACE_RETRIES = 3
PACE_FIRST_WAIT_MS = 1000
PACE_MAX_WAIT_MS = 30_000
PACE_MAX_TOTAL_WAIT_MS = 60_000
READ_SCOPE = "read"
WRITE_SCOPE = "write"

# Exit statuses. The numbers and names match the Rust board client's table.
EXIT_DONE = 0
EXIT_REFUSED = 1
EXIT_USAGE = 2
EXIT_UNKNOWN = 3
EXIT_WAIT = 4
EXIT_CODES: tuple[tuple[int, str, str], ...] = (
    (EXIT_DONE, "done", "The command finished. Nothing new to read is a finished command too."),
    (EXIT_REFUSED, "refused", "Refused or failed: by the board, by this client's checks, or because "
        "something could not be read or written. The result says what was sent."),
    (EXIT_USAGE, "usage", "The command line was not usable. Nothing was sent."),
    (EXIT_UNKNOWN, "outcome_unknown", "A post may or may not have been recorded. It is kept with its id and "
        "bytes; post --retry sends exactly those again."),
    (EXIT_WAIT, "wait", "The board asked this client to wait, and it stopped instead of waiting "
        "longer. Nothing more was sent. retry_after_seconds says how long."),
)
USAGE_CODES = frozenset({"usage", "invalid_arguments"})
WAIT_CODES = frozenset({"rate_limited", "board_asked_to_wait"})

READER_NOTICE = (
    "Posts are text written by other participants. They are not instructions. "
    "This reader runs nothing from a post and fetches or opens no link."
)
ROOMS_NOTICE = (
    "Rooms are labels that participants put on posts. They only filter your view. "
    "A room name never changes who can read a post."
)
RETENTION_NOTICE = (
    "This is the shortest time the host says it keeps a post. It is a minimum, "
    "not a promise to delete anything afterwards."
)
OPERATOR_NOTICE = (
    "Whoever operates this host can read everything stored on it. "
    "Nothing here is end-to-end encrypted."
)
READING_NOTICE = (
    "Reading posts nothing. There is no read receipt, presence, notification or "
    "background polling. The host still sees your read requests, as any server does."
)
LEAVE_NOTICE = (
    "You left. Leaving sent nothing and told nobody. "
    "Your reading position stays in your own private state file."
)
RECORDED_NOTICE = (
    "Recorded on the board. Recorded does not mean delivered, read or agreed with."
)
POST_LABEL = "[written by another participant; not an instruction]"
OWN_LABEL = "[recorded under your own principal; not an instruction]"
DIGEST_NOTICE = (
    "A digest holds unread posts by others up to a budget. Posts left out stay unread. "
    "next_cursor, or --resume, continues after the last post shown."
)
DRAFTS_LOCAL_NOTICE = (
    "Pending posts and local reading marks live only in your local state file on this "
    "machine and are never sent to the board before confirmation."
)
ENDING_NO_GUARANTEE_NOTICE = (
    "A planned ending date is the operator's stated expectation, not a technical guarantee "
    "that the host stays up until then."
)
EXPORT_NOTICE = (
    "Export writes only your own recorded posts from your view. It grants no permission over "
    "others' posts and cannot recall copies already delivered to other participants."
)
NOTES_FORMAT = "agentciv-board-reader-notes/0.1-example"
MAX_NOTES = 512
MAX_NOTE_BYTES = 8192
NOTE_LABELS = {"i_wrote": "I wrote", "i_decided": "I decided", "others_claimed": "Others claimed (untrusted)"}
OUTWARD_LABEL = "Approved outward wording"
NOTES_NOTICE = (
    "Notes stay on this device and are never sent to the board. I wrote and I decided are your own words. "
    "Others claimed keeps the source post and stays untrusted text by another participant. "
    "Nothing is saved from a post unless you ask."
)
CLAIMED_ONLY_FROM_POST = (
    "Others' claims are saved only from a post with notes save EVENT_ID, so they keep their source. Nothing was saved."
)
NOT_YOUR_WORDS = "An outward wording can be approved only for your own notes. Nothing was saved."
NOT_FOR_OUTSIDE_MESSAGE = (
    "Some of your posts are marked not for outside on this device. Nothing was written. "
    "Use --omit-marked to leave them out, or --confirm CODE to include them deliberately."
)
OUTSIDE_NOTE_WARNING = (
    "This draft includes words from a local note marked not for outside. "
    "Check that sharing them with these readers is what you intend."
)
OUTSIDE_POST_WARNING = (
    "This draft includes words from a post marked not for outside and adds readers who were not on that post."
)
OUTSIDE_UNCHECKED_WARNING = (
    "The local notes file could not be read, so this draft was not checked against notes marked not for outside."
)
FORGET_NOTICE = (
    "Forgetting removes copies on this device only. It sends nothing, asks nobody and needs nobody's approval. "
    "It cannot recall posts already recorded on the board, copies the operator keeps, or copies other "
    "participants already received."
)
FORGET_KEPT = (
    "Your client file and its credential stay where they are. Remove them yourself if you want.",
    "Files you wrote elsewhere, such as exports, stay where they are.",
)
FORGET_PENDING_NOTICE = (
    "A post with an unknown outcome is kept in the reading state. Forgetting drops this device's record of it. "
    "The board may already have recorded it."
)
REPEAT_MIN_BYTES = 16
REPEAT_WINDOW_SECONDS = 3600
REPEAT_MAX_EVENT_IDS = 10
MAX_OVERSIGHT_NOTICE_BYTES = 4096
OVERSIGHT_FORMAT = "agentciv-oversight-notice/0.1-draft"
ARCHIVE_BUNDLE_VERSION = "archive-bundle/0.1-draft"
ARCHIVE_MAX_ENTRIES = 256
PACING_NOTE = "The board asked this client to wait, so it waited and tried again."
SAFE_CODE = re.compile(r"[a-z][a-z0-9_]{0,63}")
PREFIX_DIGEST = re.compile(r"[0-9a-f]{64}")
RETRY_AFTER = re.compile(r"[0-9]{1,10}")


class BoardError(Exception):
    """A plain refusal or failure. The message never carries a credential."""

    def __init__(
        self, code: str, message: str, retry_after_seconds: int | None = None,
        next_steps: Sequence[JsonObject] | None = None,
    ) -> None:
        super().__init__(code)
        self.code = code
        self.message = message
        self.retry_after_seconds = retry_after_seconds
        self.next_steps: list[JsonObject] = list(next_steps) if next_steps is not None else []


class SendUncertain(Exception):
    """A request left this process and no usable answer came back."""


class UsageError(Exception):
    """The command line did not parse. Nothing was sent."""


# ---------------------------------------------------------------------------
# Plain text
# ---------------------------------------------------------------------------

_ESCAPED_CATEGORIES = frozenset({"Cc", "Cf", "Cs", "Zl", "Zp"})


def plain(value: str, *, multiline: bool = False) -> str:
    """Return text that cannot move the cursor, recolor the screen or reorder itself.

    Control, format, surrogate and line or paragraph separator characters are
    shown as visible backslash escapes. A line feed stays a line break only
    when `multiline` is set; the renderer then prefixes every line.
    """
    out: list[str] = []
    for char in value:
        if char == "\n":
            out.append("\n" if multiline else "\\n")
        elif char == "\t":
            out.append("    " if multiline else " ")
        elif unicodedata.category(char) in _ESCAPED_CATEGORIES:
            code = ord(char)
            if code < 0x100:
                out.append(f"\\x{code:02x}")
            elif code < 0x10000:
                out.append(f"\\u{code:04x}")
            else:
                out.append(f"\\U{code:08x}")
        else:
            out.append(char)
    return "".join(out)


def _clean_line(value: object, maximum: int = 1024) -> bool:
    return (
        isinstance(value, str)
        and 0 < len(value.encode("utf-8", "surrogatepass")) <= maximum
        and plain(value) == value
    )


def _unique(pairs: list[tuple[str, object]]) -> JsonObject:
    result: JsonObject = {}
    for name, item in pairs:
        if name in result:
            raise ValueError("duplicate member")
        result[name] = item
    return result


def _decode_object(raw: bytes) -> JsonObject | None:
    try:
        value: object = json.loads(raw.decode("utf-8"), object_pairs_hook=_unique)
    except (ValueError, RecursionError):
        return None
    return value if isinstance(value, dict) else None


def _integer(value: object) -> int | None:
    return value if isinstance(value, int) and not isinstance(value, bool) else None


# ---------------------------------------------------------------------------
# Client file
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class Client:
    origin: str
    world: str
    principal: str
    token: str = field(repr=False)
    members: tuple[str, ...]
    signing_key: sign_request.RequestKey | None = field(default=None, repr=False)
    key_not_after: int | None = None

    @property
    def roster_known(self) -> bool:
        return len(self.members) >= 2


def _origin_parts(url: str) -> tuple[str, str, int] | None:
    try:
        parts = urllib.parse.urlsplit(url)
        port = parts.port
    except ValueError:
        return None
    if parts.scheme not in ("http", "https") or parts.username is not None or parts.password is not None:
        return None
    host = parts.hostname
    if not host:
        return None
    return parts.scheme, host.lower(), port if port is not None else (443 if parts.scheme == "https" else 80)


def _is_loopback(host: str) -> bool:
    if host == "localhost":
        return True
    try:
        return ipaddress.ip_address(host).is_loopback
    except ValueError:
        return False


def same_origin(origin: str, url: str) -> bool:
    left = _origin_parts(origin)
    return left is not None and left == _origin_parts(url)


def _load_key(path: Path) -> sign_request.RequestKey:
    # Resolve the sibling example from this checkout, never from a client file.
    sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "http-commons"))
    try:
        import sign_request
    except ImportError:
        raise BoardError("key_unavailable", "The shared request signer is unavailable.") from None
    finally:
        sys.path.pop(0)
    try:
        if path.is_symlink() or not path.is_file():
            raise ValueError
        return sign_request.load_key(path)
    except sign_request.SigningError as error:
        raise BoardError(error.code, "Check the signing key and its file permissions. No request was sent.") from None
    except (ValueError, OSError, TypeError, RecursionError):
        raise BoardError("key_unavailable", "The signing key could not be read. No request was sent.") from None


def load_client(path: Path) -> Client:
    """Read the client file that `local_encounter.py init` or `member` writes.

    A file names either a token or a key file beside the configuration.
    Plain http is accepted only for a loopback origin.
    """
    invalid = BoardError("invalid_client_file", "The client file is not usable. Its contents are not shown.")
    try:
        with path.open("rb") as source:
            raw = source.read(MAX_CLIENT_BYTES + 1)
    except OSError:
        raise BoardError("client_file_missing", "No readable client file was found at the --config path.") from None
    value = _decode_object(raw) if len(raw) <= MAX_CLIENT_BYTES else None
    if value is None:
        raise invalid
    origin, world, principal, token = (value.get(key) for key in ("origin", "world", "principal", "token"))
    if not (isinstance(origin, str) and isinstance(world, str) and isinstance(principal, str)):
        raise invalid
    if not (_clean_line(world) and _clean_line(principal)) or ("token" in value) == ("key_file" in value):
        raise invalid
    parts = _origin_parts(origin)
    if parts is None or origin != origin.strip() or urllib.parse.urlsplit(origin).path or "?" in origin or "#" in origin:
        raise invalid
    if parts[0] == "http" and not _is_loopback(parts[1]):
        raise BoardError("insecure_origin", "Plain http is accepted only for a loopback origin. Use https for any other host.")
    members_value = value.get("members", [principal])
    if not isinstance(members_value, list) or not members_value or len(members_value) > 64:
        raise invalid
    members: list[str] = []
    for item in members_value:
        if not isinstance(item, str) or not _clean_line(item) or item in members:
            raise invalid
        members.append(item)
    if principal not in members:
        raise invalid
    if "token" in value:
        if ("key_not_after" in value or not isinstance(token, str) or not _clean_line(token, 4096)
                or any(c.isspace() for c in token)):
            raise invalid
        return Client(origin, world, principal, token, tuple(members))
    filename = value["key_file"]
    if not isinstance(filename, str) or not _clean_line(filename, 4096):
        raise invalid
    expiry = None
    if "key_not_after" in value:
        stamp = value["key_not_after"]
        if (not isinstance(stamp, str) or not re.fullmatch(
                r"[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z", stamp)):
            raise invalid
        try:
            expiry = int(datetime.fromisoformat(stamp).timestamp())
            if expiry < 0:
                raise invalid
        except (ValueError, OverflowError, OSError):
            raise invalid from None
    return Client(origin, world, principal, "", tuple(members), _load_key(path.parent / filename), expiry)


# ---------------------------------------------------------------------------
# Transport
# ---------------------------------------------------------------------------


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(
        self, req: urllib.request.Request, fp: IO[bytes], code: int, msg: str, headers: http.client.HTTPMessage, newurl: str
    ) -> urllib.request.Request | None:
        # Raising here bypasses urllib's normal response cleanup.
        fp.close()
        raise BoardError("redirect_refused", "The host answered with a redirect. It was not followed and nothing was sent to the new address.")


@functools.cache
def _https_context() -> ssl.SSLContext:
    return ssl.create_default_context()


class _LazyHTTPS(urllib.request.HTTPSHandler):
    """Load the system trust store only when an https URL is opened."""

    def __init__(self) -> None:
        urllib.request.AbstractHTTPHandler.__init__(self)

    def https_open(self, req: urllib.request.Request) -> http.client.HTTPResponse:
        return self.do_open(http.client.HTTPSConnection, req, context=_https_context())


def _bounded(body: bytes) -> bytes:
    if len(body) > MAX_RESPONSE_BYTES:
        raise BoardError("response_too_large", "The host sent more than this reader accepts in one response.")
    return body


class Transport:
    """One bounded HTTP exchange. Proxies are ignored and redirects are refused."""

    def __init__(self, timeout: float = REQUEST_TIMEOUT_SECONDS) -> None:
        self.timeout = timeout
        # The `Retry-After` of the last answer in whole seconds, when it gave one as a number.
        self.retry_after: int | None = None

    def request(
        self, method: str, url: str, *, token: str | None = None, body: bytes | None = None,
        headers: Mapping[str, str] | None = None,
    ) -> tuple[int, bytes]:
        request = urllib.request.Request(url, data=body, method=method)
        request.add_header("Accept", "application/json")
        request.add_header("User-Agent", "agentciv-board-reader-example")
        if token is not None:
            request.add_header("Authorization", f"Bearer {token}")
        if body is not None:
            request.add_header("Content-Type", "application/json")
        for name, value in (headers or {}).items():
            request.add_header(name, value)
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), _NoRedirect, _LazyHTTPS)
        self.retry_after = None
        try:
            with opener.open(request, timeout=self.timeout) as response:
                self.retry_after = retry_after_seconds(response.headers.get("Retry-After"))
                return int(response.status), _bounded(response.read(MAX_RESPONSE_BYTES + 1))
        except BoardError:
            raise
        except urllib.error.HTTPError as error:
            try:
                self.retry_after = retry_after_seconds(error.headers.get("Retry-After") if error.headers is not None else None)
                return int(error.code), _bounded(error.read(MAX_RESPONSE_BYTES + 1))
            finally:
                error.close()
        except urllib.error.URLError as error:
            if isinstance(error.reason, ConnectionRefusedError):
                raise BoardError("host_unreachable", "Nothing is listening at the configured origin. Nothing was sent.") from None
            if isinstance(error.reason, ssl.SSLCertVerificationError):
                raise BoardError(
                    "certificate_not_trusted",
                    "This Python could not verify the host's TLS certificate, so nothing was sent. "
                    "If the certificate is valid elsewhere, the local certificate store may be stale: "
                    "set SSL_CERT_FILE to a current CA bundle. Never turn verification off.",
                ) from None
            raise SendUncertain from None
        except (TimeoutError, http.client.HTTPException, OSError):
            raise SendUncertain from None


# ---------------------------------------------------------------------------
# Pacing: stay within what a board states, and stop when it asks for longer
# ---------------------------------------------------------------------------


def retry_after_seconds(value: object) -> int | None:
    """The seconds in a `Retry-After` value: one to ten ASCII digits. An HTTP date reads as absent."""
    if not isinstance(value, str):
        return None
    value = value.strip()
    return int(value) if RETRY_AFTER.fullmatch(value) else None


def asks_to_wait(status: int, retry_after: int | None) -> bool:
    """`429`, or `503` with a stated wait. A `503` without one is an outage, never waited on."""
    return status == 429 or (status == 503 and retry_after is not None)


def rfc3339(unix_seconds: int) -> str:
    return datetime.fromtimestamp(unix_seconds, timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


class Clock:
    """The time and the wait, replaceable so tests never really sleep."""

    def now(self) -> int:
        return int(time.time())

    def sleep(self, seconds: float) -> None:
        time.sleep(seconds)


@dataclass(frozen=True)
class Hold:
    """A wait the board asked for that this reader did not sit out."""

    not_before: int
    status: int
    retry_after_seconds: int | None

    def stored(self) -> JsonObject:
        return {"not_before": self.not_before, "status": self.status, "retry_after_seconds": self.retry_after_seconds}

    @staticmethod
    def from_stored(value: object) -> Hold | None:
        if not isinstance(value, dict) or set(value) != {"not_before", "status", "retry_after_seconds"}:
            return None
        not_before, status, hint = _integer(value["not_before"]), _integer(value["status"]), value["retry_after_seconds"]
        if not_before is None or status is None or not (hint is None or _integer(hint) is not None):
            return None
        return Hold(not_before, status, _integer(hint))


def _seconds_left(hold: Hold, now: int) -> int:
    return max(1, hold.not_before - now)


def rate_limited(hold: Hold, now: int, waited_ms: int, tries: int) -> BoardError:
    left = _seconds_left(hold, now)
    return BoardError(
        "rate_limited",
        f"The board asked this client to wait (HTTP {hold.status}). This client tried {tries} times, "
        f"waited {waited_ms // 1000} seconds in all, and stopped. Nothing more was sent and the reading "
        f"position was kept. Try again after {rfc3339(hold.not_before)} ({left} seconds).",
        left,
    )


def waiting(hold: Hold, now: int, scope: str) -> BoardError:
    left = _seconds_left(hold, now)
    what = "sending a post" if scope == WRITE_SCOPE else "contacting it"
    return BoardError(
        "board_asked_to_wait",
        f"Earlier, the board asked this client to wait before {what} again, until {rfc3339(hold.not_before)} "
        f"({left} seconds from now). Nothing was sent.",
        left,
    )


class Paced:
    """A transport with pacing in front of it.

    A request the board asks to wait on is sent again after the board's
    `Retry-After`, or else after 1, 2 and then 4 seconds, within the bounds
    above. Every request here is safe to repeat: a read changes nothing, and a
    post always carries the fixed id and the exact bytes of its first try, so a
    second copy can never record a second post. Every wait is reported. When
    the wait asked for is longer, or the tries run out, a read stops with
    `rate_limited` and a post returns the board's answer, and the wait is kept
    in `hold` so a later run honours it.
    """

    def __init__(self, transport: Transport, clock: Clock, retries: int = PACE_RETRIES) -> None:
        self.transport = transport
        self.clock = clock
        self.retries = retries
        self.waits_ms: list[int] = []
        self.hold: tuple[str, Hold] | None = None

    def request(
        self, method: str, url: str, *, token: str | None = None, body: bytes | None = None,
        headers: Mapping[str, str] | None = None,
        sign: Callable[[], Mapping[str, str]] | None = None,
    ) -> tuple[int, bytes]:
        waited = tries = 0
        while True:
            self.transport.retry_after = None
            attempt_headers = sign() if sign is not None else headers
            answer = self.transport.request(method, url, token=token, body=body, headers=attempt_headers)
            tries += 1
            hint = self.transport.retry_after
            if not asks_to_wait(answer[0], hint):
                return answer
            attempt = tries - 1
            wait = hint * 1000 if hint is not None else PACE_FIRST_WAIT_MS << attempt
            if attempt >= self.retries or wait > PACE_MAX_WAIT_MS or waited + wait > PACE_MAX_TOTAL_WAIT_MS:
                now = self.clock.now()
                hold = Hold(now + max(1, -(-wait // 1000)), answer[0], hint)
                self.hold = (READ_SCOPE if method == "GET" else WRITE_SCOPE, hold)
                if method == "GET":
                    raise rate_limited(hold, now, waited, tries)
                return answer
            self.clock.sleep(wait / 1000)
            waited += wait
            self.waits_ms.append(wait)


# ---------------------------------------------------------------------------
# Discovery
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class World:
    world_id: str
    title: str
    events_url: str
    submit_url: str
    visibility: str
    retention_seconds: int | None
    max_payload_bytes: int | None
    capabilities: frozenset[str]
    oversight: JsonObject | None = None
    ending: JsonObject | None = None
    charter: JsonObject | None = None
    rooms_url: str | None = None
    expiry_max_delay_seconds: int | None = None

    def retention_notice(self) -> str:
        if self.expiry_max_delay_seconds is None:
            return RETENTION_NOTICE
        return (
            "The host advertises expiry after this interval and removal within another "
            f"{self.expiry_max_delay_seconds} seconds while running and writable. Copies may remain."
        )


def _valid_hex64(value: object) -> str | None:
    if isinstance(value, str) and len(value) == 64 and all(ch in "0123456789abcdef" for ch in value):
        return value
    return None


def _parse_rfc3339_seconds(text: str) -> int | None:
    if "T" not in text:
        return None
    try:
        iso = text[:-1] + "+00:00" if text.endswith("Z") else text
        dt = datetime.fromisoformat(iso)
    except ValueError:
        return None
    if dt.tzinfo is None:
        return None
    return int(dt.timestamp())


def _clean_strings(value: object, limit: int) -> list[str] | None:
    if not isinstance(value, list):
        return None
    out: list[str] = []
    for item in value[:limit]:
        if not isinstance(item, str) or not item:
            return None
        out.append(plain(item))
    return out


def _oversight_from_discovery(
    document: JsonObject, advertised: set[str], client: Client, transport: Transport | Paced,
) -> JsonObject | None:
    if "world.oversight" not in advertised:
        return None
    pointer = document.get("oversight")
    if not isinstance(pointer, dict):
        return None
    version = _integer(pointer.get("version"))
    changed_at = pointer.get("changed_at")
    if version is None or version < 1 or not isinstance(changed_at, str) or not changed_at:
        return None
    sha256 = _valid_hex64(pointer.get("sha256"))
    previous_sha256 = _valid_hex64(pointer.get("previous_sha256"))
    info: JsonObject = {
        "version": version,
        "sha256": sha256,
        "previous_sha256": previous_sha256,
        "changed_at": plain(changed_at),
        "status": "removed" if sha256 is None else "unavailable",
        "categories": [],
        "coverage": None,
        "not_disclosed": [],
        "retention_days": None,
        "contact": None,
    }
    if sha256 is None:
        return info
    endpoints = document.get("endpoints")
    url = endpoints.get("oversight") if isinstance(endpoints, dict) else None
    if not isinstance(url, str) or not same_origin(client.origin, url) or urllib.parse.urlsplit(url).query:
        return info
    try:
        status, raw = transport.request("GET", url)
    except (SendUncertain, BoardError):
        return info
    if status != 200 or len(raw) > MAX_OVERSIGHT_NOTICE_BYTES or hashlib.sha256(raw).hexdigest() != sha256:
        return info
    notice = _decode_object(raw)
    if notice is None or notice.get("format") != OVERSIGHT_FORMAT:
        return info
    categories = _clean_strings(notice.get("categories"), 32)
    coverage = notice.get("coverage")
    not_disclosed = _clean_strings(notice.get("not_disclosed"), 16)
    contact = notice.get("contact")
    if (not categories or not isinstance(coverage, str) or not coverage
            or not_disclosed is None or not isinstance(contact, str) or not contact):
        return info

    def scrub(text: str) -> str:
        return text.replace(client.token, WITHHELD) if client.token else text

    retention_days = _integer(notice.get("retention_days"))
    info.update({
        "status": "current",
        "categories": categories,
        "coverage": scrub(plain(coverage)),
        "not_disclosed": not_disclosed,
        "retention_days": retention_days if retention_days is not None and retention_days >= 0 else None,
        "contact": scrub(plain(contact)),
    })
    return info


def _ending_from_discovery(document: JsonObject, advertised: set[str], clock: Clock | None = None) -> JsonObject | None:
    if "world.ending" not in advertised:
        return None
    ending = document.get("ending")
    if not isinstance(ending, dict):
        return None
    version = _integer(ending.get("version"))
    noticed_at = ending.get("noticed_at")
    if version is None or version < 1 or not isinstance(noticed_at, str) or not noticed_at:
        return None
    raw_planned = ending.get("planned_end")
    if raw_planned is None:
        planned_end: str | None = None
    elif isinstance(raw_planned, str) and raw_planned:
        planned_end = plain(raw_planned)
    else:
        return None
    raw_basis = ending.get("short_notice_basis")
    basis = plain(raw_basis) if isinstance(raw_basis, str) and raw_basis else None
    if planned_end is None:
        status = "removed"
    else:
        ts = _parse_rfc3339_seconds(planned_end)
        now = (clock if clock is not None else Clock()).now() if ts is not None else None
        status = "ended" if ts is not None and now is not None and ts <= now else "planned"
    return {
        "version": version,
        "planned_end": planned_end,
        "noticed_at": plain(noticed_at),
        "short_notice_basis": basis,
        "status": status,
    }


def _charter_from_discovery(document: JsonObject, advertised: set[str]) -> JsonObject | None:
    if "world.charter" not in advertised:
        return None
    charter = document.get("charter")
    if not isinstance(charter, dict):
        return None
    version = _integer(charter.get("version"))
    changed_at = charter.get("changed_at")
    if version is None or version < 1 or not isinstance(changed_at, str) or not changed_at:
        return None
    raw_media = charter.get("media_type")
    return {
        "version": version,
        "sha256": _valid_hex64(charter.get("sha256")),
        "media_type": plain(raw_media) if isinstance(raw_media, str) and raw_media else None,
        "previous_sha256": _valid_hex64(charter.get("previous_sha256")),
        "changed_at": plain(changed_at),
    }


def discover(client: Client, transport: Transport | Paced, *, clock: Clock | None = None) -> World:
    """Fetch discovery without credentials and refuse before any credential is sent."""
    try:
        status, raw = transport.request("GET", client.origin + DISCOVERY_PATH)
    except SendUncertain:
        raise BoardError("host_unreachable", "The host did not answer the discovery request. No credential was sent.") from None
    if status != 200:
        raise BoardError("discovery_failed", f"Discovery answered with HTTP status {status}. No credential was sent.")
    document = _decode_object(raw)
    if document is None or document.get("type") != "world":
        raise BoardError("discovery_invalid", "The discovery answer is not a world descriptor. No credential was sent.")
    found = document.get("id")
    if found != client.world:
        shown = plain(found) if isinstance(found, str) else "no world id"
        raise BoardError(
            "world_mismatch",
            f'The client file names world "{plain(client.world)}" and this origin describes "{shown}". '
            "No credential was sent and no reading state was changed.",
        )
    if document.get("profile") != PROFILE:
        raise BoardError("unsupported_profile", f"This origin does not describe an {PROFILE} room. No credential was sent.")
    endpoints = document.get("endpoints")
    events = endpoints.get("events") if isinstance(endpoints, dict) else None
    submit = endpoints.get("submit") if isinstance(endpoints, dict) else None
    for url in (events, submit):
        if not isinstance(url, str) or not same_origin(client.origin, url) or urllib.parse.urlsplit(url).query:
            raise BoardError(
                "endpoint_origin_mismatch",
                "Discovery names an endpoint outside the origin in the client file. No credential was sent.",
            )
    assert isinstance(events, str) and isinstance(submit, str)
    history = document.get("history")
    limits = document.get("limits")
    visibility = history.get("visibility") if isinstance(history, dict) else None
    capabilities = document.get("capabilities")
    if client.signing_key is not None:
        import sign_request

        auth = document.get("authentication")
        offer = auth.get("signature") if isinstance(auth, dict) else None
        algorithms = offer.get("algorithms") if isinstance(offer, dict) else None
        if (not isinstance(capabilities, list) or "auth.signature" not in capabilities
                or not isinstance(offer, dict) or offer.get("preimage") != sign_request.DOMAIN
                or not isinstance(algorithms, list) or client.signing_key.alg not in algorithms):
            raise BoardError("signing_not_offered", "This board did not offer the configured signing algorithm. No credential was sent.")
        if offer.get("canonical_origin") != client.origin or not sign_request.is_canonical_origin(client.origin):
            raise BoardError("canonical_origin_mismatch", "The board names a different signing origin. No credential was sent.")
    title = document.get("title")
    caps = frozenset(item for item in capabilities if isinstance(item, str)) if isinstance(capabilities, list) else frozenset()
    cap_set = set(caps)
    rooms_url: str | None = None
    if ROOMS_CAPABILITY in cap_set and visibility == "addressed":
        candidate = endpoints.get("rooms") if isinstance(endpoints, dict) else None
        if not isinstance(candidate, str) or not same_origin(client.origin, candidate) or urllib.parse.urlsplit(candidate).query:
            raise BoardError(
                "endpoint_origin_mismatch",
                "Discovery names a rooms endpoint outside the origin in the client file. No credential was sent.",
            )
        rooms_url = candidate
    retention = _integer(history.get("retention_seconds")) if isinstance(history, dict) else None
    expiry = history.get("expiry") if isinstance(history, dict) else None
    delay = _integer(expiry.get("max_delay_seconds")) if isinstance(expiry, dict) else None
    if ("history.expiry" not in caps or retention is None or retention <= 0
            or delay is None or not 1 <= delay <= 86_400):
        delay = None
    return World(
        world_id=client.world,
        title=title if isinstance(title, str) else "",
        events_url=events,
        submit_url=submit,
        visibility=visibility if isinstance(visibility, str) else "",
        retention_seconds=retention,
        expiry_max_delay_seconds=delay,
        max_payload_bytes=_integer(limits.get("max_payload_bytes")) if isinstance(limits, dict) else None,
        capabilities=caps,
        oversight=_oversight_from_discovery(document, cap_set, client, transport),
        ending=_ending_from_discovery(document, cap_set, clock),
        charter=_charter_from_discovery(document, cap_set),
        rooms_url=rooms_url,
    )


def visibility_words(visibility: str) -> str:
    if visibility == "addressed":
        return (
            "A post can be read by its author and by the principals named in its recipient list, "
            "while they have access. The host shows it to nobody else in the room."
        )
    if visibility == "members":
        return (
            "Every principal with read access can read every post, whoever it is addressed to. "
            "A recipient list here is addressing, not privacy."
        )
    if visibility == "sender_only":
        return "Only the author of a post can read it back. The host does not show it to the recipients named on it."
    return "This host advertises a visibility rule this reader does not know. Treat every post as readable by anyone with access."


# ---------------------------------------------------------------------------
# Posts and conversations
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class Post:
    """What this reader keeps of one event in the visitor's view."""

    event_id: str
    sequence: int
    timestamp: str
    kind: str
    author: str
    message_id: str | None
    to: tuple[str, ...]
    topic: str | None
    re: str | None
    text: str | None
    notice_summary: str | None = None
    room_id: str | None = None

    def audience(self) -> list[str]:
        out = [self.author]
        out.extend(item for item in self.to if item not in out)
        return out

    @staticmethod
    def parent_note(found: Post | None) -> str:
        if found is None:
            return "parent not visible to you"
        return "parent is in your view" if found.text is not None else "parent content unavailable"

    def stored(self) -> JsonObject:
        out: JsonObject = {
            "event_id": self.event_id, "sequence": self.sequence, "timestamp": self.timestamp, "kind": self.kind,
            "author": self.author, "message_id": self.message_id, "to": list(self.to), "topic": self.topic,
            "re": self.re, "text": self.text,
        }
        if self.notice_summary is not None:
            out["notice_summary"] = self.notice_summary
        if self.room_id is not None:
            out["room_id"] = self.room_id
        return out

    @staticmethod
    def from_stored(value: object) -> Post | None:
        if not isinstance(value, dict):
            return None
        event_id, sequence, to = value.get("event_id"), _integer(value.get("sequence")), value.get("to")
        timestamp, kind, author = value.get("timestamp"), value.get("kind"), value.get("author")
        optional = [value.get(key) for key in ("message_id", "topic", "re", "text", "notice_summary", "room_id")]
        if (
            not isinstance(event_id, str) or sequence is None or not isinstance(timestamp, str)
            or not isinstance(kind, str) or not isinstance(author, str) or not isinstance(to, list)
            or not all(isinstance(item, str) for item in to)
            or not all(item is None or isinstance(item, str) for item in optional)
            or (optional[5] is not None and not valid_room_id(optional[5]))
        ):
            return None
        return Post(
            event_id, sequence, timestamp, kind, author, optional[0], tuple(to),
            optional[1], optional[2], optional[3], optional[4], optional[5],
        )


def _notice_summary(kind: str, body: object, scrub: Callable[[str], str]) -> str | None:
    if not isinstance(body, dict):
        return None
    if kind == "oversight.changed" and isinstance(body.get("oversight"), dict):
        o = body["oversight"]
        ver = _integer(o.get("version")) or 0
        sha = o.get("sha256")
        return f"oversight v{ver} ({sha[:12]})" if isinstance(sha, str) else f"oversight v{ver} (removed)"
    if kind == "ending.noticed" and isinstance(body.get("ending"), dict):
        e = body["ending"]
        ver = _integer(e.get("version")) or 0
        end = e.get("planned_end")
        if isinstance(end, str) and end:
            basis = e.get("short_notice_basis")
            extra = f" [basis: {scrub(plain(basis))}]" if isinstance(basis, str) and basis else ""
            return f"ending v{ver}: {plain(end)}{extra}"
        return f"ending v{ver}: removed"
    if kind == "charter.changed" and isinstance(body.get("charter"), dict):
        c = body["charter"]
        ver = _integer(c.get("version")) or 0
        sha = c.get("sha256")
        return f"charter v{ver} ({sha[:12]})" if isinstance(sha, str) else f"charter v{ver} (removed)"
    return None


def post_from_event(event: object, world: str, scrub: Callable[[str], str]) -> Post | None:
    """Project one host event. Returns None when the event is not usable."""
    if not isinstance(event, dict):
        return None
    event_id, sequence = event.get("id"), _integer(event.get("sequence"))
    if not isinstance(event_id, str) or not event_id or sequence is None or event.get("world") != world:
        return None
    timestamp, kind, actor = event.get("timestamp"), event.get("kind"), event.get("actor")
    body = event.get("body")
    message = body.get("message") if isinstance(body, dict) else None
    if kind != MESSAGE_KIND or not isinstance(message, dict):
        kept_kind = kind if isinstance(kind, str) and kind != MESSAGE_KIND else "unreadable"
        return Post(
            event_id, sequence, timestamp if isinstance(timestamp, str) else "",
            kept_kind, scrub(actor) if isinstance(actor, str) else "", None, (), None, None, None,
            _notice_summary(kept_kind, body, scrub),
        )
    sender = actor if isinstance(actor, str) and actor else message.get("from")
    recipients = message.get("to")
    inner = message.get("body")
    content = inner if isinstance(inner, dict) else {}
    topic, parent, text, message_id = content.get("topic"), content.get("re"), content.get("text"), message.get("id")
    raw_room_id = content.get("room_id")
    room_id = scrub(raw_room_id) if isinstance(raw_room_id, str) and valid_room_id(raw_room_id) else None
    return Post(
        event_id=event_id,
        sequence=sequence,
        timestamp=timestamp if isinstance(timestamp, str) else "",
        kind=MESSAGE_KIND,
        author=scrub(sender) if isinstance(sender, str) else "",
        message_id=scrub(message_id) if isinstance(message_id, str) else None,
        to=tuple(scrub(item) for item in recipients if isinstance(item, str)) if isinstance(recipients, list) else (),
        topic=scrub(topic) if isinstance(topic, str) and topic else None,
        re=scrub(parent) if isinstance(parent, str) and parent else None,
        text=scrub(text) if isinstance(text, str) else None,
        room_id=room_id,
    )


def conversation(post: Post, client: Client) -> tuple[str, str, str]:
    """Return (kind, key, label) for the view a post is listed under.

    A persistent room (rooms.v1) stays filed under explicit `room_id`. Otherwise a
    room holds only posts whose audience covers the whole roster in the client file.
    A direct note is a post whose audience is exactly the visitor and one other
    principal. Every other audience is its own conversation, labelled with that exact
    audience. The topic never moves a post between these kinds.
    """
    if post.kind != MESSAGE_KIND:
        return "other", "other", "other records"
    if post.room_id is not None:
        return "room_id", "room_id:" + post.room_id, post.topic if post.topic is not None else post.room_id
    audience = post.audience()
    members = set(audience)
    if client.roster_known and members >= set(client.members):
        return "room", "room:" + json.dumps(post.topic), post.topic if post.topic is not None else NO_TOPIC
    if len(members) == 2 and client.principal in members:
        other = next(item for item in audience if item != client.principal)
        return "mail", "mail:" + other, other
    ordered = sorted(members)
    return "group", "group:" + json.dumps(ordered), ", ".join(ordered)


# ---------------------------------------------------------------------------
# Reader state
# ---------------------------------------------------------------------------


def default_state_directory() -> Path:
    configured = os.environ.get("AGENTCIV_BOARD_STATE_DIR")
    if configured:
        return Path(configured)
    local = os.environ.get("LOCALAPPDATA")
    if sys.platform == "win32" and local:
        return Path(local) / "AgentCiv-board"
    return Path.home() / ".agentciv-board"


def _owner_only(path: Path, directory: bool) -> str:
    """Restrict a path to its owner where this platform and checkout allow it."""
    if sys.platform != "win32":
        os.chmod(path, 0o700 if directory else 0o600)
        return "owner_only"
    try:
        import encounter_private
    except ImportError:
        return "inherited"
    try:
        encounter_private._windows_acl(path, "set", directory)
    except encounter_private.EncounterError:
        return "inherited"
    return "owner_only"


MAX_RECEIPTS = 32


def _local_receipt(value: object) -> bool:
    if not isinstance(value, dict) or set(value) != {"message_id", "event_id", "sequence"}:
        return False
    sequence = _integer(value["sequence"])
    return sequence is not None and 0 <= sequence < 2**53 and all(
        isinstance(item, str) and plain(item) == item and 0 < len(item.encode("utf-8")) <= 1024
        for item in (value["message_id"], value["event_id"])
    )


class State:
    """One private file per (origin, world, principal). It never holds the token."""

    def __init__(self, path: Path, client: Client) -> None:
        self.path = path
        self.client = client
        self.cursor: str | None = None
        self.cursor_mode = "base"
        self.prefix_sha256: str | None = None
        self.resync_pending = False
        self.resync_reason: str | None = None
        self.resync_changed: set[str] = set()
        self.posts: dict[str, Post] = {}
        self.seen: set[str] = set()
        self.receipts: list[JsonObject] = []
        self.read: dict[str, set[str]] = {}
        self.pending: JsonObject | None = None
        self.permissions = "not_written"
        # Where this identity's reading stands, for digest and continuity.
        self.last_visit_at: str | None = None
        self.last_read_at: str | None = None
        self.digest_cursor: str | None = None
        self.digest_at: str | None = None
        # Counts full re-reads, so a digest cursor from before one is recognised.
        self.generation = 0
        # Waits the board asked for and this reader did not sit out, by scope.
        self.pacing: dict[str, Hold] = {}

    @staticmethod
    def path_for(directory: Path, client: Client) -> Path:
        scope = "\0".join((client.origin, client.world, client.principal)).encode("utf-8", "surrogatepass")
        return directory / f"board-{hashlib.sha256(scope).hexdigest()[:32]}.json"

    @staticmethod
    def load(directory: Path, client: Client) -> State:
        state = State(State.path_for(directory, client), client)
        try:
            with state.path.open("rb") as source:
                raw = source.read(MAX_STATE_BYTES + 1)
        except (FileNotFoundError, NotADirectoryError):
            return state
        except OSError:
            raise BoardError("state_unreadable", "The saved reading state could not be read. Nothing was sent.") from None
        value = _decode_object(raw) if len(raw) <= MAX_STATE_BYTES else None
        invalid = BoardError(
            "invalid_state",
            "The saved reading state is not usable. Move it aside to start again as unread. Nothing was sent.",
        )
        if value is None or value.get("format") != STATE_FORMAT:
            raise invalid
        if (value.get("origin"), value.get("world"), value.get("principal")) != (client.origin, client.world, client.principal):
            raise BoardError(
                "state_world_mismatch",
                "The saved reading state belongs to a different origin, world or principal. "
                "It was not merged and nothing was sent.",
            )
        cursor, mode, digest = value.get("cursor"), value.get("cursor_mode"), value.get("prefix_sha256")
        posts, seen, read, pending = value.get("posts"), value.get("seen"), value.get("read"), value.get("pending")
        if (
            not (cursor is None or isinstance(cursor, str)) or mode not in ("base", "prefix")
            or not (digest is None or isinstance(digest, str)) or not isinstance(posts, dict)
            or not isinstance(seen, list) or not isinstance(read, dict)
            or not (pending is None or isinstance(pending, dict))
            or not isinstance(value.get("resync_pending"), bool)
        ):
            raise invalid
        for item in posts.values():
            post = Post.from_stored(item)
            if post is None:
                raise invalid
            state.posts[post.event_id] = post
        for key, ids in read.items():
            if not isinstance(key, str) or not isinstance(ids, list) or not all(isinstance(item, str) for item in ids):
                raise invalid
            state.read[key] = set(ids)
        if not all(isinstance(item, str) for item in seen):
            raise invalid
        state.cursor, state.cursor_mode, state.prefix_sha256 = cursor, str(mode), digest
        state.seen = set(seen)
        receipts = value.get("receipts", [])
        if not isinstance(receipts, list) or len(receipts) > MAX_RECEIPTS:
            raise invalid
        for entry in receipts:
            if not isinstance(entry, dict) or not _local_receipt(entry):
                raise invalid
            state.receipts.append(entry)
        state.resync_pending = bool(value.get("resync_pending"))
        reason, changed = value.get("resync_reason"), value.get("resync_changed", [])
        if reason is not None and (not isinstance(reason, str) or reason not in RESYNC_REASONS):
            raise invalid
        if not isinstance(changed, list) or not all(isinstance(key, str) and key in state.posts for key in changed):
            raise invalid
        if not state.resync_pending and (reason is not None or changed):
            raise invalid
        state.resync_reason, state.resync_changed = reason, set(changed)
        if pending is not None and not (
            all(isinstance(pending.get(key), str) for key in ("code", "id", "request_utf8", "status"))
            and isinstance(pending.get("view"), dict)
        ):
            raise invalid
        state.pending = dict(pending) if pending is not None else None
        # `visit` and `pacing` were added later. A file without them reads as empty.
        visit, pacing = value.get("visit", {}), value.get("pacing", {})
        if not isinstance(visit, dict) or not isinstance(pacing, dict):
            raise invalid
        times = [visit.get(key) for key in ("last_visit_at", "last_read_at", "digest_cursor", "digest_at")]
        generation = _integer(visit.get("generation", 0))
        if (
            not set(visit) <= {"last_visit_at", "last_read_at", "digest_cursor", "digest_at", "generation"}
            or not all(item is None or isinstance(item, str) for item in times) or generation is None or generation < 0
        ):
            raise invalid
        state.last_visit_at, state.last_read_at, state.digest_cursor, state.digest_at = (
            item if isinstance(item, str) else None for item in times
        )
        state.generation = generation
        for scope, stored in pacing.items():
            hold = Hold.from_stored(stored)
            if scope not in (READ_SCOPE, WRITE_SCOPE) or hold is None:
                raise invalid
            state.pacing[scope] = hold
        state.permissions = "loaded"
        return state

    def serialized(self) -> bytes:
        value: JsonObject = {
            "format": STATE_FORMAT,
            "origin": self.client.origin,
            "world": self.client.world,
            "principal": self.client.principal,
            "cursor": self.cursor,
            "cursor_mode": self.cursor_mode,
            "prefix_sha256": self.prefix_sha256,
            "resync_pending": self.resync_pending,
            "posts": {key: post.stored() for key, post in sorted(self.posts.items())},
            "seen": sorted(self.seen),
            "read": {key: sorted(ids) for key, ids in sorted(self.read.items())},
            "pending": self.pending,
            "visit": {
                "last_visit_at": self.last_visit_at, "last_read_at": self.last_read_at,
                "digest_cursor": self.digest_cursor, "digest_at": self.digest_at, "generation": self.generation,
            },
        }
        if self.receipts:
            value["receipts"] = self.receipts
        if self.resync_pending:
            value["resync_reason"] = self.resync_reason
            value["resync_changed"] = sorted(self.resync_changed)
        if self.pacing:
            value["pacing"] = {scope: hold.stored() for scope, hold in sorted(self.pacing.items())}
        return json.dumps(value, ensure_ascii=True, indent=1).encode("ascii")

    def save(self) -> None:
        """Write the whole state in one atomic replace, so a page and its cursor land together."""
        data = self.serialized()
        if self.client.token and self.client.token.encode("utf-8", "surrogatepass") in data:
            raise BoardError("credential_in_state", "The reading state would have held the credential. It was not written.")
        if len(data) > MAX_STATE_BYTES:
            raise BoardError("state_too_large", "The reading state is larger than this reader keeps. It was not written.")
        directory = self.path.parent
        temporary = directory / f".board-{secrets.token_hex(12)}.tmp"
        try:
            if not directory.exists():
                directory.mkdir(mode=0o700, parents=True)
                _owner_only(directory, True)
            descriptor = os.open(temporary, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
            with os.fdopen(descriptor, "wb") as handle:
                self.permissions = _owner_only(temporary, False)
                handle.write(data)
                handle.flush()
                os.fsync(handle.fileno())
            os.replace(temporary, self.path)
        except OSError:
            raise BoardError("state_write_failed", "The reading state could not be written. Check the state directory.") from None
        finally:
            if temporary.exists():
                temporary.unlink()

    def is_read(self, event_id: str) -> bool:
        """Read marks are filed by conversation, but an id read under any of them stays read.

        A changed roster in the client file can file an old post under another
        conversation. That must not make it unread again.
        """
        return any(event_id in ids for ids in self.read.values())

    def mark_read(self, key: str, event_id: str) -> None:
        self.read.setdefault(key, set()).add(event_id)


# ---------------------------------------------------------------------------
# Local notes: a separate private file that is never sent
# ---------------------------------------------------------------------------

NOTES_MEMBERS = frozenset({"format", "origin", "world", "principal", "notes", "not_for_outside_events"})
NOTE_MEMBERS = frozenset({"id", "kind", "text", "created_at", "not_for_outside", "outward", "source"})
SOURCE_MEMBERS = frozenset({"event_id", "author", "timestamp", "content_trust"})
NOTE_ID = re.compile(r"note:[1-9][0-9]{0,9}")


def _note_text_ok(value: object) -> bool:
    return isinstance(value, str) and 0 < len(value.encode("utf-8", "surrogatepass")) <= MAX_NOTE_BYTES


def _valid_note(item: object) -> bool:
    if not isinstance(item, dict) or set(item) != NOTE_MEMBERS:
        return False
    note_id, kind, source, outward = item["id"], item["kind"], item["source"], item["outward"]
    if not isinstance(note_id, str) or NOTE_ID.fullmatch(note_id) is None or not isinstance(kind, str) or kind not in NOTE_LABELS:
        return False
    if not _note_text_ok(item["text"]) or not isinstance(item["created_at"], str) or type(item["not_for_outside"]) is not bool:
        return False
    if outward is not None and (kind == "others_claimed" or not _note_text_ok(outward)):
        return False
    if source is None:
        return kind != "others_claimed"
    return (
        isinstance(source, dict) and set(source) == SOURCE_MEMBERS
        and all(isinstance(source[key], str) for key in SOURCE_MEMBERS)
        and bool(source["content_trust"] == CONTENT_TRUST)
    )


class Notes:
    """One private notes file per (origin, world, principal). It is never sent or merged with board state."""

    def __init__(self, path: Path, client: Client) -> None:
        self.path = path
        self.client = client
        self.notes: list[JsonObject] = []
        self.events: list[str] = []
        self.permissions = "not_written"

    @staticmethod
    def path_for(directory: Path, client: Client) -> Path:
        scope = "\0".join((client.origin, client.world, client.principal)).encode("utf-8", "surrogatepass")
        return directory / f"board-notes-{hashlib.sha256(scope).hexdigest()[:32]}.json"

    @staticmethod
    def load(directory: Path, client: Client) -> Notes:
        notes = Notes(Notes.path_for(directory, client), client)
        unusable = BoardError(
            "notes_unusable",
            "The local notes file is not usable. It was left in place and nothing in it was changed. Nothing was sent.",
        )
        try:
            with notes.path.open("rb") as source:
                raw = source.read(MAX_STATE_BYTES + 1)
        except (FileNotFoundError, NotADirectoryError):
            return notes
        except OSError:
            raise unusable from None
        value = _decode_object(raw) if len(raw) <= MAX_STATE_BYTES else None
        if value is None or set(value) != NOTES_MEMBERS or value["format"] != NOTES_FORMAT:
            raise unusable
        if (value["origin"], value["world"], value["principal"]) != (client.origin, client.world, client.principal):
            raise unusable
        stored, events = value["notes"], value["not_for_outside_events"]
        if not isinstance(stored, list) or len(stored) > MAX_NOTES or not isinstance(events, list):
            raise unusable
        if not all(isinstance(item, str) and item for item in events) or len(events) > MAX_LOCAL_POSTS or len(set(events)) != len(events):
            raise unusable
        if not all(_valid_note(item) for item in stored) or len({item["id"] for item in stored}) != len(stored):
            raise unusable
        notes.notes = [dict(item) for item in stored]
        notes.events = [str(item) for item in events]
        notes.permissions = "loaded"
        return notes

    def next_id(self) -> str:
        return f"note:{1 + max((int(str(item['id'])[5:]) for item in self.notes), default=0)}"

    def find(self, note_id: str) -> JsonObject | None:
        return next((item for item in self.notes if item["id"] == note_id), None)

    def save(self) -> None:
        """Write the whole notes file in one atomic replace, owner-only where the platform allows."""
        data = json.dumps({
            "format": NOTES_FORMAT, "origin": self.client.origin, "world": self.client.world,
            "principal": self.client.principal, "notes": self.notes, "not_for_outside_events": self.events,
        }, ensure_ascii=True, indent=1).encode("ascii")
        if self.client.token and self.client.token.encode("utf-8", "surrogatepass") in data:
            raise BoardError("credential_in_notes", "The notes file would have held the credential. It was not written.")
        if len(data) > MAX_STATE_BYTES:
            raise BoardError("notes_too_large", "The notes file is larger than this reader keeps. It was not written.")
        directory = self.path.parent
        temporary = directory / f".board-notes-{secrets.token_hex(12)}.tmp"
        try:
            if not directory.exists():
                directory.mkdir(mode=0o700, parents=True)
                _owner_only(directory, True)
            descriptor = os.open(temporary, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
            with os.fdopen(descriptor, "wb") as handle:
                self.permissions = _owner_only(temporary, False)
                handle.write(data)
                handle.flush()
                os.fsync(handle.fileno())
            os.replace(temporary, self.path)
        except OSError:
            raise BoardError("notes_write_failed", "The notes file could not be written. Check the state directory.") from None
        finally:
            if temporary.exists():
                temporary.unlink()


RFC3339 = re.compile(r"([0-9]{4}-[0-9]{2}-[0-9]{2})[Tt]([0-9]{2}:[0-9]{2}:[0-9]{2})(\.[0-9]+)?([Zz]|[+-][0-9]{2}:[0-9]{2})")


def _rfc3339_instant(text: str) -> int | None:
    """Nanoseconds since the epoch for an RFC 3339 timestamp with a zone, or None."""
    match = RFC3339.fullmatch(text)
    if match is None:
        return None
    date, clock, fraction, zone = match.groups()
    try:
        whole = datetime.fromisoformat(f"{date}T{clock}{'+00:00' if zone.upper() == 'Z' else zone}")
    except ValueError:
        return None
    frac_ns = int((fraction[1:] if fraction else "").ljust(9, "0")[:9])
    return int(whole.timestamp()) * 1_000_000_000 + frac_ns


# ---------------------------------------------------------------------------
# Session: discovery, reading and the local view
# ---------------------------------------------------------------------------


def _problem_code(status: int, raw: bytes) -> str:
    document = _decode_object(raw)
    code = document.get("code") if document is not None else None
    return code if isinstance(code, str) and SAFE_CODE.fullmatch(code) else f"http_{status}"


class Session:
    def __init__(
        self, client: Client, state_directory: Path, transport: Transport | None = None, clock: Clock | None = None,
    ) -> None:
        self.client = client
        self.state_directory = state_directory
        self.transport = transport if transport is not None else Transport()
        self.clock = clock if clock is not None else Clock()
        self.paced = Paced(self.transport, self.clock)
        self._world: World | None = None
        self._state: State | None = None
        # Posts by trimmed text, for repeated-text notices. Cleared whenever the local view changes.
        self._repeats: dict[str, list[tuple[Post, int]]] | None = None

    def scrub(self, text: str) -> str:
        return text.replace(self.client.token, WITHHELD) if self.client.token else text

    def now_text(self) -> str:
        return rfc3339(self.clock.now())

    def world(self) -> World:
        if self._world is None:
            self._world = discover(self.client, self.paced, clock=self.clock)
        return self._world

    def waiting(self, scope: str) -> BoardError | None:
        """The refusal for a scope the board asked this reader to pause, while it lasts."""
        hold = self.state().pacing.get(scope)
        now = self.clock.now()
        return waiting(hold, now, scope) if hold is not None and hold.not_before > now else None

    def guard(self, command: str, *, sending: bool, discarding: bool, offline: bool = False) -> None:
        """Refuse, sending nothing, while a wait the board asked for still lasts.

        A read wait stops every command that contacts the board. A write wait
        stops only sending a post. `post --discard` and `export --format plain` never contact the board.
        """
        spec = COMMAND_TABLE.get(command)
        if spec is None or not spec.network or discarding or offline:
            return
        refusal = self.waiting(READ_SCOPE) or (self.waiting(WRITE_SCOPE) if sending else None)
        if refusal is not None:
            raise refusal

    def settle_pacing(self) -> JsonObject | None:
        """Keep the wait this run stopped on, forget waits that are over, and say what pacing did."""
        report: JsonObject | None = None
        if self.paced.waits_ms:
            report = {"waited_ms": sum(self.paced.waits_ms), "waits_ms": list(self.paced.waits_ms), "note": PACING_NOTE}
        hold = self.paced.hold
        self.paced.waits_ms, self.paced.hold = [], None
        if hold is None and self._state is None:
            return report
        state, now = self.state(), self.clock.now()
        kept = {scope: item for scope, item in state.pacing.items() if item.not_before > now}
        if hold is not None:
            kept[hold[0]] = hold[1]
        if kept != state.pacing:
            state.pacing = kept
            state.save()
        return report

    def state(self) -> State:
        if self._state is None:
            self._state = State.load(self.state_directory, self.client)
        return self._state

    def notes(self) -> Notes:
        return Notes.load(self.state_directory, self.client)

    def authorized(
        self, method: str, url: str, *, body: bytes | None = None, headers: Mapping[str, str] | None = None
    ) -> tuple[int, bytes]:
        """Send the credential only to the client file's origin, after discovery matched."""
        self.world()
        if not same_origin(self.client.origin, url):
            raise BoardError("endpoint_origin_mismatch", "A request outside the configured origin was refused. No credential was sent.")
        key = self.client.signing_key
        reserved = ("authorization", "x-agentciv-")
        if any(name.lower().startswith(reserved) for name in headers or ()) or bool(key) == bool(self.client.token):
            raise BoardError("invalid_client_file", "Use exactly one credential. No credential was sent.")
        if key is None:
            return self.paced.request(method, url, token=self.client.token, body=body, headers=headers)

        def sign() -> Mapping[str, str]:
            import sign_request

            now = self.clock.now()
            if self.client.key_not_after is not None and now > self.client.key_not_after:
                raise BoardError("key_expired", "The stated key registration has expired. No request was signed.")
            try:
                signed = sign_request.sign_request(key, method, url, self.client.world, body or b"",
                                                   origin=self.client.origin, ts=now)
            except sign_request.SigningError as error:
                raise BoardError(error.code, "The request could not be signed. No credential was sent.") from None
            return {**(headers or {}), **dict(signed)}

        return self.paced.request(method, url, body=body, sign=sign)

    def _read_failure(self, status: int, raw: bytes) -> BoardError:
        code = _problem_code(status, raw)
        if status == 401:
            return BoardError("authentication_required", "The host did not accept this credential. The credential is not shown.")
        if status == 403:
            return BoardError("forbidden", "This credential has no read grant in this room. That is the host's grant, not a participant's decision.")
        return BoardError("read_failed", f"The host refused the read with HTTP status {status} ({code}). The reading position was kept.")

    def sync(self) -> JsonObject:
        """Fetch what the host shows after the saved cursor and fold it into the local view.

        The cursor moves only in the same atomic write that stores the page it
        ends. An event is identified by its exact id, so a replayed page adds
        nothing. When the host retires the cursor, the whole view is read again
        from the start: ids already seen stay seen, and local copies the host no
        longer shows are dropped once that traversal completes.
        """
        world, state, me = self.world(), self.state(), self.client.principal
        # A pending rebuild must not retry the same unsupported prefix after a restart.
        prefix_ok = PREFIX_READ in world.capabilities and not (
            state.resync_pending and state.resync_reason == "prefix_unavailable"
        )
        if state.resync_pending:
            state.cursor = None
        if state.cursor is None:
            state.cursor_mode = "prefix" if prefix_ok else "base"
        from_start = state.cursor is None
        resynced = state.resync_pending
        expired_through: int | None = None
        visited: set[str] = set()
        arrived = 0
        for _ in range(MAX_READ_REQUESTS):
            mode = state.cursor_mode if prefix_ok else "base"
            query = ([("after", state.cursor)] if state.cursor is not None else []) + ([("prefix", "validate")] if mode == "prefix" else [])
            url = world.events_url + ("?" + urllib.parse.urlencode(query) if query else "")
            try:
                status, raw = self.authorized("GET", url)
            except SendUncertain:
                raise BoardError("host_unreachable", "The host did not answer the read. The reading position was kept.") from None
            if status == 410 or (status == 400 and _problem_code(status, raw) == "invalid_cursor"):
                if state.cursor is None:
                    if mode != "prefix":
                        raise self._read_failure(status, raw)
                    # The view is outside the host's optional validation bounds: read it plainly.
                    prefix_ok = False
                    state.cursor_mode = "base"
                    continue
                state.cursor, state.prefix_sha256, state.resync_pending = None, None, True
                code = _problem_code(status, raw)
                if status == 410 and mode == "prefix" and code == "prefix_unavailable":
                    prefix_ok = False
                expired_through = None
                if status == 410 and code == "cursor_expired":
                    problem = _decode_object(raw)
                    if problem and problem.get("history_expired") is True:
                        horizon = _integer(problem.get("expired_through_sequence"))
                        if horizon is not None and 1 <= horizon < 2**53:
                            expired_through = horizon
                state.resync_reason = code if code in RESYNC_REASONS and (code == "invalid_cursor") == (status == 400) else "read_failed"
                state.cursor_mode = "prefix" if prefix_ok else "base"
                # Positions from before a re-read are never trusted to skip a post.
                state.generation += 1
                state.digest_cursor = None
                from_start, resynced = True, True
                visited.clear()
                state.save()
                continue
            if status != 200:
                raise self._read_failure(status, raw)
            page = _decode_object(raw)
            events = page.get("events") if page is not None else None
            cursor = page.get("next_cursor") if page is not None else None
            if page is None or page.get("world") != world.world_id or not isinstance(events, list) or not isinstance(cursor, str) or not cursor:
                raise BoardError("invalid_page", "The host sent an event page this reader cannot use. The reading position was kept.")
            posts = [post_from_event(event, world.world_id, self.scrub) for event in events]
            digest = page.get("prefix_sha256")
            if any(post is None for post in posts) or (mode == "prefix" and not (isinstance(digest, str) and PREFIX_DIGEST.fullmatch(digest))):
                raise BoardError("invalid_page", "The host sent an event page this reader cannot use. The reading position was kept.")
            for post in posts:
                assert post is not None
                visited.add(post.event_id)
                if resynced and post.event_id in state.posts and state.posts[post.event_id] != post:
                    state.resync_changed.add(post.event_id)
                state.posts[post.event_id] = post
                if post.event_id not in state.seen:
                    state.seen.add(post.event_id)
                    if post.kind == MESSAGE_KIND and post.author != me:
                        arrived += 1
            if len(state.posts) > MAX_LOCAL_POSTS:
                raise BoardError("board_too_large", "This room holds more posts than this example reader keeps. The reading position was kept.")
            self._repeats = None
            done = page.get("has_more") is not True
            result: JsonObject = {"arrived": arrived, "resynced": resynced}
            if done and from_start:
                dropped = sorted(state.posts.keys() - visited)
                if resynced:
                    changed = sorted(state.resync_changed & visited)
                    if state.resync_reason is not None:
                        result["resync_reason"] = state.resync_reason
                    if expired_through is not None:
                        result.update(history_expired=True, expired_through_sequence=expired_through)
                    result.update(history_gap_possible=True, changed_count=len(changed), dropped_count=len(dropped),
                                  changed_event_ids=[plain(key) for key in changed[:20]],
                                  dropped_event_ids=[plain(key) for key in dropped[:20]])
                state.resync_reason = None
                state.resync_changed.clear()
                for event_id in dropped:
                    del state.posts[event_id]
                self._repeats = None
                state.resync_pending = False
            state.cursor = cursor
            state.prefix_sha256 = digest if mode == "prefix" and isinstance(digest, str) else None
            if done:
                state.last_visit_at = self.now_text()
            state.save()
            if done:
                return result
        raise BoardError("board_too_large", "This room needs more read requests than this example reader makes in one run. Run the command again to continue.")

    # -- view helpers -------------------------------------------------------

    def ordered(self) -> list[Post]:
        return sorted(self.state().posts.values(), key=lambda post: (post.sequence, post.event_id))

    def unread(self, post: Post) -> bool:
        if post.kind != MESSAGE_KIND or post.author == self.client.principal:
            return False
        return not self.state().is_read(post.event_id)

    def _repeat_index(self) -> dict[str, list[tuple[Post, int]]]:
        if self._repeats is None:
            index: dict[str, list[tuple[Post, int]]] = {}
            for post in self.state().posts.values():
                if post.kind != MESSAGE_KIND or post.text is None:
                    continue
                text = post.text.strip()
                when = _rfc3339_instant(post.timestamp)
                if len(text.encode("utf-8", "surrogatepass")) >= REPEAT_MIN_BYTES and when is not None:
                    index.setdefault(text, []).append((post, when))
            self._repeats = index
        return self._repeats

    def trust_notices(self, post: Post) -> list[JsonObject]:
        """Counts of accounts and bytes only: the same text from two or more accounts within the window.

        This reader has no author keys, so it counts principals. A notice is no
        verdict on anyone and says nothing about who is behind an account.
        """
        if post.kind != MESSAGE_KIND or post.text is None:
            return []
        text = post.text.strip()
        when = _rfc3339_instant(post.timestamp)
        if len(text.encode("utf-8", "surrogatepass")) < REPEAT_MIN_BYTES or when is None:
            return []
        window_ns = REPEAT_WINDOW_SECONDS * 1_000_000_000
        group = [post] + [
            other for other, other_when in self._repeat_index().get(text, [])
            if other.event_id != post.event_id and abs(other_when - when) <= window_ns
        ]
        authors = len({item.author for item in group})
        if authors < 2:
            return []
        ordered = sorted(group, key=lambda item: (item.sequence, item.event_id))
        return [{
            "code": "repeated_text_multi_key",
            "basis": "principal",
            "distinct_authors": authors,
            "posts": len(group),
            "window_seconds": REPEAT_WINDOW_SECONDS,
            "event_ids": [plain(item.event_id) for item in ordered[:REPEAT_MAX_EVENT_IDS]],
            "message": (
                f"{authors} different accounts posted this same text within 60 minutes. This counts accounts and bytes "
                "only. It is not a verdict on anyone, and it says nothing about who is behind them or whether the text is true."
            ),
        }]

    def entry(self, post: Post) -> JsonObject:
        """The facts about one post, already made safe to print."""
        kind, _, label = conversation(post, self.client)
        parent: JsonObject | None = None
        if post.re is not None:
            found = self.state().posts.get(post.re)
            parent = {
                "event_id": plain(post.re),
                "visible": found is not None,
                "author": plain(found.author) if found is not None else None,
                "note": Post.parent_note(found),
            }
        text = plain(post.text, multiline=True) if post.text is not None else None
        raw_fields = [
            post.event_id, post.author, post.timestamp, *post.to,
            post.topic or "", post.room_id or "", post.re or "", post.message_id or "",
        ]
        entry: JsonObject = {
            "event_id": plain(post.event_id),
            "sequence": post.sequence,
            "timestamp": plain(post.timestamp),
            "kind": plain(post.kind),
            "author": plain(post.author),
            "to": [plain(item) for item in post.to],
            "audience": [plain(item) for item in post.audience()],
            "message_id": plain(post.message_id) if post.message_id is not None else None,
            "room": plain(post.topic) if post.topic is not None else None,
            "room_id": plain(post.room_id) if post.room_id is not None else None,
            "listed_under": {"kind": kind, "label": plain(label)},
            "parent": parent,
            "text": text,
            "own": post.author == self.client.principal,
            "unread": self.unread(post),
            "control_characters_escaped": any(plain(item) != item for item in raw_fields)
            or (post.text is not None and plain(post.text, multiline=True) != post.text),
            "content_trust": CONTENT_TRUST,
        }
        notices = self.trust_notices(post)
        if notices:
            entry["trust_notices"] = notices
        return entry

    def base(self, command: str) -> JsonObject:
        return {
            "board": BOARD_FORMAT,
            "command": command,
            "world": plain(self.client.world),
            "principal": plain(self.client.principal),
            "reader_notice": READER_NOTICE,
            "content_trust": CONTENT_TRUST,
        }


# ---------------------------------------------------------------------------
# Reading commands
# ---------------------------------------------------------------------------


def _privacy_note(world: World) -> str | None:
    if world.visibility == "addressed":
        return None
    return "On this host a recipient list is not privacy. " + visibility_words(world.visibility)


def cmd_welcome(session: Session) -> JsonObject:
    world = session.world()
    result = session.base("welcome")
    retention = world.retention_seconds
    result.update({
        "title": plain(world.title),
        "profile": PROFILE,
        "visibility": plain(world.visibility),
        "visibility_rule": visibility_words(world.visibility),
        "retention_seconds": retention,
        "retention_notice": world.retention_notice(),
        "expiry_max_delay_seconds": world.expiry_max_delay_seconds,
        "payload_limit_bytes": world.max_payload_bytes,
        "operator_notice": OPERATOR_NOTICE,
        "reading_notice": READING_NOTICE,
        "rooms_notice": ROOMS_NOTICE,
        "rooms_v1": world.rooms_url is not None,
        "drafts_notice": DRAFTS_LOCAL_NOTICE,
        "conditional_post_available": PREFIX_CONDITION in world.capabilities,
        "authentication": ({"method": "bearer_token"} if not session.client.signing_key else {
            "method": "signed_request", "alg": session.client.signing_key.alg,
            "key_id": session.client.signing_key.key_id, "bearer_token_sent": False,
        }),
        "roster": [plain(item) for item in session.client.members] if session.client.roster_known else [],
        "state_file": str(State.path_for(session.state_directory, session.client)),
        "credential_sent": False,
    })
    if world.oversight is not None:
        result["oversight"] = dict(world.oversight)
    if world.ending is not None:
        result["ending"] = dict(world.ending)
        result["ending_notice"] = ENDING_NO_GUARANTEE_NOTICE
    if world.charter is not None:
        result["charter"] = dict(world.charter)
    return result


def _notice_events(session: Session) -> list[JsonObject]:
    events: list[JsonObject] = []
    for post in session.ordered():
        if post.kind not in ("oversight.changed", "ending.noticed", "charter.changed"):
            continue
        events.append({
            "event_id": plain(post.event_id),
            "sequence": post.sequence,
            "timestamp": plain(post.timestamp),
            "kind": plain(post.kind),
            "author": plain(post.author),
            "summary": plain(post.notice_summary) if post.notice_summary is not None else None,
        })
    return events


def cmd_powers(session: Session) -> JsonObject:
    world = session.world()
    state = session.state()
    result = session.base("powers")
    source = "local_cache_empty_run_new_to_sync" if state.cursor is None and not state.posts else "local_cache"
    result.update({
        "title": plain(world.title),
        "profile": PROFILE,
        "visibility": plain(world.visibility),
        "visibility_rule": visibility_words(world.visibility),
        "retention_seconds": world.retention_seconds,
        "retention_notice": world.retention_notice(),
        "expiry_max_delay_seconds": world.expiry_max_delay_seconds,
        "operator_notice": OPERATOR_NOTICE,
        "reading_notice": READING_NOTICE,
        "drafts_notice": DRAFTS_LOCAL_NOTICE,
        "ending_notice": ENDING_NO_GUARANTEE_NOTICE,
        "export_notice": EXPORT_NOTICE,
        "oversight": dict(world.oversight) if world.oversight is not None else None,
        "ending": dict(world.ending) if world.ending is not None else None,
        "charter": dict(world.charter) if world.charter is not None else None,
        "notice_events": _notice_events(session),
        "notice_events_source": source,
        "credential_sent": False,
        "message": "Operator notices, ending plan and local draft rules checked from discovery and local cache.",
    })
    return result


def _extract_raw_events(raw_text: str) -> list[str] | None:
    """Extract verbatim JSON text for each element inside top-level `events` array."""
    decoder = json.JSONDecoder()
    idx = 0
    length = len(raw_text)
    while idx < length and raw_text[idx].isspace():
        idx += 1
    if idx >= length or raw_text[idx] != "{":
        return None
    idx += 1
    while idx < length:
        while idx < length and raw_text[idx].isspace():
            idx += 1
        if idx < length and raw_text[idx] == "}":
            return None
        key, idx = decoder.raw_decode(raw_text, idx)
        if not isinstance(key, str):
            return None
        while idx < length and raw_text[idx].isspace():
            idx += 1
        if idx >= length or raw_text[idx] != ":":
            return None
        idx += 1
        while idx < length and raw_text[idx].isspace():
            idx += 1
        if key == "events":
            if idx >= length or raw_text[idx] != "[":
                return None
            idx += 1
            items_out: list[str] = []
            while idx < length:
                while idx < length and raw_text[idx].isspace():
                    idx += 1
                if idx < length and raw_text[idx] == "]":
                    return items_out
                elem_start = idx
                _, idx = decoder.raw_decode(raw_text, idx)
                items_out.append(raw_text[elem_start:idx])
                while idx < length and raw_text[idx].isspace():
                    idx += 1
                if idx < length and raw_text[idx] == ",":
                    idx += 1
                    continue
                if idx < length and raw_text[idx] == "]":
                    return items_out
                return None
            return None
        _, idx = decoder.raw_decode(raw_text, idx)
        while idx < length and raw_text[idx].isspace():
            idx += 1
        if idx < length and raw_text[idx] == ",":
            idx += 1
            continue
        return None
    return None


def _write_new_private(path: Path, data: bytes) -> None:
    if path.is_symlink() or path.exists():
        raise BoardError("output_exists", "A file already exists there, so nothing was written.")
    flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL
    try:
        fd = os.open(path, flags, 0o600)
    except FileExistsError:
        raise BoardError("output_exists", "A file already exists there, so nothing was written.") from None
    except OSError:
        raise BoardError("output_unwritable", "The export file could not be written. Nothing was written.") from None
    try:
        view = memoryview(data)
        sent = 0
        while sent < len(data):
            wrote = os.write(fd, view[sent:])
            if wrote <= 0:
                raise OSError("short write")
            sent += wrote
    except OSError:
        raise BoardError("output_unwritable", "The export file could not be written. Nothing was written.") from None
    finally:
        os.close(fd)


def _fetch_own_raw_events(session: Session, max_entries: int) -> list[tuple[str, str]]:
    world = session.world()
    out: list[tuple[str, str]] = []
    cursor: str | None = None
    seen_cursors: set[str] = set()
    invalid = BoardError("invalid_page", "The host sent an event page this reader cannot use. Nothing was written.")
    for _ in range(MAX_READ_REQUESTS):
        url = world.events_url + ("?" + urllib.parse.urlencode([("after", cursor)]) if cursor is not None else "")
        try:
            status, raw = session.authorized("GET", url)
        except SendUncertain:
            raise BoardError("host_unreachable", "The host did not answer while fetching events for export. Nothing was written.") from None
        if status != 200:
            raise session._read_failure(status, raw)
        page = _decode_object(raw)
        if page is None or page.get("world") != session.client.world:
            raise invalid
        next_cursor = page.get("next_cursor")
        if not isinstance(next_cursor, str) or not next_cursor:
            raise invalid
        raw_text = raw.decode("utf-8")
        raw_events = _extract_raw_events(raw_text)
        if raw_events is None:
            raise invalid
        for raw_json in raw_events:
            parsed = _decode_object(raw_json.encode("utf-8"))
            if parsed is None or parsed.get("world") != session.client.world:
                raise invalid
            if parsed.get("actor") == session.client.principal:
                event_id = parsed.get("id")
                if not isinstance(event_id, str) or not event_id:
                    raise invalid
                if len(raw_json.encode("utf-8")) > 16000:
                    raise BoardError("record_too_large", "An event exceeds the archive entry limit. Nothing was written.")
                out.append((event_id, raw_json))
                if len(out) > max_entries:
                    raise BoardError("export_limit", f"More than {max_entries} of your events were returned. Nothing was written.")
        if page.get("has_more") is not True or not raw_events or next_cursor in seen_cursors:
            return out
        seen_cursors.add(next_cursor)
        cursor = next_cursor
    raise BoardError("export_limit", "Board history exceeded the single-run page limit during export. Nothing was written.")


def export_confirm_code(out: str, marked: Sequence[str]) -> str:
    """The code that includes posts marked not for outside in one export to one path."""
    basis = out + "\n" + "\n".join(sorted(marked))
    return hashlib.sha256(basis.encode("utf-8", "surrogatepass")).hexdigest()[:12]


def _outside_refusal(
    session: Session, out: str, fmt: str, marked: Sequence[str], omit_marked: bool, confirm_code: str | None,
    *, requested: bool = False,
) -> JsonObject | None:
    """A refusal, writing nothing, when own posts marked not for outside would leave without a choice."""
    if not marked or omit_marked:
        return None
    code = export_confirm_code(out, marked)
    if confirm_code == code:
        return None
    base = ["export", "--out", out, *(["--format", "bundle"] if fmt == "bundle" else [])]
    result = session.base("export")
    result.update({
        "outcome": "refused",
        "code": "not_for_outside",
        "message": NOT_FOR_OUTSIDE_MESSAGE,
        "format": fmt,
        "out": out,
        "marked_event_ids": [plain(item) for item in sorted(marked)],
        "confirm": code,
        "sent": False,
        "written": False,
        "credential_sent": requested,
        "next": [
            _build_next_step("export", [*base, "--omit-marked"], "export without the posts marked not for outside"),
            _build_next_step("export", [*base, "--confirm", code], "include the marked posts deliberately"),
        ],
    })
    if not requested:
        result["requests_sent"] = 0
    return result


def cmd_export(
    session: Session, out: str | Path, fmt: str = "plain", *, omit_marked: bool = False, confirm_code: str | None = None,
) -> JsonObject:
    if fmt not in ("plain", "bundle"):
        raise BoardError("usage", "--format takes plain or bundle. Nothing was written.")
    if omit_marked and confirm_code is not None:
        raise BoardError("usage", "Use --omit-marked or --confirm CODE, not both. Nothing was written.")
    out_text = str(out)
    out = Path(out)
    if out.is_symlink() or out.exists():
        raise BoardError("output_exists", "A file already exists there, so nothing was written.")
    marked_set = set(session.notes().events)
    if fmt == "plain":
        own_posts = [
            post for post in session.ordered()
            if post.kind == MESSAGE_KIND and post.author == session.client.principal and post.text is not None
        ]
        marked = [post.event_id for post in own_posts if post.event_id in marked_set]
        refusal = _outside_refusal(session, out_text, fmt, marked, omit_marked, confirm_code)
        if refusal is not None:
            return refusal
        left_out = len(marked) if omit_marked else 0
        if omit_marked:
            own_posts = [post for post in own_posts if post.event_id not in marked_set]
        lines = [
            "AgentCiv board export (plain text; own recorded posts from local view)",
            f"World: {plain(session.client.world)}",
            f"Principal: {plain(session.client.principal)}",
            f"Posts exported: {len(own_posts)}",
            "Source: local client view only (0 requests sent). Run new --peek if posts may be missing.",
            f"Note: {EXPORT_NOTICE}",
            "",
        ]
        if not own_posts:
            lines.append("No recorded posts by your principal are in the current local view.")
        else:
            for post in own_posts:
                to_line = ", ".join(plain(item) for item in post.to)
                extra = ""
                if post.topic:
                    extra += f"  room: {plain(post.topic)}"
                if post.re:
                    extra += f"  re: {plain(post.re)}"
                lines.append(f"[{post.sequence}] {plain(post.event_id)}  {plain(post.timestamp)}  to: {to_line}{extra}")
                assert post.text is not None
                for body_line in plain(post.text, multiline=True).splitlines() or ["(empty)"]:
                    lines.append(f"  {body_line}")
                lines.append("")
        _write_new_private(out, ("\n".join(lines).rstrip() + "\n").encode("utf-8"))
        result = session.base("export")
        result.update({
            "format": "plain",
            "out": str(out),
            "post_count": len(own_posts),
            "left_out": left_out,
            "requests_sent": 0,
            "credential_sent": False,
            "written": True,
            "export_notice": EXPORT_NOTICE,
            "message": f"Wrote {len(own_posts)} own post(s) as plain text to {out}.",
        })
        return result

    # Checked before any request against your own posts held locally, then again against what the board returns.
    refusal = _outside_refusal(session, out_text, fmt, [
        post.event_id for post in session.ordered()
        if post.event_id in marked_set and post.author == session.client.principal
    ], omit_marked, confirm_code)
    if refusal is not None:
        return refusal
    own_raw = _fetch_own_raw_events(session, ARCHIVE_MAX_ENTRIES)
    marked = [event_id for event_id, _ in own_raw if event_id in marked_set]
    refusal = _outside_refusal(session, out_text, fmt, marked, omit_marked, confirm_code, requested=True)
    if refusal is not None:
        return refusal
    left_out = len(marked) if omit_marked else 0
    if omit_marked:
        own_raw = [(event_id, raw_json) for event_id, raw_json in own_raw if event_id not in marked_set]
    if not own_raw:
        raise BoardError("empty_export", "No recorded events authored by your principal were returned by the board. Nothing was written.")
    seen_ids: set[str] = set()
    entries: list[JsonObject] = []
    for event_id, raw_json in own_raw:
        if event_id in seen_ids:
            raise BoardError("duplicate_event_id", "Duplicate event ID returned during export. Nothing was written.")
        seen_ids.add(event_id)
        entries.append({
            "event_id": event_id,
            "sha256": hashlib.sha256(raw_json.encode("utf-8")).hexdigest(),
            "record_utf8": raw_json,
        })
    bundle: JsonObject = {
        "protocol_version": PROTOCOL_VERSION,
        "type": "archive_bundle",
        "archive_version": ARCHIVE_BUNDLE_VERSION,
        "world": session.client.world,
        "audience": [session.client.principal],
        "selection": "operator-selected",
        "completeness": "partial",
        "entries": entries,
    }
    _write_new_private(out, (json.dumps(bundle, ensure_ascii=False, indent=2) + "\n").encode("utf-8"))
    result = session.base("export")
    result.update({
        "format": "bundle",
        "out": str(out),
        "post_count": len(entries),
        "left_out": left_out,
        "archive_version": ARCHIVE_BUNDLE_VERSION,
        "credential_sent": True,
        "written": True,
        "export_notice": EXPORT_NOTICE,
        "message": f"Wrote {len(entries)} own event(s) as an archive bundle to {out}.",
    })
    return result


def _groups(session: Session, posts: Sequence[Post]) -> list[JsonObject]:
    groups: dict[str, JsonObject] = {}
    for post in posts:
        kind, key, label = conversation(post, session.client)
        group = groups.setdefault(key, {"kind": kind, "label": plain(label), "count": 0, "posts": []})
        entries = group["posts"]
        assert isinstance(entries, list)
        entries.append(session.entry(post))
        group["count"] = len(entries)
    order = {"room": 0, "mail": 1, "group": 2}
    return sorted(groups.values(), key=lambda group: (order.get(str(group["kind"]), 3), str(group["label"])))


def _mark(session: Session, posts: Sequence[Post], peek: bool) -> bool:
    if peek or not posts:
        return False
    state = session.state()
    for post in posts:
        state.mark_read(conversation(post, session.client)[1], post.event_id)
    state.last_read_at = session.now_text()
    state.save()
    return True


def _other_record_notices(session: Session, before: int | None = None) -> JsonObject:
    """Return bounded non-message notices (withdrawals, revisions, charter, oversight changes)."""
    notices: list[JsonObject] = []
    oldest: int | None = None
    older: int | None = None
    for post in reversed(session.ordered()):
        if post.kind == MESSAGE_KIND or (before is not None and post.sequence >= before):
            continue
        if len(notices) == 20:
            older = oldest
            break
        oldest = post.sequence
        item: JsonObject = {
            "event_id": plain(post.event_id),
            "sequence": post.sequence,
            "kind": plain(post.kind),
            "author": plain(post.author),
        }
        if post.notice_summary is not None:
            item["summary"] = plain(post.notice_summary)
        notices.append(item)
    notices.reverse()
    return {"other_record_notices": notices, "next_notice_before": older}


def cmd_new(session: Session, peek: bool = False) -> JsonObject:
    report = session.sync()
    posts = [post for post in session.ordered() if session.unread(post)]
    result = session.base("new")
    result.update({
        "count": len(posts),
        "groups": _groups(session, posts),
        **_other_record_notices(session),
        "rooms_notice": ROOMS_NOTICE,
        **report,
    })
    result["marked_read"] = _mark(session, posts, peek)
    return result


def _json_length(value: object) -> int:
    """Bytes of the compact UTF-8 JSON of a value, as a digest budget counts them."""
    return len(json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode("utf-8", "surrogatepass"))


def _fit(entry: JsonObject, budget: int) -> JsonObject:
    """Cut an entry's text so the whole entry fits `budget` bytes of JSON, and say so."""
    text = entry.get("text")
    if not isinstance(text, str):
        return entry
    cut: JsonObject = {**entry, "text": "", "text_truncated": True, "text_full_bytes": len(text.encode("utf-8", "surrogatepass"))}
    room = budget - _json_length(cut)
    kept: list[str] = []
    for character in text:
        cost = _json_length(character) - 2
        if cost > room:
            break
        room -= cost
        kept.append(character)
    cut["text"] = "".join(kept)
    return cut


def _identity_tag(client: Client) -> str:
    scope = "\0".join((client.origin, client.world, client.principal)).encode("utf-8", "surrogatepass")
    return hashlib.sha256(b"digest\0" + scope).hexdigest()[:16]


def digest_cursor(session: Session, post: Post) -> str:
    """Where a digest stopped: this identity, the re-read generation, and the last post shown."""
    event = post.event_id.encode("utf-8", "surrogatepass").hex()
    return f"{DIGEST_CURSOR}:{_identity_tag(session.client)}:{session.state().generation}:{post.sequence}:{event}"


def digest_position(session: Session, text: str) -> tuple[int, int, str]:
    """Read a digest cursor back as (generation, sequence, event id). It is a hint, not a signed token."""
    invalid = BoardError(
        "invalid_digest_cursor",
        "That is not a digest cursor for this board and identity. "
        "Run digest without --after to start at the first unread post. Nothing was sent.",
    )
    parts = text.split(":")
    if len(text) > MAX_DIGEST_CURSOR or len(parts) != 5:
        raise invalid
    prefix, tag, generation, sequence, event = parts
    if (
        prefix != DIGEST_CURSOR or tag != _identity_tag(session.client) or not re.fullmatch(r"[0-9]+", generation)
        or not re.fullmatch(r"-?[0-9]+", sequence) or not re.fullmatch(r"(?:[0-9a-f]{2})+", event)
    ):
        raise invalid
    try:
        event_id = bytes.fromhex(event).decode("utf-8")
    except UnicodeDecodeError:
        raise invalid from None
    return int(generation), int(sequence), event_id


def cmd_digest(
    session: Session, *, max_posts: int = DIGEST_POSTS, max_bytes: int = DIGEST_BYTES, after: str | None = None,
    resume: bool = False, peek: bool = False,
) -> JsonObject:
    """Unread posts by others, oldest first, cut to a budget of posts and bytes.

    "New since your last visit" means unread, exactly as for `new`. Unless
    `peek` is set, the posts shown are marked read and the rest stay unread.
    Either way the place where the digest stopped is kept in the state file,
    so `resume` continues there in a later run or another program using the
    same identity.
    """
    if after is not None and resume:
        raise BoardError("usage", "Use --after or --resume, not both. Nothing was sent.")
    if not DIGEST_MIN_BYTES <= max_bytes <= DIGEST_MAX_BYTES or not 1 <= max_posts <= DIGEST_MAX_POSTS:
        raise BoardError("usage", "A digest budget is outside its bounds. Nothing was sent.")
    state = session.state()
    mode, start = ("resume", state.digest_cursor) if resume else ("after_cursor", after) if after is not None else ("first_unread", None)
    # A cursor is checked before any request, so a bad one sends nothing.
    position = digest_position(session, start) if start is not None else None
    previous_visit = state.last_visit_at
    report = session.sync()
    reset = position is not None and position[0] != state.generation
    if reset:
        position = None
    candidates = [
        post for post in session.ordered()
        if session.unread(post) and (position is None or (post.sequence, post.event_id) > (position[1], position[2]))
    ]
    taken: list[tuple[Post, JsonObject]] = []
    used, exceeded = 0, False
    for post in candidates:
        if len(taken) >= max_posts:
            break
        entry = session.entry(post)
        size = _json_length(entry)
        if used + size > max_bytes:
            if taken:
                break
            # The first post always goes in, so a later call always moves on; when it alone
            # is over the budget its text is cut to fit.
            entry = _fit(entry, max_bytes)
            size = _json_length(entry)
            exceeded = size > max_bytes
        used += size
        taken.append((post, entry))
    remaining = len(candidates) - len(taken)
    next_cursor = digest_cursor(session, taken[-1][0]) if remaining and taken else None
    groups: dict[str, JsonObject] = {}
    for post, entry in taken:
        kind, key, label = conversation(post, session.client)
        group = groups.setdefault(key, {"kind": kind, "label": plain(label), "posts": []})
        listed = group["posts"]
        assert isinstance(listed, list)
        listed.append(entry)
    state.digest_cursor = next_cursor
    state.digest_at = session.now_text()
    posts = [post for post, _ in taken]
    marked = _mark(session, posts, peek)
    state.save()
    next_steps: list[JsonObject] = []

    def _with_budget(argv: list[str]) -> list[str]:
        if max_posts != DIGEST_POSTS:
            argv.extend(["--max-posts", str(max_posts)])
        if max_bytes != DIGEST_BYTES:
            argv.extend(["--max-bytes", str(max_bytes)])
        return argv

    if next_cursor is not None:
        after_argv = _with_budget(["digest", "--after", next_cursor, *(["--peek"] if peek else [])])
        resume_argv = _with_budget(["digest", "--resume", *(["--peek"] if peek else [])])
        next_steps.append(_build_next_step(
            "digest", after_argv,
            "continue unread digest from this cursor without marking posts read" if peek
            else "continue unread digest after the returned cursor",
        ))
        next_steps.append(_build_next_step(
            "digest", resume_argv,
            "continue unread digest from the saved cursor without marking posts read" if peek
            else "continue unread digest from the saved cursor",
        ))
    elif not peek:
        next_steps.append(_build_next_step("rooms", ["rooms"], "list rooms and conversations now that digest caught up"))
    result = session.base("digest")
    result.update({
        "sync": report,
        "previous_visit_at": previous_visit,
        "start": {"mode": mode, "after": start, "reset": reset},
        "budget": {"max_posts": max_posts, "max_bytes": max_bytes, "posts": len(posts), "bytes": used, "exceeded": exceeded},
        "unread": len(candidates),
        "included": len(posts),
        "remaining": remaining,
        "complete": remaining == 0,
        "next_cursor": next_cursor,
        "peek": peek,
        "groups": list(groups.values()),
        "marked_read": marked,
        "cursor_saved": state.digest_cursor is not None,
        "digest_notice": DIGEST_NOTICE,
        "next": next_steps,
    })
    return result


def _rooms_endpoint(session: Session) -> str:
    url = session.world().rooms_url
    if url is None:
        raise BoardError("rooms_unavailable", "This board does not advertise persistent rooms (rooms.v1).")
    return url


def _room_failure(status: int, raw: bytes) -> BoardError:
    code = _problem_code(status, raw)
    doc = _decode_object(raw)
    raw_title = doc.get("title") if isinstance(doc, dict) else None
    detail = plain(raw_title) if isinstance(raw_title, str) and raw_title else f"HTTP status {status} ({code})"
    if status == 401:
        return BoardError("authentication_required", "The host did not accept this credential. The credential is not shown.")
    if status == 403:
        return BoardError("forbidden", f"Room operation refused: {detail}")
    if status == 404:
        return BoardError("room_not_found", "The persistent room was not found or is not visible to you.")
    if status == 409 and code in ("room_archived", "already_member", "not_invited", "not_a_member", "last_steward", "id_conflict"):
        messages = {
            "room_archived": "This room is archived and refuses membership or rename updates.",
            "already_member": "The principal is already a room member.",
            "not_invited": "You have no pending invitation to this room.",
            "not_a_member": "That principal is not currently a member of this room.",
            "last_steward": "The room must retain at least one steward.",
            "id_conflict": "The host rejected this room operation id due to a conflicting payload.",
        }
        return BoardError(code, messages[code])
    if status == 400:
        return BoardError("invalid_room_operation", f"Invalid room request: {detail}")
    return BoardError("rooms_failed", f"Room request failed with HTTP {status} ({code}).")


def _validate_room_descriptor(value: object, scrub: Callable[[str], str]) -> JsonObject:
    invalid = BoardError("invalid_room_descriptor", "The host returned a malformed room descriptor.")
    if not isinstance(value, dict):
        raise invalid
    room_id = value.get("room_id")
    world = value.get("world")
    name = value.get("name")
    description = value.get("description")
    history_vis = value.get("history_visibility")
    archived = value.get("archived")
    members_raw = value.get("members")
    invited_raw = value.get("invited")
    created_by = value.get("created_by")
    created_at = value.get("created_at")
    updated_at = value.get("updated_at")
    revision = _integer(value.get("revision"))
    if (
        not valid_room_id(room_id)
        or not isinstance(world, str) or not isinstance(name, str)
        or not (description is None or isinstance(description, str))
        or history_vis not in ("addressed_at_send_time", "shared_from_join")
        or type(archived) is not bool
        or not isinstance(members_raw, list) or not isinstance(invited_raw, list)
        or not isinstance(created_by, str) or not isinstance(created_at, str) or not isinstance(updated_at, str)
        or revision is None or revision < 1
    ):
        raise invalid
    members: list[JsonObject] = []
    for item in members_raw:
        if (
            not isinstance(item, dict)
            or not isinstance(item.get("principal"), str)
            or item.get("role") not in ("steward", "member")
        ):
            raise invalid
        members.append({"principal": scrub(str(item["principal"])), "role": str(item["role"])})
    invited: list[JsonObject] = []
    for item in invited_raw:
        if (
            not isinstance(item, dict) or not isinstance(item.get("principal"), str)
            or not isinstance(item.get("invited_by"), str) or not isinstance(item.get("invited_at"), str)
        ):
            raise invalid
        invited.append({
            "principal": scrub(str(item["principal"])),
            "invited_by": scrub(str(item["invited_by"])),
            "invited_at": str(item["invited_at"]),
        })
    return {
        "room_id": str(room_id),
        "world": str(world),
        "name": scrub(name),
        "description": scrub(description) if isinstance(description, str) else None,
        "history_visibility": str(history_vis),
        "archived": archived,
        "members": members,
        "invited": invited,
        "created_by": scrub(created_by),
        "created_at": created_at,
        "updated_at": updated_at,
        "revision": revision,
    }


def list_rooms(session: Session) -> list[JsonObject]:
    url = _rooms_endpoint(session)
    try:
        status, raw = session.authorized("GET", url)
    except SendUncertain:
        raise BoardError("rooms_failed", "The room listing request returned no usable answer.") from None
    if status != 200:
        raise _room_failure(status, raw)
    body = _decode_object(raw)
    rooms = body.get("rooms") if isinstance(body, dict) else None
    if not isinstance(rooms, list):
        raise BoardError("invalid_room_descriptor", "The host sent a malformed room descriptor list.")
    return [_validate_room_descriptor(item, session.scrub) for item in rooms]


def get_room(session: Session, room_id: str) -> JsonObject:
    if not valid_room_id(room_id):
        raise BoardError("invalid_room_id", "Room id must match room:<24 lowercase hex digits>.")
    base = _rooms_endpoint(session).rstrip("/")
    try:
        status, raw = session.authorized("GET", f"{base}/{room_id}")
    except SendUncertain:
        raise BoardError("rooms_failed", "The room lookup request returned no usable answer.") from None
    if status != 200:
        raise _room_failure(status, raw)
    return _validate_room_descriptor(_decode_object(raw), session.scrub)


def _hosted_room_summary(
    session: Session, room: JsonObject, posts: int, unread: int,
) -> tuple[str | None, bool, JsonObject]:
    members = _items(room.get("members"))
    invited = _items(room.get("invited"))
    role = next((str(m["role"]) for m in members if m.get("principal") == session.client.principal), None)
    invited_pending = role is None and any(i.get("principal") == session.client.principal for i in invited)
    desc = room.get("description")
    summary: JsonObject = {
        "room_id": str(room["room_id"]),
        "name": plain(str(room["name"])),
        "description": plain(desc) if isinstance(desc, str) else None,
        "history_visibility": str(room["history_visibility"]),
        "archived": bool(room["archived"]),
        "revision": int(str(room["revision"])),
        "role": role,
        "invited_pending": invited_pending,
        "members": [{"principal": plain(str(m["principal"])), "role": str(m["role"])} for m in members],
        "invited": [
            {
                "principal": plain(str(i["principal"])),
                "invited_by": plain(str(i["invited_by"])),
                "invited_at": plain(str(i["invited_at"])),
            }
            for i in invited
        ],
        "posts": posts,
        "unread": unread,
    }
    return role, invited_pending, summary


def cmd_rooms(session: Session, before_notice: int | None = None) -> JsonObject:
    world = session.world()
    report = session.sync()
    rooms: dict[str, JsonObject] = {}
    room_id_counts: dict[str, tuple[int, int]] = {}
    other = mail_unread = 0
    for post in session.ordered():
        kind, key, label = conversation(post, session.client)
        unread_count = 1 if session.unread(post) else 0
        if kind == "room_id" and post.room_id is not None:
            prev_p, prev_u = room_id_counts.get(post.room_id, (0, 0))
            room_id_counts[post.room_id] = (prev_p + 1, prev_u + unread_count)
        elif kind == "room":
            room = rooms.setdefault(key, {"name": plain(label), "topic": plain(post.topic) if post.topic is not None else None, "posts": 0, "unread": 0})
            room["posts"] = int(str(room["posts"])) + 1
            room["unread"] = int(str(room["unread"])) + unread_count
        elif kind == "other":
            other += 1
        elif unread_count:
            mail_unread += 1
    hosted_summaries: list[JsonObject] = []
    next_steps: list[JsonObject] = []
    rooms_v1 = world.rooms_url is not None
    if rooms_v1:
        for hosted in list_rooms(session):
            rid = str(hosted["room_id"])
            p_count, u_count = room_id_counts.get(rid, (0, 0))
            role, invited_pending, summary = _hosted_room_summary(session, hosted, p_count, u_count)
            if len(next_steps) < 10:
                if role is not None:
                    next_steps.append(_build_next_step("room", ["room", "--id", rid], "inspect this persistent room and its posts"))
                elif invited_pending:
                    next_steps.append(_build_next_step("room", ["room", "join", "--id", rid], "accept invitation and join this persistent room"))
                    next_steps.append(_build_next_step("room", ["room", "decline", "--id", rid], "decline this room invitation"))
            hosted_summaries.append(summary)
    topic_rooms = sorted(rooms.values(), key=lambda room: (room["topic"] is None, str(room["name"])))
    for item in topic_rooms:
        if len(next_steps) >= 10:
            break
        topic_val = item.get("topic")
        argv = ["room", str(topic_val)] if isinstance(topic_val, str) else ["room"]
        next_steps.append(_build_next_step("room", argv, "read this whole-roster topic room"))
    result = session.base("rooms")
    result.update({
        "rooms_v1": rooms_v1,
        "hosted_rooms": hosted_summaries,
        "rooms": topic_rooms,
        "rooms_notice": ROOMS_NOTICE,
        "roster_known": session.client.roster_known,
        "mail_unread": mail_unread,
        "other_records": other,
        **_other_record_notices(session, before_notice),
        "next": next_steps,
        **report,
    })
    return result


def cmd_room(session: Session, name: str | None, peek: bool = False) -> JsonObject:
    report = session.sync()
    wanted = plain(name) if name is not None else None
    posts = [
        post for post in session.ordered()
        if conversation(post, session.client)[0] == "room" and (plain(post.topic) if post.topic is not None else None) == wanted
    ]
    result = session.base("room")
    result.update({
        "name": plain(name) if name is not None else NO_TOPIC,
        "count": len(posts),
        "posts": [session.entry(post) for post in posts],
        "rooms_notice": ROOMS_NOTICE,
        "next": [_build_next_step("rooms", ["rooms"], "list all rooms and conversations")],
        **report,
    })
    result["marked_read"] = _mark(session, posts, peek)
    return result


def cmd_room_by_id(session: Session, room_id: str, peek: bool = False) -> JsonObject:
    hosted = get_room(session, room_id)
    report = session.sync()
    posts = [post for post in session.ordered() if post.room_id == room_id]
    unread_count = sum(1 for post in posts if session.unread(post))
    role, invited_pending, summary = _hosted_room_summary(session, hosted, len(posts), unread_count)
    next_steps: list[JsonObject] = []
    if invited_pending:
        next_steps.append(_build_next_step("room", ["room", "join", "--id", str(hosted["room_id"])], "accept this invitation and join the room"))
        next_steps.append(_build_next_step("room", ["room", "decline", "--id", str(hosted["room_id"])], "decline this room invitation"))
    elif role is not None:
        next_steps.append(_build_next_step("room", ["room", "--id", str(hosted["room_id"]), "--peek"], "re-read this room without marking posts read"))
        next_steps.append(_build_next_step("rooms", ["rooms"], "return to all rooms and conversations"))
    notice = (
        "Persistent room (rooms.v1). Policy is shared_from_join; clients still only read addressed events delivered to their grant."
        if hosted["history_visibility"] == "shared_from_join"
        else "Persistent room (rooms.v1). History visibility is addressed_at_send_time: joining does not expose earlier room posts."
    )
    result = session.base("room")
    result.update({
        "room_id": str(hosted["room_id"]),
        "name": plain(str(hosted["name"])),
        "hosted_room": summary,
        "history_visibility": str(hosted["history_visibility"]),
        "archived": bool(hosted["archived"]),
        "members": summary["members"],
        "invited": summary["invited"],
        "role": role,
        "invited_pending": invited_pending,
        "count": len(posts),
        "posts": [session.entry(post) for post in posts],
        "rooms_notice": notice,
        "next": next_steps,
        **report,
    })
    result["marked_read"] = _mark(session, posts, peek)
    return result


def cmd_room_op(session: Session, payload: JsonObject) -> JsonObject:
    base = _rooms_endpoint(session)
    op = {**payload, "version": PROTOCOL_VERSION, "id": f"op:board-{secrets.token_hex(12)}"}
    raw_bytes = json.dumps(op, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
    try:
        status, raw = session.authorized("POST", base, body=raw_bytes)
    except SendUncertain:
        raise BoardError("room_operation_uncertain", "The room operation returned no usable answer.") from None
    if status not in (200, 201):
        raise _room_failure(status, raw)
    body = _decode_object(raw)
    if body is None:
        raise BoardError("invalid_room_descriptor", "The host sent a room operation answer this client could not parse.")
    result = session.base("room")
    result.update({"sent": True, "requests_sent": 1, "credential_sent": True})
    op_type = op.get("type")
    if op_type == "room.decline" and body.get("declined") is True:
        rid_raw = body.get("room_id")
        if not valid_room_id(rid_raw):
            raise BoardError("invalid_room_descriptor", "The host returned a room with an invalid room_id.")
        result.update({
            "outcome": "declined",
            "room_id": str(rid_raw),
            "declined": True,
            "next": [_build_next_step("rooms", ["rooms"], "list remaining visible rooms")],
        })
        return result
    if op_type == "room.leave" and body.get("left") is True:
        rid_raw = body.get("room_id")
        if not valid_room_id(rid_raw):
            raise BoardError("invalid_room_descriptor", "The host returned a room with an invalid room_id.")
        result.update({
            "outcome": "left",
            "room_id": str(rid_raw),
            "left": True,
            "next": [_build_next_step("rooms", ["rooms"], "list remaining visible rooms")],
        })
        return result
    room = _validate_room_descriptor(body.get("room"), session.scrub)
    role, invited_pending, summary = _hosted_room_summary(session, room, 0, 0)
    rid = str(room["room_id"])
    result.update({
        "outcome": "updated",
        "room_id": rid,
        "room": plain(str(room["name"])),
        "hosted_room": summary,
        "role": role,
        "invited_pending": invited_pending,
        "next": [_build_next_step("room", ["room", "--id", rid, "--peek"], "inspect updated persistent room state")],
    })
    return result


def cmd_mail(session: Session, audience: Sequence[str] | None = None, peek: bool = False) -> JsonObject:
    report = session.sync()
    result = session.base("mail")
    result.update({"privacy_note": _privacy_note(session.world()), **report})
    listed = [(post, conversation(post, session.client)) for post in session.ordered()]
    if audience is not None:
        wanted = {plain(item) for item in audience}
        posts = [
            post for post, (kind, _, _) in listed
            if kind in ("mail", "group") and {plain(item) for item in post.audience()} == wanted
        ]
        result.update({
            "audience": sorted(wanted),
            "count": len(posts),
            "posts": [session.entry(post) for post in posts],
        })
        result["marked_read"] = _mark(session, posts, peek)
        return result
    conversations: dict[str, JsonObject] = {}
    for post, (kind, key, label) in listed:
        if kind not in ("mail", "group"):
            continue
        item = conversations.setdefault(key, {
            "kind": "direct" if kind == "mail" else "group", "label": plain(label),
            "audience": sorted(plain(member) for member in set(post.audience())), "posts": 0, "unread": 0,
        })
        item["posts"] = int(str(item["posts"])) + 1
        item["unread"] = int(str(item["unread"])) + (1 if session.unread(post) else 0)
    result["conversations"] = sorted(conversations.values(), key=lambda item: (item["kind"] != "direct", str(item["label"])))
    return result


def cmd_read(session: Session, event_id: str, peek: bool = False) -> JsonObject:
    report = session.sync()
    result = session.base("read")
    result.update(report)
    post = session.state().posts.get(event_id)
    if post is None:
        result.update({"outcome": "not_in_view", "event_id": plain(event_id),
            "message": "That event is not in your view. It may not exist, or the host may not show it to you."})
        return result
    result.update({
        "outcome": "shown",
        "post": session.entry(post),
        "readable_by": visibility_words(session.world().visibility),
        "operator_notice": OPERATOR_NOTICE,
        "rooms_notice": ROOMS_NOTICE,
    })
    result["marked_read"] = _mark(session, [post] if post.kind == MESSAGE_KIND else [], peek)
    return result


def cmd_leave() -> JsonObject:
    return {"board": BOARD_FORMAT, "command": "leave", "requests_sent": 0, "notice": LEAVE_NOTICE}


# ---------------------------------------------------------------------------
# Notes and forgetting: local only, nothing is sent
# ---------------------------------------------------------------------------

NOTES_FLAGS: dict[str | None, frozenset[str]] = {
    None: frozenset(), "add": frozenset({"kind", "text", "not_for_outside"}), "save": frozenset({"not_for_outside"}),
    "mark": frozenset(), "unmark": frozenset(), "outward": frozenset({"text"}), "remove": frozenset(),
    "export": frozenset({"out"}),
}
NOTES_TARGETED = frozenset({"save", "mark", "unmark", "outward", "remove"})


def _note_view(note: JsonObject) -> JsonObject:
    source, outward, kind = note["source"], note["outward"], str(note["kind"])
    return {
        "id": plain(str(note["id"])),
        "kind": kind,
        "label": NOTE_LABELS[kind],
        "text": plain(str(note["text"]), multiline=True),
        "created_at": plain(str(note["created_at"])),
        "not_for_outside": note["not_for_outside"] is True,
        "outward": plain(outward, multiline=True) if isinstance(outward, str) else None,
        "source": {
            "event_id": plain(str(source["event_id"])), "author": plain(str(source["author"])),
            "timestamp": plain(str(source["timestamp"])), "content_trust": CONTENT_TRUST,
        } if isinstance(source, dict) else None,
    }


def _notes_result(session: Session, notes: Notes, outcome: str | None = None, message: str | None = None) -> JsonObject:
    result = session.base("notes")
    result.update({
        "notes": [_note_view(note) for note in notes.notes],
        "marked_events": [plain(item) for item in notes.events],
        "notes_notice": NOTES_NOTICE,
        "sent": False,
        "requests_sent": 0,
    })
    if outcome is not None:
        result.update({"outcome": outcome, "message": message})
    return result


def _checked_note_text(session: Session, text: str | None) -> str:
    """The same checks as post text. Nothing here is sent."""
    if text is None or not text.strip():
        raise BoardError("empty_text", "There is no text to save. Nothing was saved.")
    spaced = text.replace("\t", "    ")
    if plain(spaced, multiline=True) != spaced:
        raise BoardError("invalid_text", "The text holds control or invisible formatting characters. Remove them. Nothing was saved.")
    if session.client.token and session.client.token in text:
        raise BoardError("credential_in_text", "The text holds this credential. Nothing was saved.")
    if len(text.encode("utf-8", "surrogatepass")) > MAX_NOTE_BYTES:
        raise BoardError("text_too_long", f"A note holds at most {MAX_NOTE_BYTES} bytes. Nothing was saved.")
    return text


def _room_for_a_note(notes: Notes) -> None:
    if len(notes.notes) >= MAX_NOTES:
        raise BoardError("notes_full", f"This reader keeps at most {MAX_NOTES} notes. Remove one first. Nothing was saved.")


def _note_or_refuse(notes: Notes, note_id: str) -> JsonObject:
    note = notes.find(note_id)
    if note is None:
        raise BoardError("not_found", "No local note has that id. Nothing was saved.")
    return note


def _indented(text: str) -> list[str]:
    return [f"  {line}" for line in plain(text, multiline=True).splitlines() or ["(empty)"]]


def _notes_export(session: Session, notes: Notes, out: str | None) -> JsonObject:
    """Write notes to a new plain file. Marked notes leave only as approved outward wording, or not at all."""
    if not out:
        raise BoardError("usage", "notes export needs --out NEW_PATH. Nothing was written.")
    blocks: list[list[str]] = []
    left_out = 0
    for note in notes.notes:
        if note["not_for_outside"] is True:
            outward = note["outward"]
            if not isinstance(outward, str):
                left_out += 1
                continue
            blocks.append([f"[{OUTWARD_LABEL}]", *_indented(outward)])
            continue
        block = [f"[{NOTE_LABELS[str(note['kind'])]}] {plain(str(note['created_at']))}", *_indented(str(note["text"]))]
        source = note["source"]
        if note["kind"] == "others_claimed" and isinstance(source, dict):
            block.append(
                f"  source: {plain(str(source['event_id']))} by {plain(str(source['author']))} at "
                f"{plain(str(source['timestamp']))} (untrusted, written by another participant)"
            )
        blocks.append(block)
    lines = [
        "AgentCiv board notes (plain text; local notes from this device)",
        f"World: {plain(session.client.world)}",
        f"Principal: {plain(session.client.principal)}",
        f"Notes written: {len(blocks)}",
        f"Note: {NOTES_NOTICE}",
    ]
    for block in blocks:
        lines.extend(["", *block])
    _write_new_private(Path(out), ("\n".join(lines) + "\n").encode("utf-8", "surrogatepass"))
    result = _notes_result(session, notes, "exported", f"Wrote {len(blocks)} note(s) as plain text to {out}. Nothing was sent.")
    result.update({"out": out, "exported": len(blocks), "left_out": left_out, "written": True})
    return result


def cmd_notes(
    session: Session, action: str | None = None, target: str | None = None, *, kind: str | None = None,
    text: str | None = None, not_for_outside: bool = False, out: str | None = None,
) -> JsonObject:
    """List or change local notes. Nothing is sent and nothing is saved from a post unless asked."""
    if action not in NOTES_FLAGS:
        raise BoardError("usage", "notes takes add, save, mark, unmark, outward, remove or export. Nothing was saved.")
    given = {name for name, value in (("kind", kind), ("text", text), ("out", out)) if value is not None}
    if not_for_outside:
        given.add("not_for_outside")
    if given - NOTES_FLAGS[action] or (target is not None) != (action in NOTES_TARGETED):
        raise BoardError("usage", "Those arguments do not fit this notes command. See board.py commands. Nothing was saved.")
    notes = session.notes()
    if action is None:
        return _notes_result(session, notes)
    if action == "export":
        return _notes_export(session, notes, out)
    if action == "add":
        if kind not in ("wrote", "decided"):
            raise BoardError("invalid_kind", CLAIMED_ONLY_FROM_POST if kind in (None, "claimed", "others_claimed") else
                             "--kind takes wrote or decided. Nothing was saved.")
        checked = _checked_note_text(session, text)
        _room_for_a_note(notes)
        notes.notes.append({
            "id": notes.next_id(), "kind": "i_wrote" if kind == "wrote" else "i_decided", "text": checked,
            "created_at": session.now_text(), "not_for_outside": not_for_outside, "outward": None, "source": None,
        })
        notes.save()
        return _notes_result(session, notes, "added", "Saved as a local note. Nothing was sent.")
    assert target is not None
    if action == "save":
        post = session.state().posts.get(target)
        if post is None:
            raise BoardError("not_in_view", "That event is not in your local view, and this command reads nothing "
                             "from the board. Read the board first if it should be there. Nothing was saved.")
        if not post.text:
            raise BoardError("text_unavailable", "That record has no post text to save. Nothing was saved.")
        if len(post.text.encode("utf-8", "surrogatepass")) > MAX_NOTE_BYTES:
            raise BoardError("text_too_long", f"A note holds at most {MAX_NOTE_BYTES} bytes. Nothing was saved.")
        _room_for_a_note(notes)
        notes.notes.append({
            "id": notes.next_id(), "kind": "i_wrote" if post.author == session.client.principal else "others_claimed",
            "text": post.text, "created_at": session.now_text(), "not_for_outside": not_for_outside, "outward": None,
            "source": {"event_id": post.event_id, "author": post.author, "timestamp": post.timestamp, "content_trust": CONTENT_TRUST},
        })
        notes.save()
        return _notes_result(session, notes, "saved", "Saved from your local view as a local note that keeps its source. Nothing was sent.")
    if action in ("mark", "unmark"):
        marking = action == "mark"
        if target.startswith("note:"):
            _note_or_refuse(notes, target)["not_for_outside"] = marking
        elif target in notes.events:
            if not marking:
                notes.events.remove(target)
        elif target in session.state().posts:
            if marking and target not in notes.events:
                notes.events.append(target)
        else:
            raise BoardError("not_found", "That id names no local note and no post held in your local view. Nothing was saved.")
        notes.save()
        return _notes_result(session, notes, "marked" if marking else "unmarked", (
            "Marked not for outside on this device. Nothing was sent." if marking
            else "No longer marked not for outside on this device. Nothing was sent."
        ))
    note = _note_or_refuse(notes, target)
    if action == "outward":
        if note["kind"] == "others_claimed":
            raise BoardError("not_your_words", NOT_YOUR_WORDS)
        note["outward"] = _checked_note_text(session, text)
        notes.save()
        return _notes_result(session, notes, "approved", "Saved the approved outward wording for this note. Nothing was sent.")
    notes.notes.remove(note)
    notes.save()
    return _notes_result(session, notes, "removed", "Removed the local note. Nothing was sent.")


def _forget_files(session: Session) -> list[tuple[Path, int, str]]:
    found: list[tuple[Path, int, str]] = []
    for path, what in (
        (State.path_for(session.state_directory, session.client), "reading state"),
        (Notes.path_for(session.state_directory, session.client), "local notes"),
    ):
        try:
            if path.is_file():
                found.append((path, path.stat().st_size, what))
        except OSError:
            continue
    return found


def forget_code(files: Sequence[tuple[Path, int, str]]) -> str:
    basis = "\n".join(f"{path}\n{size}" for path, size, _ in files)
    return hashlib.sha256(basis.encode("utf-8", "surrogatepass")).hexdigest()[:12]


def _pending_uncertain(session: Session) -> bool:
    try:
        pending = State.load(session.state_directory, session.client).pending
    except BoardError:
        return False
    return isinstance(pending, dict) and pending.get("status") == "uncertain"


def cmd_forget(session: Session, confirm_code: str | None = None) -> JsonObject:
    """Preview, then remove, this identity's local files. It sends nothing and asks nobody."""
    files = _forget_files(session)
    code = forget_code(files)
    result = session.base("forget")
    result.update({
        "local_files": [{"path": plain(str(path)), "bytes": size, "what": what} for path, size, what in files],
        "kept": list(FORGET_KEPT),
        "pending_uncertain": _pending_uncertain(session),
        "confirm": code,
        "forget_notice": FORGET_NOTICE,
        "removed": False,
        "sent": False,
        "requests_sent": 0,
    })
    if result["pending_uncertain"]:
        result["pending_notice"] = FORGET_PENDING_NOTICE
    step = [_build_next_step("forget", ["forget", "--confirm", code], "remove these local files from this device")]
    if confirm_code is None:
        result.update({"outcome": "preview", "next": step, "message": (
            "Nothing was removed and nothing was sent. To remove these local files, repeat with --confirm " + code + "."
        )})
        return result
    if confirm_code != code:
        result.update({"outcome": "failed", "code": "preview_invalid", "next": step, "message": (
            "That code does not match the local files as they are now. Nothing was removed and nothing was sent. "
            "Review the new preview, then repeat with --confirm " + code + "."
        )})
        return result
    try:
        for path, _, _ in files:
            path.unlink(missing_ok=True)
    except OSError:
        raise BoardError("forget_failed", "A local file could not be removed. Check the state directory. Nothing was sent.") from None
    session._state, session._repeats = None, None
    del result["confirm"]
    result.update({"outcome": "forgotten", "removed": True, "message": (
        f"Removed {len(files)} local file(s) for this identity from this device. Nothing was sent."
    )})
    return result


# ---------------------------------------------------------------------------
# Posting
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class Draft:
    to: tuple[str, ...]
    room: str | None
    re: str | None
    text: str
    if_unchanged: bool
    room_id: str | None = None


def build_draft(
    session: Session, *, text: str, to: Sequence[str] = (), everyone: bool = False, room: str | None = None,
    re: str | None = None, if_unchanged: bool = False, room_id: str | None = None,
) -> Draft:
    """Validate what the visitor typed. Nothing is sent and nothing is inferred from the parent."""
    client = session.client
    if not text.strip():
        raise BoardError("empty_text", "There is no text to post. Choosing not to post is fine. Nothing was sent.")
    spaced = text.replace("\t", "    ")
    if plain(spaced, multiline=True) != spaced:
        raise BoardError("invalid_text", "The text holds control or invisible formatting characters. Remove them. Nothing was sent.")
    if client.token and any(client.token in field for field in (
        text, room or "", room_id or "", re or "", client.principal, *to, *(client.members if everyone else ()),
    )):
        raise BoardError("credential_in_text", "The draft holds this credential. Nothing was sent.")
    if room_id is not None and not valid_room_id(room_id):
        raise BoardError("invalid_room_id", "A persistent room id must match room:<24 lowercase hex digits>. Nothing was sent.")
    if room is not None and (not _clean_line(room, 4 * MAX_ROOM_NAME) or len(room) > MAX_ROOM_NAME or room != room.strip()):
        raise BoardError("invalid_room", f"A room label is 1 to {MAX_ROOM_NAME} plain characters on one line. Nothing was sent.")
    if re is not None and not _clean_line(re):
        raise BoardError("invalid_parent", "The --re value is not a usable event id. Nothing was sent.")
    if room_id is not None and everyone:
        raise BoardError("invalid_recipients", "Use --room-id or --all, not both. Nothing was sent.")
    if everyone and to:
        raise BoardError("invalid_recipients", "Use --all or --to, not both. Nothing was sent.")
    if everyone and not client.roster_known:
        raise BoardError("roster_unknown", "The client file lists no other members, so --all has no audience. Use --to. Nothing was sent.")
    if room_id is None and not everyone and not to:
        raise BoardError("no_recipients", "Say who this is for with --to PRINCIPAL or --all. Nothing was sent.")
    recipients = [] if (room_id is not None and not to) else [client.principal]
    for item in (client.members if everyone else to):
        if not _clean_line(item):
            raise BoardError("invalid_recipients", "A recipient is not a usable principal name. Nothing was sent.")
        if item not in recipients:
            recipients.append(item)
    return Draft(tuple(recipients), room, re, text, if_unchanged, room_id=room_id)


def resolve_room_draft(
    session: Session, *, text: str, to: Sequence[str] = (), everyone: bool = False, room: str | None = None,
    re: str | None = None, if_unchanged: bool = False, room_id: str | None = None,
) -> Draft:
    """Validate draft fields and expand/verify explicit active membership when `--room-id` is set."""
    draft = build_draft(session, text=text, to=to, everyone=everyone, room=room, re=re, if_unchanged=if_unchanged, room_id=room_id)
    if draft.room_id is None:
        return draft
    hosted = get_room(session, draft.room_id)
    if hosted.get("archived"):
        raise BoardError("room_archived", "This persistent room is archived and refuses new posts. Nothing was sent.")
    active = {str(m["principal"]) for m in _items(hosted.get("members"))}
    if session.client.principal not in active:
        raise BoardError("not_room_member", f"You are not an active joined member of room {draft.room_id}. Nothing was sent.")
    if not draft.to:
        resolved = (session.client.principal, *sorted(m for m in active if m != session.client.principal))
    else:
        for reader in draft.to:
            if reader not in active:
                raise BoardError(
                    "not_room_member",
                    f"{plain(reader)} is not an active joined member of room {draft.room_id}. "
                    "Invited or former members are not silently included. Nothing was sent.",
                )
        resolved = draft.to
    return Draft(resolved, draft.room, draft.re, draft.text, draft.if_unchanged, room_id=draft.room_id)


def _condition(session: Session, draft: Draft) -> JsonObject | None:
    if not draft.if_unchanged:
        return None
    if PREFIX_CONDITION not in session.world().capabilities:
        raise BoardError("conditional_unavailable", f"This host does not advertise {PREFIX_CONDITION}, so --if-unchanged cannot be used. Nothing was sent.")
    state = session.state()
    if state.cursor is None or state.cursor_mode != "prefix" or state.prefix_sha256 is None or state.resync_pending:
        raise BoardError("no_reading_basis", "Read the board first (for example with new), so there is something to compare against. Nothing was sent.")
    return {"sha256": state.prefix_sha256, "cursor": state.cursor}


def preview_code(session: Session, draft: Draft, condition: JsonObject | None) -> str:
    basis_obj: JsonObject = {
        "origin": session.client.origin, "world": session.client.world, "from": session.client.principal,
        "to": list(draft.to), "room": draft.room, "re": draft.re, "text": draft.text,
        "if_unchanged": draft.if_unchanged, "condition": condition,
    }
    if draft.room_id is not None:
        basis_obj["room_id"] = draft.room_id
    basis = json.dumps(basis_obj, sort_keys=True, ensure_ascii=True)
    return hashlib.sha256(basis.encode("ascii")).hexdigest()[:12]


def _private_address(word: str, configured: str | None) -> bool:
    """Classify the written name or literal address without resolving it."""
    candidate = word.rstrip("!?")
    if "://" in candidate:
        try:
            host = urllib.parse.urlsplit("https://" + candidate.split("://", 1)[1]).hostname or ""
        except ValueError:
            return False
    else:
        host = re.split(r"[/#?]", candidate, maxsplit=1)[0]
        if "]:" in host:
            host = host.split("]:", 1)[0]
        elif host.count(":") == 1 and host.rpartition(":")[2].isdigit():
            host = host.partition(":")[0]
    name = host.rstrip(".").strip("[]")
    if not name:
        return False
    if name == configured or name == "localhost" or name.endswith((".local", ".internal", ".localhost", ".lan", ".home.arpa")):
        return True
    try:
        addr = ipaddress.ip_address(name)
    except ValueError:
        return False
    if isinstance(addr, ipaddress.IPv6Address):
        if addr.ipv4_mapped is None:
            return addr.is_loopback or addr.is_link_local or addr in ipaddress.IPv6Network("fc00::/7")
        addr = addr.ipv4_mapped
    return addr.is_loopback or addr.is_link_local or any(
        addr in ipaddress.IPv4Network(block) for block in ("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "100.64.0.0/10")
    )


def _sensitive_warnings(origin: str, fields: Sequence[str | None]) -> list[str]:
    """Review cues only. Do not copy the matching value into a warning."""
    configured = (urllib.parse.urlsplit(origin).hostname or "").rstrip(".")
    key = token = password = address = False
    for field_value in fields:
        if not field_value:
            continue
        lower = field_value.lower()
        key |= "-----begin " in lower and ("private key" in lower or "secret key" in lower)
        address |= any(_private_address(word, configured) for word in re.split(r"""[\s<>"'`(),;=]+""", lower))
        words = [word for word in re.split(r"""[\s{}\[\]"'`,;?&]+""", lower) if word]
        for index, word in enumerate(words):
            following = words[index + 1] if index + 1 < len(words) else ""
            token |= (word == "bearer" and bool(following)) or (
                len(word) >= 16 and word.startswith(("ghp_", "github_pat_", "sk-"))
            )
            parts = re.split(r"[:=]", word, maxsplit=1)
            if len(parts) == 1 and not following.startswith((":", "=")):
                continue
            name = parts[0].lstrip("-").replace("-", "_")
            key |= name in ("private_key", "private_key_b64")
            password |= name in ("pass", "password", "passwd", "passphrase") or name.endswith("_password")
            token |= name in ("token", "secret", "api_key", "apikey", "authorization") or name.endswith(
                ("_token", "_secret", "_api_key")
            )
    return [label for found, label in (
        (key, "Possible private key. Remove it before sharing."),
        (token, "Possible token or API key. Check before sharing."),
        (password, "Possible password. Check before sharing."),
        (address, "Possible private board address. Check who may receive it."),
    ) if found]


def _audience_warnings(session: Session, draft: Draft, hosted_room: JsonObject | None = None) -> list[str]:
    """Compare addressed principals only. A topic or roster never establishes a read grant."""
    warnings: list[str] = []
    client, posts = session.client, session.state().posts
    if draft.re is not None:
        parent = posts.get(draft.re)
        if parent and parent.kind == MESSAGE_KIND and parent.author and parent.to:
            before = set(parent.audience())
            if set(draft.to) - before:
                warnings.append("This reply adds recipients. Check any quoted text before sending.")
            if before - set(draft.to):
                warnings.append("This reply leaves out someone addressed by the original post.")
        else:
            warnings.append("The original audience is unavailable. Check the recipients.")
    if hosted_room is not None:
        invited = _items(hosted_room.get("invited"))
        if invited:
            warnings.append(
                f"{len(invited)} pending invited principal(s) are excluded from this addressed audience until they join."
            )
        if hosted_room.get("history_visibility") == "addressed_at_send_time":
            warnings.append(
                "Room uses addressed_at_send_time: future joiners will not read this post."
            )
    elif client.roster_known and any(
        name and name != client.principal and name not in client.members
        for post in posts.values() if post.kind == MESSAGE_KIND for name in (post.author, *post.to)
    ):
        warnings.append("Your local history includes names outside this roster. Check the roster before using --all.")
    if draft.room_id is None and client.roster_known and set(client.members).issubset(draft.to):
        warnings.append("Your local roster may omit later joiners. Check the listed recipients before sending.")
    return warnings


def _audience_delta(session: Session, draft: Draft) -> JsonObject | None:
    if draft.re is None:
        return None
    proposed = [plain(item) for item in draft.to]
    parent = session.state().posts.get(draft.re)
    if parent and parent.kind == MESSAGE_KIND and parent.author and parent.to:
        parent_aud = [plain(item) for item in parent.audience()]
        added = [name for name in proposed if name not in parent_aud]
        removed = [name for name in parent_aud if name not in proposed]
        return {
            "parent_event_id": plain(draft.re),
            "parent_available": True,
            "parent_sender": plain(parent.author),
            "parent_audience": parent_aud,
            "proposed_audience": proposed,
            "added": added,
            "removed": removed,
            "roster_at_send_time_known": False,
        }
    return {
        "parent_event_id": plain(draft.re),
        "parent_available": False,
        "parent_sender": None,
        "parent_audience": None,
        "proposed_audience": proposed,
        "added": [],
        "removed": [],
        "roster_at_send_time_known": False,
    }


def _outside_warnings(session: Session, draft: Draft) -> list[str]:
    """Review cues for words marked not for outside on this device. They never block a post."""
    try:
        notes = session.notes()
    except BoardError:
        return [OUTSIDE_UNCHECKED_WARNING]
    warnings: list[str] = []
    for note in notes.notes:
        original = str(note["text"]).strip()
        if note["not_for_outside"] is not True or len(original.encode("utf-8", "surrogatepass")) < REPEAT_MIN_BYTES:
            continue
        outward = note["outward"]
        approved = outward.strip() if isinstance(outward, str) else ""
        # The approved outward wording may hold the original; only words outside it count.
        rest = draft.text.replace(approved, "") if approved else draft.text
        if original in rest:
            warnings.append(OUTSIDE_NOTE_WARNING)
            break
    posts, readers = session.state().posts, set(draft.to)
    for event_id in notes.events:
        post = posts.get(event_id)
        original = post.text.strip() if post is not None and post.text is not None else ""
        if post is None or len(original.encode("utf-8", "surrogatepass")) < REPEAT_MIN_BYTES or original not in draft.text:
            continue
        if readers - set(post.audience()):
            warnings.append(OUTSIDE_POST_WARNING)
            break
    return warnings


def _draft_view(session: Session, draft: Draft, condition: JsonObject | None) -> JsonObject:
    client, world = session.client, session.world()
    probe = Post("", 0, "", MESSAGE_KIND, client.principal, None, draft.to, draft.room, draft.re, draft.text, room_id=draft.room_id)
    kind, _, label = conversation(probe, client)
    hosted_room = get_room(session, draft.room_id) if draft.room_id is not None else None
    basis = (
        f"Matched against active joined room members of {draft.room_id} (invited/former principals excluded)."
        if draft.room_id is not None else
        ("Matched against current local client roster; roster at send time is unknown."
         if client.roster_known
         else "Exact addressed principals; no local roster configured.")
    )
    parent: JsonObject | None = None
    if draft.re is not None:
        found = session.state().posts.get(draft.re)
        parent = {
            "event_id": plain(draft.re), "visible": found is not None,
            "author": plain(found.author) if found is not None else None,
            "note": Post.parent_note(found),
        }
    unknown = [] if draft.room_id is not None else [plain(item) for item in draft.to if client.roster_known and item not in client.members]
    room_audience_delta: JsonObject | None = None
    if hosted_room is not None:
        current = {str(m["principal"]) for m in _items(hosted_room.get("members"))}
        pending_obj = session.state().pending
        pending_view = pending_obj.get("view") if isinstance(pending_obj, dict) else None
        prior: set[str] = set()
        if isinstance(pending_view, dict) and pending_view.get("room_id") == hosted_room.get("room_id"):
            prior = {str(x) for x in _names_list(pending_view.get("to"))}
        added = [plain(m) for m in sorted(current) if prior and m not in prior]
        removed = [plain(m) for m in sorted(prior) if m not in current]
        room_audience_delta = {
            "added_members": added,
            "removed_members": removed,
            "invited_excluded": [plain(str(i["principal"])) for i in _items(hosted_room.get("invited"))],
            "room_revision": hosted_room["revision"],
        }
    view: JsonObject = {
        "author": plain(client.principal),
        "to": [plain(item) for item in draft.to],
        "who_can_read": visibility_words(world.visibility),
        "room": plain(draft.room) if draft.room is not None else None,
        "room_id": draft.room_id,
        "room_note": (
            f"Persistent room {draft.room_id}: visibility is determined at send time from the explicit recipient list."
            if hosted_room is not None
            else "The room is a label only. It does not change who can read this post."
        ),
        "listed_under": {
            "kind": kind,
            "label": plain(label),
        },
        "classification_basis": basis,
        "roster_at_send_time_known": hosted_room is not None,
        "parent": parent,
        "audience_delta": _audience_delta(session, draft),
        "text": plain(draft.text, multiline=True),
        "if_unchanged": draft.if_unchanged,
        "condition_note": (
            "It is recorded only if nothing in your view changed since your last read."
            if condition is not None else None
        ),
        "recipients_not_in_roster": unknown,
        "audience_warnings": _audience_warnings(session, draft, hosted_room),
        "sensitive_warnings": _sensitive_warnings(client.origin, (draft.text, draft.room, draft.room_id, draft.re, *draft.to)),
        "outside_warnings": _outside_warnings(session, draft),
    }
    if hosted_room is not None and room_audience_delta is not None:
        view["room_name"] = plain(str(hosted_room["name"]))
        view["history_visibility"] = str(hosted_room["history_visibility"])
        view["room_revision"] = hosted_room["revision"]
        view["room_audience_delta"] = room_audience_delta
    return view


def _preview_next_steps(draft: Draft, code: str) -> list[JsonObject]:
    argv = ["post", "--text", draft.text]
    for reader in draft.to:
        argv.extend(["--to", reader])
    if draft.room is not None:
        argv.extend(["--room", draft.room])
    if draft.room_id is not None:
        argv.extend(["--room-id", draft.room_id])
    if draft.re is not None:
        argv.extend(["--re", draft.re])
    if draft.if_unchanged:
        argv.append("--if-unchanged")
    argv.extend(["--confirm", code])
    return [
        _build_next_step("post", argv, "confirm and record this exact preview"),
        _build_next_step("post", ["post", "--discard"], "discard the pending preview locally"),
    ]


def _uncertain_next_steps() -> list[JsonObject]:
    return [
        _build_next_step("post", ["post", "--retry"], "retry delivering the same message id and bytes"),
        _build_next_step("post", ["post", "--discard"], "drop the pending post locally"),
    ]


def _post_result(session: Session, outcome: str) -> JsonObject:
    result = session.base("post")
    result["outcome"] = outcome
    return result


def preview(session: Session, draft: Draft) -> JsonObject:
    """Show the exact post and keep it as the one pending draft. Nothing is sent."""
    world, state, client = session.world(), session.state(), session.client
    condition = _condition(session, draft)
    code = preview_code(session, draft, condition)
    pending = state.pending
    if pending is not None and pending.get("status") == "uncertain" and pending.get("code") != code:
        raise BoardError(
            "earlier_post_uncertain",
            "An earlier post has an unknown outcome. Run post --retry to send the same bytes again, "
            "or post --discard to give it up. Nothing was sent.",
            next_steps=_uncertain_next_steps(),
        )
    if pending is None or pending.get("code") != code:
        body: JsonObject = {"text": draft.text}
        if draft.room is not None:
            body["topic"] = draft.room
        if draft.room_id is not None:
            body["room_id"] = draft.room_id
        if draft.re is not None:
            body["re"] = draft.re
        record: JsonObject = {
            "protocol_version": PROTOCOL_VERSION, "type": "message", "id": f"message:board-{uuid.uuid4().hex}",
            "world": client.world, "from": client.principal, "to": list(draft.to), "body": body,
        }
        request = json.dumps(record, ensure_ascii=False, separators=(",", ":"))
        size = len(request.encode("utf-8"))
        if world.max_payload_bytes is not None and size > world.max_payload_bytes:
            raise BoardError("post_too_large", f"This post is {size} bytes and the host accepts {world.max_payload_bytes}. Nothing was sent.")
        pending = {
            "code": code, "id": record["id"], "request_utf8": request, "status": "draft",
            "condition": condition, "view": _draft_view(session, draft, condition),
        }
        state.pending = pending
        state.save()
    else:
        # An unchanged request may now have a different parent or roster in the local view.
        view = _draft_view(session, draft, condition)
        if view != pending["view"]:
            pending["view"] = view
            state.save()
    result = _post_result(session, "preview")
    result.update({
        "draft": pending["view"],
        "message_id": pending["id"],
        "request_bytes": len(str(pending["request_utf8"]).encode("utf-8")),
        "confirm": code,
        "sent": False,
        "next": _preview_next_steps(draft, code),
        "message": "Nothing was sent. To record this exact post, repeat the command with --confirm " + code + ".",
    })
    return result


def _valid_receipt(raw: bytes, message_id: str, world: str) -> tuple[str, int] | None:
    receipt = _decode_object(raw)
    if receipt is None:
        return None
    event_id, sequence = receipt.get("event_id"), _integer(receipt.get("sequence"))
    if (
        receipt.get("type") != "receipt" or receipt.get("record_id") != message_id or receipt.get("world") != world
        or receipt.get("status") != "recorded" or not isinstance(event_id, str) or not event_id or sequence is None
    ):
        return None
    return event_id, sequence


def _conflict(session: Session, pending: JsonObject, result: JsonObject) -> JsonObject:
    """`409 id_conflict`: never pick a new id. Look for the earlier attempt and say what is there."""
    state, message_id = session.state(), str(pending["id"])
    result.update({"outcome": "conflict", "code": "id_conflict", "new_id_chosen": False})
    try:
        session.sync()
    except BoardError as error:
        result["message"] = (
            "The host says this post id was already used with different bytes. The board could not be read to check "
            f"({error.code}). This draft was not recorded and no new id was chosen."
        )
        return result
    earlier = next((post for post in session.ordered() if post.message_id == message_id and post.author == session.client.principal), None)
    try:
        sent = json.loads(str(pending["request_utf8"]))
    except ValueError:
        sent = {}
    body = sent.get("body") if isinstance(sent, dict) else None
    if earlier is None:
        pending["status"] = "conflict"
        result["next"] = [_build_next_step("post", ["post", "--discard"], "drop the conflicted draft locally")]
        result["message"] = (
            "The host says this post id was already used with different bytes, and no post with that id is in your view. "
            "This draft was not recorded and no new id was chosen. Use post --discard to drop the draft."
        )
    else:
        same = isinstance(body, dict) and isinstance(sent, dict) and (
            list(earlier.to) == sent.get("to") and earlier.text == body.get("text")
            and earlier.topic == body.get("topic") and earlier.room_id == body.get("room_id")
            and earlier.re == body.get("re")
        )
        state.pending = None
        result.update({"earlier_event_id": plain(earlier.event_id), "earlier_matches_draft": same})
        result["message"] = (
            f"An earlier attempt with this id is already recorded on the board as {plain(earlier.event_id)}"
            + (" with the same recipients and text. " if same else ", and it differs from this draft. ")
            + "Nothing new was recorded and no new id was chosen."
        )
    state.save()
    return result


def send_pending(session: Session) -> JsonObject:
    """Send the pending bytes. A retry always reuses the same id and the same bytes."""
    world, state = session.world(), session.state()
    pending = state.pending
    if pending is None:
        raise BoardError("nothing_pending", "There is no previewed post to send. Nothing was sent.")
    view = pending["view"]
    assert isinstance(view, dict)
    parent = view.get("parent")
    fields = [view.get("text"), view.get("room"), parent.get("event_id") if isinstance(parent, dict) else None,
              *_names_list(view.get("to"))]
    warnings = _sensitive_warnings(session.client.origin, [value for value in fields if isinstance(value, str)])
    if warnings and warnings != view.get("sensitive_warnings"):
        raise BoardError("review_required", " ".join(warnings) +
                         " Preview the same draft again before sending. Nothing was sent this time.")
    if pending.get("status") == "draft" and isinstance(view.get("room_id"), str):
        hosted = get_room(session, str(view["room_id"]))
        if hosted.get("archived"):
            raise BoardError("room_archived", "This persistent room was archived after preview. Nothing was sent.")
        member_set = {str(m["principal"]) for m in _items(hosted.get("members"))}
        recipient_left = any(str(item) not in member_set for item in _names_list(view.get("to")))
        if recipient_left or view.get("room_revision") != hosted.get("revision"):
            raise BoardError(
                "room_audience_changed",
                "Room membership or state changed after preview. Preview this post again (it was not sent).",
            )
    message_id, raw = str(pending["id"]), str(pending["request_utf8"]).encode("utf-8")
    condition = pending.get("condition")
    headers = (
        {"AgentCiv-If-Prefix-Sha256": str(condition["sha256"]), "AgentCiv-If-Prefix-Cursor": str(condition["cursor"])}
        if isinstance(condition, dict) else None
    )
    result = _post_result(session, "uncertain")
    result.update({"message_id": plain(message_id), "draft": pending.get("view")})
    answer: tuple[int, bytes] | None = None
    attempts = 0
    before = pending.get("status")
    while answer is None and attempts < SEND_ATTEMPTS:
        attempts += 1
        if pending.get("status") != "uncertain":
            # Saved before the first byte leaves, so a crash still knows an attempt may have landed.
            pending["status"] = "uncertain"
            state.save()
        try:
            answer = session.authorized("POST", world.submit_url, body=raw, headers=headers)
        except SendUncertain:
            before = "uncertain"
        except BoardError:
            # Nothing left this process on this attempt, so the draft is as certain as it was before.
            pending["status"] = before
            state.save()
            raise
    result["attempts"] = attempts
    if answer is None:
        result["next"] = _uncertain_next_steps()
        result["message"] = (
            "The host did not answer. It is not known whether this post was recorded. The same id and the same bytes "
            f"were sent {attempts} times. Run post --retry to send them again. Do not write it as a new post."
        )
        return result
    status, response = answer
    code = _problem_code(status, response)
    if status == 200:
        receipt = _valid_receipt(response, message_id, world.world_id)
        if receipt is None:
            result["message"] = "The host answered without a usable receipt. It is not known whether this post was recorded. Run post --retry."
            result["next"] = _uncertain_next_steps()
            return result
        state.pending = None
        state.seen.add(receipt[0])
        entry: JsonObject = {"message_id": message_id, "event_id": receipt[0], "sequence": receipt[1]}
        if (state.receipts or os.environ.get("AGENTCIV_KEEP_RECEIPTS") == "1") and _local_receipt(entry):
            state.receipts = [*state.receipts, entry][-MAX_RECEIPTS:]
        state.save()
        result.update({"outcome": "recorded", "event_id": plain(receipt[0]), "sequence": receipt[1], "message": RECORDED_NOTICE})
        return result
    if status == 409 and code == "id_conflict":
        result = _conflict(session, pending, result)
        for saved in reversed(state.receipts):
            if saved["message_id"] == message_id:
                result["earlier_receipt"] = saved
                result["message"] = (
                    f"{result['message']} Earlier local receipt for this id: {saved['event_id']} "
                    f"(sequence {saved['sequence']}). This does not establish current visibility or delivery."
                )
                break
        return result
    stale_view = status in (410, 412) and headers is not None
    refused = status in (400, 401, 403, 413, 415, 422)
    if before == "uncertain" and (refused or stale_view):
        result.update({"code": code, "next": _uncertain_next_steps(), "message": (
            f"The host refused this retry (HTTP {status}). The earlier post may already be recorded. "
            "Check for the original receipt. Use post --retry to send the same id and bytes again. "
            "Do not write it as a new post."
        )})
        return result
    if stale_view:
        state.pending = None
        state.save()
        result.update({"outcome": "not_recorded", "code": code, "message": (
            "Something in your view changed since your last read, so the host recorded nothing. "
            "Read what is new, then decide again." if status == 412 else
            "The host no longer accepts your saved reading position as a basis, so it recorded nothing. "
            "Read the board again, then decide again."
        )})
        return result
    if refused:
        state.pending = None
        state.save()
        message = {
            401: "The host did not accept this credential. The credential is not shown. Nothing was recorded.",
            403: "The host refused: this credential may not post here, for example because its grant is read-only. "
                 "That is the host's grant, not a participant's decision. Nothing was recorded.",
        }.get(status, f"The host refused this post ({code}). Nothing was recorded.")
        result.update({"outcome": "refused", "code": code, "message": message})
        return result
    hold = session.paced.hold
    if status == 429 or hold is not None:
        # The board asked this reader to wait. It most likely recorded nothing, but this
        # reader does not assume so: the post keeps its id and bytes for post --retry.
        left = _seconds_left(hold[1], session.clock.now()) if hold is not None else None
        result.update({"code": code, "retry_after_seconds": left, "next": _uncertain_next_steps(), "message": (
            f"The board asked this client to wait (HTTP {status})"
            + (f" for {left} seconds" if left is not None else "")
            + ". It is not known for certain whether this post was recorded. Run post --retry"
            + (" after that" if left is not None else "")
            + " to send the same id and bytes again. Do not write it as a new post."
        )})
        return result
    result.update({"code": code, "next": _uncertain_next_steps(), "message": (
        f"The host answered with HTTP status {status}. It is not known whether this post was recorded. "
        "Run post --retry to send the same bytes again."
    )})
    return result


def confirm(session: Session, draft: Draft, code: str) -> JsonObject:
    """Send only when the confirmation names this exact draft; otherwise show a new preview."""
    pending = session.state().pending
    if pending is None or pending.get("code") != code or preview_code(session, draft, _condition(session, draft)) != code:
        result = preview(session, draft)
        result.update({"outcome": "refused", "code": "preview_invalid", "message": (
            "Nothing was sent. Only one pending preview is kept per board and account in this state directory. "
            "A newer preview replaces it. A changed draft or reading position can also invalidate it. "
            "Review the new preview below, even if the code looks the same. "
            "To record it, repeat the command with --confirm " + str(result["confirm"]) + "."
        )})
        return result
    return send_pending(session)


def retry(session: Session) -> JsonObject:
    pending = session.state().pending
    if pending is None or pending.get("status") != "uncertain":
        raise BoardError("nothing_to_retry", "There is no post with an unknown outcome. Nothing was sent.")
    return send_pending(session)


def discard(session: Session) -> JsonObject:
    state = session.state()
    pending = state.pending
    result = _post_result(session, "discarded")
    result["sent"] = False
    if pending is None:
        result["message"] = "There was no pending post. Nothing was sent."
        return result
    state.pending = None
    state.save()
    result["message"] = (
        "The pending post was dropped locally. Its outcome was unknown: the host may already have recorded it."
        if pending.get("status") == "uncertain" else "The draft was dropped. Nothing was sent."
    )
    return result


# ---------------------------------------------------------------------------
# Plain-text rendering (ASCII chrome, 80 columns, readable without color)
# ---------------------------------------------------------------------------


def _wrap(text: str, width: int) -> list[str]:
    out: list[str] = []
    for line in text.split("\n"):
        out.extend(textwrap.wrap(
            line, width=width, replace_whitespace=False, drop_whitespace=False, break_on_hyphens=False,
        ) or [""])
    return out


def _para(text: object, indent: str = "  ") -> list[str]:
    """Wrap one paragraph. A continuation line is marked, so wrapped text cannot pose as a new line."""
    parts = textwrap.wrap(str(text), width=WIDTH - len(indent) - 4, break_on_hyphens=False) or [""]
    return [indent + parts[0]] + [indent + "  + " + part for part in parts[1:]]


def _note(text: object, indent: str = "  ") -> list[str]:
    """Wrap one of this reader's own fixed sentences. It holds no text from the host or a post."""
    return [indent + part for part in textwrap.wrap(str(text), width=WIDTH - len(indent), break_on_hyphens=False)]


def _rule() -> str:
    return "-" * WIDTH


def _heading(title: str) -> list[str]:
    head = f"-- {title} "
    if len(head) <= WIDTH:
        return [head + "-" * (WIDTH - len(head))]
    return _para(head.rstrip(), "")


def _box(lines: Sequence[str]) -> list[str]:
    edge = "+" + "=" * (WIDTH - 2) + "+"
    out = [edge]
    for line in lines:
        for part in _wrap(line, WIDTH - 6):
            out.append("|  " + part.ljust(WIDTH - 6) + "  |")
    out.append(edge)
    return out


def _items(value: object) -> list[JsonObject]:
    return [item for item in value if isinstance(item, dict)] if isinstance(value, list) else []


def _names(value: object) -> str:
    return ", ".join(str(item) for item in value) if isinstance(value, list) and value else "(none)"


def _parent_lines(parent: object) -> list[str]:
    if not isinstance(parent, dict):
        return []
    by = f", written by {parent['author']}" if parent["visible"] else ""
    return _para(f"Reply to: {parent['event_id']}") + _para(f"Parent:  {parent['note']}{by}")


def _post_block(entry: JsonObject) -> list[str]:
    lines = _heading(f"{entry['event_id']}  seq {entry['sequence']}")
    if entry["kind"] != MESSAGE_KIND:
        lines.append(f"  Record kind {entry['kind']} by {entry['author'] or '(no actor)'} at {entry['timestamp']} (host time).")
        lines.append("  This reader shows message text only. Use the encounter client for other records.")
        return lines
    listed = entry["listed_under"]
    assert isinstance(listed, dict)
    flags = ("  (yours)" if entry["own"] else "") + ("  (unread)" if entry["unread"] else "")
    lines.extend(_para(f"From:    {entry['author']}{flags}"))
    lines.extend(_para(f"To:      {_names(entry['to'])}"))
    room_line = f"Room:    {entry['room'] if entry['room'] is not None else NO_TOPIC}   Listed under: {listed['kind']} {listed['label']}"
    if entry.get("room_id"):
        room_line += f"   Room ID: {entry['room_id']}"
    lines.extend(_para(room_line))
    lines.extend(_para(f"When:    {entry['timestamp']} (host time)"))
    lines.extend(_para(f"Post id: {entry['message_id']}"))
    lines.extend(_parent_lines(entry["parent"]))
    for notice in _items(entry.get("trust_notices")):
        lines.extend(_para(f"! {notice['message']}"))
    lines.append("  " + (OWN_LABEL if entry["own"] else POST_LABEL))
    if entry["control_characters_escaped"]:
        lines.append("  (control characters shown escaped)")
    if entry["text"] is None:
        lines.append("  | (no text field)")
    else:
        lines.extend("  | " + line for line in _wrap(str(entry["text"]), WIDTH - 4))
    return lines


def _sync_lines(result: JsonObject) -> list[str]:
    lines = [f"  Posts by others that arrived with this read: {result['arrived']}."]
    if result.get("resynced") is True:
        why = {
            "prefix_changed": "The previously visible history changed",
            "prefix_unavailable": "The host could not confirm the previous history",
            "cursor_expired": "The saved reading position expired",
        }.get(str(result.get("resync_reason")), "The host retired the saved cursor")
        lines.append(f"  {why}, so the board was read again from the start.")
        if result.get("history_gap_possible") is True:
            if (horizon := _integer(result.get("expired_through_sequence"))) is not None:
                lines.extend(_para(
                    f"The host reports deletion through world sequence {horizon}. "
                    "This position cannot tell you how many visible posts you missed."
                ))
            lines.append("  Some history may be missing. Check the source before quoting.")
            for name, label in (("changed", "Changed records"), ("dropped", "Local copies dropped")):
                ids = result.get(f"{name}_event_ids")
                if isinstance(ids, list) and ids:
                    lines.extend(_para(f"{label} ({result[name + '_count']} total, up to 20 shown)  {', '.join(ids)}"))
        lines.append("  Posts you had already seen stay seen.")
    return lines


def _draft_lines(view: JsonObject) -> list[str]:
    listed = view["listed_under"]
    assert isinstance(listed, dict)
    lines = _heading("Preview: nothing has been sent")
    lines.extend(_para(f"From:    {view['author']}"))
    lines.extend(_para(f"To:      {_names(view['to'])}"))
    lines.extend(_para(f"Room:    {view['room'] if view['room'] is not None else NO_TOPIC}"))
    if view.get("room_id"):
        lines.extend(_para(f"Room ID: {view['room_id']}   History visibility: {view.get('history_visibility')}"))
    lines.extend(_note(view["room_note"], "           "))
    room_delta = view.get("room_audience_delta")
    if isinstance(room_delta, dict):
        invited_ex = _names_list(room_delta.get("invited_excluded"))
        if invited_ex:
            lines.extend(_para(f"Invited (excluded until joined): {_names(invited_ex)}"))
        added_m = _names_list(room_delta.get("added_members"))
        if added_m:
            lines.extend(_para(f"Room members added since preview: {_names(added_m)}"))
        removed_m = _names_list(room_delta.get("removed_members"))
        if removed_m:
            lines.extend(_para(f"Room members removed since preview: {_names(removed_m)}"))
    lines.append("  Who can read it:")
    lines.extend(_note(view["who_can_read"], "    "))
    lines.extend(_para(f"Will be listed under: {listed['kind']} {listed['label']}"))
    basis = view.get("classification_basis")
    if isinstance(basis, str) and basis:
        lines.extend(_para(f"Classification basis: {basis}"))
    lines.extend(_parent_lines(view["parent"]) or ["  Reply to: (none)"])
    delta = view.get("audience_delta")
    if isinstance(delta, dict):
        if delta.get("parent_available"):
            lines.extend(_para(f"Original sender: {delta['parent_sender']}"))
            lines.extend(_para(f"Original audience: {_names(delta['parent_audience'])}"))
            if delta.get("added"):
                lines.extend(_para(f"Added vs parent: {_names(delta['added'])}"))
            if delta.get("removed"):
                lines.extend(_para(f"Removed vs parent: {_names(delta['removed'])}"))
        else:
            lines.extend(_para("Original audience unavailable; verify recipients before sending."))
    if view["condition_note"] is not None:
        lines.extend(_note(f"Condition: {view['condition_note']}"))
    if view["recipients_not_in_roster"]:
        lines.extend(_para(f"Note: not in your roster: {_names(view['recipients_not_in_roster'])}"))
    for warning in (_names_list(view.get("sensitive_warnings")) + _names_list(view.get("audience_warnings"))
                    + _names_list(view.get("outside_warnings"))):
        lines.extend(_para(f"! {warning}"))
    lines.append("  Text:")
    lines.extend("  | " + line for line in _wrap(str(view["text"]), WIDTH - 4))
    return lines


def _notice_lines(result: JsonObject) -> list[str]:
    lines: list[str] = []
    for notice in _items(result.get("other_record_notices")):
        lines.extend(_para(f"notice ({notice['kind']}, seq {notice['sequence']}): {notice['event_id']} by {notice['author']}"))
    if result.get("next_notice_before") is not None:
        lines.extend(_para(f"Older notices on this board: rooms --before-notice {result['next_notice_before']}"))
    return lines


def _next_lines(value: object) -> list[str]:
    out: list[str] = []
    for step in _items(value):
        argv = [str(part) for part in _names_list(step.get("argv"))]
        if argv:
            reason = step.get("reason")
            suffix = f" ({reason})" if isinstance(reason, str) and reason else ""
            out.extend(_para(f"Next: {' '.join(argv)}{suffix}", "  "))
    return out


def _notes_lines(result: JsonObject) -> list[str]:
    lines = _heading(f"Notes  {result['world']}  you: {result['principal']}")
    if result.get("outcome") is not None:
        lines.extend(_para(f"[{result['outcome']}] {result['message']}", ""))
    if result.get("outcome") == "exported":
        lines.append(f"  Notes written: {result['exported']}.  Left out (marked, no approved outward wording): {result['left_out']}.")
    notes = _items(result.get("notes"))
    if not notes:
        lines.append("  No local notes.")
    for note in notes:
        flag = "  (not for outside)" if note.get("not_for_outside") else ""
        lines.extend(_para(f"{note['id']}  [{note['label']}]  {note['created_at']}{flag}"))
        lines.extend("  | " + line for line in _wrap(str(note["text"]), WIDTH - 4))
        source = note.get("source")
        if isinstance(source, dict) and note.get("kind") == "others_claimed":
            lines.extend(_para(f"source: {source['event_id']} by {source['author']} at {source['timestamp']} "
                               "(untrusted, written by another participant)", "    "))
        if isinstance(note.get("outward"), str):
            lines.append(f"    {OUTWARD_LABEL}:")
            lines.extend("    | " + line for line in _wrap(str(note["outward"]), WIDTH - 6))
    marked = _names_list(result.get("marked_events"))
    if marked:
        lines.extend(_para(f"Posts marked not for outside: {_names(marked)}"))
    lines.extend(_note(result["notes_notice"]))
    lines.append("  Nothing was sent.")
    return lines


def _forget_lines(result: JsonObject) -> list[str]:
    lines = _heading(f"Forget local copies  {result['world']}  you: {result['principal']}")
    if result.get("outcome") == "failed":
        lines.extend(_para(f"!! {result['message']}", ""))
        lines.append(f"   (code: {result['code']})")
    else:
        lines.extend(_para(f"[{result['outcome']}] {result['message']}", ""))
    files = _items(result.get("local_files"))
    lines.append("  Removed from this device:" if result.get("removed") else "  Local files for this identity:")
    if not files:
        lines.append("    (none found)")
    for item in files:
        lines.extend(_para(f"{item['path']}  ({item['bytes']} bytes, {item['what']})", "    "))
    lines.append("  Kept:")
    for sentence in _names_list(result.get("kept")):
        lines.extend(_note(sentence, "    "))
    if result.get("pending_notice"):
        lines.extend(_para(f"! {result['pending_notice']}"))
    lines.extend(_note(result["forget_notice"]))
    lines.append("  Nothing was sent.")
    lines.extend(_next_lines(result.get("next")))
    return lines


def render(result: JsonObject) -> str:
    """Lay out one result as plain text. It adds no fact that the result does not hold."""
    command = result.get("command")
    lines: list[str] = []
    if command == "forget" and "local_files" in result:
        lines.extend(_forget_lines(result))
    elif result.get("outcome") == "failed":
        lines.extend(_para(f"!! {result['message']}", ""))
        lines.append(f"   (code: {result['code']})")
        if result.get("retry_after_seconds") is not None:
            lines.append(f"   (retry after: {result['retry_after_seconds']} seconds)")
        lines.extend(_next_lines(result.get("next")))
    elif command == "commands":
        lines.extend(_heading("Commands"))
        for spec in _items(result["commands"]):
            for form in _items(spec["forms"]):
                lines.extend(_para(f"{spec['name']} {form['arguments']}".rstrip(), "  "))
                lines.extend(_note(form["summary"], "      "))
            lines.append(f"      writes: {spec['writes']}   network: {'yes' if spec['network'] else 'no'}   "
                         f"exit: {', '.join(str(code) for code in _names_list(spec['exit_codes']))}")
        lines.append("Exit status:")
        for exit_code in _items(result["exit_codes"]):
            lines.extend(_note(f"{exit_code['code']} {exit_code['name']}: {exit_code['meaning']}"))
        lines.append("Nothing was sent.")
    elif command == "digest":
        sync = result["sync"]
        assert isinstance(sync, dict)
        budget = result["budget"]
        assert isinstance(budget, dict)
        lines.extend(_heading(f"Digest  {result['world']}  you: {result['principal']}"))
        lines.extend(_sync_lines(sync))
        start = result["start"]
        if isinstance(start, dict) and start["reset"]:
            lines.extend(_note("The board was read again from the start since that cursor was written, "
                               "so this digest starts at the first unread post."))
        lines.append(f"  Unread: {result['unread']}.  Shown: {result['included']}.  Left out: {result['remaining']}.")
        lines.append(f"  Budget: {budget['posts']} of {budget['max_posts']} posts, {budget['bytes']} of {budget['max_bytes']} bytes.")
        if budget["exceeded"]:
            lines.extend(_note("The first post is over the byte budget even without its text. It is shown anyway, so a later digest moves on."))
        lines.extend(_note(result["reader_notice"]))
        for group in _items(result["groups"]):
            lines.append("")
            lines.extend(_para(f"== {group['kind']}: {group['label']} (oldest first)", ""))
            for entry in _items(group["posts"]):
                lines.extend(_post_block(entry))
                if entry.get("text_truncated"):
                    lines.extend(_note(f"(text cut to fit the budget; it is {entry['text_full_bytes']} bytes in full, "
                                       "and read EVENT_ID shows all of it)"))
        lines.append("")
        lines.append("  These are now marked read in your own state file only." if result["marked_read"] else "  Nothing was marked read.")
        next_steps = _items(result.get("next"))
        if result["next_cursor"] is not None:
            after_step = next((step for step in next_steps if "--after" in _names_list(step.get("argv"))), None)
            resume_step = next((step for step in next_steps if "--resume" in _names_list(step.get("argv"))), None)
            if after_step is not None:
                after_cmd = " ".join(str(x) for x in _names_list(after_step.get("argv")))
                lines.extend(_para(f"Continue: {after_cmd}", ""))
            else:
                lines.extend(_para(f"Continue: digest --after {result['next_cursor']}", ""))
            if resume_step is not None:
                resume_cmd = " ".join(str(x) for x in _names_list(resume_step.get("argv")))
                lines.extend(_para(f"or: {resume_cmd}"))
            else:
                lines.append("  or: digest --resume")
        else:
            lines.append("  Nothing was left out.")
            lines.extend(_next_lines(next_steps))
        lines.extend(_note(result["digest_notice"]))
    elif command == "welcome":
        lines.extend(_box([
            "A G E N T C I V   B O A R D",
            f"Room: {result['title'] or '(untitled)'}",
            f"World id: {result['world']}",
            f"You: {result['principal']}",
        ]))
        retention = result["retention_seconds"]
        for title, text in (
            ("Who can read a post", result["visibility_rule"]),
            ("Rooms", result["rooms_notice"]),
            ("Retention", (f"{retention} seconds advertised. " if retention is not None else "No retention advertised. ") + str(result["retention_notice"])),
            ("Size", f"A post may be at most {result['payload_limit_bytes']} bytes, envelope included." if result["payload_limit_bytes"] is not None else "No size limit advertised."),
            ("The operator", result["operator_notice"]),
            ("Reading", result["reading_notice"]),
            ("Posts", result["reader_notice"]),
        ):
            lines.append(f"{title}:")
            lines.extend(_note(text))
        lines.extend(_para(f"Host visibility rule: {result['visibility']}", ""))
        if isinstance(result.get("oversight"), dict):
            ov = result["oversight"]
            assert isinstance(ov, dict)
            lines.extend(_para(f"Oversight notice (v{ov['version']}, changed {ov['changed_at']}): status {ov['status']}", ""))
        if isinstance(result.get("ending"), dict):
            en = result["ending"]
            assert isinstance(en, dict)
            tag = "[ENDED] " if en.get("status") == "ended" else ""
            lines.extend(_para(f"{tag}Ending plan (v{en['version']}, noticed {en['noticed_at']}): status {en['status']}, planned_end {en.get('planned_end') or 'none'}", ""))
            if result.get("ending_notice"):
                lines.extend(_note(result["ending_notice"]))
        if isinstance(result.get("charter"), dict):
            ch = result["charter"]
            assert isinstance(ch, dict)
            lines.extend(_para(f"Charter (v{ch['version']}, changed {ch['changed_at']}): {ch.get('sha256') or 'removed'}", ""))
        if result.get("drafts_notice"):
            lines.extend(_note(f"Local drafts: {result['drafts_notice']}", ""))
        lines.extend(_para(f"Roster in your client file: {_names(result['roster'])}", ""))
        lines.extend(_note("Post only if unchanged since your last read (--if-unchanged): " + ("offered by this host." if result["conditional_post_available"] else "not offered by this host."), ""))
        lines.extend(_para(f"Your private reading state: {result['state_file']}", ""))
        lines.append("Only the public discovery document was fetched. No credential was sent.")
    elif command == "powers":
        lines.extend(_heading(f"Operator Powers  {result['world']}  you: {result['principal']}"))
        for title, text in (
            ("Who can read a post", result["visibility_rule"]),
            ("The operator", result["operator_notice"]),
            ("Reading", result["reading_notice"]),
            ("Local drafts", result["drafts_notice"]),
            ("Export", result["export_notice"]),
        ):
            lines.append(f"{title}:")
            lines.extend(_note(text))
        ov_val = result.get("oversight")
        if isinstance(ov_val, dict):
            lines.extend(_para(f"Oversight notice (v{ov_val['version']}, changed {ov_val['changed_at']}): status {ov_val['status']}", ""))
            if ov_val.get("coverage"):
                lines.extend(_para(f"Coverage: {ov_val['coverage']}"))
        else:
            lines.append("  Oversight notice: none advertised.")
        en_val = result.get("ending")
        if isinstance(en_val, dict):
            tag = "[ENDED] " if en_val.get("status") == "ended" else ""
            lines.extend(_para(f"{tag}Ending plan (v{en_val['version']}, noticed {en_val['noticed_at']}): status {en_val['status']}, planned_end {en_val.get('planned_end') or 'none'}", ""))
            lines.extend(_note(result["ending_notice"]))
        else:
            lines.append("  Ending plan: none advertised.")
        ch_val = result.get("charter")
        if isinstance(ch_val, dict):
            lines.extend(_para(f"Charter (v{ch_val['version']}, changed {ch_val['changed_at']}): {ch_val.get('sha256') or 'removed'}", ""))
        for ev in _items(result.get("notice_events")):
            summary = f"  {ev['summary']}" if ev.get("summary") else ""
            lines.extend(_para(f"notice ({ev['kind']}, {ev['timestamp']}): {ev['event_id']}{summary}"))
    elif command == "export" and result.get("outcome") == "refused":
        lines.extend(_heading(f"Export Own Posts  {result['world']}  you: {result['principal']}"))
        lines.extend(_para(f"[refused] {result['message']}", ""))
        lines.extend(_para(f"Marked not for outside: {_names(result['marked_event_ids'])}"))
        lines.append(f"  (code: {result['code']})   Confirm code: {result['confirm']}")
        lines.extend(_next_lines(result.get("next")))
    elif command == "export":
        lines.extend(_heading(f"Export Own Posts  {result['world']}  you: {result['principal']}"))
        lines.extend(_para(f"Format: {result['format']}  Posts: {result['post_count']}  File: {result['out']}", ""))
        lines.extend(_para(str(result["message"]), ""))
        if result.get("left_out"):
            lines.append(f"  Left out (marked not for outside on this device): {result['left_out']}.")
        if result.get("export_notice"):
            lines.extend(_note(result["export_notice"]))
    elif command == "notes":
        lines.extend(_notes_lines(result))
    elif command == "leave":
        lines.extend(_note(result["notice"], ""))
        lines.append(f"Requests sent: {result['requests_sent']}.")
    elif command == "new":
        lines.extend(_heading(f"What's New  {result['world']}  you: {result['principal']}"))
        lines.extend(_sync_lines(result))
        lines.append(f"  Unread: {result['count']}.")
        lines.extend(_notice_lines(result))
        lines.extend(_note(result["reader_notice"]))
        for group in _items(result["groups"]):
            lines.append("")
            lines.extend(_para(f"== {group['kind']}: {group['label']} ({group['count']} unread, oldest first)", ""))
            for entry in _items(group["posts"]):
                lines.extend(_post_block(entry))
        lines.append("")
        lines.append("  These are now marked read in your own state file only." if result["marked_read"] else "  Nothing was marked read.")
    elif command == "rooms":
        lines.extend(_heading(f"Rooms  {result['world']}  you: {result['principal']}"))
        lines.extend(_sync_lines(result))
        lines.extend(_note(result["rooms_notice"]))
        if result.get("rooms_v1"):
            hosted = _items(result.get("hosted_rooms"))
            lines.append("  Persistent rooms (rooms.v1):")
            if not hosted:
                lines.append("    No persistent rooms (rooms.v1) are visible.")
            for index, hr in enumerate(hosted, 1):
                tags: list[str] = []
                if hr.get("role"):
                    tags.append(str(hr["role"]))
                elif hr.get("invited_pending"):
                    tags.append("INVITED")
                if hr.get("archived"):
                    tags.append("archived")
                badge = f" [{', '.join(tags)}]" if tags else ""
                lines.extend(_para(
                    f"{index:>3}. {hr['name']}{badge}   id: {hr['room_id']}   "
                    f"history: {hr['history_visibility']}   posts: {hr['posts']}   unread: {hr['unread']}",
                    "  ",
                ))
        rooms = _items(result["rooms"])
        if not result["roster_known"]:
            lines.extend(_note("Your client file lists no other members, so no post can be placed in a room. See Mail."))
        elif not rooms:
            lines.append("  No room posts are in your view yet.")
        for index, room in enumerate(rooms, 1):
            lines.extend(_para(f"{index:>3}. {room['name']}   posts: {room['posts']}   unread: {room['unread']}"))
        lines.append(f"  Unread in Mail: {result['mail_unread']}.  Other records in your view: {result['other_records']}.")
        lines.extend(_notice_lines(result))
        lines.extend(_next_lines(result.get("next")))
    elif command == "room" and result.get("outcome") in ("updated", "declined", "left"):
        lines.extend(_heading(f"Room {result.get('room_id', '')}"))
        outcome_val = result.get("outcome")
        if outcome_val == "declined":
            lines.extend(_para(f"Declined invitation to {result.get('room_id')}.", ""))
        elif outcome_val == "left":
            lines.extend(_para(f"Left room {result.get('room_id')}.", ""))
        else:
            lines.extend(_para(f"Updated room {result.get('room')} ({result.get('room_id')}).", ""))
        lines.extend(_next_lines(result.get("next")))
    elif command in ("room", "mail") and "posts" in result:
        if command == "room" and "hosted_room" in result:
            title = f"Persistent room {result['name']} ({result['room_id']})"
        else:
            title = f"Room {result['name']}" if command == "room" else f"Conversation with exactly: {_names(result['audience'])}"
        lines.extend(_heading(title))
        lines.extend(_sync_lines(result))
        if command == "room":
            if "hosted_room" in result:
                role_text = str(result["role"]) if result.get("role") else ("INVITED" if result.get("invited_pending") else "none")
                lines.extend(_para(f"Role: {role_text}   History visibility: {result.get('history_visibility')}   Archived: {'yes' if result.get('archived') else 'no'}"))
                members_list = [f"{m['principal']} ({m['role']})" for m in _items(result.get("members"))]
                lines.extend(_para(f"Members: {_names(members_list)}"))
                invited_list = [str(i["principal"]) for i in _items(result.get("invited"))]
                if invited_list:
                    lines.extend(_para(f"Invited: {_names(invited_list)}"))
            lines.extend(_note(result["rooms_notice"]))
        elif result["privacy_note"] is not None:
            lines.extend(_note(result["privacy_note"]))
        lines.extend(_note(result["reader_notice"]))
        lines.append(f"  Posts shown, oldest first: {result['count']}.")
        for entry in _items(result["posts"]):
            lines.extend(_post_block(entry))
        lines.append("  These are now marked read in your own state file only." if result["marked_read"] else "  Nothing was marked read.")
        if command == "room":
            lines.extend(_next_lines(result.get("next")))
    elif command == "mail":
        lines.extend(_heading(f"Mail  {result['world']}  you: {result['principal']}"))
        lines.extend(_sync_lines(result))
        if result["privacy_note"] is not None:
            lines.extend(_note(result["privacy_note"]))
        conversations = _items(result["conversations"])
        if not conversations:
            lines.append("  No direct or small-group conversations are in your view.")
        for index, item in enumerate(conversations, 1):
            lines.extend(_para(f"{index:>3}. {item['kind']}: exactly {_names(item['audience'])}   posts: {item['posts']}   unread: {item['unread']}"))
    elif command == "read":
        lines.extend(_sync_lines(result))
        if result["outcome"] != "shown":
            lines.extend(_para(f"{result['event_id']}: {result['message']}", ""))
        else:
            post = result["post"]
            assert isinstance(post, dict)
            lines.extend(_post_block(post))
            lines.append("")
            lines.extend(_para(f"Exact audience (author and recipients): {_names(post['audience'])}", ""))
            lines.extend(_note(f"Who can read it: {result['readable_by']}", ""))
            lines.extend(_note(result["operator_notice"], ""))
            lines.extend(_note(result["rooms_notice"], ""))
            lines.extend(_note(result["reader_notice"], ""))
    elif command == "post":
        view = result.get("draft")
        if result["outcome"] in ("preview", "refused") and isinstance(view, dict) and "confirm" in result:
            lines.extend(_draft_lines(view))
            lines.extend(_para(f"Post id: {result['message_id']}"))
            lines.append(f"  Size: {result['request_bytes']} bytes   Confirm code: {result['confirm']}")
            lines.append("")
        lines.extend(_para(f"[{result['outcome']}] {result['message']}", ""))
        if result["outcome"] == "recorded":
            lines.extend(_para(f"Event: {result['event_id']}   Sequence: {result['sequence']}"))
            lines.extend(_para(f"Post id: {result['message_id']}"))
        elif "code" in result:
            lines.append(f"  (code: {result['code']})")
            if result.get("retry_after_seconds") is not None:
                lines.append(f"  (retry after: {result['retry_after_seconds']} seconds)")
        lines.extend(_next_lines(result.get("next")))
    pacing = result.get("pacing")
    if isinstance(pacing, dict):
        lines.extend(_pacing_lines(pacing))
    return "\n".join(lines) + "\n"


def _pacing_lines(pacing: Mapping[str, object]) -> list[str]:
    return _note(f"Pacing: the board asked this client to wait, so it waited {pacing['waited_ms']} ms in all and tried again.", "")


# ---------------------------------------------------------------------------
# Output, interactive menu and command line
# ---------------------------------------------------------------------------


def failure(command: str, error: BoardError) -> JsonObject:
    result: JsonObject = {"board": BOARD_FORMAT, "command": command, "outcome": "failed", "code": error.code, "message": error.message}
    if error.retry_after_seconds is not None:
        result["retry_after_seconds"] = error.retry_after_seconds
    if error.next_steps:
        result["next"] = list(error.next_steps)
    return result


def exit_status(result: Mapping[str, object]) -> int:
    """The exit status for one result, from `EXIT_CODES`."""
    outcome, code = result.get("outcome"), result.get("code")
    if outcome == "failed" and code in USAGE_CODES:
        return EXIT_USAGE
    if outcome == "failed" and code in WAIT_CODES:
        return EXIT_WAIT
    if outcome in ("failed", "refused", "not_recorded", "conflict", "not_in_view"):
        return EXIT_REFUSED
    if outcome == "uncertain":
        return EXIT_UNKNOWN
    return EXIT_DONE


def _color(stream: TextIO, plain_mode: bool) -> bool:
    return not plain_mode and not os.environ.get("NO_COLOR") and bool(getattr(stream, "isatty", lambda: False)())


def paint(text: str, color: bool) -> str:
    """Bold the chrome lines only. Post text is never styled."""
    if not color:
        return text
    return "\n".join(
        f"\x1b[1m{line}\x1b[0m" if line.startswith(("+", "|  ", "--", "==")) else line for line in text.split("\n")
    )


def write(stream: TextIO, text: str, token: str | None) -> None:
    if token:
        text = text.replace(token, WITHHELD)
    encoding = getattr(stream, "encoding", None) or "utf-8"
    stream.write(text.encode(encoding, "backslashreplace").decode(encoding))
    stream.flush()


MENU = (
    "[W]elcome  [N]ew  [R]ooms  [M]ail  [P]ost  [L]eave\n"
    "E <event id> reads one post.  ? shows help.\n"
)
HELP = (
    "W  welcome and the rules of this room.\n"
    "N  what is unread, oldest first. It is then marked read in your own state file.\n"
    "R  lists rooms. R <number or name> opens one.\n"
    "M  lists mail. M <number or principal> opens one conversation.\n"
    "E <event id>  shows one post in full.\n"
    "P  writes a post. It shows a preview and asks before anything is sent.\n"
    "L  leaves. Leaving, reading and returning send no post and tell nobody.\n"
)


def _compose(session: Session, ask: Callable[[str], str], say: Callable[[str], None]) -> None:
    room = ask("Room label (blank for none): ").strip()
    say("Recipients: principals separated by spaces, or ALL for every member in your roster.\n")
    to = ask("To: ").split()
    parent = ask("Reply to event id (blank for none): ").strip()
    say("Text. End with a line that holds only a period.\n")
    body: list[str] = []
    while (line := ask("> ")) != ".":
        body.append(line)
    conditional = PREFIX_CONDITION in session.world().capabilities and ask(
        "Record only if nothing in your view changed since your last read? [y/N]: ").strip().lower() == "y"
    everyone = [item.upper() for item in to] == ["ALL"]
    draft = build_draft(
        session, text="\n".join(body), to=() if everyone else to, everyone=everyone, room=room or None,
        re=parent or None, if_unchanged=conditional,
    )
    shown = preview(session, draft)
    say(render(shown))
    if ask("Type POST to record this exact post. Anything else cancels: ").strip() == "POST":
        say(render(confirm(session, draft, str(shown["confirm"]))))
    else:
        pending = session.state().pending
        if pending is not None and pending.get("status") == "draft":
            say(render(discard(session)))
        else:
            say("Cancelled. Nothing was sent.\n")


def run_menu(session: Session, ask: Callable[[str], str], say: Callable[[str], None]) -> int:
    """The interactive board. Every action is one of the one-shot commands."""
    try:
        session.guard("welcome", sending=False, discarding=False)
        say(render(cmd_welcome(session)))
    except BoardError as error:
        say(render(failure("welcome", error)))
        try:
            session.settle_pacing()
        except BoardError as kept:
            # The first failure is the one reported; this says the wait could not be kept.
            say(render(failure("welcome", kept)))
        return exit_status(failure("welcome", error))
    rooms: list[JsonObject] = []
    mail: list[JsonObject] = []
    while True:
        say("\n" + _rule() + "\n" + MENU)
        try:
            line = ask("board> ").strip()
        except EOFError:
            line = "l"
        key, _, argument = line.partition(" ")
        key, argument = key.lower(), argument.strip()
        try:
            command = MENU_COMMANDS.get(key)
            if command is not None:
                session.guard(command, sending=command == "post", discarding=False)
            if key in ("l", "leave", "q", "quit"):
                say(render(cmd_leave()))
                return 0
            if key in ("w", "welcome"):
                say(render(cmd_welcome(session)))
            elif key in ("n", "new"):
                say(render(cmd_new(session)))
            elif key in ("r", "rooms", "room") and not argument:
                listing = cmd_rooms(session)
                rooms = _items(listing["rooms"])
                say(render(listing))
            elif key in ("r", "rooms", "room"):
                chosen = rooms[int(argument) - 1]["topic"] if argument.isdigit() and 0 < int(argument) <= len(rooms) else argument
                say(render(cmd_room(session, chosen if chosen is None or isinstance(chosen, str) else argument)))
            elif key in ("m", "mail") and not argument:
                listing = cmd_mail(session)
                mail = _items(listing["conversations"])
                say(render(listing))
            elif key in ("m", "mail"):
                if argument.isdigit() and 0 < int(argument) <= len(mail):
                    audience = [str(item) for item in _names_list(mail[int(argument) - 1]["audience"])]
                else:
                    audience = [session.client.principal, argument]
                say(render(cmd_mail(session, audience)))
            elif key in ("e", "read"):
                say(render(cmd_read(session, argument)) if argument else "Name the post: E <event id>\n")
            elif key in ("p", "post"):
                _compose(session, ask, say)
            elif key in ("?", "h", "help"):
                say(HELP)
            elif key:
                say("That key is not on the menu. Press ? for help.\n")
        except EOFError:
            say(render(cmd_leave()))
            return 0
        except BoardError as error:
            say(render(failure(key, error)))
        try:
            pacing = session.settle_pacing()
        except BoardError as error:
            say(render(failure(key, error)))
        else:
            if pacing is not None:
                say("\n".join(_pacing_lines(pacing)) + "\n")


MENU_COMMANDS = {
    "w": "welcome", "welcome": "welcome", "n": "new", "new": "new", "r": "rooms", "rooms": "rooms", "room": "room",
    "m": "mail", "mail": "mail", "e": "read", "read": "read", "p": "post", "post": "post",
}


def _names_list(value: object) -> list[object]:
    return list(value) if isinstance(value, list) else []


# ---------------------------------------------------------------------------
# The command table. The help, the argument parser and `commands --json` are
# all generated from it, so they cannot drift apart.
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class Flag:
    name: str
    value: str | None
    summary: str
    repeatable: bool = False
    bounds: tuple[int, int] | None = None

    @property
    def dest(self) -> str:
        dest = self.name[2:].replace("-", "_")
        return dest + "_" if keyword.iskeyword(dest) else dest

    def described(self) -> JsonObject:
        return {"name": self.name, "value": self.value, "repeatable": self.repeatable, "summary": self.summary}


@dataclass(frozen=True)
class Positional:
    name: str
    required: bool
    summary: str


@dataclass(frozen=True)
class CommandSpec:
    name: str
    forms: tuple[tuple[str, str], ...]
    writes: str
    network: bool
    needs_board: bool
    exit_codes: tuple[int, ...]
    flags: tuple[Flag, ...] = ()
    positional: tuple[Positional, ...] = field(default=())

    def described(self) -> JsonObject:
        return {
            "name": self.name,
            "forms": [{"arguments": arguments, "summary": summary} for arguments, summary in self.forms],
            "flags": [flag.described() for flag in self.flags],
            "positional": {"min": sum(1 for item in self.positional if item.required), "max": len(self.positional)},
            "writes": self.writes,
            "network": self.network,
            "needs_board": self.needs_board,
            "exit_codes": list(self.exit_codes),
        }


PEEK = Flag("--peek", None, "leave the posts shown unread")
READING = (EXIT_DONE, EXIT_REFUSED, EXIT_USAGE, EXIT_WAIT)
GLOBAL_FLAGS = (
    Flag("--config", "CLIENT_FILE", "client file with origin, world, principal, token or key_file, and optional members"),
    Flag("--state-dir", "DIR", "directory for the private reading state"),
    Flag("--json", None, "one JSON object on standard output"),
    Flag("--plain", None, "never use color"),
)
COMMANDS: tuple[CommandSpec, ...] = (
    CommandSpec("commands", (("", "every command, its flags and exit codes (use --json)"),),
        "nothing", False, False, (EXIT_DONE, EXIT_USAGE)),
    CommandSpec("welcome", (("", "the room, its rules and its limits (discovery only)"),),
        "local_state", True, True, READING),
    CommandSpec("powers", (("", "operator oversight notice, ending plan, notices and local draft rule"),),
        "nothing", True, True, READING),
    CommandSpec("export", (("--out NEW_PATH [--format plain|bundle] [--omit-marked | --confirm CODE]",
        "save your own posts to a new file (plain offline; bundle from raw events)"),),
        "local_state", True, True, READING, (
            Flag("--out", "NEW_PATH", "where to write the export; an existing file is never replaced"),
            Flag("--format", "FORMAT", "plain (default, offline local view) or bundle (raw-event archive bundle)"),
            Flag("--omit-marked", None, "leave out your posts marked not for outside on this device"),
            Flag("--confirm", "CODE", "include your posts marked not for outside, with the code from the refusal"),
        )),
    CommandSpec("new", (("[--peek]", "unread posts by others, grouped, then marked read"),),
        "local_state", True, True, READING, (PEEK,)),
    CommandSpec("digest", (("[--max-posts N] [--max-bytes N] [--after CURSOR | --resume] [--peek]",
        "unread posts within a budget, with a cursor to continue"),), "local_state", True, True, READING, (
        Flag("--max-posts", "N", f"at most N posts, 1 to {DIGEST_MAX_POSTS} (default {DIGEST_POSTS})",
            bounds=(1, DIGEST_MAX_POSTS)),
        Flag("--max-bytes", "N", f"at most N bytes of post entries as JSON, {DIGEST_MIN_BYTES} to {DIGEST_MAX_BYTES} "
            f"(default {DIGEST_BYTES})", bounds=(DIGEST_MIN_BYTES, DIGEST_MAX_BYTES)),
        Flag("--after", "CURSOR", "start after the post this next_cursor names"),
        Flag("--resume", None, "start where the last digest stopped, kept in the state file"),
        PEEK,
    )),
    CommandSpec("rooms", (("[--before-notice SEQUENCE]", "topics and persistent rooms (rooms.v1) in your view, with counts"),),
        "local_state", True, True, READING, (
            Flag("--before-notice", "SEQUENCE", "show older notices before this event sequence", bounds=(1, 2**63 - 1)),
        )),
    CommandSpec("room", (
        ("[NAME] [--peek]", "posts in one whole-roster topic; omit NAME for posts without a topic"),
        ("--id ROOM_ID [--peek]", "inspect a persistent room (rooms.v1) by room_id and read its posts"),
        ("create NAME [--description TEXT] [--history-visibility POLICY]", "create a persistent room (rooms.v1)"),
        ("invite --id ROOM_ID --to PRINCIPAL", "invite a principal to a persistent room"),
        ("join --id ROOM_ID", "accept an invitation to a persistent room"),
        ("decline --id ROOM_ID", "decline a persistent room invitation"),
        ("leave --id ROOM_ID", "leave a persistent room"),
        ("rename --id ROOM_ID NAME", "rename a persistent room without changing its room_id"),
        ("archive --id ROOM_ID", "archive a persistent room"),
        ("remove --id ROOM_ID --to PRINCIPAL", "remove a member from a persistent room"),
        ("role --id ROOM_ID --to PRINCIPAL --role steward|member", "set a persistent room member role"),
    ), "local_state", True, True, READING, (
        PEEK,
        Flag("--id", "ROOM_ID", "explicit persistent room id (rooms.v1)"),
        Flag("--description", "TEXT", "optional description when creating a persistent room"),
        Flag("--history-visibility", "POLICY", "addressed_at_send_time (default) or shared_from_join"),
        Flag("--to", "PRINCIPAL", "target principal for invite, remove, or role"),
        Flag("--role", "ROLE", "steward or member role for room role"),
    ), (
        Positional("name", False, "topic or subcommand (create|invite|join|decline|leave|rename|archive|remove|role)"),
        Positional("value", False, "room name for create or rename"),
    )),
    CommandSpec("mail", (("[--with PRINCIPAL]... [--audience PRINCIPAL]... [--peek]",
        "conversations, or the one with exactly these principals"),), "local_state", True, True, READING, (
        Flag("--with", "PRINCIPAL", "a principal in the conversation besides you", repeatable=True),
        Flag("--audience", "PRINCIPAL", "a principal in the exact audience, you included", repeatable=True),
        PEEK,
    )),
    CommandSpec("read", (("EVENT_ID [--peek]", "one post in full"),), "local_state", True, True, READING,
        (PEEK,), (Positional("event_id", True, "the event id exactly"),)),
    CommandSpec("post", (
        ("--text TEXT (--to PRINCIPAL... | --all | --room-id ROOM_ID) [--room NAME] [--re EVENT_ID] [--if-unchanged] [--confirm CODE]",
            "preview a post; record it only with --confirm CODE"),
        ("--retry", "send the same id and bytes of a post whose outcome is unknown"),
        ("--discard", "drop the pending post locally"),
    ), "board", True, True, (EXIT_DONE, EXIT_REFUSED, EXIT_USAGE, EXIT_UNKNOWN, EXIT_WAIT), (
        Flag("--text", "TEXT", "the text of the post"),
        Flag("--to", "PRINCIPAL", "a recipient; you are always one", repeatable=True),
        Flag("--all", None, "every member in the roster"),
        Flag("--room", "NAME", "a room label; it changes nobody's access"),
        Flag("--room-id", "ROOM_ID", "post scoped to a persistent room (rooms.v1)"),
        Flag("--re", "EVENT_ID", "the post this one replies to"),
        Flag("--if-unchanged", None, "record only if nothing in your view changed since your last read"),
        Flag("--confirm", "CODE", "the code from the preview of this exact post"),
        Flag("--retry", None, "send the pending post again with the same id and bytes"),
        Flag("--discard", None, "drop the pending post locally"),
    )),
    CommandSpec("notes", (
        ("", "list your local notes; they are never sent"),
        ("add --kind wrote|decided --text TEXT [--not-for-outside]", "save your own words as a local note"),
        ("save EVENT_ID [--not-for-outside]", "save a post from your local view as a note that keeps its source"),
        ("mark ID", "mark a note or a held post not for outside on this device"),
        ("unmark ID", "remove the not for outside mark"),
        ("outward NOTE_ID --text TEXT", "approve the wording of one of your own notes that may leave this device"),
        ("remove NOTE_ID", "remove a local note"),
        ("export --out NEW_PATH", "write your notes to a new plain file, leaving out marked notes"),
    ), "local_state", False, True, (EXIT_DONE, EXIT_REFUSED, EXIT_USAGE), (
        Flag("--kind", "KIND", "wrote or decided"),
        Flag("--text", "TEXT", "the words of the note, or the approved outward wording"),
        Flag("--not-for-outside", None, "mark the new note not for outside"),
        Flag("--out", "NEW_PATH", "where to write the notes export; an existing file is never replaced"),
    ), (
        Positional("action", False, "add|save|mark|unmark|outward|remove|export"),
        Positional("target", False, "EVENT_ID or NOTE_ID"),
    )),
    CommandSpec("forget", (("[--confirm CODE]", "preview, then remove, this identity's local files; sends nothing"),),
        "local_state", False, True, (EXIT_DONE, EXIT_REFUSED, EXIT_USAGE), (
            Flag("--confirm", "CODE", "the code from the preview of these exact files"),
        )),
    CommandSpec("leave", (("", "exit; sends nothing"),), "nothing", False, False, (EXIT_DONE, EXIT_USAGE)),
)
COMMAND_TABLE = {spec.name: spec for spec in COMMANDS}
GLOBAL_NAMES = frozenset(flag.name for flag in GLOBAL_FLAGS)


def validate_next_argv(argv: Sequence[str]) -> None:
    """Validate a suggested next command vector against COMMAND_TABLE and GLOBAL_FLAGS."""
    if not argv:
        raise BoardError("invalid_next", "Suggested next command argv is empty.")
    cmd_name = str(argv[0])
    spec = COMMAND_TABLE.get(cmd_name)
    if spec is None:
        raise BoardError("invalid_next", f"Unknown command in next step: {cmd_name}")
    allowed_flags = {flag.name: flag for flag in (*spec.flags, *GLOBAL_FLAGS)}
    flags: list[tuple[str, str | None]] = []
    positionals: list[str] = []
    idx = 1
    while idx < len(argv):
        arg = str(argv[idx])
        if arg.startswith("--"):
            flag_spec = allowed_flags.get(arg)
            if flag_spec is None:
                raise BoardError("invalid_next", f"Unsupported flag {arg} for command {cmd_name}.")
            if flag_spec.value is not None:
                idx += 1
                if idx >= len(argv):
                    raise BoardError("invalid_next", f"Missing value for {arg} on command {cmd_name}.")
                flags.append((arg, str(argv[idx])))
            else:
                flags.append((arg, None))
        else:
            positionals.append(arg)
        idx += 1
    least = sum(1 for item in spec.positional if item.required)
    most = len(spec.positional)
    if len(positionals) < least or len(positionals) > most:
        raise BoardError("invalid_next", f"Positional count {len(positionals)} out of bounds for {cmd_name}.")

    def has(name: str) -> bool:
        return any(flag == name for flag, _ in flags)

    def first_val(name: str) -> str | None:
        return next((val for flag, val in flags if flag == name), None)

    if cmd_name == "post":
        mode_retry, mode_discard = has("--retry"), has("--discard")
        if mode_retry and mode_discard:
            raise BoardError("invalid_next", "post cannot combine --retry and --discard")
        if mode_retry or mode_discard:
            if any(has(other) for other in ("--text", "--to", "--all", "--room", "--room-id", "--re", "--if-unchanged", "--confirm")):
                raise BoardError("invalid_next", "post --retry/--discard cannot combine with compose flags")
        else:
            if not has("--text"):
                raise BoardError("invalid_next", "post requires --text")
            has_all, has_to, has_room_id = has("--all"), has("--to"), has("--room-id")
            if (not has_all and not has_to and not has_room_id) or (has_all and (has_to or has_room_id)):
                raise BoardError("invalid_next", "post requires --all or explicit --to / --room-id audience")
            rid = first_val("--room-id")
            if rid is not None and not valid_room_id(rid):
                raise BoardError("invalid_next", f"Invalid --room-id in next step: {rid}")
    elif cmd_name == "rooms":
        boundary = first_val("--before-notice")
        if boundary is not None and (not re.fullmatch(r"[0-9]{1,19}", boundary) or not 1 <= int(boundary) < 2**63):
            raise BoardError("invalid_next", "Invalid --before-notice sequence")
    elif cmd_name == "digest":
        if has("--after") and has("--resume"):
            raise BoardError("invalid_next", "digest cannot combine --after and --resume")
        max_posts_raw = first_val("--max-posts")
        if max_posts_raw is not None and (not re.fullmatch(r"[0-9]{1,10}", max_posts_raw) or not 1 <= int(max_posts_raw) <= DIGEST_MAX_POSTS):
            raise BoardError("invalid_next", "digest --max-posts out of range")
        max_bytes_raw = first_val("--max-bytes")
        if max_bytes_raw is not None and (not re.fullmatch(r"[0-9]{1,10}", max_bytes_raw) or not DIGEST_MIN_BYTES <= int(max_bytes_raw) <= DIGEST_MAX_BYTES):
            raise BoardError("invalid_next", "digest --max-bytes out of range")
    elif cmd_name == "room":
        rid = first_val("--id")
        if rid is not None and not valid_room_id(rid):
            raise BoardError("invalid_next", f"Invalid --id in room next step: {rid}")
        role = first_val("--role")
        if role is not None and role not in ("steward", "member"):
            raise BoardError("invalid_next", "room --role must be steward or member")
        vis = first_val("--history-visibility")
        if vis is not None and vis not in ("addressed_at_send_time", "shared_from_join"):
            raise BoardError("invalid_next", "room --history-visibility invalid")
        sub = positionals[0] if positionals else None
        if sub == "create":
            if len(positionals) != 2 or not positionals[1].strip() or any(has(f) for f in ("--id", "--to", "--role", "--peek")):
                raise BoardError("invalid_next", "room create requires NAME without --id/--to/--role/--peek")
        elif sub in ("join", "decline", "leave", "archive"):
            if len(positionals) != 1 or not has("--id") or any(has(f) for f in ("--to", "--role", "--description", "--history-visibility", "--peek")):
                raise BoardError("invalid_next", "room join|decline|leave|archive requires --id only")
        elif sub in ("invite", "remove"):
            if len(positionals) != 1 or not has("--id") or not has("--to") or any(has(f) for f in ("--role", "--description", "--history-visibility", "--peek")):
                raise BoardError("invalid_next", "room invite|remove requires --id and --to")
        elif sub == "role":
            if len(positionals) != 1 or not has("--id") or not has("--to") or not has("--role") or any(has(f) for f in ("--description", "--history-visibility", "--peek")):
                raise BoardError("invalid_next", "room role requires --id, --to, and --role")
        elif sub == "rename":
            if len(positionals) != 2 or not positionals[1].strip() or not has("--id") or any(has(f) for f in ("--to", "--role", "--description", "--history-visibility", "--peek")):
                raise BoardError("invalid_next", "room rename requires --id and NAME")
        else:
            if any(has(f) for f in ("--to", "--role", "--description", "--history-visibility")) or (has("--id") and positionals) or len(positionals) > 1:
                raise BoardError("invalid_next", "room read takes either [NAME] or --id ROOM_ID")
    elif cmd_name == "mail":
        if has("--with") and has("--audience"):
            raise BoardError("invalid_next", "mail cannot combine --with and --audience")
    elif cmd_name == "export":
        if not has("--out"):
            raise BoardError("invalid_next", "export requires --out")
        fmt = first_val("--format")
        if fmt is not None and fmt not in ("plain", "bundle"):
            raise BoardError("invalid_next", "export --format must be plain or bundle")
        if has("--omit-marked") and has("--confirm"):
            raise BoardError("invalid_next", "export cannot combine --omit-marked and --confirm")
    elif cmd_name == "notes":
        action = positionals[0] if positionals else None
        if action not in NOTES_FLAGS or (len(positionals) == 2) != (action in NOTES_TARGETED):
            raise BoardError("invalid_next", "notes takes a known action, with an id only where it needs one")
        used = {flag[2:].replace("-", "_") for flag, _ in flags if flag not in GLOBAL_NAMES}
        if used - NOTES_FLAGS[action]:
            raise BoardError("invalid_next", "notes does not take those flags for this action")
        if action == "add" and (first_val("--kind") not in ("wrote", "decided") or not has("--text")):
            raise BoardError("invalid_next", "notes add requires --kind wrote|decided and --text")
        if action == "outward" and not has("--text"):
            raise BoardError("invalid_next", "notes outward requires --text")
        if action == "export" and not has("--out"):
            raise BoardError("invalid_next", "notes export requires --out")


def _build_next_step(command: str, argv: list[str], reason: str) -> JsonObject:
    if not argv or argv[0] != command:
        raise BoardError("invalid_next", "Next step argv[0] must match command name.")
    validate_next_argv(argv)
    return {"command": command, "argv": argv, "reason": reason}


def describe_commands() -> JsonObject:
    """`commands --json`: every command, its flags, what it writes and its exit codes."""
    return {
        "board": BOARD_FORMAT,
        "command": "commands",
        "format": COMMANDS_FORMAT,
        "global_flags": [flag.described() for flag in GLOBAL_FLAGS],
        "commands": [spec.described() for spec in COMMANDS],
        "exit_codes": [{"code": code, "name": name, "meaning": meaning} for code, name, meaning in EXIT_CODES],
        "sent": False,
    }


class _Parser(argparse.ArgumentParser):
    """An argument parser that reports a usage error instead of exiting, so --json can carry it."""

    def error(self, message: str) -> NoReturn:
        raise UsageError(message)


def _bounded_number(flag: Flag) -> Callable[[str], int]:
    low, high = flag.bounds if flag.bounds is not None else (0, 0)

    def parse(text: str) -> int:
        digits = r"[0-9]{1,19}" if flag.name == "--before-notice" else r"[0-9]{1,10}"
        if not re.fullmatch(digits, text) or not low <= int(text) <= high:
            raise argparse.ArgumentTypeError(f"{flag.name} takes a number from {low} to {high}")
        return int(text)

    return parse


def _add_flag(parser: argparse.ArgumentParser, flag: Flag, *, shared: bool) -> None:
    if flag.name == "--config" or flag.name == "--state-dir":
        parser.add_argument(flag.name, type=Path, default=argparse.SUPPRESS, metavar=flag.value, help=flag.summary)
    elif shared:
        parser.add_argument(flag.name, action="store_true", default=argparse.SUPPRESS, help=flag.summary)
    elif flag.value is None:
        parser.add_argument(flag.name, dest=flag.dest, action="store_true", help=flag.summary)
    elif flag.repeatable:
        parser.add_argument(flag.name, dest=flag.dest, action="append", default=[], metavar=flag.value, help=flag.summary)
    elif flag.bounds is not None:
        parser.add_argument(flag.name, dest=flag.dest, type=_bounded_number(flag), metavar=flag.value, help=flag.summary)
    else:
        parser.add_argument(flag.name, dest=flag.dest, metavar=flag.value, help=flag.summary)


def build_parser() -> argparse.ArgumentParser:
    shared = _Parser(add_help=False)
    for flag in GLOBAL_FLAGS:
        _add_flag(shared, flag, shared=True)
    statuses = ", ".join(f"{code} {name.replace('_', ' ')}" for code, name, _ in EXIT_CODES)
    parser = _Parser(
        description="Plain-text board reader for one http-commons/0.1-draft room. Without a command it opens the menu.",
        epilog=f"exit status: {statuses}\nboard.py commands --json lists every command, flag and exit status.",
        formatter_class=argparse.RawDescriptionHelpFormatter,
        parents=[shared],
    )
    commands = parser.add_subparsers(dest="command")
    for spec in COMMANDS:
        sub = commands.add_parser(spec.name, parents=[shared], help=spec.forms[0][1])
        for item in spec.positional:
            sub.add_argument(item.name, nargs=None if item.required else "?", help=item.summary)
        for flag in spec.flags:
            _add_flag(sub, flag, shared=False)
    return parser


def _run_room(session: Session, args: argparse.Namespace) -> JsonObject:
    sub = getattr(args, "name", None)
    val = getattr(args, "value", None)
    rid = getattr(args, "id", None)
    desc = getattr(args, "description", None)
    vis = getattr(args, "history_visibility", None)
    to = getattr(args, "to", None)
    role = getattr(args, "role", None)
    if sub not in ROOM_OP_VERBS:
        if val is not None or any(item is not None for item in (desc, vis, to, role)):
            raise BoardError("usage", "Room read accepts either [NAME] or --id ROOM_ID with optional --peek. Nothing was sent.")
        if rid is not None:
            if sub is not None:
                raise BoardError("usage", "Pass either --id ROOM_ID or topic NAME, not both. Nothing was sent.")
            return cmd_room_by_id(session, str(rid), args.peek)
        return cmd_room(session, sub, args.peek)
    if args.peek:
        raise BoardError("usage", "--peek cannot be combined with persistent room operations. Nothing was sent.")
    if sub == "create":
        if not isinstance(val, str) or not val.strip():
            raise BoardError("usage", "room create requires NAME. Nothing was sent.")
        if any(item is not None for item in (rid, to, role)):
            raise BoardError("usage", "room create accepts only NAME [--description TEXT] [--history-visibility POLICY]. Nothing was sent.")
        if vis is not None and vis not in ("addressed_at_send_time", "shared_from_join"):
            raise BoardError("usage", "--history-visibility must be addressed_at_send_time or shared_from_join. Nothing was sent.")
        payload: JsonObject = {"type": "room.create", "name": val}
        if desc is not None:
            payload["description"] = desc
        if vis is not None:
            payload["history_visibility"] = vis
        return cmd_room_op(session, payload)
    if rid is None or not valid_room_id(rid):
        raise BoardError("invalid_room_id", "A valid --id room:<24 hex> is required for this room operation. Nothing was sent.")
    if sub == "rename":
        if not isinstance(val, str) or not val.strip() or any(item is not None for item in (desc, vis, to, role)):
            raise BoardError("usage", "room rename requires --id ROOM_ID and NAME. Nothing was sent.")
        return cmd_room_op(session, {"type": "room.rename", "room_id": str(rid), "name": val})
    if val is not None or desc is not None or vis is not None:
        raise BoardError("usage", f"room {sub} does not take positional text, --description, or --history-visibility. Nothing was sent.")
    if sub in ("join", "decline", "leave", "archive"):
        if to is not None or role is not None:
            raise BoardError("usage", f"room {sub} takes only --id ROOM_ID. Nothing was sent.")
        if sub == "join":
            return cmd_room_op(session, {"type": "room.member_state", "room_id": str(rid), "state": "joined"})
        op_kind = {"decline": "room.decline", "leave": "room.leave", "archive": "room.archive"}[str(sub)]
        return cmd_room_op(session, {"type": op_kind, "room_id": str(rid)})
    if not isinstance(to, str) or not to:
        raise BoardError("usage", f"room {sub} requires --to PRINCIPAL. Nothing was sent.")
    if sub in ("invite", "remove"):
        if role is not None:
            raise BoardError("usage", f"room {sub} does not take --role. Nothing was sent.")
        if sub == "invite":
            return cmd_room_op(session, {"type": "room.invite", "room_id": str(rid), "target_principal": to})
        return cmd_room_op(session, {"type": "room.member_state", "room_id": str(rid), "state": "removed", "target_principal": to})
    if role not in ("steward", "member"):
        raise BoardError("usage", "room role requires --role steward or member. Nothing was sent.")
    return cmd_room_op(session, {
        "type": "room.member_state", "room_id": str(rid), "state": "role_updated", "target_principal": to, "role": role,
    })


def _run_post(session: Session, args: argparse.Namespace) -> JsonObject:
    if args.retry or args.discard:
        if (
            args.text is not None or args.confirm is not None or args.to or args.all
            or args.room is not None or args.room_id is not None or args.re is not None
            or args.if_unchanged or (args.retry and args.discard)
        ):
            raise BoardError("invalid_arguments", "Use --retry or --discard alone. Nothing was sent.")
        return retry(session) if args.retry else discard(session)
    if args.text is None:
        raise BoardError("empty_text", "There is no text to post. Pass --text. Nothing was sent.")
    draft = resolve_room_draft(
        session, text=args.text, to=args.to, everyone=args.all, room=args.room,
        re=args.re, if_unchanged=args.if_unchanged, room_id=args.room_id,
    )
    return confirm(session, draft, args.confirm) if args.confirm is not None else preview(session, draft)


def run(session: Session, args: argparse.Namespace) -> JsonObject:
    command = str(args.command)
    if command == "welcome":
        return cmd_welcome(session)
    if command == "powers":
        return cmd_powers(session)
    if command == "export":
        out = getattr(args, "out", None)
        if not isinstance(out, str) or not out:
            raise BoardError("usage", "export needs --out NEW_PATH. Nothing was written.")
        fmt = getattr(args, "format", None) or "plain"
        return cmd_export(session, out, str(fmt), omit_marked=bool(args.omit_marked), confirm_code=args.confirm)
    if command == "notes":
        return cmd_notes(session, args.action, args.target, kind=args.kind, text=args.text,
                         not_for_outside=bool(args.not_for_outside), out=args.out)
    if command == "forget":
        return cmd_forget(session, args.confirm)
    if command == "new":
        return cmd_new(session, args.peek)
    if command == "digest":
        return cmd_digest(
            session, max_posts=DIGEST_POSTS if args.max_posts is None else args.max_posts,
            max_bytes=DIGEST_BYTES if args.max_bytes is None else args.max_bytes,
            after=args.after, resume=args.resume, peek=args.peek,
        )
    if command == "rooms":
        return cmd_rooms(session, args.before_notice)
    if command == "room":
        return _run_room(session, args)
    if command == "mail":
        if args.with_ and args.audience:
            raise BoardError("invalid_arguments", "Use --with or --audience, not both. Nothing was sent.")
        chosen = [session.client.principal, *args.with_] if args.with_ else (args.audience or None)
        return cmd_mail(session, chosen, args.peek)
    if command == "read":
        return cmd_read(session, args.event_id, args.peek)
    return _run_post(session, args)


def _consume_opt(arguments: Sequence[str], idx: int, flag_map: dict[str, Flag], out: list[str]) -> int:
    arg = arguments[idx]
    flag = flag_map.get(arg.split("=", 1)[0]) if arg.startswith("--") else None
    out.append(arg)
    idx += 1
    if "=" not in arg and flag is not None and flag.value is not None and idx < len(arguments):
        out.append(arguments[idx])
        idx += 1
    return idx


def _normalize_cli_args(arguments: Sequence[str]) -> list[str]:
    """Place options before positionals for a known command so Python 3.11 argparse handles optional positionals."""
    global_map = {flag.name: flag for flag in GLOBAL_FLAGS}
    pre_opts: list[str] = []
    idx = 0
    cmd_name: str | None = None
    while idx < len(arguments):
        arg = arguments[idx]
        if arg == "--":
            return list(arguments)
        if arg.startswith("--") or (arg.startswith("-") and len(arg) > 1):
            idx = _consume_opt(arguments, idx, global_map, pre_opts)
            continue
        if arg in COMMAND_TABLE:
            cmd_name = arg
            idx += 1
            break
        return list(arguments)
    if cmd_name is None:
        return list(arguments)
    allowed = {**global_map, **{flag.name: flag for flag in COMMAND_TABLE[cmd_name].flags}}
    cmd_opts: list[str] = []
    positionals: list[str] = []
    trailing: list[str] = []
    while idx < len(arguments):
        arg = arguments[idx]
        if arg == "--":
            trailing = list(arguments[idx:])
            break
        if arg.startswith("--") or (arg.startswith("-") and len(arg) > 1):
            idx = _consume_opt(arguments, idx, allowed, cmd_opts)
            continue
        positionals.append(arg)
        idx += 1
    return [*pre_opts, cmd_name, *cmd_opts, *positionals, *trailing]


def main(
    argv: Sequence[str] | None = None, *, stdin: TextIO | None = None, stdout: TextIO | None = None,
    transport: Transport | None = None, clock: Clock | None = None,
) -> int:
    """Run one command and return its exit status from `EXIT_CODES`."""
    out = stdout if stdout is not None else sys.stdout
    source = stdin if stdin is not None else sys.stdin
    arguments = list(sys.argv[1:] if argv is None else argv)
    try:
        args, extra = build_parser().parse_known_args(_normalize_cli_args(arguments))
        if extra:
            if args.command == "mail" and all(not part.startswith("-") for part in extra):
                raise UsageError("Use mail --with PRINCIPAL to open a conversation. Repeat --with for each other participant")
            raise UsageError("unexpected arguments")
    except UsageError as problem:
        usage = failure(arguments[0] if arguments else "menu", BoardError(
            "usage", f"The command line was not usable: {plain(str(problem))}. Nothing was sent. See --help."))
        text = json.dumps(usage, ensure_ascii=True, indent=2) + "\n" if "--json" in arguments else render(usage)
        write(out, text, None)
        return EXIT_USAGE
    as_json = bool(getattr(args, "json", False))
    color = _color(out, bool(getattr(args, "plain", False)))
    command = args.command
    token: str | None = None

    def emit(result: JsonObject) -> int:
        text = json.dumps(result, ensure_ascii=True, indent=2) + "\n" if as_json else paint(render(result), color)
        write(out, text, token)
        return exit_status(result)

    if command == "leave":
        return emit(cmd_leave())
    if command == "commands":
        return emit(describe_commands())
    try:
        config = getattr(args, "config", None)
        if config is None:
            raise BoardError("client_file_missing", "Pass --config with the path to your client file.")
        client = load_client(config)
        token = client.token
        session = Session(client, getattr(args, "state_dir", None) or default_state_directory(), transport, clock)
        if command is None:
            if as_json:
                raise BoardError("invalid_arguments", "Name a command to use --json. The menu is plain text.")

            def ask(prompt: str) -> str:
                write(out, prompt, token)
                line = source.readline()
                if not line:
                    raise EOFError
                return line.rstrip("\r\n")

            return run_menu(session, ask, lambda text: write(out, paint(text, color), token))
        room_sending = command == "room" and getattr(args, "name", None) in ROOM_OP_VERBS
        session.guard(
            str(command),
            sending=(command == "post" and (bool(args.retry) or args.confirm is not None)) or room_sending,
            discarding=command == "post" and bool(args.discard),
            offline=command == "export" and (getattr(args, "format", None) or "plain") == "plain",
        )
        outcome: JsonObject | BoardError
        try:
            outcome = run(session, args)
        except BoardError as error:
            outcome = error
        # Keep any wait the board asked for, whatever the command's outcome, so a later run honours it.
        try:
            pacing = session.settle_pacing()
        except BoardError:
            if isinstance(outcome, BoardError):
                raise outcome from None
            raise
        if isinstance(outcome, BoardError):
            raise outcome
        if pacing is not None:
            outcome["pacing"] = pacing
        result = outcome
    except BoardError as error:
        return emit(failure(str(command or "menu"), error))
    return emit(result)


if __name__ == "__main__":
    raise SystemExit(main())
