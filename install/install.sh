#!/bin/bash
set -euo pipefail

# Mire Toolchain Installer v4.4.44
# ============================================================
# SEPARATE INSTALLATION LINKS (copy/paste each as needed)
# ============================================================
#
# QUICK INSTALLS (latest working versions):
#   Quick install (mire + owl + kioto + ilogical):
#   curl -fsSL https://raw.githubusercontent.com/mire-lang/Avenys-rust/main/install/install.sh | bash -s -- --mireup
#
#   Install mire compiler only:
#   curl -fsSL https://raw.githubusercontent.com/mire-lang/Avenys-rust/main/install/install.sh | bash -s -- --compiler
#
#   Install owl package manager only:
#   curl -fsSL https://raw.githubusercontent.com/mire-lang/Avenys-rust/main/install/install.sh | bash -s -- --owl
#
#   Install kioto library only:
#   curl -fsSL https://raw.githubusercontent.com/mire-lang/Avenys-rust/main/install/install.sh | bash -s -- --kioto
#
#   Install mire standard library only:
#   curl -fsSL https://raw.githubusercontent.com/mire-lang/Avenys-rust/main/install/install.sh | bash -s -- --mire
#
#   Install SDL library only:
#   curl -fsSL https://raw.githubusercontent.com/mire-lang/Avenys-rust/main/install/install.sh | bash -s -- --sdl
#
#   Install SQLite library only:
#   curl -fsSL https://raw.githubusercontent.com/mire-lang/Avenys-rust/main/install/install.sh | bash -s -- --sqlite
#
#   Install WASM library only:
#   curl -fsSL https://raw.githubusercontent.com/mire-lang/Avenys-rust/main/install/install.sh | bash -s -- --wasm
#
#   Full interactive install:
#   curl -fsSL https://raw.githubusercontent.com/mire-lang/Avenys-rust/main/install/install.sh | bash -s -- --interactive
#
#   Build from source (all components):
#   curl -fsSL https://raw.githubusercontent.com/mire-lang/Avenys-rust/main/install/install.sh | bash -s -- --from-source
#
# SPECIFIC VERSION INSTALLS (replace VERSION with desired tag):
#   Mire compiler v4.4.44:
#   curl -fsSL https://raw.githubusercontent.com/mire-lang/Avenys-rust/main/install/install.sh | MIRE_VERSION=v4.4.44 bash -s -- --compiler
#
#   Owl v1.6.12:
#   curl -fsSL https://raw.githubusercontent.com/mire-lang/Avenys-rust/main/install/install.sh | OWL_VERSION=v1.6.12 bash -s -- --owl
#
#   Both specific versions:
#   curl -fsSL https://raw.githubusercontent.com/mire-lang/Avenys-rust/main/install/install.sh | MIRE_VERSION=v4.4.44 OWL_VERSION=v1.6.5 bash -s -- --mireup
#
# DIRECT RELEASE DOWNLOAD LINKS (manual installation):
#   Mire Compiler:
#     x86_64:   https://github.com/mire-lang/Avenys-rust/releases/download/v4.4.44/mire-compiler-x86_64-unknown-linux-gnu.tar.gz
#     aarch64:  https://github.com/mire-lang/Avenys-rust/releases/download/v4.4.44/mire-compiler-aarch64-unknown-linux-gnu.tar.gz
#     riscv64:  https://github.com/mire-lang/Avenys-rust/releases/download/v4.4.44/mire-compiler-riscv64-unknown-linux-gnu.tar.gz
#     All:      https://github.com/mire-lang/Avenys-rust/releases/tag/v4.4.44
#
#   Owl Package Manager:
#     x86_64:   https://github.com/mire-lang/owl/releases/download/v1.6.12/owl-linux-x86_64.tar.gz
#     aarch64:  https://github.com/mire-lang/owl/releases/download/v1.6.12/owl-linux-aarch64.tar.gz
#     All:      https://github.com/mire-lang/owl/releases/tag/v1.6.12
#
#   Previous versions: replace v4.4.44/v1.6.12 with desired tag
#     https://github.com/mire-lang/Avenys-rust/releases
#     https://github.com/mire-lang/owl/releases
#
# UNINSTALL:
#   curl -fsSL https://raw.githubusercontent.com/mire-lang/Avenys-rust/main/install/uninstall.sh | bash -s -- --force
#
# ============================================================
# END OF SEPARATE LINKS SECTION
# ============================================================

# Default versions (can be overridden via env vars)
# NOTE: Use latest KNOWN WORKING releases
# The compiler and the package manager are the last published releases; the
# standard libraries are the branches that carry the platform-layer
# migration, because the branches named before it carry the code from before
# it and that code does not build against the migrated compiler.
DEFAULT_MIRE_VERSION="v4.4.44"
DEFAULT_OWL_VERSION="v1.6.12"
DEFAULT_KIOTO_VERSION="Kioto-V3.0.0"
DEFAULT_OWL_SOURCE_REF="fix/owl-dependency-resolve-segfault"
DEFAULT_MIRE_LIB_REF="feature/pal-handle-table"
DEFAULT_ILOGICAL_REF="fix/platform-layer-in-mire"

MIRE_VERSION="${MIRE_VERSION:-$DEFAULT_MIRE_VERSION}"
OWL_VERSION="${OWL_VERSION:-$DEFAULT_OWL_VERSION}"
KIOTO_VERSION="${KIOTO_VERSION:-$DEFAULT_KIOTO_VERSION}"
OWL_SOURCE_REF="${OWL_SOURCE_REF:-$DEFAULT_OWL_SOURCE_REF}"
MIRE_LIB_REF="${MIRE_LIB_REF:-$DEFAULT_MIRE_LIB_REF}"
ILOGICAL_REF="${ILOGICAL_REF:-$DEFAULT_ILOGICAL_REF}"

