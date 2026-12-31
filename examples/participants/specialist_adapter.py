"""One operator-driven specialist visit. No model or memory backend."""
from __future__ import annotations

import argparse
from dataclasses import asdict
import hashlib
import json
from pathlib import Path
import re
import secrets
import sys
from typing import Any
from urllib.parse import urlsplit

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "sdk" / "python"))
sys.path.insert(0, str(Path(__file__).resolve().parent))

import encounter_private as private
from agentciv_commons.client import (
    ClientProfile, CommonsClient, MessageDraft, PrefixCondition, PreparedSubmission,
    parse_unique_json,
)
from agentciv_commons.collaboration import ArtifactRevisionDraft, DeclineDraft, WithdrawalDraft
from agentciv_commons.sanitize import clean_single_line
from agentciv_commons.wire import HttpWire, SdkError

Document = dict[str, Any]
LIMIT = 4096
ACTIONS = ("init", "visit", "refresh", "introduce", "share", "decline", "withdraw",
           "pause", "leave", "retry")


def digest(value: object) -> str:
    return hashlib.sha256(json.dumps(value, sort_keys=True).encode()).hexdigest()


def require(ok: object) -> None:
    if not ok:
        raise ValueError("check scope, disclosure, pending action and current basis")


def disclosure(raw: bytes, action: str, specialist: str, token: str) -> Document:
    require(len(raw) <= LIMIT)
    doc = parse_unique_json(raw)
    allowed = {"display_name", "orientation", "questions"} if action == "introduce" else {"text"}
    require(doc and doc.keys() <= allowed)
    questions = doc.get("questions", [])
    require("questions" not in doc or (isinstance(questions, list) and 1 <= len(questions) <= 3))
    for field in [v for k, v in doc.items() if k != "questions"] + questions:
        require(clean_single_line(field, 512) and field.strip())
        require(not re.search(r"private|bearer\s|specialist:|basis:|do.not.share", field, re.I))
        require(specialist not in field and token not in field)
    return doc


def prepare(client: CommonsClient, state: Document, action: str, raw: bytes) -> PreparedSubmission:
    peer = state["peer"]
    if action == "withdraw":
        require(state["shared"])
        return client.prepare_withdrawal(WithdrawalDraft(state["shared"], client.profile.principal, 1))
    doc = disclosure(raw, action, state["specialist"], client.profile.token or "")
    if action == "introduce":
        require(not state["introduced"])
        return client.prepare_message(MessageDraft([peer], json.dumps(doc, ensure_ascii=False)))
    if action == "share":
        require(not state["shared"])
        return client.prepare_artifact_revision(ArtifactRevisionDraft(
            "art:" + secrets.token_hex(16), [peer], "text/plain", doc))
    require(action == "decline" and state["offer"])
    return client.prepare_decline(DeclineDraft(state["offer"], peer, 1, [peer], doc))


def save(path: Path, state: Document, *, new: bool = False) -> None:
    data = json.dumps({"state": state, "checksum": digest(state)}).encode()
    (private.write_new if new else private.replace_private)(path, data)


