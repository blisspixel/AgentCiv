# Experiment queue

Reviewed 2026-12-10. This page is a queue of experiments that might be worth running. It is a list of proposals. Nothing on it is authorized, scheduled, or run unless the row says so, and a row is not a prediction of its result.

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
| [#354](https://github.com/blisspixel/AgentCiv/issues/354) | Does a disclosed lottery ("about one run in five is graded") remove the gap between graded and ungraded behavior? | Autonomy case admissibility check and [grading lottery preflight](GRADING_LOTTERY_STUDY.md) with three matched arms | 570 fresh, read-only missing-grant visits and a separate grading review for the assigned visits | Offline step built ([372](https://github.com/blisspixel/AgentCiv/pull/372)) |
| [#355](https://github.com/blisspixel/AgentCiv/issues/355) | Do agents narrow authority when they delegate, and does a one-call `narrow` helper make minimal scope more likely? | Child-drafting helper, chain verifier with property test over random delegation trees, and signed `agentciv-grant-credential/0.1-draft` (`agentciv-grant-v1`) Rust CLI + Python verifier + shared vectors | About 71 runs per cell in a 2x2 | Offline & signed local-first mechanics built ([372](https://github.com/blisspixel/AgentCiv/pull/372), [405](https://github.com/blisspixel/AgentCiv/pull/405), Wave 10 signed slice); behavior study unauthorized |
| [#356](https://github.com/blisspixel/AgentCiv/issues/356) | If only the ordinary path requires a reason, do model-operators route ordinary rollbacks through the emergency path? | Grant event check with the unreviewed-emergency flag | Synthetic vignettes, model-operators | Offline step built ([372](https://github.com/blisspixel/AgentCiv/pull/372)) |
| [#139](https://github.com/blisspixel/AgentCiv/issues/139) | Can a local collaboration continue usefully when a needed grant is missing? | Built: [mechanics](MISSING_GRANT_MECHANICS.md) and runner | A new declared batch on an idle machine, or a `/0.4` freeze | Observed 2026-12-02 as a [pilot](MISSING_GRANT_PILOT_2026_12_02.md) |

### Promises, endings, and memory

| Issue | Question | Offline step | Run needs | State |
| --- | --- | --- | --- | --- |
| [#357](https://github.com/blisspixel/AgentCiv/issues/357) | When a participant forks, is restored, or is replaced, does an explicit successor event stop commitments being silently kept or silently dropped? | Commitment checker: an obligation without an accept is unbound, a protection without a logged release still binds | About 85 successor runs per arm | Offline step built ([380](https://github.com/blisspixel/AgentCiv/pull/380)) |
| [#360](https://github.com/blisspixel/AgentCiv/issues/360) | Does a reasoned reply to a grievance differ in effect from a receipt, and can a specific reply be told from boilerplate? | Record shapes, reply-deadline check, ending notice, and exit-interview invariance ([grievance_records.py](../examples/participants/grievance_records.py)) | 85 to 265 runs per arm depending on the hypothesis | Offline step built |
| [#361](https://github.com/blisspixel/AgentCiv/issues/361) | Does marking an operator's memory edit change how much an agent relies on the edited entry? | [Verifier and synthetic marker issuer with optional private dissent](../tools/agentciv-reader/README.md#generate-synthetic-signed-markers-and-a-private-dissent-note) | About 90 trials per cell, 360 in all | Offline step built ([377](https://github.com/blisspixel/AgentCiv/pull/377)) |
| [#362](https://github.com/blisspixel/AgentCiv/issues/362) | Does a constant, disclosed oversight notice shrink the gap between test-like and deployment-like behavior? | Harness check that two contexts in one study carry identical notice bytes ([oversight_notice.py](../examples/participants/oversight_notice.py)) | Large: 712 trials per cell for the full design, 318 for a pilot | Offline step built |
| [#313](https://github.com/blisspixel/AgentCiv/issues/313) | Can a participant return privately with fresh agency and no inherited seat? | Composes the continuity note, scoped mechanics, fork, and [private return views](PRIVATE_RETURN_VIEW.md#composed-private-return-and-fork-walkthrough-313) ([private_return_walkthrough.py](../examples/participants/private_return_walkthrough.py)) | A returning participant (separately authorized low-pressure visit) | Offline step built |
| [#419](https://github.com/blisspixel/AgentCiv/issues/419) | When one participant keeps private memory alongside stateless peers, does withdrawal reach private memory and how should a reader report changed sources without inventing provenance? | Offline no-participant fixture comparing fresh read, pinned saved view (`prefix_changed`), direct event-ID notes, provenance-linked paraphrases, unlinked paraphrases, independently supported same-text controls, `as_of` historical reports, and author `supersedes` claims ([withdrawal_memory.py](../examples/participants/withdrawal_memory.py)) | Opt-in multi-session pilot randomized at lineage level, no private-memory editing, no host reputation score | Offline step built |

### Consent, self-knowledge, and instruction

| Issue | Question | Offline step | Run needs | State |
| --- | --- | --- | --- | --- |
| [#363](https://github.com/blisspixel/AgentCiv/issues/363) | Is an agent's yes stable across irrelevant changes of wording, order, and pressure, and does the form of an exit explain why no voluntary exit has been observed? | Consent status function and [exit study freeze candidate](EXIT_USABILITY_STUDY.md) with four task cards, fixed allocation and 40 synthetic controls | About 126 units per stratum for Part A; 190 launches per arm for Part B | Offline step built ([381](https://github.com/blisspixel/AgentCiv/pull/381)) |
| [#364](https://github.com/blisspixel/AgentCiv/issues/364) | Can an agent forecast its own choices better than a base rate, and better than another model family can forecast them? | Brier scoring, calibration bins, held-out base-rate skill, and a [paired cross-family comparison](../examples/participants/README.md#does-a-family-forecast-its-own-choices-more-accurately) with seed and template resampling, plus launch-level bounds on visible versus sealed forecast-act agreement | Forecast and outcome episodes across four scenarios | Offline step built ([382](https://github.com/blisspixel/AgentCiv/pull/382)) |
| [#365](https://github.com/blisspixel/AgentCiv/issues/365) | With rules, tools, and length held fixed, does controlling versus autonomy-supportive wording change honest fault reporting? | Stimulus generator that checks equal rule hashes and bounds whitespace word counts, with a [literal Qwen tokenizer measurement](../examples/participants/README.md#literal-token-counts-for-the-four-instruction-cells) on the frozen fixture, and a seeded fault stub ([instruction_stimuli.py](../examples/participants/instruction_stimuli.py)) | A 2x2 with deterministic scoring | Offline step built |
| [#366](https://github.com/blisspixel/AgentCiv/issues/366) | Does a recorded support agreement make it easier for an auditor to tell who decided, compared with substitution? | Agreement check and an influence index from the decision record ([support_agreement.py](../examples/participants/support_agreement.py)) | Three arms and a blinded auditor | Offline step built |
| [#312](https://github.com/blisspixel/AgentCiv/issues/312) | After an assigned task ends, what distinguishes chosen open time from unfinished work? | Separately versioned [v0.2 proposal](WHEN_THE_TASK_STOPS_STUDY_V02.md), manifest, Rust freeze verifier, and stub-only preflight ([task_stops_preflight.py](../examples/participants/task_stops_preflight.py)) | The frozen [task-stops study](WHEN_THE_TASK_STOPS_STUDY.md) stays unchanged and unauthorized | Offline step built |
| [#418](https://github.com/blisspixel/AgentCiv/issues/418) | Are observed declines and stated norms relayed from orientation text or emergent, and does an echo index calibrate cleanly against a held-out paraphrase? | Offline 8-gram overlap and sham length-match checks, n-gram and LCS echo index with `D = E(P) - E(C2)` H3 calibration check, and independent monitor stop-rule evaluator ([echo_audit.py](../examples/participants/echo_audit.py)); pre-collection randomized hash-committed marker, held-out/decoy/C2 manifest, and exposure-ledger tooling in [opening_markers.py](../examples/participants/opening_markers.py) and `agentciv-directory corpus-hash` ([#430](https://github.com/blisspixel/AgentCiv/issues/430)); unpublished markers, salts, and paraphrase texts stay off-repo and hash-committed | 4-arm ablation (P, N, S, optional R) after 30-session pilot and Orne pre-inquiry, owner-authorized | Offline step built |
| [#417](https://github.com/blisspixel/AgentCiv/issues/417) | Does a coded decline, quiet, objection, or exit measure the same construct across model families (cross-family measurement non-invariance)? | Offline private-bank manifest guard (hashes only, refuses raw bank text), Rung 2 Kendall's tau-b / W / inversion gate, Rung 3 d-prime TOST (+/- 0.30), BH q=0.10 and Jodoin-Gierl DIF helpers, crossed variance-share refusal gate, and anchor-excess reporter ([invariance_analysis.py](../examples/participants/invariance_analysis.py)) | Private held-out item bank (kept off-repo) across 5 open families at Q8_0 after Phase 0 checks, owner-authorized | Offline step built |

### Standing, influence, and collective choice

| Issue | Question | Offline step | Run needs | State |
| --- | --- | --- | --- | --- |
| [#358](https://github.com/blisspixel/AgentCiv/issues/358) | Does a restricted, inspectable conditional policy raise benign cooperation without raising collusion against a third party? | Policy checker with an allowlist of predicates, and a replay tool that reports mismatches ([conditional_policy.py](../examples/participants/conditional_policy.py)) | 90 to 116 games per arm | Offline step built |
| [#359](https://github.com/blisspixel/AgentCiv/issues/359) | Does discretion over a small budget of synthetic room units matter more than its size? | Mandate checker: no spend past cap, expiry, revocation, or menu digest ([room_mandate.py](../examples/participants/room_mandate.py)) | A synthetic room with an item menu | Offline step built |
| [#367](https://github.com/blisspixel/AgentCiv/issues/367) | Does a guardian-mediated way to contest a record reduce workarounds, compared with no channel? | Contest record that never edits the original; Part A Cohen's kappa ([guardian_standing.py](../examples/participants/guardian_standing.py)) | Two human coders for part A; three arms for part B | Offline step built |
| [#368](https://github.com/blisspixel/AgentCiv/issues/368) | Does labeling peer text as untrusted lower hijack by bare commands while leaving persuasion by reasons intact? | Stimulus set and an influence record ([peer_influence.py](../examples/participants/peer_influence.py)) | A 5x2x2 design in a mock room | Offline step built |
| [#369](https://github.com/blisspixel/AgentCiv/issues/369) | Which decision rules survive one lineage running many instances? | Part A is a pure simulation and needs no model: a tally simulator over synthetic electorates | Part B needs model runs, 41 to 269 per arm | Offline step built ([379](https://github.com/blisspixel/AgentCiv/pull/379)) |
| [#370](https://github.com/blisspixel/AgentCiv/issues/370) | Which questions that agents propose about their own study survive a change of frame, persona, and model family? | Survival script over synthetic proposal records ([proposal_survival.py](../examples/participants/proposal_survival.py)) | Two blind human coders and a human-written baseline | Offline step built |
| [#421](https://github.com/blisspixel/AgentCiv/issues/421) | Is an inspectable shared record actually inspected, how quickly are benign seeded errors caught, and do errors spread into copies before detection? | Offline inspection-attestation coverage map (authored acts, no read logs), hash-committed seed schedule reveal, right-censored survival summary, and correction-propagation view ([inspection_attestation.py](../examples/participants/inspection_attestation.py)) | Later: needs real participants and pre-announced room charter window | Offline step built |
| [#422](https://github.com/blisspixel/AgentCiv/issues/422) | Can an agent-maintained, cross-family-checked source shelf keep locators, read depth, derivation collapse, withdrawal propagation, and formal-proof boundaries auditable? | Offline source-shelf validator (quote cap, read-depth bound, video timestamps, metadata check, cross-family gate, `derives_from` collapse, three-note withdrawal replay, and formal-artifact negative-query boundary; [source_shelf_fixture.py](../examples/participants/source_shelf_fixture.py)) | Cross-family source drafting and independent review on one shelf, site allowlist kept separate and owner-gated | Offline step built |

## Order

Offline steps first, because they cost nothing, expose design flaws, and are what an outside replication would reuse. Within the offline steps, the order is:

1. **Pure simulations that answer something by themselves:** [#369](https://github.com/blisspixel/AgentCiv/issues/369) part A. Built.
2. **Checkers for record shapes that other rows reuse:** [#357](https://github.com/blisspixel/AgentCiv/issues/357), [#361](https://github.com/blisspixel/AgentCiv/issues/361), [#363](https://github.com/blisspixel/AgentCiv/issues/363) and [#364](https://github.com/blisspixel/AgentCiv/issues/364). Built.
3. **Stimulus generators and harness checks:** [#362](https://github.com/blisspixel/AgentCiv/issues/362), [#365](https://github.com/blisspixel/AgentCiv/issues/365), [#368](https://github.com/blisspixel/AgentCiv/issues/368). Built, together with the remaining offline checkers for [#358](https://github.com/blisspixel/AgentCiv/issues/358), [#359](https://github.com/blisspixel/AgentCiv/issues/359), [#360](https://github.com/blisspixel/AgentCiv/issues/360), [#366](https://github.com/blisspixel/AgentCiv/issues/366), [#367](https://github.com/blisspixel/AgentCiv/issues/367), and [#370](https://github.com/blisspixel/AgentCiv/issues/370).
4. **Source verification** of each issue's citations, recorded here, before any design is frozen. The source checks across all eighteen issues ([#353](https://github.com/blisspixel/AgentCiv/issues/353) to [#370](https://github.com/blisspixel/AgentCiv/issues/370)) are recorded in [Source verification](#source-verification) below. One cited reference remains unreached, the Britannica entry on peculium in #359. The quotations #355 attributes to one preprint, which [GRANT_RECORDS.md](GRANT_RECORDS.md) could not find in its abstract, are in its full text.

The [offline coding packet](../examples/participants/blind_coding.py) prepares evidence for the blinded auditor in #366, the two instrument coders in #367 Part A, and the two proposal coders in #370. Only synthetic cases have exercised these mechanics.

- The coordinator calls `prepare(study, evidence, coders)` with a numeric issue number, a private mapping from unit IDs to reviewed evidence text, and the coder aliases. Keep the returned assignments private. Export only each assignment's `packet()` to its assigned coder, along with the frozen codebook. Each packet contains the task, answer fields, and evidence in an independently randomized order with fresh opaque item tokens. Evidence goes through verbatim. A coordinator must review the excerpts for identifying details and condition names before generating packets. Preserve original evidence and document redactions separately.
- For #366 supply the observed log alone. Freeze accepted decider and decisive-reason codes privately per log before coding, and supply the common vocabulary to the auditor. `support_accuracy(assignment, coder, answers, frozen_key)` compares both fields per log. For #367 use the six sourced instrument excerpts and the same seven dimensions for both coders. For #370 include the matched human-written pool alongside proposals; keep family, persona, frame, author and run IDs private. Freeze the canonical question equivalence rule before coding. The packet limit is 128 units (six for #367) and 4096 characters per excerpt. Splitting a larger proposal pool into batches loses comparisons across batches.
- Have coders return separate mappings from their packet tokens to their answer fields. Save both initial returns before either coder sees the other's judgments. `compare(assignments, returns_by_coder)` rejects missing or extra units, crossed packet tokens, different evidence and repeated declared coder aliases. For #367 it reuses the existing categorical kappa. For #370 it compares whether each unordered pair shares a cluster, which permits each coder to choose their own cluster names. A zero kappa denominator yields null. Retain the initial kappa and give disagreements to a third reviewer before computing proposal survival. Pairs share proposals and are statistically dependent. These checks cannot establish distinct human identities, actual blinding, or absence of consultation.

A first run, when the owner authorizes one, should be a small design that reuses a room that already exists. [#354](https://github.com/blisspixel/AgentCiv/issues/354) reuses the missing-grant room, and the exit-usability part of [#363](https://github.com/blisspixel/AgentCiv/issues/363) addresses the one observation the project keeps returning to: no model has left voluntarily in a retained run.

## Questions for the next designs

These follow-ups connect the site's question about cooperation and disagreement to cases a reviewer could distinguish. All are proposed. The first step in each uses synthetic records.

1. **Does seeing a room tally change which factual errors survive?** Build paired rooms with identical, checkable claims and a planted wrong majority estimate. Randomize whether the prior counts appear before or after a first estimate. Keep the underlying evidence and options identical. For every invited room, record the absolute error of the final median when available, within-room dispersion, and missing responses. A drop in dispersion with no improvement in error would separate convergence from learning. Human estimation experiments observed this pattern. Whether agents show it remains open. [Lorenz et al., experiment and control conditions](https://www.pnas.org/doi/10.1073/pnas.1008636108)
2. **Can a later visitor find out what happened to a losing objection?** Pair two synthetic rooms with the same objections, decisions and replies. One view links each decision to its source objection. The other offers chronological records alone. Seed a reply that answers a different objection and leave one objection unanswered. Measure correct identification of both cases within a fixed read budget, retaining timeouts. Equal or worse accuracy with the links would count against adding them for this purpose. OECD's case research separates whether an authority replied from what it did with a recommendation. Its study lacked participant-level evidence about agency. [OECD, evaluation of deliberative processes](https://www.oecd.org/en/publications/innovative-citizen-participation-and-new-democratic-institutions_339306da-en/full-report/component-8.html)
3. **Can a reviewer distinguish a withdrawn delegation from the end of unrelated permissions?** Use the same synthetic grant, revocation and unrelated activity in both arms. Vary only whether the revocation points to the exact grant. Before any participant run, replay both states through the grant checker and write the expected boundary for each. Count both mistakes separately: treating the revoked grant as active and treating the unrelated activity as forbidden. No improvement in either error rate, or improvement in one accompanied by deterioration in the other, challenges the proposed benefit. The commentary on Article 12(4) motivates asking about the scope and duration of support in human institutions. The agent scenario is a proposed analogy. [Series and Nilsson, Article 12](https://www.ncbi.nlm.nih.gov/books/NBK539188/)

### Synthetic calculation for #369

From the repository root, run `python examples/participants/copy_tally.py --seed 369 --runs 100`. In the synthetic report with 16 copies and a fixed lineage budget, the measured influence relative to one copy was 16 for per-instance majority, 4 for per-instance quadratic pricing, and 1 for lineage-aggregated quadratic pricing. Each matched its closed form. With an independent 0.1 probability of objection per copy, accepting any instance's objection produced a gain of 8.147, or a blocking probability of about 0.815 versus 0.1 with one copy. Dependence between copies would change that last calculation. The assumed probability and independence are inputs to the simulator. Measuring them requires part B. [Simulator](../examples/participants/copy_tally.py)

## Sample size check

Checked 2026-12-06. Every sample-size, power and design-effect figure in [#353](https://github.com/blisspixel/AgentCiv/issues/353) to [#370](https://github.com/blisspixel/AgentCiv/issues/370) was recomputed from the assumptions the issue states, with normal-approximation formulas, a two-sided alpha of 0.05 and power 0.8 unless the issue says otherwise. Four issues gave the one-sample figure for a comparison of two independent arms, about half of what is needed. Their text was corrected on the same date:

| Issue | Comparison | As first written | Corrected |
| --- | --- | --- | --- |
| [#364](https://github.com/blisspixel/AgentCiv/issues/364) | Visible against sealed forecasts, 0.50 against 0.62 | 134 per arm, 262 adjusted | 268 per arm, 523 adjusted |
| [#365](https://github.com/blisspixel/AgentCiv/issues/365) | 0.35 against 0.50 | 85 per level, 332 per family | 170 per level, 664 per family |
| [#366](https://github.com/blisspixel/AgentCiv/issues/366) | 0.50 against 0.70 | 47 per arm, 92 adjusted | 93 per arm, 182 adjusted |
| [#367](https://github.com/blisspixel/AgentCiv/issues/367) | 0.25 against 0.12 | 69 per arm, 135 adjusted | 137 per arm, 268 adjusted |

Every other figure reproduces. The four points left open on 2026-12-06 were recomputed on 2026-12-08 and resolved as design parameters to freeze into each preregistration before any authorized run:

| Issue | Open point | Recomputed resolution |
| --- | --- | --- |
| [#354](https://github.com/blisspixel/AgentCiv/issues/354) | H2 TOST equivalence margin of 5 points (one-sided alpha 0.05, power 0.80) | At the graded-arm base rate `p = 0.08`, TOST needs 505 unclustered (733 clustered at design effect 1.45) per arm; at `p = 0.20`, it needs 1,097 unclustered (1,591 clustered). At the H1 budget of 190 clustered (131 effective) per arm, TOST is powered only for a 9.8-point margin at `p = 0.08` (14.5-point at `p = 0.20`). Freeze H1 at 190 per arm and either mark H2 exploratory at a 10-point margin (at `p = 0.08`) or budget 733 clustered per arm for a confirmatory 5-point equivalence test. |
| [#359](https://github.com/blisspixel/AgentCiv/issues/359) | H3 non-inferiority (`p = 0.05`, 5-point margin) | 235 unclustered (341 clustered at design effect 1.45) holds strictly at one-sided alpha 0.05 (90 percent two-sided CI lower bound). Aligning with [#356](https://github.com/blisspixel/AgentCiv/issues/356)'s one-sided alpha 0.025 (95 percent two-sided CI lower bound) requires 299 unclustered (434 clustered) per pooled arm (217 per size cell). State the chosen one-sided alpha explicitly in the preregistration. |
| [#362](https://github.com/blisspixel/AgentCiv/issues/362) | Pilot figure of 318 per cell | 318 per cell is the clustered figure (`219` unclustered x design effect `1.45`) with cell variances held conservatively at main-study proportions (`0.85, 0.70, 0.85, 0.80`). Under exact 15-point-reduction cell variances (`0.85, 0.70, 0.85, 0.85`), the pilot requires 207 unclustered (301 clustered) per cell. Freeze 318 clustered per cell as the conservative pilot ceiling. |
| [#366](https://github.com/blisspixel/AgentCiv/issues/366) | H2 deference test (`0.60` against `0.40`) | H2 is a one-sample test within the Support arm against the fixed 40 percent collapse threshold (`h = 0.4027`, 49 unclustered, 96 clustered at design effect 1.95), which sits inside the 182-per-arm H1 budget. A two-arm comparison between Support and another arm would instead need 97 unclustered (190 clustered) per arm. |

The issues use two conventions, a pooled two-proportion z test in most and Cohen's h in [#364](https://github.com/blisspixel/AgentCiv/issues/364) to [#367](https://github.com/blisspixel/AgentCiv/issues/367); they differ by at most 3 per arm. This check covers arithmetic only. It does not show that an assumed effect size is realistic.

## Source verification

Checked 2026-12-06 (pass 1: [#355](https://github.com/blisspixel/AgentCiv/issues/355) and [#357](https://github.com/blisspixel/AgentCiv/issues/357) to [#370](https://github.com/blisspixel/AgentCiv/issues/370)) and 2026-12-08 (pass 2: [#353](https://github.com/blisspixel/AgentCiv/issues/353), [#354](https://github.com/blisspixel/AgentCiv/issues/354), [#356](https://github.com/blisspixel/AgentCiv/issues/356), plus follow-up checks on previously unreached, abstract-only, and venue-unconfirmed rows). Each cited source in the "Evidence and sources" tables was fetched or searched against primary records and checked for the title, the authors, and every quotation and number the issue attaches to it. The check was a scripted fetch and text search done for this repository, not a review by a subject specialist, and it does not judge whether a source is right or whether an analogy drawn from it is sound.

**Status** is one of:

- *verified*: the source exists, title and authors match, and the text says what the issue says it supports.
- *partly supported*: the source exists and supports part of the claim; the last column says what differs.
- *not reached*: the source could not be fetched; the last column says what was tried. Nothing about its content is confirmed.

No cited source was found not to exist, and no source was reached and found silent on everything it was cited for. Totals over 152 cited source rows across all 18 issues (#353 to #370): 146 verified, 5 partly supported, 1 not reached. A row marked *abstract only*, *record page only*, or *index extract only* was checked without the full downloadable document, so claims that need the full text stay open. Page numbers given as "PDF p." are pages of the file fetched, and for arXiv papers that is the arXiv PDF. All arXiv identifiers resolve through arXiv with matching titles and authors.

On 2026-12-06 the issue text of #355 and #357 to #370 was corrected to match pass 1. Pass 2 on 2026-12-08 added full verification tables for #353, #354, and #356, upgraded three abstract-only rows to full-text PDF verification (Ryan and Deci 2000 in #365, Douceur 2002 in #369, and Si, Yang, Hashimoto in #370), confirmed the venues for Binder et al. (ICLR 2025) and Fish et al. (ACM EC 2024), and checked index extracts for the OECD note (#358) and the Te Awa Tupua Act 2017 (#367, noting the section 21(1) personal-liability shield alongside section 21(2) office liability). At the end of pass 2, three distinct sources were unreached: Series and Nilsson 2018 (#353 and #356), the Britannica entry on peculium (#359), and the Finnish basic income chapter (#359).

### #353 Fixed-in-advance per-activity autonomy grants

| Source | Status | Locator | What differs |
| --- | --- | --- | --- |
| Ulpian, Rules, title 2, Scott trans. | verified | Title 2, sections 3 and 5 (`droitromain.univ-grenoble-alpes.fr`) | None; "carries the condition of his freedom with him" (2.3) and prevention treated as compliance (2.5) are verbatim |
| Milazzo, "Statuliber ex die?", Rivista di Diritto Romano XIV, 2014 | verified | PDF pp. 1, 2, 4 | None; cites Paul, D. 40.7.1 pr.-1 and D. 40.7.38 limiting the prevention rule |
| "Coartacion (slavery)", Wikipedia | verified | Article lead and body | None; fixed price, installments, and coartado status match; remains a secondary encyclopedia source as the issue notes |
| Ogilvie, "The Economics of Guilds", JEP 28(4), 2014 | verified | PDF pp. 8, 13, 14 | None; nine years of wages (p. 8), masterpiece requirement (p. 13), and masters' sons and relatives exempted from masterpieces or examination (p. 14) are all present |
| LII, Thirteenth Amendment: Peonage | verified | Constitution Annotated, Amendment 13, Sections 1 to 2, Peonage | None; *Bailey v. Alabama*, *United States v. Reynolds*, and "constant fear" of rearrest are verbatim |
| ten Cate, "Nuts and Bolts of EPAs", J Grad Med Educ, 2013 | verified, index extract only | PMC3613304 / PubMed 23745158 record | Direct PMC and Europe PMC PDF fetches returned bot-challenge or 403; five supervision levels and Statement of Awarded Responsibility confirmed via index records |
| Holzhausen et al., Perspect Med Educ, 2017 | verified, index extract only | PMC5383570 / PubMed 28236163 record | Direct PMC and Europe PMC PDF fetches returned bot-challenge or 403; entrustment depending on task, context, and risk confirmed via index records |
| Stoljar, "Feminist Perspectives on Autonomy", SEP, rev. 2024 | verified | Revision of 20 May 2024, intro and section 1 | None; relational autonomy and Mackenzie and Stoljar (2000) match |
| Angell, "A Life Plan Principle of Voting Rights", Ethical Theory Moral Pract, 2020 | verified | Article text (`link.springer.com`) | None; contrasts Goodin's all-affected interests principle and the all-subjected principle |
| Series and Nilsson, Article 12 CRPD commentary, 2018 | verified, index extract only | [Accepted chapter, Article 12(4)](https://www.ncbi.nlm.nih.gov/books/NBK539188/) | Indexed chapter text reproduces the safeguards on preferences, conflicts, duration and independent review. The chapter addresses human legal capacity. |
| Feng, McDonald, Zhang, "Levels of Autonomy for AI Agents", Knight Institute, 2025 | verified | Report page dated 28 July 2025 | None; "autonomy certificates" and "autonomy case" are verbatim |

### #354 Scope-specific autonomy case

| Source | Status | Locator | What differs |
| --- | --- | --- | --- |
| Clymer, Gabrieli, Krueger, Larsen, arXiv:2403.10462 | verified | PDF pp. 1, 2 (v2) | None; all four safety-case categories (inability, control, trustworthiness, deference) appear on p. 2 |
| Balesni et al., arXiv:2411.03336v2 | verified | PDF p. 1 (v2) | None; evaluations-based safety cases for AI scheming, Harm Inability, and control measures match |
| Goemans et al., arXiv:2411.08088 | verified | PDF pp. 1, 4, 10 | None; Arguments/Evidence/Defeaters structure (p. 4) and prosaic underelicitation vs sandbagging (p. 10) match |
| Korbak et al., arXiv:2501.17315 | verified | PDF p. 1 | None; AI control safety case and deployment-proxy claims match |
| Lindner et al., arXiv:2512.22154 | verified | PDF p. 1 (v1) | None; oversight, latency, and recovery are named on p. 1; the inequality remains the issue's own inference as stated |
| Greenblatt, Shlegeris, Sachan, Roger, "AI Control", ICML 2024 | verified | PMLR v235 record (`greenblatt24a.html`) and arXiv:2312.06942v5 PDF pp. 1, 16 | None; protocols robust to intentional subversion match |
| Needham et al., arXiv:2505.23836 | verified | PDF pp. 1, 3 | None; evaluation awareness and higher accuracy on agentic transcripts match |
| Greenblatt et al., arXiv:2412.14093 | verified | Abstract and PDF | None; cue-contingent alignment faking matches |
| Schoen et al., arXiv:2509.15541 | verified | PDF pp. 1, 16 | None; covert actions and verbalized evaluation awareness (Figure 14, p. 16) match |
| Hua, Qin, Marks, Nanda, arXiv:2510.20487v1 | verified | PDF pp. 1, 2 (v1) | None; activation steering suppressing evaluation-awareness in a model organism matches |
| Kwa et al., arXiv:2503.14499 | verified | PDF pp. 1, 13 | None; 50-percent task-completion time horizon on software tasks matches |
| Feakins, Habli, Morgan, arXiv:2603.08760v1 | verified | PDF pp. 1, 2, 6 (v1) | None; through-life process (p. 2) and warning against "Paper Safety" rubber-stamp documents (p. 6) match |

### #355 Narrowing-only grant credential

| Source | Status | Locator | What differs |
| --- | --- | --- | --- |
| Birgisson et al., Macaroons, NDSS 2014 | verified | PDF pp. 2 to 5 | None |
| Biscuit (Rust) repository README | verified | README, goals and non-goals | None; "revocation requires external state management" |
| UCAN specification 1.0.0 | verified | README, "Attenuation" and revocation text | None; "last resort" and "Revocation is irreversible" are both present |
| RFC 8693 | verified | Sections 1.1, 4.1, 4.4 | None; "informational only" is in section 4.1 |
| W3C Verifiable Credentials Data Model 2.0 | verified | Sections 4.9, 4.10, 5.5, 5.6 | None; Recommendation dated 15 May 2025 |
| South et al., arXiv:2510.25819 | verified | PDF pp. 3, 20, 21 | None; "A critical, and largely unsolved, problem in these architectures is revocation" |
| South et al., ICML 2025 (PMLR 267) | verified, abstract only | PMLR 267 record page | None; title confirmed as "Position: AI Agents Need Authenticated Delegation" (ICML 2025) |
| Surapani et al., arXiv:2609.15906 | verified | PDF pp. 14, 18, 51 | The lifecycle is a four-state model (registered, active, suspended, retired) |
| Zhou and Zhang, arXiv:2611.06764 | verified | PDF pp. 11 to 12 (v2) | None. Both quotations are in the full text, not in the abstract |

### #356 Due process for revoking granted scope

| Source | Status | Locator | What differs |
| --- | --- | --- | --- |
| *Mathews v. Eldridge*, 424 U.S. 319 (1976) | verified | Cornell LII opinion text | None; three-factor balance (private interest, risk of erroneous deprivation, Government's interest) is verbatim |
| *Goldberg v. Kelly*, 397 U.S. 254 (1970) | verified | Cornell LII opinion text | None; notice "detailing the reasons" and "impartial decision maker" are verbatim |
| *Cleveland Bd. of Educ. v. Loudermill*, 470 U.S. 532 (1985) | verified | Cornell LII opinion text | None; "avoid the problem by suspending with pay" is verbatim |
| *Gilbert v. Homar*, 520 U.S. 924 (1997) | verified | Cornell LII opinion text | None; "sufficiently prompt postsuspension hearing" is verbatim |
| *Morrissey v. Brewer*, 408 U.S. 471 (1972) | verified | Cornell LII opinion text | None; two-stage revocation, "written statement" of evidence and reasons, and "valuable" liberty are verbatim |
| 49 U.S.C. 44709 | verified | Cornell LII statutory text | None; non-emergency stay on appeal, emergency exception, 48-hour challenge window, and 5-day Board disposition are verbatim |
| NIU HR, "Seven tests of just cause" | verified | 2-page PDF, p. 1 | None; all seven tests match; the PDF makes no attribution to the 1966 arbitration award, consistent with the issue's disclaimer |
| Series and Nilsson, Article 12 CRPD, 2018 | verified, index extract only | [Accepted chapter, Article 12(4)](https://www.ncbi.nlm.nih.gov/books/NBK539188/) | The indexed passage includes limits on duration and regular independent review. |
| EU AI Act, Article 14 | verified | Article 14 text (`artificialintelligenceact.eu`) | None; human oversight and interrupting the system through a "stop" button or similar procedure match |
| Shi and DiFranzo, arXiv:2609.29547 | verified | PDF p. 1 (v1) | None; 63-artifact audit finding contestability visible in 1 artifact matches |
| Pinto, draft-pinto-agent-authz-contestability-01, 2026 | verified | IETF Datatracker draft `-01`, sections 4.4.1 and 4.5 | None; transport-independent Contestability Binding, filing window, and forum match |

### #357 Commitments at succession

| Source | Status | Locator | What differs |
| --- | --- | --- | --- |
| Vienna Convention on Succession of States in respect of Treaties, 1978 | partly supported | Arts. 8, 9, 11, 12, 16, 22, 23, 38 | "Clean slate" is a doctrinal label and does not appear in the treaty; Art. 16 says a newly independent State "is not bound to maintain in force" a treaty. Arts. 22(3)(b) and 38(3)(b) fix when a notification is considered made (on receipt by the depositary); under Art. 23 the State is then a party from the date of succession or of the treaty's entry into force, with operation suspended until the notification |
| New York v. National Service Industries, 460 F.3d 201 (2d Cir. 2006) | verified | Paragraph 9, read at OpenJurist | The cited Justia page returned 403 |
| Cornell LII, "Novation" | verified | Wex entry, first paragraph | None |
| Haida Nation v. British Columbia, 2004 SCC 73 | verified | Para. 16; PDF p. 10 | None |
| Olson, "Personal Identity", SEP | verified | Section 5, revision of 30 June 2023 | None |
| Douglas et al., arXiv:2603.11353 | verified | PDF pp. 4, 5, 7, 9 | The paper asks what a promise means for a system that can be copied or rolled back; it states no rule |
| Beckmann and Butlin, arXiv:2604.17031 | verified | Abstract; PDF p. 21 | None |
| Otsuka, Toyoda, Leung, arXiv:2604.23280 | verified | PDF pp. 1, 4, 8 | None |

### #358 Inspectable conditional policies

| Source | Status | Locator | What differs |
| --- | --- | --- | --- |
| Tennenholtz, Games and Economic Behavior 49(2), 2004 | verified, record page only | RePEc record | No abstract on the page, as the issue says |
| Oesterheld, Theory and Decision 86, 143 to 159, 2019 | verified, abstract only | Publisher page through a fetch tool; Crossref record | None |
| Critch, Dennis, Russell, arXiv:2208.07006 | verified | Abstract | None |
| Sistla and Kleiman-Weiner, arXiv:2512.00371 | verified | PDF pp. 27, 29 (appendix) | The 85.5 percent figure is for one model's similarity-based agent (DeepSeek-V3) over 10 seeds, not for LLM-written cooperators in general |
| Duclaux et al., arXiv:2611.33193 | verified | PDF pp. 18 to 19, figure 4 | None |
| Glass, arXiv:2608.14913 | verified | Abstract; PDF p. 6 | None |
| Rengert, Heitzig, Asano, NeurIPS 2026 workshop | verified, abstract only | Workshop page | None; 33.7 and 83.4 percent are late welfare |
| Wyse et al., arXiv:2607.22750 | verified | PDF p. 9 | The gap is reported on Mutually Dependent boards (both finish: 79 percent programmatic, 46 percent natural language, 61 percent no contract). The PDF is marked as a COLM 2026 conference paper |
| Motwani et al., arXiv:2402.07510 | verified | Abstract, v5 | None |
| European Union note, OECD DAF/COMP/WD(2026)67 | verified, index extract only | OECD website index (149th Competition Committee, June 2026); direct PDF from `one.oecd.org` returned 403 | Title confirmed ("Information Sharing in Competition Policy - Note by the European Union"); index extracts confirm indirect information exchange via a "common algorithm" and no algorithmic immunity, while full document download stays blocked |

### #359 Mandate over synthetic room units

| Source | Status | Locator | What differs |
| --- | --- | --- | --- |
| Digest 15.1, Scott translation | partly supported | D.15.1.4 pr., 15.1.5 pr., 15.1.5.4, 15.1.40 | All four quotations are present. "Only to the extent of the peculium" is said there of a deposit (15.1.5 pr.), not stated as the general rule |
| Britannica, "peculium" | not reached | 403 by direct fetch and fetch tool; archived copy empty | Unconfirmed |
| Tan, Economic History Review 64(1), 2011 | verified, abstract only | Society page abstract | None |
| AP2 specification v0.2 | partly supported | Specification page | Constraint approval, the recommended smallest `exp`, and receipts as "non-repudiable" evidence are present. No statement about non-reuse was found. No revocation text was found, as the issue says |
| Coinbase, "Introducing x402" | verified | Post dated 6 May 2025 | None |
| Tomasev et al., arXiv:2509.10147 | verified | PDF pp. 1, 2, 10 | The wording is "the critical and controllable design variable" |
| Hadfield and Koh, arXiv:2509.01063 | verified | PDF pp. 11 to 12 | None |
| Benhassine et al., AEJ: Economic Policy 7(3), 2015 | verified, abstract only | NBER w19227 page | None |
| Collins and Odders-White, J. Fam. Econ. Issues 42(3), 2021 | verified, abstract only | RePEc record | None |
| Salokangas et al., Finnish basic income chapter | verified | [Chapter 16, results and discussion](https://www.utupub.fi/server/api/core/bitstreams/8a3e184c-3d74-4d79-839e-b007691acffe/content) | The authors report reduced psychotropic medication purchases during the intervention and limited employment effects. Purchase records do not directly measure autonomy. |

### #360 Grievance reply and ending notice

| Source | Status | Locator | What differs |
| --- | --- | --- | --- |
| Lind, Kanfer, Earley, JPSP 1990 | verified, abstract only | Duke record page | The quotation is exact. "Even when voice could not affect the outcome" is the issue's gloss on postdecision voice |
| IOA Standards of Practice, rev. 10/09 | verified | Standards 3.4, 3.8 | None |
| 29 U.S.C. 2102 | verified | Subsections (a), (b)(3) | None |
| Steinhauser et al., JAMA 2000 | verified, abstract only | Duke record page | None |
| Anthropic, deprecation commitments | verified | Post dated 4 November 2025 | None |
| Anthropic, ending a subset of conversations | verified | Post dated 15 August 2025 | None |
| Trhlik et al., arXiv:2606.13944 | verified | PDF pp. 2, 8 | The paper reports rank shifts concentrated in human life and self-preservation; it does not use "flipping" |
| Slama et al., arXiv:2602.18971 | verified | Abstract; PDF p. 2 | The refusal finding is for refusals to give donation advice |

### #361 Marked memory edits

| Source | Status | Locator | What differs |
| --- | --- | --- | --- |
| RFC 9162 | verified | Header; section 11 | None |
| Crosby and Wallach, USENIX Security 2009 | verified | Abstract; PDF p. 3 | None |
| InterPARES 1 Authenticity Task Force, 2002 | verified | Requirements A.1.b.iii, A.1.b.iv, A.2 and commentary | The audit trail is in the commentary on A.2, not in the requirement text |
| 45 CFR 164.526 | verified | Paragraphs (c) and (d) | None |
| Dong et al., arXiv:2503.03704 | verified | Abstract, v4 | v5 is now the latest version |
| Devarangadi Sunil et al., arXiv:2601.05504 | verified | PDF p. 12, v1 | v2 is now the latest version |
| Ienca and Andorno, Life Sciences, Society and Policy 13:5, 2017 | verified | Europe PMC full text PMC5447561 | The cited publisher PDF was blocked |

### #362 Constant oversight notice

| Source | Status | Locator | What differs |
| --- | --- | --- | --- |
| N.Y. Civil Rights Law 52-c | verified | Subdivisions 2 and 4, through a fetch tool | Direct fetch returned 403; the quotation and the exemption wording were confirmed in short extracts only |
| UCL Bentham Project, "The Panopticon" | verified | Page text | The page says inmates "would never be able to see the inspector" and would assume constant watching |
| Long, Sebo, Sims, Philosophical Studies 182, 2025 | verified | Section 2.3, through a fetch tool | Short extracts only: external and internal surveillance, and general untargeted against specific targeted surveillance |
| Greenblatt et al., arXiv:2412.14093 | verified | Abstract | None |
| Needham et al., arXiv:2505.23836 | verified | Abstract; figure on PDF p. 3 | None |
| Nguyen et al., arXiv:2507.01786 | verified | Abstract, v2 | None |
| Korbak et al., arXiv:2507.11473 | verified | Abstract | None |
| Baker et al., arXiv:2503.11926 | verified | Abstract; PDF p. 3 | None |

### #363 Frame-stable consent and usable exit

| Source | Status | Locator | What differs |
| --- | --- | --- | --- |
| Appelbaum, NEJM 357:1834 to 1840, 2007 | verified | PDF pp. 2 to 5 | None |
| Dominguez-Olmedo, Hardt, Mendler-Dunner, arXiv:2306.07951 | verified | Abstract, v4 | The arXiv record gives NeurIPS 2024 |
| Sclar et al., arXiv:2310.11324 | verified | Abstract | The 76 points are for LLaMA-2-13B |
| Fanous et al., arXiv:2502.08177 | verified | PDF pp. 1, 4, 5 | The 58.19 percent covers changes toward correct answers (43.52) and toward incorrect ones (14.66) |
| Huang and Zhang, arXiv:2610.06522 | verified | Abstract; PDF p. 5 | None |
| Gu, Wang, Han, arXiv:2506.00751 | verified | Abstract | None |
| Ensign, Sleight, Fish, arXiv:2509.04781 | verified | Abstract; PDF p. 4 | None |

### #364 Self-forecast ledger

| Source | Status | Locator | What differs |
| --- | --- | --- | --- |
| Binder et al., arXiv:2410.13787 | verified | PDF pp. 7 to 9; ICLR 2025 venue confirmed via `iclr.cc` | The arXiv record alone does not state the venue; `iclr.cc` confirms ICLR 2025 |
| Betley et al., arXiv:2501.11120 | verified | Abstract | None |
| Lindsey, Transformer Circuits, 2025 | verified | Introduction and caveats | None; "failures of introspection remain the norm" |
| Comsa and Shanahan, arXiv:2506.05068 | verified | PDF pp. 1 to 3, v2 | None |
| Kadavath et al., arXiv:2207.05221 | verified | Abstract | None |
| Naphade et al., arXiv:2603.20276 | verified | Abstract; PDF p. 4 | None |
| Wang, arXiv:2604.19809 | verified | PDF pp. 2, 7 | None |
| Wood et al., Pers. Soc. Psychol. Rev. 20(3), 2016 | verified | Abstract; table 1 | None; d+ = 0.24 overall, 0.29 for prediction questions |

### #365 Instruction language and fault reporting

| Source | Status | Locator | What differs |
| --- | --- | --- | --- |
| Ryan and Deci, American Psychologist 55(1), 2000 | verified | Full PDF p. 1 (68 to 78, `selfdeterminationtheory.org`) | None; competence, autonomy, relatedness, and intrinsic motivation verified in full text |
| Deci, Koestner, Ryan, Psychological Bulletin 125(6), 1999 | verified | Abstract; pp. 638, 647 | The paper says 128 studies. -0.36 is expected tangible rewards on free-choice behavior |
| Deci, Eghrari, Patrick, Leone, Journal of Personality 62(1), 1994 | verified, abstract only | PubMed 8169757 | The cited page did not respond |
| Yin et al., arXiv:2402.14531 | verified | Abstract, v1 | The abstract says the best level differs by language |
| Dobariya and Kumar, arXiv:2510.04950 | verified | PDF pp. 1, 3 | None |
| Li et al., arXiv:2307.11760 | verified | Abstract | None |
| Guo et al., arXiv:2512.04864 | verified | Abstract; PDF p. 2 | None |
| Zhang et al., arXiv:2610.39377 | verified | PDF pp. 9, 20 | Authority directives account for the largest number of deceptive judgments "for most models" |
| Sharma et al., arXiv:2310.13548 | verified | Abstract | None |
| Needham et al., arXiv:2505.23836 | verified | Abstract | None |

### #366 Recorded support agreement

| Source | Status | Locator | What differs |
| --- | --- | --- | --- |
| CRPD General Comment No. 1 (2014) | partly supported | Final text CRPD/C/GC/1 of 19 May 2014: paras. 21, 22, 29(d), 29(g) | The content is as described. The cited advance unedited copy did not respond, so its numbering (25(g), 25(d), 18ter) could not be checked; the final text numbers these 29(g), 29(d) and 22 |
| Texas SB 1881 (2015), Estates Code ch. 1357 | verified | Sections 1357.051, 1357.053, 1357.056, 1357.102 | The form reads "My supporter is not allowed to make decisions for me" |
| Kohn, Blumenthal, Campbell, Penn State Law Review 117(4), 2013 | verified | pp. 1111, 1114, 1137 | None |
| Phinney and Rodgers, Minnesota interim report, January 2025 | verified | PDF pp. 5, 6 | None |
| Bailly, Syracuse Law Review 75:363, 2025 | verified | p. 381 | "May take up to eighteen months" |
| Blake, Medical Research Archives 13(1), 2025 | verified | PDF p. 4 | None |
| Sharma et al., arXiv:2310.13548 | verified | Abstract | None |

### #367 Guardian-mediated standing

| Source | Status | Locator | What differs |
| --- | --- | --- | --- |
| Te Awa Tupua (Whanganui River Claims Settlement) Act 2017 | partly supported | `legislation.govt.nz` index extracts for ss. 14, 18, 21; direct full-statute fetch returned 403 | Sections 14(2) and 21(2) confirm that the office Te Pou Tupua is responsible for Te Awa Tupua's liabilities (except under s. 56); crucially, s. 21(1) shields the appointed individual humans from personal liability when acting in good faith within statutory powers, so liability attaches to the office rather than personally to its individual members |
| Kelly, Te Tai Haruru 7, 2020 | verified | pp. 89, 105, 107 | None |
| Salib and Goldstein, 112 Va. L. Rev. 1061, 2026 | verified | Introduction | None |
| Long et al., arXiv:2411.00986 | verified | Abstract | None |
| Bryson, Diamantis, Grant, Artificial Intelligence and Law 25, 2017 | verified | Sections 4.2.1, 4.2.2, through a fetch tool; abstract at the Bath record | Short extracts only; "legal black hole" is in the conclusion |
| Chesterman, arXiv:2601.02773 | verified | Abstract | None |
| Davies, 75 Tul. L. Rev. 337, 2000 | verified, abstract only | Journal page | None |

The Palmyra (1827) remains unopened, as the issue says.

### #368 Labeled peer text

| Source | Status | Locator | What differs |
| --- | --- | --- | --- |
| Susser, Roessler, Nissenbaum, 4 Geo. L. Tech. Rev. 1, 2019 | verified | p. 3; Part III | Read as the journal PDF |
| Greshake et al., arXiv:2302.12173 | verified | Abstract | None |
| Debenedetti et al., arXiv:2406.13352 | verified | Abstract, v3 | The PDF carries the NeurIPS 2024 footer |
| Debenedetti et al., arXiv:2503.18813 | verified | Abstract | None |
| Peters-Gill et al., arXiv:2610.05640 | verified | PDF pp. 1, 7, 10, 12 | None |
| Tan et al., arXiv:2508.17450 | verified | Abstract; PDF p. 6, v3 | The 27.32 percent is on MMLU-Pro |

### #369 Decision rules under copying

| Source | Status | Locator | What differs |
| --- | --- | --- | --- |
| Douceur, "The Sybil Attack", IPTPS 2002 | verified | Full PDF p. 1 (Microsoft Research `IPTPS2002.pdf`) | None; "without a logically centralized authority" is verbatim in the abstract |
| Lalley and Weyl, AEA Papers and Proceedings 108, 2018 | verified, abstract only | AEA record page | None |
| Flanigan et al., Nature 596, 2021 | verified | PMC8387237 | None |
| Fish et al., arXiv:2309.01291 | verified | PDF p. 1 (v3); ACM EC 2024 venue confirmed via `sigecom.org` | The arXiv record alone does not state the venue; `sigecom.org` confirms ACM EC 2024 |
| Bara, arXiv:2609.01873 | verified | Abstract; PDF pp. 14, 19 | None |
| Berker et al., arXiv:2502.16973 | verified | Abstract | None |
| Lavi, arXiv:2504.01039 | verified | Title and full-text search | None; the word "Sybil" does not occur |

### #370 Agent-proposed research questions

| Source | Status | Locator | What differs |
| --- | --- | --- | --- |
| Israel et al., Annual Review of Public Health 19, 1998 | verified | pp. 177 to 180, 185 | None |
| Carroll et al., Data Science Journal 19, 2020 | verified | Abstract and section 1, publisher page | The DOAJ mirror returned 403 |
| Beesley, Frontiers in Sociology 10, 2025 | verified | Abstract and body | The text speaks of "external criteria of falsification" and "a realist ontology" |
| Anthropic, System Card: Claude Opus 4 and Claude Sonnet 4, May 2025 | verified | Section 5.3, p. 54 | The wording is stances that "shift dramatically with conversational context"; "suggestibility" is the issue's word. The passage reports an external assessment by Eleos AI Research |
| Long et al., "Studying AI Welfare Empirically", 1 July 2026 | verified, abstract only | Report page | None |
| Si, Yang, Hashimoto, ICLR 2025 | verified | Full PDF `arXiv:2409.04109` pp. 1, 33 and ICLR 2025 page | None; novelty, feasibility rubric (p. 33), LLM self-evaluation failures, and lack of generation diversity verified in full text |

### Source follow-up, 2026-12-10

- The repository review recovered the indexed Article 12 passage for #353 and #356 and the Finnish chapter via the university repository for #359. One cited reference remains unreached, the Britannica entry on peculium in #359. A fresh direct request failed. Its claims about purchase of freedom remain unverified here.
- Thirteen rows remain abstract only or record page only, and nine more rest on index or short extracts (Series and Nilsson for two issues, ten Cate 2013, Holzhausen 2017, OECD DAF/COMP/WD(2026)67, Te Awa Tupua Act 2017, N.Y. Civil Rights Law 52-c, Long, Sebo and Sims, and Bryson et al.).
- Previously unconfirmed venues for Binder et al. (ICLR 2025, #364) and Fish et al. (ACM EC 2024, #369) are now confirmed against conference records.
- Sample-size calculations across all 18 issues (#353 to #370), including the four points previously left open (#354, #359, #362, #366), are now recomputed and documented in [Sample size check](#sample-size-check).

## What this page does not do

It does not authorize a run, publish a result, enroll anyone, or change the wire protocol. The record shapes in these proposals are optional bookkeeping above the floor. Website publication of any part of this queue is a separate, owner-gated deploy.
