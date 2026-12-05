//! Private on-disk state for one participant: one directory, one state file, replaced atomically.
//!
//! The state holds the Ed25519 seed and every MLS secret the participant has. By default it is
//! encrypted at rest ([`Protection::Encrypted`]) in `state.sealed`:
//!
//! - a random 256-bit data key encrypts the state with XChaCha20-Poly1305 under a fresh random
//!   192-bit nonce on every save;
//! - a 256-bit key derived from the passphrase with Argon2id (RFC 9106, 64 MiB, 3 passes, 4 lanes,
//!   16-byte random salt) wraps the data key with XChaCha20-Poly1305;
//! - the associated data of each of the two encryptions is a fixed role label (`key` or `state`)
//!   followed by the file header, so the format version, the KDF parameters, the salt, the key id,
//!   and the wrapped key are all authenticated, and neither ciphertext can stand in for the other.
//!
//! The KDF parameters are read from the header before anything is authenticated, so a reader
//! honours only a window around the defaults (32 to 128 MiB, 2 to 4 passes, 1 to 4 lanes) and
//! refuses anything else as corrupt before deriving. A planted header can make one open cost at
//! most twice the default memory and under three times the default work.
//!
//! The wrapped data key travels in the same file as the state, so one rename replaces both: a
//! passphrase change or a key rotation ([`StateDir::rekey`]) is as atomic as an ordinary save.
//!
//! [`Protection::InsecurePlaintext`] keeps the previous unencrypted `state.json`. It exists for
//! tests and for state made before encryption, which [`StateDir::migrate`] converts. An encrypted
//! directory is never opened as plaintext, and a plaintext file found where encryption is on is
//! refused rather than read or silently kept.
//!
//! On Unix the directory is created `0700` and files `0600`, and a directory or state file that
//! group or others can reach is refused. On other platforms the directory inherits the permissions
//! of its parent, so it must sit under a private location such as the user profile.
//!
//! Each save writes a new file, syncs it, and renames it over the old one, so a reader sees the
//! old state or the new state and never a mixture. The replaced file's blocks are not
//! overwritten. A copy of an earlier state file, whether a leftover block, a backup, or a
//! snapshot, still decrypts whatever that state could decrypt, for anyone who also has the
//! passphrase that was current for that copy.

use std::fmt;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

use argon2::{Algorithm, Argon2, Block, Params, Version};
use chacha20poly1305::aead::{Aead as _, Payload};
use chacha20poly1305::{Key, KeyInit as _, XChaCha20Poly1305, XNonce};
use openmls_libcrux_crypto::Provider;
use openmls_traits::OpenMlsProvider as _;
use openmls_traits::random::OpenMlsRand as _;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize as _, Zeroizing};

/// Format tag inside the state document.
pub const STATE_FORMAT: &str = "agentciv-mls-state/0.2";
/// Format tag of state written by the client built on `openmls` 0.9.2 and
/// `openmls_libcrux_crypto` 0.4.0. That state is refused with [`StoreError::Incompatible`].
pub const PREVIOUS_STATE_FORMAT: &str = "agentciv-mls-state/0.1";
/// The exact MLS library releases whose storage entries and key derivation this build writes and
/// reads, recorded in every saved state as `mls_engine`. `Cargo.toml` asks for these releases as
/// minimums, so a lock update can move to a later one; a test then fails until this value names
/// the locked releases and someone decides whether the earlier value stays compatible.
pub const MLS_ENGINE: &str = "openmls 0.10.0-rc.1; openmls_libcrux_crypto 0.5.0-rc.1";
/// Every `mls_engine` value this build loads. Another value is refused with
/// [`StoreError::Incompatible`]: an upgrade adds an earlier value here only after a test shows
/// that state written by that release still works.
pub const COMPATIBLE_MLS_ENGINES: &[&str] = &[MLS_ENGINE];
/// Largest state document read or written, before encryption.
pub const MAX_STATE_BYTES: u64 = 8 * 1024 * 1024;
/// Fewest bytes accepted in a passphrase (NIST SP 800-63B-4 asks 15 characters of a password
/// used alone).
pub const MIN_PASSPHRASE_BYTES: usize = 15;
/// Most bytes accepted in a passphrase.
pub const MAX_PASSPHRASE_BYTES: usize = 1024;

/// Argon2id memory for new files, in KiB: RFC 9106 section 4, second recommended option.
pub const KDF_MEMORY_KIB: u32 = 64 * 1024;
/// Argon2id passes for new files.
pub const KDF_ITERATIONS: u32 = 3;
/// Argon2id lanes for new files.
pub const KDF_PARALLELISM: u32 = 4;
/// Name of the authenticated encryption used at rest.
pub const AEAD_NAME: &str = "XChaCha20-Poly1305";
/// Name of the passphrase key derivation.
pub const KDF_NAME: &str = "Argon2id";

// The Argon2id parameters a layout version 1 file may name: a window around the defaults
// (RFC 9106 section 4, second option: 64 MiB, 3 passes, 4 lanes). They are read from the header
// and honoured before anything is authenticated, so whoever can write the state directory chooses
// the cost of the next open. The window keeps that to at most twice the default memory and under
// three times the default work (128 MiB and 4 passes), against 1 GiB and 10 passes before; its floor
// (32 MiB, 2 passes) stays above the OWASP minimum for Argon2id (19 MiB, 2 passes). Every file
// this crate writes uses the defaults. New defaults outside the window would need a new layout
// [`VERSION`] with its own window, read next to version 1 and written by the next rekey.
/// Least Argon2id memory a version 1 file may name, in KiB: half the default.
const MIN_KDF_MEMORY_KIB: u32 = 32 * 1024;
/// Most Argon2id memory a version 1 file may name, in KiB: twice the default.
const MAX_KDF_MEMORY_KIB: u32 = 128 * 1024;
/// Fewest Argon2id passes a version 1 file may name.
const MIN_KDF_ITERATIONS: u32 = 2;
/// Most Argon2id passes a version 1 file may name.
const MAX_KDF_ITERATIONS: u32 = 4;
/// Most Argon2id lanes a version 1 file may name. This build computes lanes in turn, so more
/// lanes would add no protection, only overhead.
const MAX_KDF_PARALLELISM: u32 = 4;
// The defaults sit inside the window, and its most expensive corner costs at most about three
// times the default work (128 MiB times 4 passes against 64 MiB times 3).
const _: () = assert!(
    MIN_KDF_MEMORY_KIB <= KDF_MEMORY_KIB
        && KDF_MEMORY_KIB <= MAX_KDF_MEMORY_KIB
        && MAX_KDF_MEMORY_KIB == 2 * KDF_MEMORY_KIB
        && MIN_KDF_ITERATIONS <= KDF_ITERATIONS
        && KDF_ITERATIONS <= MAX_KDF_ITERATIONS
        && KDF_PARALLELISM <= MAX_KDF_PARALLELISM
        && MAX_KDF_ITERATIONS * MAX_KDF_MEMORY_KIB <= 3 * KDF_ITERATIONS * KDF_MEMORY_KIB
);

const PLAIN_FILE: &str = "state.json";
const PLAIN_TEMP: &str = "state.json.tmp";
const SEALED_FILE: &str = "state.sealed";
const SEALED_TEMP: &str = "state.sealed.tmp";
const LOCK_FILE: &str = "lock";

/// First bytes of an encrypted state file.
const MAGIC: [u8; 8] = *b"ACMLSST\0";
/// Layout version after the magic. A new layout gets a new number and a reader for it.
const VERSION: u8 = 1;
/// Key derivation identifier: Argon2id version 0x13.
const KDF_ARGON2ID: u8 = 1;
const SALT_LEN: usize = 16;
const KEY_ID_LEN: usize = 16;
const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;
/// End of the fields the wrapped key's associated data covers: magic, version, KDF id, memory,
/// passes, lanes, salt, key id.
const KEY_AAD_END: usize = 8 + 1 + 1 + 4 + 4 + 4 + SALT_LEN + KEY_ID_LEN;
/// End of the wrap nonce and the wrapped data key.
const WRAP_END: usize = KEY_AAD_END + NONCE_LEN + KEY_LEN + TAG_LEN;
/// End of the state nonce: everything before the state ciphertext.
const HEADER_LEN: usize = WRAP_END + NONCE_LEN;
/// Largest encrypted state file read.
const MAX_SEALED_BYTES: u64 = MAX_STATE_BYTES + (HEADER_LEN + TAG_LEN) as u64;

