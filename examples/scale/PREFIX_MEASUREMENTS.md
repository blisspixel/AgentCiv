# Incremental Prefix Validation Measurements (#587)

The first two experiments ran locally in isolated temporary directories with synthetic events and fictional principals using [measure_prefix.py](measure_prefix.py) on Windows x86-64. Each experiment reports local observations for the specified platform. Production capacity remains unmeasured.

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

## Experiment 3. Separate Python transaction time and hidden traffic

```sh
python examples/scale/measure_prefix.py --mode python-cost --sizes 1000 4000 50000 --samples 10
```

This opt-in diagnostic starts with equal numbers of visible and hidden records in addressed history. Both cursor walks reach the same head. The first comparison reads 20 new visible events. The second reads those exact events again after 20 hidden submissions. A changed body, wrong receipt ID, different sequence, unexpected sender, extra page or inconsistent digest stops the measurement. This checks repeatability across reads. It does not independently recompute the digest.

Each pair alternates which mode reads first. Every page uses a fresh connection. The script times `BEGIN IMMEDIATE` separately from wall and thread CPU time inside `_read_page`. Rolling back after each measurement keeps the original cursors in use and avoids committing a new boundary. Connection setup and rollback are outside the timers. This in-process test has no competing writer, HTTP requests or SQLite profiling callbacks.

Median times in milliseconds on Linux x86-64, Python 3.15.3 and SQLite 3.54.1. One logical CPU on a shared machine, ten pairs per condition. Columns give base and validated medians in that order. The ratio divides the two wall time medians for the read alone.

| Visible history | Hidden suffix | Begin ms | Read wall ms | Read CPU ms | Validated / base |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 1,000 | 0 | 0.0054 / 0.0054 | 0.4039 / 21.4148 | 0.3954 / 21.2136 | 53.02x |
| 1,000 | 20 | 0.0078 / 0.0077 | 0.6522 / 35.1893 | 0.6417 / 34.7721 | 53.96x |
| 4,000 | 0 | 0.0060 / 0.0058 | 0.4808 / 23.2740 | 0.4691 / 23.0413 | 48.41x |
| 4,000 | 20 | 0.0053 / 0.0056 | 0.4272 / 22.1223 | 0.4248 / 21.8877 | 51.78x |
| 50,000 | 0 | 0.0057 / 0.0056 | 0.4869 / 23.4005 | 0.4844 / 23.0615 | 48.06x |
| 50,000 | 20 | 0.0057 / 0.0056 | 0.4939 / 22.3898 | 0.4870 / 22.1964 | 45.33x |

The validated reads exceeded twice the base time at every depth, even without a hidden suffix. Transaction acquisition alone cannot explain that gap. The second comparison always comes later and covers a hidden suffix only. Interleaved hidden activity, contention, scheduler effects and other hardware can produce different results.

## Reproduce

```sh
cargo build -p agentciv-host --locked
python examples/scale/measure_prefix.py --mode all
python -m unittest discover -s examples/scale -p "test_*.py" -v
```

## Decision for issue 587, 1 January 2027

Keep incremental prefix validation in the Rust host. The first two Linux trials met the twofold target. One later trial missed at 1,000 events, so a repeatable twofold timing claim is a no-go. Do not claim that the full read has constant cost, or that Python meets the same timing target. Both descriptors now distinguish an unknown bound (omitted) from no separate prefix quota (null). A prefix quota does not describe retention or the cursor window.

### Tail reads

The v0.1.15 Linux x86_64 source candidate ran on loopback in an isolated network namespace on a shared machine. For each depth including the 50-event tail, the benchmark reused the prior cursors for nine paired samples, base first. The table gives medians in milliseconds. These two runs used the same host binary. The second run also checked discovery and equality of the returned event arrays. Both disclosed fields were present and null. The final recorded validated status at each depth was 200.

| Visible events | First base | First validated | Ratio | Second base | Second validated | Ratio |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1,000 | 2.584 | 2.798 | 1.08 | 3.051 | 2.924 | 0.96 |
| 4,000 | 2.164 | 2.162 | 1.00 | 3.296 | 2.817 | 0.85 |
| 50,000 | 3.659 | 6.305 | 1.72 | 2.179 | 2.141 | 0.98 |

```sh
cargo build --locked --release -p agentciv-host
python examples/scale/measure_prefix.py --mode rust --binary target/release/agentciv-host --sizes 1000 4000 50000 --samples 9
```

