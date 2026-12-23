"""The Final Smash meter in Training on a build whose Training HUD has no bar for it (meter_hud.cpp,
bug report #984).

P+'s FSMeter.asm sets a frame of the HUD portrait's texture-SRT animation every frame of a match with
the meter on. REX's and R+'s info_training.pac has no such animation, and the game froze as a
Training match loaded (R+'s Rival Arena turns the meter on by itself).

Offline Training from the main menu, Mario on Battlefield, with the meter's rule byte set on the stage
select. The match must still be running seconds later.

    PPHARNESS_TEMPLATE=<mod_template.py of an R+ card> python -m pytest \\
        harness/tests/test_training_meter.py

``PPHARNESS_PLUGIN=<rel>`` runs another plugin build (``card``: the card's own); on R+ one without
the guard fails it. P+ has the animation and passes either way.
"""

from __future__ import annotations

import os
import sys
import time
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
ROUTE = ("B", "DUP", "DLEFT", "A", "A")   # the ONLINE page -> SOLO > TRAINING
METER_RULE = 0x9017F37F                   # the set rule's OTHER row: 1 = Final Smash meter


def test_training_runs_with_the_meter_on(dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    keep_card_plugin = PLUGIN_ENV == "card"
    if not keep_card_plugin and not PLUGIN.exists():
        pytest.skip(f"{PLUGIN} not built (game-code/build.sh)")
    inst = dolphin("training-meter", config=InstanceConfig(cpu_thread=True, video_backend=gpu_backend),
                   client_timeout=20.0)
    d = inst.create()
    if not keep_card_plugin:
        patch_sd.patch_image(d / "Wii" / "sd.raw", [(PLUGIN.read_bytes(), patch_sd.plugin_sd_path(PLUGIN))])
    inst.launch()
    inst.connect()
    c = inst.client
    c.wait_state("running", timeout=120)
    B.wait_scene(c, [B.Scene.MAIN_MENU], 60 * 60)
    B.step(c, 90)
    for button in ROUTE:
        B.tap(c, 0, [button], hold=4, release=4)
        B.step(c, 50)
    info = B.wait_scene(c, [B.Scene.CSS], 60 * 20)
    assert info.sequence == "sqTraining", info
    B.step(c, 60)
    B.wait_css_ready(c, [0])
    B.css_pick_character(c, 0, B.CSS_ID["mario"])
    B.css_start(c, 0)
    c.write_mem(METER_RULE, b"\x01")
    B.sss_pick_stage(c, B.STAGE_KIND["battlefield"], 0)
    time.sleep(6)   # the freeze comes about half a second after the pick

    assert c.read_mem(METER_RULE, 1) == b"\x01", "the meter's rule was reset"
    before = B.polls(c)
    time.sleep(1)
    ran = B.polls(c) - before
    print("frames in a second of the match:", ran, "|", B.read_scene(c.read_mem).name)
    assert ran > 30, "the game froze as the Training match loaded"
    assert B.read_scene(c.read_mem).scene is B.Scene.IN_MATCH
