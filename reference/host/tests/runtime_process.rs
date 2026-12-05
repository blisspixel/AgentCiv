//! Independent OS processes exercise the shared admission lock and crash recovery.
//! The deterministic callback records a marker, not a model-behavior observation.
//! The inert child writes a start marker, waits for an explicit release, and
//! writes an exit marker. It reads no world, model, or participant input.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use agentciv_host::runtime::{
    ChildExit, Decision, DispatchRequest, Error, Gate, LaunchStatus, RUNNING_CHILDREN, STOP_POLICY,
    Scope, SeatContinuity,
};

const WAIT: Duration = Duration::from_secs(10);
/// An inert child waits this long for release before failing without an exit marker.
const INERT_WAIT: Duration = Duration::from_secs(60);

fn scope() -> Scope {
    Scope {
        participant: "participant-A".to_owned(),
        activity: "gathering".to_owned(),
    }
}

fn request(id: &str, generation: u64) -> DispatchRequest {
    DispatchRequest {
        generation,
        invitation_id: id.to_owned(),
        payload_identity: "prepared-fixture-input".to_owned(),
        history_available: true,
        launch_budget: 1,
        continuity: SeatContinuity::Original,
    }
}

fn wait_file(path: &Path) {
    let start = Instant::now();
    while !path.exists() {
        assert!(
            start.elapsed() < WAIT,
            "process marker did not arrive: {}",
            path.display()
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn count(directory: &Path, suffix: &str) -> usize {
    std::fs::read_dir(directory)
        .unwrap()
        .filter(|entry| {
            entry
                .as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(suffix)
        })
        .count()
}

fn other() -> Scope {
    Scope {
        participant: "participant-B".to_owned(),
        activity: "gathering".to_owned(),
    }
}

fn wait_child(child: &mut Child) {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success(), "helper process failed: {status}");
            return;
        }
        if start.elapsed() >= WAIT {
            let _ = child.kill();
            let _ = child.wait();
            panic!("helper process timed out");
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn child(directory: &Path, mode: &str, id: &str, generation: u64) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "runtime_process_helper", "--nocapture"])
        .env("AGENTCIV_RUNTIME_PROCESS_TEST", mode)
        .env("AGENTCIV_RUNTIME_PROCESS_DIR", directory)
        .env("AGENTCIV_RUNTIME_PROCESS_ID", id)
        .env(
            "AGENTCIV_RUNTIME_PROCESS_GENERATION",
            generation.to_string(),
        )
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap()
}

fn fixture() -> (tempfile::TempDir, Gate, u64) {
    let directory = tempfile::tempdir().unwrap();
    let gate =
        Gate::initialize(&directory.path().join("runtime.sqlite"), "runtime", "world").unwrap();
    gate.register_scope(&scope()).unwrap();
    let generation = gate.claim_coordinator("initial").unwrap();
    gate.control(&scope(), "ready", 0, Decision::Resume, generation)
        .unwrap();
    (directory, gate, generation)
}

/// The gate gives up on its dispatch lock after two seconds. A loaded Windows
/// runner has taken longer than that between the test releasing a dispatcher
/// and the dispatcher's commit, so a helper that is meant to wait behind it
/// retries `lock_unavailable` instead of failing. Every other error still fails,
/// and the stop still cannot commit while the dispatcher holds the lock.
fn open_waiting(path: &Path) -> Gate {
    let start = Instant::now();
    loop {
        match Gate::open(path, "runtime", "world") {
            Ok(gate) => return gate,
            Err(Error::LockUnavailable) if start.elapsed() < WAIT => {
                thread::sleep(Duration::from_millis(20));
            }
            Err(error) => panic!("gate did not open: {error:?}"),
        }
    }
}

fn stop_waiting(gate: &Gate, id: &str) -> agentciv_host::runtime::ControlReceipt {
    let start = Instant::now();
    loop {
        match gate.control(&scope(), id, 1, Decision::Stop, 0) {
            Ok(receipt) => return receipt,
            Err(Error::LockUnavailable) if start.elapsed() < WAIT => {
                thread::sleep(Duration::from_millis(20));
            }
            Err(error) => panic!("stop did not commit: {error:?}"),
        }
    }
}

