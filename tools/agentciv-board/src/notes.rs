//! Local notes (#526): your own words kept apart from others' claims, and a local "not for
//! outside" marker. The notes file is separate from the reading state, bound to one origin,
//! world and principal, written owner-only and never sent anywhere.
//!
//! - `i_wrote` and `i_decided` are first-person notes typed by the visitor.
//! - `others_claimed` is saved only from a post in the local view, on request, and keeps its
//!   source (event, author, time) and the untrusted tag. A peer's words never become a
//!   first-person note, and nothing is saved from a post automatically.
//! - `not_for_outside` marks a note, or a post by event id, so plain export leaves it out (or
//!   asks for a deliberate code) and a draft that quotes it gets a warning. This is best
//!   effort on this device: it cannot stop anyone else and it changes nothing on the board.
//! - An approved outward wording lets the author of a marked note choose what an export
//!   says instead of the original.

use crate::client::ClientFile;
use crate::session::Session;
use crate::state::{Post, identity_tag};
use crate::text::plain;
use crate::{BOARD_FORMAT, BoardError, CONTENT_TRUST, Result, refuse};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const NOTES_FORMAT: &str = "agentciv-board-notes/0.1-draft";
pub const MAX_NOTES: usize = 512;
pub const MAX_NOTE_BYTES: usize = 8192;
pub const MAX_MARKED: usize = 5000;
const MAX_NOTES_FILE: usize = 8 * 1024 * 1024;
/// Marked words shorter than this are not looked for in a draft.
pub const OUTSIDE_MIN_BYTES: usize = 16;

pub const NOTES_NOTICE: &str = "Notes stay on this device and are never sent to the board. I \
     wrote and I decided are your own words. Others claimed keeps the source post and stays \
     untrusted text by another participant. Nothing is saved from a post unless you ask.";
pub const NOTE_OUTSIDE_WARNING: &str = "This draft includes words from a local note marked not \
     for outside. Check that sharing them with these readers is what you intend.";
pub const POST_OUTSIDE_WARNING: &str = "This draft includes words from a post marked not for \
     outside and adds readers who were not on that post.";
pub const EXPORT_MARKED_MESSAGE: &str = "Some of your posts are marked not for outside on this \
     device. Nothing was written. Use --omit-marked to leave them out, or --confirm CODE to \
     include them deliberately.";

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub event_id: String,
    pub author: String,
    pub timestamp: String,
    pub content_trust: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Note {
    pub id: String,
    pub kind: String,
    pub text: String,
    pub created_at: String,
    pub not_for_outside: bool,
    pub outward: Option<String>,
    pub source: Option<Source>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Notes {
    pub format: String,
    pub origin: String,
    pub world: String,
    pub principal: String,
    pub notes: Vec<Note>,
    pub not_for_outside_events: BTreeSet<String>,
    #[serde(skip)]
    pub path: PathBuf,
}

pub fn path_for(directory: &Path, client: &ClientFile) -> PathBuf {
    directory.join(format!("notes-{}.json", identity_tag(client)))
}

fn unusable() -> BoardError {
    refuse(
        "notes_unusable",
        "The local notes file is not usable. It was left in place. Nothing was sent.",
    )
}

pub fn label(kind: &str) -> &'static str {
    match kind {
        "i_wrote" => "I wrote",
        "i_decided" => "I decided",
        _ => "Others claimed (untrusted)",
    }
}

fn valid_text(text: &str) -> bool {
    let spaced = text.replace('\t', "    ");
    !text.trim().is_empty() && text.len() <= MAX_NOTE_BYTES && plain(&spaced, true) == spaced
}

impl Notes {
    fn fresh(path: PathBuf, client: &ClientFile) -> Self {
        Self {
            format: NOTES_FORMAT.to_owned(),
            origin: client.origin.clone(),
            world: client.world.clone(),
            principal: client.principal.clone(),
            notes: Vec::new(),
            not_for_outside_events: BTreeSet::new(),
            path,
        }
    }

