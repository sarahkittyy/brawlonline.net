"""The waiting room: Unranked and Ranked search from Brawl's online waiting room (the Online
Training stage, a Sandbag in the middle, the search line in the room's scrolling banner), as
Brawl's own "With Anyone" and Brawlback's Quickplay do (docs/game-code.md, "The waiting room").

Instances are named ``wr-*`` (``ppharness clean --prefix wr-``). Screenshots go to
``run/artifacts/game-bridge/<test>/``. Needs what ``test_online_unranked.py`` needs.
"""

from __future__ import annotations

import json
import re
import struct
import time
from pathlib import Path
from typing import Callable, Iterator

import pytest

from ppharness import brawl as B
from ppharness import crossplay
from ppharness import paths
from ppharness.backend import OnlineBackend
from ppharness.client import PadInput
from ppharness.instance import DolphinInstance
from ppharness.recomp import game_output

from test_online import _make_backend, _wait
from test_online_game import NOTAP_TAG, Game, _boot, _both, _find_logged, _peer_shown, online_set, ppom
from test_online_ranked import STARTERS, _ranked, _strike_to, _wait_view
from test_online_alt_costumes import ALT_R, ALT_Z, COSTUME_ALT_R, COSTUME_ALT_Z, _alt_words, _check_match, _mm_costumes, _stale_words

import mod_adapt  # noqa: E402
import patch_sd  # noqa: E402  (tools/sdcard, on the path from test_online_game)

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu]

ROOT = paths.workspace_root()
STAGE_ONLINE_TRAINING = 0x37
ST_MANSION = "st_mansion.rel"   # P+'s module for the Online Training stage (Training.param)
UNRANKED_STAGES = [0x21, 0x2D]   # Smashville, Dream Land (a two-stage test list)
WIFIPR_HUD = 0x805A0300          # ifWifiprTask's HUD: the banner and the player panels
NETWORK_HEAP, NETWORK_HEAP_SIZE = 0x90E77500, 0x143800   # Brawl's heap 6, where the plugin is linked
SCREEN_ONLINE_BUSY = 4           # PPOM: an online search (the launcher shows no "In game")
# training_room.cpp's debug word (scratch[5]): 0xF the step (3 in the room, 7 after it), 0xF0
# the room's exit code, 0xF00 how it ended (1 the match, 2 the CSS), 0x10000 the banner seen, 0x20000 a Sandbag made,
# 0x80000 the room's song (Brawl's "Online Training Room", X07) played, 0x100000 a CPU in it.
SCR_ROOM = 5
ROOM_RUNNING, ROOM_ENDED = 3, 7
ROOM_BANNER, ROOM_SANDBAG, ROOM_SONG, ROOM_CPU = 0x10000, 0x20000, 0x80000, 0x100000


def _fade(g: Game) -> int:
    """The alpha of the black drawn over the screen last frame (training_room.cpp fadeAlpha)."""
    return _room(g) >> 24


@pytest.fixture(scope="module")
def backend(tmp_path_factory: pytest.TempPathFactory) -> Iterator[OnlineBackend]:
    rules = json.loads((ROOT / "server" / "config" / "rulesets.json").read_text(encoding="utf-8"))
    rules["unranked"]["stages"] = UNRANKED_STAGES
    path = tmp_path_factory.mktemp("rulesets") / "rulesets.json"
    path.write_text(json.dumps(rules), encoding="utf-8")
    be = _make_backend(rulesets_file=path, ticket_ttl_secs=120)
    try:
        yield be
    finally:
        be.stop()


def _room(g: Game) -> int:
    return g.debug_scratch()[SCR_ROOM]


def _stage_kind(g: Game) -> int:
    mm = g.c.read_u32(g.c.read_u32(0x805A00E0) + 8)   # GameGlobal -> gmGlobalModeMelee
    return int.from_bytes(g.c.read_mem(mm + 0x1A, 2), "big")


def _fighter_x(g: Game) -> float | None:
    ps = B.read_players(g.c.read_mem, max_entries=1)
    return ps[0].x if ps else None


def _in_room(g: Game) -> bool:
    return g.scene() == "scMelee" and (_room(g) & 0xF) == ROOM_RUNNING


def _lock_in_held(g: Game, held: tuple[str, ...]) -> None:
    """START with `held` down on the connected CSS (game 1's character step): locks in."""
    n = online_set.local(g.c)["lock"]["seq"]
    r = 255 if "R" in held else 0
    for _ in range(4):
        g.c.pad_script(g.pad, [PadInput(buttons=list(held), r=r, hold=12),
                               PadInput(buttons=list(held) + ["START"], r=r, hold=8), PadInput(hold=6)])
        try:
            _wait(lambda: online_set.local(g.c)["lock"]["seq"] > n, 3, "the lock-in")
            return
        except AssertionError:
            continue
    raise AssertionError(f"{'+'.join(held)}+START x4: no lock-in")


def _search(g: Game, mode: int, held: tuple[str, ...] = ()) -> None:
    """START on the CSS locks in and searches (FIND_OPPONENT); the CSS leaves for the room.
    `held`: buttons down with that START (P+'s alt costume: Z AltZ, R AltR)."""
    n = g.finds()
    if held:
        r = 255 if "R" in held else 0
        for _ in range(4):
            g.c.pad_script(g.pad, [PadInput(buttons=list(held), r=r, hold=12),
                                   PadInput(buttons=list(held) + ["START"], r=r, hold=8), PadInput(hold=6)])
            try:
                _wait(lambda: g.finds() > n, 3, "FIND_OPPONENT")
                break
            except AssertionError:
                continue
        else:
            raise AssertionError(f"{'+'.join(held)}+START x4: no FIND_OPPONENT")
    else:
        g.press_until("START", lambda: g.finds() > n, "FIND_OPPONENT")
    _find_logged(g, mode, "")
    # (A room whose match is already set up ends as soon as it runs.)
    _wait(lambda: _in_room(g) or (_room(g) & 0xF) == ROOM_ENDED, 30, f"{g.inst.name} in the waiting room")


def _banner_shown(g: Game, text: str) -> bool:
    """training_room.cpp's banner line (s_banner, in the plugin's .bss) is `text`."""
    want = text.encode() + b"\0"
    ranges = ppom._module_data_ranges(g.c) or [(NETWORK_HEAP, NETWORK_HEAP_SIZE)]
    for base, size in ranges:
        for a in range(base, base + size, 0x10000):
            n = min(0x10000 + len(want), base + size - a)
            if want in g.c.read_mem(a, n):
                return True
    return False


def _check_room(g: Game, shot: str, mode: str = "UNRANKED") -> None:
    """The room is Brawl's Online Training stage with the player's fighter, the Sandbag and the
    search line in the banner (the mode first: Sarah's board, 2026-11-02), and Dolphin runs no
    match in it."""
    assert _stage_kind(g) == STAGE_ONLINE_TRAINING, hex(_stage_kind(g))
    _wait(lambda: _fade(g) == 0, 5, "the room out of the fade")
    _wait(lambda: _room(g) & ROOM_BANNER, 10, "the banner line")
    _wait(lambda: _banner_shown(g, f"{mode} - Searching for opponent - Hold START to cancel"), 5, "the banner's text")
    _wait(lambda: _room(g) & ROOM_SANDBAG, 10, "the Sandbag")
    # Brawl's own waiting room song, whatever P+'s tracklist drew (Sarah, 2026-10-24): X07
    # streams from the disc, so P+'s SD stream open of it fails (the log's last song).
    assert _room(g) & ROOM_SONG, hex(_room(g))
    text = game_output(g.inst)   # Dolphin's OSREPORT lines, or a recomp's "[OSReport]" ones
    songs = re.findall(r"SDStreamOpen[^\n]*/strm/([^\n]*)\.brstm", text)
    assert songs and songs[-1] == "X07", songs[-3:]
    x0 = _fighter_x(g)
    g.steps("stick left 30", "wait 10")
    x1 = _fighter_x(g)
    assert x0 is not None and x1 is not None and x1 < x0 - 5, ("the player's controller moves the fighter", x0, x1)
    g.steps("tap A 4", "wait 20")
    # Brawl's "Seeking..." player panels are hidden (the user's, 2026-10-16): every panel of the
    # room's HUD (0x805A0300, +0x1C..) is in state 0, none.
    hud = g.c.read_u32(WIFIPR_HUD)
    assert [g.c.read_u32(g.c.read_u32(hud + 0x1C + 4 * k) + 8) for k in range(7)] == [0] * 7
    g.shot(shot)
    st = g.c.mm_status()
    assert st["state"] == "matchmaking", st
    assert ppom.read_room(g.c, ppom.find_block(g.c))["screen"] == SCREEN_ONLINE_BUSY


