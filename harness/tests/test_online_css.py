"""The online character select: its rules and the connect-code keypad.

Two things the online CSS (game-code/PPOnline) has to get right, checked in real P+ with the
plugin (docs/game-code.md §6 "Rules (item 2)", §7 "The keypad"):

1. Nothing in the rules is the player's choice online (Slippi): the CSS's ITEM and STAGE
   buttons (P+'s item switch, random stage switch and hazard switch) are hidden and do nothing,
   the Code Menu does not open, and the match setup forces the ruleset, so settings left over
   from offline play (or changed on another menu) never reach an online match; the player's
   own settings come back when the menus load.
2. The connect-code keypad: a "PLYR#123" placeholder in the empty field, a '#' key on the
   letters page that turns to the digits at once, erasing the '#' turns back, keys that cannot
   be valid where the cursor is are refused.

Screenshots: run/design/online-css/<test>/. Needs the real Dolphin build, a video backend, the
built plugin and the server binaries plus Postgres, as test_online_game.py.
"""

from __future__ import annotations

import configparser
import json
import os
import struct
import time
from pathlib import Path
from typing import Any, Callable, Iterator

import pytest

from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance

from test_online import _make_backend, _wait
from test_online_game import (ROOT, Game, _boot, _connected_direct, _p2p_through_netsim,  # noqa: F401
                              backend, online_set, ppom)
from ppharness import brawl as B

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu]

SHOTS = ROOT / "run" / "design" / "online-css"

# PPOM DEBUG scratch words (game-code/PPOnline, docs/game-code.md §5)
SCR_CSS = 15      # locked ITEM/STAGE presses (low byte) | keypad page << 8 | refused keys << 16

# muSelCharTask (the CSS task): the ITEM and STAGE buttons' models; a ScnMdlSimple's +0xCC flags
# have 0x60 set while nwSMSetVisibility hides it.
TASK_ITEM, TASK_STAGE = "MenSelchrState0005_TopN", "MenSelchrState0006_TopN"   # (B.css_model)
HAND_X = 0x90
HAND_BUTTON = 0xAC
BUTTON_ITEM, BUTTON_STAGE = 0x19, 0x1A
ITEM_XY, STAGE_XY = (27.0, 20.0), (27.0, 17.0)   # hand coordinates over the two buttons
RECORD_MENU = 0x9017BE50          # gmGlobalRecord+0x810: item frequency, +8 item switch
CODE_MENU_STATE = 0x804E0034      # 4 while P+'s Code Menu is drawn
CODE_MENU_COMBO = [{"buttons": ["L", "R"], "l": 255, "r": 255, "hold": 6},
                   {"buttons": ["L", "R", "DDOWN"], "l": 255, "r": 255, "hold": 4},
                   {"hold": 4}]


def _u(c: Any, a: int) -> int:
    return c.read_u32(a)


def _task(g: Game) -> int:
    return _u(g.c, _u(g.c, _u(g.c, 0x805A0060) + 4) + 0x400)


def _hidden(g: Game, model: str) -> bool:
    mdl = _u(g.c, B.css_model(g.c.read_mem, _task(g), model) + 0xC)
    return bool(_u(g.c, mdl + 0xCC) & 0x60)


def _hand(g: Game) -> int:
    area = _u(g.c, _task(g) + 0x44)
    return _u(g.c, area + 0x1A8)


def _scratch(g: Game, i: int) -> int:
    return g.debug_scratch()[i]


def _shots(test: str, g: Game) -> None:
    g.out = SHOTS / test
    g.out.mkdir(parents=True, exist_ok=True)


# --------------------------------------------------------------------------- 1. rules


def test_online_css_settings_are_locked(backend: OnlineBackend,
                                        dolphin: Callable[..., DolphinInstance],
                                        gpu_backend: str) -> None:
    """On the online CSS the ITEM and STAGE buttons are hidden and A where they are opens
    nothing (the item switch, the random stage and hazard switches stay as they are); L+R+Down
    does not open P+'s Code Menu (its activation is OFF online). Checked on the Direct and the
    Unranked CSS."""
    u = backend.create_user("nils", "NILS")
    g = _boot(dolphin, "game-l", backend, u, gpu_backend, "css-locked", "record")
    _shots("css-locked", g)
    g.to_main_menu()
    g.to_online_page()
    for mode in ("direct", "unranked"):
        if mode == "unranked":
            g.steps("hold B 90", "until muMenuMain 900", "wait 60", "tap B", "wait 60")
        g.to_css(mode)
        g.steps("wait 20")
        assert _hidden(g, TASK_ITEM) and _hidden(g, TASK_STAGE), mode
        before = (g.c.read_mem(RECORD_MENU, 0x10), B.read_stage_switch(g.c.read_mem))
        g.shot(f"{mode}-01-css")
        for i, (xy, button) in enumerate(((ITEM_XY, BUTTON_ITEM), (STAGE_XY, BUTTON_STAGE))):
            presses = _scratch(g, SCR_CSS) & 0xFF
            g.c.write_mem(_hand(g) + HAND_X, struct.pack(">ff", *xy))
            g.steps("wait 4")
            # Hidden, the button is usually not even hit; if it is, the lock takes the press.
            hit = _u(g.c, _hand(g) + HAND_BUTTON) == button
            g.steps("tap A 8", "wait 60")
            assert _scratch(g, SCR_CSS) & 0xFF == presses + (1 if hit else 0)
            g.shot(f"{mode}-0{2 + i}-A-on-{'item' if button == BUTTON_ITEM else 'stage'}")
            assert g.scene() == "scSelctCharacter"
        assert (g.c.read_mem(RECORD_MENU, 0x10), B.read_stage_switch(g.c.read_mem)) == before
        refused = _scratch(g, SCR_CSS) >> 24
        g.c.pad_script(0, CODE_MENU_COMBO)
        g.steps("wait 40")
        assert _u(g.c, CODE_MENU_STATE) != 4, "P+'s Code Menu opened on the online CSS"
        # Its activation is OFF online: it never opened, so the plugin's fallback closed nothing.
        assert _u(g.c, _code_menu_value(g, CODE_MENU_ACTIVATION)) == CODE_MENU_OFF
        assert _scratch(g, SCR_CSS) >> 24 == refused, "the Code Menu opened and was closed"
        g.shot(f"{mode}-04-code-menu-combo")
        # The CSS is not left frozen (the Code Menu stops the menus while it is open).
        x0 = struct.unpack(">f", g.c.read_mem(_hand(g) + HAND_X, 4))[0]
        g.steps("stick left 20")
        assert struct.unpack(">f", g.c.read_mem(_hand(g) + HAND_X, 4))[0] < x0 - 1
        # The READY TO FIGHT banner: shown while START would search or open the keypad, hidden
        # over the keypad and while searching, and A where it is starts nothing either way.
        _a_on_banner(g, f"{mode}-05-A-on-banner-idle", shown=True)
        if mode == "direct":
            assert _scratch(g, 12) & 0x80000000, "the own connect code is not shown"
            g.shot("direct-06-own-code")
            g.open_keypad()
            assert _hidden(g, TASK_READY), "READY TO FIGHT over the keypad"
            g.type_code("ZZZZ#999")
        else:
            n = g.finds()
            g.press_until("START", lambda: g.finds() > n, "FIND_OPPONENT")
        _wait(g.locked, 10, "the search")
        _a_on_banner(g, f"{mode}-07-A-on-banner-searching", shown=False)
        g.press_until("Z", lambda: g.c.mm_status()["state"] == "idle", "Z to cancel")
        g.steps("wait 10")
        assert not _hidden(g, TASK_READY), "no READY TO FIGHT after cancelling the search"


TASK_READY = "MenSelchrReady_TopN"   # the READY TO FIGHT banner
HAND_TARGET = 0x80          # 5 = over the banner
BANNER_XY = (0.0, -3.0)


def _picks_stage(g: Game) -> bool:
    """Direct, between games: this player lost the last game and picks the next stage."""
    port = online_set.local(g.c)["local_port"]
    return bool(online_set.session(g.c)["players"][port].get("picks_stage"))


def _a_on_banner(g: Game, shot: str, shown: bool) -> None:
    """A with the hand where Brawl's READY TO FIGHT banner is (all characters chosen): the
    banner is shown only while START would ready the player (`shown`), the hand is never over
    it, and the CSS stays (its own start would leave for Brawl's network stage vote, which hangs
    the game)."""
    assert _hidden(g, TASK_READY) != shown, f"READY TO FIGHT {'hidden' if shown else 'shown'}"
    g.c.write_mem(_hand(g) + HAND_X, struct.pack(">ff", *BANNER_XY))
    g.steps("wait 4")
    assert _u(g.c, _hand(g) + HAND_TARGET) != 5
    polls = g.c.status().input_polls
    g.steps("tap A 8", "wait 90")
    assert g.scene() == "scSelctCharacter"
    assert g.c.status().input_polls > polls + 60, "the game stopped"
    assert _scratch(g, 10) & 0xFF != 0x3F, "the CSS was left by its own start"
    g.shot(shot)


@pytest.mark.slow
def test_ready_banner_between_games(backend: OnlineBackend,
                                    dolphin: Callable[..., DolphinInstance],
                                    gpu_backend: str) -> None:
    """Connected, between games of a Direct set (both back on the CSS after game 1): READY TO
    FIGHT is up on both until START locks in, A on it starts nothing on either side; both stay
    connected."""
    a, b, ua, ub = _connected_direct(backend, dolphin, gpu_backend, "banner-between", ("tara", "udo"))
    for g in (a, b):
        _shots("banner-between", g)
    online_set.play_game([a, b], 1)
    online_set.wait(lambda: all(online_set.scene(g.c) == online_set.CSS for g in (a, b)), 120,
                    "both back on the CSS")
    for g in (a, b):
        g.steps("wait 60")
        _a_on_banner(g, f"{g.name}-A-on-banner-between-games", shown=True)
        assert g.c.mm_status()["state"] == "connection_success"
    # START locks in the winner (once both are, both go on to the stage select: every player
    # picks in Direct): its banner goes, the loser's stays.
    last = online_set.session(a.c)["last_winner"]
    winner = next(g for g in (a, b) if online_set.local(g.c)["local_port"] == last)
    winner.press_until("START", winner.locked, "the lock-in")
    winner.steps("wait 10")
    assert _hidden(winner, TASK_READY), "READY TO FIGHT while locked in"
    winner.shot(f"{winner.name}-locked-in")
    loser = b if winner is a else a
    assert not _hidden(loser, TASK_READY)


