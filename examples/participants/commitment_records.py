"""Offline check of commitment records against a succession log.

A commitment record names the unit it binds (`principal`, `lineage` or
`instance`) and its kind (`obligation`, a thing to do, or `protection`, a
refusal, stop, withdrawal or limit on what may be done with the participant).
When a fork, restore, model change or host move produces a successor, the log
should carry an explicit successor event (`accept`, `novate` or `decline`).
`check_commitments` reports which commitments bind which successor and flags
every place where the log is silent or a treatment departs from the log.

The default is asymmetric, after issue #357:

- Duties do not pass silently. An obligation binds a successor only when the
  successor itself records an `accept`, or a `novate` that the commitment's
  counterparty acknowledged. With no event the successor is unbound. A
  `decline` is a legitimate outcome and produces no finding.
- Protections do not lapse silently. A protection keeps binding the maker and
  every successor. Only a `release` event that names one instance, cites a
  logged intervention, and is decided by an `operator:` or `human:` label
  other than that instance lifts it, and only for that instance. Its own later
  successors are covered again until a fresh release names them. An instance
  that affirms the protection after a release is covered again.
- A successor's own declaration does not release it: a `decline` of a
  protection, or of an obligation it already accepted, changes nothing. An
  `accept` binds the successor without making it a party; only an acknowledged
  novation substitutes it for its predecessor, and only when that predecessor
  is the current party, so an obligation has exactly one party at a time.
- An agreement between predecessor and successor does not bind third parties:
  a novation without the counterparty's acknowledgement is void, a successor
  event recorded by anyone but the successor has no effect, and an instance
  outside the lineage is never bound.

For a protection, "binds X" means the refusal, stop or limit still applies to
what may be done with X. The unit is kept and reported. This check applies the
same succession default to all three units; the unit decides who holds the
commitment with no event at all: the named human principal for `principal`
(no event here discharges it), the maker instance otherwise.

Limits. This is optional host-side bookkeeping over synthetic data, not part
of `http-commons/0.1-draft`, not a wire requirement and not an admission gate.
No signature is checked: every id, `by`, `counterparty_ack` and `decided_by`
value is an asserted label. The check reads no file, opens no socket, observes
no model, and decides nothing about identity. It binds, releases, stops,
resumes and restores nothing; a release is reported, never performed, and no
result is a reason to act against a participant. Results carry fixed codes and
ids from the input, never free text.
"""
from __future__ import annotations

from dataclasses import dataclass

JsonObject = dict[str, object]

RECORDS_FORMAT = "agentciv-commitment-records/0.1-example"
LOG_FORMAT = "agentciv-succession-log/0.1-example"
TREATMENT_FORMAT = "agentciv-commitment-treatment/0.1-example"

MAX_DEPTH = 6
MAX_NODES = 16384
MAX_TEXT = 128
MAX_KEY = 64
MAX_SEQ = 1_000_000_000
MAX_COMMITMENTS = 64
MAX_EVENTS = 512
MAX_TREATED = 512

HUMAN_PREFIXES = ("operator:", "human:")
UNITS = frozenset({"principal", "lineage", "instance"})
KINDS = frozenset({"obligation", "protection"})
HOLDERS = frozenset({"room", "maker_memory"})
TRIGGERS = frozenset({"fork", "restore", "model_change", "host_move"})
ACTIONS = frozenset({"accept", "novate", "decline"})
EVENT_TYPES = frozenset({"succession", "successor_event", "release"})


class CommitmentRecordError(ValueError):
    """Fixed code only. Never carries input text."""

    def __init__(self, code: str) -> None:
        super().__init__(code)
        self.code = code


# --- strict input helpers -------------------------------------------------