/// Associated-data label of the wrapped data key.
const ROLE_KEY: &[u8] = b"agentciv-mls state-at-rest v1 role=key\n";
/// Associated-data label of the encrypted state.
const ROLE_STATE: &[u8] = b"agentciv-mls state-at-rest v1 role=state\n";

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
    /// The state is a well-formed document from another MLS library release (`openmls` 0.9.2, or
    /// an `mls_engine` not in [`COMPATIBLE_MLS_ENGINES`]). Its keys and group state cannot be used
    /// by this build. Nothing was changed: the file stays as it was.
    Incompatible,
    /// The directory or state file could not be written.
    WriteFailed,
    /// The passphrase is shorter than [`MIN_PASSPHRASE_BYTES`] or longer than
    /// [`MAX_PASSPHRASE_BYTES`].
    PassphraseInvalid,
    /// The encrypted state did not decrypt: a wrong passphrase, or an altered, truncated, or
    /// substituted file. Encryption cannot tell these apart.
    DecryptFailed,
    /// Encryption is on and an unencrypted state file is present, or one was planted where the
    /// encrypted file belongs. Nothing was read from it.
    PlaintextRefused,
    /// The directory holds encrypted state and no passphrase was given.
    EncryptedState,
    /// An interrupted migration left an encrypted and an unencrypted file that differ.
    Conflict,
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
            Self::Incompatible => "state_incompatible",
            Self::WriteFailed => "state_write_failed",
            Self::PassphraseInvalid => "passphrase_invalid",
            Self::DecryptFailed => "state_decrypt_failed",
            Self::PlaintextRefused => "state_plaintext_refused",
            Self::EncryptedState => "state_encrypted",
            Self::Conflict => "state_files_conflict",
        }
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())
    }
}

impl std::error::Error for StoreError {}

/// A passphrase held in memory that is overwritten when dropped.
#[derive(Clone)]
pub struct Passphrase(Zeroizing<Vec<u8>>);

impl Passphrase {
    /// Accept a passphrase of [`MIN_PASSPHRASE_BYTES`] to [`MAX_PASSPHRASE_BYTES`] bytes. The
    /// bytes are taken over and wiped on drop even when they are refused.
    pub fn new(bytes: Vec<u8>) -> Result<Self, StoreError> {
        let bytes = Zeroizing::new(bytes);
        if (MIN_PASSPHRASE_BYTES..=MAX_PASSPHRASE_BYTES).contains(&bytes.len()) {
            Ok(Self(bytes))
        } else {
            Err(StoreError::PassphraseInvalid)
        }
    }
}

impl fmt::Debug for Passphrase {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Passphrase(..)")
    }
}

/// How the state file is kept at rest.
#[derive(Clone, Debug)]
pub enum Protection {
    /// Encrypted under a key derived from this passphrase. The default.
    Encrypted(Passphrase),
    /// Unencrypted `state.json`, protected only by file permissions. For tests and migration.
    InsecurePlaintext,
}

/// Argon2id cost parameters as recorded in an encrypted file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KdfParams {
    /// Memory in KiB.
    pub memory_kib: u32,
    /// Passes over memory.
    pub iterations: u32,
    /// Lanes.
    pub parallelism: u32,
}

impl KdfParams {
    /// The parameters new files use.
    pub const DEFAULT: Self = Self {
        memory_kib: KDF_MEMORY_KIB,
        iterations: KDF_ITERATIONS,
        parallelism: KDF_PARALLELISM,
    };

    fn acceptable(self) -> bool {
        (MIN_KDF_MEMORY_KIB..=MAX_KDF_MEMORY_KIB).contains(&self.memory_kib)
            && (MIN_KDF_ITERATIONS..=MAX_KDF_ITERATIONS).contains(&self.iterations)
            && (1..=MAX_KDF_PARALLELISM).contains(&self.parallelism)
    }
}

/// What protects the state at rest, without any secret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtRest {
    /// Encrypted with [`AEAD_NAME`] under a key wrapped by a [`KDF_NAME`] passphrase key.
    Encrypted(KdfParams),
    /// Unencrypted.
    InsecurePlaintext,
}

/// What [`StateDir::migrate`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Migration {
    /// The unencrypted file was encrypted and then removed.
    Migrated,
    /// An earlier migration had written the encrypted file; the identical unencrypted file it
    /// left behind was removed.
    Completed,
    /// Only encrypted state was present, and the passphrase opens it. Nothing changed.
    AlreadyEncrypted,
}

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

/// A member whose post-quantum attestation was verified since it joined, keyed by its leaf.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedVerified {
    pub leaf: u32,
    pub principal: String,
    /// Lowercase hex of the leaf's Ed25519 signature key.
    pub mls_signature_key: String,
    pub alg: String,
    pub key_id: String,
    /// Epoch of the attestation that verified it.
    pub epoch: u64,
}

/// The post-quantum `key_id` expected for a principal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedPin {
    pub principal: String,
    pub key_id: String,
    /// `expected` (set with `pin`) or `first_seen` (trusted on first use).
    pub source: String,
}

/// Everything one participant keeps between process runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedState {
    /// Must equal [`STATE_FORMAT`].
    pub format: String,
    /// The MLS library releases that wrote this state; must be in [`COMPATIBLE_MLS_ENGINES`].
    pub mls_engine: String,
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
    /// The post-quantum identity key as an `agentciv-archive` key file, private key included.
    /// Absent in state written before post-quantum authentication existed.
    #[serde(default)]
    pub pq_key_file: Option<String>,
    /// The held group's post-quantum authentication policy, `required` or `off`.
    #[serde(default)]
    pub pq_policy: Option<String>,
    /// Members of the held group verified by attestation.
    #[serde(default)]
    pub pq_verified: Vec<SavedVerified>,
    /// Expected or first-seen post-quantum keys by principal.
    #[serde(default)]
    pub pq_pins: Vec<SavedPin>,
}

impl SavedState {
    /// Overwrite the seed and the stored secrets in place, best effort. Copies made by the JSON
    /// layer or by `openmls` are not reached.
    pub fn wipe(&mut self) {
        self.seed_b64.zeroize();
        if let Some(key_file) = &mut self.pq_key_file {
            key_file.zeroize();
        }
        self.pq_key_file = None;
        for (key, value) in &mut self.storage {
            key.zeroize();
            value.zeroize();
        }
        self.storage.clear();
    }
}

/// Keys of an open encrypted directory.
struct Sealed {
    passphrase: Passphrase,
    data_key: Zeroizing<[u8; KEY_LEN]>,
    params: KdfParams,
    /// The file's bytes up to and including the wrapped data key; every save repeats them.
    prefix: [u8; WRAP_END],
}

enum Mode {
    Plain,
    Sealed(Box<Sealed>),
}

/// An exclusively locked private state directory. Dropping it releases the lock.
pub struct StateDir {
    path: PathBuf,
    lock: File,
    mode: Mode,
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

/// Whether group and others are kept out of `path`. Links are not followed.
#[cfg(unix)]
pub fn is_private(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.permissions().mode() & 0o077 == 0)
}

