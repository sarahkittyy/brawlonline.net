"""P+'s hidden songs never break a stage's song draw (board card, 2026-12-22).

A tracklist's song with an id of 0xFE00 or more is hidden from the random draw (P+'s MyMusic.asm).
P+ takes that check out of the sum of the odds but not out of the walk that finds the rolled song,
so a roll in a hidden song's share walked past the end of the list. Five P+ stages ship with one
(Smashville, Fountain of Dreams, Mario Circuit, P+ Stadium, Skyworld: 6 to 20% of their draws).

Final Destination's tracklist here holds one normal song at odds 1 and one hidden song at odds 250:
the normal one must be drawn (before: 250 of 251 draws were broken). Either engine
(PPHARNESS_RECOMP). PPHARNESS_PLUGIN=<old PPOnline.rel> shows the bug.

    python -m pytest harness/tests/test_hidden_songs.py
"""

from __future__ import annotations

import os
import re
import struct
import sys
import time
from pathlib import Path
from typing import Any, Callable, Iterator

import pytest

from ppharness import brawl as B
from ppharness import paths
from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance, InstanceConfig
from ppharness.recomp import game_output

ROOT = paths.workspace_root()
sys.path.insert(0, str(ROOT / "tools" / "sdcard"))
import patch_sd  # noqa: E402

from test_online_game import _boot, _both, _peer_shown, online_set, ppom  # noqa: E402
from test_online_unranked import _backend, _search_unranked  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu]

PLUGIN = Path(os.environ.get("PPHARNESS_PLUGIN") or ROOT / "game-code" / "PPOnline" / "PPOnline.rel")
NORMAL = (0xF000, "Melee/Trophy", 1)                      # id, file, odds
HIDDEN = (0xFE00, "Kirby/Moonstruck Blossom", 250)


def tracklist(songs: list[tuple[int, str, int]]) -> bytes:
    table = 12 + 16 * len(songs)
    strs = b""
    entries = b""
    for song_id, path, odds in songs:
        name = len(strs)
        strs += path.encode() + b"\0"
        title = len(strs)
        strs += path.split("/")[-1].encode() + b"\0"
        entries += struct.pack(">IHBBHHI", song_id, 0, 0x50, odds, name, title, 0)
    return b"TLST" + struct.pack(">IHH", len(songs), table + len(strs), table) + entries + strs


def _check_song(inst: DolphinInstance) -> None:
    """The match drew and streamed the normal song only: the log from its stage's list being read
    (one of ours; the menus and the waiting room have their own) to the match's end."""
    log = game_output(inst)
    read = re.search(r"File Read[^\n]*/(Final_Destination|Smashville|Dream_Land)\.tlst", log)
    assert read, (inst.name, "no match on a stage with our list")
    end = log.find("scMelee -> ", log.find("-> scMelee", read.end()))
    out = log[read.end():end if end > 0 else len(log)]
    c: Any = inst.client
    keep = os.environ.get("HIDDEN_SONGS_DUMP")            # a scratch folder: the live code and the log
    if keep:
        (Path(keep) / f"{inst.name}-draw.bin").write_bytes(c.read_mem(0x80079200, 0x200))
        (Path(keep) / f"{inst.name}.log").write_text(out, encoding="utf-8")
    picks = re.findall(r"PlayID\[ *(\w+)\]", out)
    streams = re.findall(r"SDStreamOpen[^\n]*/strm/([^\n]+)\.brstm", out)
    assert picks and set(picks) == {f"{NORMAL[0]:X}"}, (inst.name, picks, streams)
    assert set(streams) == {NORMAL[1]}, (inst.name, streams)


