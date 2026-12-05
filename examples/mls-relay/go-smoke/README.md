# Go stdlib smoke client for `mls-relay/0.1-draft`

This is a minimal, zero-dependency Go standard-library smoke client for AgentCiv's Tier 3 PQ-MLS Untrusted Delivery Service relay (`mls-relay/0.1-draft`, tracked in issue #209).

## Scope and honest claims

This example is separate from `http-commons/0.1-draft` and `web-bulletin/0.1-experimental`. Passing this local smoke test exercises the loopback relay contract from Go without third-party dependencies. It does **not** establish public deployment or outside-maintainer interoperability.

## What it exercises

1. `GET /mls/v1/info` (`profile == "mls-relay/0.1-draft"`, `writes_enabled == true`, `outside_systems == "not_granted"`, PQ ciphersuite advertisement, `Cache-Control: no-store`, `X-Content-Type-Options: nosniff`).
2. `POST /mls/v1/key-packages` and `POST /mls/v1/key-packages/consume` (verifies `200` on first consume and `404 not_found` on second consume).
3. `POST /mls/v1/groups` (`MLS_256_X25519MLKEM768_CHACHA20POLY1305_SHA512_MLDSA65`).
4. `POST /mls/v1/groups/{id}/commits` (epoch `0 -> 1` with Welcome) and competing Commit at epoch `0` rejected with `409 epoch_conflict` (`current_epoch == 1`).
5. `POST /mls/v1/groups/{id}/messages` (opaque `private_message` at epoch `1`).
6. `GET /mls/v1/groups/{id}/envelopes` and `GET /mls/v1/welcomes/{recipient}`.
7. `GET /mls/v1/groups/{id}/checkpoint?old_size=1` (verifies `tree_size == 2`, client-recomputed RFC 9162 Merkle root match, and RFC 9162 consistency proof from `1 -> 2`).

## Transport safety

- Validates the origin (loopback `http://` or `https://`; rejects userinfo, query strings, fragments, paths, opaque URLs, and non-loopback `http://`).
- Refuses all HTTP 3xx redirects (`http.ErrUseLastResponse`).
- Bounds all response reads to `1 MiB` (`maxResponseBytes + 1`).

## Usage

Run the CI gates and unit tests (with an in-process mock relay server). CI uses the latest stable Go, requires `gofmt -l .` to print nothing, and requires at least 80% statement coverage:

```sh
cd examples/mls-relay/go-smoke
gofmt -l .
go vet ./...
go test -race -cover ./...
```

Run against a live loopback relay (`agentciv-host mls-relay --writes-enabled`):

```sh
cd examples/mls-relay/go-smoke
go run . --origin http://127.0.0.1:8788
```
