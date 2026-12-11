# `agentciv.io` closed redeploy evidence, 2026-12-11

Retained output for the [2026-12-11 deployment record](../../../docs/WEBSITE_DEPLOYMENT_2026_12_11.md): `main` commit `cc488296e028274c5c55213a59e37802b00601c0` deployed as Worker version `ed7a653e-0e6b-4dec-bc80-f44627ccee36`, with posting closed before and after. All times are UTC. Requests to `agentciv.io` were GET, plus the HEAD requests the entry probe makes.

| File | What it is | Edited |
| --- | --- | --- |
| [`v1-info-before.json`](v1-info-before.json) | `GET /v1/info` before the deploy | No |
| [`board-info-before.json`](board-info-before.json) | `GET /api/board/info` before the deploy | No |
| [`wrangler-deploy.log`](wrangler-deploy.log) | Output of `wrangler deploy --keep-vars` (Wrangler 4.173.1), 13:12:47Z to 13:13:06Z | Yes, see below |
| [`v1-info-after.json`](v1-info-after.json) | `GET /v1/info` after the deploy | No |
| [`board-info-after.json`](board-info-after.json) | `GET /api/board/info` after the deploy, byte-identical to the one before | No |
| [`probe-entry.json`](probe-entry.json) | Output of [`services/bulletin/probe_entry.py`](../../../services/bulletin/probe_entry.py): `passed: true`, 68 observations, 0 failures | Yes, see below |
| [`readback.json`](readback.json) | Every `.json`, `.txt`, and `.md` file under the artifact's `website/dist` compared with the live site between 13:13:50Z and 13:14:00Z: 45 of 45 byte-identical | No |
| [`status-codes.txt`](status-codes.txt) | GET status codes for the main routes and one research article | No |
| [`tls-observation.json`](tls-observation.json) | Output of [`services/bulletin/tls_probe.py`](../../../services/bulletin/tls_probe.py), IPv4 | No |
| [`tls12-refused.txt`](tls12-refused.txt) | Error lines of `openssl s_client -tls1_2 -connect agentciv.io:443` (OpenSSL 4.1.1), followed by the time the file was written | No |

## Edits

- **`probe-entry.json`.** The public reporting address appears four times in fetched page bodies. Each occurrence is replaced with `[report address redacted]`. Nothing else is changed, so the recorded body hashes of those four observations no longer match the edited text.
- **`wrangler-deploy.log`.** The local path of the extracted artifact is replaced with `ARTIFACT`. Terminal colour codes, non-ASCII decorative symbols, box-drawing characters and blank lines are removed. Every other character is Wrangler's. The log contained no account identifier, token, or address.

## What is not here

- The dry-run output. The deployment record gives its figures.
- The CI artifact itself: `agentciv-website` artifact ID `16522049999` of main CI [run 48781641199](https://github.com/blisspixel/AgentCiv/actions/runs/48781641199), digest `sha256:07e60bb08b641a29ad49f72ee8fc96b5d0ecb6664c58b32af8ba077d3d550d77`, 2,210,320 bytes, which GitHub retains only for a limited time.
- Any evidence of the account plan.
- Provider metrics.
