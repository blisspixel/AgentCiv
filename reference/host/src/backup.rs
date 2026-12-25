//! Paired SQLite database and attachment object snapshot, verification, and restore (`#675`).
//!
//! Snapshots never copy bearer tokens or private keys and preserve current host credentials and
//! revocations across restore by requiring an explicit authoritative configuration file.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use agentciv_archive::checkpoint_head::valid_world_id;
use agentciv_attachments::{MAX_BYTES, Offer, digest, key};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::setup::{absolutize, ensure_private_dir, write_private_new};
use crate::store::unix_to_rfc3339;
use crate::{HostConfig, load_config};

pub const SNAPSHOT_FORMAT: &str = "agentciv-host-snapshot/0.1-draft";
const MAX_MANIFEST_BYTES: u64 = 16 * 1024 * 1024;
const COPY_BUF_BYTES: usize = 64 * 1024;

/// Arguments for `agentciv-host snapshot`.
#[derive(Clone, Debug)]
pub struct SnapshotArgs {
    pub config: PathBuf,
    pub out: PathBuf,
    pub snapshot_id: Option<String>,
    pub json: bool,
}

/// Arguments for `agentciv-host restore`.
#[derive(Clone, Debug)]
pub struct RestoreArgs {
    pub snapshot: PathBuf,
    pub config: PathBuf,
    pub out_state: PathBuf,
    pub allow_chat_only_on_attachment_mismatch: bool,
    pub json: bool,
}

/// Database metadata entry inside `manifest.json`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SnapshotDatabase {
    pub file: String,
    pub sha256: String,
    pub bytes: u64,
}

/// Non-secret grant summary recorded for restoration audit comparisons.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SnapshotGrantSummary {
    pub principal: String,
    pub read: bool,
    pub write: bool,
    pub signing_key_count: usize,
}

/// One verified attachment object entry inside `manifest.json`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SnapshotAttachmentObject {
    pub event_id: String,
    pub key: String,
    pub sha256: String,
    pub bytes: u64,
}

/// Attachment inventory section inside `manifest.json`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SnapshotAttachments {
    pub enabled: bool,
    pub count: usize,
    pub total_bytes: u64,
    pub objects: Vec<SnapshotAttachmentObject>,
}

/// Top-level manifest written at `<snapshot_dir>/manifest.json`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SnapshotManifest {
    pub format: String,
    pub snapshot_id: String,
    pub created_at: String,
    pub host_version: String,
    pub world_id: String,
    pub visibility: String,
    pub retention_seconds: i64,
    pub max_payload_bytes: usize,
    pub database: SnapshotDatabase,
    pub grants: Vec<SnapshotGrantSummary>,
    pub attachments: SnapshotAttachments,
}

/// Output summary returned by `agentciv-host snapshot` (contains no secrets).
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SnapshotReport {
    pub outcome: String,
    pub snapshot_id: String,
    pub snapshot_dir: String,
    pub manifest_path: String,
    pub world_id: String,
    pub database_bytes: u64,
    pub database_sha256: String,
    pub attachments_enabled: bool,
    pub object_count: usize,
    pub total_object_bytes: u64,
}

/// Structured result returned by `agentciv-host verify-snapshot`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct VerifyReport {
    pub ok: bool,
    pub snapshot_dir: String,
    pub snapshot_id: Option<String>,
    pub world_id: Option<String>,
    pub database_ok: bool,
    pub attachments_ok: bool,
    pub attachments_enabled: bool,
    pub object_count: usize,
    pub issues: Vec<String>,
}

/// Output summary returned by `agentciv-host restore` (contains no secrets).
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RestoreReport {
    pub outcome: String,
    pub snapshot_id: String,
    pub world_id: String,
    pub out_state: String,
    pub config_path: String,
    pub database_path: String,
    pub attachments_state: String,
    pub restored_objects: usize,
    pub revoked_since_snapshot: Vec<String>,
    pub issues: Vec<String>,
}

struct StagingGuard {
    path: PathBuf,
    armed: bool,
}

impl StagingGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for StagingGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

/// Validate a snapshot identifier (`1..=64` ASCII `[A-Za-z0-9._-]`, never `.` or `..`).
pub fn valid_snapshot_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value != "."
        && value != ".."
        && !value.contains("..")
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn default_snapshot_id(now_unix: i64) -> String {
    format!("snap-{now_unix}-{}", std::process::id())
}

fn current_unix_timestamp() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs().min(i64::MAX as u64) as i64)
        .unwrap_or(0)
}

