"""Unranked from the game's own menus, end to end, under the gameplay-only session, and the
server's stage lists in Direct.

Two instances, each with its own ``user.json`` and its own copy of the SD card with our plugin
(``game-code`` ``pponline`` ``7ca3a7e`` or later, PPOM v3), are driven with controller input only:
main menu -> PLAY ONLINE -> WITH ANYONE, which opens Brawl's Wi-Fi OPTIONS page with the two
buttons "Unranked" / "Ranked" (docs/game-code.md section 6) -> Unranked -> a character -> START.
The plugin posts ``FIND_OPPONENT mode=1`` through the PPOM mailbox, Dolphin's matchmaking client
sends Slippi's Unranked ``create-ticket`` (``connectCode: []``) to our ``mm``, which pairs the two
strangers from its Unranked queue and answers with the mode's stage list. The stage lists here
are a test ruleset with two stages, so a stage from one cannot come from Dolphin's built-in P+
legal list. Unranked: both games of the set are drawn from it, without repeating a stage (Slippi's
stage pool). Direct: game 1 is drawn from it, and the loser's pick for game 2 is played even
though it is not in the list (Slippi does not restrict Direct's stage select).

Instances are named ``unr-*`` (``ppharness clean --prefix unr-``). Screenshots go to
``run/artifacts/game-bridge/<test>/``. Needs what ``test_online_game.py`` needs: the real Dolphin
build, a working video backend, the built plugin and the server binaries plus Postgres.
"""

from __future__ import annotations

import json
import re
import time
from pathlib import Path
from typing import Any, Callable, Iterator

import pytest

from ppharness import paths
from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance

from test_online import _make_backend, _wait
from ppharness.client import PadInput
from test_online_game import (CMD_GET_MATCH_STATE, Game, _boot, _both, _connected_direct,
                              _confirmed_checksums, _find_logged, _peer_shown, online_set, ppom)
from ppharness import brawl as B
from test_online_ranked import _paused
from ppharness import crossplay

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu]

ROOT = paths.workspace_root()
# Smashville, Dream Land (srStageKind). The repository's ruleset has P+'s 15 legal stages; this
# test's has two, so where the stage came from is visible.
UNRANKED_STAGES = [0x21, 0x2D]
# Direct's list for this test: two stages again, without Final Destination, which the loser
# picks for game 2 (online_set.STAGE_PICK).
DIRECT_STAGES = [0x21, 0x2D]
# Long enough for the pairing test (the second player searches seconds after the first), short
# enough for the expiry test.
TICKET_TTL_SECS = 20
# server/crates/mm/src/messages.rs NO_OPPONENT: two lines on the status line
TIMEOUT_ERROR = "No opponent in range\nTry making a room"


def _backend(tmp_path_factory: pytest.TempPathFactory, **kw: Any) -> Iterator[OnlineBackend]:
    """The backend with this module's test ruleset (two-stage lists for Unranked and Direct)."""
    rules = json.loads((ROOT / "server" / "config" / "rulesets.json").read_text(encoding="utf-8"))
    rules["unranked"]["stages"] = UNRANKED_STAGES
    rules["direct"]["stages"] = DIRECT_STAGES
    path = tmp_path_factory.mktemp("rulesets") / "rulesets.json"
    path.write_text(json.dumps(rules), encoding="utf-8")
    be = _make_backend(rulesets_file=path, **kw)
    try:
        yield be
    finally:
        be.stop()


@pytest.fixture(scope="module")
def backend(tmp_path_factory: pytest.TempPathFactory) -> Iterator[OnlineBackend]:
    yield from _backend(tmp_path_factory, ticket_ttl_secs=TICKET_TTL_SECS)


@pytest.fixture(scope="module")
def direct_backend(tmp_path_factory: pytest.TempPathFactory) -> Iterator[OnlineBackend]:
    """The server's default ticket TTL: typing the second code on the keypad takes longer than
    the short TTL of `backend`."""
    yield from _backend(tmp_path_factory)


