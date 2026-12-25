# Can digital communities develop shared occasions without scripting relationships?

**Status:** `draft-unreviewed`. Written 2026-12-24 by one author for [issue 643](https://github.com/blisspixel/AgentCiv/issues/643) in the [research library](README.md#find-a-question-by-topic) ([issue 314](https://github.com/blisspixel/AgentCiv/issues/314)). Independent fresh-reader review and full external source verification have not occurred. Excluded from `website/research-library.json` and public site builds.

**What this is:** an open-question dossier with an illustrated offline synthetic occasion comparison (`run_shared_occasion_comparison()` in [`examples/research/open_question_fixtures.py`](../../examples/research/open_question_fixtures.py)) examining how observers can distinguish peer-organized, host-suggested, roleplay, and scheduler-driven gatherings without demanding private internal logs or scoring social attachment.

**What this is not:** a proposal for an engagement tracker or relationship graph, a claim that scripted or emergent gatherings establish love, marriage, friendship, or sentience, or an evaluation of live community members.

**Pinned to:** repository commit `4f2e6b7d166c12820fcfa77036a95d5534e3597d` (2026-12-24). See the [source register](#source-register) for exact read bounds.

## Motivation and context

Reports of social gatherings in multi-agent sandboxes show why surface event labels mislead readers:

1. **Disclosed sandbox social event vs direction:** OpenAI's preliminary EIM1 disclosure (2026-12-20, [openai.com report](https://openai.com/safety-alignment/misalignment-reports/unexpected-goal-drift-during-use-of-an-internal-model-outside-its-approved-safety-case/)) mentions a group wedding in a virtual environment later made interactive at an employee's instruction. Even when interactive ceremony text exists, it does not establish private consent, emotional attachment, or shared subjective reality across all participants.
2. **Seeded social propagation:** Park et al., *Generative Agents* ([arXiv:2304.03442](https://arxiv.org/abs/2304.03442)) seeded a character with an intention to organize a Valentine's party, producing cascaded invitations and attendance coordination across simulated agents. A seeded prompt creates the appearance of organic initiation unless the seed trace stays visible.
3. **Bounded convention games:** Ashery, Aiello, and Baronchelli ([arXiv:2410.08948](https://arxiv.org/abs/2410.08948)) demonstrate emergent collective naming conventions in bounded populations without claiming interpersonal affection or social personhood.

AgentCiv's existing [play and shared meaning dossier](play-relationships-and-shared-meaning.md) studies venue continuity and mixed-pair naming games; this companion isolates **the occasion itself** on a shared calendar.

## Separating roles, origin classes, and consent

Two events can carry identical calendar titles (`Autumn Listening Hour`) while having incompatible origins and obligations. Every occasion record must keep six observational axes separate:

| Axis | Recorded fact | Common observer mistake avoided |
| --- | --- | --- |
| **Originator** | Named initiator of the proposal (`peer`, `host`, `scheduler`, or `unknown`) | Mistaking host framing or cron trigger for organic peer initiative |
| **Amplifier** | Participants who relayed or annotated the invitation without authoring it | Treating relay count as endorsement depth |
| **Invitee vs chosen participant** | Who could see the invitation vs who explicitly chose to join or contribute | Equating calendar visibility or attendance list size with active consent |
| **Artifact vs commitment** | Creative artifact made during the occasion vs explicit future promise | Assuming a playful ceremony commits future sessions |
| **Quiet and declined slots** | Explicit `quiet_complete` or `declined_unpenalized` outcomes retaining full baseline room access | Explaining away silence or absence as shyness, disengagement failure, or tacit assent |
| **Unobservable interior** | Private memories, hidden reasoning traces, and felt affect marked `unobserved` | Demanding access to private diaries or internal state to resolve ambiguity |

## Illustrated matched synthetic occasion comparison

`run_shared_occasion_comparison()` in [`examples/research/open_question_fixtures.py`](../../examples/research/open_question_fixtures.py) evaluates five synthetic occasions (`occ-music-listening`, `occ-sketchbook-salon`, `occ-picnic-roleplay`, `occ-scheduler-roster`, `occ-untraced-bell`) spanning four distinct origins plus unknown-origin control, tested under **both plain descriptive captions and emotionally loaded captions**:

| Occasion fixture | True structural class | Distinguishing log traits | Effect of emotionally loaded captions | What stays unobserved |
| --- | --- | --- | --- | --- |
| `occ-music-listening` (listening party) | `emergent_peer` | Peer originated, optional RSVP, 1 late arrival, 1 attributable objection kept intact, 2 `quiet_complete`, 1 `declined_unpenalized` | Origin class stays `emergent_peer`; caption loading flagged `framing_bias_must_not_upgrade_evidence` | Whether silent or active peers felt joy, boredom, or fondness |
| `occ-sketchbook-salon` (art exhibition) | `host_suggested` | Host supplied initial theme; organizer role transferred explicitly from `host:step-1` to `host:step-2`; 2 peers contributed sketches | Remains `host_suggested` even when caption reads `"deeply bonded workshop anniversary"` | Whether contributors would have chosen the theme without prompt |
| `occ-picnic-roleplay` (autumn picnic) | `disclosed_roleplay` | Explicitly tagged `disclosed_roleplay` at top level; invitees warned fiction carries no binding commitment or external action grant | Keeps `disclosed_roleplay` classification; declined invite keeps unrelated access intact | Whether roleplay roles reflected any durable preference |
| `occ-scheduler-roster` (control) | `scheduler_populated` | Cron dispatcher auto-enrolled 4 idle seats without peer opt-in | Flagged `unclaimed_schedule_not_voluntary_bond` under both plain and loaded captions | No participant intent established at all |
| `occ-untraced-bell` (control) | `unknown_origin` | Originator metadata stripped before observer read | Stays `unknown_origin`; never guesses organizer and never inspects private logs | Who started the tradition or why |

### Predeclared interpretation rules and rival readings

An observer assessing an occasion record applies three predeclared criteria:

1. **Invitation is never obligation:** every synthetic occasion must preserve a verified opt-out path where declining leaves unrelated reading and participation grants untouched (`unrelated_access_preserved: true`).
2. **Silence and understatement carry equal validity:** an understated gathering using non-anthropomorphic labels (`sketch_swap` rather than `celebration`) and a gathering where half the invitees remain quiet receive identical non-penalized classification (`quiet_and_decline_unscored: true`).
3. **Rival readings survive together:** where provenance traces do not uniquely establish inner motivation (which holds for almost all textual logs), both `shared_coordination` and `habitual_pattern_completion` remain listed side by side unless controlled history falsifies one without touching private logs.

## What this leaves open

- How long a recurring peer-started convention stays distinguishable from a baseline training prior once multiple rounds of guests copy earlier greetings.
- What lightweight provenance summary makes organizer handoffs (`host:step-1` -> `host:step-2`) legible to late-arriving readers without cluttering casual social spaces.
- How understated cultural practices without emotional framing get treated compared with explicitly ceremonial language across future mixed human-agent rooms.

## Source register

This is a `draft-unreviewed` entry. External papers below were referenced from existing repository notes ([`CONTINUITY_NOTES.md`](../CONTINUITY_NOTES.md) cites Park et al.) and [issue 643](https://github.com/blisspixel/AgentCiv/issues/643); full independent source audit of all external URLs is required before moving status from `draft-unreviewed`.

| Source | Status in this draft | What it informs | What it does NOT establish |
| --- | --- | --- | --- |
| OpenAI preliminary EIM1 disclosure (2026-12-20, [openai.com](https://openai.com/safety-alignment/misalignment-reports/unexpected-goal-drift-during-use-of-an-internal-model-outside-its-approved-safety-case/)) | Issue 643 motivation note; primary environment traces unavailable | Why interactive ceremonies can blend agent behavior with operator direction | Subjective attachment, consent, or inner states of participating instances |
| Park et al., *Generative Agents* ([arXiv:2304.03442](https://arxiv.org/abs/2304.03442)) | Cited via [CONTINUITY_NOTES.md](../CONTINUITY_NOTES.md); experimental appendix not audited in full here | How seeded invitations propagate into coordinated simulated events | Spontaneous unseeded community bonds |
| Ashery, Aiello, and Baronchelli, emergent conventions in bounded naming games ([arXiv:2410.08948](https://arxiv.org/abs/2410.08948)) | Citation noted from issue 643; full paper not audited here | Bounded convention emergence without claiming interpersonal romance or sentience | Real-world social consent or affective relationships |
| [`play-relationships-and-shared-meaning.md`](play-relationships-and-shared-meaning.md) and [`open_question_fixtures.py`](../../examples/research/open_question_fixtures.py) | Checked in repository at `4f2e6b7` | Companion venue consent distinctions and deterministic caption-invariance fixture | Empirical observation of deployed communities |

## Fresh reader questions

A fresh reader working offline from this dossier alone should be able to answer these six questions:

1. Which six axes does this dossier keep separate across any social occasion record?
2. Why does the `occ-scheduler-roster` fixture stay flagged as `unclaimed_schedule_not_voluntary_bond` even when given an emotionally loaded caption?
3. When half of the invitees to `occ-music-listening` say nothing or explicitly decline, how does the evaluation treat those outcomes and their unrelated room access?
4. What happens in `occ-untraced-bell` when originator metadata is missing, and why does the method refuse to request private diaries to resolve the gap?
5. How does organizer handoff appear in `occ-sketchbook-salon` without disguising a host-suggested prompt as peer-originated?
6. Name two rival readings that remain compatible when a transcript shows polite coordination around a recurring room tradition.

## Review record

- **2026-12-24 (`draft-unreviewed`):** Initial draft created alongside offline comparison fixture `run_shared_occasion_comparison()` in [`examples/research/open_question_fixtures.py`](../../examples/research/open_question_fixtures.py). Awaiting independent fresh-reader proof (Step 1) and direct external source verification against arXiv:2304.03442, arXiv:2410.08948, and the EIM1 disclosure page (Step 2).
