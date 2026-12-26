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
//!
//! # Rollback detection for encrypted state
//!
//! An earlier `state.sealed` is a valid file, so encryption alone cannot tell it from the newest
//! one. Encrypted state (layout version 2) therefore carries, inside the ciphertext, a *guard*:
//! a random state id, a random 256-bit anchor key, a generation that every save raises by one,
//! and a short record of accepted restores. Outside the state directory sits one small *anchor
//! file* (by default `<state directory>.anchor` beside the directory, or a path the caller
//! gives) holding the state id, the highest generation saved, the SHA-256 of that `state.sealed`,
//! and a tag over those under the anchor key. [`StateDir::load`] compares the two and refuses:
//!
//! - a state file older than the anchor, of the anchor's generation with other bytes, or one
//!   generation ahead without being the file that replaced the one the anchor records
//!   ([`StoreError::Rollback`]);
//! - a missing anchor ([`StoreError::AnchorMissing`]);
//! - an anchor that is malformed, loosely permissioned, for another state, or whose tag does not
//!   verify ([`StoreError::AnchorInvalid`]);
//! - an anchor more than one generation behind the state ([`StoreError::AnchorBehind`]);
//! - encrypted state of layout version 1, saved before the guard existed
//!   ([`StoreError::Unanchored`]).
//!
//! A save writes the state first and the anchor second. A process that dies between the two
//! leaves the state exactly one generation ahead of the anchor. The guard also records the
//! SHA-256 of the file each save replaced, so the next load can tell that case from any other
//! file: it accepts the direct successor of the anchored file and writes the anchor. The save that was interrupted had not returned, so nothing depended on it:
//! putting back the state from before it is the same as dying a moment earlier. No completed
//! save can be rolled back that way. A save never starts while the anchor is behind, so the gap
//! never exceeds one.
//!
//! [`StateDir::accept`] is the one deliberate way past a refusal, for a restore from backup: it
//! records the refusal it overrode inside the state, gives the state a new id and anchor key (so
//! every copy from before stops matching), and writes a new anchor.
//!
//! This is a local check with local limits. A sibling anchor file does not detect someone who puts
//! back an older state file together with the anchor file of the same moment (a snapshot or backup
//! that covers both paths), who holds the passphrase, or who swaps the file while a process runs.
//! Storing the anchor in an OS keyring ([`crate::custody::KeyringAnchorStore`]) keeps the anchor
//! off the state filesystem and closes the same-filesystem snapshot gap. Unencrypted
//! `--insecure-plaintext-state` has no rollback guard and remains unanchored by design.

use std::cell::RefCell;
use std::fmt;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{Read as _, Write as _};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use argon2::{Algorithm, Argon2, Block, Params, Version};
use chacha20poly1305::aead::{Aead as _, Payload};
use chacha20poly1305::{Key, KeyInit as _, XChaCha20Poly1305, XNonce};
use openmls_libcrux_crypto::Provider;
use openmls_traits::OpenMlsProvider as _;
use openmls_traits::random::OpenMlsRand as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use zeroize::{Zeroize as _, Zeroizing};

use crate::custody::{AnchorRaw, AnchorStore};
use crate::{decode_base64, encode_base64};

/// Format tag inside the state document.
pub const STATE_FORMAT: &str = "agentciv-mls-state/0.2";
/// Format tag of state written by the client built on `openmls` 0.9.2 and
/// `openmls_libcrux_crypto` 0.4.0. That state is refused with [`StoreError::Incompatible`].
pub const PREVIOUS_STATE_FORMAT: &str = "agentciv-mls-state/0.1";
/// The exact MLS library releases whose storage entries and key derivation this build writes and
/// reads, recorded in every saved state as `mls_engine`. `Cargo.toml` asks for these releases as
/// minimums, so a lock update can move to a later one; a test then fails until this value names
/// the locked releases and someone decides whether the earlier value stays compatible.
pub const MLS_ENGINE: &str = "openmls 0.10.0; openmls_libcrux_crypto 0.5.0";
/// Every `mls_engine` value this build loads. Another value is refused with
/// [`StoreError::Incompatible`]: an upgrade adds an earlier value here only after a test shows
/// that state written by that release still works.
pub const COMPATIBLE_MLS_ENGINES: &[&str] = &[MLS_ENGINE];
/// Format tag of the anchor file kept outside the state directory.
pub const ANCHOR_FORMAT: &str = "agentciv-mls-anchor/0.1";
/// Format tag of the guard kept inside encrypted state.
pub const GUARD_FORMAT: &str = "agentciv-mls-guard/0.1";
/// Most accepted restores an encrypted state remembers in detail; the total is always kept.
pub const MAX_ACCEPTED_RECORDS: usize = 8;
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

// The Argon2id parameters a file of layout version 1 or 2 may name: a window around the defaults
// (RFC 9106 section 4, second option: 64 MiB, 3 passes, 4 lanes). They are read from the header
// and honoured before anything is authenticated, so whoever can write the state directory chooses
// the cost of the next open. The window keeps that to at most twice the default memory and under
// three times the default work (128 MiB and 4 passes), against 1 GiB and 10 passes before; its floor
// (32 MiB, 2 passes) stays above the OWASP minimum for Argon2id (19 MiB, 2 passes). Every file
// this crate writes uses the defaults. New defaults outside the window would need a new layout
// [`VERSION`] with its own window, read next to the earlier ones and written by the next rekey.
/// Least Argon2id memory a file may name, in KiB: half the default.
const MIN_KDF_MEMORY_KIB: u32 = 32 * 1024;
/// Most Argon2id memory a file may name, in KiB: twice the default.
const MAX_KDF_MEMORY_KIB: u32 = 128 * 1024;
/// Fewest Argon2id passes a file may name.
const MIN_KDF_ITERATIONS: u32 = 2;
/// Most Argon2id passes a file may name.
const MAX_KDF_ITERATIONS: u32 = 4;
/// Most Argon2id lanes a file may name. This build computes lanes in turn, so more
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
/// Appended to the state directory's name for the default anchor file, beside the directory.
const ANCHOR_SUFFIX: &str = ".anchor";

/// First bytes of an encrypted state file.
const MAGIC: [u8; 8] = *b"ACMLSST\0";
/// Layout version after the magic. A new layout gets a new number and a reader for it. Version 2
/// puts a rollback guard in front of the state document, inside the ciphertext.
const VERSION: u8 = 2;
/// The layout before the rollback guard: the ciphertext holds the state document alone. It is
/// decrypted only to name it ([`StoreError::Unanchored`]) and for [`StateDir::accept`].
const UNANCHORED_VERSION: u8 = 1;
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
/// Bytes of the guard's length in front of it.
const GUARD_LEN_BYTES: usize = 4;
/// Largest guard read or written.
const MAX_GUARD_BYTES: usize = 16 * 1024;
/// Largest encrypted state file read.
const MAX_SEALED_BYTES: u64 =
    MAX_STATE_BYTES + (HEADER_LEN + GUARD_LEN_BYTES + MAX_GUARD_BYTES + TAG_LEN) as u64;
/// Largest anchor file read.
const MAX_ANCHOR_BYTES: u64 = 4 * 1024;
const STATE_ID_LEN: usize = 16;
const DIGEST_LEN: usize = 32;

/// Associated-data label of the wrapped data key.
const ROLE_KEY: &[u8] = b"agentciv-mls state-at-rest v1 role=key\n";
/// Associated-data label of the encrypted state.
const ROLE_STATE: &[u8] = b"agentciv-mls state-at-rest v1 role=state\n";
/// Associated-data label of the anchor file's tag.
const ROLE_ANCHOR: &[u8] = b"agentciv-mls state-anchor v1\n";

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
    /// The encrypted state is older than the newest state the anchor file records, or is neither
    /// that state nor the file that directly replaced it. Nothing was changed.
    Rollback,
    /// The encrypted state has no anchor file where one is expected. Nothing was changed.
    AnchorMissing,
    /// The anchor file is not a regular private file, is malformed, belongs to other state, or
    /// its tag does not verify. Nothing was changed.
    AnchorInvalid,
    /// The anchor file is more than one generation behind the encrypted state, which no
    /// interrupted save produces: the anchor was replaced with an earlier one. Nothing was
    /// changed.
    AnchorBehind,
    /// The encrypted state was saved before rollback detection existed (layout version 1) and has
    /// no generation to compare. Nothing was changed.
    Unanchored,
    /// A new identity would overwrite an anchor file that records saved state. Nothing was
    /// changed.
    AnchorExists,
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
            Self::Rollback => "state_rollback_detected",
            Self::AnchorMissing => "state_anchor_missing",
            Self::AnchorInvalid => "state_anchor_invalid",
            Self::AnchorBehind => "state_anchor_behind",
            Self::Unanchored => "state_unanchored",
            Self::AnchorExists => "state_anchor_exists",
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

/// One use of [`StateDir::accept`], recorded inside the encrypted state it accepted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcceptedRestore {
    /// When it was accepted, as the caller's clock gave it (`YYYY-MM-DDTHH:MM:SSZ`).
    pub at: String,
    /// The refusal code that was overridden, such as `state_rollback_detected`.
    pub reason: String,
    /// The generation of the state that was accepted; 0 for state saved before generations.
    pub generation: u64,
}

/// What [`StateDir::accept`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Acceptance {
    /// The state already matches its anchor. Nothing was recorded or changed, except that an
    /// anchor one generation behind after an interrupted save was brought up to date.
    NotNeeded,
    /// The state was accepted as current, the acceptance was recorded in it, and a new anchor
    /// was written.
    Accepted {
        /// The refusal that was overridden.
        reason: StoreError,
        /// The generation of the state now on disk.
        generation: u64,
        /// How many times this state's history has been accepted this way.
        accepted_total: u64,
    },
}

/// The rollback guard of loaded encrypted state, without any secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RollbackGuard {
    /// Saves since the state was created; the anchor file records the same number.
    pub generation: u64,
    /// How many times [`StateDir::accept`] overrode a refusal in this state's history.
    pub accepted_total: u64,
    /// The latest of those, if any.
    pub last_accepted: Option<AcceptedRestore>,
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

/// A local private petname chosen by this participant for a principal. Never leaves the client.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedPetname {
    pub principal: String,
    pub petname: String,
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
    /// Participant-private local petnames keyed by principal. Never sent on the wire.
    #[serde(default)]
    pub petnames: Vec<SavedPetname>,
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

/// The guard of one encrypted state as held in memory.
struct Lineage {
    /// Random public id; the anchor file names it.
    state_id: [u8; STATE_ID_LEN],
    /// Random key of the anchor file's tag. It stays the same across saves and rekeys.
    anchor_key: Zeroizing<[u8; KEY_LEN]>,
    /// Generation of the state file on disk; 0 before the first save.
    generation: u64,
    /// SHA-256 of the state file on disk; zero before the first save.
    digest: [u8; DIGEST_LEN],
    /// SHA-256 of the state file that the one on disk replaced, as its guard records it; zero
    /// for the first save.
    previous: [u8; DIGEST_LEN],
    /// Whether the anchor file is known to record `generation` and `digest`.
    anchored: bool,
    accepted_total: u64,
    accepted: Vec<AcceptedRestore>,
}

