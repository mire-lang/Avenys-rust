#!/bin/sh
# riscv64-build.sh — build the Mire compiler (or owl) as a native riscv64
# GNU/Linux binary inside a riscv64 container running under QEMU emulation.
# Run it from an amd64/arm64 host after enabling binfmt_misc, e.g.:
#
#   docker run --rm --privileged tonistiigi/binfmt --install all
#   docker run --rm --platform linux/riscv64 \
#       -v "$PWD":/buildsrc riscv64/ubuntu:26.04 \
#       /buildsrc/.github/scripts/riscv64-build.sh /buildsrc compiler
#
# <workdir> must contain, mounted read-write:
#   compiler mode: the Avenys checkout (Cargo.toml at its root)
#   owl mode:      owl-src/, kioto-src/ and mire-src/ checkouts; the mire
#                  binary must already be installed into the container
#                  (e.g. from the compiler-mode artifact).
#
# WHY ubuntu:26.04: apt.llvm.org ships no riscv64 packages, but Ubuntu 26.04
# (resolute) provides llvm-22 / llvm-22-dev / clang-22 / lld-22 for riscv64 in
# its ports repo. The compiler only runs the LLVM tools (`opt`, `llc`,
# `llvm-ar`); it does not link libLLVM, so the tools' major version is not a
# build constraint and 22 is fine here.

set -e

SRC="${1:?usage: riscv64-build.sh <workdir> <compiler|owl>}"
MODE="${2:-compiler}"

[ -d "$SRC" ] || { echo "error: $SRC is not a directory" >&2; exit 1; }
cd "$SRC"

export DEBIAN_FRONTEND=noninteractive

echo "== riscv64 build: installing base toolchain =="
apt-get update -qq
apt-get install -y -qq \
    curl wget ca-certificates build-essential git pkg-config \
    libsodium-dev zlib1g-dev libzstd-dev libarchive-dev \
    llvm-22 llvm-22-dev llvm-22-tools clang-22 lld-22 libpolly-22-dev \
    || { echo "error: apt install failed (llvm-22 requires Ubuntu 26.04 riscv64 ports)" >&2; exit 1; }

# mire invokes clang/llc/opt/ld.lld by their plain names; provide wrappers.
for t in clang clang++ llc opt llvm-config llvm-ar llvm-nm llvm-objcopy llvm-ranlib llvm-strip ld.lld; do
    if [ -x "/usr/bin/${t}-22" ]; then
        ln -sf "${t}-22" "/usr/bin/${t}"
    fi
done

echo "== riscv64 build: installing rust =="
if ! command -v rustc >/dev/null 2>&1; then
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
fi
export PATH="$HOME/.cargo/bin:$PATH"

