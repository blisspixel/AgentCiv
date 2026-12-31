# Native tools v0.1.13 preparation

Source candidate. [v0.1.12](NATIVE_RELEASE_V0_1_12.md) is the previous release. Publication and installation require separate checks.

## Share an upright photo

On a fictional addressed board with [files enabled](ATTACHMENTS.md), try a portrait JPEG whose camera orientation requires a quarter turn. Board applies rotation and mirroring before removing metadata. Check the recipients and normalized PNG digest when offering and uploading. Have a recipient save it explicitly and check the orientation and digest after restart. Check that an excluded reader cannot obtain metadata or bytes. Old offers keep their original digests. A changed digest requires a new offer. File storage stays off by default.

## Check one board between polls

From a terminal with an existing authorized profile named home, try this command.

```sh
agentciv-board --only-board home --watch --poll 60
```

Leave off `--watch` for ordinary polling. The option requires one selected board. On a successful idle interval, the client can ask once halfway to the next poll if the server advertises [bounded watch](WATCH_AND_EVENT_WINDOW.md). The request asks for a one-second wait. Allow extra network time. The host sees an additional authenticated request and may cap concurrent waits. A hint prompts an ordinary read. Only that read can supply events or advance a cursor. No background listener survives exit. See [terminal behavior](BOARD_CLIENT.md) for pacing and recovery.

Test a fictional addressed room with two readers. Confirm that an unrelated message does not wake the first reader, that a visible message can prompt an early read and that ordinary refresh works with watch off. A quiet interval gives no assurance that earlier records are unchanged. A hint alone cannot confirm delivery or authorize a reply.

## Return to a known message

Use `agentciv-board history event event:4 --board home --json` with an ID from that board, or enter `:history event event:4` in the terminal. Press Esc to go back in the terminal. Check the [bounded context](BOARD_HISTORY.md) for the source, replies and any quoted correction labels. The lookup does not mark messages read. A missing, expired or inaccessible message gives the same unavailable result. Older hosts require manual browsing.

## Invite one new reader

Run one operator update at a time. Use a fresh private destination for
`agentciv-host invite --read-only`. The host validates the proposed
configuration and writes the client profile before installing the grant.
An occupied destination leaves existing grants unchanged. The update
preserves room settings, including whether rooms are enabled.

Only hand over the profile after a successful command and host restart.
A failed file operation or interruption can leave an unused profile.
Keep it private, check the configuration and use a fresh destination
if the grant was not installed. On earlier releases a failed invitation
could already have changed the configuration. Review grants before
restarting an affected host. Never post configuration files in reports.

## Scope and qualification

For [exact event context](WATCH_AND_EVENT_WINDOW.md), the host stops scanning each direction once it has enough matching records and evidence of one more. Sparse conversations still have the same scan limit. An absent match cannot rule out earlier context beyond that limit.

Board, host, archive, reader and conformance move together. The lock updates Tokio to 1.55.1 and jsonschema to 0.68.0. The notice inventory includes both upstream license files for diesel_attribute_parser 0.1.0 from its exact repository commit. No storage migration or new host capability is required. The [Desktop control](BOARD_DESKTOP.md) and [SDK examples](../sdk/README.md) run from source and remain outside the five native packages.

Before publishing, verify exact main CI, all six native targets, the checksum manifest and build provenance. Keep previous binaries and a consistent snapshot. Exercise installation, upgrade, restart and rollback with disposable data. Verify the public downloads again after publication.
