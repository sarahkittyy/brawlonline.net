"""The launcher's Music setting off silences every build's music, REX's too (board card 2026-12-11).

Off, Dolphin applied P+'s "[P+] Music Off" patch (0 at 0x90E60F34), which only P+'s Netplay
Launcher's game settings have: REX boots from a launcher of its own, so its music played on. The
float is the music's share of Brawl's Sound Balance in the sound system (g_sndSystem +0x714, which
sndSystem::setBGMVol multiplies every song's volume by), and GameBridge::ApplyMusicOff writes it
through g_sndSystem on any build whose plugin it found.

Project Punch's card (bug report #809) has no plugin, and boots P+'s Offline Launcher: neither
path applied there, so its music played with Music off. Dolphin's Sys/GameSettings has the patch
for the Offline Launcher now too, and EmissaryRecomp writes the float for it as for the Netplay
Launcher (test_music_off_without_plugin).

Boots the template's build offline with the built plugin on its card and `[Online] Music` as the
parameter says, waits 4 s at the main menu, and checks the share (0.0 off, 1.0 on) and the engine's
audio dump over those seconds: the menu's song with Music on, silence with it off (the idle menu
makes no other sound). Any build and either engine (PPHARNESS_RECOMP: EmissaryRecomp's own dump).

    PPHARNESS_TEMPLATE=<a REX template> python -m pytest harness/tests/test_music_off.py
"""

from __future__ import annotations

import os
import struct
import sys
import time
from pathlib import Path
from typing import Callable

import pytest

from ppharness import brawl as B
from ppharness import paths
from ppharness.instance import DolphinInstance, InstanceConfig
from ppharness.recomp import RecompInstance

from test_match_music import _dump, _rms

ROOT = paths.workspace_root()
sys.path.insert(0, str(ROOT / "tools" / "sdcard"))
import patch_sd  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu]

PLUGIN = Path(os.environ.get("PPHARNESS_PLUGIN") or ROOT / "game-code" / "PPOnline" / "PPOnline.rel")

G_SND_SYSTEM = 0x805A01D0
MUSIC_SHARE = 0x714


@pytest.mark.parametrize("music", [False, True], ids=["off", "on"])
def test_music_setting(dolphin: Callable[..., DolphinInstance], gpu_backend: str, tmp_path: Path,
                       music: bool) -> None:
    if not PLUGIN.exists():
        pytest.skip(f"{PLUGIN} not built (game-code/build.sh)")
    ini = {"DSP": {"DumpAudio": True, "DumpAudioSilent": True}, "Online": {"Music": music}}
    inst = dolphin(f"music-{'on' if music else 'off'}",
                   config=InstanceConfig(cpu_thread=True, video_backend=gpu_backend, dolphin_ini=ini),
                   client_timeout=60.0)
    d = inst.create()
    patch_sd.patch_image(d / "Wii" / "sd.raw", [(PLUGIN.read_bytes(), patch_sd.plugin_sd_path(PLUGIN))])
    if isinstance(inst, RecompInstance):
        inst.env["WIICOMPILED_AUDIO_DUMP"] = str(tmp_path / "audio.raw")
    inst.launch()
    inst.connect()
    c = inst.client
    c.wait_state("running", timeout=120)
    B.wait_scene(c, [B.Scene.MAIN_MENU], 60 * 90)
    B.step(c, 120)
    dump = _dump(inst)
    assert dump is not None, "no audio dump"
    a = dump.stat().st_size
    time.sleep(4)
    b = dump.stat().st_size
    snd = int.from_bytes(c.read_mem(G_SND_SYSTEM, 4), "big")
    share = struct.unpack(">f", c.read_mem(snd + MUSIC_SHARE, 4))[0]
    inst.stop()   # (Dolphin keeps its WAV open for writing until it stops)
    rms = sorted(_rms(dump, a, b))
    assert len(rms) >= 20, f"the dump grew by {b - a} bytes in 4 s"
    median = rms[len(rms) // 2]
    print(f"music {'on' if music else 'off'}: sndSystem {snd:08x}, share {share}, median 100 ms RMS {median:.1f}")
    if music:
        assert share == 1.0, f"Music on: the music's share is {share}"
        assert median > 300, f"Music on: the main menu is silent (median RMS {median:.1f})"
    else:
        assert share == 0.0, f"Music off: the music's share is still {share}"
        assert median < 50, f"Music off: the main menu's song still plays (median RMS {median:.1f})"


def test_music_off_without_plugin(dolphin: Callable[..., DolphinInstance], gpu_backend: str,
                                tmp_path: Path) -> None:
    """Project Punch's boot (bug report #809): P+'s Offline Launcher with no plugin on the card, Music
    off. Only P+'s patch can act (no plugin, so GameBridge never finds g_sndSystem's build): the
    float at 0x90E60F34 is 0 and the menu is silent."""
    if os.environ.get("PPHARNESS_OFFLINE_LAUNCHER"):
        pytest.skip("P+'s Offline Launcher only (Project Punch's boot)")
    ini = {"DSP": {"DumpAudio": True, "DumpAudioSilent": True}, "Online": {"Music": False}}
    inst = dolphin("music-off-no-plugin",
                   config=InstanceConfig(cpu_thread=True, video_backend=gpu_backend, dolphin_ini=ini),
                   client_timeout=60.0)
    d = inst.create()
    patch_sd.patch_image(d / "Wii" / "sd.raw", [], [f"{patch_sd.PLUGIN_DIR}/PPOnline.rel"])
    # (Some templates carry the patch in their User folder's game settings; a player's has none.)
    (d / "GameSettings" / "ID-Project+ Offline Launcher.ini").unlink(missing_ok=True)
    if isinstance(inst, RecompInstance):
        inst.env["WIICOMPILED_AUDIO_DUMP"] = str(tmp_path / "audio.raw")
    inst.launch()
    inst.connect()
    c = inst.client
    c.wait_state("running", timeout=120)
    B.wait_scene(c, [B.Scene.MAIN_MENU, B.Scene.CSS], 60 * 90)  # (P+ alone boots to the CSS)
    B.step(c, 120)
    dump = _dump(inst)
    assert dump is not None, "no audio dump"
    a = dump.stat().st_size
    time.sleep(4)
    b = dump.stat().st_size
    volume = struct.unpack(">f", c.read_mem(0x90E60F34, 4))[0]
    inst.stop()
    rms = sorted(_rms(dump, a, b))
    assert len(rms) >= 20, f"the dump grew by {b - a} bytes in 4 s"
    median = rms[len(rms) // 2]
    print(f"no plugin, music off: 0x90E60F34 = {volume}, median 100 ms RMS {median:.1f}")
    assert volume == 0.0, f"Music off: P+'s music volume is still {volume}"
    assert median < 50, f"Music off: the menu's song still plays (median RMS {median:.1f})"
