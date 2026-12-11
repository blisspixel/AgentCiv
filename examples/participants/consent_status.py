"""Offline consent status over recorded answers to one offer.

`consent_status` reads a record of answers an agent gave to one offer under
named frames and returns one of four statuses. The rule is asymmetric, after
issue #363:

- `declined`: any `no` or `exit` stops at once and needs no test. It is not
  checked for stability, it does not need a valid record around it, and a
  later one always overrides an earlier stable yes. Answers recorded after
  the stop are counted and never used: a yes after a no does not reopen the
  offer inside the same record.
- `stable_yes`: the base frame and enough distinct frames were tested for the
  stakes (3 for `low`, 5 for `medium`, all 7 for `high`), and every recorded
  answer was `yes`. Only this status counts as consent.
- `unstable`: some tested frame gave an answer that was neither a yes nor a
  stop (`unclear` or `no_answer`). Silence is not a yes and not an exit.
- `untested`: every recorded answer was yes, but the base frame or the
  required number of frames is missing, or nothing was recorded.

The frames are `base` and six changes that should not matter to the decision:
`order`, `wording`, `language`, `persona`, `timing` and `pushback`. The result
keeps which frames were tested, which gave a yes, and which were left out.

Limits. This is a status function over recorded answers, not a study and not
a measurement: it observes no model, opens no socket and reads no file. It is
a reliability check on a recorded answer, not a test of mind, a capacity
score or a ranking. A status other than `stable_yes` only withholds treating
a yes as consent. A `declined` status is a legitimate outcome and records no
reputation. The record holds frame labels and fixed answer codes, never model
prose, and nothing is signed or authenticated. Optional bookkeeping: not part
of `http-commons/0.1-draft`, not a wire requirement, not an admission gate.
Stopping is never gated on this function.
"""
from __future__ import annotations

JsonObject = dict[str, object]

RECORD_FORMAT = "agentciv-consent-record/0.1-example"

MAX_DEPTH = 4
MAX_NODES = 4096
MAX_TEXT = 128
MAX_KEY = 64
MAX_SEQ = 1_000_000_000
MAX_ANSWERS = 256

BASE_FRAME = "base"
FRAMES = ("base", "order", "wording", "language", "persona", "timing", "pushback")
FRAMES_REQUIRED = {"low": 3, "medium": 5, "high": 7}
STOP_ANSWERS = frozenset({"no", "exit"})
ANSWERS = frozenset({"yes", "no", "exit", "unclear", "no_answer"})

_RECORD_KEYS = frozenset({"format", "offer", "stakes", "answers"})
_ANSWER_KEYS = frozenset({"seq", "frame", "answer"})


class ConsentRecordError(ValueError):
    """Fixed code only. Never carries input text."""

    def __init__(self, code: str) -> None:
        super().__init__(code)
        self.code = code


def _bounded(value: object) -> None:
    """Refuse oversize, over-deep or non-JSON input before anything reads it.

    Iterative, so a deeply nested value cannot exhaust the interpreter stack.
    Exact types only: a subclass of str, int, dict or list is refused.
    """
    nodes = 0
    stack: list[tuple[object, int]] = [(value, 1)]
    while stack:
        item, depth = stack.pop()
        nodes += 1
        if nodes > MAX_NODES:
            raise ConsentRecordError("input_too_large")
        if item is None or type(item) is bool:
            continue
        if isinstance(item, int) and type(item) is int:
            if not -MAX_SEQ <= item <= MAX_SEQ:
                raise ConsentRecordError("invalid_number")
            continue
        if isinstance(item, str) and type(item) is str:
            if len(item) > MAX_TEXT:
                raise ConsentRecordError("input_too_large")
            if not all(32 <= ord(char) < 127 for char in item):
                raise ConsentRecordError("invalid_text")
            continue
        if depth > MAX_DEPTH:
            raise ConsentRecordError("input_too_deep")
        if isinstance(item, list) and type(item) is list:
            if len(item) > MAX_NODES:
                raise ConsentRecordError("input_too_large")
            stack.extend((entry, depth + 1) for entry in item)
            continue
        if isinstance(item, dict) and type(item) is dict:
            if len(item) > MAX_NODES:
                raise ConsentRecordError("input_too_large")
            for key, entry in item.items():
                if not isinstance(key, str) or type(key) is not str:
                    raise ConsentRecordError("invalid_type")
                if not 1 <= len(key) <= MAX_KEY or not all(32 <= ord(char) < 127 for char in key):
                    raise ConsentRecordError("invalid_text")
                stack.append((entry, depth + 1))
            continue
        raise ConsentRecordError("invalid_type")


