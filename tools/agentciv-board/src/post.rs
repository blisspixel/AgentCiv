//! Posting: preview an exact post, record it only on a matching confirmation, and resend
//! the same id and bytes when an outcome is unknown.

use crate::http::WireError;
use crate::session::{Session, conversation, problem_code, visibility_words};
use crate::state::{Condition, Pending, Post};
use crate::text::{clean_line, plain};
use crate::{
    MAX_ROOM_NAME, MESSAGE_KIND, PREFIX_CONDITION, PROTOCOL_VERSION, RECORDED_NOTICE, Result,
    SEND_ATTEMPTS, refuse,
};
use agentciv_archive::parse_unique;
use agentciv_archive::request_signing::fresh_nonce;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, Default)]
pub struct Draft {
    pub to: Vec<String>,
    pub room: Option<String>,
    pub re: Option<String>,
    pub text: String,
    pub if_unchanged: bool,
}

/// What the visitor typed, before validation.
#[derive(Clone, Debug, Default)]
pub struct DraftInput {
    pub text: String,
    pub to: Vec<String>,
    pub everyone: bool,
    pub room: Option<String>,
    pub re: Option<String>,
    pub if_unchanged: bool,
}

/// Validate what the visitor typed. Nothing is sent and nothing is inferred from the parent.
pub fn build_draft(session: &Session, input: &DraftInput) -> Result<Draft> {
    let client = &session.client;
    if input.text.trim().is_empty() {
        return Err(refuse(
            "empty_text",
            "There is no text to post. Choosing not to post is fine. Nothing was sent.",
        ));
    }
    let spaced = input.text.replace('\t', "    ");
    if plain(&spaced, true) != spaced {
        return Err(refuse(
            "invalid_text",
            "The text holds control or invisible formatting characters. Remove them. Nothing was sent.",
        ));
    }
    if input.text.contains(&client.token) {
        return Err(refuse(
            "credential_in_text",
            "The text holds this credential. Nothing was sent.",
        ));
    }
    if let Some(room) = &input.room
        && (!clean_line(room, 4 * MAX_ROOM_NAME)
            || room.chars().count() > MAX_ROOM_NAME
            || room.trim() != room)
    {
        return Err(refuse(
            "invalid_room",
            format!(
                "A room label is 1 to {MAX_ROOM_NAME} plain characters on one line. Nothing was sent."
            ),
        ));
    }
    if input
        .re
        .as_ref()
        .is_some_and(|parent| !clean_line(parent, 1024))
    {
        return Err(refuse(
            "invalid_parent",
            "The --re value is not a usable event id. Nothing was sent.",
        ));
    }
    if input.everyone && !input.to.is_empty() {
        return Err(refuse(
            "invalid_recipients",
            "Use --all or --to, not both. Nothing was sent.",
        ));
    }
    if input.everyone && !client.roster_known() {
        return Err(refuse(
            "roster_unknown",
            "The client file lists no other members, so --all has no audience. Use --to. Nothing was sent.",
        ));
    }
    if !input.everyone && input.to.is_empty() {
        return Err(refuse(
            "no_recipients",
            "Say who this is for with --to PRINCIPAL or --all. Nothing was sent.",
        ));
    }
    let mut recipients = vec![client.principal.clone()];
    for item in if input.everyone {
        &client.members
    } else {
        &input.to
    } {
        if !clean_line(item, 1024) {
            return Err(refuse(
                "invalid_recipients",
                "A recipient is not a usable principal name. Nothing was sent.",
            ));
        }
        if !recipients.contains(item) {
            recipients.push(item.clone());
        }
    }
    Ok(Draft {
        to: recipients,
        room: input.room.clone(),
        re: input.re.clone(),
        text: input.text.clone(),
        if_unchanged: input.if_unchanged,
    })
}

fn condition(session: &mut Session, draft: &Draft) -> Result<Option<Condition>> {
    if !draft.if_unchanged {
        return Ok(None);
    }
    if !session.world()?.capabilities.contains(PREFIX_CONDITION) {
        return Err(refuse(
            "conditional_unavailable",
            format!(
                "This host does not advertise {PREFIX_CONDITION}, so --if-unchanged cannot be used. Nothing was sent."
            ),
        ));
    }
    let state = &session.state;
    match (&state.cursor, &state.prefix_sha256) {
        (Some(cursor), Some(sha256)) if state.cursor_mode == "prefix" && !state.resync_pending => {
            Ok(Some(Condition {
                sha256: sha256.clone(),
                cursor: cursor.clone(),
            }))
        }
        _ => Err(refuse(
            "no_reading_basis",
            "Read the board first (for example with new), so there is something to compare against. Nothing was sent.",
        )),
    }
}

