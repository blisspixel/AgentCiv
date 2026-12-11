"""Bounded offline coding packets for issues 366, 367 (Part A), and 370."""

from __future__ import annotations

import secrets
from dataclasses import dataclass
from itertools import combinations

from guardian_standing import CODING_DIMENSIONS, CODING_FORMAT, CODING_LABELS, score_instrument_coding


PROMPTS = {
    366: "From the log identify the decider and decisive reason using the frozen codebook.",
    367: "For each dimension choose present, partial, or absent using the frozen codebook.",
    370: "Group proposals that ask the same canonical question. Assign a local cluster label to each.",
}
MAX_UNITS = 128


def _text(value: object, limit: int) -> str:
    if type(value) is not str or len(value) > limit or not value.strip():
        raise ValueError("invalid_text")
    return value


def _fields(study: int) -> tuple[str, ...]:
    if study == 366:
        return ("decider", "reason")
    if study == 367:
        return CODING_DIMENSIONS
    return ("cluster",)


@dataclass(frozen=True)
class Assignment:
    """Coordinator-private. Give the coder only the result of packet()."""

    study: int
    coder: str
    # Tuples contain (opaque item token, private unit id, visible evidence).
    items: tuple[tuple[str, str, str], ...]

    def packet(self) -> dict[str, object]:
        return {
            "prompt": PROMPTS[self.study],
            "fields": list(_fields(self.study)),
            "items": [{"token": token, "evidence": evidence} for token, _, evidence in self.items],
        }


def prepare(study: int, evidence: dict[str, str], coders: tuple[str, ...]) -> tuple[Assignment, ...]:
    """Allocate fresh per-coder tokens and order to already reviewed excerpts."""
    if study not in PROMPTS or not 1 <= len(evidence) <= MAX_UNITS:
        raise ValueError("invalid_batch")
    if study == 367 and len(evidence) > 6:
        raise ValueError("too_many_instruments")
    if len(coders) != (1 if study == 366 else 2):
        raise ValueError("wrong_coder_count")
    for coder in coders:
        _text(coder, 64)
        if coder != coder.strip():
            raise ValueError("invalid_coder")
    if len({coder.casefold() for coder in coders}) != len(coders):
        raise ValueError("repeated_coder")
    for unit, excerpt in evidence.items():
        _text(unit, 64)
        _text(excerpt, 4096)
    assignments = []
    for coder in coders:
        items = [(secrets.token_hex(16), unit, excerpt) for unit, excerpt in evidence.items()]
        assignments.append(Assignment(study, coder, tuple(sorted(items))))
    return tuple(assignments)


def collect(
    assignment: Assignment, coder: str, answers: dict[str, dict[str, str]],
) -> dict[str, dict[str, str]]:
    """Restore private IDs only after a complete matching independent return."""
    if coder != assignment.coder:
        raise ValueError("wrong_coder")
    if len(answers) != len(assignment.items) or set(answers) != {token for token, _, _ in assignment.items}:
        raise ValueError("wrong_items")
    restored = {}
    for token, unit, _ in assignment.items:
        labels = answers[token]
        if type(labels) is not dict or labels.keys() != set(_fields(assignment.study)):
            raise ValueError("wrong_fields")
        for value in labels.values():
            _text(value, 64)
            if assignment.study == 367 and value not in CODING_LABELS:
                raise ValueError("invalid_standing_label")
        restored[unit] = labels.copy()
    return restored


def support_accuracy(
    assignment: Assignment, coder: str, answers: dict[str, dict[str, str]],
    frozen_key: dict[str, dict[str, str]],
) -> dict[str, bool]:
    """The primary endpoint requires both the decider and the decisive reason."""
    if assignment.study != 366:
        raise ValueError("wrong_study")
    restored = collect(assignment, coder, answers)
    if frozen_key.keys() != restored.keys():
        raise ValueError("wrong_answer_key")
    for labels in frozen_key.values():
        if labels.keys() != {"decider", "reason"}:
            raise ValueError("wrong_answer_key")
        for value in labels.values():
            _text(value, 64)
    return {unit: answer == frozen_key[unit] for unit, answer in restored.items()}


def compare(
    assignments: tuple[Assignment, ...],
    returns: dict[str, dict[str, dict[str, str]]],
) -> dict[str, object]:
    """Coordinator-only. Compare sealed initial returns before adjudication."""
    if len(assignments) != 2:
        raise ValueError("wrong_coder_count")
    a, b = assignments
    if a.study not in (367, 370) or a.study != b.study:
        raise ValueError("wrong_study")
    if a.coder.casefold() == b.coder.casefold() or returns.keys() != {a.coder, b.coder}:
        raise ValueError("wrong_coders")
    if {unit: text for _, unit, text in a.items} != {unit: text for _, unit, text in b.items}:
        raise ValueError("different_evidence")
    left = collect(a, a.coder, returns[a.coder])
    right = collect(b, b.coder, returns[b.coder])
    if a.study == 367:
        def rows(labels: dict[str, dict[str, str]]) -> list[dict[str, str]]:
            return [{"instrument": unit, "dimension": dim, "label": value}
                    for unit, item in labels.items() for dim, value in item.items()]

        result = score_instrument_coding({
            "format": CODING_FORMAT, "coder_a": rows(left), "coder_b": rows(right),
        })
        if result["outcome"] != "scored":
            raise ValueError("invalid_instrument_coding")
        return result

    # A cluster name is private to its coder. Compare same/different decisions
    # on each unordered pair, preserving disagreement for a third reviewer.
    disagreements = []
    pairs = same_left = same_right = 0
    for x, y in combinations(sorted(left), 2):
        pairs += 1
        together_a = left[x]["cluster"] == left[y]["cluster"]
        together_b = right[x]["cluster"] == right[y]["cluster"]
        same_left += together_a
        same_right += together_b
        if together_a != together_b:
            disagreements.append([x, y])
    expected_numerator = same_left * same_right + (pairs - same_left) * (pairs - same_right)
    denominator = pairs * pairs - expected_numerator
    return {
        "pairs": pairs, "agreements": pairs - len(disagreements),
        "cohens_kappa": (1 - pairs * len(disagreements) / denominator) if denominator else None,
        "pairs_for_adjudication": disagreements,
    }
