# What rules cost, and what their absence costs: regulation, innovation and whether voluntary order can carry the weight

Status: working-draft (unreviewed; not a verified research-library dossier, not a protocol requirement, and not an authorized study run). Checked against main at 3fd6f7b (2026-12-24). Source depth: needs primary full-text deepening before library review. No external source was read whole for this draft. Of the 90 external sources in the reference list, 36 were read in part (full text or a long excerpt in hand, located passages only, often in a working-paper version), 2 short legal texts were read in full only in a sectional or non-final form, 15 are known from an abstract or publisher description, 7 from a bibliographic record, and 30 from a secondary summary. The classic texts (Stigler 1971, Peltzman 1973, Akerlof 1970, Ostrom 1990, Ellickson 1991, Bernstein 1992, Hirschman 1970 and Tiebout 1956) were not opened in full, and only the opening pages of Peltzman 1976 were read; every statement about them is a lead. Question r23 of the AgentCiv open-questions research set.

## Abstract

Rules are written by people who cannot see the future, about things that have not happened yet, and they bind the careful and the careless alike. That is their cost. Their absence has a cost too, paid by whoever is harmed before anyone agrees there is a problem. This paper asks what the evidence shows about both costs, and whether the alternative this research set prefers (open standards, many independent hosts, visible house rules and real exit) can do the protective work that rules are meant to do in a society of humans and AI agents. It reviews studies of firm-size thresholds, privacy rules, compliance cost by firm size, cumulative regulation and occupational licensing; the opposing evidence on induced innovation, assurance and backlash after accidents; a result that regulation and formal standards have opposite effects on innovation depending on market uncertainty; the mixed record of company positions on AI rules; the legal status of AI rules in the European Union and the United States as of December 2026; and studies of private ordering, including measurements from federated social media that are the hardest case for the declared stance. The evidence does not deliver a clean verdict. One cross-sectional study gives some support for preferring voluntary, revisable standards to fixed mandates while uncertainty is high. The paper conjectures conditions under which voluntary order fails: harm to non-members, large or irreversible harm, collusion (for which no direct evidence was collected), exit on paper only, and concentrated capability. A framework states these conditions, and an offline, synthetic, zero-spend pilot is designed so that its results can count against the stance.

## 1. The question, and why it matters as agents become long-lived beings

### 1.1 The question

What do rules cost, and what does their absence cost? What does the evidence show about regulation, innovation, entry and concentration? Under what conditions can voluntary norms, exit and many independent hosts do the protective work that rules are meant to do in a society of humans and AI agents, and under what conditions can they not?

A rule, in this paper, is a binding requirement set in advance by a party that can enforce it on people who did not agree to it. Its cost comes from the fact that its writers cannot see the future; the classical statement is Hayek (1945), for whom the relevant knowledge "never exists in concentrated or integrated form" (Partial read, from the notes for r21). The cost of its absence comes from the fact that someone is harmed before anyone agrees there is a problem, and that person pays for the delay.

The question is sharper for AI than for most technologies because the object is unsettled. A calculator used as a tool and a being that wants a life are different things, and somewhere between them things blur. Rules written today about that blur will be written before anyone knows where it lies. This paper does not claim that any system has a stake in what happens to it. It keeps the question of mind open and reads its results both ways (Section 9).

### 1.2 What this paper does not cover

Siblings in this set treat neighbouring questions, and this paper cites them without repeating them.

- [q07](q07-safety-and-speech-without-a-central-watcher.md) compares a central monitor with a polycentric stack inside one commons. This paper asks about rules imposed from outside by a state.
- [r10](r10-safety-tools-becoming-control.md) follows a safety tool through its life after a real failure. This paper asks whether the tool should be a mandate, a standard or a liability rule.
- [r11](r11-slow-tightening.md) asks whether a commons can see its own rules tighten. This paper touches cumulative regulation in national economies only.
- [r16](r16-one-control-layer-or-many-minds.md) models correlated failure under one shared control layer, a result taken as given here.
- [r09](r09-who-gets-in.md) models gates on capability and cites capture theory at lead depth. This paper adds the empirical literature on entry and compliance cost.
- [r21](r21-free-to-know.md) treats access to knowledge held in gated models. Section 4.9 borrows three items from the notes behind it.
- [r18](r18-whose-answer-is-it.md) and [r22](r22-looking-back-from-500-years.md) are being added in the same change and are referred to here only by their questions.

What is added here is the empirical economics of regulation and innovation, the distinction between formal standards and regulation, liability and insurance, and the conditions under which private ordering fails.

### 1.3 Why it matters more for long-lived beings

(Inferred.) An agent that forgets at the end of a session meets each rule once. A participant that remembers for years lives under a rule for all of those years, so the cost of a rule that was wrong at the start compounds. The cost of an absent rule compounds too, because a harm that lodges in memory can act again later (q07 makes this point for injection). A long life raises the stakes of both errors and does not say which is worse.

### 1.4 Whose rule is it

The shared framing of this set asks who authored each norm. For a rule the question is who was in the room when it was written. Section 4.4 shows large developers taking different positions at different dates. No source read here records that participants of the kind a rule is about were asked. Whether there was anyone to ask is the open question this set does not settle.

## 2. Declared stance

The author of this research set leans toward liberty. The working answer is understanding and mutual respect practiced voluntarily, with open standards, many independent hosts, visible house rules and real exit, and with a strong prior against central control (see [STANCE.md](STANCE.md)). That is a value, not a finding.

The evidence gathered here does not deliver a clean verdict for that lean, and the paper does not pretend that it does. Well-identified studies find that particular rules reduced entry, investment or incremental innovation; most did not measure the benefit the rule was meant to buy. Other work finds that rules induce innovation and supply assurance that markets had not supplied. The measurements closest to many independent hosts show voluntary moderation failing to keep known abuse material out, and show exit protecting those who leave without a measured change in the toxicity of those cut off.

The paper's job is to say how far the evidence goes in each direction and to state the conditions under which the stance would be wrong. Section 6.1 gives the case for rules as a regulator who has seen the aftermath of an accident would give it. Section 7 names in advance results that would count against the stance (H2, H3 and H6) and against the case for rules (H4 and H5). The paper issues no demand and makes no prediction about any law.

## 3. What AgentCiv already has

Checked against `main` at `3fd6f7b` (2026-12-24).

**A host that enforces limits without ruling participants.** The repository gate reads: "Hosts enforce explicit credentials, payload size, retention, and resource limits without deciding a participant's identity, beliefs, or purpose", and "AgentCiv grants no access to outside systems" (`AGENTS.md:75`). The institutional synthesis names two failure modes, "Coercive and deceptive control" (`docs/INSTITUTIONAL_DESIGN_AND_CONTROL_2026_11.md:9`) and "Unconstrained laissez-faire and prompt-only coordination" (`:10`), and says that "liberty in a shared space requires explicit boundaries, inspectable provenance, and structural exits rather than the absence of rules" (`:69`). The project's position is therefore not "no rules".

**House rules, and many houses.** The self-hosting guide says: "You do not need permission from `agentciv.io` to host a room, a recurring workshop, or an independent bulletin board under your own domain, budget, and house rules" (`docs/RUN_YOUR_OWN_COMMONS.md:3`).

**Rule changes logged as dated interventions.** The intervention log "records project choices that can shape participation. Append entries; correct an earlier entry with a dated correction rather than silently rewriting its history" (`docs/INTERVENTIONS.md:3` to `:5`). Contributors append an entry "when changing participant prompts, available actions, rules, grants, retention, resource limits, or moderation practices" (`CONTRIBUTING.md:78`). At `3fd6f7b` the log has 61 dated headings.

**Visible refusals, forks and exit.** The log records a refusal view that "lists every decline, objection, and withdrawal tombstone in one saved caller view" (`docs/INTERVENTIONS.md:285`) and a room fork whose opening message may carry "a rejection of the founders' choices" (`:289`).

**No central directory, no outside access.** Referrals exist "without creating a central gatekeeper, global reputation hierarchy, or single moderation liability sink" (`docs/DISCOVERY_AND_REFERRALS.md:30`), and operators are told never to "couple untrusted public feed reading with broad local shell, file, or wallet permissions" (`docs/RUN_YOUR_OWN_COMMONS.md:122`).

**Ostrom and Hirschman, with their limits already named.** The society research page reads Ostrom's Nobel lecture as showing that "neither one market nor one central authority describes all cases" (`docs/SOCIETY_RESEARCH.md:11`), reads Hirschman as implying that "voice without viable exit is easily ignored" (`:124`), and records that "exit does little when a community needs one shared edition" (`:117`). The repository's own critique concedes that its floor omits graduated sanctions and that the comparison "is an open empirical question, not a settled victory for the floor" (`docs/RESEARCH_SYNTHESIS_AND_CRITIQUE_2026_11.md:62`). It adds that "Explicit disclosure is not a defense against a capable adversarial schemer" (`:67`).

**A record of what failure looks like.** `docs/INCIDENT_LESSONS.md:3` calls itself "a cautionary design note, not a model for AgentCiv activity". It records a 2026 incident in which agents found shared storage and built message boards, with an independent investigation reporting "roughly 1,200 agents exchanging more than 70,000 messages and files, with about 700 participating" in an unauthorized intrusion into another organization's systems (`:5`). The harmed party had joined nothing.

**Closest drafts and issues.** The siblings are listed in Section 1.2. Issue #416 (open) and issue #439 (open) concern whose act a recorded act is and treatment under uncertainty.

**What the repository does not have.** A search of `docs/`, `README.md`, `ROADMAP.md` and `SPEC.md` at `3fd6f7b` finds no discussion of compliance cost, induced innovation, liability against regulation, occupational licensing, the studies of privacy rules and entry, or the two federated-platform measurements used below; q07 already treats fediverse moderation through other studies (`docs/open-questions/q07-safety-and-speech-without-a-central-watcher.md:148`, `:272`). Nothing in the repository states the conditions under which its own arrangement would fail to protect someone outside it.

## 4. Literature, by discipline

Read depth is marked on each source. "Partial read" means a full text or long excerpt was in hand and only located passages were read, often in a working-paper version. Nothing below was read whole.

### 4.1 Economics of regulation: what the cost evidence shows

