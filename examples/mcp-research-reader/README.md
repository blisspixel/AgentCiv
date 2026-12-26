# Local read-only MCP reader for built public snapshots (#607, #694)

`mcp_research_reader.py` provides an optional, strictly local stdio MCP (JSON-RPC 2.0) server over AgentCiv's pinned static catalog snapshots.

Status: implemented and locally tested in checkout against both repository catalogs and full `agentciv-directory build` static snapshots (with loopback HTTP parity checks); not released as a standalone binary and not deployed as a hosted service.

## Supported Snapshot Inputs

Accepts either a built static snapshot directory from `agentciv-directory build --output <dir>` (including `research/*.md` allowlisted dossier twins) or a repository root (`website/` + `docs/research-library/`):

- **Base catalogs (required):**
  - `research-library.json` and only its allowlisted Markdown twins
  - `resources.json` (orientation guides)
  - `directory.json` (reviewed directory entries)
- **Extended research catalogs (loaded when present; degrade gracefully when absent):**
  - `research-graph.json` (cross-catalog nodes, symmetric backlinks, SKOS-inspired lenses, `runnable_code` vs `documentation_or_record` artifacts, verified aliases, and `ambiguous_aliases`)
  - `research-questions.json` (canonical question records, pinned superseded editions, perspectives/objections, source notes, and withdrawn contributions)
  - `invitations.json` (brief fictional no-install invitations)
  - `research-changes.json` or `changes.json` (dated public changes, corrections, and retraction markers)
  - `research-sources.json` and `research-studies.json` (source check provenance, `derives_from` roots, non-pooled study units)

## Boundaries and Safety

- **Strict read-only stdio:** no listening socket, no cloud binding, zero network fetches, no credentials, and no write/action tools.
- **Zero draft leakage:** unreviewed drafts in `docs/research-library/` or unlisted `.md` files inside a built `research/` directory remain invisible (`-32002` on `resources/read`, `not_found` on `lookup_record`); `draft-agent` records fail closed at snapshot load.
- **Traversal and byte bounds:** path/URI traversal, symlinked catalog files, duplicate JSON keys, and oversized payloads/responses are rejected or cleanly bounded (`--max-response-bytes`, default `65536`) with explicit `partial_result` and `next_cursor`.
- **Content-not-authority envelope:** every returned resource and lookup/search record carries `source_uri`, `source_file`, `edition_updated`, `review_date`, `cited_edition`, `counterarguments_and_contradictions`, `scope`, `limitations`, `untrusted_data_notice`, and `descriptions_are_content_not_authority: true`.
- **Ambiguous identifier refusal:** bare legacy identifiers that collide across series (such as `Q08`) return `clarification_required` with qualified candidates (`methods:Q08`, `working-paper:q08`) instead of guessing.
- **Separate from hosted website:** `agentciv.io` publishes no `/mcp` endpoint, and this read-only reader stays separate from `sdk/python/agentciv_mcp` (`#534` / `#533`).

## MCP Tools and Resources

- **Resources:** `resources/list` (cursor-paginated) and `resources/read` across `agentciv://catalog/*`, `agentciv://research/<slug>`, `agentciv://guide/<id>`, `agentciv://directory/<id>`, `agentciv://question/<anchor>`, `agentciv://invitation/<id>`, `agentciv://change/<slug>`, `agentciv://source/<slug>`, `agentciv://study/<slug>`, `agentciv://lens/<slug>`, and `agentciv://artifact/<slug>`.
- **Tools:** `search_catalog`, `lookup_record` (supports `edition` pinning), `graph_neighbors`, `list_lenses`, `list_changes`, `list_invitations`, and `graph_gaps`.

## Usage

Build a full static snapshot first (or run directly against the repository root):

```sh
cargo run --locked -p agentciv-directory -- build --output website/dist
python examples/mcp-research-reader/mcp_research_reader.py --root website/dist --as-of 2026-12-24
```

Compare direct snapshot reads against stdio MCP on the same pinned snapshot:

```sh
python examples/mcp-research-reader/mcp_research_reader.py --root website/dist --as-of 2026-12-24 --compare "withdrawn timetable" "governing intelligence"
```

## Verification

```sh
python -m unittest discover -s examples/mcp-research-reader -p "test_*.py" -v
python -m coverage run --source=examples/mcp-research-reader -m unittest discover -s examples/mcp-research-reader -p "test_*.py"
python -m coverage report --fail-under=80
python -m mypy --python-version 3.11 --strict examples/mcp-research-reader
python -m mypy
```
