//! NIST ACVP SLH-DSA-SHA2-128s known-answer tests (FIPS 205, external interface, pure), from
//! the vendored subset in `conformance/vectors/slh-dsa-sha2-128s-acvp-subset.json`.
//!
//! The keyGen cases check key derivation through `SealKey`, the sigGen cases check signing
//! byte for byte (deterministic through `SealKey` when the context is empty, and through the
//! `fips205` crate with the recorded `opt_rand` for the hedged cases), and the sigVer cases
//! check `verify_slh_dsa_sha2_128s`, so the repository, not only the crate, pins correctness.
#![cfg(feature = "pq-seal")]

use agentciv_archive::issue::{MlDsaRandomness, SealKey};
use agentciv_archive::seal_crypto::verify_slh_dsa_sha2_128s;
use agentciv_archive::{SealAlgorithm, SealError};
use fips205::slh_dsa_sha2_128s::PrivateKey;
use fips205::traits::{SerDes, Signer};
use fips205::{CryptoRng, RngCore, RngError};
use serde_json::Value;

const SUBSET: &str =
    include_str!("../../../conformance/vectors/slh-dsa-sha2-128s-acvp-subset.json");
const CREATED_AT: &str = "2026-12-01T00:00:00Z";
const SLH: SealAlgorithm = SealAlgorithm::SlhDsaSha2_128s;

fn subset() -> Value {
    serde_json::from_str(SUBSET).unwrap()
}

fn bytes(test: &Value, field: &str) -> Vec<u8> {
    let text = test[field].as_str().unwrap();
    assert!(text.len().is_multiple_of(2), "{field}: odd hex length");
    (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text[index..index + 2], 16).unwrap())
        .collect()
}

/// Supplies the recorded `additionalRandomness` as FIPS 205 `opt_rand`, once.
struct Recorded(Option<Vec<u8>>);

impl RngCore for Recorded {
    fn next_u32(&mut self) -> u32 {
        unreachable!("SLH-DSA draws opt_rand through try_fill_bytes")
    }
    fn next_u64(&mut self) -> u64 {
        unreachable!("SLH-DSA draws opt_rand through try_fill_bytes")
    }
    fn fill_bytes(&mut self, _dest: &mut [u8]) {
        unreachable!("SLH-DSA draws opt_rand through try_fill_bytes")
    }
    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), RngError> {
        let value = self.0.take().expect("opt_rand drawn once");
        dest.copy_from_slice(&value);
        Ok(())
    }
}

impl CryptoRng for Recorded {}

#[test]
fn source_and_notice_are_recorded() {
    let file = subset();
    assert_eq!(file["format"], "agentciv-slh-dsa-acvp-subset/0.1");
    let source = &file["source"];
    assert_eq!(
        source["repository"],
        "https://github.com/usnistgov/ACVP-Server"
    );
    assert_eq!(source["files"].as_array().unwrap().len(), 3);
    assert!(
        source["license"]
            .as_str()
            .unwrap()
            .starts_with("NIST-developed software is provided by NIST as a public service.")
    );
    for section in ["sigGen", "sigVer"] {
        assert_eq!(file[section]["parameterSet"], "SLH-DSA-SHA2-128s");
        assert_eq!(file[section]["signatureInterface"], "external");
        assert_eq!(file[section]["preHash"], "pure");
    }
}

#[test]
fn acvp_key_generation_matches_seal_key_derivation() {
    let file = subset();
    let tests = file["keyGen"]["tests"].as_array().unwrap();
    assert_eq!(tests.len(), 3);
    for test in tests {
        let private = bytes(test, "sk");
        let public = bytes(test, "pk");
        let seeds = [
            bytes(test, "skSeed"),
            bytes(test, "skPrf"),
            bytes(test, "pkSeed"),
        ]
        .concat();
        assert_eq!(&private[..48], seeds.as_slice(), "tcId {}", test["tcId"]);
        let key = SealKey::from_private_key(SLH, &private, CREATED_AT).unwrap();
        assert_eq!(key.pubkey(), public.as_slice(), "tcId {}", test["tcId"]);
        // Key generation from the three seeds computes the same PK.root.
        let generated = SealKey::generate_with(SLH, CREATED_AT, |buffer| {
            buffer.copy_from_slice(&seeds);
            Ok(())
        })
        .unwrap();
        assert_eq!(generated.pubkey(), public.as_slice());
        assert_eq!(generated.key_id(), key.key_id());
    }
}

