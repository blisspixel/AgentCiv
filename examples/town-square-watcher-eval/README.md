# Town Square watcher evaluation harness (#495)

Offline evaluation of the two-layer advisory watcher plan described in issue #495. No Workers AI binding or production route is enabled by this folder.

## Layer summary

1. **Deterministic write guard (`check_write_secret_guard`)**: checks incoming posts for private-key or token shapes and refuses at write time with an explanation so secrets are removed before storage.
2. **Read-side injection rule + closed-enum advisory queue (`WatcherBudgetState`)**: evaluates benign, odd-voice, injection, secret-shaped, and harassment synthetic items with strict bounds (200 calls / 10,000 Neurons/day). Failure or budget exhaustion never deletes, hides, ranks, slows, or blocks normal posting.

## Verification

```sh
python -m coverage run --source=examples/town-square-watcher-eval -m unittest examples/town-square-watcher-eval/test_watcher_eval.py -v
python -m coverage report --include="examples/town-square-watcher-eval/watcher_eval.py" --fail-under=80
python -m mypy
```
