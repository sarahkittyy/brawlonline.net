"""Where the plugin lives, and what it leaves of Brawl's Network heap (docs/design/plugin-every-build.md).

The Network heap (heap 6) is where Brawl decompresses every costume on P+ (CompressPAC.asm; bug #75):
FitSamus27.pac needs one free block of 1,096,224 bytes. Until PR #59's loader the plugin module
(about 219 KB with its .bss) was linked there too. With the loader's PPOnline pool (IOS-reserved MEM2
past the game's MEM2 end) the module is outside the heap, and the heap keeps only what the plugin's
menus allocate at run time.

One game is booted, logged in, taken to the ONLINE page and into Direct's CSS (where bug #75's
freeze started: the menus had made their copies). The test prints the plugin's place and the
heap's free blocks (run with -s), and checks that the biggest costume block fits. Run it with
PPHARNESS_PLUGIN on main's plugin and on the pool loader's to compare.
"""

from __future__ import annotations

import json
import os
import struct
from typing import Callable

import pytest

from ppharness import brawl as B
from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance

from test_online_game import _boot, backend  # noqa: F401 (fixture)

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu]

PLUGIN_ID = 20560
FIT_SAMUS27_BLOCK = 1_096_224   # FitSamus27.pac's block in the Network heap (bug #75)


def _modules(c) -> dict[int, int]:
    out, p, seen = {}, c.read_u32(0x800030C8), set()
    while p and p not in seen and len(out) < 64:
        seen.add(p)
        out[c.read_u32(p)] = p
        p = c.read_u32(p + 4)
    return out


def _blocks(c, start: int, end: int) -> list[tuple[int, int, bool]]:
    """gfMemoryPool's blocks (harness/tools/gameplay_rollback.py heap_blocks): +0x20 a sentinel;
    each block {+0 pool, +4 size with its header, +8 next free}."""
    raw = c.read_mem(start, end - start)

    def u(a: int) -> int:
        return struct.unpack_from(">I", raw, a - start)[0]
    sent = u(start + 0x20)
    free, f = set(), u(sent + 8)
    while f and start <= f < end and f not in free:
        free.add(f)
        f = u(f + 8)
    a = sent + 0x20 if u(sent + 4) == 0 else sent
    out = []
    while a < end and u(a) == start:
        sz = u(a + 4)
        if sz == 0 or a + sz > end:
            break
        out.append((a, sz, a in free))
        a += sz
    return out


def _report(g, where: str) -> dict:
    c = g.c
    heaps = {h.name: h for h in B.read_heap_table(c.read_mem)}
    net = heaps["Network"]
    mods = _modules(c)
    base = mods.get(PLUGIN_ID, 0)
    blocks = _blocks(c, net.start, net.end)
    free = [sz for _, sz, f in blocks if f]
    used = [(a, sz) for a, sz, f in blocks if not f]
    home = next((h.name for h in heaps.values() if h.start <= base < h.end), None)
    if home is None and base >= 0x90000000:
        home = f"outside every heap ({base:#x}: past the game's MEM2 end {c.read_u32(0x80003120):#x})"
    r = {"where": where, "plugin_base": f"{base:#x}", "plugin_home": home,
         "network": f"{net.start:#x}..{net.end:#x} ({net.size} bytes)",
         "network_free_total": sum(free), "network_largest_free": max(free, default=0),
         "network_used_blocks": [(f"{a:#x}", sz) for a, sz in used],
         "room_over_fitsamus27": max(free, default=0) - FIT_SAMUS27_BLOCK}
    print(json.dumps(r, indent=1))
    out = os.environ.get("PEB_REPORT")
    if out:
        with open(out, "a", encoding="utf-8") as fh:
            fh.write(json.dumps(r) + "\n")
    return r


def test_where_the_plugin_lives(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                gpu_backend: str) -> None:
    user = backend.create_user("pool", "POOL")
    g = _boot(dolphin, "pool", backend, user, gpu_backend, "plugin-pool", "gameplay")
    g.to_main_menu()
    _report(g, "main menu")
    g.to_online_page()
    _report(g, "online page")
    g.to_css("direct")
    assert g.scene() == "scSelctCharacter"
    B.step(g.c, 60)
    r = _report(g, "direct css")
    assert r["room_over_fitsamus27"] > 0, r
