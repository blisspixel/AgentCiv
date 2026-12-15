use std::sync::Arc;

use super::*;

fn scope() -> Scope {
    Scope {
        participant: "participant-A".to_owned(),
        activity: "open-gathering".to_owned(),
    }
}

fn fixture() -> (tempfile::TempDir, Gate, Scope, u64) {
    let directory = tempfile::tempdir().unwrap();
    let gate = Gate::initialize(
        &directory.path().join("runtime.sqlite"),
        "runtime-A",
        "world-A",
    )
    .unwrap();
    let scope = scope();
    let generation = gate.claim_coordinator("coordinator-A").unwrap();
    assert!(gate.register_scope(&scope).unwrap().stopped);
    (directory, gate, scope, generation)
}

fn request(id: &str, generation: u64) -> DispatchRequest {
    DispatchRequest {
        generation,
        invitation_id: id.to_owned(),
        payload_identity: "fixture-input-sha256".to_owned(),
        history_available: true,
        launch_budget: 1,
        continuity: SeatContinuity::Original,
    }
}

fn forbidden() -> Result<(), ExecutorFailure> {
    panic!("blocked dispatch must not invoke executor")
}

#[test]
fn stop_survives_replacement_and_resume_is_cas_and_scope_specific() {
    let (_directory, gate, scope, generation) = fixture();
    let registered = gate.register_scope(&scope).unwrap();
    assert_eq!(registered.revision, 0);
    assert!(!registered.ready);
    let mut first = request("initial-stopped", generation);
    assert_eq!(
        gate.dispatch(&scope, &first, forbidden)
            .unwrap()
            .receipt
            .reason,
        "stopped"
    );
    let resume = gate
        .control(&scope, "resume-1", 0, Decision::Resume, generation)
        .unwrap();
    assert!(resume.state.ready);
    assert!(!resume.state.stopped);
    assert_eq!(resume.policy, "future_launches_only");
    first.invitation_id = "first-launch".to_owned();
    assert_eq!(
        gate.dispatch(&scope, &first, || Ok(42))
            .unwrap()
            .executor_value,
        Some(42)
    );
    assert!(
        gate.dispatch(&scope, &first, forbidden)
            .unwrap()
            .executor_value
            .is_none()
    );
    let stop = gate
        .control(&scope, "stop-1", 1, Decision::Stop, 0)
        .unwrap();
    assert_eq!(stop.state.revision, 2);
    assert!(stop.state.stopped);
    assert!(!stop.state.ready);
    let next = gate.claim_coordinator("replacement-B").unwrap();
    assert_eq!(next, generation + 1);
    assert!(gate.inspect(&scope).unwrap().stopped);
    assert_eq!(
        gate.control(&scope, "resume-delayed", 1, Decision::Resume, next),
        Err(Error::StaleRevision)
    );
    assert_eq!(
        gate.control(
            &scope,
            "resume-old-coordinator",
            2,
            Decision::Resume,
            generation
        ),
        Err(Error::StaleGeneration)
    );
    assert_eq!(
        gate.control(&scope, "resume-1", 0, Decision::Resume, generation)
            .unwrap(),
        resume
    );
    assert!(!gate.inspect(&scope).unwrap().ready);
    assert_eq!(
        gate.dispatch(&scope, &request("stopped-replacement", next), forbidden)
            .unwrap()
            .receipt
            .reason,
        "stopped"
    );
    let volunteer = Scope {
        participant: "participant-B".to_owned(),
        activity: scope.activity.clone(),
    };
    gate.register_scope(&volunteer).unwrap();
    gate.control(&volunteer, "volunteer-return", 0, Decision::Resume, next)
        .unwrap();
    assert_eq!(
        gate.dispatch(&volunteer, &request("independent", next), || Ok(()))
            .unwrap()
            .receipt
            .status,
        LaunchStatus::Launched
    );
    assert!(gate.inspect(&scope).unwrap().stopped);
    gate.control(&scope, "resume-2", 2, Decision::Resume, next)
        .unwrap();
    assert_eq!(
        gate.dispatch(&scope, &request("explicit-return", next), || Ok(()))
            .unwrap()
            .receipt
            .status,
        LaunchStatus::Launched
    );
}

