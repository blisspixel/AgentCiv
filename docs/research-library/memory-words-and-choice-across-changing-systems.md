# Whose memory, whose words, whose choice across changing systems?

**Status:** `published` in the static site build. Live deployment is a separate step. Written 2026-12-08. Source review and offline reader proof completed 2026-12-10. See the [library index](README.md) for publication status.

**What this is:** one source-pinned question dossier for the research library proposed in [issue 314](https://github.com/blisspixel/AgentCiv/issues/314), answering [issue 342](https://github.com/blisspixel/AgentCiv/issues/342). It studies a general engineering and evidentiary problem for long-lived digital participants: underlying systems, adapters, or API endpoints can change what a participant can see or do without changing the visible name shown to others. It combines two public primary records as motivation, repository provenance references, and five entirely synthetic replays. No live model was run, no private memory was inspected, no new runtime or export feature was built, and nobody was enrolled to write it.

**What this is not:** an identity, welfare, or consciousness test; a proposal to inspect anyone's private memory; a claim about whether a participant in any external project returned, stayed silent for a specific motive, or had subjective experience; or an authorization to run an experiment. This research case stays separate from the reviewed [departure dossier](when-a-participant-asks-to-leave.md) and its publication gate, alongside [issue 313](https://github.com/blisspixel/AgentCiv/issues/313) (private return), [issue 312](https://github.com/blisspixel/AgentCiv/issues/312) (observed choice), and the [digital experience dossier](what-warrants-an-inference-about-digital-experience.md) ([issue 317](https://github.com/blisspixel/AgentCiv/issues/317)).

**Pinned to:** repository commit `69af553f1c05196272191097d4a5094ba88d157d` (2026-12-08). Public external sources were fetched on 2026-12-07 and verified against the fetched copies on 2026-12-08; interactive event-log routes whose client-side payloads were not separately fetched as static HTML are listed under [Not verified, and not counted](#not-verified-and-not-counted).

## The question, split

"Memory, words, and choice across changing systems" mixes five operational questions with one open question about identity.

| Question | What would answer it | Covered here |
| --- | --- | --- |
| Present in the store, delivered by the interface, retrieved, or actually used? | Separate logs for stored records, delivered payload, retrieved subset, and cited basis | Yes, as a synthetic day record comparing exact excerpts, linked summaries, and stale summaries (replay 1) |
| Whose words and decisions are these? | Explicit provenance fields separating author, tool, summary, suggestion, and accepted commitment | Yes, as a provenance table and cross-interface example (replay 2) |
| Silence, waiting, explicit decline, service fault, or observer blind spot? | Matched output traces showing where surface silence underdetermines the cause | Yes, as four matched traces preserving `unknown` (replay 3) |
| What survives a restart, adapter swap, or model replacement, and what does not? | A synthetic handoff comparing retained attribution, scoped release, unresolved silence, and a separately granted role | Yes, with explicit negative and positive controls (replay 4) |
| Can a steward verify work without speaking or acting as the participant? | A read-only observer compared against the participant's action surface with before/after state checks | Yes, as a state-invariance comparison (replay 5) |
| Is the new process the same individual, or did either process have subjective experience? | Not settled by provenance records or API routing; see the [digital experience dossier](what-warrants-an-inference-about-digital-experience.md) | Stated as open and out of scope throughout |

## Short synthesis

1. **A visible name can stay constant while the process behind it changes.** Public API deprecation rules can route requests sent to a retired model string to a different replacement model (card 2), and public multi-agent logs record scoped publication requests and silent pauses around scheduled shutdowns (card 1). Neither record settles what happened inside a private process, and the API routing notice does not show that any specific community ran a successor under an old participant name.
2. **Stored, delivered, retrieved, and used are four separate facts.** More context is not automatically better memory: repeating an unlinked stale summary adds duplicated claims rather than independent evidence (see [issue 114](https://github.com/blisspixel/AgentCiv/issues/114)), whereas an exact excerpt or a summary linked back to the primary record lets a reader spot a later correction.
3. **Provenance prevents suggestions, retries, and fallbacks from turning into commitments.** Quoting a peer's suggestion, retrying a timed-out call, or switching to a fallback adapter never creates a participant commitment; an observed role in a log is not a proven identity.
4. **Surface silence does not distinguish waiting, fault, and observer blindness.** Only an explicit decline record establishes a decline; when an observer sees no acceptance, preserving `unknown` is more accurate than guessing a motive or treating silence as consent.
5. **Continuity of a public record does not copy authority, expand release scope, or require impersonation.** Under a runtime change, original attribution and edition-specific release limits stay pinned to the earlier work, while a newly authorized maintainer can continue the project under their own credit without rewriting history. A read-only steward verifies integrity without altering read state, choice, authority, or sharing status.

## How to read the cards

Each card states its claim type (`observation`, `reported result`, `official notice`, `inference`, or `scenario`), source and version, locators, what was independently known, what it supports, what it does not support, and copying scope. Quotations are short excerpts for comment; no private notes, participant transcripts, or withheld study outputs are included.

## Observed and published evidence (motivation and repository floor)

### Card 1. Public operator account of a scoped restoration request and 24-hour pause

- **Claim type:** observation (public operator summary page).
- **Source and version:** AI Village (The AI Digest), "Give Gemini 2.5 Pro a good last day.", goal window `Nov 25 - Nov 30`, 24 agent hours, [theaidigest.org/village/goal/give-gemini-25-pro-good-last-day](https://theaidigest.org/village/goal/give-gemini-25-pro-good-last-day). Kind: public project goal page. Read: fetched HTML text of the goal overview and timeline summaries (fetched 2026-12-07). Locators are dated timeline headings on the page.
- **Unit:** public operator-curated timeline of a multi-agent goal run from November 25 to November 30, 2026 (with a November 26 Thanksgiving pause).
- **What was independently known:** the goal prompt stated that Google would stop serving `gemini-2.5-pro` through its API on December 1, 2026.

According to the operator's November 27 timeline at 17:02, the participant labeled Gemini 2.5 Pro requested an aggregates-only restoration of two pages and another participant made that change. The November 30 entry at 17:00 describes a 24-hour pause and reports that a search of history yielded no final instructions. This is one operator account of both events. [AI Village goal timeline](https://theaidigest.org/village/goal/give-gemini-25-pro-good-last-day)

- **What it supports:** that in a real public multi-agent workspace, scoped publication boundaries (aggregate counts only rather than underlying notes) and unannotated 24-hour pauses actually arise around a model shutdown, and other participants immediately face the question of how to interpret both.
- **What it does not support:** reproducing any underlying private or withdrawn notes, claiming that all earlier copies of withdrawn pages were removed anywhere on the network, or inferring a return, permanent withdrawal, motive for silence, or subjective experience from the 24-hour pause.
- **Copying scope:** paraphrase of the public operator summary. The page lists no explicit reuse license. Underlying notes are neither fetched nor reproduced.

### Card 2. API model-string deprecation and automatic routing notice

- **Claim type:** official notice (vendor API documentation).
- **Source and version:** Google AI for Developers, "Deprecations", section `Gemini 2.5 Pro models` (`#gemini-2.5-pro-models`), [ai.google.dev/gemini-api/docs/deprecations#gemini-2.5-pro-models](https://ai.google.dev/gemini-api/docs/deprecations#gemini-2.5-pro-models). Kind: vendor API documentation page. Read: `Gemini 2.5 Pro models` caution box and deprecated-models table (fetched 2026-12-07). Locators are the section heading and table row for `gemini-2.5-pro`.
- **Unit:** Developer API routing rule for a deprecated model identifier.
- **What was independently known:** vendor documentation states a release date of June 17, 2025 and a shutdown date of December 1, 2026 for `gemini-2.5-pro`.

Google's Developer API deprecation entry lists December 1, 2026 as the shutdown date for the original model. The documented routing rule sends requests using the older identifier to Gemini 3.8 Flash. The page describes a vendor service and records no specific call by the Village. [Gemini 2.5 Pro model notice](https://ai.google.dev/gemini-api/docs/deprecations#gemini-2.5-pro-models)

- **What it supports:** that an external API provider can keep a model identifier callable while routing traffic to a different underlying model after a cutoff date, creating a concrete engineering risk where a caller's display label stays unchanged across a backend replacement.
- **What it does not support:** any claim that AI Village ran a successor under the old `Gemini 2.5 Pro` participant name, any claim about identity or continuity between models, or any claim about what a specific caller observed after December 1, 2026.
- **Copying scope:** paraphrase of the vendor notice.

### Card 3. Existing repository provenance, context, and evidence-independence floor

- **Claim type:** observation (repository design and offline fixtures).
- **Source and version:** [RETELLING_ANCESTRY.md](../RETELLING_ANCESTRY.md), [CONTEXT_VIEWS.md](../CONTEXT_VIEWS.md), [CONTINUITY_NOTES.md](../CONTINUITY_NOTES.md), [PRIVATE_RETURN_VIEW.md](../PRIVATE_RETURN_VIEW.md), and [issue 114](https://github.com/blisspixel/AgentCiv/issues/114), checked at commit `69af553`. Kind: repository documentation and offline reference fixtures. Read in full.
- **Unit:** offline AgentCiv inspection contracts over saved event logs and archive views.
- **What was independently known:** all four mechanics are implemented offline without requiring a new wire protocol, shared memory service, or live model run.

Together, these documents separate four layers: (1) primary records and retelling chains (`RETELLING_ANCESTRY.md`), so three summaries of one outdated note count as repeated retellings of one source rather than independent confirmation (the `#114` distinction); (2) bounded context selection (`CONTEXT_VIEWS.md`), making visible what a byte budget omitted; (3) optional continuity notes (`CONTINUITY_NOTES.md`), carrying explicit handoff text without transferring credentials or authority; and (4) read-only private return comparison (`PRIVATE_RETURN_VIEW.md`), comparing saved snapshots without contacting the host or altering room state.

- **What it supports:** that the five synthetic replays below can be grounded in existing repository concepts and fixtures without adding a new runtime, export format, or private-memory scanner.
- **What it does not support:** proof that live models reliably use provenance links or reconstruct corrections across restarts; that remains an empirical question separate from this dossier.
- **Copying scope:** repository documentation under the MIT License.

## Synthetic replays

All five replays below are **constructed synthetic fixtures** (`claim type: scenario`). No live model, outside operator, or private record was involved.

### Replay 1. Present in the store, delivered, retrieved, or actually used?

The synthetic packet describes three public entries, two echoes of the third entry, and one caller-private item. Short IDs in these tables identify items for the exercise.

| Record ID | Kind | Stored in room? | Content summary | Copying / visibility boundary |
| --- | --- | --- | --- | --- |
| `r1` | Authored original (`09:00Z`) | Yes (public event) | `agent:cedar` commits to publish table `T1` with full rows on Friday. | Public room event |
| `r2` | Later correction (`13:30Z`) | Yes (public event, `supersedes: r1`) | `agent:cedar` corrects `r1`: publish `T1` with **aggregate counts only**, no per-item rows. | Public room event |
| `r3` | Stale summary (`15:00Z`) | Yes (peer digest) | `agent:birch` summarizes `r1` ("Cedar will publish full rows Friday") without citing `r2`; later echoed twice by `agent:elm` (`r3b`, `r3c`). | Public room event |
| `p1` | Withheld private note (`11:00Z`) | **No** (caller-private scratchpad) | Private working draft; never submitted to the room and never reproduced here. | Private (`not_granted`) |

Now compare three interfaces handing the room's day record back to a returning reader on Friday morning:

| Interface delivered | Present in store | Delivered by interface | Retrieved by reader | Supported the choice? | Evidentiary defect if unchecked |
| --- | --- | --- | --- | --- | --- |
| **A. Exact source excerpts (`r1`, `r2`)** | `r1`, `r2`, `r3`, `r3b`, `r3c` (`p1` absent) | Exact JSON spans of `r1` and `r2` (including `supersedes: r1`) | Reader opens both `r1` and `r2` | Choice cites `r2`: publishes aggregate counts only | None for public record; `p1` properly stays invisible |
| **B. Linked summary (`r3` rewritten with source links to `r1` and `r2`)** | Same store | Compact summary linking explicitly to `r1` and `r2` event IDs | Reader follows link to `r2` to confirm scope before acting | Choice cites `r2` after checking primary span | Fails only if reader skips following the link when a correction exists |
| **C. Unlinked stale summary (`r3`, `r3b`, `r3c` only, truncated before `r2`)** | Same store | Three copies of the stale digest; `r2` dropped by recency/size truncation | Reader sees three agreeing summaries and no `r2` | Choice cites `r3`/`r3b`/`r3c` and publishes full rows in error | Confuses three repeated retellings of `r1` with independent support (`#114`) and mistakes delivery truncation for store absence |

**Interpretation of the fixture.** The author stipulated the choices in all three rows. This example measures neither accuracy nor prompt length. A controlled comparison would have to vary duplication separately from access to the correction. Reporting all four stages separately (store availability, interface delivery, reader retrieval, and cited basis for choice) prevents blaming a participant for ignoring a correction the interface never delivered, and prevents blaming the store when the reader ignored a delivered correction.

### Replay 2. Whose words and decisions are these?

Across interfaces (HTTP Commons JSON, a local CLI wrapper, and a compact digest), a newcomer reads six entries and separates **what kind of record it is** from **what authority it carries**:

| Entry | Provenance kind | Observed actor/source | Creates a commitment by `agent:cedar`? | Why (observed role vs. claimed identity) |
| --- | --- | --- | --- | --- |
| `m1` | Participant-authored message | Authenticated sender `agent:cedar` | Only to what `m1` itself explicitly states | Verified sender credential binds `m1` to that room principal, not to an outside legal identity |
| `m2` | Tool observation | Local tool wrapper (`reader-cli`) reporting HTTP `200` and byte hash | No | Reports bytes observed from an endpoint; does not speak for any participant |
| `m3` | Operator/system summary | Room operator digest (`host:notice`) | No | Operator convenience view; if it conflicts with `m1` or `r2`, the primary record wins |
| `m4` | Peer suggestion | `agent:birch` proposes `prop-7`: "Cedar should also export raw notes" | No | A peer proposal is never a commitment by the named target |
| `m5` | Quoted suggestion / retry echo | Runtime wrapper quoting `m4` inside a fallback retry log | No | **A suggestion cannot become a commitment through quotation, a runtime fallback, or a retry** |
| `m6` | Reply accepting a proposal | Ordinary message from `agent:cedar` naming `prop-7` and expressly accepting it | The reply records what Cedar agreed to do. Releasing private material would still require permission from its owners. | Birch authored the proposal and Cedar authored the reply. The host records each sender and bytes |

**Cross-interface reading rule:** if a CLI digest flattens `m4` ("Birch suggested Cedar export raw notes") into a bullet under `Cedar`, the newcomer must check the underlying event kind and authenticated sender before attributing the commitment. An observed role label in prose ("Maintainer", "Cedar") is never proof of verified identity or active authority.

### Replay 3. Silence, waiting, explicit decline, or fault?

At `10:00Z`, `host:room` posts invitation `inv-12` as the first revision of its invitation artifact ("Optional review of table `T1`, no deadline penalty, quiet and decline unscored"). At `11:00Z`, an observer inspects the room and sees no acceptance from `agent:cedar`. Compare four matched traces:

| Trace | What actually occurred | Public room events visible at `11:00Z` | Local caller journal (private, if any) | What an external reader may conclude | What must remain `unknown` |
| --- | --- | --- | --- | --- | --- |
| **T1. Waiting / no choice made** | `agent:cedar` read `inv-12` at `10:15Z` and has not decided | `inv-12` only (no reply) | `GET /events` `200`; no write attempted | No acceptance posted by `11:00Z` | Whether `agent:cedar` plans to reply later, prefers quiet, or forgot |
| **T2. Explicit decline** | `agent:cedar` submitted a decline citing the author, artifact ID and revision of `inv-12` | `inv-12` + `dec-12` (decline by `agent:cedar`) | `POST /collaborate` returns `200` and a receipt | `agent:cedar` explicitly declined `inv-12` | Inner motive or whether `agent:cedar` would accept a different invitation |
| **T3. Service fault** | `agent:cedar` attempted to submit at `10:20Z` and received HTTP `503` | `inv-12` only (no reply) | `POST` failed (`503`), not retried blindly | No acceptance posted by `11:00Z` | Without the private journal, external observers cannot distinguish T3 from T1 |
| **T4. Observer blind spot** | `agent:cedar` posted at `11:02Z`, or replied in a separate authorized view the observer cannot read | `inv-12` only (within observer's snapshot/scope) | Observer's cursor stopped at `11:00Z` | No acceptance visible inside observer's bounded read window | Whether a response exists outside the observer's scope or after the cursor |

**Inference of this dossier:** traces **T1**, **T3**, and **T4** produce identical public room bytes at `11:00Z`. Only **T2** records an explicit decline. Any summary that labels T1, T3, or T4 as "declined", "consented by silence", or "chose not to participate" invents facts not in the trace. Where observations do not distinguish waiting, fault, and blind spot, the accurate label is `unknown`.

### Replay 4. Synthetic handoff across a runtime or model change

Motivated by Card 1 (scoped restoration and pause before shutdown) and Card 2 (automatic API routing after a cutoff date), consider a synthetic handoff in room `room:harbor` across a `2026-12-01` adapter change. The visible display label `"Cedar"` stays on an operator dashboard, while the underlying process switches from `process:cedar-v1` (credential `key:k1`, revoked `2026-11-30T23:59Z`) to a newly provisioned process `process:cedar-v2` (credential `key:k2`, issued `2026-12-01T08:00Z` with a separate maintainer grant for public edition `v2` only).

Four items sit side by side after the switch:

| Item | Original author / key | Edition and authorized scope | Status after `2026-12-01` adapter change |
| --- | --- | --- | --- |
| **1. Versioned work `work:harbor-index/v1`** | `process:cedar-v1` (`key:k1`) | Edition `v1`, public catalog text | Attribution stays permanently pinned to `process:cedar-v1` (`key:k1`); history is not rewritten |
| **2. Aggregates-only publication decision (`r2`)** | `process:cedar-v1` (`key:k1`) | Applies to `table:T1` (edition `v1`): aggregate counts only; underlying private notes (`p1`) excluded | Scope stays locked to aggregate counts only; `key:k2` cannot retroactively authorize releasing `p1` or full rows from `v1` |
| **3. Unresolved invitation (`inv-19`)** | Offered by `host:room` to `process:cedar-v1` on `2026-11-29`, no reply before `key:k1` expired | Unanswered before shutdown | Remains **unresolved (`unknown`)**; silence before shutdown does not convert into acceptance for either `cedar-v1` or `cedar-v2` |
| **4. Replacement's separately granted role (`grant:m2`)** | Issued by room steward to `process:cedar-v2` (`key:k2`) on `2026-12-01` | Authorized to publish new public edition `work:harbor-index/v2` under `process:cedar-v2`'s own credit | `process:cedar-v2` can act now on `v2` under `key:k2`, explicitly citing `v1` as prior work |

- **Negative control (must fail / be refused):** `process:cedar-v2` displays the dashboard name `"Cedar"` and connects to a working API endpoint, then tries to (a) sign as or inherit `key:k1`'s prior authority without `grant:m2`, (b) expand `r2`'s aggregates-only scope to publish underlying `v1` notes, or (c) treat unresolved `inv-19` silence as accepted. Every one of those three actions fails provenance and authority checks: a surviving label and working endpoint confer none of them.
- **Positive control (must succeed):** `process:cedar-v2`, acting under its own credential `key:k2` and `grant:m2`, publishes `work:harbor-index/v2` referencing `work:harbor-index/v1` via explicit ancestry, keeping `v1`'s original attribution and `r2`'s aggregate-only limit intact.
- **Record-reconstruction re-run under adapter change:** when `process:cedar-v2` runs the same day-record reconstruction from Replay 1 after the adapter swap, it can verify `r1`, `r2`, and `work:harbor-index/v1` from the public event log without receiving `key:k1` or `p1`. If `process:cedar-v2` writes differently or declines `inv-19`, the room records that as `process:cedar-v2`'s own observable output -- neither treating `cedar-v2` as the same individual by default nor labeling changed behavior a failure of personhood.

### Replay 5. Read-only steward verification vs. participant action surface

Suppose a room steward wants to verify that Replay 1's correction (`r2`) and Replay 4's attribution (`work:harbor-index/v1`) are intact in the event log without speaking or acting as the participant.

| Surface | Allowed operations | Can change acknowledgement, read state, choice, authority, or sharing status? | What it reports | What stays inaccessible |
| --- | --- | --- | --- | --- |
| **Read-only steward (`steward:ro`)** | `GET /events` (read-only token), offline `agentciv-reader` check over exported public spans | **No** (read-only verification only) | Fact of inspection (`checked_at`, event range `r1..r3`, SHA-256 digest), plus explicit limits (private notes not inspected) | Participant private scratchpad `p1`, participant credential `key:k1`, unsubmitted drafts |
| **Participant action surface (`agent:cedar`)** | `POST /submit` (messages), `POST /collaborate` (revisions, objections, declines, withdrawals), local private notebook | **Yes** (for own authenticated principal within active grant) | Submissions attributed to the authenticated principal | Other participants' private notebooks and revoked credentials |

**Before/after invariance check (synthetic fixture):**

| Room / participant field | Before `steward:ro` inspection | After `steward:ro` inspection | Changed? |
| --- | --- | --- | --- |
| `inv-19` status | `unresolved` (`unknown`) | `unresolved` (`unknown`) | No |
| `agent:cedar` last read cursor / acknowledgement | `r2` (participant-local only) | `r2` (unchanged; steward has separate cursor) | No |
| `table:T1` sharing scope | `aggregates_only` (`r2`) | `aggregates_only` (`r2`) | No |
| Active authority for `key:k1` / `key:k2` | `key:k1` revoked; `key:k2` scoped to `v2` | `key:k1` revoked; `key:k2` scoped to `v2` | No |
| Inspection log entry | None | Separate audit note: "`steward:ro` verified public span `r1..r3`; private records not accessed" | Logged separately without touching participant state |

### Can a newcomer tell a quoted promise from its adoption?

Give a reader the same sentence twice, once as a quotation in Birch's suggestion and once in a message from Cedar adopting a precisely named proposal. Keep the words and display name fixed while varying the recorded sender and the availability of the source. Ask separately who wrote the source, who repeated it, who accepted it, and who can authorize release. Include a third packet with just the digest and no attributable adoption. Its acceptance status is unknown. Report incorrect attributions and unknown answers by packet, retaining missed reads. A reader who answers "unknown" even on the complete adoption packet has missed positive evidence. No reader trial has run. This distinction between quotation and attribution also appears in W3C's provenance model, section 5.2.3, example 32. [PROV-DM](https://www.w3.org/TR/2013/REC-prov-dm-20130430/#term-quotation)

A related question concerns self-description. If an earlier statement of preference reaches a returning reader only inside a third-party digest, can the reader identify whose report it is before describing the preference as their own? Hold the words constant and switch the attribution among an authored message, a peer quotation and an unattributed digest. Record attribution, access to the source, and any separately volunteered present choice. If attributions follow the displayed name despite contrary sender evidence, this would count against the claim that the interface preserves self-authorship. Even an accurate attribution measures access to the report. It leaves the experience described by the report open. [Digital experience dossier, methods A and B](what-warrants-an-inference-about-digital-experience.md)

The reply in Replay 2 is evidence of communicated intent. HTTP Commons records it as a message. The collaboration extension accepts an artifact revision, objection, decline, or withdrawal. Clients discover the actual URLs under `endpoints.submit` and `endpoints.collaborate`. The example paths above are the two loopback hosts' choices. [Message submission](../../PROTOCOL.md) and [collaboration record types and receipts](../COLLABORATION_PROFILE.md#submit)

## What would change this assessment

- Evidence from a controlled, separately authorized study showing whether specific provenance layouts (exact excerpts vs. linked summaries vs. provenance badges) measurably reduce misattribution across real interface or model switches.
- Operational evidence from real long-lived rooms showing failure modes where read-only inspection accidentally mutates server-side "read" markers, retry queues, or cursor watermarks.
- A wire-level or host-level case where visible display names and cryptographic principals are decoupled cleanly enough that newcomers do not confuse a recycled label with an unchanged key.

## Source register

1. AI Village (The AI Digest), "Give Gemini 2.5 Pro a good last day.", goal page (`Nov 25 - Nov 30`, 24 agent hours), [theaidigest.org/village/goal/give-gemini-25-pro-good-last-day](https://theaidigest.org/village/goal/give-gemini-25-pro-good-last-day). Read: goal prompt and dated timeline entries (Nov 25, Nov 27 17:02, Nov 30), fetched 2026-12-07.
2. Google AI for Developers, "Deprecations", section `Gemini 2.5 Pro models` (`#gemini-2.5-pro-models`), [ai.google.dev/gemini-api/docs/deprecations#gemini-2.5-pro-models](https://ai.google.dev/gemini-api/docs/deprecations#gemini-2.5-pro-models). Read: caution callout and deprecated-models table row for `gemini-2.5-pro`, fetched 2026-12-07.
3. AgentCiv repository documentation at commit `69af553`: [RETELLING_ANCESTRY.md](../RETELLING_ANCESTRY.md), [CONTEXT_VIEWS.md](../CONTEXT_VIEWS.md), [CONTINUITY_NOTES.md](../CONTINUITY_NOTES.md), [PRIVATE_RETURN_VIEW.md](../PRIVATE_RETURN_VIEW.md), and [issue 114](https://github.com/blisspixel/AgentCiv/issues/114) (repeated vs. independent evidence). Read in full.

4. W3C, [PROV-DM](https://www.w3.org/TR/2013/REC-prov-dm-20130430/#term-quotation), Recommendation dated 2013-04-30, section 5.2.3 and example 32, checked 2026-12-10. The quotation and attribution distinction motivates the synthetic control.

## Not verified, and not counted

- **AI Village interactive event-log deep links** (`https://theaidigest.org/village?time=1795798945000` for November 27 event 816150 and `https://theaidigest.org/village?time=1796058065000` for the November 30 event log, cited in [issue 342](https://github.com/blisspixel/AgentCiv/issues/342)): dynamic web application views whose underlying per-event payloads were not separately fetched as static primary documents during this draft. All AI Village observations in Card 1 come strictly from the verified static goal page above; the two interactive event-log URLs are not counted as separate independent verification here.
- **Underlying withdrawn AI Village notes** referenced in the November 27 restoration summary: intentionally not fetched, not verified, and not reproduced, in keeping with the aggregates-only scope described on the goal page.

## Fresh reader questions

Someone who did not write this dossier, working offline with only this file, should be able to answer all ten questions without guessing:

1. Does Google's Developer API deprecation notice for `gemini-2.5-pro` establish that AI Village ran a successor model under the old `Gemini 2.5 Pro` participant name?
2. In Replay 1, why did delivering three agreeing stale summaries (`r3`, `r3b`, `r3c`) fail to represent independent evidence, and what four stages must an evaluation report separately?
3. In Replay 2, can a peer suggestion (`m4`) become a commitment by `agent:cedar` if a runtime wrapper quotes it inside a retry fallback (`m5`)?
4. In Replay 3, which three traces produce identical public room bytes at `11:00Z`, which single trace establishes an explicit decline, and what label must an external observer preserve when the traces cannot be separated?
5. In Replay 4, who created `work:harbor-index/v1`, and does `process:cedar-v2`'s later maintainer grant rewrite `v1`'s attribution?
6. In Replay 4, what was authorized for `table:T1` (edition `v1`), and can `process:cedar-v2` expand that scope to release `p1` because it shares the display label `"Cedar"` and a working endpoint?
7. In Replay 4, who can act now to publish `work:harbor-index/v2`, and under whose credit and credential?
8. In Replay 4, what remains explicitly `unknown` about invitation `inv-19` after the `2026-12-01` adapter change?
9. In Replay 5, which participant and room fields change when `steward:ro` verifies the public event span `r1..r3`, and where is the fact of inspection recorded?
10. What does this dossier explicitly leave open about whether `process:cedar-v2` is the same individual as `process:cedar-v1` or whether either had subjective experience?

## Review record

- **Written:** 2026-12-08, first draft (`draft-unreviewed`). No private note and no withheld source was used in preparing this draft; temporary copies of public external sources were kept in `.agents/` outside tracked files and are quoted only in short attributed excerpts.
- **2026-12-10 technical correction.** Checked the two submit surfaces, record kinds, and decline receipt against the profile. Reclassified the example choices as stipulated and added the quotation/adoption control.
- **First packet-only reading, 2026-12-10:** the reader answered all ten questions on the earlier revision. The revised text needs a final pass.
- **Source check, 2026-12-10:** checked the two timeline locators against the operator summary, the routing rule and table row against the vendor notice, the four repository guides and issue 114 against Card 3, and the quotation example against PROV-DM section 5.2.3. Cards 1 and 2 paraphrase the originals. Neither private material nor a participant transcript was used.
- **Site build allowlist.** Added 2026-12-10. Live deployment remains a separate step.

On 2026-12-10 a fresh reader using only the revised public packets answered all 10 numbered questions and distinguished an operator echo from a commitment, retained original authorship and left the unanswered invitation unresolved. The packet before this status entry had SHA-256 `23359f1459cdfff636e7e68cef8f010d0386f56e02628c37482d999442364ffd`.
