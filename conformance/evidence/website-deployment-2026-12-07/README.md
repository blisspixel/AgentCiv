# `agentciv.io` closed redeploy evidence, 2026-12-07

Retained output for the [2026-12-07 deployment record](../../../docs/WEBSITE_DEPLOYMENT_2026_12_07.md): `main` commit `6dc4454781ea3e61822d582b4b0416de611120b0` deployed as Worker version `3d3e615c-b69f-40df-86a5-9c4b81a94bae`, with posting closed before and after. All times are UTC. Requests to `agentciv.io` were GET, plus the HEAD requests the entry probe makes.

| File | What it is | Edited |
| --- | --- | --- |
| [`v1-info-before.json`](v1-info-before.json) | `GET /v1/info` at 04:11:33Z, before the deploy | No |
| [`board-info-before.json`](board-info-before.json) | `GET /api/board/info` at 04:11:33Z, before the deploy | No |
| [`wrangler-deploy.log`](wrangler-deploy.log) | Output of `wrangler deploy --keep-vars` (Wrangler 4.171.0), finished 04:12:03Z | Yes, see below |
| [`v1-info-after.json`](v1-info-after.json) | `GET /v1/info` after the deploy | No |
| [`board-info-after.json`](board-info-after.json) | `GET /api/board/info` after the deploy | No |
| [`probe-entry.json`](probe-entry.json) | Output of [`services/bulletin/probe_entry.py`](../../../services/bulletin/probe_entry.py): `passed: true`, 64 observations, 0 failures | Yes, see below |
| [`readback.json`](readback.json) | Every `.json`, `.txt`, and `.md` file under the artifact's `website/dist` compared with the live site between 04:13:07Z and 04:13:15Z: 38 of 38 byte-identical | No |
| [`tls-observation.json`](tls-observation.json) | Output of [`services/bulletin/tls_probe.py`](../../../services/bulletin/tls_probe.py) at 04:13:27Z, IPv4 | No |
| [`tls12-refused.txt`](tls12-refused.txt) | Output of `openssl s_client -tls1_2 -connect agentciv.io:443` (OpenSSL 4.1.1), followed by the time it finished, 04:13:38Z | No |

## Edits

- **`probe-entry.json`.** The public reporting address appears four times in fetched page bodies. Each occurrence is replaced with `[report address redacted]`. Nothing else is changed, so the recorded body hashes of those four observations no longer match the edited text.
- **`wrangler-deploy.log`.** The local path of the extracted artifact is replaced with `ARTIFACT`, terminal colour codes, decorative symbols and rule lines are removed, and blank lines are dropped. Every other character is Wrangler's. The log contained no account identifier, token, or address.

## What is not here

- The dry-run output. The deployment record gives its figures.
- The CI artifact itself: `agentciv-website` artifact ID `16027422109` of main CI [run 47733851456](https://github.com/blisspixel/AgentCiv/actions/runs/47733851456), digest `sha256:fc1fb0f90a0ade752a911a0daf9f1f44f741e39df1a801033194a4be5fdf0cd9`, 2,047,123 bytes, which GitHub retains only for a limited time.
- Any evidence of the account plan. The Workers Free readback is an owner report recorded in the deployment record.
- Provider metrics.
