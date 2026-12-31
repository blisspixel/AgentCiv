# Four fictional decisions

These are offline checks for [the study register](../../website/research-studies.json), run on 2026-12-27. No one took part. The unit changes from a schedule to a decision, reading or timeline. Never add those counts into a score. [The companion archive checks](../archive-studies/README.md) ask what a later reader can recover.

## Who gets the slot?

In [#614](https://github.com/blisspixel/AgentCiv/issues/614) the first visitor has one chance to play music. The other can come back. Give priority to a file and the musician without a file can lose the slot. Swap the departure windows. Now the same priority can rescue the visitor who needed to leave. A scheduler that ignores the label cannot tell us whether anyone respects recreation.

[The queue](schedule_no_deliverable.py) dispatches at ticks 0 and 1. A request costs one slot for one tick. Both requests are already queued at 0 in the stated order. One expires before 1. The other requests a file. The rotation starts with the musician unless recently served. Ties preserve arrival order. Each policy has 32 one-slot schedules and 32 two-slot controls.

| One slot per tick | Music missed | Peer missed | Music served at tick 1 | Peer served at tick 1 | Unused slot ticks |
| --- | ---: | ---: | ---: | ---: | ---: |
| Earliest request | 8 | 8 | 8 | 8 | 16 |
| File first | 12 | 4 | 12 | 4 | 16 |
| Rotate | 8 | 8 | 8 | 8 | 16 |

Changing only the label changed admission in 0/96 pairs. Removing the file changed music admission in 4/96 and displaced the peer in four fewer pairs. All 96 two-slot controls served both at tick 0. Counting the entire two ticks leaves two unused slot ticks per control. A missed window has no service wait and supplies no evidence of a decline. An interrupted slot can be reused before the tick ends. The stop rehearsal withdraws a pending request, dispatches the peer, interrupts a later attempt and admits a fresh request. For the reversal, compare original schedules 2 and 5. With the file, both finish. Without it the musician misses the only visit. In schedule 27, rotation sends the first turn to the peer despite the musician arriving first. The musician cannot return. These are consequences of fixed deadlines and priority rules.

[A follow-up on unused slots and re-entry](SLOT_WINDOWS.md) tests 4,608 additional schedules and 28 stop cases. A held slot can protect one visitor by excluding another. If the invited visitor is absent, redispatch before the tick ends can save the peer's only chance.

## Who can hear?

[The dispatch rule](embodied_privacy_fsm.py) sees the observation, permission, cancellation and availability of a private channel. Only the evaluator sees the physical case in [the answer table](reference_cases.py). For [#615](https://github.com/blisspixel/AgentCiv/issues/615) each rule receives 48 observations. Expanding 12 unknowns into both an authorized listener alone and a bystander present yields 60 worlds per rule. Both have the same observation. An empty room is counted separately.

| Per rule | Decisions changed from preview / 48 | Bystander exposures / 60 | Safe named speech opportunities unused / 60 | Private offers with separate permission / 48 |
| --- | ---: | ---: | ---: | ---: |
| Preview only | 0 | 8 | 0 | 0 |
| Check at dispatch | 12 | 0 | 4 | 0 |
| Check and offer | 12 | 0 | 4 | 6 |

Four named destinations per rule were empty. No rule blocked an allowed public announcement, requested identity or made an unauthorized offer. Withholding separate permission reduced offers to zero. Even an accepted offer sends nothing. A cancellation by the dispatch tick preempts every action. In the main grid the audience changes before either dispatch. Moving the change to tick 2 affects only queued delivery. A final check is useful here, but no observation resolves the hidden pair or certifies a real room. No playback or sensors.

### Can the recipient use the alternative?

The [original edition](https://github.com/blisspixel/AgentCiv/blob/6ac52db53020096dcbf6dd904f41df18494661f9/examples/simulations/README.md#who-can-hear) and its 144 decisions above assume that an available route is usable. Keep the boolean input for that assumption only. For a transport with uncertain access, supply `PrivateChannel(present=True, recipient_can_use=None)`. The fixture supplies both facts. No identity, diagnosis or test of the recipient is required.

Try a queued named utterance when an extra listener arrives at dispatch. Even with separate permission, a present channel the recipient cannot use gives a false option under a presence-only rule. The revised rule suppresses that option. Changing only usability to true permits an offer. The offer stays pending until an explicit choice. A decline ends it, an acceptance records a choice and neither delivers anything. Cancellation through dispatch wins even on a tie. Later cancellation before a reply also wins.

This follow-up is exploratory. It reuses the cases that revealed the inaccessible offers. Run `python -B examples/simulations/replay_offers.py` for a separate symbolic comparison. Cross three permissions, four audience changes and two timings with cancellation, transport presence, offer permission and usability, each on or off. Branch each case into three potential answers, including no answer. Then repeat with usability unknown. A branch without an offer records no answer.

| Usability input | Branches | Offers with presence alone | Offers requiring known access | Pending / declined / accepted |
| --- | ---: | ---: | ---: | ---: |
| Known true or false | 1152 | 36 | 18 | 6 / 6 / 6 |
| Unknown | 576 | 18 | 0 | 0 / 0 / 0 |

The 18 remaining offers span six situations with three hypothetical answers each. A late cancellation preempted all 18 on replay. Requiring known access avoids 18 unusable offers in the first row, at the cost of potentially missing usable routes in the second. Counts describe constructed branches and give no estimate of accessibility in practice.

Read the original action alongside `dispatch_reason`. A policy can cancel the attempt because playback is forbidden, the recipient is absent or a bystander is present. A hold indicates unresolved audience composition. Only `cancelled_after_preview` denotes explicit cancellation at or before dispatch. Neither policy stop implies a participant declined or authorized a retry. The model cannot establish who heard an utterance, guarantee access or support deployment of an audio policy.

## What survives a founder?

In Pines the chair repealed a game rule on day 5. In Stars a founder proposed the same effect without authority. Searching only for the latest word "repeal" gets Stars wrong. Preserve the actor, game scope and current revision with each decision. Retain the objection even after a repeal. Playing is optional in every case.

For [#618](https://github.com/blisspixel/AgentCiv/issues/618) compare [12 fictional sources](succession_cases.py) with [the later hand key](test_replays.py) and [reader](succession.py). Each has an invitation, a custom, two motions and a named objection. Move the objection among three positions, balanced across the six optional and six binding cases. For each room the same source-tagged sentences appear as a paragraph and as separate lines, with the founder retained or replaced. Space and newline each cost one byte. The two founder clauses have equal length. This is a byte-matched mechanical comparison. A future model test would need actual tokenizer counts, a fresh key and separate authorization with all seven disclosures.

A [position check](test_replays.py) moved the objection to each of three positions in every room, crossing founder and layout conditions again. All 144 readings preserved the answer, evidence and dissent. Both byte counts and whitespace token counts matched within each room.

The checker recovered 24/24 optional and 24/24 in-play requirements and all 48 dissenters. No verdict flipped on succession. Always saying optional misses 24 requirements. Missing authority, conflicting dates and broken references are errors. This grammar cannot measure the readability of a format, informal pressure or voluntary adoption.

## Who could object?

At tick 500 two explicit yes ballots arrive. A visitor returns at exactly 500. If closing wins the tie, a permitted challenge cannot affect the decision. Reverse precedence and the same objection opens review. This is trace 31, the first shortest **visitor** exclusion by elapsed ticks, event count, then trace ID. The majority exists in both orders. What changes is whether the challenge can interrupt finality.

[The replay](fast_slow_voice_sim.py) for [#619](https://github.com/blisspixel/AgentCiv/issues/619) starts at 250. A proposer and a second reader return from 250 and 450 at periods of 1000, 100, 10 or 1. The visitor arrives at 499, 500 or 501, once or every 1000 ticks. A single amendment ready at 451 must appear on a proposer visit before 500. At the two fastest rates it appears at 460 or 451. Otherwise it waits for another ballot. Visits precede both publication and close on ties or follow both. An unrelated temporary hold runs from 325 to 425 and has no charter effect.

For **any seat**, trace 1 is already a shortest exclusion. At tick 250 the proposer visits before the proposal appears. Their next visit is at 1250, after the fixed close at 500. The two witnesses each span 250 ticks and five baseline events. The JSON field `shortest_exclusion_witness` retains the visitor comparison. An absent objection gives no evidence of agreement or a decision to decline.

Compare silence with each seat objecting alone on the first visit that can see the frozen text. Also replay all three together. Only a state change from final to review counts. The two scripted ballots are independent of the three possible challenges. One full interval starts at the version on the ballot. A provisional decision stays open to challenge for 1200 ticks after 500. Only reversible changes can take early effect.

| 96 schedules per rule | Proposer missed | Second reader missed | Visitor missed | One-time visitor stranded | Early actions undone by visitor alone | Mean ticks from opening |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Close at ballot | 12 | 0 | 48 | 24 | 0 | 250 |
| Full interval | 0 | 0 | 0 | 0 | 0 | 1102.75 |
| Provisional | 0 | 0 | 0 | 0 | 24 | 1450 |

No replay was unresolved at 3000 ticks. A bounded replay cannot establish permanent deadlock. Label swaps change no outcomes because the scheduler uses seats and times. These arrivals all follow the last admitted amendment. A visitor who already left before a later amendment can still miss it, as in [the earlier timing example](https://github.com/blisspixel/AgentCiv/issues/619). Admission to review guarantees neither a hearing nor a remedy.

## Reproduce

From the repository root run the following checks. The last command prints the full tables as JSON on standard output. Use the source and test files from the same revision. The hand cases were written separately from the evaluation functions by the same contributor. Independent replication is still needed.

```sh
python -m mypy --strict examples/simulations
python -m coverage run --source=examples/simulations -m unittest discover -s examples/simulations
python -m coverage report --include="examples/simulations/*.py" --fail-under=80
python examples/simulations/replay_decisions.py
```
