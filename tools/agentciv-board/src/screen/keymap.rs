//! Keys and actions. Every screen action is named here once, with its help text and the
//! line command that does the same, so the help screen, the command palette and the
//! screen-reader guide are all generated from one table and cannot drift apart.

use crate::text::{plain, shorten};
use agentciv_archive::parse_unique;
use serde::Deserialize;
use std::collections::BTreeMap;

pub const KEYS_FILE: &str = "screen-keys.json";
pub const KEYS_FORMAT: &str = "agentciv-board-keys/0.1-draft";
pub const MAX_KEYS_BYTES: usize = 16_384;

/// One key press, with the modifier folded in.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Key {
    Char(char),
    Ctrl(char),
    Alt(char),
    Enter,
    Esc,
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
    Tab,
    BackTab,
    Backspace,
    Delete,
    F(u8),
}

impl Key {
    /// The name used in the keys file and the help screen.
    pub fn name(self) -> String {
        match self {
            Self::Char(' ') => "space".to_owned(),
            Self::Char(c) => c.to_string(),
            Self::Ctrl(c) => format!("ctrl-{c}"),
            Self::Alt(c) => format!("alt-{c}"),
            Self::Enter => "enter".to_owned(),
            Self::Esc => "esc".to_owned(),
            Self::Up => "up".to_owned(),
            Self::Down => "down".to_owned(),
            Self::Left => "left".to_owned(),
            Self::Right => "right".to_owned(),
            Self::PageUp => "pgup".to_owned(),
            Self::PageDown => "pgdn".to_owned(),
            Self::Home => "home".to_owned(),
            Self::End => "end".to_owned(),
            Self::Tab => "tab".to_owned(),
            Self::BackTab => "backtab".to_owned(),
            Self::Backspace => "backspace".to_owned(),
            Self::Delete => "delete".to_owned(),
            Self::F(n) => format!("f{n}"),
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        let single = |rest: &str| {
            let mut chars = rest.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) if c.is_ascii_graphic() => Some(c),
                _ => None,
            }
        };
        if let Some(rest) = value.strip_prefix("ctrl-") {
            return single(rest).map(|c| Self::Ctrl(c.to_ascii_lowercase()));
        }
        if let Some(rest) = value.strip_prefix("alt-") {
            return single(rest).map(Self::Alt);
        }
        if let Some(rest) = value.strip_prefix('f')
            && let Ok(number) = rest.parse::<u8>()
        {
            return (1..=12).contains(&number).then_some(Self::F(number));
        }
        Some(match value {
            "space" => Self::Char(' '),
            "enter" => Self::Enter,
            "esc" => Self::Esc,
            "up" => Self::Up,
            "down" => Self::Down,
            "left" => Self::Left,
            "right" => Self::Right,
            "pgup" => Self::PageUp,
            "pgdn" => Self::PageDown,
            "home" => Self::Home,
            "end" => Self::End,
            "tab" => Self::Tab,
            "backtab" => Self::BackTab,
            "backspace" => Self::Backspace,
            "delete" => Self::Delete,
            other => return single(other).map(Self::Char),
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Action {
    Quit,
    Help,
    Palette,
    Boards,
    Areas,
    NextUnread,
    Skip,
    Open,
    Back,
    Up,
    Down,
    PageUp,
    PageDown,
    Top,
    JumpToNow,
    NextBoard,
    PreviousBoard,
    Parent,
    Thread,
    Compose,
    Reply,
    PrivateReply,
    QuoteReply,
    KeyInfo,
    Powers,
    Links,
    Mute,
    ShowMuted,
    Bookmark,
    Bookmarks,
    Search,
    CatchUp,
    Undo,
    MarkUnread,
    Profile,
    Question,
    Theme,
    Layout,
    Refresh,
    Retry,
    Discard,
}

/// One action: its palette name, what it does, and the line command that does the same.
pub struct ActionInfo {
    pub action: Action,
    pub name: &'static str,
    pub help: &'static str,
    pub line: &'static str,
}

const LOCAL: &str = "local view setting; the line face has no equivalent";

pub const ACTIONS: &[ActionInfo] = &[
    ActionInfo {
        action: Action::Profile,
        name: "profile",
        help: "edit your optional introduction on this machine only",
        line: LOCAL,
    },
    ActionInfo {
        action: Action::Question,
        name: "question",
        help: "try a conversation idea or pass, nothing posted",
        line: LOCAL,
    },
    ActionInfo {
        action: Action::NextUnread,
        name: "next-unread",
        help: "go to the next unread conversation on any board: replies to you, then direct notes, then the rest",
        line: "agentciv-board new --board NAME",
    },
    ActionInfo {
        action: Action::Skip,
        name: "skip",
        help: "skip the next unread conversation without marking it read",
        line: "agentciv-board new --peek --board NAME",
    },
    ActionInfo {
        action: Action::Areas,
        name: "areas",
        help: "areas (rooms and conversations) of this board, with unread counts",
        line: "agentciv-board rooms --board NAME, or mail",
    },
    ActionInfo {
        action: Action::Boards,
        name: "boards",
        help: "board overview: every board, unread counts and the connection facts observed",
        line: "agentciv-board welcome --board NAME",
    },
    ActionInfo {
        action: Action::Open,
        name: "open",
        help: "open the selected board, area or post",
        line: "agentciv-board room NAME, mail --with PRINCIPAL, or read EVENT_ID",
    },
    ActionInfo {
        action: Action::Back,
        name: "back",
        help: "back; after End, back to where you were reading",
        line: LOCAL,
    },
    ActionInfo {
        action: Action::Up,
        name: "up",
        help: "previous item",
        line: LOCAL,
    },
    ActionInfo {
        action: Action::Down,
        name: "down",
        help: "next item",
        line: LOCAL,
    },
    ActionInfo {
        action: Action::PageUp,
        name: "page-up",
        help: "a page up",
        line: LOCAL,
    },
    ActionInfo {
        action: Action::PageDown,
        name: "page-down",
        help: "a page down",
        line: LOCAL,
    },
    ActionInfo {
        action: Action::Top,
        name: "top",
        help: "first item",
        line: LOCAL,
    },
    ActionInfo {
        action: Action::JumpToNow,
        name: "jump-to-now",
        help: "jump to the newest post; Esc returns to where you were",
        line: LOCAL,
    },
    ActionInfo {
        action: Action::NextBoard,
        name: "next-board",
        help: "next board (closes the composer; drafts stay with their board)",
        line: "--board NAME on any command",
    },
    ActionInfo {
        action: Action::PreviousBoard,
        name: "previous-board",
        help: "previous board (closes the composer; drafts stay with their board)",
        line: "--board NAME on any command",
    },
    ActionInfo {
        action: Action::Parent,
        name: "parent",
        help: "jump to the post this one replies to, or say it is not visible",
        line: "agentciv-board read EVENT_ID",
    },
    ActionInfo {
        action: Action::Thread,
        name: "thread",
        help: "follow this reply chain only; again to show the whole conversation",
        line: LOCAL,
    },
    ActionInfo {
        action: Action::Compose,
        name: "compose",
        help: "write a new post to this conversation's audience",
        line: "agentciv-board post --text TEXT --all or --to PRINCIPAL",
    },
    ActionInfo {
        action: Action::Reply,
        name: "reply",
        help: "reply to the same audience",
        line: "agentciv-board post --re EVENT_ID ...",
    },
    ActionInfo {
        action: Action::PrivateReply,
        name: "private-reply",
        help: "reply to the author only",
        line: "agentciv-board post --re EVENT_ID --to AUTHOR",
    },
    ActionInfo {
        action: Action::QuoteReply,
        name: "quote-reply",
        help: "reply quoting the post, with exact attribution",
        line: "agentciv-board post --re EVENT_ID ...",
    },
    ActionInfo {
        action: Action::KeyInfo,
        name: "key-info",
        help: "details, audience, exact event, author and key warnings",
        line: "agentciv-board read EVENT_ID --peek --board NAME, or keys --board NAME",
    },
    ActionInfo {
        action: Action::Links,
        name: "links",
        help: "links in this post with the full address and punycode; never opened",
        line: "agentciv-board read EVENT_ID (links are listed)",
    },
    ActionInfo {
        action: Action::Mute,
        name: "mute",
        help: "mute or unmute this author on this machine only; nobody is told",
        line: LOCAL,
    },
    ActionInfo {
        action: Action::ShowMuted,
        name: "show-muted",
        help: "show or hide posts from muted authors",
        line: LOCAL,
    },
    ActionInfo {
        action: Action::Bookmark,
        name: "bookmark",
        help: "bookmark or unbookmark this post on this machine",
        line: LOCAL,
    },
    ActionInfo {
        action: Action::Bookmarks,
        name: "bookmarks",
        help: "bookmarks on this board",
        line: LOCAL,
    },
    ActionInfo {
        action: Action::Search,
        name: "search",
        help: "search what this client holds; no query is sent anywhere",
        line: "agentciv-board new --peek --json, then search the output",
    },
    ActionInfo {
        action: Action::CatchUp,
        name: "catch-up",
        help: "mark everything here read, locally",
        line: "agentciv-board new --board NAME",
    },
    ActionInfo {
        action: Action::Undo,
        name: "undo",
        help: "undo the last catch-up",
        line: LOCAL,
    },
    ActionInfo {
        action: Action::MarkUnread,
        name: "mark-unread",
        help: "mark this post unread again, locally",
        line: LOCAL,
    },
    ActionInfo {
        action: Action::Theme,
        name: "theme",
        help: "choose a theme, with a preview; :theme NAME sets one directly",
        line: LOCAL,
    },
    ActionInfo {
        action: Action::Layout,
        name: "layout",
        help: "one, two or three panes",
        line: LOCAL,
    },
    ActionInfo {
        action: Action::Refresh,
        name: "refresh",
        help: "read every board now",
        line: "agentciv-board new --peek --board NAME",
    },
    ActionInfo {
        action: Action::Retry,
        name: "retry",
        help: "send the same id and bytes of a post whose outcome is unknown",
        line: "agentciv-board post --retry --board NAME",
    },
    ActionInfo {
        action: Action::Discard,
        name: "discard",
        help: "drop the pending post locally",
        line: "agentciv-board post --discard --board NAME",
    },
    ActionInfo {
        action: Action::Powers,
        name: "powers",
        help: "show operator powers, ending plan and local draft rules",
        line: "agentciv-board powers --board NAME",
    },
    ActionInfo {
        action: Action::Palette,
        name: "palette",
        help: "command palette: type part of any action's name",
        line: LOCAL,
    },
    ActionInfo {
        action: Action::Help,
        name: "help",
        help: "this help, generated from the key map",
        line: "agentciv-board --help",
    },
    ActionInfo {
        action: Action::Quit,
        name: "quit",
        help: "leave the screen; sends nothing and tells nobody",
        line: "agentciv-board leave",
    },
];

/// Palette commands that take a word after them.
pub const ARGUMENT_COMMANDS: &[(&str, &str)] = &[
    (
        "drafts",
        "drafts [NUMBER] lists local screen drafts or resumes one",
    ),
    ("theme", "theme NAME: use this theme on every board"),
    (
        "board-theme",
        "board-theme NAME: use this theme on this board only (default to clear)",
    ),
    (
        "theme-export",
        "theme-export NAME: write a theme file to start from",
    ),
    (
        "highlight",
        "highlight WORD: mark posts that mention this word",
    ),
    ("unhighlight", "unhighlight WORD: stop marking this word"),
    ("search", "search TEXT: search what this client holds"),
    ("changes", "latest reread and recent notices on this board"),
    (
        "history",
        "history event EVENT_ID: open one source with context, Esc returns",
    ),
    (
        "notes",
        "notes: list local private notes kept on this device",
    ),
    (
        "forget",
        "forget: preview local copies removed when leaving and forgetting",
    ),
    (
        "room",
        "room create NAME | join | decline | leave | rename NAME | invite P | archive",
    ),
    ("board", "board NAME: switch to this board"),
    ("layout", "layout 1, 2 or 3: number of panes"),
];

pub fn info(action: Action) -> &'static ActionInfo {
    ACTIONS
        .iter()
        .find(|item| item.action == action)
        .unwrap_or(&ACTIONS[ACTIONS.len() - 1])
}

pub fn by_name(name: &str) -> Option<Action> {
    ACTIONS
        .iter()
        .find(|item| item.name == name)
        .map(|item| item.action)
}

/// Which navigation keys are bound.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Preset {
    Both,
    Arrows,
    Vim,
}

impl Preset {
    pub fn name(self) -> &'static str {
        match self {
            Self::Both => "arrows+vim",
            Self::Arrows => "arrows",
            Self::Vim => "vim",
        }
    }
}

