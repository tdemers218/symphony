#!/usr/bin/env bash
# Have Apple notarize a signed Mac bundle or executable, then staple the
# ticket to bundles so they open offline without a warning.
# Usage: scripts/macos-notarize.sh <path>
#
# Needs APPLE_ID, APPLE_TEAM_ID and APPLE_APP_PASSWORD (an app-specific
# password from account.apple.com). Without them it does nothing, so
# ad-hoc builds still package.
set -euo pipefail
TARGET="$1"
if [[ -z "${APPLE_ID:-}" || -z "${APPLE_TEAM_ID:-}" || -z "${APPLE_APP_PASSWORD:-}" \
      || -z "${MACOS_SIGN_IDENTITY:-}" ]]; then
  echo "Not notarizing $(basename "$TARGET"): no Apple credentials."
  exit 0
fi
ZIP="$(mktemp -d)/notarize.zip"
ditto -c -k --keepParent "$TARGET" "$ZIP"
xcrun notarytool submit "$ZIP" \
  --apple-id "$APPLE_ID" --team-id "$APPLE_TEAM_ID" --password "$APPLE_APP_PASSWORD" \
  --wait --timeout 30m
# A bare executable can't hold a ticket; Gatekeeper looks it up online.
if [[ -d "$TARGET" ]]; then
  xcrun stapler staple "$TARGET"
  xcrun stapler validate "$TARGET"
fi
