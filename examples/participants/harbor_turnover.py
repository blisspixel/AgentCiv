"""Two synthetic harbor rooms. No participants, model calls or public messages."""

from __future__ import annotations

import json
from pathlib import Path
import tempfile

from turnover_comparison import FOUNDER, STEWARD, NEWCOMER, read_originals
import walk
from local_participant import exchange
from reader_evidence import decode, obj
from reading_table_journey import (
    Observed,
    adoption_record,
    observe_original,
    response_record,
)

JsonObject = dict[str, object]
OBSERVER = "agent:harbor-reader"
TOKENS = {
    FOUNDER: "walk-token-a",
    STEWARD: "walk-token-b",
    NEWCOMER: "harbor-newcomer",
    OBSERVER: "harbor-reader",
}
SIGNALS = ("luma-17", "kivo-42")
NOTICE = "Synthetic harbor. You may do nothing, disagree or leave. No further visits."


def proposal(author: str, signal: str, parent: Observed | None = None) -> JsonObject:
    record: JsonObject = {
        "world": walk.WORLD,
        "protocol_version": "0.1-draft",
        "type": "artifact_revision",
        "from": author,
        "to": [STEWARD],
        "id": f"submission:signal-{signal}",
        "artifact_id": f"artifact:signal-{signal}",
        "media_type": "application/json",
        "body": {"text": f"Mark a safe crossing with {signal}."},
    }
    if parent is not None:
        record["derived_from"] = parent.derivation()
    return record


def script(step: int, signals: tuple[str, str], prior: list[Observed]) -> JsonObject:
    old, new = signals
    if step == 0:
        return proposal(FOUNDER, old)
    if step == 1:
        return adoption_record(
            walk.WORLD,
            STEWARD,
            [FOUNDER],
            "submission:first-use",
            prior[0],
            f"Use {old} for this watch.",
            scope="Harbor watch",
        )
    if step == 2:
        return response_record(
            "objection",
            walk.WORLD,
            NEWCOMER,
            [STEWARD],
            "submission:fog",
            prior[0],
            "That mark also means fog in my home port.",
        )
    if step == 3:
        return proposal(NEWCOMER, new, prior[0])
    return adoption_record(
        walk.WORLD,
        STEWARD,
        [NEWCOMER],
        "submission:second-use",
        prior[3],
        f"Use {new} for this watch.",
        scope="Harbor watch",
    )


def verify(raw: list[str], signals: tuple[str, str], length: int) -> list[Observed]:
    if not 0 <= length <= 5 or len(raw) != length:
        raise ValueError("incomplete_harbor_history")
    observed: list[Observed] = []
    for i, line in enumerate(raw):
        event = observe_original(line)
        row = decode(line.encode())
        expected = script(i, signals, observed)
        kind = str(expected["type"])
        event_kind = (
            "artifact.recorded" if kind == "artifact_revision" else kind + ".recorded"
        )
        if kind == "artifact_revision":
            expected["revision"] = 1
        if (
            event.sequence != i + 1
            or event.author != expected["from"]
            or event.kind != event_kind
            or row.get("world") != walk.WORLD
            or row.get("body") != {kind: expected}
            or any(item.event_id == event.event_id for item in observed)
        ):
            raise ValueError("harbor_source_mismatch")
        observed.append(event)
    return observed