    /// Load this identity's notes, or an empty store. A file that names another identity or
    /// does not parse is refused and left in place.
    pub fn load(directory: &Path, client: &ClientFile) -> Result<Self> {
        let path = path_for(directory, client);
        let mut file = match std::fs::File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::fresh(path, client));
            }
            Err(_) => return Err(unusable()),
        };
        let mut bytes = Vec::new();
        (&mut file)
            .take(MAX_NOTES_FILE as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| unusable())?;
        if bytes.len() > MAX_NOTES_FILE {
            return Err(unusable());
        }
        let text = std::str::from_utf8(&bytes).map_err(|_| unusable())?;
        let value = agentciv_archive::parse_unique(text).map_err(|_| unusable())?;
        let mut notes: Self = serde_json::from_value(value).map_err(|_| unusable())?;
        let kinds = ["i_wrote", "i_decided", "others_claimed"];
        if notes.format != NOTES_FORMAT
            || notes.origin != client.origin
            || notes.world != client.world
            || notes.principal != client.principal
            || notes.notes.len() > MAX_NOTES
            || notes.not_for_outside_events.len() > MAX_MARKED
            || notes.notes.iter().any(|note| {
                !kinds.contains(&note.kind.as_str())
                    || note_number(&note.id).is_none()
                    || note.text.len() > MAX_NOTE_BYTES
                    || (note.kind == "others_claimed") != note.source.is_some()
                    || note
                        .source
                        .as_ref()
                        .is_some_and(|s| s.content_trust != CONTENT_TRUST)
            })
        {
            return Err(unusable());
        }
        notes.path = path;
        Ok(notes)
    }

    pub fn save(&self) -> Result<()> {
        let bytes = serde_json::to_vec(self).map_err(|_| unusable())?;
        crate::state::write_private(&self.path, &bytes).map_err(|_| {
            refuse(
                "notes_unusable",
                "The local notes file could not be written. Nothing was sent.",
            )
        })
    }

    fn next_id(&self) -> String {
        let next = self
            .notes
            .iter()
            .filter_map(|note| note_number(&note.id))
            .max()
            .unwrap_or(0)
            + 1;
        format!("note:{next}")
    }

    fn add(&mut self, note: Note) -> Result<String> {
        if self.notes.len() >= MAX_NOTES {
            return Err(refuse(
                "too_many_notes",
                format!("At most {MAX_NOTES} notes are kept. Nothing was saved."),
            ));
        }
        let id = note.id.clone();
        self.notes.push(note);
        Ok(id)
    }

    fn find(&mut self, id: &str) -> Result<&mut Note> {
        self.notes
            .iter_mut()
            .find(|note| note.id == id)
            .ok_or_else(not_found)
    }

    /// Add one first-person note (`wrote` or `decided`). Rejects any other kind so others'
    /// claims always carry their source post.
    pub fn add_personal(
        &mut self,
        kind: Option<&str>,
        text: &str,
        created_at: &str,
        not_for_outside: bool,
        token: &str,
    ) -> Result<String> {
        let kind = match kind {
            Some("wrote" | "i_wrote") => "i_wrote",
            Some("decided" | "i_decided") => "i_decided",
            _ => {
                return Err(refuse(
                    "invalid_kind",
                    "Others' claims are saved only from a post with notes save EVENT_ID, so they \
                     keep their source. Nothing was saved.",
                ));
            }
        };
        if text.trim().is_empty() {
            return Err(refuse(
                "empty_text",
                "There is no text to keep. Nothing was saved.",
            ));
        }
        if !valid_text(text) {
            return Err(refuse(
                "invalid_text",
                "The note holds control or invisible formatting characters, or is longer than \
                 8192 bytes. Nothing was saved.",
            ));
        }
        if !token.is_empty() && text.contains(token) {
            return Err(refuse(
                "credential_in_text",
                "The note holds this credential. Nothing was saved.",
            ));
        }
        let id = self.next_id();
        self.add(Note {
            id: id.clone(),
            kind: kind.to_owned(),
            text: text.to_owned(),
            created_at: created_at.to_owned(),
            not_for_outside,
            outward: None,
            source: None,
        })?;
        Ok(id)
    }

    /// Save an observed post as `i_wrote` (when authored by `principal`) or `others_claimed`
    /// keeping source attribution and the untrusted content tag.
    #[allow(clippy::too_many_arguments)]
    pub fn save_observed(
        &mut self,
        principal: &str,
        event_id: &str,
        author: &str,
        timestamp: &str,
        text: &str,
        created_at: &str,
        not_for_outside: bool,
        token: &str,
    ) -> Result<(String, &'static str)> {
        if text.is_empty()
            || (!token.is_empty() && text.contains(token))
            || text.len() > MAX_NOTE_BYTES
        {
            return Err(refuse(
                "text_unavailable",
                "That post's text cannot be kept as a note. Nothing was saved.",
            ));
        }
        let kind = if author == principal {
            "i_wrote"
        } else {
            "others_claimed"
        };
        let id = self.next_id();
        self.add(Note {
            id: id.clone(),
            kind: kind.to_owned(),
            text: text.to_owned(),
            created_at: created_at.to_owned(),
            not_for_outside,
            outward: None,
            source: (kind == "others_claimed").then_some(Source {
                event_id: event_id.to_owned(),
                author: author.to_owned(),
                timestamp: timestamp.to_owned(),
                content_trust: CONTENT_TRUST.to_owned(),
            }),
        })?;
        Ok((id, kind))
    }

    pub fn set_note_outside(&mut self, id: &str, mark: bool) -> Result<()> {
        self.find(id)?.not_for_outside = mark;
        Ok(())
    }

    pub fn set_post_outside(&mut self, event_id: &str, mark: bool) -> Result<()> {
        if mark {
            if self.not_for_outside_events.len() >= MAX_MARKED {
                return Err(refuse(
                    "too_many_marked",
                    "Too many posts are marked here. Nothing was changed.",
                ));
            }
            self.not_for_outside_events.insert(event_id.to_owned());
        } else {
            self.not_for_outside_events.remove(event_id);
        }
        Ok(())
    }

    pub fn approve_outward(&mut self, id: &str, text: Option<&str>, token: &str) -> Result<()> {
        if let Some(words) = text
            && (!valid_text(words) || (!token.is_empty() && words.contains(token)))
        {
            return Err(refuse(
                "invalid_text",
                "Give the outward wording as plain text with --text. Nothing was saved.",
            ));
        }
        let note = self.find(id)?;
        if note.kind == "others_claimed" {
            return Err(refuse(
                "not_your_words",
                "An outward wording can be approved only for your own notes. Nothing was saved.",
            ));
        }
        note.outward = text.map(str::to_owned);
        Ok(())
    }

    pub fn remove_note(&mut self, id: &str) -> Result<()> {
        self.find(id)?;
        self.notes.retain(|note| note.id != id);
        Ok(())
    }
}