def _logs_clean(g: Game) -> None:
    """Dolphin never took the room for the match (GameplaySession OnStageCreate, IsWaitingRoom)."""
    text = (g.inst.user_dir / "Logs" / "dolphin.log").read_text(errors="replace")
    assert "differs beyond the stage variant" not in text


def _back_on_css(g: Game, what: str) -> None:
    _wait(lambda: g.scene() == "scSelctCharacter" and (_room(g) & 0xF) == ROOM_ENDED, 30, what)


@pytest.mark.slow
def test_unranked_set_from_the_waiting_room(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                            gpu_backend: str) -> None:
    """A searches alone and waits in the room; B searches, the server pairs them, both rooms end
    and game 1 starts by itself; the set plays as it does from the CSS (no desync)."""
    test = "waiting-room-unranked"
    ua, ub = backend.create_user("nora", "NORA"), backend.create_user("otto", "OTTO")
    a = _boot(dolphin, "wr-a", backend, ua, gpu_backend, test, "gameplay")
    b = _boot(dolphin, "wr-b", backend, ub, gpu_backend, test, "gameplay")
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("unranked"), lambda: b.to_css("unranked"))
    for g in (a, b):
        B.write_rules(g.c, stocks=2, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)

    _search(a, 1)
    assert _in_room(a)
    _check_room(a, "01-room-searching")
    _search(b, 1)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    rep = online_set.play_set([a, b], games=2, mode="unranked")
    stages = [g["stage"] for g in rep["games"]]
    assert sorted(stages) == sorted(UNRANKED_STAGES), [hex(s) for s in stages]
    for g in (a, b):
        assert _room(g) & 0xF0F == 0x100 | ROOM_ENDED, hex(_room(g))   # ended into the match
        assert g.bridge()["lost"] == 0
        _logs_clean(g)
        g.c.mm_cancel()


def _modules(g: Game) -> list[str]:
    """The modules gfModuleManager has loaded, by name (what its isLoaded and destroy compare):
    the manager at *0x805A0038, its 16 gfModuleInfo (60 bytes) from +8, each with its gfModule
    at +0 and its name at +0x1A."""
    mgr = g.c.read_u32(0x805A0038)
    names = []
    for i in range(16):
        info = mgr + 8 + 60 * i
        if g.c.read_u32(info):
            names.append(g.c.read_mem(info + 0x1A, 33).split(b"\0")[0].decode("latin-1"))
    return names


@pytest.mark.slow
def test_waiting_room_again_after_unranked(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                           gpu_backend: str) -> None:
    """Bug report #31 (2026-10-16): the room that ends straight into Unranked's game 1 left its
    stage module (P+'s st_mansion.rel) loaded, and the next search's room hung the game as it
    loaded (training_room.cpp, "The stage module's name"). After game 1 the module is gone, and
    the next room loads and plays."""
    test = "waiting-room-again"
    ua, ub = backend.create_user("ida", "IDA"), backend.create_user("jon", "JON")
    a = _boot(dolphin, "wr-aa", backend, ua, gpu_backend, test, "gameplay")
    b = _boot(dolphin, "wr-ab", backend, ub, gpu_backend, test, "gameplay")
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("unranked"), lambda: b.to_css("unranked"))
    for g in (a, b):
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)

    _search(a, 1)
    assert _in_room(a)
    _wait(lambda: ST_MANSION in _modules(a), 20, "the room's stage module loaded")
    _search(b, 1)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    online_set.play_set([a, b], games=1, mode="unranked")
    for g in (a, b):
        assert _room(g) & 0xF0F == 0x100 | ROOM_ENDED, hex(_room(g))   # ended into the match
        assert ST_MANSION not in _modules(g), (g.inst.name, "the room's stage module stayed loaded", _modules(g))

    # As the player in the report: B out of the CSS (the session ends; back on WITH ANYONE's page,
    # UNRANKED highlighted), Unranked again, search.
    a.steps("hold B 90", "until muMenuMain 600", "wait 90")
    a.steps("tap A", "wait 400", "until scSelctCharacter 600", "wait 30")
    a.steps("stick up 30", "wait 5", "tap A 8", "wait 30")
    a.shot("02-css-again")
    _search(a, 1)
    assert _in_room(a)
    _check_room(a, "03-room-again")
    _logs_clean(a)


ROOM_SKIPPED = 0x1000   # training_room.cpp skipForMatch: the match came first, no room


@pytest.mark.slow
def test_match_set_up_before_the_room_loads(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                            gpu_backend: str) -> None:
    """Bug report #628: a search matched and set game 1 up while its CSS was still fading out for
    the room. The CSS left for that match and the room, never built, stayed armed through it:
    back on the CSS after game 1, the CSS left for the room, where the player waited for good
    while the opponent waited for game 2. A's CSS is held on its fade (CFG_TEST_HOLD_ROOM_LEAVE)
    until the match is set up; game 1 comes without a room, and game 2 follows it."""
    test = "waiting-room-skipped"
    ua, ub = backend.create_user("pia", "PIA"), backend.create_user("quinn", "QUIN")
    a = _boot(dolphin, "wr-sa", backend, ua, gpu_backend, test, "gameplay")
    b = _boot(dolphin, "wr-sb", backend, ub, gpu_backend, test, "gameplay")
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("unranked"), lambda: b.to_css("unranked"))
    for g in (a, b):
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)

    _search(b, 1)
    ppom.set_cfg_bits(a.c, ppom.CFG_TEST_HOLD_ROOM_LEAVE)
    n = a.finds()
    a.press_until("START", lambda: a.finds() > n, "FIND_OPPONENT")
    _find_logged(a, 1, "")
    _peer_shown(a, ub)
    _wait(lambda: a.scene() == "scMelee", 60, "A in game 1")
    ppom.set_cfg_bits(a.c, ppom.CFG_TEST_HOLD_ROOM_LEAVE, False)
    assert _stage_kind(a) != STAGE_ONLINE_TRAINING, "A's game 1 is the room"
    rep = online_set.play_set([a, b], games=2, mode="unranked")
    assert len(rep["games"]) == 2
    # No room at all on A's side (step 0 none, 3 running, 7 ended), the match taken first.
    assert _room(a) & 0xF == 0 and _room(a) & ROOM_SKIPPED, hex(_room(a))
    for g in (a, b):
        assert g.bridge()["lost"] == 0
        _logs_clean(g)
        g.c.mm_cancel()


def _queue_paired(g: Game, queue: str) -> str:
    """The launcher's hand-off after its search of several games found the opponent (join-room.json
    kind "queue" with "paired": true, docs/rooms-protocol.md §5)."""
    import os
    import uuid
    from datetime import datetime, timezone
    rid = str(uuid.uuid4())
    created = datetime.now(timezone.utc).isoformat(timespec="milliseconds").replace("+00:00", "Z")
    d = Path(g.inst.user_dir) / "Online"
    tmp = d / "join-room.json.tmp"
    tmp.write_text(json.dumps({"version": 1, "id": rid, "kind": "queue", "queue": queue, "paired": True,
                               "createdAt": created}))
    os.replace(tmp, d / "join-room.json")
    return rid


