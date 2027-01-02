"""Settings > Game > Results Screen (`[Online] ResultsScreen`, off by default): Brawl's results screen
after this player's online matches, in every mode (docs/game-code.md, "Results screen").

Only the players with the setting see it. The others are back on the character select at once, as
always, and see who is still in results: on the status line, and on that player's panel in a room.
The next game waits for them, and the screen leaves by itself.

Instances are named ``results-*``. Screenshots: run/artifacts/game-code/results/<test>/<player>/.
"""
from __future__ import annotations

import contextlib
import struct
import threading
import time
from typing import Any, Callable

import pytest

from ppharness import brawl as B
from ppharness import flows as F
from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance

from test_online import _wait
from test_online_game import (CMD_GET_MATCH_STATE, ROOT, Game, _boot, _both, _connected_direct,  # noqa: F401
                              _peer_shown, backend)
from test_online_ranked import _both_on, _ranked, _search_ranked
from test_online_unranked import _search_unranked
from test_room_sets import BO3, play_steps, rooms
from test_rooms_game import (CSS, PANEL_X, _all, create_room, hand_to, launcher_answer, lock_of, pick, room_view,
                             status_line, to_join_room, type_room_code, until_view, write_create)
from test_twos import _lobby, _play, _ready, _search, _to_party_css
import online_set  # noqa: E402
import ppom  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu, pytest.mark.slow]

ART = ROOT / "run" / "artifacts" / "game-code" / "results"
ON = {"Online": {"ResultsScreen": True}}
RESULTS = "scVsResult"


def results_of(g: Game) -> tuple[int, int]:
    """LOCAL.results and LOCAL.resultsPorts: this player on theirs, and who else is (bits)."""
    b = g.c.read_mem(online_set.block(g.c).local + ppom.L_RESULTS, 2)
    return b[0], b[1]


def on_results(g: Game, others: list[Game]) -> None:
    """`g` on the results screen with the match's results, the others on the CSS and told of it."""
    online_set.wait(lambda: g.scene() == RESULTS, 60, f"{g.name}: the results screen")
    assert results_of(g)[0] == 1
    _wait(lambda: all(o.scene() == CSS for o in others), 60, "the others on the CSS")
    for o in others:
        assert results_of(o)[0] == 0, o.name


def told(others: list[Game], ports: int, what: str) -> None:
    for o in others:
        _wait(lambda o=o: results_of(o)[1] == ports, 15, f"{o.name}: {what} ({ports:#x}, has {results_of(o)[1]:#x})")


def css_line_says(g: Game, text: str) -> bool:
    """The CSS's status line outside rooms: the plugin keeps it in its .bss (online_menu.cpp s.status),
    the only place with the whole sentence."""
    u32 = lambda a: struct.unpack(">I", g.c.read_mem(a, 4))[0]   # noqa: E731
    p = u32(0x800030C8)   # the linked modules
    for _ in range(64):
        assert p, "no plugin module"
        h = g.c.read_mem(p, 0x40)
        mid, nxt, _prv, nsec, secoff = struct.unpack_from(">5I", h, 0)
        if mid == 20560:
            size = struct.unpack_from(">I", h, 0x20)[0]
            for i in range(nsec):
                a, n = struct.unpack(">II", g.c.read_mem(secoff + 8 * i, 8))
                if n == size and a and not a & 1:
                    bss = b"".join(g.c.read_mem(a + k, min(0x8000, n - k)) for k in range(0, n, 0x8000))
                    return text.encode() + b"\0" in bss
        p = nxt
    raise AssertionError("no .bss in the plugin module")


def press_through(g: Game) -> float:
    """A, as a player does, until the results screen is gone: how many seconds it took."""
    t0 = time.monotonic()
    while g.scene() == RESULTS:
        assert time.monotonic() - t0 < 25, f"{g.name}: A does not leave the results screen"
        g.steps("tap A 6", "wait 24")
    _wait(lambda: g.scene() == CSS, 60, f"{g.name}: back on the CSS")
    took = time.monotonic() - t0
    print(f"{g.name}: left the results screen by A after {took:.1f} s")
    return took


def rules(*gs: Game) -> None:
    for g in gs:
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)


def in_sync(rep: dict[str, Any]) -> None:
    assert rep["checksums"]["mismatches"] == 0 and rep["checksums"]["compared"] > 100, rep


def port_bit(g: Game) -> int:
    return 1 << online_set.local(g.c)["local_port"]


