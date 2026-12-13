"""P+'s solo Pokémon each load their own module (bug report #679).

Combo Mode 1.2.1 has P+'s "Solo Pokemon Trainer Pokemon" but not its module names, so Ivysaur,
Squirtle and Charizard all loaded Brawl's one ft_poke.rel. With two of them in a match it sat in
the overlay heap of the slot that loaded first; that player's next fighter then did not fit
there while the other Pokémon stayed loaded: "gfModule::create Error : Can't Alloc Heap Buffer",
PPCHalt (EmissaryRecomp closed, Dolphin froze). The plugin now gives each Pokémon P+'s name for
its own module (Build::soloPokemonModules, build.cpp).

Offline Versus with the built plugin on the card: from the boot's ONLINE page to GROUP > BRAWL,
P1 Ivysaur and P2 Squirtle, a one-stock game P2 walks off in, then P1 Mario with P2's Squirtle
kept: the second match must start. P+ (its own names, unchanged) and Combo Mode's template
(PPHARNESS_TEMPLATE=run/scratch/combo/template); other builds are skipped.

    python -m pytest harness/tests/test_solo_pokemon_modules.py
"""

from __future__ import annotations

import os
import sys
import time
from pathlib import Path
from typing import Any, Callable

import pytest

from ppharness import brawl as B
from ppharness import paths
from ppharness.instance import DolphinInstance, InstanceConfig

ROOT = paths.workspace_root()
sys.path.insert(0, str(ROOT / "tools" / "sdcard"))
import patch_sd  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu]

PLUGIN = Path(os.environ.get("PPHARNESS_PLUGIN") or ROOT / "game-code" / "PPOnline" / "PPOnline.rel")
MODULE_NAME_LOOKUP = 0x8084E59C   # sora_melee: lis r3 / rlwinm / addi r3,r3 / lwzx (a kind's module name)
KIND_IVYSAUR, KIND_SQUIRTLE, KIND_MARIO = 0x22, 0x20, 0x00   # gmCharacterKind
FT_KINDS = {0x1D: "ft_pokelizardon.rel", 0x1E: "ft_pokezenigame.rel", 0x1F: "ft_pokefushigisou.rel"}
# Per build: the menu route from the ONLINE page to the Versus CSS, and the CSS ids of Ivysaur,
# Squirtle and Mario (Combo Mode's BrawlEx slots are Brawl's Pokémon Trainer ids).
BUILDS = {
    "Project+": (("B", "DUP", "A", "A"), (0x2C, 0x2B, 0x00)),
    "ComboMode+/rsbe": (("B", "DUP", "DLEFT", "DLEFT", "A", "A"), (0x1E, 0x1D, 0x00)),
}


def module_names(c: Any) -> dict[int, str]:
    """The Pokémon kinds' module names from the table the fighter loader reads."""
    m = B.Mem(c.read_mem)
    hi, lo = m.u32(MODULE_NAME_LOOKUP), m.u32(MODULE_NAME_LOOKUP + 8)
    table = ((hi & 0xFFFF) << 16) + (((lo & 0xFFFF) ^ 0x8000) - 0x8000)
    return {k: m.cstr(m.u32(table + 4 * k), 32) for k in FT_KINDS}


def versus(c: Any, picks: dict[int, int], first: bool) -> None:
    """Pick {port: CSS id}, start, Final Destination, wait for GO."""
    if B.read_scene(c.read_mem).scene is B.Scene.RESULTS:
        B.results_to_css(c, 0)
    if first:
        B.write_rules(c, 1, 1)
    B.wait_css_ready(c, sorted(picks))
    for port, css in sorted(picks.items()):
        B.css_pick_character(c, port, css, timeout_frames=5400)
    B.css_start(c, 0)
    B.sss_pick_stage(c, B.STAGE_KIND["final_destination"], 0)
    B.wait_match_start(c)


def test_solo_pokemon_modules(dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    if not PLUGIN.exists():
        pytest.skip(f"{PLUGIN} not built (game-code/build.sh)")
    folder = os.environ.get("PPHARNESS_MOD_FOLDER") or "Project+"
    if folder not in BUILDS:
        pytest.skip(f"no route to offline Versus known for {folder}")
    route, (ivysaur, squirtle, mario) = BUILDS[folder]
    inst = dolphin("solo-poke", config=InstanceConfig(cpu_thread=True, video_backend=gpu_backend),
                   client_timeout=60.0)
    d = inst.create()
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
    assert module_names(c) == FT_KINDS, module_names(c)

    versus(c, {0: ivysaur, 1: squirtle}, first=True)
    c.pad_set(1, main=(0, 128))   # P2 walks off: one stock, the game is over
    time.sleep(5)
    c.pad_set(1)
    t0 = time.monotonic()
    while B.read_scene(c.read_mem).scene is not B.Scene.RESULTS:
        assert time.monotonic() - t0 < 120, "no results screen"
        time.sleep(2)
    # P1 Mario, P2's Squirtle stays loaded. Before: Mario's module did not fit beside the shared
    # ft_poke.rel in P1's overlay heap and the game halted before the stage select's load.
    versus(c, {0: mario, 1: squirtle}, first=False)
    players = B.read_players(c.read_mem)
    kinds = {p.port: p.character for p in players if p.port in (0, 1)}
    assert kinds.get(0) == KIND_MARIO and kinds.get(1) == KIND_SQUIRTLE, kinds
