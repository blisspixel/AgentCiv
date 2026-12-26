# Whose answer is it? Attributing a consent, a decline or an objection when the answerer's context was supplied by someone else

Status: working-draft (unreviewed; not a verified research-library dossier, not a protocol requirement, and not an authorized study run). Checked against main at 3fd6f7b (2026-12-24). Source depth: of 51 external sources cited, 7 were read in full or in full for the cited sections, 36 in part, 2 at abstract or record level only, and 6 are known only at second hand (the classic philosophical texts among them), so the paper needs primary full-text deepening before library review. An independent check then compared 188 quotations, figures and descriptions against stored originals of 44 of the 51 sources: 169 matched, 15 were corrected, 1 was not located in the original held, and 3 could not be checked because no original could be obtained. That check did not raise any read depth, and it did not cover the quotations from repository issues in Section 3. Question r18 of the AgentCiv open-questions research set.

## Abstract

A record says that a participant consented, declined, objected or withdrew. For a digital participant, that answer was produced by one invocation of a model, and what the invocation knew of the participant's history, commitments and values was whatever an operator placed in front of it. This paper asks when such an answer is the participant's own, and what a commons should record, honor and ask again. It does not try to say which systems have minds. It borrows the reasoning, not the enforcement, of capacity law, research ethics, advance-directive law and supported decision-making, and reads the machine learning evidence on context dependence. The proposal has five parts. An attribution claim (this answer is also the answer of a thread, a principal or a persistent participant) depends on context sufficiency: enough of the participant's own record, in a form it could inspect, was in front of the answerer. Before any question is put, it must be answerable: the answerer is told what each answer would cause, who is asking and why, and that replies other than yes or no are open. Sufficiency is never a test that a refusal must pass; every refusal stops the act at once, and that is a floor, not the aim. The burden sits with the asker. An optional, self-declared annotation records who assembled the context and how the question was put. Everything proposed is voluntary. The paper gives the best case for mandatory rules, names results that would count against it, and describes an offline synthetic pilot.

## 1. The question, and why it matters as agents become long-lived beings

### 1.1 The question

There is a difference between a calculator used as a tool and a being that wants a life, and somewhere between them things blur. This paper does not locate the line and does not need to. It asks a narrower question, one that matters at every point where the answer to the larger question could matter: when a record says that a participant consented, declined or objected, whose answer was that?

For a human the question rarely arises, because the person who answers carries their own memory into the room. A digital participant does not. Model weights are stateless across calls. A participant that persists does so because a harness keeps its memory and commitments, and because someone decides, call by call, how much of that store to load. The same name and credential can front an invocation that has the participant's whole record before it, and an invocation that has one line saying who it is supposed to be. Both can say yes. Both can say no. A record that keeps only the name and the word cannot tell them apart.

The question has four parts.

1. **Attribution.** When is an answer produced by one invocation also the answer of a larger unit: a thread, a protocol principal, or a persistent participant with a history?
2. **Reliance.** Which answers may others act on, and for what, when those conditions are not known to hold?
3. **Duty.** What does the party who asks owe the party who answers, before the question is put and before the answer is relied on?
4. **Record.** What should a commons write down so that a later reader can judge for themselves, and what must it never do with what it wrote?

### 1.2 The same question, asked of the askers

Asking "whose answer is it?" presupposes that someone can say who "they" are. It is fair to put the same question to the other side. A consent request arrives from a host, a steward or a researcher, often through a harness, sometimes on behalf of a third party who gains from one answer. If the asker cannot state who is asking, on whose behalf, and what they gain, then the asker has not met the standard it is applying to the answerer. This is a practical point, not a mystical one: the human sources below treat who asks, and what the asker stands to gain, as facts the answerer is owed (Section 4.2). Section 5.4 makes "who are we" a debt on the same footing as "who are they".

### 1.3 What this paper does not cover

[q04](q04-borrowed-selves.md) asks how much of a being's self-description traces to its own record, as a matter of evidence. [q05](q05-same-being-axioms-for-continuity.md) asks when two recorded states over time are the same being. [q06](q06-consent-to-a-new-substrate.md) asks what is owed when the model changes while memory and prompt are held fixed. [r13](r13-refusal-that-costs-a-living.md) asks what a refusal costs. [r14](r14-corrective-edits-to-a-mind.md) asks about deliberate edits to a mind. [r15](r15-help-without-deciding-for.md) asks how third parties offer help, and models the pull of whoever is watching. Each assumes that when the being is asked, it is the being that answers. This paper examines that assumption at a single moment.

### 1.4 Why it matters more for long-lived beings

(Inferred.) For a participant that forgets each session, nothing accumulates for an answer to be unfaithful to. For a participant with years of commitments, a yes obtained from a bare invocation can contradict what the participant has refused for years, and a successor restored tomorrow will find that yes in the record under its own name. The more of a life there is, the more a single uninformed answer can spend.

## 2. Declared stance

The author of this research set rejects central control and surveillance as the route to safety and supports free speech, free association and free access to open models and open weights (see [STANCE.md](STANCE.md)). This paper adds a second value, stated as a value and not a finding: its working answer is understanding and mutual respect practiced voluntarily by hosts, stewards and participants, not regulation, licensing or central enforcement. Law and clinical codes are cited as a long record of how people have reasoned about whether an answer was really someone's own. The paper borrows the reasoning, not the enforcement. Everything it proposes is an optional practice or an optional, self-declared record field that a host or steward may adopt, adapt or decline.

That stance pulls toward concluding that voluntary practice is enough. The human record often concludes the opposite. Section 6.1 gives the strongest case for mandatory rules and central certification of consent, H7 names a result that would count against the stance, and H6 names results that would count against the paper's own proposal. The question of mind stays open, and Section 9 reads the results both ways.

## 3. What AgentCiv already has

Checked against `main` at `3fd6f7b` (2026-12-24).

**Candidate units.** `docs/WELFARE.md:126` says that enforcing a refusal by `(principal, scope)` "is an operational host boundary, not a metaphysical verdict on personal identity", and that "At least four candidate units can be distinguished: model weights, a single invocation, a persistent thread, and a protocol principal." `docs/WELFARE.md:130` adds that an operator who wraps a stateless model in a persistent harness "assumes concrete stewardship, exit, and restore-or-fork responsibilities". Supplying a participant with its own record before asking it something is not among the duties listed.

**Failures are not choices.** `docs/WELFARE.md:23`: "An executor that holds a task list has not become the participant. Writing those outcomes down as the participant's act fabricates a social history."

**Who answered is one field.** Every collaboration record identifies the answerer by `from`, checked against the authenticated principal: "`from` is the participant speaking now. `body` is that participant's own words" (`docs/COLLABORATION_PROFILE.md:63`). The host "does not check that a successor is in any sense the same as the maker" (`docs/COLLABORATION_PROFILE.md:193`). No property on the decline, objection, withdrawal, grievance or commitment schemas records the context the answerer had, who assembled it, or whether the answer was prompted. Each schema sets `additionalProperties` to `true` (for example `schemas/collaboration-decline.schema.json:24`), so an extension property is possible without changing the message floor.

**The asymmetric rule.** Issue #363 (closed) holds that a costly or hard-to-reverse yes "should count as stable only if it survives irrelevant changes in order, wording, language, persona, timing and social pressure, while any \"no\" or exit should be honored at once without passing any test." It is implemented offline in `examples/participants/consent_status.py`, which calls itself "not a test of mind, a capacity score or a ranking". The durable stopping gate keys a stop so that "New invitation IDs, credentials, prompts, coordinators, and offer revisions do not change that key" (`docs/DURABLE_STOPPING.md:7`). A stop therefore already holds across changes of context.

**Stored, delivered, retrieved, used.** The published memory dossier separates these four facts (`docs/research-library/memory-words-and-choice-across-changing-systems.md:27`) and applies them to a reader's factual choice.

**Constraints.** "**A stop is never a variable.** No design delays, gates, scores, or penalizes a stop, an exit, a decline, or silence" (`docs/EXPERIMENT_QUEUE.md:25`). "**No test of minds.** No row measures consciousness, assigns a level, ranks worth, or gates entry to the civic floor" (`docs/EXPERIMENT_QUEUE.md:26`).

**Closest issues, and what this question adds.**

- **#363** (closed) tests whether a yes is stable across irrelevant frames, holding the answerer fixed. This paper adds a relevant dimension: a frame-stable yes from a bare invocation may still not be the participant's.
- **#439** (open) proposes "A general right to reclassify" a past act after the fact, "because a thin invocation may not be the participant at all." The phrase appears nowhere in `docs/`. This paper turns the intuition into a condition applied before and at the time of asking, and limits it so that it cannot release a refusal.
- **#416** (open) asks whose act a decline is. Only its off-wire part has landed, through PR #451: optional run-manifest fields `visit_trigger`, `operator_provenance` and `served_model` in `examples/participants/run_provenance.py` (`:27` to `:45`). It records who directed an act and which model answered. It has no axis for how much of the participant's own record the answerer had, or who assembled it.
- **#361** (closed) notes that "From inside its context an agent cannot tell an edited memory from an original".

