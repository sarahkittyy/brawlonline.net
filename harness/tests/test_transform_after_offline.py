"""Zelda changes to Sheik online after an offline match (bug report #1084, 2026-12-26).

Brawl reads its HOME Menu archive into the top of the Network heap when an offline match is paused
or ends, and keeps it until the next fighters load. The ONLINE page then made Brawl's Wi-Fi task
(muWifiInterfaceTask, netmenu.cpp ensureWifiTask) right under it. Once the archive was gone the
task split the heap: 971,424 bytes in the largest block. FitSheik00.pac takes 975,092 there to
be decompressed, so its copy went to address 0 (memcpy, PC 0x80004354) and the game froze at
"#fighter change begin". Any other costume over that size froze the load the same way. The task
is now at the bottom of the heap.

On EmissaryRecomp the same thing ends the game instead (bug report #1138, Sheik picked on the character
select): "PPCHalt called, exiting process" right after FitSheik00.pac's read, exit code 1. Dolphin by
default; EmissaryRecomp with PPHARNESS_RECOMP (PPHARNESS_RECOMP_NAMES=game-a for the player who changes).

A plays an offline match, quits it from the pause screen and goes online; then a Direct game in which
A's Zelda does down-B. With the plugin before the fix A never logs "#fighter change end".

The match's load froze the same way when the opponent picked Sheik (bug report #1150, a Ranked set's
second game, Zelda in FitZelda25.pac against FitSheik00.pac): the second test here.
"""

from __future__ import annotations

import struct
import time
from typing import Any, Callable

import pytest

from ppharness import brawl as B
from ppharness.backend import OnlineBackend
from ppharness.client import PadInput
from ppharness.instance import DolphinInstance
from ppharness.recomp import game_output

from test_online_game import _connected_direct, _wait, backend  # noqa: F401 (fixture)
from test_special_modes import costume_files, costume_on_css
import online_set  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu, pytest.mark.slow]

HOME_ARCHIVE = "/system/homebutton/home_eng.pac"
BIGGEST_COSTUME = 1_096_224   # FitSamus27.pac's block (test_online_big_costumes.py)


def _log(g: Any) -> str:
    return game_output(g.inst)


def largest_free(c: Any) -> int:
    """The Network heap's largest free block (gfMemoryPool: +0x20 its sentinel; each block +4 its
    size, +8 the next free one)."""
    h = {h.name: h for h in B.read_heap_table(c.read_mem)}["Network"]
    raw = c.read_mem(h.start, h.size)

    def u(a: int) -> int:
        return struct.unpack_from(">I", raw, a - h.start)[0]
    sizes: dict[int, int] = {}
    f = u(u(h.start + 0x20) + 8)
    while h.start <= f < h.start + h.size and f not in sizes:
        sizes[f] = u(f + 4)
        f = u(f + 8)
    return max(sizes.values(), default=0)


def offline_match(g: Any) -> None:
    """From the plugin's ONLINE page: a Versus match quit from its pause screen, then back."""
    c = g.c
    g.steps("wait 60", "tap B", "wait 60", "tap DUP 4", "wait 60", "tap A", "wait 60", "tap A",
            "until scSelctCharacter 1200", "wait 60")
    B.start_match_local(c, {0: "ike", 1: "mario"}, stage="battlefield")
    B.step(c, 60)
    c.pad_script(0, [PadInput(buttons=["START"], hold=8), PadInput(hold=60),
                     PadInput(buttons=["L", "R", "A", "START"], l=255, r=255, hold=30), PadInput(hold=10)])
    if B.wait_scene(c, [B.Scene.RESULTS, B.Scene.CSS], 60 * 30).scene is B.Scene.RESULTS:
        B.step(c, 60)
        B.results_to_css(c, [0, 1])
    for port in (0, 1):
        B.neutral(c, port)
    B.tap(c, 0, ["B"], hold=90, release=60)
    B.wait_scene(c, [B.Scene.MAIN_MENU], 60 * 60)
    g.steps("wait 60", "tap B", "wait 60", "tap DDOWN 4", "wait 40", "tap A", "wait 90")
    assert HOME_ARCHIVE in _log(g), "the offline match read no HOME Menu archive"


def _pick(name: str) -> Callable[[Any], None]:
    def pick(g: Any) -> None:
        B.css_pick_character(g.c, 0, B.CSS_ID[name])
        B.step(g.c, 10)
    return pick


def test_zelda_changes_after_an_offline_match(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                              gpu_backend: str) -> None:
    a, b, _, _ = _connected_direct(backend, dolphin, gpu_backend, "transform-after-offline", ("ofza", "ofib"),
                                   stocks=4, before_online=(offline_match, None),
                                   on_css=(_pick("zelda"), _pick("ike")))
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)), 240,
                    "game 1 to run on both")
    room = {g.name: largest_free(g.c) for g in (a, b)}
    print("largest free block in the match:", room)
    a.c.pad_script(0, [PadInput(main=(128, 20), buttons=["B"], hold=4), PadInput(hold=200)] * 4)
    for g in (a, b):   # there and back
        _wait(lambda: _log(g).count("#fighter change end") >= 2, 40, f"{g.name}: Zelda to change to Sheik and back")
    time.sleep(1)
    for g in (a, b):
        st = online_set.gstatus(g.c)
        assert st["phase"] == "running" and not st.get("desyncs_detected"), (g.name, st)
        assert "PC = 0x80004354" not in _log(g), g.name
        assert room[g.name] > BIGGEST_COSTUME, (g.name, room)
    for g in (a, b):
        g.c.mm_cancel()


FIT_ZELDA = 25   # FitZelda25.pac, read one frame before the opponent's FitSheik00.pac (#1150's log)


def _zelda_25(g: Any) -> None:
    css = B.CSS_ID["zelda"]
    costume_on_css(g, css, costume_files(g, css).index(FIT_ZELDA))
    B.step(g.c, 10)


def test_opponents_sheik_loads_after_an_offline_match(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                                      gpu_backend: str) -> None:
    """Bug report #1150: A, online after an offline match, plays Zelda against a Sheik."""
    a, b, _, _ = _connected_direct(backend, dolphin, gpu_backend, "sheik-after-offline", ("ofzb", "ofsh"),
                                   stocks=4, before_online=(offline_match, None),
                                   on_css=(_zelda_25, _pick("sheik")))
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)), 120,
                    "game 1 to run on both")
    time.sleep(3)
    for g in (a, b):
        st = online_set.gstatus(g.c)
        assert st["phase"] == "running" and not st.get("desyncs_detected"), (g.name, st)
        log = _log(g)
        assert "FitZelda25.pac" in log and "FitSheik00.pac" in log, g.name
        assert largest_free(g.c) > BIGGEST_COSTUME, g.name
    for g in (a, b):
        g.c.mm_cancel()