def _paired_css(g: Game, queue: str, mode_state: int) -> None:
    """From the ONLINE page, the launcher's paired hand-off takes the game to `queue`'s CSS
    (directNumber with QUEUE_PAIRED)."""
    from test_rooms_game import launcher_answer, menu_state, until_view
    j = until_view(g, lambda v: True, "the room view")["direct_join"]
    rid = _queue_paired(g, queue)
    assert launcher_answer(g, rid)["result"] == "accepted"
    v = until_view(g, lambda v: v["direct_join"] == (j + 1) & 0xFF, f"on the {queue} CSS", timeout=60)
    assert v["direct_queue"] == (2 if queue == "ranked" else 1) | 0x80, v
    assert "its search paired" in " ".join(g.c.call("rooms_status")["log"])
    _wait(lambda: g.scene() == "scSelctCharacter", 60, "on the CSS")
    _wait(lambda: menu_state(g) == mode_state, 10, f"the CSS is {queue}'s")
    g.steps("wait 60")


def _stays_on_css(g: Game, seconds: float) -> None:
    """The search goes on with the CSS on screen: no waiting room (training_room.cpp's step 0)."""
    end = time.time() + seconds
    while time.time() < end:
        assert g.scene() == "scSelctCharacter" and _room(g) & 0xF == 0, (g.scene(), hex(_room(g)))
        time.sleep(0.2)


def test_launcher_paired_unranked_search_waits_on_the_css(backend: OnlineBackend,
                                                          dolphin: Callable[..., DolphinInstance],
                                                          gpu_backend: str) -> None:
    """Board card, 2026-12-08: after a launcher search of several games found the opponent, the
    game went to the CSS, the player picked, went into the waiting room and straight back out of it.
    The launcher's paired hand-off now searches from the CSS: A (paired) picks and presses START and
    stays on the CSS; B searches from its own room; game 1 starts from A's CSS."""
    from test_rooms_game import pick
    test = "paired-unranked"
    ua, ub = backend.create_user("pia", "PIA"), backend.create_user("quin", "QUIN")
    a = _boot(dolphin, "pq-a", backend, ua, gpu_backend, test, "gameplay")
    b = _boot(dolphin, "pq-b", backend, ub, gpu_backend, test, "gameplay")
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _paired_css(a, "unranked", 2)
    b.to_css("unranked")
    for g in (a, b):
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)

    pick(a)
    a.steps("wait 30")
    a.shot("00-paired-searching-press-start")   # "Searching... Press START": the match is held here
    n = a.finds()
    a.press_until("START", lambda: a.finds() > n, "FIND_OPPONENT")
    _find_logged(a, 1, "")
    _stays_on_css(a, 3)
    a.shot("01-paired-search-on-the-css")
    _search(b, 1)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    online_set.play_set([a, b], games=1, mode="unranked")
    assert _room(a) & 0xF == 0, hex(_room(a))   # never in the room
    assert _room(b) & 0xF0F == 0x100 | ROOM_ENDED, hex(_room(b))   # B's ended into the match
    for g in (a, b):
        assert g.bridge()["lost"] == 0
        g.c.mm_cancel()


def test_launcher_paired_ranked_search_starts_on_the_css(backend: OnlineBackend,
                                                         dolphin: Callable[..., DolphinInstance],
                                                         gpu_backend: str) -> None:
    """The same for Ranked: on the paired hand-off's Ranked CSS the search starts by itself once a
    character is placed (no START), stays on the CSS, and game 1's character step comes there with
    the opponent's name, so the player picks once; both then reach the stage select."""
    from test_online_ranked import SSS, _both_on, _search_ranked
    from test_rooms_game import pick
    test = "paired-ranked"
    ua, ub = backend.create_user("rory", "RORY"), backend.create_user("sage", "SAGE")
    a = _boot(dolphin, "pr-a", backend, ua, gpu_backend, test, "gameplay")
    b = _boot(dolphin, "pr-b", backend, ub, gpu_backend, test, "gameplay")
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _paired_css(a, "ranked", 1)
    b.to_css("ranked")
    for g in (a, b):
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)

    n = a.finds()
    _stays_on_css(a, 2)
    assert a.finds() == n, "nothing searched before a character is placed"
    pick(a)
    _wait(lambda: a.finds() > n, 5, "the search, with no START")
    _find_logged(a, 0, "")
    _stays_on_css(a, 3)
    a.shot("01-paired-ranked-search-on-the-css")
    _search_ranked(b)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    v = _wait_view(a, lambda v: v["game"] == 1 and v["type"] == 3, "game 1's character step")
    assert v["my_turn"] and v["text"].startswith(f"Opponent: {b.name} - Press START ("), v
    assert a.scene() == "scSelctCharacter" and _room(a) & 0xF == 0, (a.scene(), hex(_room(a)))
    a.steps("wait 30")
    a.shot("02-character-step-on-the-same-css")
    _both_on([a, b], SSS, "game 1: both on the stage select")
    assert _room(a) & 0xF == 0, hex(_room(a))
    for g in (a, b):
        g.c.mm_cancel()


def _x07_tracklist() -> bytes:
    """A P+ tracklist (tools/sdcard/tlst.py's format) whose one song is the room's own, X07, a
    vanilla song (no file name: 0xFFFF)."""
    title = b"Online Training Room\0"
    entry = struct.pack(">IHBBHHI", 0x26FF, 0, 0x50, 0x28, 0xFFFF, 0, 0)
    return b"TLST" + struct.pack(">IHH", 1, 28 + len(title), 28) + entry + title


def _x07_streams(g: Game) -> int:
    return len(re.findall(r"SDStreamOpen[^\n]*/strm/X07\.brstm", game_output(g.inst)))


def _set_rule_alc(g: Game) -> int:
    """The rules menu's AUTO L-CANCEL: the set rule's +0xB (GameGlobal+0x1C)."""
    return g.c.read_mem(g.c.read_u32(g.c.read_u32(0x805A00E0) + 0x1C) + 0xB, 1)[0]


def test_offline_rules_take_the_builds_auto_l_cancel(backend: OnlineBackend,
                                                     dolphin: Callable[..., DolphinInstance],
                                                     gpu_backend: str) -> None:
    """Bug report #606 (2026-12-11): after the online modes, Cobalt's offline Versus and Training
    played auto L-cancel off, where Cobalt's own offline boot plays it on. Its netplay codeset sets
    the rules' defaults at boot with it off (NETPLAY.GCT's Default Settings Modifier, +0xB 0; its
    offline RSBE01.GCT 1). The plugin puts the build's in once, when Dolphin writes the build's
    LAYOUT autoLCancel (mm sends [1] for a build whose Unranked rules play it, Cobalt's; this
    backend strips the mods' rules, so the test writes it as Dolphin does): on the main menu, on
    the online CSS (the waiting room's rules) and back on the main menu after it."""
    u = backend.create_user("alci", "ALCI")
    g = _boot(dolphin, "wr-alc", backend, u, gpu_backend, "offline-alc", "record")
    g.to_main_menu()
    blk = ppom.find_block(g.c)
    assert "autoLCancel" not in ppom.read_layout(g.c, blk)["set"]
    assert ppom.write_layout(g.c, blk, {"autoLCancel": [1.0]}, seq=99)
    _wait(lambda: _set_rule_alc(g) == 1, 5, "the build's auto L-cancel in the offline rules")
    g.to_online_page()
    g.to_css("unranked")
    assert _set_rule_alc(g) == 1, "the online CSS plays the build's"
    g.steps("hold B 90", "until muMenuMain 600", "wait 60", "tap B", "wait 60", "tap B", "wait 60")
    g.shot("01-main-menu-after-online")
    assert g.scene() == "muMenuMain", g.scene()
    assert _set_rule_alc(g) == 1, "offline again: the build's"


