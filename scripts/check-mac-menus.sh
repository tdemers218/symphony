#!/bin/bash
# Exercise the actual AppKit target/action route on a Mac with a GUI session.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ "$(uname -s)" != Darwin ]]; then
    echo "This check requires macOS." >&2
    exit 1
fi
cargo build -q -p symphony-app
binary="${CARGO_TARGET_DIR:-target}/debug/symphony"
review="$(mktemp -d)"
trap 'rm -rf "$review"' EXIT
TMPDIR="$review" SYMPHONY_SHOT_EMPTY=1 SYMPHONY_SHOT_NATIVE_SETTINGS=1 \
    SYMPHONY_SHOT_SIZE=960x600 SYMPHONY_SCREENSHOT="$review/Settings.png" \
    "$binary" 2>&1 | tee "$review/results"
grep -q 'Native View > Show toggled Camera effects and updated its checkmark' "$review/results"
grep -q 'Native Settings opened, editor commands disabled' "$review/results"
test -s "$review/Settings.png"

# Run a separate native window with real viewport close and pointer events.
TMPDIR="$review" SYMPHONY_SHOT_EMPTY=1 SYMPHONY_SHOT_PREFS=1 SYMPHONY_SHOT_DETACHED=check \
    SYMPHONY_SHOT_SIZE=960x600 SYMPHONY_SCREENSHOT="$review/Workspace.png" \
    "$binary" 2>&1 | tee "$review/window-results"
grep -q 'Preferences closed and reopened independently' "$review/window-results"
grep -q 'Canvas stroke, undo and redo passed with Preferences open' "$review/window-results"
test -s "$review/Workspace.png"
