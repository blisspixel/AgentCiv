//! Post-quantum member authentication at the AgentCiv layer, above unchanged MLS.
//!
//! Under the default hybrid suite and the classical suite, MLS credentials and leaf signatures
//! are Ed25519; only the opt-in `mldsa65` suite signs inside MLS with ML-DSA-65, and it gives up
//! the classical hedge and most of the group size. Attestations run under every suite. Each
//! participant also holds a long-term post-quantum identity key from the archive
//! crate ([`agentciv_archive::SealKey`]): `ed25519+ml-dsa-65` (the RFC 10073 composite, the
//! default), `ml-dsa-65`, or `slh-dsa-sha2-128s`. Its `key_id` is the AgentCiv rule
//! `hex(SHA-256(alg ":" pubkey))`, so the same key file can anchor a seal, a signed request, or a
//! Town Square post and a group membership.
//!
//! An **epoch attestation** is an ordinary MLS application message whose bytes start with
//! [`ATTESTATION_MAGIC`]. It carries the sender's post-quantum public key and a signature over
//! [`attestation_preimage`]: the group id, suite, epoch, the sender's principal and MLS leaf
//! signature key, the post-quantum `key_id`, and a 32-byte value exported from the epoch's key
//! schedule (RFC 9420 section 8.5). The exported value differs in every group and epoch and,
//! under the hybrid KEM suite, stays secret from outsiders even against a quantum attacker. So a
//! valid attestation shows that the holder of the pinned post-quantum key is in this group, at
//! this epoch, behind this MLS leaf. A quantum attacker who recovers a member's Ed25519 key can
//! forge a KeyPackage or a whole Welcome under that key, but cannot produce the attestation for
//! the group it built.
//!
//! What the attestation does not cover is written in `docs/MLS_CLIENT_CLI.md`: without a pinned
//! `key_id` the first key seen is trusted (TOFU); a member inside the group who can forge
//! Ed25519 can still sign messages as another member; and the attestation is a transferable
//! proof of membership to anyone who also learns the exported value.

use std::fmt::Write as _;

use agentciv_archive::issue::MlDsaRandomness;
use agentciv_archive::{
    DefaultSealVerifier, IssueError, RECOMMENDED_ALGORITHM, SealAlgorithm, SealKey, SealVerifier,
    compute_key_id,
};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::{decode_base64, encode_base64};

/// First bytes of every attestation message. The leading NUL keeps it out of ordinary text;
/// `send` refuses application bytes that start with it.
pub const ATTESTATION_MAGIC: &[u8] = b"\0agentciv-mls-pq-attestation/1\n";
/// First line of the signed preimage.
pub const PREIMAGE_LABEL: &str = "agentciv-mls-pq-attestation/1";
/// RFC 9420 exporter label for the epoch binding.
pub const EXPORTER_LABEL: &str = "agentciv-mls pq attestation v1";
/// Bytes exported from the epoch's key schedule.
pub const EXPORTER_BYTES: usize = 32;
/// Largest attestation message accepted: the SLH-DSA signature (7,856 bytes) and a composite
/// public key, base64 encoded, with room for the JSON around them.
pub const MAX_ATTESTATION_BYTES: usize = 16 * 1024;

/// Whether a group requires post-quantum member authentication.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PqPolicy {
    /// Every other member must present a valid attestation under its pinned post-quantum key
    /// before this participant sends application messages to the group.
    Required,
    /// No sending gate. Attestations that arrive are still checked and recorded.
    Off,
}

impl PqPolicy {
    /// Stable name: `required` or `off`.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Required => "required",
            Self::Off => "off",
        }
    }

    /// Parse [`PqPolicy::name`].
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "required" => Some(Self::Required),
            "off" => Some(Self::Off),
            _ => None,
        }
    }
}

/// Why a post-quantum operation or attestation failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PqError {
    /// This participant has no post-quantum identity key.
    KeyMissing,
    /// The key is classical (`ed25519`): it gives no post-quantum authentication.
    KeyClassical,
    /// The key file could not be read or does not check.
    KeyInvalid,
    /// A `key_id` is not 64 lowercase hexadecimal characters.
    KeyIdInvalid,
    /// The attestation is malformed, for another epoch, or its signature does not verify.
    AttestationInvalid,
    /// The attestation verifies under a key other than the one pinned for its sender.
    KeyMismatch,
    /// Randomness for key generation or hedged signing was unavailable.
    RandomnessUnavailable,
}

impl PqError {
    /// Stable machine-readable code.
    pub const fn code(self) -> &'static str {
        match self {
            Self::KeyMissing => "pq_key_missing",
            Self::KeyClassical => "pq_key_classical",
            Self::KeyInvalid => "pq_key_invalid",
            Self::KeyIdInvalid => "pq_key_id_invalid",
            Self::AttestationInvalid => "pq_attestation_invalid",
            Self::KeyMismatch => "pq_key_mismatch",
            Self::RandomnessUnavailable => "randomness_unavailable",
        }
    }
}

