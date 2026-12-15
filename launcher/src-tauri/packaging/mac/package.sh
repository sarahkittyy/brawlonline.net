#!/usr/bin/env bash
# CI's entry to the Tauri launcher's macOS package (the macos job of .github/workflows/client.yml):
# builds the page, its bridge and the program, then makes the signed app, the DMG, the updater zip
# and latest-mac.yml (package.mjs; README.md says what each step does). <out dir> gets what is
# published and nothing else, as with package-launcher-macos.sh: the DMG, the zip, their blockmaps
# and latest-mac.yml (the app bundle and the page's build stay in launcher/release/build/tauri-mac).
#
#   launcher/src-tauri/packaging/mac/package.sh <out dir> [arm64|x64]
#
# Run after `npm ci`, the rank badges, `npm run stage:plugin` and stamp-version.sh, with the Dolphin
# bundle in launcher/release/dolphin (build-dolphin-macos.sh, signed with the same identity). The
# environment is today's script's: MAC_SIGN_IDENTITY, MAC_SIGN_KEYCHAIN, APPLE_API_KEY_PATH,
# APPLE_API_KEY_ID, APPLE_API_ISSUER, MAC_NOTARY_SUBMIT.
set -euo pipefail
out="${1:?out dir}"
arch="${2:-arm64}"
launcher="$(cd "$(dirname "$0")/../../.." && pwd)"
case "$out" in /*) ;; *) out="$PWD/$out" ;; esac
work="$launcher/release/build/tauri-mac"
cd "$launcher"
rm -rf "$work"
# The program for the oldest macOS the bundle names (LSMinimumSystemVersion); package.mjs sets it
# for its own cargo build too.
export MACOSX_DEPLOYMENT_TARGET=11.0
node src-tauri/packaging/mac/package.mjs --build --out "$work" --arch "$arch"
mkdir -p "$out"
mv "$work"/latest-mac.yml "$work"/*.dmg "$work"/*.zip "$out/"
mv "$work"/*.blockmap "$out/" 2>/dev/null || true
ls -l "$out"
