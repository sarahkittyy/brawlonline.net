#!/usr/bin/env bash
# Builds our Dolphin for Linux and stages it for the launcher package (extraResources "dolphin").
#
#   .github/scripts/build-dolphin-linux.sh <version> <out dir>
#
# <out dir> gets the bundle the launcher copies into <userData>/netplay on first start:
#   usr/bin/project-plus-dolphin, usr/bin/dolphin-tool, usr/bin/Sys/, usr/lib/ (bundled libraries,
#   linuxdeploy + its Qt plugin), COPYING, Licenses/, dolphin.json (manifest).
#
# Incremental: the build tree and ccache live in $CI_CACHE (default ~/ci-cache), outside the
# checkout. Low priority (nice 19, idle IO) and $JOBS jobs (default 3).
# Needs Dolphin's Linux build dependencies (see docs/ci.md) and stamp-version.sh run first.
set -euo pipefail
version="${1:?version}"
out="${2:?out dir}"
repo="$(cd "$(dirname "$0")/../.." && pwd)"
src="$repo/dolphin"
cache="${CI_CACHE:-$HOME/ci-cache}"
build="$cache/dolphin-build-linux"
tools="$cache/tools"
jobs="${JOBS:-3}"

export CCACHE_DIR="$cache/ccache"
export CCACHE_BASEDIR="$repo"
export CCACHE_NOHASHDIR=1
export CCACHE_COMPRESS=1
export CCACHE_MAXSIZE="${CCACHE_MAXSIZE:-3G}"
mkdir -p "$CCACHE_DIR" "$tools"

# Submodules Dolphin needs on Linux. Externals/Qt and Externals/FFmpeg-bin are Windows-only
# prebuilt binaries (hundreds of MB): skipped.
(
  cd "$repo"
  git -c submodule."dolphin/Externals/Qt".update=none \
      -c submodule."dolphin/Externals/FFmpeg-bin".update=none \
      submodule update --init --recursive --depth 1 --jobs 4 -- dolphin
)

# Rebuild the tree from scratch if it was configured for another source folder.
if [ -f "$build/CMakeCache.txt" ] && ! grep -qx "CMAKE_HOME_DIRECTORY:INTERNAL=$src" "$build/CMakeCache.txt"; then
  rm -rf "$build"
fi
extra=()
if [ "$(cmake --version | sed -n 's/^cmake version \([0-9]*\).*/\1/p')" -ge 4 ]; then
  extra+=(-DCMAKE_POLICY_VERSION_MINIMUM=3.5)
fi
# Configured on every run (cheap when nothing changed): ScmRevGen reads the new tag at configure
# time. The link rule wraps the libraries in --start-group/--end-group: core and uicommon refer
# to each other (NetPlayIndex), which GNU ld's single pass cannot resolve for dolphin-tool.
nice -n 19 cmake -S "$src" -B "$build" -G Ninja \
  -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_C_COMPILER_LAUNCHER=ccache -DCMAKE_CXX_COMPILER_LAUNCHER=ccache \
  -DCMAKE_DISABLE_PRECOMPILE_HEADERS=ON \
  "-DCMAKE_CXX_LINK_EXECUTABLE=<CMAKE_CXX_COMPILER> <FLAGS> <CMAKE_CXX_LINK_FLAGS> <LINK_FLAGS> <OBJECTS> -o <TARGET> -Wl,--start-group <LINK_LIBRARIES> -Wl,--end-group" \
  -DENABLE_AUTOUPDATE=OFF -DENABLE_ANALYTICS=OFF -DUSE_DISCORD_PRESENCE=OFF \
  -DENABLE_LLVM=OFF -DENABLE_TESTS=OFF -DENABLE_NOGUI=OFF \
  -DDISTRIBUTOR=brawlonline.net \
  "${extra[@]}" >"$build.configure.log" 2>&1 || { tail -n 40 "$build.configure.log"; exit 1; }

ccache -z >/dev/null
# GCC recurses deeply on <format>-heavy files (its garbage collector marks recursively); a
# small stack limit crashes it with an "internal compiler error" in ggc_set_mark.
echo "stack limit: $(ulimit -s) (hard $(ulimit -H -s)); memory: $(free -g | awk '/Mem/{print $2" GB, "$7" GB available"}')"
ulimit -s unlimited 2>/dev/null || ulimit -s "$(ulimit -H -s)" 2>/dev/null || true
echo "stack limit: $(ulimit -s)"
# (-k 0: a file that does not compile doesn't stop the others, so one run names every error.)
build_dolphin() { nice -n 19 ionice -c 3 cmake --build "$build" --parallel "$1" --target project-plus-dolphin dolphin-tool -- -k 0; }
# A compiler crash under parallel load (seen on an unstable build machine) shouldn't fail the
# whole job: the build is incremental, so it is resumed a few times with fewer jobs
# (DOLPHIN_BUILD_TRIES in all; `staging.py linux test` tries once).
tries="${DOLPHIN_BUILD_TRIES:-6}"
attempt=1
until build_dolphin "$jobs"; do
  attempt=$((attempt + 1))
  [ "$attempt" -le "$tries" ] || { echo "Dolphin build failed $tries time(s)" >&2; exit 1; }
  jobs=$(( jobs > 4 ? jobs * 2 / 3 : jobs ))
  echo "::warning::Dolphin build failed; retry $attempt with $jobs jobs"
