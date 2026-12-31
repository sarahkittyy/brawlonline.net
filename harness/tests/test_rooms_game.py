"""Rooms end to end: the game's room UI (game-code/PPOnline) against Dolphin's side and our local
accounts + mm servers (docs/design/rooms.md, docs/rooms-game-interface.md).

Every step is played through the game's own screens with controller input: WITH FRIENDS >
Create Room on one game, WITH FRIENDS > Join Room and the room code on the keypad on the other,
the panels showing the others, START to get ready, the room's game under the gameplay session,
and back on the room's CSS. Screenshots: run/artifacts/game-code/rooms/<test>/<player>/.

Run with a Dolphin built from rooms-dolphin (PPHARNESS_DOLPHIN_DIR) and this plugin.
"""

from __future__ import annotations

import concurrent.futures
import contextlib
import sys
import time
from pathlib import Path
from typing import Any, Callable

import pytest

from ppharness import crossplay
from ppharness import paths as ppharness_paths
from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance

from test_online import _wait
from test_online_game import ROOT, WIFI_INTERFACE_TASK, Game, _boot, backend  # noqa: F401  (the backend fixture)

sys.path.insert(0, str(ROOT / "harness" / "tools"))
sys.path.insert(0, str(ROOT / "tools" / "gamecode"))
import mod_adapt  # noqa: E402
import online_set  # noqa: E402
import ppom  # noqa: E402
from ppharness import brawl as B  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu]

ART = ROOT / "run" / "artifacts" / "game-code" / "rooms"
CSS = "scSelctCharacter"

# The keypad's letter keys (every letter they show is taken in room-code mode), by (row, column).
ROOM_KEYS = {(1, 1): "ABC", (1, 2): "DEF", (2, 0): "GHI", (2, 1): "JKL", (2, 2): "MNO", (3, 0): "PQRS",
             (3, 1): "TUV", (3, 2): "WXYZ"}


def _all(*fns: Callable[[], Any]) -> list[Any]:
    with concurrent.futures.ThreadPoolExecutor(len(fns)) as ex:
        return [f.result() for f in [ex.submit(fn) for fn in fns]]


def room_view(g: Game) -> dict[str, Any]:
    return ppom.read_room(g.c, ppom.find_block(g.c))


def until_view(g: Game, pred: Callable[[dict[str, Any]], Any], what: str, timeout: float = 30) -> dict[str, Any]:
    try:
        return _wait(lambda: (lambda v: v if pred(v) else None)(room_view(g)), timeout, what, interval=0.2)
    except AssertionError:
        raise AssertionError(f"{g.name}: {what}: {room_view(g)} rooms {g.c.call('rooms_status')}")


def lock_of(g: Game) -> dict[str, Any]:
    return ppom.read_local(g.c, ppom.find_block(g.c))["lock"]


def to_with_friends(g: Game) -> None:
    g.steps("tap A", "wait 90")
    assert (g.debug_scratch()[6] >> 16) == 3, "the WITH FRIENDS labels were not drawn"


def create_room(g: Game) -> str:
    """WITH FRIENDS > Create Room (the first button, left of Direct 1v1)."""
    to_with_friends(g)
    g.steps("tap DLEFT 4", "wait 30")
    g.shot("01-with-friends-create-room")
    g.steps("tap A", "wait 400", f"until {CSS} 600")
    v = until_view(g, lambda v: v["flags"] & ppom.RF_IN, "the new room")
    assert v["host"] == v["local_port"] == 0 and v["flags"] & ppom.RF_PUBLIC
    g.steps("wait 60")
    g.shot("02-room-created")
    return v["code"]


def to_join_room(g: Game) -> None:
    """WITH FRIENDS > Join Room (the bottom button)."""
    to_with_friends(g)
    g.steps("tap DDOWN 4", "wait 30")
    g.shot("01-with-friends-join-room")
    g.steps("tap A", "wait 400", f"until {CSS} 600")


def back_to_join_room(g: Game) -> None:
    """Out of the room and onto Join Room's CSS: hold B (ROOM_LEAVE; WITH FRIENDS, on Create
    Room), then Join Room below it. A room has no hold Z to leave (P+ picks AltZ characters with
    Z held; the user's, 2026-10-12)."""
    g.steps("hold B 120", "until muMenuMain 600", "wait 90", "tap DDOWN 4", "wait 30", "tap A", "wait 400",
            f"until {CSS} 600")
    assert menu_state(g) == 0x12, hex(menu_state(g))   # 0x10 | ROOM_ENTRY_JOIN


def pick(g: Game, right: int = 0) -> None:
    """A character: the hand from the name plate up to the grid's second row (Fox), then `right`
    portraits to the right."""
    g.steps("stick up 30", "wait 5")
    if right:
        g.steps(f"stick right {6 * right}", "wait 5")
    g.steps("tap A 8", "wait 30")


def type_room_code(g: Game, code: str) -> None:
    """START opens the keypad in room-code mode; the code from its letter keys; START joins."""
    for _ in range(6):
        g.steps("tap START 8", "wait 40")
        s = g.debug_scratch()
        if s[4] == 1 and s[5] == 8:
            break
        g.steps("wait 40")
    else:
        raise AssertionError(f"the keypad did not open ({g.debug_scratch()})")
    steps = []
    move = lambda d: steps.extend([f"tap {d} 8", "wait 6"])  # noqa: E731
    for _ in range(6):
        move("DUP")
    move("DDOWN")
    move("DLEFT")
    move("DLEFT")
    pos, last = (1, 0), None
    for ch in code:
        key = next(k for k, v in ROOM_KEYS.items() if ch in v)
        if key == last:
            move("DRIGHT" if pos[1] < 2 else "DLEFT")
            move("DLEFT" if pos[1] < 2 else "DRIGHT")
        r, c = pos
        while r < key[0]:
            move("DDOWN"); r += 1
        while r > key[0]:
            move("DUP"); r -= 1
        while c < key[1]:
            move("DRIGHT"); c += 1
        while c > key[1]:
            move("DLEFT"); c -= 1
        pos = (r, c)
        steps.extend(["tap A 8", "wait 10"] * (ROOM_KEYS[key].index(ch) + 1))
        last = key
    g.steps(*steps)
    g.shot("03-room-code-typed")
    g.steps("tap START 8", "wait 30")


def room_history(backend: OnlineBackend, gs: list[Game], users: list[Any], ports: tuple | list,
                 mode: str) -> dict[str, Any]:
    """The room's game in every player's match history (docs/rooms-protocol.md §3): each game
    reported it once (POST /v1/ranked/report-game, nothing failed or pending), and every player's
    Rooms history has it with the room's mode, each player's slot and the places the reports
    agree on. Returns the history entry (players in slot order)."""
    _wait(lambda: all((lambda r: r["reports_sent"] == 1 and r["pending_jobs"] == 0)(g.c.online_status()["ranked"])
                      for g in gs), 60, "every game's report sent")
    for g in gs:
        r = g.c.online_status()["ranked"]
        assert r["room"] and r["reports_failed"] == 0 and r["last_status"] == "ASSIGNED", (g.name, r)
    pages = [backend._http("GET", "/v1/me/matches?mode=rooms", token=u.session_token) for u in users]
    assert all(len(pg["matches"]) == 1 for pg in pages), pages
    m = pages[0]["matches"][0]
    assert all(pg["matches"][0]["matchId"] == m["matchId"] for pg in pages), pages
    assert m["mode"] == "room" and not m["ranked"] and m["room"]["mode"] == mode, m
    assert [p["uid"] for p in m["players"]] == [u.uid for u in users], m
    assert [p["port"] for p in m["players"]] == [p + 1 for p in ports], m
    assert all(p["place"] is not None for p in m["players"]), m
    assert not backend._http("GET", "/v1/me/matches?mode=unranked", token=users[0].session_token)["matches"]
    print(f"history: {m['room']}, places {[p['place'] for p in m['players']]}, teams {[p['team'] for p in m['players']]}")
    return m


def test_room_two_players_through_the_game(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                           gpu_backend: str) -> None:
    test = "two-players"
    out = ART / test
    ua = backend.create_user("rhost", "RHST")
    ub = backend.create_user("rjoin", "RJIN")
    a = _boot(dolphin, "room-a", backend, ua, gpu_backend, test, "gameplay", artifacts=ART)
    b = _boot(dolphin, "room-b", backend, ub, gpu_backend, test, "gameplay", artifacts=ART)
    _all(a.to_main_menu, b.to_main_menu)
    _all(a.to_online_page, b.to_online_page)

    # A creates the room; B joins it by its code.
    code = create_room(a)
    assert len(code) == 4 and set(code) <= set("BCDFGHJKLMNPQRSTVWXZ"), code
    to_join_room(b)
    pick(a)
    pick(b, right=2)
    for g in (a, b):   # short games (both must have the same: part of the setup)
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)
    b.shot("02-join-room-css")
    print("lock before the code", lock_of(b))
    type_room_code(b, code)
    print("lock after the code", lock_of(b))
    vb = until_view(b, lambda v: v["flags"] & ppom.RF_IN, "B in the room")
    print("lock in the room", lock_of(b))
    assert vb["code"] == code and vb["local_port"] == 1 and vb["host"] == 0
    until_view(a, lambda v: v["slots"][1]["bits"] & ppom.SLOT_TAKEN, "A sees B")
    _all(lambda: a.steps("wait 60"), lambda: b.steps("wait 60"))
    a.shot("03-b-joined")
    b.shot("04-joined")
    assert b.debug_scratch()[4] != 1, "the keypad is still open"
    assert not lock_of(b)["ready"], f"B is locked in before START: {lock_of(b)}"

    # Ready: START on both; the panels show the other's character; the room starts by itself.
    game = room_view(a)["game"]
    a.steps("tap START 8", "wait 40")
    until_view(b, lambda v: v["slots"][0]["bits"] & ppom.SLOT_READY, "B sees A ready")
    b.steps("wait 30")
    b.shot("05-host-ready")
    a.shot("05-ready")
    b.steps("tap START 8", "wait 10")
    rep = online_set.play_game([a, b], game)
    assert rep["checksums"]["mismatches"] == 0, rep

    # Back on the room's CSS: still in the room, ready cleared, the next game.
    _wait(lambda: a.scene() == CSS and b.scene() == CSS, 180, "both back on the room's CSS")
    for g in (a, b):
        v = until_view(g, lambda v: v["flags"] & ppom.RF_IN and v["status"] == 0 and v["game"] == game + 1,
                       "the room waiting for its next game", timeout=60)
        assert all(not (s["bits"] & ppom.SLOT_READY) for s in v["slots"][:2]), v
        g.steps("wait 60")
        g.shot("06-back-in-the-room")
    # The loser picks the stage (rooms.md #14): their line says so.
    v = room_view(a)
    pickers = [i for i, s in enumerate(v["slots"]) if s["picks_stage"]]
    assert len(pickers) == 1, v

    # The room's second game (staging, 2026-10-10: the loser picked a stage and was sent back to
    # the stage select over and over): the winner locks in, the loser's START opens the stage
    # select (in game 2 first left with B: unlocked, START opens it again), the pick brings them
    # back locked in with it, and that stage is played.
    loser = a if pickers[0] == 0 else b
    winner = b if loser is a else a
    winner.steps("tap START 8", "wait 30")
    _wait(lambda: lock_of(winner)["ready"] and lock_of(winner)["game"] == game + 1, 30, "the winner locked in")
    loser.steps("tap START 8", "wait 30")
    _wait(lambda: loser.scene() == "scSelStage", 60, "the loser on the stage select")
    loser.steps("wait 40")
    loser.shot("06a-stage-select")
    winner.shot("06a-other-picks-the-stage")   # the line: "P<n> choosing stage..."
    # The room has started (everyone ready): it can no longer be unreadied, so B does not leave
    # the stage select (it once left it unlocked, and the room never took START again).
    loser.steps("tap B 8", "wait 60")
    assert loser.scene() == "scSelStage", ("B left the room's stage select", loser.scene())
    stage = online_set.STAGE_PICK
    B.sss_pick_stage(loser.c, B.STAGE_KIND[stage], 0)
    # Back on the CSS locked in with the pick, and the match starts: not the stage select again.
    seen = []

    def started() -> bool:
        seen.append(loser.scene())
        return online_set.gstatus(loser.c)["phase"] in ("running", "error", "ended")
    try:
        _wait(started, 90, "game 2 to start after the pick")
    except AssertionError:
        raise AssertionError(f"no game 2 after the pick; the loser's scenes: {sorted(set(seen))}, "
                             f"lock {lock_of(loser)}, scratch {loser.debug_scratch()}")
    after = seen[seen.index(CSS):] if CSS in seen else []
    assert "scSelStage" not in after, ("the stage select opened again after the pick", seen)
    rep = online_set.play_game([a, b], game + 1)
    assert rep["checksums"]["mismatches"] == 0, rep
    assert rep["stage"] == B.STAGE_KIND[stage], ("the loser's pick was not played", rep)
    _wait(lambda: a.scene() == CSS and b.scene() == CSS, 180, "both back on the room's CSS after game 2")
    for g in (a, b):
        until_view(g, lambda v: v["flags"] & ppom.RF_IN and v["status"] == 0 and v["game"] == game + 2,
                   "the room waiting for its third game", timeout=60)
        g.steps("wait 60")
        g.shot("06b-back-after-game-2")

    # B holds Z: stays in the room (P+'s AltZ pick); holds B: leaves it, A sees the slot empty again.
    b.steps("hold Z 90", "wait 30")
    assert room_view(b)["flags"] & ppom.RF_IN, "hold Z left the room"
    b.steps("hold B 120", "until muMenuMain 600", "wait 30")
    until_view(b, lambda v: not v["flags"] & ppom.RF_IN, "B out of the room")
    until_view(a, lambda v: v["slots"][1]["bits"] == ppom.SLOT_OPEN, "A sees B gone")
    a.steps("wait 40")
    a.shot("07-b-left")
    b.shot("07-left")
    # A holds B: back to WITH FRIENDS (the room left).
    a.steps("hold B 120", "until muMenuMain 600", "wait 90")
    a.shot("08-back-on-with-friends")
    _wait(lambda: not room_view(a)["flags"] & ppom.RF_IN, 20, "A out of the room")
    # Offline Versus then has every port off, as before the room (its panels are the records of four
    # players, test_offline_css_after_room.py): each record's state 3, nobody.
    for g in (a, b):
        g.steps("tap B", "wait 60", "tap B", "wait 60", "tap DUP 4", "wait 60", "tap A", "wait 60", "tap A",
                f"until {CSS} 1200", "wait 60")
        g.shot("09-offline-versus")
        sel = _u32(g, _u32(g, 0x805A00E0) + 0x10)
        states = [g.c.read_mem(sel + 0xB8 + 0x5C * i + 1, 1)[0] for i in range(4)]
        assert states == [3] * 4, (g.name, states)


@pytest.mark.mods_only
@pytest.mark.slow
def test_room_loser_picks_stage_keeps_zero_suit_samus(backend: OnlineBackend,
                                                      dolphin: Callable[..., DolphinInstance],
                                                      gpu_backend: str) -> None:
    """Bug report #789: on vBrawl, in a room where the loser picks the stage, Zero Suit Samus (Samus
    with shield held on START) played as Samus whenever her player was the one to pick. The pick
    locked in again from the panel, with no shield held any more. Now the lock-in START made stays,
    with the stage: A loses game 1 and plays game 2 as ZSS on the stage A picked."""
    from test_online_css import HOLD_L_START, _brawl_forms_game
    _brawl_forms_game()
    samus, zss = B.CSS_ID["samus"], 0x04   # (ZSS: CSS id and character kind alike on vBrawl)
    test = "loser-picks-zss"
    ua = backend.create_user("zhost", "ZHST")
    ub = backend.create_user("zjoin", "ZJIN")
    a = _boot(dolphin, "zss-a", backend, ua, gpu_backend, test, "gameplay", artifacts=ART)
    b = _boot(dolphin, "zss-b", backend, ub, gpu_backend, test, "gameplay", artifacts=ART)
    _all(a.to_main_menu, b.to_main_menu)
    _all(a.to_online_page, b.to_online_page)
    code = create_room(a)
    to_join_room(b)
    B.css_pick_character(a.c, 0, samus)
    pick(b, right=2)
    for g in (a, b):
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)
    type_room_code(b, code)
    until_view(b, lambda v: v["flags"] & ppom.RF_IN, "B in the room")
    until_view(a, lambda v: v["slots"][1]["bits"] & ppom.SLOT_TAKEN, "A sees B")
    _all(lambda: a.steps("wait 60"), lambda: b.steps("wait 60"))

    # Game 1: A as ZSS (shield held on START) loses.
    game = room_view(a)["game"]
    a.c.pad_script(0, HOLD_L_START)
    _wait(lambda: lock_of(a)["ready"], 30, "A locked in")
    assert (lock_of(a)["css"], lock_of(a)["char_kind"]) == (zss, zss), lock_of(a)
    b.steps("tap START 8", "wait 10")
    rep = online_set.play_game([a, b], game, winner=b)
    assert rep["checksums"]["mismatches"] == 0, rep
    _wait(lambda: a.scene() == CSS and b.scene() == CSS, 180, "both back on the room's CSS")
    for g in (a, b):
        until_view(g, lambda v: v["flags"] & ppom.RF_IN and v["status"] == 0 and v["game"] == game + 1,
                   "the room waiting for its next game", timeout=60)
        g.steps("wait 60")
    v = room_view(a)
    assert [i for i, s in enumerate(v["slots"]) if s["picks_stage"]] == [0], v

    # Game 2: B readies; A, the loser, holds shield on START again (ZSS), picks the stage.
    b.steps("tap START 8", "wait 30")
    _wait(lambda: lock_of(b)["ready"] and lock_of(b)["game"] == game + 1, 30, "B locked in")
    a.c.pad_script(0, HOLD_L_START)
    _wait(lambda: lock_of(a)["ready"] and lock_of(a)["stage_pick"] == 0xFFFE, 30, "A locked in to pick")
    assert (lock_of(a)["css"], lock_of(a)["char_kind"]) == (zss, zss), lock_of(a)
    _wait(lambda: a.scene() == "scSelStage", 60, "A on the stage select")
    a.steps("wait 40")
    a.shot("01-stage-select")
    stage = online_set.STAGE_PICK
    B.sss_pick_stage(a.c, B.STAGE_KIND[stage], 0)
    _wait(lambda: lock_of(a)["stage_pick"] == B.STAGE_KIND[stage], 60, "A locked in with the pick")
    assert (lock_of(a)["css"], lock_of(a)["char_kind"]) == (zss, zss), ("the pick changed A's character",
                                                                        lock_of(a))
    rep = online_set.play_game([a, b], game + 1)
    assert rep["checksums"]["mismatches"] == 0, rep
    assert rep["stage"] == B.STAGE_KIND[stage], rep
    a.shot("02-game-2")
    setup = B.read_match_setup(a.c.read_mem)
    assert setup is not None and setup.players[0].character == zss, setup


