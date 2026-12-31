#!/bin/bash
# The Wii app: out/boot.dol. Needs devkitPPC with libogc and libfat, and BearSSL 0.6 (docs/wii.md).
#   APP=<number> BEARSSL=<BearSSL's source folder> bash wii/app/build.sh <out folder>
# BENCH=<folder>: an app that has its updates, sign-in and account from the staging server; the folder has bench_server.h
# and roots.c (tools/wii/bench.py). Never a release: its key and its server are not a player's.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
out="$(mkdir -p "$1" && cd "$1" && pwd)"
: "${APP:?the app\'s number}" "${BEARSSL:?the folder of BearSSL}"
export DEVKITPRO="${DEVKITPRO:-/opt/devkitpro}"
export DEVKITPPC="${DEVKITPPC:-$DEVKITPRO/devkitPPC}"
export PATH="$DEVKITPPC/bin:$DEVKITPRO/tools/bin:$PATH"
tls="$repo/dolphin/Externals/mbedtls"
obj="$out/obj"
mkdir -p "$obj"
cd "$here"
roots=roots.c
bench=()
if [ -n "${BENCH:-}" ]; then bench=(-DBENCH -I"$BENCH"); roots="$BENCH/roots.c"; fi
wii=(-mcpu=750 -meabi -mhard-float -mrvl -DGEKKO -DHW_RVL -O2 -ffunction-sections -fdata-sections)
flags=(-I. "${bench[@]}" -I"$BEARSSL/inc" '-DMBEDTLS_CONFIG_FILE="check_config.h"' -Wall "${wii[@]}"
    -I"$DEVKITPRO/libogc/include" -I"$tls/include" -I"$repo/game-code/PPOnline/include")
# The same bytes from every folder: release.py compares builds.
flags+=(-ffile-prefix-map="$repo=.")
if [ ! -f "$obj/libbearssl.a" ]; then
    mkdir -p "$obj/bear"
    find "$BEARSSL/src" -name '*.c' | LC_ALL=C sort |
        xargs -P "$(nproc)" -I{} sh -c 'powerpc-eabi-gcc "$@" -w -I"$0/inc" -I"$0/src" -c {} -o "'"$obj"'/bear/$(basename {} .c).o"' \
        "$BEARSSL" "${wii[@]}" -ffile-prefix-map="$BEARSSL=bearssl"
    powerpc-eabi-ar rcsD "$obj/libbearssl.a" $(find "$obj/bear" -name '*.o' | LC_ALL=C sort)
fi
for f in sha256 platform_util ecdsa ecp ecp_curves bignum constant_time md hmac_drbg; do
    powerpc-eabi-gcc "${flags[@]}" -c "$tls/library/$f.c" -o "$obj/$f.o"
done
powerpc-eabi-gcc "${flags[@]}" -c "$roots" -o "$obj/roots.o"
powerpc-eabi-gcc "${flags[@]}" -std=gnu11 -c gcadapter.c -o "$obj/gcadapter.o"
powerpc-eabi-g++ -DCHECK_BUILD="$APP" "${flags[@]}" -Os -std=gnu++17 -fno-exceptions -fno-rtti main.cpp \
    "$obj/"{sha256,platform_util,ecdsa,ecp,ecp_curves,bignum,constant_time,md,hmac_drbg,roots,gcadapter}.o "$obj/libbearssl.a" \
    -Wl,--gc-sections -L"$DEVKITPRO/libogc/lib/wii" -lwiikeyboard -lfat -lwiiuse -lbte -logc -lm -o "$out/app.elf"
elf2dol "$out/app.elf" "$out/boot.dol"
sha256sum "$out/boot.dol"