fn post_quantum(alg: SealAlgorithm) -> bool {
    !matches!(alg, SealAlgorithm::Ed25519)
}

/// Whether `text` is a `key_id`: 64 lowercase hexadecimal characters.
pub fn is_key_id(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// A participant's long-term post-quantum identity key.
pub struct PqKey {
    key: SealKey,
}

impl PqKey {
    /// Generate a key of the archive's recommended algorithm (`ed25519+ml-dsa-65`).
    pub fn generate(created_at: &str) -> Result<Self, PqError> {
        SealKey::generate(RECOMMENDED_ALGORITHM, created_at)
            .map(|key| Self { key })
            .map_err(|error| match error {
                IssueError::RandomnessUnavailable => PqError::RandomnessUnavailable,
                _ => PqError::KeyInvalid,
            })
    }

    /// Read an `agentciv-archive keygen` key file. Classical `ed25519` keys are refused.
    pub fn from_key_file(text: &str) -> Result<Self, PqError> {
        let key = SealKey::parse_key_file(text).map_err(|_| PqError::KeyInvalid)?;
        if !post_quantum(key.alg()) {
            return Err(PqError::KeyClassical);
        }
        Ok(Self { key })
    }

    /// The key file, private key included, for the encrypted state.
    pub fn to_key_file(&self) -> Zeroizing<String> {
        self.key.to_key_file()
    }

    /// Algorithm name, for example `ed25519+ml-dsa-65`.
    pub fn alg(&self) -> &'static str {
        self.key.alg().as_str()
    }

    /// `hex(SHA-256(alg ":" pubkey))`.
    pub fn key_id(&self) -> &str {
        self.key.key_id()
    }

    /// Underlying archive signing key for offline Tier 2 archive sealing.
    pub fn seal_key(&self) -> &SealKey {
        &self.key
    }
}

/// Everything an attestation signs, in the order [`attestation_preimage`] writes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding<'a> {
    pub group_id: &'a str,
    pub suite: u16,
    pub epoch: u64,
    pub principal: &'a str,
    /// The sender's MLS leaf signature key (Ed25519, or ML-DSA-65 under `0x0051`).
    pub mls_signature_key: &'a [u8],
    /// Exported from the epoch's key schedule with [`EXPORTER_LABEL`]; secret to members.
    pub exported: &'a [u8],
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// The exact bytes an attestation signs. Group ids and principals are restricted to
/// printable ASCII without newlines, so the line layout is unambiguous.
pub fn attestation_preimage(binding: &Binding<'_>, alg: &str, key_id: &str) -> Vec<u8> {
    format!(
        "{PREIMAGE_LABEL}\ngroup_id={}\nsuite=0x{:04x}\nepoch={}\nprincipal={}\n\
         mls_signature_key={}\nalg={alg}\nkey_id={key_id}\nepoch_binding={}\n",
        binding.group_id,
        binding.suite,
        binding.epoch,
        binding.principal,
        hex(binding.mls_signature_key),
        hex(binding.exported),
    )
    .into_bytes()
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AttestationBody {
    alg: SealAlgorithm,
    pubkey_b64: String,
    signature_b64: String,
}

fn binding_valid(binding: &Binding<'_>) -> bool {
    crate::engine::is_valid_group_id(binding.group_id)
        && crate::engine::validate_principal(binding.principal).is_ok()
}

/// Build the application bytes of this participant's attestation for `binding`.
pub fn attest(key: &PqKey, binding: &Binding<'_>) -> Result<Vec<u8>, PqError> {
    if !binding_valid(binding) {
        return Err(PqError::AttestationInvalid);
    }
    let preimage = attestation_preimage(binding, key.alg(), key.key_id());
    let signature =
        key.key
            .sign(&preimage, MlDsaRandomness::Hedged)
            .map_err(|error| match error {
                IssueError::RandomnessUnavailable => PqError::RandomnessUnavailable,
                _ => PqError::KeyInvalid,
            })?;
    let body = AttestationBody {
        alg: key.key.alg(),
        pubkey_b64: encode_base64(key.key.pubkey()),
        signature_b64: encode_base64(&signature),
    };
    let mut bytes = ATTESTATION_MAGIC.to_vec();
    bytes.extend_from_slice(
        serde_json::to_string(&body)
            .map_err(|_| PqError::KeyInvalid)?
            .as_bytes(),
    );
    Ok(bytes)
}

/// Whether application bytes claim to be an attestation.
pub fn is_attestation(plaintext: &[u8]) -> bool {
    plaintext.starts_with(ATTESTATION_MAGIC)
}

/// A checked attestation: who signed, with which post-quantum key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verified {
    pub alg: String,
    pub key_id: String,
}