def test_room_panel_shows_random(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                 gpu_backend: str) -> None:
    """A player ready on Random (the user's, 2026-10-16): the character is drawn at lock-in and
    that player sees only RANDOM until the match, so the other panels show RANDOM too, not the
    character drawn. A's lock-in keeps the coin's id (0x29) with the drawn character; B's SESSION
    has A's slot ready with COSTUME_RANDOM and B's panel for A shows RANDOM. The game is then
    played with the drawn character."""
    test = "panel-random"
    ua = backend.create_user("rrnda", "RRNA")
    ub = backend.create_user("rrndb", "RRNB")
    a = _boot(dolphin, "rnd-a", backend, ua, gpu_backend, test, "gameplay", artifacts=ART)
    b = _boot(dolphin, "rnd-b", backend, ub, gpu_backend, test, "gameplay", artifacts=ART)
    _all(a.to_main_menu, b.to_main_menu)
    _all(a.to_online_page, b.to_online_page)
    code = create_room(a)
    to_join_room(b)
    B.css_pick_character(a.c, 0, B.CSS_RANDOM)
    a.steps("wait 30")
    pick(b, right=2)
    for g in (a, b):
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)
    type_room_code(b, code)
    until_view(b, lambda v: v["flags"] & ppom.RF_IN, "B in the room")
    until_view(a, lambda v: v["slots"][1]["bits"] & ppom.SLOT_TAKEN, "A sees B")

    game = room_view(a)["game"]
    a.steps("tap START 8", "wait 40")
    lock = lock_of(a)
    assert lock["ready"] and lock["css"] == B.CSS_RANDOM and lock["char_kind"] != 0xFF, lock
    v = until_view(b, lambda v: v["slots"][0]["bits"] & ppom.SLOT_READY and v["slots"][0]["char"] != 0xFF,
                   "B sees A ready")
    assert v["slots"][0]["costume"] & 0x20, ("no COSTUME_RANDOM", v["slots"][0])
    b.steps("wait 30")
    shown = []
    for k in range(1, 4):
        area = B.read_css_area(b.c.read_mem, k)
        if area:
            shown.append(b.c.read_u32(area.area + 0x1B8))
    assert B.CSS_RANDOM in shown, ("B's panel for A does not show RANDOM", [hex(x) for x in shown], lock)
    b.shot("01-a-ready-on-random")
    b.steps("tap START 8", "wait 10")
    rep = online_set.play_game([a, b], game)
    assert rep["checksums"]["mismatches"] == 0, rep
    assert f"port=0, character={lock['char_kind']}," in rep["setup"], (lock, rep["setup"])


@pytest.mark.slow
def test_room_panel_shows_a_filtered_draw(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                          gpu_backend: str) -> None:
    """A player ready on Random with a random filter (random_filter.cpp) is ready as the character
    drawn, for both players: a filter of one character would be a pick only its player knows. A's
    pool is Fox: B's panel for A and A's own panel show Fox while A is ready, and Random again when
    the ready is taken back. The game is played with Fox, and A's coin is on Random after it."""
    test = "panel-filtered"
    ua = backend.create_user("rflta", "RFLA")
    ub = backend.create_user("rfltb", "RFLB")
    a = _boot(dolphin, "flt-a", backend, ua, gpu_backend, test, "gameplay", artifacts=ART)
    b = _boot(dolphin, "flt-b", backend, ub, gpu_backend, test, "gameplay", artifacts=ART)
    _all(a.to_main_menu, b.to_main_menu)
    _all(a.to_online_page, b.to_online_page)
    code = create_room(a)
    to_join_room(b)
    fox = B.CSS_ID["fox"]
    B.css_pick_character(a.c, 0, fox)
    B.tap(a.c, 0, ["B"], hold=2, release=8)
    flags = room_view(a)["flags"]
    B.tap(a.c, 0, ["L"], hold=3, release=10)
    a.steps("wait 60")
    assert room_view(a)["flags"] == flags, "the host's L on a tile switched the room"
    B.css_pick_character(a.c, 0, B.CSS_RANDOM)
    a.steps("wait 30")
    a.shot("00-a-on-random")
    pick(b, right=2)
    for g in (a, b):
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)
    type_room_code(b, code)
    until_view(b, lambda v: v["flags"] & ppom.RF_IN, "B in the room")
    until_view(a, lambda v: v["slots"][1]["bits"] & ppom.SLOT_TAKEN, "A sees B")

    def panels(g: Game) -> list[int]:
        areas = [B.read_css_area(g.c.read_mem, k) for k in range(1, 4)]
        return [g.c.read_u32(x.area + 0x1B8) for x in areas if x]

    game = room_view(a)["game"]
    a.steps("tap START 8", "wait 40")
    lock = lock_of(a)
    assert lock["ready"] and lock["css"] == fox, lock
    until_view(b, lambda v: v["slots"][0]["bits"] & ppom.SLOT_READY, "B sees A ready")
    b.steps("wait 30")
    assert fox in panels(b), ("B's panel for A does not show Fox", panels(b))
    own = B.read_css_area(a.c.read_mem, 0)
    assert own and own.character == fox, own
    a.shot("01-a-ready-own")
    b.shot("01-a-ready")
    a.steps("tap B 4", "wait 60")
    assert not lock_of(a)["ready"], lock_of(a)
    until_view(b, lambda v: not v["slots"][0]["bits"] & ppom.SLOT_READY, "B sees A choosing")
    a.shot("02-a-back-own")
    own = B.read_css_area(a.c.read_mem, 0)
    assert own and own.character == B.CSS_RANDOM and own.placed, own
    b.steps("wait 30")
    b.shot("02-a-back")
    a.steps("tap START 8", "wait 40")
    assert lock_of(a)["css"] == fox, lock_of(a)
    b.steps("tap START 8", "wait 10")
    rep = online_set.play_game([a, b], game)
    assert rep["checksums"]["mismatches"] == 0, rep["checksums"]
    _wait(lambda: a.scene() == "scSelctCharacter", 60, "A back on the CSS")
    a.steps("wait 90")
    own = B.read_css_area(a.c.read_mem, 0)
    assert own and own.character == B.CSS_RANDOM, own


def test_room_names_follow_the_slots_after_the_host_left(backend: OnlineBackend,
                                                         dolphin: Callable[..., DolphinInstance],
                                                         gpu_backend: str) -> None:
    """Staging, 2026-10-10: the host left their own room, the other player became host, the old
    host joined again (slot 1), and in the next game each had the other's name under their
    damage. A room's game is played on ports = slots with the room host as the decider, and
    GameBridge put a 2-player match's names decider first (Direct's order, where the decider is
    P1). Here: SESSION's name for each port is that slot's player, on both machines, in the
    match."""
    test = "names-after-host-left"
    ua = backend.create_user("rnamea", "RNMA")
    ub = backend.create_user("rnameb", "RNMB")
    a = _boot(dolphin, "room-names-a", backend, ua, gpu_backend, test, "gameplay", artifacts=ART)
    b = _boot(dolphin, "room-names-b", backend, ub, gpu_backend, test, "gameplay", artifacts=ART)
    _all(a.to_main_menu, b.to_main_menu)
    _all(a.to_online_page, b.to_online_page)
    code = create_room(a)
    to_join_room(b)
    pick(a)
    pick(b, right=2)
    for g in (a, b):
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)
    type_room_code(b, code)
    until_view(b, lambda v: v["flags"] & ppom.RF_IN and v["local_port"] == 1, "B in slot 2")

    # A (the host) leaves: on Join Room's CSS; B is the host now.
    back_to_join_room(a)
    until_view(a, lambda v: not v["flags"] & ppom.RF_IN, "A out of the room")
    until_view(b, lambda v: v["host"] == 1 and not v["slots"][0]["bits"] & ppom.SLOT_TAKEN, "B the host")
    pick(a)
    # A joins again by the code: slot 1, B still the host.
    type_room_code(a, code)
    va = until_view(a, lambda v: v["flags"] & ppom.RF_IN, "A in the room again")
    assert va["local_port"] == 0 and va["host"] == 1, va
    _all(lambda: a.steps("wait 60"), lambda: b.steps("wait 60"))
    a.shot("03-back-in-slot-1")

    game = room_view(a)["game"]
    a.steps("tap START 8", "wait 40")
    until_view(b, lambda v: v["slots"][0]["bits"] & ppom.SLOT_READY, "B sees A ready")
    b.steps("tap START 8", "wait 10")
    _wait(lambda: all(online_set.gstatus(g.c)["phase"] in ("running", "error", "ended") for g in (a, b)), 240,
          "both sessions running")
    st = [online_set.gstatus(g.c) for g in (a, b)]
    assert [s["local_slot"] for s in st] == [0, 1], st
    want = [ua.display_name, ub.display_name]
    for g in (a, b):
        names = [p["name"] for p in ppom.read_session(g.c, ppom.find_block(g.c))["players"][:2]]
        assert names == want, (g.name, "names by port", names, want)
    rep = online_set.play_game([a, b], game)
    assert rep["checksums"]["mismatches"] == 0, rep


def test_room_two_players_with_a_gap(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                     gpu_backend: str) -> None:
    """Staging, 2026-10-10: the host closed slot 2 and opened slot 3, a player joined (slot 3),
    and the room's game ended at once on both ("the match's players differ from the session's:
    fewer than two players"): GameBridge wrote SESSION `numPlayers` as the number of players (2)
    where the game reads the highest port + 1 (3), so the game built its match from P1 and P2
    only. Here: slot 3 joined through the game's screens, both ready, the match runs under the
    gameplay session with P1 and P3 and both reach game set with the same checksums."""
    test = "two-players-gap"
    ua = backend.create_user("rgaph", "RGPH")
    ub = backend.create_user("rgapj", "RGPJ")
    a = _boot(dolphin, "room-gap-a", backend, ua, gpu_backend, test, "gameplay", artifacts=ART)
    b = _boot(dolphin, "room-gap-b", backend, ub, gpu_backend, test, "gameplay", artifacts=ART)
    _all(a.to_main_menu, b.to_main_menu)
    _all(a.to_online_page, b.to_online_page)
    code = create_room(a)
    # The host's slot controls (as the hand's A on a panel sends them): slot 3 open, then slot 2
    # closed (at least 2 slots stay open).
    a.c.call("rooms_request", op="slot", slot=3, open=True)
    until_view(a, lambda v: v["slots"][2]["bits"] == ppom.SLOT_OPEN, "slot 3 open")
    a.c.call("rooms_request", op="slot", slot=2, open=False)
    until_view(a, lambda v: v["slots"][1]["bits"] == 0 and v["slots"][2]["bits"] == ppom.SLOT_OPEN,
               "slot 2 closed, slot 3 open")
    to_join_room(b)
    pick(a)
    pick(b, right=2)
    for g in (a, b):
        B.write_rules(g.c, stocks=1, minutes=1, items_off=True)
        ppom.allow_test_rules(g.c)
    type_room_code(b, code)
    vb = until_view(b, lambda v: v["flags"] & ppom.RF_IN, "B in the room")
    assert vb["local_port"] == 2 and vb["host"] == 0, vb
    until_view(a, lambda v: v["slots"][2]["bits"] & ppom.SLOT_TAKEN, "A sees B in slot 3")
    _all(lambda: a.steps("wait 60"), lambda: b.steps("wait 60"))
    a.shot("03-b-in-slot-3")
    b.shot("03-in-slot-3")
    game = room_view(a)["game"]
    a.steps("tap START 8", "wait 40")
    until_view(b, lambda v: v["slots"][0]["bits"] & ppom.SLOT_READY, "B sees A ready")
    b.steps("tap START 8", "wait 10")
    _wait(lambda: all(online_set.gstatus(g.c)["phase"] in ("running", "error", "ended") for g in (a, b)), 240,
          "both sessions running")
    st = [online_set.gstatus(g.c) for g in (a, b)]
    assert all(s["phase"] == "running" for s in st), [(s["phase"], s.get("error")) for s in st]
    assert [s["match_ports"] for s in st] == [0b101, 0b101], st
    for g in (a, b):
        assert ppom.read_session(g.c, ppom.find_block(g.c))["num_players"] == 3
        g.shot("04-match")
    # B (P3) walks off the stage (1 stock): game set.
    from ppharness import flows as F
    with contextlib.suppress(Exception):
        F.fight([F.Seat(b.c, 2, 0, "J")], 60 * 60 * 2, mode="selfdestruct",
                stop=lambda: online_set.gstatus(b.c)["phase"] != "running")
    _wait(lambda: all(online_set.gstatus(g.c)["phase"] != "running" for g in (a, b)), 240, "the game to end")
    st = [online_set.gstatus(g.c) for g in (a, b)]
    assert [s["end_reason"] for s in st] == ["game set", "game set"], st
    limit = min(s["current_frame"] for s in st) - 16
    cks = [{r[0]: r[1] for r in g.c.call("gprb_checksums", since=0)["rows"] if r[0] <= limit} for g in (a, b)]
    common = set(cks[0]) & set(cks[1])
    assert len(common) > 30 and all(cks[0][f] == cks[1][f] for f in common), len(common)
    _wait(lambda: a.scene() == CSS and b.scene() == CSS, 180, "both back on the room's CSS")
    for g in (a, b):
        until_view(g, lambda v: v["flags"] & ppom.RF_IN and v["status"] == 0 and v["game"] == game + 1,
                   "the room waiting for its next game", timeout=60)


# The CSS hand (test_rooms_ui.py): muSelCharHand +0x90 x, +0x94 y; the panels' centres.
HAND_X, HAND_Y = 0x90, 0x94
PANEL_X = [-22.0, -7.0, 8.0, 23.0]


def _u32(g: Game, a: int) -> int:
    return int.from_bytes(g.c.read_mem(a, 4), "big")


def css_area(g: Game, timeout: float = 10.0) -> int:
    """The local player's area (muSelCharPlayerArea): +0x1A8 the hand, +0x1BC the costume. A CSS
    still being built after a game has no area yet (a null pointer on the way, seen with a recomp,
    whose scene loads take longer): waited for, up to `timeout`."""
    def ptr(p: int) -> bool:
        return 0x80000000 <= p < 0x81800000 or 0x90000000 <= p < 0x94000000

    deadline = time.monotonic() + timeout
    while True:
        scene = _u32(g, _u32(g, 0x805A0060) + 4)
        task = _u32(g, scene + 0x400) if ptr(scene) else 0
        area = _u32(g, task + 0x44) if ptr(task) else 0
        if ptr(area) and ptr(_u32(g, area + 0x1A8)):
            return area
        if time.monotonic() > deadline:
            raise AssertionError(f"{g.name}: no CSS player area (scene {scene:#x}, task {task:#x}, area {area:#x})")
        time.sleep(0.1)


def hand(g: Game) -> tuple[float, float]:
    import struct
    h = _u32(g, css_area(g) + 0x1A8)
    return struct.unpack(">ff", g.c.read_mem(h + HAND_X, 8))


def hand_to(g: Game, x: float, y: float, tol: float = 1.2) -> None:
    """Closed loop: the stick toward (x, y) until the hand is there."""
    from ppharness.client import PadInput
    # The scene is the CSS a little before its task is made (longer on a loaded PC, and on a mod
    # with more characters): wait for the local player's area.
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        try:
            if css_area(g):
                break
        except ValueError:
            pass
        time.sleep(0.25)
    for _ in range(80):
        hx, hy = hand(g)
        dx, dy = x - hx, y - hy
        if abs(dx) <= tol and abs(dy) <= tol:
            return

        def axis(d: float) -> int:
            if abs(d) <= tol:
                return 128
            v = max(45, min(127, int(abs(d) * 15)))
            return 128 + (v if d > 0 else -v)
        g.c.pad_script(0, [PadInput(main=(axis(dx), axis(dy)), hold=3), PadInput(hold=2)])
        g.steps("wait 5")
    raise AssertionError(f"{g.name}: the hand did not reach {(x, y)}: {hand(g)}")


def status_line(g: Game) -> str:
    return g.c.call("rooms_status")["text"]


def sel_teams(g: Game) -> int:
    """gmSelCharData+0x33 ([[0x805A00E0]+0x10]): P+'s team battle kind, which its Teams.asm reads in
    Fighter::start: 2 the rainbow team battle, whose fighters get their team's glow."""
    return g.c.read_mem(_u32(g, _u32(g, 0x805A00E0) + 0x10) + 0x33, 1)[0]


def rainbow_kind(g: Game) -> int:
    """sel_teams in a room's team battle: 2, or Brawl's own 1 on a build without P+'s team battle
    kinds (the plugin's Build::teamKinds: no branch at P+'s hook in sqVsMelee::setupMelee), as
    vBrawl and Brawl Minus."""
    return 2 if _u32(g, 0x806DCEF8) >> 26 == 18 else 1


def costume_colour(g: Game, css: int, costume: int) -> int:
    """A costume's colour in P+'s CSS slot table (0x80585B00 + css * 0x10, +8: 2-byte entries, the
    first byte the colour; online_match.cpp costumeList)."""
    return g.c.read_mem(_u32(g, 0x80585B08 + css * 0x10) + 2 * costume, 1)[0]


def team_colour(g: Game, team: int) -> int:
    """The costume colour of team 0-2 (0x805A21F0 + team: red, blue, green)."""
    return g.c.read_mem(0x805A21F0 + team, 1)[0]


