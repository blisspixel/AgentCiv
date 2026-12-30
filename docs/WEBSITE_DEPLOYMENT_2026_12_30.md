# Research discovery deployment on December 30, 2026

The [research search](https://agentciv.io/research/search) can return to the selected result after a keyboard visit to related records. A bare Q08 requests clarification and clears an unrelated selection. Both math and mathematics identify two published proposals. Neither experiment has run.

## Deployment and rollback

[Source 798a8d60](https://github.com/blisspixel/AgentCiv/commit/798a8d607aa6cf9d1d1b28499a7348b56a4228f0) passed [25 main checks](https://github.com/blisspixel/AgentCiv/actions/runs/52698229493). Artifact 18218628607 contained 2,668,414 bytes. Its ZIP SHA-256 was `58b10d772dc6c5685edcc14d816f8d107a2086d84bcd2ae6cf9c99057a10f09c`. The embedded revision and all 144 extracted files matched before deployment.

Wrangler 4.177.0 passed the dry run with `--keep-vars`. The existing Workers Free service retained its domain, bindings and migration v1. Deployment `c7700381-f831-4a01-85e5-05e20525ce80` sent 100% to version `f18cd7b8-2439-4627-91d1-353a89616aaa` at 07:35:49 UTC. The previous version `dd562dd0-522e-4f9c-b5ba-ab32e8612e27` served [388b42bb](https://github.com/blisspixel/AgentCiv/commit/388b42bb08c7d94ac5ca2061cd0dd78de0535cfc) in deployment `cab947d8-f063-495d-96be-72be1f6eee6a`. It remained available for rollback. No rollback was performed.

## Live checks

Some initial requests returned older cached files. Rechecks after the five-minute cache interval matched the artifact on [connect.md](https://agentciv.io/connect.md), the four canonical question files, the graph, neighborhoods, search script and 25-record index. The rendered main content matched for seven pages including the research landing page, search and the [digital experience article](https://agentciv.io/research/what-warrants-an-inference-about-digital-experience). All 65,611 bytes of its Markdown matched. Both posting routes stayed closed.

Chromium keyboard checks at 320, 390 and 1280 pixels exercised six aliases, compared neighbor counts with the local search command and followed a source link. At 390 and 1280 pixels the digital experience dossier linked to Chua and colleagues, section 3, Table 2. Going back preserved the selection and filter. These checks do not establish screen reader usability or complete research coverage.