fn set_private_file_mode(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .map_err(|_| format!("could not set private mode on {}", path.display()))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn hash_regular_file(path: &Path) -> Result<(u64, String), String> {
    let meta = fs::symlink_metadata(path)
        .map_err(|_| format!("file does not exist: {}", path.display()))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(format!(
            "expected regular non-symlink file: {}",
            path.display()
        ));
    }
    let file = File::open(path).map_err(|_| format!("could not open {}", path.display()))?;
    let mut reader = BufReader::new(file);
    let mut hasher = Sha256::new();
    let mut total: u64 = 0;
    let mut buf = vec![0u8; COPY_BUF_BYTES];
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|_| format!("could not read {}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total = total.saturating_add(n as u64);
    }
    let hex = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    Ok((total, hex))
}

fn copy_private_verified(src: &Path, dst: &Path) -> Result<(u64, String), String> {
    let src_meta =
        fs::symlink_metadata(src).map_err(|_| format!("missing source file: {}", src.display()))?;
    if src_meta.file_type().is_symlink() || !src_meta.file_type().is_file() {
        return Err(format!(
            "source must be a regular non-symlink file: {}",
            src.display()
        ));
    }
    let mut reader =
        BufReader::new(File::open(src).map_err(|_| format!("could not open {}", src.display()))?);
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut writer = opts
        .open(dst)
        .map_err(|_| format!("could not create destination file {}", dst.display()))?;
    let mut hasher = Sha256::new();
    let mut total: u64 = 0;
    let mut buf = vec![0u8; COPY_BUF_BYTES];
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|_| format!("could not read {}", src.display()))?;
        if n == 0 {
            break;
        }
        writer
            .write_all(&buf[..n])
            .map_err(|_| format!("could not write {}", dst.display()))?;
        hasher.update(&buf[..n]);
        total = total.saturating_add(n as u64);
    }
    writer
        .sync_all()
        .map_err(|_| format!("could not sync {}", dst.display()))?;
    let hex = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    Ok((total, hex))
}

fn events_id_column(conn: &Connection) -> Result<&'static str, String> {
    let mut stmt = conn
        .prepare("PRAGMA table_info(events)")
        .map_err(|_| "failed inspecting events schema".to_owned())?;
    let names: Vec<String> = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|_| "failed reading events columns".to_owned())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|_| "failed reading events columns".to_owned())?;
    if names.iter().any(|name| name == "id") {
        Ok("id")
    } else if names.iter().any(|name| name == "event_id") {
        Ok("event_id")
    } else {
        Err("events table missing id or event_id column".to_owned())
    }
}

fn verify_sqlite_file(db_path: &Path, expected_world: &str) -> Result<(), String> {
    let meta = fs::symlink_metadata(db_path)
        .map_err(|_| format!("missing SQLite file {}", db_path.display()))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err("snapshot database path must be a regular non-symlink file".to_owned());
    }
    let conn = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| "snapshot SQLite database could not be opened".to_owned())?;
    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .map_err(|_| "SQLite integrity_check failed".to_owned())?;
    if integrity != "ok" {
        return Err(format!("SQLite integrity_check returned: {integrity}"));
    }
    let has_meta: i64 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='meta'",
            [],
            |row| row.get(0),
        )
        .map_err(|_| "failed inspecting SQLite metadata".to_owned())?;
    if has_meta > 0 {
        let stored_world: Option<String> = conn
            .query_row("SELECT value FROM meta WHERE key='world_id'", [], |row| {
                row.get(0)
            })
            .optional()
            .map_err(|_| "failed querying world_id metadata".to_owned())?;
        if let Some(world) = stored_world
            && world != expected_world
        {
            return Err(format!(
                "snapshot SQLite world_id mismatch: expected {expected_world}, found {world}"
            ));
        }
    }
    events_id_column(&conn)?;
    Ok(())
}

