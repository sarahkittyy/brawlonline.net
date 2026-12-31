"""Ranked from the game's own menus, end to end: Slippi's game setup on P+'s stage select, and a
best-of-three set rated with Elo.

Two instances (each with its own ``user.json`` and its own SD card with our plugin) go main menu
-> PLAY ONLINE -> WITH ANYONE -> Ranked -> a character -> START. ``mm`` pairs the two from its
Ranked queue. Then, as Slippi's ranked game setup (slippi-ssbm-c ``Scenes/Ranked/GameSetup.c``)
on P+'s own stage select with its stage striking (Dolphin ``Online/GameSetup.cpp``, plugin
``stage_legal.cpp``):

- P+ is character first (the user's, 2026-10-19): every game's characters before its stages;
- game 1: back on the CSS once paired, each status line names the opponent ("Opponent: sven -
  Press START"), never their character (a blind pick); leaving from here is rated; both lock in,
  in any order; then both games go to the stage select by themselves; only the five starters are
  selectable; player 1 (the host) strikes one, player 2 two, player 1 one, with X, each only on
  their turn (an X out of turn changes nothing); the strikes show on both; START and B do nothing
  there (the stage select used to leave for the CSS mid-strike); the stage left is played;
- games 2+: the winner locks in a character first: the loser's START does nothing until then, and
  the loser's line names the winner's character; in game 2 the loser lets the 45 s (and Slippi's
  3 s of grace) run out and the CSS locks in the character on it; then the winner of the last game
  bans two stages (X), the loser picks the stage (A), and the match starts;
- until one player has two wins. Both Dolphins report every game, the server rates the set once,
  the connection closes on the CSS after the set, and both CSSs show the rating and its change.
- Both players have "Let others stream my games" off and mm's spectating is off: a Ranked set is
  streamed anyway, as the server's record (2026-10-21), and each player's game tells mm how each
  game ended (`ranked_game_results`, what accounts checks a lone report against).

Instances are named ``rk-*``. Screenshots go to ``run/artifacts/game-bridge/ranked-set/``. Needs
what ``test_online_unranked.py`` needs.
"""

from __future__ import annotations

import calendar
import datetime
import re
import struct
import threading
import time
from typing import Any, Callable, Iterator

import pytest

from ppharness import brawl as B
from ppharness import crossplay
from ppharness import flows as F
from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance

import mod_adapt
from test_online import _make_backend, _wait
from test_online_game import (Game, _boot, _both, _find_logged, _p1_damage_addr, _peer_shown, online_set,
                              ppom)

# A mod whose entry of mm's games table lists Ranked (Cobalt, REX: docs/design/pplus-mods.md section 8)
# plays these too; another mod has no Ranked.
MOD_RANKED = mod_adapt.active() and "ranked" in mod_adapt.game_modes()
pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu,
              *([] if MOD_RANKED else [pytest.mark.pplus_only("Ranked")])]

DEFAULT_RATING = 1400.0   # common::ranked::DEFAULT_RATING
FIRST_SET_SWING = 67.744  # a first set between two new players: K_START / 2, less for an opponent as
                          # unsettled as they are (common::ranked::opponent_weight, 2026-12-11)
# server/config/rulesets.json ranked.starters: Battlefield, Luigi's Mansion, Temple of Time,
# Smashville, PS2; a build with a list of its own has five of its own (server/config/games.json).
STARTERS = sorted(mod_adapt.ranked_starters() or [0x01, 0x04, 0x09, 0x21, 0x2E])
# `/user/{uid}?game=`: the rating of the build's own Ranked (P+'s without it).
RANK_GAME = f"&game={mod_adapt.game_id()}" if MOD_RANKED else ""
SSS = "scSelStage"


@pytest.fixture(scope="module")
def backend() -> Iterator[OnlineBackend]:
    be = _make_backend()
    try:
        yield be
    finally:
        be.stop()


def _ranked(g: Game) -> dict[str, Any]:
    return g.c.online_status()["ranked"]


def _view(g: Game) -> dict[str, Any]:
    return _ranked(g)["setup"]["view"]


def _search_ranked(g: Game) -> None:
    n = g.finds()
    g.press_until("START", lambda: g.finds() > n, "FIND_OPPONENT")
    _find_logged(g, 0, "")


def _wait_view(g: Game, pred: Callable[[dict[str, Any]], bool], what: str, timeout: float = 30) -> dict[str, Any]:
    return _wait(lambda: (lambda v: v if pred(v) else None)(_view(g)), timeout, f"{g.inst.name}: {what}")


def _strike(g: Game, kind: int, other: Game) -> None:
    """X on `kind` on the stage select; both machines then show it struck."""
    before = len(_view(g)["selectable"])
    B.sss_pick_stage(g.c, kind, 0, button="X")
    for p in (g, other):
        # Struck on both; after the last strike the setup may already be done (no step left).
        _wait_view(p, lambda v: not v["active"] or v["type"] == 4 or
                   (kind not in v["selectable"] and len(v["selectable"]) == before - 1),
                   f"{kind:#x} struck")


def _char_turn(g: Game) -> bool:
    v = _view(g)
    return online_set.scene(g.c) == online_set.CSS and v["active"] and v["type"] == 3 and v["my_turn"]


def _both_on(players: list[Game], scene: str, what: str) -> None:
    """Every player on `scene`. On the way to the stage select, whoever has a character turn on the
    CSS presses START (P+ is character first: game 1's blind pick, the winner's, then the loser's)."""
    def there() -> bool:
        if all(online_set.scene(p.c) == scene for p in players):
            return True
        for p in players:
            if scene == SSS and _char_turn(p):
                p.steps("tap START 8", "wait 30")
        return False
    online_set.wait(there, 120, what)
    if scene == SSS:
        # The scene is scSelStage a few frames before the stage select makes its task and sets
        # its pages up (the set's page): a pick read before that aims at P+'s own page.
        for p in players:
            _wait(lambda p=p: B.read_sss(p.c.read_mem), 30, f"{p.inst.name}: the stage select's task")


def _locks(g: Game) -> int:
    return online_set.local(g.c)["lock"]["seq"]


