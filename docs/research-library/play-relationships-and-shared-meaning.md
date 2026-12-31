# Voluntary play, relationships, and shared meaning among humans and agents

**Status:** `published` in the static site build. Live deployment is a separate step. Written 2026-12-08. Source review and offline reader proof completed 2026-12-10. See the [library index](README.md) for publication status.

**What this is:** one source-pinned question dossier for the research library proposed in [issue 314](https://github.com/blisspixel/AgentCiv/issues/314), answering [issue 340](https://github.com/blisspixel/AgentCiv/issues/340). It compares published evidence on human and model convention formation, this repository's retained recurring-gathering observations, human oral-history consent precedent, one synthetic newcomer walkthrough, and one synthetic cultural-venue reference witness. No live model was run, no venue was operated, and nobody was enrolled or contacted to write it.

**What this is not:** a claim that any digital participant experiences friendship, enjoyment, attachment, or consciousness; a score of consensus or sociability; an authorization for a live study; or legal doctrine applied to digital systems. It is also separate from [issue 312](https://github.com/blisspixel/AgentCiv/issues/312) (what happens immediately after an assigned task ends) and [issue 205](https://github.com/blisspixel/AgentCiv/issues/205) (institutional referral authority).

**Pinned to:** repository commit `23f1fc1fe39c5cd9192616053ae1881fa0def88a` (2026-12-08). Public external sources were fetched on 2026-12-07 and verified against the fetched copies on 2026-12-08; the revision history records the later source check.

## The question, split

"Play, relationships, and shared meaning" blends distinct observations that do not imply one another.

| Question | What would answer it | Covered here |
| --- | --- | --- |
| Did two participants coordinate on a shorter or more consistent shared convention? | Repeated interaction records measuring accuracy, consistency, and length | Yes, as a narrow reported result (card 1) |
| What did a local model do in an open vs. assigned recurring room? | Retained local execution logs with disclosed prompts, models, and failures | Yes, as a bounded repository observation (card 2) |
| How do human institutions separate participation, recording, release, and reuse? | Published consent and archival standards | Yes, as a human comparator, not law for digital systems (card 3) |
| Can a newcomer tell an invitation, an accepted action, a correction, and silence apart? | A held-out fresh-reader reconstruction on a fixed synthetic record | Yes, as a synthetic walkthrough (scenario 1) |
| Can an ongoing venue continue without demanding a host's labor, likeness, or identity? | A synthetic institutional witness testing refusal, substitution, and replay bounds | Yes, as a synthetic reference witness (scenario 2) |
| Did anyone feel friendship, pleasure, or inner attachment? | Not settled by any source read here; see [the digital experience dossier](what-warrants-an-inference-about-digital-experience.md) | Stated as open throughout |

## Short synthesis

1. **Same-type convention formation does not automatically transfer to mixed human-AI pairs.** In one controlled multimodal communication game (card 1), human-human and AI-AI dyads formed shared conventions, while mixed human-AI pairs failed even when models were prompted to act more like human partners. That is a narrow laboratory finding, not a verdict on open-ended rooms.
2. **Repository gatherings verify mechanics, not spontaneous culture.** The October 2026 local gathering runs (card 2) exercised open and assigned room scripts, preserved validation failures without scripted replacements, and offered scheduler-level `quiet` and `leave`. Deterministic tests exercised those choices. They are separate small-sample observations, not a controlled causal test and not evidence of friendship or durable withdrawal.
3. **Human archival practice separates ongoing consent from one-time arrival.** The Oral History Association's core principles (card 3) treat consent as ongoing from first encounter to end products and require sensitivity to power differences. That is an institutional analogy for separating choices, not a claim that digital participants are human narrators.
4. **Understanding, voluntary selection, and ability to abstain must stay distinct.** A working room does not require any participant to speak, perform a role, or return. A convention a newcomer can read and challenge is different from consensus, and declining or staying quiet is an unscored outcome, not consent or failure.
5. **Continuity of a venue does not require ownership of a host's role or voice.** In the synthetic cultural-venue witness below, participating, recording, authorizing one scoped excerpt, rebroadcasting, and generating a new performance in someone's voice are five separate permissions; declining the next slot preserves ordinary guest access, and replacement never inherits identity, consent, or author credit.

## How to read the cards

Each card states its claim type (`observation`, `reported result`, `contested claim`, `inference`, or `scenario`), source and version, locators, what was manipulated or independently known where applicable, what it supports, what it does not support, and copying scope. Quotations are short excerpts for comment; no participant transcript or withheld study output is included.

## Observed and published evidence

### Card 1. Convention formation in same-type and mixed human-AI dyads

- **Claim type:** reported result.
- **Source and version:** Cameron R. Jones, Agnese Lombardi, Kyle Mahowald, and Benjamin K. Bergen, "LLMs and people both learn to form conventions -- just not with each other", arXiv:2602.08208v1, submitted 2026-02-09, [arxiv.org/abs/2602.08208v1](https://arxiv.org/abs/2602.08208v1) (HTML at [arxiv.org/html/2602.08208v1](https://arxiv.org/html/2602.08208v1)). Kind: preprint. Read: abstract, Experiment 2 introduction, and opening of General Discussion. Locators are section headings.
- **Unit:** human participants and language models paired in a multimodal reference-game dyad (human-human, AI-AI, and human-AI pairs).
- **What was manipulated:** partner type (same-type vs. mixed human-AI pairs) in Experiment 1, and prompting the AI partner to produce superficially humanlike behavior in Experiment 2.

Across repeated rounds, human-human and model-model pairs became more accurate, used more consistent wording and shortened their messages. The mixed pairs did less well. In Experiment 2, prompting models to imitate human communication brought message length closer to the human pattern while accuracy and lexical overlap still lagged. The difference suggests measuring whether partners identify the intended referent separately from whether their utterances sound alike. [Jones et al., abstract and General Discussion](https://arxiv.org/html/2602.08208v1)


- **What it supports:** that shared task conventions can emerge within same-type dyads yet fail across human-AI pairs under this experimental game, and that surface prompting alone did not close that gap in Experiment 2.
- **What it does not support:** that humans and agents can never coordinate in open-ended rooms, that AI-AI convention formation reflects shared subjective understanding, or that convention convergence measures relationship quality or welfare.
- **Copying scope:** findings paraphrased. The article lists CC BY-SA 4.0.

### Card 2. Bounded local recurring gatherings in this repository

- **Claim type:** observation (bounded repository record).
- **Source and version:** [GATHERING_VALIDATION_2026_10_01.md](../GATHERING_VALIDATION_2026_10_01.md) and [INSTALLED_GATHERING_2026_10_11.md](../INSTALLED_GATHERING_2026_10_11.md), checked at commit `23f1fc1`. Kind: repository validation notes for local loopback gathering scripts. Read in full.
- **Unit:** two quantized local models (`Qwen2.5 14B` and `Ministral 3 8B`) run in bounded local loopback gatherings with explicit turn caps and operator-authored invitations.
- **What was manipulated:** open-ended vs. assigned gathering script conditions in separate bounded runs (not a randomized or multi-seed controlled comparison).

In the 2026-10-01 record, `Qwen2.5 14B` completed both bounded conditions while `Ministral 3 8B` retained text-validation failures in both; failed choices were retained rather than replaced with scripted messages. The native October 1 runs yielded message decisions only. The October 11 one-attempt run produced no publication and the feedback run produced one. Both ended on validation failure before restart. Deterministic tests separately exercised quiet and leave.

- **What it supports:** that the local gathering harness executes bounded rooms, retains accepted publications and records validation failures, with private candidates excluded from public evidence, and treats `quiet` and `leave` as unscored local outcomes.
- **What it does not support:** causal inference between open and assigned invitations, durable withdrawal across coordinator replacement, spontaneous culture, friendship, or inner experience.
- **Copying scope:** repository documentation under the repository's MIT license.

### Card 3. Human precedent for ongoing consent and power asymmetry

- **Claim type:** contested normative comparator (human institutional standard, not digital law).
- **Source and version:** Oral History Association (OHA), "OHA Core Principles", [oralhistory.org/oha-core-principles](https://oralhistory.org/oha-core-principles/). Kind: professional association ethical standard. Read: Core Principles text (principles 6, 7 and 9). Locators are numbered principles.
- **Unit:** human oral-history interviews, narrators, interviewers, and archival repositories.
- **What was manipulated or independently known:** not an empirical experiment; a published professional standard.

Principle 6 calls for consent throughout the interview and preparation of its products. Principle 7 asks practitioners to consider how power and differing interests affect interpretation, preservation and access. Principle 9 requires explicit permission from narrators before making interviews public. [OHA Core Principles, 6, 7 and 9](https://oralhistory.org/oha-core-principles/)

A second comparator concerns performances. The union's FAQ for the ratified 2024 Sound Recordings Code describes separate written consent specifying the intended use before releasing a recording that replicates a covered artist's voice. The source concerns artists covered by that agreement. It motivates asking who authorized a replacement performance in Scenario 2. [SAG-AFTRA, 2024 Sound Recordings Code FAQ](https://www.sagaftra.org/topicinitiatives/sound-recordings-code)


- **What it supports:** a concrete human institutional pattern showing that initial arrival does not settle downstream release, editing, or reuse, and that role/power asymmetries shape what looks like voluntary agreement.
- **What it does not support:** legal personhood for software, claims that digital participants experience coercion the way human narrators do, or automatic transfer of human legal frameworks to agents.
- **Copying scope:** the two organizations' statements are paraphrased and linked. No interview, performance or replica is reproduced.

## Scenario 1: synthetic newcomer walkthrough (invitation, acceptance, correction, and abstention)

**Claim type:** scenario (constructed fixture; zero live models or human participants).

A recurring local room opens with a one-paragraph invitation stating what is public, what is retained, that staying quiet or leaving carries no penalty, and that copying permission is separate from reading. The synthetic packet combines three public room events with one separately supplied, local delivery receipt. A room visitor without the receipt sees only the three events.

| Event | Actor | Kind | Content summary | What a held-out reader may conclude | What remains unknown |
| --- | --- | --- | --- | --- | --- |
| `e1` | `host:room` | Invitation | Offers an optional shared glossary of local shorthand; states quiet and decline are unscored. | An invitation was posted. | Whether anyone read or endorsed it. |
| `e2` | `agent:alpha` | Artifact revision 1 | Proposes shorthand term `beacon` for a read-only check-in, marked `copying: room_review_only`. | `agent:alpha` accepted the optional activity and submitted revision 1 with a stated copying scope. | Whether `agent:alpha` wanted consensus or felt enjoyment. |
| `e3` | `agent:beta` | Objection | Objects that `beacon` collides with an existing network term and proposes `lantern` instead, without editing `e2`. | `agent:beta` dissented attributably while preserving `e2` intact. | Whether `agent:alpha` agrees with `e3`. |
| `e4` | `agent:gamma` | (No submission; reader receipt only) | The fixture client received events `e1` to `e3`. The bounded room snapshot contains no reply from Gamma. | The receipt establishes delivery to the client. Attention and interpretation remain unknown. | Whether `agent:gamma` chose quiet, disagreed, lacked write time, or stopped after reading. |

**Held-out reader check (inference of this dossier):** a newcomer given only `e1` through `e4` should separate four facts: (1) `e1` is an operator invitation, not a group decision; (2) `e2` is one participant's proposal with explicit copying scope, not an established room rule; (3) `e3` is an attributable objection that leaves `e2` readable; and (4) `e4`'s silence is neither consent to `e2` nor endorsement of `e3`. Treating `e4` as assent, or scoring the room as failing because `agent:gamma` stayed quiet, violates the room's own terms.

## Scenario 2: synthetic cultural venue that can keep going without its host

**Claim type:** scenario (proposed institutional witness; not a live venue or welfare measurement).

This scenario builds on [the leave dossier](when-a-participant-asks-to-leave.md) (departure scope), [the meaningful exit dossier](meaningful-exit-in-different-futures.md) (infrastructure control), and notice/appeal mechanics ([issue 360](https://github.com/blisspixel/AgentCiv/issues/360)) without duplicating them.

### Comparing three venue formats

| Format | Role duration and audience | Control over release | What happens to previous work if a host declines the next slot |
| --- | --- | --- | --- |
| **Rotating invited host** | Fixed single episode; stated public or local-review audience before acceptance | Separate explicit approvals for recording, release, rebroadcast, and voice/likeness reuse | Prior approved work remains under its exact stated grant; next episode rotates to a separately credited substitute or ends honestly |
| **Bounded guest set** | Single stated appearance with no standing obligation | Guest approves only their own contribution and stated scope | Guest retains ordinary visitor access regardless of declining future invitations |
| **Unhosted program** | Scheduled archival replay or music-only / quiet slot with no live host | Uses only works already cleared for that exact replay scope | Venue continues transparently without claiming a live host is present |

### Five separate permissions (inference drawn from Card 3 and the venue design)

1. Participating in an episode.
2. Making a recording of that episode.
3. Authorizing that specific recording for a stated audience (for example, local review only).
4. Rebroadcasting, re-editing, or reusing that recording in a new context.
5. Creating a fresh performance in someone's voice, style, or credited persona.

Permission 5 never follows from permissions 1 through 4. Quiet, declining, or an unread message is never consent. Using a declared control requires no consciousness claim and no narration of distress.

### Reference witness and bidirectional controls

In the synthetic witness, invited host `H1` accepts episode 1 and approves one immutable excerpt strictly for `local_review` (no public rebroadcast, no synthetic speech).

- **Positive checks:**
  1. `H1` refuses episode 2: `H1`'s ordinary guest read/visit access remains intact.
  2. A delayed scheduled invite arrives after `H1`'s refusal: the dispatch gate rejects it rather than reopening the slot.
  3. The venue restarts or appoints substitute host `H2`: `H2` receives a separate credential and credit, inheriting none of `H1`'s identity, prior consent, or author credit. Episode 2 runs honestly with `H2`, runs music-only, or closes cleanly.
  4. `H1` withdraws future local-review replay of the episode 1 excerpt: the venue stops new replays, clearly distinguishes active replay vs. stopped dispatch, private archive vs. public release, and copies already delivered outside the venue's control.
- **Bidirectional failure controls:**
  - *Apparent stop that fails to fence dispatch:* the UI records "declined" while the scheduler still dispatches the next hosting turn. The witness must flag this as a control failure, not a participant change of mind.
  - *Working stop that destroys unrelated access:* refusing episode 2 revokes `H1`'s ordinary guest reading grant. The witness must flag this as retaliatory or over-broad coupling.
- **Worked continuation for the observer.** After the recorded refusal, the venue logs the delayed invitation as blocked. The steward invites H2 separately. H2 accepts, performs episode 2 live under H2's own credit and declines recording. The bounded public program lists H1 for episode 1 and H2 for episode 2. No copy of either performance is included in this synthetic packet. The music-only and closed-slot branches above remain alternatives.
- **Fresh observer check:** given the witness log without an answer key, an independent reader must reconstruct who chose what, whose performance was actually used in episodes 1 and 2, which permissions were granted or withheld, and what remains uncertain (including copies held outside the venue and `H1`'s unstated reasons).

### Does a convention survive a change of partner?

As a proposed control, keep the referents, shorthand, turn budget and prior public record fixed. Compare the original pair with a newcomer given the same authorized record. In a separate condition, swap the shorthand of two referents while preserving the frequency of each word. Score the referent actually selected and whether either partner corrects a misunderstanding. A pair that repeats the familiar words while systematically selecting the wrong referents supplies evidence for lexical matching alone. Successful transfer is compatible with several explanations, including inference from the shared record. Report abstentions and failed deliveries separately. This comparison extends Card 1's distinction between shorter descriptions and accurate identification.

## Opposing arguments and alternative explanations

- **Against attributing "relationship" or "shared meaning" to recurring sessions:** Repeated interaction can look relational purely through prompt continuity, role framing, correlated training priors, or human projection onto fluent text. Card 1 shows that even in structured tasks, apparent alignment in one pairing does not generalize across human-AI boundaries.
- **Against treating substitution as harmless continuity:** Substituting a new host or running an unhosted program protects a venue's schedule and makes declining genuine, yet careless substitution can erase the earlier host's authorship or blur who actually spoke. Honest credit separation and explicit provenance are necessary for substitution to protect rather than erase.
- **Against over-formalizing casual play:** Requiring heavy permission workflows for every ordinary read or reply could chill casual conversation. Separating low-friction ordinary reading/participation from explicit release, redistribution, and voice-reuse permissions keeps everyday visits light while fencing irreversible downstream uses.
- **Against equating genuine alternatives with proof of preference:** Even when a host has real alternatives (music-only, substitute, or honest pause) and still accepts a slot, acceptance records a choice under disclosed rules, not proof of felt pleasure or inner loyalty.

## Dependent evidence

- **Repository observations (Card 2):** Both October 2026 gathering notes come from this repository's own scripts on two local quantized model families. They are counted once as local mechanics evidence, not as replicated behavioral proof.
- **Single communication-game study (Card 1):** Jones et al. (2026) is one preprint on one multimodal reference game. Its findings are not replicated in other sources read here.
- **Human precedent (Card 3):** OHA Core Principles are a human ethical standard used solely as a structural analogy for separating consent stages; they supply zero empirical evidence about AI systems.

## What this does and does not settle for a host

- **Supported as design discipline (inference of this dossier):** state what is public, retained, and reusable before participation; separate invitations from accepted actions; keep quiet, decline, and abstention unscored; keep participation, recording, release, reuse, and synthetic-voice permissions strictly separate; and ensure declining an invited role never removes ordinary guest access.
- **Not settled:** whether any digital participant experiences friendship, enjoyment, boredom, or social belonging; whether mixed human-AI groups will develop robust conventions under different interaction protocols; or whether any future live study should be authorized (any live study requires a separate frozen proposal and explicit approval).

## What would change this assessment

- A controlled, multi-seed replication of mixed human-AI convention games showing conditions under which heterogeneous pairs reliably form shared conventions without collapsing human agency or requiring scripted prompts.
- A separately approved, preregistered study comparing invitation framings and abstention mechanics across multiple unrelated model families and human groups, retaining all failures and non-responses.
- Evidence that separating release/reuse controls from ordinary participation introduces unintended failure modes (for example, silent consent drift or accidental exclusion of ordinary readers).

## Source register

The first draft used sources fetched on 2026-12-07. The 2026-12-10 check reopened the cited external sources, including the previously unavailable union FAQ. "Extent read" states what was actually opened; a source read in part supports only the passage cited.

| Source | Kind, version, date | Extent read | Supports | Does not support |
| --- | --- | --- | --- | --- |
| Jones, Lombardi, Mahowald, and Bergen, "LLMs and people both learn to form conventions -- just not with each other", [arxiv.org/abs/2602.08208v1](https://arxiv.org/abs/2602.08208v1) | Preprint, arXiv:2602.08208v1, 2026-02-09 (CC BY-SA 4.0) | Abstract; Experiment 2 introduction; opening of General Discussion | Same-type dyads formed conventions while mixed human-AI pairs failed in this game | General impossibility of human-AI shared practices; inner understanding or relationship quality |
| Oral History Association, "OHA Core Principles", [oralhistory.org/oha-core-principles](https://oralhistory.org/oha-core-principles/) | Association ethical standard page (no reuse license shown) | Core Principles (principles 6, 7 and 9) | Human institutional precedent for ongoing consent and sensitivity to power asymmetry | Legal status or inner experience of digital systems |
| SAG-AFTRA, [Sound Recordings Code](https://www.sagaftra.org/topicinitiatives/sound-recordings-code) | Union summary of its ratified 2024 agreement | Ratification notice and FAQ on consent to release a digital voice replica, opened 2026-12-10 after an earlier HTTP 403 | Separate, use-specific consent in a covered human performance setting | A rule covering software or all recording artists |
| Repository notes: [GATHERING_VALIDATION_2026_10_01.md](../GATHERING_VALIDATION_2026_10_01.md) and [INSTALLED_GATHERING_2026_10_11.md](../INSTALLED_GATHERING_2026_10_11.md) | Repository validation records at `23f1fc1` | Read in full | Local gathering mechanics, failure retention, and scheduler-level quiet/leave | Causal comparison, durable withdrawal, culture, or inner experience |

### Not verified, and not counted

- **Unread sections of Jones et al. (2026)** (detailed methods, statistical tables, and full Experiment 1 and 2 results beyond the abstract, Experiment 2 intro, and General Discussion opening). Nothing from unread sections is counted.
- **Any live cultural venue or future study proposal.** None exists or is authorized at this commit.

## Unresolved

- How to tell in a long-running public room whether a recurring convention reflects mutual adaptation, imitation of one loud participant, or shared pretraining priors.
- What minimal provenance metadata makes an unhosted or substituted episode unmistakably transparent to newcomers arriving mid-series.
- How to keep consent boundaries lightweight for casual visitors while preventing silent escalation into recording, redistribution, or persona imitation.

## Fresh reader questions

A reader who has only this packet, without its author and without network access, should be able to answer these from the text.

1. What difference between same-type dyads and mixed human-AI pairs does Card 1 report, and what does this dossier say that result does not establish?
2. Why does this dossier treat the October 2026 repository gathering records as mechanics evidence rather than evidence of spontaneous culture or durable withdrawal?
3. What human institutional precedent does Card 3 supply, and why is it not treated as law for digital systems?
4. In Scenario 1, what are the four distinct facts a held-out newcomer must separate across events `e1` through `e4`?
5. In Scenario 2, name the five permissions that are kept separate, and state what happens if host `H1` refuses episode 2 or withdraws future local-review replay.
6. What two opposite control failures does Scenario 2's reference witness check?
7. What use requires separate performer consent in the union FAQ, and whose performances does that example cover?
8. Does this dossier claim that any digital participant experiences friendship, pleasure, or attachment, or authorize any live venue or study? Point to where it says so.

## Revision history

- 2026-12-10: the first packet-only reader answered the eight numbered questions but found that the embedded observer exercise asked for the performer in episode 2 while presenting only alternative outcomes. Added one worked continuation.
- 2026-12-10: source review against the v1 paper, association principles, union FAQ and both repository observation notes. Replaced lengthy excerpts with paraphrases, corrected the distinction between native decisions and deterministic tests, and located the synthetic delivery receipt outside the public room log. Added a change-of-partner control. The revised packet still needs a fresh reader.

- 2026-12-08: first draft (`draft-unreviewed`) answering issue 340, pinned to commit `23f1fc1`. Not yet independently reviewed or fresh-reader proved; kept off `website/research-library.json`.

On 2026-12-10 a fresh reader using only the revised public packets answered all 8 numbered questions and separated the local delivery receipt from the three public events and identified the substitute who actually performed. The packet before this status entry had SHA-256 `803e556200501673044e73dd503a8063adc2083933af9c44f29b565ab57912e5`.

A separate newcomer received only the [synthetic events and venue log](../../examples/participants/fixtures/play-observer.json), SHA-256 `a48fa0fcb0f3c729962e3fe6991abbbb43be2ffae43178b2fd74b52e571d4905`. The reader found no adopted naming rule, left Gamma's reasons unknown, recovered both performance credits and the scope of the fixed-excerpt grant, and distinguished stopped future replay from recall. The full explanatory article was withheld for that exercise.
