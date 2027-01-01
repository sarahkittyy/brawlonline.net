"""Plays a replay's inputs on the Wii of the test bench in a real online match, to film a TV with nobody at the
controllers:

    python tools/wii/play_replay.py "<replay>.brep" [--ping 45]

The Wii and a player on this PC (bench_match.py: a hidden Dolphin behind a line as long as asked) meet in Direct, pick the
replay's fighters and stage, and each side's inputs are the replay's, frame by frame. So the connection, the ping on the
screen and the rollback are real, only the hands are not. Made for the plugin the bench has published last (its .elf
files name `submit`). The replay has to be of two players; a room's automatic L-cancel is taken over, its other rules are
not. The Wii gets port 1 or 2 as its account's hash decides (--account, another opponent, can turn it around), and that
port's fighter. It goes as the replay did for the first game of a set whose port 1 is the Wii: the host's seed is then
given too. For a later game of a set give --seed: another seed whose game 0 starts g_mtRand as this one's game did
(matchSeeds in game-code's wii/setup.cpp; trying all 2^32 takes seconds in C, and most games have one). Each run is logged
in its folder under run/staging/wii/matches (run.txt).
"""
from __future__ import annotations

import argparse
import contextlib
import json
import os
import struct
import subprocess
import sys
import tempfile
import threading
import time
from collections import deque
from pathlib import Path
from types import SimpleNamespace
from typing import Any

import bench
import bench_match as BM
import bench_try

sys.path.insert(0, str(bench.ROOT / "harness"))
from ppharness import brawl as B  # noqa: E402
from ppharness import replay as R  # noqa: E402
from ppharness.wii_console import BUTTONS  # noqa: E402

GO = 120                        # the game's frame that is a session's (and a replay's) first
FROM, COUNT, SEEN, TAPE = 0, 4, 8, 16   # in the block behind the code
CODE = 0x100
# In front of Link::submit(this, frame, pad): the pad becomes the tape's of that frame. Runs wherever it is put.
HOOK = """
    mflr 0; bcl 20,31,1f
1:  mflr 12; mtlr 0
    addi 12,12,data-1b
    stw 4,8(12)
    lwz 11,0(12); subf 10,11,4
    lwz 11,4(12); cmplw 10,11; bge 2f
    slwi 10,10,3; add 10,10,12; addi 10,10,16
    li 0,16; mtctr 0; addi 11,5,-4; li 0,0
3:  stwu 0,4(11); bdnz 3b
    lwz 11,0(10); lwz 9,4(10)
    srwi 8,11,16; stw 8,0(5); stw 8,4(5)
    sth 11,0x30(5); srwi 8,9,16; sth 8,0x32(5); sth 9,0x34(5)
2:  mflr 0; stw 0,4(1); stwu 1,-32(1); stw 28,16(1)
    lwz 12,back-data(12); mtctr 12; bctr
back: .long 0
    .org 0x100
data:
"""
FIRST = bytes.fromhex("7c0802a6900100049421ffe093810010")     # submit's own start, which the hook does in its place


def assembled() -> tuple[bytes, int]:
    """The hook's code and where in it the way back goes."""
    kit = bench_try.KIT
    with tempfile.TemporaryDirectory(dir=bench.DIR) as d:
        (Path(d) / "a.s").write_text(HOOK, newline="\n")
        script = f"cd {bench.wsl_path(Path(d))} && {kit}as -mregnames -o a.o a.s && {kit}objcopy -O binary a.o a.bin && {kit}nm a.o"
        out = subprocess.run(["wsl", "-d", "Arch", "bash", "-c", script], capture_output=True, text=True)
        if out.returncode:
            raise SystemExit(out.stderr)
        code = (Path(d) / "a.bin").read_bytes()
    back = next(int(x.split()[0], 16) for x in out.stdout.splitlines() if x.endswith(" back"))
    assert len(code) == CODE, len(code)
    return code, back


