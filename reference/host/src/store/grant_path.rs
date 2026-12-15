//! `collaboration.grant_paths`: per-activity grant paths fixed in advance in shared room history,
//! with criteria-pinned reviews and visible `review_not_held` records (docs/COLLABORATION_PROFILE.md,
//! Grant paths fixed in advance).
//!
//! Neither publishing a grant path nor recording a review (including `eligible` or
//! `review_not_held`) creates authority automatically. Every `grant_path.recorded` and
//! `grant_path_review.recorded` event carries `authority: "none_created"` and
//! `decision: "requires_fresh_human_act"`.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{CollaborateError, policy, visible_to};

/// The target `grant_path.recorded` row a `grant_path_review` names.
pub(super) struct GrantPathTarget {
    pub(super) activity: String,
    pub(super) grantor: String,
    pub(super) criteria_sha256: String,
    pub(super) notice_to: Vec<String>,
}

struct Row {
    actor: String,
    kind: String,
    routing: Value,
    status_criteria_sha256: String,
}

/// Deterministic SHA-256 over canonical compact sorted-key ASCII JSON of `criteria`.
/// Each criterion object carries exactly `check`, `checker`, and positive integer `min`,
/// and no two criteria may repeat the same `check`.
pub(crate) fn criteria_sha256(criteria: &Value) -> Option<String> {
    let items = criteria.as_array()?;
    if items.is_empty() {
        return None;
    }
    let mut seen = std::collections::HashSet::with_capacity(items.len());
    let mut parts = Vec::with_capacity(items.len());
    for item in items {
        let obj = item.as_object()?;
        let check = obj.get("check")?.as_str()?;
        if !seen.insert(check) {
            return None;
        }
        let checker = obj.get("checker")?.as_str()?;
        let min_val = obj.get("min")?;
        let min = min_val.as_u64().or_else(|| {
            min_val
                .as_f64()
                .filter(|f| f.is_finite() && f.fract() == 0.0 && *f >= 1.0 && *f <= 1_000_000.0)
                .map(|f| f as u64)
        })?;
        let check_json = serde_json::to_string(check).ok()?;
        let checker_json = serde_json::to_string(checker).ok()?;
        parts.push(format!(
            "{{\"check\":{check_json},\"checker\":{checker_json},\"min\":{min}}}"
        ));
    }
    let canonical = format!("[{}]", parts.join(","));
    let digest = Sha256::digest(canonical.as_bytes());
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{byte:02x}");
    }
    Some(out)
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
    let status_criteria_sha256 = event["body"]["status"]["criteria_sha256"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    Ok(Some(Row {
        actor,
        kind: event["kind"].as_str().unwrap_or_default().to_owned(),
        routing,
        status_criteria_sha256,
    }))
}

fn visible_row(
    conn: &Connection,
    principal: &str,
    can_read: bool,
    event_id: &str,
) -> Result<Row, CollaborateError> {
    let Some(found) = row(conn, event_id)? else {
        return Err(CollaborateError::UnknownTarget);
    };
    if found.kind != "grant_path.recorded" || found.actor.is_empty() {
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

fn target_of(row: &Row) -> Result<GrantPathTarget, CollaborateError> {
    let text = |field: &str| {
        row.routing[field]
            .as_str()
            .map(str::to_owned)
            .ok_or(CollaborateError::Storage)
    };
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
    if row.status_criteria_sha256.len() != 64 {
        return Err(CollaborateError::Storage);
    }
    Ok(GrantPathTarget {
        activity: text("activity")?,
        grantor: text("grantor")?,
        criteria_sha256: row.status_criteria_sha256.clone(),
        notice_to,
    })
}

/// The visible `grant_path.recorded` event a `grant_path_review` names.
///
/// Validation order after visibility and kind (`UnknownTarget`):
/// 1. For outcomes other than `review_not_held`, only the path's `grantor` may submit
///    (`NotGrantor` -> `403 forbidden`). Any permitted reader may record `review_not_held`.
/// 2. `subject` must not equal `grantor` (`InvalidPathReview` -> `422 invalid_record`,
///    never self-issued).
/// 3. `criteria_sha256` must match the target path's host-computed `status.criteria_sha256`
///    (`InvalidPathReview` -> `422 invalid_record`, criteria fixed in advance).
pub(super) fn require_reviewable(
    conn: &Connection,
    principal: &str,
    can_read: bool,
    event_id: &str,
    criteria_digest: &str,
    subject: &str,
    outcome: &str,
) -> Result<GrantPathTarget, CollaborateError> {
    let found = visible_row(conn, principal, can_read, event_id)?;
    let target = target_of(&found)?;
    if outcome != "review_not_held" && target.grantor != principal {
        return Err(CollaborateError::NotGrantor);
    }
    if subject == target.grantor {
        return Err(CollaborateError::InvalidPathReview);
    }
    if criteria_digest != target.criteria_sha256 {
        return Err(CollaborateError::InvalidPathReview);
    }
    Ok(target)
}

/// Status stored beside `grant_path` on `grant_path.recorded`. `grant_path` is filled with the
/// newly assigned event id inside `insert_collaboration_routed`.
pub(super) fn status_for_path(activity: &str, criteria_digest: &str) -> Value {
    json!({
        "grant_path": "",
        "activity": activity,
        "criteria_sha256": criteria_digest,
        "binds_successors": true,
        "outcome": Value::Null,
        "authority": "none_created",
        "decision": "requires_fresh_human_act"
    })
}

/// Status stored beside `grant_path_review` on `grant_path_review.recorded`.
pub(super) fn status_for_review(
    grant_path_id: &str,
    target: &GrantPathTarget,
    outcome: &str,
) -> Value {
    json!({
        "grant_path": grant_path_id,
        "activity": target.activity,
        "criteria_sha256": target.criteria_sha256,
        "binds_successors": true,
        "outcome": outcome,
        "authority": "none_created",
        "decision": "requires_fresh_human_act"
    })
}

/// Whether `principal` is named in the host-written lookup `to` of a stored `grant_path` or
/// `grant_path_review` record. Other records never match, so `sender_only` stays sender-only for them.
pub(crate) fn grant_path_party(principal: &str, message_json: &str) -> bool {
    if !message_json.contains("\"grant_path") {
        return false;
    }
    serde_json::from_str::<Value>(message_json)
        .ok()
        .filter(|message| {
            matches!(
                message["type"].as_str(),
                Some("grant_path" | "grant_path_review")
            )
        })
        .and_then(|message| message.get("to").and_then(Value::as_array).cloned())
        .is_some_and(|to| to.iter().any(|item| item.as_str() == Some(principal)))
}
