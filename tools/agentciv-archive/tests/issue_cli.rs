//! Command-line tests for `keygen`, `seal`, and `renew`.

use agentciv_archive::issue::SealKey;
use agentciv_archive::issue::files::write_new;
use agentciv_archive::{PQ_SEAL_ENABLED, SealAlgorithm};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const FIXTURE_BUNDLE: &str =
    include_str!("../../../conformance/fixtures/valid/archive-bundle.json");
const RENEWAL_VECTORS: &str =
    include_str!("../../../conformance/vectors/archive-seal-renewal-vectors.json");
const SEALED_AT: &str = "2026-12-01T00:00:00Z";

fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_agentciv-archive"))
        .args(args)
        .output()
        .unwrap()
}

fn path_str(path: &Path) -> &str {
    path.to_str().unwrap()
}

fn json_out(output: &Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn fails_with(output: &Output, code: &str) {
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert_eq!(String::from_utf8_lossy(&output.stderr).trim_end(), code);
}

struct Workspace {
    dir: tempfile::TempDir,
}

impl Workspace {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("bundle.json"),
            FIXTURE_BUNDLE.replace("\r\n", "\n"),
        )
        .unwrap();
        Self { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn bundle(&self) -> PathBuf {
        self.path("bundle.json")
    }

    fn key(&self, name: &str, alg: SealAlgorithm, private: &[u8]) -> PathBuf {
        let path = self.path(name);
        let key = SealKey::from_private_key(alg, private, SEALED_AT).unwrap();
        write_new(&path, key.to_key_file().as_bytes(), true).unwrap();
        path
    }

    fn ed25519_key(&self, name: &str, label: &str) -> PathBuf {
        let secret = Sha256::digest(label.as_bytes());
        self.key(name, SealAlgorithm::Ed25519, &secret)
    }
}

#[test]
fn keygen_writes_an_owner_only_key_file_and_prints_only_public_material() {
    let ws = Workspace::new();
    let algs: &[&str] = if PQ_SEAL_ENABLED {
        &["ed25519", "ml-dsa-65", "ed25519+ml-dsa-65"]
    } else {
        &["ed25519"]
    };
    for alg in algs {
        let out = ws.path(&format!("{alg}.key.json"));
        let output = cli(&["keygen", "--alg", alg, "--out", path_str(&out)]);
        let report = json_out(&output);
        let file: Value = serde_json::from_str(&fs::read_to_string(&out).unwrap()).unwrap();
        let private = file["private_key_b64"].as_str().unwrap();
        let stdout = String::from_utf8(output.stdout.clone()).unwrap();
        assert!(!stdout.contains(private), "private key printed for {alg}");
        assert!(!stdout.contains("private_key_b64"));
        assert!(output.stderr.is_empty());
        assert_eq!(report["alg"], *alg);
        for field in ["key_id", "pubkey_b64", "created_at", "key_file_version"] {
            assert_eq!(report[field], file[field], "{field}");
        }
        assert_eq!(report["private_key_printed"], false);
        assert_eq!(report["key_file"], path_str(&out));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&out).unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert_eq!(report["key_file_permissions"], "unix_mode_0600");
        }
    }
}

#[test]
fn keygen_defaults_to_the_hybrid_and_refuses_what_it_cannot_do() {
    let ws = Workspace::new();
    let default = ws.path("default.json");
    let output = cli(&["keygen", "--out", path_str(&default)]);
    if PQ_SEAL_ENABLED {
        assert_eq!(json_out(&output)["alg"], "ed25519+ml-dsa-65");
    } else {
        fails_with(&output, "unsupported_algorithm");
        assert!(!default.exists());
        let pq = ws.path("pq.json");
        for alg in ["ml-dsa-65", "ed25519+ml-dsa-65"] {
            fails_with(
                &cli(&["keygen", "--alg", alg, "--out", path_str(&pq)]),
                "unsupported_algorithm",
            );
        }
        assert!(!pq.exists());
    }
    let other = ws.path("other.json");
    fails_with(
        &cli(&[
            "keygen",
            "--alg",
            "slh-dsa-sha2-128s",
            "--out",
            path_str(&other),
        ]),
        "unsupported_algorithm",
    );
    fails_with(
        &cli(&["keygen", "--alg", "rsa", "--out", path_str(&other)]),
        "unknown_algorithm",
    );
    assert!(!other.exists());

    let existing = ws.path("existing.json");
    fs::write(&existing, "keep me").unwrap();
    fails_with(
        &cli(&["keygen", "--alg", "ed25519", "--out", path_str(&existing)]),
        "output_exists",
    );
    assert_eq!(fs::read_to_string(&existing).unwrap(), "keep me");
    fails_with(
        &cli(&[
            "keygen",
            "--alg",
            "ed25519",
            "--out",
            path_str(&ws.path("missing/key.json")),
        ]),
        "output_unwritable",
    );
}

