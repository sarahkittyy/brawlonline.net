#!/bin/sh
# Build the plugin (one file for every build of the game) (and optionally upstream Brawlback-Online + sy_core) with the toolchain
# installed by tools/gamecode/setup_toolchain.py into ../toolchains.
# PPOnline.rel is packed: the loader (PPOnlineLoader, what sy_core loads into P+'s Syringe heap)
# followed by the plugin (PPOnline/PPOnlineMain.rel, REL id 20560), which the loader links into
# its own pool in IOS-reserved MEM2 (PPOnlineLoader pluginHeap; docs/design/plugin-every-build.md).
#   ./build.sh            the plugin only (PPOnline.rel)
#   ./build.sh all        a clean build of everything, also the upstream Brawlback-Online.rel +
#                         sy_core.rel
set -e
cd "$(dirname "$0")"
TC="$(cd .. && pwd)/toolchains"
LLVMDIR="$(ls -d "$TC"/kuribo-llvm-* | head -1)"
E2R="$(ls "$TC"/elf2rel-*/elf2rel* | head -1)"
case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) LLVMDIR="$(cygpath -m "$LLVMDIR")"; E2R="$(cygpath -m "$E2R")";; esac
EXE=""; [ "$OS" = "Windows_NT" ] && EXE=".exe"
export TOPDIR="$(pwd)" LIB="$(pwd)/lib" SYRIINGE="$(pwd)/lib/Syriinge" TOOLS="$(pwd)/tools"
MK="make CC=$LLVMDIR/bin/clang$EXE CXX=$LLVMDIR/bin/clang$EXE LD=$LLVMDIR/bin/ld.lld$EXE ELF2REL=$E2R"
if [ "$1" = "all" ]; then
  mkdir -p sd-card/vBrawl/pf/plugins sd-card/vBrawl/pf/module
  make LLVMDIR="$LLVMDIR" ELF2REL="$E2R" clean >/dev/null
  make LLVMDIR="$LLVMDIR" ELF2REL="$E2R"
fi
# The plugin: one for every build (PPOnline/include/variant.h; until 2026-12-06 three, one per kind of
# build). What it may take of its pool in IOS-reserved MEM2 (PPOnlineLoader, below the 56 MiB MEM2 BAT
# end 0x93800000): 1 MiB on most builds, 0x9C800 = 641 KB on REX after the Network heap the loader
# makes there, so REX's room is the budget; Brawl's Network heap stays free for costume
# decompression (bug #75).
BUDGET=600000
if [ "$1" = "all" ]; then
  $MK -s -C PPOnline clean
  $MK -s -C PPOnlineLoader clean
fi
$MK -C PPOnlineLoader
PY="${PYTHON:-$(command -v python || command -v python3)}"   # Debian/Ubuntu only have python3
over=0
# The rank badges the Ranked CSS draws (bug #884): not in git, so made here from the launcher's
# copies, which fetch_badges.sh fetches (transparent placeholders without its token; in CI a missing
# token fails it).
bash ../tools/rank-badges/fetch_badges.sh
"$PY" ../tools/gamecode/rank_badge_art.py
$MK -C PPOnline
"$PY" ../tools/gamecode/reltool.py pack PPOnlineLoader/PPOnlineLoader.rel PPOnline/PPOnlineMain.rel PPOnline/PPOnline.rel
# Fail on references to symbols that are neither defined nor in the symbol maps (elf2rel only
# warns and leaves them 0: a call goes to address 0, or loops), and on relative branches out of
# the plugin (it runs from MEM2, out of their range). The ELFs name the symbol and its user.
"$PY" ../tools/gamecode/reltool.py check PPOnline/PPOnline.rel   --elf loader=PPOnlineLoader/PPOnlineLoader.elf --elf main=PPOnline/PPOnlineMain.elf
# What gfModule::create asks of the pool for it (REL header: fixSize + .bss + 0xCC), the units the
# pool and the Network heap are measured in (llvm-size's text+data+bss is ~10 KB less, and our
# Windows toolchain has no llvm-size).
size=$("$PY" ../tools/gamecode/plugin_asks.py --plugin-asks PPOnline/PPOnline.rel)
if [ "$size" -gt "$BUDGET" ]; then
  echo "PPOnline.rel: asks $size bytes, $((size - BUDGET)) OVER its budget of $BUDGET (build.sh)" >&2
  over=1
else
  echo "PPOnline.rel: asks $size bytes, $((BUDGET - size)) under its budget of $BUDGET"
fi
ls -l PPOnline/PPOnline.rel
[ "$over" = 0 ]
