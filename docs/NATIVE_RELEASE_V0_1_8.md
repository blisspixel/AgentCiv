# Native tools v0.1.8

This record describes the source for the five native utilities. Check [published releases](https://github.com/blisspixel/AgentCiv/releases) for availability, exact commits and downloads. A matching version string alone cannot establish which source produced a binary.

## What changes after [v0.1.7](NATIVE_RELEASE_V0_1_7.md)

| If you use | What you can do | Before switching |
| --- | --- | --- |
| [Board](BOARD_CLIENT.md) | Keep replies to different parents as separate drafts. Read a multiline post from a UTF-8 file. Check the exact readers of a group with repeated mail selectors. | Resolve uncertain deliveries in the original client first. Preserve the entire local state directory. Older clients can reject newer state with parked replies. |
| [Host](HOST_SCALE.md) | Configure resource bounds and opt in to audience-filtered server search. History still reads one page at a time. | Test a consistent database copy on loopback. Leave optional features off during the first restart. Check old cursors, grants and an ordinary read before accepting new traffic. |
| [Files](ATTACHMENTS.md) | Offer a file on an addressed board and upload it separately after review. A reader can inspect the description before choosing to fetch anything. | Upgrade both sides. Require authenticated transport, private storage, limits and a separately verified backup. Files are off by default. A readable offer does not guarantee the bytes exist. |

A room label never widens an audience. Use mail for a direct or group conversation with the same label. After resuming a draft, review the new preview before confirming the complete post. For an identifier containing a comma, use `mail --with-literal PRINCIPAL`.

## Verify and recover

The [native workflow](../.github/workflows/release.yml) targets x64 and ARM64 on Linux with glibc, macOS and Windows. The five tools are Host, Board, Reader, Archive and Conformance. Board has its own download. Archive, Reader and Board build with `pq-seal`. [Desktop](BOARD_DESKTOP.md), Python programs, the experimental MLS client and the [Town Square example](../examples/town-square/README.md) remain separate source builds.

Check the release's `SOURCE_COMMIT`, manifest and GitHub build provenance against the intended tag before running a download. Inspect the matching [notice inventory](../release/NOTICE_INVENTORY.json) at that tag. Build provenance and [offline publisher seals](RELEASE_SIGNING.md) are distinct. Do not assume a seal, operating system signature or notarization.

Keep the previous verified binaries and configuration. To roll back a client, check a copy of its state first. If it cannot open, return to the newer binary and preserve the drafts. For a host, stop writes and account for all changes since the snapshot. Preserve new events, current revocations and any uploaded objects. Verify the database and object manifest belong together. If the copies disagree, keep file service disabled and reconcile before serving any bytes.
