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
         just after the field's first controller poll. The polling rate is the game's own (twice a field); asking 8
         times a field stopped a B0XX in its console mode.
  end    Copies the picture at the end of its own frame, waits for the retrace, then for the pads.
  start, clear
         The frame buffer is cleared only when the next frame starts to draw (a second copy of the same picture into
         the same buffer): Brawl keeps the last picture on screen during a load by reading it from there.
  logic  Times the frame's logic, for `end`.

A frame then has to be computed and drawn within one field; the stock loop's spare buffer hides one that takes a
little longer. So `end` goes back to the stock loop after two late frames close together (a load does not count), and
returns when 128 frames in a row would have fitted (logic + drawing under 11.9 ms); a short return doubles that, up to
1024.

Measured in Dolphin with the emulated video output (not the immediate one), Project+ 3.2.1's Wii codes: pad read ->
picture 62.4 ms stock (48.6 to 65.3 with the timer), 15.9 here; a press changes the picture in the 6th field and in
the 2nd. 3 players on Bowser's Castle with Dolphin's CPU at 27%: 60 pictures a second like stock, after 3 lost at the
switch. Dolphin's CPU and GPU are not timed like a Wii's. On a real Wii the first version (always low lag, 8 polls a
field) felt faster, but slowed down with 3 players on Bowser's Castle.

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
    "logic": (
        "c20178b000000003"
        "7c7e1b787d8c42e6"
        "7d9c6050558cd1be"
        "b183006200000000"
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
        "c2023c9800000036"
        "9421ffe093e10008"
        "93c1000c48000019"
        "0000000000000000"
        "0000000000000000"
        "000000407fe802a6"
        "83cdbbdc801f0000"
        "2c000000408200fc"
        "816dc42c819f0004"
        "7d8c5850817f0008"
        "2c0c000341810014"
        "2c0c000040810010"
        "396b000448000014"
        "396000002c0b0000"
        "41820008396bffff"
        "917f000838000002"
        "981e00767fc3f378"
        "4800010d38000001"
        "981e0076817f0008"
        "2c0b000740800060"
        "3d80801e618c892c"
        "7d8903a64e800421"
        "818dbc202c0c0000"
        "4182002c814c0030"
        "7d6c42e6800c0030"
        "7c00500040820018"
        "7c0c42e67c0b0050"
        "5400843e2c000000"
        "4182ffe4800dc42c"
        "901f0004817f000c"
        "396b0001917f000c"
        "480000ac38000001"
        "901f0000819f000c"
        "38000000901f0008"
        "901f000c817f0010"
        "2c0c025841800008"
        "396000402c0b0400"
        "4080007c7d6b5a14"
        "917f001048000070"
        "38000000981e0076"
        "a17e000a556b3032"
        "819e00547d6b6214"
        "3d80000b7c0b6040"
        "817f000c396b0001"
        "4180000839600000"
        "917f000c819f0010"
        "7c0b600041800030"
        "38000000901f0000"
        "901f0008901f000c"
        "800dc42c901f0004"
        "480000143d808002"
        "618c3ae47d8903a6"
        "4e80042083e10008"
        "83c1000c38210020"
        "8001001400000000"
    ),
}
HEADER = bytes.fromhex("00d0c0de00d0c0de")
END = bytes.fromhex("f000000000000000")
LIMIT = 0x80580000 - 0x80566528  # the card's gc.txt: codeliststart, codelistend


def build(stock: bytes) -> bytes:
    if stock[:8] != HEADER or stock[-8:] != END:
        raise SystemExit("This is not a Gecko code file (header or end missing).")
    add = b"".join(bytes.fromhex(c) for c in CODES.values())
    ours = {0x8002BA70, 0x80023CB4, 0x800178B0, 0x80023FD0, 0x80023AE4, 0x80023C98}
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