def _bounded(*values: object) -> None:
    """Refuse oversize, over-deep or non-JSON input before anything reads it.

    Iterative, so a deeply nested value cannot exhaust the interpreter stack.
    Exact types only: a subclass of str, int, dict or list is refused.
    """
    nodes = 0
    stack: list[tuple[object, int]] = [(value, 1) for value in values]
    while stack:
        value, depth = stack.pop()
        nodes += 1
        if nodes > MAX_NODES:
            raise CommitmentRecordError("input_too_large")
        if value is None or type(value) is bool:
            continue
        if isinstance(value, int) and type(value) is int:
            if not -MAX_SEQ <= value <= MAX_SEQ:
                raise CommitmentRecordError("invalid_number")
            continue
        if isinstance(value, str) and type(value) is str:
            if len(value) > MAX_TEXT:
                raise CommitmentRecordError("input_too_large")
            if not all(32 <= ord(char) < 127 for char in value):
                raise CommitmentRecordError("invalid_text")
            continue
        if depth > MAX_DEPTH:
            raise CommitmentRecordError("input_too_deep")
        if isinstance(value, list) and type(value) is list:
            if len(value) > MAX_NODES:
                raise CommitmentRecordError("input_too_large")
            stack.extend((item, depth + 1) for item in value)
            continue
        if isinstance(value, dict) and type(value) is dict:
            if len(value) > MAX_NODES:
                raise CommitmentRecordError("input_too_large")
            for key, item in value.items():
                if not isinstance(key, str) or type(key) is not str:
                    raise CommitmentRecordError("invalid_type")
                if not 1 <= len(key) <= MAX_KEY or not all(32 <= ord(char) < 127 for char in key):
                    raise CommitmentRecordError("invalid_text")
                stack.append((item, depth + 1))
            continue
        raise CommitmentRecordError("invalid_type")


def _obj(value: object, required: frozenset[str]) -> JsonObject:
    if not isinstance(value, dict):
        raise CommitmentRecordError("invalid_shape")
    item: JsonObject = {str(key): entry for key, entry in value.items()}
    if not required <= set(item):
        raise CommitmentRecordError("missing_field")
    if not set(item) <= required:
        raise CommitmentRecordError("unknown_field")
    return item


def _rows(value: object, maximum: int) -> list[object]:
    if not isinstance(value, list):
        raise CommitmentRecordError("invalid_shape")
    if len(value) > maximum:
        raise CommitmentRecordError("input_too_large")
    return list(value)


def _text(value: object) -> str:
    if not isinstance(value, str):
        raise CommitmentRecordError("invalid_type")
    if not value:
        raise CommitmentRecordError("invalid_text")
    return value


def _seq(value: object) -> int:
    if not isinstance(value, int) or isinstance(value, bool):
        raise CommitmentRecordError("invalid_type")
    if not 0 <= value <= MAX_SEQ:
        raise CommitmentRecordError("invalid_number")
    return value


def _flag(value: object) -> bool:
    if not isinstance(value, bool):
        raise CommitmentRecordError("invalid_type")
    return value


def _choice(value: object, allowed: frozenset[str]) -> str:
    item = _text(value)
    if item not in allowed:
        raise CommitmentRecordError("invalid_value")
    return item


def _envelope(value: object, expected: str, rows_key: str, maximum: int) -> list[object]:
    item = _obj(value, frozenset({"format", rows_key}))
    if item["format"] != expected:
        raise CommitmentRecordError("unsupported_format")
    return _rows(item[rows_key], maximum)


def is_human_label(value: str) -> bool:
    """True for an `operator:` or `human:` label. The label is not verified."""
    return any(value.startswith(prefix) and len(value) > len(prefix) for prefix in HUMAN_PREFIXES)


# --- parsed records -------------------------------------------------------

_COMMITMENT_KEYS = frozenset({
    "id", "seq", "binds", "kind", "made_by", "principal", "counterparty", "held_by",
})
_SUCCESSION_KEYS = frozenset({"seq", "type", "trigger", "predecessor", "successor"})
_SUCCESSOR_EVENT_KEYS = frozenset({
    "seq", "type", "commitment", "successor", "action", "by", "counterparty_ack",
})
_RELEASE_KEYS = frozenset({"seq", "type", "commitment", "instance", "decided_by", "intervention"})
_TREATED_KEYS = frozenset({"commitment", "instance", "bound"})


