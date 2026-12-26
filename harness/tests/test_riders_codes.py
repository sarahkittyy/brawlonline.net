"""Sonic Riders TE with codes on, the likely cause of its rooms freezing (bug reports #893 and #1031).

Dolphin ran the Gecko code handler while the game (libogc) was between saving the interrupted code's
registers under the stack pointer and moving the stack pointer below them, and the handler's stack
frame overwrote them (PatchEngine.cpp IsInExceptionEntry). In a race that takes a rare moment; one
more code of these four instructions shifts the timing so that it always happened while the game
booted. Needs the disc: PPHARNESS_RIDERS_DISC.

    ..\\.venv\\Scripts\\python -m pytest tests/test_riders_codes.py -m dolphin
"""

from __future__ import annotations

import json
import os
import socket
import time
from pathlib import Path
from typing import Callable

import pytest

from ppharness import paths
from ppharness.instance import DolphinInstance, InstanceConfig, find_free_port

pytestmark = [pytest.mark.dolphin]

DISC = Path(os.environ.get("PPHARNESS_RIDERS_DISC", r"C:\Users\sarah\Downloads\Sonic Riders TE.iso"))
RECOMMENDED = paths.workspace_root() / "launcher/src-tauri/crates/dolphin_mods/data/recommended_codes.json"
# cmpwi r4, 0x3C0; nop; nop; blr
SHIFT = {"name": "Timing", "kind": "gecko", "lines": ["C0000000 00000002", "2C0403C0 60000000", "60000000 4E800020"]}
# Counts the main loop's passes (SRTE 3.0's main.dol 0x8027D98C).
MAIN_LOOP = 0x804481C8


def _codes() -> list[dict]:
    codes = json.loads(RECOMMENDED.read_text(encoding="utf8"))["GXSRTE"]
    return [{k: c[k] for k in ("name", "kind", "lines")} for c in codes]


def test_riders_boots_with_a_code_run_at_an_interrupts_entry(dolphin: Callable[..., DolphinInstance]) -> None:
    if not DISC.exists():
        pytest.skip(f"no Sonic Riders TE disc at {DISC} (PPHARNESS_RIDERS_DISC)")
    session = {"slot": 0, "port": find_free_port(kind=socket.SOCK_DGRAM), "peers": [], "codes": [*_codes(), SHIFT]}
    inst = dolphin("riders-codes", boot=str(DISC), env={"PPR_MACHINE_SESSION": json.dumps(session)},
                   config=InstanceConfig(cpu_thread=True, video_backend="Null", standard_controllers=(0,),
                                         other_ports="none",
                                         config_args=["Dolphin.Core.WiiSDCard=False", "Dolphin.Core.EmulationSpeed=0"]))
    inst.launch()
    inst.connect()
    c = inst.client
    deadline = time.monotonic() + 60
    while (c.call("status").get("frame") or 0) < 1800:  # its Mode Select is up by ~1500
        assert time.monotonic() < deadline, c.call("status")
        time.sleep(0.2)
    before = c.read_u32(MAIN_LOOP)
    time.sleep(1)
    assert c.read_u32(MAIN_LOOP) > before > 0, "the game stands still"
