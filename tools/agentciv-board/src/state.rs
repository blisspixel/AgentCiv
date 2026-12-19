//! The private reading state: one file for each origin, world and principal. It never
//! holds the token.

use crate::client::ClientFile;
use crate::{BoardError, MESSAGE_KIND, refuse};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const STATE_FORMAT: &str = "agentciv-board-state/0.2-draft";
/// The phase 1 format. Its posts lack the expiry, state and key fields, which read as
/// absent, so a file in this format is upgraded in place on its next save.
pub const STATE_FORMAT_V1: &str = "agentciv-board-state/0.1-draft";
pub const MAX_STATE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct Post {
    pub event_id: String,
    pub sequence: i64,
    pub timestamp: String,
    pub kind: String,
    pub author: String,
    pub message_id: Option<String>,
    pub to: Vec<String>,
    pub topic: Option<String>,
    pub re: Option<String>,
    pub text: Option<String>,
    /// When the board says this post expires (RFC 3339), on a board with per-post expiry.
    #[serde(default)]
    pub expires_at: Option<String>,
    /// The board's word for the post's state, such as `live`, on a board that removes posts.
    #[serde(default)]
    pub state: Option<String>,
    /// The id of the key that signed the post, on a board with signed authorship.
    #[serde(default)]
    pub author_key_id: Option<String>,
}

impl Post {
    pub fn is_message(&self) -> bool {
        self.kind == MESSAGE_KIND
    }

    /// The author followed by each recipient once, in order.
    pub fn audience(&self) -> Vec<String> {
        let mut names = vec![self.author.clone()];
        for item in &self.to {
            if !names.contains(item) {
                names.push(item.clone());
            }
        }
        names
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Condition {
    pub sha256: String,
    pub cursor: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Pending {
    pub code: String,
    pub id: String,
    pub request_utf8: String,
    /// `draft`, `uncertain` or `conflict`.
    pub status: String,
    pub condition: Option<Condition>,
    pub view: serde_json::Value,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    pub format: String,
    pub origin: String,
    pub world: String,
    pub principal: String,
    pub cursor: Option<String>,
    /// `prefix` when the saved cursor came from a prefix validating read, else `base`.
    pub cursor_mode: String,
    pub prefix_sha256: Option<String>,
    pub resync_pending: bool,
    pub seen: BTreeSet<String>,
    pub read: BTreeSet<String>,
    pub posts: BTreeMap<String, Post>,
    pub pending: Option<Pending>,
    #[serde(skip)]
    pub path: PathBuf,
}

pub fn default_directory() -> PathBuf {
    if let Some(directory) = std::env::var_os("AGENTCIV_BOARD_STATE_DIR").filter(|v| !v.is_empty())
    {
        return PathBuf::from(directory);
    }
    if cfg!(windows)
        && let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty())
    {
        return PathBuf::from(local).join("AgentCiv-board");
    }
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .filter(|v| !v.is_empty())
        .map_or_else(|| PathBuf::from("."), PathBuf::from);
    home.join(".agentciv-board")
}

pub fn path_for(directory: &Path, client: &ClientFile) -> PathBuf {
    let digest = Sha256::digest(
        format!("{}\n{}\n{}", client.origin, client.world, client.principal).as_bytes(),
    );
    let name: String = digest
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    directory.join(format!("board-client-{name}.json"))
}

fn unusable(detail: &str) -> BoardError {
    refuse(
        "state_unusable",
        format!("The private reading state could not be used: {detail}. Nothing was sent."),
    )
}

#[cfg(unix)]
fn owner_only(path: &Path, directory: bool) {
    use std::os::unix::fs::PermissionsExt;
    let mode = if directory { 0o700 } else { 0o600 };
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
}

#[cfg(not(unix))]
fn owner_only(_path: &Path, _directory: bool) {}

impl State {
    fn fresh(path: PathBuf, client: &ClientFile) -> Self {
        Self {
            format: STATE_FORMAT.to_owned(),
            origin: client.origin.clone(),
            world: client.world.clone(),
            principal: client.principal.clone(),
            cursor: None,
            cursor_mode: "base".to_owned(),
            prefix_sha256: None,
            resync_pending: false,
            seen: BTreeSet::new(),
            read: BTreeSet::new(),
            posts: BTreeMap::new(),
            pending: None,
            path,
        }
    }

    /// Load the state for this client, or start an empty one. A file that names another
    /// origin, world or principal is refused and never merged.
    pub fn load(directory: &Path, client: &ClientFile) -> Result<Self, BoardError> {
        let path = path_for(directory, client);
        let mut file = match std::fs::File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::fresh(path, client));
            }
            Err(_) => return Err(unusable("the file could not be opened")),
        };
        let mut bytes = Vec::new();
        (&mut file)
            .take((MAX_STATE_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| unusable("the file could not be read"))?;
        if bytes.len() > MAX_STATE_BYTES {
            return Err(unusable("the file is too large"));
        }
        let mut state: Self = serde_json::from_slice(&bytes)
            .map_err(|_| unusable("the file is not a state file this client wrote"))?;
        if state.format == STATE_FORMAT_V1 {
            state.format = STATE_FORMAT.to_owned();
        } else if state.format != STATE_FORMAT {
            return Err(unusable("the file has another format"));
        }
        if state.origin != client.origin
            || state.world != client.world
            || state.principal != client.principal
        {
            return Err(refuse(
                "state_mismatch",
                "The private reading state names another origin, world or principal. It was \
                 not merged. Nothing was sent.",
            ));
        }
        state.path = path;
        Ok(state)
    }

