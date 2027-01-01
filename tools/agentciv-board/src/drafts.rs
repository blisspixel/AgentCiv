//! Local conversation drafts. The account state is already scoped to origin,
//! world and principal. Never park approval, request bytes or a delivery attempt.
use crate::post::{Draft, DraftInput, build_draft};
use crate::session::Session;
use crate::state::Pending;
use crate::text::{plain, shorten};
use crate::{Result, refuse};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

fn normalized_readers(to: &[String]) -> Vec<String> {
    let mut readers = to.to_vec();
    readers.sort();
    readers.dedup();
    readers
}

pub(crate) fn key(to: &[String], room: Option<&str>, parent: Option<&str>) -> String {
    let readers = normalized_readers(to);
    match parent {
        None => tag(&json!([readers, room])),
        Some(id) => tag(&json!([readers, room, id])),
    }
}

pub(crate) fn slot_for_draft(d: &Draft) -> String {
    key_with_room_id(
        &d.to,
        d.room.as_deref(),
        d.room_id.as_deref(),
        d.re.as_deref(),
    )
}

fn key_with_room_id(
    to: &[String],
    room: Option<&str>,
    room_id: Option<&str>,
    parent: Option<&str>,
) -> String {
    match room_id {
        Some(rid) => tag(&json!([normalized_readers(to), room, rid, parent])),
        None => key(to, room, parent),
    }
}

