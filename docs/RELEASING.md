# Releasing

Push a tag: `v0.2.0` (stable) or `v0.2.0-preview.1` (preview, for
testers). `.github/workflows/release.yml` builds every OS, packages with
`scripts/package.sh`, writes `SHA256SUMS` and publishes a GitHub Release,
which the launcher reads. Check that CI on `main` is green first: local
checks only cover the Mac.

Release notes for artists go in `docs/release-notes/<version>.md`.

## Mac signing and notarization

Releases stay on GitHub; nothing goes through the App Store. With five
repository secrets, every release's Mac launcher and app are signed with
Developer ID, notarized by Apple, and the launcher has its ticket stapled,
so it opens with no warning. **Set them up before the next public
release:** until they exist, the release workflow stops on the Mac builds
rather than publish unsigned ones. (`scripts/package.sh` still signs ad hoc
without them, for local builds.)

| Secret | What |
| --- | --- |
| `MACOS_CERTIFICATE` | The **Developer ID Application** certificate and its private key, exported as `.p12`, base64 |
| `MACOS_CERTIFICATE_PASSWORD` | The password chosen when exporting it |
| `APPLE_ID` | The Apple account's email |
| `APPLE_TEAM_ID` | The team's 10-character ID |
| `APPLE_APP_PASSWORD` | An app-specific password for notarization |

### Once

1. **Make the certificate.** Xcode → Settings → Accounts → the team →
   **Manage Certificates…** → **+** → **Developer ID Application**. Only
   the team's Account Holder can make one. (An "Apple Distribution"
   certificate is for the App Store and won't do.)
2. **Export it.** Keychain Access → My Certificates → right-click
   "Developer ID Application: …" → **Export** → `.p12`, with a password.
3. **App-specific password.** account.apple.com → Sign-In and Security
   → App-Specific Passwords → **+** ("Symphony notarization").
4. **Store the secrets.** Run `scripts/setup-mac-signing.sh`. It asks for
   the `.p12`, its password, the Apple ID and the app-specific password,
   checks them with Apple, and saves all five secrets with `gh`. Nothing is
   written to disk or printed.

The next tag is signed. Then update the Mac part of
docs/manual/install.md (no warning any more) in the same release.

### What's signed how

- `scripts/macos-sign.sh`: Developer ID, hardened runtime, timestamp; ad
  hoc when `MACOS_SIGN_IDENTITY` isn't set.
- `scripts/macos-notarize.sh`: `notarytool submit --wait`, then
  `stapler staple` for bundles; does nothing without the Apple secrets.
- The app (`symphony`, a bare executable the launcher installs) uses
  `packaging/macos/symphony.entitlements`: `disable-library-validation`
  only, so movie export can load Cisco's OpenH264 library. Without it,
  the hardened runtime refuses that library ("different Team IDs"):
  checked on 2026-11-29 by running the MP4 export test signed both ways.
- The launcher needs no entitlements.

A certificate expires after five years, and an app-specific password
stops working if the Apple account password changes; run the setup script
again then.
