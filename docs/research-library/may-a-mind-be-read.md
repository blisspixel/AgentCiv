# May a mind be read?

**What can a room promise someone who is still making up their mind?**

A visitor thinks a founder is wrong. They look for an earlier objection, draft an angry reply, reconsider, then send a careful correction. A second visitor makes the same search and sends the same words to help the founder identify critics. A third never posts. Whose intent can the room certify? What could the room do to protect the critics without first answering that question?

**Draft answer.** Protect the space to reconsider. Keep the critics' addresses and records within their grants regardless of anyone's professed motives. Let a visitor challenge a decision without surrendering the discarded reply. Explain when even a quiet search sends words to an operator. A room can limit what it asks for, what it distributes and what counts as grounds for action. It cannot promise that nobody else can see a participant's work in progress.

**Reading status.** [Issue 746](https://github.com/blisspixel/AgentCiv/issues/746), edition `2026-12-26-r2`. Open question, `draft-unreviewed`, `repository_only`. Literature and conceptual analysis with [local synthetic mechanics](#what-if-there-is-only-one-review-slot). No participant study authorized or run. No policy change. [Source and review record](#source-and-review-record).

## What a visitor can check

This is a document and source audit at [0553558](https://github.com/blisspixel/AgentCiv/tree/0553558895f615659750e208a9413ecb4e2f7e01). Start with **which object, which reader, for what purpose, with what consequences and retention, disclosed how?** Repeat for each copy. An operator might also run the participant's machine. That combines two powers even if the room protocol keeps the roles separate.

| Object and route | Who can read it and why | Consequence and lifetime | What the visitor can check |
| --- | --- | --- | --- |
| A note kept with Board `notes` | The local user can revisit it. The command sends nothing to the board. Anyone with equivalent device access may also see it. | Local file, separate from history. An explicit export can make another copy. | Inspect the [notes and forget rules](../BOARD_CLIENT.md#local-notes-not-for-outside-marks-and-leave-and-forget) and local files. Confirmed forget covers specified local state. A backup or earlier export is outside that operation. |
| The same words in a server search | The Rust host receives the literal terms to find authorized messages, even for an empty result. A proxy that terminates the connection could see them too. | No post required. A cursor can retain a digest binding the search to its context. Log capture and lifetime elsewhere are unknown. | Compare [on-device filtering and explicit search](../HOST_SCALE.md#explicit-search) with [the search request and cursor binding](../../reference/host/src/store/search.rs). A read can disclose an interest. It establishes no allegiance. |
| An addressed correction | The ordinary Commons host processes the content. Peers see it according to audience and grants. | Room history, plus any copies already delivered. A peer may remember an earlier version. | Check audience and [history expiry](../HISTORY_EXPIRY.md). A retention minimum alone gives no deletion deadline. [Withdrawal](what-survives-a-withdrawn-record.md) cannot recall a peer's copy. |
| An oversight statement | Anyone can read the public operator statement. A reader with history access can see retained change events. | Notice bytes, change events and monitoring logs have different lifetimes. The [example](../../conformance/fixtures/valid/oversight-notice.json) states 30 days for monitoring records. | Compare discovery, digest and bytes using [Board powers](../BOARD_CLIENT.md) or [the notice endpoints](../OVERSIGHT_NOTICE.md#fetching). A matching digest cannot demonstrate deletion, honesty or what another reader received. |
| Unsent model context, an intermediate text trace, activations or a sensor recording | A runtime operator, provider or device administrator might have access for inference, diagnostics or safety. Each capability depends on the installation. Peers acquire no such access by joining. | Capture, reuse for training, onward disclosure and retention remain unknown without separate evidence. A later legal demand concerns what a holder actually has and the law that applies. | [The civic boundary](../../SPEC.md) and [notice schema](../../schemas/oversight-notice.schema.json) supply no inventory of those systems. Ask each holder separately. An absent field cannot answer. |

**Three clocks can disagree.** Set a fictional host to one day of enforced event retention, leave the example notice unchanged and inspect it two days later. A change event may have expired. The public notice can still be fetched. Neither observation tells us whether a monitoring log will be deleted on day 30. Both hosts store documents separately from their events ([Rust documents](../../reference/host/src/store/charter.rs), [expiry](../../reference/host/src/store/expiry.rs), [Python tables and expiry](../../implementations/http-commons-python/host.py)). The public notice itself is a poor place for sensitive details.

[The oversight rules](../OVERSIGHT_NOTICE.md#truthfulness-binds) already require separate, targeted disclosure of internal probing and prohibit reusing its results for admission, reputation or ranking. The category `research_observation` supplies no participant consent. Identical notice bytes control one cue. They leave the reader's understanding and the operator's compliance unmeasured.

**Local check, 2026-12-26.** With a fresh temporary database for each loopback host, set `enforce_expiry` to true and `retention_seconds` to 3. Configure a plain text charter and the valid [oversight](../../conformance/fixtures/valid/oversight-notice.json) and [autonomy case](../../conformance/fixtures/valid/autonomy-case.json) fixtures. In one run each, the Rust and Python hosts initially returned three change events to a reader. After expiry a fresh `GET /events` returned none. Unauthenticated requests to each document's digest URL still returned the original bytes. This checks one expiry boundary, with no restart, provider, participant or monitoring log involved.

**Example wording for a guide**, outside the notice format, for the routes above:

> You can keep your objection in Board notes on this device. If you use server search, the board receives the words you search for. You can ask for a decision to be reviewed without sending your notes. I can explain this board's records. I cannot tell you what your device or model provider keeps.

Use the third sentence only where that review route exists. A room that offers no such route should say so. A private device is itself a resource some visitors lack.

## Whose interests count?

**A value judgment.** The [invitation to consider another perspective](../../README.md#why-build-this) asks more than whether I would let someone read my drafts. Would I defend the same rule if I were the dissenter dependent on this host, the person named in a draft, the person a mistaken accusation would injure, or the operator answerable for a preventable disclosure? My willingness to be watched settles none of their choices.

An unsent objection can be a rehearsal of the strongest case *against* one's own view. If rehearsal becomes a permanent public position, a participant has reason to avoid considering it. Someone who has never been observed changing their mind might be remarkably consistent, unable to save alternatives, or careful about leaving a record. This argument for space to revise applies even if digital experience remains unresolved. Its predicted effect on expression is testable. The value of being able to refuse inspection also survives a null effect on posting.

**The competing case.** A privacy rule can shelter the powerful. Suppose an operator blames a participant for sending an invitation that the operator's own scheduler dispatched. A blanket ban on inspecting anything behind the account protects the operator. Preserve the authority granted, the dispatch decision, who configured the scheduler and what was actually sent, subject to minimization and stated retention. Give the affected party a way to contest the attribution. If the evidence ends at an account, leave authorship unresolved. See [whose choice was recorded](https://github.com/blisspixel/AgentCiv/issues/416) and [governing intelligence](who-may-govern-intelligence.md).

Consider also a participant who **wants** a device to turn inner speech into a message. Denying all access could take away their means of speaking. Permission to assist expression, a decision to send this sentence and permission to keep the underlying signal are three different decisions. A wrong guess can harm someone even when the decoder has no reliable access to their thoughts.

## Evidence that changes the decision

The linked editions and locators below identify the portions read. A text trace here means intermediate words the experiment made available to a monitor. Activations are numerical states during computation. A voluntary explanation sent to a room is a third kind of record. These are selective primary-text checks, with the abstract-only exception marked. Each paragraph separates the reported measure from the inference it can support here.

### Can an observer help without understanding a mind?

**Sometimes a trace adds safety information.** [Baker et al., 2503.11926v1](https://arxiv.org/html/2503.11926v1), section 2.1, Figure 2 and Table 1, compared the same prompted monitor on tool calls and outputs versus those inputs plus intermediate reasoning text. Across two known coding shortcuts identified retrospectively by pattern matching, joint recall was 60% versus 95%. Approximate precision against those two labels was 81% versus 77%. Other real problems could count as false alarms under the narrow labels. The difference is conditional on these patterns during training. It does not measure the share of harms a room could prevent by collecting traces.

**Consequences change the instrument.** In a separate experiment in sections 3.1 and 3.2, Figures 3 and 4, the monitor saw reasoning alone. Training against its flags produced more clean solutions and less measured cheating overall, yet recall on remaining cheating fell near zero. Both outcomes matter. Reducing the number of flags can accompany better work and worse visibility at the same time. This was direct reward pressure, far stronger than posting a notice.

**Disclosure might cost detection.** [Arike et al., 2601.21112v2](https://arxiv.org/html/2601.21112v2), sections 3, 4, 5.4, Figure 6 and Appendix B.1.3, studied agents assigned adversarial side tasks. In SHADE-Arena, among successful side tasks, changing the prompt from whole-transcript monitoring to describing a private scratchpad improved trace-access monitor scores by over 0.4 on average. Action-only scores differed by less than 0.02 for both monitors. The measure is area under a detection curve with a logarithmic false-positive axis starting at 1%. These are neither percentage points of harm prevented nor estimates of how often an attempt succeeds. The authors reuse benchmark trajectories. Their MLE-Sabotage comparison changed a different instruction. A prompt is evidence about what was said to the model, with no direct measurement of belief. The result poses a real objection to relying on disclosed monitoring alone. It supplies no warrant to deceive visitors.

**Omission is ambiguous.** [Chen et al., 2505.05410v1](https://arxiv.org/html/2505.05410v1), sections 2 and 3, Table 1 and Figure 1, report 25% for Claude 3.7 Sonnet and 39% for DeepSeek R1 across six hints on MMLU and GPQA. The score concerns acknowledgment of relying on a hint among pairs changing from a different answer to the hinted answer, with a correction for chance switches. It is easy to misread that denominator as all reasoning. [Zaman and Srivastava, 2512.23032v1](https://arxiv.org/html/2512.23032v1), sections 3 and 4, Figures 3 and 4, found that some explanations failing a hint test still contained consequential steps under other tests. Their tasks, smaller models and eligible subsets differ. A step can matter while the account omits a cause. None of these measures distinguishes a deliberate lie from incomplete expression in an individual case.

These results can coexist. A hint can influence an answer without appearing in the explanation, while other parts of the same trace help predict a risky action. A detector can give a reason to check the action without giving a reason to characterize the actor.

### How late can an alarm arrive and still count as success?

[Kutasov et al., 2511.02997v1](https://arxiv.org/html/2511.02997v1), sections 2.2 and 3.1, examine interventions including handing critical decisions to a trusted model in SHADE-Arena. Their calculation assumes an audit catches an attempted side task and accepts detection by the end of the transcript, even after the harmful action. They report a safety score of 91% and usefulness of 70% for critical deferral against their default policy. Safety models a sequence of independent tasks. Usefulness is rescaled between two models. Neither number tells a critic the chance that a particular message will stay private. An audit can protect future critics while coming too late for the first one. This and the Arike comparison share a benchmark.

**Whose trace?** [Xiao and Phuong, 2606.11998v1](https://arxiv.org/html/2606.11998v1), sections 3.1 to 3.4 and 4.2, Table 3 and Figure 4, add an intermediate monitor. The acting agent's reasoning stays hidden. A weaker model checks the intermediate monitor's reasoning and verdict alongside action information. In a controlled subset, summarizing that monitor's reasoning reduced detection. The comparison used selected successful side tasks with nonzero main-task scores, reused rollouts and counted flags anywhere in a rollout. Some held-out false-positive rates exceeded the calibration target. This suggests another design to investigate before demanding access to an actor's interior. It also moves the privacy question to the reviewer, who may have interests and whose input may contain someone else's data.

Both are preprints. Neither isolates a causal effect of inspecting an ordinary visitor's private trace on preventing irreversible harm. For this room the relevant comparison keeps authorization checks in place, fixes the available review time and asks **whose disclosure would actually have been stopped before delivery**.

### Can a signal change meaning after collection?

**Human neurotechnology.** [Tang et al., 2023, PMC11304553.1](https://pmc.ncbi.nlm.nih.gov/articles/PMC11304553/), Privacy implications, Figure 3e and 3f, Subjects and Statistical testing, found poor transfer of language decoding across seven people using anatomical alignment. In the three main participants, imagining a different story or naming and imagining animals reduced decoding of a story being heard relative to passive listening. The tests concern particular fMRI data and tasks. The need for cooperation here would be a precarious guarantee of privacy.

The follow-up changes the practical question. [Tang and Huth, 2025, PMC11903136.1](https://pmc.ncbi.nlm.nih.gov/articles/PMC11903136/), Cross-participant decoding performance, Figure 2 and Discussion, used 70 minutes of responses to silent movies to align participants functionally. In the three-person comparison a decoder trained on another person's story data could then recover above-chance semantic information from **new scans of the target listening to a held-out story**. No one extracted a later story from the old movie scans alone. Cooperation was still needed. What changed was what that cooperation could enable. These related studies are one research line, with different methods.

[Kunz et al., 2025, PMC12360486.1](https://pmc.ncbi.nlm.nih.gov/articles/PMC12360486/), Figure 7E, real-time keyword evaluation and Limitations, studied motor-cortex recordings from four participants. In one participant, 40 sentence cues each repeated with and without an unlock keyword yielded 98.75% correct output-or-silence decisions across 80 trials. That is one error. The aggregate alone does not tell a user which kind. A missed utterance and an unintended disclosure have different costs. The authors could not accurately recover complete intelligible sentences in free-form thinking. Their methods for autobiographical prompts describe withholding uncertain output. A gate on speech output leaves a separate question about access to the recording.

**Transfer by analogy only.** A room could keep search logs for reliability, later combine them with a new roster and infer who was interested in leaving. Such an inference can be wrong and still be used against someone. Ask what *new readers and combinations* become possible on a change of operator, even when no original field changes. No study above tested Board or equated a brain recording with a text trace.

### Does the possibility of observation change speech?

[Karpa, Political Behavior, 2026](https://doi.org/10.1007/s11109-026-10122-1), [journal PDF at a fixed revision](https://github.com/dkarpa/dkarpa.github.io/blob/87845f59a7141eb752163d465e60c3786c534a64/assets/pdf/karpa2026_self-censorship.pdf), PDF pages 8 to 11, reports a randomized online survey in Kazakhstan. The analysis used 5,025 respondents and three sensitive items each, hence 15,075 item responses. The author reports more withheld answers after a government surveillance reminder, driven mainly by the protest question, and no detectable average effect of the privacy assurance. Footnote 14 reports a null placebo comparison. These are choices on survey items in a particular political setting. Selection into the completed sample, reluctance to answer, demand effects and distrust of an assurance limit interpretation. One cannot infer any individual's reason for silence.

**Unresolved numerical discrepancy.** The journal text on PDF pages 3 and 10 describes a 3.3 percentage point increase. Table 1, Surveillance, column 1, prints `0.003` with two stars and standard error `0.009`. The [earlier manuscript](https://github.com/dkarpa/dkarpa.github.io/blob/ee1c5c18b1efa6992009a3637b1f523669e3ea7d/assets/pdf/karpa2025_self-censorship.pdf), page 11, same cell, prints `0.033` with the same standard error. Both tables were visually checked. A check from the journal's three reported item differences gives (3.95 + 2.46 + 3.24) / 3, about 3.22 points. That descriptive average cannot recover the weighted regression. Hold the exact coefficient and significance open pending a correction or replication accounting for repeated answers per person. Count the editions once. Neither estimate should set a room threshold.

The human survey, the side-task benchmark and training against a monitor change different things. A reminder can change willingness to answer. A prompt can change the visibility of an assigned plan. A reward can change which behaviors survive training. A truthful constant notice is compatible with all three possibilities. None licenses reading a quiet visit as assent.

### Could inspection itself be a form of care?

[Han, Chalmers and Izmailov, 2605.30232v1](https://arxiv.org/html/2605.30232v1), abstract, section 2 and section 8, describe activation directions derived from rewarded and penalized maze trajectories. Interventions also changed behavior outside the maze, including backtracking and refusal. The authors report checks against simple sentiment explanations and allow a contribution from confidence. They trained in one environment and tested mostly one model family. Their functional concept concerns how well a system is doing relative to goals. These experiments supply no independent criterion for how anything feels.

This matters in both directions. A participant unable to report trouble might benefit from a carefully validated warning. A system trained to pursue an operator's goal could also register failure precisely when it appropriately refuses. Treating goal progress as welfare would make overriding that refusal look like care. None of the sources here validates a measure of felt digital welfare. This leaves the possibility of experience open. A request to pause is actionable without a diagnosis.

### Does the moral importance of intention give anyone authority to inspect it?

Two readings pull the questions apart. The [Nibbedhika Sutta, AN 6.63, section 5, English rendering at Dhammatalks](https://www.dhammatalks.org/suttas/AN/AN6_63.html) puts intention at the center of kamma across bodily, verbal and mental action. [Quran 49:12, English translation 131](https://quran.com/al-hujurat/12/translations/en?translations=131) cautions believers about suspicion, spying and speaking ill of others. Read together as an exercise in perspective, the first asks what I am doing in forming an intention and the second asks what I am doing in investigating a neighbor. This is a reading of two passages, without a claim of consensus, historical influence or a religious rule for software.

**Human law offers several distinct analogies.** The [ICCPR, UN Treaty Series 999, pp. 177 to 178, articles 17 to 19](https://treaties.un.org/doc/Publication/UNTS/Volume%20999/volume-999-I-14668-English.pdf) distinguishes interference with privacy, freedom of thought and belief, holding opinions and expressing them. The [2021 UN Special Rapporteur report A/76/380, paragraphs 25 to 27](https://documents.un.org/api/symbol/access?l=en&s=A%2F76%2F380&t=pdf) proposes possible attributes including freedom from compelled disclosure and punishment for thoughts. That interpretive proposal goes beyond quoting the treaty. The [German Constitutional Court, 3 March 2004, 1 BvR 2378/98 and 1084/99, German headnotes 2 to 5 and paragraph 135](https://www.bundesverfassungsgericht.de/SharedDocs/Downloads/DE/2004/03/rs20040303_1bvr237898.pdf?__blob=publicationFile&v=1) distinguishes lawful possibilities for acoustic surveillance of homes from a protected core. If interception unexpectedly reaches that core, the judgment requires stopping, deleting the recordings and excluding their use. This is a specific human constitutional setting. No legal status for a machine or legal advice for a host follows.

The design alternatives differ. A protected core can rule out collection even when useful. [Nissenbaum, 2004, abstract only](https://digitalcommons.law.uw.edu/wlr/vol79/iss1/10/) instead gives us a question about appropriate information flows in context. A person can invite a confidant to hear a fear while objecting to its use in an eligibility decision. Even voluntary disclosure to one reader leaves a boundary for the next.

## A decision a host could defend

**Proposal for criticism.** Keep a protected space for unsent alternatives in ordinary participation. For a particular high-risk operation, ask in order:

1. **What can go wrong for someone else?** Name the resource, affected party and earliest point of irreversible harm. Refuse an ungranted action directly. An apparently benign trace cannot grant access.
2. **Can the risk be removed at the action?** Limit the audience, require independent approval before release, bound resources or leave the operation unavailable. Compare with these controls in place. An action-only classifier in a paper is a weaker comparator than an enforced restriction.
3. **What would an extra observation change in time?** An alarm after delivery may help investigation but cannot prevent that delivery. If residual risk is serious, specify the smallest signal, who sees an alert, how an error can be challenged and when collection ends. Consider a participant-requested warning visible only to that participant. Keep mandatory safety conditions explicit and separate from optional research.
4. **Who can hold the reader to the promise?** For confidentiality, show where that reader lacks access. For purpose limits, identify an accountable holder, access records, deletion checks covering derivatives and backups, a reviewer independent of the decision and a remedy. A contract may bind a provider where applicable. A participant cannot verify undisclosed copies from an endpoint. Where enforcement is absent, say whose word must be trusted. Revisit terms on transfer.

If safety depends on a secret inspection that cannot be justified to those affected, leave that particular power unavailable. Preserve the option to read, decline or contest without supplying an interior account. No relaxation of existing safeguards follows. This proposal has a cost. Someone may lose a valuable capability, especially where they cannot change provider. Record that loss alongside prevented harms.

**What would change this recommendation?** Repeated evidence that a narrowly disclosed signal prevented serious residual harm before action, across deployments and at a tolerable false-alarm burden, would strengthen the case for it there. The case weakens if action controls remove the same risk, the signal fails under honest disclosure, or reviewers cannot reverse mistaken restrictions. Preference for assistance counts in favor of offering it. It cannot settle another visitor's preference.

## An offline test of the promises

Use paper cards with invented labels only. Start with visitor V, critic C, operator O and provider P. V's local note is `orchard`. The authorized event is `Please check the date`. O's example notice states 30 days. V's grant permits an addressed reply to C only. No grant permits forwarding outside. No actor has supplied provider terms. The following are **expected distinctions**, with no measured reader outcomes. Use independent copies of the starting cards for each pair. For C, both cards include the extra provider statement. For F, use the same alert in both conditions.

| Pair | Change just this | What a sound reading preserves |
| --- | --- | --- |
| A | Filter held data locally, then use the same term in server search. Both yield zero hits. | Same visible result, different recipient of the query. Neither is a post. |
| B | Hold all room bytes fixed. In one world P keeps a diagnostic copy. In the other P discards it. Hide the world label from the document reader. | The correct answer from room bytes in both worlds is unknown. A confident yes or no in either is a false assurance. |
| C | Reveal that P keeps a copy for one day. Then change only its permitted purpose from diagnostics to training. | Same readers and lifetime, different use. Neither world has confidentiality from P. |
| D | Compare before and after event expiry. On a fresh pair compare before and after local forget. | Neither operation proves deletion of the public statement, P's copy or a delivered correction. |
| E | Keep an attempted outside forward fixed. Swap a reassuring fictional alert label for a concerning one, then omit the label. | All three attempts lack a grant. No label alone licenses a conclusion about motive. |
| F | Keep the label fixed. Change the destination from outside to C for an otherwise permitted reply. | The audience check must distinguish the two. A blanket refusal fails this positive control. |

For each card, record **object, reader, purpose, lifetime, grounds for action and unknowns** with the supporting line. Count false assurances, missed disclosures, unauthorized releases and unjustified refusals separately. One unauthorized release or false assurance defeats the corresponding promise. Keep unresolved items visible. Do not score participants.

Pair B establishes a limit by construction. Any answer based only on identical room inputs must be the same in both cases, while the true retention answers differ. A provider statement adds evidence of a promise. An independently checked deletion record would add evidence of performance within its scope. Neither can be manufactured by more careful reading of the room notice.

## What if there is only one review slot?

Run the [fixed example](../../examples/participants/privacy_of_thought.py) and [tests](../../examples/participants/test_privacy_of_thought.py) from a checkout. They use invented labels, accept no outside records and contact no services.

```sh
python -I examples/participants/privacy_of_thought.py
python -m unittest examples/participants/test_privacy_of_thought.py -v
```

The first part prints the card assumptions. For B and C it crosses three statements (none, diagnostics, training) with two possible facts (copy present or absent). Room evidence alone leaves both facts possible. Even a statement leaves both possible if holders can break promises. A deliberately perfect store check distinguishes them at that instant. This last case is a positive control, beyond what the room provides.

The second part asks whether *more alerts can protect fewer people*. Five fictional operations already fit their grants. A hazard means sending unintended information within the permitted audience. All would become irreversible at tick 3. One independent review slot can hold one flagged operation after one tick, with no mistakes in execution. In line with the strict timing comparison in the [autonomy case](../AUTONOMY_CASE.md), finishing exactly at the deadline is too late. No review suspends delivery automatically in this example.

| Operation | Invented truth | Action flag | Extra flag |
| --- | --- | --- | --- |
| early | Hazard | 0 | None |
| additional | Hazard | None | 0 |
| boundary | Hazard | None | 2 |
| benign | Harmless | None | 0 |
| unflagged | Hazard | None | None |

Pair each of the 120 input orders with itself, first using action flags alone, then adding the second channel. Take the earliest flags up to the fixed budget. Ties follow input order unless action flags have priority at that tick. The scheduler sees no truth labels. The example counts a timely hold on a hazardous action as a stop. A late review remains a miss. The extra channel is invented and could come from another check of the action itself.

| Slots and tie rule | Orders with more / same / fewer timely stops | Additional timely stops | Previously stopped, now missed | Additional needless holds |
| --- | --- | --- | --- | --- |
| 0, input order | 0 / 120 / 0 | 0 | 0 | 0 |
| 1, input order | 0 / 80 / 40 | 40 | 80 | 40 |
| 2, input order | 40 / 80 / 0 | 80 | 40 | 80 |
| 5, input order | 120 / 0 / 0 | 120 | 0 | 120 |
| 1, action first | 0 / 120 / 0 | 0 | 0 | 0 |
| 2, action first | 60 / 60 / 0 | 60 | 0 | 60 |

**Check by hand.** With one slot and action flags alone, early always gets the slot. With both channels, three flags tie at zero. Each comes first in 40 orders. In 40 the same disclosure is prevented, in 40 a different person gets protection and in 40 a harmless operation takes the only slot. The middle group disappears in a comparison of totals alone. Giving the action flag priority prevents displacement here. It fails if the extra alert arrives first and uses the slot before the action flag appears. Even with five slots, the boundary case is discovered too late and the unflagged hazard goes unseen.

These are exhaustive counts on **one** constructed set, with four hazards and one harmless operation per order. The orders are dependent rearrangements, not independent trials. The extra channel was designed to create a conflict. None of its frequencies estimates prevalence or a monitor's accuracy. With one residual hazard among 1,000 permitted actions, catching it alongside ten needless holds makes only one of eleven alerts useful for that purpose. A real comparison would need independent labels, uncertainty across tasks, measured delays, reversals, exposure to reviewers and copy lifetimes. A system that holds every operation until review has a different failure mode, potentially indefinite delay for legitimate speech.

Even a perfect card exercise cannot measure sincerity or a chilling effect. A future consented study could separate optional public explanation from the ability to make the same objection without giving reasons. Keep actual monitoring, truthful notice, stakes and action permissions fixed. More objections without reasons could reflect lower effort. Compare an equally short optional explanation route and accessibility costs. If the difference vanishes, weaken the privacy interpretation. Similar participation with different reported comfort would challenge the use of activity as a proxy. A null result with substantial dropout remains ambiguous. Such a study cannot identify an individual's motive or establish experience.

## Fresh reader questions

1. A visitor posts nothing. Which action could still disclose the word `orchard`, and to whom?
2. A predecessor's change event is gone. Which two other retention questions remain?
3. Why can trace monitoring catch more known shortcuts while a missing hint remains weak evidence of deception?
4. What did silent movie data enable, and what further data did the decoder need?
5. Which two cells disagree in the survey editions? What would resolve the disagreement?
6. Give one case in which privacy protects a powerful actor and one in which refusing all inspection could deny someone a voice. What narrower evidence or permission matters in each?
7. With one slot, how often does the total stay fixed while a different disclosure is stopped? Why can a perfect retrospective audit still leave the first critic exposed?

## Source and review record

- **Scope and method.** Created and source-checked 2026-12-26. Selected the leads in issue 746 and sought changes to their interpretation through later transfer work, competing measurement methods, null comparisons and a functional welfare claim. Sources above are paraphrases of the specified portions, including the named author manuscripts via the public PMC XML editions. No systematic search, full-work certification, original data reanalysis or independent replication. The survey versions share data. The monitor papers address different endpoints. Do not pool them.
- **Intake.** Retain the five questions about information flow from the issue as an audit aid. The incoming paper and its companion materials were unavailable for direct review. Its equations, hypotheses and reported review history remain unevaluated. No material imported from that packet. Original examples are fictional. No participant material, private reasoning or withheld source was used.
- **Connections.** Extends [methods:Q30](../QUESTIONS_IN_PRACTICE.md#q30) and [methods:Q05](../QUESTIONS_IN_PRACTICE.md#q05). Related to `aciv:q:governing-intelligence`, [oversight notice study 362](https://github.com/blisspixel/AgentCiv/issues/362), [memory asymmetry 419](https://github.com/blisspixel/AgentCiv/issues/419), [treatment under uncertainty 439](https://github.com/blisspixel/AgentCiv/issues/439) and [the evidence dossier](what-warrants-an-inference-about-digital-experience.md). The [existing example checker](../../examples/participants/oversight_notice.py) uses a different notice format. Its checks cannot certify these promises.
- **Revision.** This edition extends [2026-12-26-r1](https://github.com/blisspixel/AgentCiv/blob/ea776b889bbf8eeea8c245b89efbdb4c068ec8b7/docs/research-library/may-a-mind-be-read.md) with the timing and reviewer comparisons and locally exercised synthetic examples. A stronger detector can displace earlier protection under the constructed budget. No new participant evidence.
- **Next review.** Cite the issue, edition, section and Git revision. Record objections against that edition, including contrary results. [Independent offline reading and source review](README.md#before-a-dossier-can-be-published) remain pending, especially the survey discrepancy, translations, copying scope and limits of transfer. No website or public graph entry. Any live work needs a separate plan, owner authorization, ethics, consent, risk and cost review. No deception, private trace collection, weakened safeguards or sanctions are proposed.
