//! `world.ending`: the operator's planned end of this world and the `ending.noticed` operator
//! event (docs/ENDING_NOTICE.md).
//!
//! The host records a new, changed, or removed planned ending once, at startup, in the same
//! transaction as its event. The event has no actor and is visible to every principal with a
//! read grant under every visibility policy. A notice is information: nothing here delays,
//! schedules, or performs a stop, and nothing reads the planned end after startup.

use rusqlite::Connection;
use serde_json::{Value, json};

use super::{Store, StoreError, meta, put_meta};

/// The notice period: a new or changed planned ending at least this far after the moment it is
/// recorded needs no stated basis. Thirty days, in seconds.
pub const NOTICE_PERIOD_SECONDS: i64 = 30 * 86_400;

/// The operator's configured planned ending, already checked for shape: `planned_end` is UTC
/// like `2027-01-01T00:00:00Z`, and `short_notice_basis` is 1 to 500 characters when present.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlannedEnding {
    pub planned_end: String,
    pub short_notice_basis: Option<String>,
}

/// Why a planned ending was not recorded. Nothing is written in any of these cases.
#[derive(Debug, Eq, PartialEq)]
pub enum EndingError {
    /// The planned end is not after the current time.
    Past,
    /// A new or changed planned end is less than the notice period away and states no basis.
    ShortNotice,
    Storage,
}

impl From<StoreError> for EndingError {
    fn from(_: StoreError) -> Self {
        Self::Storage
    }
}

impl Store {
    /// Record the operator's current planned ending. `None` means none is configured. Nothing is
    /// written when it matches the last recorded one, or when none was ever recorded and none is
    /// now. A planned end that is not in the future, or a new or changed one less than
    /// [`NOTICE_PERIOD_SECONDS`] away without a basis, is refused and records nothing.
    pub fn sync_ending(
        &self,
        world_id: &str,
        current: Option<&PlannedEnding>,
    ) -> Result<bool, EndingError> {
        self.with_write(|conn| {
            conn.execute_batch("BEGIN IMMEDIATE")
                .map_err(|_| EndingError::Storage)?;
            match sync_tx(conn, world_id, current) {
                Ok(changed) => {
                    conn.execute_batch("COMMIT")
                        .map_err(|_| EndingError::Storage)?;
                    Ok(changed)
                }
                Err(error) => {
                    let _ = conn.execute_batch("ROLLBACK");
                    Err(error)
                }
            }
        })
    }

    /// The descriptor's `ending` object, or `None` when no planned ending was ever recorded.
    pub fn ending_descriptor(&self) -> Result<Option<Value>, StoreError> {
        self.with_write(|conn| {
            let Some(version) = meta(conn, "ending_version")? else {
                return Ok(None);
            };
            let text = |key: &str| -> Result<Value, StoreError> {
                Ok(meta(conn, key)?
                    .filter(|value| !value.is_empty())
                    .map_or(Value::Null, Value::from))
            };
            Ok(Some(json!({
                "planned_end": text("ending_planned_end")?,
                "noticed_at": text("ending_noticed_at")?,
                "short_notice_basis": text("ending_short_notice_basis")?,
                "version": version.parse::<i64>().map_err(|_| StoreError::Storage)?
            })))
        })
    }
}

fn sync_tx(
    conn: &Connection,
    world_id: &str,
    current: Option<&PlannedEnding>,
) -> Result<bool, EndingError> {
    let now: i64 = conn
        .query_row("SELECT unixepoch('now')", [], |row| row.get(0))
        .map_err(|_| EndingError::Storage)?;
    let planned_unix = match current {
        Some(ending) => {
            let unix = crate::signature::parse_not_after(&ending.planned_end)
                .ok_or(EndingError::Storage)?;
            if unix <= now {
                return Err(EndingError::Past);
            }
            Some(unix)
        }
        None => None,
    };
    let stored_version = meta(conn, "ending_version")?;
    let stored_end = meta(conn, "ending_planned_end")?.unwrap_or_default();
    let stored_basis = meta(conn, "ending_short_notice_basis")?.unwrap_or_default();
    let next_end = current.map_or("", |ending| ending.planned_end.as_str());
    let next_basis = current
        .and_then(|ending| ending.short_notice_basis.as_deref())
        .unwrap_or("");
    if stored_end == next_end && (current.is_none() || stored_basis == next_basis) {
        return Ok(false);
    }
    if let Some(unix) = planned_unix
        && next_basis.is_empty()
        && unix - now < NOTICE_PERIOD_SECONDS
    {
        return Err(EndingError::ShortNotice);
    }
    let version = stored_version
        .map(|value| value.parse::<i64>().map_err(|_| EndingError::Storage))
        .transpose()?
        .unwrap_or(0)
        + 1;
    let text = |value: &str| {
        if value.is_empty() {
            Value::Null
        } else {
            Value::from(value)
        }
    };
    let body = json!({"ending": {
        "planned_end": text(next_end),
        "previous_planned_end": text(&stored_end),
        "short_notice_basis": text(next_basis),
        "version": version
    }});
    let timestamp = super::operator::append_at(conn, world_id, "ending.noticed", &body, now)?;
    put_meta(conn, "ending_planned_end", next_end)?;
    put_meta(conn, "ending_short_notice_basis", next_basis)?;
    put_meta(conn, "ending_version", &version.to_string())?;
    put_meta(conn, "ending_noticed_at", &timestamp)?;
    Ok(true)
}