class Seed:
    """The replay's random numbers: starting sides, tripping turnips and all. The Wii makes a session's seed as its host;
    Lobby::configure takes this one instead (over its check of a later game's, which this makes the same)."""
    AT, WAS = 0x38, bytes.fromhex("41820014807e01dc3b8000007c03e84040820118")

    def __init__(self, c: Any, names: Any, seed: int) -> None:
        self.c, self.on = c, False
        self.at = next(e[0] for e in names.entries if e[2] == "plugin" and e[3].startswith("configure (wii::Lobby)")) + self.AT
        if c.read_mem(self.at, 20) != self.WAS:
            raise SystemExit("Lobby::configure is not the one this was made for (or start the game again)")
        # lis r29, ori r29, li r28 as it was, two nops
        c.write_mem(self.at, struct.pack(">5I", 0x3FA00000 | seed >> 16, 0x63BD0000 | seed & 0xFFFF, 0x3B800000, 0x60000000, 0x60000000))
        self.on = True

    def close(self) -> None:
        if self.on:
            self.c.write_mem(self.at, self.WAS)
            self.on = False


def tape_of(rep: R.Replay, port: int) -> bytes:
    """8 bytes a frame from the session's first: buttons, both sticks, both triggers."""
    out = bytearray(8 * rep.first_frame)
    for f in range(rep.first_frame, rep.last_frame + 1):
        p = rep.pad(f, port)
        out += p[2:4] + p[0x30:0x36]
    return bytes(out)


def pads_of(tape: bytes) -> list[list[int]]:
    """The same as pad_tape's rows, without their times."""
    return [[buttons, x + 128, y + 128, cx + 128, cy + 128, left, right]
            for buttons, x, y, cx, cy, left, right in struct.iter_unpack(">H4b2B", tape)]


class Tape:
    """The replay's port on the Wii: in its network heap, which neither a match nor the rollback touches."""

    def __init__(self, c: Any, names: Any, tape: bytes, hook: tuple[bytes, int]) -> None:
        self.c, self.block, self.on = c, 0, False
        self.submit = next(e[0] for e in names.entries if e[2] == "plugin" and e[3].startswith("submit (wii::Link)"))
        self.link = names.variable("link1v1__3wii")
        if c.read_mem(self.submit, 16) != FIRST:
            raise SystemExit("Link::submit is not the one this was made for (or an earlier run's hook is still in it: start the game again)")
        need = CODE + TAPE + len(tape) + 64
        pool = c.read_u32(bench_try.TABLE + 16 * 6 + 4)
        if c.run(bench_try.LARGEST, pool) < need + 0x8000:
            raise SystemExit("No room for the tape on the console")
        self.block = c.run(bench_try.ALLOC, 6, need)
        self.at = (self.block + 31) & ~31
        code, back = hook
        c.write_mem(self.at + CODE, struct.pack(">4I", 0, 0, 0, 0) + tape)
        c.write_mem(self.at, code[:back] + struct.pack(">I", self.submit + 16) + code[back + 4:])
        self.frames = len(tape) // 8
        self.data = self.at + CODE
        # lis r12, ori, mtctr, bctr
        c.write_mem(self.submit, struct.pack(">4I", 0x3D800000 | self.at >> 16, 0x618C0000 | self.at & 0xFFFF, 0x7D8903A6, 0x4E800420))
        self.on = True

    def play(self) -> None:
        self.c.write_mem(self.data, struct.pack(">2I", 0, self.frames))

    def submitted(self) -> int:
        return int(self.c.read_u32(self.data + SEEN))

    def close(self) -> None:
        if self.on:
            self.on = False
            self.c.write_mem(self.submit, FIRST)
            time.sleep(0.1)
        if block := self.block:
            self.block = 0
            self.c.run(bench_try.FREE, block)


CELL, OTHER = 68, 64 * 68       # Link::Cell, and where Link::other begins (link.h)


TAGS, TAG = 0x90172E20, 0x124      # the save's name tags: ten bytes of name, and at 0x14 the GameCube controller's layout
PLAIN = bytes.fromhex("0303040a0b0c000105020280")


def tag_with(c: Any, layout: bytes) -> int:
    raw = c.read_mem(TAGS, TAG * 120)
    for i in range(120):
        if raw[TAG * i] and raw[TAG * i + 0x14:TAG * i + 0x20] == layout:
            return i
    raise SystemExit(f"No name tag with the controls {layout.hex()} in this save")


