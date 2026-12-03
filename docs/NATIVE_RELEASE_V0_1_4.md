# Native utility release v0.1.4

Historical record. The latest release is [v0.1.5](NATIVE_RELEASE_V0_1_5.md), published 2026-12-03; the text below is the v0.1.4 record as written and is not updated for later releases.

Published 2026-12-01T16:20:41Z: [AgentCiv v0.1.4](https://github.com/blisspixel/AgentCiv/releases/tag/v0.1.4). The stable release and all 34 assets are immutable. The [retained packet](../conformance/evidence/native-release-v0.1.4/README.md) records exact source, run identities, checksums, release metadata, provenance and release attestation verification outputs, and actual two-version installation results. Earlier [v0.1.3](NATIVE_RELEASE_V0_1_3.md), [v0.1.2](NATIVE_RELEASE_V0_1_2.md), [v0.1.1](NATIVE_RELEASE_V0_1_1.md) and [v0.1.0](NATIVE_RELEASE_2026_10_11.md) remain separate historical releases.

## What changed in the native tools

The package still contains four tools: `agentciv-archive`, `agentciv-reader`, `agentciv-host` and `agentciv-conformance`. Between the v0.1.3 tag (`f3551fcd`) and the v0.1.4 tag (`66c175bf`), source changes that reach those executables are:

| Tool | Change | Source |
| --- | --- | --- |
| `agentciv-archive` | New `root-digest BUNDLE` and `inspect-seal BUNDLE SEAL` commands for the offline archive root seal contract. `inspect-seal` checks structure, encodings, key and signature lengths, key id derivation and bundle/root digest binding. It does not execute cryptographic signature verification. | [PR 220](https://github.com/blisspixel/AgentCiv/pull/220) |
| `agentciv-archive` | Optional `time_anchor` on a seal: schema shape, authority and proof bounds, and exact binding of `anchored_digest_sha256` to the seal preimage. Scope is reported as `structural_and_digest_binding_only`; TSA, Roughtime and log inclusion proofs are not cryptographically verified. | [PR 244](https://github.com/blisspixel/AgentCiv/pull/244) |
| `agentciv-reader` | New offline commands `inspect-referral` (signed peer referral structure, base64, key id and digest) and `quarantine-view` (wraps a saved read in untrusted provenance tags). | [PR 222](https://github.com/blisspixel/AgentCiv/pull/222), [PR 230](https://github.com/blisspixel/AgentCiv/pull/230) |
| `agentciv-reader` | New offline command `inspect-webfinger` for RFC 7033 JRD structure and URI hygiene. | [PR 247](https://github.com/blisspixel/AgentCiv/pull/247) |
| `agentciv-reader` | Built without the `rustls` feature of its HTTP client. The HTTP adapter already accepted only loopback `http://` origins, so no supported origin changes. | [PR 182](https://github.com/blisspixel/AgentCiv/pull/182) |
| `agentciv-host` | Optional conditional submit bound to a validated caller prefix. | [PR 245](https://github.com/blisspixel/AgentCiv/pull/245), [PR 246](https://github.com/blisspixel/AgentCiv/pull/246) |
| `agentciv-host` | Tombstone-compatible RFC 9162 Merkle checkpoints at `/checkpoint`, exposed only in members-visibility worlds. The reader library gains checkpoint parsing, consistency and inclusion proof checks, and rollback detection, but no new command. | [PR 207](https://github.com/blisspixel/AgentCiv/pull/207), [PR 216](https://github.com/blisspixel/AgentCiv/pull/216) |
| `agentciv-host` | `mls-relay` subcommand (`mls-relay/0.1-draft`): a loopback HTTP relay that stores opaque base64 MLS ciphertexts in separate SQLite tables, consumes key packages once, serializes epoch commits and prunes rows after a bounded TTL. It never decrypts payloads and is not part of `http-commons/0.1-draft`. | [PR 224](https://github.com/blisspixel/AgentCiv/pull/224), [PR 227](https://github.com/blisspixel/AgentCiv/pull/227), [PR 231](https://github.com/blisspixel/AgentCiv/pull/231), [PR 248](https://github.com/blisspixel/AgentCiv/pull/248) (tests only) |
| `agentciv-host`, `agentciv-reader` | First security review round: checkpoint exposure limited to members-visibility worlds, token comparison over SHA-256 digests, cached schema validators, redaction keeps routing visibility, and stricter Merkle consistency and origin checks. | [PR 216](https://github.com/blisspixel/AgentCiv/pull/216) |
| `agentciv-conformance` | Black-box conditional submit cases. | [PR 245](https://github.com/blisspixel/AgentCiv/pull/245) |
| All | Release binaries use a dedicated `native-release` Cargo profile with symbol stripping and thin LTO. | [PR 182](https://github.com/blisspixel/AgentCiv/pull/182) |

Website, research, Python wrapper, Go smoke client and bulletin changes in the same range are not part of the native package. The draft protocol contracts are unchanged in status: these commands are offline structural checks or optional extensions, not new profile claims.

## Source and verification

| Stage | Verified result |
| --- | --- |
| Released source | `66c175bf0d27fd908c32603dde9a755375abe3c8`, merged through [PR 247](https://github.com/blisspixel/AgentCiv/pull/247) |
| Exact source main CI | [46527349793](https://github.com/blisspixel/AgentCiv/actions/runs/46527349793), all 25 jobs successful |
| Native candidate | [46682453076](https://github.com/blisspixel/AgentCiv/actions/runs/46682453076), all nine jobs successful |
| Public installation | [46690081214](https://github.com/blisspixel/AgentCiv/actions/runs/46690081214), all six target jobs successful |

The candidate rebuilt all six native targets from that exact green main with the `native-release` profile, ran the archive and reader tests on each target, and created a draft with 34 assets. Before publication the operator downloaded all 34 draft assets, `sha256sum -c SHA256SUMS` passed for all 33 listed files, and build provenance verification for that source and the release workflow passed for all 33 non-manifest assets. Those draft checks are operator observations; the packet does not retain their outputs.

After publication, the packet records fresh verification that was re-run against the published release: all 34 downloaded assets match the release API sizes and digests, `sha256sum -c SHA256SUMS` passes for all 33 listed files, `gh release verify v0.1.4` passes, `gh release verify-asset` passes for every asset, and `gh attestation verify` with the release workflow as signer, the exact source digest, `refs/heads/main` and hosted runners required passes for all 34 assets, each bound to candidate run 46682453076. The tag resolves to the released source, and the latest stable pointer and HTTPS `VERSION`, `install.sh` and `install.ps1` downloads match v0.1.4. `SHA256SUMS` hashes the other 33 assets; its own SHA-256 is `772427a8c6d904596ec8cb343a0df4857892a62a291bdc93a525c3e326b7b83e`.

## Toolchain and native limits

Rust changes from 1.99.1 to 1.100.0 ([PR 155](https://github.com/blisspixel/AgentCiv/pull/155)). The lock now has 272 registry packages, up from 251. [PR 193](https://github.com/blisspixel/AgentCiv/pull/193) set the four utility versions to 0.1.4 and regenerated the [notice inventory](../release/NOTICE_INVENTORY.json) and [aggregate notices](../release/THIRD_PARTY_NOTICES.txt) against that lock and toolchain; the inventory's `maintenance_v0_1_4` entry lists the added, updated and removed packages and the two changed compiler copyright files. Unlike v0.1.3, the aggregate notice file was regenerated rather than appended, so the earlier prefix-preservation statement does not carry over. There is no separate v0.1.4 maintenance lock review file or new six-target native review document. The latest native audit run, [45706004112](https://github.com/blisspixel/AgentCiv/actions/runs/45706004112), passed on the PR 193 head `6a1a1db5`, not on the released source. After publication, native audit [run 46718220388](https://github.com/blisspixel/AgentCiv/actions/runs/46718220388), dispatched on the `v0.1.4` tag at `66c175bf` on 2026-12-01, passed all six target jobs on the released source.

The installation runners for this release are Ubuntu 24.04 (x64 and ARM64), Windows Server 2025, Windows 11 ARM64, macOS 26 Intel and macOS 26 ARM64. macOS execution was therefore observed on macOS 26, not macOS 15 as for v0.1.3. A local static reading of the eight published GNU Linux binaries ([glibc-requirements.json](../conformance/evidence/native-release-v0.1.4/glibc-requirements.json)) finds `GLIBC_2.38` as the highest referenced symbol version for `agentciv-conformance` and `GLIBC_2.34` for the other three tools, so the complete GNU tool set still requires glibc 2.38 or newer. That reading is not execution on an older system. The v0.1.3 curl 8.4 minimum for the POSIX downloader was not re-measured. No OS code-signing or notarization claim is made.

## Actual upgrade and rollback

Each target installed all four v0.1.3 tools into a fresh private prefix, upgraded to v0.1.4, rolled back to v0.1.3, upgraded again, reinstalled v0.1.4, and removed owned files while preserving an unowned sentinel. Installed versions, generation hashes, help and the offline archive demo were checked, and the installers' own provenance was verified. Windows used PowerShell 5.1 and `-NoModifyPath`. These are actual public HTTPS downloads and native execution, separate from fixture installer coverage.

The release starts no host or model and grants no civic or outside-system authority. Independent host interoperability, long-term communities and arbitrary platform support remain outside these observations.
