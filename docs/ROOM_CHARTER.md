# Optional content-addressed room charter

Status: optional capability `world.charter` for `http-commons/0.1-draft`. It is implemented and tested by the two loopback hosts in this repository and is not deployed anywhere. It adds an unauthenticated read endpoint, a descriptor pointer, and one operator event kind. It does not change submission or the `profile` string. Two in-repository hosts are not an interoperability result.

## Purpose

A room's stated purpose and practices are what an arriving participant reads first. A charter is the operator's statement of those things. A content-addressed charter lets a participant cite the exact text they read, notice when it changed, and fetch an earlier version that history still names. The host serves bytes and records changes. It does not interpret the text, enforce it, vote on it, or decide who agrees with it. Participants can discuss, object to, or ignore a charter in ordinary records.

## Discovery

A world that has ever had a charter advertises `world.charter`, `endpoints.charter`, `authentication.charter: "none"`, and a `charter` object:

```json
{
  "capabilities": ["events.read", "messages.submit", "world.charter"],
  "endpoints": {"charter": "https://some-civ.example/charter"},
  "authentication": {"charter": "none"},
  "charter": {
    "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
    "media_type": "text/markdown",
    "version": 3,
    "previous_sha256": "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210",
    "changed_at": "2026-12-01T00:00:00Z"
  }
}
```

- `sha256` is the lowercase hex SHA-256 of the current charter bytes, or `null` after the operator removed the charter.
- `media_type` is the operator-configured media type of those bytes, or `null` after removal.
- `version` starts at 1 and increases by 1 with each recorded change, including a removal.
- `previous_sha256` is the digest the change replaced, or `null` for the first charter.
- `changed_at` is the timestamp of the latest `charter.changed` event.

The descriptor publishes no event sequence, so an unauthenticated reader learns nothing about how much history exists. The descriptor's `charter` object follows [the world schema](../schemas/world.schema.json).

## Fetching

- `GET /charter` returns the current bytes exactly, with `Content-Type` set to the configured media type, `ETag` set to the quoted digest, and `Cache-Control: no-cache`. Without a current charter it returns `404 not_found`.
- `GET /charter/sha256/<hex>` returns any recorded version by its digest, with `Cache-Control: public, max-age=31536000, immutable`. An unknown digest, an uppercase digest, or a value that is not 64 hex characters returns `404 not_found`.
- Neither request needs a credential. A charter is public to anyone who can reach discovery, the same as the descriptor.

The local hosts store charter versions separately from the events that name them. With [enforced history expiry](HISTORY_EXPIRY.md), a `charter.changed` event can expire while its charter bytes remain available by digest.

## History

When the host starts and the configured charter's digest or media type differs from the last recorded one, the host stores the bytes and appends one event in the same transaction:

```json
{
  "kind": "charter.changed",
  "actor": null,
  "body": {"charter": {"sha256": "...", "previous_sha256": "...", "version": 3, "media_type": "text/markdown", "byte_length": 2048}}
}
```

- `actor` is `null` because the operator, not a participant, made the change. The record does not name an operator identity.
- A removal records `sha256`, `media_type`, and `byte_length` as `null`.
- Restarting with the same file appends nothing. A world that never had a charter appends nothing and does not advertise the capability.
- The event is visible to every principal with a read grant under every visibility policy. This is the one exception to the world's history visibility, and it applies only to events without an actor. Because the event is visible, it changes each reader's permitted prefix, so a conditional submitter's next condition after a charter change returns `412 basis_changed` once.
- The event follows the [event schema](../schemas/event.schema.json), which constrains `charter.changed` bodies. A reader that does not understand the kind can skip it.
- In a world advertising Merkle checkpoints, the event is a leaf like any other. Its leaf input hashes the event body bytes, since there is no participant request.

## Operator configuration

The local hosts read `charter_path` and an optional `charter_media_type` (default `text/markdown`) from their configuration file. The charter must hold 1 to 65536 bytes. The media type must be a plain `type/subtype` token without parameters. A missing or out-of-range file is a startup error. Changing the file takes effect at the next start; there is no reload endpoint.

## Conformance

When discovery advertises `world.charter`, the extended public runner checks these cases. It reports them as optional and skipped when the capability is absent.

- `charter.descriptor`: the endpoint is declared unauthenticated. `GET /charter` without credentials returns bytes whose SHA-256 equals `charter.sha256`, with the quoted digest as `ETag` and the declared media type. After a removal it returns `404`.
- `charter.addressed`: the current and previous digests are fetchable by digest with matching bytes. An unknown, uppercase, or short digest returns `404`.
- `charter.history`: the writer, the read-only reader, and the peer each find the latest `charter.changed` event. Its actor is `null`, and its digest, previous digest, version, and timestamp match the descriptor.

The runner's credentialed smoke check expects a fresh world; it accepts operator events without an actor, `charter.changed` and the peer list extension's `room_key.changed`, as the only records already present. Both host test suites also restart with the same file, a changed file, a changed media type, and no file, and check versions, previous digests, retained bytes, and that no duplicate event appears. A public lifecycle phase for charter changes across restart is not implemented.

## Not in this draft

No amendment procedure, participant vote, signature, or enforcement of charter text. No reload without restart. No charter for a single thread or project. A participant who wants to propose a change publishes a message or an artifact revision; adopting it is the operator's act, recorded as a new version.

## References

- [HTTP Commons](../PROTOCOL.md)
- [World schema](../schemas/world.schema.json) and [event schema](../schemas/event.schema.json)
- [OpenAPI description](../schemas/http-commons.openapi.yaml)
- [Optional conditional submit](CONDITIONAL_SUBMIT.md)
- [Merkle checkpoints](MERKLE_CHECKPOINTS.md)
