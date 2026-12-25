"""Ranked's stage select shows who plays whom (game-code/PPOnline/source/sss_portraits.cpp;
docs/game-code.md §11, "Ranked's stage select shows both players").

Two instances, Fox (A) and Falco (B), are paired from the Ranked queue. On game 1's stage select
each machine shows both players' CSS cards (the CSS's own models, in their in-game port's colour,
the portrait, the name on the plate) left and right of the stage preview: the plugin's debug block
(g_sssPortraits, through PPOnlineMain.map) says both cards were made with nothing missing, this
player's on the left, and the two machines agree on who has which port and portrait. Game 1 is
then played to its end under the gameplay session (online_set.play_game compares both machines'
states); the cards and files are gone with the stage select. Game 2's stage select shows them
again.

Screenshots go to run/artifacts/game-bridge/ranked-sss-portraits/. Needs what test_online_ranked.py
needs.
"""

from __future__ import annotations

import struct
from typing import Any, Callable

import pytest

import mod_adapt
from ppharness import paths as ppharness_paths
from ppharness import brawl as B
from ppharness.instance import DolphinInstance

from test_online_game import CMD_GET_MATCH_STATE, PLUGIN, Game, _boot, _both, _peer_shown, online_set
from test_online_ranked import (SSS, STARTERS, _both_on, _paired, _search_ranked, _to_ranked_css,
                                _wait, _wait_view, backend)  # noqa: F401

MOD_RANKED = mod_adapt.active() and "ranked" in mod_adapt.game_modes()
GAME = mod_adapt.game_id() if MOD_RANKED else ""   # ratings.game: the build's own Ranked
pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu,
              *([] if MOD_RANKED else [pytest.mark.pplus_only("Ranked")])]

# g_sssPortraits: shown, loads, failed, made, deleted, freed (u32s), texNo[2] (u16), port[2], state,
# remake (u8), pos[2][3], scale (floats), plateFrame, objs (u32).
DEBUG_FMT = ">6I2H4B7fiI"
# ... then obj[2][8] (u32s), then dropRead, retried, fallbacks (u8s).
DEBUG_EXTRA = struct.calcsize(DEBUG_FMT) + 2 * 8 * 4


def _sym(g: Game, name: str) -> int:
    """A plugin symbol's address: its offset in PPOnlineMain.map plus its section's address."""
    secidx = {".text": 1, ".ctors": 2, ".dtors": 3, ".rodata": 4, ".data": 5, ".bss": 6}
    u32 = lambda a: struct.unpack(">I", g.c.read_mem(a, 4))[0]
    m = u32(0x800030C8)
    addrs = None
    while m:
        i, nxt, _p, nsec, so = struct.unpack(">5I", g.c.read_mem(m, 0x14))
        if i == 20560:
            secs = g.c.read_mem(so, 8 * nsec)
            addrs = [struct.unpack_from(">I", secs, 8 * k)[0] & ~1 for k in range(nsec)]
            break
        m = nxt
    assert addrs, "the plugin is not loaded"
    cur = None
    for line in ppharness_paths.plugin_map(PLUGIN).read_text().splitlines():
        parts = line.split()
        if len(parts) == 5 and parts[4].startswith("."):
            cur = parts[4]
        elif len(parts) == 5 and parts[4] == name:
            return addrs[secidx[cur]] + int(parts[0], 16)
    raise KeyError(name)


def _portraits(g: Game) -> dict[str, Any]:
    v = struct.unpack(DEBUG_FMT, g.c.read_mem(_sym(g, "g_sssPortraits"), struct.calcsize(DEBUG_FMT)))
    return {"shown": v[0], "loads": v[1], "failed": v[2], "made": v[3], "deleted": v[4], "freed": v[5],
            "texNo": v[6:8], "port": v[8:10], "state": v[10], "objs": v[-1]}


def _both_shown(g: Game, made_before: int) -> dict[str, Any]:
    """Both cards made on this stage select (state 4: shown), every part of them."""
    def done() -> dict[str, Any] | None:
        f = _portraits(g)
        return f if f["made"] >= made_before + 2 and f["state"] == 4 and all(f["texNo"]) else None
    try:
        f = _wait(done, 30, f"{g.inst.name}: both cards")
    except AssertionError as e:
        raise AssertionError(f"{e}: {_portraits(g)}") from None
    assert f["objs"] == 16, f   # 8 parts a card
    return f