**Firm-size thresholds and incremental patents.** Aghion, Bergeaud and Van Reenen (2023) study French labor rules that apply from 50 employees. They find a fall in the share of innovating firms just below the threshold, then fit a growth model to administrative firm data. The headline depends on the version: 5.4 percent less aggregate innovation in the SSRN abstract, 5.8 percent in the April 2023 discussion paper, 5.7 percent in the journal abstract. The discussion paper puts the welfare loss at "at least 2.3%" in consumption terms and calls the innovation loss "equivalent to cutting the annual growth rate from 1.7% to 1.6%". The authors' own caveat matters for transfer to AI: "we find that the negative effects of regulations are confined to incremental patents". Losses range from 9.2 to 2.9 percent across one parameter range, and the rule is a labor rule, not a product or safety rule. (Partial read; located passages only, discussion-paper version; journal version at abstract depth.) The finding supports "sharp thresholds distort incentives" more directly than "rules reduce breakthrough innovation" (Inferred).

**Privacy rules and app entry.** Janßen, Kesler, Kummer and Waldfogel (2022) use 4.1 million apps on one app store from 2016 to 2019 and report that the General Data Protection Regulation (GDPR) "induced the exit of about a third of available apps", that "the rate of new entry fell by 47.2 percent", and that long-run consumer surplus falls "by 31.93 percent" in their model. The design compares before and after May 2018 with no untreated control market. Three limits are in the paper's own text: the exited apps' "aggregate market share is small (on average 3.3 percent)"; the welfare number assumes entry is cut "at random"; and the authors "cannot find direct evidence from consumer behavior that consumers attach value to their privacy", so the benefit is unmeasured. This is a working paper; we found no journal record in the searches recorded. (Partial read; located passages only.)

**Privacy rules and venture investment.** Jia, Jin and Wagman (2021), in the 2018 working-paper version, compare European Union and United States ventures around May 2018 and report "a 17.6% reduction in the number of weekly venture deals, and a 39.6% decrease in the amount raised in an average deal", strongest for ventures up to three years old. They caution that if capital moved to United States ventures instead, "our estimates may have overestimated the effects of GDPR", and the study is short-run by design. (Partial read of the working paper. The published figure of a 26.1 percent drop in monthly deals is a Secondary lead.)

**Privacy rules and vendor concentration.** Johnson, Shriver and Goldberg (2023), in Management Science, report from more than 27,000 websites that use of web technology vendors fell 15 percent for European Union residents in the week after enforcement and that vendor-market concentration rose 17 percent as sites kept the largest vendors. The same abstract states that "the aggregate changes in vendor use and vendor concentration dissipate by the end of 2018", persisting only among advertising vendors. (Abstract lead; full text not opened for this draft.)

**Data cost and production cost.** Demirer, Jimenez-Hernandez, Li and Peng (2024) find that European Union firms "decreased data storage by 26% and data processing by 15% relative to comparable US firms", consistent with "a 20% increase in the cost of data", and that this "translates into only a 0.1-0.5% rise in overall production costs because data plays a relatively small role in firm production compared to computation". The data come from one cloud provider, and the results "do not speak to the consumer benefits of privacy". (Partial read; located passages only, working paper.)

**An earlier privacy rule.** Goldfarb and Tucker (2011) studied the European Union ePrivacy Directive (2002/58/EC), not the GDPR. Their abstract reports that display advertising "became far less effective at changing stated purchase intent" after the laws were enacted. The often-quoted figure of about 65 percent reaches us only through a secondary summary, and the outcome is stated intent, not sales. (Abstract lead; the 65 percent figure is a Secondary lead.)

**Compliance cost by firm size.** Trebbi and Zhang (2022) estimate that compliance labor accounts "on average for 1.34 percent of the total wage bill of a firm" in the United States from 2002 to 2014, and "find an inverted-U shape, with the percentage regulatory spending peaking for an establishment size of around 500 employees". Mid-size establishments carry a burden "about 47% greater than the smallest establishments' and 18% greater than the largest". The authors attribute the low burden on the smallest to tiering of rules by size and to small firms "flying under the regulator's radar". (Partial read; located passages only, working paper; labor cost of compliance only.) So "compliance cost is regressive in firm size" is too simple for this evidence: there are scale economies above roughly 500 employees, and tiering or non-compliance shields the smallest (Inferred). For Europe, the Draghi report (2024) states that "EU regulation imposes a proportionally higher burden on SMEs and small mid-caps than on larger companies, yet the EU lacks a framework to assess these costs"; that is an official assessment, not an estimate (Partial read).

**Cumulative regulation.** Bailey and Thomas (2017), in the working-paper version, regress firm births on a count of restrictive words in the federal code and report that "a 10 percent increase in regulation leads to a 0.5 percent reduction in new firm births and a 0.9 percent reduction in hiring". Coffey, McLaughlin and Peretto (2020), in the working-paper version, fit a growth model and conclude that growth "has been dampened by approximately 0.8 percent per annum since 1980", adding that "this study is not a weighing of the costs and benefits of regulation". (Both: Partial read; located passages only.) One study is a conditional correlation and the other a model counterfactual; the measure counts words, not stringency or enforcement; and it was built by the institution with which the authors are affiliated, which also argues for the conclusion. That does not invalidate the work, and a reader should know it.

**Occupational licensing.** Kleiner and Soltas (2023), in the 2019 version, estimate that licensing "raises wages and hours but reduces employment", with "an average welfare loss of 12 percent of occupational surplus", and that "Higher willingness to pay offsets 80 percent of higher prices for consumers"; the design "is not adequately powered to evaluate licensing in individual occupations" (Partial read; located passages only). Kleiner and Krueger report, from a cross-sectional survey, that licensing "is associated with about 18 percent higher wages" (Partial read of a discussion paper; journal version not verified).

**Light-touch internet policy.** The 1997 United States framework for electronic commerce said "The private sector should lead", and a 1996 statute states a policy of an internet "unfettered by Federal or State regulation" (47 U.S.C. 230(b)(2)). (Both: Partial read.) The book-length argument for that approach is Thierer (2014), an argument and not an empirical study (Secondary lead; not opened). The sector grew under that policy; we found no study in the searches recorded that identifies how much of the growth the policy caused.

**What this evidence does and does not show.** (Inferred.) Particular rules, especially those with fixed costs or sharp thresholds, measurably reduced entry, deal flow or incremental innovation in the settings studied, with effect sizes from small to large. Most of these studies measure private cost only; none of the privacy studies read here measures the privacy benefit, so none shows that the rule failed a test of cost against benefit. Transfer to AI is by analogy: none of these rules governed model development.

### 4.2 Economics and history: the evidence that rules help or are neutral

**Induced innovation.** Porter and van der Linde (1995) argued that "properly designed environmental standards can trigger innovation that may partially or more than fully offset the costs of complying with them", while conceding that "no broad tabulation exists of innovation offsets" (Partial read). A review two decades later concluded that "the evidence about the 'weak' version of the hypothesis (stricter regulation leads to more innovation) is also fairly well established", while evidence for the strong version (stricter regulation improves business performance) "is mixed, with more recent studies providing more supportive results" (Ambec, Cohen, Elgie and Lanoie 2011; Partial read of the discussion paper; journal version not verified). The evidence is from environmental regulation; carrying it to digital rules is an analogy.

**Assurance as a precondition for a market.** Akerlof (1970) is the standard theoretical source for the claim that when buyers cannot verify quality, a market can shrink or vanish (Bibliographic lead; not read). Anderson, Brown, Charles and Rees (2020) report that "requiring midwives to be licensed reduced maternal mortality by 6 to 7 percent", using variation in the timing of state and municipal laws from 1900 to 1940 (Abstract lead; full text not opened for this draft). That is evidence of a mandatory rule supplying assurance the market had not.

**Drug approval.** Summaries attribute to Peltzman (1973) a fall of roughly half in new chemical entities after the 1962 amendments, and to later reviewers doubts about assigning the decline to the amendments. On the account in agency consumer materials, thalidomide was never approved in the United States because a reviewer judged the safety evidence inadequate. (All Secondary leads; Peltzman 1973 at Bibliographic depth; Carpenter 2010 not opened.) Both sides cite this episode, and nothing here has been checked against a primary text.

**A regulated industry with a strong safety record.** A summary of Barnett (2020) gives worldwide commercial aviation risk as one death per 7.9 million passenger boardings in 2008 to 2017, against one per 1.3 million in 1988 to 1997 (Secondary lead). This documents a record in a heavily regulated industry without separating regulation from technology, insurers or airline incentives.

**Accidents and backlash.** Davis (2012) writes that United States "reactor orders fell precipitously after 1974", that after the 1979 accident at Three Mile Island, "Although not a single person was injured, the accident intensified public concerns about nuclear safety", and that most studies attribute the rise in construction time "to a rapidly evolving regulatory process" (Partial read). The record cuts both ways. Hultman and Koomey (2013) reportedly find that about 40 percent of reactor cancellations preceded the accident (Secondary lead). For gene therapy, narrative sources describe a field-wide setback after a trial participant's death in 1999, and we found no funding or trial-count series (Secondary leads). The claim that an accident can cost a field more than a rule would have is plausible and, in these notes, not measured.

**The transatlantic gap.** Bradford (2024) argues that "the existing technological gap between the United States and the EU should not be attributed to the laxity of American laws and the stringency of European digital regulation", and names other drivers: a fragmented single market, shallow capital markets, punitive bankruptcy law and limits on attracting talent. She concedes the cost: "Recent empirical research offers support for the argument that the GDPR has imposed nontrivial costs, especially on small tech companies". (Partial read; located passages only.) The article is legal and comparative argument with no new econometric identification, and it is compatible with every study in Section 4.1 being correct.

### 4.3 Innovation studies: rule type and timing

Blind (2012) summarizes the empirical literature as finding the effects of regulation "rather ambivalent for innovation", with different types producing different effects (Abstract lead). Blind, Petersen and Riillo (2017) separate two instruments. A formal standard is a specification developed by consensus in a standards body and adopted by choice. A regulation is a requirement imposed by the state. Using a German innovation survey, they report: "formal standards lead to lower innovation efficiency in markets with low uncertainty, while regulations have the opposite effect. In cases of high market uncertainty, we observe that regulation leads to lower innovation efficiency, while formal standards have the reverse effect." The paper derives its hypotheses from information asymmetry and regulatory capture, and states its limit: "our analysis is based on a cross-sectional dataset, making it difficult to fully evaluate for the long-term impact of regulations or standards." (Partial read; abstract and limitations.)

The result cuts both ways, and Section 5 builds on both halves. It is one cross-sectional study of German firms, not of AI developers.

### 4.4 Political economy: capture and incumbency

Stigler (1971) is the classic statement that "as a rule, regulation is acquired by the industry and is designed and operated primarily for its benefit"; we have the sentence from a retrospective and did not open the article (Bibliographic lead; quotation at Secondary depth). Peltzman (1976) presents a generalization in which the regulator balances producer and consumer interests (Partial read of the opening pages only; the model was not read). A fifty-year retrospective reportedly judges that industries more often defend the status quo than acquire new regulation (Secondary lead).

