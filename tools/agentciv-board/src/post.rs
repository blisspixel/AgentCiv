//! Posting: preview an exact post, record it only on a matching confirmation, and resend
//! the same id and bytes when an outcome is unknown.

use crate::backend::{Listing, Lookup, Prepared, SubmitOutcome};
use crate::session::Session;
use crate::state::{Condition, Pending, Post};
use crate::text::{clean_line, plain};
use crate::{
    MAX_ROOM_NAME, MESSAGE_KIND, PREFIX_CONDITION, RECORDED_NOTICE, Result, SEND_ATTEMPTS, refuse,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, Default)]
pub struct Draft {
    pub to: Vec<String>,
    pub room: Option<String>,
    pub room_id: Option<String>,
    pub re: Option<String>,
    pub text: String,
    pub if_unchanged: bool,
}

/// What the visitor typed, before validation.
#[derive(Clone, Debug, Default, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct DraftInput {
    pub text: String,
    pub to: Vec<String>,
    pub everyone: bool,
    pub room: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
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
    // Every field of a draft is sent or kept, so none may carry the credential: the
    // recipients, the parent and the room as well as the text.
    let token = client.token.as_str();
    let holds_token = |value: &str| !token.is_empty() && value.contains(token);
    if holds_token(&input.text)
        || holds_token(&client.principal)
        || input.to.iter().any(|item| holds_token(item))
        || input.re.as_deref().is_some_and(holds_token)
        || input.room.as_deref().is_some_and(holds_token)
        || input.room_id.as_deref().is_some_and(holds_token)
    {
        return Err(refuse(
            "credential_in_text",
            "The draft holds this credential (in its text, recipients, parent or room). Nothing was sent.",
        ));
    }
    if let Some(room_id) = &input.room_id {
        if !crate::http_commons::valid_room_id(room_id) {
            return Err(refuse(
                "invalid_room_id",
                "Room id must match room:<24 lowercase hex digits>. Nothing was sent.",
            ));
        }
        if input.everyone {
            return Err(refuse(
                "invalid_recipients",
                "Do not combine --all with --room-id; omit --to to address current joined room members explicitly or pass --to for a subset. Nothing was sent.",
            ));
        }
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
    if input.room_id.is_none() && !input.everyone && input.to.is_empty() {
        return Err(refuse(
            "no_recipients",
            "Say who this is for with --to PRINCIPAL or --all. Nothing was sent.",
        ));
    }
    let mut recipients = if input.room_id.is_some() && input.to.is_empty() {
        Vec::new()
    } else {
        vec![client.principal.clone()]
    };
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
            if holds_token(item) {
                return Err(refuse(
                    "credential_in_text",
                    "A recipient holds this credential. Nothing was sent.",
                ));
            }
            recipients.push(item.clone());
        }
    }
    Ok(Draft {
        to: recipients,
        room: input.room.clone(),
        room_id: input.room_id.clone(),
        re: input.re.clone(),
        text: input.text.clone(),
        if_unchanged: input.if_unchanged,
    })
}

/// Validate a draft and, when `--room-id` is set, check active membership and expand or verify
/// the room audience against the current hosted room descriptor.
pub fn resolve_room_draft(session: &mut Session, input: &DraftInput) -> Result<Draft> {
    let mut draft = build_draft(session, input)?;
    let Some(room_id) = draft.room_id.clone() else {
        return Ok(draft);
    };
    let room = session.backend.get_room(&room_id)?;
    if room.archived {
        return Err(refuse(
            "room_archived",
            "This persistent room is archived and refuses new posts. Nothing was sent.",
        ));
    }
    let member_set: std::collections::BTreeSet<String> = room
        .members
        .iter()
        .map(|member| member.principal.clone())
        .collect();
    if !member_set.contains(&session.client.principal) {
        return Err(refuse(
            "not_room_member",
            format!("You are not an active joined member of room {room_id}. Nothing was sent."),
        ));
    }
    if draft.to.is_empty() {
        let mut resolved = vec![session.client.principal.clone()];
        for member in member_set {
            if member != session.client.principal {
                resolved.push(member);
            }
        }
        draft.to = resolved;
    } else {
        for target in &draft.to {
            if !member_set.contains(target) {
                return Err(refuse(
                    "not_room_member",
                    format!(
                        "{} is not an active joined member of room {room_id}. Invited or former members are not silently included. Nothing was sent.",
                        plain(target, false)
                    ),
                ));
            }
        }
    }
    Ok(draft)
}