def test_room_three_players_teams(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                  gpu_backend: str) -> None:
    """Three games: the host opens slot 3 with the hand and A, R turns Teams on, picks a costume
    with X (its team stays), two players join by code, one with a costume picked before joining,
    the other picking one in the room with X (bug #22); everyone on red (A on their own panels:
    P+'s rainbow TEAM BATTLE) is refused ("Pick different teams", no start although all
    are ready); one player to blue and the room starts a 2-against-1 team battle under the
    gameplay session on all three, everyone in the costume they locked in (not the team's); blue
    walks off, and everyone is back on the room's CSS."""
    test = "three-players"
    users = [backend.create_user(n, n[:4].upper()) for n in ("rkira", "rlars", "rmona")]
    a, b, c = gs = [_boot(dolphin, f"room3-{x}", backend, u, gpu_backend, test, "gameplay", artifacts=ART)
                    for x, u in zip("abc", users)]
    _all(*[g.to_main_menu for g in gs])
    _all(*[g.to_online_page for g in gs])

    code = create_room(a)
    pick(a)
    # Slot 3 (port 2): the hand over the third panel, A. R twice: TEAMS, then rainbow TEAMS
    # (Sarah's board, 2026-12-01: the teams' costumes first).
    hand_to(a, PANEL_X[2], -10.0)
    a.steps("tap A 8", "wait 30")
    until_view(a, lambda v: v["slots"][2]["bits"] & ppom.SLOT_OPEN, "slot 3 open")
    a.steps("tap R 8", "wait 30")
    until_view(a, lambda v: v["flags"] & ppom.RF_TEAMS and v["flags"] & ppom.RF_TEAM_COLORS, "TEAMS")
    a.steps("tap R 8", "wait 30")
    v = until_view(a, lambda v: v["flags"] & ppom.RF_TEAMS and not v["flags"] & ppom.RF_TEAM_COLORS,
                   "rainbow TEAMS")
    # Any costume on any team (the user's, 2026-10-12): X twice, the costume after next; the team
    # stays (P+'s rainbow TEAM BATTLE, the user's, 2026-10-15: X / Y the costume, A the team).
    costume0 = _u32(a, css_area(a) + 0x1BC)
    a.steps("tap X 8", "wait 20", "tap X 8", "wait 20")
    my_costume = _u32(a, css_area(a) + 0x1BC)
    assert my_costume not in (costume0, 0), (costume0, my_costume)
    assert room_view(a)["slots"][0]["team"] == 0, room_view(a)
    hand_to(a, -23.0, 10.5)   # back on Fox
    a.steps("wait 30")
    a.shot("03-slot-3-open-teams-on")

    _all(lambda: to_join_room(b), lambda: to_join_room(c))
    pick(b, right=2)
    pick(c, right=4)
    # B picks a costume before joining (outside a room its panel is P1's).
    hand_to(b, PANEL_X[0], -10.0)
    b.steps("tap A 8", "wait 20", "tap A 8", "wait 20")
    costume_b = _u32(b, css_area(b) + 0x1BC)
    assert costume_b != 0, costume_b
    for g in gs:
        B.write_rules(g.c, stocks=1, minutes=1, items_off=True)
        ppom.allow_test_rules(g.c)
    type_room_code(b, code)
    until_view(b, lambda v: v["flags"] & ppom.RF_IN, "B in the room")
    type_room_code(c, code)
    vc = until_view(c, lambda v: v["flags"] & ppom.RF_IN, "C in the room")
    assert vc["local_port"] == 2 and vc["mode"] == 2, vc
    # C picks a costume in the room, Teams on, with its panel at P3 (bug #22: P+'s AsyncRSP drew
    # a joiner's panel in the team's costume, or another player's character, and kept it).
    hand_to(c, PANEL_X[2], -10.0)
    c.steps("tap X 8", "wait 20", "tap X 8", "wait 20")
    costume_c = _u32(c, css_area(c) + 0x1BC)
    assert costume_c != 0, costume_c
    c.shot("03-costume-in-the-room")
    v = until_view(a, lambda v: [s["team"] for s in v["slots"][:3]] == [0, 1, 2] and
                   all(s["bits"] & ppom.SLOT_TAKEN for s in v["slots"][:3]), "three players, red blue green")
    for g in gs:
        assert not lock_of(g)["ready"], (g.name, lock_of(g))
        g.steps("wait 40")
        g.shot("04-three-in-the-room")

    # Everyone on red: A on their own panels, B twice (blue -> green -> red), C once (green -> red).
    hand_to(b, PANEL_X[1], -10.0)
    b.steps("tap A 8", "wait 20", "tap A 8", "wait 20")
    c.steps("tap A 8", "wait 20")
    until_view(a, lambda v: [s["team"] for s in v["slots"][:3]] == [0, 0, 0], "everyone red")
    _wait(lambda: all(status_line(g) == "Pick different teams" for g in gs), 20, "Pick different teams")
    game = room_view(a)["game"]
    for g in gs:
        g.steps("tap START 8", "wait 10")
    until_view(a, lambda v: all(s["bits"] & ppom.SLOT_READY for s in v["slots"][:3]), "all ready")
    for g in gs:
        g.steps("wait 40")
        g.shot("05-all-red-refused")
    time.sleep(3)
    v = room_view(a)
    assert v["status"] == 0 and status_line(a) == "Pick different teams", (v, status_line(a))

    # C: B takes the lock back, A on its panel to blue (red -> blue), START: 2 against 1, the
    # room starts.
    c.steps("tap B 8", "wait 20")
    until_view(a, lambda v: not v["slots"][2]["bits"] & ppom.SLOT_READY, "C not ready")
    c.steps("tap A 8", "wait 20")
    until_view(a, lambda v: v["slots"][2]["team"] == 1, "C blue")
    c.steps("wait 20")
    c.shot("06-blue")
    c.steps("tap START 8", "wait 10")
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] in ("running", "error", "ended") for g in gs),
                    240, "the room's game running on all three")
    st = [online_set.gstatus(g.c) for g in gs]
    assert all(s["phase"] == "running" for s in st), [(s["phase"], s.get("error")) for s in st]
    assert [s["local_slot"] for s in st] == [0, 1, 2], st
    for g in gs:
        se = ppom.read_session(g.c, ppom.find_block(g.c))
        assert se["teams"] == ppom.TEAMS_RAINBOW and se["game"] == game, se
        assert [pl["team"] for pl in se["players"][:3]] == [0, 0, 1], se
        # P+'s rainbow team battle: the team glow on every fighter (Teams.asm, Fighter::start).
        assert sel_teams(g) == rainbow_kind(g), (g.name, sel_teams(g))
    setups = [B.read_match_setup(g.c.read_mem) for g in gs]
    assert setups[0] == setups[1] == setups[2], setups
    # Every player in the costume they locked in, not their team's.
    locked = [pl["costume"] for pl in se["players"][:3]]
    assert locked == [my_costume, costume_b, costume_c], (locked, my_costume, costume_b, costume_c)
    assert [p.color_no for p in setups[0].players[:3]] == locked, (setups[0].players, locked)
    time.sleep(8)
    for g in gs:
        g.shot("07-team-battle")

    # Blue (C, port 2) walks off the stage; red wins on stocks. Then everyone is back on the
    # room's CSS.
    from ppharness import flows as F
    with contextlib.suppress(Exception):
        F.fight([F.Seat(c.c, 2, 0, "C")], 60 * 60, mode="selfdestruct", seed="3p",
                stop=lambda: online_set.gstatus(c.c)["phase"] != "running")
    try:
        online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] != "running" for g in gs), 240,
                        "the game to end")
    except TimeoutError:
        for g in gs:
            g.shot("07-timeout")
        raise AssertionError(f"the game did not end: {[online_set.gstatus(g.c) for g in gs]}")
    st = [online_set.gstatus(g.c) for g in gs]
    limit = min(s["current_frame"] for s in st) - online_set.CONFIRM_MARGIN
    cks = [{r[0]: r[1] for r in g.c.call("gprb_checksums", since=0)["rows"] if r[0] <= limit} for g in gs]
    common = sorted(set(cks[0]) & set(cks[1]) & set(cks[2]))
    bad = [f for f in common if not cks[0][f] == cks[1][f] == cks[2][f]]
    print(f"3 players: frames {[s['current_frame'] for s in st]}, end {[s['end_reason'] for s in st]}, "
          f"rollbacks {[s['rollbacks'] for s in st]}, checksums compared {len(common)}, mismatches {len(bad)}")
    assert common and not bad, (len(common), bad[:5])
    _wait(lambda: all(g.scene() == CSS for g in gs), 180, "all back on the room's CSS")
    for g in gs:
        until_view(g, lambda v: v["flags"] & ppom.RF_IN and v["status"] == 0 and v["game"] == game + 1,
                   "the room waiting for its next game", timeout=60)
        g.steps("wait 60")
        g.shot("08-back-in-the-room")
    # The history: red (A, B) first together, blue second.
    m = room_history(backend, gs, users, (0, 1, 2), "teams")
    assert [(p["team"], p["place"], p["wins"]) for p in m["players"]] == [(0, 1, 1), (0, 1, 1), (1, 2, 0)], m


def test_room_team_colours(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                           gpu_backend: str) -> None:
    """The host's FFA / TEAMS button goes FFA, TEAMS, TEAMS in rainbow letters, RANDOM, RANDOM in
    rainbow letters (Sarah's board, 2026-12-01). In the rainbow team battle two players pick
    costumes of another colour than their team's and one of them readies; the host's next press
    (RANDOM in the teams' costumes) takes the lock-in back, mm deals two against one (A and C, red,
    apart) and every panel goes to a costume of its dealt team's colour; X / Y then go through the
    team colour's shades and keep the team. A 2-against-1 team battle in the teams' costumes:
    SESSION teams 3, gmSelCharData+0x33 1 (no glow), every player's match costume of their team's
    colour; the solo player walks off, 0 checksum mismatches, back in the room mm has dealt again;
    one more press is rainbow RANDOM with the same teams, and one more FFA."""
    test = "team-colours"
    users = [backend.create_user(n, n[:4].upper()) for n in ("tcara", "tcbo", "tccy")]
    a, b, c = gs = [_boot(dolphin, f"roomtc-{x}", backend, u, gpu_backend, test, "gameplay", artifacts=ART)
                    for x, u in zip("abc", users)]
    _all(*[g.to_main_menu for g in gs])
    _all(*[g.to_online_page for g in gs])

    code = create_room(a)
    pick(a)
    hand_to(a, PANEL_X[2], -10.0)
    a.steps("tap A 8", "wait 30")
    until_view(a, lambda v: v["slots"][2]["bits"] & ppom.SLOT_OPEN, "slot 3 open")
    kinds = ppom.RF_TEAMS | ppom.RF_TEAM_COLORS | ppom.RF_RANDOM_TEAMS
    hand_to(a, -23.0, 10.5)   # back on Fox
    # R: TEAMS in the teams' costumes, then R: TEAMS in rainbow letters, P+'s rainbow team battle.
    a.steps("tap R 8", "wait 30")
    until_view(a, lambda v: v["flags"] & kinds == ppom.RF_TEAMS | ppom.RF_TEAM_COLORS, "TEAMS")
    a.steps("wait 30")
    a.shot("01-teams")
    a.steps("tap R 8", "wait 30")
    until_view(a, lambda v: v["flags"] & kinds == ppom.RF_TEAMS, "rainbow TEAMS")
    a.steps("wait 30")
    a.shot("02-rainbow-teams")

    _all(lambda: to_join_room(b), lambda: to_join_room(c))
    pick(b, right=1)
    pick(c, right=4)
    for g in gs:
        assert _u32(g, css_area(g) + 0x1B8) not in (0x28, 0x29), (g.name, hex(_u32(g, css_area(g) + 0x1B8)))
        B.write_rules(g.c, stocks=1, minutes=1, items_off=True)
        ppom.allow_test_rules(g.c)
    type_room_code(b, code)
    until_view(b, lambda v: v["flags"] & ppom.RF_IN, "B in the room")
    type_room_code(c, code)
    until_view(c, lambda v: v["flags"] & ppom.RF_IN, "C in the room")
    until_view(a, lambda v: [s["team"] for s in v["slots"][:3]] == [0, 1, 2] and
               all(s["bits"] & ppom.SLOT_TAKEN for s in v["slots"][:3]), "three players, red blue green")
    # C to red (green -> red): red A and C against blue B.
    hand_to(c, PANEL_X[2], -10.0)
    c.steps("tap A 8", "wait 20")
    until_view(a, lambda v: [s["team"] for s in v["slots"][:3]] == [0, 1, 0], "red, blue, red")

    # B and C pick costumes of another colour than their team's (X until there is one): in the
    # rainbow team battle any costume stays. B readies with its own.
    def off_colour(g: Game, team: int) -> int:
        for _ in range(8):
            area = css_area(g)
            css, cost = _u32(g, area + 0x1B8), _u32(g, area + 0x1BC)
            if costume_colour(g, css, cost) != team_colour(g, team):
                return cost
            g.steps("tap X 8", "wait 20")
        raise AssertionError(f"{g.name}: no costume of another colour than team {team}")
    hand_to(b, PANEL_X[1], -10.0)
    costume_b = off_colour(b, 1)
    costume_c = off_colour(c, 0)
    for g in (b, c):
        g.steps("wait 30")
        g.shot("03-rainbow-costumes")
    b.steps("tap START 8", "wait 20")
    until_view(a, lambda v: v["slots"][1]["bits"] & ppom.SLOT_READY, "B ready")
    assert _u32(b, css_area(b) + 0x1BC) == costume_b and _u32(c, css_area(c) + 0x1BC) == costume_c

    # R again: RANDOM in the teams' costumes. B's lock-in is taken back, mm deals two against one
    # with A and C (red) apart, and every panel is in a costume of its dealt team's colour.
    def teams(v: dict[str, Any]) -> list[int]:
        return [s["team"] for s in v["slots"][:3]]

    def two_against_one(v: dict[str, Any]) -> bool:
        t = teams(v)
        return sorted(t.count(x) for x in set(t)) == [1, 2]

    a.steps("tap R 8", "wait 30")
    until_view(a, lambda v: v["flags"] & kinds == kinds, "RANDOM (colours)")
    v = until_view(a, lambda v: not v["slots"][1]["bits"] & ppom.SLOT_READY and two_against_one(v),
                   "B's lock-in taken back, two against one")
    dealt = teams(v)
    assert dealt[0] != dealt[2], dealt
    print(f"dealt: {dealt}")
    for g, team in zip(gs, dealt):
        def on_team(g: Game = g, team: int = team) -> bool:
            area = css_area(g)
            return costume_colour(g, _u32(g, area + 0x1B8), _u32(g, area + 0x1BC)) == team_colour(g, team)
        _wait(on_team, 10, f"{g.name}: a costume of team {team}'s colour")
        g.steps("wait 30")
        g.shot("04-team-colours")
    # X / Y go through the shades of the team's colour only (the user's, 2026-10-21): B stays on
    # its team, X the next costume of its colour its character has (the same one if it has one),
    # Y back.
    def colours_of(g: Game, css: int) -> list[int]:
        lst, out = _u32(g, 0x80585B08 + css * 0x10), []
        for i in range(0x20):
            c = g.c.read_mem(lst + 2 * i, 1)[0]
            if c == 0x0C:
                break
            out.append(c)
        return out
    css_b = _u32(b, css_area(b) + 0x1B8)
    blues = [i for i, c in enumerate(colours_of(b, css_b)) if c == team_colour(b, dealt[1])]
    start = _u32(b, css_area(b) + 0x1BC)
    assert start in blues, (start, blues)
    after_x = blues[(blues.index(start) + 1) % len(blues)]
    b.steps("tap X 8", "wait 30")
    assert _u32(b, css_area(b) + 0x1BC) == after_x, (_u32(b, css_area(b) + 0x1BC), after_x, blues)
    b.steps("tap Y 8", "wait 30")
    assert _u32(b, css_area(b) + 0x1BC) == start, (_u32(b, css_area(b) + 0x1BC), start, blues)
    time.sleep(1)
    assert room_view(a)["slots"][1]["team"] == dealt[1], room_view(a)
    print(f"B's costumes of team {dealt[1]}'s colour {blues}: X {start} -> {after_x}, Y back")
    b.shot("04b-x-y-shades")
    css = [_u32(g, css_area(g) + 0x1B8) for g in gs]

    game = room_view(a)["game"]
    for g in gs:
        g.steps("tap START 8", "wait 10")
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] in ("running", "error", "ended") for g in gs),
                    240, "the room's game running on all three")
    st = [online_set.gstatus(g.c) for g in gs]
    assert all(s["phase"] == "running" for s in st), [(s["phase"], s.get("error")) for s in st]
    for g in gs:
        se = ppom.read_session(g.c, ppom.find_block(g.c))
        assert se["teams"] == ppom.TEAMS_COLORS and se["game"] == game, se
        assert [pl["team"] for pl in se["players"][:3]] == dealt, se
        assert sel_teams(g) == 1, (g.name, sel_teams(g))   # P+'s plain team battle: no glow
    setups = [B.read_match_setup(g.c.read_mem) for g in gs]
    assert setups[0] == setups[1] == setups[2], setups
    colours = [costume_colour(a, css[i], setups[0].players[i].color_no) for i in range(3)]
    assert colours == [team_colour(a, t) for t in dealt], (colours, setups[0].players)
    time.sleep(8)
    for g in gs:
        g.shot("05-team-colours-battle")

    from ppharness import flows as F
    solo = next(i for i in range(3) if dealt.count(dealt[i]) == 1)
    walker = gs[solo]
    with contextlib.suppress(Exception):
        F.fight([F.Seat(walker.c, solo, 0, "solo")], 60 * 60, mode="selfdestruct", seed="tc",
                stop=lambda: online_set.gstatus(walker.c)["phase"] != "running")
    try:
        online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] != "running" for g in gs), 240,
                        "the game to end")
    except TimeoutError:
        for g in gs:
            g.shot("05-timeout")
        raise AssertionError(f"the game did not end: {[online_set.gstatus(g.c) for g in gs]}")
    st = [online_set.gstatus(g.c) for g in gs]
    limit = min(s["current_frame"] for s in st) - online_set.CONFIRM_MARGIN
    cks = [{r[0]: r[1] for r in g.c.call("gprb_checksums", since=0)["rows"] if r[0] <= limit} for g in gs]
    common = sorted(set(cks[0]) & set(cks[1]) & set(cks[2]))
    bad = [f for f in common if not cks[0][f] == cks[1][f] == cks[2][f]]
    print(f"team colours: frames {[s['current_frame'] for s in st]}, end {[s['end_reason'] for s in st]}, "
          f"checksums compared {len(common)}, mismatches {len(bad)}")
    assert common and not bad, (len(common), bad[:5])
    _wait(lambda: all(g.scene() == CSS for g in gs), 180, "all back on the room's CSS")
    v = until_view(a, lambda v: v["status"] == 0 and v["game"] == game + 1, "the room waiting", timeout=60)
    # mm dealt again: two against one, the game's teammates apart.
    again = teams(v)
    pair = [i for i in range(3) if i != solo]
    assert two_against_one(v) and again[pair[0]] != again[pair[1]], (dealt, again)
    print(f"dealt again: {again}")
    # One more press: RANDOM in rainbow letters, the same teams; then FFA. The hand off the player
    # box (R there is P+'s player colour only).
    a.steps("wait 60")
    print(f"A's hand after the game: {hand(a)}, button {hex(_u32(a, _u32(a, css_area(a) + 0x1A8) + 0xAC))}")
    hand_to(a, -23.0, 10.5)
    a.steps("tap R 8", "wait 30")
    v = until_view(a, lambda v: v["flags"] & kinds == ppom.RF_TEAMS | ppom.RF_RANDOM_TEAMS, "rainbow RANDOM")
    assert teams(v) == again, (again, teams(v))
    a.steps("wait 30")
    a.shot("06-rainbow-random")
    a.steps("tap R 8", "wait 30")
    until_view(a, lambda v: not v["flags"] & kinds, "FFA")
    a.shot("07-ffa-again")