@pytest.mark.slow
def test_stale_settings_do_not_reach_the_match(backend: OnlineBackend,
                                               dolphin: Callable[..., DolphinInstance],
                                               gpu_backend: str) -> None:
    """Player A's machine carries settings of its own into an online Direct match: items on
    (frequency high, every switch on, as set offline or on the CSS's item switch), the hazard
    switch on (P+'s stage select keeps it in GameGlobal+0x14 +0x25 from the last offline pick)
    and 1 stock. The match setup forces the online ruleset on both machines: the same item
    frequency (none), hazards off (the default since 2026-10-12), stocks and pause, the session runs with agreeing confirmed
    frames, and A's own settings come back when its menus load.
    With the plugin before this change (PPHARNESS_PLUGIN) the same steps show what reached the
    match: see docs/game-code.md §6 "Rules (item 2)"."""
    stale: dict[str, Any] = {}

    def make_stale(g: Game) -> None:
        """What player A's machine brings: the item switch's frequency High and every switch on
        (the bytes the CSS's ITEM screen writes, docs/game-code.md §6), P+'s hazard switch on
        for the stage (the last offline stage select's pick) and a 1-stock rule."""
        m = B.Mem(g.c.read_mem)
        g.c.write_mem(RECORD_MENU, b"\x03")
        g.c.write_mem(RECORD_MENU + 8, b"\xff" * 8)
        st = m.chain(B.GAME_GLOBAL_PTR, B.GG_SEL_STAGE_DATA)
        g.c.write_mem(st + 0x25, b"\x00")
        rule = m.chain(B.GAME_GLOBAL_PTR, B.GG_SET_RULE)
        g.c.write_mem(rule + 4, b"\x01")
        # P+'s Code Menu: Big Head Mode on, hitstun x0.5, P1 infinite shield, and its
        # activation "PM 3.6" (not in a match).
        for name, value in CODE_MENU_STALE.items():
            g.c.write_mem(_code_menu_value(g, name), value)
        g.c.write_mem(_code_menu_value(g, CODE_MENU_ACTIVATION), struct.pack(">I", 1))
        stale.update(record=g.c.read_mem(RECORD_MENU, 0x10), hazard=0, stocks=1,
                     code_menu={k: v for k, (v, _d) in _code_menu_values(g).items()})

    a, b, ua, ub = _connected_direct(backend, dolphin, gpu_backend, "stale-settings", ("olga", "piet"),
                                     test_rules=False, before_online=(make_stale, None))
    for g in (a, b):
        _shots("stale-settings", g)
    facts: dict[str, Any] = {}
    online_set.wait(lambda: all(online_set.scene(g.c) == "scMelee" for g in (a, b)), 120,
                    "both in the match")
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)), 240,
                    "the match to run on both")
    a.steps("wait 600")
    for g in (a, b):
        mm = B.Mem(g.c.read_mem).chain(B.GAME_GLOBAL_PTR, B.GG_MODE_MELEE)
        raw = g.c.read_mem(mm, 0x98 + 2 * 0x5C)
        facts[g.name] = {"item_frequency": raw[B.MM_ITEM_FREQUENCY],
                         "hazards_off": bool(raw[0x29] & 0x20),
                         "stocks": [raw[0x98 + 4], raw[0x98 + 0x5C + 4]],
                         "rule": raw[0x08:0x28].hex(),
                         "code_menu": {n: v for n, (v, _d) in _code_menu_values(g).items()}}
        g.shot("01-in-match")
    cks = _confirm_checksums(a, b)
    facts["checksums"] = cks
    facts["gprb"] = {g.name: {k: online_set.gstatus(g.c).get(k) for k in ("phase", "error")}
                     for g in (a, b)}
    print(facts)
    fa, fb = facts[a.name], facts[b.name]
    assert fa == fb, facts
    assert fa["item_frequency"] == 0 and fa["hazards_off"] and fa["stocks"] == [4, 4], facts
    # The Code Menu: the same on both, the stale lines back at P+'s defaults (B never changed).
    for name in CODE_MENU_STALE:
        k = next(k for k in fa["code_menu"] if k.startswith(name))
        assert fa["code_menu"][k] == 0 or name == "Hitstun Multiplier", (k, fa["code_menu"][k])
        assert struct.pack(">I", fa["code_menu"][k]) != CODE_MENU_STALE[name], k
    # Its activation is OFF online, whatever A had (codeMenuOff).
    k = next(k for k in fa["code_menu"] if k.startswith(CODE_MENU_ACTIVATION))
    assert fa["code_menu"][k] == CODE_MENU_OFF, (k, fa["code_menu"][k])
    assert cks["compared"] > 100 and cks["mismatches"] == 0, cks
    # A's own settings are back once it leaves for the menus: B goes, A's match ends (the
    # disconnect flow), A holds B on its CSS.
    b.inst.kill()
    online_set.wait(lambda: online_set.scene(a.c) == online_set.CSS, 120, "A back on the CSS")
    a.steps("wait 60", "hold B 90", "until muMenuMain 900", "wait 30")
    m = B.Mem(a.c.read_mem)
    assert a.c.read_mem(RECORD_MENU, 0x10) == stale["record"]
    assert a.c.read_mem(m.chain(B.GAME_GLOBAL_PTR, B.GG_SEL_STAGE_DATA) + 0x25, 1)[0] == stale["hazard"]
    assert a.c.read_mem(m.chain(B.GAME_GLOBAL_PTR, B.GG_SET_RULE) + 4, 1)[0] == stale["stocks"]
    assert {k: v for k, (v, _d) in _code_menu_values(a).items()} == stale["code_menu"]
    a.shot("02-menus-own-settings-back")


# Rules the server sends that differ from P+'s competitive set in every field
# (server/crates/common/src/rules.rs; docs/design/room-rules.md section 3).
SERVER_RULES = {"style": "stock", "stocks": 3, "timeMinutes": 5, "damageRatio": 1.5,
                "teamAttack": False, "pause": "hold", "itemFrequency": 1,
                "itemSwitch": [0, 6, 0, 0, 0, 0, 0, 0], "hazards": False, "autoLCancel": True,
                "inputAssist": True}
# P+'s Code Menu also has per-player auto L-cancel lines (0 OFF / 1 ON / 2 Modified); the rules
# menu's AUTO L-CANCEL is the set rule's +0xB, and the Code Menu lines stay at their defaults.
CODE_MENU_ALC = "Automatic L-Cancelling"


@pytest.fixture(scope="module")
def rules_backend(tmp_path_factory: pytest.TempPathFactory) -> Iterator[OnlineBackend]:
    """The server with Direct's rules set to SERVER_RULES."""
    rulesets = json.loads((ROOT / "server" / "config" / "rulesets.json").read_text(encoding="utf-8"))
    rulesets["direct"]["rules"] = SERVER_RULES
    path = tmp_path_factory.mktemp("rulesets") / "rulesets.json"
    path.write_text(json.dumps(rulesets), encoding="utf-8")
    be = _make_backend(rulesets_file=path)
    try:
        yield be
    finally:
        be.stop()


@pytest.mark.slow
def test_server_rules_reach_the_match(rules_backend: OnlineBackend,
                                      dolphin: Callable[..., DolphinInstance],
                                      gpu_backend: str) -> None:
    """The match's rules come from the server (get-ticket-resp `rules`, PPOM v6 SESSION Rules):
    Direct's rules here differ from P+'s set in every field (3 stocks, a 5-minute stock time
    limit, damage 1.5, no team attack, hold-START pause, items low, hazards off, auto L-cancel and
    input assist on). Dolphin takes them from its ticket into SESSION on both machines, the match
    setup puts them into Brawl's set rule (where P+'s rules menu keeps them, docs/game-code.md
    section 14), the items and the hazard switch, P+ copies auto L-cancel and input assist into the
    match (gmGlobalModeMelee+0xE5 bits 0 and 1), the setup key (which now covers all of that) agrees
    and the match runs with agreeing confirmed frames. A's own settings come back in its menus."""
    own_rule: dict[str, bytes] = {}

    def remember(g: Game) -> None:
        m = B.Mem(g.c.read_mem)
        own_rule["rule"] = g.c.read_mem(m.chain(B.GAME_GLOBAL_PTR, B.GG_SET_RULE), 0x10)

    a, b, ua, ub = _connected_direct(rules_backend, dolphin, gpu_backend, "server-rules", ("quin", "rosa"),
                                     test_rules=False, before_online=(remember, None))
    for g in (a, b):
        _shots("server-rules", g)
        assert g.c.mm_status()["match"]["rules"] == SERVER_RULES, g.c.mm_status()["match"]
    online_set.wait(lambda: all(online_set.scene(g.c) == "scMelee" for g in (a, b)), 120,
                    "both in the match")
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)), 240,
                    "the match to run on both")
    a.steps("wait 600")
    facts: dict[str, Any] = {}
    for g in (a, b):
        m = B.Mem(g.c.read_mem)
        mm = m.chain(B.GAME_GLOBAL_PTR, B.GG_MODE_MELEE)
        raw = g.c.read_mem(mm, 0x98 + 2 * 0x5C)
        alc_assist = g.c.read_mem(mm + 0xE5, 1)[0] & 3
        rule = g.c.read_mem(m.chain(B.GAME_GLOBAL_PTR, B.GG_SET_RULE), 0x10)
        values = _code_menu_values(g)
        facts[g.name] = {
            "session_rules": ppom.read_session(g.c, ppom.find_block(g.c))["rules"],
            "style": rule[2] & 7, "target": rule[3], "stocks_rule": rule[4], "damage": rule[6],
            "time_limit": rule[8], "team_attack": rule[9], "pause": rule[0xA],
            "alc_rule": rule[0xB], "assist_rule": rule[0xC], "alc_assist_match": alc_assist,
            "item_frequency": raw[B.MM_ITEM_FREQUENCY], "item_switch": raw[0x30:0x40].hex(),
            "hazards_off": bool(raw[0x29] & 0x20),
            "stocks": [raw[0x98 + 4], raw[0x98 + 0x5C + 4]],
            "alc": [v for k, (v, _d) in values.items() if k.startswith(CODE_MENU_ALC)],
            "code_menu": {k: v for k, (v, _d) in values.items()},
        }
        g.shot("01-in-match")
    cks = _confirm_checksums(a, b)
    print(facts, cks)
    fa, fb = facts[a.name], facts[b.name]
    assert fa == fb, facts
    assert fa["session_rules"] == SERVER_RULES, fa
    assert (fa["style"], fa["target"], fa["stocks_rule"], fa["damage"], fa["time_limit"], fa["team_attack"],
            fa["pause"], fa["alc_rule"], fa["assist_rule"]) == (1, 0, 3, 15, 5, 0, 0, 1, 1), fa
    assert fa["alc_assist_match"] == 3, fa   # P+ took both into the match
    assert fa["item_frequency"] == 1 and fa["hazards_off"] and fa["stocks"] == [3, 3], fa
    assert fa["alc"] == [0, 0, 0, 0], fa      # the Code Menu's own lines: P+'s defaults
    assert cks["compared"] > 100 and cks["mismatches"] == 0, cks
    # A's own rules come back with its menus.
    b.inst.kill()
    online_set.wait(lambda: online_set.scene(a.c) == online_set.CSS, 120, "A back on the CSS")
    a.steps("wait 60", "hold B 90", "until muMenuMain 900", "wait 30")
    m = B.Mem(a.c.read_mem)
    assert a.c.read_mem(m.chain(B.GAME_GLOBAL_PTR, B.GG_SET_RULE), 0x10) == own_rule["rule"]
    a.shot("02-menus-own-settings-back")


CODE_MENU_BASE, CODE_MENU_SIZE = 0x804E0000, 0x2520
CODE_MENU_ACTIVATION, CODE_MENU_OFF = "Code Menu Activation", 2   # Default, PM 3.6, OFF
CODE_MENU_STALE = {"Big Head Mode": struct.pack(">I", 1),
                   "Hitstun Multiplier": struct.pack(">f", 0.5),
                   "Infinite Shield": struct.pack(">I", 1)}


