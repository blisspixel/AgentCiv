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