/// The guard as written in front of the state document, inside the ciphertext.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct GuardDoc {
    format: String,
    state_id: String,
    anchor_key_b64: String,
    generation: u64,
    /// SHA-256 of the state file this one replaced.
    previous_sha256: String,
    accepted_total: u64,
    accepted: Vec<AcceptedRestore>,
}

impl Drop for GuardDoc {
    fn drop(&mut self) {
        self.anchor_key_b64.zeroize();
    }
}

/// The anchor file's content.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AnchorDoc {
    format: String,
    state_id: String,
    generation: u64,
    state_sha256: String,
    nonce: String,
    tag: String,
}

/// What is at the anchor path.
enum AnchorRead {
    Missing,
    Invalid,
    Found(AnchorDoc),
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Decode exactly `N` bytes of lowercase hex.
fn from_hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let bytes = text.as_bytes();
    if bytes.len() != 2 * N {
        return None;
    }
    let digit = |byte: u8| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    };
    let mut out = [0u8; N];
    for (slot, pair) in out.iter_mut().zip(bytes.chunks(2)) {
        *slot = (digit(pair[0])? << 4) | digit(pair[1])?;
    }
    Some(out)
}

fn sha256(bytes: &[u8]) -> [u8; DIGEST_LEN] {
    Sha256::digest(bytes).into()
}

impl Lineage {
    /// A new state id and anchor key, at generation 0 with nothing saved.
    fn fresh() -> Result<Self, StoreError> {
        Ok(Self {
            state_id: random()?,
            anchor_key: Zeroizing::new(random()?),
            generation: 0,
            digest: [0; DIGEST_LEN],
            previous: [0; DIGEST_LEN],
            anchored: false,
            accepted_total: 0,
            accepted: Vec::new(),
        })
    }

    /// The bytes that are encrypted for `generation`, which replaces the state on disk: the
    /// guard's length, the guard, the state.
    fn frame(&self, generation: u64, state: &[u8]) -> Result<Zeroizing<Vec<u8>>, StoreError> {
        let guard = Zeroizing::new(
            serde_json::to_vec(&GuardDoc {
                format: GUARD_FORMAT.to_owned(),
                state_id: to_hex(&self.state_id),
                anchor_key_b64: encode_base64(self.anchor_key.as_ref()),
                generation,
                previous_sha256: to_hex(&self.digest),
                accepted_total: self.accepted_total,
                accepted: self.accepted.clone(),
            })
            .map_err(|_| StoreError::WriteFailed)?,
        );
        let length = u32::try_from(guard.len())
            .ok()
            .filter(|_| guard.len() <= MAX_GUARD_BYTES)
            .ok_or(StoreError::WriteFailed)?;
        let mut framed = Zeroizing::new(Vec::with_capacity(
            GUARD_LEN_BYTES + guard.len() + state.len(),
        ));
        framed.extend_from_slice(&length.to_be_bytes());
        framed.extend_from_slice(&guard);
        framed.extend_from_slice(state);
        Ok(framed)
    }

    /// Split decrypted layout version 2 bytes into the guard and the state document. `digest` is
    /// the SHA-256 of the file they came from.
    fn split(plaintext: &[u8], digest: [u8; DIGEST_LEN]) -> Result<(Self, &[u8]), StoreError> {
        let corrupt = StoreError::Corrupt;
        if plaintext.len() < GUARD_LEN_BYTES {
            return Err(corrupt);
        }
        let length = be_u32(plaintext, 0) as usize;
        let rest = &plaintext[GUARD_LEN_BYTES..];
        if length > MAX_GUARD_BYTES || length > rest.len() {
            return Err(corrupt);
        }
        let (guard, state) = rest.split_at(length);
        let doc: GuardDoc = serde_json::from_slice(guard).map_err(|_| corrupt)?;
        let mut anchor_key = Zeroizing::new([0u8; KEY_LEN]);
        let decoded = Zeroizing::new(decode_base64(&doc.anchor_key_b64).ok_or(corrupt)?);
        if doc.format != GUARD_FORMAT
            || decoded.len() != KEY_LEN
            || doc.generation == 0
            || doc.accepted.len() > MAX_ACCEPTED_RECORDS
        {
            return Err(corrupt);
        }
        anchor_key.copy_from_slice(&decoded);
        let lineage = Self {
            state_id: from_hex(&doc.state_id).ok_or(corrupt)?,
            anchor_key,
            generation: doc.generation,
            digest,
            previous: from_hex(&doc.previous_sha256).ok_or(corrupt)?,
            anchored: false,
            accepted_total: doc.accepted_total,
            accepted: doc.accepted.clone(),
        };
        Ok((lineage, state))
    }

    /// What the anchor's tag covers.
    fn anchor_aad(&self) -> Vec<u8> {
        [
            ROLE_ANCHOR,
            &self.state_id,
            &self.generation.to_be_bytes(),
            &self.digest,
        ]
        .concat()
    }

    /// The anchor file for the state on disk. The tag is the XChaCha20-Poly1305 tag of an empty
    /// message under the anchor key, with the anchor's fields as associated data.
    fn anchor(&self) -> Result<Vec<u8>, StoreError> {
        let nonce: [u8; NONCE_LEN] = random()?;
        let tag = encrypt(&self.anchor_key, &nonce, &self.anchor_aad(), b"")?;
        serde_json::to_vec(&AnchorDoc {
            format: ANCHOR_FORMAT.to_owned(),
            state_id: to_hex(&self.state_id),
            generation: self.generation,
            state_sha256: to_hex(&self.digest),
            nonce: to_hex(&nonce),
            tag: to_hex(&tag),
        })
        .map_err(|_| StoreError::WriteFailed)
    }

    /// Compare the state on disk with what is at the anchor path. `Ok(true)` means the state is
    /// the direct successor of the state the anchor records, as an interrupted save leaves it,
    /// and the anchor is due.
    fn check(&self, anchor: AnchorRead) -> Result<bool, StoreError> {
        let doc = match anchor {
            AnchorRead::Missing => return Err(StoreError::AnchorMissing),
            AnchorRead::Invalid => return Err(StoreError::AnchorInvalid),
            AnchorRead::Found(doc) => doc,
        };
        let invalid = StoreError::AnchorInvalid;
        let recorded = Self {
            state_id: from_hex(&doc.state_id).ok_or(invalid)?,
            anchor_key: self.anchor_key.clone(),
            generation: doc.generation,
            digest: from_hex(&doc.state_sha256).ok_or(invalid)?,
            previous: [0; DIGEST_LEN],
            anchored: true,
            accepted_total: 0,
            accepted: Vec::new(),
        };
        let nonce: [u8; NONCE_LEN] = from_hex(&doc.nonce).ok_or(invalid)?;
        let tag: [u8; TAG_LEN] = from_hex(&doc.tag).ok_or(invalid)?;
        // The state id is under the tag, so an anchor of other state fails here as well.
        if doc.format != ANCHOR_FORMAT
            || recorded.state_id != self.state_id
            || decrypt(&self.anchor_key, &nonce, &recorded.anchor_aad(), &tag).is_err()
        {
            return Err(invalid);
        }
        if recorded.generation > self.generation {
            Err(StoreError::Rollback)
        } else if recorded.generation == self.generation {
            if recorded.digest == self.digest {
                Ok(false)
            } else {
                Err(StoreError::Rollback)
            }
        } else if recorded.generation + 1 == self.generation {
            // One generation ahead is an interrupted save only if this file replaced exactly
            // the file the anchor records. Otherwise it comes from another line of saves.
            if self.previous == recorded.digest {
                Ok(true)
            } else {
                Err(StoreError::Rollback)
            }
        } else {
            Err(StoreError::AnchorBehind)
        }
    }

    fn view(&self) -> RollbackGuard {
        RollbackGuard {
            generation: self.generation,
            accepted_total: self.accepted_total,
            last_accepted: self.accepted.last().cloned(),
        }
    }
}

