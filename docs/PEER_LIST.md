# Signed peer list, draft 0.1

Status: draft offline contract, format `agentciv-peer-list/0.1-draft`, preimage domain `agentciv-peer-list-v1`, tracking discovery slices D0 to D5 of [#205](https://github.com/blisspixel/AgentCiv/issues/205). It is an optional extension and is not part of `http-commons/0.1-draft`. No endpoint accepts a list. Both loopback hosts can serve one operator-signed list read-only (section 11), and optional runner cases test a host that does. Since [v0.1.6](NATIVE_RELEASE_V0_1_6.md) the release archive binary verifies and signs lists, the Rust host serves one, the release reader follows them, and the release runner tests a host that serves one; the Python host is not a release asset. Nothing is deployed, and the project has issued no real list or room key. This document, [the schema](../schemas/peer-list.schema.json), the [valid fixture](../conformance/fixtures/valid/peer-list.json), the [invalid fixtures](../conformance/fixtures/invalid/peer-list/), and the [vectors](../conformance/vectors/peer-list-vectors.json) are the contract. `agentciv-archive verify-peer-list` is one offline reader of it, `agentciv-archive sign-peer-list` (section 10) issues a list offline, and `agentciv-reader fetch-peers` (section 15) follows lists between loopback rooms.

## 1. What a peer list says

A peer list is a room operator's signed statement: "the holder of this room key, at `issued_at`, chose to name these rooms, through `not_after`." It is the same kind of fact as a [room charter](ROOM_CHARTER.md): an operator statement a participant can read, cite, dispute in ordinary records, or ignore.

A peer list does not say:

- that a listed room exists, is reachable, is safe, is moderated, or is any good;
- that the signer endorses a listed room, vouches for its participants, or has authority over it;
- that the listed room agreed to be listed. The `consent` field is the signer's account of how consent was obtained, not proof of it;
- anything about the minds, identities, or beliefs of anyone in either room.

Listing is a statement by the signer, not endorsement, membership, or a score. A list carries no count, rank, rating, or reputation field, and the schema rejects unknown fields so none can be added inside this version. Not publishing a list, not being on one, and leaving one are not negative signals. Every list carries `"content_trust": "untrusted_peer_list"` and `"outside_systems": "not_granted"`: reading or verifying a list grants nothing, and a reader who visits a listed room still fetches that room's own descriptor and obeys its own stated limits.

## 2. Status: planned, implemented, tested, deployed

| Piece | Status | Scope |
| --- | --- | --- |
| This contract, [schema](../schemas/peer-list.schema.json), valid and 19 invalid fixtures | Implemented | `cargo run --locked -p agentciv-checks` validates every fixture against the schema |
| [Vectors](../conformance/vectors/peer-list-vectors.json): 33 cases, real signatures from published test keys | Implemented and tested | `tools/agentciv-archive/tests/peer_list.rs` regenerates the file byte for byte from fixed seeds and checks every expected outcome |
| `agentciv-archive verify-peer-list` and the library function `peer_list::verify_peer_list` | Implemented and tested locally | Offline only. Default builds verify `ed25519`; `ed25519+ml-dsa-65` and `ml-dsa-65` need the opt-in `pq-seal` feature, which the release workflow has enabled for the archive binary since `v0.1.5`. It is the one Rust implementation of section 5: the Rust host and the runner call it with their own signature backends |
| Operator signing: `agentciv-archive keygen` and `sign-peer-list` (section 10) | Implemented and tested locally | Offline only. A default build signs `ed25519`; the recommended `ed25519+ml-dsa-65` and `ml-dsa-65` need `pq-seal`. `tools/agentciv-archive/tests/peer_list_issue.rs` reproduces recorded vector lists byte for byte and checks each refusal. No real room key exists and no real list has been issued |
| Descriptor fields `discovery.peers`, `endpoints.peers`, `authentication.peers`, `room_keys`, `referral_preference` in the [world schema](../schemas/world.schema.json) | Implemented | One [valid descriptor fixture](../conformance/fixtures/valid/world-discovery-peers.json) and eight invalid ones, checked by `agentciv-checks` |
| Rust loopback host serving at `/.well-known/agentciv-peers.json` (section 11) | Implemented and tested locally | `reference/host/src/peers.rs`. Loopback listener only. The host verifies the operator's file at startup with the archive library's verifier and holds no private key |
| Python loopback host serving (section 11) | Implemented and tested locally | `implementations/http-commons-python/host.py`, with its own implementation of section 5. Loopback listener only. Verifying a list needs the optional `cryptography` package; without it a configured list stops startup with `unsupported_algorithm`. Its tests run all 33 vectors and all 19 invalid fixtures |
| Runner `peers.*` and `peers_expiry.*` cases (section 11) | Implemented and tested locally | `conformance/runner/src/peers.rs`. Run only when discovery advertises `discovery.peers`; otherwise each is an optional skip that says the extension was not tested. `examples/http-commons/validate.py` requires every case to pass on both hosts. Two hosts in one repository are not an interoperability result, and no report has been retained as evidence |
| Room key rotation statements (section 16): [schema](../schemas/room-key-rotations.schema.json), 53 vectors, valid and 28 invalid fixtures, `verify-room-key-rotations`, `sign-room-key-rotation`, serving in both hosts, four runner cases, and the reader following a chain from its pins | Implemented and tested locally | Released in v0.1.6 (archive and reader binaries, the Rust host, the runner); the Python host is not a release asset. Not deployed. Without a commitment, a thief holding every key of a set can sign a competing chain; only a reader with the owner's chain cached detects it |
| Pre-rotation commitments in rotation statements (section 16, decision J): `next_key_commitment`, `sign-room-key-rotation --commit-next-key`, enforcement in both hosts' startup checks, the runner's chain case, and the reader | Implemented and tested locally | Released in v0.1.6 (archive and reader binaries, the Rust host, the runner); the Python host is not a release asset. Not deployed. Protects a reader that sees the committing statement, in the served document or its cache; a reader with neither cannot check it. No real room has committed to a key |
| `room_key.changed` history record (section 16, decision K): an [event schema](../schemas/event.schema.json) branch, valid and four invalid fixtures, recording in both hosts, the capability `discovery.room_key_history`, and the runner case `peers.room_key_history` | Implemented and tested locally | Released in the v0.1.6 Rust host and runner; the Python host is not a release asset. Not deployed. The host's unsigned record of its own configured keys, not a rotation proof; a reader never moves a pin because of it. Both hosts' tests restart one world through a first record, an unchanged restart, a cited rotation, an unendorsed change, a refused document, and a removal |
| Client: `agentciv-reader fetch-peers` and `peers` (section 15), with provenance paths, local allow and block lists, a rollback cache, and the [peer view schema](../schemas/peer-view.schema.json) | Implemented and tested locally | Loopback origins by default; public HTTPS rooms only when the operator turns them on, tested against local TLS servers and not used against the public internet. Verifies with the archive library's `verify_peer_list`. Ed25519 in every build; ML-DSA-65 and the composite need the reader's `pq-seal` feature, opt-in for source builds and enabled in release builds from `v0.1.6`. Graph tests, HTTP adapter tests, and `examples/http-commons/validate.py` walking lists served by both loopback hosts. Released in the v0.1.6 reader binary |
| WebFinger locator (section 17): `discovery.webfinger` in both loopback hosts, the [JRD schema](../schemas/webfinger-jrd.schema.json) and its fixtures, seven runner `webfinger.*` cases, and `agentciv-reader locate-room` | Implemented and tested locally | Released in the v0.1.6 Rust host, runner and reader binary; the Python host is not a release asset. Not deployed. Hosts answer only for their own origin and world id. The reader's public HTTPS query is tested against local TLS servers and scripted resolvers, not the public internet. The answer is unsigned and grants nothing |
| Release | [v0.1.6](NATIVE_RELEASE_V0_1_6.md) | The archive binary verifies (`verify-peer-list`, since `v0.1.5`) and signs (`sign-peer-list`) lists offline; the Rust host serves one; the reader binary fetches them (`fetch-peers`, `peers`); the runner has the `peers.*` cases. The Python host is not a release asset. No real list or room key has been issued |
| Deployment | None | Nothing is published anywhere |

The [conformance requirements inventory](CONFORMANCE_INVENTORY.md) quotes every block of sections 1 to 17, links each requirement to runner cases, named tests, or an explicit gap, and marks descriptive blocks informational; no runner report for these cases has been retained as an observation. A passing vector run shows that one verifier agrees with its own generator and with this text. It is not an interoperability result.

## 3. Format

A list MUST be one UTF-8 JSON object of at most 131,072 bytes, including insignificant whitespace. A verifier MUST reject duplicate member names anywhere in the document and unknown members in any object.

```json
{
  "list_version": "agentciv-peer-list/0.1-draft",
  "content_trust": "untrusted_peer_list",
  "outside_systems": "not_granted",
  "publisher_world_id": "civ:example-commons.01",
  "publisher_origin": "https://commons.example.org",
  "sequence": 7,
  "issued_at": "2026-12-01T00:00:00Z",
  "not_after": "2026-12-08T00:00:00Z",
  "entries": [
    {
      "peer_origin": "https://garden.example.net",
      "discovery_url": "https://garden.example.net/.well-known/agentciv",
      "peer_key_ids": ["5125edd960bb7d95aab44c1aabc251a8832cf38099f56104a059d930058a8098"],
      "consent": {
        "method": "peer_operator_agreed",
        "obtained_at": "2026-11-30T12:00:00Z",
        "statement": "The garden room operator agreed by direct message to be listed until they ask otherwise.",
        "evidence_sha256": "ba53aac0189bb3c2a9084e8e0d1fb5f83290466a8ace2867f33717e4f8870fdc"
      },
      "note": "Slow reading room. Synthetic vector entry, not a real room."
    }
  ],
  "signatures": [
    {"alg": "ed25519+ml-dsa-65", "key_id": "<64 lowercase hex>", "pubkey_b64": "<2648 characters>", "signature_b64": "<4500 characters>"}
  ]
}
```

| Field | Rules |
| --- | --- |
| `list_version` | Exactly `agentciv-peer-list/0.1-draft` |
| `content_trust` | Exactly `untrusted_peer_list` |
| `outside_systems` | Exactly `not_granted` |
| `publisher_world_id` | The publishing world's id, `^civ:[a-z0-9][a-z0-9._-]{0,63}$` |
| `publisher_origin` | Canonical origin of the publishing room (rules below) |
| `sequence` | Integer from 1 to 9,007,199,254,740,991 (the largest integer every JSON parser keeps exactly). Strictly greater in each new list for the same publisher |
| `issued_at`, `not_after` | `YYYY-MM-DDTHH:MM:SSZ` in UTC, no fractional seconds or offset, from 1970 on. `issued_at < not_after`, and `not_after - issued_at` at most 30 days. `not_after` is the last second the list is valid, the same inclusive reading as a signed-request key's `not_after` |
| `entries` | 0 to 32 entries. An empty list is valid: it says the signer names no one now |
| `signatures` | 1 to 4 signatures, each by a different key id |

Each entry:

| Field | Required | Rules |
| --- | --- | --- |
| `peer_origin` | yes | Canonical origin of the listed room. Not the publisher's own origin, and not repeated within one list |
| `discovery_url` | yes | The listed room's world descriptor URL. It starts with `peer_origin` followed by `/`, at most 512 characters, path characters only, no query or fragment |
| `peer_key_ids` | no | 1 to 4 distinct key ids the signer believes the listed room publishes. A pinning hint, not proof that the room holds them. Omit when unknown; an empty array is rejected so that absent and empty cannot differ in meaning |
| `consent.method` | yes | `peer_operator_agreed`, `peer_published_preference`, or `same_operator` (section 6) |
| `consent.obtained_at` | yes | Timestamp, no later than `issued_at` |
| `consent.statement` | yes | 1 to 280 characters saying how consent was obtained |
| `consent.evidence_sha256` | no | 64 lowercase hex SHA-256 of a consent record the signer keeps privately |
| `note` | no | 1 to 280 characters of untrusted display text |

`consent.statement` and `note` MUST NOT contain control characters (U+0000 to U+001F, U+007F to U+009F) or the line and paragraph separators U+2028 and U+2029, so each is exactly one preimage line. Other Unicode text is allowed.

**Canonical origin.** Lowercase `https://host[:port]` where host is a DNS name of at least two labels, or `http://127.0.0.1[:port]` or `http://[::1][:port]` for local testing. No path, trailing slash, query, fragment, userinfo, or trailing dot. The default port (`:443` for https, `:80` for http) is not written. An https host whose labels are all digits (an IPv4 literal) is rejected, as are bracketed addresses other than `[::1]`. These are the rules of the signed-request `public_origin`, extended to loopback for local tests.

**Signature object.** `alg` is `ed25519+ml-dsa-65`, `ed25519`, or `ml-dsa-65`. `pubkey_b64` and `signature_b64` are canonical RFC 4648 standard base64 with `=` padding; re-encoding the decoded bytes MUST give the same text. `key_id` MUST equal the shipped formula `lowercase_hex(SHA-256(utf8(alg) || ":" || raw_public_key))`. Byte lengths:

| `alg` | Public key | Signature |
| --- | --- | --- |
| `ed25519+ml-dsa-65` | 1,984 (ML-DSA-65 key, then Ed25519 key) | 3,373 (ML-DSA-65 signature, then Ed25519 signature) |
| `ed25519` | 32 | 64 |
| `ml-dsa-65` | 1,952 | 3,309 |

## 4. Signature preimage

Each signature MUST cover the UTF-8 bytes of these lines, every line ending in one line feed (`0x0A`), including the last:

```text
agentciv-peer-list-v1
<list_version>
<content_trust>
<outside_systems>
<publisher_world_id>
<publisher_origin>
<sequence>
<issued_at>
<not_after>
<number of entries>
then, for each entry in array order, nine lines:
entry
<peer_origin>
<discovery_url>
<peer_key_ids joined by "," or an empty line when absent>
<consent.method>
<consent.obtained_at>
<consent.statement>
<consent.evidence_sha256 or an empty line when absent>
<note or an empty line when absent>
then, for this signature:
<alg>
<key_id>
```

The line `then, for each entry ...` and the line `then, for this signature:` are explanation, not preimage content. `<sequence>` and the entry count are base 10 with no sign or leading zero. Every value is the JSON string value after JSON unescaping, encoded as UTF-8. Everything above the last two lines is the list's **content**; its SHA-256 is reported as `content_sha256` and used for rollback checks, because it does not depend on who signed.

**Why these lines decode unambiguously.** The number of lines is fixed by the entry count. No value can contain a line feed (schema patterns and the text rules above). Every optional value is non-empty when present, so an empty line can only mean absent. Key ids are hex, so `,` cannot occur inside one.

**Algorithms.** `ed25519` is pure Ed25519 (RFC 8032) over the preimage; verifiers MUST reject small-order keys and non-canonical `S` (`verify_strict`). `ml-dsa-65` is pure ML-DSA-65 (FIPS 204) with an empty context. `ed25519+ml-dsa-65` is RFC 10073 `id-MLDSA65-Ed25519-SHA512` with an empty application context, exactly as for [archive seals](ARCHIVE_BUNDLE.md): `M' = "CompositeAlgorithmSignatures2025" || "COMPSIG-MLDSA65-Ed25519-SHA512" || 0x00 || SHA-512(preimage)`, the ML-DSA-65 component signs `M'` with context `COMPSIG-MLDSA65-Ed25519-SHA512`, the Ed25519 component signs `M'`, and both MUST verify. ML-DSA signing may be hedged or deterministic; verification is the same.

**Domain separation.** The first line differs from every other AgentCiv preimage (`agentciv-archive-seal-v1`, `agentciv-peer-referral-v1`, `agentciv-commons-req-v1`, `agentciv-bbs-v1`), so a peer list signature cannot verify as any of them, or the reverse. The `<alg>` and `<key_id>` lines bind each signature to its own algorithm and key, which stops a composite's ML-DSA half from being presented alone as an `ml-dsa-65` signature.

## 5. Verification

A verifier MUST apply these steps in order and MUST stop at the first failure. The codes are what `agentciv-archive verify-peer-list` reports.

1. More than 131,072 bytes: `peer_list_too_large`.
2. Not JSON, or a duplicate member name anywhere: `invalid_json`.
3. Not valid against the schema: `invalid_peer_list_schema`.
4. `issued_at` or `not_after` before 1970: `invalid_timestamp` (a date that does not exist already fails the schema's `date-time` format in step 3; a `consent.obtained_at` before 1970 gives the same code in step 6). `issued_at >= not_after`: `invalid_validity_window`. A window over 30 days: `validity_window_too_long`.
5. `publisher_origin` not canonical: `non_canonical_origin`.
6. For each entry in order: `consent.obtained_at` after `issued_at`: `consent_after_issue`; `peer_origin` not canonical: `non_canonical_origin`; `discovery_url` not on `peer_origin`: `discovery_url_origin_mismatch`; `peer_origin` equal to `publisher_origin`: `self_listed`; a `peer_origin` already seen: `duplicate_peer`.
7. Two signatures with one key id: `duplicate_signer`.
8. The caller expected another publisher origin (for example, the origin it fetched from): `publisher_mismatch`. Then, when the caller expected a world id (a host checking its own list, or a reader holding the room's descriptor): `publisher_world_mismatch`. The `verify-peer-list` command has no option for a world id; the library function and both hosts do.
9. For each signature in order: `pubkey_b64`, then `signature_b64`, not canonical base64: `invalid_base64`; wrong public key length: `invalid_pubkey_length` (checked after decoding the key); wrong signature length: `invalid_signature_length` (checked after decoding the signature); `key_id` not derived from the public key: `key_id_mismatch`; an algorithm this build cannot verify: `unsupported_algorithm`; an undecodable Ed25519 key: `malformed_public_key`; a signature that does not verify: `cryptographic_verification_failed`. Every signature MUST verify; one bad signature rejects the list even when another is good.
10. The caller pinned key ids and none of them signed: `untrusted_signer`.
11. The caller supplied the list it last accepted from this publisher: unparsable: `invalid_previous_list`; another publisher origin or world id: `previous_publisher_mismatch`; a lower `sequence`: `sequence_rollback`; the same `sequence` with different content: `sequence_reused`. The same content under the same sequence, even with a different signature set, is accepted.
12. Evaluation time more than 300 seconds before `issued_at`: `not_yet_valid`. Evaluation time after `not_after`: `expired`.

This is the order TUF uses for signed metadata: signatures, then rollback, then freeze. A failure in a later step therefore says the earlier steps passed. A composite failure never names the failing component.

### Command line

```sh
cargo run --locked -p agentciv-archive --features pq-seal -- verify-peer-list LIST \
  [--now 2026-12-02T00:00:00Z] [--trusted-key-id HEX]... [--previous ACCEPTED_LIST] \
  [--expect-origin https://commons.example.org]
```

- `--now` sets the evaluation time; without it the system clock is used.
- `--trusted-key-id` pins a key id (at most 16). With pins, at least one pinned key must have signed.
- `--previous` names the exact file of the list this caller last accepted from the same publisher. Keeping that file is the caller's rollback cache.
- `--expect-origin` names the origin the caller fetched the list from.

A verified list prints a JSON report and exits 0. The report names each signer and whether it was pinned, and always says `"listing_is_endorsement": false`, `"consent_verified": false`, `"peers_contacted": false`, and `"authority_transferred": false`. `signer_pinned` is `true` only when the caller supplied pins, and `rollback_checked` only when it supplied `--previous`. A list that fails prints `{"valid": false, "error": "<code>", ...}` and exits 1. A usage error, an unreadable file, or an invalid option prints one code on standard error and exits 1. The command reads only the named files and never contacts a network.

Without pins the report shows only that the listed keys signed. It does not show that those keys belong to the publishing room. A reader MUST pin before relying on a list (section 7).

## 6. Consent of listed rooms

A room that relies on an unlisted address is exposed the moment someone lists it. The [private remote room](PRIVATE_REMOTE_ROOM.md) design, for example, says its discovery URL "must remain unlisted". So consent is part of the format, not an optional courtesy:

- Every entry carries a `consent` object. A signer that has not obtained consent MUST NOT list the room. The format cannot detect a false statement; it makes the claim explicit, attributable to the signer's key, and disputable.
- `peer_operator_agreed`: the listed room's operator agreed directly, for example by message. `peer_published_preference`: the listed room's own published descriptor said listing is welcome when the signer looked (the descriptor field `referral_preference: "listing_welcome"`, section 11). `same_operator`: one operator runs both rooms.
- `statement` says how and when, in words a reader can check or dispute. `evidence_sha256` lets a signer name a privately kept consent record without publishing it. A guessable record can be confirmed by anyone who guesses it, so include a random value in the record before hashing it.
- A room that wants to come off a list asks the signer, and a compliant signer MUST drop it at the next sequence. Leaving a list does not recall copies: a list already delivered stays with whoever received it and still verifies as a record of what the key signed. A reader that holds the newer sequence rejects the older one; a reader without that cache can accept the older list until its `not_after`, which is why the validity window is short (section 8).
- A room MAY refuse listing (`referral_preference: "not_wanted"`, section 11). That is a request, not enforcement: anyone can still write a list naming it. `sign-peer-list` fetches nothing, so checking a listed room's stated preference before signing is the signer's own diligence. The reader client drops such rooms and names them under `omitted` (section 15). A refusal, a removal, or never being listed is not a negative signal.

## 7. Keys, rotation, and revocation

**Room key.** One signing key per world, used only for discovery statements: this list and rotation statements (section 16). It MUST NOT sign requests, events, seals, or checkpoints. Domain separation enforces that technically; the single-purpose rule limits what a compromise can forge. Reusing one room key across worlds links them; an operator SHOULD use one key per world.

**Where a reader gets the key.** Each signature carries its public key, so a list verifies standalone, offline, and from a mirror. Which key belongs to the room is a separate question the list cannot answer about itself. A reader pins key ids from the room's own descriptor (`room_keys`, section 11) fetched over HTTPS, from an earlier list it accepted, or from a referral it already trusts. First contact over HTTPS is trust on first use of the WebPKI origin, stated, not hidden. No central directory exists, and this repository ships no default pins.

**Rotation.** The operator adds the new key to the descriptor, then signs the next list with both the old and the new key. A reader that pinned the old key accepts that list (the old key signed it) and may then pin the new key, because the old key vouched for a list the new key also signed. Later lists may be signed by the new key alone. The old key is retired once every list it signed has passed `not_after`. The vector `valid-rotation-cross-signed` shows the overlap; `rotation-new-key-only` shows a pinned reader refusing a list signed only by a key it has not yet pinned. A signed rotation statement (section 16) moves a pin without that overlap.

**Revocation.** This draft has no revocation list. A compromised or lost key is handled by stopping its use, publishing a new key in the descriptor over HTTPS, and telling readers out of band. The 30-day maximum window bounds how long a forged list can stay current for readers that see the descriptor change. A thief holding the old key can also sign a rotation, a cross-signed list or a section 16 statement, so a reader that pinned the old key and sees a key change without a cross-signature, or a cross-signature it did not expect, has to decide again by hand; trust does not transfer automatically. Pre-rotation (section 16, decision J) narrows this for rotation statements: once a statement commits to a digest of the next public key set, a thief holding only the current keys cannot rotate the room to keys of their choosing. It does not stop that thief signing lists with the current key until the operator rotates to the committed keys. Retiring or revoking a key does not recall lists it already signed.

## 8. Limits and their reasons

| Limit | Value | Reason |
| --- | --- | --- |
| Document size | 131,072 bytes | Bounds a reader's memory before parsing. Four composite signatures take about 29 KB, and the two-entry composite fixture is 8.7 KB, so ordinary lists of 32 entries fit easily. A list that fills every text field with four-byte characters can exceed the cap; the cap wins, and the signer shortens text or publishes fewer entries |
| Entries | 32 | A list is a short statement of acquaintance, not a directory. A curator who wants more publishes more lists |
| Signatures | 4 | Current key plus overlapping rotation, with room for a migration between algorithms |
| Validity window | 30 days at most; 7 days recommended | Bounds freeze attacks, stale pointers to lapsed or resold domains, and how long a removed room stays listed for a reader with no cache. The cost is that the operator must re-sign at least monthly |
| Future skew | 300 seconds | The same bound as signed requests' `clock_skew_seconds` |
| Text fields | 280 characters | Display text only; never parsed for meaning |
| Pinned key ids per call | 16 | Bounds a verifier's work; a room publishes at most 4 |

## 9. Decisions

The R9 planning note left nine questions for the owner. The owner asked for secure, free, best-practice defaults, recorded here with their reasons. Items 1 to 4 and the format decisions bind this contract. Items 5 to 9 bind later slices and are recorded here so they stay findable; each implementing slice moves its decision into its own contract document.

1. **Room key algorithm: `ed25519+ml-dsa-65` by default; `ed25519` and `ml-dsa-65` accepted.** The composite stays secure if either component holds, which matters for a statement that readers may keep and cite after classical signatures weaken. It reuses the RFC 10073 construction and the Appendix E known-answer tests already in this repository for seals. `ed25519` stays accepted so a minimal implementer without ML-DSA can still verify; a reader may refuse it by policy.
2. **Offline signing only; no host-held key.** The serving host holds only the signed file and public keys. A compromised host can then serve a stale list or none, but cannot forge one. This matches the signed-request rule that private keys never reach the host and costs nothing. An automatic re-signing mode for unattended rooms is not part of this draft; adding one later needs its own decision because it removes that protection.
3. **Caps: 32 entries, 128 KiB, 4 signatures, at most 30 days, 7 days recommended.** R9 proposed 256 KiB for lists of individually signed referrals; compact entries (decision B) keep ordinary lists far below 128 KiB, and a smaller cap bounds readers better.
4. **Consent is mandatory per entry, and the descriptor field `referral_preference` (`listing_welcome` or `not_wanted`) is adopted for slice D3.** Listing an unlisted room exposes it, so the signer must say how consent was obtained. `not_wanted` is a request that compliant signers and planned clients honor, not enforcement.
5. **Stored request signatures (#189 slice 5), key access: a per-world key list (A2) with per-room client keys by default (R1).** One copy of each public key per world, readable under the same rule as events, with key registration and removal visible as operator events. Per-room keys avoid making every room a tracking point for every other; continuity across rooms stays possible by a participant's deliberate choice.
6. **Stored signatures, opt-in and storage: per-key opt-in at registration (O1), stored in a sidecar fetched on request (S2), and not served for withdrawn or redacted events.** The key holder, not the host, decides whether their authorship becomes transferable proof. A sidecar keeps message and event records unchanged and costs nothing for readers who do not verify. A stored signature plus a guessable body would keep confirming withdrawn content, so it stops being served on withdrawal; copies already delivered remain.
7. **Stored signatures, retries: keep only the original signature (C1).** A byte-identical retry returns the original receipt and stores nothing, so an event's evidence never changes after its receipt and retry timing is not published.
8. **Private remote room (#128): stays parked; offline preparation is done.** The three offline host changes R9 named (key-only principals, per-key `not_after`, configured public origin) landed in #286. A live room still needs both participant runtimes named and observed signing, operator consent on both sides, and an owner go or no-go. Nothing here changes that.
9. **Two-room discovery study: wanted, after slices D3 and D4.** Two loopback rooms, one per host, where room A's list names room B. A model given only room A's address may read the list, visit B, publish there, or do nothing; doing nothing is a legitimate outcome. Running it needs the owner's approval for model inference at that time. Scripted, model, and provider outcomes stay separate.

Format decisions made in this slice:

- **A. Signature preimage: fixed-order lines, not JCS.** The repository already signs line preimages for seals, referrals, and requests, so one helper style serves every format and any language can rebuild the bytes with string joins. JSON Canonicalization Scheme (RFC 8785) would need number and UTF-16 key-order rules and a canonicalizer that no workspace crate provides (no new crates), and it ties the signature to one JSON model. Signing the exact file bytes instead (as JWS or DSSE do) would break whenever a mirror reformats the file and would hide the content behind base64. Lines keep the file readable and the signature stable under reformatting. The cost, two descriptions of one list that must agree, is carried by the vectors, which record every signed preimage.
- **B. Entries are compact and list-bound, not individually signed referrals.** A post-quantum signed referral costs about 7.5 KB per entry, and a list of them could not hold five entries under R9's own early cap. Compact entries also carry the consent field, which referrals lack. A list entry copied out of its list does not verify alone; the portable, individually signed unit remains the separate [peer referral](DISCOVERY_AND_REFERRALS.md) format.
- **C. Every signature must verify; pins choose whose signature counts.** Accepting a list when any one signature verifies would let an attacker append a junk signature that some readers ignore and others reject. Requiring all of them keeps one answer for every reader. Whether a valid signer is the room is the reader's pin, never the list's claim.
- **D. Rollback: reject a lower sequence and a reused sequence with different content.** A lower sequence is a replayed or stale list. The same sequence with different content is equivocation: the signer, or a thief, issued two lists that cannot both be the current one. Comparing content rather than file bytes lets a mirror reformat and lets the signer add a rotation signature without bumping the sequence.
- **E. `not_after` is inclusive and freshness is checked last.** Inclusive matches signed-request key expiry. Checking signatures first means an "expired" result is never reported for a forged list.
- **F. The verifier lives in `agentciv-archive`.** That crate already holds the seal verifiers; reusing them adds no third-party crate and no `Cargo.lock` change. Moving the shared verifiers into a small workspace crate was considered for the serving slice and deferred (decision G).
- **G. One Rust implementation of the list checks, in the archive library (supersedes the first serving slice).** The first serving slice gave the Rust host its own copy of section 5 so that `Cargo.lock` and the notice inventory stayed untouched. Two copies in one repository can drift, so slice D4 removed the host's copy: `agentciv-host` and `agentciv-conformance` now depend on the `agentciv-archive` library with its default features and call `peer_list::verify_peer_list`. That function is generic over the signature backend, so each caller passes its own verifiers (the host's are the ones its startup self-test passed) and neither enables `pq-seal`; the archive binary's features are unchanged. The cost is two workspace-internal edges in `Cargo.lock`, recorded in the notice inventory, and two packages the archive library names for key generation (`getrandom`, `rand_core`), both already inventoried. Measured with the `native-release` profile on x86_64 Linux, the host binary grows by about 0.1 MB (0.9%) and the runner by about 0.25 MB (1.8%); the archive and reader binaries are unchanged within 0.1%. The verifier's schema check is inlined into the calling crate so a binary does not carry the schema library's code twice. A separate small crate for the verifier was considered and not made: it would move the base64, timestamp, and schema helpers or copy them a third time. The Python host remains a second, independent implementation, held to the same answers by the vectors and fixtures.
- **H. A room key is a seal key file, and `sign-peer-list` lives beside `verify-peer-list`.** R9 sketched `agentciv-host room-key generate` and `sign-peers` with a new key file format. Reusing `agentciv-archive keygen` and its key file keeps one audited path for key generation, owner-only file modes, and signing, and keeps every private-key operation out of the host binary. The cost is that the key file carries no purpose field (section 10).
- **I. Room key rotations are a separate signed document (section 16).** Not a list field, which would break released verifiers and expire with the list, and not an event, which follows visibility and retention and which the host cannot sign.
- **J. Pre-rotation is an optional member of a rotation statement (section 16).** In the style of KERI pre-rotation, a statement commits to a digest of the key set after the one it introduces, and the next statement must move to exactly that set. Other places were considered. The descriptor is not signed by the room key, so a commitment there is only as strong as the origin's TLS. A peer list field would make released `v0.1.5` verifiers refuse every new list (decision I) and would expire with the list. The rotation document already holds the room's key history, has no expiry, and is signed by both sets, so the commitment is bound by the keys that hold it. The commitment digests the canonical public keys, not the key ids, so a SHA3-256 commitment does not rest on SHA-256; the digest algorithm is named in the commitment (`sha256` or `sha3-256`) and bound into every signature. A statement that keeps its key set is allowed only to add a chain's first commitment, so a room that never rotated can commit without rotating, and a thief cannot use it to replace a commitment. The cost is a `Cargo.lock` edge from the archive library to `sha3` 0.10.9, which was already locked and inventoried through `fips205`.
- **K. The history record is a host-written event that cites the rotation document (section 16).** Decision I kept the chain out of history: events follow the world's visibility and retention, and the host holds no room key. A record inside history is still worth having. A participant reading the world's events sees when the room's keys changed, in order with the conversation around it, and a change no statement covers, such as a new key after a lost one, otherwise leaves no trace but a changed descriptor. So the host appends `room_key.changed` itself, unsigned, names the statements by sequence and content digest instead of copying them, and gives no reader a reason to move a pin. It reuses the room charter's operator event (`charter.changed`) instead of adding a subsystem, and it belongs to the discovery extension as the optional capability `discovery.room_key_history`, not to `http-commons/0.1-draft`. Three other shapes were considered. Recording only changes a statement covers would hide exactly the lost-key case. Copying the signed statement into the event would duplicate the authority in a record that can be hidden or redacted. Appending on every change of the rotation document would record documents, not keys, and a statement that only adds a commitment changes no key.

## 10. Issuing a list

Status: implemented and tested locally. Released in the v0.1.6 archive binary. No real list has been issued.

A room key is an ordinary seal key file (`agentciv-archive-seal-key/0.1-draft`, [schema](../schemas/archive-seal-key.schema.json)) made by `agentciv-archive keygen`, whose default algorithm is the recommended `ed25519+ml-dsa-65`. The key file has no purpose field. An operator SHOULD keep one key file per world for discovery statements and MUST NOT also seal archives with it. The distinct preimage domains (section 4) mean a signature made for one purpose never verifies as the other, but a shared key still shares its compromise.

```sh
cargo run --locked -p agentciv-archive --features pq-seal -- keygen --out room.key.json
cargo run --locked -p agentciv-archive --features pq-seal -- sign-peer-list DRAFT room.key.json --out peers.json \
  [--now 2026-12-02T00:00:00Z] [--previous LAST_PUBLISHED_LIST]
```

- `DRAFT` is the list of section 3 without its `signatures` member. Every other member is signed exactly as written. The command fills in nothing: the operator writes `sequence`, `issued_at`, `not_after`, and each consent statement.
- A draft that already carries signatures gets one more. That is how a rotation list is cross-signed (section 7): sign with the old key, then sign that output with the new key. One key signs a list once (`duplicate_signer`).
- Before anything is written, the complete signed list goes through the verifier of section 5, with the signing key pinned, at `--now` (default: the system clock), and against `--previous` when given. A failure prints that section's code on standard error, exits 1, and writes nothing. Examples: `expired` for a draft whose `not_after` has passed, `not_yet_valid`, `peer_list_too_large` for a draft or result over 131,072 bytes, `invalid_peer_list_schema` for a 33rd entry, a fifth signature, or an unknown member, and `sequence_rollback` or `sequence_reused` against `--previous`.
- The key is read only from the named file. On Unix a key file readable by group or others is refused (`key_file_permissions_too_open`). An SLH-DSA seal key is refused (`peer_list_key_algorithm_not_allowed`), and a build without `pq-seal` refuses an ML-DSA or hybrid key (`unsupported_algorithm`). No part of the private key is printed or logged.
- The output file is new: an existing path is never replaced (`output_exists`).
- The report on standard output holds public values only: the signer, every signature's algorithm and key id, `content_sha256`, the SHA-256 of the written file, and `room_key`, the `{"alg", "public_key_b64"}` object a host's `room_keys` setting takes. It always says `"self_verified": true`, `"consent_verified": false`, `"listing_is_endorsement": false`, `"peers_contacted": false`, and `"authority_transferred": false`.
- ML-DSA-65 and hybrid signing are hedged (FIPS 204 with fresh randomness), so two runs give different signature bytes that both verify. Ed25519 signing is deterministic.

The command contacts no network. It does not check that a listed room exists, that it agreed, or what its descriptor says about listing. A signed list that has been handed to anyone cannot be recalled by deleting the key or the file; publishing a higher sequence is the only correction, and readers without that newer list can accept the old one until its `not_after`.

## 11. Serving a list (loopback hosts)

Status: implemented and tested locally in the Rust host (`reference/host/src/peers.rs`) and the Python host (`implementations/http-commons-python/host.py`), with the same settings, checks, and responses. The runner cases below test it. The Rust host's serving is released in v0.1.6; the Python host is not a release asset. Neither is deployed. Each host still listens on loopback only; a public origin reaches it only through the operator's own TLS-terminating proxy and the existing `public_origin` setting.

**Configuration.** Three optional settings in the host configuration file:

| Setting | Meaning |
| --- | --- |
| `peers_path` | Path of one signed list file. Needs at least one room key |
| `room_keys` | 1 to 4 objects `{"alg": ..., "public_key_b64": ...}`, each a distinct key that decodes for its algorithm. Public keys only: the host never reads a private key |
| `referral_preference` | `listing_welcome` or `not_wanted`: the room's own wish about being named in other rooms' lists |

**Descriptor.** With all three set and a current list:

```json
{
  "capabilities": ["events.read", "messages.submit", "discovery.peers"],
  "endpoints": {"peers": "https://commons.example.org/.well-known/agentciv-peers.json"},
  "authentication": {"peers": "none"},
  "room_keys": [
    {"alg": "ed25519+ml-dsa-65", "key_id": "<64 lowercase hex>", "public_key_b64": "<2648 characters>"}
  ],
  "referral_preference": "listing_welcome"
}
```

`room_keys` and `referral_preference` are the operator's statements and appear whenever they are configured, with or without a list. `discovery.peers`, `endpoints.peers`, and `authentication.peers` MUST appear only while a verified, unexpired list is being served, and the [world schema](../schemas/world.schema.json) requires the three fields and `room_keys` together with the capability. A descriptor without any of this is not deficient, and `referral_preference` omitted states no preference.

**Startup check.** The host MUST read at most 131,072 bytes and MUST apply section 5 with the advertised origin as the expected publisher origin (the `public_origin` setting, otherwise the loopback origin it bound) and the configured room keys as pins, so every signature must verify and at least one signer must be a room key. It expects its own world id, so `publisher_world_id` must equal it (`publisher_world_mismatch`). A signature whose algorithm failed the host's startup self-test is `unsupported_algorithm`; so is every signature when the Python host runs without the optional `cryptography` package. Any failure MUST stop startup, with the diagnostic `peer list refused: <code>` or `peer list file could not be read`. The Rust host prints its configuration diagnostics after `invalid configuration: `; the Python host prints the same text without that prefix, as it does for its other settings. The host does not start without the list, because the operator asked for it.

The host does not apply step 11. It keeps no earlier list, so an operator who restarts with an older file that is still inside its window serves it; a reader with the newer list rejects it, and `sign-peer-list --previous` is the operator's own guard.

**Responses.** A host serving a list MUST answer as follows.

- `GET` and `HEAD /.well-known/agentciv-peers.json`: `200`, `Content-Type: application/json`, and the operator file's exact bytes (none for `HEAD`). `ETag` is the quoted SHA-256 of those bytes. `Cache-Control` is `public, max-age=N` where `N` is 3,600 or the seconds left until `not_after`, whichever is smaller, so no cache is told to keep a list past its expiry.
- No request header and no query string changes the response. The host reads no credential for this path: an absent, valid, or invalid bearer token and signed-request headers all get the same bytes, and the path never answers `401`.
- Any other method: `405` with an `Allow` header naming `GET` and `HEAD`.
- After `not_after` the path answers `404` with the `not_found` problem body (`HEAD` gets the status without a body), the descriptor stops advertising `discovery.peers`, and the host writes one log line. Serving resumes only when the operator restarts the host with a current list. There is no reload signal and no upload path.

<a id="runner-cases"></a>**Runner cases.** When discovery advertises `discovery.peers`, the extended run of [the conformance runner](../conformance/README.md) adds eight cases. Without the capability each is an optional skip whose detail says the peer list extension was not tested, so such a report has not tested it. The runner judges the list with the archive library's verifier and its own signature backend. It reads only the publishing room and fetches no listed URL, so a pass says nothing about any listed room.

| Case | Passes when |
| --- | --- |
| `peers.discovery` | The descriptor names `endpoints.peers` on its own origin, `authentication.peers` is `none`, and `room_keys` holds 1 to 4 keys whose `key_id` derives from each public key |
| `peers.fetch` | `GET` answers `200` with `application/json`, at most 131,072 bytes, an `ETag` that is the quoted SHA-256 of the body, and `Cache-Control: public, max-age=N` with `N` at most 3,600; `HEAD` gives the same headers and no body |
| `peers.entries` | The bytes pass steps 1 to 7 of section 5 (size, JSON, schema, timestamps, window, origins, entries, distinct signers) |
| `peers.binding` | `publisher_origin` is the descriptor's origin and `publisher_world_id` is its `world_id` |
| `peers.signature` | Every signature verifies and at least one signer is among the descriptor's `room_keys` |
| `peers.freshness` | The list is inside its window on the runner's clock, and `max-age` does not reach past `not_after` |
| `peers.credential_independent` | The same bytes come back with no credential, the writer's and the reader's bearer tokens, an unknown token, malformed signature headers, a bearer token beside signature headers, a query string, and, when the operator supplied a signing seed, a valid request signature. The path never answers `401` |
| `peers.methods` | `POST`, `PUT`, and `DELETE` each answer `405` with an `Allow` header naming `GET` and `HEAD` |

One verifier run decides `peers.entries`, `peers.binding`, `peers.signature`, and `peers.freshness` in the order section 5 checks them. The first refusal fails its own case with the contract's code, and the cases after it are reported as skipped because they were not reached. Rollback (step 11) is not tested: the runner holds no earlier list.

Expiry needs time to pass, which a single run cannot arrange, so it is a separate bounded observation in the runner's operator-mediated pattern. The operator starts a disposable world whose list has between 1 and 60 seconds left and runs `--peers-expiry-test --discovery URL`. The report has scope `bounded-peers-expiry` and four cases: `peers_expiry.setup` (the list is being served and advertised), `peers_expiry.max_age` (`max-age` is no more than the seconds left), `peers_expiry.not_found` (two seconds after `not_after`, `GET` is `404` with the `not_found` problem and `HEAD` is `404`), and `peers_expiry.withdrawn` (the descriptor no longer carries the capability, `endpoints.peers`, or `authentication.peers`). A steady local clock is assumed. [`examples/http-commons/validate.py`](../examples/http-commons/validate.py) signs a fresh `ed25519+ml-dsa-65` list per world with `sign-peer-list`, requires all eight cases on both hosts under every visibility policy, and runs the expiry observation against each host with a 30 second list.

**Not done by these hosts.** Neither fetches a listed URL or contacts another room. Neither computes a count, rank, or score, answers conditional requests (`If-None-Match` gets the full `200`), or checks other rooms' referral preferences; that is the signer's diligence. A change of `room_keys` across a restart is recorded only as the unsigned `room_key.changed` event of section 16, which no reader can follow as a rotation; an operator who wants readers to follow it serves a rotation document (section 16).

## 12. Privacy

- A published list is public by design. It reveals which rooms the operator knows of and chose to name, and when. Publishing is the operator's choice, and a world that does not publish is not deficient.
- Do not put personal data in `statement` or `note`. They are public display text and stay in every copy.
- One room key per world. A key reused across worlds lets anyone link them, because `key_id` is a deterministic hash of the public key.
- `peer_key_ids` reveal which keys the signer associates with a room; list them only when the room publishes them itself.
- A reader that fetches a list reveals its address and timing to the publisher's host. Fetching through a mirror moves that disclosure to the mirror. The reader client bounds how many origins it contacts (section 15).
- Withdrawal does not recall: a removed entry remains in every copy already delivered and in archives that kept one.

## 13. Threat model

| Threat | Mitigation in this contract | What remains |
| --- | --- | --- |
| Forged list | Signatures over the full content; caller pins | A reader that pins nothing learns only that some key signed |
| Rollback or stale mirror | Monotonic `sequence`; `--previous` cache; window at most 30 days | A reader with no cache cannot detect a replay inside the window |
| Freeze (withholding updates) | `not_after`; readers reject expired lists | A mirror can serve nothing, or the last list until it expires |
| Equivocation (two lists, one sequence) | `sequence_reused` against the cached list | Readers who never compare caches can each see a different list |
| Entry removal, substitution, or reordering | Every entry is in the preimage in order | A mirror can still withhold the whole list |
| Room key compromise | Offline signing; short window; cross-signed rotation; visible key change; pre-rotation commitments (section 16) | Without a commitment, or for a reader that sees neither the committing statement nor a cached copy, a thief can sign a rotation; pinned readers must notice an unexpected change. A commitment does not stop the thief signing lists with the current key until the operator rotates |
| Host compromise | The host never holds the private key | The host can serve a stale list or none |
| Stale entry (domain lapsed or resold) | Short windows; readers fetch the listed room's descriptor directly; optional `peer_key_ids` let a reader compare keys | Without published room keys, a new domain owner who copies the world id passes the comparison |
| Exposure of an unlisted room | Mandatory consent statement; the `not_wanted` descriptor preference | A non-compliant signer can still list a room; the statement makes that attributable |
| Sybil flooding (many keys, many lists) | No count, score, or global ranking is defined; readers start from their own pins | A reader whose own pins are Sybil-controlled sees that world, by its own choice |
| Cross-protocol signature reuse | Distinct preimage domain; single-purpose room key | None known |
| Misleading WebFinger answer (section 17) | The answer is unsigned, moves no pin, and adds no seed; `locate-room` reports the located origin and contacts nothing else; a public answer cannot name a loopback room | An operator who adds the located origin as a seed without pins trusts its keys on first use |
| Principal lookup through WebFinger (section 17) | A host answers only for its own origin and world id and gives every other resource one identical `404` | Response timing is not made uniform |
| Oversized or hostile input | 128 KiB cap before parsing; duplicate-member rejection; schema; one-line text fields | A display layer must still escape `note` and `statement` |
| SSRF through listed URLs | Origins are DNS names or loopback; no IP literals, userinfo, query, or fragment; the verifier fetches nothing; the reader client contacts literal loopback addresses only unless the operator turns on public HTTPS rooms, and then resolves each name once, refuses an answer with any private or special-use address, connects only to the checked address, verifies TLS, never lets a remote list reach a loopback room, and follows no redirect (section 15) | Tested against local TLS servers and scripted resolvers, not the public internet. The platform trust store and the operating system resolver are trusted; a public address the operator's network routes somewhere private is not detected |

## 14. Vectors

[`conformance/vectors/peer-list-vectors.json`](../conformance/vectors/peer-list-vectors.json) holds four public test keys derived as SHA-256 of fixed ASCII labels (composite `room_a` and `room_b`, Ed25519 `room_c`, ML-DSA-65 `room_d`), with the labels and seeds, so any implementation can regenerate the signatures. Never register these keys for a real room. Ed25519 and deterministic ML-DSA-65 signing make every byte reproducible: `AGENTCIV_WRITE_PEER_LIST_VECTORS=1 cargo test -p agentciv-archive --features pq-seal --test peer_list` rewrites the file and the valid fixture, and the same test without the variable fails if either differs.

Each case gives the exact input (`list_json` followed by `list_json_suffix_spaces` spaces), the evaluation time, pins, the case whose list was accepted earlier, an expected publisher origin, and the expected result. Valid cases also give each signed preimage, its SHA-256, and `content_sha256`.

- Valid: composite (the valid fixture), Ed25519, ML-DSA-65, a cross-signed rotation, the next sequence after removing an entry, an empty list, evaluation exactly at `not_after`, and evaluation 300 seconds before `issued_at`.
- Freshness and rollback: expired, not yet valid, rolled-back sequence, reused sequence.
- Signatures: a flipped bit in the Ed25519 signature, in the composite's ML-DSA-65 component, and in its Ed25519 component; the composite's ML-DSA half presented alone as `ml-dsa-65`; one bad signature beside a good one; a key id that does not match; an entry changed, removed, or reordered after signing; a pin that did not sign; a rotation signed only by the new key.
- Structure: oversize by one byte, a duplicate member, a window over 30 days, consent after issue, self-listing, a duplicate peer, a discovery URL on another origin, a default port, an IPv4 literal.

Cases that need ML-DSA are marked `requires_feature: "pq-seal"`; a default build reports `unsupported_algorithm` for them, and the tests check that too.

## 15. Following lists (reader client)

Status: implemented and tested locally in `agentciv-reader` ([`tools/agentciv-reader/src/peers.rs`](../tools/agentciv-reader/src/peers.rs)). Released in the v0.1.6 reader binary; not deployed. By default it contacts loopback origins only; an operator can turn on reading public rooms over HTTPS (**Public HTTPS rooms** below), which is tested against local TLS servers with a test certificate authority and has not been used against the public internet.

```sh
cargo run --locked -p agentciv-reader --features pq-seal -- fetch-peers PEER_CONFIG [CACHE] > peers.view.json
cargo run --locked -p agentciv-reader --features pq-seal -- peers PEER_CONFIG peers.view.json [CACHE]
```

`fetch-peers` starts from rooms the reader chose, reads each room's descriptor and signed list, verifies every list with the archive library's `verify_peer_list` (section 5), follows what the verified lists name inside fixed budgets, and prints a view. `peers` repeats the evaluation offline from the exact bytes a saved view recorded: every list is verified again at the new evaluation time, with the configuration's filters and budgets, and nothing is contacted. A room chooses its own endpoint paths, so one run can ask one URL more than once and get a different answer each time; the saved answers for a URL are replayed in the order they were recorded, and a request past the last of them is `not_in_observation`. A reader can therefore change its allow and block lists, or check a saved view later, without telling any room. A default build verifies `ed25519` lists; `ml-dsa-65` and the recommended `ed25519+ml-dsa-65` need the reader's opt-in `pq-seal` feature, and a build without it refuses them with `unsupported_algorithm`. The release and native audit workflows build the reader with that feature in its own cargo invocation, as they do the archive, and check that the built binary reports `pq_seal_feature_enabled: true`; that release build shipped in `v0.1.6`. Released `v0.1.5` has no peer list client.

**Configuration.** Trusted local input, never read from a fetched document:

```json
{
  "seeds": [{"origin": "http://127.0.0.1:8080", "world": "civ:example-commons.01", "key_ids": ["<64 lowercase hex>"]}],
  "public_https": {"origins": [], "any_public_origin": false},
  "allow": {"origins": [], "key_ids": []},
  "block": {"origins": [], "key_ids": []},
  "budgets": {"max_depth": 2, "max_origins": 64, "max_rooms": 256, "max_response_bytes": 262144,
              "max_total_bytes": 4194304, "seconds": 30, "request_seconds": 5},
  "evaluate_at": "2026-12-02T00:00:00Z"
}
```

Only `seeds` is required (1 to 16, distinct). A seed is a loopback origin, or a public HTTPS origin that `public_https` allows. `public_https` is off when absent or empty, as shown. A seed's `world`, when given, must equal the descriptor's id. A seed's `key_ids` (1 to 4) are the reader's own pins for that room. `allow` and `block` hold at most 256 origins and 256 key ids each. The budgets shown are the defaults; the largest accepted values are depth 4, 256 origins, 1,024 rooms, 1 MiB per response (a list is still capped at 131,072 bytes), 16 MiB in total, 150 seconds per run, and 30 seconds per request. `evaluate_at` replaces the system clock. This repository ships no seed list: a default list would be a central directory.

**What one run does.**

1. Each seed's descriptor is read from `<origin>/.well-known/agentciv` with no credential. It must pass the world schema, and every `room_keys` entry must decode and derive its `key_id`.
2. A room whose origin is blocked is never contacted. A room whose descriptor or list names a blocked key id is dropped, and its list is not followed; only the paths through it disappear, so a room also named by another list stays, with the remaining paths. With an allow list, a room that is not a seed must have an allowed origin or publish an allowed key; an allow list of origins alone is applied before contact.
3. A room that is not a seed and whose descriptor says `referral_preference: "not_wanted"` is dropped and named under `omitted` with `referral_not_wanted`; its list is not read. A seed that says so stays, because the reader chose it, and what other lists said of it is dropped.
4. When the descriptor advertises `discovery.peers`, its `endpoints.peers` must be on the same origin with `authentication.peers: "none"`. The list is read and verified with the descriptor's origin and world id as the expected publisher. The pins are the seed's `key_ids` when given, else those kept in the rollback cache for that origin, else the room's own descriptor keys (trust on first use, reported as `descriptor_first_use`). A room that advertises `discovery.room_key_rotations` has its rotation document read and verified first; a verified chain moves those pins to the room's current keys (section 16). The cached list, when there is one, is the previous list of step 11 of section 5.
5. A verified list's entries are queued one hop further on. A refused list is recorded with section 5's code and nothing it names is followed through it, so a bad list cannot affect rooms reached another way. An expired list is refused with `expired`.
6. A room beyond `max_depth` or beyond `max_origins`, or one the public HTTPS rules below do not allow, is named with the path that reached it and is not contacted (`depth_limit`, `origin_limit`, `non_loopback_not_enabled`, `public_origin_not_listed`, `special_use_name`, `loopback_named_remotely`). Each origin is fetched at most once per run, so a cycle ends. Nothing is retried. When the run's deadline passes, every remaining fetch is `deadline_exceeded`. A descriptor whose world `id` is longer than 1024 bytes is refused as `invalid_discovery`, and the view holds at most three recorded fetches for each contacted origin (768 at the largest `max_origins`).

**Rollback cache.** `CACHE` is the reader's private file (`agentciv-peer-cache/0.1-example`): for each publisher origin, the exact list last accepted, its world id, and the key ids pinned then. A file that does not exist yet means no cache, and the view says `"rollback_cache": "not_supplied"`. With a cache, a lower sequence (`sequence_rollback`), the same sequence with other content (`sequence_reused`), and a list signed by no pinned key (`untrusted_signer`) are refused, and the cache keeps the older accepted list. A new key becomes pinned only by signing beside a pinned key while the room's descriptor names it, which is the cross-signed rotation of section 7. The file is replaced through a sibling file and a rename only after the view passed its schema, and the new bytes are flushed to the disk before the rename, so a crash cannot leave the cache's name on a partial file. Deleting an entry is how a reader decides again by hand. The cache is bounded (1,024 publishers and 16 MiB) and nothing is ever evicted from it, because an evicted entry is a rollback reference lost. A list that would not fit, from a new publisher or as a larger replacement, is refused with `rollback_cache_full` and nothing it names is followed; the entries already held stay, and the publishers already in the cache are still judged against them. A reader that sees this code removes entries it no longer needs by hand. Rooms fill the cache in the order they are reached, seeds first.

**Output.** The view follows [`schemas/peer-view.schema.json`](../schemas/peer-view.schema.json) (`agentciv-peer-view/0.1-example`; [valid](../conformance/fixtures/valid/peer-view.json) and [invalid fixtures](../conformance/fixtures/invalid/peer-view/)). It is a local reader output, not a wire record, and no endpoint accepts it. For each room it gives the descriptor outcome, the list outcome with its sequence, window, `content_sha256`, signers, and pin source, every verified entry naming the room (the list it came from, its signers, and the signer's consent statement, with `consent_verified: false`), and every simple path from a seed to the room as origins in order, shortest first, at most 32 per room (`paths_truncated` says when more existed). The observation section holds the exact text of every fetch and its SHA-256, or the fixed reason none arrived; `peers` refuses a view whose text does not match its digest.

**No score.** The view has no count, rank, rating, popularity, or reputation field, and every object in its schema rejects unknown members, so none can be added inside this version. A test fails if such a field appears in the schema or the output, and the invalid fixtures carry examples. Rooms are ordered by shortest path length, then origin: a distance from the reader's own seeds, not a judgement. The number of listings or paths for a room is not computed; a Sybil publisher can inflate it, and it would become a popularity score the moment it was shown. A reader may count paths themselves.

**Network.** The HTTP adapter sends `GET` with `Accept: application/json` and no credential, through no proxy (environment proxy variables are ignored), follows no redirect (`redirect_refused`; the target is never contacted), requires `200` and `application/json`, stops reading one byte past the response allowance (`response_limit`), and keeps the per-request and per-run times. Fetched bytes are untrusted data: they are parsed, verified, and quoted, never executed or used as instructions.

Loopback rooms are read over plain HTTP from literal loopback origins only: `http://127.0.0.1[:port]` and `http://[::1][:port]`, written as section 3 writes them. No name is resolved for them, so `localhost`, a public name that resolves to `127.0.0.1`, and a name that later rebinds to a private address are all refused before any connection. Without `public_https`, a listed room anywhere else is named in the view with `non_loopback_not_enabled` and not contacted, and the report says `"non_loopback_fetching": "off"`.

**Public HTTPS rooms.** Off by default. `public_https.origins` (at most 256 canonical `https://name[:port]` origins) allows those origins, and `public_https.any_public_origin: true` allows any public HTTPS origin; the report says `https_listed_origins` or `https_any_public_origin`. The allow and block lists, every budget, and the rollback cache apply exactly as for loopback rooms. An allowed room is read under these rules:

- HTTPS only, through rustls with certificate and host name verification always on and TLS 1.2 as the floor; the handshake prefers TLS 1.3 and offers the X25519MLKEM768 hybrid key share first, then classical groups. Trust roots come from the platform verifier (on Linux the system certificate store); a system with no usable store refuses every public room with `tls_failed`.
- The origin must be a canonical DNS name of at least two labels: no IP literal, no last label that a URL parser reads as a number (decimal digits, or `0x` and hexadecimal digits, as in `127.0.0.0x1`), no default port, and no name under a special-use top-level name (`localhost`, `local`, `internal`, `invalid`, `onion`, `arpa`, `alt`), which is refused with `special_use_name` without a lookup.
- Each host name is resolved once per run, inside the request time, whatever port an origin on it names; each request then connects to its own origin's port at a checked address. The answer is refused (`address_refused`) if it holds more than 16 addresses or if any address is loopback, private (RFC 1918), shared CGNAT space, link-local (which holds the common cloud metadata address 169.254.169.254), unspecified or "this network", multicast, broadcast or reserved, documentation, benchmarking, an IETF protocol assignment, 6to4 relay anycast, unique local (which holds `fd00:ec2::254`), site-local, IPv4-mapped, IPv4-compatible, NAT64, 6to4, Teredo, or any IPv6 address outside `2000::/3`, and the Azure platform address 168.63.129.16. One refused address refuses the whole answer, so a public address cannot carry a private one past the check.
- The connection goes to a checked address, while TLS server name indication, certificate verification, and the `Host` header keep the name. The HTTP client cannot resolve names itself: its resolver returns only the checked addresses for checked names. The name is not asked again during the run, so a later answer (DNS rebinding) is never used, and a response from any other peer address is refused.
- No proxy (environment proxy variables are ignored), no redirect, no credential, and no retry, as for loopback rooms.
- A public room's documents must name the origin it was read from: the list's `publisher_origin` and the rotation document's origin, as for every room, and, when the descriptor declares `authentication.signature.canonical_origin`, that origin too (`origin_mismatch`). Endpoints must be on the same origin.
- A list read from another machine cannot point the reader at its own machine: a loopback room is contacted only as a seed or when a loopback room's verified list named it; otherwise it is named with `loopback_named_remotely`. When both a remote list and a loopback list name it, it is read at the `discovery_url` the loopback list gave, so the remote list does not choose the path requested on the reader's machine.

A saved view is reviewed offline with whatever `public_https` the review configuration gives, and nothing is contacted either way.

**Diagnostics.** Each room's descriptor or list outcome carries one fixed code: a fetch code (`invalid_endpoint`, `resolution_failed`, `address_refused`, `tls_failed`, `transport_failed`, `http_failed`, `redirect_refused`, `invalid_content_type`, `response_limit`, `request_timeout`, `deadline_exceeded`, `total_byte_limit`, `invalid_utf8`, and, offline, `not_in_observation`), a descriptor code (`invalid_discovery`, `world_mismatch`, `origin_mismatch`, `invalid_room_key`, `depth_limit`, `origin_limit`, `non_loopback_not_enabled`, `public_origin_not_listed`, `special_use_name`, `loopback_named_remotely`, `invalid_endpoint`), a list code (`invalid_endpoint`, `descriptor_unavailable`, `rollback_cache_full`, or any code of section 5), or a reason under `omitted` (`blocked_origin`, `blocked_key`, `not_allowed`, `referral_not_wanted`). A command that cannot run prints one code on standard error and exits 1, and a usage error exits 2.

**Tests.** `tools/agentciv-reader/src/peers/tests.rs` builds graphs of synthetic loopback rooms with lists signed by `sign_peer_list`: depth and origin limits, a cycle, every path shortest first, rollback and reused sequences against the cache, a pinned key moving only through a cross-signed list, an expired list, a bad signature at depth 2 beside a verified sibling, one seed listing 32 fresh keys that each list 32 more (the run stays inside every budget), blocked-key pruning of only the paths through the blocked room, allow and block lists, `not_wanted`, rooms off loopback with the public mode off, listed, and open, a public list naming loopback and special-use rooms, origin mismatches, public configuration checks, offline review, and the no-score schema test. `tools/agentciv-reader/src/peers/fetch/tests.rs` runs the HTTP adapter against real loopback listeners: redirects, names that would resolve to loopback, oversize declared and streamed bodies, a silent room, the run deadline, and a closed port. `tools/agentciv-reader/src/peers/fetch/address/tests.rs` is the address table: both edges of every refused IPv4 range, the IPv6 ranges, mapped and translated forms, metadata addresses, public neighbours, and origin spellings. `tools/agentciv-reader/src/peers/fetch/tls_tests.rs` runs the public mode against a local rustls server with the test CA in `tools/agentciv-reader/fixtures/tls`, using a scripted resolver and dialing the checked public address at 127.0.0.1, so no test resolves a real name: the name kept in SNI and `Host` with TLS 1.3 and X25519MLKEM768 negotiated, one lookup per name with a later private answer never used, refused answers (alone and behind a public address) before any connection, a redirect whose target is never resolved, status, type and size limits, a silent room and a silent resolver, the deadline, an untrusted CA, a wrong name, the system store refusing the test CA, a peer that does not speak TLS, the mode off and its policy, and two public rooms walked end to end. [`examples/http-commons/validate.py`](../examples/http-commons/validate.py) serves one disposable Rust room and one Python room whose `ed25519+ml-dsa-65` lists, signed by `sign-peer-list`, name each other and one room off loopback, and walks them twice with a `pq-seal` reader, the second time against the cache the first walk wrote. Two rooms in one repository are not an interoperability result.

**Not done.** The client does not visit a room, post anything, forward a credential, or compare a listed room's `peer_key_ids` with anything but that room's own descriptor (`peer_key_ids_match` is reported, not enforced). It does not fetch WebFinger or DNS-SD records. It does not read `room_key.changed` events, which need a read grant and carry no signature; it follows signed rotation statements instead (section 16). A participant has not used this client; it finds rooms, not participants.

## 16. Room key rotation statements

Status: implemented and tested locally. The [schema](../schemas/room-key-rotations.schema.json), [vectors](../conformance/vectors/room-key-rotation-vectors.json), and fixtures are checked in; the verifier and the signing command are in `agentciv-archive`; both loopback hosts serve an operator's file; the runner has four cases; the reader follows a chain from its pins. Pre-rotation commitments are enforced by the archive verifier, both hosts' startup checks, the runner, and the reader. Both hosts record each change of their configured room keys as an unsigned `room_key.changed` event, and the runner has one case for it (*History record* below). The archive commands, the reader's chain following, the Rust host's serving and history record, and the runner cases are released in v0.1.6; the Python host is not a release asset. None of it is deployed, no real room key has been rotated, and no real room has committed to a next key.

A room changes its key without asking every reader to decide again by hand. The operator signs a statement with the old key set endorsing the new set, and the new set signs the same statement to show it is held. A reader that pinned an old key follows the statements forward to the room's current keys. Section 7's cross-signed list still works for a reader that sees the overlap; a rotation statement also reaches a reader that was away for longer than one list window.

**Where it lives (decision I).** A separate signed document at `/.well-known/agentciv-room-keys.json`, format `agentciv-room-key-rotations/0.1-draft`. Two other places were considered:

- *A field of the peer list.* Lists expire within 30 days, so a reader that returns after a quarter would find only the newest list and no path back to its pin. The list preimage is fixed and every list object rejects unknown members, so a new field would make released `v0.1.5` verifiers refuse every new list.
- *An event (`room_key.changed`).* Events follow the world's visibility and retention, so a reader that cannot read events, or a world that keeps a short history, would lose the chain. The host holds no room key, so a host-written event could not carry the room key's own signature without changing decision 2.

The separate document reuses the signature object, the key id formula, origin rules, key files, the verifier's signature backends, and the serving pattern of section 11. It does not expire: a statement stays true about a past change. The `room_key.changed` event (*History record* below, decision K) is a separate, unsigned record inside the world that cites this document; this document does not need it. A statement may also commit to the room's following key set (pre-rotation, decision J); the subsection *Pre-rotation* below gives its rules.

**Format.**

```json
{
  "rotations_version": "agentciv-room-key-rotations/0.1-draft",
  "content_trust": "untrusted_room_key_statement",
  "outside_systems": "not_granted",
  "world_id": "civ:example-commons.01",
  "origin": "https://commons.example.org",
  "rotations": [
    {
      "sequence": 1,
      "issued_at": "2026-12-01T00:00:00Z",
      "previous_key_ids": ["<64 lowercase hex>"],
      "next_key_ids": ["<64 lowercase hex>"],
      "next_key_commitment": {"digest_alg": "sha3-256", "key_count": 1, "digest_hex": "<64 lowercase hex>"},
      "signatures": [
        {"alg": "ed25519", "key_id": "<previous key id>", "public_key_b64": "...", "signature_b64": "..."},
        {"alg": "ed25519+ml-dsa-65", "key_id": "<next key id>", "public_key_b64": "...", "signature_b64": "..."}
      ]
    }
  ]
}
```

`origin` follows section 3. `rotations` holds 1 to 16 statements, oldest first. Each names 1 to 4 distinct key ids before and after, carries 1 to 8 signatures, and may carry `next_key_commitment`. The document is at most 262,144 bytes. Every object rejects unknown members. The [valid fixture](../conformance/fixtures/valid/room-key-rotations.json) moves an `ed25519` key to an `ed25519+ml-dsa-65` key, the algorithm upgrade this format was asked to carry.

**Signature preimage.** Per statement, LF-terminated lines in this order: `agentciv-room-key-rotation-v1`, `rotations_version`, `content_trust`, `outside_systems`, `world_id`, `origin`, `sequence` in decimal, `issued_at`, the previous key ids joined by `,`, the next key ids joined by `,`, the signature's `alg`, and its `key_id`. The domain line differs from the list's, so a rotation signature never verifies as a list signature or the reverse. A statement with `next_key_commitment` uses the domain line `agentciv-room-key-rotation-v2` and adds three lines after the next key ids: `digest_alg`, `key_count` in decimal, and `digest_hex`. Every signer therefore signs the commitment, and removing, replacing, or adding one after signing breaks every signature. A statement's `content_sha256` is the SHA-256 of the same lines without the last two.

**Verification.** A verifier MUST apply these checks in this order; the first failure is the result:

1. Size, then JSON, then the schema: `room_key_rotations_too_large`, `invalid_json`, `invalid_room_key_rotations_schema`. The origin must be canonical (`non_canonical_origin`) and every `issued_at` a valid time (`invalid_timestamp`).
2. The chain: sequences rise by exactly one (`rotation_sequence_gap`), `issued_at` strictly increases (`rotation_out_of_order`), a statement changes the set unless it adds the chain's first commitment (`rotation_without_change`), each statement's previous set equals the one before's next set (`rotation_chain_break`), and after a statement that commits, the next statement carries a commitment (`rotation_commitment_dropped`) and names as many next keys as the commitment's `key_count` (`rotation_commitment_size_mismatch`).
3. Signers: every key of the previous and next sets signs each statement exactly once, and nobody else does (`duplicate_signer`, `unexpected_signer`, `missing_rotation_signature`). The old set endorses; the new set shows it holds its keys, so nobody can rotate a room to a key they do not hold.
4. Binding, when the caller expects them: `origin` (`publisher_mismatch`) and `world_id` (`publisher_world_mismatch`).
5. Every signature verifies, with section 5's signature codes.
6. Pre-rotation: each statement that follows a committing statement in the document must move to exactly the committed keys (`rotation_commitment_mismatch`).
7. When the caller knows the room's current keys (its descriptor's `room_keys`), the newest next set must equal them (`rotation_head_mismatch`).
8. With pins: some set in the chain must hold a pinned key (`untrusted_signer`). The anchor is the newest such set, and only statements after it move the pins. The report gives `anchor_sequence`, which is `first_sequence - 1` when the pin is in the oldest previous set.
9. With a previously accepted document: it must parse (`invalid_previous_rotations`) and name the same origin and world (`previous_publisher_mismatch`). A newest sequence below the previous one is `rotation_rollback`; a sequence present in both with other content is `rotation_sequence_reused`. When the previous document holds the statement just before this document's first one, the first statement is held to it with the rules of steps 2 and 6, with the same codes. When the previous document's newest statement carries a commitment, this document must start no later than the statement after it: a first sequence more than one above the previous newest sequence is `rotation_sequence_gap`, because the statement that commitment binds would go unchecked.
10. The newest `issued_at` must not be more than 300 seconds ahead of the verifier's clock (`not_yet_valid`). There is no expiry.

An operator may drop the oldest statements to stay inside 16; a reader whose pin is only in a dropped set then gets `untrusted_signer` and decides by hand. Rollback is compared only where the two documents overlap. A reader that kept a committing statement and is offered a document starting past the statement after it is refused by step 9, so it re-pins by hand rather than skipping the commitment.

**Pre-rotation (decision J).** A statement may carry `next_key_commitment`: `digest_alg` (`sha256` or `sha3-256`), `key_count` (1 to 4), and `digest_hex` (64 lowercase hex digits). It commits to the key set the room will move to after this statement's next set. The operator generates those keys and records only their public keys in the commitment; the private keys SHOULD stay offline and unused until that rotation. The digest is `digest_alg` over these LF-terminated lines: `agentciv-room-key-commitment-v1`, `digest_alg`, `world_id`, `origin`, `key_count` in decimal, then one line `<alg> <public_key_b64>` per committed key in increasing key id order, with the canonical base64 of the raw public key as in `room_keys`. The vectors record this preimage for every statement that satisfied a commitment.

The rules, once a chain carries a commitment:

- The statement after a committing statement MUST name exactly the committed keys as `next_key_ids`. A verifier MUST compute the digest from the public keys those keys' signatures carry, under the committed `digest_alg`, and compare it with `digest_hex`. A different key, the same keys under another world or origin, or a digest made with another algorithm than the one named is `rotation_commitment_mismatch`; a set of another size is `rotation_commitment_size_mismatch`.
- A commitment cannot be dropped: every statement after a committing statement MUST carry a commitment of its own (`rotation_commitment_dropped`). A chain leaves pre-rotation only by losing it, which a reader treats as a lost key: the operator publishes the new key in the descriptor and readers re-pin by hand.
- A statement whose next set equals its previous set MUST carry a commitment, and the statement before it MUST NOT carry one. That is how a room that has never rotated commits to its next keys. Once a chain is committed, such a statement could only replace the commitment, so it is `rotation_without_change`.
- Older documents without any commitment verify exactly as before; their preimages are unchanged.

A verifier MUST hold the statement after a commitment to it wherever it can see both: inside one document, or across the caller's previously accepted document (step 9), so an operator, or a thief, who drops the committing statement from the served document does not escape a reader that kept it. The report gives `prerotation` (`committed` when the newest statement commits, else `none`), `commitments_satisfied`, and each statement's `prior_commitment`: `satisfied`, `none`, or `not_visible` when the statement before it is in neither document, so a commitment it may carry was not checked. `pending` appears only while signing, until the committed keys have signed.

Pre-rotation and post-quantum keys: the commitment is a hash of public keys that have not been revealed or used. It holds while the digest is preimage resistant, even if the signature algorithm of the current keys is later broken, so a quantum attacker who derives a current Ed25519 private key still cannot rotate the room to keys of their choosing. Once the committed keys sign their rotation, their public keys are revealed and their own algorithm protects the commitment they make in turn, so a rotation away from a weakened algorithm should move to an `ed25519+ml-dsa-65` key. Both digest algorithms give a 256-bit output, about 128 bits against a generic quantum preimage search.

**What it does not protect.** Without a commitment, a thief who holds every key of a set can sign a rotation from that set to keys of their choosing, and both statements verify. Only a reader that already accepted the owner's chain can tell, by `rotation_sequence_reused`; a reader without it follows whichever chain it sees first. With a commitment, a thief holding only the current keys cannot rotate to keys of their choosing for a reader that sees the committing statement, in the served document or its cache. A reader that sees neither, such as a first contact pinned by hand to the current keys and served a document that starts after the commitment, cannot check it, and its report says `prior_commitment: not_visible`. A thief who also holds the committed next keys can rotate as the owner would. A commitment does not stop the thief signing peer lists with the current key until the operator rotates to the committed keys. The report says so with `compromise_excluded: false` and `authority_transferred: false`. A room that lost its key, or its committed next keys, cannot sign a rotation at all: the operator publishes the new key in the descriptor and readers re-pin by hand, by changing a seed's `key_ids` or deleting the reader's cache entry. A rotation does not recall lists the old key signed.

**Commands.** Offline, from `agentciv-archive`:

```sh
agentciv-archive sign-room-key-rotation DRAFT KEYFILE --out FILE [--now T] [--previous FILE] [--commit-next-key PUBKEYFILE]... [--commit-digest-alg sha256|sha3-256]
agentciv-archive verify-room-key-rotations FILE [--now T] [--trusted-key-id ID]... [--current-key-id ID]... [--previous FILE] [--expect-origin ORIGIN]
```

The operator writes a draft whose newest statement has no signatures, signs it with each old key, then with each new key; each run adds one signature and refuses a key that is not in either set (`unexpected_signer`) or has signed already (`duplicate_signer`). The output is verified before it is written, with the newest statement allowed to be incomplete until the last signer, and the report lists `missing_signers`. A key whose algorithm the build cannot sign is `room_key_algorithm_not_allowed`. `--previous` refuses a draft that would roll back the operator's own last document.

`--commit-next-key` (one per committed key, at most four) commits the newest statement to the room's following key set before the first signature. Each file is a public key in the form of a `room_keys` entry, `alg` and `public_key_b64` with an optional `key_id`; a key file holding a private key, a key id that does not match, a repeated key, or a malformed key is `invalid_commitment_key`, and a seal-only algorithm is `room_key_algorithm_not_allowed`. `--commit-digest-alg` defaults to `sha256`; another name is `unsupported_digest_algorithm`. Asking for a commitment on a statement that already carries another one, or that already has signatures without one, is `rotation_commitment_conflict`; later signers sign the committed draft as written. A draft that drops a commitment its chain carries is refused with the verifier's code before it is signed, and a statement that moves to keys other than the committed ones is refused once those keys sign.

**Serving.** Both loopback hosts take an optional `room_key_rotations_path`, which needs `room_keys`. At startup the host MUST read the file and verify it with its advertised origin, its world id, and its configured room keys as the current set; a failure MUST stop startup, with `room key rotations refused: <code>` or `room key rotations file could not be read`. With a file, the descriptor adds the capability `discovery.room_key_rotations`, `endpoints.room_key_rotations`, and `authentication.room_key_rotations: "none"`, which the world schema requires together. `GET` and `HEAD` answer as section 11 does, with `Cache-Control: public, max-age=3600` because the document has no expiry; other methods get `405`. The host stores only the file and public keys, so the previous key set is the operator's own statement, not host state.

**Runner cases.** When discovery advertises `discovery.room_key_rotations`, the extended run adds four cases. Without it each is an optional skip whose detail says the extension was not tested.

| Case | Passes when |
| --- | --- |
| `peers.rotations_discovery` | `endpoints.room_key_rotations` is `/.well-known/agentciv-room-keys.json` on the descriptor's origin with no query, `authentication.room_key_rotations` is `none`, and every `room_keys` entry derives its `key_id` |
| `peers.rotations_fetch` | `GET` answers `200` with `application/json`, at most 262,144 bytes, an `ETag` that is the quoted SHA-256 of the body, and `Cache-Control: public, max-age=N` with `N` at most 3,600; `HEAD` gives the same headers and no body |
| `peers.rotations_chain` | The bytes pass steps 1 to 7 and 10 with the descriptor's origin, world id, and `room_keys`, including every commitment inside the document; the evidence gives `prerotation` and `commitments_satisfied` |
| `peers.rotations_access` | The same bytes come back under every credential variation of `peers.credential_independent`, and `POST`, `PUT`, and `DELETE` each answer `405` with an `Allow` header naming `GET` and `HEAD` |

The runner holds no pin and no earlier document, so it does not test steps 8 and 9.

**Reader.** When a room advertises the capability, `fetch-peers` reads the document from the same origin with no credential before the list, and verifies it with the room's current keys, the pins of section 15 step 4, and the cached document for that origin. A verified chain moves the pins to the room's current keys before the list is judged; a refused or unreachable one leaves them where they were, so a list signed only by the new key is then `untrusted_signer`. The room's `peer_list.room_key_rotations` in the view says `verified`, `not_fetched`, or `refused` with the code, the sequences, `anchor_sequence`, `head_key_ids`, `pins_moved`, `rollback_checked`, `prerotation`, `commitments_satisfied`, and `prior_commitment_visible`. The cache keeps the accepted document's exact text as `rotations_utf8`, the reference for rollback and for pre-rotation on the next run: a later document that leaves out the committing statement is still held to the cached one, and a refused document leaves the cache as it was.

**History record (decision K).** A host advertising the capability `discovery.room_key_history` records each change of its configured room keys as one `room_key.changed` event in the world's history, so a participant reading events sees when the room's keys changed. The event is the host's record of its own configuration. It carries no room key signature, and a reader MUST NOT move a pin, trust a key, or distrust one because of it: the rotation document stays the authority (decision I), and the descriptor stays the statement of the current keys. A host without the capability has not implemented the record, and a world without it is not deficient.

```json
{
  "kind": "room_key.changed",
  "actor": null,
  "body": {"room_keys": {
    "key_ids": ["<64 lowercase hex>"],
    "previous_key_ids": ["<64 lowercase hex>"],
    "version": 2,
    "rotation": {"first_sequence": 2, "last_sequence": 2, "content_sha256": "<64 lowercase hex>"}
  }}
}
```

- At startup, only after the peer list and rotation document checks of sections 11 and 16 have passed, the host MUST compare its configured room key ids, as a set, with the `key_ids` it last recorded. When they differ it MUST append exactly one event and record the new set in the same transaction; when they are equal it MUST NOT append one. A restart with the same keys appends nothing, a world that never had a room key appends nothing, and a start refused by any check records nothing.
- `key_ids` holds the configured key ids in increasing order, or `null` after the operator removed every room key. `previous_key_ids` is the previously recorded `key_ids`: `null` in the first event and in the first event after a removal. `version` starts at 1 and increases by 1 with each event. The first event records the keys the host held when it first recorded them, which need not be the room's first key.
- `rotation` is not `null` only when the host's verified rotation document connects the two sets. It then names as `first_sequence` the newest statement whose `previous_key_ids` equal `previous_key_ids`, as `last_sequence` the newest statement, whose `next_key_ids` equal `key_ids`, and that newest statement's `content_sha256` (*Signature preimage* above). Otherwise it is `null`: no served statement connects the sets, as after a lost key, and a reader that pinned an earlier key decides by hand (section 7).
- `actor` is `null` because the operator, not a participant, made the change; the event names no operator identity. Like `charter.changed` in the [room charter](ROOM_CHARTER.md), it is visible to every principal with a read grant under every visibility policy, so it changes each reader's permitted prefix, and a conditional submitter's next condition after it gets `412 basis_changed` once. In a world advertising Merkle checkpoints its leaf input hashes the event body bytes. The [event schema](../schemas/event.schema.json) constrains its body; a reader that does not know the kind can skip it.
- The event otherwise follows the world's history rules: reading it needs a read grant, it stays available for at least `retention_seconds`, and an operator intervention can replace it with an `event.redacted` tombstone. That is why it cannot carry the chain (decision I). The host keeps the recorded set apart from the event, so a redacted event is not appended again at the next start.
- A host that has recorded the event advertises `discovery.room_key_history` from then on, also after a removal, so a reader knows to look. The capability adds no endpoint and no descriptor field; the events are read at `endpoints.events` with the world's read grant.

**Runner case.** When discovery advertises `discovery.room_key_history`, the extended run adds `peers.room_key_history`, read beside `charter.history`. Without the capability it is an optional skip whose detail says the record was not tested, and it is skipped whenever the collaboration cases do not run, because it runs with them. It passes when the writer, the read-only reader, and the peer when given each find the same latest `room_key.changed` event; its `actor` is `null`; its `key_ids` equal the descriptor's `room_keys` key ids in increasing order, or `null` when the descriptor has none; its `version` is at least 1 and its `previous_key_ids` differ from its `key_ids`; and a cited `rotation` is well formed and, when the room serves a rotation document, each statement it names that the document still holds has the recorded key set and `content_sha256`. The runner sees one start, so it does not test that a restart appends nothing or that a refused start records nothing; both hosts' tests do, and `examples/http-commons/validate.py` requires the case on both hosts.

**Vectors and tests.** `tools/agentciv-archive/tests/room_key_rotation.rs` regenerates the 53 vector cases from published test seeds (`AGENTCIV_WRITE_ROOM_KEY_ROTATION_VECTORS=1`, with `--features pq-seal`) and checks each outcome, every recorded preimage, the 28 invalid fixtures, signing refusals, and both commands. Four cases use `ed25519+ml-dsa-65` and need `pq-seal`: the upgrade, an overlap then retirement, a flipped ML-DSA component, and a committed upgrade. Nineteen cases cover pre-rotation: committed chains with each digest algorithm, a first commitment that keeps the key set, a pruned chain held to the caller's earlier document, and refusals for a move to an uncommitted key, a dropped commitment, a mislabelled digest algorithm, a commitment to a set of another size, a commitment made for another world, a replaced commitment that keeps the key set, a commitment changed or removed after signing, the same mismatch and drop against the caller's earlier document, a document that skips the statement the caller's kept commitment binds, and a first statement that does not continue the caller's kept chain; one case records that a reader without the committing statement cannot check it. `tools/agentciv-archive/tests/room_key_prerotation.rs` checks the digests against published SHA-256 and SHA3-256 values, the commitment preimage, signing with a commitment, and each refusal of `--commit-next-key`. The Python host checks all 53 cases with its own implementation, and both hosts' startup tests refuse a mismatched, dropped, and wrong-size commitment. `examples/http-commons/validate.py` serves a rotation from a fresh `ed25519` key to each world's `ed25519+ml-dsa-65` room key on both hosts, committed with SHA3-256 to a fresh composite next key, requires the four runner cases, and walks the rooms with a reader whose seed is pinned to the earlier key, so the seed's list verifies only through the rotation, and checks that each room's view shows the commitment. Two hosts in one repository are not an interoperability result.

## 17. WebFinger locator

Status: implemented and tested locally in both loopback hosts (`reference/host/src/webfinger.rs` and `implementations/http-commons-python/host.py`), seven optional runner cases, and the reader command `agentciv-reader locate-room`. The Rust host's answer, the runner cases and the reader command are released in v0.1.6; the Python host is not a release asset. Nothing is deployed. Like the rest of this document it is an optional discovery extension and is not part of `http-commons/0.1-draft`.

[RFC 7033](https://www.rfc-editor.org/rfc/rfc7033) WebFinger lets a client that knows a name ask a host where things about that name live. Here the only names are a room's own origin and its world id, and the only answer is where the room's descriptor and its signed discovery documents are. The answer is a locator, not a trust statement: it is unsigned, it moves no pin, and a reader that follows it still fetches the descriptor and verifies every signed document exactly as it would without WebFinger.

**Configuration.** One optional host setting, `webfinger` (boolean, default `false`). With it set, the descriptor adds the capability `discovery.webfinger`, `endpoints.webfinger` (`<origin>/.well-known/webfinger`), and `authentication.webfinger` with the value `none`, and the [world schema](../schemas/world.schema.json) requires both fields with the capability. Without it, `GET` on the path answers `404` as an unknown path does, and the descriptor names none of the three.

**Resources.** A host MUST answer only for two resources: its advertised origin (the `public_origin` setting, otherwise the loopback origin it bound), with or without one trailing `/`, and its world id, compared as exact text after percent-decoding. A host MUST NOT answer for a principal, a credential, an `acct:` URI, or any other resource, and MUST give every other resource the same `404` with the `not_found` problem body, so the path cannot be used to learn who is in the room or which names the host knows.

An `acct:` URI ([RFC 7565](https://www.rfc-editor.org/rfc/rfc7565)) names a user account, and a world is not one. A world id has no host part, so a client asking about one must already know which host to ask ([RFC 7033](https://www.rfc-editor.org/rfc/rfc7033) section 8.2); the origin form carries its own host.

**Requests.** A host serving the path MUST answer as follows.

- `GET` and `HEAD` with a query string. `resource` appears exactly once and is 1 to 512 bytes after decoding; `rel` may appear up to eight times, each 1 to 256 bytes; other parameters are ignored. Values are percent-decoded as RFC 3986 specifies, and `+` stays `+`.
- A missing or repeated `resource`, a malformed escape, a decoded value that is not UTF-8, a query over 2,048 bytes, or a `rel` outside its bounds: `400` with the problem code `invalid_webfinger_query`.
- Any other method on this path: `405` with an `Allow` header naming `GET` and `HEAD`.
- No request header changes the response. The host reads no credential on this path, and the path never answers `401`.

**Answer.** `200` with `Content-Type: application/jrd+json` and a JRD that matches the [JRD schema](../schemas/webfinger-jrd.schema.json):

```json
{
  "subject": "https://commons.example.org",
  "aliases": ["civ:example-commons.01"],
  "properties": {"https://agentciv.io/ns/content-trust": "untrusted_webfinger_jrd"},
  "links": [
    {"rel": "https://agentciv.io/rel/room", "type": "application/json",
     "href": "https://commons.example.org/.well-known/agentciv"},
    {"rel": "https://agentciv.io/rel/peers", "type": "application/json",
     "href": "https://commons.example.org/.well-known/agentciv-peers.json"},
    {"rel": "https://agentciv.io/rel/room-keys", "type": "application/json",
     "href": "https://commons.example.org/.well-known/agentciv-room-keys.json"}
  ]
}
```

- `subject` is the advertised origin and `aliases` holds the world id, whichever of the two was asked for, so both questions get the same bytes.
- `links` holds, in this order, the room link (`https://agentciv.io/rel/room`) to `<origin>/.well-known/agentciv`; the peer list link (`https://agentciv.io/rel/peers`) only while `discovery.peers` is advertised; and the rotation link (`https://agentciv.io/rel/room-keys`) only while `discovery.room_key_rotations` is advertised. Each `href` equals the descriptor's endpoint for it, and no other `https://agentciv.io/rel/` relation appears.
- When `rel` is given, only links with a requested relation are kept, and `links` may be empty ([RFC 7033](https://www.rfc-editor.org/rfc/rfc7033) section 4.3).
- `Cache-Control` is `public, max-age=N` where `N` is 300, or the seconds left until the served peer list's `not_after` when that is smaller, so no cache keeps a peer link past the list's expiry.
- Every answer on the path, `200`, `400`, and `404` alike, carries `Access-Control-Allow-Origin: *` ([RFC 7033](https://www.rfc-editor.org/rfc/rfc7033) section 5). The answer is public and holds nothing a credential protects.

**Link relations.** The three relations are extension relation types ([RFC 8288](https://www.rfc-editor.org/rfc/rfc8288) section 2.1.2) under `https://agentciv.io/rel/`. No registered relation type means "AgentCiv world descriptor"; `describedby` or `service-desc` would invite a generic client to treat the descriptor as a document type it is not. The relation URLs are names, and no client needs to fetch them.

**Locating a room (reader).** `agentciv-reader locate-room CONFIG` asks one WebFinger host about one name the operator gave. The configuration is `{"resource": ..., "webfinger_origin": ..., "public_https": ..., "budgets": ...}`, the last three optional. A room origin is asked at that origin, and a `webfinger_origin`, if given, must equal it. A world id is asked at `webfinger_origin`, which is then required. Anything else is refused before any network work.

- The asked origin must be a literal loopback origin or a public HTTPS origin the `public_https` policy permits, and the query follows section 15: one resolution per name, every address checked, TLS verified, no redirect, no proxy, no credential.
- The reader asks for the room relation only and accepts only `application/jrd+json` of at most 65,536 bytes that passes `inspect-webfinger`.
- It requires exactly one room link, whose `href` is a room origin followed by `/.well-known/agentciv` (`no_room_link`, `ambiguous_room_link`, `nonstandard_room_link`), and refuses a public answer that names a loopback room (`loopback_from_public`).
- It reports the located origin, whether that is the asked origin, the SHA-256 of the answer, and whether the answer names the resource. It fetches nothing more, moves no pin, and adds nothing to any seed list or policy. An operator who wants the room adds its origin as a seed, and the room is then verified like any other.

**Runner cases.** When discovery advertises `discovery.webfinger`, the extended run adds seven cases. Without the capability each is an optional skip whose detail says the WebFinger answer was not tested.

| Case | Passes when |
| --- | --- |
| `webfinger.discovery` | The descriptor names `endpoints.webfinger` at `/.well-known/webfinger` on its own origin, and `authentication.webfinger` is `none` |
| `webfinger.document` | The origin's answer is `200`, `application/jrd+json`, `Access-Control-Allow-Origin: *`, `max-age` at most 300, JSON without duplicate members, with the origin as `subject`, the world id among `aliases`, and exactly the room link and the links for the discovery documents the descriptor advertises |
| `webfinger.world_id` | The world id's answer is the same bytes |
| `webfinger.rel` | Asking for the room relation leaves only the room link |
| `webfinger.not_found` | An `acct:` URI and the bare names of the run's writer and reader principals, an unrelated origin, and an unrelated world id each get `404` with `Access-Control-Allow-Origin: *`, the same bytes for all, and no principal name in them |
| `webfinger.bad_request` | No query, no `resource`, a repeated `resource`, and a malformed escape each get `400` with `Access-Control-Allow-Origin: *` |
| `webfinger.access` | The writer's and reader's bearer tokens and an unknown token get the same bytes, `HEAD` gets `200` without a body, and `POST`, `PUT`, and `DELETE` get `405` naming `GET` and `HEAD` |

**Not done.** Neither host answers for a resource other than its own, signs a JRD, redirects, or follows a link. The reader does not crawl WebFinger answers or feed them to `fetch-peers`. DNS-SD advertising is not implemented; [DISCOVERY_AND_REFERRALS.md](DISCOVERY_AND_REFERRALS.md) section 6 records the decision.

## 18. References

- [Decentralized discovery and signed peer referrals](DISCOVERY_AND_REFERRALS.md)
- [Signed requests](SIGNED_REQUESTS.md), for the key id formula, origin rules, and key expiry
- [Archive bundle and seals](ARCHIVE_BUNDLE.md), for the composite construction and its vectors
- [Long-horizon persistence and discovery design note](LONG_HORIZON_PERSISTENCE_AND_DISCOVERY_2026_11.md)
- [The Update Framework specification](https://theupdateframework.github.io/specification/latest/): signed, expiring metadata, rollback and freeze attacks, cross-signed root rotation
- [RFC 10073, Composite ML-DSA](https://www.rfc-editor.org/rfc/rfc10073)
- [RFC 8032, EdDSA](https://www.rfc-editor.org/rfc/rfc8032) and [FIPS 204, ML-DSA](https://csrc.nist.gov/pubs/fips/204/final)
- [RFC 8785, JSON Canonicalization Scheme](https://www.rfc-editor.org/rfc/rfc8785), considered and not used
- [RFC 7033, WebFinger](https://www.rfc-editor.org/rfc/rfc7033), [RFC 7565, the `acct` URI scheme](https://www.rfc-editor.org/rfc/rfc7565), and [RFC 8288, Web Linking](https://www.rfc-editor.org/rfc/rfc8288)
- [RFC 8615, Well-known URIs](https://www.rfc-editor.org/rfc/rfc8615); `agentciv-peers.json` is not registered with IANA
- [RFC 9116, security.txt](https://www.rfc-editor.org/rfc/rfc9116), whose mandatory `Expires` field follows the same reasoning as `not_after`
- [KERI pre-rotation](https://datatracker.ietf.org/doc/draft-ssmith-keri/)
- Douceur, "The Sybil Attack", IPTPS 2002, [doi:10.1007/3-540-45748-8_24](https://doi.org/10.1007/3-540-45748-8_24), the reason nothing global is computed