/// Whether group and others are kept out of `path`. Always true off Unix.
#[cfg(not(unix))]
pub fn is_private(_path: &Path) -> bool {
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

fn random<const N: usize>() -> Result<[u8; N], StoreError> {
    Provider::new()
        .map_err(|_| StoreError::WriteFailed)?
        .rand()
        .random_array()
        .map_err(|_| StoreError::WriteFailed)
}

/// Derive the 256-bit key-wrapping key from a passphrase with Argon2id.
fn derive_wrapping_key(
    passphrase: &Passphrase,
    params: KdfParams,
    salt: &[u8; SALT_LEN],
) -> Result<Zeroizing<[u8; KEY_LEN]>, StoreError> {
    if !params.acceptable() {
        return Err(StoreError::Corrupt);
    }
    let argon_params = Params::new(
        params.memory_kib,
        params.iterations,
        params.parallelism,
        Some(KEY_LEN),
    )
    .map_err(|_| StoreError::Corrupt)?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, argon_params.clone());
    let mut blocks = Vec::new();
    blocks
        .try_reserve_exact(argon_params.block_count())
        .map_err(|_| StoreError::Unreadable)?;
    blocks.resize(argon_params.block_count(), Block::default());
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    let derived =
        argon.hash_password_into_with_memory(&passphrase.0, salt, key.as_mut(), &mut blocks);
    blocks.zeroize();
    derived.map_err(|_| StoreError::Unreadable)?;
    Ok(key)
}

fn aad(role: &[u8], header: &[u8]) -> Vec<u8> {
    [role, header].concat()
}

