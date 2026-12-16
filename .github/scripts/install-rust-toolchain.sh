#!/usr/bin/env bash
# Install the Rust toolchain named by rust-toolchain.toml as an explicit step.
#
# Run this from the directory that holds rust-toolchain.toml, before any other
# command that can reach a rustup proxy. Without it the first `cargo`, `rustc`,
# or `pip` command triggers rustup's implicit install. pip runs
# `rustc --version` with a 0.5 second timeout to fill in its user agent, and
# killing rustup in the middle of an install leaves a toolchain directory that
# the next install rejects with `detected conflict`.
#
# rust-toolchain.toml names the `stable` channel, so development and CI track
# the latest stable release. `rustup toolchain install <channel>` installs that
# channel, or updates an older installed copy of it, together with the
# components the file lists. RUSTUP_TOOLCHAIN, when set, names an exact
# toolchain instead; rustup gives it precedence over the file, and the release
# workflow uses it to build with the toolchain recorded in
# release/NOTICE_INVENTORY.json. A failed attempt removes the toolchain before
# the next one, which is the recovery rustup maintainers give for a partially
# installed toolchain.
set -euo pipefail

attempts="${AGENTCIV_TOOLCHAIN_ATTEMPTS:-3}"
delay="${AGENTCIV_TOOLCHAIN_RETRY_SECONDS:-10}"

fail() {
  printf 'install-rust-toolchain: %s\n' "$1" >&2
  exit 1
}

case "$attempts" in '' | *[!0-9]* | 0) fail 'AGENTCIV_TOOLCHAIN_ATTEMPTS must be a positive integer' ;; esac
case "$delay" in '' | *[!0-9]*) fail 'AGENTCIV_TOOLCHAIN_RETRY_SECONDS must be a non-negative integer' ;; esac
[ -f rust-toolchain.toml ] || fail 'rust-toolchain.toml not found in the current directory'
command -v rustup >/dev/null 2>&1 || fail 'rustup not found on PATH'

channel="$(sed -n 's/^channel[[:space:]]*=[[:space:]]*"\([^"]*\)".*$/\1/p' rust-toolchain.toml | head -n 1)"
case "$channel" in
  '' | -* | .* | *[!A-Za-z0-9._-]*) fail 'rust-toolchain.toml must name a channel starting with a letter or digit' ;;
esac
if [ -n "${RUSTUP_TOOLCHAIN:-}" ]; then
  channel="$RUSTUP_TOOLCHAIN"
  case "$channel" in
    -* | .* | *[!A-Za-z0-9._-]*) fail 'RUSTUP_TOOLCHAIN must be made of letters, digits, dots, underscores, and hyphens without leading flags' ;;
  esac
fi
component_args=()
components_line="$(sed -n 's/^components[[:space:]]*=[[:space:]]*\[\(.*\)\].*$/\1/p' rust-toolchain.toml | head -n 1)"
set -f
for component in $(printf '%s\n' "$components_line" | tr ',' ' ' | tr -d '"'); do
  case "$component" in
    '' | -* | .* | *[!A-Za-z0-9-]*) fail 'rust-toolchain.toml components must be made of letters, digits, and hyphens without leading flags' ;;
  esac
  component_args+=(--component "$component")
done
set +f

install_and_verify() {
  rustup toolchain install "$channel" --no-self-update ${component_args[@]+"${component_args[@]}"} || return 1
  rustc -V || return 1
  cargo -V || return 1
  cargo clippy -V || return 1
  cargo fmt --version || return 1
}

remove_toolchain() {
  local home leftover
  printf 'install-rust-toolchain: removing toolchain %s before the next attempt\n' "$channel" >&2
  RUSTUP_AUTO_INSTALL=0 rustup toolchain list -v >&2 || true
  rustup toolchain uninstall "$channel" >&2 || true
  # rustup names the directory <channel>-<host triple>. Remove what uninstall
  # could not, so the next attempt starts from an empty directory.
  home="$(RUSTUP_AUTO_INSTALL=0 rustup show home 2>/dev/null || true)"
  if [ -n "$home" ] && command -v cygpath >/dev/null 2>&1; then
    home="$(cygpath -u "$home")"
  fi
  if [ -n "$home" ] && [ -d "$home/toolchains" ]; then
    for leftover in "$home/toolchains/$channel"-*; do
      if [ -e "$leftover" ]; then
        printf 'install-rust-toolchain: removing leftover %s\n' "$leftover" >&2
        rm -rf -- "$leftover"
      fi
    done
  fi
}

# Reporting commands must not start an implicit install outside the retry loop.
RUSTUP_AUTO_INSTALL=0 rustup --version || true
attempt=1
while true; do
  printf 'install-rust-toolchain: installing %s, attempt %s of %s\n' "$channel" "$attempt" "$attempts"
  if install_and_verify; then
    break
  fi
  if [ "$attempt" -ge "$attempts" ]; then
    fail "toolchain $channel did not install after $attempts attempts"
  fi
  remove_toolchain
  sleep "$delay"
  attempt=$((attempt + 1))
done
rustup component list --installed
printf 'install-rust-toolchain: toolchain %s is ready\n' "$channel"
