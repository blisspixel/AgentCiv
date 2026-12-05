# Native utility release v0.1.6

**Status: prepared, not published.** This page was written on 2026-12-04 on the preparation branch `release/v0.1.6-prep`, from `main` at `8d8be36`. No `v0.1.6` tag, draft or release exists. The native candidate, draft review and publication are separate gates that the owner approves, and the release record below is completed with run identities and evidence only after publication, as for [v0.1.5](NATIVE_RELEASE_V0_1_5.md). Until then [v0.1.5](NATIVE_RELEASE_V0_1_5.md) is the latest published release, and nothing on this page is released.

**As prepared, this release would not be sealed.** No project release key exists: [release/keys/keyset.json](../release/keys/keyset.json) is in the state `no_release_key`. A candidate built from a source commit with that key set has no `SHA256SUMS.<key id>.seal.json` asset, and its integrity would rest on `SHA256SUMS`, GitHub build provenance attestations, which are classical ECDSA signatures, and the immutable release, as for v0.1.5. Sealing `v0.1.6` would need the owner to publish the key set on `main` before the candidate is built ([RELEASE_SIGNING.md](RELEASE_SIGNING.md) sections 2 to 4); a published release cannot be sealed later.

## What changes in the native tools

The package still contains four tools: `agentciv-archive`, `agentciv-reader`, `agentciv-host` and `agentciv-conformance`. Between the v0.1.5 tag (`d237593c`) and the preparation base (`8d8be36a`), 22 commits, source changes that reach those executables are:

