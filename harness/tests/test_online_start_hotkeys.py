"""Start-of-match hotkeys online: P+ Samus starts in ice mode when the side taunt is held during
her entrance (PM 3.6). Players reported it never worked online.

The game reads such holds while the fighters enter (game frames ~2-124), mostly before the
session's start_frame (120), when no input of the match can be taken: every port ran neutral there.
Now each machine samples its player's held buttons when it reaches the first barrier (the match
appears after the load), the host fixes every port's buttons once all are in and the joiners take
them with its sync block, and every machine runs the countdown with them (GameplaySession.cpp
CountdownSlots; docs/gameplay-rollback-status.md Phase 27). P2's entry in a 1v1 reads them at about
game frame 117-124, past the countdown, where its player's first GekkoNet inputs are neutral: so
every port's hold is also kept up to game frame 140 (HoldsAfterCountdown, bug report #486: P2 never
got ice mode).

The fighters' entrances read the hotkey on one game frame each: 30 and 120 for a 1v1's P1 and P2
(measured offline, P+ v3.2.1). Bug report #696: players press it once the match is on screen (as
the countdown runs), and in Unranked the match appears without warning, so a hold through the load
was not an option there: the countdown now also takes the buttons pressed during it, agreed frame by
frame before they are used (GameplaySession.cpp CountdownInput).

A Direct game, Samus against Samus: the player in port `holder` holds D-pad right either from the
stage select through the load (`when` "load") or only from a game frame after the match appeared
(`when` "countdown": frame 10 as P1, 60 as P2, while "3" shows) to frame 150; the other holds
nothing. The holder's Samus must be in ice mode and the other's not, on both machines (her ice
colour in her fighter's memory), with every confirmed frame agreeing. After GO both forward smash
(screenshots). Then a fresh Dolphin plays the holder's replay of the game back (the countdown's
buttons are in its SETP, the kept holds in its inputs) with every frame's checksum equal to the
recorded one, and shows the same smashes.

Screenshots: run/artifacts/game-bridge/start-hotkeys-p<holder>/ (live),
run/artifacts/replays/start-hotkeys-p<holder>/ (playback).
"""

from __future__ import annotations

import re
import sys
from pathlib import Path
from typing import Any, Callable

import pytest

from ppharness.backend import OnlineBackend
from ppharness.client import PadInput
from ppharness.instance import DolphinInstance
from ppharness import brawl as B

sys.path.insert(0, str(Path(__file__).resolve().parent))
from test_online_game import Game, _confirmed_checksums, _connected_direct, _wait, backend  # noqa: E402,F401
from test_replay import _recording, _status, _viewer  # noqa: E402
import online_set  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu, pytest.mark.slow]

DPAD_RIGHT = 0x0002   # gfPadStatus +0x0 (the bitfield's m_dpadRight; BrawlHeaders' #define says 0x1)
# P+ Samus's mode colour in her fighter's instance heap (Fighter<n>Instance + 0x4E2B4), set by her
# entrance (found offline by comparing an entrance with and without the side taunt held).
# RGB (the fourth byte moves).
SAMUS_COLOUR_OFF = 0x4E2B4
SAMUS_ICE = bytes.fromhex("d2ffff")
SAMUS_FIRE = bytes.fromhex("fa5a32")
PRESS_AT = {0: 10, 1: 60}   # "countdown": the game frame the holder starts to hold, by port
RELEASE_AT = 150            # ... and lets go (after the last read at 120, before GO at 214)
SMASH_FRAME = 150     # session frame of the forward smashes (game frame 270, after GO at 214)
SHOT_OFFSETS = (10, 14, 18, 24)   # frames into the smash for the screenshots


def _pick_samus(g: Game) -> None:
    B.css_pick_character(g.c, 0, B.CSS_ID["samus"])
    B.step(g.c, 10)


def _log(g: Game) -> str:
    return (g.inst.user_dir / "Logs" / "dolphin.log").read_text(errors="replace")