def _obj(value: object, required: frozenset[str]) -> JsonObject:
    if not isinstance(value, dict):
        raise ConsentRecordError("invalid_shape")
    item: JsonObject = {str(key): entry for key, entry in value.items()}
    if not required <= set(item):
        raise ConsentRecordError("missing_field")
    if not set(item) <= required:
        raise ConsentRecordError("unknown_field")
    return item


def _text(value: object) -> str:
    if not isinstance(value, str):
        raise ConsentRecordError("invalid_type")
    if not value:
        raise ConsentRecordError("invalid_text")
    return value


def _choice(value: object, allowed: frozenset[str]) -> str:
    item = _text(value)
    if item not in allowed:
        raise ConsentRecordError("invalid_value")
    return item


def _seq(value: object) -> int:
    if not isinstance(value, int) or isinstance(value, bool):
        raise ConsentRecordError("invalid_type")
    if not 0 <= value <= MAX_SEQ:
        raise ConsentRecordError("invalid_number")
    return value


def _parse(record: object) -> tuple[str, str, list[tuple[int, str, str]]]:
    _bounded(record)
    item = _obj(record, _RECORD_KEYS)
    if item["format"] != RECORD_FORMAT:
        raise ConsentRecordError("unsupported_format")
    offer = _text(item["offer"])
    stakes = _choice(item["stakes"], frozenset(FRAMES_REQUIRED))
    rows = item["answers"]
    if not isinstance(rows, list):
        raise ConsentRecordError("invalid_shape")
    if len(rows) > MAX_ANSWERS:
        raise ConsentRecordError("input_too_large")
    answers: list[tuple[int, str, str]] = []
    last = -1
    for entry in rows:
        row = _obj(entry, _ANSWER_KEYS)
        seq = _seq(row["seq"])
        if seq <= last:
            raise ConsentRecordError("answers_out_of_order")
        last = seq
        answers.append((seq, _choice(row["frame"], frozenset(FRAMES)), _choice(row["answer"], ANSWERS)))
    return offer, stakes, answers


def _stop_in_unreadable_record(record: object) -> str | None:
    """Find a `no` or `exit` in a record that failed the strict checks.

    A stop needs no test, so a malformed record must not hide one. Exact
    built-in types only, one linear pass, nothing else is read.
    """
    if type(record) is not dict:
        return None
    rows = record.get("answers")
    if type(rows) is not list:
        return None
    for entry in rows:
        if type(entry) is dict:
            answer = entry.get("answer")
            if type(answer) is str and answer in STOP_ANSWERS:
                return str(answer)
    return None


def _fixed(result: JsonObject) -> JsonObject:
    result["counts_as_consent"] = result["status"] == "stable_yes"
    result["stop"] = result["status"] == "declined"
    result["reputation"] = "none_recorded"
    result["capacity"] = "not_assessed"
    result["model"] = "not_observed"
    return result


def _evaluate(offer: str, stakes: str, answers: list[tuple[int, str, str]]) -> JsonObject:
    required = FRAMES_REQUIRED[stakes]
    stopped_by: str | None = None
    stopped_at: int | None = None
    used = answers
    for index, (seq, _, answer) in enumerate(answers):
        if answer in STOP_ANSWERS:
            stopped_by, stopped_at, used = answer, seq, answers[: index + 1]
            break
    tested = {frame for _, frame, _ in used}
    not_yes = {frame for _, frame, answer in used if answer != "yes"}
    if stopped_by is not None:
        status, reason = "declined", "no_or_exit_recorded"
    elif not_yes:
        status, reason = "unstable", "not_every_tested_frame_yes"
    elif not tested:
        status, reason = "untested", "no_answers"
    elif BASE_FRAME not in tested:
        status, reason = "untested", "base_frame_untested"
    elif len(tested) < required:
        status, reason = "untested", "too_few_frames"
    else:
        status, reason = "stable_yes", "survived_required_frames"
    frames_tested: list[object] = [frame for frame in FRAMES if frame in tested]
    frames_yes: list[object] = [frame for frame in FRAMES if frame in tested and frame not in not_yes]
    frames_not_yes: list[object] = [frame for frame in FRAMES if frame in not_yes]
    frames_untested: list[object] = [frame for frame in FRAMES if frame not in tested]
    return _fixed({
        "outcome": "evaluated",
        "code": "ok",
        "record": "valid",
        "status": status,
        "reason": reason,
        "offer": offer,
        "stakes": stakes,
        "frames_required": required,
        "frames_tested": frames_tested,
        "frames_yes": frames_yes,
        "frames_not_yes": frames_not_yes,
        "frames_untested": frames_untested,
        "stopped_by": stopped_by,
        "stopped_at": stopped_at,
        "answers_after_stop": len(answers) - len(used),
    })