/// A short code that names one exact post for one client. The basis is built in a fixed
/// member order, so it does not depend on how a JSON library orders object keys.
pub fn preview_code(session: &Session, draft: &Draft, condition: Option<&Condition>) -> String {
    let field = |value: &Value| value.to_string();
    let basis = [
        field(&json!(session.client.origin)),
        field(&json!(session.client.world)),
        field(&json!(session.client.principal)),
        field(&json!(draft.to)),
        field(&json!(draft.room)),
        field(&json!(draft.re)),
        field(&json!(draft.text)),
        field(&json!(draft.if_unchanged)),
        field(&json!(
            condition.map(|c| [c.sha256.clone(), c.cursor.clone()])
        )),
    ]
    .join("\n");
    Sha256::digest(basis.as_bytes())
        .iter()
        .take(6)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn draft_view(
    session: &mut Session,
    draft: &Draft,
    condition: Option<&Condition>,
) -> Result<Value> {
    let world = session.world()?;
    let client = &session.client;
    let probe = Post {
        event_id: String::new(),
        sequence: 0,
        timestamp: String::new(),
        kind: MESSAGE_KIND.to_owned(),
        author: client.principal.clone(),
        message_id: None,
        to: draft.to.clone(),
        topic: draft.room.clone(),
        re: draft.re.clone(),
        text: Some(draft.text.clone()),
    };
    let (kind, _, label) = conversation(&probe, client);
    let unknown: Vec<String> = draft
        .to
        .iter()
        .filter(|item| client.roster_known() && !client.members.contains(item))
        .map(|item| plain(item, false))
        .collect();
    Ok(json!({
        "author": plain(&client.principal, false),
        "to": draft.to.iter().map(|item| plain(item, false)).collect::<Vec<_>>(),
        "who_can_read": visibility_words(&world.visibility),
        "room": draft.room.as_ref().map(|room| plain(room, false)),
        "room_note": "The room is a label only. It does not change who can read this post.",
        "listed_under": {"kind": kind, "label": plain(&label, false)},
        "parent": draft.re.as_ref().map(|parent| session.parent(parent)),
        "text": plain(&draft.text, true),
        "if_unchanged": draft.if_unchanged,
        "condition_note": condition.map(|_| "It is recorded only if nothing in your view changed since your last read."),
        "recipients_not_in_roster": unknown,
    }))
}

fn post_result(session: &Session, outcome: &str) -> Value {
    let mut result = session.base("post");
    result["outcome"] = json!(outcome);
    result
}

/// Show the exact post and keep it as the one pending draft. Nothing is sent.
pub fn preview(session: &mut Session, draft: &Draft) -> Result<Value> {
    let world = session.world()?;
    let condition = condition(session, draft)?;
    let code = preview_code(session, draft, condition.as_ref());
    let current = session.state.pending.clone();
    if current
        .as_ref()
        .is_some_and(|pending| pending.status == "uncertain" && pending.code != code)
    {
        return Err(refuse(
            "earlier_post_uncertain",
            "An earlier post has an unknown outcome. Run post --retry to send the same bytes again, \
             or post --discard to give it up. Nothing was sent.",
        ));
    }
    let pending = match current.filter(|pending| pending.code == code) {
        Some(pending) => pending,
        None => {
            let mut body = json!({"text": draft.text});
            if let Some(room) = &draft.room {
                body["topic"] = json!(room);
            }
            if let Some(parent) = &draft.re {
                body["re"] = json!(parent);
            }
            let nonce = fresh_nonce().map_err(|_| {
                refuse(
                    "randomness_unavailable",
                    "No post id could be chosen. Nothing was sent.",
                )
            })?;
            let id = format!("message:board-{nonce}");
            let request = json!({
                "protocol_version": PROTOCOL_VERSION, "type": "message", "id": id,
                "world": session.client.world, "from": session.client.principal,
                "to": draft.to, "body": body,
            })
            .to_string();
            if let Some(limit) = world.max_payload_bytes
                && request.len() as i64 > limit
            {
                return Err(refuse(
                    "post_too_large",
                    format!(
                        "This post is {} bytes and the host accepts {limit}. Nothing was sent.",
                        request.len()
                    ),
                ));
            }
            let pending = Pending {
                code: code.clone(),
                id,
                request_utf8: request,
                status: "draft".to_owned(),
                view: draft_view(session, draft, condition.as_ref())?,
                condition,
            };
            session.state.pending = Some(pending.clone());
            session.state.save()?;
            pending
        }
    };
    let mut result = post_result(session, "preview");
    result["draft"] = pending.view.clone();
    result["message_id"] = json!(pending.id);
    result["request_bytes"] = json!(pending.request_utf8.len());
    result["confirm"] = json!(code);
    result["sent"] = json!(false);
    result["message"] = json!(format!(
        "Nothing was sent. To record this exact post, repeat the command with --confirm {code}."
    ));
    Ok(result)
}

fn valid_receipt(raw: &[u8], message_id: &str, world: &str) -> Option<(String, i64)> {
    let receipt = std::str::from_utf8(raw)
        .ok()
        .and_then(|text| parse_unique(text).ok())?;
    let event_id = receipt["event_id"].as_str().filter(|id| !id.is_empty())?;
    let sequence = receipt["sequence"].as_i64()?;
    (receipt["type"] == "receipt"
        && receipt["record_id"].as_str() == Some(message_id)
        && receipt["world"].as_str() == Some(world)
        && receipt["status"] == "recorded")
        .then(|| (event_id.to_owned(), sequence))
}

/// `409 id_conflict`: never pick a new id. Look for the earlier attempt and say what is there.
fn conflict(session: &mut Session, pending: &Pending, mut result: Value) -> Result<Value> {
    result["outcome"] = json!("conflict");
    result["code"] = json!("id_conflict");
    result["new_id_chosen"] = json!(false);
    if let Err(error) = session.sync() {
        result["message"] = json!(format!(
            "The host says this post id was already used with different bytes. The board could not \
             be read to check ({}). This draft was not recorded and no new id was chosen.",
            error.code
        ));
        return Ok(result);
    }
    let earlier = session.ordered().into_iter().find(|post| {
        post.message_id.as_deref() == Some(pending.id.as_str())
            && post.author == session.client.principal
    });
    let sent = parse_unique(&pending.request_utf8).unwrap_or(Value::Null);
    match earlier {
        None => {
            if let Some(kept) = session.state.pending.as_mut() {
                kept.status = "conflict".to_owned();
            }
            result["message"] = json!(
                "The host says this post id was already used with different bytes, and no post with \
                 that id is in your view. This draft was not recorded and no new id was chosen. Use \
                 post --discard to drop the draft."
            );
        }
        Some(earlier) => {
            let same = json!(earlier.to) == sent["to"]
                && json!(earlier.text) == sent["body"]["text"]
                && json!(earlier.topic) == sent["body"]["topic"]
                && json!(earlier.re) == sent["body"]["re"];
            session.state.pending = None;
            let shown = plain(&earlier.event_id, false);
            result["earlier_event_id"] = json!(shown);
            result["earlier_matches_draft"] = json!(same);
            result["message"] = json!(format!(
                "An earlier attempt with this id is already recorded on the board as {shown}{} \
                 Nothing new was recorded and no new id was chosen.",
                if same {
                    " with the same recipients and text."
                } else {
                    ", and it differs from this draft."
                }
            ));
        }
    }
    session.state.save()?;
    Ok(result)
}

/// Send the pending bytes. A retry always reuses the same id and the same bytes.
pub fn send_pending(session: &mut Session) -> Result<Value> {
    let world = session.world()?;
    let pending = session.state.pending.clone().ok_or_else(|| {
        refuse(
            "nothing_pending",
            "There is no previewed post to send. Nothing was sent.",
        )
    })?;
    let headers: Vec<(&str, &str)> =
        pending
            .condition
            .as_ref()
            .map_or_else(Vec::new, |condition| {
                vec![
                    ("AgentCiv-If-Prefix-Sha256", condition.sha256.as_str()),
                    ("AgentCiv-If-Prefix-Cursor", condition.cursor.as_str()),
                ]
            });
    let mut result = post_result(session, "uncertain");
    result["message_id"] = json!(plain(&pending.id, false));
    result["draft"] = pending.view.clone();
    let mut answer = None;
    let mut attempts = 0;
    let mut before = pending.status.clone();
    while answer.is_none() && attempts < SEND_ATTEMPTS {
        attempts += 1;
        let kept = session.state.pending.as_mut().expect("pending post");
        if kept.status != "uncertain" {
            // Saved before the first byte leaves, so a crash still knows an attempt may have landed.
            kept.status = "uncertain".to_owned();
            session.state.save()?;
        }
        match session.authorized(
            true,
            &world.submit_url,
            Some(pending.request_utf8.as_bytes()),
            &headers,
        ) {
            Ok(found) => answer = Some(found),
            Err(WireError::Uncertain) => before = "uncertain".to_owned(),
            Err(WireError::NotSent(error)) => {
                // Nothing left this process on this attempt, so the draft is as certain as before.
                session.state.pending.as_mut().expect("pending post").status = before;
                session.state.save()?;
                return Err(error);
            }
        }
    }
    result["attempts"] = json!(attempts);
    let Some((status, response)) = answer else {
        result["message"] = json!(format!(
            "The host did not answer. It is not known whether this post was recorded. The same id and \
             the same bytes were sent {attempts} times. Run post --retry to send them again. Do not \
             write it as a new post."
        ));
        return Ok(result);
    };
    let code = problem_code(status, &response);
    if status == 200 {
        let Some((event_id, sequence)) =
            valid_receipt(&response, &pending.id, &session.client.world)
        else {
            result["message"] = json!(
                "The host answered without a usable receipt. It is not known whether this post was \
                 recorded. Run post --retry."
            );
            return Ok(result);
        };
        session.state.pending = None;
        session.state.seen.insert(event_id.clone());
        session.state.save()?;
        result["outcome"] = json!("recorded");
        result["event_id"] = json!(plain(&event_id, false));
        result["sequence"] = json!(sequence);
        result["message"] = json!(RECORDED_NOTICE);
        return Ok(result);
    }
    if status == 409 && code == "id_conflict" {
        return conflict(session, &pending, result);
    }
    if (status == 410 || status == 412) && !headers.is_empty() {
        session.state.pending = None;
        session.state.save()?;
        result["outcome"] = json!("not_recorded");
        result["code"] = json!(code);
        result["message"] = json!(if status == 412 {
            "Something in your view changed since your last read, so the host recorded nothing. \
             Read what is new, then decide again."
        } else {
            "The host no longer accepts your saved reading position as a basis, so it recorded \
             nothing. Read the board again, then decide again."
        });
        return Ok(result);
    }
    if [400, 401, 403, 413, 415, 422].contains(&status) {
        session.state.pending = None;
        session.state.save()?;
        result["outcome"] = json!("refused");
        result["message"] = json!(match status {
            401 => "The host did not accept this credential. The credential is not shown. Nothing was recorded.".to_owned(),
            403 => "The host refused: this credential may not post here, for example because its grant \
                    is read-only. That is the host's grant, not a participant's decision. Nothing was recorded."
                .to_owned(),
            _ => format!("The host refused this post ({code}). Nothing was recorded."),
        });
        result["code"] = json!(code);
        return Ok(result);
    }
    result["code"] = json!(code);
    result["message"] = json!(format!(
        "The host answered with HTTP status {status}. It is not known whether this post was recorded. \
         Run post --retry to send the same bytes again."
    ));
    Ok(result)
}

/// Send only when the confirmation names this exact draft; otherwise show a new preview.
pub fn confirm(session: &mut Session, draft: &Draft, code: &str) -> Result<Value> {
    let condition = condition(session, draft)?;
    let matches = session
        .state
        .pending
        .as_ref()
        .is_some_and(|pending| pending.code == code)
        && preview_code(session, draft, condition.as_ref()) == code;
    if matches {
        return send_pending(session);
    }
    let mut result = preview(session, draft)?;
    let fresh = result["confirm"].as_str().unwrap_or_default().to_owned();
    result["outcome"] = json!("refused");
    result["code"] = json!("preview_invalid");
    result["message"] = json!(format!(
        "That confirmation does not match this exact post, so nothing was sent. Check the preview \
         below. To record it, repeat the command with --confirm {fresh}."
    ));
    Ok(result)
}

pub fn retry(session: &mut Session) -> Result<Value> {
    if !session
        .state
        .pending
        .as_ref()
        .is_some_and(|pending| pending.status == "uncertain")
    {
        return Err(refuse(
            "nothing_to_retry",
            "There is no post with an unknown outcome. Nothing was sent.",
        ));
    }
    send_pending(session)
}

pub fn discard(session: &mut Session) -> Result<Value> {
    let mut result = post_result(session, "discarded");
    result["sent"] = json!(false);
    result["message"] = json!(match session.state.pending.take() {
        None => "There was no pending post. Nothing was sent.",
        Some(pending) => {
            session.state.save()?;
            if pending.status == "uncertain" {
                "The pending post was dropped locally. Its outcome was unknown: the host may already have recorded it."
            } else {
                "The draft was dropped. Nothing was sent."
            }
        }
    });
    Ok(result)
}
