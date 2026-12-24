# Deterministic agency and coordination simulations (#614, #615, #619)

Pure CPU-only discrete-event and state-machine studies supporting the local study register (#612). None make live network calls, touch private notes, reward/penalize participants, or certify physical devices.

## Contents

- `schedule_no_deliverable.py` (#614): enumerates all 192 mirrored schedules comparing `assignment` vs `recreation` labels, `file` vs `none` outputs, `earliest_request` vs `deliverable_first` vs `rotating_equal_turns`, plus stop cleanup and explicit fairness caveats.
- `embodied_privacy_fsm.py` (#615): enumerates all 144 symbolic traces testing spoken privacy under post-preview room composition changes (`preview_only`, `final_check`, `final_check_plus_private_fallback`) and cancel precedence.
- `fast_slow_voice_sim.py` (#619): enumerates all 288 bounded-cycle traces comparing `fixed_deadline`, `full_notice_interval`, and `provisional_challenge_window` across fast/slow return ratios up to 1,000x with human/machine label-swap invariance.

## Verification

```sh
python -m coverage run --source=examples/simulations -m unittest examples/simulations/test_simulations.py -v
python -m coverage report --include="examples/simulations/*.py" --fail-under=80
python -m mypy
```
