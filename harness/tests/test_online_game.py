"""The game's own online menus driving Dolphin's online client, end to end.

Each instance boots P+ with our plugin (``game-code/PPOnline/PPOnline.rel``) on its own copy of
the SD card, logs in from its own ``user.json`` and is driven with controller input only:
main menu -> PLAY ONLINE -> WITH FRIENDS (Direct) -> a character -> START on the character select
-> the connect code typed on Brawl's keypad -> START. The plugin posts PPOM mailbox requests; Dolphin's GameBridge
(``Source/Core/Core/Online/GameBridge.cpp``) services them at the frame boundary and drives the
matchmaking client against our ``mm`` server. Nothing plays Dolphin's part from the outside.

Checked through the mailbox in game memory (what the game was told), Dolphin's ``mm_status`` and
``game_bridge_status``, the mm server's log, and screenshots of the CSS header under
``run/artifacts/game-bridge/<test>/``.

Needs the real Dolphin build, a working video backend for screenshots, the built plugin
(``game-code/build.sh``) and the server binaries plus Postgres (``ppharness/backend.py``).
"""

from __future__ import annotations

import calendar
import concurrent.futures
import json
import os
import re
import shutil
import socket
import struct
import sys
import time
from pathlib import Path
from typing import Any, Callable

import pytest

from ppharness import paths as ppharness_paths
from ppharness import paths
from ppharness.backend import OnlineBackend, OnlineUser
from ppharness.client import HarnessClient, PadInput
from ppharness.instance import DolphinInstance, InstanceConfig
from ppharness.netsim import LinkProfile, NetProfile, NetSim, Spike
from ppharness import crossplay
from ppharness.recomp import wants_recomp

from test_online import _logged_in, _make_backend, _wait

ROOT = paths.workspace_root()
sys.path.insert(0, str(ROOT / "tools" / "gamecode"))
sys.path.insert(0, str(ROOT / "tools" / "sdcard"))
sys.path.insert(0, str(ROOT / "harness" / "tools"))

import drive  # noqa: E402
import mod_adapt  # noqa: E402
import online_set  # noqa: E402
import patch_sd  # noqa: E402
import ppom  # noqa: E402
from ppharness import brawl as B  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu]

# The plugin put on each instance's SD card. PPHARNESS_PLUGIN picks another build (e.g. one frozen
# at the game-code commit the Dolphin under test speaks PPOM with).
PLUGIN = ppharness_paths.plugin_path()
ARTIFACTS = ROOT / "run" / "artifacts" / "game-bridge"
GAME_CODE_ARTIFACTS = ROOT / "run" / "artifacts" / "game-code"

# PPOM layout (game-code/PPOnline/include/ppom.h)
MB_RESP = 0x210
CMD_GET_MATCH_STATE = 0xB3
CMD_FETCH_CODE_SUGGESTION = 0xBE
# DEBUG scratch words the plugin keeps for tests (tools/gamecode/ppom.py read_debug)
SCR_SUGGEST_REQUESTS, SCR_CSS_LOCK, SCR_SUGGESTION = 0, 1, 2
SCR_BOOT = 14   # the boot redirect (boot_menu.cpp): 1 redirected, 2/4 title skipped, 8 ONLINE page
WIFI_INTERFACE_TASK = 0x805A02A4   # g_muWifiInterfaceTask: the Wi-Fi CSS needs it

# The CSS's player area (BrawlHeaders mu_selchar_player_area.h / mu_selchar_hand.h)
AREA_HAND, AREA_CHAR, AREA_COSTUME = 0x1A8, 0x1B8, 0x1BC
HAND_COIN, HAND_MODE = 0xA0, 0xA4


@pytest.fixture(scope="module")
def backend() -> Any:
    be = _make_backend()
    try:
        yield be
    finally:
        be.stop()


def _u16text(b: bytes) -> str:
    out = []
    for i in range(0, len(b), 2):
        c = struct.unpack_from(">H", b, i)[0]
        if c == 0:
            break
        out.append(chr(c))
    return "".join(out)


# --------------------------------------------------------------------------- one game instance


class Game:
    """One booted P+ with the plugin, its harness client and its view of the mailbox."""

    def __init__(self, inst: DolphinInstance, user: OnlineUser, out: Path):
        self.inst = inst
        self.user = user
        self.out = out
        self.c: HarnessClient = inst.client
        self.name = user.display_name
        self.pad = 0   # the controller port the steps press on
        # Buttons held down before and with START on the CSS (open_keypad), e.g. ("Z",): P+'s
        # "hold Z for AltZ" (test_online_alt_costumes.py).
        self.start_with: tuple[str, ...] = ()

    # -- mailbox in game memory
    def bridge(self) -> dict[str, Any]:
        return self.c.game_bridge_status()

    def mailbox(self) -> int:
        st = self.bridge()
        assert st["found"], st
        return int(st["mailbox"])

    def response(self) -> dict[str, Any]:
        """The last response Dolphin wrote into the game's mailbox, decoded."""
        mb = self.mailbox()
        raw = self.c.read_mem(mb, MB_RESP + 0x200)
        resp_count, resp_seen = struct.unpack_from(">II", raw, 0x8)
        seq, cmd, status = struct.unpack_from(">IBB", raw, MB_RESP)
        p = raw[MB_RESP + 8:]
        r: dict[str, Any] = {"seq": seq, "cmd": cmd, "status": status,
                             "resp_count": resp_count, "resp_seen": resp_seen}
        if cmd == CMD_GET_MATCH_STATE:
            r.update(mm_state=p[0], role=p[1], session_phase=p[2],
                     peer_name=_u16text(p[4:0x24]), peer_code=_u16text(p[0x24:0x36]),
                     error=_u16text(p[0x38:0x38 + 240]))
        elif cmd == CMD_FETCH_CODE_SUGGESTION:
            r.update(found=bool(p[0]), index=struct.unpack_from(">I", p, 4)[0],
                     code=_u16text(p[8:8 + 18]))
        return r

    def css(self) -> dict[str, int]:
        """The local player's coin and character on the CSS (muSelCharPlayerArea, port 0)."""
        u = self.c.read_u32
        task = u(u(u(0x805A0060) + 4) + 0x400)
        area = u(task + 0x44)
        hand = u(area + AREA_HAND)
        return {"char": u(area + AREA_CHAR), "costume": u(area + AREA_COSTUME),
                "hand_coin": u(hand + HAND_COIN), "hand_mode": u(hand + HAND_MODE)}

    def locked(self) -> bool:
        return bool(self.debug_scratch()[SCR_CSS_LOCK] & 1)

    def suggestions(self) -> int:
        return int(self.bridge()["by_cmd"].get("FETCH_CODE_SUGGESTION", 0))

    def mark(self) -> int:
        return self.inst.log.mark()

    def suggestion_logged(self, inp: str, scroll: int, code: str | None, index: int,
                          since: int = 0, timeout: float = 10) -> None:
        """Dolphin answered a FETCH_CODE_SUGGESTION for `inp` with `code` (None: no suggestion)."""
        ans = (f"suggestion '{re.escape(code)}' index={index}" if code
               else f"no suggestion index={index}")
        self.inst.wait_for_log(r"GameBridge: request \d+ FETCH_CODE_SUGGESTION mode=2 scroll="
                               + str(scroll) + " input='" + re.escape(inp) + r"' index=\d+ -> "
                               + ans, timeout=timeout, since=since)

    def recent_codes(self, **kw: Any) -> dict[str, Any]:
        return self.c.call("online_recent_codes", mode="direct", **kw)

    def lock_in(self) -> dict[str, int]:
        """LOCAL's lock-in as the game wrote it (ppom.h Local: lockIn at +0x28, lockPad at +0x35,
        the controller port whose START locked in)."""
        block = int(self.bridge()["block"])
        local = block + struct.unpack(">H", self.c.read_mem(block + 0x10, 2))[0]
        raw = self.c.read_mem(local + 0x28, 0x10)
        seq, ready = struct.unpack_from(">IB", raw, 0)
        return {"seq": seq, "ready": ready, "char_kind": raw[6], "pad": raw[0x0D]}

    def debug_scratch(self) -> list[int]:
        st = self.bridge()
        block = int(st["block"])
        debug_off = struct.unpack(">H", self.c.read_mem(block + 0x14, 2))[0]
        return list(struct.unpack(">16I", self.c.read_mem(block + debug_off + 0x18, 64)))

    # -- driving
    def steps(self, *steps: str) -> None:
        drive.run(self.c, list(steps), port=self.pad, out=str(self.out))

    def shot(self, name: str) -> Path:
        p = self.out / f"{name}.png"
        p.parent.mkdir(parents=True, exist_ok=True)
        self.c.screenshot(str(p.resolve()))
        return p

    def press_until(self, button: str, done: Callable[[], Any], what: str,
                    tries: int = 4, timeout: float = 3.0) -> Any:
        """Press `button` (held 8 frames) until `done()` is true. The plugin sees buttons as held
        state once per game frame (gfPadSystem::updateSystem), while the harness counts pad reads;
        when the game drops frames under load, a short press can fall between two of its frames
        (Brawl's own menus latch presses, so they never miss one)."""
        for _ in range(tries):
            self.steps(f"tap {button} 8")
            try:
                return _wait(done, timeout, what)
            except AssertionError:
                continue
        raise AssertionError(f"{button} x{tries}: still waiting for {what}")

    def finds(self) -> int:
        return int(self.bridge()["by_cmd"].get("FIND_OPPONENT", 0))

    def scene(self) -> str:
        return drive.scene(self.c).name

    def to_main_menu(self) -> None:
        """The boot: with the plugin, P+ boots to the main menu's ONLINE page (WITH FRIENDS
        highlighted), not to its Versus character select (game-code boot_menu.cpp; the plugin's
        DEBUG scratch[14] bits 0 and 3 say it redirected the boot and opened the ONLINE page)."""
        self.c.wait_state("running", timeout=120)
        _wait(lambda: self.scene() in ("muMenuMain", "scSelctCharacter"), 120, "the first menu")
        if self.scene() == "scSelctCharacter" and os.environ.get("PPHARNESS_PLUGIN"):
            # An older plugin build: P+'s own boot to the Versus CSS; hold B back to the menus.
            self.steps("wait 60", "hold B 60", "until muMenuMain 600", "wait 60", "tap B", "wait 60",
                       "tap DDOWN 4", "wait 40", "tap A", "wait 90")
            return
        self.steps("until muMenuMain 600", "wait 60")
        assert self.debug_scratch()[SCR_BOOT] & 0x9 == 0x9, hex(self.debug_scratch()[SCR_BOOT])
        self.shot("00-boot-online-page")

    def to_online_page(self) -> None:
        """From the ONLINE page the boot opened: B to the main menu (PLAY ONLINE highlighted),
        then PLAY ONLINE -> the ONLINE page with WITH FRIENDS (Direct) highlighted. The plugin
        skips Brawl's connect dialog and first-time profile name, as Slippi goes straight to its
        online menu (same steps as tools/gamecode/scenarios/to_online.txt)."""
        self.steps("tap B", "wait 60")
        self.shot("01-main-play-online")
        self.steps("tap A", "wait 90")
        self.shot("02-online-page")

    def to_css(self, mode: str, tag: int = 0) -> None:
        """From the ONLINE page (WITH FRIENDS highlighted) to the mode's CSS: WITH FRIENDS ->
        BASIC VERSUS = Direct, TEAM BATTLE = Teams; WITH ANYONE -> Unranked (the first button,
        highlighted), Ranked (right of it), 2V2 (below Ranked; its party's CSS). Then pick a character (the hand starts on the P1 panel; up to the
        second row, Fox) unless the controller's pick from earlier in the test is placed: as on
        Slippi, START does nothing on the online CSS until a character is selected. `tag` > 0 first picks the `tag`-th of the save's name tags on the panel's name
        button (pick_tag)."""
        if mode in ("unranked", "ranked", "twos"):
            self.steps("tap DRIGHT 4", "wait 30", "tap A", "wait 90")
            if mode in ("ranked", "twos"):
                self.steps("tap DRIGHT 4", "wait 30")
            if mode == "twos":
                self.steps("tap DDOWN 4", "wait 30")
        else:
            self.steps("tap A", "wait 90")
            if mode == "teams":
                self.steps("tap DDOWN 4", "wait 30")
        self.shot(f"02-mode-{mode}")
        self.steps("tap A", "wait 400", "until scSelctCharacter 600")
        if tag:
            self.pick_tag(tag)
        # The controller's last pick comes back on the online CSS (PR #79): A there would take
        # that coin back to the hand.
        p = online_set.css_panel(self.c)
        if p["coin_in_hand"] or p["char"] == 0x28:
            self.steps("stick up 30", "wait 5", "tap A 8", "wait 30")
        self.shot(f"03-css-{mode}")

    def pick_tag(self, n: int) -> None:
        """The hand rests on the player's name plate when the CSS opens. A opens Brawl's tag list
        (New entry, PLAYER 1 highlighted, then the save's tags in the save's order); DOWN `n` times
        and A picks that tag (in run/template-user's save, 1 = "NoTap": tap jump off)."""
        self.steps("tap A 8", "wait 40", *(["tap DDOWN 8", "wait 20"] * n), "tap A 8", "wait 40")
        self.shot("03-tag-picked")
        self.picked_tag = self.tag()

    def tag(self) -> int:
        """The save's tag index on the local player's panel (muSelCharPlayerArea+0x1C8), -1 none."""
        u = self.c.read_u32
        area = u(u(u(u(0x805A0060) + 4) + 0x400) + 0x44)
        t = u(area + 0x1C8)
        return t if t < 120 else -1

    def open_keypad(self) -> None:
        """START on the Direct CSS opens Brawl's keypad. The hand sometimes refuses right after
        the CSS appears, so press again until the plugin reports the keypad open (debug
        scratch[4] = 1 opened, scratch[5] = the hand's mode, 8 = keypad)."""
        for _ in range(6):
            if self.start_with:
                held = list(self.start_with)
                self.c.pad_script(self.pad, [PadInput(buttons=held, r=255 if "R" in held else 0, hold=12),
                                             PadInput(buttons=held + ["START"], r=255 if "R" in held else 0, hold=8),
                                             PadInput(hold=6)])
                self.steps("wait 66")
            else:
                self.steps("tap START 8", "wait 40")
            s = self.debug_scratch()
            if s[4] == 1 and s[5] == 8:
                return
            self.steps("wait 60")
        raise AssertionError(f"the code keypad did not open (scratch {self.debug_scratch()})")

    def type_code(self, code: str, settle: bool = True) -> None:
        self.steps(*keypad_steps(code))
        self.shot("04-code-typed")
        # START confirms (Slippi); the plugin then posts FIND_OPPONENT.
        if settle:
            n = self.finds()
            self.press_until("START", lambda: self.finds() > n, "FIND_OPPONENT")
        else:
            # Press without waiting for frames: with the netplay backend this search matches at
            # once and the game is stopped for the netplay boot.
            self.c.pad_script(0, [PadInput(buttons=["START"], hold=8), PadInput(hold=6)])


# Brawl's name keypad (MuSelctChrNameEntry) in the plugin's connect-code mode, as laid out on
# screen (docs/game-code.md section 7): row 0 is the text field and backspace, rows 1-4 are 3
# columns of multi-tap keys, row 5 is OK. Upper case only; the symbols key (1, 0) types '#'. The
# cursor does not wrap; UP from row 1 goes to backspace, DOWN from there into row 1.
ALPHA_KEYS = {(1, 0): "#", (1, 1): "ABC", (1, 2): "DEF", (2, 0): "GHI", (2, 1): "JKL",
              (2, 2): "MNO", (3, 0): "PQRS", (3, 1): "TUV", (3, 2): "WXYZ"}
DIGIT_KEYS = {(1, 0): "1", (1, 1): "2", (1, 2): "3", (2, 0): "4", (2, 1): "5", (2, 2): "6",
              (3, 0): "7", (3, 1): "8", (3, 2): "9", (4, 1): "0"}
PAGE_KEY = (4, 2)
PAGES_TO_DIGITS = 1  # connect-code mode has two pages: alphabet <-> digits


