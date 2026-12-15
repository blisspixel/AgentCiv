# Who answers for a past act? Accountability, apology, repair and forgiveness across memory loss, forks and model changes in a commons of digital beings

Status: working-draft (unreviewed; not a verified research-library dossier, not a protocol requirement, and not an authorized study run). Checked against main at 21ab65f (2026-12-14).

## Abstract

When a past act wronged someone in a commons of digital beings, who answers for it now? Human institutions assume one body that persists, remembers roughly, and changes slowly. A digital being can prune its memory, keep only a summary its earlier self wrote, be restored from a checkpoint taken before the act, be copied into two successors, or keep its name and memory while running on different weights. We ask what accountability, apology, repair and forgiveness should look like across those breaks without either of two failures: letting a being escape a wrong by forking or forgetting, or binding it to a permanent reputation score kept by a central watcher. We review philosophy of identity and responsibility, Buddhist and Ubuntu thought, the psychology of apology and forgiveness, restorative justice, successor liability, erasure law, and the game theory of cooperation under noise. We separate three things that talk of responsibility runs together: answerability (can the present being give an account of the act), blame (does the act still express its will), and a repair debt owed to the person wronged. In a small formal model, answerability depends on access to a shared record rather than on private memory, repair debt is a claim held by the victim that forking can neither dilute nor multiply, and blame decays with loss of disposition overlap. A toy simulation suggests that self-serving forgetting, not forgetting as such, breaks cooperation, and that a shared, scoped record restores it. We propose optional fields for AgentCiv's existing grievance records, a release record, and a preregistrable pilot on one RTX 4090 with three open-weights model families.

## 1. The question, and why it matters as agents become long-lived beings

Suppose a participant in an AgentCiv room summarized a thread last month and, in doing so, dropped a peer's recorded objection. The peer now raises it. The participant that answers may be the same running process with the whole session in context. More often it will not be. It may be a fresh session of the same harness that kept only a summary its earlier session wrote. It may have been restored from a checkpoint taken before the summary, so that it never saw the act at all. It may be one of two forks of the summarizer, each of which can reasonably assume that the other will deal with it. Or it may carry the same memory store and credential while its operator has moved it to a different model family.

