"""Pure-stdlib offline verifier and navigator for AgentCiv's cross-catalog research graph (#694)."""
from __future__ import annotations

import argparse
import hashlib
import json
import re
from dataclasses import dataclass
from pathlib import Path
from typing import Any

DEFAULT_ALLOWLIST = Path(__file__).resolve().parents[2] / "website" / "research-library.json"
REQUIRED_TOP_KEYS = (
    "schema_version",
    "updated",
    "purpose",
    "id_policy",
    "counts",
    "lenses",
    "nodes",
    "edges",
    "backlinks",
    "verified_aliases",
    "ambiguous_aliases",
)
PUBLIC_NODE_STATUSES: dict[str, tuple[str, ...]] = {
    "study": ("reviewed",),
    "lens": ("reviewed",),
    "question": ("reviewed", "published"),
    "dossier": ("published",),
    "source": ("checked", "cited"),
    # A public artifact pointer can describe a repository-only draft.
    "artifact": ("draft", "reviewed", "published"),
}
VALID_NODE_KINDS = frozenset(PUBLIC_NODE_STATUSES)
VALID_ARTIFACT_KINDS = frozenset({"runnable_code", "documentation_or_record"})


class GraphVerificationError(Exception):
    """Raised when a built research-graph.json violates structural or provenance invariants."""


@dataclass(frozen=True)
class ResolutionOutcome:
    kind: str  # "exact", "ambiguous", "not_found"
    canonical_id: str | None
    payload: dict[str, Any] | None


def load_graph(path: Path) -> dict[str, Any]:
    """Load a graph or its public library without duplicate JSON keys."""
    def unique_pairs(items: list[tuple[str, Any]]) -> dict[str, Any]:
        out: dict[str, Any] = {}
        for k, v in items:
            if k in out:
                raise GraphVerificationError(f"duplicate JSON member `{k}`")
            out[k] = v
        return out

    raw = path.read_text(encoding="utf-8")
    parsed: object = json.loads(raw, object_pairs_hook=unique_pairs)
    if not isinstance(parsed, dict):
        raise GraphVerificationError("catalog root must be a JSON object")
    return parsed


def _check_dossiers(nodes: dict[str, dict[str, Any]], allowlist_path: Path) -> None:
    """Compare the public dossier projection with a separately trusted library."""
    library = load_graph(allowlist_path)
    entries = library.get("entries")
    if (
        type(library.get("schema_version")) is not int
        or library["schema_version"] != 1
        or not isinstance(entries, list)
    ):
        raise GraphVerificationError("expected a version 1 research library")
    approved: dict[str, dict[str, Any]] = {}
    for entry in entries:
        if not isinstance(entry, dict):
            raise GraphVerificationError("invalid dossier allowlist entry")
        slug = entry.get("slug")
        if (
            not isinstance(slug, str)
            or len(slug) > 96
            or not re.fullmatch(r"[a-z0-9]+(?:-[a-z0-9]+)*", slug)
        ):
            raise GraphVerificationError("invalid dossier allowlist slug")
        if any(
            not isinstance(entry.get(k), str) or not entry[k].strip()
            for k in ("title", "summary", "evidence_state")
        ):
            raise GraphVerificationError("missing reviewed dossier metadata")
        nid = f"dossier:{slug}"
        if nid in approved:
            raise GraphVerificationError("duplicate dossier allowlist slug")
        approved[nid] = entry

    for nid, node in nodes.items():
        if node["node_kind"] != "dossier" and not nid.lower().startswith("dossier:"):
            continue
        if nid not in approved:
            raise GraphVerificationError("dossier not present on allowlist")
        reviewed = approved[nid]
        # Match the dossier projection in agentciv-directory/src/graph.rs.
        lenses = node.get("lenses")
        if not isinstance(lenses, list) or any(
            not isinstance(lens, str) or nodes.get(lens, {}).get("node_kind") != "lens"
            for lens in lenses
        ):
            raise GraphVerificationError("unknown dossier lens")
        expected = {
            "id": nid,
            "node_kind": "dossier",
            "url": "/research/" + reviewed["slug"],
            "editorial_status": "published",
            "publication_scope": "public_site",
            "title": reviewed["title"],
            "summary": reviewed["summary"],
            "evidence_state": reviewed["evidence_state"],
            "lenses": lenses,
        }
        if node != expected:
            raise GraphVerificationError("dossier differs from reviewed public fields")


