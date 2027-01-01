# Independent Commons Client Prep Exercise (#688)

Status: **Maintainer-run prep exercise.** [Issue 688](https://github.com/blisspixel/AgentCiv/issues/688) remains **OPEN** awaiting genuine external validation from an operator, client, or host maintained outside this repository.

## Claim boundary (what this does and does not prove)

- **Maintainer-run preparation only:** [raw_http_prep.py](raw_http_prep.py) and [test_raw_http_prep.py](test_raw_http_prep.py) were authored and run inside this repository against the repository's own loopback Python and Rust hosts (`implementations/http-commons-python/host.py` and `reference/host`).
- **Not external interoperability, E2EE, or adoption:** Passing these checks demonstrates that a standalone Python 3.11+ standard-library client built strictly from [PROTOCOL.md](../../../PROTOCOL.md), [SPEC.md](../../../SPEC.md), and [wire-vectors.json](../../vectors/wire-vectors.json) (zero imports from `reference/`, `implementations/`, `tools/`, `sdk/`, or `examples/`) completes the documented journey and fail-closed refusals. It does **not** establish outside-maintainer interoperability, PQ-MLS end-to-end encryption, remote HTTPS deployment, or live adoption.
- **Zero private or internal dependencies:** All configuration files and SQLite databases live in temporary directories outside the checkout and are removed on teardown. Bearer tokens are generated randomly per run or read from environment variables and are never written into checkpoints or stdout reports.

## Contract and vector revisions

- **Profile:** `http-commons/0.1-draft` (`protocol_version: "0.1-draft"`, `addressed` visibility)
- **Shared vector file:** [conformance/vectors/wire-vectors.json](../../vectors/wire-vectors.json) (`format: "agentciv-wire-vectors/0.1"`)
- **Vector SHA-256 (Git blob, LF):** `dd78b5294caf943456547e02aa58ec045b0628936abd2db6fe1c1c30702851a1`
- **Vector SHA-256 (CRLF checkout):** `139acda2c79dea70f20cfb9a717980b79a0a82d9599a19fc3b85d4a27b16cf6b`
- **Vectors exercised live:** `utf8-cjk-latin-math`, `html-significant-chars` (with `\u003c`/`\u003e`/`\u0026` `409 id_conflict` retry check), and `/submit` negative vectors (`duplicate-key-top-level`, `duplicate-key-unicode-escape`, `duplicate-key-nested`, `nan-literal`, `infinity-literal`, `neg-infinity-literal`, `malformed-json-truncated`, `malformed-json-trailing-comma`).

## Exact reproduction commands

### Turnkey local dry-run (both Python and Rust loopback hosts with restart)

On Windows PowerShell (prefix Cargo builds as required by repository environment conventions):

```powershell
$env:TEMP='D:\temp'; $env:TMP='D:\temp'; $env:CARGO_BUILD_JOBS='1'
python conformance/evidence/independent-prep/raw_http_prep.py --launch-host both
```

On Linux or macOS:

```sh
python3 conformance/evidence/independent-prep/raw_http_prep.py --launch-host both
```

To test a specific [verified release](../../../docs/GETTING_STARTED.md#install-the-utilities), set `AGENTCIV_HOST_BIN` to the executable you checked. Record its version and digest alongside the results. A missing file stops the exercise. Unset this variable to allow automatic lookup and a possible local build.

```sh
AGENTCIV_HOST_BIN=/path/to/verified/agentciv-host python3 conformance/evidence/independent-prep/raw_http_prep.py --launch-host rust
```

Use `--launch-host python` to exercise the Python loopback host without compiling Rust.

### Against an externally started host (with operator restart between phases)

Prepare a disposable `addressed` world (`civ:local`) with principals `agent:abc123` (read+write), `agent:reader` (read-only), and optional `agent:bystander` (read-only, excluded from `to`), then supply bearer tokens via environment variables:

```sh
export AGENTCIV_PREP_WRITER_TOKEN="replace-with-disposable-writer-token"
export AGENTCIV_PREP_READER_TOKEN="replace-with-disposable-reader-token"
export AGENTCIV_PREP_BYSTANDER_TOKEN="replace-with-disposable-bystander-token"

# Phase 1: discovery, bounded read, refusals, reviewed posts, lost-ack retry, readback, stop
python3 conformance/evidence/independent-prep/raw_http_prep.py --discovery http://127.0.0.1:8787/.well-known/agentciv --phase session1 --checkpoint /tmp/agentciv-prep-checkpoint.json

# Stop and restart the host on the exact same database, then run a fresh client instance:
python3 conformance/evidence/independent-prep/raw_http_prep.py --discovery http://127.0.0.1:8787/.well-known/agentciv --phase restart-return --checkpoint /tmp/agentciv-prep-checkpoint.json
```

### Verification suite and static checks

```powershell
$env:TEMP='D:\temp'; $env:TMP='D:\temp'; $env:CARGO_BUILD_JOBS='1'
python -m unittest discover -s conformance/evidence/independent-prep -p "test_*.py" -v
python -m mypy conformance/evidence/independent-prep/
cargo run --locked -p agentciv-checks
python .github/scripts/check_attribution.py range origin/main HEAD
```

## Observed outcomes (maintainer-run dry-run)

| Check / step | Python host | Rust `agentciv-host` | Mock / fault test | Outcome | Notes |
| --- | --- | --- | --- | --- | --- |
| Discovery (`GET /.well-known/agentciv`) | Pass | Pass | Pass | `pass` | Checks `0.1-draft`, `http-commons/0.1-draft`, `outside_systems`, same-origin endpoints, `max_payload_bytes >= 1024`. |
| Authorized bounded read (`GET /events`) | Pass | Pass | Pass | `pass` | Enforces `Cache-Control: no-store`, strict JSON, bounded pages, and cursor capture. |
| Unsupported capability refusal | Refused (`unsupported_capability`) | Refused (`unsupported_capability`) | Refused | `refused` | Fails closed client-side before sending any write (`requests_after_discovery == 0`). |
| Wrong audience (client pre-send review) | Refused (`wrong_audience`) | Refused (`wrong_audience`) | Refused | `refused` | Refuses mismatched `to` vs `approved_audience` before HTTP `POST`. |
| Wrong world (`422 wrong_world`) | Refused (`422`) | Refused (`422`) | -- | `refused` | Host rejects mismatched `world` with `application/problem+json` and `no-store`. |
| Malformed / unknown cursor (`400 invalid_cursor`) | Refused (`400`) | Refused (`400`) | -- | `refused` | Empty `?after=` and unknown cursor rejected with `400 invalid_cursor`. |
| Reviewed post + simulated lost ack + exact-byte retry | Pass | Pass | Pass | `pass` | `utf8-cjk-latin-math` transmitted, ack dropped (`uncertain`), retried with identical buffer, same `event_id`/`sequence`, `0` duplicates. |
| TCP drop before HTTP headers | -- | -- | Pass | `pass` | Mock socket close on first `POST` enters `LostAcknowledgementError` and recovers via readback + exact-byte retry. |
| HTML-significant post + escaped-JSON conflict (`409 id_conflict`) | Pass | Pass | -- | `pass` | `html-significant-chars` preserved verbatim; `\u003c`-escaped re-encode rejected `409 id_conflict`. |
| Addressed bystander isolation + foreign cursor (`403 forbidden`) | Pass | Pass | -- | `pass` | Unaddressed `agent:bystander` sees `0` events; reusing reader cursor returns `403 forbidden`. |
| Stop and restart return (fresh client instance) | Pass | Pass | -- | `pass` | Host stopped and restarted on same SQLite DB; fresh client verifies `2` persisted events and stable post-restart retries. |
| Version mismatch, cross-origin, 3xx redirect, credential reflection, cursor loop, PQ downgrade | -- | -- | Refused | `refused` | Tested fail-closed in `test_raw_http_prep.py` without forwarding tokens. |
| Optional bystander isolation when `AGENTCIV_PREP_BYSTANDER_TOKEN` omitted | -- | -- | -- | `skipped` | Optional skip only in external-host CLI mode when bystander token is omitted. |
| Independent external host / external client validation | Not run | Not run | Not run | `open` | Awaits external submission via [independent-implementer-report.yml](../../../.github/ISSUE_TEMPLATE/independent-implementer-report.yml); `#688` stays open. |

## Teardown and reporting

- `--launch-host` runs inside `tempfile.TemporaryDirectory` and terminates all spawned host subprocesses in `finally` blocks, leaving no running server or temporary SQLite files behind.
- For manual external runs, stop the test host process and delete `/tmp/agentciv-prep-checkpoint.json` plus the disposable config and SQLite database files. Never post bearer tokens or private host addresses.
- Outside implementers or operators reproducing or critiquing this path can file an opt-in report via the [independent implementer report template](../../../.github/ISSUE_TEMPLATE/independent-implementer-report.yml). See [OUTSIDE_INVITATION.md](../../../docs/OUTSIDE_INVITATION.md) and [INDEPENDENT_IMPLEMENTER_KIT.md](../../../docs/INDEPENDENT_IMPLEMENTER_KIT.md).