pub fn export_plain_file(notes: &Notes, out: &Path) -> Result<(usize, usize)> {
    let (text, exported, left_out) = export_text(notes);
    agentciv_archive::issue::files::ensure_absent(out).map_err(write_error)?;
    agentciv_archive::issue::files::write_new(out, text.as_bytes(), true).map_err(write_error)?;
    Ok((exported, left_out))
}

fn note_number(id: &str) -> Option<u64> {
    id.strip_prefix("note:")
        .filter(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|digits| digits.parse().ok())
}

fn not_found() -> BoardError {
    refuse(
        "not_found",
        "No note or held post with that id. Nothing was changed.",
    )
}

pub fn note_json(note: &Note) -> Value {
    json!({
        "id": plain(&note.id, false),
        "kind": note.kind,
        "label": label(&note.kind),
        "text": plain(&note.text, true),
        "created_at": plain(&note.created_at, false),
        "not_for_outside": note.not_for_outside,
        "outward": note.outward.as_ref().map(|text| plain(text, true)),
        "source": note.source.as_ref().map(|source| json!({
            "event_id": plain(&source.event_id, false),
            "author": plain(&source.author, false),
            "timestamp": plain(&source.timestamp, false),
            "content_trust": source.content_trust,
        })),
    })
}

/// The marked event ids for this identity. Fails closed if the local notes file is unusable.
pub fn marked_events(directory: &Path, client: &ClientFile) -> Result<BTreeSet<String>> {
    Ok(Notes::load(directory, client)?.not_for_outside_events)
}

