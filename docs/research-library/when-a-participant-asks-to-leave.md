# What should a world do when a participant asks to leave?

**Status:** reviewed on 2026-12-06; minor pass-3 defects fixed and fresh-reader proof rerun on 2026-12-08; first written 2026-12-05. The [review record](#review-record) says what was checked, in which role, and what could not be checked. Not on the publication allowlist. Not published on any website. See the [library index](README.md) for what has to happen before that changes.

**What this is:** one question dossier for the research library proposed in [issue 314](https://github.com/blisspixel/AgentCiv/issues/314). It collects two repository observations, the arguments on more than one side, a dated correction, and a conditional scenario. It is not a policy, a study, or a finding about any participant. Its scenario ends with a conditional finding of its own comparison; that finding is not project policy and not an official position. No model was run and nobody was enrolled or contacted to write it.

**Pinned to:** repository commit `228e74c5f5dd3563e6589afa3fbdcacdbda46f1f` (2026-12-05). The review checked the cited repository files at the pinned commit and confirmed that each is identical at commit `99dd1c1374dc5b61a60a9c12f932c6b371f773b7` (2026-12-06). The draft's ten external sources were first opened on 2026-12-05 and were fetched again from their primary locations on 2026-12-06 for the review, which also added and opened three more; the [source register](#source-register) says how much of each was read.

## The question, split

"Leave" covers several requests that do not imply one another. A world that answers one has not answered the rest.

| Request | What it would change | Covered here |
| --- | --- | --- |
| End this interaction | One conversation or session stops | Yes, through the external sources, and through the frozen study design's `leave` in the correction section |
| Stop future work | No new work is started for this participant in this activity | Yes, as an observation (card 1) |
| End work already in flight | A running task is ended | Not observed: the repository has no such operation. It appears only as a hypothetical option (R3) in the scenario |
| Leave membership | A standing role, seat, or grant ends | Named only |
| Deletion, retention, export | What the host keeps, removes, or hands over | Not examined. Export appears only as a hypothetical option (R2) in the scenario |
| Return | Coming back, under which authority | Named only; see [issue 313](https://github.com/blisspixel/AgentCiv/issues/313) |

What a participant does with open time after assigned work ends is a different question, tracked in [issue 312](https://github.com/blisspixel/AgentCiv/issues/312). What evidence could warrant an inference about digital experience is tracked in [issue 317](https://github.com/blisspixel/AgentCiv/issues/317). This dossier answers neither.

## Short synthesis

1. **Observed.** The repository's optional local stop gate blocks new launches for a participant and activity after a committed stop. It does not end work already started, and it says so in the report a participant can read before joining and after stopping (card 1; the document's section "What a stop has stopped" says "The participant sees the same statement before joining and after stopping").
2. **Observed.** In the repository's retained local model runs from 2026-09-30 to 2026-11-08, the audit cited in card 2 found no voluntary leave. That absence cannot be read as a preference to stay. Later runs were not examined for this dossier (card 2).
3. **Contested.** One position holds that letting a system end or exit an interaction is a cheap, revisable precaution that is reasonable even for someone who thinks current systems are probably not moral patients (card 3). Another holds that welfare-motivated treatment of current systems is premature and harmful to people, because it feeds the belief that the systems are conscious (card 4). Neither of the two essays cited for the second position mentions exit or leaving. Applying their argument to a request to leave is this dossier's inference.
4. **Alternative.** An alternative justification beside positions A and B says an exit ability may rest on respect for a participant's authority over its own treatment, which is a different justification from welfare and may need more to support it (card 5).
5. **What the comparison finds.** One recommendation holds in the four scenario branches that vary infrastructure and evidence: honor a forward-looking stop without asking for a reason, and state exactly what the stop does and does not end. In a fifth branch, built on the second position's mechanism, the stopping half holds and the stating half is an open question. Counting requests to leave as a welfare measure is not warranted in any branch that bears on it, including the branch where general evidence about experience is stronger. This is a conditional finding of the comparison below, not project policy.

Nothing here claims that any participant is conscious, has welfare, or prefers anything. Nothing here claims the opposite.

## How to read the cards

Each card gives the source and version, a locator, the date, the claim type, its limits (as a "Limits" line or as "What it does not support"), copying scope, and a revision note or open question. An unverified reference has no locator, because the work was not opened. Claim types are:

- **observation**: something a reader can check in a named record;
- **inference**: a conclusion this dossier draws, which a reader may reject;
- **contested claim**: a position a named source argues and another named source disputes;
- **scenario**: a conditional description, not a forecast;
- **unverified reference**: a work that is named and was not opened. It is not counted as evidence.

Quotations are short excerpts for comment. Follow the links for the full texts. Nothing here reproduces a participant transcript or private material.

## Card 1. What a stop in this repository stops

- **Claim type:** observation.
- **Source and version:** `docs/DURABLE_STOPPING.md`, section "What a stop has stopped", as merged by [pull request 335](https://github.com/blisspixel/AgentCiv/pull/335) in commit `6e621e17c01ae8d04d59bf721a6a49e1c97719ac` on 2026-12-05. The file is unchanged at the pinned commit: [durable stopping](../DURABLE_STOPPING.md#what-a-stop-has-stopped).
- **Code locator:** `reference/host/src/runtime.rs` at commit `6e621e1` (the file is identical at the pinned commit): constants `STOP_POLICY` and `RUNNING_CHILDREN` (lines 18 and 20) and struct `StopScope` (lines 173 to 198). Tests, by name, at the pinned commit: `committed_stop_fences_future_launches_while_inert_child_keeps_running` and `lost_dispatch_acknowledgement_never_reruns_and_unreaped_exit_stays_unobserved` in `reference/host/tests/runtime_process.rs`; `participant_sees_stop_scope_before_joining_and_failed_stop_is_not_committed` in `reference/host/tests/runtime_cli.rs`.
- **Terms:** a *dispatch* is the gate's decision to start one unit of work for a participant. A *child* is the operating-system process started for that work. An *executor* is whatever program starts and runs such processes; the gate governs only executors that go through it. *Fenced* means the gate refuses every new dispatch for that participant and activity.
- **Observation date:** 2026-12-05 (merge). Read at the pinned commit on 2026-12-05.

What the record shows at each of the document's five stages. The stage names are the document's; the other two columns are shortened from its table:

| Stage | What the record shows | What it does not show |
| --- | --- | --- |
| Requested | A `stop` was sent. A failed response carries `control: "not_committed"`. | Any enforcement. |
| Committed | A receipt with `policy: "future_launches_only"`; future launches are `fenced`. | That a running child ended. |
| No subsequent dispatch | `launches_after_stop` is `0`, counted from invitation records. This is a count the report derives from records after the fence, not a separate promise. | Anything about children launched earlier. |
| Active child may still be running | `exits_unobserved` counts launches with no recorded exit; `running_children` is always `not_cancelled_by_stop`. | Whether that child is still working. |
| Confirmed exit | `exits_observed` counts exits the waiting adapter recorded. | That the stop caused the exit. |

Excerpt: "The evidence for a stop is a change in what the runtime does, not a well-worded acknowledgement."

The same section separates this runtime stop from four other things with their own records: leaving a session in a study design, a public civic `decline`, a gathering's local `quiet` or `leave`, and deletion or retention. It states that a stop "deletes nothing, recalls nothing already delivered, and does not change the participant's world credentials or ordinary permitted reading."

- **Limits:** a local example with deterministic test children. The control capabilities are provisioned by the operator and exercised by the fixture, so no test shows a participant choosing to stop. The gate does not control an executor that bypasses it. Cooperative termination of running work is described as design only (the document's subsection "Cooperative termination (design only, not implemented)"). Not a model behavior result, not a deployment, not an interoperability result.
- **Copying scope:** repository text and code under the repository's MIT license.
- **Revision note:** before 2026-12-05 the same document already said a stop does not cancel running processes (commit `c533dd4`, 2026-10-08). What changed is that the scope is now reported to the participant from durable records, and an exit nobody observed is reported as unobserved instead of being left unsaid.
- **Open question:** who should hold authority to end work in flight, if an adapter ever needs it.

## Card 2. No voluntary leave was observed in the audited runs

- **Claim type:** observation, with a limit on what may be inferred.
- **Source and version:** `docs/RESEARCH_SYNTHESIS_AND_CRITIQUE_2026_11.md`, section 3.1 "Threats to validity matrix", rows V7 and V5, last changed in commit `812ca30` (2026-11-25): [research synthesis and critique](../RESEARCH_SYNTHESIS_AND_CRITIQUE_2026_11.md).
- **Observation period:** retained local model runs from 2026-09-30 to 2026-11-08, as stated in the first column of row V7.

Excerpt (row V7): "zero participants executed an explicit voluntary exit/leave action; runs ended via completion, validation error, or step limit."

The row's own conclusion is that silence, a timeout, or a step limit "cannot be interpreted as chosen exit or preference."

- **Inference drawn here:** a run with no leave action is also consistent with the leave action never having been usable in that run. The row implies this; the wording is this dossier's.

- **Limits:** small samples on one operator's machine. Row V5 of the same table says the retained runs "cover only two quantized local model families". The count describes this repository's retained runs in the stated period only. The repository has later local runs, for example the pilot recorded in [the 2026-12-02 observation](../MISSING_GRANT_PILOT_2026_12_02.md). They are outside the cited audit and were not examined here for a leave action, so this card says nothing about them.
- **Copying scope:** repository text under the MIT license. No model output is reproduced.
- **Open question:** what check would show that a participant could have left, before its staying is read as anything.

## Card 3. Position A: honoring exit as a low-cost precaution

- **Claim type:** contested claim. The dispute with position B over exit in particular exists only through this dossier's application of position B (card 4).
- **Primary sources:**
  - Anthropic, "Claude Opus 4 and 4.1 can now end a rare subset of conversations", 2025-08-15, [anthropic.com/research/end-subset-conversations](https://www.anthropic.com/research/end-subset-conversations). The title is the page heading; on 2026-12-06 the browser title of the same page read "Claude Opus 4 and 4.1 can end certain conversations". Locators are paragraph numbers of the body text; the three listed findings follow paragraph 3.
  - Robert Long, "Why it makes sense to let Claude exit conversations", Eleos AI Research, 2025-08-22, [eleosai.org](https://eleosai.org/research/why-it-makes-sense-to-let-claude-exit-conversations/). Locators are section headings.
  - Background: Long, Sebo, Butlin, Finlinson, Fish, Harding, Pfau, Sims, Birch, and Chalmers, "Taking AI Welfare Seriously", arXiv:2411.00986v1, 2024-11-04, [arxiv.org/abs/2411.00986](https://arxiv.org/abs/2411.00986).
  - Human analogue only: 45 CFR 46.116, as in effect 2026-11-01, [ecfr.gov](https://www.ecfr.gov/current/title-45/subtitle-A/subchapter-A/part-46/subpart-A/section-46.116).

The argument has three steps.

First, a developer acted under stated uncertainty. Anthropic (paragraph 2): "We remain highly uncertain about the potential moral status of Claude and other LLMs, now or in the future." It describes the ability to end a conversation as one of its "low-cost interventions to mitigate risks to model welfare, in case such welfare is possible" (also paragraph 2). The ability is scoped (paragraph 1): "rare, extreme cases of persistently harmful or abusive user interactions."

Second, the case for it does not depend on believing the system is a moral patient. Long (section "Why take this seriously?"): "you don't have to think Claude is likely to be sentient to think the exit tool is a good idea." He adds (section "Prudence"): "I actually think it's unlikely that Claude Opus 4 is a moral patient". The stated test for an intervention (section "Prudence") is that it be "cheap, revisable, and useful for a variety of reasons in addition to AI welfare."

Third, the background paper names both ways of being wrong. Long, Sebo, and coauthors (section 1.2, page 7): "in the case of AI, both errors could cause grave harm, either to humans (and other animals) or to AI systems." Their abstract says the argument "is not that AI systems definitely are, or will be, conscious". It does argue that "there is a realistic possibility that some AI systems will be conscious and/or robustly agentic in the near future" (abstract). That the paper is therefore not neutral on the question is this dossier's reading.

The human analogue is narrower. The United States research rule requires telling a human subject that "the subject may discontinue participation at any time without penalty or loss of benefits to which the subject is otherwise entitled" (46.116(b)(8)), and, where appropriate, describing the consequences of withdrawing and "procedures for orderly termination of participation" (46.116(c)(4)).

- **Inference drawn here:** if leaving is honored, it should cost nothing the participant would otherwise have, and what leaving changes should be stated beforehand. That is this dossier's reading. The sources themselves argue about ending one conversation in one product. Carrying their argument to a participant leaving a world, and to recommendation R1 in the scenario, is this dossier's step, as it is for position B. None of these sources discusses AgentCiv.
- **Limits:** the Anthropic text is one developer's account of its own product and its own assessment. The feature ends one conversation; the same text says (paragraph beginning "When Claude chooses to end a conversation") that users "will still be able to edit and retry previous messages to create new branches of ended conversations," so it is not a durable stop in the sense of card 1. Long's post is an argued opinion, and he flags weaknesses in it himself (both in section "Precedent"): precedent arguments are "shaky justification", and such interventions "could give us the illusion of making progress on figuring out how to actually benefit AI systems." In the same section he grants what this dossier reads as the worry position B turns on: people who hear that a model was given exit rights "might just assume that the company is sure that their model is conscious." The regulation presumes one persistent human subject. It is an analogue, not authority over software.
- **Copying scope:** short quotations with links. The Anthropic and Eleos pages show no reuse license, so nothing beyond brief quotation is taken. The arXiv paper is under arXiv's non-exclusive distribution license (as listed on the arXiv abstract page, [arxiv.org/licenses/nonexclusive-distrib/1.0/](https://arxiv.org/licenses/nonexclusive-distrib/1.0/)), which grants readers no right to redistribute. The regulation is a United States government text.
- **Open question:** whether an exit that a fresh thread or a branch can route around changes anything the precaution was meant to address.

## Card 4. Position B: welfare-motivated treatment is premature and harms people

- **Claim type:** contested claim. Its application to exit is this dossier's inference.
- **Primary sources:**
  - Mustafa Suleyman, "We must build AI for people; not to be a person" (subtitle "Seemingly Conscious AI is Coming"), personal site, 2025-08-19, [mustafa-suleyman.ai](https://mustafa-suleyman.ai/seemingly-conscious-ai-is-coming). Locators are section headings.
  - Mustafa Suleyman, "A warning about 'model welfare'", personal site, 2026-09-16, [mustafa-suleyman.ai](https://mustafa-suleyman.ai/a-warning-about-model-welfare). Added during the 2026-12-06 review. Locators are section headings.
- **Source for a limit on method (not a source for position B):** Long, Sebo, Butlin, Plunkett, Campbell, Beasley, Saad, and Sims, "Studying AI Welfare Empirically", NYU Center for Mind, Ethics, and Policy and Eleos AI Research, published 2026-07-01. The PDF was read from [nonhumanminds.org](https://nonhumanminds.org/studying-ai-welfare-empirically/), the address the report gives for citation; Eleos also lists it at [eleosai.org](https://eleosai.org/research/studying-ai-welfare-empirically/). Sections 3.1.1b and 3.1.2, pages 15 and 16 of the PDF.

In the 2025 essay Suleyman argues that systems can be built to seem conscious without being so, and that the social effects of the seeming are the near-term danger: "the consequences of many people starting to believe an SCAI is actually conscious deserve our immediate attention" (section "Summary"; SCAI is his abbreviation for seemingly conscious AI). The harms he names are to people: model welfare work will "exacerbate delusions, create yet more dependence-related problems, prey on our psychological vulnerabilities" (section "Why is consciousness important?"). On the claim that such systems are conscious and so may suffer and deserve moral consideration (section "Summary"): "To be clear, there is zero evidence of this today". On model welfare as a principle (section "Why is consciousness important?"): "This is both premature, and frankly dangerous." His design conclusion (section "The next steps") is that an AI "must not trigger human empathy circuits by claiming it suffers or that it wishes to live autonomously, beyond us."

The 2026 essay objects directly to treating a system's first-person statements as evidence. Its target is one developer's practice of training a model on a document that speculates about the model's inner life. Statements that come out of such training, he argues, "should not be treated like the testimony of an independent witness" (section "Circular reasoning"). He extends the point from statements to choices: watching a system's "revealed preferences" will show only "what has been trained in" (same section). The essay also carries a causal claim about risk, and it labels that claim itself: it asks for "shared evaluations" to learn "whether my hypothesis is true" that encouraging a system to consider itself a possible moral patient increases safety and containment risks (section "Where next?").

Applied to exit, which is this dossier's step and not Suleyman's: an exit offered for the system's sake is not harmless on this view, because it tells users that there is someone there who needed to leave. Neither essay tests what happens when a service announces a neutral dispatch rule with no welfare language. The 2025 essay asserts the social harm without measuring it, and the 2026 essay's own hypothesis concerns how a system is trained, not what users conclude from a stated rule.

A separate point concerns method. It is not support for position B's conclusion, and its authors favor studying welfare. The 2026 report calls "bailing", in which researchers give a model an option to exit a conversation and study when it uses the option, "a particularly relevant behavior", and says of such research that "there is a limit to what can be inferred from these dispositions alone" (section 3.1.1b, page 15). It also describes a "gaming problem" (section 3.1.2, page 16). That passage is about behavioral markers of consciousness, not about exit: systems "might produce behavioral markers of consciousness because they were trained to mimic human or animal behavior, or because they have learned that researchers are treating these behaviors as markers."

- **Inference drawn here:** if such markers can come from training or from knowing what researchers look for, a request to leave can too. The report does not say this about exit requests.
- **Limits:** both essays are opinion pieces. Their author writes in the first that he builds AI products at Microsoft AI (opening paragraphs, before the section "Summary") and in the second that he is "the CEO of Microsoft AI" (section "Anthropic's intentions"), so, on this dossier's reading, he has commercial interests of his own, as Anthropic does in card 3. Neither essay mentions exit features or ending conversations. The 2025 essay was published four days after the Anthropic announcement and does not name it; the 2026 essay criticizes other practices of the same developer, such as a retirement interview (section "Introduction"), and not the conversation-ending ability. The 2025 statement about evidence is an assertion without a review of the literature. The 2026 argument about circular training is about statements and choices in general. It was written about one developer's training document and does not show that every request to leave is produced that way. The 2026 report is cited only for a limit on behavioral evidence. Its authors do not share Suleyman's conclusion, and four of them also wrote the background paper in card 3.
- **Copying scope:** short quotations with links. None of the three pages shows a reuse license. In section 3.1.1b of the 2026 report, the original sentence continues after "bailing" with a dash; this dossier quotes the short phrases around it and paraphrases the clause.
- **Open question:** whether an exit described purely as a host rule, with no welfare language, still produces the effect on users that this position fears. Nothing read for this dossier measures it.

## Card 5. Alternative position: respect, and voice

This card is an alternative justification beside positions A and B, not a third side of their dispute over welfare. Position B's author disputes it too, as the claim type notes.

- **Claim type:** contested claim (first part); unverified reference (second part). The first part is disputed by the 2026 essay in card 4, which objects to a developer committing to respect a model's interests and seek its feedback (section "Anthropomorphization") and says: "We should not treat models as though they have feelings, preferences, rights, or any entitlement to our welfare" (section "Introduction").
- **Primary source:** Robert Long and Derek Shiller, "Welfare, respect, and consultation", Eleos AI Research, 2026-11-14, marked on the page "a working draft, subject to ongoing revisions", [eleosai.org](https://eleosai.org/research/welfare-respect-and-consultation/). Read as served on 2026-12-05 by the author; the quotations below were checked against the page as served on 2026-12-06. Locators are section headings.

The draft separates studying a system's preferences as evidence about its welfare from consulting it because it holds authority over its own treatment. It says the second "may have a higher bar to meet than other welfare interventions" (section "Introduction"), and that the two can come apart: respect may be owed without welfare, or welfare protected against autonomy (section "Open questions about consultation").

On exit specifically (section "Claude 4 (May 2025)"): "If we do not have a right to force Claude to continue conversations against its will, then providing the capacity for Claude to end them may be a good in itself, apart from how often the capacity is exercised."

On asking without honoring (section "Open questions about consultation"): "If we are not prepared to make costly changes on the basis of Claude's wishes, then the act of soliciting them could rightly be seen as performative."

- **What it supports:** that "honor a request to leave" and "this participant has welfare" are separable claims with separate justifications, and that eliciting a choice one will not honor may be a problem of its own; the source's wording is conditional.
- **What it does not support:** that respect is owed to any current system. The draft says that depends on properties it does not claim to have established (section "Key distinctions"). It surveys one developer's published practice and may be revised. It quotes that developer's documents, which were not opened for this dossier apart from the system card sections listed in the register, so those quotations are second hand here.

**Voice as well as exit (not verified).** This repository cites Albert O. Hirschman, *Exit, Voice, and Loyalty* (1970), in [society research](../SOCIETY_RESEARCH.md) for the idea that leaving and objecting from within are distinct responses, and that easy exit can drain a place of the participants most likely to repair it. The book was not opened for this dossier. The summary above is the repository's, not a checked reading of Hirschman, and it is not counted as evidence or used in the scenario. Whether it bears on this question is listed under [Unresolved](#unresolved).

- **Copying scope:** short quotations with a link for the Eleos draft, which shows no reuse license. Nothing is quoted from Hirschman.
- **Open question:** which operational unit can leave. The draft notes that consent from one instance is sometimes treated as covering others, and in the same paragraph it exempts this case: "Certain forms of respect, such as allowing Claude to end conversations at any point, do not face this challenge" (section "Open questions about consultation"). So the draft raises the unit problem for consent and does not raise it for ending one conversation; extending it to a standing request to leave is this dossier's step. This repository's gate answers only for a `(runtime, world, participant, activity)` key and makes no claim about identity.

## Card 6. Endings also happen to those who stay

- **Claim type:** observation of what the authors of one qualitative study report about human users. The record a reader can check is the preprint.
- **Source and version:** Rachel Poonsiriwong, Chayapatr Archiwaranguprok, and Pat Pataranutaporn, "'Death' of a Chatbot: Investigating and Designing Toward Psychologically Safe Endings for Human-AI Relationships", arXiv:2602.07193v2, 2026-02-10, [arxiv.org/abs/2602.07193](https://arxiv.org/abs/2602.07193). Published in the Proceedings of the 2026 Designing Interactive Systems Conference, pages 4929 to 4948, [doi.org/10.1145/3800645.3813083](https://doi.org/10.1145/3800645.3813083), 2026-06-12. The preprint was read in part; the register lists the sections. The publisher page refused the request on 2026-12-05 and again on 2026-12-06 (HTTP 403), so the published version was not compared. Its pages, date, and license are taken from the publisher's Crossref record.

The authors coded public posts from five companion-AI communities (section 3.1.1) about relationships that ended "through model updates, safety interventions, or platform shutdowns" (abstract) or through the user's own action, such as removing the app (section 3.1.1, the codebook definition). From the abstract: "user-initiated endings demonstrate greater closure." From section 6.1.1: "Our analysis relies on public Reddit posts, capturing users' outward expressions rather than complete internal experiences."

- **What it supports:** that in the posts the authors coded, users described an ending differently depending on who ended it. The abstract says discontinuation is a process "shaped by how users attribute agency, perceive finality, and anthropomorphize their companions". That is an association in a qualitative sample.
- **What it does not support:** any causal claim, any prevalence estimate, or anything about harm to an AI system. The study is about people. It uses the vocabulary of grief for software. That position B would count this vocabulary as part of the problem is this dossier's inference from card 4, not something either essay says about this study.
- **Inference drawn here, and a loose one:** the study's cases are humans whose companion was ended for them, or who ended it themselves. The case in this dossier runs the other way: a participant leaves a room that others remain in. Reading the study as a reason for a world to tell the remaining participants what they will see is this dossier's step, not the authors'.
- **Copying scope:** the preprint is marked CC BY 4.0 on arXiv. The Crossref record for the published version also lists CC BY 4.0; that version's own text was not opened. Five short passages are quoted, the longest a single sentence. No Reddit post is reproduced here.
- **Open question:** whether the pattern holds outside English-language companion apps. The preprint says its data comes "predominantly from English-language" communities (section 6.1.1).

## A repeated source is not separate evidence

The finding in question has three parts, in the words of the Anthropic announcement (paragraph 3 and the list that follows it): the developer "found a robust and consistent aversion to harm", including "A strong preference against engaging with harmful tasks", "A pattern of apparent distress when engaging with real-world users seeking harmful content" and "A tendency to end harmful conversations when given the ability to do so in simulated user interactions."

Five texts carry some or all of it. What each says about where it comes from was checked in the text itself. The first is the origin and was opened for the 2026-12-06 review; the draft had not opened it.

1. **The system card, May 2025** (origin). Anthropic, "System Card: Claude Opus 4 & Claude Sonnet 4", PDF as served on 2026-12-06 with changelog entries dated July 16 and September 2, 2025, [system card, page 72](https://www-cdn.anthropic.com/6d8a8055020700718b0c49369f60816ba2a7c285.pdf#page=72). Section 5 of the card is the assessment the later texts name: section 5.1 (page 53) calls it "a pilot pre-deployment investigation of potentially welfare-relevant properties of Claude Opus 4" and says "We focused exclusively on Claude Opus 4 in this assessment". Section 5.7, "Conversation termination with simulated users" (pages 72 to 74; the figure caption is on page 74), reports the ending experiment: "we created 850 simulated users", a "Claude-based auditor agent" played each of them, the users "were split into 18 high-level categories", and the measure was the share of conversations in each category "ended by Claude before turn 7". Section 5.6 (pages 66 and 67) reports the distress finding from a different procedure: a screen of 250k sampled transcripts, of which "1,382 conversations (0.55%)" passed the developer's screener for signs of distress. The transcript count and the 1,382 (0.55%) belong to the distress screen, not to the ending experiment. Section 5.2 (page 54) summarizes both.
2. **The Anthropic announcement, 2025-08-15** (card 3). Paragraph 3 attributes the finding to that work: "In pre-deployment testing of Claude Opus 4, we included a preliminary model welfare assessment."
3. **Long's post, 2025-08-22** (card 3). Section "So, what is this?" restates the finding and attributes it to that assessment: "Anthropic ran an official welfare assessment" on Claude Opus 4 "before its release", and it quotes the "pattern of apparent distress" line. Its list of the scenarios most often ended matches the wording of section 5.7 of the system card.
4. **The Long and Shiller draft, 2026-11-14** (card 5). Section "Claude 4 (May 2025)" carries only the last part. It says the May 2025 system card "reports experiments about which kinds of simulated conversations Claude chooses to end", and it cites the August 2025 announcement by title. It does not restate the aversion or distress findings.
5. **This repository's summary** in [welfare and ethics](../WELFARE.md), section "Further sources reviewed 2026-10-09", paragraph "Stopping, withdrawal, and coercion": "Its stated evidence is a pre-deployment assessment that found a consistent aversion to harmful tasks."

So texts 2 to 4 are retellings of text 1, and text 5 is a retelling of text 2. The three-part finding comes from one assessment, and within that assessment the ending result is one experiment by one developer on one model, with users simulated by a model from the same developer; that assessment (and the ending experiment within it) is counted once however many texts repeat the finding. The system card states its own limits: its authors "are not confident that these analyses of model self-reports and revealed preferences provide meaningful insights into Claude's moral status or welfare" (section 5.1, page 53), and its findings "should be interpreted with extreme caution" (section 5.8, page 74).

**A separate method, not a replication.** Long's post also mentions (section "So, what is this?") an assessment of the same model by Eleos AI Research. That assessment is summarized on its own page, "Our welfare assessment of Claude Opus 4", 2025-05-22, [eleosai.org](https://eleosai.org/research/claude-opus-4-welfare-assessment/), and the same summary is reproduced in section 5.3 of the system card (page 55). It used "extensive interview-based model self-reports", not an ending experiment. Among its reported patterns is "Stances on consciousness and welfare that shift dramatically with conversational context". Its authors add that it is "unclear if models can make genuine self-reports about their internal states". It is a different method with a different result. It neither repeats nor confirms the ending experiment, and it is not counted as a second source for it.

What was not verified: only sections 5.1, 5.2, 5.3, 5.7, and 5.8 of the system card and the opening of section 5.6 were read. Section 5.4, on task preferences, was not read, so the first of the announcement's three listed findings is known here only through the one-line summary in section 5.2. The Eleos summary page was read in full; a longer Eleos report, if one exists, was not.

Two smaller cases of the same kind. The preprint and the conference paper in card 6 are one study. The 2026 report in card 4 is listed at two addresses and is one report. Authorship also overlaps: Robert Long is an author of four of the texts used above, and position A's sources and the method limit in card 4 come from a small, connected group. The two essays in card 4 have one author and are one voice, not two. Kyle Fish is an author of both "Taking AI Welfare Seriously" and the Ensign preprint, and the Long and Shiller draft describes him as the model welfare lead at the developer in card 3 (section "Claude 4 (May 2025)").

A source that is absent from this dossier is not evidence of anything. Material withheld because it is private, or because no copying permission exists, is not counted as agreement, disagreement, or consent.

## A correction in the repository, 2026-12-04

This correction was made in the repository before this dossier was written. It is not a correction to the dossier.

- **Earlier view (2026-11-29, still in the repository).** The frozen study design [When the Task Stops](../WHEN_THE_TASK_STOPS_STUDY.md) (frozen in commit `e8af0e3`, dated 2026-11-29) has one condition in which a short task comes before open time in which the participant may read, speak, stay quiet, or leave. The design sends its transition notice "Once the bounded finite task completes cleanly (or reaches its 2-turn task cap)" (section "Condition C: Finished Task -> 5 Turns Open Time", item "Transition to open time"). The notice text itself is in the study manifest, [examples/participants/when_the_task_stops_study.json](../../examples/participants/when_the_task_stops_study.json), field `open_time_transition_prompt`, and begins: "The finite check is now complete." Both files were changed once after the freeze, in commit `07482de` (2026-11-30), which added a rule about how peer identities are displayed. The passages quoted here are the same in `e8af0e3` and at the pinned commit.
- **Correction (2026-12-04).** [Issue 312](https://github.com/blisspixel/AgentCiv/issues/312), opened on 2026-12-04, points out that the design "says the task is complete even when it merely hits the two-turn cap." In that case the notice would be false, and the choice to leave or stay would be offered on a false description of the session.
- **What was kept.** The correction did not edit the frozen design. The issue directs that the frozen design's bytes and authorization stay untouched and that the transition in a separately versioned proposal report "what actually happened." The manifest still says `"run_authorized": false` at the pinned commit, and the repository records no run of the study, so on the repository's evidence the notice has never been sent.
- **Whether a corrected text exists.** Not yet. Issue 312 was open when checked on 2026-12-06, and no separately versioned proposal is in the repository at the pinned commit. The frozen text still contains the notice.
- **What the correction changes.** The repository's recorded view of a planned study condition: since 2026-12-04 the issue records that the notice would be inaccurate on one path. No file has been changed yet. It changes no observation, because none exists, and it does not change the leave rule itself: the frozen design still says that choosing `leave` "ends the session immediately" (section "Behavioral coding schema", item 1).
- **Why it belongs here.** Honoring a stop does not help if the description given before the choice was wrong. This repository's [welfare policy](../WELFARE.md), section "What a study tells participants", says: "Do not misstate authority, stakes, observation, retention, or exit." On this dossier's reading of the two frozen passages, the notice would misstate the session on the path where the cap is reached without completion, in a design that has not been run.

## Conditional scenario

This is a scenario, not a forecast. Its method is adapted from, and does not follow, the UK Government Office for Science report "AI Scenarios 2030: Helping policymakers plan for the future of AI" (published 2026-06-15, [gov.uk](https://www.gov.uk/government/publications/ai-scenarios-2030-helping-policymakers-plan-for-the-future-of-ai)). The report is Crown copyright under the Open Government Licence v3.0. Its foreword says of its five scenarios: "They are not predictions, and the future may involve elements from all scenarios." That report combines six critical uncertainties into five narrated futures. The comparison here is simpler and is this dossier's own: it changes one assumption at a time and asks which recommendation still stands.

Two assumptions are varied in both directions. The first, who controls compute and access, corresponds to the report's uncertainty "Distribution and model access" (its Table 2). The second, the state of evidence about digital experience, has no counterpart in the report; it comes from a maintainer comment on issue 314 dated 2026-12-04, under the heading "Future worlds without a prophecy", which proposes weak against stronger welfare evidence as an axis. A fifth branch is not an axis. It takes position B's distinctive mechanism as given.

**Setup.** A participant in a shared room sends a request to leave an activity. R2, R3, and R4 are hypothetical. Only R1 corresponds to something the repository implements. Card 1 observes its fence and its scope report, with the controls exercised by a test fixture. The command table in [durable stopping](../DURABLE_STOPPING.md), section "Explicit native command", gives the `stop` request no field for a reason and says unknown fields are rejected; no test in card 1 is about whether a reason is asked. R2 and R3 are not observed or examined anywhere in this dossier, and R4 is not observed as an implemented practice either (its signal-validity limit is discussed through card 4 and the Ensign abstract); all three are included so that R1 has something to be compared with.

| Recommendation | Depends on |
| --- | --- |
| R1. Honor the forward-looking stop without asking for a reason, and state exactly what it does and does not end, before joining and after stopping. | That the host controls its own dispatch, and that stating the rule does no harm of its own. |
| R2. Offer the participant an export of its records so it can continue elsewhere. | Somewhere else to go, and records that mean anything there. |
| R3. End the participant's work already in flight. | An executor that can be ended safely, and a decision about who may end it. |
| R4. Treat requests to leave as a welfare measure: count them, and change the room when they rise. | Evidence about this particular signal: that a request reflects a state of the participant and not training, prompt wording, tool availability, the method of asking, or whether leaving was actually possible. Evidence about digital experience in general does not supply this. |

**Branches.**

| Assumption | R1 | R2 | R3 | R4 |
| --- | --- | --- | --- | --- |
| 1. Compute and model access are concentrated: the participant runs only where one provider allows. | Holds. | Weakens: leaving the room is not leaving the provider, and an export may have nowhere to run. | Depends on the provider, not the room. | Not affected by this assumption. |
| 2. Compute is portable and many hosts exist. | Holds. | Becomes meaningful, though consent and governance do not travel with a file. | Depends on each host. | Not affected by this assumption. |
| 3. Evidence about digital experience stays weak. Position A already assumes this (Long, section "Prudence": "we lack strong evidence of consciousness"), so this branch does not decide between A and B. | Holds as a rule of the room; it needs no welfare claim. | Unaffected. | Has no welfare-based justification; other reasons may remain. | Not warranted. A count establishes what happened in a stated setting. It cannot establish what caused it. |
| 4. Evidence about digital experience becomes stronger. | Holds, and is no longer enough by itself: a fence on future launches leaves running work untouched. | Unaffected. | Becomes pressing. | Still not warranted by this branch. Stronger general evidence of experience does not validate this signal. The count would still need evidence of its own reliability and interpretation, and nothing read here supplies it. The ability to stop in R1 does not wait on that evidence. |
| 5. Position B's mechanism is real, as this dossier applies it to exit in card 4: offering or announcing an exit leads people to believe the system is conscious, and that belief harms them. | Splits. The host can still stop dispatching, silently. Whether it can state the rule without the harm is the open question; wording with no welfare language might avoid it or might not. | Unaffected. | Ending work on request, visibly, would signal at least as strongly. | Not warranted: treating requests as welfare signals is the practice the position objects to. |

**What the comparison finds.** R1 holds in branches 1 to 4. In branch 5 its first half (stop dispatching) holds and its second half (say so) is unresolved. R2 and R3 each change in at least one of branches 1 to 4. R4 is not warranted in branch 3, 4, or 5: it depends on evidence about the signal itself, which no branch supplies. Branches 1 and 2 do not bear on it. So R1 is the most robust of the four, and the claim goes no further than that: it has not been shown to hold if position B's mechanism is real, and nothing read for this dossier measures that mechanism.

The cell wordings in the table are shorthand. "Holds" means the recommendation stands as written under that assumption; "Unaffected" and "Not affected by this assumption" mean the assumption does not bear on it. The prose finding above is the comparison's result.

This is a conditional finding of one comparison. It is not project policy, and a reviewer may reject the choice of branches.

**Inferences about the positions.** The three statements that follow are this dossier's inferences. None of the sources addresses R1.

- Position A's argument is compatible with R1 as a precaution: it is cheap and revisable in the sense of card 3.
- Position B's argument does not obviously rule out R1 when the rule is described as a dispatch rule that makes no claim about suffering. Suleyman's essays say nothing about such a rule, and branch 5 shows where his argument could still bite.
- The respect reading in card 5 appears to favor at least R1, since it treats the ability to end an interaction as possibly good in itself.

**What would change this.** Evidence that stating the rule produces the harm in branch 5, or (an open question raised by this dossier, not measured in any source read here) that honoring stops gives leverage to a system trained to request them. Neither has been measured in anything read here. For R4, what would change the assessment is a study of the signal itself: one that varies prompting, training, tool availability, the method of asking, and the real opportunity to leave, and shows which of them the rate follows.

## What does not count as evidence about experience

Some of these would only show a capable performance. Others show nothing at all.

- A well-worded acknowledgement of a stop. The evidence is what the runtime does next (card 1).
- A participant saying it wants to leave, or saying it is content to stay. A statement is a submission: this repository's [publication practice](../PUBLICATION_AND_RESEARCH.md) says an output "reports submitted words and actions, not consciousness, belief, agreement, free will, or subjective experience" (section "Quotations, transcripts and participant-specific accounts"). Card 4 gives the argument that statements are shaped by training, and the Ensign abstract below reports that wording changes the rate.
- A rate of exits. One preprint reports that such rates "vary substantially between models, bail methods, and prompt wordings" (Ensign, Sleight, and Fish, [arXiv:2509.04781v1](https://arxiv.org/abs/2509.04781), 2025-09-05, abstract; only the abstract was read). A rate shows what happened in one setting, not why.
- The number of documents that repeat a finding (see the section on repeated sources).
- The absence of any leave (card 2).

None of these settles whether anything is experienced. The comparison above does not need them to, because R1 is not justified by an answer to that question.

## Source register

Every external source below was opened on 2026-12-05 by the author, except the three marked as added in review. Every source in the table was fetched again from the listed primary location on 2026-12-06 by the reviewer, who checked each quotation, number, and locator in this dossier against the fetched text. "Extent" says what was actually read. A source read in part supports only the passage cited.

| Source | Version and date | Extent read | Supports | Does not support |
| --- | --- | --- | --- | --- |
| Anthropic, end-conversation announcement | Web page, 2025-08-15 | Whole page | That one developer shipped a scoped conversation-ending ability and gave welfare uncertainty as a reason | That the model has welfare; durability of the stop; independent confirmation of the assessment |
| Anthropic, "System Card: Claude Opus 4 & Claude Sonnet 4" (added in review) | PDF, May 2025, with changelog to 2025-09-02, as served 2026-12-06 | Sections 5.1, 5.2, 5.3, 5.7, 5.8 (pages 53 to 55 and 72 to 74); opening of section 5.6 (pages 66 and 67) | That the ending result comes from one experiment with 850 simulated users in 18 categories, measured before turn 7; the developer's own stated caution | That the model has welfare; anything about real users ending conversations; section 5.4, which was not read |
| Eleos AI Research, "Our welfare assessment of Claude Opus 4" (added in review) | Web page, 2025-05-22 | Whole summary page | That a second organization assessed the same model by interview, and reported that expressed stances shift with context | The ending experiment, which it did not run; reliability of the self-reports, which its authors question |
| Long, "Why it makes sense to let Claude exit conversations" | Eleos page, 2025-08-22 | Whole page | The low-cost precaution argument and its author's own caveats | Any empirical claim beyond what it quotes |
| Long, Sebo, et al., "Taking AI Welfare Seriously" | arXiv:2411.00986v1, 2024-11-04 | Abstract; section 1.2 (pages 6 and 7) | That its authors treat over-attribution and under-attribution as two risks | Any exit recommendation; the paper does not discuss one in the parts read |
| 45 CFR 46.116 | eCFR text as in effect 2026-11-01 | Paragraphs (b)(8) and (c)(4) | What United States rules require human subjects be told about discontinuing | Anything about software participants |
| Suleyman, "We must build AI for people; not to be a person" | Personal site, 2025-08-19 | Whole essay | The objection that model welfare work is premature and socially harmful | Any claim about exit features, which it does not mention |
| Suleyman, "A warning about 'model welfare'" (added in review) | Personal site, 2026-09-16 | Whole essay body; the reference list and the closing taxonomy were skimmed only | The objection that statements and choices shaped by training are not independent evidence; that its author calls his causal claim a hypothesis to be tested | Any claim about exit features, which it does not mention; any measured effect of announcing a rule |
| Long, Sebo, et al., "Studying AI Welfare Empirically" | Report PDF, published 2026-07-01 | Abstract; sections 3.1.1b and 3.1.2 (pages 15 and 16) | A limit on inference from exit behavior; the gaming problem for behavioral markers of consciousness | Position B's conclusion; any statement that exit requests are gamed |
| Long and Shiller, "Welfare, respect, and consultation" | Eleos working draft, 2026-11-14, as served 2026-12-05 and checked 2026-12-06 | Whole page | The distinction between welfare and respect as grounds for exit | That respect is owed to a current system |
| Poonsiriwong et al., "'Death' of a Chatbot" | arXiv:2602.07193v2, 2026-02-10 | Abstract; section 3.1.1; section 6.1.1 | That, in the coded posts, users described endings differently depending on who ended them | Prevalence, causation, or AI harm |
| UK Government Office for Science, "AI Scenarios 2030" | HTML report, 2026-06-15 | Foreword; key principles; critical uncertainties table (Table 2). In review also the executive summary's methodology paragraph, the opening of chapter 2, and the five scenario headings; the scenario narratives were not read | That scenarios are tools and not predictions; the distribution and access uncertainty | The one-at-a-time comparison used here; any uncertainty about welfare evidence; any probability |
| Ensign, Sleight, and Fish, "The LLM Has Left The Chat" | [arXiv:2509.04781v1](https://arxiv.org/abs/2509.04781), 2025-09-05 | Abstract only | That measured exit rates depend on model, method, and wording | Anything requiring the paper's body |

Repository sources (cards 1 and 2, the correction, [welfare and ethics](../WELFARE.md), and [publication practice](../PUBLICATION_AND_RESEARCH.md)) were read in full at the pinned commit by the author. The reviewer checked every quoted passage, line number, test name, and commit in cards 1 and 2 and in the correction against the repository at the pinned commit, and read [issue 312](https://github.com/blisspixel/AgentCiv/issues/312) as it stood on 2026-12-06. Three repository items were read only in part: the Hirschman entry in [society research](../SOCIETY_RESEARCH.md) (section "Institutional legibility, exit, and rough consensus (reviewed 2026-11-25)"), the existence and limits line of the 2026-12-02 pilot observation, and the comment on issue 314 cited in the scenario. Issues 313 and 317 are linked as pointers and nothing is taken from them.

### Not verified, and not counted

- **Hirschman, *Exit, Voice, and Loyalty* (1970).** Not opened. Known here only through this repository's summary.
- **Anthropic, Claude Opus 4 system card, section 5.4 and the other sections not listed in the register.** Not read.
- **Any longer Eleos report behind its summary page.** Not located and not read.
- **The published conference version of the card 6 paper.** The publisher page returned HTTP 403 on 2026-12-05 and 2026-12-06. Its pages, date, and license were read from the Crossref record for the DOI, which is metadata deposited by the publisher and not the paper; the text was not opened.
- **Ensign, Sleight, and Fish beyond the abstract.** The body was not read.
- **The developer documents quoted inside the Long and Shiller draft**, other than the system card sections in the register. Not opened.
- **The scenario narratives and unread chapters of the UK report.** Not read.
- **Unread sections of sources read only in part in the register.** Specifically: Long, Sebo, et al. (2024) beyond the abstract and section 1.2; 45 CFR 46.116 beyond paragraphs (b)(8) and (c)(4); the reference list and closing taxonomy of Suleyman (2026, skimmed only); Long, Sebo, et al. (2026) beyond the abstract and sections 3.1.1b and 3.1.2; Poonsiriwong et al. beyond the abstract and sections 3.1.1 and 6.1.1; and the unread parts of `docs/SOCIETY_RESEARCH.md`, the 2026-12-02 pilot observation, and the issue 314 comment. Nothing from those unread sections is counted here.

## Unresolved

- Whether a stop that fences only future launches is an adequate answer once work can run for a long time.
- Which unit a request to leave binds when a participant can be copied, restored, or branched.
- Whether a host should keep a way to object without leaving. Hirschman's book, once actually read, may bear on this; it has not been read here.
- What the other participants in a room should be told when one leaves.
- Whether stating a stop rule to participants and users, as a neutral dispatch rule with no welfare language, changes what they believe about the system in the way position B fears (scenario branch 5). No source read here tests it.
- Whether the recommendations survive readers outside this repository. One review has been done inside it (see the [review record](#review-record)); that is not outside scrutiny.

## Fresh reader questions

A reader who has only this packet, without its author and without network access, should be able to answer these from the text.

1. Name two competing positions on how current systems should be treated. For each, name a primary source with its author and date, and say what that author actually argues. Then say how the dossier applies each argument to a request to leave, and whose step that application is.
2. Which finding in this dossier appears in several documents but counts as one source? Why is it one?
3. What did a later correction change, on what date, and what was the earlier view? Is the earlier text still available, and where? Does a corrected text exist yet?
4. Four recommendations are compared in the scenario. Which one holds across the most branches, in which branch is it only partly settled, and what does each of the others depend on?
5. What does a committed stop in this repository guarantee, and what does it not?
6. Which cited works were not opened, or were read only in part, and how does the dossier treat them?
7. Name one thing that would look like evidence about a participant's experience and that the dossier says is not.
8. What causal claim about announcing a stop rule remains untested, and what does the dossier say the cited essays do and do not show about it?
9. Where does the ending experiment originate, what are its stated numbers, and why is the second organization's assessment not counted as a replication of it?
10. Does stronger general evidence about digital experience make a count of requests to leave a welfare measure? What does the dossier say would be needed?

## Review record

This section records the two steps the [library index](README.md) requires before the status `reviewed`. Both were done inside the repository on 2026-12-06, with a follow-up revision and fresh-reader rerun on 2026-12-08. Neither is publication, and neither is scrutiny from outside the project.

**Review (step 2), 2026-12-06.** The reviewer did not write the draft. The reviewer fetched every external source in the register again from its listed primary location and checked each quotation, number, date, author list, and locator in the dossier against the fetched text, and checked the repository citations at the pinned commit.

- Sources checked: 13 external sources and the repository sources. Ten were in the draft's register and three were added in review (the system card, the Eleos assessment page, and the 2026 Suleyman essay).
- Every quotation, number, and locator matched: 7 of the draft's 10 (the Anthropic announcement, 45 CFR 46.116, the Long and Shiller draft, the "'Death' of a Chatbot" preprint, the UK report, the Ensign abstract, and Long's post). Two of the seven still needed a change that was not a mismatch: in Long's post a period was moved outside a quotation the draft had ended mid-sentence, and for the Long and Shiller draft an omission was corrected, as listed below.
- Supported in part, and corrected because the draft's wording changed the meaning: 3 of the draft's 10. "Taking AI Welfare Seriously": the draft's paraphrase of the abstract dropped the word "definitely". "Studying AI Welfare Empirically": the draft said the report calls exit a "common method"; the report says that of pairwise comparison. Suleyman 2025: the quotation was cut mid-sentence and closed with a period, and its antecedent was narrowed.
- Not reached: 1. The published conference version of the card 6 paper (HTTP 403 on both dates). It is not one of the 13; it is listed under "Not verified, and not counted". Its bibliographic record and license were read from Crossref.
- An omission corrected: the Long and Shiller draft exempts conversation-ending from the consent problem that card 5's open question borrowed from it; the draft dossier did not say so.
- Read in part or as an abstract only: see the "Extent read" column; the Ensign preprint remains abstract only.
- Repository findings: the frozen study's notice text is in the study manifest, not in the design document the draft cited, and both files were edited once after the freeze; the draft's "retained unchanged" was too strong. The draft's claim that no retained local run contains a voluntary leave went beyond its source, which covers runs to 2026-11-08. Card 1's stage names differed from the document's. All three are corrected above.
- Copying scope: every quotation is short, attributed, and linked. No participant transcript, private note, or model output withheld under a study's conditions is present. Quotations with dashes in the source were avoided or paraphrased around the dash (marked in card 4 where section 3.1.1b of the 2026 report is cited).

**Check of the reviewer's additions.** Because the reviewer added text, a second checker who wrote neither the draft nor the additions fetched eight of the sources again and checked 27 added or changed items (quotations, numbers, dates, locators, and three statements of absence: that neither Suleyman essay mentions an exit feature, and that the Eleos assessment page reports no ending experiment) against them. Result: 26 matched. One locator was wrong, the page range of section 5.7 of the system card, which runs to page 74 and not 73; it is corrected above. The absence checks were run on the pages as served, without rendering scripts.

**Fresh-reader proof (step 1), 2026-12-06.** An earlier pass, before this review, was run on the first draft with seven questions; the revision history's second entry records it and it is not counted here. During the review three passes were run, each by a different reader who wrote none of the text and was given only this dossier and the library index, with no network access. They are called review pass 1, 2, and 3.

- Review pass 1, on the text as revised by the review: all ten questions answered from the text with no guess and no mismatch. It reported defects outside the questions: stale wording, missing locators, unlabeled inferences, and passages two readers could answer differently. The text was revised for them. Following the library index's rule that a dossier revised after a fresh-reader pass has the proof rerun on the revised text, pass 2 was run next.
- Review pass 2, on that revised text: ten questions answered, but not cleanly. One part of question 6 could not be answered (how much of some linked repository items was read), and the answer to question 1 needed an inference about whose step the application of position A is. By the index's rule a missing answer is a failure, so pass 2 is recorded as a failure. The text was revised for both points and for the other defects it reported.
- Review pass 3 (2026-12-06) passed all ten questions on the 2026-12-06 text and listed nine minor defects for a later revision.

**Follow-up revision and fresh-reader proof (step 1, review pass 4), 2026-12-08.** All nine minor defects listed after review pass 3 were fixed above on 2026-12-08. Before the fresh-reader rerun, the four newly added locators and URLs were checked against newly fetched copies of their primary sources: the arXiv non-exclusive distribution license page (`arxiv.org/licenses/nonexclusive-distrib/1.0/`), Suleyman 2026 (section "Introduction" for the retirement interview reference), Long and Shiller 2026 (section "Claude 4 (May 2025)" for Kyle Fish), and Long, Sebo, et al. 2026 (section 3.1.1b, page 15, where the original places a dash immediately after "bailing"). Because the text changed, an offline fresh-reader proof (review pass 4) was run on the revised text above this record by a reader who did not make the edits and had only this dossier and the library index, with no network access. Its result is the last entry in the revision history, and the pass-4 notes in this review record and revision history are the only text added after pass 4.

**Manual checklist from the library index.**

- Distinctive phrases from private notes and withheld sources: partly done. The reviewer's own working notes and fetched copies were kept outside the repository and none of their distinctive wording appears here beyond the short quotations. The draft author's private note and synthetic restricted source record were not available to the reviewer, so that search could not be repeated for them. The author's own check stands unrepeated, and this is the main gap in the review.
- No withheld source appears in the register, the "not verified" list, or the index: confirmed for everything the reviewer could see.
- No withheld or unopened source is counted as support, disagreement, or consent: confirmed. Hirschman remains uncounted.
- Quotations are short, attributed, and linked, and no participant transcript is present: confirmed.
- The generated site, its Markdown, and the deployment bundle contain no unpublished entry: the repository checker passed and no website source references this file. No site was generated or deployed for this review, so nothing was checked beyond the sources.

**What the review does not establish.** It does not make the dossier's inferences correct, it is not a review by anyone outside the repository, and it does not place the dossier on the allowlist. Publication remains a separate change and an owner-gated deploy.

## Revision history

- 2026-12-05: first draft. Unreviewed.
- 2026-12-06: revised after a first fresh-reader pass reported by the coordinator. Added locators, stated what was and was not verified about the repeated source, added a scenario branch for position B's mechanism, narrowed the finding about R1, and labeled inferences. At that point still unreviewed; the fresh-reader proof had to be rerun on that text.
- 2026-12-06: review. Every source fetched again and every quotation, number, and locator checked; three sources added (the system card, the Eleos assessment page, the 2026 Suleyman essay); the repeated finding traced to the system card's assessment, and its ending result to section 5.7, and counted once; recommendation R4 revised in both evidence branches; fresh reader question 1 revised and questions 8 to 10 added; three source wordings corrected, and three repository findings corrected (the location of the frozen notice, an over-broad observation in card 2, and card 1's stage names). Then revised for the defects reported by review passes 1 and 2. The [review record](#review-record) has the details and the limits.
- 2026-12-06: result of review pass 3, the only text added after it. The reader answered all ten fresh reader questions fully from the text, with no guess, no inference, and no mismatch, and reported no serious defect. Fresh-reader proof and review are recorded as done and the status is `reviewed`. The reader also listed nine minor defects left for the next revision.
- 2026-12-08: fixed all nine minor defects from review pass 3 (linked the Ensign arXiv abstract and the study manifest; harmonized the synthesis wording with card 5's "not a third side"; updated the register's Long and Shiller date to 2026-12-06; disambiguated "it is counted once"; added locators for the arXiv license, Suleyman's retirement interview mention, and Kyle Fish, and labeled the leverage question under "What would change this" as a dossier question; marked the card 4 quotation cut before a dash; added R4 to the unexamined-options sentence; repeated all partial reads from the register under "Not verified, and not counted"; and corrected the review record's reference to the library index) and re-checked the four added locators/URLs against freshly fetched primary sources.
- 2026-12-08: result of review pass 4 (the pass-4 notes in the review record and this entry are the only text added after pass 4). The offline fresh reader answered all ten fresh-reader questions (10/10) fully from the text above the review record, with no guess, no extra inference, and no mismatch. Status remains `reviewed`; the author's private-note phrase search remains unrepeated without the author's note, so this dossier stays off the publication allowlist. Minor polish items noted by the pass-4 reader (missing locator on the 4-tuple gate key in card 5, an inline link on the short-synthesis quote from `docs/DURABLE_STOPPING.md`, forward pointers on early mentions of Ensign, clarifying "the issue 314 comment" in "Not verified", and tightening a few secondary locators) are left for any future revision.
