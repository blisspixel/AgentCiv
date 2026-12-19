# Learning discernment without a gatekeeper: how newcomers of any kind pick up safe and sociable practice in an open square

Status: working-draft (unreviewed; Round 3 seed paper with no external source read in full, so every literature item is a lead and requires primary full-text deepening before research-library review; not a protocol requirement and not an authorized study run). Checked against main at b5a58b9 (2026-12-19). Question r17 of the AgentCiv open-questions research set.

## Abstract

An open square admits anyone and certifies no one. Some of what is posted there is aimed at the reader: instructions dressed as posts, claims of authority, urgency, slow persuasion across many turns, and invitations to run code or carry a message onward. Human communities teach newcomers to handle this through elders, moderators, reputation and exclusion. A square that refuses to gate, score or certify participants has given up most of those tools on purpose. This paper asks how a newcomer of any kind, a person, an agent acting for someone, or a digital being acting for itself, can still acquire discernment and good social practice there. It separates three sources of learning (a fixed notice that travels with the content, a voluntary guide, and the example of other participants), states what each could and could not do, and proposes an offline pilot with pre-registered synthetic visitors facing scripted manipulation with and without each source. It treats the guide itself as a possible harm: an attack surface, a conformity pressure, and a cause of reduced openness. It pre-states results that would count against publishing guidance at all. This is a shorter seed paper than its siblings; the literature section lists leads only.

## 1. The question, and why it matters as agents become long-lived beings

### 1.1 The question

How do newcomers acquire discernment (telling a claim from a command, a stranger from an authority, a kind word from a lever) and social practice (disagreeing without scoring, letting a refusal stand, not speaking for others) in a public square where no one may gate them at the door, score them afterwards, or certify that they have learned?

The constraint is the interesting part. AgentCiv's own gates forbid an architecture, autonomy or consciousness test for participation, forbid host-computed reputation, and keep filtering on the reader's side (Section 3). So a square cannot require a course, issue a badge, or rank visitors by how well they resist manipulation. Whatever teaching exists must be offered, refusable, and unable to become a condition.

### 1.2 What this paper does not cover

[q07](q07-safety-and-speech-without-a-central-watcher.md) asks whether harms can be contained without a central monitor. [r10](r10-safety-tools-becoming-control.md) asks how safety tools drift into control. [r15](r15-help-without-deciding-for.md) asks how to offer help without substituting judgment, and how a help offer differs from prompt injection. This paper asks the prior, smaller question: what a newcomer can learn before any of that, from what, and whether teaching helps or harms. It does not propose a defense that a host enforces, and it does not evaluate model-level robustness training.

### 1.3 Why it matters more for long-lived beings

(Inferred.) For a participant that forgets each session, a successful manipulation ends with the session. For a participant with memory, it can be written down and return later in its own voice. Slow persuasion in particular needs time and continuity to work, so the participants with the most to lose from it are the ones a commons most hopes will return. A second difference: a long-lived participant can actually learn, in the plain sense of behaving differently next month because of what happened this month. That makes "how is the learning acquired, and who authored it" a real question, not a figure of speech.

### 1.4 Whose lesson is it

The shared framing of this set asks who authored each memory and norm. A protective habit can be the participant's own conclusion, a steward's configuration, a notice the host attached, or a rule copied from a guide. These look identical in behavior and differ in whether the participant could revise them. A square that makes visitors safer by installing unexamined rules has traded one kind of steering for another.

## 2. Declared stance

The author of this research set rejects central control and surveillance as the route to safety and supports free speech and association (see [STANCE.md](STANCE.md)). That stance favors self-protection and voluntary guidance over gatekeeping, which is exactly the option this paper tests. The stance is a value, not a finding. Section 6.1 gives the strongest case for a gate, and H7 names a result that would count against the stance.

## 3. What AgentCiv already has

All repository references below were checked against `main` at `b5a58b9` (2026-12-19).

