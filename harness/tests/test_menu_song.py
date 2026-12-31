"""The menus' song plays on from one menu to the next (bug report #1203, 2026-12-31: "can we make it
so the menu music doesnt reset so frequently").

Each menu that opens draws a song of Menu.tlst and starts it, unless it is the one that plays: with
several songs in the list the main menu's was cut off by the character select's, and online the
character select began another for a moment between the stage select and the match. The menus' list
here has twelve songs with the same odds, so that a new draw nearly always gives another one.

    python -m pytest harness/tests/test_menu_song.py

PPHARNESS_PLUGIN=<old PPOnline.rel> shows the bug.
"""

from __future__ import annotations

import re
from pathlib import Path
from typing import Callable, Iterator

import pytest

from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance
from ppharness.recomp import game_output

from test_hidden_songs import tracklist
from test_online_game import _connected_direct, online_set
from test_online_unranked import _backend

import patch_sd  # noqa: E402  (tools/sdcard, on the path from test_online_game)

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu]

SONGS = [
    "Animal Crossing/2.00 a.m.",
    "DK/DK Island Swing (DKC.TF)",
    "F-Zero/Like a Snake",
    "Fire Emblem/Battling Marth (FEF)",
    "Golden Sun/Battle with Saturos",
    "Kid Icarus/In the Space-Pirate Ship",
    "Kirby/Another Dimension",
    "Konami/Aquarius (ReBirth)",
    "Mario/Battle Canyon",
    "Melee/Break the Targets",
    "Metal Gear/Ascent",
    "Metroid/Brinstar (SSB)",
]


@pytest.fixture(scope="module")
def backend(tmp_path_factory: pytest.TempPathFactory) -> Iterator[OnlineBackend]:
    yield from _backend(tmp_path_factory)


def _menus(log: str) -> list[list[str]]:
    """The songs that started in each stretch of menus, from the boot or a match to the next match."""
    out: list[list[str]] = [[]]
    for scene, song in re.findall(r"-> (scMelee|scSelctCharacter)\b|SDStreamOpen \(slot:1\)[^\n]*/strm/([^\n]+)\.brstm", log):
        if scene == "scMelee":
            out.append([])
        elif song in SONGS:
            out[-1].append(song)
    return out


def test_the_menu_song_plays_on(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                gpu_backend: str) -> None:
    menu = tracklist([(0xF000 + i, song, 10) for i, song in enumerate(SONGS)])

    def lists(d: Path) -> None:
        patch_sd.patch_image(d / "Wii" / "sd.raw", [
            (menu, f"/Project+/pf/sound/{folder}/Menu.tlst") for folder in ("tracklist", "netplaylist")])

    a, b, _, _ = _connected_direct(backend, dolphin, gpu_backend, "menu-song", ("mena", "menb"), stocks=1,
                                   inst_names=("menu-a", "menu-b"), before_launch=(lists, lists))
    online_set.play_set([a, b], games=2, mode="direct")
    for g in (a, b):
        log = game_output(g.inst)
        g.c.mm_cancel()
        menus = _menus(log)
        print(g.inst.name, menus)
        # One song from the main menu to game 1, by the character and stage selects; one from game 1 to 2.
        assert len(menus) >= 3 and [len(m) for m in menus[:2]] == [1, 1], (g.inst.name, menus)
        # Each match began its own song, the first of them too.
        for match in re.findall(r"-> scMelee\b(.*?)scMelee -> ", log, re.S):
            assert re.search(r"SDStreamOpen[^\n]*\.brstm", match), (g.inst.name, match[-2000:])
