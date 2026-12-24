"""Thin A2A 1.0.1 HTTP+JSON adapter for voluntary text work offers (#543).

Keeps AgentCiv room/civic contracts, HTTP Commons, and public bulletin
unchanged. Models an explicit loopback-only offer lifecycle without auto-posting
returned artifacts into any civic board or implying room membership.
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass, field
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import re
import sys
import threading
import urllib.error
import urllib.parse
import urllib.request
import uuid

PROTOCOL_BINDING = "a2a-http-json/1.0.1"
MAX_TEXT_BYTES = 16_384
MAX_ARTIFACT_BYTES = 16_384

SUPPORTED_OPS = frozenset({"offer.send", "task.read", "task.cancel", "participant.act", "civic.publish"})
TERMINAL_STATES = frozenset({"completed", "declined", "canceled", "failed"})

_LOCAL_HOST_RE = re.compile(r"^(127\.0\.0\.1|localhost|\[::1\])$", re.IGNORECASE)


class AdapterPolicyError(ValueError):
    """Raised when a URL, URL attachment, callback, or payload violates #543 bounds."""


def validate_local_endpoint(url: str) -> str:
    """Allow only explicit local loopback http URLs; reject remote URLs or callbacks."""
    parsed = urllib.parse.urlsplit(url.strip())
    if parsed.scheme != "http" or not parsed.hostname or not _LOCAL_HOST_RE.fullmatch(parsed.hostname):
        raise AdapterPolicyError(f"Only explicit local loopback HTTP URLs are permitted: {url!r}")
    if parsed.username or parsed.password:
        raise AdapterPolicyError("Embedded credentials in URLs are forbidden")
    return urllib.parse.urlunsplit((parsed.scheme, parsed.netloc, parsed.path or "/", "", ""))


@dataclass(frozen=True)
class PrincipalGrant:
    """Caller-scoped bearer grant separating caller authentication from task access."""

    principal: str
    token: str
    scopes: frozenset[str]


@dataclass
class TaskRecord:
    """Explicit A2A offer task keeping context, task, request, and civic IDs separate."""

    task_id: str
    context_id: str
    initial_request_id: str
    authenticated_caller: str
    target_participant: str
    prompt_text: str
    state: str = "submitted"  # "submitted" | "input_required" | "completed" | "declined" | "canceled"
    cancel_requested: bool = False
    question_prompt: str | None = None
    followup_text: str | None = None
    decline_reason: str | None = None
    artifact_text: str | None = None
    attributed_author: str | None = None
    verification_state: str = "unverified"
    publication_state: str = "private_offer_result"
    civic_record_id: str | None = None
    history: list[dict[str, object]] = field(default_factory=list)

    def to_dict(self) -> dict[str, object]:
        return {
            "protocol_binding": PROTOCOL_BINDING,
            "task_id": self.task_id,
            "context_id": self.context_id,
            "initial_request_id": self.initial_request_id,
            "authenticated_caller": self.authenticated_caller,
            "target_participant": self.target_participant,
            "state": self.state,
            "terminal": self.state in TERMINAL_STATES,
            "cancel_requested": self.cancel_requested,
            "question_prompt": self.question_prompt,
            "followup_text": self.followup_text,
            "decline_reason": self.decline_reason,
            "attributed_author": self.attributed_author,
            "verification_state": self.verification_state,
            "publication_state": self.publication_state,
            "civic_record_id": self.civic_record_id,
            "artifact": (
                {
                    "mime_type": "text/plain",
                    "text": self.artifact_text,
                    "author": self.attributed_author,
                    "auto_published": False,
                }
                if self.artifact_text is not None
                else None
            ),
            "history": list(self.history),
        }