def _check_public_node(node: dict[str, Any]) -> None:
    """Reject withheld metadata before including its ID in diagnostics or denominators."""
    kind = node.get("node_kind")
    scope = node.get("publication_scope")
    scopes = ("repository_only", "external_public", "public_site") if kind == "artifact" else ("public_site",)
    if (not isinstance(kind, str) or scope not in scopes
            or node.get("editorial_status") not in PUBLIC_NODE_STATUSES.get(kind, ())):
        raise GraphVerificationError("node outside public graph scope or review status")


def verify_graph(graph: dict[str, Any], allowlist_path: Path = DEFAULT_ALLOWLIST) -> dict[str, Any]:
    """Verify schema shape, no draft-agent leakage, symmetric backlinks, and artifact classification."""
    for key in REQUIRED_TOP_KEYS:
        if key not in graph:
            raise GraphVerificationError(f"missing required top-level key `{key}`")
    if type(graph.get("schema_version")) is not int or graph["schema_version"] != 1:
        raise GraphVerificationError("schema_version must equal 1")

    nodes_list = graph["nodes"]
    edges_list = graph["edges"]
    backlinks_map = graph["backlinks"]
    lenses_list = graph["lenses"]
    if (
        not isinstance(nodes_list, list)
        or not isinstance(edges_list, list)
        or not isinstance(backlinks_map, dict)
        or not isinstance(lenses_list, list)
    ):
        raise GraphVerificationError("nodes, edges, lenses must be lists and backlinks a dict")

    nodes_by_id: dict[str, dict[str, Any]] = {}
    seen_source_urls: set[str] = set()
    for node in nodes_list:
        if not isinstance(node, dict):
            raise GraphVerificationError("every node must be an object")
        _check_public_node(node)
        nid = node.get("id")
        kind = node.get("node_kind")
        if not isinstance(nid, str) or not nid:
            raise GraphVerificationError("node missing string id")
        if nid in nodes_by_id:
            raise GraphVerificationError(f"duplicate node id `{nid}`")
        if kind == "artifact":
            akind = node.get("artifact_kind")
            if not isinstance(akind, str) or akind not in VALID_ARTIFACT_KINDS:
                raise GraphVerificationError(f"{nid}: artifact missing valid artifact_kind `{akind}`")
        if kind == "source":
            url = node.get("url")
            if isinstance(url, str):
                if url in seen_source_urls:
                    raise GraphVerificationError(f"duplicate source URL in graph: {url}")
                seen_source_urls.add(url)
        nodes_by_id[nid] = node

    counts = graph["counts"]
    study_count = sum(node["node_kind"] == "study" for node in nodes_by_id.values())
    if (not isinstance(counts, dict) or type(counts.get("studies")) is not int
            or counts["studies"] != study_count):
        raise GraphVerificationError("study count does not match graph nodes")
    _check_dossiers(nodes_by_id, allowlist_path)

    expected_backlinks: dict[str, set[tuple[str, str, str, str]]] = {nid: set() for nid in nodes_by_id}
    for edge in edges_list:
        if not isinstance(edge, dict):
            raise GraphVerificationError("every edge must be an object")
        src = edge.get("from")
        dst = edge.get("to")
        rel = edge.get("relation")
        cat = edge.get("provenance_catalog")
        note = edge.get("note")
        if (
            not isinstance(src, str)
            or not isinstance(dst, str)
            or not isinstance(rel, str)
            or not isinstance(cat, str)
            or not isinstance(note, str)
        ):
            raise GraphVerificationError("edge missing required string fields")
        if src not in nodes_by_id or dst not in nodes_by_id:
            raise GraphVerificationError(f"dangling edge `{src}` -> `{dst}`")
        expected_backlinks[dst].add((src, rel, cat, note))

    for target_id, blist in backlinks_map.items():
        if target_id not in nodes_by_id or not isinstance(blist, list):
            raise GraphVerificationError(f"invalid backlinks entry for `{target_id}`")
        actual_set = {
            (str(b.get("from")), str(b.get("relation")), str(b.get("provenance_catalog")), str(b.get("note")))
            for b in blist
            if isinstance(b, dict)
        }
        if actual_set != expected_backlinks[target_id]:
            raise GraphVerificationError(f"asymmetric backlinks for `{target_id}`")
    if set(backlinks_map.keys()) != set(nodes_by_id.keys()):
        raise GraphVerificationError("backlinks map keys must match node IDs")

    return {
        "ok": True,
        "counts": graph["counts"],
        "nodes": len(nodes_by_id),
        "edges": len(edges_list),
        "lenses": len(lenses_list),
    }