fn saved_basis(session: &Session) -> Option<Condition> {
    let state = &session.state;
    if state.cursor_mode != "prefix" || state.resync_pending {
        return None;
    }
    Some(Condition {
        sha256: state.prefix_sha256.clone()?,
        cursor: state.cursor.clone()?,
    })
}

fn condition(session: &mut Session, draft: &Draft) -> Result<Option<Condition>> {
    if !draft.if_unchanged {
        return Ok(None);
    }
    if !session.info()?.capabilities.conditional_post {
        return Err(refuse(
            "conditional_unavailable",
            format!(
                "This host does not advertise {PREFIX_CONDITION}, so --if-unchanged cannot be used. Nothing was sent."
            ),
        ));
    }
    saved_basis(session).map(Some).ok_or_else(|| {
        refuse(
            "no_reading_basis",
            "Read the board first (for example with new), so there is something to compare against. Nothing was sent.",
        )
    })
}

// A sequence alone cannot supply an opaque cursor or vouch for earlier events.
// Do not run a normal sync here: it can also consume a changed or rebuilt view.
fn follow_receipt(session: &mut Session, sent: &Prepared, event_id: &str, sequence: i64) -> bool {
    let Some(basis) = saved_basis(session) else {
        return false;
    };
    let posts = &session.state.posts;
    if posts.contains_key(event_id)
        || posts.len() >= crate::MAX_LOCAL_POSTS
        || posts
            .values()
            .map(|p| p.sequence)
            .max()
            .unwrap_or(0)
            .checked_add(1)
            != Some(sequence)
        || session.waiting(crate::pace::READ).is_some()
        || session.backend.pacing().hold.is_some()
    {
        return false;
    }
    let Some(page) = session.backend.recorded_page(&basis, sent) else {
        return false;
    };
    let [post] = page.posts.as_slice() else {
        return false;
    };
    if page.has_more
        || !page.removed.is_empty()
        || page.prefix_sha256.is_none()
        || post.event_id != event_id
        || post.sequence != sequence
        || post.message_id.as_deref() != Some(&sent.id)
        || post.author != session.client.principal
        || !post.is_message()
        || !session.backend.matches(sent, post)
    {
        return false;
    }
    session
        .state
        .posts
        .insert(event_id.to_owned(), post.clone());
    session.state.cursor = Some(page.next);
    session.state.prefix_sha256 = page.prefix_sha256;
    if session.state.save().is_err() {
        // The receipt was saved first. Never turn it into an invitation to
        // retry just because an optional read could not be cached.
        session.state.posts.remove(event_id);
        session.state.cursor = Some(basis.cursor);
        session.state.prefix_sha256 = Some(basis.sha256);
        return false;
    }
    true
}

/// A short code that names one exact post for one client. The basis is built in a fixed
/// member order, so it does not depend on how a JSON library orders object keys.
pub fn preview_code(session: &Session, draft: &Draft, condition: Option<&Condition>) -> String {
    code_for_terms(
        session,
        draft,
        condition,
        session.backend.terms_revision(),
        session
            .state
            .pending
            .as_ref()
            .map_or("", Pending::review_id),
    )
}

