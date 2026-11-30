"""What the game's pad thread makes of an emulated Wii controller's buttons, sticks and triggers: the
measurements behind Dolphin's host decode of Wii controllers (Gprb::WiiDecodePadSlot,
docs/gameplay-rollback-status.md "A Wii controller is read at the loop top"). One Dolphin, offline,
a local match; every control and every raw stick and trigger value (the extension's own units) is
set through wiimote_input and the Wii Remote's system pad (gfPadStatus 4) read back once it has
settled. Output: run/artifacts/wii-input/wii_sweep_<ext>.json, which
harness/tools/wii_pad_unittest.py makes into the unit test's tables
(dolphin/Source/UnitTests/Core/Rollback/WiiPadDecodeTest.cpp): run both after a change of the game
(a new P+ release) and the unit test says whether the decode still is the game's arithmetic.

WIISWEEP_EXT=classic|nunchuk|none, WIISWEEP_STEP=<n> (every nth raw value of the big grids: a
Nunchuk's stick has 65,536 positions), WIISWEEP_PROBE=1 (prints how many frames a change takes to
reach the pad, and stops).

Instances are named ``wsweep*`` (``ppharness clean --prefix wsweep``).
"""

from __future__ import annotations

import json
import os
from pathlib import Path
from typing import Callable

import pytest

from ppharness import brawl as B
from ppharness.instance import DolphinInstance, InstanceConfig

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu]

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "run" / "artifacts" / "wii-input"
PAD_STATUS = 0x805BAD00
PAD = PAD_STATUS + 4 * 0x40   # Wii Remote 1's system pad


