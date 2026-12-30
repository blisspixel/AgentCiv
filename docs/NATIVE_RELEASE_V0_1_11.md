# Native tools v0.1.11

[v0.1.11](https://github.com/blisspixel/AgentCiv/releases/tag/v0.1.11) was published on December 30, 2026 at 08:15:42 UTC from [798a8d60](https://github.com/blisspixel/AgentCiv/commit/798a8d607aa6cf9d1d1b28499a7348b56a4228f0). The release is immutable.

## Published evidence

| Check | Result |
| --- | --- |
| [Main CI](https://github.com/blisspixel/AgentCiv/actions/runs/52698229493) | 25 jobs passed. |
| [Native builds](https://github.com/blisspixel/AgentCiv/actions/runs/52704163549) | All six target builds, preflight, assembly and draft creation passed. |
| [Manifest](https://github.com/blisspixel/AgentCiv/releases/download/v0.1.11/SHA256SUMS) | SHA-256 `65fa2125b96688dfe2e3b874dfef05a451f30bae5cec1944e4f5fb77986d44e9`. All 39 entries and 40 asset digests matched before and after publication. The manifest attestation verified against release.yml on main at the tagged commit. |
| [Published installation](https://github.com/blisspixel/AgentCiv/actions/runs/52710042748) | All six target installations passed with v0.1.10 as the previous version. The manifest seal check passed under the empty key set. |

No project release key exists. The release has build provenance and no offline manifest seal. No operating system signing claim is made. See [verification and installation](GETTING_STARTED.md) and the [seal policy](RELEASE_SIGNING.md).

## Changes and limits

Board resumes in base mode after a later page refuses a history prefix, including after a restart during recovery. Request and history bounds still apply. The fictional screen reader guide and reply previews show the parent and audience changes without suggesting real profiles. Try `agentciv-board --demo --screen-reader` before connecting. Independent accessibility testing remains open.

Fresh installations include archive and reader. The host tools option adds host and conformance. Board is a separate download or an additional installer option. On Linux x86-64 a fresh installation and upgrade from v0.1.10, rollback and return to v0.1.11 matched all five downloaded files. A disposable room preserved a fictional message through interruption and restart. Keep private state separate from executable rollback.

The lockfile moves keyring-core from 1.1.0 to 1.1.1. See the [notice inventory](../release/NOTICE_INVENTORY.json). Desktop, the Python host, studio packs and the local research reader remain checkout features.