#[test]
fn issuing_commands_reject_malformed_arguments_with_usage() {
    let ws = Workspace::new();
    let out = ws.path("out.json");
    let out = path_str(&out);
    let bundle = ws.bundle();
    let bundle = path_str(&bundle);
    for args in [
        vec!["keygen"],
        vec!["keygen", "--out"],
        vec!["keygen", "extra", "--out", out],
        vec!["keygen", "--out", out, "--out", out],
        vec!["keygen", "--sealed-at", SEALED_AT, "--out", out],
        vec!["seal", bundle, "key.json"],
        vec!["seal", bundle, "--out", out],
        vec!["seal", bundle, "key.json", "--alg", "ed25519", "--out", out],
        vec!["seal", bundle, "key.json", "prior.json", "--out", out],
        vec!["renew", bundle, "key.json", "--out", out],
        vec!["renew", bundle, "key.json", "prior.json"],
        vec!["seal", bundle, "key.json", "--unknown", "x", "--out", out],
    ] {
        let output = cli(&args);
        assert!(!output.status.success(), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).starts_with("usage:"),
            "{args:?}"
        );
    }
    assert!(!Path::new(out).exists());
}

#[test]
fn seal_and_renew_round_trip_through_verify_seal_and_verify_seal_chain() {
    let ws = Workspace::new();
    let bundle = ws.bundle();
    let first = ws.ed25519_key("first.json", "issue cli first key");
    let second = ws.ed25519_key("second.json", "issue cli second key");
    let seal = ws.path("seal.json");
    let report = json_out(&cli(&[
        "seal",
        path_str(&bundle),
        path_str(&first),
        "--out",
        path_str(&seal),
        "--signer-note",
        "local test seal",
    ]));
    assert_eq!(report["kind"], "seal");
    assert_eq!(report["sealed_at_basis"], "signer_claimed");
    assert_eq!(report["self_verified"], true);
    assert_eq!(report["written"], path_str(&seal));
    let verified = json_out(&cli(&["verify-seal", path_str(&bundle), path_str(&seal)]));
    assert_eq!(verified["cryptographic_verification"], "verified");
    assert_eq!(verified["key_id"], report["key_id"]);

    let renewal = ws.path("renewal.json");
    let renewed = json_out(&cli(&[
        "renew",
        path_str(&bundle),
        path_str(&second),
        path_str(&seal),
        "--out",
        path_str(&renewal),
        "--sealed-at",
        "2027-01-01T00:00:00Z",
    ]));
    assert_eq!(renewed["kind"], "renewal");
    assert_eq!(renewed["prior_seal_sha256"], report["file_sha256"]);
    assert_eq!(renewed["sealed_at"], "2027-01-01T00:00:00Z");
    let policy = ws.path("policy.json");
    fs::write(
        &policy,
        json!({"policy_version": "agentciv-archive-seal-policy/0.1-draft",
            "evaluation_time": "2028-01-01T00:00:00Z"})
        .to_string(),
    )
    .unwrap();
    let chain = json_out(&cli(&[
        "verify-seal-chain",
        path_str(&bundle),
        path_str(&policy),
        path_str(&seal),
        path_str(&renewal),
    ]));
    assert_eq!(chain["chain_verified"], true);
    assert_eq!(chain["policy_satisfied"], true);
    assert_eq!(chain["links"][1]["time_basis"], "signer_claimed");

    // Overwrite refusal leaves the earlier seal untouched.
    let before = fs::read(&seal).unwrap();
    fails_with(
        &cli(&[
            "seal",
            path_str(&bundle),
            path_str(&first),
            "--out",
            path_str(&seal),
        ]),
        "output_exists",
    );
    assert_eq!(fs::read(&seal).unwrap(), before);
}

