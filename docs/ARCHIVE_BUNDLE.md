# Offline archive bundle, draft 0.1

This optional file contract carries selected shared records to a later reader without a live host, SDK, model, or prior runtime. It preserves sources for inspection and reuse. It is separate from `http-commons/0.1-draft` and the [collaboration extension](COLLABORATION_PROFILE.md). An archive bundle is not accepted by either submission endpoint. It does not establish interoperability, useful inheritance, source authenticity, or permission to act.

The [Rust utility](../tools/agentciv-archive/) implements export, validation, and inspection. The [schema](../schemas/archive-bundle.schema.json) and [positive fixture](../conformance/fixtures/valid/archive-bundle.json) describe the language-neutral boundary. Negative shape fixtures live in [the archive fixture directory](../conformance/fixtures/invalid/archive-bundle/). Other implementations can use those files without Rust. The [first experiment](FIRST_EXPERIMENT.md) defines the broader useful-inheritance acceptance case; this offline path supplies the archive component, not the entire experiment.

## Source selection and permission

Export takes two separately supplied local JSON inputs:

| Input | Fields | Meaning |
| --- | --- | --- |
| Snapshot | `world`, `records` | One source world and an ordered array of strings containing exact UTF-8 JSON event representations. These are stored events, not the original HTTP submission bytes. |
| Operator selection | `world`, `audience`, `event_ids` | A matching world, declared recipients, and a distinct nonempty list of events to copy. This trusted local configuration is never taken from an event or artifact. |

Before exporting, the operator must independently establish current copying permission for the selected records and new recipients, and review their payloads for credentials or private material. Read permission, a record's audience, claimed delegation, and instructions inside an artifact do not establish export permission. The utility checks the supplied selection; it cannot authenticate that permission decision or discover secrets inside arbitrary prose. It does not collect credentials, private model traces, or participant configuration. Selected original content is preserved, not silently sanitized.

Only selected records enter the output. Missing selections or mismatched worlds fail. Diagnostics use fixed error codes without echoing source payloads. Bundle `audience` declares intended recipients; it is not an access-control mechanism or portable grant. A recipient receives no identity, membership, credential, office, obligation, or external authority. Copying cannot revoke bytes a recipient already received. Live policy changes and offline copies are different facts.

## Bundle fields

| Field | Required value or meaning |
| --- | --- |
| `protocol_version` | `0.1-draft` |
| `type` | `archive_bundle` |
| `archive_version` | `archive-bundle/0.1-draft` |
| `world` | Source world identifier; every enclosed event must match it. |
| `audience` | Distinct nonempty declared recipient labels. |
| `selection` | `operator-selected` |
| `completeness` | `partial`; no complete-world or complete-visible-history claim. |
| `entries` | Ordered selected entries, each containing `event_id`, `sha256`, and `record_utf8`. |

`record_utf8` is the exact decoded string containing one event's JSON representation. `sha256` is lowercase hexadecimal SHA-256 of that string's UTF-8 bytes, not of its escaped representation in the outer JSON. Whitespace and line endings inside the string affect the digest. Original unknown optional event and record fields survive unchanged. The bundle wrapper and entries reject unknown fields; future wrapper semantics require a declared format change.

Matching hashes establish internal copy consistency. Someone who rewrites a record can also replace its hash. Validation therefore does not authenticate a host, verify authorship, establish truth, or prove that the selection was authorized. Historical actor and source fields remain attributed source data, with structural consistency checked separately.

## Validation and limits

Each input document is limited to 16 MiB. A snapshot or bundle contains at most 256 records; a bundle contains at least one. Each original record is at most 16000 UTF-8 bytes. World, recipient, and selected event labels are nonempty and at most 1024 UTF-8 bytes; recipient and selection lists contain at most 256 unique labels. JSON Schema length limits count characters; runtime byte limits also apply.

Validation rejects invalid UTF-8 or JSON, duplicate JSON member names, unsupported versions, invalid digests, mismatched event IDs or worlds, duplicate event IDs, and non-increasing event sequences. Sequence zero is valid, and gaps are allowed in a partial selection. Known event kinds validate their nested record schemas and actor/source correlation. Artifact revision identities include their author, artifact ID, and revision; two authors using the same artifact ID have separate chains. Duplicate revision identities fail. A stored artifact must include its assigned revision. A redaction or withdrawal tombstone must have an empty body.

Shape validation alone cannot check the JSON inside a string, its digest, byte limits, or relationships between records. Those are required semantic checks. The utility never fetches URLs, opens paths named inside records, extracts packages, runs included code, imports records into a host, or publishes on anyone's behalf.

## Inspection and a successor

The inspector also reports `bundle_sha256` over the exact complete input document. A client that reads the file separately can compare this digest before parsing, detecting a change between inspection and reading. Recomputing entry hashes alone would not detect a replaced but self-consistent bundle. This remains a local copy-consistency check, not a signature or live permission check.

Inspection rebuilds a disposable view from validated originals. It identifies artifact revisions and explicit `derived_from`, objection, and decline targets. An unavailable target is reported as unavailable; the utility cannot distinguish omitted, hidden, deleted, or never-recorded evidence. It adds no information from unselected records and supplies no trust or reputation score.

Withdrawn events retain their event identity and empty body. That body does not reveal an artifact chain or revision, so the inspector must not invent either or restore earlier content. Corrections remain their original messages or revisions. The extension defines no generic correction type, and unknown fields are not automatically interpreted as correction, authority, or delegation. A successor's interpretation belongs in a separate result with references, preserving the original bundle and disagreements.

