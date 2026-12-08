"""Game switch check (docs/design/game-switch.md): a Dolphin running Project+ becomes another Brawl
build (a mod) by loading that build's character select from a state, with the build's SD card put
in the slot (`switch_game`, Dolphin's Online/GameSwitch.cpp), and back.

1. The mod, booted natively from its own card and boot file with our plugin on the card: its
   build key (game_bridge_status `build`), its CSS saved as a state, then a fixed input tape from
   that state run twice (CSS -> stage select -> a few seconds of a match), memory hashed per 4 KiB
   chunk after each step of the tape.
2. Project+ with the plugin: a plain load_state of the mod's state (the key stays P+'s: why the
   switch command exists), then `switch_game` into the mod: the mod's key must come back and the
   tape run from the switched machine must differ from the native runs only in chunks that also
   differ between two native runs. Then switches back and forth (prepared states), timed, and a
   file that is not a state, which must be refused with the game going on.

    python harness/tools/game_switch.py --mod-card E:/x/cobalt.raw --mod-folder Cobalt \\
        --mod-boot "E:/x/Cobalt Launcher.dol" --out E:/brawl-online-testing/gameswitch/run1

The mod card is changed (the plugin is added under /<folder>/pf/plugins): pass a copy. The tape
places two players' tokens on whatever the cursors start over (it was written for Cobalt X 1.34's
and P+'s CSS); a build with another layout may need its own.
"""

from __future__ import annotations

import argparse
import json
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "harness"))
sys.path.insert(0, str(ROOT / "tools" / "sdcard"))

import patch_sd  # noqa: E402
from ppharness import brawl as B  # noqa: E402
from ppharness import paths  # noqa: E402
from ppharness.instance import DolphinInstance, InstanceConfig  # noqa: E402

N = {"buttons": [], "hold": 1}
UP = [128, 255]
# From the CSS (paused): both cursors up onto the roster, A on both, START, A on the stage select,
# then the match. (tapes per port, frames to advance)
TAPE = [
    ({0: [{"buttons": [], "hold": 5}, {"buttons": [], "main": UP, "hold": 20}],
      1: [{"buttons": ["A"], "hold": 3}, {"buttons": [], "hold": 5}, {"buttons": [], "main": UP, "hold": 20}]}, 40),
    ({0: [{"buttons": ["A"], "hold": 3}, N], 1: [{"buttons": ["A"], "hold": 3}, N]}, 40),
    ({0: [{"buttons": ["START"], "hold": 3}, N]}, 150),
    ({0: [{"buttons": ["A"], "hold": 3}, N]}, 400),
    ({}, 300),
]


def instance(name: str, exe: Path, *, card: Path | None, boot: str | Path, video: str) -> DolphinInstance:
    args = (f"Dolphin.General.WiiSDCardPath={card}",) if card else ()
    # Single core: with the CPU on its own thread two runs of the same inputs from the same state
    # differ in ~120 chunks of memory (the GPU's timing), which would hide what a switch changed.
    cfg = InstanceConfig(video_backend=video, cpu_thread=False, standard_controllers=(0, 1), config_args=args)
    return DolphinInstance(name, exe=str(exe), config=cfg, boot=str(boot))


def wait_disc(c, timeout: float = 60.0) -> None:
    end = time.monotonic() + timeout
    while c.status().game_id != "RSBE01" or c.status().state != "running":
        if time.monotonic() > end:
            raise RuntimeError("the disc never ran")
        time.sleep(0.02)


def wait_build(c, want: str | None = None, timeout: float = 60.0) -> tuple[dict, float | None]:
    t = time.perf_counter()
    while time.perf_counter() - t < timeout:
        s = c.call("game_bridge_status")
        if s.get("found") and s.get("build") and (want is None or s["build"] == want):
            return s, time.perf_counter() - t
        time.sleep(0.01)
    return c.call("game_bridge_status"), None


