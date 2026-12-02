//! One participant's MLS state for RFC 9420 ciphersuite `0x0001`.

use std::fmt;

use ed25519_dalek::Signer as _;
use openmls::prelude::tls_codec::Deserialize as _;
use openmls::prelude::{
    BasicCredential, Ciphersuite, CredentialWithKey, GroupId, KeyPackage, KeyPackageIn,
    LeafNodeIndex, MlsGroup, MlsGroupCreateConfig, MlsGroupJoinConfig, MlsMessageBodyIn,
    MlsMessageIn, ProcessedMessageContent, ProtocolVersion, StagedWelcome,
};
use openmls_libcrux_crypto::Provider;
use openmls_traits::OpenMlsProvider;
use openmls_traits::signatures::{Signer, SignerError};
use openmls_traits::types::SignatureScheme;
use sha2::{Digest, Sha256};

/// RFC 9420 ciphersuite code point used by this client.
pub const CIPHERSUITE_ID: u16 = 0x0001;
/// Relay ciphersuite tag for [`CIPHERSUITE_ID`].
pub const CIPHERSUITE_NAME: &str = "MLS_128_DHKEMX25519_AES128GCM_SHA256_Ed25519";
const CIPHERSUITE: Ciphersuite = Ciphersuite::MLS_128_DHKEMX25519_AES128GCM_SHA256_Ed25519;
/// RFC 9420 `ProtocolVersion` `mls10`.
const MLS10: u16 = 0x0001;
/// RFC 9420 `WireFormat` `mls_key_package`.
const WIRE_FORMAT_KEY_PACKAGE: u16 = 0x0005;

/// Typed client failures. Codes are stable strings; details never contain plaintext.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClientError {
    /// A participant identifier is empty, too long, or uses characters the relay rejects.
    InvalidPrincipal,
    /// Bytes do not decode as the expected RFC 9420 message.
    MalformedMessage(String),
    /// A KeyPackage or Welcome uses a ciphersuite other than `0x0001`.
    UnsupportedCiphersuite(u16),
    /// A KeyPackage failed signature or lifetime validation.
    InvalidKeyPackage(String),
    /// A KeyPackage's credential does not name the principal it was fetched for.
    KeyPackageIdentityMismatch,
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
            Self::InvalidKeyPackage(_) => "invalid_key_package",
            Self::KeyPackageIdentityMismatch => "key_package_identity_mismatch",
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
            | Self::State(detail) => write!(formatter, "{}: {detail}", self.code()),
            Self::UnsupportedCiphersuite(suite) => {
                write!(formatter, "{}: 0x{suite:04x}", self.code())
            }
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

/// Check a relay `principal_id`: 1 to 128 ASCII bytes of `[A-Za-z0-9._:@#-]`.
pub fn validate_principal(principal: &str) -> Result<(), ClientError> {
    let valid = !principal.is_empty()
        && principal.len() <= 128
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
}

/// One participant: Ed25519 identity, `openmls` provider state, and at most one group.
pub struct Member {
    principal: String,
    identity: Ed25519Identity,
    provider: Provider,
    credential: CredentialWithKey,
    group: Option<MlsGroup>,
}

impl Member {
    /// Create a participant whose credential identity is `principal`.
    pub fn new(principal: &str, seed: [u8; 32]) -> Result<Self, ClientError> {
        validate_principal(principal)?;
        let identity = Ed25519Identity::from_seed(seed);
        let provider = Provider::new().map_err(|error| ClientError::State(debug_detail(error)))?;
        let credential = CredentialWithKey {
            credential: BasicCredential::new(principal.as_bytes().to_vec()).into(),
            signature_key: identity.public_key().to_vec().into(),
        };
        Ok(Self {
            principal: principal.to_owned(),
            identity,
            provider,
            credential,
            group: None,
        })
    }

    /// The relay `principal_id` carried in this member's credential.
    pub fn principal(&self) -> &str {
        &self.principal
    }

    /// The member's Ed25519 identity.
    pub fn identity(&self) -> &Ed25519Identity {
        &self.identity
    }

    /// Create a fresh single-use KeyPackage as a serialized `MLSMessage`.
    pub fn key_package(&self) -> Result<Vec<u8>, ClientError> {
        let bundle = KeyPackage::builder()
            .build(
                CIPHERSUITE,
                &self.provider,
                &self.identity,
                self.credential.clone(),
            )
            .map_err(|error| ClientError::State(debug_detail(error)))?;
        openmls::prelude::MlsMessageOut::from(bundle.key_package().clone())
            .to_bytes()
            .map_err(|error| ClientError::State(debug_detail(error)))
    }

