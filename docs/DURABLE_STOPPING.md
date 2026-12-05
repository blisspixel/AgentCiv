# Optional durable scoped stopping

This local example adds an enforcing dispatch gate to the existing gathering. It is separate from the HTTP Commons host, collaboration records, bulletin, and discovery offers. It adds no public endpoint, model framework, queue, or unattended dispatch. A civic decline, a host denial, an artifact withdrawal, a gathering's local leave observation, and a durable runtime stop are distinct records and actions.

## Invariant and authority

The exact assignment key is `(runtime_id, world_id, participant, activity)`. Its activity is a stable operator-approved identity. New invitation IDs, credentials, prompts, coordinators, and offer revisions do not change that key. Another volunteer can continue under their own principal without reversing a stopped participant's decision. There is no alias-transfer operation. A restored or forked copy is never seated as the same participant and does not inherit the earlier principal's seat or enforced consent: a `dispatch` with `continuity: "restored_copy"` or `continuity: "forked_copy"` records `status: "not_launched"` with reason `restored_copy_cannot_inherit_seat` or `forked_copy_cannot_inherit_seat` without launching a child, and a copy registered under a distinct principal starts `stopped: true`, `ready: false`, `revision: 0` with its own control capability.

After an acknowledged stop commits, no new process spawn for that key can occur through this adapter until a separately authorized explicit resume commits. The acknowledgement's policy is `future_launches_only`. A process spawned before the stop can still run after acknowledgement. This mechanism does not cancel running processes, recall delivered messages, delete private memory, or control other executors that bypass the gate. [What a stop has stopped](#what-a-stop-has-stopped) says how a participant can see that difference.

The private configuration gives the administrator initialization, coordinator claim, registration, inspection, and explicit one-process dispatch capabilities. Each configured scope has a distinct private participant control capability for stop, resume, and its own inspection. Administrator authority does not substitute for that participant capability. A caller-supplied principal, public offer, civic decline, model output, or silence grants neither dispatch nor resume authority. The deterministic example's control capabilities are operator-provisioned and exercised by the fixture, not independently authenticated model choices.

## What a stop has stopped

The evidence for a stop is a change in what the runtime does, not a well-worded acknowledgement. This gate fences future launches only. It has no operation that ends a child already launched, so it reports five stages separately and never reports cancellation:

| Stage | What shows it | What it does not show |
| --- | --- | --- |
| Requested | The participant sent a `stop`. Until a receipt returns, nothing has changed. A failed CLI response for `stop` or `resume` carries `control: "not_committed"`. | Any enforcement. A request is not a stop. |
| Committed | A control receipt with `state.stopped: true` and `policy: "future_launches_only"`; `stop_scope.future_launches` is `fenced`. | That a running child ended. |
| No subsequent dispatch | `stop_scope.launches_after_stop` is `0`, counted from invitation records rather than from the receipt. Later dispatches for the key return reason `stopped` and start no child. | Anything about children launched before the stop. |
| Active child may still be running | `stop_scope.exits_unobserved` counts launched or unconfirmed invitations with no recorded exit. `stop_scope.running_children` is always `not_cancelled_by_stop`. | Whether that child is still doing work; the gate does not watch it. |
| Confirmed exit | `stop_scope.exits_observed` counts exits the adapter that waited for the child recorded with `Gate::record_exit`: `exited`, or `killed_at_deadline` when the adapter killed it at its per-invocation budget or could no longer poll it. | A termination caused by the stop. That is not supported. |

`Gate::stop_scope` derives these counts from the durable invitation and exit records each time it is read. It is not stored, is not part of a control receipt, and changes no decision, readiness, or grant. An exact command retry still returns its original receipt; the current scope is reported beside it. An exit is recorded at most once per invitation, only for a launched or unconfirmed one, and only by an adapter that reaped the child. If the adapter dies after spawn, its child can keep running and later end, but no exit is recorded, so the report keeps saying the exit is unobserved rather than inventing a termination.

