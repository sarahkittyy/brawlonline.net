"""The random filter shown on the offline character select's grid (filter_view.cpp): the characters
out of it grey while L is held with the coin in the hand, and each player's count on '?'. Two
controllers, no server. Runs on whatever card the harness has (PPHARNESS_TEMPLATE,
PPHARNESS_MOD_FOLDER): every build's grid has its own number of icons and its own place for them."""
from __future__ import annotations

import os
import struct
from typing import Callable

import pytest

from ppharness import brawl as B
from ppharness.instance import DolphinInstance, InstanceConfig
from test_online_game import PLUGIN   # (puts tools/ on the path for patch_sd)
from test_ranked_sss_portraits import _sym
import patch_sd  # noqa: E402
import test_solo_pokemon_modules as SP

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu]

FOLDER = os.environ.get("PPHARNESS_MOD_FOLDER") or "Project+"


class _Map:
    def __init__(self, c):
        self.c = c


def test_random_filter_shown_on_the_grid(dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    inst = dolphin("filterview", config=InstanceConfig(cpu_thread=True, video_backend=gpu_backend,
                                                       standard_controllers=(0, 1)), client_timeout=60.0)
    d = inst.create()
    patch_sd.patch_image(d / "Wii" / "sd.raw", [(PLUGIN.read_bytes(), patch_sd.plugin_sd_path(PLUGIN))])
    inst.launch()
    inst.connect()
    c = inst.client
    c.wait_state("running", timeout=120)
    B.wait_scene(c, [B.Scene.MAIN_MENU, B.Scene.CSS], 60 * 90)
    B.step(c, 120)
    if B.read_scene(c.read_mem).scene is B.Scene.MAIN_MENU:
        for b in SP.BUILDS.get(FOLDER, (("B", "DUP", "A", "A"),))[0]:
            B.tap(c, 0, [b], hold=4, release=4)
            B.step(c, 60)
    B.wait_scene(c, [B.Scene.CSS], 60 * 20)
    B.step(c, 90)
    pools, seen = _sym(_Map(c), "g_randomFilter"), _sym(_Map(c), "g_filterView")

    def pool(pad: int) -> set[int]:
        m = c.read_mem(pools + 32 * pad, 32)
        return {i for i in range(256) if m[i >> 3] >> (i & 7) & 1}

    def view() -> tuple[int, int, int]:
        """The icons with a character, those in grey, the model's materials."""
        return struct.unpack(">3I", c.read_mem(seen, 12))

    def hover(port: int, css: int) -> None:
        for _ in range(4):
            B.css_pick_character(c, port, css, timeout_frames=5400)
            B.tap(c, port, ["B"], hold=2, release=10)
            a = B.read_css_area(c.read_mem, port)
            if a.in_hand and a.character == css:
                return
        raise AssertionError(a)

    def hold(port: int, *buttons: str) -> None:
        c.pad_set(port, {"buttons": ["L", *buttons], "l": 255})

    def tap_l(port: int) -> None:
        B.tap(c, port, ["L"], hold=3, release=10)

    mario, fox, marth = B.CSS_ID["mario"], B.CSS_ID["fox"], B.CSS_ID["marth"]
    B.css_join(c, 1)

    # A tap shows what it did, then the grid is its own again.
    hover(0, mario)
    tap_l(0)
    icons, grey, mats = view()
    assert pool(0) == {mario} and icons > 30 and mats > 0
    assert grey == icons - 2, "all but Mario and '?'"
    B.step(c, 120)
    assert view()[1] == 0
    hover(0, fox)
    tap_l(0)
    hover(1, marth)
    tap_l(1)
    B.step(c, 120)
    assert (pool(0), pool(1), view()[1]) == ({mario, fox}, {marth}, 0)

    # Held: the filter of the player who pressed last, for as long as they hold. (Held past the 30
    # frames of a tap; a frame can be two of the harness's steps.)
    hold(0)
    B.step(c, 50)
    assert view()[1] == icons - 3
    hold(1)
    B.step(c, 90)
    assert view()[1] == icons - 2
    B.neutral(c, 1)
    B.step(c, 120)
    assert (pool(0), pool(1), view()[1]) == ({mario, fox}, {marth}, icons - 3)
    # The coin put down ends it, L held or not.
    hold(0, "A")
    B.step(c, 4)
    hold(0)
    B.step(c, 20)
    assert B.read_css_area(c.read_mem, 0).placed and view()[1] == 0
    B.neutral(c, 0)

    # Left while it shows: the next character select's grid is plain and the filters are kept.
    hover(0, fox)
    hold(0)
    B.step(c, 10)
    assert view()[1] > 0
    hold(0, "B")
    B.wait_scene(c, [B.Scene.MAIN_MENU], 900)
    B.neutral(c, 0)
    B.step(c, 90)
    assert view() == (0, 0, 0)
    B.tap(c, 0, ["A"], hold=4, release=4)
    B.wait_scene(c, [B.Scene.CSS], 900)
    B.step(c, 90)
    assert (pool(0), pool(1), view()[1]) == ({mario, fox}, {marth}, 0)

    # '?': held it only shows, tapped it clears.
    hover(0, B.CSS_RANDOM)
    hold(0)
    B.step(c, 90)
    assert view()[1] == icons - 3
    B.neutral(c, 0)
    B.step(c, 120)
    assert pool(0) == {mario, fox}
    tap_l(0)
    assert (pool(0), pool(1), view()[1]) == (set(), {marth}, 0)
