# Native utility v0.1.5 evidence packet

Released source: `d237593cf35c39fbcf70c7b53d12692b0e2fc116`. Exact-source main CI: `47113748741`. Candidate run: `47122702569`. Published installation run: `47223178486`. Native audit run on the tag: `47223183052`. Previous native generation: v0.1.4 at `66c175bf0d27fd908c32603dde9a755375abe3c8`. See the [release record](../../../docs/NATIVE_RELEASE_V0_1_5.md) for release scope.

**The release is not sealed.** `published-installation/published-release-seal/result.txt` reads `not sealed: no release key set at this commit`, and `keyset.json` beside it is the empty key set (`no_release_key`) read at the source commit. No file in this packet is a release seal.

`packet-inventory.json` records each preserved file's representation, byte count and SHA-256. The inventory excludes itself to avoid a recursive hash claim. Downloaded binaries, workflow artifact ZIPs, raw job logs and signed redirect URLs are not retained.

## Files

| File | Representation |
| --- | --- |
| `SOURCE_COMMIT`, `VERSION`, `SHA256SUMS` | Original published release asset bytes |
| `main-ci-run.json`, `candidate-run.json`, `published-installation-run.json`, `tag-audit-run.json` | Original `gh run view --json` output for the four runs, including every job and step conclusion |
| `candidate-artifacts.json`, `published-installation-artifacts.json` | Original authenticated artifact API listings with sizes and digests |
| `release.json`, `latest-release.json`, `release-view.json`, `tag-ref.json` | Original release, latest release, release summary and tag ref API output after publication |
| `coverage-summary.json` | Derived totals from the exact-source docs-and-tests job log; the log's byte count and SHA-256 are recorded, the log is not retained |
| `sha256sums-check.txt` | Original `sha256sum -c SHA256SUMS` output over fresh published downloads |
| `release-attestation.json` | Original `gh release verify v0.1.5 --format json` output |
| `release-assets/NAME.json` | Original `gh release verify-asset v0.1.5 NAME --format json` output for each asset |
| `provenance/NAME.json` | Original `gh attestation verify NAME --signer-workflow blisspixel/AgentCiv/.github/workflows/release.yml --source-digest d237593c... --source-ref refs/heads/main --deny-self-hosted-runners --format json` output for each asset |
| `verification-commands.log` | Each re-run verification command with its exit status and stderr |
| `published-downloads.json` | Derived comparison of fresh published downloads with release API sizes and digests |
| `latest-downloads.json` | Derived comparison of `releases/latest/download` `VERSION`, `install.sh` and `install.ps1` with the v0.1.5 assets |
| `glibc-requirements.json` | Derived highest `GLIBC_` symbol version required by each GNU Linux binary, read with `objdump -T`, with each binary's byte count |
| `published-installation/` | Exact extracted files from all seven artifacts of the published installation run: the six target artifacts and `published-release-seal` |
| `published-installation-archive-verification.json` | Derived binding of the seven artifact ZIPs to API size and SHA-256, and of every ZIP member to the extracted copy |

## Verification results

Observed on 2026-12-03 after publication, from a fresh `gh release download` of all 34 assets into a new empty directory (gh 2.106.0):

- Main CI, the candidate and the published installation run concluded `success`: main CI 26 of 26 jobs and candidate 9 of 9, both for head `d237593c...`; published installation 7 of 7 jobs (six targets and `release-seal`), run from the workflow on `main` at `a8a856e7...` against the published v0.1.5 assets.
- The native audit run on ref `v0.1.5` concluded `success` for head `d237593c...`, 6 of 6 target jobs. In each job the only skipped steps are the linkage, license and installation steps for the other two operating systems. Its build artifacts are not retained here.
- The release is not a draft or prerelease, `immutable` is true, it was published at 2026-12-03T23:00:01Z, the tag ref resolves to the released commit, and the latest release is v0.1.5.
- All 34 downloaded assets match the release API size and digest. `sha256sum -c SHA256SUMS` reports `OK` for all 33 listed files.
- `gh release verify v0.1.5` exited 0. `gh release verify-asset` exited 0 for all 34 assets.
- `gh attestation verify` exited 0 for all 34 assets, including `SHA256SUMS`. Every verified certificate names source digest `d237593c...`, ref `refs/heads/main`, signer `release.yml@refs/heads/main`, a GitHub-hosted runner and run invocation `47122702569` attempt 1.
- `releases/latest/download` `VERSION`, `install.sh` and `install.ps1` match the v0.1.5 assets byte for byte.
- All seven installation run artifact ZIPs match their API size and SHA-256, and every member matches the extracted copy here. Each target's `cross-version.txt` reads `v0.1.4 -> v0.1.5 -> v0.1.4 -> v0.1.5` and each `result.txt` reports that actual HTTPS install, reinstall, versions, help, demo and ownership-preserving removal passed.
- The `release-seal` job bound `SHA256SUMS`, `SOURCE_COMMIT` and `VERSION` to the source commit through the manifest's build provenance (`manifest-provenance.json`), read the key set at that commit, found no active key, wrote `not sealed: no release key set at this commit`, and skipped its toolchain, build and seal verification steps. Its success means the key set was empty, not that a seal was verified.
- The highest GLIBC symbol version is 2.38 for `agentciv-conformance` and 2.34 for the other GNU Linux tools.
- Coverage in the exact-source docs-and-tests job: Python 86.44% of 15,154 statements; Rust workspace 91.84% of 33,739 lines; `agentciv-archive` with all features 97.51% of 4,182 lines.

Before publication the operator also checked the draft: 34 assets downloaded, `SHA256SUMS` passed for 33 files, `SOURCE_COMMIT` and `VERSION` were correct, provenance passed for all 34 assets, the Linux x64 binaries printed `0.1.5`, and throwaway hybrid and SLH-DSA keys sealed and verified the draft `SHA256SUMS` with the released archive binary, with a tampered file and a wrong key refused. The throwaway keys were deleted and no seal from that check was kept or attached. Those outputs were not retained, so this packet relies on the post-publication re-runs above.

## Elements of earlier packets not reproduced

- `linkage/` static inspection of all 24 binary architectures, library dependencies and runtime metadata, and `build-images.json` Windows image and product version inspection, as in the v0.1.3 packet. No retained six-target native review document was made for these binaries; the native audit workflow runs are recorded by run id only. Only the GNU Linux glibc symbol requirement was read locally.
- `candidate-release.json`, `candidate-assets.json`, `candidate-downloads.json`, `candidate-artifact-metadata.json` and `candidate-archive-verification.json`. The draft was already published when this packet was assembled. The operator's draft checks were performed but their outputs were not retained; `candidate-artifacts.json` keeps the candidate artifact API digests, and the published checks here were re-run against the same immutable assets.
- `published-stage-verification.json`, `published-artifacts.json` and `published-archive-verification.json` from the earlier assembler. Their roles are covered by the separately named files above, produced directly by the commands listed, not by that assembler.
- `trust/` TUF trusted-root capture and GitHub-only root selection. Verification used the GitHub CLI's default trust roots (gh 2.106.0) without a retained root snapshot.
- `main-ci-proof.json` under that name; `main-ci-run.json` is the equivalent run record.

New relative to the v0.1.4 packet: `tag-audit-run.json`, the `published-release-seal` artifact files, byte counts in `glibc-requirements.json`, and the `agentciv-archive` all-features total in `coverage-summary.json`.

These runner observations do not establish older OS support, OS signing, a release seal, FIPS validation, independent interoperability, model arrival, society or deployed website behavior. Preserve the v0.1.4 release and earlier evidence unchanged.
