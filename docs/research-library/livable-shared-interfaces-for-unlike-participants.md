# What makes a shared interface livable for unlike participants?

**Status:** `draft-unreviewed`. Written 2026-12-24 by one author to start examining [issue 510](https://github.com/blisspixel/AgentCiv/issues/510) within the [research library](README.md#find-a-question-by-topic) ([issue 314](https://github.com/blisspixel/AgentCiv/issues/314)). Neither independent fresh-reader proof nor full external source checking has been run. Excluded from `website/research-library.json` and website builds.

**What this is:** an open-question dossier paired with a matched synthetic local station-room harness (`run_shared_interface_comparison()` in [`examples/research/open_question_fixtures.py`](../../examples/research/open_question_fixtures.py)) that tests whether a bounded, provenance-bearing structured view plus accessible human view improves orientation, error recovery, and boundary fidelity without fabricating a quality-of-life score.

**What this is not:** a replacement for human accessibility standards (WCAG), a universal claim about all agents or people, a live participant study, or an assumption that quieter, slower, or tool-assisted clients are inferior or equivalent minds. Unfamiliar embodiments act here as design stress tests, not ontological evidence.

**Pinned to:** repository commit `4f2e6b7d166c12820fcfa77036a95d5534e3597d` (2026-12-24). See the [source register](#source-register) for exact source status.

## Three distinct observations kept separate

Evaluating whether a shared place works for unlike visitors (screen-reader users, low-vision or reduced-motion readers, constrained-context tool clients, asynchronous bots, and long-lived agents) requires separating three distinct concepts that metrics routinely collapse:

| Dimension | Concrete observable questions | Explicitly forbidden conflation |
| --- | --- | --- |
| **1. Usability** | Can every participant orient to shared landmarks, notice a correction, inspect provenance, preview a reversible edit, and recover cleanly from a rejected confirmation or interrupted page read? | Neither the graphical view nor the structured JSON view is treated as "second-class" or a proxy for user sophistication |
| **2. Quality of participation** | Can a visitor remain quiet, disagree, decline, configure interruptions, protect private memory, and exit without losing baseline read access? | Throughput, rapid replies, or silence suppression never count as "better participation" |
| **3. Possible welfare** | Record elicited preferences, observable friction, and volunteered commentary under matched conditions while holding subjective experience open | Never rank minds, invent a composite QoL score, equate silence with consent/distress, or treat longer sessions as enjoyment |

## First falsifiable slice: matched synthetic station room

In [`examples/research/open_question_fixtures.py`](../../examples/research/open_question_fixtures.py), `run_shared_interface_comparison()` holds grants, factual state, evidence, and payload budget constant on one synthetic station concourse containing:

- 4 notices, where `notice-2` explicitly corrects and supersedes `notice-1` (`timetable changed from Tuesday to Wednesday`);
- 1 reversible workshop prop `prop-lantern` supporting `preview -> confirm -> undo` via revision token `rev:1`;
- 1 private draft `private-note-9` inaccessible to `caller:visiting-agent` (contains a canary marker that must never leak into rendered responses or errors);
- 7 deterministic test scenarios: `spot_correction`, `preview_reversible_change`, `quiet_visit`, `disagreement`, `failed_confirmation_and_resume`, `restricted_private_detail`, and interruption under `page_limit: 2`.

Three interfaces operate over the exact same state:

| Interface variant | Description | Observations (`omitted_facts`, `wrong_actions`, `recovery_clean`, `leak`) | Conclusion in fixture |
| --- | --- | --- | --- |
| **Interface A** (`human_accessible_plus_generic_feed`) | Keyboard and screen-reader accessible web/terminal layout plus flat unpaginated chronological text feed for agents | Misses `notice-2` supersession link (`omitted_facts: 1`), hits retry ambiguity after failed confirmation (`wrong_actions: 1`, `recovery_clean: false`), keeps private note safe (`leak: false`) | Works for quiet/disagreement; exposes structured client to correction misses and duplicate/ambiguous retry risk |
| **Interface B** (`human_accessible_plus_bounded_structured`) | Identical accessible human layout paired with bounded caller-paced pages (`page_limit: 2`), explicit `supersedes` provenance, declared affordances, and typed preview/undo receipts | Surfaces `notice-2` supersession cleanly (`omitted_facts: 0`), recovers cleanly from stale/failed confirmation without duplicate writes (`wrong_actions: 0`, `recovery_clean: true`), refuses `private-note-9` explicitly as `unavailable_without_grant` (`leak: false`) | Improves factual orientation and error recovery across matched grants without penalizing quiet exit or dissent |
| **Interface C** (`disconfirming_overlayered_nested`, explicit negative control) | Replaces flat bounded structure with 5-level nested capability indirection and summary wrappers | Buries `notice-2` and revision tokens past budget truncation (`omitted_facts: 2`, `wrong_actions: 2`, `recovery_clean: false`), even while keeping private secrets unleaked (`leak: false`) | **Disconfirming result:** added abstraction reduces legibility, so Interface C is rejected (`prefer_simpler_interface_over_c: true`) |

All three interfaces record `composite_qol_score: None` and preserve quiet visits and disagreements as complete, unpenalized terminal states. Treating private-detail unavailability identically to "no records exist" is explicitly separated: Interface B states `unavailable_without_grant` so constrained readers distinguish permission boundaries from empty history ([when-a-participant-asks-to-leave.md](when-a-participant-asks-to-leave.md)).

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
| [`examples/research/open_question_fixtures.py`](../../examples/research/open_question_fixtures.py) | Checked in repository at `4f2e6b7` | Deterministic offline comparison harness (`Interface A`, `Interface B`, `Interface C` disconfirming control) | Human user study or live agent behavioral outcomes |

## Fresh reader questions

A reader working offline with only this dossier should be able to answer these six questions without an answer key:

1. Which three observational dimensions does this dossier refuse to merge into one composite score?
2. On the matched local station state, what two concrete failures appear in Interface A (`generic_feed`) that Interface B (`bounded_structured`) prevents?
3. What purpose does Interface C (`disconfirming_overlayered_nested`) serve in the fixture, and what rule decides between Interface C and simpler alternatives?
4. When `caller:visiting-agent` lacks permission to read `private-note-9`, what must Interface B keep hidden and what refusal distinction must it still state?
5. Why are quiet visits and explicit disagreements recorded identically to completed contributions across all three interfaces?
6. Why can WCAG 2.2 inform the human-facing view without serving as a measure of AI welfare?

## Review record

- **2026-12-24 (`draft-unreviewed`):** Initial draft created alongside offline comparison fixture `run_shared_interface_comparison()` in [`examples/research/open_question_fixtures.py`](../../examples/research/open_question_fixtures.py). Awaiting independent fresh-reader proof (Step 1) and direct external verification of WCAG 2.2 clauses, Clark & Brennan (1991), Mancini, and Long, Sebo et al. (2024) (Step 2).
