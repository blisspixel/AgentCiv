# What can a visitor do with a protected turn?

Local synthetic follow-up to [#614](https://github.com/blisspixel/AgentCiv/issues/614), 2026-12-30 UTC. No participants, models, music production or real scheduling decisions. The question is whether a chosen activity can start before departure when a competing request has equal cost and duration.

## Does protecting a turn exclude someone else?

The [separate replay](replay_slots.py) checks a possible policy beyond the [original 192 schedules](README.md#who-gets-the-slot). Only the fictional queue runs. An invitation identifies a possible user of a slot. It supplies no evidence of consent. A request is required to play.

- **Open** applies the existing priority rule to all eligible requests.
- **Hold** sets aside one slot for the invited visitor during tick 0. A missing visitor can leave that slot unused. An explicit decline or a withdrawal before dispatch releases it immediately.
- **Release** starts with the same hold. If the visitor is absent, the queue dispatches again without a hold before tick 0 closes. This assumes a second dispatch costs no time. A visitor who arrives after release has no guarantee. Late arrivals and coordination costs are outside the model.

Each arm crosses the three original policies, two arrival orders, two initial turns, two music output declarations, two capacities, two last usable ticks for each seat independently, two invited seats and four responses (request, absence, explicit decline, withdrawal). The target asks for a music exercise when present. The label is omitted because none of the rules reads it. There are 4,608 schedules, with no exclusions. Some inputs are immaterial when one seat is absent. These are exact counts over the grid, including those repetitions. They are not independent communities or estimates of behavior.

Each row below contains 192 schedules with one slot per tick. Guest means the invited seat, which can be either visitor. Wait counts completions at tick 1. A miss or non-request has no service wait. Idle counts unused slot ticks over ticks 0 and 1.

| Guest response | Rule | Guest misses | Peer misses | Guest waits | Peer waits | Idle |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Request | Open | 48 | 48 | 48 | 48 | 96 |
| Request | Hold | 0 | 96 | 0 | 96 | 96 |
| Request | Release | 0 | 96 | 0 | 96 | 96 |
| Absent | Open | 0 | 0 | 0 | 0 | 192 |
| Absent | Hold | 0 | 96 | 0 | 96 | 288 |
| Absent | Release | 0 | 0 | 0 | 0 | 192 |

An explicit decline and a pending withdrawal each leave the peer served at tick 0 under every rule. Each such one-slot row has 192 idle slot ticks. With two slots every eligible request completes at tick 0 in all 2,304 schedules. Each 192-case row has 384 idle slot ticks when both request and 576 otherwise. All 192 absences leave the reserved place unused even after release at capacity two, since the peer already has a slot. With one slot the released peer is deferred at the first dispatch in all 192 cases but finishes in that same tick. A deferral alone does not establish a missed opportunity.

Compare Hold and Open with both requesting and one slot per tick. In 24 pairs the guest gains a completion and the peer loses one. In another 24 the guest gains without excluding the peer. In 24 more the peer loses access and the guest would have completed anyway. The other 120 pairs have unchanged completion outcomes, though waits can differ. For concrete examples compare schedules 769 and 770 (both leave early), 793 and 794 (peer can wait), and 817 and 818 (guest can wait). Releasing an unused slot helps when the guest is absent. It does nothing about exclusion when both request it. These cases rule out a universal improvement. Where a second dispatch is feasible, release unused capacity and report who still misses a deadline.

## What survives an exit?

The 28 stop cases cross seven scripts, both roles and a choice to submit a fresh request at tick 2 or stay away. Both initial deadlines are tick 0 and there is one slot. Absence and explicit decline are distinct script inputs. Neither produces a queue attempt. Other scripts withdraw before dispatch, interrupt an active turn, withdraw after deferral, miss the deadline or complete. Interruption frees the slot before the tick closes. The peer completes immediately in every script except the one where the first visitor completes. Each leaves one unused slot tick over the original window. The later return is outside that accounting.

All 14 fresh requests complete and none of the 14 stay-away cases starts an automatic return. Attempt histories retain a miss after re-entry. The queue never infers decline from a missed window. This models a possible new choice without scheduling a real follow-up.

## Reproduce the tables

Run these from the repository root. The first report keeps the original numbered cases under `slots.schedules` and the stop rehearsal under `slots.stop_rehearsal`. The second emits the extended `schedules` and `stops`. Its `unused_hold` field counts a reserved place still unused when tick 0 closes, including after release. Its wait fields record the tick of completion or null. The [direct answers](slot_answers.py) use the frozen input order and solve the allocation without calling the queue. The [checks](test_slots.py) pin the answer table and reject deliberately incorrect classifications, waits and idle counts. This is a local, exploratory check of invented cases. It establishes no welfare, preference or entitlement claim.

```sh
python -B examples/simulations/replay_decisions.py
python -B examples/simulations/replay_slots.py
python -B -m unittest discover -s examples/simulations
```
