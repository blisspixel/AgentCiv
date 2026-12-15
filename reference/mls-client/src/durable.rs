//! A participant whose MLS state survives process restarts.
//!
//! [`Participant`] joins [`Member`], a loopback [`RelayClient`], and a locked [`StateDir`]. Each
//! operation is one short process run: load, act, save. The order of saving and talking to the
//! relay is chosen per operation so that a process that dies at any point can be restarted from
//! the file on disk:
//!
//! - **Outgoing ciphertext is saved before it is sent.** Encrypting advances the sender ratchet.
//!   If the advanced ratchet were lost after the ciphertext left, the next run would encrypt a
//!   different message under the same key. A death between save and send only skips a
//!   generation.
//! - **A Commit is staged, saved with its exact bytes, then offered to the relay.** The staged
//!   Commit holds the next epoch's secrets, and the author cannot decrypt its own Commit from the
//!   relay. If the relay's answer is lost, the saved bytes let [`Participant::receive`] find the
//!   Commit in the relay log by digest and merge it, see another Commit win the epoch and discard
//!   it, or offer the same bytes again.
//! - **Incoming envelopes are applied, then saved, then reported.** A death before the save
//!   repeats the same envelopes from the same state. A death after the save and before the
//!   report loses those plaintexts: the keys that read them are already gone.
//! - **KeyPackage keys are saved before the KeyPackage is published**, so a published KeyPackage
//!   always has its private key on disk.
//!
//! Decrypted application bytes are untrusted peer input and are never written to the state file.
//!
//! The state file is encrypted at rest unless [`Protection::InsecurePlaintext`] is chosen; see
//! [`crate::store`]. Encrypted state is also checked against an anchor file outside the state
//! directory each time it is loaded, and an older copy is refused. Every save above is complete
//! only once that anchor records it, so "saved before it is sent" still holds.

use std::fmt;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use agentciv_archive::issue::{IssueOptions, IssuedFile, MlDsaRandomness, issue_seal};
use sha2::{Digest, Sha256};
use zeroize::Zeroize as _;

use crate::custody::AnchorStore;
use crate::engine::{
    ClientError, Incoming, Member, PendingCommit, Processed, RosterEntry, Suite, is_valid_group_id,
    validate_principal,
};
use crate::pq::{self, Binding, PqError, PqKey, PqPolicy};
use crate::relay::{RelayClient, is_epoch_conflict, loopback_origin};
use crate::store::{
    AtRest, MLS_ENGINE, Protection, RollbackGuard, STATE_FORMAT, SavedCommit, SavedPetname,
    SavedPin, SavedState, SavedVerified, SavedWelcome, StateDir, StoreError,
};
use crate::{decode_base64, encode_base64};

/// Largest application message accepted for sending.
pub const MAX_PLAINTEXT_BYTES: usize = 32 * 1024;
/// The relay's opaque blob limit; a larger ciphertext is never offered.
pub const MAX_BLOB_BYTES: usize = 65_536;
/// Whole-request and connect timeout for each relay call.
pub const RELAY_TIMEOUT: Duration = Duration::from_secs(30);
/// Envelopes or Welcomes requested per relay page.
pub const PAGE_LIMIT: usize = 50;
/// Most envelopes one [`Participant::receive`] applies and reports.
pub const MAX_EVENTS_PER_RECEIVE: usize = 200;
/// Most Welcomes one [`Participant::join`] examines.
pub const MAX_WELCOMES_PER_JOIN: usize = 200;
/// Most own-envelope digests remembered; the relay keeps at most 4,096 envelopes per group.
pub const MAX_OWN_DIGESTS: usize = 4_096;
/// Times one `receive` offers a staged Commit to the relay again.
const MAX_RESUBMITS: usize = 2;

/// Why an operation did not complete.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// Private state could not be used.
    Store(StoreError),
    /// MLS or the relay refused.
    Client(ClientError),
    /// A staged Commit's outcome is unknown; `receive` settles it.
    PendingCommit,
    /// Stored leave proposals wait for a Commit; `update`, `add`, or `remove` commits them.
    PendingProposals,
    /// The input is larger than a bound this client enforces.
    InputTooLarge,
    /// No Welcome is waiting for this participant.
    NoWelcome,
    /// A group id is empty, too long, or uses characters the relay rejects.
    InvalidGroupId,
    /// A Welcome's MLS group id is not the group the relay filed it under.
    WelcomeGroupMismatch,
    /// The principal to add is already on the roster.
    AlreadyMember,
    /// A member cannot commit its own removal; `leave` proposes it.
    SelfRemoval,
    /// A post-quantum key or attestation failed.
    Pq(PqError),
    /// The group requires post-quantum authentication and these members have not attested.
    PqUnverified(Vec<String>),
    /// Application bytes may not start with the attestation prefix.
    ReservedPrefix,
    /// Most expected keys this participant keeps.
    TooManyPins,
    /// A local petname is empty, too long, or contains control characters.
    InvalidPetname,
    /// Most local petnames this participant keeps.
    TooManyPetnames,
    /// Offline Tier 2 archive sealing failed with a fixed archive error code.
    Tier2Export(&'static str),
}

impl Failure {
    /// Stable machine-readable code.
    pub fn code(&self) -> &str {
        match self {
            Self::Store(error) => error.code(),
            Self::Client(error) => error.code(),
            Self::PendingCommit => "pending_commit",
            Self::PendingProposals => "pending_proposals",
            Self::InputTooLarge => "input_too_large",
            Self::NoWelcome => "no_welcome",
            Self::InvalidGroupId => "invalid_group_id",
            Self::WelcomeGroupMismatch => "welcome_group_mismatch",
            Self::AlreadyMember => "already_member",
            Self::SelfRemoval => "self_removal_requires_leave",
            Self::Pq(error) => error.code(),
            Self::PqUnverified(_) => "pq_unverified_members",
            Self::ReservedPrefix => "reserved_prefix",
            Self::TooManyPins => "too_many_pins",
            Self::InvalidPetname => "invalid_petname",
            Self::TooManyPetnames => "too_many_petnames",
            Self::Tier2Export(code) => code,
        }
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())
    }
}

impl std::error::Error for Failure {}

