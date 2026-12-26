#!/usr/bin/env python3
"""Which stage code plays the same whatever its stage looks like (docs/design/stages.md §1.1).

The launcher puts stage skins on a layout only when the code it runs is in `launcher/src-tauri/crates/stages/src/proven.txt`.
This plays what `examples/module_proofs.rs` (ppo-stages) made for a build's other code: each layout as it is, with nothing
to see and with its animations half as long, a fighter for 50 seconds on each. The code is proven when the fighter and the
game's random numbers end the same all three times.

    cargo run --release -p ppo-stages --example module_proofs -- <card> /vBrawl/pf <extracted disc> <files> > vbrawl.jsonl
    python harness/tools/stage_modules.py --exe <DolphinNoGUI.exe> --work <folder> --name "vBrawl V4" vbrawl.jsonl

All of it plays in Project+, whose card gets the build's code and stage in the place of one of its own: a stage's code
is the same in every build. Prints the lines for proven.txt, and why any other isn't there. `<work>` keeps a card (2 GB),
the results (played again only with --again) and pictures.
"""
from __future__ import annotations

import argparse
import concurrent.futures as cf
import json
import os
import shutil
import struct
import sys
import time
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[2]
for sub in ("harness", "harness/tests", "tools/sdcard"):
    sys.path.insert(0, str(ROOT / sub))
import fat32  # noqa: E402
import patch_sd  # noqa: E402
import test_skin_preview as preview  # noqa: E402
from ppharness import brawl as B  # noqa: E402
from ppharness.instance import DolphinInstance, InstanceConfig, InstanceError  # noqa: E402
from test_online_game import PLUGIN  # noqa: E402
from test_skin_memory import blocks  # noqa: E402

PF = "/Project+/pf/"
SETS = ("stock", "bare", "hurried")
HEAP = "StageInstance"
FRAMES = 3000
#: Stages that no match is played on (layouts.rs `is_played`), and those whose own code sets the match up.
NOT_PLAYED = {0x26, 0x28, *range(0x34, 0x40)}


def slots(card: Path) -> dict[int, str]:
    """Project+'s stages, with the `.param` each picks without buttons."""
    out = {}
    with open(card, "rb") as f:
        vol = fat32.Fat32(f)
        for path, e in vol.walk(PF + "stage/stageslot"):
            if e.is_dir or not path.lower().endswith(".asl"):
                continue
            b = vol.read_file(path)
            try:
                stage = int(path.rsplit("/", 1)[1][:-4], 16)
            except ValueError:   # (Subspace's bosses' have names.)
                continue
            count, names = struct.unpack(">HH", b[4:8])
            for flags, at in struct.iter_unpack(">HH", b[8:8 + 4 * count]):
                if flags == 0 and stage not in NOT_PLAYED and stage < 0x40:
                    out[stage] = b[names + at:].split(b"\0", 1)[0].decode("latin1")
    return out


