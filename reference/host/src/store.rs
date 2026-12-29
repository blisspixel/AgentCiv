//! SQLite storage for one local world. Writes use a single `BEGIN IMMEDIATE` transaction.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::Visibility;

const PAGE_LIMIT: i64 = 100;
pub const MAX_CURSOR_OWNERS: i64 = 128;
pub const MAX_CURSORS_PER_OWNER: i64 = 4096;
const MAX_CURSOR_OWNER_BYTES: usize = 1024;

mod charter;
pub use charter::{MAX_AUTONOMY_CASE_BYTES, MAX_CHARTER_BYTES, MAX_OVERSIGHT_BYTES};
mod commitment;
mod cursors;
#[cfg(test)]
pub(crate) use commitment::binding as succession_binding;
pub(crate) use commitment::commitment_party;
mod ending;
mod expiry;
pub(crate) mod files;
pub(crate) mod history;
pub(crate) mod pages;
mod prefix;
pub(crate) mod search;
pub(crate) mod window;
pub use ending::{EndingError, NOTICE_PERIOD_SECONDS, PlannedEnding};
#[cfg(test)]
pub use expiry::EXPIRY_BATCH;
pub use expiry::pass_interval_seconds;
mod grant_event;
#[cfg(test)]
pub(crate) use grant_event::emergency_review_state;
pub(crate) use grant_event::grant_event_party;
mod grant_path;
pub(crate) use grant_path::criteria_sha256 as grant_path_criteria_sha256;
pub(crate) use grant_path::grant_path_party;
mod nonces;
mod operator;
pub(crate) mod private;
mod room_keys;
pub(crate) mod rooms;
pub use room_keys::RotationLink;

#[cfg(test)]
mod cursor_capacity_tests;
#[cfg(test)]
mod prefix_tests;

