#!/bin/bash
# In WSL: the Wii's app and plugin for the test bench (bench.py runs this).
#   bench_build.sh game <repo> <out> <version> <address as a number> <mm port> <site>
#   bench_build.sh app  <repo> <out> <number> <folder with bench_server.h and roots.c>
#   bench_build.sh writer <repo> <out> <pack>       (wii/writer)
#   bench_build.sh player <repo> <out> <key> <release.py>   a player's build of both, as zips (try_card.py)
# out: PPOnline.rel and the .elf files with the functions' names, or boot.dol. The work is in ~/wii-bench, not on the
# Windows drive, where it takes ten times as long. SDK, BEARSSL, TOOLCHAINS: where those are. BENCH_WORK: the start of the
# work folder's name, for sources from somewhere else than usual: make goes by the files' times.
set -euo pipefail
what=$1 repo=$2 out=$3; shift 3
kit=~/wii2586
work=~/wii-bench/${BENCH_WORK:-}$what
if [ "$what" = writer ]; then
    mkdir -p "$out" "$work"
    sed 's/\r$//' "$repo/wii/writer/build.sh" > "$work/build.sh"
    cp "$repo/wii/writer/main.cpp" "$work/"
    DEVKITPRO=${SDK:-$kit/sdk} exec bash "$work/build.sh" "$1" "$out/writer.dol"
fi
if [ "$what" = player ]; then
    mkdir -p "$out" "$work"
    rsync -a --delete --exclude /toolchains "$repo/" "$work/"
    [ -e "$work/toolchains" ] || ln -s "${TOOLCHAINS:-$kit/up/toolchains}" "$work/toolchains"
    cp "$2" "$work/tools/wii/release.py"        # the commit's own may be from before --test
    rm -rf "$work.out"
    cd "$work"
    DEVKITPRO=${SDK:-$kit/sdk} WII_SIGNING_KEY_FILE=$1 MAKEFLAGS=-j8 PYTHONDONTWRITEBYTECODE=1 \
        python3 tools/wii/release.py build --test --bearssl "${BEARSSL:-$kit/BearSSL}" --out "$work.out" > "$out/player.log" 2>&1 ||
        { grep -E ' error: |unresolved|undefined|OVER' "$out/player.log" | head -20; tail -3 "$out/player.log"; exit 1; }
    tail -1 "$out/player.log"
    cp "$work.out"/*.zip "$out/"
    exit
fi
mkdir -p "$out" "$work"/{dolphin/Externals,launcher/src/renderer/components,core,game-code/PPOnline}
unix() { find "$@" -name '*.sh' -exec sed -i 's/\r$//' {} +; }
if [ "$what" = game ]; then
    # By contents, and dated now: make goes by the files' times, and a file edited before the last build, but built from
    # another folder then (an older commit's), counted as built already. The rollback module stayed an old one that way.
    copy="rsync -a --checksum --no-times"
    $copy --delete --exclude build --exclude '*.rel' --exclude '*.elf' --exclude '*.map' --exclude '*.o' "$repo"/{game-code,tools} "$work/"
    $copy "$repo"/dolphin/Externals/{enet,xxhash} "$work/dolphin/Externals/"
    $copy "$repo/core/include" "$work/core/"
    cd "$work"
    unix game-code tools
    [ -e toolchains ] || ln -s "${TOOLCHAINS:-$kit/up/toolchains}" toolchains
    export WII_NATIVE=1 WII_PLAYER=1 WII_STAGING=0 MAKEFLAGS=-j8 WII_VERSION=$1 WII_BENCH=$2 WII_BENCH_MM=$3 WII_BENCH_SITE=$4
    # Only what changed is built again, as long as these are the same.
    if [ "$(cat .settings 2>/dev/null)" != "$*" ]; then rm -rf game-code/PPOnline*/build; echo "$*" > .settings; fi
    rm -f game-code/PPOnline*/*.rel
    (cd game-code && bash build.sh) > "$out/game.log" 2>&1 || { grep -E ' error: |unresolved|undefined|OVER' "$out/game.log" | head -20; tail -3 "$out/game.log"; exit 1; }
    grep -E '^PPOnline.rel: asks' "$out/game.log"
    cp game-code/PPOnline/PPOnline.rel game-code/PPOnline/PPOnlineMain.elf game-code/PPOnline{Rollback,Rooms,Chat}/*.elf "$out/"
else
    rsync -a --delete "$repo/wii/" "$work/wii/"
    rsync -a "$repo/dolphin/Externals/mbedtls" "$work/dolphin/Externals/"
    rsync -a --delete "$repo/game-code/PPOnline/include" "$work/game-code/PPOnline/"
    unix "$work/wii"
    DEVKITPRO=${SDK:-$kit/sdk} BEARSSL=${BEARSSL:-$kit/BearSSL} APP=$1 BENCH=$2 bash "$work/wii/app/build.sh" "$work/out" > "$out/app.log" 2>&1 ||
        { grep -E 'error|undefined' "$out/app.log" | head -20; tail -3 "$out/app.log"; exit 1; }
    cp "$work/out/boot.dol" "$work/out/app.elf" "$out/"
fi