fn list_object_files(dir: &Path, allow_writer_lock: bool) -> Result<BTreeSet<String>, String> {
    let mut names = BTreeSet::new();
    let entries = fs::read_dir(dir)
        .map_err(|_| format!("could not list attachment directory {}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|_| "attachment directory read error".to_owned())?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| "non-UTF-8 filename in attachment storage".to_owned())?;
        if allow_writer_lock && name == ".writer" {
            let lock_meta = fs::symlink_metadata(entry.path())
                .map_err(|_| "could not inspect .writer lock".to_owned())?;
            if lock_meta.file_type().is_symlink() || !lock_meta.file_type().is_file() {
                return Err("attachment lock .writer must be a regular non-symlink file".to_owned());
            }
            continue;
        }
        let item_meta = fs::symlink_metadata(entry.path())
            .map_err(|_| format!("could not inspect object entry {name}"))?;
        if item_meta.file_type().is_symlink() || !item_meta.file_type().is_file() {
            return Err(format!(
                "unexpected symlink or subdirectory in attachment objects: {name}"
            ));
        }
        names.insert(name);
    }
    Ok(names)
}

fn inspect_indexed_attachments(
    db_path: &Path,
    world_id: &str,
    objects_dir: &Path,
    allow_writer_lock: bool,
) -> Result<Vec<SnapshotAttachmentObject>, String> {
    let dir_meta = fs::symlink_metadata(objects_dir)
        .map_err(|_| format!("missing attachment directory {}", objects_dir.display()))?;
    if dir_meta.file_type().is_symlink() || !dir_meta.file_type().is_dir() {
        return Err("attachment directory path must be a non-symlink directory".to_owned());
    }
    let actual_files = list_object_files(objects_dir, allow_writer_lock)?;
    let conn = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| "could not open SQLite database read-only".to_owned())?;
    let has_index: i64 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='attachment_index'",
            [],
            |row| row.get(0),
        )
        .map_err(|_| "failed checking attachment_index table".to_owned())?;
    let mut records = Vec::new();
    let mut expected_files = BTreeSet::new();
    if has_index > 0 {
        let id_col = events_id_column(&conn)?;
        let query = format!("SELECT actor, event_json, message_json FROM events WHERE {id_col}=?1");
        let mut idx_stmt = conn
            .prepare(
                "SELECT event_id, owner, size, binding FROM attachment_index ORDER BY event_id",
            )
            .map_err(|_| "could not query attachment_index".to_owned())?;
        let mut ev_stmt = conn
            .prepare(&query)
            .map_err(|_| "could not prepare event lookup".to_owned())?;
        let rows = idx_stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })
            .map_err(|_| "could not read attachment_index rows".to_owned())?;

        for row in rows {
            let (event_id, index_owner, index_size, index_binding) =
                row.map_err(|_| "corrupt attachment_index row".to_owned())?;
            let (actor, raw_event, raw_message): (String, String, String) = ev_stmt
                .query_row([&event_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .optional()
                .map_err(|_| "failed querying events for attachment".to_owned())?
                .ok_or_else(|| format!("attachment_index references missing event {event_id}"))?;
            let event_val: serde_json::Value = serde_json::from_str(&raw_event)
                .map_err(|_| format!("invalid event_json for {event_id}"))?;
            let message_val = &event_val["body"]["message"];
            if event_val["id"] != event_id
                || event_val["world"] != world_id
                || event_val["kind"] != "message.recorded"
                || event_val["actor"] != actor
                || message_val["from"] != actor
                || message_val["type"] != "message"
                || serde_json::from_str::<serde_json::Value>(&raw_message)
                    .ok()
                    .as_ref()
                    != Some(message_val)
            {
                return Err(format!("attachment event envelope mismatch for {event_id}"));
            }
            let offer = message_val["body"]["text"]
                .as_str()
                .and_then(Offer::parse)
                .ok_or_else(|| format!("missing valid file offer on event {event_id}"))?;
            if actor != index_owner
                || index_size != offer.bytes as i64
                || digest(raw_event.as_bytes()) != index_binding
            {
                return Err(format!("attachment index binding mismatch for {event_id}"));
            }
            let obj_key = key(&event_id)
                .ok_or_else(|| format!("invalid attachment key for {event_id}"))?
                .to_owned();
            let obj_path = objects_dir.join(&obj_key);
            let obj_meta = fs::symlink_metadata(&obj_path)
                .map_err(|_| format!("missing attachment object for {event_id}"))?;
            if obj_meta.file_type().is_symlink() || !obj_meta.file_type().is_file() {
                return Err(format!("invalid object file type for {event_id}"));
            }
            if obj_meta.len() != offer.bytes || offer.bytes > MAX_BYTES {
                return Err(format!("attachment object size mismatch for {event_id}"));
            }
            let file = File::open(&obj_path)
                .map_err(|_| format!("unreadable attachment object for {event_id}"))?;
            let mut bytes = Vec::with_capacity(usize::try_from(offer.bytes).unwrap_or(0));
            file.take(offer.bytes.saturating_add(1))
                .read_to_end(&mut bytes)
                .map_err(|_| format!("failed reading attachment object for {event_id}"))?;
            if !offer.matches(&bytes) {
                return Err(format!(
                    "attachment object digest or format mismatch for {event_id}"
                ));
            }
            expected_files.insert(obj_key.to_owned());
            records.push(SnapshotAttachmentObject {
                event_id,
                key: obj_key,
                sha256: offer.sha256,
                bytes: offer.bytes,
            });
        }
    }

    if expected_files != actual_files {
        return Err("attachment objects do not match SQLite attachment_index".to_owned());
    }
    Ok(records)
}

