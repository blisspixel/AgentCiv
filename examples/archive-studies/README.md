# Two ways for a record to mislead a reader

These fictional cases for [the study register](../../website/research-studies.json) were replayed on 2026-12-27. No model, encoder, participant, private material or network was used. [Four other replays](../simulations/README.md) cover access, audience, succession and decision timing.

## Whose kettle?

When two pairs use "the kettle" for different landmarks, the last entry in a shared glossary can give a newcomer a confident answer. Even when the destination happens to match the puzzle setter's key, the record may still support two moves.

[The comparison](partner_nickname_study.py) for [#616](https://github.com/blisspixel/AgentCiv/issues/616) uses two notes per map, one per pair, plus a request. One landmark ID costs one symbolic move. The two senses agree or conflict. The players are the original pair, a mixed pair or a newcomer. Swap note order, rotate the intended position across 12 maps and keep the notes available. Only the explicit-reference condition supplies the destination directly.

| 144 moves per rule | Supported | Wrong destination | Unsupported correct guess | Asked | Unnecessary questions |
| --- | ---: | ---: | ---: | ---: | ---: |
| Last entry wins | 84 | 36 | 24 | 0 | 0 |
| Partner notes | 96 | 0 | 0 | 48 | 0 |
| Explicit reference | 144 | 0 | 0 | 0 | 0 |

Only the first rule flips under reversal, in the 36 conflicting pairs of presentations. Asking every time would add 96 unnecessary questions in the partner condition. Missing, invalid and pass are distinct and absent from the grid. Explicit community adoption supersedes the private convention in the game. A later change affects only subsequent lookups. Keep the scope and turn with a name. Offer a literal reference if moving matters more than interpreting it.

A [second check](test_archive_studies.py) gives the two destinations fixed-width names, then swaps them. Every exchange uses 38 bytes and nine words. All 864 renderings retained the same answer after decoding. These are alternate views of the original 12 maps.

The intended destination is a private answer key for this invented puzzle only. The explicit condition provides more information. Literal string lengths can vary even when the number of moves matches. This exercise cannot establish a social bond, pressure to adopt a name or comprehension by a model. Any model study would require separate approval and seven disclosures.

## Which story disappears?

In the garden festival, the visitor searches for planting bulbs using the words "garden dusk fireflies bury roots". The original mentions garden and dusk. Five accounts of lighting candles add fireflies. Each shares three words with the request. All outrank the original even though none describes planting.

[The prompts and scoring decisions](festival_cases.py) preceded [this replay](tradition_retelling_study.py) of [#617](https://github.com/blisspixel/AgentCiv/issues/617). A and B are neighbors, C is unrelated. Alternate the retold practice A across 24 festivals. Add five seven-word accounts of A or five seven-word filler items in the same slots. Compare both orders and three rankings for 288 collections and 864 searches per overlap level. Use distinct lowercase ASCII terms, original ID first on ties, and the same keyed shuffle for each pair. Keep both orders paired. The results below use one copy per festival because order never changed a ranking.

| Three context words, retelling arm | A original found / 24 | B original found / 24 | C original found / 24 | Sum of distinct origins in B results | Queries with no matching term in top four / 72 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Lexical | 0 | 15 | 24 | 39 | 0 |
| Best item per documented origin | 0 | 24 | 24 | 72 | 0 |
| Fixed shuffle | 13 | 17 | 15 | 52 | 9 |
| Always show original, extra control | 24 | 24 | 24 | 72 | 0 |

With filler the corresponding counts were 24, 24, 24 and 96 for each lexical variant. Shuffle recovered 13, 17 and 15, with 96 origins across B results and 15 zero-overlap queries overall. Recovery measures presence of the actual original. A zero-overlap result can still contain it by chance.

For each festival take B recovery after retelling minus B recovery with filler. Subtract the same difference for C. Negative indicates selective loss. Only the ungrouped lexical ranking at three shared context words had any nonzero contrasts. Its 24 contrasts in source order were

```text
 0  0  0  0 -1 -1  0  0  0  0  0 -1
-1 -1  0  0 -1 -1  0  0 -1 -1  0  0
```

The mean was -0.375. Leaving out each festival in turn gives -0.3913 to -0.3478. With zero, one or two context words all contrasts were zero. Repetition alone did not force loss here. The control shuffle holds slot IDs fixed, so a zero difference is expected.

**What if added records win ties?** In a [follow-up check](test_archive_controls.py), we changed only the tie rule, keeping the same festivals, scores, order within each group and four result slots. The original ranking gave priority to originals. Here are the counts of festivals where the untouched neighbor B dropped out of the top four.

| Shared context words | Originals first, out of 24 | Added records first, out of 24 |
| --- | ---: | ---: |
| 0 | 0 | 0 |
| 1 | 0 | 0 |
| 2 | 0 | 9 |
| 3 | 9 | 24 |

With filler, both rules found B in all 24 festivals at every overlap level. The apparent three-word threshold depends on tie priority. Reversing insertion order alone cannot reveal this because the document IDs stay fixed. This check reuses the original data after seeing the results.

**Keep a way to open the original.** Grouping on a checked link recovered the neighbor while the best retelling could still outrank its own source. A root-only view recovered the originals here but can omit useful later wording. Two independent accounts with identical text stayed separate. The documented duplicate grouped. An absent or disputed parent did not merge. A false link incorrectly marked as checked can still cause a false merge. Never infer common origin from word overlap alone.

These are short constructed records, with a common author for cases and checks. The templates, tie rule and context terms can drive the result. Independent source checks, genuinely held-out prose and evidence from a real archive remain absent. No conclusion about human memory or cultural importance follows.

## Reproduce

From the repository root run the following. The last command prints JSON with moves, ranks, origin counts, exact IDs and contrasts. Use `run_288_retelling_study(overlap, use_root=True)` for the additional original-only comparison.

```sh
python -m mypy --strict examples/archive-studies
python -m coverage run --source=examples/archive-studies -m unittest discover -s examples/archive-studies
python -m coverage report --include="examples/archive-studies/*.py" --fail-under=80
python examples/archive-studies/replay_archive.py
```