#[test]
fn runtime_process_helper() {
    let Ok(mode) = std::env::var("AGENTCIV_RUNTIME_PROCESS_TEST") else {
        return;
    };
    let directory = PathBuf::from(std::env::var_os("AGENTCIV_RUNTIME_PROCESS_DIR").unwrap());
    let id = std::env::var("AGENTCIV_RUNTIME_PROCESS_ID").unwrap();
    let generation = std::env::var("AGENTCIV_RUNTIME_PROCESS_GENERATION")
        .unwrap()
        .parse()
        .unwrap();
    let mark =
        |name: &str| std::fs::write(directory.join(format!("{id}-{name}")), b"fixture").unwrap();
    if mode == "inert_child" {
        // Count actual process starts and exits from the child itself.
        mark("started");
        let start = Instant::now();
        while !directory.join(format!("{id}-release")).exists() {
            assert!(start.elapsed() < INERT_WAIT, "inert child was not released");
            thread::sleep(Duration::from_millis(5));
        }
        mark("exited");
        return;
    }
    if mode == "before_reservation" {
        mark("entered");
        wait_file(&directory.join(format!("{id}-release")));
    }
    if mode == "stop" {
        mark("attempt");
    }
    let gate = open_waiting(&directory.join("runtime.sqlite"));
    match mode.as_str() {
        "stop" | "stop_after_commit" | "stop_before_commit" => {
            if mode == "stop_before_commit" {
                mark("attempt");
            }
            let receipt = stop_waiting(&gate, &id);
            assert!(receipt.state.stopped);
            mark("committed");
            if mode == "stop_after_commit" {
                wait_file(&directory.join(format!("{id}-release")));
            }
            mark("ack");
        }
        "inert_dispatch" => {
            // The adapter is killed after a confirmed spawn and before its
            // receipt returns, so the acknowledgement is lost.
            gate.dispatch(&scope(), &request(&id, generation), || {
                mark("callback");
                let mut spawned = child(&directory, "inert_child", &format!("{id}-child"), 0);
                // The test kills this adapter here, leaving the child unreaped.
                wait_file(&directory.join(format!("{id}-release")));
                spawned.wait().unwrap();
                Ok(())
            })
            .unwrap();
        }
        "before_reservation" | "before_launch" | "after_launch" | "race" => {
            gate.dispatch(&scope(), &request(&id, generation), || {
                if mode == "before_launch" {
                    mark("entered");
                    wait_file(&directory.join(format!("{id}-release")));
                }
                mark("launched");
                if mode == "after_launch" || mode == "race" {
                    mark("entered");
                    wait_file(&directory.join(format!("{id}-release")));
                }
                Ok(())
            })
            .unwrap();
        }
        _ => panic!("unknown helper mode"),
    }
}

#[test]
fn stop_and_dispatch_serialize_across_processes_and_stop_first_blocks() {
    let (directory, gate, generation) = fixture();
    let mut dispatcher = child(directory.path(), "race", "race", generation);
    wait_file(&directory.path().join("race-entered"));
    let mut stopper = child(directory.path(), "stop", "race-stop", generation);
    wait_file(&directory.path().join("race-stop-attempt"));
    thread::sleep(Duration::from_millis(100));
    assert!(!directory.path().join("race-stop-ack").exists());
    std::fs::write(directory.path().join("race-release"), b"release").unwrap();
    wait_child(&mut dispatcher);
    wait_child(&mut stopper);
    assert!(directory.path().join("race-launched").exists());
    assert!(directory.path().join("race-stop-ack").exists());
    assert!(gate.inspect(&scope()).unwrap().stopped);
    let mut blocked = child(directory.path(), "after_launch", "after-ack", generation);
    wait_child(&mut blocked);
    assert!(!directory.path().join("after-ack-launched").exists());
    let replacement = gate.claim_coordinator("replacement").unwrap();
    let outcome = gate
        .dispatch(
            &scope(),
            &request("replacement", replacement),
            || -> Result<(), _> { panic!("stop was bypassed") },
        )
        .unwrap();
    assert_eq!(outcome.receipt.reason, "stopped");
}

