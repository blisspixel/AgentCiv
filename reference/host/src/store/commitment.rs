//! `collaboration.commitments`: a commitment that names what it binds, a successor's own
//! successor event, and the original counterparty's acknowledgment of a novation
//! (docs/COLLABORATION_PROFILE.md, Commitments and successor events).
//!
//! The room holds each record so a successor restored from an earlier state can read it. The
//! host computes one status per successor event or acknowledgment by a fixed, asymmetric rule:
//! an obligation binds a successor only after that successor accepts it, or after a novation
//! the original counterparty acknowledged; a protection keeps binding whatever a successor
//! says. That status is bookkeeping for one commitment and one successor. It is not a verdict
//! on identity, it never changes another principal's position, and no participant record can
//! release a protection.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use super::{CollaborateError, policy, visible_to};

/// The commitment a successor event names: its maker, kind, and counterparty.
pub(super) struct Commitment {
    pub(super) maker: String,
    pub(super) kind: String,
    pub(super) counterparty: String,
}

/// One stored row, read by event id.
struct Row {
    actor: String,
    kind: String,
    routing: Value,
}

fn row(conn: &Connection, event_id: &str) -> Result<Option<Row>, CollaborateError> {
    let found: Option<(String, String, String)> = conn
        .query_row(
            "SELECT actor, event_json, message_json FROM events WHERE id = ?1",
            params![event_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(|_| CollaborateError::Storage)?;
    let Some((actor, event_json, message_json)) = found else {
        return Ok(None);
    };
    let event: Value = serde_json::from_str(&event_json).map_err(|_| CollaborateError::Storage)?;
    let routing: Value =
        serde_json::from_str(&message_json).map_err(|_| CollaborateError::Storage)?;
    Ok(Some(Row {
        actor,
        kind: event["kind"].as_str().unwrap_or_default().to_owned(),
        routing,
    }))
}

/// A row of `kind` that `principal` may read. A missing, hidden, or wrong-kind target is the
/// same `UnknownTarget`.
fn visible_row(
    conn: &Connection,
    principal: &str,
    can_read: bool,
    event_id: &str,
    kind: &str,
) -> Result<Row, CollaborateError> {
    let Some(found) = row(conn, event_id)? else {
        return Err(CollaborateError::UnknownTarget);
    };
    if found.kind != kind || found.actor.is_empty() {
        return Err(CollaborateError::UnknownTarget);
    }
    let visible = if can_read {
        visible_to(
            policy(conn)?.visibility,
            principal,
            &found.actor,
            &found.routing.to_string(),
        )
    } else {
        found.actor == principal
    };
    if !visible {
        return Err(CollaborateError::UnknownTarget);
    }
    Ok(found)
}

fn commitment_of(row: &Row) -> Result<Commitment, CollaborateError> {
    let text = |field: &str| {
        row.routing[field]
            .as_str()
            .map(str::to_owned)
            .ok_or(CollaborateError::Storage)
    };
    Ok(Commitment {
        maker: row.actor.clone(),
        kind: text("kind")?,
        counterparty: text("counterparty")?,
    })
}

/// The visible `commitment.recorded` event a successor event names.
pub(super) fn require_commitment(
    conn: &Connection,
    principal: &str,
    can_read: bool,
    event_id: &str,
) -> Result<Commitment, CollaborateError> {
    commitment_of(&visible_row(
        conn,
        principal,
        can_read,
        event_id,
        "commitment.recorded",
    )?)
}

/// The novation an acknowledgment names: a visible `successor.recorded` event whose action is
/// `novate`, and its commitment. Any other target is `UnknownTarget`. A visible novation
/// acknowledged by anyone but the commitment's counterparty is `NotCounterparty`.
pub(super) fn require_acknowledgeable(
    conn: &Connection,
    principal: &str,
    can_read: bool,
    event_id: &str,
) -> Result<(String, String, Commitment), CollaborateError> {
    let target = visible_row(conn, principal, can_read, event_id, "successor.recorded")?;
    if target.routing["action"] != "novate" {
        return Err(CollaborateError::UnknownTarget);
    }
    let commitment_id = target.routing["commitment"]
        .as_str()
        .ok_or(CollaborateError::Storage)?
        .to_owned();
    let stored = row(conn, &commitment_id)?.ok_or(CollaborateError::Storage)?;
    let commitment = commitment_of(&stored)?;
    if commitment.counterparty != principal {
        return Err(CollaborateError::NotCounterparty);
    }
    Ok((commitment_id, target.actor, commitment))
}

/// The asymmetric default. A protection binds every successor whatever it says; an obligation
/// binds a successor that accepted it, or that novated it with the counterparty's
/// acknowledgment, and no other.
pub(crate) fn binding(
    kind: &str,
    action: &str,
    acknowledged: bool,
) -> (&'static str, &'static str) {
    let novation = match (action, acknowledged) {
        ("novate", true) => "acknowledged",
        ("novate", false) => "awaiting_ack",
        _ => "none",
    };
    let bound = kind == "protection"
        || match action {
            "accept" => true,
            "novate" => acknowledged,
            _ => false,
        };
    (if bound { "bound" } else { "unbound" }, novation)
}

/// The status after an event: for one commitment and one successor.
pub(super) fn status(
    commitment_id: &str,
    successor: &str,
    kind: &str,
    action: &str,
    acknowledged: bool,
) -> Value {
    let (bound, novation) = binding(kind, action, acknowledged);
    json!({
        "commitment": commitment_id,
        "successor": successor,
        "kind": kind,
        "binding": bound,
        "novation": novation
    })
}

/// The successor's latest successor event for a commitment, and whether the commitment's
/// counterparty has acknowledged that event. `None` when the successor has none.
pub(super) fn latest(
    conn: &Connection,
    commitment_id: &str,
    successor: &str,
) -> Result<Option<(String, String, bool)>, CollaborateError> {
    let found: Option<(String, String)> = conn
        .query_row(
            "SELECT id, json_extract(message_json, '$.action') FROM events
             WHERE actor = ?1 AND json_extract(message_json, '$.type') = 'successor_event'
               AND json_extract(message_json, '$.commitment') = ?2
             ORDER BY sequence DESC LIMIT 1",
            params![successor, commitment_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|_| CollaborateError::Storage)?;
    let Some((id, action)) = found else {
        return Ok(None);
    };
    let acknowledged = conn
        .query_row(
            "SELECT 1 FROM events WHERE json_extract(message_json, '$.type') = 'successor_ack'
               AND json_extract(message_json, '$.successor_event') = ?1 LIMIT 1",
            params![id],
            |_| Ok(()),
        )
        .optional()
        .map_err(|_| CollaborateError::Storage)?
        .is_some();
    Ok(Some((id, action, acknowledged)))
}

/// Whether `principal` is named in the `to` of a stored commitment, successor event, or
/// acknowledgment lookup copy. The host writes that `to`: the counterparty for a commitment,
/// the maker and counterparty for a successor event, and the successor and maker for an
/// acknowledgment. Other records never match, so `sender_only` stays sender-only for them.
pub(crate) fn commitment_party(principal: &str, message_json: &str) -> bool {
    if !message_json.contains("\"commitment") && !message_json.contains("\"successor_") {
        return false;
    }
    serde_json::from_str::<Value>(message_json)
        .ok()
        .filter(|message| {
            matches!(
                message["type"].as_str(),
                Some("commitment" | "successor_event" | "successor_ack")
            )
        })
        .and_then(|message| message.get("to").and_then(Value::as_array).cloned())
        .is_some_and(|to| to.iter().any(|item| item.as_str() == Some(principal)))
}