def test_room_random_teams(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                           gpu_backend: str) -> None:
    """RANDOM (Sarah's board, 2026-11-30): the host's FFA / TEAMS button goes FFA, TEAMS, rainbow
    TEAMS, RANDOM, RANDOM in rainbow letters (2026-12-01): P+'s random teams in its rainbow team
    battle, the teams dealt by mm. Two players who join go on the smaller team, so three are two
    against one; a player
    changes theirs with A on the panel; the game plays the teams as they are, with the team glow
    (SESSION teams 2, gmSelCharData+0x33 2), 0 checksum mismatches; back in the room mm has dealt
    again, two against one, and the game's two teammates are not together; one more press is FFA."""
    test = "random-teams"
    users = [backend.create_user(n, n[:4].upper()) for n in ("rtara", "rtbo", "rtcy")]
    a, b, c = gs = [_boot(dolphin, f"roomrt-{x}", backend, u, gpu_backend, test, "gameplay", artifacts=ART)
                    for x, u in zip("abc", users)]
    _all(*[g.to_main_menu for g in gs])
    _all(*[g.to_online_page for g in gs])

    code = create_room(a)
    pick(a)
    hand_to(a, PANEL_X[2], -10.0)
    a.steps("tap A 8", "wait 30")
    until_view(a, lambda v: v["slots"][2]["bits"] & ppom.SLOT_OPEN, "slot 3 open")
    kinds = ppom.RF_TEAMS | ppom.RF_TEAM_COLORS | ppom.RF_RANDOM_TEAMS
    for want, what in ((ppom.RF_TEAMS | ppom.RF_TEAM_COLORS, "TEAMS"), (ppom.RF_TEAMS, "rainbow TEAMS"),
                       (kinds, "RANDOM"), (ppom.RF_TEAMS | ppom.RF_RANDOM_TEAMS, "rainbow RANDOM")):
        a.steps("tap R 8", "wait 30")
        until_view(a, lambda v, want=want: v["flags"] & kinds == want, what)
    hand_to(a, -23.0, 10.5)   # back on Fox
    a.steps("wait 30")
    a.shot("02-random")

    _all(lambda: to_join_room(b), lambda: to_join_room(c))
    pick(b, right=1)
    pick(c, right=4)
    for g in gs:
        B.write_rules(g.c, stocks=1, minutes=1, items_off=True)
        ppom.allow_test_rules(g.c)
    type_room_code(b, code)
    until_view(b, lambda v: v["flags"] & ppom.RF_IN, "B in the room")
    v = until_view(a, lambda v: v["slots"][1]["bits"] & ppom.SLOT_TAKEN, "B in A's view")
    assert v["slots"][1]["team"] != v["slots"][0]["team"], v["slots"][:2]
    type_room_code(c, code)
    until_view(c, lambda v: v["flags"] & ppom.RF_IN, "C in the room")

    def teams(v: dict[str, Any]) -> list[int]:
        return [s["team"] for s in v["slots"][:3]]

    def two_against_one(v: dict[str, Any]) -> bool:
        t = teams(v)
        return all(s["bits"] & ppom.SLOT_TAKEN for s in v["slots"][:3]) and sorted(t.count(x) for x in set(t)) == [1, 2]

    v = until_view(a, two_against_one, "C on the smaller team: two against one")
    print(f"dealt and joined: {teams(v)}")
    for g in gs:
        g.steps("wait 30")
        g.shot("03-joined")

    # C changes team with A on its panel: with A if C is alone, else with the one it is not with.
    t = teams(v)
    mate = 0 if t.count(t[2]) == 1 or t[2] == t[1] else 1
    hand_to(c, PANEL_X[2], -10.0)
    for _ in range(3):
        if teams(room_view(a))[2] == t[mate]:
            break
        c.steps("tap A 8", "wait 30")
    v = until_view(a, lambda v: teams(v)[2] == t[mate], f"C with player {mate + 1}")
    played = teams(v)
    pair = sorted(i for i in range(3) if played.count(played[i]) == 2)
    assert pair == sorted([2, mate]), (played, pair)
    print(f"played: {played}, teammates {pair}")

    game = room_view(a)["game"]
    for g in gs:
        g.steps("tap START 8", "wait 10")
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] in ("running", "error", "ended") for g in gs),
                    240, "the room's game running on all three")
    st = [online_set.gstatus(g.c) for g in gs]
    assert all(s["phase"] == "running" for s in st), [(s["phase"], s.get("error")) for s in st]
    for g in gs:
        se = ppom.read_session(g.c, ppom.find_block(g.c))
        assert se["teams"] == ppom.TEAMS_RAINBOW and se["game"] == game, se
        assert [pl["team"] for pl in se["players"][:3]] == played, se
        assert sel_teams(g) == rainbow_kind(g), (g.name, sel_teams(g))   # the rainbow team battle: the glow
    time.sleep(8)
    for g in gs:
        g.shot("04-random-teams-battle")

    from ppharness import flows as F
    solo = next(i for i in range(3) if i not in pair)
    walker = gs[solo]
    with contextlib.suppress(Exception):
        F.fight([F.Seat(walker.c, solo, 0, "solo")], 60 * 60, mode="selfdestruct", seed="rt",
                stop=lambda: online_set.gstatus(walker.c)["phase"] != "running")
    try:
        online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] != "running" for g in gs), 240,
                        "the game to end")
    except TimeoutError:
        for g in gs:
            g.shot("04-timeout")
        raise AssertionError(f"the game did not end: {[online_set.gstatus(g.c) for g in gs]}")
    st = [online_set.gstatus(g.c) for g in gs]
    limit = min(s["current_frame"] for s in st) - online_set.CONFIRM_MARGIN
    cks = [{r[0]: r[1] for r in g.c.call("gprb_checksums", since=0)["rows"] if r[0] <= limit} for g in gs]
    common = sorted(set(cks[0]) & set(cks[1]) & set(cks[2]))
    bad = [f for f in common if not cks[0][f] == cks[1][f] == cks[2][f]]
    print(f"random teams: frames {[s['current_frame'] for s in st]}, end {[s['end_reason'] for s in st]}, "
          f"checksums compared {len(common)}, mismatches {len(bad)}")
    assert common and not bad, (len(common), bad[:5])

    # Back in the room: dealt again, two against one, the game's teammates apart.
    _wait(lambda: all(g.scene() == CSS for g in gs), 180, "all back on the room's CSS")
    v = until_view(a, lambda v: v["status"] == 0 and v["game"] == game + 1, "the room waiting", timeout=60)
    assert two_against_one(v), teams(v)
    again = teams(v)
    assert again[pair[0]] != again[pair[1]], (played, again)
    print(f"dealt again: {again}")
    for g in gs:
        g.steps("wait 60")
        g.shot("05-dealt-again")
    a.steps("wait 60")
    hand_to(a, -23.0, 10.5)
    a.steps("tap R 8", "wait 30")
    until_view(a, lambda v: not v["flags"] & kinds, "FFA")
    a.shot("06-ffa")


def write_join(g: Game, code: str) -> str:
    """The launcher's jump-to-room request (Dolphin's Online/join-room.json, as test_rooms.py)."""
    import json
    import os
    import uuid
    from datetime import datetime, timezone
    rid = str(uuid.uuid4())
    created = datetime.now(timezone.utc).isoformat(timespec="milliseconds").replace("+00:00", "Z")
    d = Path(g.inst.user_dir) / "Online"
    tmp = d / "join-room.json.tmp"
    tmp.write_text(json.dumps({"version": 1, "id": rid, "code": code, "createdAt": created}))
    os.replace(tmp, d / "join-room.json")
    return rid


def test_room_launcher_jump(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                            gpu_backend: str) -> None:
    """The launcher's join (Dolphin bumps LOCAL.roomJoin once it has joined): from the ONLINE menu
    page the game goes to the room's CSS by itself; from an idle Direct CSS the CSS is built again
    as the room's."""
    test = "launcher-jump"
    ua = backend.create_user("rlhost", "RLHS")
    ub = backend.create_user("rljump", "RLJM")
    a = _boot(dolphin, "room-la", backend, ua, gpu_backend, test, "gameplay", artifacts=ART)
    b = _boot(dolphin, "room-lb", backend, ub, gpu_backend, test, "gameplay", artifacts=ART)
    _all(a.to_main_menu, b.to_main_menu)
    _all(a.to_online_page, b.to_online_page)
    code = create_room(a)
    pick(a)

    # B idles on the ONLINE page: the join takes it to the room's CSS.
    b.steps("wait 30")
    assert room_view(b)["screen"] == ppom.SCREENS["menus"], room_view(b)
    write_join(b, code)
    _wait(lambda: b.scene() == CSS, 60, "B on the room's CSS")
    vb = until_view(b, lambda v: v["flags"] & ppom.RF_IN and v["screen"] == ppom.SCREENS["room"], "B in the room")
    assert vb["code"] == code and vb["local_port"] == 1, vb
    until_view(a, lambda v: v["slots"][1]["bits"] & ppom.SLOT_TAKEN, "A sees B")
    b.steps("wait 60")
    b.shot("01-jumped-from-the-online-page")

    # B leaves (hold B: back to WITH FRIENDS on Join Room), goes up to Direct 1v1 and its CSS.
    b.steps("hold B 120", "until muMenuMain 600", "wait 90")
    until_view(a, lambda v: v["slots"][1]["bits"] == ppom.SLOT_OPEN, "A sees B gone")
    b.steps("tap DUP 8", "wait 20")
    b.shot("02-with-friends-direct")
    b.steps("tap A", "wait 400", f"until {CSS} 600", "wait 60")
    assert room_view(b)["screen"] == ppom.SCREENS["online-css"], room_view(b)
    pick(b, right=2)
    b.shot("03-direct-css")
    write_join(b, code)
    vb = until_view(b, lambda v: v["flags"] & ppom.RF_IN and v["screen"] == ppom.SCREENS["room"],
                    "B in the room from the Direct CSS", timeout=60)
    _wait(lambda: b.scene() == CSS, 60, "B on the room's CSS")
    b.steps("wait 90")
    b.shot("04-jumped-from-the-direct-css")
    a.steps("wait 10")
    a.shot("04-b-jumped-in")
    assert room_view(a)["slots"][1]["bits"] & ppom.SLOT_TAKEN


@pytest.mark.parametrize("when", ["before-start", "during-boot"])
def test_room_launcher_join_while_the_game_starts(backend: OnlineBackend,
                                                  dolphin: Callable[..., DolphinInstance],
                                                  gpu_backend: str, tmp_path: Path, when: str) -> None:
    """A room clicked in the launcher with the game closed (Play writes join-room.json, then
    starts Dolphin) or while it is still booting: the real plugin boots (nothing stands in for its
    LOCAL.screen), Dolphin answers the request `accepted` at once and holds it until the game first
    shows its menus, then joins; the game lands on the room's CSS without a second click (staging,
    2026-10-10: the boot's scenes were answered "Finish your current game first.")."""
    import json
    from test_rooms import MmClient
    test = f"launcher-join-{when}"
    uh = backend.create_user("rlbhost", "RLBH")
    uj = backend.create_user("rlbjoin", "RLBJ")
    owner = MmClient(backend, uh, tmp_path, "room", "--create", "--hold-secs", "400")
    try:
        code = owner.code()
        rid: list[str] = []

        def put(user_dir: Path) -> None:
            import uuid
            from datetime import datetime, timezone
            rid.append(str(uuid.uuid4()))
            created = datetime.now(timezone.utc).isoformat(timespec="milliseconds").replace("+00:00", "Z")
            (Path(user_dir) / "Online" / "join-room.json").write_text(
                json.dumps({"version": 1, "id": rid[0], "code": code, "createdAt": created}))

        g = _boot(dolphin, f"room-lj-{when}", backend, uj, gpu_backend, test, "gameplay", artifacts=ART,
                  before_launch=put if when == "before-start" else None)
        if when == "during-boot":
            st = g.c.call("rooms_status")
            assert not st["reached_menus"], st    # still booting
            put(g.inst.user_dir)

        def answer() -> dict | None:
            try:
                lr = json.loads((Path(g.inst.user_dir) / "Online" / "game-status.json").read_text())["lastRequest"]
            except (OSError, ValueError, KeyError):
                return None
            return lr if lr and lr.get("id") == rid[0] else None

        # Accepted at once (within the launcher's 5 s), although the game is still booting.
        lr = _wait(answer, 5, "the answer to the request")
        assert lr["result"] == "accepted", lr
        # Straight into the room's CSS (the answer can come before the emulation runs, and
        # read_mem fails until it does).
        g.c.wait_state("running", timeout=120)
        _wait(lambda: g.scene() == CSS, 120, "the room's CSS")
        v = until_view(g, lambda v: v["flags"] & ppom.RF_IN and v["screen"] == ppom.SCREENS["room"],
                       "in the room", timeout=60)
        assert v["code"] == code and v["local_port"] == 1 and v["join"] >= 1, v
        st = g.c.call("rooms_status")
        assert st["reached_menus"] and not st["screen_harness"], st
        # The boot's ONLINE page opens no connect window, so the online pages make the Wi-Fi
        # CSS's muWifiInterfaceTask (netmenu.cpp ensureWifiTask); without it the first CSS after
        # the boot was built white, with no panels (prod, 2026-10-10).
        assert _u32(g, WIFI_INTERFACE_TASK) != 0
        owner.until(lambda m: m.get("type") == "room-state" and m["slots"][1]["player"] and
                    m["slots"][1]["player"]["displayName"] == "rlbjoin", "the joiner seen by the host")
        g.steps("wait 60")
        g.shot("01-in-the-room-after-the-boot")
        log = (Path(g.inst.user_dir) / "Logs" / "dolphin.log").read_text(errors="replace")
        # Rooms' answers only (NAT-PMP's "the router refused it" is a router without it).
        refused = [l for l in log.splitlines() if "refused" in l and "Rooms:" in l]
        assert not refused, refused
    finally:
        owner.stop()


def write_direct(g: Game, connect_code: str) -> str:
    """The launcher's Direct invite (join-room.json kind "direct", docs/rooms-protocol.md §5)."""
    import json
    import os
    import uuid
    from datetime import datetime, timezone
    rid = str(uuid.uuid4())
    created = datetime.now(timezone.utc).isoformat(timespec="milliseconds").replace("+00:00", "Z")
    d = Path(g.inst.user_dir) / "Online"
    tmp = d / "join-room.json.tmp"
    tmp.write_text(json.dumps({"version": 1, "id": rid, "kind": "direct", "connectCode": connect_code,
                               "createdAt": created}))
    os.replace(tmp, d / "join-room.json")
    return rid


def launcher_answer(g: Game, rid: str, timeout: float = 5) -> dict[str, Any]:
    import json

    def got() -> dict[str, Any] | None:
        try:
            lr = json.loads((Path(g.inst.user_dir) / "Online" / "game-status.json").read_text())["lastRequest"]
        except (OSError, ValueError, KeyError):
            return None
        return lr if lr and lr.get("id") == rid else None
    return _wait(got, timeout, f"{g.name}: the answer to {rid}", interval=0.1)


def menu_state(g: Game) -> int:
    """The plugin's DEBUG menuState: PPOM mode + 1 on an online CSS (3 = Direct), 0x10 | entry on
    a room's."""
    block = int(g.bridge()["block"])
    debug_off = int.from_bytes(g.c.read_mem(block + 0x14, 2), "big")
    return _u32(g, block + debug_off + 0x14)


def test_direct_invite_from_the_launcher(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                         gpu_backend: str) -> None:
    """The launcher's Direct invite, accepted: both launchers hand their game the other player's
    connect code. A idles on the ONLINE menu page, B is in its own room's CSS (Dolphin leaves the
    room; the CSS is built again as Direct's). Both games land on the Direct CSS with the code
    filled in; once a character is picked, START searches that code without the keypad, and mm
    pairs them as a normal Direct match."""
    from test_online_game import _find_logged, _peer_shown
    test = "direct-invite"
    ua = backend.create_user("dimenu", "DIMN")
    ub = backend.create_user("diroom", "DIRM")
    a = _boot(dolphin, "dinv-a", backend, ua, gpu_backend, test, "record", artifacts=ART)
    b = _boot(dolphin, "dinv-b", backend, ub, gpu_backend, test, "record", artifacts=ART)
    _all(a.to_main_menu, b.to_main_menu)
    _all(a.to_online_page, b.to_online_page)
    create_room(b)
    pick(b)
    a.steps("wait 30")
    assert room_view(a)["screen"] == ppom.SCREENS["menus"], room_view(a)
    assert room_view(b)["screen"] == ppom.SCREENS["room"], room_view(b)
    ja, jb = room_view(a)["direct_join"], room_view(b)["direct_join"]

    ra, rb = write_direct(a, ub.connect_code), write_direct(b, ua.connect_code)
    assert launcher_answer(a, ra)["result"] == "accepted"
    assert launcher_answer(b, rb)["result"] == "accepted"
    for g, other, j in ((a, ub, ja), (b, ua, jb)):
        v = until_view(g, lambda v: v["direct_join"] == (j + 1) & 0xFF and v["flags"] == 0 and
                       v["screen"] == ppom.SCREENS["online-css"], "on the Direct CSS", timeout=60)
        assert v["direct_code"] == other.connect_code, v
        _wait(lambda g=g: g.scene() == CSS, 60, f"{g.name} on the CSS")
        _wait(lambda g=g: menu_state(g) == 3, 10, f"{g.name}'s CSS is Direct's")
        assert g.debug_scratch()[9] >> 24 == 1, hex(g.debug_scratch()[9])
        g.steps("wait 90")
        g.shot("01-direct-css-invited")
    assert "left the room for the Direct invite" in " ".join(b.c.call("rooms_status")["log"])

    # A picks a character (B kept the one from the room). START searches the code: no keypad.
    pick(a)
    if b.css()["char"] == 0x28:
        pick(b)
    for g in (a, b):
        g.shot("02-character-picked")
        n = g.finds()
        g.press_until("START", lambda g=g: g.finds() > n, f"{g.name}'s FIND_OPPONENT")
        time.sleep(2.2)   # mm takes one ticket per account per 2 s (both search once anyway)
    _find_logged(a, 2, ub.connect_code)
    _find_logged(b, 2, ua.connect_code)
    for g in (a, b):
        assert g.debug_scratch()[4] == 0, f"{g.name}: the keypad opened ({g.debug_scratch()})"

    ra_, rb_ = _peer_shown(a, ub), _peer_shown(b, ua)
    assert ra_["peer_code"] == ub.connect_code and rb_["peer_code"] == ua.connect_code
    sa, sb = a.c.mm_status(), b.c.mm_status()
    assert sa["state"] == sb["state"] == "connection_success", (sa, sb)
    assert sa["match"]["match_id"] == sb["match"]["match_id"]
    assert sa["mode"] == sb["mode"] == "direct"
    assert sa["opponent_code"] == ub.connect_code and sb["opponent_code"] == ua.connect_code
    for g in (a, b):
        g.steps("wait 30")
        g.shot("03-connected")
        g.c.mm_cancel()


def test_direct_invite_before_the_game_starts(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                              gpu_backend: str) -> None:
    """A Direct invite accepted with the game closed (the launcher writes join-room.json, then
    starts Dolphin): answered `accepted` at once, held through the boot, and the game goes from
    the boot's ONLINE page to the Direct CSS with the code filled in."""
    import json
    import uuid
    from datetime import datetime, timezone
    ua, ub = backend.create_user("diboot", "DIBT"), backend.create_user("diother", "DIOT")
    rid = str(uuid.uuid4())

    def put(user_dir: Path) -> None:
        created = datetime.now(timezone.utc).isoformat(timespec="milliseconds").replace("+00:00", "Z")
        (Path(user_dir) / "Online" / "join-room.json").write_text(json.dumps(
            {"version": 1, "id": rid, "kind": "direct", "connectCode": ub.connect_code, "createdAt": created}))

    g = _boot(dolphin, "dinv-boot", backend, ua, gpu_backend, "direct-invite-boot", "record", artifacts=ART,
              before_launch=put)
    assert launcher_answer(g, rid)["result"] == "accepted"
    g.c.wait_state("running", timeout=120)
    _wait(lambda: g.scene() == CSS, 120, "the Direct CSS")
    v = until_view(g, lambda v: v["screen"] == ppom.SCREENS["online-css"] and v["direct_join"] >= 1,
                   "on the Direct CSS", timeout=60)
    assert v["direct_code"] == ub.connect_code, v
    _wait(lambda: menu_state(g) == 3, 10, "the CSS is Direct's")
    assert g.debug_scratch()[9] >> 24 == 1, hex(g.debug_scratch()[9])
    g.steps("wait 60")
    g.shot("01-direct-css-after-the-boot")


