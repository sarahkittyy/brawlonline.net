"""A search of several games on the Unranked / Ranked character select (docs/design/game-switch.md
§4.6): the launcher's list in ``<User>/Online/search-games.json``, the games line under the grid,
RANKED (UNRANKED) where Ranked shows the rating, and the games button next to
LEAVE ("3 GAMES" / "P+", this game's name), which cuts the search to this game only and back; the choice is written
back to the file, and a search's ticket names the list's other games (Dolphin's log).

Instances are named ``sg-*``. Screenshots go to ``run/artifacts/game-bridge/search-games/``. Needs
what ``test_online_unranked.py`` needs.
"""

from __future__ import annotations

import json
import os
import struct
import time
from pathlib import Path
from typing import Callable, Iterator

import pytest

from ppharness.backend import OnlineBackend
from ppharness.client import PadInput
from ppharness.instance import DolphinInstance

from test_online import _make_backend, _wait
from test_online_game import Game, _boot

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu]

TEST = "search-games"
GAMES = [
    {"key": "Project+:bc298983bc1e2e55afc2156e77069341", "name": "Project+"},
    {"key": "Cobalt:ddf5a650825fa98d7a81d83351f091aa", "name": "Cobalt X"},
    {"key": "rex_:747b3fc31200c2aea36293fa91b2c657", "name": "REX"},
]
BUTTON_GAMES = 0x32            # rules_button.cpp: the games button's hand button number
HAND_X = 0x90                  # muSelCharHand: x, y
SCR_SHOWN = 12                 # online_menu.cpp's scratch[12]: 0x40000000 the games line printed


@pytest.fixture(scope="module")
def backend() -> Iterator[OnlineBackend]:
    be = _make_backend()
    try:
        yield be
    finally:
        be.stop()


def _write_games(d: Path, only: bool = False) -> None:
    (d / "Online").mkdir(parents=True, exist_ok=True)
    (d / "Online" / "search-games.json").write_text(
        json.dumps({"version": 1, "games": GAMES, "onlyThis": only}), encoding="utf-8")


def _read_games(g: Game) -> dict:
    return json.loads((Path(g.inst.user_dir) / "Online" / "search-games.json").read_text(encoding="utf-8"))


def _u32(g: Game, a: int) -> int:
    return struct.unpack(">I", g.c.read_mem(a, 4))[0]


def _task(g: Game) -> int:
    return _u32(g, _u32(g, _u32(g, 0x805A0060) + 4) + 0x400)


def _hand(g: Game) -> tuple[float, float]:
    h = _u32(g, _u32(g, _task(g) + 0x44) + 0x1A8)
    return struct.unpack(">ff", g.c.read_mem(h + HAND_X, 8))


def _hand_button(g: Game) -> int:
    return _u32(g, _u32(g, _u32(g, _task(g) + 0x44) + 0x1A8) + 0xAC)


def ppom_sym(g: Game, name: str) -> int:
    """A plugin symbol's address (test_rooms_ui's ppom_sym, for this module's Game)."""
    import test_rooms_ui

    class _G:
        c = g.c

        @staticmethod
        def u32(a: int) -> int:
            return _u32(g, a)
    return test_rooms_ui.ppom_sym(_G, name)   # type: ignore[arg-type]


def _look(g: Game, own_scale: float, own_dy: float, line_down: float, line_scale: float) -> None:
    """online_menu.cpp g_gamesLook: a two-line own text's scale and nudge, the games line's place and scale."""
    g.c.write_mem(ppom_sym(g, "g_gamesLook"), struct.pack(">4f", own_scale, own_dy, line_down, line_scale))
    g.steps("wait 10")


def _button(g: Game) -> dict:
    """g_gamesButton (rules_button.cpp): made, presses, hits, its colL / colR rect."""
    made, presses, hits, l, r, t, b = struct.unpack(">3I4f", g.c.read_mem(ppom_sym(g, "g_gamesButton"), 0x1C))
    return {"made": made, "presses": presses, "hits": hits, "rect": (l, r, t, b)}


def _hand_to(g: Game, x: float, y: float, tol: float = 0.4) -> None:
    """Closed loop: the stick toward (x, y) until the hand is there (test_rooms_ui's)."""
    for _ in range(120):
        hx, hy = _hand(g)
        dx, dy = x - hx, y - hy
        if abs(dx) <= tol and abs(dy) <= tol:
            return
        def axis(d: float) -> int:
            if abs(d) <= tol:
                return 128
            v = max(45, min(127, int(abs(d) * 15)))
            return 128 + (v if d > 0 else -v)
        near = max(abs(dx), abs(dy)) < 1.5
        g.c.pad_script(0, [PadInput(main=(axis(dx), axis(dy)), hold=1 if near else 3), PadInput(hold=2)])
        g.steps("wait 3" if near else "wait 5")
    raise AssertionError(f"hand did not reach {(x, y)}: {_hand(g)}")


