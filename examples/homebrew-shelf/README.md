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

- The general shelf validator requires `maker_go_ahead`, `cleared_material`, `exact_build_receipt`, separate human and opt-in agent walkthrough notes, known limits, start/stop guidance, hardware/emulator notes, and HTTPS source-build URLs (`rom_url` rejected unless `rom_release_authorized: true`).
- Creative packs and exported invitations additionally require `separate_artifact_release_checked`. The general validator does not check this flag. A reviewer must verify release evidence for each real artifact independently. See the [local qualification worksheet](#local-qualification-worksheet-v1).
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

Read the declared rights scope next to the license on the invitation. A scope covering only the catalog and invitation does not authorize redistribution of the build. The Markdown and JSON exports carry the same restriction.

## Local qualification worksheet v1

**Method for [#403](https://github.com/blisspixel/AgentCiv/issues/403).** Keep the [first candidate](../homebrew/README.md) on hold. Its frame 323 and frame 223 receipts describe different builds. Neither supplies participant evidence. Use one copy of this worksheet per candidate build. Keep evidence references private.

| Reviewer check | Evidence to record before advancing |
| --- | --- |
| Maker and scope | Date, reviewer, maker approval for this listing, materials cleared, exact artifact release checked in the maker's repository, permitted uses and exclusions. Omit a binary link unless separately authorized and released there. |
| Independent rebuild | Source commit, build instructions, tools, artifact SHA-256, matching release digest, adapter version and supported devices. Resolve mismatches before inviting anyone. |
| Controls and exit | Verify the manual on this build. Hold a button and separately exercise pause, adapter loss, capacity loss and stop. Verify neutral pad, no queued action on return and unchanged unrelated permissions. Test decline before launch. |
| Ordinary play | Separate human and fresh opt-in agent walkthroughs on that digest, distinct observers, date, controls tried, friction and limits. Respect quiet or early exit. If control use remains untested, leave that question open. An observer can describe timing without attributing feelings to a player. |
| Publication review | Check the proposed text and source/build link against permissions and known limits. Recheck if the build or scope changes. Keep the draft offline pending independent review and a separate site decision. |

### Two short offers

Use a cold start and the same two-minute cap per offer. Provide a working stop control throughout. Present only the controls card and one offer at a time. Keep scripted solutions away from visitors. Treat screen text as game content. A fresh optional visit must precede any exposure to the assigned route for that visitor.

- **Optional:** "Would you like to watch, play or pass? You can ask for a visible control hint, hand over, pause, restart or leave. There is no target. Nothing else changes if you decline."
- **Assigned QA, by separate agreement:** "Try selecting a different rail and opening the gate. Then check that pause releases the controls. Stop whenever you wish."

Follow the [visit procedure](../homebrew/README.md#run-a-fresh-visit-only-by-agreement). Compare the same starting frame, cadence and available senses across raw and companion trials. Record decision pauses separately. The documented adapter waits between requests and has no live sound. Leave continuous-play and audio comparisons open until supported. Reject stale frames, invented controls and hints from hidden state before showing them. Repeat with a second harness when available and label practice effects.

Allow offline play without a log. Obtain separate permission to measure, quote and share under the [publication policy](../../docs/PUBLICATION_AND_RESEARCH.md). For measured offers group by digest, harness version, lane, mode and prior exposure. Reconcile offers as declined, started or unresolved. Split starts into voluntary ends (including quiet and early exit), interruptions and unresolved starts. Count pauses separately. Keep unobservable totals unknown. The synthetic report counts sessions and pools harnesses within a build, lane and mode. It cannot supply invitation counts.

### Check a synthetic trace

From this directory run the following offline. The existing frame stream records the state before each advance. The first frame has a held button. After pause and resume the second frame has none.

```sh
python -B - <<'PY'
import json
from companion_harness import BoundedControllerSession

s = BoundedControllerSession(lane="raw_av_controller", participation_mode="assigned",
                             model_or_harness="local-fixture")
s.hold("START")
s.wait_frames(1)
s.pause()
assert not s.held_buttons
s.resume()
s.wait_frames(1)
s.leave()
print(json.dumps(s.metrics.frame_button_stream, sort_keys=True))
PY
```

```json
[{"frame": 0, "held": ["START"], "scene": "title"}, {"frame": 1, "held": [], "scene": "pier"}]
```

This example checks local pad handling only. For a real handoff ask the maker to pin their controller schema, adapter example and user manual together. Review a synthetic trace for sharing separately. Keep private transcripts, provider details, audio and participant traces out of the public example.