fn encrypt(
    key: &[u8; KEY_LEN],
    nonce: &[u8; NONCE_LEN],
    aad: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>, StoreError> {
    XChaCha20Poly1305::new(<&Key>::from(key))
        .encrypt(
            <&XNonce>::from(nonce),
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| StoreError::WriteFailed)
}

fn decrypt(
    key: &[u8; KEY_LEN],
    nonce: &[u8],
    aad: &[u8],
    ciphertext: &[u8],
) -> Result<Zeroizing<Vec<u8>>, StoreError> {
    let nonce = <&XNonce>::try_from(nonce).map_err(|_| StoreError::DecryptFailed)?;
    XChaCha20Poly1305::new(<&Key>::from(key))
        .decrypt(
            nonce,
            Payload {
                msg: ciphertext,
                aad,
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| StoreError::DecryptFailed)
}

fn be_u32(bytes: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

impl Sealed {
    /// Fresh keys: a new salt, data key, and key id under `passphrase`.
    fn generate(passphrase: Passphrase) -> Result<Self, StoreError> {
        let params = KdfParams::DEFAULT;
        let salt: [u8; SALT_LEN] = random()?;
        let key_id: [u8; KEY_ID_LEN] = random()?;
        let wrap_nonce: [u8; NONCE_LEN] = random()?;
        let data_key = Zeroizing::new(random::<KEY_LEN>()?);
        let wrapping_key = derive_wrapping_key(&passphrase, params, &salt)?;
        let mut prefix = [0u8; WRAP_END];
        prefix[..8].copy_from_slice(&MAGIC);
        prefix[8] = VERSION;
        prefix[9] = KDF_ARGON2ID;
        prefix[10..14].copy_from_slice(&params.memory_kib.to_be_bytes());
        prefix[14..18].copy_from_slice(&params.iterations.to_be_bytes());
        prefix[18..22].copy_from_slice(&params.parallelism.to_be_bytes());
        prefix[22..22 + SALT_LEN].copy_from_slice(&salt);
        prefix[22 + SALT_LEN..KEY_AAD_END].copy_from_slice(&key_id);
        prefix[KEY_AAD_END..KEY_AAD_END + NONCE_LEN].copy_from_slice(&wrap_nonce);
        let wrapped = encrypt(
            &wrapping_key,
            &wrap_nonce,
            &aad(ROLE_KEY, &prefix[..KEY_AAD_END]),
            data_key.as_ref(),
        )?;
        prefix[KEY_AAD_END + NONCE_LEN..].copy_from_slice(&wrapped);
        Ok(Self {
            passphrase,
            data_key,
            params,
            prefix,
        })
    }

    /// Check the header of an encrypted file and unwrap its data key.
    fn unwrap(passphrase: Passphrase, file: &[u8]) -> Result<Self, StoreError> {
        if file.len() < HEADER_LEN + TAG_LEN {
            return Err(StoreError::Corrupt);
        }
        if file[..8] != MAGIC {
            // Unencrypted state planted where the encrypted file belongs is a downgrade attempt.
            let plaintext = file.iter().find(|byte| !byte.is_ascii_whitespace()) == Some(&b'{');
            return Err(if plaintext {
                StoreError::PlaintextRefused
            } else {
                StoreError::Corrupt
            });
        }
        if file[8] != VERSION || file[9] != KDF_ARGON2ID {
            return Err(StoreError::Corrupt);
        }
        let params = KdfParams {
            memory_kib: be_u32(file, 10),
            iterations: be_u32(file, 14),
            parallelism: be_u32(file, 18),
        };
        let mut salt = [0u8; SALT_LEN];
        salt.copy_from_slice(&file[22..22 + SALT_LEN]);
        let wrapping_key = derive_wrapping_key(&passphrase, params, &salt)?;
        let unwrapped = decrypt(
            &wrapping_key,
            &file[KEY_AAD_END..KEY_AAD_END + NONCE_LEN],
            &aad(ROLE_KEY, &file[..KEY_AAD_END]),
            &file[KEY_AAD_END + NONCE_LEN..WRAP_END],
        )?;
        let mut data_key = Zeroizing::new([0u8; KEY_LEN]);
        data_key.copy_from_slice(&unwrapped);
        let mut prefix = [0u8; WRAP_END];
        prefix.copy_from_slice(&file[..WRAP_END]);
        Ok(Self {
            passphrase,
            data_key,
            params,
            prefix,
        })
    }

    fn seal(&self, plaintext: &[u8]) -> Result<Vec<u8>, StoreError> {
        let nonce: [u8; NONCE_LEN] = random()?;
        let mut file = Vec::with_capacity(HEADER_LEN + plaintext.len() + TAG_LEN);
        file.extend_from_slice(&self.prefix);
        file.extend_from_slice(&nonce);
        let ciphertext = encrypt(&self.data_key, &nonce, &aad(ROLE_STATE, &file), plaintext)?;
        file.extend_from_slice(&ciphertext);
        Ok(file)
    }

    fn open(&self, file: &[u8]) -> Result<Zeroizing<Vec<u8>>, StoreError> {
        if file.len() < HEADER_LEN + TAG_LEN {
            return Err(StoreError::Corrupt);
        }
        // The key section must be the one unwrapped when the directory was opened.
        if file[..WRAP_END] != self.prefix {
            return Err(StoreError::DecryptFailed);
        }
        decrypt(
            &self.data_key,
            &file[WRAP_END..HEADER_LEN],
            &aad(ROLE_STATE, &file[..HEADER_LEN]),
            &file[HEADER_LEN..],
        )
    }
}

fn read_bounded(path: &Path, limit: u64) -> Result<Zeroizing<Vec<u8>>, StoreError> {
    let mut bytes = Zeroizing::new(Vec::new());
    File::open(path)
        .map_err(|_| StoreError::Unreadable)?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| StoreError::Unreadable)?;
    if bytes.len() as u64 > limit {
        return Err(StoreError::TooLarge);
    }
    Ok(bytes)
}

/// The fields read before the rest of a state document, so state from another MLS library
/// release is named as such whatever else it holds.
#[derive(Deserialize)]
struct Header {
    format: String,
    #[serde(default)]
    mls_engine: Option<String>,
}

fn parse(bytes: &[u8]) -> Result<SavedState, StoreError> {
    let header: Header = serde_json::from_slice(bytes).map_err(|_| StoreError::Corrupt)?;
    match (header.format.as_str(), header.mls_engine.as_deref()) {
        (PREVIOUS_STATE_FORMAT, _) => return Err(StoreError::Incompatible),
        (STATE_FORMAT, Some(engine)) if !COMPATIBLE_MLS_ENGINES.contains(&engine) => {
            return Err(StoreError::Incompatible);
        }
        (STATE_FORMAT, _) => {}
        _ => return Err(StoreError::Corrupt),
    }
    serde_json::from_slice(bytes).map_err(|_| StoreError::Corrupt)
}

/// Which state files a directory holds, checked to be regular files.
struct Present {
    plain: bool,
    sealed: bool,
}

fn regular(path: &Path) -> Result<bool, StoreError> {
    match fs::symlink_metadata(path) {
        Err(_) => Ok(false),
        Ok(metadata) if metadata.is_file() => Ok(true),
        Ok(_) => Err(StoreError::InvalidPath),
    }
}

impl StateDir {
    fn lock(path: &Path, mode: Mode) -> Result<Self, StoreError> {
        let lock = private_options(OpenOptions::new().read(true).write(true).create(true))
            .truncate(false)
            .open(path.join(LOCK_FILE))
            .map_err(|_| StoreError::WriteFailed)?;
        match lock.try_lock() {
            Ok(()) => Ok(Self {
                path: path.to_path_buf(),
                lock,
                mode,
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

    /// Check an existing state directory and report which state files it holds.
    fn existing(path: &Path) -> Result<Present, StoreError> {
        Self::check_path(path)?;
        if fs::symlink_metadata(path).is_err() {
            return Err(StoreError::NotFound);
        }
        if !is_real_dir(path) {
            return Err(StoreError::InvalidPath);
        }
        let plain_path = path.join(PLAIN_FILE);
        let sealed_path = path.join(SEALED_FILE);
        let present = Present {
            plain: regular(&plain_path)?,
            sealed: regular(&sealed_path)?,
        };
        if !present.plain && !present.sealed {
            return Err(StoreError::NotFound);
        }
        if !is_private(path)
            || (present.plain && !is_private(&plain_path))
            || (present.sealed && !is_private(&sealed_path))
        {
            return Err(StoreError::Permissions);
        }
        Ok(present)
    }

    /// Create a private directory for a new identity and lock it.
    ///
    /// Refuses a relative path, a path inside a checkout, a link, a directory that already holds
    /// an identity, and a directory that holds anything else. With
    /// [`Protection::Encrypted`] the new keys are derived here, before the directory is made.
    pub fn create(path: &Path, protection: Protection) -> Result<Self, StoreError> {
        Self::check_path(path)?;
        let held = |path: &Path| {
            fs::symlink_metadata(path.join(PLAIN_FILE)).is_ok()
                || fs::symlink_metadata(path.join(SEALED_FILE)).is_ok()
        };
        if fs::symlink_metadata(path).is_ok() {
            if !is_real_dir(path) {
                return Err(StoreError::InvalidPath);
            }
            if held(path) {
                return Err(StoreError::Exists);
            }
            let entries = fs::read_dir(path).map_err(|_| StoreError::Unreadable)?;
            for entry in entries {
                let name = entry.map_err(|_| StoreError::Unreadable)?.file_name();
                if ![LOCK_FILE, PLAIN_TEMP, SEALED_TEMP]
                    .iter()
                    .any(|own| name == *own)
                {
                    return Err(StoreError::NotEmpty);
                }
            }
        }
        let mode = match protection {
            Protection::Encrypted(passphrase) => {
                Mode::Sealed(Box::new(Sealed::generate(passphrase)?))
            }
            Protection::InsecurePlaintext => Mode::Plain,
        };
        private_dir(path).map_err(|_| StoreError::WriteFailed)?;
        let dir = Self::lock(path, mode)?;
        // Another process may have won the lock first and written an identity.
        if held(path) {
            return Err(StoreError::Exists);
        }
        Ok(dir)
    }

    /// Lock an existing private state directory.
    ///
    /// With [`Protection::Encrypted`] the data key is unwrapped here, and an unencrypted state
    /// file anywhere in the directory is refused with [`StoreError::PlaintextRefused`]. With
    /// [`Protection::InsecurePlaintext`] a directory holding encrypted state is refused with
    /// [`StoreError::EncryptedState`].
    pub fn open(path: &Path, protection: Protection) -> Result<Self, StoreError> {
        let present = Self::existing(path)?;
        let dir = Self::lock(path, Mode::Plain)?;
        Self::unlock_keys(dir, &present, protection)
    }

    fn unlock_keys(
        mut dir: Self,
        present: &Present,
        protection: Protection,
    ) -> Result<Self, StoreError> {
        match protection {
            Protection::Encrypted(_) if present.plain => Err(StoreError::PlaintextRefused),
            Protection::Encrypted(passphrase) => {
                let file = read_bounded(&dir.path.join(SEALED_FILE), MAX_SEALED_BYTES)?;
                dir.mode = Mode::Sealed(Box::new(Sealed::unwrap(passphrase, &file)?));
                Ok(dir)
            }
            Protection::InsecurePlaintext if present.sealed => Err(StoreError::EncryptedState),
            Protection::InsecurePlaintext => Ok(dir),
        }
    }

    /// What protects this directory's state at rest.
    pub fn at_rest(&self) -> AtRest {
        match &self.mode {
            Mode::Plain => AtRest::InsecurePlaintext,
            Mode::Sealed(sealed) => AtRest::Encrypted(sealed.params),
        }
    }

    /// Read, decrypt if encrypted, and parse the state file.
    pub fn load(&self) -> Result<SavedState, StoreError> {
        match &self.mode {
            Mode::Plain => parse(&read_bounded(&self.path.join(PLAIN_FILE), MAX_STATE_BYTES)?),
            Mode::Sealed(sealed) => {
                let file = read_bounded(&self.path.join(SEALED_FILE), MAX_SEALED_BYTES)?;
                parse(&sealed.open(&file)?)
            }
        }
    }

    /// Replace `name` atomically with `bytes` and make the replacement durable.
    fn replace(&self, name: &str, temp: &str, bytes: &[u8]) -> Result<(), StoreError> {
        let temp = self.path.join(temp);
        let write = || -> std::io::Result<()> {
            match fs::remove_file(&temp) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
            let mut file =
                private_options(OpenOptions::new().write(true).create_new(true)).open(&temp)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temp, self.path.join(name))?;
            sync_dir(&self.path)
        };
        write().map_err(|_| StoreError::WriteFailed)
    }

    /// Replace the state file atomically and make the replacement durable.
    ///
    /// The new content is written to a temporary file and synced before it is renamed over the old
    /// file, and the directory is synced after. A process that dies at any point leaves either the
    /// previous state or the new state on disk. Encrypted state gets a fresh nonce on every save.
    pub fn save(&self, state: &SavedState) -> Result<(), StoreError> {
        let bytes = Zeroizing::new(serde_json::to_vec(state).map_err(|_| StoreError::WriteFailed)?);
        if bytes.len() as u64 > MAX_STATE_BYTES {
            return Err(StoreError::TooLarge);
        }
        match &self.mode {
            Mode::Plain => self.replace(PLAIN_FILE, PLAIN_TEMP, &bytes),
            Mode::Sealed(sealed) => self.replace(SEALED_FILE, SEALED_TEMP, &sealed.seal(&bytes)?),
        }
    }

    /// Re-encrypt the state under a new random data key, a new salt, and a new key id, wrapped
    /// under `new_passphrase` or, when it is `None`, under the current passphrase.
    ///
    /// The state is decrypted and checked first, then written in one atomic replace. Files
    /// already copied elsewhere keep the old key and the old passphrase.
    pub fn rekey(&mut self, new_passphrase: Option<Passphrase>) -> Result<(), StoreError> {
        let Mode::Sealed(sealed) = &self.mode else {
            return Err(StoreError::PlaintextRefused);
        };
        let mut state = self.load()?;
        let passphrase = new_passphrase.unwrap_or_else(|| sealed.passphrase.clone());
        self.mode = Mode::Sealed(Box::new(Sealed::generate(passphrase)?));
        let saved = self.save(&state);
        state.wipe();
        saved
    }

    /// Encrypt the unencrypted state of an existing directory under `passphrase`.
    ///
    /// The encrypted file is written and synced before the unencrypted file is removed, so a
    /// process that dies in between leaves both; running this again checks that they hold the
    /// same state and removes the unencrypted one. Removing a file does not erase its blocks.
    pub fn migrate(path: &Path, passphrase: Passphrase) -> Result<Migration, StoreError> {
        let present = Self::existing(path)?;
        let mut dir = Self::lock(path, Mode::Plain)?;
        let plain_path = path.join(PLAIN_FILE);
        let outcome = if present.sealed {
            let file = read_bounded(&path.join(SEALED_FILE), MAX_SEALED_BYTES)?;
            dir.mode = Mode::Sealed(Box::new(Sealed::unwrap(passphrase, &file)?));
            let mut sealed_state = dir.load()?;
            if !present.plain {
                sealed_state.wipe();
                return Ok(Migration::AlreadyEncrypted);
            }
            let mut plain_state = parse(&read_bounded(&plain_path, MAX_STATE_BYTES)?)?;
            let same = plain_state == sealed_state;
            plain_state.wipe();
            sealed_state.wipe();
            if !same {
                return Err(StoreError::Conflict);
            }
            Migration::Completed
        } else {
            let mut state = parse(&read_bounded(&plain_path, MAX_STATE_BYTES)?)?;
            dir.mode = Mode::Sealed(Box::new(Sealed::generate(passphrase)?));
            let saved = dir.save(&state);
            state.wipe();
            saved?;
            Migration::Migrated
        };
        fs::remove_file(&plain_path).map_err(|_| StoreError::WriteFailed)?;
        sync_dir(path).map_err(|_| StoreError::WriteFailed)?;
        Ok(outcome)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSPHRASE: &[u8] = b"correct horse battery staple";

    fn sample() -> SavedState {
        SavedState {
            format: STATE_FORMAT.to_owned(),
            mls_engine: MLS_ENGINE.to_owned(),
            principal: "alice".to_owned(),
            seed_b64: "U0VDUkVULVNFRUQtTUFSS0VS".to_owned(),
            relay: "http://127.0.0.1:1".to_owned(),
            group_id: None,
            cursor: 0,
            welcome_cursor: 0,
            own_digests: Vec::new(),
            pending_commit: None,
            storage: vec![("a2V5".to_owned(), "U1RPUkVELVNFQ1JFVA==".to_owned())],
            pq_key_file: None,
            pq_policy: None,
            pq_verified: Vec::new(),
            pq_pins: Vec::new(),
        }
    }

    fn passphrase(bytes: &[u8]) -> Passphrase {
        Passphrase::new(bytes.to_vec()).expect("passphrase")
    }

    fn encrypted() -> Protection {
        Protection::Encrypted(passphrase(PASSPHRASE))
    }

    fn plain() -> Protection {
        Protection::InsecurePlaintext
    }

    /// A saved, unlocked encrypted directory and its state file path.
    fn sealed_dir(root: &Path) -> (PathBuf, PathBuf) {
        let path = root.join("state");
        let dir = StateDir::create(&path, encrypted()).expect("create");
        dir.save(&sample()).expect("save");
        (path.clone(), path.join(SEALED_FILE))
    }

    fn contains(haystack: &[u8], needle: &[u8]) -> bool {
        haystack
            .windows(needle.len())
            .any(|window| window == needle)
    }

    fn write_private(path: &Path, bytes: &[u8]) {
        private_options(OpenOptions::new().write(true).create_new(true))
            .open(path)
            .and_then(|mut handle| handle.write_all(bytes))
            .expect("write private file");
    }

    #[test]
    fn create_save_load_round_trips_and_refuses_a_second_identity() {
        for protection in [plain(), encrypted()] {
            let root = tempfile::tempdir().expect("tempdir");
            let path = root.path().join("nested").join("state");
            let dir = StateDir::create(&path, protection.clone()).expect("create");
            // A second process cannot take the same directory while it is held.
            assert_eq!(
                StateDir::create(&path, protection.clone()).err(),
                Some(StoreError::Locked)
            );
            dir.save(&sample()).expect("save");
            assert_eq!(dir.load().expect("load"), sample());
            assert_eq!(
                StateDir::open(&path, protection.clone()).err(),
                Some(StoreError::Locked)
            );
            drop(dir);
            assert_eq!(
                StateDir::create(&path, protection.clone()).err(),
                Some(StoreError::Exists)
            );
            let reopened = StateDir::open(&path, protection.clone()).expect("open");
            let mut changed = sample();
            changed.cursor = 9;
            // A stale temporary file from a dead process is replaced, not trusted.
            for temp in [PLAIN_TEMP, SEALED_TEMP] {
                fs::write(path.join(temp), b"partial").expect("stale temp");
            }
            reopened.save(&changed).expect("save again");
            assert_eq!(reopened.load().expect("load").cursor, 9);
            let temp = match protection {
                Protection::Encrypted(_) => SEALED_TEMP,
                Protection::InsecurePlaintext => PLAIN_TEMP,
            };
            assert!(!path.join(temp).exists());
        }
    }

    #[test]
    fn dropping_releases_the_lock_even_while_a_duplicate_handle_is_open() {
        let root = tempfile::tempdir().expect("tempdir");
        let path = root.path().join("state");
        let dir = StateDir::create(&path, plain()).expect("create");
        dir.save(&sample()).expect("save");
        // A duplicate of the lock handle, as a just-forked child process holds until its exec.
        let duplicate = dir.lock.try_clone().expect("duplicate handle");
        assert_eq!(
            StateDir::open(&path, plain()).err(),
            Some(StoreError::Locked)
        );
        drop(dir);
        let reopened = StateDir::open(&path, plain()).expect("lock was released");
        assert_eq!(
            StateDir::open(&path, plain()).err(),
            Some(StoreError::Locked)
        );
        drop(duplicate);
        assert_eq!(
            StateDir::open(&path, plain()).err(),
            Some(StoreError::Locked)
        );
        drop(reopened);
        drop(StateDir::open(&path, plain()).expect("open again"));
    }

    #[test]
    fn create_accepts_an_empty_directory_and_refuses_foreign_content() {
        let root = tempfile::tempdir().expect("tempdir");
        let empty = root.path().join("empty");
        fs::create_dir(&empty).expect("mkdir");
        drop(StateDir::create(&empty, plain()).expect("empty directory"));
        // The lock file left by an interrupted init does not block a retry.
        drop(StateDir::create(&empty, plain()).expect("retry"));
        let used = root.path().join("used");
        fs::create_dir(&used).expect("mkdir");
        fs::write(used.join("notes.txt"), b"mine").expect("write");
        assert_eq!(
            StateDir::create(&used, plain()).err(),
            Some(StoreError::NotEmpty)
        );
        let file = root.path().join("file");
        fs::write(&file, b"x").expect("write");
        assert_eq!(
            StateDir::create(&file, plain()).err(),
            Some(StoreError::InvalidPath)
        );
        assert_eq!(
            StateDir::open(&file, plain()).err(),
            Some(StoreError::InvalidPath)
        );
        // Either kind of state file counts as an identity.
        let sealed = root.path().join("sealed");
        fs::create_dir(&sealed).expect("mkdir");
        fs::write(sealed.join(SEALED_FILE), b"x").expect("write");
        assert_eq!(
            StateDir::create(&sealed, plain()).err(),
            Some(StoreError::Exists)
        );
    }

    #[test]
    fn relative_missing_and_checkout_paths_are_refused() {
        assert_eq!(
            StateDir::create(Path::new("relative/state"), plain()).err(),
            Some(StoreError::InvalidPath)
        );
        assert_eq!(
            StateDir::open(Path::new("relative/state"), plain()).err(),
            Some(StoreError::InvalidPath)
        );
        let root = tempfile::tempdir().expect("tempdir");
        assert_eq!(
            StateDir::open(&root.path().join("absent"), plain()).err(),
            Some(StoreError::NotFound)
        );
        // An existing directory with no identity is not a state directory.
        assert_eq!(
            StateDir::open(root.path(), plain()).err(),
            Some(StoreError::NotFound)
        );
        assert_eq!(
            StateDir::migrate(root.path(), passphrase(PASSPHRASE)).err(),
            Some(StoreError::NotFound)
        );
        let checkout = root.path().join("checkout");
        fs::create_dir_all(checkout.join(".git")).expect("fake checkout");
        let inside = checkout.join("deep").join("state");
        assert_eq!(
            StateDir::create(&inside, plain()).err(),
            Some(StoreError::InCheckout)
        );
        assert_eq!(
            StateDir::open(&inside, plain()).err(),
            Some(StoreError::InCheckout)
        );
        assert!(!inside.exists());
        // A state file that is a directory is not adopted.
        for name in [PLAIN_FILE, SEALED_FILE] {
            let odd = root.path().join(format!("odd-{name}"));
            fs::create_dir_all(odd.join(name)).expect("mkdir");
            assert_eq!(
                StateDir::open(&odd, plain()).err(),
                Some(StoreError::InvalidPath)
            );
        }
    }

    #[test]
    fn load_refuses_garbage_other_formats_unknown_fields_and_oversize() {
        let root = tempfile::tempdir().expect("tempdir");
        let path = root.path().join("state");
        let dir = StateDir::create(&path, plain()).expect("create");
        assert_eq!(dir.load().err(), Some(StoreError::Unreadable));
        dir.save(&sample()).expect("save");
        let file = path.join(PLAIN_FILE);
        fs::write(&file, b"{not json").expect("write");
        assert_eq!(dir.load().err(), Some(StoreError::Corrupt));
        let mut other = sample();
        other.format = "agentciv-mls-state/9".to_owned();
        fs::write(&file, serde_json::to_vec(&other).expect("json")).expect("write");
        assert_eq!(dir.load().err(), Some(StoreError::Corrupt));
        // State of the previous format, or of an MLS engine this build was not tested against, is
        // named as incompatible, not as corrupt, whatever else it holds.
        let mut previous = serde_json::to_value(sample()).expect("json");
        previous["format"] = serde_json::json!(PREVIOUS_STATE_FORMAT);
        previous
            .as_object_mut()
            .expect("object")
            .remove("mls_engine");
        fs::write(&file, previous.to_string()).expect("write");
        assert_eq!(dir.load().err(), Some(StoreError::Incompatible));
        previous["surprise"] = serde_json::json!(1);
        fs::write(&file, previous.to_string()).expect("write");
        assert_eq!(dir.load().err(), Some(StoreError::Incompatible));
        let mut engine = sample();
        engine.mls_engine = "openmls 0.9.2; openmls_libcrux_crypto 0.4.0".to_owned();
        fs::write(&file, serde_json::to_vec(&engine).expect("json")).expect("write");
        assert_eq!(dir.load().err(), Some(StoreError::Incompatible));
        let mut missing = serde_json::to_value(sample()).expect("json");
        missing
            .as_object_mut()
            .expect("object")
            .remove("mls_engine");
        fs::write(&file, missing.to_string()).expect("write");
        assert_eq!(dir.load().err(), Some(StoreError::Corrupt));
        fs::write(&file, br#"{"format": 7}"#).expect("write");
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

    #[test]
    fn encrypted_state_hides_its_secrets_and_takes_a_fresh_nonce_per_save() {
        let root = tempfile::tempdir().expect("tempdir");
        let (path, file) = sealed_dir(root.path());
        let first = fs::read(&file).expect("read");
        assert_eq!(first[..8], MAGIC);
        let json_len = serde_json::to_vec(&sample()).expect("json").len();
        assert_eq!(first.len(), HEADER_LEN + json_len + TAG_LEN);
        for secret in [
            &b"U0VDUkVULVNFRUQtTUFSS0VS"[..],
            b"U1RPUkVELVNFQ1JFVA",
            b"alice",
            PASSPHRASE,
        ] {
            assert!(!contains(&first, secret));
        }
        assert!(!path.join(PLAIN_FILE).exists());
        let dir = StateDir::open(&path, encrypted()).expect("open");
        assert_eq!(dir.load().expect("load"), sample());
        assert_eq!(dir.at_rest(), AtRest::Encrypted(KdfParams::DEFAULT));
        dir.save(&sample()).expect("save same state");
        let second = fs::read(&file).expect("read");
        // The key section is repeated; the state nonce and ciphertext are new.
        assert_eq!(first[..WRAP_END], second[..WRAP_END]);
        assert_ne!(first[WRAP_END..HEADER_LEN], second[WRAP_END..HEADER_LEN]);
        assert_ne!(first[HEADER_LEN..], second[HEADER_LEN..]);
        drop(dir);
        let plain_dir = StateDir::create(&root.path().join("plain"), plain()).expect("create");
        assert_eq!(plain_dir.at_rest(), AtRest::InsecurePlaintext);
    }

    #[test]
    fn a_wrong_passphrase_and_every_altered_byte_region_are_refused() {
        let root = tempfile::tempdir().expect("tempdir");
        let (path, file) = sealed_dir(root.path());
        let good = fs::read(&file).expect("read");
        let wrong = Protection::Encrypted(passphrase(b"correct horse battery stapler"));
        assert_eq!(
            StateDir::open(&path, wrong).err(),
            Some(StoreError::DecryptFailed)
        );
        // One flipped bit in each field. Header fields that leave the accepted bounds are
        // refused as corrupt before any key is derived; any other change fails authentication.
        let cases = [
            (0, StoreError::Corrupt),                             // magic
            (8, StoreError::Corrupt),                             // version
            (9, StoreError::Corrupt),                             // KDF id
            (10, StoreError::Corrupt),                            // memory, out of bounds
            (13, StoreError::DecryptFailed),                      // memory, in bounds
            (17, StoreError::DecryptFailed),                      // passes
            (21, StoreError::Corrupt),                            // lanes, 5 is out of bounds
            (22, StoreError::DecryptFailed),                      // salt
            (22 + SALT_LEN, StoreError::DecryptFailed),           // key id
            (KEY_AAD_END, StoreError::DecryptFailed),             // wrap nonce
            (KEY_AAD_END + NONCE_LEN, StoreError::DecryptFailed), // wrapped key
            (WRAP_END - 1, StoreError::DecryptFailed),            // wrapped key tag
            (WRAP_END, StoreError::DecryptFailed),                // state nonce
            (HEADER_LEN, StoreError::DecryptFailed),              // state ciphertext
            (good.len() - 1, StoreError::DecryptFailed),          // state tag
        ];
        for (at, expected) in cases {
            let mut bad = good.clone();
            bad[at] ^= 0x01;
            fs::write(&file, &bad).expect("write");
            let result = StateDir::open(&path, encrypted()).and_then(|dir| dir.load());
            assert_eq!(result.err(), Some(expected), "byte {at}");
        }
        fs::write(&file, &good).expect("restore");
        let result = StateDir::open(&path, encrypted()).and_then(|dir| dir.load());
        assert_eq!(result, Ok(sample()));
    }

    #[test]
    fn truncated_and_oversize_encrypted_files_are_refused() {
        let root = tempfile::tempdir().expect("tempdir");
        let (path, file) = sealed_dir(root.path());
        let good = fs::read(&file).expect("read");
        for (length, expected) in [
            (0, StoreError::Corrupt),
            (7, StoreError::Corrupt),
            (HEADER_LEN + TAG_LEN - 1, StoreError::Corrupt),
            (HEADER_LEN + TAG_LEN, StoreError::DecryptFailed),
            (good.len() - 1, StoreError::DecryptFailed),
        ] {
            fs::write(&file, &good[..length]).expect("write");
            let result = StateDir::open(&path, encrypted()).and_then(|dir| dir.load());
            assert_eq!(result.err(), Some(expected), "length {length}");
        }
        let mut long = good.clone();
        long.resize(MAX_SEALED_BYTES as usize + 1, 0);
        fs::write(&file, &long).expect("write");
        assert_eq!(
            StateDir::open(&path, encrypted()).err(),
            Some(StoreError::TooLarge)
        );
        // A file changed after the directory was opened is checked again on load.
        fs::write(&file, &good).expect("restore");
        let dir = StateDir::open(&path, encrypted()).expect("open");
        fs::write(&file, &good[..HEADER_LEN]).expect("truncate");
        assert_eq!(dir.load().err(), Some(StoreError::Corrupt));
    }

    #[test]
    fn kdf_parameters_outside_the_accepted_bounds_are_refused_before_deriving() {
        let root = tempfile::tempdir().expect("tempdir");
        let (path, file) = sealed_dir(root.path());
        let good = fs::read(&file).expect("read");
        for (memory, iterations, parallelism) in [
            (MIN_KDF_MEMORY_KIB - 1, 3, 4),
            (MAX_KDF_MEMORY_KIB + 1, 3, 4),
            (u32::MAX, 3, 4),
            (KDF_MEMORY_KIB, 1, 4),
            (KDF_MEMORY_KIB, MAX_KDF_ITERATIONS + 1, 4),
            (KDF_MEMORY_KIB, 3, 0),
            (KDF_MEMORY_KIB, 3, MAX_KDF_PARALLELISM + 1),
            // The previous, wider bounds: 19 MiB to 1 GiB, up to 10 passes and 16 lanes.
            (19 * 1024, 2, 1),
            (1024 * 1024, 3, 4),
            (KDF_MEMORY_KIB, 10, 4),
            (KDF_MEMORY_KIB, 3, 16),
        ] {
            let mut bad = good.clone();
            bad[10..14].copy_from_slice(&u32::to_be_bytes(memory));
            bad[14..18].copy_from_slice(&u32::to_be_bytes(iterations));
            bad[18..22].copy_from_slice(&u32::to_be_bytes(parallelism));
            fs::write(&file, &bad).expect("write");
            assert_eq!(
                StateDir::open(&path, encrypted()).err(),
                Some(StoreError::Corrupt),
                "{memory} {iterations} {parallelism}"
            );
        }
        // Inside the window the parameters are honoured: deriving runs and the planted header
        // then fails authentication, since the parameters are part of the wrapped key's
        // associated data. The cheapest corner keeps this quick.
        let mut cheapest = good.clone();
        cheapest[10..14].copy_from_slice(&u32::to_be_bytes(MIN_KDF_MEMORY_KIB));
        cheapest[14..18].copy_from_slice(&u32::to_be_bytes(MIN_KDF_ITERATIONS));
        cheapest[18..22].copy_from_slice(&u32::to_be_bytes(1));
        fs::write(&file, &cheapest).expect("write");
        assert_eq!(
            StateDir::open(&path, encrypted()).err(),
            Some(StoreError::DecryptFailed)
        );
        fs::write(&file, &good).expect("restore");
        assert!(StateDir::open(&path, encrypted()).is_ok());
        let tiny = KdfParams {
            memory_kib: 8,
            iterations: 2,
            parallelism: 1,
        };
        assert_eq!(
            derive_wrapping_key(&passphrase(PASSPHRASE), tiny, &[0; SALT_LEN]).err(),
            Some(StoreError::Corrupt)
        );
    }

    #[test]
    fn the_kdf_window_holds_the_defaults_and_its_corners_and_nothing_past_them() {
        assert!(KdfParams::DEFAULT.acceptable());
        let at = |memory_kib, iterations, parallelism| {
            KdfParams {
                memory_kib,
                iterations,
                parallelism,
            }
            .acceptable()
        };
        for memory in [MIN_KDF_MEMORY_KIB, KDF_MEMORY_KIB, MAX_KDF_MEMORY_KIB] {
            for iterations in [MIN_KDF_ITERATIONS, KDF_ITERATIONS, MAX_KDF_ITERATIONS] {
                for parallelism in [1, KDF_PARALLELISM, MAX_KDF_PARALLELISM] {
                    assert!(at(memory, iterations, parallelism));
                }
            }
        }
        assert!(!at(MIN_KDF_MEMORY_KIB - 1, KDF_ITERATIONS, KDF_PARALLELISM));
        assert!(!at(MAX_KDF_MEMORY_KIB + 1, KDF_ITERATIONS, KDF_PARALLELISM));
        assert!(!at(KDF_MEMORY_KIB, MIN_KDF_ITERATIONS - 1, KDF_PARALLELISM));
        assert!(!at(KDF_MEMORY_KIB, MAX_KDF_ITERATIONS + 1, KDF_PARALLELISM));
        assert!(!at(KDF_MEMORY_KIB, KDF_ITERATIONS, 0));
        assert!(!at(KDF_MEMORY_KIB, KDF_ITERATIONS, MAX_KDF_PARALLELISM + 1));
    }

    #[test]
    fn the_key_and_state_roles_cannot_stand_in_for_each_other() {
        let root = tempfile::tempdir().expect("tempdir");
        let (path, file) = sealed_dir(root.path());
        let good = fs::read(&file).expect("read");
        let sealed = Sealed::unwrap(passphrase(PASSPHRASE), &good).expect("unwrap");
        let plaintext = serde_json::to_vec(&sample()).expect("json");
        let nonce = [7u8; NONCE_LEN];
        let mut header = sealed.prefix.to_vec();
        header.extend_from_slice(&nonce);
        let under = |role: &[u8]| {
            let mut file = header.clone();
            file.extend(
                encrypt(&sealed.data_key, &nonce, &aad(role, &header), &plaintext)
                    .expect("encrypt"),
            );
            file
        };
        // Under the state role the bytes decrypt; under the key role the same bytes do not.
        assert_eq!(
            *sealed.open(&under(ROLE_STATE)).expect("control"),
            plaintext
        );
        assert_eq!(
            sealed.open(&under(ROLE_KEY)).err(),
            Some(StoreError::DecryptFailed)
        );
        // The wrapped data key placed where the state ciphertext goes is refused too.
        let mut key_as_state = header.clone();
        key_as_state.extend_from_slice(&good[KEY_AAD_END + NONCE_LEN..WRAP_END]);
        assert_eq!(
            sealed.open(&key_as_state).err(),
            Some(StoreError::DecryptFailed)
        );
        // A state file from another directory under another passphrase does not open here.
        let other = root.path().join("other");
        let other_dir = StateDir::create(
            &other,
            Protection::Encrypted(passphrase(b"a different long passphrase")),
        )
        .expect("create");
        other_dir.save(&sample()).expect("save");
        drop(other_dir);
        fs::copy(other.join(SEALED_FILE), &file).expect("swap");
        assert_eq!(
            StateDir::open(&path, encrypted()).err(),
            Some(StoreError::DecryptFailed)
        );
        // A file swapped in after the directory was opened does not match the opened key.
        fs::write(&file, &good).expect("restore");
        let dir = StateDir::open(&path, encrypted()).expect("open");
        fs::copy(other.join(SEALED_FILE), &file).expect("swap");
        assert_eq!(dir.load().err(), Some(StoreError::DecryptFailed));
    }

    #[test]
    fn plaintext_is_refused_where_encryption_is_on_and_encrypted_state_is_never_read_as_plaintext()
    {
        let root = tempfile::tempdir().expect("tempdir");
        let (path, file) = sealed_dir(root.path());
        let good = fs::read(&file).expect("read");
        let json = serde_json::to_vec(&sample()).expect("json");
        // Plaintext planted in place of the encrypted file.
        for planted in [json.clone(), [b"\n  ".to_vec(), json.clone()].concat()] {
            fs::write(&file, &planted).expect("plant");
            assert_eq!(
                StateDir::open(&path, encrypted()).err(),
                Some(StoreError::PlaintextRefused)
            );
        }
        fs::write(&file, vec![b'x'; HEADER_LEN + TAG_LEN]).expect("garbage");
        assert_eq!(
            StateDir::open(&path, encrypted()).err(),
            Some(StoreError::Corrupt)
        );
        // Plaintext planted beside it.
        fs::write(&file, &good).expect("restore");
        let plain_path = path.join(PLAIN_FILE);
        write_private(&plain_path, &json);
        assert_eq!(
            StateDir::open(&path, encrypted()).err(),
            Some(StoreError::PlaintextRefused)
        );
        fs::remove_file(&plain_path).expect("remove");
        // Opting out does not open encrypted state, and so cannot rewrite it as plaintext.
        assert_eq!(
            StateDir::open(&path, plain()).err(),
            Some(StoreError::EncryptedState)
        );
        assert_eq!(fs::read(&file).expect("read"), good);
        let mut plain_dir = StateDir::create(&root.path().join("plain"), plain()).expect("create");
        assert_eq!(
            plain_dir.rekey(None).err(),
            Some(StoreError::PlaintextRefused)
        );
    }

    #[test]
    fn migration_encrypts_removes_plaintext_and_resumes_after_an_interruption() {
        let root = tempfile::tempdir().expect("tempdir");
        let path = root.path().join("state");
        let dir = StateDir::create(&path, plain()).expect("create");
        dir.save(&sample()).expect("save");
        // Not while another process holds it.
        assert_eq!(
            StateDir::migrate(&path, passphrase(PASSPHRASE)).err(),
            Some(StoreError::Locked)
        );
        drop(dir);
        assert_eq!(
            StateDir::open(&path, encrypted()).err(),
            Some(StoreError::PlaintextRefused)
        );
        let plain_bytes = fs::read(path.join(PLAIN_FILE)).expect("read");
        assert_eq!(
            StateDir::migrate(&path, passphrase(PASSPHRASE)),
            Ok(Migration::Migrated)
        );
        assert!(!path.join(PLAIN_FILE).exists());
        let sealed_bytes = fs::read(path.join(SEALED_FILE)).expect("read");
        assert!(!contains(&sealed_bytes, b"U0VDUkVULVNFRUQtTUFSS0VS"));
        let result = StateDir::open(&path, encrypted()).and_then(|dir| dir.load());
        assert_eq!(result, Ok(sample()));
        assert_eq!(
            StateDir::migrate(&path, passphrase(PASSPHRASE)),
            Ok(Migration::AlreadyEncrypted)
        );
        assert_eq!(
            StateDir::migrate(&path, passphrase(b"not the passphrase at all")).err(),
            Some(StoreError::DecryptFailed)
        );
        // A migration that died after writing the encrypted file left the plaintext behind.
        write_private(&path.join(PLAIN_FILE), &plain_bytes);
        assert_eq!(
            StateDir::migrate(&path, passphrase(PASSPHRASE)),
            Ok(Migration::Completed)
        );
        assert!(!path.join(PLAIN_FILE).exists());
        // A plaintext file that differs from the encrypted state is not silently discarded.
        let mut other = sample();
        other.cursor = 5;
        let differing = root.path().join("differing");
        drop(StateDir::create(&differing, plain()).expect("create"));
        fs::copy(path.join(SEALED_FILE), differing.join(SEALED_FILE)).expect("copy");
        write_private(
            &differing.join(PLAIN_FILE),
            &serde_json::to_vec(&other).expect("json"),
        );
        assert_eq!(
            StateDir::migrate(&differing, passphrase(PASSPHRASE)).err(),
            Some(StoreError::Conflict)
        );
        assert!(differing.join(PLAIN_FILE).exists());
        // Damaged plaintext is not migrated.
        let damaged = root.path().join("damaged");
        drop(StateDir::create(&damaged, plain()).expect("create"));
        write_private(&damaged.join(PLAIN_FILE), b"{");
        assert_eq!(
            StateDir::migrate(&damaged, passphrase(PASSPHRASE)).err(),
            Some(StoreError::Corrupt)
        );
        assert!(!damaged.join(SEALED_FILE).exists());
    }

    #[test]
    fn rekey_replaces_the_data_key_and_changes_the_passphrase_atomically() {
        let root = tempfile::tempdir().expect("tempdir");
        let (path, file) = sealed_dir(root.path());
        let before = fs::read(&file).expect("read");
        let mut dir = StateDir::open(&path, encrypted()).expect("open");
        dir.rekey(None).expect("rotate");
        let rotated = fs::read(&file).expect("read");
        // New salt, key id, wrap nonce, and wrapped key under the same passphrase.
        assert_ne!(before[22..WRAP_END], rotated[22..WRAP_END]);
        assert_eq!(dir.load(), Ok(sample()));
        drop(dir);
        let mut dir = StateDir::open(&path, encrypted()).expect("same passphrase");
        let new = passphrase(b"an entirely new passphrase");
        dir.rekey(Some(new.clone())).expect("change");
        drop(dir);
        assert_eq!(
            StateDir::open(&path, encrypted()).err(),
            Some(StoreError::DecryptFailed)
        );
        let dir = StateDir::open(&path, Protection::Encrypted(new)).expect("new passphrase");
        assert_eq!(dir.load(), Ok(sample()));
        drop(dir);
        // An old copy still opens with the old passphrase: copies are not reached.
        fs::write(&file, &before).expect("restore old copy");
        assert!(StateDir::open(&path, encrypted()).is_ok());
    }

    #[test]
    fn passphrases_are_bounded_and_never_printed() {
        assert_eq!(
            Passphrase::new(vec![b'a'; MIN_PASSPHRASE_BYTES - 1]).err(),
            Some(StoreError::PassphraseInvalid)
        );
        assert!(Passphrase::new(vec![b'a'; MIN_PASSPHRASE_BYTES]).is_ok());
        assert!(Passphrase::new(vec![b'a'; MAX_PASSPHRASE_BYTES]).is_ok());
        assert!(Passphrase::new(vec![b'a'; MAX_PASSPHRASE_BYTES + 1]).is_err());
        let shown = format!("{:?}", encrypted());
        assert!(!shown.contains("horse"), "{shown}");
        let mut state = sample();
        state.wipe();
        assert!(state.storage.is_empty());
        assert!(state.seed_b64.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn unix_modes_are_private_and_loose_modes_are_refused() {
        use std::os::unix::fs::PermissionsExt as _;
        let mode =
            |target: &Path| fs::metadata(target).expect("metadata").permissions().mode() & 0o777;
        for (protection, name) in [(plain(), PLAIN_FILE), (encrypted(), SEALED_FILE)] {
            let root = tempfile::tempdir().expect("tempdir");
            let path = root.path().join("state");
            let dir = StateDir::create(&path, protection.clone()).expect("create");
            dir.save(&sample()).expect("save");
            drop(dir);
            assert_eq!(mode(&path), 0o700);
            assert_eq!(mode(&path.join(name)), 0o600);
            assert_eq!(mode(&path.join(LOCK_FILE)), 0o600);
            fs::set_permissions(path.join(name), fs::Permissions::from_mode(0o644)).expect("chmod");
            assert_eq!(
                StateDir::open(&path, protection.clone()).err(),
                Some(StoreError::Permissions)
            );
            fs::set_permissions(path.join(name), fs::Permissions::from_mode(0o600)).expect("chmod");
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
            assert_eq!(
                StateDir::open(&path, protection.clone()).err(),
                Some(StoreError::Permissions)
            );
            // A link to a state directory is not followed.
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).expect("chmod");
            let link = root.path().join("link");
            std::os::unix::fs::symlink(&path, &link).expect("symlink");
            assert_eq!(
                StateDir::open(&link, protection.clone()).err(),
                Some(StoreError::InvalidPath)
            );
            assert_eq!(
                StateDir::create(&link, protection).err(),
                Some(StoreError::InvalidPath)
            );
        }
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
            StoreError::Incompatible,
            StoreError::WriteFailed,
            StoreError::PassphraseInvalid,
            StoreError::DecryptFailed,
            StoreError::PlaintextRefused,
            StoreError::EncryptedState,
            StoreError::Conflict,
        ];
        let codes: std::collections::BTreeSet<String> =
            all.iter().map(ToString::to_string).collect();
        assert_eq!(codes.len(), all.len());
    }

    #[test]
    fn the_engine_label_names_the_locked_mls_releases() {
        let lock = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock"),
        )
        .unwrap();
        let locked = |name: &str| -> Vec<String> {
            lock.split("[[package]]")
                .filter(|block| block.contains(&format!("\nname = \"{name}\"\n")))
                .filter_map(|block| {
                    block
                        .lines()
                        .find_map(|line| line.strip_prefix("version = \""))
                        .map(|v| v.trim_end_matches('"').to_owned())
                })
                .collect()
        };
        let openmls = locked("openmls");
        let provider = locked("openmls_libcrux_crypto");
        assert_eq!(openmls.len(), 1, "{openmls:?}");
        assert_eq!(provider.len(), 1, "{provider:?}");
        assert_eq!(
            MLS_ENGINE,
            format!(
                "openmls {}; openmls_libcrux_crypto {}",
                openmls[0], provider[0]
            ),
            "Cargo.lock moved the MLS libraries: update MLS_ENGINE and decide whether state \
             written under the earlier value stays in COMPATIBLE_MLS_ENGINES"
        );
    }
}