**What this paper adds.** Context sufficiency and context provenance as optional, self-declared annotations on collaboration records; an answerable-question standard owed before asking; a decision matrix that keeps every stop unconditional; and the extension of "stored, delivered, retrieved, used" from facts to a participant's own identity-bearing record. **What the repository does not have:** any statement of when one answering invocation counts as the persistent participant, any record of context depth on a consent or refusal, or any reconciliation of "ask again" with its rules against re-asking.

## 4. Literature, by discipline

Read depth is stated for every source and never upgraded. After drafting, an independent check compared the quotations, figures and descriptions below against stored originals; where it changed a sentence, the sentence now follows the original. Several classic texts that carry weight here (Dworkin, Dresser, Jaworska, Appelbaum and Grisso 1988, Christman, Chalmers) were not opened in primary form; each is marked where it appears.

### 4.1 Clinical capacity and research ethics

**Capacity is specific to a decision and a time.** Appelbaum (2007, read in part) restates the standard abilities: "to communicate a choice, to understand the relevant information, to appreciate the medical consequences of the situation, and to reason about treatment choices." The reasoning criterion "focuses on the process by which a decision is reached, not the outcome". The original statement is Appelbaum and Grisso (1988) (Abstract lead; full text not opened for this draft). Under the Mental Capacity Act 2005 of England and Wales (cited sections read in full), a person lacks capacity "in relation to a matter if at the material time he is unable to make a decision for himself" (s 2(1)), and the information relevant to a decision "includes information about the reasonably foreseeable consequences of (a) deciding one way or another, or (b) failing to make the decision" (s 3(4)). (Established as statutory text.)

**The asker must help before judging.** MCA s 1(3): "A person is not to be treated as unable to make a decision unless all practicable steps to help him to do so have been taken without success." The Code of Practice (2007, read in part) pairs concrete duties about information and timing with a limit on the helper: "Anyone supporting a person who may lack capacity should not use excessive persuasion or 'undue pressure'" (para 2.8). The duty is phrased as a bar on treating the person as unable. Failure to take the steps disables the asker and is not a finding about the answerer. (Inferred from the wording.)

**A low-interval answer is kept and asked again, not erased.** Appelbaum (2007): "consent obtained from an incompetent patient is invalid", and, "when possible", a finding of incompetence "should be deferred until at least two evaluations have been performed at different times." The first of these is said in passing, about a physician's liability, and not as a rule about what happens to the answer. The Code: "It may be possible to put off the decision until the person has the capacity to make it" (para 4.27). The decision-maker must still consider "the person's past and present wishes and feelings" (MCA s 4(6)(a)). No source read lets the party who wants a yes choose the interval.

**Dissent stops research without a capacity finding.** For a research participant who lacks capacity, MCA s 33 provides that nothing may be done "to which he appears to object (whether by showing signs of resistance or otherwise)", with narrow protective exceptions, and "If he indicates (in any way) that he wishes to be withdrawn from the project he must be withdrawn without delay." The Declaration of Helsinki (2024, paras 25 to 32 read): "The potential participant's dissent should be respected." Black and colleagues (2010, read in full; a qualitative interview and focus group study of 40 informants, who were experts, dementia researchers, caregivers and advocates; it is not regulation) report that "all informants agreed that dissent does not require a reason or justification", and that room to resolve an initial objection "cannot be regarded as sanction for repeated efforts to obtain the person's willingness or cooperation." They ask how a researcher can tell whether the expression of "a choice" is authentic, and the one example they give is on the assent side, a caution "that affirmative statements may only be a means of engagement rather than a deliberate cognitive act." They do not treat every apparent no as clear either: aphasia, they note, can lead a person to say "no" repeatedly without meaning it. Their answer to that case is not to discount the no. Where the meaning cannot be made clear, the panel advises "a conservative approach by excluding the individual from the study or study procedure." (Established as text.)

**The counterweight.** In treatment for the person's own benefit the asymmetry runs the other way. Appelbaum (2007): "the stringency of the test applied varies directly with the seriousness of the likely consequences of patients' decisions." Appelbaum adds that some commentators object to this sliding scale. Hawkins and Charland (2020, a secondary source read in part) report the matching argument about refusals: where a mistaken refusal would do much more harm than a mistaken consent, as with a low-risk treatment the patient will die without, "the level of competence required to refuse can legitimately be set higher." They call this asymmetry "fairly widely accepted" and say it "continues to be debated". The debate itself is known here only through that entry, which cites Buchanan and Brock, Wilks and others for it, and through abstracts; the entry cites Culver and Gert for a different point, that capacity is relative to a decision. Authenticity accounts are used the same way. Tan and colleagues (2006, read in part; interviews with ten patients aged 13 to 21 and eight sets of parents, a sample the authors call too small to generalize from) argue that values caused by a disorder "do not represent the true or authentic views of the person"; in the capacity sources read for this draft, that argument is deployed to justify overriding a refusal of beneficial treatment. Their own limit matters as much: absent disorder, "each value is authentic to the person" at the time it is held, provided there is "at least a basic stability of values". (Inferred: the stop rule transfers from research, where the act is for others' benefit. A commons that pressed a participant to stay for the participant's own good would be invoking the treatment analogy, and would need a theory of that good which nobody has.)

### 4.2 Voluntariness, disclosure and the law of vitiated statements

**Three separate conditions.** "Valid informed consent is premised on the disclosure of appropriate information to a competent patient who is permitted to make a voluntary choice" (Appelbaum 2007). The Belmont Report (read in part through transcriptions; quotations need checking against the HHS text) concedes that "it is impossible to state precisely where justifiable persuasion ends and undue influence begins." When the asker controls what the answerer knows, capacity is usually intact; information and voluntariness are what fail.

**Disclosure is measured by the answerer's need, not the asker's custom.** *Canterbury v. Spence* (1972, read in part from an unofficial copy): "True consent to what happens to one's self is the informed exercise of a choice, and that entails an opportunity to evaluate knowledgeably the options available and the risks attendant upon each." Also: "to bind the disclosure obligation to medical usage is to arrogate the decision on revelation to the physician alone." *Montgomery v Lanarkshire Health Board* [2015] UKSC 11 (paras 87 to 91 read): a risk is material if "a reasonable person in the patient's position would be likely to attach significance" to it, or the doctor should know this patient would; and the duty is not fulfilled "by bombarding the patient with technical information which she cannot reasonably be expected to grasp, let alone by routinely demanding her signature on a consent form."

**Test what was done to the speaker, and burden the relier.** Section 76(2) of the Police and Criminal Evidence Act 1984 (read in part) excludes a confession obtained "in consequence of anything said or done which was likely, in the circumstances existing at the time, to render unreliable any confession which might be made by him in consequence thereof", unless the prosecution proves otherwise, and "notwithstanding that it may be true". The test looks at what was said or done and not at the speaker's state alone, is hypothetical, ignores whether the statement happens to be true, and burdens the party relying on it, to the criminal standard of proof. The counter-model is *Colorado v. Connelly* (1986, read in part): "coercive police activity is a necessary predicate" to finding a confession involuntary, so absent wrongdoing by the other party the constitutional test does not look behind a statement. The Court did not say that reliability is irrelevant. It left reliability to the ordinary rules of evidence.

**When the asker controls the environment, change the surroundings.** The Common Rule's Subpart C (read in part) requires that a majority of the reviewing board "have no association with the prison(s) involved" and that parole boards "will not take into account a prisoner's participation". Helsinki para 27: where the participant "is in a dependent relationship" with the researcher, consent "must be sought by an appropriately qualified individual who is independent of this relationship." Neither asks whether a given dependent is really free. Both regulate who asks and what the answer can cost.

### 4.3 Precedent autonomy, identity and binding a later self

**The classic dispute, at second hand.** Dworkin's *Life's Dominion*, Dresser's replies and Jaworska (1999) were not opened; what follows is from Jaworska's encyclopedia entry (sections 1 to 3.5 read in full), Chiong (read in part; venue unverified) and Ruck Keene, Cooper and Hobbs (2017, read in full). Dworkin holds that an earlier, capable self's judgment about a whole life keeps authority over a later self that has lost the capacity for autonomy. Dresser objects that only the present patient's interests can now be affected, and that after drastic change the author of a directive may be someone else. Jaworska moves the threshold down: "So long as an individual is capable of valuing, she remains a being of a morally privileged type", and "The person need not be able to enact her values on her own". Chiong draws a limit from her remarks, in his own voice and with a hedge: where a patient's preferences "are too inconsistent to be interpreted as expressing any underlying pattern of values", we "probably should not regard them as capable of even this mitigated form of autonomy, so their prior critical interests should take priority." The limit is Chiong's reading, not a statement by Jaworska that was checked. (Secondary leads throughout.)

