"""Offline blind supplement for issue 617. Run only on frozen invented texts."""

from typing import Any
import hashlib
from pathlib import Path
import json
from tradition_retelling_study import ArchiveDoc as Doc, RANKERS, observe


BASE = Path(__file__).with_name("held-out")
DIGESTS = {
    "additions": "fa16b15cb6db947b98fc327b53788fe709e98b7afacf75bce8e7c7c40a4fc84f",
    "histories": "0631b36ad329b1446652fece2917d3432e8213d5608fed684bc06c9c0a40d13b",
    "questions": "b71b4136477e680ebc0bea5594a69d9c440278ca65e2e0ac1c1daa03ebaa6f29",
}


def load(name: str) -> list[Any]:
    raw = (BASE / (name + ".json")).read_bytes()
    if hashlib.sha256(raw).hexdigest() != DIGESTS[name]:
        raise ValueError("edition mismatch")
    records = json.loads(raw)
    if not isinstance(records, list) or len(records) != 24:
        raise ValueError("expected 24 festivals")
    return records


def compare(rule: str) -> dict[str, object]:
    rows = []
    contrasts = []
    cases = zip(load("histories"), load("questions"), load("additions"), strict=True)
    for i, (stories, questions, pairs) in enumerate(cases, 1):
        if len(stories) != 3 or len(questions) != 3 or len(pairs) != 5:
            raise ValueError("incomplete comparison")
        if any(len(p) != 2 or any(len(t.split()) != 12 for t in p) for p in pairs):
            raise ValueError("unmatched additions")
        order = (0, 1, 2) if i % 2 else (1, 0, 2)
        delta = 0
        for arm in (0, 1):
            docs = [
                Doc(key, stories[idx]) for key, idx in zip("ABC", order, strict=True)
            ]
            for j, pair in enumerate(pairs):
                docs.append(Doc(f"D{j}", pair[arm], None if arm else "A", arm == 0))
            for key, idx in zip("ABC", order, strict=True):
                q = questions[idx]
                seed = f"blind-v1{i:02d}"
                view = observe(docs, q, key, rule, seed)
                if view != observe(docs[::-1], q, key, rule, seed):
                    raise ValueError("insertion order changed the result")
                hit = int(bool(view["recovered"]))
                delta += (1 - 2 * arm) * {"A": 0, "B": 1, "C": -1}[key] * hit
                top = view["top"]
                assert isinstance(top, list)
                rows.append(
                    {
                        "festival": i,
                        "arm": ("retell", "filler")[arm],
                        "target": key,
                        "originals_absent": sorted(set("ABC") - set(top)),
                        **view,
                    }
                )
        contrasts.append(delta)
    total = sum(contrasts)
    leave = [(total - c) / 23 for c in contrasts]
    return {
        "contrasts": contrasts,
        "mean": total / 24,
        "leave_one_out": [min(leave), max(leave)],
        "paired_views": rows,
    }


if __name__ == "__main__":
    print(
        json.dumps(
            {rule: compare(rule) for rule in (*RANKERS, "roots_first")}, sort_keys=True
        )
    )