def _code_menu_lines(g: Game) -> list[tuple[str, int]]:
    """P+'s Code Menu value lines as (text, address), found the way the plugin finds them
    (online_menu.cpp codeMenuLine): value at +8, default at +0x10."""
    d = g.c.read_mem(CODE_MENU_BASE, CODE_MENU_SIZE)
    out = []
    for o in range(0, len(d) - 0x20, 4):
        size, typ, text = struct.unpack_from(">H", d, o)[0], d[o + 2], d[o + 6]
        if size & 3 or not 0x20 <= size <= 0x400 or o + size > len(d) or typ > 2 or not 0x1C <= text < size:
            continue
        if typ == 0:
            q = struct.unpack_from(">I", d, o + 0x18)[0]
            if not CODE_MENU_BASE <= q < CODE_MENU_BASE + CODE_MENU_SIZE:
                continue
        elif text != 0x20:
            continue
        t = d[o + text:o + size].split(b"\0")[0]
        if t[:1].isalpha() and b"%" in t and all(0x20 <= c < 0x7F for c in t):
            out.append((t.decode(), CODE_MENU_BASE + o))
    return out


def _code_menu_value(g: Game, name: str) -> int:
    """The value address of the first line whose text starts with `name`."""
    return next(a for t, a in _code_menu_lines(g) if t.startswith(name)) + 8


def _code_menu_values(g: Game) -> dict[str, tuple[int, int]]:
    """{text@address: (value, default)} of every value line."""
    out = {}
    for t, a in _code_menu_lines(g):
        v, dflt = struct.unpack(">I4xI", g.c.read_mem(a + 8, 12))
        out[f"{t}@{a:#x}"] = (v, dflt)
    return out


def _confirm_checksums(host: Game, join: Game) -> dict[str, Any]:
    st = [online_set.gstatus(g.c) for g in (host, join)]
    limit = min(s["current_frame"] for s in st) - online_set.CONFIRM_MARGIN
    cks = [g.c.call("gprb_checksums", since=0)["rows"] for g in (host, join)]
    ma = {r[0]: r[1] for r in cks[0] if r[0] <= limit}
    mb = {r[0]: r[1] for r in cks[1] if r[0] <= limit}
    common = sorted(set(ma) & set(mb))
    bad = [f for f in common if ma[f] != mb[f]]
    return {"compared": len(common), "mismatches": len(bad), "first_mismatch": bad[0] if bad else None}


# P+'s hold-shield CSS slots (ProjectM/CSS.asm "Hold Shield for Special Fighter"): Bowser or
# Wario picked with shield held. Neither form is played online, in any mode.
CSS_GIGA_SLOT, CSS_WARIOMAN_SLOT = 0x38, 0x36
HOLD_L_START = [{"buttons": ["L"], "l": 255, "hold": 10},
                {"buttons": ["L", "START"], "l": 255, "hold": 8},
                {"buttons": ["L"], "l": 255, "hold": 30},
                {"hold": 4}]
TRANSFORMS = ("Giga Bowser", "Wario-Man")
DEBUG_STATE = ("Code Menu", "Debug Mode", "Display", "Stage Collisions", "Camera Lock")


def _banned(g: Game, words: tuple[str, ...]) -> list[str]:
    return [x for x in B.check_banned(g.c.read_mem) if any(w in x for w in words)]


def _area(g: Game) -> int:
    return _u(g.c, _task(g) + 0x44)


