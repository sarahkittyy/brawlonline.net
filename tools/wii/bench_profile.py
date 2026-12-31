"""Where a console's time goes: bench.cpp looks a few thousand times a second at what runs, this names it.

Names: the plugin's and its blocks' from the .elf files of the build (bench.py keeps them for each plugin), the game's
own program from a symbol map (run/staging/wii/dol.map, made with Dolphin's signatures; else the few names in
game-code). The game's modules have none: `sora_melee+0x1234` is the start of the function, for a disassembler.
"""
from __future__ import annotations

import bisect
import re
import struct
import sys
import time
from collections import Counter
from pathlib import Path
from typing import Any

import modules
import reltool

ROOT = Path(__file__).resolve().parents[2]
MODULES = 0x800030C8                      # OSModuleInfo list
PLUGIN, LOADER = 20560, 20561
IDLE = "(nothing to do)"
# What the signatures behind dol.map have no name for.
NAMED = {0x801E0A80: "SelectThread", 0x801DCF24: "OSEnableInterrupts"}


class Names:
    def __init__(self, c: Any, base: Path) -> None:
        self.c, self.base = c, base
        self.starts: list[int] = []
        self.entries: list[tuple[int, int, str, str]] = []     # start, end, group, name
        # Code without names: Project+'s own codes and their handler, then the game's modules.
        self.areas: list[tuple[int, int, str]] = [(0x80001800, 0x80003000, "code handler"), (0x80560000, 0x80580000, "P+ codes")]
        self.code: dict[int, bytes] = {}
        found: list[tuple[int, int, str, str]] = []
        dol = base / "dol.map"
        lines = dol.read_text(errors="replace").splitlines() if dol.exists() else \
            (ROOT / "game-code/lib/BrawlHeaders/RSBE01.lst").read_text(errors="replace").splitlines()
        at = sorted({int(m[1], 16): m[2] for m in (re.match(r"([0-9A-Fa-f]{8}): ?(\S+)", x) for x in lines) if m}.items())
        for (a, name), (b, _n) in zip(at, at[1:] + [(at[-1][0] + 256, "")]):
            if 0x80004000 <= a < 0x80406800:
                found.append((a, min(b, a + 0x4000), "game", NAMED.get(a, name)))
        elfs = self.plugin_elfs(base)
        m = c.read_u32(MODULES)
        self.sections: dict[int, list[tuple[int, int]]] = {}
        for _ in range(64):
            if not m:
                break
            mid, following, _prev, n, table = struct.unpack(">5I", c.read_mem(m, 20))
            s = [(a, size) for a, size in struct.iter_unpack(">II", c.read_mem(table, 8 * n))]
            self.sections[mid] = s
            if mid == PLUGIN and elfs:
                found += self.of(reltool.Elf(elfs / "PPOnlineMain.elf"), [a & ~3 for a, _z in s], "plugin")
            else:
                known = modules.NAMES.get(mid, f"module{mid}").strip("?")
                self.areas += [(a & ~3, (a & ~3) + z, known) for a, z in s if a & 1 and z]
            m = following
        if elfs and PLUGIN in self.sections:
            main = reltool.Elf(elfs / "PPOnlineMain.elf")
            place = [a & ~3 for a, _z in self.sections[PLUGIN]]

            def pointer(name: str) -> int:
                s = next((s for s in main.symbols if s.name == name), None)
                return c.read_u32(place[s.shndx] + s.value) if s else 0
            # The blocks' own loader puts them one behind the other, as they are in the file (block.cpp, rb_load.cpp).
            for elf, base_of in (("PPOnlineRollback", "block__Q33wii2rb0"), ("PPOnlineRooms", None), ("PPOnlineChat", None)):
                start = pointer(base_of) if base_of else self.block_of(main, place, elf)
                if start and (elfs / f"{elf}.elf").exists():
                    e = reltool.Elf(elfs / f"{elf}.elf")
                    found += self.of(e, [start + o for o in self.offsets(elfs / "PPOnline.rel", e)], elf[8:].lower())
        found.sort()
        self.entries = found
        self.starts = [f[0] for f in found]

    def plugin_elfs(self, base: Path) -> Path | None:
        """The .elf files of the plugin that runs: the one whose code is in memory."""
        m = self.c.read_u32(MODULES)
        for _ in range(64):
            if not m:
                return None
            mid, following, _prev, n, table = struct.unpack(">5I", self.c.read_mem(m, 20))
            if mid == PLUGIN:
                sizes = [z for _a, z in struct.iter_unpack(">II", self.c.read_mem(table, 8 * n))]
                for d in sorted((base / "names").glob("*"), key=lambda p: -int(p.name)):
                    e = reltool.Elf(d / "PPOnlineMain.elf")
                    if e.sizes[1] == sizes[1] and e.sizes[4:6] == sizes[4:6]:
                        return d
                return None
            m = following
        return None

    def variable(self, prefix: str) -> int:
        """Where a variable of the plugin is, by the start of its linker name; 0: none."""
        elfs = self.plugin_elfs(self.base)
        if not elfs:
            return 0
        s = next((s for s in reltool.Elf(elfs / "PPOnlineMain.elf").symbols if s.name.startswith(prefix)), None)
        return (self.sections[PLUGIN][s.shndx][0] & ~3) + s.value if s else 0

    def block_of(self, main: Any, place: list[int], elf: str) -> int:
        """`Code.base` of the block (block.h) in its loader's static."""
        want = "loaded__Q33wii9roomsCode0" if elf.endswith("Rooms") else "loaded__Q33wii4chat0"
        s = next((s for s in main.symbols if s.name == want), None)
        return self.c.read_u32(place[s.shndx] + s.value + 4) if s else 0

    @staticmethod
    def offsets(rel: Path, e: Any) -> list[int]:
        """Where each section is from a block's start: the REL inside PPOnline.rel with this .elf's section sizes."""
        raw = rel.read_bytes()
        for at in range(0, len(raw) - 0x50, 32):
            n, off = struct.unpack_from(">I", raw, at + 12)[0], struct.unpack_from(">I", raw, at + 16)[0]
            if n == len(e.sizes) and 0x40 <= off < 0x100 and at + off + 8 * n < len(raw):
                table = [struct.unpack_from(">II", raw, at + off + 8 * i) for i in range(n)]
                if table[1][1] == e.sizes[1] and table[1][1]:
                    end = max((o & ~3) + z for o, z in table if o)
                    # A block's zeroed memory is behind its whole file, whose end has the relocations (rb_load.cpp).
                    tag = raw.find(struct.pack(">I", at), at + end)
                    while tag >= 0 and (tag % 16 != 4 or not end <= struct.unpack_from(">I", raw, tag + 4)[0] <= tag - at):
                        tag = raw.find(struct.pack(">I", at), tag + 1)
                    if tag >= 0:
                        end = struct.unpack_from(">I", raw, tag + 4)[0]
                    return [(o & ~3) if o else (end + 31) & ~31 for o, _z in table]
        return [0] * len(e.sizes)

    @staticmethod
    def of(e: Any, place: list[int], group: str) -> list[tuple[int, int, str, str]]:
        return [(place[s.shndx] + s.value, place[s.shndx] + s.value + s.size, group, s.name.split("__")[0] + scope(s.name))
                for s in e.symbols if s.size and s.shndx == 1 and place[1]]

    def __call__(self, pc: int) -> tuple[str, str]:
        i = bisect.bisect_right(self.starts, pc) - 1
        if i >= 0 and self.entries[i][0] <= pc < self.entries[i][1]:
            return self.entries[i][2], self.entries[i][3]
        for a, b, name in self.areas:
            if a <= pc < b:
                return name, f"{name}+{self.function(pc, a) - a:#x}"
        return "?", f"{pc & ~0xFFF:08x}"

    def function(self, pc: int, low: int) -> int:
        """The start of the function around `pc`: the last `stwu r1,-n(r1)` before it, read from the console once."""
        page = pc & ~0x3FF
        for p in range(page, max(low, page - 0x4000) - 1, -0x400):
            if p not in self.code:
                self.code[p] = self.c.read_mem(p, 0x400)
            words = struct.unpack(">256I", self.code[p])
            for k in range((pc - p) // 4 if p == page else 255, -1, -1):
                if words[k] >> 16 == 0x9421 and words[k] & 0x8000:
                    return p + 4 * k
        return page


def scope(name: str) -> str:
    """`play__Q33wii2rb0Fv`: of what, in brackets."""
    m = re.search(r"__Q\d((?:\d+[A-Za-z_]\w*?)+?)(?:F|C|$|\d*$)", name)
    parts = re.findall(r"(\d+)([A-Za-z_]\w*)", name.split("__", 1)[1]) if "__" in name else []
    out = []
    if m and parts:
        rest = re.sub(r"^Q\d", "", name.split("__", 1)[1])
        while (x := re.match(r"(\d+)", rest)) and int(x[1]):
            n = int(x[1])
            word = rest[len(x[1]):len(x[1]) + n]
            if len(word) < n:
                break
            out.append(word)
            rest = rest[len(x[1]) + n:]
    return f" ({'::'.join(out)})" if out else ""


def take(c: Any, seconds: float, rate: int) -> tuple[list[tuple[int, int, bool]], int]:
    """(where, called from, in a frame that was played again) for `seconds`; and how many looks were missed here."""
    from ppharness.wii_console import LOOK, SAMPLES
    c.profile(rate)
    s = c.state()
    ring, seen, lost, out = s["samples"], s["taken"], 0, []
    end = time.monotonic() + seconds
    try:
        while time.monotonic() < end:
            time.sleep(min(0.4, SAMPLES / rate / 4))
            taken = c.state()["taken"]
            new = (taken - seen) & 0xFFFFFFFF
            if new > SAMPLES - 64:
                lost += new - (SAMPLES - 64)
                seen, new = taken - (SAMPLES - 64), SAMPLES - 64
            i = seen % SAMPLES
            first = min(new, SAMPLES - i)
            raw = c.read_mem(ring + LOOK * i, LOOK * first) + (c.read_mem(ring, LOOK * (new - first)) if new > first else b"")
            out += [(w[0] & ~3, w[1], bool(w[0] & 1), w[2:]) for w in struct.iter_unpack(f">{LOOK // 4}I", raw)]
            seen = taken
    finally:
        c.profile(0)
    return out, lost


def table(names: Names, looks: list[tuple[int, int, bool, tuple[int, ...]]], lost: int, lines: int) -> str:
    n = max(len(looks), 1)
    by, group, again = Counter(), Counter(), Counter()  # type: Counter[Any], Counter[str], Counter[Any]
    for pc, lr, rerun, _callers in looks:
        g, f = names(pc)
        # With nothing to run the game's scheduler asks again and again, with the interrupts on in between.
        if f == "SelectThread" or f == "OSEnableInterrupts" and names(lr)[1] == "SelectThread":
            g = f = IDLE
        by[g, f] += 1
        group[g] += 1
        again[g, f] += rerun
    out = [f"{len(looks)} looks" + (f", {lost} missed" if lost else "") +
           f"; {100 * sum(again.values()) / n:.1f} % in frames played again after a wrong guess", ""]
    out += [f"{100 * k / n:6.1f} %  {g}" for g, k in group.most_common()] + ["", "    all   again"]
    out += [f"{100 * k / n:6.1f} %{100 * again[g, f] / n:6.1f} %  {g:<12} {f}" for (g, f), k in by.most_common(lines)]
    if n_again := sum(again.values()):
        parts = Counter()  # type: Counter[str]
        for (g, _f), k in again.items():
            parts[g] += k
        out += ["", f"of the frames played again alone ({n_again} looks):"]
        out += [f"{100 * k / n_again:6.1f} %  {g}" for g, k in parts.most_common(10)] + [""]
        out += [f"{100 * k / n_again:6.1f} %  {g:<12} {f}" for (g, f), k in again.most_common(lines) if k]
        within = Counter()  # type: Counter[Any]
        for pc, _lr, rerun, callers in looks:
            if rerun:
                within.update({names(a) for a in (pc, *callers) if a})
        out += ["", "with everything they call:"]
        out += [f"{100 * k / n_again:6.1f} %  {g:<12} {f}" for (g, f), k in within.most_common(3 * lines) if 200 * k > n_again]
    return "\n".join(out)


def tree(names: Names, looks: list[tuple[int, int, bool, tuple[int, ...]]], again: bool = True, least: float = 0.7, deep: int = 40) -> str:
    """Who called whom, with the share of the time below each: of the frames played again, or of the others."""
    of = [x for x in looks if x[2] == again]
    root = {}  # type: dict[Any, Any]
    for pc, _lr, _again, callers in of:
        at = root
        path = [names(a) for a in reversed(callers) if a] + [names(pc)]
        for k, f in enumerate(path[:deep]):
            if k and path[k - 1] == f:
                continue
            node = at.setdefault(f, [0, {}])
            node[0] += 1
            at = node[1]
    out = [f"{len(of)} looks"]

    def show(at: dict[Any, Any], depth: int) -> None:
        for (g, f), (n, below) in sorted(at.items(), key=lambda kv: -kv[1][0]):
            if 100 * n >= least * len(of):
                out.append(f"{100 * n / len(of):5.1f}  {'. ' * depth}{f}" + ("" if g in ("game", "sora_melee") else f" ({g})"))
                show(below, depth + 1)
    show(root, 0)
    return "\n".join(out)


def run(c: Any, base: Path, seconds: float, rate: int, lines: int) -> str:
    names = Names(c, base)
    looks, lost = take(c, seconds, rate)
    return table(names, looks, lost, lines)


if __name__ == "__main__":
    sys.exit("python tools/wii/bench.py profile")
