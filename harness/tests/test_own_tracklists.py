"""Online P+ plays the stages' songs by the player's own odds (bug report #443, 2026-12-02: "plz
let me change the stage music odds").

P+'s My Music saves a stage's odds to /sound/tracklist/<stage>.tlst; the netplay codeset
(NETBOOST.GCT) read every tracklist from /sound/netplaylist/, so online a change was written and
never read. The plugin points the codeset's folder name at /sound/tracklist/ (online.cpp
useOwnTracklists).

Boots the netplay launcher (NETBOOST.GCT, as the launcher's Play) with the built plugin on the SD
card (to the ONLINE page) and a one-song Menu.tlst in each folder, a different song in each, then
B to the main menu: the menu's tracklist must be read from tracklist/ and its song streamed
(before: netplaylist/'s). PPHARNESS_PLUGIN=<old PPOnline.rel> shows the bug.

    python -m pytest harness/tests/test_own_tracklists.py
"""

from __future__ import annotations

import os
import re
import sys
import time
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
import tlst  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu]

PLUGIN = Path(os.environ.get("PPHARNESS_PLUGIN") or ROOT / "game-code" / "PPOnline" / "PPOnline.rel")
OWN_SONG = "Melee/Trophy"                    # in the player's tracklist/ (My Music's)
NETPLAY_SONG = "Kirby/Moonstruck Blossom"    # in netplaylist/ (the netplay codeset's)


def test_menu_song_from_own_tracklist(dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    if not PLUGIN.exists():
        pytest.skip(f"{PLUGIN} not built (game-code/build.sh)")
    # The netplay launcher boots NETBOOST.GCT, as the launcher's Play does (offline: BOOST.GCT).
    inst = dolphin("owntlst", config=InstanceConfig(cpu_thread=True, video_backend=gpu_backend),
                   client_timeout=60.0, boot="netplay")
    d = inst.create()
    patch_sd.patch_image(d / "Wii" / "sd.raw", [
        (PLUGIN.read_bytes(), patch_sd.plugin_sd_path(PLUGIN)),
        (tlst.one_song(OWN_SONG, "Own"), "/Project+/pf/sound/tracklist/Menu.tlst"),
        (tlst.one_song(NETPLAY_SONG, "Netplay"), "/Project+/pf/sound/netplaylist/Menu.tlst"),
    ])
    inst.launch()
    inst.connect()
    c = inst.client
    c.wait_state("running", timeout=120)
    B.wait_scene(c, [B.Scene.MAIN_MENU], 60 * 60)
    B.step(c, 120)
    B.tap(c, 0, ["B"], hold=4, release=4)   # the ONLINE page -> the main menu
    t0 = time.monotonic()
    while f"/strm/{OWN_SONG}.brstm" not in game_output(inst) and time.monotonic() - t0 < 30:
        B.step(c, 60)
    out = game_output(inst)
    reads = re.findall(r"File Read  \(SD\): /Project\+/pf/sound/(\w+)/Menu\.tlst", out)
    streams = re.findall(r"SDStreamOpen \(slot:\d+\): /Project\+/pf/sound/strm/([^\n]+)\.brstm", out)
    assert reads and set(reads) == {"tracklist"}, reads
    assert OWN_SONG in streams and NETPLAY_SONG not in streams, streams