def _unranked_css_reached(g: Game) -> None:
    """The CSS was opened from the Unranked button (the plugin's menuState is mode + 1)."""
    assert ppom.read_debug(g.c, ppom.find_block(g.c))["menuState"] - 1 == 1


def _setup_logged(host: Game, game: int, stage: int, how: str) -> None:
    text = (host.inst.user_dir / "Logs" / "dolphin.log").read_text(errors="replace")
    assert re.search(rf"gprb lobby: game {game} setup: stage {stage:#x} " + how, text), \
        f"game {game}: stage {stage:#x} {how}"


def _search_unranked(g: Game) -> None:
    """START on the Unranked CSS locks in and searches (Slippi's FN_LOCK_IN_AND_SEARCH)."""
    n = g.finds()
    g.press_until("START", lambda: g.finds() > n, "FIND_OPPONENT")
    _find_logged(g, 1, "")


@pytest.mark.slow
def test_unranked_pairs_strangers_on_a_server_stage(backend: OnlineBackend,
                                                    dolphin: Callable[..., DolphinInstance],
                                                    gpu_backend: str) -> None:
    """Both players search Unranked from the in-game menu, the server pairs them, and the set
    starts by itself on a random stage from the server's Unranked list; game 2 is random from it
    too (no stage select in Unranked) and is the other stage."""
    test = "unranked-set"
    ua, ub = backend.create_user("nora", "NORA"), backend.create_user("otto", "OTTO")
    a = _boot(dolphin, "unr-a", backend, ua, gpu_backend, test, "gameplay")
    b = _boot(dolphin, "unr-b", backend, ub, gpu_backend, test, "gameplay")
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("unranked"), lambda: b.to_css("unranked"))
    for g in (a, b):
        _unranked_css_reached(g)
        B.write_rules(g.c, stocks=2, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)   # the match setup keeps these stocks and times

    # A searches alone first: queued, the game shows "Searching for opponent".
    _search_unranked(a)
    _wait(lambda: a.c.mm_status()["state"] == "matchmaking", 20, "A in the Unranked queue")
    a.steps("wait 30")
    a.shot("04-searching")
    assert a.response()["mm_state"] in (1, 2)

    # B searches: the server pairs the two, both connect, both games are told who it is.
    _search_unranked(b)
    ra = _peer_shown(a, ub)
    rb = _peer_shown(b, ua)
    assert {ra["role"], rb["role"]} == {1, 2}, (ra, rb)
    for g, other, r in ((a, ub, ra), (b, ua, rb)):
        assert r["peer_code"] == other.connect_code and r["error"] == "", r
        g.steps("wait 10")
        g.shot("05-opponent")

    # Dolphin's view: one Unranked match with the server's stage list, handed to the session.
    sa, sb = a.c.mm_status(), b.c.mm_status()
    match_id = sa["match"]["match_id"]
    assert match_id == sb["match"]["match_id"] and match_id.startswith("mode.unranked-"), (sa, sb)
    for s in (sa, sb):
        assert s["mode"] == "unranked" and s["state"] == "connection_success", s
        assert s["match"]["stages"] == UNRANKED_STAGES, s["match"]
        assert s["match"]["items"] == 0
    for g in (a, b):
        st = _wait(lambda g=g: (lambda s: s if s["handoff"] == "started" else None)(g.c.mm_status()),
                   30, "the hand-off")
        assert st["session"]["backend"] == "gameplay", st["session"]
        lobby = online_set.gstatus(g.c)["lobby"]
        assert lobby["stages"] == UNRANKED_STAGES and lobby["stages_from_server"], lobby
        se = ppom.read_session(g.c, ppom.find_block(g.c))
        assert se["mode"] == 1 and se["num_players"] == 2, se
        # PPOM v3: every player's port values travel in SESSION.
        assert all("pv" in p for p in se["players"]), se
    log = backend.log_text("mm")
    line = next((l for l in log.splitlines() if "matched" in l and match_id in l), None)
    assert line and ua.connect_code in line and ub.connect_code in line, log[-2000:]
    assert "unranked ticket waiting" in log

    # The set: game 1 starts by itself on a server stage; game 2 after both press START.
    rep = online_set.play_set([a, b], games=2, mode="unranked")
    stages = [g["stage"] for g in rep["games"]]
    assert all(s in UNRANKED_STAGES for s in stages), [hex(s) for s in stages]
    assert sorted(stages) == sorted(UNRANKED_STAGES), ("Slippi's pool repeats no stage", stages)
    host, _ = online_set.roles([a, b])
    for game, stage in enumerate(stages, 1):
        _setup_logged(host, game, stage, r"\(random from 2 stages, server list\)")
    for g in (a, b):
        assert g.bridge()["lost"] == 0
        g.c.mm_cancel()