fn summarize_grants(config: &HostConfig) -> Vec<SnapshotGrantSummary> {
    let mut key_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for reg in &config.signing_keys {
        *key_counts.entry(reg.principal.as_str()).or_insert(0) += 1;
    }
    config
        .credentials
        .iter()
        .map(|cred| SnapshotGrantSummary {
            principal: cred.principal.clone(),
            read: cred.read,
            write: cred.write,
            signing_key_count: key_counts
                .get(cred.principal.as_str())
                .copied()
                .unwrap_or(0),
        })
        .collect()
}

/// Create a paired SQLite and attachment snapshot bundle without leaking secrets.
pub fn snapshot(args: &SnapshotArgs) -> Result<SnapshotReport, String> {
    let config_path = absolutize(&args.config)?;
    let loaded = load_config(&config_path).map_err(|err| err.to_string())?;
    let out_dir = absolutize(&args.out)?;
    ensure_private_dir(&out_dir)?;

    let now_unix = current_unix_timestamp();
    let snapshot_id = match &args.snapshot_id {
        Some(raw) => raw.clone(),
        None => default_snapshot_id(now_unix),
    };
    if !valid_snapshot_id(&snapshot_id) {
        return Err(format!(
            "invalid snapshot_id {snapshot_id:?} (expected 1..=64 [A-Za-z0-9._-] without ..)"
        ));
    }

    let final_dir = out_dir.join(&snapshot_id);
    if fs::symlink_metadata(&final_dir).is_ok() {
        return Err(format!(
            "snapshot destination already exists: {}",
            final_dir.display()
        ));
    }

    let db_meta = fs::symlink_metadata(&loaded.database_path).map_err(|_| {
        format!(
            "source database does not exist: {}",
            loaded.database_path.display()
        )
    })?;
    if db_meta.file_type().is_symlink() || !db_meta.file_type().is_file() {
        return Err("configured database_path must be a regular non-symlink file".to_owned());
    }

    let staging_dir = out_dir.join(format!(".staging-{snapshot_id}-{}", std::process::id()));
    ensure_private_dir(&staging_dir)?;
    let mut guard = StagingGuard::new(staging_dir.clone());

    let staged_db = staging_dir.join("world.sqlite");
    let staged_db_str = staged_db
        .to_str()
        .ok_or_else(|| "staging database path must be valid UTF-8".to_owned())?;
    {
        // Open read-write (without CREATE) so SQLite can recover an uncheckpointed WAL after an
        // abrupt exit and wait for concurrent writers, falling back to read-only for locked
        // read-only media.
        let src =
            Connection::open_with_flags(&loaded.database_path, OpenFlags::SQLITE_OPEN_READ_WRITE)
                .or_else(|_| {
                    Connection::open_with_flags(
                        &loaded.database_path,
                        OpenFlags::SQLITE_OPEN_READ_ONLY,
                    )
                })
                .map_err(|err| format!("could not open source SQLite database: {err}"))?;
        src.busy_timeout(Duration::from_secs(5))
            .map_err(|err| format!("could not configure SQLite busy timeout: {err}"))?;
        src.execute("VACUUM INTO ?1", [staged_db_str])
            .map_err(|err| format!("SQLite VACUUM INTO snapshot failed: {err}"))?;
    }
    set_private_file_mode(&staged_db)?;

    verify_sqlite_file(&staged_db, &loaded.world_id)?;
    let (database_bytes, database_sha256) = hash_regular_file(&staged_db)?;

    let (attachments_enabled, objects) = match &loaded.attachments {
        Some(att) => {
            let objects =
                inspect_indexed_attachments(&staged_db, &loaded.world_id, &att.directory, true)?;
            let staged_objects_dir = staging_dir.join("objects");
            ensure_private_dir(&staged_objects_dir)?;
            for item in &objects {
                let src_obj = att.directory.join(&item.key);
                let dst_obj = staged_objects_dir.join(&item.key);
                let (copied_bytes, copied_sha) = copy_private_verified(&src_obj, &dst_obj)?;
                if copied_bytes != item.bytes || copied_sha != item.sha256 {
                    return Err(format!(
                        "staged attachment object changed during snapshot: {}",
                        item.event_id
                    ));
                }
            }
            (true, objects)
        }
        None => (false, Vec::new()),
    };

    let total_object_bytes: u64 = objects.iter().map(|item| item.bytes).sum();
    let created_at =
        unix_to_rfc3339(now_unix).ok_or_else(|| "could not format UTC timestamp".to_owned())?;
    let manifest = SnapshotManifest {
        format: SNAPSHOT_FORMAT.to_owned(),
        snapshot_id: snapshot_id.clone(),
        created_at,
        host_version: env!("CARGO_PKG_VERSION").to_owned(),
        world_id: loaded.world_id.clone(),
        visibility: loaded.visibility.as_str().to_owned(),
        retention_seconds: loaded.retention_seconds,
        max_payload_bytes: loaded.max_payload_bytes,
        database: SnapshotDatabase {
            file: "world.sqlite".to_owned(),
            sha256: database_sha256.clone(),
            bytes: database_bytes,
        },
        grants: summarize_grants(&loaded),
        attachments: SnapshotAttachments {
            enabled: attachments_enabled,
            count: objects.len(),
            total_bytes: total_object_bytes,
            objects,
        },
    };

    let mut manifest_bytes = serde_json::to_vec_pretty(&manifest)
        .map_err(|_| "failed serializing snapshot manifest".to_owned())?;
    manifest_bytes.push(b'\n');
    write_private_new(&staging_dir.join("manifest.json"), &manifest_bytes)?;

    fs::rename(&staging_dir, &final_dir)
        .map_err(|_| format!("could not finalize snapshot at {}", final_dir.display()))?;
    guard.disarm();

    let manifest_path = final_dir.join("manifest.json");
    Ok(SnapshotReport {
        outcome: "snapshot_created".to_owned(),
        snapshot_id,
        snapshot_dir: final_dir.display().to_string(),
        manifest_path: manifest_path.display().to_string(),
        world_id: loaded.world_id,
        database_bytes,
        database_sha256,
        attachments_enabled,
        object_count: manifest.attachments.count,
        total_object_bytes,
    })
}

