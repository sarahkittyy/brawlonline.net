#!/usr/bin/env python3
"""Makes the two files the launcher gives a mod that has no Syringe (dolphin_mods/src/syringe_boot.rs):

    boot_codes.bin   boot.S as Gecko C2 codes (needs a clang with a PowerPC target: $CLANG, or LLVM's)
    sy_core.rel      Syringe's core, built from game-code/lib/Syriinge with the plugin's toolchain

    python tools/gamecode/syringe/build.py [--core]

boot_codes.bin goes into the mod's codeset, so its bytes are part of the build's key (server/config/games.json
`codes`): a change here is another code there. sy_core.rel is not part of a key; `--core` makes it anew.
"""
from __future__ import annotations

import os
import shutil
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
OUT = ROOT / "launcher" / "src-tauri" / "crates" / "dolphin_mods" / "src" / "syringe"


def sections(obj: bytes):
    """(address, code) of each `.hook<address>` section of an ELF32 object, big endian."""
    table = struct.unpack(">I", obj[32:36])[0]
    size, count, names = struct.unpack(">HHH", obj[46:52])
    all_ = [struct.unpack(">10I", obj[table + i * size:table + i * size + 40]) for i in range(count)]
    text = obj[all_[names][4]:all_[names][4] + all_[names][5]]
    for s in all_:
        name = text[s[0]:text.index(b"\0", s[0])].decode()
        if name.startswith(".hook"):
            yield int(name[5:], 16), obj[s[4]:s[4] + s[5]]


def c2(address: int, code: bytes) -> bytes:
    """A C2 code: whole lines of 8 bytes, whose last word the code handler makes the branch back."""
    if len(code) % 8 == 0:
        code += b"\x60\0\0\0"
    code += b"\0\0\0\0"
    return struct.pack(">II", 0xC2000000 | (address & 0x1FFFFFF), len(code) // 8) + code


def boot_codes() -> bytes:
    clang = os.environ.get("CLANG") or shutil.which("clang") or r"C:\Program Files\LLVM\bin\clang.exe"
    with tempfile.TemporaryDirectory() as d:
        obj = Path(d) / "boot.o"
        subprocess.run([clang, "--target=powerpc-unknown-elf", "-c", str(Path(__file__).with_name("boot.S")), "-o", str(obj)],
                       check=True)
        return b"".join(c2(a, c) for a, c in sections(obj.read_bytes()))


def core() -> bytes:
    game, tools = ROOT / "game-code", ROOT / "toolchains"
    llvm = next(tools.glob("kuribo-llvm-*")).as_posix()
    elf2rel = next(p for p in tools.glob("elf2rel-*/elf2rel*") if p.is_file()).as_posix()
    exe = ".exe" if os.name == "nt" else ""
    lib = game / "lib" / "Syriinge"
    env = dict(os.environ, TOPDIR=game.as_posix(), LIB=f"{game.as_posix()}/lib", SYRIINGE=lib.as_posix(),
               TOOLS=f"{game.as_posix()}/tools")
    # (whole each time: its second make trips over the first one's Windows paths in the .d files)
    subprocess.run(["make", "-s", "-C", lib.as_posix(), "clean"], check=True, env=env)
    subprocess.run(["make", "-C", lib.as_posix(), f"CC={llvm}/bin/clang{exe}", f"CXX={llvm}/bin/clang{exe}",
                    f"LD={llvm}/bin/ld.lld{exe}", f"ELF2REL={elf2rel}"], check=True, env=env)
    return (lib / "sy_core.rel").read_bytes()


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    made = {"boot_codes.bin": boot_codes()}
    if "--core" in sys.argv[1:]:
        made["sy_core.rel"] = core()
    for name, data in made.items():
        file = OUT / name
        same = file.exists() and file.read_bytes() == data
        file.write_bytes(data)
        print(f"{name}: {len(data)} bytes, {'as it was' if same else 'written'}")


if __name__ == "__main__":
    main()
