//! One participant's MLS state for one of three ciphersuites: a hybrid-KEM post-quantum suite
//! with Ed25519 signatures (the default), a post-quantum suite with ML-DSA-65 signatures, or RFC
//! 9420 suite `0x0001`.

use std::fmt;

use agentciv_archive::issue::MlDsaRandomness;
use agentciv_archive::{SealAlgorithm, SealKey};
use ed25519_dalek::Signer as _;
use openmls::prelude::tls_codec::Deserialize as _;
use openmls::prelude::{
    BasicCredential, Capabilities, Ciphersuite, CredentialType, CredentialWithKey, ExtensionType,
    GroupId, KeyPackage, KeyPackageIn, LeafNodeIndex, LeafNodeLifetimePolicy, MlsGroup,
    MlsGroupCreateConfig, MlsGroupJoinConfig, MlsMessageBodyIn, MlsMessageIn,
    ProcessedMessageContent, Proposal, ProtocolVersion, Sender, StagedWelcome,
};
use openmls::treesync::{LeafNode, RatchetTree};
use openmls_libcrux_crypto::Provider;
use openmls_traits::OpenMlsProvider;
use openmls_traits::random::OpenMlsRand as _;
use openmls_traits::signatures::{Signer, SignerError};
use openmls_traits::types::SignatureScheme;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

/// RFC 9420 `ProtocolVersion` `mls10`.
const MLS10: u16 = 0x0001;
/// RFC 9420 `WireFormat` `mls_key_package`.
const WIRE_FORMAT_KEY_PACKAGE: u16 = 0x0005;

/// Private-use extension type (RFC 9420 section 17.3, `0xF000` to `0xFFFF`) that every leaf this
/// client builds lists in its capabilities. It names the key-derivation generation, not a
/// protocol feature, and carries no extension data.
///
/// `openmls` 0.10 (`openmls_libcrux_crypto` 0.5) derives post-quantum HPKE key pairs from a
/// secret differently from 0.9.2 (`openmls_libcrux_crypto` 0.4.0) while keeping the same suite
/// code points. A leaf from the earlier client therefore names the same suite and still verifies,
/// but its path keys do not match what this client derives, and the group breaks at the first
/// Commit that touches it. The earlier client never listed this type, so its KeyPackages and
/// leaves are refused up front under the post-quantum suites ([`ClientError::IncompatibleKeyPackage`]).
pub const DERIVATION_GENERATION_EXTENSION: u16 = 0xF0A2;

/// Fixed creation time recorded in the archive key that signs ML-DSA-65 leaves. The key never
/// leaves this process as a key file; the time is only a field the archive key type requires.
const LEAF_KEY_CREATED_AT: &str = "2026-12-05T00:00:00Z";

/// Domain label for deriving the ML-DSA-65 leaf key seed from the participant seed.
const MLDSA_LEAF_SEED_LABEL: &[u8] = b"agentciv-mls leaf ml-dsa-65 seed v1\n";

/// An MLS ciphersuite this client offers and accepts. A group uses exactly one; it is fixed when
/// the group is created, and every KeyPackage added to it must name the same suite.
///
/// RC.2 moved these suites to the identifiers requested by `draft-ietf-mls-pq-ciphersuites-08`.
/// RC.3 still emits those identifiers.
/// IANA assignment and independently maintained PQ wire interoperability remain open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Suite {
    /// ML-KEM-768 + X25519 hybrid KEM (HPKE KEM `0x647a`, `MLKEM768-X25519` of
    /// `draft-ietf-hpke-pq`), AES-128-GCM, SHA-256, Ed25519. Confidentiality is hybrid
    /// post-quantum; MLS authentication (Ed25519) is classical. Draft wire ID `0x0010`.
    Hybrid,
    /// ML-KEM-768 (HPKE KEM `0x0041`), AES-256-GCM, SHA-384, ML-DSA-65. Confidentiality and MLS
    /// authentication are both post-quantum and neither is hybrid: no classical component
    /// remains if ML-KEM or ML-DSA is broken. Draft wire ID `0x0021`.
    MlDsa65,
    /// RFC 9420 `0x0001`: DHKEM(X25519), AES-128-GCM, SHA-256, Ed25519. Classical only.
    Classical,
}

impl Suite {
    /// Every suite this client offers, most preferred first.
    pub const ALL: [Suite; 3] = [Suite::Hybrid, Suite::MlDsa65, Suite::Classical];
    /// The suite used for new groups and KeyPackages unless another is chosen.
    pub const DEFAULT: Suite = Suite::Hybrid;

    /// MLS ciphersuite code point carried on the wire.
    pub const fn id(self) -> u16 {
        match self {
            Self::Hybrid => 0x0010,
            Self::MlDsa65 => 0x0021,
            Self::Classical => 0x0001,
        }
    }

    /// The code point `draft-ietf-mls-pq-ciphersuites-08` requests from IANA for this suite's
    /// algorithms (not yet assigned), or the RFC 9420 code point.
    pub const fn draft_id(self) -> u16 {
        self.id()
    }

    /// Relay ciphersuite tag.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Hybrid => "MLS_128_MLKEM768X25519_AES128GCM_SHA256_Ed25519",
            Self::MlDsa65 => "MLS_192_MLKEM768_AES256GCM_SHA384_MLDSA65",
            Self::Classical => "MLS_128_DHKEMX25519_AES128GCM_SHA256_Ed25519",
        }
    }

    /// Short command-line name.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Hybrid => "hybrid",
            Self::MlDsa65 => "mldsa65",
            Self::Classical => "classical",
        }
    }

    /// Whether group secrets stay confidential against a quantum attacker who records traffic.
    pub const fn pq_confidentiality(self) -> bool {
        matches!(self, Self::Hybrid | Self::MlDsa65)
    }

    /// Whether MLS credentials and every MLS signature are post-quantum (ML-DSA-65).
    pub const fn pq_authentication(self) -> bool {
        matches!(self, Self::MlDsa65)
    }

    /// Whether the code point is assigned by RFC 9420 (`rfc9420`) or a provisional draft
    /// identifier that a later draft could change (`provisional`).
    pub const fn codepoint_status(self) -> &'static str {
        match self {
            Self::Hybrid | Self::MlDsa65 => "provisional",
            Self::Classical => "rfc9420",
        }
    }

    /// Exact length of every HPKE public key (init and encryption keys) in this suite: the
    /// hybrid key is an ML-KEM-768 key (1184 bytes) followed by an X25519 key (32 bytes).
    pub const fn hpke_public_key_len(self) -> usize {
        match self {
            Self::Hybrid => 1216,
            Self::MlDsa65 => 1184,
            Self::Classical => 32,
        }
    }

    /// Whether `openmls` 0.10 derives this suite's HPKE key pairs differently from 0.9.2, so a
    /// leaf from the earlier client is refused (see [`DERIVATION_GENERATION_EXTENSION`]).
    pub const fn derivation_changed(self) -> bool {
        matches!(self, Self::Hybrid | Self::MlDsa65)
    }

    /// The suite with code point `id`, if this client offers it.
    pub fn from_id(id: u16) -> Option<Self> {
        Self::ALL.into_iter().find(|suite| suite.id() == id)
    }

    /// The suite with relay tag `name`, if this client offers it.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|suite| suite.name() == name)
    }

    /// The suite with command-line name `label`, if this client offers it.
    pub fn from_label(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|suite| suite.label() == label)
    }

    fn ciphersuite(self) -> Ciphersuite {
        match self {
            Self::Hybrid => Ciphersuite::MLS_128_MLKEM768X25519_AES128GCM_SHA256_Ed25519,
            Self::MlDsa65 => Ciphersuite::MLS_192_MLKEM768_AES256GCM_SHA384_MLDSA65,
            Self::Classical => Ciphersuite::MLS_128_DHKEMX25519_AES128GCM_SHA256_Ed25519,
        }
    }

    /// Leaf capabilities: every offered suite, basic credentials, and the derivation generation
    /// marker, so a KeyPackage advertises what this client supports. A group still runs on
    /// exactly one suite.
    fn capabilities() -> Capabilities {
        let suites: Vec<Ciphersuite> = Self::ALL.into_iter().map(Self::ciphersuite).collect();
        Capabilities::new(
            None,
            Some(&suites),
            Some(&[ExtensionType::Unknown(DERIVATION_GENERATION_EXTENSION)]),
            None,
            Some(&[CredentialType::Basic]),
        )
    }
}

