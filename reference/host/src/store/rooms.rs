//! Storage for optional persistent rooms (`rooms.v1`, `#678`).
//!
//! Rooms carry an immutable `room_id`, explicit membership roles, pending
//! invitations, and monotonic revision counters. Historical `/events` records
//! keep their exact send-time addressed `to` audiences; joining or leaving a
//! room never alters prior events retroactively.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Store, StoreError};

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS rooms (
  room_id TEXT PRIMARY KEY,
  world TEXT NOT NULL,
  name TEXT NOT NULL,
  description TEXT,
  history_visibility TEXT NOT NULL,
  archived INTEGER NOT NULL DEFAULT 0,
  created_by TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  revision INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS room_members (
  room_id TEXT NOT NULL REFERENCES rooms(room_id) ON DELETE CASCADE,
  principal TEXT NOT NULL,
  role TEXT NOT NULL,
  PRIMARY KEY (room_id, principal)
);
CREATE TABLE IF NOT EXISTS room_invitations (
  room_id TEXT NOT NULL REFERENCES rooms(room_id) ON DELETE CASCADE,
  principal TEXT NOT NULL,
  invited_by TEXT NOT NULL,
  invited_at TEXT NOT NULL,
  PRIMARY KEY (room_id, principal)
);
CREATE TABLE IF NOT EXISTS room_operations (
  actor TEXT NOT NULL,
  op_id TEXT NOT NULL,
  body_sha256 TEXT NOT NULL,
  status_code INTEGER NOT NULL,
  response_json TEXT NOT NULL,
  PRIMARY KEY (actor, op_id)
);
";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomMember {
    pub principal: String,
    pub role: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomInvite {
    pub principal: String,
    pub invited_by: String,
    pub invited_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomDescriptor {
    pub room_id: String,
    pub world: String,
    pub name: String,
    pub description: Option<String>,
    pub history_visibility: String,
    pub archived: bool,
    pub members: Vec<RoomMember>,
    pub invited: Vec<RoomInvite>,
    pub created_by: String,
    pub created_at: String,
    pub updated_at: String,
    pub revision: i64,
}

#[derive(Clone, Debug)]
pub enum RoomOpError {
    NotFound,
    Forbidden(&'static str),
    Conflict(&'static str, &'static str),
    Storage,
}

impl From<StoreError> for RoomOpError {
    fn from(_: StoreError) -> Self {
        Self::Storage
    }
}

pub(crate) fn valid_room_id(value: &str) -> bool {
    value.strip_prefix("room:").is_some_and(|hex| {
        (16..=32).contains(&hex.len())
            && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

fn load_room_descriptor(
    conn: &Connection,
    room_id: &str,
    world: &str,
) -> Result<Option<RoomDescriptor>, StoreError> {
    let row = conn
        .query_row(
            "SELECT room_id, world, name, description, history_visibility, archived, created_by, created_at, updated_at, revision
             FROM rooms
             WHERE room_id = ?1 AND world = ?2",
            params![room_id, world],
            |row| {
                let archived_int: i64 = row.get(5)?;
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, String>(4)?,
                    archived_int != 0,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, i64>(9)?,
                ))
            },
        )
        .optional()
        .map_err(|_| StoreError::Storage)?;
    let Some((
        room_id,
        world,
        name,
        description,
        history_visibility,
        archived,
        created_by,
        created_at,
        updated_at,
        revision,
    )) = row
    else {
        return Ok(None);
    };

    let mut members_stmt = conn
        .prepare(
            "SELECT principal, role FROM room_members WHERE room_id = ?1 ORDER BY principal ASC",
        )
        .map_err(|_| StoreError::Storage)?;
    let members = members_stmt
        .query_map(params![&room_id], |r| {
            Ok(RoomMember {
                principal: r.get(0)?,
                role: r.get(1)?,
            })
        })
        .map_err(|_| StoreError::Storage)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| StoreError::Storage)?;

    let mut invited_stmt = conn
        .prepare(
            "SELECT principal, invited_by, invited_at FROM room_invitations WHERE room_id = ?1 ORDER BY principal ASC",
        )
        .map_err(|_| StoreError::Storage)?;
    let invited = invited_stmt
        .query_map(params![&room_id], |r| {
            Ok(RoomInvite {
                principal: r.get(0)?,
                invited_by: r.get(1)?,
                invited_at: r.get(2)?,
            })
        })
        .map_err(|_| StoreError::Storage)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| StoreError::Storage)?;

    Ok(Some(RoomDescriptor {
        room_id,
        world,
        name,
        description,
        history_visibility,
        archived,
        members,
        invited,
        created_by,
        created_at,
        updated_at,
        revision,
    }))
}

fn is_visible_to(conn: &Connection, room_id: &str, principal: &str) -> Result<bool, StoreError> {
    let member_hit: i64 = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM room_members WHERE room_id = ?1 AND principal = ?2)",
            params![room_id, principal],
            |row| row.get(0),
        )
        .map_err(|_| StoreError::Storage)?;
    if member_hit != 0 {
        return Ok(true);
    }
    let invite_hit: i64 = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM room_invitations WHERE room_id = ?1 AND principal = ?2)",
            params![room_id, principal],
            |row| row.get(0),
        )
        .map_err(|_| StoreError::Storage)?;
    Ok(invite_hit != 0)
}

