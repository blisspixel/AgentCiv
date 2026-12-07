//! Cryptographic verification of seal `time_anchor` proofs against caller-supplied trust roots.
//!
//! Two kinds are verified:
//!
//! - `transparency_log_inclusion`: a [c2sp.org/tlog-proof@v1] proof. The logged entry is the
//!   32 raw bytes of `SHA-256(seal_preimage)`, its RFC 9162 leaf hash is
//!   `SHA-256(0x00 || entry)`, and the inclusion proof must reach the root hash of a
//!   [c2sp.org/tlog-checkpoint] signed by a trusted key named after the log origin. Time comes
//!   only from timestamped checkpoint cosignatures ([c2sp.org/tlog-cosignature]) by trusted
//!   keys: Ed25519 (signature type `0x04`) in every build and ML-DSA-44 (`0x06`) with the opt-in
//!   `pq-seal` feature.
//! - `roughtime`: an RFC 10049 Roughtime version 1 request packet followed by the server's
//!   response packet. The request `NONC` must be the 32 raw bytes of `SHA-256(seal_preimage)`.
//!   The delegation certificate and the signed response are checked with Ed25519.
//!
//! `rfc3161_tsa` is never verified cryptographically here (it needs CMS, X.509, and classical
//! RSA or ECDSA verification); it reports `time_anchor_kind_unsupported`.
//!
//! A verified anchor shows that the anchored preimage digest existed no later than each
//! attested time, given trust in the listed log, witness, or server keys. It does not show
//! when the seal's signature bytes were produced, that the time is correct beyond that trust,
//! or anything about identity or authority.
//!
//! [c2sp.org/tlog-proof@v1]: https://c2sp.org/tlog-proof@v1
//! [c2sp.org/tlog-checkpoint]: https://c2sp.org/tlog-checkpoint
//! [c2sp.org/tlog-cosignature]: https://c2sp.org/tlog-cosignature

use crate::seal::{SealError, TimeAnchor, TimeAnchorKind, decode_base64_canonical};
use crate::seal_crypto::verify_ed25519;
use crate::timestamp::{format_utc_seconds, parse_utc_seconds};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256, Sha512};

/// First line of a c2sp.org/tlog-proof@v1 proof.
pub const TLOG_PROOF_HEADER: &str = "c2sp.org/tlog-proof@v1";
/// Note signature type for Ed25519 log signatures (c2sp.org/signed-note).
pub const NOTE_TYPE_ED25519: u8 = 0x01;
/// Note signature type for timestamped Ed25519 checkpoint cosignatures.
pub const NOTE_TYPE_COSIGNATURE_ED25519: u8 = 0x04;
/// Note signature type for timestamped ML-DSA-44 checkpoint cosignatures.
pub const NOTE_TYPE_COSIGNATURE_ML_DSA_44: u8 = 0x06;
/// Maximum signature lines accepted in one checkpoint.
pub const MAX_NOTE_SIGNATURES: usize = 32;
/// Maximum inclusion proof hashes (a 2^63-leaf tree needs at most 63).
pub const MAX_INCLUSION_PROOF_HASHES: usize = 63;
/// ML-DSA-44 public key and signature sizes (FIPS 204).
pub const ML_DSA_44_PUBKEY_BYTES: usize = 1312;
pub const ML_DSA_44_SIGNATURE_BYTES: usize = 2420;
/// Roughtime packet magic `ROUGHTIM`.
pub const ROUGHTIME_MAGIC: &[u8; 8] = b"ROUGHTIM";
/// Roughtime protocol version 1 (RFC 10049).
pub const ROUGHTIME_VERSION_1: u32 = 1;
/// RFC 10049 Section 5.2.1 response signature context, including its terminating zero byte.
pub const ROUGHTIME_RESPONSE_CONTEXT: &[u8] = b"Roughtime v1 response signature\0";
/// RFC 10049 Section 5.2.6 delegation signature context, including its terminating zero byte.
pub const ROUGHTIME_DELEGATION_CONTEXT: &[u8] = b"Roughtime v1 delegation signature\0";
/// Maximum tags in one Roughtime message accepted by this parser.
pub const MAX_ROUGHTIME_TAGS: usize = 64;
/// Maximum PATH entries (RFC 10049 Section 5.2.4).
pub const MAX_ROUGHTIME_PATH: usize = 32;
/// Verification scope string reported for a cryptographically verified anchor.
pub const TIME_ANCHOR_CRYPTOGRAPHIC_SCOPE: &str = "cryptographic_against_caller_trust_roots";

const EM_DASH_SPACE: &str = "\u{2014} ";
const COSIGNATURE_LABEL: &[u8; 12] = b"subtree/v1\n\0";
const MAX_KEY_NAME_BYTES: usize = 255;

/// Algorithm of a time attestation, named as in the weak-algorithm policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AttestationAlgorithm {
    #[serde(rename = "ed25519")]
    Ed25519,
    #[serde(rename = "ml-dsa-44")]
    MlDsa44,
}

impl AttestationAlgorithm {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ed25519 => "ed25519",
            Self::MlDsa44 => "ml-dsa-44",
        }
    }
}

/// One signed statement that the anchored digest existed no later than `existed_no_later_than`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeAttestation {
    /// Trusted key name (cosigner name or Roughtime server name).
    pub signer: String,
    pub algorithm: AttestationAlgorithm,
    /// The attested time: a cosignature timestamp, or Roughtime `MIDP + RADI`.
    pub existed_no_later_than: String,
    /// `existed_no_later_than` as POSIX seconds.
    pub unix_seconds: i64,
}

/// A c2sp.org/signed-note verifier key (`name+hex(key ID)+base64(type || public key)`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteVerifierKey {
    pub name: String,
    pub key_id: [u8; 4],
    pub signature_type: u8,
    pub public_key: Vec<u8>,
}

/// A trusted Roughtime server long-term Ed25519 key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoughtimeServerKey {
    pub name: String,
    pub public_key: [u8; 32],
}