class Far:
    """The PC's player. Its Dolphin reads the controller at each frame's start, or for a frame that came late as it was at the
    time the frame should have started; so the inputs are given to it ahead, by the clock, each changing in the middle between
    two frames. What arrives at the Wii tells which frame an input became (its input delay)."""
    T, AHEAD = 1e6 / 59.94, 6

    def __init__(self, pc: Any, tape: Tape, theirs: bytes) -> None:
        self.tape, self.theirs, self.pads = tape, theirs, pads_of(theirs)
        self.c = pc.c
        self.shift = 3 - GO                      # session's frame of an input - the game's frame after whose start it is set
        self.mark_at, self.seen, self.again = GO + 30, 0, 0
        self.stop = False
        self.error: BaseException | None = None
        self.thread = threading.Thread(target=self.run, daemon=True)
        self.thread.start()

    def row(self, g: int, start: float) -> list[int]:
        f = g + self.shift
        pad = self.pads[f] if 0 <= f < len(self.pads) else [0, 128, 128, 128, 128, 0, 0]
        if self.mark_at <= g < self.mark_at + 3:
            pad = [0, 128, 128, 131, 125, 0, 0]
        return [int(start + self.T * (g + 0.5)), *pad]

    def run(self) -> None:
        seen = given = 0                         # the game's frame; the last one with a row
        starts = deque[float](maxlen=12)         # when each of the newest frames began, as the time frame 0 would have
        used = 0.0                               # what the rows since the tape's start were timed with
        try:
            while not self.stop:
                g = struct.unpack(">I", self.c.read_mem(B.GAME_FRAME + 4, 4))[0]
                now = time.perf_counter() * 1e6
                if not seen and g > GO or g <= seen:     # the last scene's; the same, or one of a rollback's
                    time.sleep(0.0007)
                    continue
                seen = self.seen = g
                if g < GO - 20:
                    continue
                starts.append(now - self.T * g)
                if min(list(starts)[-3:]) > min(starts) + self.T / 2:    # it stood still and goes on from there
                    for _ in range(len(starts) - 3):
                        starts.popleft()
                start = min(starts)              # a frame is never seen before it began
                if given and abs(start - used) < self.T / 4 and given >= g:
                    used += (start - used) / 4
                    rows = [self.row(n, used) for n in range(given + 1, g + self.AHEAD + 1)]
                    if rows:
                        self.c.call("pad_tape", port=0, rows=rows, append=True)
                else:                            # the first, or the game stood still for a while: all of it again
                    self.again += bool(given)
                    used = start
                    self.c.call("pad_tape", port=0, rows=[self.row(n, used) for n in range(g - 20, g + self.AHEAD + 1)])
                given = g + self.AHEAD
        except BaseException as e:               # noqa: BLE001  (told by the other thread)
            self.error = e

    def close(self) -> None:
        self.stop = True
        self.thread.join(2)

    def arrived(self) -> dict[int, bytes]:
        """The PC's newest frames as the Wii has them: 8 bytes each, as on the tape."""
        raw = self.tape.c.read_mem(self.tape.link + OTHER, 64 * CELL)
        out = {}
        for i in range(64):
            tag = struct.unpack_from(">I", raw, CELL * i + 64)[0]
            if tag and (tag - 1) % 64 == i:
                p = raw[CELL * i:CELL * i + 64]
                out[tag - 1] = p[2:4] + p[0x30:0x36]
        return out

    def find(self) -> None:
        """Three frames of the C-stick a hair to the side, which no game notices: which frames did they become?"""
        mark, hit = bytes([0, 0, 0, 0, 3, 253, 0, 0]), set[int]()
        end = time.monotonic() + 60
        # Not a question to the console before they have arrived: while it agrees on the start with the PC, reads as large as
        # these held its network up so long that now and then it gave the match up there.
        while time.monotonic() < end and not self.error and self.seen < self.mark_at + 12:
            time.sleep(0.01)
        while time.monotonic() < end and not self.error and self.seen < GO + 85:
            hit |= {f for f, p in self.arrived().items() if p == mark}
            if hit and self.seen > max(hit) + GO + 20:
                self.shift = max(hit) - (self.mark_at + 2)
                return
            time.sleep(0.05)
        if self.error:
            raise SystemExit(f"The PC's player: {self.error}")
        bench.say(f"The PC's first inputs did not arrive ({sorted(hit)}); check() will say if they are off")

    def check(self) -> int | None:
        """How many frames the newest arrived inputs are off the tape; None: nobody moves."""
        got = {f: p for f, p in self.arrived().items() if f > 90}
        want = lambda f: self.theirs[8 * f:8 * f + 8]  # noqa: E731
        if len(got) < 40 or max(got) >= len(self.theirs) // 8 - 8 or len({want(f) for f in got}) < 4:
            return None
        for d in sorted(range(-8, 9), key=abs):
            if sum(self.close(p, want(f + d)) for f, p in got.items()) >= len(got) - 2:
                return d
        return 99

    @staticmethod
    def close(a: bytes, b: bytes) -> bool:
        return a[:2] == b[:2] and all(abs((x + 128) % 256 - (y + 128) % 256) <= 1 for x, y in zip(a[2:], b[2:]))


