"""Players who have the same skin on see it on each other (docs/design/skins-library.md §8.1). No file
goes from one machine to the other: a lock-in carries what the skin is known by, and each machine shows
its own copy, in whichever CSS slot (or costume's place) it has it.

- test_unranked: both players in the skin. `extra`: in another slot on each machine; `replaced`: on B in
  the place of a costume; `different`: each has another skin in the same slot, and sees none on the other;
  `one_side`: only B has it, in the place of both players' costumes, which are two others on A. Two who look the
  same are told apart by the colour clash's shade, on the machine where they do.
- test_room: the skin's portrait on the other player's panel, before and after they ready.
- test_ranked_stage_select: its portrait on both players' cards.
- test_twos: on the panels before the game and in it, on the two machines that have it and not on the others.
- test_room_teams: TEAMS in the teams' costumes and in rainbow letters (bug report #1081): the skin and its pictures on its
  player, the stock ones on the player's partner, in two games.
- test_room_watcher: a member who sits out sees both players in it.

The launcher's part is done by hand (Skin, set_up): a costume of the card's as the skin's file, and
Online/skins.json. Screenshots under run/artifacts/game-bridge/skins-shared/<test>/.
"""

from __future__ import annotations

import contextlib
import json
import sys
from pathlib import Path
from typing import Any, Callable

import pytest

from ppharness import brawl as B
from ppharness import flows as F
from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance

sys.path.insert(0, str(Path(__file__).resolve().parent))
from test_online import _wait  # noqa: E402
from test_online_game import ARTIFACTS, ROOT, Game, _boot, _both, _peer_shown, backend  # noqa: E402,F401
from test_room_watch import watch_backend  # noqa: E402,F401
from test_skin_online import FOX_KIND, SKIN_SOURCE, pick_slot  # noqa: E402
from test_waiting_room import TAG_COSTUME_PATH, TAG_COSTUME_TAG, _search  # noqa: E402

sys.path.insert(0, str(ROOT / "harness" / "tools"))
import online_set  # noqa: E402
import patch_sd  # noqa: E402
import ppom  # noqa: E402

sys.path.insert(0, str(Path(patch_sd.__file__).resolve().parent))
import fat32  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu, pytest.mark.slow, pytest.mark.pplus_only("Skins")]

ART = ARTIFACTS / "skins-shared"
CSS = "scSelctCharacter"
BASE = 1                                 # the stock slot the extra ones stand for
A_SLOT, B_SLOT = 3, 4                    # the skin's CSS slot on each machine
PLAIN = 2                                # another stock costume
REPLACED, MARKER = 6, 0x80               # the costume it takes the place of, and its marker's slot
SKIN, OTHER = "0a1b2c3d4e5f", "ffeeddccbbaa"


def own(slot: int, ids: str = SKIN) -> dict[str, Any]:
    return {"own": [{"kind": FOX_KIND, "slot": slot, "baseSlot": BASE, "online": True, "ids": ids}]}


def replaced(ids: str = SKIN, *more: int) -> dict[str, Any]:
    return {"own": [], "replaced": [{"kind": FOX_KIND, "slot": MARKER, "costumes": [REPLACED, *more], "ids": ids}]}


def set_up(skins: dict[str, Any] | None) -> Callable[[Path], None] | None:
    """The launcher's part before Play starts Dolphin: each skin's file on the card under its marker name, and
    Online/skins.json."""
    if skins is None:
        return None
    with open(patch_sd.TEMPLATE_SD, "rb") as f:
        pac = fat32.Fat32(f).read_file(SKIN_SOURCE)

    def put(user_dir: Path) -> None:
        for s in skins["own"] + skins.get("replaced", []):
            path = f"/Project+/pf/fighter/fox/FitFox${ppom.own_skin_hex(s['slot'])}.pac"
            patch_sd.patch_image(Path(user_dir) / "Wii" / "sd.raw", [(pac, path)])
        p = Path(user_dir) / "Online" / "skins.json"
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(json.dumps({"version": 1, **skins}), encoding="utf-8")

    return put


def skins_of(g: Game) -> dict[str, Any]:
    s = ppom.read_skins(g.c, ppom.find_block(g.c))
    assert s is not None
    return s


def marked(g: Game) -> list[bool]:
    """The ports whose fighter the game loaded from a marker's file (P+'s tag costume) this match."""
    return [t < 0x78 for t in g.c.read_mem(TAG_COSTUME_TAG, 4)]


