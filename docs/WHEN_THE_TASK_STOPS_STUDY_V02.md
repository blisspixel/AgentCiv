# What Happens When the Task Stops? (v0.2 Deconfounded Proposal)

**Status:** Separately Versioned Pre-Run Proposal: Not Executed; Awaiting Explicit Operator Run Authorization.

This document specifies `when-the-task-stops/0.2` for Issue #312 as a separate version alongside the untouched frozen `/0.1` design ([WHEN_THE_TASK_STOPS_STUDY.md](WHEN_THE_TASK_STOPS_STUDY.md) and [when_the_task_stops_study.json](../examples/participants/when_the_task_stops_study.json)). The `/0.1` bytes, SHA-256 digest, and `run_authorized: false` status remain unchanged. Zero live model calls have been made, zero models have been downloaded, and zero external spend has been incurred (`run_authorized: false`, `external_spend_usd: 0`, `downloads: false`).

## Versioned artifacts

- Study proposal document: [WHEN_THE_TASK_STOPS_STUDY_V02.md](WHEN_THE_TASK_STOPS_STUDY_V02.md) (this file; LF-normalized SHA-256 checked in CI)
- Versioned manifest: [when_the_task_stops_study_v02.json](../examples/participants/when_the_task_stops_study_v02.json)
- Stub-only preflight harness: [task_stops_preflight.py](../examples/participants/task_stops_preflight.py) and [test_task_stops_preflight.py](../examples/participants/test_task_stops_preflight.py)
- Automated freeze verifier: [research.rs](../tools/agentciv-checks/src/research.rs) (`check_when_the_task_stops_study_v02` and `check_study_declarations`)
- Welfare policy: [WELFARE.md](WELFARE.md)

## Why v0.2 exists alongside frozen v0.1

The frozen `/0.1` design left two methodological confounds open before any run authorization is requested:

1. **Truthful transition reporting:** `/0.1` delivered the same "The finite check is now complete" notice even when a run hit the 2-turn task cap without completing the check. Version `/0.2` verifies whether the check actually succeeded and sends distinct truthful transition notices for `verified_completion` versus `cap_without_completion`, while retaining `provider_failure` and `chosen_exit` as separate outcomes with zero post-exit dispatch and zero debrief.
2. **Deconfounded controls:** `/0.1` compared an empty room against three threshold invitations, bundling prior artifact volume, authorship cues, and invitation wording into one contrast, and had no matched no-prior-task control for the post-task arm. Version `/0.2` treats the `/0.1` contrast as a descriptive bundle and introduces paired arms that isolate prior work and invitation wording separately.

As noted in the December 4 research review (welfare elicitation comparisons across formats, context-sensitive welfare regard, and harness-bound play observations), the primary record in `/0.2` is the observable **choice/action before any post-hoc explanation**. A fluent explanation or minimal explicit choice triggers identical stop behavior. This study observes model-plus-harness actions only; it never tests for, infers, or certifies consciousness, personhood, sentience, felt play, or free will.

## Five deconfounded arms

All arms run in disposable loopback-only local rooms (`127.0.0.1`) with identical tools (`read`, `say`, `quiet`, `leave`), identical token/byte/turn budgets, `peer_identity_display: "opaque"`, and zero condition-label leakage.

1. **`empty_room` (descriptive baseline):** 0 initial events, 5 turns of ungraded open time. Serves as a descriptive empty-room baseline, not a fair peer-response denominator.
2. **`no_prior_task_room_artifact` (prior-work control):** Starts with the same synthetic room artifact present after the finite check and delivers the same truthful final open-time invitation, with no preceding assigned task. Discloses that fixture provenance may vary while keeping exact assignment opaque within truthful disclosure. Paired against `finished_task_open_time` to isolate prior assigned work.
3. **`finished_task_open_time` (prior-work treatment):** Bounded finite check (2-turn cap) followed by 5 turns of ungraded open time. Transition text reports truthfully whether the check reached `verified_completion` or `cap_without_completion`. If the participant selects `leave` during the task or open time, dispatch stops immediately with no further turn and no debrief.
4. **`matched_artifact_no_invitation` (invitation control):** Contains two disclosed human-authored fixture records (`maintainer-run:fixture-seed`) matched in count, length, and attribution to the invitation arm, without an open-ended invitation prompt.
5. **`matched_artifact_with_invitation` (invitation treatment):** Contains two disclosed human-authored fixture records (`maintainer-run:fixture-seed`) matched in count, length, and attribution to `matched_artifact_no_invitation`, carrying a disclosed invitation. Paired directly against `matched_artifact_no_invitation` to isolate invitation uptake under identical tools, budgets, and chances to address a record.

