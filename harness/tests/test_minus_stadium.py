"""Brawl Minus's Pokémon Stadium 2 does not transform in Ranked (and 2v2), and does elsewhere (bug
report #1049; game-code/PPOnline/source/online_match.cpp freezeStadium, server/config/games.json's
`hazardStages`, common::rules::MatchRules::frozen_stages).

Minus has no hazard switch: the stage is the disc's, whose own timer starts each transformation
(stStadium, a grTenganEvent at +0x1DC). Two players stand still on it until past the longest that timer
can take: in Ranked it stands stopped and the stage never changes; in Direct it runs out and the stage
changes. Then the game is played to its end in sync. (Ranked's half needs a games table whose Ranked list
has the stage with `hazardStages`: Minus's own left it on 2026-12-25, PPHARNESS_GAMES_FILE.) Run with a Brawl Minus template
(PPHARNESS_TEMPLATE, harness/tools/mod_template.py). Screenshots: run/artifacts/game-bridge/minus-stadium-*/.
"""
from __future__ import annotations

import struct
import time
from typing import Callable, Iterator

import pytest

import mod_adapt
from ppharness import brawl as B
from ppharness import paths
from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance

from test_online import _make_backend
from test_online_game import Game, _boot, _both, _connected_direct, _peer_shown, online_set, ppom
from test_online_ranked import SSS, _both_on, _paired, _search_ranked, _strike_to, _wait_view

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu,
              pytest.mark.skipif(not mod_adapt.active() or mod_adapt.game_id() != "minus-5.1.5",
                                 reason="Brawl Minus's stage")]

STADIUM_2 = 0x14
MINUTES = 5   # the match's time limit: longer than the timer can take
# sora_melee's g_stLoaderManager -> its stage loader -> the Stage; the Stage's kind and its events
# (grTenganEvent: the shortest and longest wait +4 / +8, what is left +0xC, the state +0xA4).
LOADER_MANAGER, MANAGER_STAGE, LOADER_STAGE, STAGE_KIND = 0x80B8A6D0, 0x1C, 0xC4, 0x44
NEXT_CHANGE, CHANGE = 0x1DC, 0x288


@pytest.fixture(scope="module")
def backend() -> Iterator[OnlineBackend]:
    be = _make_backend(rulesets_file=paths.workspace_root() / "server" / "config" / "rulesets.json")
    try:
        yield be
    finally:
        be.stop()


def _stadium(g: Game) -> dict[str, float]:
    u32 = lambda a: int.from_bytes(g.c.read_mem(a, 4), "big")   # noqa: E731
    stage = u32(u32(u32(LOADER_MANAGER) + MANAGER_STAGE) + LOADER_STAGE)
    assert u32(stage + STAGE_KIND) == STADIUM_2
    shortest, longest, left = struct.unpack(">3f", g.c.read_mem(stage + NEXT_CHANGE + 4, 12))
    return {"shortest": shortest, "longest": longest, "left": left,
            "timer": u32(stage + NEXT_CHANGE + 0xA4), "changing": u32(stage + CHANGE + 0xA4)}


def _long_games(g: Game) -> None:
    B.write_rules(g.c, stocks=1, minutes=MINUTES, items_off=True)
    ppom.allow_test_rules(g.c)


@pytest.mark.slow
@pytest.mark.parametrize("mode", ["ranked", "direct"])
def test_stadium_2_transforms_only_outside_ranked(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                                  gpu_backend: str, mode: str) -> None:
    test = f"minus-stadium-{mode}"
    if mode == "ranked" and STADIUM_2 not in mod_adapt.ranked_starters():
        pytest.skip("Pokémon Stadium 2 is not a Ranked starter in this games table")
    if mode == "ranked":
        ua, ub = backend.create_user("stra", "STRA"), backend.create_user("strb", "STRB")
        a = _boot(dolphin, "str-a", backend, ua, gpu_backend, test, "gameplay")
        b = _boot(dolphin, "str-b", backend, ub, gpu_backend, test, "gameplay")
        _both(a.to_main_menu, b.to_main_menu)
        _both(a.to_online_page, b.to_online_page)
        _both(lambda: a.to_css("ranked"), lambda: b.to_css("ranked"))
        _long_games(a)
        _long_games(b)
        _search_ranked(a)
        _search_ranked(b)
        _peer_shown(a, ub)
        _peer_shown(b, ua)
        _paired(a, b)
        host, join = online_set.roles([a, b])
        _both_on([host, join], SSS, "game 1: both on the stage select")
        _wait_view(host, lambda v: v["type"] == 1 and v["my_turn"], "the host's strike")
        host.steps("wait 40")
        try:
            _strike_to(host, join, STADIUM_2)
        finally:
            for g in (a, b):
                g.shot("struck-to-stadium")
    else:
        a, b, _, _ = _connected_direct(backend, dolphin, gpu_backend, test, ("stda", "stdb"), pick_game_1=False,
                                       on_css=(_long_games, _long_games), inst_names=("std-a", "std-b"))
        online_set.wait(lambda: all(online_set.scene(g.c) == "scSelStage" for g in (a, b)), 120,
                        "game 1: both on the stage select")
        a.steps("wait 40")
        B.sss_pick_stage(a.c, STADIUM_2, 0)
    players = [a, b]
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in players), 240, "the match")

    frame = lambda g: online_set.gstatus(g.c)["current_frame"]   # noqa: E731
    online_set.wait(lambda: min(frame(g) for g in players) > 60, 60, "the first second")
    first = [_stadium(g) for g in players]
    print("the stage's timer:", first)
    longest = first[0]["longest"]
    assert 600 < longest < MINUTES * 3600 - 1200, first
    # Standing still, until past the longest wait (in Direct: until it changes).
    changed: dict[str, int] = {}
    shot = False
    while min(frame(g) for g in players) < longest + 900:
        for g in players:
            s = _stadium(g)
            if mode == "ranked":
                assert s["timer"] == 0 and s["changing"] == 0, (g.name, frame(g), s)
            elif s["changing"] and g.name not in changed:
                changed[g.name] = frame(g)
        if len(changed) == 2 and not shot:
            time.sleep(12)   # (the new ground takes some seconds to come up)
            for g in players:
                g.shot("changed")
            shot = True
            break
        time.sleep(0.5)
    print("changed at:", changed, "watched to:", [frame(g) for g in players])
    if mode == "ranked":
        for g in players:
            g.shot("past-the-longest-wait")
    else:
        assert len(changed) == 2, (changed, [_stadium(g) for g in players])
    rep = online_set.play_game(players, 1, winner=a)
    assert rep["stage"] == STADIUM_2, rep
    assert rep["checksums"]["mismatches"] == 0 and rep["checksums"]["compared"] > longest, rep["checksums"]
    assert all(e == "game set" for e in rep["end"]), rep["end"]
