#!/usr/bin/env bash
# Sign a Mac app bundle or executable (ENGINEERING E13.3).
# Usage: scripts/macos-sign.sh <path> [entitlements.plist]
#
# With MACOS_SIGN_IDENTITY set (a "Developer ID Application: …" identity in
# the keychain, as the release workflow sets up), signs for distribution:
# hardened runtime and a secure timestamp, as notarization requires.
# Without it (forks, local builds), signs ad hoc, as before: Apple-chip Macs
# need a signature to run anything, and testers trust it once in Privacy &
# Security.
set -euo pipefail
TARGET="$1"
ENTITLEMENTS="${2:-}"
if [[ -n "${MACOS_SIGN_IDENTITY:-}" ]]; then
  ARGS=(--force --options runtime --timestamp --sign "$MACOS_SIGN_IDENTITY")
  [[ -n "$ENTITLEMENTS" ]] && ARGS+=(--entitlements "$ENTITLEMENTS")
  [[ -d "$TARGET" ]] && ARGS+=(--deep)
  codesign "${ARGS[@]}" "$TARGET"
else
  echo "No MACOS_SIGN_IDENTITY: signing ad hoc."
  codesign --force --deep --sign - "$TARGET"
fi
codesign --verify --deep --strict "$TARGET"