def to_css(c) -> None:
    """With the plugin a build boots to the ONLINE page: B to the main menu's top, up to Brawl."""
    B.wait_scene(c, [B.Scene.MAIN_MENU, B.Scene.CSS], 60 * 120)
    if B.read_scene(c.read_mem).scene is B.Scene.MAIN_MENU:
        B.step(c, 60)
        B.tap(c, 0, ["B"], hold=3, release=60)
        B.tap(c, 0, ["DUP"], hold=4, release=40)
        B.boot_to_css(c, 0)
    B.step(c, 180)


def run_tape(c) -> list[tuple[str, list[str], list[str]]]:
    """The paused machine through the tape: per step the scene and MEM1/MEM2 4 KiB chunk hashes."""
    out = []
    for tapes, frames in TAPE:
        for port, tape in tapes.items():
            c.pad_script(port, tape, start="next")
        c.frame_advance(frames)
        r = c.call("mem_chunk_hashes", chunk=4096)
        out.append((B.read_scene(c.read_mem).scene.name, r["mem1"], r["mem2"]))
    return out


def chunk_diff(a, b) -> list[set[int]]:
    res = []
    for (_, m1a, m2a), (_, m1b, m2b) in zip(a, b):
        d = {0x80000000 + i * 4096 for i, (x, y) in enumerate(zip(m1a, m1b)) if x != y}
        d |= {0x90000000 + i * 4096 for i, (x, y) in enumerate(zip(m2a, m2b)) if x != y}
        res.append(d)
    return res


