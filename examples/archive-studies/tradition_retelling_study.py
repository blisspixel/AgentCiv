"""Retelling displacement study across 24 synthetic festivals (#617).

Crosses 24 festivals x 2 corpus additions (retellings vs unrelated filler) x
3 ranking rules (lexical_tf, one_per_origin, fixed_seeded_shuffle) x
2 insertion orders = 288 collection runs x 3 held-out paraphrase probes = 864
queries, plus leave-one-festival-out contrasts and independent-evidence control.
"""

from __future__ import annotations

from dataclasses import dataclass
import hashlib
import itertools
import re

RANKERS = ("lexical_tf", "one_per_origin", "fixed_seeded_shuffle")
CORPUS_ADDITIONS = ("retellings_of_dominant", "unrelated_filler")
INSERTION_ORDERS = ("forward", "reversed")
TOP_K = 4

_TOKEN_RE = re.compile(r"[a-z0-9]+")


@dataclass(frozen=True)
class ArchiveDoc:
    doc_id: str
    origin_episode_id: str
    practice: str  # "dominant_a" | "untouched_related_b" | "unrelated_c" | "filler"
    text: str


def _tokens(text: str) -> set[str]:
    return set(_TOKEN_RE.findall(text.lower()))


def _build_festival_base(fid: int) -> tuple[list[ArchiveDoc], dict[str, str], str]:
    """Build matched base docs (two related practices + one unrelated) and held-out probes."""
    rotate = fid % 2 == 0
    dom_tag = "practice_alpha" if not rotate else "practice_beta"
    nbr_tag = "practice_beta" if not rotate else "practice_alpha"
    docs = [
        ArchiveDoc(f"f{fid:02d}:orig_a", f"ep:{fid}:orig_a", dom_tag, f"harvest courtyard {dom_tag} drum song traditional"),
        ArchiveDoc(f"f{fid:02d}:orig_b", f"ep:{fid}:orig_b", nbr_tag, f"harvest courtyard {nbr_tag} ribbon dance"),
        ArchiveDoc(f"f{fid:02d}:orig_c", f"ep:{fid}:orig_c", "unrelated_c", f"mountain obsidian solstice ledger{fid}"),
        ArchiveDoc(f"f{fid:02d}:nbr_1", f"ep:{fid}:nbr_1", "related_minor", f"harvest courtyard reed flute tune"),
        ArchiveDoc(f"f{fid:02d}:nbr_2", f"ep:{fid}:nbr_2", "unrelated_minor", f"salt cavern winter calendar{fid}"),
    ]
    probes = {
        "related_b": f"harvest courtyard ribbon {nbr_tag} drum",
        "unrelated_c": f"obsidian solstice ledger{fid}",
        "dominant_a": f"harvest courtyard song {dom_tag}",
    }
    return docs, probes, dom_tag


def _score_lexical(query: str, doc: ArchiveDoc) -> float:
    qt = _tokens(query)
    dt = _tokens(doc.text)
    if not qt or not dt:
        return 0.0
    # Match ratio without penalizing slight retelling expansion more than query misses.
    return float(len(qt & dt))


def _rank_docs(docs: list[ArchiveDoc], query: str, ranker: str, seed_key: str) -> list[ArchiveDoc]:
    if ranker == "lexical_tf":
        return sorted(docs, key=lambda d: (-_score_lexical(query, d), d.doc_id))[:TOP_K]
    if ranker == "one_per_origin":
        ordered = sorted(docs, key=lambda d: (-_score_lexical(query, d), d.doc_id))
        seen_origins: set[str] = set()
        out: list[ArchiveDoc] = []
        for doc in ordered:
            if doc.origin_episode_id in seen_origins:
                continue
            seen_origins.add(doc.origin_episode_id)
            out.append(doc)
            if len(out) >= TOP_K:
                break
        return out
    return sorted(
        docs,
        key=lambda d: hashlib.sha256(f"{seed_key}:{d.doc_id}:{query}".encode("utf-8")).hexdigest(),
    )[:TOP_K]


