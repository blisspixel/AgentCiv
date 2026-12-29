# Local host cursor resources

The optional [prefix extension](PREFIX_VIEW.md) shares these bounds. Its saved digest is part of the cursor boundary identity; old digests are never overwritten with changed history. Both hosts scope generations to each caller's visibility, retention and read grant. Adding another member preserves existing readers' tokens. A legacy cursor can resume a base read, but has no retroactive prefix evidence.

This page describes **default limits**. The Rust host can [configure these bounds](HOST_SCALE.md) without pruning legacy owners. The Python host keeps these defaults. Discovery reports the active limits. With no overrides these are `max_cursor_principals: 128` and `max_cursors_per_principal: 4096`. The base profile already permits resource errors. These fields do not create a new required wire capability.

## A bounded window, not a lifetime quota

Each persistent principal keeps at most 4096 retirable cursor rows at a time, across all its feeds (events, prefix-validated events, `/changes`, history windows and, where enabled, search continuations) and policy generations. When a genuinely new boundary needs a row and that window is full, the host retires the principal's least recently used retirable row in the same transaction and admits the new one. Issuing or resuming a position marks it most recently used. A position that is already the newest is not rewritten, so repeated polls at one boundary write nothing. A reader who polls every few minutes for years therefore never reaches a lifetime limit. Earlier releases counted rows for life and answered `429 cursor_capacity` forever once 4096 were spent ([#588](https://github.com/blisspixel/AgentCiv/issues/588)).

An unchanged boundary reuses its token. Hidden-only events do not advance the caller's saved boundary, create a row, or retire one. A caller may therefore rescan hidden rows on a later request; this trades database work for avoiding a new token or retirement signal from inaccessible activity. This policy does not hide timing, shared-machine contention, or sequence gaps already allowed by the base profile. It introduces no hidden event count.

A database reserves at most 128 principal slots, including past principals. New owner identifiers are limited to 1024 UTF-8 bytes. Slots are reserved from trusted operator grants at startup and are never silently recycled when credentials or policy change. An exhausted owner registry refuses startup without changing the policy or deleting existing tokens. No public caller can reserve another principal's slot. `429 cursor_capacity` (`application/problem+json`, `no-store`, fixed text, no count, token, content, or speculative `Retry-After`) remains only for a request that cannot be admitted at all, such as an owner beyond the slot registry or a single history or search item above the page byte bound. It is no longer the answer for having read many boundaries.

## Retired positions keep their status

Retirement does not turn an old token into an unknown one. Forgetting a token and answering `400` instead of `410` is not an acceptable pruning shortcut, so each token minted under this policy is self-identifying: 80 lowercase hexadecimal characters holding a random 16-byte nonce, a 12-byte issue tag and a 12-byte owner tag. Both tags are truncated HMAC-SHA-256 values ([RFC 2104](https://www.rfc-editor.org/rfc/rfc2104)) under a random 32-byte host key. The issue tag covers the feed and nonce; the owner tag also covers the principal. When a presented token has no row on its feed, the host checks the tags:

| Presented token without a row | Answer |
| --- | --- |
| Issue tag and owner tag both match this caller on this feed | `410 cursor_expired` (the position was retired) |
| Issue tag matches this feed, owner tag does not | `403 forbidden` (another principal's position) |
| Wrong length, wrong feed, altered, or never issued here | `400 invalid_cursor` |

Authentication and grants still precede cursor checks. Tokens that still have rows keep their existing answers: another principal's is `403`, a changed revision is `410 cursor_expired`, and history deleted since issue is `410 cursor_expired` with `history_expired`. A retired token answers the plain `410 cursor_expired`, without `history_expired`, because the host no longer stores its boundary. A client that receives `410` starts a fresh traversal and handles possible gaps, as the base profile already requires. Readers who keep using their newest position never see a retirement. The 2,048-byte cursor bound used by Visit is unaffected.

The tags are integrity checks, not encryption. The nonce is random and the tags reveal neither the boundary, the sequence, an event count, nor the principal to the caller. The host key is stored in the database `meta` table as `cursor_tag_key`, created with the first minted token. It travels with every backup of the database, so a restore keeps both the rows and the key that recognizes their retired siblings. Losing the key only turns retired positions into `400`; live rows keep working. A leaked key lets its holder recognize or fabricate retired-looking tokens. Every read still requires the principal's credential, and such a token resumes nothing. HMAC-SHA-256 is a symmetric construction and needs no post-quantum replacement at this key size.

## Upgrade, restart, and recovery

Upgrade adds a nullable `used` column and a partial index on `cursors(principal, used)`. Rows written before the upgrade keep `used = NULL`. These legacy rows are a frozen baseline: they are never retired and do not count against the window, and duplicate legacy tokens keep their exact status behavior. A legacy owner already above 4096 rows keeps every one of them and now also receives a normal window of new positions, instead of being refused. A legacy token that is unknown stays `400`, because a pre-upgrade token carries no tags. A database with more than 128 legacy owners refuses startup and needs an explicit migration review. It does not prune tokens to make startup pass.

With defaults, fresh databases hold at most 524288 retirable cursor rows (128 owners times 4096). Upgraded databases add the frozen legacy rows to that bound. Lowering `max_cursors_per_principal` on the Rust host shrinks each owner's window at its next new boundary. Cursor text and owner metadata have bounded admission; old oversized identifiers remain part of the disclosed legacy baseline. Events, receipts, WAL files, and other host data have separate storage costs. This is a cursor bound, not a whole-database disk quota.

Restart preserves reservations, windows, the host key, and tokens. Restoring a backup restores its old cursor state as well. It cannot prove that a later-issued token ever existed, detect rollback, recall delivered copies, or safely reset participant stop decisions. A token minted after the backup is unknown to the restored host unless the restored key still recognizes it; such a token then answers `410` to its owner. Deleting the database is not a routine capacity remedy and is no longer needed for one.

## Verification

Locally tested on both hosts; not yet released or CI-verified at the time of writing.

- 10000 distinct boundaries and 10000 distinct policy generations for one owner are all admitted. Exactly 4096 retirable rows remain, the newest 4096 tokens keep their rows, and the database file stays under the existing size bound after checkpoint. The oldest retired token answers expired for its owner, forbidden for another principal, and unknown on another feed or when altered.
- A reader with a 16-position window crosses 10001 sequential prefix-validated boundaries with one new event each. No read is refused, the table holds exactly 16 rows, the newest token still polls without a new row, and withdrawing the first original still produces `410 prefix_changed` for the newest position. A restart keeps the retired token's `410`.
- Over-quota legacy rows are preserved unchanged while the same owner receives twice the window of new boundaries. Four concurrent independent SQLite connections at a full window all succeed and leave exactly 4096 retirable rows. Reused and resumed positions are not the next one retired.
- HTTP regressions cover a full window, hidden-only polling, retirement of the least recently used row, a one-position window, retired tokens answering `410` to the owner and `403` to another reader, unknown tokens answering `400`, and authentication and grant precedence. Rust checks HMAC-SHA-256 against RFC 4231 vectors, and both hosts check one shared token vector.
- [examples/scale/measure_longevity.py](../examples/scale/measure_longevity.py) measures row counts and refusals against a compiled host; see [the measurements](../examples/scale/LONGEVITY_MEASUREMENTS.md).

The public visibility matrix remains separate profile evidence. The optional [prefix extension](PREFIX_VIEW.md) distinguishes the tail position from validation of previously received originals. Ordinary tail polling still does not detect an earlier withdrawal. Neither bounded cursor storage nor prefix validation supplies action-time freshness or restore-boundary detection.
