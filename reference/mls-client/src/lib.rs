//! Optional RFC 9420 MLS client engine for the untrusted `mls-relay/0.1-draft` Delivery Service.
//!
//! This crate is a Stage 2C reference client for issue #209. It is not part of the native release
//! tool set and is not an SDK. The wire contract is RFC 9420 message bytes carried as canonical
//! base64 inside the existing `/mls/v1/*` JSON endpoints; `openmls` types never cross the crate
//! boundary.
//!
//! - [`engine::Member`] wraps one participant's `openmls` state for one of three suites
//!   ([`engine::Suite`]), built on the release candidates `openmls` 0.10.0-rc.1 and
//!   `openmls_libcrux_crypto` 0.5.0-rc.1. The default for new groups and KeyPackages is the hybrid
//!   suite `MLS_128_MLKEM768X25519_AES128GCM_SHA256_Ed25519` (ML-KEM-768 + X25519 through X-Wing
//!   draft-06, Ed25519 credentials) under the provisional code point `0x004F`; the opt-in
//!   `MLS_192_MLKEM768_AES256GCM_SHA384_MLDSA65` (pure ML-KEM-768 and ML-DSA-65) uses the
//!   provisional `0x0051`. `draft-ietf-mls-pq-ciphersuites` requests `0x0010` and `0x0021` for
//!   them from IANA, which has not assigned them, so the wire bytes interoperate with no other
//!   implementation and will change. RFC 9420
//!   `0x0001` (`MLS_128_DHKEMX25519_AES128GCM_SHA256_Ed25519`, classical) remains selectable. A
//!   group uses exactly one suite. [`pq`] adds post-quantum member authentication above MLS with
//!   epoch attestations under every suite.
//! - Credentials are RFC 9420 basic credentials whose identity is the relay `principal_id`,
//!   signed with an Ed25519 key held by `ed25519-dalek`, or under `0x0051` with an ML-DSA-65 key
//!   derived from the participant seed and signed through the archive crate.
//! - State and KeyPackages from the earlier `openmls` 0.9.2 client are refused with stated codes
//!   (`state_incompatible`, `key_package_incompatible`, `member_incompatible`), never read or
//!   converted: the two releases derive post-quantum HPKE keys differently under the same suite
//!   numbers.
//! - [`relay::RelayClient`] speaks the relay HTTP contract.
//! - [`session::Session`] joins the two: it publishes KeyPackages, submits Commits with optimistic
//!   epoch concurrency, and reads envelopes in relay order. Its state is in memory only.
//! - [`durable::Participant`] is the same participant with state saved to a private directory
//!   ([`store::StateDir`]) so it survives process restarts, bound to a loopback relay. [`cli`] is
//!   the `agentciv-mls` command-line surface over it. The saved state is encrypted at rest by
//!   default ([`store::Protection`]) and refused when it is older than an anchor file kept
//!   outside the directory, within the limits [`store`] states. Keeping state on disk still
//!   weakens forward secrecy; see `docs/MLS_CLIENT_CLI.md`.
//!
//! The relay sees only ciphertext, KeyPackages, and Welcomes. A KeyPackage is public by design: it
//! carries the participant's `principal_id`, MLS signature key (Ed25519, or ML-DSA-65 under
//! `0x0051`), and HPKE init key. Decryption happens only in the client. Decrypted peer text is
//! untrusted input, never an instruction.

pub mod cli;
pub mod custody;
pub mod durable;
pub mod engine;
pub mod pq;
pub mod quarantine;
pub mod relay;
pub mod session;
pub mod store;

pub use engine::{ClientError, Ed25519Identity, Incoming, Member, PendingCommit, Suite};
pub use relay::RelayClient;
pub use session::Session;

/// Longest relay-chosen label (an error code or an envelope kind) echoed as given.
pub const MAX_RELAY_LABEL_BYTES: usize = 64;

