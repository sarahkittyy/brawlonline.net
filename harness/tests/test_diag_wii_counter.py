"""test_diag_bug70's counter for a Wii controller: does each frame of an online game run with the
next sample of the local Wii controller? Player A plays an emulated Classic Controller (or a Wii
Remote alone: WIICOUNTER_KIND=remote) whose buttons count fields of the host clock (wiimote_input's
"counter"); B, a Wii Remote with a Nunchuk, moves its stick at random so that A rolls back. A's
replay says which sample each frame ran with: the counter should go up by 1 a frame.

With Dolphin's host decode of Wii controllers (docs/gameplay-rollback-status.md "A Wii controller is
read at the loop top") 97-99% of the frames do; with PPR_GPRB_WII_DECODE=0 (the pad thread's pass
as the input) 68-70% on loopback and 45-94% through netsim. What is left with the decode is the
test's own edge (the counter steps at the frames' rate: while a read sits within its jitter of a
step it takes both sides) and the frames GekkoNet holds back for time sync.

WIICOUNTER_PRESETS=lan,rtt130 (rtt130: 57 ms each way through netsim).

Instances are named ``wic-*`` (``ppharness clean --prefix wic-``).
"""

from __future__ import annotations

import collections
import os
import random
import shutil
import threading
import time
from pathlib import Path
from typing import Callable

import pytest

from ppharness import replay as R
from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance
from ppharness.netsim import LinkProfile

from test_online_game import ROOT, _boot, _p2p_through_netsim, _peer_shown, online_set, ppom
from test_online_unranked import backend  # noqa: F401
from test_online_wii_remote import Wii, _running, _search_with, _to_unranked_css

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu]

FPS = 60.0 / 1.001
OUT = ROOT / "run" / "artifacts" / "wii-input"
# The game's pad bits of each counted control (Online/InputView.h).
KINDS = {
    "classic": ("Classic", "classic", "classic",
                [("Buttons/A", 0x100), ("Buttons/B", 0x200), ("Buttons/X", 0x400), ("Buttons/Y", 0x800),
                 ("Triggers/L", 0x40), ("Triggers/R", 0x20), ("D-Pad/Up", 0x8), ("D-Pad/Left", 0x1)]),
    # A Wii Remote alone, sideways: 1 and 2, A, and the D-pad as the player holds it.
    "remote": ("None", "none", "wiimote",
               [("Buttons/1", 0x10000), ("Buttons/2", 0x20000), ("Buttons/A", 0x200000)]),
}


@pytest.mark.slow
@pytest.mark.parametrize("preset", [p for p in os.environ.get("WIICOUNTER_PRESETS", "rtt130").split(",") if p])
def test_wii_controller_samples_reach_the_game_in_order(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],  # noqa: F811
                             gpu_backend: str, preset: str) -> None:
    kind = os.environ.get("WIICOUNTER_KIND", "classic")
    ini_ext, ext, target, controls = KINDS[kind]
    sims, inis = (_p2p_through_netsim(LinkProfile(latency_ms=57, jitter_ms=1.0)) if preset != "lan"
                  else ([], (None, None)))
    try:
        ua, ub = backend.create_user("wren", "WREN"), backend.create_user("nell", "NELL")
        a = _boot(dolphin, f"wic-{preset}-a", backend, ua, gpu_backend, "wii-counter", "gameplay",
                  dolphin_ini=inis[0], wiimote_ini={"Wiimote1": {"Source": 1, "Extension": ini_ext}})
        b = _boot(dolphin, f"wic-{preset}-b", backend, ub, gpu_backend, "wii-counter", "gameplay",
                  dolphin_ini=inis[1], wiimote_ini={"Wiimote1": {"Source": 1, "Extension": "Nunchuk"}})
        mine, nunchuk = Wii(a, ext), Wii(b, "nunchuk")
        mine.set()
        nunchuk.set()
        _to_unranked_css((a, b))
        plus = {"classic": {"Buttons/+": 1}} if kind == "classic" else {"wiimote": {"Buttons/+": 1}}
        _search_with(a, lambda: mine.press(**plus))
        time.sleep(2.2)
        _search_with(b, lambda: nunchuk.press(wiimote={"Buttons/+": 1}))
        _peer_shown(a, ub)
        _peer_shown(b, ua)
        _running((a, b))
        a.steps("wait 120")
        st = online_set.gstatus(a.c)
        print(f"A: delay {st.get('input_delay')}", flush=True)

        a.c.call("wiimote_input", index=0, extension=ext,
                 counter={"target": target, "controls": [c for c, _ in controls], "rate": FPS})
        stop = threading.Event()

        def drive_b() -> None:
            rng = random.Random(70)
            while not stop.is_set():
                nunchuk.set(nunchuk={"Stick/X": rng.uniform(-0.6, 0.6), "Stick/Y": rng.uniform(-0.2, 0.2)})
                time.sleep(rng.choice((0.017, 0.034)))

        th = threading.Thread(target=drive_b)
        th.start()
        try:
            time.sleep(60)
        finally:
            stop.set()
            th.join(timeout=120)
        rec = a.c.call("replay_recording", flush=True)
        mine.set()
        nunchuk.set()
        for g in (a, b):
            g.c.mm_cancel()
        online_set.wait(lambda: not a.c.call("replay_recording")["recording"], 60, "A's recording to end")
        rep = R.read(Path(rec["path"]))
        OUT.mkdir(parents=True, exist_ok=True)
        shutil.copy2(rep.path, OUT / f"wii-{kind}-{rep.path.name}")

        mask = sum(m for _, m in controls)

        def word(f: int, port: int) -> int:
            return int.from_bytes(rep.pad(f, port)[0:4], "big")

        def decode(w: int) -> int:
            return sum(1 << i for i, (_, m) in enumerate(controls) if w & m)

        frames = list(range(rep.first_frame, rep.last_frame + 1))
        port = max(range(R.PORTS), key=lambda p: len({word(f, p) & mask for f in frames}))
        vals = [(f, decode(word(f, port))) for f in frames]
        first = next((i for i, (_, v) in enumerate(vals) if v != 0), 0)
        vals = vals[first:]
        mod = 1 << len(controls)
        steps = collections.Counter((v2 - v1) % mod for (_, v1), (_, v2) in zip(vals, vals[1:]))
        n = sum(steps.values())
        ones = steps.get(1, 0)
        lost = sum(c for d, c in steps.items() if 2 <= d < mod // 2)
        back = sum(c for d, c in steps.items() if d >= mod // 2)
        print(f"wii {kind} {preset}: port {port}, {len(vals)} frames; steps {sorted(steps.items())}", flush=True)
        print(f"wii {kind} {preset}: step 1 on {100 * ones / max(n, 1):.2f}% of {n} steps, 0 on "
              f"{100 * steps.get(0, 0) / max(n, 1):.2f}%, 2+ on {100 * lost / max(n, 1):.2f}%, back {back}", flush=True)
        for g in (a,):
            logs = list(g.inst.user_dir.rglob("dolphin.log"))
            log = logs[0].read_text(errors="replace") if logs else ""
            lines = [ln for ln in log.splitlines() if "gprb net: frames" in ln or "gprb input:" in ln]
            for line in lines[-4:]:
                print(line[:700], flush=True)
        assert n > 1000, "too few frames"
        if os.environ.get("PPR_GPRB_WII_DECODE") != "0":
            assert ones / n >= 0.95, f"only {100 * ones / n:.2f}% of the frames took the next sample"
    finally:
        for sim in sims:
            print(sim.format_stats())
            sim.stop()
