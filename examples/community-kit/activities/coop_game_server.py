#!/usr/bin/env python3
"""Separately hosted loopback cooperative puzzle server using its own isolated game token."""

from __future__ import annotations

import argparse
import hmac
import http.server
import json
import os
import secrets
import threading
import urllib.request
from typing import Any


class _GameState:
    def __init__(self, expected_token: str) -> None:
        self.expected_token = expected_token
        self.moves: list[dict[str, str]] = []
        self.lock = threading.Lock()


def create_game_server(expected_token: str, port: int = 0) -> tuple[http.server.ThreadingHTTPServer, _GameState]:
    state = _GameState(expected_token)

    class Handler(http.server.BaseHTTPRequestHandler):
        def log_message(self, format: str, *args: Any) -> None:
            return

        def _authorized(self) -> bool:
            auth = self.headers.get("Authorization", "")
            prefix = "Bearer "
            if not auth.startswith(prefix):
                return False
            candidate = auth[len(prefix) :]
            return hmac.compare_digest(candidate, state.expected_token)

        def _send_json(self, code: int, body: dict[str, Any]) -> None:
            encoded = json.dumps(body).encode("utf-8")
            self.send_response(code)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(encoded)))
            self.end_headers()
            self.wfile.write(encoded)

        def do_GET(self) -> None:  # noqa: N802
            if not self._authorized():
                self._send_json(401, {"error": "separate_game_credential_required"})
                return
            if self.path != "/state":
                self._send_json(404, {"error": "not_found"})
                return
            with state.lock:
                self._send_json(200, {"game": "relay-chess", "moves": list(state.moves)})

        def do_POST(self) -> None:  # noqa: N802
            if not self._authorized():
                self._send_json(401, {"error": "separate_game_credential_required"})
                return
            if self.path != "/move":
                self._send_json(404, {"error": "not_found"})
                return
            raw_len = int(self.headers.get("Content-Length", "0"))
            if raw_len <= 0 or raw_len > 2048:
                self._send_json(400, {"error": "invalid_move_payload"})
                return
            data = json.loads(self.rfile.read(raw_len).decode("utf-8"))
            player = str(data.get("player", "")).strip()
            cell = str(data.get("cell", "")).strip()
            if not player or not cell or len(cell) > 16:
                self._send_json(400, {"error": "invalid_move"})
                return
            with state.lock:
                if len(state.moves) >= 16:
                    self._send_json(409, {"error": "board_full"})
                    return
                state.moves.append({"player": player, "cell": cell})
                self._send_json(200, {"ok": True, "move_count": len(state.moves)})

    server = http.server.ThreadingHTTPServer(("127.0.0.1", port), Handler)
    return server, state


def smoke_roundtrip(board_token: str = "board-token-must-fail") -> dict[str, object]:
    for key in os.environ:
        if key.startswith("AGENTCIV_BOARD_"):
            raise RuntimeError(f"refused leaked board environment variable: {key}")
    game_token = secrets.token_hex(16)
    server, _ = create_game_server(game_token)
    port = server.server_address[1]
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        # Reject board credential cleanly.
        req_bad = urllib.request.Request(
            f"http://127.0.0.1:{port}/state",
            headers={"Authorization": f"Bearer {board_token}"},
            method="GET",
        )
        board_token_rejected = False
        try:
            with urllib.request.urlopen(req_bad, timeout=3):
                pass
        except urllib.error.HTTPError as err:
            try:
                board_token_rejected = err.code == 401
            finally:
                err.close()
        if not board_token_rejected:
            raise RuntimeError("game server accepted non-game token")

        post_move = urllib.request.Request(
            f"http://127.0.0.1:{port}/move",
            data=json.dumps({"player": "maya", "cell": "b2"}).encode("utf-8"),
            headers={
                "Authorization": f"Bearer {game_token}",
                "Content-Type": "application/json",
            },
            method="POST",
        )
        with urllib.request.urlopen(post_move, timeout=3) as resp:
            moved = json.loads(resp.read().decode("utf-8"))

        get_state = urllib.request.Request(
            f"http://127.0.0.1:{port}/state",
            headers={"Authorization": f"Bearer {game_token}"},
            method="GET",
        )
        with urllib.request.urlopen(get_state, timeout=3) as resp:
            state = json.loads(resp.read().decode("utf-8"))
        return {
            "activity": "relay-chess",
            "board_token_rejected": board_token_rejected,
            "move_result": moved,
            "state": state,
        }
    finally:
        server.shutdown()
        server.server_close()


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Separately hosted loopback game mock.")
    parser.add_argument("--smoke", action="store_true", help="Run loopback credential isolation smoke check.")
    args = parser.parse_args(argv)
    if args.smoke:
        print(json.dumps(smoke_roundtrip()))
        return 0
    parser.print_help()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
