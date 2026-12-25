"""The stage select's strike art follows the strike table when stages come off it
(game-code/PPOnline/source/stage_legal.cpp drawStrikes; board card, 2026-12-09).

P+'s strike art (Random.asm's buttonProc hook) redraws a page only by adding the X: a stage whose
strike comes off kept its X until the cursor went over it. Ranked's list grows when the stage
select opens on the step before (game 2's ban showed every stage with the X, on REX and P+), so
the plugin draws the page's art itself while it restricts the stage select.

Boots the template's build offline with the plugin on its card, goes to the Versus stage select
(P+'s striking is on there), strikes every stage of the page through P+'s table (P+ draws the X on
all), then turns on the debug restriction (CFG_SSS_LEGAL: P+'s legal list), which takes most strikes
off again. Every icon's frame must then say what the table says (+400.0: the X), on this page and
the next, and a struck stage under the cursor is still no selection. It also opens the stage
select restricted and checks the art from its first frames. On REX:
PPHARNESS_TEMPLATE=<a REX template> PPHARNESS_MOD_FOLDER=rex_.

    python -m pytest harness/tests/test_sss_strike_art.py
"""

from __future__ import annotations

import struct
import sys
from typing import Any, Callable

import pytest

from ppharness import brawl as B
from ppharness import paths
from ppharness.instance import DolphinInstance, InstanceConfig

import mod_adapt
from test_sss_strike_hint import sym

ROOT = paths.workspace_root()
sys.path.insert(0, str(ROOT / "tools" / "sdcard"))
sys.path.insert(0, str(ROOT / "tools" / "gamecode"))
import patch_sd  # noqa: E402
import ppom  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu]

PLUGIN = paths.plugin_path()
ART = ROOT / "run" / "artifacts" / "game-code" / "sss-strike-art"
# The .rss path string of the build's stage select design (build.cpp V32_PATH / OLD_STAGE_PATH);
# P+'s page index and strike table are 0x19 and 0x1A after it.
RSS_PATH = {"rex_": 0x806AEDE0}.get(mod_adapt.MOD_FOLDER, 0x8042C808)
PAGE_INDEX, STRIKE_TABLE = RSS_PATH + 0x19, RSS_PATH + 0x1A
CFG_SSS_LEGAL = 1 << 4
STRUCK = 400.0


def icons(c: Any) -> list[tuple[bool, float]]:
    """Per icon of the page shown: (its strike bit, its frame)."""
    v = B.read_sss(c.read_mem)
    assert v is not None
    n = c.read_mem(v.task + 0x230, 1)[0]
    page = c.read_mem(B.SSS_CURRENT_PAGE, 1)[0]
    ext, main = struct.unpack(">HI", B.read_stage_strikes(c.read_mem)[6 * page:6 * page + 6])
    out = []
    for pos in range(n):
        frame = -1.0   # no icon yet
        p = struct.unpack(">I", c.read_mem(v.task + 0x8C + 4 * pos, 4))[0]
        for off in (0x14, 0x10):
            p = struct.unpack(">I", c.read_mem(p + off, 4))[0] if 0x80000000 <= p < 0x94000000 else 0
        if 0x80000000 <= p < 0x94000000:
            frame = struct.unpack(">f", c.read_mem(p + 0x18, 4))[0]
        bit = (main >> pos) & 1 if pos < 31 else (ext >> (pos - 31)) & 1
        out.append((bool(bit), frame))
    return out


def wrong(art: list[tuple[bool, float]]) -> list[int]:
    return [pos for pos, (struck, frame) in enumerate(art) if struck != (frame >= STRUCK)]