fn tag(value: &Value) -> String {
    let data = value.to_string();
    Sha256::digest(data)
        .iter()
        .take(12)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

// The conversation stays stable as the words change. A menu choice does not.
// An old list must never discard the replacement draft.
fn choice(s: &Session, d: &DraftInput) -> String {
    tag(&json!([
        s.client.origin,
        s.client.world,
        s.client.principal,
        d
    ]))
}

fn slot(d: &DraftInput) -> String {
    key_with_room_id(
        &d.to,
        d.room.as_deref(),
        d.room_id.as_deref(),
        d.re.as_deref(),
    )
}

// Versions before threaded drafts used the same slot for replies and notes.
// Only convert an exact old key. Never trust the parent to change the audience.
pub(crate) fn upgrade_replies(state: &mut crate::state::State) -> Result<()> {
    for (old, input) in std::mem::take(&mut state.drafts) {
        if (input.room_id.is_none() && old != key(&input.to, input.room.as_deref(), None))
            || state.drafts.insert(slot(&input), input).is_some()
        {
            return Err(missing());
        }
    }
    Ok(())
}

fn missing() -> crate::BoardError {
    refuse(
        "draft_changed",
        "The local draft is unavailable or changed. List drafts again. Nothing was sent.",
    )
}

pub(crate) fn locked() -> crate::BoardError {
    refuse(
        "earlier_post_uncertain",
        "Check the earlier delivery before changing previews. Nothing was sent.",
    )
}

fn checked(s: &Session, d: DraftInput) -> Result<DraftInput> {
    if d.room_id.is_some() && d.to.is_empty() {
        return Ok(d);
    }
    let exact = build_draft(s, &d)?;
    if d.everyone || d.to != exact.to {
        return Err(missing());
    }
    Ok(d)
}

// Read the prepared body rather than display text, which expands tabs.
// This also imports an older client's single pending preview without rewriting it.
fn active(s: &Session, p: &Pending) -> Result<DraftInput> {
    let v: Value = serde_json::from_str(&p.request_utf8).map_err(|_| missing())?;
    if v["id"] != p.id
        || v["from"] != s.client.principal
        || v["world"] != s.client.world
        || v["type"] != "message"
    {
        return Err(missing());
    }
    checked(
        s,
        DraftInput {
            text: v["body"]["text"].as_str().ok_or_else(missing)?.into(),
            to: serde_json::from_value(v["to"].clone()).map_err(|_| missing())?,
            room: v["body"]["topic"].as_str().map(String::from),
            room_id: v["body"]["room_id"].as_str().map(String::from),
            re: v["body"]["re"].as_str().map(String::from),
            everyone: false,
            if_unchanged: p.condition.is_some(),
        },
    )
}

#[derive(Clone, Debug, Serialize)]
pub struct Summary {
    pub id: String,
    pub readers: Vec<String>,
    pub topic: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
    pub parent: Option<String>,
    pub excerpt: String,
    pub active: bool,
}

pub fn list(s: &Session) -> Result<Vec<Summary>> {
    list_with_file_labels(s, false)
}

/// For a file-enabled view, label only complete, valid offers. Never parse
/// a shortened excerpt or change the stored draft, ID or CLI output.
pub fn list_with_file_labels(s: &Session, show_files: bool) -> Result<Vec<Summary>> {
    let mut rows = vec![];
    let mut add = |d: DraftInput, active| {
        let text = if show_files && let Some(file) = crate::attachments::Offer::parse(&d.text) {
            format!("File offer   {}   {} bytes", file.name, file.bytes)
        } else {
            d.text.replace(['\n', '\t'], " ")
        };
        rows.push(Summary {
            id: choice(s, &d),
            readers: d.to,
            topic: d.room,
            room_id: d.room_id,
            parent: d.re,
            excerpt: shorten(&plain(&text, false), 72),
            active,
        });
    };
    if let Some(p) = &s.state.pending
        && p.status == "draft"
    {
        let d = active(s, p)?;
        add(d, true);
    }
    for (id, d) in &s.state.drafts {
        if slot(d) != *id {
            return Err(missing());
        }
        add(checked(s, d.clone())?, false);
    }
    Ok(rows)
}

fn lookup(s: &Session, id: &str) -> Result<(DraftInput, bool)> {
    if let Some(p) = &s.state.pending
        && p.status == "draft"
    {
        let d = active(s, p)?;
        if choice(s, &d) == id {
            return Ok((d, true));
        }
    }
    for (key, d) in &s.state.drafts {
        if choice(s, d) == id && *key == slot(d) {
            return Ok((checked(s, d.clone())?, false));
        }
    }
    Err(missing())
}

// Move only unsent material. An unresolved send stays in place, even when
// editing a different conversation. Persist changes together with the preview.
pub(crate) fn select(s: &mut Session, d: &Draft) -> Result<()> {
    let id = slot_for_draft(d);
    if let Some(p) = &s.state.pending {
        if p.status != "draft" {
            return Err(locked());
        }
        let prior = active(s, p)?;
        let previous = slot(&prior);
        if previous != id {
            s.state.drafts.insert(previous, prior);
        }
    }
    s.state.drafts.remove(&id);
    Ok(())
}

/// Save without contacting a host. An expanded audience never becomes --all again.
pub fn save(s: &mut Session, input: &DraftInput) -> Result<()> {
    let d = build_draft(s, input)?;
    let saved = DraftInput {
        everyone: false,
        to: d.to,
        ..input.clone()
    };
    let id = slot(&saved);
    if let Some(p) = &s.state.pending
        && slot(&active(s, p)?) == id
    {
        if p.status != "draft" {
            return Err(locked());
        }
        s.state.pending = None;
    }
    s.state.drafts.insert(id, saved);
    s.state.save()
}

/// Return editable words only. Invalidate the selected approval before returning.
pub fn edit(s: &mut Session, id: &str) -> Result<DraftInput> {
    let (item, active) = lookup(s, id)?;
    if active {
        save(s, &item)?
    }
    Ok(item)
}

pub fn discard(s: &mut Session, id: &str) -> Result<()> {
    let (item, active) = lookup(s, id)?;
    if active {
        s.state.pending = None;
    } else {
        s.state.drafts.remove(&slot(&item));
    }
    s.state.save()
}

pub fn command(s: &mut Session, args: &[String]) -> Result<Value> {
    let mut v = s.base("drafts");
    v["sent"] = json!(false);
    match args {
        [] => {
            let entries = list(s)?;
            let mut next_steps = Vec::new();
            let unresolved = s
                .state
                .pending
                .as_ref()
                .is_some_and(|p| p.status != "draft");
            if unresolved {
                next_steps.extend(crate::post::uncertain_next_steps()?);
            }
            for item in entries.iter().take(10) {
                let id = item.id.clone();
                next_steps.push(crate::commands::build_next(
                    "drafts",
                    vec!["drafts".to_owned(), "resume".to_owned(), id.clone()],
                    "open a fresh preview for this saved draft",
                )?);
                next_steps.push(crate::commands::build_next(
                    "drafts",
                    vec!["drafts".to_owned(), "discard".to_owned(), id],
                    "discard this saved draft",
                )?);
            }
            v["drafts"] = json!(entries);
            v["next"] = json!(next_steps);
            v["delivery_unresolved"] = json!(unresolved);
        }
        [op, id] if op == "resume" => {
            let (d, _) = lookup(s, id)?;
            let draft = crate::post::resolve_room_draft(s, &d)?;
            return crate::post::review_again(s, &draft);
        }
        [op, id] if op == "discard" => {
            discard(s, id)?;
            v["outcome"] = json!("discarded");
            v["message"] = json!("Dropped this local draft. Nothing was sent.");
        }
        _ => {
            return Err(refuse(
                "usage",
                "Use drafts, drafts resume ID or drafts discard ID.",
            ));
        }
    }
    Ok(v)
}