def _press_games(g: Game) -> None:
    l, r, t, b = _button(g)["rect"]
    _hand_to(g, (l + r) / 2, (t + b) / 2)
    _wait(lambda: _hand_button(g) == BUTTON_GAMES, 5, "the hand on the games button")
    presses = _button(g)["presses"]
    g.steps("tap A 4", "wait 40")
    assert _button(g)["presses"] == presses + 1


def _line_shown(g: Game) -> None:
    _wait(lambda: g.debug_scratch()[SCR_SHOWN] & 0x40000000, 15, "the games line")
    _wait(lambda: _button(g)["made"] > 0, 15, "the games button")
    g.steps("wait 30")


def test_search_games_on_the_css(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                 gpu_backend: str) -> None:
    u = backend.create_user("gina", "GINA")
    g = _boot(dolphin, "sg-a", backend, u, gpu_backend, TEST, "gameplay", before_launch=lambda d: _write_games(d))
    g.to_main_menu()
    g.to_online_page()
    g.to_css("ranked")
    _line_shown(g)
    g.shot("10-ranked-3-games")
    # PPHARNESS_SG_LOOKS="scale,dy,down,lineScale;...": other looks to compare (screenshots only).
    import os
    looks = [x for x in os.environ.get("PPHARNESS_SG_LOOKS", "").split(";") if x]
    for i, look in enumerate(looks):
        _look(g, *[float(v) for v in look.split(",")])
        g.steps("wait 20")
        g.shot(f"look-{i}-{look.replace(',', '_')}")
    if looks:
        _look(g, 0.5, 3.0, 70.0, 0.6)

    # The games button: this game only (written back for the launcher), and back to the list.
    _press_games(g)
    _wait(lambda: _read_games(g)["onlyThis"] is True, 5, "onlyThis in the file")
    assert [x["key"] for x in _read_games(g)["games"]] == [x["key"] for x in GAMES]
    g.steps("wait 30")
    g.shot("11-ranked-this-game-only")
    _press_games(g)
    _wait(lambda: _read_games(g)["onlyThis"] is False, 5, "the list again")
    g.steps("wait 30")
    g.shot("12-ranked-3-games-again")

    # A search names the list's other games in its ticket.
    mark = g.mark()
    n = g.finds()
    g.press_until("START", lambda: g.finds() > n, "FIND_OPPONENT")
    g.inst.wait_for_log(r"\[Matchmaking\] Searching 2 more game\(s\): Cobalt:ddf5.*, rex_:747b", timeout=15, since=mark)
    time.sleep(2)
    g.shot("13-ranked-searching")


def test_search_games_unranked_and_the_room_banner(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                                   gpu_backend: str) -> None:
    u = backend.create_user("hugo", "HUGO")
    g = _boot(dolphin, "sg-b", backend, u, gpu_backend, TEST, "gameplay", before_launch=lambda d: _write_games(d))
    g.to_main_menu()
    g.to_online_page()
    g.to_css("unranked")
    _line_shown(g)
    g.shot("20-unranked-3-games")
    n = g.finds()
    g.press_until("START", lambda: g.finds() > n, "FIND_OPPONENT")
    time.sleep(4)
    g.shot("21-unranked-room-banner")
    # The banner's letters keep the one-game line's width (training_room.cpp fitBanner): the
    # three games' line, 82 letters to the one game's 56, has its model 1.15 times wider in x
    # (HUD 0x805A0300 +0x18 the banner, its MuObject +0x10 the model, ScnLeaf scale +0xDC).
    obj = _u32(g, _u32(g, _u32(g, 0x805A0300) + 0x18))
    scale = struct.unpack(">f", g.c.read_mem(_u32(g, obj + 0x10) + 0xDC, 4))[0]
    assert 1.1 < scale < 1.2, scale


# ---- A match found in another game: the switch (docs/design/game-switch.md §4.3) ------------------
# PPHARNESS_SG_COBALT: a Cobalt X SD card image with this plugin on it (/Cobalt/pf/plugins);
# PPHARNESS_SG_COBALT_BOOT: its boot file ("Cobalt Launcher.dol"). Both players use the one card
# (Dolphin opens it shared; writes are off here, so its time, part of a snapshot's fingerprint, stays).
# With PPHARNESS_RECOMP and PPHARNESS_RECOMP_NAMES=sg-sw-a, player A is an EmissaryRecomp (its snapshots are the
# recomp's game switch's, game_switch.cpp) and B a Dolphin.
# PPHARNESS_SG_COBALT_KEY: another Cobalt release's build key (dolphin.log "GameBuild: the game is").
COBALT_KEY = os.environ.get("PPHARNESS_SG_COBALT_KEY") or "Cobalt:ee8a6422b0cd2077861a51574b09e742"   # Cobalt Launcher.dol's
PPLUS_KEY = "Project+:bc298983bc1e2e55afc2156e77069341"
SWITCH_LOG = r"(?:GameSwitch|game switch): "   # Dolphin's log lines, EmissaryRecomp's