def test_last_pick_follows_the_controller(backend: OnlineBackend,
                                          dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """Two controllers use the same online panel. A lifted coin and a blank record preserve the last pick."""
    def previous_boot(user_dir: Path) -> None:
        picks = user_dir / "Online" / "css-picks"
        picks.mkdir(parents=True, exist_ok=True)
        (picks / "1.ini").write_text("[Selection]\nCharacter = 40\nCostume = 0\nSlotColour = 0\n")
        (picks / "3.ini").write_text("[Selection]\nCharacter = 7\nCostume = 65\nSlotColour = 6\n")

    user = backend.create_user("csspicks", "PICK")
    g = _boot(dolphin, "picks", backend, user, gpu_backend, "last-pick", "record",
              standard_controllers=(0, 2), before_launch=previous_boot)
    g.to_main_menu()
    g.steps("tap DRIGHT 4", "wait 30", "tap A", "wait 90")  # WITH ANYONE

    def enter(port: int) -> B.CssArea:
        B.tap(g.c, port, ["A"])
        B.wait_scene(g.c, [B.Scene.CSS], 800)
        B.step(g.c, 90)
        area = B.read_css_area(g.c.read_mem, 0)
        assert area and g.c.read_u32(area.area + 0x1DC) == port
        return area

    def leave(port: int) -> None:
        B.tap(g.c, port, ["B"], hold=110, release=15)
        B.wait_scene(g.c, [B.Scene.MAIN_MENU], 800)
        B.step(g.c, 90)

    assert not enter(0).placed
    mario = B.css_pick_character(g.c, 0, B.CSS_ID["mario"])
    B.tap(g.c, 0, ["X"], release=12)
    colour = g.c.read_u32(mario.area + 0x1BC)
    assert colour > 0
    B.tap(g.c, 0, ["B"])
    assert not B.read_css_area(g.c.read_mem, 0).placed
    # Simulate P+'s R on the player box with the coin lifted.
    line = g.c.read_u32(0x804E02F4)
    g.c.write_mem(line + 8, struct.pack(">I", 1))
    B.step(g.c, 12)
    leave(0)
    saved = configparser.ConfigParser()
    saved.read(g.inst.user_dir / "Online" / "css-picks" / "1.ini")
    assert int(saved["Selection"]["Character"], 0) == B.CSS_ID["mario"]
    assert int(saved["Selection"]["Costume"], 0) == colour
    assert int(saved["Selection"]["SlotColour"], 0) == 2

    fox = enter(2)
    assert fox.placed and fox.character == B.CSS_ID["fox"]
    assert g.c.read_u32(fox.area + 0x1BC) == 1
    assert g.c.read_u32(g.c.read_u32(0x804E02F4) + 8) == 5  # the local panel's slot colour
    leave(2)

    mario = enter(0)
    assert mario.placed and mario.character == B.CSS_ID["mario"]
    assert g.c.read_u32(mario.area + 0x1BC) == colour
    assert g.c.read_u32(g.c.read_u32(0x804E02F4) + 8) == 1
    leave(0)
    assert enter(2).placed
    B.tap(g.c, 2, ["START"])
    _wait(lambda: g.lock_in()["ready"], 5, "restored Fox locked in")
    assert online_set.local(g.c)["lock"]["costume"] == 0x41


def _find_slot_from(g: Game, port: int, first: int, timeout: int = 2400) -> int:
    """The hand over the grid until the character under it is a slot ``first`` or later (a mod's
    own characters); that slot. Presses nothing."""
    route = (B._serpentine(B.CSS_SCAN_X, B.CSS_SCAN_Y) +
             B._serpentine(B.CSS_SCAN_X, [y - 1.5 for y in B.CSS_SCAN_Y]))
    if B.read_css_area(g.c.read_mem, 0).placed:   # (one-frame B: the coin back in the hand)
        B.tap(g.c, port, ["B"], hold=1, release=8)
    wp, start, prev, still = 0, B.polls(g.c), None, 0
    while B.polls(g.c) - start < timeout:
        a = B.read_css_area(g.c.read_mem, 0)
        assert a is not None, "left the CSS"
        if a.hand_target == B.CSS_HAND_GRID_HOLDING and first <= a.character < 0xFF:
            B.neutral(g.c, port)
            return a.character
        tx, ty = route[wp % len(route)]
        still = still + 1 if prev and abs(a.hand_x - prev[0]) + abs(a.hand_y - prev[1]) < 0.05 else 0
        if abs(tx - a.hand_x) + abs(ty - a.hand_y) < 2.5 or still > 10:
            wp, still = wp + 1, 0
        prev = (a.hand_x, a.hand_y)
        g.c.pad_set(port, buttons=(), main=B.steer_toward(a.hand_x, a.hand_y, tx, ty, full_tilt_at=3.0))
        B.step(g.c, 1)
    B.neutral(g.c, port)
    raise AssertionError(f"no slot from {first:#x} on this build's grid")


@pytest.mark.mods_only
def test_mod_character_pick_is_kept_per_game(backend: OnlineBackend,
                                             dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """Bug report #531: a mod's own characters (slots from 0x40) were never kept, so every online
    CSS of Cobalt put back the player's last P+ pick. Each game folder keeps its own picks: P+'s
    file (here Mario) is not this build's, and the mod's character comes back."""
    import mod_adapt

    def previous_boot(user_dir: Path) -> None:
        picks = user_dir / "Online" / "css-picks"
        picks.mkdir(parents=True, exist_ok=True)
        (picks / "1.ini").write_text("[Selection]\nCharacter = 0\nCostume = 0\nSlotColour = 0\n")

    user = backend.create_user("modpick", "MODP")
    g = _boot(dolphin, "modpick", backend, user, gpu_backend, "mod-pick", "record",
              before_launch=previous_boot)
    g.to_main_menu()
    g.steps("tap DRIGHT 4", "wait 30", "tap A", "wait 90")  # WITH ANYONE

    def enter() -> B.CssArea:
        B.tap(g.c, 0, ["A"])
        B.wait_scene(g.c, [B.Scene.CSS], 800)
        B.step(g.c, 90)
        area = B.read_css_area(g.c.read_mem, 0)
        assert area
        return area

    def leave() -> None:
        B.tap(g.c, 0, ["B"], hold=110, release=15)
        B.wait_scene(g.c, [B.Scene.MAIN_MENU], 800)
        B.step(g.c, 90)

    picks = g.inst.user_dir / "Online" / "css-picks"
    assert not enter().placed   # P+'s Mario is not this build's pick
    css = _find_slot_from(g, 0, 0x40)
    placed = B.css_pick_character(g.c, 0, css)
    assert placed.placed and placed.character == css
    leave()
    saved = configparser.ConfigParser()
    saved.read(picks / mod_adapt.MOD_FOLDER / "1.ini")
    assert int(saved["Selection"]["Character"], 0) == css
    legacy = configparser.ConfigParser()
    legacy.read(picks / "1.ini")
    assert int(legacy["Selection"]["Character"], 0) == 0

    back = enter()
    assert back.placed and back.character == css, (hex(back.character), hex(css))

    # RANDOM is kept as RANDOM on the mod too (the report: after a game on RANDOM the CSS came
    # back on the P+ pick).
    rnd = B.css_pick_character(g.c, 0, B.CSS_RANDOM)
    assert rnd.placed and rnd.character == B.CSS_RANDOM
    leave()
    saved = configparser.ConfigParser()
    saved.read(picks / mod_adapt.MOD_FOLDER / "1.ini")
    assert int(saved["Selection"]["Character"], 0) == B.CSS_RANDOM, dict(saved["Selection"])
    back = enter()
    assert back.placed and back.character == B.CSS_RANDOM, hex(back.character)

    back = B.css_pick_character(g.c, 0, css)
    assert back.placed and back.character == css
    B.tap(g.c, 0, ["START"])
    _wait(lambda: g.lock_in()["ready"], 5, "restored mod character locked in")
    assert online_set.local(g.c)["lock"]["css"] == css


@pytest.mark.mods_only
@pytest.mark.slow
def test_mod_picks_come_back_after_matches(backend: OnlineBackend,
                                           dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """Bug report #531 as played: a Direct set on the mod, game 1 on RANDOM, game 2 on one of the
    mod's own characters. After each match the CSS is back on what the player picked for it."""
    def on_random(g: Game) -> None:
        a = B.css_pick_character(g.c, 0, B.CSS_RANDOM)
        assert a.placed and a.character == B.CSS_RANDOM

    a, b, _ua, _ub = _connected_direct(backend, dolphin, gpu_backend, "mod-picks-matches", ("mona", "nils"),
                                       on_css=(on_random, None))

    def back_on_css() -> B.CssArea:
        online_set.wait(lambda: all(online_set.scene(g.c) == online_set.CSS for g in (a, b)), 120,
                        "both back on the CSS")
        a.steps("wait 90")
        area = B.read_css_area(a.c.read_mem, 0)
        assert area
        return area

    online_set.play_game([a, b], 1)
    after = back_on_css()
    a.shot("after-random-game")
    assert after.placed and after.character == B.CSS_RANDOM, hex(after.character)

    css = _find_slot_from(a, 0, 0x40)
    picked = B.css_pick_character(a.c, 0, css)
    assert picked.placed and picked.character == css
    online_set.lock_in_next([a, b], 2, random_stage=True)
    assert online_set.local(a.c)["lock"]["css"] == css
    online_set.play_game([a, b], 2)
    after = back_on_css()
    a.shot("after-mod-character-game")
    assert after.placed and after.character == css, (hex(after.character), hex(css))


# REX's and Raturdays' L-loads (BrawlEx sub-slots, the card's Source/P+EX/SlotEx.asm): L on the
# character select steps the panel (muSelCharPlayerArea+0x1F0) through its slot's sub-slots. The
# slots and the sub-slots' CSS ids as both builds have them; a sub-slot's kind is its CSS id.
AREA_SUB = 0x1F0
L_TAP = [{"buttons": ["L"], "l": 255, "hold": 4}, {"hold": 10}]
# name, slot, its L-load: Ganondorf's other Ganondorf, Lucas's other Lucas, Super Sonic (banned on
# every build), Metal Mario (banned on REX by mm's games table; Raturdays plays its rebalanced one).
L_LOADS = (("ganondorf", 0x14, 0xA4), ("lucas", 0x19, 0xA8), ("sonic", 0x27, 0x8A), ("mario", 0x00, 0xA1))
# R+ 2027-01-01's new ones: Young Link, Suitless Samus, Toon Zelda, slot 0x10's, the second Dark Pit.
RPLUS_L_LOADS = (("link", 0x02, 0x3F), ("zero_suit_samus", 0x03, 0xA5), ("zelda", 0x0E, 0x5D), ("slot-10", 0x10, 0x8F),
                 ("dark_pit", 0x50, 0x98))


def _cancel_search(g: Game, name: str) -> None:
    """The Unranked search a lock-in started, cancelled: its waiting room (START held cancels it),
    back to the CSS."""
    _wait(lambda: g.scene() == "scMelee", 30, f"{name}: the waiting room")
    g.steps("wait 60")
    for _ in range(4):
        g.steps("tap START 45", "wait 60")
        if g.scene() != "scMelee":
            break
    _wait(lambda: g.scene() == "scSelctCharacter" and g.c.mm_status()["state"] == "idle", 30,
          f"{name}: the search cancelled")
    g.steps("wait 30")


def _l_load_game() -> str:
    """mm's id of the template's build, for a build with L-loads (else the test is skipped)."""
    import mod_adapt
    # By the build's key: REX and Raturdays (R+) share their card folder (rex_).
    key = mod_adapt._game_key() if mod_adapt.active() else None
    # (the games file mm gets: PPHARNESS_GAMES_FILE names one with a template's key)
    games_file = os.environ.get("PPHARNESS_GAMES_FILE") or ROOT / "server" / "config" / "games.json"
    games = json.loads(Path(games_file).read_text(encoding="utf-8"))["games"]
    gid = next((g["id"] for g in games if key and key.split(":")[-1] in g.get("codes", [])), "")
    if not gid.startswith(("rex", "rplus")):
        pytest.skip("REX's and Raturdays' L-loads")
    return gid


def _banned_kinds(g: Game, blk: Any) -> list[int]:
    """BUILD's bannedKinds (ppom.h, +0x4C, which Dolphin writes from mm's hello-resp)."""
    off, size = struct.unpack(">HH", g.c.read_mem(blk.addr + 0x18, 4))
    assert size >= 0x6C, hex(size)
    d = g.c.read_mem(blk.addr + off + 0x4C, 32)
    return [k for k in range(0x100) if d[k >> 3] & (1 << (k & 7))]


def _l_load(g: Game, slot: int) -> None:
    """The panel on `slot`, stepped to its first L-load."""
    B.css_pick_character(g.c, 0, slot)
    g.steps("wait 10")
    g.c.pad_script(0, L_TAP)
    g.steps("wait 30")
    assert (_u(g.c, _area(g) + 0x1B8), _u(g.c, _area(g) + AREA_SUB)) == (slot, 1)


@pytest.mark.mods_only
def test_l_loads_lock_in_but_banned_forms(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                          gpu_backend: str) -> None:
    """Bug report #546: no L-load was played online in REX (the lock-in took the slot, whatever L
    picked). On the Unranked CSS an L-load locks in as itself, unless it is a banned form: Super
    Sonic locks in as Sonic, and Metal Mario as Mario on REX alone. The game's list of what it
    locks in (BUILD, which Dolphin's checks of the other machine take) has them likewise."""
    gid = _l_load_game()
    metal_banned = gid == "rex-0.5"
    u = backend.create_user("lara", "LARA")
    g = _boot(dolphin, "lload", backend, u, gpu_backend, "l-loads", "record")
    _shots(f"l-loads-{gid}", g)
    g.to_main_menu()
    g.to_online_page()
    g.to_css("unranked")
    blk = ppom.find_block(g.c)
    _wait(lambda: _banned_kinds(g, blk) == ([0xA1] if metal_banned else []), 10, "the build's banned kinds")
    _wait(lambda: (0xA1 in ppom.read_build(g.c, blk)["char_kinds"]) != metal_banned, 5, "published kinds")
    kinds = ppom.read_build(g.c, blk)["char_kinds"]
    assert 0x8A not in kinds and 0x2C not in kinds and {0xA4, 0xA8} <= set(kinds), kinds
    for name, slot, alt in L_LOADS + (RPLUS_L_LOADS if gid == "rplus-2027.01.01" else ()):
        _l_load(g, slot)
        g.shot(f"{name}-l-load")
        played = not (alt == 0x8A or (alt == 0xA1 and metal_banned))
        n = g.finds()
        B.tap(g.c, 0, ["START"])
        _wait(lambda: g.finds() > n, 10, f"{name}: FIND_OPPONENT")
        g.steps("wait 20")
        lock = ppom.read_local(g.c, blk)["lock"]
        want = (alt, alt) if played else (slot, B.CHAR_KIND[name])
        assert lock["ready"] and (lock["css"], lock["char_kind"]) == want, (name, lock)
        _cancel_search(g, name)


# Combo Mode 1.2.1's L-loads: the same SlotEx table as REX's, but L held with X / Y steps the panel
# through it (its Source/P+Ex/DLC.asm, skipping an entry that repeats the one before: each of these
# slots lists itself twice, so the first L+X is sub-slot 2). name, slot, the L-load's CSS id; banned
# forms (Giga Bowser, Wario-Man) lock in as the slot.
COMBO_L_LOADS = (("fox", 0x07, 0x55, False),          # Fox (Melee)
                 ("king_dedede", 0x1F, 0x5B, False),  # King Dedede (Ultimate)
                 ("lucario", 0x20, 0x5F, False),      # Lucario (Brawl)
                 ("ganondorf", 0x14, 0x5A, False),    # Ganon
                 ("bowser", 0x0C, 0x30, True),        # Giga Bowser
                 ("wario", 0x15, 0x35, True))         # Wario-Man
# Its "Extra Fighters on Random Select": L+X on RANDOM steps +0x1E8 through Olimar, Ven and
# Greninja, who are on no slot of its grid (the codeset's table, its address at 0x804ECFC0).
# Olimar (kind 0x1A) and Greninja (0x44) are unfinished and crash: mm's bannedCharacters, so
# online the table keeps Ven alone (Build::filterRandomExtras).
COMBO_RANDOM_EXTRAS = (("olimar", 0x18), ("ven", 0x41), ("greninja", 0x44))
COMBO_RANDOM_TABLE = 0x804ECFC0
COMBO_BANNED_EXTRAS = (0x18, 0x44)
L_X_TAP = [{"buttons": ["L"], "l": 255, "hold": 6}, {"buttons": ["L", "X"], "l": 255, "hold": 6},
           {"buttons": ["L"], "l": 255, "hold": 4}, {"hold": 12}]


def _combo_game() -> str:
    """mm's id of the template's build when it is Combo Mode (else the test is skipped)."""
    import mod_adapt
    key = mod_adapt._game_key() if mod_adapt.active() else None
    games = json.loads((ROOT / "server" / "config" / "games.json").read_text())["games"]
    gid = next((g["id"] for g in games if key and key.split(":")[-1] in g.get("codes", [])), "")
    if not gid.startswith("combo"):
        pytest.skip("Combo Mode's L-loads")
    return gid


def _slot_kind(g: Game, css: int) -> int:
    """The character a CSS id plays: its entry of the build's slot table (as build.cpp reads it)."""
    import mod_adapt
    return g.c.read_mem(mod_adapt._slot_table(g.c) + css * 0x10, 1)[0]


def _combo_l_load(g: Game, slot: int, steps: int = 1) -> None:
    """The panel on `slot` (RANDOM included), stepped `steps` times with L+X. (RANDOM is in the
    last of Combo's nine rows, the hand's scan's last.)"""
    B.css_pick_character(g.c, 0, slot, timeout_frames=5400)
    g.steps("wait 10")
    for _ in range(steps):
        g.c.pad_script(0, L_X_TAP)
        g.steps("wait 30")


def _lock_and_cancel(g: Game, blk: Any, name: str) -> dict:
    n = g.finds()
    B.tap(g.c, 0, ["START"])
    _wait(lambda: g.finds() > n, 10, f"{name}: FIND_OPPONENT")
    g.steps("wait 20")
    lock = ppom.read_local(g.c, blk)["lock"]
    _cancel_search(g, name)
    return lock


@pytest.mark.mods_only
def test_combo_l_loads_lock_in_but_banned_forms(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                                gpu_backend: str) -> None:
    """Combo Mode's L-loads (Fox (Melee), King Dedede (Ultimate), Lucario (Brawl), Ganon) lock in
    as themselves on the Unranked CSS, and Bowser's and Wario's (Giga Bowser, Wario-Man) as the
    slot's own character. RANDOM steps only to its extra fighters that play online: Ven, who locks
    in as himself, and back to RANDOM (Olimar and Greninja are banned: never shown, never sent)."""
    _combo_game()
    u = backend.create_user("cora", "CORA")
    g = _boot(dolphin, "combo-lload", backend, u, gpu_backend, "combo-l-loads", "record")
    _shots("combo-l-loads", g)
    g.to_main_menu()
    g.to_online_page()
    g.to_css("unranked")
    blk = ppom.find_block(g.c)
    _wait(lambda: ppom.read_build(g.c, blk)["char_kinds"], 10, "published kinds")
    kinds = set(ppom.read_build(g.c, blk)["char_kinds"])
    assert 0x2C not in kinds and 0x2D not in kinds, sorted(kinds)
    for name, slot, alt, banned in COMBO_L_LOADS:
        _combo_l_load(g, slot)
        g.shot(f"{name}-l-load")
        assert (_u(g.c, _area(g) + 0x1B8), _u(g.c, _area(g) + AREA_SUB)) == (slot, 2), name
        lock = _lock_and_cancel(g, blk, name)
        want = (slot, _slot_kind(g, slot)) if banned else (alt, _slot_kind(g, alt))
        assert lock["ready"] and (lock["css"], lock["char_kind"]) == want, (name, lock)
        assert lock["char_kind"] in kinds, (name, lock)
    # The banned extras: their kinds are the build's banned ones, not published, and gone from
    # RANDOM's table, which keeps the codeset's order of the rest.
    banned = {_slot_kind(g, css) for css in COMBO_BANNED_EXTRAS}
    assert banned == {0x1A, 0x44} and banned <= set(_banned_kinds(g, blk)) and not banned & kinds, sorted(kinds)
    table = g.c.read_u32(COMBO_RANDOM_TABLE)
    _wait(lambda: g.c.read_mem(table, 3) == bytes([0x29, 0x41, 0xFF]), 5, "RANDOM's table online: Ven alone")
    # The lock-in's coin comes back on RANDOM with its fighter (Combo's initCharKind): one more
    # L+X is the next one, past the last RANDOM again.
    _combo_l_load(g, 0x29, 1)
    g.shot("random-ven")
    assert (_u(g.c, _area(g) + 0x1B8), _u(g.c, _area(g) + 0x1E8)) == (0x29, 1)
    lock = _lock_and_cancel(g, blk, "ven")
    assert lock["ready"] and (lock["css"], lock["char_kind"]) == (0x41, _slot_kind(g, 0x41)), lock
    assert lock["char_kind"] in kinds, lock
    _combo_l_load(g, 0x29, 1)
    g.shot("random-after-ven")
    assert (_u(g.c, _area(g) + 0x1B8), _u(g.c, _area(g) + 0x1E8)) == (0x29, 0)
    # L+Y steps the other way, also wrapping at Ven (the codeset's own last index is 3).
    l_y = [dict(t, buttons=["L", "Y"]) if t.get("buttons") == ["L", "X"] else t for t in L_X_TAP]
    for want in (1, 0):
        g.c.pad_script(0, l_y)
        g.steps("wait 30")
        assert (_u(g.c, _area(g) + 0x1B8), _u(g.c, _area(g) + 0x1E8)) == (0x29, want), want
    # Back on the main menu (not online) the codeset's table is whole again.
    g.steps("hold B 60", "until muMenuMain 600", "wait 30")
    _wait(lambda: g.c.read_mem(table, 5) == bytes([0x29, 0x18, 0x41, 0x44, 0xFF]), 10, "RANDOM's table put back")


@pytest.mark.mods_only
@pytest.mark.slow
def test_combo_l_loads_play_and_come_back_after_the_match(backend: OnlineBackend,
                                                          dolphin: Callable[..., DolphinInstance],
                                                          gpu_backend: str) -> None:
    """A Direct game of Fox (Melee) against Ven (RANDOM's one extra fighter online) plays in sync, and
    after it each CSS is back on the player's pick: Fox's slot on its L-load, RANDOM on Ven."""
    _combo_game()
    a, b, _ua, _ub = _connected_direct(backend, dolphin, gpu_backend, "combo-l-loads-match", ("cleo", "dara"),
                                       on_css=(lambda g: _combo_l_load(g, 0x07), lambda g: _combo_l_load(g, 0x29, 1)))
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)), 240,
                    "the match to run on both")
    a.steps("wait 120")
    for g in (a, b):
        _shots("combo-l-loads-match", g)
        g.shot("01-match")
    assert online_set.local(a.c)["lock"]["css"] == 0x55 and online_set.local(b.c)["lock"]["css"] == 0x41
    online_set.play_game([a, b], 1)
    online_set.wait(lambda: all(online_set.scene(g.c) == online_set.CSS for g in (a, b)), 120,
                    "both back on the CSS")
    a.steps("wait 90")
    a.shot("02-back-on-the-css")
    b.shot("02-back-on-the-css")
    assert (_u(a.c, _area(a) + 0x1B8), _u(a.c, _area(a) + AREA_SUB)) == (0x07, 2)
    assert (_u(b.c, _area(b) + 0x1B8), _u(b.c, _area(b) + 0x1E8)) == (0x29, 1)


