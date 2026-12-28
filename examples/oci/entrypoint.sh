#!/bin/sh
set -eu

CONFIG_PATH="${AGENTCIV_CONFIG:-/etc/agentciv/host.json}"
STATE_DIR="${AGENTCIV_STATE_DIR:-/var/lib/agentciv}"

if [ ! -f "$CONFIG_PATH" ] || [ ! -r "$CONFIG_PATH" ]; then
    echo "refusing to start: missing or unreadable config at $CONFIG_PATH" >&2
    exit 66
fi

# A writable directory in a container layer disappears with the container.
# Require an actual mount at the configured state directory, even without --read-only.
mounted=false
while read -r mount_id parent_id device root target options rest; do
    if [ "$target" = "$STATE_DIR" ]; then
        mounted=true
        break
    fi
done < /proc/self/mountinfo
if [ "$mounted" != true ] || [ ! -d "$STATE_DIR" ] || [ ! -w "$STATE_DIR" ]; then
    echo "refusing to start: required writable state volume absent at $STATE_DIR" >&2
    exit 73
fi

exec /usr/local/bin/agentciv-host --config "$CONFIG_PATH"
