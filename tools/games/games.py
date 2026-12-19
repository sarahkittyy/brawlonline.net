#!/usr/bin/env python3
"""Publishes built-in games for the launcher's Other Games page (docs/design/play-anything.md, section 6.2).

A built-in game is a launcher file (.elf / .dol) and an SD card image, played on the player's own Brawl disc. Every
mod ships them its own way (a zip on Google Drive, a rar, a GitHub release), so the many formats are dealt with once,
here, and the launcher only ever reads one thing: a *store*, a folder of plain files any web host can serve.

    store/
      catalog.json                      the games, their releases, and where their files are
      <id>/<release>/launcher.bin       the launcher file
      <id>/<release>/card.index         the card's chunks: a hash, and where each is in the pack
      <id>/<release>/card.pack.000 ..   the chunks, each deflated on its own, in parts a host can take
      <id>/<release>/card.files         the card as its files: pieces by hash, where each goes, which pack has it
      <id>/<release>/files.pack.000 ..  the pieces no earlier release of the game has (docs/design/mod-releases.md)
      <id>/save-<hash>.bin              the save the game starts from (its makers' own), its files deflated as one

The card is cut into 64 KiB chunks (card.index), and also into its files (card.files). A launcher that has an older
release of the card keeps what did not change and fetches the rest by Range requests, so an update costs what
changed and no launcher release is needed for it: publishing writes a new release beside the old one and points
catalog.json at it. The release it replaces stays in the catalog's `releases` (its card.files; its chunks' pack is
deleted), for the replays played on it.

Where players download a game from is the catalog's to say, game by game (docs/design/play-anything.md section 0.3):
its makers' own downloads (`sources`: a zip, of which the launcher fetches only the two files by Range requests, or
the card itself as a plain file, fetched chunk by chunk with our store's launcher file), tried first, and our store's pack as the backup or alone. `source --host none` takes the store's files out of the
catalog: then only card.index (to check the download against) is ours to serve; the pack stays in the local store.

    python tools/games/games.py fetch <link or file> <folder>           get a build and unpack its two files
    python tools/games/games.py publish --store <dir> --id rex ...      pack them into the store
    python tools/games/games.py publish --store <dir> --id universe --card sd.raw --sync-tested "<run>" ...
                                                                        a mod that is only an SD card: no --launcher, its
                                                                        codes from the card, its homebrew (/apps) taken
                                                                        off (docs/design/sd-only-mods.md); our store only
    python tools/games/games.py source --store <dir> --id rex --official <link> --host backup|none
    python tools/games/games.py source --store <dir> --id rex --host always
                                                                        its makers' downloads, and what our store serves
    python tools/games/games.py mirror --store <dir> --id cobalt-x       our copy, packed from its makers' download as it
                                                                        downloads (on the server: no upload)
    python tools/games/games.py home --store <dir> --featured pplus,vbrawl,rex --more cobalt-x
                                                                        Home's game chips: featured (on the line by
                                                                        default, in order) and +N more
    python tools/games/games.py training --store <dir> --version v1.0.1-bo1 --zip TrainingMode-SD-card-files.zip
                                                                        the training pack's build behind the lab button
                                                                        (or --url/--size/--sha256; --clear)
    python tools/games/games.py save --store <dir> --id rex <link, archive or folder>
                                                                        the save the game starts from, out of its makers'
                                                                        download (their rules: items off)
    python tools/games/games.py files --store <dir> --id rex [--card sd.raw]
                                                                        the newest release's card.files, if it has none
                                                                        (publish makes it, and keeps older releases)
    python tools/games/games.py check --store <dir> [--id rex]          rebuild each card from the store and compare
    python tools/games/games.py covers --store <dir> RSBE01 RMCE01      discs' box art for the list, by game ID
    python tools/games/games.py art --store <dir> --id rex --art x.png  change a game's picture
    python tools/games/games.py icon --store <dir> --launcher <file or sha256> [--card <root>] --art x.png
                                                                        a picture for a mod players add themselves
    python tools/games/games.py serve --store <dir> [--port 8787]       serve the store (Range requests), for tests

SPDX-License-Identifier: GPL-3.0-or-later
"""
from __future__ import annotations

import argparse
import concurrent.futures
import fnmatch
import hashlib
import http.server
import json
import os
import re
import shutil
import struct
import subprocess
import sys
import time
import urllib.request
import zlib
from pathlib import Path

CHUNK = 64 * 1024
INDEX_MAGIC = b"BOGI"
INDEX_VERSION = 1
INDEX_HEAD = struct.Struct("<4sIIQI")  # magic, version, chunk bytes, card bytes, chunks
INDEX_RECORD = struct.Struct("<16sIQ")  # the chunk's hash, its packed length and flags, its offset in the pack
STORED = 0x8000_0000  # the chunk is in the pack as it is (deflating it saved nothing)
CATALOG_FORMAT = 1
# A GitHub release asset is at most 2 GiB; parts this size fit there with room to spare.
PART_BYTES = 1900 * 1024 * 1024
UA = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36"


def chunk_hash(data: bytes) -> bytes:
    """A chunk's name: the first 16 bytes of its SHA-256."""
    return hashlib.sha256(data).digest()[:16]


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        while piece := f.read(4 * 1024 * 1024):
            h.update(piece)
    return h.hexdigest()


def slug(text: str) -> str:
    return re.sub(r"[^a-z0-9.]+", "-", text.lower()).strip("-") or "release"


# ---------------------------------------------------------------------------------------------------------------
# The pack
# ---------------------------------------------------------------------------------------------------------------


def _pack_chunk(data: bytes) -> tuple[bytes, bytes, bool]:
    """(hash, bytes for the pack, stored as it is). An all-zero chunk has no bytes in the pack."""
    digest = chunk_hash(data)
    if not any(data):
        return digest, b"", False
    deflater = zlib.compressobj(6, zlib.DEFLATED, -15)
    packed = deflater.compress(data) + deflater.flush()
    if len(packed) >= len(data):
        return digest, data, True
    return digest, packed, False


class PartWriter:
    """Writes the pack as numbered parts of at most `part_bytes`; a chunk may straddle two."""

    def __init__(self, folder: Path, part_bytes: int):
        self.folder, self.part_bytes = folder, part_bytes
        self.parts: list[tuple[str, int]] = []
        self.file = None
        self.offset = 0

    def write(self, data: bytes) -> None:
        while data:
            if self.file is None or self.parts[-1][1] >= self.part_bytes:
                self._next()
            room = self.part_bytes - self.parts[-1][1]
            piece, data = data[:room], data[room:]
            self.file.write(piece)
            self.parts[-1] = (self.parts[-1][0], self.parts[-1][1] + len(piece))
            self.offset += len(piece)

    def _next(self) -> None:
        if self.file:
            self.file.close()
        name = f"card.pack.{len(self.parts):03d}"
        self.file = open(self.folder / name, "wb")
        self.parts.append((name, 0))

    def close(self) -> None:
        if self.file:
            self.file.close()
            self.file = None


def pack_card(card: Path, folder: Path, part_bytes: int = PART_BYTES, progress=None) -> dict:
    """Packs `card` into `folder` (card.index, card.pack.NNN); what the catalog says of it."""

    def chunks():
        with open(card, "rb") as f:
            while data := f.read(CHUNK):
                yield data

    return pack_chunks(chunks(), card.stat().st_size, folder, part_bytes, progress)


def pack_chunks(chunks, size: int, folder: Path, part_bytes: int = PART_BYTES, progress=None) -> dict:
    """Packs a card that comes as `chunks` (CHUNK bytes each, the last one shorter) into `folder`."""
    count = (size + CHUNK - 1) // CHUNK
    records = bytearray()
    seen: dict[bytes, tuple[int, int]] = {}
    writer = PartWriter(folder, part_bytes)
    started = time.time()

    with concurrent.futures.ThreadPoolExecutor(max_workers=max(2, (os.cpu_count() or 4) - 1)) as pool:
        done = 0
        pending: list[concurrent.futures.Future] = []

        def drain(keep: int) -> None:
            nonlocal done
            while len(pending) > keep:
                digest, packed, stored = pending.pop(0).result()
                if not packed:
                    records.extend(INDEX_RECORD.pack(digest, 0, 0))
                elif digest in seen:
                    # The same bytes twice in one card are in the pack once.
                    offset, length = seen[digest]
                    records.extend(INDEX_RECORD.pack(digest, length, offset))
                else:
                    length = len(packed) | (STORED if stored else 0)
                    seen[digest] = (writer.offset, length)
                    records.extend(INDEX_RECORD.pack(digest, length, writer.offset))
                    writer.write(packed)
                done += 1
                if progress and done % 4096 == 0:
                    progress(done, count)

        for data in chunks:
            pending.append(pool.submit(_pack_chunk, data))
            drain(256)
        drain(0)
    writer.close()
    if done != count:
        raise SystemExit(f"the card came to {done} chunks, not {count}")
    index = INDEX_HEAD.pack(INDEX_MAGIC, INDEX_VERSION, CHUNK, size, count) + bytes(records)
    index_path = folder / "card.index"
    index_path.write_bytes(zlib.compress(index, 9))
    return {
        "bytes": size,
        "chunkBytes": CHUNK,
        "index": {"file": "card.index", "bytes": index_path.stat().st_size, "sha256": sha256_file(index_path)},
        "parts": [{"file": name, "bytes": length} for name, length in writer.parts],
        "packedBytes": writer.offset,
        "seconds": round(time.time() - started, 1),
    }


def read_index(raw: bytes) -> tuple[int, list[tuple[bytes, int, int]]]:
    """(card bytes, [(hash, packed length and flags, offset)])."""
    data = zlib.decompress(raw)
    magic, version, chunk_bytes, size, count = INDEX_HEAD.unpack_from(data, 0)
    if magic != INDEX_MAGIC or version != INDEX_VERSION or chunk_bytes != CHUNK:
        raise SystemExit("not a card index this tool reads")
    records = [INDEX_RECORD.unpack_from(data, INDEX_HEAD.size + i * INDEX_RECORD.size) for i in range(count)]
    return size, records


