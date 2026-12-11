//! Operator events: records the host appends for the operator's own configuration changes,
//! such as `charter.changed`, `oversight.changed`, `ending.noticed`, and `room_key.changed`. They have no actor,
//! so `visible_to` shows them to every reader whatever the world's history visibility.

use rusqlite::{Connection, params};
use serde_json::{Value, json};

use super::{StoreError, unix_to_rfc3339};

/// Append one operator event in the caller's write transaction and return its timestamp.
/// The checkpoint leaf input hashes the body bytes, since there is no participant request.
pub(super) fn append(
    conn: &Connection,
    world_id: &str,
    kind: &str,
    body: &Value,
) -> Result<String, StoreError> {
    let now: i64 = conn
        .query_row("SELECT unixepoch('now')", [], |row| row.get(0))
        .map_err(|_| StoreError::Storage)?;
    append_at(conn, world_id, kind, body, now)
}

/// `append` at a time the caller already read, so a check made against that time and the
/// event's timestamp agree.
pub(super) fn append_at(
    conn: &Connection,
    world_id: &str,
    kind: &str,
    body: &Value,
    now: i64,
) -> Result<String, StoreError> {
    let timestamp = unix_to_rfc3339(now).ok_or(StoreError::Storage)?;
    let sequence: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(sequence), 0) + 1 FROM events",
            [],
            |row| row.get(0),
        )
        .map_err(|_| StoreError::Storage)?;
    let id: String = conn
        .query_row("SELECT 'event:' || lower(hex(randomblob(16)))", [], |row| {
            row.get(0)
        })
        .map_err(|_| StoreError::Storage)?;
    let event = json!({
        "protocol_version": "0.1-draft",
        "type": "event",
        "id": id,
        "world": world_id,
        "sequence": sequence,
        "timestamp": timestamp,
        "kind": kind,
        "actor": null,
        "body": body
    });
    let leaf = crate::merkle::encode_hex(&crate::merkle::sha256_bytes(body.to_string().as_bytes()));
    // An empty actor column marks an operator event; `visible_to` shows it to every reader.
    conn.execute(
        "INSERT INTO events (sequence, id, actor, event_json, message_json, original_record_sha256) VALUES (?1, ?2, '', ?3, '{}', ?4)",
        params![sequence, id, event.to_string(), leaf],
    )
    .map_err(|_| StoreError::Storage)?;
    super::record_change(conn, sequence, "recorded", now)?;
    Ok(timestamp)
}

/// Run `body` inside `BEGIN IMMEDIATE`, committing on success and rolling back on failure.
pub(super) fn in_transaction<T>(
    conn: &Connection,
    body: impl FnOnce(&Connection) -> Result<T, StoreError>,
) -> Result<T, StoreError> {
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|_| StoreError::Storage)?;
    match body(conn) {
        Ok(value) => {
            conn.execute_batch("COMMIT")
                .map_err(|_| StoreError::Storage)?;
            Ok(value)
        }
        Err(error) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(error)
        }
    }
}
