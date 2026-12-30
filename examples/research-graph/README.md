# Offline research evidence graph navigator

Pure-stdlib Python verifier and navigator for the built `/research-graph.json` cross-catalog evidence graph (`#694`). Implemented and tested locally alongside `tools/agentciv-directory/src/graph.rs`; not deployed live.

## Usage

Build the static catalog first with `agentciv-directory`, then inspect or verify the graph offline:

```sh
cargo run --locked -p agentciv-directory -- build --output website/dist
python examples/research-graph/research_graph.py verify --graph website/dist/research-graph.json --allowlist website/research-library.json --json
python examples/research-graph/research_graph.py lenses --graph website/dist/research-graph.json --json
python examples/research-graph/research_graph.py node aciv:src:nist-ai-rmf-1-0-core --graph website/dist/research-graph.json --json
python examples/research-graph/research_graph.py citation aciv:q:continuity --graph website/dist/research-graph.json
python examples/research-graph/research_graph.py gaps --graph website/dist/research-graph.json --json
```

## Before citing or sharing a result

Every command compares all dossier nodes against the checkout's reviewed [research library](../../website/research-library.json) before returning results. For a different edition, pass `--allowlist PATH` with a trusted copy of that edition's library. Obtain it independently of an untrusted graph. An unreadable library, a duplicate slug, an unlisted dossier, a changed public field, an extra field or an unknown dossier lens stops the query with exit code `1`.

This check covers the dossier fields emitted by the static builder. It does not authenticate the snapshot or review every graph note, alias, relationship, lens assignment or other catalog. Use the same reviewed build for the graph and library. A passing check grants no permission to publish, post or expose a service.

Run `python -m unittest discover -s examples/research-graph` to check the Rust build and synthetic exclusions locally.

Bare ambiguous identifiers such as `Q08` exit with code `2` and print qualified candidates instead of guessing between series.

## Counting records across fields

Use the [dated evidence map](../../docs/RESEARCH_LANDSCAPE_2026_12_27.md) to read the denominators and reproduce the baseline. Supply a graph, source register and library from the same trusted build.

```sh
python examples/research-graph/research_graph.py landscape --graph website/dist/research-graph.json --sources website/dist/research-sources.json --studies website/dist/research-studies.json --allowlist website/dist/research-library.json --json
```

Use `--studies` to compare IDs, titles, execution and authorization states, reported outcomes and sample notes against the public study catalog. A mismatch stops the report. Earlier commands still work without the catalog and return `study_catalog_checked: false` and a null study fingerprint. A match cannot reveal a study omitted from both inputs or a changed outcome repeated in both. That requires an independent register with dated outcomes.

Each group retains its record IDs. Compare the fingerprints before combining reports. The reader checks the graph against the reviewed library and joins source records by ID, title, review status, read depth and link status. Fields absent from the graph, including the external identifier, must still be checked against the trusted source register. Use the version groups to find repeated notes on one arXiv work. A label without a version stays unspecified, and other identifier schemes remain separate.

## Which questions have a public record?

Run `python examples/research-graph/corpus_inventory.py` at a known checkout. Save the result alongside `git rev-parse HEAD`. The report fingerprints the exact bytes of its seven inputs. It checks the dated set of 62 numbered perspectives for a question per heading. It compares the paper and dossier indexes with local filenames and verifies each published slug against its source filename. Run from a full checkout. A missing or extra numbered paper or lowercase dossier filename requires checking the index and checkout together. A mismatch does not decide eligibility. The report reads no manuscript bodies, discloses no extra names and makes no publication changes. Use the existing landscape command for source editions and study status.

On December 29 at `4bff3548`, 4 of 35 methods across 10 fields had explicit aliases into 3 public records. Q06 and Q11 share the continuity record. Q08 and Q35 each point to a published proposal. The fourth public question concerns governance. A missing alias leaves the mapping unknown, even when a paper discusses the subject.

The 62 perspective prompts and 32 working papers have separate identifiers. For example, working-paper:q08 concerns a steward, while methods:Q08 concerns a swarm. The dossier table lists 9 drafts, 3 reviewed entries and 5 publications. Only the last group belongs to the website allowlist. Do not add these denominators or infer a count of independent findings from them.