@pytest.mark.slow
def test_waiting_room_song_ends_with_the_room(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                              gpu_backend: str) -> None:
    """Bug report #147 (2026-10-25: "music from waiting room sometimes carries over into the
    game"). sndSystem::playBGM keeps the song that plays when it is asked for the same id, and
    the room ends straight into game 1 with no menu between: when game 1's song had the room's
    id (P+ numbers each tracklist's SD songs F000, F001...: the room's F002 and Battlefield's
    F002 are two songs), the room's song went on through the match. Both test stages get a
    tracklist with only the room's X07: the match must start its own stream of it."""
    test = "waiting-room-song"
    tlst = _x07_tracklist()
    adds = [(tlst, f"/Project+/pf/sound/{d}/{s}.tlst") for d in ("tracklist", "netplaylist")
            for s in ("Smashville", "Dream_Land")]

    def same_song(d: Path) -> None:
        patch_sd.patch_image(d / "Wii" / "sd.raw", adds)

    ua, ub = backend.create_user("kai", "KAI"), backend.create_user("lou", "LOU")
    a = _boot(dolphin, "wr-sa", backend, ua, gpu_backend, test, "gameplay", before_launch=same_song)
    b = _boot(dolphin, "wr-sb", backend, ub, gpu_backend, test, "gameplay", before_launch=same_song)
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("unranked"), lambda: b.to_css("unranked"))
    for g in (a, b):
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)

    _search(a, 1)
    assert _in_room(a)
    _check_room(a, "01-room-searching")
    _search(b, 1)
    for g in (a, b):
        _wait(lambda: g.scene() == "scMelee" and (_room(g) & 0xF0F) == 0x100 | ROOM_ENDED, 60,
              f"{g.inst.name} in game 1")
    # The room's stream, then game 1's own (before: none, the room's song played on).
    for g in (a, b):
        _wait(lambda: _x07_streams(g) >= 2, 15, f"{g.inst.name}: game 1's song stream")
        assert _x07_streams(g) == 2, (g.inst.name, _x07_streams(g))
    a.shot("02-game-1")
    for g in (a, b):
        g.c.mm_cancel()


@pytest.mark.slow
def test_menu_song_ends_with_the_css(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                     gpu_backend: str) -> None:
    """Bug report #620 (2026-12-11, Cobalt: a Castle Siege match played the CSS's song). The same
    as #147's, from the CSS: a player whose next game's stage is not theirs to pick goes from the
    CSS straight into the match, with the CSS's song playing (offline, and online for the picker,
    the stage select's pick stops it). Cobalt's Menu.tlst numbers its SD songs F000.. as every
    stage's tracklist does, so the CSS's F001 and Castle_Siege.tlst's F001 were one id: the match
    opened no stream and the CSS's song played through it. Here the menus' and both test stages'
    tracklists hold only X07, and Unranked's game 2 is set up from the CSS on both machines: game
    2 must open its own X07 stream after the CSS (before: none, the CSS's played on)."""
    test = "menu-song-ends"
    tlst = _x07_tracklist()
    adds = [(tlst, f"/Project+/pf/sound/{d}/{s}.tlst") for d in ("tracklist", "netplaylist")
            for s in ("Menu", "Smashville", "Dream_Land")]

    def same_song(d: Path) -> None:
        patch_sd.patch_image(d / "Wii" / "sd.raw", adds)

    ua, ub = backend.create_user("mona", "MONA"), backend.create_user("milo", "MILO")
    a = _boot(dolphin, "ms-a", backend, ua, gpu_backend, test, "gameplay", before_launch=same_song)
    b = _boot(dolphin, "ms-b", backend, ub, gpu_backend, test, "gameplay", before_launch=same_song)
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("unranked"), lambda: b.to_css("unranked"))
    for g in (a, b):
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)
    _search(a, 1)
    _search(b, 1)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    online_set.play_set([a, b], games=2, mode="unranked")
    for g in (a, b):
        log = game_output(g.inst)
        cut = log.rfind("scSelctCharacter -> scMemoryChange")   # game 2's CSS left
        end = log.find("scMelee -> ", cut)
        assert cut >= 0 and end > cut, (g.inst.name, cut, end)
        assert "PlayID[26FF]" in log[log.rfind("-> scSelctCharacter", 0, cut):cut], (
            g.inst.name, "the CSS before game 2 played X07")
        assert len(re.findall(r"SDStreamOpen[^\n]*/strm/X07\.brstm", log[cut:end])) == 1, (
            g.inst.name, "game 2 opened its own X07 stream", log[cut:end][-3000:])
        g.c.mm_cancel()


@pytest.mark.slow
def test_waiting_room_cancels(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                              gpu_backend: str) -> None:
    """START held for half a second in the room cancels the search and goes back to the CSS, the
    character still selected; a short START press does nothing (bug report #37, 2026-10-16: a
    press as Training's pause cancelled a ranked search as its match was made). B, short or
    held, is the fighter's and cancels nothing (the user's, 2026-10-16: no hold B to leave the
    room). The player plays from controller port 4, the one that pressed START on the CSS."""
    test = "waiting-room-cancel"
    ua = backend.create_user("pia", "PIA")
    a = _boot(dolphin, "wr-c", backend, ua, gpu_backend, test, "gameplay", standard_controllers=(3,))
    a.pad = 3
    a.to_main_menu()
    a.to_online_page()
    a.to_css("unranked")
    picked = a.css()["char"]

    _search(a, 1)
    assert _in_room(a)
    _check_room(a, "00-room-port-4")
    a.steps("wait 30", "tap START 4", "wait 30", "tap START 20", "wait 30")
    assert _in_room(a), "a START press (or 20 frames) does not leave the room"
    assert a.c.mm_status()["state"] == "matchmaking", "nor cancel the search"
    a.steps("tap START 40")
    # The screen goes black before the room ends, and stays black through the load.
    _wait(lambda: _fade(a) == 255, 5, "the fade to black")
    _back_on_css(a, "back on the CSS after holding START")
    _wait(lambda: a.c.mm_status()["state"] == "idle", 10, "the search cancelled")
    a.steps("wait 40")
    assert _fade(a) == 0, "the CSS out of the fade"
    a.shot("01-css-after-start")
    assert a.css()["char"] == picked, (a.css(), picked)

    _search(a, 1)
    assert _in_room(a)
    a.steps("wait 30", "tap B 6", "wait 30")
    assert _in_room(a), "a short B is an attack, not a cancel"
    a.steps("tap B 120", "wait 30")
    a.shot("02-room-after-hold-b")
    assert _in_room(a), "holding B does not leave the room"
    assert a.c.mm_status()["state"] == "matchmaking", "nor cancel the search"


def _room_cpu(g: Game, level: int, character: int) -> None:
    """The launcher's Waiting Room setting, as it reaches a running game (waiting-room.json)."""
    online = g.inst.user_dir / "Online"
    (online / "waiting-room.tmp").write_text(json.dumps({"version": 1, "cpuLevel": level, "cpuCharacter": character}))
    (online / "waiting-room.tmp").replace(online / "waiting-room.json")
    _wait(lambda: not (online / "waiting-room.json").exists(), 10, "waiting-room.json taken")
    time.sleep(0.2)   # GameBridge writes it into the game's memory on its next frame


def _room_player(g: Game, i: int) -> bytes:
    """Player i's gmPlayerInitData in the room's match setup."""
    mm = g.c.read_u32(g.c.read_u32(0x805A00E0) + 8)
    return g.c.read_mem(mm + 0x98 + 0x5C * i, 0x5C)