def keypad_steps(code: str) -> list[str]:
    """drive.py steps that type `code` ("ABCD#123": letters and '#', then digits) on a freshly
    opened keypad, wherever its cursor starts."""
    steps: list[str] = []

    def move(d: str) -> None:
        steps.extend([f"tap {d} 8", "wait 6"])

    # Anchor: up to backspace, down into row 1, left to column 0.
    for _ in range(6):
        move("DUP")
    move("DDOWN")
    move("DLEFT")
    move("DLEFT")
    pos = (1, 0)
    last: tuple[int, int] | None = None

    def goto(target: tuple[int, int]) -> None:
        nonlocal pos
        r, c = pos
        while r < target[0]:
            move("DDOWN"); r += 1
        while r > target[0]:
            move("DUP"); r -= 1
        while c < target[1]:
            move("DRIGHT"); c += 1
        while c > target[1]:
            move("DLEFT"); c -= 1
        pos = (r, c)

    def press(times: int) -> None:
        for _ in range(times):
            steps.extend(["tap A 8", "wait 10"])

    letters = re.match(r"[A-Z#]*", code).group(0)
    digits = code[len(letters):]
    assert digits.isdigit() or not digits, code
    for ch in letters:
        key = next(k for k, v in ALPHA_KEYS.items() if ch in v)
        if key == last:
            # Multi-tap: the same key again would cycle the letter. Moving off and back
            # commits it (there is no timeout).
            move("DRIGHT" if pos[1] < 2 else "DLEFT")
            move("DLEFT" if pos[1] < 2 else "DRIGHT")
        goto(key)
        press(ALPHA_KEYS[key].index(ch) + 1)
        last = key
    if digits:
        goto(PAGE_KEY)
        for _ in range(PAGES_TO_DIGITS):
            steps.extend(["tap A 8", "wait 12"])
        last = None
        for ch in digits:
            key = next(k for k, v in DIGIT_KEYS.items() if v == ch)
            if key == last:
                move("DRIGHT" if pos[1] < 2 else "DLEFT")
                move("DLEFT" if pos[1] < 2 else "DRIGHT")
            goto(key)
            press(1)
            last = key
    return steps


def test_keypad_steps_cover_every_code_shape() -> None:
    """Pure check of the typing plan: repeated keys move off and back, digits switch pages."""
    s = keypad_steps("AB#11")
    assert s.count("tap A 8") == 1 + 2 + 1 + PAGES_TO_DIGITS + 2
    assert keypad_steps("WXYZ#990")[-2:] == ["tap A 8", "wait 10"]


def _boot(dolphin: Callable[..., DolphinInstance], name: str, be: OnlineBackend, user: OnlineUser,
          video: str, test: str, session_backend: str, artifacts: Path = ARTIFACTS,
          gcpad_ini: dict[str, dict[str, Any]] | None = None,
          dolphin_ini: dict[str, dict[str, Any]] | None = None,
          standard_controllers: tuple[int, ...] = (0, 1),
          wiimote_ini: dict[str, dict[str, Any]] | None = None,
          before_launch: Callable[[Path], Any] | None = None,
          env: dict[str, str] | None = None) -> Game:
    if not PLUGIN.exists():
        pytest.skip(f"{PLUGIN} not built (game-code/build.sh)")
    ini: dict[str, dict[str, Any]] = {"Online": {
        "UseDevServer": True, "MatchmakingPort": be.mm_port, "DevAccountsUrl": be.accounts_url}}
    for section, values in (dolphin_ini or {}).items():
        ini.setdefault(section, {}).update(values)
    cfg = InstanceConfig(cpu_thread=True, video_backend=video, dolphin_ini=ini, gcpad_ini=gcpad_ini or {},
                         standard_controllers=standard_controllers, wiimote_ini=wiimote_ini or {})
    inst = dolphin(name, config=cfg, client_timeout=60.0, env=env)
    d = inst.create()
    patch_sd.patch_image(d / "Wii" / "sd.raw",
                         [(PLUGIN.read_bytes(), patch_sd.plugin_sd_path(PLUGIN))])
    user.write_user_json(d)
    if before_launch:
        before_launch(d)   # e.g. the launcher's join-room.json, written before Play starts Dolphin
    inst.launch()
    inst.connect()
    out = artifacts / test / name
    shutil.rmtree(out, ignore_errors=True)
    g = Game(inst, user, out)
    g.c.online_session_backend(session_backend)
    _logged_in(inst, user)
    return g


def _both(fa: Callable[[], Any], fb: Callable[[], Any]) -> None:
    with concurrent.futures.ThreadPoolExecutor(2) as ex:
        for f in [ex.submit(fa), ex.submit(fb)]:
            f.result()


def _find_logged(g: Game, mode: int, code: str) -> None:
    """Dolphin read FIND_OPPONENT from the game's mailbox. (The request ring has 4 slots and the
    game polls GET_MATCH_STATE every frame, so the request itself is soon overwritten.)"""
    g.inst.wait_for_log(r"GameBridge: request \d+ FIND_OPPONENT mode=" + str(mode) + " code='"
                        + re.escape(code) + "'", timeout=10)


def _searching(g: Game, code: str) -> dict[str, Any]:
    """The game asked for `code` and was told it is searching."""
    _find_logged(g, 2, code)
    return _wait(lambda: (lambda r: r if r["cmd"] == CMD_GET_MATCH_STATE else None)(g.response()),
                 10, "the GET_MATCH_STATE answer")


def _peer_shown(g: Game, other: OnlineUser, timeout: float = 60) -> dict[str, Any]:
    return _wait(lambda: (lambda r: r if r["cmd"] == CMD_GET_MATCH_STATE and r["mm_state"] == 4
                          and r["peer_name"] == other.display_name else None)(g.response()),
                 timeout, f"the game to be told about {other.display_name}")


def test_direct_from_the_game_menus(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                    gpu_backend: str) -> None:
    """Two players find each other through the in-game Direct flow. The session backend is
    `record`: Online::Session::Start is called with the match and holds the P2P link, so the
    games stay on the CSS showing the opponent (the netplay reboot is the next test)."""
    test = "direct"
    ua, ub = backend.create_user("alice", "ALIC"), backend.create_user("bob", "BOB")
    a = _boot(dolphin, "game-a", backend, ua, gpu_backend, test, "record")
    b = _boot(dolphin, "game-b", backend, ub, gpu_backend, test, "record")

    _both(a.to_main_menu, b.to_main_menu)
    # The main menu asked for the account (GET_ONLINE_STATUS) and Dolphin answered from user.json.
    for g in (a, b):
        st = _wait(lambda g=g: (lambda s: s if s["by_cmd"].get("GET_ONLINE_STATUS") else None)(
            g.bridge()), 10, "GET_ONLINE_STATUS")
        assert st["last_response"]["text"].startswith(
            f"GET_ONLINE_STATUS state=1 name='{g.user.display_name}' code='{g.user.connect_code}'")
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("direct"), lambda: b.to_css("direct"))

    # A types B's code and searches alone for a while.
    a.open_keypad()
    a.type_code(ub.connect_code)
    r = _searching(a, ub.connect_code)
    assert r["mm_state"] in (1, 2), r
    a.steps("wait 60")
    a.shot("05-searching")
    assert a.c.mm_status()["state"] in ("initializing", "matchmaking")
    assert a.response()["mm_state"] in (1, 2)

    # Z cancels the search (CLEANUP_CONNECTION): Dolphin goes idle, the game back to its prompt
    # ("Press START to enter code": START opens the keypad again, as on Slippi).
    a.press_until("Z", lambda: a.c.mm_status()["state"] == "idle", "the cleanup")
    assert a.bridge()["by_cmd"].get("CLEANUP_CONNECTION", 0) >= 1
    a.shot("06-cancelled")

    # B types A's code and searches alone; then A searches again.
    b.open_keypad()
    b.type_code(ua.connect_code)
    r = _searching(b, ua.connect_code)
    assert r["mm_state"] in (1, 2), r
    b.steps("wait 60")
    b.shot("05-searching")
    assert b.c.mm_status()["state"] in ("initializing", "matchmaking")
    time.sleep(2.2)  # the server takes one ticket per account per 2 s
    a.open_keypad()
    a.type_code(ub.connect_code)

    # The server pairs them, both connect, both games are told who it is.
    ra = _peer_shown(a, ub)
    rb = _peer_shown(b, ua)
    for g, other, r in ((a, ub, ra), (b, ua, rb)):
        assert r["peer_code"] == other.connect_code and r["error"] == ""
        assert r["role"] in (1, 2) and r["session_phase"] == 3, r
        g.steps("wait 20")
        g.shot("07-opponent")
    assert {ra["role"], rb["role"]} == {1, 2}

    # Dolphin's view: one match, handed to the session backend on both sides.
    sa, sb = a.c.mm_status(), b.c.mm_status()
    assert sa["state"] == sb["state"] == "connection_success"
    assert sa["match"]["match_id"] == sb["match"]["match_id"]
    match_id = sa["match"]["match_id"]
    for s, other in ((sa, ub), (sb, ua)):
        assert s["mode"] == "direct" and s["opponent_code"] == other.connect_code
        assert s["handoff"] == "started", s
        sess = s["session"]
        assert sess["backend"] == "record" and sess["phase"] == "held", sess
        assert sess["detail"]["starts"] == 1 and sess["detail"]["match_id"] == match_id
        assert sess["detail"]["peer_code"] == other.connect_code
        assert sess["detail"]["link_open"]
    # The mm server paired exactly these two.
    log = backend.log_text("mm")
    line = next((l for l in log.splitlines() if "matched" in l and match_id in l), None)
    assert line and ua.connect_code in line and ub.connect_code in line, log[-2000:]
    for g in (a, b):
        g.inst.wait_for_log(r"Online session \(record\): Start match " + re.escape(match_id),
                            timeout=5)
        assert g.bridge()["lost"] == 0

    for g in (a, b):
        g.c.mm_cancel()


# Recent codes, oldest first (Dolphin keeps them newest first: ABCD#999, ADGJ#123, CARL#123,
# BOB#610), as `online_recent_codes add` writes them to <User>/Online/<uid>/direct-codes.json.
RECENT = ["BOB#610", "CARL#123", "ADGJ#123", "ABCD#999"]
SCROLL_NONE, SCROLL_OLDER, SCROLL_NEWER, SCROLL_RESET = 0, 1, 2, 3


def _seeded_direct_css(dolphin: Callable[..., DolphinInstance], be: OnlineBackend,
                       gpu_backend: str, test: str, name: str, user: OnlineUser) -> Game:
    """One logged-in game on the Direct CSS with Fox picked and a seeded code history."""
    g = _boot(dolphin, name, be, user, gpu_backend, test, "record", GAME_CODE_ARTIFACTS)
    g.to_main_menu()
    r = g.recent_codes(clear=True, add=RECENT)
    assert r["codes"] == list(reversed(RECENT)), r
    g.to_online_page()
    g.to_css("direct")
    return g


def test_recent_codes_on_the_keypad(backend: OnlineBackend,
                                    dolphin: Callable[..., DolphinInstance],
                                    gpu_backend: str) -> None:
    """Slippi's recent connect codes on Brawl's keypad (0xBE FETCH_CODE_SUGGESTION): the newest
    code is suggested when the keypad opens, typing narrows it, L/R scroll older/newer, Z takes
    the suggestion and moves to OK, START searches with it; a typed prefix alone is sent as
    typed (the suggestion is only shown). Screenshots: run/artifacts/game-code/recent-codes/."""
    u = backend.create_user("gina", "GINA")
    g = _seeded_direct_css(dolphin, backend, gpu_backend, "recent-codes", "game-r", u)

    # Opened: the newest code (Slippi NameEntryThinkOneShot.asm).
    m = g.mark()
    g.open_keypad()
    g.suggestion_logged("", SCROLL_RESET, "ABCD#999", 0, since=m)
    g.steps("wait 20")
    g.shot("01-keypad-suggestion")
    r = g.response()
    assert r["cmd"] == CMD_FETCH_CODE_SUGGESTION and r["found"] and r["code"] == "ABCD#999", r

    # Typing narrows it (OnEnterText.asm: reset with the new text).
    m = g.mark()
    g.steps(*keypad_steps("AD"))
    g.suggestion_logged("A", SCROLL_RESET, "ABCD#999", 0, since=m)
    g.suggestion_logged("AD", SCROLL_RESET, "ADGJ#123", 1, since=m)
    g.steps("wait 20")
    g.shot("02-typed-AD")

    # B deletes (and asks again); on the empty field the newest code is back.
    m = g.mark()
    g.steps("tap B 8", "wait 20", "tap B 8", "wait 30")
    g.suggestion_logged("A", SCROLL_RESET, "ABCD#999", 0, since=m)
    g.suggestion_logged("", SCROLL_RESET, "ABCD#999", 0, since=m)
    assert g.debug_scratch()[4] == 1, "B on a non-empty field must not leave the keypad"

    # L = older, R = newer (OnLPress/OnRPress.asm).
    for button, scroll, code, index, shot in (("L", SCROLL_OLDER, "ADGJ#123", 1, "03-L-older"),
                                              ("L", SCROLL_OLDER, "CARL#123", 2, "04-L-older"),
                                              ("R", SCROLL_NEWER, "ADGJ#123", 1, "05-R-newer")):
        m = g.mark()
        n = g.suggestions()
        g.press_until(button, lambda n=n: g.suggestions() > n, f"FETCH_CODE_SUGGESTION ({button})",
                      tries=3)
        g.suggestion_logged("", scroll, code, index, since=m)
        g.steps("wait 20")
        g.shot(shot)

    # Z takes it (CheckTriggersAndZ.asm): success sound, highlight on OK.
    accepted = g.debug_scratch()[SCR_SUGGESTION] >> 24
    g.press_until("Z", lambda: g.debug_scratch()[SCR_SUGGESTION] >> 24 > accepted, "Z to accept",
                  tries=3)
    g.steps("wait 20")
    g.shot("06-z-accepted")

    # START searches with the whole code, which becomes the newest recent code.
    n = g.finds()
    g.press_until("START", lambda: g.finds() > n, "FIND_OPPONENT")
    _searching(g, "ADGJ#123")
    g.steps("wait 40")
    g.shot("07-searching-accepted")
    assert g.recent_codes()["codes"][0] == "ADGJ#123"
    g.press_until("Z", lambda: g.c.mm_status()["state"] == "idle", "the cleanup")

    # A typed prefix with a suggestion shown is sent as typed (OnConfirmButtonHandler.asm).
    m = g.mark()
    g.open_keypad()
    g.suggestion_logged("", SCROLL_RESET, "ADGJ#123", 0, since=m)
    g.steps(*keypad_steps("CA"))
    g.suggestion_logged("CA", SCROLL_RESET, "CARL#123", 2, since=m)
    g.steps("wait 20")
    g.shot("08-typed-CA")
    n = g.finds()
    g.press_until("START", lambda: g.finds() > n, "FIND_OPPONENT")
    _searching(g, "CA")
    g.press_until("Z", lambda: g.c.mm_status()["state"] == "idle", "the cleanup")

    # No history: no suggestion, and Z only buzzes.
    g.recent_codes(clear=True)
    m = g.mark()
    g.open_keypad()
    g.suggestion_logged("", SCROLL_RESET, None, 0, since=m)
    accepted = g.debug_scratch()[SCR_SUGGESTION] >> 24
    g.steps("tap Z 8", "wait 20")
    assert g.debug_scratch()[SCR_SUGGESTION] >> 24 == accepted
    g.shot("09-no-history")
    g.c.mm_cancel()


def test_lock_in_from_port_4(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                             gpu_backend: str) -> None:
    """A player whose controller is in port 4 (the only one plugged in) goes through the menus
    and the online CSS with it, and START locks in from it: the lock-in names port 4
    (LOCAL.lockPad), the controller the match then plays this player from (Gprb::Session
    CaptureLocalInputs). Screenshots: run/artifacts/game-code/port-4/."""
    u = backend.create_user("pia", "PIA")
    g = _boot(dolphin, "game-l", backend, u, gpu_backend, "port-4", "record",
              standard_controllers=(3,))
    g.pad = 3
    g.to_main_menu()
    g.to_online_page()
    g.to_css("unranked")
    css = g.css()
    assert css["hand_coin"] == 0, css   # the coin is placed: port 4 drives the CSS hand
    n = g.finds()
    g.press_until("START", lambda: g.finds() > n, "FIND_OPPONENT")
    _wait(lambda: g.lock_in()["ready"], 5, "the lock-in")
    assert g.lock_in()["pad"] == 3, g.lock_in()
    g.shot("04-locked-in-from-port-4")
    g.c.mm_cancel()