def _hover_other(g: Game, direction: str, old: int) -> int:
    """The coin taken back to the hand (B) and the hand moved over another character of the grid,
    without A: the CSS id now under the hand."""
    g.press_until("B", lambda: B.read_css_area(g.c.read_mem, 0).in_hand, "B to take the coin back")
    for _ in range(30):
        a = B.read_css_area(g.c.read_mem, 0)
        if a.hand_target == B.CSS_HAND_GRID_HOLDING and a.character not in (old, B.CSS_NONE, 0x29):
            g.steps("wait 10")
            a = B.read_css_area(g.c.read_mem, 0)
            if a.hand_target == B.CSS_HAND_GRID_HOLDING and a.character not in (old, B.CSS_NONE, 0x29):
                return a.character
        g.steps(f"stick {direction} 4")
    raise AssertionError(f"{g.name}: the hand found no other character ({a})")


def test_unranked_start_with_the_coin_in_the_hand(backend: OnlineBackend,
                                                  dolphin: Callable[..., DolphinInstance],
                                                  gpu_backend: str) -> None:
    """Bug reports #63-#65 (launcher 0.1.89): between games, START with the coin still in the hand
    over another character locked in the last game's character, while the panel showed the one
    under the hand. Now that START puts the coin down on the character under the hand (as A) and
    locks in nothing; START again locks in with it. A START right after A, while the coin flies to
    its place, waits for it and locks in the new character."""
    test = "unranked-coin-start"
    ua, ub = backend.create_user("pia", "PIA"), backend.create_user("quinn", "QUIN")
    a = _boot(dolphin, "unr-a", backend, ua, gpu_backend, test, "gameplay")
    b = _boot(dolphin, "unr-b", backend, ub, gpu_backend, test, "gameplay")
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("unranked"), lambda: b.to_css("unranked"))
    for g in (a, b):
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)
    _search_unranked(a)
    _search_unranked(b)
    for g in (a, b):
        _wait(lambda g=g: g.c.mm_status()["handoff"] == "started", 60, f"{g.name}: the hand-off")
    first = {g.name: online_set.local(g.c)["lock"]["css"] for g in (a, b)}
    online_set.play_game([a, b], 1)
    online_set.back_on_css([a, b], 1)

    # A: the coin in the hand over another character, START: the coin goes down there, no lock-in.
    new_a = _hover_other(a, "right", first[a.name])
    a.shot("01-coin-in-hand-over-another")
    a.steps("tap START 8", "wait 30")
    area = B.read_css_area(a.c.read_mem, 0)
    a.shot("02-start-put-the-coin-down")
    assert area.placed and area.character == new_a, (hex(new_a), area)
    lock = online_set.local(a.c)["lock"]
    assert not (lock["ready"] and lock["game"] == 2), ("START with the coin in the hand locked in", lock)
    # START again: locked in with the character on the coin.
    a.steps("tap START 8")
    lock = online_set.wait(lambda: (lambda l: l if l["ready"] and l["game"] == 2 else None)(
        online_set.local(a.c)["lock"]), 10, "A locked in for game 2")
    assert lock["css"] == new_a, (hex(new_a), lock)
    a.shot("03-start-locked-in")

    # B: A and START a few frames apart, the coin still flying on START.
    new_b = _hover_other(b, "right", first[b.name])
    b.c.pad_script(b.pad, [PadInput(buttons=["A"], hold=2), PadInput(hold=2),
                           PadInput(buttons=["START"], hold=2), PadInput(hold=6)])
    lock = online_set.wait(lambda: (lambda l: l if l["ready"] and l["game"] == 2 else None)(
        online_set.local(b.c)["lock"]), 10, "B locked in for game 2")
    assert lock["css"] == new_b, (hex(new_b), lock)
    b.shot("04-a-then-start-locked-in")

    # Game 2 is set up with both new characters.
    se = online_set.wait(lambda: (lambda s: s if s["state"] == 2 and s["game"] == 2 else None)(
        online_set.session(a.c)), 30, "game 2 set up")
    for g in (a, b):
        lo = online_set.local(g.c)
        assert se["players"][lo["local_port"]]["char_kind"] == lo["lock"]["char_kind"], (g.name, se, lo)
    for g in (a, b):
        g.c.mm_cancel()


