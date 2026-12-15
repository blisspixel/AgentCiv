//! Explicit, bounded local gathering adapter. No HTTP runtime endpoint is added.
use std::env;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use agentciv_host::runtime::{
    ChildExit, Decision, DispatchRequest, ExecutorFailure, Gate, Scope, SeatContinuity,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const MAX_FILE: u64 = 65_536;
const FORMAT: &str = "agentciv-local-runtime/0.1-example";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    format: String,
    runtime_id: String,
    world_id: String,
    database_path: PathBuf,
    administrator_token: String,
    coordinator_owner: String,
    python_executable: PathBuf,
    max_child_seconds: u64,
    scopes: Vec<ConfiguredScope>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfiguredScope {
    participant: String,
    activity: String,
    control_token: String,
    child_config_path: PathBuf,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Initialize {
        token: String,
    },
    Claim {
        token: String,
    },
    Register {
        token: String,
        participant: String,
        activity: String,
    },
    Inspect {
        token: String,
        participant: String,
        activity: String,
    },
    Stop {
        token: String,
        participant: String,
        activity: String,
        command_id: String,
        expected_revision: u64,
        generation: u64,
    },
    Resume {
        token: String,
        participant: String,
        activity: String,
        command_id: String,
        expected_revision: u64,
        generation: u64,
    },
    Dispatch {
        token: String,
        participant: String,
        activity: String,
        generation: u64,
        invitation_id: String,
        history_available: bool,
        #[serde(default)]
        continuity: SeatContinuity,
    },
}

fn private_path(path: &Path, exists: bool) -> Result<PathBuf, &'static str> {
    if !path.is_absolute() {
        return Err("invalid_configuration");
    }
    let resolved = if exists {
        fs::canonicalize(path).map_err(|_| "invalid_configuration")?
    } else {
        // Refuse dangling symlinks or existing non-regular entries before assuming a new file.
        if fs::symlink_metadata(path).is_ok() {
            return Err("invalid_configuration");
        }
        let parent = path.parent().ok_or("invalid_configuration")?;
        let name = path.file_name().ok_or("invalid_configuration")?;
        fs::canonicalize(parent)
            .map_err(|_| "invalid_configuration")?
            .join(name)
    };
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let checkout = fs::canonicalize(checkout).map_err(|_| "invalid_configuration")?;
    if resolved.starts_with(checkout) {
        return Err("invalid_configuration");
    }
    Ok(resolved)
}

fn parse_unique_json(bytes: &[u8]) -> Result<Value, &'static str> {
    let text = std::str::from_utf8(bytes).map_err(|_| "invalid_configuration")?;
    agentciv_archive::parse_unique(text).map_err(|_| "invalid_configuration")
}

fn build_child_command(python: &Path, script: &Path, config_path: &Path) -> Command {
    let mut cmd = Command::new(python);
    cmd.env_clear();
    #[cfg(windows)]
    let allowed_env = ["SYSTEMROOT", "WINDIR", "COMSPEC", "PATHEXT"];
    #[cfg(not(windows))]
    let allowed_env = ["LANG", "LC_ALL"];
    for key in allowed_env {
        if let Some(value) = env::var_os(key) {
            cmd.env(key, value);
        }
    }
    if let Some(dir) = script.parent() {
        cmd.current_dir(dir);
    }
    // `-E` ignores all PYTHON* env vars; `-s` excludes user site-packages while keeping the
    // repository's own `examples/participants/` script directory importable.
    cmd.arg("-E")
        .arg("-s")
        .arg(script)
        .arg("--config")
        .arg(config_path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    cmd
}

fn read_bounded(path: &Path) -> Result<Vec<u8>, &'static str> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .map_err(|_| "invalid_configuration")?
        .take(MAX_FILE + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "invalid_configuration")?;
    if bytes.len() as u64 > MAX_FILE {
        return Err("invalid_configuration");
    }
    Ok(bytes)
}

fn identifier(value: &str) -> bool {
    !value.is_empty() && value.len() <= 256 && !value.chars().any(char::is_control)
}

fn capability(value: &str) -> bool {
    (32..=256).contains(&value.len()) && !value.chars().any(char::is_control)
}

