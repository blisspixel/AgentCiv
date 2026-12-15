//! Command-line tests for `seal-file`, `verify-file-seal`, `verify-file-seal-set`, and
//! `verify-release-keys`. Every key is a test key derived from a fixed label.

use agentciv_archive::issue::SealKey;
use agentciv_archive::issue::files::write_new;
use agentciv_archive::{PQ_SEAL_ENABLED, SealAlgorithm};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const VECTORS: &str = include_str!("../../../conformance/vectors/file-seal-vectors.json");
const CREATED_AT: &str = "2026-12-01T00:00:00Z";
const SEALED_AT: &str = "2026-12-02T00:00:00Z";
const MANIFEST_TEXT: &str =
    "0000000000000000000000000000000000000000000000000000000000000000  VERSION\n";

fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_agentciv-archive"))
        .args(args)
        .output()
        .unwrap()
}

fn text(path: &Path) -> &str {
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

/// A JSON report printed with a failing exit status.
fn json_failure(output: &Output) -> Value {
    assert!(!output.status.success());
    assert!(output.stderr.is_empty());
    serde_json::from_slice(&output.stdout).unwrap()
}

fn fails_with(output: &Output, code: &str) {
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert_eq!(String::from_utf8_lossy(&output.stderr).trim_end(), code);
}

fn usage(output: &Output) {
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).starts_with("usage: agentciv-archive"));
}

struct Workspace {
    dir: tempfile::TempDir,
}

impl Workspace {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("SHA256SUMS"), MANIFEST_TEXT).unwrap();
        Self { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn manifest(&self) -> PathBuf {
        self.path("SHA256SUMS")
    }

    /// Write a test key file and return its path and `key_id`.
    fn key(&self, name: &str, alg: SealAlgorithm, label: &str) -> (PathBuf, String) {
        let seed: Vec<u8> = [label, "second half"]
            .iter()
            .flat_map(|part| Sha256::digest(format!("file seal cli test {part}").as_bytes()))
            .collect();
        let path = self.path(name);
        let key = if alg == SealAlgorithm::Ed25519 {
            SealKey::from_private_key(alg, &seed[..32], CREATED_AT).unwrap()
        } else {
            let mut seed = seed.into_iter();
            SealKey::generate_with(alg, CREATED_AT, |buffer| {
                buffer.fill_with(|| seed.next().unwrap_or(7));
                Ok(())
            })
            .unwrap()
        };
        write_new(&path, key.to_key_file().as_bytes(), true).unwrap();
        (path, key.key_id().to_owned())
    }

    fn seal(&self, key: &Path, out: &str) -> PathBuf {
        let out = self.path(out);
        let output = cli(&[
            "seal-file",
            text(&self.manifest()),
            text(key),
            "--out",
            text(&out),
            "--sealed-at",
            SEALED_AT,
        ]);
        json_out(&output);
        out
    }

    fn key_set(&self, name: &str, keys: &[&Path]) -> PathBuf {
        let entries: Vec<Value> = keys
            .iter()
            .enumerate()
            .map(|(index, path)| {
                let key: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
                json!({"name": format!("test-only-{index}"), "alg": key["alg"],
                    "key_id": key["key_id"], "pubkey_b64": key["pubkey_b64"],
                    "not_before": CREATED_AT, "status": "active", "introduced_by": "genesis"})
            })
            .collect();
        let path = self.path(name);
        let set = json!({"keyset_version": "agentciv-release-keys/0.1-draft",
            "state": "keys_published", "keys": entries});
        fs::write(&path, serde_json::to_string_pretty(&set).unwrap()).unwrap();
        path
    }
}

