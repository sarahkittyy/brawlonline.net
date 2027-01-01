#!/usr/bin/env python3
"""Writes game-code/PPOnline/include/rank_badge_art.h: the 19 rank badges the Ranked character select
draws beside the player's rating (game-code/PPOnline/source/room_bar.cpp, RoomBar::rankBadge; bug
report #884). game-code/build.sh runs it before it builds the plugin.

    python tools/gamecode/rank_badge_art.py [--size 48]

From the launcher's badges (launcher/src/renderer/components/rank_badge/images/*.png, Layerlab's art
with the numerals baked on by tools/rank-badges/make_badges.py), each scaled to `size` texels square,
written as GX C8 textures (8x4 texel tiles) with one RGB5A3 palette for each tier's three (Legendary
has its own; a tier with more than 256 colours has its closest joined, a texel 16 of 255 off at
most): half the room of RGB5A3 texels. Badge 1 (Bronze 3) .. 19 (Legendary): common::ranked's
rank index + 1, as GET_RANK carries it (ppom.h RankInfo.rank).

Neither the PNGs nor the header are in git (Layerlab's license forbids publishing the files:
docs/design/ranked-tiers.md section 5.1); tools/rank-badges/fetch_badges.sh puts the PNGs there
first. A badge whose PNG is missing is written fully transparent, so the plugin still builds (and
draws nothing for it). Standard library only (CI's plugin job has no Pillow). The header is only
rewritten when its text changes, so make doesn't rebuild for nothing.
"""
from __future__ import annotations

import argparse
import struct
import zlib
from pathlib import Path

from few_colours import few_colours, rgb5a3

ROOT = Path(__file__).resolve().parents[2]
SRC = ROOT / "launcher" / "src" / "renderer" / "components" / "rank_badge" / "images"
OUT = ROOT / "game-code" / "PPOnline" / "include" / "rank_badge_art.h"
TIERS = ("bronze", "silver", "gold", "emerald", "diamond", "master")

Texels = list[list[tuple[int, int, int, int]]]


def names() -> list[str]:
    out = [f"{t}-{d}" for t in TIERS for d in (3, 2, 1)]
    return out + ["legendary"]