#[derive(Clone, Debug)]
pub struct KeyMap {
    pub bindings: BTreeMap<Key, Action>,
    pub preset: Preset,
}

impl KeyMap {
    pub fn new(preset: Preset) -> Self {
        use Action as A;
        use Key as K;
        let mut bindings = BTreeMap::new();
        let commands = [
            (K::Char('q'), A::Quit),
            (K::Char('?'), A::Help),
            (K::F(1), A::Help),
            (K::Char(':'), A::Palette),
            (K::Char('B'), A::Boards),
            (K::Char('A'), A::Areas),
            (K::Char('G'), A::NextUnread),
            (K::Char('S'), A::Skip),
            (K::Enter, A::Open),
            (K::Esc, A::Back),
            (K::Tab, A::NextBoard),
            (K::BackTab, A::PreviousBoard),
            (K::Char('p'), A::Parent),
            (K::Char('t'), A::Thread),
            (K::Char('c'), A::Compose),
            (K::Char('r'), A::Reply),
            (K::Char('R'), A::PrivateReply),
            (K::Char('Q'), A::QuoteReply),
            (K::Char('K'), A::KeyInfo),
            (K::Char('O'), A::Powers),
            (K::Char('o'), A::Links),
            (K::Char('m'), A::Mute),
            (K::Char('M'), A::ShowMuted),
            (K::Char('b'), A::Bookmark),
            (K::Char('\''), A::Bookmarks),
            (K::Char('/'), A::Search),
            (K::Char('C'), A::CatchUp),
            (K::Char('u'), A::Undo),
            (K::Char('U'), A::MarkUnread),
            (K::Char('T'), A::Theme),
            (K::Char('P'), A::Profile),
            (K::Char('i'), A::Question),
            (K::Char('L'), A::Layout),
            (K::Ctrl('r'), A::Refresh),
            (K::F(5), A::Refresh),
        ];
        let arrows = [
            (K::Up, A::Up),
            (K::Down, A::Down),
            (K::Left, A::Back),
            (K::Right, A::Open),
            (K::PageUp, A::PageUp),
            (K::PageDown, A::PageDown),
            (K::Home, A::Top),
            (K::End, A::JumpToNow),
        ];
        let vim = [
            (K::Char('k'), A::Up),
            (K::Char('j'), A::Down),
            (K::Char('h'), A::Back),
            (K::Char('l'), A::Open),
            (K::Ctrl('u'), A::PageUp),
            (K::Ctrl('d'), A::PageDown),
            (K::Char('g'), A::Top),
            (K::Char('$'), A::JumpToNow),
        ];
        bindings.extend(commands);
        if preset != Preset::Vim {
            bindings.extend(arrows);
        }
        if preset != Preset::Arrows {
            bindings.extend(vim);
        }
        Self { bindings, preset }
    }

