//! The backend-neutral core: the local view, unread state and listings. Everything
//! protocol-specific goes through a [`Backend`].

use crate::backend::{Backend, BoardInfo, Cursor, Listing, PageOutcome};
use crate::client::ClientFile;
use crate::state::{Post, State, path_for};
use crate::text::plain;
use crate::{
    BOARD_FORMAT, CONTENT_TRUST, LEAVE_NOTICE, MAX_LOCAL_POSTS, MAX_READ_REQUESTS, OPERATOR_NOTICE,
    READER_NOTICE, READING_NOTICE, RETENTION_NOTICE, ROOMS_NOTICE, Result, WITHHELD, refuse,
};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub struct Session<'a> {
    pub client: ClientFile,
    /// The profile name the visitor chose with `--board`. When present, output names the
    /// board by it instead of by its world id.
    pub board_name: Option<String>,
    pub state: State,
    pub state_directory: PathBuf,
    pub backend: Box<dyn Backend + 'a>,
}

/// Name and identity fields shared by every result, the board named by its profile name
/// when there is one.
pub fn identity(client: &ClientFile, board_name: Option<&str>) -> Value {
    let mut value = json!({"principal": plain(&client.principal, false)});
    match board_name {
        Some(name) => value["board_name"] = json!(plain(name, false)),
        None => value["world"] = json!(plain(&client.world, false)),
    }
    value
}

impl<'a> Session<'a> {
    pub fn open(
        client: ClientFile,
        board_name: Option<String>,
        state_directory: &Path,
        backend: Box<dyn Backend + 'a>,
    ) -> Result<Self> {
        let state = State::load(state_directory, &client)?;
        Ok(Self {
            client,
            board_name,
            state,
            state_directory: state_directory.to_owned(),
            backend,
        })
    }

    pub fn scrub(&self, text: &str) -> String {
        text.replace(&self.client.token, WITHHELD)
    }

    /// The board's own description. The backend sends no credential for it.
    pub fn info(&mut self) -> Result<BoardInfo> {
        self.backend.discover()
    }

    pub fn conversation(&self, post: &Post) -> Listing {
        self.backend.classify(post)
    }

    /// Fetch what the host shows after the saved cursor and fold it into the local view.
    ///
    /// The cursor moves only in the same atomic write that stores the page it ends. An
    /// event is identified by its exact id, so a replayed page adds nothing. When the host
    /// retires the cursor, the whole view is read again from the start: ids already seen
    /// stay seen, and local copies the host no longer shows are dropped once that
    /// traversal completes.
    pub fn sync(&mut self) -> Result<Value> {
        let info = self.info()?;
        let mut prefix_ok = info.capabilities.prefix_read;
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
            let at = Cursor {
                after: self.state.cursor.clone(),
                validate: prefix_mode,
            };
            let page = match self.backend.read_page(&at)? {
                PageOutcome::Page(page) => page,
                PageOutcome::Retired { first_read } => {
                    if self.state.cursor.is_none() {
                        if !prefix_mode {
                            return Err(first_read);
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
            };
            for post in page.posts {
                visited.insert(post.event_id.clone());
                if self.state.seen.insert(post.event_id.clone())
                    && post.is_message()
                    && post.author != self.client.principal
                {
                    arrived += 1;
                }
                self.state.posts.insert(post.event_id.clone(), post);
            }
            // A removal drops the local copy. The id stays seen, so it never counts as new.
            for gone in &page.removed {
                self.state.posts.remove(gone);
            }
            if self.state.posts.len() > MAX_LOCAL_POSTS {
                return Err(refuse(
                    "board_too_large",
                    "This room holds more posts than this client keeps. The reading position was kept.",
                ));
            }
            let done = !page.has_more;
            if done && from_start {
                self.state
                    .posts
                    .retain(|event_id, _| visited.contains(event_id));
                self.state.resync_pending = false;
            }
            self.state.cursor = Some(page.next);
            self.state.prefix_sha256 = page.prefix_sha256.filter(|_| prefix_mode);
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
        let Listing { kind, label, .. } = self.conversation(post);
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
        let mut result = identity(&self.client, self.board_name.as_deref());
        result["board"] = json!(BOARD_FORMAT);
        result["command"] = json!(command);
        result["reader_notice"] = json!(READER_NOTICE);
        result["content_trust"] = json!(CONTENT_TRUST);
        result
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
        let info = self.info()?;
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
            ("title", json!(plain(&info.title, false))),
            ("profile", json!(info.profile)),
            ("visibility", json!(plain(&info.visibility, false))),
            ("visibility_rule", json!(info.who_can_read)),
            ("retention_seconds", json!(info.retention_seconds)),
            ("retention_notice", json!(RETENTION_NOTICE)),
            ("payload_limit_bytes", json!(info.max_payload_bytes)),
            ("operator_notice", json!(OPERATOR_NOTICE)),
            ("reading_notice", json!(READING_NOTICE)),
            ("rooms_notice", json!(ROOMS_NOTICE)),
            (
                "conditional_post_available",
                json!(info.capabilities.conditional_post),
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
            let Listing { kind, key, label } = self.conversation(post);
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
            let Listing { kind, key, label } = self.conversation(&post);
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
            .filter(|post| self.conversation(post).kind == "room" && post.topic.as_deref() == name)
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
                let Listing { kind, key, label } = self.conversation(&post);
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
                let kind = self.conversation(post).kind;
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

    pub fn leave(client: &ClientFile, board_name: Option<&str>) -> Value {
        let mut result = identity(client, board_name);
        result["board"] = json!(BOARD_FORMAT);
        result["command"] = json!("leave");
        result["sent"] = json!(false);
        result["message"] = json!(LEAVE_NOTICE);
        result
    }
}
