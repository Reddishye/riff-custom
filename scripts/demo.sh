#!/usr/bin/env bash
# Runs a debug build of Riff on an invented catalog, for screenshots: no
# account (the saved login is never restored), no network, settings kept in
# memory and caches in a throwaway directory.
#
#   just init && just compile   # once: a debug build in BUILD/
#   ./scripts/demo.sh

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
binary="${RIFF_BIN:-$root/BUILD/src/riff}"
[[ -x "$binary" ]] || { echo "No debug build at $binary (run: just init && just compile)" >&2; exit 1; }

scratch="$(mktemp -d)"
trap 'rm -rf "$scratch"' EXIT

RIFF_DEMO=1 \
GSETTINGS_BACKEND=memory \
XDG_CACHE_HOME="$scratch/cache" \
    "$binary" "$@"