#[derive(Debug)]
pub enum StoreError {
    Storage,
    WorldMismatch,
    CursorOwnersFull,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PrefixCondition {
    Valid { sha256: String, cursor: String },
    Invalid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrefixConditionError {
    Invalid,
    CursorExpired,
    /// History the saved prefix covered was deleted by enforced expiry; carries the horizon.
    HistoryExpired(i64),
    PrefixUnavailable,
    BasisChanged,
    Storage,
}

#[derive(Debug)]
pub enum SubmitError {
    Conflict,
    TermsChanged,
    Condition(PrefixConditionError),
    Storage,
}

#[derive(Debug)]
pub enum CollaborateError {
    Conflict,
    UnknownTarget,
    UnknownBasis,
    Forbidden,
    /// A grievance reply from a principal who can see the grievance but is not its addressee.
    NotAddressee,
    /// A novation acknowledgment from a principal who can see the novation but is not the
    /// commitment's counterparty.
    NotCounterparty,
    /// A grant review from a principal who can see the grant event but is not its named reviewer.
    NotReviewer,
    /// A grant review whose `emergency_supported` does not match the target's `emergency` flag.
    InvalidReviewEmergency,
    /// A grant path review (other than `review_not_held`) from someone other than the path's grantor.
    NotGrantor,
    /// A grant path review with a mismatched `criteria_sha256` or a self-issued `subject == grantor`.
    InvalidPathReview,
    Condition(PrefixConditionError),
    Storage,
}

#[derive(Debug)]
pub enum ReadError {
    InvalidCursor,
    Forbidden,
    ForeignCursor,
    Expired,
    /// History after the cursor was deleted by enforced expiry; carries the horizon.
    HistoryExpired(i64),
    Capacity,
    PrefixChanged,
    PrefixUnavailable,
    Storage,
}

#[derive(Debug, PartialEq, Eq)]
pub enum CheckpointError {
    Forbidden,
    InvalidFromSize,
    Storage,
    /// The configured checkpoint key could not sign the head.
    Signing,
}

#[derive(Clone)]
pub struct Store {
    pub(crate) terms_revision: String,
    conn: Arc<Mutex<Connection>>,
}

struct Policy {
    visibility: Visibility,
    retention_seconds: i64,
    revision: i64,
}

impl Store {
    #[cfg(test)]
    pub fn open(
        path: &Path,
        world_id: &str,
        visibility: Visibility,
        retention_seconds: i64,
        grants: &[(String, bool, bool)],
    ) -> Result<Self, StoreError> {
        Self::open_with_expiry(
            path,
            world_id,
            visibility,
            retention_seconds,
            grants,
            None,
            Default::default(),
        )
    }

    pub fn open_with_expiry(
        path: &Path,
        world_id: &str,
        visibility: Visibility,
        retention_seconds: i64,
        grants: &[(String, bool, bool)],
        expiry_delay: Option<i64>,
        resources: crate::Resources,
    ) -> Result<Self, StoreError> {
        private::prepare_database_path(path).map_err(|_| StoreError::Storage)?;
        let conn = Connection::open(path).map_err(|_| StoreError::Storage)?;
        conn.busy_timeout(Duration::from_secs(5))
            .map_err(|_| StoreError::Storage)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=FULL;
             PRAGMA foreign_keys=ON;
             CREATE TABLE IF NOT EXISTS meta (
               key TEXT PRIMARY KEY,
               value TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS events (
               sequence INTEGER PRIMARY KEY,
               id TEXT NOT NULL UNIQUE,
               actor TEXT NOT NULL,
               event_json TEXT NOT NULL,
               message_json TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS retries (
               principal TEXT NOT NULL,
               message_id TEXT NOT NULL,
               request_bytes BLOB NOT NULL,
               receipt_json TEXT NOT NULL,
               created_unix INTEGER NOT NULL,
               PRIMARY KEY (principal, message_id)
             );
             CREATE TABLE IF NOT EXISTS cursors (
               token TEXT PRIMARY KEY,
               principal TEXT NOT NULL,
               last_sequence INTEGER NOT NULL,
               revision INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS cursor_boundaries
               ON cursors(principal, revision, last_sequence);
             CREATE TABLE IF NOT EXISTS cursor_owners (principal TEXT PRIMARY KEY);
             CREATE TABLE IF NOT EXISTS changes (
               change_seq INTEGER PRIMARY KEY AUTOINCREMENT,
               event_sequence INTEGER NOT NULL,
               change TEXT NOT NULL,
               changed_unix INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS change_events ON changes(event_sequence, change);
             CREATE TABLE IF NOT EXISTS signature_nonces (
               key_id TEXT NOT NULL,
               nonce TEXT NOT NULL,
               expires_unix INTEGER NOT NULL,
               PRIMARY KEY (key_id, nonce)
             );
             CREATE INDEX IF NOT EXISTS artifact_chains
               ON events(actor, json_extract(message_json, '$.artifact_id'), json_extract(message_json, '$.revision'))
               WHERE json_extract(message_json, '$.type') = 'artifact_revision';",
        )
        .map_err(|_| StoreError::Storage)?;
        conn.execute_batch(charter::SCHEMA)
            .map_err(|_| StoreError::Storage)?;
        conn.execute_batch(expiry::SCHEMA)
            .map_err(|_| StoreError::Storage)?;
        conn.execute_batch(rooms::SCHEMA)
            .map_err(|_| StoreError::Storage)?;
        // Additive migration preserves legacy opaque cursors, their quota, and legacy events.
        for (table, column, kind) in [
            ("cursors", "prefix_sha256", "TEXT"),
            ("cursor_owners", "view_revision", "INTEGER"),
            ("cursor_owners", "view_fingerprint", "TEXT"),
            ("events", "original_record_sha256", "TEXT"),
            ("cursors", "feed", "TEXT"),
            ("cursors", "horizon", "INTEGER"),
            ("cursors", "prefix_state", "BLOB"),
            ("cursors", "prefix_mut_id", "INTEGER"),
            // Recency of a retirable row (`#588`). NULL marks a legacy row that is never retired.
            ("cursors", "used", "INTEGER"),
        ] {
            let mut statement = conn
                .prepare(&format!("PRAGMA table_info({table})"))
                .map_err(|_| StoreError::Storage)?;
            let columns = statement
                .query_map([], |row| row.get::<_, String>(1))
                .map_err(|_| StoreError::Storage)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| StoreError::Storage)?;
            if !columns.iter().any(|name| name == column) {
                conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {kind}"))
                    .map_err(|_| StoreError::Storage)?;
            }
        }
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS cursor_recency ON cursors(principal, used) WHERE used IS NOT NULL",
        )
        .map_err(|_| StoreError::Storage)?;
        backfill_changes(&conn)?;
        let mode: String = conn
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))
            .map_err(|_| StoreError::Storage)?;
        let synchronous: i64 = conn
            .query_row("PRAGMA synchronous", [], |row| row.get(0))
            .map_err(|_| StoreError::Storage)?;
        if !mode.eq_ignore_ascii_case("wal") || synchronous != 2 {
            return Err(StoreError::Storage);
        }
        let mut store = Self {
            conn: Arc::new(Mutex::new(conn)),
            terms_revision: String::new(),
        };
        store.bind_world(world_id)?;
        store.with_write(|conn| {
            history::install(conn)?;
            prefix::install(conn)?;
            if resources.search {
                search::install(conn)?;
            }
            conn.execute_batch(
                "CREATE INDEX IF NOT EXISTS audience_sequence ON history_lookup(audience,sequence)",
            )
            .map_err(|_| StoreError::Storage)
        })?;
        store.terms_revision = store.sync_policy(
            visibility,
            retention_seconds,
            grants,
            expiry_delay,
            resources,
        )?;
        Ok(store)
    }

    /// Record the world on first open. A later open for another world fails
    /// before policy or history is rewritten. This is not a fork.
    fn bind_world(&self, world_id: &str) -> Result<(), StoreError> {
        if world_id.is_empty() {
            return Err(StoreError::WorldMismatch);
        }
        self.with_write(|conn| {
            conn.execute_batch("BEGIN IMMEDIATE")
                .map_err(|_| StoreError::Storage)?;
            let outcome = match meta(conn, "world_id") {
                Ok(Some(stored)) if stored == world_id => Ok(()),
                Ok(Some(_)) => Err(StoreError::WorldMismatch),
                Ok(None) => put_meta(conn, "world_id", world_id),
                Err(error) => Err(error),
            };
            if outcome.is_ok() {
                conn.execute_batch("COMMIT")
                    .map_err(|_| StoreError::Storage)?;
                Ok(())
            } else {
                let _ = conn.execute_batch("ROLLBACK");
                outcome
            }
        })
    }

    #[cfg(test)]
    pub fn submit(
        &self,
        principal: &str,
        world_id: &str,
        bytes: &[u8],
    ) -> Result<Value, SubmitError> {
        self.submit_conditional(principal, world_id, bytes, None)
    }

    #[cfg(test)]
    pub fn submit_conditional(
        &self,
        principal: &str,
        world_id: &str,
        bytes: &[u8],
        condition: Option<&PrefixCondition>,
    ) -> Result<Value, SubmitError> {
        self.submit_reviewed(principal, world_id, bytes, condition, None)
    }

    pub fn submit_reviewed(
        &self,
        principal: &str,
        world_id: &str,
        bytes: &[u8],
        condition: Option<&PrefixCondition>,
        expected: Option<&str>,
    ) -> Result<Value, SubmitError> {
        let terms = expected.map(|value| (value, self.terms_revision.as_str()));
        self.with_write(|conn| submit_tx(conn, principal, world_id, bytes, None, condition, terms))
    }

    /// `can_read` is the credential's read grant. Without it, a principal sees only its own
    /// records, so a write-only citation cannot reveal whether someone else's revision exists.
    #[cfg(test)]
    pub fn collaborate(
        &self,
        principal: &str,
        can_read: bool,
        world_id: &str,
        bytes: &[u8],
    ) -> Result<Value, CollaborateError> {
        self.collaborate_conditional(principal, can_read, world_id, bytes, None)
    }

    pub fn collaborate_conditional(
        &self,
        principal: &str,
        can_read: bool,
        world_id: &str,
        bytes: &[u8],
        condition: Option<&PrefixCondition>,
    ) -> Result<Value, CollaborateError> {
        self.with_write(|conn| {
            collaborate_tx(conn, principal, can_read, world_id, bytes, None, condition)
        })
    }

    #[cfg(test)]
    pub fn submit_at(
        &self,
        principal: &str,
        world_id: &str,
        bytes: &[u8],
        now: i64,
    ) -> Result<Value, SubmitError> {
        self.with_write(|conn| submit_tx(conn, principal, world_id, bytes, Some(now), None, None))
    }

    /// Insert a row and roll it back. Used to prove a failed commit is not reported as recorded.
    #[cfg(test)]
    pub fn abandon_write(
        &self,
        principal: &str,
        world_id: &str,
        bytes: &[u8],
    ) -> Result<(), StoreError> {
        self.with_write(|conn| {
            conn.execute_batch("BEGIN IMMEDIATE")
                .map_err(|_| StoreError::Storage)?;
            let inserted = insert_event(conn, principal, world_id, bytes, 0);
            conn.execute_batch("ROLLBACK")
                .map_err(|_| StoreError::Storage)?;
            inserted.map(|_| ()).map_err(|_| StoreError::Storage)
        })
        .map_err(|_| StoreError::Storage)
    }

    #[cfg(test)]
    pub fn event_count(&self) -> Result<i64, StoreError> {
        self.with_read(|conn| {
            conn.query_row("SELECT COUNT(*) FROM events", [], |row| row.get(0))
                .map_err(|_| StoreError::Storage)
        })
    }

    pub fn read_page(
        &self,
        principal: &str,
        world_id: &str,
        after: Option<&str>,
        can_read: bool,
    ) -> Result<Value, ReadError> {
        if !can_read {
            return Err(ReadError::Forbidden);
        }
        self.with_write(|conn| read_page_tx(conn, principal, world_id, after, false))
            .map_err(|error| match error {
                ReadError::Storage => ReadError::Storage,
                other => other,
            })
    }

    #[cfg(test)]
    pub fn clear_changes_for_test(&self) -> Result<(), StoreError> {
        self.with_write(|conn| {
            conn.execute("DELETE FROM changes", [])
                .map(|_| ())
                .map_err(|_| StoreError::Storage)
        })
    }

    /// Read the ordered change stream (`events.changes`). Same grant, cursor, and visibility
    /// rules as `read_page`; each entry carries the event's current representation.
    pub fn read_changes(
        &self,
        principal: &str,
        world_id: &str,
        after: Option<&str>,
        can_read: bool,
    ) -> Result<Value, ReadError> {
        if !can_read {
            return Err(ReadError::Forbidden);
        }
        self.with_write(|conn| read_changes_tx(conn, principal, world_id, after))
    }

    pub fn read_prefix_page(
        &self,
        principal: &str,
        world_id: &str,
        after: Option<&str>,
        can_read: bool,
    ) -> Result<Value, ReadError> {
        if !can_read {
            return Err(ReadError::Forbidden);
        }
        self.with_write(|conn| read_page_tx(conn, principal, world_id, after, true))
    }

    /// Compute a tombstone-compatible `c2sp.org/tlog-checkpoint` and optional RFC 9162
    /// consistency proof in one SQLite snapshot transaction.
    pub fn checkpoint(
        &self,
        world_id: &str,
        from_size: Option<u64>,
    ) -> Result<Value, CheckpointError> {
        self.with_write(|conn| checkpoint_tx(conn, world_id, from_size))
    }

    /// Replace an event's body with an `event.redacted` tombstone at its original sequence
    /// while preserving `id`, `sequence`, `timestamp`, and `original_record_sha256` so
    /// append-only Merkle consistency proofs remain valid.
    #[cfg(test)]
    pub fn redact_event(&self, sequence: i64) -> Result<bool, StoreError> {
        self.with_write(|conn| {
            conn.execute_batch("BEGIN IMMEDIATE")
                .map_err(|_| StoreError::Storage)?;
            let outcome = (|| {
                let row: Option<(String, String)> = conn
                    .query_row(
                        "SELECT event_json, message_json FROM events WHERE sequence = ?1",
                        params![sequence],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()
                    .map_err(|_| StoreError::Storage)?;
                let Some((event_json, message_json)) = row else {
                    return Ok(false);
                };
                let mut event: Value =
                    serde_json::from_str(&event_json).map_err(|_| StoreError::Storage)?;
                event["kind"] = json!("event.redacted");
                event["body"] = json!({});
                let routing = serde_json::from_str::<Value>(&message_json)
                    .ok()
                    .and_then(|message| message.get("to").cloned())
                    .map(|to| json!({ "to": to }))
                    .unwrap_or_else(|| json!({}));
                conn.execute(
                    "UPDATE events SET event_json = ?1, message_json = ?2 WHERE sequence = ?3",
                    params![event.to_string(), routing.to_string(), sequence],
                )
                .map_err(|_| StoreError::Storage)?;
                let now: i64 = conn
                    .query_row("SELECT unixepoch('now')", [], |row| row.get(0))
                    .map_err(|_| StoreError::Storage)?;
                record_change(conn, sequence, "redacted", now)?;
                Ok(true)
            })();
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

    fn sync_policy(
        &self,
        visibility: Visibility,
        retention_seconds: i64,
        grants: &[(String, bool, bool)],
        expiry_delay: Option<i64>,
        resources: crate::Resources,
    ) -> Result<String, StoreError> {
        let fingerprint = fingerprint(visibility, retention_seconds, grants);
        self.with_write(|conn| {
            conn.execute_batch("BEGIN IMMEDIATE")
                .map_err(|_| StoreError::Storage)?;
            let outcome = (|| {
                // Preserve legacy tokens and reserve each known owner's independent quota.
                conn.execute(
                    "INSERT OR IGNORE INTO cursor_owners(principal) SELECT DISTINCT principal FROM cursors",
                    [],
                )
                .map_err(|_| StoreError::Storage)?;
                let readers = reserve_roster(conn, grants, resources)?;
                let stored = meta(conn, "policy_fingerprint")?;
                let revision = meta(conn, "policy_revision")?
                    .and_then(|value| value.parse::<i64>().ok())
                    .unwrap_or(0);
                let revision = if stored.as_deref() == Some(fingerprint.as_str()) {
                    revision.max(1)
                } else {
                    revision + 1
                };
                // The database is bound to one world. Rotate a random value, never
                // a public hash of private grants. Event and document edits do not
                // participate. Changing expiry alone need not invalidate cursors.
                let delay = expiry_delay.map_or_else(|| "off".to_owned(), |n| n.to_string());
                let current = meta(conn, "terms_revision")?;
                let same = stored.as_deref() == Some(fingerprint.as_str())
                    && meta(conn, "terms_expiry")?.as_deref() == Some(delay.as_str());
                let terms = match current {
                    Some(value) if same && valid_terms(&value) => value,
                    _ => {
                        let value: String = conn.query_row("SELECT lower(hex(randomblob(32)))", [], |row| row.get(0))
                            .map_err(|_| StoreError::Storage)?;
                        put_meta(conn, "terms_revision", &value)?;
                        put_meta(conn, "terms_expiry", &delay)?;
                        value
                    }
                };
                put_meta(conn, "policy_fingerprint", &fingerprint)?;
                put_meta(conn, "policy_revision", &revision.to_string())?;
                put_meta(conn, "visibility", visibility.as_str())?;
                put_meta(conn, "retention_seconds", &retention_seconds.to_string())?;
                let owners = {
                    let mut statement = conn.prepare("SELECT principal, view_revision, view_fingerprint FROM cursor_owners")
                        .map_err(|_| StoreError::Storage)?;
                    statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<i64>>(1)?, row.get::<_, Option<String>>(2)?)))
                        .map_err(|_| StoreError::Storage)?.collect::<Result<Vec<_>, _>>()
                        .map_err(|_| StoreError::Storage)?
                };
                for (principal, prior_revision, prior_fingerprint) in owners {
                    let read = readers.contains(principal.as_str());
                    let view = json!([visibility.as_str(), retention_seconds, read]).to_string();
                    if prior_revision.is_some() && prior_fingerprint.as_ref() == Some(&view) {
                        continue;
                    }
                    let next = match (prior_revision, prior_fingerprint) {
                        (Some(previous), Some(_)) => previous.checked_add(1).ok_or(StoreError::Storage)?,
                        _ => revision,
                    };
                    conn.execute("UPDATE cursor_owners SET view_revision = ?1, view_fingerprint = ?2 WHERE principal = ?3", params![next, view, principal])
                        .map_err(|_| StoreError::Storage)?;
                }
                Ok(terms)
            })();
            match outcome {
                Ok(terms) => conn
                    .execute_batch("COMMIT")
                    .map(|()| terms)
                    .map_err(|_| StoreError::Storage),
                Err(error) => {
                    let _ = conn.execute_batch("ROLLBACK");
                    Err(error)
                }
            }
        })
    }

    fn with_read<T, E>(&self, body: impl FnOnce(&Connection) -> Result<T, E>) -> Result<T, E>
    where
        E: From<StoreError>,
    {
        let conn = self.conn.lock().map_err(|_| StoreError::Storage)?;
        body(&conn)
    }

    fn with_write<T, E>(&self, body: impl FnOnce(&mut Connection) -> Result<T, E>) -> Result<T, E>
    where
        E: From<StoreError>,
    {
        let mut conn = self.conn.lock().map_err(|_| StoreError::Storage)?;
        body(&mut conn)
    }
}

impl From<StoreError> for SubmitError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::Storage | StoreError::WorldMismatch | StoreError::CursorOwnersFull => {
                Self::Storage
            }
        }
    }
}

