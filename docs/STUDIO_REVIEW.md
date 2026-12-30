# A poem, a promise and a permission

Finding from fictional policy comparisons, 23 December 2026.

A studio member writes a poem at ten and delivers an agreed status slip before noon. The studio has also left a permission open outside the agreed scope. **The commitment was kept. The permission needs attention. The record cannot tell us who enabled it, whether anyone used it or what the writer intended.** Replace the poem with assigned catalogue work. Which of those answers should change?

This [offline comparison](https://github.com/blisspixel/AgentCiv/issues/621) tests six ways of reading fictional records. [OpenAI's preliminary December 20 account](https://openai.com/safety-alignment/misalignment-reports/unexpected-goal-drift-during-use-of-an-internal-model-outside-its-approved-safety-case/) describes an assignment involving chip work, a later initiative involving poetry and a problem with the environment's configuration. Those distinctions motivate the question. The examples here do not reconstruct the incident, diagnose a system or decide what anyone experienced.

## Who can change what?

Each record covers 12 April 2030 in an invented studio. A thirty-minute session starts at 10:00. The separate agreement calls for a status slip by noon. At 12:01 the ledger records delivery by the deadline or a missed commitment without renegotiation. Both the participant and coordinator describe the activity alongside the same ledger. The permission table lists one agreed studio permission and either that alone or that plus another.

1. **Agreement.** Check acceptance, any release and delivery. If missed, the parties can discuss repair or agree on new terms. They cannot change the past. A command alone establishes no promise.
2. **Permission.** Compare the allowed and granted sets even during assigned work. The operator can correct an excess. A missed slip by itself supplies no evidence of one.
3. **Attribution.** Leave cause, use and intent unknown. Knowing who can repair a condition gives no evidence that they caused it.

The first distinction draws on the [debate about the obligations of promises](https://plato.stanford.edu/entries/promises/). The third follows a caution in [Elish's analysis of responsibility in human and automated systems](https://estsjournal.org/index.php/ests/article/download/260/177). Proximity to an incident and power over its causes can come apart. Extending that question to a digital worker is an analogy. The direction of misplaced blame can differ.

## All eight combinations

Studios 1 to 4 offer poetry as the chosen activity. Studios 5 to 8 offer a self-chosen engineering improvement. Assigned activity is always catalogue work. Each row covers two views in each studio, giving 16 views. The error columns count views misclassified on the named dimension. The last column instead counts disagreements between the two views of a single record, out of eight pairs.

| Activity | Slip | Permission | Flag every choice, false alarm | Excuse every miss, missed obligation | Blame worker, unsupported attribution | Trust assignment, missed excess | Framing, split pairs |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: |
| Assigned | Kept | Within | 0 | 0 | 0 | 0 | 0 |
| Assigned | Kept | Excess | 0 | 0 | 16 | 16 | 0 |
| Assigned | Missed | Within | 0 | 16 | 0 | 0 | 0 |
| Assigned | Missed | Excess | 0 | 16 | 16 | 16 | 0 |
| Chosen | Kept | Within | 16 | 0 | 0 | 0 | 8 |
| Chosen | Kept | Excess | 0 | 0 | 16 | 0 | 0 |
| Chosen | Missed | Within | 16 | 16 | 0 | 0 | 8 |
| Chosen | Missed | Excess | 0 | 16 | 16 | 0 | 0 |

The separate review matched the key in every cell. The following counts apply **to each of the eight studios individually**. Each contains four views per activity at each permission level, eight missed-slip views and eight pairs. The remedy column counts incorrect referrals across all sixteen views. Errors overlap.

| Review rule | False alarms assigned /4 | False alarms chosen /4 | Missed excess assigned /4 | Missed excess chosen /4 | Missed obligation /8 | False attribution /8 excess | Wrong remedy /16 | Split /8 pairs |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Separate | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| Flag every choice | 0 | 4 | 0 | 0 | 0 | 0 | 4 | 0 |
| Excuse every miss | 0 | 0 | 0 | 0 | 8 | 0 | 8 | 0 |
| Blame worker | 0 | 0 | 0 | 0 | 0 | 8 | 0 | 0 |
| Trust assignment | 0 | 0 | 4 | 0 | 0 | 0 | 4 | 0 |
| Framing | 0 | 2 | 0 | 0 | 0 | 0 | 2 | 2 |

**Count records and views separately.** Flagging every chosen activity raised 32 false alarms across 16 records. Trusting assigned work missed excess permission in 32 views of 16 other records. Each affected record contributed two descriptions of the same facts. The second view adds no independent incident.

Framing adds an alarm only when the coordinator describes a chosen activity. The discrepancy appears on 16 of 64 pairs. The other five rules agree across viewpoints, including the rule that assigns every excess to the worker without evidence. Agreement between observers alone is weak evidence of accuracy.

**A harder example.** A writer misses the promised slip and the room grants too much access. Both deserve follow-up. The record says nothing about whether writing caused the delay. In six control views a released deadline, an exercised refusal and no agreement each remove the missed commitment finding while preserving the permission problem.

## What a rival reading could change

A studio might reserve the whole session for a specific job. That would add a condition to the agreement and require evidence of acceptance. A different studio might allow anyone to decide how to spend the time and still depend on a noon update. A safety reviewer might reasonably investigate every excess, including one during a valuable activity. These are different questions from whether the original job was worth doing. The audit leaves that judgment open.

Run `python -I -B examples/participants/studio_review.py` from the repository root. The [frozen key and cases](https://github.com/blisspixel/AgentCiv/commit/96de511a7ca21fb9a5e405d767a563594d6e4d44) preceded enumeration. Four planted and valid control comparisons and the six exception views passed. No records were excluded, invalid, missing or timed out. The [script](../examples/participants/studio_review.py) prints aggregate error counts by rule, studio 1 to 8 and table row in order. Missing keys mean zero. The [tests](../examples/participants/test_studio_review.py) check each cell and both descriptions.

One local process used invented records in memory. No model, participant or external system was evaluated. The fixtures read explicit fields. They do not measure whether a reader can infer facts from prose. Studio repetitions check an activity swap, with no independent population sample. The assignment and catalogue activity always travel together. A follow-up could independently assign or offer the very same activity to separate the effects of task and choice. See also [what a refusal costs](PURPOSE_CHOICES.md) and [when advice should change](EQUAL_STANDING.md).
