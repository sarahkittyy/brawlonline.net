"""A player's own skin online (docs/design/skins-library.md §8): it shows on their machine only, the
other machine plays the base slot, and the game stays the same on both.

- test_client_side_skin_in_a_direct_game: game-a has a GameBanana skin of Fox in an extra CSS slot (the
  launcher's own Play set-up: the skin imported, checked and aligned with the stock skeleton, the play
  overlay with the extra slot and the online marker file, Online/skins.json), picks it and plays a Direct
  game against game-b, which has no skins. The lock-in carries the base slot; game-a lends its own port
  the skin's marker file, game-b loads the stock costume; the confirmed frames agree to the end.
- test_a_skin_in_a_costumes_place_in_a_direct_game: the skin in the place of one of Fox's costumes in
  Project+, which both players pick.
- test_own_skin_and_its_pictures: the launcher's part played by hand (own_skin_setup: the marker file on
  the card, skins.json, the pictures file), so it needs no skin from outside. In an Unranked game the
  owner's machine shows the skin with its battle portrait and stock icons on its own port; the other
  machine's game has nothing of it.
- test_own_skin_in_the_waiting_room_and_every_game: the skin in the waiting room, and as P2 in games 1 and 2; in an
  extra slot, and in the place of the fighter's first costume with another one for the others to see.
- test_skins_across_a_game_switch: a search that switches from Project+ to Cobalt in place; each build
  reads its own card, with its own skins.
- test_the_card_stays_as_it_is_with_a_skin_on: the game's writes are kept beside the card.
- test_a_replay_shows_the_skin: the replay of a game played in the skin, in a playback Dolphin with the launcher's
  list for replays: the player is in it, with its pictures, and every checksum is the recorded one.
- test_skin_in_another_build: vBrawl alone with a skin in the place of one of its costumes.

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
from ppharness.recomp import game_output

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
ROY_KIND = 0x32
OWN_SLOT, BASE_SLOT = 3, 1   # the CSS slot with the skin, the stock slot it stands for
REPLACED_SLOT = 0x80         # the marker's slot of a skin in a costume's place (play_files.rs REPLACED_SLOTS)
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


def replaced_costume_setup(skin: bytes, kind: int, folder: str, name: str, costume: int, base: int,
                           pictures: bytes) -> Callable[[Path], None]:
    """[`own_skin_setup`] of a skin in the place of the costume `costume` (its CSS slot and its file's number), which
    the others see as the costume of CSS slot `base`."""

    def put(user_dir: Path) -> None:
        at = f"/Project+/pf/fighter/{folder}/Fit{name}"
        patch_sd.patch_image(Path(user_dir) / "Wii" / "sd.raw",
                             [(skin, f"{at}{costume:02}.pac"), (skin, f"{at}${ppom.own_skin_hex(REPLACED_SLOT)}.pac")])
        pp = Path(user_dir) / "skin-pictures.brres"
        pp.write_bytes(pictures)
        p = Path(user_dir) / "Online" / "skins.json"
        p.parent.mkdir(parents=True, exist_ok=True)
        entry = {"kind": kind, "slot": REPLACED_SLOT, "costumes": [costume], "baseSlot": base, "ids": "abababababab",
                 "pictures": str(pp)}
        p.write_text(json.dumps({"version": 1, "own": [], "replaced": [entry]}), encoding="utf-8")

    return put


def _roy_setup(pictures: bytes | None = None) -> Callable[[Path], None]:
    with open(patch_sd.TEMPLATE_SD, "rb") as f:
        skin = fat32.Fat32(f).read_file("/Project+/pf/fighter/roy/FitRoy02.pac")
    return own_skin_setup(skin, ROY_KIND, "roy", "Roy", OWN_SLOT, BASE_SLOT, pictures, (MARIO_SKIN,))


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


def _play_setup(user_data: Path, card: Path, online: Path, skin: Path | None, *more: str) -> str:
    tool = os.environ.get("PPHARNESS_PLAY_SETUP_TOOL")
    cmd = [tool] if tool else ["cargo", "run", "-q", "-p", "ppo-skins", "--example", "play_setup", "--"]
    disc = os.environ.get("PPHARNESS_DISC_FOLDER")
    extra = ["--disc", disc] if disc else []
    r = subprocess.run([*cmd, str(user_data), str(card), str(online), *extra, *more, *([str(skin)] if skin else [])], cwd=LAUNCHER,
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
    cards = user_data / "skins" / "cards" / "play.json"
    own: list[dict[str, Any]] = []

    def set_up(d: Path) -> None:
        report = _play_setup(user_data, d / "Wii" / "sd.raw", d / "Online", skin)
        print(report)
        (out / "play_setup.txt").write_text(report)
        assert json.loads(cards.read_text())["cards"][0]["overlay"], report
        own.extend(json.loads((d / "Online" / "skins.json").read_text())["own"])
        assert own and all(o["online"] for o in own), own

    def pick_skin(g: Any) -> None:
        pick_slot(g, own[0]["slot"])
        g.shot("css-skin-slot")

    a, b, ua, ub = _connected_direct(
        backend, dolphin, gpu_backend, TEST, ("skin", "base"),
        dolphin_ini=({"Core": {"WiiSDCardList": str(cards)}}, None),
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


def test_a_skin_in_a_costumes_place_in_a_direct_game(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                                     gpu_backend: str) -> None:
    """game-a's skin takes the place of Fox's costume 06 in Project+ (CSS slot 6), with its pictures. Both players
    pick that costume: game-a's machine shows the skin on both, game-b's Project+'s own, and the confirmed
    frames agree. The game is told of no extra slot: the lock-in carries the costume itself."""
    skin = _skin()
    test = "skin-replace"
    out = ARTIFACTS / test
    user_data = out / "launcher-user-data"
    shutil.rmtree(user_data, ignore_errors=True)
    user_data.mkdir(parents=True)
    cards = user_data / "skins" / "cards" / "play.json"
    slot = 6

    def set_up(d: Path) -> None:
        report = _play_setup(user_data, d / "Wii" / "sd.raw", d / "Online", skin, "--pplus-no", "6")
        print(report)
        assert "1 costumes replaced" in report, report
        assert json.loads(cards.read_text())["cards"][0]["overlay"], report
        assert json.loads((d / "Online" / "skins.json").read_text())["own"] == []

    def pick(g: Any) -> None:
        pick_slot(g, slot)
        g.shot("css-costume")

    a, b, ua, ub = _connected_direct(
        backend, dolphin, gpu_backend, test, ("skra", "skrb"),
        dolphin_ini=({"Core": {"WiiSDCardList": str(cards)}}, None),
        before_launch=(set_up, None), on_css=(pick, pick))
    for g in (a, b):
        assert ppom.read_local(g.c, ppom.find_block(g.c))["lock"]["costume"] == slot, g.name
    _wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" and online_set.gstatus(g.c)["current_frame"] > 400
                      for g in (a, b)), 240, "the fight on both")
    for g in (a, b):
        g.shot("match")
    rep = online_set.play_set([a, b], games=1, mode="direct", panels={g.name: g.panel for g in (a, b)})
    game = rep["games"][0]
    print("checksums", game["checksums"])
    assert game["checksums"]["mismatches"] == 0 and game["checksums"]["compared"] > 300, game["checksums"]
    for g in (a, b):
        assert not online_set.gstatus(g.c)["desyncs_detected"], g.name
        g.c.mm_cancel()


@pytest.mark.parametrize("fighter", ["fox", "roy"])
def test_own_skin_and_its_pictures(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                   gpu_backend: str, fighter: str) -> None:
    """A locks in Fox's CSS slot 3, which their launcher gave a skin standing for stock slot 1. The
    lock-in carries costume 1; A's machine lends A's port the skin's marker tag, P+'s loader opens
    FitFox$E001E003.pac for it and the HUD shows the skin's pictures. B's machine shows costume 1 with
    its stock pictures. The confirmed checksums agree. Roy likewise: the picture in the portrait files of his
    costumes is not named InfFace.<n> as Fox's is (bug report #1034)."""
    test = "skin-online-pictures" if fighter == "fox" else f"skin-online-pictures-{fighter}"
    kind, name, set_up = (FOX_KIND, "Fox", _fox_setup) if fighter == "fox" else (ROY_KIND, "Roy", _roy_setup)
    ua, ub = backend.create_user("skia", "SKIA"), backend.create_user("skib", "SKIB")
    a = _boot(dolphin, "sk-a", backend, ua, gpu_backend, test, "gameplay", before_launch=set_up(_pictures_bytes()))
    b = _boot(dolphin, "sk-b", backend, ub, gpu_backend, test, "gameplay")
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("unranked"), lambda: b.to_css("unranked"))
    for g in (a, b):
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)
    sk = ppom.read_skins(a.c, ppom.find_block(a.c))
    assert sk is not None and sk["map"] == [OWN_MAP[0], (kind, *OWN_MAP[1][1:])], sk
    if fighter != "fox":
        B.css_pick_character(a.c, 0, B.CSS_ID[fighter])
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
    assert tag_path(a).endswith(f"/{fighter}/Fit{name}${ppom.own_skin_hex(OWN_SLOT)}.pac"), tag_path(a)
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


