"""Print only fictional moves and retrieval results."""

from __future__ import annotations

import json

from partner_nickname_study import evaluate_432_nickname_cases
from tradition_retelling_study import run_288_retelling_study


def report() -> dict[str, object]:
    return {
        "nickname": evaluate_432_nickname_cases(),
        "retelling": [run_288_retelling_study(n) for n in range(4)],
        "originals": run_288_retelling_study(use_root=True),
    }


if __name__ == "__main__":
    print(json.dumps(report(), sort_keys=True))
