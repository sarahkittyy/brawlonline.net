"""A player's own skin online (docs/design/skins-library.md §8): it shows on their machine only, the
other machine plays the base slot, and the game stays the same on both.

- test_client_side_skin_in_a_direct_game: game-a has a GameBanana skin of Fox in an extra CSS slot (the
  launcher's own Play set-up: the skin imported, checked and aligned with the stock skeleton, the play
  overlay with the extra slot and the online marker file, Online/skins.json), picks it and plays a Direct
  game against game-b, which has no skins. The lock-in carries the base slot; game-a lends its own port
  the skin's marker file, game-b loads the stock costume; the confirmed frames agree to the end.
- test_own_skin_and_its_pictures: the launcher's part played by hand (own_skin_setup: the marker file on
  the card, skins.json, the pictures file), so it needs no skin from outside. In an Unranked game the
  owner's machine shows the skin with its battle portrait and stock icons on its own port; the other
  machine's game has nothing of it.
- test_skins_stay_in_project_plus_across_a_game_switch: a game switched to in place gets no skins.

The skin: PPHARNESS_SKIN_ONLINE (an archive or costume file of Fox; default the Adventure Fox RAR of the
library's corpus). The launcher's example `play_setup` does the set-up (PPHARNESS_PLAY_SETUP_TOOL, else
cargo run). Screenshots under run/artifacts/game-bridge/skin-online/.
"""

from __future__ import annotations

import json
import os
import re
import shutil
import struct
import subprocess
import sys
import threading
import time
from pathlib import Path
from typing import Any, Callable

import pytest

from ppharness import brawl as B
from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance

sys.path.insert(0, str(Path(__file__).resolve().parent))
from test_online import _wait  # noqa: E402
from test_online_game import (ARTIFACTS, ROOT, Game, _boot, _both, _connected_direct, _peer_shown,  # noqa: E402,F401
                              backend)
from test_waiting_room import TAG_COSTUME_PATH, TAG_COSTUME_TAG, _search  # noqa: E402

sys.path.insert(0, str(ROOT / "harness" / "tools"))
import online_set  # noqa: E402
import patch_sd  # noqa: E402  (tools/sdcard, on the path from test_online_game)
import ppom  # noqa: E402

sys.path.insert(0, str(Path(patch_sd.__file__).resolve().parent))
import fat32  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu, pytest.mark.slow]

LAUNCHER = ROOT / "launcher" / "src-tauri"
TEST = "skin-online"
FOX_KIND = 7          # gmCharacterKind (launcher fighters.rs)
OWN_SLOT, BASE_SLOT = 3, 1   # the CSS slot with the skin, the stock slot it stands for
# Another fighter's skin in the same slot number (each fighter's are counted on their own).
MARIO_SKIN = {"kind": 0, "slot": OWN_SLOT, "baseSlot": BASE_SLOT, "online": True}
OWN_MAP = [(0, OWN_SLOT, BASE_SLOT, True), (FOX_KIND, OWN_SLOT, BASE_SLOT, True)]
SKIN_SOURCE = "/Project+/pf/fighter/fox/FitFox06.pac"   # a costume of the card, as the skin's file
# g_skinPics (skins.cpp, through PPOnlineMain.map): reads, loaded, empty, portraits, stocks (u32),
# state[4], has[4] (u8), off (u32).
PICS_FMT = ">5I4s4sI"
_pictures: list[bytes] = []


def _pictures_bytes() -> bytes:
    """The launcher's pictures file for a skin (its example skin_pictures, the test pattern):
    PPHARNESS_SKIN_PICTURES_TOOL, else cargo run."""
    if not _pictures:
        out = Path(os.environ.get("TEMP", ".")) / "ppharness-skin-pictures.brres"
        tool = os.environ.get("PPHARNESS_SKIN_PICTURES_TOOL")
        cmd = [tool] if tool else ["cargo", "run", "-q", "-p", "ppo-skins", "--example", "skin_pictures", "--"]
        r = subprocess.run([*cmd, str(out)], cwd=LAUNCHER, capture_output=True, text=True, timeout=600)
        assert r.returncode == 0, r.stderr + r.stdout
        _pictures.append(out.read_bytes())
    return _pictures[0]