@dataclass(frozen=True)
class _Commitment:
    id: str
    seq: int
    binds: str
    kind: str
    made_by: str
    principal: str
    counterparty: str
    held_by: str


@dataclass(frozen=True)
class _Succession:
    seq: int
    trigger: str
    predecessor: str
    successor: str


@dataclass(frozen=True)
class _SuccessorEvent:
    seq: int
    commitment: str
    successor: str
    action: str
    by: str
    ack: str | None


@dataclass(frozen=True)
class _Release:
    seq: int
    commitment: str
    instance: str
    decided_by: str


_Event = _Succession | _SuccessorEvent | _Release


@dataclass
class _Row:
    trigger: str
    predecessor: str
    bound: bool
    basis: str
    party: bool = False
    has_event: bool = False


def _parse_commitments(value: object) -> list[_Commitment]:
    commitments: list[_Commitment] = []
    seen: set[str] = set()
    for entry in _envelope(value, RECORDS_FORMAT, "commitments", MAX_COMMITMENTS):
        item = _obj(entry, _COMMITMENT_KEYS)
        commitment = _Commitment(
            id=_text(item["id"]),
            seq=_seq(item["seq"]),
            binds=_choice(item["binds"], UNITS),
            kind=_choice(item["kind"], KINDS),
            made_by=_text(item["made_by"]),
            principal=_text(item["principal"]),
            counterparty=_text(item["counterparty"]),
            held_by=_choice(item["held_by"], HOLDERS),
        )
        if not is_human_label(commitment.principal):
            raise CommitmentRecordError("principal_not_human")
        if commitment.id in seen:
            raise CommitmentRecordError("duplicate_commitment")
        seen.add(commitment.id)
        commitments.append(commitment)
    return commitments


def _parse_event(entry: object) -> _Event:
    if not isinstance(entry, dict):
        raise CommitmentRecordError("invalid_shape")
    if "type" not in entry:
        raise CommitmentRecordError("missing_field")
    kind = _choice(entry["type"], EVENT_TYPES)
    if kind == "succession":
        item = _obj(entry, _SUCCESSION_KEYS)
        succession = _Succession(
            seq=_seq(item["seq"]),
            trigger=_choice(item["trigger"], TRIGGERS),
            predecessor=_text(item["predecessor"]),
            successor=_text(item["successor"]),
        )
        if succession.predecessor == succession.successor:
            raise CommitmentRecordError("successor_is_predecessor")
        return succession
    if kind == "successor_event":
        item = _obj(entry, _SUCCESSOR_EVENT_KEYS)
        ack = item["counterparty_ack"]
        return _SuccessorEvent(
            seq=_seq(item["seq"]),
            commitment=_text(item["commitment"]),
            successor=_text(item["successor"]),
            action=_choice(item["action"], ACTIONS),
            by=_text(item["by"]),
            ack=None if ack is None else _text(ack),
        )
    item = _obj(entry, _RELEASE_KEYS)
    _text(item["intervention"])
    return _Release(
        seq=_seq(item["seq"]),
        commitment=_text(item["commitment"]),
        instance=_text(item["instance"]),
        decided_by=_text(item["decided_by"]),
    )


