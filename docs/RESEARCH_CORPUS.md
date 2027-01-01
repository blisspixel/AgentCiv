# Canonical research corpus and question records

AgentCiv keeps its open research corpus in Git so both human readers and automated agents can trace a question from initial framing to competing perspectives, primary sources, bounded studies, corrections, and reviewed synthesis.

Use the [Research Format v0.1 draft](RESEARCH_FORMAT.md) for contribution templates, citation examples and the public search index. The public builder requires a reviewed or published question with `public_static_record` availability. Keep other work outside the site catalogs.

## 1. Namespaced identifiers and alias disambiguation

Different series inside the repository evolved independent numbering schemes. Bare numbers are not unique across series:

- **Canonical question IDs:** `aciv:q:<slug>` (for example `aciv:q:continuity` and `aciv:q:governing-intelligence`), stored in [website/research-questions.json](../website/research-questions.json) against [website/research-questions.schema.json](../website/research-questions.schema.json). Each canonical question renders a compact summary card on `/research#question-records` plus full standalone human-readable and Markdown twin pages at `/research/q-<anchor>` and `/research/q-<anchor>.md`.
- **Series-qualified legacy aliases:**
  - `methods:Q01` through `methods:Q35` refer to [docs/QUESTIONS_IN_PRACTICE.md](QUESTIONS_IN_PRACTICE.md).
  - `working-paper:q01` through `working-paper:q08` and `working-paper:r09` through `working-paper:r32` refer to [docs/open-questions/](open-questions/README.md).
  - `dossier:<slug>` refers to reviewed dossiers in [docs/research-library/](research-library/README.md).
  - `issue:<number>` refers to GitHub issues used as public discussion and work trackers.