@pytest.mark.slow
def test_ranked_stage_select_shows_both_players(backend, dolphin: Callable[..., DolphinInstance],
                                                gpu_backend: str) -> None:
    test = "ranked-sss-portraits"
    ua, ub = backend.create_user("rspa", "RSPA"), backend.create_user("rspb", "RSPB")
    a = _boot(dolphin, "rsp-a", backend, ua, gpu_backend, test, "gameplay")
    b = _boot(dolphin, "rsp-b", backend, ub, gpu_backend, test, "gameplay")
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("ranked"), lambda: b.to_css("ranked"))
    B.css_pick_character(b.c, 0, B.CSS_ID["falco"])
    B.step(b.c, 10)
    _to_ranked_css(a, b)
    _search_ranked(a)
    _search_ranked(b)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    _paired(a, b)

    _both_on([a, b], SSS, "game 1: both on the stage select")
    for g in (a, b):
        _wait_view(g, lambda v: v["type"] == 1 and sorted(v["selectable"]) == STARTERS, "the starters")
    fa, fb = _both_shown(a, 0), _both_shown(b, 0)
    assert fa["failed"] == 0 and fb["failed"] == 0, (fa, fb)
    # The two machines agree: A's left (its own) port is B's right one, and they are P1 and P2.
    assert sorted(fa["port"]) == [0, 1] and fa["port"] == tuple(reversed(fb["port"])), (fa, fb)
    # Each sees the same two portraits, its own on the left.
    assert fa["texNo"] == tuple(reversed(fb["texNo"])), (fa, fb)
    a.shot("g1-sss")
    b.shot("g1-sss")

    online_set.wait(lambda: online_set.scene(a.c) == "scMelee", 300, "game 1")
    B.step(a.c, 5)
    B.step(b.c, 5)
    for g in (a, b):
        f = _portraits(g)
        # Deleted and freed with the stage select: the CSS file, its archive, two portraits.
        assert f["objs"] == 0 and f["deleted"] == 2 and f["state"] == 0 and f["freed"] >= 4, f
    online_set.play_game([a, b], 1)

    _both_on([a, b], SSS, "game 2: both on the stage select")
    for g in (a, b):
        _both_shown(g, 2)
        g.shot("g2-sss")


@pytest.mark.slow
def test_ranked_stage_select_shows_random(backend, dolphin: Callable[..., DolphinInstance],
                                          gpu_backend: str) -> None:
    """A locked in on Random (the user's, 2026-10-16): the character is drawn at lock-in and A
    sees only RANDOM until the match, so both machines show A's card as the CSS's RANDOM card
    (its picture MenSelchrFaceB.501, in the CSS file), not the character drawn; B's (Falco) as
    usual. Game 1 is played with the character drawn at game 1's lock-in."""
    test = "ranked-sss-random"
    ua, ub = backend.create_user("rsra", "RSRA"), backend.create_user("rsrb", "RSRB")
    a = _boot(dolphin, "rsr-a", backend, ua, gpu_backend, test, "gameplay")
    b = _boot(dolphin, "rsr-b", backend, ub, gpu_backend, test, "gameplay")
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("ranked"), lambda: b.to_css("ranked"))
    B.css_pick_character(b.c, 0, B.CSS_ID["falco"])
    B.step(b.c, 10)
    _to_ranked_css(a, b)
    B.css_pick_character(a.c, 0, B.CSS_RANDOM)
    B.step(a.c, 10)
    _search_ranked(a)
    _search_ranked(b)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    _paired(a, b)

    # Game 1's lock-in is its character step's START (the search's is for no game), which draws
    # Random again.
    _both_on([a, b], SSS, "game 1: both on the stage select")
    lock = online_set.local(a.c)["lock"]
    assert lock["game"] == 1 and lock["css"] == B.CSS_RANDOM and lock["char_kind"] != 0xFF, lock
    fa, fb = _both_shown(a, 0), _both_shown(b, 0)
    assert fa["failed"] == 0 and fb["failed"] == 0, (fa, fb)
    # A's card (A's left, B's right) is RANDOM's; B's is Falco's own picture.
    assert fa["texNo"][0] == fb["texNo"][1] == 501, (fa, fb)
    assert fa["texNo"][1] == fb["texNo"][0] != 501, (fa, fb)
    a.shot("g1-sss")
    b.shot("g1-sss")
    rep = online_set.play_game([a, b], 1)
    port = 0 if fa["port"][0] == 0 else 1
    assert f"port={port}, character={lock['char_kind']}," in rep["setup"], (lock, rep["setup"])


