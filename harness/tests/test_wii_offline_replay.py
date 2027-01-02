"""A Wii keeps its offline Versus matches too (bug report #1278, docs/wii.md "Replays"): one Dolphin plays the Wii, without
an account, and a PC's Dolphin plays the file from its card back, every checksum of it compared.

test_wii_online.py's setup. `late` plays on a slow CPU: the game then runs several steps after one look at the controllers.
"""
from __future__ import annotations

import shutil
from pathlib import Path
from typing import Any, Callable

import pytest

from ppharness import replay as R
from ppharness.backend import OnlineUser
from ppharness.instance import DolphinInstance

from test_wii_online import _wait, boot_wii, fat32  # (skips without the Wii plugin)
import test_offline_replay as Offline
import test_online_game as T

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu, pytest.mark.slow]

CASES: dict[str, dict[str, Any]] = {
    "versus": dict(Offline.CASES["versus"], seconds=20),
    "cpus": dict(Offline.CASES["cpus"], seconds=25),
    "teams": dict(Offline.CASES["teams"], seconds=20),
    "late": dict(Offline.CASES["cpus"], seconds=40, clock=0.35),
}


@pytest.mark.parametrize("case", list(CASES))
def test_wii_offline_replay(dolphin: Callable[..., DolphinInstance], gpu_backend: str, case: str) -> None:
    k = CASES[case]
    chars, cpus = k["chars"], k.get("cpus", {})
    humans = [p for p in chars if p not in cpus]
    out = T.ARTIFACTS / f"wii-offline-{case}"
    shutil.rmtree(out, ignore_errors=True)
    wii = boot_wii(dolphin, f"wiioff-{case}", OnlineUser("", "", "", "", "", ""), gpu_backend, f"wii-offline-{case}", signed_in=False,
                   ports=tuple(chars), clock=k.get("clock", 1))
    out.mkdir(parents=True, exist_ok=True)

    def written() -> list[str]:
        return [ln.split("[BO-Replay] ")[1] for ln in wii.log().splitlines() if "[BO-Replay] " in ln]
    c = wii.c
    wii.to_main_menu()
    slow = round(1 / k.get("clock", 1))         # (a late console answers a press in its menus later)
    wii.steps(f"wait {60 * slow}", "tap A 12", f"wait {60 * slow}", "tap A 12", f"until scSelctCharacter {900 * slow}", f"wait {90 * slow}")
    Offline._start(c, chars, k["stage"], cpus, k["stocks"], k["minutes"], k.get("items", 0), k.get("teams", {}),
                   k.get("alt", False))
    Offline._play_around(c, humans, k["seconds"], 5, k.get("pause", False))
    c.screenshot(str(out / "played.png"))
    Offline._end_match(c, k.get("end", "play"), humans, lambda: not Offline.B.read_match_state(c.read_mem).in_match)
    _wait(written, 60, "the console's file")
    print(written())
    assert written()[0].startswith("error 0,"), written()
    name = written()[0].split(" ms: ", 1)[1].strip()
    wii.inst.stop()
    card = fat32.open_image(str(wii.inst.user_dir / "Wii" / "sd.raw"))
    assert not card.check()
    path = out / name.rsplit("/", 1)[1]
    path.write_bytes(card.read_file(name))
    print(path.name, path.stat().st_size, "bytes", len(R.read(path).slots), "frames")
    Offline._check(path, k)
    Offline._play_back(dolphin, f"wiioffview-{case}", gpu_backend, path)
