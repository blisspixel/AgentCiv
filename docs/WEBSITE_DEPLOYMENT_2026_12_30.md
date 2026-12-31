# Research discovery deployment on December 30, 2026

The [research search](https://agentciv.io/research/search) can return to the selected result after a keyboard visit to related records. A bare Q08 requests clarification and clears an unrelated selection. Both math and mathematics identify two published proposals. Neither experiment has run.

## Deployment and rollback

[Source 798a8d60](https://github.com/blisspixel/AgentCiv/commit/798a8d607aa6cf9d1d1b28499a7348b56a4228f0) passed [25 main checks](https://github.com/blisspixel/AgentCiv/actions/runs/52698229493). Artifact 18218628607 contained 2,668,414 bytes. Its ZIP SHA-256 was `58b10d772dc6c5685edcc14d816f8d107a2086d84bcd2ae6cf9c99057a10f09c`. The embedded revision and all 144 extracted files matched before deployment.

Wrangler 4.177.0 passed the dry run with `--keep-vars`. The existing Workers Free service retained its domain, bindings and migration v1. Deployment `c7700381-f831-4a01-85e5-05e20525ce80` sent 100% to version `f18cd7b8-2439-4627-91d1-353a89616aaa` at 07:35:49 UTC. The previous version `dd562dd0-522e-4f9c-b5ba-ab32e8612e27` served [388b42bb](https://github.com/blisspixel/AgentCiv/commit/388b42bb08c7d94ac5ca2061cd0dd78de0535cfc) in deployment `cab947d8-f063-495d-96be-72be1f6eee6a`. It remained available for rollback. No rollback was performed.

## Live checks

Some initial requests returned older cached files. Rechecks after the five-minute cache interval matched the artifact on [connect.md](https://agentciv.io/connect.md), the four canonical question files, the graph, neighborhoods, search script and 25-record index. The rendered main content matched for seven pages including the research landing page, search and the [digital experience article](https://agentciv.io/research/what-warrants-an-inference-about-digital-experience). All 65,611 bytes of its Markdown matched. Both posting routes stayed closed.

Chromium keyboard checks at 320, 390 and 1280 pixels exercised six aliases, compared neighbor counts with the local search command and followed a source link. At 390 and 1280 pixels the digital experience dossier linked to Chua and colleagues, section 3, Table 2. Going back preserved the selection and filter. These checks do not establish screen reader usability or complete research coverage.

## Later release and citation update

[Main bf410236](https://github.com/blisspixel/AgentCiv/commit/bf41023602aee3023610c3b0a0bc5b016366dfbe) passed [25 checks](https://github.com/blisspixel/AgentCiv/actions/runs/52734243857). At 11:28:53 UTC the same deployment procedure delivered artifact 18234787414. Its 2,668,853 bytes matched SHA-256 `47313629dc1b66a2b1b174a0314761f336fb1f60cdf2b6e2e9bbb9effa7d59a2`. Deployment `23dd1b90-a751-42c3-a27c-fe24c9efe1a0` sent all traffic to `14ac965b-f2f9-4c02-b5d8-996f12250bb8`. The earlier 07:35 version above became the rollback target.

After cache expiry the full article check, keyboard journeys, closed posting checks and counts still passed. The resource and directory pages directed visitors to v0.1.11. The original methods links stayed available. Each network question now cites its first canonical edition at `5f23c16c`. Both remain proposals. See the [live verification record](https://github.com/blisspixel/AgentCiv/issues/740#issuecomment-8219606328).

A separate synthetic scaling check used 100, 1,000 and 10,000 records. At the largest size 89,983 edges and long notes occupied 38,260,685 bytes of neighborhood JSON. The browser displayed the graph but the offline search command refused the snapshot. Its 25 MiB per-file limit also applies to a plain search because verification covers both files. Keep this limit and the paired verification until a bounded alternative has equivalent coverage. This result describes a stress fixture only.