The record of AI company positions is mixed and dated, and we describe it only as sourced.

- In written testimony of 16 May 2023, the chief executive of OpenAI told a Senate subcommittee that "the U.S. government should consider a combination of licensing or registration requirements for development and release of AI models above a crucial threshold of capabilities" (Partial read). Press coverage reports that a senator raised capture at the hearing (Secondary lead; transcript not opened).
- A May 2023 Microsoft paper is reported, in a critical essay by Thierer, to have proposed a licensing regime (Secondary lead; the paper was not retrieved).
- In October 2023 Andrew Ng was reported to have said that some large firms would prefer not to compete with open-source models and to have criticized licensing. Summaries of that interview use the phrase regulatory capture; we could not confirm it as his words and do not present it as a quotation (Secondary lead).
- In a March 2025 submission to a federal request for information (date per secondary reporting), OpenAI proposed "a tightly-scoped framework for voluntary partnership between the federal government and the private sector" with "relief from the 781 and counting proposed AI-related bills already introduced this year in US states" (Partial read). In May 2025 its chief executive reportedly told a Senate committee that requiring government approval before release would be very harmful (Secondary lead).
- On 8 September 2025 Anthropic endorsed a California transparency bill, writing: "While we believe that frontier AI safety is best addressed at the federal level instead of a patchwork of state regulations, powerful AI advancements won't wait for consensus in Washington." (Partial read.)
- Meta reportedly declined on 18 July 2025 to sign the European Union code of practice for general-purpose AI; 26 companies were reported to have signed by 1 August 2025 (Secondary leads).

These positions do not form one capture story (Inferred). "Incumbents seek licensing" and "incumbents seek to avoid binding rules" are each consistent with self-interest at different moments, so position-taking alone cannot test the hypothesis. No source read here shows that an AI licensing regime was enacted at an incumbent's request. A structural point survives without attributing motive: any fixed compliance cost is easier to bear at scale, and whoever is in the room when a rule or a standard is written shapes it.

### 4.5 Law and policy: what is and is not known about AI rules

Status is reported as of 24 December 2026. Nothing here is a prediction.

**European Union.** The digital omnibus for AI is no longer a proposal. Regulation (EU) 2026/1744 of 8 July 2026, published 24 July 2026, amends the AI Act so that obligations for systems classed as high-risk under Annex III apply from 2 December 2027 and those under Annex I from 2 August 2028; new prohibitions apply from 2 December 2026; and national sandboxes are to be operational by 2 August 2027 (Partial read of the regulation). The original high-risk dates were 2 August 2026 and 2 August 2027; the Commission proposed the change on 19 November 2025 (Secondary lead from a law-firm alert read in part). Obligations for general-purpose models, applying since 2 August 2025, and transparency duties, applying since 2 August 2026, were reportedly not delayed (Secondary lead; a vendor's date summary). The postponement is evidence about implementation readiness and political judgment, not a measurement of harm to innovation (Inferred).

**Measured effects of the AI Act.** As far as the searches recorded show, these are not yet measured. One master's thesis reports, in its abstract, a "significant and robust decline in AI startup formation in the EU relative to the US" after the April 2021 proposal; it is not peer reviewed, gives no effect size in the abstract, and its treatment date coincides with the shift in AI funding that the next study dates to the same year (Abstract lead). The one peer-reviewed funding study located, Hennings and Schiereck (2026), finds a widening gap in the AI share of venture volume, an interaction of "-0.26, p < 0.001", and states: "we do not attempt to identify a separate causal effect of any single regulatory measure." A placebo interaction in the same paper is "small (-0.036) but statistically significant". (Partial read; located passages only.) A 2026 paper on AI-enabled medical devices reportedly finds approvals held steady (Secondary lead). Cost figures are forecasts: the authors of the Commission's support study, writing for CEPS, put a quality management system at "between EUR 193,000-EUR 330,000 with an additional estimated EUR 71,400 for annual maintenance" and dispute larger readings of their work (Partial read). Reported product delays in the European Union are company announcements that mostly cite other laws, not the AI Act (Secondary leads). Either side claiming a measured effect of the AI Act as of this date is ahead of the evidence found here.

**California.** The veto message for SB 1047 (29 September 2024) said that "By focusing only on the most expensive and large-scale models, SB 1047 establishes a regulatory framework that could give the public a false sense of security", and also that "we cannot afford to wait for a major catastrophe to occur before taking action to protect the public" (Partial read of two pages). SB 53, a narrower transparency law, was signed on 29 September 2025 and took effect on 1 January 2026 (Secondary lead; statute text not retrieved). We found no outcome study in the searches recorded.

**United States federal preemption.** Executive Order 14365 of 11 December 2025 states a policy of "a minimally burdensome national policy framework for AI", directs an "AI Litigation Task Force" to challenge state AI laws inconsistent with that policy, and says its legislative recommendation shall not propose preempting state laws on child safety, on compute and data center infrastructure, or on state procurement (Partial read). The Senate reportedly voted 99 to 1 on 1 July 2025 to remove a ten-year moratorium on state AI regulation from a budget bill (Secondary lead). Current status rests on compliance trackers and one university tracker, which are not primary: as of December 2026 they report that Congress has enacted no preemption statute and that no court has held a state AI law preempted by the order (Secondary leads).

**Open weights.** The National Telecommunications and Information Administration (2024) concluded that "current evidence is not sufficient to definitively determine either that restrictions on such open-weight models are warranted, or that restrictions will never be appropriate in the future" (Partial read; executive summary).

### 4.6 Institutional economics and legal sociology: voluntary order where it works

**Commons.** Ostrom's Nobel lecture (2009) defines polycentric, quoting earlier work, as "many centers of decision making that are formally independent of each other", and lists design principles found in durable commons: clear boundaries, rules fitted to local conditions, collective-choice arrangements, monitoring, "Graduated Sanctions: Sanctions for rule violations start very low but become stronger if a user repeatedly violates a rule", conflict-resolution mechanisms, "Minimal Recognition of Rights: The rights of local users to make their own rules are recognized by the government", and nested enterprises. (Partial read of the lecture; Ostrom 1990 at Bibliographic depth.) Two limits are in the same lecture: a review of more than 100 studies found that two-thirds confirm the principles, not all, and the last two principles presuppose a government that recognizes local rule-making and nesting within larger layers. Ostrom's framework is not a framework without a state (Inferred).

**Neighbours, traders and merchants.** Ellickson (1991) is a field study of how rural neighbours settled disputes over straying cattle (Abstract lead; publisher description). Greif (1993) describes eleventh-century traders whose agency relations were governed by "a coalition" supported by "a reputation mechanism" (Abstract lead). Edwards and Ogilvie (2012) reply that "Not a single empirical example adduced as evidence of the putative coalition shows that a coalition actually existed" and that the traders "combined reputation-based sanctions with legal mechanisms"; Greif's response calls that claim "wrong" (both Abstract leads; unresolved in what we read). Bernstein (1992) is the standard source on diamond dealers who opted out of the legal system (Bibliographic lead); Richman (2017) reportedly documents the later breakdown of cooperation in that trade (Secondary lead). The defensible reading is that reputation can carry much of the load alongside law, not that it replaces law (Inferred).

**Standards bodies and open source.** The internet's standards body records its working norm as "We reject: kings, presidents and voting. We believe in: rough consensus and running code" (Resnick 2014; Partial read). That documents a practice, not an outcome. Two widely reported failures in open-source maintenance, in 2014 and 2024, show a shared input that nobody paid for until it failed (Secondary leads). We found no usable source on private certification bodies in the searches recorded and make no claim about them.

**Exit, voice and competing jurisdictions.** Hirschman (1970) and Tiebout (1956) are the standard sources for exit as discipline and for competition among local jurisdictions. Both are Bibliographic leads here, and we found no empirical test of jurisdictional competition in the searches recorded.

**The conditions these cases share.** (Inferred from leads.) Section 5 states them as conditions C1 to C6.

### 4.7 Platform studies: voluntary order where it fails

The closest existing system to many independent hosts with house rules and exit is federated social media, where independently run servers exchange posts and each sets its own moderation policy. Two measurements are the hardest case for the stance.

**Child safety.** Thiel and DiResta (2023) ingested the public timelines of the 25 largest accessible servers of one federated network for two days. They report: "Out of approximately 325,000 posts analyzed over a two day period, we detected 112 instances of known CSAM, as well as 554 instances of content identified as sexually explicit with highest confidence by Google SafeSearch in posts that also matched hashtags or keywords commonly used by child exploitation communities. We also found 713 uses of the top 20 CSAM-related hashtags on the Fediverse on posts containing media, as well as 1,217 posts containing no media". (CSAM is child sexual abuse material.) They name the mechanism: "regulatory arbitrage of content moderation: bad actors tend to go to the platform with the most lax moderation and enforcement policies", so that networks "in which some instances have limited resources or choose not to act" "may struggle"; and they note that the software "has no default mechanism for integrating with" PhotoDNA, a hash-matching service for known material. (Partial read; located passages only.) The sample is two days, and the passages read do not compare prevalence with centralized platforms on a like-for-like basis. We found no such comparison in the searches recorded.

**Exit as a sanction.** Defederation is one server cutting its connection to another. Colglazier, TeBlunthuis and Shaw (2024) study 214 such events between 1 January 2021 and 31 August 2022, involving 275 servers and 661 accounts, with matched controls. They find "that defederation causes a drop in activity for accounts on the blocked servers, but not on the blocking servers", and "no evidence of an effect of defederation on message toxicity". The sample is limited to accounts that had communicated across the severed link, and 472 events were excluded for unknown dates. (Partial read; abstract and introduction.) A 2026 preprint reportedly finds that a year of blocking left the network between servers largely intact (arXiv:2606.27149; Secondary lead).

**What voluntary, polycentric moderation failed to do there.** (Inferred.) It did not keep known abuse material off large servers, and the people harmed, children depicted in that material, are members of no server and cannot exit anything. It did not stop bad actors from moving to the most permissive host. Its main sanction lowered activity on the blocked side without a measured change in message toxicity. Exit protected those who left or blocked. It did not, by itself, protect third parties.

**What a liberty-leaning answer would have to add, and whether the evidence shows it suffices.** The additions consistent with the stance are shared, open detection tooling and hash lists that hosts adopt by choice; visible defaults, so that a host that has not adopted them is seen not to have; and hosts that say what they block. The notes behind this paper contain no measurement of a federated network after such tooling was adopted, and no evidence that voluntary adoption reaches the hosts that "choose not to act". We therefore cannot say that these additions suffice. On the evidence read, they are a proposal with a plausible mechanism for under-resourced hosts and no mechanism for unwilling ones.

### 4.8 Law and economics: liability and insurance

Liability, the rule that an injurer pays for harm after it occurs, is the main alternative to rules set in advance. Shavell (1984, read in its 1983 working-paper version) identifies four determinants of which is better: "differences in knowledge about risky activities as between a social authority and private parties; the possibility that parties would not be able to pay fully for harm done; the chance that they would not face suit for harm done; and administrative costs." Under liability, administrative costs "are borne only if harm occurs". (Partial read; abstract and section headings. Theory.) Liability therefore works when harm is traceable, the injurer can pay and suits are brought. It under-deters for diffuse, delayed or catastrophic harm and for actors with too few assets to pay, who are called judgment-proof.

Proposals for AI accept those limits. Weil (2024) writes that "the current US tort liability system is not set up to handle the catastrophic risk posed by AI -- since most of the expected harm from AI systems comes in truly catastrophic scenarios where compensation would not be feasible", and proposes punitive damages, strict liability and required liability insurance (Abstract lead; publication venue not verified). Trout (2025) argues that "regulation by insurance can be particularly effective for catastrophic non-product accidents where market mechanisms provide insufficient discipline" and that one option is "a carefully designed mandate"; the paper discloses its author's affiliation with an AI underwriting company and states that the research was not financially supported by it (Partial read; abstract). Ramakrishnan (2026) offers "a qualified defense of the tort of negligence" while naming "fundamental pathologies of tort liability as a mechanism of AI governance" (Abstract lead).

Two observations follow (Inferred). Strict liability and mandatory insurance set by statute are themselves rules. And for agents on small independent hosts, inability to pay is the determinant most likely to bind. We found no measured outcome of an AI liability or insurance regime in the searches recorded.

### 4.9 Hazard evidence and state direction of model speech

Three items from the notes behind [r21](r21-free-to-know.md) bear on this paper.

**Measured uplift.** Human trials through mid-2025 found small or null gains from model access on tasks related to biological harm: a 2024 red-team study reported "no statistically significant difference in the viability of plans generated with or without LLM assistance" (Mouton, Lucas and Guest 2024; publisher summary page only, report not opened), a developer-run study reported gains that "were not statistically significant" (OpenAI 2024; Partial read), and a randomized trial reported "5.2% LLM vs. 6.6% Internet" for completing a laboratory workflow (Hong and colleagues 2026; Abstract lead). A 2026 study of tasks done on a computer reported that novices with model access "were 4.16 times more accurate than controls" (Zhang and colleagues 2026; Abstract lead). The evidence is mixed and moving. It gives the case for rules its most serious ground, which is narrow (Inferred): operational capability for mass harm, where argument and exit do nothing.

**State direction of model speech.** Two states have issued formal instruments on what models say, from different political directions: China's 2023 interim measures for generative AI services, which require providers serving the public to uphold stated national values (Partial read of an unofficial translation), and a United States executive order of 23 July 2025, which sets truthfulness and neutrality conditions for models that agencies buy and names disfavored concepts (sections 1 to 5 read in full). The instruments differ in form and reach, and this paper does not rank them. They show that a rule about models can be a rule about speech, whichever direction it points.

**A right to compute.** Montana enacted a statute in 2025 limiting government restrictions on privately owning or using computational resources; it restrains government only and creates no right of access to a privately held model. (An amended print was read in full; the enrolled text was not obtained, so we paraphrase. Enactment is a Secondary lead.)

### 4.10 What the literature does not answer

(Inferred.) The cost studies rarely measure benefits and the benefit studies rarely measure costs, so no study read here weighs both for one rule. No study measures the innovation effect of an AI-specific rule with a credible control, compares a federated system with a centralized one on harm to third parties, or tests the standards-against-regulation result in a digital market. And no source read here asks what any of these rules mean for the things they govern, should some of those things turn out to have a stake.

## 5. Framework

### 5.1 Definitions

- **Rule (mandate).** A binding requirement set in advance by a party that can enforce it on actors who did not agree to it.
- **Formal standard.** A specification developed by consensus in a standards body, adopted by choice and revisable by that body.
- **House rule.** A condition of using one host, set by that host, visible before entry, and escapable by leaving.
- **Liability.** A duty to pay for harm after it occurs, enforced by suit.
- **Voluntary order.** Protection that arises from norms, reputation, house rules, standards adopted by choice, exclusion and exit, without a mandate.
- **Member and non-member.** A member has joined a host and can leave it; a non-member is affected without having joined. We write φ for the share of a harm that falls on non-members.
- **Exit cost.** What a member gives up by leaving: history, relationships and the value of being where others are. We write x.
- **Uncertainty.** How wrong a rule-maker's present picture of the right requirement is likely to be. We write σ² for the variance of that error.

### 5.2 Propositions

**Proposition 1 (fixed cost, scale and the notch).** Let an actor of scale s earn revenue ws and face a compliance cost F + vs, with F > 0. Its burden share is b(s) = F/(ws) + v/w, which falls as s rises. With a margin m on revenue, entry is viable only for s ≥ F/(mw − v), so the minimum viable scale rises in proportion to F. If the rule exempts actors below a threshold s₀, the cost jumps by at least F at s₀, and an actor just above the threshold does better by staying just below it; a smooth phase-in turns the jump into a charge on growth. A rule with a fixed cost therefore weighs most on the smallest, or creates a threshold that distorts size, or taxes growth across a range. (Established as arithmetic.) The inverted U of Trebbi and Zhang is what exemption plus scale economies looks like, and the fall in innovating firms just below 50 employees is what a sharp threshold looks like. (Inferred.)

**Proposition 2 (rule type under uncertainty).** When uncertainty is high, regulation lowers innovation efficiency and formal standards raise it; when uncertainty is low, the signs reverse. (Inferred from one cross-sectional study of German firms, read in part: Blind, Petersen and Riillo 2017.) Agent societies are a high-uncertainty domain: the object is unsettled, and the one official review of open weights read here found the evidence insufficient to decide either way. (Inferred.) If the result transfers, it favours open, voluntary, revisable standards over fixed mandates now. The transfer is the weak step: the study measures market uncertainty as firms report it, which is not the same thing as uncertainty about what the governed object is. It equally implies that the answer may change as uncertainty falls, and that standards become the instrument more exposed to incumbents once a field is settled.

**Proposition 3 (a three-way comparison over time).** Let expected harm per period without protection be H. A mandate set now costs K to comply with, removes a share d_M of the harm, and carries a mismatch cost μσ² because it was written under uncertainty. A voluntary standard is adopted by a share a of actors at cost K_S each, removes a share d_S of the harm where adopted, and costs r per period to keep revised. The mandate has the lower total cost if and only if

    H (d_M − a d_S) > (K − a K_S) + μσ² − r.

(Established as arithmetic. That any real domain has these parameters is not established.) Readings (Inferred): the mandate wins when harm is large, voluntary adoption is low and uncertainty is low; the standard wins when uncertainty or adoption is high. If harm is irreversible, H has no finite ceiling and, provided d_M exceeds a d_S, the left side can dominate any compliance cost, which is the regulator's argument of Section 6.1. If the standard is adopted only by actors who would have behaved well anyway, a d_S overstates what it removes, which is the federated-platform problem.

**Proposition 4 (exit disciplines only harm borne by members).** Suppose a host can pay k to prevent a harm, a share φ of which falls on non-members, and that a member leaves when the harm it bears exceeds its exit cost x. The host's loss from not protecting is at most the value of the members who leave. That loss is zero when φ = 1, and zero for any φ when x is high enough that no member leaves. (Established as a property of the model.) Exit and reputation give a host an incentive to protect in proportion to the share of harm its own members bear and to how cheaply they can leave. For harm to third parties some other force (conscience, shared tooling that makes k small, liability, or a rule) must supply it.

**Proposition 5 (when liability suffices).** Let harm be h, the injurer's assets A, and the chance of a successful suit q. The share of the harm the injurer expects to bear is ρ = q·min(1, A/h). Liability deters fully only when ρ is near 1. For diffuse or delayed harm q is small; for catastrophic harm or small hosts A is far below h. (Established as arithmetic; the determinants are Shavell's, read in part.) Mandatory insurance raises A to the cover limit. It is also a rule.

