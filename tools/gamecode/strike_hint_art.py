#!/usr/bin/env python3
"""Writes game-code/PPOnline/include/strike_hint_art.h: the "(X) STRIKE" line of Project+'s stage select
legend, for the plugin to draw on a stage select that strikes as P+'s does but has no legend
(game-code/PPOnline/source/sss_strike_hint.cpp; vBrawl V4).

    python tools/gamecode/strike_hint_art.py PPLUS_CARD.raw [--folder Project+]

P+ v3.2's stage select shows "(X) STRIKE  (Y) MUSIC  (Z) HAZARD" in its top right corner from two
textures of menu2/sc_selmap.pac (the brres of MenSelmapBack): CornerButtons (IA8 150x50: the X, Y
and Z buttons) and CornerInfo (I4 245x53: each word with its icon under it). Three pieces are cut
out (the X button, the strike icon and the word) and written as GX textures, each padded to its
format's tiles: the icon and the word as they are (I4), the button as C4, 16 of its shades in a
palette (928 bytes for IA8's 3,328, hardly to be told apart).
"""
from __future__ import annotations

import argparse
import random
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "sdcard"))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import fat32  # noqa: E402
from brawlarc import parse_arc  # noqa: E402

OUT = ROOT / "game-code" / "PPOnline" / "include" / "strike_hint_art.h"
IA8, I4, C4 = 3, 0, 8
# (name, texture, format written, x, y, w, h): the pieces, in texels of P+ v3.2's textures
PIECES = [
    ("BUTTON", "CornerButtons", C4, 2, 0, 32, 50),   # the X button
    ("MARK", "CornerInfo", I4, 5, 23, 31, 30),        # the strike icon (under the word in P+'s)
    ("WORD", "CornerInfo", I4, 0, 0, 68, 23),         # STRIKE
]
TILE = {IA8: (4, 4), I4: (8, 8), C4: (8, 8)}


def cstr(b: bytes, o: int) -> str:
    return b[o:b.index(b"\0", o)].decode("latin1")


def group(b: bytes, off: int):
    n = struct.unpack_from(">I", b, off + 4)[0]
    for i in range(1, n + 1):
        e = off + 8 + 16 * i
        no, do = struct.unpack_from(">ii", b, e + 8)
        yield cstr(b, off + no), off + do


def textures(b: bytes) -> dict:
    root = struct.unpack_from(">H", b, 0xC)[0]
    for folder, fo in group(b, root + 8):
        if folder == "Textures(NW4R)":
            return dict(group(b, fo))
    return {}


