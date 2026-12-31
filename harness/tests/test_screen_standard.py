"""Brawl's Options > Screen > Standard as offline (docs/game-code.md, Any screen shape, Standard).

Every match is played at 16:9 (PinScreenSetting, the cameras), and the game copies the Wii's
aspect ratio (16:9 under the launcher) into its screen setting at every boot. A player's Standard
is kept by Dolphin instead ([Online] ScreenStandard), picked up from a change of the setting on the
main menu (GameBridge's WatchScreenSetting). With it, as offline, the game draws a 4:3 picture and
Graphics > Aspect Ratio is only the box it is shown in: P+'s 69:40 (the default) shows that 4:3
picture stretched across a 16:9 box ("4:3 stretched"), Auto shows it as it is (4:3).

``test_standard_is_kept_and_drawn_at_4_3``: one game with the plugin. On the main menu the screen
byte is switched to Standard as Options > Screen does: LOCAL holds Force 4:3's shape, Dolphin.ini
keeps the choice, and the screenshot box follows Graphics > Aspect Ratio (69:40 stretched, Auto
4:3). Dolphin is closed and started again: at the main menu the byte is Standard again, the camera is
4:3 with it (bug report #1108: it stayed the boot's 16:9) and the picture still 4:3. A local Versus match
is then Brawl's own 4:3: its camera and the byte are 4:3 and the game draws it itself. (A match online
is drawn for 4:3 from 16:9 cameras: test_screen_ko_local_aspect.py[standard].) Back to Wide on the menu:
the camera is 16:9, LOCAL is back to 69:40 and Dolphin.ini says so. Screenshots:
run/artifacts/screen-standard/.

``test_a_choice_wins_over_the_save``: Wide kept in Dolphin.ini (Config > Wii > Aspect Ratio 16:9), the
save at Standard: Wide.

``test_the_screen_page_shows_both_shapes``: the real Options > Screen, whose cameras follow the cursor.
"""

from __future__ import annotations

import json
import math
import struct
import sys
import time
from pathlib import Path
from typing import Any, Callable, Dict

import pytest

from ppharness import brawl as B
from ppharness import paths
from ppharness import paths as ppharness_paths
from ppharness.instance import DolphinInstance, InstanceConfig

ROOT = paths.workspace_root()
sys.path.insert(0, str(ROOT / "harness" / "tools"))
sys.path.insert(0, str(ROOT / "tools" / "gamecode"))
sys.path.insert(0, str(ROOT / "tools" / "sdcard"))
sys.path.insert(0, str(Path(__file__).resolve().parent))

from test_screen_ko_local_aspect import _cameras, _drawn, _local_aspect, _panel_pixels  # noqa: E402

PLUGIN = ppharness_paths.plugin_path()
ARTIFACTS = ROOT / "run" / "artifacts" / "screen-standard"

GAME_GLOBAL_PTR = 0x805A00E0
RECORD_SCREEN = 0x810 + 0x28          # gmGlobalRecord (GameGlobal +0x24): bit 0x80 16:9 (the boot writes 0xC0)
ASPECT_AUTO, ASPECT_PM_WIDE = "0", "5"
PM_WIDE = 69 / 40


def _screen_addr(c: Any) -> int:
    gg = int.from_bytes(c.read_mem(GAME_GLOBAL_PTR, 4), "big")
    record = int.from_bytes(c.read_mem(gg + 0x24, 4), "big")
    return record + RECORD_SCREEN


def _screen(c: Any) -> int:
    return c.read_mem(_screen_addr(c), 1)[0]


def _pick(c: Any, standard: bool) -> None:
    """What Options > Screen writes into the setting (its camera change is not needed here): bit 0x80
    only, 0x40 left as it is (bug report #896: the player's Wide was 00 -> 80)."""
    now = (_screen(c) & ~0x80) | (0 if standard else 0x80)
    c.write_mem(_screen_addr(c), bytes([now]))
    time.sleep(1.0)


def _kept(inst: DolphinInstance) -> str | None:
    text = (inst.user_dir / "Config" / "Dolphin.ini").read_text(errors="replace")
    section = None
    for line in text.splitlines():
        line = line.strip()
        if line.startswith("["):
            section = line
        elif section == "[Online]" and line.split("=")[0].strip() == "ScreenStandard":
            return line.split("=", 1)[1].strip()
    return None


def _box(c: Any, value: str) -> None:
    c.call("config_set", system="Graphics", section="Settings", key="AspectRatio", value=value)
    time.sleep(1.5)


def _told_standard(c: Any) -> int:
    import ppom
    return c.read_mem(ppom.find_block(c).local + ppom.L_STANDARD, 1)[0]


