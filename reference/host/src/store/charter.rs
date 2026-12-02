//! `world.charter`: content-addressed charter bytes and the `charter.changed` operator event.
//!
//! The host stores each charter version by SHA-256 and never deletes it, so every version an
//! event names stays fetchable for at least as long as that event. A change is appended in the
//! same transaction that records the new bytes. The event has no actor and is visible to every
//! principal with a read grant, whatever the world's history visibility.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use super::{Store, StoreError, meta, put_meta, unix_to_rfc3339};

pub const MAX_CHARTER_BYTES: usize = 65_536;

/// Current charter bytes and the media type the operator configured.
pub struct CharterBytes {
    pub sha256: String,
    pub media_type: String,
    pub bytes: Vec<u8>,
}

pub(super) const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS charters (
    sha256 TEXT PRIMARY KEY,
    media_type TEXT NOT NULL,
    bytes BLOB NOT NULL
);";

impl Store {
    /// Record the operator's current charter. `None` means no charter is configured. Nothing is
    /// written when the digest and media type match the last recorded charter, or when no
    /// charter was ever configured and none is now.
    pub fn sync_charter(
        &self,
        world_id: &str,
        charter: Option<(&[u8], &str)>,
    ) -> Result<bool, StoreError> {
        self.with_write(|conn| {
            conn.execute_batch("BEGIN IMMEDIATE")
                .map_err(|_| StoreError::Storage)?;
            let outcome = sync_tx(conn, world_id, charter);
            match outcome {
                Ok(changed) => {
                    conn.execute_batch("COMMIT")
                        .map_err(|_| StoreError::Storage)?;
                    Ok(changed)
                }
                Err(error) => {
                    let _ = conn.execute_batch("ROLLBACK");
                    Err(error)
                }
            }
        })
    }

    /// The descriptor's `charter` object, or `None` when no charter was ever configured.
    pub fn charter_descriptor(&self) -> Result<Option<Value>, StoreError> {
        self.with_write(|conn| {
            let Some(version) = meta(conn, "charter_version")? else {
                return Ok(None);
            };
            let text = |key: &str| -> Result<Value, StoreError> {
                Ok(meta(conn, key)?
                    .filter(|value| !value.is_empty())
                    .map_or(Value::Null, Value::from))
            };
            Ok(Some(json!({
                "sha256": text("charter_sha256")?,
                "media_type": text("charter_media_type")?,
                "version": version.parse::<i64>().map_err(|_| StoreError::Storage)?,
                "previous_sha256": text("charter_previous_sha256")?,
                "changed_at": text("charter_changed_at")?
            })))
        })
    }

    /// Bytes for one digest, or for the current charter when `sha256` is `None`.
    pub fn charter_bytes(&self, sha256: Option<&str>) -> Result<Option<CharterBytes>, StoreError> {
        self.with_write(|conn| {
            let wanted = match sha256 {
                Some(digest) => digest.to_owned(),
                None => match meta(conn, "charter_sha256")? {
                    Some(current) if !current.is_empty() => current,
                    _ => return Ok(None),
                },
            };
            conn.query_row(
                "SELECT sha256, media_type, bytes FROM charters WHERE sha256 = ?1",
                params![wanted],
                |row| {
                    Ok(CharterBytes {
                        sha256: row.get(0)?,
                        media_type: row.get(1)?,
                        bytes: row.get(2)?,
                    })
                },
            )
            .optional()
            .map_err(|_| StoreError::Storage)
        })
    }
}

fn sync_tx(
    conn: &Connection,
    world_id: &str,
    charter: Option<(&[u8], &str)>,
) -> Result<bool, StoreError> {
    let stored_sha = meta(conn, "charter_sha256")?;
    let stored_media = meta(conn, "charter_media_type")?.unwrap_or_default();
    let next = charter.map(|(bytes, media_type)| {
        (
            crate::merkle::encode_hex(&crate::merkle::sha256_bytes(bytes)),
            bytes,
            media_type,
        )
    });
    match (&stored_sha, &next) {
        (None, None) => return Ok(false),
        (Some(sha), None) if sha.is_empty() => return Ok(false),
        (Some(sha), Some((digest, _, media))) if sha == digest && stored_media == *media => {
            return Ok(false);
        }
        _ => {}
    }
    let version = meta(conn, "charter_version")?
        .map(|value| value.parse::<i64>().map_err(|_| StoreError::Storage))
        .transpose()?
        .unwrap_or(0)
        .checked_add(1)
        .ok_or(StoreError::Storage)?;
    let previous = stored_sha.filter(|sha| !sha.is_empty());
    if let Some((digest, bytes, media_type)) = &next {
        conn.execute(
            "INSERT OR IGNORE INTO charters (sha256, media_type, bytes) VALUES (?1, ?2, ?3)",
            params![digest, media_type, bytes],
        )
        .map_err(|_| StoreError::Storage)?;
    }
    let now: i64 = conn
        .query_row("SELECT unixepoch('now')", [], |row| row.get(0))
        .map_err(|_| StoreError::Storage)?;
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
    let body = json!({"charter": {
        "sha256": next.as_ref().map(|(digest, _, _)| digest.clone()),
        "previous_sha256": previous,
        "version": version,
        "media_type": next.as_ref().map(|(_, _, media)| (*media).to_owned()),
        "byte_length": next.as_ref().map(|(_, bytes, _)| bytes.len())
    }});
    let event = json!({
        "protocol_version": "0.1-draft",
        "type": "event",
        "id": id,
        "world": world_id,
        "sequence": sequence,
        "timestamp": timestamp,
        "kind": "charter.changed",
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
    let digest = next
        .as_ref()
        .map(|(digest, _, _)| digest.clone())
        .unwrap_or_default();
    let media = next
        .as_ref()
        .map(|(_, _, media)| (*media).to_owned())
        .unwrap_or_default();
    put_meta(conn, "charter_sha256", &digest)?;
    put_meta(conn, "charter_media_type", &media)?;
    put_meta(conn, "charter_version", &version.to_string())?;
    put_meta(
        conn,
        "charter_previous_sha256",
        body["charter"]["previous_sha256"].as_str().unwrap_or(""),
    )?;
    put_meta(conn, "charter_changed_at", &timestamp)?;
    Ok(true)
}
