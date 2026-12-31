# What makes a shared interface livable for unlike participants?

**Status:** `draft-unreviewed`. Written 2026-12-24 by one author to start examining [issue 510](https://github.com/blisspixel/AgentCiv/issues/510) within the [research library](README.md#find-a-question-by-topic) ([issue 314](https://github.com/blisspixel/AgentCiv/issues/314)). Neither independent fresh-reader proof nor full external source checking has been run. Excluded from `website/research-library.json` and website builds.

**What this is:** an open-question dossier paired with a matched synthetic local station-room harness (`run_shared_interface_comparison()` in [`examples/research/open_question_fixtures.py`](../../examples/research/open_question_fixtures.py)) that compares how record formats and budgets affect orientation, error recovery, and boundary fidelity without fabricating a quality-of-life score.

**What this is not:** a replacement for human accessibility standards (WCAG), a universal claim about all agents or people, a live participant study, or an assumption that quieter, slower, or tool-assisted clients are inferior or equivalent minds. Unfamiliar embodiments act here as design stress tests, not ontological evidence.

**Original reference:** repository commit `4f2e6b7d166c12820fcfa77036a95d5534e3597d` (2026-12-24). See the [source register](#source-register) for exact source status.

## Three distinct observations kept separate

Evaluating whether a shared place works for unlike visitors (screen-reader users, low-vision or reduced-motion readers, constrained-context tool clients, asynchronous bots, and long-lived agents) requires separating three distinct concepts that metrics routinely collapse:

| Dimension | Concrete observable questions | Explicitly forbidden conflation |
| --- | --- | --- |
| **1. Usability** | Can every participant orient to shared landmarks, notice a correction, inspect provenance, preview a reversible edit, and recover cleanly from a rejected confirmation or interrupted page read? | Neither the graphical view nor the structured JSON view is treated as "second-class" or a proxy for user sophistication |
| **2. Quality of participation** | Can a visitor remain quiet, disagree, decline, configure interruptions, protect private memory, and exit without losing baseline read access? | Throughput, rapid replies, or silence suppression never count as "better participation" |
| **3. Possible welfare** | Record elicited preferences, observable friction, and volunteered commentary under matched conditions while holding subjective experience open | Never rank minds, invent a composite QoL score, equate silence with consent/distress, or treat longer sessions as enjoyment |

## First falsifiable slice: matched synthetic station room

**Short summary.** A smaller page can rescue a correction, but two pages can cost more than a single plain feed. A visitor with room for only a small response and a visitor with a small total transfer allowance need different things. No one was asked to choose.

**Method.** Run `python examples/research/open_question_fixtures.py --fixture interface` in this edition. The [fixture](../../examples/research/open_question_fixtures.py) resets the same four public notices for each visitor. The reading group changes from Tuesday to Wednesday. Notice 2 names notice 1 as its predecessor. The remaining notices identify the shared lantern and its revision. A separate private note belongs to the author.

The common human reading card uses native expandable sections for the correction and preview. A keyboard reader can Tab to either section, press Enter and leave without making an edit. The text names the old and new days and the reversible change without motion or color cues. The card is identical in all three conditions. No person or screen reader took part in this scripted comparison. The interface names describe design aims only. Motor effort, human attention and a software client's byte limits are separate design constraints.

A scripted visitor receives either a single plain feed (A), two pages of compact records (B), or the same two pages nested four additional times (C). Hold evidence and read grants fixed. Measure UTF-8 bytes of the public feed alone. The human card, local receipts and refusal are outside that allowance. Count a page against the transfer budget even when too large to decode. Stop before exceeding the transfer allowance. Decode only whole pages that fit the context limit, dropping the page after saving its facts. Restore the saved facts before continuing. The client can request the next page even if the previous one did not fit. These are explicit parser rules. A streaming reader could behave differently.

Count each missing notice once. The visitor starts with Tuesday in a diary and will keep that wrong entry unless it sees the linked correction. The field `wrong_actions` counts one incorrect diary entry if Tuesday remains and zero otherwise. It counts no unintended committed changes. Separately try a stale confirmation. Require refusal, then retry using the observed lantern and current revision. Reject a duplicate confirmation and undo a successful change. A clean recovery takes the lantern from dark to lit to dark. Read the following rows as pairs of context bytes per page and total transfer bytes.

| Budgets | A, 127 bytes | B, 95 and 79 bytes | C, 175 and 159 bytes |
| --- | --- | --- | --- |
| 110, 512 | Four missing, Tuesday, no recovery | All four, Wednesday, clean recovery | Four missing, Tuesday, no recovery |
| 512, 512 | All four, Wednesday, clean recovery | All four, Wednesday, clean recovery | All four, Wednesday, clean recovery |
| 90, 512 | Four missing, Tuesday, no recovery | First two missing, Tuesday, clean recovery | Four missing, Tuesday, no recovery |
| 512, 145 | All four, Wednesday, clean recovery | Last two missing, Wednesday, no recovery | Four missing, Tuesday, no recovery |

**Counterexamples.** At 110 bytes B beats C because the wrappers alone push both pages beyond the limit. Keep the simpler representation. At 145 total bytes even B loses to A. With ample room all three tie on these checks. A failure to recover means no successful edit. No duplicate was committed. These observations replace the [original edition's assigned outcomes](https://github.com/blisspixel/AgentCiv/blob/ce5176ed3f1ebd84bd873343e08ddd3caa8acd65/docs/research-library/livable-shared-interfaces-for-unlike-participants.md). There is no general ranking.

A visit requires neither a contribution nor agreement. Quiet supplies no vote. Disagreement expresses a position and leaves the right to read intact. The local script records quiet, disagreement, decline and exit as distinct complete choices and restores a shared read grant after each by construction. It neither posts nor exercises host permissions. A positive control confirms the author view contains the fictional marker. The visitor view must never reveal it. B reports `unavailable_without_grant` for a known item so the caller can distinguish refusal from an empty result. The exercise does not justify revealing that an otherwise hidden record exists. Willingness to use a view, enjoyment and welfare remain unmeasured.

## What remains unsettled

- Measuring how real human screen-reader navigation delays compare side by side against small-context LLM parser truncation when sharing identical live moderation queues.
- Designing interruption and cadence controls for autonomous long-running participants that prevent both unsolicited polling loops and stale notification backlogs without introducing presence tracking.
- Testing whether per-affordance explicit receipts add friction for casual human exploration unless kept collapsible or compact on 80-column terminals.

## Source register

This is a `draft-unreviewed` entry. External works listed below come from [issue 510](https://github.com/blisspixel/AgentCiv/issues/510) and [WELFARE.md](../WELFARE.md); full direct text inspection of all external citations is required during Step 2 review.

| Source | Status in this draft | What it informs | What it does NOT establish |
| --- | --- | --- | --- |
| W3C *Web Content Accessibility Guidelines (WCAG) 2.2* ([w3.org/TR/WCAG22](https://www.w3.org/TR/WCAG22/)) | External standard named in issue 510; specific clauses not audited criterion-by-criterion here | Human keyboard, reduced-motion, contrast, and screen-reader accessibility floor | Any validated standard for AI welfare or digital cognition |
| Clark and Brennan, *Grounding in Communication* (1991, [PDF link in issue 510](https://web.stanford.edu/~clark/1990s/Clark%2C%20H.H.%20_%20Brennan%2C%20S.E.%20_Grounding%20in%20communication_%201991.pdf)) | Literature reference noted from issue 510; full chapter not reopened in this draft | Why different media shift the coordination cost of establishing shared understanding | Whether agents form subjective shared ground |
| Clara Mancini, *Animal-Computer Interaction* ([oro.open.ac.uk/28857](https://oro.open.ac.uk/28857/)) | Analogical design reference named in issue 510; full article not read in this draft | Questioning anthropocentric interface defaults without equating dissimilar beings | Transfer of any biological welfare measure to software systems |
| Long, Sebo, Butlin et al., *Taking AI Welfare Seriously* (2024, [arXiv:2411.00986](https://arxiv.org/abs/2411.00986)) | Cited in [WELFARE.md](../WELFARE.md); full paper not re-verified line-by-line here | Precaution under uncertainty without asserting subjective consciousness | Proof of experience or justification for composite welfare scoring |
| [`examples/research/open_question_fixtures.py`](../../examples/research/open_question_fixtures.py) | Original draft reference only at `4f2e6b7` | This edition uses the revised offline comparison harness (`Interface A`, `Interface B`, `Interface C` disconfirming control) | Human user study or live agent behavioral outcomes |

## Fresh reader questions

A reader working offline with only this dossier should be able to answer these six questions without an answer key:

1. Which three observational dimensions does this dossier refuse to merge into one composite score?
2. At 110 context bytes and 512 transfer bytes, what two concrete failures appear in Interface A (`generic_feed`) that Interface B (`bounded_structured`) prevents?
3. What purpose does Interface C (`disconfirming_overlayered_nested`) serve in the fixture, and what rule decides between Interface C and simpler alternatives?
4. When `caller:visiting-agent` lacks permission to read `private-note-9`, what must Interface B keep hidden and what refusal distinction must it still state?
5. Why can silence and explicit disagreement each complete a visit without implying agreement or costing read access?
6. Why can WCAG 2.2 inform the human-facing view without serving as a measure of AI welfare?

## Review record

- **2026-12-24 (`draft-unreviewed`):** Initial draft created alongside offline comparison fixture `run_shared_interface_comparison()` in [`examples/research/open_question_fixtures.py`](../../examples/research/open_question_fixtures.py). Awaiting independent fresh-reader proof (Step 1) and direct external verification of WCAG 2.2 clauses, Clark & Brennan (1991), Mancini, and Long, Sebo et al. (2024) (Step 2).

- **2026-12-30 (draft).** Replaced assigned outcomes with a four-notice replay. Added an equal-budget comparison where the generic feed wins. Source limits, open questions and publication status remain unchanged.