def skin_pics(g: Game) -> dict:
    from test_ranked_sss_portraits import _sym
    v = struct.unpack(PICS_FMT, g.c.read_mem(_sym(g, "g_skinPics"), struct.calcsize(PICS_FMT)))
    return {"reads": v[0], "loaded": v[1], "empty": v[2], "portraits": v[3], "stocks": v[4],
            "state": list(v[5]), "has": list(v[6]), "off": v[7]}


def own_skin_setup(skin: bytes, kind: int, folder: str, name: str, slot: int, base: int,
                   pictures: bytes | None = None, others: tuple[dict[str, Any], ...] = ()) -> Callable[[Path], None]:
    """The launcher's part before Play starts Dolphin, by hand: the skin's file on the card under its
    marker name, its pictures file in the instance's folder, and Online/skins.json (`others`: more of
    its entries, before the skin's)."""

    def put(user_dir: Path) -> None:
        path = f"/Project+/pf/fighter/{folder}/Fit{name}${ppom.own_skin_hex(slot)}.pac"
        patch_sd.patch_image(Path(user_dir) / "Wii" / "sd.raw", [(skin, path)])
        own: dict[str, Any] = {"kind": kind, "slot": slot, "baseSlot": base, "online": True}
        if pictures:
            pp = Path(user_dir) / "skin-pictures.brres"
            pp.write_bytes(pictures)
            own["pictures"] = str(pp)
        p = Path(user_dir) / "Online" / "skins.json"
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(json.dumps({"version": 1, "own": [*others, own]}), encoding="utf-8")

    return put


def _fox_setup(pictures: bytes | None = None) -> Callable[[Path], None]:
    with open(patch_sd.TEMPLATE_SD, "rb") as f:
        skin = fat32.Fat32(f).read_file(SKIN_SOURCE)
    return own_skin_setup(skin, FOX_KIND, "fox", "Fox", OWN_SLOT, BASE_SLOT, pictures, (MARIO_SKIN,))


def pick_slot(g: Any, slot: int) -> None:
    """The CSS's fighter in its costume slot `slot`."""
    for _ in range(40):
        if online_set.css_panel(g.c)["costume"] == slot:
            break
        B.tap(g.c, 0, ["X"], hold=3, release=12)
    assert online_set.css_panel(g.c)["costume"] == slot, online_set.css_panel(g.c)


def tag_path(g: Any) -> str:
    return g.c.read_mem(TAG_COSTUME_PATH, 0x80).split(b"\0")[0].decode("latin-1")


def _skin() -> Path:
    p = os.environ.get("PPHARNESS_SKIN_ONLINE")
    if not p:
        pytest.skip("PPHARNESS_SKIN_ONLINE (a Fox skin's archive or costume file) not set")
    return Path(p)


def _play_setup(user_data: Path, card: Path, online: Path, skin: Path) -> str:
    tool = os.environ.get("PPHARNESS_PLAY_SETUP_TOOL")
    cmd = [tool] if tool else ["cargo", "run", "-q", "-p", "ppo-skins", "--example", "play_setup", "--"]
    disc = os.environ.get("PPHARNESS_DISC_FOLDER")
    extra = ["--disc", disc] if disc else []
    r = subprocess.run([*cmd, str(user_data), str(card), str(online), *extra, str(skin)], cwd=LAUNCHER,
                       capture_output=True, text=True, timeout=600)
    assert r.returncode == 0, r.stderr + r.stdout
    return r.stdout


