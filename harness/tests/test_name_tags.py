"""The player's name tag on the online CSSs (game-code online_menu.cpp, room_css.cpp; Dolphin
GameBridge.cpp, Online/last-tag.json), and over the fighters in the match (online_match.cpp,
match_hud.cpp; Dolphin VertexManagerBase.cpp).

Staging feedback 2026-10-11: on a room's CSS the player's own plate showed the account name, so
the tag picked there was not to be seen, and every online CSS started without a tag. Now the plate
shows the picked tag (the account name without one), the tag goes from one online CSS to the next,
and Dolphin keeps the tag of the last lock-in for the next boot.

Screenshots: run/artifacts/game-code/name-tags/<test>/<player>/.
"""

from __future__ import annotations

import contextlib
import http.server
import json
import threading
import time
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any, Callable

import pytest

from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance, find_free_port

import mod_adapt
from test_online import _wait
from test_online_game import ROOT, Game, _boot, _both, _connected_direct, online_set
from test_online_game import backend  # noqa: F401  (the backend fixture)
from test_rooms_game import CSS, create_room, lock_of, menu_state, pick, room_view

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu]

ART = ROOT / "run" / "artifacts" / "game-code" / "name-tags"
NOTAP = "ＮｏＴａｐ"   # run/template-user's save: the first tag in the CSS's list (slot 0)


def last_tag_file(g: Game) -> Path:
    return Path(g.inst.user_dir) / "Online" / "last-tag.json"


def saved_tag(g: Game) -> str | None:
    p = last_tag_file(g)
    return json.loads(p.read_text(encoding="utf-8"))["tag"] if p.exists() else None


def test_tag_shown_in_a_room_and_kept(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                      gpu_backend: str) -> None:
    """A room's CSS: no tag at first (the plate shows the account name), the tag picked shows on
    the plate, the lock-in (START: ready) has its controls and Dolphin saves its name. Out of the
    room and into Direct's CSS: the tag is still on the panel."""
    test = "room-then-direct"
    u = backend.create_user("tagroom", "TGRM")
    g = _boot(dolphin, "tags-a", backend, u, gpu_backend, test, "gameplay", artifacts=ART)
    g.to_main_menu()
    g.to_online_page()
    assert saved_tag(g) is None
    create_room(g)
    assert g.tag() == -1, g.tag()
    g.steps("wait 30")
    g.shot("03-no-tag-account-name")
    g.pick_tag(1)
    assert g.tag() == 0, g.tag()
    g.steps("wait 30")
    g.shot("04-tag-on-the-plate")
    pick(g)
    g.steps("tap START 8", "wait 40")
    _wait(lambda: lock_of(g)["ready"], 10, "ready in the room")
    _wait(lambda: saved_tag(g) == NOTAP, 10, "last-tag.json with the tag")
    g.shot("05-ready-with-the-tag")

    # Out of the room (hold B: WITH FRIENDS, Create Room highlighted), into Direct 1v1's CSS.
    g.steps("hold B 120", "until muMenuMain 600", "wait 90", "tap DRIGHT 8", "wait 30")
    g.shot("06-with-friends-direct")
    g.steps("tap A", "wait 400", f"until {CSS} 600", "wait 60")
    _wait(lambda: menu_state(g) == 3, 10, "Direct's CSS")
    assert g.tag() == 0, g.tag()
    g.shot("07-direct-css-with-the-tag")


@pytest.mark.parametrize("saved", [NOTAP, "", "GONE"])
def test_tag_from_the_last_boot(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                gpu_backend: str, saved: str) -> None:
    """A boot with last-tag.json (an earlier boot's lock-in): the first online CSS starts with that
    tag; none for "" or a tag the save no longer has."""
    letter = {NOTAP: "T", "": "N", "GONE": "G"}[saved]
    test = f"last-boot-{letter}"
    u = backend.create_user(f"tagboot{letter.lower()}", f"TGB{letter}")

    def put(user_dir: Path) -> None:
        p = Path(user_dir) / "Online" / "last-tag.json"
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(json.dumps({"tag": saved}), encoding="utf-8")

    g = _boot(dolphin, "tags-b", backend, u, gpu_backend, test, "gameplay", artifacts=ART, before_launch=put)
    g.to_main_menu()
    g.to_online_page()
    create_room(g)
    want = 0 if saved == NOTAP else -1
    assert g.tag() == want, (g.tag(), room_view(g))
    g.steps("wait 30")
    g.shot("03-room-css")


