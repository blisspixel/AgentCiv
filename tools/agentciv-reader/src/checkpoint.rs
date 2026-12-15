//! Reader-side `c2sp.org/tlog-checkpoint` parsing, RFC 9162 Merkle consistency and
//! inclusion proof verification, and host equivocation / rollback detection.
//!
//! Unsigned checkpoints prove append-only log growth relative to a reader's own cached
//! checkpoint. The second half of this module verifies an optional signed head against
//! caller-pinned host and witness keys, lets a witness cosign a head it checked, and refuses
//! two authenticated heads that are not shown to be one log. A signature does not make a
//! split view impossible: detecting one needs the two views to reach one verifier.

use agentciv_archive::DefaultSealVerifier;
use agentciv_archive::checkpoint_head::{
    HeadFields, HeadRole, HeadScope, HeadSignError, HeadSignature, head_algorithm_allowed,
    sign_scoped_head, valid_world_id, verify_scoped_head_signature,
};
use agentciv_archive::issue::{MlDsaRandomness, SealKey};
use agentciv_archive::seal::{SealError, SealVerifier, decode_base64_canonical};
use agentciv_archive::timestamp::parse_utc_seconds;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;

const LEAF_DOMAIN: &[u8] = b"agentciv-merkle-leaf/0.1\0";
const RFC9162_LEAF_PREFIX: u8 = 0x00;
const RFC9162_NODE_PREFIX: u8 = 0x01;
const B64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Parsed `c2sp.org/tlog-checkpoint` header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkpoint {
    pub origin: String,
    pub tree_size: u64,
    pub root_hash: [u8; 32],
}

/// Structured errors for checkpoint parsing, consistency proofs, and equivocation detection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckpointError {
    /// Note syntax, origin, decimal tree size, or base64 root hash is malformed.
    InvalidFormat,
    /// Cached and fresh checkpoints belong to different origins.
    OriginMismatch,
    /// Observed tree size is smaller than the cached tree size (`N < M`).
    Rollback {
        cached_size: u64,
        observed_size: u64,
    },
    /// Conflicting root hashes were observed for the same tree size (`N == M`, `root_N != root_M`).
    Equivocation { tree_size: u64 },
    /// RFC 9162 consistency or inclusion proof is malformed or fails verification.
    InvalidProof,
    /// Leaf index is out of bounds for the checkpoint tree size.
    InvalidIndex,
}

impl fmt::Display for CheckpointError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidFormat => write!(f, "malformed c2sp.org/tlog-checkpoint note"),
            Self::OriginMismatch => write!(f, "checkpoint origin does not match cached origin"),
            Self::Rollback {
                cached_size,
                observed_size,
            } => write!(
                f,
                "host rollback detected: observed tree size {observed_size} < cached {cached_size}"
            ),
            Self::Equivocation { tree_size } => write!(
                f,
                "host equivocation detected: conflicting root hash at tree size {tree_size}"
            ),
            Self::InvalidProof => write!(f, "invalid RFC 9162 Merkle proof"),
            Self::InvalidIndex => write!(f, "leaf index out of range for checkpoint tree size"),
        }
    }
}

impl std::error::Error for CheckpointError {}

/// Compute SHA-256 of raw bytes.
pub fn sha256_bytes(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher.finalize().into()
}

/// RFC 9162 empty tree root hash: `SHA-256("")`.
pub fn empty_root_hash() -> [u8; 32] {
    sha256_bytes(b"")
}

/// Compute tombstone-compatible RFC 9162 leaf hash:
/// `SHA-256(0x00 || LEAF_DOMAIN || len(event_id) || event_id || sequence || len(timestamp) || timestamp || original_record_sha256)`.
pub fn leaf_hash(
    event_id: &str,
    sequence: u64,
    timestamp: &str,
    original_record_sha256: &[u8; 32],
) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update([RFC9162_LEAF_PREFIX]);
    hasher.update(LEAF_DOMAIN);
    hasher.update((event_id.len() as u64).to_be_bytes());
    hasher.update(event_id.as_bytes());
    hasher.update(sequence.to_be_bytes());
    hasher.update((timestamp.len() as u64).to_be_bytes());
    hasher.update(timestamp.as_bytes());
    hasher.update(original_record_sha256);
    hasher.finalize().into()
}

/// Compute RFC 9162 interior node hash: `SHA-256(0x01 || left || right)`.
pub fn node_hash(left: &[u8; 32], right: &[u8; 32]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update([RFC9162_NODE_PREFIX]);
    hasher.update(left);
    hasher.update(right);
    hasher.finalize().into()
}

/// Compute the RFC 9162 Merkle Tree Hash `MTH(leaves)` over ordered leaf hashes, splitting at
/// the largest power of two below the leaf count, as the host's checkpoint code does.
pub fn root_hash(leaves: &[[u8; 32]]) -> [u8; 32] {
    match leaves.len() {
        0 => empty_root_hash(),
        1 => leaves[0],
        n => {
            let split = 1usize << (n - 1).ilog2();
            node_hash(&root_hash(&leaves[..split]), &root_hash(&leaves[split..]))
        }
    }
}