SCRIPT_URL="${MIRE_INSTALL_SCRIPT_URL:-https://raw.githubusercontent.com/mire-lang/Avenys-rust/main/install/install.sh}"

# Colors for pretty output
if [ -t 1 ]; then
    RED=$(printf '\033[0;31m')
    GREEN=$(printf '\033[0;32m')
    YELLOW=$(printf '\033[1;33m')
    BLUE=$(printf '\033[0;34m')
    CYAN=$(printf '\033[0;36m')
    BOLD=$(printf '\033[1m')
    NC=$(printf '\033[0m') # No Color
else
    RED='' GREEN='' YELLOW='' BLUE='' CYAN='' BOLD='' NC=''
fi

# Progress indicator - robust, no garbage
spinner_pid=""
spinner_active=0

# Clean up spinner on exit
cleanup_spinner() {
    if [ "$spinner_active" = "1" ]; then
        kill "$spinner_pid" 2>/dev/null
        wait "$spinner_pid" 2>/dev/null
        printf "\r\033[K"
        spinner_active=0
    fi
}
trap cleanup_spinner EXIT INT TERM

start_spinner() {
    local msg="$1"
    if [ ! -t 1 ]; then
        printf "  ... %s\n" "$msg"
        return
    fi
    spinner_active=1
    (
        local chars='|/-\'
        local i=0
        while true; do
            printf "\r\033[K%s[%s]%s %s" "$CYAN" "${chars:i:1}" "$NC" "$msg"
            i=$(( (i + 1) % 4 ))
            sleep 0.1
        done
    ) &
    spinner_pid=$!
}

stop_spinner() {
    local success="${1:-0}"
    local msg="${2:-}"
    if [ "$spinner_active" = "1" ]; then
        kill "$spinner_pid" 2>/dev/null || true
        wait "$spinner_pid" 2>/dev/null || true
        spinner_active=0
        if [ -t 1 ]; then
            printf "\r\033[K"
        fi
    fi
    if [ "$success" = "0" ]; then
        printf "%s[OK]%s %s\n" "$GREEN" "$NC" "$msg"
    else
        printf "%s[FAILED]%s %s\n" "$RED" "$NC" "$msg"
    fi
}

log_info() { printf "%s[INFO]%s %s\n" "$BLUE" "$NC" "$1"; }
log_success() { printf "%s[OK]%s %s\n" "$GREEN" "$NC" "$1"; }
log_warn() { printf "%s[WARN]%s %s\n" "$YELLOW" "$NC" "$1"; }
log_error() { printf "%s[ERROR]%s %s\n" "$RED" "$NC" "$1"; }

# Detect if running as root or user
if [ "$(id -u)" = "0" ]; then
    DEFAULT_PREFIX="/usr/local"
    IS_ROOT=1
    SUDO=""
else
    DEFAULT_PREFIX="$HOME/.local"
    IS_ROOT=0
    SUDO="sudo"
fi

PREFIX="${MIRE_PREFIX:-$DEFAULT_PREFIX}"
BIN_DIR="${PREFIX}/bin"
OWL_HOME="$HOME/.owl"
MIRE_HOME="$HOME/.mire"

# Make freshly installed tools visible to the rest of the script
export PATH="$BIN_DIR:$PATH"

# Version variables (can be overridden)
MIRE_VERSION="${MIRE_VERSION:-$DEFAULT_MIRE_VERSION}"
OWL_VERSION="${OWL_VERSION:-$DEFAULT_OWL_VERSION}"
KIOTO_VERSION="${KIOTO_VERSION:-$DEFAULT_KIOTO_VERSION}"

usage() {
    cat << 'USAGE'
Mire Toolchain Installer v4.4.44

Usage:
  install.sh [options]

Options:
  --mireup              Quick default install (mire + owl + kioto + ilogical)
  --interactive         Interactive menu to select components
  --from-source         Build everything from source
  --compiler            Install Mire compiler
  --owl                 Install Owl package manager
  --kioto               Install Kioto library
  --mire                Install Mire standard library
  --ilogical            Install Ilogical standard library
  --sdl                 Install SDL library
  --sqlite              Install SQLite library
  --wasm                Install WASM library
  --prefix <path>       Install prefix (default: /usr/local or ~/.local)
  --yes, -y             Non-interactive (assume yes)
  --help, -h            Show this help

Environment Variables:
  MIRE_VERSION=vX.Y.Z   Specific mire version to install (default: v4.4.44)
  OWL_VERSION=vX.Y.Z    Specific owl version to install (default: v1.6.12)
  KIOTO_VERSION=branch  Specific kioto branch/tag (default: Kioto-V3.0.0)
  OWL_SOURCE_REF=branch Owl source branch for --from-source
  MIRE_LIB_REF=branch   Mire library source branch
  ILOGICAL_REF=branch   Ilogical source branch

Examples:
  # Quick install (mire + owl + kioto) - latest versions
  curl -fsSL https://raw.githubusercontent.com/mire-lang/Avenys-rust/main/install/install.sh | bash -s -- --mireup

  # Install specific versions
  MIRE_VERSION=v4.4.44 OWL_VERSION=v1.6.12 curl -fsSL .../install.sh | bash -s -- --mireup

  # Install only mire compiler v4.4.17
  MIRE_VERSION=v4.4.17 curl -fsSL .../install.sh | bash -s -- --compiler

  # Interactive selection
  curl -fsSL .../install.sh | bash -s -- --interactive

  # Build from source
  curl -fsSL .../install.sh | bash -s -- --from-source
USAGE
}

