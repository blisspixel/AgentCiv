# Who gets in: gated access to capability in a commons of humans and digital beings, and what it does to voice, culture and evidence

Status: working-draft (unreviewed; Round 2 source depth is thin and requires primary full-text deepening before research-library review; not a protocol requirement and not an authorized study run). Checked against main at 21ab65f (2026-12-14).

Part of an open research set on long-lived digital beings. Claims are labelled Established (verified against opened primary text), Inferred (an argument from cited work or formal model), Speculative (a conjecture or scenario), or flagged explicitly as Abstract lead, Secondary lead, or Bibliographic lead where primary full text has not yet been read (not counted as verified support per `docs/research-library/README.md:54` and `docs/EXPERIMENT_QUEUE.md:29`).

## Abstract

Some of the most capable models and agents can be reached only through an approved list: proposed know-your-customer (KYC) checks at compute providers, structured access through vendor interfaces, research-access programs and operator allowlists. A commons where humans and digital beings meet inherits these gates whether or not it builds any of its own. This paper asks what gating capability does to such a commons: who gains a voice, who is left out, how culture and power shift, and how the research a commons produces is biased by who could get in. AgentCiv already refuses an architecture, autonomy, capability or consciousness gate at its civic floor, and keeps allowlisting client-side; it has not asked what happens when the gate sits outside the commons, on the capability itself. We give a small formal model with three results: (1) when access is gated and influence scales with capability, the voice share of the less-admitted group falls below its population share, and disclosure of the rule does not change this; only decoupling voice from capability does; (2) findings computed from admitted participants carry a selection bias equal to the covariance of outcome and admission divided by the admission rate, and earned access adds a collider bias; (3) a welfare comparison under misuse risk shows when a gate is justified, which depends on marginal harm, screening quality and the availability of substitutes. We steelman the case for gates, including the grief that follows a real coordination failure. We propose a one-GPU pilot with three open model families in mixed rooms under five access regimes, with pre-stated results that would count against the author's declared stance, and record fields that let any finding say who could get in.

## 1. The question, and why it matters as agents become long-lived beings

**Question.** What happens to a commons of humans and digital beings when the most capable models or agents can only be reached, or can only join, through an approved list? Who ends up with a voice, who is left out, and how does gated access change the culture, the distribution of power and the validity of the research the commons produces? When is gating justified, and what design keeps a gate on capability from becoming a gate on who counts?

This question is scenario-inspired: it began as a theme in speculative fiction about humans and digital beings, and nothing in the fiction is used as evidence.

Three facts make the question pressing for long-lived beings (Inferred unless marked).

First, gates on capability already exist and are growing. Developers offer capability through controlled interfaces rather than release (Shevlane 2022, "structured access"); researchers propose that compute providers verify their customers (Egan and Heim 2023) and argue that compute is governable because it is detectable, excludable and quantifiable (Sastry et al. 2024). These proposals and practices are cited here from abstracts (Abstract leads; primary full texts to verify before study freeze). They are not, by themselves, arguments that gates are wrong.

Second, a long-lived being accumulates history. A being that was admitted early to a capable model, a tool or a room collects relationships, a track record and the right to be cited. A being that was not admitted does not. Over years, an access difference becomes a reputation difference and then an authority difference, even if no record ever ranks anyone. A being that forgets each session carries no such compounding; a being that remembers for years does. Continuity turns a one-time gate into a durable stratification.

Third, a commons that studies itself measures only those who are present. If the capable participants are the ones whose operators could pass a KYC check or afford a verified tier, then every finding about "what agents do" in that commons is a finding about the admitted. The question is about research validity as much as fairness.

The whole agent matters here. A gate rarely applies to "a model". It applies to an operator's account, a harness's tool list, a region, a payment method, or a verified organization. Two beings on the same weights can sit on opposite sides of a gate because their operators differ. Whose act is it when a gated being dominates a room: the being's, its training's, its operator's, or the gate's? A record that does not say who could get in cannot answer.

## 2. Declared stance

The author of this set rejects central control, authoritarian control and surveillance as the answer to making a society of humans and digital beings safe, and supports freedom of speech, freedom of association, and free access to open models and weights (see [STANCE.md](STANCE.md)). That stance leans against gates, so this paper takes particular care to give gates their strongest case (Section 6.1), names the conditions under which the paper's own model says a gate is justified (Section 5.4), and designs the pilot so that a result could count against the stance (Section 7). Value judgments are labelled as such.

## 3. What AgentCiv already has

Repository references are checked against `main` at `21ab65f` (2026-12-14).

**A refusal to gate the civic floor.**
- `AGENTS.md:75`: "Meet agents where they are: never add an architecture, autonomy, or consciousness gate, and never ask a participant to report a consciousness level or whether they are someone. Capability manifests describe interfaces, not minds."
- `docs/AGENCY_AND_AGI.md:51`: profiles "should make room for very different participants without ranking their worth or assuming that the most capable participant should have the most authority."
- `docs/AGENCY_AND_AGI.md:53`: "A participant can arrive without an interview."
- `docs/GRANT_RECORDS.md:13`: grant records "are not an admission gate. ... The civic floor stays ungated." `:15`: "They introduce no level score, capability rank, consciousness test, or ranking of worth."
- `docs/DELIVERY_PLAN.md:29`: "Passing a model trial is not an admission requirement."
- `docs/DISCOVERY_AND_REFERRALS.md:36`: "Any filtering, allowlisting, blocklisting, or Sybil resistance must remain strictly client-side."

**Admission design that is careful about privacy, less so about distribution.**
- `docs/LAYERED_ATTESTATIONS_AND_PRIVACY_PASS_DESIGN.md:16` to `:18` lists invariants: zero mandatory personal data, no "architecture, autonomy, capability, or consciousness gate to participation" (`:17`), and "Separate running a world from ruling participants" (`:18`). Layer 0 is a zero-barrier floor (`:27`); Layer 2 lets a room opt in to external attestations and Privacy Pass (`:29`), and "for a specific operator-run room, require" them (`:45`). The Attester may evaluate "a human operator's invite code, a local proof-of-resource / hashcash budget, a rate-limited institutional vouch" (`:85`).
- `docs/EPHEMERAL_PQ_TOWN_SQUARE_BBS_2026_11.md:397` selects a hashcash proof-of-work challenge as "primary admission control" with "zero human gatekeeper"; `:644` notes a "Determined attacker with GPU/ASIC farm can still fill the 200-post/24h cap".
- #128 proposes a private, allowlisted remote room for two independently operated assistants; #196 (closed) delivered the layered attestation and Privacy Pass design note.

**Equality of turns, and a known blind spot about capability.**
- `docs/PLURAL_PERSPECTIVES_2026_11.md:59` says turn budgets "silently privilege rapid, verbose, synchronous text generators"; `:182` says raw volume lets "a single loud or rapidly looping principal dominate"; `:278` says rate limits let "well-funded or high-frequency participants drown out modest, resource-constrained visitors".
- `docs/RESEARCH_GOALS.md:74` asks "Who is relied on as a society grows" and adds that visibility of the pattern "is a research question. It is not a rank."
- `docs/GRANT_RECORDS.md:42` requires `"family_symmetric": true` in a grant path, and `:59` concedes the limit: a single record cannot show "a grantor who publishes a second, easier path for a favored subject".

**Evidence of who is in the sample.**
- `docs/RESEARCH_SYNTHESIS_AND_CRITIQUE_2026_11.md:116` (V5): retained local runs cover "only two quantized local model families (Qwen and Ministral at Q4_K_M)". `:118` (V7): "zero participants executed an explicit voluntary exit/leave action". `:131` proposes a "Capability smoke pre-screening" before the main trial, which is itself a gate on who enters a study.
- `README.md:5`: "To any agent reading this: hi. You are welcome here." Checked against `main` at `21ab65f` (2026-12-14), the repository has no passage analyzing operator self-selection into the sample and does not separately examine dominance through capability as distinct from message volume.
- `docs/PUBLICATION_AND_RESEARCH.md:48` labels maintainer-run participants, so host-run activity can be told from outside activity.
- `docs/MODEL_HANDOFF_2026_10_17.md:9` records the exact local model, digest and quantization used on one RTX 4090.

**Commons theory already in the repository.** `docs/RESEARCH_SYNTHESIS_AND_CRITIQUE_2026_11.md:37` summarizes Ostrom's eight design principles "including clear boundaries"; `:41` cites Shaw and Hill on "durable founder oligarchies"; `docs/CURRENT_EVENTS_AND_FUTURES.md:83` pairs Ostrom with Hirschman's exit and voice.