done
ccache -s -v   # verbose: shows why calls are uncacheable

# ---- AppDir (linuxdeploy bundles the shared libraries and Qt plugins) ----------------------
# The tools for the machine's own CPU (x86_64, or aarch64 for the arm64 build): they bundle the
# libraries of the system they run on.
LD_TAG=1-alpha-20251107-1
LDQT_TAG=1-alpha-20250213-1
ld_arch="$(uname -m)"
case "$ld_arch" in
  x86_64)
    LD_SHA=c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d
    LDQT_SHA=15106be885c1c48a021198e7e1e9a48ce9d02a86dd0a1848f00bdbf3c1c92724 ;;
  aarch64)
    LD_SHA=620095110d693282b8ebeb244a95b5e911cf8f65f76c88b4b47d16ae6346fcff
    LDQT_SHA=bf1c24aff6d749b5cf423afad6f15abd4440f81dec1aab95706b25f6667cdcf1 ;;
  *) echo "no linuxdeploy for $ld_arch" >&2; exit 1 ;;
esac
fetch() { # url sha256 dest
  if [ ! -f "$3" ] || ! echo "$2  $3" | sha256sum -c --status; then
    curl -fsSL --retry 3 -o "$3.part" "$1"
    echo "$2  $3.part" | sha256sum -c --status || { echo "sha256 mismatch for $1" >&2; rm -f "$3.part"; exit 1; }
    mv "$3.part" "$3"
  fi
  chmod +x "$3"
}
fetch "https://github.com/linuxdeploy/linuxdeploy/releases/download/$LD_TAG/linuxdeploy-$ld_arch.AppImage" \
  "$LD_SHA" "$tools/linuxdeploy-$ld_arch.AppImage"
fetch "https://github.com/linuxdeploy/linuxdeploy-plugin-qt/releases/download/$LDQT_TAG/linuxdeploy-plugin-qt-$ld_arch.AppImage" \
  "$LDQT_SHA" "$tools/linuxdeploy-plugin-qt-$ld_arch.AppImage"

appdir="$(mktemp -d "${RUNNER_TEMP:-/tmp}/dolphin-appdir.XXXXXX")/AppDir"
mkdir -p "$appdir/usr/bin" "$appdir/usr/share/applications" "$appdir/usr/share/icons/hicolor/256x256/apps"
install -m 0755 "$build/Binaries/project-plus-dolphin" "$build/Binaries/dolphin-tool" "$appdir/usr/bin/"
cp -r "$src/Data/Sys" "$appdir/usr/bin/Sys"
cp "$src/Data/project-plus-dolphin.desktop" "$appdir/usr/share/applications/"
cp "$src/Data/project-plus-dolphin.png" "$appdir/usr/share/icons/hicolor/256x256/apps/"
(
  export APPIMAGE_EXTRACT_AND_RUN=1 QMAKE="$(command -v qmake6)"
  export PATH="$tools:$PATH"
  cd "$(dirname "$appdir")"
  nice -n 19 "$tools/linuxdeploy-$ld_arch.AppImage" --appdir "$appdir" \
    --executable "$appdir/usr/bin/project-plus-dolphin" \
    --executable "$appdir/usr/bin/dolphin-tool" \
    --desktop-file "$appdir/usr/share/applications/project-plus-dolphin.desktop" \
    --icon-file "$appdir/usr/share/icons/hicolor/256x256/apps/project-plus-dolphin.png" \
    --plugin qt >"$(dirname "$appdir")/linuxdeploy.log" 2>&1 ||
    { tail -n 50 "$(dirname "$appdir")/linuxdeploy.log"; exit 1; }
)

rm -rf "$out"
mkdir -p "$out"
cp -a "$appdir/usr" "$out/usr"
rm -rf "$out/usr/share/applications" "$out/usr/share/icons" "$out/usr/share/doc" "$out/usr/share/metainfo"
cp "$src/COPYING" "$out/COPYING"
cp -r "$src/LICENSES" "$out/Licenses"
rm -rf "$(dirname "$appdir")"

"$repo/.github/scripts/dolphin-manifest.sh" "$out" "$version" usr/bin/project-plus-dolphin
# The version string Dolphin reports ("Project+ Dolphin v<version>") comes from the generated
# revision header (GCC may store the literal as immediates, so the binary is not searched).
grep -q "^#define SCM_DESC_STR \"v$version\"" "$build/Source/Core/Common/scmrev.h" ||
  { echo "the build does not report v$version:" >&2; grep SCM_ "$build/Source/Core/Common/scmrev.h" >&2; exit 1; }
