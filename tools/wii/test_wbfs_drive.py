"""Brawl on a USB drive formatted as WBFS (wii/app/wbfs_drive.h): which partition is looked at, and what is found there.
Which one Project+'s loader takes was read from its own log (-debug=1) in Dolphin with a made-up USB drive, 2027-01-02.
python -m pytest tools/wii/test_wbfs_drive.py   Needs g++, on Windows WSL's (BENCH_WSL, as tools/wii/bench.py)."""
import os
import struct
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SOURCE = r'''
#include <stdio.h>
#include "wbfs_drive.h"
int main(int count,char** names) {
    for(int i=1;i<count;++i) {
        FILE* f=fopen(names[i],"rb");
        const unsigned size=strstr(names[i],"4k")?4096:512;
        static unsigned char sector[4096];
        auto read=[&](unsigned at,unsigned char* to) { return !fseek(f,long(at)*size,SEEK_SET) && fread(to,1,size,f)==size; };
        const wbfsdrive::Found r=wbfsdrive::look(read,size,sector);
        printf("%d%d%d%d %u %u\n",r.there,r.us,r.region,r.broken,r.start,r.games);
        fclose(f);
    }
}
'''
PART = 8192         # sectors of a made-up partition; its pieces are 256 KB
PIECE = 18
EACH = (0x100 + 2 * (143432 * 2 >> PIECE - 15) + 511) // 512


def wbfs(games: dict[int, bytes], lost: bool = False) -> bytes:
    """Place in the table -> disc ID. `lost`: the discs' own first sectors are not theirs."""
    b = bytearray(PART * 512)
    b[:12] = struct.pack(">4sIBBxx", b"WBFS", PART, 9, PIECE)
    first = (1 + 21 * EACH) * 512 >> PIECE
    for n, (place, disc) in enumerate(games.items(), first + 1):
        head = disc.ljust(24, b"\0") + b"\x5d\x1c\x9e\xa3"
        b[12 + place] = 1
        at = (1 + place * EACH) * 512
        b[at:at + 28] = head
        b[at + 0x100:at + 0x102] = struct.pack(">H", n)
        if not lost:
            b[n << PIECE:(n << PIECE) + 28] = head
    return bytes(b)


def boot(name: bytes, at: int) -> bytes:
    b = bytearray(512)
    b[at:at + len(name)] = name
    b[510:] = b"\x55\xaa"
    return bytes(b)


def table(*parts: tuple[int, int]) -> bytes:
    """An MBR of (type, first sector)."""
    b = bytearray(512)
    for i, (kind, start) in enumerate(parts):
        struct.pack_into("<4xB3xII", b, 446 + 16 * i, kind, start, PART)
    b[510:] = b"\x55\xaa"
    return bytes(b)


def drive(pieces: dict[int, bytes]) -> bytes:
    b = bytearray(max(at * 512 + len(data) for at, data in pieces.items()) + 512)
    for at, data in pieces.items():
        b[at * 512:at * 512 + len(data)] = data
    return bytes(b)


OTHERS = {0: b"RMCE01", 3: b"SMNE01"}
BRAWL = wbfs({**OTHERS, 20: b"RSBE01"})
NONE = wbfs(OTHERS)
FAT = boot(b"FAT32", 0x52)
TWO = 64 + PART
CASES: dict[str, tuple[bytes, str]] = {
    "whole drive": (BRAWL, "1100 0 3"),
    "one partition": (drive({0: table((12, 64)), 64: BRAWL}), "1100 64 3"),
    "after FAT32": (drive({0: table((12, 64), (12, TWO)), 64: FAT, TWO: BRAWL}), f"1100 {TWO} 3"),
    "after NTFS": (drive({0: table((7, 64), (7, TWO)), 64: boot(b"NTFS    ", 3), TWO: BRAWL}), f"1100 {TWO} 3"),
    "no games": (wbfs({}), "1000 0 0"),
    "no Brawl": (NONE, "1000 0 2"),
    "only the first counts": (drive({0: table((12, 64), (12, TWO)), 64: NONE, TWO: BRAWL}), "1000 64 2"),
    "PAL": (wbfs({**OTHERS, 9: b"RSBP01"}), "1010 0 3"),
    "PAL and US": (wbfs({1: b"RSBP01", 9: b"RSBE01"}), "1110 0 2"),
    "disc not there": (wbfs({9: b"RSBE01"}, lost=True), "1001 0 1"),
    "cut off": (BRAWL[:200 * 512], "1001 0 1"),
    "sectors of 512 on a 4k drive": (BRAWL, "1001 0 0"),
    "extended": (drive({0: table((15, 64)), 64: table((12, 32)), 96: BRAWL}), "1100 96 3"),
    "extended, second": (drive({0: table((15, 64)), 64: table((12, 32), (5, TWO - 64)), 96: FAT, TWO: table((12, 32)), TWO + 32: BRAWL}),
                         f"1100 {TWO + 32} 3"),
    "a table in a circle": (drive({0: table((15, 64)), 64: table((12, 32), (5, 0)), 96: FAT}), "0000 0 0"),
    "GPT": (drive({0: table((0xee, 1)), 1: b"EFI PART" + bytes(64) + struct.pack("<QII", 2, 128, 128), 2: bytes(128) + struct.pack("<32xQQ", 64, TWO),
                   64: BRAWL}), "1100 64 3"),
    "FAT32": (drive({0: table((12, 64)), 64: FAT}), "0000 0 0"),
    "FAT32 without a table": (FAT, "0000 0 0"),
    "nothing": (bytes(1024), "0000 0 0"),
}


def test_drives(tmp_path: Path) -> None:
    (tmp_path / "drive.cpp").write_text(SOURCE)
    for name, (data, _) in CASES.items():
        (tmp_path / f"{name}.img").write_bytes(data)
    build = 'cd "$2"; d=$(mktemp -d); g++ -std=gnu++17 -Wall -Wextra -Werror -fsanitize=address,undefined -I"$1" drive.cpp -o $d/drive'
    build += ' && shift 2 && $d/drive "$@"; r=$?; rm -rf $d; exit $r'
    names = [f"{name}.img" for name in CASES]
    if sys.platform == "win32":
        def unix(p: Path) -> str:
            return "/mnt/" + p.drive[0].lower() + p.as_posix()[2:]
        command = ["wsl", "-d", os.environ.get("BENCH_WSL", "Arch"), "-e", "bash", "-c", build, "-", unix(ROOT / "wii/app"), unix(tmp_path), *names]
    else:
        command = ["bash", "-c", build, "-", str(ROOT / "wii/app"), str(tmp_path), *names]
    run = subprocess.run(command, capture_output=True)
    assert run.returncode == 0, run.stderr.decode(errors="replace")[-3000:]
    assert dict(zip(CASES, run.stdout.decode().splitlines())) == {name: want for name, (_, want) in CASES.items()}
