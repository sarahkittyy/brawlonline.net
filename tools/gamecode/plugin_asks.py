"""What each part of a packed PPOnline.rel asks gfModule::create for, and of which heap.

gfModule::create (0x800264D8) allocates fixSize (REL header +0x48) + .bss (+0x20) + 0xCC in one
block. The loader part goes to P+'s Syringe heap; the plugin part to the heap PPOnlineLoader picks
(Brawl's Network heap on main; the IOS-reserved PPOnline pool since PR #59's loader).

    python tools/gamecode/plugin_asks.py game-code/PPOnline/PPOnline*.rel
    python tools/gamecode/plugin_asks.py --plugin-asks game-code/PPOnline/PPOnline.rel   # the number alone
"""
import struct
import sys

TRAILER = 0x50504F4C  # "PPOL"


def asks(rel: bytes) -> tuple[int, int, int, int]:
    mid, = struct.unpack(">I", rel[0:4])
    bss, = struct.unpack(">I", rel[0x20:0x24])
    fix, = struct.unpack(">I", rel[0x48:0x4C])
    return mid, fix, bss, fix + bss + 0xCC


def plugin_asks(path: str) -> int:
    """The plugin part's asks (the second REL of a packed file, else the file's own)."""
    b = open(path, "rb").read()
    magic, off, size, _ = struct.unpack(">IIII", b[-16:])
    return asks(b[off:off + size] if magic == TRAILER else b)[3]


def main(paths: list[str]) -> None:
    if paths and paths[0] == "--plugin-asks":
        for p in paths[1:]:
            print(plugin_asks(p))
        return
    for p in paths:
        b = open(p, "rb").read()
        magic, off, size, ver = struct.unpack(">IIII", b[-16:])
        parts = [("loader", b[:off]), ("plugin", b[off:off + size])] if magic == TRAILER else [("rel", b)]
        line = [p]
        for name, rel in parts:
            mid, fix, bss, total = asks(rel)
            line.append(f"{name} id {mid}: fix {fix} + bss {bss} -> asks {total}")
        print("  ".join(line))


if __name__ == "__main__":
    main(sys.argv[1:])