def test_character_locked_while_searching(backend: OnlineBackend,
                                          dolphin: Callable[..., DolphinInstance],
                                          gpu_backend: str) -> None:
    """While locked in (searching, connected, or an error not yet cleared) A on the character
    and the costume buttons do nothing, as on Slippi (PreventAPressCharUnselect.asm,
    PreventColorChange.asm). Z or a B press cancels the search and unlocks; that B does not
    also take the coin back. Holding B still leaves. Screenshots: run/artifacts/game-code/css-lock/."""
    u = backend.create_user("hank", "HANK")
    g = _seeded_direct_css(dolphin, backend, gpu_backend, "css-lock", "game-l", u)
    before = g.css()
    assert before["char"] == 0x7 and before["hand_coin"] == 0, before   # Fox, coin placed

    g.open_keypad()
    g.press_until("Z", lambda: g.debug_scratch()[SCR_SUGGESTION] >> 24 > 0, "Z to accept", tries=3)
    n = g.finds()
    g.press_until("START", lambda: g.finds() > n, "FIND_OPPONENT")
    _searching(g, "ABCD#999")
    _wait(g.locked, 5, "the CSS lock")
    assert g.lock_in()["pad"] == 0, g.lock_in()   # START came from port 1
    g.shot("01-searching-locked")

    # The hand is over the placed coin: A would pick it up, X/Y would change the costume.
    # None of it happens.
    g.steps("tap A 8", "wait 20", "tap X 8", "wait 20", "tap Y 8", "wait 20")
    assert g.css() == before, g.css()
    assert g.c.mm_status()["state"] in ("initializing", "matchmaking")
    g.shot("02-after-A-X-Y")

    # B cancels: unlocked, and the coin stays placed (the press is used up by the cancel).
    g.press_until("B", lambda: g.c.mm_status()["state"] == "idle", "B to cancel")
    _wait(lambda: not g.locked(), 5, "the CSS to unlock")
    g.steps("wait 20")
    assert g.css() == before, g.css()
    g.shot("02b-B-cancelled")

    # Searching again; Z cancels too: unlocked, B takes the coin back to the hand, A puts it
    # down again.
    g.open_keypad()
    g.press_until("Z", lambda: g.debug_scratch()[SCR_SUGGESTION] >> 24 > 1, "Z to accept", tries=3)
    n = g.finds()
    g.press_until("START", lambda: g.finds() > n, "FIND_OPPONENT")
    _wait(g.locked, 10, "the CSS lock")
    g.press_until("Z", lambda: g.c.mm_status()["state"] == "idle", "the cleanup")
    _wait(lambda: not g.locked(), 5, "the CSS to unlock")
    g.press_until("B", lambda: g.css()["hand_coin"] != 0, "B to take the coin back")
    g.shot("03-unlocked-B-coin-in-hand")
    g.press_until("A", lambda: g.css()["hand_coin"] == 0, "A to place the coin")
    assert g.css()["char"] == 0x7
    g.shot("04-unlocked-A-coin-placed")
    g.press_until("X", lambda: g.css()["costume"] != before["costume"], "X to change costume")

    # Locked again; holding B still leaves the CSS (Slippi keeps Melee's hold B).
    g.open_keypad()
    g.press_until("Z", lambda: g.debug_scratch()[SCR_SUGGESTION] >> 24 > 2, "Z to accept", tries=3)
    n = g.finds()
    g.press_until("START", lambda: g.finds() > n, "FIND_OPPONENT")
    _wait(g.locked, 10, "the CSS lock")
    g.steps("hold B 90", "until muMenuMain 600", "wait 30")
    g.shot("05-hold-B-left")
    _wait(lambda: g.c.mm_status()["state"] == "idle", 10, "the cleanup on the menu")
    assert not g.locked()


def _connected_direct(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                      gpu_backend: str, test: str, names: tuple[str, str],
                      stocks: int = 2, tags: tuple[int, int] = (0, 0),
                      gcpad_ini: tuple[Any, Any] = (None, None),
                      dolphin_ini: tuple[Any, Any] = (None, None),
                      inst_names: tuple[str, str] = ("game-a", "game-b"),
                      test_rules: bool = True,
                      before_online: tuple[Any, Any] = (None, None),
                      on_css: tuple[Any, Any] = (None, None),
                      after_first_search: Any = None,
                      env: tuple[Any, Any] = (None, None),
                      pick_game_1: bool = True,
                      before_launch: tuple[Any, Any] = (None, None),
                      ) -> tuple[Game, Game, OnlineUser, OnlineUser]:
    """Two games on the Direct CSS with the gameplay backend (the default), searching for each
    other from the keypad until both are connected. Shorter rules than P+'s (`stocks` stocks,
    2 minutes, written into the set rule on both CSSs where the online rules are) keep the games
    short; they are part of the setup both games build, so both must have the same. The match
    setup forces the online ruleset; `test_rules` (DEBUG cfg CFG_TEST_RULES) lets it keep these
    stocks and times. `before_online`: a function per game, run on its main menu (offline)
    before it goes online. `on_css`: a function per game, run on its CSS after the character
    pick, before the search. `after_first_search`: run on the first game once it searches,
    before the second one does. `env`: each Dolphin's extra environment. `before_launch`: a
    function per game given its User folder, run before its Dolphin starts. `pick_game_1`: everyone
    picks the stage in Direct (2026-10-29), game 1 too, on the stage select both go to once
    connected; the first player there presses START (a random stage of the server's list, as
    Slippi's game 1 draw was), so game 1 starts by itself as before. False: the test picks."""
    ua = backend.create_user(names[0], names[0][:4].upper())
    ub = backend.create_user(names[1], names[1][:4].upper())
    a = _boot(dolphin, inst_names[0], backend, ua, gpu_backend, test, "gameplay",
              gcpad_ini=gcpad_ini[0], dolphin_ini=dolphin_ini[0], env=env[0], before_launch=before_launch[0])
    b = _boot(dolphin, inst_names[1], backend, ub, gpu_backend, test, "gameplay",
              gcpad_ini=gcpad_ini[1], dolphin_ini=dolphin_ini[1], env=env[1], before_launch=before_launch[1])
    _both(a.to_main_menu, b.to_main_menu)
    for g, fn in zip((a, b), before_online):
        if fn:
            fn(g)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("direct", tags[0]), lambda: b.to_css("direct", tags[1]))
    for g in (a, b):
        if test_rules:
            B.write_rules(g.c, stocks=stocks, minutes=2, items_off=True)
            ppom.allow_test_rules(g.c)   # the match setup keeps these stocks and times
    for g, fn in zip((a, b), on_css):
        if fn:
            fn(g)
    for g in (a, b):
        g.panel = online_set.css_panel(g.c)   # the pick the CSS must show again later
    a.open_keypad()
    a.type_code(ub.connect_code)
    _searching(a, ub.connect_code)
    if after_first_search:
        after_first_search(a)
    time.sleep(2.2)  # the server takes one ticket per account per 2 s
    b.open_keypad()
    b.type_code(ua.connect_code)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    for g in (a, b):
        st = _wait(lambda g=g: (lambda s: s if s["handoff"] == "started" else None)(g.c.mm_status()),
                   30, "the hand-off")
        assert st["session"]["backend"] == "gameplay", st["session"]
    if pick_game_1:
        online_set.random_pick_where_anyone_picks([a, b], 1)
    return a, b, ua, ub


LEGAL_STAGES = (0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x09, 0x0C, 0x0D, 0x1C, 0x1F, 0x21, 0x23,
                0x2D, 0x2E)


@pytest.mark.slow
def test_direct_set_under_the_gameplay_session(backend: OnlineBackend,
                                               dolphin: Callable[..., DolphinInstance],
                                               gpu_backend: str) -> None:
    """The real online path (backend-design 5.1 C): two players connect from the online CSS and
    play a three-game Direct set without any reboot. Game 1: both locked in by their search, then
    (everyone picks in Direct since 2026-10-29) both on the stage select, where one's START picks
    a random stage from P+'s legal list; both games build the same match from
    SESSION and start it in step at the first simulation frame (RNG, frame counters and setup
    synced); the confirmed frames of both peers agree and both reach game set on the same frame;
    both go straight back to the online CSS, still connected. Games 2 and 3: both lock in with
    START (nobody is locked in before, so both characters can change), then both are on P+'s
    stage select, the loser picks the stage there and that stage is played; game 3's pick is a new one (an earlier
    pick used to lock its player in again at once and be played again). Game 2's pick is made
    holding Z and game 3's holding L: both play that alternate (Final Destination's Z,
    Battlefield's L; SESSION's asl and the stage file P+ loaded).
    Screenshots: run/artifacts/game-bridge/gameplay-set/."""
    a, b, ua, ub = _connected_direct(backend, dolphin, gpu_backend, "gameplay-set", ("iris", "jack"))
    for g, other in ((a, ub), (b, ua)):
        blk = ppom.find_block(g.c)
        se = ppom.read_session(g.c, blk)
        assert se["num_players"] == 2 and se["mode"] == 2, se
        assert {p["name"] for p in se["players"]} == {ua.display_name, ub.display_name}, se
        lo = ppom.read_local(g.c, blk)
        assert lo["peer_name"] == other.display_name, lo
        assert lo["lock"]["ready"] and lo["lock"]["game"] == 1, lo
        # Both games keep running their own scenes: no netplay session, no boot.
        assert not g.c.netplay_status().game_running
    rep = online_set.play_set([a, b], games=3, mode="direct",
                              panels={g.name: g.panel for g in (a, b)})
    # The CSS remembered each player's character (coin placed, same costume) after each game.
    # (Since 2026-10-29 everyone picks in Direct: B on the stage select does nothing, checked by
    # online_set's lock-in, so there is no CSS after B to look at.)
    stages = [g["stage"] for g in rep["games"]]
    assert stages[0] in LEGAL_STAGES, stages
    assert stages[1:] == [B.STAGE_KIND[online_set.STAGE_PICKS[n]] for n in (2, 3)], stages
    for g in (a, b):
        assert g.bridge()["lost"] == 0
        # No reboot: the GameBridge found the plugin's block once and never lost it.
        assert "is gone" not in (g.inst.user_dir / "Logs" / "dolphin.log").read_text(errors="replace")
    # Each game reported each game with the engine that ran it (docs/design/brawl-online-core.md
    # §10, "Which engine"): our Dolphin here, EmissaryRecomp for a recomp instance.
    _engines_reported(backend, 2 * len(rep["games"]))
    for g in (a, b):
        g.c.mm_cancel()


def test_direct_set_on_secret_stages(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                    gpu_backend: str) -> None:
    """P+'s secret stages online (bug report #338: "Secret Stages are hidden in some stages behind
    the SSS, you can access them by pressing L+Start or R+Start ... they don't load"). Before, START
    on Direct's stage select was always a random stage, so L / R + START picked one. Now L + START
    on Final Destination opens its L list (64 Destination, Brawl Destination), B goes back to the
    stage's page, and when the other player picks first while it is open, it leaves with their
    pick (game 1). Game 2 is the list's second entry; game 3 is the fifth entry of Smashville's
    R list (nine). Both machines play them: SESSION's asl is the secret byte (ppom.h ASL_SECRET)
    and P+'s stage loader took the .asl entry 0x8001 / 0x4004; checksums agree to game set.
    Screenshots: run/artifacts/game-bridge/secret-stages/."""
    a, b, _ua, _ub = _connected_direct(backend, dolphin, gpu_backend, "secret-stages", ("iris", "jack"),
                                       pick_game_1=False)
    online_set.wait(lambda: all(g.scene() == "scSelStage" for g in (a, b)), 60, "game 1: both on the stage select")
    a.steps("wait 40")
    if B.project_m_stage_design(a.c.read_mem):
        pytest.skip("a build without P+'s secret stage lists")
    # Game 1: the list opens, and its B goes back to the stage's page without a pick (P+'s; START
    # with L there was a random pick before).
    B.sss_open_secret_list(a.c, B.STAGE_KIND["final_destination"], "L")
    a.shot("fd-l-list")
    a.steps("tap B 8", "wait 30")
    v = B.read_sss(a.c.read_mem)
    assert v is not None and v.page == 0 and a.c.read_mem(v.task + B.SSS_FROM_PAGE, 1)[0] == 0xFF, v
    assert all(online_set.session(g.c)["state"] != 2 for g in (a, b)), "B on the list picked a stage"
    # A opens the list again and stays on it; B's START (a random stage) is the first pick: A's
    # stage select leaves from the list too, and both play B's.
    B.sss_open_secret_list(a.c, B.STAGE_KIND["final_destination"], "L")
    b.steps("wait 20", "tap START 8")
    online_set.wait(lambda: all(g.scene() != "scSelStage" for g in (a, b)), 60, "game 1: both stage selects left")
    picks = {2: ("final_destination", "L", 1), 3: ("smashville", "R", 4)}
    rep = online_set.play_set([a, b], games=3, mode="direct", secret_picks=picks)
    assert [g["stage"] for g in rep["games"][1:]] == [B.STAGE_KIND["final_destination"], B.STAGE_KIND["smashville"]]
    assert [g["asl_loaded"] for g in rep["games"][1:]] == [[0x8001, 0x8001], [0x4004, 0x4004]], rep["games"]
    for g in (a, b):
        g.c.mm_cancel()


def test_direct_set_alternate_on_x(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                   gpu_backend: str, monkeypatch: pytest.MonkeyPatch) -> None:
    """The alternate stage's X and Y go online (board card, 2026-12-10: REX's, REX Raturdays' and
    Cobalt's stage files have alternates on X and Y, Battlefield_X, Smashville_XL, Kongo_Jungle_Y, and
    online they played the plain stage). The pick's buttons went in one byte, which keeps L, R, Z and
    the D-pad only; X (0x400), Y and START now go as a second byte (ppom.h aslWord). On P+'s card,
    which has no X alternates, they must change nothing: game 2 is Final Destination picked holding
    X, game 3 Battlefield holding X and L. Both machines' SESSION carries the buttons (0x400,
    0x440), and P+'s stage loader takes the plain Final Destination and Battlefield's L
    (0x8053EFBA 0 and 0x40), as offline; checksums agree to game set."""
    monkeypatch.setattr(online_set, "STAGE_PICK_HELD", {2: ["X"], 3: ["X", "L"]})
    a, b, _ua, _ub = _connected_direct(backend, dolphin, gpu_backend, "alternate-on-x", ("iris", "jack"))
    rep = online_set.play_set([a, b], games=3, mode="direct")
    assert [g["asl"] for g in rep["games"][1:]] == [[0x400, 0x400], [0x440, 0x440]], rep["games"]
    if not B.project_m_stage_design(a.c.read_mem):   # (its loader keeps the pick elsewhere)
        assert [g["asl_loaded"] for g in rep["games"][1:]] == [[0, 0], [0x40, 0x40]], rep["games"]
    for g in (a, b):
        g.c.mm_cancel()


def _engines_reported(backend: OnlineBackend, n: int) -> None:
    """accounts logged `n` game reports, each naming its game's engine: `dolphin` with its version,
    or `emissary` where PPHARNESS_RECOMP (or PPHARNESS_RECOMP_WSL) runs a recomp."""
    def reported() -> list[str]:
        log = re.sub(r"\x1b\[[0-9;]*m", "", backend.log_text("accounts"))
        return [l for l in log.splitlines() if " game reported" in l]
    lines = _wait(lambda: (lambda ls: ls if len(ls) >= n else None)(reported()), 30, f"{n} game reports")
    engines = [m.group(1) if (m := re.search(r"engine=(\w+)", l)) else None for l in lines]
    recomp = os.environ.get("PPHARNESS_RECOMP") or os.environ.get("PPHARNESS_RECOMP_WSL")
    allowed = {"dolphin", "emissary"} if recomp else {"dolphin"}
    assert set(engines) <= allowed, lines
    if recomp:
        # A recomp player names itself (RecompEngine::Identity), never "unknown" or "dolphin".
        assert "emissary" in engines, lines
    assert all(re.search(r"engine=dolphin v?\S+", l) for l in lines if "engine=dolphin" in l), lines


@pytest.mark.slow
@pytest.mark.parametrize("preset", ["bad_wifi"])
def test_direct_set_through_netsim(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                   gpu_backend: str, preset: str) -> None:
    """test_direct_set_under_the_gameplay_session's three games with the P2P traffic through
    netsim (_p2p_through_netsim; bad_wifi: 60 ms round trip, 25 ms jitter, 2% burst loss), so the
    games roll back all the time: the confirmed checksums and the frame traces agree on every game.
    With PPHARNESS_RECOMP, an EmissaryRecomp instance's own rollbacks (docs/design/brawl-online-core.md
    §10), against another or against Dolphin."""
    sims, inis = _p2p_through_netsim(preset)
    try:
        a, b, ua, ub = _connected_direct(backend, dolphin, gpu_backend, f"gameplay-set-{preset}",
                                         ("iris", "jack"), dolphin_ini=inis)
        rep = online_set.play_set([a, b], games=3, mode="direct")
        # Rolled back: both games where they run at the same speed; against a slower game (an
        # EmissaryRecomp that cannot hold 60 fps) only the faster one predicts, so only it rolls back.
        for g in rep["games"]:
            assert max(g["rollbacks"]) > 0, ("rolled back", g["rollbacks"])
        for g in (a, b):
            g.c.mm_cancel()
    finally:
        for sim in sims:
            sim.stop()