MIREUP=0
INTERACTIVE=0
FROM_SOURCE=0
INSTALL_COMPILER=0
INSTALL_OWL=0
INSTALL_KIOTO=0
INSTALL_MIRE=0
INSTALL_ILOGICAL=0
INSTALL_SDL=0
INSTALL_SQLITE=0
INSTALL_WASM=0
YES=0
NO_PROFILE="${NO_PROFILE:-0}"

while [ $# -gt 0 ]; do
    case "$1" in
        --mireup) MIREUP=1; INSTALL_COMPILER=1; INSTALL_OWL=1; INSTALL_KIOTO=1; INSTALL_MIRE=1; INSTALL_ILOGICAL=1; shift ;;
        --interactive) INTERACTIVE=1; shift ;;
        --from-source) FROM_SOURCE=1; shift ;;
        --compiler) INSTALL_COMPILER=1; shift ;;
        --owl) INSTALL_OWL=1; shift ;;
        --kioto) INSTALL_KIOTO=1; shift ;;
        --mire) INSTALL_MIRE=1; shift ;;
        --ilogical) INSTALL_ILOGICAL=1; shift ;;
        --sdl) INSTALL_SDL=1; shift ;;
        --sqlite) INSTALL_SQLITE=1; shift ;;
        --wasm) INSTALL_WASM=1; shift ;;
        --prefix) PREFIX="$2"; BIN_DIR="${PREFIX}/bin"; shift 2 ;;
        --yes|-y) YES=1; shift ;;
        --help|-h) usage; exit 0 ;;
        *) shift ;;
    esac
done

# --prefix is parsed after the initial PATH setup, so refresh PATH here too.
export PATH="$BIN_DIR:$PATH"

# Print header
printf "%s%s%s\n" "${BOLD}${BLUE}================================================${NC}" "" ""
printf "%s%s%s\n" "${BOLD}${BLUE}  Mire Toolchain Installer v4.4.44${NC}" "" ""
printf "%s%s%s\n" "${BOLD}${BLUE}================================================${NC}" "" ""
printf "\n"
log_info "Prefix: ${BOLD}$PREFIX${NC}"
log_info "User: $(whoami)"
printf "\n"

# Ensure directories
mkdir -p "$BIN_DIR" "$OWL_HOME" "$OWL_HOME/libs" "$OWL_HOME/modules" "$MIRE_HOME"
mkdir -p "$PREFIX/lib/mire"

# Detect if updating or fresh install
UPDATING=0
if [ -f "$BIN_DIR/mire" ] || [ -f "$BIN_DIR/owl" ]; then
    UPDATING=1
    log_info "Existing installation detected - will update components"
fi

if [ "$INTERACTIVE" = "1" ]; then
    printf "%s%s%s\n" "${CYAN}Select components to install (space/comma separated):${NC}" "" ""
    printf "  1) Avenys (mire compiler)\n"
    printf "  2) Owl (package manager)\n"
    printf "  3) Kioto (library)\n"
    printf "  4) Mire standard library\n"
    printf "  5) SDL (library)\n"
    printf "  6) SQLite (library)\n"
    printf "  7) WASM (library)\n"
    printf "  8) Ilogical standard library\n"
    printf "\n"
    printf "Enter numbers (e.g. 1 2 3 or 1,2,3): "
    if ! exec 3</dev/tty 2>/dev/null; then
        log_error "Interactive mode needs a terminal; use --compiler, --owl, or --mireup in scripts"
        exit 2
    fi
    if ! IFS= read -r selection <&3; then
        exec 3<&-
        log_error "Could not read the component selection from the terminal"
        exit 2
    fi
    exec 3<&-
    selection=$(echo "$selection" | tr ',' ' ')
    INSTALL_COMPILER=0
    INSTALL_OWL=0
    INSTALL_KIOTO=0
    INSTALL_MIRE=0
    INSTALL_ILOGICAL=0
    INSTALL_SDL=0
    INSTALL_SQLITE=0
    INSTALL_WASM=0
    for s in $selection; do
        case "$s" in
            1) INSTALL_COMPILER=1 ;;
            2) INSTALL_OWL=1 ;;
            3) INSTALL_KIOTO=1 ;;
            4) INSTALL_MIRE=1 ;;
            5) INSTALL_SDL=1 ;;
            6) INSTALL_SQLITE=1 ;;
            7) INSTALL_WASM=1 ;;
            8) INSTALL_ILOGICAL=1 ;;
        esac
    done
    printf "\n"
fi

# Function to fix binary RPATH for bundled libraries
fix_binary_rpath() {
    local binary="$1"
    local lib_dir="$2"
    local rel_path='$ORIGIN/../lib/mire'

    if command -v patchelf >/dev/null 2>&1; then
        patchelf --set-rpath "$rel_path" "$binary" 2>/dev/null && return 0 || true
    fi

    # Fallback: create a wrapper script that sets LD_LIBRARY_PATH
    local real_binary="${binary}.bin"
    mv "$binary" "$real_binary"
    cat > "$binary" << WRAPEOF
#!/bin/sh
# Wrapper for $(basename "$binary") - sets library path for bundled libsodium
export LD_LIBRARY_PATH="${lib_dir}\${LD_LIBRARY_PATH:+:\$LD_LIBRARY_PATH}"
exec "${real_binary}" "\$@"
WRAPEOF
    chmod +x "$binary"
    return 0
}

