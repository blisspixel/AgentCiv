//! Incremental caller-scoped prefix indexing and resumable SHA-256 state (`#587`).
//!
//! Tracks out-of-order inserts, in-place edits/withdrawals, and deletions on `events` via SQLite
//! triggers so prefix-validated `/events?prefix=validate` reads and conditional submissions run
//! at page cost without a 4,096-event or 16 MiB refusal cliff, while preserving exact bit-for-bit
//! SHA-256 parity with `prefix-view/0.1-experimental`.

use rusqlite::{Connection, params};
use serde_json::Value;
use sha2::digest::common::hazmat::{SerializableState, SerializedState};
use sha2::{Digest, Sha256};

use crate::Visibility;

use super::{ReadError, StoreError, visible_to};

const PREFIX_DOMAIN: &[u8] = b"agentciv-prefix/0.1\0";

/// Install the internal prefix mutation journal and triggers on `events`.
///
/// Additive and idempotent: pre-existing databases with legacy prefix cursors (`prefix_state IS NULL`)
/// fall back once to full validation and backfill `prefix_state` and `prefix_mut_id`.
pub(super) fn install(conn: &Connection) -> Result<(), StoreError> {
    if conn
        .table_exists(None, "prefix_mutations")
        .map_err(|_| StoreError::Storage)?
    {
        return Ok(());
    }
    conn.execute_batch(
        "BEGIN IMMEDIATE;
         CREATE TABLE prefix_mutations (
           mut_id INTEGER PRIMARY KEY AUTOINCREMENT,
           sequence INTEGER NOT NULL,
           actor TEXT NOT NULL,
           message_json TEXT NOT NULL
         );
         CREATE INDEX prefix_mutations_seq ON prefix_mutations(sequence);
         CREATE TABLE prefix_mutation_audience (
           audience TEXT NOT NULL,
           mut_id INTEGER NOT NULL,
           sequence INTEGER NOT NULL,
           PRIMARY KEY (audience, mut_id)
         ) WITHOUT ROWID;
         CREATE INDEX prefix_mutation_audience_seq ON prefix_mutation_audience(sequence);
         CREATE TRIGGER prefix_mut_audience_add AFTER INSERT ON prefix_mutations BEGIN
           INSERT OR IGNORE INTO prefix_mutation_audience(audience, mut_id, sequence)
           SELECT CASE WHEN NEW.actor = '' THEN '!' ELSE '*' END, NEW.mut_id, NEW.sequence
           UNION ALL
           SELECT 'p:' || NEW.actor, NEW.mut_id, NEW.sequence WHERE NEW.actor <> ''
           UNION ALL
           SELECT 'p:' || j.value, NEW.mut_id, NEW.sequence
           FROM json_each(NEW.message_json, '$.to') j
           WHERE NEW.actor <> ''
             AND json_valid(NEW.message_json)
             AND json_type(NEW.message_json, '$.to') = 'array'
             AND j.type = 'text'
             AND j.value <> NEW.actor;
         END;
         CREATE TRIGGER prefix_events_insert AFTER INSERT ON events
         WHEN EXISTS(SELECT 1 FROM events WHERE sequence > NEW.sequence)
         BEGIN
           INSERT INTO prefix_mutations(sequence, actor, message_json)
           VALUES (NEW.sequence, NEW.actor, NEW.message_json);
         END;
         CREATE TRIGGER prefix_events_update AFTER UPDATE OF sequence, actor, event_json, message_json ON events
         WHEN OLD.sequence <> NEW.sequence
           OR OLD.actor <> NEW.actor
           OR OLD.event_json <> NEW.event_json
           OR OLD.message_json <> NEW.message_json
         BEGIN
           INSERT INTO prefix_mutations(sequence, actor, message_json)
           VALUES (OLD.sequence, OLD.actor, OLD.message_json);
           INSERT INTO prefix_mutations(sequence, actor, message_json)
           SELECT NEW.sequence, NEW.actor, NEW.message_json
           WHERE NEW.sequence <> OLD.sequence
             OR NEW.actor <> OLD.actor
             OR NEW.message_json <> OLD.message_json;
         END;
         CREATE TRIGGER prefix_events_delete AFTER DELETE ON events BEGIN
           INSERT INTO prefix_mutations(sequence, actor, message_json)
           VALUES (OLD.sequence, OLD.actor, OLD.message_json);
         END;
         COMMIT;",
    )
    .map_err(|_| {
        let _ = conn.execute_batch("ROLLBACK");
        StoreError::Storage
    })
}

