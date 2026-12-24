#!/bin/sh
# Per-user native utility installer. Release assets are data until verified.
set -eu

fail() { printf '%s\n' "AgentCiv: $*" >&2; exit 1; }
usage() {
    printf '%s\n' 'Usage: sh install.sh [--version vX.Y.Z[-preview.N] | --pre | --from-source] [--prefix PATH] [--with-host-tools] [--with-board] [--rollback | --uninstall]' \
        'Default: archive and reader utilities. No admin, models, servers, or background updates.'
}
version=latest
prefix=${HOME:?HOME must be set}/.local/share/agentciv
components='agentciv-archive agentciv-reader'
with_host_tools=no
with_board=no
operation=install
from_source=no
preview=no
while [ "$#" -gt 0 ]; do
    case "$1" in
        --version) [ "$#" -ge 2 ] || fail 'missing version'; version=$2; shift 2 ;;
        --prefix) [ "$#" -ge 2 ] || fail 'missing prefix'; prefix=$2; shift 2 ;;
        --with-host-tools) with_host_tools=yes; shift ;;
        --with-board) with_board=yes; shift ;;
        --from-source) from_source=yes; shift ;;
        --pre) preview=yes; shift ;;
        --rollback|--uninstall) [ "$operation" = install ] || fail 'conflicting operations'; operation=${1#--}; shift ;;
        --help|-h) usage; exit 0 ;;
        *) fail 'unknown option (use --help)' ;;
    esac
done
if [ "$from_source" = yes ] || [ "$preview" = yes ]; then
    [ "$operation" = install ] && [ "$version" = latest ] || fail 'conflicting operations or version'
fi
[ "$from_source:$preview" != yes:yes ] || fail 'conflicting source and preview options'
case "$prefix" in /*) ;; *) fail 'prefix must be absolute' ;; esac
case "$prefix" in //*) fail 'unsafe prefix' ;; esac
newline='
'
cr=$(printf '\r')
case "$prefix" in *"$newline"*|*"$cr"*|*\\*) fail 'unsafe prefix' ;; esac
while [ "$prefix" != / ] && [ "${prefix%/}" != "$prefix" ]; do
    prefix=${prefix%/}
done
home_clean=$HOME
while [ "$home_clean" != / ] && [ "${home_clean%/}" != "$home_clean" ]; do
    home_clean=${home_clean%/}
done
case "$prefix" in */./*|*/../*|*/.|*/..) fail 'prefix cannot contain dot path segments' ;; esac
case "$prefix" in /|"$home_clean") fail 'unsafe prefix' ;; esac
# Do not traverse existing symbolic links, including intermediate directories.
check_path() {
    check=$1
    while [ "$check" != / ]; do
        [ ! -L "$check" ] || fail 'installation path contains a symlink'
        parent=$(dirname "$check")
        [ "$parent" != "$check" ] || fail 'unsafe prefix'
        check=$parent
    done
}
check_path "$prefix"
valid_version() {
    case "$1" in *"$newline"*|*"$cr"*) return 1 ;; esac
    [ "${#1}" -le 64 ] && printf '%s\n' "$1" | LC_ALL=C grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+(-[A-Za-z0-9]+([.-][A-Za-z0-9]+)*)?$'
}
valid_generation() {
    case "$1" in *"$newline"*|*"$cr"*) return 1 ;; esac
    valid_version "$1" || printf '%s\n' "$1" | LC_ALL=C grep -Eq '^source-[0-9a-f]{40}$'
}
if [ "$operation" = install ] && [ "$version" != latest ]; then
    case "$version" in v*) ;; *) version=v$version ;; esac
    valid_version "$version" || fail 'version must be vX.Y.Z or vX.Y.Z-preview.N'