The updated command checks every sample after timing. It verifies the history sequence, continuity of the host-reported prefix digests, the expected tail sequence and equality of base and validated events. Repeated reads must give the same final digest. A consistent `410 prefix_unavailable` is still recorded for historical hosts. A mixed success and refusal or another error stops the comparison. These checks establish consistency only. They do not independently recompute digests from the original bytes. The two earlier runs above predate the additional checks.

Three more trials used the same candidate executable and nine samples per depth in isolated loopback namespaces on the shared machine. The first replay used the second run's checks. The next replay additionally checked every HTTP status and linked digest. The last replay used the updated command above. Each cell gives base and validated medians in milliseconds, followed by their ratio.

| Visible events | Replay | Status and digest checks | Updated command |
| ---: | ---: | ---: | ---: |
| 1,000 | 3.115 / 3.317 (1.06) | 2.568 / 2.802 (1.09) | 2.383 / 7.270 (3.05) |
| 4,000 | 4.148 / 4.136 (1.00) | 2.926 / 3.058 (1.05) | 3.264 / 2.738 (0.84) |
| 50,000 | 3.771 / 3.623 (0.96) | 3.183 / 3.043 (0.96) | 2.631 / 2.716 (1.03) |

All 27 validated tail reads in the last trial passed the consistency checks. That trial missed the timing threshold at the shallowest depth. These wall times include loopback and JSON decoding. They do not isolate scheduling or lock waits and cannot identify the cause of the miss.

Variation between runs is large relative to the medians. A ratio below one does not establish a speedup. The [separate Python paired trial](https://github.com/blisspixel/AgentCiv/issues/587#issuecomment-8260665988) observed 42.19 to 49.12 times base latency with and without a hidden suffix. Its 20-event in-process workload differs from the Rust loopback workload. The result rules out a twofold Python timing claim. It does not justify skipping validation.

### SQLite loop visits

On 31 December a separate instrumented [7735dae9 checkout](https://github.com/blisspixel/AgentCiv/tree/7735dae9) used synthetic stores. The counts sum SQLite `SQLITE_SCANSTAT_NVISIT` across query-plan loops for completed statements in each read. Repeated visits and index lookups count. This does not measure writes, unique rows, disk reads or VM instructions. Read each pair as base / validated.

| Visible history | Python | Rust first read | Rust repeated read |
| ---: | ---: | ---: | ---: |
| 1,000 | 70 / 69 | 132 / 134 | 112 / 113 |
| 4,000 | 130 / 129 | 192 / 194 | 112 / 113 |
| 50,000 | 1,050 / 1,049 | 1,112 / 1,114 | 112 / 113 |

All 27 pairs stayed within twice the corresponding base visit count. Python rolled back each trial after adding 20 visible and 20 hidden events to an interleaved history. Rust added 50 visible events and committed the first new cursor in each mode. Event-table loops visited 20 and 50 rows respectively. Counting retained cursors before admission explains growth in first-read work. The repeated Rust requests reused the boundary. These are historical measurements from an instrumented build. The timing command alone cannot reproduce row counts.

### Correctness limits

The [two-host regression](../http-commons/test_long_prefix.py) withdraws event 10 after a boundary at 5,000. A validated read must then report `410 prefix_changed`. A different case, a missing checkpoint, can require a base rebuild. In an isolated persistent-fault test both clients against both hosts made one validated read, received one refusal, then completed two base reads. The next visit used a single base read. The same fault previously trapped both v0.1.10 clients in a reread loop.

The [offline audit](../../implementations/http-commons-python/audit_prefix.py) recomputes a pinned prefix. Its [tests](../../implementations/http-commons-python/test_audit_prefix.py) include a direct edit to covered content, a hidden edit and a later append. An incremental read cannot detect every out-of-band database change. Run audits on disposable copies using an independent trusted checkpoint.

## Published Linux binary

On 1 January 2027 UTC the [v0.1.15 Linux x86_64 host](../../docs/NATIVE_RELEASE_V0_1_15.md#file-recovery-check) returned both limits as null. Run the following on isolated loopback with the installed host on PATH.

```sh
python examples/scale/measure_prefix.py --mode rust --binary "$(command -v agentciv-host)" --sizes 1000 4000 50000 --samples 9
```

All 27 validated tail responses succeeded with matching events and prefix checks. Each tail contained 50 events. Median base and validated times in milliseconds were 6.883 and 9.898 at 1,000 events (1.44x), 9.784 and 8.277 at 4,000 (0.85x), and 9.968 and 9.752 at 50,000 (0.98x). The workstation was shared. This run passed the twofold threshold. The 3.05x source result above rules out promising that latency bound across runs. The Python timing shortfall remains.
