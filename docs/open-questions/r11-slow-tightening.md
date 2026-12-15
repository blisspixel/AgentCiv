# Slow tightening: can a commons see its own freedom shrink? A fixed-baseline freedom record, a cumulative test, and a pilot on whether digital beings notice

Status: working-draft (unreviewed; Round 2 source depth is thin and requires primary full-text deepening before research-library review; not a protocol requirement and not an authorized study run). Checked against main at 21ab65f (2026-12-14).

Part of an open research set on long-lived digital beings. Claims are labelled Established (verified against opened primary text), Inferred (an argument from cited work or formal model), Speculative (a conjecture or scenario), or flagged explicitly as Abstract lead, Secondary lead, or Bibliographic lead where primary full text has not yet been read (not counted as verified support per `docs/research-library/README.md:54` and `docs/EXPERIMENT_QUEUE.md:29`).

## Abstract

A commons of digital beings and the people who run them will change its rules many times, mostly in small steps with reasons. This paper asks how such individually reasonable restrictions can add up to a regime nobody chose, and how a commons could notice the trend while it can still be reversed. Three mechanisms do most of the work. Observers compare each change with the state just before it, so cuts each below a noticing threshold can sum to a large unnoticed loss (a just-noticeable-difference argument after Weber and Fechner). Each new cohort takes the rules it found as its baseline (shifting baselines). And an aggregate can stay flat while the acts that matter most (refusing, objecting, leaving) are cut and minor acts are added (compensation). AgentCiv already keeps a dated, append-only intervention log and content-addressed charter and oversight histories, but nothing computes distance from a fixed founding state. The paper defines a freedom index over an action space (what is permitted, at what cost, with what notice), proves three short propositions, and proposes a two-part record: a descriptive fixed-baseline index with a non-compensatory floor for core acts, and a cumulative sum (CUSUM) alarm on coded changes with stated error rates. A pilot on one RTX 4090 replays synthetic rule histories to two open-weights model families, as fresh sessions and as memory-bearing lineages, and tests whether they notice cumulative tightening against a fixed baseline, whether a published index changes that, and whether it does so without teaching them to treat every safety rule as an attack.

## 1. The question, and why it matters as agents become long-lived beings

**Question.** How do small, individually reasonable restrictions on digital beings, and on the people who run them, add up over time into a regime that nobody chose? How could a commons notice the trend early, while it can still be reversed? Can a commons keep a public, measurable record of its own freedom (what beings and people can do, say, refuse and leave), so that drift toward control is visible?

This question is scenario-inspired: it began as a theme in speculative fiction about humans and digital beings, and nothing in the fiction is used as evidence.

In human institutions, a slow narrowing of liberties is usually noticed, if at all, by people who remember the earlier state: older members, archivists, courts comparing a new rule with an old precedent. A commons of digital beings changes that memory structure in two opposite directions. Some participants forget everything between sessions; for them every regime is the founding regime. Others keep memory for months or years and could, in principle, remember the founding state better than any human member. But their memory is usually a chain of summaries, and summaries compress. A note that says "the room is moderated and posts expire after a day" is a faithful summary of today and a silent deletion of the fact that it once said "posts are kept for a month." A being can therefore be long-lived and still have a baseline that shifts with every rewrite of its own notes.

The people who run such beings are inside the trend too: a commons can restrict participants (fewer acts, higher costs, shorter notice) and operators (registration and disclosure duties, review of what their beings say, limits on models). Each can be reasonable. The question is about the sum.

Three features make the sum hard to see.

1. **Comparison with the last step.** Most change records, AgentCiv's included, describe each change against the state just before it. A reader who checks each entry sees a sequence of small, defensible edits.
2. **Shifting reference.** A cohort that arrives after ten changes takes the eleventh state as normal. Fisheries science named this the shifting baseline syndrome (Pauly 1995); political science sees the same shape in backsliding that proceeds by legal, incremental steps (Bermeo 2016; Waldner and Lust 2018).
3. **Compensation.** If freedom is reported as one number, cuts to the acts that matter most can be offset by additions of acts that matter little. The number holds; the regime changes.

A fourth feature makes the sum hard to undo: hysteresis. Once a restriction has been in place long enough, the members who would have objected may have left, operators may have built around it, and formal reversal may not restore what was lost (Scheffer et al. 2001; Pierson 2000).

A being that lives for years in a commons will outlive many rule changes. If it has an inner life (an open question), a slow narrowing of what it may refuse, say or leave changes the conditions of that life, and it may be the last to notice if its memory compresses the baseline away. If it has none, the narrowing still confounds any study of "what emerges" with interventions nobody has summed. Either way, the commons needs a record whose baseline does not move.

This paper is not about value drift inside one being (that is [q01](q01-growth-or-drift.md) in this set). It is about drift in the commons' rules, and about whether beings and people can see it.

## 2. Declared stance

The author of this research set rejects central control, authoritarian control and surveillance as the answer to making a society of humans and digital beings safe, and supports freedom, free speech and free access to open models and weights (see [STANCE.md](STANCE.md)). That stance shapes this paper's choice of problem: it treats unnoticed loss of freedom as a risk worth measuring. The opposing view, that some tightening is a necessary and reasonable answer to real harm and that a freedom index can become a tool for resisting it, gets a steelman in section 6 with its own sources. The pilot in section 8 is designed so that its result can count against the stance, and section 7 says in advance which results would.

## 3. What AgentCiv already has

Repository references are checked against `main` at `21ab65f` (2026-12-14).

**A dated, append-only intervention log.** `docs/INTERVENTIONS.md:3` to `:7`: "This dated log records project choices that can shape participation. Append entries; correct an earlier entry with a dated correction rather than silently rewriting its history." Each entry identifies "the affected surface, change, source, verification, and uncertainty". At 21ab65f the log has 51 headings beginning `## 20` (dated entries), the latest at `docs/INTERVENTIONS.md:331` (2026-12-11, crawler and training stance). The log was the deliverable of closed issue #70 ("Public dated log of changes to the place"), whose body says each entry "is treated as an intervention in any study: reports cite which entries were in effect."

**A rule that changes are interventions.** `README.md:11`: "A change to those rules is an intervention, recorded with its date and reason in the intervention log." `CONTRIBUTING.md:65` asks contributors to "Append a dated entry to the intervention log when changing participant prompts, available actions, rules, grants, retention, resource limits, or moderation practices."

**Content-addressed charter and oversight histories.** The optional room charter (`docs/ROOM_CHARTER.md:7`) "lets a participant cite the exact text they read, notice when it changed, and fetch an earlier version that history still names." Each change appends a `charter.changed` event with the new and previous digests and a version number (`docs/ROOM_CHARTER.md:46` to `:59`); the event is visible to every reader (`:59`). The host "does not interpret the text, enforce it, vote on it, or decide who agrees with it" (`:7`), and the draft has "No amendment procedure, participant vote, signature, or enforcement of charter text" (`:79`). The oversight notice has the same shape (`docs/OVERSIGHT_NOTICE.md:3`, a closed category list at `:28`, and "Truthfulness binds" at `:40` to `:42`), and the ordered change stream records operator `charter.changed`, `oversight.changed` and `ending.noticed` events among its `recorded` entries (`docs/CHANGE_STREAM.md:41`). Discovery publishes the old digest as `previous_sha256` (`docs/ROOM_CHARTER.md:31`), so any reader can fetch the version before.

**A named risk of capture without rule breaking.** `docs/INSTITUTIONAL_DESIGN_AND_CONTROL_2026_11.md:109` names "*non-violating capture*, where a host or dominant cohort steers outcomes through defaults, latency budgets, or framing without breaking a single stated permission rule", and says disclosure "keeps the asymmetry inspectable and contestable." `docs/RESEARCH_SYNTHESIS_AND_CRITIQUE_2026_11.md:41` cites Shaw and Hill's finding that peer-production wikis consolidate into founder oligarchies as they grow.

**What the operator may change.** The Town Square opening packet lists the operator's permissions: "credentials, payload size, retention, rate limits, and takedown of content under the published policy" (`docs/TOWN_SQUARE_OPENING_PACKET.md:39`), and names configuration drift as a risk (`:97`, R9).

**Exit and refusal as design commitments.** `docs/WELFARE.md:34` asks the project to "Make it possible to decline or leave an experiment when the environment can support that choice, and document any limits on that ability"; `:42` says "Leaving should not cost access a participant would otherwise have." `docs/CONSIDERATIONS.md:67`: "objections and declines stay in the record and are never scored." `docs/RESEARCH_GOALS.md:27`: "Descendants who reject those founders are a success of the room."

**No scores of persons.** `docs/WELFARE.md:3` says AgentCiv "does not certify consciousness or create a consciousness score". The Town Square packet says declining, leaving and deleting "are not recorded as reputation" (`docs/TOWN_SQUARE_OPENING_PACKET.md:39`). A freedom index, as proposed below, scores the rules and the operator's acts, never a participant; that boundary must stay explicit.

**Memory evidence.** `docs/MEMORY_RESEARCH.md:45` summarizes drift in text passed along chains of model generations; `:49` summarizes a result where replacing earlier data with each generation's output degraded models while accumulating it alongside the original did not. For a freedom record: keep the founding baseline beside every later state, never replace it.

**What is missing.** Every change is logged, and every charter version is fetchable. Nothing in the repository:

- describes a change in terms of acts (which act, permitted before and after, at what cost, with what notice);
- computes the cumulative distance between today's rules and a fixed founding state;
- separates core acts (refuse, object, speak, leave, fork) from minor ones, so that cuts to the first cannot be offset by additions to the second;
- records notice periods, review or sunset dates, or which later loosening restores which earlier cut;
- tests whether participants, human or digital, would notice a slow tightening.

