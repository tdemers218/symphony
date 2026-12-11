#!/usr/bin/env bash
# Store the Mac signing and notarization secrets for the release workflow
# (docs/RELEASING.md). Run it yourself; it asks for everything and keeps
# nothing: values go straight to `gh secret set`.
set -euo pipefail
REPO="${REPO:-tdemers218/symphony}"
command -v gh >/dev/null || { echo "Needs the GitHub CLI (gh), signed in."; exit 1; }
[[ -t 0 ]] || { echo "This asks questions: run it in the Terminal app, not through another tool."; exit 1; }

read -r -p "Path to the exported Developer ID .p12: " P12
P12="${P12/#\~/$HOME}"
[[ -f "$P12" ]] || { echo "No file at $P12"; exit 1; }
read -r -s -p "Its export password: " P12_PASSWORD; echo
export P12_PASSWORD

# Read the certificates out of the .p12: macOS's own LibreSSL first, then
# any Homebrew OpenSSL, plain and with -legacy (older Keychain exports).
PEM=""
for O in /usr/bin/openssl /opt/homebrew/opt/openssl/bin/openssl /usr/local/opt/openssl/bin/openssl; do
  [[ -x "$O" ]] || continue
  PEM="$("$O" pkcs12 -in "$P12" -nokeys -passin env:P12_PASSWORD 2>/dev/null || true)"
  [[ "$PEM" == *"BEGIN CERTIFICATE"* ]] && break
  PEM="$("$O" pkcs12 -legacy -in "$P12" -nokeys -passin env:P12_PASSWORD 2>/dev/null || true)"
  [[ "$PEM" == *"BEGIN CERTIFICATE"* ]] && break
  PEM=""
done
if [[ -z "$PEM" ]]; then
  echo "Couldn't open that .p12, so the password is probably wrong."
  echo "Export it again from Keychain Access and type the same password both times."
  exit 1
fi
# Every certificate in it, by name: a .p12 can hold several.
NAMES="$(/usr/bin/openssl crl2pkcs7 -nocrl -certfile /dev/stdin <<<"$PEM" \
  | /usr/bin/openssl pkcs7 -print_certs -noout 2>/dev/null \
  | sed -nE 's/^subject=.*CN ?= ?([^,/]+).*/\1/p')"
NAME="$(grep -m1 '^Developer ID Application: ' <<<"$NAMES" || true)"
if [[ -z "$NAME" ]]; then
  echo "That .p12 opens, but it holds:"
  sed 's/^/  /' <<<"$NAMES"
  echo "It needs \"Developer ID Application: …\". In Keychain Access → login → My Certificates,"
  echo "right-click that one (only that one) → Export, and run this again with the new file."
  exit 1
fi
TEAM="$(sed -nE 's/.*\(([A-Z0-9]{10})\)$/\1/p' <<<"$NAME")"
[[ -n "$TEAM" ]] || { echo "Couldn't read the team ID from \"$NAME\"."; exit 1; }
echo "Certificate: $NAME (team $TEAM)"

read -r -p "Apple ID email: " APPLE_ID
read -r -s -p "App-specific password (account.apple.com → App-Specific Passwords): " APP_PASSWORD; echo

echo "Checking the notarization login with Apple…"
if ! xcrun notarytool history --apple-id "$APPLE_ID" --team-id "$TEAM" \
      --password "$APP_PASSWORD" > /dev/null; then
  echo "Apple refused that login. Check the email and make a new app-specific password."
  exit 1
fi

base64 < "$P12" | gh secret set MACOS_CERTIFICATE --repo "$REPO"
printf '%s' "$P12_PASSWORD" | gh secret set MACOS_CERTIFICATE_PASSWORD --repo "$REPO"
printf '%s' "$APPLE_ID" | gh secret set APPLE_ID --repo "$REPO"
printf '%s' "$TEAM" | gh secret set APPLE_TEAM_ID --repo "$REPO"
printf '%s' "$APP_PASSWORD" | gh secret set APPLE_APP_PASSWORD --repo "$REPO"
echo "Done. The next release tag is signed and notarized."