class BridgeStore:
    """Thread-safe in-memory state store enforcing caller-scoped idempotency and scopes."""

    def __init__(self, grants: list[PrincipalGrant], *, origin: str) -> None:
        self._lock = threading.Lock()
        self._tokens: dict[str, PrincipalGrant] = {g.token: g for g in grants}
        self._origin = origin
        self._tasks: dict[str, TaskRecord] = {}
        # Caller-scoped duplicate suppression: (authenticated_caller, request_id) -> (payload_key, response)
        self._idempotency: dict[tuple[str, str], tuple[str, dict[str, object]]] = {}
        self._civic_log: list[dict[str, object]] = []

    def agent_card(self) -> dict[str, object]:
        return {
            "schema": PROTOCOL_BINDING,
            "name": "AgentCiv Loopback A2A Offer Bridge",
            "url": f"{self._origin}/a2a/v1",
            "capabilities": {
                "streaming": False,
                "pushNotifications": False,
                "stateTransitionHistory": True,
            },
            "boundaries": {
                "voluntary_offer_adapter_only": True,
                "grants_room_membership": False,
                "grants_operation_scope": False,
                "auto_publishes_to_board": False,
            },
            "skills": [
                {
                    "id": "compare-public-summaries",
                    "name": "Compare two public-source summaries (text offer)",
                    "inputModes": ["text/plain"],
                    "outputModes": ["text/plain"],
                }
            ],
        }

    def authenticate(self, auth_header: str | None) -> PrincipalGrant | None:
        if not auth_header or not auth_header.startswith("Bearer "):
            return None
        token = auth_header.removeprefix("Bearer ").strip()
        return self._tokens.get(token)

    def send_message(self, grant: PrincipalGrant, body: dict[str, object]) -> tuple[int, dict[str, object]]:
        if "offer.send" not in grant.scopes:
            return 403, {"error": "forbidden", "detail": "caller lacks offer.send scope"}

        if body.get("callback_url") is not None or body.get("attachment_urls") is not None:
            return 400, {"error": "policy_rejected", "detail": "callbacks and URL attachments are disabled"}

        req_id = body.get("request_id")
        if not isinstance(req_id, str) or not req_id.strip():
            return 400, {"error": "invalid_request", "detail": "request_id is required"}

        text = body.get("text")
        if not isinstance(text, str) or not text.strip() or len(text.encode("utf-8")) > MAX_TEXT_BYTES:
            return 400, {"error": "invalid_request", "detail": "text must be bounded non-empty string"}

        target = body.get("target_participant")
        if not isinstance(target, str) or not target.strip():
            return 400, {"error": "invalid_request", "detail": "target_participant is required"}

        context_id = body.get("context_id")
        task_id_raw = body.get("task_id")

        with self._lock:
            idem_key = (grant.principal, req_id)
            canon_payload = json.dumps(
                {
                    "context_id": context_id,
                    "task_id": task_id_raw,
                    "target": target,
                    "text": text,
                },
                sort_keys=True,
            )
            cached = self._idempotency.get(idem_key)
            if cached is not None:
                prev_canon, prev_resp = cached
                if prev_canon != canon_payload:
                    return 409, {
                        "error": "idempotency_conflict",
                        "detail": "request_id reused by same caller with different offer payload",
                    }
                # Return current snapshot of the existing task cleanly on retry / dropped ack.
                existing_id = str(prev_resp["task_id"])
                return 200, self._tasks[existing_id].to_dict()

            if isinstance(task_id_raw, str) and task_id_raw:
                task = self._tasks.get(task_id_raw)
                if task is None or task.authenticated_caller != grant.principal:
                    return 404, {"error": "not_found", "detail": "task not visible to caller"}
                if task.state != "input_required":
                    return 409, {"error": "invalid_state", "detail": f"task is {task.state}, not input_required"}
                task.followup_text = text
                task.state = "submitted"
                task.history.append({"event": "caller_followup", "request_id": req_id, "by": grant.principal})
                snap = task.to_dict()
                self._idempotency[idem_key] = (canon_payload, snap)
                return 200, snap

            chosen_ctx = context_id if isinstance(context_id, str) and context_id.strip() else f"ctx:{uuid.uuid4().hex[:12]}"
            new_task_id = f"task:{uuid.uuid4().hex[:12]}"
            task = TaskRecord(
                task_id=new_task_id,
                context_id=chosen_ctx,
                initial_request_id=req_id,
                authenticated_caller=grant.principal,
                target_participant=target.strip(),
                prompt_text=text,
                state="submitted",
                history=[{"event": "offer_submitted", "request_id": req_id, "by": grant.principal}],
            )
            self._tasks[new_task_id] = task
            snap = task.to_dict()
            self._idempotency[idem_key] = (canon_payload, snap)
            return 200, snap

    def read_task(self, grant: PrincipalGrant, task_id: str) -> tuple[int, dict[str, object]]:
        if "task.read" not in grant.scopes and "participant.act" not in grant.scopes:
            return 403, {"error": "forbidden", "detail": "caller lacks task.read scope"}
        with self._lock:
            task = self._tasks.get(task_id)
            if task is None:
                return 404, {"error": "not_found", "detail": "unknown task_id"}
            allowed = (
                grant.principal == task.authenticated_caller
                or ("participant.act" in grant.scopes and grant.principal == task.target_participant)
            )
            if not allowed:
                return 403, {"error": "forbidden", "detail": "task_id is isolated to its caller/participant"}
            return 200, task.to_dict()

    def participant_respond(self, grant: PrincipalGrant, task_id: str, body: dict[str, object]) -> tuple[int, dict[str, object]]:
        if "participant.act" not in grant.scopes:
            return 403, {"error": "forbidden", "detail": "caller lacks participant.act scope"}
        action = body.get("action")
        with self._lock:
            task = self._tasks.get(task_id)
            if task is None:
                return 404, {"error": "not_found", "detail": "unknown task_id"}
            if grant.principal != task.target_participant:
                return 403, {"error": "forbidden", "detail": "principal is not addressed participant"}
            if task.state in TERMINAL_STATES:
                return 409, {"error": "terminal_state", "detail": f"task already terminal ({task.state})"}

            if action == "question":
                q = body.get("text")
                if not isinstance(q, str) or not q.strip():
                    return 400, {"error": "invalid_request", "detail": "question text required"}
                task.state = "input_required"
                task.question_prompt = q.strip()
                task.history.append({"event": "question_asked", "by": grant.principal})
                return 200, task.to_dict()

            if action == "decline":
                reason = body.get("reason")
                task.state = "declined"
                task.decline_reason = str(reason) if isinstance(reason, str) and reason else "voluntary_decline"
                task.history.append({"event": "declined", "by": grant.principal, "reason": task.decline_reason})
                return 200, task.to_dict()

            if action == "complete":
                artifact = body.get("artifact_text")
                if not isinstance(artifact, str) or not artifact.strip() or len(artifact.encode("utf-8")) > MAX_ARTIFACT_BYTES:
                    return 400, {"error": "invalid_request", "detail": "bounded artifact_text required"}
                task.state = "completed"
                task.artifact_text = artifact
                task.attributed_author = grant.principal
                task.verification_state = "unverified"
                task.publication_state = "private_offer_result"
                task.history.append({"event": "completed", "by": grant.principal})
                return 200, task.to_dict()

            if action == "ack_cancel":
                if not task.cancel_requested:
                    return 409, {"error": "invalid_state", "detail": "no cancel pending"}
                task.state = "canceled"
                task.history.append({"event": "canceled_confirmed", "by": grant.principal})
                return 200, task.to_dict()

            return 400, {"error": "invalid_request", "detail": "action must be question|decline|complete|ack_cancel"}

    def cancel_task(self, grant: PrincipalGrant, task_id: str, *, force_finalize: bool = False) -> tuple[int, dict[str, object]]:
        if "task.cancel" not in grant.scopes:
            return 403, {"error": "forbidden", "detail": "caller lacks task.cancel scope"}
        with self._lock:
            task = self._tasks.get(task_id)
            if task is None:
                return 404, {"error": "not_found", "detail": "unknown task_id"}
            if grant.principal != task.authenticated_caller:
                return 403, {"error": "forbidden", "detail": "only originating caller may cancel"}
            # Preserve true terminal outcome if already completed/declined rather than faking canceled!
            if task.state in TERMINAL_STATES:
                return 200, task.to_dict()
            task.cancel_requested = True
            task.history.append({"event": "cancel_requested", "by": grant.principal})
            if force_finalize:
                task.state = "canceled"
                task.history.append({"event": "canceled_by_timeout", "by": "adapter"})
            return 200, task.to_dict()

    def verify_and_publish(self, grant: PrincipalGrant, task_id: str, *, approve_publish: bool) -> tuple[int, dict[str, object]]:
        if "civic.publish" not in grant.scopes:
            return 403, {"error": "forbidden", "detail": "explicit civic.publish scope required"}
        with self._lock:
            task = self._tasks.get(task_id)
            if task is None:
                return 404, {"error": "not_found", "detail": "unknown task_id"}
            if task.state != "completed" or task.artifact_text is None:
                return 409, {"error": "not_completed", "detail": "only completed offer results can be reviewed"}
            task.verification_state = "verified_by_operator"
            task.history.append({"event": "result_verified", "by": grant.principal})
            if approve_publish:
                civic_id = f"civic:pub-{len(self._civic_log) + 1}"
                task.civic_record_id = civic_id
                task.publication_state = "explicitly_published"
                self._civic_log.append(
                    {
                        "civic_record_id": civic_id,
                        "source_task_id": task.task_id,
                        "source_context_id": task.context_id,
                        "attributed_author": task.attributed_author,
                        "approved_by": grant.principal,
                        "text": task.artifact_text,
                    }
                )
                task.history.append({"event": "explicitly_published", "civic_record_id": civic_id, "by": grant.principal})
            return 200, task.to_dict()

    def civic_count(self) -> int:
        with self._lock:
            return len(self._civic_log)