impl From<StoreError> for Failure {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

impl From<PqError> for Failure {
    fn from(error: PqError) -> Self {
        Self::Pq(error)
    }
}

impl From<ClientError> for Failure {
    fn from(error: ClientError) -> Self {
        Self::Client(error)
    }
}

/// The held group as this participant sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupView {
    pub group_id: String,
    /// The group's ciphersuite, fixed at creation.
    pub suite: Suite,
    pub epoch: u64,
    /// Principals in leaf order.
    pub members: Vec<String>,
    /// Epoch and `epoch_authenticator`, for out-of-band comparison between members.
    pub safety_number: String,
    /// Whether stored leave proposals wait for a Commit.
    pub pending_proposals: bool,
    /// Post-quantum member authentication for this group.
    pub pq: PqView,
}

/// Post-quantum member authentication as this participant sees the group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PqView {
    pub policy: PqPolicy,
    /// Other members whose attestation verified since they joined.
    pub verified: Vec<SavedVerified>,
    /// Other members without a verified attestation, in leaf order.
    pub unverified: Vec<String>,
}

/// This participant's post-quantum identity key, without its private part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PqKeyView {
    pub alg: String,
    pub key_id: String,
}

/// A staged Commit without its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingView {
    pub action: String,
    pub target: Option<String>,
    pub from_epoch: u64,
}

/// What `show` reports. It holds no secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateView {
    pub principal: String,
    pub key_id: String,
    pub relay: String,
    pub group: Option<GroupView>,
    pub pending_commit: Option<PendingView>,
    pub cursor: u64,
    pub welcome_cursor: u64,
    pub pq_key: Option<PqKeyView>,
    pub pq_pins: Vec<SavedPin>,
    pub petnames: Vec<SavedPetname>,
}

/// A Commit the relay accepted and this participant merged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Committed {
    pub action: String,
    pub target: Option<String>,
    pub epoch: u64,
}

/// An application message the relay accepted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sent {
    pub seq: u64,
    pub epoch: u64,
}

/// A leave whose proposal the relay accepted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Left {
    pub group_id: String,
    pub proposal_seq: u64,
}

/// One relay envelope as applied by `receive`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// A decrypted application message. `plaintext` is untrusted peer input.
    Application {
        seq: u64,
        sender: String,
        epoch: u64,
        plaintext: Vec<u8>,
        /// Whether the sending leaf has a verified post-quantum attestation.
        sender_pq_verified: bool,
    },
    /// A member's post-quantum attestation, verified for the current epoch.
    PqAttestation {
        seq: u64,
        sender: String,
        epoch: u64,
        alg: String,
        key_id: String,
        /// `expected` (pinned with `pin`) or `first_seen` (trusted on first use).
        pin: String,
    },
    /// Another member's Commit, verified and merged.
    Commit {
        seq: u64,
        epoch: u64,
        removed_self: bool,
        /// Principals the Commit added.
        added: Vec<String>,
    },
    /// This participant's own staged Commit, found in the relay log and merged.
    OwnCommit { seq: u64, epoch: u64 },
    /// A member proposed its own removal.
    LeaveProposal {
        seq: u64,
        sender: String,
        epoch: u64,
    },
    /// An envelope MLS refused. Reading continued.
    Rejected {
        seq: u64,
        /// The relay's label for the envelope when it is a plain label (see
        /// [`crate::is_plain_label`]), otherwise `unrecognized`. The relay chooses it.
        kind: String,
        code: String,
    },
}

/// How `receive` settled a staged Commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Settlement {
    /// The relay had accepted it, or accepted it now; it is merged.
    Committed,
    /// Another Commit took the epoch, or the relay refused it; it is dropped.
    Discarded,
    /// The relay could not be asked; it is still staged.
    Kept,
}

impl Settlement {
    /// Stable machine-readable name.
    pub fn code(self) -> &'static str {
        match self {
            Self::Committed => "committed",
            Self::Discarded => "discarded",
            Self::Kept => "kept",
        }
    }
}

/// What one `receive` run applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Received {
    pub events: Vec<Event>,
    /// The per-run bound was reached; run `receive` again.
    pub more: bool,
    /// How a staged Commit was settled, if one was staged.
    pub settlement: Option<Settlement>,
    /// The group after this run, or `None` once removed.
    pub group: Option<GroupView>,
    /// A merged Commit added members to a group that requires post-quantum authentication, so
    /// this participant should attest for the new epoch.
    pub attestation_due: bool,
}

