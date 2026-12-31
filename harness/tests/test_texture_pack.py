"""tools/games/texture_pack.py: the HD textures the launcher installs, out of a mod maker's folder."""
from __future__ import annotations

import importlib.util
import struct
import subprocess
import sys
import zipfile
import zlib
from pathlib import Path

TOOL = Path(__file__).resolve().parents[2] / "tools" / "games" / "texture_pack.py"
spec = importlib.util.spec_from_file_location("texture_pack", TOOL)
assert spec and spec.loader
texture_pack = importlib.util.module_from_spec(spec)
sys.modules["texture_pack"] = texture_pack
spec.loader.exec_module(texture_pack)

A, B = "tex1_8x8_00000000000000aa_14", "tex1_8x8_00000000000000bb_14"


def _chunk(kind: bytes, data: bytes) -> bytes:
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))


def _png(text: bytes = b"") -> bytes:
    head = _chunk(b"IHDR", struct.pack(">IIBBBBB", 1, 1, 8, 6, 0, 0, 0))
    return (texture_pack.PNG + head + (_chunk(b"tEXt", text) if text else b"")
            + _chunk(b"IDAT", zlib.compress(b"\0\1\2\3\4")) + _chunk(b"IEND", b""))


def test_dolphins_choice_of_two_with_one_name() -> None:
    names = [f"b/{A}.png", f"a/x/{A}.dds", f"{B}_arb.png", f"z/{B}.png", "a/Fit.pac", "a/tex1_8x8_00000000000000cc_14 - Copy.png"]
    assert texture_pack.chosen(names) == [f"a/x/{A}.dds", f"{B}_arb.png"]


def test_a_makers_folder_becomes_a_pack(tmp_path: Path) -> None:
    source, out, again = tmp_path / "RSBE01.zip", tmp_path / "pack.zip", tmp_path / "again.zip"
    with zipfile.ZipFile(source, "w") as z:
        z.writestr(f"Co/CSP/Sora/renders/deep/{A}.png", _png(b"File\0C:\\Users\\somebody\\a.blend"))
        z.writestr(f"{B}.dds", b"DDS " + bytes(5000))
        z.writestr("Co/setup.exe", b"MZ")
    for to in (out, again):
        printed = subprocess.run([sys.executable, "-I", str(TOOL), str(source), str(to)], capture_output=True, text=True, check=True).stdout
    assert out.read_bytes() == again.read_bytes()
    with zipfile.ZipFile(out) as z:
        assert z.testzip() is None and sorted(z.namelist()) == [f"Co/CSP/{A}.png", f"{B}.dds"]
        assert z.read(f"Co/CSP/{A}.png") == _png()
        want = texture_pack.listing([(i.filename, i.CRC, i.file_size) for i in z.infolist()])
    assert f"size: {out.stat().st_size}\n" in printed and f"listing: {want}\n" in printed
