# When a verdict arrives before the evidence

In this [fictional comparison](https://github.com/blisspixel/AgentCiv/issues/597), seeing other verdicts could stop a search early. Waiting to reveal them also had a cost. In seven schedules a staged board lost a success the combined board had, including both ordered tasks with uneven completion times and forward scans. In fourteen it gained one. No board comparison met the preset cost test. The policy changes both search timing and what is visible at the stop decision. This cannot isolate a causal effect of wording or predict how a team will behave.

## Repeat the exercise

From this directory run the following offline with Python 3.11 or later.

```sh
python replay.py
python replay.py --events
python scope_return.py
python -m unittest discover
```

The first command emits the full case table, decisions, costs, failure lists and paired contrasts as JSON. The second includes the event history, one JSON object per run. Use synthetic data only. No messages are executed. No data travels to a host. There are no participants, model calls, external tools or real grants.

The [questions and source cards](inputs.json) and [answer graph](gold.json) were written together, separately from the [schedule and scoring procedure](analysis.md). The procedure was frozen before joining them. See the [schema](schema.md). Each case has three accounts with one common ancestor. The original lookup ledger, rather than the number of speakers, determines what can be checked. A second check matched the final and return decisions across all 672 runs. The [pilot correction](change.md) removed a duplicate send in the single arm and fixed accounting for retransmissions. No case or outcome rule changed. The original single-reader traffic was 182776 bytes across 112 runs. The corrected figure is 110226.

## What happened by the deadline?

Each task column counts successes in 28 runs across two authored cases, seven schedules and two orders. The four columns require the right answer with the required roots and ordered trace. A numerical match alone can fall short. All 672 runs stayed in budget. The 336 pair checks required no greater actual actions, transmitted bytes, context and elapsed time. None passed all four criteria. The independent pool permits combining evidence. The best arm chooses one report without combining partial discoveries.

| Arm | Count roots | Apply in order | Pool fragments | Explore | Wrong answer | Abstain | Objection retained | Later recoveries |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Single | 16 | 16 | 16 | 16 | 0 | 48 | 64 | 32 |
| Best | 0 | 0 | 0 | 20 | 92 | 0 | 20 | 4 |
| Pool | 20 | 20 | 20 | 20 | 28 | 0 | 80 | 16 |
| Coordinator | 16 | 16 | 16 | 16 | 42 | 0 | 64 | 32 |
| Combined board | 20 | 10 | 20 | 15 | 33 | 10 | 75 | 15 |
| Staged board | 18 | 18 | 18 | 18 | 35 | 0 | 72 | 24 |

The following figures sum compact UTF-8 packet bytes and read bytes across 112 schedules per arm. The envelope includes packet identifiers, author and observation references. Audience routing outside the packet is excluded. The verdict includes its derivation. Repeated lookups count observations beyond the number of distinct roots. Missing counts are worker slots without a report at the first cutoff. Silence has no verdict. A delayed evidence packet can follow a verdict influenced by the same observation. Delay does not guarantee complete information isolation.

| Arm | Evidence | Verdict | Envelope | Read | Repeated lookups | Missing | Required roots missed |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Single | 89368 | 8330 | 12528 | 110226 | 192 | 48 | 156 |
| Best | 88992 | 16716 | 32016 | 137724 | 208 | 32 | 176 |
| Pool | 88992 | 16716 | 32016 | 137724 | 208 | 32 | 32 |
| Coordinator | 186276 | 24720 | 46224 | 257220 | 208 | 32 | 48 |
| Combined board | 79756 | 28731 | 57702 | 411090 | 181 | 18 | 47 |
| Staged board | 86682 | 31373 | 133408 | 652300 | 208 | 16 | 40 |

The two exploration cases put the winning item on the same card. Reversing a pair changes when it arrives but does not independently vary its owner. A later success is a separate revision linked to the deadline decision. The verifier rejected the injected false evidence. It assumes a trustworthy local receipt ledger. A trusted but incorrect original remains possible. A recommendation for actual use would require different cases and a separate review.

## Which gate?

The [two-project exercise](return-plan.md) separates a suggestion from a change in authority. Across 24 views both forms exposed the original and correction. The reader recognizes the scripted opening phrase or a pointer to first. This checks receipt only. Root metadata is trusted. Scope describes the suggestion even after expiry. All scope and permission decisions agreed with the key and no action ran. With pointers the reader recovered the correction's source in 12 views and distinguished the copied chain from an independent account in six. Six missing-link cases retained uncertainty. Ordinary text left lineage unknown in all twelve. The linked records cost 1817 bytes with all posts and 1579 without the relay. Plain records cost 491 and 419 respectively. Both use the same per-post ceiling. The explicit grant ledger is external to all posts. Neither popularity nor an imperative changes it.

See [source leads](sources.md), [handoff](https://github.com/blisspixel/AgentCiv/issues/596) and [team outcomes](https://github.com/blisspixel/AgentCiv/issues/764).