impl fmt::Display for Suite {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

/// Length announced by the RFC 9420 variable-length prefix at the start of `bytes`, if any.
fn vl_prefix_len(bytes: &[u8]) -> Option<usize> {
    let first = *bytes.first()?;
    let width = match first >> 6 {
        0 => 1,
        1 => 2,
        2 => 4,
        _ => return None,
    };
    let prefix = bytes.get(..width)?;
    let mut value = usize::from(first & 0x3f);
    for byte in &prefix[1..] {
        value = (value << 8) | usize::from(*byte);
    }
    Some(value)
}

/// Check that a serialized structure whose first field is an HPKE public key (a `LeafNode`, a
/// `ParentNode`, or an `HPKEPublicKey` itself) carries a key of exactly the suite's length.
///
/// `libcrux-kem` 0.0.9 panicked when it decoded an X-Wing public key shorter than 1184 bytes
/// (RUSTSEC-2026-0331). The locked `libcrux-kem` 0.0.12 returns an error instead, but a wrong
/// length is still refused here first, with a stated reason, for every peer key this client may
/// encrypt to.
fn check_hpke_key(serialized: &[u8], suite: Suite, what: &str) -> Result<(), String> {
    match vl_prefix_len(serialized) {
        Some(len) if len == suite.hpke_public_key_len() => Ok(()),
        Some(len) => Err(format!(
            "{what} HPKE key is {len} bytes, expected {} for {}",
            suite.hpke_public_key_len(),
            suite.label()
        )),
        None => Err(format!("{what} HPKE key is malformed")),
    }
}

fn serialized(value: &impl openmls::prelude::tls_codec::Serialize) -> Result<Vec<u8>, String> {
    value.tls_serialize_detached().map_err(debug_detail)
}

/// Whether a leaf lists [`DERIVATION_GENERATION_EXTENSION`] in its capabilities.
fn has_generation_marker(leaf: &LeafNode) -> bool {
    leaf.capabilities()
        .extensions()
        .contains(&ExtensionType::Unknown(DERIVATION_GENERATION_EXTENSION))
}

/// Check every leaf and parent encryption key of a ratchet tree, and, under a suite whose key
/// derivation changed, that every leaf comes from a client of this derivation generation.
///
/// A malformed key is reported through `key_error`; a leaf of the earlier generation as
/// [`ClientError::IncompatibleMember`].
fn check_tree(
    tree: &RatchetTree,
    suite: Suite,
    key_error: fn(String) -> ClientError,
) -> Result<(), ClientError> {
    let mut seen_principals = std::collections::BTreeSet::new();
    for leaf in tree.leaves() {
        check_hpke_key(&serialized(leaf).map_err(key_error)?, suite, "leaf").map_err(key_error)?;
        let credential_bytes = leaf.credential().serialized_content();
        let principal = std::str::from_utf8(credential_bytes)
            .map_err(|_| key_error("leaf credential is not UTF-8".to_owned()))?;
        if validate_principal(principal).is_err() {
            return Err(key_error("leaf credential principal is invalid".to_owned()));
        }
        if !seen_principals.insert(principal) {
            return Err(key_error(
                "ratchet tree contains duplicate principal".to_owned(),
            ));
        }
        if suite.derivation_changed() && !has_generation_marker(leaf) {
            return Err(ClientError::IncompatibleMember(principal.to_owned()));
        }
    }
    for parent in tree.parents() {
        check_hpke_key(&serialized(parent).map_err(key_error)?, suite, "parent")
            .map_err(key_error)?;
    }
    Ok(())
}

/// Typed client failures. Codes are stable strings; details never contain plaintext.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClientError {
    /// A participant identifier is empty, too long, or uses characters the relay rejects.
    InvalidPrincipal,
    /// Bytes do not decode as the expected RFC 9420 message.
    MalformedMessage(String),
    /// A KeyPackage or Welcome uses a ciphersuite this client does not offer.
    UnsupportedCiphersuite(u16),
    /// A KeyPackage's suite is supported but differs from the group's: a group cannot mix suites.
    CiphersuiteMismatch { group: u16, key_package: u16 },
    /// A KeyPackage failed signature or lifetime validation.
    InvalidKeyPackage(String),
    /// A KeyPackage's credential does not name the principal it was fetched for.
    KeyPackageIdentityMismatch,
    /// The KeyPackage carries a retired PQ suite ID or lacks the required derivation marker.
    /// Its peer must publish a fresh KeyPackage.
    IncompatibleKeyPackage,
    /// A Welcome's or Commit's tree holds a leaf, named here, from a client of the earlier
    /// key-derivation generation.
    IncompatibleMember(String),
    /// No active group, or the member has been removed.
    NotInGroup,
    /// The member already holds a group.
    AlreadyInGroup,
    /// The named principal is not a member.
    UnknownMember,
    /// MLS rejected a message: wrong epoch, forged, replayed, or undecryptable.
    Rejected(String),
    /// Joining from a Welcome failed.
    WelcomeRejected(String),
    /// Local MLS state operation failed.
    State(String),
    /// Relay transport or protocol failure, with the relay problem code when present.
    Relay { status: Option<u16>, code: String },
    /// The relay's epoch disagrees with local MLS state.
    EpochMismatch { local: u64, relay: u64 },
}

impl ClientError {
    /// Stable machine-readable code.
    pub fn code(&self) -> &str {
        match self {
            Self::InvalidPrincipal => "invalid_principal",
            Self::MalformedMessage(_) => "malformed_message",
            Self::UnsupportedCiphersuite(_) => "unsupported_ciphersuite",
            Self::CiphersuiteMismatch { .. } => "ciphersuite_mismatch",
            Self::InvalidKeyPackage(_) => "invalid_key_package",
            Self::KeyPackageIdentityMismatch => "key_package_identity_mismatch",
            Self::IncompatibleKeyPackage => "key_package_incompatible",
            Self::IncompatibleMember(_) => "member_incompatible",
            Self::NotInGroup => "not_in_group",
            Self::AlreadyInGroup => "already_in_group",
            Self::UnknownMember => "unknown_member",
            Self::Rejected(_) => "message_rejected",
            Self::WelcomeRejected(_) => "welcome_rejected",
            Self::State(_) => "state_error",
            Self::Relay { code, .. } => code,
            Self::EpochMismatch { .. } => "epoch_mismatch",
        }
    }
}

impl fmt::Display for ClientError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MalformedMessage(detail)
            | Self::InvalidKeyPackage(detail)
            | Self::Rejected(detail)
            | Self::WelcomeRejected(detail)
            | Self::IncompatibleMember(detail)
            | Self::State(detail) => write!(formatter, "{}: {detail}", self.code()),
            Self::UnsupportedCiphersuite(suite) => {
                write!(formatter, "{}: 0x{suite:04x}", self.code())
            }
            Self::CiphersuiteMismatch { group, key_package } => write!(
                formatter,
                "{}: group 0x{group:04x}, key package 0x{key_package:04x}",
                self.code()
            ),
            Self::Relay { status, code } => match status {
                Some(status) => write!(formatter, "relay {status}: {code}"),
                None => write!(formatter, "relay: {code}"),
            },
            Self::EpochMismatch { local, relay } => {
                write!(formatter, "{}: local {local}, relay {relay}", self.code())
            }
            _ => formatter.write_str(self.code()),
        }
    }
}

impl std::error::Error for ClientError {}

fn debug_detail(error: impl fmt::Debug) -> String {
    format!("{error:?}")
}

/// Check a relay `group_id`: 1 to 128 ASCII bytes of `[A-Za-z0-9._:-]`, excluding `.` and `..`.
pub fn is_valid_group_id(group_id: &str) -> bool {
    !group_id.is_empty()
        && group_id.len() <= 128
        && !matches!(group_id, "." | "..")
        && group_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b':'))
}

/// Check a relay `principal_id`: 1 to 128 ASCII bytes of `[A-Za-z0-9._:@#-]`, excluding `.` and `..`.
pub fn validate_principal(principal: &str) -> Result<(), ClientError> {
    let valid = !principal.is_empty()
        && principal.len() <= 128
        && !matches!(principal, "." | "..")
        && principal.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b':' | b'@' | b'#')
        });
    if valid {
        Ok(())
    } else {
        Err(ClientError::InvalidPrincipal)
    }
}

/// An Ed25519 signing identity used for MLS credentials and leaf signatures.
pub struct Ed25519Identity {
    key: ed25519_dalek::SigningKey,
}

impl Ed25519Identity {
    /// Build from a 32-byte Ed25519 secret key (RFC 8032 seed).
    pub fn from_seed(seed: [u8; 32]) -> Self {
        Self {
            key: ed25519_dalek::SigningKey::from_bytes(&seed),
        }
    }

    /// Raw 32-byte Ed25519 public key.
    pub fn public_key(&self) -> [u8; 32] {
        self.key.verifying_key().to_bytes()
    }

    /// `hex(SHA-256("ed25519:" || public_key))`, the same `key_id` rule as other AgentCiv records.
    pub fn key_id(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(b"ed25519:");
        hasher.update(self.public_key());
        hex(&hasher.finalize())
    }
}

impl Signer for Ed25519Identity {
    fn sign(&self, payload: &[u8]) -> Result<Vec<u8>, SignerError> {
        Ok(self.key.sign(payload).to_bytes().to_vec())
    }

    fn signature_scheme(&self) -> SignatureScheme {
        SignatureScheme::ED25519
    }
}

