"""A fighter goes into its Final Smash only while it has one (final_smash.cpp).

Combo Mode 1.2.1's Marth goes from up taunt to his Final Smash (status 0x116) on a B press, its
moveset's own term, Smash Ball or not. On a game whose entry of mm's games table has
`layout.finalSmashGuard` (Combo Mode's alone) the plugin refuses a fighter's request for 0x116 from a
taunt while its Final work flag is off. The test writes the entry's layout into the plugin on the
character select, as Dolphin does from mm's hello-resp.

Offline Versus on Combo Mode's template with the built plugin on the card (P+ has no such term;
other builds are skipped), P1 Marth against P2 Mario on Final Destination. P1 taunts up and
presses B during the taunt; the fighter's statuses are read every frame:

- ``none``: no Final Smash: P1 taunts and is never in 0x116.
- ``given``: P1 is given its Final Smash at the last countdown frame (PPR_GPRB_FORCE_FINAL=1:
  ftManager::setFinal, as a broken Smash Ball does) under a gprb sync test: the same taunt and B
  start it (0x116), so a fighter with one is not stopped, and no checksum differs.
- ``unguarded``: the layout written without `finalSmashGuard`, as on any other game: the taunt's
  0x116 is not refused (the Final Smash plays, Smash Ball or not, as Combo's moveset says).

    PPHARNESS_TEMPLATE=run/scratch/combo/template PPHARNESS_DOLPHIN_DIR=run/bin/combo \
    PPHARNESS_MOD_FOLDER=ComboMode+/rsbe python -m pytest harness/tests/test_final_smash_needs_one.py

``PPHARNESS_PLUGIN=card`` keeps the card's own plugin (the check of a plugin without this).

``test_moveset_0x116_lands``: nothing is refused on another game. Cobalt 1.35.1's Sora goes from his
air down special's fall to 0x116 when he is on the ground, his landing (bug report #784): P1 Sora
jumps, does down B in the air and must be in 0x116 once down, then out of it.

    PPHARNESS_TEMPLATE=<mod_template.py of Cobalt 1.35.1's card> python -m pytest \
        harness/tests/test_final_smash_needs_one.py -k lands
"""

from __future__ import annotations

import os
import sys
from pathlib import Path
from typing import Any, Callable, List

import pytest

from ppharness import brawl as B
from ppharness import paths
from ppharness.instance import DolphinInstance, InstanceConfig

ROOT = paths.workspace_root()
sys.path.insert(0, str(ROOT / "tools" / "sdcard"))
sys.path.insert(0, str(ROOT / "tools" / "gamecode"))
import patch_sd  # noqa: E402
import ppom  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu]

PLUGIN_ENV = os.environ.get("PPHARNESS_PLUGIN") or ""
PLUGIN = Path(PLUGIN_ENV or ROOT / "game-code" / "PPOnline" / "PPOnline.rel")
STATUS_FINAL = 0x116
STATUS_APPEAL = 0x10C
# Per build: the menu route from the ONLINE page to the Versus CSS, the CSS ids of Marth and Mario.
BUILDS = {
    "ComboMode+/rsbe": (("B", "DUP", "DLEFT", "DLEFT", "A", "A"), (0x11, 0x00)),
}
# Builds with a moveset that asks for 0x116 outside a taunt: the route, the CSS ids of the fighter
# (Cobalt: CSSSlot6f.dat, Sora's FighterConfig 0x6f) and of P2.
LANDS = {
    "Cobalt": (("B", "DUP", "DLEFT", "DLEFT", "A", "A"), (0x6F, 0x00)),
}


def p1_status(c: Any) -> int:
    for p in B.read_players(c.read_mem):
        if p.port == 0 and p.action is not None:
            return int(p.action)
    return -1