@pytest.mark.slow
def test_ranked_set_is_rated(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                             gpu_backend: str) -> None:
    test = "ranked-set"
    ua, ub = backend.create_user("rhea", "RHEA"), backend.create_user("sven", "SVEN")
    no_stream = {"Online": {"StreamGames": False}}
    a = _boot(dolphin, "rk-a", backend, ua, gpu_backend, test, "gameplay", dolphin_ini=no_stream)
    b = _boot(dolphin, "rk-b", backend, ub, gpu_backend, test, "gameplay", dolphin_ini=no_stream)
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("ranked"), lambda: b.to_css("ranked"))
    for g in (a, b):
        assert ppom.read_debug(g.c, ppom.find_block(g.c))["menuState"] - 1 == 0   # Ranked's CSS
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)
        g.inst.wait_for_log(r"GET_RANK -> GET_RANK state=2 rating=1400\.0 sets=0", timeout=30)
        g.shot("03-rating-before")

    _search_ranked(a)
    _search_ranked(b)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    match_id = a.c.mm_status()["match"]["match_id"]
    assert match_id.startswith("mode.ranked-"), match_id
    for g in (a, b):
        _wait(lambda g=g: g.c.mm_status()["handoff"] == "started", 30, "the hand-off")
        r = _ranked(g)
        assert r["active"] and r["match_id"] == match_id and sorted(r["setup"]["starters"]) == STARTERS, r
    players = [a, b]
    host = a if _ranked(a)["local_port"] == 0 else b
    join = b if host is a else a

    # Game 1: on the CSS, the opponent's name, never their character; both lock in at once.
    _both_on(players, online_set.CSS, "game 1: both on the CSS")
    for g in players:
        other = b if g is a else a
        v = _wait_view(g, lambda v: v["game"] == 1 and v["type"] == 3, "game 1's character step")
        assert v["my_turn"] and v["may_lock"] and v["text"].startswith(f"Opponent: {other.name} - Press START ("), v
        # The opponent's name is shown: leaving from here is rated (no free dodge).
        assert _ranked(g)["stage_select"], _ranked(g)
    host.steps("wait 30")
    host.shot("g1-css-opponent")
    join.steps("tap START 8", "wait 30")
    v = _wait_view(join, lambda v: not v["my_turn"], "the joiner locked in")
    assert v["type"] == 3 and not v["may_lock"] and v["text"].startswith(f"Opponent: {host.name} - Waiting ("), v
    # Blind: the host's line names no character, and nobody leaves before the host locks in.
    v = _view(host)
    assert v["my_turn"] and v["text"].startswith(f"Opponent: {join.name} - Press START ("), v
    join.steps("wait 60")
    assert all(online_set.scene(g.c) == online_set.CSS for g in players)
    join.shot("g1-css-join-waits")
    host.steps("tap START 8", "wait 30")
    # Then both on the stage select by themselves; strikes 1-2-1 over the five starters.
    _both_on(players, SSS, "game 1: both on the stage select")
    for g in players:
        v = _wait_view(g, lambda v: v["type"] == 1 and sorted(v["selectable"]) == STARTERS, "the starters")
        assert v["my_turn"] == (g is host) and v["count"] == 1, v
    host.steps("wait 30")
    host.shot("g1-sss-host-turn")
    join.shot("g1-sss-join-waits")
    assert _view(host)["text"].startswith("Strike 1 stage"), _view(host)
    assert _view(join)["text"].startswith("Opponent is striking"), _view(join)
    # Out of turn: the joiner's X does nothing, nor does A on the same stage (it takes no stage).
    B.sss_pick_stage(join.c, STARTERS[0], 0, button="X")
    join.steps("wait 30", "tap A 8", "wait 40")
    assert online_set.scene(join.c) == SSS, online_set.scene(join.c)
    assert sorted(_view(join)["selectable"]) == STARTERS and _view(join)["my_turn"] is False
    _strike(host, STARTERS[1], join)
    v = _wait_view(join, lambda v: v["my_turn"], "the joiner's turn")
    assert v["count"] == 2 and v["text"].startswith("Strike 2 stages"), v
    # START (P+'s random pick) and B (back to the CSS) leave no ranked stage select: neither the
    # host who just struck nor the joiner whose turn it is.
    for g in players:
        g.steps("tap START 8", "wait 30", "tap B 8", "wait 40")
    for g in players:
        assert online_set.scene(g.c) == SSS, (g.inst.name, online_set.scene(g.c))
    v = _view(join)
    assert v["my_turn"] and v["count"] == 2 and len(v["selectable"]) == 4, v
    _strike(join, STARTERS[3], host)
    _strike(join, STARTERS[4], host)
    join.shot("g1-sss-after-join")
    _strike(host, STARTERS[2], join)
    # The first (P+: Battlefield) is left: both leave for the CSS and the match.
    rep1 = online_set.play_game(players, 1)
    assert rep1["stage"] == STARTERS[0], rep1
    games = [rep1]

    game = 1
    while True:
        wins = [_wait(lambda g=g: (lambda r: r if sum(r["wins"]) >= len(games) else None)(_ranked(g)), 30,
                      f"game {game} counted") for g in players]
        if any(r["set_over"] for r in wins):
            break
        game += 1
        assert game <= 5, "a best of three that does not end"
        winner_port = _ranked(a)["setup"]["last_winner"]
        winner = a if _ranked(a)["local_port"] == winner_port else b
        loser = b if winner is a else a

        # Characters first (P+): the winner; the loser's START does nothing until then.
        _both_on(players, online_set.CSS, f"game {game}: both on the CSS")
        v = _wait_view(loser, lambda v: v["game"] == game and v["type"] == 3, "the character step")
        # The winner by name, and that the loser is next (staging 2026-10-12).
        assert not v["may_lock"] and v["text"].startswith(f"{winner.name} is picking, then you ("), v
        n = _locks(loser)
        loser.steps("tap START 8", "wait 40")
        assert _locks(loser) == n, "the loser locked in before the winner"
        loser.shot(f"g{game}-css-loser-waits")
        # The loser's token stays put during the winner's turn; the winner locks in, and then A
        # and B on the winner's locked-in token do nothing either (staging 2026-10-12).
        loser.steps("tap B 8", "wait 30")
        lt = B.read_css_area(loser.c.read_mem, 0)
        assert lt is not None and lt.placed, lt
        winner.steps("tap START 8", "wait 30")
        for k in ("A", "B"):
            winner.steps(f"tap {k} 8", "wait 30")
            wt = B.read_css_area(winner.c.read_mem, 0)
            assert wt is None or wt.placed, (k, wt)
        v = _wait_view(loser, lambda v: v["may_lock"], "the loser's turn")
        assert v["text"].startswith(f"Your turn: {winner.name} picked "), v
        # The winner, locked in, sees who is still choosing.
        assert _view(winner)["text"].startswith(f"{loser.name} is picking ("), _view(winner)
        loser.shot(f"g{game}-css-loser-turn")
        if game == 2:
            # Slippi's character step: 45 s, then 3 s of grace, then the character selected.
            _wait(lambda: _locks(loser) > n, 75, "the loser's time ran out")
        else:
            loser.steps("tap START 8", "wait 30")
        # Then the winner bans two stages, the loser picks one, and the match starts.
        _both_on(players, SSS, f"game {game}: both on the stage select")
        v = _wait_view(winner, lambda v: v["game"] == game and v["type"] == 1 and v["my_turn"], "the ban")
        assert v["text"].startswith("Ban 2 stages") and v["count"] == 2, v
        assert _wait_view(loser, lambda v: v["game"] == game and v["type"] == 1, "waits")["text"].startswith(
            "Opponent is banning")
        sel = v["selectable"]
        bans, pick = sel[:2], sel[2]
        _strike(winner, bans[0], loser)
        v = _wait_view(winner, lambda v: v["type"] == 1 and v["my_turn"] and v["count"] == 1, "the second ban")
        assert v["text"].startswith("Ban 1 stage"), v
        _strike(winner, bans[1], loser)
        v = _wait_view(loser, lambda v: v["type"] == 2 and v["my_turn"], "the pick")
        assert not set(bans) & set(v["selectable"]) and v["text"].startswith("Pick a stage"), v
        loser.shot(f"g{game}-sss-loser-picks")
        # The winner's cursor rests on P+'s page button: the stage select still leaves by itself
        # once the loser picked (staging 2026-10-12: its A turned the page every frame instead).
        page = B.sss_hover_item(winner.c, B.SSS_ITEM_PAGE).page
        B.sss_pick_stage(loser.c, pick, 0)
        def left_or_turned() -> bool:
            v = B.read_sss(winner.c.read_mem)
            return online_set.scene(winner.c) != SSS or (v is not None and v.page != page)
        online_set.wait(left_or_turned, 20, f"game {game}: the winner leaves the stage select")
        assert online_set.scene(winner.c) != SSS, ("the winner's stage select turned the page", page)

        rep = online_set.play_game(players, game)
        assert rep["stage"] == pick, (hex(rep["stage"]), hex(pick))
        games.append(rep)

    for rep in games:
        assert rep["checksums"]["mismatches"] == 0 and all(e == "game set" for e in rep["end"]), rep

    # The set is over: back on the CSS the connection closes by itself, and nobody left.
    _both_on(players, online_set.CSS, "both back on the CSS after the set")
    for g in players:
        _wait(lambda g=g: g.c.mm_status()["state"] == "idle" and g.c.mm_status()["handoff"] == "", 30,
              f"{g.inst.name}: the connection closed after the set")
        r = _ranked(g)
        assert r["set_over"] and not r["left_reported"] and not r["peer_gone"], r

    local_port = {g.inst.name: _ranked(g)["local_port"] for g in players}
    w = _ranked(a)["wins"]
    assert w == _ranked(b)["wins"], (w, _ranked(b)["wins"])
    winner_port = 0 if w[0] >= 2 else 1
    winner = a if local_port[a.inst.name] == winner_port else b
    winner_user, loser_user = (ua, ub) if winner is a else (ub, ua)

    for g in players:
        r = _wait(lambda g=g: (lambda r: r if r["change"] is not None else None)(_ranked(g)), 60,
                  f"{g.inst.name}: the set's result")
        assert r["last_status"] == "COMPLETE", r
        want = FIRST_SET_SWING if g is winner else -FIRST_SET_SWING
        assert abs(r["change"] - want) < 0.01 and abs(r["rating"] - (DEFAULT_RATING + want)) < 0.01, r
        assert r["reports_failed"] == 0 and r["reports_sent"] == len(games), r
        sign = "+" if want > 0 else "-"
        g.inst.wait_for_log(rf"GET_RANK state=2 rating={DEFAULT_RATING + want:.1f} sets=1 "
                            rf"change={re.escape(sign)}{abs(want):.1f}", timeout=30)
        g.steps("wait 60")
        g.shot("09-rating-after")

    res = backend._http("GET", f"/v1/ranked/result?matchId={match_id}&uid={winner_user.uid}")
    assert res["status"] == "COMPLETE" and res["winner"] == winner_user.uid, res
    for u, want in ((winner_user, DEFAULT_RATING + FIRST_SET_SWING), (loser_user, DEFAULT_RATING - FIRST_SET_SWING)):
        pub = backend._http("GET", f"/user/{u.uid}?additionalFields=chatMessages,rank{RANK_GAME}")
        assert abs(pub["rank"]["ratingOrdinal"] - want) < 0.01 and pub["rank"]["ratingUpdateCount"] == 1, pub
    log = backend.log_text("accounts")
    assert log.count(" game reported") == 2 * len(games), log[-3000:]
    # ... each with the engine that played it (docs/design/brawl-online-core.md §10, "Which engine").
    plain = re.sub(r"\x1b\[[0-9;]*m", "", log)
    # A recomp player's own reports say emissary (PPHARNESS_RECOMP, ppharness/recomp.py).
    from ppharness.recomp import RecompInstance
    recomps = sum(isinstance(g.inst, RecompInstance) for g in players)
    assert len(re.findall(r" game reported.*engine=dolphin", plain)) == (2 - recomps) * len(games), log[-3000:]
    assert len(re.findall(r" game reported.*engine=emissary", plain)) == recomps * len(games), log[-3000:]
    assert "ranked set settled" in log and "ranked leave reported" not in log
    for g in players:
        assert g.bridge()["lost"] == 0

    # Streamed for the record with both players' boxes off: one primary and one witness per game,
    # never listed, and each player's game's word on each game, numbered as the reports are.
    mm_log = re.sub(r"\x1b\[[0-9;]*m", "", backend.log_text("mm"))   # some runs' logs have colours
    roles = re.findall(r"spectate role.*role=(Primary|Witness)", mm_log)
    assert roles.count("Primary") >= len(games) and roles.count("Witness") >= len(games), roles
    said = re.findall(r"ranked game result from a player's game.*game_index=(\d+) account=(\S+) winner=(\S+)",
                      mm_log)
    assert sorted(int(i) for i, _, _ in said) == sorted(2 * list(range(1, len(games) + 1))), said
    assert {acc for _, acc, _ in said} == {ua.uid, ub.uid}, said
    assert "recording ranked" not in mm_log and "recording a ranked" not in mm_log, mm_log[-3000:]
    # Each player's game's word on its speed over each game (docs/design/speed-check.md, log
    # only), recorded by mm; this PC holds full speed, so none is slow.
    from ppharness.recomp import RecompInstance
    engine_of = {u.uid: "emissary" if isinstance(g.inst, RecompInstance) else "dolphin" for u, g in ((ua, a), (ub, b))}
    for u in (ua, ub):
        shown = [l for l in backend.admin("speed", "show", u.email).splitlines() if "  game  ranked" in l]
        assert len(shown) == len(games) and not any("SLOW" in l for l in shown), shown
        # ... from its engine, which says so (`engine` in its hello; absent would read dolphin): our
        # Dolphin with its version, an EmissaryRecomp with its release ("dev" for a build without one).
        assert all(re.search(rf"  {engine_of[u.uid]} v?\S+$", l) for l in shown), shown
    summary = backend.admin("speed", "summary")
    for engine in set(engine_of.values()):
        n = len(games) * list(engine_of.values()).count(engine)
        assert re.search(rf"ranked +{engine} +{n} +0 +0 +0", summary), summary
    # The pair line names both reporters' engines, sorted (pp-admin speed summary).
    pair = r"\+".join(sorted(engine_of.values()))
    assert re.search(rf"{pair} +{len(games)} +0 +0\.00%", summary), summary
    assert "recording a speed report failed" not in mm_log, mm_log[-3000:]


