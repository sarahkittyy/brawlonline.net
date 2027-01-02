"""Offline Versus games are recorded too (bug report #1278, docs/design/replays.md "Offline games"):
the same file as an online game's, its players P1-P4 and CPUs, and a fresh Dolphin plays it back as
the match that was played, every frame's checksum compared with the file's.

One Dolphin plays a match of the game's own Versus menu with the built plugin and no account; another
plays its file from the menus, as the launcher's playback does.

    python -m pytest harness/tests/test_offline_replay.py
"""

from __future__ import annotations

import json
import os
import random
import shutil
import sys
import time
from pathlib import Path
from typing import Any, Callable

import pytest

from ppharness import brawl as B
from ppharness import paths
from ppharness import replay as R
from ppharness.instance import DolphinInstance, InstanceConfig

ROOT = paths.workspace_root()
sys.path.insert(0, str(ROOT / "tools" / "sdcard"))
import patch_sd  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu]

PLUGIN = Path(os.environ.get("PPHARNESS_PLUGIN") or ROOT / "game-code" / "PPOnline" / "PPOnline.rel")
ARTIFACTS = ROOT / "run" / "artifacts" / "offline-replays"
BUTTONS = ("A", "B", "X", "Y", "L", "R", "Z")
LEVEL = 0x1F        # gmPlayerInitData: a CPU's level, 0-100
CONTROLLER = 0x07   # its controller: GameCube 1-4, Wii Remotes 5-8
COSTUME = 0x05      # its costume file: 62 P+'s AltZ


def _boot(dolphin: Callable[..., DolphinInstance], name: str, video: str, ports: tuple[int, ...],
          remote: bool = False) -> DolphinInstance:
    if not PLUGIN.exists():
        pytest.skip(f"{PLUGIN} not built (game-code/build.sh)")
    inst = dolphin(name, config=InstanceConfig(cpu_thread=True, video_backend=video, standard_controllers=ports,
                                                 wiimote_ini={"Wiimote1": {"Source": 1, "Extension": "Classic"}} if remote else {}),
                   client_timeout=60.0)
    d = inst.create()
    patch_sd.patch_image(d / "Wii" / "sd.raw", [(PLUGIN.read_bytes(), patch_sd.plugin_sd_path(PLUGIN))])
    inst.launch()
    inst.connect()
    inst.client.wait_state("running", timeout=120)
    return inst


def _wait(cond: Callable[[], Any], timeout: float, what: str) -> Any:
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if r := cond():
            return r
        time.sleep(0.1)
    raise AssertionError(f"timed out waiting for {what}")


def _to_css(c: Any) -> None:
    """With the plugin P+ boots to the ONLINE page: B to the main menu's top page, up to Brawl."""
    B.wait_scene(c, [B.Scene.MAIN_MENU], 60 * 120)
    B.step(c, 60)
    B.tap(c, 0, ["B"], hold=3, release=60)
    B.tap(c, 0, ["DUP"], hold=4, release=40)
    B.boot_to_css(c, 0)


def _start(c: Any, chars: dict[int, str], stage: str, cpus: dict[int, int], stocks: int, minutes: int,
           items: int, teams: dict[int, int], alt: bool = False, remote: int | None = None) -> None:
    """The Versus character select to GO. `cpus`: port to level (0-100); `teams`: port to team; `alt`: P1 holds Z
    for their alternate costume; `remote`: this port plays on Wii Remote 1 from the match on."""
    B.write_rules(c, stocks, minutes, items_off=not items)
    m = B.Mem(c.read_mem)
    if items:
        c.write_mem(m.chain(B.GAME_GLOBAL_PTR, B.GG_RECORD) + 0x810, bytes([items]))
    B.wait_css_ready(c, sorted(chars))
    for p, name in sorted(chars.items()):
        B.css_pick_character(c, p, B.CSS_ID[name])
    if alt:
        c.pad_set(0, buttons=["Z"])
        B.step(c, 10)
        c.pad_set(0, buttons=["Z", "START"])
        B.step(c, 4)
        c.pad_set(0, buttons=["Z"])
        B.step(c, 20)
        c.pad_set(0)
    else:
        B.css_start(c, 0)
    # What the character select's own CPU and team switches leave for the match's setup.
    sel = m.chain(B.GAME_GLOBAL_PTR, B.GG_SEL_CHAR_DATA)
    for p, level in cpus.items():
        at = sel + B.SCD_PLAYERS + p * B.MM_PLAYER_SIZE
        c.write_mem(at + 1, bytes([B.PLAYER_CPU]))
        c.write_mem(at + LEVEL, bytes([level]))
    if remote is not None:
        c.write_mem(sel + B.SCD_PLAYERS + remote * B.MM_PLAYER_SIZE + CONTROLLER, b"\x05")
    if teams:
        c.write_mem(sel + 0x33, b"\x01")
        for p, team in teams.items():
            c.write_mem(sel + B.SCD_PLAYERS + p * B.MM_PLAYER_SIZE + 0x0B, bytes([team]))
    B.sss_pick_stage(c, B.STAGE_KIND[stage], 0)
    B.wait_match_start(c)


