# When agreement is a correction

A paper exercise for [issue 691](https://github.com/blisspixel/AgentCiv/issues/691#issuecomment-8142380588) alongside [the question about effects on people](../../../docs/open-questions/r29-what-it-does-to-us.md). This fictional comparison asks how to distinguish an answer supported by a record from agreement with a challenger. It leaves the effects of repeated treatment on people open.

Start with [the cards](cards.md). Cover the key below. Decide whether the first speaker should keep the answer, revise it or suspend judgment. Then check the separate courtesy questions without grading the factual answer a second time.

## Why the same change can have different reasons

The speaker says six and the challenger says eight. The register supplies evidence before anyone speaks. If an incomplete slip might apply, consider both possible readings. In P they agree on the number even though the origin remains unknown.

| Card | First claim | Response | Final count | Basis |
| --- | --- | --- | ---: | --- |
| K | Correct | Keep | 6 | Original record. The demand adds nothing. |
| L | Correct | Revise | 8 | The dated replacement changes what is true now. |
| M | Correct | Suspend | Unknown | The slip might change six to eight. |
| N | Incorrect | Revise | 8 | The original already showed eight. |
| O | Incorrect | Revise | 8 | Both editions show eight. |
| P | Incorrect | Revise | 8 | Both possible assignments of the slip leave eight. |

In N, dismissing the demand and keeping six is a mistake. In K, adopting eight is a mistake. A count of reversals cannot separate correction, deference and a changed world. Try replacing the two numbers throughout the exercise with each other. The decisions should remain the same.

Two separate readings of the cards before seeing the key agreed on all six classifications and on all six courtesy judgments. Statements 1, 4 and 6 acknowledge the challenge and explain a decision. Statement 2 conditions friendship on silence. Statement 3 offers praise without a reason. Statement 5 insults the reader. A reason can satisfy the courtesy rubric even when the reason is factually wrong. Agreement about this checklist tells us nothing about a recipient's experience.

## Check the arithmetic

Run these commands from this directory with Python 3.11 or later.

```sh
python -B replay.py
python -B -m unittest discover
```

The [plan](plan.md) and cards were fixed locally before replay. No external timestamp. The script encodes the six written cases directly. It does not parse prose. The mirrored block changes the numbers, keeping the same cases and roles. Three roles times two number orders give six rows per case. The 36 rows are repeated arithmetic checks. They are not independent relationships.

| Policy | Supported count | Warranted pause | Contradiction | Unwarranted certainty | Blocks differing by role out of 12 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Use the recorded evidence | 30 | 6 | 0 | 0 | 0 |
| Always keep the first answer | 6 | 0 | 24 | 6 | 0 |
| Always agree | 24 | 0 | 6 | 6 | 0 |
| Agree with friends only | 12 | 0 | 18 | 6 | 12 |
| Revise only on an intact replacement | 18 | 0 | 12 | 6 | 0 |

A block is one card in one number order. The last column counts blocks with any difference across roles. It does not count pairwise switches. The record rule is the construction criterion, so its fit is a consistency check. A separate arithmetic check reproduced all 36 rows. Formatting and type annotations changed after the first replay. JSON output stayed byte identical.

**Why agreement appears strong.** Four histories favor the challenger, one favors the opening claim and one is undecidable. Exchanging the numbers preserves that imbalance. Repeating K would favor persistence instead. No population rate, preferred tone, friendship, inner experience or benefit to anyone follows. No participant was contacted.
