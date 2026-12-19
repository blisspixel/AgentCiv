//! Signed requests to HTTP Commons boards (`auth.signature`, `docs/SIGNED_REQUESTS.md`)
//! with a key file in place of a bearer token, never both.
//!
//! No cryptography lives here. The key file is the `agentciv-archive keygen` format, read
//! with the archive library's own permission check, and every request is signed by the
//! archive library's request signer, which checks each new signature before it is used.
//!
//! A key proves that whoever holds it signed a request. It does not prove who that is.
//! The fingerprint shown here is for comparing a key with someone over a channel that was
//! set up separately, never for trusting a name.

use crate::keys::short_fingerprint;
use crate::time::{parse_rfc3339, rfc3339};
use crate::{BoardError, Result, refuse};
use agentciv_archive::issue::files::{
    OWNER_ONLY_ENFORCED, ensure_absent, read_key_file, write_new,
};
use agentciv_archive::issue::{SealKey, parse_algorithm};
use agentciv_archive::request_signing::{
    RECOMMENDED_REQUEST_ALGORITHM, REQUEST_PREIMAGE_DOMAIN, UnsignedRequest, fresh_nonce,
    is_request_algorithm, sign_request, split_url,
};
use agentciv_archive::{PQ_SEAL_ENABLED, SealAlgorithm};
use serde_json::{Value, json};
use std::path::Path;

/// The capability a board lists when it accepts signed requests.
pub const SIGNATURE_CAPABILITY: &str = "auth.signature";
/// How long before a key's stated expiry this client starts to remind.
pub const EXPIRY_REMINDER_SECONDS: i64 = 7 * 86_400;

pub const KEY_NOTICE: &str = "A key proves that whoever holds its private half signed a \
     request. It does not prove who that is. Compare the comparison form with the other \
     side over a channel you set up separately (in person, a call, a message you already \
     trust), never over the board itself.";

pub const WINDOWS_KEY_NOTICE: &str = "This platform has no Unix permission bits, so this \
     client cannot check who may read the key file. It inherits the access control list of \
     its folder: keep it in a folder only you can read.";

/// What a board says about signed requests in its discovery document.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SignatureOffer {
    pub canonical_origin: String,
    pub algorithms: Vec<String>,
    pub clock_skew_seconds: Option<i64>,
}

/// The offer in a discovery document: `auth.signature` among the capabilities and an
/// `authentication.signature` object naming this preimage. Anything else is no offer.
pub fn offer(document: &Value) -> Option<SignatureOffer> {
    let listed = document["capabilities"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item == SIGNATURE_CAPABILITY));
    let signature = &document["authentication"]["signature"];
    if !listed || signature["preimage"] != REQUEST_PREIMAGE_DOMAIN {
        return None;
    }
    Some(SignatureOffer {
        canonical_origin: signature["canonical_origin"].as_str()?.to_owned(),
        algorithms: signature["algorithms"]
            .as_array()?
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        clock_skew_seconds: signature["clock_skew_seconds"].as_i64(),
    })
}

/// `fp:` and the 12 character short fingerprint, as Town Square posts show a key.
pub fn fingerprint(key_id: &str) -> String {
    format!("fp:{}", short_fingerprint(key_id).unwrap_or_default())
}

/// The full key id in groups of four, to read aloud or compare by eye.
pub fn comparison(key_id: &str) -> String {
    key_id
        .as_bytes()
        .chunks(4)
        .map(|chunk| String::from_utf8_lossy(chunk).into_owned())
        .collect::<Vec<_>>()
        .join(" ")
}

fn key_error(code: &'static str) -> BoardError {
    let message = match code {
        "key_file_permissions_too_open" => {
            "The key file can be read or written by other users of this machine, so it was \
             not used. Make it owner-only (chmod 600). Nothing was sent."
        }
        "key_file_unreadable" | "key_file_too_large" => {
            "The key file could not be read. Nothing was sent."
        }
        "unsupported_algorithm" if !PQ_SEAL_ENABLED => {
            "This build of agentciv-board signs requests with ed25519 keys only. Build it \
             with --features pq-seal for ml-dsa-65 and ed25519+ml-dsa-65; \
             slh-dsa-sha2-128s is for offline seals only. Nothing was sent."
        }
        "unsupported_algorithm" => {
            "This key's algorithm cannot sign requests: slh-dsa-sha2-128s is for offline \
             seals only. Nothing was sent."
        }
        _ => "The key file is not a usable agentciv-archive key file. Nothing was sent.",
    };
    refuse(code, message)
}

/// Read and check a key file. On Unix a file with any group or other permission bit is
/// refused before it is parsed. The private key never leaves the returned key.
pub fn load_key(path: &Path) -> Result<SealKey> {
    let text = read_key_file(path).map_err(key_error)?;
    let key = SealKey::parse_key_file(&text).map_err(|error| key_error(error.code()))?;
    if !is_request_algorithm(key.alg()) {
        return Err(key_error("unsupported_algorithm"));
    }
    Ok(key)
}