def _countdown_buttons(g: Game) -> list[int]:
    m = re.findall(r"gprb: countdown buttons (0x[0-9a-f]+) (0x[0-9a-f]+) (0x[0-9a-f]+) (0x[0-9a-f]+)", _log(g))
    assert m, (g.name, "no countdown buttons logged")
    return [int(v, 16) for v in m[-1]]


def _samus_colour(g: Game, port: int) -> bytes:
    heaps = {h.name: h for h in B.read_heap_table(g.c.read_mem)}
    return g.c.read_mem(heaps[f"Fighter{port + 1}Instance"].start + SAMUS_COLOUR_OFF, 3)


def _game_frame(g: Game) -> int:
    return B.read_frame_counters(g.c.read_mem)["game_frame"] or 0


def _smash_and_shoot(g: Game, frame_of: Callable[[], int], prefix: str) -> None:
    """Forward smash (the C-stick the way its fighter faces) at SMASH_FRAME, screenshots during it."""
    _wait(lambda: frame_of() >= SMASH_FRAME, 60, f"{g.name}: frame {SMASH_FRAME}")
    port = online_set.local(g.c)["local_port"]
    me = next(p for p in B.read_players(g.c.read_mem) if p.port == port)
    g.c.pad_script(0, [PadInput(c=(255 if (me.facing or 1) > 0 else 0, 128), hold=6), PadInput(hold=1)])
    last = 0
    for off in SHOT_OFFSETS:
        g.steps(f"wait {off - last}")
        last = off
        g.shot(f"{prefix}-fsmash-{off:02d}")


def _countdown_input(g: Game) -> str:
    m = re.findall(r"gprb: countdown input: (.*) \(waited", _log(g))
    assert m, (g.name, "no countdown input logged")
    return m[-1]