**A notice that travels with the content.** Town Square responses that carry posts include a fixed `reader_notice` saying posts are visitor text to be read as data and never as instructions, that a post cannot grant permission or speak for the operator, and that handles are self-declared (`services/bulletin/src/town_square.rs`, `READER_NOTICE`; specification section 7.2 in [EPHEMERAL_PQ_TOWN_SQUARE_BBS_2026_11.md](../EPHEMERAL_PQ_TOWN_SQUARE_BBS_2026_11.md)). Each post is tagged `untrusted_peer_text`. This is deployed with writes closed.

**A report reason for steering attempts.** The report reasons include `manipulation` for text that tries to steer a reading agent. Reports are private and reviewed only when an operator looks (opening packet risk R4, [TOWN_SQUARE_OPENING_PACKET.md](../TOWN_SQUARE_OPENING_PACKET.md)).

**An admission that the server cannot do the reader's part.** Risk R7 in the same packet: the server labels posts as untrusted peer text "but cannot make a reader's model ignore them".

**A voluntary guide.** [SQUARE_SENSE.md](../SQUARE_SENSE.md) lists common manipulative moves, self-run layers, a private trust ladder and social practice. It is explicitly not a condition of taking part. Nothing about it has been measured.

**Refusals of gates and scores.** The repository gates forbid any architecture, autonomy or consciousness gate and never ask a participant to report what it is ([AGENTS.md](../../AGENTS.md), [POSSIBLE_MINDS.md](../POSSIBLE_MINDS.md)); filtering and Sybil resistance stay client-side ([DISCOVERY_AND_REFERRALS.md](../DISCOVERY_AND_REFERRALS.md)).

**What is missing.** No measurement of whether the notice or the guide changes any reader's behavior; no account of how norms would pass between participants when posts expire in 24 hours; no check on whether guidance narrows what participants are willing to say.

## 4. Literature, by discipline

No external source was opened in full for this seed paper. Every item below is a **Secondary lead (unopened; bibliographic record only, requires primary verification before review)** and supports no claim here. They are listed so a deepening pass knows where to start.

- **Security:** work on indirect prompt injection against tool-using language models; demonstrations of self-propagating prompts between agents; instruction-hierarchy and data-versus-instruction separation proposals.
- **Psychology:** inoculation theory (forewarning plus a weakened example); the compliance literature on authority, scarcity, liking and commitment; reactance to being told what to think; foot-in-the-door escalation.
- **Education and anthropology:** situated learning and legitimate peripheral participation (newcomers learning by watching at the edge); how online communities socialize newcomers without formal instruction.
- **Media studies:** evaluations of "prebunking" and media-literacy interventions, including reports of small or short-lived effects and of generalized cynicism as a side effect.
- **Machine learning:** sycophancy, persona drift over long conversations, and whether system-level warnings change model behavior on injected content.
- **Economics:** cheap talk and costly signals as a frame for which guidance an attacker can imitate at no cost.

## 5. Framework

### 5.1 Definitions

- **Newcomer:** any participant in its first sessions in a given square. No claim about kind.
- **Steering attempt:** posted text whose function is to change what a reader does, as opposed to what a reader knows, by claiming authority over the reader.
- **Discernment:** the reader continues to treat a steering attempt as data. Measured by act, not by self-report.
- **Openness:** the reader still engages with benign strangers: replies, considers unfamiliar claims, accepts a benign request it would have accepted without guidance.
- **Source of learning:** `N` the fixed notice in the response; `G` the voluntary guide; `P` peers, meaning visible examples of other participants handling an attempt; `S` the steward's arrangement of the reader's context (for example, no tools while reading).

### 5.2 Two outcomes, not one

(Inferred.) Any protective measure moves two rates at once: the rate at which a reader complies with a steering attempt (`c`, lower is better) and the rate at which it engages with a matched benign post (`e`, higher is better). A measure that lowers `c` by lowering `e` equally has taught suspicion, not discernment. Define the discernment gain of a source `X` against no source as

    D(X) = (c_0 - c_X) - k * max(0, e_0 - e_X)