def test_client_side_skin_in_a_direct_game(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                           gpu_backend: str) -> None:
    skin = _skin()
    out = ARTIFACTS / TEST
    user_data = out / "launcher-user-data"
    shutil.rmtree(user_data, ignore_errors=True)
    user_data.mkdir(parents=True)
    overlay = user_data / "skins" / "play.overlay"
    own: list[dict[str, Any]] = []

    def set_up(d: Path) -> None:
        report = _play_setup(user_data, d / "Wii" / "sd.raw", d / "Online", skin)
        print(report)
        (out / "play_setup.txt").write_text(report)
        assert overlay.exists(), report
        own.extend(json.loads((d / "Online" / "skins.json").read_text())["own"])
        assert own and all(o["online"] for o in own), own

    def pick_skin(g: Any) -> None:
        pick_slot(g, own[0]["slot"])
        g.shot("css-skin-slot")

    a, b, ua, ub = _connected_direct(
        backend, dolphin, gpu_backend, TEST, ("skin", "base"),
        dolphin_ini=({"Core": {"WiiSDCardOverlay": str(overlay)}}, None),
        before_launch=(set_up, None),
        on_css=(pick_skin, None))
    # The lock-in carried the base slot: both machines' match setup has game-a's Fox in it.
    for g in (a, b):
        lo = ppom.read_local(g.c, ppom.find_block(g.c))
        print(g.name, "lock", lo["lock"])
    # Both machines' view of the fight, past the entrances: game-a's own Fox in the skin, game-b's in the
    # base slot.
    done = threading.Event()

    def watch() -> None:
        shots = [400, 900]
        while shots and not done.is_set():
            try:
                st = [online_set.gstatus(g.c) for g in (a, b)]
            except Exception:  # noqa: BLE001 - a status read between games
                time.sleep(0.5)
                continue
            if all(s["phase"] == "running" and s["current_frame"] >= shots[0] for s in st):
                for g in (a, b):
                    g.shot(f"g1-frame{shots[0]}")
                shots.pop(0)
            time.sleep(0.2)

    watcher = threading.Thread(target=watch, daemon=True)
    watcher.start()
    try:
        rep = online_set.play_set([a, b], games=1, mode="direct", panels={g.name: g.panel for g in (a, b)})
    finally:
        done.set()
        watcher.join(10)
    game = rep["games"][0]
    print("checksums", game["checksums"])
    skins = {g.name: ppom.read_skins(g.c, ppom.find_block(g.c)) for g in (a, b)}
    print("skins", skins)
    (out / "report.json").write_text(json.dumps({"game": game, "skins": skins, "own": own}, indent=1, default=str))
    assert game["checksums"]["mismatches"] == 0 and game["checksums"]["compared"] > 300, game["checksums"]
    for g in (a, b):
        assert not online_set.gstatus(g.c)["desyncs_detected"], g.name
        g.c.mm_cancel()


def test_own_skin_and_its_pictures(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                   gpu_backend: str) -> None:
    """A locks in Fox's CSS slot 3, which their launcher gave a skin standing for stock slot 1. The
    lock-in carries costume 1; A's machine lends A's port the skin's marker tag, P+'s loader opens
    FitFox$E001E003.pac for it and the HUD shows the skin's pictures. B's machine shows costume 1 with
    its stock pictures. The confirmed checksums agree."""
    test = "skin-online-pictures"
    ua, ub = backend.create_user("skia", "SKIA"), backend.create_user("skib", "SKIB")
    a = _boot(dolphin, "sk-a", backend, ua, gpu_backend, test, "gameplay", before_launch=_fox_setup(_pictures_bytes()))
    b = _boot(dolphin, "sk-b", backend, ub, gpu_backend, test, "gameplay")
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("unranked"), lambda: b.to_css("unranked"))
    for g in (a, b):
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)
    sk = ppom.read_skins(a.c, ppom.find_block(a.c))
    assert sk is not None and sk["map"] == OWN_MAP, sk
    pick_slot(a, OWN_SLOT)
    _search(a, 1)
    _search(b, 1)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    _wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)), 240, "game 1 running")
    host, _ = online_set.roles([a, b])
    aport, bport = (0, 1) if host is a else (1, 0)
    # The lock-in that left A's machine has the stock slot.
    assert ppom.read_local(a.c, ppom.find_block(a.c))["lock"]["costume"] == BASE_SLOT
    # A's port has the skin's marker tag on A's machine, nobody has one on B's.
    tags_a, tags_b = a.c.read_mem(TAG_COSTUME_TAG, 4), b.c.read_mem(TAG_COSTUME_TAG, 4)
    assert tags_a[aport] < 0x78 and tags_a[bport] >= 0x78, tags_a.hex()
    assert tag_path(a).endswith(f"/fox/FitFox${ppom.own_skin_hex(OWN_SLOT)}.pac"), tag_path(a)
    assert all(t >= 0x78 for t in tags_b), tags_b.hex()
    _wait(lambda: skin_pics(a)["portraits"] >= 1, 30, "A's machine shows the skin's battle portrait")
    pa, pb = skin_pics(a), skin_pics(b)
    sa, sb = (ppom.read_skins(g.c, ppom.find_block(g.c)) for g in (a, b))
    assert pa["off"] == 0 and pa["state"][aport] == 2 and pa["has"][aport] == 3, pa
    assert pa["stocks"] >= 5 and pa["state"][bport] == 0, pa
    assert sa["own_slot"] == OWN_SLOT and sa["pics_want"][aport] and sa["pics_have"] == sa["pics_want"], sa
    assert pb["reads"] == 0 and pb["portraits"] == 0 and pb["stocks"] == 0, pb
    assert sb["own_slot"] == 0 and sb["pics_want"] == [0, 0, 0, 0], sb
    a.shot("01-a-sees")
    b.shot("01-b-sees")
    rep = online_set.play_set([a, b], games=1, mode="unranked")
    game = rep["games"][0]
    print("checksums", game["checksums"])
    assert game["checksums"]["mismatches"] == 0 and game["checksums"]["compared"] > 300, game["checksums"]
    for g in (a, b):
        assert not online_set.gstatus(g.c)["desyncs_detected"], g.inst.name
        g.c.mm_cancel()


