"""Arithmetic over two invented tables. No model calls or participant inputs."""
from __future__ import annotations

import csv
from fractions import Fraction
from pathlib import Path
from statistics import mean, median

HERE = Path(__file__).resolve().parent
Row = dict[str, str]


def read_table(name: str) -> list[Row]:
    with (HERE / name).open(encoding="utf-8", newline="") as src:
        return list(csv.DictReader(src))


def total(rows: list[Row], corrected: set[int], swap: bool = False) -> tuple[int, int]:
    """Apply an edition to both exports. Empty set preserves original marks."""
    if sorted(int(r["serial"]) for r in rows) != list(range(1, 11)) or len({r["card"] for r in rows}) != 10:
        raise ValueError("expected ten unique cards")
    a = b = 0
    for r in rows:
        version = "new" if int(r["serial"]) in corrected else "old"
        left, right = (r[version + suffix] for suffix in ("_left", "_right"))
        if r["left_export"] not in ("A", "B") or {left, right} - {"0", "1"}:
            raise ValueError("missing or invalid mark")
        if (r["left_export"] == "A") != swap:
            a += int(left)
            b += int(right)
        else:
            a += int(right)
            b += int(left)
    return a, b


def metrics(bits: str, cost: int) -> tuple[Fraction, ...]:
    quality = Fraction(bits.count("1"), 4)
    return quality, quality * min(Fraction(1), Fraction(4, cost)), Fraction(bits == "1111"), Fraction(cost)


def sensitivity(rows: list[Row], alternative: bool) -> dict[str, tuple[Fraction, ...]]:
    """Apply the same counting rules to all six attempts for one invented side."""
    attempts: dict[tuple[int, int], tuple[str, int]] = {}
    finished: set[tuple[int, int]] = set()
    if len({r["side"] for r in rows}) != 1:
        raise ValueError("keep sides separate")
    for row in rows:
        key = int(row["slot"]), int(row["attempt"])
        bits, cost, index = row["correct"], int(row["cost"]), int(row["ambiguous_tray"])
        if key in attempts or len(bits) != 4 or set(bits) - {"0", "1"} or cost < 1:
            raise ValueError("invalid attempt")
        if row["finished"] == "yes":
            finished.add(key)
        elif row["finished"] != "no" or bits != "0000" or index:
            raise ValueError("unsupported status or credited technical failure")
        if index:
            if not 1 <= index <= 4 or bits[index - 1] != "0":
                raise ValueError("invalid alternate reading")
            if alternative:
                bits = bits[:index - 1] + "1" + bits[index:]
        attempts[key] = bits, cost
    if set(attempts) != {(s, a) for s in range(1, 4) for a in (1, 2)}:
        raise ValueError("incomplete table")
    first = [attempts[i, 1] for i in range(1, 4)]
    complete = [metrics(*attempts[i, 1]) for i in range(1, 4) if (i, 1) in finished]
    if not complete:
        raise ValueError("no first-attempt finishers")
    best = []
    for i, (bits, cost) in enumerate(first, 1):
        other, extra = attempts[i, 2]
        selected = other if other.count("1") > bits.count("1") else bits
        best.append(metrics(selected, cost + extra))
    union = "".join("1" if any(b[i] == "1" for b, _ in first) else "0" for i in range(4))
    initial = [metrics(*entry) for entry in first]
    return {
        "first": tuple(mean(col) for col in zip(*initial)),
        "best": tuple(mean(col) for col in zip(*best)),
        "median": tuple(median(col) for col in zip(*complete)),
        "pool": metrics(union, sum(c for _, c in first)),
    }


def main() -> None:
    cards = read_table("judgments.csv")
    for changes in (set(), {7}, {7, 8}, {7, 8, 9}):
        print("cards", sorted(changes), total(cards, changes), "swapped", total(cards, changes, True))
    table = read_table("trays.csv")
    print("side,alternative,statistic,quality,capped,full,cost")
    for side in sorted({r["side"] for r in table}):
        for alternative in (False, True):
            data = sensitivity([r for r in table if r["side"] == side], alternative)
            for name, values in data.items():
                print(side, alternative, name, *values, sep=",")


if __name__ == "__main__":
    main()
