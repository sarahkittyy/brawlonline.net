"""The Wii app's Options > Preferences in the game: plugins/bo-prefs.bin (game-code include/wii/prefs.h), a Wii with it
against a PC without. test_wii_online.py's two games; its settings apply here too."""
from __future__ import annotations

import struct
import threading
import time
from typing import Any, Callable

import pytest

from ppharness import brawl as B
from ppharness.backend import OnlineBackend
from ppharness.client import HarnessError
from ppharness.instance import DolphinInstance

from test_online import _wait
import test_online_game as T
import test_online_red_flash as R
import test_rooms_game as Rooms
from test_online_ranked import _paused, _search_ranked
from test_wii_online import F, WiiGame, backend, boot_wii, link, ppom, stopped  # noqa: F401 (fixture)
from test_wii_ranked import Pair

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu, pytest.mark.slow]

PATH = "/Project+/pf/plugins/bo-prefs.bin"
FIELDS = "hold no_shake red_flash potato no_chat blind results cpu cpu_kind".split()
FOX = 7                                   # gmCharacterKind
SHADOW, ROOT = 0x40, 0x8059FF80           # potato.cpp: the scene root's shadow pass


def prefs(**on: int) -> dict[str, bytes]:
    assert not set(on) - set(FIELDS), on
    return {PATH: struct.pack(">I", 0x424F5046) + bytes(on.get(f, 0) for f in FIELDS).ljust(28, b"\0")}


def both_paused(a: Any, b: Any, want: bool, what: str) -> None:
    _wait(lambda: _paused(a) == want and _paused(b) == want, 10, what)


@pytest.mark.parametrize("pad", ["gamecube", "classic"])
def test_wii_preferences_in_a_match(backend: OnlineBackend,  # noqa: F811
                                    dolphin: Callable[..., DolphinInstance], gpu_backend: str, pad: str) -> None:
    """Direct, whose pause is a press. The Wii has Hold: its tap and 30 frames pause nothing, 70 frames pause both games,
    a tap goes on; the PC's tap pauses. Its picture alone has no shadows or backgrounds and the red flash. No chat."""
    test = f"wii-preferences-{pad}"
    ua, ub = backend.create_user("Wendy", "WEND"), backend.create_user("Percy", "PERC")
    classic = pad == "classic"
    wii = boot_wii(dolphin, "wii", ua, gpu_backend, test, files=prefs(hold=1, no_shake=1, red_flash=1, potato=1, no_chat=1),
                   extension="Classic" if classic else "")
    sim, ini = link()
    pc = T._boot(dolphin, "wii-pc", backend, ub, gpu_backend, test, "gameplay", dolphin_ini=ini)

    def start(frames: int) -> None:
        if not classic:
            wii.steps(f"hold START {frames}")
            return
        wii.c.wiimote_input(0, extension="classic", classic={"Buttons/+": 1})
        wii.steps(f"wait {frames}")
        wii.c.wiimote_input(0, extension="classic", classic={})
    T._both(wii.to_main_menu, pc.to_main_menu)
    assert wii.local()["codes"] == ppom.CODE_NO_SCREEN_SHAKE | ppom.CODE_RED_FLASH_L_CANCEL | ppom.CODE_HOLD_TO_PAUSE
    assert wii.local()["potato"] == 1
    T._both(wii.to_online_page, pc.to_online_page)
    T._both(lambda: wii.to_css("direct"), lambda: pc.to_css("direct"))
    if classic:                           # the controller that locks in plays
        wii.c.wiimote_input(0, extension="classic", classic={})
        wii.steps("wait 60")
    wii.open_keypad()
    wii.steps(*T.keypad_steps(ub.connect_code))
    start(8)
    wii.steps("wait 40")
    time.sleep(2.2)
    pc.open_keypad()
    pc.type_code(ua.connect_code)
    T._peer_shown(pc, ua)
    _wait(lambda: pc.scene() == "scSelStage" and wii.scene() == "scSelStage", 90, "both stage selects")
    print("locked in with pad", wii.local()["lock_pad"])
    assert (wii.local()["lock_pad"] >= 4) == classic, wii.local()["lock_pad"]
    pc.steps("wait 180")
    B.sss_pick_stage(pc.c, B.STAGE_KIND["battlefield"], 0)
    _wait(lambda: T.online_set.gstatus(pc.c)["phase"] == "running" and wii.match()["frames"] > 30, 60, "the match")
    wii.steps("wait 200")
    wii.shot("05-potato")
    pc.shot("05-potato")
    root = [g.c.read_u8(g.c.read_u32(ROOT) + 0x464) & SHADOW for g in (wii, pc)]
    assert root == [0, SHADOW], root
    start(4)
    wii.steps("wait 40")
    assert not _paused(wii) and not _paused(pc), "a tap paused"
    start(30)
    wii.steps("wait 40")
    assert not _paused(wii) and not _paused(pc), "30 frames paused"
    start(70)
    both_paused(wii, pc, True, "the Wii's held START to pause both")
    wii.shot("06-held")
    wii.steps("wait 40")
    start(4)
    both_paused(wii, pc, False, "the Wii's tap to go on")
    wii.steps("wait 40")
    assert not _paused(wii) and not _paused(pc), "paused again"
    pc.steps("tap START")
    both_paused(wii, pc, True, "the PC's tap to pause both")
    pc.steps("wait 30", "tap START")
    both_paused(wii, pc, False, "the PC's tap to go on")
    wii.steps("wait 300")
    m = wii.match()
    print({k: m[k] for k in ("frames", "rollbacks", "checks", "desyncs", "reason")})
    assert not stopped(wii), stopped(wii)
    assert T.online_set.gstatus(pc.c)["phase"] == "running" and m["checks"] > 50 and m["desyncs"] == 0, m
    # (a local build says it when the block loads)
    assert "[Block] chat" not in wii.log(), "chat was loaded"
    if not classic:
        red_flash(wii, pc)
    if sim:
        sim.stop()