#[test]
fn killed_reservations_remain_uncertain_and_cannot_replay() {
    for mode in ["before_launch", "after_launch"] {
        let (directory, gate, generation) = fixture();
        let mut process = child(directory.path(), mode, mode, generation);
        wait_file(&directory.path().join(format!("{mode}-entered")));
        process.kill().unwrap();
        process.wait().unwrap();
        let reopened =
            Gate::open(&directory.path().join("runtime.sqlite"), "runtime", "world").unwrap();
        let outcome = reopened
            .dispatch(&scope(), &request(mode, generation), || -> Result<(), _> {
                panic!("crashed reservation replayed")
            })
            .unwrap();
        assert_eq!(outcome.receipt.status, LaunchStatus::Uncertain);
        assert_eq!(
            directory.path().join(format!("{mode}-launched")).exists(),
            mode == "after_launch"
        );
        gate.claim_coordinator("recovery").unwrap();
        assert!(!gate.inspect(&scope()).unwrap().ready);
        assert_eq!(
            gate.dispatch(&scope(), &request(mode, generation), || -> Result<(), _> {
                panic!("replacement replayed")
            })
            .unwrap()
            .receipt
            .status,
            LaunchStatus::Uncertain
        );
    }
}

#[test]
fn kill_before_reservation_does_not_invent_an_invitation_or_launch() {
    let (directory, gate, generation) = fixture();
    let mut process = child(directory.path(), "before_reservation", "before", generation);
    wait_file(&directory.path().join("before-entered"));
    process.kill().unwrap();
    process.wait().unwrap();
    assert!(!directory.path().join("before-launched").exists());
    let recovered = gate.claim_coordinator("recovery").unwrap();
    let outcome = gate
        .dispatch(
            &scope(),
            &request("before", recovered),
            || -> Result<(), _> { panic!("missing recovery readiness bypassed") },
        )
        .unwrap();
    assert_eq!(outcome.receipt.status, LaunchStatus::NotLaunched);
    assert_eq!(outcome.receipt.reason, "not_ready");
}

#[test]
fn committed_stop_with_lost_acknowledgement_retries_exactly_after_process_death() {
    let (directory, gate, generation) = fixture();
    let mut process = child(
        directory.path(),
        "stop_after_commit",
        "lost-ack",
        generation,
    );
    wait_file(&directory.path().join("lost-ack-committed"));
    assert!(!directory.path().join("lost-ack-ack").exists());
    process.kill().unwrap();
    process.wait().unwrap();
    let receipt = gate
        .control(&scope(), "lost-ack", 1, Decision::Stop, 0)
        .unwrap();
    assert!(receipt.state.stopped);
    assert_eq!(receipt.state.revision, 2);
    assert_eq!(
        gate.dispatch(
            &scope(),
            &request("after-crash", generation),
            || -> Result<(), _> { panic!("lost ack reversed durable stop") }
        )
        .unwrap()
        .receipt
        .reason,
        "stopped"
    );
}

#[test]
fn killed_stop_before_commit_has_no_ack_and_recovery_requires_readiness() {
    let (directory, gate, generation) = fixture();
    let mut connection =
        rusqlite::Connection::open(directory.path().join("runtime.sqlite")).unwrap();
    // An independent SQLite writer prevents the child's immediate transaction
    // from committing. Stop is never acknowledged while that write is blocked.
    let writer = connection
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .unwrap();
    let mut process = child(
        directory.path(),
        "stop_before_commit",
        "uncommitted",
        generation,
    );
    wait_file(&directory.path().join("uncommitted-attempt"));
    process.kill().unwrap();
    process.wait().unwrap();
    writer.rollback().unwrap();
    assert!(!directory.path().join("uncommitted-ack").exists());
    assert_eq!(gate.inspect(&scope()).unwrap().revision, 1);
    assert!(!gate.inspect(&scope()).unwrap().stopped);
    let replacement = gate
        .claim_coordinator("recovery-after-unconfirmed-stop")
        .unwrap();
    assert_eq!(
        gate.dispatch(
            &scope(),
            &request("unconfirmed-recovery", replacement),
            || -> Result<(), _> { panic!("recovery readiness bypassed") }
        )
        .unwrap()
        .receipt
        .reason,
        "not_ready"
    );
}