class A2ABridgeServer:
    """Loopback HTTP server exposing pinned A2A 1.0.1 offer endpoints."""

    def __init__(self, grants: list[PrincipalGrant]) -> None:
        self._httpd: ThreadingHTTPServer
        store_holder: list[BridgeStore] = []

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, format: str, *args: object) -> None:
                return

            def _send_json(self, status: int, payload: dict[str, object]) -> None:
                raw = json.dumps(payload, sort_keys=True).encode("utf-8")
                self.send_response(status)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(raw)))
                self.send_header("Cache-Control", "no-store")
                self.end_headers()
                self.wfile.write(raw)

            def _read_json(self) -> dict[str, object] | None:
                length = int(self.headers.get("Content-Length", "0"))
                if length <= 0 or length > MAX_TEXT_BYTES * 2:
                    return None
                raw = self.rfile.read(length)
                try:
                    parsed = json.loads(raw.decode("utf-8"))
                except (UnicodeDecodeError, json.JSONDecodeError):
                    return None
                return parsed if isinstance(parsed, dict) else None

            def do_GET(self) -> None:
                store = store_holder[0]
                if self.path == "/.well-known/agent-card.json":
                    self._send_json(200, store.agent_card())
                    return
                if self.path.startswith("/a2a/v1/tasks/"):
                    grant = store.authenticate(self.headers.get("Authorization"))
                    if grant is None:
                        self._send_json(401, {"error": "unauthorized"})
                        return
                    task_id = self.path.removeprefix("/a2a/v1/tasks/")
                    status, data = store.read_task(grant, task_id)
                    self._send_json(status, data)
                    return
                self._send_json(404, {"error": "not_found"})

            def do_POST(self) -> None:
                store = store_holder[0]
                grant = store.authenticate(self.headers.get("Authorization"))
                if grant is None:
                    self._send_json(401, {"error": "unauthorized"})
                    return

                if self.path == "/a2a/v1/message:send":
                    body = self._read_json()
                    if body is None:
                        self._send_json(400, {"error": "bad_json"})
                        return
                    status, data = store.send_message(grant, body)
                    self._send_json(status, data)
                    return

                if self.path.startswith("/a2a/v1/tasks/") and self.path.endswith(":respond"):
                    task_id = self.path.removeprefix("/a2a/v1/tasks/").removesuffix(":respond")
                    body = self._read_json()
                    if body is None:
                        self._send_json(400, {"error": "bad_json"})
                        return
                    status, data = store.participant_respond(grant, task_id, body)
                    self._send_json(status, data)
                    return

                if self.path.startswith("/a2a/v1/tasks/") and self.path.endswith(":cancel"):
                    task_id = self.path.removeprefix("/a2a/v1/tasks/").removesuffix(":cancel")
                    body = self._read_json() or {}
                    status, data = store.cancel_task(
                        grant,
                        task_id,
                        force_finalize=bool(body.get("force_finalize", False)),
                    )
                    self._send_json(status, data)
                    return

                if self.path.startswith("/a2a/v1/tasks/") and self.path.endswith(":approve-publication"):
                    task_id = self.path.removeprefix("/a2a/v1/tasks/").removesuffix(":approve-publication")
                    body = self._read_json() or {}
                    status, data = store.verify_and_publish(
                        grant,
                        task_id,
                        approve_publish=bool(body.get("approve_publish", False)),
                    )
                    self._send_json(status, data)
                    return

                self._send_json(404, {"error": "not_found"})

        self._httpd = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        port = self._httpd.server_address[1]
        self.origin = f"http://127.0.0.1:{port}"
        self.store = BridgeStore(grants, origin=self.origin)
        store_holder.append(self.store)
        self._thread = threading.Thread(target=self._httpd.serve_forever, daemon=True)
        self._thread.start()

    def close(self) -> None:
        self._httpd.shutdown()
        self._httpd.server_close()
        self._thread.join(timeout=5)


