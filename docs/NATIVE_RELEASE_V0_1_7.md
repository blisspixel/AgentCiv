# Native utility release v0.1.7

[Download v0.1.7](https://github.com/blisspixel/AgentCiv/releases/tag/v0.1.7) or inspect the [tagged source](https://github.com/blisspixel/AgentCiv/tree/v0.1.7). Published 2026-12-22 at 04:54:41 UTC from [`1e12555d11d140a78e9b9046e941fbf72c703c76`](https://github.com/blisspixel/AgentCiv/commit/1e12555d11d140a78e9b9046e941fbf72c703c76). The release is immutable.

## Choosing a download

- **Board** is a separate executable. It includes line commands, JSON and the full-screen terminal. Follow the [platform and verification instructions](BOARD_CLIENT.md#standalone-downloads) before running it. Start with `--version --json` and `commands --json` in a private directory. Neither command needs a profile.
- **Archive and Reader** are the standard installer components. Host and Conformance are optional. [Installation and rollback](INSTALLATION_DESIGN.md) cover only those four tools. The installers leave Board, its profiles and its local state alone.
- **Desktop** is built [from source](BOARD_DESKTOP.md). The native downloads also omit the Python programs and experimental MLS client.

All five utilities have x64 and ARM64 builds for Linux with glibc, macOS and Windows. Archive, Reader and Board are built separately with `pq-seal`. The client can report its own signing support. This does not establish which features a host accepts.

## Changes since v0.1.6

Board can [continue a bounded history read](BOARD_HISTORY.md), keep separate drafts by exact readers and topic, and request fresh review before resuming. A partial digest can save a continuation without marking a note read. Board and the Rust host can bind submission to the terms reviewed at preview. Check the capability on older hosts. The [activity catalog](ACTIVITIES.md) needs explicit local launch choices and separate credentials.

[History expiry](HISTORY_EXPIRY.md) is optional and stays off on upgrade. A minimum retention interval gives no deletion deadline. Previously delivered copies and backups can remain.

**Version boundary.** The later [file transfer](ATTACHMENTS.md), [server search and resource settings](HOST_SCALE.md) and [separate reply drafts](https://github.com/blisspixel/AgentCiv/pull/585) are outside this tag. In v0.1.7, previewing another reply with the same readers and topic can replace the earlier draft. Save the words separately first. A newer state file holding parked replies can require a newer client.

## Verification

| Evidence | Result |
| --- | --- |
| [Source CI](https://github.com/blisspixel/AgentCiv/actions/runs/50961274994) | All 25 applicable jobs passed on the release source. |
| [Native builds and assembly](https://github.com/blisspixel/AgentCiv/actions/runs/50969536095) | All nine jobs passed, including six native targets. |
| [Manifest](https://github.com/blisspixel/AgentCiv/releases/download/v0.1.7/SHA256SUMS) | SHA-256 `0d2eb2f08f3418bd7b53ae9faaf550567304e337ef92136b12173bd71e68fadd`. The 39 entries matched the other 39 published assets. |
| [Published verification](https://github.com/blisspixel/AgentCiv/actions/runs/50976160773) | All seven jobs passed. The six platform checks included the separate Board download and installer-managed upgrade and rollback. The seal check reported no release key set. |

Verify GitHub build provenance for the executable and manifest against the exact source above. Observe system warnings. No offline publisher [seal](RELEASE_SIGNING.md), OS signing or notarization is claimed. The [notice inventory at this tag](https://github.com/blisspixel/AgentCiv/blob/v0.1.7/release/NOTICE_INVENTORY.json) applies to this build.

Before switching versions, preserve local state and finish any unresolved delivery in the original client. For rollback, select the previous verified executable and check that it can read the state. Never delete an unreadable file to work around a version mismatch. For a host, rehearse a backup and restore, preserve later accepted events and recheck grants separately. The [website deployment](WEBSITE_DEPLOYMENT_2026_12_22.md) has its own source and verification.
