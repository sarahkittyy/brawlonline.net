"""The rank badge beside the rating on Ranked's CSS (bug report #884).

A player with a placed rating (Gold 2, 1383) opens Ranked's CSS: the server's users-rest answer
gives the rank (`rank.tier`), GET_RANK (0xE3) hands it to the plugin as the badge id (RankInfo
byte 2: 1 Bronze 3 ... 19 Legendary), and the plugin draws that badge (room_bar.cpp
RoomBar::rankBadge, art from tools/gamecode/rank_badge_art.py) left of the rating in its own
window. The plugin's g_rankBadge counts what it drew and where (hand units).

One instance, ``rb-a``. Screenshots go to ``run/artifacts/game-bridge/rank-badge/``.
"""

from __future__ import annotations

import struct
from typing import Callable, Iterator

import pytest

from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance

from test_online import _make_backend, _wait
from test_online_game import Game, _boot
from test_search_games import ppom_sym

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu, pytest.mark.pplus_only("Ranked")]

TEST = "rank-badge"
GOLD_2 = 7          # common::ranked::Rank index (ratings.rank)
GOLD_2_BADGE = 8    # the game's badge id: index + 1


@pytest.fixture(scope="module")
def backend() -> Iterator[OnlineBackend]:
    be = _make_backend()
    try:
        yield be
    finally:
        be.stop()


def _badge(g: Game) -> dict:
    """room_bar.cpp g_rankBadge: the badge asked for, quads drawn, models made, its box."""
    badge, drawn, made, l, b, r, t = struct.unpack(">3I4f", g.c.read_mem(ppom_sym(g, "g_rankBadge"), 0x1C))
    return {"badge": badge, "drawn": drawn, "made": made, "box": (l, b, r, t)}


def test_rank_badge_beside_the_rating(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                      gpu_backend: str) -> None:
    u = backend.create_user("gwen", "GWEN")
    backend.query(f"INSERT INTO ratings (uid, game, rating, sets_played, wins, losses, rank, rd) "
                  f"VALUES ('{u.uid}', '', 1383, 12, 8, 4, {GOLD_2}, 80)")
    assert backend._http("GET", f"/user/{u.uid}")["rank"]["tier"] == {"tier": "gold", "division": 2}

    g = _boot(dolphin, "rb-a", backend, u, gpu_backend, TEST, "gameplay")
    g.to_main_menu()
    g.to_online_page()
    g.to_css("ranked")
    g.inst.wait_for_log(r"GET_RANK state=2 rating=1383\.0 sets=12 .*rank=8", timeout=30)
    _wait(lambda: _badge(g)["drawn"] > 0, 15, "the badge drawn")
    g.steps("wait 20")
    first = _badge(g)
    g.steps("wait 30")
    now = _badge(g)
    g.shot("01-gold-2")
    assert now["badge"] == GOLD_2_BADGE and now["made"] == 1, now
    assert now["drawn"] > first["drawn"], (first, now)   # drawn every frame
    l, b, r, t = now["box"]
    # Square, about 40 lines of 480 (screen height 28.76 x 2 hand units).
    assert 3.5 < r - l < 5 and abs((r - l) - (t - b)) < 0.01, now