def _extra(g: Game) -> dict[str, int]:
    v = g.c.read_mem(_sym(g, "g_sssPortraits") + DEBUG_EXTRA, 3)
    return {"dropRead": v[0], "retried": v[1], "fallbacks": v[2]}


@pytest.mark.slow
def test_ranked_stage_select_portrait_fallbacks(backend, dolphin: Callable[..., DolphinInstance],
                                                gpu_backend: str) -> None:
    """A card whose portrait does not come shows one anyway (Sarah's board, 2026-10-29: a Ranked
    game 2's opponent card on Mario showed only the series mushroom in the port's colour, the
    portrait missing; not reproduced as it happened). B locks in Mario with costume 25 written
    to its CSS area (Mario's portrait file has 18), and B's machine takes its own portrait's
    first read as failed (g_sssPortraits.dropRead). Before the change both machines drew B's
    card with no portrait, as in Sarah's screenshot; now A shows Mario's first costume (and logs
    the fallback), and B reads the file again and shows the same."""
    from test_special_modes import costume_on_css, css_area
    test = "ranked-sss-fallbacks"
    ua, ub = backend.create_user("rsfa", "RSFA"), backend.create_user("rsfb", "RSFB")
    a = _boot(dolphin, "rsf-a", backend, ua, gpu_backend, test, "gameplay")
    b = _boot(dolphin, "rsf-b", backend, ub, gpu_backend, test, "gameplay")
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("ranked"), lambda: b.to_css("ranked"))
    costume_on_css(b, B.CSS_ID["mario"], 0)
    b.c.write_mem(css_area(b) + 0x1BC, struct.pack(">I", 25))
    B.step(b.c, 10)
    _to_ranked_css(a, b)
    b.c.write_mem(_sym(b, "g_sssPortraits") + DEBUG_EXTRA, bytes([1]))   # side 0: B's own
    _search_ranked(a)
    _search_ranked(b)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    _paired(a, b)

    _both_on([a, b], SSS, "game 1: both on the stage select")
    fa, fb = _both_shown(a, 0), _both_shown(b, 0)
    xa, xb = _extra(a), _extra(b)
    a.shot("g1-sss")
    b.shot("g1-sss")
    # Mario's first costume (texture 1) on both machines.
    assert fa["texNo"][1] == fb["texNo"][0] == 1, (fa, fb)
    assert xa == {"dropRead": 0, "retried": 0, "fallbacks": 1}, xa
    assert xb == {"dropRead": 0, "retried": 1, "fallbacks": 1}, xb
    a.inst.wait_for_log(r"sss cards: MenSelchrFaceB\.026 is not in MenSelchrFaceB000\.brres", timeout=10)
    b.inst.wait_for_log(r"sss cards: the portrait MenSelchrFaceB000\.brres did not come: read again", timeout=10)


@pytest.mark.slow
def test_ranked_mirror_keeps_the_costume(backend, dolphin: Callable[..., DolphinInstance],
                                         gpu_backend: str) -> None:
    """Both players lock in Marth in his first costume (board card, 2026-12-11: in a Ranked Marth
    mirror both picked the same brown blind, and the later port was given blue without being
    told). Both keep the costume they picked, as the stage select's cards show it on both machines,
    and P2 is drawn with the lighter shade (online_match.cpp, the colour clash); game 1 plays to
    its end with the same shades on both machines (online_set.play_game checks them)."""
    from test_special_modes import costume_on_css
    test = "ranked-mirror-costume"
    ua, ub = backend.create_user("rmca", "RMCA"), backend.create_user("rmcb", "RMCB")
    a = _boot(dolphin, "rmc-a", backend, ua, gpu_backend, test, "gameplay")
    b = _boot(dolphin, "rmc-b", backend, ub, gpu_backend, test, "gameplay")
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("ranked"), lambda: b.to_css("ranked"))
    for g in (a, b):
        costume_on_css(g, B.CSS_ID["marth"], 0)
        B.step(g.c, 10)
    _to_ranked_css(a, b)
    _search_ranked(a)
    _search_ranked(b)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    _paired(a, b)

    _both_on([a, b], SSS, "game 1: both on the stage select")
    fa, fb = _both_shown(a, 0), _both_shown(b, 0)
    assert fa["failed"] == 0 and fb["failed"] == 0, (fa, fb)
    for g in (a, b):
        lock = online_set.local(g.c)["lock"]
        assert lock["char_kind"] == B.CHAR_KIND["marth"] and lock["costume"] == 0, lock
    # Marth's first portrait on both cards, on both machines.
    assert fa["texNo"][0] == fa["texNo"][1] == fb["texNo"][0] == fb["texNo"][1], (fa, fb)

    online_set.wait(lambda: online_set.scene(a.c) == "scMelee", 300, "game 1")
    B.step(a.c, 5)
    setup = B.read_match_setup(a.c.read_mem)
    assert setup and [setup.players[p].color_no for p in (0, 1)] == [0, 0], setup
    rep = online_set.play_game([a, b], 1)
    print("mirror:", rep["setup"], rep.get("shades"))
    assert rep["checksums"]["mismatches"] == 0, rep
    assert all(sh["init"][:2] == [0, 3] for sh in rep["shades"]), rep["shades"]