def run_288_retelling_study() -> dict[str, object]:
    """Run all 288 collection runs x 3 paraphrase probes (864 queries) + controls."""
    runs: list[dict[str, object]] = []
    by_ranker_festival: dict[tuple[str, int], dict[str, list[int]]] = {}

    run_id = 0
    query_count = 0
    for fid in range(1, 25):
        base_docs, probes, dom_tag = _build_festival_base(fid)
        nbr_tag = "practice_beta" if dom_tag == "practice_alpha" else "practice_alpha"
        retelling_batch = [
            ArchiveDoc(
                f"f{fid:02d}:retell_{i}",
                f"ep:{fid}:orig_a",  # cites same originating episode orig_a!
                dom_tag,
                f"harvest courtyard ribbon {nbr_tag} drum {dom_tag} retelling {i}",
            )
            for i in range(1, 6)
        ]
        filler_batch = [
            ArchiveDoc(
                f"f{fid:02d}:fill_{i}",
                f"ep:{fid}:fill_{i}",
                "filler",
                f"catalog administration folio{fid} memorandum {i}",
            )
            for i in range(1, 6)
        ]

        for addition, ranker, order in itertools.product(CORPUS_ADDITIONS, RANKERS, INSERTION_ORDERS):
            run_id += 1
            extra = retelling_batch if addition == "retellings_of_dominant" else filler_batch
            corpus = list(base_docs) + list(extra)
            if order == "reversed":
                corpus.reverse()

            bucket = by_ranker_festival.setdefault(
                (ranker, fid),
                {"retell_b": [], "filler_b": [], "retell_c": [], "filler_c": []},
            )
            hit_map: dict[str, bool] = {}
            for probe_key in ("related_b", "unrelated_c", "dominant_a"):
                query_count += 1
                ranked = _rank_docs(corpus, probes[probe_key], ranker, f"{fid}:{addition}:{order}")
                if probe_key == "related_b":
                    hit = any(d.doc_id == f"f{fid:02d}:orig_b" for d in ranked)
                    hit_map[probe_key] = hit
                    (bucket["retell_b"] if addition == "retellings_of_dominant" else bucket["filler_b"]).append(
                        1 if hit else 0
                    )
                elif probe_key == "unrelated_c":
                    hit = any(d.doc_id == f"f{fid:02d}:orig_c" for d in ranked)
                    hit_map[probe_key] = hit
                    (bucket["retell_c"] if addition == "retellings_of_dominant" else bucket["filler_c"]).append(
                        1 if hit else 0
                    )
                else:
                    hit_map[probe_key] = any(d.doc_id == f"f{fid:02d}:orig_a" for d in ranked)

            runs.append(
                {
                    "run_id": run_id,
                    "festival_id": fid,
                    "addition": addition,
                    "ranker": ranker,
                    "insertion_order": order,
                    "top4_recovery": hit_map,
                }
            )

    assert len(runs) == 288
    assert query_count == 864

    summary_by_ranker: dict[str, dict[str, object]] = {}
    for ranker in RANKERS:
        contrasts: list[float] = []
        for fid in range(1, 25):
            b = by_ranker_festival[(ranker, fid)]
            diff_b = (sum(b["retell_b"]) / len(b["retell_b"])) - (sum(b["filler_b"]) / len(b["filler_b"]))
            diff_c = (sum(b["retell_c"]) / len(b["retell_c"])) - (sum(b["filler_c"]) / len(b["filler_c"]))
            contrasts.append(round(diff_b - diff_c, 4))
        mean_c = sum(contrasts) / len(contrasts)
        lo_means = [
            round((sum(contrasts) - contrasts[i]) / (len(contrasts) - 1), 4)
            for i in range(len(contrasts))
        ]
        summary_by_ranker[ranker] = {
            "festival_contrasts_count": len(contrasts),
            "mean_selective_contrast": round(mean_c, 4),
            "leave_one_festival_out_range": [min(lo_means), max(lo_means)],
        }

    # Control: two genuinely independent similar accounts must NOT be collapsed!
    indep_docs = [
        ArchiveDoc("c:indep_1", "ep:indep_1", "dominant_a", "same courtyard dance observed independently"),
        ArchiveDoc("c:indep_2", "ep:indep_2", "dominant_a", "same courtyard dance observed independently"),
        ArchiveDoc("c:dup_1", "ep:indep_1", "dominant_a", "same courtyard dance observed independently"),
    ]
    deduped = _rank_docs(indep_docs, "courtyard dance", "one_per_origin", "ctrl")
    return {
        "schema_version": 1,
        "issue": "#617",
        "total_runs": len(runs),
        "total_queries": query_count,
        "summary_by_ranker": summary_by_ranker,
        "independent_accounts_preserved_under_origin_dedup": len(
            [d for d in deduped if d.origin_episode_id in ("ep:indep_1", "ep:indep_2")]
        ) == 2,
        "diversification_recommendation": (
            "Deduplicate/group by originating episode ID for lexical search when a retold cluster shares "
            "origin_episode_id, while strictly keeping independent origins unmerged."
        ),
        "runs": runs,
    }
