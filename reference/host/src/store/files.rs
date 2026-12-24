//! Optional private byte store. Only the post and a binding live in the board
//! database. File names and paths never come from attachment labels.
use super::{Store, visible_to};
use crate::{Credential, Visibility};
use agentciv_attachments::{MAX_BYTES, Offer, digest, key};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub directory: PathBuf,
    pub max_file_bytes: u64,
    pub max_account_bytes: u64,
    pub max_total_bytes: u64,
    pub min_free_bytes: u64,
}
impl Config {
    pub fn valid(&self) -> bool {
        self.directory.is_absolute()
            && (1..=MAX_BYTES).contains(&self.max_file_bytes)
            && self.max_account_bytes >= self.max_file_bytes
            && self.max_total_bytes >= self.max_account_bytes
            && self.max_total_bytes <= i64::MAX as u64
            && self.min_free_bytes <= i64::MAX as u64
            && (cfg!(unix) || self.min_free_bytes == 0)
    }
}
#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub(crate) enum Error {
    Hidden,
    Full,
    Offline,
    Invalid,
    Range,
}
impl From<rusqlite::Error> for Error {
    fn from(_: rusqlite::Error) -> Self {
        Self::Offline
    }
}
impl From<std::io::Error> for Error {
    fn from(_: std::io::Error) -> Self {
        Self::Offline
    }
}
type Result<T> = std::result::Result<T, Error>;
pub(crate) struct Files {
    pub config: Config,
    pub gate: std::sync::Arc<tokio::sync::Semaphore>,
    store: Store,
    offline: AtomicBool,
    visibility: Visibility,
    world: String,
    objects: Box<dyn ObjectBytes>,
}
struct Record {
    audience: Value,
    offer: Offer,
    binding: String,
    owner: String,
    ready: bool,
}
const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS attachment_index (
    event_id TEXT PRIMARY KEY, owner TEXT NOT NULL, size INTEGER NOT NULL, binding TEXT NOT NULL)";