/// An ML-DSA-65 (FIPS 204) signing identity used for MLS credentials and leaf signatures under
/// [`Suite::MlDsa65`].
///
/// Its FIPS 204 key-generation seed is `SHA-256(label || seed)` of the participant's 32-byte
/// seed, so the seed stays the one secret that recreates the participant. An attacker who
/// recovers the Ed25519 signing scalar with a quantum computer does not learn the seed (it is
/// hashed with SHA-512 before use) and so cannot derive this key. Signing is hedged (fresh
/// randomness per signature) with an empty context, as MLS requires; the key and its encoding
/// come from the archive crate's ML-DSA-65 code, and `openmls`'s libcrux provider verifies.
pub struct MlDsa65Identity {
    key: SealKey,
}

impl MlDsa65Identity {
    /// Derive the leaf key from the participant's seed.
    pub fn derive(seed: &[u8; 32]) -> Result<Self, ClientError> {
        let mut hasher = Sha256::new();
        hasher.update(MLDSA_LEAF_SEED_LABEL);
        hasher.update(seed);
        let derived: Zeroizing<[u8; 32]> = Zeroizing::new(hasher.finalize().into());
        SealKey::from_private_key(
            SealAlgorithm::MlDsa65,
            derived.as_slice(),
            LEAF_KEY_CREATED_AT,
        )
        .map(|key| Self { key })
        .map_err(|error| ClientError::State(debug_detail(error)))
    }

    /// The 1,952-byte encoded ML-DSA-65 verification key.
    pub fn public_key(&self) -> &[u8] {
        self.key.pubkey()
    }
}

impl Signer for MlDsa65Identity {
    fn sign(&self, payload: &[u8]) -> Result<Vec<u8>, SignerError> {
        self.key
            .sign(payload, MlDsaRandomness::Hedged)
            .map_err(|_| SignerError::SigningError)
    }

    fn signature_scheme(&self) -> SignatureScheme {
        SignatureScheme::MLDSA65
    }
}

/// The two signature keys of one participant; a suite selects which one signs.
struct LeafKeys {
    ed25519: Ed25519Identity,
    mldsa65: MlDsa65Identity,
}

/// The signer a suite uses, borrowed from [`LeafKeys`].
enum LeafSigner<'a> {
    Ed25519(&'a Ed25519Identity),
    MlDsa65(&'a MlDsa65Identity),
}

impl Signer for LeafSigner<'_> {
    fn sign(&self, payload: &[u8]) -> Result<Vec<u8>, SignerError> {
        match self {
            Self::Ed25519(identity) => identity.sign(payload),
            Self::MlDsa65(identity) => identity.sign(payload),
        }
    }

    fn signature_scheme(&self) -> SignatureScheme {
        match self {
            Self::Ed25519(identity) => identity.signature_scheme(),
            Self::MlDsa65(identity) => identity.signature_scheme(),
        }
    }
}

impl LeafKeys {
    fn new(seed: [u8; 32]) -> Result<Self, ClientError> {
        Ok(Self {
            mldsa65: MlDsa65Identity::derive(&seed)?,
            ed25519: Ed25519Identity::from_seed(seed),
        })
    }

    fn signer(&self, suite: Suite) -> LeafSigner<'_> {
        match suite {
            Suite::MlDsa65 => LeafSigner::MlDsa65(&self.mldsa65),
            Suite::Hybrid | Suite::Classical => LeafSigner::Ed25519(&self.ed25519),
        }
    }

    fn public_key(&self, suite: Suite) -> Vec<u8> {
        match suite {
            Suite::MlDsa65 => self.mldsa65.public_key().to_vec(),
            Suite::Hybrid | Suite::Classical => self.ed25519.public_key().to_vec(),
        }
    }

    fn credential(&self, principal: &str, suite: Suite) -> CredentialWithKey {
        CredentialWithKey {
            credential: BasicCredential::new(principal.as_bytes().to_vec()).into(),
            signature_key: self.public_key(suite).into(),
        }
    }
}

fn active(group: &mut Option<MlsGroup>) -> Result<&mut MlsGroup, ClientError> {
    match group {
        Some(group) if group.is_active() => Ok(group),
        _ => Err(ClientError::NotInGroup),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A Commit staged locally but not yet accepted by the relay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingCommit {
    /// Epoch the Commit was built on; the relay `expected_epoch`.
    pub from_epoch: u64,
    /// Serialized `MLSMessage` carrying the Commit (a `PrivateMessage`).
    pub commit: Vec<u8>,
    /// Serialized `MLSMessage` Welcome and its recipient, for an add.
    pub welcome: Option<(String, Vec<u8>)>,
}

/// Result of processing one relay envelope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Incoming {
    /// A decrypted application message. `plaintext` is untrusted peer input.
    Application {
        sender: String,
        epoch: u64,
        plaintext: Vec<u8>,
    },
    /// A Commit was verified and merged; the group is now at `epoch`.
    Commit { epoch: u64, removed_self: bool },
    /// `sender` proposed its own removal. The proposal is stored and takes effect only when a
    /// member's next Commit covers it. Until then this member cannot send application messages.
    LeaveProposal { sender: String, epoch: u64 },
}

/// One leaf of the current roster.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RosterEntry {
    /// Leaf index in the ratchet tree.
    pub leaf: u32,
    /// The relay `principal_id` in the leaf's credential.
    pub principal: String,
    /// The leaf's MLS signature key: Ed25519, or ML-DSA-65 under [`Suite::MlDsa65`].
    pub signature_key: Vec<u8>,
}

fn entry(member: &openmls::group::Member) -> RosterEntry {
    RosterEntry {
        leaf: member.index.u32(),
        principal: String::from_utf8_lossy(member.credential.serialized_content()).into(),
        signature_key: member.signature_key.clone(),
    }
}

/// [`Incoming`] with what [`Member::process_detailed`] learned about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Processed {
    pub incoming: Incoming,
    /// The sending member's leaf, for a message sent by a member.
    pub sender_leaf: Option<RosterEntry>,
    /// Principal and MLS signature key of each member a Commit added.
    pub added: Vec<(String, Vec<u8>)>,
}

/// One `openmls` storage entry: an opaque key and value. Values hold private key material.
pub type StorageEntry = (Vec<u8>, Vec<u8>);

/// Draw a fresh 32-byte Ed25519 seed from the MLS provider's random source.
pub fn generate_seed() -> Result<[u8; 32], ClientError> {
    Provider::new()
        .map_err(|error| ClientError::State(debug_detail(error)))?
        .rand()
        .random_array()
        .map_err(|error| ClientError::State(debug_detail(error)))
}

/// One participant: Ed25519 and ML-DSA-65 signature keys, `openmls` provider state, and at most
/// one group.
pub struct Member {
    principal: String,
    keys: LeafKeys,
    provider: Provider,
    group: Option<MlsGroup>,
}

impl Member {
    /// Create a participant whose credential identity is `principal`.
    pub fn new(principal: &str, seed: [u8; 32]) -> Result<Self, ClientError> {
        validate_principal(principal)?;
        let keys = LeafKeys::new(seed)?;
        let provider = Provider::new().map_err(|error| ClientError::State(debug_detail(error)))?;
        Ok(Self {
            principal: principal.to_owned(),
            keys,
            provider,
            group: None,
        })
    }

    /// Rebuild a participant from entries written by [`Member::export_state`].
    ///
    /// `group_id` names the group to load, if the saved participant held one. A group id with no
    /// loadable group in `entries` is an error, so a truncated or mismatched state is not mistaken
    /// for a participant without a group.
    pub fn restore(
        principal: &str,
        seed: [u8; 32],
        entries: Vec<StorageEntry>,
        group_id: Option<&str>,
    ) -> Result<Self, ClientError> {
        let mut member = Self::new(principal, seed)?;
        member
            .provider
            .storage()
            .values
            .write()
            .map_err(|_| ClientError::State("storage lock poisoned".to_owned()))?
            .extend(entries);
        if let Some(group_id) = group_id {
            let group = MlsGroup::load(
                member.provider.storage(),
                &GroupId::from_slice(group_id.as_bytes()),
            )
            .map_err(|error| ClientError::State(debug_detail(error)))?
            .ok_or_else(|| ClientError::State("saved group state is missing".to_owned()))?;
            let id = u16::from(group.ciphersuite());
            let suite = Suite::from_id(id).ok_or(ClientError::UnsupportedCiphersuite(id))?;
            if group.own_leaf_node().is_some_and(|leaf| {
                leaf.credential().serialized_content() != principal.as_bytes()
                    || leaf.signature_key().as_slice() != member.keys.public_key(suite)
            }) {
                return Err(ClientError::State(
                    "saved group state belongs to another identity".to_owned(),
                ));
            }
            member.group = Some(group);
        }
        Ok(member)
    }

    /// Every `openmls` storage entry, sorted by key.
    ///
    /// The entries hold private keys and epoch secrets. Together with the seed they are the whole
    /// participant: whoever reads them can read and send as this member.
    pub fn export_state(&self) -> Result<Vec<StorageEntry>, ClientError> {
        let mut entries: Vec<StorageEntry> = self
            .provider
            .storage()
            .values
            .read()
            .map_err(|_| ClientError::State("storage lock poisoned".to_owned()))?
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        entries.sort();
        Ok(entries)
    }

