"""What the game's memory leaves for a costume (card 2202, docs/design/skins-library.md §11).

A costume file's room is set by the heaps it passes through, not by the stock files: P+ loads every
Fit<Name>NN.pac compressed, Brawl copies the compressed file into one block of the Network heap and
unpacks it into the port's fighter resource heap next to the moveset and the other resident files.

- test_fighter_memory: offline matches of four fighters each (PPHARNESS_MEMORY_FIGHTERS, names of
  brawl.CSS_ID separated by commas, default every P+ fighter), costume 0. In each match it walks the
  Network heap and every fighter heap (its used and free blocks) and writes them to
  run/artifacts/skin_memory/heaps.jsonl, one line per match. Run with -s to see them.
"""

from __future__ import annotations

import json
import os
import struct
import sys
from pathlib import Path
from typing import Any, Callable

import pytest

from ppharness import brawl as B
from ppharness.instance import DolphinInstance, InstanceConfig

sys.path.insert(0, str(Path(__file__).resolve().parent))
from test_online_game import ROOT  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu, pytest.mark.slow]

ART = ROOT / "run" / "artifacts" / "skin_memory"
PPLUS_FIGHTERS = (
    "mario", "luigi", "peach", "wario", "yoshi", "bowser", "donkey_kong", "diddy_kong",
    "captain_falcon", "fox", "falco", "wolf", "link", "toon_link", "zelda", "sheik", "ganondorf",
    "pikachu", "jigglypuff", "mewtwo", "squirtle_solo", "ivysaur_solo", "charizard_solo", "lucario",
    "samus", "zero_suit_samus", "ness", "lucas", "kirby", "meta_knight", "king_dedede", "marth",
    "roy", "ike", "game_and_watch", "rob", "ice_climbers", "pit", "olimar", "snake", "sonic",
    "knuckles")


def blocks(c: Any, start: int, end: int) -> list[tuple[int, int, bool]]:
    """gfMemoryPool's blocks: +0x20 a sentinel; each block {+0 pool, +4 size with its 0x20-byte
    header, +8 next free} (test_plugin_pool.py)."""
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


def heap_report(c: Any) -> dict[str, Any]:
    out: dict[str, Any] = {}
    for h in B.read_heap_table(c.read_mem):
        if "Fighter" not in h.name and h.name not in ("Network", "Tmp"):
            continue
        bl = blocks(c, h.start, h.end)
        free = [sz for _, sz, f in bl if f]
        out[h.name] = {"size": h.size, "used": [sz for _, sz, f in bl if not f],
                       "free_total": sum(free), "largest_free": max(free, default=0)}
    return out


def _quit_to_css(c: Any) -> None:
    c.pad_script(0, [{"buttons": ["START"], "hold": 8}, {"buttons": [], "hold": 60},
                     {"buttons": ["L", "R", "A", "START"], "hold": 30}, {"buttons": [], "hold": 10}])
    B.wait_scene(c, [B.Scene.RESULTS, B.Scene.CSS], 60 * 20, every=4)
    if B.read_scene(c.read_mem).scene is B.Scene.RESULTS:
        B.results_to_css(c, [0, 1, 2, 3])


def test_fighter_memory(dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    ART.mkdir(parents=True, exist_ok=True)
    names = [n for n in os.environ.get("PPHARNESS_MEMORY_FIGHTERS", ",".join(PPLUS_FIGHTERS)).split(",") if n]
    cfg = InstanceConfig(cpu_thread=True, video_backend=gpu_backend, standard_controllers=(0, 1, 2, 3),
                         dolphin_ini={"DSP": {"Volume": 0}})
    inst = dolphin("skinmem", config=cfg, client_timeout=60.0)
    inst.create()
    inst.launch()
    c = inst.connect()
    st = c.wait_state("running", timeout=120)
    c.wait_frame(st.frame + 300, timeout_ms=120000)
    # PPHARNESS_MEMORY_ITEMS=1: items on at the highest frequency (Smash Balls among them), for what
    # the Final Smash files take.
    items = os.environ.get("PPHARNESS_MEMORY_ITEMS") == "1"
    out = ART / ("heaps-items.jsonl" if items else "heaps.jsonl")
    out.write_text("")
    B.boot_to_css(c, 0)
    for i in range(0, len(names), 4):
        group = names[i:i + 4]
        while len(group) < 4:
            group.append(group[-1])
        if items:
            rec = B.Mem(c.read_mem).chain(B.GAME_GLOBAL_PTR, B.GG_RECORD)
            c.write_mem(rec + 0x810, b"\x04")
        B.start_match_local(c, dict(enumerate(group)))
        B.step(c, 60)
        setup = B.read_match_setup(c.read_mem)
        rep = {"fighters": group, "items": setup.item_frequency if setup else None, "heaps": heap_report(c)}
        print(json.dumps(rep))
        with out.open("a") as fh:
            fh.write(json.dumps(rep) + "\n")
        c.screenshot(str(ART / f"match{'-items' if items else ''}-{i // 4:02d}.png"))
        _quit_to_css(c)


def test_results_memory(dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """The results screen loads the fighters' costumes again in its own heaps: a match
    (one stock; ports 2-4 walk off) of the fighters with the least room (PPHARNESS_MEMORY_FIGHTERS, default Sonic, Lucario, Fox, Kirby)
    to its end, then every heap of the results screen to run/artifacts/skin_memory/results.jsonl."""
    ART.mkdir(parents=True, exist_ok=True)
    names = [n for n in os.environ.get("PPHARNESS_MEMORY_FIGHTERS", "sonic,lucario,fox,kirby").split(",") if n][:4]
    cfg = InstanceConfig(cpu_thread=True, video_backend=gpu_backend, standard_controllers=(0, 1, 2, 3),
                         dolphin_ini={"DSP": {"Volume": 0}})
    inst = dolphin("skinres", config=cfg, client_timeout=60.0)
    inst.create()
    inst.launch()
    c = inst.connect()
    st = c.wait_state("running", timeout=120)
    c.wait_frame(st.frame + 300, timeout_ms=120000)
    B.boot_to_css(c, 0)
    B.write_rules(c, stocks=1, minutes=8)
    B.start_match_local(c, dict(enumerate(names)), stocks=1)
    B.step(c, 60)
    match = {h: v for h, v in heap_report(c).items() if "Resoruce" in h}
    # Ports 2-4 walk off; port 1 wins.
    from ppharness import flows as F
    F.fight([F.Seat(c, p) for p in (1, 2, 3)], 60 * 60, mode="selfdestruct",
            stop=lambda: B.read_match_state(c.read_mem).game_set)
    B.wait_scene(c, [B.Scene.RESULTS], 60 * 120, every=10)
    B.step(c, 240)
    c.screenshot(str(ART / "results.png"))
    heaps = {}
    for h in B.read_heap_table(c.read_mem):
        bl = blocks(c, h.start, h.end)
        free = [sz for _, sz, f in bl if f]
        heaps[h.name] = {"size": h.size, "used": [sz for _, sz, f in bl if not f], "largest_free": max(free, default=0)}
    rep = {"fighters": names, "match": match, "results": heaps}
    print(json.dumps(rep))
    (ART / "results.jsonl").write_text(json.dumps(rep) + "\n")