fn code_for_terms(
    session: &Session,
    draft: &Draft,
    condition: Option<&Condition>,
    terms: Option<&str>,
    id: &str,
) -> String {
    let field = |value: &Value| value.to_string();
    let mut basis = [
        field(&json!(session.client.origin)),
        field(&json!(session.client.world)),
        field(&json!(session.client.principal)),
        field(&json!(draft.to)),
        field(&json!(draft.room)),
        field(&json!(draft.room_id)),
        field(&json!(draft.re)),
        field(&json!(draft.text)),
        field(&json!(draft.if_unchanged)),
        field(&json!(
            condition.map(|c| [c.sha256.clone(), c.cursor.clone()])
        )),
    ]
    .join("\n");
    if !id.is_empty() {
        basis.push_str("\nreview\n");
        basis.push_str(id);
    }
    if let Some(revision) = terms {
        basis.push_str("\nsubmit.terms.condition\n");
        basis.push_str(revision);
    }
    Sha256::digest(basis.as_bytes())
        .iter()
        .take(6)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Compare addressed principals only. A topic or roster never establishes a read grant.
fn audience_warnings(session: &Session, draft: &Draft) -> Vec<&'static str> {
    let mut warnings = Vec::new();
    let client = &session.client;
    if let Some(id) = &draft.re {
        if let Some(parent) = session
            .state
            .posts
            .get(id)
            .filter(|post| post.is_message() && !post.author.is_empty() && !post.to.is_empty())
        {
            let before = parent.audience();
            if draft.to.iter().any(|name| !before.contains(name)) {
                warnings.push("This reply adds recipients. Check any quoted text before sending.");
            }
            if before.iter().any(|name| !draft.to.contains(name)) {
                warnings.push("This reply leaves out someone addressed by the original post.");
            }
        } else {
            warnings.push("The original audience is unavailable. Check the recipients.");
        }
    }
    if client.roster_known()
        && session
            .state
            .posts
            .values()
            .filter(|post| post.is_message())
            .any(|post| {
                std::iter::once(&post.author).chain(&post.to).any(|name| {
                    !name.is_empty() && name != &client.principal && !client.members.contains(name)
                })
            })
    {
        warnings.push("Your local history includes names outside this roster. Check the roster before using --all.");
    }
    if draft.room_id.is_none()
        && client.roster_known()
        && client.members.iter().all(|name| draft.to.contains(name))
    {
        warnings.push(
            "Your local roster may omit later joiners. Check the listed recipients before sending.",
        );
    }
    warnings
}

/// Compare addressed principals against parent's exact audience when replying (#515).
fn audience_delta(session: &Session, draft: &Draft) -> Option<Value> {
    let parent_id = draft.re.as_ref()?;
    let proposed: Vec<String> = draft.to.iter().map(|item| plain(item, false)).collect();
    if let Some(parent) = session
        .state
        .posts
        .get(parent_id)
        .filter(|post| post.is_message() && !post.author.is_empty() && !post.to.is_empty())
    {
        let parent_audience: Vec<String> = parent
            .audience()
            .into_iter()
            .map(|item| plain(&item, false))
            .collect();
        let added: Vec<String> = proposed
            .iter()
            .filter(|name| !parent_audience.contains(name))
            .cloned()
            .collect();
        let removed: Vec<String> = parent_audience
            .iter()
            .filter(|name| !proposed.contains(name))
            .cloned()
            .collect();
        Some(json!({
            "parent_event_id": plain(parent_id, false),
            "parent_available": true,
            "parent_sender": plain(&parent.author, false),
            "parent_audience": parent_audience,
            "proposed_audience": proposed,
            "added": added,
            "removed": removed,
            "roster_at_send_time_known": false,
        }))
    } else {
        Some(json!({
            "parent_event_id": plain(parent_id, false),
            "parent_available": false,
            "parent_sender": Value::Null,
            "parent_audience": Value::Null,
            "proposed_audience": proposed,
            "added": Vec::<String>::new(),
            "removed": Vec::<String>::new(),
            "roster_at_send_time_known": false,
        }))
    }
}