def unpack_card(folder: Path, out: Path) -> None:
    """The card a pack holds, written whole (the check that a pack is a faithful copy)."""
    with open(out, "wb") as f:
        for data in card_chunks(folder):
            f.write(data)


def card_chunks(folder: Path):
    """The card a pack holds, chunk by chunk, each checked against its hash."""
    size, records = read_index((folder / "card.index").read_bytes())
    parts = sorted(folder.glob("card.pack.*"))
    starts, total = [], 0
    for p in parts:
        starts.append(total)
        total += p.stat().st_size
    handles = [open(p, "rb") for p in parts]

    def read(offset: int, length: int) -> bytes:
        out_bytes = b""
        while length:
            i = max(k for k, s in enumerate(starts) if s <= offset)
            handles[i].seek(offset - starts[i])
            piece = handles[i].read(length)
            if not piece:
                raise SystemExit("the pack ends early")
            out_bytes += piece
            offset += len(piece)
            length -= len(piece)
        return out_bytes

    try:
        for i, (digest, length, offset) in enumerate(records):
            want = min(CHUNK, size - i * CHUNK)
            if length == 0:
                data = bytes(want)
            else:
                packed = read(offset, length & ~STORED)
                data = packed if length & STORED else zlib.decompress(packed, -15)
            if len(data) != want or chunk_hash(data) != digest:
                raise SystemExit(f"chunk {i} of the pack is not what its index says")
            yield data
    finally:
        for h in handles:
            h.close()


# ---------------------------------------------------------------------------------------------------------------
# The card as its files (card.files): what releases share
# ---------------------------------------------------------------------------------------------------------------
#
# card.index cuts the card into 64 KiB chunks from its first byte, and no two releases of a mod share one: a card
# made again starts its files elsewhere (Raturdays 1.1.1 and 1.2.0 BETA: 0 of 76,788 chunks). So a release is also
# described by its files. Each file of the card is cut into 1 MiB pieces from its own first byte, wherever it
# is on the card; whatever no file holds (the FAT, the folders, free space, the ends of files' last clusters) is cut
# along the card's 64 KiB boundaries. A piece is named by the hash of its bytes, and is where the card has it (its
# runs; a file in clusters here and there is several). Between those two releases 9,377 of 10,461 files are the
# same: the new release costs 1.38 GB packed instead of 3.99.
#
# Pieces are stored once per game: a release's own folder packs only the pieces no earlier release has
# (files.pack.NNN, a piece never split between two), and its card.files names the packs of every piece it needs. So
# every release of a game stays (replays play on the release they were played on), each costing what it changed.
#
# card.files, zlib: head (FILES_HEAD), then each piece (PIECE_HEAD) and its places: a count of runs, then the runs
# (RUN: offset on the card, length). The places of all pieces cover the card exactly once.

FILES_MAGIC = b"BOGF"
FILES_VERSION = 1
FILE_PIECE = 1024 * 1024
REST_PIECE = 64 * 1024
FILES_HEAD = struct.Struct("<4sIQIIII")  # magic, version, card bytes, packs, pieces, file piece bytes, rest piece bytes
PIECE_HEAD = struct.Struct("<16sIHHIQI")  # hash, bytes, pack, flags, packed length, offset in the pack, places
RUN = struct.Struct("<QI")  # offset on the card, length
NO_PACK = 0xFFFF  # an all-zero piece: in no pack
PIECE_STORED = 1  # the piece is in its pack as it is (deflating it saved nothing)


def _fat_image(card: Path):
    sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "sdcard"))
    import fat32  # noqa: E402 (tools/sdcard)

    return fat32, fat32.Fat32(open(card, "rb"))


def card_layout(card: Path) -> tuple[int, list[list[tuple[int, int]]]]:
    """The card cut into pieces (see above): (card bytes, each piece's runs on the card). A file the FAT does not
    hold whole (a chain shorter than the file, clusters another file has too) is left to the rest."""
    size = card.stat().st_size
    fat32, img = _fat_image(card)
    try:
        cs = img.cluster_size
        used = bytearray(img.cluster_count + 2)
        pieces: list[list[tuple[int, int]]] = []
        covered: list[tuple[int, int]] = []
        dirs, seen = [img.root_cluster], {img.root_cluster}
        while dirs:
            for entry in img.list_dir(dirs.pop()):
                first = entry.first_cluster
                if entry.is_dir:
                    if first >= 2 and first not in seen:
                        seen.add(first)
                        dirs.append(first)
                    continue
                if entry.size == 0:
                    continue
                try:
                    chain = img.chain(first)
                except fat32.FatError:
                    continue
                need = (entry.size + cs - 1) // cs
                if len(chain) < need or any(used[c] for c in chain[:need]):
                    continue
                runs: list[tuple[int, int]] = []
                for c in chain[:need]:
                    used[c] = 1
                    offset = img.cluster_offset(c)
                    if runs and runs[-1][0] + runs[-1][1] == offset:
                        runs[-1] = (runs[-1][0], runs[-1][1] + cs)
                    else:
                        runs.append((offset, cs))
                extra = need * cs - entry.size
                runs[-1] = (runs[-1][0], runs[-1][1] - extra)
                if runs[-1][0] + runs[-1][1] > size:
                    continue
                covered.extend(runs)
                # The file's bytes in FILE_PIECE pieces from its own start.
                piece: list[tuple[int, int]] = []
                room = FILE_PIECE
                for offset, length in runs:
                    while length:
                        take = min(room, length)
                        if piece and piece[-1][0] + piece[-1][1] == offset:
                            piece[-1] = (piece[-1][0], piece[-1][1] + take)
                        else:
                            piece.append((offset, take))
                        offset, length, room = offset + take, length - take, room - take
                        if room == 0:
                            pieces.append(piece)
                            piece, room = [], FILE_PIECE
                if piece:
                    pieces.append(piece)
    finally:
        img.f.close()
    # The rest of the card, along its REST_PIECE boundaries.
    covered.sort()
    gaps: list[tuple[int, int]] = []
    at = 0
    for offset, length in covered:
        if offset > at:
            gaps.append((at, offset - at))
        at = max(at, offset + length)
    if at < size:
        gaps.append((at, size - at))
    window, rest = -1, None
    for offset, length in gaps:
        while length:
            w = offset // REST_PIECE
            take = min(length, (w + 1) * REST_PIECE - offset)
            if w != window:
                window, rest = w, []
                pieces.append(rest)
            rest.append((offset, take))
            offset, length = offset + take, length - take
    pieces.sort(key=lambda p: p[0][0])
    return size, pieces


def read_files(raw: bytes) -> tuple[int, int, list[tuple[bytes, int, int, int, int, int, list[list[tuple[int, int]]]]]]:
    """A card.files: (card bytes, packs, [(hash, bytes, pack, flags, packed length, offset, places)])."""
    data = zlib.decompress(raw)
    magic, version, size, packs, count, file_piece, rest_piece = FILES_HEAD.unpack_from(data, 0)
    if magic != FILES_MAGIC or version != FILES_VERSION:
        raise SystemExit("not a card.files this tool reads")
    at = FILES_HEAD.size
    pieces = []
    for _ in range(count):
        digest, length, pack, flags, packed, offset, places = PIECE_HEAD.unpack_from(data, at)
        at += PIECE_HEAD.size
        runs_of = []
        for _ in range(places):
            (n,) = struct.unpack_from("<I", data, at)
            at += 4
            runs_of.append([RUN.unpack_from(data, at + i * RUN.size) for i in range(n)])
            at += n * RUN.size
        pieces.append((digest, length, pack, flags, packed, offset, runs_of))
    if at != len(data):
        raise SystemExit("a card.files with bytes after its last piece")
    return size, packs, pieces


def known_pieces(store: Path, entries: list[dict]) -> dict[bytes, tuple[str, int, int, int]]:
    """The pieces of releases already in the store (their card.files): hash -> (pack file, offset, packed length,
    flags)."""
    known: dict[bytes, tuple[str, int, int, int]] = {}
    for entry in entries:
        card = entry.get("card", {})
        if "files" not in card:
            continue
        packs = [p["file"] for p in card.get("packs", [])]
        _, count, pieces = read_files((store / card["files"]["file"]).read_bytes())
        if count != len(packs):
            raise SystemExit(f"{card['files']['file']}: its packs are not the catalog's")
        for digest, _, pack, flags, packed, offset, _ in pieces:
            if pack != NO_PACK and digest not in known:
                known[digest] = (packs[pack], offset, packed, flags)
    return known


class PiecePacks:
    """A release's own packs (files.pack.NNN): parts of at most `part_bytes`, no piece split between two."""

    def __init__(self, store: Path, base: str, part_bytes: int):
        self.store, self.base, self.part_bytes = store, base, part_bytes
        self.parts: list[str] = []
        self.file = None
        self.written = 0

    def write(self, data: bytes) -> tuple[str, int]:
        if self.file is None or (self.file.tell() > 0 and self.file.tell() + len(data) > self.part_bytes):
            if self.file:
                self.file.close()
            self.parts.append(f"{self.base}files.pack.{len(self.parts):03d}")
            self.file = open(self.store / self.parts[-1], "wb")
        offset = self.file.tell()
        self.file.write(data)
        self.written += len(data)
        return self.parts[-1], offset

    def close(self) -> None:
        if self.file:
            self.file.close()
            self.file = None


def _hash_piece(view, runs, known) -> tuple[bytes, int, bytes | None, bool]:
    """(hash, bytes, bytes for a pack or None, stored as it is); None for an all-zero piece or one already packed."""
    data = b"".join(view[o:o + n] for o, n in runs)
    digest = chunk_hash(data)
    if not any(data):
        return digest, len(data), None, False
    if digest in known:
        return digest, len(data), None, False
    deflater = zlib.compressobj(6, zlib.DEFLATED, -15)
    packed = deflater.compress(data) + deflater.flush()
    if len(packed) >= len(data):
        return digest, len(data), data, True
    return digest, len(data), packed, False


