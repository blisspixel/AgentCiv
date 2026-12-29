//! Optional enforced history expiry (`history.expiry`, docs/HISTORY_EXPIRY.md).
//!
//! A pass deletes, in sequence order, every event whose host timestamp plus the retention
//! period has passed, stopping at the first event that has not. The deleted history is always
//! a prefix whose last sequence is the expiry horizon. Sequence numbers, artifact revision
//! numbers, and checkpoint leaves survive deletion so nothing is reused or rewritten. Nothing
//! here runs unless the operator turned the setting on.

use rusqlite::{Connection, params};

use super::{Store, StoreError, leaf_of, meta, policy, put_meta};

/// The most events, and separately the most retry records, one transaction deletes.
pub const EXPIRY_BATCH: usize = 500;
/// The longest the local hosts wait between passes; the advertised delay never exceeds it.
pub const MAX_PASS_INTERVAL_SECONDS: i64 = 3_600;

/// Meta key of the highest deleted event sequence.
pub(super) const EVENT_HORIZON: &str = "expired_through_sequence";
/// Meta key of the highest deleted change-stream row.
pub(super) const CHANGE_HORIZON: &str = "expired_through_change";

/// The next event sequence: above every stored event and every deleted one.
pub(super) const NEXT_SEQUENCE_SQL: &str = "SELECT MAX(
    COALESCE((SELECT MAX(sequence) FROM events), 0),
    COALESCE((SELECT CAST(value AS INTEGER) FROM meta WHERE key = 'expired_through_sequence'), 0)
  ) + 1";

/// Tables that keep what deletion must not lose: the leaf hash of each deleted event, so
/// checkpoints keep their size and root, and the highest deleted revision of each artifact
/// chain, so a revision number never names two records.
pub(super) const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS expired_leaves (
      sequence INTEGER PRIMARY KEY,
      leaf BLOB NOT NULL
    );
    CREATE TABLE IF NOT EXISTS artifact_high_water (
      actor TEXT NOT NULL,
      artifact_id TEXT NOT NULL,
      revision INTEGER NOT NULL,
      PRIMARY KEY (actor, artifact_id)
    );";

/// The pass interval and advertised `max_delay_seconds` for a retention period.
pub const fn pass_interval_seconds(retention_seconds: i64) -> i64 {
    if retention_seconds < 1 {
        1
    } else if retention_seconds > MAX_PASS_INTERVAL_SECONDS {
        MAX_PASS_INTERVAL_SECONDS
    } else {
        retention_seconds
    }
}

pub(super) fn horizon(conn: &Connection, key: &str) -> Result<i64, StoreError> {
    match meta(conn, key)? {
        Some(value) => value.parse().map_err(|_| StoreError::Storage),
        None => Ok(0),
    }
}

/// The horizon a new cursor records for its feed, or `None` before any expiry so a cursor
/// issued without expiry keeps matching earlier tokens.
pub(super) fn issue_horizon(
    conn: &Connection,
    feed: Option<&str>,
) -> Result<Option<i64>, StoreError> {
    let key = if feed.is_some() {
        CHANGE_HORIZON
    } else {
        EVENT_HORIZON
    };
    let value = horizon(conn, key)?;
    Ok((value > 0).then_some(value))
}

/// The current event horizon when history this cursor still needed was deleted after it was
/// issued. `position` is the cursor's event sequence, or its change row for the change feed.
/// A cursor that carries a saved prefix (`whole_prefix`) needs every earlier event as well.
pub(super) fn history_gap(
    conn: &Connection,
    feed: Option<&str>,
    position: i64,
    issued: Option<i64>,
    whole_prefix: bool,
) -> Result<Option<i64>, StoreError> {
    let key = if feed.is_some() {
        CHANGE_HORIZON
    } else {
        EVENT_HORIZON
    };
    let current = horizon(conn, key)?;
    let issued = issued.unwrap_or(0);
    if issued < current && (whole_prefix || position < current) {
        Ok(Some(horizon(conn, EVENT_HORIZON)?))
    } else {
        Ok(None)
    }
}