fi
hash_file() {
    if command -v sha256sum >/dev/null 2>&1; then sha256sum < "$1" | cut -d ' ' -f 1
    elif command -v shasum >/dev/null 2>&1; then shasum -a 256 < "$1" | cut -d ' ' -f 1
    else fail 'sha256sum or shasum required'; fi
}
# Every operation reads or records owned-file hashes. Inside a command
# substitution the failure above ends only that subshell, so check once here,
# before anything is built, created, or removed.
command -v sha256sum >/dev/null 2>&1 || command -v shasum >/dev/null 2>&1 || fail 'sha256sum or shasum required'
safe_owned() {
    case "$1" in *"$newline"*|*"$cr"*) return 1 ;; esac
    printf '%s\n' "$1" | LC_ALL=C grep -Eq '^(bin/agentciv-(archive|reader|host|conformance|board)|versions/(v[0-9]+\.[0-9]+\.[0-9]+(-[A-Za-z0-9]+([.-][A-Za-z0-9]+)*)?|source-[0-9a-f]{40})/(agentciv-(archive|reader|host|conformance|board)|components|LICENSE|THIRD_PARTY_NOTICES\.txt|NOTICE_INVENTORY\.json))$'
}
verify_owned() {
    [ -f "$prefix/owned.sha256" ] && [ ! -L "$prefix/owned.sha256" ] || fail 'missing ownership manifest'
    awk 'seen[$2]++ { exit 1 }' "$prefix/owned.sha256" || fail 'duplicate ownership path'
    while IFS=' ' read -r expected relative extra || [ -n "$expected$relative$extra" ]; do
        if [ -n "$extra" ] || ! safe_owned "$relative"; then fail 'invalid ownership manifest'; fi
        case "$expected" in *"$cr"*) fail 'invalid ownership hash' ;; esac
        printf '%s\n' "$expected" | LC_ALL=C grep -Eq '^[0-9a-f]{64}$' || fail 'invalid ownership hash'
        check_path "$prefix/$relative"
        [ -f "$prefix/$relative" ] || fail 'owned file missing'
        [ "$(hash_file "$prefix/$relative")" = "$expected" ] || fail 'owned file changed; preserve it and resolve manually'
    done < "$prefix/owned.sha256"
}
has_owned_path() {
    awk -v path="$1" '$2 == path { found=1 } END { exit !found }' "$2"
}
require_owned_path() {
    has_owned_path "$1" "$prefix/owned.sha256" || fail 'existing version contains unowned files'
}
created_prefix=no
uninstall_done=no
if [ -e "$prefix" ] || [ -L "$prefix" ]; then
    [ ! -L "$prefix" ] && [ -d "$prefix" ] || fail 'prefix is not a directory'
    check_path "$prefix/state"
    [ -f "$prefix/state" ] && [ ! -L "$prefix/state" ] || fail 'prefix exists without installer ownership'
    [ "$(cat "$prefix/state")" = agentciv-install/1 ] || fail 'invalid install state'
elif [ "$operation" = install ]; then
    mkdir -p "$(dirname "$prefix")"
    mkdir "$prefix" || fail 'prefix created concurrently; retry'
    created_prefix=yes
    mkdir "$prefix/bin" "$prefix/versions"
    printf '%s\n' agentciv-install/1 > "$prefix/state"
    : > "$prefix/owned.sha256"
else
    fail 'nothing installed at prefix'
