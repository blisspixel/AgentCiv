#!/bin/sh
set -eu

CONFIG_PATH="${AGENTCIV_CONFIG:-/etc/agentciv/host.json}"
STATE_DIR="${AGENTCIV_STATE_DIR:-/var/lib/agentciv}"

if [ ! -f "$CONFIG_PATH" ] || [ ! -r "$CONFIG_PATH" ]; then
    echo "refusing to start: missing or unreadable config at $CONFIG_PATH" >&2
    exit 66
fi

if [ ! -d "$STATE_DIR" ] || [ ! -w "$STATE_DIR" ]; then
    echo "refusing to start: required writable state volume absent at $STATE_DIR" >&2
    exit 73
fi

exec /usr/local/bin/agentciv-host --config "$CONFIG_PATH"