#[cfg(feature = "pq-seal")]
#[test]
fn hybrid_seal_renews_an_ed25519_seal_and_satisfies_an_ed25519_weak_policy_only_with_time() {
    let ws = Workspace::new();
    let bundle = ws.bundle();
    let ed = ws.ed25519_key("ed.json", "issue cli ed25519 key");
    let hybrid = ws.path("hybrid.json");
    json_out(&cli(&["keygen", "--out", path_str(&hybrid)]));
    let seal = ws.path("seal.json");
    json_out(&cli(&[
        "seal",
        path_str(&bundle),
        path_str(&ed),
        "--out",
        path_str(&seal),
        "--sealed-at",
        SEALED_AT,
    ]));
    let renewal = ws.path("renewal.json");
    let report = json_out(&cli(&[
        "renew",
        path_str(&bundle),
        path_str(&hybrid),
        path_str(&seal),
        "--out",
        path_str(&renewal),
    ]));
    assert_eq!(report["alg"], "ed25519+ml-dsa-65");
    let policy = ws.path("policy.json");
    fs::write(
        &policy,
        json!({"policy_version": "agentciv-archive-seal-policy/0.1-draft",
            "evaluation_time": "2099-01-01T00:00:00Z",
            "weak_algorithms": [{"alg": "ed25519", "weak_after": "2098-01-01T00:00:00Z"}]})
        .to_string(),
    )
    .unwrap();
    let output = cli(&[
        "verify-seal-chain",
        path_str(&bundle),
        path_str(&policy),
        path_str(&seal),
        path_str(&renewal),
    ]);
    // Signatures verify, but a renewal without a time anchor cannot show the Ed25519 seal
    // existed before the weak date: issuing never manufactures time evidence.
    assert!(!output.status.success());
    let chain: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(chain["chain_verified"], true);
    assert_eq!(chain["policy_satisfied"], false);
    assert_eq!(
        chain["links"][0]["policy_failure"],
        "renewal_time_not_anchored"
    );
}

#[cfg(not(feature = "pq-seal"))]
#[test]
fn a_build_without_pq_seal_refuses_to_seal_with_a_post_quantum_key_file() {
    let ws = Workspace::new();
    let vectors: Value = serde_json::from_str(include_str!(
        "../../../conformance/vectors/archive-seal-issuing-vectors.json"
    ))
    .unwrap();
    let hybrid = vectors["key_files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|value| value["alg"] == "ed25519+ml-dsa-65")
        .unwrap();
    let key = ws.path("hybrid.json");
    write_new(
        &key,
        hybrid["key_file_utf8"].as_str().unwrap().as_bytes(),
        true,
    )
    .unwrap();
    let out = ws.path("seal.json");
    fails_with(
        &cli(&[
            "seal",
            path_str(&ws.bundle()),
            path_str(&key),
            "--out",
            path_str(&out),
        ]),
        "unsupported_algorithm",
    );
    assert!(!out.exists());
}

#[test]
fn seal_reports_key_and_input_failures_without_writing() {
    let ws = Workspace::new();
    let bundle = ws.bundle();
    let out = ws.path("seal.json");
    let key = ws.ed25519_key("key.json", "issue cli failure key");
    let seal = |key: &Path, extra: &[&str]| {
        let mut args = vec![
            "seal",
            path_str(&bundle),
            path_str(key),
            "--out",
            path_str(&out),
        ];
        args.extend_from_slice(extra);
        cli(&args)
    };
    fails_with(&seal(&ws.path("absent.json"), &[]), "key_file_unreadable");
    let garbage = ws.path("garbage.json");
    write_new(&garbage, b"{\"alg\": \"ed25519\"}", true).unwrap();
    fails_with(&seal(&garbage, &[]), "invalid_key_file");
    fails_with(
        &seal(&key, &["--sealed-at", "2026-12-01T00:00:00+00:00"]),
        "invalid_sealed_at",
    );
    let note = "n".repeat(257);
    fails_with(
        &seal(&key, &["--signer-note", note.as_str()]),
        "signer_note_too_large",
    );
    fails_with(
        &seal(
            &key,
            &["--time-anchor", path_str(&ws.path("no-anchor.json"))],
        ),
        "input_unreadable",
    );
    let anchor = ws.path("anchor.json");
    fs::write(
        &anchor,
        json!({"kind": "roughtime", "anchored_digest_sha256": "0".repeat(64),
            "observed_at": SEALED_AT, "authority": "roughtime.example", "proof_base64": "AAAA"})
        .to_string(),
    )
    .unwrap();
    fails_with(
        &seal(&key, &["--time-anchor", path_str(&anchor)]),
        "time_anchor_digest_mismatch",
    );
    let big = ws.path("big-anchor.json");
    fs::write(&big, vec![b' '; 32 * 1024 + 1]).unwrap();
    fails_with(
        &seal(&key, &["--time-anchor", path_str(&big)]),
        "time_anchor_file_too_large",
    );
    let not_bundle = ws.path("not-bundle.json");
    fs::write(&not_bundle, "{}").unwrap();
    fails_with(
        &cli(&[
            "seal",
            path_str(&not_bundle),
            path_str(&key),
            "--out",
            path_str(&out),
        ]),
        "invalid_bundle",
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&key, fs::Permissions::from_mode(0o644)).unwrap();
        fails_with(&seal(&key, &[]), "key_file_permissions_too_open");
    }
    assert!(!out.exists());
}

