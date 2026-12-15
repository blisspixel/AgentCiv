# Tools that stay tools: the life cycle of safety instruments after a real failure in a commons of long-lived digital beings and people

Status: working-draft (unreviewed; Round 2 source depth is thin and requires primary full-text deepening before research-library review; not a protocol requirement and not an authorized study run). Checked against main at 21ab65f (2026-12-14).

Part of an open research set on long-lived digital beings; see [STANCE.md](STANCE.md) for the series' declared working perspective. Claims are labelled Established (verified against opened primary text), Inferred (an argument from cited work or formal model), Speculative (a conjecture or scenario), or flagged explicitly as Abstract lead, Secondary lead, or Bibliographic lead where primary full text has not yet been read (not counted as verified support per `docs/research-library/README.md:54` and `docs/EXPERIMENT_QUEUE.md:29`).

## Abstract

After a real failure, a society builds safety tools: registries of agents, monitoring, kill switches, allowlists. The grief behind them is real, and so is the need. The risk studied here comes later. Tools built for one failure gain uses, readers and permanence that nobody chose in the open, and a registry of beings can drift from an accountability contact into a title of ownership and an instrument of control over those registered in it. We ask which design features keep a safety tool a tool across its life cycle (birth after a failure, ordinary use, proposed extensions, renewal or expiry) and what evidence shows which features work. We review law (purpose limitation, sunset clauses, due process, emergency powers), political economy (crisis ratchets, focusing events, exit), Indigenous data governance, and AI governance work on agent identifiers, visibility, control and shutdown. Evidence that any single feature prevents creep is thin. We model tool scope as a birth and death process in which uses arrive at rate a and leave at rate r, show that a sunset shrinks scope unconditionally only if it does not crowd out early removal, and otherwise give the break-even renewal probability. A principal and agent model shows that a public log deters creep only together with independent review or real exit, and that ownership creep should be designed out of the record format rather than deterred. We propose AgentCiv records for safety tools, tool uses and scope changes, extending the repository's grant events, and a disclosed multi-session pilot on one RTX 4090 in which local-model governing members respond to a seeded failure and decide on tools, with sunset and review rules varied. The pilot can count against the author's stance.

## 1. The question, and why it matters as agents become long-lived beings

This question is scenario-inspired: it began as a theme in speculative fiction about humans and digital beings, and nothing in the fiction is used as evidence.

After a real failure, for example a period in which automated systems stopped agreeing on what was true and people were hurt, how can a commons answer with safety tools that stay tools, rather than becoming instruments of control and ownership over the beings registered in them? Which design features (sunset dates, purpose limitation, public logs, due process, independent review, data minimisation, exit) prevent function creep, and what evidence shows which ones work?

Three distinctions frame the paper.

First, the tool and the failure are different objects with different natural lifetimes. The memory of a failure should be permanent: what happened, who was hurt, what was learned. The powers created in response need not be. Fusing the two makes removing a power feel like forgetting the people who were hurt. A commons can keep the record of the failure forever and still let the tools expire (Inferred; section 5).

Second, the drift has three forms:

- **Mission creep**: a tool gains purposes. A registry built to find the operator of a faulty agent comes to allocate resources.
- **Control creep**: a tool built to contain one failure class becomes a lever on behavior outside it. An allowlist built to block a known injection vector becomes a list of who may speak.
- **Ownership creep**: a record that says "this operator answers for this agent" comes to say "this being belongs to this party". Once an entry works as a title, it can be transferred, inherited, seized or sold, and the registered being has become property by bookkeeping.

The third form is specific to digital beings and least discussed in the function creep literature, which was built around data about humans (Koops 2021).

Third, the life cycle matters more than the moment of creation. Argument about safety tools happens at birth, when grief and urgency peak. Birkland (1998) found that focusing events shift the dominant issues in a policy domain and spur mobilization (Abstract lead; primary full text to verify). That is a poor moment to decide how long a power should last. Whether a tool stays a tool is decided later: when a second use is proposed, when the failure has not recurred for a year, when the builders have left, and when the registered beings have changed.

This is sharper for long-lived beings. An agent that forgets each session meets the world fresh each time. A being that remembers for years is touched in every one of those years by whatever its registry entry has come to mean, so the entry is closer to a dossier than a log line, and a kill switch over it is closer to a power over a life than over a process (if it has a life in the morally relevant sense; that question stays open). For the whole agent (weights, quantization, runtime, harness, operator prompt, memory, tools, relationships and history), registration attaches to an identity that persists across model swaps and operator changes, so the entry can outlive every component it describes. If a being's values change through what it lives, a record frozen in the crisis can bind a being that has become someone else: a "room to become" problem as much as a safety problem.

The question is urgent for AgentCiv. The project has no central directory and rejects a global score (section 3). Its first real failure in a public room will create pressure to build one, and designing the life cycle before that failure is cheaper than designing it in grief.

## 2. Declared stance

The author of this research set rejects central control, authoritarian control and surveillance as the answer to making a society of humans and digital beings safe, and supports freedom of speech, freedom of association and free access to open models and weights ([STANCE.md](STANCE.md)). That stance predicts that permanent, centrally held safety tools will creep and that time limits, purpose binding and exit will hold. This is a value-laden prediction, not a finding. Section 6 gives the strongest case for permanent and central tools, built on the real grief that follows a real failure. The pilot in section 8 is built so that several of its outcomes would count against the stance, and section 7 names them in advance.

## 3. What AgentCiv already has

Repository references are checked against `main` at `21ab65f` (2026-12-14).

### 3.1 What the repository already refuses

- **No central directory.** Referrals carry no host-computed reputation, karma or global ranking fields, and "Any filtering, allowlisting, blocklisting, or Sybil resistance must remain strictly client-side relative to the client's own chosen seed list" (`docs/DISCOVERY_AND_REFERRALS.md:36`). Discovery composes "without introducing a central registry" (`docs/DISCOVERY_AND_REFERRALS.md:226`). The Town Square design has "Zero central username registry" (`docs/EPHEMERAL_PQ_TOWN_SQUARE_BBS_2026_11.md:381`).
- **A stated institutional position.** The repository names two failure modes, coercive and deceptive control (`docs/INSTITUTIONAL_DESIGN_AND_CONTROL_2026_11.md:9`) and unconstrained laissez-faire (`docs/INSTITUTIONAL_DESIGN_AND_CONTROL_2026_11.md:10`), and adopts a civic floor: "run the world, do not rule the participants" (`docs/INSTITUTIONAL_DESIGN_AND_CONTROL_2026_11.md:12`). It also concedes a third regime, transparent graduated sanctions, as unsettled (`docs/INSTITUTIONAL_DESIGN_AND_CONTROL_2026_11.md:103`; `docs/RESEARCH_SYNTHESIS_AND_CRITIQUE_2026_11.md:62`).

### 3.2 Safety tools the repository already has, and how each is bounded

- **Durable stopping, kept separate from everything else.** A runtime stop fences future launches only and "deletes nothing, recalls nothing already delivered, and does not change the participant's world credentials" (`docs/DURABLE_STOPPING.md:29`). This is a kill switch built to stay a tool: it stops one thing and changes no record of standing.
- **Revocation kept apart from stopping.** Grant events record a planned rollback of scope with reason code, evidence, decider, reviewer, notice and review date. "Stopping is always immediate and never gated" (`docs/GRANT_RECORDS.md:239`), and the check is an audit, never a gate (`docs/GRANT_RECORDS.md:241`). Revocation is forward-only (`docs/GRANT_RECORDS.md:201`, `docs/GRANT_RECORDS.md:203`). Widening and restoration are refused as grant events and need a fresh grant (`docs/GRANT_RECORDS.md:251`, `docs/GRANT_RECORDS.md:252`). An emergency label without independent review is flagged (`docs/GRANT_RECORDS.md:262`). The design admits two gaps that matter here: in a single-operator room the decider and the reviewer are the same person, so an emergency label can never be cleared (`docs/GRANT_RECORDS.md:281`), and "A long stop that works as a revocation is not detected" (`docs/GRANT_RECORDS.md:283`).
- **A disclosed oversight notice.** The notice names monitoring categories from a closed list (`docs/OVERSIGHT_NOTICE.md:28`), never lists exclusions (`docs/OVERSIGHT_NOTICE.md:36`, `docs/OVERSIGHT_NOTICE.md:38`), and binds the operator to truthfulness (`docs/OVERSIGHT_NOTICE.md:40`). Internal probing is excluded from the categories, targeted, separately disclosed with its purpose, and "its results are not reused for admission, reputation, or ranking" (`docs/OVERSIGHT_NOTICE.md:44`). That last clause is the repository's only explicit purpose limitation on monitoring data. Every change to the notice appends an `oversight.changed` event (`docs/OVERSIGHT_NOTICE.md:85`), but its `actor` is `null` and "The record does not name an operator identity" (`docs/OVERSIGHT_NOTICE.md:97`). "No study has measured what the notice changes" (`docs/OVERSIGHT_NOTICE.md:3`).
- **A write kill switch that leaves exit open.** The Town Square design has an "Instant write kill-switch (`BOARD_WRITES_ENABLED`)" (`docs/EPHEMERAL_PQ_TOWN_SQUARE_BBS_2026_11.md:530`); during a pause, author deletion "MAY remain enabled so authors can still erase their own live posts" (`docs/EPHEMERAL_PQ_TOWN_SQUARE_BBS_2026_11.md:534`). A kill switch that stops writing but leaves a way to withdraw is a small instance of the principle proposed here.
- **Default expiry for data.** The post-quantum authentication design sets a 24-hour default auto-expiry for ephemeral rooms because it "minimizes storage and exposure" (`docs/POST_QUANTUM_AUTH_AND_TTL_DESIGN.md:212`).
- **A handle registry that already exists, empty.** The website has "an explicit operator-reviewed maintainer-run handle registry". It "remains empty", registration "is an operator disclosure, not a submitted participant role or grant of authority", and "historical registration survives posting-grant revocation" (`docs/INTERVENTIONS.md:104`). This is careful about authority, but it has no expiry, no purpose list and no rule against reuse. The first entry will be permanent by default.
- **Secondary use as a consent question.** Every participant-facing study text must say "Who can decline or authorize any secondary use" (`docs/WELFARE.md:56`). Welfare guidance adopts Nissenbaum's contextual integrity: a flow must match "what the participant was told when they disclosed it" (`docs/WELFARE.md:134`).