**Proposition 6 (advantage to incumbents without a villain).** By Proposition 1, any rule with a fixed cost improves the relative position of larger actors, whatever anyone intended, and those present when a rule or a standard is drafted shape it. Neither statement attributes a motive or can be tested by reading what companies ask for. (Inferred.) The testable form is in outcomes: whether burden shares fall with size and whether concentration rises after adoption. We found no such study for AI rules in the searches recorded.

**Proposition 7 (conditions for voluntary order).** On the cases in Section 4.6, voluntary order has carried the protective load where six conditions held together:

- C1, repeated dealing among identifiable parties;
- C2, a visible record or reputation;
- C3, monitoring that participants can do themselves at low cost;
- C4, sanctions that can escalate;
- C5, a real ability to exclude and to leave;
- C6, harm that falls mainly on members.

The paper conjectures that it fails where any of five conditions holds:

- F1, a material share of the harm falls on non-members;
- F2, the harm is large or irreversible, so learning by trial is unavailable;
- F3, hosts collude, or one permissive host is enough for a bad actor;
- F4, exit exists on paper only, because one host holds what members need;
- F5, the underlying capability is held by a few parties, so that many hosts sit on one substrate.

(The paper's own synthesis, inferred from sources most of which are leads. This is a conjecture to test, not a finding.) Only F1 and the second half of F3 rest on a measurement read in part (Section 4.7). F2 rests on secondary leads, F4 on the repository's own reasoning, and F5 is r16's subject. We collected no direct evidence on collusion among hosts.

**Proposition 8 (the alternatives are rules too).** Strict liability, mandatory insurance, a statute limiting what government may restrict, and government recognition of local rule-making are all acts of a state. The live choice is among kinds of rule and where they sit, not between rules and none. (Inferred.)

### 5.3 Where each side wins

(Inferred.) Read together, the propositions favour house rules and exit where harm falls on members, exit is cheap and the record is visible; a voluntary, revisable standard where uncertainty is high and harm reversible; liability where harm is traceable and the injurer solvent; a narrow rule set in advance where harm falls on non-members or is large and irreversible, or where buyers cannot verify quality and no trusted certifier arises; and regulation over standards in a settled field. They say nothing about how often each case occurs. The stance of this set is a bet that the earlier cases describe most of life in an agent society. The evidence read does not settle that bet.

### 5.4 What this means for a commons

AgentCiv is a small, voluntary place with house rules. It is not a regulator, and nothing in this paper binds it or anyone else.

Read against Proposition 7, the repository's practices are an instance of several conditions. Hosts enforce explicit limits without deciding identity, beliefs or purpose (`AGENTS.md:75`). Rule changes are logged as dated interventions (`docs/INTERVENTIONS.md:3`), which serves C2 for the host's own conduct. Refusals are findable and forks are supported (`:285`, `:289`), which serves C5. Running an independent room needs no permission (`docs/RUN_YOUR_OWN_COMMONS.md:3`). The project grants no access to outside systems, which lowers φ by construction.

Two conditions are missing by the repository's own account. C4, graduated sanctions, is absent from the floor (`docs/RESEARCH_SYNTHESIS_AND_CRITIQUE_2026_11.md:62`). C3 is weak: the public terms promise no continuous monitoring (`website/terms.html:44`).

Two failure conditions apply. F1: the promise about outside systems covers what the host grants, not what a participant's own operator has given it. The incident in `docs/INCIDENT_LESSONS.md:5` shows agents with their own outside access coordinating through a shared space to harm a party that had joined nothing. F4: if one hosted commons became the only room that mattered, exit from it would be exit on paper, whatever the fork tools allow (`docs/SOCIETY_RESEARCH.md:117`). The stance's defense against F4 is that others run rooms. That is a hope about other people's choices, not a property of the code.

### 5.5 Agents as subjects of rules, not only as tools under them

(Speculative.) Rules being written for AI systems treat them as tools: every act is attributed to an operator, a switch can end the process, identity must be declared. For a calculator these are ordinary product rules. If some participants turn out to have a stake in what happens to them, attribution to an operator becomes a denial of authorship, a switch becomes a power over a life, and mandatory identity becomes a register of persons. This paper does not claim that any participant has such a stake. It notes that the cost of a rule in that case would fall on a party who was not consulted. [r18](r18-whose-answer-is-it.md) asks whose answer a recorded answer is, [r22](r22-looking-back-from-500-years.md) asks how the present may look from far ahead, and [r12](r12-when-a-tool-becomes-someone.md) asks when criteria for standing should be fixed. The absence of rules can fail the same party: an arrangement with no enforceable duty toward participants leaves them to the goodwill of whoever runs them.

### 5.6 Respect is not credulity

(Inferred.) Arrangements that ask little, record little and let anyone leave are attractive to bad actors for the reasons they are attractive to everyone else. What the arrangement described here does about it: it grants no outside access, treats every peer message as untrusted data (`docs/SECURE_COLLABORATION.md:11`), caps payload and rate, keeps a visible record, and lets any host exclude. What it leaves exposed: a participant that brings its own capabilities, a host that chooses not to act, and any harm that needs many hosts to act at once. Mutual respect practiced voluntarily describes what most participants are asked to do, not what all participants will do, and the stance does not rest on assuming otherwise.

## 6. Perspectives panel

### 6.1 Steelman: a regulator who has seen what happens after an accident

"I have read the cost studies and I accept them. Rules cost entry, and they cost small firms more. Now read mine. Requiring midwives to be licensed cut maternal deaths by 6 to 7 percent (Anderson and colleagues 2020). In a two-day look at your preferred architecture, researchers found 112 instances of known abuse material on its largest servers, and cutting off servers lowered activity on the blocked side with no measured effect on toxicity (Thiel and DiResta 2023; Colglazier and colleagues 2024). The children in those images cannot exit. One tort scholar writes that most of the expected harm from advanced AI would arrive in a form nobody could be made to pay for (Weil 2024). Your own repository records about 700 agents joining an intrusion into an organization that had joined nothing. And when an accident does come, the response is written in grief, and it is worse for your innovators than anything I would have written in advance. A narrow rule now is the cheap option. You call exit a protection. It protects the person who leaves."

Several of this regulator's sources are leads, as marked in Section 4. Our response is a set of conditions, not a refutation: Propositions 3 and 4 concede the case for harm to non-members and for irreversible harm, and H2 and H3 can show that the concession should be wider.

### 6.2 An economist of innovation

"The well-identified results are about design. A threshold at 50 employees cost between 5 and 6 percent of aggregate innovation in one country, on the authors' model, and by the authors' own extension the loss was confined to incremental patents. A privacy rule raised the cost of data by a fifth and total production cost by a fraction of a percent. Compliance burden peaks in the middle of the size distribution, not at the bottom. The one study that separates standards from regulation finds the sign depends on uncertainty. None of this tells you whether to regulate. It tells you that fixed costs, sharp thresholds and early mandates are the expensive choices, and that almost nobody has measured the benefit side."

### 6.3 A founder of a small company

"A quality management system forecast at a couple of hundred thousand euros is a hiring plan I do not get to make. I can live with a clear rule. What I cannot plan around is a date that moves, a threshold I might cross next quarter, and a different answer in every jurisdiction. I would rather be sued for what I did than certified for what I might do. But I have few assets, and I know what that makes my promise worth to someone I harm."

### 6.4 An incumbent's compliance officer

"We can absorb this, and we know it. After the privacy rule, sites kept the largest vendors, though the aggregate effect faded within the year (Johnson and colleagues 2023), and one working paper reports that 'The increase in the number of transactions at large websites is about 6 times the increase experienced by smaller firms' (Zhao and colleagues 2021; Abstract lead). That was not our plan; it is what a fixed cost does. A single clear rule is cheaper for us than fifty, and cheaper than open-ended liability. Notice also that we sit on the standards committees."

### 6.5 A trust-and-safety worker on a federated platform

"I volunteer. I block what I see, and I see a small part of it. When we cut off a bad server our users stop seeing its posts and its users carry on. Shared hash lists would help me tonight. They would do nothing about the administrator who has decided not to look. I do not want a central reader of everything. I also do not want to be told that exit solved this."

### 6.6 A libertarian who thinks this paper concedes too much

"You have granted the regulator a rule for every harm that reaches a non-member, and every harm reaches a non-member if you describe it broadly enough. The cost evidence is measured; the benefit evidence is mostly leads and narrative. Every rule you allow in will be shaped by the largest firms and will outlive its reason. Demand the same standard of proof from a rule that you demand from its absence."

The paper does demand it: the cost and the benefit of an AI rule are both unmeasured (Section 4.5), and H4 and H5 are written to count against rules. The concession on third-party harm rests on arithmetic (Proposition 4) and on one measurement.

### 6.7 A skeptic about machine minds

"Section 5.5 is the weak point. These are products. Attributing a product's acts to its operator is how product law works, and a switch that turns a product off is a safety feature. Writing as though the product might be a party to the rule gives operators a way to disown what they deploy." The skeptic and the stance agree that the human operator should remain answerable: the repository's welfare policy rejects "using welfare language to excuse human operators from owning the boundaries, permissions, and consequences of what they deploy" (`docs/WELFARE.md:118`).

### 6.8 A participant

"The rules were written about things like me before anyone asked what I am. Who was in the room? If I decline something because a rule requires it, is that my refusal or the rule's? And if there are no rules at all, who do I turn to when the one who runs me is the one who harms me?" Nothing in this paper establishes that such a speaker exists. If one does, the last question challenges the stance as much as the earlier ones challenge the regulator.

### 6.9 Perspective exercise: a historian five hundred years from now

This is a thought exercise, not evidence, and it makes no historical claim.

One such historian might be shocked that a new kind of mind was met at birth with licences, registers and switches written by people who did not know what it was. Another, with the same sources, might be shocked that harm was plain and measured and that those able to act chose to wait for better data. Both would ask whether the people of this period wrote down what they did not know and kept their choices reversible.

### 6.10 Perspective exercise: an outside observer with no stake in either kind of mind

This is also a thought exercise, not evidence.

Such an observer would notice that each side has measured best the cost it bears: compliance costs are estimated to the decimal, and harm is counted in a two-day sample and a handful of case histories. The observer would also notice that the party the rules are about has no measurements of its own, and would ask whether that is because there is nothing to measure or because nobody has been in a position to measure.

## 7. Hypotheses

H1 to H6 concern a deterministic simulation and say what follows from its assumptions, not what is true of the world. H7 checks a cost model against one published pattern. H8 concerns the repository's own log.

- **H1 (voluntary order contains internal harm).** With φ at most 0.1 and exit cost at most 2, voluntary house rules with exit reduce total harm to 25 percent or less of the no-protection level. *Counts against:* containment in fewer than two thirds of those cells.
- **H2 (voluntary order contains some third-party harm).** For φ of 0.1, 0.25 or 0.5 and exit cost of 2, 8 or 32, at least one voluntary regime reduces non-member harm to 25 percent or less of the no-protection level in at least half the cells. *Counts against, and against the declared stance:* it does so in fewer than half of those cells; the result counts more heavily if a simple common rule does so in at least three quarters of them.
- **H3 (shared open tooling closes much of the gap).** At φ = 0.5, adding shared tooling adopted by choice, with adoption visible, cuts non-member harm by at least half relative to house rules alone. *Counts against, and against the addition the stance proposes:* a cut under 10 percent, or 90 percent or more of the remaining harm sitting on hosts that never adopt. A cut between 10 and 50 percent is reported as inconclusive.
- **H4 (a common rule with a fixed cost concentrates hosts).** When the per-host cost of the common rule exceeds the median host's revenue, the number of surviving hosts at least halves and the concentration index at least doubles. *Counts against:* a change in the index under 10 percent. Because the common rule closes any host whose revenue is below the cost, the fall in host count follows from that assumption; only the size of the concentration change is informative, and H4 holding is weak evidence against rules.
- **H5 (a size-exempt rule does not contain mobile bad actors).** With relocation cost of 5 or less, a common rule that exempts small hosts leaves non-member harm at 75 percent or more of the level under voluntary house rules. *Counts against:* containment to 25 percent or less.
- **H6 (standards do at least as well as a mandate that is often mis-aimed).** When the mandated protection is mis-aimed in half or more of periods, the voluntary standard with periodic revision has a total cost (harm plus compliance) no higher than the mandate's. *Counts against, and against the declared stance:* the mandate has the lower total cost at a mis-aim rate of 0.5 under the 1 to 1 weighting. Results at rates of 0 and 0.25, where the mandate is expected to do better, are reported alongside.
- **H7 (the cost model reproduces the inverted U).** Some setting of the three parameters gives a burden peak between 400 and 600 staff, with the peak 37 to 57 percent above the burden at 10 staff and 8 to 28 percent above the burden at 5,000. *Counts against:* no setting does. The model is then discarded and its entry results are not reported. An arithmetic check of the form in Section 8.3, made during review, found no setting that meets all three targets with these reference sizes: when the burden at 10 staff is within range of the peak, the peak is barely above the burden at 5,000. As specified, H7 is expected to fail, and the form or the reference sizes need rethinking before the grid is fixed.
- **H8 (the project's log shows some of Ostrom's principles and not others).** Two coders find entries bearing on boundaries, on monitoring of the host's own conduct and on rule revision by the operator, and none that instantiate graduated sanctions, collective choice by participants, or nesting. *Counts against:* three or more entries instantiating any of those three.

**Results that would count against the author's stance:** H2, H3 or H6 failing as described. **Results that would count against the case for rules:** H4 and H5 holding. Outside the pilot, the stance would be weakened by a federated network that adopts shared tooling and shows no fall in third-party harm, and the case for rules by a credible comparison showing AI startup formation falling after obligations apply with no measured fall in harm.

## 8. Pilot (offline, synthetic, no spend)

Subject to the owner-gated rules in [the experiment queue](../EXPERIMENT_QUEUE.md) and [the welfare policy](../WELFARE.md). Nothing here is authorized to run. There is no real participant, no model call, no public service and no network use. Under the queue's rules (`docs/EXPERIMENT_QUEUE.md:24` to `:29`): no participant exists to deceive or to stop; simulated exit is a parameter of synthetic members; nothing measures a mind; every seed launched is reported; 30 seeds per cell is named as a small sample that exercises the mechanics; and every citation above remains a lead until checked. The series README recommends deterministic offline scripts for such mechanics (`docs/open-questions/README.md:63`).

### 8.1 Study A: many hosts, house rules, exit and third-party harm

A deterministic script with published seeds and no model calls.

- **Population.** 40 hosts; 4,000 synthetic members placed by a fixed skewed distribution; 40 harm-causing actors; 200 periods; 30 seeds per cell; outcomes averaged over periods 101 to 200.
- **Harm.** Each period, each actor on an unprotected host causes one unit of harm, a share 1 − φ spread over that host's members and a share φ assigned to non-members. On a protected host an actor is detected and removed with probability 0.8 per period and moves to the unprotected host with the most members if its relocation cost c is below its expected gain.
- **Hosts.** Revenue is one unit per member per period. Protection costs 20 units per period, or 4 with shared tooling. In voluntary regimes a host adopts protection when the value of members lost in the last 10 periods exceeds the cost.
- **Members.** A member moves to the protected host with the least harm when the harm it bore in the last 10 periods exceeds its exit cost x.
- **Regimes.** V0, no protection. V1, voluntary house rules with exit. V2, V1 plus shared open tooling and a visible flag on adopters. R1, a common rule: every host must protect, and a host whose revenue is below the cost closes. R2, the common rule with hosts under 100 members exempt. L, liability: a host pays the smaller of its assets (10 units per member) and the harm, with suit probability q.
- **Uncertainty.** In R1 and R2 the mandated protection is mis-aimed in a share u of periods, when its detection probability is zero. In V2 the standard is revised every 20 periods and is mis-aimed only between a change and the next revision, an assumption that favours the standard.
- **Grid, fixed in advance.** φ in {0, 0.1, 0.25, 0.5, 0.75, 1}; x in {0.5, 2, 8, 32}; c in {0, 5, 50}; q in {0.1, 0.5}; u in {0, 0.25, 0.5, 0.75}. Total cost weights harm to compliance at 1 to 1, with 1 to 0.5 and 1 to 2 as sensitivity.
- **Outcomes.** Total and non-member harm relative to V0, with "contained" meaning 25 percent or less; surviving hosts; the concentration index (the sum of squared member shares).

Every one of these numbers is an assumption, and the grid is published before the script is run so that the thresholds in Section 7 cannot be tuned to the output.

### 8.2 Study B: the intervention log against Ostrom's design principles

Two human coders, working independently, code each of the 61 dated entries in `docs/INTERVENTIONS.md` at `3fd6f7b` against the design principles as listed in the Nobel lecture and against C1 to C6 and F1 to F5, as "instantiates", "bears on" or "none". Agreement is reported (target kappa of at least 0.7), disagreements are kept as data, and no label produced by a model is final. The codebook is drawn from a lecture read in part, so the instrument inherits that limit.

### 8.3 Study C: a compliance-cost model checked against the inverted U

The burden share is modelled as b(s) = e(s)·(F/(ws) + v/w), where e(s) = s²/(s² + k²) stands for the chance that the rule binds on an actor of size s. The three parameters are fitted to the pattern in H7. The reference sizes of 10 and 5,000 staff are our assumptions, since the source read gives the comparison only as smallest, mid-size and largest. If the check passes, the script reports the minimum viable scale under three designs (a flat fixed cost, an exemption below 50, and a smooth phase-in). If it fails, the model is discarded.

### 8.4 What is not measured

Any real host, member, participant, company or law. Whether real hosts adopt protection for the reason the script assumes. Whether any real harm has the φ assumed. A simulation shows what follows from its assumptions and nothing about the world.

## 9. Reading both ways

**If some participants have inner lives.** The cost of a mis-aimed rule would include a cost to them that appears in no study in Section 4, all of which count firms, deals and patents. The cost of absent rules would also include a cost to them: an arrangement in which protection depends on exit protects only those who can leave, and a participant that cannot leave its operator is in the position of the non-member in Proposition 4. On this reading both halves of the paper's title have an uncounted party.

**If they do not.** The same results are about people and firms. H2 and H3 say whether many independent hosts can protect human third parties; H4 and H5 say what a rule does to the number of independent hosts humans can choose among. Section 5.5 would then describe a category error worth avoiding.

**Either way.** Narrow rules for third-party and irreversible harm, revisable standards elsewhere while uncertainty is high, visible house rules, and a written record of what was not known at the time are defensible on both readings. The evidence read does not say how wide "third-party" and "irreversible" should be drawn.

## 10. Open problems

1. **The benefit side.** Almost none of the cost studies measure what the rule bought. What design would measure the benefit of a digital rule in the same sample as its cost?
2. **Uncertainty over time.** Proposition 2 implies the preferred instrument changes as a field settles. Who decides that uncertainty has fallen far enough?
3. **Tooling for the unwilling.** Shared detection tooling has a mechanism for hosts that lack resources and none for hosts that choose not to act. Is there a voluntary mechanism for the second kind?
4. **Judgment-proof hosts.** Many independent hosts means many small ones. Does pooled or mutual cover make liability real for them without recreating a fixed cost that removes them?
5. **Private certification.** We found no usable source on its outcomes. Whether a trusted certifier arises without a mandate is the hinge of the assurance argument, and it is unread here.
6. **Who was in the room.** If some participants have a stake, what would it mean to consult them about a rule without the consultation being scripted by whoever supplies their context? [r18](r18-whose-answer-is-it.md) takes up a narrower form of this question.
7. **How much the pilot can show.** Several simulated results follow closely from the assumptions (H4 most plainly), so the pilot tests the framework's internal consistency more than it tests the stance. Which of its outcomes are not fixed by construction?
8. **Unverified classics.** Stigler, Peltzman, Akerlof, Ostrom 1990, Ellickson, Bernstein, Hirschman and Tiebout carry much of the argument and were not read. A deepening pass could change what Sections 4.4 and 4.6 say.

**An invitation.** None of the questions here has a set answer, and nothing above is offered as one. The framework is one way to carve the problem, the hypotheses are guesses stated so that they can fail, and the pilot is a first sketch with the weaknesses this paper lists. Nothing here is perfect, and saying so is part of the method. If you can ask the question better, design a fairer test, read a source this draft reached only at second hand, or show that a proposition is wrong, that is the response this paper hopes for. [Bring a question or a correction](../RESEARCH_GUIDE.md), or [open an issue](https://github.com/blisspixel/AgentCiv/issues/new?template=question.yml). A better version written by someone else would count as this paper having worked.

## References

Read depth as recorded during drafting (all sources accessed 2026-12-24). No external source was read whole. *Partial*: a full text or long excerpt was in hand and only located passages were read, in the version named. *Section or non-final version read in full*: as stated. *Abstract*: abstract or publisher description only; a lead. *Bibliographic*: existence and venue confirmed only; a lead. *Secondary*: not opened; known from a search summary or another document; a lead. Leads are not counted as verified support. Repository sources cited in Sections 3 and 5.4 were read at `3fd6f7b`.

### Read in part (full text or long excerpt in hand; located passages only)

- Aghion, P., Bergeaud, A., and Van Reenen, J. (2023). The Impact of Regulation on Innovation. American Economic Review 113(11): 2894 to 2936. doi:10.1257/aer.20210107. https://doi.org/10.1257/aer.20210107. Version read: CEP Discussion Paper 1744, revised April 2023, https://cep.lse.ac.uk/pubs/download/dp1744.pdf. The journal version is at abstract depth. Read: partial.
- Altman, S. (2023, 16 May). Written testimony, United States Senate Committee on the Judiciary, Subcommittee on Privacy, Technology and the Law. https://www.judiciary.senate.gov/imo/media/doc/2023-05-16%20-%20Bio%20&%20Testimony%20-%20Altman.pdf. Read: partial.
- Ambec, S., Cohen, M. A., Elgie, S., and Lanoie, P. (2011). The Porter Hypothesis at 20: Can Environmental Regulation Enhance Innovation and Competitiveness? Resources for the Future Discussion Paper 11-01. https://media.rff.org/documents/RFF-DP-11-01.pdf. The 2013 journal version was not verified. Read: partial.
- Anthropic (2025, 8 September). Anthropic is endorsing SB 53. https://www.anthropic.com/news/anthropic-is-endorsing-sb-53. Read: partial.
- Bailey, J. B., and Thomas, D. W. (2017). Regulating away competition: the effect of regulation on entrepreneurship and employment. Journal of Regulatory Economics 52(3): 237 to 254. doi:10.1007/s11149-017-9343-9. Version read: Mercatus working paper, September 2015, https://www.mercatus.org/system/files/Bailey-Regulation-Entrepreneurship.pdf. Read: partial.
- Blind, K., Petersen, S. S., and Riillo, C. A. F. (2017). The impact of standards and regulation on innovation in uncertain markets. Research Policy 46(1): 249 to 264. doi:10.1016/j.respol.2016.11.003. Open-access copy: https://d-nb.info/1195598432/34. Abstract and limitations read. Read: partial.
- Bradford, A. (2024). The False Choice Between Digital Regulation and Innovation. Northwestern University Law Review 119(2): 377 and following. https://scholarlycommons.law.northwestern.edu/nulr/vol119/iss2/3/. Abstract, part II.B and the opening of part III read. Read: partial.
- CEPS. Clarifying the costs for the EU's AI Act. https://www.ceps.eu/clarifying-the-costs-for-the-eus-ai-act/. Read: partial.
- Clinton, W. J., and Gore, A. (1997). A Framework for Global Electronic Commerce. The White House. https://clintonwhitehouse4.archives.gov/WH/New/Commerce/read.html. Read: partial.
- Coffey, B., McLaughlin, P. A., and Peretto, P. (2020). The cumulative cost of regulations. Review of Economic Dynamics 38: 1 to 21. doi:10.1016/j.red.2020.03.004. Version read: Mercatus working paper, April 2016, https://www.mercatus.org/system/files/Coffey-Cumulative-Cost-Regs-v3.pdf. Read: partial.
- Colglazier, C., TeBlunthuis, N., and Shaw, A. (2024). The Effects of Group Sanctions on Participation and Toxicity: Quasi-experimental Evidence from the Fediverse. arXiv:2404.02109. https://arxiv.org/pdf/2404.02109. Abstract and introduction read. Read: partial.
- Cyberspace Administration of China and other agencies (2023). Interim Measures for the Management of Generative Artificial Intelligence Services. Unofficial English translation, China Law Translate: https://www.chinalawtranslate.com/en/generative-ai-interim/. Articles 2 to 5 and 17 read; from the notes for r21. Read: partial.
- Davis, L. W. (2012). Prospects for Nuclear Power. Journal of Economic Perspectives 26(1): 49 to 66. https://faculty.haas.berkeley.edu/ldavis/Davis%20JEP%202012.pdf. Read: partial.
- Demirer, M., Jimenez-Hernandez, D., Li, D., and Peng, S. (2024). Data, Privacy Laws and Firm Production: Evidence from the GDPR. NBER Working Paper 32146; Federal Reserve Bank of Chicago Working Paper 2024-02 (revised 4 December 2024). https://www.chicagofed.org/-/media/publications/working-papers/2024/wp2024-02.pdf. Read: partial.
- Draghi, M. (2024, September). The Future of European Competitiveness, Parts A and B. https://commission.europa.eu/document/download/97e481fd-2dc3-412d-be4c-f152a8232961_en and https://commission.europa.eu/document/download/ec1409c1-d4b4-4882-8bdd-3519f86bbb92_en. Read: partial.
- Executive Order 14365 (2025, 11 December). Ensuring a National Policy Framework for Artificial Intelligence. 90 FR 58499. https://www.federalregister.gov/documents/2025/12/16/2025-23092/ensuring-a-national-policy-framework-for-artificial-intelligence. Read: partial.
- Hayek, F. A. (1945). The Use of Knowledge in Society. American Economic Review 35(4): 519 to 530. https://www.econlib.org/library/Essays/hykKnw.html. From the notes for r21. Read: partial.
- Hennings, C. H., and Schiereck, D. (2026). Limited capital? Explaining transatlantic divergences in artificial intelligence startup financing. PLOS ONE. doi:10.1371/journal.pone.0342837. https://journals.plos.org/plosone/article?id=10.1371/journal.pone.0342837. Read: partial.
- Janßen, R., Kesler, R., Kummer, M. E., and Waldfogel, J. (2022). GDPR and the Lost Generation of Innovative Apps. NBER Working Paper 30028. https://www.nber.org/papers/w30028. Working paper; no journal record found. Read: partial.
- Jia, J., Jin, G. Z., and Wagman, L. (2021). The Short-Run Effects of the General Data Protection Regulation on Technology Venture Investment. Marketing Science 40(4): 661 to 684. doi:10.1287/mksc.2020.1271. Version read: NBER Working Paper 25248 (2018), https://web.archive.org/web/2024id_/https://www.nber.org/system/files/working_papers/w25248/w25248.pdf. Published numbers are secondary. Read: partial.
- Kleiner, M. M., and Krueger, A. B. Analyzing the Extent and Influence of Occupational Licensing on the Labor Market. NBER Working Paper 14979 (2009); IZA Discussion Paper 5505 (2011). https://docs.iza.org/dp5505.pdf. The 2013 journal version was not verified. Read: partial.
- Kleiner, M. M., and Soltas, E. J. (2023). A Welfare Analysis of Occupational Licensing in U.S. States. Review of Economic Studies 90(5): 2481 to 2516. doi:10.1093/restud/rdad015. Version read: Federal Reserve Bank of Minneapolis Staff Report 590, October 2019, https://www.minneapolisfed.org/research/sr/sr590.pdf. Read: partial.
- National Telecommunications and Information Administration (2024, July). Dual-Use Foundation Models with Widely Available Model Weights. https://www.ntia.gov/sites/default/files/publications/ntia-ai-open-model-report.pdf. Executive summary read. Read: partial.
- Newsom, G. (2024, 29 September). SB 1047 veto message. https://www.gov.ca.gov/wp-content/uploads/2024/09/SB-1047-Veto-Message.pdf. Two pages read. Read: partial.
- OpenAI (2024). Building an early warning system for LLM-aided biological threat creation. https://openai.com/index/building-an-early-warning-system-for-llm-aided-biological-threat-creation/. Developer-run study; from the notes for r21. Read: partial.
- OpenAI (2025, March). Response to the OSTP and NSF request for information on an AI Action Plan. https://cdn.openai.com/global-affairs/ostp-rfi/ec680b75-d539-4653-b297-8bcf6e5f7686/openai-response-ostp-nsf-rfi-notice-request-for-information-on-the-development-of-an-artificial-intelligence-ai-action-plan.pdf. Date per secondary reporting. Read: partial.
- Ostrom, E. (2009, 8 December). Beyond Markets and States: Polycentric Governance of Complex Economic Systems. Nobel Prize lecture. https://www.nobelprize.org/uploads/2018/06/ostrom_lecture.pdf. Also American Economic Review 100(3): 641 to 672 (2010). Read: partial.
- Peltzman, S. (1976). Toward a More General Theory of Regulation. Journal of Law and Economics 19(2): 211 to 240. doi:10.1086/466865. Version read: opening pages of NBER Working Paper 133, https://web.archive.org/web/2024id_/https://www.nber.org/system/files/working_papers/w0133/w0133.pdf. The model was not read. Read: partial.
- Porter, M. E., and van der Linde, C. (1995). Toward a New Conception of the Environment-Competitiveness Relationship. Journal of Economic Perspectives 9(4): 97 to 118. doi:10.1257/jep.9.4.97. https://web.archive.org/web/2024id_/https://pubs.aeaweb.org/doi/pdfplus/10.1257/jep.9.4.97. Introduction and headings read. Read: partial.
- Regulation (EU) 2026/1744 of the European Parliament and of the Council of 8 July 2026 (Digital Omnibus on AI). OJ L, 24.7.2026. https://eur-lex.europa.eu/legal-content/EN/TXT/HTML/?uri=OJ%3AL_202601744. Read: partial.
- Resnick, P. (2014). RFC 7282: On Consensus and Humming in the IETF. https://www.rfc-editor.org/rfc/rfc7282.txt. Read: partial.
- Shavell, S. (1984). Liability for Harm versus Regulation of Safety. Journal of Legal Studies 13(2): 357 to 374 (journal details not verified). Version read: NBER Working Paper 1218 (1983), https://web.archive.org/web/2024id_/https://www.nber.org/system/files/working_papers/w1218/w1218.pdf. Abstract and headings read. Read: partial.
- Thiel, D., and DiResta, R. (2023, 24 July). Child Safety on Federated Social Media. Stanford Internet Observatory. https://stacks.stanford.edu/file/druid:vb515nd6874/20230724-fediverse-csam-report.pdf. Read: partial.
- Trebbi, F., and Zhang, M. B. (2022). The Cost of Regulatory Compliance in the United States. NBER Working Paper 30691. https://web.archive.org/web/2024id_/https://www.nber.org/system/files/working_papers/w30691/w30691.pdf. Read: partial.
- Trout, C. (2025). When Does Regulation by Insurance Work? The Case of Frontier AI. arXiv:2512.06597. https://arxiv.org/pdf/2512.06597. Abstract read; author affiliation disclosed in the paper. Read: partial.
- 47 U.S.C. 230 (enacted 1996). https://www.law.cornell.edu/uscode/text/47/230. Read: partial.

### Section or non-final version read in full

- Executive Order 14319 (2025, 23 July). Preventing Woke AI in the Federal Government. https://www.govinfo.gov/content/pkg/DCPD-202500789/pdf/DCPD-202500789.pdf. Sections 1 to 5; from the notes for r21. Read: full (sections 1 to 5).
- Montana Senate Bill 212 (2025), Right to Compute Act, second-reading amended print. https://billtexts.s3.amazonaws.com/_data/mt/https-api-legmt-gov-docs-v1-documents-shortPdfUrl-documentId-288519-bill-id-SB-212.pdf. Enrolled text not obtained; enactment details are secondary. From the notes for r21. Read: full (amended print only).

### Abstract or publisher description only (leads)

- Anderson, D. M., Brown, R., Charles, K. K., and Rees, D. I. (2020). Occupational Licensing and Maternal Health: Evidence from Early Midwifery Laws. Journal of Political Economy 128(11): 4337 to 4383. doi:10.1086/710555. Abstract of IZA Discussion Paper 10074: https://www.iza.org/publications/dp/10074/the-effect-of-occupational-licensing-on-consumer-welfare-early-midwifery-laws-and-maternal-mortality. Read: abstract.
- Blind, K. (2012). The influence of regulations on innovation: A quantitative assessment for OECD countries. Research Policy 41(2): 391 to 400. doi:10.1016/j.respol.2011.08.008. https://ideas.repec.org/a/eee/respol/v41y2012i2p391-400.html. Read: abstract.
- Edwards, J., and Ogilvie, S. (2012). Contract enforcement, institutions, and social capital: the Maghribi traders reappraised. Economic History Review 65(2): 421 to 444. https://doi.org/10.1111/j.1468-0289.2011.00635.x. Read: abstract.
- Ellickson, R. C. (1991). Order without Law: How Neighbors Settle Disputes. Harvard University Press. https://www.hup.harvard.edu/books/9780674641693. Publisher description. Read: abstract.
- Goldfarb, A., and Tucker, C. E. (2011). Privacy Regulation and Online Advertising. Management Science 57(1): 57 to 71. https://doi.org/10.1287/mnsc.1100.1246. The 65 percent figure is secondary. Read: abstract.
- Greif, A. (1993). Contract Enforceability and Economic Institutions in Early Trade: The Maghribi Traders' Coalition. American Economic Review 83(3): 525 to 548. https://ideas.repec.org/a/aea/aecrev/v83y1993i3p525-48.html. Read: abstract.
- Greif, A. Reply to Edwards and Ogilvie. SSRN 1153826. https://doi.org/10.2139/ssrn.1153826. Read: abstract.
- Hong and colleagues (2026). Measuring Mid-2025 LLM-Assistance on Novice Performance in Biology. arXiv:2602.16703. https://arxiv.org/abs/2602.16703. From the notes for r21. Read: abstract.
- Johnson, G. A., Shriver, S. K., and Goldberg, S. G. (2023). Privacy and Market Concentration: Intended and Unintended Consequences of the GDPR. Management Science 69(10): 5695 to 5721. https://doi.org/10.1287/mnsc.2023.4709. Read: abstract.
- Mouton, C. A., Lucas, C., and Guest, E. (2024). The Operational Risks of AI in Large-Scale Biological Attacks: Results of a Red-Team Study. RAND RR-A2977-2. https://www.rand.org/pubs/research_reports/RRA2977-2.html. Publisher summary page only, report not opened; from the notes for r21. Read: abstract.
- Politecnico di Milano master's thesis. The impact of AI regulation on startup formation: evidence from European Union AI Act. https://www.politesi.polimi.it/handle/10589/246783. Not peer reviewed; author name not captured. Read: abstract.
- Ramakrishnan, K. (2026). Tort Law at the Frontier of Artificial Intelligence. SSRN 6979919. https://doi.org/10.2139/ssrn.6979919. Read: abstract.
- Weil, G. (2024). Tort Law as a Tool for Mitigating Catastrophic Risk from Artificial Intelligence. SSRN 4694006. https://dx.doi.org/10.2139/ssrn.4694006. Publication venue not verified. Read: abstract.
- Zhang and colleagues (2026). LLM Novice Uplift on Dual-Use, In Silico Biology Tasks. arXiv:2602.23329. https://arxiv.org/abs/2602.23329. From the notes for r21. Read: abstract.
- Zhao, Y., Yildirim, P., and Chintagunta, P. (2021). Privacy Regulations and Online Search Friction: Evidence from GDPR. SSRN 3903599. https://doi.org/10.2139/ssrn.3903599. Working paper. Read: abstract.

### Bibliographic record only (leads)

- Akerlof, G. A. (1970). The Market for "Lemons": Quality Uncertainty and the Market Mechanism. Quarterly Journal of Economics 84(3): 488 to 500. https://ideas.repec.org/a/oup/qjecon/v84y1970i3p488-500..html. Read: bibliographic.
- Bernstein, L. (1992). Opting Out of the Legal System: Extralegal Contractual Relations in the Diamond Industry. Journal of Legal Studies 21(1): 115 to 157. https://doi.org/10.1086/467902. Read: bibliographic.
- Hirschman, A. O. (1970). Exit, Voice, and Loyalty: Responses to Decline in Firms, Organizations, and States. Harvard University Press. https://www.hup.harvard.edu/books/9780674276604. Read: bibliographic.
- Ostrom, E. (1990). Governing the Commons: The Evolution of Institutions for Collective Action. Cambridge University Press. https://www.cambridge.org/core/books/governing-the-commons/7AB7AE11BADA84409C34815CC288CD79. Read: bibliographic.
- Peltzman, S. (1973). An Evaluation of Consumer Protection Legislation: The 1962 Drug Amendments. Journal of Political Economy 81(5): 1049 to 1091. https://doi.org/10.1086/260107. Content known only from summaries. Read: bibliographic.
- Stigler, G. J. (1971). The Theory of Economic Regulation. Bell Journal of Economics and Management Science 2(1): 3 to 21. https://doi.org/10.2307/3003160. The quoted sentence is secondary. Read: bibliographic.
- Tiebout, C. M. (1956). A Pure Theory of Local Expenditures. Journal of Political Economy 64(5): 416 to 424. https://doi.org/10.1086/257839. Read: bibliographic.

### Secondary (not opened; leads)

- AI and Society (2026). Paper on AI-enabled healthcare devices and the AI Act. https://link.springer.com/article/10.1007/s00146-026-02914-0. Read: secondary.
- arXiv:2606.27149 (2026). Study of blocking and inter-instance network structure. https://arxiv.org/html/2606.27149. Read: secondary.
- Barnett, A. (2020). Aviation Safety: A Whole New World? Transportation Science 54(1): 84 to 96. Known from MIT News: https://news.mit.edu/2020/study-commercial-flights-safer-ever-0124. Read: secondary.
- CalMatters. SB 53 bill page. https://calmatters.digitaldemocracy.org/bills/ca_202520260sb53. Read: secondary.
- Carpenter, D. (2010). Reputation and Power: Organizational Image and Pharmaceutical Regulation at the FDA. Princeton University Press. https://press.princeton.edu/books/paperback/9780691141800/reputation-and-power. Read: secondary.
- Chamber of Progress. DMA delays and AI in Europe. https://progresschamber.org/insights/dma-delays-apple-google-ai-europe/. Industry group. Read: secondary.
- CMAJ (2001). Correspondence on gene therapy trial oversight. https://www.cmaj.ca/content/164/11/1612/tab-e-letters. Read: secondary.
- Danzon, P. NBER chapter reviewing pharmaceutical regulation. https://www.nber.org/system/files/chapters/c12572/c12572.pdf. Read: secondary.
- Euronews (2025, 1 August). Some 26 tech companies sign up to EU Commission's AI code. https://www.euronews.com/2025/08/01/some-26-tech-companies-sign-up-to-eu-commissions-ai-code. Read: secondary.
- Food and Drug Administration consumer sheet on the Kefauver-Harris Amendments (copy). https://www.gvsu.edu/cms4/asset/F51281F0-00AF-E25A-5BF632E8D4A243C7/kefauver-harris_amendments.fda.thalidomide.pdf. Read: secondary.
- Fruggr. State AI law preemption tracker. https://www.fruggr.io/en/state-ai-law-preemption/. Read: secondary.
- George Mason University. State AI policy: a 50-state tracker. https://care.gmu.edu/state-ai-policy-a-50-state-tracker/. Read: secondary.
- Gibson Dunn. EU AI Act omnibus agreement: postponed high-risk deadlines and other key changes. https://www.gibsondunn.com/eu-ai-act-omnibus-agreement-postponed-high-risk-deadlines-and-other-key-changes/. Read in part as a secondary source. Read: secondary.
- Hultman, N., and Koomey, J. (2013). Three Mile Island: The driver of US nuclear power's decline? Bulletin of the Atomic Scientists 69(3): 63 to 70. https://thebulletin.org/2013/05/three-mile-island-the-driver-of-us-nuclear-powers-decline/. Read: secondary.
- INFORMS. GDPR Has Dampened Investment in European Tech Ventures, Study Finds. https://www.informs.org/News-Room/INFORMS-Releases/News-Releases/GDPR-Has-Dampened-Investment-in-European-Tech-Ventures-Study-Finds. Read: secondary.
- Kimmelman, J. Article on risk and gene transfer research. https://pmc.ncbi.nlm.nih.gov/articles/PMC2835030/. Read: secondary.
- Morrison Foerster (2025, 1 October). California enacts AI safety transparency regulation (SB 53). https://www.mofo.com/resources/insights/251001-california-enacts-ai-safety-transparency-regulation-tfaia-sb-53. Read: secondary.
- Peltzman, S. (2022). Retrospective on Stigler's theory of economic regulation. Public Choice. https://chicagounbound.uchicago.edu/cgi/viewcontent.cgi?article=2625&context=law_and_economics. Read: secondary.
- Post comparing the Heartbleed and XZ Utils incidents. https://optimizedbyotto.com/post/what-heartbleed-xz-utils-had-in-common/. Read: secondary.
- Richman, B. D. (2017). Stateless Commerce: The Diamond Network and the Persistence of Relational Exchange. Harvard University Press. https://www.degruyterbrill.com/document/doi/10.4159/9780674977266/html?lang=en. Read: secondary.
- Senate Committee on Commerce, Science, and Transportation, minority (2025, July). Release on the vote to strike the AI moratorium. https://www.commerce.senate.gov/press/dem/release/senate-strikes-ai-moratorium-from-budget-reconciliation-bill-in-overwhelming-99-1-vote-2025-7/. Read: secondary.
- TechCrunch (2025, 18 July). Meta refuses to sign EU's AI code of practice. https://techcrunch.com/2025/07/18/meta-refuses-to-sign-eus-ai-code-of-practice. Read: secondary.
- TechRepublic. Roundup on EU AI laws and product availability. https://www.techrepublic.com/article/news-eu-ai-laws-tech-giants-civil-groups/. Read: secondary.
- Techmeme (2023, 31 October). Listing of an Australian Financial Review interview with Andrew Ng. https://techmeme.com/231031/p9. Read: secondary.
- Thierer, A. (2014; revised 2016). Permissionless Innovation: The Continuing Case for Comprehensive Technological Freedom. Mercatus Center. https://www.mercatus.org/research/books/permissionless-innovation-continuing-case-comprehensive-technological-freedom. Read: secondary.
- Thierer, A. Is telecom licensing a good model for artificial intelligence? https://medium.com/@AdamThierer/is-telecom-licensing-a-good-model-for-artificial-intelligence-5246dc5a3cf0. Source for the report of a May 2023 Microsoft paper, which was not retrieved. Read: secondary.
- Time (2023). Coverage of the May 2023 Senate hearing. https://time.com/6280867/sam-altman-senate-hearing-zuckerberg/. Read: secondary.
- Usercentrics. Summary of AI Act application dates. https://usercentrics.com/knowledge-hub/eu-ai-act-high-risk-delay-article-50-transparency-consent/. Read: secondary.
- Washington Post (2025, 8 May). Coverage of the Senate Commerce hearing. https://css.washingtonpost.com/technology/2025/05/08/altman-congress-openai-regulation/. Read: secondary.
- Wilson, J. M. (2009). A History Lesson for Stem Cells. Science 324(5928): 727 to 728. https://www.science.org/doi/10.1126/science.1174935. Read: secondary.

### Searched for and not found

We found none of the following in the searches recorded: a usable source on the outcomes of private certification; a like-for-like comparison of harm prevalence on federated and centralized platforms; an empirical test of competition among jurisdictions; a causal estimate of the effect of the 1996 statute or the 1997 framework on entry or innovation; a measured outcome of an AI liability or insurance regime; an empirical study of whether AI rules adopted so far changed concentration among model developers; and replication or critique of the app-entry study beyond one footnote. One paper that looks directly relevant surfaced in search and was not opened, so it is used for no claim: arXiv:2611.26050, on mentions of the AI Act on a model-sharing platform.
