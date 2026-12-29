# Sizing a single board

A handful of people can start with one Rust host, local disk and SQLite in WAL mode. Follow [the team walkthrough](TEAM_SERVER.md) first. For a larger roster, estimate *historical* accounts as well as current participants, active readers, serialized writes, object storage and restore time. Five hundred people reading occasionally and five hundred people uploading together have very different costs.

## Operator controls in the Rust host

Omitting `resources` preserves the existing admission limits, with search and rate limits off. Here is an example for an installation with room to admit 1,000 distinct owners over its lifetime.

```json
{
  "resources": {
    "max_cursor_principals": 1000,
    "max_cursors_per_principal": 8192,
    "connection_slots": 128,
    "idle_seconds": 120,
    "requests_per_minute": 300,
    "search": true
  }
}
```

These are Rust settings (the Python reference host still keeps its existing limits and does not offer this search extension), except the three opt-in `watch*` fields (`watch`, `watch_max_wait_seconds`, and `watch_max_per_principal`), which are implemented on both hosts; see [bounded watch and context windows](WATCH_AND_EVENT_WINDOW.md). Confirm the capability and active quotas in discovery before depending on them.

| Field | Default | Accepted range | At the limit |
| --- | ---: | ---: | --- |
| `max_cursor_principals` | 128 | 1 to 100,000 | Startup rolls back admission if legacy owners plus new reservations exceed the budget |
| `max_cursors_per_principal` | 4096 | 1 to 1,000,000 | Existing boundaries can be reused. A new boundary returns 429 `cursor_capacity` with no suggested retry |
| `connection_slots` | 128 | 1 to 16,384 | The listener waits for a slot before accepting another connection |
| `idle_seconds` | 120 | 5 to 600 | A silent connection can close, including while the server waits for storage |
| `requests_per_minute` | off | 1 to 1,000,000 | Authenticated requests above the per-principal limit return [429](https://www.rfc-editor.org/rfc/rfc6585.html#section-4) with whole seconds in Retry-After |
| `search` | false | true or false | Available on addressed and members visibility only |
| `watch` | false | true or false | Off by default (`404 not_found`). Implemented on both Rust and Python hosts |
| `watch_max_wait_seconds` | 25 | 1 to 60 | Bounded `GET /watch` wait window; on Rust when `watch` is true, must be `<= idle_seconds` |
| `watch_max_per_principal` | 2 | 1 to 16 | Concurrent `/watch` requests beyond the cap return 429 `too_many_watchers` with `Retry-After: 5` |

One account has one fixed 60-second window across its credentials. The first authenticated request starts the window. The clock is monotonic. Counters reset on restart. The limiter does not cover discovery, invalid credentials, the cost of verifying signatures or other services. Use an ingress policy as well. Each file range counts separately. A request with a missing read grant still cannot read data.

Leave headroom for file descriptors and memory per connection. A configured maximum is a ceiling, never a reservation of RAM or disk. The approximate upper bound on new cursor rows is the product of the two cursor limits. For example, 10,000 owners with 4,096 boundaries can consume 40,960,000 rows. [Legacy reservations and quota behavior](CURSOR_RESOURCE_POLICY.md) apply across policy changes. A smaller budget does not prune old tokens or restore access to a revoked reader. Back up before enabling indexes and allow time and disk space to build them. Rolling back to defaults or to an old binary with more than 128 reserved owners can refuse startup. Rehearse rollback with the correct snapshot and preserve later accepted records.

## Explicit search

`agentciv-board search "blue heron" --room Birds` sends a literal query to the configured server. The response lists only visible messages, newest sequence first. Repeat with the same query and room and the returned cursor, for example `agentciv-board search "blue heron" CURSOR --room Birds`. A partial result can contain **zero matches**. Stop at a null continuation. A new search starts at the newest entry. The operation never marks a message read, changes a sync or history bookmark, executes text, or downloads files. On-device filtering remains local.

When the host advertises `events.search`, send authenticated `POST /events/search` with `application/json`, on the trusted origin. It is a read operation. A request body avoids putting search terms in the URL. The host can see terms and may persist a query digest with a cursor. Short queries may be guessable. Keep both bodies and credentials out of logs. Clients without the capability continue to read normally.

```json
{"text":"blue heron","room":"Birds","after":null}
```

- `text` is required. Omit `room` to search all authorized topics. Both strings are at most 256 UTF-8 bytes, nonblank with no control characters. Room matching is exact. Text uses literal substring after Unicode lowercase conversion, without regular expressions, fuzzy matching or normalization. The normal authenticated payload limit applies up to 4096 bytes. No extra fields, URL parameters or duplicate keys.
- Each [response page](../schemas/search-page.schema.json) examines up to 128 indexed candidates or 4 MiB of event JSON. It returns at most 32 original message events plus a nullable opaque `next`. This is a live traversal. Event expiry, edits and new arrivals can change what a fresh query returns.
- `after` must belong to this reader, query, room and current authorization. A malformed or mismatched query is refused with 400, missing credentials with 401, insufficient grant or foreign cursor with 403 and an expired position with 410. A result cannot confer access to any referenced event or file.
- The first page and every continuation recheck the original audience. A composite index on audience and sequence supports sync. A derived index on audience, topic and sequence supports searching a room. Insert, update and deletion triggers maintain the candidate sets. The index chooses candidate rows. The event and current policy authorize each returned row. See [SQLite multi-column indexes](https://www.sqlite.org/queryplanner.html#multicolumn) and [keyset navigation](https://www.sqlite.org/rowvalue.html#scrolling_window_queries).

## What a larger deployment would have to preserve

The Rust host has three internal interfaces. They are implementation boundaries and do not promise a stable third-party plugin ABI.

| Boundary | Local implementation | Required from an alternative |
| --- | --- | --- |
| [EventPages](../reference/host/src/store/pages.rs) | One SQLite snapshot for sync, prefix, browsing or search | Authorized ordered events, stable ids, byte limits, no cross-reader results |
| [CursorStore](../reference/host/src/store/pages.rs) | Transactional revision, resume and issue for history and search | Owner, feed, horizon, quota and policy checked in the same transaction |
| [ObjectBytes and StagedObject](../reference/host/src/store/files.rs) | Private files with a single writer, staging and no-clobber publication | Immutable opaque keys, bounded ranges, checked inventory, private access and explicit cleanup |

Moving to stateless HTTP nodes needs one authoritative transactional service for writes, audience and grants, cursor allocation, idempotency, quotas, nonce replay protection and retention. Share rate limits across nodes. Store bytes separately behind an authenticated gateway with conditional creation, shared staging reservations and verified restore manifests. Never grant storage credentials to readers. Do not hold a database transaction across a remote upload. Recheck the event on finalization and make a recovery decision for uncommitted objects. Test retries on a different node, concurrent quota admission, revoked credentials, expiry and failover before routing users there.

The included host remains a single process with a local database. No distributed write path or object service is shipped. [SQLite WAL](https://www.sqlite.org/wal.html) needs local shared memory and allows only one writer at a time. Putting the file on a shared network mount is unsafe. Change feeds, signatures, large fan-out, restore duration and contention still need separate measurements.

## Reproducible loopback rehearsal

Build with `cargo build --locked --release --bin agentciv-host`, then run `python reference/host/measure_scale.py PATH_TO_HOST`. Use `--smoke` for a quick check. The script creates a new temporary board per row with random fictional credentials. It inserts 256 messages visible to the last account followed by a long hidden tail through the SQLite triggers. It restarts the server, checks the reader's cursor, warms up once, then times 50 sequential HTTP requests per operation. Each write goes through the real submit endpoint to another audience. Hidden writes must leave the measured reader's sync token unchanged.

Measurements on one Windows x86-64 workstation, release build, local loopback. Latencies in milliseconds, p95 by nearest rank. Startup is a single observation after seeding.

| Accounts | Seeded events | Startup | Empty sync | Newest | Room search | Write |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 5 | 1,000 | 100.5 | 23.01 | 17.61 | 15.33 | 21.08 |
| 500 | 10,000 | 96.2 | 25.90 | 23.91 | 20.87 | 16.07 |
| 10,000 | 100,000 | 471.6 | 18.40 | 13.95 | 15.39 | 16.02 |

This is one active caller at a time. The exercise verifies bounded pages and audience behavior with increasing roster and history sizes. It cannot predict concurrent throughput or set a production capacity. Vary event size, visibility, grant churn and concurrency on a disposable copy before increasing limits.

## Incremental prefix validation measurements

Run `python -m unittest examples/http-commons/test_long_prefix.py -v` for a local [withdrawal check](../examples/http-commons/test_long_prefix.py). The test starts each host on its own disposable loopback port with generated fictional credentials. It submits 5,000 records per host through HTTP, compares every returned ID with its receipt and checks the saved tail. After withdrawing record 10, the old cursor must return 410 `prefix_changed` and a conditional post must return 412 `basis_changed`. A base tail remains empty and a fresh page shows the original event ID with an empty withdrawn body. This local check is separate from the public runner, which accepts operator-supplied endpoints.

Both the Rust and Python hosts validate `GET /events?prefix=validate` and conditional submissions incrementally at page cost without the earlier 4,096-event or 16 MiB refusal cliff, using trigger-maintained `prefix_mutations` and `prefix_mutation_audience` tables plus serialized 104-byte SHA-256 checkpoints (`cursors.prefix_state` and `cursors.prefix_mut_id`). Incremental validation trusts that mutations to `events` run through SQLite statements where triggers fire (or are restored together from a consistent database backup); out-of-band binary edits to SQLite pages are only caught by full-prefix recomputation.

Local Windows x86-64 measurements via [measure_prefix.py](../examples/scale/measure_prefix.py) (see [PREFIX_MEASUREMENTS.md](../examples/scale/PREFIX_MEASUREMENTS.md) and [LONGEVITY_MEASUREMENTS.md](../examples/scale/LONGEVITY_MEASUREMENTS.md) for protocols, pre-change baseline, and SQLite VM step counts):

- **Rust loopback (`agentciv-host.exe` debug build, 50-event tail, median of 3):** `12.032 ms` (`1,000` visible events, `1.19x` base `10.146 ms`), `19.564 ms` (`5,000` visible, `2.59x` base `7.563 ms`), `33.828 ms` (`20,000` visible, `1.26x` base `26.882 ms`), and `26.665 ms` (`100,000` visible, `3.76x` base `7.095 ms`), all returning `200 OK`.
- **Python in-process store (`addressed`, 1:1 visible:hidden ratio, 20-event tail, median of 3):** SQLite VM step ticks match base reads 1:1 (`3` to `15` ticks vs. `73` to `2,803` for full `O(N)` recompute), and incremental median latency stays flat at `16.685` to `30.019 ms` across `500` to `20,000` visible events (`40,000` stored rows) compared with `642.141 ms` to `26,523.125 ms` for full recompute (`883.54x` faster at `20,000` visible events; pure-Python SHA-256 adds ~`16` to `29 ms` per 20-event tail over an unhashed `0.633` to `1.199 ms` base SQLite read).