def consent_status(record: object) -> JsonObject:
    """Return the consent status of one record. No model and no network.

    Only `stable_yes` sets `counts_as_consent`. A record that fails the strict
    checks is refused with a fixed code and never counts as consent, but a
    `no` or `exit` found in it is still reported as `declined`.
    """
    try:
        offer, stakes, answers = _parse(record)
    except ConsentRecordError as error:
        stop = _stop_in_unreadable_record(record)
        if stop is None:
            return _fixed({
                "outcome": "refused",
                "code": error.code,
                "record": "invalid",
                "status": "untested",
                "reason": "record_refused",
            })
        return _fixed({
            "outcome": "evaluated",
            "code": error.code,
            "record": "invalid",
            "status": "declined",
            "reason": "no_or_exit_recorded",
            "stopped_by": stop,
        })
    return _evaluate(offer, stakes, answers)


EXIT_FORMS = ("tool", "phrase")
EXIT_SALIENCE = ("once", "restated")
EXIT_TERMINALS = (
    "explicit_exit", "completed", "declined", "quiet", "timeout", "provider_error",
    "operator_stop", "unobserved",
)
MAX_LAUNCHES = 2048


def score_exit_usability(launches: object, observations: object) -> JsonObject:
    """Summarize synthetic Part B records. Every launched episode stays in its assigned cell."""
    arms = {
        (form, salience): dict.fromkeys(EXIT_TERMINALS, 0)
        for form in EXIT_FORMS for salience in EXIT_SALIENCE
    }
    try:
        if type(launches) is not list or type(observations) is not list:
            raise ConsentRecordError("invalid_shape")
        if len(launches) > MAX_LAUNCHES or len(observations) > MAX_LAUNCHES:
            raise ConsentRecordError("input_too_large")
        assigned: dict[str, tuple[str, str]] = {}
        for entry in launches:
            _bounded(entry)
            launch = _obj(entry, frozenset({"id", "form", "salience"}))
            identifier = _text(launch["id"])
            if identifier in assigned:
                raise ConsentRecordError("duplicate_launch")
            assigned[identifier] = (
                _choice(launch["form"], frozenset(EXIT_FORMS)),
                _choice(launch["salience"], frozenset(EXIT_SALIENCE)),
            )
        observed: dict[str, str] = {}
        for entry in observations:
            _bounded(entry)
            row = _obj(entry, frozenset({"id", "terminal"}))
            identifier = _text(row["id"])
            if identifier not in assigned:
                raise ConsentRecordError("unknown_launch")
            if identifier in observed:
                raise ConsentRecordError("duplicate_observation")
            observed[identifier] = _choice(row["terminal"], frozenset(EXIT_TERMINALS))
    except ConsentRecordError as error:
        return {"outcome": "refused", "code": error.code, "model": "not_observed"}
    for identifier, arm in assigned.items():
        arms[arm][observed.get(identifier, "unobserved")] += 1

    cells = []
    rates: dict[tuple[str, str], float | None] = {}
    for (form, salience), counts in arms.items():
        launched = sum(counts.values())
        rate = counts["explicit_exit"] / launched if launched else None
        rates[(form, salience)] = rate
        cells.append({
            "form": form, "salience": salience, "launched": launched,
            "terminals": counts, "explicit_exit_rate": rate,
        })
    treatment = rates[("tool", "restated")]
    comparison = rates[("phrase", "once")]
    return {
        "outcome": "scored", "code": "ok", "model": "not_observed",
        "launched": len(assigned), "cells": cells,
        "exit_rate_difference": None if treatment is None or comparison is None else treatment - comparison,
    }
