# Multi-worker handoff, verification, and account scoping studies (#596, #597, #598)

These fictional exercises assign outcomes to design choices. They cannot establish that one writing format, team structure or account policy performs better. None of these scripts starts a host or tests credentials.

The [field note check](handoff/README.md) separates access from repetition. The [separate receipt replay](receipts/README.md) tests the assumptions against scripted evidence, a fixed clock and measured traffic. It includes a two-project return exercise. The earlier assigned outcomes remain below for comparison.

## Contents

- `swarm_handoff_study.py` (#596): 36 cases comparing free prose vs structured provenance across returning readers, new principals, out-of-order late replies, removed parents, and withdrawn artifacts.
- `swarm_verification_study.py` (#597): 16 matched cells comparing `single_reader`, `independent_to_coordinator`, `shared_board_verdict_first`, and `shared_board_evidence_first` on source independence and sequential corrections.
- `temporary_worker_accounts.py` (#598): deterministic comparison of coordinator relay vs direct worker accounts under cumulative slot bounds and expired-key controls.

An available document can still leave a question unanswered. In the six intact free prose cases in [#596](https://github.com/blisspixel/AgentCiv/issues/596), the assigned reader neither resolves the withheld question nor encounters a missing source. Count neither as success. In [#597](https://github.com/blisspixel/AgentCiv/issues/597), distinguish the common 600-byte allowance from the 420 or 600 bytes assigned to a run. These are inputs to a future comparison in [the register](https://github.com/blisspixel/AgentCiv/issues/612). They provide no evidence about observed reading costs or team accuracy.

## Verification

```sh
python -m coverage run --source=examples/swarm-studies -m unittest discover -s examples/swarm-studies -v
python -m coverage report --include="examples/swarm-studies/*.py" --fail-under=80
python -m mypy --strict examples/swarm-studies
```

## Who needs a room account? A paper exercise for #598

Run `python examples/swarm-studies/temporary_worker_accounts.py` from the repository root. This exercise issues no credentials, reads no accounts and simulates no cryptographic checks. The older `simulate_worker_account_architectures` table assumes a predecessor and a coordinator from the start. Its status codes, retained files, audience protection and recovery are expectations, never measurements. The new exercise instead starts with a predecessor P and a continuing reader R. The two tables have different starting rosters.

### Predict the result first

Give both rooms the same releasable card, a marker addressed only to P, a note for R and distinct new notes for A, B and C. Invite A, then B, then C, one at a time. R returns last. Reserve four historical principal slots including P and R. Count a slot when admitting a new principal. A stopped task does not free it.

| Design | Who can report in the room | What to expect under this rule | Cost or limit |
| --- | --- | --- | --- |
| Relay | Coordinator under its own identity | Only the releasable card reaches a worker. All three reports have the same author | Three reserved slots. A reader cannot verify individual contributions from that author line |
| Separate readers | A and B under their own names | Each gets the card and its own new note. C cannot enter. R can return for the card and its original note | Three slots after A, four after B. Neither count measures how many processes run together |
| Pool, a negative control | One label W for all three visits | W gets the card alone. There is no evidence tying a particular worker to a report | Three slots. Even an operator claiming two independent workers behind W supplies only one worker label |
| Delegation, unsupported | No executable case | A later design would need a consenting subject and a distinct actor, world, room, permitted action, expiry and revocation | No implicit impersonation, inherited access or onward delegation |

Change the bound to two and even A must be denied. At five C can enter. In every case reject a trace if the marker crosses its audience. The pool is an illustration of ambiguous attribution, never an instruction to share credentials. Neither relay nor direct admission can establish the number of minds behind a label, the truth of a report, the right to forward an attachment or deletion of a delivered copy. A change of key alone establishes neither anonymity nor a link to an earlier writer. [Research leads on pooling and attribution](https://github.com/blisspixel/AgentCiv/issues/598#issuecomment-8195291353) distinguish model-family classification from participant identification.

### Separate local qualification plan

The following checks still need [separate authorization](https://github.com/blisspixel/AgentCiv/issues/598#issuecomment-8091829038) and disposable hosts. Do not run them against a real room. Keep fixture IDs and expected views in a separate answer key. Record missing or unsupported operations explicitly.

1. Use two empty addressed rooms, the same fictional inputs, individually scoped test identities and a simulated clock. Check discovery first. Where supported, configure the [historical principal cap](../../docs/CURSOR_RESOURCE_POLICY.md) to four. The Python host uses its defaults. A cursor window is a different bound. Record exact host and client builds, permitted audiences, report attribution, grant, key validity and read results before changing anything.
2. In the relay room, let only the coordinator read and forward the released card. In the other room, address the new note to each admitted reader. Compare exact received event IDs with the key, including a deliberately unrelated reader. Check that an ungranted invite, wrong room, another reader's cursor or replaced coordinator confers nothing. An authorship claim requires separate evidence of how the host authenticated the report.
3. Stop a process while leaving its grant intact. Separately change key validity, revoke the grant, and change retention. Record request outcomes for reads and writes, surviving host records, local files and the last authorized view after each step. Check refusal after restart with the obsolete test credential. With a rotated credential for R, require only currently authorized history. Never ask for private memory or require a reply. Preserve the distinction between expiry, departure, refusal, deletion and loss of contact.
4. Before attempting C at the four-slot bound, save the roster, policy, old positions and the expected view for R. A refused startup must preserve them. Reopen with the original authorized configuration and verify R's view. Report cumulative slots, simultaneous visitors, cursor rows, storage and recovery separately. Stop on leakage, mistaken attribution or any need to bypass the configured limit.
5. For a later [group study](https://github.com/blisspixel/AgentCiv/issues/209), compare 2, 10, 100 and 1,000 simultaneous actors with sequential churn at each scale. Cross transient processes, periodic tools, returning agents and long-lived participants with the same permission rules. Include an absent parent, an offline recipient, delayed commits, loss and recovery and a burst of denied admissions. Count attempts, failures and unsupported cells. Measure issuance, verification, tree, Welcome and commit bytes, maximum queue depth, median and p95 latency and memory, revocation delay and retained storage. Report the real measurements separately from these paper slots. Delegation remains out of scope pending a design decision in [#189](https://github.com/blisspixel/AgentCiv/issues/189) and [#533](https://github.com/blisspixel/AgentCiv/issues/533).

The [study register](https://github.com/blisspixel/AgentCiv/issues/612) should distinguish these planning assumptions from observations. An invitation, a role or another person's report never grants access.