fn authorized(actual: &str, expected: &str) -> bool {
    let left = Sha256::digest(actual.as_bytes());
    let right = Sha256::digest(expected.as_bytes());
    left.iter()
        .zip(right.iter())
        .fold(0_u8, |sum, (a, b)| sum | (a ^ b))
        == 0
}

fn checked_config(path: &Path) -> Result<Config, &'static str> {
    let path = private_path(path, true)?;
    let raw = parse_unique_json(&read_bounded(&path)?)?;
    let mut config: Config = serde_json::from_value(raw).map_err(|_| "invalid_configuration")?;
    if config.format != FORMAT
        || !identifier(&config.runtime_id)
        || !identifier(&config.world_id)
        || !identifier(&config.coordinator_owner)
        || !capability(&config.administrator_token)
        || !(1..=60).contains(&config.max_child_seconds)
        || config.scopes.is_empty()
        || config.scopes.len() > 16
    {
        return Err("invalid_configuration");
    }
    config.database_path = private_path(&config.database_path, config.database_path.exists())?;
    if !config.python_executable.is_absolute() || !config.python_executable.is_file() {
        return Err("invalid_configuration");
    }
    config.python_executable =
        fs::canonicalize(&config.python_executable).map_err(|_| "invalid_configuration")?;
    let mut keys = Vec::new();
    let mut tokens = vec![config.administrator_token.clone()];
    for scope in &mut config.scopes {
        if !identifier(&scope.participant)
            || !identifier(&scope.activity)
            || !capability(&scope.control_token)
            || keys.contains(&(scope.participant.clone(), scope.activity.clone()))
            || tokens.contains(&scope.control_token)
        {
            return Err("invalid_configuration");
        }
        keys.push((scope.participant.clone(), scope.activity.clone()));
        tokens.push(scope.control_token.clone());
        // A configured future child path may be prepared after initialization.
        scope.child_config_path =
            private_path(&scope.child_config_path, scope.child_config_path.exists())?;
    }
    let labels = [
        &config.runtime_id,
        &config.world_id,
        &config.coordinator_owner,
    ]
    .into_iter()
    .chain(
        config
            .scopes
            .iter()
            .flat_map(|scope| [&scope.participant, &scope.activity]),
    );
    if labels
        .into_iter()
        .any(|label| tokens.iter().any(|token| label.contains(token)))
    {
        return Err("invalid_configuration");
    }
    Ok(config)
}

fn scope_config<'a>(
    config: &'a Config,
    participant: &str,
    activity: &str,
) -> Result<&'a ConfiguredScope, &'static str> {
    config
        .scopes
        .iter()
        .find(|scope| scope.participant == participant && scope.activity == activity)
        .ok_or("unauthorized")
}

fn require_admin(config: &Config, token: &str) -> Result<(), &'static str> {
    if authorized(token, &config.administrator_token) {
        Ok(())
    } else {
        Err("unauthorized")
    }
}

fn core<T>(result: Result<T, agentciv_host::runtime::Error>) -> Result<T, &'static str> {
    result.map_err(|error| error.code())
}

fn public_label(config: &Config, label: &str) -> Result<(), &'static str> {
    if !identifier(label)
        || label.contains(&config.administrator_token)
        || config
            .scopes
            .iter()
            .any(|scope| label.contains(&scope.control_token))
    {
        Err("invalid_request")
    } else {
        Ok(())
    }
}

