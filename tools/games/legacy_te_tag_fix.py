"""Legacy TE 2.5's results-screen crash in Other Games rooms: patch its codeset on a card image.

Legacy TE's "[Legacy TE] Code Menu V3.96 [Fracture]" turns each player's name tag into hex text with
sprintf("%X") in 0x18-byte buffers from 0x804E18F8 (one loop per player, 0x805797B0 / 0x80579860 /
0x80579910 / 0x805799C0). Its length limit never works: it compares r24 with 4, but r24 is never
incremented, and the branch meant to count the bytes skips the `li r29, 0` that would end the loop. So
it prints bytes until it meets a zero halfword. An unused player slot (the 4th) has a garbage tag
index (0xFFFF) whose tag entry falls in Brawl's CopyFB heap. In a whole-machine session, EFB copies
stay on the GPU (determinism, docs/design/brawl-mods.md), so that heap keeps its 0xCC fill and the
loop writes "CCCC..." for about 28 KB, over Brawl's object at 0x804E8940. The next call through its
callback (fn_80209AE8 at 0x80209EF4) jumps to 0x43434340: "Unhandled Exception 3" on the results
screen (board card 1432, 2026-12-09).

The fix keeps each loop to at most 10 bytes, which is a whole 5-character tag (UTF-16), so a real
tag's text is the same as before:
  cmpwi r24, 4      -> cmpwi r24, 9
  bgt  (li r29, 0)  -> bgt  (after the loop)
  b    +8           -> addi r24, r24, 1
  li   r29, 0       -> nop

    python tools/games/legacy_te_tag_fix.py <sd.raw> [--check]

The card's LegacyTE/RSBE01.gct is rewritten in place (same size, same clusters). --check only reports
whether the card has the original codeset, the fixed one, or another.
"""

from __future__ import annotations

import argparse
import hashlib
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "sdcard"))
import fat32  # noqa: E402 (tools/sdcard)

GCT_PATH = "/LegacyTE/RSBE01.gct"
ORIGINAL_SHA256 = "09e6eaca678523c3ed2e7a8e58138fc75f17413ad5a977dcd2f50b0b612e7f83"
FIXED_SHA256 = "45e705fbeaac3eec21f11c4838736a2bd4cd7d628b25334fbb79967e38dae519"
# The `cmpwi r24, 4` of each player's loop, as an offset in the .gct (the code list loads at 0x80567000).
SITES = (0x127B0, 0x12860, 0x12910, 0x129C0)
EXPECTED = {0x00: "2c180004", 0x04: "41810034", 0x30: "a7be0001", 0x34: "42940008", 0x38: "3ba00000",
            0x3C: "2c1d0000", 0x40: "4082ffc0"}
REPLACE = {0x00: "2c180009", 0x04: "41810040", 0x34: "3b180001", 0x38: "60000000"}


def fixed(gct: bytes) -> bytes:
    out = bytearray(gct)
    for site in SITES:
        for off, word in EXPECTED.items():
            got = out[site + off:site + off + 4].hex()
            if got != word:
                raise SystemExit(f"unexpected code at .gct+{site + off:#x}: {got}, not {word}")
        for off, word in REPLACE.items():
            out[site + off:site + off + 4] = bytes.fromhex(word)
    return bytes(out)


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("card")
    ap.add_argument("--check", action="store_true")
    args = ap.parse_args()
    img = fat32.open_image(args.card, writable=not args.check)
    entry = img.lookup(GCT_PATH)
    if entry is None or entry.is_dir:
        raise SystemExit(f"no {GCT_PATH} on {args.card}")
    gct = img.read_chain(entry.first_cluster, entry.size)
    digest = hashlib.sha256(gct).hexdigest()
    if digest == FIXED_SHA256:
        print("already fixed")
        return
    if digest != ORIGINAL_SHA256:
        raise SystemExit(f"{GCT_PATH} is not Legacy TE 2.5's ({digest})")
    if args.check:
        print("original codeset (not fixed)")
        return
    new = fixed(gct)
    assert hashlib.sha256(new).hexdigest() == FIXED_SHA256
    cs = img.cluster_size
    for i, cluster in enumerate(img.chain(entry.first_cluster)):
        part = new[i * cs:(i + 1) * cs]
        if part and part != gct[i * cs:(i + 1) * cs]:
            img._write(img.cluster_offset(cluster), part)
    img.f.flush()
    again = fat32.open_image(args.card).read_file(GCT_PATH)
    if hashlib.sha256(again).hexdigest() != FIXED_SHA256:
        raise SystemExit("the card does not read back fixed")
    print("fixed", GCT_PATH)


if __name__ == "__main__":
    main()
