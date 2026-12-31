#!/usr/bin/env python3
"""Less input lag for Project+ on a real Wii: adds a few small codes to the SD card's RSBE01.GCT.

    python tools/wii/low_lag_card.py <SD card, or its Project+/RSBE01.GCT> [--undo]

The untouched file is kept next to it as RSBE01.GCT.stock; --undo puts it back. For consoles only: online
play already has all of this, and needs its card unchanged.

Brawl's loop on a console: logic, wait for a free picture buffer, copy the PREVIOUS frame's picture, draw this one.
The picture then waits a whole field in the buffer. (Project+'s "Move v-sync call" does not help here: it waits
before the buffer is marked as filled, so on a real video output the picture still leaves a field later.)

  pad    Brawl reads the pads on a timer of its own (59.941 Hz against the video's 59.940), so the read's age slides
         through a whole field about every 17 minutes. Here an alarm 0.8 ms after each retrace does the timer's work:
         just after the field's first controller poll. The polling rate is the game's own (twice a field).
  end    Copies the picture at the end of its own frame, then waits for the field's pads.
  nodone The copy no longer waits for the drawing: it is a command to the GPU, in line behind the drawing.
  start, clear
         The frame buffer is cleared only when the next frame starts to draw (a second copy of the same picture into
         the same buffer): Brawl keeps the last picture on screen during a load by reading it from there.

One finished picture is always waiting, as in the stock loop, so a frame that takes a little longer is hidden the same
way and the lag never changes. Two earlier versions did without it, for one more field less:
  - always: on a real Wii, 3 players on Bowser's Castle slowed down. It also asked the controllers 8 times a field, and
    a B0XX then worked only in its USB adapter mode.
  - only while frames were short enough: the lag then changes during a match.

Measured in Dolphin with the emulated video output (not the immediate one), Project+ 3.2.1's Wii codes: pad read ->
picture 62.4 ms stock (48.6 to 65.3 with the timer), 32.6 here, always. 3 players on Bowser's Castle with Dolphin's CPU
at 45% down to 10%, and 4 players at 45% down to 25%: as many pictures a second as stock at each speed. Dolphin's CPU
and GPU are not timed like a Wii's. After a heavy overload (15% and less) both cards run the game at up to 3 times its
speed until the missed frames are made up: that is Brawl's own loop.

The codes go in RSBE01.GCT, not BOOST.GCT: that one is loaded with the game running, after the timer has started. In
assembly, write the clock read as the 750's own mftb (.long 0x7c0c42e6 | r << 21): clang's is mfspr 268.
"""
import argparse
import shutil
import struct
import sys
from pathlib import Path

CODES = {
    "pad": (
        "0402ba7060000000"
        "c2023cb400000009"
        "93e1000c806dbc20"
        "2c03000041820034"
        "800300002c000000"
        "4082002838a00000"
        "38c0000060c6bdd8"
        "3ce0800260e78b20"
        "3d80801d618c68f8"
        "7d8903a64e800421"
        "6000000000000000"
    ),
    "nodone": (
        "04023afc60000000"
    ),
    "clear": (
        "04023fd0889e0075"
    ),
    "start": (
        "c2023ae400000010"
        "8983007638000001"
        "2c0c000240820008"
        "3800000098030075"
        "2c0c000140820058"
        "89830006280c00f1"
        "4d8200209421fff0"
        "7c0802a690010014"
        "9061000888030007"
        "9001000c99830007"
        "3d808002618c3ecc"
        "7d8903a64e800421"
        "806100088001000c"
        "9803000780010014"
        "7c0803a638210010"
        "4e8000209421fff0"
        "6000000000000000"
    ),
    "end": (
        "c2023c980000000c"
        "806dbbdc38000002"
        "980300763d808002"
        "618c3ae47d8903a6"
        "4e800421806dbbdc"
        "3800000198030076"
        "818dbc202c0c0000"
        "418200287d6c42e6"
        "800c00002c000000"
        "418200187c0c42e6"
        "7c0b00505400843e"
        "2c0000004182ffe4"
        "8001001400000000"
    ),
}
HEADER = bytes.fromhex("00d0c0de00d0c0de")
END = bytes.fromhex("f000000000000000")
OURS = {0x8002BA70, 0x80023CB4, 0x80023AFC, 0x80023FD0, 0x80023AE4, 0x80023C98}  # where the codes go
LIMIT = 0x80580000 - 0x80566528  # the card's gc.txt: codeliststart, codelistend


def build(stock: bytes) -> bytes:
    if stock[:8] != HEADER or stock[-8:] != END:
        raise SystemExit("This is not a Gecko code file (header or end missing).")
    add = b"".join(bytes.fromhex(c) for c in CODES.values())
    for i in range(0, len(stock) - 8, 4):
        w = struct.unpack_from(">I", stock, i)[0]
        if w >> 24 in (0x04, 0xC2) and (0x80000000 | (w & 0xFFFFFF)) in OURS:
            raise SystemExit(f"The file already changes {0x80000000 | (w & 0xFFFFFF):#x}: patched before, or a clash.")
    out = stock[:-8] + add + END
    if len(out) > max(LIMIT, len(stock)):
        raise SystemExit(f"Too large: {len(out)} bytes, {LIMIT} is the most known to load.")
    return out


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("card", type=Path)
    ap.add_argument("--undo", action="store_true", help="put the stock file back")
    a = ap.parse_args()
    gct = a.card if a.card.is_file() else a.card / "Project+" / "RSBE01.GCT"
    keep = gct.with_name(gct.name + ".stock")
    if a.undo:
        if not keep.is_file():
            raise SystemExit(f"No {keep}: nothing to undo.")
        shutil.copyfile(keep, gct)
        keep.unlink()
        print(f"{gct}: stock again")
        return
    if not gct.is_file():
        raise SystemExit(f"No {gct}")
    if (gct.parent / "NETPLAY.GCT").exists():
        raise SystemExit("This is Project+'s Dolphin card (it has NETPLAY.GCT), which must not be used on a Wii.")
    stock = (keep if keep.is_file() else gct).read_bytes()
    out = build(stock)
    if not keep.is_file():
        shutil.copyfile(gct, keep)
    gct.write_bytes(out)
    print(f"{gct}: {len(stock)} -> {len(out)} bytes; {keep.name} is the stock file")


if __name__ == "__main__":
    sys.exit(main())