@pytest.mark.slow
def test_direct_set_on_random(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                              gpu_backend: str) -> None:
    """Both players on RANDOM for a three-game Direct set, and every stage at random: game 1 by
    START on the stage select (a random stage of the server's list, drawn by the host's session),
    games 2 and 3 by the loser's A on the stage select's RANDOM (drawn by P+ on that machine and
    sent as the pick). Each RANDOM character is drawn on its player's own machine at lock-in
    (g_mtRand, which the session seeds) and sent with the lock-in, so nothing random has to come
    out the same on two machines by itself; both must still set up the same match (play_game:
    characters, costumes and stage, the setup hash) and keep the same confirmed checksums. With
    PPHARNESS_RECOMP: an EmissaryRecomp against Dolphin or another recomp
    (docs/design/brawl-online-core.md §10.2: the srand/srandi hooks Dolphin has are for Dolphin's
    own netplay only). Screenshots: run/artifacts/game-bridge/gameplay-random/."""
    def on_random(g: Game) -> None:
        B.css_pick_character(g.c, 0, B.CSS_RANDOM)
        g.steps("wait 30")
        assert online_set.css_panel(g.c)["char"] == B.CSS_RANDOM, online_set.css_panel(g.c)
        g.shot("03b-css-random")

    a, b, ua, ub = _connected_direct(backend, dolphin, gpu_backend, "gameplay-random", ("rosa", "ravi"),
                                     on_css=(on_random, on_random))
    for g in (a, b):
        lock = online_set.local(g.c)["lock"]
        assert lock["game"] == 1 and lock["css"] == B.CSS_RANDOM and lock["char_kind"] not in (0xFF, None), (
            g.inst.name, lock)
    rep = online_set.play_set([a, b], games=3, mode="direct", random_stage=True)
    print("random set:", [(g["stage"], g["setup"]) for g in rep["games"]], flush=True)
    assert all(li.get("random") for li in rep["lock_ins"]), rep["lock_ins"]
    for g in rep["games"]:
        assert g["stage"] is not None and g["checksums"]["mismatches"] == 0, g
    for g in (a, b):
        assert g.bridge()["lost"] == 0
        g.c.mm_cancel()


@pytest.mark.slow
def test_direct_set_on_sound_stages(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                    gpu_backend: str) -> None:
    """A three-game Direct set through netsim's bad_wifi (rollbacks all the time) on the stages with
    the most sound of their own: Smashville (game 1, its music and its stage sounds; the stage of
    the 'Invalid read 0x4a97f255' crash), Pokemon Stadium 2, Fountain of Dreams (four looping
    stage sounds). Every rollback runs frames again that start sounds; the session's sound
    bookkeeping (the sound hooks in detail_SetupSound and BasicSound::Stop: Gprb::Session::
    OnSoundAlloc / OnSoundAttached / OnSoundStop) attaches a re-run's sound to the one its first
    run started instead of starting a second, and stops what the corrected run no longer starts.
    Both machines must play the stages picked, keep the same confirmed checksums, and every machine
    that rolled back must show the bookkeeping at work (re-run sound starts, reattached). With
    PPHARNESS_RECOMP: an EmissaryRecomp (docs/design/brawl-online-core.md §10.2), which had none of
    these hooks before (its sound counters were all 0)."""
    sims, inis = _p2p_through_netsim("bad_wifi")
    try:
        a, b, ua, ub = _connected_direct(backend, dolphin, gpu_backend, "gameplay-sound-stages", ("sana", "sid"),
                                         stocks=3, dolphin_ini=inis, pick_game_1=False)
        online_set.wait(lambda: all(online_set.scene(g.c) == "scSelStage" for g in (a, b)), 120,
                        "game 1: both on the stage select")
        a.steps("wait 40")
        B.sss_pick_stage(a.c, B.STAGE_KIND["smashville"], 0)
        rep = online_set.play_set([a, b], games=3, mode="direct",
                                  stage_picks={2: "pokemon_stadium_2", 3: "fountain_of_dreams"})
        for g in (a, b):
            g.c.mm_cancel()
    finally:
        for sim in sims:
            sim.stop()
    assert [g["stage"] for g in rep["games"]] == [B.STAGE_KIND[s] for s in (
        "smashville", "pokemon_stadium_2", "fountain_of_dreams")], [g["stage"] for g in rep["games"]]
    for g in rep["games"]:
        print(f"game {g['game']} stage {g['stage']:#x} rollbacks {g['rollbacks']}: sound {g['sound']}", flush=True)
    for i, name in enumerate(("host", "join")):
        snd = [g["sound"][i] for g in rep["games"]]
        rolled = sum(g["rollbacks"][i] for g in rep["games"])
        assert all(s["sound_allocs"] > 0 for s in snd), (name, "no sound allocations seen", snd)
        if rolled >= 50:
            assert sum(s["resim_sound_allocs"] for s in snd) > 0, (name, rolled, snd)
            assert sum(s["sound_reattached"] for s in snd) > 0, (name, rolled, snd)


FANCY_RUINS = 0x76   # REX Raturdays' Fancy Ruins (st_fancyruins.rel)


@pytest.mark.needs_files("pf/module/st_fancyruins.rel")
def test_direct_on_a_stage_that_reads_the_clock(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                                gpu_backend: str) -> None:
    """A stage that looks at the clock is the same stage on every machine (board card 2026-12-09,
    game-code stage_clock.cpp). REX Raturdays' Fancy Ruins builds its day version from 6:00 to
    18:59 and its night version otherwise, from OSGetTime: game-b's Wii clock is 12 hours from
    game-a's, so one would build each, and the game desynced at frame 0. Online, a stage's
    OSGetTime is the same fixed 12:30 on both: both build the day version (its own log line says
    the hour), and the game is played to the end in sync. Run with a Raturdays template
    (PPHARNESS_TEMPLATE from harness/tools/mod_template.py); skipped on cards without the stage."""
    off = calendar.timegm(time.localtime()) + 12 * 3600   # Dolphin's custom RTC: local seconds
    rtc = {"Core": {"EnableCustomRTC": True, "CustomRTCValue": off}}
    a, b, ua, ub = _connected_direct(backend, dolphin, gpu_backend, "gameplay-stage-clock", ("clka", "clkb"),
                                     stocks=1, pick_game_1=False, dolphin_ini=(None, rtc))
    online_set.wait(lambda: all(online_set.scene(g.c) == "scSelStage" for g in (a, b)), 120,
                    "game 1: both on the stage select")
    a.steps("wait 40")
    B.sss_pick_stage(a.c, FANCY_RUINS, 0)
    rep = online_set.play_set([a, b], games=1, mode="direct")
    for g in (a, b):
        g.c.mm_cancel()
    assert rep["games"][0]["stage"] == FANCY_RUINS, rep["games"][0]
    hours = [re.findall(r"\[FR\] fancyGetDate OK hour=(\d+)", _log(g)) for g in (a, b)]
    assert hours == [["12"], ["12"]], hours


# Time sync (docs/design/brawl-online-core.md §10.2): the links and the machine differences a set is
# played through. "asymmetric": one way slow, the other fast (a congested uplink); "skew": game-b's
# match runs 0.4% fast (Dolphin: its emulation speed; EmissaryRecomp: BRAWL_TEST_CLOCK_SKEW);
# "stall": game-b's game thread is held 2.5 s at frame 900 of every game (PPR_GPRB_TEST_STALL_AT).
ASYMMETRIC = NetProfile(up=LinkProfile(latency_ms=70, jitter_ms=4), down=LinkProfile(latency_ms=10, jitter_ms=2),
                        name="asymmetric")
TIME_SYNC_CASES = {
    "bad_wifi": ("bad_wifi", None, None),
    "asymmetric": (ASYMMETRIC, None, None),
    "skew": ("lan", {"Core": {"EmulationSpeed": 1.004}}, {"BRAWL_TEST_CLOCK_SKEW": "1.004"}),
    "stall": ("lan", None, {"PPR_GPRB_TEST_STALL_AT": "900:2500"}),
}
STALL_FRAME, STALL_MS = 900, 2500
NET_WINDOW = re.compile(
    r"gprb net: frames (-?\d+)-(\d+): (\d+) frames.*?late frames (\d+) .*?waits for the peer (\d+) "
    r"\((\d+) ms, max ([\d.]+) ms\), frames ahead avg (-?[\d.]+) \[(-?[\d.]+), (-?[\d.]+)\], "
    r"speed \[([\d.]+), ([\d.]+)\], catch-up frames (\d+)")
PACING_LINE = re.compile(r"recomp pacing: emulated ([\d.]+) s in ([\d.]+) s real \(([\d.]+)%.*?re-anchored (\d+)")


def _time_sync_windows(g: Game) -> dict[str, Any]:
    """The session's time sync as its log tells it (both engines log the same lines): per game, the
    10-second windows (`gprb net: frames A-B`) with frames ahead, speed, catch-up frames, waits for
    the peer and late frames; an EmissaryRecomp also its pacing line per game (`recomp pacing`)."""
    text = (g.inst.user_dir / "Logs" / "dolphin.log").read_text(errors="replace")
    games: list[list[dict[str, Any]]] = []
    last_first = None
    for m in NET_WINDOW.finditer(text):
        first, last = int(m.group(1)), int(m.group(2))
        if last_first is None or first < last_first:
            games.append([])
        last_first = first
        games[-1].append({"first": first, "last": last, "frames": int(m.group(3)), "late": int(m.group(4)),
                          "waits": int(m.group(5)), "wait_ms": int(m.group(6)), "wait_max_ms": float(m.group(7)),
                          "ahead": float(m.group(8)), "ahead_min": float(m.group(9)),
                          "ahead_max": float(m.group(10)), "speed_min": float(m.group(11)),
                          "speed_max": float(m.group(12)), "catch_up": int(m.group(13))})
    pacing = [{"emulated_s": float(m.group(1)), "real_s": float(m.group(2)), "percent": float(m.group(3)),
               "reanchors": int(m.group(4))} for m in PACING_LINE.finditer(text)]
    return {"games": games, "pacing": pacing}


def _check_time_sync(name: str, sync: dict[str, Any], case: str) -> list[str]:
    """What a converged time sync looks like on one machine; returns the problems found. Per game,
    the windows after the first (the start's hard sync) and, with the stall, after the window it
    fell in and the one after (the catch-up): frames ahead on average within 1.5 frames of even in
    every window and within 0.75 over the game (no lasting lead; 1.25 with the skew, where time
    sync's proportional correction settles at a lead), the first and second half of the game within
    1 frame of each other (no drift), waits for the other player under 2% of the time, and an
    EmissaryRecomp's timeline at 100% +- 1% of real time over a game (the held one: short of it by
    the hold)."""
    problems = []
    checked = 0
    for i, ws in enumerate(sync["games"]):
        steady = ws[1:]
        if case == "stall":
            steady = [w for w in steady if w["last"] < STALL_FRAME or w["first"] > STALL_FRAME + 1200]
        if len(steady) < 2:
            continue  # a game that ended early (KOs): too short to tell; two games of the three must be
        checked += 1
        for w in steady:
            if abs(w["ahead"]) > 1.5:
                problems.append(f"{name} game {i + 1} frames {w['first']}-{w['last']}: {w['ahead']:+.2f} frames ahead")
        mean = sum(w["ahead"] for w in steady) / len(steady)
        # A machine that runs fast settles where time sync's correction (up to 0.5% slower for the one
        # ahead, 1% faster for the one behind, in proportion to the gap over 3 frames) makes up for it:
        # 0.4% needs about 0.8 frames (Dolphin against Dolphin: +-0.77..0.86), steady, not drifting.
        if abs(mean) > (1.25 if case == "skew" else 0.75):
            problems.append(f"{name} game {i + 1}: {mean:+.2f} frames ahead over the game")
        half = len(steady) // 2
        h1 = sum(w["ahead"] for w in steady[:half]) / half
        h2 = sum(w["ahead"] for w in steady[half:]) / (len(steady) - half)
        if abs(h2 - h1) > 1.0:
            problems.append(f"{name} game {i + 1}: frames ahead drifted {h1:+.2f} -> {h2:+.2f}")
        frames = sum(w["frames"] for w in steady)
        wait_ms = sum(w["wait_ms"] for w in steady)
        if wait_ms > 0.02 * frames * 1000 / 60:
            problems.append(f"{name} game {i + 1}: waited {wait_ms} ms for the other player in {frames} frames")
    if checked < 2:
        problems.append(f"{name}: only {checked} games long enough to check ({[len(ws) for ws in sync['games']]} windows)")
    for i, p in enumerate(sync["pacing"]):
        if case == "stall":
            # Both timelines stand still for the hold: the held game's in the hold, the other's while it
            # waits for the held one's inputs (an EmissaryRecomp on either side). That much short of
            # real time, no more.
            short = p["real_s"] - p["emulated_s"]
            if abs(short - STALL_MS / 1000) > 1.0:
                problems.append(f"{name} game {i + 1}: the timeline was {short:.2f} s short of real time "
                                f"(the hold was {STALL_MS / 1000:.1f} s)")
        elif abs(p["percent"] - 100) > 1.0 and case != "skew":
            problems.append(f"{name} game {i + 1}: the timeline ran at {p['percent']:.2f}% of real time")
    return problems


@pytest.mark.slow
@pytest.mark.parametrize("case", list(TIME_SYNC_CASES))
def test_direct_set_time_sync(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                              gpu_backend: str, case: str) -> None:
    """Time sync over a whole three-game Direct set (docs/design/brawl-online-core.md §10.2): the
    session slows the machine that runs ahead a little, speeds up the one behind and lets it catch
    up a frame at a time, so both stay level and neither keeps waiting or rolling back. Played
    through netsim (TIME_SYNC_CASES: bad_wifi, an asymmetric link, a 0.4% fast game-b, a 2.5 s
    stall of game-b in every game); both machines' logs must show the frames-ahead figure staying
    near 0 with no drift from the start of a game to its end (_check_time_sync). The windows of
    both machines go to run/artifacts/game-bridge/time-sync-<case>/sync.json. With PPHARNESS_RECOMP:
    an EmissaryRecomp's own pacing (its deterministic clock's schedule) against Dolphin or another
    recomp."""
    link, ini_b, env_b = TIME_SYNC_CASES[case]
    sims, inis = _p2p_through_netsim(link)
    if ini_b:
        inis = (inis[0], {**inis[1], **ini_b})
    try:
        # 5 stocks: the games run to their 2-minute limit (12 windows each), so a drift has time to show.
        a, b, ua, ub = _connected_direct(backend, dolphin, gpu_backend, f"time-sync-{case}", ("tara", "theo"),
                                         stocks=5, dolphin_ini=inis, env=(None, env_b))
        rep = online_set.play_set([a, b], games=3, mode="direct")
        for g in (a, b):
            g.c.mm_cancel()
    finally:
        for sim in sims:
            sim.stop()
    sync = {g.inst.name: _time_sync_windows(g) for g in (a, b)}
    out = ARTIFACTS / f"time-sync-{case}"
    out.mkdir(parents=True, exist_ok=True)
    (out / "sync.json").write_text(json.dumps({
        "case": case, "recomp": os.environ.get("PPHARNESS_RECOMP_NAMES") if os.environ.get("PPHARNESS_RECOMP") else None,
        "rollbacks": [g["rollbacks"] for g in rep["games"]], "sync": sync}, indent=1))
    for name, s in sync.items():
        assert len(s["games"]) == 3, (name, "net windows per game", [len(w) for w in s["games"]])
        for i, ws in enumerate(s["games"]):
            print(f"{name} game {i + 1}: frames ahead " +
                  " ".join(f"{w['ahead']:+.2f}" for w in ws) + f"; catch-up {sum(w['catch_up'] for w in ws)}, "
                  f"waits {sum(w['wait_ms'] for w in ws)} ms, speed [{min(w['speed_min'] for w in ws):.4f}, "
                  f"{max(w['speed_max'] for w in ws):.4f}]", flush=True)
        for p in s["pacing"]:
            print(f"{name} pacing: {p}", flush=True)
    problems = [p for name, s in sync.items() for p in _check_time_sync(name, s, case)]
    assert not problems, problems


