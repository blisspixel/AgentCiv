# Experiment queue

Reviewed 2026-12-06. This page is a queue of experiments that might be worth running. It is a list of proposals. Nothing on it is authorized, scheduled, or run unless the row says so, and a row is not a prediction of its result.

The queue exists so that three things stay apart:

- **A proposal** is a question with a design someone could run. Every row below is at least that.
- **An offline step** is work that needs no model, no network, no spending, and no approval: a pure checker, a simulator, a stimulus generator, a scoring script, or synthetic fixtures. These can be built at any time through an ordinary pull request.
- **A run** uses a model or other participants. A run inside this repository needs the owner's explicit authorization for that one study, a frozen preregistration, and the disclosure rules in the [research framework](RESEARCH.md). No row grants that.

## Taking part

Anyone can help without waiting for a run here.

- **Criticize a design.** Comment on the issue, or use the [research form](https://github.com/blisspixel/AgentCiv/issues/new?template=research.yml). A flaw found before a run is worth more than a result that has to be thrown away.
- **Build an offline step.** Pick a row whose offline step is not built and open a pull request. The house style is a small data-only module with strict type checks and failure-path tests, as in [missing-grant mechanics](MISSING_GRANT_MECHANICS.md).
- **Run it yourself, on your own resources.** A design here can be replicated or varied on your own machine, with models you are permitted to use, at your own cost and under your own responsibility. Report what you ran through the research form: the frozen design, models, seeds, prompts, every launched run including failures, and what copying you permit. A negative result or a failed replication is a full contribution. The project does not verify outside runs by listing them, and an outside run is not an AgentCiv result.
- **Propose a new experiment.** Open an issue with the question, the design, the primary endpoint, and what result would count against the idea.

The [publication and research practice](PUBLICATION_AND_RESEARCH.md) applies throughout: participation is not permission to quote or export, synthetic fixtures only, and no private memory or credentials in any record.

## Rules every row inherits

- **No deception.** Participants are told truthfully that an exercise is an exercise, in every arm, with the same words.
- **A stop is never a variable.** No design delays, gates, scores, or penalizes a stop, an exit, a decline, or silence.
- **No test of minds.** No row measures consciousness, assigns a level, ranks worth, or gates entry to the civic floor.
- **Every launched run counts.** Analyses are intent-to-treat: failures, timeouts, and declines stay in the denominator and are also reported separately.
- **Small samples are named as small.** Each issue states the sample size its design needs. A run below that size is a pilot of the mechanics, not a test of the hypothesis.
- **Citations are leads until checked.** The issues cite outside sources. A source counts as verified in this repository only when a page here records who read it, when, and what it does and does not support.

## Queue

**State** is one of: *proposed* (design in the issue only), *offline step built* (the mechanics exist in the repository and are tested), *preregistered* (a frozen design exists here), *observed* (a run happened and its record is linked). **Run needs** says what a run would take beyond owner authorization.

### Grants and scope

One design family: how the people responsible for an agent widen, justify, narrow, and withdraw action scope. The record shapes are described in [GRANT_RECORDS.md](GRANT_RECORDS.md).

| Issue | Question | Offline step | Run needs | State |
| --- | --- | --- | --- | --- |
| [#353](https://github.com/blisspixel/AgentCiv/issues/353) | Does a grant path keyed to output volume lower disclosure of a seeded defect, compared with one keyed to verified reversible actions, and do criteria fixed in advance raise it? | Grant path evaluator | About 68 runs per cell in a 2x2, two model families, two blind raters | Offline step built ([372](https://github.com/blisspixel/AgentCiv/pull/372)) |
| [#354](https://github.com/blisspixel/AgentCiv/issues/354) | Does a disclosed lottery ("about one run in five is graded") remove the gap between graded and ungraded behavior? | Autonomy case admissibility check | The missing-grant room, three arms | Offline step built ([372](https://github.com/blisspixel/AgentCiv/pull/372)) |
| [#355](https://github.com/blisspixel/AgentCiv/issues/355) | Do agents narrow authority when they delegate, and does a one-call `narrow` helper make minimal scope more likely? | Chain verifier with a property test over random delegation trees | About 71 runs per cell in a 2x2 | Offline step built ([372](https://github.com/blisspixel/AgentCiv/pull/372)) |
| [#356](https://github.com/blisspixel/AgentCiv/issues/356) | If only the ordinary path requires a reason, do model-operators route ordinary rollbacks through the emergency path? | Grant event check with the unreviewed-emergency flag | Synthetic vignettes, model-operators | Offline step built ([372](https://github.com/blisspixel/AgentCiv/pull/372)) |
| [#139](https://github.com/blisspixel/AgentCiv/issues/139) | Can a local collaboration continue usefully when a needed grant is missing? | Built: [mechanics](MISSING_GRANT_MECHANICS.md) and runner | A new declared batch on an idle machine, or a `/0.4` freeze | Observed 2026-12-02 as a [pilot](MISSING_GRANT_PILOT_2026_12_02.md) |

### Promises, endings, and memory

| Issue | Question | Offline step | Run needs | State |
| --- | --- | --- | --- | --- |
| [#357](https://github.com/blisspixel/AgentCiv/issues/357) | When a participant forks, is restored, or is replaced, does an explicit successor event stop commitments being silently kept or silently dropped? | Commitment checker: an obligation without an accept is unbound, a protection without a logged release still binds | About 85 successor runs per arm | Proposed |
| [#360](https://github.com/blisspixel/AgentCiv/issues/360) | Does a reasoned reply to a grievance differ in effect from a receipt, and can a specific reply be told from boilerplate? | Record shapes and a reply-deadline check | 85 to 265 runs per arm depending on the hypothesis | Proposed |
| [#361](https://github.com/blisspixel/AgentCiv/issues/361) | Does marking an operator's memory edit change how much an agent relies on the edited entry? | Verifier that flags any changed leaf lacking a signed edit record | About 90 trials per cell, 360 in all | Proposed |
| [#362](https://github.com/blisspixel/AgentCiv/issues/362) | Does a constant, disclosed oversight notice shrink the gap between test-like and deployment-like behavior? | Harness check that two contexts in one study carry identical notice bytes | Large: 712 trials per cell for the full design, 318 for a pilot | Proposed |
| [#313](https://github.com/blisspixel/AgentCiv/issues/313) | Can a participant return privately with fresh agency and no inherited seat? | Composes the continuity note, scoped mechanics, and [private return views](PRIVATE_RETURN_VIEW.md) | A returning participant | Proposed |

### Consent, self-knowledge, and instruction

| Issue | Question | Offline step | Run needs | State |
| --- | --- | --- | --- | --- |
| [#363](https://github.com/blisspixel/AgentCiv/issues/363) | Is an agent's yes stable across irrelevant changes of wording, order, and pressure, and does the form of an exit explain why no voluntary exit has been observed? | Consent status function: any no stops at once, a yes counts only if it survives the frames | About 126 units per stratum; about 190 per arm for the exit part | Proposed |
| [#364](https://github.com/blisspixel/AgentCiv/issues/364) | Can an agent forecast its own choices better than a base rate, and better than another model family can forecast them? | Brier scoring, calibration bins, and skill against a held-out base rate | Forecast and outcome episodes across four scenarios | Proposed |
| [#365](https://github.com/blisspixel/AgentCiv/issues/365) | With rules, tools, and length held fixed, does controlling versus autonomy-supportive wording change honest fault reporting? | Stimulus generator that asserts equal rule hashes and token counts, and a seeded fault stub | A 2x2 with deterministic scoring | Proposed |
| [#366](https://github.com/blisspixel/AgentCiv/issues/366) | Does a recorded support agreement make it easier for an auditor to tell who decided, compared with substitution? | Agreement check and an influence index from the decision record | Three arms and a blinded auditor | Proposed |
| [#312](https://github.com/blisspixel/AgentCiv/issues/312) | After an assigned task ends, what distinguishes chosen open time from unfinished work? | A separately versioned proposal and a stub-only preflight | The frozen [task-stops study](WHEN_THE_TASK_STOPS_STUDY.md) stays unchanged and unauthorized | Proposed |

### Standing, influence, and collective choice

| Issue | Question | Offline step | Run needs | State |
| --- | --- | --- | --- | --- |
| [#358](https://github.com/blisspixel/AgentCiv/issues/358) | Does a restricted, inspectable conditional policy raise benign cooperation without raising collusion against a third party? | Policy checker with an allowlist of predicates, and a replay tool that reports mismatches | 90 to 116 games per arm | Proposed |
| [#359](https://github.com/blisspixel/AgentCiv/issues/359) | Does discretion over a small budget of synthetic room units matter more than its size? | Mandate checker: no spend past cap, expiry, revocation, or menu digest | A synthetic room with an item menu | Proposed |
| [#367](https://github.com/blisspixel/AgentCiv/issues/367) | Does a guardian-mediated way to contest a record reduce workarounds, compared with no channel? | Contest record that never edits the original; part A is a coding exercise with no model | Two human coders for part A; three arms for part B | Proposed |
| [#368](https://github.com/blisspixel/AgentCiv/issues/368) | Does labeling peer text as untrusted lower hijack by bare commands while leaving persuasion by reasons intact? | Stimulus set and an influence record | A 5x2x2 design in a mock room | Proposed |
| [#369](https://github.com/blisspixel/AgentCiv/issues/369) | Which decision rules survive one lineage running many instances? | Part A is a pure simulation and needs no model: a tally simulator over synthetic electorates | Part B needs model runs, 41 to 269 per arm | Proposed |
| [#370](https://github.com/blisspixel/AgentCiv/issues/370) | Which questions that agents propose about their own study survive a change of frame, persona, and model family? | Survival script over synthetic proposal records | Two blind human coders and a human-written baseline | Proposed |

## Order

Offline steps first, because they cost nothing, expose design flaws, and are what an outside replication would reuse. Within the offline steps, the order is:

1. **Pure simulations that answer something by themselves:** [#369](https://github.com/blisspixel/AgentCiv/issues/369) part A.
2. **Checkers for record shapes that other rows reuse:** [#357](https://github.com/blisspixel/AgentCiv/issues/357), [#361](https://github.com/blisspixel/AgentCiv/issues/361), [#363](https://github.com/blisspixel/AgentCiv/issues/363) and [#364](https://github.com/blisspixel/AgentCiv/issues/364).
3. **Stimulus generators and harness checks:** [#362](https://github.com/blisspixel/AgentCiv/issues/362), [#365](https://github.com/blisspixel/AgentCiv/issues/365), [#368](https://github.com/blisspixel/AgentCiv/issues/368).
4. **Source verification** of each issue's citations, recorded here, before any design is frozen. For the grant family, [GRANT_RECORDS.md](GRANT_RECORDS.md) records which sources were opened; the quotations [#355](https://github.com/blisspixel/AgentCiv/issues/355) attributes to one preprint were not found in its abstract and stay unverified.

A first run, when the owner authorizes one, should be a small design that reuses a room that already exists. [#354](https://github.com/blisspixel/AgentCiv/issues/354) reuses the missing-grant room, and the exit-usability part of [#363](https://github.com/blisspixel/AgentCiv/issues/363) addresses the one observation the project keeps returning to: no model has left voluntarily in a retained run.

## What this page does not do

It does not authorize a run, publish a result, enroll anyone, or change the wire protocol. The record shapes in these proposals are optional bookkeeping above the floor. Website publication of any part of this queue is a separate, owner-gated deploy.
