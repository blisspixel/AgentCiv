use std::process::Command;

#[test]
fn information_needs_no_discovery_or_network() {
    for flag in ["--help", "-h", "--version", "-V"] {
        let output = Command::new(env!("CARGO_BIN_EXE_agentciv-conformance"))
            .arg(flag)
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        assert!(
            String::from_utf8(output.stdout)
                .unwrap()
                .contains("agentciv-conformance")
        );
    }
    let output = Command::new(env!("CARGO_BIN_EXE_agentciv-conformance"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains("AGENTCIV_CONFORMANCE_ED25519_SEED")
    );
    for args in [
        vec![],
        vec!["--version", "unexpected"],
        vec!["--help", "unexpected"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_agentciv-conformance"))
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
    }
}

fn public_keys(ed25519: Option<&str>, ml_dsa: Option<&str>) -> std::process::Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_agentciv-conformance"));
    command
        .arg("--signing-public-keys")
        .env_remove("AGENTCIV_CONFORMANCE_ED25519_SEED")
        .env_remove("AGENTCIV_CONFORMANCE_ML_DSA_SEED")
        .env_remove("AGENTCIV_CONFORMANCE_EXPIRED_ED25519_SEED");
    if let Some(seed) = ed25519 {
        command.env("AGENTCIV_CONFORMANCE_ED25519_SEED", seed);
    }
    if let Some(seed) = ml_dsa {
        command.env("AGENTCIV_CONFORMANCE_ML_DSA_SEED", seed);
    }
    command.output().unwrap()
}

#[test]
fn signing_public_keys_need_valid_seeds_and_never_print_them() {
    let ed25519 = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60";
    let ml_dsa = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
    let output = public_keys(Some(ed25519), Some(ml_dsa));
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(!text.contains(ed25519) && !text.contains(ml_dsa));
    let keys: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(keys[0]["alg"], "ed25519");
    assert_eq!(
        keys[0]["public_key_b64"],
        "11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo="
    );
    assert_eq!(keys[1]["alg"], "ml-dsa-65");
    for (ed25519, ml_dsa) in [
        (None, None),
        (None, Some(ml_dsa)),
        (Some("not hex"), None),
        (Some(ed25519), Some(ed25519)),
    ] {
        let output = public_keys(ed25519, ml_dsa);
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(!output.stderr.is_empty());
    }
}

#[test]
fn an_expired_key_is_printed_with_a_past_not_after() {
    let ed25519 = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60";
    let expired = "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb";
    let run = |ed25519: Option<&str>, expired: &str| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_agentciv-conformance"));
        command
            .arg("--signing-public-keys")
            .env_remove("AGENTCIV_CONFORMANCE_ED25519_SEED")
            .env_remove("AGENTCIV_CONFORMANCE_ML_DSA_SEED")
            .env("AGENTCIV_CONFORMANCE_EXPIRED_ED25519_SEED", expired);
        if let Some(seed) = ed25519 {
            command.env("AGENTCIV_CONFORMANCE_ED25519_SEED", seed);
        }
        command.output().unwrap()
    };
    let output = run(Some(ed25519), expired);
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(!text.contains(expired));
    let keys: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(keys.as_array().unwrap().len(), 2);
    assert!(keys[0].get("not_after").is_none());
    assert_eq!(keys[1]["alg"], "ed25519");
    assert_eq!(keys[1]["not_after"], "2000-01-01T00:00:00Z");
    assert_eq!(
        keys[1]["public_key_b64"],
        "PUAXw+hDiVqStwqnTRt+vJyYLM8uxJaMwM1V8Sr0Zgw="
    );
    for (ed25519, expired) in [
        (None, expired),
        (Some(ed25519), ed25519),
        (Some(ed25519), "zz"),
    ] {
        let output = run(ed25519, expired);
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(!output.stderr.is_empty());
    }
}

#[test]
fn an_invalid_seed_stops_the_extended_run_before_any_request() {
    let output = Command::new(env!("CARGO_BIN_EXE_agentciv-conformance"))
        .args([
            "--discovery",
            "http://127.0.0.1:9/.well-known/agentciv",
            "--principal",
            "agent:writer",
            "--reader",
            "agent:reader",
        ])
        .env("AGENTCIV_CONFORMANCE_TOKEN", "writer")
        .env("AGENTCIV_CONFORMANCE_READER_TOKEN", "reader")
        .env("AGENTCIV_CONFORMANCE_ED25519_SEED", "short")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8(output.stderr).unwrap().contains("seed"));
}
