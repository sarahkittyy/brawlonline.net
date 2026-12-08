"""A search of several games on the Unranked / Ranked character select (docs/design/game-switch.md
§4.6): the launcher's list in ``<User>/Online/search-games.json``, the games line under the grid,
WAITING / ROOM where Ranked shows the rating, and the games button where a room's PUBLIC is
("3 GAMES" / "1 GAME"), which cuts the search to this game only and back; the choice is written
back to the file, and a search's ticket names the list's other games (Dolphin's log).

Instances are named ``sg-*``. Screenshots go to ``run/artifacts/game-bridge/search-games/``. Needs
what ``test_online_unranked.py`` needs.
"""

from __future__ import annotations

import json
import struct
import time
from pathlib import Path
from typing import Callable, Iterator

import pytest

from ppharness.backend import OnlineBackend
from ppharness.client import PadInput
from ppharness.instance import DolphinInstance

from test_online import _make_backend, _wait
from test_online_game import Game, _boot

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu]

TEST = "search-games"
GAMES = [
    {"key": "Project+:bc298983bc1e2e55afc2156e77069341", "name": "Project+"},
    {"key": "Cobalt:fe22b89a8cf4cdaac89bc39227111c9f", "name": "Cobalt X"},
    {"key": "rex_:747b3fc31200c2aea36293fa91b2c657", "name": "REX"},
]
BUTTON_GAMES = 0x32            # rules_button.cpp: the games button's hand button number
HAND_X = 0x90                  # muSelCharHand: x, y
SCR_SHOWN = 12                 # online_menu.cpp's scratch[12]: 0x40000000 the games line printed


@pytest.fixture(scope="module")
def backend() -> Iterator[OnlineBackend]:
    be = _make_backend()
    try:
        yield be
    finally:
        be.stop()


def _write_games(d: Path, only: bool = False) -> None:
    (d / "Online").mkdir(parents=True, exist_ok=True)
    (d / "Online" / "search-games.json").write_text(
        json.dumps({"version": 1, "games": GAMES, "onlyThis": only}), encoding="utf-8")


def _read_games(g: Game) -> dict:
    return json.loads((Path(g.inst.user_dir) / "Online" / "search-games.json").read_text(encoding="utf-8"))


def _u32(g: Game, a: int) -> int:
    return struct.unpack(">I", g.c.read_mem(a, 4))[0]


def _task(g: Game) -> int:
    return _u32(g, _u32(g, _u32(g, 0x805A0060) + 4) + 0x400)


def _hand(g: Game) -> tuple[float, float]:
    h = _u32(g, _u32(g, _task(g) + 0x44) + 0x1A8)
    return struct.unpack(">ff", g.c.read_mem(h + HAND_X, 8))


def _hand_button(g: Game) -> int:
    return _u32(g, _u32(g, _u32(g, _task(g) + 0x44) + 0x1A8) + 0xAC)


def ppom_sym(g: Game, name: str) -> int:
    """A plugin symbol's address (test_rooms_ui's ppom_sym, for this module's Game)."""
    import test_rooms_ui

    class _G:
        c = g.c

        @staticmethod
        def u32(a: int) -> int:
            return _u32(g, a)
    return test_rooms_ui.ppom_sym(_G, name)   # type: ignore[arg-type]


def _look(g: Game, own_scale: float, own_dy: float, line_down: float, line_scale: float) -> None:
    """online_menu.cpp g_gamesLook: WAITING / ROOM's scale and nudge, the games line's place and scale."""
    g.c.write_mem(ppom_sym(g, "g_gamesLook"), struct.pack(">4f", own_scale, own_dy, line_down, line_scale))
    g.steps("wait 10")


def _button(g: Game) -> dict:
    """g_gamesButton (rules_button.cpp): made, presses, hits, its colL / colR rect."""
    made, presses, hits, l, r, t, b = struct.unpack(">3I4f", g.c.read_mem(ppom_sym(g, "g_gamesButton"), 0x1C))
    return {"made": made, "presses": presses, "hits": hits, "rect": (l, r, t, b)}