#[test]
fn stop_before_launch_starts_no_inert_child() {
    let (directory, gate, generation) = fixture();
    let mut stopper = child(directory.path(), "stop", "stop-first", generation);
    wait_child(&mut stopper);
    assert!(directory.path().join("stop-first-ack").exists());
    let callbacks = Cell::new(0);
    let outcome = gate
        .dispatch(&scope(), &request("never", generation), || {
            callbacks.set(callbacks.get() + 1);
            Ok(child(directory.path(), "inert_child", "never", 0))
        })
        .unwrap();
    assert_eq!(outcome.receipt.status, LaunchStatus::NotLaunched);
    assert_eq!(outcome.receipt.reason, "stopped");
    assert!(outcome.executor_value.is_none());
    assert_eq!(callbacks.get(), 0);
    assert_eq!(count(directory.path(), "-started"), 0);
    let effect = gate.stop_scope(&scope()).unwrap();
    assert_eq!(effect.future_launches, "fenced");
    assert_eq!(
        (
            effect.launches,
            effect.exits_observed,
            effect.exits_unobserved
        ),
        (0, 0, 0)
    );
}

#[test]
fn committed_stop_fences_future_launches_while_inert_child_keeps_running() {
    let (directory, gate, generation) = fixture();
    gate.register_scope(&other()).unwrap();
    gate.control(&other(), "other-ready", 0, Decision::Resume, generation)
        .unwrap();
    let other_before = gate.inspect(&other()).unwrap();
    let callbacks = Cell::new(0);
    let launch = |id: &str, generation: u64| {
        gate.dispatch(&scope(), &request(id, generation), || {
            callbacks.set(callbacks.get() + 1);
            Ok(child(directory.path(), "inert_child", id, 0))
        })
        .unwrap()
    };

    let first = launch("inert-1", generation);
    assert_eq!(first.receipt.status, LaunchStatus::Launched);
    let mut running = first.executor_value.unwrap();
    wait_file(&directory.path().join("inert-1-started"));

    // Requested and committed by an independent process, after confirmed spawn.
    let mut stopper = child(directory.path(), "stop", "stop-during", generation);
    wait_child(&mut stopper);
    assert!(directory.path().join("stop-during-committed").exists());
    let effect = gate.stop_scope(&scope()).unwrap();
    assert_eq!(effect.policy, STOP_POLICY);
    assert_eq!(effect.future_launches, "fenced");
    assert_eq!(effect.launches, 1);
    assert_eq!(effect.launches_after_stop, 0);
    assert_eq!((effect.exits_observed, effect.exits_unobserved), (0, 1));
    assert_eq!(effect.running_children, RUNNING_CHILDREN);
    // The acknowledgement did not end the child. It is still running.
    assert!(running.try_wait().unwrap().is_none());
    assert!(!directory.path().join("inert-1-exited").exists());

    // No subsequent dispatch while the earlier child runs.
    let blocked = launch("inert-2", generation);
    assert_eq!(blocked.receipt.reason, "stopped");
    assert!(blocked.executor_value.is_none());

    // The child ends only when released. The waiting adapter records that exit.
    std::fs::write(directory.path().join("inert-1-release"), b"release").unwrap();
    wait_child(&mut running);
    assert!(directory.path().join("inert-1-exited").exists());
    gate.record_exit(&scope(), "inert-1", ChildExit::Exited)
        .unwrap();
    let ended = gate.stop_scope(&scope()).unwrap();
    assert_eq!((ended.exits_observed, ended.exits_unobserved), (1, 0));
    assert_eq!(callbacks.get(), 1);
    assert_eq!(count(directory.path(), "-started"), 1);
    assert_eq!(count(directory.path(), "-exited"), 1);

    // Another participant's grant and ordinary inspection are unchanged.
    assert_eq!(gate.inspect(&other()).unwrap(), other_before);
    assert_eq!(
        gate.stop_scope(&other()).unwrap().future_launches,
        "not_fenced"
    );

    // Coordinator restart: no duplicate or automatic rerun.
    let replacement = gate.claim_coordinator("replacement").unwrap();
    assert_eq!(
        launch("inert-after-restart", replacement).receipt.reason,
        "stopped"
    );
    let retried = launch("inert-1", generation);
    assert_eq!(retried.receipt.status, LaunchStatus::Launched);
    assert!(retried.executor_value.is_none());
    assert_eq!(callbacks.get(), 1);
    assert_eq!(count(directory.path(), "-started"), 1);

    // Explicit resumption uses the current scope revision and generation.
    assert_eq!(
        gate.control(
            &scope(),
            "resume-old-generation",
            2,
            Decision::Resume,
            generation
        ),
        Err(Error::StaleGeneration)
    );
    assert_eq!(
        gate.control(
            &scope(),
            "resume-old-revision",
            1,
            Decision::Resume,
            replacement
        ),
        Err(Error::StaleRevision)
    );
    gate.control(&scope(), "resume-current", 2, Decision::Resume, replacement)
        .unwrap();
    let resumed = launch("inert-3", replacement);
    assert_eq!(resumed.receipt.status, LaunchStatus::Launched);
    let mut running = resumed.executor_value.unwrap();
    wait_file(&directory.path().join("inert-3-started"));
    std::fs::write(directory.path().join("inert-3-release"), b"release").unwrap();
    wait_child(&mut running);
    gate.record_exit(&scope(), "inert-3", ChildExit::Exited)
        .unwrap();
    let effect = gate.stop_scope(&scope()).unwrap();
    assert_eq!(effect.future_launches, "not_fenced");
    assert_eq!((effect.launches, effect.exits_observed), (2, 2));
    assert_eq!(callbacks.get(), 2);
    assert_eq!(count(directory.path(), "-started"), 2);
    assert_eq!(count(directory.path(), "-exited"), 2);

    // The other scope's decision is still its own. Replacement cleared every
    // scope's readiness; A's stop and resume did not change B's revision.
    let other_after = gate.inspect(&other()).unwrap();
    assert_eq!(other_after.revision, other_before.revision);
    assert!(!other_after.stopped);
}

