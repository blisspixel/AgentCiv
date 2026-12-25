//! Private capability boundary and actual fixed gathering process tests.
use std::fs;
use std::io::ErrorKind;
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use agentciv_host::{Credential, HostConfig, Visibility, start_test_host};
use serde_json::{Value, json};
use tempfile::TempDir;

#[path = "../test_support/python.rs"]
mod python_fixture;

const ADMIN: &str = "private-administrator-capability-0123456789";
const CONTROL: &str = "private-participant-capability-0123456789";
const OTHER: &str = "private-other-participant-capability-0123456789";

struct Fixture {
    directory: TempDir,
    config: PathBuf,
    child: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let child = directory.path().join("child.json");
        let config = directory.path().join("runtime.json");
        let interpreter = python_fixture::interpreter();
        // This integration exercises real interpreter imports and private-file
        // ACL checks on loaded Windows runners. Deadline behavior is tested
        // separately with ready children and deliberately short limits.
        fs::write(&config, serde_json::to_vec(&json!({
            "format":"agentciv-local-runtime/0.1-example", "runtime_id":"runtime:test", "world_id":"civ:test",
            "database_path":directory.path().join("runtime.sqlite"), "administrator_token":ADMIN,
            "coordinator_owner":"operator:test", "python_executable":interpreter, "max_child_seconds":30,
            "scopes":[{"participant":"agent:one","activity":"activity:test","control_token":CONTROL,"child_config_path":child},
                {"participant":"agent:two","activity":"activity:test","control_token":OTHER,"child_config_path":directory.path().join("other.json")}]
        })).unwrap()).unwrap();
        Self {
            directory,
            config,
            child,
        }
    }

    fn command(&self, request: Value) -> (bool, Value) {
        let path = self.directory.path().join("request.json");
        fs::write(&path, serde_json::to_vec(&request).unwrap()).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_agentciv-runtime"))
            .arg("--config")
            .arg(&self.config)
            .arg("--request")
            .arg(&path)
            .output()
            .unwrap();
        assert!(result.stderr.is_empty());
        let stdout = String::from_utf8(result.stdout).unwrap();
        for secret in [
            ADMIN,
            CONTROL,
            OTHER,
            self.directory.path().to_str().unwrap(),
        ] {
            assert!(
                !stdout.contains(secret),
                "private input escaped sanitized result"
            );
        }
        (
            result.status.success(),
            serde_json::from_str(&stdout).unwrap(),
        )
    }

    fn successful(&self, request: Value) -> Value {
        let (success, result) = self.command(request);
        assert!(success, "{result}");
        assert_eq!(result["outcome"], "ok");
        result
    }

    fn prepare(&self) {
        self.successful(json!({"op":"initialize","token":ADMIN}));
        assert_eq!(
            self.successful(json!({"op":"claim","token":ADMIN}))["generation"],
            1
        );
        let registered = self.successful(json!({"op":"register","token":ADMIN,"participant":"agent:one","activity":"activity:test"}));
        assert_eq!(registered["scope"]["stopped"], true);
        assert_eq!(registered["scope"]["revision"], 0);
    }

    fn resume(&self) {
        self.successful(json!({"op":"resume","token":CONTROL,"participant":"agent:one","activity":"activity:test",
            "command_id":"resume:one","expected_revision":0,"generation":1}));
    }

    fn child_config(&self, origin: &str, runtime_world: &str) {
        fs::write(&self.child, serde_json::to_vec(&json!({
            "mode":"scripted", "principal":"agent:one", "runtime_world":runtime_world,
            "origin":origin,"token":"private-world-capability-0123456789", "record_id":"message:one",
            "recipients":["agent:one"],"condition":"open","round":1,"consider":false,
            "return_invitation":false,"scripted_action":"quiet", "scripted_text":""
        })).unwrap()).unwrap();
    }

    fn dispatch(&self, invitation: &str, history: bool) -> Value {
        self.successful(json!({"op":"dispatch","token":ADMIN,"participant":"agent:one","activity":"activity:test",
            "generation":1,"invitation_id":invitation,"history_available":history}))
    }
}