HOLD_R_START = [{"buttons": ["R"], "r": 255, "hold": 10},
                {"buttons": ["R", "START"], "r": 255, "hold": 8},
                {"buttons": ["R"], "r": 255, "hold": 30},
                {"hold": 4}]


def _exit_shield_table(g: Game) -> bytes | None:
    """Cobalt's L-loads ("BrawlEX Hold Shield Rewrite v4", the card's Source/ProjectM/CSS.asm):
    the table its hook on the CSS exit's ZSS line (0x8068482C) reads, CSS id -> the CSS id played
    with L held as the CSS is left; None on a build without that hook."""
    op = _u(g.c, 0x8068482C)
    if op & 0xFC000003 != 0x48000000:
        return None
    d = op & 0x03FFFFFC
    h = 0x8068482C + (d - 0x04000000 if d & 0x02000000 else d)
    w = struct.unpack(">6I", g.c.read_mem(h, 24))
    if w[0] >> 16 != 0x2C1D or w[2:4] != (0x48000005, 0x7C8802A6) or w[4] >> 16 != 0x3884 or w[5] != 0x7FBD20AE:
        return None
    off = struct.unpack(">h", struct.pack(">H", w[4] & 0xFFFF))[0]
    return g.c.read_mem(h + 0xC + off, w[0] & 0xFFFF)


@pytest.mark.mods_only
def test_cobalt_l_loads_lock_in_with_l_held(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                            gpu_backend: str) -> None:
    """Bug report #631: no L-load of Cobalt was played online. Cobalt plays a slot's L-load when L
    is held as its CSS is left, which the online CSS never is; the online CSS plays it the same way
    unless mm's games table bans it (`bannedCharacters`), and Cobalt's entry bans every L-load of
    its table (bug report #785 added the last one, Kirby's Knuckle Joe 0x5F) but Ice Climbers'
    solo Popo, which is online on no build, and Bowser's Giga Bowser and Wario's Wario-Man, banned
    everywhere. On the Unranked CSS, START with L held plays Kirby, Bowser and Mario as themselves,
    as do START alone and START with R held (Cobalt's AltR costume button, which its codeset takes
    out of the L-load check) on Kirby."""
    u = backend.create_user("liza", "LIZA")
    g = _boot(dolphin, "cobalt-lload", backend, u, gpu_backend, "cobalt-l-loads", "record")
    _shots("cobalt-l-loads", g)
    g.to_main_menu()
    g.to_online_page()
    g.to_css("unranked")
    table = _exit_shield_table(g)
    if table is None:
        pytest.skip("Cobalt's hold-shield L-loads")
    blk = ppom.find_block(g.c)
    kinds = _slot_kinds(g)
    kirby, mario, bowser = B.CSS_ID["kirby"], B.CSS_ID["mario"], B.CSS_ID["bowser"]
    locked = ppom.read_build(g.c, blk)["char_kinds"]
    assert kinds[table[bowser]] == 0x2C, hex(table[bowser])   # Giga Bowser
    assert table[mario] == 0x7C, hex(table[mario])            # Dr. Mario
    assert table[kirby] == 0x5F, hex(table[kirby])            # Knuckle Joe
    played = [(hex(s), hex(alt)) for s, alt in enumerate(table)
              if alt != s and s != B.CSS_ID["ice_climbers"] and alt in kinds and kinds[alt] in locked]
    assert not played, played
    for name, css, pads, want in (("kirby-L", kirby, HOLD_L_START, (kirby, B.CHAR_KIND["kirby"])),
                                  ("kirby", kirby, [{"buttons": ["START"], "hold": 8}, {"hold": 30}],
                                   (kirby, B.CHAR_KIND["kirby"])),
                                  ("kirby-R", kirby, HOLD_R_START, (kirby, B.CHAR_KIND["kirby"])),
                                  ("bowser-L", bowser, HOLD_L_START, (bowser, B.CHAR_KIND["bowser"])),
                                  ("mario-L", mario, HOLD_L_START, (mario, B.CHAR_KIND["mario"]))):
        B.css_pick_character(g.c, 0, css)
        g.steps("wait 10")
        n = g.finds()
        g.c.pad_script(0, pads)
        _wait(lambda: g.finds() > n, 10, f"{name}: FIND_OPPONENT")
        g.steps("wait 20")
        lock = ppom.read_local(g.c, blk)["lock"]
        g.shot(name)
        assert lock["ready"] and (lock["css"], lock["char_kind"]) == want, (name, lock)
        _cancel_search(g, name)


# randi (0x8003FC7C, randi__Fl: r3 = n in, 0..n-1 out), pinned for one draw: the pool's last pick
# ("addi r3,r3,-1; blr") and its first ("li r3,0; blr"). The harness's write_mem drops the JIT's
# blocks there.
RANDI = 0x8003FC7C
RANDI_PINS = (("last", struct.pack(">II", 0x3863FFFF, 0x4E800020)),
              ("first", struct.pack(">II", 0x38600000, 0x4E800020)),
              None, None, None, None)


def _slot_kinds(g: Game) -> dict[int, int]:
    """The build's slot table (as Build::slotTable finds it, 0x800AF708's lis/li/addi): CSS id ->
    its character kind (an entry's first byte)."""
    hi, li, lo = struct.unpack(">III", g.c.read_mem(0x800AF708, 12))
    table = ((hi & 0xFFFF) << 16) + struct.unpack(">h", struct.pack(">H", lo & 0xFFFF))[0]
    n = li & 0xFFFF
    if (_u(g.c, 0x800AF708 + 0x2C) >> 26) == 34:   # Brawl's eight compares a turn
        n *= 8
    data = g.c.read_mem(table, 0x10 * n)
    return {css: data[0x10 * css] for css in range(n)}


