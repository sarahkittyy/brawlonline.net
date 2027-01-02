"""A PC with a skin of its own on hosts a match against a console (bug report #1276).

The host's match setup names the players' skins for the other PCs ("sk"). The Wii refused the whole message over it,
and with it every later state of the host: it went back to the character select after 7.2 s, and the PC waited for it
at "Waiting for P2". Set up as test_wii_online.py, whose settings (PPHARNESS_WII_*) hold here too.
"""

from __future__ import annotations

import hashlib
import json
import os
import sys
import uuid
from pathlib import Path
from typing import Callable

import pytest

from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance

sys.path.insert(0, str(Path(__file__).resolve().parent))
import test_skin_online as S  # noqa: E402
import test_wii_online as W  # noqa: E402
from test_wii_online import backend  # noqa: E402,F401  (the fixture: a Wii knows one port)

T = W.T
pytestmark = W.pytestmark


def skin_with_an_id(user_dir: Path) -> None:
    """Fox's skin of test_skin_online.py, with the id the launcher gives each: only then the setup names it."""
    S._fox_setup()(user_dir)
    p = Path(user_dir) / "Online" / "skins.json"
    skins = json.loads(p.read_text(encoding="utf-8"))
    skins["own"][-1]["ids"] = "abababababab"
    p.write_text(json.dumps(skins), encoding="utf-8")


def test_wii_joins_a_host_with_a_skin(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],  # noqa: F811
                                      gpu_backend: str) -> None:
    test = "wii-host-skin"
    users = [backend.create_user("Wilma", "WILM"), backend.create_user("Petra", "PETR")]
    # The matchmaking server lets the lower hash host: the PC's.
    ub, ua = sorted(users, key=lambda u: hashlib.sha256(uuid.UUID(u.uid).bytes).digest())
    wii = W.boot_wii(dolphin, "wii", ua, gpu_backend, test)
    sim, ini = W.link()
    pc = T._boot(dolphin, "wii-pc", backend, ub, gpu_backend, test, "gameplay", dolphin_ini=ini,
                 before_launch=skin_with_an_id)
    T._both(wii.to_main_menu, pc.to_main_menu)
    T._both(wii.to_online_page, pc.to_online_page)
    T._both(lambda: wii.to_css("unranked"), lambda: pc.to_css("unranked"))
    S.pick_slot(pc, S.OWN_SLOT)
    finds = pc.finds()
    pc.press_until("START", lambda: pc.finds() > finds, "FIND_OPPONENT")
    wii.steps("tap START 8", "wait 30")

    def log() -> str:
        return (pc.inst.user_dir / "Logs" / "dolphin.log").read_text(errors="replace")

    S._wait(lambda: "lobby: game 1 setup" in log(), 60, "the PC's match setup, which only a host makes")
    assert ", a skin)" in log(), "the lock-in has no skin: this proves nothing"
    S._wait(lambda: T.online_set.gstatus(pc.c)["phase"] == "running" and wii.match()["frames"] > 30, 75, "the match")
    assert S.tag_path(pc).endswith(f"/fox/FitFox${S.ppom.own_skin_hex(S.OWN_SLOT)}.pac"), S.tag_path(pc)
    rep = W.play(pc, wii, float(os.environ.get("PPHARNESS_WII_SECONDS", "20")))
    if sim:
        sim.stop()
    print(json.dumps(rep, indent=1))
    m = rep["wii"]
    assert m["frames"] > 600 and m["checks"] > 100 and m["desyncs"] == 0, m