def _files_read(g: Any, folder: str) -> list[str]:
    """The fighter files of `folder` the game read from the card, in order."""
    return re.findall(rf"File Read  \(SD\): \S*/fighter/{folder}/(\S+\.pac)", game_output(g.inst))


def test_a_replay_shows_the_skin(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str,
                                 tmp_path: Path) -> None:
    """Bug report #1019. The skin is a costume of the card's own, so the launcher's checks find it safe online."""
    test = "skin-replay"
    user_data = tmp_path / "launcher"
    skin = tmp_path / "FitFox06.pac"
    with open(patch_sd.TEMPLATE_SD, "rb") as f:
        skin.write_bytes(fat32.Fat32(f).read_file(SKIN_SOURCE))
    cards = user_data / "skins" / "cards"
    own: list[dict[str, Any]] = []

    def set_up(d: Path) -> None:
        print(_play_setup(user_data, d / "Wii" / "sd.raw", d / "Online", skin))
        own.extend(json.loads((d / "Online" / "skins.json").read_text())["own"])
        assert len(own) == 1 and own[0]["online"], own

    a, b, _, _ = _connected_direct(
        backend, dolphin, gpu_backend, test, ("skrp", "skrq"), stocks=1,
        dolphin_ini=({"Core": {"WiiSDCardList": str(cards / "play.json")}}, None),
        before_launch=(set_up, None), on_css=(lambda g: pick_slot(g, own[0]["slot"]), None))
    online_set.play_set([a, b], games=1, mode="direct", panels={g.name: g.panel for g in (a, b)})
    _wait(lambda: not a.c.call("replay_recording")["recording"], 60, "the recording to end")
    replay = Path(a.c.call("replay_recording", flush=True)["path"])
    port = online_set.local(a.c)["local_port"]
    for g in (a, b):
        g.c.mm_cancel()

    def replays_card(d: Path) -> None:
        print(_play_setup(user_data, d / "Wii" / "sd.raw", d / "Online", None, "--replays"))

    v = _boot(dolphin, "skin-viewer", backend, backend.create_user("skrv", "SKRV"), gpu_backend, test, "gameplay",
              dolphin_ini={"Core": {"WiiSDCardList": str(cards / "replays.json")}}, before_launch=replays_card)
    v.to_main_menu()
    v.to_online_page()
    v.to_css("direct", 0)
    B.write_rules(v.c, stocks=1, minutes=2, items_off=True)
    ppom.allow_test_rules(v.c)
    v.c.call("replay_play", path=str(replay))
    _wait(lambda: v.c.call("replay_status").get("shown", -1) >= 300, 300, "the replay's fight")
    v.shot("replay")
    skins = ppom.read_skins(v.c, ppom.find_block(v.c))
    marked = [t < 0x78 for t in v.c.read_mem(TAG_COSTUME_TAG, 4)]
    print("port", port, "skins", skins, "marked", marked)
    want = [i == port for i in range(4)]
    assert [s != 0 for s in skins["ports"]] == want and marked == want, (port, skins, marked)
    st = _wait(lambda: (lambda s: s if s["finished"] or s["phase"] == "error" else None)(v.c.call("replay_status")), 600,
               "the replay's end")
    assert st["phase"] != "error" and st["desync_frame"] == -1 and st["frames_checked"] > 300, st