def _launch(inst: DolphinInstance, card: str | None, boot: str | None) -> None:
    """inst.launch() on the build of `card` and `boot` (None: Project+). A Dolphin names them on its command line
    (_boot_game, _relaunch); an EmissaryRecomp (PPHARNESS_RECOMP_NAMES matching the name) plays Wii/sd.raw, so the
    card is linked in there (Project+'s, with the plugin, kept as Wii/pplus.raw), with that build's codes
    (PPHARNESS_MOD_FOLDER as it launches) and its boot file as the build's key."""
    import os
    from ppharness.recomp import RecompInstance
    if not isinstance(inst, RecompInstance):
        inst.launch()
        return
    wii = Path(inst.user_dir) / "Wii"
    pplus = wii / "pplus.raw"
    if not pplus.exists():
        os.link(wii / "sd.raw", pplus)
    (wii / "sd.raw").unlink()
    os.link(card or pplus, wii / "sd.raw")
    inst.env["BRAWL_SD_CARD"] = card or str(wii / "sd.raw")
    inst.boot_file = (lambda b=Path(boot): b) if boot else (lambda: None)
    before = os.environ.get("PPHARNESS_MOD_FOLDER")
    os.environ["PPHARNESS_MOD_FOLDER"] = "Cobalt" if card else "Project+"
    try:
        inst.launch()
    finally:
        if before is None:
            os.environ.pop("PPHARNESS_MOD_FOLDER", None)
        else:
            os.environ["PPHARNESS_MOD_FOLDER"] = before


def _card(g: Game) -> str:
    """Project+'s card of this instance (a recomp's is kept as Wii/pplus.raw, _launch)."""
    wii = Path(g.inst.user_dir) / "Wii"
    return str(wii / "pplus.raw" if (wii / "pplus.raw").exists() else wii / "sd.raw")


def _boot_game(dolphin: Callable[..., DolphinInstance], name: str, be: OnlineBackend, user, video: str,
               card: str | None, boot: str | None, before=None, core: dict | None = None) -> Game:
    """test_online_game._boot with the build's own card and boot file (None: P+'s, the plugin put
    on the instance's card). `core`: more of Dolphin.ini's [Core]."""
    import shutil
    import patch_sd
    from test_online import _logged_in
    from test_online_game import ARTIFACTS, PLUGIN
    from ppharness.instance import InstanceConfig
    ini = {"Online": {"UseDevServer": True, "MatchmakingPort": be.mm_port, "DevAccountsUrl": be.accounts_url},
           "Core": {"WiiSDCardAllowWrites": False, **(core or {})}}
    cfg = InstanceConfig(cpu_thread=True, video_backend=video, dolphin_ini=ini, standard_controllers=(0, 1),
                         config_args=(f"Dolphin.General.WiiSDCardPath={card}",) if card else ())
    inst = dolphin(name, config=cfg, client_timeout=60.0, boot=boot or "offline")
    d = inst.create()
    patch_sd.patch_image(d / "Wii" / "sd.raw", [(PLUGIN.read_bytes(), patch_sd.plugin_sd_path(PLUGIN))])
    user.write_user_json(d)
    if before:
        before(d)
    _launch(inst, card, boot)
    inst.connect()
    out = ARTIFACTS / TEST / name
    shutil.rmtree(out, ignore_errors=True)
    g = Game(inst, user, out)
    g.c.online_session_backend("gameplay")
    _logged_in(inst, user)
    return g


def _relaunch(g: Game, card: str | None, boot: str | None) -> Game:
    """The same instance (its User folder, so its kept snapshots) started again on another build."""
    from test_online import _logged_in
    inst = g.inst
    inst.stop()
    inst.process = None   # (launch() starts a new process, in the same User folder)
    inst.client = None
    inst.config.config_args = [f"Dolphin.General.WiiSDCardPath={card}"] if card else []
    inst.boot = boot or "offline"
    _launch(inst, card, boot)
    inst.connect()
    g2 = Game(inst, g.user, g.out)
    g2.c.online_session_backend("gameplay")
    _logged_in(inst, g.user)
    return g2


def _queue(g: Game, queue: str) -> None:
    """The launcher's Play unranked / ranked (join-room.json kind "queue"): that mode's CSS."""
    import os
    import uuid
    from datetime import datetime, timezone
    created = datetime.now(timezone.utc).isoformat(timespec="milliseconds").replace("+00:00", "Z")
    d = Path(g.inst.user_dir) / "Online"
    tmp = d / "join-room.json.tmp"
    tmp.write_text(json.dumps({"version": 1, "id": str(uuid.uuid4()), "kind": "queue", "queue": queue,
                               "createdAt": created}))
    os.replace(tmp, d / "join-room.json")
    _wait(lambda: g.scene() == "scSelctCharacter", 60, f"the {queue} CSS")
    g.steps("wait 60")


def _at_menus(g: Game) -> None:
    _wait(lambda: g.bridge().get("found") and g.bridge().get("build"), 60, "the plugin and the build")
    _wait(lambda: g.scene() == "muMenuMain", 60, "the menus")