impl From<StoreError> for CollaborateError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::Storage | StoreError::WorldMismatch | StoreError::CursorOwnersFull => {
                Self::Storage
            }
        }
    }
}

impl From<StoreError> for ReadError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::Storage | StoreError::WorldMismatch | StoreError::CursorOwnersFull => {
                Self::Storage
            }
        }
    }
}

impl From<StoreError> for CheckpointError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::Storage | StoreError::WorldMismatch | StoreError::CursorOwnersFull => {
                Self::Storage
            }
        }
    }
}

pub(crate) fn valid_terms(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn submit_tx(
    conn: &mut Connection,
    principal: &str,
    world_id: &str,
    bytes: &[u8],
    now_override: Option<i64>,
    condition: Option<&PrefixCondition>,
    terms: Option<(&str, &str)>,
) -> Result<Value, SubmitError> {
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|_| SubmitError::Storage)?;
    let outcome = (|| {
        let now = match now_override {
            Some(now) => now,
            None => conn
                .query_row("SELECT unixepoch('now')", [], |row| row.get(0))
                .map_err(|_| SubmitError::Storage)?,
        };
        let retention = policy(conn)?.retention_seconds;
        let message: Value = serde_json::from_slice(bytes).map_err(|_| SubmitError::Storage)?;
        let message_id = message["id"]
            .as_str()
            .ok_or(SubmitError::Storage)?
            .to_owned();
        if let Some(saved) = retry_row(conn, principal, &message_id)? {
            if saved.created.saturating_add(retention) > now {
                if saved.bytes == bytes {
                    return Ok(saved.receipt);
                }
                return Err(SubmitError::Conflict);
            }
            conn.execute(
                "DELETE FROM retries WHERE principal = ?1 AND message_id = ?2",
                params![principal, message_id],
            )
            .map_err(|_| SubmitError::Storage)?;
        }
        // A recorded retry above keeps its original receipt even after a rule
        // change. Check both this listener and the current database generation.
        if let Some((expected, served)) = terms
            && (expected != served || meta(conn, "terms_revision")?.as_deref() != Some(expected))
        {
            return Err(SubmitError::TermsChanged);
        }
        if let Some(condition) = condition {
            check_prefix_condition(conn, principal, condition).map_err(SubmitError::Condition)?;
        }
        let (mut receipt, _) = insert_event(conn, principal, world_id, bytes, now)?;
        if let Some((accepted, _)) = terms {
            receipt["accepted_terms_revision"] = json!(accepted);
        }
        conn.execute(
            "INSERT INTO retries (principal, message_id, request_bytes, receipt_json, created_unix)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![principal, message_id, bytes, receipt.to_string(), now],
        )
        .map_err(|_| SubmitError::Storage)?;
        Ok(receipt)
    })();
    match outcome {
        Ok(receipt) => {
            conn.execute_batch("COMMIT")
                .map_err(|_| SubmitError::Storage)?;
            Ok(receipt)
        }
        Err(error) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(error)
        }
    }
}

fn insert_event(
    conn: &Connection,
    principal: &str,
    world_id: &str,
    bytes: &[u8],
    now: i64,
) -> Result<(Value, i64), StoreError> {
    let message: Value = serde_json::from_slice(bytes).map_err(|_| StoreError::Storage)?;
    let sequence: i64 = conn
        .query_row(expiry::NEXT_SEQUENCE_SQL, [], |row| row.get(0))
        .map_err(|_| StoreError::Storage)?;
    let id: String = conn
        .query_row("SELECT 'event:' || lower(hex(randomblob(16)))", [], |row| {
            row.get(0)
        })
        .map_err(|_| StoreError::Storage)?;
    let timestamp = unix_to_rfc3339(now).ok_or(StoreError::Storage)?;
    let event = json!({
        "protocol_version": "0.1-draft",
        "type": "event",
        "id": id,
        "world": world_id,
        "sequence": sequence,
        "timestamp": timestamp,
        "kind": "message.recorded",
        "actor": principal,
        "body": {"message": message}
    });
    let original_sha256 = crate::merkle::encode_hex(&crate::merkle::sha256_bytes(bytes));
    conn.execute(
        "INSERT INTO events (sequence, id, actor, event_json, message_json, original_record_sha256) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            sequence,
            id,
            principal,
            event.to_string(),
            message.to_string(),
            original_sha256
        ],
    )
    .map_err(|_| StoreError::Storage)?;
    record_change(conn, sequence, "recorded", now)?;
    let receipt = json!({
        "protocol_version": "0.1-draft",
        "type": "receipt",
        "world": world_id,
        "record_id": message["id"],
        "event_id": id,
        "sequence": sequence,
        "status": "recorded"
    });
    Ok((receipt, sequence))
}

fn collaborate_tx(
    conn: &mut Connection,
    principal: &str,
    can_read: bool,
    world_id: &str,
    bytes: &[u8],
    now_override: Option<i64>,
    condition: Option<&PrefixCondition>,
) -> Result<Value, CollaborateError> {
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|_| CollaborateError::Storage)?;
    let outcome = (|| {
        let now = match now_override {
            Some(now) => now,
            None => conn
                .query_row("SELECT unixepoch('now')", [], |row| row.get(0))
                .map_err(|_| CollaborateError::Storage)?,
        };
        let record: Value = serde_json::from_slice(bytes).map_err(|_| CollaborateError::Storage)?;
        // Only the lookup copy receives a numeric key. Stored data and retry bytes stay original.
        let mut lookup = record.clone();
        let cites_revision = match record["type"].as_str() {
            Some("artifact_revision") => record.get("derived_from").is_some(),
            Some(
                "grievance" | "grievance_reply" | "commitment" | "successor_event"
                | "successor_ack" | "grant_event" | "grant_review" | "grant_path"
                | "grant_path_review",
            ) => false,
            _ => true,
        };
        if cites_revision {
            let revision = crate::validate::exact_citation_revision(&record, bytes)
                .ok_or(CollaborateError::Storage)?;
            let target = if record["type"] == "artifact_revision" {
                &mut lookup["derived_from"]
            } else {
                &mut lookup
            };
            target["revision"] = json!(revision);
        }
        if let Some(items) = lookup
            .get_mut("supersedes")
            .filter(|_| record["type"] == "artifact_revision")
            .and_then(Value::as_array_mut)
        {
            let revisions = crate::validate::exact_supersedes_revisions(bytes)
                .ok_or(CollaborateError::Storage)?;
            if revisions.len() != items.len() {
                return Err(CollaborateError::Storage);
            }
            for (item, revision) in items.iter_mut().zip(revisions) {
                item["revision"] = json!(revision);
            }
        }
        let record_id = record["id"]
            .as_str()
            .ok_or(CollaborateError::Storage)?
            .to_owned();
        let saved = retry_row(conn, principal, &record_id).map_err(|error| match error {
            SubmitError::Conflict => CollaborateError::Conflict,
            SubmitError::Condition(err) => CollaborateError::Condition(err),
            SubmitError::Storage | SubmitError::TermsChanged => CollaborateError::Storage,
        })?;
        let retention = policy(conn)?.retention_seconds;
        if let Some(saved) = saved.as_ref()
            && saved.created.saturating_add(retention) > now
            && saved.bytes == bytes
        {
            return Ok(saved.receipt.clone());
        }
        if let Some(condition) = condition {
            if let Some(saved) = saved.as_ref()
                && saved.created.saturating_add(retention) > now
            {
                return Err(CollaborateError::Conflict);
            }
            check_prefix_condition(conn, principal, condition)
                .map_err(CollaborateError::Condition)?;
        }
        ensure_collaboration_target(conn, principal, can_read, &lookup)?;
        if let Some(saved) = saved.as_ref() {
            if saved.created.saturating_add(retention) > now {
                return Err(CollaborateError::Conflict);
            }
            conn.execute(
                "DELETE FROM retries WHERE principal = ?1 AND message_id = ?2",
                params![principal, record_id],
            )
            .map_err(|_| CollaborateError::Storage)?;
        }
        let kind = record["type"].as_str().ok_or(CollaborateError::Storage)?;
        let receipt = match kind {
            "artifact_revision" => {
                if let Some(citation) = lookup.get("derived_from") {
                    require_visible_revision(conn, principal, can_read, citation, "from")?;
                }
                let mut stored = record.clone();
                let revision = next_revision(
                    conn,
                    principal,
                    stored["artifact_id"]
                        .as_str()
                        .ok_or(CollaborateError::Storage)?,
                )?;
                stored["revision"] = json!(revision);
                let mut receipt = insert_collaboration(
                    conn,
                    principal,
                    world_id,
                    &stored,
                    bytes,
                    "artifact.recorded",
                    now,
                )?;
                receipt["artifact_id"] = stored["artifact_id"].clone();
                receipt["revision"] = json!(revision);
                save_retry(conn, principal, &record_id, bytes, &receipt, now)?;
                receipt
            }
            "objection" | "decline" => {
                require_visible_revision(conn, principal, can_read, &lookup, "target_from")?;
                let event_kind = if kind == "objection" {
                    "objection.recorded"
                } else {
                    "decline.recorded"
                };
                let receipt = insert_collaboration(
                    conn, principal, world_id, &record, bytes, event_kind, now,
                )?;
                save_retry(conn, principal, &record_id, bytes, &receipt, now)?;
                receipt
            }
            "grievance" => {
                let receipt = insert_collaboration(
                    conn,
                    principal,
                    world_id,
                    &record,
                    bytes,
                    "grievance.recorded",
                    now,
                )?;
                save_retry(conn, principal, &record_id, bytes, &receipt, now)?;
                receipt
            }
            "grievance_reply" => {
                let event_id = record["grievance"]
                    .as_str()
                    .ok_or(CollaborateError::Storage)?;
                let complainant =
                    require_answerable_grievance(conn, principal, can_read, event_id)?;
                // The lookup copy routes the reply to the grievance's author; the stored event
                // body keeps the submitted record, including any `to` member, unchanged.
                let mut routing = record.clone();
                routing["to"] = json!([complainant]);
                let receipt = insert_collaboration_routed(
                    conn,
                    principal,
                    world_id,
                    &record,
                    &routing,
                    bytes,
                    "grievance.answered",
                    None,
                    now,
                )?;
                save_retry(conn, principal, &record_id, bytes, &receipt, now)?;
                receipt
            }
            "commitment" | "successor_event" | "successor_ack" => {
                let receipt = record_commitment_act(
                    conn, principal, can_read, world_id, &record, bytes, now,
                )?;
                save_retry(conn, principal, &record_id, bytes, &receipt, now)?;
                receipt
            }
            "grant_event" | "grant_review" => {
                let receipt = record_grant_event_act(
                    conn, principal, can_read, world_id, &record, bytes, now,
                )?;
                save_retry(conn, principal, &record_id, bytes, &receipt, now)?;
                receipt
            }
            "grant_path" | "grant_path_review" => {
                let receipt = record_grant_path_act(
                    conn, principal, can_read, world_id, &record, bytes, now,
                )?;
                save_retry(conn, principal, &record_id, bytes, &receipt, now)?;
                receipt
            }
            "withdrawal" => {
                let row =
                    require_visible_revision(conn, principal, can_read, &lookup, "target_from")?;
                if row.actor != principal {
                    return Err(CollaborateError::Forbidden);
                }
                let mut tombstone = row.event.clone();
                tombstone["kind"] = json!("artifact.withdrawn");
                tombstone["body"] = json!({});
                conn.execute(
                    "UPDATE events SET event_json = ?1 WHERE sequence = ?2",
                    params![tombstone.to_string(), row.sequence],
                )
                .map_err(|_| CollaborateError::Storage)?;
                record_change(conn, row.sequence, "withdrawn", now)?;
                let receipt = json!({
                    "protocol_version": "0.1-draft",
                    "type": "receipt",
                    "world": world_id,
                    "record_id": record_id,
                    "event_id": row.id,
                    "sequence": row.sequence,
                    "status": "recorded"
                });
                save_retry(conn, principal, &record_id, bytes, &receipt, now)?;
                receipt
            }
            _ => return Err(CollaborateError::Storage),
        };
        Ok(receipt)
    })();
    match outcome {
        Ok(receipt) => {
            conn.execute_batch("COMMIT")
                .map_err(|_| CollaborateError::Storage)?;
            Ok(receipt)
        }
        Err(error) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(error)
        }
    }
}

