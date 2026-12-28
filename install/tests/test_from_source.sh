#!/usr/bin/env bash
set -euo pipefail

installer="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)/install.sh"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
fixtures="$tmp/fixtures"
mocks="$tmp/mocks"
mkdir -p "$fixtures/avenys/src/runtime" "$fixtures/avenys/src/pal" \
    "$fixtures/owl/src" "$fixtures/owl/native" "$fixtures/kioto" \
    "$fixtures/mire" "$fixtures/ilogical" "$mocks"

cat >"$fixtures/owl/owl.toml" <<'TOML'
[project]
name = "owl"
version = "1.6.99-test"
entry = "src/main.mire"
TOML
touch "$fixtures/owl/src/main.mire" "$fixtures/avenys/Cargo.toml"
for package in kioto mire ilogical; do
    printf '[project]\nname = "%s"\n' "$package" >"$fixtures/$package/owl.toml"
done

cat >"$mocks/git" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
printf '%s\n' "$*" >>"$GIT_LOG"
repo="${*: -2:1}"
destination="${*: -1}"
case "$repo" in
    */Avenys-rust) fixture=avenys ;;
    */owl) fixture=owl ;;
    */Kioto) fixture=kioto ;;
    */mire-lib) fixture=mire ;;
    */ilogical) fixture=ilogical ;;
    *) echo "unexpected clone: $repo" >&2; exit 2 ;;
esac
mkdir -p "$destination"
cp -a "$FIXTURE_ROOT/$fixture/." "$destination/"
MOCK
cat >"$mocks/apt-get" <<'MOCK'
#!/usr/bin/env bash
exit 0
MOCK
cat >"$mocks/wget" <<'MOCK'
#!/usr/bin/env bash
exit 0
MOCK
cat >"$mocks/sudo" <<'MOCK'
#!/usr/bin/env bash
exec "$@"
MOCK
cat >"$mocks/cargo" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
mkdir -p target/release
cat >target/release/mire <<'MIRE'
#!/usr/bin/env bash
set -euo pipefail
if [[ "${1:-}" == "--version" ]]; then echo 'Mire / Avenys test'; exit 0; fi
if [[ "${1:-}" == "build" ]]; then
    mkdir -p bin
    cp "$FAKE_OWL_BINARY" bin/main
    exit 0
fi
exit 2
MIRE
chmod +x target/release/mire
MOCK
cat >"$fixtures/owl-test-binary" <<'OWL'
#!/usr/bin/env bash
[[ "${1:-}" == "--version" || "${1:-}" == "-V" ]] && { echo 'Owl v1.6.99-test'; exit 0; }
exit 0
OWL
chmod +x "$mocks/git" "$mocks/apt-get" "$mocks/wget" "$mocks/sudo" "$mocks/cargo" "$fixtures/owl-test-binary"

FIXTURE_ROOT="$fixtures" FAKE_OWL_BINARY="$fixtures/owl-test-binary" \
GIT_LOG="$tmp/git.log" HOME="$tmp/home" MIRE_PREFIX="$tmp/prefix" NO_PROFILE=1 \
PATH="$mocks:$PATH" bash "$installer" --from-source >"$tmp/install.log" 2>&1

test -x "$tmp/prefix/bin/mire"
test -x "$tmp/prefix/bin/owl"
test -f "$tmp/home/.owl/libs/kioto/owl.toml"
test -f "$tmp/home/.owl/libs/mire/owl.toml"
test -f "$tmp/home/.owl/libs/ilogical/owl.toml"
"$tmp/prefix/bin/owl" --version | grep -Fq 'Owl v1.6.99-test'
grep -Fq -- '--branch fix/owl-dependency-resolve-segfault' "$tmp/git.log"
grep -Fq -- '--branch Kioto-V3.0.0' "$tmp/git.log"
grep -Fq -- '--branch feature/pal-handle-table' "$tmp/git.log"
grep -Fq -- '--branch fix/platform-layer-in-mire' "$tmp/git.log"
grep -Fq 'owl built and installed' "$tmp/install.log"

echo "source installer builds Owl from its manifest and installs all required libraries"
