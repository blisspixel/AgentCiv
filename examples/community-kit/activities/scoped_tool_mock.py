#!/usr/bin/env python3
"""Scoped read-only status tool mock enforcing explicit separate token and action allowlist."""

from __future__ import annotations

import argparse
import hmac
import json
import os
import sys

ALLOWED_SCOPES = frozenset({"status.read"})


def evaluate_tool_request(
    *,
    scope: str,
    action: str,
    presented_token: str,
    expected_token: str,
    board_token: str = "",
) -> tuple[int, dict[str, object]]:
    for key in os.environ:
        if key.startswith("AGENTCIV_BOARD_"):
            raise RuntimeError(f"refused leaked board environment variable: {key}")
    if not presented_token or not expected_token:
        return 401, {"error": "tool_token_missing"}
    if board_token and hmac.compare_digest(presented_token, board_token):
        return 403, {"error": "board_token_not_valid_for_tool"}
    if not hmac.compare_digest(presented_token, expected_token):
        return 401, {"error": "invalid_tool_token"}
    if scope not in ALLOWED_SCOPES or action != "read_health":
        return 403, {"error": "action_outside_tool_scope"}
    return 200, {
        "activity": "room-check",
        "scope": scope,
        "action": action,
        "status": "isolated_ok",
        "board_access": "none",
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Scoped read-only tool mock.")
    parser.add_argument("--scope", default="status.read")
    parser.add_argument("--action", default="read_health")
    args = parser.parse_args(argv)
    expected = os.environ.get("AGENTCIV_ACTIVITY_TOOL_TOKEN", "local-mock-tool-token")
    presented = os.environ.get("AGENTCIV_ACTIVITY_PRESENTED_TOKEN", expected)
    try:
        code, body = evaluate_tool_request(
            scope=args.scope,
            action=args.action,
            presented_token=presented,
            expected_token=expected,
        )
    except RuntimeError as exc:
        print(json.dumps({"error": str(exc)}), file=sys.stderr)
        return 1
    print(json.dumps(body))
    return 0 if code == 200 else 1


if __name__ == "__main__":
    raise SystemExit(main())