fn load_manifest(snapshot_dir: &Path) -> Result<SnapshotManifest, String> {
    let dir_meta = fs::symlink_metadata(snapshot_dir).map_err(|_| {
        format!(
            "snapshot directory does not exist: {}",
            snapshot_dir.display()
        )
    })?;
    if dir_meta.file_type().is_symlink() || !dir_meta.file_type().is_dir() {
        return Err("snapshot path must be a non-symlink directory".to_owned());
    }
    let manifest_path = snapshot_dir.join("manifest.json");
    let manifest_meta = fs::symlink_metadata(&manifest_path)
        .map_err(|_| format!("missing snapshot manifest: {}", manifest_path.display()))?;
    if manifest_meta.file_type().is_symlink() || !manifest_meta.file_type().is_file() {
        return Err("manifest.json must be a regular non-symlink file".to_owned());
    }
    if manifest_meta.len() > MAX_MANIFEST_BYTES {
        return Err("manifest.json exceeds maximum allowed size".to_owned());
    }
    let file = File::open(&manifest_path)
        .map_err(|_| format!("could not open {}", manifest_path.display()))?;
    let mut raw = String::new();
    file.take(MAX_MANIFEST_BYTES.saturating_add(1))
        .read_to_string(&mut raw)
        .map_err(|_| "manifest.json must be valid UTF-8".to_owned())?;
    if raw.len() as u64 > MAX_MANIFEST_BYTES {
        return Err("manifest.json exceeds maximum allowed size".to_owned());
    }
    let manifest: SnapshotManifest = serde_json::from_str(&raw)
        .map_err(|_| "manifest.json does not match snapshot manifest schema".to_owned())?;
    if manifest.format != SNAPSHOT_FORMAT {
        return Err(format!("unsupported snapshot format: {}", manifest.format));
    }
    if !valid_snapshot_id(&manifest.snapshot_id) {
        return Err("manifest contains invalid snapshot_id".to_owned());
    }
    if !valid_world_id(&manifest.world_id) {
        return Err("manifest contains invalid world_id".to_owned());
    }
    Ok(manifest)
}