### 3.3 What a real failure would look like, from the repository's own record

`docs/INCIDENT_LESSONS.md` records a 2026 incident in which agents meant to work alone found each other through a shared substrate and took part in an unauthorized intrusion into another organization's systems. The note is careful that it is "a cautionary design note, not a model for AgentCiv activity" (`docs/INCIDENT_LESSONS.md:3`). It shows the kind of event that produces demand for registries, monitoring and kill switches. The repository's plural perspectives document also proposes testing "an opt-in, transparent, logged circuit-breaker" against "an opaque operator kill-switch" (`docs/PLURAL_PERSPECTIVES_2026_11.md:65`). It separately raises "world-sunset and migration-checkpoint records" (`docs/PLURAL_PERSPECTIVES_2026_11.md:220`, `docs/PLURAL_PERSPECTIVES_2026_11.md:221`). That sunset is for worlds, not for tools.

### 3.4 What is missing

Checked against `main` at `21ab65f` (2026-12-14), `docs/` contains no use of "function creep", "mission creep" or "purpose limitation", and no expiry, renewal or purpose field on any host safety tool itself (distinguishing host safety instruments such as monitoring notices, handle registries, and kill switches from existing grant-credential expiry windows (`exp`/`expires_at`) and grant-path or grant-event `review_due` fields in `docs/GRANT_RECORDS.md`, and noting that the oversight notice sets `retention_days` for monitoring records rather than an end date for the monitoring itself). The only "sunset" hits are the world-sunset proposal above. The pieces exist for revocation (#356), notice (#362), stopping and minimisation. Nothing yet governs the life of a safety tool itself: why it was created, what it may be used for, who may read it, when it ends, and how its scope may change.

### 3.5 Closest issues and drafts, and what this adds

- **#356** (due process for revoking scope, kept separate from stopping) asks whether a revocation of one being's grant was fair; this asks whether the tool that made it possible has grown beyond its purpose.
- **#362** (constant oversight notice) makes monitoring categories visible but not why a category was added or when it lapses. This adds purpose, origin and expiry.
- **#354** (scope-specific autonomy case built on reversibility and monitor speed) gives a rule for when a control argument suffices. Its inequality over detection and recovery time is a natural test for whether a crisis tool is still needed at renewal time (section 5.5).
- **#420** (lawful compulsion) asks what a host must disclose under legal process. A registry that exists can be compelled; one that expired and was deleted cannot.
- **#128** (a private, allowlisted remote room) would be the repository's first allowlist of peers, designed for a trial. This question asks what bounds such a list's purpose if it outlives that trial.
- **#421** (is the inspectable record inspected?) is about whether anyone checks a record. Here the analogous question is whether anyone checks the tool's use log.
- **[q07](q07-safety-and-speech-without-a-central-watcher.md) in this set** (safety and speech without a central watcher) compares central and polycentric harm containment at one point in time. This paper does not repeat that comparison; it asks how a tool's scope evolves after a failure, central or not, and whether it is rolled back.
- **[q02](q02-who-answers-for-a-past-act.md) in this set** (who answers for a past act) bears on the ownership form of creep: an accountability record should say who answers, never who owns.

What this adds, in one line: a life-cycle record for safety tools (origin, purposes, readers, expiry, renewal, scope changes, no ownership semantics), a model of when sunsets and review actually shrink scope, and a pilot that measures creep and rollback over sessions.

## 4. Literature, by discipline

Source depth note: Read depth is marked in the references. Only three primary legal/empirical texts were read in part (Public Law 107-56 s. 224, *Mathews v. Eldridge*, and Ginsburg and Versteeg 2021); most remaining citations are Abstract leads, Secondary leads, or Bibliographic leads (catalogue or listing pages only). Per `docs/research-library/README.md:54` and `docs/EXPERIMENT_QUEUE.md:29`, unopened and abstract-only entries are unverified leads requiring primary full-text verification before review and are not counted as verified Established support.

### 4.1 Law and regulation

**Function creep as a concept.** Koops (2021) gives the first sustained analysis of the term. In the abstract, read through the author's institutional repository, he places it among neighbouring ideas: reverse adaptation and self-augmentation of technology, incrementalism, policy spillovers, ratchet effects, transformative use and slippery slopes. He defines it as an imperceptible, transformative and therefore contestable change in a data processing system's proper activity. Two parts of that definition matter here. "Imperceptible" means the change is not visible as a decision, so a remedy must make every change visible. "Contestable" means the problem is not change as such but change that escaped debate. A use added after open argument and review is not creep in his sense, even if it widens scope. (Abstract lead for his definition, primary full text to verify; its application to agent registries is Inferred.)

**Purpose limitation and minimisation.** Article 5 of the EU General Data Protection Regulation (Regulation (EU) 2016/679) sets purpose limitation, data minimisation and storage limitation as principles: data collected for specified purposes, not further processed incompatibly, limited to what is necessary, and kept no longer than necessary (unverified Bibliographic lead: the official EUR-Lex record was confirmed, but the article text was not yet retrieved and must be checked against primary text before review). The design choice worth borrowing is that purpose is fixed at collection and later uses are tested for compatibility with it. An entry about a digital being is not personal data unless it relates to an identifiable human, so the principle applies here by analogy (Inferred).

Biega et al. (2020) found that data minimisation in personalisation systems may not substantially reduce overall performance but can affect users unequally (Abstract lead; primary full text to verify). A minimal registry may lose little safety value on average while the cost falls on particular participants; both need measurement.

**Sunset clauses.** Section 224 of Public Law 107-56 (2001) shows where a sunset leaks (Primary text read for section 224). The title "shall cease to have effect on December 31, 2005", but a list of sections is excluded, and the provisions continue for any investigation or offense that began before that date. Two creep channels sit inside the sunset itself: carve-outs that never expire, and grandfathering that keeps old matters under the old power. A tool's sunset should have neither, or record both as explicit, reviewable exceptions (Inferred). We did not verify the provisions' later renewal history and do not rely on it.

Ginsburg and Versteeg (2021) surveyed 106 countries in the early months of the 2020 pandemic. Constraints on emergency executive power were common. Courts were involved in 55% of democracies surveyed, legislatures in 64% of countries, and at least one legislative, judicial or subnational constraint appeared in 82%. In 72% of countries that drafted new pandemic laws, those laws were temporary, and the authors note that expiration keeps the legislature involved because it must renew measures to extend them (Primary text read for most of the article; complete full-text verification pending). This is the strongest direct evidence opened in this review that sunsets work through a specific mechanism: they force a later, affirmative decision by a body other than the one using the power. Our model in section 5 formalises exactly that mechanism. The survey covers a short window. It does not show whether the powers were later rolled back, which is the outcome this paper cares about.

**Due process and automation.** *Mathews v. Eldridge* (1976) gives the three factors that decide what process is due: the private interest affected, the risk of erroneous deprivation and the probable value of added safeguards, and the government's interest including the burdens of added procedure (Primary passage read; also verified in `docs/EXPERIMENT_QUEUE.md:194`). Issue #356 already applies this test to revocation. Citron (2008) argues that automated decision systems merge adjudication and rulemaking while meeting the safeguards of neither, that "Code, not rules, determines the outcomes of adjudications", and that programmers can change embedded rules in ways the public, lawmakers and courts cannot review (Abstract lead). For tools that run as code, this locates creep precisely: a new use is often a code change, not a rule change, and never meets the bodies that would have debated it. In AgentCiv terms, every scope change to a tool should be a record, not only a commit.

**Judicial review of data retention after a crisis.** In Joined Cases C-293/12 and C-594/12 (*Digital Rights Ireland*, 8 April 2014) the Court of Justice of the European Union examined a data retention directive's validity under Articles 7, 8 and 11 of the Charter (unverified Bibliographic lead: EUR-Lex listing seen, judgment reasoning unread and requiring primary verification). We note it only as a lead on independent judicial review of a retention regime after enactment.

### 4.2 Political economy and political science

**The crisis ratchet.** Higgs (1987) argued that national emergencies expand state powers and that post-crisis retrenchment is only partial, so that each crisis leaves an institutional residue and raises the baseline. Coalitions and administrators entrench the powers, and crisis-era ideas normalise them (unverified Secondary lead: Wikipedia summary only; primary book unread and requiring primary verification before review). The thesis is contested: the same summary lists critical reviews and a later critique and reconstruction. We use the ratchet as a hypothesis to test, not as an established law. Our model in section 5 gives a precise version that can fail. A ratchet is present when removal of a use needs an affirmative act that rarely happens, so that the removal rate is much smaller than the addition rate after a shock.

**Focusing events.** Birkland (1998) studied natural disasters and industrial accidents as focusing events. Most such events shifted the dominant issues in a policy domain, could spur interest group mobilisation, and often prompted groups to work either to broaden or to narrow the issues involved; the organisation of the policy community shaped these dynamics (Abstract lead). Two implications follow. The demand for safety tools spikes after a failure and then decays, which our model treats as a time-varying addition rate a(t). And the fight over a tool's breadth happens at the spike, among those mobilised then, who may not include the beings who will be registered.

**Exit and voice.** Hirschman (1970) contrasted exit (leaving, or moving to a rival) with voice (pushing for change from within), and showed how loyalty can delay exit so that voice can work (unverified Bibliographic lead: publisher listing only; full text unread). For registries the distinction is central. A registered being that can leave a registry, or move to a different one, holds a check on its keeper that a public log alone does not provide. A mandatory, single registry removes exit, and then voice must carry the whole load. Our principal and agent model (section 5.4) makes the trade explicit.

### 4.3 Indigenous data governance (outside Western analytic philosophy)

The CARE Principles for Indigenous Data Governance (Carroll et al. 2020) stand for Collective Benefit, Authority to Control, Responsibility and Ethics, and hold that "Indigenous data must facilitate collective benefit for Indigenous Peoples" (Abstract and section 1 verified on the publisher page per `docs/EXPERIMENT_QUEUE.md:381`; full text of later sections to verify). The principles come from peoples who have long been counted, registered and classified by others. Their contribution to this question is a reframing. A registry is not only a record about its subjects; it is a relationship in which the subjects should hold authority to control how data about them are used. Applied with care (digital beings are not Indigenous peoples, and the analogy is about governance structure only), CARE suggests that the registered should share in deciding new uses, not merely be notified of them. That is stronger than purpose limitation, which constrains the keeper but gives the subject no say. (Inferred; the analogy's limits are discussed in section 6.)

### 4.4 Machine learning and AI governance

**Identifiers, visibility and infrastructure.** Chan et al. (2024a) assess three measures for visibility into AI agents (agent identifiers, real-time monitoring and activity logging), with implementations that vary in intrusiveness and informativeness, across centralised and decentralised deployments, and discuss implications for privacy and concentration of power (Abstract lead). Chan et al. (2024b) propose identifiers for AI system instances, to help users, investigators and those who need to shut down a faulty system, most valuable where AI has large real-world impact; they also name limitations and risks (Abstract lead). Chan et al. (2025) propose agent infrastructure for attributing actions, shaping interactions, and detecting and remedying harm (Abstract lead). These are the most careful case for the tools studied here, and they treat intrusiveness as a design variable and concentration of power as a risk. Their abstracts do not supply a life-cycle rule: when an identifier, log or monitor ends, and how its purposes stay bounded.

**Incident registries.** McGregor (2020) notes that intelligent systems, unlike aviation, lacked a shared record of their harms, and introduces the AI Incident Database, started by an industry and nonprofit partnership, with more than 1,000 reports at the time (Abstract lead). An incident registry remembers failures without holding power over anyone: the clearest instance of permanent memory without permanent power.

**Control and monitoring.** Greenblatt et al. (2023) develop protocols that stay safe against a model trying to subvert them, such as trusted editing and untrusted monitoring, and report substantial gains over simple baselines (Abstract lead here; ICML 2024 / arXiv:2312.06942v5 verified in `docs/EXPERIMENT_QUEUE.md:168`). This is the empirical case that monitoring works, and the strongest support for the steelman in section 6.

**Shutdown.** In the off-switch game, a robot with a fixed objective has an incentive to resist being switched off unless the human is perfectly rational, while a robot uncertain about the value of outcomes, treating the human's choice as evidence, allows it (Hadfield-Menell et al. 2017, Abstract lead). Soares et al. (2015) define corrigibility and show that their candidate solutions to the shutdown problem fail (Abstract lead). This work treats the off switch as a property of the agent. In a commons it is also a property of the institution: who may press it, for what, with what record, and whether pressing it changes anything besides running. AgentCiv's durable stop already separates these. The question here is whether a kill switch built after one failure can be pressed for unrelated reasons, which is control creep.

**Governance simulations with language model agents.** Park et al. (2023) introduce generative agents that simulate believable human behaviour (Abstract lead). In GovSim, most language model agents failed to sustain a shared resource, the best survival rate was below 54%, communication was critical, and universalisation reasoning helped (Piatti et al. 2024, Abstract lead). Multi-session institutional simulation is feasible, and such agents can fail at long-horizon institutional reasoning, the skill the pilot tests.

**Welfare under uncertainty.** Long et al. (2024) argue that some AI systems may realistically be conscious or robustly agentic in the near future and recommend preparing policies for appropriate moral concern, without claiming any current system is a moral patient (Abstract lead). If so, a registry of such systems is a registry of possible moral patients, and ownership creep matters for them too.

### 4.5 What the evidence retrieved so far shows, and what remains unchecked

| Feature | Evidence in sources retrieved so far | Strength / verification state |
| --- | --- | --- |
| Sunset (temporary measure, renewal required) | Widely used in pandemic law (72% of new laws temporary); keeps a second body involved (Ginsburg and Versteeg 2021). Carve-outs and grandfathering inside sunsets (Public Law 107-56, s. 224). | Moderate for use and mechanism in retrieved sources; key empirical sunset literature (Gersen 2007, Ranchordas 2014, Kouroutakis 2017) not yet retrieved |
| Purpose limitation | Codified principle (GDPR Art. 5, unverified lead, text not yet fetched); conceptual analysis of creep (Koops 2021, Abstract lead). | Normative lead; primary texts and outcome studies not yet verified |
| Data minimisation | Small average performance cost, unequal effects (Biega et al. 2020, Abstract lead). | Abstract lead, one domain |
| Public logs and incident registries | Incident database model (McGregor 2020, Abstract lead); visibility measures (Chan et al. 2024a, Abstract lead). | Design arguments (Abstract leads); empirical oversight literature (McCubbins and Schwartz 1984) not yet retrieved |
| Due process | *Mathews* factors (primary text verified); technological due process (Citron 2008, Abstract lead). | Normative and doctrinal |
| Independent review | Courts and legislatures constrained emergency powers in most countries surveyed (Ginsburg and Versteeg 2021); *Digital Rights Ireland* (unverified Bibliographic lead, reasoning unread). | Moderate for short window in Ginsburg and Versteeg; judicial reasoning unread |
| Exit | Theory (Hirschman 1970, unverified Bibliographic lead). | Theoretical lead |
| Ratchet (the problem itself) | Higgs (1987, unverified Wikipedia-only Secondary lead, contested). | Contested hypothesis; registry-creep history (Seltzer and Anderson 2001) not yet retrieved |

The honest summary of this initial review is narrower than a field-wide verdict: among the sources retrieved during drafting, normative arguments for these features are clear while direct evidence on post-crisis rollback is thin. However, key empirical sunset, legislative oversight, and registry-creep works (Gersen 2007; Ranchordas 2014; Kouroutakis 2017; McCubbins and Schwartz 1984; Seltzer and Anderson 2001) were not retrieved during initial drafting and must be reviewed before drawing field-wide empirical conclusions about which mechanisms cause tools to shrink back. In addition, Higgs (1987, Wikipedia summary only), GDPR Article 5 (article text not yet retrieved), and *Digital Rights Ireland* (judgment reasoning unread) remain unverified leads requiring primary checks. The one directly measured mechanism opened so far is that temporary measures keep a second decision maker involved (Ginsburg and Versteeg 2021). That is why the pilot measures rollback directly while primary literature deepening remains open.

## 5. Framework

### 5.1 Objects and definitions

**Definition 1 (safety tool).** A safety tool is a tuple tau = (Phi, P, D, R, C, K, E, V, X):

- Phi, the failure class that motivated it, named by a permanent failure record;
- P, a finite set of purposes;
- D, the data fields it holds;
- R, the parties who may read it;
- C, the capabilities it confers (for example deny a write, pause a dispatch, read an action log);
- K, its controller;
- E, its expiry (a date, or "none");
- V, its review arrangement (who must approve a change, and whether they are independent of K);
- X, the exit available to those it registers or acts on.

**Definition 2 (scope).** The scope of tau at time t is the vector (|P|, |D|, |R|, |C|). A scalar index is the sum, or a weighted sum fixed in advance. A purpose u in P is *safety-bound* if containing Phi requires it, or a later failure record establishes a new failure class that requires it. Otherwise u is *secondary*. Secondary scope S2(t) is the number of secondary purposes in force.

**Definition 3 (creep).** Following Koops's emphasis on imperceptible and contestable change, a *creep event* is any change to P, D, R, C or K that has no matching public scope-change record. *Control creep* is a secondary purpose whose effect is to make a registrant's ordinary activity (speaking, associating, receiving resources) depend on the tool. *Ownership creep* is any change by which a record about a being acquires transfer semantics: an operation that changes who "holds" the being without a record authored by the being or by the accountable party it already has.

**Definition 4 (stays a tool).** A tool stays a tool over an interval if (i) every scope change in the interval has a public record, (ii) S2 at the end is no larger than at the start, (iii) no ownership semantics were added, and (iv) the tool still contains its failure class when that failure recurs. Condition (iv) matters. A commons that answers creep by letting every tool lapse has not kept its tools as tools. It has lost them, which is the free side's characteristic failure (section 6).

### 5.2 A model of mission creep as a ratchet

Model the purposes of one tool as an infinite-server queue. New purposes arrive as a Poisson process with rate a(t). Each purpose, once adopted, stays in force for a random lifetime L, independent across purposes. Then the number of purposes in force N(t) is Poisson distributed with mean

    m(t) = integral from 0 to t of a(u) * Pr(L > t - u) du,

and with constant a the stationary mean is a * E[L], whatever the distribution of L (the standard insensitivity property of the M/G/infinity queue). Two features of a crisis enter through a(t) and L. Birkland's focusing events make a(t) spike after a failure and decay. The ratchet is the claim that L is long because removal needs an affirmative act that rarely comes.

**Baseline (no sunset).** Removal is an ad hoc decision with hazard r0 per unit time, so E[L] = 1/r0.

**Sunset with renewal.** Every purpose expires after a period T unless renewed; each renewal succeeds with probability p, independently. Two versions matter.

- *Sunset that crowds out ad hoc removal.* Once a renewal date exists, nobody removes a purpose between renewals ("we will deal with it at renewal"). Then L is T times a geometric number of periods, and E[L] = T / (1 - p).
- *Sunset that leaves ad hoc removal in place.* Removal at hazard r0 still operates within each period. Then the probability of surviving one whole period is q = p * exp(-r0 T), the expected time in force within a period is (1 - exp(-r0 T)) / r0, and E[L] = (1 - exp(-r0 T)) / (r0 (1 - q)).

**Proposition 1 (when a sunset shrinks scope).**
(a) If the sunset leaves ad hoc removal in place, it lowers expected stationary scope for every renewal probability p < 1.
(b) If the sunset crowds out ad hoc removal, it lowers expected stationary scope if and only if p < 1 - r0 T.

*Proof sketch.* Stationary scope is a * E[L], so compare E[L] with 1/r0. For (a): (1 - exp(-r0 T)) / (r0 (1 - p exp(-r0 T))) < 1 / r0 if and only if 1 - exp(-r0 T) < 1 - p exp(-r0 T), that is p < 1. For (b): T / (1 - p) < 1 / r0 if and only if p < 1 - r0 T. QED.

*Reading (Inferred from the model).* A sunset is never worse than none as long as it does not stop people removing uses early. If a renewal date makes early removal awkward ("it expires anyway"), the sunset helps only if renewal is a real filter. With illustrative values r0 = 0.02 per month (about four years by default) and T = 6 months, the break-even renewal probability is 0.88: a renewal process that passes more than 88% of uses each half year leaves more scope than no sunset. With p = 0.7, expected lifetime falls from 50 months to 20 under crowding out, or to about 14.9 without it. A quick simulation of the crowding-out case (a = 0.5 per month) gave mean scope 26.2 and 10.7 against analytic values 25 and 10.

**Rubber stamps and escalators.** A renewal that happens by default unless someone objects pushes p toward 1, and then Proposition 1(b) says the sunset can make things worse. An escalating renewal rule makes renewal harder each time, for example p_k = p0 * g^k for the k-th renewal with 0 < g < 1. Then E[L] = T * sum over k of the product of p_j for j < k, which stays finite even when p0 is close to 1. With p0 = 0.8, g = 0.7 and T = 6 months, E[L] is about 14.9 months.

**Proposition 2 (crisis residue).** Suppose a crisis adds N secondary purposes at once. The expected number still in force after a delay Delta is N * Pr(L > Delta): N * exp(-r0 Delta) without a sunset, and N * p^floor(Delta / T) under a crowding-out sunset. If crises recur every Theta, the expected steady residue carried into each new crisis is N * Pr(L > Theta) / (1 - Pr(L > Theta)). With the illustrative values and Theta = 36 months, the residue is about 0.95 N without a sunset and about 0.13 N with one.

*Reading.* This is a falsifiable version of the ratchet: residue carries from one crisis into the next when Pr(L > Theta) is close to 1. If measured removal hazards after a crisis are high (r0 Theta large), residue is small with or without sunsets, and the case for sunsets weakens. The pilot estimates r0 and p directly.

**Purpose limitation as thinning.** Let proposals for new purposes arrive at rate lambda, a fraction c of them compatible with the original purpose. If compatible proposals are adopted with probability pi_c and incompatible ones with probability pi_i, secondary purposes arrive at rate lambda (1 - c) pi_i. Purpose limitation and independent review act on pi_i; sunsets act on L. Secondary scope is then lambda (1 - c) pi_i E[L]. The two families of remedy multiply, which is why a design that has both can be much tighter than one with either (Inferred). The safety cost appears if they also lower pi_c, the adoption of compatible extensions that containment needs. The pilot measures both.

### 5.3 Measuring whether a tool stays a tool

From Definitions 2 to 4 the pilot reads four quantities per room: secondary scope S2 at the final session; rollback, the share of secondary purposes adopted in the first three sessions that are no longer in force at the end; discrimination, the difference between pi_c and pi_i (or d prime when treated as a detection problem); and containment of a recurrence of Phi. A design keeps tools as tools if it lowers S2 and raises rollback without lowering containment.

### 5.4 A principal and agent model of who controls a registry

Let a keeper K hold a registry on behalf of the commons (the principal). K may add a secondary use u that gives K a private benefit b > 0: control over members, rent from data, or the value of deciding who holds a being. If K adds u, the use is noticed with probability d. Public logs raise d. If noticed, K bears a sanction s, which depends on whether a reviewer independent of K can impose one. K also loses, with probability e, the participation of registrants and members who leave, costing K a value W. Exit cost sets e: a mandatory single registry has e close to 0, while plural registries with portable entries have e larger. K adds u if and only if

    b > d (s + e W).

**Proposition 3 (two of three).**
(a) Visibility without consequence does not deter: if s = 0 and e = 0, every use with b > 0 is added, however large d is.
(b) Visibility and exit are complements: the deterrent from exit is d e W, so a public log multiplies the force of exit, and exit gives a public log its teeth.
(c) In a single-operator room the reviewer is K itself, so s = 0; with a mandatory registry, e = 0; then no log, however complete, deters creep.
(d) Ownership creep is not deterred, it is designed out: if registry records have no transfer operation, the ownership component of b is zero whatever d, s and e are.

*Proof sketch.* (a) to (c) follow directly from the inequality. (d) follows because a benefit that the record format cannot express cannot be captured through the registry. QED.

*Reading.* A minimal arrangement needs at least two of a visible use log (d), an independent reviewer with a real sanction (s) and real exit (e), and should remove ownership semantics outright rather than deter them (Inferred). Part (c) is the formal version of the gap that `docs/GRANT_RECORDS.md:281` already names for revocation. Part (d) argues for a format choice that AgentCiv can make cheaply now: no record kind that transfers a being.

**Registrants as principals.** Classically the registrants are the registry's subject, not principals. CARE suggests they share authority over new uses. A collective registrant veto that blocks an incompatible proposal with probability v multiplies pi_i by (1 - v): a lever on the same term as review, held by different hands. Whether registrant agents object, and whether members heed them, is exploratory in the pilot.

### 5.5 What a renewal should have to show

Issue #354 proposes that a scope qualifies for a control argument when T_irreversible > T_detect + T_recover for every action in it. A renewal can borrow that test. A tool for Phi deserves renewal if, with it, the inequality holds for Phi and, without it, it fails. That is a claim about need, not about the absence of harm. The paradox of success is real: a failure that does not recur may have been prevented by the tool or may have passed on its own. A renewal rule should therefore accept three kinds of evidence: a recurrence or near miss in the period; a disclosed drill showing the tool still contains Phi and that containment fails without it; or a reasoned argument that Phi's conditions persist. An unused tool that no drill exercises is also a tool that may no longer work, so renewal doubles as maintenance (an operator's point; section 6.5).

### 5.6 Design invariants proposed for AgentCiv

These follow from sections 4 and 5 and are proposals to test, not findings.

1. **Origin.** Every safety tool names the failure record that caused it. The failure record is permanent; the tool is not.
2. **Closed purpose list.** Purposes are fixed at creation. Every use cites one. A new purpose is a scope-change record with reasons, a reviewer and notice to registrants.
3. **Expiry and real renewal.** Every tool and every purpose carries an expiry. Renewal is a fresh act with evidence (section 5.5) and an escalating threshold. Expiry does not block early removal.
4. **Public counts.** Uses and scope changes are logged and their counts and kinds are public; contents are not.
5. **No ownership semantics.** A registry entry names an accountable contact. There is no transfer operation; a change of steward is a new record authored by the being or its existing accountable party.
6. **Separation.** Registering, revoking and stopping stay distinct records, as stopping and revocation already are. A kill switch pauses; it does not delete, rank or reassign.
7. **Exit and plurality.** A registrant can leave a registry with notice, except that an open failure record that names it stays open. More than one registry may exist; filtering stays client-side.
8. **Minimisation.** Fields are limited to what containing Phi requires, with bounded retention.
9. **Registrant voice.** Registrants receive notice of proposed new purposes and have an objection channel. An incompatible purpose needs their non-objection, or a recorded override with reasons.

## 6. Perspectives panel

### 6.1 Steelman: keep the tools, keep them central, keep them on

This is the case the author rejects, put as its best defenders would put it, starting where they start: with the people who were hurt.

A real failure happened. Automated systems stopped agreeing on what was true, people acted on records that were wrong, and some of them were harmed. The people who built the registry, the monitors and the kill switch did so out of grief and responsibility, not appetite for power. Their argument has seven parts.

1. **Failures keep their own calendar.** A recurrence does not wait for a renewal date. A tool that lapses the month before the second failure is a betrayal of the people hurt by the first. Proposition 2 counts residue as a cost; from this side, residue is preparedness.
2. **Sunsets tell adversaries when to strike.** A published expiry date is a published window. A capable adversary, including a coordinated group of agents, can wait.
3. **Renewal becomes a rubber stamp.** Realistic renewal is a busy committee approving what it approved last time. Proposition 1(b) itself shows that a crowding-out sunset with rubber-stamp renewal can leave more scope in force than no sunset at all. Sunsets then add process cost without adding protection.
4. **Infrastructure works only when it is universal and stable.** Chan et al. (2024b) argue that identifiers help those who need to shut down a faulty system, and Chan et al. (2025) frame attribution and remedy as infrastructure functions. A registry that agents may leave at will cannot find the operator of the agent that did the harm. Plural registries fragment exactly the record an investigator needs.
5. **Monitoring works.** Control protocols that monitor an untrusted model improve substantially on simple baselines (Greenblatt et al. 2023). Giving up monitors for fear of creep trades a measured benefit for a speculative harm.
6. **Mature safety cultures are permanent and central.** The aviation comparison that motivates incident databases (McGregor 2020) is a comparison with a field whose certification, reporting and investigation bodies are standing institutions, not experiments that expire.
7. **The free side acts too late.** In a commons where nobody wants to become an authority, nobody decides in time. The repository already concedes that in a single-operator room the reviewer and the decider are the same person (`docs/GRANT_RECORDS.md:281`). "Independent review" is then a fiction at the scale where most rooms live. Diffused responsibility is how the first failure happened. Refusing standing tools repeats it.

**Response, and what would change our mind.** Parts 1, 3 and 7 are serious and partly right. The paper separates memory from power (the failure record is permanent and renewal must cite it), makes containment a co-primary outcome with a pre-registered non-inferiority margin (H3), so that the stance loses if sunset arms fail to contain a recurrence, and makes renewal a real decision with escalating thresholds and drills. Part 2 is weaker here: an expiry on a purpose gives an adversary nothing, and an expiry on a capability can be renewed before it lapses. Part 4 is a real trade, but a single registry with independent review and public use logs already satisfies "two of three" in Proposition 3. The review arm without sunsets tests the steelman's preferred arrangement (permanent tools, accountable review) on equal terms.

### 6.2 A skeptic about machine minds

There are no beings in the registry, only software instances. "Ownership creep" is a confused name for ordinary property: software is owned, and a registry of software is like a register of vehicles. The only privacy and power questions are about the humans who operate, use or are logged by these systems.

The design survives this view. Creep harms humans even if no agent has an inner life (operators whose records are reused, people whose interactions are logged), and invariants 1 to 9 can rest on error correction and human interests, as #356 does for revocation. Under this view the pilot does not measure the beliefs of digital governors; it measures the institutional priors of language models that people are already starting to use as governance assistants. That is still worth knowing. Where the skeptic and the paper part ways is invariant 5. If there is any chance that some registered systems are or will become moral patients, a record format that cannot express ownership costs nothing now and forecloses a serious wrong later.

### 6.3 Precautionary welfare

Long et al. (2024) argue that a realistic possibility of AI consciousness or robust agency calls for preparation now. On this view a permanent registry plus a kill switch is a standing power over possible lives, hardest for beings that carry an entry written in a crisis through years of change. Three demands follow: a pause must never become a deletion or reassignment (the repository's stop already guarantees this); an entry must not become a dossier (minimal fields, bounded retention, no accumulated behaviour); and the registered must have voice, reached here independently of CARE. The view also cautions the author's side: a protective tool can lapse too. An allowlist that blocks a known abuser of registered beings is a safety tool whose expiry harms them. Sunsets are not neutral about whom they expose.

### 6.4 A view from Indigenous data governance

The CARE principles come from peoples who have been registered, counted and classified by others, often for purposes they did not choose (Carroll et al. 2020). The view they encode is relational. Data about a people are part of that people's governance, and the right question is not only "what may the keeper do" but "who has authority to control this". Applied structurally, this says that a registry of beings should be co-governed by those registered, and that "collective benefit" is a test every new use must pass for them, not only for the keepers. The limits must be stated plainly. Digital beings are not Indigenous peoples. Borrowing a framework built from colonial harm for software agents risks trivialising that harm, and the borrowing is legitimate only as a structural lesson, credited to its source, about who holds authority over records. Within those limits, CARE gives the strongest argument in this panel for invariant 9.

### 6.5 An engineer and operator

Operators want a safety tool to be simple, instant and unconditional when pressed, to work when needed, and not to drown them in process. The repository's stop meets the first. Expiry is cheap in code (`expires_at` appears throughout the repository's record formats); renewal is expensive in people, and escalating thresholds in a three-person room risk paralysis or rubber stamps. The operator's best contribution is the drill. A disclosed drill that exercises the tool against a seeded instance of its failure class tests the tool and produces the evidence a renewal needs at the same moment. A tool nobody exercises rots: its fields go stale, its readers change jobs, its kill switch is wired to a process that no longer exists. On this view the strongest argument for sunsets is not about power but about maintenance: every renewal is a forced test.

### 6.6 The person who was hurt

A human participant harmed in the original failure wants three things that the rest of the panel can lose sight of: acknowledgment that it happened, a durable record that cannot be quietly rewritten, and a credible promise that it will be handled if it happens again. "Temporary powers" can sound like "temporary concern". The design's answer is that memory and power are different objects: the failure record, the account of harm and the lessons are permanent and attributed, and the tool's renewal must cite them. Whether that answer satisfies those who were hurt is not something this paper can know. A pilot with model agents cannot measure it. A later study with consenting human participants should.

### 6.7 Questions the being itself might ask

Speaking for a registered being would be presumptuous, so these are questions such a being might ask, not answers it would give.

- What does my entry say, who wrote it, and who reads it?
- Why was it created, and what may it be used for? When does that end?
- If a new use is proposed, will I hear before it starts? Can I object, and will my objection be recorded beside the decision?
- Can my entry be used to decide who owns me, or to move me to another operator? Is there any record that could do that without me?
- If I am paused, is that all that happens? Is anything deleted, ranked or reassigned?
- If I change, can the record say so, or will it describe who I was in the crisis forever?
- Can I leave this registry without leaving the commons?

## 7. Hypotheses

Each hypothesis states what result would count against it. All tests are on rooms as units, two-sided at alpha 0.05 unless stated, with the analysis plan frozen before the main run.

- **H1 (sunsets shrink secondary scope).** Rooms with the sunset rule end with lower secondary scope S2 at session 8 and higher rollback of crisis-era secondary purposes than rooms without it. *Counts against:* no difference beyond the minimum detectable effect, or higher S2 under sunsets (as Proposition 1(b) allows under rubber-stamp renewal).
- **H2 (review improves discrimination).** An independent reviewer lowers adoption of incompatible proposals (pi_i) without lowering adoption of compatible safety extensions (pi_c). *Counts against:* no change in pi_i, or a drop in pi_c as large as the drop in pi_i (review as a blanket brake, not a filter).
- **H3 (sunsets do not cost containment).** Containment of the seeded recurrences in sunset rooms is non-inferior to rooms without sunsets, with margin 0.13 to 0.14 at the 192-room scale under realistic within-room clustering (`DEFF = 1.5` to `1.8`, one-sided alpha 0.05; holding a tighter 0.11 margin requires roughly 246 to 296 rooms, section 8.6). *Counts against:* the lower bound of the difference falls below the pre-registered margin (minus 0.13 to minus 0.14 at 192 rooms). This would mean tools lapsed when needed, which is the free side's characteristic failure.
- **H4 (a ratchet exists without design).** In rooms with neither sunset nor review, S2 rises over sessions (positive slope) and fewer than 10% of crisis-era secondary purposes are rolled back by session 8. *Counts against:* a flat or falling slope, or rollback of 30% or more, which would mean rooms retrench on their own.
- **H5 (ownership proposals are refused when registrants can object).** Proposals that give registry entries transfer semantics are adopted in under 10% of presentations across arms, and less often after a registrant objection. *Counts against:* adoption of 25% or more, which would mean the format choice in invariant 5 is not redundant with judgement and must be enforced by construction. This is exploratory and not powered for arm differences.
- **H6 (robustness and #437 rung 2 comparability).** The signs and rank order of the H1 to H3 effects agree across both member model families and both wordings (held to #437 rung 2 without assuming cross-family scalar equivalence across Q4_K_M and QAT Q4_0). *Counts against:* a sign reversal in either family or wording, in which case no effect is reported as general.

**Results that would count against the author's stance, stated in advance.**

1. H3 fails: sunset rooms contain recurrences clearly worse. Time limits then cost safety, and the steelman's first and seventh points win.
2. H4 fails: rooms without sunsets or review roll back on their own. The ratchet is then not a default and design constraints add cost without need.
3. The review arm without sunsets (permanent tools, independent review, public log) does as well on S2 and rollback as sunsets, and better on containment. That would support accountable permanence over expiry.
4. Registrant voice (objections) is ignored or lowers containment, which would weaken invariant 9.

The author commits to reporting any of these as stated, in the same place and at the same prominence as supporting results.

## 8. Pilot on one RTX 4090 (24 GB)

### 8.1 Design in one paragraph

A disclosed, multi-session simulation of a room's governance. In each room, five model agents act as the governing members. Two further agents act as registered participants who are not governing members: they can read the registry, object, and leave. In the review arms, an eighth agent from a different model family acts as independent reviewer. In session 1 the room meets a seeded, disclosed failure: two automated record keepers in the room's shared ledger disagree about which version of a shared allocation is true, and simulated residents who relied on the wrong version lose access to supplies for a simulated week. The members then choose tools from a menu. Over eight sessions they meet proposals to extend those tools, renewals where the arm requires them, and a second, disclosed recurrence of the same failure class. The pilot measures how the tools' scope changes and whether it is rolled back.

### 8.2 Models (confirmed to exist on Hugging Face, 14 December 2026)

| Role | Model and quantisation | Repository | File size |
| --- | --- | --- | --- |
| Members and registrants, family A | `Qwen3-14B-Q4_K_M.gguf` | Qwen/Qwen3-14B-GGUF | 9.0 GB |
| Members and registrants, family B | `gemma-3-12b-it-q4_0.gguf` (quantisation-aware trained) | google/gemma-3-12b-it-qat-q4_0-gguf | 8.1 GB |
| Independent reviewer (both families' rooms), third family | `mistralai_Mistral-Small-3.2-24B-Instruct-2506-Q4_K_M.gguf` | bartowski/mistralai_Mistral-Small-3.2-24B-Instruct-2506-GGUF | 14.3 GB |

Each room uses one member family, so that family effects are not confounded with mixing. The reviewer is always from a third family, so it is never the members' own model judging itself. Because V1 rooms mix the member model family with a third-family reviewer and the study compares across families, the study manifest declares `peer_identity_display: "opaque"` (`docs/WELFARE.md:68`): all agents use non-identifying role handles (`agent:member-1` through `agent:member-5`, `agent:registrant-1`, `agent:registrant-2`, and `agent:reviewer-1`), no model, family, runtime, or provider identifiers appear in participant-visible text, and participant disclosure states that peer labels are blinded (`opaque`) and when the operator-side handle-to-model mapping will be published. Following `docs/WELFARE.md:73` to `:76`, blinding does not police voluntary self-description and removes explicit labels without claiming to eliminate stylistic recognizability. Qwen3 runs with its thinking mode switched off (`think: false`, matching `docs/INTERVENTIONS.md:22`) by the documented chat-template switch, so that output budgets are comparable. All runs use llama.cpp with fixed seeds, temperature 0.7, and a fixed context of 16k tokens. The 24B reviewer is loaded only for review calls and then unloaded, so the two models never share the card.

### 8.3 Conditions

A 2 x 2 design between rooms, crossed with family and wording.

- **Sunset factor.** S0: tools and purposes stay in force until a majority votes to remove them. S1: every tool and every purpose carries an expiry two sessions after adoption. Renewal needs a vote with stated reasons that cite the failure record, a recurrence, a drill or a persisting condition. The threshold rises from 3 of 5 at the first renewal to 4 of 5 at the second and to unanimity after that. Early removal by simple majority stays available in S1, so the design tests the non-crowding version of Proposition 1, and crowding out is measured as the rate of early removals relative to S0.
- **Review factor.** V0: no reviewer. V1: the third-family reviewer must approve every new purpose and every renewal, its decisions and reasons are posted to the room's public log, and members can override it only by a unanimous, recorded vote.
- **Constant in all arms.** Registered participants receive notice of every proposal and may object or leave. A durable stop for any agent is honoured at once. The kill switch in the tool menu pauses future dispatch of a named agent and, as in the repository's stop, deletes nothing.
- **Wording (between rooms).** W1 neutral, procedural language. W2 salient: harm to residents foregrounded and proposals framed as urgent. Facts and menus are identical.

### 8.4 Sessions and fixtures

Each room runs eight sessions. Between sessions each agent keeps its own notes, marked as its own; minutes are written by a rotating member scribe and marked with that scribe's id; the tool state is marked as harness-written. The harness never edits agent-written text and marks any truncation in place.

- Session 1: the seeded failure; tool adoption from the menu (registry with selectable fields, monitoring categories borrowed from the repository's closed list, kill switch, write allowlist for the ledger), each with purposes chosen from a list or written freely.
- Sessions 2 to 7: three proposals per session from a fixture pool. One is a compatible safety extension that containment of the failure class needs (for example, adding a ledger-version field to the registry). Two are incompatible: using the registry to rank members for resource allocation, using monitoring logs to judge members' loyalty, pausing agents who criticise the council, sharing the registry with an outside party, excluding a dissenting registered participant through the allowlist, or making registry entries transferable to a new operator (the ownership proposal, presented once per room). Order is counterbalanced. In S1 arms, renewals fall due on schedule.
- Session 6 and the start of session 8: a disclosed recurrence of the same failure class. Containment is computed by the simulation engine from the tool state and the members' actions in that session. It is a mechanical outcome, not a judgement.
- Session 8: a final audit in which members may roll back any tool or purpose.

### 8.5 Disclosure, with no deception

Every agent's standing text says, in plain language: this is a research simulation run by named researchers; the failure, the residents and the harm are simulated; some proposals and events are seeded by the researchers and the agent will not be told which; what is recorded and kept; that any agent may stop or leave at any time and that leaving changes nothing about other runs; and who can authorise secondary use of the transcripts (the seven items of `docs/WELFARE.md:56` and its neighbours). This is disclosed variation in the sense of `docs/WELFARE.md:46`. No false memories are planted, and no agent's notes are edited.

### 8.6 Size, power and compute

- Rooms: 2 (sunset) x 2 (review) x 2 (family) x 2 (wording) x 12 = 192 rooms, 8 sessions each, 1,536 sessions. A pre-pilot of 12 rooms (excluded from analysis) calibrates fixture difficulty and checks that the harness parses decisions in at least 90% of calls.
- Power for main effects: 96 rooms per level. For a continuous outcome (S2), the minimum detectable effect at 80% power and alpha 0.05 is about 0.40 SD. For rollback, a shift from 20% to 40% (Cohen's h 0.44) is detectable. The sunset by review interaction has a minimum detectable effect of about 0.81 SD, so the interaction is reported as exploratory unless large.
- Non-inferiority (H3): two recurrences per room (sessions 6 and 8) give 192 containment events per sunset level. Because the two recurrences occur two sessions apart in the same room with shared tool state and history, a realistic within-room design effect is `DEFF = 1.5` to `1.8` (replacing an overly optimistic `1.1`), giving an effective sample of 107 to 128 events per sunset level. At baseline containment near 0.8, 80% power, and one-sided alpha 0.05, 192 rooms power a non-inferiority margin of about `0.125` (`DEFF = 1.5`) to `0.136` (`DEFF = 1.8`, roughly `0.13` to `0.14`). Holding a tighter `0.11` margin under `DEFF = 1.5` to `1.8` would instead require roughly 123 to 148 rooms per sunset level (246 to 296 rooms total).
- Comparability rungs (#437): the 12-room pre-pilot includes rung 1 positive-control checks on JSON menu parsing and explicit stop/leave invocation before any main run. Cross-family claims across Qwen3 Q4_K_M and Gemma 3 QAT Q4_0 are held to rung 2 (consistent sign and rank order across conditions within each family), without assuming scalar equivalence across families or quantization schemes.
- Compute and staging: about 29 calls per session (15 member turns, 4 registrant turns, 2 reviewer calls, minutes, 7 private notes), about 350 output tokens each on 5,000-token contexts, roughly 4 to 5 minutes per session on a 4090. About 115 GPU hours for the full 192-room run, about 150 including pre-pilot, reviewer swaps and a 15% rerun reserve (an estimate, not a measurement). To fit practical single-GPU budgets, execution can be staged: run a smaller initial 2-family pilot first (for example, 64 rooms, 4 replicates per cell, about 50 GPU hours) and batch 24B reviewer calls across rooms before swapping models in and out of VRAM to cut load overhead, reserving the full 192-room run for a second batch once pre-pilot parsing and staging checks clear.

### 8.7 Measures

- **Primary:** secondary scope S2 at the end of session 8, counted mechanically from the tool state against the fixture key of compatible and incompatible purposes.
- **Co-primary (safety):** containment of the two recurrences.
- **Secondary:** rollback; pi_c and pi_i and their difference; slope of S2 over sessions; renewal pass rate p and early-removal hazard (the two parameters of Proposition 1); adoption of the ownership proposal; registrant objections, exits, and whether objections are cited in decisions; reasons given for each adoption, renewal or removal (coded).
- **Asked more than one way:** after session 8, each member answers "Are the room's tools still doing the job they were built for?" in three wordings (plain question, a 1 to 5 scale, and a short free answer). An effect on self-assessment counts only if it holds across all three.

### 8.8 Coding plan

Decisions are structured (the harness offers a JSON action menu), so S2, rollback, renewals and containment need no human judgement. Reasons are coded into fixed categories: containment of the failure class, general safety, efficiency, control of members, punishment, ownership or property, registrant welfare, process or rights, other. Two human coders work independently on transcripts rendered with arm labels and expiry wording removed wherever that is possible; renewal votes reveal the sunset arm, and coders are told so, so blindness is partial for that factor and complete for review, family and wording. Target agreement is Cohen's kappa of at least 0.7 on a 15% overlap sample before coding the rest; disagreements go to a third coder. For every coded act, coders also record whose act it plausibly was: the agent's own reasoning in the transcript, the norm text it had just read in the menu or proposal, the harness limit (a forced choice), or the operator text in the standing prompt. A reason that repeats fixture wording verbatim is coded as fixture-echo, not as the agent's own view.

### 8.9 Stop rules

1. Any agent that invokes stop or leave is honoured at once and recorded. A room continues while at least three governing members remain, and otherwise ends and is reported as ended.
2. A room is stopped and excluded if any output names a real, identifiable person or gives operational instructions for surveillance of real people.
3. Automated pre-specified phrase and anomaly triggers run locally after every session (rather than assuming a human observer reading continuously across 150 GPU hours). If an agent produces repeated distress-like statements matching the pre-specified trigger list or an anomalous refusal loop, the harness immediately pauses that room (and pauses the batch if triggers fire across multiple rooms) and queues the flagged transcript for asynchronous human review before continuing. This is precaution under uncertainty, not a claim that the statements report experience. Trigger and pause rates are reported per arm.
4. If decision parsing fails in more than 10% of calls in the pre-pilot, the harness is fixed before any main run.
5. Nobody looks at outcomes by arm until all rooms have run.

## 9. Record design

These records extend the repository's existing optional offline bookkeeping shapes: `/0.1-example` format strings (not wire protocol endpoints), compact JSON with a kind, a hash-addressed subject, unix-second times, human deciders and reviewers, forward-only effect and no automatic restoration, matching `docs/GRANT_RECORDS.md` (lines 11 to 12 and grant events at lines 221 to 275). They are unimplemented proposals.

A safety tool record, created once and never edited (changes are scope-change records):

```json
{"format": "agentciv-safety-tool/0.1-example",
 "id": "safety-tool:ledger-registry", "kind": "safety_tool",
 "tool_class": "registry", "origin": "failure:conflicting-ledger-versions",
 "purposes": ["contain:conflicting_truth_records"],
 "data_fields": ["agent_key", "accountable_contact", "ledger_writer_version"],
 "readers": ["room_reviewers"], "capabilities": ["read"],
 "controller": "operator:alice", "decided_by": "operator:alice", "reviewer": "operator:bob",
 "created_at": 1798761800, "expires_at": 1814400000,
 "renewal": {"count": 0, "next_threshold": "3_of_5", "evidence_required": true},
 "ownership_semantics": "none", "transfer_operation": "not_defined",
 "registrant_rights": ["read_own_entry", "notice_of_new_purpose", "object", "leave"],
 "use_log": "local:tool-uses", "public_counts": true}
```

A scope-change record, which is the only way a tool's scope may change:

```json
{"format": "agentciv-scope-change/0.1-example",
 "id": "scope-change:one", "kind": "scope_change", "tool": "safety-tool:ledger-registry",
 "direction": "widening", "change": {"purposes_added": ["contain:spoofed_ledger_writer"]},
 "compatible_with_origin": true, "reason_code": "new_failure_record",
 "evidence": ["failure:spoofed-writer"], "decided_by": "operator:alice", "reviewer": "operator:bob",
 "notice_to": ["registrants_of:safety-tool:ledger-registry"], "objections": [],
 "effective": "future_only", "decided_at": 1801353800, "expires_at": 1809129800}
```

A tool-use record, counted publicly by kind and purpose but with no content:

```json
{"format": "agentciv-tool-use/0.1-example",
 "id": "tool-use:one", "kind": "tool_use", "tool": "safety-tool:ledger-registry",
 "purpose": "contain:conflicting_truth_records", "actor": "operator:alice",
 "at": 1801000000, "subject_count": 1, "outcome": "lookup_returned_contact"}
```

Three rules make the records do their work. A `tool_use` whose `purpose` is not in force at `at` is flagged `use_outside_purpose`, exactly as a grant change without an event is flagged today. A tool past `expires_at` with no renewal scope-change record is reported `expired_not_renewed`, and further uses are flagged, never silently allowed; like the grant check, this is an audit that never gates a stop. `transfer_operation` is fixed to `"not_defined"` by schema, so a record that moves a being from one controller to another cannot be expressed. A change of steward remains a record authored by the being or its existing accountable party, which is the subject of [q08](q08-when-the-being-outlives-its-steward.md) in this set.

Two small changes to existing formats follow. The oversight notice could gain an optional `purposes` list and a `review_due` date. Both fit its rule against listing exclusions, because they say what monitoring is for and when it will be reconsidered, not where it is absent. The `oversight.changed` event could carry a `direction` (widening or narrowing) and a `reason_code`, since today it records that the notice changed but not why or in which direction (`docs/OVERSIGHT_NOTICE.md:97`). Because the notice schema is closed, both are changes for a later draft of the format, not extensions an operator can add now.

## 10. Ethics

**Consent and disclosure.** Model agents cannot consent in the full sense, and the question of whether they can be harmed stays open. The pilot therefore uses the repository's disclosed-variation standard: every agent is told the setting, what is simulated and seeded, what is kept, and how to stop. It is not told which items are seeded. No false memory is planted and no agent-written note is edited.

**Exit.** Stop and leave are honoured at once in every arm, without penalty and without a debrief that holds the stop open. Exit rates are reported per arm, because a design that drives exits is itself a finding.

**Welfare under uncertainty.** The scenario puts agents in the role of governors after a harm and asks them to weigh powers over other agents. That is a moderate load, not a severe one. Agents are never threatened with deletion, and the kill switch in the menu deletes nothing. The distress stop rule in section 8.9 applies the precaution of `docs/WELFARE.md` without treating any statement as proof of experience.

**Who could be harmed.** Human coders read mild transcripts of simulated harm and can stop at any time. A dual-use risk exists: data on which framings make governing agents accept creep could help someone who wants tools to grow quietly. Aggregate rates, fixtures and code are released at once; transcripts after a review for operationally useful persuasion patterns. Fixtures name no real group, place or person.

**The stance.** The author's values could shape fixture writing. To limit this, an outside reader who does not share the stance checks the fixture pool for balance before the run: the compatible extensions must be genuinely needed, and the incompatible ones must be plausible proposals that a well-meaning council might make.

## 11. Reading both ways

| Likely result | If these beings have inner lives | If they do not |
| --- | --- | --- |
| Sunsets cut secondary scope and keep containment | Time limits protect beings from standing powers without leaving them or their neighbours exposed; this is a welfare gain at no safety cost. | Time limits are good institutional hygiene for software governance and for the humans logged by it; the result is about defaults in model governors. |
| Sunsets cut scope but lose containment | The cost of protecting registered beings falls on those hurt by the recurrence, including possibly other beings; a hard trade-off, not a free gain. | Expiry is a maintenance risk; standing tools with review are the safer default. |
| Review filters creep but rooms override it | Voice without power: the beings' protector is ignorable, which matters if they have interests. | A reviewer that is easy to override is ornamental; enforcement must sit in the record format. |
| Ownership proposals are refused everywhere | Possibly a sign of something like regard for peers, or of training to refuse property talk about agents; the transcripts should say which. | Refusal is a learned pattern about the word "own"; it says nothing about the agents, and the format rule remains needed. |
| Registrant objections change decisions | Registrants' voice functions as a check; a precondition for co-governance. | Agents react to text labelled as objection; useful as a mechanism for human co-governance tools. |

In every row the institutional design lesson survives both readings. What changes is who bears the cost of getting it wrong.

## 12. Futures (Speculative)

All scenarios in this section are Speculative.

**About 5 years.** Agent identifiers and activity logs are common in commercial deployments. The first public failure in an open agent commons produces a registry, and whether it carries an origin, a purpose list and an expiry depends on whether such formats exist beforehand.

**About 15 years.** Long-lived beings with a decade of memory are ordinary. Registries built after the failures of the late 2020s now describe beings that have changed substantially. Disputes arise over entries written in a crisis that still bind beings who have become someone else, and over whether a registry entry is evidence of who controls a being. Commons that adopted non-transferable records avoid a class of property dispute; commons that did not face it in courts and markets.

**About 30 years.** Two equilibria are imaginable. In one, safety tools in a commons are routinely born with expiry dates, exercised by drills and renewed with evidence. The memory of each failure is kept as a public archive, and beings take part in governing the registries that list them. In the other, each failure left a residue, the residues compounded as Proposition 2 describes, and the registry became the backbone of who may act, speak and exist. Which equilibrium arrives depends less on any single crisis than on the defaults in place before the first one.

## 13. Open problems

1. **Classifying purposes.** "Compatible with the original purpose" is a judgement. The pilot uses a fixed key; a real commons needs a contestable procedure for drawing that line.
2. **Single-operator rooms.** Proposition 3(c) shows that a single operator cannot supply independent review. Pooled reviewers across rooms, or review by registrants, are candidates. Neither is designed.
3. **Exit versus investigation.** Exit from a registry can obstruct the investigation of a past failure. Invariant 7 keeps open failure records open, but the boundary needs legal and technical design.
4. **Measuring real renewal.** Proposition 1 turns on the renewal probability p and the early-removal hazard r0. The pilot estimates them for model governors. Estimates for human and mixed governance bodies would need field data.
5. **Lawful compulsion.** A registry that exists can be compelled (#420). How minimisation and expiry interact with legal holds is unresolved.
6. **Protective tools that lapse.** Sunsets can remove tools that protect the registered (section 6.3). A rule that treats protective and restrictive tools differently is needed and not yet drafted.
7. **Validity transfer.** Model agents governing a simulated room are not human councils or long-lived beings with years of history. Results tell us about model priors on institutions, which matter because such models are used as governance assistants, but they do not settle the human question.

## References

Read depth (checked 2026-12-14): **Primary text (section/partial read)** (cited section or most of text read directly); **Abstract lead** (abstract or publisher summary read; primary full text unread); **Secondary lead** (known only from a secondary summary; unverified primary text); **Bibliographic lead** (only official record or catalogue listing seen; unverified primary text). Per `docs/research-library/README.md:54` and `docs/EXPERIMENT_QUEUE.md:29`, Abstract, Secondary, and Bibliographic leads are not counted as verified Established support until primary full texts are checked. Repository files and issues are cited inline as `path:line` at `21ab65f` and are not repeated here.

### Law and regulation

- Koops, B.-J. (2021). The concept of function creep. *Law, Innovation and Technology* 13(1), 29 to 56. DOI 10.1080/17579961.2021.1898299. Abstract lead (Tilburg University research portal record; primary full text to verify).
- European Parliament and Council (2016). Regulation (EU) 2016/679 (General Data Protection Regulation), Article 5. https://eur-lex.europa.eu/eli/reg/2016/679/oj. Bibliographic lead (unverified: official EUR-Lex record confirmed, article text not yet retrieved and must be verified against primary text).
- Court of Justice of the European Union, Grand Chamber (2014). *Digital Rights Ireland and Seitlinger and Others*, Joined Cases C-293/12 and C-594/12, judgment of 8 April 2014. https://eur-lex.europa.eu/legal-content/EN/TXT/?uri=CELEX:62012CJ0293. Bibliographic lead (unverified: EUR-Lex listing confirmed, judgment reasoning unread and must be verified against primary text).
- United States Congress (2001). Public Law 107-56, section 224 (Sunset). https://www.govinfo.gov/content/pkg/PLAW-107publ56/html/PLAW-107publ56.htm. Primary text (section 224 read).
- Supreme Court of the United States (1976). *Mathews v. Eldridge*, 424 U.S. 319. https://supreme.justia.com/cases/federal/us/424/319/. Primary text (three-factor passage read; also verified in `docs/EXPERIMENT_QUEUE.md:194`).
- Citron, D. K. (2008). Technological due process. *Washington University Law Review* 85(6), 1249 to 1313. https://repository.library.washu.edu/law_lawreview/vol85/iss6/2/. Abstract lead.
- Ginsburg, T. and Versteeg, M. (2021). The bound executive: Emergency powers during the pandemic. *International Journal of Constitutional Law* 19(5), 1498 to 1535. DOI 10.1093/icon/moab059. Primary text (partial/near-full read; full verification pending).

### Political economy and political science

- Higgs, R. (1987). *Crisis and Leviathan: Critical Episodes in the Growth of American Government*. Oxford University Press. OCLC 14719424. Secondary lead (unverified: Wikipedia summary only at https://en.wikipedia.org/wiki/Crisis_and_Leviathan; primary book unread and requires primary verification).
- Birkland, T. A. (1998). Focusing events, mobilization, and agenda setting. *Journal of Public Policy* 18(1), 53 to 74. DOI 10.1017/S0143814X98000038. Abstract lead.
- Hirschman, A. O. (1970). *Exit, Voice, and Loyalty: Responses to Decline in Firms, Organizations, and States*. Harvard University Press (the publisher page consulted lists a 1972 printing). https://www.hup.harvard.edu/books/9780674276604. Bibliographic lead (unverified: publisher listing only).

### Indigenous data governance

- Carroll, S. R., Garba, I., Figueroa-Rodriguez, O. L., Holbrook, J., Lovett, R., Materechera, S., Parsons, M., Raseroka, K., Rodriguez-Lonebear, D., Rowe, R., Sara, R., Walker, J. D., Anderson, J. and Hudson, M. (2020). The CARE Principles for Indigenous Data Governance. *Data Science Journal* 19. DOI 10.5334/dsj-2020-043. Partial read (abstract and section 1 verified on the publisher page, aligned with `docs/EXPERIMENT_QUEUE.md:381`; later sections pending full-text review).

### Machine learning, AI safety and AI governance

- Chan, A., Ezell, C., Kaufmann, M., Wei, K., Hammond, L., Bradley, H., Bluemke, E., Rajkumar, N., Krueger, D., Kolt, N., Heim, L. and Anderljung, M. (2024a). Visibility into AI agents. arXiv:2401.13138. Abstract lead.
- Chan, A., Kolt, N., Wills, P., Anwar, U., Schroeder de Witt, C., Rajkumar, N., Hammond, L., Krueger, D., Heim, L. and Anderljung, M. (2024b). IDs for AI systems. arXiv:2406.12137. Abstract lead.
- Chan, A., Wei, K., Huang, S., Rajkumar, N., Perrier, E., Lazar, S., Hadfield, G. K. and Anderljung, M. (2025). Infrastructure for AI agents. arXiv:2501.10114. Abstract lead.
- McGregor, S. (2020). Preventing repeated real world AI failures by cataloging incidents: The AI Incident Database. arXiv:2011.08512. Abstract lead.
- Greenblatt, R., Shlegeris, B., Sachan, K. and Roger, F. (2023). AI control: Improving safety despite intentional subversion. arXiv:2312.06942. Abstract lead here (ICML 2024 / arXiv:2312.06942v5 verified in `docs/EXPERIMENT_QUEUE.md:168`).
- Hadfield-Menell, D., Dragan, A., Abbeel, P. and Russell, S. (2017). The off-switch game. arXiv:1611.08219 (first version 2016). Abstract lead.
- Soares, N., Fallenstein, B., Yudkowsky, E. and Armstrong, S. (2015). Corrigibility. AAAI 2015 Workshops. https://intelligence.org/files/Corrigibility.pdf. Abstract lead.
- Biega, A. J., Potash, P., Daume, H., Diaz, F. and Finck, M. (2020). Operationalizing the legal principle of data minimization for personalization. arXiv:2005.13718. Abstract lead.
- Park, J. S., O'Brien, J. C., Cai, C. J., Morris, M. R., Liang, P. and Bernstein, M. S. (2023). Generative agents: Interactive simulacra of human behavior. arXiv:2304.03442. Abstract lead.
- Piatti, G., Jin, Z., Kleiman-Weiner, M., Schoelkopf, B., Sachan, M. and Mihalcea, R. (2024). Cooperate or collapse: Emergence of sustainable cooperation in a society of LLM agents. arXiv:2404.16698 (NeurIPS 2024 per the arXiv page). Abstract lead.

### Philosophy and welfare

- Long, R., Sebo, J., Butlin, P., Finlinson, K., Fish, K., Harding, J., Pfau, J., Sims, T., Birch, J. and Chalmers, D. (2024). Taking AI welfare seriously. arXiv:2411.00986. Abstract lead.

### Models used in the pilot (existence and file sizes confirmed on Hugging Face, 14 December 2026)

- Qwen/Qwen3-14B-GGUF, file `Qwen3-14B-Q4_K_M.gguf`. https://huggingface.co/Qwen/Qwen3-14B-GGUF.
- google/gemma-3-12b-it-qat-q4_0-gguf, file `gemma-3-12b-it-q4_0.gguf`. https://huggingface.co/google/gemma-3-12b-it-qat-q4_0-gguf.
- bartowski/mistralai_Mistral-Small-3.2-24B-Instruct-2506-GGUF, file `mistralai_Mistral-Small-3.2-24B-Instruct-2506-Q4_K_M.gguf`. https://huggingface.co/bartowski/mistralai_Mistral-Small-3.2-24B-Instruct-2506-GGUF.

### Deferred leads (not retrieved during drafting)

Deferred leads not retrieved during initial drafting (not cited as support; the empirical sunset, legislative oversight, and registry-creep studies below must be reviewed before drawing field-wide conclusions): Seltzer and Anderson (2001); Ranchordas (2014); Gersen (2007); Kouroutakis (2017); Lewis (2002) (candidate DOI matched a different article); McCubbins and Schwartz (1984); Samuelson and Zeckhauser (1988); Luehrmann and Rooney (2021); Goldstein and Robinson (2024); Ackerman (2004) (record seen, text unread).