def red_flash(wii: WiiGame, pc: Any) -> None:
    """A missed L-cancel of the Wii's player: red on the Wii, nothing on the PC."""
    port = wii.local()["local_port"]
    addresses = [R._modules(g)[port] for g in (wii, pc)]
    seen: list[set[bytes]] = [set(), set()]
    wii.c.pad_script(0, [R.PadInput(buttons=["X"] if f < 3 else ["A"] if 6 <= f < 9 else [],
                                    main=(128, 0) if 9 <= f < 30 else (128, 128)) for f in range(80)])
    end = time.monotonic() + 6
    while time.monotonic() < end:
        for k, (g, (_, blend, _)) in enumerate(zip((wii, pc), addresses)):
            raw = g.c.read_mem(blend + 0xB8, 0x35)
            if raw[0x34]:
                seen[k].add(raw[:3])
    assert seen == [{R.RED}, set()], seen


def test_wii_preferences_in_ranked(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],  # noqa: F811
                                   gpu_backend: str) -> None:
    """Ranked with a level 9 Fox in the waiting room, the opponent's name hidden and the results screen: the Fox fights,
    "Persephone" is nowhere on the Wii (the PC reads "Wolfgang"), and after game 1 the Wii alone shows Brawl's results,
    goes on with A and plays game 2."""
    p = Pair(backend, dolphin, gpu_backend, "wii-preferences-ranked", ("Wolfgang", "Persephone"),
             files=prefs(blind=1, results=1, cpu=10, cpu_kind=2 + FOX))
    wii, pc = p.wii, p.pc
    wii.steps("tap START 8")
    p.until(lambda: wii.scene() == "scMelee" and len(B.read_players(wii.c.read_mem)) == 2, 40, "the waiting room's CPU")
    second = wii.c.read_mem(wii.c.read_u32(wii.c.read_u32(0x805A00E0) + 8) + 0x98 + 0x5C, 2)   # gmPlayerInitData 1
    assert second == bytes([FOX, 1]), second.hex()                                            # its character, a CPU
    seen: set[int] = set()
    for k in range(12):
        time.sleep(0.7)
        ps = B.read_players(wii.c.read_mem)
        seen.add(round(ps[1].x or 0))
        if k in (3, 11):
            wii.shot(f"04-room-{k}")
    print("the CPU:", ps[1], "was at", sorted(seen))
    assert len(seen) > 4, "the CPU stands still"
    _search_ranked(pc)
    T._peer_shown(pc, p.uw)
    p.match_id = pc.c.mm_status()["match"]["match_id"]
    p.to_match(1)
    wii.steps("wait 240")
    for g in (wii, pc):
        g.shot("06-match")
    p.play(1, True)
    p.until(lambda: wii.scene() == "scVsResult", 30, "the Wii's results screen")
    wii.steps("wait 240")
    wii.shot("07-results")
    assert pc.scene() == "scSelctCharacter", pc.scene()
    pc.shot("07-meanwhile")
    for _ in range(3):
        wii.steps("tap A 6", "wait 60")
    p.until(lambda: wii.scene() == "scSelctCharacter", 30, "the character select after the results")
    wii.steps("wait 60")
    wii.shot("08-back")
    p.to_match(2)
    wii.shot("09-game-2")
    assert wii.match()["desyncs"] == 0 and not stopped(wii)


