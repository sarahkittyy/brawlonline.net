"""P+'s "(X) STRIKE" on a stage select without P+'s legend (game-code/PPOnline/source/sss_strike_hint.cpp;
docs/game-code.md, "The strike hint"; board card, 2026-12-08).

vBrawl V4 strikes with X as P+ v3.2 does, and its stage select says nothing of it. The plugin draws
the X button, the strike icon and the word from P+'s own legend, centred over the page's icons and
above their top row, while X strikes. P+ (and Cobalt) show their own legend: the plugin draws none.
REX's older stage select gets none.

Boots the template's build offline with the plugin on its card, goes to the Versus stage select
(P+'s striking is on there), reads g_sssStrikeHint and takes a screenshot of each page it can turn
to. On vBrawl: PPHARNESS_TEMPLATE=<a vBrawl template> PPHARNESS_MOD_FOLDER=vBrawl.

    python -m pytest harness/tests/test_sss_strike_hint.py
"""

from __future__ import annotations

import struct
import sys
from pathlib import Path
from typing import Any, Callable

import pytest

from ppharness import brawl as B
from ppharness import paths
from ppharness.instance import DolphinInstance, InstanceConfig

import mod_adapt

ROOT = paths.workspace_root()
sys.path.insert(0, str(ROOT / "tools" / "sdcard"))
import patch_sd  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu]

PLUGIN = paths.plugin_path()
ART = ROOT / "run" / "artifacts" / "game-code" / "sss-strike-hint"
# g_sssStrikeHint.state: 1 the hint, 2 the stage select's own legend, 3 not P+ v3.2's stage select
EXPECTED_STATE = {"vBrawl": 1, "rex_": 3, "Minusery": 3}


def sym(c: Any, name: str) -> int:
    """A plugin symbol's address: its offset in PPOnlineMain.map plus its section's address."""
    secidx = {".text": 1, ".ctors": 2, ".dtors": 3, ".rodata": 4, ".data": 5, ".bss": 6}
    m = struct.unpack(">I", c.read_mem(0x800030C8, 4))[0]
    addrs = None
    while m:
        i, nxt, _p, nsec, so = struct.unpack(">5I", c.read_mem(m, 0x14))
        if i == 20560:
            secs = c.read_mem(so, 8 * nsec)
            addrs = [struct.unpack_from(">I", secs, 8 * k)[0] & ~1 for k in range(nsec)]
            break
        m = nxt
    assert addrs, "the plugin is not loaded"
    cur = None
    for line in paths.plugin_map(PLUGIN).read_text().splitlines():
        parts = line.split()
        if len(parts) == 5 and parts[4].startswith("."):
            cur = parts[4]
        elif len(parts) == 5 and parts[4] == name:
            return addrs[secidx[cur]] + int(parts[0], 16)
    raise KeyError(name)


def hint(c: Any) -> dict:
    drawn, state, on, icons, _pad, x, y, size = struct.unpack(">IBBBBfff", c.read_mem(sym(c, "g_sssStrikeHint"), 20))
    return {"drawn": drawn, "state": state, "on": on, "icons": icons, "x": x, "y": y, "size": size}


def test_strike_hint(dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    if not PLUGIN.exists():
        pytest.skip(f"{PLUGIN} not built (game-code/build.sh)")
    want = EXPECTED_STATE.get(mod_adapt.MOD_FOLDER, 2)
    inst = dolphin("sshint", config=InstanceConfig(cpu_thread=True, video_backend=gpu_backend,
                                                   standard_controllers=(0, 1)), client_timeout=60.0)
    d = inst.create()
    patch_sd.patch_image(d / "Wii" / "sd.raw", [(PLUGIN.read_bytes(), patch_sd.plugin_sd_path(PLUGIN))])
    inst.launch()
    inst.connect()
    c = inst.client
    c.wait_state("running", timeout=120)
    ART.mkdir(parents=True, exist_ok=True)
    name = (mod_adapt.MOD_FOLDER or "Project+").replace("/", "_")
    # With the plugin the boot goes to the ONLINE page: B to the main menu, GROUP > BRAWL.
    B.wait_scene(c, [B.Scene.MAIN_MENU, B.Scene.CSS], 60 * 60)
    B.step(c, 120)
    if B.read_scene(c.read_mem).scene is B.Scene.MAIN_MENU:
        for buttons in (["B"], ["DUP"], ["A"], ["A"]):
            B.tap(c, 0, buttons, hold=4, release=4)
            B.step(c, 60)
    B.wait_scene(c, [B.Scene.CSS], 60 * 20)
    B.step(c, 60)
    B.wait_css_ready(c, [0, 1])
    for p in (0, 1):
        B.css_pick_character(c, p, B.CSS_ID["mario"])
    B.css_start(c, 0)
    B.wait_scene(c, [B.Scene.SSS], 60 * 20)
    B.step(c, 120)
    h = hint(c)
    c.screenshot(ART / f"{name}-page1.png")
    assert h["state"] == want, h
    if want != 1:
        assert h["drawn"] == 0, h
        return
    assert h["on"] == 1 and h["drawn"] > 0 and h["icons"] > 0, h
    # The next page: the hint goes over its icons.
    B.sss_hover_item(c, B.SSS_ITEM_PAGE, 0)
    B.tap(c, 0, ["A"], hold=4, release=4)
    B.step(c, 120)
    h2 = hint(c)
    c.screenshot(ART / f"{name}-page2.png")
    assert h2["drawn"] > h["drawn"] and h2["icons"] > 0, h2
