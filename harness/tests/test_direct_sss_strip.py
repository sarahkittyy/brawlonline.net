"""The player strip at the top left of Brawl's own stage select, in Direct (bug report #1111: vBrawl
showed no icons there): each port's record and coin are the player locked in for the next game, on
both machines, in game 1 and after a game. P+ hides the strip but its records are the same, so this
runs on any build's template; the screenshots show the icons on vBrawl's and Combo Mode's."""
from __future__ import annotations

import sys
from pathlib import Path
from typing import Any, Callable

import pytest

from ppharness.instance import DolphinInstance

sys.path.insert(0, str(Path(__file__).resolve().parent))
import mod_adapt  # noqa: E402
from test_online_game import _connected_direct, backend, online_set, ppom  # noqa: E402,F401

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu, pytest.mark.slow]


def strip(g: Any) -> list:
    """Per port (character kind, player type: 0 human / 3 none, the coin's CSS id)."""
    sel = g.c.read_u32(g.c.read_u32(0x805A00E0) + 0x10)
    rec = g.c.read_mem(sel, 0xB8 + 0x5C * 4)
    return [(rec[0xB8 + 0x5C * i], rec[0xB9 + 0x5C * i], rec[0x0A + 4 * i]) for i in range(4)]


def test_direct_stage_select_strip_shows_both_players(backend: Any, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    def coin(css: int) -> Callable[[Path], None]:   # the character this controller placed last
        def put(user_dir: Path) -> None:
            d = Path(user_dir) / "Online" / "css-picks"
            if mod_adapt.MOD_FOLDER != "Project+":
                d = d / mod_adapt.MOD_FOLDER
            d.mkdir(parents=True, exist_ok=True)
            (d / "1.ini").write_text(f"[Selection]\nCharacter = {css}\nCostume = 0\nSlotColour = 0\n")
        return put

    a, b, _, _ = _connected_direct(backend, dolphin, gpu_backend, "direct-sss-strip", ("iris", "jack"), stocks=1,
                                   before_launch=(coin(0x00), coin(0x0C)), pick_game_1=False)
    seen = {}

    def check(game: int) -> None:
        online_set.wait(lambda: all(online_set.scene(p.c) == "scSelStage" for p in (a, b)), 60, "both on the stage select")
        locks = {ppom.read_local(p.c, ppom.find_block(p.c))["local_port"]:
                 ppom.read_local(p.c, ppom.find_block(p.c))["lock"] for p in (a, b)}
        for p in (a, b):
            p.steps("wait 60")
            p.shot(f"g{game}-strip")
            seen[game, p.name] = strip(p)
        for p in (a, b):
            got = seen[game, p.name]
            assert [r[1] for r in got] == [0, 0, 3, 3], (game, p.name, got)
            assert [r[0] for r in got[:2]] == [locks[0]["char_kind"], locks[1]["char_kind"]], (got, locks)
            assert [r[2] for r in got[:2]] == [0x00, 0x0C] == [locks[0]["css"], locks[1]["css"]], (got, locks)

    check(1)
    online_set.play_game([a, b], 1, winner=a)
    online_set.wait(lambda: all(online_set.scene(p.c) == "scSelctCharacter" for p in (a, b)), 90, "both back on the CSS")
    for p in (a, b):
        p.steps("wait 90")
    for p in (a, b):
        p.steps("tap START 8", "wait 10")
    check(2)