# An EmissaryRecomp's audio per match (docs/design/brawl-online-core.md §10.4): its AI DMA blocks played against the
# shown timeline, those held for rollback re-runs against the re-runs' own time, those played while a re-run ran, and
# its output queue.
AUDIO_LINE = re.compile(
    r"recomp audio: played (\d+) blocks \(([\d.]+) s\) for (-?[\d.]+) s shown \((-?[\d.]+)%\), held (\d+) for "
    r"re-runs \(([\d.]+) s; re-runs ([\d.]+) s\), (\d+) in load waits, (\d+) played during re-runs, (\d+) muted; "
    r"output queue avg ([\d.]+) ms, max ([\d.]+) ms, (\d+) of (\d+) blocks dropped")
AUDIO_BLOCK_S = 0x180 / (32000 * 4)  # one AI DMA block: 0x180 bytes of 32 kHz stereo, 3 ms


def recomp_audio(g: Game) -> list[dict[str, Any]]:
    """An EmissaryRecomp's `recomp audio` lines, one per match."""
    text = (g.inst.user_dir / "Logs" / "dolphin.log").read_text(errors="replace")
    keys = ("played", "played_s", "shown_s", "percent", "held", "held_s", "reruns_s", "load_held", "played_in_reruns",
            "muted", "queue_avg_ms", "queue_max_ms", "dropped", "offered")
    return [{k: (float(v) if "." in v else int(v)) for k, v in zip(keys, m.groups())} for m in AUDIO_LINE.finditer(text)]


def _pcm_to_wav(pcm: Path) -> Path | None:
    """WIICOMPILED_AUDIO_DUMP's raw 32 kHz stereo 16-bit PCM as a WAV beside it."""
    import wave
    if not pcm.exists() or pcm.stat().st_size == 0:
        return None
    out = pcm.with_suffix(".wav")
    with wave.open(str(out), "wb") as w:
        w.setnchannels(2)
        w.setsampwidth(2)
        w.setframerate(32000)
        w.writeframes(pcm.read_bytes())
    pcm.unlink()
    return out


@pytest.mark.slow
@crossplay.VARIANTS
@pytest.mark.parametrize("rerun_audio", ["waits", "advance"])
def test_direct_set_recomp_audio_follows_the_shown_frames(backend: OnlineBackend,
                                                           dolphin: Callable[..., DolphinInstance],
                                                           gpu_backend: str, variant: str, rerun_audio: str,
                                                           monkeypatch: pytest.MonkeyPatch) -> None:
    """The audio clock waits for rollback re-runs on an EmissaryRecomp, as on Dolphin (CoreTiming's
    SetRollbackAudioWaits; the recomp's AI DMA, hle_stubs.h Audio_HLE_SetRollbackWaits): a three-game Direct set
    over bad_wifi (a rollback every few frames), a recomp against Dolphin or against a recomp. Per match, each recomp's
    `recomp audio` line must show its audio played for the shown timeline only (100% +- 1% of it: the timeline less
    the re-runs and load waits), the blocks it held for re-runs as long as the re-runs (+-5%), next to none played
    while a re-run ran (under 10% of the re-runs' blocks), and its output queue dropping under 1% of its blocks.
    `advance` (PPR_GPRB_RESIM_AUDIO=advance on the recomps: the waits off, the audio as it was before them) is the
    A side: the re-runs' audio played too, at once, so the audio ran ahead of the shown timeline by the re-runs. The
    recomps' sound goes to run/artifacts/game-bridge/recomp-audio-<variant>-<rerun_audio>/: <instance>-ai-set.wav
    (WIICOMPILED_AUDIO_DUMP: what the AI DMA sent to the output) and <instance>-heard-set.wav
    (WIICOMPILED_AUDIO_DUMP_OUTPUT: what the output queue took, as it was played)."""
    out = ARTIFACTS / f"recomp-audio-{variant}-{rerun_audio}"
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True, exist_ok=True)
    rep: dict[str, Any] = {}
    games: list[Game] = []

    def body(factory: Callable[..., DolphinInstance]) -> None:
        sims, inis = _p2p_through_netsim("bad_wifi")
        env: list[dict[str, str] | None] = []
        for name in ("game-a", "game-b"):
            e: dict[str, str] | None = None
            if wants_recomp(name):
                e = {"WIICOMPILED_AUDIO_DUMP": str(out / f"{name}-ai.pcm"),
                     "WIICOMPILED_AUDIO_DUMP_OUTPUT": str(out / f"{name}-heard.pcm")}
                if rerun_audio == "advance":
                    e["PPR_GPRB_RESIM_AUDIO"] = "advance"
            env.append(e)
        try:
            a, b, ua, ub = _connected_direct(backend, factory, gpu_backend, f"recomp-audio-{rerun_audio}",
                                             ("aura", "audi"), stocks=5, dolphin_ini=inis, env=(env[0], env[1]))
            games.extend((a, b))
            rep.update(online_set.play_set([a, b], games=3, mode="direct"))
            for g in (a, b):
                g.c.mm_cancel()
        finally:
            for sim in sims:
                sim.stop()

    crossplay.run(variant, "b$", "[ab]$", monkeypatch, backend, dolphin, body)
    from ppharness.recomp import RecompInstance
    lines = {g.inst.name: recomp_audio(g) for g in games if isinstance(g.inst, RecompInstance)}
    wavs = {}
    for pcm in sorted(out.glob("*.pcm")):
        # (The dump is flushed per block; the recomp may still be running: the copy is what it played so far.)
        copy = out / f"{pcm.stem}-set.pcm"
        shutil.copyfile(pcm, copy)
        wavs[pcm.stem] = str(_pcm_to_wav(copy))
    (out / "audio.json").write_text(json.dumps({"variant": variant, "rerun_audio": rerun_audio, "audio": lines,
                                                "rollbacks": [g["rollbacks"] for g in rep["games"]],
                                                "wav": wavs}, indent=1))
    problems = []
    for name, ls in lines.items():
        for i, l in enumerate(ls):
            print(f"{name} match {i + 1}: {l}", flush=True)
        if len(ls) < 3:
            problems.append(f"{name}: {len(ls)} recomp audio lines for 3 games")
        reruns = sum(l["reruns_s"] for l in ls)
        if reruns < 1.0:
            problems.append(f"{name}: only {reruns:.2f} s of re-runs over the set: too few rollbacks to tell")
        for i, l in enumerate(ls):
            rerun_blocks = l["reruns_s"] / AUDIO_BLOCK_S
            if rerun_audio == "waits":
                if abs(l["percent"] - 100) > 1.0:
                    problems.append(f"{name} match {i + 1}: audio {l['percent']:.2f}% of the shown timeline")
                if abs(l["held_s"] - l["reruns_s"]) > max(0.05 * l["reruns_s"], 0.05):
                    problems.append(f"{name} match {i + 1}: held {l['held_s']:.3f} s for {l['reruns_s']:.3f} s of re-runs")
                if l["played_in_reruns"] > 0.1 * rerun_blocks + 2:
                    problems.append(f"{name} match {i + 1}: {l['played_in_reruns']} blocks played during re-runs "
                                    f"({rerun_blocks:.0f} blocks of re-runs)")
                if l["dropped"] > 0.01 * l["offered"]:
                    problems.append(f"{name} match {i + 1}: the output queue dropped {l['dropped']} of {l['offered']}")
            else:
                if l["held"] or l["load_held"]:
                    problems.append(f"{name} match {i + 1}: held {l['held']} + {l['load_held']} blocks with the waits off")
                if l["played_in_reruns"] < 0.8 * rerun_blocks:
                    problems.append(f"{name} match {i + 1}: {l['played_in_reruns']} blocks during {rerun_blocks:.0f} of re-runs")
                if l["reruns_s"] > 0.2 and l["percent"] < 100 + 50 * l["reruns_s"] / max(l["shown_s"], 1):
                    problems.append(f"{name} match {i + 1}: audio {l['percent']:.2f}% of the shown timeline "
                                    f"with {l['reruns_s']:.2f} s of re-runs played")
    assert lines, "no recomp played"
    assert not problems, problems


@pytest.mark.slow
def test_opponent_leaves_in_the_middle_of_a_game(backend: OnlineBackend,
                                                  dolphin: Callable[..., DolphinInstance],
                                                  gpu_backend: str) -> None:
    """Slippi's disconnect flow (backend-design 5.6) in a match: the opponent closes Dolphin; after
    the silence limit (7.2 s at delay 2) the remaining game plays the error sound, draws
    DISCONNECTED in red at the top of its HUD with the game's own font (Dolphin's OSD message is
    not used), ends the game LRAS-style after 90 frames (the pause screen's quit: no "GAME!", no
    contest) and goes straight back to its online CSS, where the next GET_MATCH_STATE reads
    IDLE: the idle prompt, no error, the character still selected."""
    a, b, ua, ub = _connected_direct(backend, dolphin, gpu_backend, "gameplay-leave", ("kate", "liam"),
                                     stocks=4)
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)), 240,
                    "the match to run on both")
    a.steps("wait 300")
    t0 = time.monotonic()
    b.inst.kill()
    _wait(lambda: online_set.gstatus(a.c)["disconnected"], 15, "the drop", interval=0.05)
    dropped = time.monotonic() - t0
    assert 6.5 < dropped < 9.5, dropped
    # The game draws the text on the frame it sees the drop and keeps it until the scene ends.
    _wait(lambda: online_set.local(a.c)["hud_disconnected"] == 1, 5, "DISCONNECTED in the HUD",
          interval=0.05)
    f0 = a.c.status().frame
    a.shot("01-dropped-in-match")
    # The end: the match's info operator gets the pause screen's quit (0x30) and "stop" (0x40) in
    # its flags (scMelee+0x68 -> stOperatorInfoMelee, +0x11B) 90 frames later, so the match ends
    # without "GAME!".
    def quit_flags() -> int | None:
        u = a.c.read_u32
        if online_set.scene(a.c) != "scMelee":
            return None
        oi = u(u(u(0x805A0060) + 4) + 0x68)
        return a.c.read_mem(oi + 0x11B, 1)[0]
    flags = _wait(lambda: (lambda f: f if f is not None and f & 0x70 == 0x70 else None)(quit_flags()),
                  10, "the LRAS-type end", interval=0.02)
    f1 = a.c.status().frame
    a.shot("02-ending-no-game")
    _wait(lambda: online_set.scene(a.c) != "scMelee", 10, "the match to end", interval=0.05)
    f2 = a.c.status().frame
    _wait(lambda: online_set.scene(a.c) == online_set.CSS, 60, "back on the CSS")
    _wait(lambda: a.c.mm_status()["state"] == "idle", 30, "idle")
    a.steps("wait 60")
    a.shot("03-back-on-css-idle")
    assert a.debug_scratch()[10] & 0x30000 == 0x30000   # the error sound, the game ended
    assert not a.locked()
    lo = ppom.read_local(a.c, ppom.find_block(a.c))
    assert lo["disconnected"] == 1 and lo["state"] == 0, lo
    # Dolphin's red OSD message stood in only if the game had not shown the text itself.
    assert a.bridge().get("osd_disconnects", 0) == 0, a.bridge()
    online_set.check_css_remembers(a, a.panel, "after the disconnect")
    print(f"drop after {dropped:.2f} s; end requested {f1 - f0} frames after the text "
          f"(flags {flags:#x}); scMelee left {f2 - f0} frames after it")
    assert f1 - f0 < 140 and f2 - f0 < 200, (f0, f1, f2)


def _p2p_through_netsim(preset: str | LinkProfile | NetProfile) -> tuple[list[NetSim], tuple[dict[str, Any], dict[str, Any]]]:
    """Both games' P2P traffic through one netsim relay (the matchmaking server hands out real
    addresses). Both games are on 127.0.0.1, so each takes the other's LAN address (Slippi's
    rule for the same external IP); they announce loopback aliases instead ([Online] ForceLanIP /
    LanIP, with fixed netplay ports), and the relay owns both aliases (NetSim upstream_bind /
    client), so every packet between them crosses it and arrives from the address its receiver
    knows the sender by (the gameplay session takes packets only from its peer's address)."""
    ports = []
    for _ in range(2):
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as probe:
            probe.bind(("127.0.0.1", 0))
            ports.append(probe.getsockname()[1])
    aliases = ("127.0.0.2", "127.0.0.3")
    sim = NetSim(("127.0.0.1", ports[1]), (aliases[1], ports[1]), preset, seed="p2p",
                 upstream_bind=(aliases[0], ports[0]), client=("127.0.0.1", ports[0])).start()
    inis = [{"Online": {"ForceNetplayPort": True, "NetplayPort": ports[i], "ForceLanIP": True,
                        "LanIP": aliases[i]}} for i in range(2)]
    return [sim], (inis[0], inis[1])


def test_direct_match_on_a_path_that_drops_ip_fragments(backend: OnlineBackend,
                                                        dolphin: Callable[..., DolphinInstance],
                                                        gpu_backend: str) -> None:
    """Some players' routers or ISPs drop IP fragments (prod 2026-10-13: every game one player
    hosted against such a player froze for 15 s at the barrier and ended "peer timed out"; the
    games that player hosted worked). At the barrier the host's state message carries its sync
    block and task order, about 5.5 KB: one UDP datagram over the 1500-byte MTU goes as IP
    fragments, so the joiner heard nothing from the host from the barrier on, dropped it after
    7.2 s of silence, and the host dropped the joiner 7.2 s later. Here the P2P traffic goes
    through netsim with max_datagram 1472 (what a 1500-byte MTU carries unfragmented): the
    match starts on both and no datagram is dropped for its size, as the session splits a
    control message that would be fragmented into datagrams that are not."""
    sims, inis = _p2p_through_netsim(LinkProfile(max_datagram=1472))
    try:
        a, b, _, _ = _connected_direct(backend, dolphin, gpu_backend, "gameplay-no-fragments",
                                       ("otis", "pia"), dolphin_ini=inis)
        try:
            online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running"
                                        for g in (a, b)), 120, "the match to run on both")
        finally:
            print(sims[0].format_stats())
            for g in (a, b):
                st = online_set.gstatus(g.c)
                print(g.name, st["phase"], st.get("error"), st.get("end_reason"))
        a.steps("wait 120")
        assert all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b))
        stats = sims[0].stats()
        assert all(stats[d]["dropped_by_reason"].get("fragment", 0) == 0 for d in ("up", "down")),             sims[0].format_stats()
        # The host's state did need splitting (else this would pass without the fix).
        split = [m.group(0) for g in (a, b) for m in re.finditer(
            r"our state message is \d+ bytes: sent as \d+ datagrams of at most \d+",
            (g.inst.user_dir / "Logs" / "dolphin.log").read_text(errors="replace"))]
        print(split)
        assert split, "no state message was split"
        for g in (a, b):
            g.c.mm_cancel()
    finally:
        for sim in sims:
            sim.stop()


def test_direct_match_on_a_path_that_passes_only_two_datagrams_of_a_burst(
        backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """Bug report #336 (2026-11-24): every game one player hosted against far players ended at
    the barrier "peer timed out", while the games they joined, and those they hosted for a
    nearby friend, worked. At the barrier the host's state is 4-6 'F' pieces sent back to back,
    and none of its copies reached those joiners whole (1-2 piece messages did), so the joiner
    dropped the host 7.2 s after the host got there: a copy was lost with any of its pieces.
    Here netsim passes only the first two datagrams of 500 bytes or more of a back-to-back train
    (train_pass 2, both ways; the pieces are at most PeerData::SMALL_DATAGRAM, 548 bytes, between
    builds that take them, bug report #574): the match starts on both, as the joiner puts the
    host's state together from the pieces of several copies (one id while the text stays the
    same, each copy starting a piece further on)."""
    sims, inis = _p2p_through_netsim(LinkProfile(train_pass=2, train_min_size=500))
    try:
        a, b, _, _ = _connected_direct(backend, dolphin, gpu_backend, "gameplay-burst-train",
                                       ("otis", "pia"), dolphin_ini=inis)
        try:
            online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running"
                                        for g in (a, b)), 120, "the match to run on both")
        finally:
            print(sims[0].format_stats())
            for g in (a, b):
                st = online_set.gstatus(g.c)
                print(g.name, st["phase"], st.get("error"), st.get("end_reason"))
        a.steps("wait 120")
        assert all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b))
        # The path did drop pieces (else this would pass without the fix).
        stats = sims[0].stats()
        assert sum(stats[d]["dropped_by_reason"].get("train", 0) for d in ("up", "down")) > 0, \
            sims[0].format_stats()
        for g in (a, b):
            g.c.mm_cancel()
    finally:
        for sim in sims:
            sim.stop()


