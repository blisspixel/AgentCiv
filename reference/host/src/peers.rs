//! Optional `discovery.peers`: serving one operator-signed peer list (`docs/PEER_LIST.md`).
//!
//! The operator signs the list offline (`agentciv-archive sign-peer-list`); this host holds only
//! the signed file and the room's public keys, never a private key. At startup the file is
//! checked in the order the contract fixes: byte cap, duplicate members, schema, validity
//! window, origins, entries, signers, publisher binding, every signature, at least one signer
//! among the configured room keys, then freshness. A list that fails any check stops startup
//! with a fixed diagnostic. A list that expires while the host runs is no longer served or
//! advertised.
//!
//! `agentciv-archive`'s `peer_list` module is the offline reader of the same contract. This
//! host does not link that crate, so the checks are implemented again here against the shared
//! schema, and the tests run both the recorded vectors and the schema fixtures through them.
//!
//! Serving a list is a statement by the holder of the room key, not endorsement of a listed
//! room, and it grants nothing. The host fetches no listed URL and contacts no other room.

use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Bytes;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::signature::{self, SignatureAlg};

/// Path of the served list on the discovery origin.
pub const PEERS_PATH: &str = "/.well-known/agentciv-peers.json";
pub const PEER_LIST_PREIMAGE_VERSION: &str = "agentciv-peer-list-v1";
/// Largest accepted list document, in bytes, including insignificant whitespace.
pub const MAX_PEER_LIST_BYTES: usize = 128 * 1024;
/// Longest accepted `not_after - issued_at`: 30 days.
pub const MAX_VALIDITY_SECONDS: i64 = 30 * 86_400;
/// How far `issued_at` may lie ahead of the host clock.
pub const FUTURE_SKEW_SECONDS: i64 = 300;
/// Most room keys a world publishes: the current key plus overlapping rotation.
pub const MAX_ROOM_KEYS: usize = 4;
/// Longest `Cache-Control: max-age` sent with a list; it is never past `not_after`.
pub const MAX_CACHE_SECONDS: i64 = 3600;

const SCHEMA: &str = include_str!("../../../schemas/peer-list.schema.json");

/// A room public key the operator configured. It verifies discovery statements only and is
/// never accepted as a request signing key.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RoomKey {
    pub alg: SignatureAlg,
    pub public_key: Vec<u8>,
}

impl RoomKey {
    pub fn key_id(&self) -> String {
        signature::key_id(self.alg, &self.public_key)
    }

    /// The descriptor's `room_keys` entry.
    pub fn descriptor(&self) -> Value {
        json!({
            "alg": self.alg.as_str(),
            "key_id": self.key_id(),
            "public_key_b64": signature::b64_encode(&self.public_key)
        })
    }
}

/// The room's stated wish about being named in other rooms' lists. It is a request that
/// compliant signers honor, not something this host can enforce.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReferralPreference {
    ListingWelcome,
    NotWanted,
}

impl ReferralPreference {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ListingWelcome => "listing_welcome",
            Self::NotWanted => "not_wanted",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        [Self::ListingWelcome, Self::NotWanted]
            .into_iter()
            .find(|preference| preference.as_str() == value)
    }
}

/// Optional discovery settings. The default publishes nothing.
#[derive(Clone, Debug, Default)]
pub struct DiscoveryConfig {
    /// A signed peer list file. Needs at least one room key.
    pub peers_path: Option<PathBuf>,
    /// The room's public keys, at most [`MAX_ROOM_KEYS`].
    pub room_keys: Vec<RoomKey>,
    pub referral_preference: Option<ReferralPreference>,
}

/// Seconds since the Unix epoch. Tests replace it to move time.
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// The system clock. A clock that cannot be read counts as the far future, so a list is
/// treated as expired, never as fresh.
pub fn system_clock() -> Clock {
    Arc::new(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|elapsed| i64::try_from(elapsed.as_secs()).ok())
            .unwrap_or(i64::MAX)
    })
}

/// Why a list is refused. The codes are the ones `docs/PEER_LIST.md` section 5 fixes, plus
/// `publisher_world_mismatch` for the host's own world binding.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Refusal {
    TooLarge,
    InvalidJson,
    InvalidSchema,
    InvalidTimestamp,
    InvalidValidityWindow,
    ValidityWindowTooLong,
    NonCanonicalOrigin,
    ConsentAfterIssue,
    DiscoveryUrlOriginMismatch,
    SelfListed,
    DuplicatePeer,
    DuplicateSigner,
    PublisherMismatch,
    PublisherWorldMismatch,
    InvalidBase64,
    InvalidPubkeyLength,
    InvalidSignatureLength,
    KeyIdMismatch,
    UnsupportedAlgorithm,
    MalformedPublicKey,
    VerificationFailed,
    UntrustedSigner,
    NotYetValid,
    Expired,
}