# Function to install system dependencies
install_deps() {
    local deps_type="$1"
    start_spinner "Installing system dependencies ($deps_type)"
    
    if command -v apt-get >/dev/null 2>&1; then
        $SUDO apt-get update -qq
        case "$deps_type" in
            build)
                $SUDO apt-get install -y -qq curl wget git build-essential pkg-config \
                    libssl-dev libsodium-dev zlib1g-dev libzstd-dev libarchive-dev tcc patchelf
                # The compiler shells out to the LLVM tools (`opt`, `llc`,
                # `llvm-ar`) and to clang/lld; it does not link libLLVM. The
                # tools are enough, and any recent major version works, so no
                # development package or `llvm-config` is needed. Install the
                # version the project is tested against.
                wget -qO- https://apt.llvm.org/llvm.sh | $SUDO bash -s -- 23
                $SUDO apt-get install -y -qq clang-23 llvm-23 lld-23 llvm-23-tools
                ;;
            runtime)
                $SUDO apt-get install -y -qq \
                    git libc6-dev llvm libsodium23 libzstd-dev libarchive-dev zlib1g-dev tcc libtcc-dev libsqlite3-dev
                ;;
        esac
    elif command -v pacman >/dev/null 2>&1; then
        case "$deps_type" in
            build)
                $SUDO pacman -S --needed --noconfirm curl git base-devel clang llvm lld openssl \
                    libsodium zlib zstd libarchive tcc patchelf
                ;;
            runtime)
                $SUDO pacman -S --needed --noconfirm git glibc llvm libsodium zlib zstd libarchive tcc sqlite
                ;;
        esac
    elif command -v dnf >/dev/null 2>&1; then
        case "$deps_type" in
            build)
                # Try to install available packages, ignore missing ones
                $SUDO dnf install -y curl git gcc gcc-c++ clang llvm llvm-devel lld cargo \
                    pkgconf-pkg-config openssl-devel zlib-devel zstd-devel \
                    libarchive-devel patchelf 2>/dev/null || true
                # Try to install libsodium-devel if available
                $SUDO dnf install -y libsodium-devel 2>/dev/null || true
                # Install tcc from source if not available
                if ! command -v tcc >/dev/null 2>&1; then
                    start_spinner "Installing tcc from source"
                    cd /tmp && rm -rf tinycc && git clone --depth 1 https://github.com/TinyCC/tinycc.git 2>/dev/null && cd tinycc && ./configure --prefix=/usr/local 2>/dev/null && make -j$(nproc) 2>/dev/null && sudo make install 2>/dev/null
                    stop_spinner 0 "tcc installed from source"
                fi
                # Install libsodium from source if not available
                if ! pkg-config --exists libsodium 2>/dev/null; then
                    start_spinner "Installing libsodium from source"
                    cd /tmp && rm -rf libsodium && git clone --depth 1 --branch stable https://github.com/jedisct1/libsodium.git 2>/dev/null && cd libsodium && ./configure --prefix=/usr/local 2>/dev/null && make -j$(nproc) 2>/dev/null && sudo make install 2>/dev/null
                    stop_spinner 0 "libsodium installed from source"
                fi
                ;;
            runtime)
                $SUDO dnf install -y git glibc-devel llvm zlib zstd libarchive sqlite 2>/dev/null || true
                # Install tcc from source if not available
                if ! command -v tcc >/dev/null 2>&1; then
                    start_spinner "Installing tcc from source"
                    cd /tmp && rm -rf tinycc && git clone --depth 1 https://github.com/TinyCC/tinycc.git 2>/dev/null && cd tinycc && ./configure --prefix=/usr/local 2>/dev/null && make -j$(nproc) 2>/dev/null && sudo make install 2>/dev/null
                    stop_spinner 0 "tcc installed from source"
                fi
                # Install libsodium from source if not available
                if ! pkg-config --exists libsodium 2>/dev/null; then
                    start_spinner "Installing libsodium from source"
                    cd /tmp && rm -rf libsodium && git clone --depth 1 --branch stable https://github.com/jedisct1/libsodium.git 2>/dev/null && cd libsodium && ./configure --prefix=/usr/local 2>/dev/null && make -j$(nproc) 2>/dev/null && sudo make install 2>/dev/null
                    stop_spinner 0 "libsodium installed from source"
                fi
                ;;
        esac
    elif command -v zypper >/dev/null 2>&1; then
        case "$deps_type" in
            build)
                $SUDO zypper install -y curl git gcc gcc-c++ clang llvm llvm-devel lld rust \
                    cargo libopenssl-devel libsodium-devel zlib-devel libzstd-devel \
                    libarchive-devel patchelf
                ;;
            runtime)
                $SUDO zypper install -y git glibc-devel llvm libsodium zlib zstd libarchive tcc sqlite
                ;;
        esac
    fi
    stop_spinner 0 "System dependencies installed"
}

# Function to install Rust
install_rust() {
    if ! command -v rustc >/dev/null 2>&1; then
        start_spinner "Installing Rust toolchain"
        curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
        export PATH="$HOME/.cargo/bin:$PATH"
        stop_spinner 0 "Rust toolchain installed"
    fi
}