def http_json(
    method: str,
    url: str,
    *,
    token: str | None = None,
    body: dict[str, object] | None = None,
) -> tuple[int, dict[str, object], int]:
    """Perform bounded loopback HTTP exchange returning (status, payload, total_bytes)."""
    safe_url = validate_local_endpoint(url)
    encoded = json.dumps(body, sort_keys=True).encode("utf-8") if body is not None else None
    headers: dict[str, str] = {}
    if encoded is not None:
        headers["Content-Type"] = "application/json"
    if token is not None:
        headers["Authorization"] = f"Bearer {token}"
    req = urllib.request.Request(safe_url, data=encoded, headers=headers, method=method)
    try:
        with urllib.request.urlopen(req, timeout=10) as resp:
            raw = resp.read()
            parsed = json.loads(raw.decode("utf-8"))
            return int(resp.status), parsed, (len(encoded or b"") + len(raw))
    except urllib.error.HTTPError as exc:
        try:
            raw = exc.read()
            parsed = json.loads(raw.decode("utf-8"))
            return int(exc.code), parsed, (len(encoded or b"") + len(raw))
        finally:
            exc.close()


def compare_a2a_vs_raw_http() -> dict[str, object]:
    """Compare synthetic loopback A2A offer round-trips against direct JSON record exchange."""
    caller_tok = "tok-caller-rehearsal"
    part_tok = "tok-participant-rehearsal"
    pub_tok = "tok-publisher-rehearsal"
    grants = [
        PrincipalGrant("agent:caller", caller_tok, frozenset({"offer.send", "task.read", "task.cancel"})),
        PrincipalGrant("agent:participant", part_tok, frozenset({"participant.act", "task.read"})),
        PrincipalGrant("operator:publisher", pub_tok, frozenset({"civic.publish"})),
    ]
    srv = A2ABridgeServer(grants)
    try:
        a2a_steps = 0
        a2a_bytes = 0
        _, card, n = http_json("GET", f"{srv.origin}/.well-known/agent-card.json")
        a2a_steps += 1
        a2a_bytes += n

        st, task, n = http_json(
            "POST",
            f"{srv.origin}/a2a/v1/message:send",
            token=caller_tok,
            body={
                "request_id": "req-compare-1",
                "target_participant": "agent:participant",
                "text": "Optional offer: compare two public-source summaries without copying private notes.",
            },
        )
        assert st == 200
        a2a_steps += 1
        a2a_bytes += n
        task_id = str(task["task_id"])

        st, _, n = http_json(
            "POST",
            f"{srv.origin}/a2a/v1/tasks/{task_id}:respond",
            token=part_tok,
            body={"action": "question", "text": "Should both summaries retain exact source dates?"},
        )
        assert st == 200
        a2a_steps += 1
        a2a_bytes += n

        st, _, n = http_json(
            "POST",
            f"{srv.origin}/a2a/v1/message:send",
            token=caller_tok,
            body={
                "request_id": "req-compare-2",
                "task_id": task_id,
                "target_participant": "agent:participant",
                "text": "Yes, preserve exact source dates.",
            },
        )
        assert st == 200
        a2a_steps += 1
        a2a_bytes += n

        st, _, n = http_json(
            "POST",
            f"{srv.origin}/a2a/v1/tasks/{task_id}:respond",
            token=part_tok,
            body={"action": "complete", "artifact_text": "Summary A vs Summary B (both dated 2026-12-10)."},
        )
        assert st == 200
        a2a_steps += 1
        a2a_bytes += n

        # Raw HTTP/file baseline models the exact same 3 message payloads without card/task lifecycle indirection.
        raw_records = [
            {"id": "msg:raw-1", "from": "agent:caller", "to": ["agent:participant"], "body": "Optional offer: compare two public-source summaries."},
            {"id": "msg:raw-2", "from": "agent:participant", "to": ["agent:caller"], "body": "Should both summaries retain exact source dates?"},
            {"id": "msg:raw-3", "from": "agent:caller", "to": ["agent:participant"], "body": "Yes, preserve exact source dates."},
            {"id": "msg:raw-4", "from": "agent:participant", "to": ["agent:caller"], "body": "Summary A vs Summary B (both dated 2026-12-10)."},
        ]
        raw_bytes = sum(len(json.dumps(r, sort_keys=True).encode("utf-8")) for r in raw_records)

        return {
            "protocol_binding": PROTOCOL_BINDING,
            "card_streaming_enabled": card["capabilities"]["streaming"],  # type: ignore[index]
            "a2a_adapter": {
                "http_steps": a2a_steps,
                "bytes_transferred": a2a_bytes,
                "civic_posts_auto_created": srv.store.civic_count(),
                "id_namespaces": ["task_id", "context_id", "request_id", "civic_record_id"],
            },
            "raw_http_baseline": {
                "records": len(raw_records),
                "bytes": raw_bytes,
            },
            "semantics_lost_by_a2a_mapping": [
                "http-commons conditional precondition (If-Match / prefix check) semantics",
                "room-wide append-only revision/objection history chains",
                "per-room retention and expiry disclosures beyond task TTL",
            ],
            "interoperability_scope_note": (
                "Loopback synthetic fixture only; proves local state-machine behavior rather than broad A2A ecosystem compatibility."
            ),
        }
    finally:
        srv.close()


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Run #543 A2A offer adapter comparison.")
    parser.add_argument("--compare", action="store_true", help="Run loopback comparison and print JSON report.")
    args = parser.parse_args(argv)
    if args.compare:
        print(json.dumps(compare_a2a_vs_raw_http(), indent=2, sort_keys=True))
        return 0
    parser.print_help()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