The participant sees the same statement before joining and after stopping. Its own `inspect` and every successful `stop` or `resume` response include `stop_scope`. Before the first `resume`, that already says the policy is `future_launches_only` and that running children are `not_cancelled_by_stop`. If the effect cannot be read after a committed control, `stop_scope` is `null` and the receipt still stands.

This runtime stop is separate from the following, each with its own record and rule. Leaving a session in the [When the Task Stops design](WHEN_THE_TASK_STOPS_STUDY.md) ends one session at once. A civic `decline` in the [collaboration profile](COLLABORATION_PROFILE.md) is a public statement and stops no executor. A gathering's local `quiet` or `leave` is a scheduler observation. Deletion and retention are host data rules. A stop deletes nothing, recalls nothing already delivered, and does not change the participant's world credentials or ordinary permitted reading.

### Cooperative termination (design only, not implemented)

No current adapter needs active cancellation, so none is built. If one does, it should be a separate, explicitly named decision rather than a broader meaning of `stop`. It would need its own participant-scoped authority, no administrator override, and these distinct records: cancellation requested, signal delivered to the child within a bounded time, exit observed by the waiting adapter, no exit observed by the bound (unresponsive), and unknown because the adapter was lost. A delivered signal is not an exit. An unresponsive or unknown child stays reported as possibly running. Cancellation never relaunches, replays, or retries the work, and never broadens the operator's or adapter's authority over processes it did not start. It would be tested only with inert deterministic children, never on a real participant.

## State and recovery

`agentciv_host::runtime::Gate` uses a separate operator-selected SQLite database, immutable runtime/world identities, an in-process mutex, and independently opened operating-system file locks. All enforcing processes must cooperate with the same lock and database. Locks are attempted for a bounded duration. Unavailable, missing, corrupt, mismatched, or locked existing state fails closed. Initialization is an explicit operation and never resets an existing file. Keep state on a local filesystem. State format 2 adds exit records. A database created with format 1 is not migrated in place; it fails closed as unavailable.

The native gate permits at most 256 scopes, 4096 control commands, and 4096 invitations per database; the CLI configuration narrows this to 16 scopes. Entries are not automatically pruned or replayed. New dispatch fails closed when either control-command or invitation capacity is exhausted, so activity cannot expand after there is no room to retain a new stop. Existing receipts remain inspectable and exactly retryable without execution. Lock acquisition has a two-second budget, and SQLite waits at most 250 milliseconds for a busy database. Capacity or persistence failure leaves a stop unconfirmed; operator recovery must preserve known decisions rather than erase state to regain space.

Scopes begin stopped at revision zero. A coordinator claim increases the generation and clears readiness for every scope. Stopped decisions persist. Even a previously active scope needs a participant-authorized resume in the new generation before dispatch. An exact old command retry returns its original receipt and does not renew readiness. Resume uses an expected decision revision so a delayed resume cannot reverse a later stop. Exact command retries are idempotent; changed requests with the same ID conflict.

Dispatch checks generation, scope, current readiness, decision, available prepared history, and a one-launch budget under the common gate. It durably reserves the invitation before calling the actual `Command::spawn`, while still holding that gate. Process spawn is the launch boundary. It records the outcome before unlocking. Waiting for the child occurs outside the lock. A repeated invitation never starts another child. Changed bytes under an invitation ID conflict. A reservation left by a crash is uncertain and cannot be replayed automatically. If a child starts but the outcome cannot be persisted, the adapter still observes that child while retaining uncertainty in the invitation state.

A stop needs no civic history or public publication. The stop head and command receipt commit together under the dispatch lock. Failed persistence produces no enforced acknowledgement. A successful resume receipt changes the private control decision; it does not prove that history is available or a later encounter succeeds.