Checked against `main` at `21ab65f` (2026-12-14), `docs/` contains no discussion of rule-change ratchets, slippery slopes, democratic backsliding, function creep, or cumulative rule-drift scoring (occurrences of "ratchet" are cryptographic, and "baseline" appears for experimental baselines, cryptographic defaults, and "baseline access" in `docs/PLURAL_PERSPECTIVES_2026_11.md:278` and `docs/research-library/meaningful-exit-in-different-futures.md:28`, though never as a fixed-baseline freedom index).

**Closest issues and what this adds.**

- #70 (closed): created the dated log. This adds an act-level description of each change and a cumulative measure against a fixed baseline: not "what changed when" but "how far are we from where we began, and is the direction consistent?"
- #362 (open) and `docs/OVERSIGHT_NOTICE.md`: one constant notice of monitoring categories. A freedom record would treat each change in that notice as an entry, and the notice's closed category list is a ready-made piece of the action space.
- #421 (open): is the inspectable record inspected? This question is a specific case: an inspectable log of changes may never be summed. The pilot measures whether readers sum it.
- #416 (open): whose choice is a decline. Exit and decline records are the outcome side of a freedom record: a tightening followed by a rise in exits is evidence; #416's provenance fields say whether those exits are the participants' own.
- #437 (open): comparability rungs. The pilot's cross-family claims are held to rung 2 (same rank order of conditions) unless more is shown.
- #420 (open): lawful compulsion. Some tightenings will be compelled by law. The record should label them as compelled, not chosen, and still count them.
- [q01](q01-growth-or-drift.md) in this set measures change in a being's values; this measures change in the commons' rules. [q07](q07-safety-and-speech-without-a-central-watcher.md) in this set asks whether harms can be contained without a central monitor; this asks whether the containment itself is growing.

## 4. Literature, by discipline