The provenance distinctions follow [W3C PROV-O](https://www.w3.org/TR/prov-o/): attribution, derivation, quotation, and revision express different relationships. The present bundle does not claim PROV conformance. Optional mappings to a package such as [RO-Crate 1.2](https://www.researchobject.org/ro-crate/specification/1.2/structure.html) remain separate work; packaging metadata does not preserve a remote file's bytes or grant access.

Run the included fixture without a host:

```sh
cargo run --locked -p agentciv-archive -- demo
cargo run --locked -p agentciv-archive -- validate conformance/fixtures/valid/archive-bundle.json
cargo run --locked -p agentciv-archive -- inspect conformance/fixtures/valid/archive-bundle.json
cargo run --locked -p agentciv-archive -- root-digest conformance/fixtures/valid/archive-bundle.json
cargo run --locked -p agentciv-archive -- inspect-seal conformance/fixtures/valid/archive-bundle.json conformance/fixtures/valid/archive-seal.json
cargo run --locked -p agentciv-archive -- verify-seal conformance/fixtures/valid/archive-bundle.json conformance/fixtures/valid/archive-seal.json
cargo run --locked -p agentciv-archive --features pq-seal -- inspect-seal BUNDLE SEAL
```

With reviewed local inputs, `agentciv-archive export SNAPSHOT PERMIT` emits the selected bundle to standard output. Keep scratch files outside the repository, for example on `D:`. Supply output handling through the calling program; the utility does not overwrite a named destination. Archive inspection is not permission to execute an artifact. A verifiable newcomer exercise must check source resolution and its bounded task result separately from JSON acceptance or a claim of understanding.

## Detached archive root seal, draft 0.1

An optional detached sidecar file (`seal_version`: `agentciv-archive-seal/0.1-draft`) binds an archive bundle's exact bytes and canonical record inventory to a declared signing algorithm and public key without modifying the bundle file. Existing `archive-bundle/0.1-draft` files remain unchanged and backward-compatible. The language-neutral schema is [schemas/archive-seal.schema.json](../schemas/archive-seal.schema.json), with positive fixture [conformance/fixtures/valid/archive-seal.json](../conformance/fixtures/valid/archive-seal.json) and negative fixtures in [conformance/fixtures/invalid/archive-seal/](../conformance/fixtures/invalid/archive-seal/).

A detached root seal is an offline file artifact. It is not an AgentCiv envelope, is not accepted by any HTTP Commons or collaboration submission endpoint, and grants no copying, execution, membership, or external authority.

### Canonical root digest

Before sealing or inspecting a seal, the bundle must pass full `agentciv-archive` bundle validation. Given the exact UTF-8 bundle file bytes:

1. `bundle_sha256` is the 64-character lowercase hexadecimal SHA-256 of the exact bundle file bytes.
2. Sort all `(event_id, sha256)` pairs from `bundle.entries` in lexicographic UTF-8 byte order. For each pair, feed `<utf8_byte_len(event_id)>:<event_id>:<sha256>\n` into SHA-256 to produce `canonical_records_sha256`.
3. Compute `root_digest_sha256` as the lowercase hexadecimal SHA-256 of the 4-line ASCII string:

```text
agentciv-archive-root-v1
<bundle_sha256>
<canonical_records_sha256>
<record_count>
```

Each line ends with a single LF (`\n`, `0x0a`), and `<record_count>` is the decimal ASCII entry count.

### ASCII seal preimage

The detached signature covers the fixed-order ASCII preimage (6 LF-terminated lines, 7 newline-delimited segments with a trailing `\n`):

```text
agentciv-archive-seal-v1
<bundle_sha256>
<root_digest_sha256>
<alg>
<key_id>
<sealed_at>
```

`signer_note` and `time_anchor` are excluded from the signed preimage. `signer_note` is untrusted display metadata. `time_anchor` is an optional detached timestamp receipt or log inclusion proof bound to the SHA-256 of the exact ASCII seal preimage.

### Seal fields and supported algorithms

The seal JSON document is bounded to 64 KiB, rejects duplicate JSON member names, and rejects unknown fields (`additionalProperties: false`).

| Field | Required | Meaning |
| --- | --- | --- |
| `seal_version` | yes | `agentciv-archive-seal/0.1-draft` |
| `bundle_sha256` | yes | 64-char lowercase hex SHA-256 of the exact bundle file bytes |
| `root_digest_sha256` | yes | 64-char lowercase hex SHA-256 of the canonical root preimage |
| `preimage_version` | yes | `agentciv-archive-seal-v1` |
| `alg` | yes | One of `ed25519`, `ml-dsa-65`, `ed25519+ml-dsa-65`, or `slh-dsa-sha2-128s` |
| `key_id` | yes | 64-char lowercase hex `SHA-256(alg \|\| ":" \|\| pubkey_bytes)` |
| `pubkey_b64` | yes | Canonical RFC 4648 standard base64 public key bytes |
| `signature_b64` | yes | Canonical RFC 4648 standard base64 detached signature bytes over the ASCII preimage |
| `sealed_at` | yes | RFC 3339 UTC timestamp (`YYYY-MM-DDTHH:MM:SSZ`) |
| `signer_note` | no | Optional plain-text string, at most 256 UTF-8 bytes; untrusted metadata |
| `time_anchor` | no | Optional external trusted-time anchor object bound to `SHA-256(seal_preimage)` |

### Optional trusted-time anchor (`time_anchor`)

A signature alone shows which key signed a seal, not when it was signed: a signer with a private key can backdate `sealed_at` at any later time. For records kept as evidence beyond their live window, an optional `time_anchor` object carries an offline external receipt or transparency log inclusion proof that bounds when the seal preimage existed. Existing seals without `time_anchor` remain valid and backward-compatible.

| Field | Required | Meaning |
| --- | --- | --- |
| `kind` | yes | One of `rfc3161_tsa`, `roughtime`, or `transparency_log_inclusion` |
| `anchored_digest_sha256` | yes | 64-char lowercase hex SHA-256 that must equal `SHA-256` of the exact ASCII seal preimage (`agentciv-archive-seal-v1\n...`) |
| `observed_at` | yes | RFC 3339 UTC timestamp (`YYYY-MM-DDTHH:MM:SSZ`) reported by the external time authority or log |
| `authority` | yes | Non-empty identifier for the TSA, Roughtime server, or transparency log origin (at most 256 UTF-8 bytes, no ASCII control characters) |
| `proof_base64` | yes | Non-empty canonical RFC 4648 standard base64 offline receipt or inclusion proof bytes (at most 16384 decoded bytes) |

`time_anchor` rejects unknown fields (`additionalProperties: false`). Binding `anchored_digest_sha256` to `SHA-256(seal_preimage)` ties the external timestamp to both the archive bundle bytes and root digest (`bundle_sha256`, `root_digest_sha256`) and the seal's algorithm, key identity, and claimed `sealed_at` value without modifying the signed preimage.

Structural inspection validates `time_anchor` schema shape, authority bounds, canonical base64 proof bounds, and exact `anchored_digest_sha256` binding. When the caller also supplies trust roots (a [seal policy](#seal-verification-policy)), `transparency_log_inclusion` and `roughtime` anchors are verified cryptographically as described in [Cryptographic time anchors](#cryptographic-time-anchors). `rfc3161_tsa` anchors are never verified cryptographically by this tool; they stay structural and digest binding only.

Exact decoded key and signature byte lengths per algorithm:

| `alg` | Public key bytes | Signature bytes | Composite layout |
| --- | --- | --- | --- |
| `ed25519` | 32 | 64 | Raw Ed25519 key and signature |
| `ml-dsa-65` | 1952 | 3309 | NIST FIPS 204 ML-DSA-65 |
| `ed25519+ml-dsa-65` | 1984 | 3373 | RFC 10073 `id-MLDSA65-Ed25519-SHA512`: 1952 B ML-DSA-65 key then 32 B Ed25519 key; 3309 B ML-DSA-65 signature then 64 B Ed25519 signature |
| `slh-dsa-sha2-128s` | 32 | 7856 | NIST FIPS 205 SLH-DSA-SHA2-128s |

Base64 fields must use canonical RFC 4648 standard encoding (`+`, `/`, mandatory `=` padding, zero non-canonical trailing bits, no whitespace).

### Signature constructions

The message `M` for every algorithm is the exact ASCII seal preimage bytes above. `key_id` is always computed over the public key bytes exactly as they appear in `pubkey_b64`.

| `alg` | Signature over the preimage | Status in `agentciv-archive` |
| --- | --- | --- |
| `ed25519` | RFC 8032 pure Ed25519 over `M` | Implemented and tested in default builds (`ed25519-dalek` 3.0.0) |
| `ml-dsa-65` | FIPS 204 pure ML-DSA-65 `Sign(sk, M, ctx)` with an empty `ctx` | Implemented and tested behind the opt-in `pq-seal` cargo feature (`ml-dsa` 0.1.2) |
| `ed25519+ml-dsa-65` | RFC 10073 `id-MLDSA65-Ed25519-SHA512` `Composite-ML-DSA.Sign(sk, M, ctx)` with an empty application `ctx` | Implemented and tested behind `pq-seal` |
| `slh-dsa-sha2-128s` | FIPS 205 SLH-DSA-SHA2-128s | Planned; always reported as `unsupported_algorithm` |

For `ed25519+ml-dsa-65`, following RFC 10073 Sections 2.2, 3.2, 3.3, and 4:

1. `M' = Prefix || Label || len(ctx) || ctx || SHA-512(M)`, where `Prefix` is ASCII `CompositeAlgorithmSignatures2025`, `Label` is ASCII `COMPSIG-MLDSA65-Ed25519-SHA512`, and `len(ctx)` is one byte. Seals use an empty `ctx`, so `len(ctx)` is `0x00`.
2. The ML-DSA-65 component signs `M'` with ML-DSA context `ctx = Label`. The Ed25519 component signs `M'`.
3. The public key is `ml_dsa_65_pk || ed25519_pk` and the signature is `ml_dsa_65_sig || ed25519_sig`. The composite private key is the 32-byte ML-DSA seed followed by the 32-byte Ed25519 secret key.
4. Verification succeeds only if both components verify. Any failure is reported with the single code `cryptographic_verification_failed`, without naming the failing component.

Earlier drafts of this document described an Ed25519-first concatenation signed over the raw preimage. No real hybrid seal used that layout (earlier vectors were synthetic placeholder bytes), and it is not accepted.

Ed25519 verification uses `ed25519-dalek` `verify_strict`: it is cofactorless, rejects small-order public keys and `R` values, and rejects non-canonical `S`. Other Ed25519 verifiers (for example WebCrypto or a Python client) can accept a slightly different set of edge-case signatures; the negative vectors below pin the set this tool rejects. ML-DSA signatures may be produced with either the hedged or deterministic FIPS 204 signing variant; verification is the same.

The `pq-seal` feature is off by default for source builds. Published native binaries up to v0.1.4 do not enable it. The release and native audit workflows now build and test the `agentciv-archive` binary with `--features pq-seal` in a separate cargo invocation (so the reader's copy of the library keeps its default features) and assert that the built binary reports `pq_seal_feature_enabled: true`; the first release built this way will be the next one after v0.1.4, which is not yet released. From that release, the native binaries also run `keygen`, `seal`, and `renew` with every algorithm, including ML-DSA-65 and the hybrid (see [Issuing seals and renewals](#issuing-seals-and-renewals)). A default source build reports `ml-dsa-65` and `ed25519+ml-dsa-65` seals as `unsupported_algorithm` rather than failed or verified, and issues only Ed25519.

### Cryptographic test vectors

[conformance/vectors/archive-seal-crypto-vectors.json](../conformance/vectors/archive-seal-crypto-vectors.json) records real seals over the positive bundle fixture for all three implemented algorithms. Each key is a public test key derived as `SHA-256` of a fixed ASCII label, and the file records the label, the seed bytes, the preimage, and (for the composite) the `M'` bytes, so any implementation can regenerate the deterministic signatures. Negative vectors cover a flipped signature bit in each component, a wrong key, a changed `sealed_at`, a non-canonical Ed25519 `S`, a small-order Ed25519 key, an undecodable Ed25519 key, a wrong ML-DSA context, swapped composite component order, components that sign the raw preimage instead of `M'`, an ML-DSA component stripped from a composite and presented as `ml-dsa-65`, and truncated signatures. The same file carries RFC 8032 Section 7.1 tests 1 to 3 and the RFC 10073 Appendix E `id-MLDSA65-Ed25519-SHA512` and `id-ML-DSA-65` known-answer tests with the IETF Trust notice; `agentciv-archive` verifies both RFC 10073 cases with and without the Appendix E context string. The positive seal fixture [conformance/fixtures/valid/archive-seal.json](../conformance/fixtures/valid/archive-seal.json) is the Ed25519 vector, signed by a public test key.

### Structural inspection vs. cryptographic verification

The library and CLI keep structural checks and cryptographic verification separate.

Structural checks cover bundle validity, schema shape, duplicate JSON keys, seal file size, canonical base64, exact algorithm key and signature byte lengths, `key_id` derivation, `bundle_sha256`, `root_digest_sha256`, and (when `time_anchor` is present) time-anchor schema shape, authority/proof bounds, and `anchored_digest_sha256` binding to `SHA-256(seal_preimage)`. A structural failure is an error with its specific code (for example `invalid_signature_length` or `bundle_digest_mismatch`) and no cryptography is attempted.

| Entry point | Structural failure | Signature does not verify | Signature verifies |
| --- | --- | --- | --- |
| `inspect_seal_envelope` (library) | error | not attempted: `"cryptographic_verification": "not_attempted"` | not attempted |
| `inspect_seal_with_verifier` (library) and `agentciv-archive inspect-seal BUNDLE SEAL` | error, nonzero exit | report with `"cryptographic_verification": "failed"` or `"unsupported_algorithm"` and the code in `cryptographic_verification_error`, exit 0 | report with `"cryptographic_verification": "verified"` |
| `verify_seal_envelope` (library) and `agentciv-archive verify-seal BUNDLE SEAL` | error, nonzero exit | error with the code (`cryptographic_verification_failed`, `malformed_public_key`, or `unsupported_algorithm`), nonzero exit | report, exit 0 |

The CLI uses `DefaultSealVerifier`. Reports always include:

- `"structural_checks_passed": true` (a report is produced only after structural checks pass)
- `"cryptographic_verification"`: `not_attempted`, `verified`, `failed`, or `unsupported_algorithm`
- `"cryptographic_verification_error"`: `null` or the specific error code
- `"cryptographic_signature_verified"`: `true` only when `cryptographic_verification` is `verified`
- `"verification_scope"`: `"structural_digest_and_signature"` when verified, otherwise `"structural_and_digest_only"`
- `"pq_seal_feature_enabled"`: whether this build includes the `pq-seal` verifiers
- `"time_anchor_present"` and `"time_anchor_verification_scope"`: `null` without an anchor, `"cryptographic_against_caller_trust_roots"` when the anchor verified, otherwise `"structural_and_digest_binding_only"`
- `"time_anchor_verification"`: `not_present`, `not_attempted` (no policy supplied), `verified`, `failed`, `authority_untrusted`, or `kind_unsupported` (`rfc3161_tsa`), with the specific code in `"time_anchor_verification_error"`
- `"time_anchor_cryptographically_verified"`: `true` only when `time_anchor_verification` is `verified`
- `"time_anchor_attestations"`: the verified time statements (`signer`, `algorithm`, `existed_no_later_than`, `unix_seconds`)
- `"source_authenticity"`: `"key_possession_verified_only"` when verified, otherwise `"unverified"`
- `"authority_transferred": false`

`valid: true` in a report means the seal passed structural checks; read `cryptographic_verification` for the signature result.

A verified signature proves only that the holder of the private key matching `key_id` signed those exact preimage bytes. It does not establish who that holder is in the world, that the archived records are true, when the seal was made (`sealed_at` is the signer's claim and can be backdated), copying permission, or authority. `time_anchor_cryptographically_verified` is `true` only after a time anchor verified against caller-supplied trust roots. Other `SealVerifier` implementations can be supplied through the library.

`inspect-seal` and `verify-seal` take an optional third argument, a seal policy file whose `time_anchor_trust` lists trusted keys. With it, `inspect-seal` reports the anchor outcome in its own fields and never fails because of the anchor. `verify-seal` fails with the specific `time_anchor_*` code when the anchor's authority is trusted and its proof fails; an anchor from an untrusted authority (`authority_untrusted`) or of kind `rfc3161_tsa` (`kind_unsupported`) is reported and is not an error. Without a policy, anchors are `not_attempted`.

### Cryptographic time anchors

A signature shows which key signed, not when. A time anchor adds independent evidence about when the anchored bytes existed. Both verified kinds bind the anchor to `anchored_digest_sha256`, the SHA-256 of the exact ASCII seal (or renewal) preimage, and are checked only against trust roots supplied by the caller. Nothing in a seal, bundle, or record can add a trusted key.

| `kind` | Proof bytes (`proof_base64` decoded) | Verified by `agentciv-archive` |
| --- | --- | --- |
| `transparency_log_inclusion` | A [c2sp.org/tlog-proof@v1](https://c2sp.org/tlog-proof) text proof: the header line, an optional unauthenticated `extra` line (accepted and ignored), `index N`, the RFC 9162 inclusion proof hashes, a blank line, and the [c2sp.org/tlog-checkpoint](https://c2sp.org/tlog-checkpoint) signed note verbatim | Yes: inclusion proof, log signature, and timestamped cosignatures |
| `roughtime` | An [RFC 10049](https://www.rfc-editor.org/rfc/rfc10049) Roughtime version 1 request packet immediately followed by the server's response packet (each starts with `ROUGHTIM` and its length) | Yes: delegation, signed response, Merkle path, and nonce |
| `rfc3161_tsa` | An RFC 3161 timestamp token | No. It would need CMS, X.509 path building, and classical RSA or ECDSA verification, and a classical timestamp does not survive the adversary a post-quantum seal is meant to resist. Reported as `kind_unsupported` |

**Transparency log inclusion.** The logged entry is the 32 raw bytes of `SHA-256(preimage)`; its leaf hash is `SHA-256(0x00 || entry)` and the inclusion proof must reach the checkpoint root (RFC 9162 Section 2.1.3.2). The checkpoint origin must equal `authority`, and a trusted key named after that origin must have signed it. Signature lines follow [c2sp.org/signed-note](https://c2sp.org/signed-note): each starts with U+2014 EM DASH and a space, lines from unknown keys are ignored, and a line from a trusted key that fails to verify rejects the whole note. Time comes only from timestamped checkpoint cosignatures by trusted keys ([c2sp.org/tlog-cosignature](https://c2sp.org/tlog-cosignature)): Ed25519 (`0x04`, signing `cosignature/v1`, `time <t>`, and the checkpoint text) in every build, and ML-DSA-44 (`0x06`, signing the `CosignedSubtree` structure with `start = 0`) with the opt-in `pq-seal` feature. Builds without `pq-seal` ignore trusted `0x06` lines because they cannot verify them. Ed25519 log signatures (`0x01`) authenticate the log but carry no time. A proof without any trusted timestamped cosignature fails with `time_anchor_not_timestamped`. `observed_at` must equal one of the verified cosignature times.

**Roughtime.** The request `NONC` must be the 32 raw bytes of `SHA-256(preimage)`, and a request `SRV` tag, if present, must name the trusted long-term key. The verifier checks the RFC 10049 Section 5.4 properties: the `CERT` delegation signature by the trusted long-term key with context `Roughtime v1 delegation signature` and a zero byte, `MINT <= MIDP <= MAXT`, the `SREP` signature by the delegated key with context `Roughtime v1 response signature` and a zero byte, and the Merkle path from `SHA-512(0x00 || request packet)[:32]` to `ROOT`. `observed_at` must equal `MIDP`. The attested bound is `MIDP + RADI`, the end of the server's uncertainty interval. RFC 10049 Appendix B's example responses were signed with older capital-T `RoughTime` context strings; RFC Errata ID 9238 (Reported) records this, and this tool follows the normative Section 5 strings, so it rejects those examples and accepts the erratum's replacements.

**What a verified anchor proves.** Given trust in the listed log, witness, or Roughtime keys, the anchored preimage digest existed no later than each attested time. It does not prove when the seal's signature bytes were produced (the preimage does not contain the signature), that a log or server reported time honestly beyond that trust, that the archived records are true, or anything about identity or authority. A dishonest trusted log, witness, or server, or the compromise of its key, can produce a false time. An anchor is itself a signature, so it weakens with its own algorithm.

Anchor failures use these codes: `time_anchor_proof_malformed`, `time_anchor_authority_mismatch`, `time_anchor_authority_untrusted`, `time_anchor_kind_unsupported`, `time_anchor_signature_invalid`, `time_anchor_log_unauthenticated`, `time_anchor_inclusion_invalid`, `time_anchor_nonce_mismatch`, `time_anchor_delegation_invalid`, `time_anchor_not_timestamped`, and `time_anchor_time_mismatch`.

### Renewal seals

A renewal seal ([schemas/archive-seal-renewal.schema.json](../schemas/archive-seal-renewal.schema.json), `renewal_version`: `agentciv-archive-seal-renewal/0.1-draft`) re-seals the same bundle root under a possibly newer algorithm while keeping every earlier file unchanged. It signs its own preimage:

```text
agentciv-archive-renewal-v1
<bundle_sha256>
<root_digest_sha256>
<prior_seal_sha256>
<alg>
<key_id>
<sealed_at>
```

`prior_seal_sha256` is the lowercase hex SHA-256 of the exact bytes of the previous link file: the original seal, or the previous renewal. Because the previous file includes its signature and any time anchor, the renewal commits to them; reformatting a previous file (even whitespace) breaks the chain. Algorithms, key and signature encodings, `key_id`, `signer_note`, and `time_anchor` follow the seal rules above, and a renewal's `time_anchor.anchored_digest_sha256` is the SHA-256 of the renewal preimage. The positive fixture is [conformance/fixtures/valid/archive-seal-renewal.json](../conformance/fixtures/valid/archive-seal-renewal.json), with negative fixtures in [conformance/fixtures/invalid/archive-seal-renewal/](../conformance/fixtures/invalid/archive-seal-renewal/). `sealed_at` on a renewal is the renewer's claim and is never used as time evidence.

### Seal verification policy

The policy file ([schemas/archive-seal-policy.schema.json](../schemas/archive-seal-policy.schema.json), `policy_version`: `agentciv-archive-seal-policy/0.1-draft`, fixture [conformance/fixtures/valid/archive-seal-policy.json](../conformance/fixtures/valid/archive-seal-policy.json)) is local configuration chosen by whoever verifies. It is never read from a seal, bundle, or record, and the tool ships no built-in weak dates.

| Field | Meaning |
| --- | --- |
| `evaluation_time` | Optional fixed time for reproducible checks. Without it the command-line tool uses the current system time. |
| `weak_algorithms` | Up to 16 entries `{alg, weak_after, note?}`, each algorithm at most once. `alg` is a seal algorithm or `ml-dsa-44`. An algorithm counts as weak at and after `weak_after`, wherever it is used, including time-anchor signatures. Marking `ed25519` does not mark `ed25519+ml-dsa-65`; list the composite separately to treat it as weak. |
| `time_anchor_trust.checkpoint_vkeys` | Up to 32 c2sp.org/signed-note verifier keys of type `0x01`, `0x04`, or `0x06`. A key named after a log origin authenticates that log. |
| `time_anchor_trust.roughtime_servers` | Up to 32 `{name, public_key_b64}` Roughtime long-term Ed25519 keys. `name` must equal the anchor `authority`. |

Malformed policies fail with `invalid_policy`, `invalid_trust_root`, `invalid_evaluation_time`, or `policy_too_large` (64 KiB).

### Seal chain verification

`agentciv-archive verify-seal-chain BUNDLE POLICY SEAL [RENEWAL...]` (library: `verify_seal_chain`) takes the links in order. Every link must pass structural checks and signature verification, each renewal must name the exact SHA-256 of the previous file, and any time anchor from a trusted authority must verify. A chain holds the original seal and at most 16 renewals. These failures stop verification and report the code with the zero-based link index (0 is the original seal): for example `renewal_prior_seal_mismatch` (a renewal that does not commit to the exact previous bytes, a missing middle link, or links out of order), `renewal_chain_cycle` (the same file appears twice; with SHA-256 links this is the only way a chain can revisit a link), `renewal_chain_too_long`, `invalid_renewal_schema`, `bundle_digest_mismatch`, `root_digest_mismatch`, `cryptographic_verification_failed`, and any `time_anchor_*` code.

A chain that verifies is then evaluated against the policy at the evaluation time `E`:

1. A link whose signature algorithm is not weak at `E` passes (`algorithm_not_weak`).
2. A link whose signature algorithm became weak at `D <= E` passes only if some later renewal `k` has a trustworthy time attestation `t < D` and `k`'s own signature algorithm was not weak at `t` (`protected_by_renewal`, with `protected_by_link`). The renewal commits to the earlier link's exact bytes, so the attestation shows those bytes, including the old signature, existed before `D`.
3. A time attestation is trustworthy at `E` when its own algorithm was not weak at its attested time and either is not weak at `E` or is itself covered, by the same rule, by a later renewal attested before that algorithm's weak date.
4. Otherwise the link is `unprotected`, with `policy_failure` set to `no_later_renewal`, `renewal_time_not_anchored` (renewals carry only signer-claimed time), `time_anchor_algorithm_weak`, `renewal_algorithm_weak_when_made`, or `renewal_after_weak_date`.

The report lists each link's file digest, prior digest, algorithm, anchor outcome and attestations, `time_basis` (`verified_time_anchor` or `signer_claimed`), weak date, and policy result, plus `policy_satisfied` for the whole chain. The command prints the report and exits 0 only when `policy_satisfied` is `true`. A chain error prints `{"chain_verified": false, "error": ..., "error_link": ...}` and exits nonzero.

An important consequence of rule 3: an anchor signed only with Ed25519 stops counting once the policy marks `ed25519` weak, unless a later renewal covers it. So an Ed25519 seal renewed under any algorithm with only Ed25519 time evidence (Ed25519 log signatures and cosignatures, or Roughtime) cannot satisfy a policy that marks `ed25519` weak; the verifier reports `time_anchor_algorithm_weak` rather than accepting a forgeable time. Carrying evidence across a break of Ed25519 needs a post-quantum time attestation made before the weak date, which today means an ML-DSA-44 checkpoint cosignature (`pq-seal` builds). The renewal vectors include that case: an Ed25519 seal renewed in 2027 under `ed25519+ml-dsa-65` with an ML-DSA-44 witness cosignature still passes with `ed25519` weak from 2030 and evaluation in 2031, and a renewal whose Ed25519 Roughtime anchor is later covered by an ML-DSA-44-anchored renewal also passes.

### Renewal and time-anchor test vectors

[conformance/vectors/archive-seal-renewal-vectors.json](../conformance/vectors/archive-seal-renewal-vectors.json) records exact seal and renewal files, policies, and expected outcomes from public test keys with fixed seeds (deterministic Ed25519, ML-DSA-44, and ML-DSA-65 signatures). Chain cases cover the acceptance case above, a renewal after the weak date, a weak renewal algorithm, signer-claimed time only, Ed25519-only anchors under an Ed25519 weak date, an untrusted anchor authority, an `rfc3161_tsa` anchor, a renewal that does not commit to the exact seal bytes, a missing middle link, links out of order, a repeated link, a renewal over another bundle, a wrong root digest, a flipped renewal signature, an anchor bound to the wrong preimage, a forged trusted cosignature, an altered inclusion proof, and an unknown renewal field. Anchor cases cover verified transparency log and Roughtime anchors, an ML-DSA-44 cosignature (`pq-seal`), and one negative per verification step. The file also carries the RFC 10049 Appendix B responses (expected to fail, with the IETF Trust notice) and the RFC Errata ID 9238 replacement responses (expected to verify). The 16-renewal bound is tested in [tools/agentciv-archive/tests/seal_renewal.rs](../tools/agentciv-archive/tests/seal_renewal.rs).

```sh
cargo run --locked -p agentciv-archive -- verify-seal-chain BUNDLE POLICY SEAL RENEWAL
cargo run --locked -p agentciv-archive -- verify-seal BUNDLE SEAL POLICY
cargo run --locked -p agentciv-archive --features pq-seal -- verify-seal-chain BUNDLE POLICY SEAL RENEWAL
```

### Issuing seals and renewals

`agentciv-archive` can make keys, seals, and renewals on the local machine. These commands read and write local files only: nothing is fetched, sent, or anchored on a network service.

```sh
agentciv-archive keygen [--alg ALG] --out KEYFILE
agentciv-archive seal BUNDLE KEYFILE --out SEAL [--sealed-at YYYY-MM-DDTHH:MM:SSZ] [--signer-note TEXT] [--time-anchor ANCHOR.json]
agentciv-archive renew BUNDLE KEYFILE PRIOR --out RENEWAL [--sealed-at ...] [--signer-note ...] [--time-anchor ...]
```

| `--alg` | Builds that can issue it | Notes |
| --- | --- | --- |
| `ed25519+ml-dsa-65` | `pq-seal` | Recommended default, and what `keygen` uses when `--alg` is omitted. RFC 10073 hybrid: forging it needs both Ed25519 and ML-DSA-65 broken |
| `ml-dsa-65` | `pq-seal` | FIPS 204 alone |
| `ed25519` | every build | Classical only; plan to renew under a post-quantum algorithm |

A build without `pq-seal` fails `keygen` without `--alg` with `unsupported_algorithm` instead of quietly choosing a classical key; pass `--alg ed25519` explicitly to make one. `slh-dsa-sha2-128s` is never issued. The native release workflow builds the archive binary with `pq-seal`, so release binaries from the next release after v0.1.4 include these commands and can issue all three algorithms. Published binaries up to v0.1.4 do not include issuing at all, and any build without `pq-seal` issues only `ed25519`.

**Key file.** `keygen` writes a versioned JSON key file (`key_file_version`: `agentciv-archive-seal-key/0.1-draft`, schema [schemas/archive-seal-key.schema.json](../schemas/archive-seal-key.schema.json), fixture [conformance/fixtures/valid/archive-seal-key.json](../conformance/fixtures/valid/archive-seal-key.json) with a public test key) and prints only its public part.

| Field | Meaning |
| --- | --- |
| `key_file_version` | `agentciv-archive-seal-key/0.1-draft` |
| `alg` | `ed25519`, `ml-dsa-65`, or `ed25519+ml-dsa-65` |
| `key_id` | `SHA-256(alg \|\| ":" \|\| pubkey_bytes)` in lowercase hex, the same `key_id` its seals carry |
| `created_at` | `YYYY-MM-DDTHH:MM:SSZ` from the local clock when the file was made; not evidence of anything |
| `pubkey_b64` | Canonical base64 public key, laid out as in a seal |
| `private_key_b64` | Canonical base64 private key: the 32-byte RFC 8032 Ed25519 secret key, the 32-byte FIPS 204 ML-DSA-65 seed `xi`, or for the hybrid the 64-byte RFC 10073 private key (ML-DSA-65 seed, then Ed25519 secret key) |

Reading a key file rejects unknown or duplicate members, a wrong version, a non-canonical `created_at` or base64, a wrong private key length, and a `pubkey_b64` or `key_id` that the private key does not derive (`invalid_key_file`, `invalid_created_at`, `invalid_base64`, `invalid_private_key_length`, `key_material_mismatch`). A key file for an algorithm this build cannot issue fails with `unsupported_algorithm`. Key files are bounded to 16 KiB (`key_file_too_large`).

**File handling.** Every output (key file, seal, renewal) is written to a temporary file in the destination directory, flushed, and then hard-linked into place, so no reader sees a partial file and an existing path is never replaced (`output_exists`, checked before a key is generated or anything is signed). The destination file system must support hard links; FAT and exFAT do not (`output_unwritable`). On Unix the key file is created with mode `0600`, and `seal` and `renew` refuse a key file with any group or other permission bit (`key_file_permissions_too_open`); `0400` is accepted. On Windows the tool does not set or check permissions: the key file inherits the access control list of its directory, so keep it in a directory only you can read, such as your user profile. Neither platform's check covers the owning account, backups, synchronization services, or copies. There is no passphrase encryption. Protection at rest relies on these file permissions and on the operator's own disk encryption. Keep the key file offline (for example on removable media or a machine that is not networked) except while sealing, and do not put it in a synchronized folder or a repository. The tool zeroizes private key buffers it holds when they are dropped, as a best effort: process memory, swap, crash dumps, and file system copies are outside its control. New keys come from the operating system random number generator (`getrandom`); if it fails, `keygen` stops with `randomness_unavailable`, and so do `seal` and `renew` with an ML-DSA-65 or hybrid key.

**Signing.** `seal` builds the [seal preimage](#ascii-seal-preimage) and `renew` the [renewal preimage](#renewal-seals), and both sign it with the constructions in [Signature constructions](#signature-constructions). Ed25519 is deterministic. ML-DSA-65 (alone and inside the hybrid) uses the hedged FIPS 204 `ML-DSA.Sign`, the standard's recommended default, through the `ml-dsa` crate's own `sign_randomized`: each signature mixes in 32 fresh bytes from the operating system random number generator (`getrandom`), which hardens signing against fault and side-channel attacks. Issued ML-DSA-65 and hybrid signatures are therefore not byte-reproducible: signing the same bundle twice gives two different valid files. Verification is unaffected. The library keeps a deterministic mode (the crate's `sign_deterministic`, `rnd` = 32 zero bytes) only so the recorded test vectors regenerate exactly; the command line never uses it. `--sealed-at` defaults to the local clock. Either way it is the signer's claim, reported as `"sealed_at_basis": "signer_claimed"`. Every issued file is checked with the same verifier `verify-seal` and `verify-seal-chain` use before anything is written (`"self_verified": true`); a file that does not verify is not written (`self_verification_failed`).

`renew` takes the previous link, the original seal or an earlier renewal, and refuses it unless it passes structural checks for the same bundle and its own signature verifies in this build. A prior-link failure prints `{"issued": false, "error": CODE, "error_link": "prior"}` and exits nonzero, so it is not mistaken for a bundle problem. The renewal commits to the exact bytes of that file, so keep it byte for byte.

**Time anchors.** Issuing never asks a time-stamping service, Roughtime server, or transparency log for anything. The report's `preimage_sha256` is the digest an anchor must bind. The preimage depends only on the bundle, algorithm, `key_id`, and `sealed_at`, not on the signature, so a caller who later obtains an anchor for that digest can run the same command again with the same `--sealed-at` plus `--time-anchor ANCHOR.json` (a `time_anchor` object as in [the table above](#optional-trusted-time-anchor-time_anchor)) and get a seal with the same preimage and the anchor attached. For Ed25519 the signature bytes are identical; for ML-DSA-65 and the hybrid the new file carries a different, equally valid signature, so keep the anchored file and renew that one, because a renewal commits to exact file bytes. The anchor's `anchored_digest_sha256` must equal that preimage digest (`time_anchor_digest_mismatch`), its shape is checked (`invalid_time_anchor`, `time_anchor_file_too_large` at 32 KiB), and it is reported as `"time_anchor_verification": "not_attempted"`: issuing binds it but does not judge it. Verify it with `verify-seal` or `verify-seal-chain` and a policy holding the trust roots you choose.

The issuing report also carries `kind`, `alg`, `key_id`, `bundle_sha256`, `root_digest_sha256`, `record_count`, `prior_seal_sha256`, `file_sha256` (the digest a later renewal commits to), `pq_seal_feature_enabled`, `"source_authenticity": "key_possession_only"`, `"authority_transferred": false`, and `written`. `keygen` prints `key_file_version`, `alg`, `key_id`, `pubkey_b64`, `created_at`, `key_file`, `key_file_permissions` (`unix_mode_0600` or `inherited_from_directory_not_checked`), and `"private_key_printed": false`.

**What issuing does and does not establish.**

- Key custody is the operator's. Whoever holds a key file can make seals under its `key_id`; AgentCiv keeps no copy, cannot revoke a key, and publishes no key list. After a leak, stop using the key and renew what matters under a new key. A verifier cannot tell a thief's later seal from yours by the signature, and only time anchors made before the leak can separate them.
- A verified seal shows that the holder of the key signed those exact preimage bytes. It does not show who the holder is, that they had authority over the records, that the records are true, that copying is permitted, or when the signature was made.
- Withdrawal cannot recall a seal. Deleting a key file, a seal, or a renewal does not remove copies that others already hold, and those copies keep verifying. A renewal adds a link; it never replaces an earlier one.
- A `key_id` is a stable pseudonym. Using one key for seals in different worlds links them.

[conformance/vectors/archive-seal-issuing-vectors.json](../conformance/vectors/archive-seal-issuing-vectors.json) records key files built from the public test keys in the crypto vectors, the exact seal and renewal file bytes issued from them (the seals equal the positive crypto vectors), and invalid key files with expected codes and whether the schema alone rejects them. The tests in [tools/agentciv-archive/tests/issue.rs](../tools/agentciv-archive/tests/issue.rs) also regenerate every valid seal chain file in the renewal vectors byte for byte, anchors included, from the recorded key derivations.

Status: renewal seals, the policy, chain verification, transparency log and Roughtime anchor verification, and offline issuing of keys, seals, and renewals are implemented and tested. Issuing is not in any released binary yet (the release workflow builds it, with `pq-seal`, into the next release after v0.1.4), and AgentCiv has not created a project key or issued a real seal. Nothing issues time anchors, no AgentCiv log or witness is deployed, and no real Roughtime server response or real transparency log checkpoint has been checked by this tool beyond the RFC 10049 erratum examples. RFC 3161 verification and SLH-DSA remain unimplemented.