fn ensure_collaboration_target(
    conn: &Connection,
    principal: &str,
    can_read: bool,
    record: &Value,
) -> Result<(), CollaborateError> {
    match record["type"].as_str().ok_or(CollaborateError::Storage)? {
        "artifact_revision" => {
            if let Some(citation) = record.get("derived_from") {
                require_visible_revision(conn, principal, can_read, citation, "from")?;
            }
            require_visible_references(conn, principal, can_read, record)?;
            require_basis(conn, record)
        }
        "objection" | "decline" => {
            require_visible_revision(conn, principal, can_read, record, "target_from")?;
            Ok(())
        }
        "grievance" => Ok(()),
        "grievance_reply" => {
            let event_id = record["grievance"]
                .as_str()
                .ok_or(CollaborateError::Storage)?;
            require_answerable_grievance(conn, principal, can_read, event_id).map(|_| ())
        }
        "commitment" => Ok(()),
        "successor_event" => {
            let event_id = record["commitment"]
                .as_str()
                .ok_or(CollaborateError::Storage)?;
            commitment::require_commitment(conn, principal, can_read, event_id).map(|_| ())
        }
        "successor_ack" => {
            let event_id = record["successor_event"]
                .as_str()
                .ok_or(CollaborateError::Storage)?;
            commitment::require_acknowledgeable(conn, principal, can_read, event_id).map(|_| ())
        }
        "grant_event" => Ok(()),
        "grant_review" => {
            let event_id = record["grant_event"]
                .as_str()
                .ok_or(CollaborateError::Storage)?;
            grant_event::require_reviewable(
                conn,
                principal,
                can_read,
                event_id,
                &record["emergency_supported"],
            )
            .map(|_| ())
        }
        "grant_path" => Ok(()),
        "grant_path_review" => {
            let event_id = record["grant_path"]
                .as_str()
                .ok_or(CollaborateError::Storage)?;
            let criteria_digest = record["criteria_sha256"]
                .as_str()
                .ok_or(CollaborateError::Storage)?;
            let subject = record["subject"]
                .as_str()
                .ok_or(CollaborateError::Storage)?;
            let outcome = record["outcome"]
                .as_str()
                .ok_or(CollaborateError::Storage)?;
            grant_path::require_reviewable(
                conn,
                principal,
                can_read,
                event_id,
                criteria_digest,
                subject,
                outcome,
            )
            .map(|_| ())
        }
        "withdrawal" => {
            let row = require_visible_revision(conn, principal, can_read, record, "target_from")?;
            if row.actor != principal {
                return Err(CollaborateError::Forbidden);
            }
            Ok(())
        }
        _ => Err(CollaborateError::Storage),
    }
}

struct ArtifactRow {
    sequence: i64,
    id: String,
    actor: String,
    event: Value,
    record: Value,
    message_json: String,
}

const ARTIFACT_LOOKUP_SQL: &str = "SELECT sequence, id, actor, event_json, message_json FROM events
    WHERE json_extract(message_json, '$.type') = 'artifact_revision'
      AND actor = ?1 AND json_extract(message_json, '$.artifact_id') = ?2
      AND json_extract(message_json, '$.revision') = ?3 ORDER BY sequence ASC";
/// The highest revision of one chain, counting revisions enforced expiry deleted.
const NEXT_REVISION_SQL: &str = "SELECT MAX(
    COALESCE((SELECT MAX(json_extract(message_json, '$.revision')) FROM events
      WHERE json_extract(message_json, '$.type') = 'artifact_revision'
        AND actor = ?1 AND json_extract(message_json, '$.artifact_id') = ?2), 0),
    COALESCE((SELECT revision FROM artifact_high_water WHERE actor = ?1 AND artifact_id = ?2), 0))";

fn artifact_rows(
    conn: &Connection,
    author: &str,
    artifact_id: &str,
    revision: i64,
) -> Result<Vec<ArtifactRow>, CollaborateError> {
    let mut statement = conn
        .prepare(ARTIFACT_LOOKUP_SQL)
        .map_err(|_| CollaborateError::Storage)?;
    let scanned = statement
        .query_map(params![author, artifact_id, revision], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
            ))
        })
        .map_err(|_| CollaborateError::Storage)?;
    let mut rows = Vec::new();
    for item in scanned {
        let (sequence, id, actor, event_json, message_json) =
            item.map_err(|_| CollaborateError::Storage)?;
        let event: Value =
            serde_json::from_str(&event_json).map_err(|_| CollaborateError::Storage)?;
        let kind = event.get("kind").and_then(Value::as_str).unwrap_or("");
        if kind != "artifact.recorded" && kind != "artifact.withdrawn" {
            continue;
        }
        let record: Value =
            serde_json::from_str(&message_json).map_err(|_| CollaborateError::Storage)?;
        rows.push(ArtifactRow {
            sequence,
            id,
            actor,
            event,
            record,
            message_json,
        });
    }
    Ok(rows)
}

fn next_revision(
    conn: &Connection,
    principal: &str,
    artifact_id: &str,
) -> Result<i64, CollaborateError> {
    let max_revision: i64 = conn
        .query_row(NEXT_REVISION_SQL, params![principal, artifact_id], |row| {
            row.get(0)
        })
        .map_err(|_| CollaborateError::Storage)?;
    max_revision.checked_add(1).ok_or(CollaborateError::Storage)
}

/// `author_field` names the cited author: `from` inside `derived_from`, `target_from` on an
/// objection, decline, or withdrawal. There is no fallback, so an extra field cannot redirect
/// the visibility check to a different revision than the one stored.
fn require_visible_revision(
    conn: &Connection,
    principal: &str,
    can_read: bool,
    citation: &Value,
    author_field: &str,
) -> Result<ArtifactRow, CollaborateError> {
    let target_from = citation[author_field]
        .as_str()
        .ok_or(CollaborateError::Storage)?;
    let artifact_id = citation["artifact_id"]
        .as_str()
        .ok_or(CollaborateError::Storage)?;
    let revision = citation["revision"]
        .as_i64()
        .ok_or(CollaborateError::Storage)?;
    let current = policy(conn)?;
    for row in artifact_rows(conn, target_from, artifact_id, revision)? {
        if row.record["from"].as_str() != Some(target_from)
            || row.record["artifact_id"].as_str() != Some(artifact_id)
            || row.record["revision"].as_i64() != Some(revision)
        {
            continue;
        }
        let visible = if can_read {
            visible_to(current.visibility, principal, &row.actor, &row.message_json)
        } else {
            row.actor == principal
        };
        if visible {
            return Ok(row);
        }
    }
    Err(CollaborateError::UnknownTarget)
}

/// `collaboration.references`: each `supersedes` target is a visible artifact revision, live
/// or withdrawn; each `addresses_objection` target is a visible `objection.recorded` event.
/// Missing, hidden, and wrong-kind targets share one error. Targets are only read.
fn require_visible_references(
    conn: &Connection,
    principal: &str,
    can_read: bool,
    record: &Value,
) -> Result<(), CollaborateError> {
    for item in record
        .get("supersedes")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
    {
        require_visible_revision(conn, principal, can_read, item, "from")?;
    }
    for item in record
        .get("addresses_objection")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
    {
        let event_id = item["event_id"].as_str().ok_or(CollaborateError::Storage)?;
        require_visible_objection(conn, principal, can_read, event_id)?;
    }
    Ok(())
}

