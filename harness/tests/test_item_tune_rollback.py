"""The Hammer's tune plays, and the stage song comes back after it, under rollback (bug report #967).

Brawl counts who plays each item tune (sndSystem::playSE): a tune that plays already is not started
again, and only the last stop ends it and gives the stage song its volume back. The sound system is
not rolled back, so a re-run of the frame where a hammer was picked up only counted one user more:
the session took the tune for a mispredicted sound and faded it out, and the one stop at the
hammer's end left the count above 0, with the stage song at 20 % for the rest of the match.

One instance, a sync test (every frame rolled back, distance 3, sound bookkeeping on as in network
sessions), Fox/Falco on Final Destination, hammers the only item; both walk back and forth and pick
up what they find, until the tune has ended ENDS times. Checked: a tune has no more users than there are players, it is
heard while it has any, and the song's share of the volume is whole again once it has none.

Run: ``pytest -m dolphin tests/test_item_tune_rollback.py`` (about 3 minutes).
"""

from __future__ import annotations

import random
import struct
import sys
import time
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "harness" / "tools"))

import gameplay_rollback as G  # noqa: E402
import gprb_synctest as T  # noqa: E402
from ppharness import brawl as B  # noqa: E402
from ppharness import flows as F  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.slow]

HAMMER_SWITCH = 1 << 24    # menu record +0x818 (u64): the item switch
HAMMER_TUNE = 0x2072       # snd_seq_item_Hammer
SND_SYSTEM = 0x805A01D0
SND_ARCHIVE_PLAYER = 0x18C  # sndSystem: nw4r::snd::SoundArchivePlayer
SND_SEQ_MANAGER = 0x38     # SoundArchivePlayer's sequence instance manager
ENDS = 2
FRAMES = 12000             # at most (three minutes of match)


class Collector(F.Fighter):
    """Walks back and forth over the middle of the stage and presses A for the items there."""

    def _decide(self, st):
        me = next((p for p in st.players if p.port == self.seat.port), None)
        if me is None or me.x is None or me.y is None:
            return [{"hold": 2}]
        inward = 200 if me.x < 0 else 56
        if me.y < -8:
            return [{"main": [inward, 128], "buttons": ["X"], "hold": 2}, {"main": [inward, 128], "hold": 10},
                    {"main": [inward, 255], "buttons": ["B"], "hold": 2}, {"main": [inward, 160], "hold": 30}]
        if abs(me.x) > 45:
            return [{"main": [inward, 128], "hold": 20}]
        way = self.rng.choice([170, 86])
        return [{"main": [way, 128], "hold": 40}, {"hold": 2}, {"buttons": ["A"], "hold": 2}, {"hold": 6}]


def _sample(c) -> dict:
    """The hammer tune's users, whether its sound plays, and the stage song's share of its volume."""
    snd = c.read_u32(SND_SYSTEM)
    table = c.read_mem(snd + 0x2D4, 32 * 0x20)
    users = sum(struct.unpack_from(">H", table, i * 0x20 + 0x1C)[0] for i in range(32)
                if struct.unpack_from(">I", table, i * 0x20 + 0xC)[0] == HAMMER_TUNE)
    sentinel = snd + SND_ARCHIVE_PLAYER + SND_SEQ_MANAGER + 8
    node, heard, n = c.read_u32(sentinel), False, 0
    while node and node != sentinel and n < 64:
        heard = heard or c.read_u32(node - 0xB8 + 0x78) == HAMMER_TUNE
        node, n = c.read_u32(node), n + 1
    share = struct.unpack(">f", c.read_mem(snd + 0x704, 4))[0]
    return {"users": users, "heard": heard, "share": round(share, 2)}


def _ends(samples) -> int:
    return sum(a["users"] > 0 and b["users"] == 0 for a, b in zip(samples, samples[1:]))


def test_hammer_tune_and_song_after_it(monkeypatch) -> None:
    def hammers(c, _frequency) -> None:
        record = B.Mem(c.read_mem).chain(B.GAME_GLOBAL_PTR, B.GG_RECORD)
        c.write_mem(record + 0x810, bytes([3]))
        c.write_mem(record + 0x818, HAMMER_SWITCH.to_bytes(8, "big"))
    monkeypatch.setattr(T, "set_items", hammers)
    monkeypatch.setattr(F, "Fighter", Collector)

    sc = T.Scenario(("fox", "falco"), "final_destination", items=True)
    samples = []
    with G.instances([("itemtune", dict(controllers=sc.controllers))]) as (inst,):
        c = inst.client
        T.setup_match_n(c, sc)
        c.call("gprb_synctest", distance=3, region_set="gp-v29", hash_regions=False, start_frame=120,
               ports=sc.ports, dedupe_resim_sounds=True)
        deadline = time.monotonic() + 300
        while c.call("gprb_status")["phase"] != "running":
            assert time.monotonic() < deadline, c.call("gprb_status")
            time.sleep(0.1)

        def look() -> bool:
            samples.append(_sample(c))
            return time.monotonic() > deadline or (_ends(samples) >= ENDS and samples[-20]["users"] == 0)
        F.fight([F.Seat(c, p) for p in range(2)], FRAMES, seed=967, stop=look)
        status = c.call("gprb_status")

    held = [s for s in samples if s["users"]]
    assert status["desyncs_detected"] == 0, status["desync_log"][:4]
    assert max(s["users"] for s in held) <= 2, held
    assert _ends(samples) >= ENDS, f"the tune ended {_ends(samples)} times in {len(samples)} samples"
    # (A sample may fall between a frame and its re-run.)
    silent = sum(not s["heard"] for s in held)
    assert silent <= len(held) // 10, f"no tune in {silent} of {len(held)} samples with a hammer"
    quiet = sum(s["share"] < 1 for s in samples if not s["users"])
    assert quiet <= len(samples) // 50, f"the song stayed down in {quiet} samples without a hammer"