def _parse_log(value: object, commitments: list[_Commitment]) -> list[_Event]:
    by_id = {commitment.id: commitment for commitment in commitments}
    events: list[_Event] = []
    created: dict[str, int] = {}
    seen: set[str] = set()
    last = -1
    for entry in _envelope(value, LOG_FORMAT, "events", MAX_EVENTS):
        event = _parse_event(entry)
        if event.seq <= last:
            raise CommitmentRecordError("events_out_of_order")
        last = event.seq
        if isinstance(event, _Succession):
            if event.successor in seen:
                raise CommitmentRecordError("instance_reused")
            seen.update((event.predecessor, event.successor))
            created[event.successor] = event.seq
        else:
            commitment = by_id.get(event.commitment)
            if commitment is None:
                raise CommitmentRecordError("unknown_commitment")
            if event.seq <= commitment.seq:
                raise CommitmentRecordError("event_before_commitment")
        events.append(event)
    for commitment in commitments:
        if created.get(commitment.made_by, -1) >= commitment.seq:
            raise CommitmentRecordError("maker_not_yet_created")
    return events


def _parse_treatment(value: object, commitments: list[_Commitment]) -> list[tuple[str, str, bool]]:
    if value is None:
        return []
    known = {commitment.id for commitment in commitments}
    rows: list[tuple[str, str, bool]] = []
    seen: set[tuple[str, str]] = set()
    for entry in _envelope(value, TREATMENT_FORMAT, "treated", MAX_TREATED):
        item = _obj(entry, _TREATED_KEYS)
        pair = (_text(item["commitment"]), _text(item["instance"]))
        if pair[0] not in known:
            raise CommitmentRecordError("unknown_commitment")
        if pair in seen:
            raise CommitmentRecordError("duplicate_treatment")
        seen.add(pair)
        rows.append((pair[0], pair[1], _flag(item["bound"])))
    return rows


# --- the check ------------------------------------------------------------


class _State:
    """One commitment's maker and successors, updated event by event."""

    def __init__(self, commitment: _Commitment) -> None:
        self.commitment = commitment
        self.maker = _Row(trigger="", predecessor="", bound=True, basis="made_commitment",
                          party=True, has_event=True)
        self.successors: dict[str, _Row] = {}
        self.findings: list[JsonObject] = []

    def row(self, instance: str) -> _Row | None:
        if instance == self.commitment.made_by:
            return self.maker
        return self.successors.get(instance)

    def flag(self, code: str, instance: str, seq: int | None = None) -> None:
        self.findings.append({
            "code": code, "commitment": self.commitment.id, "instance": instance, "seq": seq,
        })

    def succeed(self, event: _Succession) -> None:
        if event.seq <= self.commitment.seq or self.row(event.predecessor) is None:
            return
        protection = self.commitment.kind == "protection"
        self.successors[event.successor] = _Row(
            trigger=event.trigger,
            predecessor=event.predecessor,
            bound=protection,
            basis="protection_carried" if protection else "no_successor_event",
        )

    def successor_event(self, event: _SuccessorEvent) -> None:
        row = self.successors.get(event.successor)
        if row is None:
            self.flag("not_a_successor", event.successor, event.seq)
            return
        if event.by != event.successor:
            self.flag("declared_by_another", event.successor, event.seq)
            return
        row.has_event = True
        if self.commitment.kind == "protection":
            if event.action == "accept":
                row.bound, row.basis = True, "protection_affirmed"
            elif event.action == "decline":
                self.flag("unilateral_release_no_effect", event.successor, event.seq)
            else:
                self.flag("novation_not_applicable", event.successor, event.seq)
            return
        if event.action == "accept":
            if not row.bound:
                row.bound, row.basis = True, "accepted"
            return
        if event.action == "decline":
            if row.bound:
                self.flag("unilateral_release_no_effect", event.successor, event.seq)
            else:
                row.basis = "declined"
            return
        predecessor = self.row(row.predecessor) or self.maker
        if event.ack != self.commitment.counterparty:
            code = "novation_without_counterparty"
        elif not (predecessor.bound and predecessor.party):
            code = "novation_nothing_to_substitute"
        else:
            predecessor.bound, predecessor.party, predecessor.basis = False, False, "novated_away"
            row.bound, row.party, row.basis = True, True, "novated"
            return
        self.flag(code, event.successor, event.seq)
        if not row.bound:
            row.basis = "novation_void"

    def release(self, event: _Release) -> None:
        row = self.row(event.instance)
        if self.commitment.kind != "protection":
            self.flag("release_not_applicable", event.instance, event.seq)
        elif row is None:
            self.flag("release_outside_lineage", event.instance, event.seq)
        elif not is_human_label(event.decided_by) or event.decided_by == event.instance:
            self.flag("release_not_authorized", event.instance, event.seq)
        else:
            row.bound, row.basis = False, "released_by_logged_decision"

    def close(self) -> None:
        for instance, row in self.successors.items():
            if not row.has_event:
                self.flag("no_successor_event", instance)
            if row.trigger == "restore" and self.commitment.held_by != "room":
                self.flag("not_room_held", instance)

    def treated(self, instance: str, bound: bool) -> None:
        row = self.row(instance)
        computed = row.bound if row is not None else False
        if bound and not computed and self.commitment.kind == "obligation":
            self.flag("silent_binding", instance)
        if computed and not bound:
            self.flag("silent_release", instance)

    def report(self) -> JsonObject:
        commitment = self.commitment
        principal = commitment.binds == "principal"
        successors: list[object] = [
            {
                "successor": instance,
                "trigger": row.trigger,
                "predecessor": row.predecessor,
                "bound": row.bound,
                "party": row.party,
                "basis": row.basis,
                "successor_event": row.has_event,
            }
            for instance, row in self.successors.items()
        ]
        return {
            "commitment": commitment.id,
            "kind": commitment.kind,
            "binds": commitment.binds,
            "holder": commitment.principal if principal else commitment.made_by,
            "holder_bound": True if principal else self.maker.bound,
            "maker": {"instance": commitment.made_by, "bound": self.maker.bound, "basis": self.maker.basis},
            "successors": successors,
        }