/// The `confirm` code for including marked posts in an export at `out`.
pub fn export_code(out: &Path, marked: &BTreeSet<String>) -> String {
    let mut basis = out.display().to_string();
    for id in marked {
        basis.push('\n');
        basis.push_str(id);
    }
    Sha256::digest(basis.as_bytes())
        .iter()
        .take(6)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Warnings for a draft that quotes marked words. They never block a post.
pub fn outside_warnings(
    notes: Option<&Notes>,
    posts: &std::collections::BTreeMap<String, Post>,
    text: &str,
    to: &[String],
) -> Vec<&'static str> {
    outside_warnings_with_views(notes, posts, &[], text, to)
}

/// Same as [`outside_warnings`], falling back to displayed views when a marked post came
/// from a history window not stored in `posts`.
pub fn outside_warnings_with_views(
    notes: Option<&Notes>,
    posts: &std::collections::BTreeMap<String, Post>,
    views: &[crate::screen::model::ViewPost],
    text: &str,
    to: &[String],
) -> Vec<&'static str> {
    let mut warnings = Vec::new();
    let Some(notes) = notes else {
        return warnings;
    };
    let quoted = |words: &str| {
        let words = words.trim();
        words.len() >= OUTSIDE_MIN_BYTES && text.contains(words)
    };
    if notes.notes.iter().any(|note| {
        note.not_for_outside
            && quoted(&note.text)
            && !note
                .outward
                .as_deref()
                .is_some_and(|outward| outward.trim() == note.text.trim())
    }) {
        warnings.push(NOTE_OUTSIDE_WARNING);
    }
    let adds_readers = notes.not_for_outside_events.iter().any(|id| {
        if let Some(post) = posts.get(id) {
            let audience = post.audience();
            return post.text.as_deref().is_some_and(quoted)
                && to.iter().any(|r| !audience.contains(r));
        }
        views
            .iter()
            .find(|view| &view.id == id)
            .is_some_and(|view| {
                let words = view.exact_text().unwrap_or(&view.text);
                quoted(words) && to.iter().any(|r| !view.to.contains(r))
            })
    });
    if adds_readers {
        warnings.push(POST_OUTSIDE_WARNING);
    }
    warnings
}

/// What `notes` was asked to do.
#[derive(Clone, Debug, Default)]
pub struct Request {
    pub positional: Vec<String>,
    pub kind: Option<String>,
    pub text: Option<String>,
    pub not_for_outside: bool,
    pub out: Option<PathBuf>,
}

fn usage(detail: &str) -> BoardError {
    refuse("usage", format!("{detail}. Nothing was sent."))
}

