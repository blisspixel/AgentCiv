//! Command-line tests for `sign-request`.

use agentciv_archive::issue::SealKey;
use agentciv_archive::issue::files::write_new;
use agentciv_archive::request_signing::{RequestPreimage, body_sha256_hex};
use agentciv_archive::{SealAlgorithm, SealVerifier, decode_base64_canonical};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const NONCE: &str = "00112233445566778899aabbccddeeff";
const WORLD: &str = "civ:local";

fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_agentciv-archive"))
        .args(args)
        .output()
        .unwrap()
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
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.trim_end().starts_with(code),
        "expected {code}, got {stderr}"
    );
}

struct Workspace {
    dir: tempfile::TempDir,
}

impl Workspace {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn key(&self, name: &str, alg: SealAlgorithm, private: &[u8]) -> PathBuf {
        let key = SealKey::from_private_key(alg, private, "2026-12-01T00:00:00Z").unwrap();
        let path = self.path(name);
        write_new(&path, key.to_key_file().as_bytes(), true).unwrap();
        path
    }

    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.path(name);
        fs::write(&path, bytes).unwrap();
        path
    }
}

fn path_str(path: &Path) -> &str {
    path.to_str().unwrap()
}

fn sign(key: &Path, extra: &[&str]) -> Output {
    let mut args = vec![
        "sign-request",
        path_str(key),
        "--method",
        "POST",
        "--url",
        "http://127.0.0.1:8080/submit",
        "--world",
        WORLD,
    ];
    args.extend_from_slice(extra);
    cli(&args)
}

/// Check the printed headers against the printed request description and the key.
fn verify_report(report: &Value, key: &SealKey, body: &[u8]) {
    let headers = &report["headers"];
    let preimage = RequestPreimage {
        method: report["method"].as_str().unwrap(),
        origin: report["origin"].as_str().unwrap(),
        world: report["world"].as_str().unwrap(),
        target: report["target"].as_str().unwrap(),
        key_id: headers["X-AgentCiv-Key-Id"].as_str().unwrap(),
        alg: headers["X-AgentCiv-Alg"].as_str().unwrap(),
        ts: headers["X-AgentCiv-Ts"].as_str().unwrap(),
        nonce: headers["X-AgentCiv-Nonce"].as_str().unwrap(),
        body_sha256: &body_sha256_hex(body),
    }
    .to_bytes();
    let signature = decode_base64_canonical(headers["X-AgentCiv-Sig"].as_str().unwrap()).unwrap();
    assert_eq!(
        agentciv_archive::DefaultSealVerifier.verify(
            key.alg(),
            key.pubkey(),
            &preimage,
            &signature
        ),
        Ok(())
    );
    assert_eq!(report["body_sha256"], body_sha256_hex(body));
    assert_eq!(report["body_bytes"], body.len());
    assert_eq!(report["private_key_printed"], false);
    assert_eq!(report["send_authorization_header"], false);
}

#[test]
fn an_ed25519_key_signs_a_submission_in_every_build() {
    let workspace = Workspace::new();
    let key_path = workspace.key("ed.key.json", SealAlgorithm::Ed25519, &[5; 32]);
    let body = br#"{"type":"message"}"#;
    let body_path = workspace.file("body.json", body);
    let output = sign(
        &key_path,
        &[
            "--body",
            path_str(&body_path),
            "--ts",
            "1795910400",
            "--nonce",
            NONCE,
        ],
    );
    let report = json_out(&output);
    let key = SealKey::from_private_key(SealAlgorithm::Ed25519, &[5; 32], "2026-12-01T00:00:00Z")
        .unwrap();
    assert_eq!(report["signed"], true);
    assert_eq!(report["preimage"], "agentciv-commons-req-v1");
    assert_eq!(report["alg"], "ed25519");
    assert_eq!(report["key_id"], key.key_id());
    assert_eq!(report["origin"], "http://127.0.0.1:8080");
    assert_eq!(report["target"], "/submit");
    assert_eq!(report["headers"]["X-AgentCiv-Ts"], "1795910400");
    assert_eq!(report["headers"]["X-AgentCiv-Nonce"], NONCE);
    verify_report(&report, &key, body);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let private = agentciv_archive::encode_base64(&[5; 32]);
    assert!(!stdout.contains(&private));
    // Ed25519 is deterministic: the same inputs print the same headers.
    let again = json_out(&sign(
        &key_path,
        &[
            "--body",
            path_str(&body_path),
            "--ts",
            "1795910400",
            "--nonce",
            NONCE,
        ],
    ));
    assert_eq!(again, report);
}