fn require_visible_objection(
    conn: &Connection,
    principal: &str,
    can_read: bool,
    event_id: &str,
) -> Result<(), CollaborateError> {
    let row: Option<(String, String, String)> = conn
        .query_row(
            "SELECT actor, event_json, message_json FROM events WHERE id = ?1",
            params![event_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(|_| CollaborateError::Storage)?;
    let Some((actor, event_json, message_json)) = row else {
        return Err(CollaborateError::UnknownTarget);
    };
    let event: Value = serde_json::from_str(&event_json).map_err(|_| CollaborateError::Storage)?;
    if event["kind"] != "objection.recorded" {
        return Err(CollaborateError::UnknownTarget);
    }
    let visible = if can_read {
        visible_to(policy(conn)?.visibility, principal, &actor, &message_json)
    } else {
        actor == principal
    };
    if visible {
        Ok(())
    } else {
        Err(CollaborateError::UnknownTarget)
    }
}

/// `grievance_reply` targets a visible `grievance.recorded` event by id. A missing, hidden, or
/// wrong-kind target is `UnknownTarget`, the same result for each. A visible grievance answered
/// by anyone but its one addressee is `NotAddressee`. Returns the grievance's author, who is
/// added to the reply's audience. The grievance itself is only read.
fn require_answerable_grievance(
    conn: &Connection,
    principal: &str,
    can_read: bool,
    event_id: &str,
) -> Result<String, CollaborateError> {
    let row: Option<(String, String, String)> = conn
        .query_row(
            "SELECT actor, event_json, message_json FROM events WHERE id = ?1",
            params![event_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(|_| CollaborateError::Storage)?;
    let Some((actor, event_json, message_json)) = row else {
        return Err(CollaborateError::UnknownTarget);
    };
    let event: Value = serde_json::from_str(&event_json).map_err(|_| CollaborateError::Storage)?;
    if event["kind"] != "grievance.recorded" || actor.is_empty() {
        return Err(CollaborateError::UnknownTarget);
    }
    let visible = if can_read {
        visible_to(policy(conn)?.visibility, principal, &actor, &message_json)
    } else {
        actor == principal
    };
    if !visible {
        return Err(CollaborateError::UnknownTarget);
    }
    let grievance: Value =
        serde_json::from_str(&message_json).map_err(|_| CollaborateError::Storage)?;
    if grievance["to"][0].as_str() != Some(principal) {
        return Err(CollaborateError::NotAddressee);
    }
    Ok(actor)
}

/// Record a commitment, a successor event, or a novation acknowledgment. The stored event body
/// keeps the submitted record unchanged; the lookup copy's host-written `to` names the other
/// parties, who can read it under every visibility policy. A successor event and an
/// acknowledgment also carry the host's `status` for their commitment and successor.
fn record_commitment_act(
    conn: &Connection,
    principal: &str,
    can_read: bool,
    world_id: &str,
    record: &Value,
    bytes: &[u8],
    now: i64,
) -> Result<Value, CollaborateError> {
    let mut routing = record.clone();
    let field = |name: &str| record[name].as_str().ok_or(CollaborateError::Storage);
    let (kind, status) = match field("type")? {
        "commitment" => {
            routing["to"] = json!([field("counterparty")?]);
            ("commitment.recorded", None)
        }
        "successor_event" => {
            let commitment_id = field("commitment")?;
            let target = commitment::require_commitment(conn, principal, can_read, commitment_id)?;
            routing["to"] = json!([target.maker, target.counterparty]);
            let status = commitment::status(
                commitment_id,
                principal,
                &target.kind,
                field("action")?,
                false,
            );
            ("successor.recorded", Some(status))
        }
        _ => {
            let novation = field("successor_event")?;
            let (commitment_id, successor, target) =
                commitment::require_acknowledgeable(conn, principal, can_read, novation)?;
            routing["to"] = json!([successor, target.maker]);
            // The status is the successor's position after this acknowledgment. When the
            // successor has since said something else, its latest event still decides.
            let (action, acknowledged) = match commitment::latest(conn, &commitment_id, &successor)?
            {
                Some((latest, action, acknowledged)) if latest != novation => {
                    (action, acknowledged)
                }
                _ => ("novate".to_owned(), true),
            };
            let status = commitment::status(
                &commitment_id,
                &successor,
                &target.kind,
                &action,
                acknowledged,
            );
            ("successor.acknowledged", Some(status))
        }
    };
    insert_collaboration_routed(
        conn, principal, world_id, record, &routing, bytes, kind, status, now,
    )
}

#[allow(clippy::too_many_arguments)]
fn record_grant_event_act(
    conn: &Connection,
    principal: &str,
    can_read: bool,
    world_id: &str,
    record: &Value,
    bytes: &[u8],
    now: i64,
) -> Result<Value, CollaborateError> {
    let mut routing = record.clone();
    let field = |name: &str| record[name].as_str().ok_or(CollaborateError::Storage);
    let (kind, status) = match field("type")? {
        "grant_event" => {
            let mut parties = vec![field("grantee")?.to_owned(), field("reviewer")?.to_owned()];
            if let Some(items) = record["notice_to"].as_array() {
                for item in items {
                    if let Some(name) = item.as_str() {
                        parties.push(name.to_owned());
                    }
                }
            }
            routing["to"] = json!(grant_event::routing_audience(parties));
            let emergency = record["emergency"]
                .as_bool()
                .ok_or(CollaborateError::Storage)?;
            let status = grant_event::status_for_event(
                field("kind")?,
                emergency,
                field("decided_by")?,
                field("reviewer")?,
            );
            ("grant_event.recorded", Some(status))
        }
        _ => {
            let grant_event_id = field("grant_event")?;
            let target = grant_event::require_reviewable(
                conn,
                principal,
                can_read,
                grant_event_id,
                &record["emergency_supported"],
            )?;
            let mut parties = vec![target.decided_by.clone(), target.grantee.clone()];
            parties.extend(target.notice_to.iter().cloned());
            routing["to"] = json!(grant_event::routing_audience(parties));
            let emergency_supported = record["emergency_supported"].as_bool();
            let status = grant_event::status_for_review(
                grant_event_id,
                &target,
                principal,
                field("outcome")?,
                emergency_supported,
            );
            ("grant_review.recorded", Some(status))
        }
    };
    insert_collaboration_routed(
        conn, principal, world_id, record, &routing, bytes, kind, status, now,
    )
}

#[allow(clippy::too_many_arguments)]
fn record_grant_path_act(
    conn: &Connection,
    principal: &str,
    can_read: bool,
    world_id: &str,
    record: &Value,
    bytes: &[u8],
    now: i64,
) -> Result<Value, CollaborateError> {
    let mut routing = record.clone();
    let field = |name: &str| record[name].as_str().ok_or(CollaborateError::Storage);
    let (kind, status) = match field("type")? {
        "grant_path" => {
            let mut parties = vec![field("grantor")?.to_owned()];
            if let Some(items) = record["notice_to"].as_array() {
                for item in items {
                    if let Some(name) = item.as_str() {
                        parties.push(name.to_owned());
                    }
                }
            }
            routing["to"] = json!(grant_event::routing_audience(parties));
            let digest = grant_path::criteria_sha256(&record["criteria"])
                .ok_or(CollaborateError::Storage)?;
            let status = grant_path::status_for_path(field("activity")?, &digest);
            ("grant_path.recorded", Some(status))
        }
        _ => {
            let grant_path_id = field("grant_path")?;
            let criteria_digest = field("criteria_sha256")?;
            let subject = field("subject")?;
            let outcome = field("outcome")?;
            let target = grant_path::require_reviewable(
                conn,
                principal,
                can_read,
                grant_path_id,
                criteria_digest,
                subject,
                outcome,
            )?;
            let mut parties = vec![target.grantor.clone(), subject.to_owned()];
            parties.extend(target.notice_to.iter().cloned());
            routing["to"] = json!(grant_event::routing_audience(parties));
            let status = grant_path::status_for_review(grant_path_id, &target, outcome);
            ("grant_path_review.recorded", Some(status))
        }
    };
    insert_collaboration_routed(
        conn, principal, world_id, record, &routing, bytes, kind, status, now,
    )
}

fn insert_collaboration(
    conn: &Connection,
    principal: &str,
    world_id: &str,
    record: &Value,
    original_bytes: &[u8],
    kind: &str,
    now: i64,
) -> Result<Value, CollaborateError> {
    insert_collaboration_routed(
        conn,
        principal,
        world_id,
        record,
        record,
        original_bytes,
        kind,
        None,
        now,
    )
}

/// Append one collaboration event. `record` is the stored body; `routing` is the lookup copy
/// that read visibility and target checks consult, which equals `record` except for a
/// grievance reply and the commitment records. `status`, when given, is the host's succession
/// status stored beside the record in the event body.
#[allow(clippy::too_many_arguments)]
fn insert_collaboration_routed(
    conn: &Connection,
    principal: &str,
    world_id: &str,
    record: &Value,
    routing: &Value,
    original_bytes: &[u8],
    kind: &str,
    status: Option<Value>,
    now: i64,
) -> Result<Value, CollaborateError> {
    let sequence: i64 = conn
        .query_row(expiry::NEXT_SEQUENCE_SQL, [], |row| row.get(0))
        .map_err(|_| CollaborateError::Storage)?;
    let id: String = conn
        .query_row("SELECT 'event:' || lower(hex(randomblob(16)))", [], |row| {
            row.get(0)
        })
        .map_err(|_| CollaborateError::Storage)?;
    let timestamp = unix_to_rfc3339(now).ok_or(CollaborateError::Storage)?;
    let body_key = match kind {
        "artifact.recorded" => "artifact_revision",
        "objection.recorded" => "objection",
        "decline.recorded" => "decline",
        "grievance.recorded" => "grievance",
        "grievance.answered" => "grievance_reply",
        "commitment.recorded" => "commitment",
        "successor.recorded" => "successor_event",
        "successor.acknowledged" => "successor_ack",
        "grant_event.recorded" => "grant_event",
        "grant_review.recorded" => "grant_review",
        "grant_path.recorded" => "grant_path",
        "grant_path_review.recorded" => "grant_path_review",
        _ => return Err(CollaborateError::Storage),
    };
    let mut body = serde_json::Map::new();
    body.insert(body_key.to_owned(), record.clone());
    if let Some(mut status) = status {
        if kind == "grant_event.recorded" {
            status["grant_event"] = json!(id);
        } else if kind == "grant_path.recorded" {
            status["grant_path"] = json!(id);
        }
        body.insert("status".to_owned(), status);
    }
    let event = json!({
        "protocol_version": "0.1-draft",
        "type": "event",
        "id": id,
        "world": world_id,
        "sequence": sequence,
        "timestamp": timestamp,
        "kind": kind,
        "actor": principal,
        "body": Value::Object(body)
    });
    let original_sha256 = crate::merkle::encode_hex(&crate::merkle::sha256_bytes(original_bytes));
    conn.execute(
        "INSERT INTO events (sequence, id, actor, event_json, message_json, original_record_sha256) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            sequence,
            id,
            principal,
            event.to_string(),
            routing.to_string(),
            original_sha256
        ],
    )
    .map_err(|_| CollaborateError::Storage)?;
    record_change(conn, sequence, "recorded", now)?;
    Ok(json!({
        "protocol_version": "0.1-draft",
        "type": "receipt",
        "world": world_id,
        "record_id": record["id"],
        "event_id": id,
        "sequence": sequence,
        "status": "recorded"
    }))
}

fn save_retry(
    conn: &Connection,
    principal: &str,
    record_id: &str,
    bytes: &[u8],
    receipt: &Value,
    now: i64,
) -> Result<(), CollaborateError> {
    conn.execute(
        "INSERT INTO retries (principal, message_id, request_bytes, receipt_json, created_unix)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![principal, record_id, bytes, receipt.to_string(), now],
    )
    .map_err(|_| CollaborateError::Storage)?;
    Ok(())
}

struct SavedRetry {
    created: i64,
    bytes: Vec<u8>,
    receipt: Value,
}

fn retry_row(
    conn: &Connection,
    principal: &str,
    message_id: &str,
) -> Result<Option<SavedRetry>, SubmitError> {
    let row = conn
        .query_row(
            "SELECT created_unix, request_bytes, receipt_json FROM retries
             WHERE principal = ?1 AND message_id = ?2",
            params![principal, message_id],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, Vec<u8>>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .optional()
        .map_err(|_| SubmitError::Storage)?;
    match row {
        Some((created, bytes, receipt)) => {
            let receipt = serde_json::from_str(&receipt).map_err(|_| SubmitError::Storage)?;
            Ok(Some(SavedRetry {
                created,
                bytes,
                receipt,
            }))
        }
        None => Ok(None),
    }
}

fn read_page_tx(
    conn: &mut Connection,
    principal: &str,
    world_id: &str,
    after: Option<&str>,
    prefix: bool,
) -> Result<Value, ReadError> {
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|_| ReadError::Storage)?;
    let outcome = (|| {
        let mut current = policy(conn)?;
        current.revision = conn
            .query_row(
                "SELECT view_revision FROM cursor_owners WHERE principal = ?1",
                params![principal],
                |row| row.get::<_, Option<i64>>(0),
            )
            .optional()
            .map_err(|_| ReadError::Storage)?
            .flatten()
            .unwrap_or(current.revision);
        let (start, saved_prefix) = match after {
            None => (0, None),
            Some(token) => {
                let row = conn
                    .query_row(
                        "SELECT principal, last_sequence, revision, prefix_sha256, horizon, prefix_state, prefix_mut_id
                         FROM cursors WHERE token = ?1 AND feed IS NULL",
                        params![token],
                        |row| {
                            Ok((
                                row.get::<_, String>(0)?,
                                row.get::<_, i64>(1)?,
                                row.get::<_, i64>(2)?,
                                row.get::<_, Option<String>>(3)?,
                                row.get::<_, Option<i64>>(4)?,
                                row.get::<_, Option<Vec<u8>>>(5)?,
                                row.get::<_, Option<i64>>(6)?,
                            ))
                        },
                    )
                    .optional()
                    .map_err(|_| ReadError::Storage)?;
                let Some((owner, last, revision, digest, issued, saved_state, saved_mut_id)) = row
                else {
                    return Err(cursors::missing(conn, principal, None, token)?);
                };
                if owner != principal {
                    return Err(ReadError::ForeignCursor);
                }
                if revision != current.revision {
                    return Err(ReadError::Expired);
                }
                if let Some(through) = expiry::history_gap(conn, None, last, issued, prefix)? {
                    return Err(ReadError::HistoryExpired(through));
                }
                cursors::touch(conn, principal, token)?;
                let saved = digest.map(|saved_digest| prefix::SavedCursorPrefix {
                    token: token.to_owned(),
                    last_sequence: last,
                    saved_digest,
                    saved_state,
                    saved_mut_id,
                });
                (last, saved)
            }
        };
        let prefix_anchor = if prefix {
            if let Some(saved) = saved_prefix.as_ref() {
                Some(prefix::validate_saved_prefix(
                    conn,
                    principal,
                    current.visibility,
                    saved,
                )?)
            } else if after.is_some() {
                return Err(ReadError::PrefixUnavailable);
            } else {
                let hasher = prefix::init_hasher();
                let digest = prefix::finalize_hex(&hasher);
                let head_mut_id = prefix::max_mut_id(conn)?;
                Some((digest, hasher, head_mut_id))
            }
        } else {
            None
        };
        let sql = if current.visibility == Visibility::Members {
            "SELECT sequence, actor, event_json, message_json FROM events
             WHERE sequence > ?1 AND ?2 IS NOT NULL ORDER BY sequence ASC"
        } else {
            "SELECT h.sequence, e.actor, e.event_json, e.message_json
             FROM history_lookup h INDEXED BY audience_sequence CROSS JOIN events e ON e.sequence=h.sequence
             WHERE h.audience='p:'||?2 AND h.sequence>?1
             UNION ALL
             SELECT h.sequence, e.actor, e.event_json, e.message_json
             FROM history_lookup h INDEXED BY audience_sequence CROSS JOIN events e ON e.sequence=h.sequence
             WHERE h.audience='!' AND h.sequence>?1 ORDER BY 1"
        };
        let mut rows = conn.prepare(sql).map_err(|_| ReadError::Storage)?;
        let scanned = rows
            .query_map(params![start, principal], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })
            .map_err(|_| ReadError::Storage)?;
        let mut visible = Vec::new();
        for row in scanned {
            let (sequence, actor, event_json, message_json) =
                row.map_err(|_| ReadError::Storage)?;
            if visible_to(current.visibility, principal, &actor, &message_json) {
                visible.push((sequence, event_json));
            }
            if visible.len() == usize::try_from(PAGE_LIMIT).unwrap_or(100) + 1 {
                break;
            }
        }
        drop(rows);
        let has_more = visible.len() > usize::try_from(PAGE_LIMIT).unwrap_or(100);
        if has_more {
            visible.pop();
        }
        let events = visible
            .into_iter()
            .map(|(sequence, event_json)| {
                let event =
                    serde_json::from_str::<Value>(&event_json).map_err(|_| ReadError::Storage)?;
                let seq = event["sequence"].as_i64().unwrap_or(sequence);
                Ok((seq, event))
            })
            .collect::<Result<Vec<(i64, Value)>, ReadError>>()?;
        // Hidden rows must not change a caller's token or consume its quota.
        let last_sequence = events.last().map_or(start, |(seq, _)| *seq);
        let (validated_prefix, next_prefix, token) =
            if let Some((validated, mut hasher, head_mut_id)) = prefix_anchor {
                for (_, event) in &events {
                    prefix::update_event_value(&mut hasher, event);
                }
                let next_digest = prefix::finalize_hex(&hasher);
                let next_state = prefix::serialize_state(&hasher);
                let token = cursor_at_prefix_state(
                    conn,
                    principal,
                    current.revision,
                    last_sequence,
                    Some(&next_digest),
                    Some(&next_state),
                    Some(head_mut_id),
                )?;
                (Some(validated), Some(next_digest), token)
            } else {
                let token =
                    cursor_at_prefix(conn, principal, current.revision, last_sequence, None)?;
                (None, None, token)
            };
        let events: Vec<Value> = events.into_iter().map(|(_, event)| event).collect();
        let mut page = json!({
            "protocol_version": "0.1-draft",
            "type": "event_page",
            "world": world_id,
            "events": events,
            "next_cursor": token,
            "has_more": has_more
        });
        if let (Some(validated), Some(next)) = (validated_prefix, next_prefix) {
            page["prefix_validation"] = json!("prefix-view/0.1-experimental");
            page["validated_prefix_sha256"] = json!(validated);
            page["prefix_sha256"] = json!(next);
        }
        Ok(page)
    })();
    match outcome {
        Ok(page) => {
            conn.execute_batch("COMMIT")
                .map_err(|_| ReadError::Storage)?;
            Ok(page)
        }
        Err(error) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(error)
        }
    }
}

/// Append one change-stream row in the caller's write transaction.
fn record_change(
    conn: &Connection,
    sequence: i64,
    change: &str,
    now: i64,
) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO changes (event_sequence, change, changed_unix) VALUES (?1, ?2, ?3)",
        params![sequence, change, now],
    )
    .map_err(|_| StoreError::Storage)?;
    Ok(())
}