def fox_panels(g: Game) -> list[int]:
    """The costumes of the other players' panels that show Fox."""
    out = []
    for k in range(1, 4):
        area = B.read_css_area(g.c.read_mem, k)
        if area and g.c.read_u32(area.area + 0x1B8) == B.CSS_ID["fox"]:
            out.append(g.c.read_u32(area.area + 0x1BC))
    return out


def fox_in(g: Game, slot: int) -> None:
    B.css_pick_character(g.c, 0, B.CSS_ID["fox"])
    pick_slot(g, slot)


def short_rules(*gs: Game) -> None:
    for g in gs:
        B.write_rules(g.c, stocks=1, minutes=1, items_off=True)
        ppom.allow_test_rules(g.c)


def running(gs: list[Game]) -> None:
    _wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" and online_set.gstatus(g.c)["current_frame"] > 300
                      for g in gs), 240, "the fight on all")


@pytest.mark.parametrize("case", ["extra", "replaced", "different", "one_side"])
def test_unranked(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str, case: str) -> None:
    test = f"skins-shared/unranked-{case}"
    on_b, b_slot = {"extra": (own(B_SLOT), B_SLOT), "replaced": (replaced(), REPLACED),
                    "different": (own(A_SLOT, OTHER), A_SLOT), "one_side": (replaced(SKIN, PLAIN), REPLACED)}[case]
    on_a, a_slot = (None, PLAIN) if case == "one_side" else (own(A_SLOT), A_SLOT)
    ua, ub = backend.create_user("ssha", "SSHA"), backend.create_user("sshb", "SSHB")
    a = _boot(dolphin, "ssh-a", backend, ua, gpu_backend, test, "gameplay", before_launch=set_up(on_a))
    b = _boot(dolphin, "ssh-b", backend, ub, gpu_backend, test, "gameplay", before_launch=set_up(on_b))
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("unranked"), lambda: b.to_css("unranked"))
    short_rules(a, b)
    fox_in(a, a_slot)
    fox_in(b, b_slot)
    _search(a, 1)
    _search(b, 1)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    for game in (1, 2):
        if game == 2:
            online_set.lock_in_next([a, b], 2, "unranked", print, {}, False, None, None)
        running([a, b])
        host, _ = online_set.roles([a, b])
        aport, bport = (0, 1) if host is a else (1, 0)
        sa, sb = skins_of(a), skins_of(b)
        print(case, "game", game, "A", sa["ports"], marked(a), "B", sb["ports"], marked(b))
        for g in (a, b):
            g.shot(f"g{game}-match")
        # The later port is the lighter one wherever the two look the same (play_game checks the fighters' colours).
        clash = {"extra": (3, 3), "replaced": (3, 3), "different": (3, 3), "one_side": (0, 3)}[case]
        assert tuple(B.read_shades(g.c.read_mem)["init"][1] for g in (a, b)) == clash, (sa["looks"], sb["looks"])
        if case == "one_side":
            assert sa["looks"] == [0] * 4 and sb["looks"] == [MARKER, MARKER, 0, 0], (sa, sb)
        elif case == "different":
            assert sa["ports"][bport] == sb["ports"][aport] == 0, (sa, sb)
            assert not marked(a)[bport] and not marked(b)[aport]
            assert marked(a)[aport] and marked(b)[bport]
        else:
            # Each sees the other's skin from its own copy.
            assert sa["ports"][bport] == A_SLOT and marked(a)[:2] == [True, True], (sa, marked(a))
            assert sb["ports"][aport] == (B_SLOT if case == "extra" else MARKER) and marked(b)[aport], (sb, marked(b))
            assert marked(b)[bport] == (case == "extra")   # (in a costume's place: the costume itself is the skin)
        rep = online_set.play_game([a, b], game)
        assert rep["checksums"]["mismatches"] == 0 and rep["checksums"]["compared"] > 300, rep["checksums"]
        online_set.back_on_css([a, b], game, {})
    for g in (a, b):
        g.c.mm_cancel()


def _room_of_two(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str,
                 test: str) -> tuple[Game, Game]:
    from test_rooms_game import create_room, to_join_room, type_room_code, until_view
    ua, ub = backend.create_user("srma", "SRMA"), backend.create_user("srmb", "SRMB")
    a = _boot(dolphin, "srm-a", backend, ua, gpu_backend, test, "gameplay", before_launch=set_up(own(A_SLOT)))
    b = _boot(dolphin, "srm-b", backend, ub, gpu_backend, test, "gameplay", before_launch=set_up(own(B_SLOT)))
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    code = create_room(a)
    to_join_room(b)
    short_rules(a, b)
    fox_in(b, B_SLOT)
    type_room_code(b, code)
    until_view(b, lambda v: v["flags"] & ppom.RF_IN, "B in the room")
    until_view(a, lambda v: v["slots"][1]["bits"] & ppom.SLOT_TAKEN, "A sees B")
    return a, b