/// Check an attestation received from the MLS sender named in `binding`. The binding comes
/// from this member's own view of the group, never from the message.
pub fn verify(plaintext: &[u8], binding: &Binding<'_>) -> Result<Verified, PqError> {
    if !binding_valid(binding) || plaintext.len() > MAX_ATTESTATION_BYTES {
        return Err(PqError::AttestationInvalid);
    }
    let body = plaintext
        .strip_prefix(ATTESTATION_MAGIC)
        .ok_or(PqError::AttestationInvalid)?;
    let body_text = std::str::from_utf8(body).map_err(|_| PqError::AttestationInvalid)?;
    let value =
        agentciv_archive::parse_unique(body_text).map_err(|_| PqError::AttestationInvalid)?;
    let body: AttestationBody =
        serde_json::from_value(value).map_err(|_| PqError::AttestationInvalid)?;
    if !post_quantum(body.alg) {
        return Err(PqError::KeyClassical);
    }
    let pubkey = decode_base64(&body.pubkey_b64).ok_or(PqError::AttestationInvalid)?;
    let signature = decode_base64(&body.signature_b64).ok_or(PqError::AttestationInvalid)?;
    if pubkey.len() != body.alg.pubkey_len() || signature.len() != body.alg.signature_len() {
        return Err(PqError::AttestationInvalid);
    }
    let key_id = compute_key_id(body.alg, &pubkey);
    let preimage = attestation_preimage(binding, body.alg.as_str(), &key_id);
    DefaultSealVerifier
        .verify(body.alg, &pubkey, &preimage, &signature)
        .map_err(|_| PqError::AttestationInvalid)?;
    Ok(Verified {
        alg: body.alg.as_str().to_owned(),
        key_id,
    })
}

/// The current UTC time as `YYYY-MM-DDTHH:MM:SSZ`, for a new key's `created_at`.
pub fn utc_now() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    utc_from_unix(seconds)
}

