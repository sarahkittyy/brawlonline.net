#!/usr/bin/env python3
"""A clean texture pack for the launcher's Textures tab (hd_textures.rs) out of a mod maker's own texture folder.

    python -I tools/games/texture_pack.py <their zip> <out.zip>

Such a folder is also where its maker works: Cobalt X's had fighter files, Blender scenes, archives and an installer in
it. Only textures Dolphin would show go into the pack: a .png or .dds named as Dolphin names them, and of several with
one name the one Dolphin finds first (HiresTextures.cpp: the paths sorted). Of a PNG only the picture is kept: programs
write the paths of files on their maker's PC into it. The same folder gives the same bytes every time.

Prints what hd_textures.rs pins: the archive's size, the unpacked size and the SHA-256 of its file list.
"""
from __future__ import annotations

import argparse
import hashlib
import io
import re
import struct
import sys
import zipfile
import zlib
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

NAME = re.compile(r"(tex1_\d+x\d+(?:_m)?_(?:[0-9a-f]{16}|\$)(?:_(?:[0-9a-f]{16}|\$))?_\d+)(_arb)?((?:_mip\d+)?)\.(png|dds)")
PNG = b"\x89PNG\r\n\x1a\n"
# What a PNG's picture needs; the rest (text, EXIF, dates, resolution) goes.
PICTURE = {b"IHDR", b"PLTE", b"tRNS", b"IDAT", b"IEND", b"gAMA", b"cHRM", b"sRGB", b"iCCP", b"sBIT"}
# A longer side than this is made smaller: every GPU takes it, and the texture still loads while the game runs.
MAX_SIDE = 4096
DATE = (2026, 1, 1, 0, 0, 0)


def chosen(names: list[str]) -> list[str]:
    """The textures Dolphin shows of these paths in a pack."""
    first: dict[str, str] = {}
    for path in sorted(names, key=lambda n: n.replace("/", "\\")):
        if m := NAME.fullmatch(path.rsplit("/", 1)[-1]):
            first.setdefault(m[1] + m[3], path)
    return sorted(first.values())


def place(path: str) -> str:
    """Where a texture goes in the pack: under its first two folders. Dolphin goes by the name alone, and a maker's
    folders in folders are past the 260 characters Windows allows in a path."""
    *folders, name = path.split("/")
    return "/".join([*folders[:2], name])


def plain_png(data: bytes) -> bytes:
    """The PNG with only what its picture needs. ValueError when it is damaged."""
    if data[:8] != PNG:
        raise ValueError("not a PNG")
    out, at = [PNG], 8
    while at + 12 <= len(data):
        length, kind = struct.unpack_from(">I4s", data, at)
        chunk = data[at:at + 12 + length]
        if len(chunk) != 12 + length or zlib.crc32(chunk[4:-4]) != struct.unpack(">I", chunk[-4:])[0]:
            raise ValueError("a damaged chunk")
        if kind in PICTURE:
            out.append(chunk)
        if kind == b"IEND":
            return b"".join(out)
        at += 12 + length
    raise ValueError("cut short")


def smaller_png(data: bytes) -> bytes:
    """The PNG halved until no side is over MAX_SIDE."""
    side = max(struct.unpack_from(">II", data, 16))
    if side <= MAX_SIDE:
        return data
    from PIL import Image
    Image.MAX_IMAGE_PIXELS = None
    img = Image.open(io.BytesIO(data)).convert("RGBA")
    by = 2
    while side // by > MAX_SIDE:
        by *= 2
    out = io.BytesIO()
    img.resize((img.width // by, img.height // by), Image.Resampling.LANCZOS).save(out, "PNG", optimize=True)
    return plain_png(out.getvalue())


def ready(path: str, data: bytes) -> bytes:
    if path.endswith(".png"):
        return smaller_png(plain_png(data))
    if data[:4] != b"DDS ":
        raise ValueError("not a DDS")
    return data


def packed(path: str, data: bytes) -> tuple[str, bytes, bytes | None]:
    """A texture, and it deflated when that is worth it."""
    data = ready(path, data)
    z = zlib.compressobj(9, zlib.DEFLATED, -15)
    small = z.compress(data) + z.flush()
    return place(path), data, small if len(small) < len(data) * 0.98 else None


def listing(files: list[tuple[str, int, int]]) -> str:
    """hd_textures.rs listing_hash: of "<name>\\t<crc32>\\t<size>" lines, sorted."""
    return hashlib.sha256("\n".join(sorted(f"{n}\t{crc}\t{size}" for n, crc, size in files)).encode()).hexdigest()


class Zip:
    """A zip written from deflated pieces, which zipfile can't take."""

    def __init__(self, path: Path) -> None:
        self.out, self.central, self.count = path.open("wb"), bytearray(), 0

    def add(self, name: str, data: bytes, small: bytes | None) -> int:
        crc, body, raw = zlib.crc32(data), data if small is None else small, name.encode()
        at = self.out.tell()
        if at + len(body) >= 0xFFFFFFFF or self.count >= 0xFFFE:
            raise ValueError("too large for a zip without zip64")
        when = (DATE[0] - 1980) << 25 | DATE[1] << 21 | DATE[2] << 16
        head = struct.pack("<HHHIIIIHH", 20, 0x800, 0 if small is None else 8, when, crc, len(body), len(data), len(raw), 0)
        self.out.write(b"PK\x03\x04" + head + raw + body)
        self.central += b"PK\x01\x02\x14\x00" + head + struct.pack("<HHHII", 0, 0, 0, 0, at) + raw
        self.count += 1
        return crc

    def close(self) -> None:
        at = self.out.tell()
        self.out.write(self.central)
        self.out.write(struct.pack("<4sHHHHIIH", b"PK\x05\x06", 0, 0, self.count, self.count, len(self.central), at, 0))
        self.out.close()


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("source", type=Path)
    ap.add_argument("out", type=Path)
    args = ap.parse_args()
    files: list[tuple[str, int, int]] = []
    with zipfile.ZipFile(args.source) as z, ThreadPoolExecutor(8) as pool:
        all_names = [i.filename for i in z.infolist() if not i.is_dir()]
        names, out = chosen(all_names), Zip(args.out)
        for i in range(0, len(names), 64):
            for path, data, small in pool.map(lambda job: packed(*job), [(n, z.read(n)) for n in names[i:i + 64]]):
                files.append((path, out.add(path, data, small), len(data)))
        out.close()
    print(f"{len(files)} textures of {len(all_names)} files")
    print(f"size: {args.out.stat().st_size}\nunpacked: {sum(f[2] for f in files)}\nlisting: {listing(files)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