/// Caller-supplied trust roots for time anchors. Nothing here is read from a seal or record.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TimeAnchorTrust {
    /// Checkpoint signer keys. A key named after a log origin authenticates that log; any
    /// trusted key with a timestamped cosignature type contributes a time attestation.
    pub checkpoint_keys: Vec<NoteVerifierKey>,
    pub roughtime_servers: Vec<RoughtimeServerKey>,
}

fn valid_key_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_KEY_NAME_BYTES
        && !name.contains('+')
        && !name.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Compute a c2sp.org/signed-note key ID: `SHA-256(name || 0x0A || type || public key)[:4]`.
pub fn note_key_id(name: &str, signature_type: u8, public_key: &[u8]) -> [u8; 4] {
    let mut hasher = Sha256::new();
    hasher.update(name.as_bytes());
    hasher.update([b'\n', signature_type]);
    hasher.update(public_key);
    let digest = hasher.finalize();
    [digest[0], digest[1], digest[2], digest[3]]
}

/// Encode a vkey string for `name`, `signature_type`, and `public_key`.
pub fn encode_vkey(name: &str, signature_type: u8, public_key: &[u8]) -> String {
    let id = note_key_id(name, signature_type, public_key);
    let mut material = vec![signature_type];
    material.extend_from_slice(public_key);
    format!(
        "{name}+{}+{}",
        id.iter().map(|b| format!("{b:02x}")).collect::<String>(),
        crate::seal::encode_base64(&material)
    )
}

/// Parse a vkey. Supported types: `0x01` and `0x04` (32-byte Ed25519) and `0x06`
/// (1312-byte ML-DSA-44). The key ID must equal the recommended derivation.
pub fn parse_vkey(text: &str) -> Result<NoteVerifierKey, SealError> {
    // The base64 key material may itself contain `+`, so split on the first two only.
    let mut parts = text.splitn(3, '+');
    let (Some(name), Some(id_hex), Some(material_b64)) = (parts.next(), parts.next(), parts.next())
    else {
        return Err(SealError::InvalidTrustRoot);
    };
    if !valid_key_name(name) || id_hex.len() != 8 {
        return Err(SealError::InvalidTrustRoot);
    }
    let id = u32::from_str_radix(id_hex, 16)
        .ok()
        .filter(|_| {
            id_hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
        .ok_or(SealError::InvalidTrustRoot)?
        .to_be_bytes();
    let material =
        decode_base64_canonical(material_b64).map_err(|_| SealError::InvalidTrustRoot)?;
    let (&signature_type, public_key) =
        material.split_first().ok_or(SealError::InvalidTrustRoot)?;
    let expected_len = match signature_type {
        NOTE_TYPE_ED25519 | NOTE_TYPE_COSIGNATURE_ED25519 => 32,
        NOTE_TYPE_COSIGNATURE_ML_DSA_44 => ML_DSA_44_PUBKEY_BYTES,
        _ => return Err(SealError::InvalidTrustRoot),
    };
    if public_key.len() != expected_len || note_key_id(name, signature_type, public_key) != id {
        return Err(SealError::InvalidTrustRoot);
    }
    Ok(NoteVerifierKey {
        name: name.to_owned(),
        key_id: id,
        signature_type,
        public_key: public_key.to_vec(),
    })
}

/// Verify a time anchor whose `anchored_digest_sha256` already equals `SHA-256(preimage)`.
///
/// Returns the time attestations from trusted keys. Errors:
/// `time_anchor_kind_unsupported` (RFC 3161), `time_anchor_authority_untrusted` (no trusted
/// key for `authority`), and specific `time_anchor_*` codes for proofs that fail.
pub fn verify_time_anchor(
    anchor: &TimeAnchor,
    trust: &TimeAnchorTrust,
) -> Result<Vec<TimeAttestation>, SealError> {
    let digest =
        hex_to_32(&anchor.anchored_digest_sha256).ok_or(SealError::TimeAnchorDigestMismatch)?;
    let observed_at =
        parse_utc_seconds(&anchor.observed_at).ok_or(SealError::TimeAnchorTimeMismatch)?;
    let proof = decode_base64_canonical(&anchor.proof_base64)?;
    match anchor.kind {
        TimeAnchorKind::Rfc3161Tsa => Err(SealError::TimeAnchorKindUnsupported),
        TimeAnchorKind::TransparencyLogInclusion => {
            verify_tlog_anchor(&anchor.authority, &digest, observed_at, &proof, trust)
        }
        TimeAnchorKind::Roughtime => {
            let server = trust
                .roughtime_servers
                .iter()
                .find(|server| server.name == anchor.authority)
                .ok_or(SealError::TimeAnchorAuthorityUntrusted)?;
            let response = verify_roughtime_proof(&proof, &server.public_key)?;
            if response.nonce != digest {
                return Err(SealError::TimeAnchorNonceMismatch);
            }
            if response.midpoint != observed_at {
                return Err(SealError::TimeAnchorTimeMismatch);
            }
            let bound = response.midpoint + i64::from(response.radius);
            Ok(vec![TimeAttestation {
                signer: server.name.clone(),
                algorithm: AttestationAlgorithm::Ed25519,
                existed_no_later_than: format_utc_seconds(bound)
                    .ok_or(SealError::TimeAnchorProofMalformed)?,
                unix_seconds: bound,
            }])
        }
    }
}

/// Anchor status: no `time_anchor` in the seal.
pub const ANCHOR_NOT_PRESENT: &str = "not_present";
/// Anchor status: present, but no trust roots were supplied.
pub const ANCHOR_NOT_ATTEMPTED: &str = "not_attempted";
/// Anchor status: verified against the caller's trust roots.
pub const ANCHOR_VERIFIED: &str = "verified";
/// Anchor status: the authority is trusted and the proof failed.
pub const ANCHOR_FAILED: &str = "failed";
/// Anchor status: no trusted key or server for the anchor's `authority`.
pub const ANCHOR_AUTHORITY_UNTRUSTED: &str = "authority_untrusted";
/// Anchor status: a kind this tool does not verify cryptographically (`rfc3161_tsa`).
pub const ANCHOR_KIND_UNSUPPORTED: &str = "kind_unsupported";

/// The outcome of attempting to verify an optional time anchor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnchorOutcome {
    pub status: &'static str,
    pub error: Option<SealError>,
    pub attestations: Vec<TimeAttestation>,
}

impl AnchorOutcome {
    pub fn is_verified(&self) -> bool {
        self.status == ANCHOR_VERIFIED
    }

    /// The error to raise in strict verification: only a proof that failed for a trusted
    /// authority. Untrusted authorities and unsupported kinds are reported, not raised.
    pub fn failure(&self) -> Option<SealError> {
        (self.status == ANCHOR_FAILED)
            .then_some(self.error)
            .flatten()
    }
}

/// Verify `anchor` (already structurally validated and digest-bound) when `trust` is supplied.
pub fn anchor_outcome(
    anchor: Option<&TimeAnchor>,
    trust: Option<&TimeAnchorTrust>,
) -> AnchorOutcome {
    let (status, error, attestations) = match (anchor, trust) {
        (None, _) => (ANCHOR_NOT_PRESENT, None, Vec::new()),
        (Some(_), None) => (ANCHOR_NOT_ATTEMPTED, None, Vec::new()),
        (Some(anchor), Some(trust)) => match verify_time_anchor(anchor, trust) {
            Ok(attestations) => (ANCHOR_VERIFIED, None, attestations),
            Err(SealError::TimeAnchorAuthorityUntrusted) => (
                ANCHOR_AUTHORITY_UNTRUSTED,
                Some(SealError::TimeAnchorAuthorityUntrusted),
                Vec::new(),
            ),
            Err(SealError::TimeAnchorKindUnsupported) => (
                ANCHOR_KIND_UNSUPPORTED,
                Some(SealError::TimeAnchorKindUnsupported),
                Vec::new(),
            ),
            Err(error) => (ANCHOR_FAILED, Some(error), Vec::new()),
        },
    };
    AnchorOutcome {
        status,
        error,
        attestations,
    }
}

/// Exactly 64 lowercase hex digits, as the seal schemas require. `from_str_radix` is not
/// used: it also takes a leading `+` and upper case, so several texts would name one digest.
fn hex_to_32(text: &str) -> Option<[u8; 32]> {
    const fn nibble(digit: u8) -> Option<u8> {
        match digit {
            b'0'..=b'9' => Some(digit - b'0'),
            b'a'..=b'f' => Some(digit - b'a' + 10),
            _ => None,
        }
    }
    let bytes = text.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (slot, [high, low]) in out.iter_mut().zip(bytes.as_chunks::<2>().0) {
        *slot = (nibble(*high)? << 4) | nibble(*low)?;
    }
    Some(out)
}

// ---------------------------------------------------------------------------
// Transparency log proofs
// ---------------------------------------------------------------------------

/// A parsed c2sp.org/tlog-proof@v1 proof.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TlogProof {
    pub index: u64,
    pub inclusion: Vec<[u8; 32]>,
    pub checkpoint: Checkpoint,
}

