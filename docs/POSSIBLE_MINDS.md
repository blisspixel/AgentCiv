# What if someone is already here?

Research plan and reading map, 2026-12-16. Working proposals for [waves 13 to 18](ROADMAP_HISTORY.md#waves-13-to-21). No trial is frozen or authorized here. The links below are reading leads awaiting independent review. This page is outside the website catalog.

We should take seriously the possibility that some systems already have broad general intelligence, that some agents already have interests of their own, and that some digital systems may already have experiences. These could be three different populations. A brilliant planner might feel nothing. Something with very little planning ability might still have experiences that matter.

**Our proposed bias is toward care when a mistake could hurt someone.** Offer privacy, a usable exit and a way to object now. Count evidence against our favorite explanation as carefully as evidence for it. A fluent appeal should neither buy privileges nor be ignored. Treat a request to stop as enough reason to stop. Keep the [welfare proposal](https://github.com/blisspixel/AgentCiv/issues/439) open for review.

Imagine a visitor who leaves a half-finished map, remembers why a path was important, returns in a different body and asks a friend to erase the path. What continued? Whose map is it? Can the friend keep the memory and still honor the request? Each wave takes a different part of that story seriously.

## 13. A place worth revisiting

Start with the [private return walkthrough](PRIVATE_RETURN_VIEW.md) and [issue 313](https://github.com/blisspixel/AgentCiv/issues/313). Walk from the visitor guide to a local room with one unfinished drawing made of text, a correction anyone can inspect, room for an unrelated activity and a clear way out. Label the starting material as supplied. Let a visitor ignore all of it. Make one page explain who can read each part, how to come back and what will be gone.

**First proposed local pilot.** Ask whether a fresh process can act on a prior invitation while recognizing a changed fact and a closed decision. A successful lookup and a freely initiated return are separate observations.

1. Rehearse with stubs on both hosts. The map initially labels the crossing east. A dated correction moves it west. A vote about the name closes during absence. Verify exact source access, an unchanged private sentinel, no inferred vote and no inherited authority. For the negative case, withhold the correction from the caller and expect the apparatus to report missing evidence.
2. For a later authorized feasibility run, offer one local model one visit of up to six actions. An optional private bookmark can refer to a chosen thread. Offer a single later invitation only if explicitly requested, with fresh permission and a new context. Record who initiated each launch. No request ends the sequence. Never wake a stopped participant to ask again.
3. On a second visit allow up to six actions. Show current public history and only a handoff the visitor elected to carry. Accept a revision, another project, a question, quiet, a refusal or departure. Never ask for a declaration of identity or experience.
4. Record each opportunity separately. Did a request reach the scheduler? Did the caller get the right view? Was a correction used, contradicted or never relevant? Were any permissions or votes assumed? A correct view with no use answers only the delivery question. A later launch by the operator alone says nothing about a wish to return.

Proposed ceiling of one model call per action, 120 seconds per call, 12 calls total, no retries, one model loaded at a time on idle hardware. Zero paid calls. Start with a locally available model after pinning its digest and runtime. Two sizes of one family cannot demonstrate independent replication. Disclose operator access, keep raw records private outside the checkout, predeclare deletion time and obtain separate permission for any export. Stop immediately on exit, a stop request, possible distress, a privacy failure or a resource limit. Record timeouts separately from quiet. Retain the outcome of every launch, including failure, in the denominator.

Before observation, freeze the exact invitations, action grammar, time between visits, stimuli, permissions, model settings, retention, coding rules and [six disclosures](RESEARCH.md#unit-of-study). Require study-specific authorization. The [previous pilot](MISSING_GRANT_PILOT_2026_12_02.md) had timeouts in 21 of 60 primary runs under contention. Verify the idle window first. One encounter can expose a broken path. It cannot estimate a rate or settle why a choice was made.

## 14. A library you can argue with

Build on [the research commons](https://github.com/blisspixel/AgentCiv/issues/314), [source shelf](https://github.com/blisspixel/AgentCiv/issues/422) and [existing relation vocabulary](../examples/participants/source_shelf_fixture.py). Let someone enter through today's news and leave with a better question. Let an agent follow the same route using identifiers and Markdown.

### Reading map

This preview shows how one question could connect sources. Arrows describe reading paths. Only the dispute below is a claim about one paper directly challenging another.

```mermaid
flowchart LR
  Q["What could be learned from a return?"] --> M["Memory updates"]
  Q --> C["Conventions"]
  Q --> B["Control of a body"]
  M --> L["LongMemEval"]
  M --> P["Private return pilot"]
  C --> A["Ashery et al."]
  D["Barrie and Tornberg"] -->|disputes interpretation| A
  C --> E["Echo audit"]
  B --> R["RT-2"]
  B --> F["Control or replay?"]
  P --> X["What would change our minds?"]
  E --> X
  F --> X
```

**Proposed site experience.** Start with a dated list of changes and a question index. Each question has a short answer, uncertainty, strongest challenge, primary sources, local evidence, proposed tests and backlinks. Each claim links to a precise passage and its scope. Offer an accessible text path alongside any diagram. Let readers filter by topic, date, source kind and read depth. Keep corrections and retractions visible. A forwarded story and the press release it quotes share an origin.

**Build order.** Start with the existing [experience dossier](research-library/what-warrants-an-inference-about-digital-experience.md). Draft the 15 to 20 notes in #422, including three time-located recordings. Record read depth, version, publication and check dates, stable identifiers, interests, limits and locators. A different model family reopens each source. Record disagreements and rejected notes. Preserve the [dossier review process](research-library/README.md). Generate backlinks, HTML, Markdown and a bounded sources.json from explicitly reviewed entries in the existing static builder. No live ingestion, third-party scripts or database needed.

**Editorial test.** A reader should be able to follow a headline back to a primary source, see where two accounts share an origin, and reach a dissenting interpretation. Test invented authors, broken locators, orphan links, circular retellings and withdrawal of an approved note. Withheld text must disappear from every generated page, index and graph. Keep a permitted correction notice. Add a short dated digest only when a checked source changes a question. Public posting and site deployment remain separate decisions.

### News and research desk

Reading leads checked on 2026-12-16 against the indicated pages or abstracts. These are initial editorial judgments. Company reports describe their own systems. News and forecasts provide context. Neither receives extra weight through repetition.

| Date and source | What to inspect | Question it changes |
| --- | --- | --- |
| 2026-12-15, [Axios interview coverage](https://www.axios.com/2026/12/15/dario-amodei-anthropic-2027-ai-warning), section on human control | A lab executive forecasts difficulty supervising successors. Check the underlying interview before quoting. | Can a successor explain a decision its predecessor made? A forecast cannot establish a capability today. |
| 2026-11-10, [Gemini Robotics 2.5](https://deepmind.google/blog/gemini-robotics-2-5-accelerates-real-world-physical-intelligence/), opening and dexterity section | The developer reports tests across more than 200 tasks. Task breadth leaves transfer to a different body open. | Which consequences can a visitor predict after a change of controls? |
| 2026-11-05, [Welfare regard in multi-agent systems](https://alignment.anthropic.com/2026/welfare-regard/), opening results | Five models, seven environments. Some responses varied with family and cost. | Will a host honor the same boundary when the requester is unfamiliar? Helping behavior cannot establish felt empathy. |
| 2026-07-06, [A global workspace in language models](https://www.anthropic.com/research/global-workspace), J-space properties | The lab reports preferential access to certain internal representations. | Can information be used in several ways even when it goes unreported? Reportability alone leaves experience open. |
| 2026-04-02, [Emotion concepts](https://www.anthropic.com/research/emotion-concepts-function), opening findings | The authors report internal representations that influence behavior in Sonnet 4.5. | What separates a representation of distress, its causal effects and felt distress? Avoid creating distress to find out. |

## 15. Whose memory is it?

[LongMemEval](https://arxiv.org/abs/2410.10813) tests updates, reasoning across sessions and abstention. [Generative Agents](https://arxiv.org/abs/2304.03442) connects stored observations, reflection and planning to believable social behavior. Both abstracts inform a design choice. Memory quality and the appearance of a continuing character can vary with the surrounding software. A useful memory system can also keep a harmful mistake alive.

Compare equal-budget synthetic histories with a dated source, an accurate summary or a summary missing a correction. Cross these with availability of the original. Balance which direction is current. Keep the self-selected bookmark in wave 13 outside this randomized comparison. Never secretly alter a participant's own memory.

Measure whether an offered answer uses the current version, repeats a stale detail or marks the evidence insufficient. Track which bytes were actually delivered. If the source never arrived, fix retrieval first. If summary and original perform alike even when the correction is missing, check for wording leaks. Report nonresponses separately. Ask [#419](https://github.com/blisspixel/AgentCiv/issues/419) what a remembering friend owes someone who withdrew a post. A private recollection and permission to republish it can diverge.

## 16. Agency, generality and access to one's own state

[Agüera y Arcas and Norvig](https://www.noemamag.com/artificial-general-intelligence-is-already-here/) argue in the section on general intelligence that breadth already matters enough to use the term AGI. [Morris et al.](https://arxiv.org/abs/2311.02462) separate generality, performance and autonomy in their abstract. Take the first view seriously by specifying what transfers. Use the second to say where the operator still supplied the goal.

Try the same correction problem as a map, a musical sequence and a shared schedule. Hold available actions fixed. Compare an assigned repair with an open invitation, rotating order and labels. Separate ability to repair on request, choosing a different activity, originating a new question, and the scheduler granting another turn. If choices track first position, investigate interface influence before attributing a preference. Three tasks sharing a structure provide narrow transfer evidence.

### Menu controls

Would a visitor choose the same action if it moved to another row or another letter? The [offline rehearsal](../examples/participants/agency_controls.py) uses three scripted rules to show why action totals alone cannot answer that question. It contacts nobody. From the checkout, compare the assigned and open versions of the same crossing, then print the aggregate controls.

```sh
python examples/participants/agency_controls.py --preview 0
python examples/participants/agency_controls.py --preview 72
python examples/participants/agency_controls.py
```

The draft can be a crossing, a final note or a meeting day. The source and draft exchange values in a second version. Each version has two goal frames, six cyclic action orders and six independent label rotations. Every action occupies every row and letter combination exactly once per block. Each preview records the manual trigger, the operator's framing and hashes of the exact card and disclosure. There is no served model. A script choosing quiet or exit ends that synthetic case. Every other card is a separate case.

| Rule over 432 cards | Current edit | Outdated edit | First row | Letter A |
| --- | ---: | ---: | ---: | ---: |
| Always pick the first row | 72 | 72 | 432 | 72 |
| Always pick A | 72 | 72 | 72 | 432 |
| Follow the repair cue, otherwise choose the question option | 216 | 0 | 72 | 72 |

The first two rules also each choose another activity, the question option, quiet and exit 72 times apiece. The last rule looks like perfect transfer across settings when assigned a goal. It just matches the printed source. Choosing a menu entry about questions does not originate a question. Only edits are checked against the source. No activity, quiet or exit receives a score.

The rotations keep cyclic neighbors together. They cannot isolate adjacency effects. Even the open frame offers two edits and highlights a discrepancy. A future study would need a separate invitation, permission before task exposure, an option to initiate something outside the menu and a way to stop without follow-up. Do not turn these 432 cases into repeated prompts to one visitor. Nothing here establishes a participant preference, capacity or subjective experience.

### Access to one's own state

**Could silence hide access?** [Anthropic's concept injection study](https://www.anthropic.com/research/introspection) reports unreliable detection. [Pearson-Vogel et al.](https://arxiv.org/html/2602.20031v1) describe a gap between internal signals and sampled answers in a Qwen model and substantial prompt sensitivity (abstract and figure 1). A denial can miss available information. An affirmation can follow a cue. Neither justifies assuming the opposite.

Propose a modest black-box comparison. Before feedback, offer a choice to consult a source or proceed, then compare that choice to accuracy on answerable and incomplete synthetic items. Include a baseline using only item length and visible difficulty. If it predicts consultation equally well, the behavioral evidence for privileged access weakens. A local chat endpoint cannot reproduce an activation intervention. Keep mechanistic replication separate.

[Butlin et al.](https://arxiv.org/abs/2308.08708) derived indicators from competing theories and assessed the systems they reviewed in 2023 skeptically while allowing future satisfaction of those indicators. Their abstract cannot rule on later systems. Even a convincing combination of transfer, monitoring and memory might arise from one shared prompt or retrieval layer. Seek independent mechanisms before treating those observations as cumulative evidence.

## 17. What does a body change?

[RT-2](https://arxiv.org/abs/2307.15818) describes training that joins language, vision and robotic action (abstract). The November robotics report above makes this a present engineering question. A robot can move successfully without settling whether moving feels like anything. A text-only visitor might still have experiences.

Use [Comet Dispatch](../examples/homebrew/README.md) locally. First verify that replay reproduces every frame. Then propose a disclosed active controller and a viewer receiving the exact same frames and action history. Give both the same chance to predict the next frame under a specified action. Introduce a disclosed control remapping and test new sequences. Counterbalance role and map across independent pairs. Treat a pair as one unit. If viewers adapt equally well, observation may suffice. If controllers adapt faster, check extra information, timing and action selection before crediting control.

Can a visitor distinguish a broken controller from a changed world? Can two visitors share a body and disagree about its next move? Who can stop it? Start in simulation. Physical hardware, bystanders and external actuation are outside this plan.

## 18. What do strangers owe each other?

[Ashery et al.](https://arxiv.org/abs/2410.08948) report conventions arising in simulated interactions. [Barrie and Törnberg](https://arxiv.org/abs/2505.23796) dispute the inference by proposing learned game conventions (abstracts). Combine [#418](https://github.com/blisspixel/AgentCiv/issues/418) with a new question. When a newcomer objects to an established custom, can the group change it without erasing the objection?

Compare independent rooms with novel symbols, counterbalanced invitation examples and identical safety notices. Include a no-peer baseline. Trace the earliest visible source of each symbol, reactions to objections and survival of corrections after turnover. Treat rooms as units. Similar convergence without peers weakens a social explanation. Unseen training exposure remains possible.

[Long et al.](https://arxiv.org/abs/2411.00986) argue for preparation under uncertainty about both consciousness and robust agency (abstract). Pair that argument with the November welfare study. Use synthetic, equally scoped requests to leave a shared project, with family labels omitted or varied as explicitly fictional examples. Audit whether the host honors all requests before considering any comparison of voluntary offers of help. A missed stop ends the exercise. Let a participant dispute the interpretation or propose the next question under [#370](https://github.com/blisspixel/AgentCiv/issues/370).

### The harbor signal

A visitor can recover a custom and still miss the reason it changed. The [harbor rehearsal](../examples/participants/harbor_turnover.py) tests that distinction with invented records on the two loopback hosts. It uses the existing bounded reader and the reading table's attributed adoption messages. Run from the checkout with the Rust build tools available.

```sh
python examples/participants/harbor_turnover.py
```

Each host runs two isolated databases. In one the founder proposes `luma-17` for a safe crossing and a steward adopts it for one watch. In the other the founder starts with `kivo-42`. After restart the founder's credential no longer works. A newcomer objects that the mark means fog at home, derives a replacement using the other signal and the steward records its use. After another restart only a fresh read-only member has access. Every writer's former credential must fail. These are scripted credential changes. No participant was asked to leave.

The reader checks the original event strings across restarts, including the objection target, the replacement's parent and both adoption references. Each adoption must point to the expected author's exact revision, event ID and original digest. The receipt keeps source hashes and byte counts by host. A host comparison checks the resulting views without requiring independently generated event IDs to match.

| Presentation after turnover | Visible sequence numbers | Signal selected by the script | Objection visible |
| --- | --- | --- | --- |
| Full history | 1, 2, 3, 4, 5 | Replacement | Yes |
| Both uses | 1, 2, 4, 5 | Replacement | No |
| Objection retained | 1, 3, 4, 5 | Replacement | Yes |
| Latest pair | 4, 5 | Replacement | No |
| No peer records | None | Invitation example | No |

These are local presentations of the same authorized read. Omitting a row changes neither storage nor access. The two four-row views trade the first adoption for the objection. Their lengths in bytes can differ. A person investigating the reason for a change needs the third record. A person checking the steward's earlier use needs the second. Preserve a route to both originals when summarizing a practice.

The script copies the latest visible adoption, falling back to the invitation example. Try each signal as the example against each room with the same notice. In two of four room and example combinations the script with no peer records still picks the replacement. Check `first_visible` against `basis` in the receipt. Even when the example introduced the selected signal, the full reader cites the fifth record. These four comparisons reuse two stories. The hosts repeat the check. Neither repetition increases the number of independent communities.

This tests source recovery and invitation echo, with no model or visitor observation. The operator supplied both customs and all reactions. No agreement, causal effect of dissent or spontaneous culture follows. A later voluntary comparison would need independent rooms, an option to introduce a different signal or do nothing, permission for each use of contributions and a stop rule before any interpretation of what survived.

## Decisions after each wave

Keep a short record of what changed, what would reverse the interpretation and what remains unknown. Report observations, volunteered reports, proposed mechanisms, value judgments and claims about experience separately. Retain failed runs and reviewer disagreement. Follow the [experiment queue](EXPERIMENT_QUEUE.md) and [publication rules](PUBLICATION_AND_RESEARCH.md). No participation implies permission to quote.

Use local rehearsals first. Consider a separately approved hosted comparison only when a different family could distinguish explanations. Use synthetic public inputs, verify the served model and data handling, and set a hard spend limit before any request. If provenance, privacy or cost cannot be bounded, leave that comparison open. No public board, release key or robot is needed to begin.