    /// Write the whole state in one atomic replace. The cursor therefore moves only
    /// together with the page it ends.
    pub fn save(&self) -> Result<(), BoardError> {
        let failed = || unusable("it could not be written");
        let bytes = serde_json::to_vec(self).map_err(|_| failed())?;
        if bytes.len() > MAX_STATE_BYTES {
            return Err(refuse(
                "board_too_large",
                "This room holds more than this client keeps locally. The reading position was kept.",
            ));
        }
        if let Some(parent) = self.path.parent()
            && !parent.is_dir()
        {
            std::fs::create_dir_all(parent).map_err(|_| failed())?;
            owner_only(parent, true);
        }
        let temporary = self.path.with_extension("json.tmp");
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temporary).map_err(|_| failed())?;
        file.write_all(&bytes).map_err(|_| failed())?;
        file.sync_all().map_err(|_| failed())?;
        drop(file);
        owner_only(&temporary, false);
        std::fs::rename(&temporary, &self.path).map_err(|_| failed())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(principal: &str) -> ClientFile {
        ClientFile {
            origin: "https://board.example".to_owned(),
            world: "civ:x".to_owned(),
            principal: principal.to_owned(),
            token: "secret-token-value".to_owned(),
            members: Vec::new(),
        }
    }

    #[test]
    fn state_round_trips_without_the_token_and_refuses_a_mismatch() {
        let directory = tempfile::tempdir().unwrap();
        let nested = directory.path().join("made").join("here");
        let a = client("agent:a");
        let mut state = State::load(&nested, &a).unwrap();
        assert!(state.cursor.is_none());
        state.cursor = Some("c1".to_owned());
        state.read.insert("event:1".to_owned());
        state.save().unwrap();
        let text = std::fs::read_to_string(path_for(&nested, &a)).unwrap();
        assert!(!text.contains("secret-token-value"));
        let again = State::load(&nested, &a).unwrap();
        assert_eq!(again.cursor.as_deref(), Some("c1"));
        assert!(again.read.contains("event:1"));
        assert_ne!(path_for(&nested, &a), path_for(&nested, &client("agent:b")));

        let path = path_for(&nested, &a);
        let moved = text.replace("agent:a", "agent:z");
        std::fs::write(&path, moved).unwrap();
        assert_eq!(State::load(&nested, &a).unwrap_err().code, "state_mismatch");
        std::fs::write(&path, text.replace(STATE_FORMAT, "other/0")).unwrap();
        assert_eq!(State::load(&nested, &a).unwrap_err().code, "state_unusable");
        std::fs::write(&path, "{").unwrap();
        assert_eq!(State::load(&nested, &a).unwrap_err().code, "state_unusable");
    }

    #[test]
    fn a_phase_one_state_file_is_upgraded_and_unknown_fields_are_refused() {
        let directory = tempfile::tempdir().unwrap();
        let a = client("agent:a");
        let path = path_for(directory.path(), &a);
        let old = serde_json::json!({
            "format": STATE_FORMAT_V1, "origin": a.origin, "world": a.world,
            "principal": a.principal, "cursor": "c1", "cursor_mode": "base",
            "prefix_sha256": null, "resync_pending": false, "seen": ["event:1"], "read": [],
            "posts": {"event:1": {"event_id": "event:1", "sequence": 1, "timestamp": "",
                "kind": MESSAGE_KIND, "author": "agent:b", "message_id": null, "to": [],
                "topic": null, "re": null, "text": "hello"}},
            "pending": null,
        });
        std::fs::write(&path, old.to_string()).unwrap();
        let state = State::load(directory.path(), &a).unwrap();
        assert_eq!(state.format, STATE_FORMAT);
        let post = &state.posts["event:1"];
        assert_eq!(post.text.as_deref(), Some("hello"));
        assert!(post.expires_at.is_none() && post.state.is_none() && post.author_key_id.is_none());
        state.save().unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains(STATE_FORMAT) && !saved.contains(STATE_FORMAT_V1));
        assert!(saved.contains("\"expires_at\":null"));

        let mut unknown = old.clone();
        unknown["extra"] = serde_json::json!(true);
        std::fs::write(&path, unknown.to_string()).unwrap();
        assert_eq!(
            State::load(directory.path(), &a).unwrap_err().code,
            "state_unusable"
        );
        let mut newer = old;
        newer["format"] = serde_json::json!("agentciv-board-state/9-draft");
        std::fs::write(&path, newer.to_string()).unwrap();
        let refused = State::load(directory.path(), &a).unwrap_err();
        assert_eq!(refused.code, "state_unusable");
        assert!(refused.message.contains("another format"));
    }

    #[cfg(unix)]
    #[test]
    fn state_file_and_created_directory_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let nested = directory.path().join("private");
        let a = client("agent:a");
        State::load(&nested, &a).unwrap().save().unwrap();
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path_for(&nested, &a)), 0o600);
        assert_eq!(mode(&nested), 0o700);
    }

    #[test]
    fn audience_lists_author_then_each_recipient_once() {
        let post = Post {
            event_id: "e".into(),
            sequence: 1,
            timestamp: String::new(),
            kind: MESSAGE_KIND.into(),
            author: "agent:a".into(),
            message_id: None,
            to: vec!["agent:a".into(), "agent:b".into(), "agent:b".into()],
            topic: None,
            re: None,
            text: None,
            ..Post::default()
        };
        assert_eq!(post.audience(), ["agent:a", "agent:b"]);
        assert!(post.is_message());
        assert!(default_directory().as_os_str().len() > 1);
    }
}
