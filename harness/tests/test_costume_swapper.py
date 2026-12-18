"""Robin's costumes 4-7 keep male Robin and his sounds online on Cobalt X (costume_swapper.cpp,
bug report #820).

Cobalt's netplay codes (NETBOOST.GCT) turn male Robin's (0x6E) costumes 4-7 into female Robin
(0x5B), whose sound bank 0x1B0 is not on the card: that Robin played without a sound. Its
offline codes have no such swap, and P+Ex's Soundbank Clone Fix gives those costumes the female
voice (0x11AF.sawnd). The plugin switches the swap off in the loaded codeset.

Booted through the Netplay Launcher (NETBOOST.GCT, as the launcher's Play does), offline Versus
from the main menu: P1 Robin in costume 4 against P2 Mario on Final Destination. P1 must be
fighter 0x6E, its sounds loaded from 11AF.sawnd, and the card's 1B0.sawnd never asked for.

    PPHARNESS_TEMPLATE=<mod_template.py of a Cobalt 1.35.x card> python -m pytest \
        harness/tests/test_costume_swapper.py

``PPHARNESS_PLUGIN=<rel>`` runs another plugin build (``card``: the card's own); one without this
fails it: P1 is 0x5B, the word still li r4,0x5B, and 1B0.sawnd fails to open. Other builds are
skipped.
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
from ppharness.recomp import game_output

ROOT = paths.workspace_root()
sys.path.insert(0, str(ROOT / "tools" / "sdcard"))
import patch_sd  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu]

PLUGIN_ENV = os.environ.get("PPHARNESS_PLUGIN") or ""
PLUGIN = Path(PLUGIN_ENV or ROOT / "game-code" / "PPOnline" / "PPOnline.rel")
ROUTE = ("B", "DUP", "DLEFT", "DLEFT", "A", "A")   # the ONLINE page -> the Versus CSS
ROBIN_CSS, MARIO_CSS = 0x6E, 0x00                  # Cobalt's CSSSlot6E.dat (male Robin)
ROBIN, ROBIN_F = 0x6E, 0x5B                        # FighterConfig 6E / 5B
COSTUME = 4                                        # the first of the swapped 4-7
CODES_START, CODES_END = 0x80550010, 0x80566528    # NETBOOST.GCT, read to 0x80550010
SWAP_CODE = bytes.fromhex("C294617400000005889F00002C04006E")   # the swap's C2 header and first words
LI_ROBIN_F, NOP = 0x3880005B, 0x60000000          # its +0x24 word: li r4,0x5B, or the plugin's nop


def swap_word(c) -> int | None:
    """The swap's li r4,0x5B word in the loaded codesets (None: no such code)."""
    mem = b"".join(c.read_mem(a, min(0x800, CODES_END - a)) for a in range(CODES_START, CODES_END, 0x800))
    at = mem.find(SWAP_CODE)
    return None if at < 0 else int.from_bytes(mem[at + 0x24:at + 0x28], "big")


def test_robin_costume_4_keeps_male_robin(dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    folder = os.environ.get("PPHARNESS_MOD_FOLDER") or "Project+"
    if folder != "Cobalt":
        pytest.skip(f"the Robin swap is Cobalt's netplay codes' ({folder})")
    keep_card_plugin = PLUGIN_ENV == "card"
    if not keep_card_plugin and not PLUGIN.exists():
        pytest.skip(f"{PLUGIN} not built (game-code/build.sh)")
    inst = dolphin("robin-swap", config=InstanceConfig(cpu_thread=True, video_backend=gpu_backend),
                   client_timeout=60.0, boot="netplay")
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
    B.write_rules(c, 1, 1)
    B.wait_css_ready(c, [0, 1])
    B.css_pick_character(c, 0, ROBIN_CSS, timeout_frames=5400)
    for _ in range(COSTUME):   # X: the next costume
        c.pad_script(0, [{"buttons": ["X"], "hold": 3}, {"buttons": [], "hold": 6}])
        B.step(c, 12)
    area = B.read_css_area(c.read_mem, 0).area
    assert c.read_u32(area + 0x1BC) == COSTUME, c.read_u32(area + 0x1BC)
    B.css_pick_character(c, 1, MARIO_CSS, timeout_frames=5400)
    B.css_start(c, 0)
    B.sss_pick_stage(c, B.STAGE_KIND["final_destination"], 0)
    B.wait_match_start(c)
    B.step(c, 120)

    kinds = {p.port: p.ft_kind for p in B.read_players(c.read_mem)}
    word = swap_word(c)
    assert word in (LI_ROBIN_F, NOP), f"no Robin swap in the codesets ({word})"
    out = game_output(inst)
    sounds = [line.split("OSREPORT]: ", 1)[-1] for line in out.splitlines()
              if "fighter sound kind" in line or "/pf/sfx/1" in line]
    print("P1 fighter", hex(kinds.get(0, -1)), "| swap word", hex(word), "| sounds:", sounds)
    assert kinds.get(0) == ROBIN, f"P1 is fighter {kinds.get(0, -1):#x}, not male Robin ({ROBIN_F:#x}: swapped)"
    assert "load fighter sound kind:110 " in out, "male Robin's sound was not loaded"
    assert "/pf/sfx/11AF.sawnd" in out and "SDStreamOpen Failed: /Cobalt/./pf/sfx/11AF" not in out, \
        "costume 4's female voice (11AF.sawnd) was not opened"
    assert "/pf/sfx/1B0.sawnd" not in out, "female Robin's missing bank was asked for"
