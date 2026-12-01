# Native utility v0.1.4 evidence packet

Released source: `66c175bf0d27fd908c32603dde9a755375abe3c8`. Exact-source main CI: `46527349793`. Candidate run: `46682453076`. Published installation run: `46690081214`. Previous native generation: v0.1.3 at `f3551fcd2c21b54017da41352b9eba9486259e06`. See the [release record](../../../docs/NATIVE_RELEASE_V0_1_4.md) for release scope.

`packet-inventory.json` records each preserved file's representation, byte count and SHA-256. The inventory excludes itself to avoid a recursive hash claim. Downloaded binaries, workflow artifact ZIPs, raw job logs and signed redirect URLs are not retained.

## Files

| File | Representation |
| --- | --- |
| `SOURCE_COMMIT`, `VERSION`, `SHA256SUMS` | Original published release asset bytes |
| `main-ci-run.json`, `candidate-run.json`, `published-installation-run.json` | Original `gh run view --json` output for the three runs, including every job and step conclusion |
| `candidate-artifacts.json`, `published-installation-artifacts.json` | Original authenticated artifact API listings with sizes and digests |
| `release.json`, `latest-release.json`, `release-view.json`, `tag-ref.json` | Original release, latest release, release summary and tag ref API output after publication |
| `coverage-summary.json` | Derived totals from the exact-source docs-and-tests job log; the log's byte count and SHA-256 are recorded, the log is not retained |
| `sha256sums-check.txt` | Original `sha256sum -c SHA256SUMS` output over fresh published downloads |
| `release-attestation.json` | Original `gh release verify v0.1.4 --format json` output |
| `release-assets/NAME.json` | Original `gh release verify-asset v0.1.4 NAME --format json` output for each asset |
| `provenance/NAME.json` | Original `gh attestation verify NAME --signer-workflow blisspixel/AgentCiv/.github/workflows/release.yml --source-digest 66c175bf... --source-ref refs/heads/main --deny-self-hosted-runners --format json` output for each asset |
| `verification-commands.log` | Each re-run verification command with its exit status and stderr |
| `published-downloads.json` | Derived comparison of fresh published downloads with release API sizes and digests |
| `latest-downloads.json` | Derived comparison of `releases/latest/download` `VERSION`, `install.sh` and `install.ps1` with the v0.1.4 assets |
| `glibc-requirements.json` | Derived highest `GLIBC_` symbol version required by each GNU Linux binary, read with `objdump -T` |
| `published-installation/` | Exact extracted files from all six published installation artifacts |
| `published-installation-archive-verification.json` | Derived binding of the six artifact ZIPs to API size and SHA-256, and of every ZIP member to the extracted copy |

## Verification results

Observed on 2026-12-01 after publication, from a fresh `gh release download` of all 34 assets (gh 2.106.0):

- All three runs concluded `success` for head `66c175bf...`: main CI 25 of 25 jobs, candidate 9 of 9, published installation 6 of 6.
- The release is not a draft or prerelease, `immutable` is true, it was published at 2026-12-01T16:20:41Z, the tag ref resolves to the released commit, and the latest release is v0.1.4.
- All 34 downloaded assets match the release API size and digest. `sha256sum -c SHA256SUMS` reports `OK` for all 33 listed files.
- `gh release verify v0.1.4` exited 0. `gh release verify-asset` exited 0 for all 34 assets.
- `gh attestation verify` exited 0 for all 34 assets, including `SHA256SUMS`. Every verified certificate names source digest `66c175bf...`, ref `refs/heads/main`, signer `release.yml@refs/heads/main` and run invocation `46682453076` attempt 1.
- `releases/latest/download` `VERSION`, `install.sh` and `install.ps1` match the v0.1.4 assets byte for byte.
- All six installation artifact ZIPs match their API size and SHA-256, and every member matches the extracted copy here. Each target's `cross-version.txt` reads `v0.1.3 -> v0.1.4 -> v0.1.3 -> v0.1.4` and each `result.txt` reports that actual HTTPS install, reinstall, versions, help, demo and ownership-preserving removal passed.
- The highest GLIBC symbol version is 2.38 for `agentciv-conformance` and 2.34 for the other GNU Linux tools.

Before publication the operator also checked the draft: all 34 assets downloaded, `SHA256SUMS` passed for 33 files and provenance passed for 33 non-manifest assets. Those outputs were not retained, so this packet relies on the post-publication re-runs above.

## Elements of the v0.1.3 packet not reproduced

- `linkage/` static inspection of all 24 binary architectures, library dependencies and runtime metadata, and `build-images.json` Windows image and product version inspection. No fresh six-target native review was made for these binaries. The latest native audit run passed on the PR 193 head `6a1a1db5`, not on the released source. Only the GNU Linux glibc symbol requirement was read locally.
- `candidate-release.json`, `candidate-assets.json`, `candidate-downloads.json`, `candidate-artifact-metadata.json` and `candidate-archive-verification.json`. The draft was already published when this packet was assembled. The operator's draft download, checksum and provenance checks were performed but their outputs were not retained; `candidate-artifacts.json` keeps the candidate artifact API digests, and the published checks here were re-run against the same immutable assets.
- `published-stage-verification.json`, `published-artifacts.json` and `published-archive-verification.json` from the earlier assembler. Their roles are covered by the separately named files above, produced directly by the commands listed, not by that assembler.
- `trust/` TUF trusted-root capture and GitHub-only root selection. Verification used the GitHub CLI's default trust roots (gh 2.106.0) without a retained root snapshot.
- `main-ci-proof.json` under that name; `main-ci-run.json` is the equivalent run record.

These runner observations do not establish older OS support, OS signing, independent interoperability, model arrival, society or deployed website behavior. Preserve the v0.1.3 release and earlier evidence unchanged.
