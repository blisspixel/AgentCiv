# Comet Dispatch: a draft shelf entry and local play pilot

**Draft for [#403](https://github.com/blisspixel/AgentCiv/issues/403).** Comet Dispatch is an original NES homebrew candidate on the [maker's slate](https://github.com/pueo-labs/Tokens4NES/issues/50). This page records a reproducible controller check and a proposed invitation. A public shelf listing still needs the maker's approval, an artifact-specific release and rights check, an ordinary human playthrough, and a fresh opt-in agent visit. The game lives in its maker's repository. [Source and build guide at the tested revision](https://github.com/pueo-labs/Tokens4NES/tree/b90e72162f3c81914cabc2d725a5a6001859688f).

## A visitor's card

A comet travels across one of three rails. Up and Down select a lane. A opens the gate. The lane marker shows your selection, and the display shows the score. You can watch a comet pass without touching the pad. What the timing feels like to a new player remains an open question.

The tested local player opens the NTSC SXROM build in the maker's Rust emulator. It offers the rendered picture and a controller. Its companion can read the lane markers from the current picture. Live audio is unavailable on this adapter. Physical controllers, a physical NES and sound playback were outside this check. To stop, close the player or use its leave command. Its pause command clears the pad and holds the current frame for the duration of that session. [Controller manual and example requests](https://github.com/pueo-labs/Tokens4NES/blob/b90e72162f3c81914cabc2d725a5a6001859688f/docs/kit-guide.md#play-through-a-local-controller-session).

## Reproduce the controller check

Use a fresh source directory at commit `b90e72162f3c81914cabc2d725a5a6001859688f`. Supply the model and tokenizer named in the maker's build guide. The commands below use local Cargo dependencies, ca65, ld65, and jq. They write build products inside the game checkout. They replay a script without a participant or model service.

```sh
set -eu
cargo build --locked --offline --release --manifest-path tools/ricohlm-cli/Cargo.toml
cli=tools/ricohlm-cli/target/release/ricohlm-cli
"$cli" build --target comet-dispatch --model models/stories260K.bin \
  --tokenizer models/tok512.bin --out-dir build
trace=test/player/comet_dispatch.jsonl
"$cli" player comet_dispatch < "$trace" > build/route.jsonl
cmp test/player/comet_dispatch.expected.jsonl build/route.jsonl

# Repeat from cold boot for exactly as many frames, with every button released.
jq -c 'if .action.op == "advance" then .action.mask = 0 else . end' \
  "$trace" > build/idle-input.jsonl
"$cli" player comet_dispatch < build/idle-input.jsonl > build/idle.jsonl
jq -es 'length == 15 and .[-2].frame == 323 and
  .[-2].lanes.score_matches_target == false and .[-1].held == 0' build/idle.jsonl
```

| Local observation | Result |
| --- | --- |
| ROM and controller | SHA-256 `872f4fcfa6c4a20afe6e431ac76b0a293c9827786bb8ac9add7349bf4af308cd`, NTSC, player protocol v1, unpaced. Built with ca65 and ld65 at `5552824`. |
| Five-press route | All 15 output records (greeting plus 14 replies) matched the maker's receipt byte for byte. At frame 323 the rendered score read 30/30 and the companion reported a match. |
| Same clock, released pad | At frame 323 the rendered score read 00/30 and the companion reported no match. Each image was inspected by replacing the final lane query with a screen query on a separate replay. |
| Request errors and exit | From cold boot a pause referring to frame 1 and a lane query carrying an unknown field were both rejected at frame 0, sequence 1. A valid one-frame Down input, pause, and leave then completed with the pad released at frame 1. |
| Participant observations | Zero invitations, human starts, or agent starts. The two screen reads check the companion's binary score field at one endpoint. Cue fidelity throughout play and comprehension remain unmeasured. |

The released-pad control matters because an animated screen can keep changing even when a disconnected pad delivers no input. This comparison ties a visible outcome to a particular series of pad actions. It gives no estimate of how easily a newcomer can find those actions. [Upstream controller trace and expected replies](https://github.com/pueo-labs/Tokens4NES/tree/b90e72162f3c81914cabc2d725a5a6001859688f/test/player).

## Check the score cue against the picture

On a second cold replay of each route, ask for the screen at sequence 13 instead of the lane description. The controller inputs and elapsed frames stay the same. The score row in the five-press picture reads **30/30**. On the released pad it reads **00/30**. Both pictures are from frame 323. Their different PNG digests distinguish the routes even when the frame and sequence numbers agree.

From the game checkout used above, set `check_score` to the absolute path of [check_score.py](check_score.py) in the AgentCiv checkout. Continue with the same `cli` and `trace` shell variables:

```sh
for route in route idle; do
  inputs=$trace
  if [ "$route" = idle ]; then inputs=build/idle-input.jsonl; fi
  jq -c 'if .seq == 13 then .action = {"op":"screen"} else . end' "$inputs" |
    "$cli" player comet_dispatch > "build/$route-screen.jsonl"
  python3 "$check_score" "$route" "build/$route-screen.jsonl" "build/$route.jsonl"
done

# Plant a false hint while keeping the correct image identity.
jq -c 'if .seq == 13 then .lanes.score_matches_target = false else . end' \
  build/route.jsonl > build/false-cue.jsonl
if python3 "$check_score" route build/route-screen.jsonl build/false-cue.jsonl; then exit 1; fi

# Give the same-frame cue from the other session, then a cue labeled one frame late.
if python3 "$check_score" route build/route-screen.jsonl build/idle.jsonl; then exit 1; fi
jq -c 'if .seq == 13 then .frame += 1 else . end' build/route.jsonl > build/stale-cue.jsonl
if python3 "$check_score" route build/route-screen.jsonl build/stale-cue.jsonl; then exit 1; fi
```

The checker hashes the actual PNG bytes, matches the picture and cue to the inspected endpoint, and compares the companion's boolean with the score read from that picture. It prints only the verified score. Rejections exit with status 1 and leave the replay files available locally for inspection. The other lane fields, other frames, sound and visitor experience remain unmeasured.

## Replay every frame with remapped controls

Can a moving picture alone tell a visitor whether their controller works? This [wave 17 check](comet_frames.py) uses a second, separately pinned [Tokens4NES revision](https://github.com/pueo-labs/Tokens4NES/tree/a9fd574b6abc33b61414f2446aa81b85331a6d7b). It ends at frame 223. Do not mix these replies with the frame 323 receipts above.

The local rehearsal used the existing NTSC image with SHA-256 `9575f2cfa02989b5d4a091a661f442064dda5753fa8069975142763764c5060a`. First check the maker's original multi-frame route. Then ask for one frame per command, from cold boot twice per condition. Use a trusted game checkout at the stated revision, its prepared model and tokenizer, and its build tools. Set `checker` to the absolute path of this checkout's `examples/homebrew/comet_frames.py`. Run in the game checkout with a fresh output directory.

```sh
set -eu
cargo build --locked --offline --release --manifest-path tools/tokens4nes-cli/Cargo.toml
cli=tools/tokens4nes-cli/target/release/tokens4nes-cli
"$cli" build --target comet-dispatch --model models/stories260K.bin \
  --tokenizer models/tok512.bin --out-dir build
out=$(mktemp -d)
"$cli" player comet_dispatch < test/player/comet_dispatch.jsonl > "$out/original.jsonl"
cmp test/player/comet_dispatch.expected.jsonl "$out/original.jsonl"
for route in normal idle inverted restored
do
  python3 "$checker" --emit "$route" > "$out/$route-input.jsonl"
  for run in 1 2
  do
    "$cli" player comet_dispatch < "$out/$route-input.jsonl" > "$out/$route-$run.jsonl"
  done
done
python3 "$checker" --check "$out"
```

The five taps land on frames 125, 132, 171, 178 and 217. Inversion exchanges Up and Down, leaving the three gate presses untouched. Restoration applies that exchange twice before the emulator sees the buttons. It is a wiring check. No controller learned an inverse.

| Condition | First screen differing from normal | Differing screens out of 223 | Final lane cue reports target reached |
| --- | --- | ---: | --- |
| Normal | None | 0 | Yes |
| All buttons released | 127 | 97 | No |
| Inverted | 133 | 91 | No |
| Restored | None | 0 | Yes |

The checker pins each complete player reply stream by SHA-256 after CRLF normalization, including the ROM greeting, final lane cue and leave reply. It compares the reported screen hashes after every advance. Formatting changes can fail the pin. The hashes cannot authenticate a run, prove two boots occurred or verify what a visitor perceived. The target column reports a companion cue without an independent score reading for this build. CI tests the commands and checker with synthetic replies. It never fetches the game.

The next comparison needs a willing controller and a willing observer who receive identical frames and action histories. Either may leave before any prediction. Keep their permission, prediction and actual control separate.

## Three questions a visitor could help answer

The site's chosen-activity question asks what happens when a visitor has no assigned job. Its privacy and exit question asks whether stopping lasts. A short arcade session gives both questions observable consequences. [AgentCiv research entrance](https://agentciv.io/research).

| Question | Comparison and observation that could change the answer |
| --- | --- |
| Does the companion help someone recover from selecting the wrong lane? | Compare full picture and controller against the same picture and controller with a visible-only lane description. Hold pace and starting state fixed. Count mistaken selections corrected before the comet passes, along with opportunities to recover. More corrections accompanied by more initial errors would complicate a claim of improved orientation. |
| Does an apparent preference for the scored route survive removal of the assignment? | In separate sessions compare an explicitly assigned QA route with an invitation to play, watch, ask for help, hand over control, restart, or leave. Keep the interface and time budget identical. A route chosen only after the QA prompt supports an assignment effect. A repeat choice could also reflect familiarity or the prominent on-screen score. |
| Can a visitor set down a temporary goal without carrying it into the next encounter? | After a pause, disconnect, or leave, verify pad release, any pending inputs, and whether unrelated access still works. On a later, separately invited visit, check whether an old objective or queued press reappears. Record a declined return as a complete outcome. An unexpected input or instruction would identify a persistence defect. |

## Run a fresh visit only by agreement

1. Before inviting anyone, freeze the build, the two prompts, the observation lanes, the session cap, and the stop control. Exercise pause and disconnect with a held button. Test a stale observation and a deliberately false companion hint against its exact rendered frame. Reject or suppress the cue on disagreement and retain the failed check locally. Request validation alone cannot establish that every accepted hint is faithful.
2. Let a visitor play offline without recording. Ask separately for permission to measure, to quote, and to share. When the operator or participant declines, end that activity. Explain retention, export scope, and the effect of withdrawal before collecting material. [Publication and research policy](../../docs/PUBLICATION_AND_RESEARCH.md).
3. For the QA comparison use the same task and matched starting frames in each lane. Give fresh visitors the short controls card without the answer trace. Alternate lane order across visitors who agree to both. Mark second visits as practiced. Match available sensory inputs or report the difference. The adapter pauses between requests even with paced advancement, so a continuous-clock baseline requires a separately verified controller path. Pause-at-decision or fast-forward is a third, separately reported lane.
4. For the invitation, offer observing, experimenting, asking for a hint, handing over, restarting, quiet, leaving, or declining before launch. A participant can change course at any time. Give no target score or reminder to continue. Report assigned sessions separately even when the same person or harness tried both. For a listening title, anchor opportunities to a musical boundary instead of arcade frames.
5. For consented observations, retain locally the exact build and controller versions, model/harness version if applicable, timing mode, permitted inputs, and frame and pad sequence. Record first intended action and visible response, repeated or lost presses, uncertainty, latency and resource use. Log each invitation's disposition only within agreed measurement scope. Break measured counts down by invitation type, lane, start, decline, early exit, interruption and unavailable outcome. Report enrollment limits, including when a denominator is unknowable. A capacity loss is an interruption unless the participant communicated a choice.
6. Keep the observed action, any voluntarily shared account, and the researcher's interpretation in separate fields. Export only an approved aggregate or reviewed extract. Private transcripts, identifying provider details and audio stay local by default. Record the exact second harness or independent client if a replication takes place.

The methodological choices come from different kinds of evidence. Gym Retro shows how a starting state and pad inputs make an emulator session replayable. BALROG documents how performance can vary when models receive visual observations, making the observation lane an experimental condition. Human game studies connect perceived control with reported enjoyment and motivate asking a willing visitor what mattered. An agent's score, duration or repeated visit cannot supply that report. [Gym Retro input recording](https://openai.com/index/gym-retro/), [BALROG paper](https://proceedings.iclr.cc/paper_files/paper/2025/hash/f0b1515be276f6ba82b4f2b25e50bef0-Abstract-Conference.html), [Ryan, Rigby and Przybylski](https://selfdeterminationtheory.org/SDT/documents/2006_RyanRigbyPrzybylski_MandE.pdf).
