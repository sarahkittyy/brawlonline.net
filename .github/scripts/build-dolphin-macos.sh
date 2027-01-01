#!/usr/bin/env bash
# Builds our Dolphin on macOS (Apple silicon: the Namespace runner in CI, or a Mac) and stages it
# for the launcher package (extraResources "dolphin").
#
#   .github/scripts/build-dolphin-macos.sh <version> <out dir> [arm64|x86_64]
#
# <out dir> gets the bundle the launcher copies into <userData>/netplay on first start:
#   Dolphin.app (Contents/MacOS/Dolphin and dolphin-tool, Qt frameworks and plugins deployed by
#   macdeployqt, Sys in Contents/Resources), COPYING, Licenses/, dolphin.json (manifest). Signed
#   with Dolphin's entitlements: with the Developer ID identity in $MAC_SIGN_IDENTITY (a name or
#   SHA-1 hash, its keychain in the search list) when it is set, ad-hoc otherwise. Notarized as part
#   of the launcher app (package-launcher-macos.sh), which carries this bundle.
#
# Needs Xcode's command line tools, CMake, Ninja, ccache, Node (dolphin-manifest.sh) and Qt for
# macOS in $QT_DIR (default $CI_CACHE/qt/<QT_VERSION>/macos; installed with aqtinstall when
# missing). The build tree and ccache live in $CI_CACHE (default ~/ci-cache).
set -euo pipefail
version="${1:?version}"
out="${2:?out dir}"
arch="${3:-arm64}"
repo="$(cd "$(dirname "$0")/../.." && pwd)"
src="$repo/dolphin"
cache="${CI_CACHE:-$HOME/ci-cache}"
build="$cache/dolphin-build-macos-$arch"
jobs="${JOBS:-$(sysctl -n hw.ncpu)}"
# Qt 6.6 is the last Qt whose frameworks run on macOS 11 (Big Sur); 6.7 and later need macOS 12.
# Our Dolphin built with 6.8.3 died at load on an M1 on 11.7 (bug report #497: QtCore "built for
# Mac OS X 12.0" imports kIOMainPortDefault). Dolphin itself supports 11.0.
qt_version="${QT_VERSION:-6.6.3}"
qt_dir="${QT_DIR:-$cache/qt/$qt_version/macos}"
min_macos=11.0

export CCACHE_DIR="${CCACHE_DIR:-$cache/ccache}"
export CCACHE_BASEDIR="$repo"
export CCACHE_NOHASHDIR=1
export CCACHE_COMPRESS=1
export CCACHE_MAXSIZE="${CCACHE_MAXSIZE:-2G}"
mkdir -p "$CCACHE_DIR"

if [ ! -d "$qt_dir/lib/QtCore.framework" ]; then
  python3 -m venv "$cache/aqt-venv"
  "$cache/aqt-venv/bin/pip" install -q "aqtinstall==3.3.0"
  "$cache/aqt-venv/bin/aqt" install-qt mac desktop "$qt_version" clang_64 -O "$cache/qt"
fi

# Same submodules as the Linux build; Externals/Qt and FFmpeg-bin are Windows-only binaries.
(
  cd "$repo"
  git -c submodule."dolphin/Externals/Qt".update=none \
      -c submodule."dolphin/Externals/FFmpeg-bin".update=none \
      submodule update --init --recursive --depth 1 --jobs 4 -- dolphin
)