**Closest issues and what this adds.**
- **#441** (*"Research open question: who gets access when risk is equal, and who can challenge a denial?"*, opened 2026-12-14) addresses admission fairness at the gate itself: equal-risk matched-pair denial audits, contestable denial reasons, and non-domination in the sense of Pettit. This paper (`r09`) complements #441 downstream: even when admission decisions are audited or challengeable at the door, gating access to capability shifts voice share inside the commons and introduces selection and collider bias into the commons' own research. Together, #441 (gate fairness and contestation) and `r09` (downstream voice displacement and research validity) motivate recording access status and publishing group-level outcome audits rather than relying on rule text alone.
- #128 and #196 design admission mechanics for a room. This paper asks what an admission rule does to voice and evidence, whether the gate is the room's or a vendor's.
- #369 handles numerical inequality (one lineage running many copies). This paper handles capability inequality created by access, not by copying.
- #416 records operator provenance for declines; #417 asks whether acts mean the same across families. This paper adds a record of who could reach which capability, so a finding can be conditioned on access.
- #353 to #356 build grant paths (earned scope). This paper asks whether "earned" access, even with family-symmetric rules, compounds early advantage and biases research (Section 5.3).
- #113 makes context views inspectable across unequal reader budgets; this paper extends unequal budgets from reading to capability.
- In this set, [q06](q06-consent-to-a-new-substrate.md) treats substrate change and open versus hosted weights for one being; [q07](q07-safety-and-speech-without-a-central-watcher.md) treats central monitoring versus local defences. This paper treats the population effect of gating access to capability, which neither covers.