def pack_files(card: Path, store: Path, base: str, known: dict, part_bytes: int = PART_BYTES, progress=None) -> dict:
    """The card's card.files into `store/base`, and the pieces no earlier release has into its packs; what the
    catalog says of them (`files`, `packs`: every pack a piece is in, `download`: what a first install fetches)."""
    import mmap

    started = time.time()
    size, layout = card_layout(card)
    known = dict(known)
    pieces: dict[bytes, list] = {}  # hash -> [bytes, pack file or None, offset, packed, flags, places]
    packs = PiecePacks(store, base, part_bytes)
    total = sum(n for runs in layout for _, n in runs)
    if total != size:
        raise SystemExit(f"the pieces of {card} cover {total} bytes of {size}")
    with open(card, "rb") as f, mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ) as view:
        with concurrent.futures.ThreadPoolExecutor(max_workers=max(2, (os.cpu_count() or 4) - 1)) as pool:
            pending: list[tuple[list, concurrent.futures.Future]] = []
            done = 0

            def drain(keep: int) -> None:
                nonlocal done
                while len(pending) > keep:
                    runs, future = pending.pop(0)
                    digest, length, packed, stored = future.result()
                    piece = pieces.get(digest)
                    if piece is None:
                        if digest in known:
                            pack, offset, plen, flags = known[digest]
                            piece = [length, pack, offset, plen, flags, []]
                        elif packed is None:
                            piece = [length, None, 0, 0, 0, []]
                        else:
                            pack, offset = packs.write(packed)
                            piece = [length, pack, offset, len(packed), PIECE_STORED if stored else 0, []]
                            known[digest] = (pack, offset, len(packed), piece[4])
                        pieces[digest] = piece
                    piece[5].append(runs)
                    done += length
                    if progress and done * 20 // size != (done - length) * 20 // size:
                        progress(done, size)

            for runs in layout:
                pending.append((runs, pool.submit(_hash_piece, view, runs, known)))
                drain(512)
            drain(0)
    packs.close()
    # Every pack a piece is in, in the order first met.
    pack_files_list: list[str] = []
    for piece in pieces.values():
        if piece[1] is not None and piece[1] not in pack_files_list:
            pack_files_list.append(piece[1])
    number = {p: i for i, p in enumerate(pack_files_list)}
    out = bytearray(FILES_HEAD.pack(FILES_MAGIC, FILES_VERSION, size, len(pack_files_list), len(pieces), FILE_PIECE, REST_PIECE))
    download = 0
    for digest, (length, pack, offset, plen, flags, places) in pieces.items():
        out += PIECE_HEAD.pack(digest, length, NO_PACK if pack is None else number[pack], flags, plen, offset, len(places))
        download += plen
        for runs in places:
            out += struct.pack("<I", len(runs))
            for o, n in runs:
                out += RUN.pack(o, n)
    path = store / base / "card.files"
    path.write_bytes(zlib.compress(bytes(out), 9))
    return {
        "files": {"file": base + "card.files", "bytes": path.stat().st_size, "sha256": sha256_file(path)},
        "packs": [{"file": p, "bytes": (store / p).stat().st_size} for p in pack_files_list],
        "download": download,
        "newBytes": packs.written,
        "seconds": round(time.time() - started, 1),
    }


def unpack_files(store: Path, card_entry: dict, out: Path) -> None:
    """The card a card.files names, made from the store's packs, each piece checked against its hash."""
    size, count, pieces = read_files((store / card_entry["files"]["file"]).read_bytes())
    packs = [store / p["file"] for p in card_entry["packs"]]
    if count != len(packs) or size != card_entry["bytes"]:
        raise SystemExit(f"{card_entry['files']['file']} is not what the catalog says")
    handles = [open(p, "rb") for p in packs]
    try:
        with open(out, "wb") as f:
            f.truncate(size)
            for digest, length, pack, flags, packed, offset, places in pieces:
                if pack == NO_PACK:
                    data = bytes(length)
                else:
                    handles[pack].seek(offset)
                    raw = handles[pack].read(packed)
                    data = raw if flags & PIECE_STORED else zlib.decompress(raw, -15)
                if len(data) != length or chunk_hash(data) != digest:
                    raise SystemExit(f"a piece of {card_entry['files']['file']} is not what its hash says")
                for runs in places:
                    at = 0
                    for o, n in runs:
                        f.seek(o)
                        f.write(data[at:at + n])
                        at += n
    finally:
        for h in handles:
            h.close()


def release_entry(game: dict) -> dict:
    """What `releases` keeps of a game's release: what the launcher needs to get it again for a replay."""
    card = game["card"]
    return {
        "release": game["release"],
        **({"launcher": game["launcher"]} if "launcher" in game else {"cardCodes": game["cardCodes"]}),
        "card": {
            **{k: card[k] for k in ("bytes", "root", "files", "download") if k in card},
            # An older release is always our store's to serve: its makers keep only their newest.
            "packs": card.get("packs", card.get("unservedPacks", [])),
        },
    }


def ensure_files(store: Path, game: dict, older: list[dict], card: Path | None = None, part_bytes: int = PART_BYTES) -> None:
    """Gives a catalog game's release its card.files (made from `card`, or from its card.index pack) when it has
    none. `older`: the releases whose pieces it shares."""
    if "files" in game["card"]:
        return
    base = str(Path(game["card"]["index"]["file"]).parent).replace("\\", "/") + "/"
    work = None
    if card is None:
        work = store / ".work" / f"{game['id']}.raw"
        work.parent.mkdir(parents=True, exist_ok=True)
        print(f"{game['id']} {game['release']}: unpacking its card to list its files", flush=True)
        unpack_card((store / game["card"]["index"]["file"]).parent, work)
        card = work
    try:
        made = pack_files(card, store, base, known_pieces(store, older), part_bytes)
    finally:
        if work:
            work.unlink(missing_ok=True)
    game["card"]["files"], game["card"]["packs"], game["card"]["download"] = made["files"], made["packs"], made["download"]
    print(
        f"{game['id']} {game['release']}: card.files, {made['newBytes'] / 1e9:.2f} GB of new pieces, "
        f"{made['download'] / 1e9:.2f} GB for a first install, {made['seconds']} s",
        flush=True,
    )


def set_files(args) -> None:
    """A game's release in the store gets its card.files (made from its pack or from `--card`), sharing the pieces of
    its older releases."""
    store = Path(args.store)
    catalog = read_catalog(store)
    game = next((g for g in catalog["games"] if g["id"] == args.id), None)
    if not game:
        raise SystemExit(f"no game {args.id} in {store / 'catalog.json'}")
    if args.again:
        for k in ("files", "packs", "download"):
            game["card"].pop(k, None)
    ensure_files(store, game, game.get("releases", []), Path(args.card) if args.card else None, args.part_bytes)
    write_catalog(store, catalog)


# ---------------------------------------------------------------------------------------------------------------
# Getting a build: a link or a file, unpacked with 7-Zip
# ---------------------------------------------------------------------------------------------------------------


def seven_zip() -> str:
    for candidate in (shutil.which("7z"), shutil.which("7zz"), r"C:\Program Files\7-Zip\7z.exe"):
        if candidate and Path(candidate).exists():
            return candidate
    raise SystemExit("7-Zip is not installed (7z / 7zz): it unpacks zip (Deflate64 too), rar and 7z")


def direct_url(link: str) -> str:
    """A link a program can download: a shared Google Drive file's page becomes its download address (which answers
    Range requests, no token); a GitHub release asset and any other direct link are taken as they are."""
    drive = re.search(r"drive\.google\.com/(?:file/d/|open\?id=|uc\?(?:export=download&)?id=)([\w-]{20,})", link)
    if drive:
        return f"https://drive.usercontent.google.com/download?id={drive.group(1)}&export=download&confirm=t"
    return link


RANGE_BYTES = 256 * 1024 * 1024


def download(link: str, out: Path) -> Path:
    """Downloads `link` to `out`, going on from where a part of it stopped."""
    url = direct_url(link)
    part = out.with_suffix(out.suffix + ".part")
    have = part.stat().st_size if part.exists() else 0
    started = time.time()
    total = None
    while True:
        # Ranges with an end: Google Drive refuses a whole popular file ("Quota exceeded", even as `bytes=N-`) and
        # still serves it in bounded ranges (seen 2026-12-02 on REX's release).
        last = have + RANGE_BYTES - 1 if total is None else min(have + RANGE_BYTES, total) - 1
        req = urllib.request.Request(url, headers={"User-Agent": UA, "Range": f"bytes={have}-{last}"})
        try:
            with urllib.request.urlopen(req, timeout=120) as r:
                if "text/html" in (r.headers.get("Content-Type") or ""):
                    # Google Drive answers a page instead of the file when too many have downloaded it that day.
                    page = re.sub(r"<[^>]+>", " ", r.read(4000).decode("utf-8", "replace"))
                    raise SystemExit("the link answered a page, not a file: " + " ".join(page.split())[:120])
                total = int(r.headers["Content-Range"].split("/")[1]) if r.status == 206 else None
                if r.status != 206:
                    have = 0
                with open(part, "ab" if r.status == 206 else "wb") as f:
                    shown = time.time()
                    while piece := r.read(4 * 1024 * 1024):
                        f.write(piece)
                        have += len(piece)
                        if time.time() - shown > 15:
                            shown = time.time()
                            print(f"  {have / 1e6:.0f} MB" + (f" / {total / 1e6:.0f} MB" if total else ""), flush=True)
            if total is None or have >= total:
                break
        except urllib.error.HTTPError as e:
            if e.code == 416 and have:
                break  # already whole
            raise
        except (urllib.error.URLError, TimeoutError, ConnectionError) as e:
            print(f"  the download stopped ({e}); going on", flush=True)
            time.sleep(3)
    part.replace(out)
    print(f"downloaded {out.name}: {have:,} bytes in {time.time() - started:.0f} s", flush=True)
    return out


LAUNCHER_PATTERNS = ("*netplay*launcher*.elf", "*netplay*launcher*.dol", "*launcher*.elf", "*launcher*.dol", "*.elf", "*.dol")


