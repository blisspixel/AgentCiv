"""Replay a fixed invented comparison, using exact rational arithmetic."""

from fractions import Fraction as F
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
from cases import INTENT_MET, PANEL, TRIALS, TRANSFER

Cell = tuple[int, int]
Sheet = tuple[Cell, ...]
Group = tuple[Sheet, ...]


def validate(group: Group, count: int) -> None:
    if len(group) != count or count < 1:
        raise ValueError("wrong number of sheets")
    for sheet in group:
        if len(sheet) != 4:
            raise ValueError("four tasks required")
        for actions, hit in sheet:
            if type(actions) is not int or type(hit) is not int:
                raise ValueError("integer counts required")
            if not 1 <= actions <= 12 or hit not in (0, 1) or (actions == 12 and hit):
                raise ValueError("invalid actions, credit or timeout")


def median(column: tuple[Cell, ...], finished_only: bool) -> F | None:
    values = sorted(a for a, _ in column if not finished_only or a < 12)
    n = len(values)
    return F(values[(n - 1) // 2] + values[n // 2], 2) if n else None


def pick(column: tuple[Cell, ...]) -> Cell:
    # A timeout always costs more actions than a finish. max keeps the first tie.
    return max(column, key=lambda cell: (cell[1], -cell[0]))


def efficiency(sheet: Sheet, panel: Group, finishers: bool, cap: bool) -> F | None:
    total = F(0)
    for (actions, _), column in zip(sheet, zip(*panel, strict=True), strict=True):
        baseline = median(column, finishers)
        if baseline is None:
            return None
        if actions < 12:
            ratio = baseline / actions
            total += min(F(1), ratio) if cap else ratio
    return total / len(sheet)


def score(group: Group) -> tuple[int, int, int, F, F | None, F | None]:
    validate(group, len(group))
    selected = tuple(pick(column) for column in zip(*group, strict=True))
    finished = sum(a < 12 for a, _ in selected)
    cost = sum(1 + a for row in group for a, _ in row)
    return (
        sum(q for _, q in selected),
        finished,
        cost,
        F(finished, cost),
        efficiency(selected, PANEL, False, True),
        efficiency(selected, PANEL, True, True),
    )


def main() -> None:
    for group, count in ((PANEL, 5), (TRIALS, 3), (TRANSFER, 1)):
        validate(group, count)
    for flag in (False, True):
        values = [median(c, flag) for c in zip(*PANEL, strict=True)]
        print("finishers" if flag else "starts", *values)
    print("sheet hits finishes tokens finishes/token speed-starts speed-finishers")
    for index, sheet in enumerate(PANEL, 1):
        print(f"reference{index}", *score((sheet,)))
    print("reference mean literal fraction", F(sum(score((s,))[0] for s in PANEL), 20))
    print("reference-pool", *score(PANEL))
    print("first", *score(TRIALS[:1]))
    print("oracle-of-three", *score(TRIALS))
    print("transfer", *score(TRANSFER))
    print(
        "first uncapped",
        *(efficiency(TRIALS[0], PANEL, f, False) for f in (False, True)),
    )
    print("first return literal credit", TRIALS[0][-1][1], "intent met", INTENT_MET)


if __name__ == "__main__":
    main()