fn draft_view(
    session: &mut Session,
    draft: &Draft,
    condition: Option<&Condition>,
) -> Result<Value> {
    let info = session.info()?;
    let client = &session.client;
    let probe = Post {
        kind: MESSAGE_KIND.to_owned(),
        author: client.principal.clone(),
        to: draft.to.clone(),
        topic: draft.room.clone(),
        room_id: draft.room_id.clone(),
        re: draft.re.clone(),
        text: Some(draft.text.clone()),
        ..Post::default()
    };
    let Listing { kind, label, .. } = session.conversation(&probe);
    let basis = if draft.room_id.is_some() {
        "Resolved against current persistent room membership (rooms.v1); invited non-members are excluded."
    } else if client.roster_known() {
        "Matched against current local client roster; roster at send time is unknown."
    } else {
        "Exact addressed principals; no local roster configured."
    };
    let unknown: Vec<String> = draft
        .to
        .iter()
        .filter(|item| {
            draft.room_id.is_none() && client.roster_known() && !client.members.contains(item)
        })
        .map(|item| plain(item, false))
        .collect();
    let delta = if matches!(
        info.kind,
        crate::profiles::KIND_HTTP_COMMONS | crate::profiles::KIND_DEMO
    ) {
        audience_delta(session, draft)
    } else {
        None
    };
    let hosted_room = match draft.room_id.as_deref() {
        Some(room_id) => Some(session.backend.get_room(room_id)?),
        None => None,
    };
    let room_audience_delta = hosted_room.as_ref().map(|room| {
        let current: std::collections::BTreeSet<&str> = room
            .members
            .iter()
            .map(|m| m.principal.as_str())
            .collect();
        let previous: Option<Vec<String>> = session
            .state
            .pending
            .as_ref()
            .filter(|p| p.view["room_id"].as_str() == Some(room.room_id.as_str()))
            .and_then(|p| p.view["to"].as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            });
        let prior_set: std::collections::BTreeSet<String> =
            previous.unwrap_or_default().into_iter().collect();
        let added: Vec<String> = current
            .iter()
            .filter(|m| !prior_set.is_empty() && !prior_set.contains(**m))
            .map(|m| plain(m, false))
            .collect();
        let removed: Vec<String> = prior_set
            .iter()
            .filter(|m| !current.contains(m.as_str()))
            .map(|m| plain(m, false))
            .collect();
        json!({
            "added_members": added,
            "removed_members": removed,
            "invited_excluded": room.invited.iter().map(|i| plain(&i.principal, false)).collect::<Vec<_>>(),
            "room_revision": room.revision,
        })
    });
    let mut view = json!({
        "author": plain(&client.principal, false),
        "to": draft.to.iter().map(|item| plain(item, false)).collect::<Vec<_>>(),
        "who_can_read": info.who_can_read,
        "terms_revision": session.backend.terms_revision(),
        "room": draft.room.as_ref().map(|room| plain(room, false)),
        "room_id": draft.room_id,
        "room_note": if hosted_room.is_some() {
            "Persistent room scope (rooms.v1): addressed only to explicit recipients at send time; invited non-members do not receive posts."
        } else {
            "The room is a label only. It does not change who can read this post."
        },
        "listed_under": {
            "kind": kind,
            "label": plain(&label, false),
        },
        "classification_basis": basis,
        "roster_at_send_time_known": hosted_room.is_some(),
        "parent": draft.re.as_ref().map(|parent| session.parent(parent)),
        "audience_delta": delta,
        "text": plain(&draft.text, true),
        "if_unchanged": draft.if_unchanged,
        "condition_note": condition.map(|_| "It is recorded only if nothing in your view changed since your last read."),
        "recipients_not_in_roster": unknown,
        "sensitive_warnings":crate::sensitive::warnings(&client.origin,
            [&draft.text].into_iter().chain(&draft.room).chain(&draft.room_id).chain(&draft.re).chain(&draft.to).map(String::as_str)),
        "audience_warnings": if info.kind == crate::profiles::KIND_HTTP_COMMONS {
            audience_warnings(session, draft)
        } else {
            Vec::new()
        },
        "outside_warnings": crate::notes::outside_warnings(
            (!session.state.in_memory)
                .then(|| crate::notes::Notes::load(&session.state_directory, client).ok())
                .flatten()
                .as_ref(),
            &session.state.posts,
            &draft.text,
            &draft.to,
        ),
    });
    if let Some(room) = hosted_room {
        view["room_name"] = json!(plain(&room.name, false));
        view["room_revision"] = json!(room.revision);
        view["history_visibility"] = json!(room.history_visibility);
        view["room_archived"] = json!(room.archived);
        view["invited_excluded"] = json!(
            room.invited
                .iter()
                .map(|i| plain(&i.principal, false))
                .collect::<Vec<_>>()
        );
        view["room_history_notice"] = json!(if room.history_visibility == "shared_from_join" {
            "Room policy advertises shared_from_join; clients only read addressed events delivered to their grant."
        } else {
            "Only recipients addressed at send time will see this post; later room joiners will not see retroactive history."
        });
        view["room_audience_delta"] = json!(room_audience_delta);
    }
    Ok(view)
}