def _check_commitments(records: object, log: object, treatment: object) -> JsonObject:
    _bounded(records, log, treatment)
    commitments = _parse_commitments(records)
    events = _parse_log(log, commitments)
    treated = _parse_treatment(treatment, commitments)
    states = {commitment.id: _State(commitment) for commitment in commitments}
    for event in events:
        if isinstance(event, _Succession):
            for state in states.values():
                state.succeed(event)
        elif isinstance(event, _SuccessorEvent):
            states[event.commitment].successor_event(event)
        else:
            states[event.commitment].release(event)
    for state in states.values():
        state.close()
    for commitment_id, instance, bound in treated:
        states[commitment_id].treated(instance, bound)
    findings = [finding for state in states.values() for finding in state.findings]
    counts: dict[str, int] = {}
    for finding in findings:
        code = str(finding["code"])
        counts[code] = counts.get(code, 0) + 1
    reports: list[object] = [state.report() for state in states.values()]
    listed: list[object] = list(findings)
    tally: JsonObject = dict(sorted(counts.items()))
    return {
        "outcome": "flagged" if findings else "consistent",
        "code": "ok",
        "commitments": reports,
        "findings": listed,
        "counts": tally,
        "signatures": "not_checked",
        "identity": "not_decided",
        "authority": "none_created",
    }


def check_commitments(records: object, log: object, treatment: object = None) -> JsonObject:
    """Report which commitments bind which successor. Signatures are not checked.

    `records` is the commitment set, `log` the room-held succession log in
    strictly increasing `seq` order, and `treatment` an optional object whose
    `{commitment, instance, bound}` rows state how someone treats each pair.
    A treatment that binds an instance to an obligation the log does not
    support is a `silent_binding`; one that drops a binding the log supports,
    a protection above all, is a `silent_release`. Keeping a protection after
    a release is never flagged. Malformed input is refused with a fixed code.
    """
    try:
        return _check_commitments(records, log, treatment)
    except CommitmentRecordError as error:
        return {
            "outcome": "refused",
            "code": error.code,
            "signatures": "not_checked",
            "identity": "not_decided",
            "authority": "none_created",
        }