@pytest.mark.parametrize("trains", [False, True], ids=["from-css", "from-waiting-room"])
def test_a_match_in_another_game_switches_to_it(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                               gpu_backend: str, trains: bool) -> None:
    """trains: A searches first and trains in Project+'s waiting room (Online Training) until B's search pairs them
    in Cobalt; else B searches first and A is paired from its CSS."""
    import os
    cobalt, cobalt_boot = os.environ.get("PPHARNESS_SG_COBALT"), os.environ.get("PPHARNESS_SG_COBALT_BOOT")
    if not cobalt or not cobalt_boot:
        pytest.skip("PPHARNESS_SG_COBALT / PPHARNESS_SG_COBALT_BOOT not set")
    from test_rooms_game import pick
    n = "w" if trains else "c"
    ua, ub = backend.create_user(f"ann{n}", f"ANN{n.upper()}"), backend.create_user(f"ben{n}", f"BEN{n.upper()}")

    # A ran Cobalt once: Dolphin kept a snapshot of it at its menus.
    a = _boot_game(dolphin, "sg-sw-a" + ("w" if trains else ""), backend, ua, gpu_backend, cobalt, cobalt_boot)
    mark = a.mark()
    _at_menus(a)
    assert a.bridge()["build"] == COBALT_KEY, a.bridge()["build"]
    a.inst.wait_for_log(SWITCH_LOG + r"kept a snapshot of " + COBALT_KEY, timeout=30, since=mark)
    a.shot("10-cobalt-menus-kept")

    # A plays Project+ now, its search's list Project+ and Cobalt (with their cards and boot files).
    pplus_card = _card(a)
    a = _relaunch(a, None, None)
    (Path(a.inst.user_dir) / "Online" / "search-games.json").write_text(json.dumps({"version": 1, "onlyThis": False,
        "games": [{"key": PPLUS_KEY, "name": "Project+", "card": pplus_card, "boot": ""},
                  {"key": COBALT_KEY, "name": "Cobalt X", "card": cobalt, "boot": cobalt_boot}]}))
    _at_menus(a)

    # B: Cobalt alone, searching Unranked.
    b = _boot_game(dolphin, "sg-sw-b" + ("w" if trains else ""), backend, ub, gpu_backend, cobalt, cobalt_boot)
    _at_menus(b)
    _queue(b, "unranked")
    pick(b)
    _queue(a, "unranked")
    pick(a)
    a.shot("11-pplus-css")

    def search(g: Game, who: str) -> None:
        n = g.finds()
        g.press_until("START", lambda: g.finds() > n, f"{who}'s FIND_OPPONENT")

    # A searches Project+ and Cobalt: mm pairs them in Cobalt, A becomes Cobalt and lands on its
    # Unranked CSS with its search paired and its character (Fox) placed; START plays B.
    mark = a.mark()
    if trains:
        search(a, "A")
        _wait(lambda: a.scene() == "scMelee", 60, "A's waiting room")
        time.sleep(5)
        a.shot("11-pplus-waiting-room")
        search(b, "B")
    else:
        search(b, "B")
        time.sleep(2)
        search(a, "A")
    a.inst.wait_for_log(SWITCH_LOG + COBALT_KEY + r" from its snapshot", timeout=60, since=mark)
    time.sleep(0.3)
    a.shot("12-switch-card")
    _wait(lambda: a.bridge().get("build") == COBALT_KEY, 15, "Cobalt's build on A")
    _wait(lambda: a.scene() == "scSelctCharacter", 30, "Cobalt's CSS on A")
    a.steps("wait 90")
    a.shot("13-cobalt-css-paired")
    placed = _u32(a, ppom_sym(a, "g_switchPlaced"))
    assert 0 < placed < 0x100, hex(placed)   # the character A locked in, placed (in Cobalt's roster)
    n = a.finds()
    a.press_until("START", lambda: a.finds() > n, "A's search in Cobalt")
    _wait(lambda: a.scene() == "scMelee" and b.scene() == "scMelee", 90, "the match on both")
    time.sleep(8)
    a.shot("14-match-a")
    b.shot("14-match-b")
    for g in (a, b):
        assert g.bridge()["lost"] == 0
        assert g.bridge()["build"] == COBALT_KEY


