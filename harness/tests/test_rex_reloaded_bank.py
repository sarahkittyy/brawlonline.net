"""REX keeps its sound when a fighter is loaded again with its bank still queued (sound_groups.cpp,
bug report #1105).

Picking a tag on the character select makes P+'s Tag Based Costumes load that slot's fighter a
second time on the stage select. With an original fighter (Meta Knight, bank 0x004) in one slot
and one of REX's own (Terry, bank 0x184) in the other, REX lost its copy of Terry's bank info
between asking for the bank and loading it, and its loader wrote over the start of the sound
archive's INFO section: no sound or song from then on, until the game was closed.

Offline Versus from the main menu: P1 Meta Knight, P2 Terry, both slots' reload bytes set as a
picked tag sets them, Smashville. The INFO section's start must be what it was, and the match's
song must have started.

    PPHARNESS_TEMPLATE=<mod_template.py of a REX card> python -m pytest \
        harness/tests/test_rex_reloaded_bank.py

``PPHARNESS_PLUGIN=<rel>`` runs another plugin build; one without this fails it. Other builds are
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

ROOT = paths.workspace_root()
sys.path.insert(0, str(ROOT / "tools" / "sdcard"))
import patch_sd  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu]

PLUGIN = Path(os.environ.get("PPHARNESS_PLUGIN") or ROOT / "game-code" / "PPOnline" / "PPOnline.rel")
ROUTE = ("B", "DUP", "DLEFT", "DLEFT", "A", "A")   # the ONLINE page -> the Versus CSS
META_KNIGHT_CSS, TERRY_CSS = 0x16, 0x7B
META_KNIGHT, TERRY = 0x18, 0x7B                    # the match's character kinds
TAG_COSTUME_RELOAD = 0x804E025C                    # a byte per slot: load its fighter again
G_SND_SYSTEM = 0x805A01D0
SND_ARCHIVE_FILE, SND_SONG = 0x18C + 0x10, 0x6E4   # its SoundArchivePlayer's archive; the song playing, or -1


def info_start(c) -> bytes:
    """The first 16 bytes of the sound archive's INFO section, as LoadGroup's callers find it
    (the archive's +4 its file, the file's +0x28 the section)."""
    arc = c.read_u32(c.read_u32(G_SND_SYSTEM) + SND_ARCHIVE_FILE)
    return c.read_mem(c.read_u32(c.read_u32(arc + 4) + 0x28), 16)


def test_fighters_loaded_again_keep_the_sound(dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    folder = os.environ.get("PPHARNESS_MOD_FOLDER") or "Project+"
    if not folder.startswith("rex"):
        pytest.skip(f"the bank dictionary is REX's ({folder})")
    if not PLUGIN.exists():
        pytest.skip(f"{PLUGIN} not built (game-code/build.sh)")
    inst = dolphin("rex-reloaded-bank", config=InstanceConfig(cpu_thread=True, video_backend=gpu_backend),
                   client_timeout=60.0, boot="netplay")
    d = inst.create()
    patch_sd.patch_image(d / "Wii" / "sd.raw", [(PLUGIN.read_bytes(), patch_sd.plugin_sd_path(PLUGIN))])
    inst.launch()
    inst.connect()
    c = inst.client
    c.wait_state("running", timeout=120)
    B.wait_scene(c, [B.Scene.MAIN_MENU], 60 * 60)
    B.step(c, 90)
    for button in ROUTE:
        B.tap(c, 0, [button], hold=3, release=45)
    B.wait_scene(c, [B.Scene.CSS], 60 * 30)
    B.wait_css_ready(c, [0, 1])
    before = info_start(c)
    B.css_pick_character(c, 0, META_KNIGHT_CSS)
    B.css_pick_character(c, 1, TERRY_CSS)
    c.write_mem(TAG_COSTUME_RELOAD, b"\x01\x01")
    B.css_start(c, 0)
    B.step(c, 80)
    assert c.read_mem(TAG_COSTUME_RELOAD, 2) == b"\0\0", "the fighters were not loaded again"
    after = info_start(c)
    B.sss_pick_stage(c, B.STAGE_KIND["smashville"], 0)
    B.wait_scene(c, [B.Scene.IN_MATCH], 60 * 30)
    B.step(c, 240)
    setup = B.read_match_setup(c.read_mem)
    song = c.read_u32(c.read_u32(G_SND_SYSTEM) + SND_SONG)
    print(f"INFO {before.hex()} -> {after.hex()}, song {song:08x}")
    assert [p.character for p in setup.players[:2]] == [META_KNIGHT, TERRY]
    assert after == before, "the sound archive's INFO section was overwritten"
    assert song != 0xFFFFFFFF, "the match's song did not start"
