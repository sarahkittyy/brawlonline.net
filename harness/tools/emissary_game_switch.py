"""Game switch check for EmissaryRecomp (docs/design/game-switch.md §4.7): a recomp running Project+ becomes
another Brawl build (a mod) by loading that build's character select from a snapshot (`switch_game`, the recomp's
game_switch.cpp), with the build's SD card put in the slot, and back. The recomp's equivalent of game_switch.py
(Dolphin's): the same input tape, the same comparison.

1. The mod, booted natively (its card, its NETPLAY.GCT, its boot file for the build key) with our plugin on the card:
   its build key (game_bridge_status `build`), its CSS saved as a snapshot (`save_state`: the recomp's snapshot, made
   at the main loop's top), then the tape run twice from that snapshot loaded again (CSS -> stage select -> a few
   seconds of a match), guest memory hashed per 4 KiB chunk after each step of the tape.
2. Project+ with the plugin: `switch_game` into the mod: the mod's key must come back, and the tape run from the
   switched machine must differ from the native runs only in chunks that also differ between two native runs. Then
   switches back and forth (prepared snapshots), timed, and a file that is not a snapshot, which must be refused with
   the game going on.

    python harness/tools/emissary_game_switch.py --mod-card D:/x/cobalt.raw --mod-folder Cobalt \\
        --mod-boot "D:/x/Cobalt Launcher.dol" --out E:/brawl-online-testing/gameswitch-recomp/run1

PPHARNESS_RECOMP names the recomp build (as for the harness's recomp tests). The mod card is changed (the plugin is
added under /<folder>/pf/plugins): pass a copy, on the drive of PPHARNESS_INSTANCES (it is hard-linked into the
instance). The tape is game_switch.py's (written for Cobalt X 1.34's and P+'s CSS).
"""

from __future__ import annotations

import argparse
import json
import os
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "harness"))
sys.path.insert(0, str(ROOT / "harness" / "tools"))
sys.path.insert(0, str(ROOT / "tools" / "sdcard"))

from game_switch import add_plugin, chunk_diff, run_tape, to_css, wait_build  # noqa: E402
from ppharness import brawl as B  # noqa: E402
from ppharness import paths  # noqa: E402
from ppharness.recomp import RecompInstance  # noqa: E402


class Build(RecompInstance):
    """A recomp instance of one build: its card (hard-linked in), its folder's NETPLAY.GCT as the codes, and its boot
    file as the build's key (BRAWL_ONLINE_BOOT_FILE); None: the template's (Project+)."""

    def __init__(self, name: str, *, card: Path | None, folder: str, boot: Path | None, plugin: Path):
        super().__init__(name, boot="netplay")
        self.card, self.folder, self.boot, self.plugin = card, folder, boot, plugin

    def boot_file(self) -> Path | None:
        return self.boot or super().boot_file()

    def _prepare_recomp(self) -> Path:
        sd = self._need_dir() / "Wii" / "sd.raw"
        if self.card is not None:
            sd.unlink(missing_ok=True)
            os.link(self.card, sd)
        else:
            add_plugin(sd, self.folder, self.plugin)
        before = os.environ.get("PPHARNESS_MOD_FOLDER")
        os.environ["PPHARNESS_MOD_FOLDER"] = self.folder
        try:
            return super()._prepare_recomp()
        finally:
            if before is None:
                os.environ.pop("PPHARNESS_MOD_FOLDER", None)
            else:
                os.environ["PPHARNESS_MOD_FOLDER"] = before

    @property
    def card_path(self) -> Path:
        return self._need_dir() / "Wii" / "sd.raw"


def plug_second(c) -> None:
    """A controller in port 2 as well, at rest, for good: Dolphin's test instances have standard controllers in ports
    1 and 2, the recomp's harness only in port 1 unless a port is set (a scripted port reads "no controller" again
    when its script ends, and its player leaves the character select)."""
    B.neutral(c, 1)
    B.step(c, 30)