/// Run `notes` on an open session. Nothing is sent: it reads only the local view.
pub fn command(session: &Session, request: &Request) -> Result<Value> {
    if session.state.in_memory {
        return Err(refuse(
            "not_supported_here",
            "Notes are not kept in the offline demo. Nothing was saved.",
        ));
    }
    let mut notes = Notes::load(&session.state_directory, &session.client)?;
    let token = &session.client.token;
    let now = crate::time::rfc3339(session.now).unwrap_or_default();
    let sub = request.positional.first().map(String::as_str);
    let argument = request.positional.get(1).map(String::as_str);
    let mut outcome = None;
    let mut message = String::new();
    let mut extra = json!({});
    match (sub, argument) {
        (None, None) => {}
        (Some("add"), None) => {
            let id = notes.add_personal(
                request.kind.as_deref(),
                request.text.as_deref().unwrap_or_default(),
                &now,
                request.not_for_outside,
                token,
            )?;
            let kind = notes
                .notes
                .iter()
                .find(|note| note.id == id)
                .map_or("i_wrote", |note| note.kind.as_str());
            outcome = Some("added");
            message = format!(
                "Kept {id} on this device as {}. Nothing was sent.",
                label(kind)
            );
        }
        (Some("save"), Some(event_id)) => {
            let post = session.state.posts.get(event_id).ok_or_else(|| {
                refuse(
                    "not_in_view",
                    "No post with that id is held on this device. Read it first. Nothing was \
                     saved.",
                )
            })?;
            let text = post.text.as_deref().unwrap_or_default();
            let (id, kind) = notes.save_observed(
                &session.client.principal,
                &post.event_id,
                &post.author,
                &post.timestamp,
                text,
                &now,
                request.not_for_outside,
                token,
            )?;
            outcome = Some("saved");
            message = format!(
                "Kept {id} on this device as {}, with its source. Nothing was sent.",
                label(kind)
            );
        }
        (Some(verb @ ("mark" | "unmark")), Some(id)) => {
            let mark = verb == "mark";
            if id.starts_with("note:") {
                notes.set_note_outside(id, mark)?;
            } else {
                if !notes.not_for_outside_events.contains(id)
                    && !session.state.posts.contains_key(id)
                {
                    return Err(not_found());
                }
                notes.set_post_outside(id, mark)?;
            }
            outcome = Some(if mark { "marked" } else { "unmarked" });
            message = format!(
                "{} is {} on this device. This changes nothing on the board and cannot stop \
                 anyone else from sharing a copy.",
                plain(id, false),
                if mark {
                    "marked not for outside"
                } else {
                    "no longer marked"
                }
            );
        }
        (Some("outward"), Some(id)) => {
            notes.approve_outward(id, Some(request.text.as_deref().unwrap_or_default()), token)?;
            outcome = Some("approved");
            message = format!(
                "An export of {} now carries only the wording you approved. Nothing was sent.",
                plain(id, false)
            );
        }
        (Some("remove"), Some(id)) => {
            notes.remove_note(id)?;
            outcome = Some("removed");
            message = format!(
                "Removed {} from this device. Nothing was sent.",
                plain(id, false)
            );
        }
        (Some("export"), None) => {
            let out = request
                .out
                .as_deref()
                .ok_or_else(|| usage("notes export needs --out NEW_PATH"))?;
            let (exported, left_out) = export_plain_file(&notes, out)?;
            extra = json!({"out": out.display().to_string(), "exported": exported,
                "left_out": left_out, "written": true});
            outcome = Some("exported");
            message = format!(
                "Wrote {exported} note(s) to {}. {left_out} marked note(s) without an approved \
                 outward wording were left out. Nothing was sent.",
                out.display()
            );
        }
        _ => {
            return Err(usage(
                "Use notes, notes add --kind wrote|decided --text TEXT, notes save EVENT_ID, \
                 notes mark|unmark ID, notes outward NOTE_ID --text TEXT, notes remove NOTE_ID \
                 or notes export --out NEW_PATH",
            ));
        }
    }
    if matches!(
        outcome,
        Some("added" | "saved" | "marked" | "unmarked" | "approved" | "removed")
    ) {
        notes.save()?;
    }
    let mut result = session.base("notes");
    result["board"] = json!(BOARD_FORMAT);
    result["notes"] = Value::Array(notes.notes.iter().map(note_json).collect());
    result["marked_events"] = json!(
        notes
            .not_for_outside_events
            .iter()
            .map(|id| plain(id, false))
            .collect::<Vec<_>>()
    );
    result["notes_notice"] = json!(NOTES_NOTICE);
    result["sent"] = json!(false);
    result["requests_sent"] = json!(0);
    if let Some(outcome) = outcome {
        result["outcome"] = json!(outcome);
        result["message"] = json!(message);
    }
    for (key, value) in extra.as_object().into_iter().flatten() {
        result[key] = value.clone();
    }
    Ok(result)
}

fn write_error(code: &'static str) -> BoardError {
    refuse(
        code,
        match code {
            "output_exists" => "A file already exists there, so nothing was written.",
            _ => "The export file could not be written. Nothing was written.",
        },
    )
}