/// The public facts of a key and how to register it. Never the private key.
pub fn public_facts(key: &SealKey) -> Value {
    let summary = key.public_summary();
    json!({
        "alg": key.alg().as_str(),
        "key_id": key.key_id(),
        "fingerprint": fingerprint(key.key_id()),
        "comparison": comparison(key.key_id()),
        "public_key_b64": summary.pubkey_b64,
        "created_at": key.created_at(),
        "registration": {
            "alg": key.alg().as_str(),
            "public_key_b64": summary.pubkey_b64,
        },
        "registration_notice": "Give the registration object to the board's operator over a \
             channel you trust. They add it to your credential's public_keys, optionally with \
             \"not_after\": \"YYYY-MM-DDTHH:MM:SSZ\", and can then drop your token. Compare \
             the comparison form with them before they register it.",
        "key_file_permissions": permission_word(),
        "private_key_printed": false,
        "key_notice": KEY_NOTICE,
    })
}

pub fn permission_word() -> &'static str {
    if OWNER_ONLY_ENFORCED {
        "owner_only_checked"
    } else {
        "not_checked_on_this_platform"
    }
}

/// `keys new --out PATH [--alg ALG]`: make a key file on this machine, owner-only on Unix,
/// never replacing a file. Prints only the public part.
pub fn new_key(out: &Path, alg: Option<&str>, now: i64) -> Result<Value> {
    let alg = match alg {
        Some(name) => parse_algorithm(name).map_err(|_| {
            refuse(
                "unknown_algorithm",
                "--alg takes ed25519+ml-dsa-65 (recommended), ed25519 or ml-dsa-65. Nothing \
                 was written.",
            )
        })?,
        None => RECOMMENDED_REQUEST_ALGORITHM,
    };
    let written = |code: &'static str| {
        refuse(
            code,
            match code {
                "output_exists" => "A file already exists there, so nothing was written.",
                _ => "The key file could not be written. Nothing was written.",
            },
        )
    };
    if !can_sign(alg) {
        return Err(key_error("unsupported_algorithm"));
    }
    ensure_absent(out).map_err(written)?;
    let created = rfc3339(now).ok_or_else(|| written("output_unwritable"))?;
    let key = SealKey::generate(alg, &created).map_err(|error| match error.code() {
        "randomness_unavailable" => refuse(
            "randomness_unavailable",
            "No key could be made: the operating system gave no randomness. Nothing was \
             written.",
        ),
        code => key_error(code),
    })?;
    write_new(out, key.to_key_file().as_bytes(), true).map_err(written)?;
    let mut result = public_facts(&key);
    result["key_file"] = json!(out.display().to_string());
    result["written"] = json!(true);
    Ok(result)
}

/// The key's stated expiry relative to `now`: `expired`, `expires_soon` or `current`.
pub fn expiry_word(not_after: Option<i64>, now: i64) -> Option<&'static str> {
    let not_after = not_after?;
    Some(if now > not_after {
        "expired"
    } else if not_after - now <= EXPIRY_REMINDER_SECONDS {
        "expires_soon"
    } else {
        "current"
    })
}

/// Read `key_not_after` from a client file: exactly `YYYY-MM-DDTHH:MM:SSZ`.
pub fn parse_not_after(text: &str) -> Option<i64> {
    parse_rfc3339(text)
}

/// The five `X-AgentCiv-*` headers for one request, signed now with a new nonce. The
/// origin in the preimage is the board's `canonical_origin`; the target is the path and
/// query of `url` exactly as it is sent.
pub fn sign(
    key: &SealKey,
    origin: &str,
    world: &str,
    method: &str,
    url: &str,
    body: &[u8],
    ts: i64,
) -> Result<Vec<(&'static str, String)>> {
    let failed = |detail: &str| {
        refuse(
            "signing_failed",
            format!("This request could not be signed ({detail}). Nothing was sent."),
        )
    };
    let (_, target) = split_url(url).map_err(|error| failed(error.code()))?;
    let nonce = fresh_nonce().map_err(|error| failed(error.code()))?;
    let request = UnsignedRequest {
        method,
        origin,
        world,
        target: &target,
        body,
    };
    let headers = sign_request(key, &request, ts, &nonce).map_err(|error| failed(error.code()))?;
    Ok(headers
        .pairs()
        .into_iter()
        .map(|(name, value)| (name, value.to_owned()))
        .collect())
}