def test_room(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    from test_rooms_game import room_view
    a, b = _room_of_two(backend, dolphin, gpu_backend, "skins-shared/room")
    # The coin on the skin, before anyone readies: the other's panel shows it already.
    fox_in(a, A_SLOT)
    _wait(lambda: fox_panels(b) == [B_SLOT] and fox_panels(a) == [A_SLOT], 20, "the skin on both panels")
    for g in (a, b):
        g.steps("wait 60")
        g.shot("01-placed")
    # Another costume, and the skin again.
    pick_slot(a, 2)
    _wait(lambda: fox_panels(b) == [2], 20, "A's costume on B's panel")
    pick_slot(a, A_SLOT)
    _wait(lambda: fox_panels(b) == [B_SLOT], 20, "the skin on B's panel again")
    game = room_view(a)["game"]
    a.steps("tap START 8", "wait 40")
    _wait(lambda: room_view(b)["slots"][0]["bits"] & ppom.SLOT_READY, 20, "B sees A ready")
    b.steps("wait 60")
    assert fox_panels(b) == [B_SLOT], fox_panels(b)
    b.shot("02-a-ready")
    b.steps("tap START 8", "wait 10")
    running([a, b])
    for g in (a, b):
        g.shot("03-match")
        assert marked(g)[:2] == [True, True], (g.name, marked(g), skins_of(g))
    rep = online_set.play_game([a, b], game)
    assert rep["checksums"]["mismatches"] == 0, rep["checksums"]


def test_ranked_stage_select(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    from test_online_ranked import SSS, _both_on, _paired, _search_ranked, _to_ranked_css
    from test_ranked_sss_portraits import _both_shown
    test = "skins-shared/ranked"
    ua, ub = backend.create_user("srka", "SRKA"), backend.create_user("srkb", "SRKB")
    a = _boot(dolphin, "srk-a", backend, ua, gpu_backend, test, "gameplay", before_launch=set_up(own(A_SLOT)))
    b = _boot(dolphin, "srk-b", backend, ub, gpu_backend, test, "gameplay", before_launch=set_up(own(B_SLOT)))
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("ranked"), lambda: b.to_css("ranked"))
    fox_in(a, A_SLOT)
    fox_in(b, B_SLOT)
    _to_ranked_css(a, b)
    _search_ranked(a)
    _search_ranked(b)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    _paired(a, b)
    _both_on([a, b], SSS, "game 1: both on the stage select")
    fa, fb = _both_shown(a, 0), _both_shown(b, 0)
    for g in (a, b):
        g.shot("g1-sss")
    # Both cards are the skin's, each machine's own slot for it (textures are numbered from 1).
    assert [(t - 1) % 10 for t in fa["texNo"]] == [A_SLOT, A_SLOT], fa
    assert [(t - 1) % 10 for t in fb["texNo"]] == [B_SLOT, B_SLOT], fb
    online_set.wait(lambda: online_set.scene(a.c) == "scMelee", 300, "game 1")
    running([a, b])
    for g in (a, b):
        g.shot("g1-match")
        assert marked(g)[:2] == [True, True], (g.name, marked(g), skins_of(g))
    rep = online_set.play_game([a, b], 1)
    assert rep["checksums"]["mismatches"] == 0, rep["checksums"]


def test_twos(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    from test_twos import _lobby, _play, _ready, _search as _search_twos, _to_party_css
    test = "skins-shared/twos"
    users = [backend.create_user(f"stw{x}", f"STW{x.upper()}") for x in "abcd"]
    skins = [own(A_SLOT), own(B_SLOT), None, None]
    gs = [_boot(dolphin, f"stw-{x}", backend, u, gpu_backend, test, "gameplay", before_launch=set_up(s))
          for x, u, s in zip("abcd", users, skins)]
    online_set.both(*[g.to_main_menu for g in gs])
    online_set.both(*[g.to_online_page for g in gs])
    for k, g in enumerate(gs):
        _to_party_css(g)
        if k < 2:
            fox_in(g, (A_SLOT, B_SLOT)[k])
        else:
            B.css_pick_character(g.c, 0, B.CSS_ID["mario"])
            B.step(g.c, 10)
    for g in gs:
        _search_twos(g)
    _lobby(gs, 1)
    want = [[A_SLOT], [B_SLOT], [BASE, BASE], [BASE, BASE]]
    _wait(lambda: [fox_panels(g) for g in gs] == want, 20, "the panels before game 1")
    for g in gs:
        g.shot("g1-panels")
    for g in gs:
        _ready(g, 1)
    running(gs)
    ports = [online_set.local(g.c)["local_port"] for g in gs]
    for k, g in enumerate(gs):
        g.shot("g1-match-skins")
        assert [i for i, m in enumerate(marked(g)) if m] == (sorted(ports[:2]) if k < 2 else []), (g.name, marked(g), ports)
    _play(gs, 1)


@pytest.mark.parametrize("kind", ["colors", "rainbow"])
def test_room_teams(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str, kind: str) -> None:
    """Bug report #1081 (doubles, TEAMS in the teams' costumes): "it'll show the ui for it. And for some reason it'll show
    it for me and my partner [...] But it was just a default skin". A (red, in the skin) and C (red) against B (blue),
    who has the skin on too: A and B see A in it with its pictures, everyone else in their own."""
    from test_rooms_game import (PANEL_X, create_room, css_area, hand_to, pick, room_view, to_join_room, type_room_code,
                                 until_view)
    from test_skin_online import _pictures_bytes, own_skin_setup, skin_pics
    test = f"skins-shared/teams-{kind}"
    slot, base = 6, 2                    # both of the red team's colour
    with open(patch_sd.TEMPLATE_SD, "rb") as f:
        pac = fat32.Fat32(f).read_file("/Project+/pf/fighter/fox/FitFox08.pac")
    with_ids = own_skin_setup(pac, FOX_KIND, "fox", "Fox", slot, base, _pictures_bytes())

    def on(user_dir: Path) -> None:
        with_ids(user_dir)
        p = Path(user_dir) / "Online" / "skins.json"
        doc = json.loads(p.read_text(encoding="utf-8"))
        doc["own"][0]["ids"] = SKIN
        p.write_text(json.dumps(doc), encoding="utf-8")

    n = kind[0]
    a, b, c = gs = [_boot(dolphin, f"st{n}-{x}", backend, backend.create_user(f"st{n}{x}", f"ST{n}{x}".upper()), gpu_backend,
                          test, "gameplay", before_launch=s) for x, s in zip("abc", [on, on, None])]
    online_set.both(*[g.to_main_menu for g in gs])
    online_set.both(*[g.to_online_page for g in gs])
    short_rules(*gs)
    code = create_room(a)
    pick(a)
    hand_to(a, PANEL_X[2], -10.0)
    a.steps("tap A 8", "wait 30")
    until_view(a, lambda v: v["slots"][2]["bits"] & ppom.SLOT_OPEN, "slot 3 open")
    hand_to(a, -23.0, 10.5)              # back on Fox
    for _ in range(1 if kind == "colors" else 2):
        a.steps("tap R 8", "wait 30")
    both = ppom.RF_TEAMS | ppom.RF_TEAM_COLORS
    until_view(a, lambda v: v["flags"] & both == (both if kind == "colors" else ppom.RF_TEAMS), "TEAMS")
    online_set.both(lambda: to_join_room(b), lambda: to_join_room(c))
    pick(b, right=1)
    pick(c, right=4)
    for g in (b, c):
        type_room_code(g, code)
        until_view(g, lambda v: v["flags"] & ppom.RF_IN, "in the room")
    until_view(a, lambda v: all(s["bits"] & ppom.SLOT_TAKEN for s in v["slots"][:3]), "three players")
    hand_to(c, PANEL_X[2], -10.0)
    c.steps("tap A 8", "wait 20")
    until_view(a, lambda v: [s["team"] for s in v["slots"][:3]] == [0, 1, 0], "red, blue, red")

    def costume() -> int:
        return a.c.read_u32(css_area(a) + 0x1BC)

    for _ in range(12):                  # (in the teams' costumes X goes through the red ones)
        if costume() == slot:
            break
        a.steps("tap X 8", "wait 20")
    assert costume() == slot, costume()

    first = room_view(a)["game"]
    for game in (first, first + 1):
        for g in gs:
            g.steps("tap START 8", "wait 10")
        if game > first:                 # (the loser's pick: START is a random stage)
            _wait(lambda: b.scene() == "scSelStage", 60, "B on the stage select")
            b.steps("wait 60", "tap START 8")
        running(gs)
        for g in gs:
            g.shot(f"g{game}-match")
        for g in (a, b):
            pics = skin_pics(g)
            print(kind, game, g.name, "marked", marked(g), "ports", skins_of(g)["ports"], pics)
            assert marked(g) == [True, False, False, False], (g.name, marked(g))
            assert pics["state"] == [2, 0, 0, 0] and pics["portraits"] == game - first + 1, (g.name, pics)
            # The fighter's file, not only its pictures: the last one P+'s tag loader made is the marker's.
            path = g.c.read_mem(TAG_COSTUME_PATH, 0x80).split(b"\0")[0].decode("latin-1")
            assert path.endswith(f"/fox/FitFox${ppom.own_skin_hex(slot)}.pac"), (g.name, path)
        assert marked(c) == [False] * 4 and skin_pics(c)["portraits"] == 0, (marked(c), skin_pics(c))
        with contextlib.suppress(Exception):    # (B walks off; the game may end first)
            F.fight([F.Seat(b.c, 1, 0, "blue")], 60 * 60, mode="selfdestruct", seed=f"teams{game}",
                    stop=lambda: online_set.gstatus(b.c)["phase"] != "running")
        _wait(lambda: all(online_set.gstatus(g.c)["phase"] != "running" for g in gs), 240, "the game to end")
        limit = min(online_set.gstatus(g.c)["current_frame"] for g in gs) - online_set.CONFIRM_MARGIN
        rows = [{r[0]: r[1] for r in g.c.call("gprb_checksums", since=0)["rows"] if r[0] <= limit} for g in gs]
        common = set(rows[0]) & set(rows[1]) & set(rows[2])
        bad = [f for f in sorted(common) if not rows[0][f] == rows[1][f] == rows[2][f]]
        assert common and not bad, (len(common), bad[:5])
        if game == first:
            _wait(lambda: all(g.scene() == CSS for g in gs), 180, "all back on the room's CSS")
            until_view(a, lambda v: v["status"] == 0 and v["game"] == first + 1, "the room waiting", timeout=60)
            for g in gs:
                g.steps("wait 60")


def test_room_watcher(dolphin: Callable[..., DolphinInstance], gpu_backend: str,
                      watch_backend: OnlineBackend) -> None:
    """C, who sits out, has the skin on too: A plays in it, B in a stock costume; C's view of the game shows A
    in C's own copy."""
    from test_room_watch import MATCH, _join, _open_slot, _plate, _play, _watch
    from test_rooms_game import create_room, to_join_room, until_view
    test = "skins-shared/watcher"
    skins = [own(A_SLOT), None, own(B_SLOT)]
    a, b, c = gs = [_boot(dolphin, f"sww-{x}", watch_backend, watch_backend.create_user(f"sww{x}", f"SWW{x.upper()}"),
                          gpu_backend, test, "gameplay", before_launch=set_up(s)) for x, s in zip("abc", skins)]
    online_set.both(*[g.to_main_menu for g in gs])
    online_set.both(*[g.to_online_page for g in gs])
    short_rules(*gs)
    code = create_room(a)
    fox_in(a, A_SLOT)
    _open_slot(a, 2)
    for k, g in ((1, b), (2, c)):
        to_join_room(g)
        fox_in(g, 0)
        _join(g, code, k)
    until_view(a, lambda v: all(v["slots"][p]["bits"] & ppom.SLOT_TAKEN for p in range(3)), "all players")
    _plate(c, 2)
    until_view(a, lambda v: v["slots"][2]["bits"] & ppom.SLOT_SITTING_OUT, "C sitting out")
    for g in (a, b):
        g.steps("tap START 8", "wait 10")
    reports: dict[str, Any] = {}
    t = _play([a, b], 1, reports)
    _wait(lambda: _watch(c)["armed"] and c.scene() == MATCH, 120, "C watching game 1")
    _wait(lambda: c.c.call("replay_status").get("shown", -1) >= 120, 60, "C's view of game 1 running")
    c.shot("c-watches")
    assert marked(c)[:2] == [True, False] and skins_of(c)["ports"][:2] == [B_SLOT, 0], (marked(c), skins_of(c))
    t.join(900)
    assert reports[1]["checksums"]["mismatches"] == 0, reports
    _wait(lambda: _watch(c)["finished"] >= 1, 180, "C's watch of game 1 to end")
    assert _watch(c)["results"][0]["desync_frame"] == -1, _watch(c)