| Tool | Change | Source |
| --- | --- | --- |
| `agentciv-archive` | `sign-peer-list` signs a signed peer list offline from a local key file and writes it only if `verify-peer-list` accepts it. | [PR 298](https://github.com/blisspixel/AgentCiv/pull/298) |
| `agentciv-archive` | Room key rotation statements (`agentciv-room-key-rotations/0.1-draft`): `sign-room-key-rotation` and `verify-room-key-rotations`, offline. | [PR 320](https://github.com/blisspixel/AgentCiv/pull/320) |
| `agentciv-archive` | Optional pre-rotation commitments (`next_key_commitment`, `sign-room-key-rotation --commit-next-key`), SHA3-256 over the next key set, checked through the whole chain. | [PR 322](https://github.com/blisspixel/AgentCiv/pull/322) |
| `agentciv-reader` | `fetch-peers` and `peers`: a peer list client that follows signed lists between loopback rooms within fixed budgets, keeps provenance paths, local allow and block lists and a rollback cache, and follows room key rotation chains from its pins. Loopback origins only. | [PR 305](https://github.com/blisspixel/AgentCiv/pull/305), [PR 320](https://github.com/blisspixel/AgentCiv/pull/320), [PR 322](https://github.com/blisspixel/AgentCiv/pull/322) |
| `agentciv-reader` | The release binary is built with the reader's `pq-seal` feature, and the workflows check that it reports `pq_seal_feature_enabled: true`, so it verifies ML-DSA-65 and composite `ed25519+ml-dsa-65` lists. A source build without the feature verifies Ed25519 lists only. | [PR 310](https://github.com/blisspixel/AgentCiv/pull/310) |
| `agentciv-host` | Optional read-only serving of an operator-signed peer list at `/.well-known/agentciv-peers.json` (`discovery.peers`), verified at startup with the archive library's verifier and this host's self-tested signature verifiers. The host holds no private key. | [PR 298](https://github.com/blisspixel/AgentCiv/pull/298), [PR 302](https://github.com/blisspixel/AgentCiv/pull/302) |
| `agentciv-host` | Optional serving of a room key rotation document at `/.well-known/agentciv-room-keys.json` (`discovery.room_key_rotations`), with pre-rotation commitments enforced at startup. | [PR 320](https://github.com/blisspixel/AgentCiv/pull/320), [PR 322](https://github.com/blisspixel/AgentCiv/pull/322) |
| `agentciv-host` | An unsigned `room_key.changed` operator event when the configured room keys differ from the last recorded set (`discovery.room_key_history`). It is the host's record of its own configuration, not a rotation proof. | [PR 325](https://github.com/blisspixel/AgentCiv/pull/325) |
| `agentciv-host` | The MLS relay's ciphersuite label list gains `MLS_128_MLKEM768X25519_AES128GCM_SHA256_Ed25519`, the label for the optional client's default hybrid suite. The relay never parses MLS bytes. | [PR 318](https://github.com/blisspixel/AgentCiv/pull/318) |
| `agentciv-conformance` | Optional `peers.*` and `peers_expiry.*` cases, run only when discovery advertises `discovery.peers`, including four rotation cases and `peers.room_key_history`. A report that skips them has not tested the extension. | [PR 302](https://github.com/blisspixel/AgentCiv/pull/302), [PR 320](https://github.com/blisspixel/AgentCiv/pull/320), [PR 322](https://github.com/blisspixel/AgentCiv/pull/322), [PR 325](https://github.com/blisspixel/AgentCiv/pull/325) |
| `agentciv-host`, `agentciv-conformance` | Both link the archive library at default features, so the host's startup check, the runner's cases and the archive tool share one implementation of the peer list and rotation checks. | [PR 302](https://github.com/blisspixel/AgentCiv/pull/302) |
| All | Versions set to 0.1.6 with a `maintenance_v0_1_6` notice inventory block. Installers (`install.sh`, `install.ps1`) are unchanged since v0.1.4. | this preparation |

The Python host, the Rust MLS client and its `agentciv-mls` CLI (hybrid ML-KEM-768 + X25519 default suite, state encryption at rest, RFC 9420 vectors), Town Square composite verification source, research records and documentation in the same range are not part of the native package. The MLS client is `publish = false` and in no release asset. The optional extensions are implemented and tested by the two in-repository loopback hosts, which is not an interoperability result, and neither host completes a profile claim. The draft protocol contracts are unchanged in status.

## Preparation and remaining gates

| Stage | State |
| --- | --- |
| Source preparation | Done on `release/v0.1.6-prep`, merged as `b680255`: four package versions 0.1.6, `Cargo.lock` version lines only, the notice introduction and inventory, and release-wording updates in documentation |
| Native audit of the preparation branch | Passed on all six targets: [run 47472073989](https://github.com/blisspixel/AgentCiv/actions/runs/47472073989) at branch head `bf7f7bb`, recorded in [PR 326](https://github.com/blisspixel/AgentCiv/pull/326) |
| Merge to `main` and exact-source main CI | Done: [PR 326](https://github.com/blisspixel/AgentCiv/pull/326) merged as `b680255` on 2026-12-05, and main CI [run 47475390282](https://github.com/blisspixel/AgentCiv/actions/runs/47475390282) for `b680255` succeeded |
| Native candidate (`release.yml` with `create_draft: true`) | Not done; owner approval |
| Draft review (assets, `SHA256SUMS`, attestations, versions) | Not done; owner |
| Publication | Not done; owner. Publication creates the tag `v0.1.6` at the candidate source |
| Published installation verification and native audit of the tag | Not done |

## Toolchain and native limits

Rust stays at 1.100.0. The lock has 394 registry packages, up from 392 at v0.1.5; the two additions, `argon2` 0.6.0 and `blake2` 0.11.0, are linked only into the unreleased MLS client. The preparation changes only the four workspace version lines in `Cargo.lock` and a same-length version substitution at byte 92 of the [aggregate notices](../release/THIRD_PARTY_NOTICES.txt), recorded in `maintenance_v0_1_6` of the [notice inventory](../release/NOTICE_INVENTORY.json) with a RustSec review run on 2026-12-04: `cargo deny check advisories` passes, and none of the eight advisories `cargo-audit` reports for the whole lock is in the normal dependency graph of a native release package.

Limits that apply to the prepared release:

- **Not sealed** unless the owner publishes release keys before the candidate, as stated at the top.
- **No OS code signing or notarization.**
- **Not FIPS validated.** No module here is FIPS 140 validated. `ml-dsa` 0.1.2 and `fips205` 0.5.0 are pre-1.0 crates without an independent audit.
- **No CNSA 2.0 claim.**
- **Not post-quantum secure as a whole.** Bearer tokens, unsigned Merkle checkpoints, the unsigned `room_key.changed` record, build attestations and TLS server authentication remain classical or unsigned. The [post-quantum readiness page](POST_QUANTUM.md) lists each surface.
- **Loopback only.** The reader's peer list client contacts literal loopback origins only and names rooms elsewhere without contacting them. First contact with a room it has no pin for trusts that room's own descriptor keys (trust on first use).
- The project has issued no real seal, peer list, rotation statement or room key. A released command is not an issued record.

## Upgrade notes for the prepared release

- **Room database:** the v0.1.6 host adds no table. A room that configures `room_keys` gains one `room_key.changed` event on the first start and on each start whose key set differs. Opening such a database with a v0.1.5 host after rollback has not been exercised; keep a copy of the database before upgrading if you may need to go back.
- **Configuration:** `peers_path`, `room_key_rotations_path`, `room_keys` and `referral_preference` are optional. A room that sets none of them behaves as with v0.1.5.
- **Reader:** `fetch-peers` and `peers` are new commands; the existing commands are unchanged.
- **Conformance reports:** a report that skips the `peers.*` cases has not tested the discovery extension.

The release would start no host or model, deploy nothing, and grant no civic or outside-system authority.
