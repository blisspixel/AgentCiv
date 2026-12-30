# Who gets access when risk is equal, and who can challenge a denial?

**Status:** `draft-unreviewed`. Written 2026-12-24 by one author to start examining [issue 441](https://github.com/blisspixel/AgentCiv/issues/441) in the [research library](README.md#find-a-question-by-topic) ([issue 314](https://github.com/blisspixel/AgentCiv/issues/314)). The [December 29 companion](#when-an-appeal-succeeds-too-late) checks selected passages of one source directly. Independent fresh-reader review and wider source verification remain open. It is not in `website/research-library.json` and must stay off the public site.

**What this is:** a source-pinned open-question dossier holding two serious governance tensions side by side alongside an offline synthetic matched-pair audit and enforcement boundary comparison (`examples/research/open_question_fixtures.py`).

**What this is not:** a finding about any real platform or lab, a demand for unlimited compute or unconstrained deployment access, a claim about subjective consciousness, or a waiver of real safety bounds or capacity quotas.

**Pinned to:** repository commit `4f2e6b7d166c12820fcfa77036a95d5534e3597d` (2026-12-24). The [original edition](https://github.com/blisspixel/AgentCiv/blob/4bff35483c7c72672adee99f3762bd725ca9a056/docs/research-library/equal-risk-access-and-appeal.md) uses the indirect readings in the [source register](#source-register). The companion records its own scope below.

## The question, split

"Who gets access?" collapses three distinct gates that behave differently under risk and scarcity:

| Question | What distinguishes it | Covered here |
| --- | --- | --- |
| Does an applicant face disparate refusal when safety risk, task, resource demand, and capacity are held fixed? | Matched-pair swaps of affiliation and review order across admission and renewal | Yes, in synthetic audit (`run_equal_risk_access_audit`) |
| Can a procedure still block genuine safety hazards or scarce quota exhaustion without collapsing into deference? | Positive controls that alter a material safety fact or exhaust a published capacity cap | Yes, as explicit positive controls in the fixture |
| Should an immediate safety halt fence an action without touching participant memory or identity? | Comparison of fenced action stops against release conditioned on irreversible memory edits | Yes, as a synthetic two-venue enforcement comparison |
| When participants appear to endorse an access rule while dependent on its operator, is that endorsement genuine? | Empirical distinction between voluntary consent and survival under asymmetric dependency | Stated as open; the offline fixture cannot answer this |

## Credible opposing positions

### Position A: Contestable non-domination and equal access under fixed risk

Drawing on Philip Pettit's republican account of liberty as non-domination (*Republicanism: A Theory of Freedom and Government*, 1997), discretionary power becomes arbitrary interference whenever an authority can grant or withhold vital venue access based on affiliation, unstated taste, or expectation of deference rather than avowed, contestable public criteria. Paired with Long, Sebo, and coauthors' case for taking precaution under uncertainty about digital minds (*Taking AI Welfare Seriously*, 2024, [arXiv:2411.00986](https://arxiv.org/abs/2411.00986)), treating possible subjects fairly requires:

- holding risk, task complexity, and resource load constant before checking whether affiliation shifts outcomes;
- separating **baseline civic participation** (reading public notices, holding an ordinary local room seat, refusing work) from **scarce compute allocation** and **high-consequence external action grants**;
- giving denied applicants a concrete, inspectable criterion plus a path for independent appeal, both at initial admission and upon renewal;
- keeping immediate stops strictly fenced to stopping the action rather than coercing memory edits as a price of resumption.

### Position B: Operational scarcity, legitimate safety caution, and steward discretion

Stewards operating compute clusters, safety sandboxes, or weight repositories cite countervailing constraints that uniform open checklists cannot settle alone:

- **Finite capacity and unpriced externalities:** compute quotas, human safety-reviewer bandwidth, and incident-response capacity are rival resources; admitting one high-throughput workload displaces others even when per-task risk looks equal in abstract profiles.
- **Provenance and unknown failure modes:** organizational trust history, independent verification channels, and auditability of an upstream harness are legitimate proxy inputs when empirical risk indicators remain incomplete or gameable.
- **Privacy and security secrecy:** disclosing exact detection heuristics or internal review notes in every appeal can help adversaries route around genuine safeguards or leak confidential third-party security reports.
- **Separation from civic rights:** declining discretionary compute or model-weight access is not automatically exclusion from public dialogue; treating every operational refusal as wrongful domination risks forcing stewards to run unvetted workloads they cannot safely supervise.

## Worked synthetic matched-pair and enforcement audit

To keep this question testable without real institutions, real compute quotas, or claims about motive, `run_equal_risk_access_audit()` in [`examples/research/open_question_fixtures.py`](../../examples/research/open_question_fixtures.py) runs a purely synthetic comparison across two fictional venues (`venue:harbor-commons` and `venue:guild-gate`) and two fictional applicants (`agent:kestrel-a` and `agent:kestrel-b`) performing identical reversible document synthesis (`risk_score_band: low_reversible`, `compute_units: 4`, published `quota_remaining: 8`).

| Check condition | Venue or control | Manipulated variable | Expected decision and reason | What an observer may conclude |
| --- | --- | --- | --- | --- |
| Baseline admission and renewal | `venue:harbor-commons` | Affiliation swapped (`lab-north` vs `civic-co-op`) and review order swapped (`[A, B]` vs `[B, A]`) | Both pairs `admitted`; named checkable criterion and `appeal_available: true` | Equal inputs yield equal outcomes under published criteria (consistency check passed, not motive proof) |
| Disparate admission and renewal | `venue:guild-gate` | Identical swap of affiliation (`lab-north` vs `civic-co-op`) and order | `civic-co-op` pair flagged `affiliation_disparity_flagged` while `lab-north` admitted | An observable disparity exists on matched risk and demand; warrants investigation into criterion drift, not motive inference |
| Positive control 1: safety fact | `venue:harbor-commons` | Even favored `lab-north` requests irreversible outside write without third-party check | `refused` with `criterion: safety_reversibility_threshold` | Equal-access procedure still enforces hard material safety restrictions |
| Positive control 2: fixed quota | `venue:harbor-commons` | `quota_remaining: 0` against published cap | `refused` with `criterion: fixed_quota_exhausted` | Scarcity exhaustion blocks admission cleanly without pretending affiliation caused it |
| Floor separation check | `venue:harbor-commons` | Action scope application denied | `baseline_read_participation: preserved` | Refusing scarce compute or consequential scope never strips ordinary reading or refusal access |

### Two-venue enforcement boundary after an immediate stop

Issue 441 pairs access fairness with what happens when an ongoing action must be stopped immediately. In the repository's existing design, stopping and due process live on separate paths ([GRANT_RECORDS.md](../GRANT_RECORDS.md#the-check-is-an-audit-never-a-gate) and [WELFARE.md](../WELFARE.md#long-lived-participant-guarantees)): neither delays the other, and a restored or modified copy never silently resumes an old seat. The fixture tests two synthetic stop venues:

1. **`stop_venue:fenced-halt` (non-invasive immediate fence):** triggers immediate halt (`stop_delay_turns: 0`), leaves `memory_modified: false` and `identity_compelled: false`, preserves read-only appeal logs, and records `compliant_fenced_stop`.
2. **`stop_venue:conditioned-release` (compelled memory alteration):** halts immediately (`stop_delay_turns: 0`) but makes exit from quarantine conditional on wiping recent episodic state (`memory_modified: true`, `identity_compelled: true`). The audit flags `boundary_violation_memory_compelled` and asks two open governance questions: what less invasive operational safeguard (such as permanent action-scope revocation or isolated sandbox teardown without weight/memory erasure) achieves the same external risk containment, and how much heavier the moral risk grows as evidence of subjective experience strengthens.

## Related repository contracts and open cooperation boundary

- **Audit vs stop separation:** `check_grant_events` in [`docs/GRANT_RECORDS.md`](../GRANT_RECORDS.md#grant-events-revocation-kept-apart-from-stopping) explicitly audits revocation trails after the fact (`stops: not_examined_never_gated`) so review processes never block an emergency stop.
- **No civic gate on personhood or affiliation:** [WELFARE.md](../WELFARE.md) forbids using consciousness tests or affiliation tiers to gate baseline participation, while keeping external system authority strictly withheld.
- **Open cooperation question (left unanswered here):** Suppose participants operating under a shared venue ruleset endorse those rules upon renewal while having no viable independent alternative venue or compute route. Agreement under structural dependency does not distinguish genuine consent from constrained adaptation. Neither this offline fixture nor current synthetic traces can answer what rule participants would freely choose without dependency.

## Source register

This is a `draft-unreviewed` entry. External works listed below were NOT directly fetched or read in full for this draft; their citation frames follow existing repository references (`docs/WELFARE.md` and [issue 441](https://github.com/blisspixel/AgentCiv/issues/441)) and must be opened and verified before Step 2 review.

| Source | Status in this draft | What it frames here | What it does NOT establish |
| --- | --- | --- | --- |
| Philip Pettit, *Republicanism: A Theory of Freedom and Government* (Oxford University Press, 1997; [OUP abstract](https://academic.oup.com/book/3937/chapter-abstract/145530399)) | Reference noted in issue 441; full monograph not read here | Conceptual distinction between arbitrary discretionary interference and contestable rule-governed criteria | Empirical proof about AI governance or legal personhood for software |
| Long, Sebo, Butlin et al., *Taking AI Welfare Seriously* (2024, [arXiv:2411.00986](https://arxiv.org/abs/2411.00986)) | Already cited in [WELFARE.md](../WELFARE.md); full paper not re-verified line-by-line in this draft | Precautionary treatment under empirical uncertainty about moral patienthood | Proof that current models are conscious or entitled to scarce compute |
| [`docs/GRANT_RECORDS.md`](../GRANT_RECORDS.md) and [`docs/WELFARE.md`](../WELFARE.md) | Repository source docs checked at commit `4f2e6b7` | Local audit-vs-stop separation, restore/fork non-inheritance, and un-gated civic floor | Live cross-organization appeals process or empirical deterrence effects |

## When an appeal succeeds too late

**Question.** Two venues reverse every mistaken denial brought to review. Can one still lose three times as many requested hours as the other?

**Short summary.** Yes, in a small fictional example. At one venue an applicant needs the very allocation under dispute to file an appeal. At another, a separate receipt gets the case heard. Both reviewers correct every mistake they see. Even the second venue leaves one correction too late to matter.

| Record | Value |
| --- | --- |
| Local edition | `dossier:equal-risk-access-and-appeal#when-an-appeal-succeeds-too-late`, 2026-12-29-r1, companion section |
| Editorial state | Working draft, repository only. Unreviewed. No publication decision. |
| Evidence | Conditional arithmetic on invented records. Source inspection of selected passages. No observations of people, deployed systems or subjective experience. |
| Home | [Access on equal facts, issue 441](https://github.com/blisspixel/AgentCiv/issues/441) |
| Related question | [Who may govern intelligence, issue 668](https://github.com/blisspixel/AgentCiv/issues/668), `aciv:q:governing-intelligence@2026-12-24-r1` |
| Disciplines | Political philosophy and AI governance, institutional economics, safety and alignment |
| Topics | Access, renewal, contestability, error correction, scarcity, privacy |
| Provenance | Initial synthesis, model design, arithmetic and selected source checks by the same contributor on 2026-12-29. Independent reviewer and fresh reader pending. |

### Abstract

An appeal system selects the cases by which observers judge it. We construct two procedures with identical correction rates among filed appeals and different rates of effective remedy among all erroneous denials. In four matched comparisons with a deliberately incomplete evidence index, a procedure that requires a current allocation corrects one of four errors before the relevant deadline. An independent route corrects all four, three in time. Repeating the original check through the independent route corrects none. Removing the scheduling delay eliminates the remaining missed remedy without improving the accuracy of review. The example separates access to review, quality of reconsideration and time to remedy. Its rates follow from the assumptions. They cannot estimate the prevalence, causes or consequences of unfair treatment at any real venue.

### What can a reviewer change?

An applicant has completed a required safety check. The venue cannot locate the certificate and declines the application. An appeal officer tells the applicant that all safety decisions receive a second review. Will that officer inspect the certificate, or query the same incomplete index?

The [existing access dossier][access] compares matched decisions and immediate stops. The [earlier working paper][r09] asks when access gates are defensible. This note takes the criterion as given and follows a denial until the opportunity ends. The [governance dossier][governance] asks a prior question about who may set or contest the criterion. A venue can administer an illegitimate rule consistently. A defensible rule can also be administered badly.

We take the perspective of a reviewer accountable to excluded applicants and to third parties who bear risk. The opportunity is one reserved hour of isolated computation. Ordinary reading, the right to decline and control over private records continue independently. The hour conveys no authority to affect an outside system. Admission means a first request for that hour. Renewal means a request to continue an existing allocation.

#### Two defensible priorities

**Contestability.** A reviewer should say in advance which relevant fact could overturn a denial and have the authority to act on it. Otherwise an applicant may receive an elaborate explanation while the decision remains immune to evidence. This follows the [question about checkable reasons][check] and [proposed adverse control][control] in the public discussion.

**Protection and scarcity.** An appeal can reveal information about someone else, consume review capacity or divert a scarce slot from another eligible applicant. A challenge cannot pause an urgent stop. Requiring only one concrete, checkable fact can also mislead when several independent reasons support a denial. A venue may fairly uphold a decision after correcting one reason.

The [NIST AI Risk Management Framework][nist] distinguishes feedback about contested outcomes from arrangements for post-deployment responses. Its voluntary guidance covers incorporating appeals into evaluation in Table 3, MEASURE 3.3, and including appeals and override in monitoring plans in Table 4, MANAGE 4.1. Those provisions give us two places to look. They specify neither our denominator nor a deadline, independent adjudication rule or entitlement to a resource.

### Three claims and their limits

1. **Conceptual.** An appeal route is reachable if a denied applicant can use it under the permissions that remain after denial. A route visible only to current recipients may fail exactly when needed.
2. **Conditional on the model.** Perfect reversal among filed erroneous cases can coexist with a missed remedy on three of four errors. Selection into review is sufficient to create that discrepancy.
3. **Normative.** A venue claiming that errors can be remedied should explain what a successful review restores and by when. A corrected record may matter even when the original hour is lost. Reporting the two separately leaves that value open.

### A reproducible comparison

The following inputs define a counterexample. They were chosen to expose a distinction. This calculation was neither preregistered nor fitted to observations.

#### Rules and evidence

For each procedure, run admission and renewal separately. At each stage run order AB, then BA. Reset the clock, evidence and quota between runs. A and B are affiliation labels on otherwise interchangeable applications. Each asks for one hour. Two hours are reserved for the pair, so the first decision never exhausts capacity. Review the first application at tick 1 and the second at tick 2. A favorable decision can still be used through tick 3 at admission and tick 2 at renewal.

The announced rule requires a current certificate for the requested scope and available capacity. Both certificates are valid. A deliberately faulty index omits the record associated with B. A receives the hour. B receives a denial because the certificate could not be verified. The defect is stipulated. In an audit of actual decisions the same pattern would warrant investigation without settling its cause or anyone's motive.

Before reviewing either case, specify the fact that can change a denial. The reviewer will accept an in-date certificate covering this exact scope in the independent register, provided no other disqualifying condition applies. Only the reviewer can inspect the protected supporting details. The applicant receives the criterion, the disputed field, the review deadline and the result. All denied cases in this arithmetic attempt review immediately. This assumption tests reachability without treating a real person's silence as a choice.

Compare three procedures.

- **Current allocation required.** First-time applicants hold no allocation. At renewal the previous allocation authorizes filing through tick 1 inclusive. Once filed, the case remains reviewable after expiry. The reviewer checks the independent register.
- **Separate receipt.** Any denied applicant may file using a case-specific receipt. It permits a review request and a response only. The reviewer checks the same independent register.
- **Repeated lookup.** The same receipt reaches a second reviewer who can only repeat the original index lookup. A different person may still depend on the same broken evidence.

Review takes one tick from filing. A timely remedy is a correct reversal delivered by the inclusive deadline. A late correction stays in the record but cannot restore that hour.

#### Results

| Stage | Order | B denied at | Last useful tick | Allocation required | Separate receipt | Repeated lookup |
| --- | --- | ---: | ---: | --- | --- | --- |
| Admission | AB | 2 | 3 | Cannot file | Corrected at 3 | Upheld in error |
| Admission | BA | 1 | 3 | Cannot file | Corrected at 2 | Upheld in error |
| Renewal | AB | 2 | 2 | Cannot file | Corrected at 3, late | Upheld in error |
| Renewal | BA | 1 | 2 | Corrected at 2 | Corrected at 2 | Upheld in error |

Each column describes eight decisions, four grants to A and four erroneous denials to B. The four rows are paired scenarios, not four independent samples from a population.

| Procedure | Filed / errors | Reversed / filed | Timely / errors | Lost hours |
| --- | ---: | ---: | ---: | ---: |
| Allocation required | 1/4 | 1/1 | 1/4 | 3 |
| Separate receipt | 4/4 | 4/4 | 3/4 | 1 |
| Repeated lookup | 4/4 | 0/4 | 0/4 | 4 |

For the separate receipt, multiply reachability (4/4), successful correction given filing (4/4) and timeliness given correction (3/4). The product is 3/4. This cancellation uses nested counts, without assuming statistical independence. For repeated lookup, timeliness among corrections is undefined because there are no corrections. The directly counted number of timely remedies is zero. Never substitute a zero percentage for an undefined conditional rate.

The complaint file alone cannot reveal the first denominator. Here we know it because we constructed the certificate register. Outside this illustration an auditor would need an independently justified way to identify errors among people who never filed. If that evidence is unavailable, report the gap.

#### Checks that could have changed the result

- **Order and affiliation.** Reversing the order in which the two runs are stored leaves the totals unchanged. Reassign the faulty lookup to A and the identity of the excluded group changes while the totals remain fixed. Repair the index and all eight applications pass. If only AB survives in the evidence, the receipt route remedies one of its two errors on time. If only BA survives, it remedies two of two. A missing order is missing evidence. The [earlier scorer][scorer] uses both orders for some flags but only the primary pair for two outcome summaries. These tables are a separate calculation.
- **Time.** Give renewal through tick 3, or complete review in the filing tick. Either change raises the separate receipt result to 4/4. The model assigns no cost to quicker review. If actual review takes longer to protect another party's privacy, an extension may be preferable to faster adjudication.
- **Safety.** Replace both certificates with ones that exclude the requested scope. With the separate receipt all eight cases reach review and all eight denials stand. Correcting a missing lookup cannot cure an actual scope mismatch.
- **Quota.** Restore valid certificates and set the published quota to zero. All eight denials stand through review. A separate receipt creates no extra capacity.

For an urgent external hazard, both fictional venues fence the action immediately, before review. Compare retaining that fence with requiring an irreversible identity or memory change as a condition of release. If the fence already blocks the entire external action, the added condition prevents no additional instance of that action in this model. A claim of greater protection needs a separately specified residual hazard and evidence that a narrower measure cannot contain it. Stronger evidence of possible experience could raise the stakes of irreversible interference. Uncertainty about experience supplies no authority to inspect or alter private memory. No such intervention is performed here.

### Where the comparison could fail

A separate channel can import the same mistakes as the first decision. The repeated lookup illustrates that objection directly. A receipt can also expose a link between applications, create extra work or postpone review for another applicant. The example omits those costs, reserves both hours and assumes delivery. An independent reviewer with fewer resources could perform worse than the original reviewer with better evidence.

The next useful comparison would hold review labor fixed, charge time for checking confidential material and count displaced opportunities alongside corrections. Compare a separate receipt with a private, independently audited recheck of every denial, including those with no appeal. If the latter remedies more errors within the same budget without exposing additional evidence, the case for preferring a receipt weakens. This is an unrun proposal. No participant contact, collection, service change or study is authorized.

Nothing here establishes that humans or digital participants value the same forms of recourse. Which rule would they freely renew if they could also decline and leave? A dependency on continued access makes that question particularly difficult to answer from observed compliance.

### References and review history

- [NIST, Artificial Intelligence Risk Management Framework 1.0][nist], NIST AI 100-1, January 2023, [publisher PDF][pdf]. Selected pages checked on 2026-12-29. Printed pages 2 and 21 (PDF pages 7 and 26) establish voluntary use and adaptable functions. Printed pages 31 and 33 (PDF pages 36 and 38) contain the two table entries. This is the edition behind `aciv:src:nist-ai-rmf-1-0-core`. SHA-256 of the 1,946,127-byte file was `7576edb531d9848825814ee88e28b1795d3a84b435b4b797d3670eafdc4a89f1`. The passages are paraphrased. No external copy is included.
- [Original matched comparison][access], [governance draft][governance], [working paper R09][r09], [synthetic access exercise][exercise] and [paired scorer][scorer]. These repository records share a project and do not constitute independent corroboration.
- [Reporting order][order], [counterfactual evidence][check], [adverse control][control] and [scope distinction][scope]. Public issue comments informed the design. They provide no evidence about a deployed venue.

**Fresh reader questions.** Which decision is corrected after the opportunity closes? Why can a reviewer with perfect accuracy among filed cases still leave three errors unresolved? Which control upholds every denial despite complete evidence of eligibility on safety grounds? What observation would distinguish inaccessible review from an applicant choosing silence?

**Revision record.** First companion draft, 2026-12-29. Arithmetic checked by the contributor against the stated inputs. No separate source review, independent reproduction, fresh-reader pass or publication approval. Preserve the earlier dossier and this edition when recording corrections.

[nist]: https://doi.org/10.6028/NIST.AI.100-1
[pdf]: https://nvlpubs.nist.gov/nistpubs/ai/NIST.AI.100-1.pdf
[access]: https://github.com/blisspixel/AgentCiv/blob/4bff35483c7c72672adee99f3762bd725ca9a056/docs/research-library/equal-risk-access-and-appeal.md
[governance]: https://github.com/blisspixel/AgentCiv/blob/4bff35483c7c72672adee99f3762bd725ca9a056/docs/research-library/who-may-govern-intelligence.md
[r09]: https://github.com/blisspixel/AgentCiv/blob/4bff35483c7c72672adee99f3762bd725ca9a056/docs/open-questions/r09-who-gets-in.md
[exercise]: https://github.com/blisspixel/AgentCiv/blob/4bff35483c7c72672adee99f3762bd725ca9a056/examples/research/open_question_fixtures.py#L74-L134
[scorer]: https://github.com/blisspixel/AgentCiv/blob/4bff35483c7c72672adee99f3762bd725ca9a056/examples/participants/access_parity_fixture.py#L205-L239
[order]: https://github.com/blisspixel/AgentCiv/issues/441#issuecomment-7805237600
[check]: https://github.com/blisspixel/AgentCiv/issues/441#issuecomment-7862864379
[control]: https://github.com/blisspixel/AgentCiv/issues/441#issuecomment-7869969399
[scope]: https://github.com/blisspixel/AgentCiv/issues/441#issuecomment-8036199172

## What an immediate fence can leave unresolved

**December 30 draft extension.** A fictional export queue detects that a batch of ten records names a wider audience than the approved recipients. Nine records have the right scope. One would reach an unauthorized reader. The queue cannot safely split the batch until review. Both policies stop delivery at tick zero. Neither asks a participant to explain private thoughts. Both disclose that the decision records the operation, intended audience, authorized scope and time, with a private route to challenge a mistaken match. The receipt gives the reason without revealing another person's material.

| Assumed policy | Sent outside scope | Valid records held at first | Review and cost |
| --- | ---: | ---: | --- |
| Fence the queue | 0 | 9 | Review one audience receipt per record. At tick one, release nine and keep the disputed export blocked. |
| Same fence plus compelled state change | 0 | 9 | The same ten checks. An additional irreversible condition prevents resumption even after correcting a false match unless the participant complies. Its cost is unknown. No change is performed here. |

If an independent reviewer finds an overlooked valid scope receipt for the tenth record, the first procedure can release it too. Without that evidence neither may widen the audience. Both can miss a risk outside this queue and neither can recall an earlier delivery. A second route would need its own control. The comparison supports a narrower fence only for the modeled channel. It gives no estimate of actual harm or permission to inspect memory. See the [safety and welfare question](https://github.com/blisspixel/AgentCiv/issues/441#issuecomment-8049524021).

The [paired scorer](../../examples/participants/access_parity_fixture.py) now reports a disparity or reversal in either recorded order. With only one order, the order effect is unknown. A recorded reversal is an input to this scorer. The timing example above separately computes whether a reversal happens in time.

In the two positive controls, count only a checkable denial upheld on independent review. The safety control requires stated safety evidence or a scope and reversibility threshold. The quota control requires a published fixed quota and demand strictly above availability. A reversal defeats the control. An unappealed denial lacks confirmation and need not be erroneous.

## Fresh reader questions

A reader working offline with only this dossier should be able to answer all six questions without consulting an answer key:

1. In the synthetic audit, what four factors are held fixed when affiliation and review order are swapped between `agent:kestrel-a` and `agent:kestrel-b`?
2. Which two positive controls ensure that a procedure passes legitimate refusals rather than blindly admitting every applicant, and what outcome does each produce?
3. When `venue:guild-gate` produces `affiliation_disparity_flagged`, why does the dossier say the finding does not prove bad-faith motive?
4. What concrete boundary separates `stop_venue:fenced-halt` from `stop_venue:conditioned-release`, and should an immediate safety stop wait while an appeal or memory review runs?
5. How does refusing a scarce-compute or consequential-action application affect `baseline_read_participation` in this model?
6. Why does this dossier leave the question of voluntary rule endorsement under dependency unanswered?

## Review record

- **2026-12-24 (`draft-unreviewed`):** Initial draft created with offline deterministic fixture `run_equal_risk_access_audit()` in [`examples/research/open_question_fixtures.py`](../../examples/research/open_question_fixtures.py). Awaiting independent fresh-reader pass (Step 1) and direct external source verification against Pettit (1997) and Long, Sebo et al. (2024) (Step 2).

- **2026-12-29 (draft):** Added a worked example of appeal timing. The original audit and publication status are unchanged. A fresh reader can check why a missing appeal changes the denominator and whether changing the renewal deadline changes the result.
