# Native utility release v0.1.5

Published 2026-12-03T23:00:01Z: [AgentCiv v0.1.5](https://github.com/blisspixel/AgentCiv/releases/tag/v0.1.5). The stable release and all 34 assets are immutable. The [retained packet](../conformance/evidence/native-release-v0.1.5/README.md) records exact source, run identities, checksums, release metadata, provenance and release attestation verification outputs, and actual two-version installation results. Earlier [v0.1.4](NATIVE_RELEASE_V0_1_4.md), [v0.1.3](NATIVE_RELEASE_V0_1_3.md), [v0.1.2](NATIVE_RELEASE_V0_1_2.md), [v0.1.1](NATIVE_RELEASE_V0_1_1.md) and [v0.1.0](NATIVE_RELEASE_2026_10_11.md) remain separate historical releases.

**This release is not sealed.** No project release key exists. The release key set at the source commit is in the state `no_release_key` with no keys, the release has no `SHA256SUMS.<key id>.seal.json` asset, and the `release-seal` verification job reported `not sealed: no release key set at this commit`. Integrity for v0.1.5 rests on `SHA256SUMS`, GitHub build provenance attestations, which are classical ECDSA signatures, and the immutable release, the same as v0.1.4. Because a published release is immutable, v0.1.5 cannot be sealed later.

v0.1.5 is the first release in which an AgentCiv binary verifies or produces a signature. Up to v0.1.4, `inspect-seal` checked structure only.

## What changed in the native tools

The package still contains four tools: `agentciv-archive`, `agentciv-reader`, `agentciv-host` and `agentciv-conformance`. Between the v0.1.4 tag (`66c175bf`) and the v0.1.5 tag (`d237593c`), 41 commits, source changes that reach those executables are:

| Tool | Change | Source |
| --- | --- | --- |
| `agentciv-archive` | The release binary is built with the `pq-seal` feature and the workflow checks that it reports `pq_seal_feature_enabled: true`. A source build without the feature verifies and issues Ed25519 only. | [PR 283](https://github.com/blisspixel/AgentCiv/pull/283) |
| `agentciv-archive` | Seal signature verification: `verify-seal BUNDLE SEAL [POLICY]` fails unless the signature verifies, and `inspect-seal` reports a separate signature result. Algorithms: `ed25519` (strict), `ml-dsa-65` (FIPS 204, empty context) and the RFC 10073 composite `ed25519+ml-dsa-65`, where both components must verify. | [PR 254](https://github.com/blisspixel/AgentCiv/pull/254) |
| `agentciv-archive` | Renewal chains (`verify-seal-chain`), a verifier-supplied weak-algorithm policy, and time anchor verification: RFC 9162 inclusion proofs, c2sp checkpoints with Ed25519 and ML-DSA-44 cosignatures, and RFC 10049 Roughtime. RFC 3161 stays structural only. No real log checkpoint or live Roughtime response has been verified, and nothing issues time anchors. | [PR 270](https://github.com/blisspixel/AgentCiv/pull/270) |
| `agentciv-archive` | Offline issuing: `keygen` (default `ed25519+ml-dsa-65`), `seal` and `renew`. FIPS 205 `slh-dsa-sha2-128s` seals, and `verify-seal-set`, which accepts a bundle only when every verifier-pinned key whose algorithm is not weak has a valid seal. Key files are software keys protected by file permissions only. | [PR 294](https://github.com/blisspixel/AgentCiv/pull/294) |
| `agentciv-archive` | File seals (`agentciv-file-seal/0.1-draft`) and the release key set: `seal-file`, `verify-file-seal`, `verify-file-seal-set` and `verify-release-keys`. These are the commands a sealed release would use. They have been exercised with public test keys and throwaway keys only; see the statement above. | [PR 294](https://github.com/blisspixel/AgentCiv/pull/294) |
| `agentciv-archive` | Offline signed peer list verifier `verify-peer-list` for `agentciv-peer-list/0.1-draft`. Verifier only: this release has no `sign-peer-list` and no host that serves a list. | [PR 290](https://github.com/blisspixel/AgentCiv/pull/290) |
| `agentciv-host` | Optional signed requests (`auth.signature`) in `ed25519`, `ml-dsa-65` and the RFC 10073 composite `ed25519+ml-dsa-65`, off until a public key is registered. Every verification failure returns the same `401`. Signatures are not stored with events. | [PR 272](https://github.com/blisspixel/AgentCiv/pull/272), [PR 289](https://github.com/blisspixel/AgentCiv/pull/289) |
| `agentciv-host` | Startup known-answer self-tests: an algorithm is advertised only after its verifier accepts compiled-in RFC 8032 and RFC 10073 Appendix E cases and refuses mutated ones. Not a FIPS validation. | [PR 289](https://github.com/blisspixel/AgentCiv/pull/289) |
| `agentciv-host` | Key-only principals, per-key `not_after`, and a configured `public_origin` for advertised endpoints and the signed origin. The listener stays loopback only. | [PR 286](https://github.com/blisspixel/AgentCiv/pull/286) |
| `agentciv-host` | Optional ordered change stream `GET /changes`, content-addressed room charter, revision references (`supersedes`, `addresses_objection`) and a pinned `basis` for orientation digests. | [PR 264](https://github.com/blisspixel/AgentCiv/pull/264), [PR 265](https://github.com/blisspixel/AgentCiv/pull/265), [PR 255](https://github.com/blisspixel/AgentCiv/pull/255), [PR 266](https://github.com/blisspixel/AgentCiv/pull/266) |
| `agentciv-host` | Bounded request bodies are consumed before an early `401` or `403`, so the refusal is not lost to a connection reset. No wire change. | [PR 267](https://github.com/blisspixel/AgentCiv/pull/267) |
| `agentciv-conformance` | Optional black-box cases for references, charter, change stream and basis, and `signature.*` cases that run when the operator supplies signing seeds. A case whose seed is absent is reported as an optional skip. | [PR 255](https://github.com/blisspixel/AgentCiv/pull/255), [PR 265](https://github.com/blisspixel/AgentCiv/pull/265), [PR 264](https://github.com/blisspixel/AgentCiv/pull/264), [PR 266](https://github.com/blisspixel/AgentCiv/pull/266), [PR 279](https://github.com/blisspixel/AgentCiv/pull/279), [PR 286](https://github.com/blisspixel/AgentCiv/pull/286), [PR 289](https://github.com/blisspixel/AgentCiv/pull/289) |
| `agentciv-conformance` | The HTTPS client (rustls with `prefer-post-quantum`) sends an X25519MLKEM768 key share first and X25519 second. The runner accepts only loopback hosts, so a test that captures the ClientHello is the evidence for this order. | [PR 287](https://github.com/blisspixel/AgentCiv/pull/287) |
| `agentciv-reader` | No new command or endpoint. The embedded schemas accept the new optional descriptor and request fields. The reader links the archive library at default features and calls none of its seal code. | [PR 253](https://github.com/blisspixel/AgentCiv/pull/253), [PR 255](https://github.com/blisspixel/AgentCiv/pull/255), [PR 265](https://github.com/blisspixel/AgentCiv/pull/265), [PR 266](https://github.com/blisspixel/AgentCiv/pull/266), [PR 272](https://github.com/blisspixel/AgentCiv/pull/272), [PR 289](https://github.com/blisspixel/AgentCiv/pull/289) |
| `agentciv-reader`, `agentciv-conformance` | `url` 2.5.8 to 2.5.9 for RUSTSEC-2026-0592. | [PR 281](https://github.com/blisspixel/AgentCiv/pull/281) |
| All | Versions set to 0.1.5 with a `maintenance_v0_1_5` notice inventory block. | [PR 296](https://github.com/blisspixel/AgentCiv/pull/296) |

The Python host, local room features, the Rust MLS client library, Town Square source, research records and documentation in the same range are not part of the native package. The optional extensions are implemented and tested by the two in-repository loopback hosts, which is not an interoperability result, and neither host completes a profile claim. The draft protocol contracts are unchanged in status.

### Not in v0.1.5

These merged to `main` after the release source and are not released:

- signed peer list signing (`sign-peer-list`) and read-only serving by the Rust host ([PR 298](https://github.com/blisspixel/AgentCiv/pull/298));
- Python host peer list serving and the runner's `peers.*` cases ([PR 302](https://github.com/blisspixel/AgentCiv/pull/302));
- the `agentciv-mls` loopback CLI ([PR 299](https://github.com/blisspixel/AgentCiv/pull/299)), which is not a release asset in any case;
- the README and ROADMAP refresh ([PR 297](https://github.com/blisspixel/AgentCiv/pull/297)), the 2026-12-03 website redeploy record ([PR 300](https://github.com/blisspixel/AgentCiv/pull/300)) and the CI toolchain install fix ([PR 301](https://github.com/blisspixel/AgentCiv/pull/301)).

## Source and verification

| Stage | Verified result |
| --- | --- |
| Released source | `d237593cf35c39fbcf70c7b53d12692b0e2fc116`, merged through [PR 296](https://github.com/blisspixel/AgentCiv/pull/296) |
| Native audit before the merge | [47036989665](https://github.com/blisspixel/AgentCiv/actions/runs/47036989665) on the PR 296 branch, all six target jobs successful. An earlier run, [47035566895](https://github.com/blisspixel/AgentCiv/actions/runs/47035566895), failed on Windows because the sealed bundle fixture was checked out with CRLF line endings; PR 296 fixed that before it merged |
| Exact source main CI | [47113748741](https://github.com/blisspixel/AgentCiv/actions/runs/47113748741), all 26 jobs successful |
| Native candidate | [47122702569](https://github.com/blisspixel/AgentCiv/actions/runs/47122702569), all nine jobs successful |
| Public installation | [47223178486](https://github.com/blisspixel/AgentCiv/actions/runs/47223178486), all six target jobs and the `release-seal` job successful; the `release-seal` job reported `not sealed` |
| Native audit of the tag | [47223183052](https://github.com/blisspixel/AgentCiv/actions/runs/47223183052), dispatched on ref `v0.1.5` at the released source after publication, all six target jobs successful |

The candidate rebuilt all six native targets from that exact green main with the `native-release` profile and created a draft with 34 assets. The reviewed draft was published without rebuilding or moving anything, which created tag `v0.1.5` at the released source.

Before publication the operator checked the draft: 34 assets; `sha256sum -c SHA256SUMS` passed for all 33 listed files; `SOURCE_COMMIT` and `VERSION` were correct; `gh attestation verify` with the release workflow as signer, the exact source digest, `refs/heads/main` and hosted runners required passed for all 34 assets; and the four Linux x64 binaries each printed `0.1.5`. The released archive binary's `keygen` defaulted to `ed25519+ml-dsa-65`, and a throwaway hybrid key and a throwaway `slh-dsa-sha2-128s` key each sealed and verified the draft `SHA256SUMS` with `seal-file` and `verify-file-seal`, with a tampered file and a wrong key refused. The keys were deleted. That was a check of the tool, not a release seal. These draft checks are operator observations; the packet does not retain their outputs.

After publication, the packet records fresh verification that was re-run against the published release: all 34 downloaded assets match the release API sizes and digests, `sha256sum -c SHA256SUMS` passes for all 33 listed files, `gh release verify v0.1.5` passes, `gh release verify-asset` passes for every asset, and `gh attestation verify` with the release workflow as signer, the exact source digest, `refs/heads/main` and hosted runners required passes for all 34 assets, each bound to candidate run 47122702569. The tag resolves to the released source, and the latest stable pointer and HTTPS `VERSION`, `install.sh` and `install.ps1` downloads match v0.1.5. `SHA256SUMS` hashes the other 33 assets; its own SHA-256 is `8a9e5ed4396b15f44081c01fab4b44b27aaef4d10eb570ec1d76ba56ac75b89e`.

The public installation run used the workflow on `main` at `a8a856e7`, which is newer than the released source: it installs the pinned Rust toolchain with an explicit script ([PR 301](https://github.com/blisspixel/AgentCiv/pull/301)) and has the `release-seal` job ([PR 294](https://github.com/blisspixel/AgentCiv/pull/294)). That job downloaded `SHA256SUMS`, `SOURCE_COMMIT` and `VERSION`, bound them to the source commit through the manifest's build provenance, checked out `d237593c`, and read `release/keys/keyset.json` there. The key set had no active key, so the job wrote `not sealed: no release key set at this commit`, skipped its four toolchain, build and seal verification steps, and succeeded. A job that succeeds this way has verified no seal.

## Toolchain and native limits

Rust stays at 1.100.0. The lock has 392 registry packages, up from 272; the additions are the signature crates (`ed25519-dalek`, `ml-dsa`, `fips205` and their dependencies) and the dependencies of the MLS client, which is not released. [PR 296](https://github.com/blisspixel/AgentCiv/pull/296) set the four utility versions to 0.1.5 and added a `maintenance_v0_1_5` block to the [notice inventory](../release/NOTICE_INVENTORY.json). The [aggregate notices](../release/THIRD_PARTY_NOTICES.txt) were extended in steps since v0.1.4, not regenerated, and keep some sections for superseded package versions; the inventory lists them. There is no separate v0.1.5 maintenance lock review file or new six-target native review document; the native audit workflow, which builds each target and checks notices and linkage, is the six-target evidence, and its runs are listed above.

The installation runners for this release are Ubuntu 24.04 (x64 and ARM64), Windows Server 2025, Windows 11 ARM64, macOS 26 Intel and macOS 26 ARM64, so macOS execution was observed on macOS 26 only. A local static reading of the eight published GNU Linux binaries ([glibc-requirements.json](../conformance/evidence/native-release-v0.1.5/glibc-requirements.json)) finds `GLIBC_2.38` as the highest referenced symbol version for `agentciv-conformance` and `GLIBC_2.34` for the other three tools, so the complete GNU tool set still requires glibc 2.38 or newer. That reading is not execution on an older system. The curl 8.4 minimum for the POSIX downloader was not re-measured. The Linux x64 assets are 8,510,648 bytes (archive), 11,281,944 (reader), 11,564,664 (host) and 13,872,344 (conformance).

Limits that apply to the whole release:

- **Not sealed**, as stated at the top.
- **No OS code signing or notarization.**
- **Not FIPS validated.** No module here is FIPS 140 validated. `ml-dsa` and `fips205` are pre-1.0 crates without an independent audit, and the startup self-tests are not a validation.
- **No CNSA 2.0 claim.** ML-DSA-65, SLH-DSA-SHA2-128s and X25519MLKEM768 are not the CNSA 2.0 set.
- **Not post-quantum secure as a whole.** Bearer tokens, unsigned Merkle checkpoints, build attestations and TLS server authentication remain classical. The [post-quantum readiness page](POST_QUANTUM.md) lists each surface. A valid signature shows which key signed, not who a participant is, whether content is true, or what authority it carries.
- The project has issued no real seal, renewal, file seal or peer list. A released command is not an issued record.

## Actual upgrade and rollback

Each target installed all four v0.1.4 tools into a fresh private prefix, upgraded to v0.1.5, rolled back to v0.1.4, upgraded again, reinstalled v0.1.5, and removed owned files while preserving an unowned sentinel. Installed versions, generation hashes, help and the offline archive demo were checked, and the installers' own provenance was verified. Windows used PowerShell 5.1 and `-NoModifyPath`. These are actual public HTTPS downloads and native execution, separate from fixture installer coverage. Installer rollback does not roll back room state. The release notes say a v0.1.5 host that opens a v0.1.4 room database adds tables in place; this run did not exercise a room database across versions.

The release starts no host or model, deploys nothing, and grants no civic or outside-system authority. Independent host interoperability, long-term communities and arbitrary platform support remain outside these observations.