case "$MODE" in
    compiler)
        echo "== riscv64 build: compiling Avenys (LLVM 22) =="
        command -v clang-22 >/dev/null 2>&1
        cargo build --release --locked
        test -x target/release/mire && echo "mire riscv64 OK"
        ;;
    owl)
        # MIRE_TARBALL (optional): a mire-compiler-*.tar.gz to install into the
        # container before building owl (used by the riscv64 owl job, which runs
        # in a fresh container without the compiler-mode checkout).
        if [ -n "${MIRE_TARBALL:-}" ]; then
            echo "== installing mire from ${MIRE_TARBALL} =="
            mdir="$(mktemp -d)"
            tar xzf "$MIRE_TARBALL" -C "$mdir"
            cp "$mdir/compiler/mire" /usr/local/bin/mire
            chmod +x /usr/local/bin/mire
            mkdir -p /usr/local/lib/mire
            cp -r "$mdir/compiler/runtime" /usr/local/lib/mire/runtime
            cp -r "$mdir/compiler/pal" /usr/local/lib/mire/pal
            rm -rf "$mdir"
        fi
        command -v mire >/dev/null 2>&1 || { echo "error: mire is not on PATH" >&2; exit 1; }
        [ -d owl-src ] || { echo "error: owl-src checkout missing" >&2; exit 1; }
        [ -d kioto-src ] || { echo "error: kioto-src checkout missing" >&2; exit 1; }
        [ -d mire-src ] || { echo "error: mire-src checkout missing" >&2; exit 1; }

        echo "== riscv64 build: installing base toolchain (owl) =="
        apt-get update -qq
        apt-get install -y -qq \
            build-essential git pkg-config curl wget ca-certificates \
            llvm-22 llvm-22-dev llvm-22-tools clang-22 lld-22 libpolly-22-dev \
            || { echo "error: apt install failed" >&2; exit 1; }

        # mire invokes clang/llc/opt/ld.lld by their plain names; provide wrappers.
        for t in clang clang++ llc opt llvm-config llvm-ar llvm-nm llvm-objcopy llvm-ranlib llvm-strip ld.lld; do
            if [ -x "/usr/bin/${t}-22" ]; then
                ln -sf "${t}-22" "/usr/bin/${t}"
            fi
        done

        # tcc is not packaged for riscv64 in ubuntu:26.04; build from source.
        if ! command -v tcc >/dev/null 2>&1; then
            echo "== riscv64 build: compiling tcc from source =="
            TCC_DIR="$(mktemp -d)"
            curl -fsSL https://github.com/TinyCC/tinycc/archive/refs/tags/rel_0_9_27.tar.gz \
                | tar xz -C "$TCC_DIR"
            ( cd "$TCC_DIR"/tinycc-rel_0_9_27 \
                && ./configure --prefix=/usr/local \
                && make -j "$(nproc)" \
                && make install ) \
                || { echo "error: tcc build failed" >&2; exit 1; }
            rm -rf "$TCC_DIR"
        fi

        echo "== riscv64 build: generating avenys config (owl) =="
        owl_version=$(sed -n 's/^version = "\(.*\)"/\1/p' owl-src/owl.toml | head -1)
        owl_entry=$(sed -n 's/^entry = "\(.*\)"/\1/p' owl-src/owl.toml | head -1)
        if [ -z "$owl_version" ] || [ -z "$owl_entry" ]; then
            echo "error: owl.toml is missing [project] version or entry" >&2
            exit 1
        fi
        cat > owl-src/native/mire-config.toml <<EOF
[project]
name = "owl"
version = "$owl_version"
entry = "$owl_entry"

[build]
profile = "release"
opt-level = 3
artifact = "bin"
runtime = "minimal"
target = "riscv64-unknown-linux-gnu"

[paths]
bin = "/buildsrc/owl-src/bin"
cache = "/tmp/owl-archive-cache"

[cfg]
libs = []
sources = []
link-dirs = []
cflags = []
EOF

        # The generated config carries no [dependencies], so `load kioto` and
        # `load mire` resolve from --lib-dir (~/.owl/libs).
        mkdir -p "$HOME/.owl/libs"
        rm -rf "$HOME/.owl/libs/kioto" "$HOME/.owl/libs/mire"
        cp -a kioto-src "$HOME/.owl/libs/kioto"
        cp -a mire-src "$HOME/.owl/libs/mire"

        echo "== riscv64 build: compiling owl =="
        ( cd owl-src && mire build "$owl_entry" --release -O3 --no-analysis-cache --config native/mire-config.toml --lib-dir "$HOME/.owl/libs" )
        test -x owl-src/bin/main && echo "owl riscv64 OK"

        # Bundle the libsodium runtime lib (owl resolves it via its RUNPATH
        # $ORIGIN/../lib/mire; the installer copies owl/lib/*.so* there).
        mkdir -p owl-src/lib
        find /usr/lib -name 'libsodium.so.23*' -exec cp -a {} owl-src/lib/ \;
        ;;
    *)
        echo "error: unknown mode '$MODE' (expected compiler|owl)" >&2
        exit 1
        ;;
esac