#[test]
fn seal_file_then_verify_with_a_pinned_key() {
    let ws = Workspace::new();
    let (key, key_id) = ws.key("a.key.json", SealAlgorithm::Ed25519, "a");
    let (_, other_id) = ws.key("b.key.json", SealAlgorithm::Ed25519, "b");
    let out = ws.path("SHA256SUMS.seal.json");
    let manifest = ws.manifest();
    let report = json_out(&cli(&[
        "seal-file",
        text(&manifest),
        text(&key),
        "--out",
        text(&out),
        "--signer-note",
        "test key",
    ]));
    assert_eq!(report["verified"], true);
    assert_eq!(report["purpose"], "agentciv-release-manifest");
    assert_eq!(report["subject_name"], "SHA256SUMS");
    assert_eq!(report["subject_bytes"], MANIFEST_TEXT.len());
    assert_eq!(report["key_id"], key_id);
    assert_eq!(report["sealed_at_basis"], "signer_claimed");
    assert_eq!(report["build_provenance"], "not_established_by_a_file_seal");
    assert_eq!(report["written"], text(&out));
    let file: Value = serde_json::from_str(&fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(file["signer_note"], "test key");
    assert_eq!(file["file_seal_version"], "agentciv-file-seal/0.1-draft");

    let verify = |extra: &[&str]| {
        let mut args = vec!["verify-file-seal", text(&manifest), text(&out)];
        args.extend_from_slice(extra);
        cli(&args)
    };
    let report = json_out(&verify(&["--trusted-key-id", &key_id]));
    assert_eq!(report["verified"], true);
    assert_eq!(report["key_trusted"], true);
    json_out(&verify(&[
        "--trusted-key-id",
        &other_id,
        "--trusted-key-id",
        &key_id,
        "--purpose",
        "agentciv-release-manifest",
        "--name",
        "SHA256SUMS",
    ]));
    fails_with(&verify(&[]), "no_trusted_key");
    fails_with(&verify(&["--trusted-key-id", &other_id]), "key_not_trusted");
    let pinned = ["--trusted-key-id", key_id.as_str()];
    fails_with(
        &verify(&[pinned[0], pinned[1], "--name", "OTHER"]),
        "subject_name_mismatch",
    );
    fails_with(
        &verify(&[
            pinned[0],
            pinned[1],
            "--purpose",
            "agentciv-release-key-statement",
        ]),
        "purpose_mismatch",
    );
    fails_with(
        &verify(&[pinned[0], pinned[1], "--purpose", "anything"]),
        "unknown_purpose",
    );
    usage(&verify(&[
        pinned[0], pinned[1], "--name", "A", "--name", "B",
    ]));
    usage(&verify(&["--trusted-key-id"]));
    usage(&verify(&["--out", "x"]));
    usage(&cli(&["verify-file-seal", text(&manifest)]));

    // The same bytes under another file name need `--name`, because the name is signed.
    let copy = ws.path("copy.txt");
    fs::copy(&manifest, &copy).unwrap();
    let renamed = |extra: &[&str]| {
        let mut args = vec![
            "verify-file-seal",
            text(&copy),
            text(&out),
            pinned[0],
            pinned[1],
        ];
        args.extend_from_slice(extra);
        cli(&args)
    };
    fails_with(&renamed(&[]), "subject_name_mismatch");
    json_out(&renamed(&["--name", "SHA256SUMS"]));

    // One changed byte in the file is refused.
    fs::write(&copy, MANIFEST_TEXT.replace("VERSION", "VERSIOM")).unwrap();
    fails_with(
        &renamed(&["--name", "SHA256SUMS"]),
        "subject_digest_mismatch",
    );
    fails_with(
        &cli(&[
            "verify-file-seal",
            text(&ws.path("absent")),
            text(&out),
            pinned[0],
            pinned[1],
        ]),
        "input_unreadable",
    );
    fails_with(
        &cli(&[
            "verify-file-seal",
            text(&manifest),
            text(&manifest),
            pinned[0],
            pinned[1],
        ]),
        "invalid_json",
    );
}

#[test]
fn seal_file_refuses_bad_arguments_and_never_replaces_a_file() {
    let ws = Workspace::new();
    let (key, _) = ws.key("a.key.json", SealAlgorithm::Ed25519, "a");
    let manifest = ws.manifest();
    let out = ws.path("out.seal.json");
    let run = |file: &Path, extra: &[&str]| {
        let mut args = vec!["seal-file", text(file), text(&key), "--out", text(&out)];
        args.extend_from_slice(extra);
        cli(&args)
    };
    fails_with(
        &run(&manifest, &["--sealed-at", "yesterday"]),
        "invalid_sealed_at",
    );
    fails_with(&run(&manifest, &["--name", "a/b"]), "invalid_subject_name");
    fails_with(&run(&manifest, &["--purpose", "other"]), "unknown_purpose");
    fails_with(
        &run(&manifest, &["--signer-note", &"x".repeat(257)]),
        "signer_note_too_large",
    );
    fails_with(&run(&ws.path("absent"), &[]), "input_unreadable");
    usage(&run(&manifest, &["--time-anchor", "x"]));
    usage(&run(&manifest, &["--out", "twice"]));
    usage(&cli(&["seal-file", text(&manifest), text(&key)]));
    usage(&cli(&["seal-file", text(&manifest), "--out", text(&out)]));
    fails_with(
        &cli(&[
            "seal-file",
            text(&manifest),
            text(&manifest),
            "--out",
            text(&out),
        ]),
        if cfg!(unix) {
            "key_file_permissions_too_open"
        } else {
            "invalid_key_file"
        },
    );
    assert!(!out.exists());
    let hidden = ws.path(".hidden");
    fs::write(&hidden, "x").unwrap();
    fails_with(&run(&hidden, &[]), "invalid_subject_name");
    json_out(&run(&hidden, &["--name", "hidden"]));
    fails_with(&run(&manifest, &[]), "output_exists");

    let big = ws.path("big");
    let file = fs::File::create(&big).unwrap();
    file.set_len(16 * 1024 * 1024 + 1).unwrap();
    let other = ws.path("big.seal.json");
    fails_with(
        &cli(&["seal-file", text(&big), text(&key), "--out", text(&other)]),
        "subject_too_large",
    );
}

#[test]
fn verify_file_seal_set_requires_every_active_key() {
    let ws = Workspace::new();
    let algs = if PQ_SEAL_ENABLED {
        [
            SealAlgorithm::Ed25519MlDsa65,
            SealAlgorithm::SlhDsaSha2_128s,
        ]
    } else {
        [SealAlgorithm::Ed25519, SealAlgorithm::Ed25519]
    };
    let (key_a, id_a) = ws.key("a.key.json", algs[0], "a");
    let (key_b, id_b) = ws.key("b.key.json", algs[1], "b");
    let keys = ws.key_set("keyset.json", &[&key_a, &key_b]);
    let seal_a = ws.seal(&key_a, &format!("SHA256SUMS.{id_a}.seal.json"));
    let seal_b = ws.seal(&key_b, &format!("SHA256SUMS.{id_b}.seal.json"));
    let manifest = ws.manifest();
    let run = |extra: &[&str]| {
        let mut args = vec!["verify-file-seal-set", text(&manifest)];
        args.extend_from_slice(extra);
        cli(&args)
    };
    let both = [
        "--keys",
        text(&keys),
        "--member",
        text(&seal_a),
        "--member",
        text(&seal_b),
    ];
    let report = json_out(&run(&both));
    assert_eq!(report["policy_satisfied"], true);
    assert_eq!(report["required_keys"].as_array().unwrap().len(), 2);
    assert_eq!(report["pq_seal_feature_enabled"], PQ_SEAL_ENABLED);

    let report = json_failure(&run(&["--keys", text(&keys), "--member", text(&seal_a)]));
    assert_eq!(report["policy_satisfied"], false);
    assert_eq!(report["failures"], json!(["seal_set_incomplete"]));

    let report = json_failure(&run(&[
        "--keys",
        text(&keys),
        "--member",
        text(&seal_a),
        "--member",
        text(&seal_b),
        "--name",
        "OTHER",
    ]));
    assert_eq!(report["members"][0]["error"], "subject_name_mismatch");
    assert_eq!(
        report["failures"],
        json!(["seal_set_member_failed", "seal_set_incomplete"])
    );

    usage(&run(&["--keys", text(&keys)]));
    usage(&run(&["--member", text(&seal_a)]));
    usage(&run(&[
        "--keys",
        text(&keys),
        "--keys",
        text(&keys),
        "--member",
        text(&seal_a),
    ]));
    usage(&cli(&[
        "verify-file-seal-set",
        "--keys",
        text(&keys),
        "--member",
        text(&seal_a),
    ]));
    fails_with(
        &run(&["--keys", text(&seal_a), "--member", text(&seal_a)]),
        "invalid_release_key_set",
    );
    fails_with(
        &run(&[
            "--keys",
            text(&ws.path("absent")),
            "--member",
            text(&seal_a),
        ]),
        "input_unreadable",
    );
    fails_with(
        &run(&["--keys", text(&keys), "--member", text(&ws.path("absent"))]),
        "input_unreadable",
    );
    let mut many = vec!["--keys", text(&keys)];
    for _ in 0..17 {
        many.extend_from_slice(&["--member", text(&seal_a)]);
    }
    fails_with(&run(&many), "seal_set_member_count");

    // The shipped key set has no key, so nothing can be verified against it.
    let shipped = format!("{ROOT}/release/keys/keyset.json");
    fails_with(
        &run(&["--keys", &shipped, "--member", text(&seal_a)]),
        "release_key_set_has_no_active_key",
    );
}

fn write_tree(directory: &Path, id: &str) {
    let vectors: Value = serde_json::from_str(VECTORS).unwrap();
    let set = vectors["key_sets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|set| set["id"] == id)
        .unwrap();
    let files: BTreeMap<String, String> = serde_json::from_value(set["files"].clone()).unwrap();
    for (path, content) in files {
        let path = directory.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
}

#[test]
fn verify_release_keys_checks_a_directory() {
    // The directory shipped in the repository: no key, and that is a passing, stated result.
    let report = json_out(&cli(&[
        "verify-release-keys",
        &format!("{ROOT}/release/keys"),
    ]));
    assert_eq!(report["valid"], true);
    assert_eq!(report["state"], "no_release_key");
    assert_eq!(report["summary"], "no release key has been created yet");
    assert_eq!(report["active_keys"], 0);

    let ws = Workspace::new();
    let mut sets = vec![
        "ed25519-genesis-adds-second",
        "ed25519-second-retired",
        "ed25519-second-revoked",
    ];
    if PQ_SEAL_ENABLED {
        sets.push("hybrid-adds-slh-dsa");
    }
    for id in sets {
        let directory = ws.path(id);
        write_tree(&directory, id);
        let report = json_out(&cli(&["verify-release-keys", text(&directory)]));
        assert_eq!(report["valid"], true, "{id}");
        assert_eq!(report["keys"][1]["introduction"], "transition_verified");
        if id == "ed25519-second-retired" {
            assert_eq!(report["keys"][1]["retirement"], "statement_verified");
        }
    }

    let directory = ws.path("ed25519-genesis-adds-second");
    let transitions = directory.join("transitions");
    let seal = fs::read_dir(&transitions)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| text(path).ends_with(".seal.json"))
        .unwrap();
    fs::remove_file(seal).unwrap();
    let report = json_failure(&cli(&["verify-release-keys", text(&directory)]));
    assert_eq!(report["valid"], false);
    assert_eq!(report["keys"][1]["introduction"], "failed");
    assert!(report["keys"][1]["error"].is_string());

    fs::write(directory.join("keyset.json"), "{}").unwrap();
    fails_with(
        &cli(&["verify-release-keys", text(&directory)]),
        "invalid_release_key_set",
    );
    fails_with(
        &cli(&["verify-release-keys", text(&ws.path("absent"))]),
        "input_unreadable",
    );
    usage(&cli(&["verify-release-keys"]));
}
