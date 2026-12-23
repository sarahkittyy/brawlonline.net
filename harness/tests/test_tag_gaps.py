"""Versus > Names with a save whose tag records have a gap (game-code online_menu.cpp closeTagGaps).

Bug report #1002 (EmissaryRecomp, "Random Emissary crash"): the game froze for good on Versus > Names.
For a match the plugin lends empty records at the end of the save's table to the other players' tag
costumes and to skins. Brawl's name menu takes the records 0 to the number of used ones, so with such
a name left in the save it had a row for an empty record. It prints that row from a buffer nothing
wrote, and Brawl's text code (0x8006CF54) never gets past some bytes. The plugin now drops lent names
and closes gaps before a menu shows the tags.

Screenshots: run/artifacts/game-code/tag-gaps/<test>/<player>/.
"""

from __future__ import annotations

import struct
import time
import zlib
from pathlib import Path
from typing import Callable

import pytest

from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance

from test_online_game import ROOT, Game, _boot
from test_online_game import backend  # noqa: F401  (the backend fixture)

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu]

ART = ROOT / "run" / "artifacts" / "game-code" / "tag-gaps"
SAVE_DIR = Path("Wii") / "title" / "00010000" / "52534245" / "data"
SAVE_NAMES = 0x3DD8      # autosv0/1.bin: the first record's name (its controls from +0x0C)
GG = 0x805A00E0          # g_GameGlobal; +0x28 the records, the first name at +0xE0
TAGS, TAG_SIZE = 120, 0x124
NOTAP, TILT1 = "ＮｏＴａｐ", "Ｔｉｌｔ１"   # run/template-user's records 0 and 2 (of 6)
SKIN = "\ue001\ue014"    # a skin's marker (PPOM SKIN_MARK_LOCAL, E000|slot)
WALKER = range(0x8006CF54, 0x8006D1C0)   # Brawl's text walker: the freeze


def edit_save(d: Path, names: dict[int, str]) -> None:
    """The save with only these names (index: name), every record's controls as they were."""
    for name in ("autosv0.bin", "autosv1.bin"):
        f = d / SAVE_DIR / name
        b = bytearray(f.read_bytes())
        assert zlib.crc32(bytes(b[:-4])) == int.from_bytes(b[-4:], "big"), f"{f}: not a save this test knows"
        for i in range(TAGS):
            at = SAVE_NAMES + i * TAG_SIZE
            b[at:at + 12] = names.get(i, "").ljust(6, "\0").encode("utf-16-be")
        b[-4:] = zlib.crc32(bytes(b[:-4])).to_bytes(4, "big")
        f.write_bytes(bytes(b))


def records(g: Game) -> dict[int, tuple[str, bytes]]:
    """The used records in memory: index -> name, controls."""
    def u32(a: int) -> int:
        return struct.unpack(">I", g.c.read_mem(a, 4))[0]
    raw = g.c.read_mem(u32(u32(GG) + 0x28) + 0xE0, TAGS * TAG_SIZE - 0xE0)
    out = {}
    for i in range(TAGS):
        r = raw[i * TAG_SIZE:i * TAG_SIZE + 0x44]
        if r[:2] != b"\0\0":
            out[i] = (r[:12].decode("utf-16-be").split("\0")[0], r[0x0C:])
    return out


def names(g: Game) -> dict[int, str]:
    return {i: name for i, (name, _controls) in records(g).items()}


def frozen(g: Game) -> bool:
    """The game's CPU is in the text walker every time it is looked at."""
    for _ in range(8):
        if g.c.call("cpu_state")["pc"] not in WALKER:
            return False
        time.sleep(0.05)
    return True


@pytest.mark.parametrize("left,kept", [
    ({0: NOTAP, 119: SKIN}, [NOTAP]),
    ({0: NOTAP, 2: TILT1, 118: "Ｆｏｘ", 119: SKIN}, [NOTAP, TILT1]),
], ids=["skin", "gap"])
def test_names_menu_with_lent_names_in_the_save(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                                gpu_backend: str, left: dict[int, str], kept: list[str],
                                                request: pytest.FixtureRequest) -> None:
    """The save has names lent for a match (and, "gap", a tag of the player's past an empty record).
    At the menus the lent ones are gone and the player's tags are together, with their controls. Names
    opens, and erases a tag. Before: the menu froze as it opened ("skin")."""
    which = request.node.callspec.id
    u = backend.create_user(f"taggap{which}", "TGAP")
    g = _boot(dolphin, f"tag-gaps-{which}", backend, u, gpu_backend, which, "gameplay", artifacts=ART,
              before_launch=lambda d: edit_save(d, left))
    saved = (g.inst.user_dir / SAVE_DIR / "autosv0.bin").read_bytes()
    controls = {n: saved[SAVE_NAMES + i * TAG_SIZE + 0x0C:SAVE_NAMES + i * TAG_SIZE + 0x44] for i, n in left.items()}
    g.to_main_menu()
    at_menu = records(g)

    # The main menu (PLAY ONLINE highlighted) > Versus > Names, the last button.
    g.steps("tap B", "wait 60", "stick up 5", "wait 20")
    g.shot("01-main")
    g.steps("tap A 8", "wait 90")
    for button in ("DRIGHT", "DDOWN", "DDOWN", "DRIGHT"):   # FIGHT!, Rules, Special Versus, Codes, Names
        g.steps(f"tap {button} 8", "wait 30")
    g.shot("02-versus")
    g.steps("tap A 8")
    time.sleep(3)   # not "wait": a frozen game counts no frames
    assert not frozen(g), "the name menu froze the game"
    g.shot("03-names")
    assert {i: n for i, (n, _c) in at_menu.items()} == dict(enumerate(kept))
    assert {n: c for n, c in at_menu.values()} == {n: controls[n] for n in kept}

    # The row below New entry is the newest name, the last record: A asks, YES is left of NO.
    g.steps("tap DDOWN 8", "wait 30", "tap A 8", "wait 40", "tap DLEFT 8", "wait 30")
    g.shot("04-erase")
    g.steps("tap A 8")
    time.sleep(2)
    assert not frozen(g), "erasing a name froze the game"
    g.shot("05-erased")
    assert names(g) == dict(enumerate(kept[:-1]))