def start_versus(dolphin: Callable[..., DolphinInstance], gpu_backend: str, name: str, route, p1: int, p2: int,
                 env: dict | None = None, guard: bool = True, before_match: Callable[[Any], None] | None = None) -> Any:
    """Offline Versus on Final Destination, P1 ``p1`` against P2 ``p2`` (CSS ids), 1 stock 1 minute.
    ``guard`` False leaves `finalSmashGuard` out of the layout written."""
    keep_card_plugin = PLUGIN_ENV == "card"
    if not keep_card_plugin and not PLUGIN.exists():
        pytest.skip(f"{PLUGIN} not built (game-code/build.sh)")
    inst = dolphin(name, config=InstanceConfig(cpu_thread=True, video_backend=gpu_backend),
                   client_timeout=60.0, env=env or {})
    d = inst.create()
    if not keep_card_plugin:
        patch_sd.patch_image(d / "Wii" / "sd.raw", [(PLUGIN.read_bytes(), patch_sd.plugin_sd_path(PLUGIN))])
    inst.launch()
    inst.connect()
    c = inst.client
    c.wait_state("running", timeout=120)
    B.wait_scene(c, [B.Scene.MAIN_MENU], 60 * 60)
    B.step(c, 120)
    for button in route:
        B.tap(c, 0, [button], hold=4, release=4)
        B.step(c, 60)
    B.wait_scene(c, [B.Scene.CSS], 60 * 20)
    B.step(c, 60)
    # The game's layout (mm's games table), as Dolphin writes it on the menus from mm's hello-resp.
    layout = ppom.layout_of(os.environ.get("PPHARNESS_MOD_FOLDER") or "Project+")
    if not guard:
        layout.pop("finalSmashGuard", None)
    if layout:
        assert ppom.write_layout(c, ppom.find_block(c), layout), "the plugin has no LAYOUT"
    B.write_rules(c, 1, 1)
    B.wait_css_ready(c, [0, 1])
    B.css_pick_character(c, 0, p1, timeout_frames=5400)
    B.css_pick_character(c, 1, p2, timeout_frames=5400)
    B.css_start(c, 0)
    B.sss_pick_stage(c, B.STAGE_KIND["final_destination"], 0)
    if before_match:
        before_match(c)
    B.wait_match_start(c)
    B.step(c, 120)
    return c


def test_moveset_0x116_lands(dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    folder = os.environ.get("PPHARNESS_MOD_FOLDER") or "Project+"
    if folder not in LANDS:
        pytest.skip(f"no moveset known to ask for 0x116 on {folder}")
    route, (p1, p2) = LANDS[folder]
    c = start_versus(dolphin, gpu_backend, "fs-lands", route, p1, p2)
    grounded = p1_status(c)
    assert grounded not in (-1, STATUS_FINAL), hex(grounded)

    # Jump, then down B in the air.
    B.tap(c, 0, ["X"], hold=3, release=1)
    B.step(c, 8)
    B.tap(c, 0, ["B"], hold=3, release=1, main=(128, 0))
    seen: List[int] = []
    for _ in range(300):
        B.step(c, 1)
        seen.append(p1_status(c))
    print("P1 statuses:", " ".join(f"{s:#x}" for s in seen))
    assert STATUS_FINAL in seen, "P1 never landed into 0x116 (stuck in the fall)"
    assert seen[-1] != STATUS_FINAL and seen.index(STATUS_FINAL) < len(seen) - 1, "P1 stayed in 0x116"


@pytest.mark.parametrize("final", ["none", "given", "unguarded"])
def test_final_smash_needs_one(dolphin: Callable[..., DolphinInstance], gpu_backend: str, final: str) -> None:
    folder = os.environ.get("PPHARNESS_MOD_FOLDER") or "Project+"
    if folder not in BUILDS:
        pytest.skip(f"no Final Smash taunt known for {folder}")
    route, (marth, mario) = BUILDS[folder]
    env = {"PPR_GPRB_FORCE_FINAL": "1"} if final == "given" else {}

    def synctest(c: Any) -> None:
        if final == "given":
            c.call("gprb_synctest", distance=2, hash_regions=False, ports=3)

    c = start_versus(dolphin, gpu_backend, f"fs-{final}", route, marth, mario, env=env,
                     guard=final != "unguarded", before_match=synctest)
    if final == "given":
        assert c.call("gprb_status")["phase"] == "running"
    assert p1_status(c) not in (-1, STATUS_FINAL), hex(p1_status(c))

    # Up taunt, then B during it (Combo's AppealHi term: 0x116 on a B press).
    B.tap(c, 0, ["DUP"], hold=3, release=1)
    seen: List[int] = []
    for _ in range(12):
        B.step(c, 1)
        seen.append(p1_status(c))
    B.tap(c, 0, ["B"], hold=3, release=1)
    for _ in range(90):
        B.step(c, 1)
        seen.append(p1_status(c))
    print("P1 statuses:", " ".join(f"{s:#x}" for s in seen))
    assert STATUS_APPEAL in seen, "P1 did not taunt"
    if final == "none":
        assert STATUS_FINAL not in seen, "a Final Smash without one"
    elif final == "unguarded":
        assert STATUS_FINAL in seen, "the taunt's 0x116 was refused on a game without finalSmashGuard"
    else:
        assert STATUS_FINAL in seen, "the Final Smash P1 had did not start"
        st = c.call("gprb_status")
        print("gprb_status:", st)
        assert st.get("phase") == "running" and not st.get("desyncs_detected"), st.get("desync_log")
