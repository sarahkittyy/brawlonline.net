"""P+'s C-stick "Charge" and "Tilt" on a build without them (game-code/PPOnline/source/online_match.cpp,
pponline_setPadConfig; docs/game-code.md, "Each player's own controls"; bug report #612).

P+ gives a stick's actions 0x0B and 0x0C (Brawl's side and down taunts) its own uses, Charge and
Tilt, from a hook at 0x80048BB0. The name tags are the Brawl save's, the same for every game played
from the netplay Dolphin, so a tag set to Charge in P+ came to vBrawl, which has no such hook, and
its C-stick stopped working. Now a build whose 0x80048BB0 is still Brawl's `cmpwi r26,0` gets a
stick's Charge as Smash (0x05) and Tilt as Attack (0x00); P+ keeps them.

Boots the template's build offline with the plugin on its card, gives Brawl's default layout (what a
player without a tag gets: the same setter as a tag's) the GameCube C-stick Charge and the Classic
C-stick Tilt, plays a Versus match and reads the controls the match gave each port (g_PadConfig).
On vBrawl: PPHARNESS_TEMPLATE=<a vBrawl template> PPHARNESS_MOD_FOLDER=vBrawl.

    python -m pytest harness/tests/test_tag_stick_actions.py
"""

from __future__ import annotations

import struct
import sys
from typing import Callable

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
ART = ROOT / "run" / "artifacts" / "game-code" / "tag-stick-actions"

DEFAULT_LAYOUT = 0x80406938   # the game's default layout (new tags copy it)
PAD_CONFIG = 0x805B7480       # ipPadConfig: GameCube pads 12 bytes each, player -> pad at +0xB5
STICK_HOOK = 0x80048BB0       # P+'s "Custom C-stick options"; Brawl's `cmpwi r26,0`
BRAWL_STICK_CHECK = 0x2C1A0000
GC_CSTICK = 0x08
CLASSIC_CSTICK = 0x29
CHARGE, TILT, SMASH, ATTACK = 0x0B, 0x0C, 0x05, 0x00


def test_charge_and_tilt_on_a_build_without_them(dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    if not PLUGIN.exists():
        pytest.skip(f"{PLUGIN} not built (game-code/build.sh)")
    inst = dolphin("tagstick", config=InstanceConfig(cpu_thread=True, video_backend=gpu_backend,
                                                     standard_controllers=(0, 1)), client_timeout=60.0)
    d = inst.create()
    patch_sd.patch_image(d / "Wii" / "sd.raw", [(PLUGIN.read_bytes(), patch_sd.plugin_sd_path(PLUGIN))])
    inst.launch()
    inst.connect()
    c = inst.client
    c.wait_state("running", timeout=120)
    ART.mkdir(parents=True, exist_ok=True)
    name = mod_adapt.MOD_FOLDER or "Project+"
    # With the plugin the boot goes to the ONLINE page: B to the main menu, GROUP > BRAWL.
    B.wait_scene(c, [B.Scene.MAIN_MENU, B.Scene.CSS], 60 * 60)
    B.step(c, 120)
    if B.read_scene(c.read_mem).scene is B.Scene.MAIN_MENU:
        for buttons in (["B"], ["DUP"], ["A"], ["A"]):
            B.tap(c, 0, buttons, hold=4, release=4)
            B.step(c, 60)
    B.wait_scene(c, [B.Scene.CSS], 60 * 20)
    B.step(c, 60)
    hooked = struct.unpack(">I", c.read_mem(STICK_HOOK, 4))[0] != BRAWL_STICK_CHECK
    assert hooked == (name != "vBrawl"), (name, hex(struct.unpack(">I", c.read_mem(STICK_HOOK, 4))[0]))
    c.write_mem(DEFAULT_LAYOUT + GC_CSTICK, bytes([CHARGE]))
    c.write_mem(DEFAULT_LAYOUT + CLASSIC_CSTICK, bytes([TILT]))
    B.wait_css_ready(c, [0, 1])
    for p in (0, 1):
        B.css_pick_character(c, p, B.CSS_ID["mario"])
    B.css_start(c, 0)
    B.sss_pick_stage(c, B.STAGE_KIND["battlefield"], 0)
    B.wait_match_start(c)
    B.step(c, 60)
    c.screenshot(ART / f"{name}-match.png")
    cfg = c.read_mem(PAD_CONFIG, 0xB9)
    want = CHARGE if hooked else SMASH
    for port in (0, 1):
        pad = cfg[0xB5 + port]
        assert pad < 4, (port, pad)
        assert cfg[pad * 0xC + GC_CSTICK] == want, (name, port, cfg[pad * 0xC:pad * 0xC + 0xC].hex())
    # The layout itself is left as it was (a tag in the save is never rewritten).
    left = c.read_mem(DEFAULT_LAYOUT, 0x2D)
    assert left[GC_CSTICK] == CHARGE and left[CLASSIC_CSTICK] == TILT, left.hex()
