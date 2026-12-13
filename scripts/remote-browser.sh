#!/usr/bin/env bash
# Phone panel check without a phone (docs/plans/remote-workspace.md): runs
# Symphony with Preferences > Devices showing a pairing code, opens the page
# in real headless Chrome at iPhone size, pairs by typing the code, uses every
# panel (tool size, brushes, colours, playback, search, drawing), reloads (the
# saved device reconnects) and screenshots each panel. Exits non-zero if a
# check fails.
# Usage: scripts/remote-browser.sh [out-dir]   (default target/remote)
set -euo pipefail
STATUS=0
OUT="${1:-target/remote}"
CHROME="${CHROME:-/Applications/Google Chrome.app/Contents/MacOS/Google Chrome}"
mkdir -p "$OUT"
cargo build -q --release -p symphony-app
rm -rf "${TMPDIR:-/tmp/}symphony-shot-state" "${OUT:?}/chrome"
rm -f "${OUT:?}"/*.png "${OUT:?}/app.log" "${OUT:?}/log.txt"
SYMPHONY_SHOT_SIZE=1280x800 SYMPHONY_SHOT_PREFS=Devices SYMPHONY_SHOT_TOOL=Brush \
  SYMPHONY_SHOT_QR="$OUT/qr.png" \
  SYMPHONY_SHOT_DELAY="${DELAY:-25}" SYMPHONY_SCREENSHOT="$OUT/desktop.png" \
  ./target/release/symphony > "$OUT/app.log" 2>&1 &
APP=$!
for _ in $(seq 1 80); do grep -q "Pairing digits" "$OUT/app.log" 2>/dev/null && break; sleep 0.25; done
LINK=$(grep -o "http://[^ ]*" "$OUT/app.log" | head -1)
DIGITS=$(sed -n 's/^Pairing digits: //p' "$OUT/app.log" | head -1)
# A phone finds this computer's name (name.local) at its network address;
# Chrome on this computer would find loopback, which a page on the network
# may not reach. Map it the way a phone sees it.
HOST_IP=$(echo "$LINK" | sed -E 's#http://([^:/]+).*#\1#')
NAME=$(scutil --get LocalHostName 2>/dev/null | tr '[:upper:]' '[:lower:]').local
"$CHROME" --headless=new --remote-debugging-port=9333 --user-data-dir="$OUT/chrome" \
  --host-resolver-rules="MAP $NAME $HOST_IP" \
  --no-first-run about:blank > "$OUT/chrome.log" 2>&1 &
CH=$!
node scripts/remote-browser.mjs 9333 "$LINK" "$OUT" "$DIGITS" || STATUS=$?
kill "$CH" 2>/dev/null || true
wait "$APP"
rm -rf "${TMPDIR:-/tmp/}symphony-shot-state" "${OUT:?}/chrome"
cat "$OUT/log.txt"
exit "$STATUS"