def _remote(c: Any, **buttons: float) -> None:
    c.wiimote_input(0, extension="classic", classic=buttons)


def _home_menu(c: Any) -> None:
    """In a pause of P1's, the HOME menu opened and closed on the Wii Remote."""
    for home in (True, False):
        c.pad_set(0, buttons=["START"])
        time.sleep(0.1)
        c.pad_set(0)
        time.sleep(1.5)
        for _ in range(2 if home else 0):
            c.wiimote_input(0, extension="classic", wiimote={"Buttons/Home": 1}, classic={"Buttons/Home": 1})
            time.sleep(0.2)
            _remote(c)
            time.sleep(2.5)
            c.screenshot(str(ARTIFACTS / "remote" / f"home{_}.png"))


def _play_around(c: Any, humans: list[int], seconds: float, seed: int, pause: bool, remote: int | None = None) -> None:
    rng = random.Random(seed)
    end = time.monotonic() + seconds
    half = time.monotonic() + seconds / 2
    while time.monotonic() < end:
        for p in humans:
            if p == remote:
                _remote(c, **{f"Buttons/{b}": 1 for b in ("A", "B", "X", "Y", "ZL", "ZR") if rng.random() < 0.2},
                        **{"Left Stick/X": rng.choice((-1, -0.5, 0, 0.5, 1)), "Left Stick/Y": rng.choice((-1, 0, 0, 1)),
                           "Right Stick/X": rng.choice((-1, 0, 0, 0, 1))})
                continue
            c.pad_set(p, buttons=[b for b in BUTTONS if rng.random() < 0.2],
                      main=(rng.choice((0, 60, 128, 196, 255)), rng.choice((0, 128, 128, 255))),
                      c=(rng.choice((0, 128, 128, 128, 255)), 128))
        time.sleep(0.12)
        if pause and time.monotonic() > half:
            pause = False
            c.pad_set(0)
            if remote is not None:
                _remote(c)
                _home_menu(c)
                continue
            time.sleep(0.2)
            for _ in range(2):   # on, a second of it, off
                c.pad_set(0, buttons=["START"])
                time.sleep(0.1)
                c.pad_set(0)
                time.sleep(1)
    for p in humans:
        _remote(c) if p == remote else c.pad_set(p)


def _end_match(c: Any, how: str, humans: list[int], over: Callable[[], bool] | None = None) -> None:
    if how == "quit":
        c.pad_set(0, buttons=["START"])
        time.sleep(0.1)
        c.pad_set(0)
        time.sleep(0.7)
        c.pad_set(0, buttons=["L", "R", "A", "START"])
        time.sleep(0.3)
        c.pad_set(0)
    else:
        # Every player but P1 walks off the stage until the match is over (or its time is).
        t0 = time.monotonic()
        while B.read_match_state(c.read_mem).in_match and not B.read_match_state(c.read_mem).game_set:
            for p in humans:
                if p:
                    c.pad_set(p, main=(0 if int(time.monotonic() - t0) % 8 < 6 else 255, 128))
            time.sleep(0.3)
            assert time.monotonic() - t0 < 200, "the match did not end"
    _wait(over or (lambda: not c.call("replay_recording")["recording"]), 30, "the recording's end")


CASES: dict[str, dict[str, Any]] = {
    # Two players, a pause in the match, to its game set.
    "versus": dict(chars={0: "mario", 1: "marth"}, stage="battlefield", stocks=1, minutes=3, seconds=14, pause=True),
    # A player against three CPUs with items on a stage with hazards, left with L+R+A+START.
    "cpus": dict(chars={0: "fox", 1: "kirby", 2: "samus", 3: "link"}, cpus={1: 100, 2: 60, 3: 0}, stage="final_destination",
                 stocks=3, minutes=5, items=3, seconds=40, end="quit", alt=True),
    # A team battle on controllers 1, 2 and 4, P4 a player with P2 a CPU.
    "teams": dict(chars={0: "ness", 1: "ike", 3: "pit"}, cpus={1: 80}, teams={0: 0, 1: 1, 3: 0}, stage="smashville",
                  stocks=9, minutes=5, seconds=25, end="quit"),
    # P2 on a Wii Remote with a Classic Controller, and the HOME menu in a pause.
    "remote": dict(chars={0: "falco", 1: "pikachu"}, stage="battlefield", stocks=5, minutes=5, seconds=16, pause=True,
                   remote=1, end="quit"),
    # Only CPUs fight for a minute: a time-out.
    "timeout": dict(chars={0: "zelda", 1: "wolf"}, cpus={1: 20}, stage="battlefield", stocks=4, minutes=1, seconds=20),
}