def pick_entries(names: list[str], launcher: str | None, card: str | None,
                 with_launcher: bool = True) -> tuple[str | None, str]:
    """The archive's launcher file and card, by the patterns given or by the names mods use (`with_launcher` False:
    the card alone, a mod that is only an SD card)."""

    def first(patterns):
        for pattern in patterns:
            found = sorted(n for n in names if fnmatch.fnmatch(n.lower().replace("\\", "/"), pattern.lower()))
            if found:
                return found[0]
        return None

    launcher_entry = None
    if with_launcher:
        launcher_entry = first([launcher]) if launcher else first(["*/launcher/" + p for p in LAUNCHER_PATTERNS])
    card_entry = first([card]) if card else first(["*/wii/sd.raw", "*sd.raw", "*.raw"])
    if (with_launcher and not launcher_entry) or not card_entry:
        raise SystemExit(f"no launcher file or no card in the archive (launcher: {launcher_entry}, card: {card_entry})")
    return launcher_entry, card_entry


def fetch(source: str, folder: Path, launcher: str | None = None, card: str | None = None,
          with_launcher: bool = True) -> dict:
    """Gets a build's two files into `folder` as launcher.bin and sd.raw (`with_launcher` False: sd.raw alone):
    `source` is a link, an archive, or a folder already unpacked."""
    folder.mkdir(parents=True, exist_ok=True)
    src = Path(source)
    if re.match(r"https?://", source):
        src = download(source, folder / "download.bin")
    if src.is_dir():
        names = [str(p.relative_to(src)).replace("\\", "/") for p in src.rglob("*") if p.is_file()]
        launcher_entry, card_entry = pick_entries(["x/" + n for n in names], launcher, card, with_launcher)
        if launcher_entry:
            shutil.copyfile(src / launcher_entry[2:], folder / "launcher.bin")
        shutil.copyfile(src / card_entry[2:], folder / "sd.raw")
    else:
        zip7 = seven_zip()
        # -scc/-scs UTF-8: names as they are (REX's "0½"), not in the console's code page.
        listing = subprocess.run([zip7, "l", "-sccUTF-8", "-slt", "-ba", str(src)], capture_output=True, text=True, encoding="utf-8", errors="replace")
        if listing.returncode != 0:
            raise SystemExit(f"7-Zip could not read {src.name}: {listing.stderr.strip() or listing.stdout.strip()[-300:]}")
        names = [line[7:] for line in listing.stdout.splitlines() if line.startswith("Path = ")]
        launcher_entry, card_entry = pick_entries(names, launcher, card, with_launcher)
        work = folder / "unpack"
        shutil.rmtree(work, ignore_errors=True)
        work.mkdir()
        wanted = [e for e in (launcher_entry, card_entry) if e]
        done = subprocess.run([zip7, "e", "-y", "-sccUTF-8", "-bso0", "-bsp0", f"-o{work}", str(src), *wanted])
        if done.returncode != 0:
            raise SystemExit("7-Zip could not unpack the launcher file and the card")
        if launcher_entry:
            (work / Path(launcher_entry).name).replace(folder / "launcher.bin")
        (work / Path(card_entry).name).replace(folder / "sd.raw")
        shutil.rmtree(work, ignore_errors=True)
    info = {
        "source": source,
        "launcherName": Path(launcher_entry).name if launcher_entry else None,
        "launcherEntry": launcher_entry,
        "cardEntry": card_entry,
    }
    (folder / "fetched.json").write_text(json.dumps(info, indent=2), encoding="utf-8", newline="\n")
    print(f"launcher: {launcher_entry}\ncard: {card_entry}", flush=True)
    return info


# ---------------------------------------------------------------------------------------------------------------
# Publishing into a store
# ---------------------------------------------------------------------------------------------------------------


def card_root(dolphin_tool: str, card: Path, scratch: Path) -> str:
    """The card's root as rooms compare it (DolphinTool sdhash)."""
    scratch.mkdir(parents=True, exist_ok=True)
    run = subprocess.run([dolphin_tool, "sdhash", "-i", str(card), "-u", str(scratch)], capture_output=True, text=True)
    root = run.stdout.strip().splitlines()[-1].strip() if run.stdout.strip() else ""
    if run.returncode != 0 or not re.fullmatch(r"[0-9a-f]{64}", root):
        raise SystemExit(f"DolphinTool sdhash failed: {run.stderr.strip() or run.stdout.strip()}")
    return root


def read_catalog(store: Path) -> dict:
    path = store / "catalog.json"
    if path.exists():
        return json.loads(path.read_text(encoding="utf-8"))
    return {"format": CATALOG_FORMAT, "games": []}


def write_catalog(store: Path, catalog: dict) -> None:
    """The catalog with a new `updated`; what a tool does not know of it (`icons`, later fields) is kept."""
    catalog = {**catalog, "format": CATALOG_FORMAT, "updated": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())}
    (store / "catalog.json").write_text(json.dumps(catalog, indent=2, ensure_ascii=False) + "\n", encoding="utf-8", newline="\n")


def store_art(store: Path, name: str, picture: str, cover: bool) -> dict:
    """Copies a picture into the store's art folder and gives its catalog entry. The file's name carries its
    hash, so a changed picture has a new address and no launcher shows the old one from its cache."""
    data = Path(picture).read_bytes()
    kind = Path(picture).suffix.lower()
    if kind not in (".png", ".jpg", ".jpeg", ".webp"):
        raise SystemExit(f"{picture}: a picture is a .png, .jpg or .webp")
    art_dir = store / "art"
    art_dir.mkdir(exist_ok=True)
    art_name = f"{slug(name)}-{hashlib.sha256(data).hexdigest()[:8]}{kind}"
    (art_dir / art_name).write_bytes(data)
    return {"file": "art/" + art_name, "cover": bool(cover)}


def set_art(args) -> None:
    """A game's picture, changed without a new release of the game."""
    store = Path(args.store)
    catalog = read_catalog(store)
    game = next((g for g in catalog["games"] if g["id"] == args.id), None)
    if not game:
        raise SystemExit(f"no game {args.id} in {store / 'catalog.json'}")
    game["art"] = store_art(store, args.id, args.art, args.cover)
    write_catalog(store, catalog)
    print(f"{game['name']}: {game['art']['file']}", flush=True)


def set_home(args) -> None:
    """Home's game chips (docs/design/every-game.md section 1.1): `featured`, the games on every player's line by
    default, in this order; `more`, games with a chip that start in "+N more". Ids are the catalog's games, and
    "pplus" for Project+ (first when not named). Launchers read it again within minutes, without a release."""
    store = Path(args.store)
    catalog = read_catalog(store)
    known = {g["id"] for g in catalog["games"]} | {"pplus"}
    featured = [i.strip() for i in args.featured.split(",") if i.strip()]
    more = [i.strip() for i in (args.more or "").split(",") if i.strip()]
    unknown = [i for i in featured + more if i not in known]
    if unknown:
        raise SystemExit(f"not games of {store / 'catalog.json'}: {', '.join(unknown)}")
    if len(set(featured + more)) != len(featured) + len(more):
        raise SystemExit("a game is named twice")
    catalog["home"] = {"featured": featured, "more": more}
    write_catalog(store, catalog)
    print(f"featured: {', '.join(featured)}; more: {', '.join(more) or '(none)'}", flush=True)


def set_training(args) -> None:
    """The training pack's build behind the lab button (P+ Training Mode Mod, docs/design/training-mode.md): a zip
    with its `Project+/` files. `--zip` copies a local build beside the catalog (training/<name>); `--url` names one
    hosted elsewhere (https, with `--size` and `--sha256`). `--clear`: launchers play their own pin again. Launchers
    read it again within minutes, without a release; one with the pack installed shows Update."""
    store = Path(args.store)
    catalog = read_catalog(store)
    if args.clear:
        catalog.pop("training", None)
        write_catalog(store, catalog)
        print("training: the launchers' own pin", flush=True)
        return
    if not re.fullmatch(r"[\w.+-]{1,40}", args.version or ""):
        raise SystemExit("--version: letters, digits and . _ + - (at most 40)")
    if args.zip:
        src = Path(args.zip)
        size = src.stat().st_size
        sha = sha256_file(src)
        name = re.sub(r"[^\w.+-]", "_", src.name)
        dest = store / "training" / name
        dest.parent.mkdir(parents=True, exist_ok=True)
        if src.resolve() != dest.resolve():
            shutil.copyfile(src, dest)
        entry = {"version": args.version, "file": f"training/{name}", "size": size, "sha256": sha}
    else:
        if not (args.url or "").startswith("https://") or not args.size or not re.fullmatch(r"[0-9a-f]{64}", args.sha256 or ""):
            raise SystemExit("--zip <file>, or --url https://... with --size and --sha256 (64 lowercase hex digits)")
        entry = {"version": args.version, "url": args.url, "size": args.size, "sha256": args.sha256}
    if entry["size"] <= 0 or entry["size"] > 16 * 1024 * 1024:
        raise SystemExit("the zip is empty or larger than 16 MiB (what launchers take)")
    catalog["training"] = entry
    write_catalog(store, catalog)
    print(f"training: {args.version} ({entry['size']} bytes, {entry['sha256'][:12]})", flush=True)


def set_icon(args) -> None:
    """A picture for a mod that players add themselves (it is no game of the catalog, or they have their own copy),
    told by its launcher file (the file itself, or its SHA-256), or by its card (`--card`, the card's root as
    DolphinTool sdhash gives it): two mods can boot with the same file, and then only the card tells them apart.
    Rules with a card are kept first: a launcher from before cards takes the first rule of each launcher."""
    store = Path(args.store)
    launcher = args.launcher.lower()
    if not re.fullmatch(r"[0-9a-f]{64}", launcher):
        launcher = sha256_file(Path(args.launcher))
    card = (args.card or "").lower()
    if card and not re.fullmatch(r"[0-9a-f]{64}", card):
        raise SystemExit("--card is a card's root: 64 hex digits (DolphinTool sdhash)")
    catalog = read_catalog(store)
    same = (lambda i: i.get("card") == card) if card else (lambda i: not i.get("card") and i.get("launcher") == launcher)
    icons = [i for i in catalog.get("icons", []) if not same(i)]
    if args.art:
        entry = {**({"card": card} if card else {}), "launcher": launcher,
                 **store_art(store, args.name or launcher[:12], args.art, args.cover)}
        if args.name:
            entry["name"] = args.name
        icons.append(entry)
    icons.sort(key=lambda i: 0 if i.get("card") else 1)
    catalog["icons"] = icons
    write_catalog(store, catalog)
    print(f"{args.name or launcher[:12]}: {'art/' + Path(icons[-1]['file']).name if args.art else 'no picture'}", flush=True)