# P+'s hold-to-pause timers (u32 at 0x80584080 + 8 * pad; NETPLAY.txt "Hold Start to Pause v3").
PPLUS_PAUSE_HOLD = 0x80584080
# The game's pause state, as P+'s hold code reads it: (*(r13 - 0x4350) + 0x18) -> +0x3C, 1 paused.
PAUSE_STATE_PTR = 0x805A4420 - 0x4350


def _paused(g: Game) -> bool:
    p = g.c.read_u32(PAUSE_STATE_PTR)
    if not 0x80000000 <= p < 0x81800000:
        return False
    q = g.c.read_u32(p + 0x18)
    return 0x80000000 <= q < 0x81800000 and g.c.read_u32(q + 0x3C) == 1


@pytest.mark.slow
@pytest.mark.parametrize("how", ["window", "app", "x"])
def test_ranked_has_no_pause_and_closing_abandons(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                                  gpu_backend: str, how: str) -> None:
    """Ranked has no pause, as Slippi's (the user's, 2026-10-14: a player could pause a ranked game
    and never unpause, and the opponent's only way out abandoned the set). Game 1 running: A holds
    START far past P+'s 50 frames, then L+R+A+START: nothing pauses on either machine, nothing
    quits, the game runs on. Then A leaves the only way left, closing the game: its window
    (`window`: emulation stops, as the window's X does) or the whole app (`app`: the harness's
    quit, as Cmd-Q). A reports its own leave right away, so the server settles the set as
    abandoned by A at once, not after the opponent's report and the 2-minute grace; A takes the
    set loss and B the win, though no game was played (since 2026-10-23). `x`: A is an
    EmissaryRecomp whose window gets the close of its X (WM_CLOSE: SDL's quit), the program's own
    close path (test_ranked_crossplay_window_close)."""
    test = f"ranked-no-pause-{how}"
    from ppharness.recomp import RecompInstance, wants_recomp
    if how == "x" and not wants_recomp(f"rnp{how[0]}-a"):
        pytest.skip("`x` closes an EmissaryRecomp's window: PPHARNESS_RECOMP with rnpx-a a recomp")
    ua, ub = backend.create_user(f"rnp{how[0]}a", f"RNA{how[0].upper()}"), backend.create_user(f"rnp{how[0]}b", f"RNB{how[0].upper()}")
    a = _boot(dolphin, f"rnp{how[0]}-a", backend, ua, gpu_backend, test, "gameplay")
    b = _boot(dolphin, f"rnp{how[0]}-b", backend, ub, gpu_backend, test, "gameplay")
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("ranked"), lambda: b.to_css("ranked"))
    for g in (a, b):
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)
    _search_ranked(a)
    _search_ranked(b)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    players = [a, b]
    for g in players:
        _wait(lambda g=g: g.c.mm_status()["handoff"] == "started", 30, "the hand-off")
    match_id = a.c.mm_status()["match"]["match_id"]
    host = a if _ranked(a)["local_port"] == 0 else b
    join = b if host is a else a
    _both_on(players, SSS, "game 1: both on the stage select")
    _wait_view(host, lambda v: v["type"] == 1 and v["my_turn"], "the host's strike")
    _strike(host, STARTERS[1], join)
    _wait_view(join, lambda v: v["my_turn"], "the joiner's turn")
    _strike(join, STARTERS[3], host)
    _strike(join, STARTERS[4], host)
    _strike(host, STARTERS[2], join)
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in players), 240,
                    "game 1 running on both")

    # START held 2 s (P+ pauses after 50 frames), then the pause screen's quit: neither does anything.
    a.steps("wait 120", "hold START 120")
    for g in players:
        assert not _paused(g), (g.inst.name, "paused")
        timers = [g.c.read_u32(PPLUS_PAUSE_HOLD + 8 * pad) for pad in range(4)]
        assert all(t < 50 for t in timers), (g.inst.name, timers)
    a.shot("01-start-held")
    a.steps("hold L+R+A+START 90", "wait 60")
    for g in players:
        assert not _paused(g), (g.inst.name, "paused")
        assert not g.debug_scratch()[10] & 0x40000, (g.inst.name, "a pause-screen quit")
        st = online_set.gstatus(g.c)
        assert st["phase"] == "running" and st["match_index"] == 0, st
        assert _ranked(g)["wins"] == [0, 0], _ranked(g)
    a.shot("02-still-running")

    # A closes the game mid-set.
    left_at = time.monotonic()
    if how == "window":
        a.c.call("emu_stop")
    elif how == "x":
        assert isinstance(a.inst, RecompInstance) and a.inst.close_window() >= 1, "no recomp window to close"
    else:
        a.inst.stop()
    _wait(lambda: _ranked(b)["peer_gone"], 30, "B sees A gone")
    res = _wait(lambda: (lambda r: r if r["status"] != "ASSIGNED" else None)(
        backend._http("GET", f"/v1/ranked/result?matchId={match_id}&uid={ub.uid}")), 60, "the set settled")
    took = time.monotonic() - left_at
    assert res["status"] == "ABANDONED", res
    # The server's grace for a missing leave is 120 s and its sweep 30 s: settled well before both,
    # so on A's own leave.
    assert took < 25, f"settled after {took:.0f} s: A's leave did not arrive"
    log = re.sub(r"\x1b\[[0-9;]*m", "", backend.log_text("accounts"))
    assert re.search(rf'ranked leave reported.*uid={ua.uid}.*kind="?left"?(\s|$)', log), log[-3000:]
    pub_a = backend._http("GET", f"/user/{ua.uid}?additionalFields=chatMessages,rank")
    assert pub_a["rank"]["ratingUpdateCount"] == 1 and pub_a["rank"]["ratingOrdinal"] < DEFAULT_RATING, pub_a
    pub_b = backend._http("GET", f"/user/{ub.uid}?additionalFields=chatMessages,rank")
    assert pub_b["rank"]["ratingUpdateCount"] == 1 and pub_b["rank"]["ratingOrdinal"] > DEFAULT_RATING, pub_b
    assert res["winner"] == ub.uid and res["rating"]["change"] > 0, res
    if how in ("app", "x"):
        _wait(lambda: a.inst.process is None or a.inst.process.poll() is not None, 10, "A's program to end")
    else:
        a.inst.stop()
    want = "Ranked: reports at exit sent" if how == "app" else "the game is closing"
    text = _log(a)
    assert "Ranked: leaving set" in text and want in text, text[-3000:]


@pytest.mark.slow
def test_ranked_game_1_strikes_after_a_slow_hand_off(backend: OnlineBackend,
                                                      dolphin: Callable[..., DolphinInstance],
                                                      gpu_backend: str) -> None:
    """2026-10-14, under load: game 1 skipped the strikes and played a random stage. The hand-off
    started the session before Ranked began its game setup, and the session set up game 1 in
    between with no stage decider ("game 1 setup: stage 0x2d (random from 9 stages ...)").
    PPR_TEST_HANDOFF_DELAY_MS holds the hand-off 3 s after the session starts, on both machines:
    game 1 must still go to the stage select with the five starters to strike."""
    test = "ranked-slow-hand-off"
    ua, ub = backend.create_user("rsha", "RSHA"), backend.create_user("rshb", "RSHB")
    env = {"PPR_TEST_HANDOFF_DELAY_MS": "3000"}
    a = _boot(dolphin, "rsh-a", backend, ua, gpu_backend, test, "gameplay", env=env)
    b = _boot(dolphin, "rsh-b", backend, ub, gpu_backend, test, "gameplay", env=env)
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("ranked"), lambda: b.to_css("ranked"))
    _to_ranked_css(a, b)
    _search_ranked(a)
    _search_ranked(b)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    players = [a, b]
    _paired(a, b)
    host = a if _ranked(a)["local_port"] == 0 else b
    _both_on(players, SSS, "game 1: both on the stage select")
    for g in players:
        v = _wait_view(g, lambda v: v["type"] == 1 and sorted(v["selectable"]) == STARTERS, "the starters")
        assert v["my_turn"] == (g is host) and v["count"] == 1, v
        g.shot("g1-sss")
        text = _log(g)
        assert "PPR_TEST_HANDOFF_DELAY_MS: 3000 ms" in text, text[-3000:]
        assert not re.search(r"game 1 setup: stage \S+ \(random", text), text[-3000:]