# Expose versioned LLVM binaries in the install prefix when a distro does not
# provide unversioned `opt` and `llc` commands. Mire invokes both tools by name
# when it compiles programs, so finding only `opt-23` is not sufficient.
ensure_llvm_tools() {
    local tool root candidate missing=""
    mkdir -p "$BIN_DIR"
    for tool in opt llc; do
        if command -v "$tool" >/dev/null 2>&1; then
            continue
        fi
        candidate=""
        for root in "$@"; do
            if [ -x "$root/$tool" ]; then candidate="$root/$tool"; fi
        done
        if [ -n "$candidate" ]; then
            ln -sfn "$candidate" "$BIN_DIR/$tool"
        else
            missing="$missing $tool"
        fi
    done
    if [ -n "$missing" ]; then
        log_error "LLVM tools not found:$missing (install the llvm package)"
        return 1
    fi
}

# Function to configure MOR registry
configure_mor_registry() {
    start_spinner "Configuring MOR registry"

    local mor_dir="$OWL_HOME/reg/mor"
    local index_url="https://raw.githubusercontent.com/mire-lang/libs/main/reg/index.toml"
    local meta_url="https://raw.githubusercontent.com/mire-lang/libs/main/reg/registry.json"

    mkdir -p "$mor_dir" "$OWL_HOME/cfg" "$OWL_HOME/libs"
    printf '1\n' > "$mor_dir/protocol"
    printf "%s\n" "https://github.com/mire-lang/libs/raw/main/reg" > "$mor_dir/source_url"

    # Prefer the published index; fall back to a minimal offline copy.
    # The copy names the branches that carry the platform-layer migration and
    # the commit that carries it, so an offline install gets the same tree the
    # published index describes.
    if ! curl -fsSL "$index_url" -o "$mor_dir/index.toml"; then
        cat > "$mor_dir/index.toml" << EOF
[[packages]]
name = "mire"
version = "2.1.5-beta"
method = "clone"
repo = "mire-lang/mire-lib"
ref = "$MIRE_LIB_REF"

[[packages]]
name = "kioto"
version = "3.1.1"
method = "clone"
repo = "mire-lang/Kioto"
ref = "$KIOTO_VERSION"

[[packages]]
name = "sdl"
version = "1.3.2"
method = "clone"
repo = "mire-lang/SDL"
ref = "pr/1.3.1"
commit = "5626f03eba733dd591ddd7ec2b662592c75955b1"

[[packages]]
name = "sqlite"
version = "0.1.1"
method = "clone"
repo = "mire-lang/sqlite"
ref = "release/v0.1.0"
commit = "d8ecb0ea4d271cb0906e3015631bd49b63c6b0d1"

[[packages]]
name = "wasm"
version = "0.3.2"
method = "clone"
repo = "mire-lang/wasm-lib"
ref = "latest"
commit = "7c9777e42f245e62ac58d79744ce85bbaa80d942"

[[packages]]
name = "ilogical"
version = "0.2.0"
method = "clone"
repo = "mire-lang/ilogical"
ref = "$ILOGICAL_REF"
EOF
    fi
    curl -fsSL "$meta_url" -o "$mor_dir/registry.json" 2>/dev/null || true

    # Global owl configuration (owl regenerates it if missing).
    if [ ! -f "$OWL_HOME/cfg/global.toml" ]; then
        cat > "$OWL_HOME/cfg/global.toml" << 'EOF'
[registry]
default = "MOR"
required = true

[lock]
version = 3
update = "on-resolve"
strict = false

[build]
default-profile = "debug"
default-target = "SystemAuto"

[projects]
deps-path = "~/.owl/libs"
src = "./src/"
target = "./bin/"
cache = "./bin/.cache"
EOF
    fi

    stop_spinner 0 "MOR registry configured"
}

# Function to install mire compiler
install_mire() {
    local version="$1"
    start_spinner "Installing mire compiler $version"

    local arch triple tmpdir url
    arch=$(uname -m)
    case "$arch" in
        x86_64) triple="x86_64-unknown-linux-gnu" ;;
        aarch64|arm64) triple="aarch64-unknown-linux-gnu" ;;
        riscv64) triple="riscv64-unknown-linux-gnu" ;;
        *) triple="x86_64-unknown-linux-gnu" ;;
    esac

    tmpdir=$(mktemp -d)
    url="https://github.com/mire-lang/Avenys-rust/releases/download/${version}/mire-compiler-${triple}.tar.gz"

    if ! curl -fsSL "$url" -o "$tmpdir/mire.tar.gz"; then
        rm -rf "$tmpdir"
        stop_spinner 1 "Failed to download mire compiler $version"
        return 1
    fi

    if ! tar xzf "$tmpdir/mire.tar.gz" -C "$tmpdir"; then
        rm -rf "$tmpdir"
        stop_spinner 1 "Failed to extract mire compiler $version"
        return 1
    fi

    if [ ! -f "$tmpdir/compiler/mire" ]; then
        rm -rf "$tmpdir"
        stop_spinner 1 "mire binary missing from the $version archive"
        return 1
    fi

    mkdir -p "$BIN_DIR" "$PREFIX/lib/mire"
    cp "$tmpdir/compiler/mire" "$BIN_DIR/mire"
    chmod +x "$BIN_DIR/mire"
    if [ -d "$tmpdir/compiler/runtime" ]; then
        cp -r "$tmpdir/compiler/runtime" "$PREFIX/lib/mire/"
    fi
    if [ -d "$tmpdir/compiler/pal" ]; then
        cp -r "$tmpdir/compiler/pal" "$PREFIX/lib/mire/"
    fi
    fix_binary_rpath "$BIN_DIR/mire" "$PREFIX/lib/mire"
    local installed_version
    installed_version=$("$BIN_DIR/mire" --version 2>/dev/null || true)
    case "$installed_version" in
        *"$version"*) ;;
        *)
            rm -rf "$tmpdir"
            stop_spinner 1 "Mire archive version mismatch: requested $version, binary reports ${installed_version:-no version}"
            return 1
            ;;
    esac
    rm -rf "$tmpdir"

    stop_spinner 0 "Mire compiler installed ($version)"
}