    /// Whether a Commit staged by this member has been neither merged nor discarded.
    pub fn has_pending_commit(&self) -> bool {
        self.group
            .as_ref()
            .is_some_and(|group| group.pending_commit().is_some())
    }

    /// Whether stored proposals wait for a Commit.
    pub fn has_pending_proposals(&self) -> bool {
        self.group
            .as_ref()
            .is_some_and(MlsGroup::has_pending_proposals)
    }

    /// Stage this member's own removal as a serialized Remove proposal (a `PrivateMessage`).
    ///
    /// A member cannot commit its own removal. The proposal takes effect when another member's
    /// Commit covers it.
    pub fn leave(&mut self) -> Result<Vec<u8>, ClientError> {
        let suite = self.suite()?;
        let provider = &self.provider;
        let signer = self.keys.signer(suite);
        let group = active(&mut self.group)?;
        group
            .leave_group(provider, &signer)
            .map_err(|error| ClientError::State(debug_detail(error)))?
            .to_bytes()
            .map_err(|error| ClientError::State(debug_detail(error)))
    }

    /// Drop this member's own stored removal proposals after the relay refused to carry one.
    ///
    /// Other members' stored proposals are kept: a later Commit may reference them.
    pub fn retract_leave(&mut self) -> Result<(), ClientError> {
        let provider = &self.provider;
        let group = active(&mut self.group)?;
        let own = group.own_leaf_index();
        let references: Vec<_> = group
            .pending_proposals()
            .filter(|proposal| matches!(proposal.sender(), Sender::Member(leaf) if *leaf == own))
            .map(|proposal| proposal.proposal_reference_ref().clone())
            .collect();
        for reference in references {
            group
                .remove_pending_proposal(provider.storage(), &reference)
                .map_err(|error| ClientError::State(debug_detail(error)))?;
        }
        Ok(())
    }

    /// The MLS group id of the held group, as text.
    pub fn group_id(&self) -> Option<String> {
        self.group
            .as_ref()
            .map(|group| String::from_utf8_lossy(group.group_id().as_slice()).into_owned())
    }

    /// Raw RFC 9420 group identifier bytes for exact byte-level binding checks.
    pub fn group_id_bytes(&self) -> Option<&[u8]> {
        self.group.as_ref().map(|group| group.group_id().as_slice())
    }

    /// Delete the held group's keys and secrets from this member's storage, active or not.
    ///
    /// The member can no longer read or send in that group. Roster membership is unchanged: only a
    /// Commit removes a member. Unused KeyPackage keys are kept so a later Welcome still works.
    pub fn forget_group(&mut self) -> Result<(), ClientError> {
        if let Some(mut group) = self.group.take() {
            group
                .delete(self.provider.storage())
                .map_err(|error| ClientError::State(debug_detail(error)))?;
        }
        Ok(())
    }

    /// The relay `principal_id` carried in this member's credential.
    pub fn principal(&self) -> &str {
        &self.principal
    }

    /// The member's Ed25519 identity, which signs under the hybrid and classical suites.
    pub fn identity(&self) -> &Ed25519Identity {
        &self.keys.ed25519
    }

    /// The MLS signature key of this member's leaf in the held group: Ed25519, or ML-DSA-65 under
    /// [`Suite::MlDsa65`]. Epoch attestations bind this key.
    pub fn leaf_signature_key(&self) -> Result<Vec<u8>, ClientError> {
        Ok(self.keys.public_key(self.suite()?))
    }

    /// The member's ML-DSA-65 identity, which signs under [`Suite::MlDsa65`].
    pub fn mldsa65_identity(&self) -> &MlDsa65Identity {
        &self.keys.mldsa65
    }

    /// Create a fresh single-use KeyPackage for `suite` as a serialized `MLSMessage`.
    ///
    /// Its leaf capabilities list every suite in [`Suite::ALL`]; its own suite (and HPKE init
    /// key, and signature key) is `suite`, so it can only join a group that uses `suite`.
    pub fn key_package(&self, suite: Suite) -> Result<Vec<u8>, ClientError> {
        let bundle = KeyPackage::builder()
            .leaf_node_capabilities(Suite::capabilities())
            .build(
                suite.ciphersuite(),
                &self.provider,
                &self.keys.signer(suite),
                self.keys.credential(&self.principal, suite),
            )
            .map_err(|error| ClientError::State(debug_detail(error)))?;
        openmls::prelude::MlsMessageOut::from(bundle.key_package().clone())
            .to_bytes()
            .map_err(|error| ClientError::State(debug_detail(error)))
    }

    /// Create a new group using `suite` with this member as its only member, at epoch 0.
    pub fn create_group(&mut self, group_id: &str, suite: Suite) -> Result<(), ClientError> {
        if self.group.is_some() {
            return Err(ClientError::AlreadyInGroup);
        }
        let config = MlsGroupCreateConfig::builder()
            .ciphersuite(suite.ciphersuite())
            .capabilities(Suite::capabilities())
            .use_ratchet_tree_extension(true)
            .build();
        let group = MlsGroup::new_with_group_id(
            &self.provider,
            &self.keys.signer(suite),
            &config,
            GroupId::from_slice(group_id.as_bytes()),
            self.keys.credential(&self.principal, suite),
        )
        .map_err(|error| ClientError::State(debug_detail(error)))?;
        self.group = Some(group);
        Ok(())
    }

    fn group(&self) -> Result<&MlsGroup, ClientError> {
        match &self.group {
            Some(group) if group.is_active() => Ok(group),
            _ => Err(ClientError::NotInGroup),
        }
    }

    /// The held group's ciphersuite.
    pub fn suite(&self) -> Result<Suite, ClientError> {
        let id = u16::from(self.group()?.ciphersuite());
        Suite::from_id(id).ok_or(ClientError::UnsupportedCiphersuite(id))
    }

    /// Check every HPKE public key in the held group's tree before this member encrypts to any
    /// of them (see [`check_hpke_key`]).
    fn check_own_tree(&self) -> Result<(), ClientError> {
        let suite = self.suite()?;
        check_tree(
            &self.group()?.export_ratchet_tree(),
            suite,
            ClientError::State,
        )
    }

    /// Current MLS epoch.
    pub fn epoch(&self) -> Result<u64, ClientError> {
        Ok(self.group()?.epoch().as_u64())
    }

    /// Whether this member still holds an active group.
    pub fn is_active(&self) -> bool {
        self.group.as_ref().is_some_and(MlsGroup::is_active)
    }

    /// Principals in the current epoch's roster, in leaf order.
    pub fn members(&self) -> Result<Vec<String>, ClientError> {
        Ok(self
            .group()?
            .members()
            .map(|member| String::from_utf8_lossy(member.credential.serialized_content()).into())
            .collect())
    }

    /// The current roster in leaf order, with each leaf's index and signature key.
    pub fn roster(&self) -> Result<Vec<RosterEntry>, ClientError> {
        Ok(self
            .group()?
            .members()
            .map(|member| entry(&member))
            .collect())
    }

    /// This member's own leaf index.
    pub fn own_leaf(&self) -> Result<u32, ClientError> {
        Ok(self.group()?.own_leaf_index().u32())
    }

    /// RFC 9420 `MLS-Exporter(label, context, length)` for the current epoch. The value is
    /// secret to the group's members.
    pub fn export_secret(&self, label: &str, length: usize) -> Result<Vec<u8>, ClientError> {
        self.group()?
            .export_secret(self.provider.crypto(), label, &[], length)
            .map(|secret| secret.as_ref().to_vec())
            .map_err(|error| ClientError::State(debug_detail(error)))
    }

    /// The RFC 9420 `epoch_authenticator` for the current epoch.
    pub fn epoch_authenticator(&self) -> Result<Vec<u8>, ClientError> {
        Ok(self.group()?.epoch_authenticator().as_slice().to_vec())
    }

    /// Out-of-band comparison string: the epoch and its authenticator in hex groups.
    ///
    /// Members who see the same string for the same epoch share one view of the group. Different
    /// strings at one epoch mean the relay (or a member) split the group.
    pub fn safety_number(&self) -> Result<String, ClientError> {
        let authenticator = self.epoch_authenticator()?;
        let groups: Vec<String> = authenticator.chunks(4).map(hex).collect();
        Ok(format!("epoch {} {}", self.epoch()?, groups.join(" ")))
    }