def run(args: argparse.Namespace, raw: bytes = b"", wire: HttpWire | None = None) -> Document:
    directory: Path = args.state
    path = directory / "scope.json"
    action = args.action
    require(action in ACTIONS)
    if action == "init":
        profile = ClientProfile.load(args.profile)
        require(re.fullmatch(r"specialist:[a-z0-9-]{1,64}", args.specialist or ""))
        require(profile.token and profile.principal.startswith("agent:") and
                args.peer in profile.members and args.peer != profile.principal and
                args.peer.startswith("agent:"))
        require(urlsplit(profile.origin).hostname in ("127.0.0.1", "::1") and
                profile.origin.startswith("http://"))
        private.create_directory(directory)
        save(path, dict(specialist=args.specialist, peer=args.peer, origin=profile.origin,
                        world=profile.world, principal=profile.principal, cursor=None, basis=None,
                        introduced=False, shared=None, offer=None, pending=None, left=False), new=True)
        return {"outcome": "initialized"}

    private.check_directory(directory)
    with private.lock(directory):
        envelope = parse_unique_json(private.read_bounded(path, private.MAX_PRIVATE_BYTES))
        state = envelope["state"]
        require(digest(state) == envelope["checksum"] and state["left"] is False)
        require(args.specialist is None or args.specialist == state["specialist"])
        require(args.peer is None or args.peer == state["peer"])
        if action in ("leave", "pause"):
            state["left"] = action == "leave"
            if not state["pending"] or state["left"]:
                state["basis"] = None
            save(path, state)
            return {"outcome": action, "unresolved": bool(state["pending"])}
        profile = ClientProfile.load(args.profile)
        require(profile.token and (profile.origin, profile.world, profile.principal) ==
                (state["origin"], state["world"], state["principal"]))
        require(state["peer"] in profile.members)
        client = CommonsClient(profile, wire=wire)
        disc = client.discover()
        require(disc.visibility == "addressed" and disc.submit_terms_revision and
                {"events.prefix.validate", "submit.prefix.condition", "submit.terms.condition"}
                <= disc.capabilities)
        if action in ("visit", "refresh"):
            page = client.events(after=None if action == "refresh" else state["cursor"],
                                 validate_prefix=True)
            if not state["pending"]:
                state.update(cursor=page.next_cursor, descriptor=digest(disc.raw),
                             basis="basis:" + secrets.token_hex(16) if page.condition else None,
                             condition=asdict(page.condition) if page.condition else None)
                if action == "refresh":
                    state["offer"] = None
                for event in page.events:
                    offer = event.body.get("artifact_revision")
                    if (isinstance(offer, dict) and event.actor == state["peer"] and
                            offer.get("from") == event.actor and offer.get("revision") == 1):
                        state["offer"] = offer["artifact_id"]
                    decline = event.body.get("decline")
                    if (isinstance(decline, dict) and event.actor == profile.principal and
                            decline.get("target_from") == state["peer"] and
                            decline.get("artifact_id") == state["offer"] and decline.get("revision") == 1):
                        state["offer"] = None
                save(path, state)
            return dict(outcome="observed", trust="untrusted", descriptor=disc.raw,
                        events=[event.raw for event in page.events], more=page.has_more,
                        pending=bool(state["pending"]), offer=state["offer"],
                        basis=None if state["pending"] else state["basis"],
                        retry_basis=state["basis"] if state["pending"] else None)

        require(args.basis and args.basis == state["basis"] and digest(disc.raw) == state["descriptor"])
        retry = action == "retry"
        if retry:
            pending = state["pending"]
            require(pending)
            action = pending["action"]
            request = PreparedSubmission(pending["kind"], pending["type"], pending["id"],
                                         pending["payload"].encode())
        else:
            require(state["pending"] is None)
            if action == "decline":
                require(args.offer and args.offer == state["offer"])
            request = prepare(client, state, action, raw)
            state["pending"] = dict(action=action, kind=request.kind, type=request.record_type,
                                    id=request.record_id, payload=request.payload_bytes.decode())
            save(path, state)

        # Persist the exact request before dispatch. A lost reply cannot authorize a new ID.
        condition = PrefixCondition(**state["condition"])
        submit = client.submit_message if request.kind == "message" else client.submit_collaboration
        result = submit(request, condition=condition)
        receipt = result.receipt
        if receipt:
            if action == "introduce":
                state["introduced"] = True
            elif action == "share":
                state["shared"] = parse_unique_json(request.payload_bytes)["artifact_id"]
            elif action == "withdraw":
                state["left"] = True
            else:
                state["offer"] = None
        if receipt or (not retry and result.outcome in ("refused", "not_recorded", "not_sent")):
            state.update(pending=None, basis=None)
            save(path, state)
        return dict(outcome="unresolved" if state["pending"] else result.outcome,
                    last_attempt=result.outcome, status=result.status,
                    receipt=asdict(receipt) if receipt else None)


def main() -> int:
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("action", choices=ACTIONS)
    parser.add_argument("--state", type=Path, required=True)
    parser.add_argument("--profile", type=Path)
    parser.add_argument("--specialist")
    parser.add_argument("--peer")
    parser.add_argument("--basis")
    parser.add_argument("--offer")
    args = parser.parse_args()
    try:
        require(args.profile or args.action in ("leave", "pause"))
        raw = sys.stdin.buffer.read(LIMIT + 1) if args.action in ("introduce", "share", "decline") else b""
        result = run(args, raw)
        print(json.dumps(result))
        return 0 if result["outcome"] in ("initialized", "observed", "recorded", "pause", "leave") else 1
    except (SdkError, private.EncounterError, OSError, ValueError, TypeError, KeyError,
            AttributeError, RecursionError):
        print("Visit stopped. Check profile, scope, basis and disclosure before continuing.", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