fn member_role(
    conn: &Connection,
    room_id: &str,
    principal: &str,
) -> Result<Option<String>, StoreError> {
    conn.query_row(
        "SELECT role FROM room_members WHERE room_id = ?1 AND principal = ?2",
        params![room_id, principal],
        |row| row.get(0),
    )
    .optional()
    .map_err(|_| StoreError::Storage)
}

fn is_invited(conn: &Connection, room_id: &str, principal: &str) -> Result<bool, StoreError> {
    let hit: i64 = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM room_invitations WHERE room_id = ?1 AND principal = ?2)",
            params![room_id, principal],
            |row| row.get(0),
        )
        .map_err(|_| StoreError::Storage)?;
    Ok(hit != 0)
}

fn bump_room_revision(
    conn: &Connection,
    room_id: &str,
    world: &str,
    now_iso: &str,
) -> Result<(), RoomOpError> {
    conn.execute(
        "UPDATE rooms SET revision = revision + 1, updated_at = ?1 WHERE room_id = ?2 AND world = ?3",
        params![now_iso, room_id, world],
    )
    .map_err(|_| RoomOpError::Storage)?;
    Ok(())
}

impl Store {
    pub fn list_rooms_for(
        &self,
        world: &str,
        principal: &str,
    ) -> Result<Vec<RoomDescriptor>, StoreError> {
        self.with_read(|conn| {
            let mut stmt = conn
                .prepare(
                    "SELECT DISTINCT r.room_id
                     FROM rooms r
                     WHERE r.world = ?1
                       AND (
                         EXISTS(SELECT 1 FROM room_members m WHERE m.room_id = r.room_id AND m.principal = ?2)
                         OR EXISTS(SELECT 1 FROM room_invitations i WHERE i.room_id = r.room_id AND i.principal = ?2)
                       )
                     ORDER BY r.room_id ASC",
                )
                .map_err(|_| StoreError::Storage)?;
            let ids = stmt
                .query_map(params![world, principal], |row| row.get::<_, String>(0))
                .map_err(|_| StoreError::Storage)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| StoreError::Storage)?;
            let mut out = Vec::with_capacity(ids.len());
            for room_id in ids {
                if let Some(desc) = load_room_descriptor(conn, &room_id, world)? {
                    out.push(desc);
                }
            }
            Ok(out)
        })
    }

    pub fn get_room_for(
        &self,
        world: &str,
        room_id: &str,
        principal: &str,
    ) -> Result<Option<RoomDescriptor>, StoreError> {
        if !valid_room_id(room_id) {
            return Ok(None);
        }
        self.with_read(|conn| {
            let Some(desc) = load_room_descriptor(conn, room_id, world)? else {
                return Ok(None);
            };
            if !is_visible_to(conn, room_id, principal)? {
                return Ok(None);
            }
            Ok(Some(desc))
        })
    }

    pub fn apply_room_operation(
        &self,
        world: &str,
        actor: &str,
        op: &Value,
        body_sha256: &str,
        now_iso: &str,
    ) -> Result<(u16, Value), RoomOpError> {
        self.with_write(|conn| {
            conn.execute_batch("BEGIN IMMEDIATE")
                .map_err(|_| RoomOpError::Storage)?;
            let result = apply_room_op_tx(conn, world, actor, op, body_sha256, now_iso);
            match &result {
                Ok(_) => {
                    conn.execute_batch("COMMIT")
                        .map_err(|_| RoomOpError::Storage)?;
                    result
                }
                Err(_) => {
                    let _ = conn.execute_batch("ROLLBACK");
                    result
                }
            }
        })
    }
}