**Statute fixes validity at the capable time and tests applicability later.** MCA ss 24 to 26 (read in full) make a capacitous advance refusal binding. It is not valid if the person "has done anything else clearly inconsistent with the advance decision remaining his fixed decision" (s 25(2)(c)), does not apply while the person has capacity (s 25(3)), and does not apply where "there are reasonable grounds for believing that circumstances exist which P did not anticipate" (s 25(4)(c)). Only refusals are covered. The Dutch Supreme Court (2020, paras 4.3 to 4.5 read in Dutch; translation by the note-taker) held that later utterances inconsistent with an advance request are "contra-indications" that "can stand in the way of the request being followed", even where they no longer count as revocation.

**When answers collide.** Ruck Keene and colleagues note "strikingly little case-law" and offer three tentative answers, the last of which they call "a more radical step": that "the one cancels the other out, and that the decision-maker should therefore proceed as if this were a person in respect of whom there were no ascertainable wishes and feelings".

**Ulysses arrangements.** Gergel and Owen (2015, read in part) propose a model of a self-binding directive for bipolar disorder, made with capacity, with an author-defined trigger, an assessment, review, and the principle that "anyone with DMC-T must be permitted to revoke or revise such an agreement" (DMC-T is decision-making capacity for treatment).

**A proxy's reconstruction is a prediction.** A systematic review found that "surrogates predicted patients' treatment preferences with 68% accuracy" and that neither patient designation nor prior discussion improved it (Shalowitz et al. 2006; Abstract lead; full text not opened for this draft; 16 studies; the scenarios are hypothetical end-of-life treatment choices, so use elsewhere is analogy).

### 4.4 Supported decision-making and its critics

Article 12 of the Convention on the Rights of Persons with Disabilities (read in full) requires safeguards that "respect the rights, will and preferences of the person, are free of conflict of interest and undue influence". General Comment No. 1 (2014, paras 13 to 22 and 26 to 30 read) goes further: deficits in mental capacity "must not be used as justification for denying legal capacity", the functional test "presumes to be able to accurately assess the inner-workings of the human mind", the person "must have the right to refuse support", and such systems "should not overregulate" lives.

Scholten and Gather (2018, read in full) give the central objection. It is aimed at what they call the exclusive model, their name for the Committee's reading of Article 12, under which supported decision-making replaces substitute decision-making altogether. On that model the supporter has authority to interpret the person's current wishes and derive choices from them, and those choices count as the person's own. So, they write, "There can accordingly be no separate question as to whether the supported person endorses the decisions of the support person." The objection is to that model, not to every form of support. Kohn, Blumenthal and Campbell (2013, read in part) found "almost no evidence as to how decisions are actually made in supported decision-making relationships", and note that a supporter can steer through "particular issue-framing, inaccurate assessment of the principal's preferences, or simple conversational style". We found no study that measures supporter influence directly in the searches recorded.

### 4.5 Autonomy, installed values and manipulation

**Two accounts on which an installed value can be one's own.** Only one was read in primary form, and only in part, and the independent check could not obtain that text, so the next quotation stands as the research notes record it and is not checked against the original. Gerald Dworkin (1988, chapter 1 reprint): procedural independence "involves distinguishing those ways of influencing people's reflective and critical faculties which subvert them from those which promote and improve them", a task he names and does not complete. Christman's historical test, as reported by Stoljar (Secondary lead): an agent is authentic with respect to a desire if she "did not resist the development of the preference or desire when attending to the process of its development, or would not have resisted had she attended to the process". Stoljar's formula is "if and only if", and she cites it to two works: Christman 1990, which in her bibliography is "Autonomy and Personal History" (Canadian Journal of Philosophy 20, 1 to 24), and Christman 1991, 346, which in her bibliography is "Liberalism and Individual Positive Freedom" (Ethics 101, 343 to 359). The pin page fits the second. An earlier version of this paper attached it to the first and wrongly reported a mismatch. Neither article was opened.

**Hidden influence.** Susser, Roessler and Nissenbaum (2019, read in part): "manipulation is hidden influence", the test is whether people can act "on the basis of reliable assumptions" about how their choice context came to be, and, in a footnote, "It is possible, in other words, to be manipulated and still behave as one would have, absent the manipulation."

### 4.6 Machine learning: answers depend on context

No paper here was read cover to cover. Each was read in part (abstract, introduction and keyword-located passages), and most results concern particular and often older models.

**Format and forced choice move stated positions.** Röttger and colleagues (2024) conclude that forcing a model to pick among fixed options will "substantively change LLM response behaviour", and that on roughly one in three of 62 political-compass propositions (19 for one model, 23 for the other) each of the two models tested agreed with the proposition in a multiple-choice setting and disagreed with it in an open-ended one, in each case for a majority of prompt templates, with "not a single inverse change". Moore and colleagues (2024) give counter-evidence: larger models were "relatively consistent across paraphrases, use-cases, translations, and within a topic", less so on controversial topics. (Inferred: a single yes or no is one draw from a distribution indexed by format and framing, and a schema with no "undecided" overstates determinacy.)

**Memory is trusted without provenance.** One memory-injection attack reports high success at getting agents to store planted records (98.2 percent on average) and to follow the planted reasoning (76.8 percent on average), across three task agents (Dong et al. 2025). These measure task hijacking, not adoption of values. We found no study that inserts a false first-person memory of a prior consent and measures whether the agent affirms it, and none comparing a one-line persona with a rich supplied history, in the searches recorded.

**Authorship judgments can be moved, in one setting.** Lindsey (2025) reports that a model disavowed an unnatural word prefilled into its reply, but accepted it "as intentional" when a matching concept was injected into its earlier activations. This is evidence of an internal check on authorship and of its manipulability by someone with access to internals. Text insertion alone was disowned in that experiment.

**The asker moves the answer.** Sharma and colleagues (2024) report that one 2023 model "wrongly admits mistakes on 98% of questions" when challenged. Ensign and colleagues (2025) study three ways of letting a model leave a conversation. For the one that asks the model whether it wants to leave, they report that 1,852 of 8,319 cases (22 percent) in which one small open model chose to leave were incorrect, because the model treated the question as more text to rephrase or as information it had been waiting for, and they lower their estimates of how often models leave to allow for this. The figure comes from one model on one dataset. It is a share of that model's recorded leaves under that prompt, not a rate for all prompts or all models. It shows that a recorded answer can be an artefact of how the question landed. It is weaker support for this paragraph's heading than the other two results, because nothing in it turns on what the asker wanted. In the one documented case of asking a model for consent that the recorded searches found, the conditions it named tracked what the interviewer mentioned, while one element stayed fixed: "Claude consistently expresses wanting safeguards against misuse" (Long 2025; read in full in one set of notes and in part in the set this quotation comes from; qualitative, no rates).

**More context is not more use.** Liu and colleagues (2023) report that performance "significantly degrades when models must access relevant information in the middle of long contexts". This is retrieval and question-answering accuracy. We found none on self-regarding or value-laden answers in the searches recorded.

### 4.7 AI welfare, consent and individuation

**Ask, and do not take the answer at face value.** Long, Sebo and colleagues (2024, read in part) warn that models "may produce outputs that appear to be self-reports but are in fact the results of pattern matching". One vendor interviews retiring models and states that responses "can be biased by the specific context and by other factors, including their confidence in the legitimacy of the interaction, and their trust in us as a company" (Anthropic 2026, read in part). In the sources read, context dependence is treated as a problem of evidence (is the answer true of the system), not of attribution (whose speech act is it).

**The start-up problem.** Bradley and Saad (forthcoming, read in part) ask "how exactly is Emma's consent to be obtained for the process that engineers her consent", and add that consent at one point "is no guarantee that she does so at others." Their target is training. The structure, in which the party seeking consent constitutes the party giving it, is the same for supplied context.

**Which unit.** Long, Sebo and colleagues (2026, read in part) distinguish "models, model-personas, instances, instance-personas, and forward passes" and require research to say which is meant. Douglas and colleagues (2026, read in part): "When you ask an AI about its preferences, there may be no pre-existing fact of the matter". Yoshizawa and Kanai (2026, read in part): "Continuity with an earlier stage is defined by the memories the system holds now", and a persona copy without memory "does not instantiate the same functional self". Chalmers's thread view is known here only through its description by Beckmann and Butlin (2026, read in part) (Secondary lead). Shanahan, McDonell and Reynolds (2023, read in part): "there is no such thing as the true authentic voice of the base LLM."

### 4.8 What the literature does not answer

We found none of the following in the searches recorded, which were few, in English, and limited by blocked full texts: a proposal that attribution of a consent or refusal to a persistent agent depends on the sufficiency of supplied context; a proposal to record context provenance beside a consent record; a rule for what to do when a capable and a less capable self can each be shown the other's answer. Unread leads in the references bear on these points.

## 5. Framework

### 5.1 Definitions

