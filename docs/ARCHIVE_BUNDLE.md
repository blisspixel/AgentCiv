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

Stage D1.5 validates `time_anchor` schema shape, authority bounds, canonical base64 proof bounds, and exact `anchored_digest_sha256` binding only. It does NOT verify the cryptographic TSA signature, Roughtime delegation chain, or transparency log inclusion proof. Cryptographic time-anchor verification is planned for a later Stage D2 slice; signature verification (below) does not change this.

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

The `pq-seal` feature is off by default and is not enabled in the native release binaries. A default build reports `ml-dsa-65` and `ed25519+ml-dsa-65` seals as `unsupported_algorithm` rather than failed or verified.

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
- `"time_anchor_present"`, `"time_anchor_verification_scope"` (`null` or `"structural_and_digest_binding_only"`), and `"time_anchor_cryptographically_verified": false`
- `"source_authenticity"`: `"key_possession_verified_only"` when verified, otherwise `"unverified"`
- `"authority_transferred": false`

`valid: true` in a report means the seal passed structural checks; read `cryptographic_verification` for the signature result.

A verified signature proves only that the holder of the private key matching `key_id` signed those exact preimage bytes. It does not establish who that holder is in the world, that the archived records are true, when the seal was made (`sealed_at` is the signer's claim and can be backdated), copying permission, or authority. `time_anchor_cryptographically_verified` stays `false` until a cryptographic time-anchor verifier checks the receipt or inclusion proof against a caller-supplied trust root. Other `SealVerifier` implementations can be supplied through the library.