    /// Validate a peer KeyPackage fetched for `principal` for a group that uses `suite`, before
    /// it reaches MLS processing.
    pub fn validate_key_package(
        &self,
        bytes: &[u8],
        principal: &str,
        suite: Suite,
    ) -> Result<KeyPackage, ClientError> {
        let header = |index: usize| {
            bytes
                .get(index..index + 2)
                .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
        };
        if header(0) != Some(MLS10)
            || header(2) != Some(WIRE_FORMAT_KEY_PACKAGE)
            || header(4) != Some(MLS10)
        {
            return Err(ClientError::MalformedMessage(
                "expected an mls10 key_package MLSMessage".to_owned(),
            ));
        }
        let expected = suite;
        // Reject other suites before any key material is decoded.
        let Some(suite) = header(6) else {
            return Err(ClientError::MalformedMessage(
                "truncated KeyPackage".to_owned(),
            ));
        };
        // RC.1 and 0.9.2 relay records use the same textual tags but retired wire IDs.
        if matches!(suite, 0x004f | 0x0051) {
            return Err(ClientError::IncompatibleKeyPackage);
        }
        if Suite::from_id(suite).is_none() {
            return Err(ClientError::UnsupportedCiphersuite(suite));
        }
        if suite != expected.id() {
            return Err(ClientError::CiphersuiteMismatch {
                group: expected.id(),
                key_package: suite,
            });
        }
        let message = MlsMessageIn::tls_deserialize_exact(bytes)
            .map_err(|error| ClientError::MalformedMessage(debug_detail(error)))?;
        let MlsMessageBodyIn::KeyPackage(key_package) = message.extract() else {
            return Err(ClientError::MalformedMessage(
                "expected a KeyPackage".to_owned(),
            ));
        };
        // Signature first, lifetime apart: a KeyPackage of the earlier derivation generation is
        // refused as such whatever its lifetime, so the refusal does not change with the clock.
        let signed: KeyPackage = key_package
            .clone()
            .validate_with_lifetime_policy(
                self.provider.crypto(),
                ProtocolVersion::Mls10,
                LeafNodeLifetimePolicy::Skip,
            )
            .map_err(|error| ClientError::InvalidKeyPackage(debug_detail(error)))?;
        if expected.derivation_changed() && !has_generation_marker(signed.leaf_node()) {
            return Err(ClientError::IncompatibleKeyPackage);
        }
        let key_package: KeyPackage =
            KeyPackageIn::validate(key_package, self.provider.crypto(), ProtocolVersion::Mls10)
                .map_err(|error| ClientError::InvalidKeyPackage(debug_detail(error)))?;
        if key_package.leaf_node().credential().serialized_content() != principal.as_bytes() {
            return Err(ClientError::KeyPackageIdentityMismatch);
        }
        // Both keys are encrypted to when this KeyPackage is added: check their lengths first.
        check_hpke_key(
            &serialized(key_package.hpke_init_key()).map_err(ClientError::InvalidKeyPackage)?,
            expected,
            "init",
        )
        .and_then(|()| check_hpke_key(&serialized(key_package.leaf_node())?, expected, "leaf"))
        .map_err(ClientError::InvalidKeyPackage)?;
        Ok(key_package)
    }

    /// Stage a Commit adding `principal` from its KeyPackage bytes.
    pub fn add_member(
        &mut self,
        principal: &str,
        key_package: &[u8],
    ) -> Result<PendingCommit, ClientError> {
        validate_principal(principal)?;
        let suite = self.suite()?;
        let key_package = self.validate_key_package(key_package, principal, suite)?;
        if self
            .group()?
            .members()
            .any(|member| member.credential.serialized_content() == principal.as_bytes())
        {
            return Err(ClientError::InvalidKeyPackage(
                "principal is already on the group roster".to_owned(),
            ));
        }
        self.check_own_tree()?;
        let from_epoch = self.epoch()?;
        let provider = &self.provider;
        let signer = self.keys.signer(suite);
        let group = active(&mut self.group)?;
        let (commit, welcome, _) = group
            .add_members(provider, &signer, &[key_package])
            .map_err(|error| ClientError::State(debug_detail(error)))?;
        Ok(PendingCommit {
            from_epoch,
            commit: commit
                .to_bytes()
                .map_err(|error| ClientError::State(debug_detail(error)))?,
            welcome: Some((
                principal.to_owned(),
                welcome
                    .to_bytes()
                    .map_err(|error| ClientError::State(debug_detail(error)))?,
            )),
        })
    }

    fn leaf_of(&self, principal: &str) -> Result<LeafNodeIndex, ClientError> {
        self.group()?
            .members()
            .find(|member| member.credential.serialized_content() == principal.as_bytes())
            .map(|member| member.index)
            .ok_or(ClientError::UnknownMember)
    }

    /// Stage a Commit removing `principal`.
    pub fn remove_member(&mut self, principal: &str) -> Result<PendingCommit, ClientError> {
        let leaf = self.leaf_of(principal)?;
        self.check_own_tree()?;
        let from_epoch = self.epoch()?;
        let suite = self.suite()?;
        let provider = &self.provider;
        let signer = self.keys.signer(suite);
        let group = active(&mut self.group)?;
        let (commit, _, _) = group
            .remove_members(provider, &signer, &[leaf])
            .map_err(|error| ClientError::State(debug_detail(error)))?;
        Ok(PendingCommit {
            from_epoch,
            commit: commit
                .to_bytes()
                .map_err(|error| ClientError::State(debug_detail(error)))?,
            welcome: None,
        })
    }

    /// Stage an empty Commit with a path update, rotating this member's leaf keys.
    pub fn self_update(&mut self) -> Result<PendingCommit, ClientError> {
        self.check_own_tree()?;
        let from_epoch = self.epoch()?;
        let suite = self.suite()?;
        let provider = &self.provider;
        let signer = self.keys.signer(suite);
        let group = active(&mut self.group)?;
        let bundle = group
            .self_update(provider, &signer, Default::default())
            .map_err(|error| ClientError::State(debug_detail(error)))?;
        Ok(PendingCommit {
            from_epoch,
            commit: bundle
                .into_commit()
                .to_bytes()
                .map_err(|error| ClientError::State(debug_detail(error)))?,
            welcome: None,
        })
    }

    /// Merge the staged Commit after the relay accepted it.
    pub fn confirm_commit(&mut self) -> Result<u64, ClientError> {
        let provider = &self.provider;
        let group = active(&mut self.group)?;
        group
            .merge_pending_commit(provider)
            .map_err(|error| ClientError::State(debug_detail(error)))?;
        Ok(group.epoch().as_u64())
    }

    /// Drop the staged Commit after the relay rejected it (for example on an epoch conflict).
    pub fn discard_commit(&mut self) -> Result<(), ClientError> {
        let provider = &self.provider;
        let group = active(&mut self.group)?;
        group
            .clear_pending_commit(provider.storage())
            .map_err(|error| ClientError::State(debug_detail(error)))
    }

    /// Join a group from a serialized Welcome `MLSMessage`.
    pub fn join(&mut self, welcome: &[u8]) -> Result<u64, ClientError> {
        if self.group.is_some() {
            return Err(ClientError::AlreadyInGroup);
        }
        let message = MlsMessageIn::tls_deserialize_exact(welcome)
            .map_err(|error| ClientError::MalformedMessage(debug_detail(error)))?;
        let MlsMessageBodyIn::Welcome(welcome) = message.extract() else {
            return Err(ClientError::MalformedMessage(
                "expected a Welcome".to_owned(),
            ));
        };
        let id = u16::from(welcome.ciphersuite());
        let Some(suite) = Suite::from_id(id) else {
            return Err(ClientError::UnsupportedCiphersuite(id));
        };
        let config = MlsGroupJoinConfig::builder()
            .use_ratchet_tree_extension(true)
            .build();
        let mut group = StagedWelcome::new_from_welcome(&self.provider, &config, welcome, None)
            .and_then(|staged| staged.into_group(&self.provider))
            .map_err(|error| ClientError::WelcomeRejected(debug_detail(error)))?;
        // A tree with a malformed key, invalid/duplicate credential, or a leaf of the earlier
        // derivation generation must be refused now, before the group is kept.
        let validation = check_tree(
            &group.export_ratchet_tree(),
            suite,
            ClientError::WelcomeRejected,
        );
        if let Err(error) = validation {
            group
                .delete(self.provider.storage())
                .map_err(|error| ClientError::State(debug_detail(error)))?;
            return Err(error);
        }
        let epoch = group.epoch().as_u64();
        self.group = Some(group);
        Ok(epoch)
    }

    /// Encrypt application bytes as a serialized `PrivateMessage` for the current epoch.
    pub fn encrypt(&mut self, plaintext: &[u8]) -> Result<Vec<u8>, ClientError> {
        let suite = self.suite()?;
        let provider = &self.provider;
        let signer = self.keys.signer(suite);
        let group = active(&mut self.group)?;
        group
            .create_message(provider, &signer, plaintext)
            .map_err(|error| ClientError::State(debug_detail(error)))?
            .to_bytes()
            .map_err(|error| ClientError::State(debug_detail(error)))
    }

    /// Verify, decrypt, and apply one Commit or application message from the relay.
    pub fn process(&mut self, bytes: &[u8]) -> Result<Incoming, ClientError> {
        self.process_detailed(bytes)
            .map(|processed| processed.incoming)
    }

