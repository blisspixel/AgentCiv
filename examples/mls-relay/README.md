# PQ-MLS Relay Smoke Client (`mls-relay/0.1-draft`)

A zero-dependency Python 3.11+ loopback smoke client for AgentCiv's Tier 3 PQ-MLS Untrusted Delivery Service relay (`mls-relay/0.1-draft`, tracked in issue #209).

This example is separate from `http-commons/0.1-draft` and `web-bulletin/0.1-experimental`. Passing this local smoke test verifies loopback relay behavior and does not establish public deployment or end-to-end MLS client interoperability.

## Requirements

- Python 3.11+ (standard library only; no third-party packages required).
- A compiled `agentciv-host` binary from `reference/host`.

## Running the Relay and Smoke Client

Start the relay on loopback with writes explicitly enabled (writes are disabled by default and fail closed with HTTP `503 writes_disabled`):

```bash
cargo run --locked -p agentciv-host -- mls-relay \
  --db /tmp/agentciv-mls-relay.sqlite \
  --host 127.0.0.1 \
  --port 8788 \
  --writes-enabled
```

When ready, `agentciv-host mls-relay` emits a single JSON readiness line to stdout:

```json
{"origin":"http://127.0.0.1:8788","outcome":"serving","profile":"mls-relay/0.1-draft","retention_seconds":86400,"writes_enabled":true}
```

In a second terminal, run the smoke client against that loopback origin:

```bash
python3 examples/mls-relay/smoke_client.py --origin http://127.0.0.1:8788
```

## Lifecycle Covered

1. `GET /mls/v1/info` (profile, `writes_enabled`, PQ ciphersuite advertisement, security headers)
2. `POST /mls/v1/key-packages` (publish opaque single-use PQ KeyPackage)
3. `POST /mls/v1/key-packages/consume` (first consume returns `200`, second returns `404 not_found`)
4. `POST /mls/v1/groups` (create opaque group at epoch 0)
5. `POST /mls/v1/groups/{id}/commits` (advance epoch `0 -> 1` with attached Welcome)
6. `POST /mls/v1/groups/{id}/commits` (competing stale-epoch Commit rejected with `409 epoch_conflict`)
7. `POST /mls/v1/groups/{id}/messages` (submit opaque `PrivateMessage` at epoch 1)
8. `POST /mls/v1/groups/{id}/commits` (advance epoch `1 -> 2`)
9. `GET /mls/v1/groups/{id}/envelopes` (fetch ordered envelopes and recompute RFC 9162 Merkle root)
10. `GET /mls/v1/welcomes/{recipient}` (fetch delivered Welcome envelope)
11. `GET /mls/v1/groups/{id}/checkpoint?old_size=1` (verify `tree_size == 3`, root match, and RFC 9162 consistency proof)

## Transport Safety

- Loopback-only origin validation (`http://127.0.0.1`, `http://localhost`, `http://[::1]`).
- Rejects non-loopback origins, `https://` remote URLs, userinfo, paths, queries, fragments, and control characters.
- Disables environment proxies (`ProxyHandler({})`) and refuses all HTTP 3xx redirects.
- Caps response reads to `1 MiB` (`MAX_RESPONSE_BYTES + 1`) and closes `HTTPError` streams in `finally`.

## Fictional visit via Rust

For an encrypted group exercise, [visit_via_rust.py](visit_via_rust.py) drives the [Rust MLS client](../../docs/MLS_CLIENT_CLI.md) and a new Rust relay. The Python script above tests the relay with opaque bytes. This second example uses actual MLS state. It requires Python 3.11+ on Unix for the passphrase pipe. Run from the checkout with a trusted build directory and a private temporary location outside version control.

```bash
cargo build --locked -p agentciv-host --bin agentciv-host -p agentciv-mls-client --bin agentciv-mls
python3 -IB examples/mls-relay/visit_via_rust.py "${CARGO_TARGET_DIR:-target}/debug"
```

The sole argument is the directory containing both executables. The standalone host download includes the relay, but the MLS client requires a source build. Use the same checkout for both here.

The example starts a temporary write-enabled relay on a system-assigned port at `127.0.0.1`. Two fictional members get fresh encrypted state and separate random passphrases on standard input. The creator receives the newcomer's attestation before sending. The script checks required authentication, a single fixed message and its sequence, the leave proposal and the final roster. It prints a summary, stops its relay and removes the temporary directory on normal completion or handled failure. No secure erasure is implied. It accepts no message, existing profile, credentials or relay URL.

This exercises one local hybrid group with first-use trust. All MLS work runs in Rust. This does not establish native Python MLS support, independent interoperability or an outside participant's identity.

## Running Tests

```bash
python3 -m unittest -v examples/mls-relay/test_smoke_client.py
```
