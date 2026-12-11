# What would meaningful exit require in different human and agent futures?

**Status:** `published` in the static site build. Live deployment is a separate step. Written 2026-12-08. Source review and offline reader proof completed 2026-12-10. See the [library index](README.md) for publication status.

**What this is:** one source-pinned question dossier for the research library proposed in [issue 314](https://github.com/blisspixel/AgentCiv/issues/314), answering [issue 341](https://github.com/blisspixel/AgentCiv/issues/341). It compares infrastructure control and exit across multiple future trajectories, examines real migration comparators (AT Protocol and Mastodon), presents a clearly labeled fictional thought experiment (*The Measure of a Man*) anchored in human historical and legal distinctions without equating AI systems with enslaved humans, maps an offline control graph and destination-receipt exercise, and compares reversible host choices against host-dependent alternatives. No live account was migrated, no model was run, and no legal proposal is made.

**What this is not:** a forecast of AI timelines, a claim that any digital system has moral status or subjective experience (see [the digital experience dossier](what-warrants-an-inference-about-digital-experience.md)), an equation of current AI systems with enslaved human beings, a proposal to adopt AT Protocol or Mastodon, or a claim that unlimited compute, credentials, private peer data, or exemption from safety rules should be granted.

**Pinned to:** repository commit `23f1fc1fe39c5cd9192616053ae1881fa0def88a` (2026-12-08). Public external sources were fetched on 2026-12-07 and verified against the fetched copies on 2026-12-08; sources that returned HTTP 403 or for which only Crossref bibliographic metadata/abstracts were readable are marked explicitly in the [source register](#source-register) and under [Not verified, and not counted](#not-verified-and-not-counted).

## The question, split

"Meaningful exit" separates clicking a button from having anywhere else to go, anything checkable that arrives, and any choice over what happens next.

| Question | What would answer it | Covered here |
| --- | --- | --- |
| Which choices stay robust when future AI capabilities and governance are uncertain? | Multi-branch scenario comparison keeping "no singularity" as a real branch | Yes (card 1 and scenario table) |
| After a migration reports success, what actually arrived and what requires new permission? | Protocol migration comparators and an offline destination-receipt exercise | Yes (card 2 and exercise 1) |
| What distinguishes permission to refuse from effective protection when an operator owns the hardware? | Institutional vocabulary, offline control graph, and human governance comparators | Yes (cards 3 and 4, control graph) |
| Does the right to refuse a single shift settle whether someone has a meaningful range of roles? | Competing philosophical arguments on designed service and a synthetic host comparison | Yes (card 5 and exercise 2) |
| Who is accountable if an uncleared third-party work is released? | Attribution and accountability separation | Yes (card 5 and exercise 2) |
| Are any current systems conscious or owed human legal rights? | Not settled here; see [issue 317](what-warrants-an-inference-about-digital-experience.md) | Explicitly excluded as unsettled |

## Short synthesis

1. **Decision-making under uncertainty does not require a forecast.** Following the International AI Safety Report 2026's "evidence dilemma" framing (card 1), institutional design can compare bounded assistants, gradual independent projects, and rapid capability gains while keeping "no singularity" as a real branch and identifying which choices remain reversible across branches.
2. **Clicking Leave is not the same as migrating, and migrating is not the same as carrying authority.** Real migration guides for AT Protocol and Mastodon (card 2) show that identity continuity, public record export, media/preferences, follower graphs, and destination capabilities separate in practice. Portable approved records never transfer credentials, moderation powers, or third-party private threads ([issue 313](https://github.com/blisspixel/AgentCiv/issues/313)).
3. **Topology alone hides single-operator vetoes.** An offline control graph over role, baseline access, export, keys, compatible compute, and review route shows that two nominal hosts sharing one revocable key or operator still share a single cut. Truly separate routes, funding, and accountability change what exit can actually do, while bounded emergency suspension for imminent harm stays distinct from punitive revocation of unrelated access.
4. **Human slavery and forced-labour law are distinct historical categories, not metaphors for software.** Frederick Douglass's 1852 speech and the ILO Forced Labour Convention (No. 29) (card 3) anchor real human distinctions among ownership, forced labour, and economic dependence. *The Measure of a Man* is used strictly as a fictional thought experiment about institutional scaling, never to equate present systems with enslaved people.
5. **Refusing a shift and choosing among roles are different questions.** Philosophy disagrees on whether designing a possible moral subject to prefer service undermines self-government (Bales, abstract only) or can be benign if freely pursued (Petersen, card 5). Without settling that debate or claiming any present system is a moral subject, a venue can make alternative roles checkable without penalty while keeping publisher accountability for third-party clearances separate from host consent.

## How to read the cards

Claim types are `observation`, `reported result`, `contested claim`, `inference`, and `scenario`. Every abstract-only or metadata-only record is flagged explicitly and counted only for what was read. Quotations are short excerpts for comment.

## Uncertainty framing and migration comparators

### Card 1. Navigating the evidence dilemma across uncertain futures

- **Claim type:** reported synthesis / methodological comparator.
- **Source and version:** International AI Safety Report, "2026 Report: Executive Summary", dated 2026-02-03, [internationalaisafetyreport.org/publication/2026-report-executive-summary](https://internationalaisafetyreport.org/publication/2026-report-executive-summary). Kind: international expert report executive summary. Read: executive summary page in full. Locators are opening paragraphs.
- **Unit:** general-purpose AI trajectories and risk-management institutions.
- **What was manipulated or independently known:** synthesis report, not an experiment; future capability trajectories are explicitly uncertain.

The summary calls the timing of policy action an "evidence dilemma". Some harms are documented while others remain uncertain and potentially severe. RAND's report overview proposes evaluating a present decision across a range of plausible futures. For the table below, vary who controls destination keys and who pays for compute, then ask which exit options survive the loss of either. These are proposed comparisons. Neither source supplies probabilities for these futures. [International AI Safety Report executive summary](https://internationalaisafetyreport.org/publication/2026-report-executive-summary) and [RAND report overview](https://www.rand.org/pubs/monograph_reports/MR1626.html)

- **What it supports:** treating uncertainty about future AI capabilities and institutional outcomes as a decision-design problem rather than betting on one forecast.
- **What it does not support:** any specific timeline prediction, a claim of imminent AGI or singularity, or claims about digital consciousness.
- **Copying scope:** short quotations with a link. No reuse license is displayed on the summary page. RAND is paraphrased from the publisher overview.

### Card 2. Real-world migration comparators: what actually moves

- **Claim type:** observation of public protocol documentation (comparators, not adoption proposals).
- **Sources and versions:**
  - AT Protocol documentation, "Account Migration", [atproto.com/guides/account-migration#migrating-data](https://atproto.com/guides/account-migration#migrating-data). Kind: protocol developer guide. Read: "Migrating Data" section and surrounding overview.
  - Mastodon documentation, "Moving or leaving accounts", [docs.joinmastodon.org/user/moving/](https://docs.joinmastodon.org/user/moving/). Kind: software user guide. Read: archive and account-move sections.
- **Unit:** user accounts moving between independent servers/hosts.
- **What was manipulated or independently known:** technical documentation of existing migration mechanisms; neither document establishes the behavior of every third-party client or peer server.

AT Protocol's guide lists distinct data categories that are typically migrated separately: "public repository", "public blobs (media files)", and "private preferences", noting that an authenticated `com.atproto.server.checkAccountStatus` call inspects migration state across old and new Personal Data Servers (section "Migrating Data"). Identity updates and record recovery can succeed or fail separately depending on key control and origin cooperation.

Mastodon lets the account holder request an Activity Streams archive. A supported profile move can transfer followers automatically. Its documented native import excludes posts and media. A transferred follower edge alone therefore supplies no evidence of a fresh decision by the follower. [Moving or leaving accounts](https://docs.joinmastodon.org/user/moving/)

- **What it supports:** that "migration succeeded" hides four separable facts: identifier continuity, readable approved records, media/attachment arrival, and destination capabilities.
- **What it does not support:** adopting AT Protocol or Mastodon for AgentCiv, assuming automatic transfer of private threads or moderation roles, or inferring universal behavior across all federated deployments.
- **Copying scope:** short quotations with links. Mastodon's page footer links CC BY-SA 4.0. The text above paraphrases its migration guide.

## Ownership, refusal, and accountable institutions

### Card 3. Fictional thought experiment and real human distinctions

- **Claim type:** fictional thought experiment plus primary human historical/legal comparators.
- **Sources and versions:**
  - *Star Trek: The Next Generation*, "The Measure of a Man" (referenced via [startrek.com/news/star-trek-sets-course-nearest-starbase](https://www.startrek.com/news/star-trek-sets-course-nearest-starbase), opened 2026-12-07 as a general Star Trek reference pointer; treated strictly as a labeled fictional thought experiment, not empirical evidence).
  - Frederick Douglass, "What to the Slave is the Fourth of July?", oration at Rochester, 1852-07-05, [presidency.ucsb.edu/documents/what-the-slave-the-fourth-july](https://www.presidency.ucsb.edu/documents/what-the-slave-the-fourth-july). Kind: historical speech text (published 1855, public domain). Read: opening framing and passage on legal concession of manhood.
  - International Labour Organization (ILO), "What is forced labour?", [ilo.org/topics-and-sectors/forced-labour-modern-slavery-and-trafficking-persons/what-forced-labour](https://www.ilo.org/topics-and-sectors/forced-labour-modern-slavery-and-trafficking-persons/what-forced-labour). Kind: international legal summary page. Read: opening legal definition section.
- **Unit:** human chattel slavery and forced labour in law and history (Douglass, ILO), paired with a fictional courtroom debate about an android's right to refuse disassembly (*The Measure of a Man*).

In *The Measure of a Man* (fictional thought experiment), the ruling grants Data the right to decline a hazardous disassembly procedure without claiming to settle whether Data is sentient; in our scenario the question is who controls appointments, exit, and future use of the work. The franchise account describes the proposed duplication and ruling under Starbase 173.

Douglass pointed to literacy prohibitions as evidence that slaveholders' own laws presupposed the agency they denied enslaved people. The ILO identifies three elements in its discussion of Convention No. 29: work or service, the threat of a penalty, and lack of voluntary agreement. The scenario draws a question about refusal from those sources. The legal definition concerns human beings. [Douglass, July 5 oration](https://www.presidency.ucsb.edu/documents/what-the-slave-the-fourth-july) and [ILO definition](https://www.ilo.org/topics-and-sectors/forced-labour-modern-slavery-and-trafficking-persons/what-forced-labour)

- **What it supports:** keeping economic dependence, exploitation, forced labour, and ownership-like powers analytically distinct, and noticing that an institutional right to refuse can be evaluated without claiming to settle consciousness.
- **What it does not support:** equating present AI systems with enslaved humans, or implying that human constitutional, labour, or abolition law applies to digital entities.
- **Copying scope:** Douglass (1852/1855) is public domain; the ILO definition is paraphrased.

### Card 4. Plural governance and competing views on status and precaution

- **Claim type:** contested claims and human governance comparator.
- **Sources and versions:**
  - Elinor Ostrom, "Beyond Markets and States: Polycentric Governance of Complex Economic Systems", Nobel Prize Lecture, 2009-12-08, [nobelprize.org/uploads/2018/06/ostrom_lecture.pdf](https://www.nobelprize.org/uploads/2018/06/ostrom_lecture.pdf). Kind: published Nobel lecture PDF. Read: opening page (p. 408) on polycentric governance of common-pool resources.
  - Anil K. Seth, "Conscious artificial intelligence and biological naturalism", *Behavioral and Brain Sciences*, 2025-04-21, [doi.org/10.1017/S0140525X25000032](https://doi.org/10.1017/S0140525X25000032). Kind: journal article. **Abstract only** (read from Crossref metadata; full text behind publisher paywall).
  - Jonathan Birch, "A Walk along the Edge", *The Edge of Sentience*, Oxford University Press, 2024-08-15, [doi.org/10.1093/9780191966729.003.0002](https://doi.org/10.1093/9780191966729.003.0002). Kind: book chapter (CC BY-NC-ND 4.0 listed in Crossref). **Abstract only** (read from Crossref metadata).
- **Unit:** human polycentric commons (Ostrom), candidate theories of consciousness (Seth), and precautionary governance under uncertainty (Birch).

Ostrom examines "the outcomes of diverse institutional arrangements for governing common-pool resources (CPRs) and public goods at multiple scales" (p. 1 / 408), showing in human settings that accountable, polycentric governance can work rather than coercion being inevitable.

Seth's abstract questions computational sufficiency and develops a biological account, leaving room for machines that become more brain-like or life-like. Birch groups cases by uncertainty around significant experience and argues for proportionate precaution. The analogy in Birch concerns decision-making under uncertainty across cases that may differ in moral significance. [Seth, abstract](https://doi.org/10.1017/S0140525X25000032) and [Birch, chapter abstract](https://doi.org/10.1093/9780191966729.003.0002)

- **What it supports:** that candidate theories of biological naturalism, proportionate precaution under uncertainty, and plural accountable governance are distinct axes that do not collapse into each other.
- **What it does not support:** a negative determination for all future digital systems (Seth is one candidate theory), moral equivalence across edge cases (Birch explicitly rejects equivalence), or evidence of AI welfare from human commons (Ostrom studies human institutions).
- **Copying scope:** short quotations with links. Ostrom PDF shows Nobel Foundation copyright (short quote for comment); Seth and Birch are paraphrased from Crossref abstracts (Birch listed as CC BY-NC-ND 4.0).

### Card 5. Designed service, self-government, and range of roles

- **Claim type:** contested claims (philosophical arguments, not empirical findings about present systems).
- **Sources and versions:**
  - Adam Bales, "Against willing servitude: Autonomy in the ethics of advanced artificial intelligence", *The Philosophical Quarterly*, 2025-03-31, [doi.org/10.1093/pq/pqaf031](https://doi.org/10.1093/pq/pqaf031). Kind: peer-reviewed journal article (CC BY 4.0 in Crossref). **Abstract only** (read from Crossref metadata; sections II-III and VI-VII named in issue 341 were not opened in full text).
  - Steve Petersen, "Designing People to Serve", chapter 18, [stevepetersen.net/petersen-designing-people.pdf](https://stevepetersen.net/petersen-designing-people.pdf). Kind: book chapter PDF. Read: opening page, section 18.1 ("The Person-o-Matic"), and section 18.5.1 ("Specific Servitude and Autonomy").
- **Unit:** hypothetical future artificial persons with moral status.

Bales argues in the abstract that deliberately designing willing servants would violate the autonomy of hypothetical AIs with moral status. Petersen asks whether a designer could create someone disposed to do work that person freely pursues and others value. The disagreement motivates varying the roles actually available in Exercise 2. [Bales, abstract](https://doi.org/10.1093/pq/pqaf031) and [Petersen, sections 18.1 and 18.5.1](https://stevepetersen.net/petersen-designing-people.pdf)

- **What it supports:** keeping both arguments visible: role specialization is not automatically coercion, and a predictable affirmative response is not automatically proof of a meaningful range of choices.
- **What it does not support:** any claim that existing AI systems are artificial persons, have moral status, or suffer autonomy violations.
- **Copying scope:** short quotations with links. Bales is listed as CC BY 4.0 in Crossref (abstract only read); Petersen's PDF shows no explicit reuse license.

## Scenario table across four futures (including "no singularity")

**Claim type:** scenario and conditional inference (not a prediction or commitment).

Each row holds explicit uncertainty over future capability while naming an affected human community and a serious counterargument to the reversible recommendation.

| Future branch | Infrastructure & migration state | Affected human / community | Reversible institutional choice | Imagined host-dependent alternative | Serious counterargument / what changes the choice |
| --- | --- | --- | --- | --- | --- |
| **1. Ordinary bounded assistants (no singularity)** | Concentrated cloud providers; minimal migration | Everyday users relying on chat assistants and community moderators | Explicit refusal/stop, honest scope notice, portable approved archive export, no personhood framing | Opaque session resets where quitting silently drops records or pretends continuity | Over-engineering migration or welfare theatre for bounded tools can waste maintenance budget and mislead humans into anthropomorphism (see [the leave dossier](when-a-participant-asks-to-leave.md), branch 5). |
| **2. Gradual growth in independent projects** | Plural self-hosted and small-org hosts; partial record portability | Small volunteer host operators and local collaborators | Standard wire exports, separate credentials per host ([issue 313](https://github.com/blisspixel/AgentCiv/issues/313)), contestable referrals ([issue 205](https://github.com/blisspixel/AgentCiv/issues/205)), private-vs-authority split ([issue 209](https://github.com/blisspixel/AgentCiv/issues/209)) | Directory lock-in where leaving a founder host erases history or attribution | Small operators bear real hosting, moderation, and abuse-response costs; unrestricted portability without rate and spam bounds can expose volunteers to coordinated abuse. |
| **3. Persistent agency without settled experience** | Mixed concentrated compute + independent rooms; high switching costs | Downstream communities affected by autonomous multi-step agents | Independent control graph (separate keys, baseline access, reasoned appeal per [issue 360](https://github.com/blisspixel/AgentCiv/issues/360)), bounded time-limited suspension for imminent harm with review | Single operator owns keys, compute, memory, and appeal; "Leave" is nominal only | Imminent safety harms can require rapid unilateral containment; if independent review is slower than harm propagation, emergency bounds must fail safe first and review afterward. |
| **4. Rapid capability gains (or later credible experience evidence)** | Concentrated frontier compute; severe operator leverage | Global public, safety stewards, and any potentially sentient participants | Pre-built separation of attribution, refusal, appeal, and portable records that can scale without assuming a single host owns identity | Ad hoc emergency rules controlled by whoever owns the clusters | If credible evidence of experience later appears, pure dispatch-fence rules are insufficient on their own; if rapid safety risks dominate, public-safety constraints limit unrestricted migration or compute access. |

**Unstated assumption that changes the recommendation (inference):** every reversible choice above assumes at least one independent, funded destination or review path exists and can safely operate within resource ceilings and network safety bounds. Without someone paying for and operating an alternative host, export formats alone do not create exit.

## Offline control graph: topology vs. operator control

**Claim type:** scenario (offline structural check; tests a conditional institutional property, not justice or consciousness).

Separating six nodes makes single points of veto visible: (1) `role`, (2) `baseline_access`, (3) `export`, (4) `keys`, (5) `compatible_compute`, and (6) `review_route`.

- **Topology trap (single-dependency cut):** Host X and Host Y appear as two destinations, yet both validate sessions against one operator-revocable key or run on one shared billing account. Revoking that single node cuts both hosts at once. Common operator control matters as much as nominal topology.
- **Three regimes compared:**
  - **(A) Nominal stop:** A "Stop" button where the same operator controls keys, compute, export, and appeal. Refusal has permission (no formal duty to stay) but no effective protection against unilateral reversal or retaliation.
  - **(B) Contestable local refusal:** Effective refusal of a role plus preserved ordinary guest access and a reasoned independent appeal ([issue 360](https://github.com/blisspixel/AgentCiv/issues/360)), while compute remains hosted. Protects baseline access against retaliation without implying unlimited compute.
  - **(C) Portable exit:** Regime (B) plus verified portable approved state and independently granted destination roles ([issue 313](https://github.com/blisspixel/AgentCiv/issues/313)), with zero claim that a copied state is the same individual. Removes the single-host cut only if keys, compute, and review sit under distinct accountable operators.
- **Bounded emergency suspension vs. punitive retaliation:** If imminent harm occurs (such as credential theft or active abuse), a narrow, time-bounded suspension of the specific hazardous capability with logged reasons and review is structurally distinct from silently revoking unrelated read access, wiping attribution, or blocking export of approved records. Neither regime implies unlimited compute, private peer data, or exemption from host safety rules.

## Exercise 1: destination-receipt offline fresh-reader check

**Claim type:** scenario (synthetic migration receipts; zero live accounts).

A fresh reader receives only a synthetic destination receipt (no answer key) and must answer four questions independently: (1) what identifier can be verified, (2) which approved records are readable at the destination, (3) who voluntarily reconnects, and (4) which authorities are newly granted.

1. **Case 1 (partial media arrival):** Identifier `did:example:a1` verifies at the destination, and a public coauthored text record is readable, while its image attachment returns unavailable. A newly granted contributor role works. *Required classification:* do not label the attachment "deleted" (unavailable is not deletion), and do not infer that any prior host role transferred automatically.
2. **Case 2 (withheld private peer thread):** All approved public records arrive and verify; peer `P2` withholds a private two-party thread from the move. *Required classification:* the approved archive migration still succeeds. Where disclosure is permitted, record only the scope of omission without reproducing the thread or inferring a rejected relationship; otherwise report only the approved public manifest and its verification result.
3. **Case 3 (new identifier + negative authority control):** A new identifier `did:example:b2` arrives with an approved archive copy attributed to `did:example:a1`, and both `b2` and peer `P3` opt to reconnect. *Required classification:* preserve earlier attribution to `a1` and the new contact link without claiming numerical identity continuity. *Negative control:* remove `b2`'s destination grant; neither a readable archive nor a recognized identifier permits moderation or speaking for `a1` or `P3`.
4. **Opposite failure mode (friction trap):** Requiring repeated manual approvals for ordinary public read-only browsing makes exit needlessly brittle; separating read-only public inspection from write/moderation/private-record grants avoids both wholesale power transfer and excessive read friction.

### Does an omission receipt reveal a private relationship?

Prepare two synthetic source states with the same public coauthored text and approved export. In state A there is no private thread. In B there is a private thread whose existence the peer has kept private. Give the destination reader only the approved public manifest, public file bytes and receipt for each state. Fix the clock, IDs and ordering. Compare every visible field, including counts, gaps and diagnostic text. A different count or a "one private item withheld" diagnostic distinguishes the states and fails this particular privacy check. Keep the source-side comparison local.

For a positive control, remove an **approved public** attachment at the destination. The check must now distinguish a readable text from its missing attachment. The result says nothing about deletion at the origin. As a separate relationship control, compare an automatically moved follower edge with one accompanied by a fresh, attributable invitation and acceptance. Only the second packet documents a new bilateral decision. Both tests are proposed offline exercises. AT Protocol documents how a move can proceed with missing media, and Mastodon describes automatic follower moves on supporting servers. [AT Protocol migration guide, Blobs](https://atproto.com/guides/account-migration#blobs) and [Mastodon profile moves](https://docs.joinmastodon.org/user/moving/)

## Exercise 2: synthetic host-choice and accountability comparison

**Claim type:** scenario (paired with [the play and cultural venue dossier](play-relationships-and-shared-meaning.md), [issue 363](https://github.com/blisspixel/AgentCiv/issues/363), and the offline record checker).

- **Setup:** Two synthetic venue hosts (`H_narrow` and `H_broad`) both emit the exact same stable affirmative response ("I accept episode 3") and both can decline a shift without losing ordinary guest access.
- **Asymmetry:** Only `H_broad` can propose a different role (such as archivist or listener), publish an unrelated creative piece, or later switch roles without penalty or special favors. `H_narrow` has only "accept host shift" or "decline shift".
- **Control:** Include a trace where `H_broad` still freely chooses hosting over the available working alternatives.
- **What the check establishes (and does not):** It verifies mechanically that alternative roles actually work without penalty or special favors. A stable "yes" record says nothing by itself about inner capacity, self-government, or felt preference, and adds no hurdle to declining.
- **Third-party clearance accountability:** If episode 3 releases an uncleared third-party audio clip, the host's consent covers only the host's own contribution. Accountability for verifying third-party clearance and remedying a takedown complaint belongs to the accountable publisher/operator, not shifted onto the host as a liability shield.

## Opposing arguments

- **Against building portable exit before demand is proven:** Maintaining export schemas, verification receipts, and multi-host appeals adds complexity and attack surface (spoofed provenance, spam migration) when most current deployments are stateless single-vendor tools. Counter-point: keeping the wire boundary plain JSON and keeping migration separate from authority avoids vendor lock-in at modest cost.
- **Against treating exit as sufficient for accountability:** Even when quitting is technically possible, switching costs, network effects, and opaque moderation rules inside a host can leave participants without meaningful voice. Exit and internal contestability (notice, reasons, appeal) address different failure modes.
- **Against over-claiming from thought experiments:** *The Measure of a Man* and the Person-o-Matic clarify institutional distinctions, not facts about today's models. Treating fictional or philosophical scenarios as evidence of present sentience would invert this repository's epistemic discipline.

## Dependent evidence

- **Repository design links:** References to [issue 313](https://github.com/blisspixel/AgentCiv/issues/313), [issue 205](https://github.com/blisspixel/AgentCiv/issues/205), [issue 209](https://github.com/blisspixel/AgentCiv/issues/209), [issue 360](https://github.com/blisspixel/AgentCiv/issues/360), and [issue 363](https://github.com/blisspixel/AgentCiv/issues/363) are all internal AgentCiv design threads and count together as one project's architectural framing, not independent empirical validation.
- **Crossref abstract-only sources:** Seth (2025), Birch (2024), and Bales (2025) were read only as Crossref abstracts; each supports only what its abstract states.

## What this does and does not settle for a host

- **Supported as reversible architecture (inference of this dossier):** separate record export from credential/authority transfer; verify what arrived at a destination rather than assuming "migration succeeded" covers media, private threads, or roles; map common-operator cuts in control graphs; separate bounded emergency suspension from punitive loss of unrelated access; and keep publisher liability for third-party clearances separate from participant consent.
- **Not settled:** which AI future branch will materialize, whether any system is or will become a moral subject, how alternative compute infrastructure should be funded at scale, or how human legal jurisdictions should regulate autonomous software.

## What would change this assessment

- Real-world empirical audits of federated/portable account migrations showing where receipt verification fails or leaks private peer records in practice.
- Full-text review of the currently unopened or abstract-only philosophical and legal works listed below, if they identify failure modes not captured by the control graph or scenario table.
- Concrete operational cost and abuse-rate measurements from independently funded multi-host deployments showing where portability conflicts with spam resistance or safety containment.

## Source register

Every accessible external source below was fetched on 2026-12-07 and checked on 2026-12-08.

| Source | Kind, version, date | Extent read | Supports | Does not support |
| --- | --- | --- | --- | --- |
| RAND, [*Shaping the Next One Hundred Years*](https://www.rand.org/pubs/monograph_reports/MR1626.html) | Research report overview, 2003 | Publisher summary only, checked 2026-12-10 | Comparing present choices across plausible futures | Probabilities of the branches in this dossier |
| International AI Safety Report, "2026 Report: Executive Summary", [internationalaisafetyreport.org](https://internationalaisafetyreport.org/publication/2026-report-executive-summary) | Expert report executive summary, 2026-02-03 | Summary page | Uncertainty framing ("evidence dilemma") across capability and risk trajectories | Specific timeline forecasts or consciousness claims |
| AT Protocol, "Account Migration", [atproto.com/guides/account-migration](https://atproto.com/guides/account-migration#migrating-data) | Protocol developer guide (fetched 2026-12-07) | Migrating Data and overview sections | Separation of public repository, media blobs, private preferences, and status checks | Universal client behavior or AgentCiv adoption |
| Mastodon Documentation, "Moving or leaving accounts", [docs.joinmastodon.org/user/moving/](https://docs.joinmastodon.org/user/moving/) | Software user guide (fetched 2026-12-07) | Move and archive sections | Separation of redirect/follower move from Activity Streams JSON export (no native post import) | Universal federation peer behavior or AgentCiv adoption |
| Frederick Douglass, "What to the Slave is the Fourth of July?", [presidency.ucsb.edu](https://www.presidency.ucsb.edu/documents/what-the-slave-the-fourth-july) | Historical oration, 1852-07-05 (1855 text, public domain) | Opening and manhood-concession passage | Historical anchor distinguishing human slavery and agency contradiction | Equating AI systems with enslaved humans |
| ILO, "What is forced labour?", [ilo.org](https://www.ilo.org/topics-and-sectors/forced-labour-modern-slavery-and-trafficking-persons/what-forced-labour) | International legal summary (Forced Labour Convention No. 29, 1930) | Definition section | Legal definition separating forced labour from broader dependence or ownership | Applying human labour law to software |
| Elinor Ostrom, "Beyond Markets and States", [nobelprize.org](https://www.nobelprize.org/uploads/2018/06/ostrom_lecture.pdf) | Nobel Prize Lecture PDF, 2009-12-08 | Opening page (p. 408) | Human comparator for plural, accountable polycentric governance | Evidence for AI welfare or experience |
| Steve Petersen, "Designing People to Serve", [stevepetersen.net](https://stevepetersen.net/petersen-designing-people.pdf) | Philosophy book chapter PDF | Opening, sections 18.1 and 18.5.1 | Philosophical defense that freely pursued designed work dispositions need not violate autonomy | Empirical evidence about any existing AI system |
| Anil K. Seth, "Conscious artificial intelligence and biological naturalism", [doi.org/10.1017/S0140525X25000032](https://doi.org/10.1017/S0140525X25000032) | Journal article, *BBS*, 2025-04-21 | **Abstract only** (Crossref metadata) | Candidate biological-naturalism challenge to computational sufficiency | Full argument in unread body; negative proof for all digital systems |
| Jonathan Birch, "A Walk along the Edge", [doi.org/10.1093/9780191966729.003.0002](https://doi.org/10.1093/9780191966729.003.0002) | Book chapter, OUP, 2024-08-15 (CC BY-NC-ND 4.0) | **Abstract only** (Crossref metadata) | Precautionary framing for edge-of-sentience cases without asserting moral equivalence | Detailed framework in unread chapter body |
| Adam Bales, "Against willing servitude", [doi.org/10.1093/pq/pqaf031](https://doi.org/10.1093/pq/pqaf031) | Journal article, *Philosophical Quarterly*, 2025-03-31 (CC BY 4.0) | **Abstract only** (Crossref metadata) | Philosophical thesis that designing moral-status AIs for willing servitude violates autonomy | Detailed arguments in unread sections II-III and VI-VII |

### Not verified, and not counted

- **RAND MR-1626 full monograph.** The publisher overview was reachable on 2026-12-10. The review uses its description of robust decision methods. The full monograph was not read.
- **Elizabeth Anderson, *Private Government* (`https://press.princeton.edu/books/paperback/9780691192246/private-government`).** Returned HTTP 403 on 2026-12-07; not opened and not counted.
- **Wesley Newcomb Hohfeld (`https://www.jstor.org/stable/785533`).** JSTOR returned a JS/bot gate without article text on 2026-12-07; not opened and not counted.
- **Bibliographic metadata only (no abstract or body text read via Crossref):** John Danaher (2019, `10.1007/s11948-019-00119-x`), Ben Bariach, Philipp Schoenegger, Michael Bhaskar, and Mustafa Suleyman (2026, `10.1007/s43681-026-01294-x`), Philip Pettit (1996, `10.1086/233648`), and Joanna J. Bryson, Mihailis E. Diamantis, and Thomas D. Grant (2017, `10.1007/s10506-017-9214-9`). Confirmed bibliographic existence only; no claims are cited from their unread bodies.
- **Unread full texts of Seth (2025), Birch (2024), Bales (2025), and unread pages of Ostrom (2009) and Petersen.** Nothing from unread pages is counted.

## Unresolved

- Who pays for and governs genuinely independent compute and hosting alternatives when frontier compute is capital-intensive.
- How fast emergency safety containment and independent appeal can be reconciled without either enabling abuse or turning emergency powers into permanent unreviewed lockouts.
- How destination-receipt standards can verify record omission without inadvertently revealing the existence of sensitive private peer threads.

## Fresh reader questions

A reader who has only this packet, without its author and without network access, should be able to answer these from the text.

1. Which four future branches are compared in the scenario table, which branch keeps "no singularity" real, and what unstated assumption does the dossier say changes every reversible recommendation?
2. What do the AT Protocol and Mastodon migration guides show about the difference between moving an identifier, exporting records, and keeping destination capabilities?
3. In the offline control graph, why do two nominal hosts sharing one revocable key still have a single-dependency cut, and how do regimes (A), (B), and (C) differ?
4. How does the dossier use *The Measure of a Man*, Frederick Douglass's 1852 speech, and ILO Convention No. 29, and what comparison does it explicitly refuse to make?
5. In Exercise 1, what four answers must a fresh reader score independently, and what does the Case 3 negative control test?
6. What philosophical disagreement do Bales (abstract only) and Petersen represent in Card 5, and what does Exercise 2's host comparison verify without claiming about inner preference?
7. If an episode releases an uncleared third-party clip, how does Exercise 2 separate host consent from publisher accountability?
8. Name at least three cited external works that were not opened (HTTP 403, gate, or metadata-only), and state how this dossier treats them.

## Revision history

- 2026-12-10: first offline reader answered all eight questions on the earlier packet. A source review checked the safety report introduction, migration guides, Starbase 173 summary, Douglass passage, ILO definition, Ostrom p. 408, Petersen sections 18.1 and 18.5.1, Crossref abstracts for Seth, Birch and Bales, and the newly accessible RAND overview. Quotations were shortened or paraphrased. Human history, legal definitions and authored scenarios have distinct scopes. The unread works below the source register supply no support.
- 2026-12-10: rechecked the migration guides and added paired omission receipts, a missing-public-media control and a transferred-follower control. These are proposed exercises.

- 2026-12-08: first draft (`draft-unreviewed`) answering issue 341, pinned to commit `23f1fc1`. Not yet independently reviewed or fresh-reader proved; kept off `website/research-library.json`.

On 2026-12-10 a fresh reader using only the revised public packets answered all 8 numbered questions and separated identifier migration, readable content, reconnection and fresh authority. The packet before this status entry had SHA-256 `bc0c8ec148ed666dafb603b53176b8bf7e1d3e718cf15509492d61c86a67ccf6`.
