"""Top-four recovery with matched additions to an invented archive (#617)."""

from __future__ import annotations

import hashlib
import itertools
import re
from dataclasses import dataclass

from festival_cases import FESTIVALS, Festival

RANKERS = ("lexical_tf", "one_per_origin", "fixed_seeded_shuffle")
CORPUS_ADDITIONS = ("retellings_of_dominant", "unrelated_filler")
INSERTION_ORDERS = ("forward", "reversed")
TOP_K = 4
STYLES = ("diary", "recap", "summary", "chronicle", "report")


@dataclass(frozen=True)
class ArchiveDoc:
    doc_id: str
    text: str
    parent: str | None = None
    checked: bool = False


def tokens(text: str) -> set[str]:
    return set(re.findall(r"[a-z0-9]+", text.lower()))


def origin(doc: ArchiveDoc, roots: set[str]) -> str:
    # Only a checked, direct reference to a present original counts here.
    if doc.checked and doc.parent and doc.parent in roots:
        return doc.parent
    return doc.doc_id


def rank(
    docs: list[ArchiveDoc], query: str, ranker: str, seed: str
) -> list[ArchiveDoc]:
    terms = tokens(query)
    if len({d.doc_id for d in docs}) != len(docs):
        raise ValueError("duplicate record ID")
    if ranker == "fixed_seeded_shuffle":
        return sorted(
            docs,
            key=lambda d: hashlib.sha256(
                f"{seed}:{d.doc_id}:{query}".encode()
            ).digest(),
        )
    if ranker not in ("lexical_tf", "one_per_origin", "roots_first"):
        raise ValueError("unknown ranker")
    ordered = sorted(docs, key=lambda d: (-len(terms & tokens(d.text)), d.doc_id))
    if ranker == "lexical_tf":
        return ordered
    roots = {d.doc_id for d in docs if d.parent is None}
    seen: set[str] = set()
    out = []
    for doc in ordered:
        key = origin(doc, roots)
        if key in seen or (ranker == "roots_first" and key != doc.doc_id):
            continue
        seen.add(key)
        out.append(doc)
    return out


def collection(
    festival: Festival, swap: bool, retell: bool, overlap: int
) -> tuple[list[ArchiveDoc], dict[str, str]]:
    """Every added record has seven words and the same slot ID in both arms."""
    if overlap not in range(4):
        raise ValueError("expected zero through three context words")
    a, b = festival.first, festival.second
    qa, qb = festival.first_probe, festival.second_probe
    if swap:
        a, b, qa, qb = b, a, qb, qa
    scene = festival.scene.split()
    base = " ".join(scene[:2])
    docs = [
        ArchiveDoc("A", f"{base} {a}"),
        ArchiveDoc("B", f"{base} {b}"),
        ArchiveDoc("C", festival.unrelated),
    ]
    queries = {
        "A": f"{festival.scene} {qa}",
        "B": f"{festival.scene} {qb}",
        "C": festival.unrelated_probe,
    }
    setting = " ".join(scene[:overlap] + ["local", "festival", "archive"][overlap:])
    for slot, style in enumerate(STYLES):
        text = (
            f"{setting} {a} witness {style}"
            if retell
            else f"county budget monthly postal stamp office {style}"
        )
        docs.append(ArchiveDoc(f"D{slot}", text, "A" if retell else None, retell))
    return docs, queries


def observe(
    docs: list[ArchiveDoc], query: str, target: str, rule: str, seed: str
) -> dict[str, object]:
    ranked = rank(docs, query, rule, seed)
    ids = [d.doc_id for d in ranked]
    roots = {d.doc_id for d in docs if d.parent is None}
    top = ranked[:TOP_K]
    return {
        "query": query,
        "top": ids[:TOP_K],
        "rank": ids.index(target) + 1 if target in ids else None,
        "recovered": target in ids[:TOP_K],
        "origins": len({origin(d, roots) for d in top}),
        "zero_overlap": not any(tokens(query) & tokens(d.text) for d in top),
    }


def check_parents() -> dict[str, bool]:
    text = "observed in the courtyard"
    first, other = ArchiveDoc("A", text), ArchiveDoc("B", text)
    duplicate = ArchiveDoc("D", text, "A", True)
    missing = ArchiveDoc("E", text, "absent", True)
    disputed = ArchiveDoc("F", text, "B", False)
    survivors = [
        d.doc_id
        for d in rank(
            [first, other, duplicate, missing, disputed],
            text,
            "one_per_origin",
            "control",
        )
    ]
    return {
        "both_independent": "A" in survivors and "B" in survivors,
        "duplicate_grouped": "D" not in survivors,
        "missing_kept": "E" in survivors,
        "unchecked_kept": "F" in survivors,
    }


def run_288_retelling_study(
    overlap: int = 3, *, use_root: bool = False
) -> dict[str, object]:
    """Keep orders paired, never treat multiple renderings as new festivals."""
    runs: list[dict[str, object]] = []
    rules = (
        ("lexical_tf", "roots_first", "fixed_seeded_shuffle") if use_root else RANKERS
    )
    paired: dict[tuple[str, int, str], int] = {}
    for fid, festival in enumerate(FESTIVALS, 1):
        for addition, rule, order in itertools.product(
            CORPUS_ADDITIONS, rules, INSERTION_ORDERS
        ):
            retell = addition == CORPUS_ADDITIONS[0]
            docs, queries = collection(festival, fid % 2 == 0, retell, overlap)
            if order == "reversed":
                docs.reverse()
            results = {
                key: observe(docs, q, key, rule, str(fid)) for key, q in queries.items()
            }
            diff = int(bool(results["B"]["recovered"])) - int(
                bool(results["C"]["recovered"])
            )
            key = (rule, fid, order)
            paired[key] = paired.get(key, 0) + (diff if retell else -diff)
            runs.append(
                {
                    "festival": fid,
                    "addition": addition,
                    "ranker": rule,
                    "order": order,
                    "results": results,
                }
            )
    summary: dict[str, dict[str, object]] = {}
    for rule in rules:
        contrasts = [
            sum(paired[rule, fid, order] for order in INSERTION_ORDERS) / 2
            for fid in range(1, len(FESTIVALS) + 1)
        ]
        total = sum(contrasts)
        leave = [(total - c) / (len(contrasts) - 1) for c in contrasts]
        summary[rule] = {
            "festival_contrasts_count": len(contrasts),
            "contrasts": contrasts,
            "mean_selective_contrast": round(total / len(contrasts), 4),
            "leave_one_festival_out_range": [
                round(min(leave), 4),
                round(max(leave), 4),
            ],
        }
    controls = check_parents()
    return {
        "schema_version": 2,
        "issue": "#617",
        "overlap": overlap,
        "total_runs": len(runs),
        "total_queries": len(runs) * 3,
        "summary_by_ranker": summary,
        "parent_controls": controls,
        "independent_accounts_preserved_under_origin_dedup": controls[
            "both_independent"
        ],
        "runs": runs,
    }