def resolve_node_reference(graph: dict[str, Any], query: str) -> ResolutionOutcome:
    """Resolve canonical ID or verified alias; refuse colliding bare aliases without guessing."""
    needle = query.strip().lower()
    if not needle:
        return ResolutionOutcome("not_found", None, None)

    for amb in graph.get("ambiguous_aliases", []):
        if isinstance(amb, dict) and str(amb.get("alias", "")).lower() == needle:
            return ResolutionOutcome("ambiguous", None, amb)

    for node in graph.get("nodes", []):
        if isinstance(node, dict) and str(node.get("id", "")).lower() == needle:
            canon = str(node["id"])
            return ResolutionOutcome("exact", canon, node)

    nodes_by_id = {
        str(n["id"]): n for n in graph.get("nodes", []) if isinstance(n, dict) and isinstance(n.get("id"), str)
    }
    for alias in graph.get("verified_aliases", []):
        if isinstance(alias, dict) and str(alias.get("alias", "")).lower() == needle:
            canon = str(alias["canonical_id"])
            return ResolutionOutcome("exact", canon, nodes_by_id.get(canon))

    return ResolutionOutcome("not_found", None, None)


def collect_node_view(graph: dict[str, Any], canonical_id: str) -> dict[str, Any]:
    """Return full node detail, outgoing links, and symmetric incoming backlinks."""
    nodes = {str(n["id"]): n for n in graph.get("nodes", []) if isinstance(n, dict) and "id" in n}
    node = nodes[canonical_id]
    outgoing = [
        e for e in graph.get("edges", []) if isinstance(e, dict) and e.get("from") == canonical_id
    ]
    incoming = list(graph.get("backlinks", {}).get(canonical_id, []))
    return {
        "node": node,
        "outgoing": outgoing,
        "backlinks": incoming,
    }


def collect_citation(graph: dict[str, Any], canonical_id: str) -> dict[str, Any]:
    """Build formal pinned citation and provenance summary for a resolved node."""
    view = collect_node_view(graph, canonical_id)
    node = view["node"]
    edition = node.get("edition")
    pinned = f"{canonical_id}@{edition}" if isinstance(edition, str) and edition else canonical_id
    return {
        "canonical_id": canonical_id,
        "pinned_citation": pinned,
        "node_kind": node.get("node_kind"),
        "title": node.get("title"),
        "url": node.get("url"),
        "editorial_status": node.get("editorial_status"),
        "publication_scope": node.get("publication_scope"),
        "reused_by_count": node.get("reused_by_count"),
        "derives_from_roots": node.get("derives_from_roots"),
        "independence_note": node.get("independence_note"),
        "backlink_count": len(view["backlinks"]),
    }


def collect_gaps(graph: dict[str, Any]) -> dict[str, Any]:
    """List unindexed question source notes, unauthorized proposals, and derived source collapses."""
    unindexed = [
        e for e in graph.get("edges", [])
        if isinstance(e, dict) and e.get("relation") == "cites_unindexed_source"
    ]
    unauthorized_studies = [
        n for n in graph.get("nodes", [])
        if isinstance(n, dict)
        and n.get("node_kind") == "study"
        and n.get("authorization_state") == "unauthorized_proposal"
    ]
    derived_sources = [
        n for n in graph.get("nodes", [])
        if isinstance(n, dict)
        and n.get("node_kind") == "source"
        and n.get("derives_from_roots")
    ]
    return {
        "unindexed_source_citations": unindexed,
        "unauthorized_study_proposals": unauthorized_studies,
        "derived_source_collapses": derived_sources,
    }


def _check_studies(nodes: dict[str, dict[str, Any]], catalog: dict[str, Any]) -> None:
    entries = catalog.get("studies")
    if type(catalog.get("schema_version")) is not int or catalog["schema_version"] != 1 or not isinstance(entries, list):
        raise GraphVerificationError("expected version 1 research-studies.json")
    remaining = {key for key, node in nodes.items() if node["node_kind"] == "study"}
    fields = (
        ("title", "title"),
        ("execution_state", "execution_state"),
        ("execution_state", "evidence_state"),
        ("authorization_state", "authorization_state"),
        ("observed_or_expected_outcome", "summary"),
        ("case_count_note", "independence_note"),
    )
    for entry in entries:
        key = entry.get("id") if isinstance(entry, dict) else None
        if not isinstance(key, str) or key not in remaining:
            raise GraphVerificationError("duplicate or unmatched study")
        remaining.remove(key)
        if type(entry.get("uses_model_inference")) is not bool or type(entry.get("disclosure_required")) is not bool:
            raise GraphVerificationError(f"{key}: missing inference or disclosure flag")
        if entry["uses_model_inference"] and not entry["disclosure_required"]:
            raise GraphVerificationError(f"{key}: inference requires disclosure")
        for field, projected in fields:
            value = entry.get(field)
            if not isinstance(value, str) or not value.strip() or value != nodes[key].get(projected):
                raise GraphVerificationError(f"{key}: study catalog and graph disagree on {field}")
    if remaining:
        raise GraphVerificationError("study catalog omits a graph study")


