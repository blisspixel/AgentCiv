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

## Can we spot an omitted result?

Run `node examples/research-graph/register-audit.cjs` offline to repeat the [fictional control for #741](https://github.com/blisspixel/AgentCiv/issues/741). The separately specified search records and the [fixed register](fictional-register.csv) use fictional edition r1. The script checks the register digest after normalizing line endings. It runs the website query function across three pages for the complete case. It accepts no external records.

Read each quality stratum and outcome separately. A and B are stipulated groups. Across them, 14 records start at registration, 13 commence, 12 complete, 11 reach writing, 9 reach review and 8 qualify for the fictional public view. A failed gate differs from a completed study with a null result. A reviewed private record stays outside the eligible denominator, as do withdrawn, pending and ineligible records.

| Intervention | Visible of 8 eligible | Correct edition and outcome | Gaps flagged by a notice |
| --- | ---: | ---: | ---: |
| Complete | 8 | 8 | 0 |
| Omit one null or one adverse result | 7 | 7 | 0 |
| Relabel a null as positive | 8 | 7 | 0 |
| Return a stale edition | 8 | 7 | 0 |
| Omit a null and add a stale notice | 7 | 7 | 0 |
| Omit a null and add an exact notice | 7 | 7 | 1 |

A wrong edition prevents comparing the outcome. A fictional notice must name the same ID, edition and problem to flag a gap. It cannot restore a result. These controls test search and a simulated correction check only. They do not exercise the publisher or establish bias in real studies. The separate search tests compare the built study catalog with search results, including their limitations. A shared omission still requires an independent record to detect.

## Can a judgment stand in for a decision?

Read the [draft comparison](endpoints-2026-12-31.md) or print its evidence
and claim tables as JSON. Run from a checkout containing the matching
dossier. No site build, network or participant records are needed.

```sh
python examples/research-graph/claim_trace.py
python examples/research-graph/claim_trace.py --revised F3
python examples/research-graph/claim_trace.py --withdrawn trial
python examples/research-graph/claim_trace.py --added behavior
```

The first command counts distinct work and edition labels across the
cited rows, including qualifiers and context. Look at `direct_work_ids`
for the works that directly support or challenge each exact statement.
The survey gives context for behavior. The advice task challenges the
prediction. Counting both as direct tests would double the denominator.

The other commands rehearse **fictional notices**, one at a time. Nothing
is written. A revision affects all rows citing that edition. F3, L and D
share the same edition, so a revision to any of them withholds timing
and precision. Withdrawing a work affects all its editions. New evidence
identified by an editor puts the named claim back under review. Only
unaffected claims and their rows remain in the output. The draft still
needs independent review in every case.

The check pins the single matching allowlist entry as compact JSON with
sorted keys and the dossier and guide bytes with CRLF converted to LF.
Any change to these inputs, including loss of publication eligibility,
stops the replay with exit code 1 and no findings. The pins identify the
comparison's inputs. They do not authenticate external works or detect
a changed publisher page. Check the original editions again before reuse,
record corrections in a new dated guide and preserve the earlier Git
revision. See the [research format](../../docs/RESEARCH_FORMAT.md).