/// Encode 32-byte hash as 64-char lowercase hex.
pub fn encode_sha256_hex(hash: &[u8; 32]) -> String {
    let mut out = String::with_capacity(64);
    for byte in hash {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Parse 64-char hexadecimal SHA-256 hash.
pub fn parse_sha256_hex(hex: &str) -> Result<[u8; 32], CheckpointError> {
    if hex.len() != 64 {
        return Err(CheckpointError::InvalidProof);
    }
    let bytes = hex.as_bytes();
    let mut out = [0u8; 32];
    for (index, slot) in out.iter_mut().enumerate() {
        let hi = hex_nibble(bytes[index * 2]).ok_or(CheckpointError::InvalidProof)?;
        let lo = hex_nibble(bytes[index * 2 + 1]).ok_or(CheckpointError::InvalidProof)?;
        *slot = (hi << 4) | lo;
    }
    Ok(out)
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Format a 3-line `c2sp.org/tlog-checkpoint` note body.
pub fn format_checkpoint(
    origin: &str,
    tree_size: u64,
    root_hash: &[u8; 32],
) -> Result<String, CheckpointError> {
    if !valid_origin(origin) {
        return Err(CheckpointError::InvalidFormat);
    }
    let b64 = encode_base64(root_hash);
    Ok(format!("{origin}\n{tree_size}\n{b64}\n"))
}

/// Parse a `c2sp.org/tlog-checkpoint` note body (or signed note whose body precedes `\n\n`).
pub fn parse_checkpoint(note: &str) -> Result<Checkpoint, CheckpointError> {
    let body = match note.split_once("\n\n") {
        Some((head, _sigs)) => head,
        None => note
            .strip_suffix('\n')
            .ok_or(CheckpointError::InvalidFormat)?,
    };
    let mut lines = body.split('\n');
    let origin = lines.next().ok_or(CheckpointError::InvalidFormat)?;
    let size_line = lines.next().ok_or(CheckpointError::InvalidFormat)?;
    let hash_line = lines.next().ok_or(CheckpointError::InvalidFormat)?;

    if !valid_origin(origin) {
        return Err(CheckpointError::InvalidFormat);
    }
    let tree_size = parse_canonical_u64(size_line).ok_or(CheckpointError::InvalidFormat)?;
    let decoded = decode_base64_32(hash_line).ok_or(CheckpointError::InvalidFormat)?;

    // Any remaining lines in the note body must be non-empty extension lines.
    for ext in lines {
        if ext.is_empty() {
            return Err(CheckpointError::InvalidFormat);
        }
    }

    Ok(Checkpoint {
        origin: origin.to_owned(),
        tree_size,
        root_hash: decoded,
    })
}

fn valid_origin(origin: &str) -> bool {
    !origin.is_empty()
        && !origin.chars().any(|c| c.is_control() || c.is_whitespace())
        && origin.len() <= 1024
}

fn parse_canonical_u64(raw: &str) -> Option<u64> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if raw.len() > 1 && raw.starts_with('0') {
        return None;
    }
    raw.parse::<u64>().ok()
}

fn encode_base64(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64_TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(B64_TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(B64_TABLE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(B64_TABLE[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Strictly decode a 44-char standard RFC 4648 base64 string (with `=` padding) into 32 bytes.
fn decode_base64_32(input: &str) -> Option<[u8; 32]> {
    let bytes = input.as_bytes();
    if bytes.len() != 44 || bytes[43] != b'=' {
        return None;
    }
    let mut out = [0u8; 32];
    // First 10 full 4-char blocks -> 30 bytes.
    for block in 0..10 {
        let base = block * 4;
        let v0 = b64_val(bytes[base])?;
        let v1 = b64_val(bytes[base + 1])?;
        let v2 = b64_val(bytes[base + 2])?;
        let v3 = b64_val(bytes[base + 3])?;
        let triple = ((v0 as u32) << 18) | ((v1 as u32) << 12) | ((v2 as u32) << 6) | (v3 as u32);
        let dst = block * 3;
        out[dst] = ((triple >> 16) & 0xff) as u8;
        out[dst + 1] = ((triple >> 8) & 0xff) as u8;
        out[dst + 2] = (triple & 0xff) as u8;
    }
    // Final 4-char block with one `=` pad -> 2 bytes; trailing 2 bits of v2 must be zero.
    let v0 = b64_val(bytes[40])?;
    let v1 = b64_val(bytes[41])?;
    let v2 = b64_val(bytes[42])?;
    if (v2 & 0x03) != 0 {
        return None;
    }
    let triple = ((v0 as u32) << 18) | ((v1 as u32) << 12) | ((v2 as u32) << 6);
    out[30] = ((triple >> 16) & 0xff) as u8;
    out[31] = ((triple >> 8) & 0xff) as u8;
    Some(out)
}

fn b64_val(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Verify that `fresh` is an append-only extension of `cached` using an RFC 9162
/// consistency proof, detecting rollback (`N < M`), same-size split-view equivocation
/// (`N == M` with `root_N != root_M`), and tampered consistency proofs.
pub fn verify_consistency(
    cached: &Checkpoint,
    fresh: &Checkpoint,
    proof: &[[u8; 32]],
) -> Result<(), CheckpointError> {
    if cached.origin != fresh.origin {
        return Err(CheckpointError::OriginMismatch);
    }
    let first_size = cached.tree_size;
    let second_size = fresh.tree_size;
    if second_size < first_size {
        return Err(CheckpointError::Rollback {
            cached_size: first_size,
            observed_size: second_size,
        });
    }
    if first_size == 0 && cached.root_hash != empty_root_hash() {
        return Err(CheckpointError::Equivocation { tree_size: 0 });
    }
    if second_size == first_size {
        if cached.root_hash != fresh.root_hash {
            return Err(CheckpointError::Equivocation {
                tree_size: second_size,
            });
        }
        if !proof.is_empty() {
            return Err(CheckpointError::InvalidProof);
        }
        return Ok(());
    }
    if first_size == 0 {
        if !proof.is_empty() {
            return Err(CheckpointError::InvalidProof);
        }
        return Ok(());
    }
    if proof.is_empty() {
        return Err(CheckpointError::InvalidProof);
    }

    let mut fn_idx = first_size - 1;
    let mut sn = second_size - 1;
    while (fn_idx & 1) == 1 {
        fn_idx >>= 1;
        sn >>= 1;
    }
    let (mut fr, mut sr, rest) = if first_size.is_power_of_two() {
        (cached.root_hash, cached.root_hash, proof)
    } else {
        (proof[0], proof[0], &proof[1..])
    };
    for node in rest {
        if sn == 0 {
            return Err(CheckpointError::InvalidProof);
        }
        if (fn_idx & 1) == 1 || fn_idx == sn {
            fr = node_hash(node, &fr);
            sr = node_hash(node, &sr);
            while fn_idx != 0 && (fn_idx & 1) == 0 {
                fn_idx >>= 1;
                sn >>= 1;
            }
        } else {
            sr = node_hash(&sr, node);
        }
        fn_idx >>= 1;
        sn >>= 1;
    }
    if sn == 0 && fr == cached.root_hash && sr == fresh.root_hash {
        Ok(())
    } else {
        Err(CheckpointError::InvalidProof)
    }
}

/// Convenience wrapper for `verify_consistency` accepting hex-encoded proof nodes.
pub fn verify_consistency_hex(
    cached: &Checkpoint,
    fresh: &Checkpoint,
    proof_hex: &[String],
) -> Result<(), CheckpointError> {
    let mut proof = Vec::with_capacity(proof_hex.len());
    for item in proof_hex {
        proof.push(parse_sha256_hex(item)?);
    }
    verify_consistency(cached, fresh, &proof)
}

/// Verify an RFC 9162 inclusion proof for `leaf` at `leaf_index` against `checkpoint`.
pub fn verify_inclusion(
    checkpoint: &Checkpoint,
    leaf_index: u64,
    leaf: &[u8; 32],
    proof: &[[u8; 32]],
) -> Result<(), CheckpointError> {
    if leaf_index >= checkpoint.tree_size {
        return Err(CheckpointError::InvalidIndex);
    }
    let mut fn_idx = leaf_index;
    let mut sn = checkpoint.tree_size - 1;
    let mut current = *leaf;
    for sibling in proof {
        if sn == 0 {
            return Err(CheckpointError::InvalidProof);
        }
        if (fn_idx & 1) == 1 || fn_idx == sn {
            current = node_hash(sibling, &current);
            while fn_idx != 0 && (fn_idx & 1) == 0 {
                fn_idx >>= 1;
                sn >>= 1;
            }
        } else {
            current = node_hash(&current, sibling);
        }
        fn_idx >>= 1;
        sn >>= 1;
    }
    if sn == 0 && current == checkpoint.root_hash {
        Ok(())
    } else {
        Err(CheckpointError::InvalidProof)
    }
}

/// Convenience wrapper for `verify_inclusion` accepting hex-encoded proof nodes.
pub fn verify_inclusion_hex(
    checkpoint: &Checkpoint,
    leaf_index: u64,
    leaf: &[u8; 32],
    proof_hex: &[String],
) -> Result<(), CheckpointError> {
    let mut proof = Vec::with_capacity(proof_hex.len());
    for item in proof_hex {
        proof.push(parse_sha256_hex(item)?);
    }
    verify_inclusion(checkpoint, leaf_index, leaf, &proof)
}

/// Largest accepted signed head document, in bytes.
pub const MAX_SIGNED_HEAD_BYTES: usize = 128 * 1024;
/// Most signatures one signed head may carry: one host signature and eight cosignatures.
pub const MAX_HEAD_SIGNATURES: usize = 9;
/// Most pinned key ids a caller may supply for one role.
pub const MAX_PINNED_HEAD_KEYS: usize = 8;
/// How far a counted signature's `signed_at` may lie ahead of the verifier's clock.
pub const HEAD_FUTURE_SKEW_SECONDS: i64 = 300;

/// A checkpoint head with the signatures made over it (`agentciv-checkpoint-head/0.1-draft`).
///
/// It is the `signed_head` member of a `GET /checkpoint` response when the host signs, and it
/// stands alone as a file: a witness appends its cosignature to `signatures`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignedHead {
    pub head_version: String,
    pub world_id: String,
    pub tree_size: u64,
    pub root_hash_sha256: String,
    pub signatures: Vec<HeadSignature>,
}

impl SignedHead {
    /// Which protocol scope this signed head's `head_version` names.
    pub fn scope(&self) -> Result<HeadScope, SignedHeadError> {
        HeadScope::from_version(&self.head_version).ok_or(SignedHeadError::InvalidDocument)
    }

    /// The unsigned checkpoint this head names, for [`verify_consistency`]. Its origin matches
    /// the head's scope (`agentciv/<world_id>` for HTTP Commons or `agentciv-mls/<group_id>` for
    /// the MLS relay).
    pub fn checkpoint(&self) -> Result<Checkpoint, SignedHeadError> {
        let scope = self.scope()?;
        if !valid_world_id(&self.world_id) {
            return Err(SignedHeadError::InvalidDocument);
        }
        let root_hash = self.root_hash()?;
        if self.tree_size == 0 && root_hash != empty_root_hash() {
            return Err(SignedHeadError::InvalidDocument);
        }
        Ok(Checkpoint {
            origin: format!("{}/{}", scope.origin_prefix(), self.world_id),
            tree_size: self.tree_size,
            root_hash,
        })
    }

    fn root_hash(&self) -> Result<[u8; 32], SignedHeadError> {
        if self
            .root_hash_sha256
            .bytes()
            .any(|byte| byte.is_ascii_uppercase())
        {
            return Err(SignedHeadError::InvalidDocument);
        }
        parse_sha256_hex(&self.root_hash_sha256).map_err(|_| SignedHeadError::InvalidDocument)
    }
}

/// What the caller requires of a signed head. None of it is read from the head itself.
#[derive(Clone, Copy, Debug, Default)]
pub struct HeadPolicy<'a> {
    /// The world (or MLS group) the caller expects.
    pub world_id: &'a str,
    /// Protocol scope expected (`HttpCommons` by default, or `MlsRelay` for per-group relay heads).
    pub scope: HeadScope,
    /// Key ids the caller pins for the host. At least one is required, and one must have
    /// signed. A key learned from the same host's discovery document is not a pin.
    pub host_key_ids: &'a [String],
    /// Key ids of the witnesses the caller pins (`n`).
    pub witness_key_ids: &'a [String],
    /// How many distinct pinned witnesses must have cosigned (`k`, at most `n`).
    pub witness_threshold: usize,
    /// Evaluation time in POSIX seconds. When set, a counted signature dated more than
    /// [`HEAD_FUTURE_SKEW_SECONDS`] ahead is refused.
    pub now: Option<i64>,
    /// Longest accepted age of pinned host signatures (non-negative). Needs `now`.
    pub max_age_seconds: Option<i64>,
}

/// A head that met a [`HeadPolicy`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedHead {
    pub checkpoint: Checkpoint,
    /// The pinned host key that signed.
    pub host_key_id: String,
    /// The host signature's own claimed time, in POSIX seconds.
    pub host_signed_at: i64,
    /// The pinned witnesses whose cosignatures verified, in document order.
    pub witness_key_ids: Vec<String>,
    /// Signatures by keys the caller does not pin. They were not checked and count for nothing.
    pub unpinned_signatures: usize,
}

/// Why two authenticated heads cannot both be accepted as one append-only log.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplitViewKind {
    /// Same tree size, different roots. The two signed heads prove this on their own.
    SameSizeDifferentRoots,
    /// Different tree sizes and no consistency proof that links them was supplied. The two
    /// heads alone do not prove a fork: a valid proof may exist that this verifier was not
    /// given, so the smaller head stays unconfirmed until the host supplies one.
    NoValidConsistencyProof,
}

/// Both heads of a refused comparison, signatures included, so a third party that pins the
/// same keys can repeat the check. It names a world, two sizes, and two roots, and nothing
/// about who wrote or read what.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SplitViewEvidence {
    pub kind: SplitViewKind,
    pub world_id: String,
    pub first: SignedHead,
    pub second: SignedHead,
}

impl SplitViewEvidence {
    /// Whether the two heads prove the inconsistency without any further input.
    pub fn self_proving(&self) -> bool {
        self.kind == SplitViewKind::SameSizeDifferentRoots
    }
}

/// How two authenticated heads that are consistent relate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadRelation {
    /// Same size and root.
    Same,
    /// The larger head extends the smaller one, shown by the supplied consistency proof.
    Extends,
}

/// A signed head failure. Codes are stable snake_case strings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignedHeadError {
    TooLarge,
    /// Not JSON, a duplicate member, an unknown member, a wrong version, or a malformed root.
    InvalidDocument,
    TooManySignatures,
    /// The same key id appears on more than one signature.
    DuplicateSigner,
    /// The policy pins no host key, too many keys, repeated keys, a key in both roles,
    /// asks for more witnesses than it pins, sets an invalid world id, or sets an invalid
    /// maximum age.
    InvalidPolicy,
    /// The head's protocol scope (`http_commons` vs `mls_relay`) does not match the policy.
    ScopeMismatch,
    WorldMismatch,
    /// No pinned host key signed. An unsigned head and a head signed by another key both end
    /// here.
    HostSignatureMissing,
    /// A signature by a pinned key did not verify.
    Signature(SealError),
    InsufficientWitnesses {
        required: usize,
        verified: usize,
    },
    SignedInFuture,
    Stale,
    /// The head is not an append-only extension of the head a witness last saw.
    Consistency(CheckpointError),
    /// A witness may not cosign with a key the host is pinned to.
    WitnessIsHost,
    Signing(HeadSignError),
    /// Two heads, each signed by a pinned host key, that are not shown to be one log.
    SplitView(Box<SplitViewEvidence>),
}

impl SignedHeadError {
    pub const fn code(&self) -> &'static str {
        match self {
            Self::TooLarge => "signed_head_too_large",
            Self::InvalidDocument => "invalid_signed_head",
            Self::TooManySignatures => "too_many_signatures",
            Self::DuplicateSigner => "duplicate_signer",
            Self::InvalidPolicy => "invalid_head_policy",
            Self::ScopeMismatch => "scope_mismatch",
            Self::WorldMismatch => "world_mismatch",
            Self::HostSignatureMissing => "host_signature_missing",
            Self::Signature(error) => error.code(),
            Self::InsufficientWitnesses { .. } => "insufficient_witnesses",
            Self::SignedInFuture => "signed_in_future",
            Self::Stale => "stale_head",
            Self::Consistency(_) => "inconsistent_with_last_seen_head",
            Self::WitnessIsHost => "witness_is_host",
            Self::Signing(error) => error.code(),
            Self::SplitView(_) => "split_view",
        }
    }
}

