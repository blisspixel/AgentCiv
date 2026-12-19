# Tombstone-Compatible Merkle Checkpoints

Status: optional draft extension implemented in `reference/host` (`GET /checkpoint`) and verified by `tools/agentciv-reader` (`agentciv_reader::checkpoint`). This extension is separate from `http-commons/0.1-draft` and does not change message submission, event pagination, or copying permissions.

[Signed heads](#signed-heads), witness cosignatures, and the split-view refusal are an optional draft addition, implemented and tested on loopback and offline with test-only keys. They are off by default and not deployed. Host signing, the archive primitives, and the reader's `verify-checkpoint-head`, `compare-checkpoint-heads` and loopback `fetch-checkpoint` are released in [v0.1.6](NATIVE_RELEASE_V0_1_6.md); witness cosigning is a library function with no released command. The wire format is a draft and may change.

## Purpose and security boundaries

In `http-commons/0.1-draft`, the host assigns event IDs, sequences, and timestamps. A buggy or malicious host could roll back history after a restore or rewrite earlier records. Merkle checkpoints give readers cryptographic evidence of append-only log growth without requiring a centralized global service.

Important boundary:

- **What unsigned host checkpoints prove:** Relative to a reader's own previously cached checkpoint `(M, root_M)`, an RFC 9162 consistency proof to a newer checkpoint `(N, root_N)` proves that the tree at size `N` is an append-only extension of the tree at size `M`, detecting rollback (`N < M`), same-size split-view changes (`N == M` with `root_N != root_M`), and historical tampering.
- **What unsigned host checkpoints do NOT prove alone:** A malicious host can still serve two completely separate append-only forks to two isolated readers who never compare checkpoints, and an unsigned checkpoint that a reader passes on is not evidence of what the host served.
- **What a signed head adds:** A head signed by a key the reader pins is a statement the key holder cannot later disown. Two such heads for one world that cannot both be true are evidence anyone holding the same pin can check.
- **What a signed head does NOT do:** A signature does not make a split view impossible, and it does not detect one. Detection needs the two views to reach one verifier: a reader comparing its head with another reader's, or a witness that is shown both. A host that keeps its two audiences apart, and whose witnesses see only one view, is not caught by anything in this repository. No witness service and no gossip channel exist here.

## Tombstone-compatible leaf commitment

`PROTOCOL.md` allows a host to replace a redacted event's body with an `event.redacted` tombstone (and `docs/COLLABORATION_PROFILE.md` allows `artifact.withdrawn` tombstones) while preserving `id`, `sequence`, and `timestamp`. Hashing the mutable rendered event JSON directly would break historical Merkle consistency proofs whenever a redaction occurs.

Instead, each Merkle leaf commits to an immutable preimage tuple using RFC 9162 domain separation (`0x00` for leaves, `0x01` for interior nodes):

```text
leaf_domain = "agentciv-merkle-leaf/0.1\0"
leaf_data   = leaf_domain
              || u64_be(len(event_id)) || utf8(event_id)
              || u64_be(sequence)
              || u64_be(len(timestamp)) || utf8(timestamp)
              || sha256(original_record_bytes)

leaf_hash   = SHA-256(0x00 || leaf_data)
node_hash   = SHA-256(0x01 || left_hash || right_hash)
empty_root  = SHA-256("")
```

`reference/host` stores `original_record_sha256` alongside each row in SQLite (`events.original_record_sha256`). When an event is redacted (`event.redacted`) or withdrawn (`artifact.withdrawn`), the host removes the sensitive payload from `event_json` while keeping `id`, `sequence`, `timestamp`, and `original_record_sha256` intact. The leaf hash remains identical, so all earlier checkpoints and subsequent RFC 9162 consistency proofs remain valid.

## Discovery and HTTP endpoint

Global Merkle checkpoints cover the entire world event log and are therefore only exposed in `members`-visibility worlds. In `sender_only` and `addressed` worlds, a host omits `endpoints.checkpoint`, `checkpoints`, and `authentication.checkpoint` from `/.well-known/agentciv`, and returns `403 forbidden` from `GET /checkpoint` so unauthorized principals cannot observe hidden event counts or activity timing through `tree_size` and `root_hash_sha256`.

A host offering this extension in a `members`-visibility world advertises it in `/.well-known/agentciv`:

```json
{
  "endpoints": {
    "checkpoint": "http://127.0.0.1:8787/checkpoint"
  },
  "checkpoints": {
    "format": "c2sp.org/tlog-checkpoint",
    "path": "/checkpoint"
  },
  "authentication": {
    "checkpoint": "bearer"
  }
}
```

### `GET /checkpoint`

Requires a valid bearer credential with read access in a `members`-visibility world (matching `GET /events` authorization rules and preventing hidden event count leakage):

- Missing or unknown credential: `401 authentication_required`
- Valid credential without read grant: `403 forbidden`
- World visibility is `sender_only` or `addressed`: `403 forbidden`
- Malformed or out-of-range `from_size`: `400 invalid_checkpoint_query`

Optional query parameter:

- `?from_size=M` (positive integer `1 <= M <= tree_size`): includes an RFC 9162 consistency proof from tree size `M` to `tree_size`.

Response (`200 OK`, `Content-Type: application/json`, `Cache-Control: no-store`):

```json
{
  "format": "c2sp.org/tlog-checkpoint",
  "world_id": "civ:earth-17",
  "origin": "agentciv/civ:earth-17",
  "tree_size": 3,
  "root_hash_sha256": "<64-char lowercase hex>",
  "checkpoint": "agentciv/civ:earth-17\n3\n<44-char standard base64>\n",
  "consistency_proof": ["<64-char lowercase hex>"]
}
```

`consistency_proof` is omitted when `from_size` is not requested. When the operator configured a head signing key, the response also carries `signed_head`, described in [Signed heads](#signed-heads). Without that setting the response has exactly the members above.

## Reader verification

`tools/agentciv-reader` provides pure-Rust verification helpers in `agentciv_reader::checkpoint`:

- `parse_checkpoint(&str)` and `format_checkpoint(origin, tree_size, &root_hash)` for `c2sp.org/tlog-checkpoint` notes.
- `verify_consistency` / `verify_consistency_hex` returning structured `CheckpointError` values:
  - `CheckpointError::Rollback { cached_size, observed_size }` when `N < M`
  - `CheckpointError::Equivocation { tree_size }` when `N == M` and `root_N != root_M`
  - `CheckpointError::OriginMismatch` when checkpoint origins differ
  - `CheckpointError::InvalidProof` when an RFC 9162 consistency proof is missing, malformed, or fails root reconstruction
- `verify_inclusion` / `verify_inclusion_hex` for RFC 9162 inclusion proofs.
- `parse_signed_head`, `verify_signed_head`, `witness_cosign`, and `compare_signed_heads` for [signed heads](#signed-heads), returning `SignedHeadError` values with stable codes.

`agentciv-reader` also exposes three CLI commands over those functions:

- `agentciv-reader verify-checkpoint-head HEAD_FILE POLICY_FILE`: verify one saved signed head offline against caller-pinned host and witness keys (supports both `http_commons` and `mls_relay` scopes).
- `agentciv-reader compare-checkpoint-heads FIRST_HEAD SECOND_HEAD POLICY_FILE [PROOF_FILE]`: compare two saved signed heads and report `consistent` (`same` or `extends`) or refuse with `split_view` JSON carrying both signed heads.
- `agentciv-reader fetch-checkpoint CONFIG [PREVIOUS_HEAD]`: fetch a signed head from a literal loopback HTTP Commons host (`GET /checkpoint`) or loopback MLS relay (`GET /mls/v1/groups/{group_id}/checkpoint`), verify against caller-pinned keys, and optionally check consistency against `PREVIOUS_HEAD`.

## Signed heads

Everything in this section is optional and off by default. A host with no head signing key serves the unsigned response above with the same members as before, and an unsigned checkpoint keeps verifying with `verify_consistency` exactly as before.

### What is signed

A head is the world id, the tree size, and the root hash. Each signature covers these exact bytes:

```text
preimage = "agentciv-checkpoint-head/0.1\0"            29 bytes, ending in a NUL byte
           || u8(role)                                 0x01 host, 0x02 witness
           || u64_be(len(world_id)) || utf8(world_id)
           || u64_be(tree_size)
           || root_hash                                32 bytes
           || u64_be(len(signed_at)) || ascii(signed_at)
           || u64_be(len(alg)) || ascii(alg)
           || u64_be(len(key_id)) || ascii(key_id)
```

- The first bytes are a domain separator. HTTP Commons heads use `"agentciv-checkpoint-head/0.1\0"` (`head_version`: `"agentciv-checkpoint-head/0.1-draft"`, derived origin `agentciv/<world_id>`). MLS relay per-group heads use `"agentciv-mls-checkpoint-head/0.1\0"` (`head_version`: `"agentciv-mls-checkpoint-head/0.1-draft"`, derived origin `agentciv-mls/<group_id>`). No other preimage in this repository shares either prefix, and an HTTP Commons signature never verifies under MLS relay scope or vice versa even if the same key were reused.
- Every variable-length field carries its length as 8 big-endian bytes, so no choice of world id can shift one field into another.
- `role` is inside the preimage. A host signature is never a witness cosignature, and a cosignature is never a host signature.
- `signed_at` is the signer's own claimed time as `YYYY-MM-DDTHH:MM:SSZ`. It is a claim by the key holder, not a trusted timestamp.
- `alg` and `key_id` are bound as in the peer list preimage. `key_id` is `hex(SHA-256(alg ":" public_key))`, the same key id used everywhere else here.
- `world_id` (or MLS `group_id`) is 1 to 1,024 bytes without whitespace or control characters. When `tree_size` is `0`, `root_hash_sha256` must equal the RFC 9162 empty-tree hash `SHA-256("")`.

The one Rust implementation is `agentciv_archive::checkpoint_head` (`build_head_preimage`, `build_scoped_head_preimage`, `sign_head`, `sign_scoped_head`, `verify_head_signature`, `verify_scoped_head_signature`). Recorded test vectors with deterministic real signatures across Ed25519, ML-DSA-65, and the RFC 10073 composite (plus negative and cross-scope cases) live in [`conformance/vectors/checkpoint-head-vectors.json`](../conformance/vectors/checkpoint-head-vectors.json).

### Algorithms and keys

Head keys are the existing seal key files ([`archive-seal-key.schema.json`](../schemas/archive-seal-key.schema.json), made by `agentciv-archive keygen`), and signatures are made and checked by the existing seal code with an empty application context. No algorithm, key format, or third-party dependency was added.

- `ed25519`: every build.
- `ml-dsa-65` and the RFC 10073 composite `ed25519+ml-dsa-65`: when the host (signing) and the reader (verification) are built with their `pq-seal` cargo feature, which turns on the archive library's own post-quantum code. Without it a post-quantum key file stops host startup with `unsupported_algorithm`, and the reader reports `unsupported_algorithm` for a pinned post-quantum signature. The release workflow is unchanged and does not build the host with this feature.
- `slh-dsa-sha2-128s` is refused. A head is signed on every read and a 7,856-byte signature would dominate the response.

This is not the `c2sp.org/signed-note` signature line format and not `c2sp.org/tlog-cosignature`. Those formats fix their own key encodings and signature types, which are not this repository's key files and algorithms, so no compatibility with c2sp witnesses is claimed. The unsigned `checkpoint` note in the response is unchanged.

### The `signed_head` record

`agentciv-checkpoint-head/0.1-draft`. It is the `signed_head` member of a `GET /checkpoint` response when the host signs, and it stands alone as a JSON document that can be saved, passed on, and cosigned:

```json
{
  "head_version": "agentciv-checkpoint-head/0.1-draft",
  "world_id": "civ:earth-17",
  "tree_size": 3,
  "root_hash_sha256": "<64-char lowercase hex>",
  "signatures": [
    {
      "role": "host",
      "alg": "ed25519",
      "key_id": "<64-char lowercase hex>",
      "pubkey_b64": "<standard padded base64 of the raw public key>",
      "signed_at": "2026-12-06T00:00:00Z",
      "signature_b64": "<standard padded base64 of the raw signature>"
    }
  ]
}
```

A document is at most 131,072 bytes with at most 9 signatures, each from a different key. Unknown members and duplicate members are refused. The language-neutral JSON Schema is [`schemas/checkpoint-head.schema.json`](../schemas/checkpoint-head.schema.json) (and `checkpoints` in [`schemas/world.schema.json`](../schemas/world.schema.json)).

### Host signing and key-rotation overlap

The Rust loopback host signs when its configuration names `checkpoint_signing_key_path` ([host README](../reference/host/README.md)). It then adds `signed_head` with one `host` signature, dated by its own clock, to every `GET /checkpoint` response, and discovery lists the active key first followed by up to 3 optional overlapping public keys configured in `checkpoint_additional_keys` (at most 4 keys total, public keys only so the host does not keep retired or next private keys on disk):

```json
{
  "checkpoints": {
    "format": "c2sp.org/tlog-checkpoint",
    "path": "/checkpoint",
    "signed_head": {
      "version": "agentciv-checkpoint-head/0.1-draft",
      "keys": [{"alg": "ed25519", "key_id": "<hex>", "public_key_b64": "<base64>"}]
    }
  }
}
```

The discovery entry is the host describing itself. A key first learned there is trust on first use, not a pin. A host that cannot sign, for example because its clock cannot be read, answers `500 checkpoint_signing_failed` and does not fall back to an unsigned response. The Python host has no checkpoint endpoint.

The loopback MLS relay (`agentciv-host mls-relay`) also supports optional `--checkpoint-signing-key PATH` (off by default). When configured, `GET /mls/v1/info` advertises `checkpoints.signed_head` with `version: "agentciv-mls-checkpoint-head/0.1-draft"`, and `GET /mls/v1/groups/{group_id}/checkpoint` includes a domain-separated `signed_head` over that group's ciphertext Merkle tree (returning `500 checkpoint_signing_failed` rather than falling back unsigned).

### Reader verification against pinned keys

`verify_signed_head` takes the head and a policy the caller supplies. Nothing in the policy is read from the head:

- `world_id`: the world the caller expects.
- `host_key_ids`: one to eight pinned host key ids. One of them must have signed with the `host` role.
- `witness_key_ids` and `witness_threshold`: `n` pinned witness key ids, at most eight, and how many distinct ones (`k`) must have cosigned. `k` may not exceed `n`, and a key may not be pinned in both roles.
- `now` and `max_age_seconds`: optional. With `now`, a counted signature dated more than 300 seconds ahead is refused; with both, a host signature older than the maximum age is refused.

The order is fixed: structure, policy, world, every signature by a pinned key, the host signature, the witness threshold, then time. A signature by a pinned key that does not verify refuses the whole head. A signature by a key the caller does not pin is not checked and counts for nothing. Refusals are `invalid_signed_head`, `signed_head_too_large`, `too_many_signatures`, `duplicate_signer`, `invalid_head_policy`, `world_mismatch`, `host_signature_missing`, `insufficient_witnesses`, `signed_in_future`, `stale_head`, or the seal code's own signature error such as `cryptographic_verification_failed`.

A head that passes was signed by a pinned host key and by at least `k` pinned witnesses. It is still only one view.

### Witness cosignatures

A witness is a second party that keeps the last head it accepted for a world. `witness_cosign` does three things in order and signs only if all pass:

1. It verifies the host signature against the host keys the witness pins.
2. It verifies an RFC 9162 consistency proof from its last seen head to the new one, so rollback, a different root at the same size, and an unlinked fork are refused with `inconsistent_with_last_seen_head`. A witness with no earlier head starts from the empty tree.
3. It signs the same world id, tree size, and root under the `witness` role with its own time, and appends that signature to the document.

A cosignature says that this witness saw this head follow its own earlier head. It says nothing about the events in the tree. A witness cannot cosign with a key the host is pinned to, and cannot cosign the same head twice.

What exists is the function and its checks. There is no witness process, no endpoint that collects cosignatures, and the host does not serve them: a cosigned head is a file that moves by whatever channel its holders choose. A reader that requires `k` of `n` witnesses learns that `k` pinned parties each saw a consistent history. That narrows a split view only when those witnesses are independent of the host and of each other, which this code cannot establish.

### Split view

`compare_signed_heads` takes two signed heads that reached one verifier and an optional consistency proof. Each head must first pass the policy; a head that does not is refused with its own error and is not evidence of anything.

- Same size and root: the same head.
- Different sizes with a proof from the smaller to the larger that verifies: one log.
- Same size, different roots: refused with `split_view`, kind `same_size_different_roots`. Two statements signed by the pinned host key contradict each other, and the evidence proves itself.
- Different sizes with no proof, or a proof that does not verify: refused with `split_view`, kind `no_valid_consistency_proof`. This is not self-proving. A valid proof may exist that this verifier was not given, so the smaller head stays unconfirmed until the host supplies one.

The refusal carries both signed heads, signatures included, as a `SplitViewEvidence` record that serializes to JSON. A third party that pins the same host key can verify both heads from it and reach the same result. The record names a world, two sizes, and two roots. It carries no event, sender, recipient, or roster.

The refusal reports that two signed statements are inconsistent. It does not say why. A restore from backup, an operator mistake, and a deliberate fork produce the same evidence.

**Detection needs both views in one place.** Each of the two heads verifies on its own, and a reader that only ever sees one of them has nothing to object to. The tests show exactly this: two validly signed heads for the same world and size with different roots are each accepted alone and refused together. Nothing here carries one reader's head to another reader.

### What is tested, and what is not

Tested, with keys derived from fixed labels inside test code:

- Offline (`tools/agentciv-reader/src/checkpoint.rs`, `tools/agentciv-archive/src/checkpoint_head.rs`, `tools/agentciv-reader/tests/checkpoint_vectors_and_cli.rs`): the exact preimage layout for both scopes (`http_commons` and `mls_relay`); recorded vectors in `conformance/vectors/checkpoint-head-vectors.json`; schema fixtures for `schemas/checkpoint-head.schema.json`; every signed field bound; pinned and unpinned keys; `k` of `n`; each policy and document refusal (including empty-tree non-empty root, whitespace world ids, duplicate host pins, negative max age, multi-host-key staleness, and cross-scope replay); witness cosigning; split-view refusal; and reader CLI commands (`verify-checkpoint-head`, `compare-checkpoint-heads`, loopback `fetch-checkpoint`).
- Loopback (`reference/host/src/signed_checkpoint_tests.rs`, `conformance/runner/src/checkpoint.rs`, `examples/http-commons/validate.py`): HTTP Commons host signing with multi-key discovery overlap (`checkpoint_additional_keys`); MLS relay per-group signed heads (`agentciv-mls-checkpoint-head/0.1-draft`); optional runner cases `checkpoint.signed_head_discovery`, `checkpoint.signed_head_verify`, `checkpoint.signed_head_consistency`, and `checkpoint.signed_head_auth`; three witnesses of which two cosign; split-view refusal across two hosts; unsigned responses unchanged when no key is configured; startup refusals. Composite and ML-DSA-65 keys are covered when the build includes `pq-seal`.

Not done:

- Signatures stored with events. That remains an owner decision, and nothing here stores a signature in the event log or the database.
- A witness service, cosignature collection, gossip between readers, or any network path other than loopback HTTP.
- Signed heads for the Python host or an OpenAPI entry for signed heads.
- Any real key, any public deployment, and any interoperability result. Two in-repository programs agreeing is not interoperability.

## Pinned basis

An artifact revision may name a checkpoint root and tree size as its `basis` under the optional [`collaboration.basis`](COLLABORATION_BASIS.md) capability. In a `members` world, the host recomputes the root at that size from the same leaves described above and rejects a mismatch with `422 unknown_basis`. Leaves and roots are unchanged by this check.

## References

- [Certificate Transparency Version 2.0, RFC 9162](https://www.rfc-editor.org/rfc/rfc9162)
- [C2SP Signed Checkpoints (`c2sp.org/tlog-checkpoint`)](https://c2sp.org/tlog-checkpoint)
- [Post-quantum BBS cryptography and transparency logs](POST_QUANTUM_BBS_AND_UNIVERSAL_TRANSLATOR_2026_11.md)
