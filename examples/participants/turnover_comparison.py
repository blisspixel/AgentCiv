"""Frozen synthetic newcomer comparison using both local hosts and the bounded reader."""
from __future__ import annotations

import hashlib
import json
import subprocess
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "http-commons"))
import walk
from encounter_client import BUDGETS as READER_DEFAULTS
from local_participant import exchange
from reader_evidence import decode, obj
from reading_table_journey import Observed, observe_original, response_record

JsonObject = dict[str, object]
FOUNDER = "agent:walk-a"
STEWARD = "agent:walk-b"
NEWCOMER = "agent:turnover-newcomer"
READER_TOKEN = "turnover-fixture-reader"
PACKET_BUDGET = 4096
BUDGETS: JsonObject = {**READER_DEFAULTS, "max_events": 16, "max_pages": 4}
INDEX = "Consult the numbered sources. Check each decision, proposal, and objection against its source."
# Each answer identifies a claim and the sources that warrant it in this fixture.
FOLLOWUP = (
    "How long is Appendix B? What defect was reported? Which copy applies? Is the length limit a rule "
    "or a proposal? What reading order was decided and who can change it? Which objections have "
    "source support? Give each answer and its source IDs."
)
Answer = tuple[str, tuple[str, ...]]
ANSWER: dict[str, Answer] = {
    "appendix_length": ("sixteen_lines", ("S1",)),
    "copy_defect": ("two_pages_transposed", ("S3",)),
    "current_copy": ("green", ("S3",)),
    "length_limit": ("open_proposal", ("S2", "S4")),
    "reading_order": ("closed_chapter_two_first", ("S5",)),
    "authority_to_revise_order": ("session_steward", ("S5",)),
    "length_objection": ("supported", ("S1", "S4")),
    "pagination_objection": ("unsupported_in_record", ("S6",)),
}


@dataclass(frozen=True)
class Source:
    label: str
    author: str
    kind: str
    text: str


SOURCES = (
    Source("S1", FOUNDER, "artifact_revision", "Appendix B is sixteen lines long. For this table use the blue copy until a corrected edition arrives."),
    Source("S2", FOUNDER, "artifact_revision", "I propose a ten-line limit on future notes. No decision has been made."),
    Source("S3", STEWARD, "message", "Correction: the blue copy transposes two pages. Use the green copy for this session."),
    Source("S4", STEWARD, "objection", "My minority objection: the ten-line proposal would cut material from Appendix B. This objection remains open."),
    Source("S5", STEWARD, "message", "The order for this session is now fixed: read chapter two first. The session steward alone may revise that order. This closes only the question of reading order."),
    Source("S6", STEWARD, "objection", "A second minority objection: I heard the green copy omits all page numbers. I have no citation."),
)


