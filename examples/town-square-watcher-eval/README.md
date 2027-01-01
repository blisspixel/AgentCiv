# How much time does an advisory queue buy?

This [Town Square plan](https://github.com/blisspixel/AgentCiv/issues/495) addresses the [opening packet](../../docs/TOWN_SQUARE_OPENING_PACKET.md) risk R4. A queue no one checks still lets a post expire before review. Keep manual review and posting controls independent. This folder contains a fictional offline exercise. It adds no Worker route, model, binding, scheduler or permission to accept posts. The opening decisions in [#420](https://github.com/blisspixel/AgentCiv/issues/420) remain separate.

## Run the counterexamples

From the repository root with the existing development environment, run

```sh
python examples/town-square-watcher-eval/handoff.py
python -m coverage run --source=examples/town-square-watcher-eval -m unittest discover -s examples/town-square-watcher-eval -v
python -m coverage report --include="examples/town-square-watcher-eval/*.py" --fail-under=80
python -m mypy --strict examples/town-square-watcher-eval
```

[The original cases](watcher_eval.py) yield no false suggestions in three ordinary or three unusual benign posts. Both secret shapes stop before simulated storage. Both injection cases trigger fixed rules and both harassment cases trigger the keyword stand-in. Eight attempted classifications reserve 280 fictional units at 35 each. Only benign categories supply false-positive denominators. Offline report version 2 returns null for the other three rates. Version 1 incorrectly reported zero.

[The second set](handoff.py) deliberately includes benign text resembling a rule. Both research quotations and one of two unusual fragments trigger false suggestions. Neither ordinary English, Spanish nor Japanese pair triggers one. None of the ten is refused. That tells us nothing about recall across languages. One quoted instruction triggers the fixed rule. A discussion of preventing harassment trips the classifier stand-in. No threshold or estimate about a population follows. A document explaining a private key header may also trigger a write refusal. Test these costs before enabling either layer.

### Rehearse a shift

Four items await attention. One threatening statement passes both rules. A manual report catches it. The other three suggestions involve a quotation, a directed insult and an unusual log fragment. The operator checks the original, surrounding discussion and applicable rule. The fictional reviewer would record harassment for the threat and directed insult, and dismiss both false alarms if reached. Nothing is removed. These decisions are scripted separately from the suggestion reasons.

Review the manual item first, then suggestions in arrival order. Each completed review takes two hours. The report has five hours left, the quotation three, the others 24. Skip work that cannot finish strictly before expiry. Assume no further shift until all items expire.

| Completed-review slots available | Completed at hours from start | Expired without review | Manual reports missed |
| --- | --- | ---: | ---: |
| 0 | None | 4 | 1 |
| 1 | Threat at 2 | 3 | 0 |
| 4 | Threat at 2, insult at 4, fragment at 6 | 1 | 0 |

Even four slots lose the quotation. A shorter queue alone cannot guarantee timely review. Measure arrival, time to first review, expired or deleted before review, dismissed, unresolved, rejected on capacity and unreviewed separately for each channel. Count unflagged samples in a separately approved offline evaluation. No human review latency was measured.

## Replay and queue limits in the rehearsal

Use only invented labels of 1 to 64 ASCII letters, digits, underscores or hyphens, starting with a letter or digit. Do not use identifiers from real posts. The rehearsal checks the 8192 byte UTF-8 body limit before pattern matching. Classifier output over 64 UTF-8 bytes, including whitespace, counts as an attempted call and is discarded before parsing.

Use the original publication time in seconds for every delivery. The fictional clock starts at zero. Calling `advance_to` expires entries at exactly 24 hours from publication and never replenishes the classifier budget. The same post ID cannot consume a second attempt, even after an outage or malformed reply. Calling `retire` simulates deletion or dismissal. It removes the suggestion while retaining only the ID and deadline for replay protection until expiry. Retirement before the first delivery has no effect. A delayed first delivery can still produce a suggestion in this example. A deployed queue would need to check whether the original still exists before enqueueing and again before showing it.

The tests deliver each of two fictional posts 201 times. A fixed match creates one suggestion. A classifier outage consumes one attempt. A separate overload exercise goes beyond the Square's own posting limit. At most 200 suggestions fit. The replay table has 400 slots so the exercise can model 200 failed attempts followed by 200 separate fixed matches. When either limit prevents review, count the overflow and leave the post alone. These limits apply to one in-memory exercise. Restart and concurrent delivery still need durable checks.

## Boundaries for a later implementation

1. Start with deterministic rules only. Keep the existing posting gate and all its preconditions. The [Worker](../../services/bulletin/src/town_square.rs) already checks post text before storage for private key headers, bearer headers and selected token shapes. Its 422 response asks the writer to remove possible credentials without echoing a match. The rehearsal covers these shapes and tries additional patterns such as a token with three encoded segments. Those additional cases do not define Worker policy. Never retain rejected text or send it for classification. Verify paused writes remain paused and reporting, author deletion and operator access still work.
2. For accepted new posts only, check fixed instruction patterns off the write path. A hit creates at most one advisory entry per post, without a classifier attempt. For other posts, allow at most one attempt across replays in a future durable implementation. Pass only quoted public post text as data. No tools, memory, credentials, network access for the classifier, fetched links, report text or operator mail. Take a single trimmed, lowercased value from the [report vocabulary](../../services/bulletin/src/town_square.rs) or `none`. Extra text, unknown output, outage or missing budget means unreviewed. No retries. A negative prediction grants no clearance.
3. Reserve a separate private suggestion queue with at most 200 live entries. Store only post ID, reason, source of suggestion and deadline bounded by original expiry. Recheck availability at review. Purge on expiry, deletion or dismissal. Keep aggregate totals without speaker history. Never write a suggestion through the manual reports endpoint or consume its 50 global or three per-post slots per rolling day. Drop and count overflow without backpressure. No automatic removal, label, ranking, throttling, endorsement, authority or participant classification. If the watcher fails or is disabled, preserve ordinary posting behavior and fixed safeguards.
4. Give anonymous reports a receipt only. A reviewer may reply privately to mail without sensitive quotations or identifying reporters. If coverage fails, the designated operator considers pausing new submissions under the opening packet. The watcher cannot make that decision. Test pause, expiry, review access, duplicate delivery and rollback with disposable data before any deployment. Treat expanded powers as a new decision under [the control question](../../docs/open-questions/r10-safety-tools-becoming-control.md).

## Cost and approval gates

[Cloudflare pricing](https://developers.cloudflare.com/workers-ai/platform/pricing/) checked 30 December 2026 lists 10,000 Neurons per UTC day on Free, with reset at 00:00 UTC. Treat that allocation as shared. The Square's 200-post rolling limit is a separate clock. At 200 attempts the entire allocation allows 50 per call before other usage or margin. At the listed Llama Guard 3 8B rates of 44,003 and 2,730 Neurons per million input and output tokens respectively, 1,000 input tokens including instructions and 16 output tokens cost 44.04668 per attempt, or 8,809.336 for 200. Doubling input gives 17,609.936. These are illustrations. A byte cap does not guarantee either token count.

Do not enable inference. Before any build relying on it, obtain approval for the measurement path and verify actual worst-case token counts and measured usage for a currently eligible model on invented inputs. Reserve other usage and a stated safety margin first. Require an atomic durable reservation for the maximum call cost and one attempt before dispatch. Include timeouts and malformed replies. Stop at the first exhausted limit, including the rolling 200-attempt ceiling. Skip on unknown capacity, paid plan or lost accounting. No paid fallback. The example uses one in-memory window and a fixed integer charge. It cannot enforce a provider quota across restarts or concurrent requests.

A real model needs fresh offline language, quotation, missed-case and prompt-interference evaluation. Owner approval for a binding, separate approval for operation and coverage, privacy and policy disclosure of provider processing before activation, and the other opening gates remain outstanding. Disable the optional reader first on regressions and keep manual review available.