/// A parsed c2sp.org/tlog-checkpoint signed note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkpoint {
    /// The note text, including its final newline.
    pub text: String,
    pub origin: String,
    pub tree_size: u64,
    pub root_hash: [u8; 32],
    pub signatures: Vec<NoteSignature>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteSignature {
    pub name: String,
    pub key_id: [u8; 4],
    pub value: Vec<u8>,
}

fn parse_decimal_u64(text: &str) -> Option<u64> {
    if text.is_empty() || (text.len() > 1 && text.starts_with('0')) {
        return None;
    }
    if !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

fn decode_hash(line: &str) -> Option<[u8; 32]> {
    decode_base64_canonical(line).ok()?.try_into().ok()
}

/// Parse a c2sp.org/tlog-checkpoint signed note.
pub fn parse_checkpoint(note: &str) -> Result<Checkpoint, SealError> {
    let malformed = SealError::TimeAnchorProofMalformed;
    if note.chars().any(|c| c.is_control() && c != '\n') {
        return Err(malformed);
    }
    let split = note.rfind("\n\n").ok_or(malformed)?;
    let text = &note[..=split];
    let signature_block = &note[split + 2..];
    let mut lines = text.strip_suffix('\n').ok_or(malformed)?.split('\n');
    let origin = lines
        .next()
        .filter(|line| !line.is_empty())
        .ok_or(malformed)?;
    let tree_size = lines.next().and_then(parse_decimal_u64).ok_or(malformed)?;
    let root_hash = lines.next().and_then(decode_hash).ok_or(malformed)?;
    if lines.any(str::is_empty) {
        return Err(malformed);
    }
    let body = signature_block.strip_suffix('\n').ok_or(malformed)?;
    let mut signatures: Vec<NoteSignature> = Vec::new();
    for line in body.split('\n') {
        let rest = line.strip_prefix(EM_DASH_SPACE).ok_or(malformed)?;
        let (name, value_b64) = rest.split_once(' ').ok_or(malformed)?;
        if !valid_key_name(name) {
            return Err(malformed);
        }
        let raw = decode_base64_canonical(value_b64).map_err(|_| malformed)?;
        if raw.len() < 5 {
            return Err(malformed);
        }
        let key_id = [raw[0], raw[1], raw[2], raw[3]];
        if signatures
            .iter()
            .any(|existing| existing.name == name && existing.key_id == key_id)
        {
            return Err(malformed);
        }
        signatures.push(NoteSignature {
            name: name.to_owned(),
            key_id,
            value: raw[4..].to_vec(),
        });
        if signatures.len() > MAX_NOTE_SIGNATURES {
            return Err(malformed);
        }
    }
    Ok(Checkpoint {
        text: text.to_owned(),
        origin: origin.to_owned(),
        tree_size,
        root_hash,
        signatures,
    })
}

/// Parse a c2sp.org/tlog-proof@v1 proof. The optional `extra` line is accepted and ignored,
/// since it is not authenticated.
pub fn parse_tlog_proof(bytes: &[u8]) -> Result<TlogProof, SealError> {
    let malformed = SealError::TimeAnchorProofMalformed;
    let text = std::str::from_utf8(bytes).map_err(|_| malformed)?;
    let (head, checkpoint) = text.split_once("\n\n").ok_or(malformed)?;
    let mut lines = head.split('\n');
    if lines.next() != Some(TLOG_PROOF_HEADER) {
        return Err(malformed);
    }
    let mut line = lines.next().ok_or(malformed)?;
    if let Some(extra) = line.strip_prefix("extra ") {
        decode_base64_canonical(extra).map_err(|_| malformed)?;
        line = lines.next().ok_or(malformed)?;
    }
    let index = line
        .strip_prefix("index ")
        .and_then(parse_decimal_u64)
        .ok_or(malformed)?;
    let inclusion = lines
        .map(|line| decode_hash(line).ok_or(malformed))
        .collect::<Result<Vec<_>, _>>()?;
    if inclusion.len() > MAX_INCLUSION_PROOF_HASHES {
        return Err(malformed);
    }
    Ok(TlogProof {
        index,
        inclusion,
        checkpoint: parse_checkpoint(checkpoint)?,
    })
}

/// RFC 9162 leaf hash `SHA-256(0x00 || entry)`.
pub fn rfc9162_leaf_hash(entry: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update([0x00]);
    hasher.update(entry);
    hasher.finalize().into()
}

fn rfc9162_node_hash(left: &[u8; 32], right: &[u8; 32]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update([0x01]);
    hasher.update(left);
    hasher.update(right);
    hasher.finalize().into()
}

/// Verify an RFC 9162 Section 2.1.3.2 inclusion proof.
pub fn verify_rfc9162_inclusion(
    leaf_index: u64,
    tree_size: u64,
    leaf_hash: &[u8; 32],
    proof: &[[u8; 32]],
    root: &[u8; 32],
) -> bool {
    if leaf_index >= tree_size {
        return false;
    }
    let mut fn_index = leaf_index;
    let mut sn = tree_size - 1;
    let mut current = *leaf_hash;
    for sibling in proof {
        if sn == 0 {
            return false;
        }
        if fn_index & 1 == 1 || fn_index == sn {
            current = rfc9162_node_hash(sibling, &current);
            while fn_index & 1 == 0 && fn_index != 0 {
                fn_index >>= 1;
                sn >>= 1;
            }
        } else {
            current = rfc9162_node_hash(&current, sibling);
        }
        fn_index >>= 1;
        sn >>= 1;
    }
    sn == 0 && &current == root
}

/// Signed message for a timestamped Ed25519 checkpoint cosignature (c2sp.org/tlog-cosignature).
pub fn ed25519_cosignature_message(timestamp: u64, checkpoint_text: &str) -> Vec<u8> {
    let mut message = format!("cosignature/v1\ntime {timestamp}\n").into_bytes();
    message.extend_from_slice(checkpoint_text.as_bytes());
    message
}

/// Signed `CosignedSubtree` bytes for an ML-DSA-44 checkpoint cosignature
/// (c2sp.org/tlog-cosignature, `start = 0`, `end = tree size`).
pub fn ml_dsa_44_cosigned_subtree(
    cosigner_name: &str,
    timestamp: u64,
    origin: &str,
    tree_size: u64,
    root_hash: &[u8; 32],
) -> Result<Vec<u8>, SealError> {
    let name_len =
        u8::try_from(cosigner_name.len()).map_err(|_| SealError::TimeAnchorProofMalformed)?;
    let origin_len = u8::try_from(origin.len()).map_err(|_| SealError::TimeAnchorProofMalformed)?;
    let mut message = Vec::with_capacity(12 + 1 + cosigner_name.len() + 8 + 1 + origin.len() + 48);
    message.extend_from_slice(COSIGNATURE_LABEL);
    message.push(name_len);
    message.extend_from_slice(cosigner_name.as_bytes());
    message.extend_from_slice(&timestamp.to_be_bytes());
    message.push(origin_len);
    message.extend_from_slice(origin.as_bytes());
    message.extend_from_slice(&0u64.to_be_bytes());
    message.extend_from_slice(&tree_size.to_be_bytes());
    message.extend_from_slice(root_hash);
    Ok(message)
}

#[cfg(feature = "pq-seal")]
fn verify_ml_dsa_44(public_key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    use ml_dsa::{EncodedVerifyingKey, MlDsa44, Signature, VerifyingKey};
    let Ok(encoded) = EncodedVerifyingKey::<MlDsa44>::try_from(public_key) else {
        return false;
    };
    let key = VerifyingKey::<MlDsa44>::decode(&encoded);
    Signature::<MlDsa44>::try_from(signature)
        .is_ok_and(|signature| key.verify_with_context(message, b"", &signature))
}

fn split_timestamp(value: &[u8], signature_len: usize) -> Result<(u64, &[u8]), SealError> {
    if value.len() != 8 + signature_len {
        return Err(SealError::TimeAnchorSignatureInvalid);
    }
    let (time, signature) = value.split_at(8);
    let time = u64::from_be_bytes(
        time.try_into()
            .map_err(|_| SealError::TimeAnchorProofMalformed)?,
    );
    Ok((time, signature))
}

fn attestation_seconds(timestamp: u64) -> Result<(i64, String), SealError> {
    let seconds = i64::try_from(timestamp).map_err(|_| SealError::TimeAnchorProofMalformed)?;
    let text = format_utc_seconds(seconds).ok_or(SealError::TimeAnchorProofMalformed)?;
    Ok((seconds, text))
}

/// Outcome of checking the signatures on one checkpoint.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CheckpointSignatures {
    pub log_authenticated: bool,
    pub attestations: Vec<TimeAttestation>,
    /// Trusted signatures this build cannot verify (ML-DSA-44 without `pq-seal`); ignored.
    pub unsupported_trusted_signatures: usize,
}

