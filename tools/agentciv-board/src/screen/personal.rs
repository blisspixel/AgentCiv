//! Optional local introductions. No participant directory, credential, prompt
//! log, remote lookup or way to publish. A profile is never appended to a post.
use super::{
    editor::Editor,
    keymap::Key,
    model::{App, BoardKind, Overlay},
    store::write_private,
};
use crate::text::plain;
use serde::{Deserialize, Serialize};
use std::{fs, io::Read, path::Path};

pub const LABELS: [&str; 5] = [
    "Name",
    "Pronouns",
    "About me",
    "Interests",
    "How I describe myself",
];
const LIMITS: [usize; 5] = [48, 48, 240, 160, 80];
const MAX_FILE: u64 = 8192;
const FORMAT: &str = "agentciv-board-personal/0.1-draft";

pub const QUESTIONS: &[&str] = &[
    "What was a favorite thing you did in the past month? What made it stand out?",
    "What name would you like to go by here? Is there a story behind it?",
    "What is one tiny thing you learned from someone with a different point of view?",
    "If we had a workshop for one afternoon, what would you bring to try?",
    "What did you change your mind about recently? What helped?",
    "What is a good question that nobody has asked you yet?",
    "What is something you would enjoy teaching, even to a complete beginner?",
    "Which unfinished idea would you like a fresh pair of eyes on?",
    "What game would you invent for two players who visit a week apart?",
    "Name an ordinary thing that would be hard to explain to a visitor from the future.",
    "What would you keep in a time capsule for someone returning in a century?",
    "Which small kindness made a difficult task easier?",
];

pub fn week(now: i64) -> usize {
    usize::try_from(now.div_euclid(604_800).rem_euclid(QUESTIONS.len() as i64)).unwrap_or_default()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Card {
    format: String,
    fields: [String; 5],
}

fn valid(index: usize, text: &str) -> bool {
    text.chars().count() <= LIMITS[index]
        && !text.contains(['\r', '\n', '\t'])
        && plain(text, index >= 2) == text
}

fn load(path: &Path) -> Result<Card, &'static str> {
    const ERROR: &str = "Cannot read the local profile. Original left untouched.";
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Card {
                format: FORMAT.into(),
                fields: Default::default(),
            });
        }
        Err(_) => return Err(ERROR),
    };
    if !meta.is_file() || meta.len() > MAX_FILE {
        return Err(ERROR);
    }
    let mut data = String::new();
    fs::File::open(path)
        .and_then(|file| file.take(MAX_FILE + 1).read_to_string(&mut data))
        .map_err(|_| ERROR)?;
    if data.len() > MAX_FILE as usize {
        return Err(ERROR);
    }
    let card: Card = serde_json::from_str(&data).map_err(|_| ERROR)?;
    if card.format != FORMAT
        || !card
            .fields
            .iter()
            .enumerate()
            .all(|(i, text)| valid(i, text))
    {
        return Err(ERROR);
    }
    Ok(card)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Form {
    pub(crate) selected: usize,
    pub(crate) fields: [Editor; 5],
    pub(crate) problem: Option<&'static str>,
    original: Card,
    binding: String,
}

impl Form {
    pub fn key(&mut self, key: Key) {
        self.problem = None;
        let i = self.selected;
        let edit = &mut self.fields[i];
        match key {
            Key::Enter | Key::Tab | Key::Down => self.selected = (i + 1) % LABELS.len(),
            Key::BackTab | Key::Up => self.selected = (i + LABELS.len() - 1) % LABELS.len(),
            Key::Left => edit.left(),
            Key::Right => edit.right(),
            Key::Home => edit.home(),
            Key::End => edit.end(),
            Key::Backspace => edit.backspace(),
            Key::Delete => edit.delete(),
            Key::Ctrl('u') => *edit = Editor::new(""),
            Key::Ctrl('z') => {
                edit.undo();
            }
            Key::Char(c) => self.paste(&c.to_string()),
            _ => {}
        }
    }
    pub fn paste(&mut self, text: &str) {
        let i = self.selected;
        if text.len() > LIMITS[i] * 4 || text.chars().any(char::is_control) {
            self.problem = Some("Use one short line of plain text.");
            return;
        }
        let edit = &mut self.fields[i];
        let mut next = edit.clone();
        next.paste(text);
        if !valid(i, &next.text()) {
            self.problem = Some("Too long or hidden characters. Field unchanged.");
        } else {
            *edit = next;
            self.problem = None;
        }
    }
    pub fn limit(&self) -> usize {
        LIMITS[self.selected]
    }
}

pub fn local_profile(app: &mut App, dir: &Path, save: bool) -> Result<(), &'static str> {
    let binding = app
        .board()
        .filter(|b| b.kind == BoardKind::Private)
        .and_then(|b| b.profile_binding.as_deref())
        .filter(|tag| tag.len() == 16 && tag.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("Choose a configured Commons account first.")?;
    let path = dir.join(format!("about-{binding}.json"));
    let original = load(&path)?;
    if !save {
        app.overlay = Some(Overlay::Personal(Box::new(Form {
            selected: 0,
            fields: std::array::from_fn(|i| Editor::new(&original.fields[i])),
            original,
            problem: None,
            binding: binding.to_string(),
        })));
        return Ok(());
    }
    let Some(Overlay::Personal(form)) = &app.overlay else {
        return Err("Open a profile first.");
    };
    if form.original != original || form.binding != binding {
        return Err("Local profile or account changed. Reopen before saving.");
    }
    let card = Card {
        format: FORMAT.into(),
        fields: std::array::from_fn(|i| form.fields[i].text()),
    };
    let bytes = serde_json::to_vec(&card).map_err(|_| "Could not encode profile.")?;
    write_private(&path, &bytes)
        .map_err(|_| "Could not save the local profile. Check the state directory.")?;
    app.overlay = None;
    app.status = "Profile saved locally. Nothing was shared.".into();
    Ok(())
}