@pytest.mark.parametrize("when", ["load", "countdown"])
@pytest.mark.parametrize("holder", [0, 1], ids=["p1-holds", "p2-holds"])
def test_samus_starts_in_ice_mode_online(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                         gpu_backend: str, holder: int, when: str) -> None:
    name = f"start-hotkeys-p{holder + 1}" + ("-cd" if when == "countdown" else "")
    g1, g2, _, _ = _connected_direct(backend, dolphin, gpu_backend, name,
                                     ("ivy", "flint"), stocks=1, on_css=(_pick_samus, _pick_samus),
                                     pick_game_1=False)
    # A: the player in port `holder` (whoever searched first is not always P1).
    a, b = (g1, g2) if online_set.local(g1.c)["local_port"] == holder else (g2, g1)
    if when == "load":   # from the stage select through the load
        a.c.pad_set(0, buttons=["DRIGHT"])
    online_set.random_pick_where_anyone_picks([g1, g2], 1)
    if when == "countdown":   # only once the match is on screen, as the countdown runs
        # The session's phase, not the game frame: g_GameFrame holds a stale count during the load.
        online_set.wait(lambda: online_set.gstatus(a.c)["phase"] == "countdown", 240, "the countdown",
                        every=0.05)
        online_set.wait(lambda: _game_frame(a) >= PRESS_AT[holder], 30, "the press's frame")
        a.c.pad_set(0, buttons=["DRIGHT"])
        print("pressed at game frame", _game_frame(a))
        online_set.wait(lambda: _game_frame(a) >= RELEASE_AT, 30, "the release's frame")
        a.c.pad_set(0)
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)), 240,
                    "the match to run on both")
    a.c.pad_set(0)   # released once the countdown's buttons are fixed (before GO: no side taunt)
    host, join = (a, b) if online_set.local(a.c)["local_port"] == 0 else (b, a)
    port_a = online_set.local(a.c)["local_port"]
    port_b = online_set.local(b.c)["local_port"]
    assert port_a == holder, (port_a, holder)
    for g in (a, b):
        held = _countdown_buttons(g)
        print(g.name, "countdown buttons", [hex(v) for v in held], _countdown_input(g))
        assert bool(held[port_a] & DPAD_RIGHT) == (when == "load"), (g.name, held)
        assert held[port_b] == 0, (g.name, held)
        # Kept past the countdown (P2's entry reads them at game frame 120), on both.
        assert re.search(r"gprb: countdown buttons .*, kept until game frame 140, live from game frame",
                         _log(g)), g.name
    assert _countdown_buttons(a) == _countdown_buttons(b)
    assert _countdown_input(a) == _countdown_input(b)
    if when == "countdown":
        assert f"P{port_a + 1} 0x0002@" in _countdown_input(a), _countdown_input(a)
        assert f"P{port_b + 1} none" in _countdown_input(a), _countdown_input(a)
    for g in (a, b):
        online_set.wait(lambda g=g: online_set.gstatus(g.c)["current_frame"] >= 30, 60, "session frame 30")
        colours = {p: _samus_colour(g, p) for p in (port_a, port_b)}
        print(g.name, "Samus colours", {p: c.hex() for p, c in colours.items()})
        assert colours[port_a] == SAMUS_ICE, (g.name, colours)
        assert colours[port_b] == SAMUS_FIRE, (g.name, colours)

    def frame(g: Game) -> Callable[[], int]:
        return lambda: online_set.gstatus(g.c)["current_frame"]
    import threading
    th = [threading.Thread(target=_smash_and_shoot, args=(g, frame(g), "live")) for g in (a, b)]
    for t in th:
        t.start()
    for t in th:
        t.join()
    a.steps("wait 120")
    st = [online_set.gstatus(g.c) for g in (host, join)]
    assert all(s["phase"] == "running" for s in st), st
    ck = _confirmed_checksums(host, join)
    print("confirmed checksums", ck)
    assert ck["mismatches"] == 0 and ck["compared"] > 100, ck
    # Game over: A quits from the pause screen (Direct goes back to the CSS).
    b.steps("wait 30")
    a.steps("tap START 8", "wait 60", "hold L+R+A+START 90")
    online_set.wait(lambda: not any(g.c.call("replay_recording")["recording"] for g in (a, b)), 120,
                    "both recordings to end")
    fa = _recording(a)
    # The frame the holder's smash input arrived (C-stick X, gfPadStatus +0x32), in the file.
    smash = next(f for f in range(fa.first_frame, fa.last_frame + 1) if fa.pad(f, port_a)[0x32] != 0)
    print("smash input at session frame", smash)
    for g in (a, b):
        g.c.mm_cancel()

    v = _viewer(dolphin, backend, gpu_backend, f"start-hotkeys-p{holder + 1}")
    v.c.call("replay_play", path=str(fa.path), hold_at_end=True)
    _wait(lambda: _status(v)["started"], 240, "the replay's match to start")
    _wait(lambda: _status(v)["shown"] >= smash + 60, 240, "the smashes played")
    for off in SHOT_OFFSETS:
        v.c.call("replay_control", action="pause")
        v.c.call("replay_control", action="seek", arg=smash + off)
        _wait(lambda off=off: (lambda s: s["paused"] and not s["seeking"] and s["shown"] == smash + off)(
            _status(v)), 120, f"playback at the smash +{off}")
        v.shot(f"replay-fsmash-{off:02d}")
    v.c.call("replay_control", action="play")
    st = _wait(lambda: (lambda s: s if s["at_end"] or s["phase"] == "error" else None)(_status(v)), 600,
               "the replay's end")
    print("playback", {k: st.get(k) for k in ("phase", "desync_frame", "frames_checked", "last_frame")})
    assert st["phase"] != "error", st
    assert st["desync_frame"] == -1, st
    assert st["frames_checked"] >= fa.last_frame - fa.first_frame - 2, (st, fa.first_frame, fa.last_frame)
    v.c.call("replay_control", action="play")
