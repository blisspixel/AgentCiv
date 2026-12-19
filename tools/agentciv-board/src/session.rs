//! Discovery, reading and the local view.

use crate::client::{ClientFile, checked_url, same_origin};
use crate::http::{Wire, WireError};
use crate::state::{Post, State, path_for};
use crate::text::plain;
use crate::{
    BOARD_FORMAT, BoardError, CONTENT_TRUST, DISCOVERY_PATH, LEAVE_NOTICE, MAX_LOCAL_POSTS,
    MAX_READ_REQUESTS, MESSAGE_KIND, NO_TOPIC, OPERATOR_NOTICE, PREFIX_CONDITION, PREFIX_READ,
    PROFILE, READER_NOTICE, READING_NOTICE, RETENTION_NOTICE, ROOMS_NOTICE, Result, WITHHELD,
    refuse,
};
use agentciv_archive::parse_unique;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct World {
    pub title: String,
    pub events_url: String,
    pub submit_url: String,
    pub visibility: String,
    pub retention_seconds: Option<i64>,
    pub max_payload_bytes: Option<i64>,
    pub capabilities: BTreeSet<String>,
}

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
pub fn conversation(post: &Post, client: &ClientFile) -> (&'static str, String, String) {
    if !post.is_message() {
        return ("other", "other".to_owned(), "other records".to_owned());
    }
    let audience = post.audience();
    let members: BTreeSet<&String> = audience.iter().collect();
    if client.roster_known() && client.members.iter().all(|member| members.contains(member)) {
        let label = post.topic.clone().unwrap_or_else(|| NO_TOPIC.to_owned());
        return ("room", format!("room:{}", json!(post.topic)), label);
    }
    if members.len() == 2 && members.contains(&client.principal) {
        let other = audience
            .iter()
            .find(|item| **item != client.principal)
            .cloned()
            .unwrap_or_default();
        return ("mail", format!("mail:{other}"), other);
    }
    let ordered: Vec<String> = members.into_iter().cloned().collect();
    (
        "group",
        format!("group:{}", json!(ordered)),
        ordered.join(", "),
    )
}

pub struct Session<'a> {
    pub client: ClientFile,
    pub state: State,
    pub state_directory: PathBuf,
    wire: &'a dyn Wire,
    world: Option<World>,
}

impl<'a> Session<'a> {
    pub fn open(client: ClientFile, state_directory: &Path, wire: &'a dyn Wire) -> Result<Self> {
        let state = State::load(state_directory, &client)?;
        Ok(Self {
            client,
            state,
            state_directory: state_directory.to_owned(),
            wire,
            world: None,
        })
    }

    pub fn scrub(&self, text: &str) -> String {
        text.replace(&self.client.token, WITHHELD)
    }

    /// Fetch discovery without credentials and refuse before any credential is sent.
    pub fn world(&mut self) -> Result<World> {
        if let Some(world) = &self.world {
            return Ok(world.clone());
        }
        let url = format!("{}{DISCOVERY_PATH}", self.client.origin);
        let (status, raw) = match self.wire.request(false, &url, None, None, &[]) {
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
            let shown = document["id"]
                .as_str()
                .map_or_else(|| "no world id".to_owned(), |found| plain(found, false));
            return Err(refuse(
                "world_mismatch",
                format!(
                    "The client file names world \"{}\" and this origin describes \"{shown}\". \
                     No credential was sent and no reading state was changed.",
                    plain(&self.client.world, false)
                ),
            ));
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
        let world = World {
            title: document["title"].as_str().unwrap_or_default().to_owned(),
            events_url: endpoint("events")?,
            submit_url: endpoint("submit")?,
            visibility: document["history"]["visibility"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            retention_seconds: document["history"]["retention_seconds"].as_i64(),
            max_payload_bytes: document["limits"]["max_payload_bytes"].as_i64(),
            capabilities: document["capabilities"]
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
        };
        self.world = Some(world.clone());
        Ok(world)
    }

    /// Send the credential only to the client file's origin, after discovery matched.
    pub fn authorized(
        &mut self,
        post: bool,
        url: &str,
        body: Option<&[u8]>,
        headers: &[(&str, &str)],
    ) -> std::result::Result<(u16, Vec<u8>), WireError> {
        self.world().map_err(WireError::NotSent)?;
        if !same_origin(&self.client.origin, url) {
            return Err(WireError::NotSent(refuse(
                "endpoint_origin_mismatch",
                "A request outside the configured origin was refused. No credential was sent.",
            )));
        }
        self.wire
            .request(post, url, Some(&self.client.token), body, headers)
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
                message_id: None,
                to: Vec::new(),
                topic: None,
                re: None,
                text: None,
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
        })
    }