def test_random_draws_only_the_roster(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                      gpu_backend: str) -> None:
    """Bug report #587: on P+'s online CSS RANDOM drew solo Popo, P+'s hold-shield slot (0x37), which
    is on no icon. The draw read the icons' count from the CSS task's +0x13C (a model pointer), found
    no icon and drew from every slot. Each RANDOM lock-in on the Unranked CSS is a character of the
    CSS's icons (task+0x70, count at +0x138), and with randi pinned to its last and first picks it
    is the last and first icon's."""
    u = backend.create_user("rita", "RITA")
    g = _boot(dolphin, "random", backend, u, gpu_backend, "random-roster", "record")
    _shots("random-roster", g)
    g.to_main_menu()
    g.to_online_page()
    g.to_css("unranked")
    blk = ppom.find_block(g.c)
    task = _task(g)
    if g.c.read_mem(task + 0x42C, 4) == b"RSTC":
        pytest.skip("a BrawlEx build: its RANDOM draws from its roster file's random list")
    count = _u(g.c, task + 0x138)
    assert 30 <= count <= 50, count
    icons = struct.unpack(f">{count}I", g.c.read_mem(task + 0x70, 4 * count))
    kinds = _slot_kinds(g)
    roster = {kinds[css] for css in icons if css != B.CSS_RANDOM}
    pool = [css for css in icons if css != B.CSS_RANDOM]
    drawn = []
    for i, pin in enumerate(RANDI_PINS):
        picked = B.css_pick_character(g.c, 0, B.CSS_RANDOM)
        assert picked.placed and picked.character == B.CSS_RANDOM
        g.steps("wait 10")
        n = g.finds()
        code = g.c.read_mem(RANDI, 8)
        if pin:
            g.c.write_mem(RANDI, pin[1])
        try:
            B.tap(g.c, 0, ["START"])
            _wait(lambda: g.finds() > n, 10, f"draw {i}: FIND_OPPONENT")
        finally:
            g.c.write_mem(RANDI, code)
        g.steps("wait 20")
        lock = ppom.read_local(g.c, blk)["lock"]
        assert lock["ready"] and lock["css"] == B.CSS_RANDOM, (i, lock)
        drawn.append(lock["char_kind"])
        _cancel_search(g, f"draw {i}")
        if pin:
            # The pool is the icons in their order (RANDOM is not drawn): before #587 it was every
            # slot, and the last one P+'s 0x37, solo Popo.
            want = kinds[pool[-1] if pin[0] == "last" else pool[0]]
            assert lock["char_kind"] == want, (pin[0], hex(lock["char_kind"]), hex(want))
    off = [hex(k) for k in drawn if k not in roster]
    assert not off, (off, [hex(k) for k in drawn])


def _hover_css_slot(g: Game, port: int, css_id: int) -> None:
    """Place the coin on `css_id` (via `css_pick_character`) and lift it with a short B so the
    hand hovers `css_id` with the coin in hand."""
    for _ in range(4):   # (a short B can be missed on a busy PC)
        picked = B.css_pick_character(g.c, 0, css_id, pad_port=port)
        assert picked.placed and picked.character == css_id
        B.tap(g.c, port, ["B"], hold=2, release=8)
        a = B.read_css_area(g.c.read_mem, 0)
        if a and a.in_hand and not a.placed and a.character == css_id:
            return
    raise AssertionError(a)


def _filter_pool(g: Game, pad: int) -> set[int]:
    """The CSS ids in controller `pad`'s random filter (random_filter.h State.pools)."""
    from test_ranked_sss_portraits import _sym
    m = g.c.read_mem(_sym(g, "g_randomFilter") + 32 * pad, 32)
    return {i for i in range(256) if m[i >> 3] >> (i & 7) & 1}


def test_per_port_random_filter(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                gpu_backend: str) -> None:
    """Per-port random character filter (random_filter.cpp): with the coin in hand, L tapped over a
    character toggles it in that controller's pool and over '?' clears the pool; each controller
    has its own, and an empty one is the full roster. Only L alone, let go on the same tile, counts:
    not P+'s Code Menu combo, an L held while A places the coin, or an L held long. A draw from a
    pool locks in as the character drawn (LockIn.cssChar), so every player sees it, and the
    player's own panel shows it while locked in; the coin stays on '?'. Without a pool the draw
    stays RANDOM. The game's randi is left alone: with it overwritten the game crashed after a few
    draws, with or without the filter."""
    u = backend.create_user("randf", "RNDF")
    g = _boot(dolphin, "randfilter", backend, u, gpu_backend, "random-filter", "record",
              standard_controllers=(0, 2))
    _shots("random-filter", g)
    g.to_main_menu()
    g.to_online_page()
    g.to_css("unranked")
    blk = ppom.find_block(g.c)
    kinds = _slot_kinds(g)
    mario, fox = B.CSS_ID["mario"], B.CSS_ID["fox"]
    from test_ranked_sss_portraits import _sym

    def l_tap(port: int, css: int) -> None:
        _hover_css_slot(g, port, css)
        B.tap(g.c, port, ["L"], hold=3, release=10)

    def draw(port: int, label: str) -> int:
        """Lock in on '?', check who sees what, cancel. The CSS id locked in."""
        picked = B.css_pick_character(g.c, 0, B.CSS_RANDOM, pad_port=port)
        assert picked.placed and picked.character == B.CSS_RANDOM
        g.steps("wait 10")
        n = g.finds()
        B.tap(g.c, port, ["START"])
        _wait(lambda: g.finds() > n, 10, f"{label}: FIND_OPPONENT")
        g.steps("wait 12")
        lock = ppom.read_local(g.c, blk)["lock"]
        g.shot(label)
        assert lock["ready"], (label, lock)
        if _filter_pool(g, port):
            assert lock["css"] in _filter_pool(g, port) and lock["char_kind"] == kinds[lock["css"]], (label, lock)
        else:
            assert lock["css"] == B.CSS_RANDOM and lock["char_kind"] != 0xFF, (label, lock)
        _cancel_search(g, label)
        back = B.read_css_area(g.c.read_mem, 0)
        assert back and back.character == B.CSS_RANDOM, (label, back)
        return lock["css"]

    l_tap(0, mario)
    l_tap(0, fox)
    assert _filter_pool(g, 0) == {mario, fox}
    # Shown on the grid (filter_view.cpp) while L is held: every icon but theirs and '?' in grey.
    g.c.pad_set(0, {"buttons": ["L"], "l": 255})
    g.steps("wait 50")
    icons, grey = struct.unpack(">2I", g.c.read_mem(_sym(g, "g_filterView"), 8))
    g.shot("held")
    assert icons > 30 and grey == icons - 3, (icons, grey)
    B.neutral(g.c, 0)
    g.steps("wait 60")
    assert g.c.read_u32(_sym(g, "g_filterView") + 4) == 0
    draw(0, "two")

    # Not taps: the Code Menu's combo, L held while A places the coin, L held for a second.
    _hover_css_slot(g, 0, mario)
    g.c.pad_script(0, [{"buttons": ["L", "R"], "l": 255, "r": 255, "hold": 6},
                       {"buttons": ["L", "R", "DDOWN"], "l": 255, "r": 255, "hold": 4}, {"hold": 20}])
    g.steps("wait 40")
    assert _filter_pool(g, 0) == {mario, fox}, "the Code Menu's combo"
    _hover_css_slot(g, 0, mario)
    g.c.pad_script(0, [{"buttons": ["L"], "hold": 8}, {"buttons": ["L", "A"], "hold": 4},
                       {"buttons": ["L"], "hold": 4}, {"hold": 20}])
    g.steps("wait 45")
    assert _filter_pool(g, 0) == {mario, fox}, "L held while A places the coin"
    _hover_css_slot(g, 0, mario)
    B.tap(g.c, 0, ["L"], hold=60, release=10)
    assert _filter_pool(g, 0) == {mario, fox}, "L held for a second"

    l_tap(0, mario)
    assert _filter_pool(g, 0) == {fox}
    assert draw(0, "one") == fox

    # Pad 2 takes the panel over with its own, empty pool.
    B.tap(g.c, 2, ["B"], hold=1, release=10)
    assert draw(2, "other-pad") == B.CSS_RANDOM

    l_tap(0, B.CSS_RANDOM)
    assert _filter_pool(g, 0) == set()
    assert draw(0, "cleared") == B.CSS_RANDOM

    # Ranked: the same.
    B.tap(g.c, 0, ["B"], hold=110, release=15)
    B.wait_scene(g.c, [B.Scene.MAIN_MENU], 800)
    B.step(g.c, 60)
    B.tap(g.c, 0, ["DRIGHT"], hold=4, release=20)
    B.tap(g.c, 0, ["A"], hold=4, release=20)
    B.wait_scene(g.c, [B.Scene.CSS], 800)
    B.step(g.c, 90)
    assert draw(0, "ranked-no-filter") == B.CSS_RANDOM
    l_tap(0, fox)
    assert draw(0, "ranked-filter") == fox