#[test]
fn defaults_take_the_clock_a_fresh_nonce_an_empty_body_and_the_url_origin() {
    let workspace = Workspace::new();
    let key_path = workspace.key("ed.key.json", SealAlgorithm::Ed25519, &[6; 32]);
    let output = cli(&[
        "sign-request",
        path_str(&key_path),
        "--method",
        "GET",
        "--url",
        "HTTPS://Commons.Example.org:443/events?after=a%2Fb&limit=10",
        "--world",
        WORLD,
    ]);
    let first = json_out(&output);
    let second = json_out(&cli(&[
        "sign-request",
        path_str(&key_path),
        "--method",
        "GET",
        "--url",
        "https://commons.example.org/events?after=a%2Fb&limit=10",
        "--world",
        WORLD,
    ]));
    assert_eq!(first["origin"], "https://commons.example.org");
    assert_eq!(first["target"], "/events?after=a%2Fb&limit=10");
    assert_ne!(
        first["headers"]["X-AgentCiv-Nonce"],
        second["headers"]["X-AgentCiv-Nonce"]
    );
    let ts: i64 = first["headers"]["X-AgentCiv-Ts"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!(ts > 1_700_000_000);
    let key = SealKey::from_private_key(SealAlgorithm::Ed25519, &[6; 32], "2026-12-01T00:00:00Z")
        .unwrap();
    verify_report(&first, &key, b"");
}

#[test]
fn an_explicit_origin_replaces_the_url_origin() {
    let workspace = Workspace::new();
    let key_path = workspace.key("ed.key.json", SealAlgorithm::Ed25519, &[8; 32]);
    let report = json_out(&sign(
        &key_path,
        &["--origin", "https://commons.example.org"],
    ));
    assert_eq!(report["origin"], "https://commons.example.org");
    assert_eq!(report["target"], "/submit");
    fails_with(
        &sign(&key_path, &["--origin", "https://commons.example.org/"]),
        "invalid_origin",
    );
}

#[cfg(feature = "pq-seal")]
#[test]
fn keygen_defaults_to_the_composite_and_its_key_signs_requests() {
    let workspace = Workspace::new();
    let key_path = workspace.path("request.key.json");
    let generated = json_out(&cli(&["keygen", "--out", path_str(&key_path)]));
    assert_eq!(generated["alg"], "ed25519+ml-dsa-65");
    let report = json_out(&sign(&key_path, &[]));
    assert_eq!(report["alg"], "ed25519+ml-dsa-65");
    assert_eq!(report["key_id"], generated["key_id"]);
    assert_eq!(
        report["headers"]["X-AgentCiv-Sig"].as_str().unwrap().len(),
        4500
    );
    let text = fs::read_to_string(&key_path).unwrap();
    let key = SealKey::parse_key_file(&text).unwrap();
    verify_report(&report, &key, b"");
    for alg in ["ml-dsa-65", "ed25519"] {
        let path = workspace.path(&format!("{alg}.key.json"));
        json_out(&cli(&["keygen", "--alg", alg, "--out", path_str(&path)]));
        let report = json_out(&sign(&path, &[]));
        assert_eq!(report["alg"], alg);
    }
    let slh = workspace.path("slh.key.json");
    json_out(&cli(&[
        "keygen",
        "--alg",
        "slh-dsa-sha2-128s",
        "--out",
        path_str(&slh),
    ]));
    fails_with(&sign(&slh, &[]), "unsupported_algorithm");
}

#[cfg(not(feature = "pq-seal"))]
#[test]
fn a_post_quantum_key_needs_the_pq_seal_build() {
    let workspace = Workspace::new();
    let key_path = workspace.path("request.key.json");
    let text = r#"{"key_file_version":"agentciv-archive-seal-key/0.1-draft","alg":"ml-dsa-65","key_id":"0000000000000000000000000000000000000000000000000000000000000000","created_at":"2026-12-01T00:00:00Z","pubkey_b64":"AA==","private_key_b64":"AA=="}"#;
    write_new(&key_path, text.as_bytes(), true).unwrap();
    fails_with(&sign(&key_path, &[]), "unsupported_algorithm");
}

#[test]
fn bad_arguments_print_usage_and_no_headers() {
    let workspace = Workspace::new();
    let key_path = workspace.key("ed.key.json", SealAlgorithm::Ed25519, &[9; 32]);
    let key = path_str(&key_path);
    for args in [
        vec!["sign-request"],
        vec!["sign-request", key],
        vec!["sign-request", key, "--method", "GET", "--url", "http://a/"],
        vec![
            "sign-request",
            "--method",
            "GET",
            "--url",
            "http://a/",
            "--world",
            WORLD,
        ],
        vec![
            "sign-request",
            key,
            key,
            "--method",
            "GET",
            "--url",
            "http://a/",
            "--world",
            WORLD,
        ],
        vec![
            "sign-request",
            key,
            "--method",
            "GET",
            "--method",
            "GET",
            "--url",
            "http://a/",
            "--world",
            WORLD,
        ],
        vec![
            "sign-request",
            key,
            "--method",
            "GET",
            "--url",
            "http://a/",
            "--world",
            WORLD,
            "--alg",
            "ed25519",
        ],
        vec![
            "sign-request",
            key,
            "--method",
            "GET",
            "--url",
            "http://a/",
            "--world",
        ],
    ] {
        fails_with(&cli(&args), "usage:");
    }
}

#[test]
fn invalid_inputs_fail_with_one_code() {
    let workspace = Workspace::new();
    let key_path = workspace.key("ed.key.json", SealAlgorithm::Ed25519, &[10; 32]);
    let key = path_str(&key_path);
    let base = |method: &'static str, url: &'static str, world: &'static str| {
        cli(&[
            "sign-request",
            key,
            "--method",
            method,
            "--url",
            url,
            "--world",
            world,
        ])
    };
    fails_with(&base("post", "http://a/", WORLD), "invalid_method");
    fails_with(&base("POST", "http://a/#x", WORLD), "invalid_url");
    fails_with(&base("POST", "file:///etc/passwd", WORLD), "invalid_url");
    fails_with(&base("POST", "http://a/", "civ:a\nb"), "invalid_world");
    for ts in ["-1", "01", "1000000000000", "x", ""] {
        fails_with(&sign(&key_path, &["--ts", ts]), "invalid_timestamp");
    }
    for nonce in ["abc", "00112233445566778899AABBCCDDEEFF"] {
        fails_with(&sign(&key_path, &["--nonce", nonce]), "invalid_nonce");
    }
    fails_with(
        &sign(&key_path, &["--body", path_str(&workspace.path("missing"))]),
        "body_unreadable",
    );
    let big = workspace.file(
        "big.bin",
        &vec![b'a'; agentciv_archive::MAX_INPUT_BYTES + 1],
    );
    fails_with(
        &sign(&key_path, &["--body", path_str(&big)]),
        "body_too_large",
    );
    fails_with(
        &sign(&workspace.path("absent.key.json"), &[]),
        "key_file_unreadable",
    );
    let not_a_key = workspace.path("not-a-key.json");
    write_new(&not_a_key, b"{}", true).unwrap();
    fails_with(&sign(&not_a_key, &[]), "invalid_key_file");
}

#[cfg(unix)]
#[test]
fn a_key_file_readable_by_others_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let workspace = Workspace::new();
    let key_path = workspace.key("ed.key.json", SealAlgorithm::Ed25519, &[11; 32]);
    fs::set_permissions(&key_path, fs::Permissions::from_mode(0o644)).unwrap();
    fails_with(&sign(&key_path, &[]), "key_file_permissions_too_open");
}