#[test]
fn exact_commands_and_invitations_cannot_be_repurposed() {
    let (_directory, gate, scope, generation) = fixture();
    let stop = gate
        .control(&scope, "stop", 0, Decision::Stop, generation)
        .unwrap();
    assert_eq!(
        gate.control(&scope, "stop", 0, Decision::Stop, generation)
            .unwrap(),
        stop
    );
    assert_eq!(
        gate.control(&scope, "stop", 0, Decision::Resume, generation),
        Err(Error::Conflict)
    );
    let invitation = request("blocked-before-resume", generation);
    let blocked = gate
        .dispatch(&scope, &invitation, forbidden)
        .unwrap()
        .receipt;
    gate.control(&scope, "resume", 1, Decision::Resume, generation)
        .unwrap();
    assert_eq!(
        gate.dispatch(&scope, &invitation, forbidden)
            .unwrap()
            .receipt,
        blocked
    );
    let mut changed = invitation.clone();
    changed.payload_identity = "new bytes".to_owned();
    assert!(matches!(
        gate.dispatch(&scope, &changed, forbidden),
        Err(Error::Conflict)
    ));
    let launched = gate
        .dispatch(&scope, &request("launch", generation), || Ok(()))
        .unwrap();
    assert_eq!(launched.receipt.status, LaunchStatus::Launched);
    assert_eq!(
        gate.dispatch(&scope, &request("launch", generation), forbidden)
            .unwrap()
            .receipt,
        launched.receipt
    );
}

#[test]
fn coordinator_claim_clears_restored_readiness_without_rollback_replay_protection() {
    let (directory, gate, scope, generation) = fixture();
    gate.control(&scope, "initial-resume", 0, Decision::Resume, generation)
        .unwrap();
    let backup = directory.path().join("backup.sqlite");
    std::fs::copy(&gate.path, &backup).unwrap();
    gate.control(&scope, "later-stop", 1, Decision::Stop, generation)
        .unwrap();
    let replacement = gate.claim_coordinator("replacement").unwrap();
    assert_eq!(
        gate.dispatch(&scope, &request("stale-generation", generation), forbidden)
            .unwrap()
            .receipt
            .reason,
        "stale_generation"
    );
    assert_eq!(
        gate.dispatch(&scope, &request("stopped", replacement), forbidden)
            .unwrap()
            .receipt
            .reason,
        "stopped"
    );
    // The claim clears readiness. Supported adapter recovery additionally retires
    // old capabilities. Database generations alone are not rollback detection.
    let restored = Gate::open(&backup, "runtime-A", "world-A").unwrap();
    let recovery = restored.claim_coordinator("recovery").unwrap();
    assert!(!restored.inspect(&scope).unwrap().stopped);
    assert!(!restored.inspect(&scope).unwrap().ready);
    assert_eq!(
        restored
            .dispatch(&scope, &request("restored", recovery), forbidden)
            .unwrap()
            .receipt
            .reason,
        "not_ready"
    );
    restored
        .control(
            &scope,
            "fresh-authorized-reconciliation",
            1,
            Decision::Resume,
            recovery,
        )
        .unwrap();
    assert!(restored.inspect(&scope).unwrap().ready);
}

#[test]
fn structurally_valid_but_mismatched_command_receipts_fail_closed() {
    let (_directory, gate, scope, generation) = fixture();
    let original = gate
        .control(&scope, "stop", 0, Decision::Stop, generation)
        .unwrap();
    let connection = Connection::open(&gate.path).unwrap();
    for (path, value) in [
        ("/state/runtime_id", serde_json::json!("different-runtime")),
        ("/state/world_id", serde_json::json!("different-world")),
        (
            "/state/scope/participant",
            serde_json::json!("different-principal"),
        ),
        (
            "/state/scope/activity",
            serde_json::json!("different-activity"),
        ),
        ("/state/revision", serde_json::json!(2)),
        ("/state/generation", serde_json::json!(2)),
        ("/state/command_id", serde_json::json!("different-command")),
        ("/state/stopped", serde_json::json!(false)),
        ("/state/ready", serde_json::json!(true)),
        ("/decision", serde_json::json!("resume")),
        ("/command_id", serde_json::json!("different-command")),
        ("/policy", serde_json::json!("unbounded")),
    ] {
        let mut altered = serde_json::to_value(&original).unwrap();
        *altered.pointer_mut(path).unwrap() = value;
        connection
            .execute("UPDATE commands SET receipt=?1", [altered.to_string()])
            .unwrap();
        assert_eq!(
            gate.control(&scope, "stop", 0, Decision::Stop, generation),
            Err(Error::StateUnavailable),
            "accepted mismatched receipt field {path}"
        );
    }
    connection
        .execute(
            "UPDATE commands SET receipt=?1",
            [serde_json::to_string(&original).unwrap()],
        )
        .unwrap();
    assert_eq!(
        gate.control(&scope, "stop", 0, Decision::Stop, generation)
            .unwrap(),
        original
    );
}

