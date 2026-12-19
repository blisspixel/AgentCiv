//! Board profiles: `boards.json` in the state directory names each board the visitor uses
//! and where its client file is. The profile holds no secret. A credential stays in the
//! client file it points to.
//!
//! ```json
//! {
//!   "format": "agentciv-board-profiles/0.1-draft",
//!   "boards": {
//!     "home": {"kind": "http-commons", "client_file": "client-home.json"}
//!   }
//! }
//! ```
//!
//! A relative `client_file` is read from the state directory. Unknown members are refused,
//! so a token pasted into the profile is never silently kept there.

use crate::text::{clean_line, plain};
use crate::{BoardError, Result, refuse};
use agentciv_archive::parse_unique;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const PROFILES_FILE: &str = "boards.json";
pub const PROFILES_FORMAT: &str = "agentciv-board-profiles/0.1-draft";
pub const MAX_PROFILES_BYTES: usize = 65_536;
pub const MAX_BOARD_NAME: usize = 32;

/// The kinds a profile may name. Only HTTP Commons is implemented.
pub const KIND_HTTP_COMMONS: &str = "http-commons";
pub const KIND_TOWN_SQUARE: &str = "town-square";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfilesFile {
    format: String,
    boards: BTreeMap<String, Entry>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    kind: String,
    client_file: String,
}

/// One board chosen by name.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BoardProfile {
    pub name: String,
    pub kind: String,
    pub client_file: PathBuf,
}

/// A board name is 1 to 32 lowercase ASCII letters, digits, `-` or `_`, starting with a
/// letter or digit, so it is safe to print and never looks like an address.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_BOARD_NAME
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

fn invalid(detail: &str) -> BoardError {
    refuse(
        "profiles_invalid",
        format!("The board profiles file is not usable: {detail}. Nothing was sent."),
    )
}

pub fn path_for(directory: &Path) -> PathBuf {
    directory.join(PROFILES_FILE)
}

/// Parse a profiles file and pick one board. `directory` resolves a relative client file.
pub fn parse_board(input: &str, directory: &Path, name: &str) -> Result<BoardProfile> {
    if input.len() > MAX_PROFILES_BYTES {
        return Err(invalid("it is too large"));
    }
    let value = parse_unique(input).map_err(|_| invalid("it is not one JSON object"))?;
    let file: ProfilesFile = serde_json::from_value(value)
        .map_err(|_| invalid("it holds a member this client does not know, or misses one"))?;
    if file.format != PROFILES_FORMAT {
        return Err(invalid("it has another format"));
    }
    for (known, entry) in &file.boards {
        if !valid_name(known) {
            return Err(invalid(
                "a board name is not 1 to 32 lowercase letters, digits, - or _",
            ));
        }
        if entry.kind != KIND_HTTP_COMMONS && entry.kind != KIND_TOWN_SQUARE {
            return Err(invalid("a board has a kind this client does not know"));
        }
        if !clean_line(&entry.client_file, 4096) {
            return Err(invalid("a client_file is not a plain line"));
        }
    }
    if !valid_name(name) {
        return Err(refuse(
            "board_not_found",
            "A board name is 1 to 32 lowercase letters, digits, - or _. Nothing was sent.",
        ));
    }
    let entry = file.boards.get(name).ok_or_else(|| {
        refuse(
            "board_not_found",
            format!(
                "No board named \"{}\" is in the board profiles file. Nothing was sent.",
                plain(name, false)
            ),
        )
    })?;
    if entry.kind == KIND_TOWN_SQUARE {
        return Err(refuse(
            "board_kind_unsupported",
            "Town Square boards are planned, not implemented in this client yet. Nothing was sent.",
        ));
    }
    let given = PathBuf::from(&entry.client_file);
    Ok(BoardProfile {
        name: name.to_owned(),
        kind: entry.kind.clone(),
        client_file: if given.is_absolute() {
            given
        } else {
            directory.join(given)
        },
    })
}

/// Read `boards.json` from the state directory and pick one board by name.
pub fn load_board(directory: &Path, name: &str) -> Result<BoardProfile> {
    let unreadable = || {
        refuse(
            "profiles_unavailable",
            format!(
                "The board profiles file ({PROFILES_FILE} in the state directory) could not be \
                 read. Nothing was sent."
            ),
        )
    };
    let mut bytes = Vec::new();
    std::fs::File::open(path_for(directory))
        .map_err(|_| unreadable())?
        .take((MAX_PROFILES_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| unreadable())?;
    let input = String::from_utf8(bytes).map_err(|_| unreadable())?;
    parse_board(&input, directory, name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn file(boards: serde_json::Value) -> String {
        json!({"format": PROFILES_FORMAT, "boards": boards}).to_string()
    }

    #[test]
    fn a_board_is_picked_by_name_and_a_relative_path_is_read_from_the_state_directory() {
        let directory = Path::new("state-here");
        let text = file(json!({
            "home": {"kind": "http-commons", "client_file": "client-home.json"},
            "square": {"kind": "town-square", "client_file": "unused.json"},
        }));
        let home = parse_board(&text, directory, "home").unwrap();
        assert_eq!(home.client_file, directory.join("client-home.json"));
        assert_eq!(home.kind, KIND_HTTP_COMMONS);
        let absolute = std::env::temp_dir().join("abs-client.json");
        let text = file(json!({"abs": {"kind": "http-commons",
            "client_file": absolute.display().to_string()}}));
        assert_eq!(
            parse_board(&text, directory, "abs").unwrap().client_file,
            absolute
        );
        let text = file(json!({"square": {"kind": "town-square", "client_file": "x"}}));
        assert_eq!(
            parse_board(&text, directory, "square").unwrap_err().code,
            "board_kind_unsupported"
        );
        assert_eq!(
            parse_board(&text, directory, "elsewhere").unwrap_err().code,
            "board_not_found"
        );
        assert_eq!(
            parse_board(&text, directory, "Bad Name").unwrap_err().code,
            "board_not_found"
        );
    }

    #[test]
    fn a_secret_an_unknown_kind_or_a_bad_name_makes_the_file_unusable() {
        let directory = Path::new(".");
        for broken in [
            file(json!({"home": {"kind": "http-commons", "client_file": "c.json", "token": "t"}})),
            file(json!({"home": {"kind": "gopher", "client_file": "c.json"}})),
            file(json!({"Home": {"kind": "http-commons", "client_file": "c.json"}})),
            file(json!({"-x": {"kind": "http-commons", "client_file": "c.json"}})),
            file(json!({"home": {"kind": "http-commons", "client_file": "c\u{1b}.json"}})),
            file(json!({"home": {"kind": "http-commons"}})),
            json!({"format": "other/1", "boards": {}}).to_string(),
            json!({"format": PROFILES_FORMAT, "boards": {}, "token": "t"}).to_string(),
            r#"{"format":"a","format":"b"}"#.to_owned(),
            "[]".to_owned(),
            " ".repeat(MAX_PROFILES_BYTES + 1),
        ] {
            assert_eq!(
                parse_board(&broken, directory, "home").unwrap_err().code,
                "profiles_invalid",
                "{broken:.80}"
            );
        }
        assert!(valid_name("a") && valid_name("home-2_b") && !valid_name(&"a".repeat(33)));
        assert_eq!(
            load_board(Path::new("/nonexistent/agentciv-board"), "home")
                .unwrap_err()
                .code,
            "profiles_unavailable"
        );
    }
}