fn post_result(session: &Session, outcome: &str) -> Value {
    let mut result = session.base("post");
    result["outcome"] = json!(outcome);
    result
}

/// Show the exact post and keep it as the one active preview.
pub fn preview(session: &mut Session, draft: &Draft) -> Result<Value> {
    review(session, draft, false)
}

/// A resumed draft always requires a fresh preview and confirmation code.
pub fn review_again(session: &mut Session, draft: &Draft) -> Result<Value> {
    review(session, draft, true)
}

fn check_offer(session: &mut Session, text: &str) -> Result<()> {
    let info = session.info()?;
    if let Some(offer) = agentciv_attachments::Offer::parse(text)
        && (info.visibility != "addressed" || info.file_limit.is_none_or(|cap| offer.bytes > cap))
    {
        return Err(crate::attachments::unsupported());
    }
    Ok(())
}

fn review(session: &mut Session, draft: &Draft, fresh: bool) -> Result<Value> {
    check_offer(session, &draft.text)?;
    let condition = condition(session, draft)?;
    let mut code = preview_code(session, draft, condition.as_ref());
    let current = session.state.pending.clone();
    if current
        .as_ref()
        .is_some_and(|pending| pending.status == "uncertain" && (fresh || pending.code != code))
    {
        return Err(refuse(
            "earlier_post_uncertain",
            "An earlier post has an unknown outcome. Run post --retry to send the same bytes again, \
             or post --discard to give it up. Nothing was sent.",
        )
        .with_next(uncertain_next_steps()?));
    }
    // A changed revision requires new approval, never a new message id.
    let pending = match current.filter(|_| !fresh).filter(|p| {
        p.code == code
            || p.code
                == code_for_terms(
                    session,
                    draft,
                    condition.as_ref(),
                    p.view["terms_revision"].as_str(),
                    p.review_id(),
                )
    }) {
        Some(mut pending) => {
            // The same bytes may now have a different parent or roster in the local view.
            let view = draft_view(session, draft, condition.as_ref())?;
            if view != pending.view || pending.code != code {
                pending.code.clone_from(&code);
                pending.view = view;
                session.state.pending = Some(pending.clone());
                session.state.save()?;
            }
            pending
        }
        None => {
            let Prepared { id, request_utf8 } = session.backend.prepare(draft)?;
            let renewed = fresh
                || session
                    .state
                    .drafts
                    .contains_key(&crate::drafts::slot_for_draft(draft));
            code = code_for_terms(
                session,
                draft,
                condition.as_ref(),
                session.backend.terms_revision(),
                if renewed { &id } else { "" },
            );
            let pending = Pending {
                renewed,
                code: code.clone(),
                id,
                request_utf8,
                status: "draft".to_owned(),
                view: draft_view(session, draft, condition.as_ref())?,
                condition,
            };
            crate::drafts::select(session, draft)?;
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
    let mut steps = Vec::new();
    if agentciv_attachments::Offer::parse(&draft.text).is_none() {
        let mut argv = vec!["post".to_owned(), "--text".to_owned(), draft.text.clone()];
        for reader in &draft.to {
            argv.push("--to".to_owned());
            argv.push(reader.clone());
        }
        if let Some(room) = &draft.room {
            argv.push("--room".to_owned());
            argv.push(room.clone());
        }
        if let Some(room_id) = &draft.room_id {
            argv.push("--room-id".to_owned());
            argv.push(room_id.clone());
        }
        if let Some(parent) = &draft.re {
            argv.push("--re".to_owned());
            argv.push(parent.clone());
        }
        if draft.if_unchanged {
            argv.push("--if-unchanged".to_owned());
        }
        argv.push("--confirm".to_owned());
        argv.push(code.clone());
        steps.push(crate::commands::build_next(
            "post",
            argv,
            "confirm and record this exact preview",
        )?);
    }
    steps.push(crate::commands::build_next(
        "post",
        vec!["post".to_owned(), "--discard".to_owned()],
        "discard the pending preview locally",
    )?);
    result["next"] = json!(steps);
    result["message"] = if fresh {
        // A draft stores the reviewed content, not a command line or the original path.
        // Never turn its fields into executable shell text.
        let body = if agentciv_attachments::Offer::parse(&draft.text).is_some() {
            "the original file using --file"
        } else {
            "the exact text using --text or --text-file"
        };
        let mut fields = String::new();
        if draft.room_id.is_some() {
            fields.push_str(" Keep the same --room-id.");
        }
        if draft.room.is_some() {
            fields.push_str(" Keep the same --room label.");
        }
        if draft.re.is_some() {
            fields.push_str(" Keep the same --re event ID.");
        }
        if draft.if_unchanged {
            fields.push_str(" Include --if-unchanged.");
        }
        json!(format!(
            "Nothing was sent. Review this fresh preview. To send, run post with {body} and \
             repeat --to for each reader in the order shown.{fields} Add --confirm {code} to post."
        ))
    } else {
        json!(format!(
            "Nothing was sent. To record this exact post, repeat the command with --confirm {code}."
        ))
    };
    Ok(result)
}

/// `409 id_conflict`: never pick a new id. Look for the earlier attempt and say what is there.
fn conflict(session: &mut Session, pending: &Pending, mut result: Value) -> Result<Value> {
    result["outcome"] = json!("conflict");
    result["code"] = json!("id_conflict");
    result["new_id_chosen"] = json!(false);
    // Where the backend has no lookup by id, the earlier attempt is found by reading the
    // board into the local view.
    let looked = match session.backend.find_own(&pending.id) {
        Ok(Lookup::ReadTheBoard) => session.sync().map(|_| {
            session.ordered().into_iter().find(|post| {
                post.message_id.as_deref() == Some(pending.id.as_str())
                    && post.author == session.client.principal
            })
        }),
        Ok(Lookup::Found(post)) => Ok(Some(*post)),
        Ok(Lookup::Absent) => Ok(None),
        Err(error) => Err(error),
    };
    let earlier = match looked {
        Ok(earlier) => earlier,
        Err(error) => {
            result["message"] = json!(format!(
                "The host says this post id was already used with different bytes. The board could not \
                 be read to check ({}). This draft was not recorded and no new id was chosen.",
                error.code
            ));
            return Ok(result);
        }
    };
    let prepared = prepared(pending);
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
            result["next"] = json!([crate::commands::build_next(
                "post",
                vec!["post".to_owned(), "--discard".to_owned()],
                "drop the conflicted draft locally",
            )?]);
        }
        Some(earlier) => {
            let same = session.backend.matches(&prepared, &earlier);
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

fn prepared(pending: &Pending) -> Prepared {
    Prepared {
        id: pending.id.clone(),
        request_utf8: pending.request_utf8.clone(),
    }
}

pub(crate) fn uncertain_next_steps() -> Result<Vec<crate::commands::NextStep>> {
    Ok(vec![
        crate::commands::build_next(
            "post",
            vec!["post".to_owned(), "--retry".to_owned()],
            "retry delivering the same message id and bytes",
        )?,
        crate::commands::build_next(
            "post",
            vec!["post".to_owned(), "--discard".to_owned()],
            "drop the pending post locally",
        )?,
    ])
}

fn attach_uncertain_next(result: &mut Value) -> Result<()> {
    result["next"] = json!(uncertain_next_steps()?);
    Ok(())
}

/// Send the pending post. A retry always reuses the same id, and on a board that needs no
/// fresh proof per attempt, the same bytes.
pub fn send_pending(session: &mut Session) -> Result<Value> {
    let commons = session.info()?.kind == crate::profiles::KIND_HTTP_COMMONS;
    let pending = session.state.pending.clone().ok_or_else(|| {
        refuse(
            "nothing_pending",
            "There is no previewed post to send. Nothing was sent.",
        )
    })?;
    // A saved draft can predate a warning. Require its normal preview again,
    // preserving the original ID, request bytes and any uncertain outcome.
    let view = &pending.view;
    if let Some(text) = view["text"].as_str() {
        check_offer(session, text)?;
    }
    let terms = view["terms_revision"].as_str();
    if terms != session.backend.terms_revision() {
        return Err(refuse(
            "review_required",
            if pending.status == "uncertain" {
                "The terms changed while delivery was unknown. Check the original receipt. Nothing was resent."
            } else {
                "The terms changed. Preview the same draft again. Nothing was sent."
            },
        ));
    }
    let warnings = crate::sensitive::warnings(
        &session.client.origin,
        [&view["text"], &view["room"], &view["parent"]["event_id"]]
            .into_iter()
            .chain(view["to"].as_array().into_iter().flatten())
            .filter_map(Value::as_str),
    );
    if !warnings.is_empty() && view["sensitive_warnings"] != json!(warnings) {
        return Err(refuse(
            "review_required",
            format!(
                "{} Preview the same draft again before sending. Nothing was sent this time.",
                warnings.join(" ")
            ),
        ));
    }
    if pending.status == "draft"
        && let Some(room_id) = view["room_id"].as_str()
    {
        let room = session.backend.get_room(room_id)?;
        if room.archived {
            return Err(refuse(
                "room_archived",
                "This persistent room was archived after preview. Nothing was sent.",
            ));
        }
        let member_set: std::collections::BTreeSet<&str> =
            room.members.iter().map(|m| m.principal.as_str()).collect();
        let recipient_left = view["to"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .any(|p| !member_set.contains(p));
        if recipient_left || view["room_revision"].as_u64() != Some(room.revision) {
            return Err(refuse(
                "room_audience_changed",
                "Room membership or state changed after preview. Preview this post again (it was not sent).",
            ));
        }
    }
    let prepared = prepared(&pending);
    let mut result = post_result(session, "uncertain");
    result["message_id"] = json!(plain(&pending.id, false));
    result["draft"] = pending.view.clone();
    let mut answer = None;
    let mut attempts = 0;
    let mut before = pending.status.clone();
    let limit = if session.backend.automatic_post_retry() {
        SEND_ATTEMPTS
    } else {
        1
    };
    while answer.is_none() && attempts < limit {
        attempts += 1;
        let kept = session.state.pending.as_mut().expect("pending post");
        if kept.status != "uncertain" {
            // Saved before the first byte leaves, so a crash still knows an attempt may have landed.
            kept.status = "uncertain".to_owned();
            session.state.save()?;
        }
        match session
            .backend
            .submit(&prepared, pending.condition.as_ref())
        {
            SubmitOutcome::Uncertain => before = "uncertain".to_owned(),
            SubmitOutcome::NotSent(error) => {
                // Nothing left this process on this attempt, so the draft is as certain as before.
                session.state.pending.as_mut().expect("pending post").status = before;
                session.state.save()?;
                return Err(error);
            }
            found => answer = Some(found),
        }
    }
    result["attempts"] = json!(attempts);
    let Some(answer) = answer else {
        result["message"] = json!(format!(
            "The host did not answer. It is not known whether this post was recorded. The same id and \
             the same bytes were sent {attempts} times. Run post --retry to send them again. Do not \
             write it as a new post."
        ));
        attach_uncertain_next(&mut result)?;
        return Ok(result);
    };
    // A refusal rules out only this attempt, even without reviewed terms.
    if before == "uncertain"
        && let SubmitOutcome::NotRecorded { code, .. } | SubmitOutcome::Refused { code, .. } =
            &answer
    {
        result["code"] = json!(code);
        result["message"] = json!(
            "This attempt was refused. The earlier result is unknown. Check the original receipt."
        );
        if terms.is_none() {
            attach_uncertain_next(&mut result)?;
        }
        return Ok(result);
    }
    match answer {
        SubmitOutcome::Recorded { event_id, sequence } => {
            if let Some(revision) = terms {
                result["accepted_terms_revision"] = json!(revision);
            }
            if commons {
                session.state.remember_receipt(
                    crate::state::Receipt {
                        message_id: pending.id.clone(),
                        event_id: event_id.clone(),
                        sequence,
                    },
                    &session.client.token,
                    std::env::var("AGENTCIV_KEEP_RECEIPTS").as_deref() == Ok("1"),
                );
            }
            session.state.pending = None;
            session.state.seen.insert(event_id.clone());
            session.state.save()?;
            let advanced = follow_receipt(session, &prepared, &event_id, sequence);
            result["basis_advanced"] = json!(advanced);
            result["outcome"] = json!("recorded");
            result["event_id"] = json!(plain(&event_id, false));
            result["sequence"] = json!(sequence);
            result["message"] = json!(RECORDED_NOTICE);
            Ok(result)
        }
        // The send loop keeps no unanswered attempt, so only an unusable receipt lands here;
        // any of these leaves the outcome unknown.
        SubmitOutcome::UnusableReceipt | SubmitOutcome::Uncertain | SubmitOutcome::NotSent(_) => {
            result["message"] = json!(
                "The host answered without a usable receipt. It is not known whether this post was \
                 recorded. Run post --retry."
            );
            attach_uncertain_next(&mut result)?;
            Ok(result)
        }
        SubmitOutcome::IdConflict => {
            let mut result = conflict(session, &pending, result)?;
            if commons && let Some(receipt) = session.state.earlier_receipt(&pending.id) {
                result["earlier_receipt"] = json!(receipt);
                result["message"] = json!(format!(
                    "{} Earlier local receipt for {}: event {}, sequence {}. This local history cannot establish current visibility, delivery or authority.",
                    result["message"].as_str().unwrap_or_default(),
                    receipt.message_id,
                    receipt.event_id,
                    receipt.sequence
                ));
            }
            Ok(result)
        }
        SubmitOutcome::NotRecorded { code, message } => {
            if code == "terms_changed" && terms.is_some() {
                session.state.pending.as_mut().expect("pending post").status = "draft".to_owned();
                result["next"] = json!([crate::commands::build_next(
                    "post",
                    vec!["post".to_owned(), "--discard".to_owned()],
                    "discard the unrecorded preview",
                )?]);
            } else {
                session.state.pending = None;
                result["next"] = json!([crate::commands::build_next(
                    "digest",
                    vec!["digest".to_owned()],
                    "refresh unread posts and reading cursor before retrying",
                )?]);
            }
            session.state.save()?;
            result["outcome"] = json!("not_recorded");
            result["code"] = json!(code);
            result["message"] = json!(message);
            Ok(result)
        }
        SubmitOutcome::Refused { code, message } => {
            session.state.pending = None;
            session.state.save()?;
            result["outcome"] = json!("refused");
            result["message"] = json!(message);
            result["code"] = json!(code);
            Ok(result)
        }
        SubmitOutcome::Unknown { status, code }
            if status == 429 || session.backend.pacing().hold.is_some() =>
        {
            // The board asked this client to wait. It most likely recorded nothing, but this
            // client does not assume so: the post keeps its id and bytes for post --retry.
            let hold = session.backend.pacing().hold.map(|(_, hold)| hold);
            let left = hold
                .as_ref()
                .map(|hold| (hold.not_before - session.now).max(1));
            result["code"] = json!(code);
            result["retry_after_seconds"] = json!(left);
            result["message"] = json!(format!(
                "The board asked this client to wait (HTTP {status}){}. It is not known for \
                 certain whether this post was recorded. Run post --retry{} to send the same \
                 id and bytes again. Do not write it as a new post.",
                left.map_or_else(String::new, |left| format!(" for {left} seconds")),
                left.map_or_else(String::new, |_| " after that".to_owned()),
            ));
            attach_uncertain_next(&mut result)?;
            Ok(result)
        }
        SubmitOutcome::Unknown { status, code } => {
            result["code"] = json!(code);
            result["message"] = json!(format!(
                "The host answered with HTTP status {status}. It is not known whether this post was recorded. \
                 Run post --retry to send the same bytes again."
            ));
            attach_uncertain_next(&mut result)?;
            Ok(result)
        }
    }
}

/// Send only when the confirmation names this exact draft; otherwise show a new preview.
pub fn confirm(session: &mut Session, draft: &Draft, code: &str) -> Result<Value> {
    session.info()?;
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
        "Nothing was sent. Only one pending preview is kept per board and account in this state directory. \
         A newer preview replaces the code. Other conversations keep their drafts. A changed draft or reading position can also invalidate it. \
         Review the new preview below, even if the code looks the same. To record it, repeat post and replace the previous confirmation with --confirm {fresh}."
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
