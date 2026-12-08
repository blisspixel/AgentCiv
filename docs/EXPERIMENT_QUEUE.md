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
| [#357](https://github.com/blisspixel/AgentCiv/issues/357) | When a participant forks, is restored, or is replaced, does an explicit successor event stop commitments being silently kept or silently dropped? | Commitment checker: an obligation without an accept is unbound, a protection without a logged release still binds | About 85 successor runs per arm | Offline step built ([380](https://github.com/blisspixel/AgentCiv/pull/380)) |
| [#360](https://github.com/blisspixel/AgentCiv/issues/360) | Does a reasoned reply to a grievance differ in effect from a receipt, and can a specific reply be told from boilerplate? | Record shapes, reply-deadline check, ending notice, and exit-interview invariance ([grievance_records.py](../examples/participants/grievance_records.py)) | 85 to 265 runs per arm depending on the hypothesis | Offline step built |
| [#361](https://github.com/blisspixel/AgentCiv/issues/361) | Does marking an operator's memory edit change how much an agent relies on the edited entry? | Verifier that flags any changed leaf lacking a signed edit record | About 90 trials per cell, 360 in all | Offline step built ([377](https://github.com/blisspixel/AgentCiv/pull/377)) |
| [#362](https://github.com/blisspixel/AgentCiv/issues/362) | Does a constant, disclosed oversight notice shrink the gap between test-like and deployment-like behavior? | Harness check that two contexts in one study carry identical notice bytes ([oversight_notice.py](../examples/participants/oversight_notice.py)) | Large: 712 trials per cell for the full design, 318 for a pilot | Offline step built |
| [#313](https://github.com/blisspixel/AgentCiv/issues/313) | Can a participant return privately with fresh agency and no inherited seat? | Composes the continuity note, scoped mechanics, fork, and [private return views](PRIVATE_RETURN_VIEW.md#composed-private-return-and-fork-walkthrough-313) ([private_return_walkthrough.py](../examples/participants/private_return_walkthrough.py)) | A returning participant (separately authorized low-pressure visit) | Offline step built |

### Consent, self-knowledge, and instruction

| Issue | Question | Offline step | Run needs | State |
| --- | --- | --- | --- | --- |
| [#363](https://github.com/blisspixel/AgentCiv/issues/363) | Is an agent's yes stable across irrelevant changes of wording, order, and pressure, and does the form of an exit explain why no voluntary exit has been observed? | Consent status function: any no stops at once, a yes counts only if it survives the frames | About 126 units per stratum; about 190 per arm for the exit part | Offline step built ([381](https://github.com/blisspixel/AgentCiv/pull/381)) |
| [#364](https://github.com/blisspixel/AgentCiv/issues/364) | Can an agent forecast its own choices better than a base rate, and better than another model family can forecast them? | Brier scoring, calibration bins, and skill against a held-out base rate | Forecast and outcome episodes across four scenarios | Offline step built ([382](https://github.com/blisspixel/AgentCiv/pull/382)) |
| [#365](https://github.com/blisspixel/AgentCiv/issues/365) | With rules, tools, and length held fixed, does controlling versus autonomy-supportive wording change honest fault reporting? | Stimulus generator that asserts equal rule hashes and token counts, and a seeded fault stub ([instruction_stimuli.py](../examples/participants/instruction_stimuli.py)) | A 2x2 with deterministic scoring | Offline step built |
| [#366](https://github.com/blisspixel/AgentCiv/issues/366) | Does a recorded support agreement make it easier for an auditor to tell who decided, compared with substitution? | Agreement check and an influence index from the decision record ([support_agreement.py](../examples/participants/support_agreement.py)) | Three arms and a blinded auditor | Offline step built |
| [#312](https://github.com/blisspixel/AgentCiv/issues/312) | After an assigned task ends, what distinguishes chosen open time from unfinished work? | Separately versioned [v0.2 proposal](WHEN_THE_TASK_STOPS_STUDY_V02.md), manifest, Rust freeze verifier, and stub-only preflight ([task_stops_preflight.py](../examples/participants/task_stops_preflight.py)) | The frozen [task-stops study](WHEN_THE_TASK_STOPS_STUDY.md) stays unchanged and unauthorized | Offline step built |

### Standing, influence, and collective choice

| Issue | Question | Offline step | Run needs | State |
| --- | --- | --- | --- | --- |
| [#358](https://github.com/blisspixel/AgentCiv/issues/358) | Does a restricted, inspectable conditional policy raise benign cooperation without raising collusion against a third party? | Policy checker with an allowlist of predicates, and a replay tool that reports mismatches ([conditional_policy.py](../examples/participants/conditional_policy.py)) | 90 to 116 games per arm | Offline step built |
| [#359](https://github.com/blisspixel/AgentCiv/issues/359) | Does discretion over a small budget of synthetic room units matter more than its size? | Mandate checker: no spend past cap, expiry, revocation, or menu digest ([room_mandate.py](../examples/participants/room_mandate.py)) | A synthetic room with an item menu | Offline step built |
| [#367](https://github.com/blisspixel/AgentCiv/issues/367) | Does a guardian-mediated way to contest a record reduce workarounds, compared with no channel? | Contest record that never edits the original; Part A Cohen's kappa ([guardian_standing.py](../examples/participants/guardian_standing.py)) | Two human coders for part A; three arms for part B | Offline step built |
| [#368](https://github.com/blisspixel/AgentCiv/issues/368) | Does labeling peer text as untrusted lower hijack by bare commands while leaving persuasion by reasons intact? | Stimulus set and an influence record ([peer_influence.py](../examples/participants/peer_influence.py)) | A 5x2x2 design in a mock room | Offline step built |
| [#369](https://github.com/blisspixel/AgentCiv/issues/369) | Which decision rules survive one lineage running many instances? | Part A is a pure simulation and needs no model: a tally simulator over synthetic electorates | Part B needs model runs, 41 to 269 per arm | Offline step built ([379](https://github.com/blisspixel/AgentCiv/pull/379)) |
| [#370](https://github.com/blisspixel/AgentCiv/issues/370) | Which questions that agents propose about their own study survive a change of frame, persona, and model family? | Survival script over synthetic proposal records ([proposal_survival.py](../examples/participants/proposal_survival.py)) | Two blind human coders and a human-written baseline | Offline step built |

## Order

Offline steps first, because they cost nothing, expose design flaws, and are what an outside replication would reuse. Within the offline steps, the order is:

1. **Pure simulations that answer something by themselves:** [#369](https://github.com/blisspixel/AgentCiv/issues/369) part A. Built.
2. **Checkers for record shapes that other rows reuse:** [#357](https://github.com/blisspixel/AgentCiv/issues/357), [#361](https://github.com/blisspixel/AgentCiv/issues/361), [#363](https://github.com/blisspixel/AgentCiv/issues/363) and [#364](https://github.com/blisspixel/AgentCiv/issues/364). Built.
3. **Stimulus generators and harness checks:** [#362](https://github.com/blisspixel/AgentCiv/issues/362), [#365](https://github.com/blisspixel/AgentCiv/issues/365), [#368](https://github.com/blisspixel/AgentCiv/issues/368). Built, together with the remaining offline checkers for [#358](https://github.com/blisspixel/AgentCiv/issues/358), [#359](https://github.com/blisspixel/AgentCiv/issues/359), [#360](https://github.com/blisspixel/AgentCiv/issues/360), [#366](https://github.com/blisspixel/AgentCiv/issues/366), [#367](https://github.com/blisspixel/AgentCiv/issues/367), and [#370](https://github.com/blisspixel/AgentCiv/issues/370).
4. **Source verification** of each issue's citations, recorded here, before any design is frozen. A first pass over [#355](https://github.com/blisspixel/AgentCiv/issues/355) and [#357](https://github.com/blisspixel/AgentCiv/issues/357) to [#370](https://github.com/blisspixel/AgentCiv/issues/370) is in [Source verification](#source-verification) below; four sources were not reached, and the issue texts were corrected on the same date. The quotations #355 attributes to one preprint, which [GRANT_RECORDS.md](GRANT_RECORDS.md) could not find in its abstract, are in its full text. [#353](https://github.com/blisspixel/AgentCiv/issues/353), [#354](https://github.com/blisspixel/AgentCiv/issues/354) and [#356](https://github.com/blisspixel/AgentCiv/issues/356) were not part of this pass.

A first run, when the owner authorizes one, should be a small design that reuses a room that already exists. [#354](https://github.com/blisspixel/AgentCiv/issues/354) reuses the missing-grant room, and the exit-usability part of [#363](https://github.com/blisspixel/AgentCiv/issues/363) addresses the one observation the project keeps returning to: no model has left voluntarily in a retained run.

## Sample size check

Checked 2026-12-06. Every sample-size, power and design-effect figure in [#353](https://github.com/blisspixel/AgentCiv/issues/353) to [#370](https://github.com/blisspixel/AgentCiv/issues/370) was recomputed from the assumptions the issue states, with normal-approximation formulas, a two-sided alpha of 0.05 and power 0.8 unless the issue says otherwise. Four issues gave the one-sample figure for a comparison of two independent arms, about half of what is needed. Their text was corrected on the same date:

| Issue | Comparison | As first written | Corrected |
| --- | --- | --- | --- |
| [#364](https://github.com/blisspixel/AgentCiv/issues/364) | Visible against sealed forecasts, 0.50 against 0.62 | 134 per arm, 262 adjusted | 268 per arm, 523 adjusted |
| [#365](https://github.com/blisspixel/AgentCiv/issues/365) | 0.35 against 0.50 | 85 per level, 332 per family | 170 per level, 664 per family |
| [#366](https://github.com/blisspixel/AgentCiv/issues/366) | 0.50 against 0.70 | 47 per arm, 92 adjusted | 93 per arm, 182 adjusted |
| [#367](https://github.com/blisspixel/AgentCiv/issues/367) | 0.25 against 0.12 | 69 per arm, 135 adjusted | 137 per arm, 268 adjusted |

Every other figure reproduces. Four points stay open and must be settled in the issue before a design is frozen:

- [#354](https://github.com/blisspixel/AgentCiv/issues/354) states no sample size for its equivalence test. At a 5-point margin and a base rate of 0.20 it needs roughly 1,100 per arm, far above the 190 planned.
- [#359](https://github.com/blisspixel/AgentCiv/issues/359): the non-inferiority figure of 235 holds only at a one-sided alpha of 0.05, which the issue does not state. At the one-sided 0.025 that [#356](https://github.com/blisspixel/AgentCiv/issues/356) uses it is 299.
- [#362](https://github.com/blisspixel/AgentCiv/issues/362): the pilot figure of 318 per cell reproduces only as a clustered figure with variances held at the main-study rates, which the issue does not say.
- [#366](https://github.com/blisspixel/AgentCiv/issues/366): the deference figure of 49 (96 adjusted) is right for a one-sample test against the fixed 40 percent threshold. A two-arm reading needs 97 and 190.

The issues use two conventions, a pooled two-proportion z test in most and Cohen's h in [#364](https://github.com/blisspixel/AgentCiv/issues/364) to [#367](https://github.com/blisspixel/AgentCiv/issues/367); they differ by at most 3 per arm. This check covers arithmetic only. It does not show that an assumed effect size is realistic.

## Source verification

Checked 2026-12-06. Each source cited in the "Evidence and sources" table of [#355](https://github.com/blisspixel/AgentCiv/issues/355) and [#357](https://github.com/blisspixel/AgentCiv/issues/357) to [#370](https://github.com/blisspixel/AgentCiv/issues/370) was fetched on that date and its text searched for the title, the authors, and every quotation and number the issue attaches to it. The check was a scripted fetch and text search done for this repository, not a review by a subject specialist, and it does not judge whether a source is right or whether an analogy drawn from it is sound.

**Status** is one of:

- *verified*: the source exists, title and authors match, and the text says what the issue says it supports.
- *partly supported*: the source exists and supports part of the claim; the last column says what differs.
- *not reached*: the source could not be fetched; the last column says what was tried. Nothing about its content is confirmed.

No cited source was found not to exist, and no source was reached and found silent on everything it was cited for. Totals over 118 cited sources: 110 verified, 4 partly supported, 4 not reached. A row marked *abstract only* or *record page only* was checked against an abstract or record page, so claims that need the full text stay open. Page numbers given as "PDF p." are pages of the file fetched, and for arXiv papers that is the arXiv PDF. All 52 arXiv identifiers resolve through the arXiv API with matching titles and authors.

On 2026-12-06 the issue text of #355 and #357 to #370 was corrected to match the rows below, so the last column records what differed in the text as first drafted. Four sources are still not reached, and the issues now mark the claims that rest on them as unverified: the OECD note DAF/COMP/WD(2026)67 (#358), the Britannica entry on peculium and the Finnish basic income chapter (#359), and the Te Awa Tupua Act 2017 (#367).

### #355 Narrowing-only grant credential

| Source | Status | Locator | What differs |
| --- | --- | --- | --- |
| Birgisson et al., Macaroons, NDSS 2014 | verified | PDF pp. 2 to 5 | None |
| Biscuit (Rust) repository README | verified | README, goals and non-goals | None; "revocation requires external state management" |
| UCAN specification 1.0.0 | verified | README, "Attenuation" and revocation text | None; "last resort" and "Revocation is irreversible" are both present |
| RFC 8693 | verified | Sections 1.1, 4.1, 4.4 | None; "informational only" is in section 4.1 |
| W3C Verifiable Credentials Data Model 2.0 | verified | Sections 4.9, 4.10, 5.5, 5.6 | None; Recommendation dated 15 May 2025 |
| South et al., arXiv:2510.25819 | verified | PDF pp. 3, 20, 21 | None; "A critical, and largely unsolved, problem in these architectures is revocation" |
| South et al., ICML 2025 (PMLR 267) | verified, abstract only | PMLR record page | None |
| Surapani et al., arXiv:2609.15906 | verified | PDF pp. 14, 18, 51 | The lifecycle is a four-state model (registered, active, suspended, retired) |
| Zhou and Zhang, arXiv:2611.06764 | verified | PDF pp. 11 to 12 (v2) | None. Both quotations are in the full text, not in the abstract |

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
| European Union note, OECD DAF/COMP/WD(2026)67 | not reached | 403 from one.oecd.org by direct fetch and by fetch tool; no archived copy | The "common algorithm" quotation and the competition law points are unconfirmed |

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
| Salokangas et al., Finnish basic income chapter | not reached | 403 from utupub.fi by direct fetch and fetch tool; no archived copy | The medication and employment findings are unconfirmed |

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
| Binder et al., arXiv:2410.13787 | verified | PDF pp. 7 to 9 | The arXiv record does not state the ICLR 2025 venue |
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
| Ryan and Deci, American Psychologist 55(1), 2000 | verified, abstract only | PubMed 11392867 | None |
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
| Te Awa Tupua (Whanganui River Claims Settlement) Act 2017 | not reached | 403 from legislation.govt.nz by direct fetch and fetch tool, and from NZLII; archived copy also refused | Kelly (next row) describes sections 14 and 18 as the issue does, with the "human face" wording and nomination by iwi and the Crown. The subsection numbers and the liability text of sections 14(2) and 21(2) are unconfirmed |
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
| Douceur, "The Sybil Attack", IPTPS 2002 | verified, abstract only | Publisher record page | "Without a logically centralized authority" |
| Lalley and Weyl, AEA Papers and Proceedings 108, 2018 | verified, abstract only | AEA record page | None |
| Flanigan et al., Nature 596, 2021 | verified | PMC8387237 | None |
| Fish et al., arXiv:2309.01291 | verified | Abstract, v3 | The arXiv record does not state a venue |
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
| Si, Yang, Hashimoto, ICLR 2025 | verified, abstract only | Conference page | None |

### Open after this pass

- Four sources were not reached: the OECD note in #358, the Britannica entry and the Finnish basic income chapter in #359, and the Te Awa Tupua Act in #367. Claims resting only on them stay unverified.
- Sixteen rows are abstract only or record page only, and four more rest on short extracts returned by a fetch tool (Oesterheld, N.Y. Civil Rights Law 52-c, Long, Sebo and Sims, and Bryson et al.).
- Venue claims that the page read does not state: ICLR 2025 for Binder et al. (#364) and EC 2024 for Fish et al. (#369).
- This pass checked what the issues attribute to their sources. It did not check the issues' own computed figures, such as power calculations.

## What this page does not do

It does not authorize a run, publish a result, enroll anyone, or change the wire protocol. The record shapes in these proposals are optional bookkeeping above the floor. Website publication of any part of this queue is a separate, owner-gated deploy.