def play(a: argparse.Namespace, rep: R.Replay, stage: int, fighters: list[str], tapes: list[bytes]) -> None:
    cfg = bench.staging.load_config()
    address = bench.console_address(a.wii)
    M = BM.tests(cfg, bench.state()["dolphin"])
    T, S = M.T, M.T.online_set
    from ppharness.instance import DolphinInstance
    import bench_profile
    out = bench.DIR / "matches" / time.strftime("%m%d-%H%M%S-replay")
    out.mkdir(parents=True)
    say = bench.say

    def kept_say(text: str) -> None:
        say(text)
        with (out / "run.txt").open("a", encoding="utf-8") as f:
            f.write(f"{time.strftime('%H:%M:%S')} {text}\n")
    bench.say = kept_say
    os.environ["PPR_GPRB_SUGGEST"] = "0"         # the PC takes its controller at the frames' starts only
    hook = assembled()
    console = bench.link(a.wii)
    wii = M.WiiGame(SimpleNamespace(client=console, user_dir=out), SimpleNamespace(display_name="Wii"), out)
    who, me = BM.account_on(wii), bench.user_json(cfg, a.account)
    import hashlib
    import uuid

    def order(uid: str) -> bytes:                # the server's: port 1 is the lower one (server/crates/mm engine.rs)
        return hashlib.sha256(uuid.UUID(uid).bytes).digest()
    mine = 0 if order(who["uid"]) < order(me["uid"]) else 1
    bench.say(f"The Wii ({who['name']}) is port {mine + 1}: {fighters[mine]}; the PC ({me['displayName']}): {fighters[1 - mine]}")
    router, user, server, ini = BM.player(M, cfg, a.account, address, a.ping)
    made: list[Any] = []
    tape: Tape | None = None
    far: Far | None = None
    seed: Seed | None = None

    def factory(name: str, **kw: Any) -> Any:
        made.append(DolphinInstance(name, exe=bench.state()["dolphin"], keep=False, **kw))
        return made[-1]

    controls = [bytes.fromhex(rep.setup["match_setup"]["players"][i][2])[12:24] for i in (0, 1)]

    known = threading.Event()                    # the PC's hand has been on the Wii's fighter: brawl.py keeps the place

    def dress(g: Any, port: int) -> None:
        """The fighter, and a name tag of this save's with the controls that player had."""
        g.to_css("direct")
        if g is wii:                             # its hand crosses the corner icons too fast to learn where they are
            known.wait(60)
        else:
            B.css_pick_character(g.c, 0, B.CSS_ID[fighters[mine]])
            known.set()
        B.css_pick_character(g.c, 0, B.CSS_ID[fighters[port]])
        g.steps("wait 20")
        u = g.c.read_u32
        area = u(u(u(u(0x805A0060) + 4) + 0x400) + 0x44)
        g.c.write_mem(area + 0x1BC, struct.pack(">I", rep.setup["match_setup"]["players"][port][1]))     # its costume
        tag = 0xFFFFFFFF
        if controls[port] != PLAIN:
            if g is wii:
                tag = tag_with(g.c, controls[port])
            else:                                # its save is thrown away afterwards
                tag = 0
                g.c.write_mem(TAGS + 0x14, controls[port])
            g.c.write_mem(area + 0x1C8, struct.pack(">I", tag))
            g.steps("wait 10")

    def clean() -> None:
        for x in (far, seed, tape):
            with contextlib.suppress(Exception):
                if x:
                    x.close()
    kept_handler = on_close(clean)  # noqa: F841
    try:
        pc = T._boot(factory, "wii-replay-pc", server, user, "D3D11", "bench", "gameplay", artifacts=out, dolphin_ini=ini)

        def here() -> None:
            pc.to_main_menu()
            pc.to_online_page()
            dress(pc, 1 - mine)

        def there() -> None:
            BM.to_menu(wii)
            wii.steps("wait 90")
            wii.to_online_page()
            dress(wii, mine)
            wii.open_keypad()
        T._both(there, here)
        names = bench_profile.Names(console, bench.DIR)
        pick = next(e[0] for e in names.entries if e[3] == "anyonePick")
        if mine == 0:                            # the host is port 1
            seed = Seed(console, names, a.seed or rep.setup["seed"])
        else:
            bench.say("The PC is the host and makes the random numbers: the game may go another way than the replay's")
        wii.type_code(me["connectCode"])
        time.sleep(2.2)                          # the server takes one ticket per account per 2 s
        pc.open_keypad()
        pc.type_code(who["code"])
        M._wait(lambda: S.scene(pc.c) == "scSelStage" and wii.scene() == "scSelStage", 90, "both stage selects")
        got = wii.local()["local_port"]
        if got != mine:
            raise SystemExit(f"The Wii got port {got + 1}")
        M._wait(lambda: console.run(pick, stage, 0), 20, "the stage's pick")
        time.sleep(1)
        with contextlib.suppress(Exception):     # where each side picks: the other's is not asked
            if S.scene(pc.c) == "scSelStage":
                pc.steps("tap START 8")
        M._wait(lambda: S.scene(pc.c) == "scMelee" and wii.scene() == "scMelee", 90, "the stage", 0.05)
        M._wait(lambda: any(S.session(pc.c)["players"][0]["pv"]["layout"].strip("0")), 5, "the players' controls", 0.05)
        for port, x in enumerate(S.session(pc.c)["players"][:2]):
            if not x["pv"]["layout"].startswith(controls[port].hex()):
                raise SystemExit(f"Port {port + 1} has the controls {x['pv']['layout']}, the replay {controls[port].hex()}")
        if rep.info["rules"].get("autoLCancel"): # Direct's rules have it off, and the match has made its copy of them
            for c in (pc.c, console):
                at = B.Mem(c.read_mem).chain(B.GAME_GLOBAL_PTR, B.GG_MODE_MELEE) + 0xE5
                c.write_mem(at, bytes([c.read_mem(at, 1)[0] | 1]))
        # While it loads: the players act from about the session's 90th frame.
        tape = Tape(console, names, tapes[mine], hook)
        tape.play()
        far = Far(pc, tape, tapes[1 - mine])
        if a.record:
            pc.c.call("game_pads", record=True)
        far.find()
        if far.seen <= GO:
            raise SystemExit("The match did not start")
        now = tape.submitted()
        bench.say(f"The match runs, at frame {now}; an input of the PC's is for {far.shift:+d} of its game's frame")
        log: list[Any] = []
        track: list[Any] = []
        kept: dict[int, str] = {}                # game frame: the pads it ran with
        lost = 0                                 # looks in a row that found the fighters elsewhere
        end = len(tapes[0]) // 8
        while S.gstatus(pc.c)["phase"] == "running":
            t1 = time.monotonic() + 1
            while time.monotonic() < t1:
                time.sleep(0.05)
                if a.record:
                    st = B.read_players(pc.c.read_mem)
                    track.append([S_frame(pc), *[(round(p.x, 2), round(p.y, 2), p.damage, p.action) for p in st[:2]]])
            f = tape.submitted()
            off = far.check()
            m = wii.match()
            if a.record:
                kept.update({int(n): x for n, x in pc.c.call("game_pads", since=max(kept, default=0))["rows"]})
            d, where = places(rep, pc)
            lost = lost + 1 if d is not None and d > 20 else 0
            log.append((f, off, m["rollbacks"], m["desyncs"], where))
            if off:                              # their frame f has the tape's f + off
                bench.say(f"frame {f}: the PC's inputs are {off} off")
                if off != 99:
                    far.shift -= off
            if lost >= 3 and f < end - 300:      # an input came on another frame: from there nobody means what they press
                raise SystemExit(f"frame {f}: the match no longer goes as the replay does ({where}), so it stops")
            if f > end + 120:
                break
            if a.seconds and f > 60 * a.seconds:
                break
            if len(log) % 5 == 0:
                bench.say(f"frame {f}: rollbacks {m['rollbacks']}, deepest {m['deepest']}, delay {m['delay']}, desyncs {m['desyncs']}; off the replay {log[-1][4]}")
            if a.shots and len(log) % a.shots == 0:
                wii.shot(f"play-{f:05}")
        if a.record:
            (out / "pads.json").write_text(json.dumps({"rows": kept, "log": log, "track": track, "shift": far.shift}, default=str))
        bench.say(f"The PC's inputs were timed anew {far.again} times")
        bench.say(str(router.sim.format_stats()))
    except BaseException:
        with contextlib.suppress(Exception):
            wii.shot("stopped")
        raise
    finally:
        clean()
        for inst in made:
            inst.stop()
            with contextlib.suppress(OSError):
                import shutil
                shutil.copyfile(inst.log_path, out / f"{inst.name}.log")
            inst.cleanup(True)
        router.close()
        console.close()
        bench.say(str(out))