fi
check_path "$prefix/.install-lock"
mkdir "$prefix/.install-lock" || fail 'another installer or stale lock exists'
temp=
stage=
cleanup() {
    if [ -n "$temp" ]; then rm -rf -- "$temp"; fi
    # A staging directory this run created and did not activate holds only its own copies.
    if [ -n "$stage" ]; then rm -rf -- "$stage"; fi
    rmdir "$prefix/.install-lock"
    # A failed first download/build leaves no owned installation. Never recurse
    # through the prefix or remove unknown files, even in an abandoned skeleton.
    if [ "$created_prefix" = yes ] && [ ! -e "$prefix/current" ] && [ -f "$prefix/owned.sha256" ] && [ ! -s "$prefix/owned.sha256" ]; then
        rmdir "$prefix/bin" "$prefix/versions" 2>/dev/null || :
        if [ ! -e "$prefix/bin" ] && [ ! -e "$prefix/versions" ]; then
            rm -f -- "$prefix/state" "$prefix/owned.sha256"
            rmdir "$prefix" 2>/dev/null || :
        fi
    fi
    if [ "$uninstall_done" = yes ]; then rmdir "$prefix" 2>/dev/null || :; fi
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
# Read and verify ownership and activation state exclusively under .install-lock.
for name in state current previous owned.sha256 bin versions; do check_path "$prefix/$name"; done
[ -f "$prefix/state" ] && [ ! -L "$prefix/state" ] && [ "$(cat "$prefix/state")" = agentciv-install/1 ] || fail 'invalid install state'
current=none
previous=none
if [ -f "$prefix/current" ]; then current=$(cat "$prefix/current"); fi
if [ -f "$prefix/previous" ]; then previous=$(cat "$prefix/previous"); fi
[ "$current" = none ] || valid_generation "$current" || fail 'invalid current version'
[ "$previous" = none ] || valid_generation "$previous" || fail 'invalid previous version'
verify_owned
for relative in owned.new previous.new current.new bin/.agentciv-archive.new bin/.agentciv-reader.new bin/.agentciv-host.new bin/.agentciv-conformance.new bin/.agentciv-board.new; do
    [ ! -e "$prefix/$relative" ] && [ ! -L "$prefix/$relative" ] || fail 'staging path already exists; preserve it and resolve manually'
done
if [ "$operation" = install ]; then
    if [ "$with_host_tools" = yes ]; then components="$components agentciv-host agentciv-conformance"; fi
    if [ "$with_board" = yes ]; then components="$components agentciv-board"; fi
    for component in $components; do
        if { [ -e "$prefix/bin/$component" ] || [ -L "$prefix/bin/$component" ]; } && ! has_owned_path "bin/$component" "$prefix/owned.sha256"; then fail 'unowned command collision'; fi
    done
fi
if [ "$operation" = uninstall ]; then
    [ "$current" != none ] || [ ! -s "$prefix/owned.sha256" ] || fail 'invalid empty installation'
    while IFS=' ' read -r expected relative extra || [ -n "$expected$relative$extra" ]; do rm -- "$prefix/$relative"; done < "$prefix/owned.sha256"
    # Remove only empty owned directories; unknown files and user data remain.
    owned_versions=$(awk '$2 ~ /^versions\// { split($2, parts, "/"); print parts[2] }' "$prefix/owned.sha256" | sort -u)
    for installed_version in $owned_versions; do rmdir "$prefix/versions/$installed_version" 2>/dev/null || :; done
    rm -f -- "$prefix/state" "$prefix/owned.sha256" "$prefix/current" "$prefix/previous"
    rmdir "$prefix/bin" "$prefix/versions" "$prefix" 2>/dev/null || :
    uninstall_done=yes
    printf '%s\n' 'AgentCiv removed. Any unowned files were retained; shell profiles were never modified.'
    exit 0
fi
if [ "$operation" = rollback ]; then
    [ "$previous" != none ] || fail 'no previous version'
    version=$previous
    require_owned_path "versions/$version/components"
    components=$(cat "$prefix/versions/$version/components")
    for required in LICENSE THIRD_PARTY_NOTICES.txt NOTICE_INVENTORY.json $components; do require_owned_path "versions/$version/$required"; done
else
    # Explicit updates retain optional tools already installed.
    if [ "$current" != none ]; then
        require_owned_path "versions/$current/components"
        if grep -Fq agentciv-host "$prefix/versions/$current/components"; then
            with_host_tools=yes
        fi
        if grep -Fq agentciv-board "$prefix/versions/$current/components"; then
            with_board=yes
        fi
    fi
    components='agentciv-archive agentciv-reader'
    if [ "$with_host_tools" = yes ]; then
        components="$components agentciv-host agentciv-conformance"
    fi
    if [ "$with_board" = yes ]; then
        components="$components agentciv-board"
    fi
    temp=$(mktemp -d "${TMPDIR:-/tmp}/agentciv-install.XXXXXXXX") || fail 'temporary directory unavailable'
    if [ "$from_source" = yes ]; then
        command -v cargo >/dev/null 2>&1 || fail 'cargo required for --from-source'
        command -v git >/dev/null 2>&1 || fail 'git required for --from-source'
        source_root=$(CDPATH='' cd "$(dirname "$0")" && pwd)
        [ -f "$source_root/Cargo.toml" ] && [ -f "$source_root/tools/agentciv-reader/Cargo.toml" ] || fail '--from-source requires a checkout'
        commit=$(git -C "$source_root" rev-parse --verify HEAD) || fail 'source commit unavailable'
        printf '%s\n' "$commit" | grep -Eq '^[0-9a-f]{40}$' || fail 'invalid source commit'
        git -C "$source_root" diff --quiet HEAD -- || fail 'commit tracked changes before source installation'
        version=source-$commit
        for component in $components; do
            case "$component" in
                agentciv-host) package=reference/host ;;
                agentciv-conformance) package=conformance/runner ;;
                *) package=tools/$component ;;
            esac
            (cd "$source_root" && cargo install --locked --path "$source_root/$package" --root "$temp/build") || fail 'source build failed; current installation retained'
            cp "$temp/build/bin/$component" "$temp/$component"
            "$temp/$component" --version
        done
        cp "$source_root/LICENSE" "$temp/LICENSE"
        cp "$source_root/release/THIRD_PARTY_NOTICES.txt" "$temp/THIRD_PARTY_NOTICES.txt"
        cp "$source_root/release/NOTICE_INVENTORY.json" "$temp/NOTICE_INVENTORY.json"
    else
    case "$(uname -s):$(uname -m)" in
        Linux:x86_64) target=x86_64-unknown-linux-gnu ;;
        Linux:aarch64|Linux:arm64) target=aarch64-unknown-linux-gnu ;;
        Darwin:x86_64) target=x86_64-apple-darwin ;;
        Darwin:arm64|Darwin:aarch64) target=aarch64-apple-darwin ;;
        *) fail 'unsupported OS/architecture; no source-build fallback' ;;
    esac
    command -v curl >/dev/null 2>&1 || fail 'curl required'
    command -v grep >/dev/null 2>&1 || fail 'grep required'
    curl_version=$(curl --disable --version | awk 'NR == 1 { print $2 }')
    printf '%s\n' "$curl_version" | awk -F. 'NR == 1 { exit !($1 > 8 || ($1 == 8 && $2 >= 4)) }' || fail 'curl 8.4 or newer required for bounded downloads'
    # GitHub may redirect assets to its HTTPS release storage. Never permit HTTP.
    download() { curl --disable --fail --silent --show-error --location --proto '=https' --proto-redir '=https' --connect-timeout 15 --max-time 180 --max-filesize "${3:-134217728}" --output "$2" "$1"; }
    base=https://github.com/blisspixel/AgentCiv/releases
    if [ "$preview" = yes ]; then
        command -v jq >/dev/null 2>&1 || fail 'jq required for --pre; otherwise select --version explicitly'
        download 'https://api.github.com/repos/blisspixel/AgentCiv/releases?per_page=100' "$temp/releases.json" 1048576 || fail 'release list unavailable'
        version=$(jq -er '[.[] | select(.draft == false and .prerelease == true)][0].tag_name | strings' "$temp/releases.json") || fail 'no published preview available'
    fi
    if [ "$version" = latest ]; then
        download "$base/latest/download/VERSION" "$temp/VERSION" 64 || fail 'no published release available'
        [ "$(wc -c < "$temp/VERSION")" -le 64 ] || fail 'invalid release version'
        version=$(cat "$temp/VERSION")
    fi
    case "$version" in v*) ;; *) version=v$version ;; esac
    valid_version "$version" || fail 'version must be vX.Y.Z or vX.Y.Z-preview.N'
    download "$base/download/$version/SHA256SUMS" "$temp/SHA256SUMS" 16384 || fail 'native assets unavailable for this release; source previews have no binaries; use --from-source in a checkout'
    [ "$(wc -c < "$temp/SHA256SUMS")" -le 16384 ] || fail 'checksum manifest too large'
    for resource in LICENSE THIRD_PARTY_NOTICES.txt NOTICE_INVENTORY.json; do
        expected=$(awk -v name="$resource" '$2 == name { count++; digest=$1 } END { if (count != 1) exit 1; print digest }' "$temp/SHA256SUMS") || fail 'missing or duplicate notice checksum'
        printf '%s\n' "$expected" | grep -Eq '^[0-9a-f]{64}$' || fail 'invalid notice checksum'
        download "$base/download/$version/$resource" "$temp/$resource" || fail 'license notice download failed'
        [ "$(hash_file "$temp/$resource")" = "$expected" ] || fail 'license notice checksum mismatch'
    done
    for component in $components; do
        asset=$component-$version-$target
        expected=$(awk -v name="$asset" '$2 == name { count++; digest=$1 } END { if (count != 1) exit 1; print digest }' "$temp/SHA256SUMS") || fail 'missing or duplicate checksum'
        printf '%s\n' "$expected" | grep -Eq '^[0-9a-f]{64}$' || fail 'missing or duplicate checksum'
        download "$base/download/$version/$asset" "$temp/$component" || fail 'binary download failed'
        [ "$(wc -c < "$temp/$component")" -le 134217728 ] || fail 'binary too large'
        [ "$(hash_file "$temp/$component")" = "$expected" ] || fail 'binary checksum mismatch'
        chmod 755 "$temp/$component"
        [ "$("$temp/$component" --version)" = "$component ${version#v}" ] || fail 'binary version or platform mismatch'
    done
    fi
    # A private staging directory lives on the destination volume for rename.
    destination=$prefix/versions/$version
    if [ -e "$destination" ]; then
        for required in components LICENSE THIRD_PARTY_NOTICES.txt NOTICE_INVENTORY.json $components; do
            require_owned_path "versions/$version/$required"
        done
        [ "$(cat "$destination/components")" = "$components" ] || fail 'version already installed with different components'
        for component in $components; do
            cmp -s "$temp/$component" "$destination/$component" || fail 'existing version differs from release'
        done
        for resource in LICENSE THIRD_PARTY_NOTICES.txt NOTICE_INVENTORY.json; do cmp -s "$temp/$resource" "$destination/$resource" || fail 'existing notices differ from release'; done
    else
        stage=$(mktemp -d "$prefix/versions/.stage.XXXXXXXX") || fail 'staging failed'
        for component in $components; do cp "$temp/$component" "$stage/$component"; done
        for resource in LICENSE THIRD_PARTY_NOTICES.txt NOTICE_INVENTORY.json; do cp "$temp/$resource" "$stage/$resource"; done
        printf '%s\n' "$components" > "$stage/components"
        mv "$stage" "$destination"
        stage=
    fi
