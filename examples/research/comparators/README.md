# What changes when someone says "human performance"?

**693-v1 | 30 December 2026 Pacific | Repository methods draft**
[Question #693](https://github.com/blisspixel/AgentCiv/issues/693) under [#314](https://github.com/blisspixel/AgentCiv/issues/314). Unreviewed. Contributor provenance follows the change history. No independent source review or editorial approval. Topics include comparison groups, adaptive tasks, completion, selection and cost.

## Short answer

If five people each solve a different problem, the group may cover the whole set while nobody solves more than one. A person choosing which answer to trust still has work to do. Ask whether the headline describes one attempt, several attempts with feedback, the combined coverage of a group, or a person working with a tool.

## Abstract

Which human comparison would test a claim about a particular system? Four published research reports supply different units of comparison. In one study the average task success rate after three tries was 64.2% while 395 of 400 evaluation tasks had at least one successful answer somewhere in the sample. Another study randomized permission to use tools on a developer's own work. Neither design measures the performance of one generalist completing an entire suite unaided. A separate invented example changes only the aggregation rule for fixed outcomes. The same three correct responses out of four exceed the reference mean, tie one individual sheet and fall short of the union. Charging for discarded attempts further changes the comparison. These arithmetic examples establish no empirical ordering.

## Which cells have evidence?

I selected four contrasting designs to inspect from the [original R25 working draft](https://github.com/blisspixel/AgentCiv/blob/f6e1789b8c15a6402a589d078ba54aec469526d3/docs/open-questions/r25-which-humans-who-checks.md) and the question of assisted work. Each has a public report describing the comparison and a way to identify the counted unit. This is a purposive sample with partial primary reads, without comprehensive screening, a second coder or access to raw trials. It does not complete the source audit proposed in R25 section 8.1. The original remains unchanged.

**U means unmeasured in this comparison.** It never means a zero score. Human columns describe the sampling role. Even an individual-attempt statistic may average many contributors. A skilled person working outside a specialty is not a novice sample. No row below measures a randomly chosen person.

| Family and edition | Individual novice | Expert in field | One broad expert across suite | Pooled human coverage or team | One model with harness | Ensemble | Person with tools enabled |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Science questions, GPQA Extended v1 | U | Validator accuracy 64.8% | U | U | GPT-4 few-shot closed book 38.7% | U | U |
| Novel grids, H-ARC v1 evaluation | U | U | U | 395/400 with any success across the sample | U in this human-only contrast | U | U |
| Desktop work, OSWorld v1 Ubuntu | Students new to this software, 72.36% | U | U | U | GPT-4 with accessibility tree 12.24% | U | U |
| Returning to familiar code, developer trial v2 | U | Experienced maintainers with AI disallowed, reference condition | U | U | U | U | 19% more implementation time with AI allowed |

### 1. Can a specialist answer the question?

Rein and colleagues, [GPQA v1, pages 5 and 6, Table 2](https://arxiv.org/pdf/2311.12022v1#page=5) and [page 10, Table 5](https://arxiv.org/pdf/2311.12022v1#page=10). The 546-item extended set gives 64.8% for expert validation and 34.1% for out-of-field validation. Three out-of-field validators per item could use the web without language assistants, spent 37 minutes on average and had a monetary incentive for correct answers. They also worked as experts elsewhere. The GPT-4 comparator used worked examples without search. This is an unmatched information budget. Compare a fixed retrieval allowance before attributing a gap to subject knowledge.

The retained 448 items yield 71.9% and 30.4% respectively. The authors flag selection on the validators' answers. Quoting the abstract's rounded figures without the split would obscure the distinction. Keep the reported rates separate from adjustments for mistakes, and never promote pooled validation to one specialist's whole-test result.

### 2. Can someone learn a new rule?

LeGris and colleagues, [H-ARC v1, pages 3 to 7, Tables 1 and 2](https://arxiv.org/pdf/2409.01374v1#page=3). Crowdworkers used a grid editor after instruction, with feedback, no per-task time limit and up to three distinct submissions. The protocol offered ten dollars plus a conditional dollar bonus. Evaluation recruitment lists 948 people on page 3. Table 2 reports 946 with 242 incomplete records. I cannot reconcile the two-count difference from those passages. The authors report 13.3% missing evaluation task data. Page 4 gives mean evaluation session time of 28 minutes 51 seconds.

Mean evaluation task accuracy was 47.8%, 60.2% and 64.2% at one, two and three attempts. At three attempts the reported SD is 22.8 percentage points. The authors' missing-data scenarios span 55.9% to 68.9%. These scenarios are sensitivity checks. The count 395 is my subtraction of five tasks with no observed success from 400 evaluation tasks (page 7). There were 10.3 contributors per task on average. The pooled result requires knowing which answer worked. Nobody needed to complete the whole set. Feedback also makes independent retry arithmetic a poor substitute for the measured progression. The model figures cited by the authors have different attempt limits and are outside this contrast.

### 3. Can the requested change be made on a desktop?

Xie and colleagues, [OSWorld v1, section 3, Table 5 and section 4.1](https://arxiv.org/html/2404.07972v1#S4) and [Appendix C.1](https://arxiv.org/html/2404.07972v1#A3.SS1). The main suite comprised 369 Ubuntu tasks. The human evaluation used computer science students with basic software skills and no prior exposure to the samples or software. Median completion time was 111.94 seconds. The agent condition used gpt-4-0125-preview with filtered accessibility information, a limit of 15 steps and 30 minutes. The benchmark used execution checks. Retain the reported aggregate percentages without reverse-engineering binary success counts. The number of student evaluators, matched action constraints and comparable timeouts are unresolved here. Do not use the number of student authors who built the suite as the baseline sample size. Repeat with alternative interfaces and independently checked end states before calling the gap a reasoning limit.

### 4. Does assistance help on a familiar project?

Becker and colleagues, [developer productivity v2, pages 1, 6 and 8, Figure 1 and section 3](https://arxiv.org/pdf/2507.09089v2#page=8), [quality discussion on page 23](https://arxiv.org/pdf/2507.09089v2#page=23) and [incomplete cases on page 26](https://arxiv.org/pdf/2507.09089v2#page=26). Sixteen experienced contributors completed 246 issues in projects they knew. Random assignment changed permission to use AI, most often Cursor Pro with Claude 3.5 or 3.7 Sonnet. Use of a particular interface was optional. The comparison estimates time under that offer, with substantial project knowledge already available. It says little about a standalone system taking over a project.

The authors separately report seven uncompleted AI-disallowed issues, six uncompleted AI-allowed issues and 24 intentional drops. I have not inferred a randomized denominator by summing these categories. Their qualitative review of pull request quality cannot establish equivalent downstream maintenance costs. Test unfamiliar repositories, later tool versions and longer follow-up separately. Preserve this early-2025 result when doing so.

Across all four rows, equal energy, hardware, prior exposure, context, cost, independent quality audits and per-start failure distributions are **unmeasured here** unless specifically given above. No cross-domain weights or average are justified. Newer releases, other subsets and models described only by a secondary comparison are excluded. No benchmark items or participant data are included.

## How the comparator changes a conclusion

This small exercise follows the question in R25 section 8.4. [Rules](plan.md) preceded the [invented outcomes](cases.py). The [hand key](key.txt) preceded the [scorer](compare.py). One author supplied all three. The transfer row uses the explicit final timeout in the fallback plan. Different tasks are stipulated in the fiction. No prompts or identifiers establish separation. It provides no independent held-out validation. The design record is a local freeze, without external preregistration. No empirical study ran.

Read each reference sheet as one fictional individual answering four tasks. Read the tool sheets as repeated attempts under one fictional configuration. In each task the reference median counts actions until completion or the twelve-action cutoff. A finished wrong answer earns no quality credit but still counts as delivered. The second speed calculation conditions the reference median on delivery. The input uses 12 for timeout only, so a completed attempt must use one to eleven actions. Speed is the mean capped ratio of reference to selected actions, with zero for timeout. Costs include all attempts, even discarded ones. One token here is an invented unit of expense.

| Fixed sheet or selection | Literal hits / 4 | Finished / 4 | Expense | Finishes per token | Capped speed, all starts | Capped speed, finishers |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Reference 1 | 2 | 4 | 22 | 2/11 | 19/20 | 37/40 |
| Reference 2 | 3 | 4 | 24 | 1/6 | 1 | 23/24 |
| Reference 3 | 1 | 3 | 36 | 1/12 | 3/4 | 19/32 |
| Reference 4 | 1 | 2 | 40 | 1/20 | 7/16 | 13/32 |
| Reference 5 | 0 | 0 | 52 | 0 | 0 | 0 |
| Best available reference answer per task | 4 | 4 | 174 | 2/87 | 1 | 23/24 |
| First tool attempt | 3 | 4 | 24 | 1/6 | 1 | 137/160 |
| Best available tool answer of three | 4 | 4 | 86 | 2/43 | 1 | 391/480 |
| Transfer with timeout | 2 | 3 | 34 | 3/34 | 3/4 | 59/96 |
| Transfer with literal formula | 2 | 4 | 32 | 1/8 | 19/20 | 379/480 |

- **What is typical?** The reference mean is 7/20. The first tool attempt gets 3/4. Against reference 2 this is a tie. Against pooled coverage it falls short. Pooling assumes perfect selection and buys 20 starts.
- **What counts as efficient?** The reference medians move from 6, 6, 12, 8 to 4, 5, 5, 7 actions. On desk work three attempts time out. Using every start gives the first tool attempt full speed credit for eight actions. Using finishers gives 5/8. Across all tasks the uncapped means for that attempt are 79/40 and 237/160. The cap hides above-reference speed and the all-start calculation hides a difference from reference 2.
- **What does repetition buy?** Selection raises hits from three to four. Expense rises from 24 to 86. Even with perfect selection, completions per token fall. The separate transfer row gives two hits. Its different tasks prevent attribution of the gap to selection alone. A new evaluation would need independently sampled matched tasks, a fixed selector and the same total resources.
- **What did a correct answer miss?** The first return request asks for the latest edition. The literal key accepts the newest release. The requester needed the newest compatible release. Two actions earned full speed and literal credit yet missed the intended use. Preserve that result and separately test a clarified request. The ambiguity cannot justify changing the key after seeing the answer.

Run from this folder using Python 3.11 or later, without services or downloads.

```sh
python3 -I -B -m unittest discover -s . -p 'test_compare.py'
python3 -I -B compare.py
```

## What would change the interpretation?

A common interface helps isolate performance on a specified job. It can also exclude a useful route available through another interface. Give both comparisons explicit names, then repeat on fresh tasks with the same time and assistance rules and with each system's accessible interface. Report completion, quality, cost and missing attempts separately. The union is useful for a service that can actually select valid answers. Test that selection process under budget before claiming the service achieves the union.

**Correction to the design.** The frozen rule gives 4 + 2i actions, which yields 10 on the last task, but also specifies a timeout at 12. The original key uses 12. Applying the formula literally gives a completed wrong answer at 10. Both readings appear above and in the tests. Completion and both speed measures change while credit stays fixed. Specify the exception before any new use.

A separate hand calculation before scoring used 11, 2, 12 and 3 actions with credit on the first and fourth tasks. The fastest finish was wrong. The [regression test](test_compare.py) checks two hits, three finishes, 32 tokens, 3/32 finishes per token and capped speeds of 7/11 across starts and 13/22 across finishers. This checks arithmetic on a distinct sheet. Task independence is unknown. Twelve actions always means timeout here. Do not encode completed twelve-action attempts in this format.

The [integrity receipt in R25 section 5.5](../../../docs/open-questions/r25-which-humans-who-checks.md#55-a-receipt-for-a-capability-claim) and [#695](https://github.com/blisspixel/AgentCiv/issues/695) address grading, incentives and corrections. This companion changes the comparison group and counting rules only. Preserve earlier versions and identify the changed denominator in any correction under [#498](https://github.com/blisspixel/AgentCiv/issues/498). No new canonical entry or public source note is implied.

A threshold proposed under [#668](https://github.com/blisspixel/AgentCiv/issues/668) would need a specified population, task distribution, budget and decision rationale. These examples supply no such justification. A clean result does not settle [experience](https://github.com/blisspixel/AgentCiv/issues/689), agency, safety, suitability for work or anyone's standing. Anyone may ignore the exercise.