/// Verify every signature line on `checkpoint` that matches a trusted key (by name and key
/// ID). Unknown keys are ignored. Any trusted signature that fails rejects the whole note.
pub fn verify_checkpoint_signatures(
    checkpoint: &Checkpoint,
    keys: &[NoteVerifierKey],
) -> Result<CheckpointSignatures, SealError> {
    let mut outcome = CheckpointSignatures::default();
    for line in &checkpoint.signatures {
        let Some(key) = keys
            .iter()
            .find(|key| key.name == line.name && key.key_id == line.key_id)
        else {
            continue;
        };
        let is_log = key.name == checkpoint.origin;
        match key.signature_type {
            NOTE_TYPE_ED25519 => {
                verify_ed25519(&key.public_key, checkpoint.text.as_bytes(), &line.value)
                    .map_err(|_| SealError::TimeAnchorSignatureInvalid)?;
                outcome.log_authenticated |= is_log;
            }
            NOTE_TYPE_COSIGNATURE_ED25519 => {
                let (time, signature) = split_timestamp(&line.value, 64)?;
                let message = ed25519_cosignature_message(time, &checkpoint.text);
                verify_ed25519(&key.public_key, &message, signature)
                    .map_err(|_| SealError::TimeAnchorSignatureInvalid)?;
                let (unix_seconds, text) = attestation_seconds(time)?;
                outcome.log_authenticated |= is_log;
                outcome.attestations.push(TimeAttestation {
                    signer: key.name.clone(),
                    algorithm: AttestationAlgorithm::Ed25519,
                    existed_no_later_than: text,
                    unix_seconds,
                });
            }
            _ => {
                let (time, signature) = split_timestamp(&line.value, ML_DSA_44_SIGNATURE_BYTES)?;
                let message = ml_dsa_44_cosigned_subtree(
                    &key.name,
                    time,
                    &checkpoint.origin,
                    checkpoint.tree_size,
                    &checkpoint.root_hash,
                )?;
                #[cfg(feature = "pq-seal")]
                {
                    if !verify_ml_dsa_44(&key.public_key, &message, signature) {
                        return Err(SealError::TimeAnchorSignatureInvalid);
                    }
                    let (unix_seconds, text) = attestation_seconds(time)?;
                    outcome.log_authenticated |= is_log;
                    outcome.attestations.push(TimeAttestation {
                        signer: key.name.clone(),
                        algorithm: AttestationAlgorithm::MlDsa44,
                        existed_no_later_than: text,
                        unix_seconds,
                    });
                }
                #[cfg(not(feature = "pq-seal"))]
                {
                    let _ = (message, signature, is_log);
                    outcome.unsupported_trusted_signatures += 1;
                }
            }
        }
    }
    Ok(outcome)
}

