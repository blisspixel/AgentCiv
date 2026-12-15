//! Content-addressed operator documents and their operator events: `world.charter` with
//! `charter.changed`, `world.oversight` with `oversight.changed`, and `world.autonomy_case` with
//! `autonomy_case.changed`.
//!
//! The host stores each document version by SHA-256 and never deletes it, so every version an
//! event names stays fetchable for at least as long as that event. A change is appended in the
//! same transaction that records the new bytes. The event has no actor and is visible to every
//! principal with a read grant, whatever the world's history visibility. The two documents share
//! this code and differ only in their table, metadata keys, event kind, and whether a media type
//! is reported: an oversight notice is always `application/json`.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use super::{Store, StoreError, meta, put_meta};

pub const MAX_CHARTER_BYTES: usize = 65_536;
/// The largest oversight notice a host serves. A notice is meant to be read whole.
pub const MAX_OVERSIGHT_BYTES: usize = 4_096;
/// The largest scope-specific autonomy case a host serves.
pub const MAX_AUTONOMY_CASE_BYTES: usize = 8_192;
/// The only media type of an oversight notice or autonomy case.
pub const OVERSIGHT_MEDIA_TYPE: &str = "application/json";

/// Current document bytes and their media type.
pub struct CharterBytes {
    pub sha256: String,
    pub media_type: String,
    pub bytes: Vec<u8>,
}

