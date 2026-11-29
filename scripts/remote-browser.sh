#!/usr/bin/env bash
# Phone panel check without a phone (docs/plans/remote-workspace.md): runs
# Symphony with Preferences > Devices showing a pairing code, opens the link
# in real headless Chrome at iPhone size, pairs, moves the size slider,
# reloads (the saved device reconnects) and screenshots each step.
# Usage: scripts/remote-browser.sh [out-dir]   (default target/remote)
set -euo pipefail
OUT="${1:-target/remote}"
CHROME="${CHROME:-/Applications/Google Chrome.app/Contents/MacOS/Google Chrome}"
mkdir -p "$OUT"
cargo build -q --release -p symphony-app
rm -rf "${TMPDIR:-/tmp/}symphony-shot-state" "${OUT:?}/chrome"
rm -f "${OUT:?}"/*.png "${OUT:?}/app.log" "${OUT:?}/log.txt"
SYMPHONY_SHOT_SIZE=1280x800 SYMPHONY_SHOT_PREFS=Devices SYMPHONY_SHOT_TOOL=Brush \
  SYMPHONY_SHOT_DELAY="${DELAY:-14}" SYMPHONY_SCREENSHOT="$OUT/desktop.png" \
  ./target/release/symphony > "$OUT/app.log" 2>&1 &
APP=$!
for _ in $(seq 1 80); do grep -q "Pairing link" "$OUT/app.log" 2>/dev/null && break; sleep 0.25; done
LINK=$(grep -o "http://[^ ]*" "$OUT/app.log" | head -1)
"$CHROME" --headless=new --remote-debugging-port=9333 --user-data-dir="$OUT/chrome" \
  --no-first-run about:blank > "$OUT/chrome.log" 2>&1 &
CH=$!
node scripts/remote-browser.mjs 9333 "$LINK" "$OUT"
kill "$CH" 2>/dev/null || true
wait "$APP"
rm -rf "${TMPDIR:-/tmp/}symphony-shot-state" "${OUT:?}/chrome"
cat "$OUT/log.txt"
