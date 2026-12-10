"""A Versus match has its song (board card 1485, 2026-12-09: Cobalt X on EmissaryRecomp).

Cobalt's codeset patches Brawl's song start delay (0x800791F0) twice: P+'s My Music writes
`lis r3,0x8054; lhz r3,-0x1024(r3)` (the tracklist's delay, 0x8053EFDC) and Project+ Ex's
CustomEnding hook, later in the same GCT, branches over its first word. The hook won, so the delay
was read 0x1024 bytes below the song table's start: 0 on Dolphin, 0xCCCC frames (about 14.5
minutes) on EmissaryRecomp, where no match song ever started. The plugin makes that hook body
return My Music's address before a song is prepared (bgm_start_delay.cpp).

Boots the template's build offline with the built plugin on its card, opens Versus (B, up to
GROUP, A, A), plays a 3-minute match on Final Destination with both fighters standing still, and
checks the engine's audio dump over 6 s of it: music, where an idle match without its song is
silent (100 ms RMS ~1). On a build with both codes, the hook body must have been rewritten. Any
build and either engine (PPHARNESS_RECOMP: EmissaryRecomp's own dump, WIICOMPILED_AUDIO_DUMP).

    PPHARNESS_TEMPLATE=<a Cobalt template> python -m pytest harness/tests/test_match_music.py
"""

from __future__ import annotations

import array
import math
import os
import sys
import time
from pathlib import Path
from typing import Any, Callable

import pytest

from ppharness import brawl as B
from ppharness import paths
from ppharness.instance import DolphinInstance, InstanceConfig
from ppharness.recomp import RecompInstance

ROOT = paths.workspace_root()
sys.path.insert(0, str(ROOT / "tools" / "sdcard"))
import patch_sd  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu]

PLUGIN = Path(os.environ.get("PPHARNESS_PLUGIN") or ROOT / "game-code" / "PPOnline" / "PPOnline.rel")

START_DELAY = 0x800791F0
MY_MUSIC_LOAD = 0xA063EFDC
HOOK_FIRST = 0x81830170   # CustomEnding's body: lwz r12,0x170(r3)
REPAIRED = 0x3C608054     # lis r3,0x8054


def _u32(c: Any, addr: int) -> int:
    return int.from_bytes(c.read_mem(addr, 4), "big")


def _branch_target(c: Any, at: int) -> int:
    w = _u32(c, at)
    if (w >> 26) != 18 or (w & 3):
        return 0
    off = w & 0x03FFFFFC
    if off & 0x02000000:
        off -= 0x04000000
    return (at + off) & 0xFFFFFFFF


def _dump(inst: DolphinInstance) -> Path | None:
    if isinstance(inst, RecompInstance):
        p = Path(inst.env["WIICOMPILED_AUDIO_DUMP"])
        return p if p.exists() else None
    ws = sorted((inst.user_dir / "Dump" / "Audio").glob("*dspdump.wav"))
    return ws[-1] if ws else None


def _rms(path: Path, start: int, end: int) -> list[float]:
    """100 ms RMS windows of 32 kHz stereo 16-bit PCM between two byte offsets (a WAV's header is
    before the first offset taken: both runs dump for tens of seconds before the match)."""
    with open(path, "rb") as f:
        f.seek(start)
        data = f.read(end - start)
    s = array.array("h", data[: len(data) - len(data) % 4])
    if sys.byteorder == "big":
        s.byteswap()
    win = 3200 * 2
    return [math.sqrt(sum(x * x for x in s[k:k + win]) / win) for k in range(0, len(s) - win, win)]


def test_versus_match_has_its_song(dolphin: Callable[..., DolphinInstance], gpu_backend: str,
                                   tmp_path: Path) -> None:
    if not PLUGIN.exists():
        pytest.skip(f"{PLUGIN} not built (game-code/build.sh)")
    ini = {"DSP": {"DumpAudio": True, "DumpAudioSilent": True}}
    inst = dolphin("music", config=InstanceConfig(cpu_thread=True, video_backend=gpu_backend, dolphin_ini=ini),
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
    both = _u32(c, START_DELAY + 4) == MY_MUSIC_LOAD and _u32(c, _branch_target(c, START_DELAY) or START_DELAY) == HOOK_FIRST
    for buttons in (["B"], ["DUP"], ["A"], ["A"]):
        B.tap(c, 0, buttons, hold=4, release=4)
        B.step(c, 60)
    B.wait_scene(c, [B.Scene.CSS], 60 * 20)
    B.step(c, 60)
    B.start_match_local(c, {0: "mario", 1: "mario"}, stage="final_destination", stocks=4, minutes=3,
                        force_rules=True)
    time.sleep(4)   # the song's start delay (0 on Cobalt's tracklists) and its stream's first blocks
    dump = _dump(inst)
    assert dump is not None, "no audio dump"
    a = dump.stat().st_size
    time.sleep(6)
    b = dump.stat().st_size
    body = _branch_target(c, START_DELAY) if both else 0
    repaired = not both or _u32(c, body) == REPAIRED
    inst.stop()   # (Dolphin keeps its WAV open for writing until it stops)
    rms = sorted(_rms(dump, a, b))
    assert len(rms) >= 30, f"the dump grew by {b - a} bytes in 6 s"
    median = rms[len(rms) // 2]
    hook = "repaired" if repaired else "not repaired"
    assert median > 300, f"an idle match without its song: median 100 ms RMS {median:.0f} (start delay hook {hook})"
    assert repaired, f"music, but the start delay hook at {body:#x} was not repaired"