pub(super) const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS charters (
    sha256 TEXT PRIMARY KEY,
    media_type TEXT NOT NULL,
    bytes BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS oversight_notices (
    sha256 TEXT PRIMARY KEY,
    media_type TEXT NOT NULL,
    bytes BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS autonomy_cases (
    sha256 TEXT PRIMARY KEY,
    media_type TEXT NOT NULL,
    bytes BLOB NOT NULL
);";

/// One kind of content-addressed operator document.
struct Document {
    /// Prefix of its metadata keys and the member name of its event body.
    name: &'static str,
    table: &'static str,
    event_kind: &'static str,
    /// Whether the descriptor and event report a `media_type`.
    reports_media_type: bool,
}

const CHARTER: Document = Document {
    name: "charter",
    table: "charters",
    event_kind: "charter.changed",
    reports_media_type: true,
};

const OVERSIGHT: Document = Document {
    name: "oversight",
    table: "oversight_notices",
    event_kind: "oversight.changed",
    reports_media_type: false,
};

const AUTONOMY_CASE: Document = Document {
    name: "autonomy_case",
    table: "autonomy_cases",
    event_kind: "autonomy_case.changed",
    reports_media_type: false,
};

impl Document {
    fn key(&self, field: &str) -> String {
        format!("{}_{field}", self.name)
    }
}

impl Store {
    /// Record the operator's current charter. `None` means no charter is configured. Nothing is
    /// written when the digest and media type match the last recorded charter, or when no
    /// charter was ever configured and none is now.
    pub fn sync_charter(
        &self,
        world_id: &str,
        charter: Option<(&[u8], &str)>,
    ) -> Result<bool, StoreError> {
        self.sync_document(&CHARTER, world_id, charter)
    }

    /// The descriptor's `charter` object, or `None` when no charter was ever configured.
    pub fn charter_descriptor(&self) -> Result<Option<Value>, StoreError> {
        self.document_descriptor(&CHARTER)
    }

    /// Bytes for one digest, or for the current charter when `sha256` is `None`.
    pub fn charter_bytes(&self, sha256: Option<&str>) -> Result<Option<CharterBytes>, StoreError> {
        self.document_bytes(&CHARTER, sha256)
    }

    /// Record the operator's current oversight notice, already validated. `None` means no notice
    /// is configured. Nothing is written when the digest matches the last recorded notice, or
    /// when no notice was ever configured and none is now.
    pub fn sync_oversight(
        &self,
        world_id: &str,
        notice: Option<&[u8]>,
    ) -> Result<bool, StoreError> {
        self.sync_document(
            &OVERSIGHT,
            world_id,
            notice.map(|bytes| (bytes, OVERSIGHT_MEDIA_TYPE)),
        )
    }

    /// The descriptor's `oversight` object, or `None` when no notice was ever configured.
    pub fn oversight_descriptor(&self) -> Result<Option<Value>, StoreError> {
        self.document_descriptor(&OVERSIGHT)
    }

    /// Bytes for one digest, or for the current notice when `sha256` is `None`.
    pub fn oversight_bytes(
        &self,
        sha256: Option<&str>,
    ) -> Result<Option<CharterBytes>, StoreError> {
        self.document_bytes(&OVERSIGHT, sha256)
    }

    /// Record the operator's current autonomy case, already validated. `None` means no autonomy
    /// case is configured. Nothing is written when the digest matches the last recorded case, or
    /// when no case was ever configured and none is now.
    pub fn sync_autonomy_case(
        &self,
        world_id: &str,
        case: Option<&[u8]>,
    ) -> Result<bool, StoreError> {
        self.sync_document(
            &AUTONOMY_CASE,
            world_id,
            case.map(|bytes| (bytes, OVERSIGHT_MEDIA_TYPE)),
        )
    }

    /// The descriptor's `autonomy_case` object, or `None` when no case was ever configured.
    pub fn autonomy_case_descriptor(&self) -> Result<Option<Value>, StoreError> {
        self.document_descriptor(&AUTONOMY_CASE)
    }

    /// Bytes for one digest, or for the current autonomy case when `sha256` is `None`.
    pub fn autonomy_case_bytes(
        &self,
        sha256: Option<&str>,
    ) -> Result<Option<CharterBytes>, StoreError> {
        self.document_bytes(&AUTONOMY_CASE, sha256)
    }

    fn sync_document(
        &self,
        document: &Document,
        world_id: &str,
        current: Option<(&[u8], &str)>,
    ) -> Result<bool, StoreError> {
        self.with_write(|conn| {
            super::operator::in_transaction(conn, |conn| sync_tx(conn, document, world_id, current))
        })
    }

    fn document_descriptor(&self, document: &Document) -> Result<Option<Value>, StoreError> {
        self.with_write(|conn| {
            let Some(version) = meta(conn, &document.key("version"))? else {
                return Ok(None);
            };
            let text = |field: &str| -> Result<Value, StoreError> {
                Ok(meta(conn, &document.key(field))?
                    .filter(|value| !value.is_empty())
                    .map_or(Value::Null, Value::from))
            };
            let mut described = json!({
                "sha256": text("sha256")?,
                "version": version.parse::<i64>().map_err(|_| StoreError::Storage)?,
                "previous_sha256": text("previous_sha256")?,
                "changed_at": text("changed_at")?
            });
            if document.reports_media_type {
                described["media_type"] = text("media_type")?;
            }
            Ok(Some(described))
        })
    }

    fn document_bytes(
        &self,
        document: &Document,
        sha256: Option<&str>,
    ) -> Result<Option<CharterBytes>, StoreError> {
        self.with_write(|conn| {
            let wanted = match sha256 {
                Some(digest) => digest.to_owned(),
                None => match meta(conn, &document.key("sha256"))? {
                    Some(current) if !current.is_empty() => current,
                    _ => return Ok(None),
                },
            };
            conn.query_row(
                &format!(
                    "SELECT sha256, media_type, bytes FROM {} WHERE sha256 = ?1",
                    document.table
                ),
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
    document: &Document,
    world_id: &str,
    current: Option<(&[u8], &str)>,
) -> Result<bool, StoreError> {
    let stored_sha = meta(conn, &document.key("sha256"))?;
    let stored_media = meta(conn, &document.key("media_type"))?.unwrap_or_default();
    let next = current.map(|(bytes, media_type)| {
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
    let version = meta(conn, &document.key("version"))?
        .map(|value| value.parse::<i64>().map_err(|_| StoreError::Storage))
        .transpose()?
        .unwrap_or(0)
        .checked_add(1)
        .ok_or(StoreError::Storage)?;
    let previous = stored_sha.filter(|sha| !sha.is_empty());
    if let Some((digest, bytes, media_type)) = &next {
        conn.execute(
            &format!(
                "INSERT OR IGNORE INTO {} (sha256, media_type, bytes) VALUES (?1, ?2, ?3)",
                document.table
            ),
            params![digest, media_type, bytes],
        )
        .map_err(|_| StoreError::Storage)?;
    }
    let mut record = json!({
        "sha256": next.as_ref().map(|(digest, _, _)| digest.clone()),
        "previous_sha256": previous,
        "version": version
    });
    if document.reports_media_type {
        record["media_type"] = json!(next.as_ref().map(|(_, _, media)| (*media).to_owned()));
    }
    record["byte_length"] = json!(next.as_ref().map(|(_, bytes, _)| bytes.len()));
    let mut body = json!({});
    body[document.name] = record.clone();
    let timestamp = super::operator::append(conn, world_id, document.event_kind, &body)?;
    let digest = next
        .as_ref()
        .map(|(digest, _, _)| digest.clone())
        .unwrap_or_default();
    let media = next
        .as_ref()
        .map(|(_, _, media)| (*media).to_owned())
        .unwrap_or_default();
    put_meta(conn, &document.key("sha256"), &digest)?;
    put_meta(conn, &document.key("media_type"), &media)?;
    put_meta(conn, &document.key("version"), &version.to_string())?;
    put_meta(
        conn,
        &document.key("previous_sha256"),
        record["previous_sha256"].as_str().unwrap_or(""),
    )?;
    put_meta(conn, &document.key("changed_at"), &timestamp)?;
    Ok(true)
}