NTAP2 = "ＮＴａｐ２"   # run/template-user's save: the second tag in the CSS's list (slot 1)


def match_names(g: Game) -> list[str]:
    """The match players' names (gmGlobalModeMelee [[0x805A00E0]+8] +0x98 + 0x5C * port, +0x0C:
    5 UTF-16 characters and a 0), the name Brawl renders into the tag over the fighter."""
    mm = g.c.read_u32(g.c.read_u32(0x805A00E0) + 8)
    out = []
    for port in range(4):
        raw = g.c.read_mem(mm + 0x98 + 0x5C * port + 0x0C, 12)
        out.append(raw.decode("utf-16-be").split("\0")[0])
    return out


def test_tags_over_the_fighters(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                gpu_backend: str) -> None:
    """2026-10-23: the tags picked on the CSS show over every fighter's head. A Direct match where A
    picked NoTap and B NTap2: on both machines each port's match player has its player's tag as its
    name (Brawl's own name tag over the fighter), from the lock-ins' port values. The shots show the
    tags drawn in full on a fresh instance (no shader cache: before the plugin marked the tag render
    for Dolphin, Skip Drawing left an empty grey box). Screenshots:
    run/artifacts/game-bridge/tags-over-fighters/."""
    a, b, ua, ub = _connected_direct(backend, dolphin, gpu_backend, "tags-over-fighters", ("tagov", "tagow"),
                                     stocks=4, tags=(1, 2))
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)), 240,
                    "the match to run on both")
    want = {ua.display_name: NOTAP, ub.display_name: NTAP2}
    for g in (a, b):
        se = online_set.session(g.c)
        names = match_names(g)
        for port, pl in enumerate(se["players"]):
            assert pl["pv"]["tag_name"] == want[pl["name"]], pl
            assert names[port] == want[pl["name"]], (g.name, names, se["players"])
        assert names[len(se["players"]):] == [""] * (4 - len(se["players"])), names
    a.steps("wait 120")
    for g in (a, b):
        g.shot("01-match")
    for g in (a, b):
        g.c.mm_cancel()


class SlowTagCheck:
    """An accounts service whose answer about a name tag (POST /v1/tag-check) comes `delay` seconds
    late; everything else goes straight through to the backend's. Stands in for the backend in
    `_boot`, for one game."""

    def __init__(self, be: OnlineBackend, delay: float) -> None:
        self.mm_port, self.asked = be.mm_port, 0
        outer, target = self, be.accounts_url

        class Handler(http.server.BaseHTTPRequestHandler):
            def forward(self) -> None:
                body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
                if self.path == "/v1/tag-check":
                    outer.asked += 1
                    time.sleep(delay)
                headers = {k: v for k, v in self.headers.items() if k.lower() not in ("host", "content-length")}
                req = urllib.request.Request(target + self.path, data=body or None, method=self.command,
                                             headers=headers)
                try:
                    with urllib.request.urlopen(req, timeout=30) as r:
                        code, kind, out = r.status, r.headers.get("Content-Type"), r.read()
                except urllib.error.HTTPError as e:
                    code, kind, out = e.code, e.headers.get("Content-Type"), e.read()
                with contextlib.suppress(OSError):   # (the game may have stopped waiting)
                    self.send_response(code)
                    self.send_header("Content-Type", kind or "application/json")
                    self.send_header("Content-Length", str(len(out)))
                    self.end_headers()
                    self.wfile.write(out)

            do_GET = do_POST = do_PUT = do_DELETE = forward

            def log_message(self, *_: Any) -> None:
                pass

        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", find_free_port()), Handler)
        self.server.daemon_threads = True
        self.accounts_url = f"http://127.0.0.1:{self.server.server_address[1]}"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()


