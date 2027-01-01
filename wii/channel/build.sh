#!/bin/bash
# The Wii Menu channel: channel.wad, which the app carries (wii/app/channel.h). Only needed when something in this folder
# or the opening's pictures change; then raise VERSION in build.py. Needs devkitPPC with libogc and libfat, and openssl.
set -euo pipefail
cd "$(dirname "$0")"
export DEVKITPRO="${DEVKITPRO:-/opt/devkitpro}"
export PATH="$DEVKITPRO/devkitPPC/bin:$DEVKITPRO/tools/bin:$PATH"
out="${1:-build}"
mkdir -p "$out"
# TRACE=1: lines in Dolphin's log.
powerpc-eabi-gcc -O2 -Wall ${TRACE:+-DTRACE} -mcpu=750 -meabi -mhard-float -mrvl -DGEKKO -DHW_RVL -ffunction-sections -fdata-sections \
    -ffile-prefix-map="$PWD=." -I"$DEVKITPRO/libogc/include" forwarder.c stub.S \
    -Wl,--gc-sections -Wl,--section-start,.stub=0x80003400 -L"$DEVKITPRO/libogc/lib/wii" -lfat -logc -lm -o "$out/forwarder.elf"
elf2dol "$out/forwarder.elf" "$out/forwarder.dol"
python3 build.py "$out/forwarder.dol" "$out/channel.wad"
