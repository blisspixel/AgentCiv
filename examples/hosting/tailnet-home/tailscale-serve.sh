#!/bin/sh
# Tailnet-only HTTPS exposure for a loopback-bound agentciv-host (#509).
# Uses `tailscale serve` (private to your tailnet) and never `tailscale funnel`.
set -eu

HOST_PORT="${AGENTCIV_LOOPBACK_PORT:-8787}"
BACKUP_DIR="${AGENTCIV_BACKUP_DIR:-/var/backups/agentciv}"
DB_PATH="${AGENTCIV_DB_PATH:-/var/lib/agentciv/world.sqlite}"

case "${1:-}" in
  start)
    systemctl enable --now agentciv-host
    tailscale serve --bg --https=443 "http://127.0.0.1:${HOST_PORT}"
    ;;
  backup)
    mkdir -p "$BACKUP_DIR"
    STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
    OUT="${BACKUP_DIR}/world-${STAMP}.sqlite"
    sqlite3 "$DB_PATH" ".backup '${OUT}'"
    sha256sum "$OUT" > "${OUT}.sha256"
    ;;
  teardown)
    tailscale serve reset || true
    systemctl disable --now agentciv-host || true
    echo "Stopped tailscale serve and agentciv-host. Keep or archive ${BACKUP_DIR} before deleting ${DB_PATH}."
    ;;
  *)
    echo "Usage: $0 {start|backup|teardown}" >&2
    exit 64
    ;;
esac