# Vulkan (MoltenVK) is off for now: Metal and OpenGL remain. Dolphin's own code signing is off
# because the bundle is changed below; it is signed once at the end.
# Qt's FindWrapOpenGL.cmake (6.6.3, 6.8.3) links "-framework AGL" unless find_library finds it, and the
# macOS 26 SDK (Xcode 26) has no AGL: WrapOpenGL_AGL names OpenGL.framework (linked anyway)
# instead, so find_library is skipped.
# Libraries come from Externals, as in Dolphin's own BuildMacOSUniversalBinary.py: with the default
# (AUTO) CMake found Homebrew's (ccache pulls in zstd, lz4, xxhash, fmt), linked by absolute path
# and built for the runner's macOS. macdeployqt copied them for Dolphin only, so dolphin-tool
# failed to start on every Mac (bug #34) and the copies needed macOS 26. iconv, bzip2 and curl
# are macOS's own.
sdk="$(xcrun --sdk macosx --show-sdk-path)"
configure=(
  -DWrapOpenGL_AGL="$sdk/System/Library/Frameworks/OpenGL.framework"
  -DCMAKE_BUILD_TYPE=Release
  -DCMAKE_OSX_ARCHITECTURES="$arch" -DCMAKE_OSX_DEPLOYMENT_TARGET="$min_macos"
  -DCMAKE_C_COMPILER_LAUNCHER=ccache -DCMAKE_CXX_COMPILER_LAUNCHER=ccache
  -DCMAKE_OBJC_COMPILER_LAUNCHER=ccache -DCMAKE_OBJCXX_COMPILER_LAUNCHER=ccache
  -DCMAKE_PREFIX_PATH="$qt_dir"
  -DUSE_SYSTEM_LIBS=OFF -DUSE_SYSTEM_ICONV=ON -DUSE_SYSTEM_BZIP2=ON -DUSE_SYSTEM_CURL=ON
  -DENABLE_VULKAN=OFF -DMACOS_CODE_SIGNING=OFF -DPOSTPROCESS_BUNDLE=OFF
  -DENABLE_AUTOUPDATE=OFF -DENABLE_ANALYTICS=OFF -DUSE_DISCORD_PRESENCE=OFF
  -DENABLE_LLVM=OFF -DENABLE_TESTS=OFF -DENABLE_NOGUI=OFF
  -DDISTRIBUTOR=brawlonline.net
)
# A build tree configured for another source folder or with other options starts over: CMake
# keeps a library's earlier choice in its cache. The cache volume once handed a job a tree from
# before USE_SYSTEM_LIBS=OFF (7d1a5980), whose LibLZMA was Homebrew's: Dolphin's CMake refuses
# the switch to Externals ("The selection for LibLZMA changed from 'System' to 'Bundled'"), and
# its pkg-config libraries (fmt, xxhash) still read as found on the system.
stamp="$build/brawl-configure.txt"
if [ -f "$build/CMakeCache.txt" ] && { ! grep -qx "CMAKE_HOME_DIRECTORY:INTERNAL=$src" "$build/CMakeCache.txt" ||
    ! printf '%s\n' "${configure[@]}" | cmp -s - "$stamp"; }; then
  echo "Configuring a new build tree (other source folder or options)"
  rm -rf "$build"
fi
cmake -S "$src" -B "$build" -G Ninja "${configure[@]}" \
  >"$build.configure.log" 2>&1 || { tail -n 60 "$build.configure.log"; exit 1; }
printf '%s\n' "${configure[@]}" >"$stamp"

ccache -z >/dev/null
cmake --build "$build" --parallel "$jobs" --target project-plus-dolphin dolphin-tool
ccache -s -v   # verbose: shows why calls are uncacheable

# ---- Bundle -------------------------------------------------------------------------------
# The launcher runs <netplay>/Dolphin.app/Contents/MacOS/Dolphin and looks for dolphin-tool next
# to it (launcher/src-tauri/crates/dolphin_install/src/paths.rs, crates/dolphin_base/src/dolphin_tool.rs).
rm -rf "$out"
mkdir -p "$out"
app="$out/Dolphin.app"
cp -R "$build/Binaries/DolphinQt.app" "$app"
mv "$app/Contents/MacOS/DolphinQt" "$app/Contents/MacOS/Dolphin"
/usr/libexec/PlistBuddy -c "Set :CFBundleExecutable Dolphin" "$app/Contents/Info.plist"
cp "$build/Binaries/dolphin-tool" "$app/Contents/MacOS/dolphin-tool"
# Dolphin's CMake copies the cocoa and style plugins next to the executable; macdeployqt deploys
# every plugin and framework into PlugIns/Frameworks and writes qt.conf, so drop those copies.
rm -rf "$app/Contents/MacOS/platforms" "$app/Contents/MacOS/styles"
"$qt_dir/bin/macdeployqt" "$app" -verbose=1

