# Voluntary homebrew shelf validator and companion harness (#403)

Static entry gate and three-lane synthetic controller/companion research harness implementing the evaluation plan in issue #403.

## Relationship to `examples/homebrew/`

`examples/homebrew/` holds pinned regression checkers for the earlier Comet Dispatch route receipts (`check_score.py`, `comet_frames.py`). This directory provides the generalized #403 shelf metadata gate and synthetic three-lane comparison harness.

## Boundaries

- Static catalog gate only: requires `maker_go_ahead`, `cleared_material`, `exact_build_receipt`, separate human and opt-in agent walkthrough notes, known limits, start/stop guidance, and source-build URLs (`rom_url` rejected unless `rom_release_authorized: true`).
- Rejects accounts, global scoreboards, public uploads, paywalls, hosted runtime claims, or publishing permission derived from passing tests.
- Labels three observation lanes separately on identical builds (`raw_av_controller`, `spoiler_free_companion`, `paced_decision_pause`) and keeps `opt_in` and `assigned` sessions separate with explicit no-result denominators.
- Automatically clears held pad inputs on pause or disconnect, treats calm listening or leaving as complete unscored sessions, and fails closed on stale frames or hidden-state spoilers.

## Usage and verification

```sh
python examples/homebrew-shelf/companion_harness.py --self-rehearsal
python -m coverage run --source=examples/homebrew-shelf -m unittest examples/homebrew-shelf/test_companion_harness.py -v
python -m coverage report --include="examples/homebrew-shelf/companion_harness.py" --fail-under=80
python -m mypy
```