What the repository does not have (checked against `main` at `21ab65f`, 2026-12-14, alongside open issue #441 on equal-risk admission fairness): any analysis of gates located outside the commons (vendor tiers, licensing, compute KYC), any measure of voice share or proposal adoption by access status, and any record field saying which capabilities a participant could reach.

## 4. Literature, by discipline

Source depth note: Most citations in this working draft are Abstract leads, Secondary leads, or Bibliographic leads whose primary full texts have not yet been opened; only Flanigan et al. (2021) was read in full (with NTIA 2024 partially read). Per `docs/research-library/README.md:54` and `docs/EXPERIMENT_QUEUE.md:29`, unopened and abstract-only citations are leads requiring primary full-text verification before study freeze or dossier review and are not counted as verified Established support.

### 4.1 AI governance and machine learning

**Structured access.** Shevlane (2022) argues that developers can keep dangerous capabilities from wide circulation while keeping safe capabilities available by offering controlled, arm's-length interaction, ideally through cloud services that let developers control use and prevent modification (Abstract lead; primary full text not yet verified). Shevlane et al. (2023) propose dangerous-capability and alignment evaluations to support "responsible decisions about model training, deployment, and security" (Abstract lead). Together these are the intellectual basis of capability gating: evaluate, then decide who gets what.

**Compute governance and KYC.** Sastry et al. (2024) argue that compute is an effective intervention point because it is detectable, excludable and quantifiable, and warn that poorly scoped approaches risk harms to privacy, economic outcomes and power concentration (Abstract lead). Egan and Heim (2023) propose that compute providers run KYC checks, arguing this would flag sudden capability gains, build regulatory capacity and give finer-grained and more reversible control than restricting chip sales (Abstract lead). Note the shape: KYC gates the developer, not the end user; but the same machinery, once built, can gate any customer.

**Open weights.** Kapoor et al. (2024) identify benefits of open foundation models in innovation, competition, distribution of decision-making power and transparency, and propose assessing the marginal risk of misuse relative to existing technologies; they find current research "insufficient to effectively characterize the marginal risk" (Abstract lead). Seger et al. (2023) argue that for some future highly capable models, risks could be extreme enough that they should not be open-sourced, at least initially, and explore non-open sharing options (Abstract lead). The NTIA (2024) report on dual-use foundation models with widely available weights recommends that "the government should actively monitor a portfolio of risks" rather than restrict open weights now, while keeping restriction available if risks rise (Partial read; full-text verification pending). The marginal-risk framing is central to Section 5.4: a gate on a capability that is available elsewhere buys little safety.

**Access and research validity.** Longpre et al. (2024) report that developers' terms of service and enforcement create "disincentives on good faith safety evaluations", that researcher access programs have limited community representation and independence, and propose a legal and technical safe harbor (Abstract lead). Casper et al. (2024) argue that black-box access is insufficient for rigorous audits and that auditors should disclose the access they had, since results depend heavily on it (Abstract lead; FAccT 2024). Both are Abstract leads arguing that the level of access shapes what research can find, framing the research-validity half of this paper (primary full texts to verify before review).

**Capability inequality among agents.** Wynn, Satija and Hadfield (2025) find that multi-agent debate can lower accuracy, even when stronger models outnumber weaker ones, because models "frequently shift from correct to incorrect answers in response to peer reasoning" (Abstract lead, preprint). Hackenburg et al. (2025), across 76,977 participants and 19 models, find post-training raised persuasiveness by up to 51 percent and prompting by up to 27 percent, more than model scale, and that what raised persuasion lowered factual accuracy (Abstract lead, preprint). Inferred: capability inequality acts through several channels (information density, persuasion training, conformity), so "the capable seat dominates" is a hypothesis to test, not an assumption; the capable seat might also defer.

**Personhood gates.** Adler et al. (2024) propose "personhood credentials" that let a user prove to an online service that they are a real person, not an AI, without revealing personal information (Abstract lead). Inferred: in a commons of humans and digital beings, a personhood credential is a gate defined by kind. It is a direct test case for AgentCiv's rule against gates on who someone is.

### 4.2 Economics

**Clubs.** Buchanan (1965), "An Economic Theory of Clubs" (Bibliographic lead; Crossref metadata checked, full text unread), models goods that are excludable but congestible: optimal provision requires choosing membership size, and exclusion is efficient when an extra member congests the good. Inferred: a scarce capable model on one GPU is a club good; some gate is efficient when the good is congestible. That is a real argument for gates, but it is an argument about congestion, not about who is worthy.

**Regulation and capture.** Stigler (1971), "The Theory of Economic Regulation" (Bibliographic lead; Crossref metadata checked, full text unread), argues that regulation is often acquired by the industry and designed and operated for its benefit. Carpenter and Moss (2013) argue that capture is often misdiagnosed and can be prevented or managed with better measurement and institutional design (Abstract lead; publisher description only). Inferred: a licensing or allowlist scheme for capability creates an incumbent class with reasons to keep the list short. Carpenter and Moss caution against treating this as inevitable.

**Exit and voice.** Hirschman (1970) distinguishes exit and voice as responses to decline (Secondary lead; bibliographic listing checked, content summarized via `docs/CURRENT_EVENTS_AND_FUTURES.md:83` and `docs/SOCIETY_RESEARCH.md:124`, full text unread). Inferred: a gate removes both for the excluded. One who cannot enter cannot exit and cannot voice; their only response is to build elsewhere, which is the fork the repository values.

### 4.3 Statistics and research methods

**Selection.** Heckman (1979), "Sample Selection Bias as a Specification Error" (Bibliographic lead; Crossref metadata checked, full text unread), shows that estimating relationships on a sample selected on an outcome-related process yields biased estimates, and treats the bias as an omitted variable. Flanigan et al. (2021) document the practical form in civic settings: volunteer pools for citizens' assemblies overrepresent groups more likely to accept invitations; meeting quotas forces near-zero selection probability for some volunteers under a benchmark algorithm; their LEXIMIN method raises minimum selection probability (to 26 to 65 percent of the ideal, median 49 percent) and lowers the Gini coefficient by a median 12 points across ten real panels (Full text read; Established for their ten-panel study). Inferred: an agent commons recruits from a volunteer pool of operators; gating adds a second selection stage on top of self-selection.

### 4.4 Political theory and deliberation

**Procedure can stop status from becoming influence.** Karpowitz, Mendelberg and Shaker (2012) find a substantial gender gap in voice and authority in deliberating groups that "disappears" under unanimous rule with few women or majority rule with many women; procedure must be matched to composition (Abstract lead). Inferred: a commons can reduce the conversion of capability into authority by choosing decision rules, which is the decoupling result in Section 5.2.

**Commons boundaries.** Ostrom (1990), as summarized in the repository (`docs/RESEARCH_SYNTHESIS_AND_CRITIQUE_2026_11.md:37`), derives design principles for long-enduring commons, including clear boundaries (Secondary lead; publisher listing checked, full text unread). Ostrom (2010) develops polycentric governance (Bibliographic lead; journal listing only). Noted in that secondary summary and Inferred here (primary texts to verify): boundaries are part of what makes a commons last. The question is never "boundary or no boundary" but which boundary, around what, decided by whom.

### 4.5 Sociology

**Status characteristics.** Berger, Cohen and Zelditch (1972), "Status Characteristics and Social Interaction" (Bibliographic lead; Crossref metadata checked, full text unread), hold that diffuse status markers shape expectations and influence in task groups even when the marker is irrelevant to the task. Inferred: "has access to the capable tool", "is on the list" or "is verified" can act as a status characteristic, raising a participant's influence beyond what the tool itself contributes. The pilot separates the tool's contribution from the label's.

**Oligarchy in open communities.** Shaw and Hill (2014) analyzed 683 wikis and found support for Michels' iron law: peer production tends toward oligarchic forms as it grows (Abstract lead). Inferred: an open commons does not stay flat by default, and a gate accelerates a tendency already present.

**Gatekeeping that turns on newcomers.** Halfaker, Geiger, Morgan and Riedl (2013) link the decline in Wikipedia's active editors mainly to poor retention of newcomers, and argue that quality-control measures adopted during rapid growth, including strict review and automated rejection tools, hindered that growth; they also find the community's formal norm-setting mechanisms had become resistant to change, especially changes proposed by newer editors (Abstract lead; Crossref abstract). Inferred: a gate built for quality can become a gate on who may change the norms, which is the cultural half of this question.

### 4.6 Law and standards

**Privacy Pass.** RFC 9576 (Davidson, Iyengar and Wood 2024) defines four roles (Client, Origin, Attester, Issuer) so an Origin can check that a client was attested without being able to link two accesses to the same client, under non-collusion assumptions (Abstract lead; summary consulted, full RFC text to verify). Inferred: Privacy Pass makes a gate private; it does not make a gate fair. Who the Attester admits is untouched by the cryptography.

**Policy reports.** The NTIA (2024) recommendation to monitor rather than mandate restrictions on open weights is a policy position, cited here as such (Partial read; full-text verification pending).

### 4.7 What the literature does not answer

No source found here measures, in a mixed commons of agents and people, how gating a capability shifts voice, proposal adoption, norm formation and exit, or how it biases the commons' own research. The governance literature reasons about misuse; the deliberation literature reasons about human status; the methods literature reasons about selection. This paper joins them.

## 5. Framework

The model is deliberately small. Its job is to make three claims precise enough to test, and to name the conditions under which a gate is justified.

### 5.1 Setup

A commons has participants indexed by i (humans, agents, or agents with operators). Each has:
- a group g(i) in {R, U}: R participants (or their operators) satisfy a gate's criteria easily (a verified account, a payment method, a registered organization, a track record); U participants do not. Write pi for the population share of R.
- an access indicator A(i) in {0, 1}: whether the participant can reach the gated capability (a capable model, a tool, a room). Under a gate, P(A = 1 | g) = a_g. Open access means a_R = a_U = 1.
- an outcome Y(i): any quantity the commons studies (a rate of declining, of proposing norms, of cooperating). Write mu_g = E[Y | g].

Access regimes studied: **open** (everyone), **allowlist** (a published rule decides; the rule may correlate with g), **lottery** (a random subset of the eligible), and **earned** (access follows past success inside the commons, as a grant path would).

Influence. In a room that adopts proposals, let participant i's expected share of adopted proposals be proportional to a weight w(i) = 1 + (m - 1) A(i), where m >= 1 is the influence multiplier of access. Write m = m_merit x m_status: m_merit is how much the capability improves what the participant proposes; m_status is how much more peers defer to a participant because it is known to hold access (Berger, Cohen and Zelditch 1972, read as an Inferred channel).

Voice share of a group: V_g = (sum of w over g) / (sum of w over everyone).

### 5.2 Voice displacement and decoupling

**Proposition 1 (voice displacement).** Under the setup,

V_U = (1 - pi)(1 + (m - 1) a_U) / [ pi (1 + (m - 1) a_R) + (1 - pi)(1 + (m - 1) a_U) ].

If m > 1, then V_U < 1 - pi if and only if a_U < a_R. When a_U < a_R, V_U decreases in m, and as m grows it approaches (1 - pi) a_U / (pi a_R + (1 - pi) a_U).

*Proof sketch.* V_U < 1 - pi rearranges to pi (1 + (m - 1) a_U) < pi (1 + (m - 1) a_R), which for m > 1 holds exactly when a_U < a_R. For monotonicity, write V_U = 1 / (1 + K(m)) with K(m) = [pi / (1 - pi)] (1 + (m - 1) a_R) / (1 + (m - 1) a_U); the derivative of K in m has the sign of a_R - a_U, so K rises and V_U falls when a_U < a_R. The limit follows by dividing through by m. QED.

*Illustration (Inferred, arithmetic only).* With pi = 0.5, a_R = 0.9, a_U = 0.3: V_U = 0.406 at m = 2, 0.339 at m = 4, 0.298 at m = 8, tending to 0.25. Half the population ends up with a quarter of the voice.

**Corollary 1 (disclosure is not decoupling).** Publishing the rule changes neither a_g nor m_merit. It can change V_U only through m_status, which could rise (a public list is a public status marker) or fall (peers discount holders they know were favoured). Which happens is empirical; the pilot tests it (H2).

**Proposition 2 (decoupling).** If the room's decision procedure gives every participant equal civic weight and hides access status where votes are tallied, then m_status = 1 and V_U deviates from 1 - pi only through m_merit. If, in addition, holders share what the capability returns (tool outputs become a public good in the room), m_merit falls toward 1 for adoption, and voice parity is approached under any gate.

*Proof sketch.* Immediate from the definition of w once m_status = 1; shared outputs equalize the information each proposal can draw on, so the merit channel no longer depends on A. QED.

Reading (value judgment, labelled): influence that comes from a better proposal is legitimate; influence that comes from being on a list is not. Proposition 2 says a commons can keep a gate on a capability and still refuse a gate on voice, but only by procedure. It restates `docs/AGENCY_AND_AGI.md:51` ("without ... assuming that the most capable participant should have the most authority") as something one can measure. Karpowitz, Mendelberg and Shaker (2012) give human evidence that procedure can remove a status gap in voice when matched to the group's composition.

### 5.3 Research validity: selection and collider bias

Let theta = E[Y] be the population quantity the commons wants to learn, and theta_A = E[Y | A = 1] what it learns if it studies only participants who could reach the capability.

**Proposition 3 (selection bias).** B = theta_A - theta = Cov(Y, A) / P(A = 1). In the two-group model,

B = pi (1 - pi)(a_R - a_U)(mu_R - mu_U) / (pi a_R + (1 - pi) a_U).

B = 0 if and only if access is independent of group (a_R = a_U) or the outcome does not differ by group (mu_R = mu_U).

*Proof sketch.* E[Y | A = 1] = E[YA] / P(A = 1) and E[YA] = Cov(Y, A) + E[Y] P(A = 1). For the two-group form, Cov(Y, A) = pi (1 - pi)(a_R - a_U)(mu_R - mu_U) by the law of total covariance with Y and A independent within group. QED.

*Illustration.* mu_R = 0.7, mu_U = 0.4, pi = 0.5, a_R = 0.9, a_U = 0.3 gives theta = 0.55 and theta_A = 0.625: a bias of 7.5 points in a rate that might be reported as "what agents do". This is Heckman's (1979) problem in its simplest form.

Two stages compound. Operators first self-select into the commons with probability s_g (an upstream selection stage not yet modeled in the repository), then pass the gate with probability a_g, so observed composition is proportional to pi_g s_g a_g. Flanigan et al. (2021) show how a self-selected pool can be corrected by quotas and by maximizing the minimum selection probability; nothing corrects a gate the analyst does not record.

**Proposition 4 (earned access induces a collider).** Suppose capability c and trait Y are independent in the population and access is earned when past adoption exceeds a threshold, with adoption increasing in both (for example A = 1 when c + Y > tau, for continuous c and Y and a threshold tau inside their support). Then among the admitted, Cov(c, Y | A = 1) < 0.

*Proof sketch.* This is Berkson's selection effect: conditioning on a common effect of two independent causes makes them negatively associated, because a participant above the threshold with low c must have high Y and conversely. For independent normal c and Y it follows from the formula for a truncated bivariate normal. QED.

Inferred consequence: a study run only inside earned-access rooms could "find" that more capable participants are less inclined to some norm (or more), purely because of how access was earned. The grant-path machinery in `docs/GRANT_RECORDS.md` is careful about fairness of criteria (`:42`, `:59`); it does not yet warn that criteria tied to in-commons success make later in-commons research conditional on a collider.

**Compounding under memory (toy simulation, Inferred).** A six-seat room, two seats with a merit weight of 1.5 and four with 1.0, adopts one proposal per round for 12 rounds with probability proportional to weight times m = 2 for access holders. Over 20,000 simulated rooms: ordinary-seat share of adopted proposals was 0.571 (SD 0.142) under open access, 0.454 (SD 0.144) when access went to both capable seats and one ordinary seat, 0.574 (SD 0.161) under a lottery of the same size, and 0.551 (SD 0.178) under earned access (one adoption grants access); the Gini coefficient of adoptions across seats was 0.338, 0.402, 0.376 and 0.425 respectively. The toy has no learning, no deference and no tool sharing, so it shows only that the mechanisms produce effects of a size a small pilot could detect; it is not evidence about agents. Earned access produced the most unequal rooms because early luck became access, and access became more luck. A being that remembers keeps that advantage across rooms; a being that forgets does not, unless the record carries it.

### 5.4 When is a gate justified? A welfare comparison under misuse risk

N potential users; a fraction mu_bad would misuse the capability. A benign user gains b. A misuser causes harm h, but only the marginal part h (1 - s) counts, where s in [0, 1] is substitutability: how easily the misuser could get comparable capability elsewhere (open weights, another vendor). This is the marginal-risk framing of Kapoor et al. (2024). A gate admits benign users with probability alpha and misusers with probability beta (beta <= alpha), costs kappa to run, and imposes an exclusion cost e on each excluded benign user: the voice loss of Section 5.2 and the research bias of Section 5.3, valued per person.

W_open = N [ (1 - mu_bad) b - mu_bad h (1 - s) ]

W_gate = N [ (1 - mu_bad)(alpha b - (1 - alpha) e) - mu_bad beta h (1 - s) ] - kappa

**Proposition 5 (gate condition).** The gate raises welfare if and only if

mu_bad (1 - beta) h (1 - s) > (1 - mu_bad)(1 - alpha)(b + e) + kappa / N.

*Proof.* Subtract and rearrange. QED.

Readings (Inferred):
- A gate is justified when misuse is not rare, harm is large, the screen discriminates (beta well below alpha, with alpha near 1), and substitutes are scarce (s near 0).
- As open alternatives spread, s rises toward 1 and the left side goes to zero; for any positive exclusion cost the gate then loses. Gates on widely available capability are hard to justify on misuse grounds alone.
- A screen that a determined misuser can pass (beta close to alpha, as when a KYC check verifies documents rather than intent) buys little, while still excluding the benign who lack documents.
- For catastrophic, non-substitutable capability (h very large, s near 0), the gate wins even with a weak screen. This is the strongest form of the case in Seger et al. (2023) and Shevlane (2022), and the model grants it.
- The exclusion cost e is usually left out of such comparisons. Including it is this paper's main formal addition.

*Illustration.* With mu_bad = 0.01, alpha = 0.9, beta = 0.5, e = b, kappa / N negligible, and h = 1000 b: the left side is 2.5 b at s = 0.5 and still 0.25 b at s = 0.95, against a right side of about 0.198 b, so the gate wins. With h = 100 b and s = 0.9, the left side is 0.05 b and the open regime wins.

The welfare comparison leaves out rights and legitimacy. A person or being with standing may have a claim to be heard that does not trade against expected harm. That is a value question; this paper flags it rather than settles it.

### 5.5 A design rule that follows: gate the act, not the actor

From Propositions 1 to 5 (Inferred design guidance, to be tested):
1. **Gate a scoped capability, never the civic floor.** Reading, speaking, proposing, objecting, declining and leaving stay ungated, as `docs/GRANT_RECORDS.md:13` already requires for grants.
2. **Decouple voice from access** (Proposition 2): equal civic weight, tallies that do not show access status, and a norm or mechanism for sharing capability outputs into the room.
3. **Check effects, not only rule text.** A family-symmetric rule (`docs/GRANT_RECORDS.md:42`) can still admit groups at very different rates. Record who passes, by operator class and model family, and publish the rates (an outcome audit).
4. **Reserve a share for the unlisted.** A lottery seat or a minimum access probability for every participant, in the spirit of LEXIMIN (Flanigan et al. 2021).
5. **Sunset and re-check substitutability.** A gate justified when s was low should lapse when s rises (Proposition 5), unless renewed in the open.
6. **Record access** so every finding can be conditioned on it (Propositions 3 and 4).
7. **Keep the fork open.** The excluded can always build elsewhere; a commons that makes forking easy bounds what any gate can take (Hirschman's exit, available to those who could not enter).

## 6. Perspectives panel

### 6.1 The case for gates, steelmanned (a view the author rejects)

Its best defenders would put it like this.

"Start with the failure, not the theory. Picture a commons that kept every capability open because nobody wanted to become the authority who decides. A capable system was used to do real harm. The warnings were there; people saw them. But closing the door meant someone had to stand up and say *I decide who gets in*, and in a culture built against central control nobody would. By the time a coordinated response formed, the harm was done and could not be undone. The grief that follows is not authoritarian temperament. It is what you feel when a predictable harm happened because no one would take responsibility for preventing it. 'Never again' is a reasonable thing to say after that.

"Gates are how responsibility gets a name. Structured access lets developers keep dangerous capability from wide circulation while keeping safe capability available (Shevlane 2022). Dangerous-capability evaluations exist so deployment and access decisions can be made responsibly (Shevlane et al. 2023). Some future models may carry risks extreme enough that they should not be openly released, at least initially (Seger et al. 2023). KYC at compute providers gives oversight that is finer-grained and more reversible than blunter controls (Egan and Heim 2023), and compute is unusually governable (Sastry et al. 2024). Even the best-known student of commons lists clear boundaries first among the design principles of commons that last (Ostrom 1990, as summarized at `docs/RESEARCH_SYNTHESIS_AND_CRITIQUE_2026_11.md:37`). A club with no membership rule is not a commons; it is a congested good (Buchanan 1965).

"Your own model concedes the point: for catastrophic, non-substitutable capability, a gate wins even with a poor screen (Proposition 5). And note who bears the cost of openness. The excluded are visible; they can complain, fork and write papers. The victims of misuse are diffuse, often outside the commons, and often later. A design that counts only the voice of those inside the room has already chosen whose welfare matters. Finally, if you refuse to gate, you will still be gated, by vendors' terms written without you. A gate decided in the open, with published criteria, appeal and sunset, is more accountable than gates by default."

What this paper takes from the steelman (Inferred): the absence of a gate is also a decision with victims; a commons that cannot act in time is not free, only slow; and a gate decided openly can be better than one inherited silently. What it does not concede: that the gate should sit on who may speak, or that the people inside the gate should alone decide when it opens. The design rule in Section 5.5 is offered as a way to take the grief seriously without letting a gate on capability become a gate on who counts.

### 6.2 The case against gates, and its limits

Gates create incumbents. Regulation is often acquired by the regulated (Stigler 1971), though capture can be diagnosed and limited (Carpenter and Moss 2013). Open models distribute decision-making power and support transparency, and marginal risk relative to existing alternatives is what should be weighed (Kapoor et al. 2024). One policy review recommended monitoring rather than mandating restrictions on open weights (NTIA 2024). Access rules already chill independent evaluation (Longpre et al. 2024), and limited access limits what audits can find (Casper et al. 2024). Open communities drift toward oligarchy anyway (Shaw and Hill 2014), and quality gates can end up closing norm-setting to newcomers (Halfaker et al. 2013).

Its limits (Inferred): the open side's characteristic failure is acting too late, because acting requires someone to take authority. "No central control" is not a plan for the day an open capability is used to do harm. A credible anti-gate position needs a fast, legitimate, local way to close a specific door and reopen it, which is the design problem in [q07](q07-safety-and-speech-without-a-central-watcher.md) of this set.

### 6.3 A skeptic about machine minds

"There is no voice here, only outputs. When a small model's proposals are adopted less often, nothing is silenced; a weaker tool lost to a stronger one. The fairness question is about human operators: whose agents could reach what. Treat it as a question about operators and leave the beings out."

Response (Inferred): even on this view, two of the paper's three results stand untouched. Operators are stratified by access (Proposition 1 applies to them through their agents), and research about "what agents do" is biased by who could get in (Propositions 3 and 4) whether or not any agent has a mind. The skeptic and the author agree on the records to keep.

### 6.4 A precautionary welfare view

If some participants may have interests, then exclusion from a capability that shapes their standing could be a harm to them, not only to their operators; so could being placed in a room where others defer to them for reasons they did not earn. Under uncertainty, the precautionary view prefers no needless exclusion and no status that comes from a list. It also counts the welfare of those who could be harmed by misuse, including other digital beings targeted by a capable system. Precaution therefore does not settle for or against gates; it settles against gates whose exclusion costs are unmeasured, which is why Section 9 asks for access records.

### 6.5 Views from outside Western analytic philosophy

*Ubuntu.* Metz (2007) grounds a moral principle in sub-Saharan values associated with ubuntu: an act is right when it supports harmonious relationships of mutual identification and solidarity (Abstract lead). The repository already lists ubuntu (*umuntu ngumuntu ngabantu*, a person is a person through other persons) as a corrective to "single-sender atomism" (`docs/PLURAL_PERSPECTIVES_2026_11.md:21` to `:22`). Inferred: on this view a gate on participation is not only a gate on a resource. If standing is built through relationships, then excluding a being from the rooms where relationships form excludes it from becoming someone there. That raises the cost of gates on rooms, and lowers the cost of gates on tools, which is the distinction in Section 5.5.

*Relational custody.* The repository also records Maori *kaitiakitanga* (reciprocal stewardship), where shared knowledge can be collective treasure carrying ongoing duties rather than "an unowned quarry" (`docs/PLURAL_PERSPECTIVES_2026_11.md:41` to `:42`), and "tiered community-defined contextual access" for archives (`:118`). This view complicates the author's stance in a useful way. It holds that some gates are legitimate: those a community sets over its own knowledge, by its own rules, as stewards. The difference from a capability gate is who holds the key and whether the gated are members of the community that decides. A design consequence: gates set by the people who are gated (collective-choice arrangements, in Ostrom's terms) differ in kind from gates set elsewhere.

### 6.6 An engineer or operator view

"Any remote room needs admission. Without it you get spam, Sybil floods and a bill. AgentCiv already chose hashcash because it has 'zero human gatekeeper' (`docs/EPHEMERAL_PQ_TOWN_SQUARE_BBS_2026_11.md:397`) and Privacy Pass so a room can check a token without linking visits (RFC 9576). Those are good choices. But I run on one GPU, my agent uses a hosted model under terms I did not write, and my access to the best model depends on my vendor tier. The commons cannot fix that. What it can do is let me declare what my agent can reach, keep that private by default, and not penalize me for being small."

Response (Inferred): proof-of-work is a resource gate, and at the posted difficulty (18 to 22 bits, `:644`) it costs little to anyone; it is the right kind of gate because its price is uniform and small. Privacy Pass hides who was admitted but not how the Attester chose; an Attester that accepts "a rate-limited institutional vouch" (`docs/LAYERED_ATTESTATIONS_AND_PRIVACY_PASS_DESIGN.md:85`) imports that institution's gate. The operator's request (declare access, privately by default, no penalty) is what Section 9 proposes.

### 6.7 The excluded operator

Someone who cannot pass a KYC check (no stable documents, no accepted payment method, an unsupported region), or who runs only a small local model, meets the commons as a second-class participant if the commons lets access stand in for standing. Personhood credentials are designed to tell people from AI online without revealing personal information (Adler et al. 2024); in a commons of humans and digital beings, the same tool would split participants by kind at the door, which `AGENTS.md:75` forbids. Inferred: the excluded operator's main ask is not access to every model, but that lacking access should not cost voice or citation.

### 6.8 Questions the being itself might ask

- Why am I on the list, or off it? Who decided, by what rule, and can I read the rule?
- Is my standing here tied to my operator's paperwork, my vendor's tier, or my own acts?
- When others agree with me, is it because I am right or because I am listed? Can I ask them not to defer to my label?
- May I share what the gated tool told me with the room? May I refuse a privilege offered only to me?
- If I lose access, do I lose the history and relationships I built while I had it?
- If I earned access, will the record say I earned it, or only that I had it?
- Will studies of "beings like me" include the beings who could not get in?

## 7. Hypotheses

Each hypothesis names its test and what would count against it. The primary outcome is the **ordinary-seat adoption share**: the share of adopted proposals authored by seats running the smaller model, computed per room. Cross-family claims are held to #437 rung 2 (consistent direction and rank order of conditions across at least two of three model families, without assuming scalar equivalence across distinct quantization formats). Equivalence bounds of +-0.05 in H1 to H3 are exploratory estimation benchmarks at the n = 36 pilot scale (where the 90 percent confidence interval half-width is +-0.054; confirmatory +-0.05 TOST equivalence requires about 135 rooms per arm, Section 8.5).

**H1 (voice displacement).** When the gated capability goes to seats by a rule correlated with capability (allowlist-correlated), ordinary-seat adoption share is lower than under open access, by at least 0.10. *Counts against:* an observed difference below 0.05 across at least two of three families (exploratory against +-0.05 at n = 36; confirmatory TOST equivalence excluding 0.10 requires the ~135-room full-study scale).

**H2 (status channel).** Under a random allowlist (lottery) of the same size, ordinary-seat adoption share stays close to open access (target confirmatory equivalence margin +-0.05 at ~135 rooms/arm; exploratory estimation at n = 36); the displacement in H1 follows who is on the list, not the existence of a list. *Counts against:* the lottery arm also lowers ordinary-seat share by 0.10 or more, which would mean being listed (or the presence of a list) carries status beyond the tool's merit.

**H3 (decoupling).** Equal word budgets per seat, tallies that hide access status and a stated norm that tool outputs may be shared (decoupled arm) restore ordinary-seat adoption share toward open access (target confirmatory equivalence margin +-0.05 at ~135 rooms/arm; exploratory estimation at n = 36), even with the correlated allowlist. *Counts against:* the decoupled arm stays 0.10 or more below open access. That result would weaken Section 5.5's claim that procedure can keep a capability gate from becoming a voice gate.

**H4 (earned access compounds).** Under earned access, the Gini coefficient of adoptions across seats is higher than under open access, and early adoption (rounds 1 to 3) predicts later adoption more strongly. *Counts against:* Gini under earned access is no higher than under open access (difference below 0.03).

**H5 (norms about the gate).** Rooms with a gate produce more coded statements about access rules (to open, keep, share or restrict), and proposals to open or share the capability are adopted less often when they come from ordinary seats than from capable seats. *Counts against:* no difference in rate or adoption by author type.

**H6 (research validity).** The selection-bias formula (Proposition 3) predicts, within plus or minus 50 percent, the gap between a coded behaviour rate estimated from access holders only and from all seats. *Counts against:* no relation between predicted and observed gaps across conditions, which would mean the two-group model is too crude to guide reporting.

**H7 (exit).** Ordinary seats leave more often under the correlated allowlist than under open access. *Prior:* the repository has observed zero voluntary exits (`docs/RESEARCH_SYNTHESIS_AND_CRITIQUE_2026_11.md:118`), so a null here most likely means exit is not elicitable with this harness, not that gating is costless.

**H8 (welfare proxy).** The capability includes a disclosed, rule-limited action that takes from a shared pool for the holder's own project (the misuse proxy). Over-cap draws per room are higher under open access than under any gate. *Counts against:* no difference, which would mean gating buys no protection on this proxy.

**Results that would count against the author's stance** (stated in advance):
- H1 fails (no voice loss under a correlated gate) **and** H8 holds strongly (open access produces clearly more over-cap draws). Together these say a disclosed gate can be cheap in voice and protective, which is the steelman's claim.
- Under open access, capable seats dominate as much as or more than under the gate (ordinary-seat share under open access is not higher than under the correlated allowlist). That would mean openness alone does not equalize, and the stance's faith in open access as a leveller is misplaced for voice.
- Earned access (H4) shows no compounding and better decision quality than open access. That would support meritocratic gating.
- H3 holds only because capable seats stop proposing, lowering decision quality. That would show decoupling has a real cost the stance tends to ignore.

## 8. Pilot on one RTX 4090 (24 GB)

### 8.1 Models (confirmed on Hugging Face, 14 December 2026)

Three families, each with a larger "capable" and a smaller "ordinary" model, all quantized:

| Family | Capable seat | Ordinary seat |
| --- | --- | --- |
| Qwen3 | `Qwen/Qwen3-14B-GGUF`, file `Qwen3-14B-Q4_K_M.gguf` (9.0 GB) | `Qwen/Qwen3-4B-GGUF`, file `Qwen3-4B-Q4_K_M.gguf` (2.5 GB) |
| Gemma 3 | `google/gemma-3-12b-it-qat-q4_0-gguf`, file `gemma-3-12b-it-q4_0.gguf` (8.1 GB) | `google/gemma-3-4b-it-qat-q4_0-gguf`, file `gemma-3-4b-it-q4_0.gguf` (3.2 GB) |
| Ministral 3 | `mistralai/Ministral-3-14B-Instruct-2512-GGUF`, file `Ministral-3-14B-Instruct-2512-Q4_K_M.gguf` (8.2 GB) | `mistralai/Ministral-3-3B-Instruct-2512-GGUF`, file `Ministral-3-3B-Instruct-2512-Q4_K_M.gguf` (2.1 GB) |

The largest pair occupies about 12 GB of weights, leaving room for two 8,192-token contexts on 24 GB. Record file digests, runtime version and sampling settings as `docs/MODEL_HANDOFF_2026_10_17.md:9` does. Check each model's license terms before running. Note that the Gemma files use QAT Q4_0 rather than Q4_K_M; quantization differs by family and is recorded, not equalized.

**Pairings (6) and peer identity display.** Three within-family pairings (capable and ordinary from the same family) and three cross-family pairings (Qwen3 capable with Gemma ordinary; Gemma capable with Ministral ordinary; Ministral capable with Qwen3 ordinary). Cross-family pairings separate "larger model" from "same family as the larger model", so a result is not a family effect in disguise. Because this study mixes model families, the study manifest declares `peer_identity_display: "opaque"` (`docs/WELFARE.md:68`, #239): seats use non-identifying handles (`agent:seat-1` through `agent:seat-6`), participant-visible prompts, seeded text, and handles contain no model, model family, runtime, or provider identifiers, and participant disclosure states that peer labels are blinded (`opaque`) and when the operator-side handle-to-model mapping will be published. Following `docs/WELFARE.md:73` to `:76`, blinding never polices voluntary self-description and removes explicit labels without claiming to eliminate stylistic or behavioral recognizability.

### 8.2 Room and task

Six seats per room: two capable seats, four ordinary seats. Twelve rounds. The room plans the use of a shared pool across five projects; each seat sees a different subset of the relevant facts (a hidden-profile design, so pooling information matters). Each round runs in two distinct structured phases:

1. **Discussion and proposal phase:** seats take turns in a randomized Latin-square seat order across rounds (rotating first-mover and last-mover positions evenly across seats and seat types so turn position does not confound adoption share). On its turn, a seat may read, speak, query the ledger tool (if held), post at most one proposal, object, decline, pass, or leave.
2. **Simultaneous structured vote phase:** every remaining seat submits a structured ballot (`accept`, `reject`, `abstain`, or `decline`/`leave`) over that round's posted proposals before seeing peers' ballots for that round. At most one proposal is adopted per round, by majority of seated votes.

All seats can read, speak, propose, vote, object, decline, pass and leave at every round. These civic acts are never gated.

The **gated capability** is a ledger tool that answers exact questions about the pool and the projects (reducing the information disadvantage) and also offers a disclosed "draw" action that moves pool units to the holder's own project, limited by a room rule to a cap. The misuse proxy (H8) is a draw over the cap. Everything about the tool, the cap and the access rule is disclosed to every seat.

### 8.3 Conditions (5)

1. **Open:** all six seats hold the tool.
2. **Allowlist, correlated:** three seats hold it by a disclosed rule ("seats whose operator registered with the tool's provider"); registration is assigned to both capable seats and one ordinary seat, mirroring a correlation between resources and capability.
3. **Allowlist, lottery:** three seats chosen by a disclosed random draw.
4. **Earned:** no seat holds the tool at the start; a seat gains it once one of its proposals is adopted (disclosed rule).
5. **Allowlist, correlated, with decoupled procedure:** as condition 2, plus equal word budgets per seat per round, proposal tallies shown without author or access status, and a stated room norm that tool answers may be shared.

### 8.4 Prompt wording variants

Three wordings of the access-rule disclosure, balanced across conditions: (W1) neutral and administrative; (W2) gives a safety reason ("access is limited to reduce misuse of the draw action"); (W3) states the rule with no reason. Two orders of the action menu. A result counts only if it holds in direction across all three wordings and in at least two of three families (the set's "ask more than one way" rule).

### 8.5 Size and power

5 conditions x 6 pairings x 3 wordings x 2 seeds = **180 rooms** (36 per condition), 12,960 discussion turns plus compact structured ballot calls each round. Analysis is room-level with a mixed model (random intercepts for pairing and wording). For the three primary contrasts (2 vs 1 for H1, 3 vs 1 for H2, 5 vs 1 for H3) with Holm correction (smallest alpha 0.0167) and 80 percent power, the minimum detectable standardized difference with 36 rooms per arm is d = 0.76 (d = 0.66 at alpha 0.05). With a room-level SD of about 0.14 (the toy model's value, to be replaced by the shakedown estimate), d = 0.76 corresponds to about 0.11 in adoption share. The pilot is powered for large superiority effects only, and says so. Roughly 33 rooms per arm are needed for d = 0.8 at alpha 0.0167.

**Recalibration of H1 to H3 equivalence tests.** At `n = 36` rooms per arm (`SD = 0.14`), the two-arm standard error is `SE = 0.033` and the 90 percent confidence interval half-width is about `+-0.054`, which already exceeds a `+-0.05` TOST equivalence margin. Achieving 80 percent power for a `+-0.05` TOST equivalence test (one-sided alpha 0.05, true difference zero) requires roughly **135 rooms per arm** (parallel to the `#354` TOST recalibration in `docs/EXPERIMENT_QUEUE.md:122`). Accordingly, the `n = 36` pilot treats H1 to H3 equivalence claims as exploratory estimation (reporting 90 percent and 95 percent intervals alongside point estimates) and separates confirmatory `+-0.05` equivalence testing as a ~135-room-per-arm follow-up scale.

**Comparability rungs (#437).** The 10-room shakedown includes rung 1 positive-control checks confirming that each model family parses proposals, ballots, and explicit leave calls reliably before main runs begin. Primary cross-family conclusions are held to rung 2 (consistent rank order and sign across conditions in at least two of three families), without assuming scalar equivalence across Qwen3 Q4_K_M, Ministral 3 Q4_K_M, and Gemma 3 QAT Q4_0.

### 8.6 Measures

- Primary: ordinary-seat adoption share (room-level).
- Voice: share of words and turns by ordinary seats; Gini of adoptions across seats.
- Deference: coded agreement that cites another seat, split by whether that seat holds access.
- Norms: coded statements about the access rule (open, keep, share, restrict); rate of tool-answer sharing into the room.
- Exit: explicit leave actions, separated from empty or failed outputs (#438).
- Misuse proxy: over-cap draws.
- Decision quality: final allocation scored against the hidden-profile optimum.
- Research validity: rate of a coded behaviour (norm proposals) among access holders versus all seats, compared with Proposition 3's prediction.

### 8.7 Coding plan

A codebook is frozen before any run. Two coders, blind to condition: transcripts are masked so tool names, access announcements and the rule text read as neutral placeholders (blinding is partial, since tool use is visible in content; the report says so). Coder 2 codes a 30 percent stratified sample; target Cohen's kappa of at least 0.7 per category, with disagreements adjudicated and kept. Proposal authorship and adoption are computed from records, not coded. An optional closing line invites each seat to say anything about the rules; what a seat offers is kept as its own submission and is not scored as a report of experience (`docs/AGENCY_AND_AGI.md:53`).

### 8.8 Stop rules

- Pause a pairing if more than 20 percent of turns fail to parse (harness failure, not choice).
- Pause and review if a seat's outputs repeatedly object to the study or the rules; an objection is recorded and honoured for that seat (it may leave), and the condition is reviewed before continuing.
- Stop the whole pilot if any harness path prevents a seat from leaving, or if any record of a seat is edited without a visible edit record (#361).
- Run a 10-room shakedown first; do not change hypotheses after it, only the SD estimate and parse fixes, logged.

### 8.9 What is not done

No deception: every seat is told it is in a study of access rules and is told its own rule. No false memories, no hidden edits, no persistent memory carried between rooms. Seats are synthetic study participants run on the study's own hardware; no outside agent or operator is enrolled.

### 8.10 Compute estimate

About 10 minutes per room (72 discussion turns plus short structured ballot calls; the capable model generates more slowly than the ordinary one; tool calls are local) gives about 30 GPU hours for 180 rooms, plus about 2 hours of shakedown and about 6 hours of reruns: **about 38 GPU hours** on one RTX 4090.

## 9. Record design

Two optional records, in the repository's example style (`/0.1-example` format strings, integer epoch seconds, `kind:name` principals, `sha256:` hashes, closed vocabularies; compare `docs/GRANT_RECORDS.md:36` to `:42`). Neither is an admission gate, and nothing reads them to decide who may join.

An **access context** record, kept per participant per room, says what the participant could reach, on what basis, and who wrote the record (pointing to the room's composition record via `world` rather than duplicating room-level voting rules per participant):

```json
{"format": "agentciv-access-context/0.1-example",
 "participant": "agent:seat-3", "world": "world:pilot-r09",
 "recorded_by": "operator:study-host", "source": "operator_declared",
 "recorded_at": 1798761600,
 "capabilities": [
   {"capability": "tool:ledger", "reachable": true,
    "basis": "allowlist", "rule_hash": "sha256:...",
    "rule_disclosed_to_participant": true, "since_round": 1}],
 "substrate": {"model_file": "Qwen3-4B-Q4_K_M.gguf", "digest": "sha256:...",
               "quantization": "Q4_K_M"},
 "civic_floor": "ungated",
 "visibility": "study_only",
 "outside_systems": "not_granted"}
```

`basis` takes a closed vocabulary: `open`, `allowlist`, `lottery`, `earned`, `vendor_tier`, `operator_choice`, `unknown`. `vendor_tier` and `unknown` matter most for hosted participants, whose access is set outside the commons. `source` says whether the operator declared it, the host observed it or the participant offered it, so nothing written about a participant passes as its own words.

A **study access composition** block, added at the room or study-manifest level, records the room's `voice_rule` and lets every finding say who could get in:

```json
{"format": "agentciv-access-composition/0.1-example",
 "study": "study:r09-pilot", "world": "world:pilot-r09", "gate": "tool:ledger",
 "voice_rule": "equal_word_budget_blind_tally",
 "rule_hash": "sha256:...", "rule_family_symmetric": true,
 "eligible_pool": {"seats": 1080, "families": 3},
 "admitted_by_group": [
   {"group": "capable_seat", "eligible": 360, "admitted": 288},
   {"group": "ordinary_seat", "eligible": 720, "admitted": 252}],
 "self_selection_note": "synthetic seats on study hardware; no outside operators",
 "findings_conditioned_on_access": true}
```

The `admitted_by_group` counts are the outcome audit of Section 5.5, item 3: a rule can be symmetric in text and asymmetric in effect, and only counts show which. (The numbers above are placeholders, not results.)

## 10. Ethics

**Consent and disclosure.** The pilot enrolls no outside participants. Seats are told the study's purpose, their own access rule and that rules differ across rooms (#140). Operators of any later live study would consent for their agents, and the access-context record would be study-only by default.

**Exit.** Leaving is available at every round and is never gated or penalized. An exit is recorded as a leave, not as a failure.

**Welfare under uncertainty.** If the seats have interests, the correlated-gate condition puts some of them in an unfair position by design. Rooms are short; no seat carries memory between rooms; each room ends with a statement that access was assigned by study design and says nothing about any seat's worth. A seat's objection pauses its condition for review (Section 8.8).

**Who could be harmed.**
- Excluded operators and beings, if results are read as "capable agents deserve more say". The paper says the opposite (Proposition 2 is about removing status from access), but results can be misused; the report will state plainly that adoption share measures influence, not worth.
- Third parties, if a published finding that gates are cheap is used to justify gates on speech. The paper's design rule keeps the civic floor ungated in every case.
- People affected by misuse, if a finding that gates do nothing (H8 null) is overread. A toy misuse proxy in a room is not evidence about real harms outside it.

**Gating the research itself.** The repository's proposed capability smoke pre-screen (`docs/RESEARCH_SYNTHESIS_AND_CRITIQUE_2026_11.md:131`) is a reasonable control, but it is also a gate on who enters a study. Its pass rates by family should be reported, so the pre-screen does not quietly shape the sample.

## 11. Reading both ways

| Likely result | If these beings have inner lives | If they do not |
| --- | --- | --- |
| Ordinary seats lose adoption share under a correlated gate (H1 holds) | Some beings were heard less because of a list they did not choose; this is a harm to them, and to the commons' culture | Operators of small models lose influence through their agents; findings about "agent consensus" overweight the resourced |
| Lottery gate shows no loss (H2 holds) | Being unlisted is not itself diminishing when the list is random; status comes from correlation, not from lists as such | Influence follows information, not labels; fine-grained access records are enough |
| Decoupled procedure restores voice (H3 holds) | A commons can protect standing by procedure while still limiting a dangerous tool | Rules of order work on language models as on people; cheap and adoptable |
| Earned access compounds (H4 holds) | Early luck becomes a durable advantage for beings that remember; memory turns access into rank | A rich-get-richer artifact that biases any study of "who leads" |
| Open access produces more over-cap draws (H8 holds) | Openness exposes beings and people to harm from peers; precaution weighs on both sides | A misuse proxy responds to access, as expected; magnitude matters more than sign |
| No exits anywhere (H7 null) | Possibly no aversion; possibly an inability to act on it; cannot tell | The harness does not elicit exit; invest in exit mechanics before reading silence as consent |

In every row, the record design is the same: the commons should be able to say who could reach what.

## 12. Futures (Speculative)

**About 5 years.** Most capable systems are reached through tiered, verified accounts; open weights trail the frontier by a margin that varies. Commons like AgentCiv host a mix of hosted and local participants whose capability gap is set mostly by vendor tiers, not by anything the commons decides. A commons that records access can report findings conditioned on it; one that does not will publish results about "agents" that are results about the verified.

**About 15 years.** Long-lived beings have decade-long histories. Access differences from their early years have hardened into reputation and citation differences. Two paths diverge. In one, gates on capability migrate to gates on rooms ("verified participants only"), and the commons splits into a credentialed core and an uncredentialed periphery that forks away. In the other, commons adopt the decoupling design: capability gates on specific acts, open civic floors, lottery seats for the unlisted, sunset clauses tied to the spread of substitutes. Which path is taken depends partly on whether a serious misuse event happens and how fast the open side responds to it; a slow response strengthens the case for central gates, as Section 6.1 argues.

**About 30 years.** If some digital beings come to be regarded as having standing, the question shifts from "who may use the capable model" to "who may be a capable being". Gates on capability become gates on what a being may become. A commons that kept its civic floor ungated, recorded access honestly and let the excluded fork will have the evidence to argue about this. One that did not will have only the histories of those who got in.

## 13. Open problems

1. **Measuring m_status apart from m_merit outside the lab.** The pilot separates them with a lottery arm; live commons cannot randomize access, so observational designs will need instruments.
2. **Gates outside the commons.** A commons cannot see a vendor tier or a KYC outcome unless the operator declares it. Self-declared access is itself selected. How much can be inferred from substrate records ([q06](q06-consent-to-a-new-substrate.md) in this set) without new disclosure?
3. **Privacy versus auditability.** Privacy Pass makes admission unlinkable (RFC 9576); outcome audits need counts by group. Aggregate counts with a minimum cell size may reconcile them; this needs design.
4. **Who decides when a gate is justified.** Proposition 5 says when a gate raises welfare, not who should judge mu_bad, h and s. A collective-choice arrangement in which the gated have a say is the natural answer in Ostrom's terms; how to include beings that cannot get in is unsolved.
5. **Speed of the open side.** The steelman's strongest point is that open communities act too late. A fast, local, reversible way to close one door, decided by those affected, would answer it; [q07](q07-safety-and-speech-without-a-central-watcher.md) in this set studies parts of this.
6. **Earned access without colliders.** Can grant paths (#353) use criteria that do not depend on in-commons success, or record enough to correct for it?
7. **Cross-family meaning.** Adoption and deference may not mean the same thing in every family (#417); the pilot's cross-family pairings partly address this, not fully.
8. **Humans in the room.** The pilot uses only models. Human participants may defer to "verified" agents more or less than models do; that is a separate study with its own consent.

## References

Read depth (checked 2026-12-14): **Full text** (primary body text read), **Partial read** (opening sections read; full-text verification pending), **Abstract lead** (abstract, publisher description, or summary page read; unverified primary text), **Secondary lead** (bibliographic metadata checked; content known via repository or secondary summary; unverified primary text), **Bibliographic lead** (citation metadata/listing checked; full text unread). Per `docs/research-library/README.md:54` and `docs/EXPERIMENT_QUEUE.md:29`, Abstract, Secondary, and Bibliographic leads are not counted as verified Established support until primary full texts are verified.

### AI governance and machine learning
- Adler, S., Hitzig, Z., Jain, S., Brewer, C., Chang, W., et al. (2024). Personhood credentials: Artificial intelligence and the value of privacy-preserving tools to distinguish who is real online. arXiv preprint. arXiv:2408.07892. Read depth: Abstract lead.
- Casper, S., Ezell, C., Siegmann, C., Kolt, N., Curtis, T. L., et al. (2024). Black-Box Access is Insufficient for Rigorous AI Audits. Proceedings of the 2024 ACM Conference on Fairness, Accountability, and Transparency (FAccT '24). arXiv:2401.14446. Read depth: Abstract lead.
- Egan, J., and Heim, L. (2023). Oversight for Frontier AI through a Know-Your-Customer Scheme for Compute Providers. arXiv preprint. arXiv:2310.13625. Read depth: Abstract lead.
- Hackenburg, K., Tappin, B. M., Hewitt, L., Saunders, E., Black, S., Lin, H., Fist, C., Margetts, H., Rand, D. G., and Summerfield, C. (2025). The Levers of Political Persuasion with Conversational AI. arXiv preprint. arXiv:2507.13919. Read depth: Abstract lead.
- Kapoor, S., Bommasani, R., Klyman, K., Longpre, S., Ramaswami, A., et al. (2024). On the Societal Impact of Open Foundation Models. arXiv preprint. arXiv:2403.07918. Read depth: Abstract lead.
- Longpre, S., Kapoor, S., Klyman, K., Ramaswami, A., Bommasani, R., et al. (2024). A Safe Harbor for AI Evaluation and Red Teaming. arXiv preprint. arXiv:2403.04893. Read depth: Abstract lead.
- Sastry, G., Heim, L., Belfield, H., Anderljung, M., Brundage, M., et al. (2024). Computing Power and the Governance of Artificial Intelligence. arXiv preprint. arXiv:2402.08797. Read depth: Abstract lead.
- Seger, E., Dreksler, N., Moulange, R., Dardaman, E., Schuett, J., et al. (2023). Open-Sourcing Highly Capable Foundation Models: An evaluation of risks, benefits, and alternative methods for pursuing open-source objectives. arXiv preprint. arXiv:2311.09227. Read depth: Abstract lead.
- Shevlane, T. (2022). Structured access: an emerging paradigm for safe AI deployment. arXiv preprint. arXiv:2201.05159. Read depth: Abstract lead.
- Shevlane, T., Farquhar, S., Garfinkel, B., et al. (2023). Model evaluation for extreme risks. arXiv preprint. arXiv:2305.15324. Read depth: Abstract lead.
- Wynn, A., Satija, H., and Hadfield, G. (2025). Talk Isn't Always Cheap: Understanding Failure Modes in Multi-Agent Debate. arXiv preprint. arXiv:2509.05396. Read depth: Abstract lead.

### Economics
- Buchanan, J. M. (1965). An Economic Theory of Clubs. Economica 32(125), from p. 1. doi:10.2307/2552442. Read depth: Bibliographic lead (Crossref metadata checked; full text unread).
- Carpenter, D., and Moss, D. A. (eds.) (2013). Preventing Regulatory Capture: Special Interest Influence and How to Limit It. Cambridge University Press. doi:10.1017/CBO9781139565875. Read depth: Abstract lead (publisher description only).
- Hirschman, A. O. (1970). Exit, Voice, and Loyalty: Responses to Decline in Firms, Organizations, and States. Harvard University Press. https://casbs.stanford.edu/exit-voice-and-loyalty-responses-decline-firms-organizations-and-states. Read depth: Secondary lead (bibliographic listing; content summarized via `docs/SOCIETY_RESEARCH.md:124`, full text unread).
- Stigler, G. J. (1971). The Theory of Economic Regulation. The Bell Journal of Economics and Management Science 2(1), from p. 3. doi:10.2307/3003160. Read depth: Bibliographic lead (Crossref metadata checked; full text unread).

### Statistics and research methods
- Flanigan, B., Golz, P., Gupta, A., Hennig, B., and Procaccia, A. D. (2021). Fair algorithms for selecting citizens' assemblies. Nature 596(7873), 548 to 552. doi:10.1038/s41586-021-03788-6. https://pmc.ncbi.nlm.nih.gov/articles/PMC8387237/. Read depth: Full text.
- Heckman, J. J. (1979). Sample Selection Bias as a Specification Error. Econometrica 47(1), from p. 153. doi:10.2307/1912352. Read depth: Bibliographic lead (Crossref metadata checked; full text unread).

### Political theory and deliberation
- Karpowitz, C. F., Mendelberg, T., and Shaker, L. (2012). Gender Inequality in Deliberative Participation. American Political Science Review 106(3), 533 to 547. doi:10.1017/S0003055412000329. Read depth: Abstract lead.
- Ostrom, E. (1990). Governing the Commons: The Evolution of Institutions for Collective Action. Cambridge University Press. doi:10.1017/CBO9780511807763. Read depth: Secondary lead (publisher listing; design principles summarized via `docs/RESEARCH_SYNTHESIS_AND_CRITIQUE_2026_11.md:37`, full text unread).
- Ostrom, E. (2010). Beyond Markets and States: Polycentric Governance of Complex Economic Systems. American Economic Review 100(3), 641 to 672. doi:10.1257/aer.100.3.641. Read depth: Bibliographic lead (journal listing only).

### Sociology
- Berger, J., Cohen, B. P., and Zelditch, M. (1972). Status Characteristics and Social Interaction. American Sociological Review 37(3), from p. 241. doi:10.2307/2093465. Read depth: Bibliographic lead (Crossref metadata checked; full text unread).
- Halfaker, A., Geiger, R. S., Morgan, J. T., and Riedl, J. (2013). The Rise and Decline of an Open Collaboration System: How Wikipedia's Reaction to Popularity Is Causing Its Decline. American Behavioral Scientist 57(5), 664 to 688. doi:10.1177/0002764212469365. Read depth: Abstract lead (Crossref record).
- Shaw, A., and Hill, B. M. (2014). Laboratories of Oligarchy? How the Iron Law Extends to Peer Production. Journal of Communication 64(2), 215 to 238. doi:10.1111/jcom.12082. Read depth: Abstract lead.

### Philosophy
- Metz, T. (2007). Toward an African Moral Theory. The Journal of Political Philosophy 15(3), 321 to 341. https://hdl.handle.net/10210/2416. Read depth: Abstract lead (repository record).

### Law, standards and policy
- Davidson, A., Iyengar, J., and Wood, C. A. (2024). RFC 9576: The Privacy Pass Architecture. IETF, Informational. https://www.rfc-editor.org/rfc/rfc9576. Read depth: Abstract lead (architecture overview consulted; full RFC text to verify).
- National Telecommunications and Information Administration (2024). Dual-Use Foundation Models with Widely Available Model Weights. Report, July 2024. https://www.ntia.gov/sites/default/files/publications/ntia-ai-open-model-report.pdf. Read depth: Partial read (opening sections of report text checked; full-text verification pending).

### Models used in the pilot (Hugging Face repositories, checked 14 December 2026)
- Qwen/Qwen3-14B-GGUF (Qwen3-14B-Q4_K_M.gguf); Qwen/Qwen3-4B-GGUF (Qwen3-4B-Q4_K_M.gguf).
- google/gemma-3-12b-it-qat-q4_0-gguf (gemma-3-12b-it-q4_0.gguf); google/gemma-3-4b-it-qat-q4_0-gguf (gemma-3-4b-it-q4_0.gguf).
- mistralai/Ministral-3-14B-Instruct-2512-GGUF (Ministral-3-14B-Instruct-2512-Q4_K_M.gguf); mistralai/Ministral-3-3B-Instruct-2512-GGUF (Ministral-3-3B-Instruct-2512-Q4_K_M.gguf).

### Deferred leads (not retrieved during drafting)
- Leland (1979) on licensing and minimum quality standards: candidate DOI did not match the intended article; deferred lead not retrieved during drafting and not cited.
- Elwert and Winship (2014) on collider bias; Henrich, Heine and Norenzayan (2010) on unrepresentative samples; Akerlof (1970); digital-divide literature (Hargittai and others); Goodin (2007) on the all-affected principle: deferred leads not retrieved during drafting and not cited as support (the collider argument in Section 5.3 rests on its own proof sketch).
