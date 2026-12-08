"""Controls after game set (bug report #487, MASN#548, launcher 0.2.33: "cant hit during slomo").

The rollback session ends MAX_ROLLBACK_FRAMES + 12 frames after game set, while Brawl still plays
its "GAME!" in slow motion and the fighters still take input. Before, the game then read this
machine's controllers by controller port: a player on controller port 1 who plays P2 (every
joiner of a 1v1) drove P1's fighter on their own screen and their own fighter stood still. Now
the local controller keeps playing the local player's fighter until the match scene ends, and
every other player's fighter stands still (each machine shows only its own player from there).

Each case: one stock, the loser walks off the stage, the winner stands still; once the winner's
session has ended at game set, the winner holds right and its fighter must walk while the match
scene lasts.
"""

from __future__ import annotations

import sys
import threading
import time
from pathlib import Path
from typing import Callable

import pytest

from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance
from ppharness import brawl as B
from ppharness import flows as F

sys.path.insert(0, str(Path(__file__).resolve().parent))
from test_online_game import _connected_direct, _log, backend  # noqa: E402,F401
import online_set  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu]


def _fighter(g, port: int):
    for p in B.read_players(g.c.read_mem):
        if p.port == port and p.x is not None:
            return p
    return None


@pytest.mark.slow
@pytest.mark.parametrize("winner", ["join", "host"])
def test_the_winner_keeps_their_fighter_through_game_set(
        backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str,
        winner: str) -> None:
    a, b, _, _ = _connected_direct(backend, dolphin, gpu_backend, f"game-set-controls-{winner}",
                                   (f"gsc{winner[0]}a", f"gsc{winner[0]}b"), stocks=1)
    players = [a, b]
    online_set.random_pick_where_anyone_picks(players, 1)
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in players), 240,
                    "the game running on both")
    host, join = online_set.roles(players)
    win, lose = (join, host) if winner == "join" else (host, join)
    win_port = 1 if win is join else 0
    lose_port = 1 - win_port
    stage = B.read_match_setup(host.c.read_mem).stage_kind
    # Both drive their own in-game port with their controller in port 1 (pad 0), as players do.
    B.neutral(win.c, 0)
    done = threading.Event()

    def walk_off() -> None:
        try:
            F.fight([F.Seat(lose.c, lose_port, 0, "L")], 60 * 120, mode="selfdestruct", seed="gsc",
                    stage_kind=stage, stop=done.is_set)
        except Exception:  # noqa: BLE001 - its game leaves the match under it
            pass

    th = threading.Thread(target=walk_off, daemon=True)
    th.start()
    try:
        online_set.wait(lambda: online_set.gstatus(win.c)["phase"] != "running", 180,
                        "the winner's session to end")
    finally:
        done.set()
    st = online_set.gstatus(win.c)
    assert st["end_reason"] == "game set", st
    assert online_set.scene(win.c) == "scMelee", "the match scene already gone at the session's end"
    before = _fighter(win, win_port)
    assert before is not None, B.read_players(win.c.read_mem)
    win.c.pad_set(0, main=(255, 128))   # hold right
    xs = [before.x]
    t_end = time.monotonic() + 3.0
    while time.monotonic() < t_end and online_set.scene(win.c) == "scMelee":
        p = _fighter(win, win_port)
        if p is not None:
            xs.append(p.x)
        time.sleep(0.05)
    win.c.pad_clear(0)
    win.shot("after-game-set")
    print({"winner": winner, "x": [round(x, 2) for x in xs[:: max(1, len(xs) // 12)]],
           "samples": len(xs)}, flush=True)
    assert len(xs) >= 5, ("the match scene ended too soon to tell", xs)
    # Walked right (a few units at least, in GAME!'s slow motion).
    assert max(xs) - xs[0] > 2.0, ("the winner's fighter did not walk after game set", xs)
    th.join(30)
    for g in players:
        assert "desync at frame" not in _log(g), g.name