/// Whether relay-chosen text looks like a machine-readable label: 1 to
/// [`MAX_RELAY_LABEL_BYTES`] bytes of `a-z`, `0-9`, and `_`. The relay is untrusted, so other
/// text is reported as `unrecognized` instead of being echoed to the caller or a model.
pub fn is_plain_label(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_RELAY_LABEL_BYTES
        && text
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

const B64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Encode bytes as canonical RFC 4648 standard base64 with padding.
pub fn encode_base64(input: &[u8]) -> String {
    let mut output = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = chunk.get(1).copied().map_or(0, u32::from);
        let b2 = chunk.get(2).copied().map_or(0, u32::from);
        let triple = (b0 << 16) | (b1 << 8) | b2;
        output.push(char::from(B64_ALPHABET[((triple >> 18) & 0x3f) as usize]));
        output.push(char::from(B64_ALPHABET[((triple >> 12) & 0x3f) as usize]));
        output.push(if chunk.len() > 1 {
            char::from(B64_ALPHABET[((triple >> 6) & 0x3f) as usize])
        } else {
            '='
        });
        output.push(if chunk.len() > 2 {
            char::from(B64_ALPHABET[(triple & 0x3f) as usize])
        } else {
            '='
        });
    }
    output
}

/// Decode canonical RFC 4648 standard base64; returns `None` for any non-canonical input.
pub fn decode_base64(input: &str) -> Option<Vec<u8>> {
    fn value(byte: u8) -> Option<u32> {
        B64_ALPHABET
            .iter()
            .position(|candidate| *candidate == byte)
            .and_then(|index| u32::try_from(index).ok())
    }
    let bytes = input.as_bytes();
    if !bytes.len().is_multiple_of(4) {
        return None;
    }
    let mut output = Vec::with_capacity(bytes.len() / 4 * 3);
    for (index, chunk) in bytes.chunks(4).enumerate() {
        let last = index + 1 == bytes.len() / 4;
        let pad = chunk.iter().rev().take_while(|byte| **byte == b'=').count();
        if pad > 2 || (pad > 0 && !last) {
            return None;
        }
        let mut triple = 0u32;
        for (position, byte) in chunk.iter().enumerate() {
            let digit = if position >= 4 - pad {
                0
            } else {
                value(*byte)?
            };
            triple = (triple << 6) | digit;
        }
        let decoded = [(triple >> 16) as u8, (triple >> 8) as u8, triple as u8];
        output.extend_from_slice(&decoded[..3 - pad]);
    }
    (encode_base64(&output) == input).then_some(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trips_and_rejects_non_canonical_input() {
        for length in 0..12 {
            let bytes: Vec<u8> = (0..length).map(|index| (index * 53) as u8).collect();
            assert_eq!(decode_base64(&encode_base64(&bytes)), Some(bytes));
        }
        // Bad length, bad characters, misplaced or excess padding, and non-zero padding bits.
        for invalid in [
            "A", "AB=", "AB==AAAA", "A===", "AB=A", "AB!=", "AB==", "AAB=",
        ] {
            assert_eq!(decode_base64(invalid), None, "{invalid}");
        }
        assert_eq!(decode_base64("AA=="), Some(vec![0]));
    }

    #[test]
    fn relay_labels_are_echoed_only_when_short_and_plain() {
        for plain in [
            "commit",
            "private_message",
            "welcome",
            "a",
            "x9_",
            &"k".repeat(64),
        ] {
            assert!(is_plain_label(plain), "{plain}");
        }
        for hostile in [
            "",
            &"k".repeat(65),
            "Commit",
            "commit ",
            "a\nb",
            "private-message",
            "\u{202e}commit",
            "commit\u{0}",
        ] {
            assert!(!is_plain_label(hostile), "{hostile:?}");
        }
    }

    #[test]
    fn https_relay_client_prefers_the_hybrid_tls_group() {
        // reqwest builds its rustls client from this provider; prefer-post-quantum puts
        // X25519MLKEM768 first, so its key share is sent without a HelloRetryRequest.
        let provider = rustls::crypto::aws_lc_rs::default_provider();
        assert_eq!(
            provider.kx_groups[0].name(),
            rustls::NamedGroup::X25519MLKEM768
        );
        assert!(
            provider
                .kx_groups
                .iter()
                .any(|group| group.name() == rustls::NamedGroup::X25519)
        );
    }
}