def _fighters(g: Game) -> dict[int, tuple[int, float]]:
    """Each player's (stocks, damage) in g's running 1v1, by in-game port."""
    return {p.port: (p.stocks, round(p.damage, 3)) for p in B.read_players(g.c.read_mem, max_entries=2)
            if p.stocks is not None and p.damage is not None}


def _drive(seats: list[tuple[Game, str]], frames: int, stop: Callable[[], bool] | None = None) -> None:
    """Each game drives its own player (local pad 0) with flows.fight's `mode` for `frames`."""
    def run(g: Game, mode: str) -> None:
        port = _ranked(g)["local_port"]
        F.fight([F.Seat(g.c, port, 0, g.name)], frames, mode=mode, seed=f"dsr-{g.name}", stop=stop)
    th = [threading.Thread(target=run, args=s) for s in seats]
    for t in th:
        t.start()
    for t in th:
        t.join(timeout=600)


@pytest.mark.slow
def test_ranked_desync_restarts_the_game(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                         gpu_backend: str) -> None:
    """A desync in Ranked plays the game again from the state both machines agreed on (the user's,
    2026-10-13; docs/game-code.md, desync recovery). Game 1 on Smashville with 3 stocks: both
    fighters take damage and B's player loses a stock; then A's P1 damage is changed on A only.
    Both games show DESYNC DETECTED and go back to the CSS, where the characters stay locked and
    each player readies up: A with START ("Waiting on <B>"), B by the 45 s timer running out. The
    same game then starts again, as a fresh one (the countdown, the spawn points), with every
    player's stocks and damage of the last frame whose checksums both compared equal (A's damage
    from before the write) and the time left then. It still counts as the set's game 1: B loses
    its last stocks, and both report game 1 to the server, which counts it.
    Screenshots: run/artifacts/game-bridge/ranked-desync/."""
    test = "ranked-desync"
    ua, ub = backend.create_user("dora", "DORA"), backend.create_user("dsyn", "DSYN")
    a = _boot(dolphin, "rkd-a", backend, ua, gpu_backend, test, "gameplay")
    b = _boot(dolphin, "rkd-b", backend, ub, gpu_backend, test, "gameplay")
    players = [a, b]
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("ranked"), lambda: b.to_css("ranked"))
    for g in players:
        B.write_rules(g.c, stocks=3, minutes=4, items_off=True)
        ppom.allow_test_rules(g.c)
    _search_ranked(a)
    _search_ranked(b)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    _paired(a, b)
    host = a if _ranked(a)["local_port"] == 0 else b
    join = b if host is a else a
    port_a, port_b = _ranked(a)["local_port"], _ranked(b)["local_port"]
    _strike_to(host, join, SMASHVILLE)
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in players), 240,
                    "game 1 running on both")
    setup1 = B.read_match_setup(a.c.read_mem)
    assert setup1.stage_kind == SMASHVILLE and setup1.time_limit_frames == 4 * 3600, setup1

    # Both fight (damage on both), then B's player walks off the stage until it has lost a stock.
    _drive([(a, "chase"), (b, "chase")], 900)
    stocks_b = _fighters(b)[port_b][0]
    _drive([(a, "idle"), (b, "selfdestruct")], 1200, stop=lambda: _fighters(b)[port_b][0] < stocks_b)
    a.steps("wait 300")   # B's player respawns and lands; nobody moves
    before = [_fighters(g) for g in players]
    print("before the desync", before, flush=True)
    assert before[0] == before[1], before
    assert before[0][port_b][0] == 2 and before[0][port_a][0] == 3, before
    assert any(d > 0 for _, d in before[0].values()), ("no damage taken", before)
    for g in players:
        g.shot("01-before-desync")

    # A's P1 takes 77% on A only (a few times: a rollback may load a state from before a write).
    for _ in range(6):
        a.c.write_mem(_p1_damage_addr(a), struct.pack(">f", 77.0))
        a.steps("wait 5")
    online_set.wait(lambda: all(g.debug_scratch()[10] & 0x100000 for g in players), 30,
                    "DESYNC DETECTED on both")
    a.shot("02-desync-detected")
    _both_on(players, online_set.CSS, "both back on the CSS")
    back = time.monotonic()
    for g in players:
        st = online_set.gstatus(g.c)
        assert st["end_reason"] == "desync" and st["phase"] == "connected", (g.name, st["end_reason"], st["phase"])
        v = _wait_view(g, lambda v: v["type"] == 5, "the ready-up after the desync")
        assert v["may_lock"] and v["text"].startswith("Desync: press START ("), v
        # Not counted: no game was won.
        assert _ranked(g)["wins"] == [0, 0], _ranked(g)
    a.steps("wait 60")
    for g in players:
        g.shot("03-css-ready-up")
    # The characters stay locked: A and B on the token change nothing.
    for g in players:
        g.steps("tap B 8", "wait 20", "tap A 8", "wait 20")
        t = B.read_css_area(g.c.read_mem, 0)
        assert t is None or t.placed, (g.name, t)
    a.steps("tap START 8", "wait 40")
    v = _view(a)
    assert v["type"] == 5 and not v["may_lock"] and v["text"].startswith(f"Waiting on {b.name} ("), v
    a.shot("04-a-ready-waits")
    assert all(online_set.gstatus(g.c)["phase"] == "connected" for g in players)
    # B does nothing: its 45 s run out and its game readies it.
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in players), 90,
                    "the restarted game running on both")
    waited = time.monotonic() - back
    assert waited > 40, ("the game started before B's time ran out", waited)

    # The same game again from the agreed state, on both.
    rs = [online_set.gstatus(g.c)["restore"] for g in players]
    print("restore", rs, flush=True)
    assert rs[0] == rs[1] and rs[0]["game"] == 2, rs
    for port, (stocks, damage) in before[0].items():
        assert rs[0]["stocks"][port] == stocks and abs(rs[0]["damage"][port] - damage) < 0.01, (port, rs[0], before)
    assert 0 < rs[0]["frames_left"] < 4 * 3600, rs[0]
    setup2 = B.read_match_setup(a.c.read_mem)
    assert setup2 == B.read_match_setup(b.c.read_mem), (setup2, B.read_match_setup(b.c.read_mem))
    assert setup2.stage_kind == SMASHVILLE and setup2.time_limit_frames == rs[0]["frames_left"], setup2
    assert [(p.character, p.color_no) for p in setup2.players[:2]] == \
        [(p.character, p.color_no) for p in setup1.players[:2]], (setup1, setup2)
    a.steps("wait 120")
    for g in players:
        assert g.debug_scratch()[10] & 0xC00000 == 0xC00000, (g.name, hex(g.debug_scratch()[10]))
        got = _fighters(g)
        assert got == before[0], (g.name, "restored", got, before[0])
        g.shot("05-restarted")

    # It is the set's game 1: B loses it, both report game 1, the server counts it.
    rep = online_set.play_game(players, 2, winner=host)
    assert rep["checksums"]["mismatches"] == 0 and rep["end"] == ["game set", "game set"], rep
    for g in players:
        _wait(lambda g=g: sum(_ranked(g)["wins"]) == 1, 30, f"{g.name}: the restarted game counted")
        assert _ranked(g)["wins"][_ranked(host)["local_port"]] == 1, _ranked(g)
    # This set's reports only (the module's backend has other tests' sets too).
    match_id = a.c.mm_status()["match"]["match_id"]
    _wait(lambda: sum(1 for l in backend.log_text("accounts").splitlines()
                      if " game reported" in l and match_id in l) >= 2, 30, "both reports")
    reports = [re.sub(r"\x1b\[[0-9;]*m", "", l) for l in backend.log_text("accounts").splitlines()
               if " game reported" in l and match_id in l]
    assert len(reports) == 2 and all(re.search(r"\bgame=1\b", l) for l in reports), reports


