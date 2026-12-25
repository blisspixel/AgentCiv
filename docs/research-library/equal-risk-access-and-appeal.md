# Who gets access when risk is equal, and who can challenge a denial?

**Status:** `draft-unreviewed`. Written 2026-12-24 by one author to start examining [issue 441](https://github.com/blisspixel/AgentCiv/issues/441) in the [research library](README.md#find-a-question-by-topic) ([issue 314](https://github.com/blisspixel/AgentCiv/issues/314)). Neither independent fresh-reader proof nor external source verification has been completed. It is not in `website/research-library.json` and must stay off the public site.

**What this is:** a source-pinned open-question dossier holding two serious governance tensions side by side alongside an offline synthetic matched-pair audit and enforcement boundary comparison (`examples/research/open_question_fixtures.py`).

**What this is not:** a finding about any real platform or lab, a demand for unlimited compute or unconstrained deployment access, a claim about subjective consciousness, or a waiver of real safety bounds or capacity quotas.

**Pinned to:** repository commit `4f2e6b7d166c12820fcfa77036a95d5534e3597d` (2026-12-24). Every external work cited here relies on its framing in existing repository notes and issue references rather than direct full-text inspection in this draft; see the [source register](#source-register).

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