@pytest.mark.slow
def test_wii_pad_sweep(dolphin: Callable[..., DolphinInstance]) -> None:
    ext = os.environ.get("WIISWEEP_EXT", "classic")
    step = int(os.environ.get("WIISWEEP_STEP", "1"))
    ini_ext = {"classic": "Classic", "nunchuk": "Nunchuk", "none": "None"}[ext]
    cfg = InstanceConfig(cpu_thread=True, video_backend="D3D11", emulation_speed=0.0,   # as fast as it goes
                         wiimote_ini={"Wiimote1": {"Source": 1, "Extension": ini_ext}})
    inst = dolphin("wsweep", config=cfg, client_timeout=60.0)
    inst.start()
    c = inst.client
    st = c.wait_state("running", timeout=120)
    c.wait_frame(st.frame + 300, timeout_ms=120000)
    B.start_match_local(c, {0: "mario", 1: "mario"}, stage="final_destination")

    def wait(frames: int) -> None:
        c.wait_frame(c.status().frame + frames, timeout_ms=30000)

    def pad() -> bytes:
        return bytes(c.read_mem(PAD, 0x40))

    settle_frames = [10]

    def read(wiimote: dict | None = None, settle: int = 0, **parts: dict) -> bytes:
        c.wiimote_input(0, extension=ext, wiimote=wiimote or {}, **parts)
        # A change takes a few frames to reach the pad (the Bluetooth report, KPAD, the pad thread):
        # `settle_frames`, measured below, then the same record twice in a row.
        wait(settle or settle_frames[0])
        a = pad()
        for _ in range(8):
            wait(1)
            b = pad()
            if a == b:
                return b
            a = b
        return a

    c.wiimote_input(0, extension=ext)
    wait(120)   # plugged in at rest: its centre
    if os.environ.get("WIISWEEP_PROBE"):
        # Frame by frame after a press: when (and whether) each control reaches the pad.
        for part, name in [("classic", "Buttons/A"), ("classic", "D-Pad/Up"), ("classic", "Buttons/+"),
                           ("classic", "Buttons/B"), ("wiimote", "Buttons/A")]:
            if part == "classic" and ext != "classic":
                continue
            c.wiimote_input(0, extension=ext, **{part: {name: 1}})
            seen = []
            for i in range(30):
                wait(1)
                p_ = pad()
                seen.append(p_[0:4].hex())
            c.wiimote_input(0, extension=ext)
            after = []
            for i in range(12):
                wait(1)
                after.append(pad()[0:4].hex())
            print(f"probe {part} {name}: held {seen}", flush=True)
            print(f"probe {part} {name}: after {after}", flush=True)
            wait(30)
        return
    rest = read()
    # (A change reaches the pad in 1-2 frames: the probe above.)
    settle_frames[0] = 5
    out_lags = [2]
    out: dict = {"ext": ext, "rest": rest.hex(), "lags": out_lags, "buttons": {}, "grids": {}}
    print(f"rest {rest.hex()}", flush=True)

    def hexs(b: bytes) -> str:
        return b[0:8].hex() + " " + b[0x30:0x36].hex() + " " + b[0x38:0x40].hex()

    # (Not PLUS: it pauses a local match, and the pad's buttons then read differently. MINUS and HOME never
    # reach the pad.)
    wm_buttons = ["Buttons/A", "Buttons/B", "Buttons/1", "Buttons/2",
                  "D-Pad/Up", "D-Pad/Down", "D-Pad/Left", "D-Pad/Right"]
    for name in wm_buttons:
        r = read(wiimote={name: 1})
        out["buttons"]["wiimote:" + name] = r.hex()
        print(f"wiimote {name}: {hexs(r)}", flush=True)
    read()

    def grid(part: str, xname: str, yname: str, center: int, top: int, key: str) -> None:
        """Every raw position 0..top of both axes (Dolphin's MapFloat: `center` + v * (top - center) for
        v >= 0, `center` + v * `center` below)."""
        rows = []
        vals = list(range(0, top + 1, step))
        if top not in vals:
            vals.append(top)
        if center not in vals:
            vals.append(center)
        vals.sort()

        def unit(raw: int) -> float:
            return (raw - center) / (top - center) if raw >= center else (raw - center) / center

        for ry in vals:
            for rx in vals:
                fx, fy = unit(rx), unit(ry)
                r = read(**{part: {xname: fx, yname: fy}})
                rows.append([rx, ry, r[0x30], r[0x31], r[0x32], r[0x33], r[0x34], r[0x35],
                             int.from_bytes(r[0:4], "big")])
            print(f"{key}: row y={ry} done ({len(rows)})", flush=True)
        out["grids"][key] = rows
        read()

    if ext == "classic":
        for name in ["Buttons/A", "Buttons/B", "Buttons/X", "Buttons/Y", "Buttons/ZL", "Buttons/ZR",
                     "Triggers/L", "Triggers/R", "D-Pad/Up", "D-Pad/Down", "D-Pad/Left", "D-Pad/Right"]:
            r = read(classic={name: 1})
            out["buttons"]["classic:" + name] = r.hex()
            print(f"classic {name}: {hexs(r)}", flush=True)
        read()
        trig = []
        for raw in range(0, 32):
            r = read(classic={"Triggers/L-Analog": raw / 0x1F, "Triggers/R-Analog": (31 - raw) / 0x1F})
            trig.append([raw, 31 - raw, r[0x34], r[0x35], int.from_bytes(r[0:4], "big")])
        out["grids"]["triggers"] = trig
        print(f"triggers {trig}", flush=True)
        read()
        # Left stick 6 bits (centre 0x20, 0..0x3F), right stick 5 bits (centre 0x10, 0..0x1F).
        grid("classic", "Left Stick/X", "Left Stick/Y", 0x20, 0x3F, "left")
        grid("classic", "Right Stick/X", "Right Stick/Y", 0x10, 0x1F, "right")
    elif ext == "nunchuk":
        for name in ["Buttons/C", "Buttons/Z"]:
            r = read(nunchuk={name: 1})
            out["buttons"]["nunchuk:" + name] = r.hex()
            print(f"nunchuk {name}: {hexs(r)}", flush=True)
        read()
        # Stick 8 bits (centre 0x80, 0..0xFF).
        grid("nunchuk", "Stick/X", "Stick/Y", 0x80, 0xFF, "stick")

    OUT.mkdir(parents=True, exist_ok=True)
    (OUT / f"wii_sweep_{ext}.json").write_text(json.dumps(out), encoding="utf-8")
    print(f"wrote wii_sweep_{ext}.json", flush=True)