impl Store {
    /// Delete history past retention as of `now` (Unix seconds). Each batch is its own
    /// transaction, so other requests interleave with a long backlog. Returns the number of
    /// events deleted. Called only when the operator enabled `enforce_expiry`.
    pub fn expire(&self, now: i64) -> Result<usize, StoreError> {
        self.with_write(|conn| {
            conn.execute_batch("PRAGMA secure_delete = ON")
                .map_err(|_| StoreError::Storage)
        })?;
        let mut events = 0;
        let mut deleted_any = false;
        loop {
            let (batch_events, batch_retries) = self.with_write(|conn| batch(conn, now))?;
            events += batch_events;
            deleted_any |= batch_events + batch_retries > 0;
            if batch_events < EXPIRY_BATCH && batch_retries < EXPIRY_BATCH {
                break;
            }
        }
        if deleted_any {
            // Best effort: move the overwritten pages into the database file and empty the
            // log, so deleted content does not linger in it. A busy reader only delays this.
            let _ = self.with_write(|conn| {
                conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
                    .map_err(|_| StoreError::Storage)
            });
        }
        Ok(events)
    }
}

fn batch(conn: &mut Connection, now: i64) -> Result<(usize, usize), StoreError> {
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|_| StoreError::Storage)?;
    let outcome = batch_tx(conn, now);
    match outcome {
        Ok(counts) => {
            conn.execute_batch("COMMIT")
                .map_err(|_| StoreError::Storage)?;
            Ok(counts)
        }
        Err(error) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(error)
        }
    }
}

type ExpiringRow = (i64, String, String, String, Option<String>, Option<i64>);

fn batch_tx(conn: &Connection, now: i64) -> Result<(usize, usize), StoreError> {
    let retention = policy(conn)?.retention_seconds;
    // Expired means timestamp + retention <= now: the half-open retry window, applied to events.
    let cutoff = now.saturating_sub(retention);
    let rows: Vec<ExpiringRow> = {
        let mut statement = conn
            .prepare(
                "SELECT sequence, id, event_json, message_json, original_record_sha256,
                        unixepoch(json_extract(event_json, '$.timestamp'))
                 FROM events ORDER BY sequence ASC LIMIT ?1",
            )
            .map_err(|_| StoreError::Storage)?;
        statement
            .query_map(params![EXPIRY_BATCH as i64], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            })
            .map_err(|_| StoreError::Storage)?
            .collect::<Result<_, _>>()
            .map_err(|_| StoreError::Storage)?
    };
    let mut boundary = None;
    let mut count = 0;
    for (sequence, id, event_json, message_json, original, created) in &rows {
        // A timestamp that does not parse is never treated as expired.
        if !created.is_some_and(|created| created <= cutoff) {
            break;
        }
        let leaf = leaf_of(*sequence, id, event_json, message_json, original.clone())?;
        conn.execute(
            "INSERT OR REPLACE INTO expired_leaves (sequence, leaf) VALUES (?1, ?2)",
            params![sequence, leaf.to_vec()],
        )
        .map_err(|_| StoreError::Storage)?;
        boundary = Some(*sequence);
        count += 1;
    }
    if let Some(boundary) = boundary {
        conn.execute(
            "INSERT INTO artifact_high_water (actor, artifact_id, revision)
               SELECT actor, json_extract(message_json, '$.artifact_id'),
                      MAX(json_extract(message_json, '$.revision'))
               FROM events
               WHERE sequence <= ?1 AND json_extract(message_json, '$.type') = 'artifact_revision'
                 AND json_extract(message_json, '$.artifact_id') IS NOT NULL
               GROUP BY actor, json_extract(message_json, '$.artifact_id')
             ON CONFLICT(actor, artifact_id) DO UPDATE SET revision = MAX(revision, excluded.revision)",
            params![boundary],
        )
        .map_err(|_| StoreError::Storage)?;
        let change: Option<i64> = conn
            .query_row(
                "SELECT MAX(change_seq) FROM changes WHERE event_sequence <= ?1",
                params![boundary],
                |row| row.get(0),
            )
            .map_err(|_| StoreError::Storage)?;
        conn.execute(
            "DELETE FROM changes WHERE event_sequence <= ?1",
            params![boundary],
        )
        .map_err(|_| StoreError::Storage)?;
        conn.execute("DELETE FROM events WHERE sequence <= ?1", params![boundary])
            .map_err(|_| StoreError::Storage)?;
        super::prefix::clear_expired(conn, boundary)?;
        if boundary > horizon(conn, EVENT_HORIZON)? {
            put_meta(conn, EVENT_HORIZON, &boundary.to_string())?;
        }
        if let Some(change) = change
            && change > horizon(conn, CHANGE_HORIZON)?
        {
            put_meta(conn, CHANGE_HORIZON, &change.to_string())?;
        }
    }
    let retries = conn
        .execute(
            "DELETE FROM retries WHERE rowid IN (
               SELECT rowid FROM retries WHERE created_unix <= ?1 LIMIT ?2)",
            params![cutoff, EXPIRY_BATCH as i64],
        )
        .map_err(|_| StoreError::Storage)?;
    Ok((count, retries))
}
