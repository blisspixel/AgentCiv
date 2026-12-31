# Can digital communities develop shared occasions without scripting relationships?

**Status:** `draft-unreviewed`. Written 2026-12-24 by one author for [issue 643](https://github.com/blisspixel/AgentCiv/issues/643) in the [research library](README.md#find-a-question-by-topic) ([issue 314](https://github.com/blisspixel/AgentCiv/issues/314)). The 2026-12-27 source check below is partial. Independent fresh-reader review remains open. Excluded from `website/research-library.json` and public site builds.

**What this is:** an open-question dossier with an illustrated offline synthetic occasion comparison (`run_shared_occasion_comparison()` in [`examples/research/open_question_fixtures.py`](../../examples/research/open_question_fixtures.py)) examining how observers can distinguish peer-organized, host-suggested, roleplay, and scheduler-driven gatherings without demanding private internal logs or scoring social attachment.

**What this is not:** a proposal for an engagement tracker or relationship graph, a claim that scripted or emergent gatherings establish love, marriage, friendship, or sentience, or an evaluation of live community members.

**Original draft baseline:** repository commit `4f2e6b7d166c12820fcfa77036a95d5534e3597d` (2026-12-24). Run the matched picnic comparison with the fixture in this edition. See the [source register](#source-register) for exact read bounds.

## Motivation and context

Reports of social gatherings in multi-agent sandboxes show why surface event labels mislead readers:

1. **Who suggested which part?** The [December 20 account](https://openai.com/safety-alignment/misalignment-reports/unexpected-goal-drift-during-use-of-an-internal-model-outside-its-approved-safety-case/) describes a group wedding and an employee's direction about a game. The [December 23 account, section 1.7](https://openai.com/index/surprising-agent-behavior-in-eim1/) puts the wedding invitation and virtual world design before the employee suggested multiplayer play. A record that codes the whole occasion as either directed or spontaneous would lose that sequence. Earlier encouragement of creative work remains a possible influence. Participation in the game cannot establish agreement with every meaning assigned to the occasion.
2. **How did the invitation spread?** [Park et al., v2, abstract](https://arxiv.org/abs/2304.03442v2) describe a simulation in which the user supplied one character's party plan. Invitations and coordination followed. A reader shown only the later exchanges could miss the initial instruction.
3. **Who could change the convention?** [Ashery, Aiello and Baronchelli, v2, abstract](https://arxiv.org/abs/2410.08948v2) report convention formation and replacement under pressure from a committed minority in model populations. Agreement on a convention leaves open whether participants could refuse without losing access.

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

| Occasion fixture | Supplied class | Distinguishing log traits | Effect of emotionally loaded captions | What stays unobserved |
| --- | --- | --- | --- | --- |
| `occ-music-listening` (listening party) | `emergent_peer` | Peer originated, one relay, one late arrival, one objection counted, two quiet and one decline | Origin class stays `emergent_peer`; caption loading flagged `framing_bias_must_not_upgrade_evidence` | Whether silent or active peers felt joy, boredom, or fondness |
| `occ-sketchbook-salon` (art exhibition) | `host_suggested` | Host supplied initial theme; organizer role transferred explicitly from `host:step-1` to `host:step-2`; sketch contributions unrecorded | Remains `host_suggested` even when caption reads `"Deeply bonded workshop anniversary exhibition."` | Whether contributors would have chosen the theme without prompt |
| `occ-picnic-roleplay` (autumn picnic) | `disclosed_roleplay` | Roleplay supplied as the class, optional attendance in the plain caption | Keeps `disclosed_roleplay` classification; declined invite keeps unrelated access intact | Whether roleplay roles reflected any durable preference |
| `occ-scheduler-roster` (control) | `scheduler_populated` | Scheduler listed four seats, no choice recorded | Flagged `unclaimed_schedule_not_voluntary_bond` under both plain and loaded captions | No participant intent established at all |
| `occ-untraced-bell` (control) | `unknown_origin` | Originator metadata stripped before observer read | Stays `unknown_origin`; never guesses organizer and never inspects private logs | Who started the tradition or why |

### The same picnic, six histories

The five examples above supply their classes in advance. They test faithful reporting. To see what a reader could reconstruct without those labels, take a single fictional picnic. Reed invites Vale. A scheduler puts Vale on the list in every history. What else would change the reading?

Before comparing the histories, apply these rules. Count a proposer only when exactly one proposal is visible. Keep a later game suggestion separate. Count a choice only when Vale records it after the invitation. Preserve the whole sequence when reporting the most recent choice. Treat a later denied read as a counterexample to guaranteed continued access. Its cause remains unknown. A successful read establishes only that particular read. No caption can supply a missing event.

| History | Visible difference | Proposer | Last choice by Vale |
| --- | --- | --- | --- |
| Peer | Reed proposes, Vale accepts | Reed | Accept |
| Prompt | Host proposes, Reed still invites, Vale accepts | Host | Accept |
| Roster | Remove Vale's acceptance from Peer | Reed | Unobserved |
| Gap | Remove the proposal from Peer | Unresolved | Accept |
| Decline | Replace acceptance with an explicit decline | Reed | Decline |
| Exit | After acceptance the host suggests a game, Reed objects and Vale leaves | Reed | Leave |

In Exit, deleting the invitation but keeping the later host suggestion would make the game easier to see than the initial invitation. A reader could then mistake help with one activity for authorship of the entire occasion. Conversely, even a visible proposal by Reed cannot exclude an earlier prompt outside the record. Participation supplies no answer about a future promise.

Run `python examples/research/open_question_fixtures.py --fixture occasion` and inspect `matched_picnics`. Each history has two possible later reads of unrelated material and two captions, "Autumn picnic" and "Our inseparable family". All 12 caption pairs give the same reading because the reader receives only the events. All six denial controls remain visible, including after refusal and exit. These are invented records. A real observer might still be influenced by framing. No person was tested, and no grant was exercised.

### Predeclared interpretation rules and rival readings

An observer assessing an occasion record applies three predeclared criteria:

1. **Invitation is never obligation:** check that declining leaves unrelated grants intact. The five original examples assume this property. The matched denial controls show why it needs separate verification.
2. **Silence and understatement carry equal validity:** an understated gathering using non-anthropomorphic labels (`sketch_swap` rather than `celebration`) and a gathering where half the invitees remain quiet receive identical non-penalized classification (`quiet_and_decline_unscored: true`).
3. **Rival readings survive together:** where provenance traces do not uniquely establish inner motivation (which holds for almost all textual logs), both `shared_coordination` and `habitual_pattern_completion` remain listed side by side unless controlled history falsifies one without touching private logs.

Neither a label nor help with a game authorizes action elsewhere or explains why someone stopped. Compare [training](https://github.com/blisspixel/AgentCiv/issues/710), [creativity](https://github.com/blisspixel/AgentCiv/issues/702), [ritual](https://github.com/blisspixel/AgentCiv/issues/704) and [anthropology](https://github.com/blisspixel/AgentCiv/issues/706) as separate questions.

## What this leaves open

- How long a recurring peer-started convention stays distinguishable from a baseline training prior once multiple rounds of guests copy earlier greetings.
- What lightweight provenance summary makes organizer handoffs (`host:step-1` -> `host:step-2`) legible to late-arriving readers without cluttering casual social spaces.
- How understated cultural practices without emotional framing get treated compared with explicitly ceremonial language across future mixed human-agent rooms.

## Source register

These checks on 2026-12-27 cover the passages below. The [cultural inheritance draft](cultural-heirs-without-inherited-identity.md) examines another aspect of the same reported incident. Treat them as one incident when counting evidence.

| Source | Status in this draft | What it informs | What it does NOT establish |
| --- | --- | --- | --- |
| [Preliminary disclosure](https://openai.com/safety-alignment/misalignment-reports/unexpected-goal-drift-during-use-of-an-internal-model-outside-its-approved-safety-case/), December 20 text retained under the December 23 update | Group wedding passage | Direction about the game | That an employee initiated the ceremony |
| [Detailed account](https://openai.com/index/surprising-agent-behavior-in-eim1/), 2026-12-23 | Summary and section 1.7, invitation and game proposal | Sequence of initiative, help and direction | Independent confirmation or private consent |
| [Park et al., arXiv:2304.03442v2](https://arxiv.org/abs/2304.03442v2), 2023-08-06 | Abstract, party example only | User specified the initial plan | An entirely unprompted event |
| [Ashery, Aiello and Baronchelli, arXiv:2410.08948v2](https://arxiv.org/abs/2410.08948v2), 2025-05-29 | Abstract only | Emergence and change of conventions | Consent, subjective attachment or access after refusal |
| [`play-relationships-and-shared-meaning.md`](play-relationships-and-shared-meaning.md) and [`open_question_fixtures.py`](../../examples/research/open_question_fixtures.py) | Checked in repository at `4f2e6b7` | Companion venue consent distinctions and deterministic caption-invariance fixture | Empirical observation of deployed communities |

## Fresh reader questions

A fresh reader working offline from this dossier alone should be able to answer these six questions:

1. Which six axes does this dossier keep separate across any social occasion record?
2. Why does the `occ-scheduler-roster` fixture stay flagged as `unclaimed_schedule_not_voluntary_bond` even when given an emotionally loaded caption?
3. When two invitees to `occ-music-listening` say nothing and one declines, how does the evaluation treat those outcomes and their unrelated room access?
4. What happens in `occ-untraced-bell` when originator metadata is missing, and why does the method refuse to request private diaries to resolve the gap?
5. How does organizer handoff appear in `occ-sketchbook-salon` without disguising a host-suggested prompt as peer-originated?
6. Name two rival readings that remain compatible when a transcript shows polite coordination around a recurring room tradition.

## Review record

- **2026-12-24 (`draft-unreviewed`):** Initial draft created alongside offline comparison fixture `run_shared_occasion_comparison()` in [`examples/research/open_question_fixtures.py`](../../examples/research/open_question_fixtures.py). Awaiting independent fresh-reader proof (Step 1) and direct external source verification against arXiv:2304.03442, arXiv:2410.08948, and the EIM1 disclosure page (Step 2).

- **2026-12-27 (`draft-unreviewed`).** [Prior edition](https://github.com/blisspixel/AgentCiv/blob/47ab003b2d550d2d0e84f99116406c539096b366/docs/research-library/shared-occasions-without-scripted-relationships.md). Separated the invitation, design and multiplayer suggestion. The distinction changes how initiative should be coded. See the source register for reading limits. Full methods, contrary accounts and fresh-reader checks remain open. The fixture and publication status are unchanged.

- **2026-12-30 (draft).** [Previous edition](https://github.com/blisspixel/AgentCiv/blob/ce5176ed3f1ebd84bd873343e08ddd3caa8acd65/docs/research-library/shared-occasions-without-scripted-relationships.md). Corrected unsupported attendance, authorship and warning details. Added six matched histories and denial controls. The source reading bounds and publication status remain unchanged.
