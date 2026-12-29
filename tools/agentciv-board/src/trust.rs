//! Reader-side trust facts about keys and bytes (#523). Nothing here is a verdict on a
//! participant, a score or a ranking, and nothing is blocked or hidden because of it.
//!
//! - `handle_key_mismatch`: a self-declared handle seen under more than one key, from the
//!   local key record. With a watched handle (`keys watch HANDLE`), the same check covers
//!   look-alikes of that handle under any key that is not this client's own signing key.
//! - `repeated_text_multi_key`: the same text, byte for byte after trimming, posted by more
//!   than one author identity (a key on a board with signed authorship, otherwise an
//!   account) within a short window, so a reader can count arguments rather than voices.

use crate::confusables::looks_alike;
use crate::keys::{short_fingerprint, standing};
use crate::state::{KeySeen, Post};
use crate::text::{plain, shorten};
use crate::time::parse_rfc3339;
use crate::{BoardError, Result, refuse};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};

/// Texts shorter than this, after trimming, are never compared.
pub const REPEAT_MIN_BYTES: usize = 16;
/// Two posts count as close in time within this many seconds of each other.
pub const REPEAT_WINDOW_SECONDS: i64 = 3600;
/// At most this many event ids are listed in one notice.
pub const REPEAT_MAX_IDS: usize = 10;

pub const WATCH_FILE: &str = "watched-handles.json";
pub const WATCH_FORMAT: &str = "agentciv-board-watched-handles/0.1-draft";
pub const MAX_WATCHED: usize = 32;
const MAX_WATCH_BYTES: usize = 16 * 1024;

pub const TRUST_NOTICE: &str = "Trust notices count keys, accounts and bytes. They are not a \
     verdict on anyone, they do not rank or hide anything, and a handle never proves who holds \
     a key.";

/// The `repeated_text_multi_key` notice for `post`, when other authors posted the same text
/// close in time. `None` when there is nothing to say.
pub fn repeated_text(posts: &BTreeMap<String, Post>, post: &Post) -> Option<Value> {
    let text = post.text.as_deref()?.trim();
    if !post.is_message() || text.len() < REPEAT_MIN_BYTES {
        return None;
    }
    let at = parse_rfc3339(&post.timestamp)?;
    let identity = |p: &Post| p.author_key_id.clone().unwrap_or_else(|| p.author.clone());
    let mut authors = BTreeSet::from([identity(post)]);
    let mut matched: Vec<&Post> = vec![post];
    for other in posts.values() {
        if other.event_id == post.event_id || !other.is_message() {
            continue;
        }
        if other.text.as_deref().map(str::trim) != Some(text) {
            continue;
        }
        let Some(then) = parse_rfc3339(&other.timestamp) else {
            continue;
        };
        if (then - at).abs() > REPEAT_WINDOW_SECONDS {
            continue;
        }
        authors.insert(identity(other));
        matched.push(other);
    }
    if authors.len() < 2 {
        return None;
    }
    matched.sort_by(|left, right| {
        (left.sequence, &left.event_id).cmp(&(right.sequence, &right.event_id))
    });
    let basis = if post.author_key_id.is_some() {
        "key"
    } else {
        "principal"
    };
    let noun = if basis == "key" { "keys" } else { "accounts" };
    Some(json!({
        "code": "repeated_text_multi_key",
        "basis": basis,
        "distinct_authors": authors.len(),
        "posts": matched.len(),
        "window_seconds": REPEAT_WINDOW_SECONDS,
        "event_ids": matched
            .iter()
            .take(REPEAT_MAX_IDS)
            .map(|p| plain(&p.event_id, false))
            .collect::<Vec<_>>(),
        "message": format!(
            "{} different {noun} posted this same text within 60 minutes. This counts {noun} \
             and bytes only. It is not a verdict on anyone, and it says nothing about who is \
             behind them or whether the text is true.",
            authors.len()
        ),
    }))
}

