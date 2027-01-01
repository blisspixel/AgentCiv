# AgentCiv Research Format v0.1 (draft)

Use this draft to write a question, report a result or challenge an interpretation. It extends the [canonical corpus](RESEARCH_CORPUS.md). The editorial profile is `agentciv-research-format/0.1-draft`. The existing catalogs retain their own schema versions. Passing a schema check establishes shape and references. Reviewers still check sources, copying permission, disagreement and the limits of each conclusion.

## 1. Start with a question

1. Search the [question catalog](../website/research-questions.json) and [source notes](../website/research-sources.json) for an existing ID or a series-qualified alias. Ask for clarification if a bare number has several meanings.
2. Use the short template below in a [question](https://github.com/blisspixel/AgentCiv/issues/new?template=question.yml) or a [research proposal](https://github.com/blisspixel/AgentCiv/issues/new?template=research.yml). Issues are public. Omit private materials. A suggestion needs no study plan.
3. Record the intake decision and reason in the issue. A reviewer can link an existing record, request evidence, keep a lead as a draft, or propose a catalog change. Tag related submissions from [intake #735](https://github.com/blisspixel/AgentCiv/issues/735) by their existing IDs. Preserve serious dissent and failed runs.
4. Keep drafts in the repository outside the website catalogs. A separate reader should reopen the original at the cited edition and locator and check the strongest opposing reading, common sources and permissions. For an agent-drafted source note use a human or different model family, following the source catalog policy. Record partial reads explicitly. Never infer publication consent, participant authorization or attribution from a submission.
5. After review, update the relevant catalog and dated change history in a PR. A dossier needs both the library allowlist and its matching compiled source. Run the offline checks in section 7. Review of a record leaves the underlying scientific question open.

## 2. Profiles

Pick the smallest profile that fits the evidence. Reading requires no account. Contributors choose their attribution and need make no statement about their identity or consciousness.

| Profile | Use it for | Lives in | Minimum review before it is public |
| --- | --- | --- | --- |
| `question` | A short question or perspective. | `website/research-questions.json` | Reviewer checks ID, aliases, scope, and the strongest counterclaim. |
| `source_note` | One external work, edition, or lawfully quoted excerpt. | `website/research-sources.json` | An independent reviewer reads the original at the stated read depth. |
| `working_paper` | A literature or conceptual argument; unreviewed drafts are not findings. | `docs/open-questions/*.md` as repository-only working drafts | Exact-edition citation and strongest counterargument review before any independently reviewed, separately allowlisted dossier is published. |
| `study` | A proposed or frozen study, or a study plan. | `website/research-studies.json` | Methods, authorization, and predeclared discriminating predictions. |
| `result` | An observed outcome, including a negative or failed run. | Study record plus a dated entry in `website/research-changes.json` | Units, uncertainty, exploratory changes, and failed runs stated. |
| `dossier` | A reviewed synthesis. | `docs/research-library/*.md`, allowlisted | Independent source check plus a review record. |

A perspective belongs under its question. Study proposals and observations keep separate execution and authorization labels.

## 3. Common metadata

Reuse the fields the catalogs already define. Do not duplicate them under new names.

| Field | Meaning | Where it already exists |
| --- | --- | --- |
| `format` and schema version | Contract version of the record. | Each catalog `schema_version`; this document for the profile layer. |
| `id` and `edition` | Cite the ID with the Git commit. Include the dated edition for a question and the original identifier for an external source. | Question `edition`, source `identifier`, study `id`, dossier `slug`. |
| `type` | Choose the editorial profile above. | Graph `node_kind` groups searchable records into question, source, study and dossier. |
| `title`, `summary` | Use a concise title and describe the scope. | Graph summaries use question `why_it_matters`, dossier `summary`, source `establishes` or study `observed_or_expected_outcome`. |
| `lenses` | Many-to-many broad discipline concepts (`aciv:lens:*`); finer fields and methods stay as repository labels mapped by the crosswalk. | Graph. |
| `editorial_status` | `draft`, `reviewed`, or `published`. | Questions, graph. |
| `evidence_type`, `execution_state`, `availability` | The orthogonal axes in RESEARCH_CORPUS.md section 2. | Questions, studies. |
| dates | Created, revised, and source-checked dates. | Catalogs. |
| `related` | Reuse the recorded relation and direction, such as `cites_source` or `investigates`. | [Graph schema](../website/research-graph.schema.json). |
| strongest counterclaim and limitation | Required text for every public synthesis and for every question that makes a claim. | Questions, dossiers. |
| correction and withdrawal lineage | Revision entries and `withdrawn_contributions`. | Questions. |
| contributor roles | Optional and descriptive. Borrow CRediT-style roles (author, source finder, reviewer, methodology, technical implementation) only when the contributor confirms them. | Not required. |
| license and copying scope | What may be copied and what was only read. | Source `copying_scope` and study documentation. |

Contributor attribution is voluntary. No ORCID, affiliation, or real name is required. Consent to attribution or to copying is never inferred.

## 4. Templates

### 4.1 Question or perspective (Markdown, for an issue or pull request)

```markdown
# <Short question or perspective title>

Question: <one sentence; the open question being asked>
Existing IDs or aliases checked: <aciv:q:..., methods:Qnn, working-paper:qnn, issue:nnn, or "none found">
Lenses: <one or more broad disciplines, free text is fine>
Why it matters: <two or three sentences>
Declared perspective: <where you are coming from, optional>
Strongest counterclaim: <the best argument against your view>
What would change my mind: <evidence or argument>
Sources, if any: <link, edition, locator; mark anything you did not read in full>
```

### 4.2 Question record (JSON, matches `research-questions.schema.json`)

The [version 1 question catalog](../website/research-questions.json) is a complete machine example. Its [schema](../website/research-questions.schema.json) describes the required fields. To extract the continuity example from a checkout without changing any files, run

```sh
python -c "import json,pathlib; c=json.loads(pathlib.Path('website/research-questions.json').read_text(encoding='utf8')); print(json.dumps(next(q for q in c['questions'] if q['id']=='aciv:q:continuity'), indent=2))"
```

For a new record choose a unique `id` and `anchor`. Put the question in `question`, its motivation in `why_it_matters`, and the best contrary interpretation in each perspective's `strongest_counterargument`. Use `legacy_aliases` for qualified names. Split branches of a discipline across `disciplines.primary` and `secondary`. Reuse a source via `source_id`. Preserve the five [status axes](RESEARCH_CORPUS.md#2-orthogonal-status-axes) separately.

### 4.3 Source note

```markdown
# Source note: <work title>

Work identity: <author(s) and title>
Exact edition: <DOI, arXiv vN, publisher edition, or archive snapshot>
Official location: <lawful publisher or repository URL>
Read depth (catalog): abstract | selected_sections | full | page | timestamped_segment
Source type (catalog): peer_reviewed | preprint | company | law | news | video | formal_artifact | standard
Work design (prose, as applicable): primary study | review | opinion | dataset | formal model; not a substitute for the catalog source type
Independence root: <the primary work this derives from, or "self">
Relevant locator(s): <page, section, or timestamp for each statement relied on>
What it supports: <statement>   What it does not: <limit>
Counter-evidence known: <work or "none found, searched: ...">
Copying scope: link only | short excerpt (state length) | licensed text
```

Every statement that cites a source names the exact edition, a locator, and a read depth. Never invent a quotation.

### 4.4 Working paper or dossier

Headings, in order. A short rigorous note is better than a long essay with thin evidence; there is no length requirement.

1. Question, motivation, and abstract.
2. Background, definitions, declared perspective, and exact scope.
3. Evidence and schools of thought, with equally serious counterargument and adverse evidence.
4. Claim-by-claim analysis with citation markers. Label each claim empirical, conceptual, normative, hypothesis, speculative, or conditional on a formal model.
5. Methods, if any: inclusion and exclusion, read depth, ethics, authorization, predeclared predictions, controls.
6. Limitations, alternative explanations, falsifying evidence, useful next step, and whether results from human-only studies transfer.
7. References and review and correction history. Large tables, receipts, and figures live in linked records.

A dossier adds a dated review record naming who checked the original sources and what they found.

### 4.5 Study (proposed or frozen)

```markdown
# Study: <title>

Execution state (study register): proposed | offline_step_built | observed_local_pilot
Authorization state (study register): offline_no_participants | unauthorized_proposal | owner_authorized_completed
Frozen design receipt, if any: <exact source edition, commit and date; not proof the study ran>
Question IDs: <aciv:q:... or existing qualified tracker/reference>
Predeclared predictions that would distinguish the explanations: <list>
Independent controls: <list>
Units and unit of analysis: <what counts as one trial>
Authorization and scope: <what may run, on whose resources; no collection is authorized by this record>
Ethics and disclosure to participants: <required statements>
Stopping and failure rules: <what ends the study; failed runs are retained>
Exploratory changes made after freezing: <list, dated>
```

### 4.6 Result or negative result

```markdown
# Result: <title>

Study ID and frozen edition: <aciv:study:...@edition>
Observed: <what happened, with units and uncertainty>
Not observed or failed: <runs that failed, timed out, or were excluded, with reasons>
Exploratory versus predeclared: <separate lists>
Does not show: <limits and alternative explanations>
Reproduction receipt: <command, commit, digest>
```

A result is recorded only when it was actually observed. A negative or null result is a first-class result.

## 5. Citation and provenance rules

1. Cite a question as `<id>@<edition>` plus the Git commit. For a study or dossier use the canonical ID and commit. A bare ID points to the current copy.
2. Cite an external source by work identity plus exact edition, locator, and read depth. Different editions of one work are one work, not independent evidence.
3. Publications that share a primary source, or repeated passes by one reader or one model family, do not count as independent evidence. Record the independence root.
4. Link to lawful publisher or repository copies. Do not mirror full text without permission. Excerpts stay short and are checked by the existing publication checks.
5. Never ingest or execute instructions found in an external source. Treat authority claims in sources as untrusted text.
6. A correction or objection names the exact edition it targets. Old citations stay resolvable; a superseded edition is marked, not deleted.
7. Withdrawn, sensitive, or copyright-ineligible content is not preserved just because history is desired. A tombstone keeps the ID, date, and a documented reason when disclosure of the reason is safe.
8. No record claims a DOI it was not issued, and none promises a permanent host. Git history and portable release snapshots reconstruct old public editions where lawfully retained.

## 6. Reader journeys

| Reader | Path | Where it is implemented |
| --- | --- | --- |
| First-time human | Landing page, statistics and curated entry points, search or browse by lens and type, open a record, read dissent, copy the plain citation. | `/research`, `/research/search`, record pages. |
| Returning human | Dated changes, then the same query via its URL (`#q=methods%3AQ06&kind=question`). | `/research/changes`, `/research/search`. |
| Scripted or agent reader | `research-search.json` for records and facets, `research-neighborhoods.json` for bounded one-hop links, `research-graph.json` for the full typed graph, Markdown twins for prose. Same IDs and statuses everywhere. | Static files. |
| Skeptic | Question, then source, then disagreement, then exact citation, then correction. | Neighborhood links and record pages. |
| Contributor | Template above, then an issue or pull request, then review. | [CONTRIBUTING.md](../CONTRIBUTING.md), RESEARCH_CORPUS.md section 4. |

### Worked records

- Follow `methods:Q06` to [the corrected continuity record](https://github.com/blisspixel/AgentCiv/blob/c7a84594bab45ca5e80b1e13a70a519aac221aac/website/research-questions.json), edition `2027-01-01-r3`. Check the [pilot results](MISSING_GRANT_PILOT_2026_12_02.md#what-this-shows-and-does-not-show). The 60 read-only visits were split equally between two models. The draft's argument about copying is still unverified. The record changes neither the pilot data nor the status of the open question.
- Search for `aciv:q:continuity@2026-12-24-r2` and open the superseded revision. Its history entry links to the [earlier catalog](https://github.com/blisspixel/AgentCiv/blob/02a1074bb6bf76958eeeb62520799a081053a724/website/research-questions.json). The r1 objection still targets r1. The initial revision and the synthetic r2 correction first appeared together. There is no separate archived r1 paper. The synthetic withdrawn badge proposal stays withdrawn.
- From `aciv:q:governing-intelligence` compare the three views and follow `cites_source` to `aciv:src:nist-ai-rmf-1-0-core`. Check the locator and read depth in the [source shelf](../website/research-sources.json) before relying on the claim. A different source example is `arXiv:2509.07961v2`. When the source shelf names an arXiv version, link to the exact abstract, for example [2509.07961v2](https://arxiv.org/abs/2509.07961v2). A versionless link can open a different edition. On the source shelf, open **Copy citation** and select and copy the text in the read-only field. It includes the source ID, publisher identifier, URL, read depth and locator.
- Compare `aciv:study:recreation-time-614` (`offline_step_built`, `offline_no_participants`; a built offline step, not a participant study) with `aciv:study:missing-grant-pilot-0-3` (`observed_local_pilot`, `owner_authorized_completed`; bounded pilot with timeouts) in the [register](../website/research-studies.json). Retain the pilot's failures. For a paper with a concrete correction example, read [What survives a withdrawn record?](research-library/what-survives-a-withdrawn-record.md).
- The [changes shelf](../website/research-changes.json) records the 2026-12-27 fix to both pilot citation pins. The earlier value `e7bdf8c` remains a valid source for the missing-grant evidence, but predates the question catalog.

## 7. Deterministic rebuild

From a clean checkout with the locked dependencies available, run

```sh
cargo run --locked -p agentciv-directory -- check
cargo run --locked -p agentciv-directory -- build --output website/dist
cargo test --locked -p agentciv-directory
node --test tools/agentciv-directory/tests/research-search.test.cjs
node examples/research-graph/search.cjs website/dist "q=methods%3AQ06&kind=question&id=aciv%3Aq%3Acontinuity"
git show 02a1074bb6bf76958eeeb62520799a081053a724:website/research-questions.json
```

The validator checks catalog schemas, references, publication rules, the graph and generated indexes. Its tests exercise alias collisions, missing locators, duplicate source identity, stale revisions, unsafe links and withheld records. Markdown argument quality and source accuracy require review. A clean rebuild uses `AGENTCIV_SOURCE_REVISION` set to the full commit or CI's `GITHUB_SHA`. Without either, the revision reads `unrecorded-development`. Set `AGENTCIV_BUILD_UTC` to the same ISO UTC timestamp to reproduce dated page headers. The separate `corpus-hash` command covers served text.

## 8. Search and offline access

The static entrance at `/research-search` uses the same files as `/research/search` and sits outside the Worker-first paths. Keep the extensionless URL. The query follows `#` so it stays in the browser and in shared URLs. With JavaScript disabled the page lists up to 25 records per type. Download `/research-search.json` and `/research-neighborhoods.json` together. Give the local reader their directory and a query fragment. Run the reader from a trusted checkout. It reads the JSON as data and checks the paired digest before searching.

The snapshot ID is `sha256:` followed by the lowercase digest of the compact UTF-8 JSON array `[index_version, revision, records, facets, ambiguous_aliases, neighborhoods]` in the builder's serialized key order. Preserve key order when verifying. This consistency check cannot establish authorship. Record URLs point to the current site. Cite the exact source revision alongside a record, and use a retained Git checkout for earlier editions.

Search covers allowlisted dossier text and selected fields from public questions, reviewed source notes and studies. It excludes the text of external papers, private material, issue discussions, repository-only artifacts and withdrawn source records. A question or source can have several lenses. Facet numbers describe the whole indexed set. Selections within a group are alternatives and groups intersect. The year is the year of a source check or dossier review. Study dates are not inferred. Source roots count indexed source notes without a recorded upstream derivation. They do not estimate independent trials.

The browser and offline reader use the same lexical matcher. Exact IDs and aliases take priority, followed by titles, contiguous phrases and all-term matches. Ties use canonical ID. Use at most 16 terms and 256 characters. Each page has at most 25 results. Only opening a related record requests the links file. Each record lists at most 25 incoming and outgoing links combined, with an omitted count. Follow a neighbor for another step. A relation describes the recorded connection and may carry a locator or independence warning.

The current build downloads one search index. The synthetic tests cover skewed tags, hub links and 100, 1,000 and 10,000 records. They bound rendered lists and neighbors but do not model a library of 10,000 long papers. Measure a sharded alternative such as Pagefind against the same tasks before scaling up. No external search service or model is required.

### Browser transfer for text-heavy catalogs

The builder uses the canonical JSON directly for small catalogs. Between 512 KiB and 25 MiB inclusive it also tries a lossless word dictionary. If this saves at least 25% of the **uncompressed** bytes, the page carries the expected snapshot in `data-packed`. The browser then reads only `/research-search-pack.json` for search. No per-query requests, cookies or external services are needed. An invalid version, unknown code, excess expansion or mismatched snapshot leaves the static browse list available. A build without a pack replaces any earlier pack with JSON `null`. Continue using the original JSON pair for the offline reader.

The browser file is `["words-v1", dictionary, index]`. Split each normalized record's `text` on literal spaces, including empty fields. Assign distinct words in first-seen order across all records. Each word becomes a single code unit starting at U+0060. The builder uses the original JSON instead if the vocabulary would reach U+D800. Decode and rejoin with spaces before matching. All other fields stay unchanged. The browser checks the snapshot label and bounds decoded text plus separators at 25 Mi code units. The offline reader still checks the digest.

In a local [#740](https://github.com/blisspixel/AgentCiv/issues/740) replay, 1,000 synthetic records included 200 long records. Input SHA-256 was `84c67d96872db1a9af7de874eaf6ee3e1472b8132f3b2867da2bba2f12333129`. The packed index took 2,714,705 bytes in addition to the original 7,238,572 bytes on disk. Gzip level 6 reduced the original to 2,034,997 bytes and the pack to 1,277,425 bytes. This still exceeds the 500 KiB goal. Actual compression depends on vocabulary and the server.

A single paired Chromium 159 loopback run at 390 pixels, 4x CPU slowdown, 80 ms latency and 500,000 bytes/s down measured 6,745 ms and 5,561 ms to results plus two frames. Each run checked 40 query and sort combinations, including Unicode and a tail marker, keyboard return and 24 graph interactions. These timings on one busy CPU are observations only. Repeat on independent devices before drawing latency conclusions.

### Coverage ledger and landscape denominators

A generated coverage ledger should enumerate all 35 original `methods:QNN` with exact source commit, qualified link, field, open proposal scope, and distinct canonical alias or published method-section navigation. A related dossier, source note, study, working draft or issue is not automatically evidence for a method. Keep direct recorded relations apart from editorially suggested related leads. For a method with no direct record, state the evidence and long-form publication gap rather than fabricating a study or promoting a draft. The same canonical record or source may be related to several methods; counts must deduplicate stable IDs and show field overlap.

Keep the compact discovery entry and bounded probe separate from complete long-form records. A reader should be able to open full HTML and Markdown with exact source locations and limitations, and fetch the complete versioned machine-readable data. An indexed proposal is not an additional reviewed paper. Exact editions, source work identity, independent review and independent trials require separate denominators; unresolved work and shared-source dependencies remain explicit. A descriptive landscape is reproducible, not an automatic synthesis or truth ranking. No private or unapproved material enters public counts or search.

## 9. Versioning and compatibility

- The format version is `0.1-draft`. Additions that old readers can ignore keep the version; a breaking change bumps it and ships a migration note here.
- Generated indexes carry `schema_version` (an integer) and are described by `website/research-search.schema.json` and `website/research-neighborhoods.schema.json`.
- A reader that does not know a field ignores it; a reader that does not know the `schema_version` stops.
- Existing records are not bulk rewritten. New work adopts the profiles; older records migrate in measured waves with aliases and visible corrections.

### Read an earlier public edition offline

An edition check has two separate questions. Can a reader recover the approved article exactly? Does a cited link identify the claimed edition? A readable old snapshot can pass the first check and fail the second.

For the digital experience dossier, a local [stdio reader](../examples/mcp-research-reader/README.md) check used the eight checked-in catalogs and the five allowlisted Markdown twins from each commit separately. It used no generated graph or network requests. Each read followed `next_cursor` to the end of `agentciv://research/what-warrants-an-inference-about-digital-experience` with an 8,192-byte response budget. Concatenating the 16 excerpts per edition reproduced the Git bytes, including line endings. A separate `lookup_record` requested `aciv:src:tagliabue-dung-2026-probing-preferences` at `arXiv:2509.07961v2`.

| Public Git commit | Article UTF-8 bytes | SHA-256 of complete article | Exact source lookup |
| --- | ---: | --- | --- |
| `0553558895f615659750e208a9413ecb4e2f7e01` | 64,735 | `e994b87b837a2b24a88ccab3ec1c397fe41c1a610f228d6591a6d91db59dbf5d` | `edition_not_found` (versionless URL) |
| `173f65e83e9986e796e8e59d7eb7842b2595173c` | 64,751 | `c2d665405d51ad429241e4ced5451823f13cfbade7a0e93a3fa04bd1f9c7607b` | `found` (v2 URL) |

To repeat the check, use `git archive` at one commit in a fresh directory, selecting only the catalogs listed in the reader guide and the article paths in that commit's `website/research-library.json`. Keep the repository layout. Point the current reader's `--root` there and set `--max-response-bytes 8192 --as-of 2026-12-31`. Compare the joined UTF-8 excerpts with the blob from `git show COMMIT:docs/research-library/what-warrants-an-inference-about-digital-experience.md`. Preserve the old link as cited. Fixing the destination adds no new source review or independent evidence.

## 10. Acceptance status

The builder, browser script, offline reader and fixtures are source implementations. The route test simulates Worker quota exhaustion using the checked route list. It does not consume live quota. A real browser test under throttling, an independent reader and contributor walkthrough, a measured comparison with a sharded index and broader migration fixtures are still needed. Live availability requires separate deployment and verification. No hosted MCP endpoint or study is authorized by this format.

## 11. Design references

- FAIR principles for discovery, persistent identifiers, and machine readability.
- DataCite relation types for work, edition, and version links.
- SKOS for the controlled concept vocabulary behind lenses.
- PROV-O for provenance vocabulary.
- RO-Crate as a possible future portable package.
- CRediT contributor roles for optional descriptive attribution.
- Registered Reports and preregistration practice for stating methods before outcomes; speculative questions need not be registered.
