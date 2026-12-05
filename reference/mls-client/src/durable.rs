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
//! [`crate::store`].

use std::fmt;
use std::path::Path;
use std::time::Duration;

use sha2::{Digest, Sha256};
use zeroize::Zeroize as _;

use crate::engine::{ClientError, Incoming, Member, PendingCommit, Suite, validate_principal};
use crate::relay::{RelayClient, is_epoch_conflict, loopback_origin};
use crate::store::{
    AtRest, Protection, STATE_FORMAT, SavedCommit, SavedState, SavedWelcome, StateDir, StoreError,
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
    },
    /// Another member's Commit, verified and merged.
    Commit {
        seq: u64,
        epoch: u64,
        removed_self: bool,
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

fn validate_group_id(group_id: &str) -> Result<(), Failure> {
    let valid = !group_id.is_empty()
        && group_id.len() <= 128
        && group_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b':'));
    if valid {
        Ok(())
    } else {
        Err(Failure::InvalidGroupId)
    }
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
}

impl Drop for Participant {
    /// Overwrite the seed copy this struct holds. `openmls` keeps its own copies of key material.
    fn drop(&mut self) {
        self.seed.zeroize();
    }
}

impl Participant {
    /// Create a new identity in a new private state directory. Nothing is sent to the relay.
    pub fn init(
        path: &Path,
        principal: &str,
        relay: &str,
        protection: Protection,
    ) -> Result<Self, Failure> {
        validate_principal(principal)?;
        let relay = RelayClient::loopback(relay, RELAY_TIMEOUT)?;
        let dir = StateDir::create(path, protection)?;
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
        };
        participant.save()?;
        Ok(participant)
    }

    /// Load an identity saved by an earlier process run.
    pub fn open(path: &Path, protection: Protection) -> Result<Self, Failure> {
        let dir = StateDir::open(path, protection)?;
        let mut saved = dir.load()?;
        let restored = Self::restore(dir, &saved);
        saved.wipe();
        restored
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
        let relay = RelayClient::loopback(&saved.relay, RELAY_TIMEOUT)?;
        let member = Member::restore(&saved.principal, seed, entries, saved.group_id.as_deref())?;
        if member.has_pending_commit() != saved.pending_commit.is_some()
            || saved.own_digests.len() > MAX_OWN_DIGESTS
        {
            return Err(StoreError::Corrupt.into());
        }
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
            principal: self.member.principal().to_owned(),
            seed_b64: encode_base64(&self.seed),
            relay: self.relay.base_url().to_owned(),
            group_id: self.group_id.clone(),
            cursor: self.cursor,
            welcome_cursor: self.welcome_cursor,
            own_digests: self.own_digests.clone(),
            pending_commit: self.pending.clone(),
            storage,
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
        }))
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
        })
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
    pub fn create_group(&mut self, group_id: &str, suite: Suite) -> Result<GroupView, Failure> {
        if self.group_id.is_some() {
            return Err(ClientError::AlreadyInGroup.into());
        }
        validate_group_id(group_id)?;
        self.member.create_group(group_id, suite)?;
        if let Err(error) = self.relay.create_group(group_id, suite) {
            self.member.forget_group()?;
            return Err(error.into());
        }
        self.group_id = Some(group_id.to_owned());
        self.cursor = 0;
        self.own_digests.clear();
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
                self.pending = None;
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
    pub fn join(&mut self) -> Result<GroupView, Failure> {
        if self.group_id.is_some() {
            return Err(ClientError::AlreadyInGroup.into());
        }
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
                match envelope.blob().and_then(|bytes| self.member.join(&bytes)) {
                    Ok(_) if self.member.group_id().as_ref() != Some(&envelope.group_id) => {
                        self.member.forget_group()?;
                        last = Failure::WelcomeGroupMismatch;
                    }
                    Ok(_) => {
                        self.group_id = Some(envelope.group_id);
                        self.cursor = envelope.seq;
                        self.own_digests.clear();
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
    pub fn send(&mut self, plaintext: &[u8]) -> Result<Sent, Failure> {
        if plaintext.len() > MAX_PLAINTEXT_BYTES {
            return Err(Failure::InputTooLarge);
        }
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
        match blob.and_then(|bytes| self.member.process(&bytes)) {
            Ok(Incoming::Application {
                sender,
                epoch,
                plaintext,
            }) => Event::Application {
                seq,
                sender,
                epoch,
                plaintext,
            },
            Ok(Incoming::Commit {
                epoch,
                removed_self,
            }) => Event::Commit {
                seq,
                epoch,
                removed_self,
            },
            Ok(Incoming::LeaveProposal { sender, epoch }) => {
                Event::LeaveProposal { seq, sender, epoch }
            }
            Err(error) => Event::Rejected {
                seq,
                kind: if crate::is_plain_label(&kind) {
                    kind
                } else {
                    "unrecognized".to_owned()
                },
                code: error.code().to_owned(),
            },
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
        let mut more = false;
        let mut removed = false;
        let mut settlement = self.pending.as_ref().map(|_| Settlement::Kept);
        let mut resubmits = 0;
        'settle: loop {
            loop {
                if events.len() >= MAX_EVENTS_PER_RECEIVE {
                    more = true;
                    break 'settle;
                }
                let limit = PAGE_LIMIT.min(MAX_EVENTS_PER_RECEIVE - events.len());
                let page = self.relay.envelopes(&group_id, self.cursor, limit)?;
                if page.is_empty() {
                    break;
                }
                for envelope in page {
                    if envelope.seq <= self.cursor {
                        return Err(ClientError::Relay {
                            status: None,
                            code: "non_monotonic_sequence".to_owned(),
                        }
                        .into());
                    }
                    self.cursor = envelope.seq;
                    if envelope.kind == "welcome" {
                        continue;
                    }
                    // The digest is trusted only once the bytes are seen to match it.
                    let blob = envelope.blob();
                    if blob.is_ok() && self.forget_own(&envelope.blob_sha256) {
                        let own_commit = self
                            .pending
                            .as_ref()
                            .is_some_and(|pending| pending.commit_sha256 == envelope.blob_sha256);
                        if own_commit && envelope.kind == "commit" {
                            let epoch = self.member.confirm_commit()?;
                            self.pending = None;
                            settlement = Some(Settlement::Committed);
                            events.push(Event::OwnCommit {
                                seq: envelope.seq,
                                epoch,
                            });
                        }
                        continue;
                    }
                    let event = self.apply(envelope.seq, envelope.kind, blob);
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
            match self.post_pending()? {
                Posted::Committed(_) => settlement = Some(Settlement::Committed),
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
        }
        self.save()?;
        Ok(Received {
            events,
            more,
            settlement,
            group: self.group_view()?,
        })
    }
}
