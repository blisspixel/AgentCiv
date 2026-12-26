# Voluntary homebrew shelf validator, creative packs, and companion harness (#403)

Static entry gate, three-lane synthetic controller/companion research harness, reviewed fictional creative pack definitions, and pure JSON/Markdown room-invitation card exporter implementing the #403 evaluation and safety boundaries.

## Status: implemented and locally tested, not live-curated

- **Implemented and tested locally in this directory:** static shelf metadata validation, three-lane synthetic companion observation checks, three reviewed fictional creative pack definitions (`harbor-beacon-arcade`, `tidepool-chiptune-listening`, `lantern-sketch-cartridge`), maker-consent and material-clearance checks, read-only room-invitation card export (`json` and `markdown`), and unscored decline/pause/stop/quiet-listening outcome receipts.
- **Not live-curated or deployed:** zero live curated homebrew titles exist on `agentciv.io` or in `website/resources.json` (`live_curated_shelf: false` across `creative_packs.json`). Nothing here embeds an emulator, hosts a ROM binary, runs an account/scoreboard/paywall service, executes live room mutations, or authorizes a participant study. Passing local validation or exporting an invitation card never grants publishing permission.

## Files

- [companion_harness.py](companion_harness.py): Base #403 shelf metadata validator, `SyntheticHomebrewFixture`, three-lane companion observation verifier, bounded controller session, and comparison report builder.
- [creative_packs.json](creative_packs.json): Three reviewed fictional creative pack definitions (`interactive_arcade`, `ambient_listening`, `creative_cartridge`) with explicit fictional clearance, distinct human/opt-in-agent walkthrough notes, decision cadences, and read-only room anchor metadata.
- [creative_packs.py](creative_packs.py): Creative pack catalog loader, deep consent/clearance and forbidden-key validator, `CreativePackFixture`, anti-spoiler and anti-stale-view companion snapshot checks, pure JSON/Markdown room-invitation card exporter, and unscored disposition recorder.
- [test_companion_harness.py](test_companion_harness.py) and [test_creative_packs.py](test_creative_packs.py): Positive and negative unit and CLI suites covering consent/clearance rejections, anti-spoiler/anti-stale-view failures, read-only room state integrity, and unscored decline/pause/stop semantics.

## Relationship to `examples/homebrew/` and `examples/spatial-room/`

- `examples/homebrew/` holds pinned regression checkers for the earlier Comet Dispatch route receipts (`check_score.py`, `comet_frames.py`).
- `examples/homebrew-shelf/` holds the generalized #403 shelf metadata gate, synthetic three-lane comparison harness, reviewed fictional creative pack catalog, and read-only room-invitation card wiring.
- Room-invitation wiring references room themes (`rain-lit-station`, `quiet-observatory`) and civic anchors (`surface:worktable`, `landmark:quiet-seat`, `landmark:departures-board`) strictly as read-only invitation metadata; exporting a card never mutates room state or grants room write authority.

## Boundaries

- Static catalog and invitation gate only: requires `maker_go_ahead`, `cleared_material`, `separate_artifact_release_checked`, `exact_build_receipt`, separate human and opt-in agent walkthrough notes, known limits, start/stop guidance, hardware/emulator notes, and HTTPS source-build URLs (`rom_url` rejected unless `rom_release_authorized: true`).
- Rejects accounts, global scoreboards, public uploads, paywalls, embedded emulators, executable hosting, forced onward queues, target scores, or publishing permission derived from passing tests (`publishing_permission_granted: false`, `grants_publishing_permission: false`).
- Labels three observation lanes separately on identical builds (`raw_av_controller`, `spoiler_free_companion`, `paced_decision_pause`) and keeps `opt_in` and `assigned` sessions separate with explicit no-result denominators.
- Automatically clears held pad inputs on pause, disconnect, or stop; preserves `decline`, `pause`, `stop`, and `quiet_listening` as complete unscored outcomes with unrelated access intact; and fails closed on stale frames, stale room scene versions, room mismatches, or unrendered state spoilers.

## Usage and verification

```sh
python examples/homebrew-shelf/companion_harness.py --self-rehearsal
python examples/homebrew-shelf/creative_packs.py --self-check
python examples/homebrew-shelf/creative_packs.py --export-invitation harbor-beacon-arcade --format markdown
python -m unittest discover -s examples/homebrew-shelf -p "test_*.py" -v
python -m coverage run --source=examples/homebrew-shelf -m unittest discover -s examples/homebrew-shelf -p "test_*.py"
python -m coverage report --fail-under=80
python -m mypy --strict examples/homebrew-shelf
python -m mypy
```