impl fmt::Display for SignedHeadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InsufficientWitnesses { required, verified } => write!(
                f,
                "insufficient_witnesses: {verified} of the required {required} pinned witnesses cosigned"
            ),
            Self::Consistency(error) => write!(f, "{}: {error}", self.code()),
            Self::SplitView(evidence) => write!(
                f,
                "split_view: world {} has authenticated heads (size {}, root {}) and (size {}, root {}) that are not shown to be one log",
                evidence.world_id,
                evidence.first.tree_size,
                evidence.first.root_hash_sha256,
                evidence.second.tree_size,
                evidence.second.root_hash_sha256
            ),
            other => f.write_str(other.code()),
        }
    }
}

impl std::error::Error for SignedHeadError {}

/// Parse a signed head document, refusing oversized input, duplicate or unknown members, a
/// wrong version, a malformed root, and repeated signers. No signature is checked here.
pub fn parse_signed_head(text: &str) -> Result<SignedHead, SignedHeadError> {
    if text.len() > MAX_SIGNED_HEAD_BYTES {
        return Err(SignedHeadError::TooLarge);
    }
    let value =
        agentciv_archive::parse_unique(text).map_err(|_| SignedHeadError::InvalidDocument)?;
    let head: SignedHead =
        serde_json::from_value(value).map_err(|_| SignedHeadError::InvalidDocument)?;
    check_structure(&head)?;
    Ok(head)
}

fn check_structure(head: &SignedHead) -> Result<(HeadScope, [u8; 32]), SignedHeadError> {
    let scope = head.scope()?;
    if !valid_world_id(&head.world_id) {
        return Err(SignedHeadError::InvalidDocument);
    }
    let root = head.root_hash()?;
    if head.tree_size == 0 && root != empty_root_hash() {
        return Err(SignedHeadError::InvalidDocument);
    }
    if head.signatures.len() > MAX_HEAD_SIGNATURES {
        return Err(SignedHeadError::TooManySignatures);
    }
    for (index, signature) in head.signatures.iter().enumerate() {
        if head.signatures[..index]
            .iter()
            .any(|earlier| earlier.key_id == signature.key_id)
        {
            return Err(SignedHeadError::DuplicateSigner);
        }
    }
    Ok((scope, root))
}

fn check_policy(policy: &HeadPolicy<'_>) -> Result<(), SignedHeadError> {
    let host = policy.host_key_ids;
    let witnesses = policy.witness_key_ids;
    let repeated_host = host
        .iter()
        .enumerate()
        .any(|(index, id)| host[..index].contains(id));
    let repeated_witness = witnesses
        .iter()
        .enumerate()
        .any(|(index, id)| witnesses[..index].contains(id));
    if !valid_world_id(policy.world_id)
        || host.is_empty()
        || host.len() > MAX_PINNED_HEAD_KEYS
        || repeated_host
        || witnesses.len() > MAX_PINNED_HEAD_KEYS
        || policy.witness_threshold > witnesses.len()
        || repeated_witness
        || witnesses.iter().any(|id| host.contains(id))
        || (policy.max_age_seconds.is_some() && policy.now.is_none())
        || policy.max_age_seconds.is_some_and(|age| age < 0)
    {
        return Err(SignedHeadError::InvalidPolicy);
    }
    Ok(())
}

/// Verify a signed head against caller-pinned keys.
///
/// The order is fixed: structure, policy, scope, world, every signature by a pinned key, the host
/// signature, the witness threshold, then time. A signature by a pinned key that fails to
/// verify refuses the whole head. Signatures by keys the caller does not pin are not checked
/// and count for nothing.
///
/// A head that passes was signed by a pinned host key and by at least `witness_threshold`
/// distinct pinned witnesses. That does not show that it is the only head the host signed for
/// this size: detecting a split view needs two views to reach one verifier
/// ([`compare_signed_heads`]).
pub fn verify_signed_head<V: SealVerifier + ?Sized>(
    head: &SignedHead,
    policy: &HeadPolicy<'_>,
    verifier: &V,
) -> Result<VerifiedHead, SignedHeadError> {
    let (scope, root_hash) = check_structure(head)?;
    check_policy(policy)?;
    if scope != policy.scope {
        return Err(SignedHeadError::ScopeMismatch);
    }
    if head.world_id != policy.world_id {
        return Err(SignedHeadError::WorldMismatch);
    }
    let fields = HeadFields {
        world_id: &head.world_id,
        tree_size: head.tree_size,
        root_hash: &root_hash,
    };
    let mut host: Option<(String, i64)> = None;
    let mut oldest_host_signed_at = i64::MAX;
    let mut witness_key_ids = Vec::new();
    let mut unpinned_signatures = 0;
    let mut latest = i64::MIN;
    for signature in &head.signatures {
        let pins = match signature.role {
            HeadRole::Host => policy.host_key_ids,
            HeadRole::Witness => policy.witness_key_ids,
        };
        if !pins.contains(&signature.key_id) {
            // Even unpinned signatures must be structurally well-formed so untrusted
            // text, control characters, or reflected credentials cannot be smuggled
            // inside an accepted SignedHead.
            if !head_algorithm_allowed(signature.alg)
                || signature.key_id.len() != 64
                || !signature
                    .key_id
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                || parse_utc_seconds(&signature.signed_at).is_none()
                || decode_base64_canonical(&signature.pubkey_b64)
                    .map_or(true, |raw| raw.len() != signature.alg.pubkey_len())
                || decode_base64_canonical(&signature.signature_b64)
                    .map_or(true, |raw| raw.len() != signature.alg.signature_len())
            {
                return Err(SignedHeadError::InvalidDocument);
            }
            unpinned_signatures += 1;
            continue;
        }
        let signed_at = verify_scoped_head_signature(scope, &fields, signature, verifier)
            .map_err(SignedHeadError::Signature)?;
        latest = latest.max(signed_at);
        match signature.role {
            HeadRole::Host => {
                oldest_host_signed_at = oldest_host_signed_at.min(signed_at);
                host.get_or_insert((signature.key_id.clone(), signed_at));
            }
            HeadRole::Witness => witness_key_ids.push(signature.key_id.clone()),
        }
    }
    let (host_key_id, host_signed_at) = host.ok_or(SignedHeadError::HostSignatureMissing)?;
    if witness_key_ids.len() < policy.witness_threshold {
        return Err(SignedHeadError::InsufficientWitnesses {
            required: policy.witness_threshold,
            verified: witness_key_ids.len(),
        });
    }
    if let Some(now) = policy.now {
        if latest > now.saturating_add(HEAD_FUTURE_SKEW_SECONDS) {
            return Err(SignedHeadError::SignedInFuture);
        }
        if let Some(max_age) = policy.max_age_seconds
            && now.saturating_sub(oldest_host_signed_at) > max_age
        {
            return Err(SignedHeadError::Stale);
        }
    }
    Ok(VerifiedHead {
        checkpoint: Checkpoint {
            origin: format!("{}/{}", scope.origin_prefix(), head.world_id),
            tree_size: head.tree_size,
            root_hash,
        },
        host_key_id,
        host_signed_at,
        witness_key_ids,
        unpinned_signatures,
    })
}