fi
# No content from a peer or archive is ever executed. Shims contain fixed names.
for component in $components; do
    case "$component" in agentciv-archive|agentciv-reader|agentciv-host|agentciv-conformance|agentciv-board) ;; *) fail 'invalid components' ;; esac
done
new_owned=$prefix/owned.new
# Regenerate owned shims and their hashes, including retained optional shims.
# One pointer activates the complete verified generation.
awk '$2 !~ /^bin\// { print }' "$prefix/owned.sha256" > "$new_owned"
for component in agentciv-archive agentciv-reader agentciv-host agentciv-conformance agentciv-board; do
    case " $components " in *" $component "*) selected=yes ;; *) selected=no ;; esac
    if [ "$selected" = no ] && ! has_owned_path "bin/$component" "$prefix/owned.sha256"; then continue; fi
    if { [ -e "$prefix/bin/$component" ] || [ -L "$prefix/bin/$component" ]; } && ! has_owned_path "bin/$component" "$prefix/owned.sha256"; then fail 'unowned command collision'; fi
    shim=$prefix/bin/.$component.new
    sed "s/@COMPONENT@/$component/g" > "$shim" <<'SHIM'
#!/bin/sh
root=$(CDPATH='' cd "$(dirname "$0")/.." && pwd) || exit 1
IFS= read -r version < "$root/current" || exit 1
if [ ! -f "$root/versions/$version/@COMPONENT@" ]; then printf '%s\n' 'AgentCiv: component unavailable in selected version' >&2; exit 1; fi
exec "$root/versions/$version/@COMPONENT@" "$@"
SHIM
    chmod 755 "$shim"
    mv "$shim" "$prefix/bin/$component"
    relative=bin/$component
    printf '%s %s\n' "$(hash_file "$prefix/$relative")" "$relative" >> "$new_owned"
    if [ "$selected" = yes ]; then
        relative=versions/$version/$component
        if ! has_owned_path "$relative" "$new_owned"; then printf '%s %s\n' "$(hash_file "$prefix/$relative")" "$relative" >> "$new_owned"; fi
    fi