    /// Create a new group with this member as its only member, at epoch 0.
    pub fn create_group(&mut self, group_id: &str) -> Result<(), ClientError> {
        if self.group.is_some() {
            return Err(ClientError::AlreadyInGroup);
        }
        let config = MlsGroupCreateConfig::builder()
            .ciphersuite(CIPHERSUITE)
            .use_ratchet_tree_extension(true)
            .build();
        let group = MlsGroup::new_with_group_id(
            &self.provider,
            &self.identity,
            &config,
            GroupId::from_slice(group_id.as_bytes()),
            self.credential.clone(),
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

    /// Validate a peer KeyPackage fetched for `principal` before it reaches MLS processing.
    pub fn validate_key_package(
        &self,
        bytes: &[u8],
        principal: &str,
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
        // Reject other suites before any key material is decoded.
        let Some(suite) = header(6) else {
            return Err(ClientError::MalformedMessage(
                "truncated KeyPackage".to_owned(),
            ));
        };
        if suite != CIPHERSUITE_ID {
            return Err(ClientError::UnsupportedCiphersuite(suite));
        }
        let message = MlsMessageIn::tls_deserialize_exact(bytes)
            .map_err(|error| ClientError::MalformedMessage(debug_detail(error)))?;
        let MlsMessageBodyIn::KeyPackage(key_package) = message.extract() else {
            return Err(ClientError::MalformedMessage(
                "expected a KeyPackage".to_owned(),
            ));
        };
        let key_package: KeyPackage =
            KeyPackageIn::validate(key_package, self.provider.crypto(), ProtocolVersion::Mls10)
                .map_err(|error| ClientError::InvalidKeyPackage(debug_detail(error)))?;
        if key_package.leaf_node().credential().serialized_content() != principal.as_bytes() {
            return Err(ClientError::KeyPackageIdentityMismatch);
        }
        Ok(key_package)
    }

    /// Stage a Commit adding `principal` from its KeyPackage bytes.
    pub fn add_member(
        &mut self,
        principal: &str,
        key_package: &[u8],
    ) -> Result<PendingCommit, ClientError> {
        let key_package = self.validate_key_package(key_package, principal)?;
        let from_epoch = self.epoch()?;
        let provider = &self.provider;
        let identity = &self.identity;
        let group = active(&mut self.group)?;
        let (commit, welcome, _) = group
            .add_members(provider, identity, &[key_package])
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
        let from_epoch = self.epoch()?;
        let provider = &self.provider;
        let identity = &self.identity;
        let group = active(&mut self.group)?;
        let (commit, _, _) = group
            .remove_members(provider, identity, &[leaf])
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
        let from_epoch = self.epoch()?;
        let provider = &self.provider;
        let identity = &self.identity;
        let group = active(&mut self.group)?;
        let bundle = group
            .self_update(provider, identity, Default::default())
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
        let suite = u16::from(welcome.ciphersuite());
        if suite != CIPHERSUITE_ID {
            return Err(ClientError::UnsupportedCiphersuite(suite));
        }
        let config = MlsGroupJoinConfig::builder()
            .use_ratchet_tree_extension(true)
            .build();
        let group = StagedWelcome::new_from_welcome(&self.provider, &config, welcome, None)
            .and_then(|staged| staged.into_group(&self.provider))
            .map_err(|error| ClientError::WelcomeRejected(debug_detail(error)))?;
        let epoch = group.epoch().as_u64();
        self.group = Some(group);
        Ok(epoch)
    }

    /// Encrypt application bytes as a serialized `PrivateMessage` for the current epoch.
    pub fn encrypt(&mut self, plaintext: &[u8]) -> Result<Vec<u8>, ClientError> {
        let provider = &self.provider;
        let identity = &self.identity;
        let group = active(&mut self.group)?;
        group
            .create_message(provider, identity, plaintext)
            .map_err(|error| ClientError::State(debug_detail(error)))?
            .to_bytes()
            .map_err(|error| ClientError::State(debug_detail(error)))
    }

    /// Verify, decrypt, and apply one Commit or application message from the relay.
    pub fn process(&mut self, bytes: &[u8]) -> Result<Incoming, ClientError> {
        let message = MlsMessageIn::tls_deserialize_exact(bytes)
            .map_err(|error| ClientError::MalformedMessage(debug_detail(error)))?;
        let protocol = message
            .try_into_protocol_message()
            .map_err(|error| ClientError::MalformedMessage(debug_detail(error)))?;
        let provider = &self.provider;
        let group = active(&mut self.group)?;
        let processed = group
            .process_message(provider, protocol)
            .map_err(|error| ClientError::Rejected(debug_detail(error)))?;
        let epoch = processed.epoch().as_u64();
        let sender = String::from_utf8_lossy(processed.credential().serialized_content()).into();
        match processed.into_content() {
            ProcessedMessageContent::ApplicationMessage(message) => Ok(Incoming::Application {
                sender,
                epoch,
                plaintext: message.into_bytes(),
            }),
            ProcessedMessageContent::StagedCommitMessage(staged) => {
                let removed_self = staged.self_removed();
                group
                    .merge_staged_commit(provider, *staged)
                    .map_err(|error| ClientError::State(debug_detail(error)))?;
                Ok(Incoming::Commit {
                    epoch: group.epoch().as_u64(),
                    removed_self,
                })
            }
            _ => Err(ClientError::Rejected(
                "standalone proposals are not accepted by this client".to_owned(),
            )),
        }
    }
}
