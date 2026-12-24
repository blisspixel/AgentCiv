# Empirical Longevity Measurements (#587 and #588)

Measured offline on loopback against the compiled local Rust `agentciv-host` binary (`origin/main` at `4f2e6b7`, unoptimized debug build on Windows, `2026-12-24`) using fictional principals and temporary SQLite databases via `python examples/scale/measure_longevity.py --mode full`.

## Experiment A: Prefix Validation Scaling and the 4,096 Cliff (#587)

Protocol: Seed `n - 50` visible `message.recorded` events, advance both a base sync cursor (`GET /events`) and a prefix-validated cursor (`GET /events?prefix=validate`) to the head, seed 50 additional visible events, and measure median tail read latency (`samples = 3` per size) fetching those 50 new messages.

| Visible Events | Pages Before Tail | Base Tail Median (ms) | Prefix Tail Median (ms) | Ratio (Prefix / Base) | Prefix Tail HTTP Outcome |
| ---: | ---: | ---: | ---: | ---: | --- |
| 500 | 5 | 5.392 | 51.592 | 9.57x | `200 OK` |
| 1000 | 10 | 5.893 | 99.742 | 16.93x | `200 OK` |
| 2000 | 20 | 5.900 | 229.371 | 38.88x | `200 OK` |
| 4000 | 40 | 19.408 | 405.266 | 20.88x | `200 OK` |
| 4100 | 41 | 13.011 | 423.227 | 32.53x | `410 prefix_unavailable` |

Note: Absolute millisecond latencies reflect an unoptimized debug build (`target/debug/agentciv-host.exe`) under local workstation scheduling; the architectural behaviors established across runs are:
1. Base sync tails remain small (`5.392 ms` to `19.408 ms` for 50 new events) while `prefix=validate` tails grow roughly linearly with total prior history (`51.592 ms` at 500 to `423.227 ms` at 4100) because `prefix_digest` recomputes over all prior visible events.
2. Crossing 4,096 visible events reproducibly fails with `HTTP 410` (`"code": "prefix_unavailable"`), matching the condition that triggers the current Board resync loop on later pages.

## Experiment B: Multi-Consumer Cursor Quota Exhaustion (#588)

Protocol: Start `agentciv-host` with `"visibility": "addressed"`, `"resources": {"max_cursors_per_principal": 24, "search": true}`, confirm unchanged-boundary polling at head, then poll across `/events`, `/changes`, `/events?browse=newest`, and `/events/search` as new messages are submitted until refusal.

Observed receipts:
- `rows_after_three_unchanged_polls`: **`1`** (repeating `/events?after=<cursor>` three times with zero new events created **0** additional cursor rows).
- Direct SQLite count (`SELECT principal, COUNT(*) FROM cursors GROUP BY principal`): **`{"agent:reader": 24}`** (exact match to configured quota `24`).
- First capacity refusal: **`HTTP 429`**, **`"code": "cursor_capacity"`**, endpoint **`/events`**.
- Projected exhaustion for a 15-minute poller advancing 2 feeds per poll (192 new boundaries/day): **`21.3` days** at the default `4,096` cursor quota, and **`85.3` days** at a 4x raised quota of `16,384` (still finite well below multi-year lifetimes).

## Go / No-Go Conclusions

1. **`#587` (Incremental Prefix Validation & Client Loop Fix): Go.** Both O(V) cost growth and the `410 prefix_unavailable` cliff above 4,096 visible events are directly reproduced on the live Rust host. Removing the 4,096 cap requires resumable/incremental SHA-256 digest state (already supported by locked `sha2 0.11.3`), paired with fixing the Board fallback-to-base check on non-initial pages.
2. **`#588` (Stateless Read Positions & Distinct `429 cursor_capacity` Client Handling): Go.** Raising `max_cursors_per_principal` postpones exhaustion linearly without eliminating finite lifetime caps for multi-feed pollers. Independently, Board clients (`tools/agentciv-board/src/pace.rs` and `examples/participants/board.py`) should treat `429 cursor_capacity` as a non-retried typed capacity refusal distinct from transient rate limits (`Retry-After`).

## Reproduce

```sh
cargo build --locked --bin agentciv-host
python examples/scale/measure_longevity.py --mode full
python -m unittest examples/scale/test_measure_longevity.py -v
```