#[test]
fn renew_names_a_bad_prior_link_and_writes_nothing() {
    let ws = Workspace::new();
    let bundle = ws.bundle();
    let key = ws.ed25519_key("key.json", "issue cli prior key");
    let mut other: Value = serde_json::from_str(&FIXTURE_BUNDLE.replace("\r\n", "\n")).unwrap();
    other["audience"] = json!(["someone-else"]);
    let other_bundle = ws.path("other-bundle.json");
    fs::write(&other_bundle, other.to_string()).unwrap();
    let foreign = ws.path("foreign-seal.json");
    json_out(&cli(&[
        "seal",
        path_str(&other_bundle),
        path_str(&key),
        "--out",
        path_str(&foreign),
    ]));
    let out = ws.path("renewal.json");
    let output = cli(&[
        "renew",
        path_str(&bundle),
        path_str(&key),
        path_str(&foreign),
        "--out",
        path_str(&out),
    ]);
    assert!(!output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        report,
        json!({"issued": false, "error": "bundle_digest_mismatch", "error_link": "prior"})
    );
    assert!(!out.exists());
}

/// The CLI reproduces a recorded anchored renewal byte for byte from a key file, the prior
/// seal, and the anchor object the caller already holds.
#[test]
fn renew_binds_a_caller_held_time_anchor_and_reproduces_the_recorded_file() {
    let ws = Workspace::new();
    let vectors: Value = serde_json::from_str(RENEWAL_VECTORS).unwrap();
    let case = vectors["chain_cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == "ed25519-renewal-with-tlog-anchor-no-weak-algorithms")
        .unwrap();
    let seal_text = case["files"][0].as_str().unwrap();
    let renewal_text = case["files"][1].as_str().unwrap();
    let renewal: Value = serde_json::from_str(renewal_text).unwrap();
    let prior = ws.path("seal.json");
    fs::write(&prior, seal_text).unwrap();
    let anchor = ws.path("anchor.json");
    fs::write(&anchor, renewal["time_anchor"].to_string()).unwrap();
    let key = ws.ed25519_key(
        "renewal-key.json",
        "agentciv-archive-seal-renewal-vectors/0.1 renewal ed25519 key",
    );
    let out = ws.path("renewal.json");
    let report = json_out(&cli(&[
        "renew",
        path_str(&ws.bundle()),
        path_str(&key),
        path_str(&prior),
        "--out",
        path_str(&out),
        "--sealed-at",
        renewal["sealed_at"].as_str().unwrap(),
        "--signer-note",
        renewal["signer_note"].as_str().unwrap(),
        "--time-anchor",
        path_str(&anchor),
    ]));
    assert_eq!(fs::read_to_string(&out).unwrap(), renewal_text);
    assert_eq!(report["time_anchor_present"], true);
    assert_eq!(report["time_anchor_verification"], "not_attempted");
    assert_eq!(
        report["preimage_sha256"],
        renewal["time_anchor"]["anchored_digest_sha256"]
    );
}