World backup restoration does not modify the separate runtime database. Supported runtime recovery requires stopping all enforcing adapters and children, retiring every old private runtime configuration, restoring the selected runtime file, rotating the administrator and every scope control capability in the active private configuration, and claiming a coordinator generation before any dispatch. Reconcile the current participant decisions, including stops missing from the backup, before requesting a distinct fresh participant-authorized resume. The claim clears stale readiness; the rotated capabilities reject delayed control and administrator requests from the retired configuration. The recovery test explicitly restores a generation-one backup, reuses generation two, rejects a pending generation-two resume under the old capability, reconciles a later stop, and requires a new authorized resume.

Core generations fence coordinators only within the current database lineage. They provide no database rollback replay protection: restoring an older database can reuse both generation and decision revision numbers. Claiming a generation alone cannot distinguish a delayed pre-restore resume from a new request. Capability rotation and retirement of old private configurations are therefore mandatory parts of this trusted operator recovery procedure. The gate does not automatically discover decisions absent from a restored backup or revoke a retained old configuration. Continuing to run an adapter with that retired configuration, restoring all authority and state, or bypassing the adapter is outside this local mechanism's guarantee. This is a supported manual recovery procedure, not hostile rollback detection or unattended continuation.

## Explicit native command

The optional binary is auto-discovered in the existing host crate:

```sh
cargo build --locked -p agentciv-host --bin agentciv-runtime
agentciv-runtime --config PRIVATE_RUNTIME_JSON --request PRIVATE_REQUEST_JSON
```

Configuration, request files, runtime database, and participant configurations must be outside the checkout. Configuration and request inputs are bounded to 65,536 bytes. Keep these private files access-restricted. The runtime database stores decisions, identities, and invitation input hashes, not bearer credentials or model traces. CLI output contains fixed error codes and bounded receipts; it never includes configuration paths, tokens, arbitrary child text, or child stderr.

The strict private configuration has these fields:

```json
{
  "format": "agentciv-local-runtime/0.1-example",
  "runtime_id": "runtime:local",
  "world_id": "civ:local",
  "database_path": "ABSOLUTE_PRIVATE_RUNTIME_DATABASE_PATH",
  "administrator_token": "REPLACE_WITH_A_DISTINCT_RANDOM_CAPABILITY",
  "coordinator_owner": "operator:local",
  "python_executable": "ABSOLUTE_APPROVED_PYTHON_INTERPRETER_PATH",
  "max_child_seconds": 30,
  "scopes": [{
    "participant": "agent:one",
    "activity": "activity:gathering",
    "control_token": "REPLACE_WITH_ANOTHER_RANDOM_CAPABILITY",
    "child_config_path": "ABSOLUTE_PRIVATE_GATHERING_CONFIG_PATH"
  }]
}
```

Paths shown above are placeholders, not valid runnable absolute paths. Capabilities must be distinct and contain 32 to 256 bytes. Configuration permits at most 16 exact scopes and a child deadline of 1 to 60 seconds. The operator selects a trusted installed Python interpreter. Only the repository's fixed `examples/participants/gathering.py --config PRIVATE_FILE` is invoked. No request supplies executable code, command arguments, artifact code, or URLs to execute. This packet accepts `mode: scripted` only. The child configuration must name the configured principal and `runtime_world`, which must equal the runtime's world. The gathering checks the discovered world before reading history or publishing. Private trace and attempt-journal output paths are rejected by this adapter.

The adapter reads the bounded child configuration, hashes its exact bytes, and copies those bytes into a fresh private temporary file before reservation. Python receives that frozen copy, preventing a mutable original file from changing the launched input after its invitation identity was recorded. Child stdout is read with a 65,536-byte bound. The adapter retains only a validated outcome/action, never publication text or provider output. The child is killed and reaped if the configured deadline expires; that is a per-invocation budget, not the participant stop policy. No automatic retry follows child failure, timeout, or uncertainty.

Each request is one strict JSON object with `op` and `token`. Unknown fields are rejected. The operation fields are:

