#!/bin/bash
# The card writer (main.cpp) with a pack of files in it: bash wii/writer/build.sh <pack> <out .dol>
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
pack="$(realpath "$1")" out="$2"
export DEVKITPRO="${DEVKITPRO:-/opt/devkitpro}"
export PATH="${DEVKITPPC:-$DEVKITPRO/devkitPPC}/bin:$DEVKITPRO/tools/bin:$PATH"
wii=(-mcpu=750 -meabi -mhard-float -mrvl -DGEKKO -DHW_RVL -O2)
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
printf '.section .rodata\n.global pack\n.global packEnd\n.balign 32\npack: .incbin "%s"\npackEnd:\n.byte 0\n' "$pack" > "$tmp/pack.s"
powerpc-eabi-gcc "${wii[@]}" -c "$tmp/pack.s" -o "$tmp/pack.o"
powerpc-eabi-g++ "${wii[@]}" -Wall -std=gnu++17 -fno-exceptions -fno-rtti -I"$DEVKITPRO/libogc/include" "$here/main.cpp" "$tmp/pack.o" \
    -L"$DEVKITPRO/libogc/lib/wii" -lfat -lwiiuse -lbte -logc -lm -o "$tmp/writer.elf"
elf2dol "$tmp/writer.elf" "$out"
