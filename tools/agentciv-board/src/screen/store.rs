//! The screen's own local file: theme and layout choices, and for each board its drafts,
//! mutes, highlights and bookmarks. It is kept in the state directory, written in one
//! atomic replace, owner-only on Linux and macOS, and never sent anywhere.
//!
//! Everything in it belongs to one board by that board's profile name, so a draft never
//! moves to another board.

use agentciv_archive::parse_unique;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub const STORE_FILE: &str = "screen.json";
pub const STORE_FORMAT: &str = "agentciv-board-screen/0.1-draft";
pub const MAX_STORE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_HIGHLIGHTS: usize = 32;
pub const MAX_LIST: usize = 5000;

/// One unsent draft, kept for one conversation on one board.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SavedDraft {
    pub text: String,
    /// `post`, `reply` or `private`.
    pub mode: String,
    pub re: Option<String>,
    pub to: Vec<String>,
    pub everyone: bool,
    pub room: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BoardLocal {
    #[serde(default)]
    pub theme: Option<String>,
    #[serde(default)]
    pub drafts: BTreeMap<String, SavedDraft>,
    /// Author keys or principals hidden on this machine. Nobody is told.
    #[serde(default)]
    pub muted: BTreeSet<String>,
    #[serde(default)]
    pub highlights: Vec<String>,
    #[serde(default)]
    pub bookmarks: BTreeSet<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Store {
    pub format: String,
    #[serde(default)]
    pub theme: Option<String>,
    #[serde(default)]
    pub layout: Option<u8>,
    #[serde(default)]
    pub boards: BTreeMap<String, BoardLocal>,
    #[serde(skip)]
    pub path: PathBuf,
}

impl Default for Store {
    fn default() -> Self {
        Self {
            format: STORE_FORMAT.to_owned(),
            theme: None,
            layout: None,
            boards: BTreeMap::new(),
            path: PathBuf::new(),
        }
    }
}

fn unusable(detail: &str) -> String {
    format!(
        "the screen file ({STORE_FILE}) was not used: {detail}; a fresh one is kept in memory and saved over it only when you change something"
    )
}

impl Store {
    /// Load the store from `directory`, or start an empty one. A file that cannot be used
    /// is reported, and left as it is until something is changed.
    pub fn load(directory: &Path) -> (Self, Option<String>) {
        let path = directory.join(STORE_FILE);
        let fresh = Self {
            path: path.clone(),
            ..Self::default()
        };
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return (fresh, None),
            Err(_) => return (fresh, Some(unusable("it could not be read"))),
        };
        if bytes.len() > MAX_STORE_BYTES {
            return (fresh, Some(unusable("it is too large")));
        }
        let parsed = std::str::from_utf8(&bytes)
            .ok()
            .and_then(|text| parse_unique(text).ok())
            .and_then(|value| serde_json::from_value::<Self>(value).ok());
        match parsed {
            Some(store) if store.format == STORE_FORMAT => (Self { path, ..store }, None),
            Some(_) => (fresh, Some(unusable("it has another format"))),
            None => (
                fresh,
                Some(unusable("it is not a screen file this client wrote")),
            ),
        }
    }

    pub fn board(&mut self, name: &str) -> &mut BoardLocal {
        self.boards.entry(name.to_owned()).or_default()
    }

    pub fn board_ref(&self, name: &str) -> Option<&BoardLocal> {
        self.boards.get(name)
    }

    /// Write the whole file in one atomic replace.
    pub fn save(&self) -> Result<(), String> {
        let failed = || format!("the screen file ({STORE_FILE}) could not be written");
        let bytes = serde_json::to_vec_pretty(self).map_err(|_| failed())?;
        if bytes.len() > MAX_STORE_BYTES {
            return Err(format!(
                "the screen file ({STORE_FILE}) would be larger than 4 MiB, so it was not written"
            ));
        }
        write_private(&self.path, &bytes).map_err(|_| failed())
    }
}

/// Write a file in one atomic replace, creating its directory. On Unix the file is mode
/// 600 and a new directory mode 700; on Windows both take the parent directory's access list.
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
        && !parent.is_dir()
    {
        std::fs::create_dir_all(parent)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))?;
        }
    }
    // A new temporary file with a random name, never one already there (see
    // `replace_private` for exactly what that refuses).
    crate::state::replace_private(path, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_store_round_trips_and_keeps_boards_apart() {
        let directory = tempfile::tempdir().unwrap();
        let nested = directory.path().join("state");
        let (mut store, problem) = Store::load(&nested);
        assert!(problem.is_none());
        store.theme = Some("amber".to_owned());
        store.layout = Some(3);
        store.board("home").drafts.insert(
            "room:null".to_owned(),
            SavedDraft {
                text: "hello".to_owned(),
                mode: "post".to_owned(),
                everyone: true,
                ..SavedDraft::default()
            },
        );
        store.board("square").muted.insert("fp:x".to_owned());
        store.save().unwrap();
        let (again, problem) = Store::load(&nested);
        assert!(problem.is_none());
        assert_eq!(again.theme.as_deref(), Some("amber"));
        assert_eq!(again.board_ref("home").unwrap().drafts.len(), 1);
        assert!(again.board_ref("square").unwrap().drafts.is_empty());
        assert!(again.board_ref("other").is_none());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(nested.join(STORE_FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn a_save_leaves_a_file_at_the_old_temporary_name_alone() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(STORE_FILE);
        // Before, the store wrote through a fixed screen.tmp, truncating whatever was there.
        let stale = path.with_extension("tmp");
        std::fs::write(&stale, b"not ours").unwrap();
        write_private(&path, b"{}").unwrap();
        assert_eq!(std::fs::read(&stale).unwrap(), b"not ours");
        assert_eq!(std::fs::read(&path).unwrap(), b"{}");
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 2);
    }

    #[test]
    fn an_unusable_store_is_reported_and_left_alone() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(STORE_FILE);
        for (bytes, why) in [
            (b"{".to_vec(), "not a screen file"),
            (
                br#"{"format": "other/1", "boards": {}}"#.to_vec(),
                "another format",
            ),
            (
                br#"{"format": "agentciv-board-screen/0.1-draft", "token": "x"}"#.to_vec(),
                "not a screen file",
            ),
            (vec![b' '; MAX_STORE_BYTES + 1], "too large"),
        ] {
            std::fs::write(&path, &bytes).unwrap();
            let (store, problem) = Store::load(directory.path());
            assert!(problem.unwrap().contains(why));
            assert!(store.boards.is_empty());
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
        }
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        let (store, problem) = Store::load(directory.path());
        assert!(problem.unwrap().contains("could not be read"));
        assert!(store.save().is_err());
    }
}