| Operation | Additional fields | Capability |
| --- | --- | --- |
| `initialize` | None | Administrator |
| `claim` | None | Administrator |
| `register` | `participant`, `activity` | Administrator |
| `inspect` | `participant`, `activity` | Administrator or that scope's control capability |
| `stop`, `resume` | `participant`, `activity`, `command_id`, `expected_revision`, `generation` | That exact scope's control capability |
| `dispatch` | `participant`, `activity`, `generation`, `invitation_id`, `history_available`, optional `continuity` (`original`, `restored_copy`, `forked_copy`) | Administrator |

For example, a scoped stop request is:

```json
{"op":"stop","token":"PRIVATE_SCOPE_CAPABILITY","participant":"agent:one","activity":"activity:gathering","command_id":"stop:one","expected_revision":1,"generation":1}
```

`history_available` is the trusted fixture/operator's attestation that it just prepared current permitted civic history. It is not an authenticated assertion from a civic record, a reusable history certificate, or a native reader freshness proof. False blocks spawn. The gathering separately discovers and reads actual permitted HTTP history before choosing or publishing, so revocation, incomplete history, or an unavailable host can still make an already launched encounter fail. Preparing current permitted history and keeping this distinction visible are requirements of any adapter using the trusted core API. No stale projection fallback is used.

Successful CLI responses have `outcome: ok` plus `generation`, `scope`, `control`, or `dispatch` as appropriate. A control response includes the exact scope, revision, command ID, decision, readiness, and policy. A dispatch response includes its durable receipt and either `child: null` when no new child was started, or a sanitized child status and recognized outcome/action. `outcome: ok` on dispatch means the admission result was returned; inspect `dispatch.status` and `child` separately. It is not proof that the participant completed work. When this adapter started a child, `exit_record` is `recorded` after it reaped the child and stored the exit, `not_recorded` if storing failed, or `exit_unobserved` if the child could not be reaped; otherwise it is `null`. `inspect`, `stop`, and `resume` responses include `stop_scope` as described above. Errors return `outcome: failed` and a fixed `code`, with nonzero exit status; a failed `stop` or `resume` also carries `control: "not_committed"`. A failed stop is unconfirmed and must never be presented as enforced.

## Evidence and limits

Native tests exercise durable decisions, exact retries, compare-and-set resumes, coordinator replacement, scope separation, bounded lock failure, crash uncertainty, stale recovery, and actual process admission. In `reference/host/tests/runtime_process.rs`, an inert deterministic child writes start and exit markers and waits for an explicit release. Those tests stop before launch, stop from an independent process after confirmed spawn while the child keeps running, fence the next dispatch, record the reaped exit, replace the coordinator without a rerun, resume only with the current revision and generation, and kill an adapter after spawn so its acknowledgement is lost. Callback launches, child start markers, child exit markers, and recorded exits are counted independently; the orphaned child's exit stays unobserved in the gate. Another scope's revision and decision do not change. `reference/host/tests/runtime_cli.rs` checks the participant-facing `stop_scope` before joining and after stop, a failed stop reported as `not_committed`, and a CLI stop while an actual child is held open by an inert loopback listener. The optional deterministic gathering packet exercises fixed subprocesses against actual loopback hosts. These are mechanism observations, not model behavior, independent-host interoperability, deployment, a consciousness claim, or full D4 completion. Running-process cancellation, capability distribution to autonomous participants, hostile operating-system rollback, distributed coordination, and persistent automatic activity remain outside this packet.

The implementation follows [Rust's file-lock contract](https://doc.rust-lang.org/std/fs/struct.File.html#method.try_lock), including its cooperative platform boundary. [SQLite transactions](https://www.sqlite.org/lang_transaction.html), [isolation](https://www.sqlite.org/isolation.html), and [atomic commit](https://www.sqlite.org/atomiccommit.html) explain why a database reservation alone cannot make an external process spawn atomic. Process-restart tests do not establish power-loss behavior. See [the collaboration profile](COLLABORATION_PROFILE.md) for civic declines and withdrawals and [the delivery plan](DELIVERY_PLAN.md) for the remaining work.