def _cpu_xs(g: Game, seconds: float) -> list[float]:
    """Where the room's second fighter stands, over `seconds`."""
    out, end = [], time.monotonic() + seconds
    while time.monotonic() < end:
        out += [p.x for p in B.read_players(g.c.read_mem) if p.player_no == 1 and p.x is not None]
        time.sleep(0.25)
    return out


def _knock_out_cpu(g: Game) -> None:
    """The room's CPU is put far below the stage, where it is knocked out. Tried until it holds: on the ground
    a fighter is put back on it."""
    end = time.monotonic() + 15
    while time.monotonic() < end:
        m = B.Mem(g.c.read_mem)
        entries = m.ptr(B.FT_ENTRY_MANAGER)
        cpu = next((p for p in B.read_players(g.c.read_mem) if p.player_no == 1), None)
        if cpu is None or cpu.y is None or cpu.y < -50:
            return
        modules = m.chain(B._fighter_of_entry(m, entries + cpu.entry_index * B.FTE_SIZE) + B.FIGHTER_ACCESSER,
                          B.ACC_ENUMERATION)
        g.c.write_mem(m.ptr(modules + B.ENUM_POSTURE) + B.POSTURE_POS + 4, struct.pack(">f", -900.0))
        time.sleep(0.05)
    raise AssertionError("the CPU never left the stage")


def _cpu_y(g: Game) -> float | None:
    return next((p.y for p in B.read_players(g.c.read_mem) if p.player_no == 1), None)


@pytest.mark.slow
def test_waiting_room_cpu(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """Settings > Game > Waiting Room (board card, 2027-01-01): a CPU of the chosen level and character in the
    Sandbag's place. Level 9 fights, level 0 stands still, a character the build does not have is a random one,
    and the Sandbag comes back with the setting. Then the room ends into a normal two-player match."""
    test = "waiting-room-cpu"
    ua, ub = backend.create_user("cara", "CARA"), backend.create_user("cody", "CODY")
    a = _boot(dolphin, "wr-cpu-a", backend, ua, gpu_backend, test, "gameplay",
              dolphin_ini={"Online": {"WaitingRoomCpuLevel": 9, "WaitingRoomCpuCharacter": 0x07}})
    a.to_main_menu()
    a.to_online_page()
    a.to_css("unranked")

    def room(shot: str, level: int, rank: int, kind: int | None) -> int:
        _search(a, 1)
        _wait(lambda: _fade(a) == 0, 8, f"{shot}: the room out of the fade")
        _wait(lambda: _room(a) & ROOM_CPU, 5, f"{shot}: a CPU in the room")
        p = _room_player(a, 1)
        assert p[1] == 1 and (p[0x1E], p[0x1F]) == ((0, rank) if level else (1, 0)), p.hex(" ")
        assert kind is None or p[0] == kind, hex(p[0])
        assert [_room_player(a, i)[1] for i in (2, 3)] == [3, 3]
        xs = _cpu_xs(a, 8 if level else 4)
        assert xs, f"{shot}: no second fighter"
        a.shot(shot)
        if level:
            assert max(xs) - min(xs) > 10, (shot, xs)   # it comes at the player
        else:
            assert max(xs) - min(xs) < 2, (shot, xs)
        assert not _room(a) & ROOM_SANDBAG, hex(_room(a))
        return p[0]

    def cancel() -> None:
        a.c.pad_script(a.pad, [PadInput(buttons=["START"], hold=60)])
        _back_on_css(a, "cancelled back to the CSS")
        time.sleep(1.0)

    room("01-level-9-fox", 9, 100, 0x07)
    _knock_out_cpu(a)   # it comes back
    _wait(lambda: (_cpu_y(a) or -900) > -1, 12, "the CPU back after a knock-out")
    cancel()
    _room_cpu(a, 0, -2)
    own = room("02-level-0-same", 0, 0, None)
    assert own == _room_player(a, 0)[0], hex(own)
    cancel()
    _room_cpu(a, 5, 0xFD)   # no build has this kind
    assert room("03-level-5-random", 5, 42, None) != 0xFD
    cancel()
    _room_cpu(a, -1, -1)
    _search(a, 1)
    _wait(lambda: _room(a) & ROOM_SANDBAG, 15, "the Sandbag again")
    assert not _room(a) & ROOM_CPU and _room_player(a, 1)[1] == 3
    cancel()

    # A room with a CPU ends into the match.
    _room_cpu(a, 9, 0x07)
    b = _boot(dolphin, "wr-cpu-b", backend, ub, gpu_backend, test, "gameplay")
    b.to_main_menu()
    b.to_online_page()
    b.to_css("unranked")
    for g in (a, b):
        B.write_rules(g.c, stocks=2, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)
    room("04-before-the-match", 9, 100, 0x07)
    _search(b, 1)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    online_set.play_set([a, b], games=2, mode="unranked")
    for g in (a, b):
        assert g.bridge()["lost"] == 0
        _logs_clean(g)
        g.c.mm_cancel()


@pytest.mark.slow
def test_waiting_room_cancel_start_held_on(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                           gpu_backend: str) -> None:
    """Bug report #404: the START held in the room to cancel, held on after the CSS is back, does
    not search again (the CSS's START is the search). It searches once let go and pressed again."""
    test = "waiting-room-cancel-held"
    ua = backend.create_user("pia", "PIA")
    a = _boot(dolphin, "wr-h", backend, ua, gpu_backend, test, "gameplay")
    a.to_main_menu()
    a.to_online_page()
    a.to_css("unranked")

    _search(a, 1)
    assert _in_room(a)
    a.steps("wait 30")
    n = a.finds()
    a.steps("tap START 600", "wait 30")   # the cancel at 30 frames, the CSS back long before 600
    _back_on_css(a, "back on the CSS after holding START")
    a.shot("01-css-start-held-on")
    assert a.finds() == n, "START held on from the room's cancel searched again"
    assert a.c.mm_status()["state"] == "idle", a.c.mm_status()
    _search(a, 1)   # a new press does
    assert _in_room(a)


@pytest.mark.slow
def test_waiting_room_speed_check(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                  gpu_backend: str) -> None:
    """The room's speed check (docs/design/speed-check.md, log only): a search that waits in the
    room has its frame rate measured in 300-frame windows after the room's first 120 frames, and
    after four windows one `speed-check` goes to mm, which records it (`pp-admin speed show`). A
    search cancelled after one window sends that one; one cancelled before a whole window sends
    nothing."""
    test = "waiting-room-speed"
    ua = backend.create_user("tess", "TESS")
    a = _boot(dolphin, "wr-s", backend, ua, gpu_backend, test, "gameplay")
    a.to_main_menu()
    a.to_online_page()
    a.to_css("unranked")

    _search(a, 1)
    assert _in_room(a)
    # 120 + 4 x 300 frames, with some to spare.
    a.steps("wait 1500")
    m = a.inst.wait_for_log(r"Speed check \(unranked\): ([\d.]+) frames a second over 4 windows", timeout=30)
    assert 57.0 < float(m.group(1)) < 61.0, m.group(0)
    assert _in_room(a) and a.c.mm_status()["state"] == "matchmaking", "the check changes nothing"
    _wait(lambda: "speed check" in backend.log_text("mm"), 20, "mm's record of the check")
    a.steps("tap START 40")
    _back_on_css(a, "back on the CSS")
    _wait(lambda: a.c.mm_status()["state"] == "idle", 10, "the search cancelled")

    # Cancelled after one window (120 + 300 frames, and less than a second window).
    _search(a, 1)
    assert _in_room(a)
    a.steps("wait 560", "tap START 40")
    _back_on_css(a, "back on the CSS")
    a.inst.wait_for_log(r"Speed check \(unranked\): [\d.]+ frames a second over 1 windows", timeout=30)
    # Cancelled at once: nothing.
    _wait(lambda: a.c.mm_status()["state"] == "idle", 10, "the search cancelled")
    _search(a, 1)
    a.steps("wait 60", "tap START 40")
    _back_on_css(a, "back on the CSS")
    a.inst.wait_for_log(r"Speed check: the room ended before a whole window", timeout=30)

    def checks() -> list[str]:
        return [l for l in backend.admin("speed", "show", ua.email).splitlines() if "  check unranked" in l]
    _wait(lambda: len(checks()) == 2, 20, "both checks recorded")
    shown = checks()
    assert shown[0].count(",") == 3 and " Pass " in shown[0], shown
    assert " Unsure " in shown[1], shown
    mm_log = re.sub(r"\x1b\[[0-9;]*m", "", backend.log_text("mm"))
    assert "bad speed check" not in mm_log and "recording a speed check failed" not in mm_log, mm_log[-3000:]


@pytest.mark.slow
@pytest.mark.pplus_only("Ranked")
def test_ranked_game_1_from_the_waiting_room(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                             gpu_backend: str) -> None:
    """Ranked waits in the room too; once connected both rooms end on the CSS, the game setup
    begins (game 1's characters, "Opponent: <name>", then the strikes on the stage select) and
    game 1 plays."""
    test = "waiting-room-ranked"
    ua, ub = backend.create_user("rhea", "RHEA"), backend.create_user("sven", "SVEN")
    a = _boot(dolphin, "wr-ra", backend, ua, gpu_backend, test, "gameplay")
    b = _boot(dolphin, "wr-rb", backend, ub, gpu_backend, test, "gameplay")
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("ranked"), lambda: b.to_css("ranked"))
    for g in (a, b):
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)

    _search(a, 0)
    assert _in_room(a)
    _check_room(a, "01-room-searching", "RANKED")
    _search(b, 0)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    players = [a, b]
    host = a if _ranked(a)["local_port"] == 0 else b
    join = b if host is a else a
    for g in players:
        other = b if g is a else a
        v = _wait_view(g, lambda v: v["game"] == 1 and v["type"] == 3, "game 1's character step")
        assert v["text"].startswith(f"Opponent: {other.name} - Press START ("), v
        assert _room(g) & 0xF0F == 0x200 | ROOM_ENDED, hex(_room(g))   # ended on the CSS
        # The opponent's name is shown: from here leaving the set counts (Ranked's "left" no
        # longer says beforeStageSelect).
        _wait(lambda: _ranked(g)["stage_select"], 10, f"{g.inst.name}: the game setup noted")
    _strike_to(host, join, 0x01)
    rep = online_set.play_game(players, 1)
    assert rep["stage"] == 0x01, rep
    assert rep["checksums"]["mismatches"] == 0, rep
    for g in players:
        _logs_clean(g)


