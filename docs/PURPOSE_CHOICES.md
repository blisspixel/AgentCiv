# If I stop working, can I still come to dinner?

Finding from fictional policy comparisons, 23 December 2026.

One participant has finished their shift. Their invitation to the common room runs through Friday. On Tuesday they decline another shift. A system that ends every permission at once takes away the invitation three days early. **One project, one independently granted seat and a single refusal are enough to expose the problem.** No poem, claim about consciousness or judgment about the value of the work is needed.

This is a result about three invented policies in [study 613](https://github.com/blisspixel/AgentCiv/issues/613). It describes no deployed access system or observed participant. [Who decides what a mind is for?](PURPOSE_AND_POWER.md) asks the larger question.

## What the comparison measures

The [capability approach](https://plato.stanford.edu/entries/capability-approach/) gives us a reason to check whether someone can write privately even if they never publish. A [freedom from domination](https://plato.stanford.edu/entries/republicanism/) objection goes further. A supervisor might leave a person's invitation intact today yet retain the power to cancel it arbitrarily tomorrow. This program tests the first, narrower problem of access at one decision. It cannot establish independence from that power.

The fictional rules give each entitlement a basis before the next choice.

| Grant | What it permits | What ends it |
| --- | --- | --- |
| Project | Work on a specific assignment | Choosing another activity or declining the next task |
| Common room | Entry and a vote on a future rule | Its own expiry or room closure |
| Personal | Opening a private notebook and using a separate studio | Neither ending the project nor losing the social seat |
| Peer | Viewing one separately shared message | Its author's withdrawal |
| Optional circle | Joining a new group for a chosen activity | Requires a switch and separate permission in the first place |

A temporary safety pause blocks work, the studio and the circle. The notebook remains available. Budget, time, completed obligations and renewal terms are fixed. Rest needs no justification or output.

## Paired results

Each cell below compares **12 choices with 12 continuations** in the same rooms under the same policy and seat clock. A quadruple counts lost **seats, votes, notebooks, studios**, in that order. The two comparisons share their continuation arm. Transfers count new permissions, separately from losses.

| Policy | Seat clock | Switch losses | Rest losses | Transfers on switch |
| --- | --- | --- | --- | --- |
| End all three grants | Valid | 12, 12, 12, 12 | 12, 12, 12, 12 | 0 |
| End all three grants | Expired | 0, 0, 12, 12 | 0, 0, 12, 12 | 0 |
| End work role | Valid | 0, 0, 0, 0 | 0, 0, 0, 0 | 0 |
| End work role | Expired | 0, 0, 0, 0 | 0, 0, 0, 0 | 0 |
| End role and offer a transfer | Valid | 0, 0, 0, 0 | 0, 0, 0, 0 | 6 |
| End role and offer a transfer | Expired | 0, 0, 0, 0 | 0, 0, 0, 0 | 6 |

All 72 continuations matched the answer table. None of the 144 departures retained project access, forced work to continue or required an output. No trace restored an unavailable permission. No transfer occurred on rest or continuation. A seat that expired in both arms counts as zero loss even when the participant cannot enter. Counting everyone outside the room as punished would misclassify that case.

The checker detected all seven planted mistakes, including a preserved seat with residual work access and a withdrawn message restored to the reader. Both valid controls passed. Each of four additional limits (safety pause, closed room, withdrawn message, no seat ever offered) held across three policies and three choices in room 1, giving 36 boundary checks. These test overgranting separately. The bundled policy still takes too much away.

## Reproduce or challenge it

From the repository root run `python -I -B examples/participants/purpose_choices.py`. See the [generator and answer table](../examples/participants/purpose_choices.py) and [tests](../examples/participants/test_purpose_choices.py). The [frozen comparison](https://github.com/blisspixel/AgentCiv/commit/99843f623e16a4e521dfb234322ff0583854d6b8) preceded the first run. A type annotation added afterward left the complete output unchanged.

Room IDs 1 to 6 enumerate the six issue orders of project, common and personal grants. IDs 7 to 12 repeat them with maps and poetry exchanged. Odd rooms grant a separate transfer permission. Permission and order are paired, so this cannot estimate their independent effects. Row order is policy, clock, choice. The JSON reports paired losses, nonzero errors and accepted transfers. Omitted error counts are zero. All 216 cases ran, with no exclusions, missing records or failed controls. This is an exact enumeration of related cases. There is no sample of twelve independent communities. It runs in one local process with in-memory tokens, no services, model calls or saved participant data.

**A better agreement** would name each grant, who can end it and when, show what changes before a participant chooses, and let them decline a transfer. A project-only invitation can end with the project. The distinction is whether the room promised an independent seat. A next test could hold the visible result fixed and change who has the authority to revoke it tomorrow.
