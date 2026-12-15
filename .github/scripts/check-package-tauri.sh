#!/usr/bin/env bash
# Checks the Tauri launcher's package before it is published, as check-package.sh checks the Electron
# one: LICENSE and NOTICE (GPL), the bundled Dolphin (its license, and its version the launcher's),
# the game plugin, the page and its bridge, app-update.yml; no docs (.md), source maps, game files or
# Brawl save template or staging-env.json anywhere; nothing of Electron's (app.asar, Chromium's files, the sidecar).
#
#   .github/scripts/check-package-tauri.sh <tree> [<program, relative to the tree>]
#
# <tree> is whatever holds the package's files: Windows' win-unpacked folder, an AppImage's
# extracted squashfs-root, the macOS zip's unpacked folder (Brawl Online.app inside). The resources
# folder is found in it: the folder whose dolphin/dolphin.json is nearest the top. With VERSION set
# (CI's stamped version), dolphin.json must name it: the launcher refuses a bundled Dolphin of
# another release (bundled_dolphin.rs).
set -euo pipefail
dir="${1:?tree}"
program="${2:-}"
fail=0
# In GitHub Actions the errors also become annotations, which anyone can read (step logs need a
# signed-in user).
err() {
  echo "check-package-tauri: $*" >&2
  if [ -n "${GITHUB_ACTIONS:-}" ]; then echo "::error title=check-package-tauri::$(echo "$*" | head -n 1)"; fi
  fail=1
}

manifest="$(find "$dir" -maxdepth 8 -type f -path '*/dolphin/dolphin.json' | awk '{ print length($0) "\t" $0 }' | sort -n | head -n 1 | cut -f2-)"
[ -n "$manifest" ] || { err "no dolphin/dolphin.json under $dir: no bundled Dolphin"; exit 1; }
res="$(dirname "$(dirname "$manifest")")"
echo "resources: $res"

[ -z "$program" ] || [ -f "$dir/$program" ] || err "missing the program $program"
for f in LICENSE NOTICE plugins/PPOnline.rel plugins/PPOnline.json dolphin/dolphin.json app-update.yml \
  dist/renderer/index.html dist/renderer/i18n/en.json dist/tauri/bridge.js assets/icon.png; do
  [ -e "$res/$f" ] || err "missing resources/$f"
done
[ -e "$res/dolphin/COPYING" ] || err "missing the Dolphin license (resources/dolphin/COPYING)"
if [ -f "$res/app-update.yml" ]; then
  grep -q '^provider: generic' "$res/app-update.yml" && grep -q '^url: https://brawlonline.net/updates/launcher' "$res/app-update.yml" ||
    err "app-update.yml is not the generic feed https://brawlonline.net/updates/launcher:"$'\n'"$(cat "$res/app-update.yml")"
fi

dolphin_version="$(sed -n 's/^ *"version": *"\([^"]*\)".*/\1/p' "$manifest" | head -n 1)"
echo "dolphin: $dolphin_version ($manifest)"
if [ -n "${VERSION:-}" ] && [ "$dolphin_version" != "$VERSION" ]; then
  err "the bundled Dolphin is $dolphin_version, not $VERSION: the launcher would refuse it"
fi

# Electron's own files: the Tauri package carries none of them.
electron=$(find "$dir" \( -name app.asar -o -name app.asar.unpacked -o -name resources.pak -o -name icudtl.dat \
  -o -name v8_context_snapshot.bin -o -name snapshot_blob.bin -o -name 'Electron Framework.framework' \
  -o -name chrome_100_percent.pak -o -name LICENSES.chromium.html \) -print | head -n 20)
[ -z "$electron" ] || err "Electron's files in the package:"$'\n'"$electron"
[ ! -e "$res/dist/main" ] || err "the Electron main process (resources/dist/main) is in the package"
[ ! -e "$res/sidecar" ] && [ ! -e "$res/dist/sidecar" ] || err "the Node sidecar is in the package"
# A staging or test build's environment (tools/staging; packaging/mac --staging-env): the launcher
# would take its servers from it.
staging=$(find "$dir" -type f -iname 'staging-env.json' | head -n 20)
[ -z "$staging" ] || err "a staging environment in the package:"$'\n'"$staging"

docs=$(find "$dir" -type f \( -iname '*.md' -o -iname '*.markdown' \) | head -n 20)
[ -z "$docs" ] || err "docs in the package:"$'\n'"$docs"
maps=$(find "$res/dist" -type f -name '*.map' | head -n 20)
[ -z "$maps" ] || err "source maps in the package:"$'\n'"$maps"

# Game and P+ data must never ship (the launcher downloads P+ from P+'s release at setup).
game=$(find "$dir" -type f \( -iname '*.iso' -o -iname '*.raw' -o -iname '*.dol' -o -iname '*.rvz' \
  -o -iname '*.wbfs' -o -iname '*.pac' -o -iname '*.brres' -o -iname '*.brstm' \) | head -n 20)
[ -z "$game" ] || err "game files in the package:"$'\n'"$game"
[ ! -e "$res/dolphin/Sys/NetplaySave" ] && [ ! -e "$res/dolphin/usr/bin/Sys/NetplaySave" ] &&
  [ ! -e "$res/dolphin/Dolphin.app/Contents/Resources/Sys/NetplaySave" ] ||
  err "the Brawl save template (Sys/NetplaySave) is in the package"

echo "resources: $(ls "$res" | tr '\n' ' ')"
echo "page: $(find "$res/dist/renderer" -type f | wc -l) files"
[ "$fail" -eq 0 ] && echo "check-package-tauri: ok"
exit "$fail"