def collect_landscape(
    graph: dict[str, Any], sources: dict[str, Any], studies: dict[str, Any] | None = None,
) -> dict[str, Any]:
    """Describe a verified graph and its source register without pooling studies."""
    entries = sources.get("sources")
    if type(sources.get("schema_version")) is not int or sources["schema_version"] != 1 or not isinstance(entries, list):
        raise GraphVerificationError("expected version 1 research-sources.json")
    # Only the checked-in historical projection predates the publication fields.
    historical = ("schema_version" not in graph and "graph_file_sha256" in graph
                  and graph == load_graph(Path(__file__).with_name("study-counts-0553558.json")))
    if not historical:
        for node in graph["nodes"]:
            if not isinstance(node, dict):
                raise GraphVerificationError("every node must be an object")
            _check_public_node(node)
    nodes = {node["id"]: node for node in graph["nodes"]}
    if studies is not None:
        _check_studies(nodes, studies)
    source_ids = {key for key, node in nodes.items() if node["node_kind"] == "source"}
    groups: dict[str, dict[str, list[str]]] = {}
    arxiv: dict[str, dict[str, list[str]]] = {}
    seen: set[str] = set()

    def add(field: str, value: object, key: str) -> None:
        if not isinstance(value, str) or not value.strip():
            raise GraphVerificationError(f"{key}: missing {field}")
        groups.setdefault(field, {}).setdefault(value, []).append(key)

    for key, node in sorted(nodes.items()):
        kind = node["node_kind"]
        add("node_kind", kind, key)
        if kind == "study":
            if node.get("execution_state") not in ("proposed", "offline_step_built", "observed_local_pilot"):
                raise GraphVerificationError(f"{key}: unknown study execution state")
            if node.get("authorization_state") not in (
                "offline_no_participants", "unauthorized_proposal", "owner_authorized_completed",
            ):
                raise GraphVerificationError(f"{key}: unknown study authorization state")
            if node["execution_state"] == "observed_local_pilot" and node["authorization_state"] == "unauthorized_proposal":
                raise GraphVerificationError(f"{key}: unauthorized proposal cannot be an observed pilot")
            if "evidence_state" in node and node["evidence_state"] != node["execution_state"]:
                raise GraphVerificationError(f"{key}: inconsistent study evidence state")
            add("execution_state", node.get("execution_state"), key)
            add("authorization_state", node.get("authorization_state"), key)
        if kind == "artifact":
            add("artifact_kind", node.get("artifact_kind"), key)
        if kind == "question":
            if node.get("editorial_status") not in ("reviewed", "published"):
                raise GraphVerificationError(f"{key}: question outside public review scope")
            add("question_edition", node.get("edition"), key)
        if kind in ("study", "question", "source", "dossier"):
            lenses = node.get("lenses")
            if not isinstance(lenses, list) or not all(isinstance(lens, str) for lens in lenses):
                raise GraphVerificationError(f"{key}: invalid lenses")
            for lens in sorted(set(lenses)):
                if nodes.get(lens, {}).get("node_kind") != "lens":
                    raise GraphVerificationError(f"{key}: unresolved lens")
                add("lens_membership", lens, key)

    for source in entries:
        if not isinstance(source, dict):
            raise GraphVerificationError("invalid source note")
        key = source.get("id")
        if not isinstance(key, str) or key not in source_ids or key in seen:
            raise GraphVerificationError("duplicate or unmatched source note")
        seen.add(key)
        node = nodes[key]
        state = source.get("review_state")
        depth = source.get("read_depth")
        if (state not in ("cited", "checked") or state != node.get("editorial_status")
                or source.get("title") != node.get("title")
                or node.get("evidence_state") != f"{depth} ({source.get('link_retraction_state')})"):
            raise GraphVerificationError(f"{key}: source register and graph disagree")
        add("source_review", state, key)
        add("read_depth", depth, key)
        add("source_type", source.get("source_type"), key)
        identifier = source.get("identifier")
        add("identifier", identifier, key)
        # Normalize only the modern arXiv IDs we recognize. Preserve all other labels.
        match = re.fullmatch(r"arXiv:([0-9]{4}\.[0-9]{4,5})(v[1-9][0-9]*)?", str(identifier))
        if match:
            family, version = match.groups()
            arxiv.setdefault(family, {}).setdefault(version or "unspecified", []).append(key)
        else:
            add("unresolved_work_identifiers", identifier, key)

    if seen != source_ids:
        raise GraphVerificationError("source register omits a graph source")

    def fingerprint(doc: dict[str, Any]) -> str:
        data = json.dumps(doc, sort_keys=True, separators=(",", ":"), ensure_ascii=True, allow_nan=False)
        return hashlib.sha256(data.encode("ascii")).hexdigest()

    return {
        "schema_version": 1,
        "graph_updated": graph["updated"],
        "graph_json_sha256": fingerprint(graph),
        "sources_json_sha256": fingerprint(sources),
        "studies_json_sha256": fingerprint(studies) if studies is not None else None,
        "study_catalog_checked": studies is not None,
        "scope": "One public graph. Lens memberships overlap. Group members are record IDs.",
        "limits": (
            "An identifier family can span editions. Distinct families can share data. "
            "Independent reviews, replications and approval to run new studies cannot be inferred."
        ),
        "groups": {
            field: {label: {"count": len(ids), "ids": sorted(ids)} for label, ids in sorted(rows.items())}
            for field, rows in sorted(groups.items())
        },
        "arxiv_families": {
            family: {version: sorted(ids) for version, ids in sorted(versions.items())}
            for family, versions in sorted(arxiv.items())
        },
    }