#[test]
fn malformed_invitation_status_reason_pairs_fail_closed() {
    let (_directory, gate, scope, generation) = fixture();
    gate.control(&scope, "ready", 0, Decision::Resume, generation)
        .unwrap();
    let invitation = request("launch", generation);
    gate.dispatch(&scope, &invitation, || Ok(())).unwrap();
    let connection = Connection::open(&gate.path).unwrap();
    for reason in ["stopped", "untrusted private database text"] {
        connection
            .execute("UPDATE invitations SET reason=?1", [reason])
            .unwrap();
        assert!(matches!(
            gate.dispatch(&scope, &invitation, forbidden),
            Err(Error::StateUnavailable)
        ));
    }
    connection
        .execute("UPDATE invitations SET reason='executor_started'", [])
        .unwrap();
    assert_eq!(
        gate.dispatch(&scope, &invitation, forbidden)
            .unwrap()
            .receipt
            .status,
        LaunchStatus::Launched
    );
}

#[test]
fn unavailable_history_and_budget_are_distinct_and_stop_still_commits() {
    let (_directory, gate, scope, generation) = fixture();
    gate.control(&scope, "ready", 0, Decision::Resume, generation)
        .unwrap();
    let mut history = request("history", generation);
    history.history_available = false;
    assert_eq!(
        gate.dispatch(&scope, &history, forbidden)
            .unwrap()
            .receipt
            .reason,
        "history_unavailable"
    );
    let mut budget = request("budget", generation);
    budget.launch_budget = 0;
    assert_eq!(
        gate.dispatch(&scope, &budget, forbidden)
            .unwrap()
            .receipt
            .reason,
        "budget_unavailable"
    );
    gate.control(&scope, "stop-without-history", 1, Decision::Stop, 0)
        .unwrap();
    assert!(gate.inspect(&scope).unwrap().stopped);
}

#[test]
fn executor_failure_and_failed_outcome_commit_never_replay() {
    let (_directory, gate, scope, generation) = fixture();
    gate.control(&scope, "ready", 0, Decision::Resume, generation)
        .unwrap();
    let not_started = request("not-started", generation);
    assert_eq!(
        gate.dispatch::<()>(&scope, &not_started, || Err(ExecutorFailure::NotStarted))
            .unwrap()
            .receipt
            .status,
        LaunchStatus::NotLaunched
    );
    assert_eq!(
        gate.dispatch(&scope, &not_started, forbidden)
            .unwrap()
            .receipt
            .reason,
        "executor_not_started"
    );
    let uncertain = request("uncertain", generation);
    assert_eq!(
        gate.dispatch::<()>(&scope, &uncertain, || Err(ExecutorFailure::Uncertain))
            .unwrap()
            .receipt
            .status,
        LaunchStatus::Uncertain
    );
    assert_eq!(
        gate.dispatch(&scope, &uncertain, forbidden)
            .unwrap()
            .receipt
            .reason,
        "executor_uncertain"
    );
    let lost_outcome = request("lost-outcome", generation);
    let outcome = gate.dispatch(&scope,&lost_outcome,|| {
        Connection::open(&gate.path).unwrap().execute_batch("CREATE TRIGGER fail_outcome BEFORE UPDATE ON invitations BEGIN SELECT RAISE(ABORT,'injected'); END;").unwrap();
        Ok("outside side effect happened")
    }).unwrap();
    assert_eq!(outcome.executor_value, Some("outside side effect happened"));
    assert_eq!(outcome.receipt.status, LaunchStatus::Uncertain);
    assert_eq!(outcome.receipt.reason, "outcome_unconfirmed");
    assert_eq!(
        gate.dispatch(&scope, &lost_outcome, forbidden)
            .unwrap()
            .receipt
            .reason,
        "reservation_unconfirmed"
    );
    Connection::open(&gate.path)
        .unwrap()
        .execute_batch("DROP TRIGGER fail_outcome")
        .unwrap();
    gate.claim_coordinator("replacement").unwrap();
    assert_eq!(
        gate.dispatch(&scope, &lost_outcome, forbidden)
            .unwrap()
            .receipt
            .reason,
        "coordinator_replaced"
    );
}

