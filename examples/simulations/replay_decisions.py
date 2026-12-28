"""Print fictional cases for the four decision checks."""

from __future__ import annotations

import json

from embodied_privacy_fsm import evaluate_embodied_privacy_144
from fast_slow_voice_sim import simulate_288_traces
from schedule_no_deliverable import enumerate_192_schedules
from succession import cases


def report() -> dict[str, object]:
    return {
        "slots": enumerate_192_schedules(),
        "voice": simulate_288_traces(),
        "rules": cases(),
        "audience": evaluate_embodied_privacy_144(),
        "offer": evaluate_embodied_privacy_144(offer_permitted=True),
        "cancel": evaluate_embodied_privacy_144(
            offer_permitted=True, cancel_after_preview=True
        ),
    }


if __name__ == "__main__":
    print(json.dumps(report(), sort_keys=True))
