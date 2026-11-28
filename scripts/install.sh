#!/usr/bin/env bash
# Builds and installs riff-custom for the current user (no root needed).
#
#   curl -fsSL https://raw.githubusercontent.com/Reddishye/riff-custom/development/scripts/install.sh | bash
#   ./scripts/install.sh               # from a clone
#   ./scripts/install.sh --uninstall   # remove what it installed
#
# Environment:
#   PREFIX        install prefix (default: ~/.local)
#   RIFF_SRC      where to clone the sources (default: ~/.local/src/riff-custom)
#   RIFF_REPO     git URL (default: https://github.com/Reddishye/riff-custom.git)
#   RIFF_BRANCH   branch to build (default: development)
#
# It installs with the same app id as Riff (dev.diegovsky.Riff), so it shares
# Riff's login and settings, and its launcher in ~/.local takes precedence
# over a system or Flatpak Riff.

set -euo pipefail

PREFIX="${PREFIX:-$HOME/.local}"
RIFF_SRC="${RIFF_SRC:-$HOME/.local/src/riff-custom}"
RIFF_REPO="${RIFF_REPO:-https://github.com/Reddishye/riff-custom.git}"
RIFF_BRANCH="${RIFF_BRANCH:-development}"
BUILD_DIR="build"

info() { printf '\033[1;34m==>\033[0m %s\n' "$*"; }
fail() { printf '\033[1;31merror:\033[0m %s\n' "$*" >&2; exit 1; }

# Use the clone this script lives in, if any; otherwise clone or update one.
source_dir() {
    local here
    here="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")" 2>/dev/null && pwd || true)"
    if [[ -n "$here" && -f "$here/../meson.build" && -d "$here/../crates" ]]; then
        (cd "$here/.." && pwd)
        return
    fi
    if [[ -d "$RIFF_SRC/.git" ]]; then
        info "Updating $RIFF_SRC" >&2
        git -C "$RIFF_SRC" fetch --quiet origin "$RIFF_BRANCH"
        git -C "$RIFF_SRC" checkout --quiet "$RIFF_BRANCH"
        git -C "$RIFF_SRC" merge --quiet --ff-only "origin/$RIFF_BRANCH"
    else
        info "Cloning $RIFF_REPO ($RIFF_BRANCH) into $RIFF_SRC" >&2
        mkdir -p "$(dirname "$RIFF_SRC")"
        git clone --quiet --branch "$RIFF_BRANCH" "$RIFF_REPO" "$RIFF_SRC"
    fi
    echo "$RIFF_SRC"
}

check_dependencies() {
    local missing=()
    for tool in git cargo meson ninja blueprint-compiler glib-compile-schemas pkg-config java curl; do
        command -v "$tool" >/dev/null 2>&1 || missing+=("$tool")
    done
    for lib in gtk4 libadwaita-1 alsa libpulse openssl; do
        pkg-config --exists "$lib" 2>/dev/null || missing+=("$lib (development files)")
    done
    if ((${#missing[@]})); then
        printf 'Missing: %s\n\n' "${missing[*]}" >&2
        cat >&2 <<'EOF'
Install them first, for example:
  Arch:    sudo pacman -S --needed git rust meson blueprint-compiler gtk4 libadwaita alsa-lib libpulse openssl jre-openjdk-headless curl
  Fedora:  sudo dnf install git cargo meson blueprint-compiler gtk4-devel libadwaita-devel alsa-lib-devel pulseaudio-libs-devel openssl-devel java-latest-openjdk-headless curl
  Debian/Ubuntu (24.10+): sudo apt install git cargo meson blueprint-compiler libgtk-4-dev libadwaita-1-dev libasound2-dev libpulse-dev libssl-dev default-jre-headless curl
Rust from https://rustup.rs works too, and is often newer than the distribution's.
EOF
        exit 1
    fi
}

install_riff() {
    check_dependencies
    local src
    src="$(source_dir)"
    cd "$src"

    if [[ ! -f generated/spotify-api/Cargo.toml ]]; then
        info "Generating the Spotify API client (downloads openapi-generator)"
        ./scripts/api/generate-spotify-api.sh
    fi

    if [[ -d "$BUILD_DIR" ]]; then
        meson setup --reconfigure "$BUILD_DIR" --prefix="$PREFIX" -Dbuildtype=release -Doffline=false
    else
        meson setup "$BUILD_DIR" --prefix="$PREFIX" -Dbuildtype=release -Doffline=false
    fi
    info "Building (the first build takes a while)"
    meson compile -C "$BUILD_DIR"
    info "Installing into $PREFIX"
    if ! meson install -C "$BUILD_DIR"; then
        # The files are copied before meson's post-install steps run, and
        # those can fail on unrelated files (e.g. an invalid icon already in
        # ~/.local/share/icons). Go on only if this build's binary is in place.
        cmp -s "$BUILD_DIR/src/riff" "$PREFIX/bin/riff" || fail "installation failed"
        printf '\033[1;33mwarning:\033[0m a post-install step failed (see above); Riff itself is installed.\n' >&2
    fi

    # Compiled here too, in case meson's post-install steps stopped early.
    glib-compile-schemas "$PREFIX/share/glib-2.0/schemas"
    command -v update-desktop-database >/dev/null 2>&1 \
        && update-desktop-database -q "$PREFIX/share/applications" || true

    case ":$PATH:" in
        *":$PREFIX/bin:"*) ;;
        *) printf '\nNote: %s/bin is not in your PATH; add it to launch "riff" from a terminal.\n' "$PREFIX" ;;
    esac
    info "Done. Launch Riff from your app launcher, or run: riff"
}

uninstall_riff() {
    local src
    src="$(source_dir)"
    [[ -d "$src/$BUILD_DIR" ]] || fail "no build directory in $src: nothing to uninstall"
    info "Removing the files installed from $src/$BUILD_DIR"
    ninja -C "$src/$BUILD_DIR" uninstall
    glib-compile-schemas "$PREFIX/share/glib-2.0/schemas" 2>/dev/null || true
}

case "${1:-}" in
    --uninstall) uninstall_riff ;;
    "") install_riff ;;
    *) fail "unknown option: $1 (use --uninstall, or no option to install)" ;;
esac