def write_queue(g: Game, queue: str) -> str:
    """The launcher's Play unranked / Play ranked (join-room.json kind "queue", docs/rooms-protocol.md §5)."""
    import json
    import os
    import uuid
    from datetime import datetime, timezone
    rid = str(uuid.uuid4())
    created = datetime.now(timezone.utc).isoformat(timespec="milliseconds").replace("+00:00", "Z")
    d = Path(g.inst.user_dir) / "Online"
    tmp = d / "join-room.json.tmp"
    tmp.write_text(json.dumps({"version": 1, "id": rid, "kind": "queue", "queue": queue, "createdAt": created}))
    os.replace(tmp, d / "join-room.json")
    return rid


def test_play_buttons_from_the_launcher(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                        gpu_backend: str) -> None:
    """Home's Play ranked / Play unranked: from a room's CSS Dolphin leaves the room and the game
    goes to the Ranked CSS; from that idle CSS Play unranked builds it again as Unranked's; from the
    ONLINE menu page Play ranked goes to the Ranked CSS. Nothing is searched until START, which then
    searches that queue, and `GET /v1/rooms` counts the player in it (the launcher's "X in queue")."""
    from test_online_game import _find_logged
    ua = backend.create_user("playbtn", "PLBT")
    g = _boot(dolphin, "play-a", backend, ua, gpu_backend, "play-buttons", "record", artifacts=ART)
    g.to_main_menu()
    g.to_online_page()
    create_room(g)

    def goes_to(queue: str, mode_state: int, shot: str) -> None:
        j = room_view(g)["direct_join"]
        rid = write_queue(g, queue)
        assert launcher_answer(g, rid)["result"] == "accepted"
        v = until_view(g, lambda v: v["direct_join"] == (j + 1) & 0xFF and v["flags"] == 0 and
                       v["screen"] == ppom.SCREENS["online-css"], f"on the {queue} CSS", timeout=60)
        assert v["direct_code"] == "" and v["direct_queue"] == (2 if queue == "ranked" else 1), v
        _wait(lambda: g.scene() == CSS, 60, "on the CSS")
        _wait(lambda: menu_state(g) == mode_state, 10, f"the CSS is {queue}'s")
        g.steps("wait 60")
        g.shot(shot)

    # MODE_RANKED + 1, MODE_UNRANKED + 1 (ppom.h Mode). From the room's CSS: out of the room.
    goes_to("ranked", 1, "01-ranked-css-from-a-room")
    assert "left the room for the launcher's Play" in " ".join(g.c.call("rooms_status")["log"])
    goes_to("unranked", 2, "02-unranked-css-from-ranked")
    assert g.debug_scratch()[9] >> 24 == 2, hex(g.debug_scratch()[9])
    assert g.finds() == 0, "a Play only opens the CSS"

    # From the ONLINE menu page (Unranked's CSS goes back there).
    g.steps("hold B 120", "until muMenuMain 600", "wait 90")
    assert room_view(g)["screen"] == ppom.SCREENS["menus"], room_view(g)
    goes_to("ranked", 1, "03-ranked-css-from-the-menus")
    assert g.debug_scratch()[9] >> 24 == 3, hex(g.debug_scratch()[9])

    # START searches Ranked (FIND_OPPONENT mode 0, no code), and the server counts it.
    pick(g)
    n = g.finds()
    g.press_until("START", lambda: g.finds() > n, "FIND_OPPONENT")
    _find_logged(g, 0, "")
    if mod_adapt.active():
        # Ranked is Project+'s alone (docs/design/pplus-mods.md section 3): mm refuses a mod's
        # search by name, and nobody is counted in the queue.
        st = _wait(lambda: (lambda s: s if s["state"] == "error" else None)(g.c.mm_status()), 15,
                   "the Ranked search refused")
        assert st["error"] == f"Ranked isn't on {mod_adapt.game_name()} yet.", st
        rooms = backend._http("GET", "/v1/rooms", token=ua.session_token)
        assert rooms["queues"] == {**rooms["queues"], "ranked": 0, "unranked": 0}, rooms
        g.steps("wait 30")
        g.shot("04-ranked-refused-on-a-mod")
        return
    rooms = _wait(lambda: (lambda r: r if r["queues"]["ranked"] == 1 else None)(
        backend._http("GET", "/v1/rooms", token=ua.session_token)), 15, "/v1/rooms counts the ranked ticket")
    assert rooms["queues"]["unranked"] == 0, rooms
    g.steps("wait 30")
    g.shot("04-searching-ranked")
    g.c.mm_cancel()


def test_play_from_a_closed_game_with_the_controller_in_port_2(
        backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """Play unranked with the game closed (the launcher writes join-room.json, then starts
    Dolphin): the boot goes straight to the Unranked CSS with no menu press, and a controller in
    port 2 (the only one plugged in) drives the hand there and locks in (bug report #210: a
    GameCube adapter controller did nothing on that CSS; the Wi-Fi CSS plays only the pad that last
    drove the menus, gmSetRule+0x24, which stayed port 1's)."""
    import json
    import uuid
    from datetime import datetime, timezone
    u = backend.create_user("playport2", "PLPT")
    rid = str(uuid.uuid4())

    def put(user_dir: Path) -> None:
        created = datetime.now(timezone.utc).isoformat(timespec="milliseconds").replace("+00:00", "Z")
        (Path(user_dir) / "Online" / "join-room.json").write_text(json.dumps(
            {"version": 1, "id": rid, "kind": "queue", "queue": "unranked", "createdAt": created}))

    g = _boot(dolphin, "play-port2", backend, u, gpu_backend, "play-port-2", "record", artifacts=ART,
              standard_controllers=(1,), before_launch=put)
    g.pad = 1
    g.c.pad_set(1)   # plugged in from the boot on, as a real controller (the harness's reads as unplugged until set)
    assert launcher_answer(g, rid)["result"] == "accepted"
    g.c.wait_state("running", timeout=120)
    _wait(lambda: g.scene() == CSS, 120, "the CSS")
    until_view(g, lambda v: v["screen"] == ppom.SCREENS["online-css"], "on the online CSS", timeout=60)
    _wait(lambda: menu_state(g) == 2, 10, "the CSS is Unranked's")
    g.steps("wait 60")
    pick(g)
    css = g.css()
    assert css["char"] == 0x7 and css["hand_coin"] == 0, css   # Fox, the coin placed with port 2
    n = g.finds()
    g.press_until("START", lambda: g.finds() > n, "FIND_OPPONENT")
    _wait(lambda: g.lock_in()["ready"], 5, "the lock-in")
    assert g.lock_in()["pad"] == 1, g.lock_in()
    g.shot("01-locked-in-from-port-2")
    g.c.mm_cancel()


def test_css_hand_follows_the_controller_used(
        backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """Bug report #462 (SRLO#707 on EmissaryRecomp: "cant swap characters in unranked after
    playing - analog stick doesnt move the hand"): an Xbox pad in port 1 and their GameCube
    controller in port 2. Play from a closed game kept the Wi-Fi CSS on port 1 (a controller is
    there), and START, read from every controller, locked in and played from port 2, so the
    character on the CSS could never be changed. Now a press or a stick tilt on another controller
    gives it the hand (and the menus' pad, gmSetRule+0x24, which the CSS after a match is built
    for); a press on port 1 takes it back."""
    import json
    import uuid
    from datetime import datetime, timezone
    u = backend.create_user("twopads", "TWOP")
    rid = str(uuid.uuid4())

    def put(user_dir: Path) -> None:
        created = datetime.now(timezone.utc).isoformat(timespec="milliseconds").replace("+00:00", "Z")
        (Path(user_dir) / "Online" / "join-room.json").write_text(json.dumps(
            {"version": 1, "id": rid, "kind": "queue", "queue": "unranked", "createdAt": created}))

    def panel_pad() -> int:
        area = _u32(g, _u32(g, _u32(g, _u32(g, 0x805A0060) + 4) + 0x400) + 0x44)
        return _u32(g, area + 0x1DC)

    def menu_pad() -> int:
        return _u32(g, _u32(g, _u32(g, 0x805A00E0) + 0x1C) + 0x24)

    g = _boot(dolphin, "two-pads", backend, u, gpu_backend, "css-hand-follows", "record", artifacts=ART,
              standard_controllers=(0, 1), before_launch=put)
    g.c.pad_set(0)
    g.c.pad_set(1)
    assert launcher_answer(g, rid)["result"] == "accepted"
    g.c.wait_state("running", timeout=120)
    _wait(lambda: g.scene() == CSS, 120, "the CSS")
    until_view(g, lambda v: v["screen"] == ppom.SCREENS["online-css"], "on the online CSS", timeout=60)
    _wait(lambda: menu_state(g) == 2, 10, "the CSS is Unranked's")
    g.steps("wait 60")
    assert panel_pad() == 0, "the CSS starts on port 1's controller (pickCssPad keeps it)"
    g.pad = 1
    pick(g)
    css = g.css()
    assert panel_pad() == 1 and menu_pad() == 1, (panel_pad(), menu_pad())
    assert css["char"] == 0x7 and css["hand_coin"] == 0, css   # Fox, the coin placed with port 2
    g.shot("01-picked-with-port-2")
    n = g.finds()
    g.press_until("START", lambda: g.finds() > n, "FIND_OPPONENT")
    _wait(lambda: g.lock_in()["ready"], 5, "the lock-in")
    assert g.lock_in()["pad"] == 1, g.lock_in()
    # The search went to the waiting room; cancelled, the CSS built again is port 2's.
    g.c.mm_cancel()
    _wait(lambda: g.scene() == CSS and not g.locked(), 60, "back on the CSS, unlocked")
    g.steps("wait 60")
    css = g.css()
    assert panel_pad() == 1 and css["char"] == 0x7 and css["hand_coin"] == 0, (panel_pad(), css)
    # Port 1 takes the hand back: B there takes the coin back.
    g.pad = 0
    g.press_until("B", lambda: g.css()["hand_coin"] != 0, "B on port 1 to take the coin back")
    assert panel_pad() == 0 and menu_pad() == 0, (panel_pad(), menu_pad())
    g.shot("02-port-1-took-it-back")


def test_create_room_from_a_closed_game_with_l_and_r_held_at_boot(
        backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """Bug report #381 (BUHG#786, launcher 0.2.14: "GAME NOT LAUNCHING ONLINE, CONSTATLY GOING TO
    TRAINING MODE"): every boot went sqBoot -> sqTraining, so the launcher's room join and create
    never happened (they wait for the menus). P+'s Boot Directly to CSS boots to Training when a
    pad holds L or R at that moment (players with springless triggers hold R while the controller
    connects, at Dolphin's start). Now the plugin takes that case to the ONLINE page like the
    default one (boot_menu.cpp). Port 2 holds L and R on every frame (Triggers/L and R bound to 1, Always
    Connected, as test_replay's bug #59 test); Create room with the game closed lands in the new
    room as its host."""
    import json
    import uuid
    from datetime import datetime, timezone
    u = backend.create_user("heldboot", "HELD")
    rid = str(uuid.uuid4())

    def put(user_dir: Path) -> None:
        created = datetime.now(timezone.utc).isoformat(timespec="milliseconds").replace("+00:00", "Z")
        (Path(user_dir) / "Online" / "join-room.json").write_text(json.dumps(
            {"version": 1, "id": rid, "kind": "create", "createdAt": created}))

    g = _boot(dolphin, "held-boot", backend, u, gpu_backend, "held-lr-boot", "gameplay", artifacts=ART,
              gcpad_ini={"GCPad2": {"Triggers/L": "1", "Triggers/R": "1", "Options/Always Connected": True}},
              before_launch=put)
    assert launcher_answer(g, rid)["result"] == "accepted"
    g.c.wait_state("running", timeout=120)
    log_path = Path(g.inst.user_dir) / "Logs" / "dolphin.log"
    _wait(lambda: "sqBoot -> " in log_path.read_text(errors="replace"), 120, "the boot's sequence")
    v = until_view(g, lambda v: v["flags"] & ppom.RF_IN and v["screen"] == ppom.SCREENS["room"],
                   "in the new room", timeout=120)
    assert v["host"] == v["local_port"] == 0, v
    _wait(lambda: g.scene() == CSS, 60, "the room's CSS")
    g.steps("wait 60")
    g.shot("01-in-the-room-after-a-held-boot")
    log = log_path.read_text(errors="replace")
    assert "sqTraining" not in log, [ln for ln in log.splitlines() if "sqTraining" in ln]
    assert "sqBoot -> sqPrizeCheck" in log


def write_create(g: Game, ruleset: str | None = None) -> str:
    """The launcher's Create room (join-room.json kind "create", docs/rooms-protocol.md §5), with
    the launcher's ruleset box (`ruleset`, a code) when given."""
    import json
    import os
    import uuid
    from datetime import datetime, timezone
    rid = str(uuid.uuid4())
    created = datetime.now(timezone.utc).isoformat(timespec="milliseconds").replace("+00:00", "Z")
    d = Path(g.inst.user_dir) / "Online"
    tmp = d / "join-room.json.tmp"
    req = {"version": 1, "id": rid, "kind": "create", "createdAt": created}
    if ruleset:
        req["ruleset"] = ruleset
    tmp.write_text(json.dumps(req))
    os.replace(tmp, d / "join-room.json")
    return rid


def test_room_launcher_create(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                              gpu_backend: str) -> None:
    """The launcher's Create room: from the ONLINE menu page the game lands on its new room's CSS
    as Create Room leaves it (host, public, slots 1-2 open; one room-create, Dolphin's); from an
    idle Direct CSS the CSS is built again as the new room's; another player joins it by code."""
    test = "launcher-create"
    ua = backend.create_user("rchost", "RCHS")
    ub = backend.create_user("rcjoin", "RCJN")
    a = _boot(dolphin, "room-ca", backend, ua, gpu_backend, test, "gameplay", artifacts=ART)
    b = _boot(dolphin, "room-cb", backend, ub, gpu_backend, test, "gameplay", artifacts=ART)
    _all(a.to_main_menu, b.to_main_menu)
    _all(a.to_online_page, b.to_online_page)
    a.steps("wait 30")
    assert room_view(a)["screen"] == ppom.SCREENS["menus"], room_view(a)
    c0 = room_view(a)["create"]

    rid = write_create(a)
    assert launcher_answer(a, rid)["result"] == "accepted"
    _wait(lambda: a.scene() == CSS, 60, "A on the room's CSS")
    v = until_view(a, lambda v: v["flags"] & ppom.RF_IN and v["screen"] == ppom.SCREENS["room"], "A in its room",
                   timeout=60)
    assert v["host"] == v["local_port"] == 0 and v["flags"] & ppom.RF_PUBLIC and v["create"] == (c0 + 1) & 0xFF, v
    assert v["slots"][1]["bits"] == ppom.SLOT_OPEN and v["slots"][2]["bits"] == 0, v
    assert menu_state(a) == 0x10 | 1, hex(menu_state(a))   # the room CSS entered as Create Room's
    assert a.debug_scratch()[9] >> 8 & 0xFF == 1, hex(a.debug_scratch()[9])
    code = v["code"]
    a.steps("wait 120")   # the game must not send a create of its own
    assert room_view(a)["code"] == code
    log = " ".join(a.c.call("rooms_status")["log"])
    assert log.count("sent create") == 1 and "game asks to create" not in log, log
    a.shot("01-created-from-the-online-page")

    # B joins it with the code (the keypad, as Join Room).
    to_join_room(b)
    pick(b)
    type_room_code(b, code)
    until_view(a, lambda v: v["slots"][1]["bits"] & ppom.SLOT_TAKEN, "A sees B")

    # A leaves (hold B: back to WITH FRIENDS on Create Room), up to Direct 1v1 and its CSS; a
    # second launcher create builds that CSS again as the new room's.
    a.steps("hold B 120", "until muMenuMain 600", "wait 90")
    a.shot("02-back-on-create-room")
    a.steps("tap DRIGHT 8", "wait 20", "tap A", "wait 400", f"until {CSS} 600", "wait 60")
    assert room_view(a)["screen"] == ppom.SCREENS["online-css"] and menu_state(a) == 3, room_view(a)
    pick(a, right=2)
    rid = write_create(a)
    assert launcher_answer(a, rid)["result"] == "accepted"
    v = until_view(a, lambda v: v["flags"] & ppom.RF_IN and v["code"] != code and
                   v["screen"] == ppom.SCREENS["room"], "A in a new room from the Direct CSS", timeout=60)
    assert v["host"] == 0 and v["create"] == (c0 + 2) & 0xFF, v
    _wait(lambda: a.scene() == CSS, 60, "A on the room's CSS")
    a.steps("wait 90")
    a.shot("03-created-from-the-direct-css")


def test_room_launcher_create_from_the_top_page(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                                gpu_backend: str) -> None:
    """The launcher's Create room from the main menu's top page (GROUP, SOLO, PLAY ONLINE, ...):
    the page reports itself as menus and the game goes from it to its new room's CSS (prod,
    2026-10-12: backed out of the ONLINE page after a Ranked set, the launcher said "Finish your
    current game first.")."""
    test = "launcher-create-top"
    ua = backend.create_user("rctop", "RCTP")
    a = _boot(dolphin, "room-ct", backend, ua, gpu_backend, test, "gameplay", artifacts=ART)
    a.to_main_menu()
    a.steps("tap B", "wait 60")
    a.shot("00-top-page")
    assert a.scene() == "muMenuMain"
    assert room_view(a)["screen"] == ppom.SCREENS["menus"], room_view(a)
    c0 = room_view(a)["create"]

    rid = write_create(a)
    assert launcher_answer(a, rid)["result"] == "accepted"
    _wait(lambda: a.scene() == CSS, 60, "A on the room's CSS")
    v = until_view(a, lambda v: v["flags"] & ppom.RF_IN and v["screen"] == ppom.SCREENS["room"], "A in its room",
                   timeout=60)
    assert v["host"] == v["local_port"] == 0 and v["flags"] & ppom.RF_PUBLIC and v["create"] == (c0 + 1) & 0xFF, v
    assert menu_state(a) == 0x10 | 1, hex(menu_state(a))   # the room CSS entered as Create Room's
    a.steps("wait 90")
    a.shot("01-created-from-the-top-page")
    # The CSS is whole (the Wi-Fi task was made on the way): a character can be picked.
    pick(a)
    a.shot("02-picked")

    # Back out (hold B): WITH FRIENDS on Create Room, as after WITH FRIENDS > Create Room.
    a.steps("hold B 120", "until muMenuMain 600", "wait 90")
    a.shot("03-back-on-create-room")
    _wait(lambda: not room_view(a)["flags"] & ppom.RF_IN, 30, "A out of the room")


def game_status(g: Game) -> dict[str, Any]:
    import json
    return json.loads((Path(g.inst.user_dir) / "Online" / "game-status.json").read_text())


def test_room_launcher_create_from_the_versus_page(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                                   gpu_backend: str) -> None:
    """The launcher's Create room from the main menu's VERSUS page (bug report #224: backed out of
    an offline Versus CSS, the launcher said "Finish your current game first."). The top page's
    own pages (VERSUS, SOLO, VAULT, OPTIONS, DATA) report menus and the game goes from them to its
    new room's CSS; a page under one of them (VERSUS' RULES) is "other", and the game answers
    "Go back to the menus first." there."""
    test = "launcher-create-vs"
    ua = backend.create_user("rcvs", "RCVS")
    a = _boot(dolphin, "room-cv", backend, ua, gpu_backend, test, "gameplay", artifacts=ART)
    a.to_main_menu()
    a.steps("tap B", "wait 60", "tap DUP 4", "wait 30", "tap A", "wait 90")
    a.shot("00-versus-page")
    assert a.scene() == "muMenuMain"
    assert room_view(a)["screen"] == ppom.SCREENS["menus"], room_view(a)
    _wait(lambda: game_status(a)["state"] == "idle", 10, "game-status.json idle")
    c0 = room_view(a)["create"]

    # RULES: not a page to leave from. game-status.json says busy on "other" (the launcher then
    # asks the game, room_handoff.ts isBusy), and the game says what to do.
    a.steps("tap DRIGHT 4", "wait 30", "tap A", "wait 90")
    a.shot("01-rules-page")
    assert room_view(a)["screen"] == ppom.SCREENS["other"], room_view(a)
    _wait(lambda: (game_status(a)["state"], game_status(a)["screen"]) == ("busy", "other"), 10,
          "game-status.json busy on other")
    rid = write_create(a)
    answer = launcher_answer(a, rid)
    assert (answer["result"], answer.get("message")) == ("refused", "Go back to the menus first."), answer
    assert room_view(a)["create"] == c0
    a.steps("tap B", "wait 90")
    a.shot("02-back-on-the-versus-page")
    _wait(lambda: room_view(a)["screen"] == ppom.SCREENS["menus"], 10, "the VERSUS page again")

    rid = write_create(a)
    assert launcher_answer(a, rid)["result"] == "accepted"
    _wait(lambda: a.scene() == CSS, 60, "A on the room's CSS")
    v = until_view(a, lambda v: v["flags"] & ppom.RF_IN and v["screen"] == ppom.SCREENS["room"], "A in its room",
                   timeout=60)
    assert v["host"] == v["local_port"] == 0 and v["create"] == (c0 + 1) & 0xFF, v
    a.steps("wait 90")
    a.shot("03-created-from-the-versus-page")
    pick(a)
    a.shot("04-picked")


def test_room_launcher_create_before_the_game_starts(backend: OnlineBackend,
                                                     dolphin: Callable[..., DolphinInstance],
                                                     gpu_backend: str) -> None:
    """Create room clicked with the game closed: accepted at once, held through the boot, and the
    game goes from the boot's ONLINE page to its new room's CSS."""
    import json
    import uuid
    from datetime import datetime, timezone
    ua = backend.create_user("rcboot", "RCBT")
    rid = str(uuid.uuid4())

    def put(user_dir: Path) -> None:
        created = datetime.now(timezone.utc).isoformat(timespec="milliseconds").replace("+00:00", "Z")
        (Path(user_dir) / "Online" / "join-room.json").write_text(json.dumps(
            {"version": 1, "id": rid, "kind": "create", "createdAt": created}))

    g = _boot(dolphin, "room-cboot", backend, ua, gpu_backend, "launcher-create-boot", "gameplay",
              artifacts=ART, before_launch=put)
    assert launcher_answer(g, rid)["result"] == "accepted"
    g.c.wait_state("running", timeout=120)
    _wait(lambda: g.scene() == CSS, 120, "the room's CSS")
    v = until_view(g, lambda v: v["flags"] & ppom.RF_IN and v["screen"] == ppom.SCREENS["room"], "in its room",
                   timeout=60)
    assert v["host"] == v["local_port"] == 0 and v["create"] >= 1, v
    assert menu_state(g) == 0x10 | 1, hex(menu_state(g))
    g.steps("wait 90")
    log = " ".join(g.c.call("rooms_status")["log"])
    assert log.count("sent create") == 1 and "game asks to create" not in log, log
    g.shot("01-room-created-after-the-boot")


SLOT_POS = 16.0 / 0.99   # a panel's model offset per slot (room_css.cpp SLOT_POS)


def panel_offset(g: Game, area: int) -> float:
    import struct
    task = _u32(g, _u32(g, _u32(g, 0x805A0060) + 4) + 0x400)
    a = _u32(g, task + 0x44 + 4 * area)
    return struct.unpack(">f", g.c.read_mem(_u32(g, a + 0xB0) + 0x3C, 4))[0]


# The longest names the accounts server takes (15 characters, common/codes.rs): wide letters and
# kana, for the names under the damage (match_hud.cpp: each fits its panel).
LONG_NAMES = ["WWWWWWWWWWWWWWW", "\u30d6\u30ed\u30a6\u30eb\u30aa\u30f3\u30e9\u30a4\u30f3\u306e\u30c6\u30b9\u30c8\u3067\u3059",
              "MMMMMMMMMMMMMMM", "\u3042\u3044\u3046\u3048\u304a\u304b\u304d\u304f\u3051\u3053\u3055\u3057\u3059\u305b\u305d"]


@pytest.mark.parametrize("ports", [(0, 1, 2, 3), (0, 1, 3)], ids=["four-long-names", "three-with-a-gap"])
def test_room_four_players(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                           gpu_backend: str, ports: tuple) -> None:
    """Four games (or three on P1, P2 and P4): the host opens the other slots with the hand,
    the players join by code, each sees its own panel at its slot (panels in slot order on every
    screen), everyone readies, the room starts a free-for-all under the gameplay session (four:
    P1 and P3 picked the same character and costume, P3 plays it too, shaded lighter;
    the longest names, wide letters and kana, each fitted under its damage panel), all but P1
    walk off, and all are back on the room's CSS for the next game."""
    four = len(ports) == 4
    test = "four-players" if four else "three-players-gap"
    import secrets
    names = LONG_NAMES if four else ["rga", "rgb", "rgd"]
    users = [backend.create_user(n, f"RF{'ABCD'[k]}{'L' if four else 'G'}", email=f"room{k}-{secrets.token_hex(4)}@example.test")
             for k, n in enumerate(names)]
    gs = [_boot(dolphin, f"room{len(ports)}-{x}", backend, u, gpu_backend, test, "gameplay", artifacts=ART)
          for x, u in zip("abcd", users)]
    a = gs[0]
    _all(*[g.to_main_menu for g in gs])
    _all(*[g.to_online_page for g in gs])

    code = create_room(a)
    pick(a)
    for slot in ports[2:]:
        hand_to(a, PANEL_X[slot], -10.0)
        a.steps("tap A 8", "wait 30")
        until_view(a, lambda v, s=slot: v["slots"][s]["bits"] & ppom.SLOT_OPEN, f"slot {slot + 1} open")
    v = room_view(a)
    assert not v["flags"] & ppom.RF_TEAMS, v   # a room starts as FFA
    hand_to(a, -23.0, 10.5)
    if not four:   # slot 2 (P2) stays open, slot 3 closed by default; P4 opened above
        assert not room_view(a)["slots"][2]["bits"] & ppom.SLOT_OPEN
    a.shot("03-slots-open")

    _all(*[lambda g=g: to_join_room(g) for g in gs[1:]])
    # P3 takes the host's character in the same (first) costume: both keep it, and P3 gets the
    # lighter shade (online_match.cpp, the colour clash).
    for k, g in enumerate(gs[1:], 1):
        pick(g, right=0 if (four and k == 2) else 2 * k)
    for g in gs:
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)
    for k, g in enumerate(gs[1:], 1):
        type_room_code(g, code)
        vk = until_view(g, lambda v: v["flags"] & ppom.RF_IN, f"player {k + 1} in the room")
        assert vk["local_port"] == ports[k], vk
    until_view(a, lambda v: all(v["slots"][p]["bits"] & ppom.SLOT_TAKEN for p in ports), "all players")
    for k, g in enumerate(gs):
        g.steps("wait 60")
        # each sees its own panel at its slot
        assert abs(panel_offset(g, 0) - ports[k] * SLOT_POS) < 0.1, (g.name, panel_offset(g, 0))
        g.shot("04-all-in-the-room")

    game = room_view(a)["game"]
    for g in gs:
        g.steps("tap START 8", "wait 10")
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] in ("running", "error", "ended") for g in gs),
                    240, "the room's game running on all")
    st = [online_set.gstatus(g.c) for g in gs]
    assert all(s["phase"] == "running" for s in st), [(s["phase"], s.get("error")) for s in st]
    assert [s["local_slot"] for s in st] == list(ports), st
    setups = [B.read_match_setup(g.c.read_mem) for g in gs]
    assert all(x == setups[0] for x in setups), setups
    if four:
        pl = setups[0].players
        assert pl[0].character == pl[2].character and pl[0].color == pl[2].color, setups[0]
    want = [0, 0, 3, 0] if four else [0, 0, 0, 0]
    assert all(sh["init"][:4] == want for sh in [B.read_shades(g.c.read_mem) for g in gs])
    time.sleep(8)
    for g in gs:
        g.shot("05-match")

    # Players 2-4 walk off the stage; player 1 wins.
    from ppharness import flows as F
    import threading
    def off(g: Game, port: int) -> None:
        with contextlib.suppress(Exception):
            F.fight([F.Seat(g.c, port, 0, g.name)], 60 * 60, mode="selfdestruct", seed=f"4p{port}",
                    stop=lambda: online_set.gstatus(g.c)["phase"] != "running")
    th = [threading.Thread(target=off, args=(g, ports[k])) for k, g in enumerate(gs) if k > 0]
    for t in th:
        t.start()
    for t in th:
        t.join(300)
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] != "running" for g in gs), 240, "the game to end")
    st = [online_set.gstatus(g.c) for g in gs]
    limit = min(s["current_frame"] for s in st) - online_set.CONFIRM_MARGIN
    cks = [{r[0]: r[1] for r in g.c.call("gprb_checksums", since=0)["rows"] if r[0] <= limit} for g in gs]
    common = sorted(set(cks[0]).intersection(*cks[1:]))
    bad = [f for f in common if len({ck[f] for ck in cks}) != 1]
    print(f"{len(ports)} players: frames {[s['current_frame'] for s in st]}, end {[s['end_reason'] for s in st]}, "
          f"rollbacks {[s['rollbacks'] for s in st]}, checksums compared {len(common)}, mismatches {len(bad)}")
    assert common and not bad, (len(common), bad[:5])
    _wait(lambda: all(g.scene() == CSS for g in gs), 180, "all back on the room's CSS")
    for g in gs:
        until_view(g, lambda v: v["flags"] & ppom.RF_IN and v["status"] == 0 and v["game"] == game + 1,
                   "the room waiting for its next game", timeout=60)
        g.steps("wait 60")
        g.shot("06-back-in-the-room")
    # The history: P1 first, the others placed by when they went out.
    m = room_history(backend, gs, users, ports, "ffa")
    places = [p["place"] for p in m["players"]]
    assert places[0] == 1 and all(2 <= x <= len(ports) for x in places[1:]), m
    assert [p["wins"] for p in m["players"]] == [1] + [0] * (len(ports) - 1) and all(p["team"] is None for p in m["players"])


