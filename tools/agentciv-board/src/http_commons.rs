//! The `http-commons/0.1-draft` backend: discovery, credential attach, event paging,
//! conversation filing by exact audience, and message submit with its receipt and
//! conflict rules.

use crate::backend::{
    Backend, BoardInfo, Capabilities, Connection, Cursor, Listing, Lookup, Page, PageOutcome,
    Prepared, SubmitOutcome,
};
use crate::client::{ClientFile, checked_url, same_origin};
use crate::http::{Method, Wire, WireError};
use crate::pace::{Paced, Retry};
use crate::post::Draft;
use crate::state::{Condition, Post};
use crate::text::plain;
use crate::{
    BoardError, DISCOVERY_PATH, MESSAGE_KIND, NO_TOPIC, PREFIX_CONDITION, PREFIX_READ, PROFILE,
    PROTOCOL_VERSION, Result, WITHHELD, refuse,
};
use agentciv_archive::parse_unique;
use agentciv_archive::request_signing::fresh_nonce;
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub const SUBMIT_CAPABILITY: &str = "messages.submit";

pub fn visibility_words(visibility: &str) -> &'static str {
    match visibility {
        "addressed" => {
            "A post can be read by its author and by the principals named in its recipient \
             list, while they have access. The host shows it to nobody else in the room."
        }
        "members" => {
            "Every principal with read access can read every post, whoever it is addressed \
             to. A recipient list here is addressing, not privacy."
        }
        "sender_only" => {
            "Only the author of a post can read it back. The host does not show it to the \
             recipients named on it."
        }
        _ => {
            "This host advertises a visibility rule this client does not know. Treat every \
             post as readable by anyone with access."
        }
    }
}

fn decode(raw: &[u8]) -> Option<Value> {
    let text = std::str::from_utf8(raw).ok()?;
    parse_unique(text).ok().filter(Value::is_object)
}

/// The `code` member of a problem answer when it is a short lowercase identifier.
pub fn problem_code(status: u16, raw: &[u8]) -> String {
    decode(raw)
        .and_then(|value| value["code"].as_str().map(str::to_owned))
        .filter(|code| {
            code.len() <= 64
                && code.starts_with(|c: char| c.is_ascii_lowercase())
                && code
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        })
        .unwrap_or_else(|| format!("http_{status}"))
}

/// (kind, key, label) for the view a post is listed under. A room holds only posts whose
/// audience covers the whole roster. A direct note is a post whose audience is exactly
/// the visitor and one other principal. Every other audience is its own conversation.
/// The topic never moves a post between these kinds.
pub fn conversation(post: &Post, client: &ClientFile) -> Listing {
    let listing = |kind, key, label| Listing { kind, key, label };
    if !post.is_message() {
        return listing("other", "other".to_owned(), "other records".to_owned());
    }
    let audience = post.audience();
    let members: BTreeSet<&String> = audience.iter().collect();
    if client.roster_known() && client.members.iter().all(|member| members.contains(member)) {
        let label = post.topic.clone().unwrap_or_else(|| NO_TOPIC.to_owned());
        return listing("room", format!("room:{}", json!(post.topic)), label);
    }
    if members.len() == 2 && members.contains(&client.principal) {
        let other = audience
            .iter()
            .find(|item| **item != client.principal)
            .cloned()
            .unwrap_or_default();
        return listing("mail", format!("mail:{other}"), other);
    }
    let ordered: Vec<String> = members.into_iter().cloned().collect();
    listing(
        "group",
        format!("group:{}", json!(ordered)),
        ordered.join(", "),
    )
}

#[derive(Clone, Debug)]
struct Discovered {
    info: BoardInfo,
    events_url: String,
    submit_url: String,
}

/// One private HTTP Commons room, reached through a client file.
pub struct HttpCommons<'a> {
    client: ClientFile,
    board_name: Option<String>,
    paced: Paced<'a>,
    discovered: Option<Discovered>,
}

impl<'a> HttpCommons<'a> {
    /// `board_name` is the profile name the visitor chose, used in place of the world id
    /// in refusals so a pasted error does not reveal which board it came from.
    pub fn new(client: ClientFile, board_name: Option<String>, wire: &'a dyn Wire) -> Self {
        Self::paced(client, board_name, Paced::new(wire))
    }

