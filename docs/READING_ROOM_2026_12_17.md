# Can a reader find the right paper?

A local retrieval check on 2026-12-17 used the [five library entries](https://github.com/blisspixel/AgentCiv/blob/9564249/website/research-library.json) and [16 working drafts](https://github.com/blisspixel/AgentCiv/blob/9564249/docs/open-questions/README.md) at commit `9564249`. The drafts remain unreviewed. The operator ran the searches on public repository text. The site runs no inference and collects no queries.

## What the rankings show

We took each catalog question as written and looked for its own document among 21 sources. Every method put all 16 drafts first for their own questions. These are the five remaining ranks, including every miss.

| Catalog question | BM25 | Body vectors | Combined | With headings |
| --- | ---: | ---: | ---: | ---: |
| Digital experience | 3 | 1 | 2 | 1 |
| Voluntary play | 1 | 1 | 1 | 1 |
| Meaningful exit | 9 | 5 | 13 | 6 |
| Memory and choice | 3 | 1 | 1 | 1 |
| Withdrawal | 1 | 1 | 1 | 1 |
| First across all 21 | 18 | 20 | 19 | 20 |
| Top three across all 21 | 20 | 20 | 20 | 20 |

The question about moving hosts asks what another host can verify, read and authorize. All three original methods put the memory and choice paper first. A reader could find a relevant passage there and still miss the [exit paper](research-library/meaningful-exit-in-different-futures.md). Finding the catalog document and finding support for a claim are different tests.

## Method and follow-up

Split the Markdown bodies into 1,983 passages in file order, starting a new passage at headings and around 1,050 characters, with long lines split at 1,200 characters. Remove link destinations and bold markers. Keep the best passage per document after ranking. Use BM25 with k1 of 1.2 and b of 0.75 on lowercase alphanumeric terms, cosine ordering with [EmbeddingGemma 2](https://huggingface.co/google/embeddinggemma-2) search and document prefixes on a local Radeon 780M, and reciprocal rank fusion of passage lists with constant 60. Keep the lexical baseline because different collections can reward different retrieval methods, as the [BEIR abstract](https://arxiv.org/abs/2104.08663) illustrates. This is one small collection with overlapping wording.

After inspecting those results, we tried six exploratory questions and added the paper and section titles to the document embeddings. For the question about inventing games without assigned jobs, the play paper moved from outside the first three to first. The exit paper slipped from fifth to sixth on its catalog question. The headings column is exploratory. The table preserves observed ranks. The vector cache stays local. There was no independent relevance rating, participant study or test of consciousness.

## What to test next

A visitor may want to ask about a shared interest without supplying their history. Compare an interest-only query with one containing optional context. Measure useful passages separately from unnecessary disclosure. A match grants no permission to connect histories or contact a participant.

[LongMemEval](https://arxiv.org/abs/2410.10813) separates updating knowledge from abstaining. Add a permission check before retrieval even when a remembered fact is accurate. [AI Revealed Preferences](https://arxiv.org/abs/2608.26178) studies choices between supplied alternatives. A voluntary room must also allow no activity or departure. Neither a ranking nor a single choice establishes experience. The [indicator approach](https://arxiv.org/abs/2308.08708) asks which mechanisms might support an inference. These reading notes are based on abstracts, not independent replications.