/// An exclusively locked private state directory. Dropping it releases the lock.
pub struct StateDir {
    path: PathBuf,
    lock: File,
    mode: Mode,
    /// Rollback anchor persistence backend (file outside `path`, or OS keyring).
    anchor_store: Arc<dyn AnchorStore>,
    /// The guard of the encrypted state on disk, once it was loaded or created.
    lineage: RefCell<Option<Lineage>>,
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
        Self::generate_layout(passphrase, VERSION)
    }

    /// Fresh keys for a file of layout `version`. Only [`VERSION`] is written outside tests.
    fn generate_layout(passphrase: Passphrase, version: u8) -> Result<Self, StoreError> {
        let params = KdfParams::DEFAULT;
        let salt: [u8; SALT_LEN] = random()?;
        let key_id: [u8; KEY_ID_LEN] = random()?;
        let wrap_nonce: [u8; NONCE_LEN] = random()?;
        let data_key = Zeroizing::new(random::<KEY_LEN>()?);
        let wrapping_key = derive_wrapping_key(&passphrase, params, &salt)?;
        let mut prefix = [0u8; WRAP_END];
        prefix[..8].copy_from_slice(&MAGIC);
        prefix[8] = version;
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
        if ![VERSION, UNANCHORED_VERSION].contains(&file[8]) || file[9] != KDF_ARGON2ID {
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

    /// The layout version of the file these keys came from.
    fn version(&self) -> u8 {
        self.prefix[8]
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

/// Open a regular (non-symlink) file and verify handle metadata to close symlink-swap TOCTOU.
fn open_regular(path: &Path, require_private: bool) -> Result<File, StoreError> {
    let link_meta = fs::symlink_metadata(path).map_err(|_| StoreError::Unreadable)?;
    if !link_meta.is_file() {
        return Err(StoreError::Unreadable);
    }
    let file = File::open(path).map_err(|_| StoreError::Unreadable)?;
    let fd_meta = file.metadata().map_err(|_| StoreError::Unreadable)?;
    if !fd_meta.is_file() {
        return Err(StoreError::Unreadable);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
        if link_meta.dev() != fd_meta.dev() || link_meta.ino() != fd_meta.ino() {
            return Err(StoreError::Unreadable);
        }
        if require_private && fd_meta.permissions().mode() & 0o077 != 0 {
            return Err(StoreError::Permissions);
        }
    }
    #[cfg(not(unix))]
    let _ = require_private;
    Ok(file)
}

fn read_bounded(path: &Path, limit: u64) -> Result<Zeroizing<Vec<u8>>, StoreError> {
    let file = open_regular(path, true)?;
    let mut bytes = Zeroizing::new(Vec::new());
    file.take(limit + 1)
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

/// Lexically normalize `.` and `..` components on an absolute path, and resolve the nearest
/// existing ancestor through `fs::canonicalize` so parent symlinks cannot hide containment.
fn resolve_path(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut cursor = normalized.as_path();
    loop {
        if cursor.exists()
            && let Ok(mut canonical) = fs::canonicalize(cursor)
        {
            for part in tail.into_iter().rev() {
                canonical.push(part);
            }
            return canonical;
        }
        let Some(name) = cursor.file_name() else {
            return normalized;
        };
        tail.push(name.to_os_string());
        let Some(parent) = cursor.parent() else {
            return normalized;
        };
        cursor = parent;
    }
}

/// The anchor file for a state directory: `custom`, or `<path>.anchor` beside the directory.
fn anchor_path(path: &Path, custom: Option<&Path>) -> Result<PathBuf, StoreError> {
    match custom {
        // An anchor inside the state directory would be rolled back together with it.
        // Refuse `..` components outright (preventing symlink + `..` pre-normalization
        // bypasses on POSIX filesystems), canonicalize existing ancestors, and return
        // the resolved canonical path rather than the raw caller string.
        Some(custom) => {
            if !custom.is_absolute()
                || custom
                    .components()
                    .any(|component| matches!(component, Component::ParentDir))
            {
                return Err(StoreError::InvalidPath);
            }
            let resolved_state = resolve_path(path);
            let resolved_anchor = resolve_path(custom);
            if resolved_anchor.starts_with(&resolved_state) || custom.starts_with(path) {
                return Err(StoreError::InvalidPath);
            }
            Ok(resolved_anchor)
        }
        None => {
            let mut name = path.file_name().ok_or(StoreError::InvalidPath)?.to_owned();
            name.push(ANCHOR_SUFFIX);
            Ok(path.with_file_name(name))
        }
    }
}

/// Rollback anchor stored in a private regular file outside the state directory.
pub struct FileAnchorStore {
    path: PathBuf,
}

impl FileAnchorStore {
    /// Construct a file-backed anchor store at `custom`, or `<state_dir>.anchor` beside it.
    pub fn for_state_dir(state_dir: &Path, custom: Option<&Path>) -> Result<Self, StoreError> {
        Ok(Self {
            path: anchor_path(state_dir, custom)?,
        })
    }
}

impl AnchorStore for FileAnchorStore {
    fn read_raw(&self) -> AnchorRaw {
        match fs::symlink_metadata(&self.path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return AnchorRaw::Missing;
            }
            Ok(metadata) if metadata.is_file() && is_private(&self.path) => {}
            _ => return AnchorRaw::Invalid,
        }
        match read_bounded(&self.path, MAX_ANCHOR_BYTES) {
            Ok(bytes) => AnchorRaw::Found(bytes.to_vec()),
            Err(_) => AnchorRaw::Invalid,
        }
    }

    fn write_raw(&self, bytes: &[u8]) -> Result<(), StoreError> {
        replace_file_atomic(&self.path, bytes)
    }

    fn kind(&self) -> &'static str {
        "file"
    }
}

fn read_anchor_from(store: &dyn AnchorStore) -> AnchorRead {
    match store.read_raw() {
        AnchorRaw::Missing => AnchorRead::Missing,
        AnchorRaw::Invalid => AnchorRead::Invalid,
        AnchorRaw::Found(bytes) => serde_json::from_slice(&bytes)
            .ok()
            .map_or(AnchorRead::Invalid, AnchorRead::Found),
    }
}

/// Refuse to start a new encrypted state where an anchor records saved state. An anchor of
/// generation 0 was left by a process that died before its first save and is replaced.
fn anchor_free(store: &dyn AnchorStore) -> Result<(), StoreError> {
    match read_anchor_from(store) {
        AnchorRead::Missing => Ok(()),
        AnchorRead::Found(doc) if doc.generation == 0 => Ok(()),
        _ => Err(StoreError::AnchorExists),
    }
}

/// Replace `target` atomically with `bytes` through a fresh unpredictable sibling temporary file
/// created exclusively (`create_new(true)`), and make the replacement durable.
fn replace_file_atomic(target: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    let parent = target.parent().ok_or(StoreError::WriteFailed)?;
    let name = target
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or(StoreError::WriteFailed)?;
    let suffix: [u8; 16] = random()?;
    let temp = parent.join(format!(".{name}.{}.tmp", to_hex(&suffix)));
    let write = || -> std::io::Result<()> {
        let mut file =
            private_options(OpenOptions::new().write(true).create_new(true)).open(&temp)?;
        if let Err(err) = file.write_all(bytes).and_then(|()| file.sync_all()) {
            drop(file);
            let _ = fs::remove_file(&temp);
            return Err(err);
        }
        drop(file);
        if let Err(err) = fs::rename(&temp, target) {
            let _ = fs::remove_file(&temp);
            return Err(err);
        }
        sync_dir(parent)
    };
    write().map_err(|_| StoreError::WriteFailed)
}

fn regular(path: &Path) -> Result<bool, StoreError> {
    match fs::symlink_metadata(path) {
        Err(_) => Ok(false),
        Ok(metadata) if metadata.is_file() => Ok(true),
        Ok(_) => Err(StoreError::InvalidPath),
    }
}

impl StateDir {
    fn lock_with_store(
        path: &Path,
        mode: Mode,
        anchor_store: Arc<dyn AnchorStore>,
    ) -> Result<Self, StoreError> {
        let lock_path = path.join(LOCK_FILE);
        let pre_meta = match fs::symlink_metadata(&lock_path) {
            Ok(meta) => {
                if !meta.is_file() {
                    return Err(StoreError::InvalidPath);
                }
                Some(meta)
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return Err(StoreError::WriteFailed),
        };
        let lock = private_options(OpenOptions::new().read(true).write(true).create(true))
            .truncate(false)
            .open(&lock_path)
            .map_err(|_| StoreError::WriteFailed)?;
        let fd_meta = lock.metadata().map_err(|_| StoreError::WriteFailed)?;
        if !fd_meta.is_file() {
            return Err(StoreError::InvalidPath);
        }
        #[cfg(unix)]
        if let Some(pre) = pre_meta {
            use std::os::unix::fs::MetadataExt as _;
            if pre.dev() != fd_meta.dev() || pre.ino() != fd_meta.ino() {
                return Err(StoreError::InvalidPath);
            }
        }
        #[cfg(not(unix))]
        let _ = pre_meta;
        match lock.try_lock() {
            Ok(()) => Ok(Self {
                path: path.to_path_buf(),
                lock,
                mode,
                anchor_store,
                lineage: RefCell::new(None),
            }),
            Err(TryLockError::WouldBlock) => Err(StoreError::Locked),
            Err(TryLockError::Error(_)) => Err(StoreError::LockUnavailable),
        }
    }

    fn default_anchor_store(
        path: &Path,
        anchor: Option<&Path>,
    ) -> Result<Arc<dyn AnchorStore>, StoreError> {
        Ok(Arc::new(FileAnchorStore::for_state_dir(path, anchor)?))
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
    /// [`Protection::Encrypted`] the new keys are derived here, before the directory is made, and
    /// the anchor file goes beside the directory as `<path>.anchor`.
    pub fn create(path: &Path, protection: Protection) -> Result<Self, StoreError> {
        Self::create_at(path, protection, None)
    }

    /// [`StateDir::create`] with the anchor file of encrypted state at `anchor`, an absolute path
    /// outside the directory whose parent exists. Every later open must name the same path.
    ///
    /// The anchor is written here at generation 0, before any state, so that a process that dies
    /// before or during its first save leaves nothing a later run refuses. An anchor file that
    /// already records saved state is refused with [`StoreError::AnchorExists`].
    pub fn create_at(
        path: &Path,
        protection: Protection,
        anchor: Option<&Path>,
    ) -> Result<Self, StoreError> {
        Self::check_path(path)?;
        let anchor_store = Self::default_anchor_store(path, anchor)?;
        Self::create_with_anchor(path, protection, anchor_store)
    }

    /// [`StateDir::create`] using an explicit [`AnchorStore`] (such as an OS keyring anchor).
    pub fn create_with_anchor(
        path: &Path,
        protection: Protection,
        anchor_store: Arc<dyn AnchorStore>,
    ) -> Result<Self, StoreError> {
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
                anchor_free(anchor_store.as_ref())?;
                Mode::Sealed(Box::new(Sealed::generate(passphrase)?))
            }
            Protection::InsecurePlaintext => Mode::Plain,
        };
        private_dir(path).map_err(|_| StoreError::WriteFailed)?;
        let dir = Self::lock_with_store(path, mode, anchor_store)?;
        // Another process may have won the lock first and written an identity.
        if held(path) {
            return Err(StoreError::Exists);
        }
        if matches!(dir.mode, Mode::Sealed(_)) {
            dir.begin_lineage()?;
        }
        Ok(dir)
    }

    /// Start the guard of new encrypted state: a new state id and anchor key, and the anchor
    /// at generation 0.
    fn begin_lineage(&self) -> Result<(), StoreError> {
        anchor_free(self.anchor_store.as_ref())?;
        let mut lineage = Lineage::fresh()?;
        self.write_anchor(&mut lineage)?;
        *self.lineage.borrow_mut() = Some(lineage);
        Ok(())
    }

    /// Write the anchor for the state on disk.
    fn write_anchor(&self, lineage: &mut Lineage) -> Result<(), StoreError> {
        self.anchor_store.write_raw(&lineage.anchor()?)?;
        lineage.anchored = true;
        Ok(())
    }

    /// Machine-readable kind of the anchor store (`"file"` or `"keyring"`).
    pub fn anchor_store_kind(&self) -> &'static str {
        self.anchor_store.kind()
    }

    /// Lock an existing private state directory.
    ///
    /// With [`Protection::Encrypted`] the data key is unwrapped here, and an unencrypted state
    /// file anywhere in the directory is refused with [`StoreError::PlaintextRefused`]. With
    /// [`Protection::InsecurePlaintext`] a directory holding encrypted state is refused with
    /// [`StoreError::EncryptedState`].
    pub fn open(path: &Path, protection: Protection) -> Result<Self, StoreError> {
        Self::open_at(path, protection, None)
    }

    /// [`StateDir::open`] with the anchor file of encrypted state at `anchor`, the path given
    /// when the directory was created. The anchor is read by [`StateDir::load`], not here.
    pub fn open_at(
        path: &Path,
        protection: Protection,
        anchor: Option<&Path>,
    ) -> Result<Self, StoreError> {
        Self::check_path(path)?;
        let anchor_store = Self::default_anchor_store(path, anchor)?;
        Self::open_with_anchor(path, protection, anchor_store)
    }

    /// [`StateDir::open`] using an explicit [`AnchorStore`] (such as an OS keyring anchor).
    pub fn open_with_anchor(
        path: &Path,
        protection: Protection,
        anchor_store: Arc<dyn AnchorStore>,
    ) -> Result<Self, StoreError> {
        // Validate path and directory before taking the lock, then re-validate under the lock so
        // concurrent migrations or permission changes cannot bypass checks.
        let _ = Self::existing(path)?;
        let dir = Self::lock_with_store(path, Mode::Plain, anchor_store)?;
        let present = Self::existing(path)?;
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

    /// The rollback guard of the encrypted state on disk, once it was loaded or saved. `None`
    /// for unencrypted state.
    pub fn rollback_guard(&self) -> Option<RollbackGuard> {
        self.lineage.borrow().as_ref().map(Lineage::view)
    }

    /// Read, decrypt if encrypted, and parse the state file.
    ///
    /// Encrypted state is also compared with its anchor file and refused when it is not the
    /// newest state saved here; see the module documentation for exactly what that covers. A
    /// state one generation ahead of its anchor, as an interrupted save leaves it, is accepted
    /// and the anchor is written.
    pub fn load(&self) -> Result<SavedState, StoreError> {
        match &self.mode {
            Mode::Plain => parse(&read_bounded(&self.path.join(PLAIN_FILE), MAX_STATE_BYTES)?),
            Mode::Sealed(sealed) => self.read_current(sealed, None),
        }
    }

    /// Read and decrypt the encrypted state file, split off its guard, and check it against the
    /// anchor file. Returns the state document and remembers the guard.
    fn read_current(
        &self,
        sealed: &Sealed,
        expected: Option<&SavedState>,
    ) -> Result<SavedState, StoreError> {
        let file = read_bounded(&self.path.join(SEALED_FILE), MAX_SEALED_BYTES)?;
        let plaintext = sealed.open(&file)?;
        if sealed.version() == UNANCHORED_VERSION {
            // State of another MLS engine is named as that first: accepting it would not help.
            parse(&plaintext)?.wipe();
            return Err(StoreError::Unanchored);
        }
        let (mut lineage, state) = Lineage::split(&plaintext, sha256(&file))?;
        let repair = lineage.check(read_anchor_from(self.anchor_store.as_ref()))?;
        // Fully validate the authenticated document before repairing an interrupted anchor write.
        let mut saved = parse(state)?;
        if expected.is_some_and(|other| other != &saved) {
            saved.wipe();
            return Err(StoreError::Conflict);
        }
        if repair && let Err(error) = self.write_anchor(&mut lineage) {
            saved.wipe();
            return Err(error);
        }
        lineage.anchored = true;
        *self.lineage.borrow_mut() = Some(lineage);
        Ok(saved)
    }

    /// Replace `name` atomically with `bytes` and make the replacement durable.
    fn replace(&self, name: &str, bytes: &[u8]) -> Result<(), StoreError> {
        replace_file_atomic(&self.path.join(name), bytes)
    }

    /// Replace the state file atomically and make the replacement durable.
    ///
    /// The new content is written to a temporary file and synced before it is renamed over the old
    /// file, and the directory is synced after. A process that dies at any point leaves either the
    /// previous state or the new state on disk. Encrypted state gets a fresh nonce on every save.
    ///
    /// Encrypted state is written one generation above the state on disk, and then the anchor
    /// is replaced the same way to record it. The save has succeeded only when both are
    /// written. A directory that was opened and not yet loaded is checked against its anchor
    /// first, so a save never builds on state that [`StateDir::load`] would refuse.
    pub fn save(&self, state: &SavedState) -> Result<(), StoreError> {
        let bytes = Zeroizing::new(serde_json::to_vec(state).map_err(|_| StoreError::WriteFailed)?);
        if bytes.len() as u64 > MAX_STATE_BYTES {
            return Err(StoreError::TooLarge);
        }
        let sealed = match &self.mode {
            Mode::Plain => return self.replace(PLAIN_FILE, &bytes),
            Mode::Sealed(sealed) => sealed,
        };
        if self.lineage.borrow().is_none() {
            self.read_current(sealed, None)?.wipe();
        }
        let mut slot = self.lineage.borrow_mut();
        let lineage = slot.as_mut().ok_or(StoreError::WriteFailed)?;
        // An earlier save wrote its state and failed to write its anchor. Finish it first, so
        // the anchor is never more than one generation behind.
        if !lineage.anchored {
            self.write_anchor(lineage)?;
        }
        let generation = lineage
            .generation
            .checked_add(1)
            .ok_or(StoreError::WriteFailed)?;
        let file = sealed.seal(&lineage.frame(generation, &bytes)?)?;
        self.replace(SEALED_FILE, &file)?;
        lineage.generation = generation;
        lineage.previous = lineage.digest;
        lineage.digest = sha256(&file);
        lineage.anchored = false;
        self.write_anchor(lineage)
    }

    /// Re-encrypt the state under a new random data key, a new salt, and a new key id, wrapped
    /// under `new_passphrase` or, when it is `None`, under the current passphrase.
    ///
    /// The state is decrypted and checked first, against its anchor too, then written in one
    /// atomic replace as the next generation. The state id and the anchor key stay, so the anchor
    /// keeps matching. Files already copied elsewhere keep the old key and the old passphrase.
    /// If saving fails, the previous in-memory mode is restored.
    pub fn rekey(&mut self, new_passphrase: Option<Passphrase>) -> Result<(), StoreError> {
        let Mode::Sealed(sealed) = &self.mode else {
            return Err(StoreError::PlaintextRefused);
        };
        let mut state = self.load()?;
        let before_gen = self.lineage.borrow().as_ref().map(|l| l.generation);
        let passphrase = new_passphrase.unwrap_or_else(|| sealed.passphrase.clone());
        let next_mode = Mode::Sealed(Box::new(Sealed::generate(passphrase)?));
        let previous_mode = std::mem::replace(&mut self.mode, next_mode);
        let saved = self.save(&state);
        state.wipe();
        // Only revert `self.mode` when `state.sealed` was not yet replaced on disk.
        // If `replace(SEALED_FILE, ...)` succeeded and only `write_anchor` failed,
        // `state.sealed` on disk is already sealed under `next_mode`, so keeping
        // `next_mode` prevents decrypt failures or reverting the rotation on retry.
        let replaced_on_disk = self.lineage.borrow().as_ref().map(|l| l.generation) != before_gen;
        if saved.is_err() && !replaced_on_disk {
            self.mode = previous_mode;
        }
        saved
    }

    /// Encrypt the unencrypted state of an existing directory under `passphrase`.
    ///
    /// The encrypted file is written and synced before the unencrypted file is removed, so a
    /// process that dies in between leaves both; running this again checks that they hold the
    /// same state and removes the unencrypted one. Removing a file does not erase its blocks.
    pub fn migrate(path: &Path, passphrase: Passphrase) -> Result<Migration, StoreError> {
        Self::migrate_at(path, passphrase, None)
    }

    /// [`StateDir::migrate`] with the anchor file of the encrypted state at `anchor`.
    pub fn migrate_at(
        path: &Path,
        passphrase: Passphrase,
        anchor: Option<&Path>,
    ) -> Result<Migration, StoreError> {
        Self::check_path(path)?;
        let anchor_store = Self::default_anchor_store(path, anchor)?;
        Self::migrate_with_anchor(path, passphrase, anchor_store)
    }

    /// [`StateDir::migrate`] using an explicit [`AnchorStore`].
    pub fn migrate_with_anchor(
        path: &Path,
        passphrase: Passphrase,
        anchor_store: Arc<dyn AnchorStore>,
    ) -> Result<Migration, StoreError> {
        let _ = Self::existing(path)?;
        let mut dir = Self::lock_with_store(path, Mode::Plain, anchor_store)?;
        let present = Self::existing(path)?;
        let plain_path = path.join(PLAIN_FILE);
        let outcome = if present.sealed {
            let file = read_bounded(&path.join(SEALED_FILE), MAX_SEALED_BYTES)?;
            let sealed = Sealed::unwrap(passphrase, &file)?;
            if !present.plain {
                dir.read_current(&sealed, None)?.wipe();
                return Ok(Migration::AlreadyEncrypted);
            }
            // An interrupted migration may have left both copies. An incompatible or
            // different plaintext companion must leave even a repairable anchor untouched.
            let mut plain_state = parse(&read_bounded(&plain_path, MAX_STATE_BYTES)?)?;
            let checked = dir.read_current(&sealed, Some(&plain_state));
            plain_state.wipe();
            checked?.wipe();
            Migration::Completed
        } else {
            let mut state = parse(&read_bounded(&plain_path, MAX_STATE_BYTES)?)?;
            let started = anchor_free(dir.anchor_store.as_ref())
                .and_then(|()| Sealed::generate(passphrase))
                .and_then(|sealed| {
                    dir.mode = Mode::Sealed(Box::new(sealed));
                    dir.begin_lineage()
                });
            let saved = started.and_then(|()| dir.save(&state));
            state.wipe();
            saved?;
            Migration::Migrated
        };
        fs::remove_file(&plain_path).map_err(|_| StoreError::WriteFailed)?;
        sync_dir(path).map_err(|_| StoreError::WriteFailed)?;
        Ok(outcome)
    }

    /// Accept the encrypted state on disk as current although its anchor does not vouch for it:
    /// the deliberate step after restoring a state directory from a backup, after losing the
    /// anchor, or for state saved before rollback detection. Never called implicitly.
    pub fn accept(
        path: &Path,
        passphrase: Passphrase,
        anchor: Option<&Path>,
        at: &str,
    ) -> Result<Acceptance, StoreError> {
        Self::check_path(path)?;
        let anchor_store = Self::default_anchor_store(path, anchor)?;
        Self::accept_with_anchor(path, passphrase, anchor_store, at)
    }

    /// [`StateDir::accept`] using an explicit [`AnchorStore`].
    pub fn accept_with_anchor(
        path: &Path,
        passphrase: Passphrase,
        anchor_store: Arc<dyn AnchorStore>,
        at: &str,
    ) -> Result<Acceptance, StoreError> {
        let _ = Self::existing(path)?;
        let mut dir = Self::lock_with_store(path, Mode::Plain, anchor_store)?;
        let present = Self::existing(path)?;
        if present.plain {
            return Err(StoreError::PlaintextRefused);
        }
        let file = read_bounded(&path.join(SEALED_FILE), MAX_SEALED_BYTES)?;
        let sealed = Sealed::unwrap(passphrase.clone(), &file)?;
        let plaintext = sealed.open(&file)?;
        let mut lineage = Lineage::fresh()?;
        let (reason, mut state) = if sealed.version() == UNANCHORED_VERSION {
            let state = parse(&plaintext)?;
            // The earlier layout cannot hold a guard, so the state moves to new keys.
            dir.mode = Mode::Sealed(Box::new(Sealed::generate(passphrase)?));
            (StoreError::Unanchored, state)
        } else {
            let (mut found, state) = Lineage::split(&plaintext, sha256(&file))?;
            let mut saved = parse(state)?;
            let reason = match found.check(read_anchor_from(dir.anchor_store.as_ref())) {
                Ok(due) => {
                    saved.wipe();
                    if due {
                        dir.write_anchor(&mut found)?;
                    }
                    return Ok(Acceptance::NotNeeded);
                }
                Err(reason) => reason,
            };
            lineage.generation = found.generation;
            lineage.accepted_total = found.accepted_total;
            lineage.accepted = std::mem::take(&mut found.accepted);
            dir.mode = Mode::Sealed(Box::new(sealed));
            (reason, saved)
        };
        if lineage.accepted.len() == MAX_ACCEPTED_RECORDS {
            lineage.accepted.remove(0);
        }
        lineage.accepted.push(AcceptedRestore {
            at: at.to_owned(),
            reason: reason.code().to_owned(),
            generation: lineage.generation,
        });
        lineage.accepted_total = lineage.accepted_total.saturating_add(1);
        // The anchor on disk is the one being replaced: there is no earlier save to finish.
        lineage.anchored = true;
        let accepted_total = lineage.accepted_total;
        *dir.lineage.borrow_mut() = Some(lineage);
        let saved = dir.save(&state);
        state.wipe();
        saved?;
        Ok(Acceptance::Accepted {
            reason,
            generation: dir.rollback_guard().map_or(0, |guard| guard.generation),
            accepted_total,
        })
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
            petnames: Vec::new(),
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

    /// The default anchor file of a state directory.
    fn anchor_of(path: &Path) -> PathBuf {
        anchor_path(path, None).expect("anchor path")
    }

    fn anchor_doc(path: &Path) -> serde_json::Value {
        serde_json::from_slice(&fs::read(anchor_of(path)).expect("anchor")).expect("anchor json")
    }

    fn load(path: &Path) -> Result<SavedState, StoreError> {
        StateDir::open(path, encrypted()).and_then(|dir| dir.load())
    }

    /// Save a state whose cursor is `cursor` through a newly opened directory.
    fn save_cursor(path: &Path, cursor: u64) {
        let dir = StateDir::open(path, encrypted()).expect("open");
        let mut state = dir.load().expect("load");
        state.cursor = cursor;
        dir.save(&state).expect("save");
    }

    fn accept(path: &Path) -> Result<Acceptance, StoreError> {
        StateDir::accept(path, passphrase(PASSPHRASE), None, "2026-12-05T00:00:00Z")
    }

    /// A private directory holding `state` as an encrypted file of the layout before the
    /// rollback guard, as the previous build wrote it.
    fn unanchored_dir(root: &Path, state: &serde_json::Value) -> (PathBuf, PathBuf) {
        let path = root.join("earlier");
        private_dir(&path).expect("dir");
        let sealed =
            Sealed::generate_layout(passphrase(PASSPHRASE), UNANCHORED_VERSION).expect("keys");
        let file = path.join(SEALED_FILE);
        write_private(
            &file,
            &sealed.seal(state.to_string().as_bytes()).expect("seal"),
        );
        (path, file)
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
            // A stale temporary file from a dead process is ignored, not trusted, and our random
            // per-save temp file leaves no leftover temp file behind after rename.
            for temp in [PLAIN_TEMP, SEALED_TEMP] {
                fs::write(path.join(temp), b"partial").expect("stale temp");
            }
            reopened.save(&changed).expect("save again");
            assert_eq!(reopened.load().expect("load").cursor, 9);
            let random_temps: Vec<_> = fs::read_dir(&path)
                .expect("read_dir")
                .filter_map(|e| e.ok())
                .filter(|e| e.file_name().to_string_lossy().starts_with('.'))
                .collect();
            assert!(random_temps.is_empty());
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
        for older_engine in [
            "openmls 0.9.2; openmls_libcrux_crypto 0.4.0",
            "openmls 0.10.0-rc.3; openmls_libcrux_crypto 0.5.0-rc.3",
        ] {
            let mut engine = sample();
            engine.mls_engine = older_engine.to_owned();
            fs::write(&file, serde_json::to_vec(&engine).expect("json")).expect("write");
            assert_eq!(dir.load().err(), Some(StoreError::Incompatible));
        }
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
        // The ciphertext holds the guard's length, the guard, and the state document.
        let opened = Sealed::unwrap(passphrase(PASSPHRASE), &first)
            .and_then(|sealed| sealed.open(&first))
            .expect("decrypt");
        let guard_len = be_u32(&opened, 0) as usize;
        assert!(guard_len > 0);
        assert_eq!(
            first.len(),
            HEADER_LEN + GUARD_LEN_BYTES + guard_len + json_len + TAG_LEN
        );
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
        fs::copy(anchor_of(&path), anchor_of(&differing)).expect("copy anchor");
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
    fn rejected_migration_preserves_a_repairable_anchor_and_both_documents() {
        let root = tempfile::tempdir().expect("tempdir");
        let (path, file) = sealed_dir(root.path());
        let anchor_path = anchor_of(&path);
        let old_anchor = fs::read(&anchor_path).unwrap();
        let mut current = sample();
        current.cursor = 1;
        StateDir::open(&path, encrypted())
            .unwrap()
            .save(&current)
            .unwrap();
        let sealed = fs::read(&file).unwrap();
        fs::write(&anchor_path, &old_anchor).unwrap();
        let plain_path = path.join(PLAIN_FILE);
        let mut earlier = sample();
        earlier.mls_engine = "openmls 0.10.0-rc.1; openmls_libcrux_crypto 0.5.0-rc.1".into();
        for (other, error) in [
            (earlier, StoreError::Incompatible),
            (sample(), StoreError::Conflict),
        ] {
            let bytes = serde_json::to_vec(&other).unwrap();
            write_private(&plain_path, &bytes);
            assert_eq!(StateDir::migrate(&path, passphrase(PASSPHRASE)), Err(error));
            assert_eq!(fs::read(&plain_path).unwrap(), bytes);
            assert_eq!(fs::read(&file).unwrap(), sealed);
            assert_eq!(fs::read(&anchor_path).unwrap(), old_anchor);
            fs::remove_file(&plain_path).unwrap();
        }
        write_private(&plain_path, &serde_json::to_vec(&current).unwrap());
        assert_eq!(
            StateDir::migrate(&path, passphrase(PASSPHRASE)),
            Ok(Migration::Completed)
        );
        assert_ne!(fs::read(&anchor_path).unwrap(), old_anchor);
        assert!(!plain_path.exists());
        assert_eq!(fs::read(file).unwrap(), sealed);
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
        // An old copy still decrypts with the old passphrase: copies are not reached. It is no
        // longer accepted as this directory's state, because the anchor has moved on.
        fs::write(&file, &before).expect("restore old copy");
        let old = StateDir::open(&path, encrypted()).expect("old passphrase unwraps");
        assert_eq!(old.load().err(), Some(StoreError::Rollback));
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
            StoreError::Rollback,
            StoreError::AnchorMissing,
            StoreError::AnchorInvalid,
            StoreError::AnchorBehind,
            StoreError::Unanchored,
            StoreError::AnchorExists,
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

    #[test]
    fn an_older_state_file_is_refused_and_nothing_is_changed() {
        let root = tempfile::tempdir().expect("tempdir");
        let (path, file) = sealed_dir(root.path());
        let first = fs::read(&file).expect("read");
        assert_eq!(anchor_doc(&path)["generation"], 1);
        assert_eq!(anchor_doc(&path)["state_sha256"], to_hex(&sha256(&first)));
        save_cursor(&path, 2);
        save_cursor(&path, 3);
        let newest = fs::read(&file).expect("read");
        let anchor = fs::read(anchor_of(&path)).expect("anchor");
        assert_eq!(anchor_doc(&path)["generation"], 3);

        // The first file put back: it still decrypts, and it is refused by every entry point.
        fs::write(&file, &first).expect("roll back");
        let mut dir = StateDir::open(&path, encrypted()).expect("keys still unwrap");
        assert_eq!(dir.load().err(), Some(StoreError::Rollback));
        assert_eq!(dir.rollback_guard(), None);
        // A save on a directory that was opened and never loaded checks first.
        assert_eq!(dir.save(&sample()).err(), Some(StoreError::Rollback));
        assert_eq!(dir.rekey(None).err(), Some(StoreError::Rollback));
        drop(dir);
        assert_eq!(
            StateDir::migrate(&path, passphrase(PASSPHRASE)).err(),
            Some(StoreError::Rollback)
        );
        assert_eq!(fs::read(&file).expect("read"), first);
        assert_eq!(fs::read(anchor_of(&path)).expect("anchor"), anchor);

        // The newest file put back is accepted again.
        fs::write(&file, &newest).expect("put back");
        let dir = StateDir::open(&path, encrypted()).expect("open");
        assert_eq!(dir.load().expect("load").cursor, 3);
        let guard = dir.rollback_guard().expect("guard");
        assert_eq!((guard.generation, guard.accepted_total), (3, 0));
        assert_eq!(guard.last_accepted, None);
        assert_eq!(fs::read(anchor_of(&path)).expect("anchor"), anchor);
    }

    #[test]
    fn a_missing_anchor_is_refused_and_never_recreated_silently() {
        let root = tempfile::tempdir().expect("tempdir");
        let (path, file) = sealed_dir(root.path());
        let state = fs::read(&file).expect("read");
        fs::remove_file(anchor_of(&path)).expect("remove anchor");
        let dir = StateDir::open(&path, encrypted()).expect("open");
        assert_eq!(dir.load().err(), Some(StoreError::AnchorMissing));
        assert_eq!(dir.save(&sample()).err(), Some(StoreError::AnchorMissing));
        drop(dir);
        assert!(!anchor_of(&path).exists());
        assert_eq!(fs::read(&file).expect("read"), state);
        // The anchor file is the only thing outside the directory.
        let mut beside: Vec<_> = fs::read_dir(root.path())
            .expect("read dir")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        beside.sort();
        assert_eq!(beside, ["state"]);
    }

    #[test]
    fn an_altered_forged_or_foreign_anchor_is_refused() {
        let root = tempfile::tempdir().expect("tempdir");
        let (path, file) = sealed_dir(root.path());
        save_cursor(&path, 2);
        let anchor = anchor_of(&path);
        let good = fs::read(&anchor).expect("anchor");
        let doc = anchor_doc(&path);
        let state = fs::read(&file).expect("read");
        let invalid = |bytes: &[u8]| {
            fs::write(&anchor, bytes).expect("write anchor");
            assert_eq!(
                load(&path).err(),
                Some(StoreError::AnchorInvalid),
                "{}",
                String::from_utf8_lossy(bytes)
            );
        };
        // Each field changed on its own. A lower generation with the old tag is a forgery, not a
        // rollback: the tag covers the generation and the digest.
        for (field, value) in [
            ("generation", serde_json::json!(1)),
            ("generation", serde_json::json!(3)),
            ("state_sha256", serde_json::json!(to_hex(&[7; DIGEST_LEN]))),
            ("state_id", serde_json::json!(to_hex(&[7; STATE_ID_LEN]))),
            ("nonce", serde_json::json!(to_hex(&[7; NONCE_LEN]))),
            ("tag", serde_json::json!(to_hex(&[7; TAG_LEN]))),
            ("tag", serde_json::json!("00")),
            ("nonce", serde_json::json!("zz")),
            ("state_sha256", serde_json::json!("AB")),
            ("state_id", serde_json::json!(7)),
            ("format", serde_json::json!("agentciv-mls-anchor/9")),
            ("surprise", serde_json::json!(true)),
        ] {
            let mut changed = doc.clone();
            changed[field] = value;
            invalid(changed.to_string().as_bytes());
        }
        invalid(b"");
        invalid(b"{not json");
        invalid(&vec![b' '; MAX_ANCHOR_BYTES as usize + 1]);
        // An anchor of other state, even under the same passphrase.
        let other = root.path().join("other");
        StateDir::create(&other, encrypted())
            .and_then(|dir| dir.save(&sample()))
            .expect("other state");
        invalid(&fs::read(anchor_of(&other)).expect("other anchor"));
        // Another identity's state under the same passphrase, swapped into this directory.
        fs::write(&anchor, &good).expect("restore anchor");
        fs::copy(other.join(SEALED_FILE), &file).expect("swap state");
        assert_eq!(load(&path).err(), Some(StoreError::AnchorInvalid));
        fs::write(&file, &state).expect("restore state");
        // Something other than a regular file at the anchor path.
        fs::remove_file(&anchor).expect("remove");
        fs::create_dir(&anchor).expect("mkdir");
        assert_eq!(load(&path).err(), Some(StoreError::AnchorInvalid));
        fs::remove_dir(&anchor).expect("rmdir");
        write_private(&anchor, &good);
        assert_eq!(load(&path).expect("load").cursor, 2);
        assert_eq!(fs::read(&file).expect("read"), state);
    }

    #[cfg(unix)]
    #[test]
    fn an_anchor_others_can_reach_or_a_link_is_refused() {
        use std::os::unix::fs::PermissionsExt as _;
        let root = tempfile::tempdir().expect("tempdir");
        let (path, _) = sealed_dir(root.path());
        let anchor = anchor_of(&path);
        assert_eq!(
            fs::metadata(&anchor)
                .expect("metadata")
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        fs::set_permissions(&anchor, fs::Permissions::from_mode(0o644)).expect("chmod");
        assert_eq!(load(&path).err(), Some(StoreError::AnchorInvalid));
        fs::set_permissions(&anchor, fs::Permissions::from_mode(0o600)).expect("chmod");
        assert!(load(&path).is_ok());
        let moved = root.path().join("moved");
        fs::rename(&anchor, &moved).expect("move");
        std::os::unix::fs::symlink(&moved, &anchor).expect("symlink");
        assert_eq!(load(&path).err(), Some(StoreError::AnchorInvalid));
    }

    #[test]
    fn an_anchor_replaced_with_an_earlier_one_is_refused_unless_one_save_explains_it() {
        let root = tempfile::tempdir().expect("tempdir");
        let (path, file) = sealed_dir(root.path());
        let anchor = anchor_of(&path);
        let anchor_1 = fs::read(&anchor).expect("anchor");
        save_cursor(&path, 2);
        let state_2 = fs::read(&file).expect("read");
        let anchor_2 = fs::read(&anchor).expect("anchor");
        save_cursor(&path, 3);
        let state_3 = fs::read(&file).expect("read");

        // Two generations behind: no interrupted save leaves that.
        fs::write(&anchor, &anchor_1).expect("old anchor");
        assert_eq!(load(&path).err(), Some(StoreError::AnchorBehind));
        assert_eq!(fs::read(&anchor).expect("anchor"), anchor_1);
        assert_eq!(fs::read(&file).expect("read"), state_3);

        // An old state with the anchor of its own moment is the stated limit: both files were
        // put back consistently, and nothing local can tell.
        fs::write(&file, &state_2).expect("old state");
        fs::write(&anchor, &anchor_2).expect("its anchor");
        assert_eq!(load(&path).expect("undetected").cursor, 2);

        // One generation behind is what a save interrupted before its anchor leaves. It is
        // accepted, and the anchor is brought up to date, which closes it again.
        fs::write(&file, &state_3).expect("newest state");
        assert_eq!(load(&path).expect("interrupted save").cursor, 3);
        assert_eq!(anchor_doc(&path)["generation"], 3);
        fs::write(&file, &state_2).expect("old state");
        assert_eq!(load(&path).err(), Some(StoreError::Rollback));
    }

    #[test]
    fn a_process_that_dies_at_any_point_of_a_save_is_never_refused_afterwards() {
        let root = tempfile::tempdir().expect("tempdir");
        let path = root.path().join("state");
        let anchor = anchor_of(&path);
        let file = path.join(SEALED_FILE);

        // Died after create wrote the anchor and before the first save: nothing holds an
        // identity, so init runs again and replaces the anchor of generation 0.
        drop(StateDir::create(&path, encrypted()).expect("create"));
        assert_eq!(anchor_doc(&path)["generation"], 0);
        let anchor_0 = fs::read(&anchor).expect("anchor");
        let dir = StateDir::create(&path, encrypted()).expect("create again");
        assert_ne!(fs::read(&anchor).expect("anchor"), anchor_0);
        let anchor_0 = fs::read(&anchor).expect("anchor");

        // Died during the first save, after the state and before the anchor.
        dir.save(&sample()).expect("save");
        drop(dir);
        let state_1 = fs::read(&file).expect("read");
        let anchor_1 = fs::read(&anchor).expect("anchor");
        fs::write(&anchor, &anchor_0).expect("anchor not yet written");
        assert_eq!(load(&path), Ok(sample()));
        assert_eq!(anchor_doc(&path)["generation"], 1);

        // Died before the state was replaced, leaving stale temporary files: nothing moved,
        // and unpredictable per-save temp files never touch or collide with pre-existing `.tmp`
        // entries in a shared parent directory.
        fs::write(path.join(SEALED_TEMP), b"partial").expect("stale temp");
        let mut anchor_temp = anchor.clone().into_os_string();
        anchor_temp.push(".tmp");
        fs::write(&anchor_temp, b"partial").expect("stale temp");
        assert_eq!(load(&path), Ok(sample()));

        // Died during a later save, after the state and before the anchor. The stale files are
        // neither trusted nor blindly removed by a predictable temp path.
        save_cursor(&path, 2);
        assert!(Path::new(&anchor_temp).exists());
        let state_2 = fs::read(&file).expect("read");
        let anchor_2 = fs::read(&anchor).expect("anchor");
        save_cursor(&path, 3);
        let state_3 = fs::read(&file).expect("read");
        fs::write(&anchor, &anchor_2).expect("anchor not yet written");
        assert_eq!(load(&path).expect("load").cursor, 3);
        assert_eq!(anchor_doc(&path)["generation"], 3);

        // The interrupted save is the only one that can be undone, and only until the next
        // load: the state from before it, with the anchor that never moved, is what the disk
        // held a moment earlier. A save that returned cannot be undone this way.
        fs::write(&file, &state_2).expect("state before the interrupted save");
        assert_eq!(load(&path).err(), Some(StoreError::Rollback));
        fs::write(&anchor, &anchor_1).expect("anchor before the last completed save");
        fs::write(&file, &state_1).expect("state before the last completed save");
        save_cursor(&path, 9);
        // That consistent pair is the stated limit: state and anchor were put back together,
        // and the save went through. From there on the files of the line that was replaced are
        // refused again: the one with the same generation as the new state, and the one a
        // generation ahead, which is not the successor of the file the anchor records.
        assert_eq!(anchor_doc(&path)["generation"], 2);
        let state_2b = fs::read(&file).expect("read");
        for other_line in [&state_2, &state_3] {
            fs::write(&file, other_line).expect("a file of the replaced line");
            assert_eq!(load(&path).err(), Some(StoreError::Rollback));
        }
        fs::write(&file, &state_2b).expect("the current state");
        save_cursor(&path, 3);

        // Died during a rekey, after the state and before the anchor: the anchor key does not
        // change with the data key, so the anchor from before still verifies.
        let before = fs::read(&anchor).expect("anchor");
        let new = passphrase(b"an entirely new passphrase");
        StateDir::open(&path, encrypted())
            .and_then(|mut dir| dir.rekey(Some(new.clone())))
            .expect("rekey");
        fs::write(&anchor, &before).expect("anchor not yet written");
        let dir = StateDir::open(&path, Protection::Encrypted(new)).expect("open");
        assert_eq!(dir.load().expect("load").cursor, 3);
        assert_eq!(dir.rollback_guard().expect("guard").generation, 4);
    }

    #[test]
    fn a_save_whose_anchor_could_not_be_written_is_finished_before_the_next_one() {
        use crate::custody::{
            ANCHOR_SERVICE, KeyringAnchorStore, MemorySecretBackend, SecretBackend,
        };
        let root = tempfile::tempdir().expect("tempdir");
        let path = root.path().join("state");
        let file = path.join(SEALED_FILE);
        let backend = Arc::new(MemorySecretBackend::new());
        let store: Arc<dyn AnchorStore> = Arc::new(
            KeyringAnchorStore::new(
                Arc::clone(&backend) as Arc<dyn SecretBackend>,
                "alice-anchor",
            )
            .expect("store"),
        );
        let dir =
            StateDir::create_with_anchor(&path, encrypted(), Arc::clone(&store)).expect("create");
        dir.save(&sample()).expect("save");
        drop(dir);

        let anchor_gen = || -> u64 {
            let bytes = backend
                .get_secret(ANCHOR_SERVICE, "alice-anchor")
                .expect("get")
                .expect("present");
            serde_json::from_slice::<serde_json::Value>(&bytes).expect("json")["generation"]
                .as_u64()
                .expect("u64")
        };

        let dir = StateDir::open_with_anchor(&path, encrypted(), Arc::clone(&store)).expect("open");
        let mut state = dir.load().expect("load");
        // Make anchor persistence fail cleanly.
        backend.set_unavailable(true);
        state.cursor = 2;
        assert_eq!(dir.save(&state).err(), Some(StoreError::WriteFailed));
        let written = fs::read(&file).expect("read");
        backend.set_unavailable(false);
        assert_eq!(anchor_gen(), 1);
        // The state moved and the anchor did not. Another save does not widen the gap: it
        // refuses before it writes any state.
        backend.set_unavailable(true);
        state.cursor = 3;
        assert_eq!(dir.save(&state).err(), Some(StoreError::WriteFailed));
        assert_eq!(fs::read(&file).expect("read"), written);
        // Once the anchor can be written, the earlier save is finished first.
        backend.set_unavailable(false);
        dir.save(&state).expect("save");
        assert_eq!(anchor_gen(), 3);
        drop(dir);
        let reopened =
            StateDir::open_with_anchor(&path, encrypted(), Arc::clone(&store)).expect("open");
        assert_eq!(reopened.load().expect("load").cursor, 3);
        drop(reopened);

        // The same failure on a load that has an interrupted save to finish.
        let anchor_3 = backend
            .get_secret(ANCHOR_SERVICE, "alice-anchor")
            .expect("get")
            .expect("present");
        let dir = StateDir::open_with_anchor(&path, encrypted(), Arc::clone(&store)).expect("open");
        let mut s4 = dir.load().expect("load");
        s4.cursor = 4;
        dir.save(&s4).expect("save 4");
        drop(dir);
        backend
            .set_secret(ANCHOR_SERVICE, "alice-anchor", &anchor_3)
            .expect("rewind anchor");
        backend.set_unavailable(true);
        assert_eq!(
            StateDir::open_with_anchor(&path, encrypted(), Arc::clone(&store))
                .and_then(|d| d.load())
                .err(),
            Some(StoreError::AnchorInvalid)
        );
        assert_eq!(
            StateDir::accept_with_anchor(
                &path,
                passphrase(PASSPHRASE),
                Arc::clone(&store),
                "2026-12-06T00:00:00Z"
            )
            .err(),
            Some(StoreError::WriteFailed)
        );
        backend.set_unavailable(false);
        // The interrupted accept wrote a new state_id before failing to update the anchor,
        // so load refuses until accept is run again to finish updating the anchor.
        assert_eq!(
            StateDir::open_with_anchor(&path, encrypted(), Arc::clone(&store))
                .and_then(|d| d.load())
                .err(),
            Some(StoreError::AnchorInvalid)
        );
        StateDir::accept_with_anchor(
            &path,
            passphrase(PASSPHRASE),
            Arc::clone(&store),
            "2026-12-06T00:00:01Z",
        )
        .expect("finish interrupted accept");
        let final_dir =
            StateDir::open_with_anchor(&path, encrypted(), Arc::clone(&store)).expect("open");
        assert_eq!(final_dir.load().expect("load").cursor, 4);
    }

    #[test]
    fn anchor_path_traversal_and_failed_rekey_are_handled_safely() {
        let root = tempfile::tempdir().expect("tempdir");
        let state = root.path().join("state");
        // Relative traversal back inside state directory must be refused.
        let tricky = state.join("..").join("state").join("inside.anchor");
        assert_eq!(
            StateDir::create_at(&state, encrypted(), Some(&tricky)).err(),
            Some(StoreError::InvalidPath)
        );

        // A failed rekey restores the previous encryption mode in memory.
        use crate::custody::{KeyringAnchorStore, MemorySecretBackend, SecretBackend};
        let backend = Arc::new(MemorySecretBackend::new());
        let store: Arc<dyn AnchorStore> = Arc::new(
            KeyringAnchorStore::new(Arc::clone(&backend) as Arc<dyn SecretBackend>, "rekey-test")
                .expect("store"),
        );
        let mut dir =
            StateDir::create_with_anchor(&state, encrypted(), Arc::clone(&store)).expect("create");
        dir.save(&sample()).expect("save");
        backend.set_unavailable(true);
        assert_eq!(dir.rekey(None).err(), Some(StoreError::AnchorInvalid));
        backend.set_unavailable(false);
        assert_eq!(
            dir.load().expect("still opens with original mode"),
            sample()
        );
    }

    #[test]
    fn accepting_a_restored_state_is_explicit_recorded_and_ends_every_earlier_copy() {
        let root = tempfile::tempdir().expect("tempdir");
        let (path, file) = sealed_dir(root.path());
        let anchor = anchor_of(&path);
        let state_1 = fs::read(&file).expect("read");
        save_cursor(&path, 2);
        let state_2 = fs::read(&file).expect("read");
        let anchor_2 = fs::read(&anchor).expect("anchor");

        // Nothing to accept: nothing is recorded and nothing is written.
        assert_eq!(accept(&path), Ok(Acceptance::NotNeeded));
        assert_eq!(fs::read(&file).expect("read"), state_2);
        assert_eq!(fs::read(&anchor).expect("anchor"), anchor_2);
        // It needs the passphrase and the lock like any other use of the state.
        assert_eq!(
            StateDir::accept(&path, passphrase(b"not the passphrase at all"), None, "now").err(),
            Some(StoreError::DecryptFailed)
        );
        let held = StateDir::open(&path, encrypted()).expect("open");
        assert_eq!(accept(&path).err(), Some(StoreError::Locked));
        drop(held);

        // A backup restored on purpose.
        fs::write(&file, &state_1).expect("restore backup");
        assert_eq!(load(&path).err(), Some(StoreError::Rollback));
        assert_eq!(
            accept(&path),
            Ok(Acceptance::Accepted {
                reason: StoreError::Rollback,
                generation: 2,
                accepted_total: 1,
            })
        );
        let dir = StateDir::open(&path, encrypted()).expect("open");
        assert_eq!(dir.load(), Ok(sample()));
        let guard = dir.rollback_guard().expect("guard");
        assert_eq!((guard.generation, guard.accepted_total), (2, 1));
        assert_eq!(
            guard.last_accepted,
            Some(AcceptedRestore {
                at: "2026-12-05T00:00:00Z".to_owned(),
                reason: "state_rollback_detected".to_owned(),
                generation: 1,
            })
        );
        drop(dir);
        // The state has a new id and anchor key: the copy that was discarded and the backup
        // itself both fail against the new anchor, and the old anchor fails against the state.
        let accepted = fs::read(&file).expect("read");
        let new_anchor = fs::read(&anchor).expect("anchor");
        for earlier in [&state_2, &state_1] {
            fs::write(&file, earlier).expect("earlier copy");
            assert_eq!(load(&path).err(), Some(StoreError::AnchorInvalid));
        }
        fs::write(&file, &accepted).expect("accepted state");
        fs::write(&anchor, &anchor_2).expect("earlier anchor");
        assert_eq!(load(&path).err(), Some(StoreError::AnchorInvalid));

        // Died between the accepted state and its anchor: the next load refuses, and accepting
        // again finishes. Both uses are on record.
        assert_eq!(
            accept(&path),
            Ok(Acceptance::Accepted {
                reason: StoreError::AnchorInvalid,
                generation: 3,
                accepted_total: 2,
            })
        );
        fs::write(&anchor, &new_anchor).expect("anchor not yet written");
        assert_eq!(load(&path).err(), Some(StoreError::AnchorInvalid));

        // Accepting again finishes, and a lost anchor is accepted the same way. Only the latest
        // records are kept; the total keeps counting.
        for round in 3..=MAX_ACCEPTED_RECORDS as u64 + 2 {
            let reason = if round == 3 {
                StoreError::AnchorInvalid
            } else {
                fs::remove_file(&anchor).expect("lose the anchor");
                StoreError::AnchorMissing
            };
            assert_eq!(load(&path).err(), Some(reason));
            assert_eq!(
                accept(&path),
                Ok(Acceptance::Accepted {
                    reason,
                    generation: round + 1,
                    accepted_total: round,
                })
            );
        }
        let dir = StateDir::open(&path, encrypted()).expect("open");
        assert_eq!(dir.load(), Ok(sample()));
        let guard = dir.rollback_guard().expect("guard");
        assert_eq!(guard.accepted_total, MAX_ACCEPTED_RECORDS as u64 + 2);
        assert_eq!(
            guard.last_accepted.expect("latest").reason,
            "state_anchor_missing"
        );
        assert_eq!(
            dir.lineage
                .borrow()
                .as_ref()
                .expect("lineage")
                .accepted
                .len(),
            MAX_ACCEPTED_RECORDS
        );
        drop(dir);

        // An anchor one generation behind is an interrupted save, not something to accept.
        let behind = fs::read(&anchor).expect("anchor");
        save_cursor(&path, 5);
        fs::write(&anchor, &behind).expect("anchor not yet written");
        assert_eq!(accept(&path), Ok(Acceptance::NotNeeded));
        assert_ne!(fs::read(&anchor).expect("anchor"), behind);
        // More than one behind is.
        save_cursor(&path, 6);
        fs::write(&anchor, &behind).expect("earlier anchor");
        assert_eq!(load(&path).err(), Some(StoreError::AnchorBehind));
        assert!(matches!(
            accept(&path),
            Ok(Acceptance::Accepted {
                reason: StoreError::AnchorBehind,
                ..
            })
        ));
        assert_eq!(load(&path).expect("load").cursor, 6);
    }

    #[test]
    fn accepting_refuses_plaintext_absent_and_damaged_state() {
        let root = tempfile::tempdir().expect("tempdir");
        assert_eq!(
            accept(&root.path().join("absent")).err(),
            Some(StoreError::NotFound)
        );
        let plain_path = root.path().join("plain");
        StateDir::create(&plain_path, plain())
            .and_then(|dir| dir.save(&sample()))
            .expect("plain state");
        assert_eq!(
            accept(&plain_path).err(),
            Some(StoreError::PlaintextRefused)
        );
        assert!(!anchor_of(&plain_path).exists());
        // Unencrypted state has no guard and no anchor.
        let dir = StateDir::open(&plain_path, plain()).expect("open");
        assert_eq!(dir.load(), Ok(sample()));
        assert_eq!(dir.rollback_guard(), None);
        drop(dir);

        // Encrypted state whose guard or document is damaged is not accepted either.
        let (path, file) = sealed_dir(root.path());
        let good = fs::read(&file).expect("read");
        let sealed = Sealed::unwrap(passphrase(PASSPHRASE), &good).expect("unwrap");
        let framed = sealed.open(&good).expect("open");
        let guard_end = GUARD_LEN_BYTES + be_u32(&framed, 0) as usize;
        fs::remove_file(anchor_of(&path)).expect("lose the anchor");
        let mut bad_document = framed[..guard_end].to_vec();
        bad_document.extend_from_slice(b"{not json");
        // A load reads the guard, then the anchor, then the document, so with the anchor gone
        // it stops there for the second file. Accepting gets past the anchor and stops at the
        // document.
        for (plaintext, loaded) in [
            (&b"\0\0"[..], StoreError::Corrupt),
            (&bad_document, StoreError::AnchorMissing),
        ] {
            fs::write(&file, sealed.seal(plaintext).expect("seal")).expect("write");
            assert_eq!(accept(&path).err(), Some(StoreError::Corrupt));
            assert_eq!(load(&path).err(), Some(loaded));
            assert!(!anchor_of(&path).exists());
        }
    }

    #[test]
    fn a_damaged_guard_is_corrupt() {
        let lineage = Lineage::fresh().expect("lineage");
        let framed = lineage.frame(4, b"{}").expect("frame");
        let (parsed, state) = Lineage::split(&framed, [9; DIGEST_LEN]).expect("split");
        assert_eq!(state, b"{}");
        assert_eq!(parsed.state_id, lineage.state_id);
        assert_eq!(*parsed.anchor_key, *lineage.anchor_key);
        assert_eq!((parsed.generation, parsed.digest), (4, [9; DIGEST_LEN]));
        let guard: serde_json::Value =
            serde_json::from_slice(&framed[GUARD_LEN_BYTES..framed.len() - 2]).expect("guard");
        let with = |field: &str, value: serde_json::Value| {
            let mut changed = guard.clone();
            changed[field] = value;
            let bytes = changed.to_string().into_bytes();
            let mut framed = (bytes.len() as u32).to_be_bytes().to_vec();
            framed.extend_from_slice(&bytes);
            framed
        };
        let record = serde_json::json!({"at": "t", "reason": "r", "generation": 1});
        let mut cases = vec![
            Vec::new(),
            vec![0, 0, 0],
            // A length past the end, and one past the bound.
            vec![0, 0, 0, 9, b'{', b'}'],
            ((MAX_GUARD_BYTES + 1) as u32).to_be_bytes().to_vec(),
            vec![0, 0, 0, 2, b'{', b'}'],
            with("format", serde_json::json!("agentciv-mls-guard/9")),
            with("generation", serde_json::json!(0)),
            with("anchor_key_b64", serde_json::json!("AAAA")),
            with("anchor_key_b64", serde_json::json!("not base64")),
            with("state_id", serde_json::json!("00")),
            with("previous_sha256", serde_json::json!("00")),
            with(
                "accepted",
                serde_json::json!(vec![record; MAX_ACCEPTED_RECORDS + 1]),
            ),
            with("surprise", serde_json::json!(1)),
        ];
        cases[3].resize(GUARD_LEN_BYTES + MAX_GUARD_BYTES + 1, b' ');
        for case in cases {
            assert_eq!(
                Lineage::split(&case, [0; DIGEST_LEN]).err(),
                Some(StoreError::Corrupt),
                "{}",
                String::from_utf8_lossy(&case)
            );
        }
        // A guard too large to write is refused before anything is encrypted.
        let mut large = Lineage::fresh().expect("lineage");
        large.accepted = vec![
            AcceptedRestore {
                at: "t".repeat(MAX_GUARD_BYTES),
                reason: "r".to_owned(),
                generation: 1,
            };
            1
        ];
        assert_eq!(large.frame(1, b"{}").err(), Some(StoreError::WriteFailed));
        assert_eq!(from_hex::<2>("0aF1"), None);
        assert_eq!(from_hex::<2>("0af1"), Some([0x0a, 0xf1]));
        assert_eq!(from_hex::<2>("0af"), None);
    }

    #[test]
    fn state_saved_before_rollback_detection_is_refused_until_it_is_accepted() {
        let root = tempfile::tempdir().expect("tempdir");
        let json = serde_json::to_value(sample()).expect("json");
        let (path, file) = unanchored_dir(root.path(), &json);
        let before = fs::read(&file).expect("read");
        assert_eq!(before[8], UNANCHORED_VERSION);
        // The keys unwrap and the state decrypts, and every use is refused with its own code.
        let mut dir = StateDir::open(&path, encrypted()).expect("open");
        assert_eq!(dir.load().err(), Some(StoreError::Unanchored));
        assert_eq!(dir.save(&sample()).err(), Some(StoreError::Unanchored));
        assert_eq!(dir.rekey(None).err(), Some(StoreError::Unanchored));
        drop(dir);
        assert_eq!(
            StateDir::migrate(&path, passphrase(PASSPHRASE)).err(),
            Some(StoreError::Unanchored)
        );
        assert_eq!(
            StateDir::open(
                &path,
                Protection::Encrypted(passphrase(b"not the passphrase at all"))
            )
            .err(),
            Some(StoreError::DecryptFailed)
        );
        assert_eq!(fs::read(&file).expect("read"), before);
        assert!(!anchor_of(&path).exists());

        // Accepted once, on purpose: it moves to the current layout under new keys, at
        // generation 1, with the acceptance on record.
        assert_eq!(
            accept(&path),
            Ok(Acceptance::Accepted {
                reason: StoreError::Unanchored,
                generation: 1,
                accepted_total: 1,
            })
        );
        let after = fs::read(&file).expect("read");
        assert_eq!(after[8], VERSION);
        assert_ne!(after[22..WRAP_END], before[22..WRAP_END]);
        let dir = StateDir::open(&path, encrypted()).expect("open");
        assert_eq!(dir.load(), Ok(sample()));
        let last = dir.rollback_guard().expect("guard").last_accepted;
        assert_eq!(last.expect("record").reason, "state_unanchored");
        drop(dir);
        assert_eq!(anchor_doc(&path)["generation"], 1);
        // The earlier file put back is a rollback to before the guard, refused as before.
        fs::write(&file, &before).expect("earlier file");
        assert_eq!(load(&path).err(), Some(StoreError::Unanchored));

        // State of an MLS engine this build cannot read is named as that, and is not accepted:
        // anchoring it would not make it usable.
        let other = tempfile::tempdir().expect("tempdir");
        let mut previous = json.clone();
        previous["format"] = serde_json::json!(PREVIOUS_STATE_FORMAT);
        let (path, file) = unanchored_dir(other.path(), &previous);
        let before = fs::read(&file).expect("read");
        assert_eq!(load(&path).err(), Some(StoreError::Incompatible));
        assert_eq!(accept(&path).err(), Some(StoreError::Incompatible));
        assert_eq!(fs::read(&file).expect("read"), before);
        assert!(!anchor_of(&path).exists());
    }

    #[test]
    fn the_anchor_can_be_kept_elsewhere_and_is_never_shared_or_overwritten() {
        let root = tempfile::tempdir().expect("tempdir");
        let path = root.path().join("state");
        let elsewhere = root.path().join("elsewhere");
        fs::create_dir(&elsewhere).expect("mkdir");
        let anchor = elsewhere.join("alice.anchor");
        let dir = StateDir::create_at(&path, encrypted(), Some(&anchor)).expect("create");
        dir.save(&sample()).expect("save");
        drop(dir);
        assert!(anchor.is_file());
        assert!(!anchor_of(&path).exists());
        // The same path must be named again; the default place holds nothing.
        assert_eq!(load(&path).err(), Some(StoreError::AnchorMissing));
        let open = || StateDir::open_at(&path, encrypted(), Some(&anchor));
        assert_eq!(open().and_then(|dir| dir.load()), Ok(sample()));
        open()
            .and_then(|mut dir| dir.rekey(None))
            .expect("rekey with the anchor elsewhere");
        assert_eq!(
            StateDir::accept(&path, passphrase(PASSPHRASE), Some(&anchor), "now"),
            Ok(Acceptance::NotNeeded)
        );

        // A relative anchor path, or one inside the state directory, is refused everywhere.
        let fresh = root.path().join("fresh");
        for bad in [Path::new("relative.anchor"), &fresh.join("inside.anchor")] {
            assert_eq!(
                StateDir::create_at(&fresh, encrypted(), Some(bad)).err(),
                Some(StoreError::InvalidPath)
            );
            assert!(!fresh.exists());
        }
        for bad in [Path::new("relative.anchor"), &path.join("inside.anchor")] {
            assert_eq!(
                StateDir::open_at(&path, encrypted(), Some(bad)).err(),
                Some(StoreError::InvalidPath)
            );
            assert_eq!(
                StateDir::migrate_at(&path, passphrase(PASSPHRASE), Some(bad)).err(),
                Some(StoreError::InvalidPath)
            );
            assert_eq!(
                StateDir::accept(&path, passphrase(PASSPHRASE), Some(bad), "now").err(),
                Some(StoreError::InvalidPath)
            );
        }

        // A new identity does not take over an anchor that records saved state, whether it is
        // named or sits at the default place, and leaves nothing behind.
        let second = root.path().join("second");
        assert_eq!(
            StateDir::create_at(&second, encrypted(), Some(&anchor)).err(),
            Some(StoreError::AnchorExists)
        );
        fs::copy(&anchor, anchor_of(&second)).expect("stale anchor");
        assert_eq!(
            StateDir::create(&second, encrypted()).err(),
            Some(StoreError::AnchorExists)
        );
        assert!(!second.exists());
        // Unencrypted state does not use the anchor, and migrating it does not take one over.
        StateDir::create(&second, plain())
            .and_then(|dir| dir.save(&sample()))
            .expect("plain state");
        assert_eq!(
            StateDir::migrate(&second, passphrase(PASSPHRASE)).err(),
            Some(StoreError::AnchorExists)
        );
        assert!(second.join(PLAIN_FILE).exists());
        assert!(!second.join(SEALED_FILE).exists());
        // A migration that died after writing its anchor of generation 0 runs again.
        let lineage = Lineage::fresh().expect("lineage");
        fs::write(anchor_of(&second), lineage.anchor().expect("anchor")).expect("anchor");
        assert_eq!(
            StateDir::migrate(&second, passphrase(PASSPHRASE)),
            Ok(Migration::Migrated)
        );
        assert_eq!(load(&second), Ok(sample()));

        // An anchor path whose directory does not exist cannot be written.
        let third = root.path().join("third");
        let nowhere = root.path().join("missing").join("x.anchor");
        assert_eq!(
            StateDir::create_at(&third, encrypted(), Some(&nowhere)).err(),
            Some(StoreError::WriteFailed)
        );
        // A state directory with no name of its own has no place beside it.
        assert_eq!(
            anchor_path(Path::new("/"), None).err(),
            Some(StoreError::InvalidPath)
        );
    }

    #[test]
    fn anchor_path_rejects_parent_traversal_and_rekey_keeps_new_mode_after_disk_replace() {
        use std::sync::Mutex;
        use std::sync::atomic::{AtomicBool, Ordering};

        let root = tempfile::tempdir().expect("tempdir");
        let state_dir = root.path().join("state");
        fs::create_dir(&state_dir).expect("mkdir");

        // Any ParentDir (`..`) component in an explicit anchor path is refused.
        let traversal = state_dir.join("..").join("state").join("inside.anchor");
        assert_eq!(
            anchor_path(&state_dir, Some(&traversal)).err(),
            Some(StoreError::InvalidPath)
        );
        let escape = root.path().join("other").join("..").join("state.anchor");
        assert_eq!(
            anchor_path(&state_dir, Some(&escape)).err(),
            Some(StoreError::InvalidPath)
        );

        // If `write_anchor` fails AFTER `StateDir::rekey` replaced `state.sealed` on disk,
        // `StateDir` must keep the new encryption mode so subsequent `load`/`save` can recover.
        struct ToggleAnchor {
            bytes: Mutex<Option<Vec<u8>>>,
            fail_writes: AtomicBool,
        }
        impl AnchorStore for ToggleAnchor {
            fn read_raw(&self) -> AnchorRaw {
                match self.bytes.lock().unwrap().as_ref() {
                    Some(b) => AnchorRaw::Found(b.clone()),
                    None => AnchorRaw::Missing,
                }
            }
            fn write_raw(&self, bytes: &[u8]) -> Result<(), StoreError> {
                if self.fail_writes.load(Ordering::SeqCst) {
                    return Err(StoreError::WriteFailed);
                }
                *self.bytes.lock().unwrap() = Some(bytes.to_vec());
                Ok(())
            }
            fn kind(&self) -> &'static str {
                "keyring"
            }
        }

        let store = Arc::new(ToggleAnchor {
            bytes: Mutex::new(None),
            fail_writes: AtomicBool::new(false),
        });
        let rekey_dir = root.path().join("rekey-state");
        let mut dir = StateDir::create_with_anchor(
            &rekey_dir,
            encrypted(),
            Arc::clone(&store) as Arc<dyn AnchorStore>,
        )
        .expect("create");
        dir.save(&sample()).expect("initial save");

        // Fail the anchor write during rekey to a new passphrase.
        store.fail_writes.store(true, Ordering::SeqCst);
        let new_pass = passphrase(b"a-different-long-passphrase-for-rekey-test");
        assert_eq!(
            dir.rekey(Some(new_pass.clone())).err(),
            Some(StoreError::WriteFailed)
        );

        // The on-disk file is now encrypted under `new_pass`; `dir.load()` must still decrypt it
        // using the updated mode (and re-anchor once writes succeed again).
        store.fail_writes.store(false, Ordering::SeqCst);
        assert_eq!(dir.load(), Ok(sample()));
        dir.save(&sample()).expect("recovery save");
        drop(dir);

        // Reopening with `new_pass` succeeds and with the old passphrase fails.
        assert_eq!(
            StateDir::open_with_anchor(
                &rekey_dir,
                Protection::Encrypted(new_pass),
                Arc::clone(&store) as Arc<dyn AnchorStore>,
            )
            .and_then(|d| d.load()),
            Ok(sample())
        );
        assert_eq!(
            StateDir::open_with_anchor(
                &rekey_dir,
                encrypted(),
                Arc::clone(&store) as Arc<dyn AnchorStore>,
            )
            .and_then(|d| d.load())
            .err(),
            Some(StoreError::DecryptFailed)
        );
    }
}
