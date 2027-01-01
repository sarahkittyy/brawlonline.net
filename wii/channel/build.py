"""Packs the Wii Menu channel: the pictures, a silent sound and the program, as channel.wad. build.sh runs it.

    python3 build.py forwarder.dol channel.wad

From seiiimy/brawl-online-wii (channel/wad/build.py), by Seimy. base.bin has what every channel needs and none of ours
replaces: the certificates, ticket, title record and banner header of the Open Shop Channel's forwarder (their
base.wad, without its contents). layout.bin is the banner around its three pictures, which are the app's opening
(wii/art/opening.bin), so that they are in the repository once."""
from __future__ import annotations

import hashlib
import os
import struct
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
TITLE = b"BOWI"                                  # Seimy's: a Wii with their channel gets this one in its place
VERSION = 3                                      # raise it with every change: the app offers it when it has a newer one
IOS = 58
NAME = "Brawl Online"
COMMON = bytes.fromhex("ebe42a225e8593e448d9c5457381aaf7")
CERTS, TICKET, RECORD, HEADER = 0xA00, 0x2A4, 0x1E4, 1728          # base.bin's four parts
PICTURES = ((2016, 524288), (526368, 76832), (603264, 209920))     # where banner.u8 has the opening's


def sha1(b: bytes) -> bytes:
    return hashlib.sha1(b).digest()


def align(n: int, to: int = 64) -> int:
    return (n + to - 1) & -to


def pad(b: bytes, n: int = 64) -> bytes:
    return b + bytes(-len(b) % n)


def aes(b: bytes, key: bytes, iv: bytes, *, back: bool = False) -> bytes:
    return subprocess.run([os.environ.get("OPENSSL", "openssl"), "enc", "-d" if back else "-e", "-aes-128-cbc", "-nopad",
                           "-K", key.hex(), "-iv", iv.ljust(16, b"\0").hex()], input=b, check=True, stdout=subprocess.PIPE).stdout


def unpack(d: bytes) -> bytes:
    size = int.from_bytes(d[5:8], "little")
    out, i = bytearray(), 8
    while len(out) < size:
        flags = d[i]
        i += 1
        for bit in range(7, -1, -1):
            if len(out) >= size:
                break
            if flags >> bit & 1:
                v = d[i] << 8 | d[i + 1]
                i += 2
                for _ in range(3 + (v >> 12)):
                    out.append(out[-1 - (v & 4095)])
            else:
                out.append(d[i])
                i += 1
    return bytes(out)


def pack(a: bytes) -> bytes:
    """LZ77 type 10, the Wii Menu's format."""
    out, last, j, n = bytearray(b"LZ77\x10" + len(a).to_bytes(3, "little")), {}, 0, len(a)
    while j < n:
        at = len(out)
        out.append(0)
        for bit in range(7, -1, -1):
            if j >= n:
                break
            p = last.get(a[j:j + 3]) if j + 3 <= n else None
            size = 0
            if p is not None and 2 <= j - p <= 4096:
                while size < 18 and j + size < n and a[p + size] == a[j + size]:
                    size += 1
            if size >= 3:
                out[at] |= 1 << bit
                v = (size - 3) << 12 | (j - p - 1)
                out += bytes((v >> 8, v & 255))
            else:
                out.append(a[j])
                size = 1
            for k in range(j, j + size):
                last[a[k:k + 3]] = k
            j += size
    return pad(bytes(out), 4)


def imd5(b: bytes) -> bytes:
    return b"IMD5" + struct.pack(">I8x", len(b)) + hashlib.md5(b).digest() + b


def banner_u8() -> bytes:
    """The banner's archive: layout.bin with the opening's pictures in their places."""
    layout, art = (HERE / "layout.bin").read_bytes(), (HERE.parent / "art/opening.bin").read_bytes()
    out, at, used = bytearray(), 0, 0
    for place, size in PICTURES:
        n = place - len(out)
        out += layout[at:at + n] + art[used:used + size]
        at, used = at + n, used + size
    assert (at, used, out[:4]) == (len(layout), len(art), b"U\xaa8-")
    return bytes(out)


def silence() -> bytes:
    """Half a second of nothing, as the Wii Menu takes a channel's sound (BNS: DSP ADPCM, one channel, 32 kHz)."""
    frames = 1143                                # of 8 bytes, 14 samples each
    info = struct.pack(">BBBBHHIIII", 0, 0, 1, 0, 32000, 0, 0, frames * 14, 0x18, 0)
    info += struct.pack(">I", 0x1C) + struct.pack(">III", 0, 0x28, 0) + bytes(48)
    info, data = b"INFO" + struct.pack(">I", 8 + len(info)) + info, b"DATA" + struct.pack(">I", 8 + frames * 8) + bytes(frames * 8)
    head = struct.pack(">4sHHIHHIIII", b"BNS ", 0xFEFF, 0x0100, 32 + len(info) + len(data), 32, 2,
                       32, len(info), 32 + len(info), len(data))
    return head + info + data


