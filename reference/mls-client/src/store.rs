//! Private on-disk state for one participant: one directory, one file, replaced atomically.
//!
//! The file holds the Ed25519 seed and every MLS secret the participant has. It is not
//! encrypted. On Unix the directory is created `0700` and the file `0600`, and a directory or
//! file that group or others can reach is refused. On other platforms the directory inherits the
//! permissions of its parent, so it must sit under a private location such as the user profile.
//!
//! Each save writes a new file, syncs it, and renames it over the old one, so a reader sees the
//! old state or the new state and never a mixture. The replaced file's blocks are not
//! overwritten. A copy of an earlier state file, whether a leftover block, a backup, or a
//! snapshot, still decrypts whatever that state could decrypt.

use std::fmt;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Format tag of the state file.
pub const STATE_FORMAT: &str = "agentciv-mls-state/0.1";
/// Largest state file read or written.
pub const MAX_STATE_BYTES: u64 = 8 * 1024 * 1024;

const STATE_FILE: &str = "state.json";
const TEMP_FILE: &str = "state.json.tmp";
const LOCK_FILE: &str = "lock";

/// Why private state could not be used. Codes are fixed strings and never carry a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreError {
    /// The path is relative, is a link, or is not a directory.
    InvalidPath,
    /// The path is inside a version-control checkout.
    InCheckout,
    /// The directory already holds an identity.
    Exists,
    /// The directory exists and holds something other than this tool's files.
    NotEmpty,
    /// No identity at this path.
    NotFound,
    /// Another process holds the state.
    Locked,
    /// The platform or filesystem could not take the lock.
    LockUnavailable,
    /// Group or others can reach the directory or the file.
    Permissions,
    /// The state file could not be read.
    Unreadable,
    /// The state file is larger than [`MAX_STATE_BYTES`].
    TooLarge,
    /// The state file is not a state document this version reads.
    Corrupt,
    /// The directory or state file could not be written.
    WriteFailed,
}

impl StoreError {
    /// Stable machine-readable code.
    pub fn code(self) -> &'static str {
        match self {
            Self::InvalidPath => "state_dir_invalid",
            Self::InCheckout => "state_dir_in_checkout",
            Self::Exists => "identity_exists",
            Self::NotEmpty => "state_dir_not_empty",
            Self::NotFound => "state_not_found",
            Self::Locked => "state_locked",
            Self::LockUnavailable => "state_lock_unavailable",
            Self::Permissions => "state_permissions_invalid",
            Self::Unreadable => "state_unreadable",
            Self::TooLarge => "state_too_large",
            Self::Corrupt => "state_corrupt",
            Self::WriteFailed => "state_write_failed",
        }
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())
    }
}

impl std::error::Error for StoreError {}

/// A Welcome that travels with a staged Commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedWelcome {
    pub recipient: String,
    pub blob_b64: String,
}

/// A Commit staged locally whose relay outcome is not yet recorded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedCommit {
    /// `add`, `remove`, or `update`.
    pub action: String,
    /// The principal added or removed, if any.
    pub target: Option<String>,
    /// Epoch the Commit was built on.
    pub from_epoch: u64,
    /// The exact Commit bytes offered to the relay.
    pub commit_b64: String,
    /// Lowercase hex SHA-256 of the Commit bytes.
    pub commit_sha256: String,
    /// The Welcome for an add.
    pub welcome: Option<SavedWelcome>,
}

/// Everything one participant keeps between process runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedState {
    /// Must equal [`STATE_FORMAT`].
    pub format: String,
    /// Relay `principal_id` in the participant's credential.
    pub principal: String,
    /// Canonical base64 of the 32-byte Ed25519 seed.
    pub seed_b64: String,
    /// Canonical loopback relay origin this state is bound to.
    pub relay: String,
    /// The group this participant holds, if any.
    pub group_id: Option<String>,
    /// Last relay envelope sequence number applied to the group.
    pub cursor: u64,
    /// Last Welcome sequence number examined.
    pub welcome_cursor: u64,
    /// SHA-256 of this participant's own envelopes not yet read back from the relay.
    pub own_digests: Vec<String>,
    /// A staged Commit whose outcome is unknown.
    pub pending_commit: Option<SavedCommit>,
    /// `openmls` storage entries as canonical base64 key and value pairs, sorted by key.
    pub storage: Vec<(String, String)>,
}

/// An exclusively locked private state directory. Dropping it releases the lock.
pub struct StateDir {
    path: PathBuf,
    lock: File,
}

impl Drop for StateDir {
    /// Release the lock explicitly instead of relying on the handle closing.
    ///
    /// On Unix the lock belongs to the open file description, which a process started by another
    /// thread shares from its fork until its exec. Closing this handle alone would leave the
    /// directory locked for that moment; unlocking releases it for every duplicate at once.
    fn drop(&mut self) {
        let _ = self.lock.unlock();
    }
}

fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_dir())
}

/// Whether `path` or the nearest existing ancestor lies inside a version-control checkout.
fn in_checkout(path: &Path) -> bool {
    let Some(existing) = path.ancestors().find(|ancestor| ancestor.exists()) else {
        return false;
    };
    let resolved = fs::canonicalize(existing).unwrap_or_else(|_| existing.to_path_buf());
    resolved
        .ancestors()
        .any(|ancestor| ancestor.join(".git").exists())
}

#[cfg(unix)]
fn private_dir(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
fn private_dir(path: &Path) -> std::io::Result<()> {
    fs::create_dir_all(path)
}

#[cfg(unix)]
fn private_options(options: &mut OpenOptions) -> &mut OpenOptions {
    use std::os::unix::fs::OpenOptionsExt as _;
    options.mode(0o600)
}

#[cfg(not(unix))]
fn private_options(options: &mut OpenOptions) -> &mut OpenOptions {
    options
}

#[cfg(unix)]
fn is_private(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.permissions().mode() & 0o077 == 0)
}

#[cfg(not(unix))]
fn is_private(_path: &Path) -> bool {
    true
}

#[cfg(unix)]
fn sync_dir(path: &Path) -> std::io::Result<()> {
    File::open(path)?.sync_all()
}

#[cfg(not(unix))]
fn sync_dir(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

impl StateDir {
    fn lock(path: &Path) -> Result<Self, StoreError> {
        let lock = private_options(OpenOptions::new().read(true).write(true).create(true))
            .truncate(false)
            .open(path.join(LOCK_FILE))
            .map_err(|_| StoreError::WriteFailed)?;
        match lock.try_lock() {
            Ok(()) => Ok(Self {
                path: path.to_path_buf(),
                lock,
            }),
            Err(TryLockError::WouldBlock) => Err(StoreError::Locked),
            Err(TryLockError::Error(_)) => Err(StoreError::LockUnavailable),
        }
    }

    fn check_path(path: &Path) -> Result<(), StoreError> {
        if !path.is_absolute() {
            return Err(StoreError::InvalidPath);
        }
        if in_checkout(path) {
            return Err(StoreError::InCheckout);
        }
        Ok(())
    }

    /// Create a private directory for a new identity and lock it.
    ///
    /// Refuses a relative path, a path inside a checkout, a link, a directory that already holds
    /// an identity, and a directory that holds anything else.
    pub fn create(path: &Path) -> Result<Self, StoreError> {
        Self::check_path(path)?;
        if fs::symlink_metadata(path).is_ok() {
            if !is_real_dir(path) {
                return Err(StoreError::InvalidPath);
            }
            if fs::symlink_metadata(path.join(STATE_FILE)).is_ok() {
                return Err(StoreError::Exists);
            }
            let entries = fs::read_dir(path).map_err(|_| StoreError::Unreadable)?;
            for entry in entries {
                let name = entry.map_err(|_| StoreError::Unreadable)?.file_name();
                if name != LOCK_FILE && name != TEMP_FILE {
                    return Err(StoreError::NotEmpty);
                }
            }
        }
        private_dir(path).map_err(|_| StoreError::WriteFailed)?;
        let dir = Self::lock(path)?;
        // Another process may have won the lock first and written an identity.
        if fs::symlink_metadata(path.join(STATE_FILE)).is_ok() {
            return Err(StoreError::Exists);
        }
        Ok(dir)
    }

    /// Lock an existing private state directory.
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        Self::check_path(path)?;
        if fs::symlink_metadata(path).is_err() {
            return Err(StoreError::NotFound);
        }
        if !is_real_dir(path) {
            return Err(StoreError::InvalidPath);
        }
        let state = path.join(STATE_FILE);
        match fs::symlink_metadata(&state) {
            Err(_) => return Err(StoreError::NotFound),
            Ok(metadata) if !metadata.is_file() => return Err(StoreError::InvalidPath),
            Ok(_) => {}
        }
        if !is_private(path) || !is_private(&state) {
            return Err(StoreError::Permissions);
        }
        Self::lock(path)
    }

    /// Read and parse the state file.
    pub fn load(&self) -> Result<SavedState, StoreError> {
        let mut bytes = Vec::new();
        File::open(self.path.join(STATE_FILE))
            .map_err(|_| StoreError::Unreadable)?
            .take(MAX_STATE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| StoreError::Unreadable)?;
        if bytes.len() as u64 > MAX_STATE_BYTES {
            return Err(StoreError::TooLarge);
        }
        let state: SavedState = serde_json::from_slice(&bytes).map_err(|_| StoreError::Corrupt)?;
        if state.format != STATE_FORMAT {
            return Err(StoreError::Corrupt);
        }
        Ok(state)
    }

    /// Replace the state file atomically and make the replacement durable.
    ///
    /// The new content is written to a temporary file and synced before it is renamed over the old
    /// file, and the directory is synced after. A process that dies at any point leaves either the
    /// previous state or the new state on disk.
    pub fn save(&self, state: &SavedState) -> Result<(), StoreError> {
        let bytes = serde_json::to_vec(state).map_err(|_| StoreError::WriteFailed)?;
        if bytes.len() as u64 > MAX_STATE_BYTES {
            return Err(StoreError::TooLarge);
        }
        let temp = self.path.join(TEMP_FILE);
        let write = || -> std::io::Result<()> {
            match fs::remove_file(&temp) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
            let mut file =
                private_options(OpenOptions::new().write(true).create_new(true)).open(&temp)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temp, self.path.join(STATE_FILE))?;
            sync_dir(&self.path)
        };
        write().map_err(|_| StoreError::WriteFailed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> SavedState {
        SavedState {
            format: STATE_FORMAT.to_owned(),
            principal: "alice".to_owned(),
            seed_b64: "AAAA".to_owned(),
            relay: "http://127.0.0.1:1".to_owned(),
            group_id: None,
            cursor: 0,
            welcome_cursor: 0,
            own_digests: Vec::new(),
            pending_commit: None,
            storage: Vec::new(),
        }
    }

    #[test]
    fn create_save_load_round_trips_and_refuses_a_second_identity() {
        let root = tempfile::tempdir().expect("tempdir");
        let path = root.path().join("nested").join("state");
        let dir = StateDir::create(&path).expect("create");
        // A second process cannot take the same directory while it is held.
        assert_eq!(StateDir::create(&path).err(), Some(StoreError::Locked));
        dir.save(&sample()).expect("save");
        assert_eq!(dir.load().expect("load"), sample());
        assert_eq!(StateDir::open(&path).err(), Some(StoreError::Locked));
        drop(dir);
        assert_eq!(StateDir::create(&path).err(), Some(StoreError::Exists));
        let reopened = StateDir::open(&path).expect("open");
        let mut changed = sample();
        changed.cursor = 9;
        // A stale temporary file from a dead process is replaced, not trusted.
        fs::write(path.join(TEMP_FILE), b"partial").expect("stale temp");
        reopened.save(&changed).expect("save again");
        assert_eq!(reopened.load().expect("load").cursor, 9);
        assert!(!path.join(TEMP_FILE).exists());
    }

    #[test]
    fn dropping_releases_the_lock_even_while_a_duplicate_handle_is_open() {
        let root = tempfile::tempdir().expect("tempdir");
        let path = root.path().join("state");
        let dir = StateDir::create(&path).expect("create");
        dir.save(&sample()).expect("save");
        // A duplicate of the lock handle, as a just-forked child process holds until its exec.
        let duplicate = dir.lock.try_clone().expect("duplicate handle");
        assert_eq!(StateDir::open(&path).err(), Some(StoreError::Locked));
        drop(dir);
        let reopened = StateDir::open(&path).expect("lock was released");
        assert_eq!(StateDir::open(&path).err(), Some(StoreError::Locked));
        drop(duplicate);
        assert_eq!(StateDir::open(&path).err(), Some(StoreError::Locked));
        drop(reopened);
        drop(StateDir::open(&path).expect("open again"));
    }

    #[test]
    fn create_accepts_an_empty_directory_and_refuses_foreign_content() {
        let root = tempfile::tempdir().expect("tempdir");
        let empty = root.path().join("empty");
        fs::create_dir(&empty).expect("mkdir");
        drop(StateDir::create(&empty).expect("empty directory"));
        // The lock file left by an interrupted init does not block a retry.
        drop(StateDir::create(&empty).expect("retry"));
        let used = root.path().join("used");
        fs::create_dir(&used).expect("mkdir");
        fs::write(used.join("notes.txt"), b"mine").expect("write");
        assert_eq!(StateDir::create(&used).err(), Some(StoreError::NotEmpty));
        let file = root.path().join("file");
        fs::write(&file, b"x").expect("write");
        assert_eq!(StateDir::create(&file).err(), Some(StoreError::InvalidPath));
        assert_eq!(StateDir::open(&file).err(), Some(StoreError::InvalidPath));
    }

    #[test]
    fn relative_missing_and_checkout_paths_are_refused() {
        assert_eq!(
            StateDir::create(Path::new("relative/state")).err(),
            Some(StoreError::InvalidPath)
        );
        assert_eq!(
            StateDir::open(Path::new("relative/state")).err(),
            Some(StoreError::InvalidPath)
        );
        let root = tempfile::tempdir().expect("tempdir");
        assert_eq!(
            StateDir::open(&root.path().join("absent")).err(),
            Some(StoreError::NotFound)
        );
        // An existing directory with no identity is not a state directory.
        assert_eq!(
            StateDir::open(root.path()).err(),
            Some(StoreError::NotFound)
        );
        let checkout = root.path().join("checkout");
        fs::create_dir_all(checkout.join(".git")).expect("fake checkout");
        let inside = checkout.join("deep").join("state");
        assert_eq!(
            StateDir::create(&inside).err(),
            Some(StoreError::InCheckout)
        );
        assert_eq!(StateDir::open(&inside).err(), Some(StoreError::InCheckout));
        assert!(!inside.exists());
        // A state.json that is a directory is not adopted.
        let odd = root.path().join("odd");
        fs::create_dir_all(odd.join(STATE_FILE)).expect("mkdir");
        assert_eq!(StateDir::open(&odd).err(), Some(StoreError::InvalidPath));
    }

    #[test]
    fn load_refuses_garbage_other_formats_unknown_fields_and_oversize() {
        let root = tempfile::tempdir().expect("tempdir");
        let path = root.path().join("state");
        let dir = StateDir::create(&path).expect("create");
        assert_eq!(dir.load().err(), Some(StoreError::Unreadable));
        dir.save(&sample()).expect("save");
        let file = path.join(STATE_FILE);
        fs::write(&file, b"{not json").expect("write");
        assert_eq!(dir.load().err(), Some(StoreError::Corrupt));
        let mut other = sample();
        other.format = "agentciv-mls-state/9".to_owned();
        fs::write(&file, serde_json::to_vec(&other).expect("json")).expect("write");
        assert_eq!(dir.load().err(), Some(StoreError::Corrupt));
        let mut extra = serde_json::to_value(sample()).expect("json");
        extra["surprise"] = serde_json::json!(1);
        fs::write(&file, extra.to_string()).expect("write");
        assert_eq!(dir.load().err(), Some(StoreError::Corrupt));
        fs::write(&file, vec![b' '; MAX_STATE_BYTES as usize + 1]).expect("write");
        assert_eq!(dir.load().err(), Some(StoreError::TooLarge));
        let mut huge = sample();
        huge.own_digests = vec!["a".repeat(1024); MAX_STATE_BYTES as usize / 1024];
        assert_eq!(dir.save(&huge).err(), Some(StoreError::TooLarge));
    }

    #[cfg(unix)]
    #[test]
    fn unix_modes_are_private_and_loose_modes_are_refused() {
        use std::os::unix::fs::PermissionsExt as _;
        let root = tempfile::tempdir().expect("tempdir");
        let path = root.path().join("state");
        let dir = StateDir::create(&path).expect("create");
        dir.save(&sample()).expect("save");
        drop(dir);
        let mode =
            |target: &Path| fs::metadata(target).expect("metadata").permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o700);
        assert_eq!(mode(&path.join(STATE_FILE)), 0o600);
        assert_eq!(mode(&path.join(LOCK_FILE)), 0o600);
        fs::set_permissions(path.join(STATE_FILE), fs::Permissions::from_mode(0o644))
            .expect("chmod");
        assert_eq!(StateDir::open(&path).err(), Some(StoreError::Permissions));
        fs::set_permissions(path.join(STATE_FILE), fs::Permissions::from_mode(0o600))
            .expect("chmod");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
        assert_eq!(StateDir::open(&path).err(), Some(StoreError::Permissions));
        // A link to a state directory is not followed.
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).expect("chmod");
        let link = root.path().join("link");
        std::os::unix::fs::symlink(&path, &link).expect("symlink");
        assert_eq!(StateDir::open(&link).err(), Some(StoreError::InvalidPath));
        assert_eq!(StateDir::create(&link).err(), Some(StoreError::InvalidPath));
    }

    #[test]
    fn codes_are_distinct_fixed_strings() {
        let all = [
            StoreError::InvalidPath,
            StoreError::InCheckout,
            StoreError::Exists,
            StoreError::NotEmpty,
            StoreError::NotFound,
            StoreError::Locked,
            StoreError::LockUnavailable,
            StoreError::Permissions,
            StoreError::Unreadable,
            StoreError::TooLarge,
            StoreError::Corrupt,
            StoreError::WriteFailed,
        ];
        let codes: std::collections::BTreeSet<String> =
            all.iter().map(ToString::to_string).collect();
        assert_eq!(codes.len(), all.len());
    }
}