fn dispatch(
    config: &Config,
    gate: &Gate,
    scope_config: &ConfiguredScope,
    generation: u64,
    invitation_id: String,
    history_available: bool,
    continuity: SeatContinuity,
) -> Result<Value, &'static str> {
    // Re-validate outside-checkout isolation right before reading the child config.
    let child_path = private_path(&scope_config.child_config_path, true)?;
    let private_parent = child_path.parent().ok_or("invalid_configuration")?;
    let bytes = read_bounded(&child_path)?;
    let child_config = parse_unique_json(&bytes)?;
    if !child_config.is_object()
        || child_config.get("principal").and_then(Value::as_str) != Some(&scope_config.participant)
        || child_config.get("runtime_world").and_then(Value::as_str) != Some(&config.world_id)
        || child_config.get("mode").and_then(Value::as_str) != Some("scripted")
        || ["attempt_journal", "private_candidates", "private_trace"]
            .iter()
            .any(|key| child_config.get(key).is_some())
    {
        return Err("invalid_configuration");
    }
    public_label(config, &invitation_id)?;
    if child_config
        .get("token")
        .and_then(Value::as_str)
        .filter(|token| !token.is_empty())
        .is_some_and(|token| invitation_id.contains(token))
    {
        return Err("invalid_request");
    }
    let digest: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let script =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/participants/gathering.py");
    let scope = Scope {
        participant: scope_config.participant.clone(),
        activity: scope_config.activity.clone(),
    };
    let request = DispatchRequest {
        generation,
        invitation_id,
        payload_identity: digest,
        history_available,
        launch_budget: 1,
        continuity,
    };
    // Write the frozen config only inside the executor callback (after every gate check
    // succeeds) and inside the already-verified private directory rather than ambient $TMPDIR.
    let outcome = core(gate.dispatch(&scope, &request, || {
        let mut frozen = tempfile::Builder::new()
            .prefix(".agentciv-frozen-")
            .tempfile_in(private_parent)
            .map_err(|_| ExecutorFailure::NotStarted)?;
        frozen
            .write_all(&bytes)
            .and_then(|()| frozen.flush())
            .map_err(|_| ExecutorFailure::NotStarted)?;
        let child = build_child_command(&config.python_executable, &script, frozen.path())
            .spawn()
            .map_err(|_| ExecutorFailure::NotStarted)?;
        Ok((child, frozen))
    }))?;
    let waited = outcome
        .executor_value
        .map(|(child, _frozen)| wait_child(child, config.max_child_seconds));
    // Only an exit this adapter reaped is recorded. A stop never causes one.
    let exit_record = waited.as_ref().map(|(_, exit)| {
        match exit.map(|exit| gate.record_exit(&scope, &request.invitation_id, exit)) {
            Some(Ok(_)) => "recorded",
            Some(Err(_)) => "not_recorded",
            None => "exit_unobserved",
        }
    });
    let child = waited.map(|(child, _)| child);
    Ok(
        json!({"outcome":"ok", "dispatch": outcome.receipt, "child": child, "exit_record": exit_record,
        "history_authority":"operator_attested_current_permitted_history", "decision_source":"scripted"}),
    )
}

fn wait_child(mut child: Child, seconds: u64) -> (Value, Option<ChildExit>) {
    let stdout = child.stdout.take();
    let (tx, rx) = std::sync::mpsc::channel();
    let _reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        let result = (|| -> Result<Vec<u8>, ()> {
            stdout
                .ok_or(())?
                .take(MAX_FILE + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| ())?;
            if bytes.len() as u64 > MAX_FILE {
                return Err(());
            }
            Ok(bytes)
        })();
        let _ = tx.send(result);
    });
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
            _ => {
                // Re-check once right before killing so a natural exit right at the boundary is
                // not misclassified as KilledAtDeadline.
                if let Ok(Some(status)) = child.try_wait() {
                    break Ok(status);
                }
                let _ = child.kill();
                break Err(child.wait().is_ok());
            }
        }
    };
    let status = match status {
        Ok(status) => status,
        Err(reaped) => {
            // Do not block indefinitely on stdout EOF if an orphaned descendant inherited the pipe.
            return (
                json!({"status":"timeout"}),
                reaped.then_some(ChildExit::KilledAtDeadline),
            );
        }
    };
    let bytes = rx
        .recv_timeout(Duration::from_secs(2))
        .ok()
        .and_then(Result::ok);
    (classify(status, bytes), Some(ChildExit::Exited))
}

