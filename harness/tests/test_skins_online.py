"""Catalog skins in an online match (docs/design/skins-sync.md): a skin a player locks in shows on
every machine that has its file, through P+'s Tag Based Costumes, and never on one that lacks it.

The launcher's part (Online/skins.json, the files on Play's card) is played here by hand: the
skin's file goes on the instance's card under its marker name and skins.json says what the
launcher would have said. Fox is the CSS's pick (Game.to_css); his costume 0 is mapped to stock
slot 1 with catalog skin SKIN_ID, so the lock-in carries costume 1 and the skin's id."""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path
from typing import Callable

import pytest

from ppharness import brawl as B
from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance

from test_online import _wait, backend  # noqa: F401  (the module fixture)
from test_online_game import Game, _boot, _both, _peer_shown, online_set, ppom
from test_waiting_room import TAG_COSTUME_PATH, TAG_COSTUME_TAG, _search

import patch_sd  # noqa: E402  (tools/sdcard, on the path from test_online_game)

sys.path.insert(0, str(Path(patch_sd.__file__).resolve().parent))
import fat32  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu]

FOX_KIND = 7          # gmCharacterKind (launcher fighters.rs)
SKIN_ID = 5           # catalog id: marker E000 E000 E005
BASE_SLOT = 1         # the stock slot the skin replaces
SKIN_SOURCE = "/Project+/pf/fighter/fox/FitFox06.pac"   # a costume of the card, as the skin's file
SKIN_PATH = "/Project+/pf/fighter/fox/FitFox$" + ppom.skin_tag_hex(SKIN_ID) + ".pac"


def _skin_bytes() -> bytes:
    with open(patch_sd.TEMPLATE_SD, "rb") as f:
        return fat32.Fat32(f).read_file(SKIN_SOURCE)


def _setup(skin: bytes, own: bool, ready: bool) -> Callable[[Path], None]:
    """Before Play starts Dolphin: the skin's file on the card and Online/skins.json."""

    def put(user_dir: Path) -> None:
        patch_sd.patch_image(Path(user_dir) / "Wii" / "sd.raw", [(skin, SKIN_PATH)])
        doc = {"version": 1, "show": True,
               "own": [{"kind": FOX_KIND, "slot": 0, "baseSlot": BASE_SLOT, "catalogId": SKIN_ID, "online": True}] if own else [],
               "ready": [{"catalogId": SKIN_ID, "kind": FOX_KIND, "baseSlot": BASE_SLOT}] if ready else []}
        p = Path(user_dir) / "Online" / "skins.json"
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(json.dumps(doc), encoding="utf-8")

    return put


def _tag_path(g: Game) -> str:
    return g.c.read_mem(TAG_COSTUME_PATH, 0x80).split(b"\0")[0].decode("latin-1")


@pytest.mark.slow
@pytest.mark.parametrize("b_has_it", [True, False], ids=["both-have-it", "only-its-owner"])
def test_catalog_skin_on_both_machines(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                       gpu_backend: str, b_has_it: bool) -> None:
    """A locks in Fox's costume 0, which this machine maps to stock slot 1 with catalog skin 5.
    The lock-in carries costume 1 and skin 5; both machines lend A's port the skin's marker tag and
    P+'s loader opens FitFox$E000E000E005.pac for it. When B lacks the file (no `ready` entry),
    B's machine answers no: B shows A's costume 1, and A still shows the skin on A's own machine.
    No desync either way (the confirmed checksums agree)."""
    test = "skins-online-" + ("both" if b_has_it else "owner")
    ua, ub = backend.create_user("skia", "SKIA"), backend.create_user("skib", "SKIB")
    skin = _skin_bytes()
    a = _boot(dolphin, "sk-a", backend, ua, gpu_backend, test, "gameplay", before_launch=_setup(skin, True, True))
    b = _boot(dolphin, "sk-b", backend, ub, gpu_backend, test, "gameplay", before_launch=_setup(skin, False, b_has_it))
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("unranked"), lambda: b.to_css("unranked"))
    for g in (a, b):
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)
    sk = ppom.read_skins(a.c, ppom.find_block(a.c))
    assert sk is not None and (FOX_KIND, 0, BASE_SLOT, SKIN_ID) in [(k, s, bs, i) for k, s, bs, i in sk["map"]], sk

    _search(a, 1)
    _search(b, 1)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    _wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)), 240, "game 1 running")
    host, _ = online_set.roles([a, b])
    aport, bport = (0, 1) if host is a else (1, 0)

    marker = "$" + ppom.skin_tag_hex(SKIN_ID) + ".pac"
    # The host gives A's port the skin only when every machine has it; else every machine plays
    # stock slot 1 for it, and A's own machine shows A's skin all the same (ownSkin).
    want = SKIN_ID if b_has_it else 0
    for g in (a, b):
        s = ppom.read_skins(g.c, ppom.find_block(g.c))
        assert s is not None and s["port_skin"][aport] == want, (g.inst.name, s)
        if b_has_it:
            assert s["port_ok"] & (1 << aport), (g.inst.name, s)
    sa = ppom.read_skins(a.c, ppom.find_block(a.c))
    assert sa["own_skin"] == SKIN_ID, sa
    tags_a = a.c.read_mem(TAG_COSTUME_TAG, 4)
    assert tags_a[aport] < 0x78 and tags_a[bport] >= 0x78, tags_a.hex()
    assert _tag_path(a).endswith(marker) and "/fighter/fox/" in _tag_path(a), _tag_path(a)
    tags_b = b.c.read_mem(TAG_COSTUME_TAG, 4)
    if b_has_it:
        assert tags_b[aport] < 0x78 and tags_b[bport] >= 0x78, tags_b.hex()
        assert _tag_path(b).endswith(marker), _tag_path(b)
    else:
        assert all(t >= 0x78 for t in tags_b), tags_b.hex()
    a.shot("01-a-sees")
    b.shot("01-b-sees")

    online_set.play_set([a, b], games=1, mode="unranked")
    for g in (a, b):
        g.c.mm_cancel()