#[test]
fn acvp_deterministic_signatures_match_byte_for_byte() {
    let file = subset();
    let tests = file["sigGen"]["deterministic"].as_array().unwrap();
    assert_eq!(tests.len(), 2);
    let mut through_seal_key = 0;
    for test in tests {
        let private = bytes(test, "sk");
        let message = bytes(test, "message");
        let ctx = bytes(test, "context");
        let expected = bytes(test, "signature");
        let key = PrivateKey::try_from_bytes(private.as_slice().try_into().unwrap()).unwrap();
        let signature = key
            .try_sign_with_rng(&mut Recorded(None), &message, &ctx, false)
            .unwrap();
        assert_eq!(
            signature.as_slice(),
            expected.as_slice(),
            "tcId {}",
            test["tcId"]
        );
        if ctx.is_empty() {
            // Seals sign with an empty context, so this case also runs through SealKey.
            let seal_key = SealKey::from_private_key(SLH, &private, CREATED_AT).unwrap();
            assert_eq!(
                seal_key
                    .sign(&message, MlDsaRandomness::ZeroForTestVectors)
                    .unwrap(),
                expected
            );
            through_seal_key += 1;
        }
        assert_eq!(
            verify_slh_dsa_sha2_128s(&bytes(test, "pk"), &message, &ctx, &expected),
            Ok(())
        );
    }
    assert_eq!(through_seal_key, 1);
}

#[test]
fn acvp_hedged_signatures_match_with_the_recorded_randomness() {
    let file = subset();
    let tests = file["sigGen"]["hedged"].as_array().unwrap();
    assert_eq!(tests.len(), 2);
    for test in tests {
        let private = bytes(test, "sk");
        let message = bytes(test, "message");
        let ctx = bytes(test, "context");
        let expected = bytes(test, "signature");
        let opt_rand = bytes(test, "additionalRandomness");
        assert_eq!(opt_rand.len(), 16);
        let key = PrivateKey::try_from_bytes(private.as_slice().try_into().unwrap()).unwrap();
        let signature = key
            .try_sign_with_rng(&mut Recorded(Some(opt_rand)), &message, &ctx, true)
            .unwrap();
        assert_eq!(
            signature.as_slice(),
            expected.as_slice(),
            "tcId {}",
            test["tcId"]
        );
        assert_eq!(
            verify_slh_dsa_sha2_128s(&bytes(test, "pk"), &message, &ctx, &expected),
            Ok(())
        );
        if ctx.is_empty() {
            // A hedged SealKey signature over the same message differs and still verifies.
            let seal_key = SealKey::from_private_key(SLH, &private, CREATED_AT).unwrap();
            let fresh = seal_key.sign(&message, MlDsaRandomness::Hedged).unwrap();
            assert_ne!(fresh, expected);
            assert_eq!(
                verify_slh_dsa_sha2_128s(&bytes(test, "pk"), &message, &ctx, &fresh),
                Ok(())
            );
        }
    }
}

#[test]
fn acvp_signature_verification_outcomes_match() {
    let file = subset();
    let tests = file["sigVer"]["tests"].as_array().unwrap();
    assert_eq!(tests.len(), 8);
    let (mut accepted, mut rejected) = (0, 0);
    for test in tests {
        let result = verify_slh_dsa_sha2_128s(
            &bytes(test, "pk"),
            &bytes(test, "message"),
            &bytes(test, "context"),
            &bytes(test, "signature"),
        );
        let reason = test["reason"].as_str().unwrap();
        if test["testPassed"].as_bool().unwrap() {
            assert_eq!(result, Ok(()), "tcId {}", test["tcId"]);
            accepted += 1;
        } else {
            let expected = if reason.starts_with("invalid signature - too") {
                SealError::InvalidSignatureLength
            } else {
                SealError::CryptographicVerificationFailed
            };
            assert_eq!(result, Err(expected), "tcId {} {reason}", test["tcId"]);
            rejected += 1;
        }
    }
    assert_eq!((accepted, rejected), (2, 6));
}
