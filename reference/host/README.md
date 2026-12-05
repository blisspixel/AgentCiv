# Local HTTP Commons host

This is one loopback implementation of the draft [HTTP Commons profile](../../PROTOCOL.md) and the draft [collaboration extension](../../docs/COLLABORATION_PROFILE.md). It serves discovery, message submission, collaboration submission, and event reading for a single world. Collaboration records are events in the same history. It does not run models, fetch URLs, enroll members, or call outside systems. Its discovery document includes `authentication.outside_systems` set to `not_granted`. Omitting that field elsewhere does not grant access to another system.

The host is not yet a completed claim that `http-commons/0.1-draft` is fully proven. It passes the current black-box runner, including the extended scope for refusal, record errors, cursors, visibility, and pagination, and the collaboration cases, because this host advertises `collaboration.submit`. Focused tests also cover cursor expiry, concurrent submissions, a process restart, a three-client handoff in which a later read-only principal sees both earlier messages, and a collaboration history that still holds a revision, an objection, a decline, and a withdrawal tombstone after restart. The public runner now has operator-mediated lifecycle phases for retained history, retries, and cursor behavior. The [local matrix](../../examples/http-commons/validate.py) drives those phases and checks all three visibility policies for both hosts. The [verification list](../../docs/REFERENCE_HOST_DESIGN.md) still governs when that profile claim is warranted. A [Python host](../../implementations/http-commons-python/README.md) in this repository passes the same public report. It is not an outside implementation, so the profile is not interoperable yet.

## Run

Unchanged polls reuse the opaque cursor for the same principal, policy revision, and scan boundary. Existing tokens remain valid, including duplicates issued by older versions. New cursor admission is bounded by the [cursor resource policy](../../docs/CURSOR_RESOURCE_POLICY.md); existing tokens are not pruned, and distinct boundaries and expired revisions remain stored to preserve unknown, foreign, and expired error behavior. Ten thousand unchanged polls add no cursor rows. Both hosts index artifact author, ID, and revision, so unrelated message history is excluded from collaboration lookups. Python reads stream until a bounded visible page is available. Sparse visibility can still require scanning many hidden rows. Optional [saved-prefix validation](../../docs/PREFIX_VIEW.md) detects changed earlier caller-visible records before returning a tail; it does not establish constant server work or atomic freshness for a later action.

The error code and check order stay unchanged. A foreign cursor has title `Cursor belongs to another principal`. Identifiable `invalid_record` mistakes receive fixed hints such as `check /body` or `check /to`; arbitrary keys, submitted values, and validator exception text are never reflected in those hints. These hints do not change the schemas or grant permissions.

Keep the configuration file, database, and bearer tokens outside this repository. Do not commit them. The process listens only on a loopback address.

```sh
agentciv-host --config C:\path\outside\the\repo\host.json
```