pub(super) fn init_hasher() -> Sha256 {
    let mut hasher = Sha256::new();
    hasher.update(PREFIX_DOMAIN);
    hasher
}

pub(super) fn update_event_value(hasher: &mut Sha256, event: &Value) {
    let raw = event.to_string();
    hasher.update((raw.len() as u64).to_be_bytes());
    hasher.update(raw.as_bytes());
}

pub(super) fn finalize_hex(hasher: &Sha256) -> String {
    let digest: [u8; 32] = hasher.clone().finalize().into();
    crate::merkle::encode_hex(&digest)
}

pub(super) fn serialize_state(hasher: &Sha256) -> Vec<u8> {
    hasher.serialize().to_vec()
}

pub(super) fn deserialize_state(bytes: &[u8]) -> Result<Sha256, ReadError> {
    let array = SerializedState::<Sha256>::try_from(bytes).map_err(|_| ReadError::Storage)?;
    Sha256::deserialize(&array).map_err(|_| ReadError::Storage)
}

pub(super) fn max_mut_id(conn: &Connection) -> Result<i64, ReadError> {
    conn.query_row(
        "SELECT COALESCE((SELECT mut_id FROM prefix_mutations ORDER BY mut_id DESC LIMIT 1), 0)",
        [],
        |row| row.get(0),
    )
    .map_err(|_| ReadError::Storage)
}