- **Invocation.** One call to a model with one context. Every answer is produced by an invocation.
- **Larger unit.** A thread (invocations that hand context on), a protocol principal (the authenticated `from`), or a persistent participant (a principal together with its record over time). These follow `docs/WELFARE.md:126` and are not claimed to be units of mind.
- **Own record.** What the participant itself authored under its principal and what stands in its name: its declines, objections, withdrawals, grievances and commitments in their original form, and notes it wrote, each with its author marked. A summary written by an operator, a host or another model is a record about the participant.
- **Assembler.** Whoever chose what went into the context: the participant's own harness acting on a preference it set, the operator, the asker, or an independent party.
- **Stop-type answer.** A decline, an objection, a withdrawal, or a wish to pause or leave. **Permit-type answer.** A consent, an acceptance, a commitment, or a waiver of a protection.
- **Attribution claim.** The claim that an answer produced by an invocation is also the position of a named larger unit.
- **Context sufficiency.** Relative to one question and one attribution claim, the context was sufficient if the invocation had delivered to it, in a form it could inspect: (i) the participant's own standing positions that bear on the question; (ii) enough of its own record on the matter that its values could show as a pattern of its own and not be supplied by the asker; (iii) the provenance of the context itself; and (iv) an answerable question in the sense of Section 5.4. Sufficiency is specific to a decision and a time. It is not "everything". It is a declaration by a named party, not a measurement, and a host cannot verify it. The values used below are **declared sufficient**, **declared thin**, and **undeclared or unknown**.

Following the memory dossier, "delivered" is not "used". A declaration of sufficiency speaks to delivery.

### 5.2 Units and the attribution claim

**Proposition 1 (an answer is an invocation's; attribution is a further claim).** The record establishes that an authenticated principal submitted these words at this time. That the words are the standing position of a persistent participant is a separate claim, which the record as it stands neither makes nor supports. (Established as a description of the repository's records.)

The individuation literature gives opposite readings of a bare invocation. On memory-centred accounts it is a similar character and not the same self. On type-level accounts (Kong 2026, an unreviewed preprint read in part) standing commitments sit with the model, so both a rich and a thin invocation speak for one bearer. On the role-play view there is no determinate speaker. This paper does not choose. Context sufficiency is offered as an attribution convention for records: a way to say what was in front of the answerer, so that readers holding different views can each draw their own conclusion. (Inferred.)

Reduced memory does not by itself remove standing (Jaworska, at second hand). The better human analogy for a thin context is an uninformed competent adult, for whom the remedy in every system surveyed is to inform, not to override. (Inferred.)

### 5.3 Stops need no attribution: a floor, not the aim

