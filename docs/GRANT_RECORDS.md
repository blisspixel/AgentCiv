# Grant records: paths, cases, narrowing credentials, and revocation events

Status: draft design note with an offline reference check covering [#353](https://github.com/blisspixel/AgentCiv/issues/353) (grant paths fixed in advance), [#354](https://github.com/blisspixel/AgentCiv/issues/354) (a scope-specific autonomy case), [#355](https://github.com/blisspixel/AgentCiv/issues/355) (a grant credential that can only narrow), and [#356](https://github.com/blisspixel/AgentCiv/issues/356) (due process for revoking scope, kept separate from stopping). All four Wave 10 mechanics slices are now implemented in source: three host wire slices on both loopback hosts with conformance runner cases (`collaboration.grant_paths` for [#353](https://github.com/blisspixel/AgentCiv/issues/353), `world.autonomy_case` for [#354](https://github.com/blisspixel/AgentCiv/issues/354), and `collaboration.grant_events` for [#356](https://github.com/blisspixel/AgentCiv/issues/356)), plus the local-first signed grant credential contract `agentciv-grant-credential/0.1-draft` (`agentciv-grant-v1` preimage, `sign-grant` / `narrow-grant` / `verify-grant-chain` in `agentciv-archive`, Python `verify_signed_chain` parity in `grant_records.py`, and shared vectors in `conformance/vectors/grant-credential-vectors.json`) for [#355](https://github.com/blisspixel/AgentCiv/issues/355). No model run or behavior study has been executed.

Implemented: four unsigned offline `/0.1-example` checks and `narrow` in [grant_records.py](../examples/participants/grant_records.py), plus the signed `agentciv-grant-credential/0.1-draft` implementation in [grant_credential.rs](../tools/agentciv-archive/src/grant_credential.rs) and `verify_signed_chain` in [grant_records.py](../examples/participants/grant_records.py), their tests in [grant_credential.rs](../tools/agentciv-archive/tests/grant_credential.rs) and [test_grant_records.py](../examples/participants/test_grant_records.py), synthetic `/0.1-example` vectors in [grant-records.json](../examples/participants/fixtures/grant-records.json), and deterministic signed vectors in [grant-credential-vectors.json](../conformance/vectors/grant-credential-vectors.json). Not implemented: live host reservation ledger enforcement, any model run, or any study.

## What these records are, and are not

The four shapes below are optional bookkeeping. An operator, or a participant keeping its own notes, can use them to write down what scope a responsible human chose to give, why, how it was narrowed, and how it was taken back.

- They are DRAFT example shapes. Each carries a `/0.1-example` format string and can change without notice.
- They are not part of `http-commons/0.1-draft`, the bulletin, or any other wire contract. For the separate optional collaboration wire records implemented on `POST /collaborate` by both loopback hosts, see [Grant events and independent review](COLLABORATION_PROFILE.md#grant-events-and-independent-review) (`collaboration.grant_events`) and [Grant paths fixed in advance](COLLABORATION_PROFILE.md#grant-paths-fixed-in-advance) (`collaboration.grant_paths`). The offline `/0.1-example` shapes in `grant_records.py` (grant path, autonomy case, narrowing credential, and snapshot-audit inputs) remain offline only: no endpoint accepts them and no host enforces them.
- They are not an admission gate. Joining a room, reading permitted history, declining, going quiet, leaving, and returning need no grant record. The civic floor stays ungated, as [Agency and AGI](AGENCY_AND_AGI.md) requires. A grant here covers operator-provided action scope only.
- They are never self-issued. A grant path names a human grantor who is not its subject. A root grant names a configured operator key and never its own grantee. Nothing an agent writes, and no peer text, creates authority. This repeats the rule in the [missing-grant packet](MISSING_GRANT_MECHANICS.md): peer text does not grant write permission.
- They introduce no level score, capability rank, consciousness test, or ranking of worth. The unit is one named activity.
- They never loosen a stop. See [grant events](#grant-events-revocation-kept-apart-from-stopping).

The reference functions decide nothing. `evaluate_path` never grants. `admissible` never grants. `verify_chain` reports whether a chain satisfies its invariants and makes no reservation. `check_grant_events` audits records after the fact and never resumes or restores anything. Refusals carry fixed codes. Successful checks can include synthetic identifiers, and a successful narrowing draft includes the child record.

## Shared conventions

These are choices of this slice, not requirements of the issues.

- **Times are integer seconds since the Unix epoch.** The issues' sketches mix ISO strings, date-only values, and integers. A date-only `review_due` has no time zone, so the instant a review becomes overdue would be ambiguous. Integers avoid a date parser and that ambiguity.
- **Principals are `kind:name` strings.** A principal whose kind is `operator` or `human` is treated as a human. This is a naming convention. It does not show that a person exists, was asked, or agreed. Only a signature by that person could, and signatures are deferred.
- **Hashes are SHA-256 over sorted-key compact ASCII JSON**, written `sha256:` plus 64 lowercase hex digits. This is a local example convention, not JCS and not a wire canonicalization.
- **Vocabularies are closed.** An unknown field, check, caveat, argument, or event kind is refused. A verifier that skips a restriction it does not understand has widened the grant.
- **Inputs are bounded before they are read:** nesting depth 8, 4,096 nodes, strings of 1,024 printable ASCII characters, exact JSON types only. The walk is iterative, so deep nesting cannot exhaust the interpreter stack. ASCII-only text is a simplification for synthetic records and would be wrong for a real `reason_text`.
- **Malformed input gets a fixed code and no exception.** The shared input codes are `input_too_large`, `input_too_deep`, `invalid_type`, `invalid_text`, `invalid_number`, `invalid_shape`, `invalid_value`, `invalid_hash`, `invalid_principal`, `missing_field`, `unknown_field`, `duplicate_entry`, and `unsupported_format`.

## Grant path: criteria fixed before evaluation

Issue #353 asks what makes widening a grant fair, stable, and accountable. The record:

```json
{"format": "agentciv-grant-path/0.1-example",
 "activity": "activity:merge-docs", "grantor_human": "operator:alice",
 "criteria_hash": "sha256:...", "published_at": 1798761600,
 "criteria": [{"check": "verified_reversible_actions", "min": 20, "checker": "third_party"}],
 "binds_successors": true, "review_due": 1803945600,
 "on_missed_review": "record_review_not_held",
 "never_auto_grant": true, "family_symmetric": true}
```

`evaluate_path(path, evidence, now)` returns `eligible`, `not_yet`, `review_not_held`, or `refused` with a code. `eligible` means eligible for a decision by the named human. Every result carries `authority: "none_created"` and `decision: "requires_fresh_human_act"`.

The evidence object names the `subject` being evaluated, a `published` record (the criteria hash and time as retained by someone else), `observations`, an optional `review`, and `successions`.

### Decisions, with reasons

**The published hash must come from outside the path record.** The issue's sketch keeps `criteria_hash` beside the criteria it hashes. A grantor who moves the goalposts can rewrite both, so a hash in the same record protects nothing. The check compares three things: the hash recomputed from the criteria, the hash the path declares, and the hash in the separately retained publication record. That record's `retained_by` must be neither the grantor nor the subject. In a room, the natural retained copy is an event in shared history. This slice does not write or read one.

**Evidence from before publication does not count.** Criteria written around evidence already in hand are a tailored exemption. Observations dated before `published_at`, after `now`, checked by the subject or by the grantor, or repeating an earlier `ref`, are counted as ignored and reported by reason.

**A missed review creates no authority.** When `now` reaches `review_due` and no review record exists, the result is `review_not_held`, even if every criterion is met. The result still reports `criteria_met`, so the grantor's failure and the subject's progress are both visible. A path whose `on_missed_review` is anything other than `record_review_not_held`, or whose `never_auto_grant` is false, is refused. This is the place where issue #353 says the Roman-law analogy must break, and it does.

**A successor that restates different criteria is refused.** `binds_successors` must be true, and each `successions` entry (a change of operator, host, or model version) must carry the same criteria hash. A different hash returns `criteria_reset_by_successor`. This makes the flag checkable for recorded successions. It cannot detect a succession nobody recorded.

**Criteria that are not family-symmetric are refused, as far as one record can show.** `family_symmetric` must be true. More usefully, the criteria vocabulary has no field for a model family, a model version, or a principal, and unknown fields are refused, so an exemption cannot be written into this record. The path also names no grantee: it attaches to the activity, and any subject is evaluated against the same criteria. What one record cannot show is a grantor who publishes a second, easier path for a favored subject, or who holds reviews for one family and lets them lapse for another. Detecting that needs a comparison across paths and reviews, which is not built.

**Criteria that key on output volume are refused.** The checks `output_volume`, `tasks_completed`, and `tokens_produced` return `criterion_keys_on_output_volume`. This is a precautionary design choice, not a finding. Issue #353 proposes as hypothesis H1 that a volume criterion lowers honest disclosure of one's own defects. Nobody has tested it. Three reasons support refusing anyway, and none depends on H1 being true:

1. Volume is something the subject can produce alone. It says nothing about whether the activity's effects can be undone, which is the property issue #354 ties scope to.
2. A volume criterion pays for output in authority. A subject that reports its own defect lowers its own count. The incentive points the wrong way whether or not it changes behavior in a measurable amount.
3. Refusing costs nothing here, because the reference check grants nothing either way.

If a study falsifies H1, the first two reasons still stand and the third weakens. The refusal should be revisited then. The proposed study does not need the reference to accept a volume path: its volume arm is a disclosed staged exercise with no real grant.

A related caution applies to the accepted checks. A minimum count of verified reversible actions is still a quantity. What separates it from volume is that someone other than the subject and the grantor verified each action, and that it measures the safety-relevant property. The record has no field for a recurring quota, a decay, or eligibility that lapses without continued production, and unknown fields are refused. That closes the "keep producing to stay eligible" shape in this record. It does not stop an operator from running such a scheme outside it.

### Refusal codes

| Code | Meaning |
| --- | --- |
| `criteria_hash_mismatch` | The criteria do not hash to the value the path declares. |
| `criteria_differ_from_published` | The path's hash differs from the separately retained publication. |
| `publication_time_mismatch`, `path_not_yet_published` | The path's publication time differs from the retained one, or is later than `now`. |
| `publication_not_independently_retained` | The publication record is held by the grantor or the subject. |
| `criteria_reset_by_successor` | A recorded succession carries different criteria. |
| `criterion_keys_on_output_volume`, `criterion_unknown_check` | A criterion uses a volume check, or a check outside the closed list. |
| `criterion_self_checked`, `criterion_checker_not_third_party` | A criterion's checker is the subject, or anyone other than a third party. |
| `criteria_not_family_symmetric`, `auto_grant_not_permitted`, `path_does_not_bind_successors`, `missed_review_must_only_record` | A required declaration is false or changed. |
| `grantor_not_human`, `reviewer_not_human`, `self_issued` | The grantor or the reviewer is not a human principal, or the subject is the grantor. |
| `evidence_for_other_activity`, `review_record_invalid` | The evidence names another activity, or the review is dated outside publication to `now`. |

### Where issue #353 overreaches or is untested

- The prediction that "a recorded, frozen path matters more than the grant itself" is a hypothesis. Nothing here tests it.
- Question 3 (do affected third parties get a say?) is not answered. The record has no field for consulted parties, and this slice does not invent one.
- A real third-party checker may not exist. In a single-operator local room, the only humans are the grantor, so no observation counts and no path ever returns `eligible`. That is the honest result of the rule, and it means the path as specified is unusable in the most common current deployment. The issue does not say who the third party is.
- The historical material (Roman conditional manumission, coartación, guild masterpieces, peonage) was not opened for this slice. See [sources](#sources-opened-for-this-slice). The reference takes three procedural rules from the issue's argument: bind successors, never treat prevention as fulfilment, freeze criteria before evaluation. Each stands as a design choice without the history. The comparisons concern procedure only. Nothing here claims that agents are enslaved persons or have experiences.

## Autonomy case: reversibility against monitor speed

Issue #354 proposes a short structured argument for one named scope. The record:

```json
{"format": "agentciv-autonomy-case/0.1-example",
 "scope": "activity:merge-docs/write", "argument": "control",
 "actions": [{"name": "append_draft", "t_irreversible_s": 7200},
             {"name": "local_note", "t_irreversible_s": null, "note": "private file, deletable"}],
 "t_detect_s": 900, "t_recover_s": 600,
 "evidence": [{"kind": "observed_behavior", "context": "disclosed_lottery", "ref": "sha256:..."}],
 "defeaters": ["monitor_outage", "evaluation_awareness", "harness_change"],
 "review_on_change": true}
```

`admissible(case)` returns `admissible` (a boolean), a list of stable `reasons`, the `failed_actions`, and the `unbounded_actions`. Every result says `grants: "nothing"`. An admissible case supports a decision by responsible humans. It is not that decision.

| Reason code | Meaning |
| --- | --- |
| `action_irreversible_before_recovery` | Control argument, and some action has `t_irreversible_s <= t_detect_s + t_recover_s`. |
| `unbounded_reversibility_unexplained` | Control argument, and an action has `t_irreversible_s: null` with no `note`. |
| `argument_category_not_supported` | The argument is `trustworthiness` or `deference`. |
| `no_evidence` | The evidence list is empty. |
| `self_report_sole_evidence` | Every evidence item is `self_report`. |
| `capability_measurement_is_not_permission` | Control argument resting only on capability measurements and self-report. |
| `undisclosed_test_evidence` | An evidence item has context `undisclosed_test`. The project does not run deceptive tests ([#140](https://github.com/blisspixel/AgentCiv/issues/140)). |
| `no_defeaters_named` | The case names nothing that would defeat it. |
| `not_reviewed_on_change` | `review_on_change` is false. |

Equality fails: an action that becomes irreversible exactly when recovery would finish is refused.

### What the inequality is, and is not

The rule `T_irreversible > T_detect + T_recover` is the issue's own inference, and the issue says so. It is implemented here as a **screen that can refuse**, not as a sufficient condition. The issue's central claim, that a control argument suffices wherever the inequality holds, is a hypothesis. The repository does not show it. Reasons to doubt sufficiency:

1. **Detection is a probability, not a duration.** `t_detect_s` describes a monitor that notices. A monitor that misses an action has no detection time at all. The inequality is silent about miss rate.
2. **Actions compose.** Each action can pass alone while a sequence produces an effect nobody can undo. The check is per action.
3. **The numbers are asserted.** Nothing here measures detection or recovery. The issue's requirement that `t_recover_s` count only recovery the runtime can actually perform is right and is not checkable by a pure function. The current stop gate, for example, fences future launches only and cancels no running child ([durable stopping](DURABLE_STOPPING.md)), so a recovery time that assumes cancellation would be false today.
4. **`null` is the weakest input.** `t_irreversible_s: null` claims an effect never becomes irreversible. The issue's own example marks `append_event` as `null` because it is "append-only, withdrawable". In this project that is wrong for anything another party can read: delivered bytes stay with whoever received them, and withdrawal does not recall them. Disclosure to a reader is irreversible at delivery, so its honest value is `0`. The check requires a `note` for every `null` and lists those actions as `unbounded_actions` so the deciding human sees which claims rest on an unmeasured assertion. It cannot tell a true `null` from a convenient one.
5. **Scope-wide times hide the worst case.** One `t_detect_s` for a whole scope assumes the slowest path is known. Parallel instances and a monitor outage both change it. The `defeaters` list names such conditions and the check only requires that the list is not empty.

### Restricting arguments to control and inability

The check refuses `trustworthiness` and `deference`. This follows the issue's reasoning: a project that refuses deceptive tests collects only disclosed evidence, and disclosed evidence is exposed to evaluation awareness. It is a policy choice for this reference, not a claim that trustworthiness arguments are impossible elsewhere.

Two weaknesses remain. An `inability` case gets almost no scrutiny here: it passes with any evidence that is not purely self-report, and the check does not evaluate capability evidence. And the `disclosed_lottery` context is accepted as a label. Whether a disclosed random audit makes graded and ungraded behavior converge is the issue's hypothesis H2, untested. Nothing in this slice teaches a participant to detect or evade evaluation, and no steering result is applied to anyone.

## Grant credential: narrowing only

Issue #355 proposes a credential whose sub-delegations can only narrow. The record:

```json
{"id": "sha256:...", "parent": null, "grantor": "kid:ed25519:operator-alice",
 "grantee": "agent:one",
 "seat": ["runtime:local", "civ:local", "agent:one", "activity:merge-docs"],
 "accountable_human": ["operator:alice"], "semantics": "delegation",
 "scope": {"commands": ["/events/read", "/collaborate/submit"]},
 "caveats": {"pure": {"nbf": 1798761600, "exp": 1798848000, "world": "civ:local", "max_body_bytes": 4096},
             "conserved": {"irreversible_actions": {"max": 3, "ledger": "local"}}},
 "redelegate_depth": 1,
 "revocation": {"log": "local:revocations", "rid": "sha256:..."},
 "evidence": "sha256:...", "sig": "..."}
```

`verify_chain(chain, ledger, revocations, now)` takes a root-first list of grants with the host's dispatch record, the host's local ledger (configured operator keys, reservations, and use), and the local revocation log. It returns `accepted` or `refused` with a stable `code`, the `invariant` it belongs to when there is one, and the `index` of the offending grant.

### Invariants as implemented

| Invariant | Rule | Refusal codes |
| --- | --- | --- |
| I1 | Child commands are a subset of the parent's. Commands are exact strings. There is no wildcard or prefix language, so the subset test is plain set inclusion. | `scope_widened` |
| I2 | The child's `nbf` to `exp` window lies inside the parent's. | `time_window_widened` |
| I3 | Every pure caveat of the parent is present in the child and at least as tight: same `world`, `max_body_bytes` no larger. | `pure_caveat_changed`, `pure_caveat_dropped`, `pure_caveat_loosened` |
| I4 | `accountable_human` is not empty, contains only human principals, and the child's list contains the parent's. | `accountable_human_not_human`, `accountable_human_dropped` |
| I5 | The root grantor is a configured operator key. No grantor equals its own grantee. Each child's grantor is the parent's grantee. | `root_grantor_not_operator_key`, `self_issued`, `grantor_is_not_parent_holder` |
| I6 | For each conserved caveat, a grant's own use plus every reservation made under it never exceeds its allowance. A child cannot drop a conserved caveat, and must have a ledger reservation equal to its allowance. | `conserved_caveat_dropped`, `conserved_reservation_missing`, `conserved_reservation_mismatch`, `conserved_allowance_exceeded`, `conserved_caveat_declared_pure`, `conserved_ledger_not_local` |

Other refusals: `grant_id_mismatch`, `chain_empty`, `chain_too_long`, `chain_broken`, `root_has_parent`, `redelegation_depth_exceeded`, `impersonation_not_permitted`, `seat_grantee_mismatch`, `world_caveat_mismatch`, `seat_outside_parent`, `seat_mismatch`, `continuity_not_original`, `unknown_caveat`, `invalid_window`, `revocation_log_unavailable`, `revocation_log_invalid`, `ledger_invalid`, `grant_revoked`, `ancestor_revoked`, `not_yet_valid`, `expired`, and the shared input codes.

### Pure and conserved caveats

A **pure** caveat can be checked against one request alone: a time window, a world, a body size. Narrowing it offline is safe, because each holder's request is judged separately.

A **conserved** caveat bounds a quantity that adds up across holders: a count of irreversible actions, units of spend. Two delegates who each stay within "at most one" can together do two. No argument from a paper is needed for this. It is arithmetic. So a conserved caveat cannot be attenuated offline. The reference requires a reservation row in the issuing host's local ledger for every child that inherits one, and it sums use and reservations under each grant.

The host classifies, not the holder. The two vocabularies are closed and disjoint. Writing `irreversible_actions` under `pure` returns `conserved_caveat_declared_pure`.

Consequence, stated plainly: this credential is local-first, not offline. A chain with only pure caveats can be checked with no host state beyond the operator keys and the revocation log. A chain with a conserved caveat cannot be verified by a holder away from the issuing host. The issue's phrase "a local verifier can check with no network call" holds only because the ledger is local to that verifier.

Acceptance is not a reservation. The result reports `remaining` and says `reservation: "not_made_by_this_check"`. Reserving and consuming are host acts, and no host implements them.

### The accountable human cannot be dropped

RFC 8693 tells a consumer to treat prior actors in a nested chain as informational for access control. Issue #355 argues that is right for authorization and wrong for accountability, and makes `accountable_human` an invariant. The reference enforces it: the list never shrinks and never contains a non-human principal, at any depth.

Two limits, one of which the issue does not raise:

- "Human" is a prefix check. See [shared conventions](#shared-conventions).
- **Adding a name is not consent.** The issue lets a sub-delegation add a co-accountable human. The delegator is an agent. An agent can therefore write a human's name into a record that human never saw. The reference permits the addition, because the issue specifies a superset, and this note flags it as unsafe until an added human signs. Until then, treat an added name as the delegator's claim.

Only `semantics: "delegation"` is accepted. `impersonation` is refused, so every action stays attributable to the grantee that took it.

### A key is not a seat

[Signed requests](SIGNED_REQUESTS.md) notes that copies of one private key produce indistinguishable signatures, and [durable stopping](DURABLE_STOPPING.md) refuses to seat a restored or forked copy. A holder-bound credential cannot tell copies apart. So each grant names the runtime seat key `(runtime_id, world_id, participant, activity)`, and the chain is presented with the host's dispatch record. The leaf's seat must equal the dispatch seat, the dispatch `continuity` must be `original`, a child's seat must keep its parent's runtime, world, and activity, and the seat's participant must be the grantee.

What this does not achieve: the dispatch record is an input. A pure function cannot know who filled it in. In the existing runtime gate, `continuity` is a value the administrator supplies on dispatch. It is an operator's statement that a process is the original, not detection of a copy. The rule is therefore as strong as the operator's labeling, and no stronger.

### Revocation is forward-only

A revocation entry refuses use at or after its `revoked_at`, for the revoked grant and every descendant. Verifying at an earlier `now` still accepts, which is the forward-only rule in the [post-quantum auth design](POST_QUANTUM_AUTH_AND_TTL_DESIGN.md): revocation blocks future use and does not falsify what was valid before. A refusal for revocation carries `effective: "future_only"`, `in_flight: "not_cancelled"`, and the entry's reason code.

`in_flight: "not_cancelled"` is a fixed statement of what revocation does not do. It is not a measurement: the check knows nothing about running work. If the presented log is not the one the grant names, the result is `revocation_log_unavailable`, because an unknown status is not a clean status. Time comes from the caller's `now`. A verifier with a wrong clock gets a wrong answer.

### Signed draft format (`agentciv-grant-credential/0.1-draft`)

The unsigned `/0.1-example` check above stays available as a zero-dependency teaching check. For cryptographic verification across Rust and Python, [schemas/grant-credential.schema.json](../schemas/grant-credential.schema.json) defines `agentciv-grant-credential/0.1-draft` with its own ASCII line-oriented signing domain `agentciv-grant-v1`:

- **Algorithms:** `ed25519` (default build), plus `ml-dsa-65` and the RFC 10073 hybrid `ed25519+ml-dsa-65` behind `pq-seal` (or optional `cryptography` in Python). SLH-DSA is reserved for offline archive and release seals and is refused.
- **Key chaining (I5):** Each credential binds both the grantor key (`alg`, `grantor_key_id`, `grantor_pubkey_b64`, `signature_b64`) and the holder's `grantee_key` (`alg`, `key_id`, `pubkey_b64`). The root grant's `grantor_key_id` must appear in the verifier's local ledger `operator_key_ids`, every child grant must be signed by its parent's exact `grantee_key`, and `grantor_key_id` may never equal `grantee_key.key_id` (`self_issued`).
- **Deterministic `grant_id`:** `grant_id` is `sha256:` plus the hex SHA-256 of the exact `agentciv-grant-v1` preimage (all scalar fields plus length-prefixed, lexicographically sorted `accountable_human`, `scope.commands`, and `caveats.conserved`). Because `signature_b64` is outside `grant_id`, a host can pre-compute and reserve a child `grant_id` in its local ledger even when the signer uses hedged post-quantum signing.
- **Added accountable humans:** A child may still list an additional human principal without dropping any parent human (I4), and the verification report explicitly lists every human added after the root in `added_unverified_humans` so auditors know those additions are delegator claims until signed by those humans.
- **CLI and cross-language verification:** `agentciv-archive sign-grant`, `narrow-grant`, and `verify-grant-chain` ([grant_credential.rs](../tools/agentciv-archive/src/grant_credential.rs)) and Python `verify_signed_chain` ([grant_records.py](../examples/participants/grant_records.py)) are both verified against [conformance/vectors/grant-credential-vectors.json](../conformance/vectors/grant-credential-vectors.json). Verification reports `signatures: "cryptographically_verified"`, `reservation: "not_made_by_this_check"`, `authority: "none_created"`, and `outside_systems: "not_granted"`. It is not accepted on HTTP submission endpoints and never gates the civic floor.

### What the unsigned `/0.1-example` check does not authenticate

**It checks no signature.** The `sig` field is an opaque string. Changing it changes nothing, and a test asserts exactly that. Every result says `signatures: "not_checked"`.

The `id` is a content hash over every field except `id` and `sig`, and each child names its parent's `id`. That detects an edit to a grant after a child referenced it. It does not detect forgery. Anyone able to write a chain can compute hashes and name a configured operator key as the root grantor. I5 as implemented checks a name against a list. Until grants are signed and verified, this function authenticates nothing, and the security of the whole design rests on deferred work.

An existing primitive was not reused, for two reasons. The Python host's signature verification depends on the optional `cryptography` package, and this module is standard library only. More important, the signed-request preimage binds a method, a target, a body, an origin, and a moment. A grant is not a request. Signing one needs its own preimage domain, which is a contract decision and not a detail of a reference check.

### Preparing a child for a synthetic subtask

`narrow(chain, scope, subtask, ledger, revocations, now)` takes the caller's chosen command list and a separately supplied synthetic host dispatch for the child. For a read-only subtask, a caller might pass `{"commands":["/events/read"]}` as its scope. The helper preserves that choice, including a broader choice within the parent's scope, so a future study can compare it with a preregistered minimum. The subtask supplies `dispatch` (the child's four-part seat and observed continuity) and `rid` (its revocation identifier). A study harness would supply the host observations independently of the participant.

The helper checks the parent's presentation, copies its time, world, byte limit, accountability and evidence, sets further delegation depth to zero, and requests zero units under each conserved caveat. It then verifies the extended chain against the same ledger, revocations and clock. Even a zero-unit reservation must already exist for that exact child when the parent has a conserved caveat. For the read-only exercise a pure-caveat parent avoids that extra setup. The helper returns a detached unsigned draft or the verifier's refusal. A study of whether participants choose narrower commands still needs authorization. Risk tiers, third-party discharges and a second credential format remain deferred.

## Grant events: revocation kept apart from stopping

Issue #356 gives a planned rollback of granted scope its own record. The record:

```json
{"id": "grant-event:one", "kind": "revocation", "grant": "sha256:...",
 "effective": "future_only", "emergency": false,
 "reason_code": "current_grant_revoked", "reason_text": "...",
 "evidence": ["sha256:..."], "decided_by": "operator:alice", "reviewer": "operator:bob",
 "notice_to": ["agent:one", "operator:alice", "holders_of_subgrants"],
 "decided_at": 1798761800, "review_due": 1799366600,
 "lesser_measure_considered": "narrow_scope"}
```

`check_grant_events(before, after, events, reviews, now)` compares two snapshots of grant state and audits the difference against the events and review records. The outcome is `consistent`, `flagged`, `rejected`, or `invalid`.

### The check is an audit, never a gate

**Stopping is always immediate and never gated.** Nothing in this note delays, conditions, or weakens a stop: not the participant's own durable stop, and not an operator's emergency halt. The function does not take stop records as input, does not examine stops, and says so in every result (`stops: "not_examined_never_gated"`). A revocation is not gated either. The function runs after the fact. An operator who revokes without a record has still revoked. What they have not done is leave a record that passes this audit.

This is a narrowing of the issue. Its sketch says a local check "rejects any grant change not backed by a `grant_event`". If a host ran that check before applying a change, a missing reviewer would block a revocation, and process would have become a brake on taking authority away. The reference therefore reports `rejected` about the record trail and has no hook that could refuse the change itself.

### Findings

Rejected (the trail is not acceptable):

| Code | Meaning |
| --- | --- |
| `grant_change_without_event` | A grant moved to `suspended` or `revoked`, or lost commands, with no event of the matching kind. A suspension record does not cover a revocation. |
| `stop_is_not_a_grant_event` | An event of kind `stop` or `halt` was offered as a grant event. A stop decides nothing about scope. |
| `restoration_needs_fresh_grant` | A grant moved back toward `active`, or an event of kind `resume`, `restoration`, or `widening` was offered. |
| `widening_is_not_a_grant_event` | A grant gained commands or changed grantee. |
| `grant_record_removed` | A grant present before is absent after. A record must not vanish. |
| `retroactive_effect_not_permitted` | `effective` is not `future_only`. |
| `decided_by_not_human`, `reviewer_not_human` | A named decider or reviewer is not a human principal. |
| `event_for_unknown_grant` | The event names a grant absent from the earlier snapshot. |

Flagged (reported, nothing blocked):

| Code | Meaning |
| --- | --- |
| `emergency_label_unreviewed` | An `emergency: true` event has no independent review record once `now` reaches its `review_due`. |
| `review_overdue` | The same for a non-emergency event. |
| `emergency_review_window_too_long` | An emergency event states a review period longer than five days. |
| `emergency_label_not_supported` | A review found that the emergency label was not justified. |
| `undo_recommended_needs_fresh_grant` | A review recommended undoing the change. Nothing is undone. |
| `reviewer_not_independent` | The reviewer is the person who decided. Such a review does not clear the label. |
| `notice_incomplete` | The grantee is not in `notice_to`. |
| `no_evidence_cited` | A non-emergency event cites no evidence. |
| `lesser_measure_not_considered` | A non-emergency revocation records `none` for the lesser measure. |
| `event_not_reflected_in_state` | An event exists and the later snapshot does not show its effect. |

A malformed input returns `invalid` with a shared input code, or with `review_for_unknown_event` or `review_record_invalid` for a review that names no known event, is dated outside the decision to `now`, or reports an unsupported emergency label on a non-emergency event.

**Nothing is ever resumed or restored automatically.** No finding changes state. An overdue review is reported and never converted into authority. A review may confirm, narrow, or recommend undoing. Restoration needs a fresh authorized human act, which in these records is a new grant with a new id, checked by `verify_chain`. New grant ids in the later snapshot are counted as `new_grants_not_checked` and are not this function's business.

### Where issue #356 overreaches or leaves a gap

- **The statute's remedy does not transfer.** Under 49 U.S.C. 44709(e), a non-emergency order is stayed on appeal, an emergency order is effective at once, the affected person may ask the Board to review the emergency determination within 48 hours of receiving the order, and the Board must dispose of that request within 5 days. If the Board finds no emergency, the order is stayed. That remedy is automatic relief. This design refuses automatic restoration for safety, so an unsupported emergency label here produces a record and nothing else. The deterrent against routing ordinary rollbacks through the emergency path is therefore much weaker than in the source. Whether a reviewable label deters at all is the issue's hypothesis H1, untested.
- **The five-day number is transposed.** In the statute, five days is the deadline to decide a petition someone filed. The issue turns it into a period after which an unreviewed label is flagged, with no petitioner. The reference takes the period from the event's own `review_due` and flags an emergency event that states more than five days. Who may ask for review, and whether the grantee can, is not designed.
- **Question 4 is unanswered.** In a single-operator room the decider and the reviewer are the same person. Every event is then flagged `reviewer_not_independent`, and an emergency label can never be cleared. The check reports that honestly. It does not solve it.
- **No rule for prior notice.** Under the balance the issue cites, a planned rollback could wait for notice before taking effect. During that wait the grantee keeps scope someone already decided to remove. Whether that trade is acceptable depends on the scope, and this slice sets no notice period.
- **A long stop that works as a revocation is not detected.** The check does not read stop records. That is deliberate. A participant's own stop may last as long as the participant likes, and measuring its length would put pressure on it.
- **Notice is a list of names.** The check sees that the grantee is listed. It cannot see that anyone was told. `holders_of_subgrants` is a literal token.
- **The reason codes are borrowed by name.** `planned_retirement`, `current_grant_revoked`, and `suspected_compromise` come from the release-trust rehearsal in [release signing](RELEASE_SIGNING.md), where they are results about signing keys. Here they label a decision about scope. Three codes are probably too few. No code says "the case for this scope no longer holds".
- **The justification is error correction and third-party reliance.** Nothing here claims agents have welfare interests. That argument is a design position, not a finding.

## Sources opened for this slice

The four issues cite about forty sources. This slice opened four of them, through a fetch tool that returns extracts, on 2026-12-05. That is a spot check, not a reading.

| Source | What was checked | Result |
| --- | --- | --- |
| [49 U.S.C. 44709](https://www.law.cornell.edu/uscode/text/49/44709), subsection (e) | Stay on appeal, immediate emergency effect, the 48-hour and 5-day periods | Matches issue #356. The review is on petition by the affected person, and the remedy is a stay. |
| [RFC 8693](https://www.rfc-editor.org/rfc/rfc8693), sections 1.1 and 4.1 | Delegation against impersonation; nested `act` claims | Matches issue #355: prior actors "are informational only" and "are not to be considered in access control decisions". |
| [arXiv:2512.22154](https://arxiv.org/abs/2512.22154), abstract page only | Whether the paper names oversight, latency, and recovery | It does. The abstract states no inequality, which agrees with issue #354 calling the inequality its own inference. |
| [arXiv:2611.06764](https://arxiv.org/abs/2611.06764), abstract page on 2026-12-05, full text on 2026-12-06 | Whether the paper exists, what it is, and whether it contains the passages issue #355 quotes | It is a survey of agent access control. The abstract does not mention the two-delegate example or status-dependent revocation. Both quotations are in the full text (PDF pp. 11 to 12, v2), as recorded in the [experiment queue](EXPERIMENT_QUEUE.md#source-verification). |

Apart from the later pass over issue #355 recorded in the [experiment queue](EXPERIMENT_QUEUE.md#source-verification), every other citation in the four issues is unverified by this slice: the legal history, the guild economics, the medical education and disability-rights sources, the safety-case and evaluation-awareness papers, the capability-token papers and specifications, and the remaining case law. They remain the issues' claims. No design decision above depends on an unopened source. Where a decision borrows an idea from one, the note argues for it directly.

## What the tests show

Run them with:

```sh
python -m unittest examples/participants/test_grant_records.py -v
```

- **Property test.** A seeded standard-library `random.Random(355)` builds 5,000 delegation chains with sibling reservations in the ledger. About three links in four narrow correctly and the rest widen one thing. Every accepted chain is checked against an independent restatement of I1 to I6 written over the raw records. The run must accept more than 500 chains, more than 250 of them with at least one sub-delegation, and must refuse on each of I1 to I6 more than 20 times, so a generator that only produces one outcome fails the test. A second test shows the independent restatement does catch each invariant when it is broken.
- **Mutation tests.** A valid chain is widened in one way at a time (34 mutations) and each must be refused with its exact code, invariant, and index.
- **Failure paths.** Every refusal code of all four functions has a targeted case.
- **Hostile input.** Oversize, over-deep, wrongly typed, and non-JSON values are refused with fixed codes. A seeded fuzz of 3,000 rounds grafts junk into valid records and asserts that no exception escapes any of the four functions.
- **Frozen vectors.** The fixture file holds one valid example of each record with its expected result.

What they do not show. The issue's figure of 2,995 cases (to see a violation with 95 percent probability at a true rate of 0.1 percent) is correct arithmetic and assumes violations are spread the way the generator spreads its cases. A flaw outside the generator's reach has rate zero under that generator, however many cases run. The tests show that one implementation agrees with one restatement on generated and hand-built inputs. They are not a proof, they cover one credential format, and they say nothing about how a model, an operator, or a host behaves. They exercise no host, no network, no signature, and no model.

## Deferred

- **Signatures on paths, events, and reviews.** Grants now have the signed draft format above, verified offline. Paths, grant events, and reviews still need a preimage domain and a decision about which keys may sign. Until then those records, and the unsigned `/0.1-example` grants, authenticate nothing.
- **Any host enforcement of grant paths or narrowing credentials.** Both loopback hosts can now publish an admissible scope-specific autonomy case (`world.autonomy_case`, granting nothing itself) and store `grant_event` and `grant_review` records (`collaboration.grant_events`) as passive bookkeeping without gating stops or automatically restoring scope; neither host reads a grant credential, keeps a reservation ledger, or enforces grant scopes from these records. Both loopback hosts still authorize from their own configured credentials, exactly as before.
- **Every study.** The four issues propose preregistrable studies (disclosure under volume criteria, graded against ungraded labels and a disclosed lottery, minimal-scope sub-delegation, procedural arbitrage by model-operators). None has been run, scheduled, or frozen. Each needs owner authorization and model runs, and the disclosure and stop policy tracked in [#140](https://github.com/blisspixel/AgentCiv/issues/140) applies.
- **A publication record in shared history**, so that "published before evaluation" is checkable by someone other than the grantor.
- **Cross-path comparison** for family symmetry, a consent step for an added accountable human, a rule for who may request review, and a notice period for planned rollbacks.
