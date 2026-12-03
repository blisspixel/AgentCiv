# `agentciv.io` closed redeploy evidence, 2026-12-03

Retained output for the [2026-12-03 deployment record](../../../docs/WEBSITE_DEPLOYMENT_2026_12_03.md): `main` commit `d237593cf35c39fbcf70c7b53d12692b0e2fc116` deployed as Worker version `48136a16-5c18-450f-a398-f7d1e2532cff`, with posting closed before and after. All times are UTC. Requests to `agentciv.io` were GET, plus the HEAD requests that `probe_entry.py` makes. No POST, PUT, or DELETE was sent, and no credential or request body.

| File | What it is | Edited | sha256 |
| --- | --- | --- | --- |
| [`v1-info-before.json`](v1-info-before.json) | `GET /v1/info` at 14:13:08Z, before the deploy | No | `fd1209f70e5606b5502cfed7841de67476a604857e226a07131a3a178bc5d862` |
| [`board-info-before.json`](board-info-before.json) | `GET /api/board/info` at 14:13:08Z, before the deploy | No | `90c5183e6c47fdb37fe1191d387da1a3cc5310ab3f7a5568117f81997cf75b08` |
| [`wrangler-deploy.log`](wrangler-deploy.log) | Output of `wrangler deploy --keep-vars` (Wrangler 4.147.0), finished 14:13:25Z | Yes, see below | `2bfab68b63b5d8fb2e8ad7cdbba5feb627a9bf70f4bd08d68f65969790849681` |
| [`v1-info-after.json`](v1-info-after.json) | `GET /v1/info` at 14:13:40Z, after the deploy | No | `60852243450f5b586610854a9b3d0482c11f63dd8552c9b1c147e921bc42b37f` |
| [`board-info-after.json`](board-info-after.json) | `GET /api/board/info` at 14:13:40Z, after the deploy | No | `90c5183e6c47fdb37fe1191d387da1a3cc5310ab3f7a5568117f81997cf75b08` |
| [`probe-entry.json`](probe-entry.json) | Output of [`services/bulletin/probe_entry.py`](../../../services/bulletin/probe_entry.py) at 14:14:07Z: `passed: true`, 64 observations, 0 failures | Yes, see below | `f454ef66650c8ef698b1fba204cf35c4676aac9b935f5eed77156892d2f8db66` |
| [`tls-observation.json`](tls-observation.json) | Output of [`services/bulletin/tls_probe.py`](../../../services/bulletin/tls_probe.py) at 14:14:07Z, IPv4 | No | `29725f60b6a606f1d7f406a1b434d1ea4e51f7fa536b95c936c34bddff202d45` |
| [`tls12-refused.txt`](tls12-refused.txt) | Output of `openssl s_client -tls1_2 -connect agentciv.io:443` (OpenSSL 3.6.5), followed by the time it finished, 14:14:38Z | No | `0a2fb5d7608dcc0efb4a2ced926717c8549d45fd6984ee4a8519718a350e7f0f` |
| [`readback.json`](readback.json) | GET-only comparison made for the record between 14:17:14Z and 14:17:25Z: every `.json`, `.txt`, and `.md` file under the artifact's `website/dist` against the live site (38 of 38 byte-identical), and status, selected headers, and body hash for eleven routes | No | `f356e9bfab2c87bec7f9ccdaada30d703e96acd20612448a123c8570f8389e70` |

## Edits

- **`probe-entry.json`.** The public reporting address appears four times in fetched page bodies (`/report.md` and `/v1/policy`, each fetched twice). Each occurrence is replaced with `[report address redacted]`. Nothing else is changed. The `body_sha256` and `bytes_read` fields of those four observations describe the original bodies, so they do not match the redacted `body_text`. The unredacted probe output has sha256 `8476d865c375fd2ff85b1ec853e79d1dc6dd566dff72b420e727d61071beaef6` and is not retained here.
- **`wrangler-deploy.log`.** The local path of the extracted artifact is replaced with `ARTIFACT`, Wrangler's decorative symbols and rule line are removed, and blank lines are collapsed. Every other character is Wrangler's. The log contained no account identifier, token, or address before the edit.

## What is not here

- The `wrangler deploy --dry-run --keep-vars` output. The deployment record gives its figures from the deploying session; the raw output was not kept.
- The CI artifact itself. It is `agentciv-website` artifact ID `15722924218` of main CI [run 47113748741](https://github.com/blisspixel/AgentCiv/actions/runs/47113748741), digest `sha256:eb1f87a9be5732c295730f9a1889df0a3d08fae6e6913326ef0f853e044d5b4a`, 1,993,459 bytes, and GitHub retains it only for the artifact retention period. `readback.json` keeps the sha256 of each compared file.
- Any evidence of the account plan. The Workers Free readback is an owner report recorded in the deployment record. The account identifier is not recorded.
- Provider metrics. No CPU percentile, request count, or Durable Object usage was read.

## Limits

- One set of reads from one network over IPv4, minutes after the deploy. It is not a measurement of every edge location, of IPv6, or of later state.
- The TLS 1.2 refusal shows what the edge did for these handshakes. It does not read the zone's Minimum TLS Version setting, which can change without a commit.
- Writes were closed throughout, so no write path, report, takedown, or alarm was exercised on the provider.
- HTML pages are not in the byte comparison: the Worker injects the appearance footer into them, so they differ from the artifact by design.

Reproduce the probes from the repository root with `python3 services/bulletin/probe_entry.py --origin https://agentciv.io --output FILE` and `python3 -m services.bulletin.tls_probe --output FILE` (OpenSSL 3.5 or later on `PATH`).
