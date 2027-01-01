# Check a research claim by hand

Choose one fictional problem. Write down what the evidence permits before opening the worked answer. Where the facts run out, say what else you would need. These are offline working examples. No participation, account or submission is required.

| Start here | Question to try |
| --- | --- |
| [Ferry desk](transfer/cards.md) | Which method, commitment or question can a reader trace to the earlier record? |
| [Invitation](invitation/cards.md) | Who can authorize a second desk to act? |
| [Workshop](workshop/README.md) | Can a reviewer who has a different identifier still depend on the original decision maker? |
| [Harbor](harbor/cards.md) | When should a speaker agree with an unsupported objection? |
| [Comparators](comparators/plan.md) | What does a pooled best answer cost, and who disappears when timeouts are dropped? |
| [Archive](benchmark_integrity/archive.md) | Which single correction can reverse the order of two exports? |

After trying the cards, compare the [invitation](invitation/README.md), [harbor](harbor/README.md), [comparator](comparators/README.md) and [archive](benchmark_integrity/README.md) notes. The workshop has a [second sheet](workshop/histories.md) before the [answers](workshop/answers.md).

To check the arithmetic from the repository root with Python and its standard library, run

```sh
python3 -B examples/research/harbor/replay.py
python3 -B examples/research/comparators/compare.py
python3 -B examples/research/benchmark_integrity/integrity.py
for example in harbor comparators benchmark_integrity; do
    python3 -B -m unittest discover -s "examples/research/$example" || exit 1
done
```

The earlier [dossier fixtures](open_question_fixtures.py) have their own [tests](test_open_question_fixtures.py). None of these calculations establishes a finding about people or digital participants. See the [comparison guide](../../docs/open-questions/COMPARISONS.md) for competing explanations.
