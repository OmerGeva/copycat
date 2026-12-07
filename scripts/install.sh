#!/bin/zsh
# Build Copycat and install it to /Applications.
#
# Each local build is signed ad hoc, so macOS sees it as a new app and the
# old Accessibility switch silently stops applying. This resets that entry,
# so the first paste asks again and the grant matches the installed build.
set -euo pipefail

BUNDLE_ID="io.github.omergeva.copycat"
cd "${0:A:h}/../src-tauri"

cargo tauri build
pkill -x copycat 2>/dev/null || true

rm -rf /Applications/Copycat.app
cp -R target/release/bundle/macos/Copycat.app /Applications/
codesign --force --deep --sign - --identifier "$BUNDLE_ID" /Applications/Copycat.app

tccutil reset Accessibility "$BUNDLE_ID" >/dev/null 2>&1 || true
open /Applications/Copycat.app

echo "Copycat installed. Press ⇧⌘V; the first paste asks for Accessibility once."