def decode(b: bytes, at: int) -> tuple[int, int, int, list[list[tuple[int, int]]]]:
    """(width, height, format, rows of (intensity, alpha))."""
    w, h, fmt = struct.unpack_from(">HHI", b, at + 0x1C)
    d = at + struct.unpack_from(">i", b, at + 0x10)[0]
    tw, th = TILE[fmt]
    px = [[(0, 0)] * w for _ in range(h)]
    for by in range(0, h, th):
        for bx in range(0, w, tw):
            for y in range(th):
                for x in range(tw):
                    if fmt == IA8:
                        v = (b[d + 1], b[d])
                        d += 2
                    else:
                        n = b[d + (y * tw + x) // 2]
                        i = (n >> 4 if x % 2 == 0 else n & 15) * 17
                        v = (i, 255)
                    if bx + x < w and by + y < h:
                        px[by + y][bx + x] = v
            if fmt == I4:
                d += 32
    return w, h, fmt, px


def shown(p) -> tuple[float, int]:
    """What a texel puts on the screen: its light, and how much it covers."""
    return p[0] * p[1] / 255, p[1]


def nearest(p, palette: list) -> tuple[float, int]:
    """(squared error, index) of the palette's entry closest to `p`."""
    i, a = shown(p)
    return min(((shown(c)[0] - i) ** 2 + (shown(c)[1] - a) ** 2, k) for k, c in enumerate(palette))


def sixteen(texels: list) -> list[tuple[int, int]]:
    """16 (intensity, alpha) for these texels, clear first (k-means; the same every time)."""
    best = None
    for seed in range(6):
        palette = [(0, 0), *random.Random(seed).sample(sorted(set(texels) - {(0, 0)}), 15)]
        for _ in range(40):
            groups: list[list] = [[] for _ in palette]
            for p in texels:
                groups[nearest(p, palette)[1]].append(p)
            means = [(0, 0)]
            for old, g in zip(palette[1:], groups[1:]):
                cover = sum(a for _, a in g)
                means.append((round(sum(i * a for i, a in g) / cover), round(cover / len(g))) if cover else old)
            if means == palette:
                break
            palette = means
        error = sum(nearest(p, palette)[0] for p in texels)
        if best is None or error < best[0]:
            best = (error, palette)
    return best[1]


def encode(px, fmt: int, x0: int, y0: int, w: int, h: int) -> tuple[int, int, bytes, list]:
    """(the texture's width, height, its texels, its palette: C4's)."""
    tw, th = TILE[fmt]
    W, H = -(-w // tw) * tw, -(-h // th) * th
    get = lambda x, y: px[y0 + y][x0 + x] if x < w and y < h else (0, 0)
    palette = sixteen([get(x, y) for y in range(h) for x in range(w)]) if fmt == C4 else []
    value = lambda x, y: nearest(get(x, y), palette)[1] if palette else get(x, y)[0] >> 4
    out = bytearray()
    for by in range(0, H, th):
        for bx in range(0, W, tw):
            for y in range(th):
                for x in range(0, tw, 2):
                    out.append(value(bx + x, by + y) << 4 | value(bx + x + 1, by + y))
    return W, H, bytes(out), palette


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("card", type=Path, help="Project+ v3.2's SD card (sd.raw)")
    ap.add_argument("--folder", default="Project+")
    args = ap.parse_args()
    with open(args.card, "rb") as f:
        pac = fat32.Fat32(f).read_file(f"/{args.folder}/pf/menu2/sc_selmap.pac")
    brres = next(d for _, _, _, _, d in parse_arc(pac) if d[:4] == b"bres" and "CornerInfo" in textures(d))
    tex = textures(brres)
    decoded = {name: decode(brres, tex[name]) for name in ("CornerButtons", "CornerInfo")}
    assert decoded["CornerButtons"][:3] == (150, 50, IA8) and decoded["CornerInfo"][:3] == (245, 53, I4)
    lines = [
        "// Generated by tools/gamecode/strike_hint_art.py from Project+ v3.2's menu2/sc_selmap.pac (its",
        "// stage select legend, textures CornerButtons and CornerInfo). Do not edit.",
        "#pragma once",
        "",
        "namespace StrikeHintArt {",
        "    // Each piece: its picture's size (texels), the texture's (whole tiles) and GX format.",
    ]
    for name, src, fmt, x, y, w, h in PIECES:
        W, H, data, palette = encode(decoded[src][3], fmt, x, y, w, h)
        lines.append(f"    enum {{ {name}_W = {w}, {name}_H = {h}, {name}_TW = {W}, {name}_TH = {H}, "
                     f"{name}_FMT = {fmt} }};   // {src} ({x}, {y})")
        lines.append(f"    static const unsigned char {name}[{len(data)}] __attribute__((aligned(32))) = {{")
        for k in range(0, len(data), 24):
            lines.append("        " + " ".join(f"0x{v:02X}," for v in data[k:k + 24]))
        lines.append("    };")
        if palette:   # GX_TL_IA8: alpha, intensity
            lines.append(f"    static const unsigned short {name}_PALETTE[16] __attribute__((aligned(32))) = {{")
            lines.append("        " + " ".join(f"0x{a << 8 | i:04X}," for i, a in palette))
            lines.append("    };")
    lines += ["}", ""]
    OUT.write_text("\n".join(lines), encoding="utf-8", newline="\n")
    print(f"{OUT.relative_to(ROOT)}: {', '.join(p[0] for p in PIECES)}")


if __name__ == "__main__":
    main()
