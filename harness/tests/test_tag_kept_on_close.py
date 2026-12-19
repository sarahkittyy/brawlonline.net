"""A name tag made on a character select is kept when the game window is closed there.

Brawl writes a tag it makes on a CSS (the tag list's New entry, its name keyboard) to autosv0/1.bin
only when the CSS is left, or as the game shuts down: its power callback sets g_gfShutdownManager's
m_powerOff and gfShutdownManager::update writes the save before OSShutdownSystem. Dolphin's Stop
presses the power button (DolphinQt MainWindow::RequestStop) outside a session; EmissaryRecomp's
close ended the process at once, so the tag was gone at the next start (Brawl Online's board,
2026-12-18: tags lost on every restart, on EmissaryRecomp). The recomp's close now presses the
power button too (its hle/os/os_reset.cpp GameShutdown).

Recomp only (the harness's NoGUI Dolphin stops at once): run with PPHARNESS_RECOMP.
Screenshots: run/artifacts/game-code/tag-kept-on-close/<test>/<player>/.
"""

from __future__ import annotations

import os
import struct
import time
from pathlib import Path
from typing import Callable

import pytest

from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance
from ppharness.recomp import RecompInstance

from test_online import _wait
from test_online_game import ROOT, Game, _boot
from test_online_game import backend  # noqa: F401  (the backend fixture)
from test_rooms_game import CSS, menu_state, to_with_friends

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu,
              pytest.mark.skipif(not os.environ.get("PPHARNESS_RECOMP"), reason="PPHARNESS_RECOMP is not set")]

ART = ROOT / "run" / "artifacts" / "game-code" / "tag-kept-on-close"
GG = 0x805A00E0          # g_GameGlobal
TAGS = 120               # the save's tag records
TAG_SIZE = 0x124         # one record: the name (5 UTF-16 characters and a 0), then its controls
SAVE = Path("title") / "00010000" / "52534245" / "data" / "autosv0.bin"


def u32(g: Game, a: int) -> int:
    return struct.unpack(">I", g.c.read_mem(a, 4))[0]


def tag_names(g: Game) -> list[str]:
    """The tag names in the save in memory (g_GameGlobal+0x28 the save's name records, +0xE0 the
    first, as test_special_modes' name_first_tag), "" for an empty record."""
    first = u32(g, u32(g, GG) + 0x28) + 0xE0
    raw = g.c.read_mem(first, TAGS * TAG_SIZE)
    return [raw[i * TAG_SIZE:i * TAG_SIZE + 12].decode("utf-16-be", errors="replace").split("\0")[0]
            for i in range(TAGS)]


def save_file(inst: DolphinInstance) -> Path:
    assert isinstance(inst, RecompInstance)
    return inst.recomp_dir / "UserData" / "NAND" / SAVE


def to_direct_css(g: Game) -> None:
    """WITH FRIENDS > Direct 1v1 (where the cursor starts)."""
    to_with_friends(g)
    g.steps("wait 30")
    g.steps("tap A", "wait 400", f"until {CSS} 600", "wait 60")
    _wait(lambda: menu_state(g) == 3, 10, "Direct's CSS")
    g.shot("00-direct-css")


def make_tag(g: Game) -> None:
    """The hand rests on the player's name plate: A opens the tag list (PLAYER 1 highlighted, New
    entry above it), UP and A on New entry opens Brawl's name keyboard (keys of letters, as a
    phone's, its cursor on the first): RIGHT and A types A from ABC, RIGHT and A types D from DEF,
    four DOWNs reach OK! and A takes the name "AD"."""
    g.steps("tap A 8", "wait 40")
    g.shot("01-tag-list")
    g.steps("tap DUP 8", "wait 20", "tap A 8", "wait 90")
    g.shot("02-keyboard")
    g.steps("tap DRIGHT 8", "wait 15", "tap A 8", "wait 20", "tap DRIGHT 8", "wait 15", "tap A 8", "wait 20")
    g.shot("03-typed")
    g.steps(*["tap DDOWN 8", "wait 15"] * 4)
    g.shot("04-ok")
    g.steps("tap A 8", "wait 90")
    g.shot("05-made")


def test_tag_made_on_the_css_is_kept_after_closing_the_window(backend: OnlineBackend,
                                                              dolphin: Callable[..., DolphinInstance],
                                                              gpu_backend: str) -> None:
    """Direct's CSS: a new tag made with the tag list's New entry is in the save in memory, not yet
    in autosv0.bin. The window closed there (its X): the game shuts down, autosv0.bin has the tag,
    and the process ends with code 0 within a few seconds. Before (v0.7.28): the process ended
    0.2 s after the close and autosv0.bin had no new tag."""
    test = "css-tag-then-close"
    u = backend.create_user("tagclose", "TGCL")
    g = _boot(dolphin, "tagclose-a", backend, u, gpu_backend, test, "gameplay", artifacts=ART)
    g.to_main_menu()
    g.to_online_page()
    to_direct_css(g)
    before = tag_names(g)
    on_disk = save_file(g.inst).read_bytes()
    make_tag(g)
    after = tag_names(g)
    new = [name for name in after if name and name not in before]
    assert new, f"no new tag in memory: {after[:8]}"
    name = new[0].encode("utf-16-be")
    assert name not in on_disk
    assert save_file(g.inst).read_bytes() == on_disk, "the save was written before the close"

    g.inst.log.mark()
    t0 = time.monotonic()
    assert isinstance(g.inst, RecompInstance) and g.inst.close_window() >= 1, "no recomp window to close"
    proc = g.inst.process
    assert proc is not None
    code = proc.wait(timeout=30)
    took = time.monotonic() - t0
    saved = save_file(g.inst).read_bytes()
    print(f"new tag {new[0]!r}; the process ended {took:.2f} s after the close with code {code}")
    assert name in saved, f"the tag {new[0]!r} is not in autosv0.bin after the close"
    assert code == 0
    # The game's own shutdown (its save, then gfApplication::reset), not the 8 s limit.
    assert took < 5, f"the close took {took:.1f} s"