def test_wii_results_screen_in_a_room(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],  # noqa: F811
                                      gpu_backend: str, monkeypatch: pytest.MonkeyPatch) -> None:
    """The results screen of a Wii that hosts a room, for 12 seconds: the room is between games at once, the PC is on its
    character select and can lock in, nobody leaves, and the second game starts once the Wii is back."""
    test = "wii-preferences-room"
    monkeypatch.setattr(Rooms, "room_view", lambda g: ppom.read_room(g.c, g.block() if isinstance(g, WiiGame) else ppom.find_block(g.c)))
    wii = boot_wii(dolphin, "wii", backend.create_user("Wendy", "WEND"), gpu_backend, test, files=prefs(results=1))
    pc = T._boot(dolphin, "wii-pc", backend, backend.create_user("Percy", "PERC"), gpu_backend, test, "gameplay")
    status = T.online_set.gstatus
    T._both(wii.to_main_menu, pc.to_main_menu)
    T._both(wii.to_online_page, pc.to_online_page)
    code = Rooms.create_room(wii)
    Rooms.to_join_room(pc)
    Rooms.pick(wii)
    Rooms.pick(pc, right=2)
    Rooms.type_room_code(pc, code)
    Rooms.until_view(pc, lambda v: v["flags"] & ppom.RF_IN, "the PC in the room")
    game = Rooms.room_view(pc)["game"]
    wii.steps("wait 60", "tap START 8", "wait 40")
    pc.steps("tap START 8", "wait 10")
    _wait(lambda: status(pc.c)["phase"] == "running" and wii.match()["frames"] > 200, 120, "the match")
    F._macro = T.online_set._gentle_macro()
    stop = threading.Event()

    def falls() -> None:
        try:
            F.fight([F.Seat(pc.c, 1, 0, "PC")], 60 * 60 * 3, mode="selfdestruct", seed="room",
                    stage_kind=B.read_match_setup(pc.c.read_mem).stage_kind, stop=stop.is_set)
        except HarnessError:
            pass
    th = threading.Thread(target=falls)
    th.start()
    try:
        _wait(lambda: status(pc.c)["phase"] != "running", 180, "the PC out of stocks")
    finally:
        stop.set()
        th.join()
    print(status(pc.c)["end_reason"], {k: wii.match()[k] for k in ("frames", "rollbacks", "desyncs")})
    _wait(lambda: wii.scene() == "scVsResult", 30, "the Wii's results screen")
    began = time.monotonic()
    Rooms.until_view(pc, lambda v: v["status"] == 0 and v["game"] == game + 1, "the room between games", timeout=10)
    print("the room was between games", round(time.monotonic() - began, 1), "s into the results screen")
    _wait(lambda: pc.scene() == "scSelctCharacter", 20, "the PC's character select")
    while time.monotonic() - began < 12:
        time.sleep(0.5)
        assert wii.scene() == "scVsResult" and Rooms.room_view(pc)["flags"] & ppom.RF_IN, wii.scene()
    wii.shot("07-results")
    pc.shot("07-meanwhile")
    for _ in range(3):
        wii.steps("tap A 6", "wait 60")
    _wait(lambda: wii.scene() == "scSelctCharacter", 30, "the Wii's character select")
    wii.steps("wait 90", "tap START 8", "wait 40")
    wii.shot("08-back")
    pc.steps("tap START 8", "wait 30")                                # the loser picks the stage
    _wait(lambda: pc.scene() == "scSelStage", 30, "the PC's stage select")
    pc.steps("wait 40")
    B.sss_pick_stage(pc.c, B.STAGE_KIND["battlefield"], 0)
    _wait(lambda: status(pc.c)["phase"] == "running" and 30 < wii.match()["frames"] < 1000, 90, "game 2")
    wii.shot("09-game-2")
    assert wii.match()["desyncs"] == 0 and not stopped(wii), stopped(wii)