@pytest.mark.slow
def test_ranked_third_desync_cancels_the_set(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                             gpu_backend: str) -> None:
    """A Ranked set is cancelled at its third desync (card 1012, 2026-11-29). Game 1 on Smashville: A's
    P1 damage is changed on A only, three times. The first two desyncs play the game again from the
    agreed state (both ready up with START); the third shows "Game cancelled" in red at the top of
    both games instead of DESYNC DETECTED, nothing plays it again, both games report the set
    cancelled ("desync"), the server voids it (TERMINATED, "cancelled: desynced") with no rating
    change, and back on the CSS both status lines say "Game cancelled".
    Screenshots: run/artifacts/game-bridge/ranked-desync-cancel/."""
    test = "ranked-desync-cancel"
    ua, ub = backend.create_user("dcna", "DCNA"), backend.create_user("dcnb", "DCNB")
    a = _boot(dolphin, "rdc-a", backend, ua, gpu_backend, test, "gameplay")
    b = _boot(dolphin, "rdc-b", backend, ub, gpu_backend, test, "gameplay")
    players = [a, b]
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("ranked"), lambda: b.to_css("ranked"))
    for g in players:
        B.write_rules(g.c, stocks=3, minutes=4, items_off=True)
        ppom.allow_test_rules(g.c)
    _search_ranked(a)
    _search_ranked(b)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    _paired(a, b)
    match_id = a.c.mm_status()["match"]["match_id"]
    host = a if _ranked(a)["local_port"] == 0 else b
    join = b if host is a else a
    _strike_to(host, join, SMASHVILLE)

    def desync(n: int) -> None:
        online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in players), 240,
                        f"game 1 (try {n}) running on both")
        a.steps("wait 300")
        # A's P1 takes 77% on A only (a few times: a rollback may load a state from before a write).
        for _ in range(6):
            a.c.write_mem(_p1_damage_addr(a), struct.pack(">f", 77.0 + n))
            a.steps("wait 5")
        online_set.wait(lambda: all(online_set.gstatus(g.c)["session_desyncs"] == n for g in players), 30,
                        f"desync {n} on both")

    for n in (1, 2):
        desync(n)
        _both_on(players, online_set.CSS, f"both back on the CSS after desync {n}")
        for g in players:
            st = online_set.gstatus(g.c)
            assert st["phase"] == "connected" and not st["desync_cancelled"], (g.name, st)
            _wait_view(g, lambda v: v["type"] == 5, f"the ready-up after desync {n}")
            assert _ranked(g)["active"] and not _ranked(g)["set_over"], _ranked(g)
        for g in players:
            g.steps("tap START 8", "wait 20")

    desync(3)
    for g in players:
        _wait(lambda g=g: g.debug_scratch()[10] & 0x2000000, 30, f"{g.name}: Game cancelled shown")
        g.shot("01-game-cancelled")
        assert online_set.gstatus(g.c)["desync_cancelled"], online_set.gstatus(g.c)
        _wait(lambda g=g: _ranked(g)["desync_cancelled"] and _ranked(g)["set_over"], 30,
              f"{g.name}: the set cancelled")
        assert not _ranked(g)["left_reported"], _ranked(g)
    assert "cancelled at game" in _log(a) and "cancelled at game" in _log(b)

    for u in (ua, ub):
        res = _wait(lambda u=u: (lambda r: r if r["status"] != "ASSIGNED" else None)(
            backend._http("GET", f"/v1/ranked/result?matchId={match_id}&uid={u.uid}")), 60, "the set settled")
        assert res["status"] == "TERMINATED" and res["reason"] == "cancelled: desynced", res
        assert res["rating"] is None, res
        pub = backend._http("GET", f"/user/{u.uid}?additionalFields=chatMessages,rank")
        assert pub["rank"]["ratingUpdateCount"] == 0 and pub["rank"]["ratingOrdinal"] == DEFAULT_RATING, pub

    # Back on the CSS, the connection closed: the status line says so, as an error.
    for g in players:
        online_set.wait(lambda g=g: online_set.scene(g.c) == online_set.CSS, 60, f"{g.name}: the CSS")
        _wait(lambda g=g: g.debug_scratch()[1] >> 4 == 4, 30, f"{g.name}: the CSS's error state")
        _wait(lambda g=g: "error='Game cancelled'" in _log(g), 10, f"{g.name}: the line")
        g.shot("02-css-line")


def _strike_to(host: Game, join: Game, left: int) -> None:
    """Game 1's strikes (1-2-1) that leave the starter `left`."""
    order = [k for k in STARTERS if k != left]
    _both_on([host, join], SSS, "game 1: both on the stage select")
    _wait_view(host, lambda v: v["type"] == 1 and v["my_turn"], "the host's strike")
    _strike(host, order[0], join)
    _wait_view(join, lambda v: v["my_turn"], "the joiner's turn")
    _strike(join, order[1], host)
    _strike(join, order[2], host)
    _strike(host, order[3], join)


def _rtc(when: str) -> dict[str, dict[str, Any]]:
    """Dolphin.ini for an emulated clock at local time `when` (the Wii's clock is local time)."""
    t = calendar.timegm(datetime.datetime.fromisoformat(when).timetuple())
    return {"Core": {"EnableCustomRTC": True, "CustomRTCValue": f"{t:#x}"}}


def _log(g: Game) -> str:
    return (g.inst.user_dir / "Logs" / "dolphin.log").read_text(errors="replace")


def _to_ranked_css(*players: Game) -> None:
    for g in players:
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)


def _paired(*players: Game) -> None:
    for g in players:
        _wait(lambda g=g: g.c.mm_status()["handoff"] == "started", 30, "the hand-off")


# The two players' clocks on 2026-10-12 (Pacific and Eastern time). Smashville's variant comes
# from the clock: it was 03 on the host's machine and 06 on the joiner's.
HOST_CLOCK, JOIN_CLOCK = "2026-10-11T22:05:00", "2026-10-12T01:05:00"
SMASHVILLE = 0x21 if 0x21 in STARTERS else STARTERS[3]


@pytest.mark.slow
def test_ranked_after_a_set_cut_short(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                      gpu_backend: str) -> None:
    """2026-10-12 (GALA vs POCH). The host's last set had ended in its first game (the opponent's
    connection dropped), and the host kept that session's match init block, tagged match 0. In the
    next set the joiner reached match 0's start first and took that stale block as this match's.
    It was for another stage, so the joiner kept its own clock-derived stage variant, the setups
    differed at the barrier and the session gave up.

    Here set 1 ends in game 1 when the joiner's window closes. The same host then meets the same
    player again, from a new game whose clock is 3 hours later. The host reaches the match start
    1.5 s late (PPR_GPRB_TEST_HOST_START_DELAY_MS). Game 1 of set 2, on Smashville, must take the
    host's fresh init block and run with equal setups. Screenshots:
    run/artifacts/game-bridge/ranked-stale-init/."""
    test = "ranked-stale-init"
    env = {"PPR_GPRB_TEST_HOST_START_DELAY_MS": "1500"}   # only the host waits
    ua, ub = backend.create_user("stina", "STIN"), backend.create_user("stig", "STIG")
    a = _boot(dolphin, "rks-a", backend, ua, gpu_backend, test, "gameplay", dolphin_ini=_rtc(HOST_CLOCK), env=env)
    b = _boot(dolphin, "rks-b", backend, ub, gpu_backend, test, "gameplay", dolphin_ini=_rtc(HOST_CLOCK), env=env)
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("ranked"), lambda: b.to_css("ranked"))
    _to_ranked_css(a, b)
    _search_ranked(a)
    _search_ranked(b)
    _paired(a, b)
    host = a if _ranked(a)["local_port"] == 0 else b
    join = b if host is a else a
    host_user, join_user = (ua, ub) if host is a else (ub, ua)

    # Set 1, game 1 on Battlefield; the joiner's window closes in the middle of it.
    _strike_to(host, join, STARTERS[0])
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (host, join)), 240,
                    "set 1 game 1 running on both")
    assert online_set.gstatus(host.c)["match_index"] == 0
    host.steps("wait 120")
    join.c.call("emu_stop")
    _wait(lambda: online_set.gstatus(host.c)["disconnected"], 30, "the host sees the drop")
    _wait(lambda: online_set.scene(host.c) == online_set.CSS, 60, "the host back on the CSS")
    _wait(lambda: host.c.mm_status()["state"] == "idle", 30, "the host idle")
    assert _ranked(host)["peer_gone"], _ranked(host)
    join.inst.stop()

    # Set 2: the same player again, from a new game whose clock is 3 hours later.
    j2 = _boot(dolphin, "rks-j2", backend, join_user, gpu_backend, test, "gameplay",
               dolphin_ini=_rtc(JOIN_CLOCK), env=env)
    j2.to_main_menu()
    j2.to_online_page()
    j2.to_css("ranked")
    _to_ranked_css(host, j2)
    _search_ranked(host)
    _search_ranked(j2)
    _peer_shown(host, join_user)
    _peer_shown(j2, host_user)
    _paired(host, j2)
    assert _ranked(host)["local_port"] == 0, "mm's decider changed between the two sets"
    _strike_to(host, j2, SMASHVILLE)
    rep = online_set.play_game([host, j2], 1)
    assert rep["stage"] == SMASHVILLE, rep
    assert rep["checksums"]["mismatches"] == 0 and all(e == "game set" for e in rep["end"]), rep
    log = _log(j2)
    assert "differs beyond the stage variant" not in log, "the joiner was handed another match's init block"
    # The clocks differ, so the joiner's own variant differed and it took the host's.
    assert "joiner took the host's match init block" in log
    assert "PPR_GPRB_TEST_HOST_START_DELAY_MS" in _log(host)


@pytest.mark.slow
def test_ranked_opponent_leaving_on_the_css_is_their_leave(backend: OnlineBackend,
                                                           dolphin: Callable[..., DolphinInstance],
                                                           gpu_backend: str) -> None:
    """Bug report #983: the opponent left on the character select and the player who stayed lost the
    set. The leave arrived after the frame's look at the session and before the same frame's
    GET_MATCH_STATE, whose cleanup then reported the set as left by the player who stayed; that
    report reached the server 50 ms before the leaver's own. PPR_TEST_LATE_PEER_GONE makes every
    leave arrive just then. The player who stays must report "opponent_left" and win the set."""
    test = "ranked-late-peer-gone"
    ua, ub = backend.create_user("lpga", "LPGA"), backend.create_user("lpgb", "LPGB")
    a = _boot(dolphin, "rkl-a", backend, ua, gpu_backend, test, "gameplay",
              env={"PPR_TEST_LATE_PEER_GONE": "1"})
    b = _boot(dolphin, "rkl-b", backend, ub, gpu_backend, test, "gameplay")
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("ranked"), lambda: b.to_css("ranked"))
    _search_ranked(a)
    _search_ranked(b)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    _paired(a, b)
    match_id = a.c.mm_status()["match"]["match_id"]
    a.steps("wait 60")   # the opponent's name on screen: leaving counts from here
    b.c.call("emu_stop")

    _wait(lambda: a.c.mm_status()["state"] == "idle", 30, "A's connection cleaned up")
    log = _wait(lambda: (lambda t: t if "Ranked: leave reported" in t else None)(_log(a)), 30, "A's report")
    assert "PPR_TEST_LATE_PEER_GONE: the leave is seen next frame" in log, log[-3000:]
    assert f"Ranked: the opponent left set {match_id}" in log, log[-3000:]
    assert "Ranked: leaving set" not in log, log[-3000:]
    res = _wait(lambda: (lambda r: r if r["status"] != "ASSIGNED" else None)(
        backend._http("GET", f"/v1/ranked/result?matchId={match_id}&uid={ua.uid}")), 60, "the set settled")
    assert res["status"] == "ABANDONED" and res["winner"] == ua.uid and res["rating"]["change"] > 0, res
    server = re.sub(r"\x1b\[[0-9;]*m", "", backend.log_text("accounts"))
    assert re.search(rf'ranked leave reported.*uid={ua.uid}.*kind="?opponent_left"?', server), server[-3000:]