# Function to install owl package manager
install_owl() {
    local version="$1"
    start_spinner "Installing owl package manager $version"

    local arch triple tmpdir url owl_bin
    arch=$(uname -m)
    case "$arch" in
        x86_64) triple="linux-x86_64" ;;
        aarch64|arm64) triple="linux-aarch64" ;;
        *) triple="linux-x86_64" ;;
    esac

    tmpdir=$(mktemp -d)
    url="https://github.com/mire-lang/owl/releases/download/${version}/owl-${triple}.tar.gz"

    if ! curl -fsSL "$url" -o "$tmpdir/owl.tar.gz"; then
        rm -rf "$tmpdir"
        stop_spinner 1 "Failed to download owl $version"
        return 1
    fi

    if ! tar xzf "$tmpdir/owl.tar.gz" -C "$tmpdir"; then
        rm -rf "$tmpdir"
        stop_spinner 1 "Failed to extract owl $version"
        return 1
    fi

    owl_bin="$tmpdir/owl/owl"
    if [ ! -f "$owl_bin" ]; then
        owl_bin=$(find "$tmpdir" -name owl -type f 2>/dev/null | head -1)
    fi
    if [ -z "$owl_bin" ] || [ ! -f "$owl_bin" ]; then
        rm -rf "$tmpdir"
        stop_spinner 1 "owl binary missing from the $version archive"
        return 1
    fi

    mkdir -p "$BIN_DIR" "$PREFIX/lib/mire" "$OWL_HOME/libs"
    cp "$owl_bin" "$BIN_DIR/owl"
    chmod +x "$BIN_DIR/owl"

    if [ -d "$tmpdir/owl/lib" ]; then
        cp -r "$tmpdir/owl/lib/." "$PREFIX/lib/mire/" 2>/dev/null || true
    fi
    if [ -d "$tmpdir/owl/kioto" ] && [ ! -e "$OWL_HOME/libs/kioto" ]; then
        cp -r "$tmpdir/owl/kioto" "$OWL_HOME/libs/kioto" 2>/dev/null || true
    fi

    fix_binary_rpath "$BIN_DIR/owl" "$PREFIX/lib/mire"
    local installed_version
    installed_version=$("$BIN_DIR/owl" --version 2>/dev/null || "$BIN_DIR/owl" -V 2>/dev/null || true)
    case "$installed_version" in
        *"$version"*) ;;
        *)
            rm -rf "$tmpdir"
            stop_spinner 1 "Owl archive version mismatch: requested $version, binary reports ${installed_version:-no version}"
            return 1
            ;;
    esac
    rm -rf "$tmpdir"

    stop_spinner 0 "Owl package manager installed ($version)"
}

# Function to install libraries via owl
library_installed() {
    local package="$1" candidate
    if [ -f "$OWL_HOME/libs/$package/owl.toml" ]; then
        return 0
    fi
    for candidate in "$OWL_HOME/libs/$package"@*; do
        if [ -f "$candidate/owl.toml" ]; then
            return 0
        fi
    done
    return 1
}

install_via_owl() {
    local pkg="$1"
    local log
    log=$(mktemp)
    start_spinner "Installing $pkg via owl"
    if owl install "$pkg" >"$log" 2>&1; then
        rm -f "$log"
        if library_installed "$pkg"; then
            stop_spinner 0 "$pkg installed"
            return 0
        fi
        stop_spinner 1 "Owl reported success but $pkg is missing from $OWL_HOME/libs"
        return 1
    else
        stop_spinner 1 "$pkg failed"
        printf "    %s\n" "--- owl install $pkg output (last 15 lines) ---"
        tail -n 15 "$log" | sed 's/^/    /'
        rm -f "$log"
        return 1
    fi
}

install_libraries_via_owl() {
    if ! command -v owl >/dev/null 2>&1; then
        log_warn "owl not found, skipping library installation via owl"
        return 1
    fi

    export PATH="$BIN_DIR:$PATH"

    # Ensure MOR registry is configured
    configure_mor_registry

    # Refresh the index from mire-lang/libs when online.
    local log
    log=$(mktemp)
    start_spinner "Syncing MOR registry"
    if owl reg sync >"$log" 2>&1; then
        rm -f "$log"
        stop_spinner 0 "Registry synced"
    else
        rm -f "$log"
        stop_spinner 0 "Registry kept (offline or sync failed)"
    fi

    if [ "$INSTALL_KIOTO" = "1" ] || [ "$MIREUP" = "1" ]; then
        install_via_owl kioto || install_libraries_direct kioto
    fi
    if [ "$INSTALL_SDL" = "1" ]; then
        install_via_owl sdl || log_warn "SDL installation failed; no direct source fallback is configured"
    fi
    if [ "$INSTALL_SQLITE" = "1" ]; then
        install_via_owl sqlite || log_warn "SQLite installation failed; no direct source fallback is configured"
    fi
    if [ "$INSTALL_WASM" = "1" ]; then
        install_via_owl wasm || log_warn "WASM installation failed; no direct source fallback is configured"
    fi
    if [ "$INSTALL_MIRE" = "1" ] || [ "$MIREUP" = "1" ]; then
        install_via_owl mire || install_libraries_direct mire
    fi
    if [ "$INSTALL_ILOGICAL" = "1" ] || [ "$MIREUP" = "1" ]; then
        install_via_owl ilogical || install_libraries_direct ilogical
    fi
}