def on_close(clean: Any) -> Any:
    """Runs `clean` when this console window is closed or Ctrl+C is pressed: Windows gives a few seconds. A block left in
    the Wii's heap would hold its next change of scene for ever."""
    if sys.platform != "win32":
        return None
    import ctypes

    @ctypes.WINFUNCTYPE(ctypes.c_int, ctypes.c_uint)
    def handler(event: int) -> int:
        if event >= 2:                           # closed, logged off; Ctrl+C and Ctrl+Break are Python's
            clean()
        return 0
    ctypes.windll.kernel32.SetConsoleCtrlHandler(handler, 1)
    return handler                               # kept by the caller, or Windows calls into nothing


def places(rep: R.Replay, pc: Any) -> tuple[float | None, str]:
    """How far the two fighters are from where the replay has them."""
    if not rep.fighter_spec.get("blocks"):       # not every replay has them
        return None, "the replay has no positions"
    try:
        f0 = int(S_frame(pc))
        st = B.read_players(pc.c.read_mem)
        f1 = int(S_frame(pc))
    except Exception as e:                       # noqa: BLE001  (only a look)
        return None, repr(e)[:60]
    best = None
    for f in range(f0 - 3, f1 + 4):
        if rep.first_frame <= f <= rep.last_frame:
            d = 0.0
            for i, p in enumerate(st[:2]):
                b = R.fighter_block(rep, i, f, "posture")
                x, y = struct.unpack_from(">2f", b, 12)
                d = max(d, abs(p.x - x), abs(p.y - y))
            best = d if best is None else min(best, d)
    dmg = "/".join(f"{p.damage:.0f}" for p in st[:2])
    return best, f"{best if best is None else round(best, 2)} (damage {dmg})"


