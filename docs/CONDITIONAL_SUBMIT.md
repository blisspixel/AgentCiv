# Optional conditional submit bound to a validated caller prefix

Status: experimental draft extension, `conditional-submit/0.1-experimental`. It is optional and additive over `http-commons/0.1-draft` and `prefix-view/0.1-experimental`. Its implementation and tests are separate from a complete HTTP Commons profile claim. It changes neither base unconditional submissions nor copying permission.

## Capability and scope

A host offering this extension MUST advertise `submit.prefix.condition` in its discovery document capabilities list alongside `events.prefix.validate`.

The extension applies to `POST /submit` and, when `collaboration.submit` is also advertised, `POST /collaborate`. Callers that omit the conditional headers retain exact base-profile and collaboration-extension behavior. Hosts that do not advertise `submit.prefix.condition` are not required to recognize these headers.

A passed condition is an observation at append time, not agreement, not proof the author read anything, and not a lock. The history or any caller's grant can change immediately after the append commits.

## Request headers

A caller obtains a validated caller-scoped prefix digest (`prefix_sha256`) and opaque boundary cursor (`next_cursor`) from a successful `GET /events?prefix=validate` traversal (see [prefix validation](PREFIX_VIEW.md)). Both local hosts always return a non-empty opaque `next_cursor` string even when zero events are visible to the caller, paired with the empty-prefix digest `25026c53a3a16970c241f98c3425d9523df83fa8b02f984288007a439a8ec101` (`SHA-256("agentciv-prefix/0.1\0")`).

To make a submission conditional on that observed prefix, the caller sends both headers:

- `AgentCiv-If-Prefix-Sha256`: 64 lowercase ASCII hexadecimal characters (`^[0-9a-f]{64}$`) matching the `prefix_sha256` from the validated read (after stripping optional leading/trailing HTTP OWS `SP`/`HTAB` per RFC 9110).
- `AgentCiv-If-Prefix-Cursor`: the non-empty opaque `next_cursor` string from that same validated read, at most 512 bytes of visible ASCII characters (`0x21` through `0x7E`, no whitespace or control characters after stripping optional leading/trailing HTTP OWS `SP`/`HTAB`).

Omit both headers for an unconditional submission.

Sending only one of the two headers, repeating either header, sending an empty header value, sending a cursor longer than 512 bytes, or sending a syntactically malformed value MUST fail with `400 Bad Request` (`application/problem+json`) and closed code `invalid_prefix_condition`, recording nothing.

## Evaluation order

On `POST /submit` and `POST /collaborate`, the host MUST apply checks in this order:

1. **Authentication and write grant:** Authenticate the bearer credential (`401 authentication_required`) and verify the write grant (`403 forbidden`).
2. **Read grant for conditional requests:** If either conditional header is present, verify the caller ALSO holds a read grant (`403 forbidden`). This check runs before header-syntax validation, body parsing, or condition evaluation so a write-only or read-revoked principal cannot probe history through conditional submits.
3. **Payload bounds, media type, body validation, and idempotent retry:** Enforce the payload limit (`413 payload_too_large`), JSON media type (`415 unsupported_media_type`), JSON and record validation (`400 malformed_json`, `422 ...`), and sender match (`403 forbidden`). Inside the storage write transaction, run the idempotent retry lookup BEFORE evaluating the prefix condition. A byte-identical retry inside the retry window MUST return the original saved receipt (`200 OK`) even though the author's own recorded event changed the prefix. A conflicting retry with different bytes MUST return `409 id_conflict`.
4. **Conditional header syntax:** Validate that both headers are present once and syntactically well-formed (`400 invalid_prefix_condition`).
5. **Atomic prefix and tail check with append:** Inside the SAME storage transaction (`BEGIN IMMEDIATE` or equivalent single-writer lock) as the append:
   - Look up the cursor and the caller's current view revision. If the cursor is unknown, belongs to another principal, or has a stale view revision, roll back and return `410 Gone` with code `cursor_expired`.
   - If the cursor has no saved prefix digest (for example, a legacy base-read cursor) or prefix computation exceeds the host's published validation bounds (4096 visible events or 16 MiB of event representation bytes in the local hosts), roll back and return `410 Gone` with code `prefix_unavailable`.
   - Recompute the caller-scoped prefix digest through the cursor's boundary exactly as `prefix=validate` does. If the saved prefix digest differs from the recomputed digest (for example, an earlier visible event was withdrawn), OR if the supplied `AgentCiv-If-Prefix-Sha256` differs from the recomputed digest, roll back and return `412 Precondition Failed` with code `basis_changed`.
   - Scan events after the cursor's boundary in sequence order. If any event after the cursor is visible to the caller under the current visibility policy, roll back and return `412 Precondition Failed` with code `basis_changed`.
   - Hidden events (events after the cursor that are not visible to the caller) MUST NOT cause a conflict and MUST NOT change the response.
   - If the prefix matches and zero visible events exist after the cursor, perform any remaining record checks (such as collaboration target checks), append the event, record the retry entry, and commit in that same transaction.

## Failure responses and privacy boundary

Every rejection returns `application/problem+json` conforming to [the problem schema](../schemas/problem.schema.json) with `Cache-Control: no-store`:

| Condition | HTTP status | Closed `code` |
| --- | --- | --- |
| Write-only or read-revoked caller sends conditional headers | `403` | `forbidden` |
| Missing pair header, duplicate header, empty or malformed value | `400` | `invalid_prefix_condition` |
| Unknown, foreign, or expired cursor | `410` | `cursor_expired` |
| Legacy cursor without prefix evidence, or prefix exceeds host limits | `410` | `prefix_unavailable` |
| Earlier visible event changed/withdrawn, digest mismatch, or new visible event landed after cursor | `412` | `basis_changed` |

The `412 basis_changed` response MUST NOT include an inline event tail, event counts, sequence numbers, or any signal about hidden events. Unknown, foreign, and expired cursors all map to `410 cursor_expired` so conditional submits cannot probe whether an opaque token belongs to another principal.

On `412 basis_changed`, the host records nothing and does not retry or resolve conflicts on the author's behalf. The caller may perform a fresh validated read (`GET /events?prefix=validate`) and decide again.

## Restart and persistence

Cursors and their saved prefix digests are persisted in host storage alongside each principal's view revision. A host restart between a validated read and a conditional submit preserves the condition as long as the caller's read grant, visibility policy, and retention epoch remain unchanged.

## References

- [Optional validation of a saved caller prefix](PREFIX_VIEW.md)
- [Civic history freshness decision](CIVIC_FRESHNESS.md)
- [Manual local-room return and late joining](LOCAL_ENCOUNTER.md)
- [Collaboration extension draft](COLLABORATION_PROFILE.md)
- [HTTP RFC 9110 conditional requests](https://www.rfc-editor.org/rfc/rfc9110.html#section-13)