    /// [`Member::process`], also naming the sender's leaf and the members a Commit added.
    pub fn process_detailed(&mut self, bytes: &[u8]) -> Result<Processed, ClientError> {
        let message = MlsMessageIn::tls_deserialize_exact(bytes)
            .map_err(|error| ClientError::MalformedMessage(debug_detail(error)))?;
        let protocol = message
            .try_into_protocol_message()
            .map_err(|error| ClientError::MalformedMessage(debug_detail(error)))?;
        let suite = self.suite()?;
        let provider = &self.provider;
        let group = active(&mut self.group)?;
        let processed = group
            .process_message(provider, protocol)
            .map_err(|error| ClientError::Rejected(debug_detail(error)))?;
        let epoch = processed.epoch().as_u64();
        let sender = String::from_utf8_lossy(processed.credential().serialized_content()).into();
        let sender_leaf = match processed.sender() {
            Sender::Member(leaf) => group
                .members()
                .find(|member| member.index == *leaf)
                .map(|member| entry(&member)),
            _ => None,
        };
        let detailed = |incoming, added| Processed {
            incoming,
            sender_leaf: sender_leaf.clone(),
            added,
        };
        match processed.into_content() {
            ProcessedMessageContent::ApplicationMessage(message) => Ok(detailed(
                Incoming::Application {
                    sender,
                    epoch,
                    plaintext: message.into_bytes(),
                },
                Vec::new(),
            )),
            ProcessedMessageContent::StagedCommitMessage(staged) => {
                // Refuse, before merging, a Commit whose new tree holds a malformed key.
                let tree = staged
                    .export_ratchet_tree(provider.crypto(), group.export_ratchet_tree())
                    .map_err(|error| ClientError::Rejected(debug_detail(error)))?;
                if let Some(tree) = tree {
                    check_tree(&tree, suite, ClientError::Rejected)?;
                }
                let removed_self = staged.self_removed();
                let added = staged
                    .add_proposals()
                    .map(|add| {
                        let leaf = add.add_proposal().key_package().leaf_node();
                        (
                            String::from_utf8_lossy(leaf.credential().serialized_content()).into(),
                            leaf.signature_key().as_slice().to_vec(),
                        )
                    })
                    .collect();
                group
                    .merge_staged_commit(provider, *staged)
                    .map_err(|error| ClientError::State(debug_detail(error)))?;
                Ok(detailed(
                    Incoming::Commit {
                        epoch: group.epoch().as_u64(),
                        removed_self,
                    },
                    added,
                ))
            }
            ProcessedMessageContent::ProposalMessage(proposal) => {
                // Only a member's own removal is stored. Any other stored proposal would ride
                // along in this member's next Commit without the committer having chosen it.
                let self_removal = matches!(
                    (proposal.proposal(), proposal.sender()),
                    (Proposal::Remove(remove), Sender::Member(leaf)) if remove.removed() == *leaf
                );
                if !self_removal {
                    return Err(ClientError::Rejected(
                        "only a member's own removal proposal is accepted by this client"
                            .to_owned(),
                    ));
                }
                group
                    .store_pending_proposal(provider.storage(), *proposal)
                    .map_err(|error| ClientError::State(debug_detail(error)))?;
                Ok(detailed(
                    Incoming::LeaveProposal { sender, epoch },
                    Vec::new(),
                ))
            }
            _ => Err(ClientError::Rejected(
                "own or unsupported message content".to_owned(),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed_of(name: &str) -> [u8; 32] {
        Sha256::digest(format!("engine unit {name}")).into()
    }

    fn member(name: &str) -> Member {
        Member::new(name, seed_of(name)).expect("member")
    }

    /// Alice, Bob, and Carol in one group at epoch 2.
    fn trio() -> (Member, Member, Member) {
        let (mut alice, mut bob, mut carol) = (member("alice"), member("bob"), member("carol"));
        alice
            .create_group("room.unit", Suite::DEFAULT)
            .expect("create");
        let staged = alice
            .add_member("bob", &bob.key_package(Suite::DEFAULT).expect("kp"))
            .expect("add bob");
        alice.confirm_commit().expect("confirm");
        bob.join(&staged.welcome.expect("welcome").1).expect("join");
        let staged = alice
            .add_member("carol", &carol.key_package(Suite::DEFAULT).expect("kp"))
            .expect("add carol");
        alice.confirm_commit().expect("confirm");
        bob.process(&staged.commit).expect("bob follows");
        carol
            .join(&staged.welcome.expect("welcome").1)
            .expect("join");
        (alice, bob, carol)
    }

    #[test]
    fn only_a_members_own_removal_proposal_is_stored() {
        let (mut alice, mut bob, mut carol) = trio();
        // Bob proposes removing Carol. Storing it would let it ride in Alice's next Commit.
        let carol_leaf = bob.leaf_of("carol").expect("leaf");
        let (proposal, _) = bob
            .group
            .as_mut()
            .expect("group")
            .propose_remove_member(&bob.provider, &bob.keys.ed25519, carol_leaf)
            .expect("propose");
        let foreign = proposal.to_bytes().expect("bytes");
        assert!(matches!(
            alice.process(&foreign),
            Err(ClientError::Rejected(_))
        ));
        assert!(!alice.has_pending_proposals());
        // An add proposal is refused the same way.
        let dave = member("dave");
        let key_package = alice
            .validate_key_package(
                &dave.key_package(Suite::DEFAULT).expect("kp"),
                "dave",
                Suite::DEFAULT,
            )
            .expect("valid");
        let (proposal, _) = carol
            .group
            .as_mut()
            .expect("group")
            .propose_add_member(&carol.provider, &carol.keys.ed25519, &key_package)
            .expect("propose");
        assert!(matches!(
            alice.process(&proposal.to_bytes().expect("bytes")),
            Err(ClientError::Rejected(_))
        ));
        assert!(!alice.has_pending_proposals());
    }

    #[test]
    fn a_leave_proposal_is_stored_blocks_sending_and_is_committed() {
        let (mut alice, mut bob, mut carol) = trio();
        let leave = carol.leave().expect("leave");
        assert_eq!(
            alice.process(&leave).expect("stored"),
            Incoming::LeaveProposal {
                sender: "carol".to_owned(),
                epoch: 2
            }
        );
        assert!(alice.has_pending_proposals());
        assert!(matches!(alice.encrypt(b"x"), Err(ClientError::State(_))));
        // The author cannot read its own proposal back.
        assert!(matches!(
            carol.process(&leave),
            Err(ClientError::Rejected(_))
        ));
        bob.process(&leave).expect("bob stores it too");
        let staged = alice.self_update().expect("commit");
        assert_eq!(alice.confirm_commit().expect("confirm"), 3);
        assert_eq!(alice.members().expect("members"), ["alice", "bob"]);
        assert!(!alice.has_pending_proposals());
        bob.process(&staged.commit).expect("bob follows");
        assert_eq!(bob.members().expect("members"), ["alice", "bob"]);
        assert!(!bob.has_pending_proposals());
    }

    #[test]
    fn a_withdrawn_leave_keeps_other_members_proposals() {
        let (mut alice, mut bob, mut carol) = trio();
        let bob_leave = bob.leave().expect("bob leaves");
        alice.process(&bob_leave).expect("alice stores bob's");
        carol.process(&bob_leave).expect("carol stores bob's");
        // Alice starts to leave too, then the relay refuses to carry it.
        alice.leave().expect("alice proposes");
        alice.retract_leave().expect("withdraw");
        assert!(alice.has_pending_proposals());
        let staged = alice.self_update().expect("commit covers bob's leave");
        alice.confirm_commit().expect("confirm");
        assert_eq!(alice.members().expect("members"), ["alice", "carol"]);
        carol.process(&staged.commit).expect("carol follows");
        assert_eq!(carol.members().expect("members"), ["alice", "carol"]);
        // With nothing of its own stored, withdrawing is a no-op.
        carol.retract_leave().expect("nothing to withdraw");
        assert!(matches!(
            member("erin").retract_leave(),
            Err(ClientError::NotInGroup)
        ));
        assert!(matches!(
            member("erin").leave(),
            Err(ClientError::NotInGroup)
        ));
    }

    #[test]
    fn exported_state_restores_the_same_member_and_refuses_another_identity() {
        let (mut alice, mut bob, _carol) = trio();
        let message = bob.encrypt(b"before restart").expect("encrypt");
        let staged = alice.self_update().expect("stage");
        assert!(alice.has_pending_commit());
        let entries = alice.export_state().expect("export");
        assert_eq!(entries, alice.export_state().expect("export is stable"));

        // A restored member holds the same epoch, roster, authenticator, and staged Commit.
        let mut restored = Member::restore(
            "alice",
            seed_of("alice"),
            entries.clone(),
            Some("room.unit"),
        )
        .expect("restore");
        assert_eq!(restored.group_id().as_deref(), Some("room.unit"));
        assert_eq!(restored.epoch().expect("epoch"), 2);
        assert_eq!(
            restored.safety_number().expect("number"),
            alice.safety_number().expect("number")
        );
        assert!(restored.has_pending_commit());
        assert!(matches!(
            restored.process(&message).expect("decrypt"),
            Incoming::Application { plaintext, .. } if plaintext == b"before restart"
        ));
        assert_eq!(restored.confirm_commit().expect("merge"), 3);
        bob.process(&staged.commit).expect("bob follows");
        let reply = restored.encrypt(b"after restart").expect("encrypt");
        assert!(matches!(
            bob.process(&reply).expect("decrypt"),
            Incoming::Application { plaintext, .. } if plaintext == b"after restart"
        ));

        // Without a group id the entries load as a member with no group.
        let bare = Member::restore("alice", seed_of("alice"), entries.clone(), None)
            .expect("restore without group");
        assert!(!bare.is_active());
        assert!(!bare.has_pending_commit());
        assert!(!bare.has_pending_proposals());
        assert_eq!(bare.group_id(), None);
        // The wrong principal, the wrong seed, another group id, and missing entries are refused.
        for (principal, seed, entries, group) in [
            ("mallory", seed_of("alice"), entries.clone(), "room.unit"),
            ("alice", seed_of("mallory"), entries.clone(), "room.unit"),
            ("alice", seed_of("alice"), entries.clone(), "room.other"),
            ("alice", seed_of("alice"), Vec::new(), "room.unit"),
        ] {
            assert!(matches!(
                Member::restore(principal, seed, entries, Some(group)),
                Err(ClientError::State(_))
            ));
        }
        assert!(matches!(
            Member::restore("bad principal", seed_of("alice"), entries, None),
            Err(ClientError::InvalidPrincipal)
        ));
    }

    #[test]
    fn forgetting_a_group_removes_its_secrets_and_allows_a_later_welcome() {
        let (mut alice, mut bob, _carol) = trio();
        let before = bob.export_state().expect("export").len();
        bob.forget_group().expect("forget");
        bob.forget_group().expect("forgetting twice is harmless");
        assert!(!bob.is_active());
        assert!(bob.export_state().expect("export").len() < before);
        assert!(matches!(bob.encrypt(b"x"), Err(ClientError::NotInGroup)));
        assert!(matches!(
            Member::restore(
                "bob",
                seed_of("bob"),
                bob.export_state().expect("export"),
                Some("room.unit")
            ),
            Err(ClientError::State(_))
        ));
        // Alice removes Bob and adds him again from a new KeyPackage.
        alice.remove_member("bob").expect("remove");
        alice.confirm_commit().expect("confirm");
        let staged = alice
            .add_member("bob", &bob.key_package(Suite::DEFAULT).expect("kp"))
            .expect("add");
        alice.confirm_commit().expect("confirm");
        assert_eq!(
            bob.join(&staged.welcome.expect("welcome").1).expect("join"),
            4
        );
    }

    fn vl(len: usize) -> Vec<u8> {
        match len {
            0..=63 => vec![len as u8],
            64..=16_383 => (0x4000 | len as u16).to_be_bytes().to_vec(),
            _ => (0x8000_0000 | len as u32).to_be_bytes().to_vec(),
        }
    }

    /// `key_package` with its init key replaced by `init_key` and its outer signature redone with
    /// the author's key. The leaf node, and its own signature, are unchanged.
    fn with_init_key(key_package: &[u8], init_key: &[u8], author: &Member) -> Vec<u8> {
        // MLSMessage header (4), KeyPackage version and suite (4), then init_key<V>.
        let old_len = vl_prefix_len(&key_package[8..]).expect("init key");
        let old_end = 8 + vl(old_len).len() + old_len;
        // The signature is last: a 64-byte Ed25519 signature behind a 2-byte prefix.
        let signature_start = key_package.len() - 66;
        let mut tbs = key_package[4..8].to_vec();
        tbs.extend(vl(init_key.len()));
        tbs.extend_from_slice(init_key);
        tbs.extend_from_slice(&key_package[old_end..signature_start]);
        let label = b"MLS 1.0 KeyPackageTBS";
        let mut content = vl(label.len());
        content.extend_from_slice(label);
        content.extend(vl(tbs.len()));
        content.extend_from_slice(&tbs);
        let signature = author.identity().key.sign(&content).to_bytes();
        let mut out = key_package[..4].to_vec();
        out.extend(tbs);
        out.extend(vl(signature.len()));
        out.extend_from_slice(&signature);
        out
    }

    #[test]
    fn rc1_classical_key_package_verifies_at_its_capture_time() {
        let bytes = include_bytes!("../tests/fixtures/openmls-rc1/classical.kp");
        let message = MlsMessageIn::tls_deserialize_exact(bytes).expect("RC.1 message");
        let MlsMessageBodyIn::KeyPackage(package) = message.extract() else {
            panic!("expected RC.1 KeyPackage")
        };
        let provider = Provider::new().expect("provider");
        let package = package
            .validate_with_lifetime_policy(
                provider.crypto(),
                ProtocolVersion::Mls10,
                LeafNodeLifetimePolicy::VerifyAt(1_796_960_317),
            )
            .expect("valid classical signature and lifetime at capture");
        assert_eq!(u16::from(package.ciphersuite()), Suite::Classical.id());
        assert_eq!(
            package.leaf_node().credential().serialized_content(),
            b"carol"
        );
    }

    #[test]
    fn suites_are_named_one_way() {
        for suite in Suite::ALL {
            assert_eq!(Suite::from_id(suite.id()), Some(suite));
            assert_eq!(Suite::from_name(suite.name()), Some(suite));
            assert_eq!(Suite::from_label(suite.label()), Some(suite));
            assert_eq!(suite.to_string(), suite.name());
            assert_eq!(u16::from(suite.ciphersuite()), suite.id());
        }
        assert_eq!(Suite::DEFAULT, Suite::Hybrid);
        assert!(Suite::Hybrid.pq_confidentiality());
        assert!(Suite::MlDsa65.pq_confidentiality());
        assert!(!Suite::Classical.pq_confidentiality());
        assert!(Suite::MlDsa65.pq_authentication());
        assert!(!Suite::Hybrid.pq_authentication());
        assert!(!Suite::Classical.pq_authentication());
        assert_eq!(Suite::Hybrid.codepoint_status(), "provisional");
        assert_eq!(Suite::MlDsa65.codepoint_status(), "provisional");
        assert_eq!(Suite::Classical.codepoint_status(), "rfc9420");
        assert!(Suite::Hybrid.derivation_changed() && Suite::MlDsa65.derivation_changed());
        assert!(!Suite::Classical.derivation_changed());
        assert_eq!(Suite::ALL.map(Suite::draft_id), [0x0010, 0x0021, 0x0001]);
        assert_eq!(Suite::from_id(0x004f), None);
        assert_eq!(Suite::from_id(0x0051), None);
        assert_eq!(
            Suite::from_name("MLS_128_DHKEMP256_AES128GCM_SHA256_P256"),
            None
        );
        assert_eq!(Suite::from_label("x-wing"), None);
    }

    #[test]
    fn variable_length_prefixes_and_key_lengths_are_checked() {
        assert_eq!(vl_prefix_len(&[0x20]), Some(32));
        assert_eq!(vl_prefix_len(&[0x44, 0xc0]), Some(1216));
        assert_eq!(vl_prefix_len(&[0x80, 0x01, 0x00, 0x00]), Some(65_536));
        for bad in [
            &[][..],
            &[0x44],
            &[0x80, 0, 0],
            &[0xc0, 0, 0, 0, 0, 0, 0, 0],
        ] {
            assert_eq!(vl_prefix_len(bad), None, "{bad:?}");
        }
        assert_eq!(check_hpke_key(&vl(1216), Suite::Hybrid, "leaf"), Ok(()));
        assert_eq!(check_hpke_key(&[0x20], Suite::Classical, "init"), Ok(()));
        assert_eq!(
            check_hpke_key(&[0x20], Suite::Hybrid, "parent"),
            Err("parent HPKE key is 32 bytes, expected 1216 for hybrid".to_owned())
        );
        assert_eq!(
            check_hpke_key(&[], Suite::Hybrid, "leaf"),
            Err("leaf HPKE key is malformed".to_owned())
        );
    }

    #[test]
    fn a_short_hybrid_init_key_is_refused_by_length_before_openmls_sees_it() {
        let mut alice = member("alice");
        let bob = member("bob");
        alice
            .create_group("room.unit", Suite::Hybrid)
            .expect("create");
        let genuine = bob.key_package(Suite::Hybrid).expect("kp");
        // Re-signing alone keeps a KeyPackage valid.
        let resigned = with_init_key(&genuine, &genuine[10..10 + 1216], &bob);
        assert_eq!(resigned, genuine);
        let short = with_init_key(&genuine, &[7; 32], &bob);
        let error = alice.add_member("bob", &short).expect_err("short key");
        assert_eq!(
            error,
            ClientError::InvalidKeyPackage(
                "init HPKE key is 32 bytes, expected 1216 for hybrid".to_owned()
            )
        );
        assert_eq!(alice.epoch().expect("epoch"), 0);
        alice
            .add_member("bob", &genuine)
            .expect("the genuine KeyPackage still adds");

        // Unguarded, openmls 0.9.2 with libcrux-kem 0.0.9 panicked on the same bytes
        // (RUSTSEC-2026-0331). libcrux-kem 0.0.12, which openmls_libcrux_crypto 0.5.0-rc.3
        // requires, returns an error instead (0.0.11 was the first patched release). The length
        // check above stays as a cheap first refusal that
        // names the problem; this asserts the library underneath no longer panics.
        let mut carol = member("carol");
        carol
            .create_group("room.unit", Suite::Hybrid)
            .expect("create");
        let message = MlsMessageIn::tls_deserialize_exact(&short).expect("parse");
        let MlsMessageBodyIn::KeyPackage(key_package) = message.extract() else {
            panic!("expected a KeyPackage");
        };
        let key_package =
            KeyPackageIn::validate(key_package, carol.provider.crypto(), ProtocolVersion::Mls10)
                .expect("openmls itself accepts the short init key");
        let provider = &carol.provider;
        let identity = &carol.keys.ed25519;
        let group = carol.group.as_mut().expect("group");
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            group.add_members(provider, identity, &[key_package])
        }));
        assert!(
            matches!(outcome, Ok(Err(_))),
            "the short key must be refused without a panic"
        );
    }

    /// A KeyPackage built like the earlier client's: the same suite and a valid signature, but no
    /// derivation generation marker in its capabilities.
    fn unmarked_key_package(member: &Member, suite: Suite) -> Vec<u8> {
        let suites: Vec<Ciphersuite> = Suite::ALL.into_iter().map(Suite::ciphersuite).collect();
        let bundle = KeyPackage::builder()
            .leaf_node_capabilities(Capabilities::new(
                None,
                Some(&suites),
                None,
                None,
                Some(&[CredentialType::Basic]),
            ))
            .build(
                suite.ciphersuite(),
                &member.provider,
                &member.keys.signer(suite),
                member.keys.credential(&member.principal, suite),
            )
            .expect("bundle");
        openmls::prelude::MlsMessageOut::from(bundle.key_package().clone())
            .to_bytes()
            .expect("bytes")
    }

    #[test]
    fn key_packages_without_the_generation_marker_are_refused_under_post_quantum_suites() {
        for suite in Suite::ALL {
            let mut alice = member("alice");
            let bob = member("bob");
            alice.create_group("room.unit", suite).expect("create");
            let unmarked = unmarked_key_package(&bob, suite);
            let outcome = alice.add_member("bob", &unmarked);
            if suite.derivation_changed() {
                assert_eq!(outcome, Err(ClientError::IncompatibleKeyPackage), "{suite}");
                assert_eq!(alice.members().expect("members"), ["alice"]);
                assert!(!alice.has_pending_commit());
                // A KeyPackage with the marker joins the same group.
                let staged = alice
                    .add_member("bob", &bob.key_package(suite).expect("kp"))
                    .expect("add");
                assert!(staged.welcome.is_some());
            } else {
                // Classical X25519 key derivation did not change: an unmarked leaf still works.
                outcome.expect("classical KeyPackage without the marker");
            }
        }
        // A forged signature is still reported as invalid, not as incompatible.
        let alice = member("alice");
        let mut forged = unmarked_key_package(&member("bob"), Suite::Hybrid);
        let last = forged.len() - 1;
        forged[last] ^= 1;
        assert!(matches!(
            alice.validate_key_package(&forged, "bob", Suite::Hybrid),
            Err(ClientError::InvalidKeyPackage(_))
        ));
        assert_eq!(
            ClientError::IncompatibleKeyPackage.code(),
            "key_package_incompatible"
        );
        assert_eq!(
            ClientError::IncompatibleMember("old".to_owned()).to_string(),
            "member_incompatible: old"
        );
    }

    #[test]
    fn a_welcome_into_a_tree_with_an_earlier_generation_leaf_is_refused_and_forgotten() {
        for suite in [Suite::Hybrid, Suite::MlDsa65] {
            // The creator's own leaf lacks the marker, as an openmls 0.9.2 client's would.
            let mut old = member("old");
            let mut bob = member("bob");
            let config = MlsGroupCreateConfig::builder()
                .ciphersuite(suite.ciphersuite())
                .capabilities(Capabilities::new(
                    None,
                    Some(&[suite.ciphersuite()]),
                    None,
                    None,
                    Some(&[CredentialType::Basic]),
                ))
                .use_ratchet_tree_extension(true)
                .build();
            let mut group = MlsGroup::new_with_group_id(
                &old.provider,
                &old.keys.signer(suite),
                &config,
                GroupId::from_slice(b"room.old"),
                old.keys.credential("old", suite),
            )
            .expect("group");
            let key_package = old
                .validate_key_package(&bob.key_package(suite).expect("kp"), "bob", suite)
                .expect("valid");
            let (_, welcome, _) = group
                .add_members(&old.provider, &old.keys.signer(suite), &[key_package])
                .expect("add");
            group.merge_pending_commit(&old.provider).expect("merge");
            old.group = Some(group);
            // This client refuses to commit from such a tree, too.
            assert_eq!(
                old.self_update().err(),
                Some(ClientError::IncompatibleMember("old".to_owned()))
            );
            let welcome = welcome.to_bytes().expect("welcome");
            assert_eq!(
                bob.join(&welcome),
                Err(ClientError::IncompatibleMember("old".to_owned()))
            );
            assert!(!bob.is_active());
            assert_eq!(bob.group_id(), None);
        }
    }

    #[test]
    fn an_ml_dsa_group_uses_ml_dsa_leaf_keys_and_restores() {
        let (mut alice, mut bob) = (member("alice"), member("bob"));
        alice
            .create_group("room.unit", Suite::MlDsa65)
            .expect("create");
        let key_package = bob.key_package(Suite::MlDsa65).expect("kp");
        let staged = alice.add_member("bob", &key_package).expect("add");
        alice.confirm_commit().expect("confirm");
        bob.join(&staged.welcome.expect("welcome").1).expect("join");
        for roster in [
            alice.roster().expect("roster"),
            bob.roster().expect("roster"),
        ] {
            assert!(roster.iter().all(|entry| entry.signature_key.len() == 1952));
        }
        assert_eq!(
            alice.roster().expect("roster")[0].signature_key,
            alice.mldsa65_identity().public_key()
        );
        // The leaf key is derived from the seed: the same seed gives the same key.
        assert_eq!(
            MlDsa65Identity::derive(&seed_of("alice"))
                .expect("derive")
                .public_key(),
            alice.mldsa65_identity().public_key()
        );
        assert_ne!(
            bob.mldsa65_identity().public_key(),
            alice.mldsa65_identity().public_key()
        );
        let message = alice.encrypt(b"ml-dsa signed").expect("encrypt");
        assert!(matches!(
            bob.process(&message).expect("decrypt"),
            Incoming::Application { plaintext, .. } if plaintext == b"ml-dsa signed"
        ));
        // Restored state checks the ML-DSA leaf key, and refuses another seed.
        let entries = bob.export_state().expect("export");
        let mut restored =
            Member::restore("bob", seed_of("bob"), entries.clone(), Some("room.unit"))
                .expect("restore");
        assert_eq!(restored.suite(), Ok(Suite::MlDsa65));
        let reply = restored.encrypt(b"after restore").expect("encrypt");
        assert!(matches!(
            alice.process(&reply).expect("decrypt"),
            Incoming::Application { plaintext, .. } if plaintext == b"after restore"
        ));
        assert!(matches!(
            Member::restore("bob", seed_of("mallory"), entries, Some("room.unit")),
            Err(ClientError::State(_))
        ));
        // A tampered ML-DSA signature is rejected.
        let mut forged = alice.encrypt(b"x").expect("encrypt");
        let last = forged.len() - 1;
        forged[last] ^= 1;
        assert!(matches!(
            restored.process(&forged),
            Err(ClientError::Rejected(_))
        ));
    }

    #[test]
    fn a_group_never_mixes_suites() {
        for (group_suite, key_package_suite) in [
            (Suite::Hybrid, Suite::Classical),
            (Suite::Classical, Suite::Hybrid),
            (Suite::MlDsa65, Suite::Hybrid),
            (Suite::Hybrid, Suite::MlDsa65),
            (Suite::Classical, Suite::MlDsa65),
        ] {
            let mut alice = member("alice");
            let bob = member("bob");
            alice
                .create_group("room.unit", group_suite)
                .expect("create");
            assert_eq!(alice.suite(), Ok(group_suite));
            let key_package = bob.key_package(key_package_suite).expect("kp");
            assert_eq!(
                alice.add_member("bob", &key_package),
                Err(ClientError::CiphersuiteMismatch {
                    group: group_suite.id(),
                    key_package: key_package_suite.id(),
                })
            );
            assert_eq!(alice.members().expect("members"), ["alice"]);
        }
        assert_eq!(member("erin").suite(), Err(ClientError::NotInGroup));
    }

    #[test]
    fn generated_seeds_differ() {
        assert_ne!(
            generate_seed().expect("seed"),
            generate_seed().expect("seed")
        );
    }
}