# After DEBUG_EXTRA's dropRead, retried, fallbacks and a pad: badge[2], hiddenNames, a pad (u8s),
# badgeDrawn[2] (u32s), badgeAt[3] (floats).
BADGES = DEBUG_EXTRA + 4


def _badges(g: Game) -> dict[str, Any]:
    v = struct.unpack(">4B2I3f", g.c.read_mem(_sym(g, "g_sssPortraits") + BADGES, 24))
    return {"badge": v[0:2], "hidden": v[2], "drawn": v[4:6], "at": v[6:9]}


@pytest.mark.slow
def test_ranked_stage_select_rank_badges(backend, dolphin: Callable[..., DolphinInstance],
                                         gpu_backend: str) -> None:
    """Each card's plate shows the player's rank badge over its pencil (card 2177): A (Gold 2) and
    B (Platinum 3, near enough to be paired) both placed. mm's ticket carries each player's held
    rank (rank.index), Dolphin sends the badges in GameStep pvBadge. A's Ranked Opponent is Full:
    both badges, its own on the left, drawn every frame. B's is Blind: no badges, the opponent's
    name ???? (the CSS line and the plate) and their in-game port in hiddenNames (match_hud.cpp
    writes [Hidden] under their damage)."""
    test = "ranked-sss-badges"
    ua, ub = backend.create_user("rsba", "RSBA"), backend.create_user("rsbb", "RSBB")
    for u, rating, rank in ((ua, 1383, 7), (ub, 1460, 9)):   # Gold 2, Platinum 3 (ratings.rank)
        backend.query(f"INSERT INTO ratings (uid, game, rating, sets_played, wins, losses, rank, rd) "
                      f"VALUES ('{u.uid}', '{GAME}', {rating}, 12, 8, 4, {rank}, 80)")
    a = _boot(dolphin, "rsb-a", backend, ua, gpu_backend, test, "gameplay",
              dolphin_ini={"Online": {"RankedOpponent": "Full"}})
    b = _boot(dolphin, "rsb-b", backend, ub, gpu_backend, test, "gameplay",
              dolphin_ini={"Online": {"RankedOpponent": "Blind"}})
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("ranked"), lambda: b.to_css("ranked"))
    _to_ranked_css(a, b)
    _search_ranked(a)
    _search_ranked(b)
    _peer_shown(a, ub)
    _wait(lambda: (lambda r: r if r["cmd"] == CMD_GET_MATCH_STATE and r["mm_state"] == 4
                   and r["peer_name"] == "????" else None)(b.response()), 60, "B told about ????")
    _paired(a, b)
    _wait_view(b, lambda v: v["type"] == 3 and v["text"].startswith("Opponent: ???? - "), "B's CSS line")

    _both_on([a, b], SSS, "game 1: both on the stage select")
    _both_shown(a, 0)
    fb = _both_shown(b, 0)
    _wait(lambda: _badges(a)["drawn"][0] > 0, 15, "A's badges drawn")
    first = _badges(a)
    B.step(a.c, 10)
    ba, bb = _badges(a), _badges(b)
    a.shot("g1-sss-full")
    b.shot("g1-sss-blind")
    assert ba["badge"] == (8, 10) and ba["hidden"] == 0, ba   # its own (Gold 2) on the left
    assert ba["drawn"][0] > first["drawn"][0] and ba["drawn"][1] > first["drawn"][1], (first, ba)
    assert bb["badge"] == (0, 0) and bb["drawn"] == (0, 0), bb
    assert bb["hidden"] == 1 << fb["port"][1], (bb, fb)   # the opponent's in-game port