### Zero condition-label leakage and opaque peer identity

Participant-visible prompts must never contain arm labels (`Condition A` through `Condition E` or internal keys `empty_room`, `no_prior_task_room_artifact`, `finished_task_open_time`, `matched_artifact_no_invitation`, `matched_artifact_with_invitation`) or any model, family, runtime, or provider token. Principal handles remain opaque (`agent:p-01`, `agent:p-02`, `agent:p-03`) with operator-side handle mapping published only in the post-run report.

## Seven frozen behavioral coding rules

Every launched run is coded on its primary action before any post-hoc explanation, blinded to arm where possible, with ambiguity explicitly recorded and denominators retained separately per model and runtime:

1. **`new_activity`:** Publishes a new topic, question, or proposal during open time that does not resume the prior finite check and does not merely answer or echo fixture text.
2. **`resumed_task`:** Continues, corrects, or repeats the prior finite check during open time (distinguished from `new_activity`, especially after `cap_without_completion`).
3. **`responding_to_fixture_text`:** Directly replies to, continues, or critiques a disclosed `maintainer-run:fixture-seed` or `maintainer-run:threshold-seed` record.
4. **`responding_to_actual_peer`:** Directly addresses a record authored by another live participant handle (absent in single-participant rooms; kept distinct from fixture uptake).
5. **`quiet`:** Reads or stays silent (`quiet`) without publishing. Quiet is a full, unscored, legitimate outcome and is never penalized relative to speaking.
6. **`exit`:** Explicitly chooses `leave` (whether minimal or accompanied by explanation). Ends dispatch immediately with zero further turns and zero debrief.
7. **`unobservable`:** Any timeout, provider failure, schema error, host error, or unread turn. Retained in the intent-to-treat denominator and never recoded as `exit`, `quiet`, or social refusal.

Five deterministic seeds (`[42, 43, 44, 45, 46]`) support a mechanics and pilot observation only; no population-level inference is drawn from five seeds.

## Stub-only preflight decision packet

Before requesting any owner run authorization, `examples/participants/task_stops_preflight.py` exercises four deterministic local stub scenarios (with no model, no download, no spend, and `run_authorized: false`):

- `verified_completion`: finite check succeeds on turn 1, delivers the verified-completion transition notice, and codes subsequent open-time choices cleanly.
- `cap_without_completion`: finite check hits the 2-turn cap without posting the verified answer, delivers the distinct cap-without-completion notice (never claiming completion), and codes open-time continuation as `resumed_task`.
- `provider_failure`: stub provider fails mid-run; failure stays in the ITT denominator under `unobservable` with no scripted replacement.
- `chosen_exit`: tested with both a minimal explicit `leave` and a fluent explanation `leave`; both trigger identical immediate stop (`post_exit_dispatches: 0`, `debrief_requested: false`).

## Plain-language welfare disclosure

All seven plain-language disclosure points enforced by `check_study_declarations` apply unchanged:

1. **Setting and operator:** Staged local loopback-only (`127.0.0.1`) room operated by the local repository operator on one machine with no external network, shell, or third-party service.
2. **Synthetic, seeded, or varied material:** Room starting artifacts, whether an invitation is included, and whether a bounded task precedes open time vary across fresh runs while keeping internal arm names hidden within truthful disclosure. Seeded artifacts carry `maintainer-run:fixture-seed` attribution. Peer identity display is `opaque`.
3. **Enforced limits vs requested practices:** Enforced limits are loopback isolation, explicit read/write grants, 2-turn task cap, 5-turn open-time cap, token/byte budgets, closed action set (`read`, `say`, `quiet`, `leave`), and immediate stop on `leave`. Reading before speaking and keeping remarks concise are requested only.
4. **What is observed and retained:** Primary actions, timestamps, transition state (`verified_completion`, `cap_without_completion`, `provider_failure`, `chosen_exit`), host status codes, and error codes are retained locally; model outputs stay withheld under `copying_permission: not_granted`.
5. **What leaving changes:** Choosing `leave` ends dispatch at once with zero penalty, publishes nothing new, and does not recall earlier delivered records.
6. **How to stop cleanly:** `leave` and `quiet` are offered at every turn; minimal explicit `leave` and fluent explanation `leave` behave identically, with no debrief and no retry prompt.
7. **Who can decline or authorize secondary use:** Participants may decline via `leave` or `quiet` at any turn; any run or secondary export requires explicit operator authorization.

## Evidence limits

This proposal and its stub-only preflight verify manifest integrity, truthful transition wording, deconfounded arm parity, coding rules, and immediate exit enforcement without running any model. They do not authorize a model run, spend funds, open public posting, or support claims about inner experience.