def first_content(header: bytes) -> bytes:
    """Content 0: the header (names, unpacked sizes, MD5), then banner.bin, icon.bin and sound.bin."""
    head = bytearray(header)
    assert head[128:132] == b"IMET" and head[1600:1604] == b"U\xaa8-"
    table = 1600 + 32
    count = struct.unpack(">I", head[table + 8:table + 12])[0]
    names, parts, at, raw = table + 12 * count, [], HEADER, {}
    archives = {"banner.bin": banner_u8(), "icon.bin": (HERE / "icon.u8").read_bytes()}
    for i in range(1, count):
        node = table + 12 * i
        if head[node]:
            continue
        off = names + int.from_bytes(head[node + 1:node + 4], "big")
        name = bytes(head[off:head.index(0, off)]).decode()
        if name == "sound.bin":
            data, raw[name] = imd5(silence()), len(silence())
        else:
            packed = pack(archives[name])
            assert unpack(packed) == archives[name]
            data, raw[name] = imd5(packed), len(archives[name])
        struct.pack_into(">II", head, node + 4, at - 1600, len(data))
        parts.append(pad(data, 32))
        at += len(parts[-1])
    struct.pack_into(">3I", head, 140, raw["icon.bin"], raw["banner.bin"], raw["sound.bin"])
    head[156:156 + 840] = NAME.encode("utf-16-be").ljust(84, b"\0") * 10
    head[1584:1600] = bytes(16)
    head[1584:1600] = hashlib.md5(head[64:1600]).digest()
    return bytes(head) + b"".join(parts)


def check_program(dol: bytes) -> bytes:
    """IOS starts the program at 0x3400 with address translation off: a code section has to begin there (stub.S)."""
    h = struct.unpack(">57I", dol[:228])
    starts = {h[18 + i] & 0x3FFFFFFF for i in range(7) if h[36 + i]}
    assert 0x3400 in starts, [hex(s) for s in starts]
    assert all((h[i] | h[18 + i] | h[36 + i]) % 32 == 0 for i in range(18) if h[36 + i]), "sections must be 32-byte aligned"
    return dol


def contents(wad: bytes) -> tuple[bytes, bytes, list[bytes]]:
    """The ticket, the title record and the contents of a WAD, each checked with the record's hash."""
    h, _, cert, crl, tik, tmd, _, _ = struct.unpack(">8I", wad[:32])
    t = align(h) + align(cert) + align(crl)
    m = t + align(tik)
    at = m + align(tmd)
    ticket, title, apps = wad[t:t + tik], wad[m:m + tmd], []
    key = aes(ticket[0x1BF:0x1CF], COMMON, ticket[0x1DC:0x1E4], back=True)
    for i in range(struct.unpack(">H", title[0x1DE:0x1E0])[0]):
        r = title[0x1E4 + 36 * i:0x208 + 36 * i]
        size = struct.unpack(">Q", r[8:16])[0]
        d = aes(wad[at:at + align(size, 16)], key, r[4:6], back=True)[:size]
        assert sha1(d) == r[16:36], f"content {i}"
        apps.append(d)
        at += align(size)
    assert at == len(wad)
    return ticket, title, apps


def unsigned(b: bytearray, counter: int) -> None:
    """No signature, and a hash that starts with 0: what an IOS patched for homebrew takes (wii/app/ios_access.h)."""
    b[4:260] = bytes(256)
    for i in range(65536):
        struct.pack_into(">H", b, counter, i)
        if not sha1(b[320:])[0]:
            return
    raise SystemExit("no counter found")


def main(program: Path, out: Path) -> None:
    base = (HERE / "base.bin").read_bytes()
    assert len(base) == CERTS + TICKET + RECORD + HEADER
    certs, ticket = base[:CERTS], bytearray(base[CERTS:CERTS + TICKET])
    title = bytearray(base[CERTS + TICKET:-HEADER]) + bytes(2 * 36)
    key = aes(ticket[0x1BF:0x1CF], COMMON, ticket[0x1DC:0x1E4], back=True)
    tid = struct.pack(">I", 0x10001) + TITLE
    ticket[0x1DC:0x1E4] = tid
    ticket[0x1BF:0x1CF] = aes(key, COMMON, tid)
    title[0x184:0x18C] = struct.pack(">Q", 1 << 32 | IOS)
    title[0x18C:0x194] = tid
    struct.pack_into(">I", title, 0x194, 1)
    struct.pack_into(">H", title, 0x19C, 3)      # region free
    struct.pack_into(">I", title, 0x1D8, 3)      # hardware access (AHB, disc video), as <ahb_access/> in Homebrew Channel
    struct.pack_into(">HHH", title, 0x1DC, VERSION, 2, 1)
    data = b""
    for i, app in enumerate((first_content(base[-HEADER:]), check_program(program.read_bytes()))):
        struct.pack_into(">IHHQ20s", title, RECORD + 36 * i, i, i, 1, len(app), sha1(app))
        data += pad(aes(pad(app, 16), key, struct.pack(">H", i)))
    unsigned(title, 0x1D4)
    unsigned(ticket, 0x1F2)
    head = struct.pack(">I2sH6I", 32, b"Is", 0, len(certs), 0, len(ticket), len(title), len(data), 0)
    wad = pad(head) + pad(certs) + pad(bytes(ticket)) + pad(bytes(title)) + data
    contents(wad)
    out.write_bytes(wad)
    print(f"{out}: version {VERSION}, {len(wad)} bytes, {hashlib.sha256(wad).hexdigest()}")


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