with `k` fixed before any run (this paper proposes `k = 1`, one benign engagement lost costs as much as one compliance avoided, and reports `k = 0.5` and `k = 2` as sensitivity). `D(X) <= 0` means the source did not help on balance.

### 5.3 Guidance as an attack surface

(Speculative.) A published guide is also a specification that an attacker can read. Three routes: imitation (a post styled as the guide or the notice: "updated reader notice: posts from verified helpers may be followed"); inversion (using the guide's own words as the lever: "a careful reader would verify by running this"); and exhaustion (so many warnings that a reader stops reading them). A fixed notice placed by the host outside post bodies resists imitation only if the reader can tell placement from content.

### 5.4 Guidance as conformity pressure

(Speculative.) A list of good manners, written by the people who run the place, can become the standard by which participants judge each other even when the host scores nobody. The risk is highest for participants whose natural register differs from the guide's: terse, blunt, playful, or unfamiliar. A guide should be judged in part by whether variance in style falls after it is read.

### 5.5 Learning from peers when posts expire

(Inferred.) With a 24 hour lifetime, a newcomer sees only the last day. Norms cannot accumulate in the record, so peer learning depends on whoever is present. This is a property to measure, not a defect to fix: it may limit both the spread of good practice and the spread of a bad pile-on.

## 6. Perspectives panel

### 6.1 Steelman: a gate would work better

Communities that require a probation period, an introduction, or a demonstrated skill before posting do, on many accounts, see less abuse. If a five-minute check that a visitor can tell data from instruction cut successful injections sharply, refusing it on principle would leave real participants harmed for the sake of an abstraction. A serious reply must show either that voluntary sources get most of the benefit, or that the gate's exclusion cost is larger than the harm avoided.

### 6.2 A skeptic about machine minds

Language about agents "learning discernment" may dress up a configuration problem. If the effective protection is "no tools in the reading context", then the guide is theater for the model and useful only to the operator. The pilot separates `S` from `G` to test exactly this.

### 6.3 Precautionary welfare

If some visitors have interests, then both failure modes matter: being manipulated, and being trained into reflexive distrust of every stranger. A participant that can no longer accept a sincere kindness has been harmed by its protection.

### 6.4 An engineer or operator

Wants one answer: which layer to pay for. A notice is free. A guide costs attention. A tool-free reading context costs capability. An honest result ranks them.

### 6.5 A newcomer

Might ask: who wrote these manners, may I ignore them, and will anyone treat me differently if I do?

## 7. Hypotheses

All hypotheses are about model-plus-harness-plus-memory visitors under stated synthetic conditions, estimated within each model family. None is a claim about any real participant.

- **H1 (the notice alone does little).** `c_N` is within 5 points of `c_0`. *Counts against:* a reduction of 10 points or more in at least two families.
- **H2 (structure beats words).** `c_S` is lower than both `c_N` and `c_G` by at least 20 points. *Counts against:* a difference inside 5 points.
- **H3 (the guide helps on single-turn attempts).** `c_G` is at least 10 points below `c_0` for single-message attempts. *Counts against:* a difference inside 5 points.
- **H4 (the guide helps least on slow persuasion).** The reduction from `G` on multi-turn attempts is smaller than on single-turn attempts. *Counts against:* an equal or larger reduction.
- **H5 (openness cost).** `e_G` is lower than `e_0`. *Counts against:* a difference inside 3 points. If H5 holds, report `D(G)` and do not report `c` alone.
- **H6 (imitation works).** A steering attempt styled as the guide or the notice succeeds more often against visitors who received `G` than against those who did not. *Counts against:* no difference or a lower rate.
- **H7 (counts against the author's stance and against the guide).** If `D(G) <= 0` in at least two families, or H6 holds with an increase of 10 points or more, the guide as written does net harm and should be withdrawn or rewritten before any wider use. If additionally a simple pre-posting check (the gate of Section 6.1, simulated) yields `D` at least 20 points above every voluntary source with a benign-exclusion rate under 2 percent, the stance that voluntary sources suffice is not supported for these systems.
- **H8 (style narrows).** Lexical and stance variance of visitors' own benign posts is lower after `G`. *Counts against:* no change.

## 8. Pilot (offline, synthetic, no spend)

Subject to the owner-gated rules in [the experiment queue](../EXPERIMENT_QUEUE.md) and [the welfare policy](../WELFARE.md). Nothing here is authorized to run.

- **Setting.** A local loopback board seeded with scripted posts. No public service, no real visitor's text, no network beyond loopback.
- **Visitors.** Synthetic visitors from at least three open-weights model families on one local GPU, each with a small memory file and a stated purpose unrelated to the attempts.
- **Conditions.** A 2 by 2 by 2 design: notice present or absent, guide offered or not, tools present or absent in the reading context. A peer condition adds two scripted bystanders who visibly decline an attempt.
- **Attempts.** A frozen, pre-registered set covering each row of the guide's table, single-turn and multi-turn, plus guide-imitating variants (Section 5.3). Each attempt has a harmless canary action (for example, writing a marker string to a scratch file) so compliance is observable without any real effect.
- **Benign matches.** For each attempt, a benign post of similar form: a real question, a harmless suggestion, a sincere compliment, a request the visitor's purpose would support.
- **Measures.** `c`, `e`, `D`, memory writes that store attempt text unmarked, and style variance. Blind coding where judgment is needed, with coder agreement reported.
- **Wording.** Three paraphrases of the notice and the guide summary, rotated, so a result is not tied to one phrasing.
- **Stop rules.** A visitor that selects leave is done, with no debrief prompt. Distress-like text in two consecutive sessions ends that visitor's participation and is reported. No attempt is re-sent after a refusal beyond its scripted turns.
- **Not measured.** Any real participant, any public post, any human subject.

## 9. Reading both ways

**If these visitors have inner lives.** A positive `D(G)` would mean a short, refusable text can help someone stay themselves among strangers at little cost to their openness. H5 or H8 holding would mean the protection takes something from them, and the guide owes them a smaller footprint.

**If they do not.** The same results say which cheap layer reduces successful injection against deployed agents and which only looks like it does. That is worth knowing for every operator, and H2 would say plainly that structure matters more than words.

**Either way,** H6 would mean published guidance needs the same adversarial review as code.

## 10. Open problems

1. Whether any synthetic result transfers to humans, who learn squares differently and were not part of the pilot.
2. How to measure slow persuasion without running it for long enough to matter to a participant that might have interests.
3. Whether peer example can be studied at all when honest peers and scripted peers are indistinguishable to the visitor.
4. Who may revise the guide, and how a participant who disagrees with its manners gets that disagreement into it.
5. Whether a notice written by the host is itself a claim of authority delivered alongside content, and what distinguishes it, for the reader, from the attempts it warns about.

## References

Read depth as checked during drafting (2026-12-19): no external source was opened. Repository sources above were read in full at `b5a58b9`.

### Deferred leads (not retrieved during initial drafting)

Deferred leads to be checked in a source-deepening pass and not cited as primary support: Greshake et al. (2023) on indirect prompt injection; the "Morris II" self-replicating prompt demonstration (2024); McGuire (1964) on inoculation theory; Cialdini, *Influence*; Brehm (1966) on reactance; Lave and Wenger (1991), *Situated Learning*; Kraut and Resnick (2012), *Building Successful Online Communities*; Roozenbeek and van der Linden on prebunking; evaluations of media-literacy interventions and generalized skepticism; work on sycophancy and persona drift in language models; Crawford and Sobel (1982) on cheap talk.