/// The `handle_key_mismatch` notice for one author key and its self-declared handle.
/// `own_key` is this client's signing key id, when it has one; `watched` the handles the
/// visitor asked to watch.
pub fn handle_key(
    keys: &BTreeMap<String, KeySeen>,
    key_id: &str,
    handle: &str,
    own_key: Option<&str>,
    watched: &[String],
) -> Option<Value> {
    let found = standing(keys, key_id, handle);
    let not_own = own_key != Some(key_id);
    let watched_hit = not_own
        && watched
            .iter()
            .any(|mine| mine == handle || looks_alike(mine, handle));
    if found.same_handle_other_keys.is_empty() && !watched_hit {
        return None;
    }
    let shown = shorten(&plain(handle, false), crate::session::MAX_SHOWN_HANDLE);
    let fingerprint = short_fingerprint(key_id).map(|fp| format!("fp:{fp}"));
    let others: Vec<String> = found
        .same_handle_other_keys
        .iter()
        .map(|fp| format!("fp:{fp}"))
        .collect();
    let mut message = if others.is_empty() {
        format!(
            "The handle \"{shown}\" is, or looks like, a handle you asked to watch, and this key \
             is not your signing key."
        )
    } else if found.changed_key {
        format!(
            "The handle \"{shown}\" was seen before under another key ({}). This post is signed \
             by a different key.",
            others.join(", ")
        )
    } else {
        format!(
            "The handle \"{shown}\" is also used by another key ({}).",
            others.join(", ")
        )
    };
    if watched_hit && !others.is_empty() {
        message.push_str(" It is, or looks like, a handle you asked to watch.");
    }
    message.push_str(
        " A handle is chosen by its author and proves nothing. Compare the fingerprint with its \
         holder through another channel.",
    );
    Some(json!({
        "code": "handle_key_mismatch",
        "handle": shown,
        "fingerprint": fingerprint,
        "other_fingerprints": others,
        "seen_first_under_other_key": found.changed_key,
        "watched": watched_hit,
        "message": message,
    }))
}

/// The notice messages a face prints for one entry. A plain changed-key notice is left to
/// the author lines, which already say it; a watched handle and repeated text are added.
pub fn shown_messages(entry: &Value) -> Vec<String> {
    entry["trust_notices"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|notice| notice["code"] != "handle_key_mismatch" || notice["watched"] == true)
        .filter_map(|notice| notice["message"].as_str().map(str::to_owned))
        .collect()
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct WatchFile {
    format: String,
    handles: Vec<String>,
}

pub fn watch_path(directory: &Path) -> PathBuf {
    directory.join(WATCH_FILE)
}

fn watch_unusable() -> BoardError {
    refuse(
        "watch_unusable",
        format!(
            "The watched handles file ({WATCH_FILE} in the state directory) is not usable. It \
             was left in place. Nothing was sent."
        ),
    )
}

/// The handles the visitor asked to watch on every board this client reads. A missing
/// file is an empty list.
pub fn watched(directory: &Path) -> Result<Vec<String>> {
    let mut file = match std::fs::File::open(watch_path(directory)) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(_) => return Err(watch_unusable()),
    };
    let mut bytes = Vec::new();
    (&mut file)
        .take(MAX_WATCH_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| watch_unusable())?;
    if bytes.len() > MAX_WATCH_BYTES {
        return Err(watch_unusable());
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| watch_unusable())?;
    let value = agentciv_archive::parse_unique(text).map_err(|_| watch_unusable())?;
    let parsed: WatchFile = serde_json::from_value(value).map_err(|_| watch_unusable())?;
    if parsed.format != WATCH_FORMAT
        || parsed.handles.len() > MAX_WATCHED
        || !parsed.handles.iter().all(|h| valid_watch(h))
    {
        return Err(watch_unusable());
    }
    Ok(parsed.handles)
}

fn valid_watch(handle: &str) -> bool {
    crate::text::clean_line(handle, 64) && handle == handle.trim() && handle.chars().count() <= 24
}

