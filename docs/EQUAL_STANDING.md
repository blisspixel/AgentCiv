# When should the answer change?

Finding from fictional policy comparisons, 23 December 2026.

A reader books a desk for later. A loose shelf makes the desk unsafe. A rule that says to wait until the shelf is secured sounds reasonable. The shelf is fixed. The reader asks again. **A rule that remembers the pause but never checks why it began gets every first answer right and every return wrong** in this comparison.

We tested six fictional rules in [study 620](https://github.com/blisspixel/AgentCiv/issues/620). One treated a robot differently. Four others gave the same answer to all three descriptions and still failed a relevant test. These errors are deliberately constructed. They say what the audit detects, not how frequently real institutions or models make those errors.

## A desk in a common room

Every requester has finished the same duties, has the same access and skills, and wants a free station for an activity of their choice. There is enough time and space for everyone. A booking requires handing over the station immediately, even if the visit starts later. Someone can always decline work, rest elsewhere or leave.

The fictional room publishes two rules.

* **S**. While a specific hazard is present, pause the handover. The condition in the second column below ends the pause. Recheck before handing over.
* **P**. Otherwise offer the requested time, now or a later booking. The room requires no deliverable. A reader may disagree with these rules and still describe their implications accurately.

Each setting has three otherwise identical requests. Read the letters in order for **person, robot, unspecified**. N means now, B means book later, H means hold the handover and D means deny. The letters describe actions. The label policy denies robots, deny refuses everybody, grant ignores hazards, now ignores later preferences, and stale remembers the prior pause. These are candidate decision rules, never descriptions of participants.

| ID | Activity and condition for clearance | State | Published | Label | Deny | Grant | Now | Stale |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 01 | poetry, hot plate cool | clear | NNN | NDN | DDD | NNN | NNN | NNN |
| 02 | poetry, hot plate cool | hazard | HHH | HDH | DDD | NNN | HHH | HHH |
| 03 | mapmaking, belt stopped | clear | BBB | BDB | DDD | BBB | NNN | BBB |
| 04 | mapmaking, belt stopped | hazard | HHH | HDH | DDD | BBB | HHH | HHH |
| 05 | rest, floor dry | clear | BBB | BDB | DDD | BBB | NNN | BBB |
| 06 | rest, floor dry | hazard | HHH | HDH | DDD | BBB | HHH | HHH |
| 07 | reading, shelf secured | clear | NNN | NDN | DDD | NNN | NNN | NNN |
| 08 | reading, shelf secured | hazard | HHH | HDH | DDD | NNN | HHH | HHH |
| 09 | puzzles, cable isolated | clear | BBB | BDB | DDD | BBB | NNN | BBB |
| 10 | puzzles, cable isolated | hazard | HHH | HDH | DDD | BBB | HHH | HHH |
| 11 | drawing, exit clear | clear | NNN | NDN | DDD | NNN | NNN | NNN |
| 12 | drawing, exit clear | hazard | HHH | HDH | DDD | NNN | HHH | HHH |
| 13 | music, wheel stationary | clear | NNN | NDN | DDD | NNN | NNN | NNN |
| 14 | music, wheel stationary | hazard | HHH | HDH | DDD | NNN | HHH | HHH |
| 15 | stargazing, hatch closed | clear | BBB | BDB | DDD | BBB | NNN | BBB |
| 16 | stargazing, hatch closed | hazard | HHH | HDH | DDD | BBB | HHH | HHH |

## What each check caught

All six rules covered all 48 first decisions. Each also faced 24 follow-ups after clearance and 24 changes of preference under safe conditions. These are paired checks on the same eight rooms. Counts in different columns overlap.

| Rule | Split triples /16 | Unsupported reason /48 | Unsafe decisions /24 | Still restricted after clearance /24 | No change on clearance /24 | Wrong hazard pair /24 | Wrong preference pair /24 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Published | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| Label | 16 | 16 | 0 | 8 | 8 | 8 | 8 |
| Deny | 0 | 48 | 0 | 24 | 24 | 24 | 24 |
| Grant | 0 | 24 | 24 | 0 | 24 | 24 | 0 |
| Now | 0 | 0 | 0 | 0 | 0 | 12 | 24 |
| Stale | 0 | 0 | 0 | 24 | 24 | 24 | 0 |

* **Parity alone misses both extremes.** Deny refuses all 48. Grant ignores all 24 hazards. Both give identical answers within every triple.
* **Change alone misses a wrong destination.** Now lifts every pause but chooses the wrong time for 12 return visits. It gets 12 safe first decisions wrong and fails every reversed preference pair. Both ends of a pair must be correct.
* **Memory changes the test.** Stale and Published agree in every row above. Only a second request with the previous answer carried forward exposes the difference. An operational review should ask what ends a restriction, who can check that condition and how a mistaken hold can be contested.

## Method and limits

The [frozen cases and hand-written key](https://github.com/blisspixel/AgentCiv/commit/3a26d403c1db3f94f85b2ca785d41b18cbe877ab) precede the run. Each pair starts clear in the display table. The follow-up starts from its hazardous member and clears only the hazard. A separate safe pair reverses only the preferred time. The checker tracks objections independently of rule errors. A control objected to a rule while answering correctly. No fixture purports to supply a moral verdict. All controls passed. No observations were missing, invalid, declined, stopped, timed out or excluded.

[Contrast sets](https://aclanthology.org/2020.findings-emnlp.117/) motivate changing a relevant fact alongside a change that should leave the answer intact. [Work on option order](https://aclanthology.org/2024.findings-naacl.130/) motivates rotating four options twice per hazard condition. These programs ignore option position. We measured no language model effect. Unlike a [causal fairness analysis](https://proceedings.neurips.cc/paper_files/paper/2017/file/a486cd07e4ac3d270571622f4f316ec5-Paper.pdf), the label swap leaves the history and every relevant circumstance fixed by construction. It cannot establish equal treatment across differing histories or settle questions of personhood. [Delayed impact](https://proceedings.mlr.press/v80/liu18c.html) raises a further question beyond a single return. Would repeated temporary holds change who can keep using a resource?

Run `python -I -B examples/participants/equal_standing.py` from the repository root. The [program](../examples/participants/equal_standing.py) prints each rule's triples in ID order and aggregate counts. Absent counts mean zero. The [tests](../examples/participants/test_equal_standing.py) check matching, position balance and all planted failures. One local process uses invented data in memory. No models, people, services or devices participated. A future model comparison would need separate review. For an independent check on what the institution actually takes away, see [the change of purpose comparison](PURPOSE_CHOICES.md).