pub(super) fn has_visible_mutation(
    conn: &Connection,
    visibility: Visibility,
    principal: &str,
    since_mut_id: i64,
    boundary: i64,
) -> Result<bool, ReadError> {
    let head = max_mut_id(conn)?;
    if head <= since_mut_id {
        return Ok(false);
    }
    if visibility == Visibility::Members {
        return conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM prefix_mutations WHERE mut_id > ?1 AND sequence <= ?2)",
                params![since_mut_id, boundary],
                |row| row.get(0),
            )
            .map_err(|_| ReadError::Storage);
    }
    let sql = "SELECT m.actor, m.message_json
        FROM prefix_mutation_audience a
        JOIN prefix_mutations m ON m.mut_id = a.mut_id
        WHERE a.audience = 'p:' || ?1 AND a.mut_id > ?2 AND a.sequence <= ?3
        UNION ALL
        SELECT m.actor, m.message_json
        FROM prefix_mutation_audience a
        JOIN prefix_mutations m ON m.mut_id = a.mut_id
        WHERE a.audience = '!' AND a.mut_id > ?2 AND a.sequence <= ?3";
    let mut statement = conn.prepare(sql).map_err(|_| ReadError::Storage)?;
    let rows = statement
        .query_map(params![principal, since_mut_id, boundary], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|_| ReadError::Storage)?;
    for row in rows {
        let (actor, message_json) = row.map_err(|_| ReadError::Storage)?;
        if visible_to(visibility, principal, &actor, &message_json) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Full recompute across `events WHERE sequence <= boundary` using the audience index when
/// visibility is narrower than `members`. Used for legacy cursors missing `prefix_state` and tests.
pub(super) fn full_prefix_state(
    conn: &Connection,
    principal: &str,
    visibility: Visibility,
    boundary: i64,
) -> Result<(String, Sha256), ReadError> {
    let mut hasher = init_hasher();
    let sql = if visibility == Visibility::Members {
        "SELECT sequence, actor, event_json, message_json
         FROM events WHERE sequence <= ?1 AND ?2 IS NOT NULL ORDER BY sequence ASC"
    } else {
        "SELECT h.sequence, e.actor, e.event_json, e.message_json
         FROM history_lookup h INDEXED BY audience_sequence
         CROSS JOIN events e ON e.sequence = h.sequence
         WHERE h.audience = 'p:' || ?2 AND h.sequence <= ?1
         UNION ALL
         SELECT h.sequence, e.actor, e.event_json, e.message_json
         FROM history_lookup h INDEXED BY audience_sequence
         CROSS JOIN events e ON e.sequence = h.sequence
         WHERE h.audience = '!' AND h.sequence <= ?1
         ORDER BY 1 ASC"
    };
    let mut statement = conn.prepare(sql).map_err(|_| ReadError::Storage)?;
    let rows = statement
        .query_map(params![boundary, principal], |row| {
            Ok((
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })
        .map_err(|_| ReadError::Storage)?;
    for row in rows {
        let (actor, event_json, message_json) = row.map_err(|_| ReadError::Storage)?;
        if !visible_to(visibility, principal, &actor, &message_json) {
            continue;
        }
        let event: Value = serde_json::from_str(&event_json).map_err(|_| ReadError::Storage)?;
        update_event_value(&mut hasher, &event);
    }
    Ok((finalize_hex(&hasher), hasher))
}

pub(super) struct SavedCursorPrefix {
    pub token: String,
    pub last_sequence: i64,
    pub saved_digest: String,
    pub saved_state: Option<Vec<u8>>,
    pub saved_mut_id: Option<i64>,
}

/// Validate a cursor's saved prefix digest and return `(validated_digest, state_at_cursor, mut_id)`.
///
/// Uses the incremental mutation journal and serialized `Sha256` state when available, or falls
/// back once for pre-upgrade cursors (`prefix_state IS NULL`) and backfills them in place.
pub(super) fn validate_saved_prefix(
    conn: &Connection,
    principal: &str,
    visibility: Visibility,
    saved: &SavedCursorPrefix,
) -> Result<(String, Sha256, i64), ReadError> {
    let head_mut_id = max_mut_id(conn)?;
    if let (Some(state_blob), Some(mut_id)) = (&saved.saved_state, saved.saved_mut_id) {
        if has_visible_mutation(conn, visibility, principal, mut_id, saved.last_sequence)? {
            return Err(ReadError::PrefixChanged);
        }
        let hasher = deserialize_state(state_blob)?;
        let validated = finalize_hex(&hasher);
        if validated != saved.saved_digest {
            return Err(ReadError::PrefixChanged);
        }
        if mut_id < head_mut_id {
            conn.execute(
                "UPDATE cursors SET prefix_mut_id = ?1 WHERE token = ?2",
                params![head_mut_id, &saved.token],
            )
            .map_err(|_| ReadError::Storage)?;
        }
        return Ok((validated, hasher, head_mut_id));
    }
    let (computed, hasher) = full_prefix_state(conn, principal, visibility, saved.last_sequence)?;
    if computed != saved.saved_digest {
        return Err(ReadError::PrefixChanged);
    }
    let state_blob = serialize_state(&hasher);
    conn.execute(
        "UPDATE cursors SET prefix_state = ?1, prefix_mut_id = ?2
         WHERE token = ?3 AND prefix_state IS NULL",
        params![state_blob, head_mut_id, &saved.token],
    )
    .map_err(|_| ReadError::Storage)?;
    Ok((computed, hasher, head_mut_id))
}

pub(super) fn has_visible_events_after(
    conn: &Connection,
    visibility: Visibility,
    principal: &str,
    boundary: i64,
) -> Result<bool, ReadError> {
    if visibility == Visibility::Members {
        return conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM events WHERE sequence > ?1)",
                params![boundary],
                |row| row.get(0),
            )
            .map_err(|_| ReadError::Storage);
    }
    let sql = "SELECT e.actor, e.message_json
        FROM history_lookup h INDEXED BY audience_sequence
        CROSS JOIN events e ON e.sequence = h.sequence
        WHERE h.audience = 'p:' || ?2 AND h.sequence > ?1
        UNION ALL
        SELECT e.actor, e.message_json
        FROM history_lookup h INDEXED BY audience_sequence
        CROSS JOIN events e ON e.sequence = h.sequence
        WHERE h.audience = '!' AND h.sequence > ?1";
    let mut statement = conn.prepare(sql).map_err(|_| ReadError::Storage)?;
    let rows = statement
        .query_map(params![boundary, principal], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|_| ReadError::Storage)?;
    for row in rows {
        let (actor, message_json) = row.map_err(|_| ReadError::Storage)?;
        if visible_to(visibility, principal, &actor, &message_json) {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn clear_expired(conn: &Connection, boundary: i64) -> Result<(), StoreError> {
    conn.execute(
        "DELETE FROM prefix_mutation_audience WHERE sequence <= ?1",
        params![boundary],
    )
    .map_err(|_| StoreError::Storage)?;
    conn.execute(
        "DELETE FROM prefix_mutations WHERE sequence <= ?1",
        params![boundary],
    )
    .map_err(|_| StoreError::Storage)?;
    Ok(())
}

/// Test helper confirming whether a cursor row has cached `prefix_state`.
#[cfg(test)]
pub(super) fn cursor_has_state(conn: &Connection, token: &str) -> Result<bool, ReadError> {
    use rusqlite::OptionalExtension;
    conn.query_row(
        "SELECT prefix_state IS NOT NULL FROM cursors WHERE token = ?1",
        params![token],
        |row| row.get(0),
    )
    .optional()
    .map_err(|_| ReadError::Storage)
    .map(|found| found.unwrap_or(false))
}