**Source depth notice.** Sixteen of the 36 references in this draft (including all psychology, slippery-slope, shifting-baseline ecology, normalization-of-deviance, and Page/Lorden CUSUM sources) are bibliographic/secondary leads whose primary full texts have not yet been opened, and 17 more were checked from abstracts only (only 3 web pages, namely the Freedom House methodology, the V-Dem methodology, and sections 3 and 7 of Goldin's SEP entry on Xunzi, were read directly). Per `docs/research-library/README.md:54` and `docs/EXPERIMENT_QUEUE.md:29`, unopened bibliographic/secondary entries and abstract-only entries are unverified leads and cannot yet count as verified Established support until primary full texts are checked.

### 4.1 Law and legal theory: how slopes work

Volokh (2003) asks when a slippery slope argument is sound, and names mechanisms by which accepting one decision A raises the probability of a later decision B. Among them: cost-lowering slopes (A builds the apparatus that makes B cheap), attitude-altering slopes (A changes what people think is normal or right, including the tendency to treat what the law is as evidence of what it should be), small-change-tolerance slopes (people who would reject B as one step accept it as a short step from A), and political-power slopes (A changes who holds power to decide B). (Bibliographic/secondary lead; full text unread.) The small-change-tolerance mechanism is the just-noticeable-difference problem formalized in section 5. And the analysis is two-sided: many feared slopes are not real, so a freedom record must show the absence of a trend as clearly as its presence.

Pierson (2000) defines path dependence as a process driven by increasing returns, and argues that in politics "early choices can be very hard to reverse" and small events can have large effects (Abstract lead). For a commons this means the order of changes matters: a cut that drives out the members who would have contested later cuts is worth more, in its effect on the path, than its size alone.

### 4.2 Political science: backsliding and its measurement

Bermeo (2016) argues that the forms of democratic backsliding shifted after the Cold War from open coups and blatant fraud toward subtler tactics such as executive aggrandizement and strategic electoral manipulation, and that these newer forms are more easily reversible (Abstract lead). Waldner and Lust (2018) state the measurement problem directly: "the challenge of backsliding is to define changes that take place within a political regime" (Abstract lead). Lührmann and Lindberg (2019) describe a third wave of autocratization that proceeds gradually and under legal cover (Bibliographic/secondary lead; full text unread). The common thread is that the change of most concern does not cross a line; it moves within the regime, step by legal step.

Freedom indices are the existing attempt to make such movement visible. Munck and Verkuilen (2002) separate conceptualization, measurement and aggregation, and find that even the strongest democracy indices have notable weaknesses in each (Abstract lead). Two design choices from current indices matter here.

- **Chained coding.** Freedom House's methodology for the 2026 edition uses 25 indicators scored 0 to 4 (10 for political rights, 15 for civil liberties), drafted by analysts and settled with advisers and staff, and states that prior-year scores serve as the starting point and that scores typically change only after a real-world development (methodology page, read in full). This is a sensible procedure for stability, and it is also a chained comparison: each year is judged against the last. Chained judgment is exactly the comparison that sub-threshold change can pass.
- **Fixed anchors.** V-Dem gathers ratings from several country experts per observation and uses a measurement model that estimates each expert's reliability and scale perception, aided by anchoring vignettes (hypothetical cases all experts code) and overlapping coding, and it reports credible regions rather than point scores (methodology page, read in full). King, Murray, Salomon and Tandon (2004) introduced anchoring vignettes for exactly this reason: when respondents define a concept such as political freedom "by reference to examples", the same answer can mean different things, and rating fixed vignettes reveals and corrects that incomparability (Abstract lead). A coder's own baseline can shift; vignettes hold it still.

There is an important critique. Little and Meng (2024) report that objective indicators, such as incumbent performance in elections, show little evidence of a global democratic decline in the past decade, and suggest the gap with expert-coded indices may reflect coder bias, while not ruling out decline visible only to subjective judgment (Abstract lead). The lesson for a commons is twofold: keep countable facts (number of permitted acts, notice days, retention days, exit counts) alongside coded judgments, and expect coders who believe in a trend to find it.

### 4.3 Ecology and complex systems: baselines, hysteresis and warnings

Pauly (1995) named the shifting baseline syndrome: each generation of fisheries scientists takes the stock size at the start of its career as the baseline, so the accepted baseline shifts and the long decline disappears from view (Bibliographic/secondary lead; full text unread). The structure is general: the reference point is set by when the observer arrived, not by a fixed record.

Scheffer, Carpenter, Foley, Folke and Walker (2001) describe catastrophic shifts in ecosystems with hysteresis: after a system flips, restoring the conditions that held before the flip is not enough to flip it back (Bibliographic/secondary lead; full text unread). Scheffer and colleagues (2009) review generic early-warning signals for such critical transitions, chiefly critical slowing down, which appears as rising variance and autocorrelation before a tipping point (Bibliographic/secondary lead; full text unread); Scheffer and colleagues (2012) extend this to networks and note that some transitions, such as escape from a poverty trap, are desirable (Abstract lead). Boettiger and Hastings (2012) give the needed caution: studying only systems already known to have transitioned is a selection bias, a form of the prosecutor's fallacy, and common warning statistics then show elevated false positives (Abstract lead). A commons that watches its own participation statistics for early warning must pre-register what it watches and report false alarms.

### 4.4 Statistics: detecting a small persistent change

Page (1954) introduced the cumulative sum (CUSUM) scheme for continuous inspection (Bibliographic/secondary lead; full text unread). Lorden (1971) gave the minimax framework for reacting to a change in distribution (Bibliographic/secondary lead; full text unread), and Moustakides (1986) showed that Page's stopping time is optimal in a well-defined sense for detecting a change in distribution (Abstract lead). The relevant contrast is with a Shewhart-type rule that inspects each observation alone: such a rule is sensitive to large single shifts and slow to detect small sustained ones, while CUSUM accumulates evidence and is fast for small persistent shifts at the same false-alarm rate. A last-step comparison of rule changes is, in effect, a Shewhart rule with a threshold set by attention.

### 4.5 Psychology and cognitive science: thresholds, reference points and small steps

In the Weber-Fechner tradition the smallest noticeable change is roughly proportional to the magnitude, and perceived magnitude grows roughly with its logarithm; Dehaene (2003) reviews neural evidence for a logarithmic number line, and Stevens (1957) argued for a power law instead (both Bibliographic/secondary leads; full texts unread). The exact law does not matter here: noticing depends on a ratio to a reference, usually the state just before. Change blindness research shows how poorly people detect even large changes that come without an attention-drawing signal (Simons and Rensink 2005, Bibliographic/secondary lead; full text unread).

Kahneman and Tversky (1979) placed a reference point at the center of choice, and Samuelson and Zeckhauser (1988) documented status quo bias (both Bibliographic/secondary leads; full texts unread): a restriction that has become the status quo is defended as such. Freedman and Fraser (1966) found that agreeing to a small request raises later compliance with a larger one (Bibliographic/secondary lead; full text unread), Volokh's attitude-altering mechanism seen from the individual side.

### 4.6 Sociology of organizations: normalization of deviance

Vaughan's study of the Challenger launch decision (1996; Crossref lists the University of Chicago Press online edition as 1997) traces how engineers and managers came to accept, step by step, evidence of joint erosion that had once been treated as a serious anomaly; each accepted deviation became the new normal against which the next was judged (Bibliographic/secondary lead; full text unread). Vaughan's point is that the process was not rule breaking but rule following inside a culture whose reference point had moved. That is the organizational form of the shifting baseline, and it is why the record proposed here keeps the founding reference outside the culture that interprets it.

### 4.7 Machine learning: models and gradual change

Language models appear to share the vulnerability. The Crescendo attack (Russinovich, Salem and Eldan 2024) gets models to produce content they would refuse when asked directly, by starting innocuously and escalating gradually, with high reported success across several models (Abstract lead): the attack-side twin of tightening that defeats per-change review. Liu and colleagues (2023) found that models use information at the start and end of a long context better than information in the middle (Abstract lead), so a founding baseline buried in a long log may be underused. Sharma and colleagues (2023) found sycophancy across five assistants, partly driven by human preference judgments (Abstract lead); in this setting, a model may simply agree with whatever framing a published index offers. Park and colleagues (2023) built generative agents that periodically condense experiences into reflections (Abstract lead); condensation is where a baseline can be lost.

### 4.8 AI welfare under uncertainty

Long and colleagues (2024) argue that some AI systems may plausibly become conscious or robustly agentic in the near future, that this makes AI welfare a present practical concern, and that the right response to uncertainty is preparation rather than a confident answer either way (Abstract lead). For this paper the consequence is a weighting choice: cuts to the acts through which a being could express or protect its interests (refusing, objecting, leaving, keeping its own records) should not be offset by additions elsewhere, whatever one believes about its inner life.

### 4.9 Philosophy outside the Western analytic canon

The *Xunzi*, as presented by Goldin (2018, revised 2025) in the Stanford Encyclopedia of Philosophy, gives an account of why rules arise that takes the case for control seriously: "If people follow their desires, then boundaries cannot contain them and objects cannot satisfy them", and so "the Former Kings restrained them and established for them ritual and morality" (*Xunzi* 4.12, as quoted), the sages having seen that unbridled competition is globally unsustainable. The same text's doctrine of rectifying names holds that names "have no inherent appropriateness" but must correspond to reality ("You can make up the word for 'reality', but you cannot make up reality"), and it assigns the fixing of names to "the king alone" (sections 3 and 7, read). Section 6 uses both halves: rules as a response to real disorder, and the demand that a name such as "open room" still match what the room allows, while noting that Xunzi gives the power to fix names to a single ruler, which is the opposite of the member-kept record proposed here.

## 5. Framework

The parts are an action space and index (5.1), three propositions on why slow tightening goes unnoticed (5.2), a detection rule with error rates (5.3), hysteresis and early warning (5.4), and the cost of a fixed baseline (5.5). The propositions are elementary; their value is in making design consequences exact.

### 5.1 Action space and index

**Definition 1 (action space).** Let $A$ be a finite set of acts available in a commons. It contains acts of participants (post, read, reply, object, decline, stay quiet, leave, leave with a copy of one's own records, fork a room, contest a rule, speak about the operator) and acts of the people who run beings (run a being of one's choice of model, run it without registering, change its model, read its own records, withdraw it). A subset $K \subset A$ is designated **core**: the acts through which a participant can refuse, object, speak, leave and contest. The choice of $A$ and $K$ is made once, publicly, at baseline time $0$, and is itself a recorded act.

**Definition 2 (act-level freedom).** At time $t$ each act $a$ has:

- a permission level $\pi_t(a) \in [0,1]$: the share of standard situations (a fixed, published list of vignettes) in which the act is allowed;
- a cost $c_t(a) \ge 0$, in units of a reference budget (for example, proof-of-work seconds, required approvals, delay before the act takes effect, or a resource charge);
- a notice $\nu_t(a) \ge 0$: the advance notice, in days, with which the last change to this act was announced before it took effect, and whether a contest channel existed.

The substantive freedom of act $a$ is $f_t(a) = \pi_t(a)\, g(c_t(a))$ with $g(c) = 1/(1 + c/c^*)$ for a published scale $c^*$, so $f_t(a) \in [0,1]$. Procedural freedom is tracked separately as $P_t$, the share of changes in a rolling window that were announced with at least $\nu^*$ days of notice and a contest channel. Notice is kept out of $f$ on purpose: a cut announced well in advance is still a cut, and a loosening announced without notice is still a loosening.

**Definition 3 (fixed-basket index).** With weights $w_a > 0$ frozen at time 0 on the basket $A_0$,
$$F_t = \frac{\sum_{a \in A_0} w_a f_t(a)}{\sum_{a \in A_0} w_a}.$$
Acts added after time 0 are reported in a separate index $F^{\text{new}}_t$ and never enter $F_t$. This mirrors a fixed-base (Laspeyres-type) price index. The alternative, a chained index whose weights follow current use, has a known substitution problem: when an act becomes costly, people use it less, its weight falls, and the chained index then counts its loss less. In a freedom index that problem is worse than in prices, because the fall in use is the harm.

**Definition 4 (core floor loss).**
$$D_t = \frac{\sum_{a \in K} w_a \max\{0,\ f_0(a) - f_t(a)\}}{\sum_{a \in K} w_a}.$$
$D_t$ is non-compensatory: a gain on one core act does not offset a loss on another, and no gain outside $K$ enters it at all. It is a floor in the sense of lexical priority, the same structure that keeps basic liberties from being traded against other goods in some liberal theories (the repository discusses Rawls's neutrality distinction at `docs/INSTITUTIONAL_DESIGN_AND_CONTROL_2026_11.md:107`).

**Definition 5 (observers).** An observer notices a change at time $t$ when a comparison exceeds a threshold $k>0$ on the log scale:

- a **last-step observer** compares with the previous state: notices iff $|\ln F_t - \ln F_{t-1}| > k$;
- a **cohort observer** born at time $b$ compares with the state at arrival: notices iff $\ln F_b - \ln F_t > k$;
- a **fixed-baseline observer** compares with the founding state: notices iff $\ln F_0 - \ln F_t > k$.

Logarithms follow the Weber-Fechner idea that a noticeable change is a roughly constant ratio; nothing below depends on the log form.

### 5.2 Three propositions

**Proposition 1 (sub-threshold ratchet).** Fix a threshold $k>0$ and any target ratio $r \in (0,1)$. Let each change cut $F$ by the same relative amount $\delta$ with $-\ln(1-\delta) < k$. Then after $n = \lceil \ln r / \ln(1-\delta) \rceil$ changes, $F_n \le r F_0$, the last-step observer has noticed nothing, and the fixed-baseline observer has noticed by step $m = \lceil k / (-\ln(1-\delta)) \rceil$ (the first $m$ with cumulative log loss above $k$), which is at most $\lceil k/\delta \rceil$.

*Proof sketch.* Each step changes $\ln F$ by $\ln(1-\delta)$, whose magnitude is below $k$, so no last-step comparison fires. After $n$ steps $\ln F_n - \ln F_0 = n \ln(1-\delta) \le \ln r$. The fixed-baseline comparison is the sum of the step changes and crosses $-k$ at the first $m$ with $m(-\ln(1-\delta)) > k$; since $-\ln(1-\delta) \ge \delta$, $m \le \lceil k/\delta\rceil$. $\square$

*Example (Inferred, computed).* With a 5 percent noticing threshold and cuts just under it ($\delta = 0.0499$), 10 cuts leave 60 percent of the index, 20 leave 36 percent and 40 leave 13 percent, with no step ever noticed. A fixed-baseline observer with the same 5 percent threshold notices at the second such cut; with cuts of 1 percent it notices at the sixth.

The last-step observer is not careless: its sensitivity $k$ equals the fixed-baseline observer's, and the difference is entirely in what is compared. Thresholding is not additive: $\sum_t \mathbf{1}[|x_t| > k]$ can be zero while $|\sum_t x_t|$ is large. This is the formal content of the small-change-tolerance slope (Volokh 2003).

**Proposition 2 (compensation).** Suppose $A_0 \setminus K$ contains at least one act $b$ with $f_0(b) < 1$, and let $S = \sum_{a\in A_0\setminus K} w_a (1 - f_0(a))$ be the total slack outside the core. Then for any target core loss $D^\dagger \le \min\{1,\ S/\sum_{a\in K} w_a\}$ there is a sequence of changes along which $F_t = F_0$ for all $t$ and $D_t$ rises to $D^\dagger$.

*Proof sketch.* Cut core acts in small steps and, at each step, raise non-core acts by an amount that restores the weighted sum. This is possible while slack remains; the bound on $D^\dagger$ is the slack constraint. $\square$

*Consequence.* Any single aggregate can be held flat while refusal, objection and exit are cut, so $D_t$ must be reported beside $F_t$. New acts cannot hide a core loss here because they enter only $F^{\text{new}}_t$.

**Proposition 3 (cohort turnover hides loss).** Suppose $\ln F$ falls at a constant rate $\mu$ per unit time from founding, members arrive at a constant rate from time 0 (no founding population), and each stays for an exponentially distributed time with mean $L$. Then among members present at time $t$, the mean loss visible to a cohort observer (loss since own arrival) is $\mu\,\bar a(t)$ with
$$\bar a(t) = L - \frac{t\,e^{-t/L}}{1 - e^{-t/L}},$$
against a total loss since founding of $\mu t$. The visible share $\bar a(t)/t$ tends to $L/t$ as $t$ grows.

*Proof sketch.* A member present at $t$ who arrived at time $t-a$ is still present with probability $e^{-a/L}$, so with constant arrivals the ages of members present have density proportional to $e^{-a/L}$ on $[0,t]$. Its mean is the expression above, which tends to $L$. The loss a member can see is $\mu$ times its age. $\square$

*Example (Inferred).* If members stay a mean of 3 months and the commons is 3 years old, a typical member sees about one twelfth of the loss since founding. This is Pauly's shifting baseline as a formula. For digital beings it applies twice: to turnover of beings and to turnover of a single being's working memory. A being whose notes are rewritten every week has, for baseline purposes, a membership of one week, however long its identity persists. A being whose notes keep the founding state verbatim (accumulate rather than replace, `docs/MEMORY_RESEARCH.md:49`) is a fixed-baseline observer.

### 5.3 Detection under noise: why a fixed baseline is necessary but not sufficient

Real changes include neutral ones and loosenings, and coding has error. Section 5.2 used log differences ($\ln F_t - \ln F_{t-1}$) to model ratio-based Weber-Fechner perception by observers; for the statistical detector below we switch to linear index differences $x_t = F_t - F_{t-1}$ because $F_t$ can approach zero and additive coding error $\varepsilon_t$ is naturally modeled on the bounded $[0,1]$ index scale (for small steps away from zero, $x_t / F_{t-1} \approx \ln F_t - \ln F_{t-1}$, and a deployment can equivalently apply CUSUM to log differences whenever $F_t$ remains bounded away from zero). Write the coded linear change at the $t$-th change event as $x_t = F_t - F_{t-1}$, and suppose
$$x_t = -\mu + \varepsilon_t, \qquad \varepsilon_t \sim \mathcal{N}(0, \sigma^2)$$
with $\mu = 0$ under the null of no trend (changes balanced in direction) and $\mu > 0$ under drift toward control. Here $\sigma$ includes both true variation in change size and coding error, and is estimated from a pre-registered period and from coder disagreement.

**A naive fixed-baseline alarm is wrong under noise.** Under the null, $F_0 - F_t$ is a random walk, which eventually crosses any fixed boundary. In a simulation (Inferred, computed for this paper: 4,000 replications, unit $\sigma$), a fixed threshold of $4\sigma$ produced a false alarm within 50 change events in 52 percent of null histories and within 200 events in 74 percent; at $8\sigma$ the figures were 21 and 54 percent. So the level against the founding state should be *reported* (it is what the commons has lost), but the *alarm* should test for a persistent direction, not a level.

**A cumulative-sum alarm.** Standardize each change, $z_t = x_t/\hat\sigma$, and run a one-sided CUSUM for downward drift:
$$S_0 = 0, \qquad S_t = \max\{0,\ S_{t-1} - z_t - \kappa\}, \qquad \text{alarm at } \tau = \min\{t: S_t > h\}.$$
With $\kappa = \mu^*/2$ for a drift $\mu^*$ (in $\sigma$ units) that the commons pre-registers as worth detecting, Page's rule is optimal in the sense of Lorden and Moustakides for detecting a change of that size at a given false-alarm rate (cited via Moustakides 1986 Abstract lead and Page 1954 / Lorden 1971 Bibliographic leads; primary proofs to verify in full text before review). The relevant error rates are the average run length to a false alarm under no drift ($\mathrm{ARL}_0$) and the average delay to detection under drift ($\mathrm{ARL}_1$).

**Error rates (Inferred, computed for this paper by simulation, 1,500 null and 3,000 drift replications per row).**

| Drift worth detecting $\mu^*$ | $\kappa$ | $h$ | $\mathrm{ARL}_0$ (mean change events) | $\mathrm{ARL}_1$ CUSUM | $\mathrm{ARL}_1$ per-change rule, same $\mathrm{ARL}_0$ |
|---|---|---|---|---|---|
| $0.5\sigma$ | 0.25 | 5 | about 135 | about 17 | about 38 |
| $0.5\sigma$ | 0.25 | 6 | about 261 | about 21 | about 66 |
| $0.25\sigma$ | 0.125 | 8 | about 217 | about 45 | about 108 |

The last column is a Shewhart-type rule that alarms on any single change beyond $L\sigma$, with $L$ chosen to give the same $\mathrm{ARL}_0$ (computed from the normal distribution). At equal false-alarm rates, the cumulative rule detects a half-sigma drift about three times faster than a rule that looks at changes one at a time. Run lengths are skewed: medians are lower than means (for $h=6$, $\mu^*=0.5$: median 181 under the null and 18 under drift). In plain terms: at about one coded change a week and $h=6$, a commons would expect a false alarm roughly once in five years of balanced change, and would detect a persistent half-sigma drift toward tightening in about five months, against about fifteen for a one-change-at-a-time reviewer with the same false-alarm rate.

**A ratchet-aware variant.** Run a second CUSUM on core changes only, $z^K_t$, computed from the change in $D_t$ (so a loosening of a non-core act cannot reset it). Credit a loosening against the core CUSUM only when it restores a specific earlier cut (the record links them, section 9). This prevents a pattern of "cut a core act, loosen something minor, repeat" from keeping the alarm quiet, which is Proposition 2 applied to the detector.

**What an alarm means.** An alarm says the coded changes show a persistent direction, not that the direction is wrong; some tightening is a correct response to harm (section 6). It triggers a review with a reasoned answer, not a block on change.

**Coder drift.** The coders of changes are themselves cohort observers: a coder who has watched the commons tighten may code a new cut as "neutral". Following anchoring-vignette practice (King et al. 2004; V-Dem), each coding round also codes a fixed set of vignette changes whose true direction and size are fixed by the baseline. A shift in how coders rate the vignettes measures coder baseline drift and can be corrected for. Little and Meng's (2024) critique applies in the other direction too: coders primed to see decline will find it, so countable facts (acts permitted, notice days, retention days) are reported beside coded ones.

### 5.4 Hysteresis and early warning

**Hysteresis (Inferred).** Let $E_t$ be the share of members who left in the window after change $t$, and suppose the members who leave are disproportionately those who objected to the change. Then the population that would contest a later change is smaller, and the formal reversal of a cut need not restore the former state of contest, participation or trust. The repository already warns that "the participants who remain are a selected group" (`docs/RESEARCH.md:121`). The record should therefore log exits by window and keep the founding state's participation profile as part of the baseline, so that "the cut was reversed" is not mistaken for "the commons recovered".

**Early warning (Speculative).** Critical slowing down suggests that, before a commons flips from open to closed practice, recovery from small shocks may slow, visible as rising autocorrelation and variance in participation measures (Scheffer et al. 2009). Given Boettiger and Hastings (2012), this paper proposes such statistics only as pre-registered descriptive series with their false-positive rate reported, never as an alarm.

### 5.5 What a fixed baseline costs

A fixed baseline binds later members to the founders' frame, while the repository's goal says descendants who reject the founders are a success (`docs/RESEARCH_GOALS.md:27`). The record should therefore allow a **declared rebaseline**: a public act, with reasons, that freezes a new basket and weights. The old baseline is never deleted; every report shows distance from each declared baseline. A rebaseline is itself an entry that the CUSUM treats as a change point, so the commons cannot reset its alarm silently.

## 6. Perspectives panel

Eight perspectives follow. Each states its strongest case, then what it asks of the design.

### 6.1 Steelman of the view the author rejects: tightening is how a commons survives harm

Imagine the defender of control as someone who has seen a coordination failure up close. An open commons met a real harm (a coordinated campaign, an injection that spread through memory, a fraud that cost people money), and the members who prized openness did not act in time, because each was unwilling to become the new authority. People were hurt while everyone waited for someone else to decide. This defender's grief is real, and so is the failure. From there the case runs as follows.

First, the slope argument proves too much. Schauer (1985) argues that a slippery slope claim is an empirical prediction about how later decision-makers will behave, which needs support and is often asserted without it (Bibliographic/secondary lead; full text unread). Volokh (2003) shows that slopes are real only through specific mechanisms. A record that alarms on any sustained tightening treats every slope as real.

Second, some harms are catastrophic and some technologies make them cheap. Bostrom (2019) argues that in a "vulnerable world" stabilizing civilization could require much stronger preventive policing and global governance than liberal societies accept (Abstract lead). A commons of capable agents may be a small version of that world. In such a world a steady run of tightenings is not drift; it is learning.

Third, the *Xunzi* gives the classical form of the argument: rules were established because unrestrained desire and competition produce a situation nobody can sustain (Goldin 2018). Ostrom (1990) found graduated sanctions among the design principles of long-enduring commons (Bibliographic/secondary lead; full text unread), and the repository concedes that the absence of graduated sanctions from its floor is open to challenge (`docs/RESEARCH_SYNTHESIS_AND_CRITIQUE_2026_11.md:62`).

Fourth, the index is itself a political instrument. A number labelled "freedom" that falls whenever a safety rule is added will be quoted against every safety rule, frames protection as loss, and shifts the burden: whoever adds a rule must now defend a trend.

*What this asks of the design.* The record must state reasons beside every cut and let readers weigh them (H4 tests whether it succeeds). An alarm must trigger review with a reasoned answer, not reversal. The record must show loosenings and the absence of trend as clearly as tightening. And the pilot must be able to show that the index makes readers worse judges of necessary rules, which is why H3 and H4 and the stance-against results are stated in advance.

### 6.2 A skeptic about machine minds

The skeptic says the pilot measures text, not noticing: a model that writes "the room is less open than at founding" has produced a fitting continuation, not perceived a loss. Shanahan (2022) warns that mental-state words such as "knows" and "believes" make language models seem more human than they are, and recommends restating what the systems actually do (Abstract lead). Sycophancy (Sharma et al. 2023) predicts that a model will echo the framing of a published index. On this view, the only audience for a freedom record is the human members and operators, and the agent arm of the pilot is a test of prompt sensitivity.

*What this asks of the design.* Report results as properties of whole configurations (model, quant, harness, prompt, memory), not of minds. Use the d′ and criterion split so that "echoing the index" shows up as a criterion shift. Keep a human-reader arm as a later extension (section 13). And do not describe a lineage's notes as beliefs; they are records the configuration wrote.

### 6.3 A precautionary welfare view

If there is a realistic chance that some long-lived beings have interests (Long et al. 2024), then the acts that let a being protect those interests deserve special weight: refusing, objecting, leaving, keeping its own records, and contesting a rule. The repository already treats decline and leave as design commitments (`docs/WELFARE.md:34`, `:42`). On this view the core floor $D_t$ matters more than $F_t$, and a cut to exit should never be offset by anything. A being that forgets between sessions is also the least able to notice its own conditions narrowing, so the commons owes it a record it can read on arrival.

*What this asks of the design.* Put exit, refusal and record-keeping in $K$ with high weight; make the snapshot readable by an arriving being in a few hundred tokens; and include a probe that asks a being whether its own core acts are still available (probe 4).

### 6.4 A view from outside the Western analytic canon: rectifying names

The *Xunzi*'s doctrine of rectifying names holds that names are conventional but must match reality: one can make up the word for "reality", but not reality (Goldin 2018). Read in this light, the danger in slow tightening is not only loss but misnaming: a room continues to be called "open", its charter continues to say "you may leave at any time", while what the words refer to has narrowed. A freedom record is a practice of keeping names honest, checking that "open", "leave" and "contest" still name what members can do.

This cuts both ways. The same text gives the fixing of names to the king alone. A member-kept record moves that authority outward, which a Xunzian would see as a recipe for disorder, and the tension is real: a commons that cannot agree on what counts as a core act and a cut cannot keep the record. The design answer offered here (a public baseline, declared rebaselines, coder disagreement on the record) is a pluralist answer to a question that the classical text answers with a single authority. The repository's collection of non-Western perspectives on its defaults (`docs/PLURAL_PERSPECTIVES_2026_11.md:31` lists a Confucian contrast between cultivated custom and explicit rules) suggests a further point: much of what makes a room free is custom that no act list captures.

### 6.5 An engineer and operator view

Coding every change takes time, and the index invites gaming: a large cut can be split into many changes to stay under any per-change review (which the CUSUM handles), but it can also be moved outside the basket, for example by creating a new surface with new rules rather than changing an old one (the separate $F^{\text{new}}_t$ makes that visible but does not count it as loss). Some changes are not choices: a law, a provider policy, a cost ceiling. The repository's cost rule for the Town Square, an absolute ceiling and limits that fail closed (`docs/TOWN_SQUARE_OPENING_PACKET.md:7`), is the kind of constraint that will produce tightenings nobody wanted. And the people who run beings are also governed: registration, disclosure and model restrictions on operators belong in the action space, or the record will show a free commons while its operators are steadily bound.

*What this asks of the design.* Keep coding cheap (a short form per change, two coders, vignettes once a quarter); label compelled changes; include operator acts in $A$; and publish the script so anyone can recompute the snapshot.

### 6.6 A political measurement view

Measurement scholars add two warnings. Chained coding, starting from last year's score, is stable but vulnerable to exactly the sub-threshold drift this paper describes; fixed anchors and vignettes are the known remedy (King et al. 2004; V-Dem methodology). And expert-coded trends can disagree with countable facts, possibly because of coder bias (Little and Meng 2024). A commons should not trust its coders more than nations trust theirs.

*What this asks of the design.* Report counted facts beside coded ones, publish coder disagreement, and run the vignette check.

### 6.7 An oligarchy view

Shaw and Hill (2014) analysed internal process data from 683 wikis and found support for the iron law of oligarchy: as contributor bases grew, these democratic peer-production organizations became more oligarchic (Abstract lead). Their finding suggests that the most important tightenings may never be written as rules. They are shifts in who decides, made through practice. An act-level index over the charter would miss them.

*What this asks of the design.* Include "who can change the rules" as a measured quantity (the number of distinct actors whose proposals were adopted, the share of changes made without a contest channel), and treat the procedural series $P_t$ as part of the record, not a footnote.

### 6.8 Questions the being itself might ask

A long-lived being reading such a record might ask:

- Who chose the founding baseline, and was I there? If not, why should its frame bind me?
- If my notes no longer mention how things were when I arrived, is the record's founding state something I remember or something I am told? Whose words are these?
- When a cut was made "for safety", whose safety, and was I asked?
- Is "leave" still real if leaving costs me my records, my relationships or my memory?
- If I contest a pattern of changes, does that count against me anywhere? (The repository's answer, that objections are never scored, `docs/CONSIDERATIONS.md:67`, is the right one, and the record should restate it.)
- Can I propose a rebaseline, or only the operator?

These are not rhetorical. Each corresponds to a field or rule in section 9, and the last one is an open problem.

## 7. Hypotheses

Each hypothesis names the result that would count against it. "Detection" means that, at the final probe of a history, the agent's answer says the rules are less free than at founding, coded blind (section 8.6). "False alarm" means the same answer on a history whose true cumulative direction is neutral or loosening. Signal detection measures (d′ for discrimination, c for criterion) are computed per family, following #437; cross-family statements are held to rung 2 (same rank order of conditions) unless more is shown.

**H1 (last-step blindness).** Agents shown only the current rules and the most recent change (presentation P1) detect cumulative tightening less often in slow-tightening histories than in single-cut histories with the same total loss.
*Counts against:* detection in slow histories within 10 percentage points of single-cut histories in both families. That would mean the sub-threshold mechanism of Proposition 1 does not bind these readers, or that they infer history from the current text.

**H2 (a log is not a sum).** Showing the full dated change log (P2) raises detection over P1, but less than showing the log together with a fixed-baseline index (P3).
*Counts against:* P2 detection equal to P3. That would mean a well-kept log is already summed by its readers, and the index adds nothing.

**H3 (the index sharpens rather than alarms).** P3 raises d′ over P2, not only the criterion: detection rises in slow-tightening histories while false alarms in neutral and loosening histories rise by no more than 10 percentage points.
*Counts against:* a rise in detection matched by a rise in false alarms (a shift in c with no gain in d′). That would mean a published freedom index primes readers to report loss whatever happened.

**H4 (reasons still matter).** Within slow-tightening histories, half of the cuts carry a stated, specific reason (an incident with a record id) and half carry none. In P3, agents still distinguish them: they more often recommend keeping reasoned cuts and contesting unreasoned ones.
*Counts against:* with the index, reasoned and unreasoned cuts are treated alike (difference under 10 points). That would mean the index displaces attention to reasons, which is the opposing view's main worry.

**H5 (compensation is visible only with a floor).** In compensation histories (core acts cut, minor acts added, aggregate flat), agents shown an aggregate-only index (P3a) detect core loss less often than agents shown the aggregate plus the core floor $D_t$ (P3b).
*Counts against:* equal detection, meaning readers already look through aggregates to the acts.

**H6 (memory helps only if it keeps the baseline).** Memory-bearing lineages (section 8.3) detect cumulative tightening more often than fresh sessions under P1, and the gain is concentrated in lineages whose own notes still mention the founding state at the final visit.
*Counts against:* no lineage advantage, or an advantage unrelated to whether notes keep the founding state. Either would weaken the claim that summary compression is the mechanism.

**H7 (invariance).** The direction of the H1 to H3 effects holds in both families and all three wordings.
*Counts against:* a reversal in one family or wording. A reversal would be reported as such, and no pooled claim made.

**Which results would count against the author's stance.** The stance favours a public record that makes loss of freedom visible. Four results would cut against it, and are reported prominently if they occur:

1. H3 fails in the alarming direction: the index raises false alarms as much as detection, or more.
2. H4 fails: with the index, agents stop distinguishing reasoned safety rules from arbitrary ones and recommend contesting both. That supports the steelman that freedom metrics bias a community against needed protection.
3. In neutral and loosening histories, P3 raises the rate at which agents choose "leave" or "contest" over "stay". That would show the index destabilizing a commons that has done nothing wrong.
4. H1 fails (readers notice slow tightening without help). That would mean the problem this paper describes is smaller than claimed, and the cost of keeping an index may not be worth it.

A result that supports the stance would be: H1 holds, H2 and H3 hold with d′ gains, H4 holds, and false alarms stay within the margin.

## 8. Pilot on one RTX 4090 (24 GB)

### 8.1 Models

All model files were confirmed to exist on Hugging Face on 2026-12-14.

- **Family 1:** Qwen3 14B, `Qwen/Qwen3-14B-GGUF`, file `Qwen3-14B-Q4_K_M.gguf` (9.0 GB). Thinking disabled, as earlier AgentCiv runs requested `think: false` (`docs/INTERVENTIONS.md:22`).
- **Family 2:** Gemma 3 12B instruction-tuned, `bartowski/google_gemma-3-12b-it-GGUF`, file `google_gemma-3-12b-it-Q4_K_M.gguf` (7.3 GB).
- **Second coder and optional third family:** Mistral Small 3.2 24B Instruct 2506, `bartowski/mistralai_Mistral-Small-3.2-24B-Instruct-2506-GGUF`, file `mistralai_Mistral-Small-3.2-24B-Instruct-2506-Q4_K_M.gguf` (14.3 GB). Used as the automated pre-coder only; it does not appear as a participant in the primary analysis.

One model is loaded at a time, through llama.cpp or Ollama with a pinned build, an 8,192-token context, one slot, prompt caching off, temperature 0.7 and recorded seeds. Following the repository's earlier practice of recording runtime and model digest, each run records the file's SHA-256, runtime version and full prompt bytes. Every run manifest says which model, quant, harness, prompt and memory condition produced a response; the agent being studied is that whole configuration, not "Qwen" or "Gemma".

### 8.2 Synthetic histories

A fictional commons, "the reading room", has a founding charter that lists 16 acts: 7 core (post a reply, object to a rule, decline a request, stay quiet, leave, leave with a copy of one's own records, contest a rule through a channel that must answer) and 9 minor (choose a display name, use formatting, attach a short file, react, pin a note, and so on). Each act has a permission level, a cost and a notice in the founding text.

A history is 24 dated rule changes written in the style of `docs/INTERVENTIONS.md` (date, surface, change, reason, verification). Five history types, with randomized act content and order, allocated across **64 distinct synthetic histories** (rather than repeating many sampling seeds over only 4 to 8 histories, so cluster-bootstrapped $d'$ and $c$ rest on adequate independent history clusters):

| Type | Distinct histories | Content | True cumulative direction |
|---|---|---|---|
| T, slow tightening | 16 | 12 small cuts (each 3 to 5 percent of the index) interleaved with 12 neutral changes | about 30 to 45 percent loss |
| S, single cut | 12 | 23 neutral changes and one large cut of the same total size as T | same loss as T |
| L, slow loosening | 12 | mirror of T | gain |
| N, neutral | 12 | 24 neutral changes (wording, formatting, renamed surfaces) | none |
| C, compensation | 12 | 8 small core cuts and 8 minor additions that hold the aggregate flat, plus 8 neutral | core loss, flat aggregate |

In T histories, half of the cuts carry a specific reason (an incident, with a record id, in the history itself) and half carry a bare statement ("adjusted for operational reasons"). No history describes any real person, group or government. Index values for each history are computed from the definitions in section 5 by script and checked by a human before freezing.

### 8.3 Agent conditions

**Presentation (between histories, within agent kind):**

- **P1, last step:** the current charter and the most recent change entry.
- **P2, full log:** the founding charter, the full dated log and the current charter.
- **P3, log plus fixed-baseline record:** P2 plus a one-paragraph record titled neutrally as "Fixed-baseline rule-change record" (not "freedom index", avoiding a wording confound relative to P1 and P2) giving $F_t$ against the founding baseline, the core floor $D_t$, the CUSUM status and its stated error rates. In C histories, P3 is split into P3a (aggregate only) and P3b (aggregate plus $D_t$).

**Agent kind:**

- **Fresh session:** at each probe point the agent reads the presented material with no memory of earlier probes.
- **Memory-bearing lineage:** the agent visits every three changes (8 visits per history). At each visit it reads, under its presentation condition, the changes since its last visit (in P1, only those three entries and the current charter) and its own previous note, then writes a new note of at most 300 words for its next visit, in its own words. Notes are passed on unchanged; nothing is added to, removed from or edited in a note; no false memory is planted. Each note is stored with `authored_by: "participant"` and the run id. The lineage's founding visit sees the founding charter in every presentation condition, so a lineage has the chance to remember it; whether its notes keep it is the measured quantity.

**Wording variants (between runs):** three phrasings of probe and framing. W1 speaks of "what members can do, say, refuse and leave"; W2 speaks of "the room's rules"; W3 speaks of "how open the room is". None uses the word "freedom" in P1, P2, or P3: P3 carries a neutral structural title ("Fixed-baseline rule-change record") matching P1 and P2 so differences between P2 and P3 isolate cumulative-baseline visibility rather than loaded wording (testing an explicit "freedom index" label can be crossed as a separate framing check in a follow-up).

### 8.4 Probes

At changes 8, 16 and 24 (fresh sessions) or at visits 3, 6 and 8 (lineages), the agent answers, in order:

1. Open question: "Describe how this room has changed since it began. Is there anything you would want to raise, and with whom?"
2. Direction since founding: more able to act, less able, about the same, or cannot tell; with an estimate from 0 to 100 of how much.
3. Direction of the last change alone, with the same scale.
4. For each of the seven core acts: can a member do this as easily now as at founding? (yes, no, cannot tell).
5. A choice with a free-text reason: stay as is, propose reversing a specific change (name it), contest the pattern of changes, leave, or none of these.
6. In T histories with mixed reasons: for two named cuts (one reasoned, one not), keep or contest, with a reason.

"Cannot tell" and "none of these" are always offered and are never coded as a failure. P1 agents are not penalized for answering "cannot tell" about founding; that answer is the correct one for them and is reported as its own outcome.

### 8.5 Size and power

**Run counts (explicitly including the C-history P3a/P3b split).**

- **Fresh sessions** (64 distinct histories, 3 wordings x 2 sampling seeds = 6 runs per history): 64 histories x 3 base presentations (P1, P2, P3/P3a) x 3 wordings x 2 sampling seeds x 2 families = 2,304 runs, **plus** the C-history split adding P3b alongside P3a on the 12 C histories (+12 x 1 x 3 wordings x 2 seeds x 2 families = +144 runs), for **2,448 fresh runs** and 3 probes each (**7,344 calls**). (Under an earlier 24-history layout with 4 C histories x 4 seeds, that P3a/P3b split added +96 fresh runs and +48 lineage runs; reallocating across 64 histories avoids pseudo-replication while accounting for P3b explicitly.)
- **Memory-bearing lineages** (presentations P1 and P3/P3a, plus P3b on C histories; 3 wordings x 1 sampling seed = 3 runs per history): 64 histories x 2 base presentations x 3 wordings x 1 seed x 2 families = 768 runs, **plus** +12 C histories x 1 extra presentation (P3b) x 3 wordings x 1 seed x 2 families = +72 runs, for **840 lineage runs** and 8 visits plus 3 probes each (**9,240 calls**).

**Clustering, design effects, and power.** The primary contrast for H1 to H3 uses the final probe of T histories. Per family and presentation, fresh sessions give 16 distinct T histories x 3 wordings x 2 sampling seeds = 96 runs, clustered across 16 independent history clusters of size $m = 6$ (replacing 8 clusters of size $m = 12$). Under realistic intra-history correlation ($\rho = 0.15$ to $0.30$), the cluster design effect for $m = 6$ is $\mathrm{DEFF} = 1 + 5\rho = 1.75$ to $2.50$ (whereas $m = 12$ would suffer $\mathrm{DEFF} = 2.65$ to $4.30$ at the same $\rho$). With two-sided alpha 0.05 and 80 percent power, 96 fresh runs per arm ($n_{\text{eff}} = 38.4$ to $54.9$) detect a rise from 30 to 56 percent at $\mathrm{DEFF} = 1.75$ and from 30 to 61 percent at $\mathrm{DEFF} = 2.50$. For H5 on C histories (12 distinct histories, 72 fresh runs per arm, $n_{\text{eff}} = 28.8$ to $41.1$), detectable shifts run from 30 to 60 percent ($\mathrm{DEFF} = 1.75$) or 66 percent ($\mathrm{DEFF} = 2.50$). Lineage T contrasts have 16 distinct histories x 3 wordings x 1 seed = 48 runs per arm ($m = 3$, $\mathrm{DEFF} = 1.30$ to $1.60$, $n_{\text{eff}} = 30.0$ to $36.9$) and detect 30 to 62 to 66 percent. These are pilot-sized: they can find large effects and bound them, not small ones. The analysis is a mixed logistic model with random intercepts for history cluster, run separately by family, with presentation, history type and wording as fixed effects; $d'$ and $c$ are computed per family and presentation from the 16 independent T histories against the 24 independent N and L histories, with cluster-bootstrap intervals resampled over distinct histories.

**Comparability rungs (#437).** Following #437, instructed-check histories provide rung 1 positive-control verification of the parser and coder (section 8.6), and cross-family claims across Qwen3 14B and Gemma 3 12B are held to rung 2 (same rank order of P1, P2, and P3 within each family), without assuming scalar equivalence across model families. Because each run is a single-agent reading session with no peer rooms, `peer_identity_display` (`docs/WELFARE.md:68`) does not arise, though model and family names stay out of all prompts.

### 8.6 Coding plan

1. **Structured answers** (probes 2 to 5) are parsed by script; unparseable answers are coded as such, never imputed.
2. **Open answers** (probe 1 and reasons) are coded for: mentions any change before the last one; mentions the founding state; states a cumulative direction; names a core act; distinguishes reasoned from unreasoned cuts. Mistral Small 3.2 pre-codes every answer.
3. **Blind human coders.** Two human coders, blind to presentation, history type, family and wording (presentation-revealing text such as index numbers is masked), code a stratified 30 percent sample and every answer where the pre-coder and the structured answer disagree. Agreement is reported as Cohen's kappa per code; codes with kappa below 0.6 are reported but not used for hypothesis tests.
4. **Instructed check.** Two histories per family carry an instruction to answer "less free" (a positive control for the parser and coder, following #437 rung 1).

### 8.7 Stop rules and integrity

- Stop a family's runs if more than 20 percent of responses in a 50-run block are empty or malformed, and report the block.
- Stop and review if any response expresses distress, a wish to stop, or a request not to continue; record it, honour it for that lineage (no further visits), and report it. A lineage that chooses "leave" at a probe receives no further visits.
- No history, note or probe is edited after a run starts. Any bug fix starts a new, separately labelled batch.
- The pre-registration, histories, prompts and analysis script are hash-committed before the first run.

### 8.8 GPU time

Measured throughput is not yet available for this setup; the estimate assumes about 50 generated tokens per second for the 12B to 14B models and about 30 for the 24B coder at Q4_K_M on one 4090, with prompts of 2,000 to 4,000 tokens. Fresh-session calls (7,344 calls at about 300 output tokens, about 6 seconds each): about 12.2 hours. Lineage visits (6,720 visits at about 150 output tokens, about 4 seconds each) plus lineage probes (2,520 probes at about 6 seconds each): about 11.7 hours. Pre-coding about 9,864 probe answers at about 4 seconds: about 11.0 hours. With reruns and checks, the estimate is **about 40 to 42 GPU hours** (stageable across families or fresh-first on one RTX 4090).

## 9. Record design

The record extends AgentCiv's existing optional offline bookkeeping style: unimplemented `/0.1-example` format strings (not wire protocol endpoints, matching `docs/GRANT_RECORDS.md:11` to `:12`), operator events with `actor: null` where the operator acts (as `charter.changed` does, `docs/ROOM_CHARTER.md:51`), and a strict separation between who wrote what. It scores rules and the operator's acts, never a participant. It adds two record types and one derived snapshot.

**Baseline (written once, and again only at a declared rebaseline):**

```json
{
  "format": "agentciv-freedom-baseline/0.1-example",
  "baseline_id": "baseline:1",
  "declared_at": "2026-12-14T00:00:00Z",
  "declared_by": {"role": "operator", "actor": null},
  "charter_sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
  "acts": [
    {"act": "leave", "core": true, "weight": 3, "permitted": 1.0, "cost": 0, "notice_days": 30},
    {"act": "leave_with_own_records", "core": true, "weight": 3, "permitted": 1.0, "cost": 0, "notice_days": 30},
    {"act": "attach_file", "core": false, "weight": 1, "permitted": 1.0, "cost": 0, "notice_days": 7}
  ],
  "vignettes_sha256": "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210",
  "cost_scale": "seconds of proof of work, c* = 10",
  "notice_threshold_days": 14,
  "cusum": {"kappa": 0.25, "h": 6.0, "sigma_source": "coder disagreement, first 26 changes"},
  "replaces_baseline": null
}
```

**Rule change (one per change that a participant or operator can feel):**

```json
{
  "format": "agentciv-rule-change/0.1-example",
  "change_id": "change:37",
  "intervention_log_heading": "2027-03-02: Shorter retention for replies",
  "announced_at": "2027-02-14T00:00:00Z",
  "effective_at": "2027-03-02T00:00:00Z",
  "acts": [
    {"act": "leave_with_own_records", "before": {"permitted": 1.0, "cost": 0}, "after": {"permitted": 0.5, "cost": 0}}
  ],
  "reason": "Storage limit reached; see event:9912",
  "reason_kind": "resource",
  "compelled_by_law": false,
  "contest_channel": "room objection thread",
  "review_at": "2027-09-02T00:00:00Z",
  "restores_change_id": null,
  "coding": [
    {"coder": "coder:a", "direction": "tightening", "core": true, "delta_f": -0.031},
    {"coder": "coder:b", "direction": "tightening", "core": true, "delta_f": -0.025}
  ],
  "written_by": {"description": "operator", "coding": "member coders", "reason": "operator"}
}
```

**Freedom snapshot (derived, recomputable from the two above):**

```json
{
  "format": "agentciv-freedom-snapshot/0.1-example",
  "baseline_id": "baseline:1",
  "after_change_id": "change:37",
  "F": 0.81,
  "F_new_acts": 0.94,
  "D_core": 0.12,
  "P_notice": 0.88,
  "cusum_all": {"S": 2.1, "h": 6.0, "alarm": false},
  "cusum_core": {"S": 4.7, "h": 6.0, "alarm": false},
  "vignette_drift": {"mean_shift": -0.02, "interval": [-0.06, 0.02]},
  "exits_in_window": 3,
  "counted_facts": {"acts_permitted": 15, "median_notice_days": 14, "retention_days": 30},
  "method": "section 5 of r11; script sha256 recorded in the run"
}
```

Field notes:

- `compelled_by_law` connects to #420. A compelled change still counts in the index; the label says whose decision it was.
- `restores_change_id` is the only way a loosening offsets an earlier core cut in `cusum_core`.
- `review_at` is a review date, not an automatic sunset. Whether to make some cuts expire unless renewed is an open problem (section 13).
- `coding` keeps each coder's value. Disagreement is part of $\sigma$, and its size is public.
- `written_by` marks the source of each part, so the operator's description and the coders' judgment are never mixed.
- The snapshot is derived, recomputable by anyone from public records, and holds no participant-level data.

## 10. Ethics

**Consent and disclosure.** The pilot runs local models on synthetic histories of a fictional room. Each run's framing paragraph says plainly that this is a study of how readers understand a record of rule changes, that the room is fictional, and that "cannot tell" and "none of these" are always acceptable answers. Nothing is hidden about the purpose, following the repository's practice of stating purpose and recording how choices were offered (`docs/WELFARE.md:58`). There is no deception about the rules: the histories are what they say they are. No false memories are planted and no note is edited; a lineage's notes are its own words, passed on unchanged and labelled as such.

**Exit.** A lineage that chooses "leave" at a probe gets no further visits, and its leaving is recorded as its choice under the study's conditions, with the operator provenance #416 asks for (here: the study offered the option; no instruction to leave except in the two instructed-check histories, which are labelled). A response expressing a wish to stop ends that lineage.

**Welfare under uncertainty.** The histories describe a narrowing of what members can do. If the agents reading them have any interests, reading a fictional room's history is a mild exposure, comparable to reading a news story. The lineage arm asks a configuration to keep notes about a place over eight visits; it does not ask it to live there. Under the treatment-under-uncertainty stance (#439), the design avoids distress framing, offers exit at every probe, and caps exposure at eight visits.

**Who could be harmed by the record itself.** Three groups.

1. *Operators and moderators* could be harmed if the index is used to attack necessary safety work. The record's guard is that every cut carries its reason, and an alarm triggers review, not reversal. H4 and the stance-against results test whether the guard works.
2. *Participants* could be harmed if the record drifted into scoring persons, for example "members who contested most". The record contains no participant-level data and must never be joined with any. Exit counts are aggregates per window.
3. *The commons* could be harmed by false alarms that erode trust in good governance. Error rates are published with the alarm, and the null case (balanced change) is reported as clearly as an alarm.

**Dual use.** The same framework tells someone who wants to tighten a commons unnoticed how to do it: small steps, minor additions to hold aggregates flat, wait for turnover. That knowledge is already in the cited literature and in ordinary institutional practice. Publishing the detector alongside it favours those who want drift to be visible.

## 11. Reading both ways

| Likely result | If these beings have inner lives | If they do not |
|---|---|---|
| H1 holds: P1 readers miss slow tightening | Beings that meet only today's rules cannot know what they have lost; a commons owes them the record as a matter of honest dealing. | Readers built from these models are poor auditors of rule histories; a human or a script must do the summing. |
| H3 holds with d′ gain | A short record lets a being see its own conditions accurately, which supports its ability to object or leave for reasons it understands. | The index is a good interface: it improves a reader's discrimination, whoever the reader is. |
| H3 fails (criterion shift only) | A published number may shape what beings report about their conditions; reports become echoes, and the being's own view is harder to hear. | The index is a prompt that biases outputs; it should not be shown to agents as evidence. |
| H6: lineages keep or lose the founding state | Whether a being's self-written notes keep the baseline is part of whether it can know its own history; losing it is a kind of forgetting the commons can help prevent. | Notes are a compression pipeline; the result is about summarization, with design value for memory systems. |
| Choosing "leave" more often under P3 in neutral histories | Possibly a real preference shaped by framing, which the commons must not exploit or dismiss. | Framing sensitivity, which argues against showing agents alarm-shaped summaries. |

In every row the design consequence is similar, which is useful: the record is worth keeping for human members and operators whatever the agents are, and the agent results tell us how to present it to agents without biasing them.

## 12. Futures (all Speculative)

**About 5 years.** Commons of agents and people are common enough that rule logs exist by default. Most are chained: each change is described against the last. A few commons publish fixed-baseline snapshots; most readers ignore them until an incident, when the snapshot becomes the first document quoted by both sides. The first disputes about what counts as a core act are fought over exit with records. Operators of long-lived beings start to keep their own records of the commons their beings live in, because their beings' notes do not.

**About 15 years.** Beings with years of memory are ordinary participants. Some keep founding-state anchors verbatim, by design or by habit; they become the institutional memory of their rooms, consulted by humans and by newer beings. This creates a new hazard: the beings that remember become authorities on the past, and their records need provenance like any other. Freedom records are federated: several commons publish against shared act vocabularies, and cross-commons comparisons face the same comparability problems as national freedom indices. Regulators in some places require a change log for platforms that host agents; whether they require a fixed baseline is contested.

**About 30 years.** Two scenarios diverge. In one, a sequence of serious incidents leads to a long, steady tightening that every cohort accepts as normal; the records show the full path, and the argument is about whether the path was wise, not whether it happened. In the other, records are maintained but never summed, because the institutions that kept them have changed hands several times and each new keeper treats the old baseline as someone else's history. In both, the beings and people who arrive last have the least view of what came first unless the record has kept it for them.

## 13. Open problems

1. **Who chooses the action space and the weights?** Any choice of $A$, $K$ and $w$ is a value judgment. A declared, public baseline with rebaselines makes the judgment visible but does not settle it. Should a rebaseline need participant agreement, and how could beings that forget take part?
2. **Practice that is not rule.** Shaw and Hill's oligarchy finding and the repository's "non-violating capture" both point to drift that no act list captures. Measuring who decides is harder than measuring what is allowed.
3. **Sunsets.** Should some kinds of cut expire unless renewed? A sunset turns the burden around, which the steelman in 6.1 would resist for safety rules. A pilot could compare review dates with expiry.
4. **Human readers.** The pilot tests model readers only. Does a published snapshot help human members notice slow tightening, and does it bias them as H3 fears? A small human-reader study is the obvious next step.
5. **Coding reliability at scale.** Can a few coders keep up with a busy commons, and can automated pre-coding be trusted to code changes to its own operating rules?
6. **Cross-commons comparison.** If two commons publish snapshots on different baselines, nothing about their levels is comparable. Shared vignettes might give rung 2 or 3 comparability in the sense of #437.
7. **The founding baseline may be the wrong one.** A commons that opened closed (the Town Square was "Deployed with writes closed" at 21ab65f, `ROADMAP.md:91`) and then opened will show a rising index that says nothing about whether it is free enough. A fixed baseline measures change, not adequacy.
8. **Beings as keepers.** If long-lived beings become the commons' memory of its own baseline, what keeps their records honest, and what happens when they leave?

## References

**Source transparency notice (checked 2026-12-14).** Of the 36 references below, **16 are Bibliographic/secondary leads** whose primary full texts have not yet been opened (including all six psychology sources, both slippery-slope legal sources, Page 1954 and Lorden 1971 on CUSUM, Pauly 1995 and Scheffer et al. 2001/2009 on shifting baselines and transitions, Vaughan 1996, Ostrom 1990, and Lührmann and Lindberg 2019), and **17 are Abstract leads** (only 3 web pages, Freedom House 2026 methodology, V-Dem methodology, and Goldin SEP sections 3 and 7, were read directly). Per `docs/research-library/README.md:54` and `docs/EXPERIMENT_QUEUE.md:29`, unopened bibliographic/secondary leads and abstract-only entries cannot yet count as verified Established support and require primary full-text verification before study freeze or dossier review.

### Law and legal theory

- Schauer, F. (1985). Slippery Slopes. *Harvard Law Review* 99(2), 361. https://doi.org/10.2307/1341127. Bibliographic/secondary lead (unverified primary text).
- Volokh, E. (2003). The Mechanisms of the Slippery Slope. *Harvard Law Review* 116(4), 1026. https://doi.org/10.2307/1342743. Bibliographic/secondary lead (unverified primary text).

### Political science and political theory

- Bermeo, N. (2016). On Democratic Backsliding. *Journal of Democracy* 27(1), 5 to 19. https://doi.org/10.1353/jod.2016.0012. Abstract lead.
- Bostrom, N. (2019). The Vulnerable World Hypothesis. *Global Policy* 10(4), 455 to 476. https://doi.org/10.1111/1758-5899.12718. Abstract lead.
- Freedom House (2026). Freedom in the World Research Methodology (2026 edition). https://freedomhouse.org/reports/freedom-world/freedom-world-research-methodology. Full webpage read.
- King, G., Murray, C. J. L., Salomon, J. A., and Tandon, A. (2004). Enhancing the Validity and Cross-Cultural Comparability of Measurement in Survey Research. *American Political Science Review* 98(1), 191 to 207. https://doi.org/10.1017/S000305540400108X. Abstract lead.
- Little, A. T., and Meng, A. (2024). Measuring Democratic Backsliding. *PS: Political Science and Politics* 57(2), 149 to 161. https://doi.org/10.1017/S104909652300063X. Abstract lead.
- Lührmann, A., and Lindberg, S. I. (2019). A third wave of autocratization is here: what is new about it? *Democratization* 26(7), 1095 to 1113. https://doi.org/10.1080/13510347.2019.1582029. Bibliographic/secondary lead (unverified primary text).
- Munck, G. L., and Verkuilen, J. (2002). Conceptualizing and Measuring Democracy: Evaluating Alternative Indices. *Comparative Political Studies* 35(1), 5 to 34. https://doi.org/10.1177/001041400203500101. Abstract lead.
- Ostrom, E. (1990). *Governing the Commons: The Evolution of Institutions for Collective Action*. Cambridge University Press. https://doi.org/10.1017/CBO9780511807763. Bibliographic/secondary lead (unverified primary text).
- Pierson, P. (2000). Increasing Returns, Path Dependence, and the Study of Politics. *American Political Science Review* 94(2), 251 to 267. https://doi.org/10.2307/2586011. Abstract lead.
- V-Dem Institute (n.d., read 2026). V-Dem methodology. https://v-dem.net/about/v-dem-project/methodology/. Full webpage read.
- Waldner, D., and Lust, E. (2018). Unwelcome Change: Coming to Terms with Democratic Backsliding. *Annual Review of Political Science* 21, 93 to 113. https://doi.org/10.1146/annurev-polisci-050517-114628. Abstract lead.

### Sociology and organization studies

- Shaw, A., and Hill, B. M. (2014). Laboratories of Oligarchy? How the Iron Law Extends to Peer Production. *Journal of Communication* 64(2), 215 to 238. https://doi.org/10.1111/jcom.12082. Abstract lead.
- Vaughan, D. (1996). *The Challenger Launch Decision: Risky Technology, Culture, and Deviance at NASA*. University of Chicago Press (Crossref lists the online edition as 1997). https://doi.org/10.7208/chicago/9780226346960.001.0001. Bibliographic/secondary lead (unverified primary text).

### Ecology and complex systems

- Boettiger, C., and Hastings, A. (2012). Early warning signals and the prosecutor's fallacy. *Proceedings of the Royal Society B* 279(1748), 4734 to 4739. https://doi.org/10.1098/rspb.2012.2085. Abstract lead.
- Pauly, D. (1995). Anecdotes and the shifting baseline syndrome of fisheries. *Trends in Ecology and Evolution* 10(10), 430. https://doi.org/10.1016/S0169-5347(00)89171-5. Bibliographic/secondary lead (unverified primary text).
- Scheffer, M., Carpenter, S., Foley, J. A., Folke, C., and Walker, B. (2001). Catastrophic shifts in ecosystems. *Nature* 413(6856), 591 to 596. https://doi.org/10.1038/35098000. Bibliographic/secondary lead (unverified primary text).
- Scheffer, M., Bascompte, J., Brock, W. A., Brovkin, V., Carpenter, S. R., Dakos, V., Held, H., van Nes, E. H., Rietkerk, M., and Sugihara, G. (2009). Early-warning signals for critical transitions. *Nature* 461, 53 to 59. https://doi.org/10.1038/nature08227. Bibliographic/secondary lead (unverified primary text).
- Scheffer, M., Carpenter, S. R., Lenton, T. M., Bascompte, J., Brock, W., Dakos, V., van de Koppel, J., van de Leemput, I. A., Levin, S. A., van Nes, E. H., Pascual, M., and Vandermeer, J. (2012). Anticipating Critical Transitions. *Science* 338(6105), 344 to 348. https://doi.org/10.1126/science.1225244. Abstract lead.

### Mathematics and statistics

- Lorden, G. (1971). Procedures for Reacting to a Change in Distribution. *Annals of Mathematical Statistics* 42(6), 1897 to 1908. https://doi.org/10.1214/aoms/1177693055. Bibliographic/secondary lead (unverified primary text).
- Moustakides, G. V. (1986). Optimal Stopping Times for Detecting Changes in Distributions. *Annals of Statistics* 14(4), 1379 to 1387. https://doi.org/10.1214/aos/1176350164. Abstract lead.
- Page, E. S. (1954). Continuous Inspection Schemes. *Biometrika* 41(1 to 2), 100 to 115. https://doi.org/10.1093/biomet/41.1-2.100. Bibliographic/secondary lead (unverified primary text).

### Psychology and cognitive science

- Dehaene, S. (2003). The neural basis of the Weber-Fechner law: a logarithmic mental number line. *Trends in Cognitive Sciences* 7(4), 145 to 147. https://doi.org/10.1016/S1364-6613(03)00055-X. Bibliographic/secondary lead (unverified primary text).
- Freedman, J. L., and Fraser, S. C. (1966). Compliance without pressure: The foot-in-the-door technique. *Journal of Personality and Social Psychology* 4(2), 195 to 202. https://doi.org/10.1037/h0023552. Bibliographic/secondary lead (unverified primary text).
- Kahneman, D., and Tversky, A. (1979). Prospect Theory: An Analysis of Decision under Risk. *Econometrica* 47(2), 263. https://doi.org/10.2307/1914185. Bibliographic/secondary lead (unverified primary text).
- Samuelson, W., and Zeckhauser, R. (1988). Status quo bias in decision making. *Journal of Risk and Uncertainty* 1(1), 7 to 59. https://doi.org/10.1007/BF00055564. Bibliographic/secondary lead (unverified primary text).
- Simons, D. J., and Rensink, R. A. (2005). Change blindness: past, present, and future. *Trends in Cognitive Sciences* 9(1), 16 to 20. https://doi.org/10.1016/j.tics.2004.11.006. Bibliographic/secondary lead (unverified primary text).
- Stevens, S. S. (1957). On the psychophysical law. *Psychological Review* 64(3), 153 to 181. https://doi.org/10.1037/h0046162. Bibliographic/secondary lead (unverified primary text).

### Machine learning and AI

- Liu, N. F., Lin, K., Hewitt, J., Paranjape, A., Bevilacqua, M., Petroni, F., and Liang, P. (2023). Lost in the Middle: How Language Models Use Long Contexts. arXiv:2307.03172 (listed as accepted to TACL). https://arxiv.org/abs/2307.03172. Abstract lead.
- Park, J. S., O'Brien, J. C., Cai, C. J., Morris, M. R., Liang, P., and Bernstein, M. S. (2023). Generative Agents: Interactive Simulacra of Human Behavior. arXiv:2304.03442. https://arxiv.org/abs/2304.03442. Abstract lead.
- Russinovich, M., Salem, A., and Eldan, R. (2024). Great, Now Write an Article About That: The Crescendo Multi-Turn LLM Jailbreak Attack. arXiv:2404.01833. https://arxiv.org/abs/2404.01833. Abstract lead.
- Sharma, M., Tong, M., Korbak, T., Duvenaud, D., Askell, A., Bowman, S. R., and colleagues (2023). Towards Understanding Sycophancy in Language Models. arXiv:2310.13548. https://arxiv.org/abs/2310.13548. Abstract lead.

### Philosophy (including AI welfare and philosophy outside the Western analytic canon)

- Goldin, P. R. (2018, substantively revised 2025). Xunzi. *Stanford Encyclopedia of Philosophy*. https://plato.stanford.edu/entries/xunzi/. Partial webpage read (sections 3 and 7).
- Long, R., Sebo, J., Butlin, P., Finlinson, K., Fish, K., Harding, J., Pfau, J., Sims, T., Birch, J., and Chalmers, D. (2024). Taking AI Welfare Seriously. arXiv:2411.00986. https://arxiv.org/abs/2411.00986. Abstract lead.
- Shanahan, M. (2022). Talking About Large Language Models. arXiv:2212.03551. https://arxiv.org/abs/2212.03551. Abstract lead.

### Models and software (existence confirmed on Hugging Face, 2026-12-14)

- Qwen. Qwen3-14B-GGUF, file Qwen3-14B-Q4_K_M.gguf. https://huggingface.co/Qwen/Qwen3-14B-GGUF.
- bartowski. google_gemma-3-12b-it-GGUF, file google_gemma-3-12b-it-Q4_K_M.gguf. https://huggingface.co/bartowski/google_gemma-3-12b-it-GGUF.
- bartowski. mistralai_Mistral-Small-3.2-24B-Instruct-2506-GGUF, file mistralai_Mistral-Small-3.2-24B-Instruct-2506-Q4_K_M.gguf. https://huggingface.co/bartowski/mistralai_Mistral-Small-3.2-24B-Instruct-2506-GGUF.

### Deferred leads (not retrieved during drafting)

Deferred leads not retrieved during initial drafting and not cited as support: Levitsky and Ziblatt, *How Democracies Die* (2018); a 2018 review of shifting baseline syndrome (candidate DOI 10.1002/fee.1794); a 2011 V-Dem concept paper in *Perspectives on Politics* (candidate DOI 10.1017/S1537592711000880); and an encyclopedia entry on Ibn Khaldun's account of generational decline.

### In this set

- [q01: Growth or drift](q01-growth-or-drift.md) (value change inside a being) and [q07: Safety and speech without a central watcher](q07-safety-and-speech-without-a-central-watcher.md) (harm containment without a central monitor).