# Function to install libraries directly (fallback)
install_libraries_direct() {
    printf "Installing libraries to %s...\n" "$OWL_HOME/libs"
    mkdir -p "$OWL_HOME/libs"
    local lib url tmpdir destination failed=0
    for lib in "$@"; do
        case "$lib" in
            kioto) url="https://github.com/mire-lang/Kioto/archive/refs/heads/${KIOTO_VERSION}.tar.gz" ;;
            mire) url="https://github.com/mire-lang/mire-lib/archive/refs/heads/${MIRE_LIB_REF}.tar.gz" ;;
            ilogical) url="https://github.com/mire-lang/ilogical/archive/refs/heads/${ILOGICAL_REF}.tar.gz" ;;
            *) log_warn "No direct source fallback is configured for $lib"; failed=1; continue ;;
        esac
        destination="$OWL_HOME/libs/$lib"
        if [ -f "$destination/owl.toml" ]; then
            continue
        fi
        tmpdir=$(mktemp -d)
        start_spinner "Installing $lib library from source"
        if curl -fsSL "$url" -o "$tmpdir/source.tar.gz" \
            && mkdir -p "$tmpdir/package" \
            && tar xzf "$tmpdir/source.tar.gz" --strip-components=1 --no-same-owner -C "$tmpdir/package" \
            && [ -f "$tmpdir/package/owl.toml" ] \
            && mkdir -p "$destination" \
            && cp -a "$tmpdir/package/." "$destination/"; then
            case "$lib" in
                kioto)
                    [ ! -L "$destination/kioto@3.1.1" ] || rm "$destination/kioto@3.1.1"
                    ;;
                mire)
                    [ ! -L "$destination/mire@2.1.5-beta" ] || rm "$destination/mire@2.1.5-beta"
                    ;;
            esac
            stop_spinner 0 "$lib installed from source"
        else
            stop_spinner 1 "$lib source installation failed"
            failed=1
        fi
        rm -rf "$tmpdir"
    done
    return "$failed"
}

# Function to add to PATH
add_to_path() {
    if [ "$NO_PROFILE" != "1" ]; then
        for rc in "$HOME/.bashrc" "$HOME/.zshrc" "$HOME/.profile"; do
            if [ -f "$rc" ] && ! grep -q "$BIN_DIR" "$rc"; then
                printf "export PATH=\"%s:\$PATH\"\n" "$BIN_DIR" >> "$rc"
                log_info "Added $BIN_DIR to $rc"
                break
            fi
        done
    fi
}

# ============================================================
# MAIN INSTALLATION FLOW
# ============================================================

if [ "$FROM_SOURCE" = "1" ]; then
    printf "%s%s%s\n" "${BOLD}${YELLOW}=== Building from source ===${NC}" "" ""
    printf "\n"
    install_deps "build"
    ensure_llvm_tools /usr/lib/llvm-*/bin /usr/lib64/llvm-*/bin
    install_rust
    
    TMPDIR_SRC=$(mktemp -d)
    cd "$TMPDIR_SRC"
    
    printf "Cloning repositories...\n"
    start_spinner "Cloning Avenys-rust"
    git clone --depth 1 --branch main https://github.com/mire-lang/Avenys-rust avenys
    stop_spinner 0 "Cloned Avenys-rust"
    
    start_spinner "Cloning owl"
    git clone --depth 1 --branch "$OWL_SOURCE_REF" https://github.com/mire-lang/owl owl
    stop_spinner 0 "Cloned owl"
    
    start_spinner "Cloning Kioto"
    git clone --depth 1 --branch "$KIOTO_VERSION" https://github.com/mire-lang/Kioto kioto
    stop_spinner 0 "Cloned Kioto"
    
    start_spinner "Cloning mire-lib"
    git clone --depth 1 --branch "$MIRE_LIB_REF" https://github.com/mire-lang/mire-lib mire
    stop_spinner 0 "Cloned mire-lib"

    start_spinner "Cloning ilogical"
    git clone --depth 1 --branch "$ILOGICAL_REF" https://github.com/mire-lang/ilogical ilogical
    stop_spinner 0 "Cloned ilogical"
    
    if [ -d avenys ]; then
        printf "\n"
        log_info "Building mire compiler..."
        cd avenys
        # The compiler shells out to the LLVM tools at build time; it does not
        # link libLLVM, so no development package or `llvm-config` is required.
        # Accept whatever major version is installed: the IR the compiler emits
        # is the same for LLVM 22 and 23.
        missing_llvm=""
        for tool in opt llc; do
            command -v "$tool" >/dev/null 2>&1 || missing_llvm="$missing_llvm $tool"
        done
        if [ -n "$missing_llvm" ]; then
            log_error "LLVM tools not found:$missing_llvm (install the llvm package, e.g. llvm/llvm-devel)"
            exit 1
        fi
        llvm_version=$(llc --version 2>/dev/null | awk '/LLVM version/ {print $3; exit}')
        log_info "Using LLVM tools${llvm_version:+ $llvm_version} from $(command -v llc)"
        cargo build --release
        if [ -f target/release/mire ]; then
            cp target/release/mire "$BIN_DIR/mire"
            chmod +x "$BIN_DIR/mire"
            mkdir -p "$PREFIX/lib/mire"
            cp -r src/runtime "$PREFIX/lib/mire/" 2>/dev/null || true
            cp -r src/pal "$PREFIX/lib/mire/" 2>/dev/null || true
            log_success "mire compiler built and installed"
        fi
        cd ..
    fi
    
    if [ -d owl ]; then
        printf "\n"
        log_info "Building owl..."
        export PATH="$BIN_DIR:$PATH"
        if command -v mire >/dev/null 2>&1; then
            cd owl
            mkdir -p "$OWL_HOME/libs/kioto" "$OWL_HOME/libs/mire" "$OWL_HOME/libs/ilogical"
            cp -a ../kioto/. "$OWL_HOME/libs/kioto/"
            cp -a ../mire/. "$OWL_HOME/libs/mire/"
            cp -a ../ilogical/. "$OWL_HOME/libs/ilogical/"
            owl_entry=$(sed -n 's/^entry = "\(.*\)"/\1/p' owl.toml | head -1)
            owl_source_version=$(sed -n 's/^version = "\(.*\)"/\1/p' owl.toml | head -1)
            if [ -z "$owl_entry" ] || [ -z "$owl_source_version" ]; then
                log_error "owl source manifest is missing project entry or version"
                exit 1
            fi
            cat > native/mire-config.toml << CFGEOF