def _emit(payload: object, as_json: bool) -> None:
    if as_json:
        print(json.dumps(payload, indent=2))
        return
    if isinstance(payload, dict):
        print(json.dumps(payload, indent=2))
    else:
        print(str(payload))


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Verify and navigate research-graph.json offline."
    )
    sub = parser.add_subparsers(dest="command", required=True)

    p_verify = sub.add_parser(
        "verify", help="Verify invariants of a built research-graph.json"
    )

    p_lenses = sub.add_parser("lenses", help="List disciplinary lenses and node counts")

    p_node = sub.add_parser("node", help="Inspect one node and its bidirectional links")
    p_node.add_argument("query")

    p_cite = sub.add_parser(
        "citation", help="Show pinned citation and provenance summary"
    )
    p_cite.add_argument("query")

    p_gaps = sub.add_parser("gaps", help="Show unindexed source links, open proposals, and derived collapses")

    p_landscape = sub.add_parser("landscape", help="Count records by status and source family")
    p_landscape.add_argument("--studies", type=Path, help="Compare with the matching public research-studies.json")
    p_landscape.add_argument("--sources", type=Path, required=True, help="Matching research-sources.json")

    for command in (p_verify, p_lenses, p_node, p_cite, p_gaps, p_landscape):
        command.add_argument("--graph", type=Path, required=True)
        command.add_argument("--allowlist", type=Path, default=DEFAULT_ALLOWLIST,
                             help="Trusted research-library.json for this edition (default: checkout)")
        command.add_argument("--json", action="store_true")

    args = parser.parse_args(argv)
    try:
        graph = load_graph(args.graph)
        summary = verify_graph(graph, args.allowlist)
        if args.command == "landscape":
            studies = load_graph(args.studies) if args.studies is not None else None
            _emit(collect_landscape(graph, load_graph(args.sources), studies), args.json)
            return 0
    except (OSError, UnicodeError, json.JSONDecodeError, GraphVerificationError) as err:
        _emit({"error": str(err)}, getattr(args, "json", False))
        return 1

    if args.command == "verify":
        _emit(summary, args.json)
        return 0
    if args.command == "lenses":
        _emit({"lenses": graph["lenses"]}, args.json)
        return 0
    if args.command == "gaps":
        _emit(collect_gaps(graph), args.json)
        return 0

    outcome = resolve_node_reference(graph, args.query)
    if outcome.kind == "ambiguous":
        _emit({"error": "clarification_required", "ambiguous": outcome.payload}, args.json)
        return 2
    if outcome.kind != "exact" or outcome.canonical_id is None:
        _emit({"error": "not_found", "query": args.query}, args.json)
        return 1
    if args.command == "node":
        _emit(collect_node_view(graph, outcome.canonical_id), args.json)
        return 0
    _emit(collect_citation(graph, outcome.canonical_id), args.json)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