def S_frame(pc: Any) -> int:
    return int(pc.c.call("gprb_status")["current_frame"])


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("replay", type=Path)
    p.add_argument("--ping", default="45")
    p.add_argument("--account", default="Cyan", help="the staging account the PC's player uses")
    p.add_argument("--wii", default=None)
    p.add_argument("--seed", type=int, default=0, help="instead of the replay's own, for a later game of a set")
    p.add_argument("--seconds", type=float, default=0, help="stop after so many")
    p.add_argument("--shots", type=int, default=0, help="a picture of the Wii every so many seconds")
    p.add_argument("--record", action="store_true", help="keep what every frame really ran with (pads.json)")
    p.add_argument("--dry", action="store_true", help="only what would be played")
    a = p.parse_args()
    rep = R.read(a.replay)
    who = rep.info["players"]
    if len(who) != 2 or [x["port"] for x in who] != [1, 2]:
        raise SystemExit("Only a game of ports 1 and 2")
    stage = rep.info["stageId"]
    fighters = [next(n for n, k in B.CHAR_KIND.items() if k == rep.setup["match_setup"]["players"][i][0]) for i in (0, 1)]
    tapes = [tape_of(rep, i) for i in (0, 1)]
    bench.say(f"{fighters[0]} against {fighters[1]}, stage {stage:#x}, {len(tapes[0]) // 8 / 60:.0f} s")
    if a.dry:
        return
    play(a, rep, stage, fighters, tapes)


if __name__ == "__main__":
    main()