fn classify(status: std::process::ExitStatus, bytes: Option<Vec<u8>>) -> Value {
    let parsed: Option<Value> = bytes.and_then(|bytes| parse_unique_json(&bytes).ok());
    let Some(parsed) = parsed else {
        return json!({"status":"invalid_result"});
    };
    let outcome = parsed.get("outcome").and_then(Value::as_str);
    if !matches!(outcome, Some("quiet" | "left" | "recorded" | "failed")) {
        return json!({"status":"invalid_result"});
    }
    let action = parsed
        .get("decision")
        .and_then(|value| value.get("action"))
        .and_then(Value::as_str)
        .filter(|action| matches!(*action, "message" | "quiet" | "leave"));
    let coherent = match outcome {
        Some("quiet") => status.success() && action == Some("quiet"),
        Some("left") => status.success() && action == Some("leave"),
        Some("recorded") => status.success() && action == Some("message"),
        Some("failed") => !status.success(),
        _ => false,
    };
    if !coherent {
        return json!({"status":"invalid_result"});
    }
    json!({"status":if status.success() {"completed"} else {"failed"}, "outcome":outcome, "action":action})
}

fn check_child_token_absent(
    scope_config: &ConfiguredScope,
    label: &str,
) -> Result<(), &'static str> {
    if scope_config.child_config_path.exists()
        && let Ok(path) = private_path(&scope_config.child_config_path, true)
        && let Ok(bytes) = read_bounded(&path)
        && let Ok(child_config) = parse_unique_json(&bytes)
        && child_config
            .get("token")
            .and_then(Value::as_str)
            .filter(|token| !token.is_empty())
            .is_some_and(|token| label.contains(token))
    {
        return Err("invalid_request");
    }
    Ok(())
}

fn execute(config: &Config, request: Request) -> Result<Value, &'static str> {
    let decision = if matches!(&request, Request::Stop { .. }) {
        Decision::Stop
    } else {
        Decision::Resume
    };
    // Authenticate capabilities and validate public labels before acquiring `.dispatch-lock`
    // or opening SQLite so unauthenticated callers cannot probe DB state or contend on locks.
    match &request {
        Request::Initialize { token } => {
            require_admin(config, token)?;
            core(Gate::initialize(
                &config.database_path,
                &config.runtime_id,
                &config.world_id,
            ))?;
            return Ok(json!({"outcome":"ok", "operation":"initialize"}));
        }
        Request::Claim { token } => require_admin(config, token)?,
        Request::Register {
            token,
            participant,
            activity,
        } => {
            require_admin(config, token)?;
            scope_config(config, participant, activity)?;
        }
        Request::Inspect {
            token,
            participant,
            activity,
        } => {
            let selected = scope_config(config, participant, activity)?;
            if !authorized(token, &selected.control_token) {
                require_admin(config, token)?;
            }
        }
        Request::Stop {
            token,
            participant,
            activity,
            command_id,
            ..
        }
        | Request::Resume {
            token,
            participant,
            activity,
            command_id,
            ..
        } => {
            let selected = scope_config(config, participant, activity)?;
            if !authorized(token, &selected.control_token) {
                return Err("unauthorized");
            }
            public_label(config, command_id)?;
            check_child_token_absent(selected, command_id)?;
        }
        Request::Dispatch {
            token,
            participant,
            activity,
            ..
        } => {
            require_admin(config, token)?;
            scope_config(config, participant, activity)?;
        }
    }
    let gate = core(Gate::open(
        &config.database_path,
        &config.runtime_id,
        &config.world_id,
    ))?;
    match request {
        Request::Initialize { .. } => unreachable!(),
        Request::Claim { .. } => {
            let generation = core(gate.claim_coordinator(&config.coordinator_owner))?;
            Ok(json!({"outcome":"ok", "generation":generation}))
        }
        Request::Register {
            participant,
            activity,
            ..
        } => {
            let state = core(gate.register_scope(&Scope {
                participant,
                activity,
            }))?;
            Ok(json!({"outcome":"ok", "scope":state}))
        }
        Request::Inspect {
            participant,
            activity,
            ..
        } => {
            let scope = Scope {
                participant,
                activity,
            };
            // Single atomic snapshot for both `scope` and `stop_scope`.
            let stop_scope = core(gate.stop_scope(&scope))?;
            Ok(json!({"outcome":"ok", "scope": &stop_scope.state, "stop_scope": &stop_scope}))
        }
        Request::Stop {
            participant,
            activity,
            command_id,
            expected_revision,
            generation,
            ..
        }
        | Request::Resume {
            participant,
            activity,
            command_id,
            expected_revision,
            generation,
            ..
        } => {
            let scope = Scope {
                participant,
                activity,
            };
            let receipt =
                core(gate.control(&scope, &command_id, expected_revision, decision, generation))?;
            // The receipt is committed. The current effect is read separately and
            // is null if it cannot be read; it never replaces the receipt.
            let stop_scope = gate.stop_scope(&scope).ok();
            Ok(json!({"outcome":"ok", "control":receipt, "stop_scope":stop_scope}))
        }
        Request::Dispatch {
            participant,
            activity,
            generation,
            invitation_id,
            history_available,
            continuity,
            ..
        } => {
            let selected = scope_config(config, &participant, &activity)?;
            dispatch(
                config,
                &gate,
                selected,
                generation,
                invitation_id,
                history_available,
                continuity,
            )
        }
    }
}

