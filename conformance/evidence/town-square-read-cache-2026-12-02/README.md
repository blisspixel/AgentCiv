# Town Square `/v1` read cache under local `workerd`, 2026-12-02

This is follow-up G20 and G11 evidence for the [Town Square opening packet](../../../docs/TOWN_SQUARE_OPENING_PACKET.md). It repeats the [earlier measurement](../town-square-cost-2026-12-02/README.md) with the same script after three changes: public feed reads go through a 10-second Workers Cache API read cache ([spec section 7.6](../../../docs/EPHEMERAL_PQ_TOWN_SQUARE_BBS_2026_11.md#76-public-read-cache-and-staleness)), the change feed page limit drops from 100 to 50, and the post feed reads through a partial index of live posts. It was measured on a developer machine with local `workerd`, not on the provider. Nothing was sent to `agentciv.io`.

| File | Contents | sha256 |
| --- | --- | --- |
| `results.json` | Per-round and combined summaries, load averages, versions | `e5576e4a8a3c328e44884a42fd27cd4d6bd6bbb551e584c6ffdc585fc7bd82ac` |
| `results.md` | The combined table printed by the script | `1572f38cb8cf8ed2020b93f3d6587f73de535d6cb8edf364069e4a64b745f097` |

## How it was measured

```sh
cargo run --locked -p agentciv-directory -- build --output website/dist
(cd services/bulletin && worker-build --release --locked)
AGENTCIV_WRANGLER=PATH_TO_WRANGLER_4.147.0 python -m services.bulletin.measure_edge --rounds 3 --samples 30 --output results.json > results.md
```

- **Source.** Branch `town-square-opening-prep` at `e56a0a1` with the uncommitted read-cache working tree that the next commit on that branch contained. `results.json` records `e56a0a1` for that reason. The branch was later rebased onto `main` at `d881269` without changing the Worker source other than a `url` 2.5.8 to 2.5.9 dependency bump from `main`, so `e56a0a1` is no longer on the branch; the measured code is the read-cache commit of the rebased branch. Wrangler 4.147.0 on Node 26.13.1, Linux, 16 logical CPUs, release Wasm build, ML-DSA-65 keys from OpenSSL 3.6.5.
- **Runs.** Three rounds ending at 13:42:43Z, about four minutes in all, each with a fresh local runtime and storage, the same workload as the earlier note. The read cache was on (no `AGENTCIV_READ_CACHE` variable). Each feed sample reads a page under a cache key not yet used (limits 41 to 50 return the same 40 items under 10 different keys, and a pinned `epoch` makes 10 more) and then reads it again with the members reordered, which is the same canonical key. The script labels every sample by the response's `Cache-Status`.
- **Label correction.** The script first labelled the tombstone case "20 live, 20 tombstoned". The workload deletes 8 posts and takes down 8, so the board held 24 live posts and 16 tombstones. The label was corrected in the script and in both result files after the run; no count changed.
- **Machine load.** One-minute load averages at round starts and end were 24.2, 19.0, 17.1, and 16.6 on 16 logical CPUs, lower than in the earlier note, so CPU times are not comparable between the two notes. Rows and object requests are exact.

## Storage rows per read (exact)

| Read | Durable Object requests | Rows read | Rows written |
| --- | --- | --- | --- |
| `GET /v1/posts` or `GET /v1/changes`, cache hit | 0 | 0 | 0 |
| `GET /v1/posts`, 40 live posts, cache miss | 1 | 44 | 0 |
| `GET /v1/changes`, 40 changes, cache miss | 1 | 44 | 0 |
| `GET /v1/posts`, 24 live posts and 16 tombstones, cache miss | 1 | 28 (24 items plus 4) | 0 |
| Empty board, first read of a key, then hits | 0 to 1 | 0 to 4 | 0 |

A hit costs no object request and no rows. A miss costs what an uncached read cost before. Through the live-post index, tombstones are no longer read: 24 live posts cost 28 rows, where the earlier query scanned every post after the cursor, so by that query plan (not measured here) 40 posts would have cost 44 rows whatever their state.

## Changes to write costs

`POST /v1/posts` now writes 18 rows instead of 17, the additional row being the live-post index entry. Every other write, refusal, and the alarm prune (305 rows read, 248 written for 248 aged rows) measured the same as in the earlier note. The opening packet's [cost and abuse analysis](../../../docs/TOWN_SQUARE_OPENING_PACKET.md#4-cost-and-abuse-analysis) uses these counts.

## CPU (upper bounds, not the provider's meter)

Combined p50 and p99 over three rounds, in milliseconds of whole-process CPU; full percentiles are in `results.md`:

| Request | n | p50 | p99 |
| --- | --- | --- | --- |
| `GET /style.css`, a static asset that runs no Worker code | 90 | 6.87 | 17.94 |
| `GET /v1/policy` (edge only) | 90 | 8.31 | 23.21 |
| `GET /v1/changes`, cache hit | 120 | 11.32 | 17.76 |
| `GET /v1/posts`, cache hit | 120 | 14.00 | 19.94 |
| `GET /v1/changes`, cache miss | 60 | 23.72 | 35.92 |
| `GET /v1/posts`, cache miss | 60 | 37.36 | 56.20 |

A hit costs about the same local CPU as an edge-only route plus the two cache lookups; a miss adds the object crossing and the cache write. As in the earlier note, whole-process CPU includes the local runtime's own work, so these figures do not show that the provider's 10 ms per-request limit is met or exceeded.

## What this does not show

- The provider's Cache API runs per colo. A local runtime has one cache, so this does not measure how many colos a reader can spread misses across.
- Cache hits are still Worker requests and count toward the 100,000 daily Worker requests.
- Nothing here was deployed. The behavior is live only after a deployment record says so.
