"""Brawl Minus's "Buffered Dashes" code tests the transition's kind filter alone (Build::repairBufferedDashes,
game-code/PPOnline/source/build.cpp).

The mod's code reads the filter, a halfword on the caller's stack, as a word: the two bytes after it are leftovers,
which differ between two machines, so one player's flick was a dash on one PC and a walk on the other (seven of
Minus's first nine desyncs). The plugin makes that `lwz` an `lha`. Offline, on a Brawl Minus template
(PPHARNESS_TEMPLATE, harness/tools/mod_template.py): the code on the card is the one the plugin knows, it is
repaired by the menus, and nothing else of it is changed.

    python -m pytest harness/tests/test_minus_buffered_dashes.py
"""
from __future__ import annotations

import os
import struct
import sys
import time
from pathlib import Path
from typing import Callable

import pytest

import mod_adapt
from ppharness import paths
from ppharness.instance import DolphinInstance, InstanceConfig

ROOT = paths.workspace_root()
sys.path.insert(0, str(ROOT / "tools" / "sdcard"))
import patch_sd  # noqa: E402

pytestmark = [pytest.mark.dolphin,
              pytest.mark.skipif(not mod_adapt.active() or mod_adapt.game_id() != "minus-5.1.5",
                                 reason="Brawl Minus's code")]

PLUGIN = Path(os.environ.get("PPHARNESS_PLUGIN") or ROOT / "game-code" / "PPOnline" / "PPOnline.rel")
HOOK = 0x807812DC   # sora_melee, the end of the check that picks a fighter's next action
# The code's first words: cmplwi r3,1 / bne / lwz r4,0(r25) / cmpwi r4,0 / bne / stw r28,0(r24).
AS_ON_THE_CARD = (0x28030001, 0x40A200C0, 0x80990000, 0x2C040000, 0x40A200B0, 0x83980000)
REPAIRED = tuple(0xA8990000 if w == 0x80990000 else w for w in AS_ON_THE_CARD)   # lha r4,0(r25)


def test_buffered_dashes_reads_the_filter_alone(dolphin: Callable[..., DolphinInstance]) -> None:
    if not PLUGIN.exists():
        pytest.skip(f"{PLUGIN} not built (game-code/build.sh)")
    folder = os.environ.get("PPHARNESS_MOD_FOLDER") or "Minusery"
    inst = dolphin("minus-dashes",
                   config=InstanceConfig(cpu_thread=True, video_backend="Null", emulation_speed=0))
    user = inst.create()
    patch_sd.patch_image(user / "Wii" / "sd.raw", [(PLUGIN.read_bytes(), f"/{folder}/pf/plugins/PPOnline.rel")])
    inst.launch()
    inst.connect()
    c = inst.client

    def code() -> tuple[int, ...]:
        w = struct.unpack(">I", c.read_mem(HOOK, 4))[0]
        if w >> 26 != 18 or w & 3:   # the codeset's branch is not there yet
            return ()
        off = (w & 0x03FFFFFC) - ((w & 0x02000000) << 1)
        return struct.unpack(">6I", c.read_mem(HOOK + off, 24))

    seen: tuple[int, ...] = ()
    end = time.monotonic() + 120
    while time.monotonic() < end and seen != REPAIRED:
        try:
            seen = code() or seen
        except Exception:   # not booted yet, or the module is not loaded
            pass
        time.sleep(0.1)
    assert seen == REPAIRED, [hex(w) for w in seen]
