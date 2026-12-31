//! Bounded watch visibility lookup (`#636`) and exact-ID authorized context windows (`#576`).

use super::{ReadError, Store, policy, visible_to};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub const MAX_WINDOW_SIDE: usize = 25;
const MAX_WINDOW_SCAN: i64 = 2048;
const WATCH_SCAN_BATCH: i64 = 256;

#[derive(Clone, Debug, Eq, PartialEq)]
struct WindowContext {
    operator_notice: bool,
    participants: BTreeSet<String>,
    topic: Option<String>,
}

fn extract_context(actor: &str, message_json: &str) -> WindowContext {
    if actor.is_empty() {
        return WindowContext {
            operator_notice: true,
            participants: BTreeSet::new(),
            topic: None,
        };
    }
    let mut participants = BTreeSet::new();
    participants.insert(actor.to_owned());
    let mut topic = None;
    if let Ok(val) = serde_json::from_str::<Value>(message_json) {
        if let Some(to) = val.get("to").and_then(Value::as_array) {
            for item in to {
                if let Some(p) = item.as_str()
                    && !p.is_empty()
                {
                    participants.insert(p.to_owned());
                }
            }
        }
        if val.get("type").and_then(Value::as_str) == Some("message") {
            topic = val["body"]["topic"]
                .as_str()
                .filter(|t| !t.is_empty())
                .map(str::to_owned);
        }
    }
    WindowContext {
        operator_notice: false,
        participants,
        topic,
    }
}

impl Store {
    /// Highest event sequence strictly above `after_seq` visible to `principal` under current policy.
    /// Returns `Ok(None)` when no authorized new event exists above `after_seq`.
    pub(crate) fn latest_visible_seq_after(
        &self,
        principal: &str,
        can_read: bool,
        after_seq: i64,
    ) -> Result<Option<i64>, ReadError> {
        if !can_read {
            return Err(ReadError::Forbidden);
        }
        if after_seq < 0 {
            return Err(ReadError::InvalidCursor);
        }
        self.with_read(|conn| {
            let visibility = policy(conn).map_err(|_| ReadError::Storage)?.visibility;
            let mut upper = i64::MAX;
            loop {
                let mut stmt = conn
                    .prepare(
                        "SELECT sequence, actor, message_json FROM events
                         WHERE sequence > ?1 AND sequence < ?2
                         ORDER BY sequence DESC LIMIT ?3",
                    )
                    .map_err(|_| ReadError::Storage)?;
                let rows = stmt
                    .query_map(params![after_seq, upper, WATCH_SCAN_BATCH], |row| {
                        Ok((
                            row.get::<_, i64>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                        ))
                    })
                    .map_err(|_| ReadError::Storage)?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|_| ReadError::Storage)?;
                if rows.is_empty() {
                    return Ok(None);
                }
                let mut min_seen = i64::MAX;
                for (seq, actor, message_json) in &rows {
                    if *seq < min_seen {
                        min_seen = *seq;
                    }
                    if visible_to(visibility, principal, actor, message_json) {
                        return Ok(Some(*seq));
                    }
                }
                if rows.len() < usize::try_from(WATCH_SCAN_BATCH).unwrap_or(usize::MAX)
                    || min_seen <= after_seq + 1
                {
                    return Ok(None);
                }
                upper = min_seen;
            }
        })
    }

    /// Open a known `event_id` and a bounded context window in its matching audience/topic.
    /// Absent, expired, and unauthorized events all return `Ok(None)` identically.
    pub(crate) fn event_window(
        &self,
        principal: &str,
        world_id: &str,
        can_read: bool,
        event_id: &str,
        before: usize,
        after: usize,
    ) -> Result<Option<Value>, ReadError> {
        if !can_read {
            return Err(ReadError::Forbidden);
        }
        if event_id.is_empty()
            || event_id.len() > 256
            || event_id.chars().any(char::is_control)
            || before > MAX_WINDOW_SIDE
            || after > MAX_WINDOW_SIDE
        {
            return Err(ReadError::InvalidCursor);
        }
        self.with_read(|conn| {
            let visibility = policy(conn).map_err(|_| ReadError::Storage)?.visibility;
            let row: Option<(i64, String, String, String)> = conn
                .query_row(
                    "SELECT sequence, actor, event_json, message_json FROM events WHERE id = ?1",
                    [event_id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
                .optional()
                .map_err(|_| ReadError::Storage)?;
            let Some((target_seq, target_actor, target_event_json, target_message_json)) = row
            else {
                return Ok(None);
            };
            if !visible_to(visibility, principal, &target_actor, &target_message_json) {
                return Ok(None);
            }
            let target_event: Value =
                serde_json::from_str(&target_event_json).map_err(|_| ReadError::Storage)?;
            let ctx = extract_context(&target_actor, &target_message_json);

            let (mut before_events, has_more_before) =
                scan_side(conn, visibility, principal, &ctx, target_seq, before, true)?;
            before_events.reverse();

            let (after_events, has_more_after) =
                scan_side(conn, visibility, principal, &ctx, target_seq, after, false)?;

            Ok(Some(json!({
                "protocol_version": "0.1-draft",
                "type": "event_window",
                "world": world_id,
                "target_event_id": event_id,
                "outside_systems": "not_granted",
                "before": before_events,
                "target": target_event,
                "after": after_events,
                "has_more_before": has_more_before,
                "has_more_after": has_more_after,
            })))
        })
    }
}

fn scan_side(
    conn: &rusqlite::Connection,
    visibility: crate::Visibility,
    principal: &str,
    ctx: &WindowContext,
    target_seq: i64,
    limit: usize,
    backwards: bool,
) -> Result<(Vec<Value>, bool), ReadError> {
    if limit == 0 {
        // Still check whether any matching neighbor exists to set `has_more_*` accurately.
        return scan_matches(conn, visibility, principal, ctx, target_seq, 0, backwards);
    }
    scan_matches(
        conn, visibility, principal, ctx, target_seq, limit, backwards,
    )
}

fn scan_matches(
    conn: &rusqlite::Connection,
    visibility: crate::Visibility,
    principal: &str,
    ctx: &WindowContext,
    target_seq: i64,
    limit: usize,
    backwards: bool,
) -> Result<(Vec<Value>, bool), ReadError> {
    let sql = if backwards {
        "SELECT actor, event_json, message_json FROM events WHERE sequence < ?1 ORDER BY sequence DESC LIMIT ?2"
    } else {
        "SELECT actor, event_json, message_json FROM events WHERE sequence > ?1 ORDER BY sequence ASC LIMIT ?2"
    };
    let mut stmt = conn.prepare(sql).map_err(|_| ReadError::Storage)?;
    let rows = stmt
        .query_map(params![target_seq, MAX_WINDOW_SCAN], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(|_| ReadError::Storage)?;
    let mut out = Vec::with_capacity(limit);
    let mut has_more = false;
    // Stop at the first extra authorized match, keeping the SQL scan cap for sparse contexts.
    for row in rows {
        let (actor, event_json, message_json) = row.map_err(|_| ReadError::Storage)?;
        if !visible_to(visibility, principal, &actor, &message_json) {
            continue;
        }
        if extract_context(&actor, &message_json) != *ctx {
            continue;
        }
        if out.len() >= limit {
            has_more = true;
            break;
        }
        let val: Value = serde_json::from_str(&event_json).map_err(|_| ReadError::Storage)?;
        out.push(val);
    }
    Ok((out, has_more))
}