@pytest.mark.parametrize("case", list(CASES))
def test_offline_game_plays_back(dolphin: Callable[..., DolphinInstance], gpu_backend: str, case: str) -> None:
    k = CASES[case]
    chars, cpus = k["chars"], k.get("cpus", {})
    humans = [p for p in chars if p not in cpus]
    out = ARTIFACTS / case
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)

    remote = k.get("remote")
    rec = _boot(dolphin, f"offrec-{case}", gpu_backend, tuple(chars), remote is not None)
    c = rec.client
    _to_css(c)
    _start(c, chars, k["stage"], cpus, k["stocks"], k["minutes"], k.get("items", 0), k.get("teams", {}),
           k.get("alt", False), remote)
    _wait(lambda: c.call("replay_recording")["recording"], 30, "the recording")
    _play_around(c, humans, k["seconds"], 5, k.get("pause", False), remote)
    c.screenshot(str(out / "played.png"))
    _end_match(c, k.get("end", "play"), humans)
    path = Path(c.call("replay_recording", flush=True)["path"])
    shutil.copy(path, out / path.name)
    rec.stop()
    _check(out / path.name, k)
    _play_back(dolphin, f"offview-{case}", gpu_backend, out / path.name, case == "cpus")


def _check(path: Path, k: dict[str, Any]) -> None:
    """The file says what was played."""
    chars, cpus = k["chars"], k.get("cpus", {})
    file = R.read(path)
    info, setup, end = file.info, file.setup, file.endg
    print(json.dumps({"info": info, "end": end})[:3000])
    assert info["mode"] == "offline" and " Offline - " in path.name
    assert [p["port"] - 1 for p in info["players"]] == sorted(chars)
    for p in info["players"]:
        assert p["displayName"] == "" and p["connectCode"] == ""
        assert ("cpu" in p) == (p["port"] - 1 in cpus)
    assert end["endMethod"] == k.get("end", "game") and end["complete"]
    assert setup["offline"] and setup["ports"] == sum(1 << p for p in chars)
    mm = bytes.fromhex(setup["offline"]["mm"])
    if k.get("alt"):
        # (Z on START is Project+'s own alternate costume: a mod without it makes nothing of it. A Wii plays nothing else, and names no build.)
        alt = info["build"].get("gameBuild", "Project+:").startswith("Project+:")
        assert setup["offline"]["alts"] == ("01000000" if alt else "00000000") and (mm[B.MM_PLAYERS + COSTUME] == 62) == alt
    if (remote := k.get("remote")) is not None:
        assert mm[B.MM_PLAYERS + remote * B.MM_PLAYER_SIZE + CONTROLLER] == 5


def _clip(v: Any) -> None:
    """Back, on, and a clip: what the seek bar and its clip mode do (test_replay.py, the same of an online game)."""
    def at(frame: int, paused: bool) -> None:
        _wait(lambda: (lambda s: not s["seeking"] and s["paused"] == paused
                       and (s["shown"] == frame if paused else s["shown"] > frame))(v.call("replay_status")), 120, f"frame {frame}")

    def do(action: str, arg: int = 0) -> None:
        v.call("replay_control", action=action, arg=arg)
    do("pause")
    for to in (150, 900, 400):
        do("seek", to)
        at(to, True)
    do("stop", 700)
    do("play")
    at(700, True)
    do("stop", -1)
    do("play")
    at(760, False)


def _play_back(dolphin: Callable[..., DolphinInstance], name: str, video: str, path: Path, clip: bool = False) -> None:
    """A fresh Dolphin plays the file from its menus: the same match, to its last frame."""
    file = R.read(path)
    last, every = file.endg["finalFrame"], file.setup.get("sums_every", 1)
    v = _boot(dolphin, name, video, (0, 1)).client
    B.wait_scene(v, [B.Scene.MAIN_MENU], 60 * 60)
    B.step(v, 120)
    v.call("replay_play", path=str(path))
    _wait(lambda: v.call("replay_status")["started"] or v.call("replay_status")["error"], 120, "the replay's match")
    _wait(lambda: (lambda s: s["finished"] or s["error"] or s.get("shown", -1) >= 600)(v.call("replay_status")), 120, "the replay")
    v.screenshot(str(path.parent / "replayed.png"))
    if clip:
        _clip(v)
    st = _wait(lambda: (lambda s: s if s["finished"] or s["error"] else None)(v.call("replay_status")), 240, "the replay's end")
    print(json.dumps(st)[:2000])
    assert not st["error"], st
    assert st["desync_frame"] < 0 and st["frames_checked"] >= last // every - 1, st
    # Back on the character select, ready for the next replay.
    B.wait_scene(v, [B.Scene.CSS], 60 * 30)