@pytest.mark.parametrize("delay", [3, 20])
def test_tag_checked_while_the_other_player_is_ready(backend: OnlineBackend,
                                                     dolphin: Callable[..., DolphinInstance],
                                                     gpu_backend: str, delay: int) -> None:
    """Bug report #1173 ("If you change your nametag and quickly confirm, you may sometimes end up
    with no tag above your head, but you will still have the expected control scheme"): a tag new to
    this run is asked about at the lock-in, and the lock-in went out without the name until the
    answer. Unranked, A searching already, B picks a tag and presses START at once, its answer 3 s
    late: the match waits for it, and both machines have B's tag. (Before: the match was set up in
    between, with B's controls and no name.) 20 s late: the match starts without waiting for that."""
    k = "S" if delay == 3 else "L"
    ua, ub = backend.create_user(f"tagra{delay}", f"TRA{k}"), backend.create_user(f"tagrb{delay}", f"TRB{k}")
    slow = SlowTagCheck(backend, delay)
    test = f"slow-check-{delay}"
    a = _boot(dolphin, "tags-slow-a", backend, ua, gpu_backend, test, "gameplay", artifacts=ART)
    b = _boot(dolphin, "tags-slow-b", slow, ub, gpu_backend, test, "gameplay", artifacts=ART)  # type: ignore[arg-type]
    try:
        _both(a.to_main_menu, b.to_main_menu)
        _both(a.to_online_page, b.to_online_page)
        _both(lambda: a.to_css("unranked"), lambda: b.to_css("unranked", 1))
        assert b.tag() == 0 and slow.asked == 0, (b.tag(), slow.asked)
        for g in (a, b):
            n = g.finds()
            g.press_until("START", lambda g=g, n=n: g.finds() > n, "FIND_OPPONENT")
            if g is a:
                time.sleep(1)
        started = time.monotonic()
        online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)), 90,
                        "the match to run on both")
        assert slow.asked == 1, slow.asked
        print(f"the match ran {time.monotonic() - started:.1f} s after B's START")
        for g in (a, b):
            pv = {pl["name"]: pl["pv"] for pl in online_set.session(g.c)["players"]}
            assert pv[ub.display_name]["tag"], (g.name, pv)   # B's controls
            if delay == 3:
                assert pv[ub.display_name]["tag_name"] == NOTAP, (g.name, pv)
                assert NOTAP in match_names(g), (g.name, match_names(g))
        b.steps("wait 120")
        b.shot("01-match")
        for g in (a, b):
            g.c.mm_cancel()
    finally:
        slow.server.shutdown()


@pytest.mark.parametrize("port", ["standard", "adapter"])
def test_tag_kept_through_an_unplug(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                    gpu_backend: str, port: str) -> None:
    """Bug report #452 ("it de-selected my tag when the game started and just put me as P1"):
    P+'s "Reset Tag when Unplugged" sets the panel's tag to none every frame its controller is
    away while the plate goes on showing it, and EmissaryRecomp hands P1 to another controller a
    few seconds into its first CSS. Launcher Play from a closed game with last-tag.json: the
    Direct CSS has the tag; P1's controller unplugged and plugged in again, the panel still has it
    and the search's lock-in carries it (the plugin before: none, "tag no").

    "adapter" (bug report #1151): a GameCube adapter's port whose controller is away goes on
    answering, with the error bit set, and the game's PADRead gives -3 (transfer error) for it, not
    -1 (no controller), and the port stays enabled. No test opens the real adapter, so PADRead
    takes a pad that does not answer for one with a bad answer here."""
    import uuid
    from datetime import datetime, timezone
    from test_rooms_game import launcher_answer, until_view
    from test_rooms_game import ppom
    u = backend.create_user("tagplug", "TGPL")
    rid = str(uuid.uuid4())

    def put(user_dir: Path) -> None:
        on = Path(user_dir) / "Online"
        on.mkdir(parents=True, exist_ok=True)
        (on / "last-tag.json").write_text(json.dumps({"tag": NOTAP}), encoding="utf-8")
        created = datetime.now(timezone.utc).isoformat(timespec="milliseconds").replace("+00:00", "Z")
        (on / "join-room.json").write_text(json.dumps(
            {"version": 1, "id": rid, "kind": "direct", "connectCode": "ABCD#123", "createdAt": created}))

    g = _boot(dolphin, "tags-plug", backend, u, gpu_backend, "unplug", "gameplay", artifacts=ART,
              before_launch=put)
    g.pad = 0
    g.c.pad_set(0)
    assert launcher_answer(g, rid, timeout=120)["result"] == "accepted"
    g.c.wait_state("running", timeout=120)
    _wait(lambda: g.scene() == CSS, 120, "the CSS")
    until_view(g, lambda v: v["screen"] == ppom.SCREENS["online-css"], "on the online CSS", timeout=60)
    g.steps("wait 60")
    assert g.tag() == 0, g.tag()
    if port == "adapter":
        assert g.c.read_u32(0x802160CC) == 0x7EA3AB78   # the no response path's mr r3, r21
        g.c.write_mem(0x802160CC, bytes.fromhex("480000E0"))   # b 0x802161AC: a bad answer's path
    g.c.pad_clear(0)   # the harness's pad reads as unplugged until set
    g.steps("wait 30")
    pads = g.c.read_u32(0x805A0040)   # gfPadSystem: P1's sys pad's error
    assert g.c.read_u8(pads + 0x244 + 0x38) == (0xFD if port == "adapter" else 0xFF)
    assert g.tag() == -1, g.tag()   # P+'s code, while it is away
    g.c.pad_set(0)
    g.steps("wait 60")
    g.shot(f"01-plugged-in-again-{port}")
    assert g.tag() == 0, g.tag()
    pick(g)
    n = g.finds()
    g.press_until("START", lambda: g.finds() > n, "FIND_OPPONENT")
    _wait(lambda: g.lock_in()["ready"], 5, "the lock-in")
    log = (Path(g.inst.user_dir) / "Logs" / "dolphin.log").read_text(encoding="utf-8", errors="replace")
    locks = [line for line in log.splitlines() if "local lock-in ready" in line]
    assert locks and "tag yes" in locks[-1], locks
    g.c.mm_cancel()