@pytest.mark.slow
def test_skins_stay_in_project_plus_across_a_game_switch(backend: OnlineBackend,
                                                         dolphin: Callable[..., DolphinInstance],
                                                         gpu_backend: str) -> None:
    """The launcher's skins are Project+'s. A plays Project+ with a skin on Fox's costume 0 (stock
    slot 1, catalog skin 5) and searches Project+ and Cobalt; B searches Cobalt alone, so A's game
    switches to Cobalt in place. Cobalt's CSS gets no SKINS map (P+'s slots mean nothing there),
    A's lock-in carries no skin, and the match plays with no port skinned on either machine.
    Needs PPHARNESS_SG_COBALT (a Cobalt card with this plugin) and PPHARNESS_SG_COBALT_BOOT, as
    test_search_games.py."""
    import os
    import time
    from test_rooms_game import pick
    from test_search_games import PPLUS_KEY, SWITCH_LOG, _at_menus, _boot_game, _card, _queue, _relaunch
    cobalt, cobalt_boot = os.environ.get("PPHARNESS_SG_COBALT"), os.environ.get("PPHARNESS_SG_COBALT_BOOT")
    if not cobalt or not cobalt_boot:
        pytest.skip("PPHARNESS_SG_COBALT / PPHARNESS_SG_COBALT_BOOT not set")
    ua, ub = backend.create_user("skwa", "SKWA"), backend.create_user("skwb", "SKWB")
    skin = _skin_bytes()

    # A ran Cobalt once (Dolphin keeps a snapshot of it at its menus), then plays Project+.
    a = _boot_game(dolphin, "sk-sw-a", backend, ua, gpu_backend, cobalt, cobalt_boot, before=_setup(skin, True, True))
    _at_menus(a)
    cobalt_key = a.bridge()["build"]
    assert cobalt_key.startswith("Cobalt:"), cobalt_key
    a.inst.wait_for_log(SWITCH_LOG + r"kept a snapshot of " + re.escape(cobalt_key), timeout=60)
    sk = ppom.read_skins(a.c, ppom.find_block(a.c))
    assert sk is None or sk["map"] == [], sk          # Cobalt: none of P+'s slots
    pplus_card = _card(a)
    a = _relaunch(a, None, None)
    (Path(a.inst.user_dir) / "Online" / "search-games.json").write_text(json.dumps({"version": 1, "onlyThis": False,
        "games": [{"key": PPLUS_KEY, "name": "Project+", "card": pplus_card, "boot": ""},
                  {"key": cobalt_key, "name": "Cobalt X", "card": cobalt, "boot": cobalt_boot}]}))
    _at_menus(a)
    b = _boot_game(dolphin, "sk-sw-b", backend, ub, gpu_backend, cobalt, cobalt_boot)
    _at_menus(b)
    _queue(b, "unranked")
    pick(b)
    _queue(a, "unranked")
    pick(a)
    sk = ppom.read_skins(a.c, ppom.find_block(a.c))
    assert sk is not None and [(k, s, bs, i) for k, s, bs, i in sk["map"]] == [(FOX_KIND, 0, BASE_SLOT, SKIN_ID)], sk

    n = b.finds()
    b.press_until("START", lambda: b.finds() > n, "B's FIND_OPPONENT")
    time.sleep(2)
    mark = a.mark()
    n = a.finds()
    a.press_until("START", lambda: a.finds() > n, "A's FIND_OPPONENT")
    a.inst.wait_for_log(SWITCH_LOG + re.escape(cobalt_key) + r" from its snapshot", timeout=60, since=mark)
    _wait(lambda: a.bridge().get("build") == cobalt_key, 15, "Cobalt's build on A")
    _wait(lambda: a.scene() == "scSelctCharacter", 30, "Cobalt's CSS on A")
    a.steps("wait 90")
    sk = ppom.read_skins(a.c, ppom.find_block(a.c))
    assert sk is not None and sk["map"] == [] and sk["own_skin"] == 0, sk
    n = a.finds()
    a.press_until("START", lambda: a.finds() > n, "A's search in Cobalt")
    _wait(lambda: a.scene() == "scMelee" and b.scene() == "scMelee", 90, "the match on both")
    time.sleep(8)
    a.shot("21-cobalt-match-a")
    b.shot("21-cobalt-match-b")
    for g in (a, b):
        s = ppom.read_skins(g.c, ppom.find_block(g.c))
        assert s is not None and s["port_skin"] == [0, 0, 0, 0], (g.inst.name, s)
        assert g.bridge()["lost"] == 0
        assert g.bridge()["build"] == cobalt_key