def test_strike_art_follows_the_table(dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    if not PLUGIN.exists():
        pytest.skip(f"{PLUGIN} not built (game-code/build.sh)")
    inst = dolphin("ssart", config=InstanceConfig(cpu_thread=True, video_backend=gpu_backend,
                                                  standard_controllers=(0, 1)), client_timeout=60.0)
    d = inst.create()
    patch_sd.patch_image(d / "Wii" / "sd.raw", [(PLUGIN.read_bytes(), patch_sd.plugin_sd_path(PLUGIN))])
    inst.launch()
    inst.connect()
    c = inst.client
    c.wait_state("running", timeout=120)
    ART.mkdir(parents=True, exist_ok=True)
    name = mod_adapt.MOD_FOLDER or "Project+"
    B.wait_scene(c, [B.Scene.MAIN_MENU, B.Scene.CSS], 60 * 60)
    B.step(c, 120)
    if B.read_scene(c.read_mem).scene is B.Scene.MAIN_MENU:
        for buttons in (["B"], ["DUP"], ["A"], ["A"]):
            B.tap(c, 0, buttons, hold=4, release=4)
            B.step(c, 60)
    B.wait_scene(c, [B.Scene.CSS], 60 * 20)
    B.step(c, 60)
    B.wait_css_ready(c, [0, 1])
    for p in (0, 1):
        B.css_pick_character(c, p, B.CSS_ID["mario"])
    # The stage select opens restricted: its art is the table's from the first frames on.
    ppom.set_cfg_bits(c, CFG_SSS_LEGAL)
    B.css_start(c, 0)
    B.wait_scene(c, [B.Scene.SSS], 60 * 20)
    seen = []
    for _ in range(90):
        v = B.read_sss(c.read_mem)
        if v is not None and c.read_mem(v.task + 0x230, 1)[0]:
            page = c.read_mem(B.SSS_CURRENT_PAGE, 1)[0]
            seen.append((B.read_stage_strikes(c.read_mem)[6 * page:6 * page + 6].hex(), wrong(icons(c))))
        B.step(c, 1)
    print("opening (table, wrong icons) per frame:", seen)
    c.screenshot(ART / f"{name}-0-opened.png")
    assert seen and not seen[-1][1], seen
    ppom.set_cfg_bits(c, CFG_SSS_LEGAL, False)
    B.step(c, 30)

    # Every stage of the page struck through P+'s table: P+ draws the X on all of them.
    page = c.read_mem(B.SSS_CURRENT_PAGE, 1)[0]
    # (Project M's striking, Brawl Minus: a bit a slot, and it draws the X only at a strike.)
    own_table = not B.project_m_stage_design(c.read_mem)
    if own_table:
        c.write_mem(STRIKE_TABLE + 6 * page, b"\xff" * 6)
        c.write_mem(PAGE_INDEX, b"\xff")
    else:
        c.write_mem(B.PM_STRIKES, b"\xff" * 12)
    B.step(c, 10)
    art = icons(c)
    c.screenshot(ART / f"{name}-1-all-struck.png")
    assert art and (not own_table or all(f >= STRUCK for _, f in art)), art

    # The restriction takes most strikes off again: the X comes off those.
    def draws() -> int:
        return struct.unpack(">I", c.read_mem(sym(c, "g_sssStrikeDraws"), 4))[0]
    try:
        before = draws()
    except KeyError:   # a plugin from before drawStrikes (to see the stale X)
        before = None
    ppom.set_cfg_bits(c, CFG_SSS_LEGAL)
    B.step(c, 30)
    art = icons(c)
    c.screenshot(ART / f"{name}-2-legal.png")
    assert any(not s for s, _ in art) and any(s for s, _ in art), art
    assert not wrong(art), (wrong(art), art)
    assert before is None or draws() > before

    # A struck stage under the cursor is no selection (P+'s own check reads the X's frame).
    pos = next(p for p, (s, _) in enumerate(art) if s)
    B.sss_pick_stage(c, B.read_stage_pages(c.read_mem)[page][pos], 0, button="")
    B.step(c, 10)
    assert struct.unpack(">i", c.read_mem(B.read_sss(c.read_mem).task + B.SSS_SELECTED, 4))[0] == -1
    assert icons(c)[pos][1] >= STRUCK

    # The next page is drawn from the table too.
    B.sss_hover_item(c, B.SSS_ITEM_PAGE, 0)
    B.tap(c, 0, ["A"], hold=4, release=4)
    B.step(c, 60)
    assert c.read_mem(B.SSS_CURRENT_PAGE, 1)[0] != page
    art = icons(c)
    c.screenshot(ART / f"{name}-3-next-page.png")
    assert art and not wrong(art), (wrong(art), art)
