#!/bin/zsh
# Build Copycat and install it to /Applications.
#
# Builds are signed with the "Copycat Self-Signed" certificate from your
# login Keychain (see README, "Signing"). macOS ties Accessibility and
# Screen Recording to that certificate, so a new build keeps them.
set -euo pipefail

IDENTITY="Copycat Self-Signed"
cd "${0:A:h}/../src-tauri"

# Sign with the certificate when it is in the Keychain (make one with
# scripts/make-signing-cert.sh); otherwise ad hoc, which works but loses
# Accessibility and Screen Recording on every rebuild.
if security find-identity -p codesigning 2>/dev/null | grep -q "\"$IDENTITY\""; then
  export APPLE_SIGNING_IDENTITY="$IDENTITY"
else
  echo "No \"$IDENTITY\" certificate: signing ad hoc. See README, Signing."
fi

cargo tauri build
pkill -x copycat 2>/dev/null || true

rm -rf /Applications/Copycat.app
cp -R target/release/bundle/macos/Copycat.app /Applications/
codesign --verify --deep --strict /Applications/Copycat.app
open /Applications/Copycat.app

echo "Copycat installed. Press ⇧⌘V; the first paste asks for Accessibility once."