/// [`verify_signed_head`] with the archive library's own signature verifiers. Ed25519 always;
/// ML-DSA-65 and the RFC 10073 composite when this crate is built with `pq-seal`, and
/// `unsupported_algorithm` otherwise.
pub fn verify_signed_head_with_default_verifier(
    head: &SignedHead,
    policy: &HeadPolicy<'_>,
) -> Result<VerifiedHead, SignedHeadError> {
    verify_signed_head(head, policy, &DefaultSealVerifier)
}

/// Cosign `head` as a witness, after checking what a witness must check.
///
/// The witness verifies the host signature against the host keys it pins, then verifies with
/// `proof` that `head` is an append-only extension of `last_seen`, the head it accepted
/// before. A witness with no earlier head passes the empty tree (size 0, [`empty_root_hash`])
/// and an empty proof. Only then does it sign the same world id, tree size, and root under the
/// witness role with its own time. The returned head carries the earlier signatures and the
/// new one; the witness then keeps `head` as its next `last_seen`.
///
/// A cosignature says the witness saw this head follow its own earlier head. It says nothing
/// about the events in the tree, and a witness that never sees the other view cannot notice a
/// split.
pub fn witness_cosign<V: SealVerifier + ?Sized>(
    key: &SealKey,
    last_seen: &Checkpoint,
    proof: &[[u8; 32]],
    head: &SignedHead,
    policy: &HeadPolicy<'_>,
    signed_at: i64,
    verifier: &V,
) -> Result<SignedHead, SignedHeadError> {
    if policy.host_key_ids.iter().any(|id| id == key.key_id()) {
        return Err(SignedHeadError::WitnessIsHost);
    }
    if head.signatures.len() >= MAX_HEAD_SIGNATURES {
        return Err(SignedHeadError::TooManySignatures);
    }
    if head
        .signatures
        .iter()
        .any(|signature| signature.key_id == key.key_id())
    {
        return Err(SignedHeadError::DuplicateSigner);
    }
    let host_only = HeadPolicy {
        witness_key_ids: &[],
        witness_threshold: 0,
        ..*policy
    };
    let verified = verify_signed_head(head, &host_only, verifier)?;
    verify_consistency(last_seen, &verified.checkpoint, proof)
        .map_err(SignedHeadError::Consistency)?;
    let fields = HeadFields {
        world_id: &head.world_id,
        tree_size: head.tree_size,
        root_hash: &verified.checkpoint.root_hash,
    };
    let cosignature = sign_scoped_head(
        policy.scope,
        key,
        &fields,
        HeadRole::Witness,
        signed_at,
        MlDsaRandomness::Hedged,
    )
    .map_err(SignedHeadError::Signing)?;
    let mut cosigned = head.clone();
    cosigned.signatures.push(cosignature);
    Ok(cosigned)
}