fn verify_tlog_anchor(
    authority: &str,
    digest: &[u8; 32],
    observed_at: i64,
    proof: &[u8],
    trust: &TimeAnchorTrust,
) -> Result<Vec<TimeAttestation>, SealError> {
    if !trust
        .checkpoint_keys
        .iter()
        .any(|key| key.name == authority)
    {
        return Err(SealError::TimeAnchorAuthorityUntrusted);
    }
    let proof = parse_tlog_proof(proof)?;
    if proof.checkpoint.origin != authority {
        return Err(SealError::TimeAnchorAuthorityMismatch);
    }
    let signatures = verify_checkpoint_signatures(&proof.checkpoint, &trust.checkpoint_keys)?;
    if !signatures.log_authenticated {
        return Err(SealError::TimeAnchorLogUnauthenticated);
    }
    if !verify_rfc9162_inclusion(
        proof.index,
        proof.checkpoint.tree_size,
        &rfc9162_leaf_hash(digest),
        &proof.inclusion,
        &proof.checkpoint.root_hash,
    ) {
        return Err(SealError::TimeAnchorInclusionInvalid);
    }
    if signatures.attestations.is_empty() {
        return Err(SealError::TimeAnchorNotTimestamped);
    }
    if !signatures
        .attestations
        .iter()
        .any(|attestation| attestation.unix_seconds == observed_at)
    {
        return Err(SealError::TimeAnchorTimeMismatch);
    }
    Ok(signatures.attestations)
}

// ---------------------------------------------------------------------------
// Roughtime (RFC 10049)
// ---------------------------------------------------------------------------

/// Encode an ASCII Roughtime tag (up to four capital letters, zero padded) as its uint32.
pub const fn roughtime_tag(name: &[u8]) -> u32 {
    let mut bytes = [0u8; 4];
    let mut index = 0;
    while index < name.len() {
        bytes[index] = name[index];
        index += 1;
    }
    u32::from_le_bytes(bytes)
}

const TAG_SIG: u32 = roughtime_tag(b"SIG");
const TAG_VER: u32 = roughtime_tag(b"VER");
const TAG_SRV: u32 = roughtime_tag(b"SRV");
const TAG_NONC: u32 = roughtime_tag(b"NONC");
const TAG_DELE: u32 = roughtime_tag(b"DELE");
const TAG_TYPE: u32 = roughtime_tag(b"TYPE");
const TAG_PATH: u32 = roughtime_tag(b"PATH");
const TAG_RADI: u32 = roughtime_tag(b"RADI");
const TAG_PUBK: u32 = roughtime_tag(b"PUBK");
const TAG_MIDP: u32 = roughtime_tag(b"MIDP");
const TAG_SREP: u32 = roughtime_tag(b"SREP");
const TAG_VERS: u32 = roughtime_tag(b"VERS");
const TAG_MINT: u32 = roughtime_tag(b"MINT");
const TAG_ROOT: u32 = roughtime_tag(b"ROOT");
const TAG_CERT: u32 = roughtime_tag(b"CERT");
const TAG_MAXT: u32 = roughtime_tag(b"MAXT");
const TAG_INDX: u32 = roughtime_tag(b"INDX");

/// A parsed Roughtime message: tags in ascending order with their value bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoughtimeMessage<'a> {
    pub pairs: Vec<(u32, &'a [u8])>,
}