impl Files {
    pub fn open(
        config: Config,
        store: Store,
        visibility: Visibility,
        world: String,
    ) -> Result<Self> {
        let objects = Box::new(LocalObjects::open(config.directory.clone())?);
        let files = Self {
            config,
            store,
            visibility,
            world,
            gate: std::sync::Arc::new(tokio::sync::Semaphore::new(1)),
            offline: AtomicBool::new(false),
            objects,
        };
        files.verify()?;
        Ok(files)
    }
    fn db(&self) -> Result<std::sync::MutexGuard<'_, Connection>> {
        self.store.conn.lock().map_err(|_| Error::Offline)
    }
    fn verify(&self) -> Result<()> {
        let entries = {
            let db = self.db()?;
            db.execute_batch(SCHEMA)?;
            let mut q = db.prepare("SELECT event_id FROM attachment_index")?;
            q.query_map([], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        let mut expected = BTreeSet::new();
        for id in entries {
            let r = self.record(&*self.db()?, &id, None)?;
            expected.insert(key(&id).ok_or(Error::Offline)?.to_owned());
            let data = self
                .objects
                .read(&id, r.offer.bytes, 0, r.offer.bytes - 1)?;
            if !r.ready || !r.offer.matches(&data) {
                return Err(Error::Offline);
            }
        }
        self.objects.check_inventory(expected)
    }
    fn record(&self, db: &Connection, id: &str, user: Option<&Credential>) -> Result<Record> {
        if self.offline.load(Ordering::Acquire) {
            return Err(Error::Offline);
        }
        let (owner, raw, msg): (String, String, String) = db
            .query_row(
                "SELECT actor,event_json,message_json FROM events WHERE id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?
            .ok_or(Error::Hidden)?;
        if let Some(who) = user
            && (!who.read || !visible_to(self.visibility, &who.principal, &owner, &msg))
        {
            return Err(Error::Hidden);
        }
        let event: Value = serde_json::from_str(&raw).map_err(|_| Error::Hidden)?;
        let message = &event["body"]["message"];
        if event["id"] != id
            || event["world"] != self.world
            || event["kind"] != "message.recorded"
            || event["actor"] != owner
            || message["from"] != owner
            || message["type"] != "message"
            || serde_json::from_str::<Value>(&msg).ok().as_ref() != Some(message)
        {
            return Err(Error::Hidden);
        }
        let offer = message["body"]["text"]
            .as_str()
            .and_then(Offer::parse)
            .ok_or(Error::Hidden)?;
        let binding = digest(raw.as_bytes());
        let row: Option<(String, i64, String)> = db
            .query_row(
                "SELECT owner,size,binding FROM attachment_index WHERE event_id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        if let Some((who, size, stamp)) = &row
            && (*who != owner || *size != offer.bytes as i64 || *stamp != binding)
        {
            return Err(Error::Offline);
        }
        Ok(Record {
            audience: message["to"].clone(),
            owner,
            offer,
            binding,
            ready: row.is_some(),
        })
    }
    pub fn describe(&self, id: &str, user: &Credential) -> Result<Value> {
        let r = self.record(&*self.db()?, id, Some(user))?;
        Ok(
            serde_json::json!({"event_id":id,"owner":r.owner,"readers":r.audience,"file":r.offer,"ready":r.ready}),
        )
    }
    pub fn metadata(&self, id: &str, user: &Credential) -> Result<(Offer, bool)> {
        let r = self.record(&*self.db()?, id, Some(user))?;
        Ok((r.offer, r.ready))
    }
    pub fn admit(&self, id: &str, user: &Credential) -> Result<Offer> {
        let db = self.db()?;
        let r = self.record(&db, id, Some(user))?;
        if !user.write || user.principal != r.owner {
            return Err(Error::Hidden);
        }
        let n = r.offer.bytes;
        if n > self.config.max_file_bytes {
            return Err(Error::Full);
        }
        if r.ready {
            return Ok(r.offer);
        }
        let (used,mine,count):(i64,i64,i64)=db.query_row(
            "SELECT coalesce(sum(size),0),coalesce(sum(CASE WHEN owner=?1 THEN size ELSE 0 END),0),count(*) FROM attachment_index",
            [&r.owner],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?)))?;
        drop(db);
        if (used as u64).saturating_add(n) > self.config.max_total_bytes
            || (mine as u64).saturating_add(n) > self.config.max_account_bytes
            || count >= 65536
        {
            return Err(Error::Full);
        }
        self.objects.capacity(n, self.config.min_free_bytes)?;
        Ok(r.offer)
    }
    // The transfer permit serializes admission through publication. Never wait
    // for a network read, file copy or hash with the chat database locked.
    pub fn upload(&self, id: &str, user: &Credential, bytes: &[u8]) -> Result<Offer> {
        let offer = self.admit(id, user)?;
        if !offer.matches(bytes) {
            return Err(Error::Invalid);
        }
        if self.metadata(id, user)?.1 {
            return Ok(offer);
        }
        let staged = self.objects.stage(id, bytes)?;
        let mut db = self.db()?;
        let tx = db.transaction()?;
        let r = self.record(&tx, id, Some(user))?;
        if r.owner != user.principal || r.ready || r.offer != offer {
            return Err(Error::Hidden);
        }
        tx.execute(
            "INSERT INTO attachment_index(event_id,owner,size,binding) VALUES (?1,?2,?3,?4)",
            params![id, r.owner, offer.bytes as i64, r.binding],
        )?;
        staged.publish()?;
        if tx.commit().is_err() {
            self.offline.store(true, Ordering::Release);
            return Err(Error::Offline);
        }
        Ok(offer)
    }
    pub fn download(
        &self,
        id: &str,
        user: &Credential,
        range: Option<&str>,
    ) -> Result<(Vec<u8>, u64, u64)> {
        let (offer, true) = self.metadata(id, user)? else {
            return Err(Error::Hidden);
        };
        let n = offer.bytes;
        let (start, end) = bounds(range, n)?;
        let bytes = self.objects.read(id, n, start, end)?;
        if self.metadata(id, user)? != (offer.clone(), true) {
            return Err(Error::Hidden);
        }
        if start == 0 && end + 1 == n && !offer.matches(&bytes) {
            return Err(Error::Offline);
        }
        Ok((bytes, start, n))
    }
    // Called only after a successful authoritative expiry pass. Never infer
    // deletion from a failed read, a missing grant or a mismatched restore.
    pub fn reap(&self) -> Result<()> {
        let db = self.db()?;
        let expired = {
            let mut q = db.prepare(
                "SELECT a.event_id FROM attachment_index a
                WHERE NOT EXISTS(SELECT 1 FROM events e WHERE e.id=a.event_id)",
            )?;
            q.query_map([], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        for id in expired {
            self.objects.delete(&id)?;
            db.execute("DELETE FROM attachment_index WHERE event_id=?1", [id])?;
        }
        Ok(())
    }
}

fn bounds(range: Option<&str>, n: u64) -> Result<(u64, u64)> {
    let Some(range) = range else {
        return Ok((0, n - 1));
    };
    let (a, b) = range
        .strip_prefix("bytes=")
        .and_then(|s| s.split_once('-'))
        .ok_or(Error::Range)?;
    let number = |s: &str| {
        if s.len() > 20 || !s.bytes().all(|c| c.is_ascii_digit()) {
            return Err(Error::Range);
        }
        s.parse::<u64>().map_err(|_| Error::Range)
    };
    let start = if a.is_empty() {
        n.saturating_sub(number(b)?)
    } else {
        number(a)?
    };
    let end = if a.is_empty() || b.is_empty() {
        n - 1
    } else {
        number(b)?.min(n - 1)
    };
    if start > end {
        return Err(Error::Range);
    }
    Ok((start, end))
}

// Byte backends never decide who may read. Staging is outside the transaction.
// Publishing must fail if the key exists. Dropping a stage aborts it.
trait StagedObject {
    fn publish(self: Box<Self>) -> Result<()>;
}
trait ObjectBytes: Send + Sync {
    fn capacity(&self, size: u64, floor: u64) -> Result<()>;
    fn check_inventory(&self, expected: BTreeSet<String>) -> Result<()>;
    fn stage(&self, id: &str, bytes: &[u8]) -> Result<Box<dyn StagedObject>>;
    fn read(&self, id: &str, size: u64, start: u64, end: u64) -> Result<Vec<u8>>;
    fn delete(&self, id: &str) -> Result<()>;
}
struct LocalObjects {
    root: PathBuf,
    _writer: File,
}
struct LocalStage {
    tmp: tempfile::NamedTempFile,
    path: PathBuf,
}
impl StagedObject for LocalStage {
    fn publish(self: Box<Self>) -> Result<()> {
        self.tmp
            .persist_noclobber(&self.path)
            .map_err(|_| Error::Offline)?;
        Ok(())
    }
}
impl LocalObjects {
    fn open(root: PathBuf) -> Result<Self> {
        let meta = fs::symlink_metadata(&root)?;
        if !meta.is_dir() {
            return Err(Error::Offline);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o077 != 0 {
                return Err(Error::Offline);
            }
        }
        let path = root.join(".writer");
        if fs::symlink_metadata(&path).is_ok_and(|m| !m.is_file()) {
            return Err(Error::Offline);
        }
        let lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)?;
        lock.try_lock().map_err(|_| Error::Offline)?;
        Ok(Self {
            root,
            _writer: lock,
        })
    }
    fn path(&self, id: &str) -> Result<PathBuf> {
        Ok(self.root.join(key(id).ok_or(Error::Hidden)?))
    }
}
impl ObjectBytes for LocalObjects {
    #[cfg(unix)]
    fn capacity(&self, size: u64, floor: u64) -> Result<()> {
        let stat = rustix::fs::statvfs(&self.root).map_err(|_| Error::Offline)?;
        if stat.f_bavail.saturating_mul(stat.f_frsize) < floor.saturating_add(size) {
            return Err(Error::Full);
        }
        Ok(())
    }
    #[cfg(not(unix))]
    fn capacity(&self, _size: u64, floor: u64) -> Result<()> {
        if floor != 0 {
            return Err(Error::Offline);
        }
        Ok(())
    }
    fn check_inventory(&self, mut expected: BTreeSet<String>) -> Result<()> {
        expected.insert(".writer".to_owned());
        for entry in fs::read_dir(&self.root)? {
            let name = entry?
                .file_name()
                .into_string()
                .map_err(|_| Error::Offline)?;
            if !expected.remove(&name) {
                return Err(Error::Offline);
            }
        }
        if !expected.is_empty() {
            return Err(Error::Offline);
        }
        Ok(())
    }
    fn stage(&self, id: &str, bytes: &[u8]) -> Result<Box<dyn StagedObject>> {
        let path = self.path(id)?;
        let mut tmp = tempfile::NamedTempFile::new_in(&self.root)?;
        tmp.write_all(bytes)?;
        tmp.as_file().sync_all()?;
        Ok(Box::new(LocalStage { tmp, path }))
    }
    fn read(&self, id: &str, size: u64, start: u64, end: u64) -> Result<Vec<u8>> {
        let path = self.path(id)?;
        let meta = fs::symlink_metadata(&path)?;
        if !meta.is_file() || meta.len() != size || start > end || end >= size {
            return Err(Error::Offline);
        }
        let mut f = File::open(path)?;
        f.seek(SeekFrom::Start(start))?;
        let mut bytes = vec![0; (end - start + 1) as usize];
        f.read_exact(&mut bytes)?;
        Ok(bytes)
    }
    fn delete(&self, id: &str) -> Result<()> {
        fs::remove_file(self.path(id)?)?;
        Ok(())
    }
}

/// Non-mutating attachment readiness check used by `agentciv-host check`.
/// Validates storage directory permissions/symlinks, free-space floor, SQLite
/// `attachment_index` integrity, and object digest/inventory parity without
/// creating files or contending for `.writer`.
pub(crate) fn verify_read_only(
    config: &Config,
    db_path: &std::path::Path,
    world_id: &str,
) -> std::result::Result<(), String> {
    let dir_meta = fs::symlink_metadata(&config.directory)
        .map_err(|_| "attachment storage directory is missing or unreadable".to_owned())?;
    if dir_meta.file_type().is_symlink() || !dir_meta.file_type().is_dir() {
        return Err("attachment storage path must be a real non-symlink directory".to_owned());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = dir_meta.permissions().mode();
        if mode & 0o077 != 0 || mode & 0o700 != 0o700 {
            return Err(
                "attachment storage directory must have owner-only rwx permissions (mode 0700)"
                    .to_owned(),
            );
        }
        let stat = rustix::fs::statvfs(&config.directory)
            .map_err(|_| "could not query free space on attachment filesystem".to_owned())?;
        let avail = stat.f_bavail.saturating_mul(stat.f_frsize);
        if avail < config.min_free_bytes {
            return Err(format!(
                "available space ({avail} bytes) is below min_free_bytes ({})",
                config.min_free_bytes
            ));
        }
    }
    #[cfg(not(unix))]
    {
        if dir_meta.permissions().readonly() {
            return Err("attachment storage directory is marked read-only".to_owned());
        }
        if config.min_free_bytes != 0 {
            return Err("min_free_bytes must be 0 on non-Unix platforms".to_owned());
        }
    }
    let writer_path = config.directory.join(".writer");
    if let Ok(writer_meta) = fs::symlink_metadata(&writer_path)
        && (writer_meta.file_type().is_symlink() || !writer_meta.file_type().is_file())
    {
        return Err("attachment lock path .writer must be a regular non-symlink file".to_owned());
    }

    let mut actual_objects = BTreeSet::new();
    let dir_entries = fs::read_dir(&config.directory)
        .map_err(|_| "attachment storage directory could not be listed".to_owned())?;
    for entry in dir_entries {
        let entry = entry.map_err(|_| "attachment directory entry error".to_owned())?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| "non-UTF-8 filename in attachment directory".to_owned())?;
        if name == ".writer" {
            continue;
        }
        let entry_meta = fs::symlink_metadata(entry.path())
            .map_err(|_| "could not inspect attachment directory entry".to_owned())?;
        if entry_meta.file_type().is_symlink() || !entry_meta.file_type().is_file() {
            return Err(format!(
                "unexpected symlink or subdirectory in attachment storage: {name}"
            ));
        }
        actual_objects.insert(name);
    }

    let mut expected_objects = BTreeSet::new();
    if let Ok(db_meta) = fs::symlink_metadata(db_path) {
        if db_meta.file_type().is_symlink() || !db_meta.file_type().is_file() {
            return Err("database path must be a regular non-symlink file".to_owned());
        }
        let conn = rusqlite::Connection::open_with_flags(
            db_path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .map_err(|_| "could not open SQLite database read-only".to_owned())?;
        let has_index: i64 = conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='attachment_index'",
                [],
                |r| r.get(0),
            )
            .map_err(|_| "could not inspect SQLite schema".to_owned())?;
        if has_index > 0 {
            let mut stmt = conn
                .prepare("SELECT event_id, owner, size, binding FROM attachment_index")
                .map_err(|_| "could not query attachment_index".to_owned())?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                })
                .map_err(|_| "could not read attachment_index rows".to_owned())?;
            for row in rows {
                let (id, index_owner, index_size, index_binding) =
                    row.map_err(|_| "corrupt attachment_index row".to_owned())?;
                let (owner, raw, msg): (String, String, String) = conn
                    .query_row(
                        "SELECT actor, event_json, message_json FROM events WHERE id=?1",
                        [&id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )
                    .optional()
                    .map_err(|_| "failed querying events for attachment".to_owned())?
                    .ok_or_else(|| format!("attachment_index references missing event {id}"))?;
                let event: Value = serde_json::from_str(&raw)
                    .map_err(|_| format!("invalid event_json for attachment {id}"))?;
                let message = &event["body"]["message"];
                if event["world"] != world_id
                    || event["kind"] != "message.recorded"
                    || event["actor"] != owner
                    || message["from"] != owner
                    || message["type"] != "message"
                    || serde_json::from_str::<Value>(&msg).ok().as_ref() != Some(message)
                {
                    return Err(format!("attachment event envelope mismatch for {id}"));
                }
                let offer = message["body"]["text"]
                    .as_str()
                    .and_then(Offer::parse)
                    .ok_or_else(|| format!("missing valid file offer on event {id}"))?;
                if owner != index_owner
                    || index_size != offer.bytes as i64
                    || digest(raw.as_bytes()) != index_binding
                {
                    return Err(format!("attachment index binding mismatch for {id}"));
                }
                let obj_key = key(&id).ok_or_else(|| format!("invalid attachment key for {id}"))?;
                let obj_path = config.directory.join(obj_key);
                let obj_meta = fs::symlink_metadata(&obj_path)
                    .map_err(|_| format!("missing attachment object for {id}"))?;
                if obj_meta.file_type().is_symlink() || !obj_meta.file_type().is_file() {
                    return Err(format!("invalid attachment object file for {id}"));
                }
                if obj_meta.len() != offer.bytes {
                    return Err(format!("attachment object size mismatch for {id}"));
                }
                let f = File::open(&obj_path)
                    .map_err(|_| format!("unreadable attachment object for {id}"))?;
                let mut bytes = Vec::with_capacity(usize::try_from(offer.bytes).unwrap_or(0));
                f.take(offer.bytes.saturating_add(1))
                    .read_to_end(&mut bytes)
                    .map_err(|_| format!("failed reading attachment object for {id}"))?;
                if !offer.matches(&bytes) {
                    return Err(format!(
                        "attachment object digest or format mismatch for {id}"
                    ));
                }
                expected_objects.insert(obj_key.to_owned());
            }
        }
    }

    if expected_objects != actual_objects {
        return Err("attachment storage objects do not match attachment_index".to_owned());
    }
    Ok(())
}