def _drawn_sizes(c: Any) -> list[float]:
    """The vertical scales (m11, cot of half the camera's angle) the scene and the HUD are drawn with."""
    import gprb_session
    return sorted({round(m11, 3) for _, m11 in gprb_session.drawn_projections(c)})


def _shot(c: Any, name: str) -> float:
    ARTIFACTS.mkdir(parents=True, exist_ok=True)
    shot = c.screenshot(str((ARTIFACTS / f"{name}.png").resolve()))
    return shot.width / shot.height


def _to_main_menu(c: Any) -> None:
    for port in (0, 1):
        c.pad_set(port)
    # With the plugin P+ boots to the ONLINE page: B to the main menu's top page.
    B.wait_scene(c, [B.Scene.MAIN_MENU, B.Scene.CSS], 60 * 120)
    B.step(c, 60)
    B.tap(c, 0, ["B"], hold=3, release=60)


@pytest.mark.dolphin
@pytest.mark.gpu
@pytest.mark.slow
def test_standard_is_kept_and_drawn_at_4_3(dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    import gameplay_rollback as G
    import patch_sd

    if not PLUGIN.exists():
        pytest.skip(f"{PLUGIN} not built (game-code/build.sh)")
    inst = dolphin("screen-standard", config=InstanceConfig(cpu_thread=True, video_backend=gpu_backend,
                                                            standard_controllers=(0, 1)), client_timeout=60.0)
    d = inst.create()
    patch_sd.patch_image(d / "Wii" / "sd.raw", [(PLUGIN.read_bytes(), patch_sd.plugin_sd_path(PLUGIN))])
    inst.launch()
    c = inst.connect()
    c.wait_state("running", timeout=120)
    _to_main_menu(c)
    seen: Dict[str, Any] = {"wide": {"screen": _screen(c), "local": _local_aspect(c), "kept": _kept(inst)}}

    _pick(c, True)
    seen["standard"] = {"screen": _screen(c), "local": _local_aspect(c), "kept": _kept(inst),
                        "shot_pm_wide": _shot(c, "menu-standard-69-40")}
    _box(c, ASPECT_AUTO)
    seen["standard"]["shot_auto"] = _shot(c, "menu-standard-auto")
    _box(c, ASPECT_PM_WIDE)

    # Closed and started again: the game boots at 16:9 (the Wii's), the main menu puts Standard back.
    inst.stop()
    inst.process = None
    inst.launch()
    c = inst.connect()
    c.wait_state("running", timeout=120)
    _to_main_menu(c)
    B.step(c, 30)
    seen["restarted"] = {"screen": _screen(c), "camera": _camera_aspect(c), "local": _local_aspect(c),
                         "kept": _kept(inst)}

    # A local match: Brawl's own 4:3, shown in P+'s 69:40 box.
    B.tap(c, 0, ["DUP"], hold=4, release=40)
    B.boot_to_css(c, 0)
    G.history_a(c, ["mario", "fox"], "final_destination", [])
    B.wait_scene(c, [B.Scene.IN_MATCH], 60 * 120)
    deadline = time.monotonic() + 120
    while (B.read_frame_counters(c.read_mem).get("game_frame") or 0) < 400:
        assert time.monotonic() < deadline, "the match never started"
        time.sleep(0.5)
    seen["match"] = {"screen": _screen(c), "local": _local_aspect(c), "drawn": _drawn(c), "cameras": _cameras(c),
                     "told": _told_standard(c), "sizes": _drawn_sizes(c),
                     "shot_pm_wide": _shot(c, "final-destination-standard-69-40")}
    _box(c, ASPECT_AUTO)
    seen["match"]["shot_auto"] = _shot(c, "final-destination-standard-auto")
    seen["match"]["panels"] = _panel_pixels(ARTIFACTS / "final-destination-standard-auto.png")
    _box(c, ASPECT_PM_WIDE)
    print(json.dumps(seen, indent=1), flush=True)
    (ARTIFACTS / "seen.json").write_text(json.dumps(seen, indent=1))

    standard = seen["standard"]["local"]
    assert seen["wide"]["screen"] & 0xC0 == 0xC0 and abs(seen["wide"]["local"] - PM_WIDE) < 0.005, seen
    assert seen["wide"]["kept"] in (None, "False"), seen
    # Standard: Force 4:3's shape told, kept, and shown in the box Graphics > Aspect Ratio says.
    assert 1.25 < standard < 1.45, seen
    assert seen["standard"]["kept"] == "True", seen
    assert abs(seen["standard"]["shot_pm_wide"] - PM_WIDE) < 0.01, seen
    assert abs(seen["standard"]["shot_auto"] - standard) < 0.02, seen
    # After a restart: Standard again on the main menu.
    assert seen["restarted"]["screen"] & 0x80 == 0, seen
    assert abs(seen["restarted"]["camera"] - 4 / 3) < 0.001, seen
    assert abs(seen["restarted"]["local"] - standard) < 0.005, seen
    # In the match: 4:3 cameras, and the byte with them (the game reads the two together).
    m = seen["match"]
    assert m["screen"] & 0x80 == 0, seen
    assert abs(m["local"] - standard) < 0.005, seen
    assert m["drawn"]["samples"] > 50, seen
    for edge in ("min", "max"):
        assert abs(m["drawn"][edge] - standard) < 0.005, seen
    assert abs(m["cameras"][0] - 4 / 3) < 0.001, seen
    # Drawn by the game itself: the match camera's 30 degrees and the HUD camera's 20 at their full
    # size, with the panels at the bottom.
    assert m["told"] == 1, seen
    scene, hud = 1 / math.tan(math.radians(15)), 1 / math.tan(math.radians(10))
    assert m["sizes"] and all(min(abs(s - scene), abs(s - hud)) < 0.01 for s in m["sizes"]), (scene, hud, seen)
    assert len(m["sizes"]) == 2 and m["panels"] > 200, (scene, hud, seen)
    assert abs(m["shot_pm_wide"] - PM_WIDE) < 0.01 and abs(m["shot_auto"] - standard) < 0.02, seen

    # Wide again on the main menu: kept, and drawn as before.
    inst.stop()
    inst.process = None
    inst.launch()
    c = inst.connect()
    c.wait_state("running", timeout=120)
    _to_main_menu(c)
    B.step(c, 30)
    # The byte as the build before bug report #896 put Standard back (c0 -> 00, 0x40 cleared too), so
    # the menu's Wide is 00 -> 80, which that build read as Standard still.
    c.write_mem(_screen_addr(c), bytes([_screen(c) & ~0xC0]))
    B.step(c, 30)
    _pick(c, False)
    assert _screen(c) & 0xC0 == 0x80, hex(_screen(c))
    assert _kept(inst) == "False" and abs(_local_aspect(c) - PM_WIDE) < 0.005, (_kept(inst), _local_aspect(c))
    assert _told_standard(c) == 0
    assert abs(_camera_aspect(c) - 16 / 9) < 0.001


# Brawl's save keeps Options > Screen (gmGlobalRecord, from file offset 8 of autosv0.bin and its copy
# autosv1.bin, which end in a CRC-32 of the rest), and the game starts with it over the Wii's 16:9,
# its camera made 4:3 at boot.
SAVE_DIR = ("Wii", "title", "00010000", "52534245", "data")
SAVE_SCREEN = 0x8 + RECORD_SCREEN
CAMERA_MANAGER_PTR = 0x8059FFC0


def _save_standard(d: Path) -> None:
    import zlib
    for name in ("autosv0.bin", "autosv1.bin"):
        f = d.joinpath(*SAVE_DIR, name)
        b = bytearray(f.read_bytes())
        assert zlib.crc32(bytes(b[:-4])) == int.from_bytes(b[-4:], "big"), f"{f}: not a save this test knows"
        assert b[SAVE_SCREEN] & 0x80, hex(b[SAVE_SCREEN])
        b[SAVE_SCREEN] &= ~0x80
        b[-4:] = zlib.crc32(bytes(b[:-4])).to_bytes(4, "big")
        f.write_bytes(bytes(b))


def _camera_aspect(c: Any) -> float:
    manager = int.from_bytes(c.read_mem(CAMERA_MANAGER_PTR, 4), "big")
    return struct.unpack(">f", c.read_mem(manager + 0x738, 4))[0]


@pytest.mark.dolphin
@pytest.mark.gpu
@pytest.mark.slow
def test_standard_from_the_save_is_kept(dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """Bug report #866: a build whose save says Standard (picked in an earlier run, before Dolphin kept
    the choice) starts at Standard with a 4:3 camera, and Options > Screen shows Standard, so picking it
    changes nothing. That start is kept as Standard and drawn at 4:3; Wide picked on the menu still wins."""
    import patch_sd

    if not PLUGIN.exists():
        pytest.skip(f"{PLUGIN} not built (game-code/build.sh)")
    inst = dolphin("screen-standard-save", config=InstanceConfig(cpu_thread=True, video_backend=gpu_backend,
                                                                 standard_controllers=(0, 1)), client_timeout=60.0)
    d = inst.create()
    patch_sd.patch_image(d / "Wii" / "sd.raw", [(PLUGIN.read_bytes(), patch_sd.plugin_sd_path(PLUGIN))])
    _save_standard(d)
    inst.launch()
    c = inst.connect()
    c.wait_state("running", timeout=120)
    _to_main_menu(c)
    B.step(c, 30)
    seen = {"screen": _screen(c), "camera": _camera_aspect(c), "local": _local_aspect(c), "kept": _kept(inst)}
    print(json.dumps(seen), flush=True)
    assert seen["screen"] & 0x80 == 0 and abs(seen["camera"] - 4 / 3) < 0.001, seen
    assert seen["kept"] == "True" and 1.25 < seen["local"] < 1.45, seen

    _pick(c, False)
    assert _kept(inst) == "False" and abs(_local_aspect(c) - PM_WIDE) < 0.005, (_kept(inst), _local_aspect(c))


def _keep(d: Path, standard: bool) -> None:
    """The choice as Dolphin's Config > Wii > Aspect Ratio (or the menu, an earlier time) left it."""
    ini = d / "Config" / "Dolphin.ini"
    text = ini.read_text(errors="replace") if ini.exists() else ""
    line = f"[Online]\nScreenStandard = {standard}"
    ini.write_text(text.replace("[Online]", line, 1) if "[Online]" in text else f"{text}\n{line}\n")


@pytest.mark.dolphin
@pytest.mark.gpu
@pytest.mark.slow
def test_a_choice_wins_over_the_save(dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """Bug report #1108: 16:9 picked in Config > Wii > Aspect Ratio with a save at Standard. The save's
    Standard is only taken from a player who never chose (test_standard_from_the_save_is_kept)."""
    import patch_sd

    if not PLUGIN.exists():
        pytest.skip(f"{PLUGIN} not built (game-code/build.sh)")
    inst = dolphin("screen-wide-kept", config=InstanceConfig(cpu_thread=True, video_backend=gpu_backend,
                                                             standard_controllers=(0, 1)), client_timeout=60.0)
    d = inst.create()
    patch_sd.patch_image(d / "Wii" / "sd.raw", [(PLUGIN.read_bytes(), patch_sd.plugin_sd_path(PLUGIN))])
    _save_standard(d)
    _keep(d, False)
    inst.launch()
    c = inst.connect()
    c.wait_state("running", timeout=120)
    _to_main_menu(c)
    B.step(c, 30)
    seen = {"screen": _screen(c), "camera": _camera_aspect(c), "local": _local_aspect(c), "kept": _kept(inst)}
    print(json.dumps(seen), flush=True)
    assert seen["screen"] & 0x80 and abs(seen["camera"] - 16 / 9) < 0.001, seen
    assert seen["kept"] == "False" and abs(seen["local"] - PM_WIDE) < 0.005, seen


@pytest.mark.dolphin
@pytest.mark.gpu
@pytest.mark.slow
def test_the_screen_page_shows_both_shapes(dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """Options > Screen itself ("Pick the option with the circular background shape."): the cameras take
    each option's shape as the cursor is on it, so the ring behind them changes, and the setting is
    written as the page is left. The plugin put them back to the setting every frame, so the two looked
    the same (seen on a Wii, 2026-12-31)."""
    import patch_sd

    if not PLUGIN.exists():
        pytest.skip(f"{PLUGIN} not built (game-code/build.sh)")
    inst = dolphin("screen-page", config=InstanceConfig(cpu_thread=True, video_backend=gpu_backend,
                                                        standard_controllers=(0, 1)), client_timeout=60.0)
    d = inst.create()
    patch_sd.patch_image(d / "Wii" / "sd.raw", [(PLUGIN.read_bytes(), patch_sd.plugin_sd_path(PLUGIN))])
    inst.launch()
    c = inst.connect()
    c.wait_state("running", timeout=120)
    _to_main_menu(c)
    # The top page's OPTIONS, then its first button, SCREEN.
    for button, release in (("DRIGHT", 40), ("DRIGHT", 40), ("A", 90), ("A", 90)):
        B.tap(c, 0, [button], hold=4, release=release)
    seen: Dict[str, Any] = {}

    def look(name: str) -> None:
        _shot(c, f"page-{name}")
        seen[name] = {"wide": bool(_screen(c) & 0x80), "camera": round(_camera_aspect(c), 3)}

    look("opened")
    for name, button in (("on-standard", "DLEFT"), ("on-wide", "DRIGHT"), ("on-standard-again", "DLEFT"),
                         ("left-on-standard", "B"), ("reopened", "A"), ("on-wide-again", "DRIGHT"),
                         ("left-on-wide", "B")):
        B.tap(c, 0, [button], hold=4, release=70)
        look(name)
    print(json.dumps(seen, indent=1), flush=True)
    assert seen == {
        "opened": {"wide": True, "camera": 1.778},
        "on-standard": {"wide": True, "camera": 1.333},
        "on-wide": {"wide": True, "camera": 1.778},
        "on-standard-again": {"wide": True, "camera": 1.333},
        "left-on-standard": {"wide": False, "camera": 1.333},
        "reopened": {"wide": False, "camera": 1.333},
        "on-wide-again": {"wide": False, "camera": 1.778},
        "left-on-wide": {"wide": True, "camera": 1.778},
    }, seen