#[test]
fn lost_dispatch_acknowledgement_never_reruns_and_unreaped_exit_stays_unobserved() {
    let (directory, gate, generation) = fixture();
    let mut adapter = child(directory.path(), "inert_dispatch", "lost", generation);
    wait_file(&directory.path().join("lost-child-started"));
    adapter.kill().unwrap();
    adapter.wait().unwrap();

    let forbidden = || -> Result<(), _> { panic!("lost acknowledgement replayed") };
    let retried = gate
        .dispatch(&scope(), &request("lost", generation), forbidden)
        .unwrap();
    assert_eq!(retried.receipt.status, LaunchStatus::Uncertain);
    let replacement = gate.claim_coordinator("after-lost-ack").unwrap();
    assert_eq!(
        gate.dispatch(&scope(), &request("lost", generation), forbidden)
            .unwrap()
            .receipt
            .reason,
        "coordinator_replaced"
    );
    assert_eq!(count(directory.path(), "-callback"), 1);
    assert_eq!(count(directory.path(), "-started"), 1);

    // A failed stop has no receipt and fences nothing.
    let mut connection =
        rusqlite::Connection::open(directory.path().join("runtime.sqlite")).unwrap();
    let writer = connection
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .unwrap();
    assert_eq!(
        gate.control(&scope(), "stop-blocked", 1, Decision::Stop, 0),
        Err(Error::StateUnavailable)
    );
    writer.rollback().unwrap();
    let unconfirmed = gate.stop_scope(&scope()).unwrap();
    assert_eq!(unconfirmed.future_launches, "not_fenced");
    assert!(!unconfirmed.state.stopped);

    let stopped = gate
        .control(&scope(), "stop", 1, Decision::Stop, replacement)
        .unwrap();
    assert!(stopped.state.stopped);
    let effect = gate.stop_scope(&scope()).unwrap();
    assert_eq!(effect.future_launches, "fenced");
    assert_eq!((effect.launches, effect.unconfirmed_launches), (0, 1));
    assert_eq!(effect.exits_unobserved, 1);

    // The orphaned child ends, but no adapter reaped it. The runtime does not
    // claim a termination it did not observe.
    std::fs::write(directory.path().join("lost-child-release"), b"release").unwrap();
    wait_file(&directory.path().join("lost-child-exited"));
    assert_eq!(count(directory.path(), "-exited"), 1);
    let effect = gate.stop_scope(&scope()).unwrap();
    assert_eq!((effect.exits_observed, effect.exits_unobserved), (0, 1));
    assert_eq!(count(directory.path(), "-started"), 1);
}