def test_a_player_whose_messages_come_whole_late_is_not_dropped(
        backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """Bug report #731 (2026-12-15, the same two players as #336 and #574, 380 ms apart): after
    game 1, most of a room's games ended 7 s after the barrier: the joiner dropped the host for
    7.2 s without a whole message, though the host sent its state every 50 ms and its pieces and
    pings kept coming (the host's barrier message came whole after 2.6-4.7 s in the games that
    did start). A player is now dropped for silence only when nothing at all comes from it. Here
    netsim drops every datagram of 500 bytes or more, both ways, for 12 s from game 1's stage
    pick: no state message comes whole meanwhile (each takes two pieces or more, the first of 548
    bytes), while pings and the shorter pieces pass. Neither game drops the other (each logs that
    it is still waiting on a player whose datagrams come), and the match runs once it is over."""
    sims, inis = _p2p_through_netsim(LinkProfile())
    try:
        a, b, _, _ = _connected_direct(backend, dolphin, gpu_backend, "gameplay-whole-late",
                                       ("vida", "wren"), dolphin_ini=inis)
        sims[0].add_spike(Spike(at=sims[0].elapsed(), duration=12.0, loss=1.0, min_size=500))

        def log(g: Game) -> str:
            return (g.inst.user_dir / "Logs" / "dolphin.log").read_text(errors="replace")

        try:
            online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running"
                                        for g in (a, b)), 120, "the match to run on both")
        finally:
            print(sims[0].format_stats())
            for g in (a, b):
                st = online_set.gstatus(g.c)
                print(g.name, st["phase"], st.get("error"), st.get("end_reason"))
                print("\n".join(re.findall(r".*gprb: (?:no whole message from|nothing from) P\d.*|"
                                           r".*gprb: P\d's messages come whole again.*", log(g))))
        a.steps("wait 120")
        assert all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b))
        # The path did keep the messages from coming whole for longer than the silence timeout.
        stats = sims[0].stats()
        assert sum(stats[d]["dropped_by_reason"].get("spike", 0) for d in ("up", "down")) > 0, \
            sims[0].format_stats()
        texts = [log(g) for g in (a, b)]
        assert any(re.search(r"gprb: no whole message from P\d for \d+ ms, but \d+ datagrams from "
                             r"it.*: still waiting on it", t) for t in texts), "no game waited"
        assert not any(re.search(r"gprb: nothing from P\d for", t) for t in texts)
        for g in (a, b):
            g.c.mm_cancel()
    finally:
        for sim in sims:
            sim.stop()


_PEER_WAIT = re.compile(r"gprb: waited (\d+) ms at frame (\d+) for the other players' inputs; "
                        r"nothing came for up to: P(\d) (\S*) (\d+) ms")


def test_a_wait_for_inputs_names_the_silent_player(backend: OnlineBackend,
                                                   dolphin: Callable[..., DolphinInstance],
                                                   gpu_backend: str) -> None:
    """Bug report #126: three players' games froze together for 5.5 s near the end of a game,
    each one waiting for the others' inputs, and no log said whose packets had stopped. A wait
    of 500 ms or more now logs how long each other player sent nothing. Here a's packets to b
    are dropped for 3 s mid-match (b's still reach a): b waits on a silent a (the whole outage);
    a waits too, once b stops advancing, but b's packets keep coming, so a's line has b silent
    for only a fraction of it. The match plays on afterwards."""
    sims, inis = _p2p_through_netsim(LinkProfile())
    try:
        a, b, _, _ = _connected_direct(backend, dolphin, gpu_backend, "gameplay-wait-names",
                                       ("ruth", "saul"), dolphin_ini=inis)
        online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running"
                                    for g in (a, b)), 120, "the match to run on both")
        a.steps("wait 300")
        # NetSim's "up" is its client's (a's) packets to b.
        sims[0].add_spike(Spike(at=sims[0].elapsed() + 0.2, duration=3.0, loss=1.0, direction="up"))
        time.sleep(3.2)
        a.steps("wait 300")
        assert all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b))

        def waits(g: Game) -> list[tuple[int, int, int]]:
            text = (g.inst.user_dir / "Logs" / "dolphin.log").read_text(errors="replace")
            return [(int(m[1]), int(m[3]), int(m[5])) for m in _PEER_WAIT.finditer(text)]

        wa, wb = waits(a), waits(b)
        print("a:", wa, "\nb:", wb, "\n", sims[0].format_stats())
        # b: about 3 s of waits (2 s at most each), a silent for most of them.
        assert sum(ms for ms, _, _ in wb) > 2500, wb
        assert max(silent for _, _, silent in wb) > 2500, wb
        # a: waited as well, while b was not silent for long.
        assert sum(ms for ms, _, _ in wa) > 1500, wa
        assert max(silent for _, _, silent in wa) < 1000, wa
        for g in (a, b):
            g.c.mm_cancel()
    finally:
        for sim in sims:
            sim.stop()


@pytest.mark.parametrize("drops", ["both", "one", "never"])
def test_direct_on_a_network_that_drops_marked_packets(backend: OnlineBackend,
                                                       dolphin: Callable[..., DolphinInstance],
                                                       gpu_backend: str, drops: str) -> None:
    """Bug report #578: two players who each played others had every Direct and room game between
    them end "nothing from P2 in 20000 ms since the session began", though their matchmaking
    connect had just worked both ways in 80 ms. A session's datagrams carry the voice mark
    (Online/MatchQoS.h; DSCP 56 from Windows) and the connect's do not, so a network that drops
    marked packets looks exactly like that. Now a session whose other player is not heard, or has
    answered none of its pings, 3 s in sends unmarked from then on. PPR_GPRB_TEST_DROP_MARKED
    drops what a game sends while it is marked: "both" on both games (neither hears the other),
    "one" on game b only (b hears a, but a never hears b, so b's pings go unanswered). The match
    plays. "never": nothing either session sends arrives (PPR_GPRB_TEST_BLOCK_PORTS), and the
    line that gives up after 20 s says what did come from the other player (nothing) and that
    our packets went unmarked."""
    mark = {"PPR_GPRB_TEST_DROP_MARKED": "1"}
    env = {"both": (mark, mark), "one": (None, mark),
           "never": ({"PPR_GPRB_TEST_BLOCK_PORTS": "12"}, {"PPR_GPRB_TEST_BLOCK_PORTS": "12"})}[drops]
    a, b, _, _ = _connected_direct(backend, dolphin, gpu_backend, f"gameplay-drop-marked-{drops}",
                                   ("tess", "ugo"), env=env, pick_game_1=drops != "never")

    def log(g: Game) -> str:
        return (g.inst.user_dir / "Logs" / "dolphin.log").read_text(errors="replace")

    if drops == "never":
        online_set.wait(lambda: all(re.search(r"gprb: nothing from P\d in 20000 ms", log(g))
                                    for g in (a, b)), 60, "both sessions to give up")
        for g in (a, b):
            line = re.search(r"gprb: nothing from P\d in 20000 ms.*", log(g))[0]
            print(g.name, line)
            assert re.search(r"from P\d at \S+: 0 datagrams, 0 of them pieces, the largest 0 bytes, "
                             r"0 answers to our pings", line), line
            assert "our packets unmarked since 3000 ms in" in line, line
        return
    try:
        online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running"
                                    for g in (a, b)), 120, "the match to run on both")
    finally:
        for g in (a, b):
            st = online_set.gstatus(g.c)
            print(g.name, st["phase"], st.get("error"), st.get("end_reason"))
            print("\n".join(re.findall(r".*gprb: (?:peer .* heard|\d+ ms into the session).*", log(g))))
    a.steps("wait 120")
    assert all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b))
    # Each game that dropped its marked packets went unmarked 3 s in, and was heard only then.
    for g in ((a, b) if drops == "both" else (b,)):
        text = log(g)
        assert re.search(r"gprb: 3000 ms into the session, P\d \((?:not heard|none of our pings "
                         r"answered)\): our packets go unmarked", text), g.name
    heard = re.search(r"gprb: peer \S+ \(\S+, P\d\) heard, (\d+) ms into the session(.*)", log(a))
    assert heard and int(heard[1]) >= 3000 and "unmarked" in heard[2], heard and heard[0]
    for g in (a, b):
        g.c.mm_cancel()


def test_direct_on_a_network_that_drops_marked_packets_from_the_countdown(
        backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """Bug report #770: every game of one player crawled through the countdown at a few frames a
    second, waiting up to 5.6 s at a time for the host's countdown buttons, though the lobby's
    messages and pings had come through at once (so the session kept its voice mark). Now a wait
    of 0.5 s for the countdown's buttons or the match's inputs turns the mark off for the rest of
    the session. PPR_GPRB_TEST_DROP_MARKED=2 on both games drops what a game sends while it is
    marked, from the countdown on: the 3 s check passes (each heard the other), the countdown's
    first wait unmarks both, and the match plays. The wait's line says which way the buttons
    stalled."""
    mark = {"PPR_GPRB_TEST_DROP_MARKED": "2"}
    a, b, _, _ = _connected_direct(backend, dolphin, gpu_backend, "gameplay-drop-marked-countdown",
                                   ("vera", "wade"), env=(mark, mark))

    def log(g: Game) -> str:
        return (g.inst.user_dir / "Logs" / "dolphin.log").read_text(errors="replace")

    try:
        online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running"
                                    for g in (a, b)), 120, "the match to run on both")
    finally:
        for g in (a, b):
            st = online_set.gstatus(g.c)
            print(g.name, st["phase"], st.get("error"), st.get("end_reason"))
            print("\n".join(re.findall(r".*gprb: (?:countdown input|waited|\d+ ms into the "
                                       r"session).*", log(g))))
    a.steps("wait 120")
    assert all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b))
    for g in (a, b):
        text = log(g)
        assert not re.search(r"gprb: 3000 ms into the session", text), g.name
        assert re.search(r"gprb: waited \d+ ms for the countdown's buttons for game frame \d+: our "
                         r"packets go unmarked", text), g.name
    waits = [m for g in (a, b) for m in re.findall(r"gprb: countdown input for game frame \d+ "
                                                   r"waited \S+ ms; agreed to frame .*", log(g))]
    assert waits and all(re.search(r"; P\d \S+(?: \(host\))?: its own to \S+, nothing came for up "
                                   r"to \d+ ms, from it \d+ GekkoNet datagrams and \d+ others, to "
                                   r"it \d+ and \d+, round trip", w) for w in waits), waits
    for g in (a, b):
        g.c.mm_cancel()


def test_direct_countdown_on_a_line_that_queues_above_a_packet_rate(
        backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """Bug report #817 (and #770, #797, all three on AT&T): nearly every Unranked game of one
    player stopped in the countdown, mostly on the "3". The round trip was a normal 46-170 ms at
    the connect and climbed to 3 s within seconds of the countdown, while the other player's
    packets kept coming on time: what this player sent queued on the way out. Matches themselves
    played (about 60 datagrams a second each way), but in a countdown wait the session sent the
    other player about 143 a second: its countdown buttons again every 10 ms and its unchanged
    state message, 2 datagrams, every 50 ms. Now the countdown resends every 50 ms and the state
    goes there as in a match (when it changes, else every 0.5 s). Here game A's datagrams to B
    pass a line that carries 90 a second whatever their size and queues the rest for up to 4 s:
    the countdown runs without a wait of a second or more and the match plays."""
    line = NetProfile(up=LinkProfile(rate_pps=90, queue_ms=4000), name="pps-90-up")
    sims, inis = _p2p_through_netsim(line)

    def log(g: Game) -> str:
        return (g.inst.user_dir / "Logs" / "dolphin.log").read_text(errors="replace")

    try:
        a, b, _, _ = _connected_direct(backend, dolphin, gpu_backend, "gameplay-pps-line",
                                       ("rhea", "sami"), dolphin_ini=inis)
        try:
            online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running"
                                        for g in (a, b)), 90, "the match to run on both")
        finally:
            print(sims[0].format_stats())
            for g in (a, b):
                st = online_set.gstatus(g.c)
                print(g.name, st["phase"], st.get("error"), st.get("end_reason"))
                print("\n".join(re.findall(r".*gprb: (?:countdown input|input delay|GekkoNet "
                                           r"handshake|start barrier passed).*", log(g))))
        a.steps("wait 120")
        assert all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b))
        long_waits = [m.group(0) for g in (a, b) for m in re.finditer(
            r"gprb: countdown input for game frame \d+ waited (\d{4,}\.\d) ms.*", log(g))]
        assert not long_waits, long_waits
        for g in (a, b):
            g.c.mm_cancel()
    finally:
        for sim in sims:
            sim.stop()


@pytest.mark.slow
@pytest.mark.parametrize("preset", ["lan", "bad_wifi"])
def test_pause_quit_in_a_direct_match(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                      gpu_backend: str, preset: str) -> None:
    """Direct allows the real pause: one player pauses and quits with L+R+A+START in the middle of
    a game under rollback while the other keeps moving. Brawl tears the match down 4 frames after
    its quit, and under latency the other game rolled back across that teardown and hung in the
    match for good (frozen on the stage) while the quitter went back to the CSS. Now the plugin
    holds the quit on the pause screen until the rollback session has ended on it (on the same
    frame on both), then the match ends (no contest) and both games go back to the online CSS,
    still connected, at the next game. `bad_wifi`: the P2P traffic goes through netsim
    (_p2p_through_netsim), so both games roll back through the pause and the quit.
    Screenshots: run/artifacts/game-bridge/gameplay-lras-<preset>/."""
    sims, inis = _p2p_through_netsim(preset) if preset != "lan" else ([], (None, None))
    try:
        _pause_quit(backend, dolphin, gpu_backend, preset, inis)
    finally:
        for sim in sims:
            sim.stop()


@pytest.mark.slow
@pytest.mark.parametrize("preset", ["lan", "bad_wifi"])
def test_desync_ends_the_game_on_both(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                      gpu_backend: str, preset: str) -> None:
    """The two machines' game states come apart in the middle of a game (here: A's P1 damage
    changed on A only). Before, the session only logged the desync and played on: the machines
    showed different games, and when one reached game set the other waited for inputs that
    never came until it dropped the peer (a real match was stuck that way). Now, as Slippi's
    hard desync: the first desync GekkoNet reports ends the game on both machines (the finder
    also tells the peer), each plays the error sound and shows DESYNC DETECTED, the game ends
    without "GAME!" and with no winner, and both go back to the CSS, still connected, at the
    next game. Screenshots: run/artifacts/game-bridge/gameplay-desync-<preset>/."""
    sims, inis = _p2p_through_netsim(preset) if preset != "lan" else ([], (None, None))
    try:
        _desync(backend, dolphin, gpu_backend, preset, inis)
    finally:
        for sim in sims:
            sim.stop()


SNAPSHOT_REFUSED = 0x20000000   # debug scratch[10]: the plugin refused IfPhoto's snapshot


def _log(g: Game) -> str:
    return (g.inst.user_dir / "Logs" / "dolphin.log").read_text(errors="replace")


@pytest.mark.slow
def test_pause_snapshot_is_off_online(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                      gpu_backend: str) -> None:
    """Bug report #53 (CISS#598, "screenshot crashes the game"): Z on the pause screen takes
    Brawl's snapshot ("SE Snapshot if_photo.cpp"), which reads the NAND album (collect.vff) and
    encodes the picture outside the rollback set. Under latency the machine that rolled back
    across the snapshot's frame never reached another frame, and its peer dropped it. Online the
    plugin refuses the snapshot on both machines (the same frame, no sound): here, through netsim's
    bad_wifi, A pauses and presses Z while B keeps moving. Neither logs the snapshot or touches
    the album, both sessions run on with no checksum mismatch, and after the unpause the game goes
    on. Screenshots: run/artifacts/game-bridge/gameplay-snapshot/."""
    sims, inis = _p2p_through_netsim("bad_wifi")
    try:
        a, b, _, _ = _connected_direct(backend, dolphin, gpu_backend, "gameplay-snapshot",
                                       ("snap", "shot"), stocks=4, dolphin_ini=inis)
        online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)),
                        240, "the match to run on both")
        walk = [PadInput(main=(40, 128), hold=7), PadInput(main=(216, 128), hold=7)]
        b.c.pad_script(0, walk * 120)
        a.steps("wait 240")
        # The boot reads the album too: only what is logged from the pause on counts.
        marks = [len(_log(g)) for g in (a, b)]
        a.steps("tap START 8", "wait 60")
        a.steps("tap Z 8", "wait 30", "tap Z 8", "wait 120")
        for g in (a, b):
            g.shot("01-paused-after-z")
        frames = [online_set.gstatus(g.c)["current_frame"] for g in (a, b)]
        a.steps("tap START 8")
        a.c.pad_script(0, walk * 30)
        a.steps("wait 360")
        for g in (a, b):
            g.shot("02-unpaused")
        ends = [online_set.gstatus(g.c) for g in (a, b)]
        print("frames", frames, [s["current_frame"] for s in ends], "rollbacks", [s["rollbacks"] for s in ends])
        for g, st, f, mark in zip((a, b), ends, frames, marks):
            assert st["phase"] == "running", (g.name, st["phase"], st.get("error"), st.get("end_reason"))
            assert st["current_frame"] > f + 240, (g.name, f, st["current_frame"])
            assert st["rollbacks"] > 0, (g.name, st["rollbacks"])
            # Z reached IfPhoto on both machines, and the plugin refused the snapshot there.
            assert g.debug_scratch()[10] & SNAPSHOT_REFUSED, (g.name, hex(g.debug_scratch()[10]))
            log = _log(g)[mark:]
            assert "SE Snapshot" not in log and "collect.vff" not in log, g.name
        ck = _confirmed_checksums(a, b)
        print(ck)
        assert ck["mismatches"] == 0 and ck["compared"] > 300, ck
        for g in (a, b):
            g.c.mm_cancel()
    finally:
        for sim in sims:
            sim.stop()