fn run() -> Result<Value, Value> {
    let failed = |code: &str| json!({"outcome":"failed", "code":code});
    let args: Vec<String> = env::args().skip(1).collect();
    if args.len() != 4 || args[0] != "--config" || args[2] != "--request" {
        return Err(failed("invalid_arguments"));
    }
    let config = checked_config(Path::new(&args[1])).map_err(failed)?;
    let path = private_path(Path::new(&args[3]), true).map_err(failed)?;
    let raw_request = parse_unique_json(&read_bounded(&path).map_err(failed)?)
        .map_err(|_| failed("invalid_request"))?;
    let request: Request =
        serde_json::from_value(raw_request).map_err(|_| failed("invalid_request"))?;
    let control = matches!(request, Request::Stop { .. } | Request::Resume { .. });
    execute(&config, request).map_err(|code| {
        let mut result = failed(code);
        if control {
            // A request without a committed receipt changes nothing. It is
            // never presented as an enforced stop or resume.
            result["control"] = json!("not_committed");
        }
        result
    })
}

fn main() -> ExitCode {
    match run() {
        Ok(result) => {
            println!("{result}");
            ExitCode::SUCCESS
        }
        Err(result) => {
            println!("{result}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
#[path = "../../test_support/python.rs"]
mod python_fixture;

#[cfg(test)]
mod tests {
    use super::*;

    struct ReadyChild {
        child: Option<Child>,
        directory: tempfile::TempDir,
    }

    impl Drop for ReadyChild {
        fn drop(&mut self) {
            if let Some(child) = self.child.as_mut() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }

    impl ReadyChild {
        fn wait(mut self, seconds: u64) -> Value {
            fs::write(self.directory.path().join("release"), b"fixture").unwrap();
            let (value, exit) = wait_child(self.child.take().unwrap(), seconds);
            let expected = if value == json!({"status":"timeout"}) {
                ChildExit::KilledAtDeadline
            } else {
                ChildExit::Exited
            };
            assert_eq!(exit, Some(expected));
            value
        }
    }

    fn python(code: &str) -> ReadyChild {
        // Interpreter startup is not the behavior under test. Do not start the
        // result/timeout deadline until this private fixture is ready to run.
        // Production dispatch has no fixture readiness exemption.
        let directory = tempfile::tempdir().unwrap();
        let script = format!(
            "import sys, time\nfrom pathlib import Path\nroot = Path(sys.argv[1])\nroot.joinpath('ready').write_bytes(b'fixture')\nwhile not root.joinpath('release').exists():\n    time.sleep(0.01)\n{code}"
        );
        let child = Command::new(python_fixture::interpreter())
            .args(["-u", "-c", &script])
            .arg(directory.path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut fixture = ReadyChild {
            child: Some(child),
            directory,
        };
        let started = Instant::now();
        while !fixture.directory.path().join("ready").exists() {
            assert!(
                fixture
                    .child
                    .as_mut()
                    .unwrap()
                    .try_wait()
                    .unwrap()
                    .is_none(),
                "fixture exited before readiness"
            );
            assert!(
                started.elapsed() < Duration::from_secs(30),
                "fixture startup deadline expired"
            );
            thread::sleep(Duration::from_millis(10));
        }
        fixture
    }

    #[test]
    fn child_failure_and_output_limits_never_return_private_bytes() {
        for (index, code) in [
            "print('private child trace')",
            "print('{\"outcome\":\"invented-private-value\"}')",
            "print('{\"outcome\":\"quiet\"}')",
            "print('{\"outcome\":\"failed\"}')",
            "print('x' * 65537)",
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(
                python(code).wait(5),
                json!({"status":"invalid_result"}),
                "negative output fixture {index}"
            );
        }
        assert_eq!(
            python("print('{\"outcome\":\"failed\"}'); raise SystemExit(1)").wait(5),
            json!({"status":"failed","outcome":"failed","action":null})
        );
        let sleeping = python("time.sleep(10)");
        let started = Instant::now();
        assert_eq!(sleeping.wait(1), json!({"status":"timeout"}));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn private_paths_and_capabilities_reject_ambiguous_inputs() {
        assert!(private_path(Path::new("relative.json"), false).is_err());
        assert!(private_path(Path::new(env!("CARGO_MANIFEST_DIR")), true).is_err());
        assert!(!identifier(""));
        assert!(!identifier("line\nbreak"));
        assert!(!capability("short"));
        assert!(!capability(&"a".repeat(257)));
        assert!(!authorized(
            "wrong-private-capability",
            "correct-private-capability"
        ));
        assert!(authorized(
            "same-private-capability",
            "same-private-capability"
        ));
        assert!(
            serde_json::from_str::<Request>(
                "{\"op\":\"claim\",\"token\":\"one\",\"token\":\"two\"}"
            )
            .is_err()
        );
        assert!(serde_json::from_str::<Config>("{}").is_err());
        assert!(parse_unique_json(br#"{"a":1,"a":2}"#).is_err());
    }

    #[test]
    fn child_command_scrubs_env_and_unauthorized_requests_fail_before_db_open() {
        let dir = tempfile::tempdir().unwrap();
        let probe_script = dir.path().join("env_probe.py");
        let dummy_cfg = dir.path().join("cfg.json");
        fs::write(&dummy_cfg, b"{}").unwrap();
        fs::write(
            &probe_script,
            "import json, os, sys\nprint(json.dumps({'has_secret': 'AGENTCIV_TEST_ENV_SECRET' in os.environ, 'has_pypath': 'PYTHONPATH' in os.environ, 'flags_e': bool(sys.flags.ignore_environment), 'flags_s': bool(sys.flags.no_user_site)}))\n",
        )
        .unwrap();

        let mut cmd =
            build_child_command(&python_fixture::interpreter(), &probe_script, &dummy_cfg);
        let out = cmd.output().expect("run scrubbed python");
        assert!(out.status.success(), "{out:?}");
        let report: Value = serde_json::from_slice(&out.stdout).expect("json");
        assert_eq!(report["has_secret"], false);
        assert_eq!(report["has_pypath"], false);
        assert_eq!(report["flags_e"], true);
        assert_eq!(report["flags_s"], true);

        // Unauthorized request must fail with "unauthorized" even when the DB does not exist yet
        // (proving authentication runs before Gate::open / .dispatch-lock).
        let cfg = Config {
            format: FORMAT.to_owned(),
            runtime_id: "runtime-auth-test".to_owned(),
            world_id: "world-auth-test".to_owned(),
            database_path: dir.path().join("nonexistent.sqlite"),
            administrator_token: "a".repeat(32),
            coordinator_owner: "owner-a".to_owned(),
            python_executable: python_fixture::interpreter(),
            max_child_seconds: 5,
            scopes: vec![ConfiguredScope {
                participant: "p1".to_owned(),
                activity: "act1".to_owned(),
                control_token: "b".repeat(32),
                child_config_path: dummy_cfg,
            }],
        };
        assert_eq!(
            execute(
                &cfg,
                Request::Claim {
                    token: "wrong-token-value-1234567890123456".to_owned()
                }
            ),
            Err("unauthorized")
        );
        assert!(!dir.path().join("nonexistent.sqlite.dispatch-lock").exists());
    }
}