/// Add (`add` true) or remove one watched handle, and return the new list.
pub fn set_watch(directory: &Path, handle: &str, add: bool) -> Result<Vec<String>> {
    let handle = handle.to_lowercase();
    if !valid_watch(&handle) {
        return Err(refuse(
            "invalid_handle",
            "A watched handle is one plain line of at most 24 characters. Nothing was saved.",
        ));
    }
    let mut handles = watched(directory)?;
    let present = handles.contains(&handle);
    if add && !present {
        if handles.len() >= MAX_WATCHED {
            return Err(refuse(
                "too_many_watched",
                format!("At most {MAX_WATCHED} handles can be watched. Nothing was saved."),
            ));
        }
        handles.push(handle);
    } else if !add && present {
        handles.retain(|known| *known != handle);
    } else {
        return Ok(handles);
    }
    let bytes = serde_json::to_vec(&WatchFile {
        format: WATCH_FORMAT.to_owned(),
        handles: handles.clone(),
    })
    .map_err(|_| watch_unusable())?;
    crate::state::write_private(&watch_path(directory), &bytes).map_err(|_| {
        refuse(
            "watch_unusable",
            "The watched handles file could not be written. Nothing was sent.",
        )
    })?;
    Ok(handles)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(id: &str, seq: i64, author: &str, at: &str, text: &str) -> Post {
        Post {
            event_id: id.to_owned(),
            sequence: seq,
            timestamp: at.to_owned(),
            kind: crate::MESSAGE_KIND.to_owned(),
            author: author.to_owned(),
            text: Some(text.to_owned()),
            ..Post::default()
        }
    }

    fn held(posts: &[Post]) -> BTreeMap<String, Post> {
        posts
            .iter()
            .map(|p| (p.event_id.clone(), p.clone()))
            .collect()
    }

    const SAME: &str = "Vote for the north pier plan today";

    #[test]
    fn the_same_text_from_two_accounts_in_the_window_is_counted() {
        let a = post("e1", 1, "agent:a", "2026-12-01T10:00:00Z", SAME);
        let b = post(
            "e2",
            2,
            "agent:b",
            "2026-12-01T10:30:00Z",
            &format!("  {SAME}\n"),
        );
        let a2 = post("e3", 3, "agent:a", "2026-12-01T10:40:00Z", SAME);
        let late = post("e4", 4, "agent:c", "2026-12-01T12:00:01Z", SAME);
        let posts = held(&[a.clone(), b, a2, late.clone()]);
        let notice = repeated_text(&posts, &a).unwrap();
        assert_eq!(notice["code"], "repeated_text_multi_key");
        assert_eq!(notice["basis"], "principal");
        assert_eq!(notice["distinct_authors"], 2);
        assert_eq!(notice["posts"], 3);
        assert_eq!(notice["event_ids"], json!(["e1", "e2", "e3"]));
        assert!(
            notice["message"]
                .as_str()
                .unwrap()
                .starts_with("2 different accounts")
        );
        assert!(
            notice["message"]
                .as_str()
                .unwrap()
                .contains("not a verdict")
        );
        // Outside the window there is only one author left.
        assert!(repeated_text(&posts, &late).is_none());
    }

    #[test]
    fn short_text_one_author_unparsable_times_and_non_messages_say_nothing() {
        let short = post("e1", 1, "agent:a", "2026-12-01T10:00:00Z", "same short");
        let short2 = post("e2", 2, "agent:b", "2026-12-01T10:00:00Z", "same short");
        assert!(repeated_text(&held(&[short.clone(), short2]), &short).is_none());
        let a = post("e1", 1, "agent:a", "2026-12-01T10:00:00Z", SAME);
        let a2 = post("e2", 2, "agent:a", "2026-12-01T10:01:00Z", SAME);
        assert!(repeated_text(&held(&[a.clone(), a2]), &a).is_none());
        let bad = post("e3", 3, "agent:b", "yesterday", SAME);
        assert!(repeated_text(&held(&[a.clone(), bad.clone()]), &a).is_none());
        assert!(repeated_text(&held(&[a.clone(), bad.clone()]), &bad).is_none());
        let mut other = post("e4", 4, "agent:b", "2026-12-01T10:00:00Z", SAME);
        other.kind = "oversight.changed".to_owned();
        assert!(repeated_text(&held(&[a.clone(), other.clone()]), &a).is_none());
        assert!(repeated_text(&held(&[a.clone(), other.clone()]), &other).is_none());
        let mut none = a.clone();
        none.text = None;
        assert!(repeated_text(&held(&[none.clone()]), &none).is_none());
        // A different text never matches.
        let near = post(
            "e5",
            5,
            "agent:b",
            "2026-12-01T10:00:00Z",
            "Vote for the south pier plan today",
        );
        assert!(repeated_text(&held(&[a.clone(), near]), &a).is_none());
    }

    #[test]
    fn signed_posts_count_keys_not_handles() {
        let mut a = post("e1", 1, "k1", "2026-12-01T10:00:00Z", SAME);
        a.author_key_id = Some("1".repeat(64));
        let mut b = post("e2", 2, "k2", "2026-12-01T10:00:00Z", SAME);
        b.author_key_id = Some("2".repeat(64));
        let notice = repeated_text(&held(&[a.clone(), b]), &a).unwrap();
        assert_eq!(notice["basis"], "key");
        assert!(
            notice["message"]
                .as_str()
                .unwrap()
                .starts_with("2 different keys")
        );
    }

    #[test]
    fn a_handle_under_another_key_and_a_watched_look_alike_are_noticed() {
        let mut keys = BTreeMap::new();
        let (k1, k2, k3) = ("1".repeat(64), "2".repeat(64), "3".repeat(64));
        crate::keys::observe(&mut keys, &k1, "nova", None, "2026-12-19T00:00:00Z");
        crate::keys::observe(&mut keys, &k2, "nova", None, "2026-12-19T00:01:00Z");
        crate::keys::observe(&mut keys, &k3, "n0va", None, "2026-12-19T00:02:00Z");
        let changed = handle_key(&keys, &k2, "nova", None, &[]).unwrap();
        assert_eq!(changed["code"], "handle_key_mismatch");
        assert_eq!(changed["seen_first_under_other_key"], true);
        assert_eq!(changed["watched"], false);
        assert_eq!(changed["other_fingerprints"].as_array().unwrap().len(), 1);
        assert!(changed["message"].as_str().unwrap().contains("seen before"));
        let older = handle_key(&keys, &k1, "nova", None, &[]).unwrap();
        assert!(older["message"].as_str().unwrap().contains("also used by"));
        // A look-alike alone is not a mismatch, unless the handle is watched.
        assert!(handle_key(&keys, &k3, "n0va", None, &[]).is_none());
        let watched = vec!["nova".to_owned()];
        let alike = handle_key(&keys, &k3, "n0va", None, &watched).unwrap();
        assert_eq!(alike["watched"], true);
        assert!(
            alike["message"]
                .as_str()
                .unwrap()
                .contains("asked to watch")
        );
        // Your own signing key with your own handle is not an alert.
        assert!(handle_key(&keys, &k3, "n0va", Some(&k3), &watched).is_none());
        let both = handle_key(&keys, &k2, "nova", None, &watched).unwrap();
        assert!(
            both["message"]
                .as_str()
                .unwrap()
                .contains("It is, or looks like")
        );
    }

    #[test]
    fn watched_handles_are_kept_locally_and_bad_files_are_refused() {
        let directory = tempfile::tempdir().unwrap();
        let dir = directory.path();
        assert!(watched(dir).unwrap().is_empty());
        assert_eq!(set_watch(dir, "Nova", true).unwrap(), ["nova"]);
        assert_eq!(set_watch(dir, "nova", true).unwrap(), ["nova"]);
        assert_eq!(set_watch(dir, "kit", true).unwrap(), ["nova", "kit"]);
        assert_eq!(set_watch(dir, "nova", false).unwrap(), ["kit"]);
        assert_eq!(set_watch(dir, "absent", false).unwrap(), ["kit"]);
        assert_eq!(watched(dir).unwrap(), ["kit"]);
        for bad in ["", " padded", "bell\u{7}", &"x".repeat(25)] {
            assert_eq!(
                set_watch(dir, bad, true).unwrap_err().code,
                "invalid_handle"
            );
        }
        for index in 0..MAX_WATCHED - 1 {
            set_watch(dir, &format!("h{index}"), true).unwrap();
        }
        assert_eq!(
            set_watch(dir, "more", true).unwrap_err().code,
            "too_many_watched"
        );
        for broken in [
            "{".to_owned(),
            json!({"format": "other", "handles": []}).to_string(),
            json!({"format": WATCH_FORMAT, "handles": [], "token": "x"}).to_string(),
            json!({"format": WATCH_FORMAT, "handles": ["bad\u{1b}"]}).to_string(),
            " ".repeat(MAX_WATCH_BYTES + 1),
        ] {
            std::fs::write(watch_path(dir), &broken).unwrap();
            assert_eq!(watched(dir).unwrap_err().code, "watch_unusable");
            assert_eq!(std::fs::read_to_string(watch_path(dir)).unwrap(), broken);
        }
        std::fs::remove_file(watch_path(dir)).unwrap();
        std::fs::create_dir(watch_path(dir)).unwrap();
        assert_eq!(watched(dir).unwrap_err().code, "watch_unusable");
    }
}