@pytest.mark.slow
@pytest.mark.pplus_only("Ranked")
def test_ranked_cancel_before_the_stage_select(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                               gpu_backend: str) -> None:
    """Bug report #37 (2026-10-16): a ranked search cancelled in the room just as its match was
    made counted as the canceller's abandon, since only the opponent reported anything. Here the
    two players drop each other's P2P packets (PPR_TEST_P2P_BLOCK), so the match stays at
    "connecting"; one holds START. Its Dolphin reports "left" before the stage select, and the
    server ends the set TERMINATED with nobody rated."""
    test = "waiting-room-ranked-cancel"
    ua, ub = backend.create_user("tove", "TOVE"), backend.create_user("ugo", "UGOX")
    a = _boot(dolphin, "wr-xa", backend, ua, gpu_backend, test, "gameplay",
              env={"PPR_TEST_P2P_BLOCK": ub.connect_code})
    b = _boot(dolphin, "wr-xb", backend, ub, gpu_backend, test, "gameplay",
              env={"PPR_TEST_P2P_BLOCK": ua.connect_code})
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("ranked"), lambda: b.to_css("ranked"))

    _search(a, 0)
    _search(b, 0)
    _wait(lambda: a.c.mm_status()["state"] == "opponent_connecting", 30, "matched, connecting")
    assert _in_room(a)
    a.steps("tap START 40")
    left = _wait(lambda: _ranked(a)["left_before_session"] or None, 10, "the left before the session")
    _back_on_css(a, "back on the CSS after holding START")
    res = _wait(lambda: (lambda r: r if r["status"] != "ASSIGNED" else None)(
        backend._http("GET", f"/v1/ranked/result?matchId={left}&uid={ua.uid}")), 30, "the set settled")
    assert res["status"] == "TERMINATED" and res["reason"] == "left before the stage select", res
    assert res["rating"] is None, res
    for u in (ua, ub):
        pub = backend._http("GET", f"/user/{u.uid}?additionalFields=rank")
        assert pub["rank"]["ratingUpdateCount"] == 0, pub
    _logs_clean(a)


def _room_alt(g: Game, want: int, shot: str) -> None:
    """In the room, the fighter (slot 0) wears the alt held on the search's START (`want`: 0,
    ALT_Z or ALT_R) and no other slot has one."""
    assert online_set.local(g.c)["lock"]["costume"] & 0xC0 == want, online_set.local(g.c)
    _wait(lambda: _fade(g) == 0, 5, "the room out of the fade")
    words = _alt_words(g)
    assert words == [{ALT_Z: 1, ALT_R: 2}.get(want, 0), 0, 0, 0], words
    c = _mm_costumes(g)[0]
    assert c == {ALT_Z: COSTUME_ALT_Z, ALT_R: COSTUME_ALT_R}.get(want, c if c < 0x20 else -1), hex(c)
    g.shot(shot)


@pytest.mark.slow
@pytest.mark.needs_files("pf/fighter/fox/FitFoxAltZ.pac", "pf/fighter/fox/FitFoxAltR.pac")
def test_waiting_room_alt_costumes(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                   gpu_backend: str) -> None:
    """Bug report #38 (2026-10-16): after a match in a Z-alt the room's fighter wore the Z-alt on
    every later search, whatever was held, until the player left online play. P+ sets each slot's
    costume from its alt words every frame, and only the match setup wrote them; the room took
    what the last match had left. Here the words start as a match with P1 in AltZ (and P+'s 2 in
    the empty slots) leaves them: a search with nothing held has no alt in the room, one with R
    held AltR, one with Z held AltZ."""
    test = "waiting-room-alt-costumes"
    ua = backend.create_user("alma", "ALMA")
    a = _boot(dolphin, "wr-alt", backend, ua, gpu_backend, test, "gameplay")
    a.to_main_menu()
    _stale_words([1, 2, 2, 2])(a)
    a.to_online_page()
    a.to_css("unranked")

    for i, (held, want) in enumerate([((), 0), (("R",), ALT_R), (("Z",), ALT_Z)]):
        _search(a, 1, held)
        assert _in_room(a)
        _room_alt(a, want, f"0{i}-room-{'+'.join(held) or 'none'}")
        a.steps("tap START 40")
        _back_on_css(a, "back on the CSS after holding START")
        _wait(lambda: a.c.mm_status()["state"] == "idle", 10, "the search cancelled")
        a.steps("wait 40")


PAD_CONFIG = 0x805B7480   # ipPadConfig: GameCube layouts 12 bytes a pad, player -> pad at +0xB5


def _room_tap_jump(g: Game) -> bool:
    """Whether the room's fighter (player 0) has tap jump on: its controller's layout in
    ipPadConfig, given at the room's setup from the name tag in its record (+0x18)."""
    _wait(lambda: _fade(g) == 0, 5, "the room out of the fade")
    cfg = g.c.read_mem(PAD_CONFIG, 0xB9)
    return bool(cfg[cfg[0xB5] * 0xC + 11] & 0x80)