/// Format seconds since 1970 as `YYYY-MM-DDTHH:MM:SSZ` (proleptic Gregorian, H. Hinnant's
/// days-to-civil algorithm).
pub fn utc_from_unix(seconds: u64) -> String {
    let days = seconds / 86_400;
    let rest = seconds % 86_400;
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3_600,
        rest % 3_600 / 60,
        rest % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const CREATED: &str = "2026-12-05T00:00:00Z";

    fn key_of(alg: SealAlgorithm, fill: u8) -> PqKey {
        let key = SealKey::generate_with(alg, CREATED, |buffer| {
            buffer.fill(fill);
            Ok(())
        })
        .expect("key");
        PqKey { key }
    }

    fn binding<'a>(exported: &'a [u8], signature_key: &'a [u8]) -> Binding<'a> {
        Binding {
            group_id: "room-1",
            suite: 0x004f,
            epoch: 3,
            principal: "alice",
            mls_signature_key: signature_key,
            exported,
        }
    }

    #[test]
    fn every_post_quantum_algorithm_attests_and_verifies() {
        let exported = [7u8; EXPORTER_BYTES];
        let signature_key = [9u8; 32];
        for alg in [
            SealAlgorithm::Ed25519MlDsa65,
            SealAlgorithm::MlDsa65,
            SealAlgorithm::SlhDsaSha2_128s,
        ] {
            let key = key_of(alg, 5);
            let message = attest(&key, &binding(&exported, &signature_key)).expect("attest");
            assert!(is_attestation(&message));
            assert!(message.len() <= MAX_ATTESTATION_BYTES, "{}", message.len());
            let verified = verify(&message, &binding(&exported, &signature_key)).expect("verify");
            assert_eq!(verified.key_id, key.key_id());
            assert_eq!(verified.alg, alg.as_str());
        }
    }

    #[test]
    fn an_attestation_is_bound_to_every_field() {
        let exported = [7u8; EXPORTER_BYTES];
        let signature_key = [9u8; 32];
        let key = key_of(SealAlgorithm::MlDsa65, 1);
        let message = attest(&key, &binding(&exported, &signature_key)).expect("attest");
        let other_exported = [8u8; EXPORTER_BYTES];
        let other_key = [10u8; 32];
        let base = binding(&exported, &signature_key);
        for changed in [
            Binding {
                group_id: "room-2",
                ..base.clone()
            },
            Binding {
                suite: 0x0001,
                ..base.clone()
            },
            Binding {
                epoch: 4,
                ..base.clone()
            },
            Binding {
                principal: "mallory",
                ..base.clone()
            },
            Binding {
                mls_signature_key: &other_key,
                ..base.clone()
            },
            Binding {
                exported: &other_exported,
                ..base.clone()
            },
        ] {
            assert_eq!(
                verify(&message, &changed),
                Err(PqError::AttestationInvalid),
                "{changed:?}"
            );
        }
    }

    #[test]
    fn forged_malformed_and_classical_attestations_are_refused() {
        let exported = [7u8; EXPORTER_BYTES];
        let signature_key = [9u8; 32];
        let base = binding(&exported, &signature_key);
        let key = key_of(SealAlgorithm::MlDsa65, 2);
        let genuine = attest(&key, &base).expect("attest");
        let body: serde_json::Value =
            serde_json::from_slice(&genuine[ATTESTATION_MAGIC.len()..]).expect("json");

        // A signature from one key presented under another key's public key.
        let other = key_of(SealAlgorithm::MlDsa65, 3);
        let mut swapped = body.clone();
        swapped["pubkey_b64"] = encode_base64(other.key.pubkey()).into();
        // A flipped signature bit.
        let mut flipped = body.clone();
        let mut signature =
            decode_base64(body["signature_b64"].as_str().expect("sig")).expect("b64");
        signature[100] ^= 1;
        flipped["signature_b64"] = encode_base64(&signature).into();
        // A truncated signature, a non-canonical encoding, and an extra field.
        let mut short = body.clone();
        short["signature_b64"] = encode_base64(&signature[..3000]).into();
        let mut loose = body.clone();
        loose["pubkey_b64"] = "not base64".into();
        let mut extra = body.clone();
        extra["note"] = "trust me".into();
        for forged in [swapped, flipped, short, loose, extra] {
            let mut bytes = ATTESTATION_MAGIC.to_vec();
            bytes.extend_from_slice(forged.to_string().as_bytes());
            assert_eq!(verify(&bytes, &base), Err(PqError::AttestationInvalid));
        }
        for malformed in [
            b"hello".to_vec(),
            ATTESTATION_MAGIC.to_vec(),
            [ATTESTATION_MAGIC, b"{"].concat(),
            [ATTESTATION_MAGIC, &vec![b' '; MAX_ATTESTATION_BYTES]].concat(),
        ] {
            assert_eq!(verify(&malformed, &base), Err(PqError::AttestationInvalid));
        }

        // A classical Ed25519 attestation is a downgrade and is named as one.
        let classical = key_of(SealAlgorithm::Ed25519, 4);
        let downgrade = attest(&classical, &base).expect("an ed25519 key can still sign");
        assert_eq!(verify(&downgrade, &base), Err(PqError::KeyClassical));
    }

    #[test]
    fn key_files_round_trip_and_classical_or_broken_files_are_refused() {
        let key = key_of(SealAlgorithm::Ed25519MlDsa65, 6);
        let restored = PqKey::from_key_file(&key.to_key_file()).expect("restore");
        assert_eq!(restored.key_id(), key.key_id());
        assert_eq!(restored.alg(), "ed25519+ml-dsa-65");
        let classical = key_of(SealAlgorithm::Ed25519, 6);
        assert_eq!(
            PqKey::from_key_file(&classical.to_key_file()).err(),
            Some(PqError::KeyClassical)
        );
        assert_eq!(PqKey::from_key_file("{}").err(), Some(PqError::KeyInvalid));
        let generated = PqKey::generate(CREATED).expect("generate");
        assert_eq!(generated.alg(), RECOMMENDED_ALGORITHM.as_str());
        assert!(is_key_id(generated.key_id()));
        assert_eq!(
            PqKey::generate("yesterday").err(),
            Some(PqError::KeyInvalid)
        );
    }

    #[test]
    fn names_codes_and_times_are_fixed() {
        for policy in [PqPolicy::Required, PqPolicy::Off] {
            assert_eq!(PqPolicy::from_name(policy.name()), Some(policy));
        }
        assert_eq!(PqPolicy::from_name("maybe"), None);
        for (error, code) in [
            (PqError::KeyMissing, "pq_key_missing"),
            (PqError::KeyClassical, "pq_key_classical"),
            (PqError::KeyInvalid, "pq_key_invalid"),
            (PqError::KeyIdInvalid, "pq_key_id_invalid"),
            (PqError::AttestationInvalid, "pq_attestation_invalid"),
            (PqError::KeyMismatch, "pq_key_mismatch"),
            (PqError::RandomnessUnavailable, "randomness_unavailable"),
        ] {
            assert_eq!(error.code(), code);
        }
        assert!(is_key_id(&"a".repeat(64)));
        assert!(!is_key_id(&"A".repeat(64)));
        assert!(!is_key_id(&"a".repeat(63)));
        assert_eq!(utc_from_unix(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_from_unix(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(utc_from_unix(1_796_515_199), "2026-12-05T23:59:59Z");
        assert_eq!(utc_now().len(), 20);
    }
}