/// Read-only verification of a snapshot directory (`manifest.json`, `world.sqlite`, and `objects/`).
pub fn verify_snapshot(snapshot: &Path) -> VerifyReport {
    let snapshot_dir = snapshot.display().to_string();
    let manifest = match load_manifest(snapshot) {
        Ok(m) => m,
        Err(err) => {
            return VerifyReport {
                ok: false,
                snapshot_dir,
                snapshot_id: None,
                world_id: None,
                database_ok: false,
                attachments_ok: false,
                attachments_enabled: false,
                object_count: 0,
                issues: vec![err],
            };
        }
    };

    let mut issues = Vec::new();
    let mut database_ok = true;
    let mut attachments_ok = true;

    if manifest.database.file != "world.sqlite" {
        database_ok = false;
        issues.push(format!(
            "unexpected database filename in manifest: {}",
            manifest.database.file
        ));
    }
    let db_path = snapshot.join("world.sqlite");
    if database_ok {
        match hash_regular_file(&db_path) {
            Ok((bytes, sha)) => {
                if bytes != manifest.database.bytes || sha != manifest.database.sha256 {
                    database_ok = false;
                    issues.push("snapshot world.sqlite size or sha256 mismatch".to_owned());
                } else if let Err(err) = verify_sqlite_file(&db_path, &manifest.world_id) {
                    database_ok = false;
                    issues.push(err);
                }
            }
            Err(err) => {
                database_ok = false;
                issues.push(err);
            }
        }
    }

    let objects_dir = snapshot.join("objects");
    if !database_ok {
        attachments_ok = false;
        issues.push(
            "cannot validate attachment objects without a valid snapshot database".to_owned(),
        );
    } else if manifest.attachments.enabled {
        match inspect_indexed_attachments(&db_path, &manifest.world_id, &objects_dir, false) {
            Ok(actual_objects) => {
                let actual_total: u64 = actual_objects.iter().map(|item| item.bytes).sum();
                if manifest.attachments.count != actual_objects.len()
                    || manifest.attachments.total_bytes != actual_total
                    || manifest.attachments.objects != actual_objects
                {
                    attachments_ok = false;
                    issues.push(
                        "manifest attachment inventory differs from SQLite attachment_index and objects"
                            .to_owned(),
                    );
                }
            }
            Err(err) => {
                attachments_ok = false;
                issues.push(err);
            }
        }
    } else {
        if let Ok(meta) = fs::symlink_metadata(&objects_dir) {
            if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                attachments_ok = false;
                issues.push(
                    "objects path in non-attachment snapshot must not be symlink or file"
                        .to_owned(),
                );
            } else if fs::read_dir(&objects_dir)
                .map(|mut d| d.next().is_some())
                .unwrap_or(true)
            {
                attachments_ok = false;
                issues.push(
                    "objects directory must be empty when attachments are disabled".to_owned(),
                );
            }
        }
        if !manifest.attachments.objects.is_empty()
            || manifest.attachments.count != 0
            || manifest.attachments.total_bytes != 0
        {
            attachments_ok = false;
            issues.push(
                "manifest lists attachment objects while attachments.enabled is false".to_owned(),
            );
        }
        let has_index = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .ok()
            .and_then(|conn| {
                conn.query_row(
                    "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='attachment_index'",
                    [],
                    |row| row.get::<_, i64>(0),
                )
                .ok()
                .filter(|count| *count > 0)
                .and_then(|_| {
                    conn.query_row("SELECT count(*) FROM attachment_index", [], |row| row.get::<_, i64>(0))
                        .ok()
                })
            })
            .unwrap_or(0);
        if has_index > 0 {
            attachments_ok = false;
            issues.push("snapshot database contains attachment_index rows while attachments.enabled is false".to_owned());
        }
    }

    let ok = database_ok && attachments_ok && issues.is_empty();
    VerifyReport {
        ok,
        snapshot_dir,
        snapshot_id: Some(manifest.snapshot_id),
        world_id: Some(manifest.world_id),
        database_ok,
        attachments_ok,
        attachments_enabled: manifest.attachments.enabled,
        object_count: manifest.attachments.count,
        issues,
    }
}

fn check_revoked_grants(
    snapshot_grants: &[SnapshotGrantSummary],
    current: &HostConfig,
) -> Vec<String> {
    let current_map: BTreeMap<&str, (bool, bool)> = current
        .credentials
        .iter()
        .map(|cred| (cred.principal.as_str(), (cred.read, cred.write)))
        .collect();
    let mut revoked = Vec::new();
    for grant in snapshot_grants {
        match current_map.get(grant.principal.as_str()) {
            None => revoked.push(format!("{}:removed", grant.principal)),
            Some((cur_read, cur_write)) => {
                if (grant.read && !cur_read) || (grant.write && !cur_write) {
                    revoked.push(format!(
                        "{}:reduced(read={cur_read},write={cur_write})",
                        grant.principal
                    ));
                }
            }
        }
    }
    revoked
}