def card_only(card: Path, args, release_dir: Path) -> tuple[Path, dict]:
    """A mod that is only an SD card (docs/design/sd-only-mods.md): a copy of its card without its homebrew, and the
    codes on it that the launcher has Dolphin install. Listed only after two players played it in sync."""
    sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "sdcard"))
    import card_codes  # noqa: E402 (tools/sdcard)

    if not args.sync_tested:
        raise SystemExit("a game without a launcher needs --sync-tested: the two-player sync test it passed")
    sets = card_codes.find_codesets(card_codes.open_image(card), args.disc)
    if not sets:
        raise SystemExit(f"{card} has no codes for {args.disc}: nothing would run the mod without a launcher")
    if args.codes >= len(sets):
        raise SystemExit(f"--codes {args.codes}: the card has {len(sets)} codeset(s): {[s.gct for s in sets]}")
    work = release_dir / "card.work"
    print(f"copying {card} to take its homebrew off", flush=True)
    shutil.copyfile(card, work)
    img = card_codes.open_image(work, writable=True)
    gone = card_codes.strip_homebrew(img)
    img.f.close()
    print(f"taken off: {', '.join(gone) or 'nothing'}", flush=True)
    (release_dir / "sync-test.txt").write_text(args.sync_tested + "\n", encoding="utf-8", newline="\n")
    codes = sets[args.codes]
    print(f"codes: {codes.gct} with {codes.config or 'no config'}", flush=True)
    return work, {"gct": codes.gct, "config": codes.config}


def publish(args) -> None:
    store = Path(args.store)
    card = Path(args.card)
    launcher = Path(args.launcher) if args.launcher else None
    release_dir = store / args.id / slug(args.release)
    if release_dir.exists():
        shutil.rmtree(release_dir)
    release_dir.mkdir(parents=True)
    codes = None
    if launcher:
        shutil.copyfile(launcher, release_dir / "launcher.bin")
    else:
        card, codes = card_only(card, args, release_dir)
    print(f"packing {card} ({card.stat().st_size / 1e9:.2f} GB)", flush=True)
    packed = pack_card(card, release_dir, args.part_bytes, lambda d, n: print(f"  {100 * d // n}%", flush=True))
    base = f"{args.id}/{slug(args.release)}/"
    entry = {
        "id": args.id,
        "name": args.name,
        "release": args.release,
        "disc": args.disc,
        # Without a launcher: launchers from before card codes leave the game out (they need one).
        **({"launcher": {
            "name": args.launcher_name or launcher.name,
            "file": base + "launcher.bin",
            "bytes": launcher.stat().st_size,
            "sha256": sha256_file(launcher),
        }} if launcher else {"cardCodes": codes}),
        "card": {
            "bytes": packed["bytes"],
            "chunkBytes": packed["chunkBytes"],
            "packedBytes": packed["packedBytes"],
            "index": {**packed["index"], "file": base + packed["index"]["file"]},
            "parts": [{**p, "file": base + p["file"]} for p in packed["parts"]],
        },
    }
    if args.dolphin_tool:
        entry["card"]["root"] = card_root(args.dolphin_tool, card, store / ".sdhash")
    catalog = read_catalog(store)
    previous = next((g for g in catalog["games"] if g["id"] == args.id), None)
    # Every older release stays (`releases`, newest first), for the replays played on it: the release this one
    # replaces goes there, with its card.files (made now when it has none), and this one shares their pieces.
    older: list[dict] = []
    if previous:
        older = list(previous.get("releases", []))
        if previous["release"] != args.release:
            ensure_files(store, previous, older, part_bytes=args.part_bytes)
            older = [release_entry(previous)] + [r for r in older if r["release"] != previous["release"]]
        older = [r for r in older if r["release"] != args.release]
    files = pack_files(card, store, base, known_pieces(store, older), args.part_bytes)
    entry["card"].update(files=files["files"], packs=files["packs"], download=files["download"])
    if older:
        entry["releases"] = older
    if not launcher:
        card.unlink()
    if args.art:
        entry["art"] = store_art(store, args.id, args.art, args.cover)
    if args.tagline:
        entry["tagline"] = args.tagline
    if previous and "art" in previous and "art" not in entry:
        entry["art"] = previous["art"]
    # The makers' save is the game's, not a release's (`games.py save`): a new release starts from it too.
    if previous and "save" in previous:
        entry["save"] = previous["save"]
    games = [g for g in catalog["games"] if g["id"] != args.id]
    position = catalog["games"].index(previous) if previous else len(games)
    games.insert(position, entry)
    write_catalog(store, {**catalog, "games": games})
    # The replaced release's card.index pack: only launchers from before card.files read it, and they only ever get
    # the newest release.
    if previous and previous["release"] != args.release and "index" in previous["card"]:
        old_dir = (store / previous["card"]["index"]["file"]).parent
        freed = 0
        for f in [*old_dir.glob("card.pack.*"), old_dir / "card.index"]:
            if f.exists():
                freed += f.stat().st_size
                f.unlink()
        print(f"{previous['release']}: its card.index pack deleted ({freed / 1e9:.2f} GB); kept as card.files", flush=True)
    print(
        f"published {args.name} {args.release}: card {packed['bytes'] / 1e9:.2f} GB -> {packed['packedBytes'] / 1e9:.2f} GB "
        f"in {len(packed['parts'])} part(s), {packed['seconds']} s; card.files: {files['newBytes'] / 1e9:.2f} GB of "
        f"new pieces ({files['download'] / 1e9:.2f} GB for a first install), {files['seconds']} s",
        flush=True,
    )


# ---------------------------------------------------------------------------------------------------------------
# A game's makers' downloads
# ---------------------------------------------------------------------------------------------------------------

# Zip methods the launcher unpacks (dolphin_install/src/remote_zip.rs): stored, deflate, Deflate64.
LAUNCHER_ZIP_METHODS = (0, 8, 9)


def range_get(url: str, first: int, last: int) -> tuple[int, bytes]:
    """(the file's size, bytes first..last) by one Range request; a page instead of the file (Google Drive's
    "Quota exceeded") is refused."""
    req = urllib.request.Request(url, headers={"User-Agent": UA, "Range": f"bytes={first}-{last}"})
    with urllib.request.urlopen(req, timeout=120) as r:
        if r.status != 206 or "text/html" in (r.headers.get("Content-Type") or ""):
            raise SystemExit(f"{url} does not answer Range requests with the file now (HTTP {r.status})")
        return int(r.headers["Content-Range"].split("/")[1]), r.read()


def remote_zip(url: str) -> tuple[int, dict[str, dict]]:
    """A zip's size and its entries, read from its end without downloading it: {name: {method, crc, packed,
    size}}."""
    size, _ = range_get(url, 0, 0)
    tail_start = max(0, size - (22 + 65535 + 20))
    _, tail = range_get(url, tail_start, size - 1)
    end = tail.rfind(b"PK\x05\x06")
    if end < 0:
        raise SystemExit(f"{url} is not a zip")
    count, dir_bytes, dir_offset = struct.unpack_from("<HII", tail, end + 10)
    if dir_offset == 0xFFFFFFFF or count == 0xFFFF or dir_bytes == 0xFFFFFFFF:
        locator = tail.rfind(b"PK\x06\x07", 0, end)
        record_offset = struct.unpack_from("<Q", tail, locator + 8)[0]
        _, record = range_get(url, record_offset, record_offset + 55)
        count, dir_bytes, dir_offset = struct.unpack_from("<QQQ", record, 32)
    if dir_offset >= tail_start:
        directory = tail[dir_offset - tail_start : dir_offset - tail_start + dir_bytes]
    else:
        _, directory = range_get(url, dir_offset, dir_offset + dir_bytes - 1)
    entries, at = {}, 0
    for _ in range(count):
        (_, _, _, _, method, _, _, crc, packed, unpacked, name_len, extra_len, comment_len, _, _, _, offset) = (
            struct.unpack_from("<IHHHHHHIIIHHHHHII", directory, at)
        )
        name = directory[at + 46 : at + 46 + name_len].decode("utf-8", "replace")
        extra = directory[at + 46 + name_len : at + 46 + name_len + extra_len]
        k = 0
        while k + 4 <= len(extra):
            field, field_len = struct.unpack_from("<HH", extra, k)
            if field == 1:  # zip64: the values that did not fit, in this order
                v = k + 4
                if unpacked == 0xFFFFFFFF:
                    unpacked = struct.unpack_from("<Q", extra, v)[0]
                    v += 8
                if packed == 0xFFFFFFFF:
                    packed = struct.unpack_from("<Q", extra, v)[0]
                    v += 8
                if offset == 0xFFFFFFFF:
                    offset = struct.unpack_from("<Q", extra, v)[0]
            k += 4 + field_len
        entries[name] = {"method": method, "crc": crc, "packed": packed, "size": unpacked, "offset": offset}
        at += 46 + name_len + extra_len + comment_len
    return size, entries


def crc32_of(chunks) -> int:
    crc = 0
    for data in chunks:
        crc = zlib.crc32(data, crc)
    return crc


