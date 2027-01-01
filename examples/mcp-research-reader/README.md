# Local read-only MCP reader for built public snapshots (#607, #694)

`mcp_research_reader.py` provides an optional, strictly local stdio MCP (JSON-RPC 2.0) server over AgentCiv's pinned static catalog snapshots.

Status: implemented and locally tested in checkout against both repository catalogs and full `agentciv-directory build` static snapshots (with loopback HTTP parity checks); not released as a standalone binary and not deployed as a hosted service.

## Running a standalone copy

In the checkout, the script infers the repository root from its location under `examples/mcp-research-reader/`. When copying just the script elsewhere, supply `--root` with the directory of a previously checked public snapshot. Use absolute paths in a client configuration because its working directory may vary. For example, a local client can start the following command with standard input and output connected to the client.

```sh
python3 -IB /kit/mcp_research_reader.py --root /snapshot
```

The script does not download a snapshot. A directory name alone cannot establish its origin or publication status. Keep private material out of the snapshot directory.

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

### Compatibility and earlier editions

Every loaded catalog needs the integer `schema_version` 1. A missing optional file reduces coverage. A present file with a missing or unsupported version stops both stdio and `--compare` before output, with exit code 2 and the catalog filename on standard error. Use a compatible reader or rebuild the matching public snapshot. Never relabel a file to bypass the check. Additional top-level metadata can be ignored. This check does not replace the directory builder's schema or publication checks.