done
relative=versions/$version/components
if ! has_owned_path "$relative" "$new_owned"; then printf '%s %s\n' "$(hash_file "$prefix/$relative")" "$relative" >> "$new_owned"; fi
for resource in LICENSE THIRD_PARTY_NOTICES.txt NOTICE_INVENTORY.json; do
    relative=versions/$version/$resource
    if ! has_owned_path "$relative" "$new_owned"; then printf '%s %s\n' "$(hash_file "$prefix/$relative")" "$relative" >> "$new_owned"; fi
done
mv "$new_owned" "$prefix/owned.sha256"
if [ "$version" != "$current" ]; then previous=$current; fi
printf '%s\n' "$previous" > "$prefix/previous.new"
mv "$prefix/previous.new" "$prefix/previous"
printf '%s\n' "$version" > "$prefix/current.new"
mv "$prefix/current.new" "$prefix/current"
printf '%s\n' "Installed AgentCiv $version in $prefix" 'No shell profiles were modified. Add this directory to PATH:' "$prefix/bin" \
    'Next step (local room): read docs/LOCAL_ENCOUNTER.md in a repository checkout.' \
    'Native installation supplies the utilities; the Python local room wrapper runs from a checkout.' \
    'Optional offline check:' "$prefix/bin/agentciv-archive demo"