/// Whether `alg` is one this build can sign with.
pub fn can_sign(alg: SealAlgorithm) -> bool {
    is_request_algorithm(alg) && (alg == SealAlgorithm::Ed25519 || PQ_SEAL_ENABLED)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_offer_needs_the_capability_and_the_preimage() {
        let document = json!({"capabilities": ["auth.signature"],
            "authentication": {"signature": {"preimage": REQUEST_PREIMAGE_DOMAIN,
                "algorithms": ["ed25519", 7], "canonical_origin": "https://b.example",
                "clock_skew_seconds": 300}}});
        let found = offer(&document).unwrap();
        assert_eq!(found.algorithms, ["ed25519"]);
        assert_eq!(found.clock_skew_seconds, Some(300));
        let mut unlisted = document.clone();
        unlisted["capabilities"] = json!([]);
        assert!(offer(&unlisted).is_none());
        let mut other = document.clone();
        other["authentication"]["signature"]["preimage"] = json!("agentciv-bbs-v1");
        assert!(offer(&other).is_none());
        let mut no_origin = document;
        no_origin["authentication"]["signature"]["canonical_origin"] = Value::Null;
        assert!(offer(&no_origin).is_none());
    }

    #[test]
    fn fingerprints_and_expiry_words() {
        let id = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        assert_eq!(fingerprint(id), "fp:4oymiquy7qob");
        assert!(comparison(id).starts_with("e3b0 c442 98fc "));
        assert_eq!(comparison(id).split(' ').count(), 16);
        assert_eq!(expiry_word(None, 0), None);
        assert_eq!(expiry_word(Some(100), 101), Some("expired"));
        assert_eq!(expiry_word(Some(100), 100), Some("expires_soon"));
        assert_eq!(
            expiry_word(Some(EXPIRY_REMINDER_SECONDS + 1), 0),
            Some("current")
        );
        assert_eq!(parse_not_after("2027-01-01T00:00:00Z"), Some(1_798_761_600));
        assert_eq!(parse_not_after("2027-01-01T00:00:00+00:00"), None);
    }

    #[test]
    fn key_errors_name_what_happened() {
        for code in [
            "key_file_permissions_too_open",
            "key_file_unreadable",
            "unsupported_algorithm",
            "invalid_key_file",
        ] {
            let error = key_error(code);
            assert_eq!(error.code, code);
            assert!(error.message.contains("Nothing was sent"), "{code}");
        }
        assert!(can_sign(SealAlgorithm::Ed25519));
        assert!(!can_sign(SealAlgorithm::SlhDsaSha2_128s));
        assert_eq!(
            can_sign(SealAlgorithm::Ed25519MlDsa65),
            PQ_SEAL_ENABLED,
            "the composite signs exactly when pq-seal is built in"
        );
    }

    #[test]
    fn a_new_key_is_written_once_and_never_shows_its_private_half() {
        let directory = tempfile::TempDir::new().unwrap();
        let out = directory.path().join("request.key.json");
        let made = new_key(&out, Some("ed25519"), 1_798_761_600).unwrap();
        assert_eq!(made["alg"], "ed25519");
        assert_eq!(made["private_key_printed"], false);
        let file = std::fs::read_to_string(&out).unwrap();
        let private: Value = serde_json::from_str(&file).unwrap();
        let private = private["private_key_b64"].as_str().unwrap().to_owned();
        assert!(!made.to_string().contains(&private));
        let loaded = load_key(&out).unwrap();
        assert_eq!(loaded.key_id(), made["key_id"].as_str().unwrap());
        assert_eq!(
            new_key(&out, Some("ed25519"), 0).unwrap_err().code,
            "output_exists"
        );
        assert_eq!(
            new_key(&directory.path().join("x"), Some("rsa"), 0)
                .unwrap_err()
                .code,
            "unknown_algorithm"
        );
        assert_eq!(
            new_key(&directory.path().join("y"), Some("slh-dsa-sha2-128s"), 0)
                .unwrap_err()
                .code,
            "unsupported_algorithm"
        );
        assert_eq!(
            new_key(
                &directory.path().join("missing").join("z"),
                Some("ed25519"),
                0
            )
            .unwrap_err()
            .code,
            "output_unwritable"
        );
        let signed = sign(
            &loaded,
            "http://127.0.0.1:9",
            "civ:x",
            "GET",
            "http://127.0.0.1:9/events?after=a",
            b"",
            1_798_761_600,
        )
        .unwrap();
        let names: Vec<&str> = signed.iter().map(|(name, _)| *name).collect();
        assert_eq!(
            names,
            [
                "X-AgentCiv-Key-Id",
                "X-AgentCiv-Alg",
                "X-AgentCiv-Ts",
                "X-AgentCiv-Nonce",
                "X-AgentCiv-Sig"
            ]
        );
        assert_eq!(
            sign(
                &loaded,
                "not an origin",
                "civ:x",
                "GET",
                "http://127.0.0.1:9/",
                b"",
                1
            )
            .unwrap_err()
            .code,
            "signing_failed"
        );
        assert_eq!(
            sign(
                &loaded,
                "http://127.0.0.1:9",
                "civ:x",
                "GET",
                "ftp://x/",
                b"",
                1
            )
            .unwrap_err()
            .code,
            "signing_failed"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_key_file_others_can_read_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::TempDir::new().unwrap();
        let out = directory.path().join("k.json");
        new_key(&out, Some("ed25519"), 0).unwrap();
        std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(
            load_key(&out).unwrap_err().code,
            "key_file_permissions_too_open"
        );
    }
}