enum Posted {
    Committed(u64),
    Conflict(ClientError),
    Unknown(ClientError),
    Refused(ClientError),
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Whether the relay's answer means the request was not stored.
///
/// A `4xx` and `503` (writes disabled, checked before any write) are refusals. No answer, or any
/// other status, leaves the outcome unknown.
fn refused(error: &ClientError) -> bool {
    matches!(error, ClientError::Relay { status: Some(status), .. }
        if (400..500).contains(status) || *status == 503)
}

/// The principal a staged Commit of this participant adds, if it is an add.
fn own_added(pending: &SavedCommit) -> Vec<String> {
    match (pending.action.as_str(), &pending.target) {
        ("add", Some(target)) => vec![target.clone()],
        _ => Vec::new(),
    }
}

fn validate_group_id(group_id: &str) -> Result<(), Failure> {
    if is_valid_group_id(group_id) {
        Ok(())
    } else {
        Err(Failure::InvalidGroupId)
    }
}

/// Most expected or first-seen keys kept.
pub const MAX_PINS: usize = 1_024;
/// Most local private petnames kept.
pub const MAX_PETNAMES: usize = 1_024;
/// Longest local private petname in UTF-8 bytes.
pub const MAX_PETNAME_BYTES: usize = 64;

/// Check a participant-private local petname: 1..=64 UTF-8 bytes, trimmed non-empty, free of
/// ASCII control characters and Unicode line separators.
pub fn validate_petname(name: &str) -> Result<(), Failure> {
    if name.is_empty()
        || name.len() > MAX_PETNAME_BYTES
        || name.trim().is_empty()
        || name != name.trim()
        || name
            .chars()
            .any(|ch| ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}'))
    {
        return Err(Failure::InvalidPetname);
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// One identity, at most one group, one loopback relay, one locked state directory.
pub struct Participant {
    dir: StateDir,
    seed: [u8; 32],
    member: Member,
    relay: RelayClient,
    group_id: Option<String>,
    cursor: u64,
    welcome_cursor: u64,
    own_digests: Vec<String>,
    pending: Option<SavedCommit>,
    pq_key: Option<PqKey>,
    pq_policy: PqPolicy,
    pq_verified: Vec<SavedVerified>,
    pq_pins: Vec<SavedPin>,
    petnames: Vec<SavedPetname>,
}

impl Drop for Participant {
    /// Overwrite the seed copy this struct holds. `openmls` keeps its own copies of key material.
    fn drop(&mut self) {
        self.seed.zeroize();
    }
}

impl Participant {
    /// Create a new identity, with a new post-quantum identity key, in a new private state
    /// directory. Nothing is sent to the relay.
    pub fn init(
        path: &Path,
        principal: &str,
        relay: &str,
        protection: Protection,
    ) -> Result<Self, Failure> {
        let pq_key = PqKey::generate(&pq::utc_now())?;
        Self::init_with(path, principal, relay, protection, pq_key)
    }

    /// [`Participant::init`] with a post-quantum identity key the caller already holds, such as
    /// one read from an `agentciv-archive keygen` key file.
    pub fn init_with(
        path: &Path,
        principal: &str,
        relay: &str,
        protection: Protection,
        pq_key: PqKey,
    ) -> Result<Self, Failure> {
        Self::init_at(path, None, principal, relay, protection, pq_key)
    }

    /// [`Participant::init_with`] with the anchor file of encrypted state at `anchor` instead of
    /// beside the state directory; see [`StateDir::create_at`].
    pub fn init_at(
        path: &Path,
        anchor: Option<&Path>,
        principal: &str,
        relay: &str,
        protection: Protection,
        pq_key: PqKey,
    ) -> Result<Self, Failure> {
        validate_principal(principal)?;
        let relay = RelayClient::loopback(relay, RELAY_TIMEOUT)?;
        let dir = StateDir::create_at(path, protection, anchor)?;
        Self::finish_init(dir, principal, relay, pq_key)
    }

    /// [`Participant::init_with`] using an explicit [`AnchorStore`] (such as an OS keyring anchor).
    pub fn init_with_anchor(
        path: &Path,
        anchor_store: Arc<dyn AnchorStore>,
        principal: &str,
        relay: &str,
        protection: Protection,
        pq_key: PqKey,
    ) -> Result<Self, Failure> {
        validate_principal(principal)?;
        let relay = RelayClient::loopback(relay, RELAY_TIMEOUT)?;
        let dir = StateDir::create_with_anchor(path, protection, anchor_store)?;
        Self::finish_init(dir, principal, relay, pq_key)
    }

    fn finish_init(
        dir: StateDir,
        principal: &str,
        relay: RelayClient,
        pq_key: PqKey,
    ) -> Result<Self, Failure> {
        let seed = crate::engine::generate_seed()?;
        let participant = Self {
            dir,
            seed,
            member: Member::new(principal, seed)?,
            relay,
            group_id: None,
            cursor: 0,
            welcome_cursor: 0,
            own_digests: Vec::new(),
            pending: None,
            pq_key: Some(pq_key),
            pq_policy: PqPolicy::Off,
            pq_verified: Vec::new(),
            pq_pins: Vec::new(),
            petnames: Vec::new(),
        };
        participant.save()?;
        Ok(participant)
    }

    /// Load an identity saved by an earlier process run.
    pub fn open(path: &Path, protection: Protection) -> Result<Self, Failure> {
        Self::open_at(path, None, protection)
    }

    /// [`Participant::open`] with the anchor file of encrypted state at `anchor`, the path given
    /// at [`Participant::init_at`].
    pub fn open_at(
        path: &Path,
        anchor: Option<&Path>,
        protection: Protection,
    ) -> Result<Self, Failure> {
        let dir = StateDir::open_at(path, protection, anchor)?;
        let mut saved = dir.load()?;
        let restored = Self::restore(dir, &saved);
        saved.wipe();
        restored
    }

    /// [`Participant::open`] using an explicit [`AnchorStore`] (such as an OS keyring anchor).
    pub fn open_with_anchor(
        path: &Path,
        anchor_store: Arc<dyn AnchorStore>,
        protection: Protection,
    ) -> Result<Self, Failure> {
        let dir = StateDir::open_with_anchor(path, protection, anchor_store)?;
        let mut saved = dir.load()?;
        let restored = Self::restore(dir, &saved);
        saved.wipe();
        restored
    }

    /// Machine-readable kind of the rollback anchor backend (`"file"` or `"keyring"`).
    pub fn anchor_store_kind(&self) -> &'static str {
        self.dir.anchor_store_kind()
    }

    fn restore(dir: StateDir, saved: &SavedState) -> Result<Self, Failure> {
        let seed: [u8; 32] = decode_base64(&saved.seed_b64)
            .and_then(|bytes| bytes.try_into().ok())
            .ok_or(StoreError::Corrupt)?;
        let entries = saved
            .storage
            .iter()
            .map(|(key, value)| Some((decode_base64(key)?, decode_base64(value)?)))
            .collect::<Option<Vec<_>>>()
            .ok_or(StoreError::Corrupt)?;
        // A state file cannot point this client at a relay that is not on loopback.
        if loopback_origin(&saved.relay).ok().as_deref() != Some(saved.relay.as_str()) {
            return Err(StoreError::Corrupt.into());
        }
        if let Some(group_id) = &saved.group_id
            && !is_valid_group_id(group_id)
        {
            return Err(StoreError::Corrupt.into());
        }
        if saved.petnames.len() > MAX_PETNAMES {
            return Err(StoreError::Corrupt.into());
        }
        let mut seen_petname_principals = std::collections::BTreeSet::new();
        for entry in &saved.petnames {
            if validate_principal(&entry.principal).is_err()
                || validate_petname(&entry.petname).is_err()
                || !seen_petname_principals.insert(entry.principal.as_str())
            {
                return Err(StoreError::Corrupt.into());
            }
        }
        let relay = RelayClient::loopback(&saved.relay, RELAY_TIMEOUT)?;
        let member = Member::restore(&saved.principal, seed, entries, saved.group_id.as_deref())?;
        if member.has_pending_commit() != saved.pending_commit.is_some()
            || saved.own_digests.len() > MAX_OWN_DIGESTS
            || saved.pq_pins.len() > MAX_PINS
        {
            return Err(StoreError::Corrupt.into());
        }
        let pq_key = saved
            .pq_key_file
            .as_deref()
            .map(PqKey::from_key_file)
            .transpose()
            .map_err(|_| StoreError::Corrupt)?;
        // State written before this policy existed holds a group created without it.
        let pq_policy = match saved.pq_policy.as_deref() {
            None => PqPolicy::Off,
            Some(name) => PqPolicy::from_name(name).ok_or(StoreError::Corrupt)?,
        };
        Ok(Self {
            dir,
            seed,
            member,
            relay,
            group_id: saved.group_id.clone(),
            cursor: saved.cursor,
            welcome_cursor: saved.welcome_cursor,
            own_digests: saved.own_digests.clone(),
            pending: saved.pending_commit.clone(),
            pq_key,
            pq_policy,
            pq_verified: saved.pq_verified.clone(),
            pq_pins: saved.pq_pins.clone(),
            petnames: saved.petnames.clone(),
        })
    }

    fn save(&self) -> Result<(), Failure> {
        let storage = self
            .member
            .export_state()?
            .iter()
            .map(|(key, value)| (encode_base64(key), encode_base64(value)))
            .collect();
        let mut state = SavedState {
            format: STATE_FORMAT.to_owned(),
            mls_engine: MLS_ENGINE.to_owned(),
            principal: self.member.principal().to_owned(),
            seed_b64: encode_base64(&self.seed),
            relay: self.relay.base_url().to_owned(),
            group_id: self.group_id.clone(),
            cursor: self.cursor,
            welcome_cursor: self.welcome_cursor,
            own_digests: self.own_digests.clone(),
            pending_commit: self.pending.clone(),
            storage,
            pq_key_file: self
                .pq_key
                .as_ref()
                .map(|key| key.to_key_file().as_str().to_owned()),
            pq_policy: self
                .group_id
                .as_ref()
                .map(|_| self.pq_policy.name().to_owned()),
            pq_verified: self.pq_verified.clone(),
            pq_pins: self.pq_pins.clone(),
            petnames: self.petnames.clone(),
        };
        let saved = self.dir.save(&state);
        state.wipe();
        saved?;
        Ok(())
    }

    /// What protects this participant's state at rest.
    pub fn at_rest(&self) -> AtRest {
        self.dir.at_rest()
    }

    /// The rollback guard of this participant's encrypted state; `None` for unencrypted state.
    pub fn rollback_guard(&self) -> Option<RollbackGuard> {
        self.dir.rollback_guard()
    }

    fn remember_own(&mut self, digest: String) {
        self.own_digests.push(digest);
        if self.own_digests.len() > MAX_OWN_DIGESTS {
            let excess = self.own_digests.len() - MAX_OWN_DIGESTS;
            self.own_digests.drain(..excess);
        }
    }

    fn forget_own(&mut self, digest: &str) -> bool {
        match self.own_digests.iter().position(|own| own == digest) {
            Some(index) => {
                self.own_digests.remove(index);
                true
            }
            None => false,
        }
    }

    fn group_view(&self) -> Result<Option<GroupView>, Failure> {
        let Some(group_id) = &self.group_id else {
            return Ok(None);
        };
        Ok(Some(GroupView {
            group_id: group_id.clone(),
            suite: self.member.suite()?,
            epoch: self.member.epoch()?,
            members: self.member.members()?,
            safety_number: self.member.safety_number()?,
            pending_proposals: self.member.has_pending_proposals(),
            pq: PqView {
                policy: self.pq_policy,
                verified: self.pq_verified.clone(),
                unverified: self.unverified()?,
            },
        }))
    }

    fn is_verified(&self, leaf: &RosterEntry) -> bool {
        let key = hex(&leaf.signature_key);
        self.pq_verified.iter().any(|verified| {
            verified.leaf == leaf.leaf
                && verified.principal == leaf.principal
                && verified.mls_signature_key == key
        })
    }

    /// Other members without a verified attestation, in leaf order.
    fn unverified(&self) -> Result<Vec<String>, Failure> {
        let own = self.member.own_leaf()?;
        Ok(self
            .member
            .roster()?
            .into_iter()
            .filter(|leaf| leaf.leaf != own && !self.is_verified(leaf))
            .map(|leaf| leaf.principal)
            .collect())
    }

    /// Keep only verifications whose leaf is unchanged and whose principal was not just added.
    fn prune_verified(&mut self, added: &[String]) -> Result<(), Failure> {
        let roster = if self.member.is_active() {
            self.member.roster()?
        } else {
            Vec::new()
        };
        self.pq_verified.retain(|verified| {
            !added.contains(&verified.principal)
                && roster.iter().any(|leaf| {
                    leaf.leaf == verified.leaf
                        && leaf.principal == verified.principal
                        && hex(&leaf.signature_key) == verified.mls_signature_key
                })
        });
        Ok(())
    }

    /// Whether merging a Commit that added `added` leaves an attestation for this participant
    /// to send.
    fn attestation_due(&self, added: &[String]) -> bool {
        !added.is_empty() && self.pq_policy == PqPolicy::Required && self.member.is_active()
    }

    /// The staged Commit whose relay outcome is not yet recorded, with its exact bytes.
    pub fn pending_commit(&self) -> Option<&SavedCommit> {
        self.pending.as_ref()
    }

    /// What this participant holds, without any secret. Does not contact the relay.
    pub fn show(&self) -> Result<StateView, Failure> {
        Ok(StateView {
            principal: self.member.principal().to_owned(),
            key_id: self.member.identity().key_id(),
            relay: self.relay.base_url().to_owned(),
            group: self.group_view()?,
            pending_commit: self.pending.as_ref().map(|pending| PendingView {
                action: pending.action.clone(),
                target: pending.target.clone(),
                from_epoch: pending.from_epoch,
            }),
            cursor: self.cursor,
            welcome_cursor: self.welcome_cursor,
            pq_key: self.pq_key.as_ref().map(|key| PqKeyView {
                alg: key.alg().to_owned(),
                key_id: key.key_id().to_owned(),
            }),
            pq_pins: self.pq_pins.clone(),
            petnames: self.petnames.clone(),
        })
    }

    /// Assign a local private petname to `principal`. Stored only in this participant's state;
    /// never sent on the wire or disclosed to peers or the relay. Returns any replaced petname.
    pub fn set_petname(
        &mut self,
        principal: &str,
        petname: &str,
    ) -> Result<Option<String>, Failure> {
        validate_principal(principal)?;
        validate_petname(petname)?;
        let previous = self
            .petnames
            .iter()
            .position(|entry| entry.principal == principal)
            .map(|index| self.petnames.remove(index).petname);
        if self.petnames.len() >= MAX_PETNAMES {
            if let Some(prev) = previous {
                self.petnames.push(SavedPetname {
                    principal: principal.to_owned(),
                    petname: prev,
                });
            }
            return Err(Failure::TooManyPetnames);
        }
        self.petnames.push(SavedPetname {
            principal: principal.to_owned(),
            petname: petname.to_owned(),
        });
        self.petnames.sort_by(|a, b| a.principal.cmp(&b.principal));
        self.save()?;
        Ok(previous)
    }

    /// Remove the local private petname for `principal`, returning the removed value if present.
    pub fn remove_petname(&mut self, principal: &str) -> Result<Option<String>, Failure> {
        validate_principal(principal)?;
        let removed = self
            .petnames
            .iter()
            .position(|entry| entry.principal == principal)
            .map(|index| self.petnames.remove(index).petname);
        if removed.is_some() {
            self.save()?;
        }
        Ok(removed)
    }

    /// Current local private petnames.
    pub fn petnames(&self) -> &[SavedPetname] {
        &self.petnames
    }

    /// Look up the local private petname for `principal`, if set.
    pub fn petname_of(&self, principal: &str) -> Option<&str> {
        self.petnames
            .iter()
            .find(|entry| entry.principal == principal)
            .map(|entry| entry.petname.as_str())
    }

    /// Sign a detached Tier 2 offline archive seal (`agentciv-archive-seal/0.1-draft`) over a
    /// participant-selected archive bundle JSON document using this participant's post-quantum
    /// identity key. Never contacts the relay and never exports MLS conversation history.
    pub fn export_tier2_archive_seal(
        &self,
        bundle_json: &str,
        note: Option<&str>,
        sealed_at: &str,
    ) -> Result<IssuedFile, Failure> {
        let key = self.pq_key.as_ref().ok_or(PqError::KeyMissing)?;
        let options = IssueOptions {
            sealed_at,
            signer_note: note,
            time_anchor_json: None,
            ml_dsa_randomness: MlDsaRandomness::Hedged,
        };
        issue_seal(bundle_json, key.seal_key(), &options)
            .map_err(|err| Failure::Tier2Export(err.code()))
    }

    /// Record the post-quantum `key_id` expected for `principal`, replacing any earlier pin.
    ///
    /// Learn the `key_id` out of band, for example from a seal or a Town Square post signed with
    /// that key. Verifications under another key for that principal are dropped. Returns the
    /// replaced pin.
    pub fn pin(&mut self, principal: &str, key_id: &str) -> Result<Option<SavedPin>, Failure> {
        validate_principal(principal)?;
        if !pq::is_key_id(key_id) {
            return Err(PqError::KeyIdInvalid.into());
        }
        let previous = self
            .pq_pins
            .iter()
            .position(|pin| pin.principal == principal)
            .map(|index| self.pq_pins.remove(index));
        if self.pq_pins.len() >= MAX_PINS {
            if let Some(previous) = previous {
                self.pq_pins.push(previous);
            }
            return Err(Failure::TooManyPins);
        }
        self.pq_pins.push(SavedPin {
            principal: principal.to_owned(),
            key_id: key_id.to_owned(),
            source: "expected".to_owned(),
        });
        self.pq_verified
            .retain(|verified| verified.principal != principal || verified.key_id == key_id);
        self.save()?;
        Ok(previous)
    }

    fn require_key_for(&self, policy: PqPolicy) -> Result<(), Failure> {
        if policy == PqPolicy::Required && self.pq_key.is_none() {
            return Err(PqError::KeyMissing.into());
        }
        Ok(())
    }

    /// Post this participant's attestation for the current epoch.
    ///
    /// It is sent even while other members are unverified: it tells them nothing they cannot
    /// already read, and they need it to verify this participant.
    pub fn attest(&mut self) -> Result<Sent, Failure> {
        let group_id = self.ready_to_send()?;
        let key = self.pq_key.as_ref().ok_or(PqError::KeyMissing)?;
        let exported = self
            .member
            .export_secret(pq::EXPORTER_LABEL, pq::EXPORTER_BYTES)?;
        let signature_key = self.member.leaf_signature_key()?;
        let binding = Binding {
            group_id: &group_id,
            suite: self.member.suite()?.id(),
            epoch: self.member.epoch()?,
            principal: self.member.principal(),
            mls_signature_key: &signature_key,
            exported: &exported,
        };
        let message = pq::attest(key, &binding)?;
        self.send_bytes(&message)
    }

    /// Check an attestation from `sender_leaf` and record its key.
    fn check_attestation(
        &mut self,
        sender_leaf: Option<RosterEntry>,
        epoch: u64,
        plaintext: &[u8],
    ) -> Result<(RosterEntry, pq::Verified, String), Failure> {
        let leaf = sender_leaf.ok_or(PqError::AttestationInvalid)?;
        if epoch != self.member.epoch()? {
            return Err(PqError::AttestationInvalid.into());
        }
        let group_id = self.group_id()?;
        let exported = self
            .member
            .export_secret(pq::EXPORTER_LABEL, pq::EXPORTER_BYTES)?;
        let binding = Binding {
            group_id: &group_id,
            suite: self.member.suite()?.id(),
            epoch,
            principal: &leaf.principal,
            mls_signature_key: &leaf.signature_key,
            exported: &exported,
        };
        let verified = pq::verify(plaintext, &binding)?;
        let pin = match self
            .pq_pins
            .iter()
            .find(|pin| pin.principal == leaf.principal)
        {
            Some(pin) if pin.key_id != verified.key_id => return Err(PqError::KeyMismatch.into()),
            Some(pin) => pin.source.clone(),
            None if self.pq_pins.len() >= MAX_PINS => return Err(Failure::TooManyPins),
            None => {
                self.pq_pins.push(SavedPin {
                    principal: leaf.principal.clone(),
                    key_id: verified.key_id.clone(),
                    source: "first_seen".to_owned(),
                });
                "first_seen".to_owned()
            }
        };
        self.pq_verified.retain(|known| known.leaf != leaf.leaf);
        self.pq_verified.push(SavedVerified {
            leaf: leaf.leaf,
            principal: leaf.principal.clone(),
            mls_signature_key: hex(&leaf.signature_key),
            alg: verified.alg.clone(),
            key_id: verified.key_id.clone(),
            epoch,
        });
        Ok((leaf, verified, pin))
    }

    /// Generate one single-use KeyPackage for `suite`, save its private keys, then publish it.
    pub fn publish_key_package(&mut self, suite: Suite) -> Result<String, Failure> {
        let key_package = self.member.key_package(suite)?;
        let kp_id = format!("kp-{}", &sha256_hex(&key_package)[..24]);
        self.save()?;
        self.relay
            .publish_key_package(&kp_id, self.member.principal(), suite, &key_package)?;
        Ok(kp_id)
    }

    /// Create a group using `suite` with this participant as its only member and register its id
    /// on the relay.
    ///
    /// Under [`PqPolicy::Required`] this participant must hold a post-quantum identity key.
    pub fn create_group(
        &mut self,
        group_id: &str,
        suite: Suite,
        policy: PqPolicy,
    ) -> Result<GroupView, Failure> {
        if self.group_id.is_some() {
            return Err(ClientError::AlreadyInGroup.into());
        }
        validate_group_id(group_id)?;
        self.require_key_for(policy)?;
        self.member.create_group(group_id, suite)?;
        if let Err(error) = self.relay.create_group(group_id, suite) {
            self.member.forget_group()?;
            return Err(error.into());
        }
        self.group_id = Some(group_id.to_owned());
        self.cursor = 0;
        self.own_digests.clear();
        self.pq_policy = policy;
        self.pq_verified.clear();
        self.save()?;
        self.group_view()?
            .ok_or_else(|| ClientError::NotInGroup.into())
    }

    fn group_id(&self) -> Result<String, Failure> {
        self.group_id
            .clone()
            .ok_or_else(|| ClientError::NotInGroup.into())
    }

    /// Check that a Commit can be staged, and withdraw an own leave proposal whose relay outcome
    /// was never learned: a member cannot commit its own removal.
    fn ready_to_commit(&mut self) -> Result<(), Failure> {
        self.ready_to_send()?;
        self.member.retract_leave()?;
        Ok(())
    }

    fn stage(
        &mut self,
        action: &str,
        target: Option<&str>,
        staged: PendingCommit,
    ) -> Result<(), Failure> {
        let digest = sha256_hex(&staged.commit);
        self.remember_own(digest.clone());
        self.pending = Some(SavedCommit {
            action: action.to_owned(),
            target: target.map(str::to_owned),
            from_epoch: staged.from_epoch,
            commit_b64: encode_base64(&staged.commit),
            commit_sha256: digest,
            welcome: staged.welcome.map(|(recipient, bytes)| SavedWelcome {
                recipient,
                blob_b64: encode_base64(&bytes),
            }),
        });
        self.save()
    }

    /// Claim `principal`'s KeyPackage and stage and save a Commit that adds it. Nothing is
    /// offered to the relay until [`Participant::submit_staged`].
    pub fn stage_add(&mut self, principal: &str) -> Result<(), Failure> {
        self.ready_to_commit()?;
        validate_principal(principal)?;
        // Checked before the claim so a single-use KeyPackage is not spent for nothing.
        if self
            .member
            .members()?
            .iter()
            .any(|member| member == principal)
        {
            return Err(Failure::AlreadyMember);
        }
        let key_package = self
            .relay
            .consume_key_package(principal, self.member.suite()?)?;
        let staged = self.member.add_member(principal, &key_package)?;
        self.stage("add", Some(principal), staged)
    }

    /// Stage and save a Commit that removes `principal`.
    pub fn stage_remove(&mut self, principal: &str) -> Result<(), Failure> {
        self.ready_to_commit()?;
        if principal == self.member.principal() {
            return Err(Failure::SelfRemoval);
        }
        let staged = self.member.remove_member(principal)?;
        self.stage("remove", Some(principal), staged)
    }

    /// Stage and save a Commit that rotates this member's keys and covers stored leave proposals.
    pub fn stage_update(&mut self) -> Result<(), Failure> {
        self.ready_to_commit()?;
        let staged = self.member.self_update()?;
        self.stage("update", None, staged)
    }

    fn post_pending(&mut self) -> Result<Posted, Failure> {
        let group_id = self.group_id()?;
        let pending = self.pending.clone().ok_or(ClientError::NotInGroup)?;
        let commit = decode_base64(&pending.commit_b64).ok_or(StoreError::Corrupt)?;
        let welcome = match &pending.welcome {
            Some(welcome) => Some((
                welcome.recipient.as_str(),
                decode_base64(&welcome.blob_b64).ok_or(StoreError::Corrupt)?,
            )),
            None => None,
        };
        let result = self.relay.submit_commit(
            &group_id,
            pending.from_epoch,
            &commit,
            welcome
                .as_ref()
                .map(|(recipient, bytes)| (*recipient, bytes.as_slice())),
        );
        match result {
            Ok(receipt) => {
                let local = self.member.confirm_commit()?;
                let added = own_added(&pending);
                self.pending = None;
                self.prune_verified(&added)?;
                if receipt.new_epoch != local {
                    self.save()?;
                    return Err(ClientError::EpochMismatch {
                        local,
                        relay: receipt.new_epoch,
                    }
                    .into());
                }
                Ok(Posted::Committed(local))
            }
            Err(error) if is_epoch_conflict(&error) => Ok(Posted::Conflict(error)),
            Err(error) if refused(&error) => {
                self.drop_pending()?;
                Ok(Posted::Refused(error))
            }
            Err(error) => Ok(Posted::Unknown(error)),
        }
    }

    fn drop_pending(&mut self) -> Result<(), Failure> {
        self.member.discard_commit()?;
        if let Some(pending) = self.pending.take() {
            self.forget_own(&pending.commit_sha256);
        }
        Ok(())
    }

    /// Offer the staged Commit to the relay and merge it if accepted.
    ///
    /// A refusal drops the staged Commit. An epoch conflict or an unknown outcome keeps it staged
    /// and returns the relay error; [`Participant::receive`] settles it.
    pub fn submit_staged(&mut self) -> Result<Committed, Failure> {
        let pending = self.pending.clone().ok_or(ClientError::NotInGroup)?;
        match self.post_pending()? {
            Posted::Committed(epoch) => {
                self.prune_verified(&own_added(&pending))?;
                self.save()?;
                Ok(Committed {
                    action: pending.action,
                    target: pending.target,
                    epoch,
                })
            }
            Posted::Refused(error) => {
                self.save()?;
                Err(error.into())
            }
            Posted::Conflict(error) | Posted::Unknown(error) => Err(error.into()),
        }
    }

    /// Add `principal` with a Commit and a Welcome.
    pub fn add(&mut self, principal: &str) -> Result<Committed, Failure> {
        self.stage_add(principal)?;
        self.submit_staged()
    }

    /// Remove `principal` with a Commit.
    pub fn remove(&mut self, principal: &str) -> Result<Committed, Failure> {
        self.stage_remove(principal)?;
        self.submit_staged()
    }

    /// Rotate this member's keys with a Commit that also covers stored leave proposals.
    pub fn update(&mut self) -> Result<Committed, Failure> {
        self.stage_update()?;
        self.submit_staged()
    }

    /// Join the first usable Welcome addressed to this participant.
    ///
    /// The Welcome alone does not show who built the group: under [`PqPolicy::Required`] every
    /// other member stays unverified, and sending is refused, until its attestation arrives.
    pub fn join(&mut self, policy: PqPolicy) -> Result<GroupView, Failure> {
        if self.group_id.is_some() {
            return Err(ClientError::AlreadyInGroup.into());
        }
        self.require_key_for(policy)?;
        let mut last = Failure::NoWelcome;
        let mut examined = 0;
        'pages: while examined < MAX_WELCOMES_PER_JOIN {
            let page = self.relay.welcomes_page(
                self.member.principal(),
                self.welcome_cursor,
                PAGE_LIMIT,
            )?;
            if page.is_empty() {
                break;
            }
            for envelope in page {
                if envelope.seq <= self.welcome_cursor {
                    return Err(ClientError::Relay {
                        status: None,
                        code: "non_monotonic_sequence".to_owned(),
                    }
                    .into());
                }
                self.welcome_cursor = envelope.seq;
                examined += 1;
                if validate_group_id(&envelope.group_id).is_err() {
                    last = Failure::InvalidGroupId;
                    if examined >= MAX_WELCOMES_PER_JOIN {
                        break 'pages;
                    }
                    continue;
                }
                match envelope.blob().and_then(|bytes| self.member.join(&bytes)) {
                    Ok(_) if self.member.group_id_bytes() != Some(envelope.group_id.as_bytes()) => {
                        self.member.forget_group()?;
                        last = Failure::WelcomeGroupMismatch;
                    }
                    Ok(_) => {
                        self.group_id = Some(envelope.group_id);
                        self.cursor = envelope.seq;
                        self.own_digests.clear();
                        self.pq_policy = policy;
                        self.pq_verified.clear();
                        self.save()?;
                        return self
                            .group_view()?
                            .ok_or_else(|| ClientError::NotInGroup.into());
                    }
                    Err(error) => last = error.into(),
                }
                if examined >= MAX_WELCOMES_PER_JOIN {
                    break 'pages;
                }
            }
        }
        // Welcomes that could not be used are not examined again.
        self.save()?;
        Err(last)
    }

    fn ready_to_send(&self) -> Result<String, Failure> {
        let group_id = self.group_id()?;
        if self.pending.is_some() {
            return Err(Failure::PendingCommit);
        }
        Ok(group_id)
    }

    /// Encrypt `plaintext`, save the advanced ratchet, then post the ciphertext.
    ///
    /// Under [`PqPolicy::Required`] this is refused while any other member is unverified.
    pub fn send(&mut self, plaintext: &[u8]) -> Result<Sent, Failure> {
        if plaintext.len() > MAX_PLAINTEXT_BYTES {
            return Err(Failure::InputTooLarge);
        }
        if pq::is_attestation(plaintext) {
            return Err(Failure::ReservedPrefix);
        }
        self.ready_to_send()?;
        if self.pq_policy == PqPolicy::Required {
            let unverified = self.unverified()?;
            if !unverified.is_empty() {
                return Err(Failure::PqUnverified(unverified));
            }
        }
        self.send_bytes(plaintext)
    }

    fn send_bytes(&mut self, plaintext: &[u8]) -> Result<Sent, Failure> {
        let group_id = self.ready_to_send()?;
        self.member.retract_leave()?;
        if self.member.has_pending_proposals() {
            return Err(Failure::PendingProposals);
        }
        let epoch = self.member.epoch()?;
        let message = self.member.encrypt(plaintext)?;
        if message.len() > MAX_BLOB_BYTES {
            return Err(Failure::InputTooLarge);
        }
        let digest = sha256_hex(&message);
        self.remember_own(digest.clone());
        self.save()?;
        match self.relay.submit_message(&group_id, epoch, &message) {
            Ok(envelope) => Ok(Sent {
                seq: envelope.seq,
                epoch,
            }),
            Err(error) => {
                if refused(&error) {
                    self.forget_own(&digest);
                    self.save()?;
                }
                Err(error.into())
            }
        }
    }

    /// Post a proposal removing this member, then delete the group's keys from local state.
    ///
    /// The roster changes only when another member's Commit covers the proposal. Local keys are
    /// deleted as soon as the relay accepts the proposal, so this participant stops reading at
    /// once. A refusal leaves the group in place. An unknown outcome leaves the group in place
    /// with the proposal stored; run `leave` again.
    pub fn leave(&mut self) -> Result<Left, Failure> {
        let group_id = self.ready_to_send()?;
        let epoch = self.member.epoch()?;
        let proposal = self.member.leave()?;
        let digest = sha256_hex(&proposal);
        self.remember_own(digest);
        self.save()?;
        match self.relay.submit_message(&group_id, epoch, &proposal) {
            Ok(envelope) => {
                self.member.forget_group()?;
                self.group_id = None;
                self.own_digests.clear();
                self.pq_verified.clear();
                self.save()?;
                Ok(Left {
                    group_id,
                    proposal_seq: envelope.seq,
                })
            }
            Err(error) => {
                if refused(&error) {
                    self.member.retract_leave()?;
                    self.save()?;
                }
                Err(error.into())
            }
        }
    }

    fn apply(&mut self, seq: u64, kind: String, blob: Result<Vec<u8>, ClientError>) -> Event {
        let rejected = |kind: String, code: &str| Event::Rejected {
            seq,
            kind: if crate::is_plain_label(&kind) {
                kind
            } else {
                "unrecognized".to_owned()
            },
            code: code.to_owned(),
        };
        let processed = match blob.and_then(|bytes| self.member.process_detailed(&bytes)) {
            Ok(processed) => processed,
            Err(error) => return rejected(kind, error.code()),
        };
        let Processed {
            incoming,
            sender_leaf,
            added,
        } = processed;
        match incoming {
            Incoming::Application {
                sender: _,
                epoch,
                plaintext,
            } if pq::is_attestation(&plaintext) => {
                match self.check_attestation(sender_leaf, epoch, &plaintext) {
                    Ok((leaf, verified, pin)) => Event::PqAttestation {
                        seq,
                        sender: leaf.principal,
                        epoch,
                        alg: verified.alg,
                        key_id: verified.key_id,
                        pin,
                    },
                    Err(error) => rejected(kind, error.code()),
                }
            }
            Incoming::Application {
                sender,
                epoch,
                plaintext,
            } => Event::Application {
                seq,
                sender,
                epoch,
                plaintext,
                sender_pq_verified: sender_leaf.is_some_and(|leaf| self.is_verified(&leaf)),
            },
            Incoming::Commit {
                epoch,
                removed_self,
            } => {
                let added: Vec<String> =
                    added.into_iter().map(|(principal, _)| principal).collect();
                if let Err(error) = self.prune_verified(&added) {
                    return rejected(kind, error.code());
                }
                Event::Commit {
                    seq,
                    epoch,
                    removed_self,
                    added,
                }
            }
            Incoming::LeaveProposal { sender, epoch } => {
                Event::LeaveProposal { seq, sender, epoch }
            }
        }
    }

    /// Read envelopes after the cursor in relay order, apply them, settle a staged Commit, and
    /// save before returning.
    ///
    /// A rejected envelope is reported and reading continues. After a Commit removes this
    /// participant, later envelopes are reported as rejected and the group's keys are deleted.
    pub fn receive(&mut self) -> Result<Received, Failure> {
        let group_id = self.group_id()?;
        let mut events = Vec::new();
        let mut examined: usize = 0;
        let mut more = false;
        let mut removed = false;
        let mut settlement = self.pending.as_ref().map(|_| Settlement::Kept);
        let mut resubmits = 0;
        let mut added_now: Vec<String> = Vec::new();
        'settle: loop {
            loop {
                if examined >= MAX_EVENTS_PER_RECEIVE || events.len() >= MAX_EVENTS_PER_RECEIVE {
                    more = true;
                    break 'settle;
                }
                let budget_left = MAX_EVENTS_PER_RECEIVE - examined.max(events.len());
                let limit = PAGE_LIMIT.min(budget_left);
                let page = self.relay.envelopes(&group_id, self.cursor, limit)?;
                if page.is_empty() {
                    break;
                }
                for envelope in page {
                    if examined >= MAX_EVENTS_PER_RECEIVE || events.len() >= MAX_EVENTS_PER_RECEIVE
                    {
                        more = true;
                        break 'settle;
                    }
                    if envelope.seq <= self.cursor {
                        return Err(ClientError::Relay {
                            status: None,
                            code: "non_monotonic_sequence".to_owned(),
                        }
                        .into());
                    }
                    examined += 1;
                    self.cursor = envelope.seq;
                    if envelope.kind == "welcome" {
                        continue;
                    }
                    // The digest is trusted only once the bytes are seen to match it.
                    let blob = envelope.blob();
                    let own_pending_commit = blob.is_ok()
                        && self
                            .pending
                            .as_ref()
                            .is_some_and(|pending| pending.commit_sha256 == envelope.blob_sha256);
                    if own_pending_commit {
                        // The bytes matched our staged Commit's SHA-256; settle it regardless of
                        // the untrusted relay's `kind` label so a mislabeled envelope cannot strip
                        // the digest while stranding `pending_commit`.
                        self.forget_own(&envelope.blob_sha256);
                        let epoch = self.member.confirm_commit()?;
                        if let Some(pending) = self.pending.take() {
                            let added = own_added(&pending);
                            self.prune_verified(&added)?;
                            added_now.extend(added);
                        }
                        settlement = Some(Settlement::Committed);
                        events.push(Event::OwnCommit {
                            seq: envelope.seq,
                            epoch,
                        });
                        continue;
                    }
                    if blob.is_ok() && self.forget_own(&envelope.blob_sha256) {
                        continue;
                    }
                    let event = self.apply(envelope.seq, envelope.kind, blob);
                    if let Event::Commit { added, .. } = &event {
                        added_now.extend(added.iter().cloned());
                    }
                    if matches!(event, Event::Commit { .. })
                        && let Some(pending) = self.pending.take()
                    {
                        // Another Commit verified and took this epoch, and merging it cleared
                        // the staged one in MLS. A Commit that does not verify (forged,
                        // replayed, or garbage labelled `commit`) leaves the staged Commit in
                        // place: it is offered again below, and dropped only if the relay keeps
                        // refusing it.
                        self.forget_own(&pending.commit_sha256);
                        settlement = Some(Settlement::Discarded);
                    }
                    removed |= matches!(
                        event,
                        Event::Commit {
                            removed_self: true,
                            ..
                        }
                    );
                    events.push(event);
                }
            }
            if removed || self.pending.is_none() {
                break;
            }
            if resubmits == MAX_RESUBMITS {
                self.drop_pending()?;
                settlement = Some(Settlement::Discarded);
                break;
            }
            resubmits += 1;
            let staged = self.pending.as_ref().map(own_added).unwrap_or_default();
            match self.post_pending()? {
                Posted::Committed(_) => {
                    self.prune_verified(&staged)?;
                    added_now.extend(staged);
                    settlement = Some(Settlement::Committed);
                }
                Posted::Refused(_) => settlement = Some(Settlement::Discarded),
                Posted::Unknown(_) => break,
                // The epoch moved: read on to learn which Commit took it.
                Posted::Conflict(_) => {}
            }
        }
        if removed {
            self.member.forget_group()?;
            self.group_id = None;
            self.pending = None;
            self.own_digests.clear();
            self.pq_verified.clear();
        }
        self.save()?;
        Ok(Received {
            events,
            more,
            settlement,
            group: self.group_view()?,
            attestation_due: self.attestation_due(&added_now),
        })
    }
}
