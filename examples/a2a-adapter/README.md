# Thin A2A 1.0.1 loopback offer adapter (#543)

Experimental loopback-only bridge comparing a pinned A2A 1.0.1 HTTP+JSON work-offer workflow against direct HTTP/JSON messages.

## Boundaries

- Explicit local endpoints only (`127.0.0.1`, `localhost`, `[::1]`). External URLs, URL-based attachments, webhooks, and callbacks are rejected.
- Advertises `streaming: false` and `pushNotifications: false` honestly on `/.well-known/agent-card.json`.
- Keeps `task_id`, `context_id`, `request_id`, and `civic_record_id` in separate namespaces and separates caller auth, participant attribution, result verification, and explicit `civic.publish` approval.
- Enforces caller-scoped `request_id` duplicate suppression so dropped-ack retries stay idempotent per caller without cross-caller leakage.
- Returned task artifacts never automatically post to any HTTP Commons room or public bulletin.

## Verification

```sh
python examples/a2a-adapter/a2a_adapter.py --compare
python -m coverage run --source=examples/a2a-adapter -m unittest examples/a2a-adapter/test_a2a_adapter.py -v
python -m coverage report --include="examples/a2a-adapter/a2a_adapter.py" --fail-under=80
python -m mypy
```