    /// With a pacing policy and clock of the caller's choice.
    pub fn paced(client: ClientFile, board_name: Option<String>, paced: Paced<'a>) -> Self {
        Self {
            client,
            board_name,
            paced,
            discovered: None,
        }
    }

    fn scrub(&self, text: &str) -> String {
        text.replace(&self.client.token, WITHHELD)
    }

    fn world_mismatch(&self, found: Option<&str>) -> BoardError {
        let message = match &self.board_name {
            Some(name) => format!(
                "The client file for board \"{}\" names a world that this origin does not \
                 describe. No credential was sent and no reading state was changed.",
                plain(name, false)
            ),
            None => {
                let shown =
                    found.map_or_else(|| "no world id".to_owned(), |found| plain(found, false));
                format!(
                    "The client file names world \"{}\" and this origin describes \"{shown}\". \
                     No credential was sent and no reading state was changed.",
                    plain(&self.client.world, false)
                )
            }
        };
        refuse("world_mismatch", message)
    }

    fn discovered(&mut self) -> Result<Discovered> {
        if let Some(found) = &self.discovered {
            return Ok(found.clone());
        }
        let url = format!("{}{DISCOVERY_PATH}", self.client.origin);
        let answer = self
            .paced
            .request(Method::Get, &url, None, None, &[], Retry::Safe);
        let tls_facts = self.paced.wire().tls_facts();
        let (status, raw) = match answer {
            Ok(answer) => answer,
            Err(WireError::NotSent(error)) => return Err(error),
            Err(WireError::Uncertain) => {
                return Err(refuse(
                    "host_unreachable",
                    "The host did not answer the discovery request. No credential was sent.",
                ));
            }
        };
        if status != 200 {
            return Err(refuse(
                "discovery_failed",
                format!("Discovery answered with HTTP status {status}. No credential was sent."),
            ));
        }
        let document = decode(&raw)
            .filter(|value| value["type"] == "world")
            .ok_or_else(|| {
                refuse(
                    "discovery_invalid",
                    "The discovery answer is not a world descriptor. No credential was sent.",
                )
            })?;
        if document["id"].as_str() != Some(self.client.world.as_str()) {
            return Err(self.world_mismatch(document["id"].as_str()));
        }
        if document["profile"] != PROFILE {
            return Err(refuse(
                "unsupported_profile",
                format!("This origin does not describe an {PROFILE} room. No credential was sent."),
            ));
        }
        let endpoint = |name: &str| -> Result<String> {
            document["endpoints"][name]
                .as_str()
                .filter(|url| {
                    same_origin(&self.client.origin, url)
                        && checked_url(url).is_some_and(|parsed| parsed.query().is_none())
                })
                .map(str::to_owned)
                .ok_or_else(|| {
                    refuse(
                        "endpoint_origin_mismatch",
                        "Discovery names an endpoint outside the origin in the client file. No \
                         credential was sent.",
                    )
                })
        };
        let advertised: BTreeSet<String> = document["capabilities"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let visibility = document["history"]["visibility"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let found = Discovered {
            events_url: endpoint("events")?,
            submit_url: endpoint("submit")?,
            info: BoardInfo {
                kind: crate::profiles::KIND_HTTP_COMMONS,
                board_notices: Vec::new(),
                connection: Connection {
                    scheme: self
                        .client
                        .origin
                        .split(':')
                        .next()
                        .unwrap_or_default()
                        .to_owned(),
                    tls: tls_facts,
                },
                title: document["title"].as_str().unwrap_or_default().to_owned(),
                profile: PROFILE.to_owned(),
                who_can_read: visibility_words(&visibility),
                visibility,
                retention_seconds: document["history"]["retention_seconds"].as_i64(),
                max_payload_bytes: document["limits"]["max_payload_bytes"].as_i64(),
                capabilities: Capabilities {
                    anonymous_read: false,
                    writes_open: advertised.contains(SUBMIT_CAPABILITY),
                    addressed_notes: true,
                    per_post_expiry: false,
                    author_delete: false,
                    removals_feed: false,
                    fresh_proof_per_retry: false,
                    conditional_post: advertised.contains(PREFIX_CONDITION),
                    prefix_read: advertised.contains(PREFIX_READ),
                    proof_of_work_bits: None,
                    accepted_algorithms: Vec::new(),
                },
            },
        };
        self.discovered = Some(found.clone());
        Ok(found)
    }

    /// Send the credential only to the client file's origin, after discovery matched.
    fn authorized(
        &mut self,
        method: Method,
        url: &str,
        body: Option<&[u8]>,
        headers: &[(&str, &str)],
    ) -> std::result::Result<(u16, Vec<u8>), WireError> {
        self.discovered().map_err(WireError::NotSent)?;
        if !same_origin(&self.client.origin, url) {
            return Err(WireError::NotSent(refuse(
                "endpoint_origin_mismatch",
                "A request outside the configured origin was refused. No credential was sent.",
            )));
        }
        // Every request here may be sent again unchanged: a read, or a post that carries
        // the fixed id and the exact bytes of its first try (HTTP Commons needs no fresh
        // proof per try), so a second copy can never record a second post.
        self.paced.request(
            method,
            url,
            Some(&self.client.token),
            body,
            headers,
            Retry::Safe,
        )
    }

    fn read_failure(status: u16, raw: &[u8]) -> BoardError {
        match status {
            401 => refuse(
                "authentication_required",
                "The host did not accept this credential. The credential is not shown.",
            ),
            403 => refuse(
                "forbidden",
                "This credential has no read grant in this room. That is the host's grant, not \
                 a participant's decision.",
            ),
            _ => refuse(
                "read_failed",
                format!(
                    "The host refused the read with HTTP status {status} ({}). The reading \
                     position was kept.",
                    problem_code(status, raw)
                ),
            ),
        }
    }

    fn post_from_event(&self, event: &Value) -> Option<Post> {
        let event_id = event["id"].as_str().filter(|id| !id.is_empty())?;
        let sequence = event["sequence"].as_i64()?;
        if event["world"].as_str() != Some(self.client.world.as_str()) {
            return None;
        }
        let text = |value: &Value| value.as_str().map(|item| self.scrub(item));
        let timestamp = event["timestamp"].as_str().unwrap_or_default().to_owned();
        let kind = event["kind"].as_str();
        let message = &event["body"]["message"];
        if kind != Some(MESSAGE_KIND) || !message.is_object() {
            return Some(Post {
                event_id: event_id.to_owned(),
                sequence,
                timestamp,
                kind: kind
                    .filter(|kind| *kind != MESSAGE_KIND)
                    .unwrap_or("unreadable")
                    .to_owned(),
                author: text(&event["actor"]).unwrap_or_default(),
                ..Post::default()
            });
        }
        let sender = event["actor"]
            .as_str()
            .filter(|actor| !actor.is_empty())
            .or(message["from"].as_str())
            .map(|sender| self.scrub(sender))
            .unwrap_or_default();
        let content = &message["body"];
        let nonempty = |value: &Value| text(value).filter(|item| !item.is_empty());
        Some(Post {
            event_id: event_id.to_owned(),
            sequence,
            timestamp,
            kind: MESSAGE_KIND.to_owned(),
            author: sender,
            message_id: text(&message["id"]),
            to: message["to"]
                .as_array()
                .map(|items| items.iter().filter_map(&text).collect())
                .unwrap_or_default(),
            topic: nonempty(&content["topic"]),
            re: nonempty(&content["re"]),
            text: text(&content["text"]),
            ..Post::default()
        })
    }

    fn valid_receipt(&self, raw: &[u8], message_id: &str) -> Option<(String, i64)> {
        let receipt = std::str::from_utf8(raw)
            .ok()
            .and_then(|text| parse_unique(text).ok())?;
        let event_id = receipt["event_id"].as_str().filter(|id| !id.is_empty())?;
        let sequence = receipt["sequence"].as_i64()?;
        (receipt["type"] == "receipt"
            && receipt["record_id"].as_str() == Some(message_id)
            && receipt["world"].as_str() == Some(self.client.world.as_str())
            && receipt["status"] == "recorded")
            .then(|| (event_id.to_owned(), sequence))
    }
}

impl Backend for HttpCommons<'_> {
    fn discover(&mut self) -> Result<BoardInfo> {
        self.discovered().map(|found| found.info)
    }

    fn read_page(&mut self, at: &Cursor) -> Result<PageOutcome> {
        let found = self.discovered()?;
        let invalid_page = || {
            refuse(
                "invalid_page",
                "The host sent an event page this client cannot use. The reading position was kept.",
            )
        };
        let mut url = checked_url(&found.events_url).ok_or_else(invalid_page)?;
        if let Some(cursor) = &at.after {
            url.query_pairs_mut().append_pair("after", cursor);
        }
        if at.validate {
            url.query_pairs_mut().append_pair("prefix", "validate");
        }
        let (status, raw) = match self.authorized(Method::Get, url.as_str(), None, &[]) {
            Ok(answer) => answer,
            Err(WireError::NotSent(error)) => return Err(error),
            Err(WireError::Uncertain) => {
                return Err(refuse(
                    "host_unreachable",
                    "The host did not answer the read. The reading position was kept.",
                ));
            }
        };
        if status == 410 || (status == 400 && problem_code(status, &raw) == "invalid_cursor") {
            return Ok(PageOutcome::Retired {
                first_read: Self::read_failure(status, &raw),
            });
        }
        if status != 200 {
            return Err(Self::read_failure(status, &raw));
        }
        let page = decode(&raw).ok_or_else(invalid_page)?;
        let events = page["events"].as_array().ok_or_else(invalid_page)?;
        let cursor = page["next_cursor"]
            .as_str()
            .filter(|cursor| !cursor.is_empty())
            .ok_or_else(invalid_page)?;
        if page["world"].as_str() != Some(self.client.world.as_str()) {
            return Err(invalid_page());
        }
        let digest = page["prefix_sha256"].as_str().filter(|digest| {
            digest.len() == 64
                && digest
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        });
        if at.validate && digest.is_none() {
            return Err(invalid_page());
        }
        let posts = events
            .iter()
            .map(|event| self.post_from_event(event))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(invalid_page)?;
        Ok(PageOutcome::Page(Page {
            posts,
            removed: Vec::new(),
            next: cursor.to_owned(),
            has_more: page["has_more"] == true,
            prefix_sha256: digest.filter(|_| at.validate).map(str::to_owned),
        }))
    }

    fn classify(&self, post: &Post, _held: &std::collections::BTreeMap<String, Post>) -> Listing {
        conversation(post, &self.client)
    }

    fn prepare(&mut self, draft: &Draft) -> Result<Prepared> {
        let found = self.discovered()?;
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
            "world": self.client.world, "from": self.client.principal,
            "to": draft.to, "body": body,
        })
        .to_string();
        if let Some(limit) = found.info.max_payload_bytes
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
        Ok(Prepared {
            id,
            request_utf8: request,
        })
    }

    fn submit(&mut self, prepared: &Prepared, condition: Option<&Condition>) -> SubmitOutcome {
        let found = match self.discovered() {
            Ok(found) => found,
            Err(error) => return SubmitOutcome::NotSent(error),
        };
        let headers: Vec<(&str, &str)> = condition.map_or_else(Vec::new, |condition| {
            vec![
                ("AgentCiv-If-Prefix-Sha256", condition.sha256.as_str()),
                ("AgentCiv-If-Prefix-Cursor", condition.cursor.as_str()),
            ]
        });
        let (status, response) = match self.authorized(
            Method::Post,
            &found.submit_url,
            Some(prepared.request_utf8.as_bytes()),
            &headers,
        ) {
            Ok(answer) => answer,
            Err(WireError::Uncertain) => return SubmitOutcome::Uncertain,
            Err(WireError::NotSent(error)) => return SubmitOutcome::NotSent(error),
        };
        let code = problem_code(status, &response);
        if status == 200 {
            return match self.valid_receipt(&response, &prepared.id) {
                Some((event_id, sequence)) => SubmitOutcome::Recorded { event_id, sequence },
                None => SubmitOutcome::UnusableReceipt,
            };
        }
        if status == 409 && code == "id_conflict" {
            return SubmitOutcome::IdConflict;
        }
        if (status == 410 || status == 412) && condition.is_some() {
            return SubmitOutcome::NotRecorded {
                code,
                message: if status == 412 {
                    "Something in your view changed since your last read, so the host recorded \
                     nothing. Read what is new, then decide again."
                } else {
                    "The host no longer accepts your saved reading position as a basis, so it \
                     recorded nothing. Read the board again, then decide again."
                },
            };
        }
        if [400, 401, 403, 413, 415, 422].contains(&status) {
            let message = match status {
                401 => "The host did not accept this credential. The credential is not shown. \
                        Nothing was recorded."
                    .to_owned(),
                403 => "The host refused: this credential may not post here, for example \
                        because its grant is read-only. That is the host's grant, not a \
                        participant's decision. Nothing was recorded."
                    .to_owned(),
                _ => format!("The host refused this post ({code}). Nothing was recorded."),
            };
            return SubmitOutcome::Refused { code, message };
        }
        SubmitOutcome::Unknown { status, code }
    }

    fn matches(&self, prepared: &Prepared, post: &Post) -> bool {
        let sent = parse_unique(&prepared.request_utf8).unwrap_or(Value::Null);
        json!(post.to) == sent["to"]
            && json!(post.text) == sent["body"]["text"]
            && json!(post.topic) == sent["body"]["topic"]
            && json!(post.re) == sent["body"]["re"]
    }

    /// HTTP Commons has no lookup by record id: the earlier attempt is found by reading
    /// the board.
    fn find_own(&mut self, _id: &str) -> Result<Lookup> {
        Ok(Lookup::ReadTheBoard)
    }

    fn delete_own(&mut self, _id: &str) -> Result<SubmitOutcome> {
        Err(refuse(
            "not_supported",
            "An HTTP Commons room never removes a recorded post, so there is nothing to delete. \
             Nothing was sent.",
        ))
    }

    fn pacing(&self) -> crate::pace::Report {
        self.paced.report()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct Answers(RefCell<Vec<(u16, String)>>);

    impl Wire for Answers {
        fn request(
            &self,
            _method: Method,
            _url: &str,
            _token: Option<&str>,
            _body: Option<&[u8]>,
            _headers: &[(&str, &str)],
        ) -> std::result::Result<(u16, Vec<u8>), WireError> {
            let (status, body) = self.0.borrow_mut().remove(0);
            Ok((status, body.into_bytes()))
        }
    }

    fn client() -> ClientFile {
        ClientFile {
            origin: "https://board.example".to_owned(),
            world: "civ:x".to_owned(),
            principal: "agent:a".to_owned(),
            token: "secret-token-value".to_owned(),
            members: Vec::new(),
        }
    }

    fn discovery(world: &str, capabilities: &[&str]) -> (u16, String) {
        (
            200,
            json!({"type": "world", "profile": PROFILE, "id": world, "title": "T",
                "capabilities": capabilities,
                "endpoints": {"events": "https://board.example/events",
                    "submit": "https://board.example/submit"},
                "history": {"visibility": "members"}, "limits": {}})
            .to_string(),
        )
    }

    #[test]
    fn capabilities_follow_discovery_and_delete_is_refused() {
        let wire = Answers(RefCell::new(vec![discovery(
            "civ:x",
            &["messages.submit", PREFIX_CONDITION],
        )]));
        let mut backend = HttpCommons::new(client(), None, &wire);
        let info = backend.discover().unwrap();
        assert!(info.capabilities.writes_open && info.capabilities.conditional_post);
        assert!(!info.capabilities.prefix_read && !info.capabilities.anonymous_read);
        assert!(info.capabilities.addressed_notes && !info.capabilities.author_delete);
        assert!(info.who_can_read.contains("addressing, not privacy"));
        // Cached: a second call sends nothing.
        assert_eq!(backend.discover().unwrap().title, "T");
        assert!(matches!(backend.find_own("x"), Ok(Lookup::ReadTheBoard)));
        assert_eq!(backend.delete_own("x").unwrap_err().code, "not_supported");
    }

    #[test]
    fn a_board_name_replaces_the_world_ids_in_a_mismatch() {
        let wire = Answers(RefCell::new(vec![discovery("civ:other", &[])]));
        let mut backend = HttpCommons::new(client(), Some("home".to_owned()), &wire);
        let error = backend.discover().unwrap_err();
        assert_eq!(error.code, "world_mismatch");
        assert!(
            error.message.contains("board \"home\""),
            "{}",
            error.message
        );
        assert!(!error.message.contains("civ:"), "{}", error.message);
    }
}
