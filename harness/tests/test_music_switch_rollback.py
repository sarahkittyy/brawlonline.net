"""P+'s mid-match song switch keeps its music under rollback (bug report #505: "in game music
sometimes stops playing ... when the music transitions to a different part").

P+ (Custom Sound Engine, the scMelee process hook at 0x806D2164) switches a song that has a
``<song>_b.brstm`` once a player is down to the last stock, or once the timer passes the song's
switch time: it sets its pinch flag (0x8053EFC0), stops the song (sndSystem::stopBGM) and has the
stage song object (*0x805A01D8) start the same id again, which opens the ``_b`` file. None of that
is in the region set, so a rollback does not undo it and a re-run does not start the song again.
The session's sound bookkeeping took the song started in a frame's first run and not in its
re-run for a mispredicted sound and faded it out: no music for the rest of the match.

One instance, a sync test (every frame rolled back, distance 3, sound bookkeeping on as in network
sessions), Fox/Falco on Battlefield whose tracklist is one song with a ``_b`` version. The switch
is triggered SWITCHES times by setting the song's switch time (0x8053EFAC) and clearing the pinch
flag; each time, a song stream must be playing 150 frames later. On the build before the fix about
half of the switches ended in silence.

Run: ``pytest -m dolphin tests/test_music_switch_rollback.py`` (about 2 minutes).
"""

from __future__ import annotations

import re
import sys
import time
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "harness" / "tools"))
sys.path.insert(0, str(ROOT / "tools" / "sdcard"))

import gameplay_rollback as G  # noqa: E402
import gprb_synctest as T  # noqa: E402
import patch_sd  # noqa: E402
import tlst  # noqa: E402
from ppharness import brawl as B  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.slow]

SONG_ID = 0xF000             # tlst.one_song's id: the stage's first SD song
SWITCH_TIME = 0x8053EFAC     # u16: the playing song's switch point (frames left on the timer)
PINCH_FLAG = 0x8053EFC0      # u8: 0 not switched, 1 switched, 3 the _b file found
SND_STRM_MANAGER = 0x60      # SoundArchivePlayer's stream instance manager
SWITCHES = 6
WAIT_FRAMES = 150


def _game_frame(c) -> int:
    return B.read_frame_counters(c.read_mem).get("game_frame") or 0


def _streams(c) -> list:
    """Sound ids in the sound archive player's stream list (the songs playing)."""
    player = int(c.call("gprb_sound_state")["player"])
    sentinel = player + SND_STRM_MANAGER + 8
    ids, node = [], c.read_u32(sentinel)
    while node and node != sentinel and len(ids) < 16:
        ids.append(c.read_u32(node - 0xB8 + 0x78))
        node = c.read_u32(node)
    return ids


def test_last_stock_song_switch_keeps_the_music(monkeypatch) -> None:
    song = tlst.one_song("Super Mario/Battle with Wario", "Battle with Wario")
    adds = [(song, f"/Project+/pf/sound/{d}/Battlefield.tlst") for d in ("tracklist", "netplaylist")]
    make = G.make_instance

    def make_with_song(name, **kw):
        inst = make(name, **kw)
        patch_sd.patch_image(inst.user_dir / "Wii" / "sd.raw", adds)
        return inst
    monkeypatch.setattr(G, "make_instance", make_with_song)

    sc = T.scenario("bf-fox-falco")
    silent = []
    with G.instances([("musicswitch", dict(controllers=sc.controllers))]) as (inst,):
        c = inst.client
        T.setup_match_n(c, sc)
        c.call("gprb_synctest", distance=3, region_set="gp-v29", hash_regions=False, start_frame=120,
               ports=sc.ports, dedupe_resim_sounds=True)
        deadline = time.monotonic() + 300
        while c.call("gprb_status")["phase"] != "running" or _game_frame(c) < 300:
            assert time.monotonic() < deadline, c.call("gprb_status")
            time.sleep(0.1)
        assert _streams(c) == [SONG_ID], [hex(i) for i in _streams(c)]
        c.write_mem(SWITCH_TIME, b"\xff\xff")  # past the switch point: P+ switches at once
        for n in range(SWITCHES):
            c.write_mem(PINCH_FLAG, b"\x00")
            until = _game_frame(c) + WAIT_FRAMES
            while _game_frame(c) < until:
                assert time.monotonic() < deadline + 60 * (n + 1), c.call("gprb_status")
                time.sleep(0.1)
            assert c.read_mem(PINCH_FLAG, 1)[0] != 0, f"switch {n + 1}: P+ did not switch"
            if SONG_ID not in _streams(c):
                silent.append(n + 1)
        status = c.call("gprb_status")
        log = (inst.user_dir / "Logs" / "dolphin.log").read_text(errors="replace")

    opens = re.findall(r"SDStreamOpen \(slot:1\): [^\n]*/Battle with Wario_b\.brstm", log)
    assert len(opens) >= SWITCHES, opens
    assert status["desyncs_detected"] == 0, status["desync_log"][:4]
    assert not silent, f"no song after switches {silent} of {SWITCHES} ({status['sound_stopped']} sounds stopped)"
