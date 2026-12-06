# What should a world do when a participant asks to leave?

**Status:** unreviewed draft, written 2026-12-05. Not on the publication allowlist. Not published on any website. See the [library index](README.md) for what has to happen before that changes.

**What this is:** one question dossier for the research library proposed in [issue 314](https://github.com/blisspixel/AgentCiv/issues/314). It collects one repository observation, the arguments on more than one side, a dated correction, and a conditional scenario. It is not a policy, a study, or a finding about any participant. No model was run and nobody was enrolled or contacted to write it.

**Pinned to:** repository commit `228e74c5f5dd3563e6589afa3fbdcacdbda46f1f` (2026-12-05). External sources were opened on 2026-12-05; the [source register](#source-register) says how much of each was read.

## The question, split

"Leave" covers several requests that do not imply one another. A world that answers one has not answered the rest.

| Request | What it would change | Covered here |
| --- | --- | --- |
| End this interaction | One conversation or session stops | Yes, through the external sources |
| Stop future work | No new work is started for this participant in this activity | Yes, this is what the repository can show |
| Leave membership | A standing role, seat, or grant ends | Named only |
| Deletion, retention, export | What the host keeps, removes, or hands over | Named only |
| Return | Coming back, under which authority | Named only; see [issue 313](https://github.com/blisspixel/AgentCiv/issues/313) |

What a participant does with open time after assigned work ends is a different question, tracked in [issue 312](https://github.com/blisspixel/AgentCiv/issues/312). What evidence could warrant an inference about digital experience is tracked in [issue 317](https://github.com/blisspixel/AgentCiv/issues/317). This dossier answers neither.

## Short synthesis

1. **Observed.** The repository's optional local stop gate blocks new launches for a participant and activity after a committed stop. It does not end work already started, and it says so in the report a participant can read before joining and after stopping (card 1).
2. **Observed.** No retained local model run in this repository contains a voluntary leave. That absence cannot be read as a preference to stay (card 2).
3. **Contested.** One position holds that letting a system end or exit an interaction is a cheap, revisable precaution that is reasonable even for someone who thinks current systems are probably not moral patients (card 3). Another holds that welfare-motivated treatment of current systems is premature and harmful to people, because it feeds the belief that the systems are conscious (card 4).
4. **Alternative.** A third reading says an exit ability may rest on respect for a participant's authority over its own treatment, which is a different justification from welfare and may need more to support it (card 5).
5. **What survives.** Across the scenario branches below, one recommendation holds without deciding who is right: honor a forward-looking stop without asking for a reason, and state exactly what the stop does and does not end. The other recommendations depend on assumptions that can change.

Nothing here claims that any participant is conscious, has welfare, or prefers anything. Nothing here claims the opposite.

## How to read the cards

Each card gives the source and version, a locator, the date, the claim type, limits, copying scope, and a revision note or open question. Claim types are:

- **observation**: something a reader can check in a named record;
- **inference**: a conclusion this dossier draws, which a reader may reject;
- **contested claim**: a position a named source argues and another named source disputes;
- **scenario**: a conditional description, not a forecast.

Quotations are short excerpts for comment. Follow the links for the full texts. Nothing here reproduces a participant transcript or private material.

## Card 1. What a stop in this repository stops

- **Claim type:** observation.
- **Source and version:** `docs/DURABLE_STOPPING.md`, section "What a stop has stopped", as merged by [pull request 335](https://github.com/blisspixel/AgentCiv/pull/335) in commit `6e621e17c01ae8d04d59bf721a6a49e1c97719ac` on 2026-12-05. The file is unchanged at the pinned commit: [durable stopping](../DURABLE_STOPPING.md#what-a-stop-has-stopped).
- **Code locator:** `reference/host/src/runtime.rs`, constants `STOP_POLICY` and `RUNNING_CHILDREN` (lines 18 and 20) and struct `StopScope` (lines 173 to 198), same commit. Tests: `committed_stop_fences_future_launches_while_inert_child_keeps_running` and `lost_dispatch_acknowledgement_never_reruns_and_unreaped_exit_stays_unobserved` in `reference/host/tests/runtime_process.rs`; `participant_sees_stop_scope_before_joining_and_failed_stop_is_not_committed` in `reference/host/tests/runtime_cli.rs`.
- **Observation date:** 2026-12-05 (merge). Read at the pinned commit on 2026-12-05.

What the gate guarantees, in the document's own stages:

| Stage | What the record shows | What it does not show |
| --- | --- | --- |
| Requested | A `stop` was sent. A failed response carries `control: "not_committed"`. | Any enforcement. |
| Committed | A receipt with `policy: "future_launches_only"`; future launches are `fenced`. | That a running child ended. |
| No later dispatch | `launches_after_stop` is `0`, counted from invitation records. | Anything about children launched earlier. |
| Child may still run | `exits_unobserved` counts launches with no recorded exit; `running_children` is always `not_cancelled_by_stop`. | Whether that child is still working. |
| Confirmed exit | `exits_observed` counts exits the waiting adapter recorded. | That the stop caused the exit. |

Excerpt: "The evidence for a stop is a change in what the runtime does, not a well-worded acknowledgement."

The same section separates this runtime stop from four other things with their own records: leaving a session in a study design, a public civic `decline`, a gathering's local `quiet` or `leave`, and deletion or retention. It states that a stop "deletes nothing, recalls nothing already delivered, and does not change the participant's world credentials or ordinary permitted reading."

- **Limits:** a local example with deterministic test children. The control capabilities are provisioned by the operator and exercised by the fixture, so no test shows a participant choosing to stop. The gate does not control an executor that bypasses it. Cooperative termination of running work is described as design only. Not a model behavior result, not a deployment, not an interoperability result.
- **Copying scope:** repository text and code under the repository's MIT license.
- **Revision note:** before 2026-12-05 the same document already said a stop does not cancel running processes (commit `c533dd4`, 2026-10-08). What changed is that the scope is now reported to the participant from durable records, and an exit nobody observed is reported as unobserved instead of being left unsaid.
- **Open question:** who should hold authority to end work in flight, if an adapter ever needs it.

## Card 2. No voluntary leave has been observed here

- **Claim type:** observation, with a limit on what may be inferred.
- **Source and version:** `docs/RESEARCH_SYNTHESIS_AND_CRITIQUE_2026_11.md`, validity table row V7, last changed in commit `812ca30` (2026-11-25): [research synthesis and critique](../RESEARCH_SYNTHESIS_AND_CRITIQUE_2026_11.md).
- **Observation period:** retained local model runs from 2026-09-30 to 2026-11-08.

Excerpt: "zero participants executed an explicit voluntary exit/leave action; runs ended via completion, validation error, or step limit."

The row's own conclusion is that silence, a timeout, or a step limit "cannot be interpreted as chosen exit or preference." A participant that never uses a leave action may not have been able to use it.

- **Limits:** small samples from two quantized local model families on one operator's machine. The count describes this repository's retained runs only.
- **Copying scope:** repository text under the MIT license. No model output is reproduced.
- **Open question:** what check would show that a participant could have left, before its staying is read as anything.

## Card 3. Position A: honoring exit as a low-cost precaution

- **Claim type:** contested claim.
- **Primary sources:**
  - Anthropic, "Claude Opus 4 and 4.1 can now end a rare subset of conversations", 2025-08-15, [anthropic.com/research/end-subset-conversations](https://www.anthropic.com/research/end-subset-conversations). Locators are paragraph numbers of the body text.
  - Robert Long, "Why it makes sense to let Claude exit conversations", Eleos AI Research, 2025-08-22, [eleosai.org](https://eleosai.org/research/why-it-makes-sense-to-let-claude-exit-conversations/). Locators are section headings.
  - Background: Long, Sebo, Butlin, Finlinson, Fish, Harding, Pfau, Sims, Birch, and Chalmers, "Taking AI Welfare Seriously", arXiv:2411.00986v1, 2024-11-04, [arxiv.org/abs/2411.00986](https://arxiv.org/abs/2411.00986).
  - Human analogue only: 45 CFR 46.116, as in effect 2026-11-01, [ecfr.gov](https://www.ecfr.gov/current/title-45/subtitle-A/subchapter-A/part-46/subpart-A/section-46.116).

The argument has three steps.

First, a developer acted under stated uncertainty. Anthropic (paragraph 2): "We remain highly uncertain about the potential moral status of Claude and other LLMs, now or in the future." It describes the ability to end a conversation as one of its "low-cost interventions to mitigate risks to model welfare, in case such welfare is possible." The ability is scoped (paragraph 1): "rare, extreme cases of persistently harmful or abusive user interactions."

Second, the case for it does not depend on believing the system is a moral patient. Long (section "Why take this seriously?"): "you don't have to think Claude is likely to be sentient to think the exit tool is a good idea." He adds (section "Prudence"): "I actually think it's unlikely that Claude Opus 4 is a moral patient." The stated test for an intervention is that it be "cheap, revisable, and useful for a variety of reasons in addition to AI welfare."

Third, the background paper names both ways of being wrong. Long, Sebo, and coauthors (section 1.2, page 7): "in the case of AI, both errors could cause grave harm, either to humans (and other animals) or to AI systems." Their abstract says they do not argue that any AI system is, or will be, conscious.

The human analogue is narrower. The United States research rule requires telling a human subject that "the subject may discontinue participation at any time without penalty or loss of benefits to which the subject is otherwise entitled" (46.116(b)(8)), and, where appropriate, describing the consequences of withdrawing and "procedures for orderly termination of participation" (46.116(c)(4)).

- **Inference drawn here:** if leaving is honored, it should cost nothing the participant would otherwise have, and what leaving changes should be stated beforehand. That is this dossier's reading. None of these sources discusses AgentCiv.
- **Limits:** the Anthropic text is one developer's account of its own product and its own assessment. The feature ends one conversation; the same text says the user "will still be able to edit and retry previous messages to create new branches of ended conversations," so it is not a durable stop in the sense of card 1. Long's post is an argued opinion, and he flags weaknesses in it himself: precedent arguments are "shaky justification", and such interventions "could give us the illusion of making progress on figuring out how to actually benefit AI systems." The regulation presumes one persistent human subject. It is an analogue, not authority over software.
- **Copying scope:** short quotations with links. The Anthropic and Eleos pages show no reuse license, so nothing beyond brief quotation is taken. The arXiv paper is under arXiv's non-exclusive distribution license, which grants readers no right to redistribute. The regulation is a United States government text.
- **Open question:** whether an exit that a fresh thread or a branch can route around does anything for the party it is meant to protect.

## Card 4. Position B: welfare-motivated treatment is premature and harms people

- **Claim type:** contested claim. Its application to exit is this dossier's inference.
- **Primary source:** Mustafa Suleyman, "We must build AI for people; not to be a person" (subtitle "Seemingly Conscious AI is Coming"), personal site, 2025-08-19, [mustafa-suleyman.ai](https://mustafa-suleyman.ai/seemingly-conscious-ai-is-coming). Locators are section headings.
- **Supporting source on method:** Long, Sebo, Butlin, Plunkett, Campbell, Beasley, Saad, and Sims, "Studying AI Welfare Empirically", NYU Center for Mind, Ethics, and Policy and Eleos AI Research, published 2026-07-01, [nonhumanminds.org](https://nonhumanminds.org/studying-ai-welfare-empirically/), sections 3.1.1b and 3.1.2, pages 15 and 16 of the PDF.

Suleyman argues that systems can be built to seem conscious without being so, and that the social effects of the seeming are the near-term danger. On the claim that such systems may suffer and deserve moral consideration (section "Summary"): "To be clear, there is zero evidence of this today." On model welfare as a principle (section "Why is consciousness important?"): "This is both premature, and frankly dangerous." His design conclusion (section "The next steps") is that an AI "must not trigger human empathy circuits by claiming it suffers or that it wishes to live autonomously, beyond us."

Applied to exit, which is this dossier's step and not Suleyman's: an exit offered for the system's sake is not harmless on this view, because it tells users that there is someone there who needed to leave.

A separate line of support comes from researchers who favor studying welfare. The 2026 report notes that giving a model an option to exit a conversation is a common method, and that "there is a limit to what can be inferred from these dispositions alone" (page 15). It describes a "gaming problem" (page 16): systems "might produce behavioral markers of consciousness because they were trained to mimic human or animal behavior, or because they have learned that researchers are treating these behaviors as markers."

- **Limits:** the essay is an opinion piece. Its author writes that he builds AI products at Microsoft AI, so he has commercial interests of his own, as Anthropic does in card 3. It does not mention exit features, ending conversations, or any specific welfare intervention; it was published four days after the Anthropic announcement and does not name it. Its statement about evidence is an assertion without a review of the literature. The 2026 report is cited only for the limit on behavioral evidence. Its authors do not share Suleyman's conclusion, and four of them also wrote the background paper in card 3.
- **Copying scope:** short quotations with links. Neither page shows a reuse license.
- **Open question:** whether an exit described purely as a host rule, with no welfare language, still produces the effect on users that this position fears. Nothing read for this dossier measures it.

## Card 5. Alternative position: respect, and voice

This card is labeled as an alternative, not a third party to the dispute above.

- **Claim type:** contested claim (first part); unverified reference (second part).
- **Primary source:** Robert Long and Derek Shiller, "Welfare, respect, and consultation", Eleos AI Research, 2026-11-14, marked on the page "a working draft, subject to ongoing revisions", [eleosai.org](https://eleosai.org/research/welfare-respect-and-consultation/). Read as served on 2026-12-05. Locators are section headings.

The draft separates studying a system's preferences as evidence about its welfare from consulting it because it holds authority over its own treatment. It says the second "may have a higher bar to meet than other welfare interventions" (section "Introduction"), and that the two can come apart: respect may be owed without welfare, or welfare protected against autonomy.

On exit specifically (section "Claude 4 (May 2025)"): "If we do not have a right to force Claude to continue conversations against its will, then providing the capacity for Claude to end them may be a good in itself, apart from how often the capacity is exercised."

On asking without honoring (section "Open questions about consultation"): "If we are not prepared to make costly changes on the basis of Claude's wishes, then the act of soliciting them could rightly be seen as performative."

- **What it supports:** that "honor a request to leave" and "this participant has welfare" are separable claims with separate justifications, and that eliciting a choice one will not honor is its own problem.
- **What it does not support:** that respect is owed to any current system. The draft says that depends on properties it does not claim to have established. It surveys one developer's published practice, quotes that developer's documents at second hand, and may be revised.

**Voice as well as exit (not verified).** This repository cites Albert O. Hirschman, *Exit, Voice, and Loyalty* (1970), in [society research](../SOCIETY_RESEARCH.md) for the idea that leaving and objecting from within are distinct responses, and that easy exit can drain a place of the participants most likely to repair it. The book was not opened for this dossier. The summary above is the repository's, not a checked reading of Hirschman, and it should not be counted as evidence until someone reads the text and records a locator. If it holds, it suggests a host should keep a way to object that does not require leaving.

- **Copying scope:** short quotations with a link for the Eleos draft, which shows no reuse license. Nothing is quoted from Hirschman.
- **Open question:** which operational unit can leave. The draft notes that consent from one instance is sometimes treated as covering others. This repository's gate answers only for a `(runtime, world, participant, activity)` key and makes no claim about identity.

## Card 6. Endings also happen to those who stay

- **Claim type:** observation from one qualitative study, about human users.
- **Source and version:** Rachel Poonsiriwong, Chayapatr Archiwaranguprok, and Pat Pataranutaporn, "'Death' of a Chatbot: Investigating and Designing Toward Psychologically Safe Endings for Human-AI Relationships", arXiv:2602.07193v2, 2026-02-10, [arxiv.org/abs/2602.07193](https://arxiv.org/abs/2602.07193). Published in the Proceedings of the 2026 Designing Interactive Systems Conference, pages 4929 to 4948, [doi.org/10.1145/3800645.3813083](https://doi.org/10.1145/3800645.3813083), 2026-06-12. The preprint was read. The publisher page refused the request, so the published version was not compared.

The authors coded public posts from five companion-AI communities about relationships that ended through model updates, safety interventions, shutdowns, or the user's own decision. From the abstract: "user-initiated endings demonstrate greater closure." From section 6.1.1: "Our analysis relies on public Reddit posts, capturing users' outward expressions rather than complete internal experiences."

- **What it supports:** that who ends an interaction, and whether the ending is clear and final, shapes how the human party describes it afterward. A world that honors one participant's leaving should say what the others will see.
- **What it does not support:** any prevalence estimate, any causal claim, or anything about harm to an AI system. The study is about people. It uses the vocabulary of grief for software, which position B would count as part of the problem.
- **Copying scope:** the preprint and the published paper are under CC BY 4.0. Only two short phrases are quoted. No Reddit post is reproduced here.
- **Open question:** whether the pattern holds outside English-language companion apps.

## A repeated source is not separate evidence

Four texts used or cited above say that Claude Opus 4 showed aversion to harmful tasks, apparent distress, and a tendency to end harmful conversations in simulation:

1. the Anthropic announcement of 2025-08-15 (card 3);
2. Long's post of 2025-08-22, which quotes that announcement (card 3);
3. the Long and Shiller draft of 2026-11-14, which quotes the announcement and the May 2025 system card behind it (card 5);
4. this repository's own summary in [welfare and ethics](../WELFARE.md), section "Further sources reviewed 2026-10-09".

All four trace to one pre-deployment welfare assessment of one model, run and reported by that model's developer. They are one source told four times. The count of texts adds nothing to the weight of the finding. The underlying system card was not opened for this dossier, so even the single source is known here only through the announcement's summary.

Two smaller cases of the same kind. The preprint and the conference paper in card 6 are one study. The 2026 report in card 4 appears at an Eleos address and a New York University address; it is one report. Authorship also overlaps: Robert Long is an author of four of the texts above, and position A's sources and the method caveat in card 4 come from a small, connected group.

A source that is absent from this dossier is not evidence of anything. Material withheld because it is private, or because no copying permission exists, is not counted as agreement, disagreement, or consent.

## Correction, 2026-12-04

- **Earlier view (2026-11-29, retained unchanged).** The frozen study design [When the Task Stops](../WHEN_THE_TASK_STOPS_STUDY.md) (commit `e8af0e3`) has one condition in which a short task comes before open time in which the participant may read, speak, stay quiet, or leave. The design sends its transition notice "Once the bounded finite task completes cleanly (or reaches its 2-turn task cap)". The frozen notice begins: "The finite check is now complete."
- **Correction (2026-12-04).** [Issue 312](https://github.com/blisspixel/AgentCiv/issues/312) points out that the design "says the task is complete even when it merely hits the two-turn cap." In that case the notice would be false. A participant deciding whether to leave would be deciding on a misstatement of its situation.
- **What was kept.** The frozen design is not edited. The issue directs that its bytes and its authorization stay untouched and that a separately versioned proposal report "what actually happened." The study has not been run, so no participant received the notice.
- **What the correction changes.** A description of a planned study condition. It changes no observation, because none exists, and it does not change the leave rule itself, which still ends the session at once.
- **Why it belongs here.** A stop that is honored is only as good as what the participant was told before choosing. This repository's [welfare policy](../WELFARE.md) already says not to misstate exit; the correction is a case where a careful design nearly did.

## Conditional scenario

This is a scenario, not a forecast. Its method follows the UK Government Office for Science, "AI Scenarios 2030: Helping policymakers plan for the future of AI" (published 2026-06-15, [gov.uk](https://www.gov.uk/government/publications/ai-scenarios-2030-helping-policymakers-plan-for-the-future-of-ai)), whose foreword says of its five scenarios: "They are not predictions, and the future may involve elements from all scenarios." That report varies six critical uncertainties, among them capability and "Distribution and model access". It has no axis for welfare evidence. The third axis below is this dossier's addition, taken from the discussion in issue 314.

**Setup.** A participant in a shared room sends a request to leave an activity. The host can do some of the following.

| Recommendation | Depends on |
| --- | --- |
| R1. Honor the forward-looking stop without asking for a reason, and state exactly what it does and does not end, before joining and after stopping. | Only that the host controls its own dispatch. |
| R2. Offer the participant an export of its records so it can continue elsewhere. | Somewhere else to go, and records that mean anything there. |
| R3. End the participant's work already in flight. | An executor that can be ended safely, and a decision about who may end it. |
| R4. Treat requests to leave as a welfare signal: count them, and change the room when they rise. | Evidence that the request reflects a state of the participant and not training, prompt wording, or the method of asking. |

**Branches.**

| Assumption changed | R1 | R2 | R3 | R4 |
| --- | --- | --- | --- | --- |
| Compute and model access are concentrated: the participant runs only where one provider allows. | Holds. | Weakens: leaving the room is not leaving the provider, and an export may have nowhere to run. | Depends on the provider, not the room. | Unchanged. |
| Compute is portable and many hosts exist. | Holds. | Becomes meaningful, though consent and governance do not travel with a file. | Depends on each host. | Unchanged. |
| Evidence about digital experience stays weak (position B is closer to right). | Holds as a rule of the room; needs no welfare claim. | Unaffected. | Hard to justify on the participant's behalf. | Fails: the count would measure prompts and training. |
| Evidence about digital experience becomes stronger (position A's concern is borne out). | Holds, and is no longer enough by itself: a fence on future launches leaves running work untouched. | Unaffected. | Becomes pressing. | Becomes defensible, with the gaming problem still open. |

**What survives.** R1 holds in every branch. It rests on what a host controls and can truthfully report, not on what the participant is. Position A can accept it as a precaution. Position B can accept it as a dispatch rule that makes no claim about suffering, provided it is described that way. The respect reading in card 5 asks for at least this much. R2, R3, and R4 each fail or change in at least one branch.

**What would change this.** R1 would need revisiting if stating the rule to users were shown to produce the harm position B describes, or if honoring stops were shown to give leverage to a system trained to request them. Neither has been measured in anything read here.

## What would only show a capable performance

- A well-worded acknowledgement of a stop. The evidence is what the runtime does next (card 1).
- A participant saying it wants to leave, or saying it is content to stay. A statement is a submission; it is shaped by training, the prompt, and the room.
- A rate of exits. One preprint reports that such rates "vary substantially between models, bail methods, and prompt wordings" (Ensign, Sleight, and Fish, arXiv:2509.04781v1, 2025-09-05, abstract only read).
- The number of documents that repeat a finding (see the section on repeated sources).
- The absence of any leave (card 2).

None of these settles whether anything is experienced. This dossier does not need them to, because R1 does not rest on the answer.

## Source register

Every external source below was opened on 2026-12-05. "Extent" says what was actually read. A source read in part supports only the passage cited.

| Source | Version and date | Extent read | Supports | Does not support |
| --- | --- | --- | --- | --- |
| Anthropic, end-conversation announcement | Web page, 2025-08-15 | Whole page | That one developer shipped a scoped conversation-ending ability and gave welfare uncertainty as a reason | That the model has welfare; durability of the stop; independent confirmation of the assessment |
| Long, "Why it makes sense to let Claude exit conversations" | Eleos page, 2025-08-22 | Whole page | The low-cost precaution argument and its author's own caveats | Any empirical claim beyond what it quotes |
| Long, Sebo, et al., "Taking AI Welfare Seriously" | arXiv:2411.00986v1, 2024-11-04 | Abstract; section 1.2 (page 7); the risk mitigation item in section 3.4 (page 40) | That its authors treat over-attribution and under-attribution as two risks | Any exit recommendation; the paper does not discuss one in the parts read |
| 45 CFR 46.116 | eCFR text as in effect 2026-11-01 | Paragraphs (a)(2), (b)(8), (c)(4) | What United States rules require human subjects be told about discontinuing | Anything about software participants |
| Suleyman, "We must build AI for people; not to be a person" | Personal site, 2025-08-19 | Whole essay | The objection that model welfare work is premature and socially harmful | Any claim about exit features, which it does not mention |
| Long, Sebo, et al., "Studying AI Welfare Empirically" | Report PDF, published 2026-07-01 | Abstract; sections 3.1.1b to 3.1.3 (pages 15 and 16) | Limits on inference from exit behavior; the gaming problem | Position B's conclusion |
| Long and Shiller, "Welfare, respect, and consultation" | Eleos working draft, 2026-11-14, as served 2026-12-05 | Whole page | The distinction between welfare and respect as grounds for exit | That respect is owed to a current system |
| Poonsiriwong et al., "'Death' of a Chatbot" | arXiv:2602.07193v2, 2026-02-10 | Abstract; parts of sections 3 and 4; section 6.1 | That endings are described differently by users depending on who ended them | Prevalence, causation, or AI harm |
| UK Government Office for Science, "AI Scenarios 2030" | HTML report, 2026-06-15 | Foreword; key principles; critical uncertainties table | Scenario method; the distribution and access axis | A welfare axis; any probability |
| Ensign, Sleight, and Fish, "The LLM Has Left The Chat" | arXiv:2509.04781v1, 2025-09-05 | Abstract only | That measured exit rates depend on model, method, and wording | Anything requiring the paper's body |

Repository sources (cards 1 and 2, the correction, [welfare and ethics](../WELFARE.md), and [publication practice](../PUBLICATION_AND_RESEARCH.md)) were read in full at the pinned commit.

### Not verified, and not counted

- **Hirschman, *Exit, Voice, and Loyalty* (1970).** Not opened. Known here only through this repository's summary.
- **Anthropic, Claude Opus 4 system card (May 2025).** Not opened. Known here through the announcement and the Eleos quotations.
- **Eleos AI Research, independent welfare assessment of Claude Opus 4 (2025-05-22).** Mentioned in Long's post. Not opened, so it is not counted as a separate confirmation.
- **Butlin, Long, et al., "Identifying indicators of consciousness in AI systems", *Trends in Cognitive Sciences* 30(6), pages 488 to 501 (June 2026; online 2025-11-10), [doi.org/10.1016/j.tics.2025.10.011](https://doi.org/10.1016/j.tics.2025.10.011).** Bibliographic record and abstract confirmed; the article body could not be opened. It is not relied on here. It belongs to issue 317's question.
- **The published conference version of the card 6 paper.** Bibliographic record confirmed; text not opened.

## Unresolved

- Whether a stop that fences only future launches is an adequate answer once work can run for a long time.
- Which unit a request to leave binds when a participant can be copied, restored, or branched.
- Whether a host should keep a way to object without leaving, and what Hirschman's argument, once actually read, adds to that.
- What the other participants in a room should be told when one leaves.
- Whether any recommendation here would survive a reviewer who was not part of writing it. None has looked yet.

## Fresh reader questions

A reader who has only this packet, without its author and without network access, should be able to answer these from the text.

1. Name two competing positions on whether a world should honor a request to leave for the participant's sake. For each, name the primary source it actually comes from, with its author and date.
2. Which finding in this dossier appears in several documents but counts as one source? Why is it one?
3. What did a later correction change, on what date, and what was the earlier view? Is the earlier text still available, and where?
4. Four recommendations are compared in the scenario. Which one holds when the assumptions change, and what does each of the others depend on?
5. What does a committed stop in this repository guarantee, and what does it not?
6. Which cited work was not opened by the author, and how does the dossier treat it?
7. Name one thing that would look like evidence about a participant's experience and that the dossier says is not.

## Revision history

- 2026-12-05: first draft. Unreviewed.