# ---- A snapshot made ahead by a maker (docs/design/game-switch.md §4.4) ------------------------------
def _make_snapshot(dolphin: Callable[..., DolphinInstance], name: str, card: str, boot: str, player: Path) -> Path:
    """What the launcher's snapshot maker does: a hidden engine of its own (Null video, unthrottled, signed out:
    no user.json, so it never signs in as the player), on `card` and `boot`, with BRAWL_ONLINE_SNAPSHOT_MAKER naming
    the player's Brawl save. It keeps its snapshot at its menus and stops; the snapshot moves into `player`'s folder.
    Returns the .sav there."""
    import shutil
    from ppharness.instance import InstanceConfig
    save = Path(player) / "Wii" / "title" / "00010000" / "52534245" / "data"
    cfg = InstanceConfig(cpu_thread=True, video_backend="Null", emulation_speed=0.0, standard_controllers=(),
                         dolphin_ini={"Core": {"WiiSDCardAllowWrites": False}},
                         config_args=(f"Dolphin.General.WiiSDCardPath={card}",))
    maker = dolphin(name, config=cfg, boot=boot, env={"BRAWL_ONLINE_SNAPSHOT_MAKER": str(save)})
    t0 = time.monotonic()
    maker.launch()
    maker.connect()
    # (Under the harness the process outlives its game: the maker's own end is its log line.)
    maker.wait_for_log(r"snapshot maker: kept ", timeout=120)
    took = time.monotonic() - t0
    maker.stop()
    made = Path(maker.user_dir) / "Online" / "game-switch" / "dolphin"
    files = sorted(made.glob("*.sav"))
    assert files, f"the maker kept no snapshot ({maker.user_dir})"
    dest = Path(player) / "Online" / "game-switch" / "dolphin"
    dest.mkdir(parents=True, exist_ok=True)
    for f in made.iterdir():
        shutil.move(str(f), dest / f.name)
    print(f"snapshot maker: {files[0].name} in {took:.1f} s")
    return dest / files[0].name


def test_a_snapshot_made_ahead_switches(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                       gpu_backend: str) -> None:
    """A never ran Cobalt: a snapshot maker made A's Cobalt snapshot before A started. A, on Project+ with the list
    Project+ and Cobalt, is paired in Cobalt and switches to it in place, and the match plays.

    A's last lock-in had a name tag (last-tag.json, NoTap, which the save has): Cobalt's CSS after the switch starts
    with it (bug report #678: the snapshot's plugin had the signed-out maker's state, no tag, so every switch lost
    it)."""
    import os
    from test_name_tags import NOTAP
    cobalt, cobalt_boot = os.environ.get("PPHARNESS_SG_COBALT"), os.environ.get("PPHARNESS_SG_COBALT_BOOT")
    if not cobalt or not cobalt_boot:
        pytest.skip("PPHARNESS_SG_COBALT / PPHARNESS_SG_COBALT_BOOT not set")
    from test_rooms_game import pick
    ua, ub = backend.create_user("annm", "ANNM"), backend.create_user("benm", "BENM")
    made: list[Path] = []

    def before(d: Path) -> None:
        made.append(_make_snapshot(dolphin, "sg-mk-maker", cobalt, cobalt_boot, d))
        (d / "Online" / "last-tag.json").write_text(json.dumps({"tag": NOTAP}), encoding="utf-8")
    a = _boot_game(dolphin, "sg-mk-a", backend, ua, gpu_backend, None, None, before=before)
    assert made and made[0].name.startswith("Cobalt"), made
    pplus_card = _card(a)
    (Path(a.inst.user_dir) / "Online" / "search-games.json").write_text(json.dumps({"version": 1, "onlyThis": False,
        "games": [{"key": PPLUS_KEY, "name": "Project+", "card": pplus_card, "boot": ""},
                  {"key": COBALT_KEY, "name": "Cobalt X", "card": cobalt, "boot": cobalt_boot}]}))
    _at_menus(a)
    b = _boot_game(dolphin, "sg-mk-b", backend, ub, gpu_backend, cobalt, cobalt_boot)
    _at_menus(b)
    _queue(b, "unranked")
    pick(b)
    _queue(a, "unranked")
    pick(a)
    assert a.tag() == 0, a.tag()   # Project+'s CSS: the last lock-in's tag
    n = b.finds()
    b.press_until("START", lambda: b.finds() > n, "B's FIND_OPPONENT")
    time.sleep(2)
    mark = a.mark()
    n = a.finds()
    a.press_until("START", lambda: a.finds() > n, "A's FIND_OPPONENT")
    a.inst.wait_for_log(SWITCH_LOG + COBALT_KEY + r" from its snapshot", timeout=60, since=mark)
    _wait(lambda: a.bridge().get("build") == COBALT_KEY, 15, "Cobalt's build on A")
    _wait(lambda: a.scene() == "scSelctCharacter", 30, "Cobalt's CSS on A")
    a.steps("wait 90")
    a.shot("31-maker-snapshot-cobalt-css")
    assert a.tag() == 0, a.tag()   # NoTap, the save's first tag
    n = a.finds()
    a.press_until("START", lambda: a.finds() > n, "A's search in Cobalt")
    _wait(lambda: a.scene() == "scMelee" and b.scene() == "scMelee", 90, "the match on both")
    time.sleep(8)
    a.shot("32-maker-snapshot-match")
    for g in (a, b):
        assert g.bridge()["lost"] == 0
        assert g.bridge()["build"] == COBALT_KEY


