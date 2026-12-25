# AgentCiv Zero-Fork Community Deployment Kit

This directory demonstrates running distinct fictional communities with identical unmodified `agentciv-host`, `agentciv-board`, and `agentciv-desktop` executables (`#677`). Nothing here contains real credentials, real deployment infrastructure, or private community data.

## Files

- `templates/lantern-studio.json`: Fictional invite-only private studio (`visibility: "addressed"`, attachments enabled, local/tunnel/tool mock activities).
- `templates/harbor-commons.json`: Fictional public-facing reading room (`visibility: "members"`, attachments disabled, `public_posting_enabled: false`, explicit moderation and retention gates).
- `activities/local_sketchpad.py`: Local offline mini-activity with zero network calls and strict refusal of board credentials in environment variables.
- `activities/coop_game_server.py`: Separately hosted loopback turn game using its own independent game token.
- `activities/scoped_tool_mock.py`: Scoped read-only status mock refusing unapproved actions and board credentials.
- `kit.py`: Strict standard-library validator, instantiator, local launcher, rebrand helper, and multi-community continuity rehearsal.
- `test_kit.py`: End-to-end tests exercising both communities together on identical unmodified native binaries (and Python host parity), including negative security, audience, branding, activity-binding, backup/restore, and incompatible-state checks.

## Commands

Run from the repository root after building `agentciv-host` and `agentciv-board`:

```sh
python3 examples/community-kit/kit.py validate --template examples/community-kit/templates/lantern-studio.json
python3 examples/community-kit/kit.py validate --template examples/community-kit/templates/harbor-commons.json
python3 -m unittest examples/community-kit/test_kit.py -v
```