impl<'a> RoughtimeMessage<'a> {
    pub fn get(&self, tag: u32) -> Option<&'a [u8]> {
        self.pairs
            .iter()
            .find(|(candidate, _)| *candidate == tag)
            .map(|(_, value)| *value)
    }

    fn require(&self, tag: u32) -> Result<&'a [u8], SealError> {
        self.get(tag).ok_or(SealError::TimeAnchorProofMalformed)
    }
}

fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn exact_u32(value: &[u8]) -> Result<u32, SealError> {
    let array: [u8; 4] = value
        .try_into()
        .map_err(|_| SealError::TimeAnchorProofMalformed)?;
    Ok(u32::from_le_bytes(array))
}

fn exact_u64(value: &[u8]) -> Result<u64, SealError> {
    let array: [u8; 8] = value
        .try_into()
        .map_err(|_| SealError::TimeAnchorProofMalformed)?;
    Ok(u64::from_le_bytes(array))
}

fn version_list(value: &[u8]) -> Result<Vec<u32>, SealError> {
    if value.is_empty() || !value.len().is_multiple_of(4) || value.len() > 32 * 4 {
        return Err(SealError::TimeAnchorProofMalformed);
    }
    let versions: Vec<u32> = value
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| u32::from_le_bytes(*chunk))
        .collect();
    if versions.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(SealError::TimeAnchorProofMalformed);
    }
    Ok(versions)
}

/// Parse an RFC 10049 Section 4 message with strict header checks.
pub fn parse_roughtime_message(bytes: &[u8]) -> Result<RoughtimeMessage<'_>, SealError> {
    let malformed = SealError::TimeAnchorProofMalformed;
    let count = read_u32(bytes, 0).ok_or(malformed)? as usize;
    if count == 0 || count > MAX_ROUGHTIME_TAGS {
        return Err(malformed);
    }
    let header = 4 + 4 * (count - 1) + 4 * count;
    let values = bytes.get(header..).ok_or(malformed)?;
    let mut offsets = vec![0usize];
    for index in 0..count - 1 {
        offsets.push(read_u32(bytes, 4 + 4 * index).ok_or(malformed)? as usize);
    }
    let mut pairs = Vec::with_capacity(count);
    let mut previous_tag: Option<u32> = None;
    for index in 0..count {
        let tag = read_u32(bytes, 4 + 4 * (count - 1) + 4 * index).ok_or(malformed)?;
        if previous_tag.is_some_and(|previous| previous >= tag) {
            return Err(malformed);
        }
        previous_tag = Some(tag);
        let start = offsets[index];
        let end = offsets.get(index + 1).copied().unwrap_or(values.len());
        if start % 4 != 0 || end % 4 != 0 || start > end || end > values.len() {
            return Err(malformed);
        }
        pairs.push((tag, &values[start..end]));
    }
    Ok(RoughtimeMessage { pairs })
}

/// One `ROUGHTIM` packet split off the front of a byte string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoughtimePacket<'a> {
    /// The whole packet, including the `ROUGHTIM` header.
    pub packet: &'a [u8],
    /// The Roughtime message inside the packet.
    pub message: &'a [u8],
    /// Bytes after the packet.
    pub rest: &'a [u8],
}

/// Split one `ROUGHTIM` packet off the front of `bytes`.
pub fn split_roughtime_packet(bytes: &[u8]) -> Result<RoughtimePacket<'_>, SealError> {
    let malformed = SealError::TimeAnchorProofMalformed;
    if bytes.get(..8) != Some(ROUGHTIME_MAGIC.as_slice()) {
        return Err(malformed);
    }
    let length = read_u32(bytes, 8).ok_or(malformed)? as usize;
    let end = 12usize.checked_add(length).ok_or(malformed)?;
    let packet = bytes.get(..end).ok_or(malformed)?;
    Ok(RoughtimePacket {
        packet,
        message: &packet[12..],
        rest: &bytes[end..],
    })
}

fn roughtime_hash(parts: &[&[u8]]) -> [u8; 32] {
    let mut hasher = Sha512::new();
    for part in parts {
        hasher.update(part);
    }
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest[..32]);
    out
}

/// RFC 10049 Section 5.1.4 `SRV` value: `SHA-512(0xff || public_key)[:32]`.
pub fn roughtime_srv(public_key: &[u8; 32]) -> [u8; 32] {
    roughtime_hash(&[&[0xff], public_key])
}

/// RFC 10049 Section 5.3 Merkle leaf value for a full request packet.
pub fn roughtime_leaf(request_packet: &[u8]) -> [u8; 32] {
    roughtime_hash(&[&[0x00], request_packet])
}

/// RFC 10049 Section 5.3 interior node value.
pub fn roughtime_node(left: &[u8; 32], right: &[u8; 32]) -> [u8; 32] {
    roughtime_hash(&[&[0x01], left, right])
}

/// A verified Roughtime response.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoughtimeResponse {
    pub nonce: [u8; 32],
    pub midpoint: i64,
    pub radius: u32,
}