def add_plugin(card: Path, folder: str, plugin: Path) -> None:
    patch_sd.patch_image(card, [(plugin.read_bytes(), f"/{folder}/pf/plugins/{patch_sd.plugin_sd_path(plugin).rsplit('/', 1)[1]}")])


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--mod-card", type=Path, required=True, help="the mod's SD card image (a copy: the plugin is added)")
    ap.add_argument("--mod-folder", required=True, help="the mod's folder on its card (Cobalt)")
    ap.add_argument("--mod-boot", type=Path, required=True, help="the mod's boot file (its launcher .dol)")
    ap.add_argument("--out", type=Path, required=True, help="a folder for the states and screenshots")
    ap.add_argument("--exe", type=Path, default=paths.dolphin_nogui())
    ap.add_argument("--plugin", type=Path, default=paths.plugin_path())
    ap.add_argument("--video", default="D3D11")
    a = ap.parse_args()
    a.out.mkdir(parents=True, exist_ok=True)
    mod_state, pp_state = a.out / "mod_css.sav", a.out / "pplus_css.sav"
    report: dict = {}
    failed: list[str] = []

    add_plugin(a.mod_card, a.mod_folder, a.plugin)
    with instance("gameswitch-mod", a.exe, card=a.mod_card, boot=a.mod_boot, video=a.video) as inst:
        c = inst.client
        wait_disc(c)
        s, _ = wait_build(c)
        mod_key = s["build"]
        to_css(c)
        c.pause()
        c.save_state(mod_state)
        # Both native runs start from the loaded state, as the switched ones do (a run straight on
        # from the live machine differs in ~100 chunks: the state does not hold everything).
        c.load_state(mod_state)
        native1 = run_tape(c)
        c.load_state(mod_state)
        native2 = run_tape(c)
    print(f"{a.mod_folder} native: build {mod_key}; tape {[x[0] for x in native1]}")

    inst = instance("gameswitch-pplus", a.exe, card=None, boot="netplay", video=a.video)
    inst.create()
    pp_card = inst.user_dir / "Wii" / "sd.raw"
    add_plugin(pp_card, "Project+", a.plugin)
    pp_boot = str(inst.boot_path())
    with inst:
        c = inst.client
        wait_disc(c)
        s, _ = wait_build(c)
        pp_key = s["build"]
        to_css(c)
        c.save_state(pp_state)
        print(f"Project+ native: build {pp_key}")

        c.call("config_set", system="Dolphin", section="General", key="WiiSDCardPath", value=str(a.mod_card), layer="current")
        c.load_state(mod_state)
        B.step(c, 120)
        plain = c.call("game_bridge_status").get("build")
        report["plain_load_state_build"] = plain
        print(f"plain load_state: Dolphin names {plain} ({'stale' if plain == pp_key else 'ok'})")
        c.call("config_set", system="Dolphin", section="General", key="WiiSDCardPath", value=str(pp_card), layer="current")
        c.load_state(pp_state)
        B.step(c, 60)

        c.pause()
        r = c.call("switch_game", card=str(a.mod_card), state=str(mod_state), boot=str(a.mod_boot))
        switched1 = run_tape(c)
        c.load_state(mod_state)
        switched2 = run_tape(c)
        c.resume()
        s, took = wait_build(c, mod_key, 15)
        c.screenshot(a.out / "switched_match.png")
        report["first_switch"] = r
        if s.get("build") != mod_key:
            failed.append(f"after switch_game Dolphin names {s.get('build')}, not {mod_key}")
        scenes = [x[0] for x in switched1]
        if scenes != [x[0] for x in native1] or scenes[-1] != "IN_MATCH":
            failed.append(f"tape after the switch: {scenes}, native {[x[0] for x in native1]}")
        noise = [x | y for x, y in zip(chunk_diff(native1, native2), chunk_diff(switched1, switched2))]
        extra = [sorted(d & e - n) for d, e, n in zip(chunk_diff(native2, switched1), chunk_diff(native2, switched2), noise)]
        report["chunks_native_vs_native"] = [len(d) for d in chunk_diff(native1, native2)]
        report["chunks_native_vs_switched"] = [len(d) for d in chunk_diff(native2, switched1)]
        report["chunks_switched_only"] = [[hex(x) for x in e] for e in extra]
        print(f"switch_game: {r['total_ms']:.0f} ms (read {r['read_ms']:.0f}, undo {r['undo_ms']:.0f}, load {r['load_ms']:.0f});"
              f" plugin and key back after {took and took * 1000:.0f} ms; tape {scenes}")
        print(f"chunks differing: native vs native {report['chunks_native_vs_native']},"
              f" native vs switched {report['chunks_native_vs_switched']}, switched only {[len(e) for e in extra]}")
        if any(extra):
            failed.append(f"memory only the switched machine has: {report['chunks_switched_only']}")

        c.call("game_switch_prepare", state=str(mod_state))
        c.call("game_switch_prepare", state=str(pp_state))
        report["prepared"] = []
        for _ in range(3):
            for card, state, boot, key in ((pp_card, pp_state, pp_boot, pp_key), (a.mod_card, mod_state, a.mod_boot, mod_key)):
                B.step(c, 120)
                r = c.call("switch_game", card=str(card), state=str(state), boot=str(boot))
                s, took = wait_build(c, key, 15)
                if s.get("build") != key:
                    failed.append(f"prepared switch: Dolphin names {s.get('build')}, not {key}")
                report["prepared"].append({**r, "key_ms": took and took * 1000})
        print("prepared switches (ms):", [round(x["total_ms"]) for x in report["prepared"]])

        bad = a.out / "not_a_state.sav"
        bad.write_bytes(b"x" * 100)
        try:
            c.call("switch_game", card=str(pp_card), state=str(bad), boot=pp_boot)
            failed.append("a file that is not a state was taken")
        except Exception as e:  # noqa: BLE001
            B.step(c, 30)
            if c.call("game_bridge_status").get("build") != mod_key:
                failed.append("after a refused switch the game is not as it was")
            print("not a state: refused:", str(e).split(": ", 1)[-1])

    (a.out / "report.json").write_text(json.dumps(report, indent=1))
    for f in failed:
        print("FAIL:", f)
    print("PASS" if not failed else "FAILED")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
