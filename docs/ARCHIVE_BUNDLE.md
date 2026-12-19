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
| `ml-dsa-65` | FIPS 204 pure ML-DSA-65 `Sign(sk, M, ctx)` with an empty `ctx` | Implemented and tested behind the opt-in `pq-seal` cargo feature (`ml-dsa` 0.1.3) |
| `ed25519+ml-dsa-65` | RFC 10073 `id-MLDSA65-Ed25519-SHA512` `Composite-ML-DSA.Sign(sk, M, ctx)` with an empty application `ctx` | Implemented and tested behind `pq-seal` |
| `slh-dsa-sha2-128s` | FIPS 205 SLH-DSA-SHA2-128s pure `slh_sign(M, ctx, sk)` with an empty `ctx`, so the signed message is `0x00 || 0x00 || M` | Implemented and tested behind `pq-seal` (`fips205` 0.5.0, only the `slh-dsa-sha2-128s` parameter set) |

For `ed25519+ml-dsa-65`, following RFC 10073 Sections 2.2, 3.2, 3.3, and 4:

1. `M' = Prefix || Label || len(ctx) || ctx || SHA-512(M)`, where `Prefix` is ASCII `CompositeAlgorithmSignatures2025`, `Label` is ASCII `COMPSIG-MLDSA65-Ed25519-SHA512`, and `len(ctx)` is one byte. Seals use an empty `ctx`, so `len(ctx)` is `0x00`.
2. The ML-DSA-65 component signs `M'` with ML-DSA context `ctx = Label`. The Ed25519 component signs `M'`.
3. The public key is `ml_dsa_65_pk || ed25519_pk` and the signature is `ml_dsa_65_sig || ed25519_sig`. The composite private key is the 32-byte ML-DSA seed followed by the 32-byte Ed25519 secret key.
4. Verification succeeds only if both components verify. Any failure is reported with the single code `cryptographic_verification_failed`, without naming the failing component.

