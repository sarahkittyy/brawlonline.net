"""Runs a piece of C on the Wii of the test bench, at once and without a new build: for trying what its memory and its
processor really do. The game keeps running next to it.

    from bench_try import Try
    t = Try(bench.link(), "copy.c")         # compiled in WSL for the place it gets in the console's memory
    t("copy", 4, 32)                        # unsigned copy(unsigned, ...): up to four numbers in, one out

Uncompiled extras for the C file: BUFFER, the address of `room` bytes of the second memory that are the file's own.
"""
from __future__ import annotations

import atexit
import subprocess
import tempfile
from pathlib import Path
from typing import Any

import bench

ALLOC, FREE, LARGEST, TABLE = 0x800249E4, 0x8002632C, 0x8002606C, 0x80494958
KIT = "~/wii2586/sdk/devkitPPC/bin/powerpc-eabi-"
CODE = 0x8000


class Try:
    def __init__(self, console: Any, source: str | Path, room: int = 0x80000) -> None:
        self.c = c = console
        self.block = 0
        for heap in range(1, 0x47):
            pool, size = (c.read_u32(TABLE + 16 * heap + 4 * k) for k in (1, 2))
            if size >= room + CODE and pool >> 28 == 9 and c.run(LARGEST, pool) > room + CODE + 0x10000:
                self.block = c.run(ALLOC, heap, room + CODE + 4096)
                if self.block:
                    break
        if not self.block:
            raise SystemExit("No room on the console here")
        atexit.register(self.close)              # a block left behind, and the game's next change of scene waits for ever
        self.load(Path(source))

    def load(self, source: Path) -> None:
        c = self.c
        base = (self.block + 4095) & ~4095
        self.buffer = base + CODE
        with tempfile.TemporaryDirectory(dir=bench.DIR) as d:
            here, src = bench.wsl_path(Path(d)), bench.wsl_path(Path(source))
            script = (f"cd {here} && {KIT}gcc -O2 -mcpu=750 -mhard-float -msdata=none -ffreestanding -fno-builtin -nostdlib "
                      f"-Wl,-Ttext={base:#x} -Wl,-e,0 -DBUFFER={self.buffer:#x}u -o a.elf {src} && {KIT}objcopy -O binary a.elf a.bin && {KIT}nm a.elf")
            out = subprocess.run(["wsl", "-d", "Arch", "bash", "-c", script], capture_output=True, text=True)
            if out.returncode:
                raise SystemExit(out.stderr)
            self.at = {n: int(a, 16) for a, _k, n in (line.split() for line in out.stdout.splitlines() if len(line.split()) == 3)}
            code = (Path(d) / "a.bin").read_bytes()
        if len(code) > CODE:
            raise SystemExit("Too much code")
        c.write_mem(base, code)

    def __call__(self, name: str, *args: int, timeout: float = 10) -> int:
        return int(self.c.run(self.at[name], *args, timeout=timeout))

    def close(self) -> None:
        if self.block:
            self.c.run(FREE, self.block)
            self.block = 0