@pytest.mark.slow
def test_ranked_set_after_an_opponent_who_quit_and_left(backend: OnlineBackend,
                                                        dolphin: Callable[..., DolphinInstance],
                                                        gpu_backend: str) -> None:
    """Bug report #1213: the opponent quit game 1 (the PS3 port can in Ranked) and then left the
    set. The CSS kept "<name> quit - Press START" through the next sets, and none of them started:
    no step is asked for under that hold, and the ping check, which the new opponent waits for, is
    measured on the steps. Here B quits game 1 and leaves by the CSS; the two then meet again, and
    both must get to the stage select. A stayed on its CSS, B went to the menus and back."""
    test = "ranked-quit-then-left"
    ua, ub = backend.create_user("rqla", "RQLA"), backend.create_user("rqlb", "RQLB")
    a = _boot(dolphin, "rkq-a", backend, ua, gpu_backend, test, "gameplay")
    b = _boot(dolphin, "rkq-b", backend, ub, gpu_backend, test, "gameplay")
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("ranked"), lambda: b.to_css("ranked"))
    _to_ranked_css(a, b)
    _search_ranked(a)
    _search_ranked(b)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    _paired(a, b)
    host = a if _ranked(a)["local_port"] == 0 else b
    _strike_to(host, b if host is a else a, STARTERS[0])
    # Our own games have no quit in Ranked: Unranked's (its client pause, by SESSION's mode) stands
    # in for the PS3 port's, put in on both while the match loads, before the session runs.
    online_set.wait(lambda: all(online_set.scene(g.c) == "scMelee" for g in (a, b)), 120, "game 1 loading on both")
    for g in (a, b):
        assert online_set.gstatus(g.c)["phase"] != "running", g.name
        g.c.write_mem(ppom.find_block(g.c).session + 5, bytes([1]))   # Session.mode = MODE_UNRANKED
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)), 240,
                    "game 1 running on both")
    b.steps("wait 180", "hold L+R+A+START 90")
    _both_on([a, b], online_set.CSS, "both back on the CSS")
    quit_notice = 0x2000000   # debug scratch[10]: "<name> quit" is on the status line
    online_set.wait(lambda: all(g.debug_scratch()[10] & quit_notice for g in (a, b)), 10, "the quit notice on both")
    a.shot("01-quit-press-start")

    # B leaves the set for the menus; A stays on the CSS.
    b.steps("hold B 90", "until muMenuMain 900", "wait 90")
    _wait(lambda: a.c.mm_status()["state"] == "idle", 30, "A's connection cleaned up")
    a.steps("wait 330")   # past the notice's own 5 s
    a.shot("02-opponent-left")
    b.steps("tap A", "wait 400", "until scSelctCharacter 600")

    _search_ranked(a)
    _search_ranked(b)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    _paired(a, b)
    a.steps("wait 120")
    a.shot("03-next-set")
    _both_on([a, b], SSS, "the next set: both on the stage select")


@pytest.mark.slow
def test_ranked_result_on_its_way_shows_on_the_css(backend: OnlineBackend,
                                                   dolphin: Callable[..., DolphinInstance],
                                                   gpu_backend: str) -> None:
    """Bug report #890: the opponent's game went silent mid-set and closed. The server waits its
    report grace (2 minutes) for that game's own report before it counts the set as abandoned, and
    meanwhile the CSS showed the bare old rating, which read as a set that gave no points. While
    the result is on its way the rating box says "(...)" after the rating ("???? (...)" while
    placing), then the change once the set is decided. Screenshots:
    run/artifacts/game-bridge/ranked-result-on-its-way/."""
    test = "ranked-result-on-its-way"
    ua, ub = backend.create_user("oona", "OONA"), backend.create_user("cato", "CATO")
    no_stream = {"Online": {"StreamGames": False}}
    a = _boot(dolphin, "rkw-a", backend, ua, gpu_backend, test, "gameplay", dolphin_ini=no_stream)
    b = _boot(dolphin, "rkw-b", backend, ub, gpu_backend, test, "gameplay", dolphin_ini=no_stream)
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("ranked"), lambda: b.to_css("ranked"))
    _to_ranked_css(a, b)
    _search_ranked(a)
    _search_ranked(b)
    _paired(a, b)
    host = a if _ranked(a)["local_port"] == 0 else b
    join = b if host is a else a

    _strike_to(host, join, STARTERS[0])
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (host, join)), 240,
                    "game 1 running on both")
    host.steps("wait 120")
    # The joiner's process dies (a crash, a PC gone): no report of its own (a game that closes
    # reports its own leave), gone from mm.
    join.inst.kill()
    _wait(lambda: online_set.gstatus(host.c)["disconnected"], 30, "the host sees the drop")
    _wait(lambda: online_set.scene(host.c) == online_set.CSS, 60, "the host back on the CSS")
    assert _ranked(host)["peer_gone"], _ranked(host)
    assert _ranked(host)["result_pending"], _ranked(host)
    host.inst.wait_for_log(r"GET_RANK -> GET_RANK state=1 rating=1400\.0 sets=0", timeout=30)
    host.steps("wait 60")
    host.shot("01-result-on-its-way")

    # After the server's grace the joiner abandoned the set: the host's win shows (an abandon's
    # swing, not a whole set's).
    host.inst.wait_for_log(r"GET_RANK state=2 rating=1[45]\d\d\.\d sets=1 change=\+\d+\.\d", timeout=240)
    r = _ranked(host)
    assert r["last_status"] == "ABANDONED" and not r["result_pending"] and r["change"] > 0, r
    host.steps("wait 60")
    host.shot("02-result-shown")


@pytest.mark.slow
@pytest.mark.parametrize("giver", [1, 2], ids=["host-gives-up", "joiner-gives-up"])
def test_ranked_failed_start_is_a_disconnect(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                             gpu_backend: str, giver: int) -> None:
    """A session can give up on the way into a match when a barrier's check fails. Here
    PPR_GPRB_TEST_GIVE_UP=<port> forces it; on 2026-10-12 the setups differed. Both machines must
    then end the match as a disconnect: DISCONNECTED in the HUD, back on the CSS, idle. Both report
    the opponent gone, so the set is TERMINATED and nobody is rated.

    Before, the session that gave up did not tell its game. That game played the match on alone and
    unsynced (on the joiner the local pad drove the host's fighter), and its CSS waited for a game 2
    that never came, until the player backed out and lost the set as its leaver. The other player's
    game reacts to the leave (as a peer that left, or, if it waits at the barrier, by giving up too:
    "the host left before the match started"). Run with each player giving up: the one that gives
    up is the new path. Screenshots: run/artifacts/game-bridge/ranked-failed-start-<port>/."""
    test = f"ranked-failed-start-{giver}"
    env = {"PPR_GPRB_TEST_GIVE_UP": str(giver)}   # that port's barrier gives up
    ua = backend.create_user(f"frida{giver}", "FRI" + "AB"[giver - 1])
    ub = backend.create_user(f"folke{giver}", "FOL" + "AB"[giver - 1])
    a = _boot(dolphin, "rkf-a", backend, ua, gpu_backend, test, "gameplay", env=env)
    b = _boot(dolphin, "rkf-b", backend, ub, gpu_backend, test, "gameplay", env=env)
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("ranked"), lambda: b.to_css("ranked"))
    _to_ranked_css(a, b)
    _search_ranked(a)
    _search_ranked(b)
    players = [a, b]
    _paired(a, b)
    match_id = a.c.mm_status()["match"]["match_id"]
    host = a if _ranked(a)["local_port"] == 0 else b
    join = b if host is a else a
    quitter, other = (host, join) if giver == 1 else (join, host)
    _strike_to(host, join, STARTERS[0])

    # Both games are told. GameBridge cleans the session up right after, so it is read when it
    # says so.
    seen = {}
    for g in players:
        seen[g.inst.name] = _wait(lambda g=g: (lambda st: st if st["disconnected"] else None)(
            online_set.gstatus(g.c)), 120, f"{g.inst.name}: told of the drop", interval=0.02)
    st = seen[quitter.inst.name]
    assert st["phase"] == "error" and st["error"] == "PPR_GPRB_TEST_GIVE_UP" and st["frames"] == 0, st
    st = seen[other.inst.name]
    assert st["frames"] == 0 and (
        (st["phase"] == "ended" and st["error"] == "peer gave up: PPR_GPRB_TEST_GIVE_UP") or
        (st["phase"] == "error" and st["error"] == "the host left before the match started")), st
    for g in players:
        _wait(lambda g=g: online_set.local(g.c)["hud_disconnected"] == 1, 10, f"{g.inst.name}: DISCONNECTED",
              interval=0.05)
        g.shot("01-disconnected")
    for g in players:
        _wait(lambda g=g: online_set.scene(g.c) == online_set.CSS, 60, f"{g.inst.name}: back on the CSS")
        _wait(lambda g=g: g.c.mm_status()["state"] == "idle", 30, f"{g.inst.name}: idle")
        g.steps("wait 60")
        g.shot("02-back-on-css")
        r = _ranked(g)
        assert r["peer_gone"] and not r["left_reported"], r
        log = _log(g)
        assert "GameBridge: the opponent disconnected" in log and "session running" not in log

    res = _wait(lambda: (lambda r: r if r["status"] != "ASSIGNED" else None)(
        backend._http("GET", f"/v1/ranked/result?matchId={match_id}&uid={ua.uid}")), 60, "the set settled")
    assert res["status"] == "TERMINATED" and res["rating"] is None, res
    for u in (ua, ub):
        pub = backend._http("GET", f"/user/{u.uid}?additionalFields=chatMessages,rank")
        assert pub["rank"]["ratingUpdateCount"] == 0, pub