fn require_steward_and_active(
    conn: &Connection,
    world: &str,
    room_id: &str,
    actor: &str,
) -> Result<RoomDescriptor, RoomOpError> {
    let desc = require_visible_room(conn, world, room_id, actor)?;
    let role = member_role(conn, room_id, actor)?;
    if role.as_deref() != Some("steward") {
        return Err(RoomOpError::Forbidden(
            "Steward role is required for this room operation",
        ));
    }
    if desc.archived {
        return Err(RoomOpError::Conflict("room_archived", "Room is archived"));
    }
    Ok(desc)
}

fn require_visible_room(
    conn: &Connection,
    world: &str,
    room_id: &str,
    actor: &str,
) -> Result<RoomDescriptor, RoomOpError> {
    let Some(desc) = load_room_descriptor(conn, room_id, world)? else {
        return Err(RoomOpError::NotFound);
    };
    if !is_visible_to(conn, room_id, actor)? {
        return Err(RoomOpError::NotFound);
    }
    Ok(desc)
}

fn apply_room_op_tx(
    conn: &Connection,
    world: &str,
    actor: &str,
    op: &Value,
    body_sha256: &str,
    now_iso: &str,
) -> Result<(u16, Value), RoomOpError> {
    let op_id = op["id"].as_str().ok_or(RoomOpError::Storage)?;
    let op_type = op["type"].as_str().ok_or(RoomOpError::Storage)?;

    let prior: Option<(String, u16, String)> = conn
        .query_row(
            "SELECT body_sha256, status_code, response_json
             FROM room_operations
             WHERE actor = ?1 AND op_id = ?2",
            params![actor, op_id],
            |row| Ok((row.get(0)?, row.get::<_, i64>(1)? as u16, row.get(2)?)),
        )
        .optional()
        .map_err(|_| RoomOpError::Storage)?;
    if let Some((prior_sha, status_code, response_raw)) = prior {
        if prior_sha != body_sha256 {
            return Err(RoomOpError::Conflict(
                "id_conflict",
                "Operation id was already used with a different body",
            ));
        }
        let parsed: Value =
            serde_json::from_str(&response_raw).map_err(|_| RoomOpError::Storage)?;
        return Ok((status_code, parsed));
    }

    let (status_code, response) = match op_type {
        "room.create" => {
            let room_id: String = conn
                .query_row("SELECT 'room:' || lower(hex(randomblob(12)))", [], |row| {
                    row.get(0)
                })
                .map_err(|_| RoomOpError::Storage)?;
            let name = op["name"].as_str().ok_or(RoomOpError::Storage)?;
            let description = op.get("description").and_then(Value::as_str);
            let history_visibility = op
                .get("history_visibility")
                .and_then(Value::as_str)
                .unwrap_or("addressed_at_send_time");
            conn.execute(
                "INSERT INTO rooms (room_id, world, name, description, history_visibility, archived, created_by, created_at, updated_at, revision)
                 VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?7, ?7, 1)",
                params![room_id, world, name, description, history_visibility, actor, now_iso],
            )
            .map_err(|_| RoomOpError::Storage)?;
            conn.execute(
                "INSERT INTO room_members (room_id, principal, role) VALUES (?1, ?2, 'steward')",
                params![room_id, actor],
            )
            .map_err(|_| RoomOpError::Storage)?;
            let desc = load_room_descriptor(conn, &room_id, world)?.ok_or(RoomOpError::Storage)?;
            (201_u16, json!({ "operation_id": op_id, "room": desc }))
        }
        "room.rename" => {
            let room_id = op["room_id"].as_str().ok_or(RoomOpError::Storage)?;
            let current = require_steward_and_active(conn, world, room_id, actor)?;
            let name = op["name"].as_str().ok_or(RoomOpError::Storage)?;
            let description: Option<&str> = match op.get("description") {
                Some(Value::String(text)) => Some(text.as_str()),
                Some(Value::Null) => None,
                None => current.description.as_deref(),
                Some(_) => return Err(RoomOpError::Storage),
            };
            conn.execute(
                "UPDATE rooms SET name = ?1, description = ?2, updated_at = ?3, revision = revision + 1
                 WHERE room_id = ?4 AND world = ?5",
                params![name, description, now_iso, room_id, world],
            )
            .map_err(|_| RoomOpError::Storage)?;
            let desc = load_room_descriptor(conn, room_id, world)?.ok_or(RoomOpError::Storage)?;
            (200_u16, json!({ "operation_id": op_id, "room": desc }))
        }
        "room.archive" => {
            let room_id = op["room_id"].as_str().ok_or(RoomOpError::Storage)?;
            require_steward_and_active(conn, world, room_id, actor)?;
            conn.execute(
                "UPDATE rooms SET archived = 1, updated_at = ?1, revision = revision + 1
                 WHERE room_id = ?2 AND world = ?3",
                params![now_iso, room_id, world],
            )
            .map_err(|_| RoomOpError::Storage)?;
            let desc = load_room_descriptor(conn, room_id, world)?.ok_or(RoomOpError::Storage)?;
            (200_u16, json!({ "operation_id": op_id, "room": desc }))
        }
        "room.invite" => {
            let room_id = op["room_id"].as_str().ok_or(RoomOpError::Storage)?;
            require_steward_and_active(conn, world, room_id, actor)?;
            let target = op["target_principal"]
                .as_str()
                .ok_or(RoomOpError::Storage)?;
            if member_role(conn, room_id, target)?.is_some() {
                return Err(RoomOpError::Conflict(
                    "already_member",
                    "Target principal is already a room member",
                ));
            }
            conn.execute(
                "INSERT INTO room_invitations (room_id, principal, invited_by, invited_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(room_id, principal) DO UPDATE SET
                   invited_by = excluded.invited_by,
                   invited_at = excluded.invited_at",
                params![room_id, target, actor, now_iso],
            )
            .map_err(|_| RoomOpError::Storage)?;
            bump_room_revision(conn, room_id, world, now_iso)?;
            let desc = load_room_descriptor(conn, room_id, world)?.ok_or(RoomOpError::Storage)?;
            (200_u16, json!({ "operation_id": op_id, "room": desc }))
        }
        "room.decline" => {
            let room_id = op["room_id"].as_str().ok_or(RoomOpError::Storage)?;
            require_visible_room(conn, world, room_id, actor)?;
            if !is_invited(conn, room_id, actor)? {
                return Err(RoomOpError::Conflict(
                    "not_invited",
                    "Caller has no pending invitation for this room",
                ));
            }
            conn.execute(
                "DELETE FROM room_invitations WHERE room_id = ?1 AND principal = ?2",
                params![room_id, actor],
            )
            .map_err(|_| RoomOpError::Storage)?;
            bump_room_revision(conn, room_id, world, now_iso)?;
            (
                200_u16,
                json!({ "operation_id": op_id, "room_id": room_id, "declined": true }),
            )
        }
        "room.leave" => {
            let room_id = op["room_id"].as_str().ok_or(RoomOpError::Storage)?;
            require_visible_room(conn, world, room_id, actor)?;
            if member_role(conn, room_id, actor)?.is_none() {
                return Err(RoomOpError::Conflict(
                    "not_a_member",
                    "Caller is not an active member of this room",
                ));
            }
            conn.execute(
                "DELETE FROM room_members WHERE room_id = ?1 AND principal = ?2",
                params![room_id, actor],
            )
            .map_err(|_| RoomOpError::Storage)?;
            bump_room_revision(conn, room_id, world, now_iso)?;
            (
                200_u16,
                json!({ "operation_id": op_id, "room_id": room_id, "left": true }),
            )
        }
        "room.member_state" => {
            let room_id = op["room_id"].as_str().ok_or(RoomOpError::Storage)?;
            let state = op["state"].as_str().ok_or(RoomOpError::Storage)?;
            match state {
                "joined" => {
                    let desc = require_visible_room(conn, world, room_id, actor)?;
                    if desc.archived {
                        return Err(RoomOpError::Conflict("room_archived", "Room is archived"));
                    }
                    if !is_invited(conn, room_id, actor)? {
                        return Err(RoomOpError::Conflict(
                            "not_invited",
                            "Caller has no pending invitation for this room",
                        ));
                    }
                    conn.execute(
                        "DELETE FROM room_invitations WHERE room_id = ?1 AND principal = ?2",
                        params![room_id, actor],
                    )
                    .map_err(|_| RoomOpError::Storage)?;
                    conn.execute(
                        "INSERT INTO room_members (room_id, principal, role) VALUES (?1, ?2, 'member')",
                        params![room_id, actor],
                    )
                    .map_err(|_| RoomOpError::Storage)?;
                    bump_room_revision(conn, room_id, world, now_iso)?;
                    let updated =
                        load_room_descriptor(conn, room_id, world)?.ok_or(RoomOpError::Storage)?;
                    (200_u16, json!({ "operation_id": op_id, "room": updated }))
                }
                "removed" => {
                    require_steward_and_active(conn, world, room_id, actor)?;
                    let target = op["target_principal"]
                        .as_str()
                        .ok_or(RoomOpError::Storage)?;
                    if member_role(conn, room_id, target)?.is_none() {
                        return Err(RoomOpError::Conflict(
                            "not_a_member",
                            "Target principal is not a member of this room",
                        ));
                    }
                    conn.execute(
                        "DELETE FROM room_members WHERE room_id = ?1 AND principal = ?2",
                        params![room_id, target],
                    )
                    .map_err(|_| RoomOpError::Storage)?;
                    bump_room_revision(conn, room_id, world, now_iso)?;
                    let updated =
                        load_room_descriptor(conn, room_id, world)?.ok_or(RoomOpError::Storage)?;
                    (200_u16, json!({ "operation_id": op_id, "room": updated }))
                }
                "role_updated" => {
                    require_steward_and_active(conn, world, room_id, actor)?;
                    let target = op["target_principal"]
                        .as_str()
                        .ok_or(RoomOpError::Storage)?;
                    let role = op["role"].as_str().ok_or(RoomOpError::Storage)?;
                    if member_role(conn, room_id, target)?.is_none() {
                        return Err(RoomOpError::Conflict(
                            "not_a_member",
                            "Target principal is not a member of this room",
                        ));
                    }
                    conn.execute(
                        "UPDATE room_members SET role = ?1 WHERE room_id = ?2 AND principal = ?3",
                        params![role, room_id, target],
                    )
                    .map_err(|_| RoomOpError::Storage)?;
                    bump_room_revision(conn, room_id, world, now_iso)?;
                    let updated =
                        load_room_descriptor(conn, room_id, world)?.ok_or(RoomOpError::Storage)?;
                    (200_u16, json!({ "operation_id": op_id, "room": updated }))
                }
                _ => return Err(RoomOpError::Storage),
            }
        }
        _ => return Err(RoomOpError::Storage),
    };

    let response_json = serde_json::to_string(&response).map_err(|_| RoomOpError::Storage)?;
    conn.execute(
        "INSERT INTO room_operations (actor, op_id, body_sha256, status_code, response_json)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            actor,
            op_id,
            body_sha256,
            i64::from(status_code),
            response_json
        ],
    )
    .map_err(|_| RoomOpError::Storage)?;

    Ok((status_code, response))
}