@pytest.mark.slow
def test_direct_loser_picks_off_the_server_list(direct_backend: OnlineBackend,
                                                dolphin: Callable[..., DolphinInstance],
                                                gpu_backend: str) -> None:
    """Direct with the server's Direct list: game 1's START on the stage select (every player picks
    in Direct since 2026-10-29; online_set.play_game's random pick) is random from it; game 2 is
    the loser's pick on P+'s whole stage select, Final Destination, played although it is not in
    the list (Slippi does not restrict Direct's pick; the unranked branch's Dolphin replaced such a
    pick with a random stage)."""
    test = "direct-server-stages"
    a, b, _, _ = _connected_direct(direct_backend, dolphin, gpu_backend, test, ("rosa", "sven"),
                                   inst_names=("unr-da", "unr-db"))
    for g in (a, b):
        lobby = online_set.gstatus(g.c)["lobby"]
        assert lobby["stages"] == DIRECT_STAGES and lobby["stages_from_server"], lobby
        assert g.c.mm_status()["match"]["stages"] == DIRECT_STAGES
    rep = online_set.play_set([a, b], games=2, mode="direct",
                              panels={g.name: g.panel for g in (a, b)})
    stages = [g["stage"] for g in rep["games"]]
    pick = B.STAGE_KIND[online_set.STAGE_PICK]
    assert pick not in DIRECT_STAGES
    assert stages[0] in DIRECT_STAGES and stages[1] == pick, [hex(s) for s in stages]
    host, _ = online_set.roles([a, b])
    _setup_logged(host, 1, stages[0], r"\(picked by P\d\)")
    _setup_logged(host, 2, pick, r"\(picked by P\d\)")
    for g in (a, b):
        assert g.bridge()["lost"] == 0
        g.c.mm_cancel()


# P+'s "Allow Pausing When Set to Off" writes 2 here in a match whose pause is off; its "Hold Start
# to Pause" then takes START out of the pad reads, in any scene, until it is held 50 frames (an
# Unranked match clears it every frame: START reaches the inputs, and the plugin keeps it from the game).
PPLUS_PAUSE_OFF = 0x80584084


def _pause_art_frames(g: Any) -> int:
    """match_hud.cpp g_pauseArt: the frames the quit hint was drawn as the pause screen's pictures."""
    import test_rooms_ui
    shim = type("Shim", (), {"c": g.c, "u32": lambda self, a: g.c.read_u32(a)})()
    return g.c.read_u32(test_rooms_ui.ppom_sym(shim, "g_pauseArt"))


def _pause_art_pad(g: Any) -> int:
    """match_hud.cpp g_pauseArtPad: the controller type (gfPadType) it was last drawn for."""
    import test_rooms_ui
    shim = type("Shim", (), {"c": g.c, "u32": lambda self, a: g.c.read_u32(a)})()
    return g.c.read_u32(test_rooms_ui.ppom_sym(shim, "g_pauseArtPad"))


