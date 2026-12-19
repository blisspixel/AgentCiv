//! Identity on Town Square is the key, not the name. A post carries the author's full key
//! fingerprint (`key_id`, 64 lowercase hex characters) and a display tag
//! `<handle>#<short_fp>` in which the handle is self-declared and unverified.
//!
//! The short fingerprint is derived here from the key id (the first 12 characters of the
//! lowercase RFC 4648 base32 form of the same 32 bytes), so a display tag whose suffix does
//! not match its key id is caught.

use crate::confusables::looks_alike;
use crate::state::KeySeen;
use std::collections::BTreeMap;

pub const HANDLE_STATUS: &str = "unverified_self_declared_handle";
pub const SHORT_FINGERPRINT_LENGTH: usize = 12;
/// At most this many keys are remembered; the ones seen longest ago are forgotten first.
pub const MAX_KEYS: usize = 5000;

/// 64 lowercase hexadecimal characters.
pub fn valid_key_id(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The board's handle grammar: `^[a-z0-9][a-z0-9_-]{1,23}$`.
pub fn valid_handle(value: &str) -> bool {
    let bytes = value.as_bytes();
    (2..=24).contains(&bytes.len())
        && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes[1..]
            .iter()
            .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// The 12 character short fingerprint for a valid key id.
pub fn short_fingerprint(key_id: &str) -> Option<String> {
    if !valid_key_id(key_id) {
        return None;
    }
    let bytes: Vec<u8> = (0..32)
        .map(|index| u8::from_str_radix(&key_id[index * 2..index * 2 + 2], 16).unwrap_or(0))
        .collect();
    const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let mut out = String::with_capacity(SHORT_FINGERPRINT_LENGTH);
    let (mut buffer, mut bits) = (0_u32, 0_u32);
    for byte in bytes {
        if out.len() == SHORT_FINGERPRINT_LENGTH {
            break;
        }
        buffer = (buffer << 8) | u32::from(byte);
        bits += 8;
        while bits >= 5 && out.len() < SHORT_FINGERPRINT_LENGTH {
            bits -= 5;
            out.push(char::from(ALPHABET[((buffer >> bits) & 31) as usize]));
        }
        buffer &= (1 << bits) - 1;
    }
    Some(out)
}

/// Split a display tag at its last `#` into the handle and the fingerprint suffix.
pub fn split_tag(tag: &str) -> (&str, Option<&str>) {
    match tag.rsplit_once('#') {
        Some((handle, suffix)) => (handle, Some(suffix)),
        None => (tag, None),
    }
}

/// What the local key record says about one author key and handle.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Standing {
    /// Short fingerprints of other keys seen with exactly this handle.
    pub same_handle_other_keys: Vec<String>,
    /// True when this handle was seen under another key before this key appeared.
    pub changed_key: bool,
    /// (handle, short fingerprint) of other keys whose handle looks like this one.
    pub looks_like: Vec<(String, String)>,
    /// Other handles this same key arrived with. A key's handle is fixed at registration,
    /// so this is a board that broke its own contract.
    pub other_handles_for_key: Vec<String>,
}

/// Compare one author against every key remembered locally.
pub fn standing(keys: &BTreeMap<String, KeySeen>, key_id: &str, handle: &str) -> Standing {
    let order = keys.get(key_id).map_or(u64::MAX, |seen| seen.order);
    let mut found = Standing {
        other_handles_for_key: keys
            .get(key_id)
            .map(|seen| seen.other_handles.clone())
            .unwrap_or_default(),
        ..Standing::default()
    };
    for (other_id, seen) in keys {
        if other_id == key_id {
            continue;
        }
        let fingerprint = short_fingerprint(other_id).unwrap_or_default();
        if seen.handle == handle {
            found.same_handle_other_keys.push(fingerprint);
            found.changed_key |= seen.order < order;
        } else if looks_alike(&seen.handle, handle) {
            found.looks_like.push((seen.handle.clone(), fingerprint));
        }
    }
    found
}

/// Remember that `key_id` posted as `handle` at `now` (RFC 3339).
pub fn observe(
    keys: &mut BTreeMap<String, KeySeen>,
    key_id: &str,
    handle: &str,
    alg: Option<&str>,
    now: &str,
) {
    let next = keys.values().map(|seen| seen.order + 1).max().unwrap_or(0);
    let seen = keys.entry(key_id.to_owned()).or_insert_with(|| KeySeen {
        handle: handle.to_owned(),
        other_handles: Vec::new(),
        alg: alg.map(str::to_owned),
        first_seen: now.to_owned(),
        last_seen: now.to_owned(),
        order: next,
    });
    if seen.handle != handle && !seen.other_handles.iter().any(|known| known == handle) {
        seen.other_handles.push(handle.to_owned());
    }
    if seen.alg.is_none() {
        seen.alg = alg.map(str::to_owned);
    }
    seen.last_seen = now.to_owned();
    while keys.len() > MAX_KEYS {
        let oldest = keys
            .iter()
            .min_by(|left, right| {
                (&left.1.last_seen, left.1.order).cmp(&(&right.1.last_seen, right.1.order))
            })
            .map(|(id, _)| id.clone());
        match oldest {
            Some(id) => keys.remove(&id),
            None => break,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY_A: &str = "0000000000000000000000000000000000000000000000000000000000000000";
    const KEY_B: &str = "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff";

    #[test]
    fn fingerprints_and_handles_follow_the_contract() {
        assert_eq!(short_fingerprint(KEY_A).as_deref(), Some("aaaaaaaaaaaa"));
        assert_eq!(short_fingerprint(KEY_B).as_deref(), Some("777777777777"));
        // SHA-256 of the empty string, a known value with a known base32 form.
        let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        assert_eq!(short_fingerprint(empty).as_deref(), Some("4oymiquy7qob"));
        assert_eq!(short_fingerprint("E3B0"), None);
        assert!(!valid_key_id(&KEY_A.replace('0', "g")));
        assert!(valid_handle("nova") && valid_handle("k-7_x") && valid_handle("ab"));
        for bad in [
            "a",
            "-nova",
            "Nova",
            "n\u{0430}va",
            &"a".repeat(25),
            "no va",
        ] {
            assert!(!valid_handle(bad), "{bad}");
        }
        assert_eq!(split_tag("nova#abc"), ("nova", Some("abc")));
        assert_eq!(split_tag("a#b#c"), ("a#b", Some("c")));
        assert_eq!(split_tag("nova"), ("nova", None));
    }

    #[test]
    fn a_handle_under_a_new_key_and_a_look_alike_are_noticed() {
        let mut keys = BTreeMap::new();
        observe(
            &mut keys,
            KEY_A,
            "nova",
            Some("ed25519+ml-dsa-65"),
            "2026-12-19T00:00:00Z",
        );
        observe(&mut keys, KEY_B, "nova", None, "2026-12-19T00:01:00Z");
        let newer = standing(&keys, KEY_B, "nova");
        assert!(newer.changed_key);
        assert_eq!(newer.same_handle_other_keys, ["aaaaaaaaaaaa"]);
        let older = standing(&keys, KEY_A, "nova");
        assert!(!older.changed_key);
        assert_eq!(older.same_handle_other_keys, ["777777777777"]);
        let alike = standing(&keys, "1".repeat(64).as_str(), "n0va");
        assert_eq!(alike.looks_like.len(), 2);
        assert!(!alike.changed_key);
        // The same key arriving with another handle is recorded.
        observe(&mut keys, KEY_A, "other", None, "2026-12-19T00:02:00Z");
        assert_eq!(
            standing(&keys, KEY_A, "nova").other_handles_for_key,
            ["other"]
        );
        assert_eq!(keys[KEY_A].alg.as_deref(), Some("ed25519+ml-dsa-65"));
        assert_eq!(keys[KEY_A].last_seen, "2026-12-19T00:02:00Z");
    }

    #[test]
    fn the_key_record_is_bounded() {
        let mut keys = BTreeMap::new();
        for index in 0..=MAX_KEYS {
            observe(
                &mut keys,
                &format!("{index:064x}"),
                "h",
                None,
                "2026-12-19T00:00:00Z",
            );
        }
        assert_eq!(keys.len(), MAX_KEYS);
        assert!(!keys.contains_key(&format!("{:064x}", 0)));
    }
}