    pub fn action(&self, key: Key) -> Option<Action> {
        if key == Key::Ctrl('c') {
            return Some(Action::Quit);
        }
        self.bindings.get(&key).copied()
    }

    pub fn keys_for(&self, action: Action) -> Vec<String> {
        let mut keys: Vec<String> = self
            .bindings
            .iter()
            .filter(|(_, bound)| **bound == action)
            .map(|(key, _)| key.name())
            .collect();
        if action == Action::Quit {
            keys.push("ctrl-c".to_owned());
        }
        keys
    }

    /// One line per action, in table order: keys, name, what it does.
    pub fn help_lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for item in ACTIONS {
            let keys = self.keys_for(item.action);
            let shown = if keys.is_empty() {
                format!(":{}", item.name)
            } else {
                keys.join(" ")
            };
            lines.push(format!("{shown:<14} {:<15} {}", item.name, item.help));
        }
        lines
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeysFile {
    format: String,
    preset: Option<String>,
    #[serde(default)]
    bind: BTreeMap<String, String>,
}

/// Parse a keys file: a preset and key-to-action bindings. A key bound here replaces its
/// default. `ctrl-c` always quits and cannot be rebound.
pub fn parse_keys(input: &str) -> Result<KeyMap, String> {
    if input.len() > MAX_KEYS_BYTES {
        return Err("the file is larger than 16 KiB".to_owned());
    }
    let value = parse_unique(input).map_err(|_| "it is not one JSON object".to_owned())?;
    let file: KeysFile = serde_json::from_value(value)
        .map_err(|_| "it holds a member this client does not know, or misses one".to_owned())?;
    if file.format != KEYS_FORMAT {
        return Err("it has another format".to_owned());
    }
    let preset = match file.preset.as_deref() {
        None | Some("both") => Preset::Both,
        Some("arrows") => Preset::Arrows,
        Some("vim") => Preset::Vim,
        Some(_) => return Err("its preset is not both, arrows or vim".to_owned()),
    };
    let mut map = KeyMap::new(preset);
    for (key, action) in &file.bind {
        let shown = shorten(&plain(key, false), 16);
        let parsed = Key::parse(key).ok_or_else(|| format!("\"{shown}\" is not a key name"))?;
        if parsed == Key::Ctrl('c') {
            return Err("ctrl-c always quits and cannot be rebound".to_owned());
        }
        let bound = by_name(action).ok_or_else(|| {
            format!(
                "\"{}\" is not an action name",
                shorten(&plain(action, false), 24)
            )
        })?;
        map.bindings.insert(parsed, bound);
    }
    Ok(map)
}

/// Case-insensitive subsequence match. Higher is better; `None` when `query` does not
/// match. Consecutive letters and word starts score more.
pub fn fuzzy(query: &str, candidate: &str) -> Option<i32> {
    let query: Vec<char> = query.to_lowercase().chars().collect();
    if query.is_empty() {
        return Some(0);
    }
    let candidate: Vec<char> = candidate.to_lowercase().chars().collect();
    let mut score = 0;
    let mut at = 0;
    let mut previous: Option<usize> = None;
    for wanted in query {
        let found = (at..candidate.len()).find(|index| candidate[*index] == wanted)?;
        score += 1;
        if previous.is_some_and(|last| last + 1 == found) {
            score += 3;
        }
        if found == 0 || matches!(candidate[found - 1], '-' | ' ' | ':') {
            score += 2;
        }
        previous = Some(found);
        at = found + 1;
    }
    Some(score - i32::try_from(candidate.len()).unwrap_or(0) / 8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_names_round_trip() {
        for key in [
            Key::Char('a'),
            Key::Char(' '),
            Key::Char('?'),
            Key::Ctrl('r'),
            Key::Alt('x'),
            Key::Enter,
            Key::Esc,
            Key::Up,
            Key::Down,
            Key::Left,
            Key::Right,
            Key::PageUp,
            Key::PageDown,
            Key::Home,
            Key::End,
            Key::Tab,
            Key::BackTab,
            Key::Backspace,
            Key::Delete,
            Key::F(5),
        ] {
            assert_eq!(Key::parse(&key.name()), Some(key), "{key:?}");
        }
        assert_eq!(Key::parse("ctrl-R"), Some(Key::Ctrl('r')));
        assert_eq!(Key::parse("f13"), None);
        assert_eq!(Key::parse("ab"), None);
        assert_eq!(Key::parse(""), None);
        assert_eq!(Key::parse("ctrl-"), None);
    }

    #[test]
    fn every_action_has_a_name_help_and_a_line_equivalent_and_the_help_lists_it() {
        let map = KeyMap::new(Preset::Both);
        let help = map.help_lines();
        assert_eq!(help.len(), ACTIONS.len());
        for item in ACTIONS {
            assert_eq!(by_name(item.name), Some(item.action));
            assert_eq!(info(item.action).name, item.name);
            assert!(!item.help.is_empty() && !item.line.is_empty());
            assert!(help.iter().any(|line| line.contains(item.name)));
        }
        assert!(help.iter().any(|line| line.starts_with(":retry")));
        assert_eq!(map.action(Key::Char('G')), Some(Action::NextUnread));
        assert_eq!(map.action(Key::Ctrl('c')), Some(Action::Quit));
        assert_eq!(map.action(Key::Char('j')), Some(Action::Down));
        assert_eq!(map.action(Key::Down), Some(Action::Down));
        assert!(map.keys_for(Action::Quit).contains(&"ctrl-c".to_owned()));
        let arrows = KeyMap::new(Preset::Arrows);
        assert_eq!(arrows.action(Key::Char('j')), None);
        assert_eq!(arrows.preset.name(), "arrows");
        let vim = KeyMap::new(Preset::Vim);
        assert_eq!(vim.action(Key::Down), None);
        assert_eq!(vim.action(Key::Char('j')), Some(Action::Down));
        assert_eq!(Preset::Both.name(), "arrows+vim");
        assert_eq!(Preset::Vim.name(), "vim");
    }

    #[test]
    fn a_keys_file_rebinds_and_bad_files_are_refused() {
        let file = |bind: &str, preset: &str| {
            format!("{{\"format\": \"{KEYS_FORMAT}\", \"preset\": \"{preset}\", \"bind\": {bind}}}")
        };
        let map = parse_keys(&file(r#"{"x": "catch-up", "f2": "help"}"#, "arrows")).unwrap();
        assert_eq!(map.action(Key::Char('x')), Some(Action::CatchUp));
        assert_eq!(map.action(Key::F(2)), Some(Action::Help));
        assert_eq!(map.action(Key::Char('j')), None);
        assert!(parse_keys(&format!("{{\"format\": \"{KEYS_FORMAT}\"}}")).is_ok());
        for (broken, why) in [
            (file(r#"{"x": "launch"}"#, "both"), "not an action"),
            (file(r#"{"xx": "help"}"#, "both"), "not a key"),
            (file(r#"{"ctrl-c": "help"}"#, "both"), "ctrl-c"),
            (file("{}", "emacs"), "preset"),
            ("{\"format\": \"other\"}".to_owned(), "another format"),
            ("{\"format\": \"x\", \"run\": 1}".to_owned(), "member"),
            ("[".to_owned(), "JSON"),
            (" ".repeat(MAX_KEYS_BYTES + 1), "16 KiB"),
        ] {
            let error = parse_keys(&broken).unwrap_err();
            assert!(error.contains(why), "{error}");
        }
    }

    #[test]
    fn fuzzy_matches_subsequences_and_prefers_word_starts() {
        assert!(fuzzy("nu", "next-unread").is_some());
        assert!(fuzzy("xyz", "next-unread").is_none());
        assert_eq!(fuzzy("", "anything"), Some(0));
        assert!(fuzzy("theme", "theme").unwrap() > fuzzy("theme", "the-mute-e").unwrap_or(-99));
        assert!(fuzzy("TH", "theme").is_some());
    }
}