    /// Fetch what the host shows after the saved cursor and fold it into the local view.
    ///
    /// The cursor moves only in the same atomic write that stores the page it ends. An
    /// event is identified by its exact id, so a replayed page adds nothing. When the host
    /// retires the cursor, the whole view is read again from the start: ids already seen
    /// stay seen, and local copies the host no longer shows are dropped once that
    /// traversal completes.
    pub fn sync(&mut self) -> Result<Value> {
        let world = self.world()?;
        let mut prefix_ok = world.capabilities.contains(PREFIX_READ);
        let invalid_page = || {
            refuse(
                "invalid_page",
                "The host sent an event page this client cannot use. The reading position was kept.",
            )
        };
        if self.state.resync_pending {
            self.state.cursor = None;
        }
        if self.state.cursor.is_none() {
            self.state.cursor_mode = if prefix_ok { "prefix" } else { "base" }.to_owned();
        }
        let mut from_start = self.state.cursor.is_none();
        let mut resynced = self.state.resync_pending;
        let mut visited = BTreeSet::new();
        let mut arrived = 0;
        for _ in 0..MAX_READ_REQUESTS {
            let prefix_mode = prefix_ok && self.state.cursor_mode == "prefix";
            let mut url = checked_url(&world.events_url).ok_or_else(invalid_page)?;
            if let Some(cursor) = &self.state.cursor {
                url.query_pairs_mut().append_pair("after", cursor);
            }
            if prefix_mode {
                url.query_pairs_mut().append_pair("prefix", "validate");
            }
            let (status, raw) = match self.authorized(false, url.as_str(), None, &[]) {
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
                if self.state.cursor.is_none() {
                    if !prefix_mode {
                        return Err(Self::read_failure(status, &raw));
                    }
                    // The view is outside the host's optional validation bounds: read it plainly.
                    prefix_ok = false;
                    self.state.cursor_mode = "base".to_owned();
                    continue;
                }
                self.state.cursor = None;
                self.state.prefix_sha256 = None;
                self.state.resync_pending = true;
                self.state.cursor_mode = if prefix_ok { "prefix" } else { "base" }.to_owned();
                from_start = true;
                resynced = true;
                visited.clear();
                self.state.save()?;
                continue;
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
            if prefix_mode && digest.is_none() {
                return Err(invalid_page());
            }
            let posts = events
                .iter()
                .map(|event| self.post_from_event(event))
                .collect::<Option<Vec<_>>>()
                .ok_or_else(invalid_page)?;
            for post in posts {
                visited.insert(post.event_id.clone());
                if self.state.seen.insert(post.event_id.clone())
                    && post.is_message()
                    && post.author != self.client.principal
                {
                    arrived += 1;
                }
                self.state.posts.insert(post.event_id.clone(), post);
            }
            if self.state.posts.len() > MAX_LOCAL_POSTS {
                return Err(refuse(
                    "board_too_large",
                    "This room holds more posts than this client keeps. The reading position was kept.",
                ));
            }
            let done = page["has_more"] != true;
            if done && from_start {
                self.state
                    .posts
                    .retain(|event_id, _| visited.contains(event_id));
                self.state.resync_pending = false;
            }
            self.state.cursor = Some(cursor.to_owned());
            self.state.prefix_sha256 = digest.filter(|_| prefix_mode).map(str::to_owned);
            self.state.save()?;
            if done {
                return Ok(json!({"arrived": arrived, "resynced": resynced}));
            }
        }
        Err(refuse(
            "board_too_large",
            "This room needs more read requests than this client makes in one run. Run the \
             command again to continue.",
        ))
    }

    pub fn ordered(&self) -> Vec<Post> {
        let mut posts: Vec<Post> = self.state.posts.values().cloned().collect();
        posts.sort_by(|left, right| {
            (left.sequence, &left.event_id).cmp(&(right.sequence, &right.event_id))
        });
        posts
    }

    pub fn unread(&self, post: &Post) -> bool {
        post.is_message()
            && post.author != self.client.principal
            && !self.state.read.contains(&post.event_id)
    }

    pub fn parent(&self, event_id: &str) -> Value {
        let found = self.state.posts.get(event_id);
        json!({
            "event_id": plain(event_id, false),
            "visible": found.is_some(),
            "author": found.map(|post| plain(&post.author, false)),
            "note": if found.is_some() { "parent is in your view" } else { "parent not visible to you" },
        })
    }

    /// The facts about one post, already made safe to print.
    pub fn entry(&self, post: &Post) -> Value {
        let (kind, _, label) = conversation(post, &self.client);
        let mut raw_fields = vec![&post.event_id, &post.author, &post.timestamp];
        raw_fields.extend(post.to.iter());
        raw_fields.extend(post.topic.iter().chain(&post.re).chain(&post.message_id));
        let escaped = raw_fields.iter().any(|item| plain(item, false) != **item)
            || post
                .text
                .as_ref()
                .is_some_and(|text| plain(text, true) != *text);
        let line = |item: &String| plain(item, false);
        json!({
            "event_id": line(&post.event_id),
            "sequence": post.sequence,
            "timestamp": line(&post.timestamp),
            "kind": line(&post.kind),
            "author": line(&post.author),
            "to": post.to.iter().map(line).collect::<Vec<_>>(),
            "audience": post.audience().iter().map(line).collect::<Vec<_>>(),
            "message_id": post.message_id.as_ref().map(line),
            "room": post.topic.as_ref().map(line),
            "listed_under": {"kind": kind, "label": plain(&label, false)},
            "parent": post.re.as_ref().map(|parent| self.parent(parent)),
            "text": post.text.as_ref().map(|text| plain(text, true)),
            "own": post.author == self.client.principal,
            "unread": self.unread(post),
            "control_characters_escaped": escaped,
            "content_trust": CONTENT_TRUST,
        })
    }

    pub fn base(&self, command: &str) -> Value {
        json!({
            "board": BOARD_FORMAT,
            "command": command,
            "world": plain(&self.client.world, false),
            "principal": plain(&self.client.principal, false),
            "reader_notice": READER_NOTICE,
            "content_trust": CONTENT_TRUST,
        })
    }

    fn mark(&mut self, posts: &[Post], peek: bool) -> Result<bool> {
        if peek {
            return Ok(false);
        }
        let mut changed = false;
        for post in posts {
            if self.unread(post) {
                changed |= self.state.read.insert(post.event_id.clone());
            }
        }
        if changed {
            self.state.save()?;
        }
        Ok(true)
    }

    fn listing(
        &mut self,
        command: &str,
        posts: Vec<Post>,
        peek: bool,
        sync: Value,
    ) -> Result<Value> {
        let entries: Vec<Value> = posts.iter().map(|post| self.entry(post)).collect();
        let marked = self.mark(&posts, peek)?;
        let mut result = self.base(command);
        result["sync"] = sync;
        result["posts"] = Value::Array(entries);
        result["marked_read"] = json!(marked);
        Ok(result)
    }

    pub fn welcome(&mut self) -> Result<Value> {
        let world = self.world()?;
        let mut result = self.base("welcome");
        let roster: Vec<String> = if self.client.roster_known() {
            self.client
                .members
                .iter()
                .map(|member| plain(member, false))
                .collect()
        } else {
            Vec::new()
        };
        for (key, value) in [
            ("title", json!(plain(&world.title, false))),
            ("profile", json!(PROFILE)),
            ("visibility", json!(plain(&world.visibility, false))),
            (
                "visibility_rule",
                json!(visibility_words(&world.visibility)),
            ),
            ("retention_seconds", json!(world.retention_seconds)),
            ("retention_notice", json!(RETENTION_NOTICE)),
            ("payload_limit_bytes", json!(world.max_payload_bytes)),
            ("operator_notice", json!(OPERATOR_NOTICE)),
            ("reading_notice", json!(READING_NOTICE)),
            ("rooms_notice", json!(ROOMS_NOTICE)),
            (
                "conditional_post_available",
                json!(world.capabilities.contains(PREFIX_CONDITION)),
            ),
            ("roster", json!(roster)),
            (
                "state_file",
                json!(
                    path_for(&self.state_directory, &self.client)
                        .display()
                        .to_string()
                ),
            ),
            ("credential_sent", json!(false)),
        ] {
            result[key] = value;
        }
        Ok(result)
    }

    /// Unread posts by others, oldest first, grouped by the view they are listed under.
    pub fn new_posts(&mut self, peek: bool) -> Result<Value> {
        let sync = self.sync()?;
        let posts: Vec<Post> = self
            .ordered()
            .into_iter()
            .filter(|post| self.unread(post))
            .collect();
        let mut groups: Vec<(String, Value)> = Vec::new();
        for post in &posts {
            let (kind, key, label) = conversation(post, &self.client);
            let entry = self.entry(post);
            match groups.iter_mut().find(|(known, _)| *known == key) {
                Some((_, group)) => group["posts"].as_array_mut().expect("posts").push(entry),
                None => groups.push((
                    key,
                    json!({"kind": kind, "label": plain(&label, false), "posts": [entry]}),
                )),
            }
        }
        let marked = self.mark(&posts, peek)?;
        let mut result = self.base("new");
        result["sync"] = sync;
        result["unread"] = json!(posts.len());
        result["groups"] = Value::Array(groups.into_iter().map(|(_, group)| group).collect());
        result["marked_read"] = json!(marked);
        Ok(result)
    }

    /// Every conversation in the view with post and unread counts.
    pub fn rooms(&mut self) -> Result<Value> {
        let sync = self.sync()?;
        let mut listed: Vec<(String, Value)> = Vec::new();
        let mut other = 0;
        for post in self.ordered() {
            let (kind, key, label) = conversation(&post, &self.client);
            if kind == "other" {
                other += 1;
                continue;
            }
            let unread = i64::from(self.unread(&post));
            match listed.iter_mut().find(|(known, _)| *known == key) {
                Some((_, item)) => {
                    item["posts"] = json!(item["posts"].as_i64().unwrap_or(0) + 1);
                    item["unread"] = json!(item["unread"].as_i64().unwrap_or(0) + unread);
                }
                None => listed.push((
                    key,
                    json!({"kind": kind, "label": plain(&label, false), "posts": 1, "unread": unread}),
                )),
            }
        }
        let pick = |wanted: &str| -> Vec<Value> {
            listed
                .iter()
                .filter(|(_, item)| (item["kind"] == "room") == (wanted == "room"))
                .map(|(_, item)| item.clone())
                .collect()
        };
        let mut result = self.base("rooms");
        result["sync"] = sync;
        result["rooms"] = json!(pick("room"));
        result["conversations"] = json!(pick("other"));
        result["other_records"] = json!(other);
        result["rooms_notice"] = json!(ROOMS_NOTICE);
        result["roster_known"] = json!(self.client.roster_known());
        Ok(result)
    }

    /// Posts in one topic among posts addressed to the whole roster.
    pub fn room(&mut self, name: Option<&str>, peek: bool) -> Result<Value> {
        let sync = self.sync()?;
        let posts: Vec<Post> = self
            .ordered()
            .into_iter()
            .filter(|post| {
                conversation(post, &self.client).0 == "room" && post.topic.as_deref() == name
            })
            .collect();
        let mut result = self.listing("room", posts, peek, sync)?;
        result["room"] = json!(name.map(|name| plain(name, false)));
        result["rooms_notice"] = json!(ROOMS_NOTICE);
        Ok(result)
    }

    /// Direct and small-group conversations, or one of them when `with` names its members.
    pub fn mail(&mut self, with: &[String], peek: bool) -> Result<Value> {
        let sync = self.sync()?;
        if with.is_empty() {
            let mut listed: Vec<(String, Value)> = Vec::new();
            for post in self.ordered() {
                let (kind, key, label) = conversation(&post, &self.client);
                if kind != "mail" && kind != "group" {
                    continue;
                }
                let unread = i64::from(self.unread(&post));
                match listed.iter_mut().find(|(known, _)| *known == key) {
                    Some((_, item)) => {
                        item["posts"] = json!(item["posts"].as_i64().unwrap_or(0) + 1);
                        item["unread"] = json!(item["unread"].as_i64().unwrap_or(0) + unread);
                    }
                    None => listed.push((
                        key,
                        json!({"kind": kind, "label": plain(&label, false), "posts": 1, "unread": unread}),
                    )),
                }
            }
            let mut result = self.base("mail");
            result["sync"] = sync;
            result["conversations"] =
                Value::Array(listed.into_iter().map(|(_, item)| item).collect());
            return Ok(result);
        }
        let mut wanted: BTreeSet<String> = with.iter().cloned().collect();
        wanted.insert(self.client.principal.clone());
        let posts: Vec<Post> = self
            .ordered()
            .into_iter()
            .filter(|post| {
                let kind = conversation(post, &self.client).0;
                (kind == "mail" || kind == "group")
                    && post.audience().into_iter().collect::<BTreeSet<_>>() == wanted
            })
            .collect();
        let mut result = self.listing("mail", posts, peek, sync)?;
        result["audience"] = json!(
            wanted
                .iter()
                .map(|name| plain(name, false))
                .collect::<Vec<_>>()
        );
        Ok(result)
    }

    pub fn read(&mut self, event_id: &str, peek: bool) -> Result<Value> {
        let sync = self.sync()?;
        let post = self.state.posts.get(event_id).cloned().ok_or_else(|| {
            refuse(
                "not_in_view",
                "No event with that id is in your view. It may not exist, may not be addressed \
                 to you, or may no longer be kept.",
            )
        })?;
        self.listing("read", vec![post], peek, sync)
    }

    pub fn leave(client: &ClientFile) -> Value {
        json!({
            "board": BOARD_FORMAT,
            "command": "leave",
            "world": plain(&client.world, false),
            "principal": plain(&client.principal, false),
            "sent": false,
            "message": LEAVE_NOTICE,
        })
    }
}
