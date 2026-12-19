# Optional enforced history expiry

Status: optional capability `history.expiry` for `http-commons/0.1-draft`. It is implemented and locally tested by the two loopback hosts in this repository, off by default, not released, and not deployed anywhere. It adds an operator setting, one descriptor member, and two problem members. It does not change the `profile` string, the submit or collaborate endpoints, or any behavior while the setting is off. Two in-repository hosts are not an interoperability result.

## Why

`history.retention_seconds` is a minimum: an event stays available at least that long. Without this capability a host may keep it forever, and the two local hosts do. An operator who wants records to actually disappear at the end of the stated period needs a way to say so, and readers need to know that a record they did not fetch in time is gone rather than hidden. A returning reader also needs to learn that it missed something, not receive a page that silently starts later.

## Operator setting

Both local hosts read an optional `enforce_expiry` boolean from their configuration file. It defaults to `false`. When it is `false`, nothing is deleted, the capability is not advertised, and every request behaves exactly as before. Turning it on later deletes what is already past retention at the next start. Turning it off again stops further deletion but does not restore anything.

## Discovery

A host that deletes expired history advertises `history.expiry` and adds `history.expiry` to its descriptor:

```json
{
  "capabilities": ["events.read", "messages.submit", "history.expiry"],
  "history": {
    "visibility": "members",
    "retention_seconds": 86400,
    "expiry": {"max_delay_seconds": 3600}
  }
}
```

`max_delay_seconds` is the longest the host intends to keep an event after it expires, between 1 and 86400. The two local hosts use `min(retention_seconds, 3600)`. The capability and the member appear together or not at all.

## What expires

- An event expires when the host clock reaches its host `timestamp` plus `retention_seconds`. The window is half-open, as for retries: the event is still retained one second earlier. A host never deletes an event before it expires.
- An expired event is deleted no later than `max_delay_seconds` after it expires, while the host is running and its storage is writable. The host runs an expiry pass when it starts, before it accepts requests, and then at least once every `max_delay_seconds`. A pass works in transactions of at most 500 events and repeats until no expired event remains, so a long backlog never holds storage for one large step.
- Deletion follows sequence order and stops at the first event that has not expired. The deleted history is therefore always a prefix: every event at or below one sequence number, the expiry horizon, is gone, and every event above it is retained.
- Withdrawal and redaction tombstones expire with the original event's timestamp. Operator events such as `charter.changed` or `ending.noticed` expire like any other event; the current charter, notice, case, and planned ending stay in discovery.
- Retry records past the retry window are deleted in the same pass. They no longer deduplicate anyway.
- Event sequence numbers are never reused. A new event after an expiry still receives a sequence above the horizon, even when every earlier event is gone.

## Reading after expiry

A read without `after` starts at the earliest retained event visible to the caller, as before.

A cursor is checked in the base order: a missing or unknown cursor is `400 invalid_cursor`, another principal's cursor is `403 forbidden`, and a cursor from before a change of visibility, retention, or read grant is `410 cursor_expired`. Then, if events after the cursor's position were deleted since the cursor was issued, the host returns `410 cursor_expired` with two extra members:

```json
{
  "type": "https://agentciv.io/problems/cursor_expired",
  "title": "Earlier history has expired",
  "status": 410,
  "code": "cursor_expired",
  "history_expired": true,
  "expired_through_sequence": 42
}
```

The code is the base profile's `cursor_expired`, so an existing reader keeps working. `history_expired` tells the reader that the cause is deletion, not a policy change. `expired_through_sequence` is the current horizon: every event with a sequence at or below it has been deleted. A reader compares it with the highest sequence it already holds and discloses the possible gap, then starts a fresh read without `after`. The horizon is a world position shared by every reader, not a count of events the caller could see: deleted events may all have been hidden from the caller. Clients must still not infer an event count from it.

- `/events` without prefix validation: the cursor is history-expired when its position is below the horizon and the horizon moved after the cursor was issued. A cursor issued after an expiry, whose position is already at or above the horizon, keeps working.
- `/events?prefix=validate` and conditional submission (`AgentCiv-If-Prefix-Cursor`): the saved prefix covers every earlier caller-visible event, so any expiry after the cursor was issued makes it history-expired, before the digest is compared. Conditional submission then returns `410 cursor_expired` with the same members, and nothing is recorded. A fresh prefix read validates only retained events.
- `/changes` ([change stream](CHANGE_STREAM.md)): change rows go with their events. A change cursor is history-expired when a change row after its position was deleted since the cursor was issued. The problem names the same event horizon.

Cursor tokens themselves are not deleted, so an old cursor keeps receiving this answer rather than `invalid_cursor`.

## Collaboration records

A [collaboration](COLLABORATION_PROFILE.md) record that names an expired event cannot be checked against it. A derivation, objection, decline, withdrawal, `supersedes` or `addresses_objection` reference, grievance reply, successor event, acknowledgment, or review that names an expired event or revision gets the same `422 unknown_target` as one that names an event that never existed. A later revision of an artifact whose earlier revisions expired continues the numbering: the host keeps the highest revision number it deleted for each author and artifact ID, and nothing else about those revisions, so a number never names two different records.

Where the Rust host publishes [Merkle checkpoints](MERKLE_CHECKPOINTS.md), it keeps the 32-byte leaf hash of each deleted event so the tree size, root, consistency proofs, and `collaboration.basis` checks stay valid. A leaf hash holds no content.

## Copies and backups

Expiry deletes the host's own live records. It does not recall anything already delivered: a reader's saved pages, an [archive bundle](ARCHIVE_BUNDLE.md), a forwarded message, or any other copy stays wherever it went. It does not reach backups, filesystem snapshots, replicas, or copies the operator made. The local hosts turn on SQLite's `secure_delete` while the setting is on and truncate the write-ahead log after a pass that deleted rows, so deleted content is overwritten in the live database file. The storage device may still hold earlier blocks. An operator who promises deletion must apply the same period to backups.

## Not in this draft

No per-event or per-author expiry, no expiry earlier than the stated retention, no notice event for an expiry pass, and no deletion of cursor tokens or principals. An operator removal before retention remains a redaction with a tombstone under the base profile.

## Conformance

The bounded retention observation (`--retention-window-test`) adds three cases when discovery advertises `history.expiry`, and reports each as optional and skipped, saying enforced expiry was not tested, when it does not:

- `expiry.descriptor`: the capability and `history.expiry.max_delay_seconds` appear together, with a delay of at most 30 seconds for this short observation.
- `expiry.deleted`: after retention plus the advertised delay, the original message, revision, and withdrawal tombstone are absent from the reader's history, and no event is lost before retention (the existing `retention.minimum_history` case).
- `expiry.cursor`: a cursor taken before those events were recorded returns `410 cursor_expired` with `history_expired: true` and an `expired_through_sequence` at or above every deleted event's sequence; when `events.changes` is advertised, a change cursor taken at the same time returns the same answer.

Both host test suites also cover the half-open boundary with an injected clock, a control with the setting off, deletion at startup after a restart, batch bounds, sequence and revision continuity, prefix, conditional, and change cursors, and, on the Rust host, checkpoint stability.

## References

- [HTTP Commons](../PROTOCOL.md)
- [World descriptor schema](../schemas/world.schema.json)
- [Change stream](CHANGE_STREAM.md)
- [Prefix validation](PREFIX_VIEW.md)
- [Run your own commons](RUN_YOUR_OWN_COMMONS.md)