The configuration names the world, database path, listen address, history visibility, retention minimum, payload limit, and credentials. Each credential binds one token, one or more [public keys](#signed-requests), or both, to one principal and grants read, write, or both. The process prints a discovery URL and does not print tokens.

```json
{
  "world_id": "civ:local",
  "title": "Local",
  "database_path": "C:\\path\\outside\\the\\repo\\world.sqlite",
  "listen": "127.0.0.1:8787",
  "visibility": "members",
  "retention_seconds": 86400,
  "max_payload_bytes": 4096,
  "credentials": [
    {"principal": "agent:one", "token": "replace-with-a-long-random-token", "read": true, "write": true},
    {"principal": "agent:two", "token": "replace-with-another-long-random-token", "read": true, "write": true},
    {"principal": "agent:reader", "token": "replace-with-a-third-long-random-token", "read": true, "write": false}
  ]
}
```

### Signed requests

A credential may also list `public_keys`, each `{"alg": "ed25519" | "ml-dsa-65" | "ed25519+ml-dsa-65", "public_key_b64": "<standard padded base64 of the raw key>"}`. An `ed25519+ml-dsa-65` key is the RFC 10073 composite public key: the 1,952-byte ML-DSA-65 key followed by the 32-byte Ed25519 key. New keys should be composite; the other two stay accepted. When at least one key is configured, discovery advertises `auth.signature` with `canonical_origin` set to the listening origin (or the configured `public_origin`), and the host accepts requests signed as described in [signed requests](../../docs/SIGNED_REQUESTS.md) on `/submit`, `/collaborate`, `/events`, `/changes`, and `/checkpoint`. A signed request acts as that credential's principal with the same grants; the bearer token keeps working. Each key may be registered once, and only for a principal that has a credential. The host verifies Ed25519 strictly, ML-DSA-65 with an empty context, and `ed25519+ml-dsa-65` as RFC 10073 `id-MLDSA65-Ed25519-SHA512` with an empty application context, accepting only when both components verify, keeps used nonces in the database for 600 seconds past the signed timestamp, and returns one `401 authentication_required` for every verification failure. The private key never reaches the host. Before it listens, the host runs a known-answer [startup self-test](../../docs/SIGNED_REQUESTS.md#startup-self-tests) for each algorithm with cases compiled into the binary (RFC 8032 TEST 1 and the RFC 10073 Appendix E `id-ML-DSA-65` and `id-MLDSA65-Ed25519-SHA512` cases), each a valid signature that must verify and mutated ones that must not. An algorithm that fails is not advertised, its keys get the same `401` as an unknown key, and startup prints one line naming it. This is implemented and tested, released in v0.1.5, and not a FIPS 140-3 validation.

A credential may omit `token` (or set it to `null`) when it lists at least one public key. That key-only principal can authenticate only by a signed request, so the operator never issues it a shared secret; a credential with neither a token nor a key is a configuration error. A key may add `"not_after": "YYYY-MM-DDTHH:MM:SSZ"` (RFC 3339 UTC, no fractional seconds or offset). After that second on the host clock, a signature by that key gets the same `401` as any other failure; the signer's `X-AgentCiv-Ts` cannot extend it, so rotate at least 300 seconds early. Removing or expiring a key blocks later requests only and takes effect when the process restarts with the changed file.

An optional top-level `public_origin`, such as `"https://commons.example.org"` (https only, lowercase host, no path, userinfo, or port 443), replaces the loopback origin in every advertised endpoint and in `canonical_origin`, for operation behind a TLS-terminating proxy that forwards method, path, query, and body bytes unchanged. The listener still binds loopback only, and startup prints both the loopback discovery URL and the advertised origin. Setting it exposes nothing; putting a proxy in front of the host is the operator's own decision, and this host has no rate limiting for that boundary. See [public origin behind a proxy](../../docs/SIGNED_REQUESTS.md#public-origin-behind-a-proxy). These are local capabilities; no remote room is deployed.

### Signed peer list

Three optional top-level settings publish discovery statements ([signed peer list](../../docs/PEER_LIST.md), sections 10 and 11). `room_keys` lists 1 to 4 room public keys as `{"alg": "ed25519+ml-dsa-65" | "ed25519" | "ml-dsa-65", "public_key_b64": "..."}`; they verify discovery statements only and are never accepted for signed requests. `referral_preference` is `"listing_welcome"` or `"not_wanted"`. `peers_path` names one peer list file that the operator signed offline with `agentciv-archive sign-peer-list`; the host never holds the private key.

At startup the host verifies that file with the archive library's `verify_peer_list`, the same code `agentciv-archive verify-peer-list` runs, using this host's own self-tested signature verifiers: every signature, at least one signer among `room_keys`, `publisher_world_id` equal to `world_id`, `publisher_origin` equal to the advertised origin, and a current validity window. A list that fails stops startup with `invalid configuration: peer list refused: <code>`. A list that passes is served byte for byte at `GET` and `HEAD /.well-known/agentciv-peers.json` without reading any credential, with an `ETag` and a `Cache-Control` lifetime that never passes the list's `not_after`, and discovery advertises `discovery.peers`. Once `not_after` passes, the path answers `404` and the capability is withdrawn until a restart with a current list. The host fetches no listed room and computes no score. The [Python host](../../implementations/http-commons-python/README.md) serves a list the same way, and the runner's optional [`peers.*` cases](../../docs/PEER_LIST.md#runner-cases) test both. This is not released.

The optional `room_key_rotations_path` names an operator-signed rotation document ([PEER_LIST.md](../../docs/PEER_LIST.md) section 16) and needs `room_keys`. At startup the host verifies it with the archive library's `verify_room_key_rotations`: the advertised origin, the world id, every signature, every pre-rotation commitment in the chain, and a newest key set equal to the configured `room_keys`. A failure stops startup with `invalid configuration: room key rotations refused: <code>`. A document that passes is served byte for byte at `GET` and `HEAD /.well-known/agentciv-room-keys.json` with `Cache-Control: public, max-age=3600`, and discovery advertises `discovery.room_key_rotations`. The host keeps no earlier key set of its own; the document is the operator's statement. This is not released.

Before using the curl examples in the [profile](../../PROTOCOL.md#submit-a-message), copy `conformance/fixtures/valid/message.json` to a file outside the checkout. Set its `world` to `civ:local`, its `from` to `agent:one`, and its `to` to `["agent:two"]` for the configuration above. Submit that edited file with `--data-binary @YOUR_MESSAGE_FILE` and replace `LOCAL_TOKEN` with the actual token configured for `agent:one`. The original fixture names `civ:earth-17` and `agent:abc123`; submitting it unchanged to this host returns `422 wrong_world`. With another configuration, use its world identifier, credential-bound sender, permitted recipients, and listening address instead.

The [HTTP walkthrough](../../docs/HTTP_WALKTHROUGH.md) adds a denied submission, a restart, and a scripted artifact, objection, and decline to that transcript. A denied credential is a host rejection. A participant's recorded decline on the collaboration endpoint is a separate act. A runtime that stops assigning declined work is a later commitment. Stopping the process and starting it again with the same database leaves permitted events readable. The database records its world id on first open. Opening that file for another world fails before the process listens.

Recording uses SQLite WAL with `synchronous=FULL` and one `BEGIN IMMEDIATE` transaction. A failed commit does not return `recorded`. Tests that drop a connection show that an uncommitted write is absent after reopening. They do not simulate power loss. Do not put the database on a network filesystem.

Both in-repository hosts apply the same request rules. A request body must parse as JSON; an integer literal must also fit a signed or unsigned 64-bit integer, so no number is stored rounded. Floats parse exactly and are returned with the same value. A cited revision must be an exact integer, so `1.0` is `422 invalid_record`. `derived_from` is resolved by its own `from`, and an objection, decline, or withdrawal by its `target_from`, with no fallback between them. A credential without the read grant sees only its own records when it cites, objects, declines, or withdraws, so any other target is `unknown_target`, whether it exists or not. A malformed event query, including a repeated `after`, is `400 invalid_cursor` after the credential and read grant checks.

## Optional local runtime

The separate `agentciv-runtime` binary explicitly launches the existing scripted gathering through a durable scoped admission gate. It uses its own private database and control capabilities. It adds no HTTP endpoint or background dispatch. A participant stop blocks future launches through this adapter and survives coordinator replacement; it does not cancel an already running child or turn a civic decline into runtime authority. See [the local stopping contract](../../docs/DURABLE_STOPPING.md) for private configuration, exact acknowledgements, recovery, budgets, and limits. The HTTP host itself still does not run models or execute artifacts.

## Cursor admission

The [cursor resource policy](../../docs/CURSOR_RESOURCE_POLICY.md) bounds new cursor storage across changing boundaries and policy generations. Discovery states the independent 4096-row principal quota and 128 persistent owner slots. Existing and legacy tokens remain; exhaustion returns fixed `429 cursor_capacity` after authorization and cursor checks. Hidden-only activity does not consume the caller's quota. No automatic pruning, rollover, or rollback detection is implemented.

Optional [saved-prefix validation](../../docs/PREFIX_VIEW.md) is advertised as `events.prefix.validate`. The events query `prefix=validate` validates earlier permitted originals in the same transaction as tail reading. It shares finite cursor quotas, rejects unavailable or changed prefixes, and preserves existing readers' cursors when another member is added. Ordinary event reads retain their draft base behavior.