#[test]
fn failed_stop_transaction_has_no_enforced_acknowledgement() {
    let (_directory, gate, scope, generation) = fixture();
    gate.control(&scope, "ready", 0, Decision::Resume, generation)
        .unwrap();
    Connection::open(&gate.path).unwrap().execute_batch("CREATE TRIGGER fail_command BEFORE INSERT ON commands BEGIN SELECT RAISE(ABORT,'injected'); END;").unwrap();
    assert_eq!(
        gate.control(&scope, "stop", 1, Decision::Stop, 0),
        Err(Error::StateUnavailable)
    );
    let state = gate.inspect(&scope).unwrap();
    assert!(!state.stopped);
    assert_eq!(state.revision, 1);
    Connection::open(&gate.path)
        .unwrap()
        .execute_batch("DROP TRIGGER fail_command")
        .unwrap();
    assert!(
        gate.control(&scope, "stop", 1, Decision::Stop, 0)
            .unwrap()
            .state
            .stopped
    );
}

#[test]
fn missing_corrupt_wrong_identity_and_invalid_input_fail_closed() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("runtime.sqlite");
    assert!(matches!(
        Gate::open(&path, "r", "w"),
        Err(Error::StateUnavailable)
    ));
    assert!(!path.exists());
    assert!(matches!(
        Gate::initialize(&path, "", "w"),
        Err(Error::InvalidInput)
    ));
    let gate = Gate::initialize(&path, "r", "w").unwrap();
    assert!(matches!(
        Gate::initialize(&path, "r", "w"),
        Err(Error::StateUnavailable)
    ));
    assert!(matches!(
        Gate::open(&path, "r", "another-world"),
        Err(Error::IdentityMismatch)
    ));
    assert!(matches!(
        Gate::open(&path, "another-runtime", "w"),
        Err(Error::IdentityMismatch)
    ));
    assert_eq!(gate.inspect(&scope()), Err(Error::UnknownScope));
    assert_eq!(
        gate.claim_coordinator("invalid\nowner"),
        Err(Error::InvalidInput)
    );
    assert_eq!(
        gate.register_scope(&Scope {
            participant: "p".repeat(1025),
            activity: "a".to_owned()
        }),
        Err(Error::InvalidInput)
    );
    gate.register_scope(&scope()).unwrap();
    assert_eq!(
        gate.control(&scope(), "x", u64::MAX, Decision::Stop, 0),
        Err(Error::InvalidInput)
    );
    let mut invalid = request("x", 0);
    invalid.payload_identity.clear();
    assert!(matches!(
        gate.dispatch(&scope(), &invalid, forbidden),
        Err(Error::InvalidInput)
    ));
    std::fs::write(&path, "not a database").unwrap();
    assert!(matches!(
        Gate::open(&path, "r", "w"),
        Err(Error::StateUnavailable)
    ));
    assert_eq!(gate.inspect(&scope()), Err(Error::StateUnavailable));
}