@pytest.mark.slow
def test_unranked_quits_without_a_pause(backend: OnlineBackend,
                                        dolphin: Callable[..., DolphinInstance],
                                        gpu_backend: str) -> None:
    """Unranked never pauses, as Slippi's (the user's, 2026-10-14): START held far past P+'s 50
    frames pauses neither machine and the game runs on (the plugin only shows a quit hint, drawn on
    A's screen). L+R+A+START quits with no pause first, Slippi's LRAS: Dolphin ends the session on
    the quit and both games go back to the CSS; with Y held too it is P+'s runback, the same match
    again on both. After the match START works again: P+'s pause-off
    word, which kept START filtered after an end with no winner (a user's report, 2026-10-09), is
    cleared (online_match.cpp offMatch), so on the Direct CSS START opens the keypad."""
    test = "unranked-quit"
    ua, ub = backend.create_user("lena", "LENA"), backend.create_user("moss", "MOSS")
    a = _boot(dolphin, "unr-qa", backend, ua, gpu_backend, test, "gameplay")
    b = _boot(dolphin, "unr-qb", backend, ub, gpu_backend, test, "gameplay")
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("unranked"), lambda: b.to_css("unranked"))
    for g in (a, b):
        B.write_rules(g.c, stocks=4, minutes=8, items_off=True)
        ppom.allow_test_rules(g.c)
    _search_unranked(a)
    time.sleep(2.2)  # the server takes one ticket per account per 2 s
    _search_unranked(b)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    players = (a, b)
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in players), 240,
                    "the match to run on both")
    a.steps("wait 240", "hold START 120")
    for g in players:
        assert not _paused(g), (g.name, "paused")
        assert not g.debug_scratch()[10] & 0x40000, (g.name, "a quit")
        assert online_set.gstatus(g.c)["phase"] == "running", g.name
    a.shot("01-start-hint")
    # The quit hint, on A's screen only (drawn: scratch[10] 0x10000000), as the pause screen's top
    # (its "Quit:" and "Back:" lines in the pause screen's own pictures; A has a GameCube controller).
    assert a.debug_scratch()[10] & 0x10000000, hex(a.debug_scratch()[10])
    assert not b.debug_scratch()[10] & 0x10000000, hex(b.debug_scratch()[10])
    assert _pause_art_frames(a) > 0 and _pause_art_pad(a) == 0
    assert _pause_art_frames(b) == 0
    first_file = a.c.call("replay_recording")["path"]
    # P+'s salty runback with no pause either (L+R+Y held with the quit): straight into the same
    # match on both, never the CSS (scratch[10]: the quit marked as a runback, state 10 into it).
    first = online_set.gstatus(a.c)["match_index"]
    setup = B.read_match_setup(a.c.read_mem)
    a.steps("hold L+R+A+Y+START 20")
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" and
                                online_set.gstatus(g.c)["match_index"] == first + 1 for g in players),
                    90, "the same match again on both")
    for g in players:
        sc = g.debug_scratch()[10]
        assert sc & 0x1000000 and sc & 0xFF == 0x1B, (g.name, hex(sc))
        assert B.read_match_setup(g.c.read_mem) == setup, g.name
        assert not _paused(g), (g.name, "paused")
    a.shot("02-runback")
    # Y a few frames after the quit runs back too (bug report #181; one pad read a frame).
    a.steps("wait 240")
    a.c.pad_script(a.pad, [PadInput(buttons=("L", "R", "A", "START"), hold=6),
                           PadInput(buttons=("L", "R", "A", "Y", "START"), hold=14)])
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" and
                                online_set.gstatus(g.c)["match_index"] == first + 2 for g in players),
                    90, "the same match again on both (Y late)")
    for g in players:
        assert B.read_match_setup(g.c.read_mem) == setup, g.name
    a.steps("wait 240", "hold L+R+A+START 20")
    online_set.wait(lambda: all(online_set.scene(g.c) == online_set.CSS for g in players), 60,
                    "both back on the CSS")
    for g in players:
        # The quit was marked (0x40000) and the match ended once the session had (0x80000).
        assert g.debug_scratch()[10] & 0xC0000 == 0xC0000, hex(g.debug_scratch()[10])
        assert online_set.gstatus(g.c)["end_reason"] == "quit"
        assert g.c.read_u32(PPLUS_PAUSE_OFF) == 0, g.name
        assert g.bridge()["lost"] == 0
    a.shot("03-back-on-css")
    # As the user did: back to the menus, then Direct, where START opens the keypad.
    a.steps("wait 60", "hold B 120", "until muMenuMain 900", "wait 90", "tap B", "wait 90", "tap DLEFT 4", "wait 30")
    a.to_css("direct")
    a.open_keypad()
    a.shot("04-direct-keypad")
    # A's replay of the first match plays A's START press again, but the hint is for the player,
    # not for a replay (a player's report, 2026-10-23: it showed in replays and rendered videos).
    from test_replay import _play, _viewer
    v = _viewer(dolphin, backend, gpu_backend, test)
    B.write_rules(v.c, stocks=4, minutes=8, items_off=True)
    st = _play(v, Path(first_file))
    assert st["phase"] != "error" and st["desync_frame"] == -1, st
    assert not v.debug_scratch()[10] & 0x10000000, hex(v.debug_scratch()[10])