def _clear_tag(g: Game) -> None:
    """A on the name plate opens the tag list on the current tag; UP to PLAYER 1 (no tag), A."""
    g.steps("tap A 8", "wait 40", "tap DUP 8", "wait 20", "tap A 8", "wait 40")
    assert g.tag() == -1, g.tag()


@pytest.mark.slow
def test_waiting_room_tag_controls(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                   gpu_backend: str) -> None:
    """Bug report #73 (2026-10-21): the room's fighter played with the controls of the tag the CSS
    was built with (the last lock-in's, none on the boot's first CSS), not of the tag picked
    before the search: a search behind. The first CSS of the boot with "NoTap" picked: tap jump
    off in the room; back on the CSS with the tag cleared: tap jump on in the next room."""
    test = "waiting-room-tag-controls"
    ua = backend.create_user("tara", "TARA")
    a = _boot(dolphin, "wr-tag", backend, ua, gpu_backend, test, "gameplay")
    a.to_main_menu()
    a.to_online_page()
    a.to_css("unranked", tag=NOTAP_TAG)
    assert a.picked_tag == 0, a.picked_tag   # the save's slot 0, "NoTap"

    _search(a, 1)
    assert _in_room(a)
    assert not _room_tap_jump(a), "the room's fighter has NoTap's controls (tap jump off)"
    a.shot("01-room-notap")
    a.steps("tap START 40")
    _back_on_css(a, "back on the CSS after holding START")
    _wait(lambda: a.c.mm_status()["state"] == "idle", 10, "the search cancelled")
    a.steps("wait 40")

    _clear_tag(a)
    _search(a, 1)
    assert _in_room(a)
    assert _room_tap_jump(a), "the room's fighter has the default controls (tap jump on)"
    a.shot("02-room-no-tag")


TAG_COSTUME_TAG = 0x804E0774     # P+'s Tag Based Costumes: the save tag index per match slot
TAG_COSTUME_PATH = 0x804E0648    # the path its fighter loader built for the last tagged fighter


@pytest.mark.slow
def test_waiting_room_tag_costume(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                  gpu_backend: str) -> None:
    """Bug report #397 (2026-11-29): with the tag put on the panel for the player (here the boot's
    first CSS, from last-tag.json), P+'s Tag Based Costumes did nothing until the tag was picked
    again by hand: P+ records a tag for its fighter loader only on a pick. The room's fighter
    (slot 0) now loads the tag's costume path (Fit<Char>$<name in hex>.pac); with the tag cleared,
    none."""
    test = "waiting-room-tag-costume"
    ua = backend.create_user("tess", "TESS")

    def put(user_dir: Path) -> None:
        p = Path(user_dir) / "Online" / "last-tag.json"
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(json.dumps({"tag": "ＮｏＴａｐ"}), encoding="utf-8")

    a = _boot(dolphin, "wr-tbc", backend, ua, gpu_backend, test, "gameplay", before_launch=put)
    a.to_main_menu()
    a.to_online_page()
    a.to_css("unranked")
    assert a.tag() == 0, a.tag()   # NoTap, not picked by hand
    _search(a, 1)
    assert _in_room(a)
    a.steps("wait 60")
    slots = a.c.read_mem(TAG_COSTUME_TAG, 4)
    path = a.c.read_mem(TAG_COSTUME_PATH, 0x80).split(b"\0")[0].decode("latin-1")
    assert slots[0] == 0 and all(t >= 0x78 for t in slots[1:]), slots.hex()
    assert path.endswith("/fighter/fox/FitFox$FF2EFF4FFF34FF41FF50.pac"), path
    a.shot("01-room-tag-costume")
    a.steps("tap START 40")
    _back_on_css(a, "back on the CSS after holding START")
    _wait(lambda: a.c.mm_status()["state"] == "idle", 10, "the search cancelled")
    a.steps("wait 40")

    _clear_tag(a)
    _search(a, 1)
    assert _in_room(a)
    slots = a.c.read_mem(TAG_COSTUME_TAG, 4)
    assert all(t >= 0x78 for t in slots), slots.hex()


SAVE_TAGS = 0x90172E20           # the save's tag records (0x124 bytes each), as P+'s loader reads them
NOTAP = "ＮｏＴａｐ"


def _save_names(g: Game) -> list[str]:
    raw = g.c.read_mem(SAVE_TAGS, 0x124 * 120)
    return [raw[0x124 * i:0x124 * i + 10].decode("utf-16-be").split("\0")[0] for i in range(120)]


@pytest.mark.slow
def test_opponents_tag_costume(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                               gpu_backend: str) -> None:
    """A costume on the card for a tag's name (Cobalt's card ships some) showed only on its
    player's own machine: the plugin gave the other players' slots no tag. Now every machine gives
    each player's slot their tag by its name. B plays with NoTap, which A's save does not have
    (renamed here): A lends an empty record the name for the match, B's slot loads NoTap's costume
    path (Fit<Char>$<name in hex>.pac) on A, and the record is empty again once the game is over,
    so the name never reaches A's save. B's machine gives A (no tag) none. No desync."""
    test = "waiting-room-opponent-tag"
    ua, ub = backend.create_user("opal", "OPAL"), backend.create_user("pike", "PIKE")

    def put(user_dir: Path) -> None:
        p = Path(user_dir) / "Online" / "last-tag.json"
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(json.dumps({"tag": NOTAP}), encoding="utf-8")

    a = _boot(dolphin, "wr-ota", backend, ua, gpu_backend, test, "gameplay")
    b = _boot(dolphin, "wr-otb", backend, ub, gpu_backend, test, "gameplay", before_launch=put)
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("unranked"), lambda: b.to_css("unranked"))
    for g in (a, b):
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)
    assert b.tag() == 0 and a.tag() == -1, (b.tag(), a.tag())
    # A's save without NoTap: its record (slot 0) renamed.
    a.c.write_mem(SAVE_TAGS, "ＡＡＡＡＡ".encode("utf-16-be"))
    names_before = _save_names(a)
    assert NOTAP not in names_before

    _search(a, 1)
    _search(b, 1)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    _wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)), 240, "game 1 running")
    host, join = online_set.roles([a, b])
    bslot, aslot = (0, 1) if host is b else (1, 0)
    hexname = "".join(f"{ord(c):04X}" for c in NOTAP)

    slots = a.c.read_mem(TAG_COSTUME_TAG, 4)
    assert slots[bslot] < 0x78 and all(t >= 0x78 for i, t in enumerate(slots) if i != bslot), slots.hex()
    assert _save_names(a)[slots[bslot]] == NOTAP
    path = a.c.read_mem(TAG_COSTUME_PATH, 0x80).split(b"\0")[0].decode("latin-1")
    assert "/fighter/" in path and path.endswith(f"${hexname}.pac"), path

    slots = b.c.read_mem(TAG_COSTUME_TAG, 4)
    assert slots[bslot] == 0 and slots[aslot] >= 0x78, slots.hex()
    a.shot("01-opponent-tag")

    online_set.play_set([a, b], games=1, mode="unranked")
    assert _save_names(a) == names_before, "the lent record is empty again after the game"
    assert _save_names(b)[0] == NOTAP and _save_names(b).count(NOTAP) == 1
    for g in (a, b):
        g.c.mm_cancel()