@pytest.mark.parametrize("told", [True, False], ids=["the-server-names-the-pair", "the-session-gives-up"])
def test_room_pair_that_cannot_connect(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                       gpu_backend: str, told: bool) -> None:
    """Prod, 2026-10-14: in a 4-player room the host and a player on a VPN could not connect to each
    other; their own connects timed out ("Could not connect to players: ..."), while the other two,
    connected to everyone, sat on the CSS waiting for a host who never came, until they closed
    Dolphin. Here three games, P1 and P3 dropping each other's packets (PPR_TEST_P2P_BLOCK).
    `told`: P1 and P3 tell the server, which names the pair to the room; P2 ends its part at once
    ("No connection between rpa and rpc." on the line, the pair in every player's chat).
    Otherwise (PPR_TEST_ROOM_NO_UNREACHABLE, as with a player whose game never reports it) P2's
    session gives up on the two players it never heard from after 20 s. Either way everyone is
    back on the room's CSS with the room waiting."""
    test = "pair-cannot-connect-" + ("told" if told else "timeout")
    import secrets
    names = ["rpa", "rpb", "rpc"]
    users = [backend.create_user(n, f"RP{'ABC'[k]}{'T' if told else 'S'}",
                                 email=f"pair{k}-{secrets.token_hex(4)}@example.test")
             for k, n in enumerate(names)]
    quiet = {} if told else {"PPR_TEST_ROOM_NO_UNREACHABLE": "1"}
    envs = [{"PPR_TEST_P2P_BLOCK": users[2].connect_code, **quiet}, {},
            {"PPR_TEST_P2P_BLOCK": users[0].connect_code, **quiet}]
    gs = [_boot(dolphin, f"pair-{x}", backend, u, gpu_backend, test, "gameplay", artifacts=ART, env=e)
          for x, u, e in zip("abc", users, envs)]
    a, b, c = gs
    _all(*[g.to_main_menu for g in gs])
    _all(*[g.to_online_page for g in gs])

    code = create_room(a)
    pick(a)
    hand_to(a, PANEL_X[2], -10.0)
    a.steps("tap A 8", "wait 30")
    until_view(a, lambda v: v["slots"][2]["bits"] & ppom.SLOT_OPEN, "slot 3 open")
    hand_to(a, -23.0, 10.5)
    _all(lambda: to_join_room(b), lambda: to_join_room(c))
    pick(b, right=2)
    pick(c, right=4)
    for k, g in enumerate(gs[1:], 1):
        type_room_code(g, code)
        until_view(g, lambda v: v["flags"] & ppom.RF_IN, f"player {k + 1} in the room")
    until_view(a, lambda v: all(v["slots"][p]["bits"] & ppom.SLOT_TAKEN for p in range(3)), "all players")
    game = room_view(a)["game"]
    for g in gs:
        g.steps("wait 30", "tap START 8", "wait 10")
    _wait(lambda: all(g.c.call("rooms_status")["room_game"]["active"] for g in gs), 30, "the room's game started")
    t0 = time.monotonic()

    # P2 is back first in the room's CSS, with who could not connect on the line.
    want = "No connection between rpa and rpc." if told else "Could not connect to players: rpa, rpc"
    seen: dict[str, float] = {}

    def lines() -> bool:
        for g in gs:
            if g.name not in seen and want in status_line(g):
                seen[g.name] = time.monotonic() - t0
        return b.name in seen

    _wait(lines, 60, f"P2's line: {want}", interval=0.2)
    back_b = seen[b.name]
    print(f"{test}: P2 told after {back_b:.1f} s; lines {seen}; rooms {[status_line(g) for g in gs]}")
    if told:
        assert back_b < 15, back_b      # the connect window (8 s), not the session's 20 s
    else:
        assert 20 <= back_b < 35, back_b
    for g in gs:
        g.steps("wait 20")
        g.shot("01-told")
    _wait(lambda: all(not g.c.call("rooms_status")["room_game"]["active"] for g in gs), 30,
          "the room's game over everywhere")
    for g in gs:
        until_view(g, lambda v: v["flags"] & ppom.RF_IN and v["status"] == 0 and v["game"] == game + 1,
                   "the room waiting for its next game", timeout=60)
    _wait(lambda: all(g.scene() == CSS for g in gs), 60, "all on the room's CSS")
    # The pair in every player's chat (once each), and only when the server named it.
    pair = "rpa and rpc couldn't connect to each other. A VPN or firewall can block it."
    if told:
        _wait(lambda: all(any(ln["kind"] == "system" and ln["text"] == pair for ln in g.c.call("chat_status")["lines"])
                          for g in gs), 20, "the pair in every chat")
    for g in gs:
        n = sum(1 for ln in g.c.call("chat_status")["lines"] if ln["text"] == pair)
        assert n == (1 if told else 0), (g.name, g.c.call("chat_status")["lines"])
    # P1's and P3's own connects named each other; with the server's word, their lines then name
    # the pair too.
    ends = [g.c.call("rooms_status")["room_game"]["last_end"] for g in gs]
    # (With the server's word, the other side's report can reach P1 or P3 before its own connect
    # gives up: its game then ends on the pair.)
    own = {"Could not connect to players: rpc", *([want] if told else [])}
    assert ends[0] in own and ends[2] in {x.replace("rpc", "rpa") if x != want else x for x in own}, ends
    assert ends[1] == (want if told else "Could not connect to players: rpa, rpc"), ends
    if told:
        assert a.name in seen and c.name in seen, seen
    for g in gs:
        g.shot("02-back-in-the-room")


def test_room_pair_whose_session_never_connects(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                                gpu_backend: str) -> None:
    """Prod, 2026-12-07 (room WZBV, a 2v2 of four): every player's connect worked, but the
    sessions of P2 and P4 never heard each other. After 20 s each gave up ("Could not connect to
    players"), back on the room's CSS, while P1 and P3, who heard everyone, played the match on
    without them, as if in separate lobbies. Here four games, P2 and P4 dropping each other's
    session datagrams only (PPR_GPRB_TEST_BLOCK_PORTS): no one plays the match (P2 and P4 never
    leave the CSS: one of them used to play it alone, unsynced), everyone is back on the room's CSS
    with the room waiting, P2 and P4 told whom they could not reach."""
    test = "pair-session-never-connects"
    import secrets
    users = [backend.create_user(f"rs{'abcd'[k]}", f"RS{'ABCD'[k]}N",
                                 email=f"roomsn{k}-{secrets.token_hex(4)}@example.test")
             for k in range(4)]
    envs = [{}, {"PPR_GPRB_TEST_BLOCK_PORTS": "4"}, {}, {"PPR_GPRB_TEST_BLOCK_PORTS": "2"}]
    gs = [_boot(dolphin, f"roomsn-{x}", backend, u, gpu_backend, test, "gameplay", artifacts=ART, env=e)
          for x, u, e in zip("abcd", users, envs)]
    a = gs[0]
    _all(*[g.to_main_menu for g in gs])
    _all(*[g.to_online_page for g in gs])
    code = create_room(a)
    pick(a)
    for slot in (2, 3):
        hand_to(a, PANEL_X[slot], -10.0)
        a.steps("tap A 8", "wait 30")
        until_view(a, lambda v, s=slot: v["slots"][s]["bits"] & ppom.SLOT_OPEN, f"slot {slot + 1} open")
    hand_to(a, -23.0, 10.5)
    _all(*[lambda g=g: to_join_room(g) for g in gs[1:]])
    for k, g in enumerate(gs[1:], 1):
        pick(g, right=2 * k)
    for g in gs:
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)
    for k, g in enumerate(gs[1:], 1):
        type_room_code(g, code)
        until_view(g, lambda v: v["flags"] & ppom.RF_IN, f"player {k + 1} in the room")
    until_view(a, lambda v: all(v["slots"][p]["bits"] & ppom.SLOT_TAKEN for p in range(4)), "all players")
    game = room_view(a)["game"]
    for g in gs:
        g.steps("wait 60")
        g.steps("tap START 8", "wait 10")
    _wait(lambda: all(g.c.call("rooms_status")["room_game"]["active"] for g in gs), 30, "the room's game started")

    # Until every game is back from the room's game: no session ever runs the match.
    phases: list[set[str]] = [set() for _ in gs]
    errors: list[str] = ["" for _ in gs]
    lines: list[set[str]] = [set() for _ in gs]
    seen: list[set[str]] = [set() for _ in gs]

    def over() -> bool:
        for k, g in enumerate(gs):
            st = online_set.gstatus(g.c)
            phases[k].add(st.get("phase", "?"))
            if st.get("error"):
                errors[k] = st["error"]
            lines[k].add(status_line(g))
            seen[k].add(g.scene())
        return all(not g.c.call("rooms_status")["room_game"]["active"] for g in gs)

    _wait(over, 120, "the room's game over everywhere", interval=0.2)
    print(f"{test}: phases {phases}; errors {errors}; lines {lines}; scenes {seen}")
    assert not any("running" in p for p in phases), phases
    # P2 and P4 never start loading the match: with the host's setup but not every player heard, a
    # game went into it and played it alone once its session gave up (the prod game's "one guy").
    assert "scMelee" not in seen[1] and "scMelee" not in seen[3], seen
    # P2 and P4 gave up on each other; P1 and P3 ended on their word.
    assert "never heard from P4" in errors[1] and "never heard from P2" in errors[3], errors
    assert all("left before the match: peer gave up: " in e for e in (errors[0], errors[2])), errors
    assert "Could not connect to players: rsd" in lines[1] and "Could not connect to players: rsb" in lines[3], lines
    for g in gs:
        until_view(g, lambda v: v["flags"] & ppom.RF_IN and v["status"] == 0 and v["game"] == game + 1,
                   "the room waiting for its next game", timeout=60)
    scenes: dict[str, str] = {}

    def on_css() -> bool:
        scenes.update({g.name: g.scene() for g in gs})
        return all(s == CSS for s in scenes.values())

    try:
        _wait(on_css, 60, "all on the room's CSS")
    except AssertionError as e:
        raise AssertionError(f"{e}: {scenes}") from None
    finally:
        for g in gs:
            g.shot("01-back-in-the-room")
    print(f"{test}: scenes {scenes}")


