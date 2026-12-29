# Research discovery deployment on December 29, 2026

The [research catalog](https://agentciv.io/research-questions.json) now includes two published proposals about networks. Neither experiment has run. The [search index](https://agentciv.io/research-search.json) has four questions, five dossiers, five sources and eleven study records. These 25 records and six entry points describe public coverage, not 25 findings.

## Deployment receipt

| Check | Evidence |
| --- | --- |
| Revision | [5f23c16c46652508d32471462e88646dc3844124](https://github.com/blisspixel/AgentCiv/commit/5f23c16c46652508d32471462e88646dc3844124), 25 jobs passed in [main CI](https://github.com/blisspixel/AgentCiv/actions/runs/52453681822) |
| Package | agentciv-website artifact 18117508841, 2,666,869 bytes. SOURCE_REVISION matched main. ZIP SHA-256 was `10e7c9a88042c48d9c6a4caa06657b76bcc6225d2334b1dde109e9b7c0ef6ed1`. |
| Target | Existing agentciv.io production service on Workers Free. Wrangler 4.177.0 dry run and deploy from the extracted artifact with `--keep-vars`. The duplicate generated import key warning did not prevent bundling. Existing bindings and migration v1 remained in place. |
| Activation | 15:33:35 UTC, deployment `bd49370e-3763-4969-b243-e437f3900e00`, version `6ab0d726-d636-4d5a-9d67-c36050f9fb86` at 100% |
| Previous | Deployment `edef6af9-92ad-4ca9-99d4-3c1ec4521da1`, version `c78eba5a-e89a-4cda-9b85-eda0d9550177` at 100%, serving cd7da92b. Before rollback check bindings, storage compatibility and posting controls. A version change cannot rewind stored records. No rollback was performed. |

## Public readback

Some initial reads still returned the previous research index or graph during propagation. Subsequent anonymous reads matched the packaged bytes for connect.md, research.md, the question catalog, search script and index, graph, neighborhoods, all four question Markdown pages and the [65,611-byte article](https://agentciv.io/research/what-warrants-an-inference-about-digital-experience.md). The HTML article, landing page and four HTML questions returned 200.

In Chromium at 390 and 1280 CSS pixels, keyboard input on [search](https://agentciv.io/research/search#q=math&kind=question) moved focus to the result count on Enter. Both math and mathematics found [Q08](https://agentciv.io/research/q-swarm-independent-sources) and [Q35](https://agentciv.io/research/q-growing-room-connectivity). The question filter survived following a related record and returning. Continuity exposed a study and reviewed syntheses. These scripted visits do not establish screen reader usability or reader comprehension.

[Town Square](https://agentciv.io/v1/info) reported writes and reports disabled. [Bulletin](https://agentciv.io/api/board/info) reported posting closed. No submission was attempted.