/// Verify an RFC 10049 version 1 request packet and response packet pair (concatenated)
/// against a trusted long-term Ed25519 public key, following Section 5.4.
pub fn verify_roughtime_proof(
    proof: &[u8],
    long_term_key: &[u8; 32],
) -> Result<RoughtimeResponse, SealError> {
    let malformed = SealError::TimeAnchorProofMalformed;
    let request_packet = split_roughtime_packet(proof)?;
    let response_packet = split_roughtime_packet(request_packet.rest)?;
    if !response_packet.rest.is_empty() {
        return Err(malformed);
    }
    let request = parse_roughtime_message(request_packet.message)?;
    if !version_list(request.require(TAG_VER)?)?.contains(&ROUGHTIME_VERSION_1)
        || exact_u32(request.require(TAG_TYPE)?)? != 0
    {
        return Err(malformed);
    }
    let nonce: [u8; 32] = request
        .require(TAG_NONC)?
        .try_into()
        .map_err(|_| malformed)?;
    if let Some(srv) = request.get(TAG_SRV)
        && srv != roughtime_srv(long_term_key)
    {
        return Err(SealError::TimeAnchorAuthorityMismatch);
    }

    let response = parse_roughtime_message(response_packet.message)?;
    if exact_u32(response.require(TAG_TYPE)?)? != 1 {
        return Err(malformed);
    }
    if response.require(TAG_NONC)? != nonce {
        return Err(SealError::TimeAnchorNonceMismatch);
    }
    let signature = response.require(TAG_SIG)?;
    let srep_bytes = response.require(TAG_SREP)?;
    let srep = parse_roughtime_message(srep_bytes)?;
    let version = exact_u32(srep.require(TAG_VER)?)?;
    let radius = exact_u32(srep.require(TAG_RADI)?)?;
    let midpoint = exact_u64(srep.require(TAG_MIDP)?)?;
    let root: [u8; 32] = srep.require(TAG_ROOT)?.try_into().map_err(|_| malformed)?;
    if version != ROUGHTIME_VERSION_1
        || !version_list(srep.require(TAG_VERS)?)?.contains(&version)
        || radius == 0
    {
        return Err(malformed);
    }

    let cert = parse_roughtime_message(response.require(TAG_CERT)?)?;
    let cert_signature = cert.require(TAG_SIG)?;
    let dele_bytes = cert.require(TAG_DELE)?;
    let dele = parse_roughtime_message(dele_bytes)?;
    let delegated_key = dele.require(TAG_PUBK)?;
    let min_time = exact_u64(dele.require(TAG_MINT)?)?;
    let max_time = exact_u64(dele.require(TAG_MAXT)?)?;

    let mut delegation_message = ROUGHTIME_DELEGATION_CONTEXT.to_vec();
    delegation_message.extend_from_slice(dele_bytes);
    verify_ed25519(long_term_key, &delegation_message, cert_signature)
        .map_err(|_| SealError::TimeAnchorDelegationInvalid)?;
    if midpoint < min_time || midpoint > max_time {
        return Err(SealError::TimeAnchorDelegationInvalid);
    }
    let mut response_message = ROUGHTIME_RESPONSE_CONTEXT.to_vec();
    response_message.extend_from_slice(srep_bytes);
    verify_ed25519(delegated_key, &response_message, signature)
        .map_err(|_| SealError::TimeAnchorSignatureInvalid)?;

    let path = response.require(TAG_PATH)?;
    let mut index = exact_u32(response.require(TAG_INDX)?)?;
    let (nodes, remainder) = path.as_chunks::<32>();
    if !remainder.is_empty() || nodes.len() > MAX_ROUGHTIME_PATH {
        return Err(malformed);
    }
    let mut hash = roughtime_leaf(request_packet.packet);
    for node in nodes {
        hash = if index & 1 == 0 {
            roughtime_node(&hash, node)
        } else {
            roughtime_node(node, &hash)
        };
        index >>= 1;
    }
    if index != 0 || hash != root {
        return Err(SealError::TimeAnchorInclusionInvalid);
    }
    let midpoint = i64::try_from(midpoint).map_err(|_| malformed)?;
    if format_utc_seconds(midpoint.saturating_add(i64::from(radius))).is_none() {
        return Err(malformed);
    }
    Ok(RoughtimeResponse {
        nonce,
        midpoint,
        radius,
    })
}

/// Encode a Roughtime message from `(tag, value)` pairs (sorted by tag here).
/// Values must have lengths that are multiples of four.
pub fn encode_roughtime_message(pairs: &[(u32, &[u8])]) -> Vec<u8> {
    let mut sorted = pairs.to_vec();
    sorted.sort_by_key(|(tag, _)| *tag);
    let count = u32::try_from(sorted.len()).expect("bounded tag count");
    let mut out = count.to_le_bytes().to_vec();
    let mut offset = 0u32;
    for (_, value) in sorted.iter().take(sorted.len().saturating_sub(1)) {
        offset += u32::try_from(value.len()).expect("bounded value");
        out.extend_from_slice(&offset.to_le_bytes());
    }
    for (tag, _) in &sorted {
        out.extend_from_slice(&tag.to_le_bytes());
    }
    for (_, value) in &sorted {
        out.extend_from_slice(value);
    }
    out
}