@pytest.mark.parametrize("ports", [(0, 1, 2), (0, 1, 2, 3)], ids=["three", "four"])
def test_room_player_quits_while_the_match_loads(backend: OnlineBackend,
                                                 dolphin: Callable[..., DolphinInstance],
                                                 gpu_backend: str, ports: tuple) -> None:
    """A room's game of 3-4 starts and the last player closes their Dolphin while the match
    loads (the setup decided, before the barrier): the others start the match without them."""
    test = f"quit-while-loading-{len(ports)}"
    import secrets
    users = [backend.create_user(f"rq{'abcd'[k]}", f"RQ{'ABCD'[k]}{'TF'[len(ports) - 3]}",
                                 email=f"roomq{k}-{secrets.token_hex(4)}@example.test")
             for k in range(len(ports))]
    gs = [_boot(dolphin, f"roomq{len(ports)}-{x}", backend, u, gpu_backend, test, "gameplay", artifacts=ART)
          for x, u in zip("abcd", users)]
    a, q = gs[0], gs[-1]
    _all(*[g.to_main_menu for g in gs])
    _all(*[g.to_online_page for g in gs])
    code = create_room(a)
    pick(a)
    for slot in ports[2:]:
        hand_to(a, PANEL_X[slot], -10.0)
        a.steps("tap A 8", "wait 30")
        until_view(a, lambda v, s=slot: v["slots"][s]["bits"] & ppom.SLOT_OPEN, f"slot {slot + 1} open")
    hand_to(a, -23.0, 10.5)
    _all(*[lambda g=g: to_join_room(g) for g in gs[1:]])
    for k, g in enumerate(gs[1:], 1):
        pick(g, right=2 * k)
    for g in gs:
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)
    for k, g in enumerate(gs[1:], 1):
        type_room_code(g, code)
        until_view(g, lambda v: v["flags"] & ppom.RF_IN, f"player {k + 1} in the room")
    until_view(a, lambda v: all(v["slots"][p]["bits"] & ppom.SLOT_TAKEN for p in ports), "all players")
    for g in gs:
        g.steps("wait 60")
        g.steps("tap START 8", "wait 10")
    # The quitter's game leaves the CSS for the match's loading, then its Dolphin is closed.
    _wait(lambda: q.scene() != CSS, 240, "the quitter's match loading")
    time.sleep(1.0)
    q.inst.stop()
    rest = gs[:-1]
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] in ("running", "error", "ended") for g in rest),
                    150, "the others' match running (or ended)")
    st = [online_set.gstatus(g.c) for g in rest]
    print("after the quit:", [(s["phase"], s.get("error"), s.get("match_ports")) for s in st])
    assert all(s["phase"] == "running" for s in st), [(s["phase"], s.get("error")) for s in st]
    time.sleep(5)
    for g in rest:
        g.shot("05-match-without-the-quitter")
    st = [online_set.gstatus(g.c) for g in rest]
    assert all(s["phase"] == "running" for s in st), [(s["phase"], s.get("error")) for s in st]
    assert len({s["current_frame"] > 120 for s in st}) == 1 and st[0]["current_frame"] > 120, st


def test_room_three_players_second_game_on_the_losers_pick(backend: OnlineBackend,
                                                           dolphin: Callable[..., DolphinInstance],
                                                           gpu_backend: str) -> None:
    """Prod, 2026-10-10: a three-player free-for-all room, game 1 played (P1 first, P2 second,
    P3 last), and the room's game 2 never started: all three ready, the server matched them, the
    host's session waited for P3's stage pick, and P3 never saw the stage select. Here the same
    order: P3 then P2 walk off in game 1; in game 2 P2 readies, then P1, then the loser P3, whose
    START must open the stage select; the pick is played."""
    test = "three-players-second-game"
    import secrets
    users = [backend.create_user(n, f"RT{'ABC'[k]}P", email=f"room2g{k}-{secrets.token_hex(4)}@example.test")
             for k, n in enumerate(["r2ga", "r2gb", "r2gc"])]
    a, b, c = gs = [_boot(dolphin, f"room2g-{x}", backend, u, gpu_backend, test, "gameplay", artifacts=ART)
                    for x, u in zip("abc", users)]
    _all(*[g.to_main_menu for g in gs])
    _all(*[g.to_online_page for g in gs])

    code = create_room(a)
    pick(a)
    hand_to(a, PANEL_X[2], -10.0)
    a.steps("tap A 8", "wait 30")
    until_view(a, lambda v: v["slots"][2]["bits"] & ppom.SLOT_OPEN, "slot 3 open")
    hand_to(a, -23.0, 10.5)
    _all(lambda: to_join_room(b), lambda: to_join_room(c))
    pick(b, right=2)
    pick(c, right=4)
    for g in gs:
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)
    for k, g in ((1, b), (2, c)):
        type_room_code(g, code)
        vk = until_view(g, lambda v: v["flags"] & ppom.RF_IN, f"player {k + 1} in the room")
        assert vk["local_port"] == k, vk
    until_view(a, lambda v: all(v["slots"][p]["bits"] & ppom.SLOT_TAKEN for p in range(3)), "all players")
    for g in gs:
        g.steps("wait 60")

    def running(game: int) -> list[dict[str, Any]]:
        online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] in ("running", "error", "ended") for g in gs),
                        240, f"room game {game} running on all")
        st = [online_set.gstatus(g.c) for g in gs]
        assert all(s["phase"] == "running" for s in st), [(s["phase"], s.get("error")) for s in st]
        return st

    def walk_off(g: Game, port: int) -> None:
        from ppharness import flows as F
        with contextlib.suppress(Exception):
            F.fight([F.Seat(g.c, port, 0, g.name)], 60 * 40, mode="selfdestruct", seed=f"2g{port}",
                    stop=lambda: online_set.gstatus(g.c)["phase"] != "running")

    def lobby_dump() -> str:
        out = []
        for g in gs:
            s = online_set.gstatus(g.c)
            out.append(f"{g.name}: phase {s.get('phase')} lobby {s.get('lobby')} "
                       f"peers {[{k: p.get(k) for k in ('slot', 'name', 'seen', 'left', 'confirmed', 'last_heard_ms', 'lock')} for p in s.get('peers', [])]} "
                       f"local {online_set.local(g.c)} lock {lock_of(g)} scene {g.scene()}")
        return "\n".join(out)

    game = room_view(a)["game"]
    for g in gs:
        g.steps("tap START 8", "wait 10")
    running(game)
    time.sleep(6)
    # P3 walks off, then P2: P1 wins, P3 is last (the next game's stage picker).
    import threading
    th = [threading.Thread(target=walk_off, args=(c, 2))]
    th[0].start()
    time.sleep(20)
    th.append(threading.Thread(target=walk_off, args=(b, 1)))
    th[1].start()
    for t in th:
        t.join(300)
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] != "running" for g in gs), 240, "game 1 to end")
    _wait(lambda: all(g.scene() == CSS for g in gs), 180, "all back on the room's CSS")
    for g in gs:
        until_view(g, lambda v: v["flags"] & ppom.RF_IN and v["status"] == 0 and v["game"] == game + 1,
                   "the room waiting for its next game", timeout=60)
    v = room_view(a)
    pickers = [i for i, s in enumerate(v["slots"]) if s["picks_stage"]]
    print("pickers after game 1", pickers, [room_view(g)["slots"][2]["picks_stage"] for g in gs])
    assert pickers == [2], v
    for g in gs:
        g.steps("wait 60")
        g.shot("06-back-in-the-room")

    # Game 2 in prod's order: P2, then P1, then the loser.
    b.steps("tap START 8", "wait 30")
    _wait(lambda: lock_of(b)["ready"], 30, "P2 locked in")
    a.steps("tap START 8", "wait 30")
    _wait(lambda: lock_of(a)["ready"], 30, "P1 locked in")
    c.steps("tap START 8", "wait 10")
    try:
        _wait(lambda: c.scene() == "scSelStage", 60, "the loser on the stage select")
    except AssertionError:
        for g in gs:
            g.shot("07-no-stage-select")
        raise AssertionError("the loser never reached the stage select\n" + lobby_dump())
    c.steps("wait 40")
    c.shot("07-stage-select")
    stage = online_set.STAGE_PICK
    B.sss_pick_stage(c.c, B.STAGE_KIND[stage], 0)
    try:
        st = running(game + 1)
    except AssertionError as e:
        raise AssertionError(f"{e}\n{lobby_dump()}")
    setups = [B.read_match_setup(g.c.read_mem) for g in gs]
    assert all(x == setups[0] for x in setups), setups
    assert setups[0].stage_kind == B.STAGE_KIND[stage], setups[0]
    for g in gs:
        g.shot("08-game-2")


@pytest.mark.parametrize("quits", [(1,), (1, 2)], ids=["one-quits", "the-last-quit-ends-it"])
def test_room_player_quits_with_lras(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                     gpu_backend: str, quits: tuple) -> None:
    """A free-for-all of three: P2 pauses (a held START: rooms have pause off, P+ pauses on a held
    START) and quits with L+R+A+START while P1 and P3 move. Only P2 leaves the match: the game
    resumes for P1 and P3 at once with P2's fighter out, P2's Dolphin leaves the session once the
    quit's frame is final and its game goes back to the room's CSS ("Waiting for the game to
    end"), and P1 and P3 play on without it (the same game on both, no mismatch). The game ends
    when P1 walks off: P3 wins, P2 is in the history as a player who left.
    the-last-quit-ends-it: then P3 quits too, which leaves only P1: P1 wins by Brawl's own game set
    and P3 stays in the session until it (its quit ended the game: quitStays), as P1 does."""
    test = "lras-" + ("one" if len(quits) == 1 else "two")
    import secrets
    import threading
    from ppharness import flows as F
    from ppharness.client import PadInput
    users = [backend.create_user(n, f"RL{'ABC'[k]}{'OT'[len(quits) - 1]}", email=f"roomlras{k}-{secrets.token_hex(4)}@example.test")
             for k, n in enumerate(["rla", "rlb", "rlc"])]
    gs = [_boot(dolphin, f"roomlras{len(quits)}-{x}", backend, u, gpu_backend, test, "gameplay", artifacts=ART)
          for x, u in zip("abc", users)]
    a = gs[0]
    _all(*[g.to_main_menu for g in gs])
    _all(*[g.to_online_page for g in gs])
    code = create_room(a)
    pick(a)
    hand_to(a, PANEL_X[2], -10.0)
    a.steps("tap A 8", "wait 30")
    until_view(a, lambda v: v["slots"][2]["bits"] & ppom.SLOT_OPEN, "slot 3 open")
    hand_to(a, -23.0, 10.5)
    _all(*[lambda g=g: to_join_room(g) for g in gs[1:]])
    for k, g in enumerate(gs[1:], 1):
        pick(g, right=2 * k)
    for g in gs:
        B.write_rules(g.c, stocks=2, minutes=4, items_off=True)
        ppom.allow_test_rules(g.c)
    for k, g in enumerate(gs[1:], 1):
        type_room_code(g, code)
        until_view(g, lambda v: v["flags"] & ppom.RF_IN, f"player {k + 1} in the room")
    until_view(a, lambda v: all(v["slots"][p]["bits"] & ppom.SLOT_TAKEN for p in range(3)), "all players")
    for g in gs:
        g.steps("wait 60")
    game = room_view(a)["game"]
    for g in gs:
        g.steps("tap START 8", "wait 10")
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] in ("running", "error", "ended") for g in gs),
                    240, "the room's game running on all")
    st = [online_set.gstatus(g.c) for g in gs]
    assert all(s["phase"] == "running" for s in st), [(s["phase"], s.get("error")) for s in st]
    time.sleep(4)

    def trail_of(players: list[Game]) -> list[tuple]:
        row = []
        for g in players:
            try:
                s = online_set.gstatus(g.c)
                row.append((g.name, online_set.scene(g.c), s["phase"], s.get("end_reason"),
                            s.get("current_frame"), s.get("local_quit_frame")))
            except Exception as e:  # noqa: BLE001
                row.append((g.name, "error", repr(e)))
        return row

    def stocks(g: Game) -> dict[int, int]:
        return {p.port: p.stocks for p in B.read_players(g.c.read_mem, max_entries=3)}

    walk = [PadInput(main=(40, 128), hold=7), PadInput(main=(216, 128), hold=7)]
    left: list[Game] = []
    for port in quits:
        q = gs[port]
        stay = [g for g in gs if g is not q and g not in left]
        for g in stay:
            g.c.pad_script(0, walk * 60)
        q.steps("hold START 90", "wait 20")
        q.shot(f"0{port}-paused")
        assert online_set.gstatus(q.c)["phase"] == "running"
        q.steps("hold L+R+A+START 20")
        if len(stay) > 1:
            # Only the quitter leaves: its game goes back to the room, the others play on.
            t0 = time.monotonic()
            while time.monotonic() - t0 < 30 and online_set.scene(q.c) != CSS:
                time.sleep(0.25)
            print(f"P{port + 1} quit:", trail_of(gs), [hex(g.debug_scratch()[10]) for g in gs])
            assert online_set.scene(q.c) == CSS, trail_of(gs)
            sq = online_set.gstatus(q.c)
            assert sq["end_reason"] == "quit left", sq["end_reason"]
            assert q.debug_scratch()[10] & 0x600000 == 0x600000, hex(q.debug_scratch()[10])
            frames = [online_set.gstatus(g.c)["current_frame"] for g in stay]
            time.sleep(4)
            st = [online_set.gstatus(g.c) for g in stay]
            assert all(s["phase"] == "running" for s in st), [(s["phase"], s.get("end_reason")) for s in st]
            assert all(s["current_frame"] > f + 120 for s, f in zip(st, frames)), (frames, st)
            for g, s in zip(stay, st):
                peer = next(p for p in s["peers"] if p["slot"] == port)
                assert peer["left"], (g.name, peer)
                assert online_set.session(g.c)["quit_ports"] & (1 << port), g.name
                assert stocks(g).get(port) == 0, (g.name, stocks(g))
                assert g.debug_scratch()[10] & 0x400000, hex(g.debug_scratch()[10])
                g.shot(f"0{port}-playing-on-without-P{port + 1}")
            # The quitter waits on the room's CSS for the others' game.
            v = q.c.call("rooms_status")["view"]
            in_game = [(sl["player"] or {}).get("in_game") for sl in v["slots"][:3]]
            print("quitter's room:", v["status"], repr(v["status_text"]), in_game)
            assert v["status_text"] == "Waiting for the game to end", v
            assert in_game == [g not in left and g is not q for g in gs], v
            q.shot(f"0{port}-quitter-back-in-the-room")
        else:
            # The last quit leaves one player in: Brawl's game set ends the game for everyone.
            online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] != "running" for g in stay + [q]), 60,
                            "the game set after the last quit")
            ends = [online_set.gstatus(g.c) for g in stay + [q]]
            print("last quit:", [(s["end_reason"], s["current_frame"]) for s in ends])
            assert [s["end_reason"] for s in ends] == ["game set", "game set"], ends
        left.append(q)

    stay = [g for g in gs if g not in left]
    if len(stay) == 2:
        # P1 walks off: P3 wins.
        th = threading.Thread(target=lambda: F.fight([F.Seat(a.c, 0, 0, a.name)], 60 * 60, mode="selfdestruct",
                                                     seed="lras", stop=lambda: online_set.gstatus(a.c)["phase"] != "running"))
        th.start()
        th.join(300)
        online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] != "running" for g in stay), 240, "the game to end")
    # The players still in the session at the end (the last quitter's too) compare their game.
    ended = stay + ([gs[quits[-1]]] if len(quits) == 2 else [])
    ends = [online_set.gstatus(g.c) for g in ended]
    assert all(s["end_reason"] == "game set" for s in ends), [s["end_reason"] for s in ends]
    limit = min(s["current_frame"] for s in ends) - online_set.CONFIRM_MARGIN
    cks = [{r[0]: r[1] for r in g.c.call("gprb_checksums", since=0)["rows"] if r[0] <= limit} for g in ended]
    common = sorted(set(cks[0]).intersection(*cks[1:]))
    bad = [f for f in common if len({ck[f] for ck in cks}) != 1]
    print(f"ended together: {[g.name for g in ended]}, frames {[s['current_frame'] for s in ends]}, "
          f"rollbacks {[s['rollbacks'] for s in ends]}, checksums compared {len(common)}, mismatches {len(bad)}")
    assert common and not bad, (len(common), bad[:5])
    _wait(lambda: all(g.scene() == CSS for g in gs), 180, "all back on the room's CSS")
    for g in gs:
        until_view(g, lambda v: v["flags"] & ppom.RF_IN and v["status"] == 0 and v["game"] == game + 1,
                   "the room waiting for its next game", timeout=60)
        g.steps("wait 60")
        g.shot("09-back-in-the-room")
    # The history: the winner first; every player who quit has left the game (not placed). Only
    # the players who saw the game end report it.
    winner = 0 if len(quits) == 2 else 2
    _wait(lambda: all((lambda r: r["reports_sent"] == 1 and r["pending_jobs"] == 0)(g.c.online_status()["ranked"])
                      for g in ended), 60, "the reports sent")
    m = backend._http("GET", "/v1/me/matches?mode=rooms", token=users[0].session_token)["matches"][0]
    print("history:", [(p["port"], p.get("place"), p.get("left")) for p in m["players"]])
    by_port = {p["port"] - 1: p for p in m["players"]}
    assert by_port[winner]["place"] == 1, m
    for port in quits:
        assert by_port[port]["place"] is None, m
    if len(quits) == 1:
        assert by_port[0]["place"] == 2, m