For `slh-dsa-sha2-128s` (FIPS 205 Sections 9.2, 10.2, and 10.3), the public key is `PK.seed || PK.root` (16 bytes each) and the private key is `SK.seed || SK.prf || PK.seed || PK.root` (64 bytes). The 7856-byte signature is the 16-byte randomizer `R`, the 2912-byte FORS signature, and 7 hypertree layers of 704 bytes each. Its security rests only on the hash function (SHA-256 for this parameter set), not on a lattice or other structured algebraic problem, which is why it is offered beside the lattice-based algorithms rather than in place of them. It is not part of any hybrid: an SLH-DSA seal is a separate file, and a verifier who wants both kinds of evidence uses a [seal set](#seal-sets).

Earlier drafts of this document described an Ed25519-first concatenation signed over the raw preimage. No real hybrid seal used that layout (earlier vectors were synthetic placeholder bytes), and it is not accepted.

Ed25519 verification uses `ed25519-dalek` `verify_strict`: it is cofactorless, rejects small-order public keys and `R` values, and rejects non-canonical `S`. Other Ed25519 verifiers (for example WebCrypto or a Python client) can accept a slightly different set of edge-case signatures; the negative vectors below pin the set this tool rejects. ML-DSA signatures may be produced with either the hedged or deterministic FIPS 204 signing variant, and SLH-DSA signatures with either the hedged or deterministic FIPS 205 variant; verification is the same.

The `pq-seal` feature is off by default for source builds. Published native binaries up to v0.1.4 do not enable it. The release and native audit workflows now build and test the `agentciv-archive` binary with `--features pq-seal` in a separate cargo invocation (so the reader's copy of the library keeps its default features) and assert that the built binary reports `pq_seal_feature_enabled: true`; the first release built this way is v0.1.5, published 2026-12-03. From that release, the native binaries also run `keygen`, `seal`, and `renew` with every algorithm, including ML-DSA-65, the hybrid, and SLH-DSA (see [Issuing seals and renewals](#issuing-seals-and-renewals)). A default source build reports `ml-dsa-65`, `ed25519+ml-dsa-65`, and `slh-dsa-sha2-128s` seals as `unsupported_algorithm` rather than failed or verified, and issues only Ed25519.

### Cryptographic test vectors

[conformance/vectors/archive-seal-crypto-vectors.json](../conformance/vectors/archive-seal-crypto-vectors.json) records real seals over the positive bundle fixture for all four implemented algorithms. Each key is a public test key derived as `SHA-256` of a fixed ASCII label, and the file records the label, the seed bytes, the preimage, and (for the composite) the `M'` bytes, so any implementation can regenerate the deterministic signatures. Negative vectors cover a flipped signature bit in each component, a wrong key, a changed `sealed_at`, a non-canonical Ed25519 `S`, a small-order Ed25519 key, an undecodable Ed25519 key, a wrong ML-DSA context, swapped composite component order, components that sign the raw preimage instead of `M'`, an ML-DSA component stripped from a composite and presented as `ml-dsa-65`, truncated signatures, and for SLH-DSA a flipped bit in the randomizer, in the FORS signature, and in each of the 7 hypertree layers, a wrong context, a wrong key, a truncated and an extended signature, and SLH-DSA bytes presented under another algorithm. The same file carries RFC 8032 Section 7.1 tests 1 to 3 and the RFC 10073 Appendix E `id-MLDSA65-Ed25519-SHA512` and `id-ML-DSA-65` known-answer tests with the IETF Trust notice; `agentciv-archive` verifies both RFC 10073 cases with and without the Appendix E context string. SLH-DSA is cross-checked three ways: [conformance/vectors/slh-dsa-sha2-128s-acvp-subset.json](../conformance/vectors/slh-dsa-sha2-128s-acvp-subset.json) is a subset of the NIST ACVP-Server SLH-DSA-SHA2-128s known-answer tests (key generation, deterministic and hedged pure signing, and signature verification with each failure reason, from a pinned commit, with NIST's notice), all of which [tools/agentciv-archive/tests/slh_dsa_acvp.rs](../tools/agentciv-archive/tests/slh_dsa_acvp.rs) reproduces; the recorded SLH-DSA keys and seal were reproduced byte for byte with the independent RustCrypto `slh-dsa` 0.2.0-rc.5 crate during development (not a repository dependency); and the test suite verifies the recorded seal with OpenSSL 3.5 or later when an `openssl` command with SLH-DSA support is installed (skipped otherwise). The positive seal fixture [conformance/fixtures/valid/archive-seal.json](../conformance/fixtures/valid/archive-seal.json) is the Ed25519 vector, signed by a public test key.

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

In the terms of [RFC 4998](https://www.rfc-editor.org/rfc/rfc4998.html), a renewal seal is a timestamp renewal: it protects earlier links against a signature algorithm that weakens. It is not a hash-tree renewal: every link, `prior_seal_sha256`, and the root digest rest on SHA-256, and nothing here rehashes a bundle and its links under a new hash function. The [trust rehearsal](RELEASE_SIGNING.md#10-trust-rehearsal-with-test-only-keys) runs a renewal chain through the binary and checks that the original seal file is the one the renewal commits to.

### Seal verification policy

The policy file ([schemas/archive-seal-policy.schema.json](../schemas/archive-seal-policy.schema.json), `policy_version`: `agentciv-archive-seal-policy/0.1-draft`, fixture [conformance/fixtures/valid/archive-seal-policy.json](../conformance/fixtures/valid/archive-seal-policy.json)) is local configuration chosen by whoever verifies. It is never read from a seal, bundle, or record, and the tool ships no built-in weak dates.

| Field | Meaning |
| --- | --- |
| `evaluation_time` | Optional fixed time for reproducible checks. Without it the command-line tool uses the current system time. |
| `weak_algorithms` | Up to 16 entries `{alg, weak_after, note?}`, each algorithm at most once. `alg` is a seal algorithm or `ml-dsa-44`. An algorithm counts as weak at and after `weak_after`, wherever it is used, including time-anchor signatures. Marking `ed25519` does not mark `ed25519+ml-dsa-65`; list the composite separately to treat it as weak. `verify-seal` checks one seal and does not judge weak dates, so it refuses a policy with this field (`weak_algorithm_policy_requires_verify_seal_chain`); use `verify-seal-chain`, with or without renewals. |
| `time_anchor_trust.checkpoint_vkeys` | Up to 32 c2sp.org/signed-note verifier keys of type `0x01`, `0x04`, or `0x06`. A key named after a log origin authenticates that log. |
| `time_anchor_trust.roughtime_servers` | Up to 32 `{name, public_key_b64}` Roughtime long-term Ed25519 keys. `name` must equal the anchor `authority`. |
| `required_seal_keys` | Optional, 1 to 8 entries `{alg, key_id, note?}`, each `key_id` at most once: the keys a [seal set](#seal-sets) must carry. `verify-seal` and `verify-seal-chain` refuse a policy with this field (`seal_set_policy_requires_verify_seal_set`), so a verifier who pinned a set cannot accept one stripped member by mistake. |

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

### Seal sets

A seal set is two or more independent seals over the same bundle, each optionally followed by its own renewals. It is not a new file format: every member is an ordinary seal or renewal file. The recommended pair is one `ed25519+ml-dsa-65` seal and one `slh-dsa-sha2-128s` seal, made with two separate keys.

Why two seals instead of one bigger hybrid: the RFC 10073 hybrid already needs both Ed25519 and ML-DSA-65 broken to forge, but a quantum computer breaks Ed25519, so after that the hybrid rests on ML-DSA-65 alone, a structured-lattice scheme. SLH-DSA rests only on the security of its hash function. The Cryptography Incident Review Group's initial assessment of recent lattice cryptanalysis (November 30, 2026, [cirg.org/statements/1](https://cirg.org/statements/1/)) found no break of ML-DSA at deployed parameters, and recommends continuing the transition to post-quantum cryptography; it also encourages "hybrids that combine schemes based on different mathematical foundations" and "agile systems so that individual schemes can be replaced quickly". Independent seals with an all-of rule give that diversity without inventing an unreviewed three-way composite, and either member can be retired by policy without touching the other. The NSA advisory "Immediate Actions to Push Toward Post-Quantum" (PP-26-4956, December 2026) also urges an immediate transition to post-quantum cryptography; it is written for National Security System owners, does not mention SLH-DSA, and its CNSA 2.0 table names other algorithms (ML-DSA-87, LMS, XMSS), so AgentCiv does not claim CNSA 2.0 alignment.

```sh
agentciv-archive verify-seal-set BUNDLE POLICY --member SEAL [RENEWAL...] [--member SEAL [RENEWAL...]]...
```

(library: `verify_seal_set`). The verifier lists the keys it requires in its own policy's `required_seal_keys`; nothing in a seal can add, remove, or change a required key. A set holds 1 to 16 members, each with at most 16 renewals. At the evaluation time `E`:

1. Each member is verified as a chain under the [chain rules](#seal-chain-verification). A member that fails and names a required key, or whose files cannot be read well enough to tell, fails the set (`seal_set_member_failed`). A member whose links name only keys the policy does not require is reported as `unpinned_ignored`: it is neither trusted nor fatal.
2. A required key whose algorithm is not weak at `E` is `satisfied` by a verified link (seal or renewal) signed by that exact key in a member that verified. Otherwise it is `missing` and the set is incomplete (`seal_set_incomplete`). Two seals under one key do not stand in for a second key.
3. A required key whose algorithm the policy marks weak at `E` drops out of the requirement. It is reported as `protected_by_renewal` when one of its links is protected by a later time-anchored renewal under chain rule 2, and otherwise as `dropped_weak`. Either way it neither satisfies nor fails the set.
4. At least one required key must be not weak at `E` (`no_strong_member` otherwise), so a set never passes on weak algorithms alone.

So with both members pinned, a forger must break every pinned algorithm the policy still trusts, and if the policy later marks `ed25519+ml-dsa-65` weak (for example after a lattice break), the SLH-DSA member alone still carries the set. The report lists `policy_satisfied`, `failures` in the order above, each required key with its status and the member and link that satisfied it, each member with its link keys, chain outcome (`error`, `error_link`), status (`counted`, `unpinned_ignored`, or `failed`), and per-link policy results, plus `bundle_sha256`, `root_digest_sha256`, `"source_authenticity": "key_possession_verified_only"`, and `"authority_transferred": false`. The command exits 0 only when `policy_satisfied` is `true`. A policy without `required_seal_keys` fails with `seal_set_policy_without_required_keys`, and an empty or oversized set with `seal_set_member_count`.

A verified set shows only that the holders of each pinned key signed the same bundle root. Two keys can be held by the same party, and pinning a key does not make its holder an authority over the records.

[conformance/vectors/archive-seal-set-vectors.json](../conformance/vectors/archive-seal-set-vectors.json) records policies, member files, and expected outcomes: in every build two Ed25519 members all valid, one missing, one invalid, an unpinned extra member (valid and invalid), and two seals under one pinned key; with `pq-seal` a hybrid plus SLH-DSA pair all valid, the SLH-DSA member stripped or invalid, an unpinned extra member, the hybrid algorithm marked weak while SLH-DSA still carries the set, a weak member presented alone, every pinned algorithm weak (`no_strong_member`), and the renewal vectors' acceptance chain as a weak member `protected_by_renewal` beside an SLH-DSA seal. Tests are in [tools/agentciv-archive/tests/seal_set.rs](../tools/agentciv-archive/tests/seal_set.rs).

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
| `slh-dsa-sha2-128s` | `pq-seal` | FIPS 205, hash-based. Issue it as a second, independent seal beside a hybrid one and verify both as a [seal set](#seal-sets). Signatures are 7856 bytes and signing is much slower than ML-DSA |
| `ed25519` | every build | Classical only; plan to renew under a post-quantum algorithm |

A build without `pq-seal` fails `keygen` without `--alg` with `unsupported_algorithm` instead of quietly choosing a classical key; pass `--alg ed25519` explicitly to make one. The native release workflow builds the archive binary with `pq-seal`, so release binaries from v0.1.5 on include these commands and can issue all four algorithms. Published binaries up to v0.1.4 do not include issuing at all, and any build without `pq-seal` issues only `ed25519`.

**Key file.** `keygen` writes a versioned JSON key file (`key_file_version`: `agentciv-archive-seal-key/0.1-draft`, schema [schemas/archive-seal-key.schema.json](../schemas/archive-seal-key.schema.json), fixture [conformance/fixtures/valid/archive-seal-key.json](../conformance/fixtures/valid/archive-seal-key.json) with a public test key) and prints only its public part.

| Field | Meaning |
| --- | --- |
| `key_file_version` | `agentciv-archive-seal-key/0.1-draft` |
| `alg` | `ed25519`, `ml-dsa-65`, `ed25519+ml-dsa-65`, or `slh-dsa-sha2-128s` |
| `key_id` | `SHA-256(alg \|\| ":" \|\| pubkey_bytes)` in lowercase hex, the same `key_id` its seals carry |
| `created_at` | `YYYY-MM-DDTHH:MM:SSZ` from the local clock when the file was made; not evidence of anything |
| `pubkey_b64` | Canonical base64 public key, laid out as in a seal |
| `private_key_b64` | Canonical base64 private key: the 32-byte RFC 8032 Ed25519 secret key, the 32-byte FIPS 204 ML-DSA-65 seed `xi`, for the hybrid the 64-byte RFC 10073 private key (ML-DSA-65 seed, then Ed25519 secret key), or for SLH-DSA the 64-byte FIPS 205 private key `SK.seed || SK.prf || PK.seed || PK.root` (readers recompute `PK.root` and reject a mismatch with `key_material_mismatch`) |

Reading a key file rejects unknown or duplicate members, a wrong version, a non-canonical `created_at` or base64, a wrong private key length, and a `pubkey_b64` or `key_id` that the private key does not derive (`invalid_key_file`, `invalid_created_at`, `invalid_base64`, `invalid_private_key_length`, `key_material_mismatch`). A key file for an algorithm this build cannot issue fails with `unsupported_algorithm`. Key files are bounded to 16 KiB (`key_file_too_large`).

**File handling.** Every output (key file, seal, renewal) is written to a temporary file in the destination directory, flushed, and then hard-linked into place, so no reader sees a partial file and an existing path is never replaced (`output_exists`, checked before a key is generated or anything is signed). The destination file system must support hard links; FAT and exFAT do not (`output_unwritable`). On Unix the key file is created with mode `0600`, and `seal` and `renew` refuse a key file with any group or other permission bit (`key_file_permissions_too_open`); `0400` is accepted. On Windows the tool does not set or check permissions: the key file inherits the access control list of its directory, so keep it in a directory only you can read, such as your user profile. Neither platform's check covers the owning account, backups, synchronization services, or copies. There is no passphrase encryption. Protection at rest relies on these file permissions and on the operator's own disk encryption. Keep the key file offline (for example on removable media or a machine that is not networked) except while sealing, and do not put it in a synchronized folder or a repository. The tool zeroizes private key buffers it holds when they are dropped, as a best effort: process memory, swap, crash dumps, and file system copies are outside its control. New keys come from the operating system random number generator (`getrandom`); if it fails, `keygen` stops with `randomness_unavailable`, and so do `seal` and `renew` with an ML-DSA-65, hybrid, or SLH-DSA key. An SLH-DSA key is generated from 48 fresh bytes (`SK.seed`, `SK.prf`, `PK.seed`) with FIPS 205 `slh_keygen_internal`.

**Signing.** `seal` builds the [seal preimage](#ascii-seal-preimage) and `renew` the [renewal preimage](#renewal-seals), and both sign it with the constructions in [Signature constructions](#signature-constructions). Ed25519 is deterministic. ML-DSA-65 (alone and inside the hybrid) uses the hedged FIPS 204 `ML-DSA.Sign`, the standard's recommended default, through the `ml-dsa` crate's own `sign_randomized`: each signature mixes in 32 fresh bytes from the operating system random number generator (`getrandom`), which hardens signing against fault and side-channel attacks. Issued ML-DSA-65, hybrid, and SLH-DSA signatures are therefore not byte-reproducible: signing the same bundle twice gives two different valid files. Verification is unaffected. SLH-DSA uses the hedged FIPS 205 `slh_sign`, through the `fips205` crate's `try_sign_with_rng` with an empty context: each signature mixes in 16 fresh bytes (`opt_rand`) from the operating system random number generator. The library keeps a deterministic mode (ML-DSA `sign_deterministic` with `rnd` = 32 zero bytes, SLH-DSA with `opt_rand = PK.seed`) only so the recorded test vectors regenerate exactly; the command line never uses it. `--sealed-at` defaults to the local clock. Either way it is the signer's claim, reported as `"sealed_at_basis": "signer_claimed"`. Every issued file is checked with the same verifier `verify-seal` and `verify-seal-chain` use before anything is written (`"self_verified": true`); a file that does not verify is not written (`self_verification_failed`).

`renew` takes the previous link, the original seal or an earlier renewal, and refuses it unless it passes structural checks for the same bundle and its own signature verifies in this build. A prior-link failure prints `{"issued": false, "error": CODE, "error_link": "prior"}` and exits nonzero, so it is not mistaken for a bundle problem. The renewal commits to the exact bytes of that file, so keep it byte for byte.

**Time anchors.** Issuing never asks a time-stamping service, Roughtime server, or transparency log for anything. The report's `preimage_sha256` is the digest an anchor must bind. The preimage depends only on the bundle, algorithm, `key_id`, and `sealed_at`, not on the signature, so a caller who later obtains an anchor for that digest can run the same command again with the same `--sealed-at` plus `--time-anchor ANCHOR.json` (a `time_anchor` object as in [the table above](#optional-trusted-time-anchor-time_anchor)) and get a seal with the same preimage and the anchor attached. For Ed25519 the signature bytes are identical; for ML-DSA-65, the hybrid, and SLH-DSA the new file carries a different, equally valid signature, so keep the anchored file and renew that one, because a renewal commits to exact file bytes. The anchor's `anchored_digest_sha256` must equal that preimage digest (`time_anchor_digest_mismatch`), its shape is checked (`invalid_time_anchor`, `time_anchor_file_too_large` at 32 KiB), and it is reported as `"time_anchor_verification": "not_attempted"`: issuing binds it but does not judge it. Verify it with `verify-seal` or `verify-seal-chain` and a policy holding the trust roots you choose.

The issuing report also carries `kind`, `alg`, `key_id`, `bundle_sha256`, `root_digest_sha256`, `record_count`, `prior_seal_sha256`, `file_sha256` (the digest a later renewal commits to), `pq_seal_feature_enabled`, `"source_authenticity": "key_possession_only"`, `"authority_transferred": false`, and `written`. `keygen` prints `key_file_version`, `alg`, `key_id`, `pubkey_b64`, `created_at`, `key_file`, `key_file_permissions` (`unix_mode_0600` or `inherited_from_directory_not_checked`), and `"private_key_printed": false`.

**What issuing does and does not establish.**

- Key custody is the operator's. Whoever holds a key file can make seals under its `key_id`; AgentCiv keeps no copy, cannot revoke a key, and publishes no key list. After a leak, stop using the key and renew what matters under a new key. A verifier cannot tell a thief's later seal from yours by the signature, and only time anchors made before the leak can separate them.
- A verified seal shows that the holder of the key signed those exact preimage bytes. It does not show who the holder is, that they had authority over the records, that the records are true, that copying is permitted, or when the signature was made.
- Withdrawal cannot recall a seal. Deleting a key file, a seal, or a renewal does not remove copies that others already hold, and those copies keep verifying. A renewal adds a link; it never replaces an earlier one.
- A `key_id` is a stable pseudonym. Using one key for seals in different worlds links them.

[conformance/vectors/archive-seal-issuing-vectors.json](../conformance/vectors/archive-seal-issuing-vectors.json) records key files built from the public test keys in the crypto vectors, the exact seal and renewal file bytes issued from them (the seals equal the positive crypto vectors), and invalid key files with expected codes and whether the schema alone rejects them. The tests in [tools/agentciv-archive/tests/issue.rs](../tools/agentciv-archive/tests/issue.rs) also regenerate every valid seal chain file in the renewal vectors byte for byte, anchors included, from the recorded key derivations.

Status: renewal seals, the policy, chain verification, transparency log and Roughtime anchor verification, and offline issuing of keys, seals, and renewals are implemented and tested. Verification and issuing are in the released archive binary since v0.1.5 (the release workflow builds it with `pq-seal`); v0.1.4 and earlier contain neither. AgentCiv has not created a project key or issued a real seal. Nothing issues time anchors, no AgentCiv log or witness is deployed, and no real Roughtime server response or real transparency log checkpoint has been checked by this tool beyond the RFC 10049 erratum examples. SLH-DSA-SHA2-128s signing and verification and seal-set verification are implemented and tested behind `pq-seal`; `fips205` 0.5.0 has not had an independent security audit, and its outputs were checked against the NIST ACVP subset, a second implementation, and OpenSSL as described above. RFC 3161 verification remains unimplemented.

### File seals

A file seal (`agentciv-file-seal/0.1-draft`, [schema](../schemas/file-seal.schema.json), fixture [conformance/fixtures/valid/file-seal.json](../conformance/fixtures/valid/file-seal.json) made with a public test key) is a detached signature over one ordinary file. It is a sibling of the archive root seal, not a variant of it: it covers a file's bytes, not an archive bundle's records, and it is the format used for [release manifest seals](RELEASE_SIGNING.md). It is implemented and tested, and no real file has been sealed with a project key, because no project key exists. The release workflow builds the archive binary with `pq-seal`, so binaries from v0.1.5 on include these commands with all four algorithms; published binaries up to v0.1.4 include none of them. v0.1.5 itself was published without a seal.

The signed preimage is ASCII, eight lines, each ended by one LF:

```text
agentciv-file-seal-v1
<purpose>
<subject_name>
<subject_bytes>
<subject_sha256>
<alg>
<key_id>
<sealed_at>
```

- The first line separates file seals from archive seals (`agentciv-archive-seal-v1`) and renewals (`agentciv-archive-renewal-v1`), so a signature made for one kind never verifies as another.
- `purpose` is a closed list: `agentciv-release-manifest` (a release's `SHA256SUMS`) or `agentciv-release-key-statement` (a [release key statement](../release/keys/README.md)). A verifier names the purpose it expects, so a seal made for one use is refused for the other.
- `subject_name` is the declared file name (`^[A-Za-z0-9_][A-Za-z0-9_.-]{0,127}$`), `subject_bytes` the exact byte length in decimal, and `subject_sha256` the lowercase hex SHA-256 of the exact bytes. Files up to 16 MiB can be sealed.
- `alg`, `key_id`, `pubkey_b64`, `signature_b64`, and the [signature constructions](#signature-constructions) are those of the archive seal, with the same key file and the same `pq-seal` feature for `ml-dsa-65`, `ed25519+ml-dsa-65`, and `slh-dsa-sha2-128s`. Issued post-quantum signatures are hedged.
- `sealed_at` is signed and is only the signer's claim. `signer_note` is unsigned display text. This draft has no `time_anchor` and no renewal chain; both are possible later additions and neither is built.

```sh
agentciv-archive seal-file FILE KEYFILE --out SEAL [--purpose PURPOSE] [--name NAME] [--sealed-at YYYY-MM-DDTHH:MM:SSZ] [--signer-note TEXT]
agentciv-archive verify-file-seal FILE SEAL --trusted-key-id KEYID [--trusted-key-id KEYID]... [--purpose PURPOSE] [--name NAME]
agentciv-archive verify-file-seal-set FILE --keys KEYSET --member SEAL [--member SEAL]... [--purpose PURPOSE] [--name NAME]
agentciv-archive verify-release-keys DIRECTORY
```

`--purpose` defaults to `agentciv-release-manifest` and `--name` to the file name of `FILE`. `seal-file` verifies what it signed before writing it and never replaces an existing file. `verify-file-seal` checks the schema, purpose, name, length, digest, canonical base64, key and signature lengths, `key_id` binding, and the signature, and then requires the seal's `key_id` to be one the caller passed with `--trusted-key-id`; without one it fails with `no_trusted_key`, because a seal names its own key and is never accepted on its own word. Failures print one code and exit non-zero: `purpose_mismatch`, `subject_name_mismatch`, `subject_length_mismatch`, `subject_digest_mismatch`, `key_not_trusted`, `invalid_file_seal_schema`, and the shared seal codes such as `key_id_mismatch`, `cryptographic_verification_failed`, and `unsupported_algorithm` (a post-quantum seal in a build without `pq-seal` is never reported as verified).

**File seal sets.** `verify-file-seal-set` applies the [seal set](#seal-sets) rule to file seals, with the pinned keys taken from a release key set (`agentciv-release-keys/0.1-draft`, [schema](../schemas/release-keys.schema.json)) instead of a policy: every key whose `status` is `active` must have a valid seal over the file, with the expected purpose and name and a `sealed_at` no earlier than the key's `not_before`. A missing key gives `seal_set_incomplete`; a damaged or unreadable seal that names an active key gives `seal_set_member_failed`; a seal from a key that is not active in the key set is reported as `unpinned_ignored` and neither helps nor hurts. A key set without an active key fails with `release_key_set_has_no_active_key`. There are no weak-algorithm dates here: an algorithm is retired by changing the key's status in the key set. The command exits 0 only when `policy_satisfied` is `true`.

**Release key set.** `verify-release-keys DIRECTORY` reads `DIRECTORY/keyset.json` and verifies the statements and seals it names, under the rules in [release/keys/README.md](../release/keys/README.md): `key_id` binding, genesis keys first, and for each later key a transition statement sealed by the new key and by an earlier key that is not revoked; a published revocation statement must be sealed by the revoked key or by another key that is not revoked. An empty key set in the state `no_release_key` is valid and is reported as `no release key has been created yet`. The repository ships exactly that state.

**Trust decisions.** `decide-release-trust FILE --key-dir DIRECTORY` (library: `decide_release_trust`) reports why a file seal set does or does not hold, with current authorization at a decision time kept apart from historical verification at a trusted time the verifier states, a refresh date for the verifier's key set copy, and a succession check against an earlier copy. Its result codes, inputs, and the test-only rehearsal are in [RELEASE_SIGNING.md section 10](RELEASE_SIGNING.md#10-trust-rehearsal-with-test-only-keys). It is implemented and tested, not released.

Every report carries `"source_authenticity": "key_possession_verified_only"`, `"build_provenance": "not_established_by_a_file_seal"` where a file is involved, and `"authority_transferred": false`. A verified file seal shows that the holder of a pinned key signed these bytes under this name and purpose. It does not show who holds the key, how the file was produced, or when it was signed.

[conformance/vectors/file-seal-vectors.json](../conformance/vectors/file-seal-vectors.json) records, from the public test keys of the crypto vectors, deterministic seals over a synthetic manifest for `ed25519` (two keys), `ed25519+ml-dsa-65`, and `slh-dsa-sha2-128s` with their exact preimages, and five release key set directories: a genesis key that adds a second, the same set with the second key retired by statement, the same set with the second key revoked by statement, a hybrid and SLH-DSA genesis pair, and a hybrid key that adds an SLH-DSA key. Negative fixtures are under [conformance/fixtures/invalid](../conformance/fixtures/invalid) (`file-seal`, `release-keys`, `release-key-statement`). Tests are in [tools/agentciv-archive/tests/file_seal.rs](../tools/agentciv-archive/tests/file_seal.rs) and [file_seal_cli.rs](../tools/agentciv-archive/tests/file_seal_cli.rs).