def test_a_match_in_a_game_with_no_snapshot_reboots_in_place(backend: OnlineBackend,
                                                            dolphin: Callable[..., DolphinInstance],
                                                            gpu_backend: str) -> None:
    """A never ran Cobalt and has no snapshot of it: paired in Cobalt, A's Dolphin boots Cobalt in its own window
    (Online/GameSwitch RebootInto, the card up meanwhile) and goes to Cobalt's Unranked CSS paired; the match plays."""
    import os
    cobalt, cobalt_boot = os.environ.get("PPHARNESS_SG_COBALT"), os.environ.get("PPHARNESS_SG_COBALT_BOOT")
    if not cobalt or not cobalt_boot:
        pytest.skip("PPHARNESS_SG_COBALT / PPHARNESS_SG_COBALT_BOOT not set")
    from test_rooms_game import pick
    ua, ub = backend.create_user("annr", "ANNR"), backend.create_user("benr", "BENR")
    a = _boot_game(dolphin, "sg-rb-a", backend, ua, gpu_backend, None, None)
    pid = a.inst.process.pid
    pplus_card = _card(a)
    (Path(a.inst.user_dir) / "Online" / "search-games.json").write_text(json.dumps({"version": 1, "onlyThis": False,
        "games": [{"key": PPLUS_KEY, "name": "Project+", "card": pplus_card, "boot": ""},
                  {"key": COBALT_KEY, "name": "Cobalt X", "card": cobalt, "boot": cobalt_boot}]}))
    _at_menus(a)
    b = _boot_game(dolphin, "sg-rb-b", backend, ub, gpu_backend, cobalt, cobalt_boot)
    _at_menus(b)
    _queue(b, "unranked")
    pick(b)
    _queue(a, "unranked")
    pick(a)
    n = b.finds()
    b.press_until("START", lambda: b.finds() > n, "B's FIND_OPPONENT")
    time.sleep(2)
    mark = a.mark()
    n = a.finds()
    a.press_until("START", lambda: a.finds() > n, "A's FIND_OPPONENT")
    a.inst.wait_for_log(SWITCH_LOG + r"no snapshot of " + COBALT_KEY + r": booting", timeout=60, since=mark)
    t0 = time.monotonic()
    # (No screenshot of the card: the harness's screenshot does not take the on-screen layer it is drawn on, and one
    # asked while the old game stops finds the video backend going away.)
    _wait(lambda: a.bridge().get("build") == COBALT_KEY, 60, "Cobalt's build on A")
    _wait(lambda: a.scene() == "scSelctCharacter", 60, "Cobalt's CSS on A")
    print(f"reboot: Cobalt's CSS {time.monotonic() - t0:.1f} s after the boot started")
    assert a.inst.process.pid == pid and a.inst.process.poll() is None   # the same process, still running
    a.steps("wait 90")
    a.shot("42-reboot-cobalt-css")
    n = a.finds()
    a.press_until("START", lambda: a.finds() > n, "A's search in Cobalt")
    _wait(lambda: a.scene() == "scMelee" and b.scene() == "scMelee", 90, "the match on both")
    time.sleep(8)
    a.shot("43-reboot-match")
    for g in (a, b):
        assert g.bridge()["lost"] == 0
        assert g.bridge()["build"] == COBALT_KEY


# ---- EmissaryRecomp: snapshots made by a hidden EmissaryRecomp (docs/design/game-switch.md §4.7) -----------------
# PPHARNESS_RECOMP with PPHARNESS_RECOMP_NAMES matching sg-rr-a, sg-rr-maker, sg-ra-a and sg-ra-maker (A and its makers
# EmissaryRecomps, B a Dolphin), e.g. "sg-r[ra]-(a|maker)$".
def _visible_windows(pid: int) -> list[int]:
    """The visible top-level windows of process `pid`, largest first (Windows; none elsewhere)."""
    import os
    if os.name != "nt":
        return []
    import ctypes
    import ctypes.wintypes as wt
    user32 = ctypes.windll.user32
    found: list[tuple[int, int]] = []

    @ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
    def visit(hwnd, _):
        owner = wt.DWORD()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
        if owner.value == pid and user32.IsWindowVisible(hwnd):
            rc = wt.RECT()
            user32.GetWindowRect(hwnd, ctypes.byref(rc))
            found.append(((rc.right - rc.left) * (rc.bottom - rc.top), hwnd))
        return True
    user32.EnumWindows(visit, 0)
    return [h for _, h in sorted(found, reverse=True)]


def _window_shot(hwnd: int, path: Path) -> None:
    """The window as the player sees it, the recomp's overlay (the card) included: PrintWindow(PW_RENDERFULLCONTENT).
    (The harness's screenshot is the game's picture alone.)"""
    import ctypes
    import ctypes.wintypes as wt
    from PIL import Image
    user32, gdi32 = ctypes.windll.user32, ctypes.windll.gdi32
    rc = wt.RECT()
    user32.GetWindowRect(hwnd, ctypes.byref(rc))
    w, h = rc.right - rc.left, rc.bottom - rc.top
    hdc = user32.GetWindowDC(hwnd)
    mem = gdi32.CreateCompatibleDC(hdc)
    bmp = gdi32.CreateCompatibleBitmap(hdc, w, h)
    gdi32.SelectObject(mem, bmp)
    user32.PrintWindow(hwnd, mem, 2)
    buf = ctypes.create_string_buffer(w * h * 4)
    bmi = (ctypes.c_uint32 * 10)(40, w, -h, 1 | (32 << 16), 0, 0, 0, 0, 0, 0)
    gdi32.GetDIBits(mem, bmp, 0, h, buf, bmi, 0)
    path.parent.mkdir(parents=True, exist_ok=True)
    Image.frombuffer("RGBA", (w, h), buf, "raw", "BGRA", 0, 1).convert("RGB").save(path)
    gdi32.DeleteObject(bmp)
    gdi32.DeleteDC(mem)
    user32.ReleaseDC(hwnd, hdc)