MTRAND_SEED = 0x805A00BC   # g_mtRand's seed (LCG s * 0x41C64E6D + 0x3039, 31 bits)
RNG_CALL = re.compile(r"gprb rng frame (\d+) #(\d+): (\S+) state ([0-9a-f]{8}) lr ((?:[0-9a-f]{8}(?: < )?)+)")


def _rng_block(g: Game) -> tuple[int, dict[int, list[tuple[str, str, str]]]]:
    """The desync's mtRand calls from the instance's log: the desync frame and, per frame, the
    calls (generator, state before, callers)."""
    text = (g.inst.user_dir / "Logs" / "dolphin.log").read_text(errors="replace")
    m = re.search(r"gprb rng calls before the desync at frame (\d+)", text)
    assert m, f"{g.name}: no rng calls logged for the desync"
    frames: dict[int, list[tuple[str, str, str]]] = {}
    for c in RNG_CALL.finditer(text[m.end():]):
        frames.setdefault(int(c.group(1)), []).append((c.group(3), c.group(4), c.group(5).strip()))
    return int(m.group(1)), frames


@pytest.mark.slow
def test_desync_logs_each_machines_rng_calls(backend: OnlineBackend,
                                             dolphin: Callable[..., DolphinInstance],
                                             gpu_backend: str) -> None:
    """At a desync each machine logs the mtRand calls (generator, seed before, callers) of the
    desync frame and the 3 frames before it, so that a player's bug report names the code that
    drew numbers on one machine only (prod bug #50, 2026-10-18: Drsmsh's machine made 12 more
    g_mtRand draws than Greg's in one frame of Din's Fire, and nothing in his log said which code
    made them). Here A's g_mtRand is moved 12 draws ahead on A only: both logs have the block for
    the same frame, its earlier frames are the same calls on both, and at the desync frame A's
    seeds are B's 12 draws later."""
    a, b, ua, ub = _connected_direct(backend, dolphin, gpu_backend, "gameplay-desync-rng",
                                     ("rhea", "seth"), stocks=4)
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)), 240,
                    "the match to run on both")
    walk = [PadInput(main=(40, 128), hold=7), PadInput(main=(216, 128), hold=7)]
    b.c.pad_script(0, walk * 80)
    a.steps("wait 240")
    assert all(not online_set.gstatus(g.c)["desyncs_detected"] for g in (a, b))
    def step(s: int, n: int) -> int:
        for _ in range(n):
            s = (s * 0x41C64E6D + 0x3039) & 0x7FFFFFFF
        return s
    # (Again until GekkoNet sees it: a rollback may load a state from before the write.)
    for _ in range(6):
        seed = struct.unpack(">I", a.c.read_mem(MTRAND_SEED, 4))[0]
        a.c.write_mem(MTRAND_SEED, struct.pack(">I", step(seed, 12)))
        a.steps("wait 30")
        if online_set.gstatus(a.c)["desyncs_detected"]:
            break
    online_set.wait(lambda: all(g.debug_scratch()[10] & 0x100000 for g in (a, b)), 30,
                    "DESYNC DETECTED on both")
    online_set.wait(lambda: all(online_set.scene(g.c) == online_set.CSS for g in (a, b)), 45,
                    "both back on the CSS")
    (fa, ca), (fb, cb) = _rng_block(a), _rng_block(b)
    print("desync frames", fa, fb, "calls per frame", {f: len(v) for f, v in ca.items()},
          {f: len(v) for f, v in cb.items()})
    assert fa == fb, (fa, fb)
    assert sorted(ca) == sorted(cb) == list(range(max(fa - 3, 0), fa + 1)), (sorted(ca), sorted(cb))
    for f in range(max(fa - 3, 0), fa):
        assert ca[f] == cb[f], (f, ca[f], cb[f])   # before the change: the same calls on both
    assert ca[fa] and cb[fa], "the desync frame drew numbers"
    assert "mtRand" in {c[0] for c in ca[fa] + cb[fa]}
    assert all(len(c[2].split(" < ")) == 6 and int(c[2].split(" < ")[1], 16) for c in ca[fa] + cb[fa])
    assert [c[2] for c in ca[fa]] == [c[2] for c in cb[fa]], "the same code drew on both"
    # The write landed before one of the frame's draws (A's seeds from there on are B's 12 n draws
    # later) or after its last one (the same calls; the frame's end state differs).
    sa = [int(c[1], 16) for c in ca[fa] if c[0] == "mtRand"]
    sb = [int(c[1], 16) for c in cb[fa] if c[0] == "mtRand"]
    later = [i for i, (x, y) in enumerate(zip(sa, sb)) if x != y]
    if later:
        i = later[0]
        assert any(sa[i] == step(sb[i], 12 * n) for n in range(1, 7)), (f"{sa[i]:08x}", f"{sb[i]:08x}")
    print("A's seeds differ from call", later[0] if later else "none (after the last draw)")
    # Each log also has the other machine's parts of the frame and its rng calls (the desync
    # message's "p", bug #192: the log of the machine that kept to the inputs could not say what
    # the other one computed). A's g_mtRand is 12 n draws ahead of B's: B's log says so of A, A's
    # log the other way round, and the peer's calls of the frames before are the log's own.
    ahead = {}
    for g, own in ((a, ca), (b, cb)):
        text = (g.inst.user_dir / "Logs" / "dolphin.log").read_text(errors="replace")
        assert re.search(rf"gprb: P\d's parts of frame {fa}: rng [0-9a-f]{{8}} ", text), \
            f"{g.name}: no peer parts logged"
        m = re.search(r"gprb: P\d's mtRand is (\d+) draws (ahead of|behind) ours", text)
        assert m, f"{g.name}: no mtRand distance logged"
        assert int(m.group(1)) % 12 == 0 and int(m.group(1)) > 0, m.group(0)
        ahead[g.name] = m.group(2)
        assert re.search(rf"gprb: P\d's rng calls before the desync at frame {fa}:", text)
        peer = {}
        for c in re.finditer(r"gprb: P\d's rng frame (\d+) #\d+: (\S+) state ([0-9a-f]{8}) lr ((?:[0-9a-f]{8}(?: < )?)+)",
                             text):
            peer.setdefault(int(c.group(1)), []).append((c.group(2), c.group(3), c.group(4).strip()))
        for f in range(max(fa - 3, 0), fa):
            assert peer.get(f) == own[f][:16], (g.name, f, peer.get(f), own[f])
    assert ahead == {a.name: "behind", b.name: "ahead of"}, ahead


def _p1_damage_addr(g: Game) -> int:
    m = B.Mem(g.c.read_mem)
    entries = m.ptr(B.FT_ENTRY_MANAGER)
    return m.chain(entries + B.FTE_OWNER, B.OWNER_DATA) + B.OWNER_DAMAGE


def _desync(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str,
            preset: str, inis: tuple[Any, Any]) -> None:
    a, b, ua, ub = _connected_direct(backend, dolphin, gpu_backend, f"gameplay-desync-{preset}",
                                     ("rosa", "sven"), stocks=4, dolphin_ini=inis)
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)), 240,
                    "the match to run on both")
    walk = [PadInput(main=(40, 128), hold=7), PadInput(main=(216, 128), hold=7)]
    b.c.pad_script(0, walk * 80)
    a.steps("wait 240")
    assert all(not online_set.gstatus(g.c)["desyncs_detected"] for g in (a, b))
    # A's P1 takes 77% on A only (a few times: a rollback may load a state from before a write).
    for _ in range(6):
        a.c.write_mem(_p1_damage_addr(a), struct.pack(">f", 77.0))
        a.steps("wait 5")
    online_set.wait(lambda: all(g.debug_scratch()[10] & 0x100000 for g in (a, b)), 30,
                    "DESYNC DETECTED on both")
    for g in (a, b):
        g.shot("01-desync-detected")
        assert online_set.local(g.c)["desynced"] == 1, (g.name, online_set.local(g.c))
    online_set.wait(lambda: all(online_set.scene(g.c) == online_set.CSS for g in (a, b)), 45,
                    "both back on the CSS")
    a.steps("wait 60")
    for g in (a, b):
        g.shot("02-back-on-css")
    ends = [online_set.gstatus(g.c) for g in (a, b)]
    print("end", [(s["end_reason"], s["desyncs_detected"], s["current_frame"]) for s in ends])
    assert [s["end_reason"] for s in ends] == ["desync", "desync"], ends
    # Each log names the fighter that differs, with the other machine's values beside its own
    # (the desync message's parts, bug #192): A's P1 has the 77% on A's side of both lines.
    for g, theirs, ours in ((a, r"(?!77 )\S+", "77"), (b, "77", r"(?!77 )\S+")):
        text = (g.inst.user_dir / "Logs" / "dolphin.log").read_text(errors="replace")
        m = re.search(rf"gprb: fighter P1 at frame \d+: P\d's instance \d+ damage {theirs} .*; "
                      rf"ours instance \d+ damage {ours} ", text)
        assert m, f"{g.name}: no fighter P1 line with the 77% on A's side"
        print(g.name, m.group(0))
    for g in (a, b):
        # No "GAME!": the plugin ended the match itself (0x20000), after DESYNC DETECTED.
        assert g.debug_scratch()[10] & 0x120000 == 0x120000, hex(g.debug_scratch()[10])
        st = online_set.gstatus(g.c)
        assert st["phase"] == "connected" and not st["disconnected"], (g.name, st["phase"], st.get("error"))
        lo, se = online_set.local(g.c), online_set.session(g.c)
        assert lo["state"] == 2 and not lo["disconnected"] and not lo["desynced"], (g.name, lo)
        assert se["game"] == 2 and se["last_winner"] == 0xFF, (g.name, se)
        assert g.bridge().get("osd_disconnects", 0) == 0, g.bridge()


def _pause_quit(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str,
                preset: str, inis: tuple[Any, Any]) -> None:
    a, b, ua, ub = _connected_direct(backend, dolphin, gpu_backend, f"gameplay-lras-{preset}",
                                     ("mona", "nell"), stocks=4, dolphin_ini=inis)
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)), 240,
                    "the match to run on both")
    # The players' handicap: none, but Brawl Minus's code reads it as their input buffer all through
    # the match, where the plugin gives everyone the 10 frames offline play starts with (100).
    buffer_build = a.c.read_u32(0x8085B784) >> 26 == 18
    assert buffer_build == (mod_adapt.MOD_FOLDER == "Minusery"), hex(a.c.read_u32(0x8085B784))
    for g in (a, b):
        sel = g.c.read_u32(g.c.read_u32(0x805A00E0) + 0x10)
        got = [int.from_bytes(g.c.read_mem(sel + 0xB8 + 0x5C * i + 0x26, 2), "big") for i in range(2)]
        assert got == [100 if buffer_build else 0] * 2, (g.name, got)
    # Both move (input changes are what the other side mispredicts), then A pauses and quits while
    # B keeps moving.
    walk = [PadInput(main=(40, 128), hold=7), PadInput(main=(216, 128), hold=7)]
    b.c.pad_script(0, walk * 80)
    a.c.pad_script(0, walk * 20)
    a.steps("wait 300")
    a.steps("tap START 8", "wait 60")
    a.shot("01-paused")
    b.shot("01-paused")
    a.steps("hold L+R+A+START 20")
    trail: list[tuple] = []
    t0 = time.monotonic()
    while time.monotonic() - t0 < 45:
        row = []
        for g in (a, b):
            try:
                st = online_set.gstatus(g.c)
                row.append((g.name, online_set.scene(g.c), st["phase"], st.get("end_reason"),
                            st.get("match_index"), st.get("current_frame")))
            except Exception as e:  # noqa: BLE001
                row.append((g.name, "error", repr(e)))
        if not trail or [r[:4] for r in trail[-1][1]] != [r[:4] for r in row]:
            trail.append((round(time.monotonic() - t0, 2), row))
            print(trail[-1])
        if all(r[1] == online_set.CSS for r in row) and time.monotonic() - t0 > 10:
            break
        time.sleep(0.25)
    for g in (a, b):
        g.shot("02-after-quit")
    assert all(online_set.scene(g.c) == online_set.CSS for g in (a, b)), trail
    ends = [online_set.gstatus(g.c) for g in (a, b)]
    print("rollbacks", [s["rollbacks"] for s in ends], "frames", [s["current_frame"] for s in ends])
    assert [s["end_reason"] for s in ends] == ["quit", "quit"], ends
    assert ends[0]["current_frame"] == ends[1]["current_frame"], [s["current_frame"] for s in ends]
    if preset != "lan":
        assert all(s["rollbacks"] > 0 for s in ends), [s["rollbacks"] for s in ends]
    for g in (a, b):
        # The plugin held the quit (0x40000) and then ended the match (0x80000).
        assert g.debug_scratch()[10] & 0xC0000 == 0xC0000, hex(g.debug_scratch()[10])
        st = online_set.gstatus(g.c)
        assert st["phase"] == "connected", (g.name, st["phase"], st.get("error"))
        lo, se = online_set.local(g.c), online_set.session(g.c)
        assert lo["state"] == 2 and not lo["disconnected"], (g.name, lo)
        assert se["game"] == 2, (g.name, se)


@pytest.mark.slow
def test_direct_from_the_game_menus_hands_off_to_netplay(
        backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """The same Direct flow with the fallback session backend (whole-machine netplay, selected
    with [Online] SessionBackend = netplay): after the match both Dolphins stop their games and
    boot P+ together under rollback. The mailbox is not serviced while netplay runs."""
    test = "direct-netplay"
    ua, ub = backend.create_user("dora", "DORA"), backend.create_user("eve", "EVE")
    a = _boot(dolphin, "game-c", backend, ua, gpu_backend, test, "netplay")
    b = _boot(dolphin, "game-d", backend, ub, gpu_backend, test, "netplay")
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("direct"), lambda: b.to_css("direct"))
    a.open_keypad()
    a.type_code(ub.connect_code)
    _searching(a, ub.connect_code)
    a.shot("05-searching")
    b.open_keypad()
    b.type_code(ua.connect_code, settle=False)

    # Both are told who they play before their games stop.
    for g, other in ((a, ub), (b, ua)):
        g.inst.wait_for_log(r"GameBridge: request \d+ GET_MATCH_STATE -> GET_MATCH_STATE "
                            r"mmState=[34] .*peer='" + re.escape(other.display_name) + "' '"
                            + re.escape(other.connect_code) + "'", timeout=60)
    sa = _wait(lambda: (lambda s: s if s["handoff"] == "started" else None)(a.c.mm_status()), 30,
               "the hand-off")
    sb = _wait(lambda: (lambda s: s if s["handoff"] == "started" else None)(b.c.mm_status()), 30,
               "the hand-off")
    assert sa["match"]["match_id"] == sb["match"]["match_id"]
    assert "matched" in backend.log_text("mm")

    def running(g: Game) -> bool:
        ns = g.c.netplay_status()
        return bool(ns.game_running and ns.rollback and ns.rollback.get("session_started"))

    _wait(lambda: running(a) and running(b), 120, "the game to boot under rollback on both")
    for g in (a, b):
        sess = g.c.mm_status()["session"]
        assert sess["backend"] == "netplay" and sess["phase"] == "running", sess
        # Booted again under netplay: the plugin is back, and the bridge leaves it alone.
        st = _wait(lambda g=g: (lambda s: s if s["found"] and s["netplay_paused"] else None)(
            g.bridge()), 60, "the bridge to find the block and pause")
        assert st["lost"] == 0
        g.inst.wait_for_log(r"Excluded the PPOM mailbox", timeout=5)
    time.sleep(2)
    for g in (a, b):
        g.shot("06-netplay-boot")
    # Leaving ends the session on both sides (the peer's game stops too), so only after the shots.
    for g in (a, b):
        g.c.mm_cancel()