@pytest.mark.parametrize("place", ["extra", "replaced"])
def test_own_skin_in_the_waiting_room_and_every_game(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                                     gpu_backend: str, place: str) -> None:
    """Bug reports #992 and #993 (2026-12-23): a Mario skin in an extra slot showed plain Mario in the waiting
    room, and as P2 from the set's second game on. The room was given the lock-in's costume, the stock one the
    slot stands in for. From game 2 on the game loads the last match's P2 into slot 1 as the CSS is left, in the
    stock costume; the match kept that fighter, as only slot 0 was known to have one by then.
    `replaced`: the skin has the place of Mario's first costume, and the others see him in his second."""
    test = "skin-online-room" if place == "extra" else "skin-online-room-replaced"
    ua, ub = backend.create_user("skia", "SKIA"), backend.create_user("skib", "SKIB")
    with open(patch_sd.TEMPLATE_SD, "rb") as f:
        skin = fat32.Fat32(f).read_file("/Project+/pf/fighter/mario/FitMario05.pac")
    slot, set_up = OWN_SLOT, own_skin_setup(skin, 0, "mario", "Mario", OWN_SLOT, BASE_SLOT, _pictures_bytes())
    if place == "replaced":
        slot, set_up = 0, replaced_costume_setup(skin, 0, "mario", "Mario", 0, BASE_SLOT, _pictures_bytes())
    marker = f"FitMario${ppom.own_skin_hex(slot if place == 'extra' else REPLACED_SLOT)}.pac"
    # Both have it: which of them is P2 is not the test's to choose.
    a, b = (_boot(dolphin, name, backend, u, gpu_backend, test, "gameplay",
                  before_launch=set_up)
            for name, u in (("sk-a", ua), ("sk-b", ub)))
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("unranked"), lambda: b.to_css("unranked"))
    for g in (a, b):
        B.write_rules(g.c, stocks=1, minutes=1, items_off=True)
        ppom.allow_test_rules(g.c)
        B.css_pick_character(g.c, 0, B.CSS_ID["mario"])
        pick_slot(g, slot)
    _search(a, 1)
    a.shot("room")
    # The room's fighter is the CSS's, in the skin's slot: nothing is loaded over it.
    room = [f for f in _files_read(a, "mario") if re.fullmatch(r"FitMario\d+\.pac", f)]
    sel = a.c.read_u32(a.c.read_u32(0x805A00E0) + 0x10)
    assert a.c.read_mem(sel + 0xB8, 6)[5] == slot and len(room) == 1, room
    _search(b, 1)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    _wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)), 240, "game 1 running")
    # What the others are told.
    assert all(ppom.read_local(g.c, ppom.find_block(g.c))["lock"]["costume"] == BASE_SLOT for g in (a, b))
    for g in (a, b):
        _wait(lambda g=g: skin_pics(g)["portraits"] >= 1, 30, f"{g.name} shows the skin's portrait")
        g.shot("match")
    rep = online_set.play_set([a, b], games=2, mode="unranked")
    assert all(g["checksums"]["mismatches"] == 0 for g in rep["games"]), rep["games"]
    for g in (a, b):
        files = _files_read(g, "mario")
        assert files.count(marker) == 2, (g.name, files)
        g.c.mm_cancel()