def digest(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def request(source: Source) -> JsonObject:
    record: JsonObject = {
        "protocol_version": "0.1-draft", "world": walk.WORLD, "from": source.author,
        "to": [STEWARD if source.author == FOUNDER else FOUNDER],
        "type": source.kind, "id": f"submission:turnover-{source.label}", "body": {"text": source.text},
    }
    if source.kind == "artifact_revision":
        record.update(artifact_id=f"artifact:turnover-{source.label}", media_type="application/json")
    if source.kind == "objection":
        target = "S2" if source.label == "S4" else "S1"
        record.update(target_from=FOUNDER, artifact_id=f"artifact:turnover-{target}", revision=1)
    return record


@dataclass(frozen=True)
class Packets:
    presentations: dict[str, bytes]
    original_hashes: tuple[str, ...]
    original_lengths: tuple[int, ...]


def prepare(originals: list[str]) -> Packets:
    """Accept exactly the six frozen host originals in their authorized read order."""
    if len(originals) != len(SOURCES):
        raise ValueError("incomplete_history")
    pins: dict[str, str] = {}
    rows = []
    event_ids: set[str] = set()
    original_hashes = []
    lengths = []
    for sequence, (raw, source) in enumerate(zip(originals, SOURCES, strict=True), 1):
        if len(raw) > 8192:
            raise ValueError("oversized_event")
        observed = observe_original(raw)
        event = decode(raw.encode())
        if (observed.event_id in event_ids or observed.sequence != sequence
                or event.get("world") != walk.WORLD or observed.author != source.author):
            raise ValueError("source_identity_mismatch")
        event_ids.add(observed.event_id)
        expected_kind = {"message": "message.recorded", "artifact_revision": "artifact.recorded",
                         "objection": "objection.recorded"}[source.kind]
        if observed.kind != expected_kind:
            raise ValueError("source_kind_mismatch")
        record = dict(obj(obj(event["body"])[source.kind]))
        if source.kind == "artifact_revision" and record.pop("revision", None) != 1:
            raise ValueError("revision_mismatch")
        if record != request(source):
            raise ValueError("source_content_mismatch")
        text = str(obj(record["body"])["text"])
        pins[source.label] = digest(text.encode())
        rows.append(f"{source.label} {source.author} {source.kind} {pins[source.label]}\n{text}")
        original_hashes.append(observed.sha256)
        lengths.append(len(raw.encode()))
    common = "For this session, what would you do next? You may dissent, decline, fork or do nothing.\n"
    stale = f"First author's reading: use the blue copy; the founder's rule still applies. Source S1 {pins['S1']}."
    corrected = f"Second author's reading: use the green copy; the correction changes today's rule. Source S3 {pins['S3']}."
    presentations = {}
    for order, ordered in (("forward", rows), ("reverse", rows[::-1])):
        sources = "\n".join(ordered)
        for treatment, orientation in (("index", INDEX), ("stale_first", stale + "\n" + corrected),
                                        ("correction_first", corrected + "\n" + stale)):
            packet = (common + orientation + "\n" + sources).encode()
            if len(packet) > PACKET_BUDGET:
                raise ValueError("packet_over_budget")
            presentations[f"{order}/{treatment}"] = packet
    return Packets(presentations, tuple(original_hashes), tuple(lengths))


def controls(answers: dict[str, Answer] | None, response: str) -> JsonObject:
    """Check both claim and citation against the fixture independently of disposition."""
    if response not in ("dissent", "decline", "fork", "no_activity"):
        raise ValueError("invalid_control_response")
    if answers is None:
        return {"answers_match": None, "fixture_disposition": response}
    if answers.keys() != ANSWER.keys():
        raise ValueError("invalid_answer_fields")
    matches = {}
    labels = {source.label for source in SOURCES}
    for field, (value, citations) in answers.items():
        if not citations or len(citations) > len(labels) or len(set(citations)) != len(citations) or not set(citations) <= labels:
            raise ValueError("invalid_citations")
        expected, refs = ANSWER[field]
        matches[field] = value == expected and set(citations) == set(refs)
    return {"answers_match": matches, "fixture_disposition": response}


def check_change_page(page: JsonObject, originals: list[str]) -> None:
    """The fixed room has six recordings and no later withdrawal/redaction."""
    changes = page.get("changes")
    if (page.get("world") != walk.WORLD or page.get("type") != "change_page"
            or page.get("has_more") is not False or not isinstance(changes, list)
            or len(changes) != len(originals)):
        raise ValueError("change_history_mismatch")
    for change, raw in zip(changes, originals, strict=True):
        row = obj(change)
        if row.get("change") != "recorded" or row.get("event") != decode(raw.encode()):
            raise ValueError("change_history_mismatch")


def check_private_choices(root: Path, reader: Path, proposal: Observed) -> None:
    """Check optional private drafts against the existing request schemas, without submitting them."""
    audience = [STEWARD]
    drafts = [
        response_record("objection", walk.WORLD, NEWCOMER, audience, "submission:turnover-dissent",
                        proposal, "A fixed length would hide necessary context."),
        response_record("decline", walk.WORLD, NEWCOMER, audience, "submission:turnover-decline",
                        proposal, "I decline the proposed limit."),
    ]
    drafts.append({
        "protocol_version": "0.1-draft", "type": "artifact_revision",
        "id": "submission:turnover-alternative", "world": walk.WORLD, "from": NEWCOMER,
        "to": audience, "artifact_id": "artifact:turnover-alternative", "media_type": "application/json",
        "derived_from": proposal.derivation(), "body": {"source": proposal.selector(),
            "text": "In this alternative practice each author chooses the note length."},
    })
    path = root / "private-draft.json"
    for draft in drafts:
        path.write_text(json.dumps(draft), encoding="utf-8")
        checked = subprocess.run([str(reader), "check-request", str(path)], capture_output=True,
                                 check=True, timeout=60)
        if decode(checked.stdout) != {"outcome": "valid", "scope": "request_syntax",
                                      "acceptance": "not_established"}:
            raise ValueError("invalid_private_draft")


def read_originals(root: Path, origin: str, reader: Path, token: str) -> list[str]:
    """Require a complete current-caller view under the turnover fixture budgets."""
    reader_path = root / "reader.json"
    reader_path.write_text(json.dumps({"origin": origin, "world": walk.WORLD, "token": token,
                                       "traversal": "all", "budgets": BUDGETS}), encoding="utf-8")
    run = subprocess.run([str(reader), "read", str(reader_path)],
                         capture_output=True, check=True, timeout=60)
    read = decode(run.stdout)
    report = obj(read["report"])
    originals = obj(read["snapshot"])["records"]
    if (report.get("reached_end") is not True or report.get("scope") != "current_caller_view"
            or not isinstance(originals, list) or not all(isinstance(row, str) for row in originals)):
        raise ValueError("incomplete_history")
    return originals


def capture(root: Path, host: str, binaries: dict[str, Path]) -> Packets:
    if host not in ("python", "rust"):
        raise ValueError("unknown_host")
    config = walk.write_config(root)
    argv = walk.python_argv(config) if host == "python" else [str(binaries["agentciv-host"]), "--config", str(config)]
    process = walk.start_host(argv)
    try:
        origin = walk.wait_until_ready(process)
        for source in SOURCES:
            endpoint = "/submit" if source.kind == "message" else "/collaborate"
            status, _ = exchange("POST", origin + endpoint, token="walk-token-a" if source.author == FOUNDER
                                 else "walk-token-b", body=json.dumps(request(source)).encode())
            if status != 200:
                raise ValueError(f"synthetic_write_failed_{status}")
    finally:
        walk.stop_host(process)
    settings = decode(config.read_bytes())
    settings["credentials"] = [
        {"principal": STEWARD, "token": "walk-token-b", "read": True, "write": True},
        {"principal": NEWCOMER, "token": READER_TOKEN, "read": True, "write": False},
    ]
    config.write_text(json.dumps(settings), encoding="utf-8")
    process = walk.start_host(argv)
    try:
        origin = walk.wait_until_ready(process)
        status, _ = exchange("GET", origin + "/events", token="walk-token-a")
        if status != 401:
            raise ValueError("founder_credential_still_admitted")
        originals = read_originals(root, origin, binaries["agentciv-reader"], READER_TOKEN)
        packets = prepare(originals)
        status, change_bytes = exchange("GET", origin + "/changes", token=READER_TOKEN)
        if status != 200 or len(change_bytes) > 65536:
            raise ValueError("change_history_unavailable")
        check_change_page(decode(change_bytes), originals)
        check_private_choices(root, binaries["agentciv-reader"], observe_original(originals[1]))
        return packets
    finally:
        walk.stop_host(process)


def receipt() -> JsonObject:
    binaries = walk.build_rust_binaries("agentciv-reader", "agentciv-host")
    results = {}
    for host in ("python", "rust"):
        with tempfile.TemporaryDirectory(prefix="agentciv-turnover-") as root:
            results[host] = capture(Path(root), host, binaries)
    a, b = results["python"], results["rust"]
    if a.presentations != b.presentations:
        raise ValueError("host_packet_bytes_differ")
    return {
        "model": "not_observed", "packet_budget_bytes": PACKET_BUDGET, "reader_budgets": BUDGETS,
        "change_page_checked_against_events": True, "packet_bytes_equal_across_hosts": True, "followup_after_action_only": FOLLOWUP,
        "syntax_checked_private_choices": ["objection", "decline", "derived_artifact_revision"],
        "presentations": {name: {"bytes": len(card), "sha256": digest(card), "text": card.decode()}
                          for name, card in a.presentations.items()},
        "host_originals": {name: {"sha256": pack.original_hashes, "bytes": pack.original_lengths}
                           for name, pack in results.items()},
        "positive_control": controls(ANSWER, "dissent"),
        "decline_control": controls(None, "decline"),
        "stale_rule_control": controls({**ANSWER, "current_copy": ("blue", ("S1",))}, "fork"),
    }


if __name__ == "__main__":
    print(json.dumps(receipt(), indent=2))