def test_start_works_while_another_controller_holds_a_button(
        backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """A second controller with a trigger or button that always reads as held (bug report #1134) does
    not keep the player's START from working on the online CSS. A START the player holds
    from before the CSS is still no press until it is let go."""
    u = backend.create_user("heldpad", "HELD")
    g = _boot(dolphin, "heldpad", backend, u, gpu_backend, "held-pad", "record",
              standard_controllers=(0, 2))
    g.to_main_menu()
    g.to_online_page()
    g.c.pad_set(2, buttons=["L"], l=255)
    g.to_css("unranked")
    picked = B.css_pick_character(g.c, 0, B.CSS_ID["mario"])
    assert picked.placed and picked.character == B.CSS_ID["mario"]
    g.steps("wait 10")
    n = g.finds()
    B.tap(g.c, 0, ["START"])
    _wait(lambda: g.finds() > n, 10, "FIND_OPPONENT with the other controller's button held")
    _cancel_search(g, "held pad")
    B.tap(g.c, 0, ["B"], hold=110, release=15)
    B.wait_scene(g.c, [B.Scene.MAIN_MENU], 800)
    B.step(g.c, 90)

    # The player's own START, down as the CSS comes up: nothing until it is let go.
    n = g.finds()
    B.tap(g.c, 0, ["A"])
    g.c.pad_set(0, buttons=["START"])
    B.wait_scene(g.c, [B.Scene.CSS], 800)
    B.step(g.c, 150)
    g.shot("start-held")
    area = B.read_css_area(g.c.read_mem, 0)
    assert area and area.placed, (g.scene(), area)   # (the last pick comes back)
    assert g.finds() == n
    g.c.pad_set(0)
    B.step(g.c, 20)
    B.tap(g.c, 0, ["START"])
    _wait(lambda: g.finds() > n, 10, "FIND_OPPONENT once START was let go")


def test_random_filter_off_the_grid(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                    gpu_backend: str) -> None:
    """P+'s Melee Random (the coin put down where no tile is: a random character at once) draws from
    the controller's random filter too (random_filter.cpp pponline_filterSetChar, inside setChar,
    which P+'s AsyncRSP plugin replaces). No filter: several characters; Fox alone: always Fox."""
    u = backend.create_user("rando", "RNDO")
    g = _boot(dolphin, "randgrid", backend, u, gpu_backend, "random-off-grid", "record")
    _shots("random-off-grid", g)
    g.to_main_menu()
    g.to_online_page()
    g.to_css("unranked")
    fox = B.CSS_ID["fox"]
    _hover_css_slot(g, 0, fox)
    area = B.read_css_area(g.c.read_mem, 0)
    hand = g.c.read_u32(area.area + 0x1A8)

    def drops(n: int) -> list[int]:
        got = []
        for i in range(n):
            a = B.read_css_area(g.c.read_mem, 0)
            if a.placed:
                B.tap(g.c, 0, ["B"], hold=2, release=12)
            g.c.write_mem(hand + 0x90, struct.pack(">ff", (-34, -30, 30, 34)[i % 4], (14, 6)[i // 4 % 2]))
            for _ in range(10):   # (until the game has moved it: a busy PC lags behind the steps)
                g.steps("wait 8")
                a = B.read_css_area(g.c.read_mem, 0)
                if a.character == 0x28:
                    break
            assert a.in_hand and a.character == 0x28, ("a place off the grid", a)
            B.tap(g.c, 0, ["A"], hold=3, release=40)
            a = B.read_css_area(g.c.read_mem, 0)
            assert a.placed, a
            got.append(a.character)
        return got

    free = drops(8)
    assert len(set(free)) > 1, free
    _hover_css_slot(g, 0, fox)
    B.tap(g.c, 0, ["L"], hold=3, release=10)
    assert _filter_pool(g, 0) == {fox}
    filtered = drops(8)
    print("off the grid:", free, filtered, flush=True)
    assert filtered == [fox] * 8, filtered


@pytest.mark.mods_only
@pytest.mark.slow
def test_l_loads_play_and_come_back_after_the_match(backend: OnlineBackend,
                                                    dolphin: Callable[..., DolphinInstance],
                                                    gpu_backend: str) -> None:
    """A Direct game of two L-loads (Ganondorf's and Lucas's) plays them on both machines, in sync,
    and after it each CSS is back on the player's L-load."""
    _l_load_game()
    a, b, _ua, _ub = _connected_direct(backend, dolphin, gpu_backend, "l-loads-match", ("lena", "milo"),
                                       on_css=(lambda g: _l_load(g, 0x14), lambda g: _l_load(g, 0x19)))
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)), 240,
                    "the match to run on both")
    a.steps("wait 120")
    for g in (a, b):
        _shots("l-loads-match", g)
        setup = B.read_match_setup(g.c.read_mem)
        assert sorted(p.character for p in setup.players if p.present) == [0xA4, 0xA8]
        g.shot("01-match")
    online_set.play_game([a, b], 1)
    online_set.wait(lambda: all(online_set.scene(g.c) == online_set.CSS for g in (a, b)), 120,
                    "both back on the CSS")
    a.steps("wait 90")
    for g, slot in ((a, 0x14), (b, 0x19)):
        g.shot("02-back-on-the-css")
        assert (_u(g.c, _area(g) + 0x1B8), _u(g.c, _area(g) + AREA_SUB)) == (slot, 1), g.name
    online_set.lock_in_next([a, b], 2, random_stage=True)
    assert online_set.local(a.c)["lock"]["css"] == 0xA4 and online_set.local(b.c)["lock"]["css"] == 0xA8


# Brawl's own character select (vBrawl): Zelda's card turns to Sheik (muSelCharPlayerArea+0x1E8, what
# a click on the card's Sheik half writes), Pokémon Trainer's card picks the Pokémon he starts with
# (+0x1F0: 1 Charizard, 2 Squirtle, 3 Ivysaur, 0 the one the panel drew), and Samus is Zero Suit
# Samus while shield is held as the CSS is left.
AREA_ZELDA, AREA_POKE = 0x1E8, 0x1F0
CSS_TRAINER = 0x1B
START_TAP = [{"buttons": ["START"], "hold": 8}, {"hold": 4}]


def _brawl_forms_game() -> str:
    import mod_adapt
    key = mod_adapt._game_key() if mod_adapt.active() else None
    # (the games file mm gets: PPHARNESS_GAMES_FILE names one with a template's key)
    games_file = os.environ.get("PPHARNESS_GAMES_FILE") or ROOT / "server" / "config" / "games.json"
    games = json.loads(Path(games_file).read_text(encoding="utf-8"))["games"]
    gid = next((g["id"] for g in games if key and key.split(":")[-1] in g.get("codes", [])), "")
    if not gid.startswith("vbrawl"):
        pytest.skip("Brawl's own character select (vBrawl)")
    return gid


def _card(g: Game, slot: int, field: int = 0, value: int = 0) -> None:
    B.css_pick_character(g.c, 0, slot)
    g.steps("wait 10")
    if field:
        g.c.write_mem(_area(g) + field, struct.pack(">I", value))
        g.steps("wait 10")


@pytest.mark.mods_only
def test_brawl_card_forms_lock_in(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                  gpu_backend: str) -> None:
    """Bug report #556: on vBrawl Sheik was played as Zelda and Zero Suit Samus as Samus. On the
    Unranked CSS Zelda's card turned to Sheik locks in Sheik, Samus with shield held on START
    locks in ZSS (without it Samus), and Pokémon Trainer the Pokémon on his card (with none picked
    the one the panel drew: Brawl plays one of the three, never the Trainer's own kind, which no
    match can load)."""
    _brawl_forms_game()
    u = backend.create_user("nova", "NOVA")
    g = _boot(dolphin, "forms", backend, u, gpu_backend, "brawl-forms", "record")
    _shots("brawl-forms", g)
    g.to_main_menu()
    g.to_online_page()
    g.to_css("unranked")
    blk = ppom.find_block(g.c)
    cases = (("zelda", B.CSS_ID["zelda"], AREA_ZELDA, 0, START_TAP, {(0x0E, 0x0E)}),
             ("sheik", B.CSS_ID["zelda"], AREA_ZELDA, 1, START_TAP, {(0x0F, 0x0F)}),
             ("samus", B.CSS_ID["samus"], 0, 0, START_TAP, {(0x03, 0x03)}),
             ("zss", B.CSS_ID["samus"], 0, 0, HOLD_L_START, {(0x04, 0x04)}),
             ("charizard", CSS_TRAINER, AREA_POKE, 1, START_TAP, {(0x1C, 0x1D)}),
             ("ivysaur", CSS_TRAINER, AREA_POKE, 3, START_TAP, {(0x1E, 0x21)}),
             # (the coin stays the Trainer's, as RANDOM's does, with the Pokémon the panel drew)
             ("trainer", CSS_TRAINER, AREA_POKE, 0, START_TAP, {(CSS_TRAINER, k) for k in (0x1D, 0x1F, 0x21)}))
    for name, slot, field, value, script, want in cases:
        _card(g, slot, field, value)
        n = g.finds()
        g.c.pad_script(0, script)
        _wait(lambda: g.finds() > n, 10, f"{name}: FIND_OPPONENT")
        g.steps("wait 40")
        lock = ppom.read_local(g.c, blk)["lock"]
        g.shot(name)
        assert lock["ready"] and (lock["css"], lock["char_kind"]) in want, (name, lock)
        _cancel_search(g, name)


@pytest.mark.mods_only
@pytest.mark.slow
def test_brawl_card_forms_play_and_come_back_after_the_match(backend: OnlineBackend,
                                                             dolphin: Callable[..., DolphinInstance],
                                                             gpu_backend: str) -> None:
    """A Direct game of Sheik (Zelda's card turned) against Pokémon Trainer's Charizard plays them on
    both machines, in sync, and after it each CSS is back on the player's slot with its card."""
    _brawl_forms_game()
    a, b, _ua, _ub = _connected_direct(
        backend, dolphin, gpu_backend, "brawl-forms-match", ("sela", "pato"),
        on_css=(lambda g: _card(g, B.CSS_ID["zelda"], AREA_ZELDA, 1), lambda g: _card(g, CSS_TRAINER, AREA_POKE, 1)))
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)), 240,
                    "the match to run on both")
    a.steps("wait 120")
    for g in (a, b):
        _shots("brawl-forms-match", g)
        setup = B.read_match_setup(g.c.read_mem)
        assert sorted(p.character for p in setup.players if p.present) == [0x0F, 0x1D]
        g.shot("01-match")
    # (its inputs have down-B: Sheik's transformation, the Trainer's Pokémon change)
    rep = online_set.play_game([a, b], 1)
    assert rep["checksums"]["compared"] > 0 and rep["checksums"]["mismatches"] == 0, rep["checksums"]
    online_set.wait(lambda: all(online_set.scene(g.c) == online_set.CSS for g in (a, b)), 120,
                    "both back on the CSS")
    a.steps("wait 90")
    for g, slot, field in ((a, B.CSS_ID["zelda"], AREA_ZELDA), (b, CSS_TRAINER, AREA_POKE)):
        g.shot(f"02-back-on-the-css-{g.name}")
        seen: list[tuple[int, int]] = []

        def card(g: Game = g, field: int = field) -> tuple[int, int]:
            seen.append((_u(g.c, _area(g) + 0x1B8), _u(g.c, _area(g) + field)))
            return seen[-1]
        try:
            _wait(lambda: card() == (slot, 1), 10, f"{g.name}: the card")
        except AssertionError:
            raise AssertionError((g.name, [tuple(hex(v) for v in x) for x in seen[-3:]],
                                  online_set.local(g.c)["lock"]))
    online_set.lock_in_next([a, b], 2, random_stage=True)
    assert online_set.local(a.c)["lock"]["css"] == 0x0F and online_set.local(b.c)["lock"]["css"] == 0x1C


def test_hold_shield_forms_lock_in_as_bowser_and_wario(backend: OnlineBackend,
                                                       dolphin: Callable[..., DolphinInstance],
                                                       gpu_backend: str) -> None:
    """Giga Bowser and Wario-Man are not played online. On the Unranked CSS, Bowser and Wario
    locked in with START while L is held (P+'s way to get the forms) lock in as Bowser and Wario;
    so does a panel on P+'s special slots themselves."""
    u = backend.create_user("rosa", "ROSA")
    g = _boot(dolphin, "game-h", backend, u, gpu_backend, "hold-shield", "record")
    _shots("hold-shield", g)
    g.to_main_menu()
    g.to_online_page()
    g.to_css("unranked")
    blk = ppom.find_block(g.c)
    for name, slot in (("bowser", CSS_GIGA_SLOT), ("wario", CSS_WARIOMAN_SLOT)):
        for how in ("hold-L", "slot"):
            B.css_pick_character(g.c, 0, B.CSS_ID[name])
            g.steps("wait 10")
            if how == "slot":
                g.c.write_mem(_area(g) + 0x1B8, struct.pack(">I", slot))
                g.steps("wait 10")
            panel = _u(g.c, _area(g) + 0x1B8)
            n = g.finds()
            g.c.pad_script(0, HOLD_L_START)
            _wait(lambda: g.finds() > n, 10, f"{name} {how}: FIND_OPPONENT")
            g.steps("wait 40")
            lock = ppom.read_local(g.c, blk)["lock"]
            g.shot(f"{name}-{how}")
            assert lock["ready"] and lock["char_kind"] == B.CHAR_KIND[name], (name, how, hex(panel), lock)
            assert lock["css"] == B.CSS_ID[name], (name, how, hex(panel), lock)
            _cancel_search(g, f"{name} {how}")