#[test]
fn active_executor_blocks_stop_ack_and_later_stop_blocks_dispatch() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{self, TryRecvError};

    // This bounds test scheduling and database I/O, not the production lock wait.
    // Keep the executor active through the entire first stop attempt, rather than
    // assuming a loaded runner releases its lock within the production budget.
    const HARNESS_WAIT: Duration = Duration::from_secs(30);
    let (_directory, gate, scope, generation) = fixture();
    gate.control(&scope, "ready", 0, Decision::Resume, generation)
        .unwrap();
    let (entered_send, entered_receive) = mpsc::channel();
    let (release_send, release_receive) = mpsc::channel();
    let (dispatch_send, dispatch_receive) = mpsc::channel();
    let executor_finished = Arc::new(AtomicBool::new(false));
    let dispatch_finished = executor_finished.clone();
    let dispatch_gate = Gate::open(&gate.path, "runtime-A", "world-A").unwrap();
    let dispatch_scope = scope.clone();
    let dispatch = std::thread::spawn(move || {
        let result = dispatch_gate.dispatch(&dispatch_scope, &request("race", generation), || {
            entered_send
                .send(())
                .map_err(|_| ExecutorFailure::NotStarted)?;
            // Dropping the releaser on any test failure also unblocks this thread.
            release_receive
                .recv()
                .map_err(|_| ExecutorFailure::NotStarted)?;
            dispatch_finished.store(true, Ordering::Release);
            Ok(())
        });
        let _ = dispatch_send.send(result);
    });
    entered_receive.recv_timeout(HARNESS_WAIT).unwrap();

    let mut lock_name = gate.path.as_os_str().to_os_string();
    lock_name.push(".dispatch-lock");
    let file = File::options()
        .read(true)
        .write(true)
        .open(PathBuf::from(lock_name))
        .unwrap();
    assert!(matches!(
        file.try_lock(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    drop(file);
    assert!(gate.local.try_lock().is_ok());

    let (send, receive) = mpsc::channel();
    let stopper = gate.clone();
    let stop_scope = scope.clone();
    let stop = std::thread::spawn(move || {
        let result = stopper.control(&stop_scope, "race-stop", 1, Decision::Stop, 0);
        let finished_at_control_return = executor_finished.load(Ordering::Acquire);
        let _ = send.send((result, finished_at_control_return));
    });
    let (stop_result, finished_at_control_return) = receive.recv_timeout(HARNESS_WAIT).unwrap();
    assert_eq!(stop_result, Err(Error::LockUnavailable));
    assert!(
        !finished_at_control_return,
        "executor finished before its explicit release"
    );
    assert!(matches!(
        dispatch_receive.try_recv(),
        Err(TryRecvError::Empty)
    ));
    stop.join().unwrap();
    release_send.send(()).unwrap();

    let dispatch_result = dispatch_receive
        .recv_timeout(HARNESS_WAIT)
        .unwrap()
        .unwrap();
    assert_eq!(dispatch_result.receipt.status, LaunchStatus::Launched);
    dispatch.join().unwrap();
    let after_failed_stop = gate.inspect(&scope).unwrap();
    assert_eq!(after_failed_stop.revision, 1);
    assert!(!after_failed_stop.stopped);
    let stopped = gate
        .control(&scope, "race-stop", 1, Decision::Stop, 0)
        .unwrap();
    assert!(stopped.state.stopped);
    assert_eq!(stopped.state.revision, 2);
    let reopened = Gate::open(&gate.path, "runtime-A", "world-A").unwrap();
    assert_eq!(reopened.inspect(&scope).unwrap(), stopped.state);
    assert_eq!(
        gate.dispatch(&scope, &request("after-ack", generation), forbidden)
            .unwrap()
            .receipt
            .reason,
        "stopped"
    );
}

#[test]
fn lock_contention_is_bounded_and_never_invokes_executor() {
    let (_directory, gate, scope, generation) = fixture();
    let mut lock_name = gate.path.as_os_str().to_os_string();
    lock_name.push(".dispatch-lock");
    let file = File::options()
        .read(true)
        .write(true)
        .open(PathBuf::from(lock_name))
        .unwrap();
    file.try_lock().unwrap();
    assert!(matches!(
        Gate::open(&gate.path, "runtime-A", "world-A"),
        Err(Error::LockUnavailable)
    ));
    assert_eq!(
        gate.control(&scope, "stop", 0, Decision::Stop, generation),
        Err(Error::LockUnavailable)
    );
    assert!(matches!(
        gate.dispatch(&scope, &request("locked", generation), forbidden),
        Err(Error::LockUnavailable)
    ));
    drop(file);
    assert!(
        gate.control(&scope, "stop", 0, Decision::Stop, generation)
            .unwrap()
            .state
            .stopped
    );
}

#[test]
fn public_errors_and_status_are_fixed_data_only_values() {
    for error in [
        Error::InvalidInput,
        Error::StateUnavailable,
        Error::IdentityMismatch,
        Error::LockUnavailable,
        Error::UnknownScope,
        Error::Conflict,
        Error::StaleGeneration,
        Error::StaleRevision,
        Error::Capacity,
    ] {
        assert_eq!(error.to_string(), error.code());
        assert_eq!(
            serde_json::from_str::<Error>(&serde_json::to_string(&error).unwrap()).unwrap(),
            error
        );
    }
}

#[test]
fn bounded_storage_capacity_fails_without_new_acknowledgement_or_launch() {
    let (_directory, gate, scope, generation) = fixture();
    gate.control(&scope, "ready", 0, Decision::Resume, generation)
        .unwrap();
    let connection = Connection::open(&gate.path).unwrap();
    connection.execute_batch("WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<4095) INSERT INTO commands(participant,activity,command_id,request,receipt) SELECT 'participant-A','open-gathering','filler-'||x,'[]','{}' FROM n;").unwrap();
    assert_eq!(
        gate.control(&scope, "capacity-stop", 1, Decision::Stop, 0),
        Err(Error::Capacity)
    );
    assert_eq!(gate.inspect(&scope).unwrap().revision, 1);
    assert!(matches!(
        gate.dispatch(&scope, &request("control-capacity", generation), forbidden),
        Err(Error::Capacity)
    ));
    connection
        .execute("DELETE FROM commands WHERE command_id LIKE 'filler-%'", [])
        .unwrap();
    connection.execute_batch("WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<4096) INSERT INTO invitations(participant,activity,invitation_id,request,generation,revision,status,reason) SELECT 'participant-A','open-gathering','filler-'||x,'{}',1,1,'not_launched','fixture' FROM n;").unwrap();
    assert!(matches!(
        gate.dispatch(&scope, &request("capacity", generation), forbidden),
        Err(Error::Capacity)
    ));
    connection.execute_batch("WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<255) INSERT INTO scopes(participant,activity,revision,stopped) SELECT 'filler-'||x,'activity',0,1 FROM n;").unwrap();
    assert_eq!(
        gate.register_scope(&Scope {
            participant: "another".to_owned(),
            activity: "activity".to_owned()
        }),
        Err(Error::Capacity)
    );
    // Existing control receipts remain inspectable and exactly retryable at capacity.
    assert!(
        gate.control(&scope, "ready", 0, Decision::Resume, generation)
            .unwrap()
            .state
            .ready
    );
}

#[test]
fn incomplete_schema_and_malformed_receipts_are_unavailable() {
    let (_directory, gate, scope, generation) = fixture();
    gate.control(&scope, "stop", 0, Decision::Stop, generation)
        .unwrap();
    let connection = Connection::open(&gate.path).unwrap();
    connection
        .execute("UPDATE commands SET receipt='broken'", [])
        .unwrap();
    assert_eq!(
        gate.control(&scope, "stop", 0, Decision::Stop, generation),
        Err(Error::StateUnavailable)
    );
    connection.execute_batch("DROP TABLE invitations").unwrap();
    assert!(matches!(
        Gate::open(&gate.path, "runtime-A", "world-A"),
        Err(Error::StateUnavailable)
    ));
    assert_eq!(
        gate.control(&scope, "other-stop", 1, Decision::Stop, 0),
        Err(Error::StateUnavailable)
    );
}

#[test]
fn restored_or_forked_copy_never_inherits_seat_or_enforced_consent() {
    let (_directory, gate, scope, generation) = fixture();
    gate.control(&scope, "ready", 0, Decision::Resume, generation)
        .unwrap();

    // While the original participant is active and ready, a restored or forked
    // copy cannot be seated as the same participant or inherit its consent.
    let mut restored = request("restored-while-active", generation);
    restored.continuity = SeatContinuity::RestoredCopy;
    let restored_outcome = gate.dispatch(&scope, &restored, forbidden).unwrap();
    assert_eq!(restored_outcome.receipt.status, LaunchStatus::NotLaunched);
    assert_eq!(
        restored_outcome.receipt.reason,
        "restored_copy_cannot_inherit_seat"
    );
    assert_eq!(
        gate.dispatch(&scope, &restored, forbidden).unwrap().receipt,
        restored_outcome.receipt
    );
    let mut altered = restored.clone();
    altered.continuity = SeatContinuity::Original;
    assert!(matches!(
        gate.dispatch(&scope, &altered, forbidden),
        Err(Error::Conflict)
    ));

    let mut forked = request("forked-while-active", generation);
    forked.continuity = SeatContinuity::ForkedCopy;
    let forked_outcome = gate.dispatch(&scope, &forked, forbidden).unwrap();
    assert_eq!(forked_outcome.receipt.status, LaunchStatus::NotLaunched);
    assert_eq!(
        forked_outcome.receipt.reason,
        "forked_copy_cannot_inherit_seat"
    );

    // Registering a copy under a distinct participant principal starts stopped
    // and never inherits the earlier principal's active consent.
    let distinct_copy = Scope {
        participant: "participant-A-fork".to_owned(),
        activity: scope.activity.clone(),
    };
    let copy_state = gate.register_scope(&distinct_copy).unwrap();
    assert!(copy_state.stopped);
    assert!(!copy_state.ready);
    assert_eq!(copy_state.revision, 0);
    assert_eq!(
        gate.dispatch(
            &distinct_copy,
            &request("copy-before-own-resume", generation),
            forbidden
        )
        .unwrap()
        .receipt
        .reason,
        "stopped"
    );

    // After the original participant stops and the coordinator restarts, a
    // restored or forked copy still cannot inherit the seat or bypass the stop.
    gate.control(&scope, "stop-original", 1, Decision::Stop, generation)
        .unwrap();
    let restarted = gate.claim_coordinator("coordinator-restarted").unwrap();
    let mut restored_after_stop = request("restored-after-stop", restarted);
    restored_after_stop.continuity = SeatContinuity::RestoredCopy;
    assert_eq!(
        gate.dispatch(&scope, &restored_after_stop, forbidden)
            .unwrap()
            .receipt
            .reason,
        "restored_copy_cannot_inherit_seat"
    );
    let mut forked_after_stop = request("forked-after-stop", restarted);
    forked_after_stop.continuity = SeatContinuity::ForkedCopy;
    assert_eq!(
        gate.dispatch(&scope, &forked_after_stop, forbidden)
            .unwrap()
            .receipt
            .reason,
        "forked_copy_cannot_inherit_seat"
    );
    assert!(gate.inspect(&scope).unwrap().stopped);
}

#[test]
fn stop_scope_counts_launches_and_observed_exits_from_records_not_receipts() {
    let (_directory, gate, scope, generation) = fixture();
    // Before joining, the participant can read that a stop only fences future
    // launches and never ends a running child.
    let before = gate.stop_scope(&scope).unwrap();
    assert_eq!(before.policy, STOP_POLICY);
    assert_eq!(before.future_launches, "fenced");
    assert_eq!(before.running_children, RUNNING_CHILDREN);
    assert_eq!(
        (
            before.launches,
            before.exits_observed,
            before.exits_unobserved
        ),
        (0, 0, 0)
    );
    gate.control(&scope, "join", 0, Decision::Resume, generation)
        .unwrap();
    let joined = gate.stop_scope(&scope).unwrap();
    assert_eq!(joined.future_launches, "not_fenced");
    assert_eq!(joined.launches_after_stop, 0);
    let mut blocked = request("blocked-history", generation);
    blocked.history_available = false;
    gate.dispatch(&scope, &blocked, forbidden).unwrap();
    assert_eq!(
        gate.record_exit(&scope, "blocked-history", ChildExit::Exited),
        Err(Error::Conflict)
    );
    assert_eq!(
        gate.record_exit(&scope, "never-dispatched", ChildExit::Exited),
        Err(Error::Conflict)
    );
    let unknown = Scope {
        participant: "participant-unregistered".to_owned(),
        activity: scope.activity.clone(),
    };
    assert_eq!(
        gate.record_exit(&unknown, "one", ChildExit::Exited),
        Err(Error::UnknownScope)
    );
    assert!(matches!(
        gate.stop_scope(&unknown),
        Err(Error::UnknownScope)
    ));
    assert_eq!(
        gate.record_exit(&scope, "bad\nid", ChildExit::Exited),
        Err(Error::InvalidInput)
    );
    gate.dispatch(&scope, &request("one", generation), || Ok(()))
        .unwrap();

    let stop = gate.control(&scope, "stop", 1, Decision::Stop, 0).unwrap();
    let stopped = gate.stop_scope(&scope).unwrap();
    assert_eq!(stopped.state, stop.state);
    assert_eq!(stopped.future_launches, "fenced");
    assert_eq!(stopped.launches, 1);
    assert_eq!(stopped.launches_after_stop, 0);
    // The child launched before the stop has no observed exit. It may still run.
    assert_eq!((stopped.exits_observed, stopped.exits_unobserved), (0, 1));
    assert_eq!(
        gate.dispatch(&scope, &request("after-stop", generation), forbidden)
            .unwrap()
            .receipt
            .reason,
        "stopped"
    );
    assert_eq!(gate.stop_scope(&scope).unwrap().launches, 1);

    assert_eq!(
        gate.record_exit(&scope, "one", ChildExit::Exited),
        Ok(ChildExit::Exited)
    );
    assert_eq!(
        gate.record_exit(&scope, "one", ChildExit::Exited),
        Ok(ChildExit::Exited)
    );
    assert_eq!(
        gate.record_exit(&scope, "one", ChildExit::KilledAtDeadline),
        Err(Error::Conflict)
    );
    let ended = gate.stop_scope(&scope).unwrap();
    assert_eq!((ended.exits_observed, ended.exits_unobserved), (1, 0));
    // Reading the effect and recording an exit change no decision or readiness.
    assert_eq!(gate.inspect(&scope).unwrap(), stop.state);
    assert_eq!(ChildExit::KilledAtDeadline.code(), "killed_at_deadline");
}

#[test]
fn unconfirmed_and_post_stop_launch_records_are_visible_not_hidden() {
    let (_directory, gate, scope, generation) = fixture();
    gate.control(&scope, "join", 0, Decision::Resume, generation)
        .unwrap();
    gate.dispatch(&scope, &request("uncertain", generation), || {
        Err::<(), _>(ExecutorFailure::Uncertain)
    })
    .unwrap();
    gate.control(&scope, "stop", 1, Decision::Stop, 0).unwrap();
    let effect = gate.stop_scope(&scope).unwrap();
    assert_eq!(effect.unconfirmed_launches, 1);
    assert_eq!(effect.exits_unobserved, 1);
    assert_eq!(effect.launches, 0);
    // An adapter that still holds an uncertain child can record its exit.
    gate.record_exit(&scope, "uncertain", ChildExit::KilledAtDeadline)
        .unwrap();
    assert_eq!(gate.stop_scope(&scope).unwrap().exits_unobserved, 0);

    // A launch record at the stop's revision would be a gate failure. The
    // report counts it from invitation records instead of trusting a receipt.
    let connection = Connection::open(&gate.path).unwrap();
    connection.execute("INSERT INTO invitations(participant,activity,invitation_id,request,generation,revision,status,reason) VALUES(?1,?2,'injected','{}',?3,2,'launched','executor_started')", params![scope.participant, scope.activity, i64::try_from(generation).unwrap()]).unwrap();
    let violated = gate.stop_scope(&scope).unwrap();
    assert_eq!(violated.launches_after_stop, 1);
    assert_eq!(violated.launches, 1);

    connection
        .execute_batch("PRAGMA ignore_check_constraints=ON; UPDATE exits SET exit='invented';")
        .unwrap();
    assert_eq!(
        gate.record_exit(&scope, "uncertain", ChildExit::KilledAtDeadline),
        Err(Error::StateUnavailable)
    );
    // Format 1 state predates exit records and is never migrated in place.
    connection
        .execute_batch("UPDATE metadata SET format=1;")
        .unwrap();
    assert!(matches!(
        Gate::open(&gate.path, "runtime-A", "world-A"),
        Err(Error::StateUnavailable)
    ));
}

#[test]
fn resume_reserves_stop_headroom_and_executor_panic_does_not_brick_stop() {
    let (_directory, gate, scope_a, generation) = fixture();
    let scope_b = Scope {
        participant: "participant-B".to_owned(),
        activity: "open-gathering".to_owned(),
    };
    gate.register_scope(&scope_b).unwrap();
    // Scope A is active (commands = 1, active = 1).
    gate.control(&scope_a, "a-resume", 0, Decision::Resume, generation)
        .unwrap();

    // Fill commands up to 4094 (leaving 2 slots: 1 for A's stop, 1 free).
    // Resuming B would need 1 slot for B's resume + 2 stop slots (A + B) = 4097 > 4096 -> refused!
    let connection = Connection::open(&gate.path).unwrap();
    connection
        .execute_batch("WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<4094) INSERT INTO commands(participant,activity,command_id,request,receipt) SELECT 'participant-B','open-gathering','fill-'||x,'[]','{}' FROM n;")
        .unwrap();
    assert_eq!(
        gate.control(&scope_b, "b-resume", 0, Decision::Resume, generation),
        Err(Error::Capacity)
    );
    // Scope A can still commit Decision::Stop cleanly despite Scope B filling the table!
    let stopped = gate
        .control(&scope_a, "a-stop", 1, Decision::Stop, 0)
        .expect("active scope retains stop headroom");
    assert!(stopped.state.stopped);

    // An executor panic inside `dispatch` must not poison the in-process lock and brick Stop.
    let (_dir2, gate2, scope2, gen2) = fixture();
    gate2
        .control(&scope2, "r1", 0, Decision::Resume, gen2)
        .unwrap();
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = gate2.dispatch(&scope2, &request("panic-inv", gen2), || -> Result<(), _> {
            panic!("simulated adapter executor panic");
        });
    }));
    assert!(panicked.is_err());
    let stop_after_panic = gate2
        .control(&scope2, "stop-after-panic", 1, Decision::Stop, 0)
        .expect("stop still commits after executor panic");
    assert!(stop_after_panic.state.stopped);
}