def set_source(args) -> None:
    """Where players download a game from: its makers' zips (checked here against the published files, entry by
    entry) and whether our store serves it too (`backup`), not at all (`none`) or alone (`always`)."""
    store = Path(args.store)
    catalog = read_catalog(store)
    game = next((g for g in catalog["games"] if g["id"] == args.id), None)
    if not game:
        raise SystemExit(f"no game {args.id} in {store / 'catalog.json'}")
    if "launcher" not in game:
        raise SystemExit(f"{game['name']} has no launcher: our store serves it alone (its card without its homebrew)")
    release_dir = (store / game["card"]["index"]["file"]).parent
    base = game["card"]["index"]["file"].rsplit("/", 1)[0] + "/"
    if args.host != "always" and not args.official:
        raise SystemExit("--official <link> is needed unless the store serves the game alone (--host always)")
    sources = []
    launcher_crc = card_crc = None
    for link in args.official or []:
        url = direct_url(link)
        size, _ = range_get(url, 0, 0)
        if size == game["card"]["bytes"] and not url.lower().split("?")[0].endswith(".zip"):
            # The card itself as a plain file (vBrawl's release asset): the launcher fetches it chunk by chunk, and
            # its launcher file from our store.
            check_card_file(url, release_dir)
            sources.append({"kind": "card", "url": url, "bytes": size})
            print(f"{host_of(url)}: the card, {size / 1e9:.2f} GB", flush=True)
            continue
        size, entries = remote_zip(url)
        launcher_entry, card_entry = pick_entries(list(entries), args.launcher_entry, args.card_entry)
        le, ce = entries[launcher_entry], entries[card_entry]
        if le["size"] != game["launcher"]["bytes"] or ce["size"] != game["card"]["bytes"]:
            raise SystemExit(f"{link}: its launcher file or card is not the size of {game['name']} {game['release']}'s")
        for name, e in ((launcher_entry, le), (card_entry, ce)):
            if e["method"] not in LAUNCHER_ZIP_METHODS:
                raise SystemExit(f"{link}: {name} is packed with zip method {e['method']}, which the launcher can't unpack")
        if launcher_crc is None:
            launcher_crc = zlib.crc32((release_dir / "launcher.bin").read_bytes())
            print("checking the card against the archive's...", flush=True)
            card_crc = crc32_of(card_chunks(release_dir))
        if le["crc"] != launcher_crc or ce["crc"] != card_crc:
            raise SystemExit(f"{link}: its launcher file or card is not {game['name']} {game['release']}'s (CRC-32)")
        sources.append(
            {
                "kind": "zip",
                "url": url,
                "bytes": size,
                "launcher": launcher_entry,
                "card": card_entry,
                "downloadBytes": le["packed"] + ce["packed"],
            }
        )
        print(f"{host_of(url)}: {launcher_entry} and {card_entry}, {(le['packed'] + ce['packed']) / 1e9:.2f} GB", flush=True)
    if args.host == "none":
        if any(s["kind"] == "card" for s in sources):
            # A makers' card file has no launcher file beside it: ours stays. Launchers from before `card` sources
            # leave such a game out (half a store to them).
            if not (release_dir / "launcher.bin").exists():
                raise SystemExit(f"{release_dir} has no launcher.bin: publish the game again first")
            game["launcher"]["file"] = base + "launcher.bin"
        else:
            game["launcher"].pop("file", None)
        game["card"].pop("parts", None)
        game["card"].pop("packedBytes", None)
        # Its card.files stays (a makers' card file is fetched piece by piece against it); its packs are kept aside,
        # for when the store serves the game again and for the release's place in `releases` once it is replaced.
        if "packs" in game["card"]:
            game["card"]["unservedPacks"] = game["card"].pop("packs")
    else:
        if "unservedPacks" in game["card"]:
            game["card"]["packs"] = game["card"].pop("unservedPacks")
        # The store's files, as publish wrote them (also after a `none` took them out of the catalog).
        parts = sorted(release_dir.glob("card.pack.*"))
        if not parts or not (release_dir / "launcher.bin").exists():
            raise SystemExit(f"{release_dir} has no pack: publish the game again first")
        game["launcher"]["file"] = base + "launcher.bin"
        game["card"]["parts"] = [{"file": base + p.name, "bytes": p.stat().st_size} for p in parts]
        game["card"]["packedBytes"] = sum(p.stat().st_size for p in parts)
    if sources and args.host != "always":
        game["sources"] = sources
    else:
        game.pop("sources", None)
    write_catalog(store, catalog)
    served = {"none": "not served by our store", "backup": "our store as the backup", "always": "our store only"}[args.host]
    print(f"{game['name']} {game['release']}: {len(game.get('sources', []))} official download(s), {served}", flush=True)


def check_card_file(url: str, release_dir: Path) -> None:
    """The card file at `url` is the published card, chunk by chunk against its index (downloaded whole once)."""
    size, records = read_index((release_dir / "card.index").read_bytes())
    print(f"checking {host_of(url)}'s card against the index ({size / 1e9:.2f} GB)...", flush=True)
    req = urllib.request.Request(url, headers={"User-Agent": UA})
    with urllib.request.urlopen(req, timeout=120) as r:
        if "text/html" in (r.headers.get("Content-Type") or ""):
            raise SystemExit(f"{url} answers with a page, not the card")
        buffer = b""
        i = 0
        while i < len(records):
            want = min(CHUNK, size - i * CHUNK)
            while len(buffer) < want:
                piece = r.read(4 * 1024 * 1024)
                if not piece:
                    raise SystemExit(f"{url} ends at chunk {i} of {len(records)}")
                buffer += piece
            if chunk_hash(buffer[:want]) != records[i][0]:
                raise SystemExit(f"{url}: chunk {i} is not the published card's")
            buffer = buffer[want:]
            i += 1
        if buffer or r.read(1):
            raise SystemExit(f"{url} is longer than the card")


def host_of(url: str) -> str:
    return re.sub(r"^https?://([^/]+).*$", r"\1", url)


def entry_stream(url: str, entry: dict):
    """An entry of a zip on the web, unpacked as it downloads, in CHUNK-byte pieces (the last one shorter). The
    download goes on from where it stopped when the connection drops; the entry's CRC-32 is checked at its end."""
    _, header = range_get(url, entry["offset"], entry["offset"] + 29)
    if header[:4] != b"PK\x03\x04":
        raise SystemExit(f"{url}: the archive is damaged at an entry")
    name_len, extra_len = struct.unpack_from("<HH", header, 26)
    start = entry["offset"] + 30 + name_len + extra_len
    if entry["method"] not in (0, 8):
        raise SystemExit("this entry is packed with Deflate64 (zip method 9), which Python cannot unpack: "
                         "publish it from a copy unpacked with 7-Zip instead")
    inflater = zlib.decompressobj(-15) if entry["method"] == 8 else None
    got, crc, out_bytes, pending = 0, 0, 0, b""
    shown = time.time()
    while got < entry["packed"]:
        req = urllib.request.Request(url, headers={"User-Agent": UA, "Range": f"bytes={start + got}-{start + entry['packed'] - 1}"})
        try:
            with urllib.request.urlopen(req, timeout=120) as r:
                if r.status != 206:
                    raise SystemExit(f"{url} does not answer Range requests now (HTTP {r.status})")
                while piece := r.read(4 * 1024 * 1024):
                    got += len(piece)
                    data = inflater.decompress(piece) if inflater else piece
                    crc = zlib.crc32(data, crc)
                    out_bytes += len(data)
                    pending += data
                    while len(pending) >= CHUNK:
                        yield pending[:CHUNK]
                        pending = pending[CHUNK:]
                    if time.time() - shown > 30:
                        shown = time.time()
                        print(f"  {got / 1e6:.0f} of {entry['packed'] / 1e6:.0f} MB", flush=True)
        except (urllib.error.URLError, TimeoutError, ConnectionError) as e:
            print(f"  the download stopped ({e}); going on", flush=True)
            time.sleep(5)
    if inflater:
        data = inflater.flush()
        crc = zlib.crc32(data, crc)
        out_bytes += len(data)
        pending += data
    if pending:
        yield pending
    if out_bytes != entry["size"] or crc != entry["crc"]:
        raise SystemExit(f"{url}: the entry did not unpack whole ({out_bytes} bytes, CRC-32 {crc:08x})")


def mirror(args) -> None:
    """Our store's copy of a game made from its makers' download, which never passes through this computer's disk
    as a card: the entry is unpacked and packed as it downloads (for a store on a server: no upload). The game's
    launcher file and every chunk of its card are checked against what the catalog says before the catalog is
    changed to serve them."""
    store = Path(args.store)
    catalog = read_catalog(store)
    game = next((g for g in catalog["games"] if g["id"] == args.id), None)
    if not game or not game.get("sources") or "launcher" not in game:
        raise SystemExit(f"no game {args.id} with official downloads in {store / 'catalog.json'}")
    source = game["sources"][0]
    url = source["url"]
    size, entries = remote_zip(url)
    if size != source["bytes"] or source["launcher"] not in entries or source["card"] not in entries:
        raise SystemExit(f"{url} is not the archive the catalog names")
    le, ce = entries[source["launcher"]], entries[source["card"]]
    if ce["size"] != game["card"]["bytes"]:
        raise SystemExit(f"{url}: its card is not the size of the catalog's")
    base = f"{args.id}/{slug(game['release'])}/"
    release_dir = store / base
    release_dir.mkdir(parents=True, exist_ok=True)
    old_index = release_dir / "card.index"
    wanted = read_index(old_index.read_bytes())[1] if old_index.exists() else None
    launcher = b"".join(entry_stream(url, le))
    if hashlib.sha256(launcher).hexdigest() != game["launcher"]["sha256"]:
        raise SystemExit(f"{url}: its launcher file is not the catalog's")
    work = store / ".mirror" / args.id
    shutil.rmtree(work, ignore_errors=True)
    work.mkdir(parents=True)
    (work / "launcher.bin").write_bytes(launcher)
    print(f"packing {source['card']} from {host_of(url)} ({ce['packed'] / 1e9:.2f} GB)", flush=True)
    packed = pack_chunks(entry_stream(url, ce), ce["size"], work, args.part_bytes)
    if wanted is not None:
        made = read_index((work / "card.index").read_bytes())[1]
        if [r[0] for r in made] != [r[0] for r in wanted]:
            raise SystemExit("the card from the makers' download is not the one the catalog's index names")
    for old in release_dir.glob("card.pack.*"):
        old.unlink()
    for f in work.iterdir():
        f.replace(release_dir / f.name)
    shutil.rmtree(store / ".mirror", ignore_errors=True)
    game["launcher"]["file"] = base + "launcher.bin"
    game["card"]["chunkBytes"] = packed["chunkBytes"]
    game["card"]["packedBytes"] = packed["packedBytes"]
    game["card"]["index"] = {**packed["index"], "file": base + packed["index"]["file"]}
    game["card"]["parts"] = [{**p, "file": base + p["file"]} for p in packed["parts"]]
    write_catalog(store, catalog)
    print(
        f"{game['name']} {game['release']}: our copy made from {host_of(url)}, {packed['packedBytes'] / 1e9:.2f} GB "
        f"in {len(packed['parts'])} part(s), {packed['seconds']} s",
        flush=True,
    )


