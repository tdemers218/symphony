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

# Check it holds a Developer ID Application certificate, and read the team.
# macOS's own openssl first: Keychain Access exports with older ciphers
# that newer OpenSSL only reads with -legacy.
OPENSSL=/usr/bin/openssl
[[ -x "$OPENSSL" ]] || OPENSSL=openssl
certs() {
  "$OPENSSL" pkcs12 -in "$P12" -nokeys -passin env:P12_PASSWORD 2>/dev/null \
    || "$OPENSSL" pkcs12 -legacy -in "$P12" -nokeys -passin env:P12_PASSWORD 2>/dev/null
}
SUBJECT="$(certs | "$OPENSSL" x509 -noout -subject -nameopt multiline 2>/dev/null || true)"
if ! grep -q "Developer ID Application" <<<"$SUBJECT"; then
  echo "That .p12 has no Developer ID Application certificate (or the password is wrong)."
  echo "Make one in Xcode → Settings → Accounts → Manage Certificates → + → Developer ID Application."
  exit 1
fi
TEAM="$(sed -n 's/^ *organizationalUnitName *= *//p' <<<"$SUBJECT" | head -1)"
echo "Certificate: $(sed -n 's/^ *commonName *= *//p' <<<"$SUBJECT" | head -1) (team $TEAM)"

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