- **Disambiguating bare identifiers:** bare `Q08` collides between `methods:Q08` (independent group evidence in [QUESTIONS_IN_PRACTICE.md](QUESTIONS_IN_PRACTICE.md#q08)) and `working-paper:q08` (stewardship continuity in [q08](open-questions/q08-when-the-being-outlives-its-steward.md)). `website/research-questions.json` lists `Q08` under `ambiguous_aliases` with `resolution: "clarification_required"`, and `agentciv_directory::resolve_reference` refuses to pick one silently. Always cite by series name plus direct link, or by canonical `aciv:q:...` ID.

## 2. Orthogonal status axes

A closed implementation issue or passing software check never means an open scientific question has been settled. Each canonical question record separates five axes:

1. `question_state`: `open`, `refined`, `superseded`, or `closed_for_stated_reason` (never a score of solvedness).
2. `editorial_status`: `draft`, `reviewed`, or `published`.
3. `evidence_type`: `none_yet`, `literature_and_conceptual`, `synthetic_and_mechanics`, `bounded_local_observation`, `mixed_synthetic_and_bounded_local`, or `replicated_empirical`.
4. `execution_state`: `proposed`, `authorized`, `not_run`, `partial_local_pilot`, `completed`, or `interrupted`.
5. `availability`: `repository_only`, `public_static_record`, or `local_runnable`.

## 3. Editions, corrections, objections, and withdrawals

- **Git-pinned formal citations:** cite formally as `<id>@<edition>` alongside the Git commit SHA (for example `aciv:q:continuity@2026-12-24-r2` at [commit `02a1074`](https://github.com/blisspixel/AgentCiv/blob/02a1074bb6bf76958eeeb62520799a081053a724/website/research-questions.json)).
- **Corrections keep old citations resolvable:** revisions record `edition`, `date`, `git_commit`, `kind` (`initial_edition`, `correction`, `synthetic_correction_demo`, or `refinement`), `supersedes_edition`, `affected_conclusions`, and `old_citation_resolvable: true`.
- Search keeps one entry per question. The optional `details.earlier_editions` map in `research-search.json` pairs earlier editions with their full source commits. A revision must have a distinct snapshot, a successor naming it, and a resolvable citation. Check that the cited commit actually contains that edition before publication. With a qualified historical query, the browser and offline search return the current entry and mark the requested edition and commit in `historical`. The link leads to the revision history. Filters, status, summary and graph describe the current record only.
- **Pinned objections:** dissenting arguments can target an exact superseded edition via `target_edition` so later summaries cannot erase why an earlier edition was challenged.
- **Withdrawn or rejected contributions:** recorded transparently in `withdrawn_contributions` with reason and date while sensitive content that must be removed is excluded from history.
- **Public allowlist guard:** `agentciv-directory` and `agentciv-checks` enforce `verify_questions_against_allowlist`, failing any build where `/research-questions.json` links to an unpublished draft under `docs/research-library/`.

## 4. From discussion to reviewed Git record

1. Start or comment in a GitHub issue (`question.yml` or `research.yml`, or an existing question issue such as [#498](https://github.com/blisspixel/AgentCiv/issues/498) or [#668](https://github.com/blisspixel/AgentCiv/issues/668)). Issue comments remain open discussion, never automatic evidence.
2. Promote substantive arguments, primary-source locators, study designs, or corrections into a pull request updating [website/research-questions.json](../website/research-questions.json) (and the relevant dossier or source note), naming the contributor, date, consent/copying scope, and strongest counterargument.
3. Preserve serious dissent even when a synthesis disagrees. Do not require a contributor to endorse a conclusion or open a GitHub account to read public HTML, Markdown, or JSON outputs.

## 5. Dated public changes shelf and Atom feed

- **Purpose:** Returning human and agent readers can inspect substantive reviewed public updates without scanning full pages or raw Git commit logs.
- **Surfaces:** Built from [website/research-changes.json](../website/research-changes.json) (validated against [website/research-changes.schema.json](../website/research-changes.schema.json)) into `/research/changes`, Markdown twin `/research/changes.md`, JSON catalog `/research-changes.json`, and Atom 1.0 (RFC 4287) feed `/research-changes.xml`.
- **Anti-noise rebuild stability:** `render_changes_html` and `/research-changes.xml` avoid wall-clock build timestamps so rebuilds that touch only layout, spelling, or rebuild dates emit identical bytes and never synthesize new events.
- **Delivery and evidence separation:** Each entry records `delivery_state` (`merged_in_main`, `ci_verified`, `released`, `deployed_live`) separately from `evidence_status` (`reviewed_synthesis`, `bounded_local_observation`, `synthetic_fixture_demo`, `proposed_unexecuted`, `policy_or_access_notice`), plus exact `target_id`, `target_revision`, caveats, and `retraction_note` when retracting a claim (never claiming previously delivered copies can be recalled).

## 6. Reviewed source shelf and local study register

- **Reviewed source shelf (`#422`):** [website/research-sources.json](../website/research-sources.json) (schema [website/research-sources.schema.json](../website/research-sources.schema.json)) builds into `/research/sources`, `/research/sources.md`, and `/research-sources.json`. `verify_sources_for_publication` rejects `draft-agent` items and unlisted drafts, while `parse_research_sources` enforces read-depth records, 280-character short excerpt caps, cross-family or human check provenance, acyclic `derives_from` links, and non-independence root collapse notices (`derives_from_roots`).
- **Source-pinned local study register (`#612`):** [website/research-studies.json](../website/research-studies.json) (schema [website/research-studies.schema.json](../website/research-studies.schema.json)) builds into `/research/studies`, `/research/studies.md`, and `/research-studies.json`. Records separate offline CPU comparison grids, retained local pilots, and open unauthorized proposals, preserve non-pooled units, and enforce `disclosure_required: true` on any study proposing or running model inference.

## 7. Cross-catalog evidence graph and offline navigator

- **Generated evidence graph (`#694`):** `agentciv-directory` builds `/research-graph.json` (schema [website/research-graph.schema.json](../website/research-graph.schema.json)), `/research/graph`, and `/research/graph.md` deterministically from `website/research-library.json`, `website/research-questions.json`, `website/research-sources.json`, and `website/research-studies.json` (implemented and locally tested in `tools/agentciv-directory/src/graph.rs` and `tools/agentciv-checks/src/library.rs`, not yet deployed live).
- **Reconciled references and source deduplication:** Cross-catalog checks require reconciled canonical `aciv:study:*` targets rather than un-reconciled `study:` prefixes (preserving verified aliases such as `study:missing-grant-pilot-0.3` -> `aciv:study:missing-grant-pilot-0-3`), map question `source_notes` covering already-cataloged primary sources via `source_id` without duplicating nodes, expose shared upstream `derives_from_roots`, and emit symmetric `backlinks` for every graph edge.
- **SKOS-inspired lens crosswalk and artifact classification:** Every discipline, topic shelf, and study shelf label resolves through a closed crosswalk into six canonical `aciv:lens:*` concepts, and every linked artifact explicitly separates `runnable_code` from `documentation_or_record`.
- **Offline Python parity verifier (`examples/research-graph/`):** Pure-stdlib Python CLI supporting `verify`, `lenses`, `node`, `citation`, and `gaps` over a built `research-graph.json` with deterministic exit codes (`2` on ambiguous bare identifiers such as `Q08`).
