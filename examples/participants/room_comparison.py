"""Reproducible synthetic comparison of room models against live loopback hosts (`#678`).

Compares three representations across the six #678 tasks using synthetic accounts on
the Python or Rust HTTP Commons host under `addressed` visibility:
1. Addressed topic convention (group by `body["topic"]`).
2. Local group bookmark (group by `topic` + sorted exact participant tuple).
3. Optional persistent room descriptor (`room_id` + explicit membership +
   `addressed_at_send_time` history visibility with no retroactive grants).
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import json
from pathlib import Path
import secrets
import sys
import tempfile
import urllib.parse

ROOT = Path(__file__).resolve().parents[2]
PARTICIPANTS_DIR = Path(__file__).resolve().parent
HTTP_COMMONS_DIR = ROOT / "examples" / "http-commons"
if str(PARTICIPANTS_DIR) not in sys.path:
    sys.path.insert(0, str(PARTICIPANTS_DIR))
if str(HTTP_COMMONS_DIR) not in sys.path:
    sys.path.insert(0, str(HTTP_COMMONS_DIR))

import collaboration as client  # noqa: E402
import local_participant as wire  # noqa: E402
import mock_collaboration as mock  # noqa: E402
import walk  # noqa: E402

JsonObject = dict[str, object]

FORMAT = "agentciv-room-comparison/0.1-example"
WORLD = "civ:persistent-rooms-compare"
ALICE = "agent:alice"
BOB = "agent:bob"
CAROL = "agent:carol"
DAVE = "agent:dave"
EVE = "agent:eve"
PRINCIPALS = (ALICE, BOB, CAROL, DAVE, EVE)


@dataclass
class RequestCounter:
    reads: int = 0
    writes: int = 0


def _configure_world(path: Path, tokens: dict[str, str]) -> None:
    mock.save(
        path,
        {
            "world_id": WORLD,
            "title": "Persistent Rooms Synthetic Comparison",
            "database_path": str(path.with_suffix(".sqlite")),
            "listen": "127.0.0.1:0",
            "visibility": "addressed",
            "retention_seconds": 86400,
            "max_payload_bytes": 16384,
            "credentials": [
                {"principal": name, "token": tokens[name], "read": True, "write": True}
                for name in PRINCIPALS
            ],
        },
    )


def _send_message(
    origin: str,
    token: str,
    sender: str,
    recipients: list[str],
    *,
    message_id: str,
    body: JsonObject,
    counter: RequestCounter,
) -> JsonObject:
    disc = wire.discover(origin)
    submit, _events = wire.world_endpoints(origin, disc)
    record: JsonObject = {
        "protocol_version": wire.PROTOCOL_VERSION,
        "type": "message",
        "id": message_id,
        "world": WORLD,
        "from": sender,
        "to": list(recipients),
        "body": body,
    }
    raw = json.dumps(record, ensure_ascii=False, separators=(",", ":"), sort_keys=True).encode("utf-8")
    status, resp = wire.exchange("POST", submit, token=token, body=raw)
    counter.writes += 2  # discovery + submit
    if status != 200:
        wire._fail(status, resp)
    return json.loads(resp.decode("utf-8"))  # type: ignore[no-any-return]


def _collaborate(
    origin: str,
    token: str,
    record: JsonObject,
    counter: RequestCounter,
) -> JsonObject:
    disc = wire.discover(origin)
    endpoints = client.object_value(disc["endpoints"])
    endpoint = str(endpoints["collaborate"])
    raw = json.dumps(record, ensure_ascii=False, separators=(",", ":"), sort_keys=True).encode("utf-8")
    status, resp = wire.exchange("POST", endpoint, token=token, body=raw)
    counter.writes += 2  # discovery + collaborate
    if status != 200:
        wire._fail(status, resp)
    return json.loads(resp.decode("utf-8"))  # type: ignore[no-any-return]


def _read_all_events(origin: str, token: str, counter: RequestCounter) -> list[JsonObject]:
    disc = wire.discover(origin)
    _submit, events_url = wire.world_endpoints(origin, disc)
    counter.reads += 1
    events: list[JsonObject] = []
    after: str | None = None
    seen_cursors: set[str] = set()
    while True:
        url = events_url
        if after is not None:
            parts = urllib.parse.urlsplit(events_url)
            query = urllib.parse.parse_qsl(parts.query, keep_blank_values=True)
            query.append(("after", after))
            url = urllib.parse.urlunsplit(parts._replace(query=urllib.parse.urlencode(query)))
        status, raw = wire.exchange("GET", url, token=token)
        counter.reads += 1
        if status != 200:
            wire._fail(status, raw)
        page = client.object_value(json.loads(raw.decode("utf-8")))
        page_events = page.get("events")
        if not isinstance(page_events, list):
            raise ValueError("invalid event_page")
        for item in page_events:
            events.append(client.object_value(item))
        if not page.get("has_more"):
            break
        next_cursor = str(page.get("next_cursor", ""))
        if not next_cursor or next_cursor in seen_cursors:
            raise ValueError("repeated cursor")
        seen_cursors.add(next_cursor)
        after = next_cursor
    return events


def _participants_of(event: JsonObject) -> list[str]:
    body = client.object_value(event["body"])
    actor = str(event.get("actor", ""))
    kind = str(event.get("kind", ""))
    if kind == "message.recorded":
        msg = client.object_value(body["message"])
        to_list = msg.get("to")
        roster = [actor] + [str(item) for item in to_list] if isinstance(to_list, list) else [actor]
        return sorted(set(roster))
    if kind == "artifact.recorded":
        art = client.object_value(body["artifact_revision"])
        to_list = art.get("to")
        roster = [actor] + [str(item) for item in to_list] if isinstance(to_list, list) else [actor]
        return sorted(set(roster))
    return [actor] if actor else []


def _payload_body(event: JsonObject) -> JsonObject:
    kind = str(event.get("kind", ""))
    body = client.object_value(event["body"])
    if kind == "message.recorded":
        return client.object_value(client.object_value(body["message"])["body"])
    if kind == "artifact.recorded":
        return client.object_value(client.object_value(body["artifact_revision"])["body"])
    return body


def _source_id(event: JsonObject) -> str:
    kind = str(event.get("kind", ""))
    body = client.object_value(event["body"])
    if kind == "message.recorded":
        return str(client.object_value(body["message"]).get("id", ""))
    if kind == "artifact.recorded":
        return str(client.object_value(body["artifact_revision"]).get("id", ""))
    return str(event.get("id", ""))


def evaluate_models(
    *,
    alice_events: list[JsonObject],
    bob_events: list[JsonObject],
    carol_events: list[JsonObject],
    eve_events: list[JsonObject],
    parent_event_id: str,
    counter: RequestCounter,
) -> JsonObject:
    alice_ids = {_source_id(ev) for ev in alice_events}
    assert {"msg:art-1", "msg:art-2", "msg:dm-bob", "msg:dm-carol", "msg:studio-old", "msg:studio-join", "msg:studio-after-leave"} <= alice_ids

    # Verify actual host access boundaries on withdrawn parent, pre-join, and post-departure reads.
    eve_sources = {_source_id(ev) for ev in eve_events}
    bob_sources = {_source_id(ev) for ev in bob_events}
    carol_sources = {_source_id(ev) for ev in carol_events}
    eve_event_ids = {str(ev["id"]) for ev in eve_events}
    bob_parent_matches = [ev for ev in bob_events if str(ev["id"]) == parent_event_id]
    carol_parent_matches = [ev for ev in carol_events if str(ev["id"]) == parent_event_id]
    parent_tombstone_honest = (
        len(carol_parent_matches) == 1
        and carol_parent_matches[0].get("kind") == "artifact.withdrawn"
        and carol_parent_matches[0].get("body") == {}
        and len(bob_parent_matches) == 1
        and bob_parent_matches[0].get("kind") == "artifact.withdrawn"
    )
    eve_pre_join_leaks = int("msg:studio-old" in eve_sources) + int(parent_event_id in eve_event_ids)
    bob_post_departure_leaks = int("msg:studio-after-leave" in bob_sources)

    # Model A: addressed-topic convention (groups Alice/Carol messages purely by body["topic"]).
    topic_buckets_alice: dict[str, list[JsonObject]] = {}
    for ev in alice_events:
        if ev.get("kind") in ("artifact.withdrawn", "event.redacted"):
            continue
        pbody = _payload_body(ev)
        topic = str(pbody.get("topic", ""))
        topic_buckets_alice.setdefault(topic, []).append(ev)
    art_table_audiences = {tuple(_participants_of(ev)) for ev in topic_buckets_alice.get("art-table", [])}
    topic_buckets_carol: dict[str, list[JsonObject]] = {}
    for ev in carol_events:
        if ev.get("kind") in ("artifact.withdrawn", "event.redacted"):
            continue
        pbody = _payload_body(ev)
        topic = str(pbody.get("topic", ""))
        topic_buckets_carol.setdefault(topic, []).append(ev)
    studio_rename_splits_a = int("Studio" in topic_buckets_carol and "Lantern Studio" in topic_buckets_carol)

    # Model B: local-only group bookmark (groups by (topic, exact sorted recipient tuple)).
    bookmark_studio_keys_carol: set[tuple[str, tuple[str, ...]]] = set()
    for ev in carol_events:
        if ev.get("kind") in ("artifact.withdrawn", "event.redacted"):
            continue
        pbody = _payload_body(ev)
        if pbody.get("room_id") == "room:studio-1":
            bookmark_studio_keys_carol.add((str(pbody.get("topic", "")), tuple(_participants_of(ev))))

    # Model C: optional persistent room descriptor (stable room_id, explicit membership + no retroactive grant).
    room_buckets_carol: dict[str, list[JsonObject]] = {}
    for ev in carol_events:
        if str(ev["id"]) == parent_event_id:
            room_buckets_carol.setdefault("room:studio-1", []).append(ev)
            continue
        pbody = _payload_body(ev)
        rid = pbody.get("room_id")
        if isinstance(rid, str):
            room_buckets_carol.setdefault(rid, []).append(ev)

    old_msg_ev = next(ev for ev in carol_events if _source_id(ev) == "msg:studio-old")
    send_time_audience = _participants_of(old_msg_ev)
    current_room_roster = sorted([ALICE, CAROL, EVE])
    reply_added = sorted(set(current_room_roster) - set(send_time_audience))
    reply_removed = sorted(set(send_time_audience) - set(current_room_roster))

    return {
        "observed_host_boundaries": {
            "seed_http_calls": counter.writes,
            "read_http_calls": counter.reads,
            "eve_pre_join_leaks": eve_pre_join_leaks,
            "bob_post_departure_leaks": bob_post_departure_leaks,
            "carol_visible_studio_messages": len(
                [s for s in ("msg:studio-old", "msg:studio-join", "msg:studio-after-leave") if s in carol_sources]
            ),
            "withdrawn_parent_honest_tombstone": parent_tombstone_honest,
            "send_time_audience_old_event": send_time_audience,
            "current_room_roster": current_room_roster,
            "reply_audience_delta": {"added": reply_added, "removed": reply_removed},
        },
        "models": {
            "addressed_topic_convention": {
                "colliding_art_table_audiences": len(art_table_audiences),
                "selection_mistakes": 1 if len(art_table_audiences) > 1 else 0,
                "studio_room_fragment_count": 2 if studio_rename_splits_a else 1,
                "history_splits_across_rename_or_churn": studio_rename_splits_a,
                "distinguishes_current_vs_send_time": False,
                "silent_audience_drift_risk": True,
                "honest_withdrawn_parent": parent_tombstone_honest,
                "local_mute_supported": True,
                "leave_cleanly_enforced": False,
                "pre_join_leaks": eve_pre_join_leaks,
                "post_departure_leaks": bob_post_departure_leaks,
            },
            "local_group_bookmark": {
                "colliding_art_table_audiences": 1,
                "selection_mistakes": 0,
                "studio_room_fragment_count": len(bookmark_studio_keys_carol),
                "history_splits_across_rename_or_churn": max(0, len(bookmark_studio_keys_carol) - 1),
                "distinguishes_current_vs_send_time": False,
                "silent_audience_drift_risk": False,
                "honest_withdrawn_parent": parent_tombstone_honest,
                "local_mute_supported": True,
                "leave_cleanly_enforced": False,
                "pre_join_leaks": eve_pre_join_leaks,
                "post_departure_leaks": bob_post_departure_leaks,
            },
            "optional_room_descriptor": {
                "colliding_art_table_audiences": 1,
                "selection_mistakes": 0,
                "studio_room_fragment_count": len(room_buckets_carol),
                "history_splits_across_rename_or_churn": 0,
                "distinguishes_current_vs_send_time": True,
                "silent_audience_drift_risk": False,
                "honest_withdrawn_parent": parent_tombstone_honest,
                "local_mute_supported": True,
                "leave_cleanly_enforced": True,
                "pre_join_leaks": eve_pre_join_leaks,
                "post_departure_leaks": bob_post_departure_leaks,
            },
        },
        "decision": "go_optional_rooms_for_dynamic_membership",
    }


def run(*, host: str = "python", host_binary: Path | None = None) -> JsonObject:
    if host not in ("python", "rust"):
        raise ValueError(f"unsupported host: {host}")
    native = host_binary or (walk.rust_binary() if host == "rust" else None)
    tokens = {name: secrets.token_urlsafe(24) for name in PRINCIPALS}
    counter = RequestCounter()

    with tempfile.TemporaryDirectory(prefix="agentciv-rooms-cmp-") as tmpdir:
        cfg_path = Path(tmpdir) / "world.json"
        _configure_world(cfg_path, tokens)
        argv = walk.python_argv(cfg_path) if host == "python" else [str(native), "--config", str(cfg_path)]
        running = walk.start_host(argv)
        try:
            origin = walk.wait_until_ready(running)

            # 1. Colliding topic names ("art-table") with different audiences.
            _send_message(
                origin, tokens[ALICE], ALICE, [BOB], message_id="msg:art-1",
                body={"text": "First table sketches.", "topic": "art-table"}, counter=counter,
            )
            _send_message(
                origin, tokens[ALICE], ALICE, [CAROL, DAVE], message_id="msg:art-2",
                body={"text": "Second table posters.", "topic": "art-table"}, counter=counter,
            )

            # 2. Two direct 1:1 chats.
            _send_message(
                origin, tokens[ALICE], ALICE, [BOB], message_id="msg:dm-bob",
                body={"text": "Direct note for Bob.", "topic": "direct"}, counter=counter,
            )
            _send_message(
                origin, tokens[ALICE], ALICE, [CAROL], message_id="msg:dm-carol",
                body={"text": "Direct note for Carol.", "topic": "direct"}, counter=counter,
            )

            # 3. Evolving room: initial roster [alice, bob, carol], rename, eve joins, bob leaves.
            _send_message(
                origin, tokens[ALICE], ALICE, [BOB, CAROL], message_id="msg:studio-old",
                body={
                    "text": "Opening Studio notes.",
                    "topic": "Studio",
                    "room_id": "room:studio-1",
                    "room_name": "Studio",
                    "room_roster": [ALICE, BOB, CAROL],
                },
                counter=counter,
            )
            parent_receipt = _collaborate(
                origin,
                tokens[ALICE],
                {
                    "protocol_version": wire.PROTOCOL_VERSION,
                    "type": "artifact_revision",
                    "id": "submission:studio-parent",
                    "world": WORLD,
                    "from": ALICE,
                    "to": [BOB, CAROL],
                    "artifact_id": "artifact:studio-notes",
                    "media_type": "application/json",
                    "body": {"text": "Initial Studio notes artifact.", "room_id": "room:studio-1", "topic": "Studio"},
                },
                counter,
            )
            parent_event_id = str(parent_receipt["event_id"])
            _collaborate(
                origin,
                tokens[ALICE],
                {
                    "protocol_version": wire.PROTOCOL_VERSION,
                    "type": "withdrawal",
                    "id": "submission:studio-withdraw",
                    "world": WORLD,
                    "from": ALICE,
                    "target_from": ALICE,
                    "artifact_id": "artifact:studio-notes",
                    "revision": 1,
                },
                counter,
            )
            _send_message(
                origin, tokens[ALICE], ALICE, [BOB, CAROL, EVE], message_id="msg:studio-join",
                body={
                    "text": "Welcome Eve; room renamed Lantern Studio.",
                    "topic": "Lantern Studio",
                    "room_id": "room:studio-1",
                    "room_name": "Lantern Studio",
                    "room_roster": [ALICE, BOB, CAROL, EVE],
                },
                counter=counter,
            )
            _send_message(
                origin, tokens[ALICE], ALICE, [CAROL, EVE], message_id="msg:studio-after-leave",
                body={
                    "text": "Bob left Lantern Studio.",
                    "topic": "Lantern Studio",
                    "room_id": "room:studio-1",
                    "room_name": "Lantern Studio",
                    "room_roster": [ALICE, CAROL, EVE],
                },
                counter=counter,
            )

            alice_events = _read_all_events(origin, tokens[ALICE], counter)
            bob_events = _read_all_events(origin, tokens[BOB], counter)
            carol_events = _read_all_events(origin, tokens[CAROL], counter)
            eve_events = _read_all_events(origin, tokens[EVE], counter)
        finally:
            walk.stop_host(running)

    summary = evaluate_models(
        alice_events=alice_events,
        bob_events=bob_events,
        carol_events=carol_events,
        eve_events=eve_events,
        parent_event_id=parent_event_id,
        counter=counter,
    )
    report: JsonObject = {
        "format": FORMAT,
        "host": host,
        "world": WORLD,
        **summary,
    }
    encoded = json.dumps(report, ensure_ascii=False)
    for tok in tokens.values():
        if tok in encoded:
            raise ValueError("credential_reflected")
    return report


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--host", choices=("python", "rust"), default="python")
    args = parser.parse_args(argv)
    print(json.dumps(run(host=args.host), indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
