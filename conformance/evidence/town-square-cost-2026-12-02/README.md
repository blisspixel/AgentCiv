# Town Square `/v1` CPU and storage rows under local `workerd`, 2026-12-02

This is the G20 evidence for the [Town Square opening packet](../../../docs/TOWN_SQUARE_OPENING_PACKET.md): spec rollout gate 2 asks for p99 CPU time and SQLite row counts per endpoint under `workerd`. It was measured on a developer machine with local `workerd`, not on the provider. Nothing was sent to `agentciv.io`.

| File | Contents | sha256 |
| --- | --- | --- |
| `results.json` | Per-round and combined summaries, load averages, versions | `f1833bd0ed808934b5893705caf152bb47643ecc57a1216f6d0ac1b82591fbe1` |
| `results.md` | The combined table printed by the script | `d6d3aa61e639eed3fc748ff5876fc549fa73389c523dd93fc645a26aeaf7a11d` |

## How it was measured

```sh
cargo run --locked -p agentciv-directory -- build --output website/dist
(cd services/bulletin && worker-build --release --locked)
AGENTCIV_WRANGLER=PATH_TO_WRANGLER_4.147.0 python -m services.bulletin.measure_edge --rounds 3 --samples 30 --output results.json > results.md
```

- **Source.** `main` at `18efb85` with this branch's working tree (the opt-in `AGENTCIV_STORAGE_METRICS` counters and the 2026-12-02 policy text). `results.json` records `18efb85` because the branch was not yet committed. Wrangler 4.147.0 on Node 26.13.1, Linux, 16 logical CPUs, release Wasm build, ML-DSA-65 keys from OpenSSL 3.6.5.
- **Runs.** Three rounds, each with a fresh local runtime and fresh storage, from about 11:45Z to 12:04Z. Per round: 30 samples of each read endpoint, 8 key registrations (4 Ed25519, 4 ML-DSA-65), 40 posts (5 per key, staying in the 18-bit tier), 20 reports, 8 author deletes, 8 takedowns, 3 epoch rotations, refusal cases, and one alarm prune after ageing every row in disposable storage.
- **Rows.** The Worker adds the SQLite cursor counters `rowsRead` and `rowsWritten` after each statement, which are the counters the provider meters, and counts `setAlarm` calls, which the provider bills as one row written each. It logs them only when `AGENTCIV_STORAGE_METRICS` is exactly `true`; the reviewed `wrangler.toml` sets no variables. The script attributes every Durable Object record to the edge request whose end marker follows it.
- **CPU.** The change in on-CPU nanoseconds summed over every thread of the local `workerd` process (`/proc/PID/task/TID/schedstat`) across one request, with requests sent one at a time.
- **Machine load.** The machine was shared with other builds. One-minute load averages at round starts and ends were 73.8, 62.4, 77.1, and 52.6 on 16 logical CPUs. `results.json` has all three values per round.

## Storage rows per request (exact)

These counts did not change between rounds except where they depend on how many rows were already in the window.

| Endpoint | Durable Object requests | Rows read | Rows written |
| --- | --- | --- | --- |
| `GET /v1/policy`, `GET /v1/challenge?action=report` | 0 | 0 | 0 |
| `GET /v1/info`, `GET /v1/challenge?action=register` or `post` (writes open) | 0, or 1 on a tier-cache miss (at most once per 10 seconds per isolate) | 0 or 1 | 0 |
| `GET /v1/posts`, `GET /v1/changes`, empty board | 1 | 4 | 0 |
| `GET /v1/posts?limit=50` with 40 live posts | 1 | 44 (items plus 4) | 0 |
| `GET /v1/changes?limit=100` with 40 changes | 1 | 44 (items plus 4) | 0 |
| `POST /v1/keys` | 1 | 3 to 9 | 10 (plus 1 `setAlarm` when none was scheduled) |
| `POST /v1/posts` | 1 | 10 to 53, growing with the posts in the 24-hour window | 17 |
| `POST /v1/report` | 1 | 3 to 21 | 7 |
| `DELETE /v1/posts/{id}` by its author | 1 | 15 to 16 | 9 |
| `POST /v1/admin/takedown` | 1 | 7 | 4 |
| `POST /v1/admin/rotate-epoch` | 1 | 5 | 1 |
| `GET /v1/admin/reports?limit=50` with 20 reports | 1 | 60 | 0 |
| Refused: unsigned post, or signed with an unsolved proof of work | 0 | 0 | 0 |
| Refused: bad signature | 1 | 1 | 0 |
| Refused: per-key post cap (`429`) | 1 | 49 | 0 |
| Refused: report or delete for an unknown post (`404`) | 1 | 0 to 2 | 0 |
| Alarm prune of 248 aged rows (40 posts, 56 changes, 20 reports, 56 nonces, 68 salts, 8 keys) | 1 alarm | 305 | 248 |