@pytest.mark.slow
def test_unranked_hold_to_pause(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                gpu_backend: str) -> None:
    """Settings > Game > Pause Behavior: Hold (`[Online] HoldToPause`, LOCAL.codes bit 2) on A only.
    A's quit hint needs START held P+'s 50 frames (a tap or 30 frames show nothing), stays after
    the release, and a START press hides it; B (Press) still gets it from a tap. Only what each
    machine draws differs: the match stays in sync and neither machine pauses."""
    test = "unranked-hold-to-pause"
    ua, ub = backend.create_user("hana", "HANA"), backend.create_user("iris", "IRIS")
    a = _boot(dolphin, "unr-ha", backend, ua, gpu_backend, test, "gameplay",
              dolphin_ini={"Online": {"HoldToPause": True}})
    b = _boot(dolphin, "unr-hb", backend, ub, gpu_backend, test, "gameplay")
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("unranked"), lambda: b.to_css("unranked"))
    for g in (a, b):
        B.write_rules(g.c, stocks=4, minutes=8, items_off=True)
        ppom.allow_test_rules(g.c)
    _search_unranked(a)
    time.sleep(2.2)  # the server takes one ticket per account per 2 s
    _search_unranked(b)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    players = (a, b)
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in players), 240,
                    "the match to run on both")
    assert online_set.local(a.c)["codes"] == ppom.CODE_HOLD_TO_PAUSE
    assert online_set.local(b.c)["codes"] == 0
    a.steps("wait 240", "tap START", "wait 60", "hold START 30", "wait 60")
    assert _pause_art_frames(a) == 0, "a tap or a short hold showed A's hint"
    a.steps("hold START 70", "wait 20")
    shown = _pause_art_frames(a)
    assert shown > 0, "a held START did not show A's hint"
    a.steps("wait 60")
    assert _pause_art_frames(a) > shown + 30, "A's hint went away after the release"
    a.shot("01-held-hint")
    a.steps("tap START", "wait 20")
    hidden = _pause_art_frames(a)
    a.steps("wait 60")
    assert _pause_art_frames(a) == hidden, "a START press did not hide A's hint"
    assert _pause_art_frames(b) == 0
    b.steps("tap START", "wait 30")
    assert _pause_art_frames(b) > 0, "B (Press) got no hint from a tap"
    b.shot("02-pressed-hint")
    for g in players:
        assert not _paused(g), (g.name, "paused")
        assert not g.debug_scratch()[10] & 0x40000, (g.name, "a quit")
        assert online_set.gstatus(g.c)["phase"] == "running", g.name
    host, join = (a, b) if online_set.local(a.c)["local_port"] == 0 else (b, a)
    ck = _confirmed_checksums(host, join)
    assert ck["mismatches"] == 0 and ck["compared"] > 300, ck
    for g in players:
        g.c.mm_cancel()


