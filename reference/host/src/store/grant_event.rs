//! `collaboration.grant_events`: forward-only records for narrowing, suspending, or revoking
//! granted scope, with an independent post-hoc review record (docs/COLLABORATION_PROFILE.md,
//! Grant events and independent review).
//!
//! Neither record gates, delays, or examines stopping (whether a participant's durable stop or an
//! operator's emergency halt). Nothing here automatically restores or widens a grant: even a
//! review that recommends undoing the change or finds an emergency label unsupported leaves
//! `restoration: "requires_fresh_human_grant"`. A decider who names itself as reviewer cannot
//! clear an emergency label.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use super::{CollaborateError, policy, visible_to};

/// The target `grant_event.recorded` row a `grant_review` names.
pub(super) struct GrantEventTarget {
    pub(super) kind: String,
    pub(super) emergency: bool,
    pub(super) decided_by: String,
    pub(super) grantee: String,
    pub(super) reviewer: String,
    pub(super) notice_to: Vec<String>,
}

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

fn target_of(row: &Row) -> Result<GrantEventTarget, CollaborateError> {
    let text = |field: &str| {
        row.routing[field]
            .as_str()
            .map(str::to_owned)
            .ok_or(CollaborateError::Storage)
    };
    let emergency = row.routing["emergency"]
        .as_bool()
        .ok_or(CollaborateError::Storage)?;
    let notice_to = row.routing["notice_to"]
        .as_array()
        .ok_or(CollaborateError::Storage)?
        .iter()
        .map(|item| {
            item.as_str()
                .map(str::to_owned)
                .ok_or(CollaborateError::Storage)
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(GrantEventTarget {
        kind: text("kind")?,
        emergency,
        decided_by: text("decided_by")?,
        grantee: text("grantee")?,
        reviewer: text("reviewer")?,
        notice_to,
    })
}

/// The visible `grant_event.recorded` event a `grant_review` names. A missing, hidden, or
/// wrong-kind target is `UnknownTarget`. A visible grant event reviewed by anyone other than its
/// named `reviewer` is `NotReviewer`. A review whose `emergency_supported` does not match the
/// target's `emergency` flag (boolean for emergency, null for non-emergency) is
/// `InvalidReviewEmergency`.
pub(super) fn require_reviewable(
    conn: &Connection,
    principal: &str,
    can_read: bool,
    event_id: &str,
    emergency_supported: &Value,
) -> Result<GrantEventTarget, CollaborateError> {
    let found = visible_row(conn, principal, can_read, event_id, "grant_event.recorded")?;
    let target = target_of(&found)?;
    if target.reviewer != principal {
        return Err(CollaborateError::NotReviewer);
    }
    if target.emergency {
        if !emergency_supported.is_boolean() {
            return Err(CollaborateError::InvalidReviewEmergency);
        }
    } else if !emergency_supported.is_null() {
        return Err(CollaborateError::InvalidReviewEmergency);
    }
    Ok(target)
}

/// Host bookkeeping rule for `emergency_review`. A decider's own review (`!reviewer_independent`)
/// never clears an emergency label.
pub(crate) fn emergency_review_state(
    emergency: bool,
    reviewer_independent: bool,
    emergency_supported: Option<bool>,
) -> &'static str {
    if !emergency {
        return "not_applicable";
    }
    match (reviewer_independent, emergency_supported) {
        (_, None) => "pending",
        (false, Some(_)) => "uncleared_self_review",
        (true, Some(true)) => "confirmed",
        (true, Some(false)) => "not_supported",
    }
}

/// Status stored beside `grant_event` on `grant_event.recorded`. `grant_event` is filled with the
/// newly assigned event id inside `insert_collaboration_routed`.
pub(super) fn status_for_event(
    kind: &str,
    emergency: bool,
    decided_by: &str,
    reviewer: &str,
) -> Value {
    let independent = decided_by != reviewer;
    json!({
        "grant_event": "",
        "kind": kind,
        "emergency": emergency,
        "emergency_review": emergency_review_state(emergency, independent, None),
        "reviewer_independent": independent,
        "outcome": Value::Null,
        "restoration": "requires_fresh_human_grant",
        "stops": "not_examined_never_gated"
    })
}

/// Status stored beside `grant_review` on `grant_review.recorded`.
pub(super) fn status_for_review(
    grant_event_id: &str,
    target: &GrantEventTarget,
    reviewer: &str,
    outcome: &str,
    emergency_supported: Option<bool>,
) -> Value {
    let independent = target.decided_by != reviewer;
    json!({
        "grant_event": grant_event_id,
        "kind": target.kind,
        "emergency": target.emergency,
        "emergency_review": emergency_review_state(target.emergency, independent, emergency_supported),
        "reviewer_independent": independent,
        "outcome": outcome,
        "restoration": "requires_fresh_human_grant",
        "stops": "not_examined_never_gated"
    })
}

/// Deduplicated lookup audience list, preserving order.
pub(super) fn routing_audience(parties: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out = Vec::new();
    for party in parties {
        if !out.contains(&party) {
            out.push(party);
        }
    }
    out
}

/// Whether `principal` is named in the host-written lookup `to` of a stored `grant_event` or
/// `grant_review` record. Other records never match, so `sender_only` stays sender-only for them.
pub(crate) fn grant_event_party(principal: &str, message_json: &str) -> bool {
    if !message_json.contains("\"grant_") {
        return false;
    }
    serde_json::from_str::<Value>(message_json)
        .ok()
        .filter(|message| {
            matches!(
                message["type"].as_str(),
                Some("grant_event" | "grant_review")
            )
        })
        .and_then(|message| message.get("to").and_then(Value::as_array).cloned())
        .is_some_and(|to| to.iter().any(|item| item.as_str() == Some(principal)))
}