/// Give a history written before the change stream existed its rows: one `recorded` row per
/// event in sequence order, stamped with the event timestamp, then one row for each current
/// tombstone, stamped at migration time because the original removal time was not kept.
/// Rows already present are left alone, so the step is idempotent.
fn backfill_changes(conn: &Connection) -> Result<(), StoreError> {
    conn.execute_batch(
        "BEGIN IMMEDIATE;
         INSERT INTO changes (event_sequence, change, changed_unix)
           SELECT sequence, 'recorded', COALESCE(unixepoch(json_extract(event_json, '$.timestamp')), unixepoch('now'))
           FROM events WHERE NOT EXISTS (
             SELECT 1 FROM changes WHERE event_sequence = events.sequence AND change = 'recorded')
           ORDER BY sequence;
         INSERT INTO changes (event_sequence, change, changed_unix)
           SELECT sequence, CASE json_extract(event_json, '$.kind') WHEN 'artifact.withdrawn' THEN 'withdrawn' ELSE 'redacted' END, unixepoch('now')
           FROM events WHERE json_extract(event_json, '$.kind') IN ('artifact.withdrawn', 'event.redacted')
             AND NOT EXISTS (SELECT 1 FROM changes WHERE event_sequence = events.sequence AND change <> 'recorded')
           ORDER BY sequence;
         COMMIT;",
    )
    .map_err(|_| {
        let _ = conn.execute_batch("ROLLBACK");
        StoreError::Storage
    })
}

fn read_changes_tx(
    conn: &mut Connection,
    principal: &str,
    world_id: &str,
    after: Option<&str>,
) -> Result<Value, ReadError> {
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|_| ReadError::Storage)?;
    let outcome = (|| {
        let mut current = policy(conn)?;
        current.revision = conn
            .query_row(
                "SELECT view_revision FROM cursor_owners WHERE principal = ?1",
                params![principal],
                |row| row.get::<_, Option<i64>>(0),
            )
            .optional()
            .map_err(|_| ReadError::Storage)?
            .flatten()
            .unwrap_or(current.revision);
        let start = match after {
            None => 0,
            Some(token) => {
                let row = conn
                    .query_row(
                        "SELECT principal, last_sequence, revision, horizon FROM cursors WHERE token = ?1 AND feed = 'changes'",
                        params![token],
                        |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?, row.get::<_, i64>(2)?, row.get::<_, Option<i64>>(3)?)),
                    )
                    .optional()
                    .map_err(|_| ReadError::Storage)?;
                let Some((owner, last, revision, issued)) = row else {
                    return Err(cursors::missing(conn, principal, Some("changes"), token)?);
                };
                if owner != principal {
                    return Err(ReadError::ForeignCursor);
                }
                if revision != current.revision {
                    return Err(ReadError::Expired);
                }
                if let Some(through) =
                    expiry::history_gap(conn, Some("changes"), last, issued, false)?
                {
                    return Err(ReadError::HistoryExpired(through));
                }
                cursors::touch(conn, principal, token)?;
                last
            }
        };
        let limit = usize::try_from(PAGE_LIMIT).unwrap_or(100);
        let mut statement = conn
            .prepare(
                "SELECT changes.change_seq, changes.change, changes.changed_unix,
                        events.actor, events.event_json, events.message_json
                 FROM changes JOIN events ON events.sequence = changes.event_sequence
                 WHERE changes.change_seq > ?1 ORDER BY changes.change_seq ASC",
            )
            .map_err(|_| ReadError::Storage)?;
        let scanned = statement
            .query_map(params![start], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                ))
            })
            .map_err(|_| ReadError::Storage)?;
        let mut visible = Vec::new();
        let mut has_more = false;
        let mut last = start;
        for row in scanned {
            let (change_seq, change, changed_unix, actor, event_json, message_json) =
                row.map_err(|_| ReadError::Storage)?;
            // The event's current audience decides; a hidden change leaves no trace.
            if !visible_to(current.visibility, principal, &actor, &message_json) {
                continue;
            }
            if visible.len() == limit {
                has_more = true;
                break;
            }
            let event: Value = serde_json::from_str(&event_json).map_err(|_| ReadError::Storage)?;
            visible.push(json!({
                "change": change,
                "changed_at": unix_to_rfc3339(changed_unix).ok_or(ReadError::Storage)?,
                "event": event
            }));
            last = change_seq;
        }
        drop(statement);
        let token = cursor_at_feed(
            conn,
            principal,
            current.revision,
            last,
            None,
            Some("changes"),
        )?;
        Ok(json!({
            "protocol_version": "0.1-draft",
            "type": "change_page",
            "world": world_id,
            "changes": visible,
            "next_cursor": token,
            "has_more": has_more
        }))
    })();
    match outcome {
        Ok(page) => {
            conn.execute_batch("COMMIT")
                .map_err(|_| ReadError::Storage)?;
            Ok(page)
        }
        Err(error) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(error)
        }
    }
}

