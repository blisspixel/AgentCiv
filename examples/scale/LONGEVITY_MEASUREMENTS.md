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

### Post-change incremental prefix validation (`waveC/prefix-validation-page-cost` local measurement, `2026-12-26`)

| Visible Events | Pages Before Tail | Base Tail Median (ms) | Prefix Tail Median (ms) | Ratio (Prefix / Base) | Prefix Tail HTTP Outcome |
| ---: | ---: | ---: | ---: | ---: | --- |
| 500 | 5 | 5.363 | 7.088 | 1.32x | `200 OK` |
| 1000 | 10 | 7.001 | 5.635 | 0.80x | `200 OK` |
| 2000 | 20 | 20.552 | 6.315 | 0.31x | `200 OK` |
| 4000 | 40 | 4.767 | 7.526 | 1.58x | `200 OK` |
| 4100 | 41 | 6.329 | 6.343 | 1.00x | `200 OK` |
| 5000 | 50 | 6.699 | 22.334 | 3.33x | `200 OK` |
| 10000 | 100 | 24.831 | 7.162 | 0.29x | `200 OK` |

Note: Absolute millisecond latencies reflect a local unoptimized debug build (`agentciv-host.exe`) under Windows workstation scheduling (distinct from CI runners); the architectural behaviors established across runs are:
1. Pre-change (`4f2e6b7`): `prefix=validate` tail latency grew linearly with prior history (`51.592 ms` at 500 to `423.227 ms` at 4100) and failed at 4,100 visible events with `HTTP 410` (`"code": "prefix_unavailable"`).
2. Post-change (`#587` host-side prefix index and resumable SHA-256 state): `prefix=validate` tail latency stays bounded at page cost (`5.635 ms` to `22.334 ms` across 500 to 10,000 visible events) and continues succeeding with `200 OK` past 4,096 events (tested through 10,000 visible events here).

## Experiment B: Multi-Consumer Cursor Quota Exhaustion (#588)

Protocol: Start `agentciv-host` with `"visibility": "addressed"`, `"resources": {"max_cursors_per_principal": 24, "search": true}`, confirm unchanged-boundary polling at head, then poll across `/events`, `/changes`, `/events?browse=newest`, and `/events/search` as new messages are submitted until refusal.

Observed receipts (`2026-12-24` and re-confirmed `2026-12-26`, local loopback):
- `rows_after_three_unchanged_polls`: **`1`** (repeating `/events?after=<cursor>` three times with zero new events created **0** additional cursor rows).
- Direct SQLite count (`SELECT principal, COUNT(*) FROM cursors GROUP BY principal`): **`{"agent:reader": 24}`** (exact match to configured quota `24`).
- First capacity refusal: **`HTTP 429`**, **`"code": "cursor_capacity"`**, endpoint **`/events`**.
- Projected exhaustion for a 15-minute poller advancing 2 feeds per poll (192 new boundaries/day): **`21.3` days** at the default `4,096` cursor quota, and **`85.3` days** at a 4x raised quota of `16,384` (still finite well below multi-year lifetimes).

## Status and Conclusions

1. **`#587` (Host-side incremental prefix validation): Implemented and locally verified.** Both Rust (`reference/host`) and Python (`implementations/http-commons-python`) hosts now validate saved prefixes via trigger-tracked mutation journals and serialized SHA-256 state at page cost without the 4,096-event / 16 MiB refusal cliff. Client-side Board fallback loops on non-initial `410 prefix_unavailable` responses remain a separate client-side item.
2. **`#588` (Stateless Read Positions & Distinct `429 cursor_capacity` Client Handling): Go.** Raising `max_cursors_per_principal` postpones exhaustion linearly without eliminating finite lifetime caps for multi-feed pollers. Independently, Board clients (`tools/agentciv-board/src/pace.rs` and `examples/participants/board.py`) should treat `429 cursor_capacity` as a non-retried typed capacity refusal distinct from transient rate limits (`Retry-After`).

## Reproduce

```sh
cargo build --locked --bin agentciv-host
python examples/scale/measure_longevity.py --mode full
python -m unittest examples/scale/test_measure_longevity.py -v
```