impl Refusal {
    pub const fn code(self) -> &'static str {
        match self {
            Self::TooLarge => "peer_list_too_large",
            Self::InvalidJson => "invalid_json",
            Self::InvalidSchema => "invalid_peer_list_schema",
            Self::InvalidTimestamp => "invalid_timestamp",
            Self::InvalidValidityWindow => "invalid_validity_window",
            Self::ValidityWindowTooLong => "validity_window_too_long",
            Self::NonCanonicalOrigin => "non_canonical_origin",
            Self::ConsentAfterIssue => "consent_after_issue",
            Self::DiscoveryUrlOriginMismatch => "discovery_url_origin_mismatch",
            Self::SelfListed => "self_listed",
            Self::DuplicatePeer => "duplicate_peer",
            Self::DuplicateSigner => "duplicate_signer",
            Self::PublisherMismatch => "publisher_mismatch",
            Self::PublisherWorldMismatch => "publisher_world_mismatch",
            Self::InvalidBase64 => "invalid_base64",
            Self::InvalidPubkeyLength => "invalid_pubkey_length",
            Self::InvalidSignatureLength => "invalid_signature_length",
            Self::KeyIdMismatch => "key_id_mismatch",
            Self::UnsupportedAlgorithm => "unsupported_algorithm",
            Self::MalformedPublicKey => "malformed_public_key",
            Self::VerificationFailed => "cryptographic_verification_failed",
            Self::UntrustedSigner => "untrusted_signer",
            Self::NotYetValid => "not_yet_valid",
            Self::Expired => "expired",
        }
    }
}

/// What the caller expects of a list. None of it is read from the list itself.
#[derive(Clone, Copy, Debug, Default)]
pub struct Expectation<'a> {
    /// Evaluation time in POSIX seconds.
    pub now: i64,
    /// The publishing world's id. The host always supplies its own.
    pub world_id: Option<&'a str>,
    /// The publishing origin. The host always supplies its advertised origin.
    pub origin: Option<&'a str>,
    /// Key ids of which at least one must have signed. The host supplies its room keys.
    pub trusted_key_ids: &'a [String],
    /// Algorithms this process may not rely on (a failed startup self-test).
    pub unavailable: &'a [SignatureAlg],
}

/// Facts about a list that passed every check.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Verified {
    pub sequence: u64,
    /// Last second the list is valid, as POSIX seconds.
    pub not_after: i64,
    /// SHA-256 of the signed content, independent of who signed.
    pub content_sha256: String,
}

fn validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| {
        let schema: Value = serde_json::from_str(SCHEMA).expect("bundled peer list schema parses");
        jsonschema::options()
            .should_validate_formats(true)
            .build(&schema)
            .expect("bundled peer list schema compiles")
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A string member of a schema-valid object, or the empty string when it is absent.
fn text<'a>(value: &'a Value, member: &str) -> &'a str {
    value[member].as_str().unwrap_or_default()
}

fn items<'a>(value: &'a Value, member: &str) -> &'a [Value] {
    value[member].as_array().map_or(&[], Vec::as_slice)
}

fn time(value: &Value, member: &str) -> Result<i64, Refusal> {
    signature::parse_not_after(text(value, member)).ok_or(Refusal::InvalidTimestamp)
}

/// Rules the schema pattern cannot state: no default port and no all-digit https host.
fn check_origin(origin: &str) -> Result<(), Refusal> {
    let (scheme, rest) = origin
        .split_once("://")
        .ok_or(Refusal::NonCanonicalOrigin)?;
    let (host, port) = match rest.rsplit_once(':') {
        Some((host, port)) if !port.contains(']') => (host, Some(port)),
        _ => (rest, None),
    };
    let default_port = if scheme == "https" { "443" } else { "80" };
    let numeric_host = scheme == "https"
        && host
            .split('.')
            .all(|label| label.bytes().all(|byte| byte.is_ascii_digit()));
    if port == Some(default_port) || numeric_host {
        return Err(Refusal::NonCanonicalOrigin);
    }
    Ok(())
}

