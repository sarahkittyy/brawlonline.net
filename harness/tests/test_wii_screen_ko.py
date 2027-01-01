"""Screen KOs between a Wii and a PC: the game places the fighter by the camera and by Brawl's own screen setting, so both
have to be the PC's 16:9 ones on every console (docs/gameplay-rollback-status.md, Phase 25).

2027-01-01: 4 of the first 46 games between a Wii and a PC on prod ended in a desync there. Needs what ``test_wii_online.py``
needs."""
from __future__ import annotations

import threading
import time
from typing import Callable

import pytest

import test_wii_online as X               # skips this module too when there is no Wii plugin
import test_online_game as T
from ppharness import brawl as B
from ppharness import flows as F
from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance
from test_screen_ko_aspect import SCREEN_SETTING, STAR_KO_BRANCH, _top_kos
from test_screen_ko_camera import camera
from test_wii_online import backend  # noqa: F401

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu, pytest.mark.slow]


MIDDLE = -2                                # no stage: the "edge" an idle bot walks back from (flows.STAGE_EDGE)


@pytest.mark.parametrize("hertz", [60, 50])
def test_wii_screen_ko_on_a_4_3_tv(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                   gpu_backend: str, monkeypatch: pytest.MonkeyPatch, hertz: int) -> None:
    """A Wii set to 4:3 and a PC stay the same through a screen KO, which places the fighter by the camera and Brawl's
    own screen setting (2027-01-01: four games between a Wii and a PC ended there), and by the width of the TV's format:
    at 50 the Wii has PAL's in the game's table (0x80423488, 16 bytes a format). Every KO off the top is made one,
    and the PC up smashes the Wii's fighter, who only walks back to the middle. Then the game's log, as a bug report has it, says how the match ran."""
    test = f"wii-screen-ko-{hertz}"
    ua, ub = backend.create_user("Wendy", "WEND"), backend.create_user("Percy", "PERC")
    wii = X.boot_wii(dolphin, "wii", ua, gpu_backend, test, wide=False)
    pc = T._boot(dolphin, "wii-pc", backend, ub, gpu_backend, test, "gameplay")
    T._both(wii.to_main_menu, pc.to_main_menu)
    if hertz == 50:
        wii.c.write_mem(0x80423488, wii.c.read_mem(0x80423498, 16))
    T._both(wii.to_online_page, pc.to_online_page)
    T._both(lambda: wii.to_css("direct"), lambda: pc.to_css("direct"))
    wii.open_keypad()
    wii.type_code(ub.connect_code)
    time.sleep(2.2)
    pc.open_keypad()
    pc.type_code(ua.connect_code)
    X._wait(lambda: T.online_set.scene(pc.c) == "scSelStage" and T.online_set.scene(wii.c) == "scSelStage", 90, "both stage selects")
    pc.steps("wait 180")
    B.sss_pick_stage(pc.c, B.STAGE_KIND["final_destination"], 0)      # no platform to hide behind
    pc.c.call("frame_trace_config", enabled=True)
    G = T.online_set.gstatus
    X._wait(lambda: G(pc.c)["phase"] == "running" and wii.match()["frames"] > 30, 60, "the match")
    for g in (pc, wii):
        assert g.c.read_u32(STAR_KO_BRANCH) >> 26 == 16, "not the branch to the star KO"
        g.c.write_mem(STAR_KO_BRANCH, bytes.fromhex("60000000"))
    at = T.online_set.local(pc.c)["local_port"]
    stop = threading.Event()
    monkeypatch.setitem(F.STAGE_EDGE, MIDDLE, 22.0)
    th = [threading.Thread(target=lambda seat=seat, mode=mode, stage=stage: F.fight([seat], 60 * 60 * 8, mode=mode, seed=seat.name,
                                                                                    stage_kind=stage, stop=stop.is_set))
          for seat, mode, stage in ((F.Seat(pc.c, at, 0, "PC"), "upsmash", B.STAGE_KIND["final_destination"]),
                                    (F.Seat(wii.c, 1 - at, 0, "Wii"), "idle", MIDDLE))]
    for t in th:
        t.start()
    print("cameras", [camera(g.c) for g in (wii, pc)], "screen setting", hex(wii.c.read_mem(SCREEN_SETTING, 1)[0]))
    kos: list[int] = []
    end, ko_at = time.monotonic() + 200, 0.0
    try:
        while time.monotonic() < end and G(pc.c)["phase"] == "running" and wii.match()["desyncs"] == 0:
            kos = _top_kos([r for r in pc.c.call("frame_trace", since=0)["rows"] if not r[10]])
            if kos and not ko_at:
                ko_at, end = time.monotonic(), time.monotonic() + 8
            time.sleep(0.5)
    finally:
        stop.set()
        for t in th:
            t.join()
    m, g = wii.match(), G(pc.c)
    print("top KOs", kos, "\nWii", m, "\nPC", {k: g.get(k) for k in ("phase", "end_reason", "checksums_compared", "desync")})
    if g["phase"] == "running":
        lr = dict(l=255, r=255)
        wii.steps("tap START 8", "wait 30")
        wii.c.pad_script(0, [{"buttons": ["L", "R"], **lr, "hold": 6}, {"buttons": ["L", "R", "A", "START"], **lr, "hold": 20}, {"hold": 10}])
    X._wait(lambda: T.online_set.scene(wii.c) != "scMelee", 60, "the match left")
    time.sleep(12)                          # the log is written from a menu, at least four seconds apart
    wii.inst.stop()
    log = X.fat32.open_image(str(wii.inst.user_dir / "Wii" / "sd.raw")).read_file("/Project+/pf/plugins/bo-log.txt").decode("latin-1")
    print(log)
    # Whoever compares first ends the match: mostly the PC, and the Wii then only sees it gone.
    assert m["desyncs"] == 0 and m["checks"] > 30 and g["end_reason"] != "desync", (m, g)
    assert kos, "no KO off the top: the test proves nothing"
    assert g["phase"] == "running" and m["frames"] > kos[0] - 120 + 200, ("the match ended at the KO", m, g)
    assert " us of 16683: new frame " in log and "rollbacks by depth" in log and "desync: ours" not in log
