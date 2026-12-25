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

Bare ambiguous identifiers such as `Q08` exit with code `2` and print qualified candidates instead of guessing between series.