def test_unranked_search_ends_with_the_server_error(backend: OnlineBackend,
                                                    dolphin: Callable[..., DolphinInstance],
                                                    gpu_backend: str) -> None:
    """A lone Unranked search: the client waits forever (as Slippi's), so the server ends the
    ticket at its TTL with an explicit get-ticket-resp error, and the game shows the text. While
    the error shows the character stays locked; B clears it, as Z does (Slippi: "Press Z to
    clear error"), without taking the coin back."""
    test = "unranked-timeout"
    u = backend.create_user("pia", "PIA")
    g = _boot(dolphin, "unr-t", backend, u, gpu_backend, test, "record")
    g.to_main_menu()
    g.to_online_page()
    g.to_css("unranked")
    _unranked_css_reached(g)
    _search_unranked(g)
    _wait(lambda: g.c.mm_status()["state"] == "matchmaking", 20, "in the Unranked queue")
    r = _wait(lambda: (lambda r: r if r["cmd"] == CMD_GET_MATCH_STATE and r["mm_state"] == 5
                       else None)(g.response()), TICKET_TTL_SECS + 30, "the error in the mailbox")
    assert r["error"] == TIMEOUT_ERROR, r
    st = g.c.mm_status()
    assert st["state"] == "error" and st["error"] == TIMEOUT_ERROR
    assert st["error_source"] == "get_ticket", st
    # The search waited in the waiting room (test_waiting_room.py), which ends on the error: the
    # CSS comes again, its hand on the panel's name plate (where A opens the name tags), as after
    # a match. The character is still locked there.
    _wait(lambda: g.scene() == "scSelctCharacter", 20, "the CSS after the waiting room")
    g.steps("wait 30")
    g.shot("05-unranked-timeout")
    # The server's line break: two lines, split there (debug scratch[14]: the layout << 24).
    assert g.debug_scratch()[14] >> 24 == 2, hex(g.debug_scratch()[14])
    assert g.locked()
    before = g.css()
    g.press_until("B", lambda: g.c.mm_status()["state"] == "idle", "the cleanup")
    _wait(lambda: not g.locked(), 5, "the CSS to unlock")
    g.steps("wait 20")
    assert g.css() == before
    g.shot("06-after-clear")


# Crossplay (docs/design/brawl-online-core.md §10.2): the same tests with EmissaryRecomp players,
# against a Dolphin (vs_dolphin) and against each other (vs_recomp). PPHARNESS_RECOMP names the build.
@pytest.mark.slow
@crossplay.VARIANTS
def test_unranked_crossplay(variant: str, backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                            gpu_backend: str, monkeypatch: pytest.MonkeyPatch) -> None:
    """Unranked's pairing, its two-game set on server stages and both games' reports."""
    crossplay.run(variant, "unr-b$", "unr-[ab]$", monkeypatch, backend, dolphin,
                  lambda d: test_unranked_pairs_strangers_on_a_server_stage(backend, d, gpu_backend))


@pytest.mark.slow
@crossplay.VARIANTS
def test_unranked_quit_crossplay(variant: str, backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                 gpu_backend: str, monkeypatch: pytest.MonkeyPatch) -> None:
    """The pause screen's quit (LRAS) and runback, the recomp quitting (A) against a Dolphin. A quit
    game is not reported."""
    crossplay.run(variant, "unr-qa$", "unr-q[ab]$", monkeypatch, backend, dolphin,
                  lambda d: test_unranked_quits_without_a_pause(backend, d, gpu_backend), game_reports=False)