fn checkpoint_tx(
    conn: &mut Connection,
    world_id: &str,
    from_size: Option<u64>,
) -> Result<Value, CheckpointError> {
    conn.execute_batch("BEGIN DEFERRED")
        .map_err(|_| CheckpointError::Storage)?;
    let outcome = (|| {
        if policy(conn)?.visibility != Visibility::Members {
            return Err(CheckpointError::Forbidden);
        }
        let leaves = checkpoint_leaves(conn).map_err(|_| CheckpointError::Storage)?;
        let tree_size = leaves.len() as u64;
        let root = crate::merkle::root_hash(&leaves);
        let origin = crate::merkle::checkpoint_origin(world_id);
        let note = crate::merkle::format_c2sp_checkpoint(&origin, tree_size, &root);
        let mut body = json!({
            "format": "c2sp.org/tlog-checkpoint",
            "world_id": world_id,
            "origin": origin,
            "tree_size": tree_size,
            "root_hash_sha256": crate::merkle::encode_hex(&root),
            "checkpoint": note,
        });
        if let Some(m) = from_size {
            if m == 0 || m > tree_size {
                return Err(CheckpointError::InvalidFromSize);
            }
            let m_usize = usize::try_from(m).map_err(|_| CheckpointError::InvalidFromSize)?;
            let proof = crate::merkle::consistency_proof(&leaves, m_usize)
                .ok_or(CheckpointError::InvalidFromSize)?;
            let hex_proof: Vec<String> = proof.iter().map(crate::merkle::encode_hex).collect();
            body["consistency_proof"] = json!(hex_proof);
        }
        Ok(body)
    })();
    let _ = conn.execute_batch("ROLLBACK");
    outcome
}

/// Merkle leaves for every recorded event in sequence order (see `docs/MERKLE_CHECKPOINTS.md`):
/// the kept leaf of each event enforced expiry deleted, then each stored event.
fn checkpoint_leaves(conn: &Connection) -> Result<Vec<[u8; 32]>, StoreError> {
    let mut leaves = Vec::new();
    let mut kept = conn
        .prepare("SELECT leaf FROM expired_leaves ORDER BY sequence ASC")
        .map_err(|_| StoreError::Storage)?;
    for leaf in kept
        .query_map([], |row| row.get::<_, Vec<u8>>(0))
        .map_err(|_| StoreError::Storage)?
    {
        let leaf = leaf.map_err(|_| StoreError::Storage)?;
        leaves.push(<[u8; 32]>::try_from(leaf.as_slice()).map_err(|_| StoreError::Storage)?);
    }
    drop(kept);
    let mut statement = conn
        .prepare(
            "SELECT sequence, id, event_json, message_json, original_record_sha256
             FROM events ORDER BY sequence ASC",
        )
        .map_err(|_| StoreError::Storage)?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
            ))
        })
        .map_err(|_| StoreError::Storage)?;
    for row in rows {
        let (sequence, id, event_json, message_json, orig_hex) =
            row.map_err(|_| StoreError::Storage)?;
        leaves.push(leaf_of(
            sequence,
            &id,
            &event_json,
            &message_json,
            orig_hex,
        )?);
    }
    Ok(leaves)
}

/// The Merkle leaf of one stored event row.
fn leaf_of(
    sequence: i64,
    id: &str,
    event_json: &str,
    message_json: &str,
    orig_hex: Option<String>,
) -> Result<[u8; 32], StoreError> {
    let seq = u64::try_from(sequence).map_err(|_| StoreError::Storage)?;
    let event: Value = serde_json::from_str(event_json).map_err(|_| StoreError::Storage)?;
    let timestamp = event["timestamp"].as_str().ok_or(StoreError::Storage)?;
    let orig_hash = match orig_hex {
        Some(hex) => crate::merkle::decode_hex(&hex).ok_or(StoreError::Storage)?,
        None => crate::merkle::sha256_bytes(message_json.as_bytes()),
    };
    Ok(crate::merkle::leaf_hash(id, seq, timestamp, &orig_hash))
}

/// `collaboration.basis`: in a `members` world, which advertises checkpoints, a stated basis
/// must name the root of the current log at that tree size. Elsewhere a check would reveal
/// hidden history, so the basis is stored as the author's claim without comparison.
fn require_basis(conn: &Connection, record: &Value) -> Result<(), CollaborateError> {
    let Some(basis) = record.get("basis") else {
        return Ok(());
    };
    if policy(conn)?.visibility != Visibility::Members {
        return Ok(());
    }
    let size = basis["max_sequence"]
        .as_u64()
        .and_then(|size| usize::try_from(size).ok())
        .ok_or(CollaborateError::Storage)?;
    let leaves = checkpoint_leaves(conn)?;
    if size == 0 || size > leaves.len() {
        return Err(CollaborateError::UnknownBasis);
    }
    let root = crate::merkle::encode_hex(&crate::merkle::root_hash(&leaves[..size]));
    if basis["checkpoint_root_sha256"].as_str() != Some(root.as_str()) {
        return Err(CollaborateError::UnknownBasis);
    }
    Ok(())
}

#[cfg(test)]
fn prefix_digest(
    conn: &Connection,
    principal: &str,
    visibility: Visibility,
    boundary: i64,
) -> Result<String, ReadError> {
    prefix::full_prefix_state(conn, principal, visibility, boundary).map(|(digest, _)| digest)
}

fn check_prefix_condition(
    conn: &Connection,
    principal: &str,
    condition: &PrefixCondition,
) -> Result<(), PrefixConditionError> {
    let PrefixCondition::Valid { sha256, cursor } = condition else {
        return Err(PrefixConditionError::Invalid);
    };
    let mut current = policy(conn).map_err(|_| PrefixConditionError::Storage)?;
    current.revision = conn
        .query_row(
            "SELECT view_revision FROM cursor_owners WHERE principal = ?1",
            params![principal],
            |row| row.get::<_, Option<i64>>(0),
        )
        .optional()
        .map_err(|_| PrefixConditionError::Storage)?
        .flatten()
        .unwrap_or(current.revision);
    let row = conn
        .query_row(
            "SELECT principal, last_sequence, revision, prefix_sha256, horizon, prefix_state, prefix_mut_id
             FROM cursors WHERE token = ?1 AND feed IS NULL",
            params![cursor],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<i64>>(4)?,
                    row.get::<_, Option<Vec<u8>>>(5)?,
                    row.get::<_, Option<i64>>(6)?,
                ))
            },
        )
        .optional()
        .map_err(|_| PrefixConditionError::Storage)?;
    let Some((owner, last_sequence, revision, saved_prefix, issued, saved_state, saved_mut_id)) =
        row
    else {
        return Err(PrefixConditionError::CursorExpired);
    };
    if owner != principal || revision != current.revision {
        return Err(PrefixConditionError::CursorExpired);
    }
    if let Some(through) = expiry::history_gap(conn, None, last_sequence, issued, true)
        .map_err(|_| PrefixConditionError::Storage)?
    {
        return Err(PrefixConditionError::HistoryExpired(through));
    }
    let Some(saved_prefix) = saved_prefix else {
        return Err(PrefixConditionError::PrefixUnavailable);
    };
    let saved = prefix::SavedCursorPrefix {
        token: cursor.clone(),
        last_sequence,
        saved_digest: saved_prefix,
        saved_state,
        saved_mut_id,
    };
    let (actual_prefix, _, _) =
        prefix::validate_saved_prefix(conn, principal, current.visibility, &saved).map_err(
            |error| match error {
                ReadError::PrefixChanged => PrefixConditionError::BasisChanged,
                ReadError::PrefixUnavailable => PrefixConditionError::PrefixUnavailable,
                _ => PrefixConditionError::Storage,
            },
        )?;
    if sha256 != &actual_prefix {
        return Err(PrefixConditionError::BasisChanged);
    }
    if prefix::has_visible_events_after(conn, current.visibility, principal, last_sequence)
        .map_err(|_| PrefixConditionError::Storage)?
    {
        return Err(PrefixConditionError::BasisChanged);
    }
    Ok(())
}

// Reserve the trusted roster in one transaction. Count once even on a
// fresh installation with thousands of principals. Never evict old owners.
fn reserve_roster<'a>(
    conn: &Connection,
    grants: &'a [(String, bool, bool)],
    resources: crate::Resources,
) -> Result<std::collections::BTreeSet<&'a str>, StoreError> {
    let mut readers = std::collections::BTreeSet::new();
    let mut reserve = conn
        .prepare("INSERT OR IGNORE INTO cursor_owners(principal) VALUES (?1)")
        .map_err(|_| StoreError::Storage)?;
    for (principal, read, _) in grants {
        if principal.len() > MAX_CURSOR_OWNER_BYTES {
            return Err(StoreError::CursorOwnersFull);
        }
        reserve
            .execute([principal])
            .map_err(|_| StoreError::Storage)?;
        if *read {
            readers.insert(principal.as_str());
        }
    }
    let owners: i64 = conn
        .query_row("SELECT COUNT(*) FROM cursor_owners", [], |r| r.get(0))
        .map_err(|_| StoreError::Storage)?;
    if owners > resources.max_cursor_principals {
        return Err(StoreError::CursorOwnersFull);
    }
    put_meta(
        conn,
        "max_cursor_principals",
        &resources.max_cursor_principals.to_string(),
    )?;
    put_meta(
        conn,
        "max_cursors_per_principal",
        &resources.max_cursors_per_principal.to_string(),
    )?;
    Ok(readers)
}

fn admission_limit(conn: &Connection, key: &str) -> Result<i64, ReadError> {
    meta(conn, key)?
        .and_then(|v| v.parse::<i64>().ok())
        .filter(|n| *n > 0)
        .ok_or(ReadError::Storage)
}

