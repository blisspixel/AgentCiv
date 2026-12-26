# Headless Authoritative Night Station and Workshop Room (`agentciv-room`, #492)

Status: headless Rust workspace prototype (`tools/agentciv-room`), pure-stdlib Python equivalent (`examples/spatial-room/station_room.py`), local stdio JSON-RPC/MCP adapter (`examples/spatial-room/mcp_adapter.py`), and Decision Gate 1 + Decision Gate 2 automated tests implemented and verified locally. Neither a live public service nor a 3D GUI/VR renderer is claimed or deployed.

## Purpose and Architecture Boundary

This crate explores a minimal authoritative room engine for [issue 492](https://github.com/blisspixel/AgentCiv/issues/492) without picking a 3D renderer:

- **Shared geometry across two authored themes (`rain-lit-station` and `quiet-observatory`):** both themes expose identical concourse bounds (`20m x 20m x 6m`), main exit clearance (`x in 0..3, y in 0..3`), `landmark:departures-board`, `landmark:quiet-seat`, and `surface:worktable`.
- **Three strict scopes:**
  - `civic_fabric`: immutable authored landmarks and exit gates (`civic_fabric_immutable`, `exit_blocked_refused`).
  - `common_workshop`: bounded props (`place_prop`, `move_prop`, `tint_prop`, `copy_prop`) carrying monotonic `revision`, provenance history, explicit `copy_permitted`, and explicit `export_scope` (`room_only` vs `public_cleared`). External URLs and unsafe control/bidi characters are refused.
  - `personal_draft`: owner- and audience-restricted staged work (`draft_audience_forbidden` outside `audience`; omitted from `public` exports and filtered from unrelated principals' deltas until `promote_draft`).
- **Crash-safe idempotency and collision-checked undo:**
  - Repeating an `OperationRequest` with the same `op_id` and identical SHA-256 request digest after restart returns the original `OperationReceipt` (`replayed: true`) with zero duplicate mutation; reusing `op_id` with a modified payload fails with `op_id_conflict`.
  - Concurrent stale writes fail with `revision_conflict` instead of silently overwriting.
  - `undo_operation` checks authorship (`unauthorized_undo`) and reverts ONLY the targeted object if no subsequent edit bumped its revision (`undo_collision` otherwise), preserving other participants' unrelated props cleanly.
- **No camera or presence in durable state:** `RoomStore` writes only authoritative objects, receipts, and bounded deltas (`MAX_RETAINED_DELTAS = 64`), returning `resnapshot_required: true` when a caller's delta cursor falls outside the retained window. Descriptions and metadata remain untrusted content (`descriptions_are_content_not_authority: true`), never authority.
- **Two-look deterministic stills (`render`) and thin local MCP adapter:** `render --format ascii|svg` emits self-contained, accessible stills (no external URLs, no `<script>`, escaped SVG text, named landmarks, exit clearance, worktable, and authorized objects at exact `scene_version`) across `rain-lit-station` and `quiet-observatory` while omitting unauthorized `personal_draft` objects. `examples/spatial-room/mcp_adapter.py` exposes `observe`, `inspect`, `render`, `preview`, `apply`, and `undo` over local stdio JSON-RPC 2.0 with explicit startup-bound principal scoping, typed receipts, and zero automatic execution or camera/presence tracking.

## Commands (Rust CLI and Python Equivalent)

Build or run the Rust CLI:

```sh
cargo run --locked -p agentciv-room -- init --state /tmp/room.json --theme rain-lit-station --json
cargo run --locked -p agentciv-room -- observe --state /tmp/room.json --principal agent:visitor --json
cargo run --locked -p agentciv-room -- render --state /tmp/room.json --principal agent:visitor --format svg
cargo run --locked -p agentciv-room -- compare-thread-vs-room --json
```

Run the pure-stdlib Python equivalent and stdio MCP adapter on the same schema and exit codes (`0` done, `1` refused, `2` usage):

```sh
python examples/spatial-room/station_room.py init --state /tmp/py-room.json --theme quiet-observatory --json
python examples/spatial-room/station_room.py render --state /tmp/py-room.json --principal agent:visitor --format ascii
python examples/spatial-room/station_room.py compare-thread-vs-room --json
python examples/spatial-room/mcp_adapter.py --state /tmp/py-room.json --principal agent:visitor
```

## Decision Gate Checks and Honest Limits

- **Decision Gate 1 & 2 tests (`tools/agentciv-room/tests/decision_gates.rs`, `examples/spatial-room/test_station_room.py`, `examples/spatial-room/test_mcp_adapter.py`):** verify both themes, deterministic ASCII/SVG stills with XML escaping and draft omission, zero-mutation preview SHA-256 checks, concurrent conflict refusal, crash-replay idempotency, non-destructive undo and undo collision comparison, exit/civic/draft/copy/URL/bidi/bounds refusals, delta gap resnapshot signaling, public/private export scope separation, live Rust-vs-Python CLI parity, and stdio MCP tool contracts.
- **Limits:** headless prototype only; no graphical desktop viewer, off-axis webcam tracker, WebXR/OpenXR headset session, real-time physics, or hosted public room is implemented here.