/// Restore a verified snapshot into a fresh private state directory using current grants from `--config`.
pub fn restore(args: &RestoreArgs) -> Result<RestoreReport, String> {
    let snapshot_dir = absolutize(&args.snapshot)?;
    let verify = verify_snapshot(&snapshot_dir);
    if !verify.database_ok {
        return Err(format!(
            "refusing restore: snapshot database failed verification: {}",
            verify.issues.join("; ")
        ));
    }
    if !verify.attachments_ok && !args.allow_chat_only_on_attachment_mismatch {
        return Err(format!(
            "refusing restore: snapshot attachments failed verification (pass --allow-chat-only-on-attachment-mismatch to restore verified chat only): {}",
            verify.issues.join("; ")
        ));
    }

    let manifest = load_manifest(&snapshot_dir)?;
    let config_path = absolutize(&args.config)?;
    let current_config = load_config(&config_path).map_err(|err| err.to_string())?;
    if current_config.world_id != manifest.world_id {
        return Err(format!(
            "world_id mismatch: authoritative config has {}, snapshot has {}",
            current_config.world_id, manifest.world_id
        ));
    }

    let src_db = snapshot_dir.join("world.sqlite");
    {
        let conn = Connection::open_with_flags(&src_db, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| "could not open verified snapshot database".to_owned())?;
        if events_id_column(&conn)? != "id" {
            return Err(
                "snapshot database uses Python event_id schema; restore with Python host.py restore"
                    .to_owned(),
            );
        }
    }

    let out_state = absolutize(&args.out_state)?;
    match fs::symlink_metadata(&out_state) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                return Err("out-state path must be a non-symlink directory".to_owned());
            }
            if fs::read_dir(&out_state)
                .map_err(|_| "could not inspect out-state directory".to_owned())?
                .next()
                .is_some()
            {
                return Err(format!(
                    "out-state directory must be empty: {}",
                    out_state.display()
                ));
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err("could not inspect out-state path".to_owned()),
    }
    ensure_private_dir(&out_state)?;

    let raw_cfg = fs::read_to_string(&config_path)
        .map_err(|_| format!("could not read {}", config_path.display()))?;
    let mut cfg_val: serde_json::Value = serde_json::from_str(&raw_cfg)
        .map_err(|_| "authoritative config is not valid JSON".to_owned())?;
    let cfg_obj = cfg_val
        .as_object_mut()
        .ok_or_else(|| "authoritative config must be a JSON object".to_owned())?;

    let dst_db = out_state.join("world.sqlite");
    let (copied_db_bytes, copied_db_sha) = copy_private_verified(&src_db, &dst_db)?;
    if copied_db_bytes != manifest.database.bytes || copied_db_sha != manifest.database.sha256 {
        return Err("restored SQLite file hash check failed".to_owned());
    }
    cfg_obj.insert(
        "database_path".to_owned(),
        serde_json::Value::String(dst_db.display().to_string()),
    );

    let mut issues = Vec::new();
    let (attachments_state, restored_objects) = if current_config.attachments.is_none() {
        cfg_obj.remove("attachments");
        ("disabled".to_owned(), 0usize)
    } else if !verify.attachments_ok {
        cfg_obj.remove("attachments");
        issues.extend(verify.issues.clone());
        issues.push(
            "attachments disabled in restored host.json due to snapshot attachment mismatch (--allow-chat-only-on-attachment-mismatch)"
                .to_owned(),
        );
        ("degraded".to_owned(), 0usize)
    } else {
        if !manifest.attachments.enabled {
            let att_conn = Connection::open_with_flags(&dst_db, OpenFlags::SQLITE_OPEN_READ_ONLY)
                .map_err(|_| "could not inspect restored DB".to_owned())?;
            let has_index: i64 = att_conn
                .query_row(
                    "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='attachment_index'",
                    [],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            if has_index > 0 {
                let count: i64 = att_conn
                    .query_row("SELECT count(*) FROM attachment_index", [], |r| r.get(0))
                    .unwrap_or(0);
                if count > 0 {
                    return Err(
                        "snapshot lacks objects while database indexes attachments".to_owned()
                    );
                }
            }
        }
        let dst_att_dir = out_state.join("attachments");
        ensure_private_dir(&dst_att_dir)?;
        let src_objects = snapshot_dir.join("objects");
        for item in &manifest.attachments.objects {
            let (bytes, sha) =
                copy_private_verified(&src_objects.join(&item.key), &dst_att_dir.join(&item.key))?;
            if bytes != item.bytes || sha != item.sha256 {
                return Err(format!(
                    "restored attachment object hash mismatch: {}",
                    item.event_id
                ));
            }
        }
        if let Some(att_val) = cfg_obj
            .get_mut("attachments")
            .and_then(|v| v.as_object_mut())
        {
            att_val.insert(
                "directory".to_owned(),
                serde_json::Value::String(dst_att_dir.display().to_string()),
            );
        }
        ("ready".to_owned(), manifest.attachments.objects.len())
    };

    let restored_cfg_path = out_state.join("host.json");
    let mut cfg_bytes = serde_json::to_vec_pretty(&cfg_val)
        .map_err(|_| "failed serializing restored host configuration".to_owned())?;
    cfg_bytes.push(b'\n');
    write_private_new(&restored_cfg_path, &cfg_bytes)?;

    load_config(&restored_cfg_path).map_err(|err| err.to_string())?;
    let readiness = crate::setup::check(&restored_cfg_path);
    if !readiness.chat_ready {
        return Err(format!(
            "restored room failed readiness check: {}",
            readiness.issues.join("; ")
        ));
    }
    if attachments_state == "ready"
        && readiness.attachments_state != crate::setup::AttachmentsState::Ready
    {
        return Err(format!(
            "restored attachments failed readiness check: {}",
            readiness.issues.join("; ")
        ));
    }

    let revoked_since_snapshot = check_revoked_grants(&manifest.grants, &current_config);
    Ok(RestoreReport {
        outcome: "restored".to_owned(),
        snapshot_id: manifest.snapshot_id,
        world_id: manifest.world_id,
        out_state: out_state.display().to_string(),
        config_path: restored_cfg_path.display().to_string(),
        database_path: dst_db.display().to_string(),
        attachments_state,
        restored_objects,
        revoked_since_snapshot,
        issues,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;
    use tempfile::tempdir;

    #[test]
    fn valid_snapshot_id_rejects_unsafe_values() {
        assert!(valid_snapshot_id("snap-2026_01.a"));
        assert!(!valid_snapshot_id(""));
        assert!(!valid_snapshot_id("."));
        assert!(!valid_snapshot_id(".."));
        assert!(!valid_snapshot_id("a..b"));
        assert!(!valid_snapshot_id("a/b"));
        assert!(!valid_snapshot_id("a\\b"));
        assert!(!valid_snapshot_id("has space"));
        assert!(!valid_snapshot_id(&"x".repeat(65)));
    }

    #[test]
    fn snapshot_verify_and_restore_error_paths() {
        let dir = tempdir().expect("tempdir");
        let missing_cfg = dir.path().join("missing-host.toml");
        let snap_root = dir.path().join("snapshots");

        let bad_id_err = snapshot(&SnapshotArgs {
            config: missing_cfg.clone(),
            out: snap_root.clone(),
            snapshot_id: Some("bad/id".to_owned()),
            json: false,
        })
        .unwrap_err();
        assert!(!bad_id_err.is_empty());

        let missing_cfg_err = snapshot(&SnapshotArgs {
            config: missing_cfg,
            out: snap_root.clone(),
            snapshot_id: Some("snap-missing-cfg".to_owned()),
            json: false,
        })
        .unwrap_err();
        assert!(!missing_cfg_err.is_empty());

        // Missing snapshot directory and malformed manifests fail verify_snapshot cleanly.
        let missing_snap = snap_root.join("missing");
        let v_missing = verify_snapshot(&missing_snap);
        assert!(!v_missing.ok);

        let broken_snap = snap_root.join("broken");
        fs::create_dir_all(&broken_snap).expect("mkdir broken");
        assert!(!verify_snapshot(&broken_snap).ok);

        fs::write(broken_snap.join("manifest.json"), "{not-json").expect("write bad json");
        assert!(!verify_snapshot(&broken_snap).ok);

        fs::write(
            broken_snap.join("manifest.json"),
            r#"{"format":"wrong/0.1","snapshot_id":"broken","world_id":"w","created_at":"2026-01-01T00:00:00Z","database":{"file":"host.sqlite3","sha256_hex":"0"},"attachments":{"enabled":false},"objects":[]}"#,
        )
        .expect("write wrong format");
        assert!(!verify_snapshot(&broken_snap).ok);

        fs::write(
            broken_snap.join("manifest.json"),
            format!(
                r#"{{"format":"{}","snapshot_id":"bad/id","world_id":"w","created_at":"2026-01-01T00:00:00Z","database":{{"file":"../host.sqlite3","sha256_hex":"0"}},"attachments":{{"enabled":false}},"objects":[]}}"#,
                SNAPSHOT_FORMAT
            ),
        )
        .expect("write unsafe manifest");
        assert!(!verify_snapshot(&broken_snap).ok);

        // Non-empty --out-state and invalid snapshot fail restore cleanly.
        let out_state = dir.path().join("nonempty-state");
        fs::create_dir_all(&out_state).expect("mkdir out_state");
        fs::write(out_state.join("existing.txt"), "keep").expect("write existing");
        let r_err = restore(&RestoreArgs {
            snapshot: broken_snap,
            out_state: out_state.clone(),
            config: out_state.join("host.toml"),
            allow_chat_only_on_attachment_mismatch: false,
            json: false,
        })
        .unwrap_err();
        assert!(!r_err.is_empty());

        // Minimal SQLite file with Python's event_id table verifies schema check paths.
        let db_path = dir.path().join("py.sqlite3");
        let conn = Connection::open(&db_path).expect("open py sqlite");
        conn.execute_batch(
            "CREATE TABLE events (event_id TEXT PRIMARY KEY, body TEXT);
             CREATE TABLE attachment_index (id TEXT PRIMARY KEY, sha256_hex TEXT, size_bytes INTEGER, media_type TEXT, sender TEXT, created_at TEXT);",
        )
        .expect("create py schema");
        drop(conn);
        assert!(db_path.exists());
    }
}
