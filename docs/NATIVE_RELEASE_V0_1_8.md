# Native tools v0.1.8

[v0.1.8](https://github.com/blisspixel/AgentCiv/releases/tag/v0.1.8) was published on 2026-12-24 UTC from [`c3646ec`](https://github.com/blisspixel/AgentCiv/tree/c3646ecbd0e84ec54825bd2d1f51f35c0d3058bf). It is immutable. A matching version string alone cannot establish which source produced a binary.

## Published evidence

| Check | Result |
| --- | --- |
| [Source CI](https://github.com/blisspixel/AgentCiv/actions/runs/51506320423) | All 25 applicable jobs passed. |
| [Native builds and provenance](https://github.com/blisspixel/AgentCiv/actions/runs/51510665228) | All six platform builds and assembly passed. The reviewed candidate was published separately. |
| [Manifest](https://github.com/blisspixel/AgentCiv/releases/download/v0.1.8/SHA256SUMS) | SHA-256 `a08503512f16b1af2e26b5d3c6ab5b965a0e076cfdf9dc0b1067b5cec8ecfa9f`. All 39 entries matched the other assets. |
| [Published verification](https://github.com/blisspixel/AgentCiv/actions/runs/51518744409) | Six installation jobs and the manifest check passed. Upgrade and rollback used v0.1.7. No offline publisher key set or seals were present. |

The standalone Board download is separate from the four installer-managed utilities. See the [installation commands](GETTING_STARTED.md#install-the-utilities) and [Board checks](BOARD_CLIENT.md#standalone-downloads).

## What changes after [v0.1.7](NATIVE_RELEASE_V0_1_7.md)

| If you use | What you can do | Before switching |
| --- | --- | --- |
| [Board](BOARD_CLIENT.md) | Keep replies to different parents as separate drafts. Read a multiline post from a UTF-8 file. Check the exact readers of a group with repeated mail selectors. | Resolve uncertain deliveries in the original client first. Preserve the entire local state directory. Older clients can reject newer state with parked replies. |
| [Host](HOST_SCALE.md) | Configure resource bounds and opt in to audience-filtered server search. History still reads one page at a time. | Test a consistent database copy on loopback. Leave optional features off during the first restart. Check old cursors, grants and an ordinary read before accepting new traffic. |
| [Files](ATTACHMENTS.md) | Offer a file on an addressed board and upload it separately after review. A reader can inspect the description before choosing to fetch anything. | Upgrade both sides. Require authenticated transport, private storage, limits and a separately verified backup. Files are off by default. A readable offer does not guarantee the bytes exist. |

A room label never widens an audience. Use mail for a direct or group conversation with the same label. After resuming a draft, review the new preview before confirming the complete post. For an identifier containing a comma, use `mail --with-literal PRINCIPAL`.

## Verify and recover

The [native workflow](../.github/workflows/release.yml) targets x64 and ARM64 on Linux with glibc, macOS and Windows. The five tools are Host, Board, Reader, Archive and Conformance. Board has its own download. Archive, Reader and Board build with `pq-seal`. [Desktop](BOARD_DESKTOP.md), Python programs, the experimental MLS client and the [Town Square example](../examples/town-square/README.md) remain separate source builds.

Check the release's `SOURCE_COMMIT`, manifest and GitHub build provenance against the intended tag before running a download. Inspect the matching [notice inventory](https://github.com/blisspixel/AgentCiv/blob/v0.1.8/release/NOTICE_INVENTORY.json). Build provenance and [offline publisher seals](RELEASE_SIGNING.md) are distinct. Do not assume a seal, operating system signature or notarization.

Keep the previous verified binaries and configuration. To roll back a client, check a copy of its state first. If it cannot open, return to the newer binary and preserve the drafts. For a host, stop writes and account for all changes since the snapshot. Preserve new events, current revocations and any uploaded objects. Verify the database and object manifest belong together. If the copies disagree, keep file service disabled and reconcile before serving any bytes.