@pytest.mark.slow
def test_setup_mismatch_logs_the_fields(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                        gpu_backend: str) -> None:
    """Bug report #40 (2026-10-17): two players' games kept refusing their matches at the barrier
    with "match setup differs" and only the two hashes in the logs, so which field differed was
    not to be known without the other player's logs. Now the state message carries the setup key
    and each machine logs the fields the other's differs in. PPR_GPRB_TEST_SETUP_DIFF=2 changes
    P2's key's last byte (a Code Menu value): both machines must name that one field, and the
    session still refuses the match as before."""
    test = "setup-mismatch-fields"
    env = {"PPR_GPRB_TEST_SETUP_DIFF": "2"}
    ua = backend.create_user("svea", "SVEA")
    ub = backend.create_user("sixten", "SIXT")
    a = _boot(dolphin, "smf-a", backend, ua, gpu_backend, test, "gameplay", env=env)
    b = _boot(dolphin, "smf-b", backend, ub, gpu_backend, test, "gameplay", env=env)
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("ranked"), lambda: b.to_css("ranked"))
    _to_ranked_css(a, b)
    _search_ranked(a)
    _search_ranked(b)
    players = [a, b]
    _paired(a, b)
    host = a if _ranked(a)["local_port"] == 0 else b
    join = b if host is a else a
    _strike_to(host, join, STARTERS[0])
    for g in players:
        _wait(lambda g=g: online_set.gstatus(g.c)["disconnected"] or None, 120,
              f"{g.inst.name}: told of the drop", interval=0.05)
    assert "PPR_GPRB_TEST_SETUP_DIFF" in _log(join)
    field = re.compile(r"gprb: P(\d)'s setup differs from ours in: (code menu value \d+ \(or a restart's restore\) "
                       r"([0-9a-f]{8}), peer ([0-9a-f]{8}))\n")
    # Every machine whose own check failed names the field (one that only heard the other give up
    # first has nothing to compare); in practice both do, as both wait at the barrier.
    found = {}
    for g, other_port in ((host, "2"), (join, "1")):
        log = _log(g)
        assert "match setup differs" in log
        if "gprb: match setup differs (local" not in log:
            continue
        m = field.search(log)
        assert m, f"{g.inst.name}: no field list in the log"
        assert m.group(1) == other_port, m.group(0)
        mine, theirs = int(m.group(3), 16), int(m.group(4), 16)
        assert mine ^ theirs == 0xFF, m.group(0)   # only the last byte, all its bits
        found[g.inst.name] = m.group(2)
    assert found, "neither machine's check failed"
    for g in players:
        _wait(lambda g=g: online_set.scene(g.c) == online_set.CSS, 60, f"{g.inst.name}: back on the CSS")
    print(found)


G_MTRAND_SEED = 0x805A00BC   # g_mtRand's seed: randi, the match's RNG (GameplayRollback.h)
CSS_RANDOM = 0x29


@pytest.mark.slow
def test_ranked_random_draws_every_game(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                        gpu_backend: str) -> None:
    """Both players on Random for a whole set (the user's, 2026-10-12: a player on Random was
    reported to be the same character in all three games of a Ranked set). Every lock-in is a
    real character drawn for that game and played, and the coin stays on Random between games.
    The draw is the game's randi (g_mtRand, the match's RNG, which the session seeds for every
    match); its state at each character step is logged for both machines. Pass: neither player's
    lock-ins are all one character (1 in 1,764 by chance), and the two players did not draw the
    same character in every game (1 in 74,088). Screenshots: run/artifacts/game-bridge/ranked-random/."""
    test = "ranked-random"
    ua, ub = backend.create_user("rory", "RORY"), backend.create_user("rita", "RITA")
    a = _boot(dolphin, "rr-a", backend, ua, gpu_backend, test, "gameplay")
    b = _boot(dolphin, "rr-b", backend, ub, gpu_backend, test, "gameplay")
    players = [a, b]
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("ranked"), lambda: b.to_css("ranked"))
    for g in players:
        B.css_pick_character(g.c, 0, CSS_RANDOM)
        g.steps("wait 30")
        assert online_set.css_panel(g.c)["char"] == CSS_RANDOM
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)
        g.shot("01-css-random")
    _search_ranked(a)
    _search_ranked(b)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    _paired(a, b)
    host = a if _ranked(a)["local_port"] == 0 else b
    join = b if host is a else a

    drawn: dict[str, list[int]] = {g.inst.name: [] for g in players}

    def note_setup(game: int, rep: dict[str, Any]) -> None:
        for g in players:
            lock = online_set.local(g.c)["lock"]
            # The coin's id stays RANDOM's (what Dolphin shows the other player), the character
            # is drawn.
            assert lock["game"] == game and lock["css"] == CSS_RANDOM, (g.inst.name, lock)
            assert lock["char_kind"] not in (0xFF, None), (g.inst.name, lock)
            # The match played the character drawn for it.
            assert f"port={_ranked(g)['local_port']}, character={lock['char_kind']}," in rep["setup"], (
                g.inst.name, lock, rep["setup"])
            drawn[g.inst.name].append(lock["char_kind"])
        print(f"game {game}: drawn {drawn}", flush=True)

    _strike_to(host, join, STARTERS[0])
    winners = {1: b, 2: a, 3: b}   # 1-1, so game 3 decides
    note_setup(1, online_set.play_game(players, 1, winner=winners[1]))
    game = 1
    while True:
        _wait(lambda: all(sum(_ranked(g)["wins"]) >= game for g in players), 30, f"game {game} counted")
        if any(_ranked(g)["set_over"] for g in players):
            break
        game += 1
        winner_port = _ranked(a)["setup"]["last_winner"]
        winner = a if _ranked(a)["local_port"] == winner_port else b
        loser = b if winner is a else a
        _both_on(players, online_set.CSS, f"game {game}: both on the CSS")
        _wait_view(loser, lambda v: v["game"] == game and v["type"] == 3, "the character step")
        for g in players:
            g.steps("wait 30")
            assert online_set.css_panel(g.c)["char"] == CSS_RANDOM, (g.inst.name, "Random kept")
        print(f"game {game}: g_mtRand at the character step "
              f"{ {g.inst.name: hex(g.c.read_u32(G_MTRAND_SEED)) for g in players} }", flush=True)
        winner.shot(f"g{game}-css-random")
        winner.steps("tap START 8", "wait 30")
        v = _wait_view(loser, lambda v: v["may_lock"], "the loser's turn")
        # The winner sees only RANDOM until the match, so the loser is not told the character
        # drawn (the user's, 2026-10-16).
        assert "picked Random" in v["text"], v
        loser.steps("tap START 8", "wait 30")
        _both_on(players, SSS, f"game {game}: both on the stage select")
        v = _wait_view(winner, lambda v: v["game"] == game and v["type"] == 1 and v["my_turn"], "the ban")
        bans, pick = v["selectable"][:2], v["selectable"][2]
        _strike(winner, bans[0], loser)
        _wait_view(winner, lambda v: v["type"] == 1 and v["my_turn"] and v["count"] == 1, "the second ban")
        _strike(winner, bans[1], loser)
        _wait_view(loser, lambda v: v["type"] == 2 and v["my_turn"], "the pick")
        B.sss_pick_stage(loser.c, pick, 0)
        note_setup(game, online_set.play_game(players, game, winner=winners[game]))

    assert game == 3, drawn
    for name, chars in drawn.items():
        assert len(set(chars)) > 1, (name, "the same character every game", drawn)
    ca, cb = drawn[a.inst.name], drawn[b.inst.name]
    assert any(x != y for x, y in zip(ca, cb)), ("both drew the same character every game", drawn)


