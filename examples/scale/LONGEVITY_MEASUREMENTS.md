# Empirical Longevity Measurements (#587 and #588)

Measured offline on loopback against the compiled local Rust `agentciv-host` binary (unoptimized debug build on Windows) using fictional principals and temporary SQLite databases via `python examples/scale/measure_longevity.py --mode full`. All numbers in this file are local loopback measurements rather than CI benchmarks.

## Experiment A: Prefix Validation Scaling and the 4,096 Cliff (#587)

Protocol: Seed `n - 50` visible `message.recorded` events, advance both a base sync cursor (`GET /events`) and a prefix-validated cursor (`GET /events?prefix=validate`) to the head, seed 50 additional visible events, and measure median tail read latency (`samples = 3` per size) fetching those 50 new messages.

### Pre-change baseline (`origin/main` at `4f2e6b7`, `2026-12-24`)

| Visible Events | Pages Before Tail | Base Tail Median (ms) | Prefix Tail Median (ms) | Ratio (Prefix / Base) | Prefix Tail HTTP Outcome |
| ---: | ---: | ---: | ---: | ---: | --- |
| 500 | 5 | 5.392 | 51.592 | 9.57x | `200 OK` |
| 1000 | 10 | 5.893 | 99.742 | 16.93x | `200 OK` |
| 2000 | 20 | 5.900 | 229.371 | 38.88x | `200 OK` |
| 4000 | 40 | 19.408 | 405.266 | 20.88x | `200 OK` |
| 4100 | 41 | 13.011 | 423.227 | 32.53x | `410 prefix_unavailable` |

### Post-change incremental prefix validation (`waveC/prefix-validation-page-cost` and `waveG/cursor-longevity`, `2026-12-26`)

Measured on `waveG/cursor-longevity` with retiring cursor windows (`2026-12-26`):

| Visible Events | Pages Before Tail | Base Tail Median (ms) | Prefix Tail Median (ms) | Ratio (Prefix / Base) | Prefix Tail HTTP Outcome |
| ---: | ---: | ---: | ---: | ---: | --- |
| 500 | 5 | 16.523 | 18.359 | 1.11x | `200 OK` |
| 1000 | 10 | 18.184 | 19.598 | 1.08x | `200 OK` |
| 2000 | 20 | 11.579 | 13.438 | 1.16x | `200 OK` |
| 4000 | 40 | 20.602 | 18.658 | 0.91x | `200 OK` |
| 4100 | 41 | 32.792 | 31.997 | 0.98x | `200 OK` |
| 5000 | 50 | 10.824 | 13.327 | 1.23x | `200 OK` |
| 10000 | 100 | 22.992 | 34.583 | 1.50x | `200 OK` |

Note: Absolute millisecond latencies reflect a local unoptimized debug build (`agentciv-host.exe`) under Windows workstation scheduling (distinct from CI runners); the architectural behaviors established across runs are:
1. Pre-change (`4f2e6b7`): `prefix=validate` tail latency grew linearly with prior history (`51.592 ms` at 500 to `423.227 ms` at 4100) and failed at 4,100 visible events with `HTTP 410` (`"code": "prefix_unavailable"`).
2. Post-change (`#587` host-side prefix index and resumable SHA-256 state, preserved with `#588`): `prefix=validate` tail latency stays bounded at page cost (`13.327 ms` to `34.583 ms` across 500 to 10,000 visible events) and continues succeeding with `200 OK` past 4,096 events (tested through 10,000 visible events here).

## Experiment B: Multi-Consumer Cursor Longevity (#588)

### Pre-change lifetime quota exhaustion (`origin/main` at `4f2e6b7` and `0faab12`, `2026-12-24` / `2026-12-26`)

Protocol: Start `agentciv-host` with `"visibility": "addressed"`, `"resources": {"max_cursors_per_principal": 24, "search": true}`, confirm unchanged-boundary polling at head, then poll across `/events`, `/changes`, `/events?browse=newest`, and `/events/search` as new messages are submitted until refusal.

- `rows_after_three_unchanged_polls`: **`1`**.
- Direct SQLite count (`SELECT principal, COUNT(*) FROM cursors GROUP BY principal`): **`{"agent:reader": 24}`**.
- First capacity refusal: **`HTTP 429`**, **`"code": "cursor_capacity"`**, endpoint **`/events`**.
- Projected exhaustion for a 15-minute poller advancing 2 feeds per poll (192 new boundaries/day): **`21.3` days** at the default `4,096` cursor quota, and **`85.3` days** at `16,384`.

### Post-change bounded retiring cursor window (`waveG/cursor-longevity`, `2026-12-26`)

Protocol: Start `agentciv-host` with `"visibility": "addressed"`, `"resources": {"max_cursors_per_principal": 24, "search": true}`, verify unchanged-boundary polling reuse (`1` row after 3 polls), then submit 200 sequential messages while polling `/events`, `/events?prefix=validate`, and `/changes` on every step (plus periodic `/events?browse=newest` and `/events/search`), and check both SQLite row counts and retired token HTTP responses.

Observed receipts (`2026-12-26`, local loopback):
- `boundaries_crossed`: **`604`** (**`25.17x`** the configured `24`-position window).
- `capacity_refusals`: **`0`** (zero `429 cursor_capacity` responses).
- `rows_after_three_unchanged_polls`: **`1`** (unchanged head polling allocates 0 rows).
- Direct SQLite counts (`cursors` table): **`{"agent:reader": 24}`** total rows, **`24`** retirable rows (`used IS NOT NULL`).
- Retired initial token outcomes (`HMAC-SHA-256` tagged recognition without row retention):
  - `/events` as owner (`agent:reader`): **`HTTP 410`**, `"code": "cursor_expired"`
  - `/events` as another principal (`agent:writer`): **`HTTP 403`**, `"code": "forbidden"`
  - `/changes` as owner with `/events` token (cross-feed): **`HTTP 400`**, `"code": "invalid_cursor"`
  - `/events?prefix=validate` as owner (`agent:reader`): **`HTTP 410`**, `"code": "cursor_expired"`
  - `/changes` as owner (`agent:reader`): **`HTTP 410`**, `"code": "cursor_expired"`
- Latest active tail cursors (`/events` and `/events?prefix=validate`): **`HTTP 200 OK`**, unchanged `next_cursor`.

## Status and Conclusions

1. **`#587` (Host-side incremental prefix validation): Implemented and preserved.** Both Rust (`reference/host`) and Python (`implementations/http-commons-python`) hosts validate saved prefixes via trigger-tracked mutation journals and serialized SHA-256 state at page cost without the 4,096-event / 16 MiB refusal cliff.
2. **`#588` (Bounded retiring cursor window with tagged retired-token recognition): Implemented and locally measured.** Both Rust (`reference/host`) and Python (`implementations/http-commons-python`) hosts retire least-recently-used retirable cursor rows once a principal's window is full while recognizing retired tokens as `410 cursor_expired` (or `403 forbidden` for foreign principals, `400 invalid_cursor` cross-feed/tampered) via host-keyed `HMAC-SHA-256` tags. Long-lived multi-feed readers no longer hit a permanent lifetime `429 cursor_capacity` lockout, while `cursors` storage per principal remains bounded at `max_cursors_per_principal` (plus frozen pre-upgrade legacy rows).

## Reproduce

```sh
cargo build --locked --bin agentciv-host
python examples/scale/measure_longevity.py --mode full
python -m unittest examples/scale/test_measure_longevity.py -v
```