#[test]
fn private_capabilities_bind_exact_scope_without_administrator_resume_override() {
    let fixture = Fixture::new();
    fixture.prepare();
    for token in [ADMIN, OTHER, "claimed-from-agent-one"] {
        let (success, result) = fixture.command(json!({"op":"resume","token":token,"participant":"agent:one",
            "activity":"activity:test","command_id":"resume:denied","expected_revision":0,"generation":1}));
        assert!(!success);
        assert_eq!(result["code"], "unauthorized");
    }
    let (success, result) = fixture.command(json!({"op":"register","token":CONTROL,"participant":"agent:two","activity":"activity:test"}));
    assert!(!success);
    assert_eq!(result["code"], "unauthorized");
    fixture.resume();
    let (success, result) = fixture.command(
        json!({"op":"stop","token":CONTROL,"participant":"agent:one",
        "activity":"activity:test","command_id":CONTROL,"expected_revision":1,"generation":1}),
    );
    assert!(!success);
    assert_eq!(result["code"], "invalid_request");
    let state = fixture.successful(json!({"op":"inspect","token":CONTROL,"participant":"agent:one","activity":"activity:test"}));
    assert_eq!(state["scope"]["ready"], true);
    let stop = json!({"op":"stop","token":CONTROL,"participant":"agent:one","activity":"activity:test",
        "command_id":"stop:one","expected_revision":1,"generation":1});
    let receipt = fixture.successful(stop.clone());
    assert_eq!(receipt["control"]["policy"], "future_launches_only");
    assert_eq!(fixture.successful(stop), receipt);
    assert_eq!(
        fixture.successful(json!({"op":"claim","token":ADMIN}))["generation"],
        2
    );
    let state = fixture.successful(
        json!({"op":"inspect","token":ADMIN,"participant":"agent:one","activity":"activity:test"}),
    );
    assert_eq!(state["scope"]["stopped"], true);
    assert_eq!(state["scope"]["ready"], false);
    let database = fs::read(fixture.directory.path().join("runtime.sqlite")).unwrap();
    for secret in [ADMIN, CONTROL, OTHER] {
        assert!(
            !database
                .windows(secret.len())
                .any(|bytes| bytes == secret.as_bytes())
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fixed_actual_child_runs_once_and_history_denial_never_spawns() {
    let fixture = Fixture::new();
    let host = start_test_host(HostConfig {
        world_id: "civ:test".to_owned(),
        title: "Test".to_owned(),
        database_path: fixture.directory.path().join("world.sqlite"),
        listen: "127.0.0.1:0".parse().unwrap(),
        public_origin: None,
        visibility: Visibility::Members,
        retention_seconds: 86400,
        max_payload_bytes: 4096,
        signing_keys: Vec::new(),
        credentials: vec![Credential {
            principal: "agent:one".to_owned(),
            token: Some("private-world-capability-0123456789".to_owned()),
            read: true,
            write: true,
        }],
        charter: None,
        oversight_notice: None,
        autonomy_case: None,
        planned_ending: None,
        discovery: Default::default(),
        checkpoint_signing_key: None,
        checkpoint_additional_keys: Vec::new(),
        enforce_expiry: false,
        enable_rooms: false,
        activities: vec![],
        attachments: None,
        resources: Default::default(),
    })
    .await
    .unwrap();
    let origin = host
        .discovery
        .strip_suffix("/.well-known/agentciv")
        .unwrap();
    fixture.prepare();
    fixture.resume();
    fixture.child_config(origin, "civ:test");
    let denied = fixture.dispatch("invitation:no-history", false);
    assert_eq!(denied["dispatch"]["status"], "not_launched");
    assert!(denied["child"].is_null());
    let launched = fixture.dispatch("invitation:one", true);
    assert_eq!(launched["dispatch"]["status"], "launched");
    assert_eq!(launched["child"]["status"], "completed");
    assert_eq!(launched["child"]["outcome"], "quiet");
    assert_eq!(launched["child"]["action"], "quiet");
    let retry = fixture.dispatch("invitation:one", true);
    assert_eq!(retry["dispatch"], launched["dispatch"]);
    assert!(retry["child"].is_null());
    fixture.successful(
        json!({"op":"stop","token":CONTROL,"participant":"agent:one","activity":"activity:test",
        "command_id":"stop:one","expected_revision":1,"generation":1}),
    );
    let stopped = fixture.dispatch("invitation:stopped", true);
    assert_eq!(stopped["dispatch"]["status"], "not_launched");
    assert!(stopped["child"].is_null());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wrong_discovered_world_fails_child_without_silent_retry() {
    let fixture = Fixture::new();
    let host = start_test_host(HostConfig {
        world_id: "civ:other".to_owned(),
        title: "Other".to_owned(),
        database_path: fixture.directory.path().join("world.sqlite"),
        listen: "127.0.0.1:0".parse().unwrap(),
        public_origin: None,
        visibility: Visibility::Members,
        retention_seconds: 86400,
        max_payload_bytes: 4096,
        signing_keys: Vec::new(),
        credentials: vec![Credential {
            principal: "agent:one".to_owned(),
            token: Some("private-world-capability-0123456789".to_owned()),
            read: true,
            write: true,
        }],
        charter: None,
        oversight_notice: None,
        autonomy_case: None,
        planned_ending: None,
        discovery: Default::default(),
        checkpoint_signing_key: None,
        checkpoint_additional_keys: Vec::new(),
        enforce_expiry: false,
        enable_rooms: false,
        activities: vec![],
        attachments: None,
        resources: Default::default(),
    })
    .await
    .unwrap();
    fixture.prepare();
    fixture.resume();
    fixture.child_config(
        host.discovery
            .strip_suffix("/.well-known/agentciv")
            .unwrap(),
        "civ:test",
    );
    let launched = fixture.dispatch("invitation:wrong-world", true);
    assert_eq!(launched["dispatch"]["status"], "launched");
    assert_eq!(launched["child"]["outcome"], "failed");
    assert!(fixture.dispatch("invitation:wrong-world", true)["child"].is_null());
}

#[test]
fn malformed_requests_and_private_child_configuration_fail_without_echoing_input() {
    let fixture = Fixture::new();
    fixture.prepare();
    let (success, result) = fixture.command(json!({"op":"inspect","token":ADMIN,"participant":"agent:one","activity":"activity:test","from":"agent:one"}));
    assert!(!success);
    assert_eq!(result["code"], "invalid_request");
    fixture.resume();
    fixture.child_config("http://127.0.0.1:1", "civ:wrong");
    let (success, result) = fixture.command(
        json!({"op":"dispatch","token":ADMIN,"participant":"agent:one","activity":"activity:test",
        "generation":1,"invitation_id":"invitation:wrong","history_available":true}),
    );
    assert!(!success);
    assert_eq!(result["code"], "invalid_configuration");
    fixture.child_config("http://127.0.0.1:1", "civ:test");
    let mut child: Value = serde_json::from_slice(&fs::read(&fixture.child).unwrap()).unwrap();
    child["private_candidates"] = json!(fixture.directory.path().join("trace.json"));
    fs::write(&fixture.child, serde_json::to_vec(&child).unwrap()).unwrap();
    let (success, result) = fixture.command(
        json!({"op":"dispatch","token":ADMIN,"participant":"agent:one","activity":"activity:test",
        "generation":1,"invitation_id":"invitation:trace","history_available":true}),
    );
    assert!(!success);
    assert_eq!(result["code"], "invalid_configuration");
}

#[test]
fn supported_backup_recovery_rotates_all_capabilities_before_reusing_generations() {
    let fixture = Fixture::new();
    fixture.prepare();
    fixture.resume();
    // All CLI processes have exited. This copy is a closed, generation-one
    // database whose active scope predates the later stop.
    let database = fixture.directory.path().join("runtime.sqlite");
    let backup = fixture.directory.path().join("before-stop.sqlite");
    fs::copy(&database, &backup).unwrap();
    assert_eq!(
        fixture.successful(json!({"op":"claim","token":ADMIN}))["generation"],
        2
    );
    let pending_resume = json!({"op":"resume","token":CONTROL,"participant":"agent:one",
        "activity":"activity:test","command_id":"resume:pending-before-restore","expected_revision":1,"generation":2});
    fixture.successful(json!({"op":"stop","token":CONTROL,"participant":"agent:one",
        "activity":"activity:test","command_id":"stop:after-backup","expected_revision":1,"generation":2}));

    // Supported restore requires retiring the prior private configuration.
    // Generation numbers alone repeat after rollback and do not revoke this
    // delayed request. Every adapter must use the newly rotated capabilities.
    fs::copy(&backup, &database).unwrap();
    let new_admin = "recovery-administrator-capability-0123456789";
    let new_control = "recovery-participant-capability-0123456789";
    let new_other = "recovery-other-capability-0123456789";
    let mut config: Value = serde_json::from_slice(&fs::read(&fixture.config).unwrap()).unwrap();
    config["administrator_token"] = json!(new_admin);
    config["scopes"][0]["control_token"] = json!(new_control);
    config["scopes"][1]["control_token"] = json!(new_other);
    fs::write(&fixture.config, serde_json::to_vec(&config).unwrap()).unwrap();
    assert_eq!(
        fixture.successful(json!({"op":"claim","token":new_admin}))["generation"],
        2
    );
    let (success, rejected) = fixture.command(pending_resume);
    assert!(!success);
    assert_eq!(rejected["code"], "unauthorized");
    let (success, rejected) = fixture.command(json!({"op":"claim","token":ADMIN}));
    assert!(!success);
    assert_eq!(rejected["code"], "unauthorized");
    let (success, rejected) = fixture.command(
        json!({"op":"inspect","token":OTHER,"participant":"agent:two","activity":"activity:test"}),
    );
    assert!(!success);
    assert_eq!(rejected["code"], "unauthorized");
    let state = fixture.successful(json!({"op":"inspect","token":new_control,"participant":"agent:one","activity":"activity:test"}));
    assert_eq!(state["scope"]["ready"], false);
    // Reconcile the known current stop before asking for a distinct fresh
    // participant-authorized resume. Backup contents cannot establish it.
    let stopped = fixture.successful(json!({"op":"stop","token":new_control,"participant":"agent:one",
        "activity":"activity:test","command_id":"stop:reconciled-after-restore","expected_revision":1,"generation":2}));
    assert_eq!(stopped["control"]["state"]["stopped"], true);
    let resumed = fixture.successful(json!({"op":"resume","token":new_control,"participant":"agent:one",
        "activity":"activity:test","command_id":"resume:fresh-after-reconciliation","expected_revision":2,"generation":2}));
    assert_eq!(resumed["control"]["state"]["ready"], true);
    assert_eq!(resumed["control"]["state"]["revision"], 3);
}

#[test]
fn restored_or_forked_copy_is_never_seated_as_same_participant() {
    let fixture = Fixture::new();
    fixture.prepare();
    fixture.resume();
    fixture.child_config("http://127.0.0.1:1", "civ:test");

    for (continuity, reason) in [
        ("restored_copy", "restored_copy_cannot_inherit_seat"),
        ("forked_copy", "forked_copy_cannot_inherit_seat"),
    ] {
        let blocked = fixture.successful(json!({
            "op": "dispatch",
            "token": ADMIN,
            "participant": "agent:one",
            "activity": "activity:test",
            "generation": 1,
            "invitation_id": format!("invitation:{continuity}-active"),
            "history_available": true,
            "continuity": continuity
        }));
        assert_eq!(blocked["dispatch"]["status"], "not_launched");
        assert_eq!(blocked["dispatch"]["reason"], reason);
        assert!(blocked["child"].is_null());
    }

    // A separate participant principal starts stopped and cannot reuse agent:one's
    // control capability or active consent.
    let copy_scope = fixture.successful(json!({
        "op": "register",
        "token": ADMIN,
        "participant": "agent:two",
        "activity": "activity:test"
    }));
    assert_eq!(copy_scope["scope"]["stopped"], true);
    assert_eq!(copy_scope["scope"]["ready"], false);
    assert_eq!(copy_scope["scope"]["revision"], 0);
    let (success, denied) = fixture.command(json!({
        "op": "resume",
        "token": CONTROL,
        "participant": "agent:two",
        "activity": "activity:test",
        "command_id": "resume:wrong-capability",
        "expected_revision": 0,
        "generation": 1
    }));
    assert!(!success);
    assert_eq!(denied["code"], "unauthorized");

    // Stop agent:one and restart the coordinator; restored or forked copies still
    // cannot inherit the seat or bypass the stop.
    fixture.successful(json!({
        "op": "stop",
        "token": CONTROL,
        "participant": "agent:one",
        "activity": "activity:test",
        "command_id": "stop:before-copy",
        "expected_revision": 1,
        "generation": 1
    }));
    assert_eq!(
        fixture.successful(json!({"op": "claim", "token": ADMIN}))["generation"],
        2
    );
    let after_stop = fixture.successful(json!({
        "op": "dispatch",
        "token": ADMIN,
        "participant": "agent:one",
        "activity": "activity:test",
        "generation": 2,
        "invitation_id": "invitation:restored-after-stop",
        "history_available": true,
        "continuity": "restored_copy"
    }));
    assert_eq!(after_stop["dispatch"]["status"], "not_launched");
    assert_eq!(
        after_stop["dispatch"]["reason"],
        "restored_copy_cannot_inherit_seat"
    );
    assert!(after_stop["child"].is_null());
}

fn stop_request(command_id: &str, expected_revision: u64) -> Value {
    json!({"op":"stop","token":CONTROL,"participant":"agent:one","activity":"activity:test",
        "command_id":command_id,"expected_revision":expected_revision,"generation":1})
}

fn assert_no_cancellation_claim(result: &Value) {
    // The only cancellation statement a response may carry is the negative one.
    let text = result.to_string().replace("not_cancelled_by_stop", "");
    for claim in ["cancel", "terminat", "killed"] {
        assert!(!text.contains(claim), "unexpected claim {claim}: {result}");
    }
}

#[test]
fn participant_sees_stop_scope_before_joining_and_failed_stop_is_not_committed() {
    let fixture = Fixture::new();
    fixture.prepare();
    fixture.successful(
        json!({"op":"register","token":ADMIN,"participant":"agent:two","activity":"activity:test"}),
    );
    fixture.successful(
        json!({"op":"resume","token":OTHER,"participant":"agent:two","activity":"activity:test",
        "command_id":"resume:two","expected_revision":0,"generation":1}),
    );
    let inspect_two =
        json!({"op":"inspect","token":OTHER,"participant":"agent:two","activity":"activity:test"});
    let two_before = fixture.successful(inspect_two.clone());

    // Before joining, the participant's own inspection states the scope.
    let before = fixture.successful(json!({"op":"inspect","token":CONTROL,"participant":"agent:one","activity":"activity:test"}));
    assert_eq!(before["stop_scope"]["policy"], "future_launches_only");
    assert_eq!(before["stop_scope"]["future_launches"], "fenced");
    assert_eq!(
        before["stop_scope"]["running_children"],
        "not_cancelled_by_stop"
    );
    assert_eq!(before["stop_scope"]["launches"], 0);
    let joined = fixture.successful(
        json!({"op":"resume","token":CONTROL,"participant":"agent:one","activity":"activity:test",
        "command_id":"resume:one","expected_revision":0,"generation":1}),
    );
    assert_eq!(joined["stop_scope"]["future_launches"], "not_fenced");
    assert_eq!(
        joined["stop_scope"]["running_children"],
        "not_cancelled_by_stop"
    );

    // A stop that cannot commit is reported as not committed and fences nothing.
    let mut connection =
        rusqlite::Connection::open(fixture.directory.path().join("runtime.sqlite")).unwrap();
    let writer = connection
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .unwrap();
    let (success, failed) = fixture.command(stop_request("stop:blocked", 1));
    writer.rollback().unwrap();
    assert!(!success);
    assert_eq!(failed["outcome"], "failed");
    assert_eq!(failed["control"], "not_committed");
    assert!(failed.get("stop_scope").is_none());
    assert_no_cancellation_claim(&failed);
    let unconfirmed = fixture.successful(json!({"op":"inspect","token":CONTROL,"participant":"agent:one","activity":"activity:test"}));
    assert_eq!(unconfirmed["scope"]["stopped"], false);
    assert_eq!(unconfirmed["stop_scope"]["future_launches"], "not_fenced");

    // After a committed stop, the response repeats what did and did not stop.
    let stopped = fixture.successful(stop_request("stop:one", 1));
    assert_eq!(stopped["control"]["state"]["stopped"], true);
    assert_eq!(stopped["stop_scope"]["future_launches"], "fenced");
    assert_eq!(stopped["stop_scope"]["launches_after_stop"], 0);
    assert_eq!(
        stopped["stop_scope"]["running_children"],
        "not_cancelled_by_stop"
    );
    assert_no_cancellation_claim(&stopped);

    // Another participant's grant and ordinary inspection are unchanged.
    assert_eq!(fixture.successful(inspect_two), two_before);
    let (success, denied) = fixture.command(json!({"op":"resume","token":OTHER,"participant":"agent:one",
        "activity":"activity:test","command_id":"resume:by-other","expected_revision":2,"generation":1}));
    assert!(!success);
    assert_eq!(denied["code"], "unauthorized");
    assert_eq!(denied["control"], "not_committed");
}

fn accept_within(listener: &TcpListener, limit: Duration) -> Option<TcpStream> {
    let started = Instant::now();
    loop {
        match listener.accept() {
            Ok((stream, _)) => return Some(stream),
            Err(error) if error.kind() == ErrorKind::WouldBlock && started.elapsed() < limit => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => return None,
            Err(error) => panic!("listener failed: {error}"),
        }
    }
}

#[test]
fn stop_during_a_running_child_fences_dispatch_but_reports_the_child_until_reaped() {
    let fixture = Fixture::new();
    fixture.prepare();
    fixture.resume();
    // An inert loopback listener accepts the child's first request and never
    // answers until released. Each accepted connection is an independent
    // observation that a child actually started; no world or model is involved.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    fixture.child_config(
        &format!("http://{}", listener.local_addr().unwrap()),
        "civ:test",
    );
    let dispatch = json!({"op":"dispatch","token":ADMIN,"participant":"agent:one","activity":"activity:test",
        "generation":1,"invitation_id":"invitation:running","history_available":true});
    thread::scope(|threads| {
        let adapter = threads.spawn(|| fixture.successful(dispatch.clone()));
        let held = accept_within(&listener, Duration::from_secs(60)).expect("child never started");

        let stopped = fixture.successful(stop_request("stop:during", 1));
        assert_eq!(stopped["stop_scope"]["future_launches"], "fenced");
        assert_eq!(stopped["stop_scope"]["launches"], 1);
        assert_eq!(stopped["stop_scope"]["exits_observed"], 0);
        assert_eq!(stopped["stop_scope"]["exits_unobserved"], 1);
        assert_eq!(
            stopped["stop_scope"]["running_children"],
            "not_cancelled_by_stop"
        );
        assert_no_cancellation_claim(&stopped);
        assert!(
            !adapter.is_finished(),
            "stop acknowledgement ended the child"
        );

        let blocked = fixture.dispatch("invitation:after-stop", true);
        assert_eq!(blocked["dispatch"]["reason"], "stopped");
        assert!(blocked["child"].is_null());
        assert!(blocked["exit_record"].is_null());

        // Release the child. The waiting adapter reaps and records its exit.
        drop(held);
        let finished = adapter.join().unwrap();
        assert_eq!(finished["dispatch"]["status"], "launched");
        assert_eq!(finished["child"]["status"], "failed");
        assert_eq!(finished["exit_record"], "recorded");
    });
    let after = fixture.successful(json!({"op":"inspect","token":CONTROL,"participant":"agent:one","activity":"activity:test"}));
    assert_eq!(after["stop_scope"]["exits_observed"], 1);
    assert_eq!(after["stop_scope"]["exits_unobserved"], 0);
    assert_eq!(after["stop_scope"]["launches"], 1);
    // Exact retry and coordinator restart start no second child.
    let retry = fixture.dispatch("invitation:running", true);
    assert!(retry["child"].is_null());
    fixture.successful(json!({"op":"claim","token":ADMIN}));
    assert!(accept_within(&listener, Duration::from_millis(500)).is_none());
}