def read_png(path: Path) -> Texels:
    """An 8-bit, non-interlaced RGBA, RGB, grey or grey+alpha PNG as rows of RGBA texels."""
    data = path.read_bytes()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise SystemExit(f"{path}: not a PNG")
    pos, idat, hdr = 8, b"", None
    while pos + 8 <= len(data):
        n, kind = struct.unpack(">I4s", data[pos:pos + 8])
        body = data[pos + 8:pos + 8 + n]
        pos += 12 + n
        if kind == b"IHDR":
            hdr = struct.unpack(">IIBBBBB", body)
        elif kind == b"IDAT":
            idat += body
        elif kind == b"IEND":
            break
    if hdr is None:
        raise SystemExit(f"{path}: no IHDR")
    w, h, depth, colour, _, _, interlace = hdr
    ch = {0: 1, 2: 3, 4: 2, 6: 4}.get(colour)
    if depth != 8 or ch is None or interlace:
        raise SystemExit(f"{path}: not an 8-bit non-interlaced RGBA/RGB/grey PNG (depth {depth}, colour {colour})")
    raw = zlib.decompress(idat)
    stride = w * ch
    prev = bytearray(stride)
    rows: Texels = []
    for y in range(h):
        at = y * (stride + 1)
        f, line = raw[at], bytearray(raw[at + 1:at + 1 + stride])
        for i in range(stride):
            a = line[i - ch] if i >= ch else 0
            b = prev[i]
            if f == 1:
                line[i] = (line[i] + a) & 0xFF
            elif f == 2:
                line[i] = (line[i] + b) & 0xFF
            elif f == 3:
                line[i] = (line[i] + ((a + b) >> 1)) & 0xFF
            elif f == 4:
                c = prev[i - ch] if i >= ch else 0
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                line[i] = (line[i] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 0xFF
        prev = line
        px = []
        for x in range(w):
            v = line[x * ch:(x + 1) * ch]
            px.append((v[0], v[1], v[2], v[3]) if ch == 4 else (v[0], v[1], v[2], 255) if ch == 3
                      else (v[0], v[0], v[0], v[1]) if ch == 2 else (v[0], v[0], v[0], 255))
        rows.append(px)
    return rows


def spans(n: int, src: int) -> list[list[tuple[int, float]]]:
    """For each of n output texels, the source texels it covers and how much of each."""
    s = src / n
    out = []
    for o in range(n):
        lo, hi = o * s, (o + 1) * s
        out.append([(i, min(hi, i + 1) - max(lo, i)) for i in range(int(lo), min(src, int(hi - 1e-9) + 1))
                    if min(hi, i + 1) > max(lo, i)])
    return out


def scaled(rows: Texels, size: int) -> Texels:
    """Area-averaged to size x size with the colours weighted by alpha (premultiplied), so the
    transparent texels' colour doesn't bleed into the rim."""
    xs, ys = spans(size, len(rows[0])), spans(size, len(rows))
    out: Texels = []
    for cover_y in ys:
        line = []
        for cover_x in xs:
            r = g = b = a = area = 0.0
            for iy, cy in cover_y:
                src = rows[iy]
                for ix, cx in cover_x:
                    c = cx * cy
                    pr, pg, pb, pa = src[ix]
                    k = c * pa
                    r, g, b, a, area = r + pr * k, g + pg * k, b + pb * k, a + k, area + c
            line.append((0, 0, 0, 0) if a <= 0 else
                        (round(r / a), round(g / a), round(b / a), min(255, round(a / area))))
        out.append(line)
    return out


def tiled(rows: Texels) -> list[int]:
    h, w = len(rows), len(rows[0])
    return [rgb5a3(*rows[y][x]) for ty in range(0, h, 4) for tx in range(0, w, 8)
            for y in range(ty, ty + 4) for x in range(tx, tx + 8)]


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--size", type=int, default=48)
    args = ap.parse_args()
    size = args.size
    if size % 8:
        raise SystemExit("--size must be a multiple of 8 (GX tiles)")
    pictures, missing = [], []
    for name in names():
        png = SRC / f"{name}.png"
        if png.exists():
            words = tiled(scaled(read_png(png), size))
        else:
            missing.append(name)
            words = [0] * (size * size)
        pictures.append(words)
    rows = lambda vs, digits: "\n".join(
        "        " + ", ".join(f"0x{v:0{digits}X}" for v in vs[k:k + 24]) + "," for k in range(0, len(vs), 24))
    blocks, palettes = [], []
    for t in range(0, len(pictures), 3):
        tier = pictures[t:t + 3]
        palette, places = few_colours([w for p in tier for w in p], 256)
        palettes.append(rows(palette, 4))
        for k in range(len(tier)):
            n = len(blocks)
            blocks.append(f"        // {n + 1}: {names()[n]}\n" + rows(places[k * size * size:(k + 1) * size * size], 2))
    text = ("// Generated by tools/gamecode/rank_badge_art.py from launcher/src/renderer/components/rank_badge/images\n"
            "// (the rank badges, Layerlab's art; not in git). Do not edit.\n"
            "#pragma once\n\n"
            "namespace RankBadgeArt {\n"
            f"    enum {{ SIZE = {size}, COUNT = {len(blocks)} }};\n"
            "    // For room_bar.cpp alone (RoomBar::loadRankBadge): each file that includes this has its own copy.\n"
            "    // GX C8 textures (8x4 tiles), badge 1 (Bronze 3) .. 19 (Legendary), SIZE x SIZE each\n"
            f"    static const unsigned char BADGES[COUNT][{size * size}] __attribute__((aligned(32))) = {{\n"
            + "\n".join("        {\n" + b + "\n        }," for b in blocks) + "\n    };\n"
            "    // ... and their colours (RGB5A3), one palette for three badges\n"
            f"    static const unsigned short PALETTES[{len(palettes)}][256] __attribute__((aligned(32))) = {{\n"
            + "\n".join("        {\n" + p + "\n        }," for p in palettes) + "\n    };\n}\n")
    if not OUT.exists() or OUT.read_text() != text:
        OUT.write_text(text, newline="\n")
        print(f"{OUT.name}: {len(blocks)} badges, {size}x{size}")
    if missing:
        print(f"rank badges: {len(missing)} of {len(blocks)} missing, transparent (tools/rank-badges/fetch_badges.sh)")


if __name__ == "__main__":
    main()