def _confirmed_checksums(host: Game, join: Game) -> dict[str, Any]:
    """Both peers' confirmed-frame checksums of the running (or last) match, compared."""
    st = [online_set.gstatus(g.c) for g in (host, join)]
    limit = min(s["current_frame"] for s in st) - online_set.CONFIRM_MARGIN
    cks = [g.c.call("gprb_checksums", since=0)["rows"] for g in (host, join)]
    ma = {r[0]: r[1] for r in cks[0] if r[0] <= limit}
    mb = {r[0]: r[1] for r in cks[1] if r[0] <= limit}
    common = sorted(set(ma) & set(mb))
    bad = [f for f in common if ma[f] != mb[f]]
    return {"compared": len(common), "mismatches": len(bad), "first_mismatch": bad[0] if bad else None}


# Dolphin's own controller config (GCPadNew.ini) for player A's machine: the main stick's Up
# bound to a constant, i.e. held up whenever the harness does not drive the pad. Dolphin maps the
# controller before the game reads it (GCPad::GetStatus -> SI -> the game's pad thread -> the
# gfPadStatus slots the gameplay session sends), so a remap in Dolphin reaches both peers as that
# player's input.
# "Always Connected": the pad has no physical device (the harness's), and Dolphin reports a pad
# whose device is missing as unplugged.
STICK_UP_BY_DOLPHIN_MAPPING = {"GCPad1": {"Main Stick/Up": "1", "Options/Always Connected": "True"}}
# Dolphin evaluates controller mappings only while its input gate is open: with the render window
# focused, or with background input. Headless test instances have no focus, so A's instance takes
# background input. Nothing physical can leak in: the harness clears every pad's device and
# bindings, and the only binding is the constant above.
BACKGROUND_INPUT = {"Input": {"BackgroundInput": True}}
NOTAP_TAG = 1   # run/template-user's save: the first tag in the CSS's list, "NoTap" (tap jump off)


@pytest.mark.slow
def test_each_player_keeps_their_tag_controls(backend: OnlineBackend,
                                             dolphin: Callable[..., DolphinInstance],
                                             gpu_backend: str) -> None:
    """Per-player controls (the design's port values, 5.1): player A picks the name tag "NoTap"
    (P+ tag controls with tap jump off) on the online CSS, player B plays without a tag (the
    defaults: tap jump on). The tag's controls travel with A's lock-in through SESSION and are
    applied to A's port on both machines at the match start. In the match A's stick is held up by
    A's own Dolphin controller mapping (not the harness) and B's by the harness: on both peers A
    stays on the ground and B jumps, and the confirmed frames of both peers agree.
    Screenshots: run/artifacts/game-bridge/tag-controls/."""
    a, b, ua, ub = _connected_direct(backend, dolphin, gpu_backend, "tag-controls", ("nora", "otto"),
                                     stocks=4, tags=(NOTAP_TAG, 0),
                                     gcpad_ini=(STICK_UP_BY_DOLPHIN_MAPPING, None),
                                     dolphin_ini=(BACKGROUND_INPUT, None))
    assert a.picked_tag == 0, a.picked_tag   # the save's slot 0, "NoTap"
    for g in (a, b):
        lo = online_set.local(g.c)
        assert lo["own"]["tag"] == (g is a), lo["own"]
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)), 240,
                    "the match to run on both")
    # The setup both games built the match from (SESSION, constant during the match).
    for g in (a, b):
        se = online_set.session(g.c)
        assert se["state"] == 2, se
        by_name = {p["name"]: p for p in se["players"]}
        pa, pb = by_name[ua.display_name], by_name[ub.display_name]
        assert pa["pv"]["tag"] and pa["pv"]["tag_name"] == "ＮｏＴａｐ" and not pa["pv"]["tap_jump"], pa
        assert not pb["pv"]["tag"], pb
    port_a = online_set.local(a.c)["local_port"]
    port_b = online_set.local(b.c)["local_port"]
    host, join = (a, b) if port_a == 0 else (b, a)
    # Both machines gave A's port the tag's controls (tap jump off) and B's the defaults.
    for g in (a, b):
        cfg = g.c.read_mem(0x805B7480, 0xB9)
        pads = {p: cfg[0xB5 + p] for p in (0, 1)}
        assert cfg[pads[port_a] * 0xC + 11] & 0x80 == 0, ("A's pad has tap jump on", g.name, cfg[:0x30].hex())
        assert cfg[pads[port_b] * 0xC + 11] & 0x80, ("B's pad has tap jump off", g.name, cfg[:0x30].hex())
        assert g.debug_scratch()[13] == 1 << port_a, g.debug_scratch()[13]
    a.steps("wait 120")
    for g in (a, b):
        g.shot("01-match-before")

    def heights(g: Game) -> dict[int, float]:
        return {p.port: p.y for p in B.read_players(g.c.read_mem) if p.y is not None}

    base = {g.name: heights(g) for g in (a, b)}
    # A: the harness lets go of A's pad; A's Dolphin mapping holds the stick up. B: the harness.
    a.c.pad_clear(0)
    b.c.pad_set(0, main=(128, 255))
    peak = {g.name: dict(base[g.name]) for g in (a, b)}
    # What each machine's game reads for each port: gfPadSystem's game pads (+0x444 + 0x40 * port,
    # main stick Y at +0x31), filled by the session from that player's machine.
    stick_a = {g.name: 0 for g in (a, b)}
    stick_b = {g.name: 0 for g in (a, b)}
    t_end = time.monotonic() + 4.0
    while time.monotonic() < t_end:
        for g in (a, b):
            for port, y in heights(g).items():
                peak[g.name][port] = max(peak[g.name].get(port, y), y)
            pads = g.c.read_u32(0x805A0040) + 0x444   # gfPadSystem's game pads
            sy = struct.unpack(">b", g.c.read_mem(pads + 0x40 * port_a + 0x31, 1))[0]
            stick_a[g.name] = max(stick_a[g.name], sy)
            sy = struct.unpack(">b", g.c.read_mem(pads + 0x40 * port_b + 0x31, 1))[0]
            stick_b[g.name] = max(stick_b[g.name], sy)
        time.sleep(0.05)
    slots = {g.name: g.c.read_mem(g.c.read_u32(0x805A0040) + 0x444, 0x80).hex() for g in (a, b)}
    a.shot("02-holding-up")
    b.shot("02-holding-up")
    a.c.pad_set(0)
    b.c.pad_set(0)
    # A's stick was up on both machines, from A's Dolphin mapping (the harness had let go).
    assert all(v > 50 for v in stick_b.values()), (stick_b, slots)
    assert all(v > 50 for v in stick_a.values()), (stick_a, slots)
    for g in (a, b):
        rise_a = peak[g.name][port_a] - base[g.name][port_a]
        rise_b = peak[g.name][port_b] - base[g.name][port_b]
        assert rise_a < 1.0, (g.name, "A jumped with tap jump off", rise_a)
        assert rise_b > 5.0, (g.name, "B did not jump with tap jump on", rise_b)
    a.steps("wait 120")
    ck = _confirmed_checksums(host, join)
    assert ck["mismatches"] == 0 and ck["compared"] > 300, ck
    for g in (a, b):
        g.c.mm_cancel()


def test_first_css_after_the_boot(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                  gpu_backend: str) -> None:
    """The boot's ONLINE page -> WITH FRIENDS -> Direct 1v1, without going back through the main
    menu's PLAY ONLINE (whose connect window the other tests pass through): the online pages make
    muWifiInterfaceTask themselves (netmenu.cpp ensureWifiTask), so the first Wi-Fi CSS after the
    boot is built on it. Without it that CSS was white, with no panels or background (prod,
    2026-10-10). Screenshots: run/artifacts/game-code/first-css/game-f/."""
    u = backend.create_user("fern", "FERN")
    g = _boot(dolphin, "game-f", backend, u, gpu_backend, "first-css", "record", GAME_CODE_ARTIFACTS)
    g.to_main_menu()
    assert g.c.read_u32(WIFI_INTERFACE_TASK) != 0   # made on the boot's ONLINE page
    g.steps("tap A", "wait 90", "tap A", "wait 400", "until scSelctCharacter 600", "wait 60")
    assert g.c.read_u32(WIFI_INTERFACE_TASK) != 0
    g.shot("01-direct-css")


def test_online_menus_match_the_modes(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                      gpu_backend: str) -> None:
    """The ONLINE page follows the mode set (Direct, Unranked, Ranked, rooms): WITH FRIENDS opens
    Brawl's page with three buttons, retitled WITH FRIENDS (Create Room, Direct 1v1, Join Room;
    docs/design/rooms.md); WITH ANYONE opens the same page as WITH ANYONE's, its buttons labelled
    UNRANKED, RANKED and 2V2 (2026-11-02; until then Brawl's Wi-Fi OPTIONS page with two).
    Each entry reaches the online CSS in its mode (the plugin's menuState = mode + 1, and the
    search's FIND_OPPONENT mode byte), and leaving the CSS goes back to the page the mode was
    picked on. Screenshots: run/artifacts/game-code/menu-modes/game-m/."""
    u = backend.create_user("mona", "MONA")
    g = _boot(dolphin, "game-m", backend, u, gpu_backend, "menu-modes", "record", GAME_CODE_ARTIFACTS)
    g.to_main_menu()
    g.to_online_page()
    blk = ppom.find_block(g.c)

    def mode_on_css() -> int:
        g.steps("until scSelctCharacter 600", "wait 30")
        return ppom.read_debug(g.c, blk)["menuState"] - 1

    def leave_css(shot: str) -> None:
        g.steps("hold B 90", "until muMenuMain 600", "wait 90")
        g.shot(shot)

    # WITH FRIENDS -> its page: Direct 1v1 highlighted.
    g.steps("tap A", "wait 90")
    g.shot("10-with-friends-direct")
    g.steps("tap DDOWN 4", "wait 30")
    g.shot("11-with-friends-join-room")
    g.steps("tap DUP 4", "wait 30", "tap A", "wait 400")
    assert mode_on_css() == 2                     # Direct
    g.shot("12-direct-css")
    leave_css("13-back-on-with-friends")          # Direct 1v1 highlighted again
    g.steps("tap DDOWN 4", "wait 30", "tap A", "wait 400")
    assert mode_on_css() == 0x11                  # a room's CSS, Join Room (menuState 0x10 | 2)
    g.shot("14-join-room-css")
    leave_css("15-back-on-with-friends-join")     # Join Room highlighted
    g.steps("tap B", "wait 90")
    g.shot("16-online-page-with-friends")         # back on the ONLINE page, WITH FRIENDS
    # WITH ANYONE -> its page: UNRANKED (highlighted), RANKED, 2V2, labelled with the game's font.
    g.steps("tap DRIGHT 4", "wait 30", "tap A", "wait 90")
    g.shot("17-with-anyone-unranked")
    g.steps("tap DRIGHT 4", "wait 30")
    g.shot("18-with-anyone-ranked")
    g.steps("tap DDOWN 4", "wait 30")
    g.shot("19-with-anyone-2v2")
    g.steps("tap DUP 4", "wait 30", "tap DLEFT 4", "wait 30", "tap A", "wait 400")
    assert mode_on_css() == 1                     # Unranked
    g.shot("20-unranked-css")
    leave_css("21-back-on-with-anyone")           # WITH ANYONE's page, UNRANKED highlighted
    # 2V2: its party's CSS (menuState 0x10 | ROOM_ENTRY_TWOS); the party is made at once.
    g.steps("tap DRIGHT 4", "wait 30", "tap DDOWN 4", "wait 30", "tap A", "wait 400")
    assert mode_on_css() == 0x12
    _wait(lambda: ppom.read_room(g.c, blk)["flags"] & ppom.RF_TWOS, 30, "the 2v2 party")
    g.steps("wait 60")
    g.shot("22-2v2-party-css")
    leave_css("23-back-on-with-anyone-2v2")       # 2V2 highlighted
    g.steps("tap DUP 4", "wait 30", "tap A", "wait 400")
    assert mode_on_css() == 0                     # Ranked
    g.steps("stick up 30", "wait 5", "tap A 8", "wait 30")
    g.press_until("START", lambda: g.finds() > 0, "FIND_OPPONENT")
    _find_logged(g, 0, "")
    g.steps("wait 60")
    g.shot("24-ranked-css-searching")
    g.c.mm_cancel()


# P+'s "Hold Start to Pause" (its NETPLAY codes: a C2 hook at 0x801E6D24 in the SDK's SI response
# handling, with the word at 0x80584084 = 2 in a match whose pause is off): START reaches the game
# once held 50 frames, a timer per channel at 0x80584080 + 8 * chan. Ranked's no-pause sets the
# timers back to 0 every frame (the plugin's noPause). EmissaryRecomp replaces the SDK's PADRead, so
# the hook never ran there and START paused at once (Ranked too); it runs the code itself now
# (EmissaryRecomp runtime/include/pplus_si_codes.h).
PPLUS_HOLD_TIMERS = 0x80584080
PPLUS_PAUSE_OFF_WORD = 0x80584084
MATCH_FRAME = 0x901812A4   # g_GameFrame's frame counter


def _hold_series(g: Game, polls: int = 60, held: int = 40) -> list[tuple[int, int]]:
    """START held `held` polls with P+'s word forced to 2 on this machine: per poll, the frames the
    match ran since the press and this channel's hold timer."""
    g.c.write_mem(PPLUS_PAUSE_OFF_WORD, bytes.fromhex("00000002"))
    p0 = g.c.status().input_polls
    f0 = g.c.read_u32(MATCH_FRAME)
    g.c.pad_script(0, [PadInput(buttons=["START"], hold=held), PadInput(hold=polls - held)])
    rows = []
    for k in range(1, polls + 1):
        g.c.wait_frame(input_polls=p0 + k, timeout_ms=10000)
        g.c.write_mem(PPLUS_PAUSE_OFF_WORD, bytes.fromhex("00000002"))
        rows.append((g.c.read_u32(MATCH_FRAME) - f0, g.c.read_u32(PPLUS_HOLD_TIMERS)))
    return rows


@pytest.mark.slow
def test_hold_start_to_pause_on_both_engines(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                             gpu_backend: str, monkeypatch: pytest.MonkeyPatch) -> None:
    """A Direct match between an EmissaryRecomp (A) and a Dolphin (B). Each holds START for 40
    frames with P+'s hold word at 2: on both, START is held back (the match runs on, no pause) and
    the hold timer counts one a frame to the same count on both engines."""
    if not os.environ.get("PPHARNESS_RECOMP"):
        pytest.skip("PPHARNESS_RECOMP is not set")
    monkeypatch.setenv("PPHARNESS_RECOMP_NAMES", "game-a$")
    a, b, _ua, _ub = _connected_direct(backend, dolphin, gpu_backend, "hold-start", ("hola", "holb"), stocks=4)
    from ppharness.recomp import RecompInstance
    assert isinstance(a.inst, RecompInstance) and not isinstance(b.inst, RecompInstance)
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)), 240,
                    "the match to run on both")
    a.steps("wait 200")
    series = {}
    for g in (a, b):
        series[g.name] = _hold_series(g)
        g.steps("wait 30")
    peaks = {}
    for name, rows in series.items():
        frames = [f for f, _ in rows]
        timers = [t for _, t in rows]
        # The match ran on (no pause: START never reached the game) ...
        assert frames[-1] >= len(rows) - 5, (name, "the match stopped: paused?", rows)
        # ... the timer counted one a match frame while START was held (the samples are read
        # between polls of a running game, so a sample may come a frame early or late) ...
        peak = timers.index(max(timers))
        for (f0, t0), (f1, t1) in zip(rows[:peak], rows[1:peak + 1]):
            assert 0 <= t1 - t0 <= max(f1 - f0, 0) + 1, (name, rows)
        # ... up to the 40 frames held, short of P+'s 50, then 0 once START is up.
        assert 38 <= max(timers) <= 40 and timers[-1] == 0, (name, rows)
        peaks[name] = max(timers)
    assert abs(peaks[a.name] - peaks[b.name]) <= 1, series

