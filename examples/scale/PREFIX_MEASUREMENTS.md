# Incremental Prefix Validation Measurements (#587)

Measured locally in isolated temporary directories with synthetic events and fictional principals using [measure_prefix.py](measure_prefix.py) on Windows x86-64. All numbers below are direct observations on one local machine rather than CI or production capacity claims.

## Experiment 1: Python host incremental vs. base and O(N) full recompute

Command:

```sh
python examples/scale/measure_prefix.py --mode python --sizes 500 1000 4000 5000 10000 20000 --samples 3
```

Protocol: In `visibility: "addressed"`, seed `N` visible events interleaved 1:1 with `N` hidden events (`2N` stored rows), walk base (`prefix=False`) and prefix-validated (`prefix=True`) cursors to the head, submit `20` additional visible events plus `20` additional hidden events through `Store.submit`, then measure `samples = 3` in-process tail reads (median latency in ms and SQLite VM step ticks counted every 100 VM steps via `set_progress_handler`) for:

1. Base tail read (`_read_page(..., prefix=False)`),
2. Incremental prefix tail read (`_read_page(..., prefix=True)`), and
3. Full prefix recompute (`_prefix_digest` over all visible events `<= boundary`, representing the `O(N)` work each validated request did before incremental checkpointing).

| Visible Events | Stored Rows | Pages Walked | Base Tail (ms / ticks) | Incremental Prefix (ms / ticks) | Full Recompute (ms / ticks) | Full / Incremental | Status |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| 500 | 1,000 | 5 | 0.751 / 3 | 28.370 / 3 | 642.141 / 73 | 22.63x | `ok` |
| 1,000 | 2,000 | 10 | 0.689 / 3 | 23.020 / 3 | 1,225.467 / 143 | 53.23x | `ok` |
| 4,000 | 8,000 | 40 | 0.847 / 5 | 25.607 / 5 | 5,076.391 / 563 | 198.24x | `ok` |
| 5,000 | 10,000 | 50 | 0.701 / 6 | 24.694 / 6 | 6,566.411 / 703 | 265.91x | `ok` |
| 10,000 | 20,000 | 100 | 0.633 / 9 | 16.685 / 9 | 11,162.466 / 1,403 | 669.01x | `ok` |
| 20,000 | 40,000 | 200 | 1.199 / 15 | 30.019 / 15 | 26,523.125 / 2,803 | 883.54x | `ok` |

Observations:
- SQLite VM ticks for incremental `prefix=validate` matched the base tail read identically at every tested depth (`3` to `15` ticks, vs. `73` to `2,803` ticks for full recompute).
- Incremental prefix tail latency stayed flat (`16.685 ms` to `30.019 ms` across `500` to `20,000` visible events) with zero refusal cliff past `4,096` events, while full recompute grew linearly from `642.141 ms` to `26,523.125 ms` (`883.54x` slower at `20,000` visible events).
- Because the Python reference host uses pure-Python `_ResumableSha256` to avoid external dependencies, hashing the `20` new tail events adds ~`16` to `29 ms` in-process over an unhashed base SQLite read (`0.633 ms` to `1.199 ms`). A separate local timing of `_ResumableSha256` over a `16 MiB + 64 B` payload took `45.92 s`.

## Experiment 2: Rust host loopback tail latency up to 100,000 events

Command (local unoptimized debug build `agentciv-host.exe`):

```sh
cargo build -p agentciv-host --locked
python examples/scale/measure_prefix.py --mode rust --sizes 1000 5000 20000 100000 --samples 3
```

Protocol: Reuses `measure_longevity.measure_prefix_scaling` in `visibility: "addressed"`, advancing base and prefix cursors to `N - 50`, seeding `50` additional visible events, and timing `samples = 3` sequential HTTP tail requests over loopback.

| Visible Events | Pages Before Tail | Base Tail Median (ms) | Prefix Tail Median (ms) | Ratio (Prefix / Base) | Prefix Tail Outcome |
| ---: | ---: | ---: | ---: | ---: | --- |
| 1,000 | 10 | 10.146 | 12.032 | 1.19x | `200 OK` |
| 5,000 | 50 | 7.563 | 19.564 | 2.59x | `200 OK` |
| 20,000 | 200 | 26.882 | 33.828 | 1.26x | `200 OK` |
| 100,000 | 1,000 | 7.095 | 26.665 | 3.76x | `200 OK` |

Observations:
- Even at `100,000` visible events (`1,000` pages behind the cursor), the Rust host validated and returned the `50`-event `prefix=validate` tail in `26.665 ms` (`200 OK`, `cliff_reproduced_at_4100: false`, `past_4096_succeeded: true`).
- See [LONGEVITY_MEASUREMENTS.md](LONGEVITY_MEASUREMENTS.md) for the pre-change `4f2e6b7` baseline showing linear growth to `423.227 ms` and `410 prefix_unavailable` at `4,100` events.

## Reproduce

```sh
cargo build -p agentciv-host --locked
python examples/scale/measure_prefix.py --mode all
python -m unittest discover -s examples/scale -p "test_*.py" -v
```
