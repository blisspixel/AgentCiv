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
//!
//! A `town-square` board takes no client file, because Town Square is read without any
//! credential. Its origin is the compiled-in public square; an `origin` member may point
//! it at a loopback address for tests and nowhere else. The name `square` reaches the
//! built-in square when the profiles file has no board of that name, or no file exists.

use crate::client::checked_url;
use crate::text::{clean_line, plain};
use crate::town_square::{SQUARE_NAME, SQUARE_ORIGIN};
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

/// The kinds a profile may name. Town Square is implemented for reading only.
pub const KIND_HTTP_COMMONS: &str = "http-commons";
pub const KIND_TOWN_SQUARE: &str = "town-square";
pub const KIND_DEMO: &str = "fictional-demo";
pub const DEMO_NAME: &str = "demo";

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
    client_file: Option<String>,
    origin: Option<String>,
}

/// Where a chosen board is reached.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Target {
    /// An HTTP Commons board, through the client file at this path.
    ClientFile(PathBuf),
    /// A Town Square board at this origin, read without any credential.
    Square(String),
    /// Built-in offline fictional demonstration board. Never touches network or disk.
    Demo,
}

/// One board chosen by name.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BoardProfile {
    pub name: String,
    pub kind: String,
    pub target: Target,
}

impl BoardProfile {
    /// The built-in public square.
    pub fn built_in_square() -> Self {
        Self {
            name: SQUARE_NAME.to_owned(),
            kind: KIND_TOWN_SQUARE.to_owned(),
            target: Target::Square(SQUARE_ORIGIN.to_owned()),
        }
    }

    /// Built-in offline fictional board for first-visit practice without an account.
    pub fn built_in_demo() -> Self {
        Self {
            name: DEMO_NAME.to_owned(),
            kind: KIND_DEMO.to_owned(),
            target: Target::Demo,
        }
    }
}

/// A loopback origin with no path, for pointing a Town Square board at a local test host.
fn loopback_origin(value: &str) -> Option<String> {
    let url = checked_url(value)?;
    let loopback = crate::client::loopback(url.host_str()?);
    (loopback && url.path() == "/" && url.query().is_none())
        .then(|| url.origin().ascii_serialization())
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

/// Parse and check a whole profiles file. Every entry is checked, not only the one asked for.
fn parse_file(input: &str) -> Result<ProfilesFile> {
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
        match entry.kind.as_str() {
            KIND_HTTP_COMMONS => {
                let file = entry
                    .client_file
                    .as_deref()
                    .ok_or_else(|| invalid("an http-commons board has no client_file"))?;
                if !clean_line(file, 4096) {
                    return Err(invalid("a client_file is not a plain line"));
                }
                if entry.origin.is_some() {
                    return Err(invalid(
                        "an http-commons board takes its origin from its client file",
                    ));
                }
            }
            KIND_TOWN_SQUARE => {
                if entry.client_file.is_some() {
                    return Err(invalid(
                        "a town-square board takes no client_file, because it never uses a \
                         credential",
                    ));
                }
                if entry
                    .origin
                    .as_deref()
                    .is_some_and(|origin| loopback_origin(origin).is_none())
                {
                    return Err(invalid(
                        "a town-square origin may only be a loopback address, for tests",
                    ));
                }
            }
            _ => return Err(invalid("a board has a kind this client does not know")),
        }
    }
    Ok(file)
}

fn profile_of(name: &str, entry: &Entry, directory: &Path) -> BoardProfile {
    let target = if entry.kind == KIND_TOWN_SQUARE {
        Target::Square(
            entry
                .origin
                .as_deref()
                .and_then(loopback_origin)
                .unwrap_or_else(|| SQUARE_ORIGIN.to_owned()),
        )
    } else {
        let given = PathBuf::from(entry.client_file.as_deref().unwrap_or_default());
        Target::ClientFile(if given.is_absolute() {
            given
        } else {
            directory.join(given)
        })
    };
    BoardProfile {
        name: name.to_owned(),
        kind: entry.kind.clone(),
        target,
    }
}

