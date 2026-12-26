#!/usr/bin/env python3
"""Less input lag for Project+ on a real Wii: adds three small codes to the SD card's RSBE01.GCT.

    python tools/wii/low_lag_card.py <SD card, or its Project+/RSBE01.GCT> [--mild | --undo]

The untouched file is kept next to it as RSBE01.GCT.stock; --undo puts it back. For consoles only: online
play already has all of this, and needs its card unchanged.

Brawl's loop on a console: logic, wait for a free picture buffer, copy the PREVIOUS frame's picture, draw this one.
The picture then waits a whole field in the buffer. From the pad read to the picture's first field, Project+ 3.2
offline in Dolphin with the emulated video output (not the immediate one), 2 players: 48.6 ms and the pad read's age.

  pad   Brawl reads the pads on a timer of its own (59.941 Hz against the video's 59.940), so the read's age slides
        through a whole field about every 17 minutes. Here the video retrace does the timer's work,
        and the controllers are asked 8 times a field instead of 2 (every ~2 ms instead of ~8).
  wait  Waits for the retrace right after the picture is copied, not before the next copy: a field less.
        (Project+'s "Move v-sync call" is not this: it waits before the buffer is marked as filled, so on a real
        video output the picture still leaves a field later.)
  end   Copies the picture at the end of its own frame, as our frame-end present does: up to a field less.
        The frame buffer is cleared only when the next frame starts to draw (a second copy of the same picture into
        the same buffer): Brawl keeps the last picture on screen during a load by reading it from there.

Pad read -> picture: stock 62.4 ms (48.6 to 65.3 with the timer), --mild (all but `end`) 33, all three 16.4. After a
press the picture changes in the emulated output's 6th, 4th and 3rd field.

The price: the stock loop's spare buffer hides a frame that takes a little over a field; without it the picture rate
drops to 30 there. With 4 players and Dolphin's CPU at 45% every version kept 60; at 30% stock did and neither --mild
nor all three did. Dolphin's CPU and GPU are not timed like a Wii's: NOT TESTED ON A REAL WII (2026-12-26).

They go in RSBE01.GCT, not BOOST.GCT: that one is loaded with the game running, after the timer has started.
"""
import argparse
import shutil
import struct
import sys
from pathlib import Path

CODES = {
    "pad": (
        "0402ba7060000000"
        "c2023cb40000000b"
        "93e1000c3d808047"
        "816c4e9c5560c63e"
        "2c00000240820020"
        "5560f21e500b019e"
        "556b061e616b0800"
        "916c4e9c3d80cd00"
        "916c6430818dbc20"
        "2c0c000041820014"
        "3d808002618c8b20"
        "7d8903a64e800421"
        "6000000000000000"
    ),
    "wait": (
        "c2023c5800000003"
        "3d80801e618c892c"
        "7d8903a64e800421"
        "8001001400000000"
    ),
    "end": (
        "04023fd0889e0075"
        "c2023c9800000006"
        "806dbbdc38000000"
        "980300753d808002"
        "618c3ae47d8903a6"
        "4e800421806dbbdc"
        "3800000198030075"
        "8001001400000000"
        "c2023ae40000000d"
        "898300752c0c0001"
        "4082005889830006"
        "280c00f14d820020"
        "9421fff07c0802a6"
        "9001001490610008"
        "880300079001000c"
        "998300073d808002"
        "618c3ecc7d8903a6"
        "4e80042180610008"
        "8001000c98030007"
        "800100147c0803a6"
        "382100104e800020"
        "9421fff000000000"
    ),
}
HEADER = bytes.fromhex("00d0c0de00d0c0de")
END = bytes.fromhex("f000000000000000")
LIMIT = 102424  # Project+ 3.2's NETPLAY.GCT, the largest set its loader is known to take


def build(stock: bytes, names) -> bytes:
    if stock[:8] != HEADER or stock[-8:] != END:
        raise SystemExit("This is not a Gecko code file (header or end missing).")
    add = b"".join(bytes.fromhex(CODES[n]) for n in names)
    ours = {0x80023CB4, 0x80023C58, 0x80023C98, 0x80023AE4, 0x80023FD0, 0x8002BA70}
    for i in range(0, len(stock) - 8, 4):
        w = struct.unpack_from(">I", stock, i)[0]
        if w >> 24 in (0x04, 0xC2) and (0x80000000 | (w & 0xFFFFFF)) in ours:
            raise SystemExit(f"The file already changes {0x80000000 | (w & 0xFFFFFF):#x}: patched before, or a clash.")
    out = stock[:-8] + add + END
    if len(out) > max(LIMIT, len(stock)):
        raise SystemExit(f"Too large: {len(out)} bytes, {LIMIT} is the most known to load.")
    return out


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("card", type=Path)
    how = ap.add_mutually_exclusive_group()
    how.add_argument("--mild", action="store_true", help="without `end`: about a frame more lag, less work to fit in a field")
    how.add_argument("--undo", action="store_true")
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
    out = build(stock, ("pad", "wait") if a.mild else tuple(CODES))
    if not keep.is_file():
        shutil.copyfile(gct, keep)
    gct.write_bytes(out)
    print(f"{gct}: {len(stock)} -> {len(out)} bytes ({'mild' if a.mild else 'full'}); {keep.name} is the stock file")


if __name__ == "__main__":
    sys.exit(main())