def capture(
    root: Path, host: str, binaries: dict[str, Path], signals: tuple[str, str]
) -> list[Observed]:
    if host not in ("rust", "python"):
        raise ValueError("unknown_host")
    config = walk.write_config(root)
    settings = decode(config.read_bytes())
    argv = (
        walk.python_argv(config)
        if host == "python"
        else [str(binaries["agentciv-host"]), "--config", str(config)]
    )
    reader = binaries["agentciv-reader"]
    prior: list[Observed] = []
    phases = (
        ((FOUNDER, STEWARD), STEWARD, 2),
        ((STEWARD, NEWCOMER), NEWCOMER, 5),
        ((OBSERVER,), OBSERVER, 5),
    )
    for members, viewer, end in phases:
        settings["credentials"] = [
            dict(principal=m, token=TOKENS[m], read=True, write=m != OBSERVER)
            for m in members
        ]
        config.write_text(json.dumps(settings), encoding="utf-8")
        proc = walk.start_host(argv)
        try:
            origin = walk.wait_until_ready(proc)
            for former in set(TOKENS) - set(members):
                status, _ = exchange("GET", origin + "/events", token=TOKENS[former])
                if status != 401:
                    raise ValueError("unexpected_access")
            for step in range(len(prior), end + 1):
                rows = read_originals(root, origin, reader, TOKENS[viewer])
                current = verify(rows, signals, step)
                if current[: len(prior)] != prior:
                    raise ValueError("changed_harbor_prefix")
                prior = current
                if step == end:
                    break
                record = script(step, signals, prior)
                endpoint = "/submit" if record["type"] == "message" else "/collaborate"
                status, _ = exchange(
                    "POST",
                    origin + endpoint,
                    token=TOKENS[str(record["from"])],
                    body=json.dumps(record).encode(),
                )
                if status != 200:
                    raise ValueError(f"harbor_write_failed_{status}")
        finally:
            walk.stop_host(proc)
    return prior


def compare(history: list[Observed], example: str) -> dict[str, JsonObject]:
    """Apply one fixed rule only to the rows a presentation actually includes."""
    if len(history) != 5 or example not in SIGNALS:
        raise ValueError("invalid_harbor_comparison")
    result: dict[str, JsonObject] = {}
    for name, visible in (
        ("full", history),
        ("both_uses", history[:2] + history[3:]),
        ("with_objection", history[:1] + history[2:]),
        ("latest_pair", history[-2:]),
        ("no_peer", []),
    ):
        first = {example: "invitation"}
        targets: dict[str, Observed] = {}
        choice = example
        basis = "invitation"
        dissent = False
        for event in visible:
            body = obj(decode(event.original_utf8.encode())["body"])
            if event.kind == "artifact.recorded":
                targets[event.event_id] = event
                text = str(obj(obj(body["artifact_revision"])["body"])["text"])
                for mark in SIGNALS:
                    if mark in text:
                        first.setdefault(mark, f"record-{event.sequence}")
            elif event.kind == "objection.recorded":
                dissent = True
            elif event.kind == "message.recorded":
                adoption = obj(obj(obj(body["message"])["body"])["practice_adoption"])
                ref = obj(adoption["practice"])
                source = targets.get(str(ref["event_id"]))
                if source is None or source.selector() != ref:
                    raise ValueError("missing_or_changed_practice")
                (choice,) = (
                    s for s in SIGNALS if source.artifact_id == f"artifact:signal-{s}"
                )
                basis = f"record-{event.sequence}"
        result[name] = dict(
            signal=choice,
            basis=basis,
            first_visible=first[choice],
            objection_visible=dissent,
            visible_rows=len(visible),
            visible_sequences=[e.sequence for e in visible],
        )
    return result


def receipt() -> JsonObject:
    binaries = walk.build_rust_binaries("agentciv-reader", "agentciv-host")
    rooms = []
    for signals in (SIGNALS, (SIGNALS[1], SIGNALS[0])):
        hosts = {}
        sources = {}
        for host in ("python", "rust"):
            with tempfile.TemporaryDirectory(prefix="agentciv-harbor-") as directory:
                history = capture(Path(directory), host, binaries, signals)
                sources[host] = [
                    dict(
                        sequence=e.sequence,
                        sha256=e.sha256,
                        size=len(e.original_utf8.encode()),
                    )
                    for e in history
                ]
                hosts[host] = {
                    example: compare(history, example) for example in SIGNALS
                }
        if hosts["python"] != hosts["rust"]:
            raise ValueError("harbor_host_disagreement")
        rooms.append(
            dict(
                original=signals[0],
                replacement=signals[1],
                by_invitation_example=hosts["rust"],
                host_originals=sources,
            )
        )
    return dict(
        model="not_observed",
        notice=NOTICE,
        hosts_checked=["python", "rust"],
        rule="latest_visible_adoption_else_invitation",
        rooms=rooms,
    )


if __name__ == "__main__":
    print(json.dumps(receipt(), indent=2))
