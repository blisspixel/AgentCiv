# Multi-worker handoff, verification, and account scoping studies (#596, #597, #598)

Reproducible offline comparisons exploring how replacement readers, shared boards, and temporary worker credentials behave across restarts and turnover.

## Contents

- `swarm_handoff_study.py` (#596): 36 cases comparing free prose vs structured provenance across returning readers, new principals, out-of-order late replies, removed parents, and withdrawn artifacts.
- `swarm_verification_study.py` (#597): 16 matched cells comparing `single_reader`, `independent_to_coordinator`, `shared_board_verdict_first`, and `shared_board_evidence_first` on source independence and sequential corrections.
- `temporary_worker_accounts.py` (#598): deterministic comparison of coordinator relay vs direct worker accounts under cumulative slot bounds and expired-key controls.

## Verification

```sh
python -m coverage run --source=examples/swarm-studies -m unittest examples/swarm-studies/test_swarm_studies.py -v
python -m coverage report --include="examples/swarm-studies/*.py" --fail-under=80
python -m mypy
```