def dump(c, a, run: str) -> None:
    for addr in [int(x, 16) for x in a.dump.split(",") if x.strip()]:
        (a.out / f"{run}_{addr:08x}.bin").write_bytes(c.read_mem(addr, 4096))


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--mod-card", type=Path, required=True, help="the mod's SD card image (a copy: the plugin is added)")
    ap.add_argument("--mod-folder", required=True, help="the mod's folder on its card (Cobalt)")
    ap.add_argument("--mod-boot", type=Path, required=True, help="the mod's boot file (its launcher .dol)")
    ap.add_argument("--out", type=Path, required=True, help="a folder for the snapshots and screenshots")
    ap.add_argument("--plugin", type=Path, default=paths.plugin_path())
    ap.add_argument("--switches", type=int, default=3, help="prepared switches each way")
    ap.add_argument("--dump", default="", help="4 KiB chunks (hex addresses, comma separated) saved after each run's tape")
    a = ap.parse_args()
    a.out.mkdir(parents=True, exist_ok=True)
    mod_state, pp_state = a.out / "mod_css.emgs", a.out / "pplus_css.emgs"
    report: dict = {}
    failed: list[str] = []

    add_plugin(a.mod_card, a.mod_folder, a.plugin)
    # A match has threads the character select does not (11 against 9 at Cobalt's and P+'s): a snapshot of the CSS
    # does not load inside one, so each tape runs in a game of its own.
    native: list = []
    mod_key = ""
    for n in range(2):
        with Build(f"gs-mod{n}", card=a.mod_card, folder=a.mod_folder, boot=a.mod_boot, plugin=a.plugin) as inst:
            c = inst.client
            t0 = time.perf_counter()
            s, _ = wait_build(c, timeout=120)
            mod_key = s["build"]
            to_css(c)
            plug_second(c)
            c.pause()
            if n == 0:
                report["mod_boot_to_css_s"] = time.perf_counter() - t0
                t = time.perf_counter()
                c.save_state(mod_state)
                report["mod_snapshot_ms"] = (time.perf_counter() - t) * 1000
                report["mod_snapshot_bytes"] = mod_state.stat().st_size
            # Every run starts from the snapshot loaded (its own build's here), as the switched ones do.
            report[f"native_load{n}"] = c.call("load_state", path=str(mod_state), card=str(a.mod_card))
            native.append(run_tape(c))
            dump(c, a, f"native{n}")
    print(f"{a.mod_folder} native: build {mod_key}; boot to CSS {report['mod_boot_to_css_s']:.1f} s; snapshot"
          f" {report['mod_snapshot_bytes'] >> 20} MiB in {report['mod_snapshot_ms']:.0f} ms; tape {[x[0] for x in native[0]]}")

    switched: list = []
    pp_key = ""
    report["prepared"] = []
    for n in range(2):
        with Build(f"gs-pplus{n}", card=None, folder="Project+", boot=None, plugin=a.plugin) as inst:
            c = inst.client
            pp_card, pp_boot = inst.card_path, inst.boot_file()
            s, _ = wait_build(c, timeout=120)
            pp_key = s["build"]
            to_css(c)
            plug_second(c)
            c.pause()
            if n == 0:
                c.save_state(pp_state)
                print(f"Project+ native: build {pp_key}")
                r = c.call("switch_game", card=str(a.mod_card), state=str(mod_state), boot=str(a.mod_boot))
                report["first_switch"] = r
                c.resume()
                s, took = wait_build(c, mod_key, 15)
                report["first_switch_key_ms"] = took and took * 1000
                if s.get("build") != mod_key:
                    failed.append(f"after switch_game the core names {s.get('build')}, not {mod_key}")
                B.step(c, 30)
                try:
                    c.screenshot(a.out / "switched_css.png")
                except Exception as e:  # noqa: BLE001
                    print("screenshot:", e)
                print(f"switch_game: {r['total_ms']:.0f} ms (read {r['read_ms']:.0f}, wait {r['wait_ms']:.0f},"
                      f" check {r['check_ms']:.0f}, load {r['load_ms']:.0f}); key back after {took and took * 1000:.0f} ms")
                c.pause()
                c.call("load_state", path=str(mod_state), card=str(a.mod_card))
            else:
                # Back and forth from prepared snapshots, timed, ending in the mod: its tape runs after them all.
                c.call("game_switch_prepare", state=str(mod_state))
                c.call("game_switch_prepare", state=str(pp_state))
                c.resume()
                for _ in range(a.switches):
                    for card, state, boot, key in ((a.mod_card, mod_state, a.mod_boot, mod_key), (pp_card, pp_state, pp_boot, pp_key)):
                        B.step(c, 120)
                        r = c.call("switch_game", card=str(card), state=str(state), boot=str(boot))
                        s, took = wait_build(c, key, 15)
                        if s.get("build") != key:
                            failed.append(f"prepared switch: the core names {s.get('build')}, not {key}")
                        report["prepared"].append({**r, "to": key, "key_ms": took and took * 1000})
                print("prepared switches, total (ms):", [round(x["total_ms"]) for x in report["prepared"]],
                      "load (ms):", [round(x["load_ms"]) for x in report["prepared"]])
                bad = a.out / "not_a_snapshot.emgs"
                bad.write_bytes(b"x" * 100)
                try:
                    c.call("switch_game", card=str(a.mod_card), state=str(bad), boot=str(a.mod_boot))
                    failed.append("a file that is not a snapshot was taken")
                except Exception as e:  # noqa: BLE001
                    B.step(c, 30)
                    if c.call("game_bridge_status").get("build") != pp_key:
                        failed.append("after a refused switch the game is not as it was")
                    print("not a snapshot: refused:", str(e).split(": ", 1)[-1])
                c.pause()
                c.call("switch_game", card=str(a.mod_card), state=str(mod_state), boot=str(a.mod_boot))
            switched.append(run_tape(c))
            dump(c, a, f"switched{n}")
            if n == 1:
                try:
                    c.screenshot(a.out / "switched_match.png")
                except Exception as e:  # noqa: BLE001
                    print("screenshot:", e)

    native1, native2 = native
    switched1, switched2 = switched
    scenes = [x[0] for x in switched1]
    if scenes != [x[0] for x in native1] or [x[0] for x in switched2] != scenes or scenes[-1] != "IN_MATCH":
        failed.append(f"tapes: switched {scenes} / {[x[0] for x in switched2]}, native {[x[0] for x in native1]}")
    noise = [x | y for x, y in zip(chunk_diff(native1, native2), chunk_diff(switched1, switched2))]
    extra = [sorted(d & e - n) for d, e, n in zip(chunk_diff(native2, switched1), chunk_diff(native2, switched2), noise)]
    report["chunks_native_vs_native"] = [len(d) for d in chunk_diff(native1, native2)]
    report["chunks_switched_vs_switched"] = [len(d) for d in chunk_diff(switched1, switched2)]
    report["chunks_native_vs_switched"] = [len(d) for d in chunk_diff(native2, switched1)]
    report["chunks_switched_only"] = [[hex(x) for x in e] for e in extra]
    for name, (x, y) in {"native_native": (native1, native2), "switched_switched": (switched1, switched2),
                         "native_switched": (native2, switched1), "native_switched2": (native2, switched2)}.items():
        report[f"which_{name}"] = [[hex(v) for v in sorted(d)] for d in chunk_diff(x, y)]
    print(f"tape {scenes}; chunks differing: native vs native {report['chunks_native_vs_native']},"
          f" switched vs switched {report['chunks_switched_vs_switched']},"
          f" native vs switched {report['chunks_native_vs_switched']}, switched only {[len(e) for e in extra]}")
    if any(extra):
        failed.append(f"memory only the switched machine has: {report['chunks_switched_only']}")

    (a.out / "report.json").write_text(json.dumps(report, indent=1))
    for f in failed:
        print("FAIL:", f)
    print("PASS" if not failed else "FAILED")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
