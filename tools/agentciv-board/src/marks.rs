//! Explicit local reading marks for bounded windows. An event on an older
//! page can still be new to the reader. Never advance a sequence watermark.
use crate::state::{MAX_STATE_BYTES, Post, State, write_private};
use crate::{BoardError, Result, refuse};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, io::Read};

fn fingerprint(data: &impl Serialize) -> String {
    let bytes = serde_json::to_vec(data).expect("plain message fields serialize");
    use std::fmt::Write;
    let mut out = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        write!(out, "{byte:02x}").expect("writing to a string");
    }
    out
}

fn failure() -> BoardError {
    refuse("marks_unavailable", "Check the local reading marks.")
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    identity: String,
    events: BTreeMap<String, String>,
}

impl Saved {
    fn load(state: &State) -> Result<Self> {
        let identity = fingerprint(&(&state.origin, &state.world, &state.principal));
        let file = match std::fs::File::open(state.path.with_extension("desktop-seen")) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self {
                    identity,
                    events: BTreeMap::new(),
                });
            }
            Err(_) => return Err(failure()),
        };
        let mut bytes = Vec::new();
        file.take(MAX_STATE_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| failure())?;
        if bytes.len() > MAX_STATE_BYTES {
            return Err(failure());
        }
        let saved: Self = serde_json::from_slice(&bytes).map_err(|_| failure())?;
        if saved.identity != identity
            || saved.events.iter().any(|(key, value)| {
                [key, value]
                    .iter()
                    .any(|s| s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()))
            })
        {
            return Err(failure());
        }
        Ok(saved)
    }
}

#[derive(Clone, Debug)]
pub struct Mark {
    identity: String,
    event: String,
    version: String,
    previous: Option<String>,
    area: String,
}

impl Mark {
    pub fn conversation(&self) -> &str {
        &self.area
    }

    pub fn is_new(&self) -> bool {
        self.previous.as_ref() != Some(&self.version)
    }
}

#[derive(Default)]
pub struct Window {
    pub notes: BTreeMap<String, Mark>,
    pub gap: bool,
    pub unavailable: bool,
}

impl Window {
    /// Only a full, unfiltered snapshot can establish that a marked id vanished.
    pub fn inspect<'a>(
        state: &State,
        posts: impl Iterator<Item = &'a Post>,
        complete: bool,
    ) -> Self {
        let mut result = Self::default();
        let mut saved = Saved::load(state).unwrap_or_else(|_| {
            result.unavailable = true;
            Saved {
                identity: String::new(),
                events: BTreeMap::new(),
            }
        });
        for post in posts.filter(|p| p.is_message()) {
            let event = fingerprint(&post.event_id);
            let previous = saved.events.remove(&event);
            let mut readers = post.audience();
            readers.sort();
            let mark = Mark {
                identity: saved.identity.clone(),
                area: fingerprint(&(readers, &post.topic)),
                event,
                version: fingerprint(post),
                previous,
            };
            result.gap |= mark.previous.is_some() && mark.is_new();
            result.notes.insert(post.event_id.clone(), mark);
        }
        result.gap |= complete && !saved.events.is_empty();
        result
    }
}

/// Save only the selected conversation's displayed versions, without a network
/// request. Concurrent marks for other notes survive. A stale window cannot
/// replace a more recent mark for a changed event.
pub fn remember(state: &State, marks: &[Mark]) -> Result<()> {
    let first = marks.first().ok_or_else(failure)?;
    let _guard = state.save_lock()?;
    let mut saved = Saved::load(state)?;
    for mark in marks {
        if mark.identity != saved.identity || mark.area != first.area {
            return Err(failure());
        }
        let previous = saved.events.get(&mark.event);
        if previous == Some(&mark.version) {
            continue;
        }
        if previous != mark.previous.as_ref() {
            return Err(failure());
        }
        saved
            .events
            .insert(mark.event.clone(), mark.version.clone());
    }
    let bytes = serde_json::to_vec(&saved).map_err(|_| failure())?;
    if bytes.len() > MAX_STATE_BYTES {
        return Err(failure());
    }
    write_private(&state.path.with_extension("desktop-seen"), &bytes).map_err(|_| failure())
}