/// Wrap a Roughtime message in a `ROUGHTIM` packet.
pub fn encode_roughtime_packet(message: &[u8]) -> Vec<u8> {
    let mut out = ROUGHTIME_MAGIC.to_vec();
    out.extend_from_slice(
        &u32::try_from(message.len())
            .expect("bounded message")
            .to_le_bytes(),
    );
    out.extend_from_slice(message);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_match_rfc_10049_registry_values() {
        assert_eq!(TAG_SIG, 0x0047_4953);
        assert_eq!(TAG_VER, 0x0052_4556);
        assert_eq!(TAG_SRV, 0x0056_5253);
        assert_eq!(TAG_NONC, 0x434e_4f4e);
        assert_eq!(TAG_DELE, 0x454c_4544);
        assert_eq!(TAG_TYPE, 0x4550_5954);
        assert_eq!(TAG_PATH, 0x4854_4150);
        assert_eq!(TAG_RADI, 0x4944_4152);
        assert_eq!(TAG_PUBK, 0x4b42_5550);
        assert_eq!(TAG_MIDP, 0x5044_494d);
        assert_eq!(TAG_SREP, 0x5045_5253);
        assert_eq!(TAG_VERS, 0x5352_4556);
        assert_eq!(TAG_MINT, 0x544e_494d);
        assert_eq!(TAG_ROOT, 0x544f_4f52);
        assert_eq!(TAG_CERT, 0x5452_4543);
        assert_eq!(TAG_MAXT, 0x5458_414d);
        assert_eq!(TAG_INDX, 0x5844_4e49);
    }

    #[test]
    fn message_parser_rejects_bad_headers() {
        let ok = encode_roughtime_message(&[(TAG_TYPE, &[0, 0, 0, 0]), (TAG_NONC, &[1u8; 32])]);
        let parsed = parse_roughtime_message(&ok).unwrap();
        assert_eq!(parsed.pairs.len(), 2);
        assert_eq!(parsed.get(TAG_NONC), Some([1u8; 32].as_slice()));
        assert_eq!(parsed.get(TAG_SIG), None);
        let mut cases: Vec<Vec<u8>> = vec![
            vec![],
            0u32.to_le_bytes().to_vec(),
            65u32.to_le_bytes().to_vec(),
            ok[..10].to_vec(),
        ];
        // Unsorted tags.
        let mut swapped = ok.clone();
        swapped[8..12].copy_from_slice(&TAG_TYPE.to_le_bytes());
        swapped[12..16].copy_from_slice(&TAG_NONC.to_le_bytes());
        cases.push(swapped);
        // Offset not a multiple of four.
        let mut misaligned = ok.clone();
        misaligned[4..8].copy_from_slice(&2u32.to_le_bytes());
        cases.push(misaligned);
        // Offset past the end.
        let mut overflow = ok.clone();
        overflow[4..8].copy_from_slice(&400u32.to_le_bytes());
        cases.push(overflow);
        for case in cases {
            assert_eq!(
                parse_roughtime_message(&case),
                Err(SealError::TimeAnchorProofMalformed),
                "{case:?}"
            );
        }
    }

    #[test]
    fn packet_split_and_version_list_bounds() {
        let packet = encode_roughtime_packet(&[0u8; 8]);
        let split = split_roughtime_packet(&packet).unwrap();
        assert_eq!(
            (split.packet.len(), split.message.len(), split.rest.len()),
            (20, 8, 0)
        );
        assert!(split_roughtime_packet(&packet[..15]).is_err());
        assert!(split_roughtime_packet(b"ROUGHTIX\0\0\0\0").is_err());
        assert!(version_list(&[]).is_err());
        assert!(version_list(&[1, 0, 0]).is_err());
        assert!(version_list(&[2, 0, 0, 0, 1, 0, 0, 0]).is_err());
        assert!(version_list(&[0u8; 33 * 4]).is_err());
        assert_eq!(version_list(&[1, 0, 0, 0, 2, 0, 0, 0]).unwrap(), vec![1, 2]);
        assert!(exact_u64(&[0; 4]).is_err());
        assert!(exact_u32(&[0; 8]).is_err());
    }

    #[test]
    fn vkeys_round_trip_and_reject_malformed_text() {
        let vkey = encode_vkey("example.com/log", NOTE_TYPE_ED25519, &[7u8; 32]);
        let parsed = parse_vkey(&vkey).unwrap();
        assert_eq!(parsed.name, "example.com/log");
        assert_eq!(parsed.signature_type, NOTE_TYPE_ED25519);
        // c2sp.org/signed-note example vkey.
        let example =
            parse_vkey("example.com/foo+530d903a+AekyeRrm56hApGFkyQR4ZCbV54Id2LKaANYcrnKv3U2k")
                .unwrap();
        assert_eq!(example.key_id, [0x53, 0x0d, 0x90, 0x3a]);
        for bad in [
            String::new(),
            "name+00000000".to_owned(),
            vkey.replace("example.com/log", "example.com/other"),
            format!("{vkey}+extra"),
            encode_vkey("example.com/log", 0x02, &[7u8; 32]),
            encode_vkey("example.com/log", NOTE_TYPE_ED25519, &[7u8; 31]),
            encode_vkey("bad name", NOTE_TYPE_ED25519, &[7u8; 32]),
            vkey.to_uppercase(),
            {
                let mut parts: Vec<&str> = vkey.split('+').collect();
                parts[1] = "zzzzzzzz";
                parts.join("+")
            },
        ] {
            assert_eq!(parse_vkey(&bad), Err(SealError::InvalidTrustRoot), "{bad}");
        }
    }

    #[test]
    fn signed_note_example_verifies() {
        // c2sp.org/signed-note Section "Example".
        let key =
            parse_vkey("example.com/foo+530d903a+AekyeRrm56hApGFkyQR4ZCbV54Id2LKaANYcrnKv3U2k")
                .unwrap();
        let signature = decode_base64_canonical(
            "Uw2QOkn8srV1yJGh2VYRlL1Tnagv1YEq6TfXppzi2ONncAlTgK7Ztg1ERYNZXsYjOBH3mFXmRKuwHjG1Yu72IneyaQM=",
        )
        .unwrap();
        assert_eq!(&signature[..4], &key.key_id);
        verify_ed25519(
            &key.public_key,
            b"This is an example message.\n",
            &signature[4..],
        )
        .unwrap();
    }

    #[test]
    fn hex_and_decimal_helpers_are_strict() {
        assert!(hex_to_32("zz").is_none());
        assert!(hex_to_32(&"g".repeat(64)).is_none());
        // The right length is not enough: a sign, upper case, or a character of several
        // bytes is not a lowercase hex digest.
        assert!(hex_to_32(&format!("+f{}", "0".repeat(62))).is_none());
        assert!(hex_to_32(&"+0".repeat(32)).is_none());
        assert!(hex_to_32(&"AB".repeat(32)).is_none());
        assert!(hex_to_32(&format!("{}\u{00e9}", "0".repeat(62))).is_none());
        assert!(hex_to_32(&"ab".repeat(31)).is_none());
        assert!(hex_to_32(&"ab".repeat(33)).is_none());
        assert_eq!(hex_to_32(&"ab".repeat(32)), Some([0xab; 32]));
        assert_eq!(
            hex_to_32(&format!("0123456789abcdef{}", "0".repeat(48)))
                .map(|digest| digest[..8].to_vec()),
            Some(vec![0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef])
        );
        assert_eq!(parse_decimal_u64("0"), Some(0));
        assert_eq!(parse_decimal_u64("01"), None);
        assert_eq!(parse_decimal_u64("1a"), None);
        assert_eq!(parse_decimal_u64(""), None);
        assert!(attestation_seconds(u64::MAX).is_err());
        assert!(ml_dsa_44_cosigned_subtree(&"a".repeat(256), 0, "o", 1, &[0; 32]).is_err());
        assert!(ml_dsa_44_cosigned_subtree("a", 0, &"o".repeat(256), 1, &[0; 32]).is_err());
    }
}