# ---- Check -------------------------------------------------------------------------------
# Every executable and library in the bundle loads only the system's libraries or the bundle's
# own, searches no folder outside the bundle, and runs on $min_macos.
bad=0
while IFS= read -r f; do
  file -b "$f" | grep -q '^Mach-O' || continue
  rel="${f#"$app/"}"
  while IFS= read -r lib; do
    case "$lib" in
      /System/*|/usr/lib/*|@executable_path/*|@loader_path/*|@rpath/*) ;;
      *) echo "::error::$rel loads $lib"; bad=1 ;;
    esac
  done < <(otool -l "$f" | awk '$1 == "cmd" { c = $2 }
      c ~ /^LC_(LOAD|LOAD_WEAK|REEXPORT|LAZY_LOAD|LOAD_UPWARD)_DYLIB$/ && $1 == "name" { print $2 }')
  while IFS= read -r rpath; do
    case "$rpath" in
      @executable_path/*|@loader_path/*) ;;
      *) echo "::error::$rel searches $rpath"; bad=1 ;;
    esac
  done < <(otool -l "$f" | awk '$1 == "cmd" { c = $2 } c == "LC_RPATH" && $1 == "path" { print $2 }')
  while IFS= read -r minos; do
    if awk -v v="$minos" -v m="$min_macos" 'BEGIN { split(v, a, "."); split(m, b, ".");
        exit !(a[1] > b[1] || (a[1] == b[1] && a[2] + 0 > b[2] + 0)) }'; then
      echo "::error::$rel needs macOS $minos (the bundle supports $min_macos)"; bad=1
    fi
  done < <(otool -l "$f" | awk '$1 == "cmd" { c = $2 }
      (c == "LC_BUILD_VERSION" && $1 == "minos") || (c == "LC_VERSION_MIN_MACOSX" && $1 == "version") { print $2 }')
done < <(find "$app" -type f)
# A weak import from libSystem is a function newer than $min_macos, picked up by a library's
# configure check from a newer SDK: it is null on older macOS. libusb's pipe2 (macOS 27) from
# Sarah's Mac crashed Dolphin at start on macOS 26 (bug report #366). futimens (macOS 10.13) is
# weak in mGBA but on every macOS we support. _availability_version_check is compiler-rt's for
# @available / __builtin_available checks (there are some below macOS 12): when it is missing it
# reads SystemVersion.plist instead. _dispatch_once_f, weak from Namespace's Xcode, has been in
# libSystem since macOS 10.6 (EmissaryRecomp's release-macos.sh allows it too).
for exe in "$app/Contents/MacOS/"*; do
  while IFS= read -r sym; do
    # The Intel build can weakly import dispatch_once_f despite its macOS 10.6 availability.
    # See Apple libdispatch dispatch/once.h: https://github.com/apple-oss-distributions/libdispatch/blob/main/dispatch/once.h
    # Keep the existing check unchanged on arm64 and still reject every other unexpected symbol.
    if [ "$arch" = x86_64 ] && [ "$sym" = _dispatch_once_f ]; then
      continue
    fi
    echo "::error::${exe#"$app/"} weakly imports $sym from libSystem: it is newer than macOS $min_macos"
    bad=1
  done < <(nm -m "$exe" | awk '/\(undefined\) weak external/ && /\(from libSystem\)/ { print $(NF - 2) }' |
      grep -vxE '_futimens|__availability_version_check|_dispatch_once_f')
done
[ "$bad" = 0 ] || exit 1

# ---- Sign -------------------------------------------------------------------------------
# Apple silicon refuses unsigned code. Dolphin's own script signs the dylibs and frameworks, then
# the bundle (hardened runtime, Dolphin's entitlements); dolphin-tool, a second executable in
# Contents/MacOS, is signed first by hand. A Developer ID signature also gets a secure timestamp,
# which notarization requires. No docs ship (dolphin-manifest.sh deletes them too, but after
# signing that would break the seal).
find "$app" -type f \( -iname '*.md' -o -iname '*.markdown' \) -print -delete
identity="${MAC_SIGN_IDENTITY:--}"
if [ "$identity" = "-" ]; then
  codesign --force --sign - "$app/Contents/MacOS/dolphin-tool"
  "$src/Tools/mac-codesign.sh" -e "$src/Source/Core/DolphinQt/DolphinEmu.entitlements" - "$app"
else
  # The identity's keychain must be in the search list (mac-codesign.sh has no --keychain).
  codesign --force --sign "$identity" --timestamp --options runtime \
    "$app/Contents/MacOS/dolphin-tool"
  "$src/Tools/mac-codesign.sh" -t -e "$src/Source/Core/DolphinQt/DolphinEmu.entitlements" "$identity" "$app"
fi
codesign --verify --deep --strict "$app"
codesign -dvv "$app" 2>&1 | grep -E '^(Authority|TeamIdentifier|Timestamp|CodeDirectory)' || true

cp "$src/COPYING" "$out/"
cp -R "$src/LICENSES" "$out/Licenses"
"$repo/.github/scripts/dolphin-manifest.sh" "$out" "$version" "Dolphin.app/Contents/MacOS/Dolphin"
file "$app/Contents/MacOS/Dolphin" "$app/Contents/MacOS/dolphin-tool"
du -sh "$out"