fn admit_cursor_owner(conn: &Connection, principal: &str) -> Result<(), ReadError> {
    let known: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM cursor_owners WHERE principal = ?1)",
            params![principal],
            |row| row.get(0),
        )
        .map_err(|_| ReadError::Storage)?;
    if known {
        return Ok(());
    }
    let owners: i64 = conn
        .query_row("SELECT COUNT(*) FROM cursor_owners", [], |row| row.get(0))
        .map_err(|_| ReadError::Storage)?;
    if owners >= admission_limit(conn, "max_cursor_principals")?
        || principal.len() > MAX_CURSOR_OWNER_BYTES
    {
        return Err(ReadError::Capacity);
    }
    conn.execute(
        "INSERT INTO cursor_owners(principal) VALUES (?1)",
        params![principal],
    )
    .map_err(|_| ReadError::Storage)?;
    Ok(())
}

#[cfg(test)]
fn cursor_at(
    conn: &Connection,
    principal: &str,
    revision: i64,
    last_sequence: i64,
) -> Result<String, ReadError> {
    cursor_at_prefix(conn, principal, revision, last_sequence, None)
}

fn cursor_at_prefix(
    conn: &Connection,
    principal: &str,
    revision: i64,
    last_sequence: i64,
    prefix: Option<&str>,
) -> Result<String, ReadError> {
    cursor_at_feed_with_prefix(
        conn,
        principal,
        revision,
        last_sequence,
        prefix,
        None,
        None,
        None,
    )
}

fn cursor_at_prefix_state(
    conn: &Connection,
    principal: &str,
    revision: i64,
    last_sequence: i64,
    prefix: Option<&str>,
    prefix_state: Option<&[u8]>,
    prefix_mut_id: Option<i64>,
) -> Result<String, ReadError> {
    cursor_at_feed_with_prefix(
        conn,
        principal,
        revision,
        last_sequence,
        prefix,
        prefix_state,
        prefix_mut_id,
        None,
    )
}

/// `feed` is `None` for event cursors and `Some("changes")` for change-stream cursors, so a
/// token from one feed never resumes the other. All feeds share the principal's window.
fn cursor_at_feed(
    conn: &Connection,
    principal: &str,
    revision: i64,
    last_sequence: i64,
    prefix: Option<&str>,
    feed: Option<&str>,
) -> Result<String, ReadError> {
    cursor_at_feed_with_prefix(
        conn,
        principal,
        revision,
        last_sequence,
        prefix,
        None,
        None,
        feed,
    )
}

#[allow(clippy::too_many_arguments)]
fn cursor_at_feed_with_prefix(
    conn: &Connection,
    principal: &str,
    revision: i64,
    last_sequence: i64,
    prefix: Option<&str>,
    prefix_state: Option<&[u8]>,
    prefix_mut_id: Option<i64>,
    feed: Option<&str>,
) -> Result<String, ReadError> {
    // The expiry horizon at issue is part of a cursor's identity, so a token from before an
    // expiry is never handed out again after it.
    let issued = expiry::issue_horizon(conn, feed)?;
    let saved: Option<(String, bool)> = conn
        .query_row(
            "SELECT token, prefix_state IS NULL FROM cursors
             WHERE principal = ?1 AND revision = ?2 AND last_sequence = ?3
               AND prefix_sha256 IS ?4 AND feed IS ?5 AND horizon IS ?6 LIMIT 1",
            params![principal, revision, last_sequence, prefix, feed, issued],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|_| ReadError::Storage)?;
    if let Some((saved, missing_state)) = saved {
        if missing_state && prefix_state.is_some() {
            conn.execute(
                "UPDATE cursors SET prefix_state = ?1, prefix_mut_id = ?2
                 WHERE token = ?3 AND prefix_state IS NULL",
                params![prefix_state, prefix_mut_id, &saved],
            )
            .map_err(|_| ReadError::Storage)?;
        }
        cursors::touch(conn, principal, &saved)?;
        return Ok(saved);
    }
    admit_cursor_owner(conn, principal)?;
    // A bounded window, not a lifetime quota: the least recently used rows retire.
    let limit = admission_limit(conn, "max_cursors_per_principal")?;
    let used = cursors::admit(conn, principal, limit)?;
    let token = cursors::mint(conn, principal, feed)?;
    conn.execute(
        "INSERT INTO cursors (token, principal, last_sequence, revision, prefix_sha256, feed, horizon, prefix_state, prefix_mut_id, used)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            token,
            principal,
            last_sequence,
            revision,
            prefix,
            feed,
            issued,
            prefix_state,
            prefix_mut_id,
            used
        ],
    )
    .map_err(|_| ReadError::Storage)?;
    Ok(token)
}

/// An empty actor marks an operator event such as `charter.changed`, `oversight.changed`,
/// `ending.noticed`, or `room_key.changed`; every reader sees it. A grievance and its replies
/// are also visible to the other party under every policy: the grievance's addressee, and the
/// grievance's author for a reply, whose lookup copy routes it there. A commitment, a successor
/// event, and an acknowledgment are visible in the same way to the parties named in their
/// host-written lookup `to`.
fn visible_to(visibility: Visibility, principal: &str, actor: &str, message_json: &str) -> bool {
    if actor.is_empty() {
        return true;
    }
    match visibility {
        Visibility::Members => true,
        Visibility::SenderOnly => {
            actor == principal
                || grievance_party(principal, message_json)
                || commitment_party(principal, message_json)
                || grant_event_party(principal, message_json)
                || grant_path_party(principal, message_json)
        }
        Visibility::Addressed => {
            if actor == principal {
                return true;
            }
            serde_json::from_str::<Value>(message_json)
                .ok()
                .and_then(|message| message.get("to").cloned())
                .and_then(|to| to.as_array().cloned())
                .is_some_and(|to| to.iter().any(|item| item.as_str() == Some(principal)))
        }
    }
}

/// Whether `principal` is named in the `to` of a stored grievance or grievance reply lookup copy.
/// Other records never match, so `sender_only` stays sender-only for them.
pub(crate) fn grievance_party(principal: &str, message_json: &str) -> bool {
    if !message_json.contains("\"grievance") {
        return false;
    }
    serde_json::from_str::<Value>(message_json)
        .ok()
        .filter(|message| {
            matches!(
                message["type"].as_str(),
                Some("grievance" | "grievance_reply")
            )
        })
        .and_then(|message| message.get("to").and_then(Value::as_array).cloned())
        .is_some_and(|to| to.iter().any(|item| item.as_str() == Some(principal)))
}

fn policy(conn: &Connection) -> Result<Policy, StoreError> {
    let visibility = Visibility::parse(&meta(conn, "visibility")?.ok_or(StoreError::Storage)?)
        .ok_or(StoreError::Storage)?;
    let retention_seconds = meta(conn, "retention_seconds")?
        .ok_or(StoreError::Storage)?
        .parse()
        .map_err(|_| StoreError::Storage)?;
    let revision = meta(conn, "policy_revision")?
        .ok_or(StoreError::Storage)?
        .parse()
        .map_err(|_| StoreError::Storage)?;
    Ok(Policy {
        visibility,
        retention_seconds,
        revision,
    })
}

fn fingerprint(
    visibility: Visibility,
    retention_seconds: i64,
    grants: &[(String, bool, bool)],
) -> String {
    let mut grants = grants.to_vec();
    grants.sort();
    let grants = grants
        .iter()
        .map(|(principal, read, write)| format!("{principal} {read} {write}"))
        .collect::<Vec<_>>()
        .join("\n");
    format!("{}\n{retention_seconds}\n{grants}", visibility.as_str())
}

fn meta(conn: &Connection, key: &str) -> Result<Option<String>, StoreError> {
    conn.query_row(
        "SELECT value FROM meta WHERE key = ?1",
        params![key],
        |row| row.get(0),
    )
    .optional()
    .map_err(|_| StoreError::Storage)
}

fn put_meta(conn: &Connection, key: &str, value: &str) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )
    .map(|_| ())
    .map_err(|_| StoreError::Storage)
}

pub(crate) fn unix_to_rfc3339(unix: i64) -> Option<String> {
    if unix < 0 {
        return None;
    }
    let day = unix.div_euclid(86_400);
    let secs = unix.rem_euclid(86_400);
    let hour = secs / 3600;
    let minute = (secs % 3600) / 60;
    let second = secs % 60;
    let (year, month, day) = civil_from_days(day)?;
    Some(format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z"
    ))
}

fn civil_from_days(days: i64) -> Option<(i64, u32, u32)> {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some((year, u32::try_from(month).ok()?, u32::try_from(day).ok()?))
}

#[cfg(test)]
mod growth_tests {
    use super::*;
    use rusqlite::StatementStatus;

    #[test]
    fn artifact_queries_do_not_scan_unrelated_large_histories() {
        let directory = tempfile::tempdir().expect("temp");
        let store = Store::open(
            &directory.path().join("world.sqlite"),
            "civ:test",
            Visibility::Members,
            60,
            &[("agent:writer".into(), true, true)],
        )
        .expect("store");
        let record = json!({"protocol_version":"0.1-draft", "type":"artifact_revision", "id":"submission:one",
            "world":"civ:test", "from":"agent:writer", "to":["agent:reader"], "artifact_id":"artifact:one",
            "media_type":"application/json", "body":{"text":"one"}});
        store
            .collaborate(
                "agent:writer",
                true,
                "civ:test",
                record.to_string().as_bytes(),
            )
            .expect("artifact");
        let conn = store.conn.lock().expect("lock");
        for count in [100, 100_000] {
            conn.execute("WITH RECURSIVE padding(n) AS (
                SELECT COALESCE(MAX(sequence), 0) + 1 FROM events UNION ALL SELECT n + 1 FROM padding WHERE n < ?1)
                INSERT INTO events (sequence, id, actor, event_json, message_json)
                SELECT n, 'event:padding-' || n, 'agent:other',
                  json_object('kind', 'message.recorded', 'sequence', n),
                  json_object('type', 'message', 'id', 'message:padding-' || n, 'body', json_object('text', 'padding'))
                FROM padding", params![count]).expect("padding");
            assert_eq!(
                next_revision(&conn, "agent:writer", "artifact:one").expect("next"),
                2
            );
            assert_eq!(
                artifact_rows(&conn, "agent:writer", "artifact:one", 1)
                    .expect("lookup")
                    .len(),
                1
            );
            for sql in [NEXT_REVISION_SQL, ARTIFACT_LOOKUP_SQL] {
                let mut statement = conn.prepare(sql).expect("prepare");
                let values: Vec<rusqlite::types::Value> = if sql == NEXT_REVISION_SQL {
                    vec![
                        "agent:writer".to_owned().into(),
                        "artifact:one".to_owned().into(),
                    ]
                } else {
                    vec![
                        "agent:writer".to_owned().into(),
                        "artifact:one".to_owned().into(),
                        1.into(),
                    ]
                };
                statement
                    .query_row(rusqlite::params_from_iter(values), |_| Ok(()))
                    .expect("query");
                assert_eq!(
                    statement.get_status(StatementStatus::FullscanStep),
                    0,
                    "unrelated rows scanned at {count}"
                );
            }
        }
    }
}