@pytest.mark.slow
@pytest.mark.pplus_only("Ranked")
def test_ranked_game_1_alt_costumes(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                    gpu_backend: str) -> None:
    """Bug report #38: Ranked's game 1 plays the alts held on its START (A Z, B R), on both
    machines, through the room, game 1's character step (whose START is game 1's, the user's,
    2026-10-19) and the strikes; B's machine starts with AltZ words left from an earlier match."""
    test = "waiting-room-ranked-alts"
    ua, ub = backend.create_user("zola", "ZOLA"), backend.create_user("remy", "REMY")
    a = _boot(dolphin, "wr-za", backend, ua, gpu_backend, test, "gameplay")
    b = _boot(dolphin, "wr-zb", backend, ub, gpu_backend, test, "gameplay")
    _both(a.to_main_menu, b.to_main_menu)
    _stale_words([1, 1, 2, 2])(b)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("ranked"), lambda: b.to_css("ranked"))
    for g in (a, b):
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)

    _search(a, 0, ("Z",))
    _room_alt(a, ALT_Z, "01-room-a-altz")
    _search(b, 0, ("R",))
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    host = a if _ranked(a)["local_port"] == 0 else b
    join = b if host is a else a
    for g, held in ((a, ("Z",)), (b, ("R",))):
        _wait_view(g, lambda v: v["game"] == 1 and v["type"] == 3 and v["my_turn"], "game 1's character step")
        _lock_in_held(g, held)
    _strike_to(host, join, 0x01)
    port_a = online_set.local(a.c)["local_port"]
    port_b = online_set.local(b.c)["local_port"]
    _check_match(a, b, {port_a: ALT_Z, port_b: ALT_R})
    for g in (a, b):
        _logs_clean(g)


# The rematch hold (mm engine rematch_hold, docs: project-rematch-hold): two players who just played
# each other pair again only once both have searched this long. 60 s on the servers; short here.
REMATCH_HOLD_SECS = 20


@pytest.fixture(scope="module")
def hold_backend(tmp_path_factory: pytest.TempPathFactory) -> Iterator[OnlineBackend]:
    rules = json.loads((ROOT / "server" / "config" / "rulesets.json").read_text(encoding="utf-8"))
    rules["unranked"]["stages"] = UNRANKED_STAGES
    path = tmp_path_factory.mktemp("rulesets-hold") / "rulesets.json"
    path.write_text(json.dumps(rules), encoding="utf-8")
    be = _make_backend(rulesets_file=path, ticket_ttl_secs=120, rematch_hold_secs=REMATCH_HOLD_SECS)
    try:
        yield be
    finally:
        be.stop()


def _unranked_again(g: Game) -> None:
    """Out of the CSS after a set (the session ends; back on WITH ANYONE's page, UNRANKED
    highlighted), Unranked again."""
    g.steps("hold B 90", "until muMenuMain 600", "wait 90")
    g.steps("tap A", "wait 400", "until scSelctCharacter 600", "wait 30")
    g.steps("stick up 30", "wait 5", "tap A 8", "wait 30")


def _rematch_held(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    test = "rematch-hold"
    ua, ub = backend.create_user("hana", "HANA"), backend.create_user("hugo", "HUGO")
    a = _boot(dolphin, "wr-ha", backend, ua, gpu_backend, test, "gameplay")
    b = _boot(dolphin, "wr-hb", backend, ub, gpu_backend, test, "gameplay")
    players = [a, b]
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("unranked"), lambda: b.to_css("unranked"))
    for g in players:
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)
    _search(a, 1)
    _search(b, 1)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    first = a.c.mm_status()["match"]["match_id"]
    online_set.play_set(players, games=1, mode="unranked")

    # Both search again: the same two are the only ones searching, and the hold keeps them apart
    # until both have searched REMATCH_HOLD_SECS, then pairs them, and the rematch plays.
    _both(lambda: _unranked_again(a), lambda: _unranked_again(b))
    for g in players:
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)
    _search(a, 1)
    _search(b, 1)
    searched = time.monotonic()

    def rematched(g: Game) -> str | None:
        st = g.c.mm_status()
        m = st.get("match") or {}
        return m.get("match_id") if st["state"] == "connection_success" and m.get("match_id") != first else None

    a.steps("wait 300")
    for g in players:
        assert rematched(g) is None, (g.inst.name, "paired again inside the hold", g.c.mm_status())
        assert _in_room(g), (g.inst.name, "not in the waiting room while held")
    second = _wait(lambda: rematched(a), REMATCH_HOLD_SECS + 40, "the rematch after the hold")
    took = time.monotonic() - searched
    assert took >= REMATCH_HOLD_SECS - 2, f"paired again after {took:.1f} s, inside the {REMATCH_HOLD_SECS} s hold"
    assert _wait(lambda: rematched(b), 20, "B in the rematch") == second
    online_set.play_set(players, games=1, mode="unranked")
    for g in players:
        _logs_clean(g)


@pytest.mark.slow
def test_rematch_hold(hold_backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """After an Unranked set the same two players search again and nobody else does: they wait in
    the training room through the rematch hold, then pair again and play."""
    _rematch_held(hold_backend, dolphin, gpu_backend)


# Crossplay (docs/design/brawl-online-core.md §10.2): EmissaryRecomp players in the waiting room,
# against a Dolphin (vs_dolphin) and against each other (vs_recomp).
@pytest.mark.slow
@crossplay.VARIANTS
def test_waiting_room_crossplay(variant: str, backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                gpu_backend: str, monkeypatch: pytest.MonkeyPatch) -> None:
    """The training room while searching, ending into Unranked's set."""
    crossplay.run(variant, "wr-b$", "wr-[ab]$", monkeypatch, backend, dolphin,
                  lambda d: test_unranked_set_from_the_waiting_room(backend, d, gpu_backend))


@pytest.mark.slow
@crossplay.VARIANTS
def test_ranked_waiting_room_crossplay(variant: str, backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                       gpu_backend: str, monkeypatch: pytest.MonkeyPatch) -> None:
    """Ranked's game 1 from the waiting room (blind pick, strikes)."""
    crossplay.run(variant, "wr-rb$", "wr-r[ab]$", monkeypatch, backend, dolphin,
                  lambda d: test_ranked_game_1_from_the_waiting_room(backend, d, gpu_backend), game_reports=False)


@pytest.mark.slow
@crossplay.VARIANTS
def test_rematch_hold_crossplay(variant: str, hold_backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                gpu_backend: str, monkeypatch: pytest.MonkeyPatch) -> None:
    """The rematch hold with a recomp: searched again after a set, held, paired, played."""
    crossplay.run(variant, "wr-hb$", "wr-h[ab]$", monkeypatch, hold_backend, dolphin,
                  lambda d: _rematch_held(hold_backend, d, gpu_backend))


@pytest.mark.mods_only
def test_a_mods_ranked_search_is_refused_by_name(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                                 gpu_backend: str) -> None:
    """Ranked is Project+'s and the mods' whose entry of mm's games table lists it (Cobalt, REX:
    docs/design/pplus-mods.md section 8). Another mod's game has P+'s menus, so its Ranked button
    is there: the search ends at once with mm's line, which names the build, shown on the CSS as
    any search error, and B clears it."""
    if "ranked" in mod_adapt.game_modes():
        pytest.skip(f"{mod_adapt.game_name()} plays Ranked")
    test = "waiting-room-mod-ranked"
    u = backend.create_user("rafa", "RAFA")
    g = _boot(dolphin, "wr-mr", backend, u, gpu_backend, test, "record")
    g.to_main_menu()
    g.to_online_page()
    g.to_css("ranked")
    n = g.finds()
    g.press_until("START", lambda: g.finds() > n, "FIND_OPPONENT")
    st = _wait(lambda: (lambda s: s if s["state"] == "error" else None)(g.c.mm_status()), 20,
               "the Ranked search refused")
    assert st["error"] == f"Ranked isn't on {mod_adapt.game_name()} yet.", st
    _wait(lambda: g.scene() == "scSelctCharacter", 30, "the CSS with the error")
    g.steps("wait 40")
    g.shot("01-ranked-refused")
    assert g.locked()
    g.press_until("B", lambda: g.c.mm_status()["state"] == "idle", "the cleanup")
    _wait(lambda: not g.locked(), 5, "the CSS to unlock")
    g.steps("wait 20")
    g.shot("02-after-clear")