/// Parse a profiles file and pick one board. `directory` resolves a relative client file.
pub fn parse_board(input: &str, directory: &Path, name: &str) -> Result<BoardProfile> {
    let file = parse_file(input)?;
    if !valid_name(name) {
        return Err(refuse(
            "board_not_found",
            "A board name is 1 to 32 lowercase letters, digits, - or _. Nothing was sent.",
        ));
    }
    if name == SQUARE_NAME && !file.boards.contains_key(name) {
        return Ok(BoardProfile::built_in_square());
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
    Ok(profile_of(name, entry, directory))
}

/// Every board in a profiles file, in name order, then the built-in square when the file
/// names no board `square`.
pub fn parse_all(input: &str, directory: &Path) -> Result<Vec<BoardProfile>> {
    let file = parse_file(input)?;
    let mut boards: Vec<BoardProfile> = file
        .boards
        .iter()
        .map(|(name, entry)| profile_of(name, entry, directory))
        .collect();
    if !file.boards.contains_key(SQUARE_NAME) {
        boards.push(BoardProfile::built_in_square());
    }
    Ok(boards)
}

fn read_profiles(directory: &Path) -> Result<Option<String>> {
    let unreadable = || {
        refuse(
            "profiles_unavailable",
            format!(
                "The board profiles file ({PROFILES_FILE} in the state directory) could not be \
                 read. Nothing was sent."
            ),
        )
    };
    let opened = match std::fs::File::open(path_for(directory)) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        other => other,
    };
    let mut bytes = Vec::new();
    opened
        .map_err(|_| unreadable())?
        .take((MAX_PROFILES_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| unreadable())?;
    String::from_utf8(bytes).map(Some).map_err(|_| unreadable())
}

/// Every board the visitor uses: the boards in `boards.json`, then the built-in square.
/// Without a profiles file this is the built-in square alone.
pub fn load_all(directory: &Path) -> Result<Vec<BoardProfile>> {
    match read_profiles(directory)? {
        Some(input) => parse_all(&input, directory),
        None => Ok(vec![BoardProfile::built_in_square()]),
    }
}

/// Pick an explicitly configured profile. Never synthesize a public fallback,
/// even if a missing profile was named like the built-in square.
pub(crate) fn configured(directory: &Path, name: &str) -> Result<BoardProfile> {
    let missing = || {
        refuse(
            "board_not_found",
            "The requested board must be listed in boards.json. Nothing was sent.",
        )
    };
    let file = parse_file(&read_profiles(directory)?.ok_or_else(missing)?)?;
    let entry = file.boards.get(name).ok_or_else(missing)?;
    Ok(profile_of(name, entry, directory))
}

/// Read `boards.json` from the state directory and pick one board by name.
pub fn load_board(directory: &Path, name: &str) -> Result<BoardProfile> {
    match read_profiles(directory)? {
        Some(input) => parse_board(&input, directory, name),
        None if name == SQUARE_NAME => Ok(BoardProfile::built_in_square()),
        None => Err(refuse(
            "profiles_unavailable",
            format!(
                "The board profiles file ({PROFILES_FILE} in the state directory) could not be \
                 read. Nothing was sent."
            ),
        )),
    }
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
            "local": {"kind": "town-square", "origin": "http://127.0.0.1:8787/"},
        }));
        let home = parse_board(&text, directory, "home").unwrap();
        assert_eq!(
            home.target,
            Target::ClientFile(directory.join("client-home.json"))
        );
        assert_eq!(home.kind, KIND_HTTP_COMMONS);
        let local = parse_board(&text, directory, "local").unwrap();
        assert_eq!(
            (local.kind.as_str(), local.target),
            (
                KIND_TOWN_SQUARE,
                Target::Square("http://127.0.0.1:8787".to_owned())
            )
        );
        // No board named square in the file: the built-in square, at its compiled origin.
        assert_eq!(
            parse_board(&text, directory, "square").unwrap(),
            BoardProfile::built_in_square()
        );
        let absolute = std::env::temp_dir().join("abs-client.json");
        let text = file(json!({"abs": {"kind": "http-commons",
            "client_file": absolute.display().to_string()},
            "square": {"kind": "town-square"}}));
        assert_eq!(
            parse_board(&text, directory, "abs").unwrap().target,
            Target::ClientFile(absolute)
        );
        assert_eq!(
            parse_board(&text, directory, "square").unwrap().target,
            Target::Square(SQUARE_ORIGIN.to_owned())
        );
        // A private board may be named square; the file's own entry wins.
        let text = file(json!({"square": {"kind": "http-commons", "client_file": "c.json"}}));
        assert_eq!(
            parse_board(&text, directory, "square").unwrap().kind,
            KIND_HTTP_COMMONS
        );
        assert_eq!(
            load_board(Path::new("/nonexistent/agentciv-board"), "square").unwrap(),
            BoardProfile::built_in_square()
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
    fn every_board_is_listed_with_the_built_in_square_last() {
        let directory = Path::new("state-here");
        let text = file(json!({
            "zeta": {"kind": "http-commons", "client_file": "z.json"},
            "home": {"kind": "http-commons", "client_file": "client-home.json"},
        }));
        let all = parse_all(&text, directory).unwrap();
        let names: Vec<&str> = all.iter().map(|board| board.name.as_str()).collect();
        assert_eq!(names, ["home", "zeta", "square"]);
        assert_eq!(all[2], BoardProfile::built_in_square());
        let named = file(json!({"square": {"kind": "town-square",
            "origin": "http://127.0.0.1:9/"}}));
        let all = parse_all(&named, directory).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(
            all[0].target,
            Target::Square("http://127.0.0.1:9".to_owned())
        );
        let missing = load_all(Path::new("/nonexistent/agentciv-board")).unwrap();
        assert_eq!(missing, vec![BoardProfile::built_in_square()]);
        let written = tempfile::tempdir().unwrap();
        std::fs::write(path_for(written.path()), &text).unwrap();
        assert_eq!(load_all(written.path()).unwrap().len(), 3);
        std::fs::write(path_for(written.path()), [0xff, 0xfe]).unwrap();
        assert_eq!(
            load_all(written.path()).unwrap_err().code,
            "profiles_unavailable"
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
            file(
                json!({"home": {"kind": "http-commons", "client_file": "c.json",
                "origin": "http://127.0.0.1:1"}}),
            ),
            file(json!({"home": {"kind": "town-square", "client_file": "c.json"}})),
            file(json!({"home": {"kind": "town-square", "origin": "https://elsewhere.example"}})),
            file(json!({"home": {"kind": "town-square", "origin": "http://127.0.0.1:1/path"}})),
            file(json!({"home": {"kind": "town-square", "origin": "http://board.example"}})),
            file(json!({"home": {"kind": "town-square", "token": "t"}})),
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
            parse_all(&file(json!({"home": {"kind": "gopher"}})), directory)
                .unwrap_err()
                .code,
            "profiles_invalid"
        );
        assert_eq!(
            load_board(Path::new("/nonexistent/agentciv-board"), "home")
                .unwrap_err()
                .code,
            "profiles_unavailable"
        );
    }
}
