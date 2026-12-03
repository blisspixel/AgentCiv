//! Startup known-answer self-tests for signed-request verification.
//!
//! Before a host advertises an algorithm in `authentication.signature`, it runs
//! the verifier it uses for requests, `verify_raw`, over known-answer cases
//! compiled into the binary: one valid signature that must verify and mutated
//! signatures that must not. An algorithm whose cases do not all give the
//! expected answer is withheld. This follows the spirit of FIPS 140-3
//! pre-operational and conditional self-tests; it is not a FIPS validation.
//!
//! The cases are RFC 8032 Section 7.1 TEST 1 for `ed25519`, the RFC 10073
//! Appendix E `id-ML-DSA-65` case for `ml-dsa-65`, and the RFC 10073 Appendix E
//! `id-MLDSA65-Ed25519-SHA512` case for `ed25519+ml-dsa-65`. Tests check that
//! these bytes equal the copies in
//! `conformance/vectors/archive-seal-crypto-vectors.json`.
//!
//! The RFC 8032 values are Copyright (c) 2017 IETF Trust and the persons
//! identified as the document authors. The RFC 10073 values are Copyright (c)
//! 2026 IETF Trust and the persons identified as the document authors. All
//! rights reserved. Both are used under this license, which is reproduced for
//! the release binary in `release/THIRD_PARTY_NOTICES.txt` (`non_crate_sources`
//! in `release/NOTICE_INVENTORY.json`):
//!
//! Redistribution and use in source and binary forms, with or without
//! modification, are permitted provided that the following conditions are met:
//! (1) Redistributions of source code must retain the above copyright notice,
//! this list of conditions and the following disclaimer. (2) Redistributions in
//! binary form must reproduce the above copyright notice, this list of
//! conditions and the following disclaimer in the documentation and/or other
//! materials provided with the distribution. (3) Neither the name of Internet
//! Society, IETF or IETF Trust, nor the names of specific contributors, may be
//! used to endorse or promote products derived from this software without
//! specific prior written permission. THIS SOFTWARE IS PROVIDED BY THE
//! COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR IMPLIED
//! WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF
//! MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO
//! EVENT SHALL THE COPYRIGHT OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT,
//! INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES
//! (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES;
//! LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND
//! ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
//! (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF
//! THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

use std::sync::OnceLock;

use super::{SignatureAlg, canonical_b64decode, public_key_is_valid, verify_raw};

/// A signature that must not verify: the valid one with bit 0 of one byte
/// flipped, or another signature over the same message.
#[derive(Clone, Copy, Debug)]
enum Rejected {
    FlipBit(usize),
    Other(&'static str),
}

/// One algorithm's known-answer cases. Keys and signatures are canonical base64.
#[derive(Clone, Copy, Debug)]
struct KnownAnswer {
    alg: SignatureAlg,
    public_key: &'static str,
    message: &'static [u8],
    valid: &'static str,
    rejected: &'static [Rejected],
}

/// RFC 10073 Appendix E message `m`; both Appendix E cases sign it.
const APPENDIX_E_MESSAGE: &[u8] = b"The quick brown fox jumps over the lazy dog.";

/// One entry per algorithm, in the order of `SignatureAlg::ALL`.
const KNOWN_ANSWERS: [KnownAnswer; 3] = [
    // RFC 8032 TEST 1 signs the empty message. A flipped bit in `R` must fail.
    KnownAnswer {
        alg: SignatureAlg::Ed25519,
        public_key: ED25519_PUBLIC_KEY,
        message: b"",
        valid: ED25519_SIGNATURE,
        rejected: &[Rejected::FlipBit(0)],
    },
    // Pure ML-DSA-65 with an empty context. A flipped bit must fail, and so
    // must the Appendix E signature made with a non-empty context, which a
    // backend that ignored the FIPS 204 context would accept.
    KnownAnswer {
        alg: SignatureAlg::MlDsa65,
        public_key: ML_DSA_65_PUBLIC_KEY,
        message: APPENDIX_E_MESSAGE,
        valid: ML_DSA_65_SIGNATURE,
        rejected: &[
            Rejected::FlipBit(100),
            Rejected::Other(ML_DSA_65_SIGNATURE_WITH_CONTEXT),
        ],
    },
    // The composite with an empty application context. A flipped bit in
    // either component must fail while the other component is intact.
    KnownAnswer {
        alg: SignatureAlg::Ed25519MlDsa65,
        public_key: COMPOSITE_PUBLIC_KEY,
        message: APPENDIX_E_MESSAGE,
        valid: COMPOSITE_SIGNATURE,
        rejected: &[Rejected::FlipBit(100), Rejected::FlipBit(3309)],
    },
];

type Verify = fn(SignatureAlg, &[u8], &[u8], &[u8]) -> bool;

/// Whether `verify` gives every expected answer for `answer`.
fn passes(answer: &KnownAnswer, verify: Verify) -> bool {
    let (Some(public_key), Some(valid)) = (
        canonical_b64decode(answer.public_key),
        canonical_b64decode(answer.valid),
    ) else {
        return false;
    };
    if !public_key_is_valid(answer.alg, &public_key)
        || !verify(answer.alg, &public_key, &valid, answer.message)
    {
        return false;
    }
    answer.rejected.iter().all(|rejected| {
        let signature = match *rejected {
            Rejected::FlipBit(offset) => {
                let mut signature = valid.clone();
                let Some(byte) = signature.get_mut(offset) else {
                    return false;
                };
                *byte ^= 1;
                Some(signature)
            }
            Rejected::Other(text) => canonical_b64decode(text),
        };
        signature
            .is_some_and(|signature| !verify(answer.alg, &public_key, &signature, answer.message))
    })
}

fn position(alg: SignatureAlg) -> usize {
    SignatureAlg::ALL
        .iter()
        .position(|candidate| *candidate == alg)
        .unwrap_or_default()
}

/// Whether `alg` passes its known-answer cases with the request verifier. The
/// cases run once per process, on first use.
pub fn passes_self_test(alg: SignatureAlg) -> bool {
    static RESULTS: OnceLock<[bool; 3]> = OnceLock::new();
    RESULTS.get_or_init(|| KNOWN_ANSWERS.map(|answer| passes(&answer, verify_raw)))[position(alg)]
}

/// The algorithms a host must neither advertise nor accept: those whose
/// self-test failed, plus any a test forces to fail.
pub fn failed_algorithms(forced: &[SignatureAlg]) -> Vec<SignatureAlg> {
    SignatureAlg::ALL
        .into_iter()
        .filter(|alg| forced.contains(alg) || !passes_self_test(*alg))
        .collect()
}

#[cfg(test)]
mod tests;

const ED25519_PUBLIC_KEY: &str = "11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo=";
const ED25519_SIGNATURE: &str =
    "5VZDAMNgrHKQhuLMgG6CioSHfx645dl02HPgZSJJAVVfuIIVkKM7rMYeOXAc+bRr0lv18FlbviRlUUFDjnoQCw==";
const ML_DSA_65_PUBLIC_KEY: &str = concat!(
    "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",
);
const ML_DSA_65_SIGNATURE: &str = concat!(
    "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",
    "AAAADBAWHiIp",
);
const ML_DSA_65_SIGNATURE_WITH_CONTEXT: &str = concat!(
    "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",
    "AAAABQ0RFyMn",
);
const COMPOSITE_PUBLIC_KEY: &str = concat!(
    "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",
    "2FBP2g==",
);
const COMPOSITE_SIGNATURE: &str = concat!(
    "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",
    "m0bSGvlKBQ==",
);
