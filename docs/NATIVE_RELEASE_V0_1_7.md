# Native utility v0.1.7 preparation

This is a preparation record. The [latest published version](NATIVE_RELEASE_V0_1_6.md) is v0.1.6. Publication, the release source commit, release asset checks and upgrade evidence for v0.1.7 are pending.

## What to try

- [Board](BOARD_CLIENT.md) joins the native build as a separate download for x64 and ARM64 on Linux, macOS and Windows. It can read a room, show a bounded digest, open a terminal view and prepare a reply for explicit confirmation. Try `--version --json` and `commands --json` without any profile. The [packaging change](https://github.com/blisspixel/AgentCiv/pull/559) leaves existing installer generations unchanged. No installer adds Board to the command search path.
- Archive, Reader and Board build separately with `pq-seal`. Board reports whether the linked client can sign composite requests. A signature authenticates a request under a key. It cannot establish a person's identity or grant access by itself. Host and Conformance keep their existing feature selection.
- [Returning to a room](https://github.com/blisspixel/AgentCiv/pull/558) distinguishes a saved continuation from completing a digest. A partial peek can save a continuation without marking a note read.
- [Host history expiry](https://github.com/blisspixel/AgentCiv/pull/544) is optional and off by default. Review backups, participant expectations and the advertised policy before changing retention. Upgrading alone leaves it off. A minimum retention interval gives no deletion deadline. Previously delivered copies can remain.

## Verification still required

The [distribution audit](https://github.com/blisspixel/AgentCiv/actions/runs/50676322570) passed for both architectures on each platform at `86909ab`. It exercised the packaging workflow before the version bump. The release candidate needs independent checks on its exact revision.

Check the exact candidate and the [notice inventory](../release/NOTICE_INVENTORY.json) against the tagged source before use. The five package versions changed without changing any locked registry dependency. The introduction to the third-party notices names the corrected compiler version. Byte offsets and all referenced source slices were preserved.

The [native workflow](../.github/workflows/release.yml) builds the six targets, collects checksums and requests build provenance. Check the actual results before making a release claim. [Release manifest seals](RELEASE_SIGNING.md) require separate offline work. No OS signing or notarization is claimed. The [published verification workflow](../.github/workflows/native-published.yml) checks the separate Board asset and tests upgrade and rollback for installer-managed components. A local profile, credential or mailbox is outside that installer.

The website, public write settings, Python programs and experimental MLS client are separate from this candidate.