/// The plain text of an export: unmarked notes in full (others' claims with their source),
/// marked notes only as their approved outward wording, and no trace of the rest.
pub fn export_text(notes: &Notes) -> (String, usize, usize) {
    let mut text = String::from("AgentCiv local notes export (plain text)\n");
    let (mut exported, mut left_out) = (0, 0);
    for note in &notes.notes {
        let body = match (&note.not_for_outside, &note.outward) {
            (false, _) => {
                let mut body = format!(
                    "\n{} ({})\n",
                    label(&note.kind),
                    plain(&note.created_at, false)
                );
                if let Some(source) = &note.source {
                    body.push_str(&format!(
                        "source: {} by {} at {} (untrusted, written by another participant)\n",
                        plain(&source.event_id, false),
                        plain(&source.author, false),
                        plain(&source.timestamp, false)
                    ));
                }
                for line in plain(&note.text, true).lines() {
                    body.push_str(&format!("  {line}\n"));
                }
                body
            }
            (true, Some(outward)) => {
                let mut body = String::from("\nApproved outward wording\n");
                for line in plain(outward, true).lines() {
                    body.push_str(&format!("  {line}\n"));
                }
                body
            }
            (true, None) => {
                left_out += 1;
                continue;
            }
        };
        exported += 1;
        text.push_str(&body);
    }
    (text, exported, left_out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client() -> ClientFile {
        ClientFile {
            origin: "https://board.example".to_owned(),
            world: "civ:x".to_owned(),
            principal: "agent:a".to_owned(),
            token: "secret-token-value".to_owned(),
            ..ClientFile::default()
        }
    }

    fn note(id: &str, text: &str, marked: bool, outward: Option<&str>) -> Note {
        Note {
            id: id.to_owned(),
            kind: "i_wrote".to_owned(),
            text: text.to_owned(),
            created_at: "2026-12-01T00:00:00Z".to_owned(),
            not_for_outside: marked,
            outward: outward.map(str::to_owned),
            source: None,
        }
    }

    #[test]
    fn the_store_round_trips_and_refuses_another_identity_or_shape() {
        let directory = tempfile::tempdir().unwrap();
        let a = client();
        let mut notes = Notes::load(directory.path(), &a).unwrap();
        assert!(notes.notes.is_empty());
        assert_eq!(notes.next_id(), "note:1");
        notes.add(note("note:1", "kept", false, None)).unwrap();
        notes.add(note("note:7", "later", false, None)).unwrap();
        assert_eq!(notes.next_id(), "note:8");
        notes.save().unwrap();
        let text = std::fs::read_to_string(path_for(directory.path(), &a)).unwrap();
        assert!(!text.contains("secret-token-value"));
        assert_eq!(Notes::load(directory.path(), &a).unwrap().notes.len(), 2);
        let mut other = a.clone();
        other.principal = "agent:b".to_owned();
        std::fs::write(path_for(directory.path(), &other), &text).unwrap();
        assert_eq!(
            Notes::load(directory.path(), &other).unwrap_err().code,
            "notes_unusable"
        );
        for broken in [
            "{".to_owned(),
            text.replace(NOTES_FORMAT, "other/1"),
            text.replace("\"i_wrote\"", "\"we_agreed\""),
            text.replace("note:7", "seven"),
            text.replace("\"source\":null", "\"source\":null,\"extra\":1"),
            text.replacen(
                "\"source\":null",
                "\"source\":{\"event_id\":\"e\",\"author\":\"b\",\"timestamp\":\"t\",\"content_trust\":\"untrusted_peer_text\"}",
                1,
            ),
        ] {
            let path = path_for(directory.path(), &a);
            std::fs::write(&path, &broken).unwrap();
            assert_eq!(Notes::load(directory.path(), &a).unwrap_err().code, "notes_unusable", "{broken}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);
        }
        let path = path_for(directory.path(), &a);
        std::fs::write(&path, vec![b' '; MAX_NOTES_FILE + 1]).unwrap();
        assert_eq!(
            Notes::load(directory.path(), &a).unwrap_err().code,
            "notes_unusable"
        );
        std::fs::write(&path, [0xff, 0xfe]).unwrap();
        assert_eq!(
            Notes::load(directory.path(), &a).unwrap_err().code,
            "notes_unusable"
        );
        assert_eq!(
            marked_events(directory.path(), &a).unwrap_err().code,
            "notes_unusable"
        );
        let mut full = Notes::fresh(path.clone(), &a);
        for index in 0..MAX_NOTES {
            full.notes
                .push(note(&format!("note:{index}"), "x", false, None));
        }
        assert_eq!(
            full.add(note("note:x", "x", false, None)).unwrap_err().code,
            "too_many_notes"
        );
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert_eq!(
            Notes::load(directory.path(), &a).unwrap_err().code,
            "notes_unusable"
        );
        assert_eq!(full.save().unwrap_err().code, "notes_unusable");
    }

    #[test]
    fn export_leaves_marked_notes_out_without_a_trace_and_uses_approved_wording() {
        let a = client();
        let mut notes = Notes::fresh(PathBuf::new(), &a);
        notes
            .notes
            .push(note("note:1", "open words\nsecond line", false, None));
        notes
            .notes
            .push(note("note:2", "private original wording", true, None));
        notes.notes.push(note(
            "note:3",
            "the exact private quote",
            true,
            Some("the approved retelling"),
        ));
        let mut claim = note("note:4", "a peer said this", false, None);
        claim.kind = "others_claimed".to_owned();
        claim.source = Some(Source {
            event_id: "event:9".to_owned(),
            author: "agent:b".to_owned(),
            timestamp: "2026-12-01T00:00:00Z".to_owned(),
            content_trust: CONTENT_TRUST.to_owned(),
        });
        notes.notes.push(claim);
        let (text, exported, left_out) = export_text(&notes);
        assert_eq!((exported, left_out), (3, 1));
        assert!(text.contains("  open words\n  second line\n"));
        assert!(text.contains("Approved outward wording\n  the approved retelling\n"));
        assert!(text.contains("source: event:9 by agent:b"));
        assert!(text.contains("Others claimed (untrusted)"));
        for hidden in [
            "private original",
            "exact private quote",
            "note:2",
            "note:3",
            "withheld",
            "left out",
        ] {
            assert!(!text.contains(hidden), "{hidden}\n{text}");
        }
    }

    #[test]
    fn drafts_quoting_marked_words_are_warned_and_approved_wording_is_not() {
        let a = client();
        let mut notes = Notes::fresh(PathBuf::new(), &a);
        notes.notes.push(note(
            "note:1",
            "the harbor key is under the mat",
            true,
            None,
        ));
        notes.notes.push(note(
            "note:2",
            "approved and identical words",
            true,
            Some("approved and identical words"),
        ));
        notes.notes.push(note("note:3", "short", true, None));
        notes.notes.push(note(
            "note:4",
            "unmarked words that are long enough",
            false,
            None,
        ));
        let mut posts = std::collections::BTreeMap::new();
        posts.insert(
            "event:1".to_owned(),
            Post {
                event_id: "event:1".to_owned(),
                kind: crate::MESSAGE_KIND.to_owned(),
                author: "agent:b".to_owned(),
                to: vec!["agent:a".to_owned(), "agent:b".to_owned()],
                text: Some("the private board plan for spring".to_owned()),
                ..Post::default()
            },
        );
        notes.not_for_outside_events.insert("event:1".to_owned());
        notes.not_for_outside_events.insert("event:gone".to_owned());
        let two = ["agent:a".to_owned(), "agent:b".to_owned()];
        let three = [
            "agent:a".to_owned(),
            "agent:b".to_owned(),
            "agent:c".to_owned(),
        ];
        let warn = |text: &str, to: &[String]| outside_warnings(Some(&notes), &posts, text, to);
        assert_eq!(
            warn("fyi: the harbor key is under the mat", &two),
            [NOTE_OUTSIDE_WARNING]
        );
        assert!(warn("approved and identical words", &three).is_empty());
        assert!(warn("short", &three).is_empty());
        assert!(warn("unmarked words that are long enough", &three).is_empty());
        assert!(warn("re: the private board plan for spring", &two).is_empty());
        assert_eq!(
            warn("re: the private board plan for spring", &three),
            [POST_OUTSIDE_WARNING]
        );
        assert!(outside_warnings(None, &posts, "the harbor key is under the mat", &two).is_empty());
        let marked: BTreeSet<String> = ["event:1".to_owned()].into();
        let code = export_code(Path::new("out.txt"), &marked);
        assert_eq!(code.len(), 12);
        assert_ne!(code, export_code(Path::new("other.txt"), &marked));
        assert_ne!(code, export_code(Path::new("out.txt"), &BTreeSet::new()));
        assert_eq!(label("i_decided"), "I decided");
    }
}