/// The signed content shared by every signature: each line of the preimage except the final
/// `<alg>` and `<key_id>` lines. `list` must already be valid against the schema.
pub fn content(list: &Value) -> String {
    let entries = items(list, "entries");
    let mut lines = vec![
        PEER_LIST_PREIMAGE_VERSION.to_owned(),
        text(list, "list_version").to_owned(),
        text(list, "content_trust").to_owned(),
        text(list, "outside_systems").to_owned(),
        text(list, "publisher_world_id").to_owned(),
        text(list, "publisher_origin").to_owned(),
        list["sequence"].as_u64().unwrap_or_default().to_string(),
        text(list, "issued_at").to_owned(),
        text(list, "not_after").to_owned(),
        entries.len().to_string(),
    ];
    for entry in entries {
        let key_ids: Vec<&str> = items(entry, "peer_key_ids")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let consent = &entry["consent"];
        lines.push("entry".to_owned());
        lines.push(text(entry, "peer_origin").to_owned());
        lines.push(text(entry, "discovery_url").to_owned());
        lines.push(key_ids.join(","));
        lines.push(text(consent, "method").to_owned());
        lines.push(text(consent, "obtained_at").to_owned());
        lines.push(text(consent, "statement").to_owned());
        lines.push(text(consent, "evidence_sha256").to_owned());
        lines.push(text(entry, "note").to_owned());
    }
    lines.iter().fold(String::new(), |mut output, line| {
        output.push_str(line);
        output.push('\n');
        output
    })
}

/// The exact UTF-8 bytes one signature covers: the content followed by `<alg>\n<key_id>\n`.
pub fn preimage(list: &Value, alg: &str, key_id: &str) -> String {
    format!("{}{alg}\n{key_id}\n", content(list))
}

/// Checks that need neither a key nor a clock: contract steps 1 to 7.
fn parse(bytes: &[u8]) -> Result<Value, Refusal> {
    if bytes.len() > MAX_PEER_LIST_BYTES {
        return Err(Refusal::TooLarge);
    }
    let list = crate::validate::parse_unique_json(bytes).ok_or(Refusal::InvalidJson)?;
    if !validator().is_valid(&list) {
        return Err(Refusal::InvalidSchema);
    }
    let issued_at = time(&list, "issued_at")?;
    let not_after = time(&list, "not_after")?;
    if issued_at >= not_after {
        return Err(Refusal::InvalidValidityWindow);
    }
    if not_after - issued_at > MAX_VALIDITY_SECONDS {
        return Err(Refusal::ValidityWindowTooLong);
    }
    let publisher = text(&list, "publisher_origin");
    check_origin(publisher)?;
    let mut peers = BTreeSet::new();
    for entry in items(&list, "entries") {
        if time(&entry["consent"], "obtained_at")? > issued_at {
            return Err(Refusal::ConsentAfterIssue);
        }
        let origin = text(entry, "peer_origin");
        check_origin(origin)?;
        let on_origin = text(entry, "discovery_url")
            .strip_prefix(origin)
            .is_some_and(|path| path.starts_with('/'));
        if !on_origin {
            return Err(Refusal::DiscoveryUrlOriginMismatch);
        }
        if origin == publisher {
            return Err(Refusal::SelfListed);
        }
        if !peers.insert(origin) {
            return Err(Refusal::DuplicatePeer);
        }
    }
    let mut signers = BTreeSet::new();
    for entry in items(&list, "signatures") {
        if !signers.insert(text(entry, "key_id")) {
            return Err(Refusal::DuplicateSigner);
        }
    }
    Ok(list)
}

/// Contract step 9 for one signature.
fn verify_signature(
    list: &Value,
    entry: &Value,
    unavailable: &[SignatureAlg],
) -> Result<(), Refusal> {
    let alg_name = text(entry, "alg");
    let alg = SignatureAlg::parse(alg_name).ok_or(Refusal::UnsupportedAlgorithm)?;
    let public_key =
        signature::canonical_b64decode(text(entry, "pubkey_b64")).ok_or(Refusal::InvalidBase64)?;
    if public_key.len() != alg.public_key_len() {
        return Err(Refusal::InvalidPubkeyLength);
    }
    let bytes = signature::canonical_b64decode(text(entry, "signature_b64"))
        .ok_or(Refusal::InvalidBase64)?;
    if bytes.len() != alg.signature_len() {
        return Err(Refusal::InvalidSignatureLength);
    }
    let key_id = text(entry, "key_id");
    if signature::key_id(alg, &public_key) != key_id {
        return Err(Refusal::KeyIdMismatch);
    }
    if unavailable.contains(&alg) {
        return Err(Refusal::UnsupportedAlgorithm);
    }
    // Only a lone Ed25519 key reports that it does not decode; a composite never names the
    // failing component.
    if alg == SignatureAlg::Ed25519 && !signature::public_key_is_valid(alg, &public_key) {
        return Err(Refusal::MalformedPublicKey);
    }
    let message = preimage(list, alg_name, key_id);
    if signature::verify_raw(alg, &public_key, &bytes, message.as_bytes()) {
        Ok(())
    } else {
        Err(Refusal::VerificationFailed)
    }
}