# ---------------------------------------------------------------------------------------------------------------
# A game's own save
# ---------------------------------------------------------------------------------------------------------------

# Where a mod's Dolphin keeps the save its game starts from, best first: the one Dolphin's netplay copies into every
# session (Sys/NetplaySave), the one it copies into the NAND at boot (Sys/Wii), and the User folder's NAND.
SAVE_ROOTS = ("sys/netplaysave/", "sys/wii/", "user/wii/", "wii/", "nand/")  # nand/: a Brawlback GameConfig
SAVE_NAME = re.compile(r"[a-z0-9][a-z0-9._-]{0,63}")
MAX_SAVE_FILES = 64
MAX_SAVE_BYTES = 64 * 1024 * 1024


def title_folder(disc: str) -> str:
    """A disc's save folder in a NAND: title/00010000/<its game ID's first four letters, in hex>."""
    return f"title/00010000/{disc[:4].encode('ascii').hex()}/data/"


def pick_save(names: list[str], disc: str) -> list[str]:
    """The save's files in a list of an archive's (or a folder's) names: the files of the first of SAVE_ROOTS that
    holds the disc's save. A file whose name is none the game writes (Cobalt's "collect.vff 2025-07-07 10_50_31",
    a copy someone kept) is left out."""
    folder = title_folder(disc)
    for root in SAVE_ROOTS:
        found = []
        for name in names:
            low = name.replace("\\", "/").lower()
            at = low.find(root + folder)
            # A file right in data/: a save has no folders, and an entry ending in / is one.
            rest = low[at + len(root + folder) :] if at >= 0 and (at == 0 or low[at - 1] == "/") else ""
            if rest and "/" not in rest:
                if SAVE_NAME.fullmatch(rest):
                    found.append(name)
                else:
                    print(f"left out of the save: {name}", flush=True)
        if found:
            return sorted(found, key=lambda n: Path(n).name.lower())
    return []


def remote_entries(url: str, entries: dict[str, dict], names: list[str], work: Path) -> list[tuple[str, bytes]]:
    """Small entries of a zip on the web, unpacked: by Python, or, packed with Deflate64 (which Python can't unpack),
    by 7-Zip from a zip of their own made of their packed bytes as they are in the archive."""
    if all(entries[n]["method"] in (0, 8) for n in names):
        return [(Path(n).name, b"".join(entry_stream(url, entries[n]))) for n in names]
    work.mkdir(parents=True, exist_ok=True)
    body, directory = bytearray(), bytearray()
    for n in names:
        e = entries[n]
        _, header = range_get(url, e["offset"], e["offset"] + 29)
        if header[:4] != b"PK\x03\x04":
            raise SystemExit(f"{url}: the archive is damaged at {n}")
        flags = struct.unpack_from("<H", header, 6)[0] & ~0x0008  # sizes in the headers here, no data descriptor
        name_len, extra_len = struct.unpack_from("<HH", header, 26)
        start = e["offset"] + 30 + name_len + extra_len
        packed = range_get(url, start, start + e["packed"] - 1)[1] if e["packed"] else b""
        raw_name = n.encode("utf-8")
        fields = (20, flags | 0x0800, e["method"], 0, 0, e["crc"], e["packed"], e["size"], len(raw_name))
        directory += struct.pack("<IHHHHHHIIIHHHHHII", 0x02014B50, 20, *fields, 0, 0, 0, 0, 0, len(body)) + raw_name
        body += struct.pack("<IHHHHHIIIHH", 0x04034B50, *fields, 0) + raw_name + packed
    end = struct.pack("<IHHHHIIH", 0x06054B50, 0, 0, len(names), len(names), len(directory), len(body), 0)
    small = work / "save.zip"
    small.write_bytes(bytes(body + directory + end))
    done = subprocess.run([seven_zip(), "e", "-y", "-sccUTF-8", "-bso0", "-bsp0", f"-o{work}", str(small)])
    if done.returncode != 0:
        raise SystemExit("7-Zip could not unpack the save")
    out = []
    for n in names:
        data = (work / Path(n).name).read_bytes()
        if len(data) != entries[n]["size"] or zlib.crc32(data) != entries[n]["crc"]:
            raise SystemExit(f"{url}: {n} did not unpack whole")
        out.append((Path(n).name, data))
    return out


def set_save(args) -> None:
    """The save a game starts from (the one its makers ship in their Dolphin, with their rules: items off, stock
    matches), taken out of their download: a link to a zip (read by Range requests), an archive here (7-Zip), or a
    folder (their Dolphin, unpacked). The store keeps it as one file, its files' bytes one after another, deflated;
    the catalog lists the files. File names are lower case: Brawl names its own files so, and a mod's Dolphin on
    Windows plays an upper-case copy only because its disk does not tell cases apart."""
    store = Path(args.store)
    catalog = read_catalog(store)
    game = next((g for g in catalog["games"] if g["id"] == args.id), None)
    if not game:
        raise SystemExit(f"no game {args.id} in {store / 'catalog.json'}")
    disc = game.get("disc", "RSBE01")
    source = args.source
    files: list[tuple[str, bytes]] = []
    if re.match(r"https?://", source):
        url = direct_url(source)
        _, entries = remote_zip(url)
        files = remote_entries(url, entries, pick_save(list(entries), disc), store / ".save" / args.id)
        shutil.rmtree(store / ".save", ignore_errors=True)
    elif Path(source).is_dir():
        src = Path(source)
        names = [str(p.relative_to(src)).replace("\\", "/") for p in src.rglob("*") if p.is_file()]
        files = [(Path(n).name, (src / n).read_bytes()) for n in pick_save(names, disc)]
    else:
        zip7 = seven_zip()
        listing = subprocess.run([zip7, "l", "-sccUTF-8", "-slt", "-ba", source], capture_output=True, text=True, encoding="utf-8", errors="replace")
        if listing.returncode != 0:
            raise SystemExit(f"7-Zip could not read {source}: {listing.stderr.strip() or listing.stdout.strip()[-300:]}")
        names = [line[7:] for line in listing.stdout.splitlines() if line.startswith("Path = ")]
        picked = pick_save(names, disc)
        work = store / ".save" / args.id
        shutil.rmtree(work, ignore_errors=True)
        work.mkdir(parents=True)
        if picked:
            done = subprocess.run([zip7, "e", "-y", "-sccUTF-8", "-bso0", "-bsp0", f"-o{work}", source, *picked])
            if done.returncode != 0:
                raise SystemExit("7-Zip could not unpack the save")
        files = [(Path(n).name, (work / Path(n).name).read_bytes()) for n in picked]
        shutil.rmtree(store / ".save", ignore_errors=True)
    if not files:
        raise SystemExit(f"no save of {disc} in {source} (looked in {', '.join(r + title_folder(disc) for r in SAVE_ROOTS)})")
    files = [(name.lower(), data) for name, data in files]
    names = [name for name, _ in files]
    if len(set(names)) != len(names) or len(files) > MAX_SAVE_FILES or not all(SAVE_NAME.fullmatch(n) for n in names):
        raise SystemExit(f"the save's file names are not ones the launcher takes: {names}")
    if "banner.bin" not in names:
        raise SystemExit(f"the save has no banner.bin: the game would take it for a broken save ({names})")
    raw = b"".join(data for _, data in files)
    if len(raw) > MAX_SAVE_BYTES:
        raise SystemExit(f"the save is {len(raw):,} bytes, more than a Wii game's save can be")
    deflater = zlib.compressobj(9, zlib.DEFLATED, -15)
    packed = deflater.compress(raw) + deflater.flush()
    digest = hashlib.sha256(packed).hexdigest()
    # Named by its hash: releases with the same save share the file, and a changed save has a new address.
    name = f"{args.id}/save-{digest[:12]}.bin"
    (store / args.id).mkdir(parents=True, exist_ok=True)
    (store / name).write_bytes(packed)
    game["save"] = {
        "file": name,
        "bytes": len(packed),
        "sha256": digest,
        "files": [{"name": n, "bytes": len(data)} for n, data in files],
    }
    write_catalog(store, catalog)
    print(f"{game['name']} {game['release']}: save of {len(files)} files ({len(raw):,} bytes) -> {name} ({len(packed):,} bytes)", flush=True)


def covers(args) -> None:
    """Discs' box art for the games list, by game ID, from GameTDB into the store (`covers/<ID>.png`): the launcher
    asks our store for them, never another site."""
    folder = Path(args.store) / "covers"
    folder.mkdir(parents=True, exist_ok=True)
    regions = {"E": "US", "P": "EN", "J": "JA", "K": "KO"}
    for game_id in args.ids:
        game_id = game_id.upper()
        if not re.fullmatch(r"[A-Z0-9]{6}", game_id):
            print(f"{game_id}: not a game ID")
            continue
        url = f"https://art.gametdb.com/wii/cover/{regions.get(game_id[3], 'US')}/{game_id}.png"
        try:
            req = urllib.request.Request(url, headers={"User-Agent": UA})
            with urllib.request.urlopen(req, timeout=30) as r:
                data = r.read()
            if data[:4] != bytes([0x89, 0x50, 0x4E, 0x47]):
                raise ValueError("not a picture")
            (folder / f"{game_id}.png").write_bytes(data)
            print(f"{game_id}: {len(data):,} bytes")
        except Exception as e:  # noqa: BLE001
            print(f"{game_id}: no cover ({e})")