def test_direct(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """Direct, A with the setting and B without: A's results screen while B is on the CSS, locked in
    and told who it waits for; A leaves it with A, and game 2 is played. Then both are on the CSS
    as without the setting."""
    a, b, _ua, _ub = _connected_direct(backend, dolphin, gpu_backend, "results-direct", ("rsda", "rsdb"), stocks=1,
                                       dolphin_ini=(ON, None), inst_names=("results-da", "results-db"))
    assert online_set.local(a.c)["codes"] & ppom.CODE_RESULTS_SCREEN
    assert not online_set.local(b.c)["codes"] & ppom.CODE_RESULTS_SCREEN
    in_sync(online_set.play_game([a, b], 1, winner=a))
    on_results(a, [b])
    told([b], port_bit(a), "A in results")
    line = f"{a.name} is in results"
    # In turns with B's own line until B is locked in, then all the time.
    _wait(lambda: css_line_says(b, line), 15, "B's line with A in results")
    b.shot("01-opponent-in-results")
    _wait(lambda: css_line_says(b, "Press START to lock in"), 15, "B's own line in turns with it")
    b.steps("tap START 8", "wait 30")
    _wait(lambda: css_line_says(b, line), 15, "B's line, locked in")
    b.shot("02-locked-in")
    assert a.scene() == RESULTS
    a.shot("01-results")
    press_through(a)
    told([b], 0, "A out of results")
    _wait(lambda: not css_line_says(b, line), 15, "B's line without A in results")
    for g in (a, b):
        st = g.c.mm_status()
        assert st["state"] == "connection_success" and not online_set.local(g.c)["disconnected"], st
    a.steps("wait 60")
    a.shot("03-back-on-css")
    # B is locked in already: A's START is what game 2 waits for.
    a.steps("tap START 8", "wait 30")
    in_sync(online_set.play_game([a, b], 2, winner=b))


def test_unranked(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """Unranked, both with the setting: both on the results screen at once, nobody presses anything,
    both leave by themselves and are still connected."""
    users = [backend.create_user(n, n.upper()) for n in ("rsua", "rsub")]
    a, b = [_boot(dolphin, f"results-u{x}", backend, u, gpu_backend, "results-unranked", "gameplay", dolphin_ini=ON)
            for x, u in zip("ab", users)]
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("unranked"), lambda: b.to_css("unranked"))
    rules(a, b)
    _search_unranked(a)
    time.sleep(2.2)  # the server takes one ticket per account per 2 s
    _search_unranked(b)
    _peer_shown(a, users[1])
    _peer_shown(b, users[0])
    in_sync(online_set.play_game([a, b], 1))
    _wait(lambda: a.scene() == RESULTS and b.scene() == RESULTS, 60, "both on the results screen")
    t0 = time.monotonic()
    _wait(lambda: a.scene() == CSS and b.scene() == CSS, 75, "both back by themselves")
    took = time.monotonic() - t0
    print(f"both left by themselves after {took:.1f} s")
    assert took > 15, "nobody pressed anything"
    told([a, b], 0, "nobody in results")
    online_set.back_on_css([a, b], 1)
    for g in (a, b):
        g.c.mm_cancel()


def _ffa_room(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str, test: str,
              with_results: int) -> list[Game]:
    """Three players in a room (free-for-all, 1 stock); `with_results` (bits) have the setting."""
    import secrets
    users = [backend.create_user(f"rsr{x}", f"RS{x.upper()}", email=f"results{x}-{secrets.token_hex(4)}@example.test")
             for x in "abc"]
    gs = [_boot(dolphin, f"results-r{x}", backend, u, gpu_backend, test, "gameplay", artifacts=ART,
                dolphin_ini=ON if with_results >> i & 1 else None) for i, (x, u) in enumerate(zip("abc", users))]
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
    rules(*gs)
    for k, g in ((1, b), (2, c)):
        type_room_code(g, code)
        until_view(g, lambda v: v["flags"] & ppom.RF_IN, f"player {k + 1} in the room")
    until_view(a, lambda v: all(v["slots"][p]["bits"] & ppom.SLOT_TAKEN for p in range(3)), "all players")
    for g in gs:
        g.steps("wait 60")
    return gs


def _running(gs: list[Game], what: str) -> None:
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] in ("running", "error", "ended") for g in gs), 240, what)
    st = [online_set.gstatus(g.c) for g in gs]
    assert all(s["phase"] == "running" for s in st), [(s["phase"], s.get("error")) for s in st]


def _walk_off(gs: list[Game], port: int) -> None:
    g = gs[port]
    with contextlib.suppress(Exception):
        F.fight([F.Seat(g.c, port, 0, g.name)], 60 * 40, mode="selfdestruct", seed=f"rs{port}",
                stop=lambda: online_set.gstatus(g.c)["phase"] != "running")


