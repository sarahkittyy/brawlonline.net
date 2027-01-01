"""A fighter with an effects file per costume keeps its effects when it stays P2 and P1 changes
character (bug report #1217: Zero's saber slashes in Cobalt X, gone from game 2 on).

Sonic, Knuckles and R.O.B. in P+, and Zero in Cobalt too, have Fit<Name>Etc<NN>.pac, whose effect
bank the game registers once under the costume's number. From game 2 on, the joiner's machine has
both slots loaded with their own fighter as the CSS is left (slot 0 the CSS's, slot 1 the last
match's P2); the setup then puts the opponent in slot 0, which took the bank out for slot 1 as well
(TrainingRoom::losesEffects, game-code/PPOnline/source/training_room.cpp).

An Unranked set of two games: both are Sonic, then P1 is Mario. Both machines must have Sonic's
bank in both games.

    PPHARNESS_TEMPLATE=<mod_template.py of a Cobalt card> python -m pytest harness/tests/test_costume_effects.py

plays Zero instead on Cobalt. ``PPHARNESS_PLUGIN=<rel>`` runs another plugin build; one without this
fails game 2.
"""

from __future__ import annotations

import os
import struct
import sys
from pathlib import Path
from typing import Any, Callable

import pytest

from ppharness import brawl as B
from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance

sys.path.insert(0, str(Path(__file__).resolve().parent))
from test_online import _wait  # noqa: E402
from test_online_game import _boot, _both, _peer_shown, backend  # noqa: E402,F401
from test_waiting_room import _search  # noqa: E402

import online_set  # noqa: E402  (harness/tools, on the path from test_online_game)
import ppom  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu, pytest.mark.slow]

COBALT = os.environ.get("PPHARNESS_MOD_FOLDER") == "Cobalt"
FIGHTER_CSS = 0x67 if COBALT else B.CSS_ID["sonic"]
FIRST_BANK = 0x3B7 if COBALT else 0x237   # the effect bank of costume 0; the costume is added
EC_MGR = 0x805A0148


def _banks(c: Any) -> set[int]:
    """The ids of the effect banks the game has registered (ecMgr +0x58, +0x5C of them)."""
    mgr = c.read_u32(EC_MGR)
    raw = c.read_mem(c.read_u32(mgr + 0x58), 0x18 * c.read_u32(mgr + 0x5C))
    return {e[4] for e in struct.iter_unpack(">6I", raw) if e[0]}


def test_p2_keeps_their_effects_when_p1_changes_character(backend: OnlineBackend,
                                                          dolphin: Callable[..., DolphinInstance],
                                                          gpu_backend: str) -> None:
    test = "costume-effects"
    ua, ub = backend.create_user("effa", "EFFA"), backend.create_user("effb", "EFFB")
    a, b = (_boot(dolphin, name, backend, u, gpu_backend, test, "gameplay") for name, u in (("ef-a", ua), ("ef-b", ub)))
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("unranked"), lambda: b.to_css("unranked"))
    for g in (a, b):
        B.write_rules(g.c, stocks=1, minutes=1, items_off=True)
        ppom.allow_test_rules(g.c)
        B.css_pick_character(g.c, 0, FIGHTER_CSS)
    _search(a, 1)
    _search(b, 1)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    found: dict[str, bool] = {}
    for game in (1, 2):
        if game == 2:
            p1 = next(g for g in (a, b) if online_set.local(g.c)["local_port"] == 0)
            B.css_pick_character(p1.c, 0, B.CSS_ID["mario"])
            online_set.lock_in_next([a, b], 2, "unranked")
        _wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)), 240, f"game {game} running")
        for g in (a, b):
            setup = B.read_match_setup(g.c.read_mem)
            costume = g.c.read_mem(g.c.read_u32(g.c.read_u32(0x805A00E0) + 8) + 0x98 + 0x5C + 5, 1)[0]
            found[f"game {game} {g.name}"] = FIRST_BANK + costume in _banks(g.c)
            print(game, g.name, [p.character for p in setup.players[:2]], costume, sorted(map(hex, _banks(g.c))))
        rep = online_set.play_game([a, b], game)
        assert rep["checksums"]["mismatches"] == 0 and rep["checksums"]["compared"] > 300, rep["checksums"]
        if game == 1:
            online_set.back_on_css([a, b], game)
    assert all(found.values()), ("P2's effects are gone", found)
    for g in (a, b):
        g.c.mm_cancel()