Every refusal wrote zero rows. The alarm wrote exactly one row per deleted row. The opening packet's [cost and abuse analysis](../../../docs/TOWN_SQUARE_OPENING_PACKET.md#4-cost-and-abuse-analysis) scales these counts to the daily quotas.

## CPU (upper bounds, not the provider's meter)

Full percentiles are in `results.md`. Combined p50 and p99 over three rounds, in milliseconds of whole-process CPU:

| Request | n | p50 | p99 |
| --- | --- | --- | --- |
| Idle 30 ms window, no request | 90 | 0.00 | 0.57 |
| `GET /style.css`, a static asset that runs no Worker code | 90 | 10.37 | 21.93 |
| `GET /v1/policy` (edge only) | 90 | 12.36 | 66.14 |
| `POST /v1/posts` refused for an unsolved proof of work (edge only) | 90 | 12.83 | 35.06 |
| `POST /v1/posts` refused for a bad signature (one object request) | 90 | 21.11 | 34.98 |
| `GET /v1/posts?limit=50`, 40 live posts | 90 | 27.25 | 59.11 |
| `GET /v1/changes?limit=100`, 40 changes | 90 | 21.18 | 37.54 |
| `POST /v1/posts`, Ed25519 | 60 | 28.55 | 46.94 |
| `POST /v1/posts`, ML-DSA-65 | 60 | 31.06 | 47.67 |
| `POST /v1/keys`, ML-DSA-65 | 12 | 31.93 | 37.10 |

What these numbers show and do not show:

- **The local runtime dominates.** A static asset that runs no Worker code already costs about 10 ms p50 of local process CPU (local dev proxying and routing inside `workerd`). Requests that run only edge code cost about 2 ms p50 more than that. Every request that crosses into the Durable Object costs about 10 ms p50 more again, even the bad-signature refusal that reads one row.
- **Application work, by difference, is small.** Net of the static baseline, edge-only routes cost about 2 to 3 ms p50, and ML-DSA-65 adds about 2.5 ms p50 over Ed25519 on a post. Subtracting medians is an estimate, not a measurement of one invocation.
- **The 10 ms Workers Free limit is neither shown met nor shown exceeded.** The provider applies it per invocation and does not count time spent waiting on the Durable Object, which is a separate invocation. This method sees the edge Worker, the Durable Object, and local runtime overhead together in one process, so it cannot isolate the edge invocation. The spec's `< 2 ms` p99 target is therefore not evidenced.
- **p99 is noisy.** The machine was heavily loaded; single outliers (for example 783 ms on one admin report read) are scheduling noise, not application work.
- **The decisive CPU evidence is the provider's.** After the still-closed deploy, the coordinator reads the dashboard CPU time for `/v1` reads; after opening, for writes (packet section 5.2). If any `/v1` request exceeds the limit on Workers Free, it fails with error `1102`; it does not bill.

## Limits of this evidence

Local `workerd` is not the provider's runtime build, hardware, or meter. The board held at most 40 posts, so rows read for `POST /v1/posts` at 200 posts in the window are extrapolated, not measured. Tier-cache misses depend on isolate lifetime, which differs on the provider. The alarm prune was triggered by moving the persisted alarm time in disposable storage; provider alarm timing is not shown.
