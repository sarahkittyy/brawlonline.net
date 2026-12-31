"""Sheik's Chain with its hitboxes never made (attack_guard.cpp): the game froze for good.

Her script makes the Chain's four hitboxes at frame 21 in the air and at frame 20 on the ground. Landing
at frame 20 goes past both, and the Chain's code then switched on hitboxes that did not exist. One frame
of a landing is hard to hit from here, so the test cuts the ground script off in memory before its
hitbox lines, which leaves the fighter as that landing does. A match in which no earlier move made four
hitboxes is part of it: the Chain is Sheik's first move here.

Offline Versus, Sheik and Mario on Battlefield: she holds the Chain out and swings it for some seconds,
and the match must still be running. Brawl's and Project+'s Sheik have the same script lines.

    python -m pytest harness/tests/test_sheik_chain.py

``PPHARNESS_PLUGIN=<rel>`` runs another plugin build (``card``: the card's own); one without the guard
fails it. ``PPHARNESS_TEMPLATE`` + ``PPHARNESS_MOD_FOLDER``: another build's card (vBrawl).
"""

from __future__ import annotations

import os
import sys
from pathlib import Path
from typing import Callable

import pytest

from ppharness import brawl as B
from ppharness import paths
from ppharness.instance import DolphinInstance, InstanceConfig

ROOT = paths.workspace_root()
sys.path.insert(0, str(ROOT / "tools" / "sdcard"))
import patch_sd  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu]

PLUGIN_ENV = os.environ.get("PPHARNESS_PLUGIN") or ""
PLUGIN = Path(PLUGIN_ENV or ROOT / "game-code" / "PPOnline" / "PPOnline.rel")
ROUTE = ("B", "DUP", "DLEFT", "DLEFT", "A", "A")   # the ONLINE page -> the Versus CSS
SHEIK_ON_CSS = (os.environ.get("PPHARNESS_MOD_FOLDER") or "Project+") != "vBrawl"   # there: Zelda, then down-B
SHEIK = 0x0E                                       # ftKind
WAIT_UNTIL = bytes.fromhex("00020100")             # a script line: wait until a frame
HITBOX = bytes.fromhex("06150F00")                 # a script line: make a hitbox
FRAME_20 = (1).to_bytes(4, "big") + (20 * 60000).to_bytes(4, "big")   # its argument


def chain_script(c) -> list[int]:
    """The addresses of the ground Chain's four hitbox lines, in each copy of her script in MEM2."""
    found = []
    size = 0x40000
    for at in range(0x90000000, 0x93400000, size):
        mem = c.read_mem(at, size + 40)
        i = mem.find(WAIT_UNTIL)
        while 0 <= i < size:
            lines = [mem[i + 8 * k:i + 8 * k + 4] for k in range(1, 6)]
            if lines == [HITBOX] * 4 + [bytes(4)]:
                arg = int.from_bytes(mem[i + 4:i + 8], "big")
                if 0x90000000 <= arg < 0x93FFFFF8 and c.read_mem(arg, 8) == FRAME_20:
                    found.append(at + i + 8)
            i = mem.find(WAIT_UNTIL, i + 1)
    return found


def test_the_chain_without_its_hitboxes_does_not_freeze(dolphin: Callable[..., DolphinInstance],
                                                        gpu_backend: str) -> None:
    keep_card_plugin = PLUGIN_ENV == "card"
    if not keep_card_plugin and not PLUGIN.exists():
        pytest.skip(f"{PLUGIN} not built (game-code/build.sh)")
    inst = dolphin("sheik-chain", config=InstanceConfig(cpu_thread=True, video_backend=gpu_backend),
                   client_timeout=60.0)
    d = inst.create()
    if not keep_card_plugin:
        patch_sd.patch_image(d / "Wii" / "sd.raw", [(PLUGIN.read_bytes(), patch_sd.plugin_sd_path(PLUGIN))])
    inst.launch()
    inst.connect()
    c = inst.client
    c.wait_state("running", timeout=120)
    B.wait_scene(c, [B.Scene.MAIN_MENU], 60 * 60)
    B.step(c, 120)
    for button in ROUTE:
        B.tap(c, 0, [button], hold=4, release=4)
        B.step(c, 60)
    B.wait_scene(c, [B.Scene.CSS], 60 * 20)
    B.step(c, 60)
    B.write_rules(c)
    B.wait_css_ready(c, [0, 1])
    B.css_pick_character(c, 0, B.CSS_ID["sheik" if SHEIK_ON_CSS else "zelda"])
    B.css_pick_character(c, 1, B.CSS_ID["mario"])
    B.css_start(c, 0)
    B.sss_pick_stage(c, B.STAGE_KIND["battlefield"], 0)
    B.wait_match_start(c)
    B.step(c, 60)
    if not SHEIK_ON_CSS:
        c.pad_script(0, [{"main": (128, 20), "buttons": ["B"], "hold": 4}, {"hold": 1}])
        B.step(c, 240)
    kind = {p.port: p.ft_kind for p in B.read_players(c.read_mem)}.get(0)
    assert kind == SHEIK, f"P1 is fighter {kind}, not Sheik"

    lines = chain_script(c)
    assert lines, "the Chain's hitbox lines were not found in her script"
    for at in lines:
        c.write_mem(at, bytes(4))   # the script ends here
    swing = [{"main": (255 if k % 2 else 0, 255 if k % 4 < 2 else 0), "buttons": ["B"], "hold": 5} for k in range(48)]
    c.pad_script(0, [{"main": (255, 128), "buttons": ["B"], "hold": 60}, *swing])
    try:
        B.step(c, 280)
        ran = B.polls(c)
        B.step(c, 60)
    except Exception as e:  # noqa: BLE001 - a frozen game polls no input
        pytest.fail(f"the game froze while Sheik swung the Chain ({e})")
    print("scripts cut off:", [hex(a) for a in lines], "| polls", ran, B.polls(c))
    assert B.read_scene(c.read_mem).scene is B.Scene.IN_MATCH