def test_hidden_song_is_never_drawn(dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    if not PLUGIN.exists():
        pytest.skip(f"{PLUGIN} not built (game-code/build.sh)")
    # The netplay launcher, as the launcher's Play boots offline play too.
    inst = dolphin("hidden", config=InstanceConfig(cpu_thread=True, video_backend=gpu_backend),
                   client_timeout=60.0, boot="netplay")
    d = inst.create()
    songs = tracklist([NORMAL, HIDDEN])
    patch_sd.patch_image(d / "Wii" / "sd.raw", [(PLUGIN.read_bytes(), patch_sd.plugin_sd_path(PLUGIN))] + [
        (songs, f"/Project+/pf/sound/{folder}/Final_Destination.tlst") for folder in ("tracklist", "netplaylist")])
    inst.launch()
    inst.connect()
    c: Any = inst.client
    c.wait_state("running", timeout=120)
    B.wait_scene(c, [B.Scene.MAIN_MENU], 60 * 90)
    B.step(c, 120)
    for buttons in (["B"], ["DUP"], ["A"], ["A"]):        # the ONLINE page -> main menu -> Versus
        B.tap(c, 0, buttons, hold=4, release=4)
        B.step(c, 60)
    B.wait_scene(c, [B.Scene.CSS], 60 * 20)
    B.step(c, 60)
    B.start_match_local(c, {0: "mario", 1: "mario"}, stage="final_destination", stocks=4, minutes=3,
                        force_rules=True)
    time.sleep(4)
    _check_song(inst)
    # The list keeps the player's odds: My Music shows them, and saves them.
    odds = [c.read_mem(0x8053F200 + 0xC + 16 * i + 7, 1)[0] for i in range(2)]
    assert odds == [NORMAL[2], HIDDEN[2]], odds


@pytest.fixture(scope="module")
def backend(tmp_path_factory: pytest.TempPathFactory) -> Iterator[OnlineBackend]:
    yield from _backend(tmp_path_factory)   # Unranked on Smashville and Dream Land


@pytest.mark.server
def test_hidden_song_is_never_drawn_online(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                           gpu_backend: str, tmp_path: Path) -> None:
    songs = tracklist([NORMAL, HIDDEN])

    def lists(d: Path) -> None:
        patch_sd.patch_image(d / "Wii" / "sd.raw", [
            (songs, f"/Project+/pf/sound/{folder}/{stage}.tlst")
            for folder in ("tracklist", "netplaylist") for stage in ("Smashville", "Dream_Land")])

    ua, ub = backend.create_user("hida", "HIDA"), backend.create_user("hidb", "HIDB")
    a = _boot(dolphin, "hid-a", backend, ua, gpu_backend, "hidden-songs", "gameplay", tmp_path, before_launch=lists)
    b = _boot(dolphin, "hid-b", backend, ub, gpu_backend, "hidden-songs", "gameplay", tmp_path, before_launch=lists)
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("unranked"), lambda: b.to_css("unranked"))
    for g in (a, b):
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)
    _search_unranked(a)
    _search_unranked(b)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    rep = online_set.play_set([a, b], games=1, mode="unranked")
    assert rep["games"], rep
    for g in (a, b):
        _check_song(g.inst)
        g.c.mm_cancel()


@pytest.mark.mods_only
def test_a_build_that_plays_those_ids_still_does(dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """REX, Raturdays and Combo Mode (offline) leave P+'s hidden check out of their codesets, and
    their songs with ids of 0xFE00 and more do play (19 of the 23 in REX's Menu.tlst). The menus'
    list here has only one with odds: the menu must play it."""
    inst = dolphin("hidmod", config=InstanceConfig(cpu_thread=True, video_backend=gpu_backend), client_timeout=60.0)
    d = inst.create()
    folder = os.environ["PPHARNESS_MOD_FOLDER"]
    songs = tracklist([(NORMAL[0], NORMAL[1], 0), (HIDDEN[0], NORMAL[1], HIDDEN[2])])   # (a file every card has)
    patch_sd.patch_image(d / "Wii" / "sd.raw", [(PLUGIN.read_bytes(), patch_sd.plugin_sd_path(PLUGIN))] + [
        (songs, f"/{folder}/pf/sound/{lists}/Menu.tlst") for lists in ("tracklist", "netplaylist")])
    inst.launch()
    inst.connect()
    c: Any = inst.client
    c.wait_state("running", timeout=120)
    B.wait_scene(c, [B.Scene.MAIN_MENU, B.Scene.CSS], 60 * 90)
    if c.read_mem(0x8004F978, 4) == bytes.fromhex("2803FE00"):   # MyMusic.asm's cmplwi r3,0xFE00
        pytest.skip(f"{folder} hides these ids, as P+ does")
    t0 = time.monotonic()
    while f"PlayID[{HIDDEN[0]:X}]" not in game_output(inst) and time.monotonic() - t0 < 20:
        B.step(c, 30)
    B.step(c, 60)
    out = game_output(inst)
    picks = re.findall(r"PlayID\[ *(\w+)\]", out)
    assert picks and picks[-1] == f"{HIDDEN[0]:X}", picks
    assert re.search(rf"SDStreamOpen \(slot:\d+\)[^\n]*/strm/{NORMAL[1]}\.brstm", out), out[-2000:]
