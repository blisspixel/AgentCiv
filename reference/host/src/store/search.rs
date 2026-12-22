//! Opt-in search of existing message text. The host does not index attachment
//! contents, persist plaintext queries or scan the entire log for a sparse hit.
use super::{ReadError, Store, StoreError, pages::CursorStore, policy, visible_to};
use crate::{
    Visibility,
    merkle::{encode_hex, sha256_bytes},
};
use rusqlite::{Connection, params};
use serde::Deserialize;
use serde_json::{Value, json};

pub(crate) const MAX_SCAN: usize = 128;
pub(crate) const MAX_MATCHES: usize = 32;
const MAX_BATCH: usize = 4 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Search {
    pub text: String,
    pub room: Option<String>,
    pub after: Option<String>,
}
impl Search {
    pub fn valid(&self) -> bool {
        let valid =
            |s: &str| !s.trim().is_empty() && s.len() <= 256 && !s.chars().any(char::is_control);
        valid(&self.text)
            && self.room.as_deref().is_none_or(valid)
            && self
                .after
                .as_ref()
                .is_none_or(|s| !s.is_empty() && s.len() <= 1024)
    }
}

pub(super) fn install(conn: &Connection) -> Result<(), StoreError> {
    if conn
        .table_exists(None, "room_lookup")
        .map_err(|_| StoreError::Storage)?
    {
        return Ok(());
    }
    // A trigger on the existing candidate index keeps this additive migration
    // correct across expiry, operator edits and a later restart without search.
    conn.execute_batch("
        BEGIN IMMEDIATE;
        CREATE TABLE room_lookup (
            audience TEXT NOT NULL, topic TEXT NOT NULL, sequence INTEGER NOT NULL,
            PRIMARY KEY(audience,topic,sequence)
        ) WITHOUT ROWID;
        CREATE INDEX room_event ON room_lookup(sequence);
        CREATE VIEW room_candidates AS
            SELECT h.audience AS audience, json_extract(e.message_json,'$.body.topic') AS topic,
                   h.sequence AS sequence
            FROM history_lookup h JOIN events e ON e.sequence=h.sequence
            WHERE json_extract(e.message_json,'$.type')='message'
              AND json_type(e.message_json,'$.body.topic')='text'
              AND length(CAST(json_extract(e.message_json,'$.body.topic') AS BLOB)) BETWEEN 1 AND 256;
        INSERT INTO room_lookup SELECT * FROM room_candidates;
        CREATE TRIGGER room_add AFTER INSERT ON history_lookup BEGIN
            INSERT OR IGNORE INTO room_lookup
            SELECT * FROM room_candidates WHERE sequence=NEW.sequence AND audience=NEW.audience;
        END;
        CREATE TRIGGER room_remove AFTER DELETE ON history_lookup BEGIN
            DELETE FROM room_lookup WHERE sequence=OLD.sequence AND audience=OLD.audience;
        END;
        COMMIT;
    ").map_err(|_| StoreError::Storage)
}
impl Store {
    pub(super) fn search(
        &self,
        principal: &str,
        world: &str,
        query: Search,
    ) -> Result<Value, ReadError> {
        self.with_write(|conn| {
            let tx = conn
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(|_| ReadError::Storage)?;
            let page = window(&tx, principal, world, &query)?;
            tx.commit().map_err(|_| ReadError::Storage)?;
            Ok(page)
        })
    }
}
const IN_ROOM: &str = "SELECT h.sequence,e.actor,e.message_json,e.event_json
    FROM room_lookup h CROSS JOIN events e ON e.sequence=h.sequence
    WHERE h.audience=?1 AND h.sequence<?2 AND h.topic=?3 ORDER BY h.sequence DESC LIMIT ?4";
const ACROSS: &str = "SELECT h.sequence,e.actor,e.message_json,e.event_json
    FROM history_lookup h INDEXED BY audience_sequence CROSS JOIN events e ON e.sequence=h.sequence
    WHERE h.audience=?1 AND h.sequence<?2 AND ?3 IS NULL ORDER BY h.sequence DESC LIMIT ?4";

fn window(conn: &Connection, principal: &str, world: &str, q: &Search) -> Result<Value, ReadError> {
    if !q.valid() {
        return Err(ReadError::InvalidCursor);
    }
    let current = policy(conn)?;
    let audience = match current.visibility {
        Visibility::Members => "*".to_owned(),
        Visibility::Addressed => format!("p:{principal}"),
        Visibility::SenderOnly => return Err(ReadError::Forbidden),
    };
    let revision = conn.revision(principal, current.revision)?;
    let binding = json!([world, q.text, q.room]).to_string();
    let feed = format!("search:{}", encode_hex(&sha256_bytes(binding.as_bytes())));
    let before = match &q.after {
        Some(token) => conn.resume(principal, &feed, revision, token)?,
        None => i64::MAX,
    };
    let mut stmt = conn
        .prepare(if q.room.is_some() { IN_ROOM } else { ACROSS })
        .map_err(|_| ReadError::Storage)?;
    let mut rows = stmt
        .query(params![audience, before, q.room, MAX_SCAN as i64 + 1])
        .map_err(|_| ReadError::Storage)?;
    let mut events = Vec::new();
    let mut scanned = 0;
    let mut examined = 0;
    let mut last = None;
    let mut more = false;
    let needle = q.text.to_lowercase();
    while let Some(row) = rows.next().map_err(|_| ReadError::Storage)? {
        if scanned == MAX_SCAN || events.len() == MAX_MATCHES {
            more = true;
            break;
        }
        let seq = row.get::<_, i64>(0).map_err(|_| ReadError::Storage)?;
        let text = |i| row.get::<_, String>(i).map_err(|_| ReadError::Storage);
        let actor = text(1)?;
        let message = text(2)?;
        let raw = text(3)?;
        if examined + raw.len() > MAX_BATCH {
            if last.is_none() {
                return Err(ReadError::Capacity);
            }
            more = true;
            break;
        }
        examined += raw.len();
        scanned += 1;
        last = Some(seq);
        if !visible_to(current.visibility, principal, &actor, &message) {
            continue;
        }
        let event: Value = serde_json::from_str(&raw).map_err(|_| ReadError::Storage)?;
        let original = &event["body"]["message"];
        if event["world"] != world
            || event["kind"] != "message.recorded"
            || event["actor"] != actor
            || original["type"] != "message"
            || original["from"] != actor
            || serde_json::from_str::<Value>(&message).ok().as_ref() != Some(original)
        {
            continue;
        }
        let body = &original["body"];
        if q.room.as_ref().is_some_and(|r| body["topic"] != *r) {
            continue;
        }
        if body["text"]
            .as_str()
            .is_some_and(|s| s.to_lowercase().contains(&needle))
        {
            events.push(event);
        }
    }
    drop(rows);
    drop(stmt);
    let next = if more {
        Some(conn.issue(principal, &feed, revision, last.ok_or(ReadError::Storage)?)?)
    } else {
        None
    };
    Ok(
        json!({"protocol_version":"0.1-draft","type":"search_page","world":world,"events":events,"next":next}),
    )
}
