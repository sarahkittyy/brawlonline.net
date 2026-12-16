"""The offline input delay (card 1295; practice offline feels like online play): the launcher's
``offlineDelay`` frames (``input-delay.json``, Dolphin.ini ``[Online] OfflineInputDelay``) hold every
controller read of an offline game back by that many frames of emulated time (Gprb::ReadHostPad),
from the menus on.

One offline boot (P+'s offline launcher, the Null video backend): paused on the CSS, the harness
pushes the stick up and steps one frame at a time until Brawl's pad system (gfPadSystem's game pads,
+0x444, main stick Y at +0x31) has it. With 3 frames the game sees it 3 frames later than with none,
and game-status.json says ``inputDelay.offline`` / ``offlineNow``.

Instances are named ``oid-*``.
"""

from __future__ import annotations

import json
import os
import struct
import time
import uuid
from pathlib import Path
from typing import Any

import pytest

from ppharness.instance import DolphinInstance

pytestmark = pytest.mark.dolphin

PAD_SYSTEM_PTR = 0x805A0040
GAME_PADS_OFF = 0x444
STICK_Y_OFF = 0x31


def request_offline_delay(user_dir: Path, frames: int) -> str:
    """What the launcher writes (launcher/src-tauri/crates/dolphin_base/src/input_delay_handoff.rs): the offline delay alone."""
    online = Path(user_dir) / "Online"
    online.mkdir(parents=True, exist_ok=True)
    rid = str(uuid.uuid4())
    req = {"version": 1, "id": rid, "offlineDelay": frames,
           "createdAt": time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime())}
    tmp = online / f"input-delay.json.{rid}.tmp"
    tmp.write_text(json.dumps(req))
    os.replace(tmp, online / "input-delay.json")
    return rid


def status_delay(user_dir: Path) -> dict[str, Any] | None:
    try:
        return json.loads((Path(user_dir) / "Online" / "game-status.json").read_text()).get("inputDelay")
    except (OSError, ValueError):
        return None


def wait_status(user_dir: Path, frames: int, timeout: float = 10.0) -> dict[str, Any]:
    end = time.monotonic() + timeout
    while True:
        d = status_delay(user_dir)
        if d and d.get("offline") == frames and d.get("offlineNow") == frames:
            return d
        if time.monotonic() > end:
            raise AssertionError(f"game-status.json never said offline {frames}: {d}")
        time.sleep(0.1)


def stick_y(c) -> int:
    pads = c.read_u32(PAD_SYSTEM_PTR) + GAME_PADS_OFF
    return struct.unpack(">b", c.read_mem(pads + STICK_Y_OFF, 1))[0]


def frames_until_seen(c) -> int:
    """Paused, stick at rest: push it up and count the frames until the game's pad has it."""
    c.pad_set(0)
    c.frame_advance(30)
    assert abs(stick_y(c)) < 10, stick_y(c)
    c.pad_set(0, main=(128, 255))
    for n in range(1, 40):
        c.frame_advance(1)
        if stick_y(c) > 50:
            return n
    raise AssertionError("the game never saw the stick")


@pytest.fixture(scope="module")
def booted(request, dolphin_exe):
    keep = request.config.getoption("--keep")
    inst = DolphinInstance("oid-offline", exe=dolphin_exe, keep=keep, connect_timeout=90)
    inst.start()
    yield inst
    failed = request.session.testsfailed > 0
    if failed:
        inst.mark_failed()
    inst.cleanup(not failed)


def test_offline_delay_holds_the_controller_back(booted):
    c = booted.client
    st = c.wait_state("running", timeout=60)
    c.wait_frame(st.frame + 600, timeout_ms=120000)  # P+'s boot to the CSS
    user = Path(booted.user_dir)

    request_offline_delay(user, 0)
    wait_status(user, 0)
    c.pause()
    try:
        base = frames_until_seen(c)
    finally:
        c.pad_set(0)
        c.resume()

    request_offline_delay(user, 3)
    wait_status(user, 3)
    c.pause()
    try:
        delayed = frames_until_seen(c)
    finally:
        c.pad_set(0)
        c.resume()

    request_offline_delay(user, 0)
    wait_status(user, 0)
    c.pause()
    try:
        again = frames_until_seen(c)
    finally:
        c.pad_set(0)
        c.resume()

    assert delayed == base + 3, (base, delayed)
    assert again == base, (base, again)
