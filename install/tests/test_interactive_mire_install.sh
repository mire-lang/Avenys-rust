#!/usr/bin/env bash
set -euo pipefail

installer_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

mkdir -p "$tmp/mocks" "$tmp/home"
cat >"$tmp/mocks/sudo" <<'MOCK'
#!/bin/sh
exec "$@"
MOCK
cat >"$tmp/mocks/apt-get" <<'MOCK'
#!/bin/sh
exit 0
MOCK
cat >"$tmp/mocks/curl" <<'MOCK'
#!/bin/sh
set -eu
request="$*"
output=""
while [ "$#" -gt 0 ]; do
    case "$1" in
        -o) output="$2"; shift 2 ;;
        -*) shift ;;
        *) shift ;;
    esac
done
[ -n "$output" ] || exit 2
stage="$(mktemp -d)"
mkdir -p "$stage/package"
case "$request" in
    *ilogical*) package=ilogical; version=0.2.0 ;;
    *) package=mire; version=2.1.5-beta ;;
esac
printf '[project]\nname = "%s"\nversion = "%s"\n' "$package" "$version" >"$stage/package/owl.toml"
ln -s "$package@$version" "$stage/package/$package@$version"
ln -s owl.toml "$stage/package/package-manifest.link"
tar czf "$output" -C "$stage" package
rm -rf "$stage"
MOCK
chmod +x "$tmp/mocks/sudo" "$tmp/mocks/apt-get" "$tmp/mocks/curl"

printf '4\n' | script -qec \
    "HOME='$tmp/home' MIRE_PREFIX='$tmp/prefix' PATH='$tmp/mocks:/usr/bin:/bin' bash '$installer_dir/install.sh' --interactive" \
    /dev/null >"$tmp/interactive.log"
grep -Fq '4) Mire standard library' "$tmp/interactive.log"
grep -Fq 'mire installed from source' "$tmp/interactive.log"
grep -Fq 'Installation Complete' "$tmp/interactive.log"
test -f "$tmp/home/.owl/libs/mire/owl.toml"
test ! -L "$tmp/home/.owl/libs/mire/mire@2.1.5-beta"
test -L "$tmp/home/.owl/libs/mire/package-manifest.link"

mkdir -p "$tmp/ilogical-home"
printf '8\n' | script -qec \
    "HOME='$tmp/ilogical-home' MIRE_PREFIX='$tmp/ilogical-prefix' PATH='$tmp/mocks:/usr/bin:/bin' bash '$installer_dir/install.sh' --interactive" \
    /dev/null >"$tmp/ilogical-interactive.log"
grep -Fq '8) Ilogical standard library' "$tmp/ilogical-interactive.log"
grep -Fq 'ilogical installed from source' "$tmp/ilogical-interactive.log"
test -f "$tmp/ilogical-home/.owl/libs/ilogical/owl.toml"

if HOME="$tmp/home" MIRE_PREFIX="$tmp/non-tty-prefix" PATH="/usr/bin:/bin" \
    bash "$installer_dir/install.sh" --interactive </dev/null >"$tmp/non-tty.log" 2>&1; then
    echo "interactive mode unexpectedly accepted stdin without a terminal" >&2
    exit 1
fi
grep -Fq 'Interactive mode needs a terminal' "$tmp/non-tty.log"

echo "interactive Mire installer tests passed"