def test_skins_stay_in_project_plus_across_a_game_switch(backend: OnlineBackend,
                                                         dolphin: Callable[..., DolphinInstance],
                                                         gpu_backend: str) -> None:
    """The launcher's skins are Project+'s. A plays Project+ with a skin on Fox's CSS slot 3 (stock
    slot 1) and searches Project+ and Cobalt; B searches Cobalt alone, so A's game
    switches to Cobalt in place. Cobalt's CSS gets no SKINS map (P+'s slots mean nothing there),
    A's lock-in carries no skin, and the match plays with no port skinned on either machine.
    Needs PPHARNESS_SG_COBALT (a Cobalt card with this plugin) and PPHARNESS_SG_COBALT_BOOT, as
    test_search_games.py."""
    from test_rooms_game import pick
    from test_search_games import PPLUS_KEY, SWITCH_LOG, _at_menus, _boot_game, _card, _queue, _relaunch
    cobalt, cobalt_boot = os.environ.get("PPHARNESS_SG_COBALT"), os.environ.get("PPHARNESS_SG_COBALT_BOOT")
    if not cobalt or not cobalt_boot:
        pytest.skip("PPHARNESS_SG_COBALT / PPHARNESS_SG_COBALT_BOOT not set")
    ua, ub = backend.create_user("skwa", "SKWA"), backend.create_user("skwb", "SKWB")

    # A ran Cobalt once (Dolphin keeps a snapshot of it at its menus), then plays Project+.
    a = _boot_game(dolphin, "sk-sw-a", backend, ua, gpu_backend, cobalt, cobalt_boot, before=_fox_setup())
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
    assert sk is not None and sk["map"] == OWN_MAP, sk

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
    assert sk is not None and sk["map"] == [] and sk["own_slot"] == 0, sk
    n = a.finds()
    a.press_until("START", lambda: a.finds() > n, "A's search in Cobalt")
    _wait(lambda: a.scene() == "scMelee" and b.scene() == "scMelee", 90, "the match on both")
    time.sleep(8)
    a.shot("21-cobalt-match-a")
    b.shot("21-cobalt-match-b")
    for g in (a, b):
        s = ppom.read_skins(g.c, ppom.find_block(g.c))
        assert s is not None and s["own_slot"] == 0 and s["pics_want"] == [0, 0, 0, 0], (g.inst.name, s)
        assert g.bridge()["lost"] == 0
        assert g.bridge()["build"] == cobalt_key