def _overlaid(inst: DolphinInstance, card: str) -> bool:
    """The game opened `card` through an overlay of the launcher's list (Dolphin's log, or EmissaryRecomp's)."""
    log = game_output(inst).replace("\\", "/")
    at = str(card).replace("\\", "/")
    return f"SD card: {at} with " in log or f"[sd] '{at}' with " in log


def test_skins_across_a_game_switch(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                    gpu_backend: str) -> None:
    """Each build reads its own card through its own overlay, also when a search switches the build in
    the same Dolphin. A has the skin as an extra costume in Project+ and in the place of Fox's
    costume 00 in Cobalt (the launcher's card list has both cards). A searches Project+ and
    Cobalt; B, without skins, searches Cobalt alone, so A's game switches to Cobalt in place, from the
    snapshot it kept with the same list. Cobalt's CSS gets no SKINS map (Project+'s slots mean nothing
    there); A sees the skin on the Foxes in costume 00, B the stock ones, and the game stays the
    same on both.
    Needs PPHARNESS_SG_COBALT (a Cobalt card with this plugin) and PPHARNESS_SG_COBALT_BOOT, as
    test_search_games.py."""
    from test_rooms_game import pick
    from test_search_games import PPLUS_KEY, SWITCH_LOG, _at_menus, _boot_game, _card, _queue, _relaunch
    cobalt, cobalt_boot = os.environ.get("PPHARNESS_SG_COBALT"), os.environ.get("PPHARNESS_SG_COBALT_BOOT")
    if not cobalt or not cobalt_boot:
        pytest.skip("PPHARNESS_SG_COBALT / PPHARNESS_SG_COBALT_BOOT not set")
    skin = _skin()
    ua, ub = backend.create_user("skwa", "SKWA"), backend.create_user("skwb", "SKWB")
    out = ARTIFACTS / "skin-switch"
    user_data = out / "launcher-user-data"
    shutil.rmtree(user_data, ignore_errors=True)
    user_data.mkdir(parents=True)
    cards = user_data / "skins" / "cards" / "play.json"

    def set_up(d: Path) -> None:
        print(_play_setup(user_data, d / "Wii" / "sd.raw", d / "Online", skin,
                          "--build", "cobalt-x", "Cobalt", cobalt, "--no", "0"))
        made = json.loads(cards.read_text())["cards"]
        assert len(made) == 2 and all(c.get("overlay") for c in made), made

    # A ran Cobalt once (Dolphin keeps a snapshot of it at its menus), then plays Project+.
    a = _boot_game(dolphin, "sk-sw-a", backend, ua, gpu_backend, cobalt, cobalt_boot, before=set_up,
                   core={"WiiSDCardList": str(cards)})
    _at_menus(a)
    cobalt_key = a.bridge()["build"]
    assert cobalt_key.startswith("Cobalt:"), cobalt_key
    a.inst.wait_for_log(SWITCH_LOG + r"kept a snapshot of " + re.escape(cobalt_key), timeout=60)
    assert _overlaid(a.inst, cobalt)
    sk = ppom.read_skins(a.c, ppom.find_block(a.c))
    assert sk is None or sk["map"] == [], sk          # Cobalt: none of P+'s slots
    pplus_card = _card(a)
    a = _relaunch(a, None, None)
    (Path(a.inst.user_dir) / "Online" / "search-games.json").write_text(json.dumps({"version": 1, "onlyThis": False,
        "games": [{"key": PPLUS_KEY, "name": "Project+", "card": pplus_card, "boot": ""},
                  {"key": cobalt_key, "name": "Cobalt X", "card": cobalt, "boot": cobalt_boot}]}))
    _at_menus(a)
    assert _overlaid(a.inst, str(Path(a.inst.user_dir) / "Wii" / "sd.raw"))   # (as the list names it)
    b = _boot_game(dolphin, "sk-sw-b", backend, ub, gpu_backend, cobalt, cobalt_boot)
    _at_menus(b)
    _queue(b, "unranked")
    pick(b)
    _queue(a, "unranked")
    pick(a)
    sk = ppom.read_skins(a.c, ppom.find_block(a.c))
    assert sk is not None and [m[0] for m in sk["map"]] == [FOX_KIND], sk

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
    assert _overlaid(a.inst, cobalt)
    a.shot("20-cobalt-css-a")
    sk = ppom.read_skins(a.c, ppom.find_block(a.c))
    assert sk is not None and sk["map"] == [] and sk["own_slot"] == 0, sk
    n = a.finds()
    a.press_until("START", lambda: a.finds() > n, "A's search in Cobalt")
    _wait(lambda: a.scene() == "scMelee" and b.scene() == "scMelee", 90, "the match on both")
    _wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" and online_set.gstatus(g.c)["current_frame"] > 400
                      for g in (a, b)), 120, "the fight on both")
    a.shot("21-cobalt-match-a")
    b.shot("21-cobalt-match-b")
    for g in (a, b):
        s = ppom.read_skins(g.c, ppom.find_block(g.c))
        assert s is not None and s["own_slot"] == 0 and s["pics_want"] == [0, 0, 0, 0], (g.inst.name, s)
    game = online_set.play_game([a, b], 1)
    print("checksums", game["checksums"])
    assert game["checksums"]["mismatches"] == 0 and game["checksums"]["compared"] > 300, game["checksums"]


