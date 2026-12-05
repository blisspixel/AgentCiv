//! `discovery.room_key_history`: the `room_key.changed` operator event (`docs/PEER_LIST.md`
//! section 16, *History record*).
//!
//! At startup, after every discovery check passed, the host compares its configured room key
//! ids with the last recorded set and appends one event only when they differ. The event is the
//! host's record of its own configuration, not a signed statement: the room key signs nothing
//! here, and the rotation document stays the authority. When the verified rotation document
//! links the two sets, the event names the statements by sequence and content digest.

use rusqlite::Connection;
use serde_json::{Value, json};

use super::{Store, StoreError, meta, put_meta};

/// One verified rotation statement, as the event refers to it. Key ids are in increasing order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RotationLink {
    pub sequence: u64,
    pub previous_key_ids: Vec<String>,
    pub next_key_ids: Vec<String>,
    pub content_sha256: String,
}

/// The statements that take `previous` to the newest set: from the newest statement whose
/// previous set equals `previous`, through the newest statement. `None` when no statement
/// starts from `previous` or the newest statement does not end at `current`.
fn linking(previous: &[String], current: &[String], links: &[RotationLink]) -> Option<Value> {
    let last = links.last()?;
    if last.next_key_ids != current {
        return None;
    }
    let first = links
        .iter()
        .rev()
        .find(|link| link.previous_key_ids == previous)?;
    Some(json!({
        "first_sequence": first.sequence,
        "last_sequence": last.sequence,
        "content_sha256": last.content_sha256
    }))
}

fn sorted(key_ids: &[String]) -> Vec<String> {
    let mut sorted = key_ids.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    sorted
}

fn parse_ids(stored: &str) -> Option<Vec<String>> {
    (!stored.is_empty()).then(|| stored.split(',').map(str::to_owned).collect())
}

impl Store {
    /// Record the operator's current room key ids. An empty slice means no room key is
    /// configured. Nothing is written when the set equals the last recorded one, or when no
    /// room key was ever recorded and none is configured now. `links` are the verified rotation
    /// statements of the served document, oldest first, or empty without one.
    pub fn sync_room_keys(
        &self,
        world_id: &str,
        key_ids: &[String],
        links: &[RotationLink],
    ) -> Result<bool, StoreError> {
        self.with_write(|conn| {
            super::operator::in_transaction(conn, |conn| sync_tx(conn, world_id, key_ids, links))
        })
    }

    /// Whether a `room_key.changed` event was ever recorded; the host then advertises
    /// `discovery.room_key_history`, also after the keys were removed.
    pub fn room_key_history_recorded(&self) -> Result<bool, StoreError> {
        self.with_write(|conn| Ok(meta(conn, "room_keys_version")?.is_some()))
    }
}

fn sync_tx(
    conn: &Connection,
    world_id: &str,
    key_ids: &[String],
    links: &[RotationLink],
) -> Result<bool, StoreError> {
    let current = sorted(key_ids);
    let version = meta(conn, "room_keys_version")?;
    let stored = meta(conn, "room_key_ids")?.unwrap_or_default();
    if stored == current.join(",") {
        // Equal sets, or no keys now and none recorded (or recorded as removed).
        return Ok(false);
    }
    let version = version
        .map(|value| value.parse::<i64>().map_err(|_| StoreError::Storage))
        .transpose()?
        .unwrap_or(0)
        .checked_add(1)
        .ok_or(StoreError::Storage)?;
    let previous = parse_ids(&stored);
    let rotation = match &previous {
        Some(previous) if !current.is_empty() => linking(previous, &current, links),
        _ => None,
    };
    let body = json!({"room_keys": {
        "key_ids": (!current.is_empty()).then_some(&current),
        "previous_key_ids": previous,
        "version": version,
        "rotation": rotation
    }});
    super::operator::append(conn, world_id, "room_key.changed", &body)?;
    put_meta(conn, "room_key_ids", &current.join(","))?;
    put_meta(conn, "room_keys_version", &version.to_string())?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).repeat(64)).collect()
    }

    fn link(sequence: u64, previous: &[&str], next: &[&str]) -> RotationLink {
        RotationLink {
            sequence,
            previous_key_ids: ids(previous),
            next_key_ids: ids(next),
            content_sha256: format!("{sequence}").repeat(64),
        }
    }

    #[test]
    fn the_newest_statement_from_the_recorded_set_starts_the_link() {
        let chain = [
            link(1, &["a"], &["a"]),
            link(2, &["a"], &["b"]),
            link(3, &["b"], &["c"]),
        ];
        assert_eq!(
            linking(&ids(&["a"]), &ids(&["c"]), &chain),
            Some(
                json!({"first_sequence": 2, "last_sequence": 3, "content_sha256": "3".repeat(64)})
            )
        );
        assert_eq!(
            linking(&ids(&["b"]), &ids(&["c"]), &chain).unwrap()["first_sequence"],
            3
        );
    }

    #[test]
    fn no_link_without_a_statement_from_the_recorded_set_or_to_the_current_one() {
        let chain = [link(1, &["a"], &["b"])];
        assert_eq!(linking(&ids(&["d"]), &ids(&["b"]), &chain), None);
        assert_eq!(linking(&ids(&["a"]), &ids(&["c"]), &chain), None);
        assert_eq!(linking(&ids(&["a"]), &ids(&["b"]), &[]), None);
    }

    #[test]
    fn stored_sets_round_trip_and_an_empty_one_is_none() {
        assert_eq!(parse_ids(""), None);
        assert_eq!(
            parse_ids(&ids(&["a", "b"]).join(",")),
            Some(ids(&["a", "b"]))
        );
        assert_eq!(sorted(&ids(&["b", "a", "b"])), ids(&["a", "b"]));
    }
}
