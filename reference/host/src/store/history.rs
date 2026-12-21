//! Optional time-ordered reads, independent from the forward sync and prefix feeds.
use super::{ReadError, Store, StoreError, cursor_at_feed, expiry, policy, visible_to};
use crate::Visibility;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

const SIZE: usize = 32;

// Public notices have their own stream. Each event is indexed once per candidate
// reader even when the sender also occurs in the recipient list. The original
// grant and visibility checks still decide what can leave the store.
pub(super) fn install(conn: &Connection) -> Result<(), StoreError> {
    if conn
        .table_exists(None, "history_lookup")
        .map_err(|_| StoreError::Storage)?
    {
        return Ok(());
    }
    conn.execute_batch("
        BEGIN IMMEDIATE;
        CREATE TABLE history_lookup (
            audience TEXT NOT NULL, stamp INTEGER NOT NULL, sequence INTEGER NOT NULL,
            PRIMARY KEY (audience,stamp,sequence)
        ) WITHOUT ROWID;
        CREATE INDEX history_event ON history_lookup(sequence);
        CREATE VIEW history_candidates AS
            SELECT CASE WHEN actor='' THEN '!' ELSE '*' END AS audience,
                   unixepoch(json_extract(event_json,'$.timestamp')) AS stamp, sequence FROM events
            UNION ALL
            SELECT 'p:'||actor, unixepoch(json_extract(event_json,'$.timestamp')), sequence
              FROM events WHERE actor<>''
            UNION ALL
            SELECT 'p:'||j.value, unixepoch(json_extract(e.event_json,'$.timestamp')), e.sequence
              FROM events e, json_each(e.message_json, '$.to') j
              WHERE e.actor<>'' AND j.type='text' AND j.value<>e.actor;
        INSERT OR IGNORE INTO history_lookup SELECT * FROM history_candidates;
        CREATE TRIGGER history_add AFTER INSERT ON events BEGIN
            INSERT OR IGNORE INTO history_lookup SELECT * FROM history_candidates WHERE sequence=NEW.sequence;
        END;
        CREATE TRIGGER history_update AFTER UPDATE OF actor, message_json, event_json ON events BEGIN
            DELETE FROM history_lookup WHERE sequence=OLD.sequence;
            INSERT OR IGNORE INTO history_lookup SELECT * FROM history_candidates WHERE sequence=NEW.sequence;
        END;
        CREATE TRIGGER history_remove AFTER DELETE ON events BEGIN
            DELETE FROM history_lookup WHERE sequence=OLD.sequence;
        END;
        COMMIT;
    ").map_err(|_| StoreError::Storage)
}

pub(crate) struct Browse {
    pub direction: String,
    pub after: Option<String>,
    pub from: Option<String>,
    pub through: Option<String>,
}

fn midnight(conn: &Connection, day: &str) -> Result<i64, ReadError> {
    if day.len() != 10
        || !day.bytes().enumerate().all(|(i, c)| {
            if matches!(i, 4 | 7) {
                c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
    {
        return Err(ReadError::InvalidCursor);
    }
    conn.query_row("SELECT unixepoch(?1) WHERE date(?1)=?1", [day], |r| {
        r.get(0)
    })
    .map_err(|_| ReadError::InvalidCursor)
}

impl Store {
    pub(crate) fn browse(
        &self,
        principal: &str,
        world: &str,
        can_read: bool,
        req: Browse,
    ) -> Result<Value, ReadError> {
        if !can_read {
            return Err(ReadError::Forbidden);
        }
        self.with_write(|conn| {
            let tx = conn.transaction().map_err(|_| ReadError::Storage)?;
            let page = window(&tx, principal, world, req)?;
            tx.commit().map_err(|_| ReadError::Storage)?;
            Ok(page)
        })
    }
}

fn window(
    conn: &Connection,
    principal: &str,
    world: &str,
    req: Browse,
) -> Result<Value, ReadError> {
    let reverse = match (req.direction.as_str(), req.after.is_some()) {
        ("newest", false) | ("earlier", true) => true,
        ("oldest", false) | ("later", true) => false,
        _ => return Err(ReadError::InvalidCursor),
    };
    let from = midnight(conn, req.from.as_deref().unwrap_or("0001-01-01"))?;
    let until = midnight(conn, req.through.as_deref().unwrap_or("9999-12-31"))? + 86400;
    if from >= until {
        return Err(ReadError::InvalidCursor);
    }
    let current = policy(conn)?;
    let feed = format!("history:{from}:{until}");
    let revision = conn
        .query_row(
            "SELECT view_revision FROM cursor_owners WHERE principal=?1",
            [principal],
            |r| r.get::<_, Option<i64>>(0),
        )
        .optional()
        .map_err(|_| ReadError::Storage)?
        .flatten()
        .unwrap_or(current.revision);
    let (stamp, seq) = if let Some(token) = &req.after {
        let (owner,rev,seq,issued)=conn.query_row(
            "SELECT principal,revision,last_sequence,horizon FROM cursors WHERE token=?1 AND feed=?2",
            params![token,feed],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?,r.get::<_,Option<i64>>(3)?))
        ).optional().map_err(|_|ReadError::Storage)?.ok_or(ReadError::InvalidCursor)?;
        if owner != principal {
            return Err(ReadError::ForeignCursor);
        }
        if rev != revision || expiry::issue_horizon(conn, Some(&feed))? != issued {
            return Err(ReadError::Expired);
        }
        let stamp = conn
            .query_row(
                "SELECT stamp FROM history_lookup WHERE sequence=?1 LIMIT 1",
                [seq],
                |r| r.get::<_, i64>(0),
            )
            .optional()
            .map_err(|_| ReadError::Storage)?
            .ok_or(ReadError::Expired)?;
        (stamp, seq)
    } else if reverse {
        (until, 0)
    } else {
        (from, 0)
    };
    let audience = if current.visibility == Visibility::Members {
        "*".to_owned()
    } else {
        format!("p:{principal}")
    };
    let (op, order) = if reverse { ("<", "DESC") } else { (">", "ASC") };
    let seek = |key: &str| {
        format!(
            "SELECT h.stamp,h.sequence,e.actor,e.event_json,e.message_json
        FROM history_lookup h CROSS JOIN events e ON e.sequence=h.sequence
        WHERE h.audience={key} AND (h.stamp,h.sequence){op}(?2,?3)
        AND h.stamp>=?4 AND h.stamp<?5"
        )
    };
    let sql = format!(
        "{} UNION ALL {} ORDER BY 1 {order},2 {order}",
        seek("?1"),
        seek("'!'")
    );
    let mut stmt = conn.prepare(&sql).map_err(|_| ReadError::Storage)?;
    let mut rows = stmt
        .query(params![audience, stamp, seq, from, until])
        .map_err(|_| ReadError::Storage)?;
    let mut events = Vec::new();
    let mut bytes = 0;
    let mut more = false;
    while let Some(row) = rows.next().map_err(|_| ReadError::Storage)? {
        let text = |i| row.get::<_, String>(i).map_err(|_| ReadError::Storage);
        if !visible_to(current.visibility, principal, &text(2)?, &text(4)?) {
            continue;
        }
        let raw = text(3)?;
        if events.len() == SIZE || bytes + raw.len() > 4 * 1024 * 1024 {
            if events.is_empty() {
                return Err(ReadError::Capacity);
            }
            more = true;
            break;
        }
        bytes += raw.len();
        events.push(serde_json::from_str::<Value>(&raw).map_err(|_| ReadError::Storage)?);
    }
    drop(rows);
    drop(stmt);
    let next = if more {
        Some(cursor_at_feed(
            conn,
            principal,
            revision,
            events
                .last()
                .and_then(|v| v["sequence"].as_i64())
                .ok_or(ReadError::Storage)?,
            None,
            Some(&feed),
        )?)
    } else {
        None
    };
    let back = if req.after.is_some() && !events.is_empty() {
        Some(cursor_at_feed(
            conn,
            principal,
            revision,
            events[0]["sequence"].as_i64().ok_or(ReadError::Storage)?,
            None,
            Some(&feed),
        )?)
    } else {
        None
    };
    let (earlier, later) = if reverse { (next, back) } else { (back, next) };
    Ok(
        json!({"protocol_version":"0.1-draft","type":"history_page","world":world,
        "direction":req.direction,"from_day":req.from,"through_day":req.through,
        "events":events,"earlier":earlier,"later":later}),
    )
}

#[cfg(test)]
mod tests;