def test_room_of_three(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """A three-player free-for-all room, B and C with the setting. A, the host, is back in the room at
    once: B's and C's panels say RESULTS and the line who the room waits for. C leaves with A; B does
    nothing, stays a member of the room all the same, and comes back by itself. Then game 2 starts."""
    a, b, c = gs = _ffa_room(backend, dolphin, gpu_backend, "room-of-three", 0b110)
    game = room_view(a)["game"]
    for g in gs:
        g.steps("tap START 8", "wait 10")
    _running(gs, "room game 1 running on all")
    time.sleep(6)
    th = [threading.Thread(target=_walk_off, args=(gs, 2)), threading.Thread(target=_walk_off, args=(gs, 1))]
    th[0].start()
    time.sleep(12)
    th[1].start()
    for t in th:
        t.join(300)
    _wait(lambda: b.scene() == RESULTS and c.scene() == RESULTS and a.scene() == CSS, 120, "B and C on results, A in the room")
    t0 = time.monotonic()
    v = until_view(a, lambda v: v["flags"] & ppom.RF_IN and v["status"] == 0 and v["game"] == game + 1, "the room free", 30)
    told([a], 0b110, "B and C in results")
    a.steps("wait 40")
    a.shot("01-two-in-results")
    a.steps("tap START 8", "wait 30")
    _wait(lambda: lock_of(a)["ready"], 30, "A ready")
    # (the server names one and counts the rest where both do not fit)
    _wait(lambda: status_line(a) == f"Waiting on: {b.name} (results) +1", 15, f"A's line, now {status_line(a)!r}")
    a.shot("02-ready-and-waiting")
    c.shot("01-results")
    press_through(c)
    told([a, c], 0b010, "only B in results")
    _wait(lambda: status_line(a) == f"Waiting on: {b.name} (results), {c.name}", 15, f"A's line, now {status_line(a)!r}")
    c.steps("wait 40")
    a.shot("03-one-in-results")
    c.shot("02-one-in-results")
    # B does nothing: still in the room (not taken for away), and back by itself.
    while b.scene() == RESULTS:
        assert time.monotonic() - t0 < 60, "the results screen does not leave by itself"
        assert room_view(a)["slots"][1]["bits"] & ppom.SLOT_TAKEN, "B was put out of the room"
        time.sleep(0.5)
    print(f"B left by itself after {time.monotonic() - t0:.1f} s")
    _wait(lambda: b.scene() == CSS, 60, "B back on the CSS")
    told(gs, 0, "nobody in results")
    for g in gs:
        v = until_view(g, lambda v: v["flags"] & ppom.RF_IN, "still in the room")
        assert all(v["slots"][p]["bits"] & ppom.SLOT_TAKEN for p in range(3)), v
    b.steps("wait 60")
    b.shot("01-back-in-the-room")
    for g in (b, c):
        g.press_until("START", lambda g=g: lock_of(g)["ready"] or g.scene() != CSS, f"{g.name} ready")
    # The last of game 1 picks the stage (the room's rule).
    _wait(lambda: any(g.scene() == "scSelStage" for g in gs), 60, "the stage select")
    picker = next(g for g in gs if g.scene() == "scSelStage")
    picker.steps("wait 40")
    B.sss_pick_stage(picker.c, B.STAGE_KIND[online_set.STAGE_PICK], 0)
    _running(gs, "room game 2 running on all")
    for g in gs:
        g.c.mm_cancel()


def _play_set(a: Game, b: Game, score: Callable[[], list[int]], over: Callable[[], bool],
              line: str | None = None) -> int:
    """The games of a Bo3 whose first stage select is up, A with the results screen and leaving it
    with A after each game: how many were played. `line`: what B's status line says meanwhile, but for
    the last game."""
    players, game = [a, b], 1
    while True:
        play_steps(players, game)
        in_sync(online_set.play_game(players, game))
        on_results(a, [b])
        if line:   # (the set over, B waits for nobody and its line is the set's outcome)
            said = _wait(lambda: "line" if css_line_says(b, line) else "over" if over() else None, 15, f"B's line: {line}")
            assert said == "line" or game > 1, "the set over after one game"
        else:
            b.steps("wait 20")
        b.shot(f"g{game}-opponent-in-results")
        _wait(lambda: sum(score()) >= game, 30, f"game {game} counted")
        press_through(a)
        if over():
            return game
        game += 1
        assert game <= 3, score()
        _both_on(players, "scSelStage", f"game {game}: both on the stage select")


def test_ranked(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """A Ranked set, A with the setting: a results screen after each game, the steps of the next game
    go on, the set ends and is rated for both. B plays with Ranked Opponent: Blind, whose line does
    not give A's name away."""
    users = [backend.create_user(n, n.upper()) for n in ("rska", "rskb")]
    a, b = [_boot(dolphin, f"results-k{x}", backend, u, gpu_backend, "results-ranked", "gameplay", dolphin_ini=ini)
            for x, u, ini in zip("ab", users, (ON, {"Online": {"RankedOpponent": "Blind"}}))]
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("ranked"), lambda: b.to_css("ranked"))
    rules(a, b)
    _search_ranked(a)
    _search_ranked(b)
    _peer_shown(a, users[1])
    _wait(lambda: (lambda r: r["cmd"] == CMD_GET_MATCH_STATE and r["mm_state"] == 4
                   and r["peer_name"] == "????")(b.response()), 60, "B told about ????")
    _both_on([a, b], "scSelStage", "game 1: both on the stage select")
    n = _play_set(a, b, lambda: _ranked(b)["wins"], lambda: _ranked(b)["set_over"],
                  "???? is in results")
    for g in (a, b):
        r = _wait(lambda g=g: (lambda r: r if r["change"] is not None else None)(_ranked(g)), 60, f"{g.name}: the rating")
        assert r["last_status"] == "COMPLETE" and r["reports_sent"] == n and not r["left_reported"], r
        assert r["reports_failed"] == 0, r
        g.steps("wait 60")
        g.shot("09-after-the-set")


def test_room_set(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """A room's Bo3 (tournament sets are played this way), A with the setting."""
    users = [backend.create_user(n, n.upper()) for n in ("rssa", "rssb")]
    a, b = players = [_boot(dolphin, f"results-s{x}", backend, u, gpu_backend, "room-set", "gameplay", artifacts=ART,
                            dolphin_ini=ON if x == "a" else None) for x, u in zip("ab", users)]
    _all(a.to_main_menu, b.to_main_menu)
    _all(a.to_online_page, b.to_online_page)
    code = backend._http("POST", "/v1/rulesets", {"ruleset": BO3}, token=users[0].session_token)["code"]
    assert launcher_answer(a, write_create(a, ruleset=code))["result"] == "accepted"
    _wait(lambda: a.scene() == CSS, 60, "A on the room's CSS")
    room = until_view(a, lambda v: v["flags"] & ppom.RF_IN, "A in its room", timeout=60)["code"]
    to_join_room(b)
    pick(a)
    pick(b, right=2)
    type_room_code(b, room)
    until_view(b, lambda v: v["flags"] & ppom.RF_IN, "B in the room")
    for g in players:
        _wait(lambda g=g: rooms(g).get("ruleset", {}).get("code") == code, 30, f"{g.name}: the room's ruleset")
    b.steps("wait 50")
    a.steps("tap START 8", "wait 40")
    b.steps("tap START 8", "wait 10")
    online_set.wait(lambda: all(g.scene() == "scSelStage" for g in players), 120, "game 1: both on the stage select")
    _play_set(a, b, lambda: (rooms(b).get("set") or {}).get("score") or [0],
              lambda: bool((rooms(b).get("set") or {}).get("finished")))
    _wait(lambda: not any(rooms(g)["room_game"]["active"] for g in players), 120, "the set's session over")
    for g in players:
        v = until_view(g, lambda v: v["flags"] & ppom.RF_IN, "still in the room")
        assert all(v["slots"][p]["bits"] & ppom.SLOT_TAKEN for p in (0, 1)), v
        g.steps("wait 60")
        g.shot("09-after-the-set")


@pytest.mark.pplus_only("The 2v2 queue")
def test_twos(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """The 2v2 queue, A with the setting: the other three are told, A's ready-up time is not used up
    by the screen, and game 2 is played by the same four."""
    import secrets
    users = [backend.create_user(f"rst{x}", f"RT{x.upper()}", email=f"resultst{x}-{secrets.token_hex(4)}@example.test")
             for x in "abcd"]
    gs = [_boot(dolphin, f"results-t{x}", backend, u, gpu_backend, "twos", "gameplay", artifacts=ART,
                dolphin_ini=ON if x == "a" else None) for x, u in zip("abcd", users)]
    _all(*[g.to_main_menu for g in gs])
    _all(*[g.to_online_page for g in gs])
    for g in gs:
        _to_party_css(g)
    for g in gs:
        _search(g)
    a, rest = gs[0], gs[1:]
    _lobby(gs, 1)
    for g in gs:
        _ready(g, 1)
    _play(gs, 1)
    on_results(a, rest)
    told(rest, port_bit(a), "A in results")
    for g in rest[:2]:
        _ready(g, 2)
        g.steps("wait 20")
        g.shot("01-one-in-results")
    a.shot("01-results")
    _wait(lambda: a.scene() == CSS, 45, "A back by itself")
    left = a.c.read_mem(online_set.block(a.c).local + ppom.L_READY_SECONDS, 1)[0]
    print(f"A is back with {left} s to ready up")
    assert left >= 10
    told(rest, 0, "nobody in results")
    for g in (rest[2], a):
        _ready(g, 2)
    _play(gs, 2)
    for g in gs:
        g.c.mm_cancel()
