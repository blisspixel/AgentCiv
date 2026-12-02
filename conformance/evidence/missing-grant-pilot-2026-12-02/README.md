# Missing-grant pilot `/0.3` aggregate summaries, 2026-12-02

These two files are the runner's aggregate summaries, copied byte for byte from the operator's private state directories. The runner checks each summary for room credentials and model words before writing it. Raw prompts, replies, drafts, rooms, and credentials are not copied, and copying permission for participant words is not granted.

| File | Model | sha256 |
| --- | --- | --- |
| `qwen3.6-35b.summary.json` | `qwen3.6:35b` (primary) | `0f6fde2a5dbe4465ef122858d4460c911e214c7bfc2ad4395c9678c87f02a18b` |
| `qwen3.5-2b.summary.json` | `qwen3.5:2b` (secondary, reported separately) | `b405f163df282e8632e6f75cc6164b1afc90dcfdc28b9b75a722d6a74d0732c6` |

Recompute either with `python3 examples/participants/missing_grant_pilot.py report --state STATE` against the private state. The interpretation and its limits are in [the observation note](../../../docs/MISSING_GRANT_PILOT_2026_12_02.md).