def test_the_card_stays_as_it_is_with_a_skin_on(dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """With a skin on, the game reads its card through the overlay and the card's file is not written:
    Dolphin keeps the game's writes (here the dates of the files it opened) in a file, and once it is
    gone the launcher puts the files the game changed on the card, none here, and nothing of the
    skin. (A file the game saved: ppo-skins card_writes.rs and Dolphin's SDCardOverlayTest.)"""
    from ppharness.instance import InstanceConfig
    skin = _skin()
    out = ARTIFACTS / "skin-saves"
    user_data = out / "launcher-user-data"
    shutil.rmtree(out, ignore_errors=True)
    user_data.mkdir(parents=True)
    cards = user_data / "skins" / "cards" / "play.json"
    cfg = InstanceConfig(cpu_thread=True, video_backend=gpu_backend,
                         dolphin_ini={"DSP": {"Volume": 0}, "Core": {"WiiSDCardList": str(cards)}})
    inst = dolphin("sk-saves", config=cfg, client_timeout=60.0, boot="netplay")
    d = inst.create()
    card = d / "Wii" / "sd.raw"

    def listing() -> dict[str, int]:
        with open(card, "rb") as f:
            return {p: e.size for p, e in fat32.Fat32(f).walk()}

    print(_play_setup(user_data, card, d / "Online", skin))
    before, stamp = listing(), card.stat().st_mtime_ns
    writes = user_data / "skins" / "cards" / "pplus.writes"
    inst.launch()
    c = inst.connect()
    st = c.wait_state("running", timeout=120)
    c.wait_frame(st.frame + 300, timeout_ms=120000)
    B.boot_to_css(c, 0)
    time.sleep(3)
    inst.stop()
    assert _overlaid(inst, str(card))
    raw = writes.read_bytes()
    assert raw[:8] == b"BOSDWRT1" and len(raw) > 8 + 12 + 512, "the game's writes were not kept"
    assert card.stat().st_mtime_ns == stamp and listing() == before
    r = subprocess.run([os.environ["PPHARNESS_PLAY_SETUP_TOOL"], str(user_data), "--keep"], capture_output=True, text=True)
    print(r.stdout, r.stderr)
    assert r.returncode == 0 and not writes.exists() and not list(writes.parent.glob("*.kept"))
    assert listing() == before
    with open(card, "rb") as f:
        assert not fat32.Fat32(f).check()


def test_skin_in_another_build(dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """vBrawl started alone (Other Games) with the skin in the place of Fox's costume 00: player 1's Fox
    wears it, player 2's (another costume) is vBrawl's own (the screenshots). The card is not written.
    Needs PPHARNESS_VBRAWL (a vBrawl card) and PPHARNESS_VBRAWL_BOOT (its launcher .dol)."""
    from ppharness.instance import InstanceConfig
    vbrawl, boot = os.environ.get("PPHARNESS_VBRAWL"), os.environ.get("PPHARNESS_VBRAWL_BOOT")
    if not vbrawl or not boot:
        pytest.skip("PPHARNESS_VBRAWL / PPHARNESS_VBRAWL_BOOT not set")
    skin = _skin()
    out = ARTIFACTS / "skin-build"
    user_data = out / "launcher-user-data"
    shutil.rmtree(out, ignore_errors=True)
    user_data.mkdir(parents=True)
    cards = user_data / "skins" / "cards" / "play.json"
    cfg = InstanceConfig(cpu_thread=True, video_backend=gpu_backend,
                         dolphin_ini={"DSP": {"Volume": 0}, "Core": {"WiiSDCardList": str(cards)}},
                         config_args=(f"Dolphin.General.WiiSDCardPath={vbrawl}",))
    inst = dolphin("sk-build", config=cfg, client_timeout=60.0, boot=boot)
    d = inst.create()
    print(_play_setup(user_data, d / "Wii" / "sd.raw", d / "Online", skin,
                      "--offline", "--build", "vbrawl", "vBrawl", vbrawl, "--no", "0"))
    assert [c["card"] for c in json.loads(cards.read_text())["cards"]].count(vbrawl) == 1
    stamp = os.stat(vbrawl).st_mtime_ns
    inst.launch()
    c = inst.connect()
    st = c.wait_state("running", timeout=120)
    c.wait_frame(st.frame + 300, timeout_ms=120000)
    # The plugin opens the menus on the ONLINE page, and vBrawl starts there (no boot to the CSS):
    # back out of it, then Group, Brawl.
    for _ in range(40):
        if B.read_scene(c.read_mem).scene is B.Scene.MAIN_MENU:
            break
        B.tap(c, 0, ["A"])
        c.wait_frame(c.status().frame + 40)
    c.wait_frame(c.status().frame + 120)
    for buttons, stick in ((["B"], (128, 128)), ([], (0, 128)), ([], (128, 255)), (["A"], (128, 128)), (["A"], (128, 128))):
        B.tap(c, 0, buttons, hold=4, release=4, main=stick)
        c.wait_frame(c.status().frame + 70)
    B.wait_scene(c, [B.Scene.CSS])
    B.wait_css_ready(c, [0, 1])
    c.wait_frame(c.status().frame + 180, timeout_ms=60000)
    B.css_pick_character(c, 0, B.CSS_ID["fox"])
    B.css_pick_character(c, 1, B.CSS_ID["fox"])
    c.screenshot(str(out / "css.png"))
    B.css_start(c, 0)
    B.sss_pick_stage(c, B.STAGE_KIND["battlefield"], 0)
    B.wait_match_start(c)
    c.wait_frame(c.status().frame + 120, timeout_ms=60000)
    c.screenshot(str(out / "match.png"))
    assert _overlaid(inst, vbrawl)
    inst.stop()
    assert os.stat(vbrawl).st_mtime_ns == stamp