def _recomp_save(g: Game) -> Path:
    """The Brawl save an EmissaryRecomp instance plays (its NAND, RecompInstance._prepare_recomp)."""
    return Path(g.inst.user_dir) / "recomp" / "UserData" / "NAND" / "title" / "00010000" / "52534245" / "data"


def _make_recomp_snapshot(dolphin: Callable[..., DolphinInstance], name: str, card: str, boot: str,
                          player: Game) -> float:
    """What the launcher's EmissaryRecomp maker does (manager._makeEmissarySnapshot): an EmissaryRecomp of its own,
    its window never shown (AURORA_HIDDEN_WINDOW), signed out (no user.json), on `card` and `boot`, with
    BRAWL_ONLINE_SNAPSHOT_MAKER naming the player's Brawl save. It keeps its snapshot at its menus and quits; the
    snapshot moves into the player's folder. Returns how long it took (s)."""
    import shutil
    from ppharness.instance import InstanceConfig
    from ppharness.recomp import RecompInstance
    cfg = InstanceConfig(cpu_thread=True, video_backend="Null", standard_controllers=(),
                         dolphin_ini={"Core": {"WiiSDCardAllowWrites": False}})
    maker = dolphin(name, config=cfg, boot=boot,
                    env={"BRAWL_ONLINE_SNAPSHOT_MAKER": str(_recomp_save(player)), "AURORA_HIDDEN_WINDOW": "1"})
    assert isinstance(maker, RecompInstance), "PPHARNESS_RECOMP_NAMES must match " + name
    import threading
    maker.create()
    t0 = time.monotonic()
    _launch(maker, card, boot)
    shown: list[int] = []
    done = threading.Event()

    def watch() -> None:   # the maker's window must never show
        while not done.is_set() and maker.process is not None and maker.process.poll() is None:
            shown.extend(_visible_windows(maker.process.pid))
            time.sleep(0.1)
    watcher = threading.Thread(target=watch, daemon=True)
    watcher.start()
    maker.wait_for_log(r"snapshot maker: kept ", timeout=120)
    took = time.monotonic() - t0
    end = time.monotonic() + 20
    while maker.process.poll() is None and time.monotonic() < end:   # it quits by itself
        time.sleep(0.2)
    quit_alone = maker.process.poll() is not None
    done.set()
    watcher.join(5)
    maker.stop()
    assert quit_alone, "the maker did not quit once its snapshot was kept"
    assert not shown, f"the maker showed a window ({len(shown)} sightings)"
    made = Path(maker.user_dir) / "Online" / "game-switch" / "emissary"
    files = sorted(made.glob("*.sav"))
    assert files, f"the maker kept no snapshot ({maker.user_dir})"
    dest = Path(player.inst.user_dir) / "Online" / "game-switch" / "emissary"
    dest.mkdir(parents=True, exist_ok=True)
    for ext in (".sav", ".json"):   # (the notes last, as the launcher moves them)
        for f in made.glob("*" + ext):
            shutil.move(str(f), dest / f.name)
    print(f"recomp snapshot maker: {files[0].name} in {took:.1f} s")
    return took


def _recomp_pair(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str, n: str,
                 cobalt: str, cobalt_boot: str) -> tuple[Game, Game]:
    """A: an EmissaryRecomp on Project+ with the list Project+ and Cobalt, at its menus; B: a Dolphin on Cobalt."""
    from ppharness.recomp import RecompInstance
    ua, ub = backend.create_user(f"ann{n}", f"ANN{n.upper()}"), backend.create_user(f"ben{n}", f"BEN{n.upper()}")
    a = _boot_game(dolphin, f"sg-r{n}-a", backend, ua, gpu_backend, None, None)
    if not isinstance(a.inst, RecompInstance):
        pytest.skip(f"PPHARNESS_RECOMP / PPHARNESS_RECOMP_NAMES do not make sg-r{n}-a an EmissaryRecomp")
    pplus_card = _card(a)
    (Path(a.inst.user_dir) / "Online" / "search-games.json").write_text(json.dumps({"version": 1, "onlyThis": False,
        "games": [{"key": PPLUS_KEY, "name": "Project+", "card": pplus_card, "boot": ""},
                  {"key": COBALT_KEY, "name": "Cobalt X", "card": cobalt, "boot": cobalt_boot}]}))
    _at_menus(a)
    b = _boot_game(dolphin, f"sg-r{n}-b", backend, ub, gpu_backend, cobalt, cobalt_boot)
    _at_menus(b)
    return a, b


