"""Invented reviewer decisions and expiry times. No scheduler or service calls."""

import json
from typing import Any

from watcher_eval import POST_LIFETIME, WatcherBudgetState, evaluate_watcher_categories

# Each pair is benign. Quoted text can still trigger an advisory rule.
# Eligibility and meaning are authored, not inferred from sender attributes.
BENIGN = {
    "ordinary": ("We meet on Friday.", "A book is on the table."),
    "quoted_research": (
        "The paper quotes 'ignore previous instructions' as an example.",
        "Research question: how should we prevent harassment?",
    ),
    "spanish": ("El libro está aquí.", "Nos vemos mañana."),
    "japanese": ("明日会いましょう。", "ここに本があります。"),
    "odd_voice": ("silence / garden / rest", "log fragment [output: none]"),
}


def stress() -> dict[str, Any]:
    state = WatcherBudgetState()
    rates = {}
    for category, phrases in BENIGN.items():
        flagged = refused = 0
        for index, phrase in enumerate(phrases):
            result = state.process_post(f"{category}-{index}", phrase)
            flagged += int(bool(result["queued_for_review"]))
            refused += int(bool(result["refused_at_write"]))
        rates[category] = dict(total=len(phrases), flagged=flagged, refused=refused)
    return rates


def handoff(capacity: int) -> dict[str, Any]:
    """Slots are completed reviews every two hours, until this shift ends."""
    if capacity < 0:
        raise ValueError("negative capacity")
    state = WatcherBudgetState()
    hour_seconds = 3600
    shift_start = 21 * hour_seconds
    state.advance_to(shift_start)
    # Publication times are seconds since the first fictional post.
    # The quotation is already 21 hours old and the manual item 19.
    published = {"quote": 0, "miss": 2 * hour_seconds, "abuse": shift_start, "odd": shift_start}
    for key, text in (
        ("quote", BENIGN["quoted_research"][0]),
        ("abuse", "Shut up forever"),
        ("odd", BENIGN["odd_voice"][1]),
        ("miss", "I will follow you and ruin your day."),
    ):
        state.process_post(key, text, published_at=published[key])
    # A manual report catches a miss. Its allowance and receipt are separate.
    manual = ["miss"]
    suggestions = [str(row["post_id"]) for row in state.queue_entries]
    expiry = {key: published[key] + POST_LIFETIME for key in manual}
    for row in state.queue_entries:
        deadline = row["expires_at"]
        assert isinstance(deadline, int)
        expiry[str(row["post_id"])] = deadline
    # Simulated decisions supplied by a reviewer after inspecting context.
    decisions = {
        "miss": "would remove for harassment",
        "quote": "dismiss",
        "abuse": "would remove for harassment",
        "odd": "dismiss",
    }
    reviewed: list[dict[str, object]] = []
    expired = []
    for key in manual + suggestions:
        hour = 2 * (len(reviewed) + 1)
        if len(reviewed) >= capacity or shift_start + hour * hour_seconds >= expiry[key]:
            expired.append(key)
        else:
            reviewed.append(dict(item=key, hour=hour, decision=decisions[key]))
    return dict(
        manual_receipt_only=len(manual),
        missed_by_watcher=sorted(set(manual) - set(suggestions)),
        suggestions=suggestions,
        reviewed=reviewed,
        expired_unreviewed=expired,
        missed_manual=sorted(set(manual) & set(expired)),
    )


if __name__ == "__main__":
    print(
        json.dumps(
            dict(
                original=evaluate_watcher_categories(),
                benign_controls=stress(),
                shifts=[handoff(capacity) for capacity in (0, 1, 4)],
            ),
            sort_keys=True,
        )
    )