[project]
name = "owl"
version = "$owl_source_version"
entry = "$owl_entry"

[build]
profile = "release"
opt-level = 3
artifact = "bin"
runtime = "minimal"

[paths]
bin = "bin"
cache = "bin/.cache"

[cfg]
libs = []
sources = []
link-dirs = []
cflags = []
CFGEOF
            if ! mire build "$owl_entry" --release -O3 --no-analysis-cache \
                --lib-dir "$TMPDIR_SRC" --config native/mire-config.toml; then
                log_error "owl source build failed"
                exit 1
            fi
            owl_binary=""
            for candidate in bin/main bin/release/main; do
                if [ -x "$candidate" ]; then owl_binary="$candidate"; break; fi
            done
            if [ -z "$owl_binary" ]; then
                log_error "owl build completed without producing its executable"
                exit 1
            fi
            cp "$owl_binary" "$BIN_DIR/owl"
            chmod +x "$BIN_DIR/owl"
            fix_binary_rpath "$BIN_DIR/owl" "$PREFIX/lib/mire"
            log_success "owl built and installed"
            cd ..
        else
            log_error "mire compiler is unavailable; cannot build owl"
            exit 1
        fi
    fi
    
    rm -rf "$TMPDIR_SRC"
    
else
    # Download from releases
    install_deps "runtime"
    if [ "$INSTALL_COMPILER" = "1" ] || [ "$MIREUP" = "1" ]; then
        ensure_llvm_tools /usr/lib/llvm-*/bin /usr/lib64/llvm-*/bin
    fi
    
    printf "\n"
    if [ "$INSTALL_COMPILER" = "1" ] || [ "$MIREUP" = "1" ]; then
        install_mire "$MIRE_VERSION"
    fi
    
    if [ "$INSTALL_OWL" = "1" ] || [ "$MIREUP" = "1" ]; then
        install_owl "$OWL_VERSION"
    fi
    
    # Install libraries via owl (preferred) or direct
    if command -v owl >/dev/null 2>&1; then
        install_libraries_via_owl
    else
        # Install libraries directly if owl not available
        requested_libraries=()
        if [ "$INSTALL_KIOTO" = "1" ] || [ "$MIREUP" = "1" ]; then requested_libraries+=(kioto); fi
        if [ "$INSTALL_MIRE" = "1" ] || [ "$MIREUP" = "1" ]; then requested_libraries+=(mire); fi
        if [ "$INSTALL_ILOGICAL" = "1" ] || [ "$MIREUP" = "1" ]; then requested_libraries+=(ilogical); fi
        if [ "$INSTALL_SDL" = "1" ]; then requested_libraries+=(sdl); fi
        if [ "$INSTALL_SQLITE" = "1" ]; then requested_libraries+=(sqlite); fi
        if [ "$INSTALL_WASM" = "1" ]; then requested_libraries+=(wasm); fi
        if [ "${#requested_libraries[@]}" -gt 0 ]; then
            install_libraries_direct "${requested_libraries[@]}"
        fi
    fi
fi

# Add to PATH
add_to_path

# Final summary
printf "\n"
printf "%s%s%s\n" "${BOLD}${BLUE}================================================${NC}" "" ""
printf "%s%s%s\n" "${BOLD}${BLUE}  Installation Complete!${NC}" "" ""
printf "%s%s%s\n" "${BOLD}${BLUE}================================================${NC}" "" ""

if [ -f "$BIN_DIR/owl" ]; then
    OWL_VER=$( ("$BIN_DIR/owl" --version 2>/dev/null || "$BIN_DIR/owl" -V 2>/dev/null) | head -1 || echo "installed")
    log_success "owl: $OWL_VER"
fi
if [ -f "$BIN_DIR/mire" ]; then
    MIRE_VER=$("$BIN_DIR/mire" --version 2>/dev/null | head -1 || echo "installed")
    log_success "mire: $MIRE_VER"
fi

printf "\n"
printf "%s%s%s\n" "${CYAN}Next steps:${NC}" "" ""
printf "  1. Restart your shell or run: export PATH=\$PATH:%s\n" "$BIN_DIR"
printf "  2. Test: mire --version && owl --version\n"
printf "  3. Install libraries: owl install mire kioto ilogical\n"
printf "\n"
if [ "$UPDATING" = "1" ]; then
    log_info "Updated existing installation"
else
    log_info "Fresh installation complete"
fi
printf "\n"