@pytest.mark.slow
def test_ranked_poor_match_quality_aborts_and_voids(backend: OnlineBackend,
                                                     dolphin: Callable[..., DolphinInstance],
                                                     gpu_backend: str) -> None:
    """A Ranked game that runs badly for too long is aborted and the set voided, nobody rated (the
    user's, 2026-10-29, after bug report #182; Slippi's poor-performance termination since 3.6.3).
    A's game counts every 2.5 s of the match as severe (PPR_GPRB_TEST_POOR_QUALITY): game 1 is
    aborted a few seconds in by A, and B's game ends with it on A's leave. Both sessions end as a
    disconnect, both screens say why, each player's game reports the set aborted, the server voids
    it (TERMINATED, "match quality low") with no rating change for either, and back on the CSS
    each status line says "Match quality low, aborted." in red (the error state B or Z clears)."""
    test = "ranked-poor-quality"
    ua, ub = backend.create_user("rpqa", "RPQA"), backend.create_user("rpqb", "RPQB")
    a = _boot(dolphin, "rpq-a", backend, ua, gpu_backend, test, "gameplay",
              env={"PPR_GPRB_TEST_POOR_QUALITY": "1"})
    b = _boot(dolphin, "rpq-b", backend, ub, gpu_backend, test, "gameplay")
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("ranked"), lambda: b.to_css("ranked"))
    for g in (a, b):
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)
    _search_ranked(a)
    _search_ranked(b)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    players = [a, b]
    for g in players:
        _wait(lambda g=g: g.c.mm_status()["handoff"] == "started", 30, "the hand-off")
    match_id = a.c.mm_status()["match"]["match_id"]
    host = a if _ranked(a)["local_port"] == 0 else b
    join = b if host is a else a
    _both_on(players, SSS, "game 1: both on the stage select")
    _wait_view(host, lambda v: v["type"] == 1 and v["my_turn"], "the host's strike")
    _strike(host, STARTERS[1], join)
    _wait_view(join, lambda v: v["my_turn"], "the joiner's turn")
    _strike(join, STARTERS[3], host)
    _strike(join, STARTERS[4], host)
    _strike(host, STARTERS[2], join)
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in players), 240,
                    "game 1 running on both")

    for g in players:
        _wait(lambda g=g: online_set.gstatus(g.c)["quality_aborted"], 30, f"{g.inst.name}: the abort")
        _wait(lambda g=g: _ranked(g)["quality_aborted"], 30, f"{g.inst.name}: the set reported aborted")
    a.shot("01-aborted")
    b.shot("01-aborted")
    for g in players:
        st = online_set.gstatus(g.c)
        assert st["disconnected"] and st["phase"] != "running", st
        r = _ranked(g)
        assert not r["left_reported"] and r["wins"] == [0, 0], r
    assert "aborting the match" in _log(a), _log(a)[-3000:]
    assert "aborted the match: its quality is low" in _log(b), _log(b)[-3000:]

    for u in (ua, ub):
        res = _wait(lambda u=u: (lambda r: r if r["status"] != "ASSIGNED" else None)(
            backend._http("GET", f"/v1/ranked/result?matchId={match_id}&uid={u.uid}")), 60, "the set settled")
        assert res["status"] == "TERMINATED" and res["reason"] == "match quality low", res
        assert res["rating"] is None, res
        pub = backend._http("GET", f"/user/{u.uid}?additionalFields=chatMessages,rank")
        assert pub["rank"]["ratingUpdateCount"] == 0 and pub["rank"]["ratingOrdinal"] == DEFAULT_RATING, pub

    # Back on the CSS: the status line says why, as an error.
    for g in players:
        online_set.wait(lambda g=g: online_set.scene(g.c) == online_set.CSS, 60, f"{g.inst.name}: the CSS")
        _wait(lambda g=g: g.debug_scratch()[1] >> 4 == 4, 30, f"{g.inst.name}: the CSS's error state")
        _wait(lambda g=g: "error='Match quality low, aborted.'" in _log(g), 10, f"{g.inst.name}: the line")
        g.shot("02-css-line")


@pytest.mark.slow
def test_ranked_pc_slowing_down_mid_set_loses_it(backend: OnlineBackend,
                                                 dolphin: Callable[..., DolphinInstance],
                                                 gpu_backend: str) -> None:
    """A player whose own PC slows down after the set's first seconds loses the set, instead of
    getting it voided (2026-10-29: a game that starts fast and is slowed down on purpose is that
    player's loss). A's game counts every 2.5 s
    from frame 1200 of each match as severe and as its own PC's
    (PPR_GPRB_TEST_POOR_QUALITY_AFTER): game 1 runs normally for 20 s, then A aborts it. A's game
    reports the abort with cause "self", not early; B's with its own view. The server makes it
    A's loss (ABANDONED, "abandoned by <A>: match quality low", mm_matches.fault A): B's rating
    goes up, A's down."""
    test = "ranked-pc-slows-down"
    ua, ub = backend.create_user("rsda", "RSDA"), backend.create_user("rsdb", "RSDB")
    a = _boot(dolphin, "rsd-a", backend, ua, gpu_backend, test, "gameplay",
              env={"PPR_GPRB_TEST_POOR_QUALITY_AFTER": "1200"})
    b = _boot(dolphin, "rsd-b", backend, ub, gpu_backend, test, "gameplay")
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("ranked"), lambda: b.to_css("ranked"))
    for g in (a, b):
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)
    _search_ranked(a)
    _search_ranked(b)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    players = [a, b]
    for g in players:
        _wait(lambda g=g: g.c.mm_status()["handoff"] == "started", 30, "the hand-off")
    match_id = a.c.mm_status()["match"]["match_id"]
    host = a if _ranked(a)["local_port"] == 0 else b
    join = b if host is a else a
    _both_on(players, SSS, "game 1: both on the stage select")
    _wait_view(host, lambda v: v["type"] == 1 and v["my_turn"], "the host's strike")
    _strike(host, STARTERS[1], join)
    _wait_view(join, lambda v: v["my_turn"], "the joiner's turn")
    _strike(join, STARTERS[3], host)
    _strike(join, STARTERS[4], host)
    _strike(host, STARTERS[2], join)
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in players), 240,
                    "game 1 running on both")

    for g in players:
        _wait(lambda g=g: online_set.gstatus(g.c)["quality_aborted"], 90, f"{g.inst.name}: the abort")
        _wait(lambda g=g: _ranked(g)["quality_aborted"], 30, f"{g.inst.name}: the set reported aborted")
    assert re.search(r"aborting the match \(link \d+, this PC \d+, the other PC \d+: self\)", _log(a)), \
        _log(a)[-3000:]
    assert "match quality poor from the set's start" not in _log(a), _log(a)[-3000:]
    assert re.search(r"Ranked: set \S+ aborted, its match quality is low \(seen here: self\)", _log(a)), \
        _log(a)[-3000:]
    assert "in its first seconds" not in _log(a) and "in its first seconds" not in _log(b)

    res = {}
    for u in (ua, ub):
        res[u.uid] = _wait(lambda u=u: (lambda r: r if r["status"] != "ASSIGNED" else None)(
            backend._http("GET", f"/v1/ranked/result?matchId={match_id}&uid={u.uid}")), 180, "the set settled")
    ra, rb = res[ua.uid], res[ub.uid]
    assert ra["status"] == "ABANDONED" and ra["winner"] == ub.uid, ra
    assert ra["reason"] == f"abandoned by {ua.uid}: match quality low", ra
    assert ra["rating"]["change"] < 0 < rb["rating"]["change"], (ra, rb)



@pytest.fixture
def fresh_backend() -> Iterator[OnlineBackend]:
    """A backend for one test: the Ranked tests count the server's rows and log lines as if they were
    alone on it, and each crossplay variant runs the same test again."""
    be = _make_backend()
    try:
        yield be
    finally:
        be.stop()


# Crossplay (docs/design/brawl-online-core.md §10.2): Ranked with EmissaryRecomp players, against a
# Dolphin (vs_dolphin) and against each other (vs_recomp). PPHARNESS_RECOMP names the build.
@pytest.mark.slow
@crossplay.VARIANTS
def test_ranked_crossplay(variant: str, fresh_backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                          gpu_backend: str, monkeypatch: pytest.MonkeyPatch) -> None:
    """A rated set: game 1 blind pick, strikes, the winner's bans and the loser's pick, reports
    with each player's engine, the ratings."""
    crossplay.run(variant, "rk-b$", "rk-[ab]$", monkeypatch, fresh_backend, dolphin,
                  lambda d: test_ranked_set_is_rated(fresh_backend, d, gpu_backend))


@pytest.mark.slow
@crossplay.VARIANTS
def test_ranked_random_crossplay(variant: str, fresh_backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                 gpu_backend: str, monkeypatch: pytest.MonkeyPatch) -> None:
    """RANDOM in the strikes and picks of every game."""
    crossplay.run(variant, "rr-a$", "rr-[ab]$", monkeypatch, fresh_backend, dolphin,
                  lambda d: test_ranked_random_draws_every_game(fresh_backend, d, gpu_backend))


@pytest.mark.slow
@crossplay.VARIANTS
def test_ranked_desync_crossplay(variant: str, fresh_backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                 gpu_backend: str, monkeypatch: pytest.MonkeyPatch) -> None:
    """Desync recovery: the game restarted from the last agreed frame, the recomp being the machine
    whose memory is changed (A)."""
    crossplay.run(variant, "rkd-a$", "rkd-[ab]$", monkeypatch, fresh_backend, dolphin,
                  lambda d: test_ranked_desync_restarts_the_game(fresh_backend, d, gpu_backend), desyncs_expected=True)


@pytest.mark.slow
@pytest.mark.parametrize("how", ["window", "x"])
@crossplay.VARIANTS
def test_ranked_crossplay_window_close(variant: str, how: str, fresh_backend: OnlineBackend,
                                       dolphin: Callable[..., DolphinInstance], gpu_backend: str,
                                       monkeypatch: pytest.MonkeyPatch) -> None:
    """No pause, and closing the recomp (A) abandons the set at once: the harness's stop (`window`)
    and the window's own X (`x`). No game is played, so none is reported."""
    crossplay.run(variant, f"rnp{how[0]}-a$", f"rnp{how[0]}-[ab]$", monkeypatch, fresh_backend, dolphin,
                  lambda d: test_ranked_has_no_pause_and_closing_abandons(fresh_backend, d, gpu_backend, how),
                  game_reports=False, sessions=False)