def _time_room(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str, test: str,
               minutes: int) -> tuple[list[Game], list[Any]]:
    """Three players in a free-for-all room on a Time ruleset (`minutes`, items off), its game
    running: the games (P1-P3 in port order) and their users."""
    import secrets
    users = [backend.create_user(n, f"T{test[-1].upper()}{'ABC'[k]}{'XYZ'[k]}", email=f"{n}-{secrets.token_hex(4)}@example.test")
             for k, n in enumerate([f"{test[-5:]}a", f"{test[-5:]}b", f"{test[-5:]}c"])]
    gs = [_boot(dolphin, f"{test}-{x}", backend, u, gpu_backend, test, "gameplay", artifacts=ART)
          for x, u in zip("abc", users)]
    a = gs[0]
    _all(*[g.to_main_menu for g in gs])
    _all(*[g.to_online_page for g in gs])
    ruleset = {"format": 1, "name": f"Time {minutes}", "stageChoice": "random",
               "rules": {"style": "time", "timeMinutes": minutes, "stocks": 3, "itemFrequency": 0}}
    rs = backend._http("POST", "/v1/rulesets", {"ruleset": ruleset}, token=users[0].session_token)["code"]
    rid = write_create(a, ruleset=rs)
    assert launcher_answer(a, rid)["result"] == "accepted"
    _wait(lambda: a.scene() == CSS, 60, "A on the room's CSS")
    code = until_view(a, lambda v: v["flags"] & ppom.RF_IN, "A in its room", timeout=60)["code"]
    pick(a)
    hand_to(a, PANEL_X[2], -10.0)
    a.steps("tap A 8", "wait 30")
    until_view(a, lambda v: v["slots"][2]["bits"] & ppom.SLOT_OPEN, "slot 3 open")
    hand_to(a, -23.0, 10.5)
    _all(*[lambda g=g: to_join_room(g) for g in gs[1:]])
    for k, g in enumerate(gs[1:], 1):
        pick(g, right=2 * k)
        type_room_code(g, code)
        until_view(g, lambda v: v["flags"] & ppom.RF_IN, f"player {k + 1} in the room")
    until_view(a, lambda v: all(v["slots"][p]["bits"] & ppom.SLOT_TAKEN for p in range(3)), "all players")
    for g in gs:
        g.steps("wait 60", "tap START 8", "wait 10")
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] in ("running", "error", "ended") for g in gs),
                    240, "the room's game running on all")
    st = [online_set.gstatus(g.c) for g in gs]
    assert all(s["phase"] == "running" for s in st), [(s["phase"], s.get("error")) for s in st]
    assert [room_view(g)["local_port"] for g in gs] == [0, 1, 2]
    assert B.read_match_setup(a.c.read_mem).players[0].stocks == -1   # a match on the clock
    return gs, users


def _fighter_out(g: Game, port: int) -> tuple[int, int]:
    """A port's fighter: (status kind, falls), the falls from its owner data (+0x30)."""
    entries = _u32(g, 0x80624780)
    for k in range(4):
        e = entries + k * 0x244
        if _u32(g, e + 0x58) == port:
            f = _u32(g, e + 0x34 + 8 * (g.c.read_mem(e + 0x0A, 1)[0] & 3))
            status = _u32(g, _u32(g, _u32(g, _u32(g, f + 0x60) + 0xD8) + 0x70) + 0x34) if f else -1
            return status, _u32(g, _u32(g, _u32(g, e + 0x28)) + 0x30)
    raise AssertionError(f"no fighter for port {port}")


def test_room_time_places_by_score(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                   gpu_backend: str) -> None:
    """A free-for-all of three on the clock (Time, 1 minute; bug report #599): P1 walks off once, P2
    three times, P3 never, and all three end on 0%. The places are the game's own, by score (P3,
    P1, P2), where the stocks (-1 for everyone) and the damage used to place all three first."""
    from ppharness import flows as F
    gs, users = _time_room(backend, dolphin, gpu_backend, "timeplaces", 1)
    setup = B.read_match_setup(gs[0].c.read_mem)
    falls = {0: 1, 1: 3}

    def walk_off(k: int) -> None:
        F.fight([F.Seat(gs[k].c, k, 0, gs[k].name)], 60 * 40, mode="selfdestruct", seed=k,
                stage_kind=setup.stage_kind, stop=lambda: _fighter_out(gs[k], k)[1] >= falls[k])

    _all(*[lambda k=k: walk_off(k) for k in falls])
    assert [_fighter_out(gs[0], p)[1] for p in range(3)] == [1, 3, 0]
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] != "running" for g in gs), 120, "time up")
    assert all(online_set.gstatus(g.c)["end_reason"] == "game set" for g in gs)
    _wait(lambda: all(g.scene() == CSS for g in gs), 180, "all back on the room's CSS")
    _wait(lambda: all((lambda r: r["reports_sent"] == 1 and r["pending_jobs"] == 0)(g.c.online_status()["ranked"])
                      for g in gs), 60, "the reports sent")
    m = backend._http("GET", "/v1/me/matches?mode=rooms", token=users[0].session_token)["matches"][0]
    places = {p["port"] - 1: p.get("place") for p in m["players"]}
    print("history:", places)
    assert places == {0: 2, 1: 3, 2: 1}, m


def test_room_time_quit(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """A free-for-all of three on the clock (Time; bug report #599): P2 quits with L+R+A+START.
    Its fighter leaves the stage for good (status 0x10B, no fall counted: on the clock a fighter
    comes back after every fall) and P1 and P3 play on. Then P3 quits, which would leave P1 alone:
    no game set comes before the time is up, so that quit ends the match for everyone, as a quit
    of two players does. Before, neither quit took the fighter out (the code looked only at
    fighters with stocks) and the game ran to its time limit."""
    from ppharness.client import PadInput
    gs, _ = _time_room(backend, dolphin, gpu_backend, "timequit", 3)
    time.sleep(4)
    walk = [PadInput(main=(40, 128), hold=7), PadInput(main=(216, 128), hold=7)]
    p1, p2, p3 = gs
    for g in (p1, p3):
        g.c.pad_script(0, walk * 60)
    p2.steps("hold START 90", "wait 20", "hold L+R+A+START 20")
    _wait(lambda: online_set.scene(p2.c) == CSS, 30, "the quitter back on the room's CSS")
    assert online_set.gstatus(p2.c)["end_reason"] == "quit left"
    frames = [online_set.gstatus(g.c)["current_frame"] for g in (p1, p3)]
    seen = []
    for _ in range(6):
        time.sleep(1)
        seen.append([_fighter_out(g, 1) for g in (p1, p3)])
    print("P2's fighter on P1 and P3 (status, falls):", seen)
    assert all(x == (0x10B, 0) for row in seen for x in row), seen
    st = [online_set.gstatus(g.c) for g in (p1, p3)]
    assert all(s["phase"] == "running" for s in st), st
    assert all(s["current_frame"] > f + 300 for s, f in zip(st, frames)), (frames, st)
    p1.shot("01-playing-on-without-P2")
    p1.c.pad_script(0, walk * 60)
    p3.steps("hold START 90", "wait 20", "hold L+R+A+START 20")
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] != "running" for g in (p1, p3)), 60,
                    "the match ended by the last quit")
    ends = [online_set.gstatus(g.c) for g in (p1, p3)]
    print("the last quit:", [(s["end_reason"], s["current_frame"]) for s in ends])
    assert [s["end_reason"] for s in ends] == ["quit", "quit"], ends
    assert ends[0]["current_frame"] < 60 * 60 * 2, ends
    _wait(lambda: all(g.scene() == CSS for g in gs), 180, "all back on the room's CSS")


# The plugin's own statics, from the link map beside the plugin under test (PPOnlineMain.map):
# the plugin module (REL 20560) and its .bss as the OS module list has it once linked.
def _plugin_bss_symbol(g: Game, name: str) -> int:
    from test_online_game import PLUGIN
    lines = ppharness_paths.plugin_map(PLUGIN).read_text(errors="replace").splitlines()
    section, off = "", None
    for line in lines:
        f = line.split()
        if len(f) == 5 and f[4].startswith("."):
            section = f[4]
        elif len(f) == 5 and f[4] == name:
            assert section == ".bss", (name, section)
            off = int(f[0], 16)
    assert off is not None, name
    import struct
    p, seen = _u32(g, 0x800030C8), set()
    while p and p not in seen:
        seen.add(p)
        h = g.c.read_mem(p, 0x40)
        mid, nxt, _prv, nsec, secoff = struct.unpack_from(">5I", h, 0)
        bss_size = struct.unpack_from(">I", h, 0x20)[0]
        if mid == 20560:
            secs = g.c.read_mem(secoff, 8 * nsec)
            for i in range(nsec):
                a, size = struct.unpack_from(">II", secs, 8 * i)
                if size == bss_size and a and not a & 1:
                    return a + off
            raise AssertionError("no .bss in the plugin module")
        p = nxt
    raise AssertionError("no plugin module")


def name_places(g: Game) -> dict[int, float]:
    """The places the match HUD keeps for the names under the damage (match_hud.cpp s_restX),
    by port, for the ports it has one for."""
    import struct
    rest = g.c.read_mem(_plugin_bss_symbol(g, "s_rest__8MatchHud"), 1)[0]
    xs = struct.unpack(">4f", g.c.read_mem(_plugin_bss_symbol(g, "s_restX__8MatchHud"), 16))
    return {p: xs[p] for p in range(4) if rest >> p & 1}


def damage_digits_x(g: Game, port: int) -> float | None:
    """A port's damage digits' x as the match HUD reads it (match_hud.cpp livePanelX), 640 wide."""
    import struct
    try:
        ifp = _u32(g, _u32(g, 0x805A02D0) + 0x4C + 4 * port)
        mtx = _u32(g, _u32(g, _u32(g, ifp + 0x30) + 0xC) + 0xEC)
        return 279.7 + struct.unpack(">f", g.c.read_mem(mtx + 0xC, 4))[0] * 7.688
    except Exception:
        return None


def test_room_runback_restarts_for_everyone(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                            gpu_backend: str) -> None:
    """A free-for-all of three without a set: P2 pauses and holds L+R+A+Y+START (P+'s salty
    runback). The same match starts again for all three (the user's, 2026-10-13), not only P2
    leaving as after a plain quit: the session sets it up on every machine and the room's game
    goes on in it. The runback's match is the same game on all three (no checksum differs).
    P3 walks off just before the pause, so the runback comes while P3's damage digits are off to
    the side: the names under the damage are still under each panel in the runback's match (bug
    report #198: a name at the left of the screen for the whole match)."""
    import secrets
    from ppharness.client import PadInput
    test = "room-runback-three"
    users = [backend.create_user(n, f"RT{'ABC'[k]}H", email=f"roomrb{k}-{secrets.token_hex(4)}@example.test")
             for k, n in enumerate(["rra", "rrb", "rrc"])]
    gs = [_boot(dolphin, f"roomrb3-{x}", backend, u, gpu_backend, test, "gameplay", artifacts=ART)
          for x, u in zip("abc", users)]
    a = gs[0]
    _all(*[g.to_main_menu for g in gs])
    _all(*[g.to_online_page for g in gs])
    code = create_room(a)
    pick(a)
    hand_to(a, PANEL_X[2], -10.0)
    a.steps("tap A 8", "wait 30")
    until_view(a, lambda v: v["slots"][2]["bits"] & ppom.SLOT_OPEN, "slot 3 open")
    hand_to(a, -23.0, 10.5)
    _all(*[lambda g=g: to_join_room(g) for g in gs[1:]])
    for k, g in enumerate(gs[1:], 1):
        pick(g, right=2 * k)
    for g in gs:
        B.write_rules(g.c, stocks=4, minutes=8, items_off=True)
        ppom.allow_test_rules(g.c)
    for k, g in enumerate(gs[1:], 1):
        type_room_code(g, code)
        until_view(g, lambda v: v["flags"] & ppom.RF_IN, f"player {k + 1} in the room")
    until_view(a, lambda v: all(v["slots"][p]["bits"] & ppom.SLOT_TAKEN for p in range(3)), "all players")
    for g in gs:
        g.steps("wait 60")
    for g in gs:
        g.steps("tap START 8", "wait 10")
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] in ("running", "error", "ended") for g in gs),
                    240, "the room's game running on all")
    st = [online_set.gstatus(g.c) for g in gs]
    assert all(s["phase"] == "running" for s in st), [(s["phase"], s.get("error")) for s in st]
    first = st[0]["match_index"]
    setup = B.read_match_setup(a.c.read_mem)
    time.sleep(4)
    places = [name_places(g) for g in gs]
    print("name places, game 1:", places)
    def same(x: dict, y: dict) -> bool:
        return sorted(x) == sorted(y) and all(abs(x[k] - y[k]) < 0.5 for k in x)
    assert all(sorted(pl) == [0, 1, 2] and same(pl, places[0]) for pl in places), places

    walk = [PadInput(main=(40, 128), hold=7), PadInput(main=(216, 128), hold=7)]
    q = gs[1]
    # P3 walks off; P2 pauses as soon as P3's damage digits have left their place (they fly off
    # at the KO and come back at the respawn): bug #198's salty runback.
    from ppharness import flows as F

    def p3_stocks() -> int:
        return next((p.stocks for p in B.read_players(gs[2].c.read_mem) if p.port == 2), 4)

    def p3_digits_away() -> bool:
        x = damage_digits_x(q, 2)
        return x is not None and abs(x - places[0][2]) > 20
    gs[0].c.pad_script(0, walk * 60)
    F.fight([F.Seat(gs[2].c, 2, 0, gs[2].name)], 60 * 20, mode="selfdestruct", seed="rb198",
            stop=p3_digits_away)
    q.steps("hold START 90", "wait 20")
    assert p3_stocks() == 3, "P3 did not walk off"
    off = damage_digits_x(q, 2)
    print(f"P3's damage digits at the pause: {off} (its name's place {places[0][2]})")
    assert off is not None and abs(off - places[0][2]) > 20, ("paused after P3's respawn", off)
    assert online_set.gstatus(q.c)["phase"] == "running"
    # Held past the session's end (the game stays paused until then), not into the next match.
    q.steps("hold L+R+A+Y+START 90")
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" and
                                online_set.gstatus(g.c)["match_index"] == first + 1 for g in gs),
                    90, "the same match again on all three")
    for g in gs:
        g.c.pad_script(0, walk * 60)
    time.sleep(6)
    again = [name_places(g) for g in gs]
    print("name places, the runback's match:", again)
    assert all(same(x, y) for x, y in zip(again, places)), (again, places)
    for g in gs:
        g.shot("01-runback-for-everyone")
        sc = g.debug_scratch()[10]
        assert sc & 0x1000000 and sc & 0xFF == 0x1B, (g.name, hex(sc))   # marked a runback, straight in
        assert not sc & 0x400000, (g.name, "taken as a player's own quit", hex(sc))
        assert B.read_match_setup(g.c.read_mem) == setup, (g.name, "a different match")
        log = g.inst.log.read()
        assert log.count("the last game again (runback)") == 1, g.name
        assert "game run back: the session plays it again" in log, g.name
        assert online_set.session(g.c)["quit_ports"] == 0, g.name
        s = online_set.gstatus(g.c)
        assert s["phase"] == "running" and not any(p["left"] for p in s["peers"]), (g.name, s["peers"])
    ends = [online_set.gstatus(g.c) for g in gs]
    limit = min(s["current_frame"] for s in ends) - online_set.CONFIRM_MARGIN
    cks = [{r[0]: r[1] for r in g.c.call("gprb_checksums", since=0)["rows"] if r[0] <= limit} for g in gs]
    common = sorted(set(cks[0]).intersection(*cks[1:]))
    bad = [f for f in common if len({ck[f] for ck in cks}) != 1]
    print(f"runback match: frames {[s['current_frame'] for s in ends]}, checksums compared {len(common)}, "
          f"mismatches {len(bad)}")
    assert common and not bad, (len(common), bad[:5])



# Crossplay (docs/design/brawl-online-core.md §10.2): rooms with EmissaryRecomp players,
# against a Dolphin (vs_dolphin) and against each other (vs_recomp). PPHARNESS_RECOMP names the build.
@pytest.mark.slow
@crossplay.VARIANTS
def test_room_crossplay(variant: str, backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                        gpu_backend: str, monkeypatch: pytest.MonkeyPatch) -> None:
    """Two players through a room's games: create, join by code, ready, play, the next game."""
    crossplay.run(variant, "room-b$", "room-[ab]$", monkeypatch, backend, dolphin,
                  lambda d: test_room_two_players_through_the_game(backend, d, gpu_backend))


@pytest.mark.slow
@crossplay.VARIANTS
def test_room_teams_crossplay(variant: str, backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                              gpu_backend: str, monkeypatch: pytest.MonkeyPatch) -> None:
    """Three players, Teams, a costume, joins by code (B the recomp)."""
    crossplay.run(variant, "room3-b$", "room3-[abc]$", monkeypatch, backend, dolphin,
                  lambda d: test_room_three_players_teams(backend, d, gpu_backend))


@pytest.mark.slow
@crossplay.VARIANTS
def test_room_launcher_jump_crossplay(variant: str, backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                      gpu_backend: str, monkeypatch: pytest.MonkeyPatch) -> None:
    """The launcher's room join handed to a running game."""
    crossplay.run(variant, "room-lb$", "room-l[ab]$", monkeypatch, backend, dolphin,
                  lambda d: test_room_launcher_jump(backend, d, gpu_backend), game_reports=False,
                  mm_engines=False, sessions=False)


@pytest.mark.slow
@crossplay.VARIANTS
def test_direct_invite_crossplay(variant: str, backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                 gpu_backend: str, monkeypatch: pytest.MonkeyPatch) -> None:
    """The launcher's Direct invite handed to both running games (the "record" backend: no game)."""
    crossplay.run(variant, "dinv-b$", "dinv-[ab]$", monkeypatch, backend, dolphin,
                  lambda d: test_direct_invite_from_the_launcher(backend, d, gpu_backend), game_reports=False,
                  mm_engines=False, sessions=False)


@pytest.mark.slow
@crossplay.VARIANTS
def test_room_lras_crossplay(variant: str, backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                             gpu_backend: str, monkeypatch: pytest.MonkeyPatch) -> None:
    """Three in a free-for-all, P2 (the recomp) quits with L+R+A+START, the others play on. The
    quitter reports no game, so against Dolphins no report names the recomp."""
    crossplay.run(variant, "roomlras1-b$", "roomlras1-[abc]$", monkeypatch, backend, dolphin,
                  lambda d: test_room_player_quits_with_lras(backend, d, gpu_backend, (1,)),
                  game_reports=variant == "vs_recomp")


@pytest.mark.slow
@crossplay.SOLO
def test_play_buttons_recomp(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str,
                             monkeypatch: pytest.MonkeyPatch) -> None:
    """Home's Play ranked / Play unranked handed to a running EmissaryRecomp."""
    crossplay.solo(monkeypatch, "play-a$", dolphin, lambda d: test_play_buttons_from_the_launcher(backend, d, gpu_backend))