/// Verify a peer list in the contract's order. The host keeps no earlier list, so the
/// contract's rollback step, which compares against one, is a reader's check and is not made
/// here.
pub fn verify(bytes: &[u8], expected: &Expectation<'_>) -> Result<Verified, Refusal> {
    let list = parse(bytes)?;
    if expected
        .origin
        .is_some_and(|origin| origin != text(&list, "publisher_origin"))
    {
        return Err(Refusal::PublisherMismatch);
    }
    if expected
        .world_id
        .is_some_and(|world| world != text(&list, "publisher_world_id"))
    {
        return Err(Refusal::PublisherWorldMismatch);
    }
    let signatures = items(&list, "signatures");
    for entry in signatures {
        verify_signature(&list, entry, expected.unavailable)?;
    }
    let trusted = |entry: &Value| {
        expected
            .trusted_key_ids
            .iter()
            .any(|key_id| key_id == text(entry, "key_id"))
    };
    if !expected.trusted_key_ids.is_empty() && !signatures.iter().any(trusted) {
        return Err(Refusal::UntrustedSigner);
    }
    let not_after = time(&list, "not_after")?;
    if expected.now < time(&list, "issued_at")? - FUTURE_SKEW_SECONDS {
        return Err(Refusal::NotYetValid);
    }
    if expected.now > not_after {
        return Err(Refusal::Expired);
    }
    Ok(Verified {
        sequence: list["sequence"].as_u64().unwrap_or_default(),
        not_after,
        content_sha256: hex(&Sha256::digest(content(&list).as_bytes())),
    })
}

/// A verified list held in memory: the operator file's exact bytes and when they stop being
/// served.
#[derive(Debug)]
pub struct ServedPeers {
    pub bytes: Bytes,
    /// Quoted SHA-256 of the file bytes.
    pub etag: String,
    pub not_after: i64,
    expiry_logged: AtomicBool,
}

impl ServedPeers {
    /// Read and verify the operator's file. The diagnostics are fixed strings.
    pub fn load(path: &Path, expected: &Expectation<'_>) -> Result<Self, String> {
        let mut bytes = Vec::new();
        fs::File::open(path)
            .and_then(|file| {
                file.take(u64::try_from(MAX_PEER_LIST_BYTES).unwrap_or(u64::MAX) + 1)
                    .read_to_end(&mut bytes)
            })
            .map_err(|_| "peer list file could not be read".to_owned())?;
        let verified = verify(&bytes, expected)
            .map_err(|refusal| format!("peer list refused: {}", refusal.code()))?;
        Ok(Self {
            etag: format!("\"{}\"", hex(&Sha256::digest(&bytes))),
            bytes: Bytes::from(bytes),
            not_after: verified.not_after,
            expiry_logged: AtomicBool::new(false),
        })
    }

    /// Seconds the list stays valid at `now`, or `None` once `not_after` has passed. The
    /// first expired reading writes one log line.
    pub fn remaining(&self, now: i64) -> Option<i64> {
        let remaining = self.not_after.saturating_sub(now);
        if remaining >= 0 {
            return Some(remaining);
        }
        if !self.expiry_logged.swap(true, Ordering::Relaxed) {
            eprintln!(
                "peer list expired; discovery.peers is withdrawn until a restart with a current list"
            );
        }
        None
    }
}

/// Configuration rules for the discovery settings, with fixed diagnostics.
pub fn check_config(discovery: &DiscoveryConfig) -> Result<(), &'static str> {
    if discovery.room_keys.len() > MAX_ROOM_KEYS {
        return Err("at most 4 room keys may be configured");
    }
    let mut key_ids = BTreeSet::new();
    for key in &discovery.room_keys {
        if !signature::public_key_is_valid(key.alg, &key.public_key) {
            return Err("a room key does not decode for its algorithm");
        }
        if !key_ids.insert(key.key_id()) {
            return Err("a room key may be configured only once");
        }
    }
    if discovery.peers_path.is_some() && discovery.room_keys.is_empty() {
        return Err("a peer list needs at least one room key");
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests;
