"""The rank badge and the rating on a plate on Ranked's CSS (bug report #884).

A player with a placed rating (Gold 2, 1383) opens Ranked's CSS: the server's users-rest answer
gives the rank (`rank.tier`), GET_RANK (0xE3) hands it to the plugin as the badge id (RankInfo
byte 2: 1 Bronze 3 ... 19 Legendary), and the plugin draws the rating on a plate in the build's
status bar's look with that badge over the plate's left end (room_bar.cpp RoomBar::rankPlate, art
from tools/gamecode/rank_badge_art.py). The plugin's g_rankBadge counts what it drew and where
(hand units).

Runs on a mod with Ranked too (PPHARNESS_TEMPLATE: Cobalt, REX, vBrawl, Combo Mode). One instance,
``rb-<build>``. Screenshots go to ``run/artifacts/game-bridge/rank-badge/rb-<build>/``.
"""

from __future__ import annotations

import struct
from typing import Callable, Iterator

import pytest

from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance

import mod_adapt
from test_online import _make_backend, _wait
from test_online_game import Game, _boot
from test_search_games import ppom_sym

MOD_RANKED = mod_adapt.active() and "ranked" in mod_adapt.game_modes()
pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu,
              *([] if MOD_RANKED else [pytest.mark.pplus_only("Ranked")])]
GAME = mod_adapt.game_id() if MOD_RANKED else ""   # ratings.game: the build's own Ranked
BUILD = mod_adapt.MOD_FOLDER.split("/")[0].lower() or "pplus"   # the instance's name, rb-<build>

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
    """room_bar.cpp g_rankBadge: the badge asked for, frames drawn, models made, the badge's box and
    the plate's (left, bottom, right, top), the look and the number's width."""
    v = struct.unpack(">3I4f4fIf", g.c.read_mem(ppom_sym(g, "g_rankBadge"), 0x34))
    return {"badge": v[0], "drawn": v[1], "made": v[2], "box": v[3:7], "plate": v[7:11], "look": v[11],
            "number": v[12]}


def test_rank_badge_beside_the_rating(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                      gpu_backend: str) -> None:
    u = backend.create_user("gwen", "GWEN")
    backend.query(f"INSERT INTO ratings (uid, game, rating, sets_played, wins, losses, rank, rd) "
                  f"VALUES ('{u.uid}', '{GAME}', 1383, 12, 8, 4, {GOLD_2}, 80)")
    game = f"?game={GAME}" if GAME else ""
    assert backend._http("GET", f"/user/{u.uid}{game}")["rank"]["tier"] == {"tier": "gold", "division": 2}

    g = _boot(dolphin, f"rb-{BUILD}", backend, u, gpu_backend, TEST, "gameplay")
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
    # The plate from under the badge's middle, on the badge's middle line, the number on it.
    pl, pb, pr, pt = now["plate"]
    assert abs(pl - (l + r) / 2) < 0.01 and abs((pb + pt) / 2 - (b + t) / 2) < 0.01, now
    assert pr - pl > (r - l) / 2 + now["number"] > (r - l) / 2 + 2, now
