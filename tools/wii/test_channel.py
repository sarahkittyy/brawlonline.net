"""The Wii Menu channel that the app carries (wii/channel/channel.wad): what the app and the Wii Menu need of it.
python -m pytest tools/wii/test_channel.py   Needs openssl."""
import hashlib
import importlib.util
import struct
import sys
from pathlib import Path

CHANNEL = Path(__file__).resolve().parents[2] / "wii/channel"
sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("wii_channel_build", CHANNEL / "build.py")
build = importlib.util.module_from_spec(spec)
spec.loader.exec_module(build)
WAD = (CHANNEL / "channel.wad").read_bytes()
TICKET, TITLE, APPS = build.contents(WAD)        # checks each content's hash


def test_title():
    assert struct.unpack(">Q", TITLE[0x184:0x18C])[0] == 1 << 32 | 58
    assert TITLE[0x18C:0x194] == TICKET[0x1DC:0x1E4] == b"\0\1\0\1BOWI"
    assert struct.unpack(">I", TITLE[0x1D8:0x1DC])[0] == 3           # without it Project+'s loader gets no USB drive
    assert struct.unpack(">HHH", TITLE[0x1DC:0x1E2]) == (build.VERSION, 2, 1)   # a change without a new VERSION reaches nobody
    for part in (TITLE, TICKET):
        assert part[4:260] == bytes(256) and hashlib.sha1(part[320:]).digest()[0] == 0


def test_sizes_the_app_reads():
    """wii/app/channel.h `layout`: no room for a part it does not expect."""
    head = struct.unpack(">8I", WAD[:32])
    assert head[0] == 32 and head[3] == 0 and head[7] == 0
    assert head[5] == len(TITLE) == 0x1E4 + 36 * len(APPS)


def test_pictures_and_sound():
    """A broken banner stops the Wii Menu itself, so each part is read back as the Wii Menu does."""
    first = APPS[0]
    assert first[128:132] == b"IMET"
    assert hashlib.md5(first[64:1584] + bytes(16)).digest() == first[1584:1600]
    table = 1600 + 32
    count = struct.unpack(">I", first[table + 8:table + 12])[0]
    names, parts = table + 12 * count, {}
    for i in range(1, count):
        kind, at, size = first[table + 12 * i], *struct.unpack(">II", first[table + 12 * i + 4:table + 12 * i + 12])
        off = names + int.from_bytes(first[table + 12 * i + 1:table + 12 * i + 4], "big")
        if not kind:
            parts[first[off:first.index(0, off)].decode()] = first[1600 + at:1600 + at + size]
    for data in parts.values():
        assert data[:4] == b"IMD5" and struct.unpack(">I", data[4:8])[0] == len(data) - 32
        assert hashlib.md5(data[32:]).digest() == data[16:32]
    # The same pictures as the app's opening, its icon and the music: else channel.wad was not built again.
    banner, icon = build.unpack(parts["banner.bin"][32:]), build.unpack(parts["icon.bin"][32:])
    assert banner == build.banner_u8() and icon == (CHANNEL / "icon.u8").read_bytes()
    assert parts["sound.bin"][32:] == build.music()
    assert struct.unpack(">3I", first[140:152]) == (len(icon), len(banner), len(build.music()))


def test_program():
    program = build.check_program(APPS[1])
    assert b"/apps/brawl-wii-check/boot.dol" in program