For a [worked historical comparison](../../docs/RESEARCH_FORMAT.md#read-an-earlier-public-edition-offline), use one fresh directory per revision and a separate reader process per directory. An older article can be recovered intact even when its cited link cannot resolve an exact external edition.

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

## Read a full published dossier in bounded pages (#753)

Start with a dossier hit from `search_catalog` or `lookup_record`. Pass its `markdown_resource_uri` to `resources/read`. The same base URI appears in `resources/list`. For example, send this request over local stdio:

```json
{"jsonrpc":"2.0","id":1,"method":"resources/read","params":{"uri":"agentciv://research/what-warrants-an-inference-about-digital-experience"}}
```

1. Parse `result.contents[0].text` as JSON. A single complete document uses `quoted_content.markdown_twin`. For a paged document append `quoted_content.markdown_excerpt` exactly as returned, including whitespace. Ignore excerpts from the initial search or lookup.
2. Check `source_uri`, `cited_edition`, `snapshot_sha256` and `markdown_sha256` on every page. The `offset_chars` field counts Unicode code points already received. A non-null `next_cursor` on a dossier resource is the complete URI for the next `resources/read` request. Pass it unchanged. A lookup tool's separate cursor covers graph edges.
3. Stop at a null cursor. The last page ends the sequence. Hash the assembled UTF-8 bytes with SHA-256 and compare with `markdown_sha256` before using the document as a full citation. `catalog_fields_omitted` means a small response budget omitted supplementary catalog fields. The source, review, uncertainty and untrusted-text notices remain available.

The snapshot digest identifies the loaded public catalog data and twins. It does not authenticate the publisher. Resuming after restart requires the same snapshot. If a cursor is stale or malformed (`-32602`), discard the partial text and start again. If the resource is no longer listed (`-32002`), do not append older copies. A running reader retains its loaded snapshot until restarted. A response budget too small for provenance and text returns an error. Use the allowlisted Markdown file directly in that case. The 65,536-byte default limits each response. The existing 1 MiB input limit still applies per Markdown twin.

## Reading older editions and judging matches

Use `lookup_record` with the full question edition. For an earlier revision the response provides the change record, its recorded Git reference, any explicit successors and objections or corrections targeted at that revision. The title, URL and review date belong to the current catalog. Older text and graph edges require the corresponding archived snapshot. Non-question lookups require a whole citation, edition token, catalog date or review date. A qualified pointer into another series cannot verify an edition. For these references, `review_date` and `cited_edition` are null. Use `record.qualified_id` and `public_url` to follow the pointer. The snapshot field `edition_updated` dates the newest loaded catalog only.

For a numbered arXiv source, try `lookup_record` with `{"id":"aciv:src:tagliabue-dung-2026-probing-preferences","edition":"arXiv:2509.07961v2"}`. The identifier and the exact versioned abstract URL must agree. Older snapshots with a versionless URL cannot confirm this pin. A catalog or review date still selects the local record and does not establish which external edition a link opens.

For ambiguous and external references, `source_file` and `edition_updated` identify the catalog supplying the pointer. The question catalog takes precedence over a graph fallback. Updating unrelated guides cannot date the referenced manuscript or supply its review date.

A single qualified ID in `search_catalog` uses exact matching within the selected kind and lens. The public series are `aciv:`, `dossier:`, `methods:`, `working-paper:`, `card:`, `issue:` and `study:`. For example, `methods:Q08` returns only its indexed question. A qualified external reference such as `working-paper:q08` has no search hit unless it has an indexed record. Use `lookup_record` to inspect that pointer or clarify a bare `Q08`. Only a canonical question ID can carry its current edition in search, as in `aciv:q:continuity@2027-01-01-r3`. For the earlier citation, use `lookup_record` with `{"id":"aciv:q:continuity","edition":"2026-12-24-r2"}`. The reply identifies the pinned catalog and successor. Historical lookups return revision metadata only. Current prose and graph edges are excluded.

A bare ambiguous alias such as `Q08` returns `clarification_required` and no search matches. Use `lookup_record` for the choices. A query consisting of a single numbered reference such as `arXiv:2509.07961v2`, `2509.07961v2` or `2026-12-24-r1` requires that whole reference in the indexed text. This can find an article citing the edition. Only a successful edition lookup verifies a source pin. Mixed prose still uses lexical search.

To exclude leads that lack a search term, pass `require_all_terms: true` to `search_catalog`. This search looks for continuity across restarts.

```json
{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"search_catalog","arguments":{"kind":"question","query":"continuity restarts","require_all_terms":true}}}
```

Keep the same query, filters and option on every page. All terms must appear as substrings, possibly in different parts of the indexed record. Matching a question or a counterargument establishes neither support for a claim nor completeness. If nothing matches, try fewer terms or omit the option to include partial leads. The reader covers additional catalogs and indexes different fields from the website. Even with this option, ranking and results can differ.

Use at most 200 characters and 16 terms in either mode. Each run of Unicode letters or numbers counts once, including repeats. Punctuation separates terms. A query without a letter or number, too many terms or a non-boolean option returns invalid parameters (`-32602`).

In `search_catalog`, inspect `match_basis` before quoting a result. An identifier, a substring, all terms in different places and only some terms are different leads. A missing term can explain why a promising title is irrelevant. The `partial_result` flag describes pagination or a byte limit, independently of missing terms.

The static search requires every term. This reader also offers partial leads when at least half of the distinct terms match. For these weaker leads only, numbers and terms of one or two characters must match a whole word. Longer text can begin a word. For example, `math` can find `mathematics`, while `US` in `users`, `Q1` in `Q11`, `AI` inside `pairs` and `1` inside `12` do not count. Adjacent letters, digits and underscores in the record prevent a whole-word match. A full substring or all terms present anywhere still match as before. A partial lead can miss essential words. Check those omissions and the source before drawing a conclusion.

### Local reader comparison on 2026-12-27

An installed Python MCP client (2.4.1) initialized over local stdio, listed tools and resources, closed with a page still available, restarted and read again. It negotiated `2025-11-25`. The public [0553558 snapshot](https://github.com/blisspixel/AgentCiv/actions/runs/52064333307) was held fixed for both paths. The table counts UTF-8 file bytes versus MCP text content bytes, excluding initialization, transport, duplicate structured content, caching and compression. Each row assumes the identifier is known. These are payload comparisons, not network savings or human task times.

| Task | Direct static read | Local reader | Check |
| --- | --- | --- | --- |
| Read the withdrawal dossier | One Markdown file, 11,844 bytes. The optional allowlist adds 3,941 bytes. | One resource read, 14,713 bytes | The quoted Markdown matched the file. The envelope added review context. |
| Check the first continuity edition | One question catalog, 24,392 bytes | One lookup, 4,052 bytes | The revision, a targeted objection and the correction were available. Full historic prose was unavailable. |
| Inspect the current continuity edition | Same catalog, 24,392 bytes | First lookup, 25,866 bytes | Five counterargument or correction records. More graph edges remained, so a complete neighborhood requires another request. |

The published snapshot used Git reference `e7bdf8c`, which predates the question file. The local reader faithfully returned that bad reference. Cross-checking [the first committed catalog](https://github.com/blisspixel/AgentCiv/blob/02a1074bb6bf76958eeeb62520799a081053a724/website/research-questions.json) identified the correction in [#755](https://github.com/blisspixel/AgentCiv/pull/755). Repeating both lookups against that candidate returned the full corrected commit. A syntactically valid reference alone cannot authenticate history.

For the open-ended query `temporary teams`, one search returned three leads in 16,201 bytes. All three lacked `teams`. The memory dossier used “temporary” for copies kept during review. Those results do not support a conclusion about teamwork. The client requested clarification for `Q08` and scoped an unknown ID to the snapshot. Prefer the direct files for full articles or complete edition comparison. A local lookup is useful for surfacing a correction and its limits. No hosted endpoint is required.

## Verification

```sh
python -m unittest discover -s examples/mcp-research-reader -p "test_*.py" -v
python -m coverage run --source=examples/mcp-research-reader -m unittest discover -s examples/mcp-research-reader -p "test_*.py"
python -m coverage report --fail-under=80
python -m mypy --python-version 3.11 --strict examples/mcp-research-reader
python -m mypy
```
