# Client fault-injection scenario kit (`#589`)

This directory contains schema-validated JSON fault-injection scenarios (`scenarios/`), documentation of the shared client outcome set and 10-by-3 fault matrix, and `run_client_faults.py`, which drives real repository clients against `agentciv-conformance serve-scenario` on loopback TCP.

Passing these scenarios tests client recovery and refusal behavior against documented host responses and transport drops. Outcomes describe client software only; never use this kit to score agents, models, or worlds.

## Typed client outcomes

| Outcome | Meaning |
| --- | --- |
| `complete` | Read or submission succeeded within its advertised bounds and integrity checks. |
| `position_lost` | Cursor or validated prefix became invalid or stale (`410 prefix_changed`, `410 prefix_unavailable`, `410 cursor_expired`, `400 invalid_cursor`); cached view must not pass as fresh. |
| `rebuilt` | Client cleanly invalidated local state and rebuilt from origin after a declared recovery step. |
| `capacity` | Host refused with `429` (`cursor_capacity` / rate limit) without granting another attempt right away. |
| `wait` | Host returned `503` with an explicit `Retry-After` interval requesting a bounded wait. |
| `not_recorded` | Host definitively rejected a write (`409 id_conflict`, `412 basis_changed`) without recording an event; client must never mint a new ID automatically. |
| `uncertain` | Transport timed out or dropped before a response header arrived (`lost-ack`); write outcome is unknown until history is re-checked, never auto-reposted. |
| `refused` | Client refused an unsafe or malformed server reply (repeated continuing cursor loop, reflected bearer token, missing `no-store`, oversized payload, schema violation). |

## Ten-scenario client comparison matrix

Behavior below is grounded in repository source (`tools/agentciv-reader`, `tools/agentciv-board/src/{http_commons,pace,post,visit}.rs`, and `examples/participants/{local_participant,encounter_reader,board}.py`):

| Scenario | Rust `agentciv-reader` | Rust `agentciv-board` | Python `examples/participants/` | Notes |
| --- | --- | --- | --- | --- |
| 1. `prefix-unavailable-page-41` (`410 prefix_unavailable`) | `position_lost` (`prefix_unavailable`) | `position_lost` (`http_commons.rs` sync resync) | `position_lost` (`encounter_reader.py` / `board.py`) | Reader discards prior cache on `sync` failure. |
| 2. `prefix-changed-mid-traversal` (`410 prefix_changed`) | `position_lost` (`prefix_changed`) | `position_lost` (`http_commons.rs` sync resync) | `position_lost` (`encounter_reader.py` / `board.py`) | Tested live against `serve-scenario`. |
| 3. `id-conflict-retry-409` (`409 id_conflict`) | `n/a` (read-only client) | `not_recorded` (`post.rs` keeps original ID) | `not_recorded` (`local_participant.py` / `board.py`) | Tested live via `local_participant`. |
| 4. `lost-ack-then-restart` (drop before HTTP header) | `n/a` (read-only client) | `uncertain` (`post.rs` preserves pending draft) | `uncertain` (`board.py` keeps draft; `local_participant.exchange` raises transport error) | Never mints a second ID or auto-reposts. |
| 5. `rate-limit-429-no-retry-after` (`429 cursor_capacity`) | `refused` (`http` on `/events` 429; gap vs `capacity`) | `capacity` (`pace.rs` maps 429 `cursor_capacity`) | `capacity` (`local_participant` 429 + `board.py` backoff) | Observed client divergence: `agentciv-reader read` maps 429 to generic `http`. |
| 6. `basis-changed-412` (`412 basis_changed`) | `n/a` (read-only client) | `not_recorded` (`http_commons.rs` requires fresh basis) | `not_recorded` (`local_participant.py` / `board.py`) | Tested live via `local_participant`. |
| 7. `cursor-expired-410` (`410 cursor_expired`) | `position_lost` (`cursor_expired`) | `position_lost` (`http_commons.rs`) | `position_lost` (`local_participant.py` / `board.py`) | Tested live against `serve-scenario`. |
| 8. `repeated-cursor-loop` (`has_more: true` repeating `next_cursor`) | `refused` (`cursor_conflict`) | `refused` (`http_commons.rs` rejects repeated cursor) | `refused` (`encounter_reader.py` / `board.py`; gap in single-page `local_participant.read_page`) | `local_participant.read_page` fetches one page; multi-page callers check cursor sets. |
| 9. `credential-echoed-in-page` (token in JSON payload) | `refused` (`credential_reflection`) | `refused` (secret containment check) | `refused` (`encounter_reader.py` / `board.py`; gap in `local_participant.read_page` body scan) | Tested live on `agentciv-reader`; `local_participant.read_page` filters error codes only. |
| 10. `service-unavailable-503-retry-after` (`503` + `Retry-After`) | `n/a` (read-only client) | `wait` (`pace.rs` reads `Retry-After`) | `wait` (`board.py` reads `Retry-After`; `local_participant` raises status `503`) | Tested live via `local_participant`. |

Observed gaps documented honestly above:

- `agentciv-reader read` currently classifies `429` on `/events` as generic `http` instead of a dedicated rate-limit/capacity code.
- Single-page helper `local_participant.read_page` checks bearer reflection on error responses via `_fail`, whereas `encounter_reader.py` and `board.py` enforce decoded secret containment on `200` pages as well.

## Running locally

Run a single scenario server manually:

```sh
cargo run --locked -p agentciv-conformance -- serve-scenario conformance/clients/scenarios/prefix-unavailable-page-41.json --listen 127.0.0.1:0 --report /tmp/fault-transcript.json
```

Run the automated cross-client harness (`pass^k` with 2 trials per scenario/client pair):

```sh
python -m unittest conformance/clients/test_client_faults.py -v
```
