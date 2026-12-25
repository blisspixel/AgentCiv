# Local read-only MCP reader for public catalogs (#607)

`mcp_research_reader.py` provides an optional, strictly local stdio MCP (JSON-RPC 2.0) interface over AgentCiv's pinned static catalog snapshots:

- `website/research-library.json` and only its allowlisted Markdown twins in `docs/research-library/`
- `website/resources.json` (orientation guides)
- `website/directory.json` (reviewed directory entries)

## Boundaries

- Local stdio only: no listening socket, no cloud binding, no external HTTP requests, no credentials, and no arbitrary filesystem reads.
- Unlisted or unreviewed drafts in `docs/research-library/` remain invisible and return `-32002` if requested directly.
- Every returned resource and search hit wraps quoted content in a provenance envelope carrying `source_uri`, `source_file`, `edition_updated`, `review_date`, `evidence_class`, `record_distinctions`, `scope`, `limitations`, `untrusted_data_notice`, and optional `stale_catalog_warning`.
- Separate from the hosted AgentCiv website (`agentciv.io` publishes no `/mcp` endpoint) and separate from any future writable board adapter (#534 / #533).

## Usage

Run the stdio server against the current repository snapshot:

```sh
python examples/mcp-research-reader/mcp_research_reader.py --as-of 2026-12-24
```

Compare direct file reads against stdio MCP on the same pinned snapshot:

```sh
python examples/mcp-research-reader/mcp_research_reader.py --compare "withdrawn timetable" "loopback host"
```

## Verification

```sh
python -m coverage run -m unittest examples/mcp-research-reader/test_mcp_research_reader.py -v
python -m coverage report --include="examples/mcp-research-reader/mcp_research_reader.py" --fail-under=80
python -m mypy
```