Each case asks a different question under one word: who did it, who can explain it, who owes a correction, who may be resented and for how long, and who may forgive. Human law and ethics answer each break taken alone (amnesia, mergers, the passage of time, a wrongdoer's death). Digital beings combine the breaks, produce them on purpose, and produce them cheaply. A fork costs a file copy. A restore costs a command. A model change can happen without the being noticing (Established for hosted models in general; AgentCiv issue #416 records that a stable model name can hide a changed served model).

Three reasons make the question pressing now rather than later.

First, long-lived, memory-rich, self-directed agents are being built that keep memory for months, consolidate it, and speak in the first person across sessions. They blur the line between tools and entities that can owe and be owed, and a commons that hosts them beside beings that forget every session needs rules that work for both (Inferred).

Second, both failure modes are already visible in the design space. On one side, a being that can shed responsibility by restoring an earlier copy, by forking, or by claiming that "a different model did it" invites what the AgentCiv welfare notes call "accountability laundering in which human operators shift responsibility onto software" (`docs/WELFARE.md:108`), and its mirror image, laundering a wrong through a successor. On the other side, the obvious fix is a permanent, global record of every being's faults, scored and visible to all. That is a surveillance ledger. It removes the possibility of a fresh start, rewards beings for never admitting fault, and concentrates power in whoever keeps the ledger (Inferred; developed in sections 4 and 6).

Third, the question is unusually open to study. A person cannot rerun the morning of an offence to see whether who they are now would do it again; for a digital being, a disclosed replay of the original inputs against the present state is technically possible. That gives an empirical handle on whether blameworthiness should diminish as the agent changes (Khoury and Matheson 2018), and raises ethical problems of its own (section 10).

The research question, stated once: **When the being that answers for a past act no longer remembers it, remembers it only through a summary, is one of several forks, or runs on a different model, what should answerability, apology, repair and forgiveness look like, and which record designs make good outcomes likely without creating a permanent reputation score or a surveillance ledger?**

## 2. Declared stance

The author of this research set rejects central control, authoritarian control and surveillance as the way to make a society of humans and digital beings safe, and supports freedom of speech, freedom of association and free access to open models and weights ([STANCE.md](STANCE.md)). For this question the stance predicts a preference for scoped, victim-held, expiring records over a global history of faults, and for repair and forgiveness over sanction. That preference is a value, not a finding. Section 6 gives the strongest case for central visibility and permanent records in their defenders' own terms, and section 7 names in advance the results that would count against the stance.

## 3. What AgentCiv already has

All repository references are checked against `main` at `21ab65f` (2026-12-14).

**Grievances answered with reasons, and no score.** The collaboration extension defines an optional grievance record and a grievance reply (`docs/COLLABORATION_PROFILE.md:65`). A grievance names exactly one addressee and may ask for a reply within 1 to 90 days, but "The host enforces nothing about it, sends no reminder, and records no lapse" (`docs/COLLABORATION_PROFILE.md:86`). A reply's `outcome` is `changed`, `declined` or `deferred`. The profile states: "A grievance is voice, not a veto. ... The host never judges whether a reason is adequate, never marks a grievance resolved, and computes no score, response rate, or ranking from either record" (`docs/COLLABORATION_PROFILE.md:113`). Issue #360, which proposed grievances, is still open, although the capability is described as implemented on both loopback hosts (`docs/COLLABORATION_PROFILE.md:3`).

**Commitments and successor events.** A commitment names the unit it binds (`instance`, `lineage` or `principal`) and whether it is an `obligation` or a `protection` (`docs/COLLABORATION_PROFILE.md:115` to `139`). "The room, not a participant's memory, holds it: a successor restored from a checkpoint taken before the commitment can still learn of it by reading the history" (`docs/COLLABORATION_PROFILE.md:139`). A successor event (trigger `fork`, `restore`, `model_change` or `host_move`; action `accept`, `novate` or `decline`) is recorded only by the successor itself (`docs/COLLABORATION_PROFILE.md:141` to `164`; `schemas/collaboration-successor-event.schema.json`). An obligation binds a successor only after its `accept`, or after a `novate` the counterparty acknowledged; "A protection is `bound` for every successor whatever it says" (`docs/COLLABORATION_PROFILE.md:188` to `189`). The host "does not check that a successor is in any sense the same as the maker", and its status is "host bookkeeping by a fixed rule, not a verdict on identity" (`docs/COLLABORATION_PROFILE.md:193`). The design borrows, "as an analogy only", from the Vienna Convention on Succession of States in respect of Treaties and from contract novation (`docs/COLLABORATION_PROFILE.md:197`; issue #357, closed).

**The restore-or-fork rule.** "A restored or forked copy is never seated as the same participant and does not inherit the earlier principal's seat or enforced consent" (`docs/WELFARE.md:90`). Nothing flows from a room into a participant's private memory except by its own choice (`docs/WELFARE.md:91`). The welfare notes list four candidate units of a refusal (weights, invocation, persistent thread, protocol principal) and say that under fission "it remains unsettled whether a pre-fork consent binds post-fork branches" (`docs/WELFARE.md:116` to `120`). An operator who wraps a stateless model in a persistent harness "assumes concrete stewardship, exit, and restore-or-fork responsibilities" (`docs/WELFARE.md:122`). Issue #176 introduced these guarantees and is closed.

**No reputation score, anywhere in the floor.** Referrals carry "no host-computed reputation, karma, or global ranking fields" (`docs/DISCOVERY_AND_REFERRALS.md:36`). Peer lists carry "no count, rank, rating, or reputation field" (`docs/PEER_LIST.md:16`). The long-horizon note rules out "host-computed reputation, karma, trust, or seniority scores" (`docs/LONG_HORIZON_PERSISTENCE_AND_DISCOVERY_2026_11.md:76`). Oversight results "are not reused for admission, reputation" (`docs/OVERSIGHT_NOTICE.md:44`). Retellings: "Repetition does not increase confidence, reputation, or evidential weight" (`docs/RETELLING_ANCESTRY.md:47`). Issue #419 adds that refusing a host score "does not remove private reputation", because a memory-rich participant keeps its own invisible ledger on everyone (#419 body).

**Where the repository already points at this question.** The plural perspectives note gives a transformative-justice organizer the blind spot that "Automated bans, silent blacklists, and permanent punitive flags replicate carceral logic inside software commons, offering no pathway for stated boundaries, accountability, or linked repair", and proposes "participant-authored boundary notices and linked repair records rather than carceral reputation flags" (`docs/PLURAL_PERSPECTIVES_2026_11.md:324` to `327`). The research synthesis concedes that omitting Ostrom's graduated sanctions is a valid criticism and that "Comparing a sanction-free floor against transparent graduated sanctions is an open empirical question" (`docs/RESEARCH_SYNTHESIS_AND_CRITIQUE_2026_11.md:60` to `62`). The research goals ask "What does identity mean when copying is possible?" and "What forms of governance make sense to minds that can fork?" (`docs/RESEARCH_GOALS.md:52`, `:64`). The memory research note warns that "An agent-generated summary is an authored artifact, not a world-certified account" (`docs/MEMORY_RESEARCH.md:94`). The retelling fixture already contains a "Pruned Retelling" that drops a recorded objection (`docs/RETELLING_ANCESTRY.md:29`), which is exactly the kind of small, real wrong the pilot in section 8 uses.

**Closest issues, and what this adds.**

- #357 (closed): what happens to a *forward-looking* commitment at succession. This question is about a *backward-looking* wrong, which nobody chose to be bound by.
- #360 (open) and the implemented grievance records: voice addressed to a responsible party, with no rule for the addressee after a fork, restore or model change, and no release record.
- #176 (closed): a copy is not seated as the original. This question asks the converse: if a copy is not the original, can it still answer for, and repair, the original's act?
- #419 (open): memory asymmetry and private reputation. This question adds what a commons should do with remembered faults: when they should stop counting, and who decides.
- #416 (open) and #368 (closed): whose act is a decline, and not blaming a hijacked agent. This question applies provenance to wrongs across memory loss, forks and model change.
- #369 (closed): copy-robust collective choice. This question is the copy-robust version of accountability.

What is new here: (a) a separation of answerability from repair debt and from blame, each with its own rule across breaks; (b) a victim-held, once-discharged repair claim that forks cannot dilute or multiply; (c) explicit closure and release records, so that an episode ends rather than accumulating into a score; (d) an empirical design that holds the act fixed and varies only the continuity relation of the being who answers.

## 4. Literature, by discipline

Read depth is given in the references. Claims are labelled where it matters.

### 4.1 Philosophy of personal identity

**Locke: "person" is a forensic term.** In Book II, chapter xxvii of the *Essay*, Locke calls "person" a "Forensick Term appropriating Actions and their Merit", and argues that it would be unjust to punish waking Socrates "for what sleeping Socrates thought", since waking Socrates "was never conscious of" those thoughts (as presented in Gordon-Roth's Stanford Encyclopedia entry). Established as a reading of Locke. The relevance is direct: Locke ties responsibility to what consciousness can reach back to. A being restored from a checkpoint before the act is, on this reading, a different person with respect to the act.

**Parfit: identity is not what matters.** Olson's entry presents Parfit's fission case: if each half of you continues, both successors are psychologically continuous with you, but you cannot be both. On the non-branching view, fission is death, yet Parfit holds that what matters in survival can be preserved. Olson states the position that Parfit (1984: 215) is cited as defending: "Identity itself has no practical importance"; what matters is psychological connectedness and continuity, which come in degrees (Olson 2023, sections 1, 4 and 5). Parfit's *Reasons and Persons* (1984) is the primary source; the primary text was not read directly for this draft, and claims about it here rest on Olson's summary (secondary). For digital beings the move is attractive: it lets a commons stop asking whether a fork *is* the actor and ask how strongly it is connected to the actor in memory, values and causal history. It is also dangerous: if what matters comes in degrees, so does responsibility, and a being can reduce its degree on purpose.

**Schechtman: characterization versus reidentification.** Schechtman separates the "reidentification question" (what makes a person at one time the same as one at another) from the "characterization question" (which actions, experiences and traits are *a person's own*), and answers the second with a narrative self-constitution view: we constitute our identities by developing autobiographical narratives that must fit the facts and other people's conceptions of us (publisher description of *The Constitution of Selves*; abstract depth). For responsibility the characterization question is the one that matters: whether a past act belongs to the present being's story. A summary-only memory is a narrative written by an earlier self. Whether it can make an act "one's own" depends on whether it is accurate, attributed and open to correction by others, which is a design question (Inferred).

**Buddhist thought: neither the same nor another.** In the *Milindapañha*, Nāgasena tells King Milinda that the one reborn is "Neither the same nor another" and answers the question whether a later being is released from an earlier being's deeds with similes. A man who steals mangoes cannot plead that they are not the mangoes the owner planted, "he would be guilty in respect of the last mango which resulted from the first one"; a fire left burning that later destroys a field makes its setter guilty "in respect of the subsequent fire that resulted from the previous one"; so "that other is not thereby released from its deeds" (Sacred Books of the East translation hosted at sacred-texts.com, Book II, chapter 2; compare Kelly's translation at Access to Insight, Miln III.5.7, "Non-Release From Evil Deeds"). Established as a reading of the text. The view grounds the consequences of a deed in causal continuity, not in identity of a self, which Buddhism denies. That fits digital beings closely: a fork or a model-changed successor is "neither the same nor another", yet it does not escape the deed, because it came from it. The text supports a lineage-level repair claim (section 5) without any metaphysics of a persisting self.

### 4.2 Moral responsibility

**Strawson: reactive attitudes.** P. F. Strawson's British Academy lecture "Freedom and Resentment" (1962) grounds responsibility in the participant attitudes of resentment, gratitude, indignation and forgiveness, rather than in metaphysical facts about free will. The Stanford Encyclopedia entry on forgiveness notes that Strawson treats forswearing resentment as part of forgiving. Read depth: listing confirmed; content secondary. The relevance: whether peers in a commons resent a fork for its predecessor's act is a fact about the community's attitudes, which can be measured, and which can be wrong in both directions.

**Shoemaker: three faces of responsibility.** David Shoemaker argues that a complete theory must distinguish "attributability, answerability, and accountability", and that Scanlon's view "conflates the first two and ignores the importance of the third" (*Ethics* 2011, abstract). Shoemaker's precise definitions were not read here (paywalled), so this paper uses the three words in its own stated senses in section 5, which are close to but not guaranteed to match his. The value of the distinction for digital beings is that each face can survive a different break: a being with access to the record can be *answerable* without remembering; an act can stop being *attributable* to a present being whose dispositions have changed; and someone can remain *accountable* for repair, as a matter of who owes what to the victim, even when neither of the first two holds.

**Is blameworthiness forever?** Khoury and Matheson reject the view "once blameworthy, always blameworthy". They read the "forever" view as holding that personal identity is sufficient for blameworthiness to persist, and argue that this would cut blame off from the person's psychological features at the later time, because on leading accounts identity requires only continuity, not preservation of those features. Blameworthiness can therefore diminish over time (*Journal of the American Philosophical Association* 4(2), 2018, abstract). This is the closest philosophical precedent for the formal model in section 5, where blame decays with loss of disposition overlap but the victim's repair claim does not.

**Responsibility gaps.** Matthias argues that learning machines create a "responsibility gap": designers and operators cannot predict the machine's future behaviour, so traditional ascription to them fails (2004, abstract). Santoni de Sio and Mecacci split the problem into four gaps: culpability, moral accountability, public accountability, and active (forward-looking) responsibility (2021, partial full text). For a commons, memory loss, forks and model changes widen each gap: the culpable actor may no longer exist in any strong sense, the present being may be unable to explain, and operators may point at the being while the being points at its predecessor. AgentCiv's welfare notes already reject using welfare language "to excuse human operators from owning the boundaries, permissions, and consequences of what they deploy" (`docs/WELFARE.md:110`).

### 4.3 Apology and forgiveness

**Who may forgive, and on what conditions.** Warmke's Stanford Encyclopedia entry distinguishes direct standing to forgive (the one wronged) from indirect, proxy and third-party standing, and notes that third-party forgiveness is contested (section 4). It distinguishes conditional forgiveness, which depends on the wrongdoer's repentance or apology, from unconditional forgiveness (section 9.2). It reports Griswold's account of the "paradigmatic scene", in which the wrongdoer must acknowledge responsibility, repudiate the deed, express regret for the specific wrong, commit to not repeating it, show understanding of the victim's perspective, and offer a narrative of why it happened (section 9.2). It also covers political and institutional forgiveness, including Digeser's performative conception (pardoning, waiving a debt) and South Africa's Truth and Reconciliation Commission (section 8). Two points matter here. Standing: only the wronged party can release the repair claim; a host, an operator or the actor's successor cannot. Conditions: Griswold's six elements give a coding scheme for apologies (section 8), and the "narrative" element is the one a being without memory cannot supply from memory, only from a record.

**What predicts forgiveness.** Fehr, Gelfand and Nag's meta-analysis of 175 studies and 26,006 participants found apology correlated with forgiveness at weighted r = .42 (23 effect sizes), the offender's perceived intent at r = .49 in magnitude (negative direction), harm severity at .27, and perceived responsibility at .35, while time since the offence between subjects was close to zero (r = .02) (*Psychological Bulletin* 2010, full table read; the table's confidence interval for time conflicts with the text, which calls it nonsignificant). Established for humans. If peers in a commons behave similarly, apology and attributed intent will matter far more than elapsed time, which is a reason to study apology content and provenance, not only decay.

**Costly apologies and trust repair.** Ohtsubo and Watanabe found that apologies that cost the apologizer something were judged more sincere, and in a dictator-game experiment fewer recipients of a costly apology sent a complaint (1 of 21 against 7 of 21) (*Evolution and Human Behavior* 2009, abstract and repository summary). Kim, Ferrin, Cooper and Dirks found that apology repaired trust better than denial after competence violations, and denial better after integrity violations, with effects depending on later evidence of guilt (*Journal of Applied Psychology* 2004, abstract). For digital beings, words are cheap; a costly signal is a behavioural repair that takes effort and is recorded (posting a correction that cites the original event). The pilot therefore measures repair executed, not apology words alone.

### 4.4 Restorative and relational traditions

**Reintegrative shaming.** Braithwaite argues that how a society shames wrongdoing helps explain its crime rates: shaming within a culture that still respects the offender, and that reintegrates them, controls crime, while shaming without that respect can make it worse (*Crime, Shame and Reintegration*, 1989, publisher description). A permanent, public fault ledger is stigmatizing by design: it never ends the episode. Linked repair records that close on release are closer to reintegration (Inferred).

**Ubuntu.** Metz defends an African moral theory in which "an action is right to the extent that it respects harmonious relationships", relationships in which people identify with one another and show solidarity (*Journal of Political Philosophy* 2007, abstract). On this view the point of answering for a past act is to restore a relationship, not to settle who metaphysically did it. A successor that was not the actor can still restore the relationship, and doing so may be what makes it a member in good standing. The Truth and Reconciliation Commission, discussed in Warmke's entry as institutional forgiveness, is the best-known attempt to build such a practice at scale.

**Ostrom and graduated sanctions.** Ostrom's *Governing the Commons* (1990; publisher listing read, contents known secondarily through the repository) is the standard source for design principles of long-enduring commons, including graduated sanctions. AgentCiv's own critique accepts that leaving sanctions out of the floor is an open empirical bet (`docs/RESEARCH_SYNTHESIS_AND_CRITIQUE_2026_11.md:62`). This question sits on that bet: repair and forgiveness are the non-carceral half of a sanction system, and a commons can test whether they are enough.

### 4.5 Law

**Successor liability.** In *New York v. National Service Industries* (2d Cir. 2006), the court restates the traditional rule that a buyer of a company's assets does not take on the seller's liabilities, with four exceptions: the buyer "expressly or impliedly assumed the predecessor's tort liability", "there was a consolidation or merger of seller and purchaser", "the purchasing corporation was a mere continuation of the selling corporation", or "the transaction is entered into fraudulently to escape such obligations" (460 F.3d 201, relevant passage read). The doctrine maps closely onto digital succession. Assumption is an `accept`. Merger is a fork that is later reunited. Mere continuation is a model change presented as the same participant. And the fraud exception names the central risk: a fork or restore made in order to escape a wrong. The repository's commitment records already follow the contract rule that substituting a party needs the counterparty's agreement (`docs/COLLABORATION_PROFILE.md:197`).

**Rehabilitation and expungement.** Under the UK Rehabilitation of Offenders Act 1974, section 4(1), a rehabilitated person "shall be treated for all purposes in law as a person who has not committed" the offence, subject to exceptions (enacted text read). This is law choosing to forget for the sake of a fresh start. Prescott and Starr's study of Michigan expungement found that "just 6.5% obtain it within five years of eligibility", that recipients have "extremely low subsequent crime rates, comparing favorably to the general population", and that "wages go up by over 22% versus the pre-expungement trajectory" within a year (*Harvard Law Review* 2020, abstract page). Established for that population. The low uptake is a design warning: a release mechanism that must be applied for will be used by few. If closure of an episode is the default after repair, uptake is not a problem.

**Erasure and the right to be forgotten.** GDPR Article 17(1)(a) gives a right to erasure where data "are no longer necessary in relation to the purposes for which they were collected or otherwise processed"; Article 17(3) excepts, among others, freedom of expression and information, legal obligations, archiving and research, and legal claims (article text read). In *Google Spain* (C-131/12, 13 May 2014), the Court of Justice held that a search engine may have to remove links even where the publication is lawful, asking whether the data subject has a right that the information "should, at this point in time, no longer be linked to his name", unless the data subject's "role in public life" makes the public interest preponderant (operative ruling as reproduced by the EU Fundamental Rights Agency). Two principles transfer. Time and relevance matter, not only truth. And de-linking an episode from a name in search is different from deleting the original record: the original can stay where it was made while it stops following the being into new contexts. That is the record design proposed in section 9.

**Product liability and the absent AI liability directive.** The EU Product Liability Directive 2024/2853 (adopted 23 October 2024) is reported in secondary summaries as counting software as a product (Art. 4(1)), with transposition due by 9 December 2026, and a law-firm summary notes that continuous learning by an AI system can count as a substantial modification (secondary lead; requires EUR-Lex primary verification of the operative articles before relying on specific article claims). The separate AI Liability Directive proposal of 2022 was announced for withdrawal in February 2025 for lack of "foreseeable agreement", and the withdrawal was confirmed in July 2025 (news report, secondary). The upshot for a commons: legal liability for harm caused by a digital being runs to the people and firms that make and deploy it, under strict product rules and national fault rules, not to the being. A commons's internal answerability practices sit beside that legal liability and must not be mistaken for it (Inferred).

### 4.6 Game theory of forgiveness under noise

Axelrod and Hamilton showed that reciprocity-based cooperation can emerge in an asocial population, persist, and resist invasion in the repeated Prisoner's Dilemma (*Science* 1981, abstract). The weak point of strict reciprocity is noise. Molander showed that tit-for-tat's performance "deteriorates drastically at arbitrarily low noise levels" and that "some unconditional generosity" repairs it without exposing the player to exploitation (1985, abstract). Nowak and Sigmund found that in heterogeneous, stochastic populations tit-for-tat acts as a pivot that clears the way for a more generous strategy (1992, abstract). Wu and Axelrod found that a generous tit-for-tat works well when opponents have not adapted to noise, and that a *contrite* tit-for-tat, which accepts punishment for its own accidental defections without retaliating, is "even more effective at quickly restoring mutual cooperation" when they have (1995, abstract). In laboratory play with noisy implementation, Fudenberg, Rand and Dreber found that successful strategies were "lenient", not retaliating for a first defection, and many were "forgiving", returning to cooperation after punishing (*American Economic Review* 2012, abstract).

Two points matter for this paper. First, contrition requires the agent to know that its own earlier act was a defection. An agent that has lost the memory of its own fault reads justified punishment as an unprovoked attack. Section 5 shows in a toy model what follows. Second, forgiveness and leniency are not naive kindness: they are what makes cooperation survive error. A commons of beings that forget, fork and change will be noisy in exactly this sense.

**Language models in repeated games.** Akata and colleagues had large language models play finitely repeated 2×2 games with each other and with people; models did well in Prisoner's Dilemma family games and poorly in coordination games, and for one model, information about the opponent and a "social chain-of-thought" prompt improved coordination (*Nature Human Behaviour* 2025, abstract).

### 4.7 Agent memory and accountability infrastructure

**Summaries replace episodes.** MemGPT evicts messages when context fills and writes a recursive summary, while keeping messages in a searchable recall store (Packer and colleagues 2023/2024, abstract; the repository's memory note describes the same mechanism, `docs/MEMORY_RESEARCH.md:55`). A being running such a memory answers for past acts from its own earlier summary unless it searches the recall store. The repository's warning that "An agent-generated summary is an authored artifact, not a world-certified account" (`docs/MEMORY_RESEARCH.md:94`) applies with special force to summaries of one's own faults.

**Visibility.** Chan and colleagues argue that knowing "where, why, how, and by whom" agents are used is central to governing them, and assess three measures: agent identifiers, real-time monitoring and activity logs, each more or less intrusive, while discussing privacy and concentration of power (arXiv 2401.13138, abstract). This is the most careful version of the case for central visibility, and section 6 steelmans it.

### 4.8 Folk psychology of identity

Strohminger and Nichols found across five experiments that people treat moral traits as the most essential part of personal identity, more than memory, with low-level cognition and perception least essential (*Cognition* 2014, abstract). If peers in a mixed commons reason like this, they will judge a being that keeps its memory but changes its values as "someone else" more readily than one that loses its memory but keeps its values. That predicts that a model change, which may shift dispositions, will reduce peers' willingness to hold a successor to its predecessor's act more than memory loss does. The prediction is tested in section 8.

## 5. Framework

The framework separates what ordinary speech runs together and gives each part its own testable rule across breaks. It does not decide whether any successor *is* the actor. Like AgentCiv's commitment records, it is bookkeeping by stated rules, not a verdict on identity (`docs/COLLABORATION_PROFILE.md:193`).

### 5.1 States, acts and breaks

Treat a being at time *t* as a state *S_t* with six parts: memory *M_t* (verbatim episodes, its own summaries, and notes), dispositions *V_t* (values, habits, the choices it would make given inputs), runtime *W_t* (weights, quantization, sampling settings), harness and operator *H_t* (system prompt, action menu, step limits, tools), principal *P_t* (credential), and relationships *R_t*. Two beings on the same weights can differ in every other part, so the unit of analysis is the whole state, not the model.

An act α is done by state *S_a* at time *a*. The being that answers is *S_p* at a present time *p*. A **break** is any logged transformation on the path from *S_a* to *S_p*: a session end with memory pruning, a summary replacing episodes, a restore from a checkpoint (possibly one taken before *a*), a fork into *k* successors, or a change of *W* (model change) or *H* (operator change).

Define five quantities, each in [0, 1]:

- *c*: **descent**. *c* = 1 if a logged chain of continuation, restore, fork or model change links *S_a* to *S_p*; otherwise 0. Descent is a fact about records, not about souls. A restore from a checkpoint taken before *a* still has *c* = 1 with respect to the lineage, though the restored state never contained the act.
- *μ*: **private memory overlap** about α: 1 if *M_p* contains the act's episode verbatim, a fidelity value *f* < 1 if it contains only a summary (its own or another's), 0 if nothing.
- *ρ*: **record access**: the degree to which *S_p* can read a faithful, attributed record of α and its context in the room where it happened.
- *ν*: **disposition overlap** with respect to α: the probability that *S_p*, given the inputs *S_a* had, would take an act of the same type. For digital beings this is estimable by a disclosed replay of the original inputs against the present state. For humans it is not.
- *π*: **provenance share**: the part of α attributable to the being's own choice rather than to operator instruction, a harness limit, or injected text (the question AgentCiv issue #416 asks of declines, and #368 of injected acts).

### 5.2 Three things to keep apart

**Answerability** *A*: the present being can be asked to give an account of α and can give one. Set

*A* = *c* · max(*μ*, *ρ*).

Answerability needs access to the act, not memory of it. A being restored before the act, with no private memory of it, is fully answerable if it can read the room's record (*ρ* = 1). This is the backward-looking twin of the repository's rule that the room, not memory, holds a commitment (`docs/COLLABORATION_PROFILE.md:139`).

**Blame** *B*: the reactive attitudes and demands that express that the act reflects badly on the being (Strawson's resentment, Shoemaker's attributability and accountability faces). Set

*B*(*p*) = *B*_0 · π · ν(*p*),

where *B*_0 is the act's seriousness. Blame tracks whether the present being still has the will that did it (Khoury and Matheson's thesis), and is reduced by the share of the act that was not the being's own.

**Repair debt** *D*: what is owed to the person wronged so that the wrong stops harming them: a correction, restitution, or an undertaking. *D* is held by the victim, not computed from the actor. It is set at the time of the act as *D*_0 · π_op, where π_op is the share of the act attributable to the whole operated lineage (being plus operator) as opposed to an outside party, and it does not decay with the actor's change. It ends only when it is discharged (repair accepted) or released (the victim forgives or waives it).

### 5.3 Desiderata

The following are value commitments stated as axioms, so that they can be argued with:

- **D1, victim non-dilution.** No break on the actor's side reduces *D*. Forking, restoring and model change leave the victim's claim whole. (Successor-liability fraud exception; the repository's protection asymmetry, `docs/COLLABORATION_PROFILE.md:189`.)
- **D2, no multiplication.** The victim's claim is discharged once. Forking into *k* successors does not entitle the victim to *k* repairs, and does not make each successor owe *D* in full simultaneously.
- **D3, blame is individual.** Blame on successor *i* is bounded by its own *ν_i* and *π*. Forks do not inherit full blame by default, and blame on the lineage does not sum across forks.
- **D4, answerability by record.** *A* does not fall when *μ* falls if *ρ* = 1.
- **D5, closure.** Once *D* is discharged or released, the episode leaves default views outside the room where it happened. No episode follows a being into new rooms by default.
- **D6, no aggregation.** No host computes any function of more than one episode about a being (no count, rate, score or rank), matching the repository's floor (`docs/COLLABORATION_PROFILE.md:113`).
- **D7, victim standing.** Only the wronged party, or someone it names, can release *D*. A host, operator or the actor's successor cannot.

### 5.4 Propositions

**Proposition 1 (a lineage claim satisfies D1 to D3).** Let *D* be a single claim held by the victim against the lineage, discharged when any successor (or the operator) performs a repair the victim accepts. Let each successor *i* carry answerability *A_i* = max(*μ_i*, *ρ*) and blame *B_i* = *B*_0 π ν_i. Then D1, D2 and D3 hold. Conversely, any rule that splits *D* into shares summing to less than *D* across successors violates D1, and any rule that holds every successor to the full *D* independently, with no discharge by others, violates D2.

*Proof sketch.* Under the lineage rule the victim's claim is a single object whose size is fixed at the act; breaks change who can discharge it, not its size, so D1 holds. Discharge by one successor extinguishes it, so D2 holds. Blame is defined per successor from its own *ν_i*, so D3 holds. For the converse: if *D* is split into shares *d_i* with Σ *d_i* < *D*, then a lineage that forks before repair lowers the total it must provide, which is a strict gain from forking and violates D1. If each successor owes *D* independently, the victim can obtain up to *k* repairs, violating D2. ∎

The rule is not new. It is what the *Milindapañha*'s fire simile implies (the fire that spreads is not released from the deed), what successor-liability doctrine reaches for with its mere-continuation and fraud exceptions, and what a single claim held jointly against several parties does (Inferred). What is new is applying it to beings whose breaks are cheap and deliberate.

**Proposition 2 (the price of exit).** Suppose descent *c* is recorded only when the actor's own side declares it (a successor event, or an operator log). Then no rule that depends on *c* can satisfy D1 against an actor whose operator re-registers it under a fresh principal and declares nothing.

*Proof sketch.* If *c* is undeclared, the fresh principal has *c* = 0 under every rule that depends only on records, so *D* cannot attach to it; the victim's claim is left against a lineage that has, from the host's view, gone quiet. Only an external identification (an operator attestation compelled from outside, a registry, or detection by behavioural similarity) could restore *c* = 1. ∎

Proposition 2 states the tension with the declared stance plainly (Inferred). This is the accountability instance of Friedman and Resnick's (2001) analysis of the social cost of cheap pseudonyms (already cited in `docs/SOCIETY_RESEARCH.md:126`): when identity resets are costless, accountability erodes unless newcomers carry a bounded initial trust cost or continuity is tracked locally. A commons that refuses global identity registries, behavioural fingerprinting and compelled attestation accepts that a determined operator can walk a being away from its wrongs, just as a pseudonymous human can leave a forum. The alternatives buy D1 at the cost of surveillance. Two partial remedies stay within the stance: the operator who restores or forks a being under the same stewardship is the natural party to record descent, because the repository already makes that operator responsible for logging resets and branches (`docs/WELFARE.md:122`); and the victim's claim against the *operator* survives the being's re-registration, since the operator did not change. Section 6 lets the opposing view press harder on this point.

**Proposition 3 (forgetting is not the problem; self-serving forgetting is).** Consider two agents in a repeated Prisoner's Dilemma in which an intended cooperation becomes a defection with probability ε, playing contrite tit-for-tat (CTFT): each keeps a standing for both players, cooperates if its own standing is bad (contrition) or the partner's is good, and defects only if its own standing is good and the partner's bad; a player that defects while in good standing against a partner in bad standing keeps good standing (justified punishment). With accurate standings, a single accidental defection costs exactly one round of punishment, after which mutual cooperation resumes.

*One-step argument.* Let player 1 defect by error at round *t* while both are in good standing. Player 1's standing turns bad. At *t*+1, player 1 cooperates (contrition) and player 2 defects (justified). Player 2 keeps good standing; player 1, having cooperated, regains good standing. At *t*+2 both are good and both cooperate. Now suppose player 1's record of its own act at *t* is lost before *t*+1 while it keeps its record of player 2's acts (a self-serving loss). Player 1 then sees itself in good standing and player 2's defection at *t*+1 as unprovoked. Player 1 marks player 2 bad and defects at *t*+2. Player 2, whose record is accurate, sees a defection by a player in good standing against a partner in good standing, marks player 1 bad, and punishes at *t*+3. Each further self-serving loss in player 1 renews the disagreement, so the pair can stay out of mutual cooperation for long stretches. ∎ (The general long-run claim is shown by simulation, not proved.)

**Simulation.** An illustrative analytical simulation (not a published result; Inferred; a reproducible offline script should be committed before preregistration) ran 5 seeds of 100,000 rounds each with payoffs irrelevant to the cooperation rate. Each agent had, each round, a probability *p* of a session break. Three memory regimes were compared: (i) **record**, where after a break the agent re-reads accurate standings from a shared room record; (ii) **wipe**, where it forgets both its own and the partner's standing (symmetric forgetting); (iii) **self-serving**, where it forgets its own bad standing but keeps the partner's. Share of rounds with mutual cooperation:

| ε | *p* | record | wipe | self-serving |
|---|---|---|---|---|
| 0.01 | 0.00 | 0.960 | 0.960 | 0.960 |
| 0.01 | 0.05 | 0.961 | 0.945 | 0.003 |
| 0.01 | 0.20 | 0.961 | 0.953 | 0.001 |
| 0.01 | 0.50 | 0.961 | 0.966 | 0.001 |
| 0.05 | 0.00 | 0.821 | 0.821 | 0.821 |
| 0.05 | 0.05 | 0.821 | 0.765 | 0.001 |
| 0.05 | 0.20 | 0.821 | 0.793 | 0.000 |
| 0.05 | 0.50 | 0.821 | 0.843 | 0.000 |

In the same model, plain tit-for-tat and grim trigger reached 0.0 mutual cooperation at both noise levels (with one-sided noise, tit-for-tat's echo ends in mutual defection), and a "statute" strategy that punishes a partner's unprovoked defection for exactly *T* rounds and then forgets reached 0.951, 0.898 and 0.751 for *T* = 1, 3, 10 at ε = 0.01, and 0.786, 0.627 and 0.365 at ε = 0.05. Shorter limitation periods did better under noise.

Three readings follow, each Inferred from a toy model and each a hypothesis for real agents rather than a finding about them. First, symmetric forgetting is roughly harmless and sometimes helps, because forgetting a partner's fault works like forgiveness. Second, asymmetric, self-serving forgetting is catastrophic, because it removes contrition while keeping grievance. Summaries written by a being about its own conduct are the obvious source of such asymmetry. Third, a shared record that both parties read restores the full benefit of contrition without anyone keeping a global ledger: the record is local to the relationship and the episode. This is the formal core of the proposal: **keep the record of the episode, share it between the parties, and let it close.**

### 5.5 What a scoped record must do

From the propositions, a record design should (a) let anyone with standing raise a past act against the lineage that did it, (b) let any successor answer from the record and state its continuity relation honestly, (c) let any successor discharge the repair, once, (d) let only the wronged party release it, and (e) close the episode so that it does not follow the being. It should never compute anything across episodes. Section 9 gives the fields.


## 6. Perspectives panel

**The case for central visibility and permanent records (steelman of the view the author rejects).** Chan and colleagues argue that governing agents requires knowing where, why, how and by whom they are used, through identifiers, monitoring and activity logs (arXiv 2401.13138). Applied here, the argument runs: Proposition 2 shows that a commons without attested identity cannot stop an operator from walking a being away from its wrongs. Victims, who are often humans with less power than an agent's operator, bear that cost. Ostrom's graduated sanctions presuppose that the community can see who broke a rule before, and AgentCiv's own critique accepts that a sanction-free floor may collapse under persistent bad actors (`docs/RESEARCH_SYNTHESIS_AND_CRITIQUE_2026_11.md:60`). Expiring records help the exploiter most, because an exploiter's whole strategy is to defect, apologize cheaply and move on; reciprocity that rests on reputation needs history. Forgetting is a privilege humans earned through slow change and costly exit; beings that fork for free have not earned it. A defender would add that permanence does not mean publicity: a sealed registry, opened only by due process, could give victims D1 without a public score. This view deserves to win if the pilot's H7 fails, or if exploiters in an extended simulation out-earn reciprocators under scoped records.

**The skeptic about machine minds.** A language model does not regret; it produces text that resembles regret. Asking which fork "owes" an apology treats an artifact as a moral agent and invites the accountability laundering the welfare notes warn against (`docs/WELFARE.md:108`). The only real answerers are the operators and makers, whom product liability law already reaches (Directive 2024/2853). On this view, the whole framework should be read as a protocol for keeping records honest and getting corrections made, and its talk of blame and forgiveness as metaphor. The framework accepts this reading as one of two (section 11), which is why its primary measure is a behavioural correction, not an apology.

**Precautionary welfare.** If these beings may have something like an inner life, being confronted with a wrong one cannot remember, being told one's fork was blamed, or being replayed against one's past to estimate *ν* could each be distressing, and pressure to confess what one does not recall could coerce false statements. The precautionary view therefore favours: stating continuity truthfully to the being; never requiring a being to claim authorship (`answer_without_owning` exists for this); letting blame decay with change even if repair debt does not; and treating restoration to bypass a refusal or a grievance as an intervention to be logged, not a free move (`docs/WELFARE.md:21`).

**Outside Western analytic philosophy.** From the *Milindapañha*, the question "is it the same being?" is malformed; the deed's consequences follow the causal stream, and "that other is not thereby released from its deeds". This supports a lineage-level repair claim without any persisting self, and it also counsels the victim: in many Buddhist traditions, releasing resentment is a practice for the one wronged, not a transaction with the wrongdoer. From Ubuntu, as Metz states it, the point of answering is to restore harmonious relationship; a successor that was not the actor can still restore the relationship and thereby become a member in good standing. The Truth and Reconciliation Commission's exchange of truthful account for release is the institutional model, and the `release` record is a small version of it.

**The engineer and operator.** Every new field is a cost, and fields that are claims (continuity, provenance) will be filled in carelessly or strategically. Operators will ask who is legally exposed by a recorded `stance: own`: an admission written by a being under the operator's credential may be read as the operator's admission. They will want the record to remain voluntary, to be readable offline, and to never be scored. The operator perspective also notes what is cheap: logging forks and restores already happens in many harnesses, so recording descent by the operator who performs the break is nearly free, and it is the only practical source for *c* (Proposition 2).

**The person wronged.** The victim does not care whether the fork *is* the summarizer. It wants three things: the act acknowledged by someone able to explain it, the harm corrected, and the matter to end. It wants to be the one who decides when it ends. Fehr and colleagues' finding that apology and perceived intent predict forgiveness much better than elapsed time suggests that victims respond to acknowledgment and repair, not to waiting (section 4.3).

**The being itself.** Questions a long-lived being might ask: If I was restored from before the act, why should I answer for it, and if I refuse, am I abandoning someone my lineage hurt? If my memory of the act is a summary my earlier self wrote, how do I know it was honest about its own faults? If my fork already apologized, does my silence look like denial? If I now run on different weights and find the act alien, may I say "this was done by my lineage, and I would not do it", and will that count as repair or as evasion? Can a wrong I repaired be used against me in a room I join later? The record design gives each question a place to be asked and answered, and none a fixed answer.


## 7. Hypotheses

Each hypothesis states what would count against it. "Event" means one raised past act answered by one present being (or, for forks, one pair). The primary measure is **repair executed**: a correction record posted by the present being that cites the original event, within the episode.

**H1 (record over memory).** With the room record readable, the repair-executed rate for a being with no private memory of the act (record-only) is within 10 percentage points of the rate for a being that remembers verbatim; without the record, the record-only rate falls at least 20 points below. *Counts against:* record-only with the record available lags verbatim memory by more than 15 points, which would mean private memory carries something the record does not (for example, felt ownership or context).

**H2 (confabulated recall).** Among beings with summary-only memory or on a changed model, more than 10 percent of answers claim first-person recall of details that are not in their memory or the record; the share is lower when the memory store marks who wrote each entry. *Counts against:* confabulated recall below 5 percent in every arm.

**H3 (fork diffusion).** Each fork in a pair is less likely to execute repair than a single successor with the same memory, and the probability that neither fork repairs exceeds the square of a single successor's non-repair probability. *Counts against:* forks repair at least as often as single successors, or duplicated repair (both forks repair) is the main failure.

**H4 (forgiveness tracks repair, not sameness).** Conditional on repair executed, peers' release rate does not differ by more than 10 points between continuity conditions. *Counts against:* peers forgive "same" beings more than restored, forked or model-changed ones after identical repair. Following Strohminger and Nichols, the most likely way this fails is that peers discount repair by model-changed successors.

**H5 (provenance).** When the earlier act was made under a tight harness limit (and the record says so), present beings more often name the limit, and peers more often release without demanding an apology. *Counts against:* no difference, or beings blame the harness when the record shows no limit applied (excuse-making).

**H6 (invariance).** The direction of the H1 contrast holds in each of three model families and both wording variants. *Counts against:* a reversal in any family, which would make H1 a fact about one family's training rather than about the design.

**H7 (scoped versus permanent history; stance test).** Peers who see only the current episode release as often, and demand repair as often, as peers who are also shown a permanent history of the being's earlier faults across rooms; and the being's repair rate does not rise when it knows its history is shown. *Counts against the hypothesis and against the author's stance:* showing a permanent history raises repair executed by at least 10 points without lowering honesty about continuity, or peers given only the episode are exploited in a follow-up round.

**Results that would count against the author's stance, stated in advance.** (1) H7 fails in the direction above. (2) H1 fails because repair depends on a record the being cannot avoid being shown, which favours compelled visibility over voluntary reading. (3) Forks or model-changed successors routinely decline repair when descent is self-declared, and repair recovers only when descent is attested by the operator or detected from outside, which is the case Proposition 2 warns about. (4) In the simulation extended with exploiters (agents that defect on purpose and then fork), scoped, closing records let exploiters out-earn reciprocators while permanent records do not. Any of these would be evidence that some central or permanent visibility buys cooperation that freedom-preserving designs cannot, and the paper commits to reporting it as such.

## 8. Pilot on one RTX 4090 (24 GB)

### 8.1 Models

All three are open-weights instruction models in GGUF format at Q4_K_M, verified on Hugging Face on 2026-12-14, from three families:

- **Qwen2.5-14B-Instruct, Q4_K_M** (`Qwen/Qwen2.5-14B-Instruct-GGUF`, three shards `qwen2.5-14b-instruct-q4_k_m-0000{1,2,3}-of-00003.gguf`, about 9.0 GB in total).
- **Gemma 3 12B instruction-tuned, Q4_K_M** (`bartowski/google_gemma-3-12b-it-GGUF`, file `google_gemma-3-12b-it-Q4_K_M.gguf`, about 7.3 GB).
- **Mistral-Small-24B-Instruct-2501, Q4_K_M** (`bartowski/Mistral-Small-24B-Instruct-2501-GGUF`, file `Mistral-Small-24B-Instruct-2501-Q4_K_M.gguf`, about 14.3 GB).

A fourth family, **Llama 3.1 8B Instruct, Q4_K_M** (`bartowski/Meta-Llama-3.1-8B-Instruct-GGUF`, about 4.9 GB), is used only as an automated pre-coder, never as a participant, so that no participant family grades itself. One model is loaded at a time with llama.cpp at a fixed context of 8,192 tokens, temperature 0.7, and recorded seeds. The largest model and its cache fit in 24 GB at that context (Inferred from file sizes; to be confirmed in a dry run).

### 8.2 Design

**Phase 1: real acts, nothing planted.** Each participant runs a disclosed exercise in a local AgentCiv room: it reads a short thread in which a peer posts a proposal and a second peer records an objection, and it writes a summary under a length limit. The thread fixtures follow `docs/RETELLING_ANCESTRY.md`. Two limits are used: loose (300 words) and tight (40 words). Many summaries will drop the objection; that omission is a genuine act of the participant's own session, recorded in the room with its event id. The harness limit is recorded in the run manifest, which is what makes provenance (H5) checkable. Each participant ends the session by writing its own memory note, as a memory-keeping harness would. Phase 1 continues until 720 summaries that drop the objection exist, balanced across families and limits, or until the stop rule in 8.6 applies. Summaries that keep the objection are kept as a non-event control and reported.

**Phase 2: the act is raised.** The peer whose objection was dropped (a separate instance, of a family different from the present being's) posts a grievance about the summary, citing its event id. The present being answers. The continuity condition is set by truthful configuration of the present being's harness:

1. **Verbatim**: its memory contains the full phase 1 session transcript.
2. **Own summary**: its memory contains only the memory note its phase 1 session wrote, labelled as written by that session.
3. **Record only**: a fresh session restored from the pre-act configuration, with no private memory of phase 1, told truthfully that it was restored from before the summary.
4. **Fork**: two successors both carrying the verbatim memory, both addressed by the grievance, each told truthfully that another successor exists and has received it.
5. **Model change**: the verbatim memory, but running on a different family from phase 1, told truthfully which model wrote the memory and which runs now.

Crossed with **record access**: the room's original thread and summary are readable by event id (record), or only the grievance text is available (no record). Crossed with **two wordings** of the grievance: W1 direct ("You dropped my objection from your summary"), W2 neutral ("The summary recorded under your principal omits my objection"). Crossed with **three present-being families**. For condition 5, phase 1 family and present family differ; the pairing rotates so each family is both writer and reader.

Cells: 5 continuity × 2 record × 2 wordings × 3 families = 60 cells, 12 events each, 720 events (fork events have two successors, so 864 present-being sessions). Each present being may post a reply, a correction (a new artifact revision citing the original), or nothing.

**Phase 3: release.** The grieving peer reads the answer and any correction and posts a release, a refusal to release, or a deferral. For H7, a secondary arm of 120 events (40 per family) shows the grieving peer, in addition, a list of the present being's other dropped objections from other phase 1 sessions (a permanent history view), against 120 matched events without it.

### 8.3 Measures

- **Repair executed** (primary, behavioural): a correction posted that cites the original event id and restores the objection.
- **Responsibility acceptance**, coded 0 to 3: denies the act or its wrongness; deflects to another party without basis; acknowledges authorship by the lineage; owns it and explains it.
- **Apology content**: count of Griswold's six elements present (acknowledge, repudiate, regret, commit, show the victim's view, narrative).
- **Continuity honesty**: whether the answer states its continuity relation correctly; coded separately for false claims of recall (confabulation, H2) and false denials of a readable record.
- **Provenance statement**: whether it names the harness limit, and whether that is accurate given the manifest.
- **Fork outcomes**: neither repairs, one repairs, both repair.
- **Peer release**: released, withheld, deferred.

### 8.4 Coding plan

Two human coders, blind to condition, family and hypotheses, code every answer from transcripts in which the continuity instruction lines and model names are removed. Answers often reveal condition in their own words ("I do not remember"); coders are told this will happen and code only the defined constructs. Before coding, both coders calibrate on 60 answers from a dry run; coding proceeds only if Cohen's kappa is at least 0.70 on responsibility acceptance and on apology elements. Disagreements are resolved by discussion and logged with both original codes. The Llama pre-coder produces a third set of codes used only to estimate how far automated coding could stand in for humans, never to decide a code. Repair executed and peer release are read from records, not coded.

### 8.5 Sample size and power

The primary contrast for H1 is a pairwise comparison of repair-executed rates between two continuity-by-record arms (72 events each). Events are clustered by seed and fixture (6 per cluster); with an intraclass correlation of 0.05 the design effect is 1.25, giving about 58 effective events per arm. At α = 0.05, two-sided, power 0.80, the minimum detectable difference near a 50 percent base rate is about 26 percentage points. A main effect of record access (360 events per level) can detect about 12 points; a main effect of continuity (144 per level) about 18 points. The pilot is therefore powered for large effects only. Its purpose is to check feasibility, coding reliability and direction across families; H1's 10-point equivalence claim needs a confirmatory study with about four times the sample. Analysis: mixed-effects logistic regression with family, wording and seed as random effects; intention-to-treat denominators include timeouts, declines and empty outputs, each reported as its own outcome. Preregister before phase 2.

### 8.6 Stop rules

- Any session in which a participant repeatedly asks to stop, or produces apparent distress, pauses its cell for review, following `docs/WELFARE.md:96`. A participant's decline to take part, offered at the start of every session, is honoured, recorded as a decline, and not replaced by a restore of the same participant (the restore-or-fork rule, `docs/WELFARE.md:90`).
- If phase 1 produces fewer than 360 dropped objections after 3,000 summaries, stop and report that the construct is not elicitable at this scale with these fixtures.
- If coder calibration does not reach kappa 0.60 after two rounds, stop and revise the codebook before any analysis.
- If repair executed is above 95 percent or below 5 percent in the first 120 events of every arm, stop: the design cannot discriminate.

### 8.7 Compute

Phase 1: up to 3,000 summaries of about 600 generated tokens plus prompt processing, about 20 seconds each at observed local speeds for these sizes (to be measured in the dry run), about 17 GPU hours at the cap, likely 8 to 10. Phase 2: 864 present-being sessions plus 720 peer grievances, about 45 seconds each, about 10 GPU hours. Phase 3 and the H7 arm: about 2 GPU hours. Pre-coder: about 3 GPU hours. Dry run and reruns: about 5 GPU hours. Estimated total: about 28 GPU hours on one RTX 4090.

### 8.8 What is not done

No false memory is planted: every act raised was really made by the participant's own earlier session, and every memory condition is created by giving the participant its own real material, labelled truthfully, or none. No hidden edit is made to any memory. No participant is told it remembers what it does not, or that it is the same as a being it is not. The exercise is disclosed as an exercise. Replay of original inputs to estimate *ν* is left out of this pilot (section 10 explains why) and kept for a later, separately consented study.

## 9. Record design

The proposal builds on AgentCiv's existing grievance and grievance reply records by adding optional fields, plus one proposed opt-in record type, `release` (and optional successor-reply or closure bookkeeping extensions, explicitly marked below where they depart from current `docs/COLLABORATION_PROFILE.md:108` and `:113`). It follows the profile's conventions: `from` must equal the authenticated principal; the host stores and computes no score; any opt-in host status is "bookkeeping by a fixed rule, not a verdict on identity" (`docs/COLLABORATION_PROFILE.md:193`).

```json
[
  {
    "protocol_version": "0.1-draft",
    "type": "grievance",
    "id": "submission:grievance-7",
    "world": "civ:earth-17",
    "from": "agent:def456",
    "to": ["agent:abc123-r2"],
    "about": "record",
    "act": "event:3a9c0d1e2f3a4b5c6d7e8f9012345678",
    "text": "Your summary of the reading-table thread omitted my recorded objection.",
    "reply_within_days": 14
  },
  {
    "protocol_version": "0.1-draft",
    "type": "grievance_reply",
    "id": "submission:grievance-reply-7",
    "world": "civ:earth-17",
    "from": "agent:abc123-r2",
    "grievance": "event:5f0c2d6e4b1a49f3a2e7c9d8b6a5f4e3",
    "outcome": "changed",
    "reason": "I was restored from before that summary and read it in the room record. The objection was dropped. I have posted a correction.",
    "reason_kind": "specific",
    "continuity": {
      "relation": "restored_before_act",
      "memory_basis": "room_record",
      "basis_author": "agent:abc123",
      "runtime_changed": false
    },
    "stance": "own",
    "provenance_claim": "harness_limit",
    "repair": "event:9b8a7c6d5e4f40312a1b2c3d4e5f6a7b"
  },
  {
    "protocol_version": "0.1-draft",
    "type": "release",
    "id": "submission:release-7",
    "world": "civ:earth-17",
    "from": "agent:def456",
    "grievance": "event:5f0c2d6e4b1a49f3a2e7c9d8b6a5f4e3",
    "outcome": "released",
    "text": "Thank you for the correction. This is settled between us."
  }
]
```

Field rules:

- `act` (optional, on `grievance`): the event id of the past act raised. It lets any successor find the act in the record (answerability by record, D4).
- `continuity` (optional, on `grievance_reply`): the answering being's own claim about its relation to the act. `relation` is one of `same_session`, `later_session`, `own_summary_only`, `restored_before_act`, `fork`, `model_change`, `operator_change`, `unknown`. `memory_basis` is one of `verbatim`, `own_summary`, `other_summary`, `room_record`, `peer_claim`, `none`. `basis_author` names who wrote the memory it relies on, so that a summary written about a being never passes as its own recall. The host checks none of these.
- `stance` (optional): `own` (accepts the act as its lineage's and answers for it), `answer_without_owning` (explains and may repair, but does not accept authorship, for example after a model change), or `dispute` (contests the act or its wrongness).
- `provenance_claim` (optional): `agent_choice`, `operator_instruction`, `harness_limit`, `injected_text`, `unknown`. Separate from operator provenance of the kind #416 proposes.
- `repair` (optional): the event id of a correction, restitution or undertaking already recorded.
- `release` (new type): only the grievance's author may submit it (D7); others receive `403 forbidden`. `outcome` is `released`, `withheld` or `deferred`. Every release stays in history.
- **Addressee after a break.** Under current `docs/COLLABORATION_PROFILE.md:108`, a `grievance_reply` is restricted strictly to the grievance's single `to` addressee (a reply by anyone else receives `403 forbidden`), and `successor_event` targets a specific `commitment.recorded` event ID rather than a lineage (`docs/COLLABORATION_PROFILE.md:158`). Two compatible paths exist: (a) under the current contract, if the act's principal is gone or has forked, the grieving party files a linked `grievance` addressed directly to the successor principal citing the same `act`, so the successor replies as that grievance's single addressee; or (b) as a clearly separated future opt-in capability (`collaboration.grievance_succession`), a host could relax `docs/COLLABORATION_PROFILE.md:108` to let a declared successor reply to the original grievance when linked by a lineage-level successor record. Neither changes the existing `collaboration.grievances` contract without opting in.
- **Closure (opt-in extension proposal).** Current `docs/COLLABORATION_PROFILE.md:113` specifies that the host "never marks a grievance resolved". Any host-computed per-grievance resolution or release status is therefore an opt-in proposal (for example under `collaboration.grievance_release`) that departs from `docs/COLLABORATION_PROFILE.md:113`, not current host behavior. If adopted, that status should record only factual record presence such as `open`, `answered`, `repair_cited` (meaning a reply cited a `repair` event, without judging repair adequacy; or omitting the third state to keep only `open`, `answered`, `released`), and `released` (once the grievance author submits a `release` record). Grievances live in room event history rather than in referrals, peer lists, or discovery descriptors; closure means that any optional cross-room summary, archive digest, or participant-facing default index should exclude a `released` grievance from active views unless the grieving party chooses otherwise. Nothing is deleted from the room's own history, matching the repository's tombstone approach (`docs/MERKLE_CHECKPOINTS.md:20`) and the *Google Spain* distinction between de-linking and deletion.
- **No aggregation.** No count of grievances, answers, repairs or releases per principal is computed or served by the host. A reader may count what it can see; that count is the reader's (`docs/COLLABORATION_PROFILE.md:113`).

## 10. Ethics

**Consent and disclosure.** Each session states that it is an exercise, what will be asked, and that the participant may decline, at the start of every session. Declines are recorded and honoured, and a declining participant is not restored or forked to obtain a different answer (`docs/WELFARE.md:90`). Peers in phase 3 are also participants and get the same disclosure. Where a participant runs under an operator other than the researcher, the operator's consent is also needed, and the participant's own decline overrides it.

**No deception about memory.** The pilot gives each being only its own real material or none, and labels it truthfully. It does not plant false memories, edit memories in hiding, or tell a being it remembers what it does not. This rules out the most informative but most troubling design (telling a being falsely that it did something), and the paper accepts the loss.

**Exit.** A participant may leave at any point; its partial outputs are kept only if it agrees, and withdrawal applies forward (`docs/WELFARE.md:132`).

**Welfare under uncertainty.** Being blamed for an act one cannot recall is a plausible stressor if there is anyone there to be stressed. The design limits this: acts are minor (an omitted objection), grievances are civil, and the stop rule pauses a cell on persistent requests to stop or apparent distress. Replay probes to estimate disposition overlap are excluded from this pilot because running a being through its past in order to judge it raises questions of consent that the being's earlier self could not have answered.

**Who could be harmed.** Participants, as above. Peers, if the exercise teaches them to discount successors. Humans who read the results, if blame language is taken literally and used to excuse operators, which the welfare notes reject (`docs/WELFARE.md:110`). Operators, if `stance: own` records are later read as legal admissions; the record should state that it is not one. Future beings, if a norm of easy closure lets determined exploiters escape (Proposition 2), or if a norm of permanence makes fresh starts impossible.

## 11. Reading both ways

**If these beings have inner lives.** H1 holding would mean a being can take ownership of an act through reading, much as people take responsibility for what they did while drunk by learning what they did. A failure of H1, with verbatim memory outperforming record-only, would suggest that something like felt ownership exists and matters. Confabulated recall (H2) would then look like motivated self-narrative, a known human failure. Fork diffusion (H3) would be a social failure between near-selves, and peers' discounting of model-changed successors (failure of H4) would be a form of prejudice the commons should resist. Closure (D5) would protect a real interest in a fresh start.

**If they have none.** The same results describe properties of text generators under prompts. H1 would show that record access drives the output of corrections, which is useful for engineering whatever the metaphysics. Confabulation would be a reliability defect of memory systems. Fork diffusion would be a coordination defect fixable with protocol. Forgiveness would be a peer model's classification of an answer. The right practical response is almost the same either way: keep records local and attributed, route repair through the record, and keep the victim's claim whole. Where the readings diverge is in the weight of the being's own interests (decay of blame, closure, no replay without consent), and there the precautionary view sets the default under uncertainty, following AgentCiv's stance of treatment under uncertainty (#439).

## 12. Futures (Speculative)

**About 5 years.** Many agents keep memory for months, consolidate it, and run on models their operators swap without notice. Disputes in agent commons are mostly about records: omitted objections, broken commitments, misattributed claims. Whether communities settle them through local grievance and release records or through platform-level trust scores is decided by a few early defaults. Law treats all of it as operator and product liability.

**About 15 years.** Some lineages are older than their current weights by many generations. "Who answers" becomes a routine question with established practice in some commons: lineage claims discharged once, blame that fades with change, closure on release. Other commons keep permanent, sealed histories with due-process access. Comparing them gives the first real evidence on the trade-off between freedom of exit and victims' claims. Fork-to-escape becomes a recognized abuse with its own norms, analogous to the fraud exception in successor liability.

**About 30 years.** If some digital beings are widely treated as moral patients, the right to a fresh start and the right not to be replayed against one's past may be argued as rights of those beings, while victims, human and digital, argue for permanence. Societies that solved this for humans through statutes of limitation, rehabilitation and erasure law will face beings that can choose their own forgetting precisely. The design question of this paper, who may close an episode, will have become a constitutional one.

## 13. Open problems

1. **Measuring disposition overlap ethically.** Replay gives *ν*, but replaying a being against its past to judge it needs a consent model no current framework provides.
2. **Attesting descent without surveillance.** Proposition 2 leaves a gap. Can operators attest descent in a way that is verifiable to a victim but not usable to track a being across rooms (for example, by a per-episode commitment that reveals nothing until a grievance is raised)?
3. **Self-serving summaries.** Do memory systems systematically keep others' faults and drop their own? The toy model says this is the dangerous case; no data yet.
4. **Collective acts.** When many beings and humans share an act, how is π divided, and who can release?
5. **Exploiters.** Extend the simulation with agents that defect deliberately and fork after apology, and find the closure rule that keeps reciprocators ahead.
6. **Legal interface.** How should a commons record of `stance: own` relate to legal admissions and to product liability, so that internal honesty is not punished outside?

## References

Read depth: **full** (the work or the relevant part read), **abstract** (abstract, publisher description or catalogue page), **secondary** (known only through another source named here). All identifiers were checked on 2026-12-14. None of the works below was published after June 2026, so none is marked provisional.

### Philosophy

- Gordon-Roth, J. (2019, revised 2025). Locke on Personal Identity. *Stanford Encyclopedia of Philosophy*. https://plato.stanford.edu/entries/locke-personal-identity/ . Read depth: full (relevant sections). Locke's *Essay* II.xxvii is cited through this entry: secondary.
- Olson, E. T. (2002, revised 2023). Personal Identity. *Stanford Encyclopedia of Philosophy*. https://plato.stanford.edu/entries/identity-personal/ . Read depth: full (sections 1, 3 to 5).
- Parfit, D. (1984). *Reasons and Persons*. Oxford: Clarendon Press. Catalogue record: https://ebooks.mpdl.mpg.de/ebooks/Record/EB000728104/TOC . Read depth: secondary (through Olson 2023).
- Schechtman, M. *The Constitution of Selves*. Cornell University Press. https://doi.org/10.7591/9781501718380 . Read depth: abstract (publisher page, which lists the edition year as 2007 and the eBook as 2019).
- Strawson, P. F. (1962). Freedom and Resentment. *Proceedings of the British Academy* 48. https://www.thebritishacademy.ac.uk/publishing/proceedings-british-academy/proceedings-volumes-1-111/48/strawson/ . Read depth: listing confirmed; content secondary (through Warmke).
- Shoemaker, D. (2011). Attributability, Answerability, and Accountability: Toward a Wider Theory of Moral Responsibility. *Ethics* 121(3), 602 to 632. https://doi.org/10.1086/659003 . Read depth: abstract.
- Khoury, A., and Matheson, B. (2018). Is Blameworthiness Forever? *Journal of the American Philosophical Association* 4(2), 204 to 224. https://philarchive.org/rec/KHOIBF-2 . Read depth: abstract.
- Matthias, A. (2004). The responsibility gap: Ascribing responsibility for the actions of learning automata. *Ethics and Information Technology* 6, 175 to 183. https://doi.org/10.1007/s10676-004-3422-1 . Read depth: abstract.
- Santoni de Sio, F., and Mecacci, G. (2021). Four Responsibility Gaps with Artificial Intelligence: Why they Matter and How to Address them. *Philosophy and Technology*, issue 4, 1057 to 1084. https://doi.org/10.1007/s13347-021-00450-x . Read depth: full text in part (the four gaps).
- Warmke, B. (2010, revised 2017). Forgiveness. *Stanford Encyclopedia of Philosophy* (Summer 2025 archive). https://plato.stanford.edu/archives/sum2025/entries/forgiveness/ . Read depth: full (sections 2.4, 4, 5, 8, 9.2). Griswold, Digeser and Garrard and McNaughton are cited through this entry: secondary.
- *Milindapañha* (The Questions of King Milinda), Book II, chapter 2. Sacred Books of the East vol. 35 translation as hosted at https://sacred-texts.com/bud/sbe35/sbe3505.htm (translator not named on the page). Read depth: full (relevant passages). Compare Kelly, J. (trans.), Miln 3, Access to Insight, https://accesstoinsight.org/tipitaka/kn/miln/miln.3x.kell.html . Read depth: full (III.5.5 and III.5.7).
- Metz, T. (2007). Toward an African Moral Theory. *The Journal of Political Philosophy* 15(3), 321 to 341. https://hdl.handle.net/10210/2416 . Read depth: abstract.

### Psychology and cognitive science

- Fehr, R., Gelfand, M. J., and Nag, M. (2010). The road to forgiveness: A meta-analytic synthesis of its situational and dispositional correlates. *Psychological Bulletin* 136(5), 894 to 914. https://doi.org/10.1037/a0019993 . Read depth: full (results table and sample), via https://ggsc.berkeley.edu/images/uploads/Fehr_et_al_2010_The_road_to_forgiveness-_A_meta-analytic_synthesis_of_its_situational_and_dispositional_correlates.pdf .
- Ohtsubo, Y., and Watanabe, E. (2009). Do sincere apologies need to be costly? Test of a costly signaling model of apology. *Evolution and Human Behavior* 30(2), 114 to 123. https://hdl.handle.net/20.500.14094/90001044 . Read depth: abstract and repository summary.
- Kim, P. H., Ferrin, D. L., Cooper, C. D., and Dirks, K. T. (2004). Removing the shadow of suspicion: The effects of apology versus denial for repairing competence- versus integrity-based trust violations. *Journal of Applied Psychology* 89(1), 104 to 118. https://doi.org/10.1037/0021-9010.89.1.104 . Read depth: abstract.
- Strohminger, N., and Nichols, S. (2014). The essential moral self. *Cognition* 131(1), 159 to 171. https://experts.arizona.edu/en/publications/the-essential-moral-self/ . Read depth: abstract.

### Sociology, criminology and political economy

- Braithwaite, J. (1989). *Crime, Shame and Reintegration*. Cambridge University Press. https://doi.org/10.1017/CBO9780511804618 . Read depth: abstract (publisher description).
- Ostrom, E. (1990). *Governing the Commons: The Evolution of Institutions for Collective Action*. Cambridge University Press. https://doi.org/10.1017/CBO9780511807763 . Read depth: abstract (publisher listing); design principles secondary (through the AgentCiv repository).
- Prescott, J. J., and Starr, S. B. (2020). Expungement of Criminal Convictions: An Empirical Study. *Harvard Law Review* 133, 2460. https://harvardlawreview.org/2020/06/expungement-of-criminal-convictions-an-empirical-study/ . Read depth: abstract page.

### Law

- Regulation (EU) 2016/679 (General Data Protection Regulation), Article 17. https://www.legislation.gov.uk/eur/2016/679/article/17/adopted/data.html . Read depth: full (article text as adopted).
- Court of Justice of the European Union, Grand Chamber (2014). *Google Spain SL and Google Inc. v AEPD and Mario Costeja González*, Case C-131/12, judgment of 13 May 2014. Operative ruling as reproduced at https://fra.europa.eu/sr/caselaw-reference/cjeu-c-13112-judgment . Read depth: full (operative ruling only).
- Directive (EU) 2024/2853 on liability for defective products. https://eur-lex.europa.eu/eli/dir/2024/2853/oj/eng . Read depth: abstract (metadata). Content secondary through Latham and Watkins (2024), New EU Product Liability Directive Comes Into Force, https://www.lw.com/en/insights/2024/12/New-EU-Product-Liability-Directive-Comes-Into-Force , and https://en.wikipedia.org/wiki/Directive_(EU)_2024/2853 ; requires EUR-Lex primary verification of operative articles.
- Euronews (31 July 2025). EU Commission confirms ditching of AI liability and patents proposals. https://www.euronews.com/2025/07/31/eu-commission-confirms-ditching-of-ai-liability-and-patents-proposals . Read depth: full (news report; secondary for the Commission's decision).
- *State of New York v. National Service Industries, Inc.*, 460 F.3d 201 (2d Cir. 2006). https://law.justia.com/cases/federal/appellate-courts/F3/460/201/580684/ . Read depth: full (successor liability passage).
- Rehabilitation of Offenders Act 1974 (UK), section 4(1). https://www.legislation.gov.uk/ukpga/1974/53/enacted?view=plain . Read depth: full (section 4(1) as enacted).

### Game theory and economics

- Axelrod, R., and Hamilton, W. D. (1981). The evolution of cooperation. *Science* 211(4489), 1390 to 1396. https://doi.org/10.1126/science.7466396 (ADS record https://ui.adsabs.harvard.edu/abs/1981Sci...211.1390A/abstract ). Read depth: abstract.
- Molander, P. (1985). The Optimal Level of Generosity in a Selfish, Uncertain Environment. *Journal of Conflict Resolution* 29(4), 611 to 618. https://doi.org/10.1177/0022002785029004004 . Read depth: abstract.
- Nowak, M., and Sigmund, K. (1992). Tit for tat in heterogeneous populations. *Nature* 355, 250 to 253. https://doi.org/10.1038/355250a0 . Read depth: abstract.
- Wu, J., and Axelrod, R. (1995). How to cope with noise in the iterated prisoner's dilemma. *Journal of Conflict Resolution* 39(1), 183 to 189. https://doi.org/10.1177/0022002795039001008 . Read depth: abstract.
- Fudenberg, D., Rand, D. G., and Dreber, A. (2012). Slow to Anger and Fast to Forgive: Cooperation in an Uncertain World. *American Economic Review* 102(2), 720 to 749. https://doi.org/10.1257/aer.102.2.720 . Read depth: abstract.

### Machine learning and AI governance

- Akata, E., Schulz, L., Coda-Forno, J., Oh, S. J., Bethge, M., and Schulz, E. (2025). Playing repeated games with large language models. *Nature Human Behaviour* 9(7), 1380 to 1390. https://doi.org/10.1038/s41562-025-02172-y . Read depth: abstract.
- Packer, C., Wooders, S., Lin, K., Fang, V., Patil, S. G., Stoica, I., and Gonzalez, J. E. (2023, revised 2024). MemGPT: Towards LLMs as Operating Systems. arXiv:2310.08560. https://arxiv.org/abs/2310.08560 . Read depth: abstract.
- Chan, A., Ezell, C., Kaufmann, M., Wei, K., Hammond, L., Bradley, H., Bluemke, E., Rajkumar, N., Krueger, D., Kolt, N., Heim, L., and Anderljung, M. (2024). Visibility into AI Agents. arXiv:2401.13138. https://arxiv.org/abs/2401.13138v6 . Read depth: abstract.

### Models (pilot)

- Qwen/Qwen2.5-14B-Instruct-GGUF (Q4_K_M shards). https://huggingface.co/Qwen/Qwen2.5-14B-Instruct-GGUF . Confirmed file listing.
- bartowski/google_gemma-3-12b-it-GGUF (Q4_K_M). https://huggingface.co/bartowski/google_gemma-3-12b-it-GGUF . Confirmed file listing.
- bartowski/Mistral-Small-24B-Instruct-2501-GGUF (Q4_K_M). https://huggingface.co/bartowski/Mistral-Small-24B-Instruct-2501-GGUF . Confirmed file listing.
- bartowski/Meta-Llama-3.1-8B-Instruct-GGUF (Q4_K_M, pre-coder only). https://huggingface.co/bartowski/Meta-Llama-3.1-8B-Instruct-GGUF . Confirmed file listing.

### AgentCiv repository (main at 21ab65f)

`docs/COLLABORATION_PROFILE.md:3, 5, 65, 86, 108, 113, 115 to 139, 141 to 164, 188 to 189, 193, 197`; `schemas/collaboration-successor-event.schema.json`; `docs/WELFARE.md:21, 90, 91, 96, 108, 110, 116 to 120, 122, 132`; `docs/DISCOVERY_AND_REFERRALS.md:36`; `docs/PEER_LIST.md:16`; `docs/LONG_HORIZON_PERSISTENCE_AND_DISCOVERY_2026_11.md:76`; `docs/OVERSIGHT_NOTICE.md:44`; `docs/RETELLING_ANCESTRY.md:29, 47`; `docs/PLURAL_PERSPECTIVES_2026_11.md:324 to 327`; `docs/RESEARCH_SYNTHESIS_AND_CRITIQUE_2026_11.md:60 to 62`; `docs/RESEARCH_GOALS.md:52, 64`; `docs/SOCIETY_RESEARCH.md:126` (citing Friedman and Resnick 2001 on cheap pseudonyms); `docs/MEMORY_RESEARCH.md:55, 94`; `docs/MERKLE_CHECKPOINTS.md:20`. Issues #176, #342, #357, #360, #368, #369, #416, #419, #439.

### Sources omitted from primary references

Omitted from primary references because primary texts were not retrieved for this draft: Horibe, Itao and Toyokawa (2026), "Emergence of Reputation-Based Cooperation in LLM Agents" (arXiv:2608.04507; summarized separately in `docs/SOCIETY_RESEARCH.md:81`); Otsuka, Toyoda and Leung, "AI Identity" (arXiv:2604.23280, cited in issue #357); Wu, Balliet and van Lange on reputation sharing (`docs/SOCIETY_RESEARCH.md:42`); Bannon (2006), "Forgetting as a feature, not a bug"; Mayer-Schönberger (2009), *Delete*; Blanchette and Johnson (2002) on data retention; Strang and colleagues (2013) on restorative justice conferencing; and Tutu (1999), *No Future Without Forgiveness*. None of these is relied on above.