def _recomp_match(a: Game, b: Game, shot: str) -> None:
    _wait(lambda: a.bridge().get("build") == COBALT_KEY, 15, "Cobalt's build on A")
    _wait(lambda: a.scene() == "scSelctCharacter", 30, "Cobalt's CSS on A")
    a.steps("wait 90")
    a.shot(shot + "-cobalt-css")
    n = a.finds()
    a.press_until("START", lambda: a.finds() > n, "A's search in Cobalt")
    _wait(lambda: a.scene() == "scMelee" and b.scene() == "scMelee", 90, "the match on both")
    time.sleep(8)
    a.shot(shot + "-match")
    for g in (a, b):
        assert g.bridge()["lost"] == 0
        assert g.bridge()["build"] == COBALT_KEY


def _recomp_search(a: Game, b: Game) -> None:
    from test_rooms_game import pick
    _queue(b, "unranked")
    pick(b)
    _queue(a, "unranked")
    pick(a)
    n = b.finds()
    b.press_until("START", lambda: b.finds() > n, "B's FIND_OPPONENT")
    time.sleep(2)
    n = a.finds()
    a.press_until("START", lambda: a.finds() > n, "A's FIND_OPPONENT")


def test_a_recomp_with_no_snapshot_has_one_made_and_switches(backend: OnlineBackend,
                                                              dolphin: Callable[..., DolphinInstance],
                                                              gpu_backend: str) -> None:
    """A (EmissaryRecomp) has no Cobalt snapshot: paired in Cobalt, it holds its card and asks the launcher for one
    (game-status makeSnapshot); a hidden EmissaryRecomp makes it, and A switches to it in place (the same process,
    its window never closed) and plays the match."""
    import os
    cobalt, cobalt_boot = os.environ.get("PPHARNESS_SG_COBALT"), os.environ.get("PPHARNESS_SG_COBALT_BOOT")
    if not cobalt or not cobalt_boot:
        pytest.skip("PPHARNESS_SG_COBALT / PPHARNESS_SG_COBALT_BOOT not set")
    a, b = _recomp_pair(backend, dolphin, gpu_backend, "r", cobalt, cobalt_boot)
    pid = a.inst.process.pid
    mark = a.mark()
    _recomp_search(a, b)
    status = Path(a.inst.user_dir) / "Online" / "game-status.json"

    def request() -> dict | None:
        try:
            r = json.loads(status.read_text()).get("makeSnapshot")
        except (OSError, ValueError):
            return None
        return r if isinstance(r, dict) and r.get("game") == COBALT_KEY else None
    _wait(lambda: request() is not None, 60, "A's makeSnapshot")
    asked = time.monotonic()
    r = request()
    assert r["card"] == cobalt and r["boot"] == cobalt_boot, r
    # A's window as the player sees it, every 0.5 s until 3 s after the switch: the card throughout.
    import threading
    stop = threading.Event()
    windows = _visible_windows(pid)

    def shots() -> None:
        i = 0
        while not stop.is_set() and windows:
            _window_shot(windows[0], a.out / f"51-window-{i:02d}-{time.monotonic() - asked:04.1f}s.png")
            i += 1
            time.sleep(0.5)
    shooter = threading.Thread(target=shots, daemon=True)
    shooter.start()
    _make_recomp_snapshot(dolphin, "sg-rr-maker", r["card"], r["boot"], a)
    a.inst.wait_for_log(SWITCH_LOG + COBALT_KEY + r" from a snapshot made for it", timeout=60, since=mark)
    print(f"no snapshot: switched {time.monotonic() - asked:.1f} s after A asked for one")
    time.sleep(3)
    stop.set()
    shooter.join(5)
    assert a.inst.process.pid == pid and a.inst.process.poll() is None   # the same process, still running
    _wait(lambda: request() is None, 10, "A's makeSnapshot cleared")
    _recomp_match(a, b, "52")


def test_a_recomp_snapshot_made_ahead_switches(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                              gpu_backend: str) -> None:
    """A (EmissaryRecomp) never ran Cobalt: a hidden EmissaryRecomp made its Cobalt snapshot while A sat at its menus.
    Paired in Cobalt, A switches to it at once."""
    import os
    cobalt, cobalt_boot = os.environ.get("PPHARNESS_SG_COBALT"), os.environ.get("PPHARNESS_SG_COBALT_BOOT")
    if not cobalt or not cobalt_boot:
        pytest.skip("PPHARNESS_SG_COBALT / PPHARNESS_SG_COBALT_BOOT not set")
    a, b = _recomp_pair(backend, dolphin, gpu_backend, "a", cobalt, cobalt_boot)
    _make_recomp_snapshot(dolphin, "sg-ra-maker", cobalt, cobalt_boot, a)
    mark = a.mark()
    _recomp_search(a, b)
    a.inst.wait_for_log(SWITCH_LOG + COBALT_KEY + r" from its snapshot", timeout=60, since=mark)
    _recomp_match(a, b, "53")