def test_tag_list_follows_the_controller_used(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                              gpu_backend: str) -> None:
    """Bug report #665 (VERA#19 on EmissaryRecomp: in a room the tag list would not scroll until
    they unplugged their controller and plugged it in again, while the hand moved fine; their
    GameCube controller was P3, P1 an XInput pad). The hand follows the controller used
    (online_menu.cpp followUsedPad, bug report #462), but the tag list takes its moves and its A
    from the panel's key repeat (muSelCharPlayerArea+4), which kept the CSS's first pad. A room
    made with port 1; port 2's stick takes the hand to the pencil and its A opens the list; its
    D-pad Down and A pick the save's first tag (the plugin before: the list stayed on PLAYER 1,
    port 1's Down moved it)."""
    import struct
    from ppharness.client import PadInput
    u = backend.create_user("taglist", "TGLS")
    g = _boot(dolphin, "tags-list", backend, u, gpu_backend, "list-pad", "gameplay", artifacts=ART)
    r = g.c.read_u32

    def area() -> int:
        return r(r(r(r(0x805A0060) + 4) + 0x400) + 0x44)

    def hand_at() -> tuple[float, float]:
        h = r(area() + 0x1A8)
        return tuple(struct.unpack(">f", struct.pack(">I", r(h + o)))[0] for o in (0x90, 0x94))  # type: ignore[return-value]

    g.to_main_menu()
    g.to_online_page()
    create_room(g)
    assert r(area() + 0x1DC) == 0, "the room's CSS is port 1's"
    # Port 2's stick: a tilt past the plugin's STICK_SIDE gives it the hand, then small ones take
    # the hand onto the pencil left of the plate (P+'s card: x -34..-27.75, y -17.75..-21;
    # room_css.cpp; Brawl's own card has it right of the plate, layout.cardPlates: x -18.3 on).
    plates = mod_adapt.layout().get("cardPlates")
    left, right = (plates[0] + plates[2], plates[0] + plates[2] + 2) if plates else (-33, -29)
    g.c.pad_set(1)   # (the harness's pad reads as unplugged until set)
    g.steps("wait 30")
    g.c.pad_script(1, [PadInput(main=(48, 128), hold=1), PadInput(hold=2)])
    g.steps("wait 5")
    for _ in range(80):
        x, y = hand_at()
        if left < x < right and -20.5 < y < -18.5:
            break
        dx = -30 if x > right - 0.5 else (30 if x < left + 0.5 else 0)
        dy = 30 if y < -20 else (-30 if y > -19 else 0)
        g.c.pad_script(1, [PadInput(main=(128 + dx, 128 + dy), hold=2), PadInput(hold=2)])
        g.steps("wait 5")
    else:
        raise AssertionError(f"the hand did not reach the pencil: {hand_at()}")
    assert r(area() + 0x1DC) == 1, "port 2's stick took the hand"
    g.pad = 1
    g.steps("tap A 8", "wait 40")
    assert r(r(area() + 0x1A8) + 0xA4) == 7, "port 2's A opened the tag list"
    g.shot("01-list-open")
    g.steps("tap DDOWN 8", "wait 20")
    g.shot("02-port-2-down")
    g.steps("tap A 8", "wait 40")
    g.shot("03-port-2-picked")
    assert g.tag() == 0, g.tag()   # NoTap, under PLAYER 1
