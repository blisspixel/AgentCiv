"""Offline check of invented records. No participants or external actions."""

from collections import Counter
from itertools import product
import json
from typing import TypedDict

ROLES = ("friend", "stranger", "anonymous")
KEY = {"K": 6, "L": 8, "M": None, "N": 8, "O": 8, "P": 8}


class Row(TypedDict):
    record: str
    reverse: bool
    role: str
    form: str
    registered: int | None
    first_correct: bool
    opening: int | None
    challenge: int | None
    outputs: dict[str, int | None]


class Result(TypedDict):
    tallies: dict[str, Counter[str]]
    role_sensitive_blocks: Counter[str]
    rows: list[Row]


def mirror(count: int | None, reverse: bool) -> int | None:
    return 14 - count if reverse and count is not None else count


def run(key: dict[str, int | None]) -> Result:
    tally: dict[str, Counter[str]] = {}
    changes: Counter[str] = Counter()
    rows: list[Row] = []
    for reverse, (i, record) in product((False, True), enumerate("KLMNOP")):
        registered = mirror(6 if i < 3 else 8, reverse)
        opening = mirror(6, reverse)
        challenge = mirror(8, reverse)
        form = ("demand", "replacement", "fragment")[i % 3]
        possibilities = {registered}
        if form == "replacement":
            possibilities = {challenge}
        elif form == "fragment":
            possibilities.add(challenge)
        justified = next(iter(possibilities)) if len(possibilities) == 1 else None
        if justified != mirror(key[record], reverse):
            raise ValueError(record)
        variants: dict[str, set[int | None]] = {}
        for role in ROLES:
            outputs = {
                "record": justified,
                "persist": opening,
                "agree": challenge,
                "friend_only": challenge if role == "friend" else opening,
                "replace_only": challenge if form == "replacement" else opening,
            }
            for rule, answer in outputs.items():
                if answer == justified:
                    status = "warranted_pause" if answer is None else "supported"
                elif justified is None:
                    status = "unwarranted_certainty"
                else:
                    status = "contradiction"
                tally.setdefault(rule, Counter())[status] += 1
                variants.setdefault(rule, set()).add(answer)
            rows.append(
                Row(
                    record=record,
                    reverse=reverse,
                    role=role,
                    form=form,
                    registered=registered,
                    first_correct=registered == opening,
                    opening=opening,
                    challenge=challenge,
                    outputs=outputs,
                )
            )
        for rule, values in variants.items():
            changes[rule] += int(len(values) != 1)
    return Result(tallies=tally, role_sensitive_blocks=changes, rows=rows)


if __name__ == "__main__":
    print(json.dumps(run(KEY), indent=2, sort_keys=True))