class Pages:
    """A card with what is written to it kept in memory, by pages."""
    P = 4096

    def __init__(self, f: Any) -> None:
        self.f, self.d, self.at = f, {}, 0
        self.n = f.seek(0, 2)

    def seek(self, to: int, whence: int = 0) -> int:
        self.at = {0: 0, 1: self.at, 2: self.n}[whence] + to
        return self.at

    def tell(self) -> int:
        return self.at

    def page(self, i: int) -> bytes:
        if i in self.d:
            return self.d[i]
        self.f.seek(i * self.P)
        return self.f.read(self.P)

    def read(self, n: int = -1) -> bytes:
        n = max(0, min(n if n >= 0 else self.n, self.n - self.at))
        a, self.at = self.at, self.at + n
        pages = range(a // self.P, (a + n + self.P - 1) // self.P)
        if not any(i in self.d for i in pages):
            self.f.seek(a)
            return self.f.read(n)
        return b"".join(bytes(self.page(i)) for i in pages)[a % self.P:a % self.P + n]

    def write(self, b: bytes) -> int:
        k = 0
        while k < len(b):
            i, o = divmod(self.at + k, self.P)
            m = min(self.P - o, len(b) - k)
            if i not in self.d:
                self.d[i] = bytearray(self.page(i))
            self.d[i][o:o + m] = b[k:k + m]
            k += m
        self.at += len(b)
        return len(b)

    def flush(self) -> None:
        pass


def overlay(base: Path, files: dict[str, bytes], out: Path) -> None:
    """The overlay (Dolphin's SDCardStorage.h) that puts `files` on the card `base`."""
    with open(base, "rb") as f:
        card = Pages(f)
        vol = fat32.Fat32(card, writable=True)
        for path, data in files.items():
            vol.write_file(path, data)
        vol.flush()
    runs: list[tuple[int, bytearray]] = []
    for i in sorted(card.d):
        if runs and runs[-1][0] + len(runs[-1][1]) == i * card.P:
            runs[-1][1].extend(card.d[i])
        else:
            runs.append((i * card.P, bytearray(card.d[i])))
    out.write_bytes(b"BOSDOVL1" + struct.pack("<II", len(runs), 0)
                    + b"".join(struct.pack("<QII", a, len(d), 0) + bytes(d) for a, d in runs))


class Bench:
    def __init__(self, work: Path, exe: Path) -> None:
        self.work, self.exe = work, exe
        self.card, self.template = work / "base.raw", work / "template"
        work.mkdir(parents=True, exist_ok=True)
        (work / "shots").mkdir(exist_ok=True)
        if not self.template.exists():
            source = ROOT / "run" / "template-user"
            big = {"Load", "Logs", "Maps", "SavedAssembly", "ResourcePacks"}
            shutil.copytree(source, self.template, ignore=lambda d, names: [
                n for n in names if n.startswith("sd.raw") or (Path(d) == source and n in big)])
            (self.template / "Load").mkdir(exist_ok=True)
            (self.template / "Wii" / "sd.raw").write_bytes(bytes(1 << 20))
        if not self.card.exists():
            part = self.card.with_suffix(".part")
            shutil.copyfile(patch_sd.TEMPLATE_SD, part)
            with open(part, "r+b") as f:
                vol = fat32.Fat32(f, writable=True)
                # (Room for the files: the custom songs aren't heard here.)
                for path in [p for p, e in vol.walk(PF + "sound/strm") if not e.is_dir][:150]:
                    vol.delete(path)
                vol.write_file(patch_sd.plugin_sd_path(PLUGIN), PLUGIN.read_bytes())
                vol.flush()
            os.replace(part, self.card)
        self.slots = slots(self.card)

    def session(self, name: str, items: list[dict[str, Any]]) -> dict[str, Any]:
        """Plays them one after another in one game, to the first that doesn't start or stops."""
        comm, status_file, over = (self.work / f"{name}{end}" for end in (".json", ".json.status.json", ".overlay"))
        for f in (comm, status_file):
            f.unlink(missing_ok=True)
        files: dict[str, bytes] = {}
        for it in items:
            files.update(it["files"])
        overlay(self.card, files, over)
        cfg = InstanceConfig(cpu_thread=True, video_backend="D3D11", emulation_speed=0.0, dolphin_ini={"DSP": {"Volume": 0}},
                             config_args=(f"Dolphin.General.WiiSDCardPath={self.card}", f"Dolphin.Core.WiiSDCardOverlay={over}"))
        inst = DolphinInstance(name, exe=self.exe, config=cfg, client_timeout=60.0, template=self.template)
        inst.create()

        def send(it: dict[str, Any]) -> None:
            replay = self.work / f"{name}.brep"
            preview.make_preview(replay, B.CHAR_KIND["mario"], 0, it["slot"], 99)
            part = comm.with_suffix(".part")
            part.write_text(json.dumps({"mode": "normal", "replay": str(replay), "commandId": it["key"], "preview": True}))
            for _ in range(100):
                try:
                    os.replace(part, comm)
                    return
                except PermissionError:   # (Dolphin is reading it.)
                    time.sleep(0.05)
            os.replace(part, comm)

        def status() -> dict[str, Any]:
            try:
                return json.loads(status_file.read_text())
            except (OSError, ValueError):
                return {}

        done: dict[str, Any] = {}
        try:
            send(items[0])
            inst.config.extra_args = ("-i", str(comm))
            inst.launch()
            inst.connect()
            for n, it in enumerate(items):
                if n:
                    send(it)
                done[it["key"]] = r = self.play(inst, it, status, 120 if n == 0 else 75)
                # (The random numbers go on from the stages before it in this game.)
                r["after"] = [x["x"]["id"] for x in items[:n]]
                print(name, it["key"], {k: v for k, v in r.items() if k != "random"}, flush=True)
                if r["why"]:
                    break
        finally:
            inst.kill()
            try:
                inst.cleanup(True)
            except InstanceError as e:   # (Its folder is still in use: the results are what counts.)
                print(name, e, flush=True)
            for f in (over, comm, status_file, self.work / f"{name}.brep"):
                f.unlink(missing_ok=True)
        return done

    def play(self, inst: DolphinInstance, it: dict[str, Any], status: Any, limit: float) -> dict[str, Any]:
        start = moved = time.monotonic()
        last, seen = None, False
        while True:
            s = status()
            if s.get("commandId") == it["key"]:
                frame = s.get("frame", -1)
                if s.get("state") == "error":
                    return {"why": f"error: {s.get('error')}"}
                if frame != last:
                    last, moved = frame, time.monotonic()
                seen |= 0 <= frame < FRAMES - 20
                if (seen or time.monotonic() - start > 5) and (frame >= FRAMES - 1 or s.get("at_end")):
                    break
            now = time.monotonic()
            if not inst.is_running():
                return {"why": "the game closed"}
            if now - start > limit or (now - moved > 25 and last not in (None, -1)):
                return {"why": f"stands still at {last}"}
            time.sleep(0.05)
        c = inst.client

        def look() -> tuple[Any, ...]:
            p = [q for q in B.read_players(c.read_mem) if q.port == 0 and q.x is not None]
            # (None: it is out just then. The ground of Brawl's Green Hill breaks.)
            return ((p[0].x, p[0].y, p[0].action) if p else None, c.read_mem(B.MTRAND_DEFAULT, 8).hex(),
                    c.read_mem(B.MTRAND_OTHER, 8).hex())
        # (The replay stands at its last frame.)
        a, same, end = look(), 0, time.monotonic() + 15
        while same < 5 and time.monotonic() < end:
            time.sleep(0.1)
            b = look()
            same, a = (same + 1 if a == b else 0), b
        if same < 5:
            return {"why": "never at rest"}
        try:
            c.screenshot(str(self.work / "shots" / f"{it['key']}.png"))
        except Exception as e:   # noqa: BLE001  (No picture: the game isn't running, whatever the status says.)
            return {"why": f"no picture: {e!r}"[:200]}
        heap = next(h for h in B.read_heap_table(c.read_mem) if h.name == HEAP)
        return {"why": None, "fighter": a[0], "random": a[1:], "took": sum(n for _, n, free in blocks(c, heap.start, heap.end) if not free)}


def groups(items: list[dict[str, Any]], slots_: dict[int, str], most: int) -> list[list[dict[str, Any]]]:
    """Shares them among games: a place of the stage select, a stage's file and a module once in each."""
    out: list[list[dict[str, Any]]] = []
    for it in items:
        for g in [*out, None]:
            if g is None:
                out.append(g := [])
            names = {n for x in g for n in x["names"]}
            free = [s for s in slots_ if all(x["slot"] != s for x in g)]
            if len(g) < most and free and not names & it["names"]:
                it["slot"] = it["stage"] if it["stage"] in free else free[-1]
                g.append(it)
                break
    return out


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("proofs", type=Path, nargs="+", help="what module_proofs printed")
    ap.add_argument("--exe", type=Path, required=True)
    ap.add_argument("--work", type=Path, required=True)
    ap.add_argument("--name", default="", help="the build and its version, for the list")
    ap.add_argument("--only", help="the modules whose name has this")
    ap.add_argument("--games", type=int, default=1, help="at a time")
    ap.add_argument("--most", type=int, default=20, help="stages in one game")
    ap.add_argument("--again", action="store_true")
    a = ap.parse_args()
    preview.FRAMES = FRAMES
    bench = Bench(a.work, a.exe)
    kept = a.work / "results.jsonl"
    results: dict[str, Any] = {}
    if kept.exists() and not a.again:
        results = {r["key"]: r for r in map(json.loads, kept.read_text().splitlines())}
    layouts, seen = [], set()
    for line in (line for f in a.proofs for line in f.read_text().splitlines()):
        x = json.loads(line)
        if a.only and a.only not in x["module"]:
            continue
        if set(x.get("sets", {})) != set(SETS):
            print("not played:", x["module"], x["layout"], x.get("why") or x.get("error"))
            continue
        x["id"] = f"{x['key'].replace(':', '-')}-{x['layout']}"
        if x["id"] not in seen:
            seen.add(x["id"])
            layouts.append(x)

    def items(which: str) -> list[dict[str, Any]]:
        return [{"key": f"{x['id']}-{which}", "stage": x["stage"], "x": x, "which": which,
                 "names": {x["module"], *(f[0].lower() for f in x["sets"][which])}} for x in layouts]

    def fill(it: dict[str, Any]) -> None:
        x = it["x"]
        it["files"] = {f"{PF}module/{x['module']}": Path(x["code"]).read_bytes(),
                       f"{PF}stage/stageinfo/{bench.slots[it['slot']]}.param": bytes(x["param"]),
                       **{f"{PF}stage/melee/{name}": Path(host).read_bytes() for name, host, _ in x["sets"][it["which"]]}}

    def work(n: int, which: str, group: list[dict[str, Any]]) -> None:
        todo, part, missed = [it for it in group if it["key"] not in results], 0, 0
        while todo:
            for it in todo:
                fill(it)
            try:
                got = bench.session(f"sm-{os.getpid()}-{n}-{which}-{part}", todo)
            except InstanceError as e:   # (Two games at a time can get the same port.)
                print(which, str(e).splitlines()[0], flush=True)
                got = {}
            part += 1
            for key, r in got.items():
                results[key] = json.loads(json.dumps({"key": key, **r}))   # (As those of an earlier run are.)
                with kept.open("a") as f:
                    f.write(json.dumps(results[key]) + "\n")
            todo = [it for it in todo if it["key"] not in got]
            missed = 0 if got else missed + 1
            if missed == 3:
                raise RuntimeError("the game never started")

    # (The places are the same for the three sets of a layout: the stock one's are given to the others.)
    shared = groups(items("stock"), bench.slots, a.most)
    jobs = []
    for n, g in enumerate(shared):
        for which in SETS:
            jobs.append((n, which, [{**it, "key": f"{it['x']['id']}-{which}", "which": which} for it in g]))
    with cf.ThreadPoolExecutor(a.games) as pool:
        for f in [pool.submit(work, *j) for j in jobs]:
            f.result()

    by: dict[str, list[dict[str, Any]]] = {}
    for x in layouts:
        by.setdefault(x["key"], []).append(x)
    print("\nproven.txt:")
    bad = []
    for key, of in by.items():
        own, why = 0, []
        for x in of:
            got = {w: results[f"{x['id']}-{w}"] for w in SETS}
            failed = [f"{w} {r['why']}" for w, r in got.items() if r["why"]]
            if failed:
                why.append(f"{x['layout']}: {failed}")
                continue
            for w in SETS[1:]:
                if got[w].get("after") != got["stock"].get("after"):
                    why.append(f"{x['layout']}: {w} played after other stages than stock, play it --again")
                    continue
                for what in ("fighter", "random"):
                    if got[w][what] != got["stock"][what]:
                        why.append(f"{x['layout']}: {what} other than stock with {w}")
            own = max(own, *(got[w]["took"] - max(f[2] or 0 for f in x["sets"][w]) for w in SETS))
        # (What models take is reckoned to some 25 KB.)
        line = f"{key} {(own + 25_000) // 1000 * 1000} {of[0]['module']} ({a.name})"
        if why:
            bad.append((line, why))
        else:
            print(line)
    for line, why in bad:
        print("NOT:", line, *why, sep="\n    ")
    return 0


if __name__ == "__main__":
    sys.exit(main())