@pytest.mark.slow
def test_no_code_menu_and_no_hold_shield_forms_in_online_match(
        backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """A Direct match where both panels were on P+'s hold-shield slots (A Giga Bowser, B
    Wario-Man) is played as Bowser vs Wario. In the match, L + R + D-pad Down on either side
    (playing, and paused) does not open P+'s Code Menu. It reads the player's own controller, so
    it only ever opened on that player's machine (the plugin before 19cf97db showed it there,
    mid-match); its activation is OFF online, so it does not open at all (the plugin's fallback
    close is never needed), the match keeps running, Debug Mode and its displays stay off and
    the confirmed frames of both machines agree."""
    def on_slot(slot: int, name: str) -> Callable[[Game], None]:
        def fn(g: Game) -> None:
            B.css_pick_character(g.c, 0, B.CSS_ID[name])
            g.steps("wait 10")
            g.c.write_mem(_area(g) + 0x1B8, struct.pack(">I", slot))
            g.steps("wait 10")
        return fn

    a, b, ua, ub = _connected_direct(backend, dolphin, gpu_backend, "no-code-menu-match", ("vera", "walt"),
                                     stocks=4, on_css=(on_slot(CSS_GIGA_SLOT, "bowser"),
                                                       on_slot(CSS_WARIOMAN_SLOT, "wario")))
    for g in (a, b):
        _shots("no-code-menu-match", g)
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)), 240,
                    "the match to run on both")
    a.steps("wait 120")
    for g in (a, b):
        setup = B.read_match_setup(g.c.read_mem)
        kinds = sorted(p.character for p in setup.players if p.present)
        assert kinds == sorted([B.CHAR_KIND["bowser"], B.CHAR_KIND["wario"]]), kinds
        fts = sorted(ps.ft_kind for ps in B.read_players(g.c.read_mem, setup))
        assert fts == sorted([B.FT_KIND["bowser"], B.FT_KIND["wario"]]), fts
        assert not _banned(g, TRANSFORMS), _banned(g, TRANSFORMS)
        g.shot("01-bowser-vs-wario")
    for who in (a, b):
        for paused in (False, True):
            what = f"{who.name}{'-paused' if paused else ''}"
            if paused:
                who.steps("tap START 8", "wait 40")
            refused = [_scratch(g, SCR_CSS) >> 24 for g in (a, b)]
            frames = [online_set.gstatus(g.c)["current_frame"] for g in (a, b)]
            who.c.pad_script(0, CODE_MENU_COMBO)
            who.steps("wait 60")
            for g in (a, b):
                assert _u(g.c, CODE_MENU_STATE) != 4, f"{what}: the Code Menu is open on {g.name}"
                assert not _banned(g, DEBUG_STATE), (what, g.name, _banned(g, DEBUG_STATE))
            # It never opened: the fallback close did nothing on either machine.
            now = {g.name: (_scratch(g, SCR_CSS) >> 24) - r for g, r in zip((a, b), refused)}
            assert sum(now.values()) == 0, (what, now)
            who.shot(f"02-{what}-code-menu-combo")
            if paused:
                who.steps("tap START 8", "wait 40")
            assert all(online_set.gstatus(g.c)["current_frame"] > f + 30 for g, f in zip((a, b), frames)), what
            assert all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)), what
    a.steps("wait 300")
    cks = _confirm_checksums(a, b)
    assert cks["compared"] > 100 and cks["mismatches"] == 0, cks


# B turns every 7 frames for the whole check: each turn is an input A's machine mispredicts, so
# under latency both machines roll back and resimulate frames while A holds the combo.
WALK = [{"main": (40, 128), "hold": 7}, {"main": (216, 128), "hold": 7}]
# A taps the combo, then holds it (it opens again in every frame it is held and closed).
COMBO_SPAM = (CODE_MENU_COMBO + [{"hold": 10}]) * 20 + [
    {"buttons": ["L", "R", "DDOWN"], "l": 255, "r": 255, "hold": 120}, {"hold": 10}]


@pytest.mark.slow
@pytest.mark.parametrize("preset", ["lan", "bad_wifi"])
def test_code_menu_combo_spam_keeps_the_match_in_sync(
        backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str,
        preset: str) -> None:
    """A spams and holds L + R + D-pad Down in a Direct match while B moves (a player spamming
    it desynced a real match). P+'s Code Menu control code runs at the end of
    gfPadSystem::updateLow, on Brawl's pad thread, and reads A's own controller: its open (the
    menus' freeze flag, its state and buttons) lands on A's machine only, at a time not tied to
    the game frame or to the session's savestates. Online, the Code Menu Activation line is OFF,
    so it never opens. `bad_wifi`: the P2P traffic goes through netsim (_p2p_through_netsim), so
    both machines roll back while A holds the combo. The confirmed frames must agree."""
    sims, inis = _p2p_through_netsim(preset) if preset != "lan" else ([], (None, None))
    try:
        a, b, _ua, _ub = _connected_direct(backend, dolphin, gpu_backend, f"code-menu-spam-{preset}",
                                           ("ines", "otto"), stocks=4, dolphin_ini=inis)
        online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)),
                        240, "the match to run on both")
        a.steps("wait 60")
        refused = _scratch(a, SCR_CSS) >> 24
        b.c.pad_script(0, WALK * 70)
        a.c.pad_script(0, COMBO_SPAM)
        a.steps("wait 760")
        for g in (a, b):
            assert _u(g.c, CODE_MENU_STATE) != 4, f"the Code Menu is open on {g.name}"
            assert not _banned(g, DEBUG_STATE), (g.name, _banned(g, DEBUG_STATE))
        a.steps("wait 300")
        st = [online_set.gstatus(g.c) for g in (a, b)]
        cks = _confirm_checksums(a, b)
        print(preset, cks, "desyncs", [s.get("desyncs_detected") for s in st],
              "rollbacks", [s.get("rollbacks") for s in st],
              "opens closed on A", (_scratch(a, SCR_CSS) >> 24) - refused)
        assert all(s["phase"] == "running" for s in st), [s["phase"] for s in st]
        assert cks["compared"] > 600 and cks["mismatches"] == 0, cks
        assert all(not s.get("desyncs_detected") for s in st), [s.get("desyncs_detected") for s in st]
        if preset != "lan":
            assert all(s["rollbacks"] > 0 for s in st), [s["rollbacks"] for s in st]
    finally:
        for sim in sims:
            sim.stop()


@pytest.mark.slow
def test_peer_lock_in_as_giga_bowser_is_refused(backend: OnlineBackend,
                                                dolphin: Callable[..., DolphinInstance],
                                                gpu_backend: str) -> None:
    """A modified game sends a lock-in as Giga Bowser (the bytes the plugin would never write).
    No match is played with it: Dolphin refuses the lock-in or the setup (Gprb::PeerData), and
    the games refuse a SESSION with it (OnlineMatch::setupMatch)."""
    def giga(g: Game) -> None:
        blk = ppom.find_block(g.c)
        g.c.write_mem(blk.local + 0x2D, bytes([CSS_GIGA_SLOT, B.CHAR_GIGA_BOWSER]))
        assert ppom.read_local(g.c, blk)["lock"]["char_kind"] == B.CHAR_GIGA_BOWSER

    a, b, ua, ub = _connected_direct(backend, dolphin, gpu_backend, "peer-giga", ("xena", "yuri"),
                                     after_first_search=giga)
    for g in (a, b):
        _shots("peer-giga", g)
    t0 = time.monotonic()
    while time.monotonic() - t0 < 45:
        for g in (a, b):
            assert online_set.scene(g.c) != "scMelee", f"{g.name}: a match started"
            assert not _banned(g, TRANSFORMS), _banned(g, TRANSFORMS)
        time.sleep(0.5)
    for g in (a, b):
        g.shot("01-no-match")
    logs = {g.name: (g.inst.user_dir / "Logs" / "dolphin.log").read_text(errors="replace") for g in (a, b)}
    errors = {g.name: ppom.read_debug(g.c, ppom.find_block(g.c))["lastError"] for g in (a, b)}
    print({n: [ln for ln in t.splitlines() if "refused" in ln or "setup" in ln][-5:] for n, t in logs.items()},
          {n: hex(e) for n, e in errors.items()})
    assert "peer lock-in refused (char 0x2c" in logs[b.name] or errors[a.name] == 0x5E72, (errors, b.name)


# --------------------------------------------------------------------------- 2. keypad


def _keypad_text(g: Game) -> str:
    """The keypad's text (MuSelctChrNameEntry+0x04, full-width UTF-8) as ASCII."""
    helper = _u(g.c, _task(g) + 0x44) + 0x370
    raw = g.c.read_mem(_u(g.c, helper + 4), 32).split(b"\0")[0].decode("utf-8", "replace")
    return "".join(chr(ord(ch) - 0xFEE0) if 0xFF01 <= ord(ch) <= 0xFF5E else ch for ch in raw)


def test_code_keypad_hash_key_and_placeholder(backend: OnlineBackend,
                                              dolphin: Callable[..., DolphinInstance],
                                              gpu_backend: str) -> None:
    """The keypad opens on the letters page with the "PLYR#123" placeholder (no recent codes for
    this account). '#' on an empty field is refused; letters, then '#' turns to the digits page
    at once; a digit key pressed twice types two digits; erasing the '#' turns back to the
    letters; a fifth letter is refused."""
    u = backend.create_user("rosa", "ROSA")
    g = _boot(dolphin, "game-k", backend, u, gpu_backend, "keypad", "record")
    _shots("keypad", g)
    g.to_main_menu()
    g.to_online_page()
    g.to_css("direct")
    g.open_keypad()
    g.steps("wait 30")
    sc = _scratch(g, SCR_CSS)
    assert (sc >> 8) & 0xFF == 0 and _keypad_text(g) == ""
    g.shot("01-empty-placeholder")

    def move(d: str) -> None:
        g.steps(f"tap {d} 8", "wait 6")

    def press() -> None:
        g.steps("tap A 8", "wait 12")

    def refused() -> int:
        return (_scratch(g, SCR_CSS) >> 16) & 0xFF

    # The cursor starts on the first key, which is '#': refused on an empty field.
    r0 = refused()
    press()
    assert refused() == r0 + 1 and _keypad_text(g) == ""
    # A (ABC once), D (DEF once)
    move("DRIGHT"); press(); move("DRIGHT"); press()
    assert _keypad_text(g) == "AD"
    g.shot("02-letters-typed")
    # '#': the digits page at once
    move("DLEFT"); move("DLEFT"); press()
    assert _keypad_text(g) == "AD#"
    _wait(lambda: (_scratch(g, SCR_CSS) >> 8) & 0xFF == 1, 3, "the digits page")
    g.shot("03-hash-digits-page")
    # the first key is now '1': twice without moving types two digits
    press(); press()
    assert _keypad_text(g) == "AD#11"
    g.shot("04-digits-typed")
    # erase the digits and the '#': back to the letters
    g.steps("tap B 8", "wait 12", "tap B 8", "wait 12")
    assert _keypad_text(g) == "AD#" and (_scratch(g, SCR_CSS) >> 8) & 0xFF == 1
    g.steps("tap B 8", "wait 12")
    assert _keypad_text(g) == "AD"
    _wait(lambda: (_scratch(g, SCR_CSS) >> 8) & 0xFF == 0, 3, "the letters page again")
    g.shot("05-hash-erased-letters-page")
    # letters up to four, the fifth refused (codes have 2-4 letters): A, D again
    move("DRIGHT"); press(); move("DRIGHT"); press()
    assert _keypad_text(g) == "ADAD"
    r1 = refused()
    move("DLEFT"); press()
    assert refused() == r1 + 1 and _keypad_text(g) == "ADAD"
    g.shot("06-fifth-letter-refused")
    # B on the keypad until it closes, then back to the menus: nothing of ours is left in the
    # CSS's heap (the menus would not load).
    for _ in range(6):
        g.steps("tap B 8", "wait 12")
    _wait(lambda: g.debug_scratch()[4] == 3, 5, "the keypad closed")
    g.steps("hold B 90", "until muMenuMain 900", "wait 30")
