# What can we count in the research library?

**2026-12-27, descriptive pilot.** Start with one question. If ten records cite the same experiment, how many observations do we have? Counting links alone cannot answer that. These tables describe [the public snapshot at 0553558](https://github.com/blisspixel/AgentCiv/commit/0553558895f615659750e208a9413ecb4e2f7e01). They measure catalog coverage. They leave the strength of a claim to inspection of the underlying work.

## What changed in the next build?

The [decision replays](../examples/simulations/README.md) and [archive checks](../examples/archive-studies/README.md) supply offline checks for the six proposals in the snapshot below. The [updated register](../website/research-studies.json) counts nine offline steps and the same two pilots. Only the mechanical checks have run. All model and participant extensions remain subject to separate approval. The graph now points to ten code artifacts and 33 documentation or record targets, including individual guide sections. The number of study records remains eleven.

The [historical count fixture](../examples/research-graph/study-counts-0553558.json) preserves the earlier denominators. From the [published build](https://github.com/blisspixel/AgentCiv/actions/runs/52064333307) take `website/dist/research-graph.json` in artifact 17958058412. Verify the archive and graph file digests in the fixture. Keep study, artifact and lens nodes in order. Retain IDs and node kinds, plus lenses and the two states for studies or the artifact kind for pointers. This projection tests the old counts without relabeling an earlier edition. The live site can differ until a deployment is verified.

## What was available?

The denominator is 23 reading records, comprising two [questions](../website/research-questions.json), five [published dossiers](../website/research-library.json), five [source notes](../website/research-sources.json) and eleven [study records](../website/research-studies.json). The graph also has six disciplinary lenses and 31 artifact pointers. Four pointers lead to runnable code and 27 to documentation or records. A pointer to code cannot tell us whether a study ran.

| Of the eleven studies | Count | How to read the number |
| --- | ---: | --- |
| Proposed | 6 | All six are marked as unauthorized proposals. |
| Offline step built | 3 | There is an implementation step. A completed study requires further evidence. |
| Local pilot observed | 2 | One record is an offline exercise and one records an authorized pilot. Neither licenses another run. |

Read these as the states declared in that edition of the register. Follow [the study audit](https://github.com/blisspixel/AgentCiv/issues/612#issuecomment-8091768478) before inferring what code is now available. A later implementation can coexist with an unexecuted study plan.

The 23 records have 48 lens memberships. A record may appear once in each of several columns.

| Philosophy and mind | Governance and law | Cognitive and behavioral | Computer and information science | Economics and institutions | Safety and alignment |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 17 | 10 | 10 | 5 | 3 | 3 |

These counts cannot establish a gap in the literature. A gap could be a catalog omission or a difference in labeling.

## How many sources?

Among the five source notes, four carry a citation with selected sections read. One is marked checked with a page read. The publication types recorded are three preprints, one company source and one standard. The four arXiv identifiers represent four different base IDs. Three specify a version. One leaves it open. The standard has a different identifier and is kept separate. The grouping rule recognizes modern arXiv identifiers only. Two identifiers can still describe overlapping data or different publications of the same study.

A count of independent replications or independent reviews is **unknown**. An identifier, a check label and a check of causal independence answer different questions. No claim about consensus, welfare, identity or consciousness follows from these counts.

### Example of a shared source

Consider the [cultural inheritance](research-library/cultural-heirs-without-inherited-identity.md) and [shared occasion](research-library/shared-occasions-without-scripted-relationships.md) drafts. For the claim that a particular activity was initiated by the agents, both draw on the same reported incident. The [December 20 account](https://openai.com/safety-alignment/misalignment-reports/unexpected-goal-drift-during-use-of-an-internal-model-outside-its-approved-safety-case/) describes one model size and the employee's direction about a game. The [December 23 account](https://openai.com/index/surprising-agent-behavior-in-eim1/) separates multiple training runs in section 1.5 from the invitation and later multiplayer suggestion in section 1.7.

A rival explanation is that earlier encouragement and the available tools shaped what followed. The accounts can distinguish the timing of a suggestion from the timing of an invitation. They cannot establish what would have happened without encouragement. That comparison has two accounts from one organization and one incident. Its two unreviewed drafts contribute zero records to the tables above. For the next editorial checks see the [intake ledger](open-questions/INTAKE_2026_12_27.md).

## Reproduce the counts offline

Use the [offline graph reader](../examples/research-graph/README.md) with the three files from the same trusted build. For the numbers above use the `website/dist` directory of the `agentciv-website` artifact from [main run 52064333307](https://github.com/blisspixel/AgentCiv/actions/runs/52064333307). To compare a later checkout, build its own directory and retain both reports.

```sh
python examples/research-graph/research_graph.py landscape --graph website/dist/research-graph.json --sources website/dist/research-sources.json --allowlist website/dist/research-library.json --json
```

Each row in `groups` includes the member IDs. Compare the IDs as well as the counts. Use `node` for the evidence limits and backlinks of an individual record, and `gaps` for unindexed citations and derivations. There is no automatic harvest or update.

The fingerprints below use UTF-8 bytes of the parsed JSON re-encoded with Python `json.dumps(sort_keys=True, ensure_ascii=True, separators=(",", ":"), allow_nan=False)`. The array order is significant. These are comparison keys. Authenticate the original package separately.

| Document | SHA-256 |
| --- | --- |
| Graph dated 2026-12-24 | `4b1c5b2d1e0e4adb914fae31b1772dcd57fdcd7a8fdd072ac946fbe147067972` |
| Source notes | `e11e151b867b26c72ff9e9e8e18b32250419adb15868156300ac7586103d04f0` |