def check(args) -> None:
    """Every game's card rebuilt from its pack and hashed, and every release's card from its card.files: the proof a
    published release is whole (the two of the newest release are the same card)."""
    store = Path(args.store)
    for game in read_catalog(store)["games"]:
        if args.id and game["id"] != args.id:
            continue
        out = store / ".check.raw"
        digests = []
        if "index" in game["card"] and game["card"].get("parts"):
            unpack_card((store / game["card"]["index"]["file"]).parent, out)
            digests.append(("card.index", out.stat().st_size, sha256_file(out)))
        for release in [game, *game.get("releases", [])]:
            card = {**release["card"], "packs": release["card"].get("packs", release["card"].get("unservedPacks", []))}
            if "files" not in card:
                continue
            unpack_files(store, card, out)
            digests.append((f"{release['release']} card.files", out.stat().st_size, sha256_file(out)))
        out.unlink(missing_ok=True)
        for what, size, digest in digests:
            note = "" if size == game["card"]["bytes"] or "card.files" in what and not what.startswith(game["release"]) else "  SIZE DIFFERS"
            print(f"{game['id']} {what}: {size:,} bytes, sha256 {digest}{note}", flush=True)
        newest = [d for w, _, d in digests if w == "card.index" or w == f"{game['release']} card.files"]
        if len(newest) == 2 and newest[0] != newest[1]:
            print(f"{game['id']} {game['release']}: card.index and card.files make DIFFERENT cards", flush=True)


# ---------------------------------------------------------------------------------------------------------------
# Serving a store for tests: a static file server that answers Range requests
# ---------------------------------------------------------------------------------------------------------------


class RangeHandler(http.server.SimpleHTTPRequestHandler):
    # Connections are kept open: a download is thousands of requests.
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):  # quiet
        pass

    def do_GET(self):
        path = Path(self.translate_path(self.path))
        if not path.is_file():
            return self.send_error(404)
        size = path.stat().st_size
        match = re.fullmatch(r"bytes=(\d+)-(\d*)", self.headers.get("Range", ""))
        first, last = 0, size - 1
        if match:
            first = int(match.group(1))
            last = min(int(match.group(2)), size - 1) if match.group(2) else size - 1
            if first >= size:
                self.send_response(416)
                self.send_header("Content-Range", f"bytes */{size}")
                return self.end_headers()
        self.send_response(206 if match else 200)
        self.send_header("Accept-Ranges", "bytes")
        self.send_header("Content-Length", str(last - first + 1))
        if match:
            self.send_header("Content-Range", f"bytes {first}-{last}/{size}")
        self.send_header("Content-Type", "application/json" if path.suffix == ".json" else "application/octet-stream")
        self.end_headers()
        with open(path, "rb") as f:
            f.seek(first)
            left = last - first + 1
            while left:
                piece = f.read(min(left, 1024 * 1024))
                if not piece:
                    break
                try:
                    self.wfile.write(piece)
                except (ConnectionError, OSError):
                    return
                left -= len(piece)


class StoreServer(http.server.ThreadingHTTPServer):
    daemon_threads = True

    def handle_error(self, request, client_address) -> None:
        # A launcher that cancels a download drops its connections: not worth a traceback each.
        if isinstance(sys.exc_info()[1], ConnectionError):
            return
        super().handle_error(request, client_address)


def serve(args) -> None:
    os.chdir(args.store)
    server = StoreServer((args.host, args.port), RangeHandler)
    print(f"serving {args.store} at http://{args.host}:{args.port}/catalog.json", flush=True)
    server.serve_forever()


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    sub = parser.add_subparsers(dest="command", required=True)

    f = sub.add_parser("fetch", help="get a build and unpack its launcher file and card")
    f.add_argument("source", help="a link (Google Drive file, GitHub asset, any direct link), an archive, or a folder")
    f.add_argument("folder")
    f.add_argument("--launcher", help="the launcher file's path in the archive (a pattern)")
    f.add_argument("--card", help="the card's path in the archive (a pattern)")
    f.add_argument("--no-launcher", action="store_true", help="the card alone: a mod that is only an SD card")

    p = sub.add_parser("publish", help="pack a launcher file and a card into the store")
    p.add_argument("--store", required=True)
    p.add_argument("--id", required=True)
    p.add_argument("--name", required=True)
    p.add_argument("--release", required=True)
    p.add_argument("--launcher", help="none: a mod that is only an SD card, its codes from the card")
    p.add_argument("--codes", type=int, default=0, help="without a launcher: which of the card's codesets (0: the first)")
    p.add_argument("--sync-tested", help="without a launcher: the two-player sync test it passed (kept in the store)")
    p.add_argument("--launcher-name", help="the launcher file's own name (it names the game's settings in Dolphin)")
    p.add_argument("--card", required=True)
    p.add_argument("--disc", default="RSBE01")
    p.add_argument("--art")
    p.add_argument("--cover", action="store_true", help="the picture is box art, not a logo")
    p.add_argument("--tagline")
    p.add_argument("--dolphin-tool", help="DolphinTool, for the card's root as rooms compare it")
    p.add_argument("--part-bytes", type=int, default=PART_BYTES)

    o = sub.add_parser("source", help="a game's makers' downloads, and whether our store serves it")
    o.add_argument("--store", required=True)
    o.add_argument("--id", required=True)
    o.add_argument(
        "--official",
        action="append",
        help="a zip of its makers (GitHub asset, Google Drive file), or their card itself as a plain file; tried in order",
    )
    o.add_argument("--launcher-entry", help="the launcher file's path in the zip (a pattern)")
    o.add_argument("--card-entry", help="the card's path in the zip (a pattern)")
    o.add_argument(
        "--host",
        required=True,
        choices=("none", "backup", "always"),
        help="our store: not at all (only card.index), behind the official downloads, or alone",
    )

    m = sub.add_parser("mirror", help="our store's copy of a game, made from its makers' download as it downloads")
    m.add_argument("--store", required=True)
    m.add_argument("--id", required=True)
    m.add_argument("--part-bytes", type=int, default=PART_BYTES)

    w = sub.add_parser("save", help="the save a game starts from, out of its makers' download")
    w.add_argument("--store", required=True)
    w.add_argument("--id", required=True)
    w.add_argument("source", help="a link to its makers' zip, an archive here, or their Dolphin's folder")

    n = sub.add_parser("files", help="a release's card.files (its card as files, sharing its older releases' pieces)")
    n.add_argument("--store", required=True)
    n.add_argument("--id", required=True)
    n.add_argument("--card", help="the card itself (else it is unpacked from the store's pack)")
    n.add_argument("--again", action="store_true", help="make it again (the newest release only: later ones share it)")
    n.add_argument("--part-bytes", type=int, default=PART_BYTES)

    c = sub.add_parser("check", help="rebuild every card from its pack and hash it")
    c.add_argument("--store", required=True)
    c.add_argument("--id")

    v = sub.add_parser("covers", help="put discs' box art in the store, by game ID")
    v.add_argument("--store", required=True)
    v.add_argument("ids", nargs="+")

    a = sub.add_parser("art", help="change a game's picture")
    a.add_argument("--store", required=True)
    a.add_argument("--id", required=True)
    a.add_argument("--art", required=True)
    a.add_argument("--cover", action="store_true", help="the picture is box art, not a logo")

    i = sub.add_parser("icon", help="a picture for a mod players add themselves, by its launcher file")
    i.add_argument("--store", required=True)
    i.add_argument("--launcher", required=True, help="the launcher file, or its SHA-256")
    i.add_argument("--card", help="the card's root: the rule is for this card only")
    i.add_argument("--art", help="the picture; without it the mod's picture is taken away")
    i.add_argument("--cover", action="store_true", help="the picture is box art, not a logo")
    i.add_argument("--name", help="what the mod is, for whoever reads the catalog")

    h = sub.add_parser("home", help="Home's game chips: the featured games, in order, and the ones in +N more")
    h.add_argument("--store", required=True)
    h.add_argument("--featured", required=True, help="ids, comma-separated, in order (pplus = Project+)")
    h.add_argument("--more", help="ids, comma-separated: chips that start in +N more")

    t = sub.add_parser("training", help="the training pack's build behind the lab button (P+ Training Mode)")
    t.add_argument("--store", required=True)
    t.add_argument("--version", help="its version, as players see it (v1.0.1-pre4)")
    t.add_argument("--zip", help="a local zip of its Project+/ files: copied beside the catalog")
    t.add_argument("--url", help="or the zip hosted elsewhere (https)")
    t.add_argument("--size", type=int, help="with --url: the zip's size in bytes")
    t.add_argument("--sha256", help="with --url: the zip's sha256")
    t.add_argument("--clear", action="store_true", help="no pin: launchers play their own")

    s = sub.add_parser("serve", help="serve the store with Range requests (tests)")
    s.add_argument("--store", required=True)
    s.add_argument("--port", type=int, default=8787)
    s.add_argument("--host", default="127.0.0.1", help="0.0.0.0 for other machines too (staging's Mac)")

    args = parser.parse_args()
    if args.command == "fetch":
        fetch(args.source, Path(args.folder), args.launcher, args.card, not args.no_launcher)
    elif args.command == "publish":
        publish(args)
    elif args.command == "source":
        set_source(args)
    elif args.command == "mirror":
        mirror(args)
    elif args.command == "save":
        set_save(args)
    elif args.command == "files":
        set_files(args)
    elif args.command == "check":
        check(args)
    elif args.command == "art":
        set_art(args)
    elif args.command == "icon":
        set_icon(args)
    elif args.command == "home":
        set_home(args)
    elif args.command == "training":
        set_training(args)
    elif args.command == "covers":
        covers(args)
    else:
        serve(args)


if __name__ == "__main__":
    main()