def _hand_to(g: Game, x: float, y: float, tol: float = 0.4) -> None:
    """Closed loop: the stick toward (x, y) until the hand is there (test_rooms_ui's)."""
    for _ in range(120):
        hx, hy = _hand(g)
        dx, dy = x - hx, y - hy
        if abs(dx) <= tol and abs(dy) <= tol:
            return
        def axis(d: float) -> int:
            if abs(d) <= tol:
                return 128
            v = max(45, min(127, int(abs(d) * 15)))
            return 128 + (v if d > 0 else -v)
        near = max(abs(dx), abs(dy)) < 1.5
        g.c.pad_script(0, [PadInput(main=(axis(dx), axis(dy)), hold=1 if near else 3), PadInput(hold=2)])
        g.steps("wait 3" if near else "wait 5")
    raise AssertionError(f"hand did not reach {(x, y)}: {_hand(g)}")


def _press_games(g: Game) -> None:
    l, r, t, b = _button(g)["rect"]
    _hand_to(g, (l + r) / 2, (t + b) / 2)
    _wait(lambda: _hand_button(g) == BUTTON_GAMES, 5, "the hand on the games button")
    presses = _button(g)["presses"]
    g.steps("tap A 4", "wait 40")
    assert _button(g)["presses"] == presses + 1


def _line_shown(g: Game) -> None:
    _wait(lambda: g.debug_scratch()[SCR_SHOWN] & 0x40000000, 15, "the games line")
    _wait(lambda: _button(g)["made"] > 0, 15, "the games button")
    g.steps("wait 30")


def test_search_games_on_the_css(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                 gpu_backend: str) -> None:
    u = backend.create_user("gina", "GINA")
    g = _boot(dolphin, "sg-a", backend, u, gpu_backend, TEST, "gameplay", before_launch=lambda d: _write_games(d))
    g.to_main_menu()
    g.to_online_page()
    g.to_css("ranked")
    _line_shown(g)
    g.shot("10-ranked-3-games")
    # PPHARNESS_SG_LOOKS="scale,dy,down,lineScale;...": other looks to compare (screenshots only).
    import os
    looks = [x for x in os.environ.get("PPHARNESS_SG_LOOKS", "").split(";") if x]
    for i, look in enumerate(looks):
        _look(g, *[float(v) for v in look.split(",")])
        g.steps("wait 20")
        g.shot(f"look-{i}-{look.replace(',', '_')}")
    if looks:
        _look(g, 0.56, 9.0, 70.0, 0.6)

    # The games button: this game only (written back for the launcher), and back to the list.
    _press_games(g)
    _wait(lambda: _read_games(g)["onlyThis"] is True, 5, "onlyThis in the file")
    assert [x["key"] for x in _read_games(g)["games"]] == [x["key"] for x in GAMES]
    g.steps("wait 30")
    g.shot("11-ranked-this-game-only")
    _press_games(g)
    _wait(lambda: _read_games(g)["onlyThis"] is False, 5, "the list again")
    g.steps("wait 30")
    g.shot("12-ranked-3-games-again")

    # A search names the list's other games in its ticket.
    mark = g.mark()
    n = g.finds()
    g.press_until("START", lambda: g.finds() > n, "FIND_OPPONENT")
    g.inst.wait_for_log(r"\[Matchmaking\] Searching 2 more game\(s\): Cobalt:fe22.*, rex_:747b", timeout=15, since=mark)
    time.sleep(2)
    g.shot("13-ranked-searching")


def test_search_games_unranked_and_the_room_banner(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                                   gpu_backend: str) -> None:
    u = backend.create_user("hugo", "HUGO")
    g = _boot(dolphin, "sg-b", backend, u, gpu_backend, TEST, "gameplay", before_launch=lambda d: _write_games(d))
    g.to_main_menu()
    g.to_online_page()
    g.to_css("unranked")
    _line_shown(g)
    g.shot("20-unranked-3-games")
    n = g.finds()
    g.press_until("START", lambda: g.finds() > n, "FIND_OPPONENT")
    time.sleep(4)
    g.shot("21-unranked-room-banner")