/// Compare two signed heads that reached this verifier, each checked against `policy` first.
///
/// - Same size and root: [`HeadRelation::Same`].
/// - Same size, different roots: refused with [`SignedHeadError::SplitView`]. The evidence is
///   self-proving, because a pinned host key signed both.
/// - Different sizes with a `proof` from the smaller to the larger that verifies:
///   [`HeadRelation::Extends`].
/// - Different sizes with no proof, or one that does not verify: refused with
///   [`SignedHeadError::SplitView`] of kind `no_valid_consistency_proof`. That evidence is not
///   self-proving; it records that these two heads were not shown to be one log.
///
/// A head that does not meet the policy is refused with its own error and is not evidence of
/// anything. The result reports an inconsistency between two signed statements. It does not
/// say why they differ, and it cannot see a view that never reached this verifier.
pub fn compare_signed_heads<V: SealVerifier + ?Sized>(
    first: &SignedHead,
    second: &SignedHead,
    proof: Option<&[[u8; 32]]>,
    policy: &HeadPolicy<'_>,
    verifier: &V,
) -> Result<HeadRelation, SignedHeadError> {
    let one = verify_signed_head(first, policy, verifier)?.checkpoint;
    let two = verify_signed_head(second, policy, verifier)?.checkpoint;
    let split = |kind| {
        SignedHeadError::SplitView(Box::new(SplitViewEvidence {
            kind,
            world_id: first.world_id.clone(),
            first: first.clone(),
            second: second.clone(),
        }))
    };
    if one.tree_size == two.tree_size {
        return if one.root_hash == two.root_hash {
            Ok(HeadRelation::Same)
        } else {
            Err(split(SplitViewKind::SameSizeDifferentRoots))
        };
    }
    let (older, newer) = if one.tree_size < two.tree_size {
        (&one, &two)
    } else {
        (&two, &one)
    };
    match proof.map(|proof| verify_consistency(older, newer, proof)) {
        Some(Ok(())) => Ok(HeadRelation::Extends),
        _ => Err(split(SplitViewKind::NoValidConsistencyProof)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn largest_p2_lt(n: usize) -> usize {
        1usize << (n - 1).ilog2()
    }

    fn mth(leaves: &[[u8; 32]]) -> [u8; 32] {
        match leaves.len() {
            0 => empty_root_hash(),
            1 => leaves[0],
            n => {
                let k = largest_p2_lt(n);
                node_hash(&mth(&leaves[..k]), &mth(&leaves[k..]))
            }
        }
    }

    fn subproof(m: usize, leaves: &[[u8; 32]], complete: bool, out: &mut Vec<[u8; 32]>) {
        let n = leaves.len();
        if m == n {
            if !complete {
                out.push(mth(leaves));
            }
            return;
        }
        let k = largest_p2_lt(n);
        if m <= k {
            subproof(m, &leaves[..k], complete, out);
            out.push(mth(&leaves[k..]));
        } else {
            subproof(m - k, &leaves[k..], false, out);
            out.push(mth(&leaves[..k]));
        }
    }

    fn build_consistency(leaves: &[[u8; 32]], m: usize) -> Vec<[u8; 32]> {
        let mut out = Vec::new();
        subproof(m, leaves, true, &mut out);
        out
    }

    fn build_inclusion(leaves: &[[u8; 32]], index: usize, out: &mut Vec<[u8; 32]>) {
        let n = leaves.len();
        if n <= 1 {
            return;
        }
        let k = largest_p2_lt(n);
        if index < k {
            build_inclusion(&leaves[..k], index, out);
            out.push(mth(&leaves[k..]));
        } else {
            build_inclusion(&leaves[k..], index - k, out);
            out.push(mth(&leaves[..k]));
        }
    }

    fn make_leaves(count: usize) -> Vec<[u8; 32]> {
        (1..=count)
            .map(|seq| {
                let raw = format!(r#"{{"id":"m:{seq}"}}"#);
                leaf_hash(
                    &format!("event:{seq}"),
                    seq as u64,
                    "2026-11-26T00:00:00Z",
                    &sha256_bytes(raw.as_bytes()),
                )
            })
            .collect()
    }

    #[test]
    fn parse_and_format_c2sp_checkpoint_valid_and_malformed() {
        let root = empty_root_hash();
        let note = format_checkpoint("agentciv/civ:test", 0, &root).expect("format");
        let parsed = parse_checkpoint(&note).expect("parse");
        assert_eq!(parsed.origin, "agentciv/civ:test");
        assert_eq!(parsed.tree_size, 0);
        assert_eq!(parsed.root_hash, root);

        // Signed note with blank line + signature block parses header cleanly.
        let signed = format!("{note}\n-- witness AAAA\n");
        assert_eq!(parse_checkpoint(&signed).expect("signed"), parsed);

        // Reject malformed cases.
        assert_eq!(
            format_checkpoint("bad origin", 0, &root),
            Err(CheckpointError::InvalidFormat)
        );
        assert_eq!(
            parse_checkpoint(
                "agentciv/civ:test\n01\n47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=\n"
            ),
            Err(CheckpointError::InvalidFormat)
        );
        assert_eq!(
            parse_checkpoint("agentciv/civ:test\n1\nnot-base64\n"),
            Err(CheckpointError::InvalidFormat)
        );
        assert_eq!(
            parse_checkpoint(
                "agentciv/civ:test\n1\n47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFV=\n"
            ),
            Err(CheckpointError::InvalidFormat)
        );
        // Missing mandatory trailing newline.
        assert_eq!(
            parse_checkpoint("agentciv/civ:test\n0\n47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU="),
            Err(CheckpointError::InvalidFormat)
        );
        // Unicode whitespace and control characters in origin.
        for bad_origin in [
            "agentciv/civ:\u{00a0}test",
            "agentciv/civ:\u{2003}test",
            "agentciv/civ:\u{0085}test",
        ] {
            assert_eq!(
                format_checkpoint(bad_origin, 0, &root),
                Err(CheckpointError::InvalidFormat)
            );
            let raw = format!("{bad_origin}\n0\n47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=\n");
            assert_eq!(parse_checkpoint(&raw), Err(CheckpointError::InvalidFormat));
        }
    }

    #[test]
    fn zero_size_consistency_rejects_forged_empty_root() {
        let mut forged = empty_root_hash();
        forged[0] ^= 0xff;
        let forged_cp = Checkpoint {
            origin: "agentciv/civ:test".to_owned(),
            tree_size: 0,
            root_hash: forged,
        };
        let valid_cp = Checkpoint {
            origin: "agentciv/civ:test".to_owned(),
            tree_size: 0,
            root_hash: empty_root_hash(),
        };
        assert_eq!(verify_consistency(&valid_cp, &valid_cp, &[]), Ok(()));
        assert_eq!(
            verify_consistency(&forged_cp, &forged_cp, &[]),
            Err(CheckpointError::Equivocation { tree_size: 0 })
        );
        assert_eq!(
            verify_consistency(&valid_cp, &forged_cp, &[]),
            Err(CheckpointError::Equivocation { tree_size: 0 })
        );
    }

    #[test]
    fn detect_rollback_equivocation_and_tampered_proofs() {
        let leaves = make_leaves(10);
        let cp5 = Checkpoint {
            origin: "agentciv/civ:test".to_owned(),
            tree_size: 5,
            root_hash: mth(&leaves[..5]),
        };
        let cp10 = Checkpoint {
            origin: "agentciv/civ:test".to_owned(),
            tree_size: 10,
            root_hash: mth(&leaves[..10]),
        };
        let proof = build_consistency(&leaves[..10], 5);
        assert!(verify_consistency(&cp5, &cp10, &proof).is_ok());

        let hex_proof: Vec<String> = proof.iter().map(encode_sha256_hex).collect();
        assert!(verify_consistency_hex(&cp5, &cp10, &hex_proof).is_ok());

        // Rollback: N < M.
        assert_eq!(
            verify_consistency(&cp10, &cp5, &[]),
            Err(CheckpointError::Rollback {
                cached_size: 10,
                observed_size: 5
            })
        );

        // Split-view equivocation: N == M, different root.
        let mut forked = cp5.clone();
        forked.root_hash[0] ^= 0xff;
        assert_eq!(
            verify_consistency(&cp5, &forked, &[]),
            Err(CheckpointError::Equivocation { tree_size: 5 })
        );

        // Origin mismatch.
        let mut other_origin = cp10.clone();
        other_origin.origin = "agentciv/civ:other".to_owned();
        assert_eq!(
            verify_consistency(&cp5, &other_origin, &proof),
            Err(CheckpointError::OriginMismatch)
        );

        // Tampered proof.
        let mut bad_proof = proof.clone();
        bad_proof[0][0] ^= 0x01;
        assert_eq!(
            verify_consistency(&cp5, &cp10, &bad_proof),
            Err(CheckpointError::InvalidProof)
        );

        // Missing proof when N > M.
        assert_eq!(
            verify_consistency(&cp5, &cp10, &[]),
            Err(CheckpointError::InvalidProof)
        );

        // Inclusion verification and failure paths.
        let mut inc = Vec::new();
        build_inclusion(&leaves[..10], 3, &mut inc);
        let inc_hex: Vec<String> = inc.iter().map(encode_sha256_hex).collect();
        assert!(verify_inclusion_hex(&cp10, 3, &leaves[3], &inc_hex).is_ok());
        assert_eq!(
            verify_inclusion(&cp10, 10, &leaves[3], &inc),
            Err(CheckpointError::InvalidIndex)
        );
        assert_eq!(
            verify_inclusion(&cp10, 3, &leaves[4], &inc),
            Err(CheckpointError::InvalidProof)
        );
    }

    // Signed heads. Every key below is derived from a fixed label and exists only in this
    // test code; none is a real room or witness key.

    use agentciv_archive::PQ_SEAL_ENABLED;
    use agentciv_archive::checkpoint_head::{HEAD_VERSION, MLS_HEAD_VERSION, sign_head};
    use agentciv_archive::seal::SealAlgorithm;

    const HEAD_WORLD: &str = "civ:signed-head-test";
    const KEY_CREATED: &str = "2026-12-01T00:00:00Z";
    const SIGNED_AT: i64 = 1_796_083_200;

    fn test_key(alg: SealAlgorithm, label: &str) -> SealKey {
        let seed = sha256_bytes(label.as_bytes());
        let private = match alg {
            SealAlgorithm::Ed25519MlDsa65 => [seed, seed].concat(),
            _ => seed.to_vec(),
        };
        SealKey::from_private_key(alg, &private, KEY_CREATED).expect("test key")
    }

    fn ed_key(label: &str) -> SealKey {
        test_key(SealAlgorithm::Ed25519, label)
    }

    fn host_signed(key: &SealKey, tree_size: u64, root: &[u8; 32], signed_at: i64) -> SignedHead {
        let fields = HeadFields {
            world_id: HEAD_WORLD,
            tree_size,
            root_hash: root,
        };
        let signature = sign_head(
            key,
            &fields,
            HeadRole::Host,
            signed_at,
            MlDsaRandomness::Hedged,
        )
        .expect("host signature");
        SignedHead {
            head_version: HEAD_VERSION.to_owned(),
            world_id: HEAD_WORLD.to_owned(),
            tree_size,
            root_hash_sha256: encode_sha256_hex(root),
            signatures: vec![signature],
        }
    }

    fn pins(keys: &[&SealKey]) -> Vec<String> {
        keys.iter().map(|key| key.key_id().to_owned()).collect()
    }

    fn host_policy(host: &[String]) -> HeadPolicy<'_> {
        HeadPolicy {
            world_id: HEAD_WORLD,
            host_key_ids: host,
            ..HeadPolicy::default()
        }
    }

    fn empty_tree() -> Checkpoint {
        Checkpoint {
            origin: format!("agentciv/{HEAD_WORLD}"),
            tree_size: 0,
            root_hash: empty_root_hash(),
        }
    }

    #[test]
    fn signed_head_verifies_only_against_a_pinned_host_key() {
        let host = ed_key("host");
        let stranger = ed_key("stranger");
        let leaves = make_leaves(5);
        let root = mth(&leaves);
        let head = host_signed(&host, 5, &root, SIGNED_AT);
        let host_pins = pins(&[&host]);

        let verified = verify_signed_head_with_default_verifier(&head, &host_policy(&host_pins))
            .expect("pinned host key");
        assert_eq!(verified.checkpoint, head.checkpoint().expect("checkpoint"));
        assert_eq!(verified.checkpoint.origin, "agentciv/civ:signed-head-test");
        assert_eq!(verified.host_key_id, host.key_id());
        assert_eq!(verified.host_signed_at, SIGNED_AT);
        assert!(verified.witness_key_ids.is_empty());
        assert_eq!(verified.unpinned_signatures, 0);

        // The same valid signature means nothing to a caller that pins another key.
        let other_pins = pins(&[&stranger]);
        assert_eq!(
            verify_signed_head_with_default_verifier(&head, &host_policy(&other_pins)),
            Err(SignedHeadError::HostSignatureMissing)
        );

        // An unsigned head is refused the same way.
        let mut unsigned = head.clone();
        unsigned.signatures.clear();
        assert_eq!(
            verify_signed_head_with_default_verifier(&unsigned, &host_policy(&host_pins)),
            Err(SignedHeadError::HostSignatureMissing)
        );

        // A changed size, root, or world breaks the pinned signature.
        let mut grown = head.clone();
        grown.tree_size = 6;
        let mut rerooted = head.clone();
        rerooted.root_hash_sha256 = encode_sha256_hex(&[9u8; 32]);
        for tampered in [grown, rerooted] {
            assert_eq!(
                verify_signed_head_with_default_verifier(&tampered, &host_policy(&host_pins)),
                Err(SignedHeadError::Signature(
                    SealError::CryptographicVerificationFailed
                ))
            );
        }
        let mut moved = head.clone();
        moved.world_id = "civ:another-world".to_owned();
        assert_eq!(
            verify_signed_head_with_default_verifier(&moved, &host_policy(&host_pins)),
            Err(SignedHeadError::WorldMismatch)
        );
        let elsewhere = HeadPolicy {
            world_id: "civ:another-world",
            ..host_policy(&host_pins)
        };
        assert_eq!(
            verify_signed_head_with_default_verifier(&moved, &elsewhere),
            Err(SignedHeadError::Signature(
                SealError::CryptographicVerificationFailed
            ))
        );
    }

    #[test]
    fn signed_head_time_checks_use_the_callers_clock() {
        let host = ed_key("host");
        let root = mth(&make_leaves(2));
        let head = host_signed(&host, 2, &root, SIGNED_AT);
        let host_pins = pins(&[&host]);
        let at = |now, max_age_seconds| HeadPolicy {
            now: Some(now),
            max_age_seconds,
            ..host_policy(&host_pins)
        };
        assert!(
            verify_signed_head_with_default_verifier(
                &head,
                &at(SIGNED_AT - HEAD_FUTURE_SKEW_SECONDS, None)
            )
            .is_ok()
        );
        assert_eq!(
            verify_signed_head_with_default_verifier(
                &head,
                &at(SIGNED_AT - HEAD_FUTURE_SKEW_SECONDS - 1, None)
            ),
            Err(SignedHeadError::SignedInFuture)
        );
        assert!(
            verify_signed_head_with_default_verifier(&head, &at(SIGNED_AT + 60, Some(60))).is_ok()
        );
        assert_eq!(
            verify_signed_head_with_default_verifier(&head, &at(SIGNED_AT + 61, Some(60))),
            Err(SignedHeadError::Stale)
        );
    }

    #[test]
    fn head_policy_is_checked_before_any_signature() {
        let host = ed_key("host");
        let witness = ed_key("witness-a");
        let root = mth(&make_leaves(2));
        let head = host_signed(&host, 2, &root, SIGNED_AT);
        let host_pins = pins(&[&host]);
        let witness_pins = pins(&[&witness]);
        let repeated = pins(&[&witness, &witness]);
        let many: Vec<String> = (0..=MAX_PINNED_HEAD_KEYS)
            .map(|index| format!("{index:064x}"))
            .collect();
        let base = host_policy(&host_pins);
        for policy in [
            host_policy(&[]),
            host_policy(&many),
            HeadPolicy {
                witness_key_ids: &many,
                ..base
            },
            HeadPolicy {
                witness_key_ids: &witness_pins,
                witness_threshold: 2,
                ..base
            },
            HeadPolicy {
                witness_key_ids: &repeated,
                ..base
            },
            HeadPolicy {
                witness_key_ids: &host_pins,
                ..base
            },
            HeadPolicy {
                max_age_seconds: Some(60),
                ..base
            },
        ] {
            assert_eq!(
                verify_signed_head_with_default_verifier(&head, &policy),
                Err(SignedHeadError::InvalidPolicy)
            );
        }
    }

    #[test]
    fn signed_head_documents_parse_strictly() {
        let host = ed_key("host");
        let root = mth(&make_leaves(3));
        let head = host_signed(&host, 3, &root, SIGNED_AT);
        let text = serde_json::to_string(&head).expect("serialize");
        assert_eq!(parse_signed_head(&text), Ok(head.clone()));

        let padded = format!("{text}{}", " ".repeat(MAX_SIGNED_HEAD_BYTES));
        assert_eq!(parse_signed_head(&padded), Err(SignedHeadError::TooLarge));

        let mut wrong_version = head.clone();
        wrong_version.head_version = "agentciv-checkpoint-head/9".to_owned();
        let mut upper_root = head.clone();
        upper_root.root_hash_sha256 = head.root_hash_sha256.to_uppercase();
        let mut short_root = head.clone();
        short_root.root_hash_sha256 = "abc".to_owned();
        let with_extra = text.replacen('{', "{\"extra\":1,", 1);
        let with_duplicate = text.replacen('{', "{\"tree_size\":3,", 1);
        let fractional = text.replace("\"tree_size\":3", "\"tree_size\":3.5");
        assert!(fractional.contains("3.5"));
        for bad in [
            "not json".to_owned(),
            "[]".to_owned(),
            with_extra,
            with_duplicate,
            fractional,
            serde_json::to_string(&wrong_version).expect("serialize"),
            serde_json::to_string(&upper_root).expect("serialize"),
            serde_json::to_string(&short_root).expect("serialize"),
        ] {
            assert_eq!(
                parse_signed_head(&bad),
                Err(SignedHeadError::InvalidDocument),
                "{bad}"
            );
        }
        assert_eq!(
            upper_root.checkpoint(),
            Err(SignedHeadError::InvalidDocument)
        );

        let mut repeated = head.clone();
        repeated.signatures.push(head.signatures[0].clone());
        assert_eq!(
            parse_signed_head(&serde_json::to_string(&repeated).expect("serialize")),
            Err(SignedHeadError::DuplicateSigner)
        );

        let mut crowded = head.clone();
        for index in 0..MAX_HEAD_SIGNATURES {
            let mut extra = head.signatures[0].clone();
            extra.key_id = format!("{index:064x}");
            crowded.signatures.push(extra);
        }
        assert_eq!(
            parse_signed_head(&serde_json::to_string(&crowded).expect("serialize")),
            Err(SignedHeadError::TooManySignatures)
        );
    }

    #[test]
    fn witnesses_cosign_after_consistency_and_the_reader_requires_k_of_n() {
        let host = ed_key("host");
        let witnesses = [
            ed_key("witness-a"),
            ed_key("witness-b"),
            ed_key("witness-c"),
        ];
        let unpinned = ed_key("witness-unpinned");
        let leaves = make_leaves(7);
        let host_pins = pins(&[&host]);
        let policy = host_policy(&host_pins);

        // Each witness first accepts the head at size 3 from the empty tree, then checks the
        // consistency proof from 3 to 7 before cosigning the newer head.
        let early = host_signed(&host, 3, &mth(&leaves[..3]), SIGNED_AT);
        let late = host_signed(&host, 7, &mth(&leaves), SIGNED_AT + 10);
        let proof = build_consistency(&leaves, 3);
        let mut cosigned = late.clone();
        for witness in [&witnesses[0], &witnesses[1], &unpinned] {
            let first = witness_cosign(
                witness,
                &empty_tree(),
                &[],
                &early,
                &policy,
                SIGNED_AT + 1,
                &DefaultSealVerifier,
            )
            .expect("first sight");
            assert_eq!(first.signatures.len(), 2);
            let last_seen = early.checkpoint().expect("checkpoint");
            cosigned = witness_cosign(
                witness,
                &last_seen,
                &proof,
                &cosigned,
                &policy,
                SIGNED_AT + 11,
                &DefaultSealVerifier,
            )
            .expect("cosign");
        }
        assert_eq!(cosigned.signatures.len(), 4);
        assert_eq!(cosigned.signatures[1].role, HeadRole::Witness);
        assert_eq!(cosigned.tree_size, late.tree_size);
        assert_eq!(cosigned.root_hash_sha256, late.root_hash_sha256);

        let witness_pins = pins(&[&witnesses[0], &witnesses[1], &witnesses[2]]);
        let require = |witness_threshold| HeadPolicy {
            witness_key_ids: &witness_pins,
            witness_threshold,
            now: Some(SIGNED_AT + 20),
            ..policy
        };
        let verified = verify_signed_head_with_default_verifier(&cosigned, &require(2))
            .expect("two of three pinned witnesses");
        assert_eq!(
            verified.witness_key_ids,
            pins(&[&witnesses[0], &witnesses[1]])
        );
        assert_eq!(verified.unpinned_signatures, 1);
        let error =
            verify_signed_head_with_default_verifier(&cosigned, &require(3)).expect_err("3 of 3");
        assert_eq!(
            error,
            SignedHeadError::InsufficientWitnesses {
                required: 3,
                verified: 2
            }
        );
        assert_eq!(error.code(), "insufficient_witnesses");
        assert!(error.to_string().contains("2 of the required 3"));

        // The host signature alone meets no witness requirement, and a host signature
        // relabelled as a cosignature does not count as one.
        assert_eq!(
            verify_signed_head_with_default_verifier(&late, &require(1)),
            Err(SignedHeadError::InsufficientWitnesses {
                required: 1,
                verified: 0
            })
        );
        let mut relabelled = late.clone();
        let mut copy = late.signatures[0].clone();
        copy.role = HeadRole::Witness;
        relabelled.signatures = vec![copy];
        assert_eq!(
            verify_signed_head_with_default_verifier(&relabelled, &require(0)),
            Err(SignedHeadError::HostSignatureMissing)
        );

        // A cosignature by a pinned witness that does not verify refuses the whole head.
        let mut broken = cosigned.clone();
        broken.signatures[1].signed_at = "2026-12-01T00:00:12Z".to_owned();
        assert_eq!(
            verify_signed_head_with_default_verifier(&broken, &require(1)),
            Err(SignedHeadError::Signature(
                SealError::CryptographicVerificationFailed
            ))
        );
        // A cosignature dated ahead of the caller's clock is refused too.
        let early_clock = HeadPolicy {
            now: Some(SIGNED_AT - 1000),
            ..require(1)
        };
        assert_eq!(
            verify_signed_head_with_default_verifier(&cosigned, &early_clock),
            Err(SignedHeadError::SignedInFuture)
        );
    }

    #[test]
    fn a_witness_refuses_what_it_cannot_check() {
        let host = ed_key("host");
        let witness = ed_key("witness-a");
        let leaves = make_leaves(6);
        let forked = {
            let mut other = leaves.clone();
            other[1] = [0xee; 32];
            other
        };
        let host_pins = pins(&[&host]);
        let policy = host_policy(&host_pins);
        let last_seen = Checkpoint {
            origin: format!("agentciv/{HEAD_WORLD}"),
            tree_size: 4,
            root_hash: mth(&leaves[..4]),
        };
        let cosign = |key: &SealKey, proof: &[[u8; 32]], head: &SignedHead, at: i64| {
            witness_cosign(
                key,
                &last_seen,
                proof,
                head,
                &policy,
                at,
                &DefaultSealVerifier,
            )
        };
        let proof = build_consistency(&leaves, 4);
        let honest = host_signed(&host, 6, &mth(&leaves), SIGNED_AT);
        let cosigned = cosign(&witness, &proof, &honest, SIGNED_AT).expect("honest head");

        // Rollback, a different root at the size it already holds, and a fork that the proof
        // does not link are each refused, and nothing is signed.
        let rolled_back = host_signed(&host, 3, &mth(&leaves[..3]), SIGNED_AT);
        assert_eq!(
            cosign(&witness, &[], &rolled_back, SIGNED_AT),
            Err(SignedHeadError::Consistency(CheckpointError::Rollback {
                cached_size: 4,
                observed_size: 3
            }))
        );
        let same_size_fork = host_signed(&host, 4, &mth(&forked[..4]), SIGNED_AT);
        let refused = cosign(&witness, &[], &same_size_fork, SIGNED_AT).expect_err("equivocation");
        assert_eq!(
            refused,
            SignedHeadError::Consistency(CheckpointError::Equivocation { tree_size: 4 })
        );
        assert_eq!(refused.code(), "inconsistent_with_last_seen_head");
        assert!(refused.to_string().contains("conflicting root hash"));
        let larger_fork = host_signed(&host, 6, &mth(&forked), SIGNED_AT);
        assert_eq!(
            cosign(&witness, &proof, &larger_fork, SIGNED_AT),
            Err(SignedHeadError::Consistency(CheckpointError::InvalidProof))
        );

        // A head no pinned host key signed, a second cosignature by the same key, the host
        // key acting as witness, a full head, and an unrepresentable time are refused.
        let stranger_head = host_signed(&ed_key("stranger"), 6, &mth(&leaves), SIGNED_AT);
        assert_eq!(
            cosign(&witness, &proof, &stranger_head, SIGNED_AT),
            Err(SignedHeadError::HostSignatureMissing)
        );
        assert_eq!(
            cosign(&witness, &proof, &cosigned, SIGNED_AT),
            Err(SignedHeadError::DuplicateSigner)
        );
        let as_host = cosign(&host, &proof, &honest, SIGNED_AT).expect_err("host as witness");
        assert_eq!(as_host, SignedHeadError::WitnessIsHost);
        assert_eq!(as_host.to_string(), "witness_is_host");
        let mut full = honest.clone();
        for index in 1..MAX_HEAD_SIGNATURES {
            let mut extra = honest.signatures[0].clone();
            extra.key_id = format!("{index:064x}");
            full.signatures.push(extra);
        }
        assert_eq!(
            cosign(&witness, &proof, &full, SIGNED_AT),
            Err(SignedHeadError::TooManySignatures)
        );
        let bad_time = cosign(&witness, &proof, &honest, -1).expect_err("time");
        assert_eq!(
            bad_time,
            SignedHeadError::Signing(HeadSignError::InvalidTime)
        );
        assert_eq!(bad_time.code(), "invalid_timestamp");
    }

    #[test]
    fn split_view_two_authenticated_heads_are_refused_with_both_as_evidence() {
        // Test-only bytes: one host key signs two different histories of the same world.
        let host = ed_key("host");
        let leaves = make_leaves(8);
        let forked = {
            let mut other = leaves.clone();
            other[2] = [0xee; 32];
            other
        };
        let host_pins = pins(&[&host]);
        let policy = host_policy(&host_pins);
        let compare = |first: &SignedHead, second: &SignedHead, proof: Option<&[[u8; 32]]>| {
            compare_signed_heads(first, second, proof, &policy, &DefaultSealVerifier)
        };

        // Same size, different roots: refused, and the evidence proves itself.
        let view_a = host_signed(&host, 8, &mth(&leaves), SIGNED_AT);
        let view_b = host_signed(&host, 8, &mth(&forked), SIGNED_AT + 5);
        let error = compare(&view_a, &view_b, None).expect_err("split view");
        assert_eq!(error.code(), "split_view");
        let SignedHeadError::SplitView(evidence) = &error else {
            panic!("expected split view, got {error:?}");
        };
        assert_eq!(evidence.kind, SplitViewKind::SameSizeDifferentRoots);
        assert!(evidence.self_proving());
        assert_eq!(evidence.world_id, HEAD_WORLD);
        assert_eq!(evidence.first, view_a);
        assert_eq!(evidence.second, view_b);
        let message = error.to_string();
        assert!(message.contains(&view_a.root_hash_sha256));
        assert!(message.contains(&view_b.root_hash_sha256));
        // The evidence is a portable record: a third party that pins the same key verifies
        // both heads from it and reaches the same refusal.
        let exported = serde_json::to_string(&**evidence).expect("serialize evidence");
        assert!(exported.contains("\"kind\":\"same_size_different_roots\""));
        let reread: SplitViewEvidence = serde_json::from_str(&exported).expect("evidence");
        for head in [&reread.first, &reread.second] {
            verify_signed_head_with_default_verifier(head, &policy).expect("authenticated");
        }
        assert_eq!(
            compare(&reread.first, &reread.second, None),
            Err(error.clone())
        );

        // Different sizes: a valid proof shows one log, in either argument order.
        let early = host_signed(&host, 5, &mth(&leaves[..5]), SIGNED_AT - 5);
        let proof = build_consistency(&leaves, 5);
        assert_eq!(
            compare(&early, &view_a, Some(&proof)),
            Ok(HeadRelation::Extends)
        );
        assert_eq!(
            compare(&view_a, &early, Some(&proof)),
            Ok(HeadRelation::Extends)
        );
        assert_eq!(compare(&view_a, &view_a, None), Ok(HeadRelation::Same));

        // Different sizes with no valid proof: refused with both heads, but not self-proving.
        for (second, supplied) in [
            (&view_a, None),
            (&view_b, Some(proof.as_slice())),
            (&view_b, None),
        ] {
            let error = compare(&early, second, supplied).expect_err("unlinked heads");
            let SignedHeadError::SplitView(evidence) = error else {
                panic!("expected split view");
            };
            assert_eq!(evidence.kind, SplitViewKind::NoValidConsistencyProof);
            assert!(!evidence.self_proving());
            assert_eq!(evidence.first, early);
            assert_eq!(&evidence.second, second);
        }

        // A head that is not authenticated is not evidence: the comparison stops at it.
        let forged = host_signed(&ed_key("stranger"), 8, &mth(&forked), SIGNED_AT);
        for (first, second) in [(&view_a, &forged), (&forged, &view_a)] {
            assert_eq!(
                compare(first, second, None),
                Err(SignedHeadError::HostSignatureMissing)
            );
        }
    }

    #[test]
    fn signed_head_error_codes_are_stable() {
        let evidence = SplitViewEvidence {
            kind: SplitViewKind::NoValidConsistencyProof,
            world_id: HEAD_WORLD.to_owned(),
            first: host_signed(&ed_key("host"), 1, &[1u8; 32], SIGNED_AT),
            second: host_signed(&ed_key("host"), 2, &[2u8; 32], SIGNED_AT),
        };
        for (error, code) in [
            (SignedHeadError::TooLarge, "signed_head_too_large"),
            (SignedHeadError::InvalidDocument, "invalid_signed_head"),
            (SignedHeadError::TooManySignatures, "too_many_signatures"),
            (SignedHeadError::DuplicateSigner, "duplicate_signer"),
            (SignedHeadError::InvalidPolicy, "invalid_head_policy"),
            (SignedHeadError::ScopeMismatch, "scope_mismatch"),
            (SignedHeadError::WorldMismatch, "world_mismatch"),
            (
                SignedHeadError::HostSignatureMissing,
                "host_signature_missing",
            ),
            (
                SignedHeadError::Signature(SealError::KeyIdMismatch),
                SealError::KeyIdMismatch.code(),
            ),
            (SignedHeadError::SignedInFuture, "signed_in_future"),
            (SignedHeadError::Stale, "stale_head"),
            (SignedHeadError::WitnessIsHost, "witness_is_host"),
            (
                SignedHeadError::Signing(HeadSignError::InvalidWorld),
                "invalid_world",
            ),
            (SignedHeadError::SplitView(Box::new(evidence)), "split_view"),
        ] {
            assert_eq!(error.code(), code);
            assert!(error.to_string().starts_with(code));
        }
    }

    #[test]
    fn post_quantum_head_keys_verify_when_the_build_includes_them() {
        if !PQ_SEAL_ENABLED {
            assert!(
                SealKey::from_private_key(SealAlgorithm::MlDsa65, &[1u8; 32], KEY_CREATED).is_err()
            );
            return;
        }
        let root = mth(&make_leaves(4));
        let host = test_key(SealAlgorithm::Ed25519MlDsa65, "host-composite");
        let witness = test_key(SealAlgorithm::MlDsa65, "witness-ml-dsa");
        let head = host_signed(&host, 4, &root, SIGNED_AT);
        let host_pins = pins(&[&host]);
        let witness_pins = pins(&[&witness]);
        let cosigned = witness_cosign(
            &witness,
            &empty_tree(),
            &[],
            &head,
            &host_policy(&host_pins),
            SIGNED_AT,
            &DefaultSealVerifier,
        )
        .expect("ml-dsa cosignature");
        let policy = HeadPolicy {
            witness_key_ids: &witness_pins,
            witness_threshold: 1,
            ..host_policy(&host_pins)
        };
        let verified =
            verify_signed_head_with_default_verifier(&cosigned, &policy).expect("composite head");
        assert_eq!(verified.witness_key_ids, witness_pins);
        let mut tampered = cosigned.clone();
        tampered.tree_size = 5;
        assert_eq!(
            verify_signed_head_with_default_verifier(&tampered, &policy),
            Err(SignedHeadError::Signature(
                SealError::CryptographicVerificationFailed
            ))
        );
    }

    #[test]
    fn signed_head_hardening_rejects_empty_root_forgery_bad_policy_and_cross_scope_replay() {
        let host_a = ed_key("host-a");
        let host_b = ed_key("host-b");
        let witness = ed_key("witness-mls");
        let host_pins = pins(&[&host_a, &host_b]);
        let dup_host_pins = pins(&[&host_a, &host_a]);

        // Tree size 0 with non-empty root is refused as invalid_signed_head.
        let bad_empty = host_signed(&host_a, 0, &[9u8; 32], SIGNED_AT);
        assert_eq!(
            verify_signed_head_with_default_verifier(&bad_empty, &host_policy(&host_pins)),
            Err(SignedHeadError::InvalidDocument)
        );
        assert_eq!(
            bad_empty.checkpoint(),
            Err(SignedHeadError::InvalidDocument)
        );

        // Tree size 0 with the true empty root hash passes.
        let good_empty = host_signed(&host_a, 0, &empty_root_hash(), SIGNED_AT);
        let verified_empty =
            verify_signed_head_with_default_verifier(&good_empty, &host_policy(&host_pins))
                .expect("true empty tree");
        assert_eq!(verified_empty.checkpoint.tree_size, 0);
        assert_eq!(verified_empty.checkpoint.root_hash, empty_root_hash());

        // Whitespace / control characters in head world_id are refused.
        let mut bad_world_head = good_empty.clone();
        bad_world_head.world_id = "civ:bad world".to_owned();
        assert_eq!(
            verify_signed_head_with_default_verifier(&bad_world_head, &host_policy(&host_pins)),
            Err(SignedHeadError::InvalidDocument)
        );
        assert_eq!(
            bad_world_head.checkpoint(),
            Err(SignedHeadError::InvalidDocument)
        );

        // Policy rejects duplicate host keys, invalid world_id, and negative max_age_seconds.
        let base = host_policy(&host_pins);
        for bad_policy in [
            HeadPolicy {
                host_key_ids: &dup_host_pins,
                ..base
            },
            HeadPolicy {
                world_id: "",
                ..base
            },
            HeadPolicy {
                world_id: "civ:bad\nworld",
                ..base
            },
            HeadPolicy {
                now: Some(SIGNED_AT),
                max_age_seconds: Some(-1),
                ..base
            },
        ] {
            assert_eq!(
                verify_signed_head_with_default_verifier(&good_empty, &bad_policy),
                Err(SignedHeadError::InvalidPolicy)
            );
        }

        // Multi-host-key staleness: a stale second pinned host signature cannot hide behind a fresh one.
        let leaves = make_leaves(2);
        let root = mth(&leaves);
        let fields = HeadFields {
            world_id: HEAD_WORLD,
            tree_size: 2,
            root_hash: &root,
        };
        let fresh_sig = sign_head(
            &host_a,
            &fields,
            HeadRole::Host,
            SIGNED_AT,
            MlDsaRandomness::Hedged,
        )
        .expect("fresh");
        let stale_sig = sign_head(
            &host_b,
            &fields,
            HeadRole::Host,
            SIGNED_AT - 500,
            MlDsaRandomness::Hedged,
        )
        .expect("stale");
        let multi_head = SignedHead {
            head_version: HEAD_VERSION.to_owned(),
            world_id: HEAD_WORLD.to_owned(),
            tree_size: 2,
            root_hash_sha256: encode_sha256_hex(&root),
            signatures: vec![fresh_sig, stale_sig],
        };
        let freshness_policy = HeadPolicy {
            now: Some(SIGNED_AT),
            max_age_seconds: Some(60),
            ..base
        };
        assert_eq!(
            verify_signed_head_with_default_verifier(&multi_head, &freshness_policy),
            Err(SignedHeadError::Stale)
        );

        // MLS relay scope uses distinct domain and origin prefix `agentciv-mls/<group_id>`.
        let mls_fields = HeadFields {
            world_id: "grp:private-1",
            tree_size: 2,
            root_hash: &root,
        };
        let mls_sig = sign_scoped_head(
            HeadScope::MlsRelay,
            &host_a,
            &mls_fields,
            HeadRole::Host,
            SIGNED_AT,
            MlDsaRandomness::Hedged,
        )
        .expect("mls sign");
        let mls_head = SignedHead {
            head_version: MLS_HEAD_VERSION.to_owned(),
            world_id: "grp:private-1".to_owned(),
            tree_size: 2,
            root_hash_sha256: encode_sha256_hex(&root),
            signatures: vec![mls_sig.clone()],
        };
        let mls_policy = HeadPolicy {
            world_id: "grp:private-1",
            scope: HeadScope::MlsRelay,
            host_key_ids: &host_pins,
            ..HeadPolicy::default()
        };
        let verified_mls =
            verify_signed_head_with_default_verifier(&mls_head, &mls_policy).expect("mls head");
        assert_eq!(verified_mls.checkpoint.origin, "agentciv-mls/grp:private-1");

        // Witness cosigning on MLS scope succeeds and preserves scope.
        let mls_empty = Checkpoint {
            origin: "agentciv-mls/grp:private-1".to_owned(),
            tree_size: 0,
            root_hash: empty_root_hash(),
        };
        let cosigned_mls = witness_cosign(
            &witness,
            &mls_empty,
            &[],
            &mls_head,
            &mls_policy,
            SIGNED_AT,
            &DefaultSealVerifier,
        )
        .expect("mls cosign");
        let witness_pins = pins(&[&witness]);
        let mls_witness_policy = HeadPolicy {
            witness_key_ids: &witness_pins,
            witness_threshold: 1,
            ..mls_policy
        };
        assert!(
            verify_signed_head_with_default_verifier(&cosigned_mls, &mls_witness_policy).is_ok()
        );

        // Presenting an MLS head to an HTTP Commons policy is refused with ScopeMismatch.
        let http_same_id_policy = HeadPolicy {
            world_id: "grp:private-1",
            scope: HeadScope::HttpCommons,
            host_key_ids: &host_pins,
            ..HeadPolicy::default()
        };
        assert_eq!(
            verify_signed_head_with_default_verifier(&mls_head, &http_same_id_policy),
            Err(SignedHeadError::ScopeMismatch)
        );

        // Relabeling an MLS signature as an HTTP Commons head fails cryptographic verification.
        let mut relabeled = mls_head.clone();
        relabeled.head_version = HEAD_VERSION.to_owned();
        assert_eq!(
            verify_signed_head_with_default_verifier(&relabeled, &http_same_id_policy),
            Err(SignedHeadError::Signature(
                SealError::CryptographicVerificationFailed
            ))
        );
    }

    #[test]
    fn malformed_unpinned_signatures_are_rejected_as_invalid_document() {
        let host = ed_key("unpinned-host");
        let extra = ed_key("unpinned-extra");
        let root = mth(&make_leaves(1));
        let valid_head = host_signed(&host, 1, &root, SIGNED_AT);
        let host_pins = pins(&[&host]);
        let policy = HeadPolicy {
            world_id: HEAD_WORLD,
            host_key_ids: &host_pins,
            ..HeadPolicy::default()
        };

        let fields = HeadFields {
            world_id: HEAD_WORLD,
            tree_size: 1,
            root_hash: &root,
        };
        let extra_sig = sign_head(
            &extra,
            &fields,
            HeadRole::Witness,
            SIGNED_AT,
            MlDsaRandomness::Hedged,
        )
        .expect("extra sig");

        // Well-formed unpinned signature is accepted and counted as unpinned.
        let mut with_valid_unpinned = valid_head.clone();
        with_valid_unpinned.signatures.push(extra_sig.clone());
        let verified = verify_signed_head_with_default_verifier(&with_valid_unpinned, &policy)
            .expect("well-formed unpinned accepted");
        assert_eq!(verified.unpinned_signatures, 1);

        // Tampering any structural field of the unpinned signature is refused.
        let mut bad_key_id = extra_sig.clone();
        bad_key_id.key_id = "not-a-hex-key-id".to_owned();
        let mut bad_signed_at = extra_sig.clone();
        bad_signed_at.signed_at = "2026-99-99T00:00:00Z".to_owned();
        let mut bad_pubkey = extra_sig.clone();
        bad_pubkey.pubkey_b64 = "not-base64!!!".to_owned();
        let mut bad_sig_len = extra_sig.clone();
        bad_sig_len.signature_b64 = "AAAA".to_owned();

        for bad in [bad_key_id, bad_signed_at, bad_pubkey, bad_sig_len] {
            let mut tampered = valid_head.clone();
            tampered.signatures.push(bad);
            assert_eq!(
                verify_signed_head_with_default_verifier(&tampered, &policy),
                Err(SignedHeadError::InvalidDocument)
            );
        }
    }
}