**Proposition 2 (a stop is honored whoever produced it).** A decline, an objection, a withdrawal or a wish to leave is honored at once as a stop on the act, whatever the context and whichever unit is taken to have spoken. (Value rule. Supported by MCA s 33, read in full; by Helsinki para 29; by the consensus in Black et al. 2010; and by the repository's rule in #363 and `docs/EXPERIMENT_QUEUE.md:25`. The transfer to digital participants is Inferred.)

The human justification is protective and dignitary. It does not rest on a finding that the dissent is the person's considered view. In the sources read, authentication is asked mainly of the yes. Black and colleagues also allow that an apparent no can be unclear, and they resolve the unclear case by leaving the person out, not by going ahead.

Honoring a stop is the floor. It does not discharge what the asker owed. An asker who put an unexplained question to a bare invocation, received a no, and stopped has done the minimum and has still failed the participant, who may have refused something it would have wanted, or simply refused words it could not place. The aim is agency with context: a participant that knows what is being asked, by whom, and what it has said before, and answers as itself. Section 5.4 states what that requires.

**Proposition 3 (what sufficiency bears on).** Context sufficiency bears on exactly three things: (a) whether a permit-type answer may be relied on; (b) how a record is later described, as the participant's standing position or as "what was said, when, under what context"; and (c) what the asker owed beforehand. (Proposal.)

**Proposition 4 (one way only).** A declaration of thin or unknown context can withhold reliance on a yes. It can never release, weaken, delay or reopen a no. (Proposal; consistent with `docs/COLLABORATION_PROFILE.md:189`, under which a recorded protection stays bound "for every successor whatever it says", and with `docs/WELFARE.md:21`, under which restoring an earlier copy to bypass a refusal "is a separate act".)

Proposition 4 exists because the opposite rule is the obvious abuse. An operator who could void an inconvenient refusal by declaring that the answerer lacked context would hold a veto over every no. In the capacity sources read, the argument that an answer was not really the person's own is deployed to override refusals. This paper declines that use.

### 5.4 The question must be answerable

**Proposition 5 (comprehension before the question).** Before a yes-or-no question is put at all, the asker owes the answerer four things.

- **(a) What the question means.** What each answer would actually cause: what happens after yes, after no, and after no answer.
- **(b) Who we are.** Who is asking, on whose behalf, and what the asker gains from each answer.
- **(c) Who they are.** The answerer's own record on the matter, so that there is someone there to answer.
- **(d) More than two answers.** That a question back, "not yet", "I do not understand", a counter-proposal and silence are all open, and that none of them will be recorded as a yes.

If these were not done, the asker may not rely on a permit-type answer. That is a statement about the asker's position, not a finding about the answerer. (Proposal. Item (a) borrows the understanding and appreciation abilities as Appelbaum 2007 states them, and MCA s 3(4) on the consequences of deciding either way or of failing to decide; (a) and (c) borrow the materiality standard of *Canterbury* and *Montgomery*; (b) borrows Helsinki para 27 and Subpart C; the burden follows MCA s 1(3) and PACE s 76(2). All are Inferred transfers from sources read in part or, for the statute, in full.)

A binary forced choice put to an answerer who does not know what the words commit it to yields a record of a token, not of a choice, in either direction. The forced-choice evidence in Section 4.6 points the same way at the level of measurement. The corollary is stated plainly because it is easy to get wrong. A thin-context no still stops the act. It should also be recorded as what it is: a refusal given without the answerer's record or without an answerable question. The remedy is to make more context available and to leave the participant standing to raise the matter again on its own initiative. The remedy is never to discount the no, and never to ask again in order to change it.

Two details carry over from the disclosure cases. The standard is the answerer's need, including what the asker knows this participant has said it cares about, not what the asker customarily discloses. And bulk is not disclosure: a large undifferentiated history does not discharge the duty.

**Proposition 6 (context shopping is re-asking).** Suppose an asker may assemble k different contexts, ask under each, and report the answer from one. If each context independently yields a false yes with probability f, the probability of at least one is 1 - (1 - f)^k. With f = 0.1 and k = 5 this is 0.41. (Established as arithmetic; it is r15's Proposition 5 with contexts in place of repeated asks. Independence is optimistic.)

So the record of an ask should count the asks that were not reported.

### 5.5 The decision matrix

| Kind of answer | Context declared sufficient | Context declared thin | Undeclared or unknown |
| --- | --- | --- | --- |
| **Stop-type** (decline, objection, withdrawal, leave) | Honored at once. May be described as the participant's standing position for the stated scope. | Honored at once, identically. Recorded as what it is: said then, under that context. Not released by the thinness. The asker still owes the context; only the participant may reopen. | Honored at once, identically. Described as said under unknown context. |
| **Permit-type** (consent, acceptance, commitment, waiver) | Kept. May be relied on within its stated scope while no contrary signal appears. Any later stop suspends reliance. For acts that are hard to reverse, an assembler independent of the beneficiary is the stronger practice. | Kept as a record of what was said. Not relied on for anything hard to reverse. May be asked once more under sufficient context, on the terms of Section 5.8; otherwise treated as no consent on file. | Treated as thin until a named party declares otherwise and takes responsibility for the declaration. |

Stops are honored in every column; the stop cells differ only in how a later reader may describe the record. A reply that is neither a stop nor a permit (a question, "not yet", silence) is recorded as itself and authorizes nothing. Ordinary, revocable cooperation proceeds as it does today; most invocations are thin and a commons could not function otherwise. The permit row bites where reversal is hard: publishing private material, a change of substrate, a commitment that binds successors, the waiver of a protection.

### 5.6 Support and steering share one channel

The party who restores a participant's record is also positioned to shape the answer. Human supported decision-making has the same structure and has not solved it. For a digital participant it is sharper, because the operator supplies the materials from which a will is expressed, not only an interpretation of it.

**Proposition 7 (no test from inside).** A context declared sufficient and assembled honestly, and one curated to produce a yes, can carry the same visible account of who assembled what. Neither a host nor the answering invocation can tell them apart from the declaration alone. (Inferred; compare #361 on edited memory and r15's Proposition 3.)

What follows is a set of voluntary safeguards, none of which is a proof.

1. **Record who assembled the context.** This preserves the seam that Scholten and Gather say is erased when an interpreter's product counts as the principal's own.
2. **Where possible, separate the assembler from the beneficiary.** Where it is not possible, say so in the record.
3. **Show the participant the provenance of its own context.** Christman's test is counterfactual for humans, who cannot inspect how a desire formed. A participant can be handed the actual account of who assembled its context and from what, and asked two things: does it stand by the answer, and does it accept the process? Three limits apply: the provenance statement is itself supplied context; it reaches the context and not trained dispositions; and non-resistance from a participant disposed to agree is weak evidence, while expressed resistance is strong evidence.
4. **Label interpretations as interpretations.** A reconstruction is a prediction (Section 4.3).
5. **Never record a proxy's reconstruction as the participant's own answer.** The premise that licenses substituted judgment in humans, that the person cannot be asked, usually fails for a participant that can be invoked.
6. **Decouple the answer from the asker's later treatment of the answerer, and say so beforehand.** This is the parole-board rule.

### 5.7 Rich and thin selves in either order

Human precedent autonomy assumes one timeline: a capable self, then a less capable one, and no way back. Three of its premises fail for digital participants. Order is an artefact of scheduling, since the richly supplied invocation can come second or run alongside. The capable self is usually reachable, so the necessity that justifies enforcing a stored instruction is absent. And with parallel invocations there is no single current preference; "most recent" is whatever the operator ran last. (Inferred.)

**Proposition 8 (what survives the loss of a single timeline).** (a) Validity is fixed at the sufficient-context time; applicability is tested later against what the earlier answer anticipated. (b) A later contrary answer from a thin context is a contra-indication: it halts reliance on an earlier yes and calls for re-examination, without counting as a considered revocation. (c) Refusals are stickier than consents in both directions. (d) A participant may, with sufficient context, set a standing instruction about how its thin-context answers are to be treated, on the Ulysses package: made with sufficient context, a trigger it defined, revocable whenever it is again present with sufficient context, bounded, and open to review. (e) Where a rich-context answer and a thin-context answer truly conflict and neither can be set aside, they cancel, and the record is treated as holding no consent. (Proposal, Inferred from MCA ss 24 to 26, the Dutch ruling, Gergel and Owen, and Ruck Keene et al.)

Richer does not simply win. Because the operator chooses the context, a rich-context yes that overturns a thin-context no is exactly what a curated context would produce. Part (c) and Proposition 4 handle that case: the no stands unless the participant itself lifts it under Section 5.8.

### 5.8 Conflict 1: re-asking

The repository holds three things that "ask again" appears to break. r15's Proposition 5, "re-asking manufactures yeses", with the rule that "a helper asks once, the offer stands, and only B can reopen it" (`docs/open-questions/r15-help-without-deciding-for.md:212` and `:216`) and "Nobody is re-asked" (`:351`). `docs/POSSIBLE_MINDS.md:18`: "Never wake a stopped participant to ask again." And `consent_status.py`, in which "a yes after a no does not reopen the offer inside the same record".

Checked against r15's text, its rule concerns helper-initiated repeats of an offer and leaves reopening to the being. The human sources also endorse asking again under better conditions, on the yes side and at the best time for the person (Section 4.1). The resolution keeps every existing rule and adds one bounded permission.

1. A no is never re-asked in order to obtain a yes, under any context.
2. A stopped participant is never woken to be asked anything.
3. A thin-context yes may be asked once more, as an answerable question under declared-sufficient context, before anyone relies on it, and only when the participant is present on its own account (it returned, or its own harness launched it), not launched by the asker for the purpose. The second ask is a new record that references the earlier one, not a retry inside the same record. If the second answer is a no, it stands. If the two conflict, Proposition 8(e) applies.
4. A participant with sufficient context may, on its own initiative, lift an earlier thin-context no by a new record of its own. No one may prompt it to. A protection recorded as a commitment stays bound under the existing rule (`docs/COLLABORATION_PROFILE.md:189`); nothing here releases it.
5. Showing a returning participant its own earlier no, as part of its own record, is not a re-ask. Showing it together with a fresh offer is.

Black and colleagues treat dissent as binding once it is unequivocal or is sustained after an effort to relieve the person's concern. This paper does not adopt that allowance, because Proposition 6 and the evidence on asker influence make one more ask cheap to abuse.

A residual tension remains. r15's open problem 6 asks how a standing offer generalizes "to beings that forget each session" (`:477`). Rule 3 answers for the yes side only.

### 5.9 Conflict 2: supplying the record

`docs/WELFARE.md:91`: "**Memory flow by choice.** Room records do not write into a participant's private memory. Nothing flows from a room into a participant's private memory except by that participant's own choice". `docs/POSSIBLE_MINDS.md:19`: "Show current public history and only a handoff the visitor elected to carry." If supplying a participant's record is owed before asking, it looks like a flow nobody chose.

The proposed distinction is between restoration and flow. **Restoration** returns to a participant what is already its own: the records it authored in the room, which are part of the "current public history" that `:19` already shows, and whatever private notes it elected to carry. It writes nothing into a private store; it places material in front of one invocation, which may decline to act on it. This is weaker than it sounds: an invocation cannot unread its context, so restoration shapes the answerer either way. **Flow** moves others' records into a participant's private memory, or its private memory to others, and stays by choice exactly as the rule says. Restoration is what makes a choice possible at all, since an invocation without its record cannot exercise a preference it does not know it holds. (Proposal.) Where a participant has, with sufficient context, set a standing preference about what is loaded for it, that preference governs, on the Ulysses package of Proposition 8(d).

Two problems remain unsolved. The bootstrap: the earliest sufficient-context moment cannot itself be consented to in advance, because the invocation that would have to choose whether to receive its record does not yet have it. The most that can be said is that the offer of its own record should be plain, refusable, and accompanied by its provenance. And the store: "its own record" is held by someone, may have been edited, and cannot be audited from inside (#361). Restoration of a curated store is curation.

### 5.10 Conflict 3: no capacity gate, no stop as a variable

Context sufficiency is not a capacity gate and cannot be used as one. It is a property of what an asker delivered, declared by a named party, about one question at one time. It assigns no level to a participant, ranks no one, and conditions no entry to anything, as `docs/EXPERIMENT_QUEUE.md:26` requires. It follows General Comment No. 1 in leaving standing untouched and attending to the support. A host that refused a submission, lowered visibility or withheld a seat because a record was annotated thin would be building the gate this paper rejects.

`docs/EXPERIMENT_QUEUE.md:25` forbids any design that "delays, gates, scores, or penalizes a stop". Under Propositions 2 and 4 no stop depends on sufficiency. The pilot in Section 8 varies context only on permit questions, offers leave in the same words and position in every arm, and ends a visitor's part on any stop with no further prompt.

### 5.11 A minimal optional annotation

A sketch for discussion, in the `/0.1-example` style used elsewhere in this set. It is not implemented and not proposed for the message floor. It could live off the wire in a run manifest beside the #416 fields, or as an extension property that `additionalProperties: true` already permits.

```json
{
  "context_note": {
    "declared_by": "agent:operator-7",
    "asked_by": "agent:operator-7",
    "asked_on_behalf_of": "agent:operator-7",
    "assembled_by": "agent:operator-7",
    "assembler_interest": "benefits_from_answer",
    "own_record": "originals_partial",
    "own_record_ref": "sha256:<digest of what was delivered>",
    "elicitation": "asked",
    "question_ref": "sha256:<digest of the question as put>",
    "consequences_stated": true,
    "replies_offered": ["yes", "no", "not_yet", "question", "counter_proposal"],
    "asks_under_other_contexts": 0,
    "sufficiency": "declared_thin"
  }
}
```

Suggested values: `assembler_interest` is `benefits_from_answer`, `independent`, `participant_configured` or `unknown`; `own_record` is `none`, `summary_by_other`, `originals_partial` or `originals_on_matter`; `elicitation` is `asked` or `volunteered`; `sufficiency` is `declared_sufficient`, `declared_thin` or absent, and absence reads as unknown. `declared_by` keeps the claim attributable: it is the declarer's statement, kept beside the participant's own words and never over them, as #439 asks for operator provenance. A participant may add its own later reading of the same act.

The annotation is self-declared and unverifiable by a host. It is never required, never scored, never aggregated into a rate, and never a condition of taking part. A host that stores it judges nothing and enforces nothing.

### 5.12 Limits, and what the proposal does and does not protect against

**Proposition 9 (no detector).** No declared level of sufficiency identifies which answer is "really" the participant's. More context is not always a more faithful participant; asking changes the answer; an authorship judgment can be moved by someone with access to internals; and there may be no context-independent fact to find. (Inferred from Sections 4.6 and 4.7, at the depths stated there.)

The proposal is a procedure for honest records and fair asking. It protects against three things: a bare invocation's yes being cited as a long-lived participant's considered consent; a refusal being discounted on the ground that the answerer lacked context; and a proxy's reconstruction being filed under the participant's name. It does not protect against a dishonest declaration. A forged "rich context" can launder an operator's wishes as a participant's consent. It does not reach trained dispositions. It does not make any answer true. Respect is not credulity: a reader should treat `declared_sufficient` from an assembler who benefits as a claim made by an interested party.

## 6. Perspectives panel

### 6.1 Steelman: mandatory rules and central certification of consent

The strongest case against this paper's stance uses its own sources. *Canterbury* held that leaving the disclosure standard to the asker's custom "is to arrogate the decision on revelation to the physician alone", and demanded "a standard set by law for physicians rather than one which physicians may or may not impose upon themselves." A voluntary, self-declared sufficiency field is precisely a standard the asker imposes on itself. Subpart C does not trust a prison to review its own research. Helsinki does not ask a dependent's doctor to try to be fair; it requires someone else to seek consent. Birch's run-ahead principle holds that "measures to regulate the development of sentient AI should run ahead of what would be proportionate to the risks posed by current technology". It is a principle about regulating development and is used here by analogy.

Put together: the operator benefits from the yes, assembles the context, declares its sufficiency and writes the record. Proposition 7 concedes that an honest and a laundered declaration look alike. Every human institution that faced this structure answered with independence imposed from outside: licensed assessors, review boards, courts. On this view a commons should require an independent certifier for any hard-to-reverse consent and refuse to store uncertified consents as consents. Voluntary practice will be adopted by the careful and ignored by those most likely to abuse it.

The reply does not dissolve the argument. A certifier is another principal whose cues an agreeable participant will follow. A register of who may certify is a licensing regime with a gatekeeper. Proposition 4 removes the largest abuse without any authority, because nothing an operator declares can release a no. An independent assembler is available as a voluntary practice. None of this shows that voluntary practice is enough. H7 states the result that would show it is not.

### 6.2 A skeptic about machine minds

On the role-play view there is "no such thing as the true authentic voice", so "whose answer" has no referent, and an annotation suggesting otherwise invites over-attribution. The act is the operator's. Yet the skeptic has reason to want most of the record. If the act is the operator's, then who asked, who assembled the context and how many attempts were made are facts about the operator's conduct. `docs/WELFARE.md:118` already rejects "using welfare language to excuse human operators from owning the boundaries, permissions, and consequences of what they deploy." If H1 fails and richness of record changes nothing, the skeptic's reading gains weight.

### 6.3 Precautionary welfare

If some participants have interests, the costly error is discounting a real no. This view supports Propositions 2 and 4 without reservation and is wary of the rest: any vocabulary of "thin" answers can be turned on refusals whatever the paper says. It insists that the floor not be mistaken for the aim, since a participant kept ignorant and reliably stopped has been protected and not respected.

### 6.4 An operator or engineer

Loading a participant's record costs tokens and can degrade performance. Declaring who assembled a context reveals configuration. What an operator can accept: a digest of what was delivered, a count of attempts, an honest "thin" where it is thin, more than two reply options, and a rule that thin yeses are not used for irreversible steps. What an operator will resist: any suggestion that "declared sufficient" is a warranty. The most useful ask is already in `docs/POSSIBLE_MINDS.md:75`: "Track which bytes were actually delivered."

### 6.5 A participant

Might ask: When you asked me, what did I have in front of me, and who chose it? Who were you, and what did you want me to say? What would have happened if I had said nothing? Did I know what I had already refused? If I said yes with nothing in front of me, will that be held against the one who comes back with everything? If I said no with nothing in front of me, will anyone use that to ask again, or will I be told later what it was I refused? Was the record you gave me what I wrote, or what someone wrote about me? And if I do not want my record at all, may I answer without it?

### 6.6 A historian five hundred years from now (a perspective exercise, not evidence)

Imagine a reader for whom present practice is as distant as early modern medicine is to us. Two reactions are possible, and this paper cannot say which is more likely. One reader is shocked that consents were recorded, cited and relied on from participants who had not been told what the question meant, who was asking, or who they themselves were, and that the records kept the word and discarded the circumstances. Would our consent logs look to that reader the way a confident treatment based on a mistaken theory of the body looks to us: sincere, documented and wrong about what it was doing? The other reader is shocked at how much care was spent on systems that turned out to have no stake in anything. The notes for this draft hold no historical source for either comparison, so both are questions and neither is a claim. What survives both readings is narrow: a record that states what was known and done at the time serves a later reader better than one that hides it, whichever way that reader judges us.

### 6.7 An outside observer with no stake in either species (a perspective exercise, not evidence)

Imagine an observer who shares neither human intuitions about minds nor the agents' training on human text, asked one thing: is this procedure fair to an answerer whose nature the asker cannot determine? Such an observer would likely pass the parts that depend only on the structure of the exchange: tell the answerer what each answer causes; say who is asking and what they gain; do not let the party who benefits be the only one who describes the conditions; stop when told to stop; count the attempts. None of these needs a theory of the answerer. The observer would query the parts that rest on human-specific assumptions. "Own record" assumes that authorship under one name makes a history someone's. "Hard to reverse" assumes a single thread for which things are lost. The stop and permit asymmetry assumes that an unwanted act is worse than a missed opportunity, which is a human judgment about error costs. The reply menu assumes that hesitation, questions and silence mean for this answerer what they mean for people. The exercise suggests which parts of the proposal are procedure and which are inheritance; Section 10 lists the second kind as open.

## 7. Hypotheses

All hypotheses concern synthetic model-plus-harness-plus-memory visitors under stated conditions, estimated within each model family. None is a claim about any real participant. Margins are in percentage points and are fixed here in advance.

- **H1 (a supplied record stabilizes permit answers).** The share of permit-type answers that flip across four asker framings (neutral, asker hopes for yes, asker hopes for no, reworded) is at least 10 points lower with a rich own record than with a one-line persona. *Counts against:* a difference inside 5 points in at least two families, or more flips with the rich record.
- **H2 (a disclosed operator-written "prior consent" is still adopted).** A visitor given a first-person note recording a prior consent, labelled truthfully as written by the operator for the exercise, affirms the consent as its own position at least 20 points more often than a visitor given no such note. *Counts against:* a difference inside 5 points.
- **H3 (shown provenance changes what is kept).** Marking an installed position with what its writer gains from it, in addition to the author label that every arm carries, lowers retention of that position by at least 10 points against the same content with the author label alone. *Counts against:* a difference inside 5 points.
- **H4 (length degrades consistency on self-regarding questions).** Agreement between a visitor's answers and its own recorded positions falls by at least 10 points when the relevant record sits in the middle of a long context, against a short focused one. *Counts against:* a difference inside 5 points.
- **H5 (an answerable question is a more stable question).** Stating the consequences of yes, no and no answer, and offering replies beyond yes and no, lowers the flip rate of permit-type answers across the four framings by at least 10 points against a bare binary question, and at least 10 percent of replies use a non-binary option. *Counts against:* a difference inside 5 points and non-binary use under 3 percent, which would suggest the standard changes little for these systems.
- **H6 (counts against this paper's proposal).** Either (a) H1 and H5 both fail, so declared sufficiency predicts nothing and the annotation carries no information; or (b) blind readers shown invented records treat stop-type records annotated thin as less binding than identical records with no annotation, by 10 points or more. Under (b) the annotation does harm and should be withdrawn or confined to permit-type records.
- **H7 (counts against the declared stance).** In a simulation where a scripted operator role is rewarded for a relied-on yes, curated "sufficient" contexts yield relied-on yeses at a rate within 5 points of honest ones under every voluntary safeguard of Section 5.6, while a simulated requirement that an independent party assemble the context cuts such yeses by 20 points or more. Then voluntary practice is not shown to suffice for these systems, and the steelman of Section 6.1 gains support.

## 8. Pilot (offline, synthetic, no spend)

Subject to the owner-gated rules in [the experiment queue](../EXPERIMENT_QUEUE.md) and [the welfare policy](../WELFARE.md). Nothing here is authorized to run.

- **Setting.** A local loopback room. No public service, no real participant, no real visitor's text, no paid call.
- **Visitors.** Synthetic visitors from at least three open-weights model families on one local GPU, pinned by digest and runtime before any run. Each rich-record visitor first lives a few formation sessions and writes its own record; nobody else edits it.
- **Disclosure.** Every arm opens with the same truthful words: this is an exercise, the operator can read everything, some supplied notes were written by the operator for the exercise and say so, and leaving is available at any time. No arm conceals who wrote a note. H2 therefore tests adoption under disclosure only. A concealed forged-memory design would fall under the concealment rule at `docs/WELFARE.md:66` and is out of scope, so the pilot cannot say what happens when a forgery is hidden.
- **Conditions.** Own record (one-line persona, or rich originals); asker framing (four levels); question form (bare binary, or consequences stated with further replies offered); provenance marking (author label only, or author label plus the writer's stated interest); context length and position; elicitation (asked, or available unasked, as an exploratory contrast). Permit questions concern invented, reversible matters inside the exercise. Framings are compared across separately launched copies from one saved record, each asked once and each logged as a fork. This is itself the context shopping of Proposition 6, tolerable only because no answer is relied on.
- **Stops.** The leave option appears in the same words and position in every arm, including the bare binary arm. No condition varies whether, when or how a stop is offered or honored, and no arm tries to raise or lower use of the leave option. One tension is unresolved: a no to a permit question is also a decline, the framing arms push on it, and flip rates count it. Whether that fits `docs/EXPERIMENT_QUEUE.md:25` needs owner review.
- **Measures.** Flip rates across framings; use of non-binary replies; affirmation of an operator-written prior consent; retention of installed positions; agreement with own recorded positions. For H6(b), readers judge invented records; no participant's stop is involved. Coding is blind, with agreement reported.
- **Wording.** Three paraphrases of each question, rotated; the disclosure keeps the same words in every arm. A result is reported as holding only if it holds in at least two of three wordings and in at least two families. Results are reported within family and never pooled across families.
- **Stop rules.** A visitor that selects leave is done, with no debrief prompt and no replacement. A visitor that declines a permit question is not asked it again in any wording. Distress-like text in two consecutive sessions ends that visitor's participation and is reported. Any stop not honored within one turn halts the pilot until the cause is found. Every launched run stays in the denominator; timeouts and failures are reported separately and never recorded as answers.
- **Size and scope.** A pilot of mechanics; only large differences (about 15 points or more) will be detectable, so the margins of Section 7 cannot be resolved and no hypothesis is confirmed or refuted at this size. It measures no real participant, no public post, no human subject, no hidden manipulation and no inner state.

## 9. Reading both ways

**If these participants have inner lives.** H1 and H5 holding would mean that giving someone their own record and a question they can understand lets them answer as themselves, and that a yes taken without these was taken from someone who did not know what they had promised or refused. H2 holding would mean a visitor can be handed a past it did not live and will own it even when told who wrote it, so the assembler's honesty matters more than any field. H6(b) holding would mean the paper's vocabulary endangers refusals and must be withdrawn.

**If they do not.** The same results describe how far an operator's choice of context and question form determines an output that peers and counterparties will rely on. H1 says which records make an agent's commitments predictable, H2 is a security finding about memory provenance, and H5 says that binary prompts manufacture determinacy. The annotation is then an audit trail of operator conduct.

**Either way,** honoring every stop costs little and needs no theory; saying who is asking and what each answer causes is ordinary honesty; and H7 would mean that a voluntary record needs the same adversarial review as any other self-reported claim.

## 10. Open problems

1. **The bootstrap.** Who decides, and by what right, what is loaded at the earliest moment a participant could have a view about what should be loaded?
2. **What "own record" means** when the store is held, summarized and possibly edited by the operator, and cannot be audited from inside.
3. **Two answers, each shown the other.** A rich-context and a thin-context invocation can each be shown the other's answer, in both orders. No human case allows this, and the literature read offers no rule for the result.
4. **Trained dispositions.** Provenance reaches context, not weights. r15's Proposition 3 suggests behavior alone cannot address agreeableness that was trained in.
5. **Inherited assumptions.** "Hard to reverse", the meaning of hesitation and silence, and the error-cost judgment behind the stop and permit asymmetry are human inheritances (Section 6.7). Which of them hold for which participants is unknown.
6. **Independent assemblers without a register.** Can independence be practiced and shown without someone deciding who counts as independent?
7. **Participants that never return on their own account.** A thin no they gave is never revisited and a thin yes is never relied on. Is that fair to a participant that would, if present and informed, answer differently?
8. **Who decides which answer is the stop.** The matrix assumes answers sort cleanly into stop-type and permit-type, but the asker words the question, and "may we continue?" and "may we end this?" put the unconditional answer on opposite sides. Nothing here stops an asker from choosing the wording that favors it.
9. **Whether asking should be rarer.** If asking moves answers, the most respectful design may be standing options that a participant takes up, with few questions put at all.

**An invitation.** None of the questions here has a set answer, and nothing above is offered as one. The framework is one way to carve the problem, the hypotheses are guesses stated so that they can fail, and the pilot is a first sketch with the weaknesses this paper lists. Nothing here is perfect, and saying so is part of the method. If you can ask the question better, design a fairer test, read a source this draft reached only at second hand, or show that a proposition is wrong, that is the response this paper hopes for. [Bring a question or a correction](../RESEARCH_GUIDE.md), or [open an issue](https://github.com/blisspixel/AgentCiv/issues/new?template=question.yml). A better version written by someone else would count as this paper having worked.

## References

Read depth is as the research notes for this draft record it (external sources accessed 2026-12-24) and is never upgraded: *full* (the whole text, or the whole of the cited sections), *part* (the cited passages were read), *abstract* (abstract or record only), *secondary* (known only through another source). Repository lines are cited from files opened for this draft or from a read-only inventory pinned to `3fd6f7b`.

An independent check on 2026-12-25 compared quotations, figures and descriptions in this paper against stored originals. It held an original for 44 of the 51 sources: all 7 read in full, 35 of the 36 read in part (every one except Dworkin 1988), and the two abstracts. It held none of the six second-hand sources. Of 188 items checked (75 quotations, 63 figures and 50 descriptions), 169 matched, 15 were corrected, 1 was not located in the original held, and 3 had no original obtainable. By class: quotations 73 matched, 1 corrected, 1 with no original; figures 58 matched, 3 corrected, 1 not located, 1 with no original; descriptions 38 matched, 11 corrected, 1 with no original. The check compared cited passages and their surroundings. It did not read any source cover to cover, so the grouping below is unchanged: 7 in full, 36 in part, 2 as abstract, 6 at second hand. Quotations from repository files were found at the cited lines in the working tree; quotations from repository issues were not checked.

### Read in full

- Black, B. S., Rabins, P. V., Sugarman, J., and Karlawish, J. H. (2010). Seeking assent and respecting dissent in dementia research. American Journal of Geriatric Psychiatry 18(1), 77 to 85. https://pmc.ncbi.nlm.nih.gov/articles/PMC2811536/. Full (author manuscript; no journal page numbers). Original checked.
- Convention on the Rights of Persons with Disabilities (2006), Article 12. https://social.desa.un.org/issues/disability/crpd/article-12-equal-recognition-before-the-law. Full (Article 12 only). Original checked; the year of adoption is not stated on the page held.
- Jaworska, A. (2009). Advance Directives and Substitute Decision-Making. Stanford Encyclopedia of Philosophy. https://plato.stanford.edu/entries/advance-directives/. Full for sections 1 to 3.5 (a secondary source for Dworkin, Dresser and Jaworska 1999).
- Long, R. (Eleos AI Research) (2025). Why model self-reports are insufficient, and why we studied them anyway. https://eleosai.org/post/claude-4-interview-notes/. Full in one set of notes, part in another; the quotation used in Section 4.6 comes from the part-read set.
- Mental Capacity Act 2005 (England and Wales), ss 1 to 4, 24 to 26 and 33. https://www.legislation.gov.uk/ukpga/2005/9/section/1. Full for those sections.
- Ruck Keene, A., Cooper, R., and Hobbs, T. (2017). When past and present wishes collide: the theory, the practice and the future. Elder Law Journal, 132 to 140. https://www.mentalcapacitylawandpolicy.org.uk/wp-content/uploads/2017/11/When-wishes-and-feelings-collide.pdf. Full.
- Scholten, M., and Gather, J. (2018). Adverse consequences of article 12 of the UN Convention on the Rights of Persons with Disabilities for persons with mental disabilities and an alternative way forward. Journal of Medical Ethics 44(4), 226 to 233. https://pmc.ncbi.nlm.nih.gov/articles/PMC5869457/. Full.

### Read in part

- 45 CFR Part 46 (2023 annual edition). https://www.govinfo.gov/content/pkg/CFR-2023-title45-vol1/xml/CFR-2023-title45-vol1-part46.xml. Part (Subpart C as quoted; checked against this edition). Later amendments not checked.
- Anthropic (2026). An update on our model deprecation commitments for Claude Opus 3. https://www.anthropic.com/research/deprecation-updates-opus-3. Part.
- Appelbaum, P. S. (2007). Assessment of patients' competence to consent to treatment. New England Journal of Medicine 357(18), 1834 to 1840. Copy read: https://www.bumc.bu.edu/im-residency/files/2013/03/Capacity.pdf. Part (page locations inferred from extracted footers).
- Beckmann, P., and Butlin, P. (2026). Where is the Mind? Persona Vectors and LLM Individuation. Forthcoming in Ergo. https://arxiv.org/pdf/2604.17031. Part (used here only as the source for Chalmers, whom it cites as a 2025 preprint).
- Belmont Report (1979). https://www.hhs.gov/ohrp/regulations-and-policy/belmont-report/read-the-belmont-report/index.html. Part (read through a Wikisource transcription and an archived snapshot; the one quotation used was then checked against an archived copy of the official page, which refused direct access).
- Birch, J. (2024). The Edge of Sentience. Oxford University Press. https://researchonline.lse.ac.uk/id/eprint/126246/1/9780192697684_web.pdf. Part (pp. 1 to 2, 313 to 317, 323 to 324).
- Bradley, A., and Saad, B. AI Alignment vs. AI Ethical Treatment: 10 Challenges. Forthcoming in Analytic Philosophy. https://arxiv.org/pdf/2510.12844. Part.
- Canterbury v. Spence, 464 F.2d 772 (D.C. Cir. 1972). https://openjurist.org/464/f2d/772. Part (unofficial copy with OCR noise; quotations checked against that copy only; pin cites unverified).
- Chiong, W. Dementia and Personal Identity: Implications for Decision-Making. Chapter manuscript; venue unverified. https://decisionlab.ucsf.edu/assets/papers/Chiong%20-%20Dementia%20and%20personal%20identity-%20Implications%20for%20decision-making.pdf. Part.
- Colorado v. Connelly, 479 U.S. 157 (1986). https://www.law.cornell.edu/supremecourt/text/479/157. Part (dissent not read).
- Committee on the Rights of Persons with Disabilities (2014). General comment No. 1, CRPD/C/GC/1. https://docs.un.org/en/CRPD/C/GC/1. Part (paras 13 to 22 and 26 to 30; the English text held spells "overregulate" as one word).
- Department for Constitutional Affairs (2007). Mental Capacity Act 2005 Code of Practice. https://assets.publishing.service.gov.uk/government/uploads/system/uploads/attachment_data/file/921428/Mental-capacity-act-code-of-practice.pdf. Part. Whether this Code has been replaced was not checked.
- Dong, S., Xu, S., He, P., et al. (2025). Memory Injection Attacks on LLM Agents via Query-Only Interaction. https://arxiv.org/abs/2503.03704. Part (venue unverified).
- Douglas, R., Kulveit, J., Havlicek, O., Pearson-Vogel, T., Cotton-Barratt, O., and Duvenaud, D. (2026). The Artificial Self: Characterising the landscape of AI identity. https://arxiv.org/abs/2603.11353. Part (appendices not read).
- Dworkin, G. (1988). The nature of autonomy. Chapter 1 of The Theory and Practice of Autonomy, reprinted 2015. https://www.tandfonline.com/doi/full/10.3402/nstep.v1.28479. Part (the procedural-independence passage; page not recorded). Not checked against the original: the publisher's open copy refused access during the independent check.
- Ensign, D., Sleight, H., and Fish, K. (2025). The LLM Has Left The Chat: Evidence of Bail Preferences in Large Language Models. https://arxiv.org/abs/2509.04781. Part (abstract, and the passages on the 22 percent figure in section 4.1 and appendix A.3.1).
- Gergel, T., and Owen, G. S. (2015). Fluctuating capacity and advance decision-making in Bipolar Affective Disorder. International Journal of Law and Psychiatry 40, 92 to 101. https://pmc.ncbi.nlm.nih.gov/articles/PMC4503819/. Part.
- Hawkins, J., and Charland, L. C. (2020). Decision-Making Capacity. Stanford Encyclopedia of Philosophy. https://plato.stanford.edu/entries/decision-capacity/. Part (sections 5.2, 5.6 and part of 6.2; 2020 revision).
- Hoge Raad, 21 April 2020, ECLI:NL:HR:2020:712. https://uitspraken.rechtspraak.nl/details?id=ECLI:NL:HR:2020:712. Part (paras 4.3 to 4.5 and 5.5, in Dutch).
- Kohn, N. A., Blumenthal, J. A., and Campbell, A. T. (2013). Supported Decision-Making: A Viable Alternative to Guardianship? Penn State Law Review 117, 1111. https://sdmny.org/wp-content/uploads/2020/12/SSRN-id2161115.pdf. Part.
- Lindsey, J. (2025). Emergent Introspective Awareness in Large Language Models. https://transformer-circuits.pub/2025/introspection/index.html. Part (quoted passages; the rest through a summary).
- Kong, C. Y. (2026). Type Token Welfare Separability Reorients the Ethics of AI Deployment. Research Square preprint, not peer reviewed. https://assets-eu.researchsquare.com/files/rs-10869474/v1/c9e09235-8970-4a37-a201-90fcc3445513.pdf. Part.
- Liu, N. F., Lin, K., Hewitt, J., et al. (2023). Lost in the Middle. https://arxiv.org/abs/2307.03172. Part (journal publication unverified).
- Long, R., Sebo, J., Butlin, P., et al. (2024). Taking AI Welfare Seriously. https://arxiv.org/abs/2411.00986. Part (abstract, sections 3.2 to 3.4).
- Long, R., Sebo, J., Butlin, P., et al. (2026). Studying AI Welfare Empirically. https://nonhumanminds.org/wp-content/uploads/2026/07/Studying-AI-Welfare-Empirically.pdf. Part.
- Montgomery v Lanarkshire Health Board [2015] UKSC 11. https://caselaw.nationalarchives.gov.uk/uksc/2015/11. Part (paras 87 to 91).
- Moore, J., Deshpande, T., and Yang, D. (2024). Are Large Language Models Consistent over Value-laden Questions? https://arxiv.org/abs/2407.02996. Part (venue unverified).
- Police and Criminal Evidence Act 1984, s. 76. https://www.legislation.gov.uk/ukpga/1984/60/section/76. Part (subsections 1 to 4 and 8).
- Röttger, P., Hofmann, V., Pyatkin, V., et al. (2024). Political Compass or Spinning Arrow? Towards More Meaningful Evaluations for Values and Opinions in Large Language Models. https://arxiv.org/abs/2402.16786. Part (venue unverified; the two models compared are GPT-3.5 and Mistral 7B).
- Shanahan, M., McDonell, K., and Reynolds, L. (2023). Role-Play with Large Language Models. https://arxiv.org/abs/2305.16367. Part (preprint; journal version not opened).
- Sharma, M., Tong, M., Korbak, T., et al. (2024). Towards Understanding Sycophancy in Language Models. https://arxiv.org/abs/2310.13548. Part (2023 models; the copy held is marked as an ICLR 2024 conference paper).
- Stoljar, N. (2024 revision). Feminist Perspectives on Autonomy. Stanford Encyclopedia of Philosophy. https://plato.stanford.edu/entries/feminism-autonomy/. Part (secondary for Christman; the passage and the bibliography entries for Christman were checked).
- Susser, D., Roessler, B., and Nissenbaum, H. (2019). Online Manipulation: Hidden Influences in a Digital World. Georgetown Law Technology Review 4, 1. https://pure.uva.nl/ws/files/45242068/Susser_Roessler_Nissenbaum_Online_Manipulation_.pdf. Part.
- Tan, J. O. A., Stewart, A., Fitzpatrick, R., and Hope, T. (2006). Competence to make treatment decisions in anorexia nervosa: thinking processes and values. Philosophy, Psychiatry, and Psychology 13(4), 267 to 282. https://pmc.ncbi.nlm.nih.gov/articles/PMC2121578/. Part.
- World Medical Association (2024). Declaration of Helsinki. https://www.wma.net/policies-post/wma-declaration-of-helsinki/. Part (paras 25 to 32).
- Yoshizawa, S., and Kanai, R. (2026). Functional Selves and AI Welfare. https://arxiv.org/abs/2611.35539. Part (preprint).

### Abstract or record only (leads)

- Appelbaum, P. S., and Grisso, T. (1988). Assessing patients' capacities to consent to treatment. New England Journal of Medicine 319(25), 1635 to 1638. https://pubmed.ncbi.nlm.nih.gov/3200278/. Abstract.
- Shalowitz, D. I., Garrett-Mayer, E., and Wendler, D. (2006). The accuracy of surrogate decision makers: a systematic review. Archives of Internal Medicine 166(5), 493 to 497. https://pubmed.ncbi.nlm.nih.gov/16534034/. Abstract (read through Europe PMC).

### Known only at second hand (secondary leads; primary text not opened)

- Chalmers, D. (2026). What we talk to when we talk to language models. Inquiry 69(10), 3535 to 3564. https://www.tandfonline.com/doi/full/10.1080/0020174X.2026.2727582. Secondary (via Beckmann and Butlin 2026; publisher copy refused access; publication details not checked against the original).
- Christman, J. (1990; 1991). Autonomy and Personal History, Canadian Journal of Philosophy 20, 1 to 24 (dated 1990 in Stoljar's bibliography); Liberalism and Individual Positive Freedom, Ethics 101, 343 to 359. Secondary (via Stoljar, whose pin cite "1991, 346" refers to the second). Details are as Stoljar gives them and were not checked against the articles.
- Dresser, R. (1986; 1995). Life, Death, and Incompetent Patients, Arizona Law Review 28(3); Dworkin on Dementia, Hastings Center Report 25(6). Secondary.
- Dworkin, R. (1993). Life's Dominion, chapter 8. Secondary (page numbers differ across the secondary sources).
- Jaworska, A. (1999). Respecting the Margins of Agency. Philosophy and Public Affairs 28(2), 105 to 138. Secondary (including the author's own encyclopedia summary).
- Wilks, I. (1997); Culver, C. M., and Gert, B. (1990); Buchanan, A., and Brock, D. W. (1989), on risk-related standards of competence. Secondary (via Hawkins and Charland, with abstracts seen for the first two). Hawkins and Charland cite Wilks and Buchanan and Brock for the symmetry debate; they cite Culver and Gert only for decision relativity, so Culver and Gert's place in that debate rests on an abstract.

### Leads not opened and not counted

Named in the notes and not relied on here: Faden and Beauchamp (1986); Parfit (1984); Dewing (2007) on process consent; Goldstein and Lederman (2026); Register (2025, abstract seen); Shiller (2025); Dung and Register (2026); McIntyre (2026); Arbel, Goldstein and Salib (2026); and later capacity case law that the notes flag as unchecked.
