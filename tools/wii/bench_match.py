"""A match between the Wii and a player on this PC whose connection is as far away as asked: bench.py match.

The PC's player is a Dolphin driven by the tests' own steps (harness/tests/test_wii_online.py), signed in to a staging
account. It sits behind a router of its own (Router), as a player elsewhere does: the server and the Wii only ever see
the router's address, and everything between the two games crosses ppharness/netsim.py. The Wii needs nothing for this.
"""
from __future__ import annotations

import json
import os
import re
import select
import socket
import struct
import sys
import threading
import time
from pathlib import Path
from types import SimpleNamespace
from typing import Any

import bench
from ppharness import _platform  # noqa: F401  (the timer's resolution)
from ppharness.netsim import NetProfile, NetSim, get_profile

WII_PORT = 43323                          # dwc_udp.cpp


def same_length(host: str) -> str:
    """An address of this PC's own with as many characters: the server's message keeps its size."""
    for a in ("1", "10", "100"):
        for b in ("2", "20", "200"):
            for c in ("3", "30", "130"):
                if len(alias := f"127.{a}.{b}.{c}") == len(host):
                    return alias
    raise SystemExit(f"No address as long as {host}")


def udp(at: tuple[str, int]) -> socket.socket:
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 1 << 20)
    s.bind(at)
    s.setblocking(False)
    return s


class Router:
    """What the PC's player is behind: one public address (`lan`, a port of its own). The server's datagrams go straight
    through, the Wii's through `profile`; in the server's messages the Wii's address becomes one of the router's."""

    def __init__(self, lan: str, mm_port: int, wii: str, profile: NetProfile) -> None:
        self.wii, self.mm = (wii, WII_PORT), (lan, mm_port)
        self.public = udp((lan, 0))
        self.port = self.public.getsockname()[1]
        self.game = ("127.0.0.1", self.port)
        self.to_mm = udp(("127.0.0.1", 0))      # the game's "server"
        self.mm_port = self.to_mm.getsockname()[1]
        self.alias = same_length(wii)
        self.near = udp(("127.0.0.1", 0))       # the Wii's end of the simulated line
        far = udp(("127.0.0.1", 0))
        entry = far.getsockname()
        far.close()
        self.sim = NetSim(self.game, entry, profile, seed="wii", upstream_bind=(self.alias, WII_PORT),
                          client=self.near.getsockname()).start()
        self.entry = entry
        self.stop = threading.Event()
        self.counts = {"from the Wii": 0, "to the Wii": 0}
        threading.Thread(target=self.run, daemon=True).start()

    def run(self) -> None:
        find, put = f"{self.wii[0]}:{WII_PORT}".encode(), f"{self.alias}:{WII_PORT}".encode()
        others: dict[tuple[str, int], socket.socket] = {}   # the game's other ports: it asks from one whether its own is open
        while not self.stop.is_set():
            for s in select.select([self.public, self.to_mm, self.near, *others.values()], [], [], 0.2)[0]:
                for _ in range(64):
                    try:
                        data, who = s.recvfrom(65535)
                    except (BlockingIOError, ConnectionResetError):
                        break
                    if s is self.to_mm:
                        if who != self.game and who not in others:
                            others[who] = udp((self.mm[0], 0))
                        others.get(who, self.public).sendto(data, self.mm)
                    elif s is self.near:
                        self.counts["to the Wii"] += 1
                        self.public.sendto(data, self.wii)
                    elif who == self.wii:
                        self.counts["from the Wii"] += 1
                        self.near.sendto(data, self.entry)
                    elif s is not self.public:
                        self.to_mm.sendto(data, next(k for k, v in others.items() if v is s))
                    elif who[0] == self.mm[0]:           # (its look at the port comes from a port of its own)
                        self.to_mm.sendto(data.replace(find, put), self.game)

    def close(self) -> None:
        self.stop.set()
        self.sim.stop()


def profile_of(text: str) -> NetProfile:
    return NetProfile.from_rtt(float(text), float(text) / 10, name=f"{text} ms") if re.fullmatch(r"\d+(\.\d+)?", text) else get_profile(text)


def tests(cfg: dict[str, Any], dolphin: str) -> Any:
    """The tests' module, with what it wants of its environment."""
    os.environ.setdefault("PPHARNESS_ROOT", str(bench.MAIN))
    os.environ.setdefault("PPHARNESS_TEMPLATE", str(bench.MAIN / "run" / "template-user"))
    os.environ.setdefault("PPHARNESS_INSTANCES", str(Path(os.environ.get("TEMP", bench.DIR)) / "wii-bench"))
    os.environ.setdefault("PPHARNESS_DOLPHIN", dolphin)
    os.environ.setdefault("PPHARNESS_WII_PLUGIN", str(bench.DIR / "build" / "PPOnline.rel"))
    os.environ.setdefault("PPHARNESS_WII_CARD", str(bench.DIR))
    sys.path.insert(0, str(bench.ROOT / "harness" / "tests"))
    import test_wii_online
    return test_wii_online


def account_on(wii: Any) -> dict[str, str]:
    """Who the Wii is signed in as: the profile the plugin read from the card (player_profile.h)."""
    for start, size in wii.sections():
        raw = wii.c.read_mem(start, size)
        i = raw.find(b"BWA1")
        while i >= 0:
            uid, _key, code, name = (x.split(b"\0")[0].decode("utf-8", "replace") for x in struct.unpack_from(">64s256s9s61s", raw, i + 4)) \
                if i + 398 < len(raw) else ("",) * 4
            if re.fullmatch(r"[A-Z]+#\d+", code):
                return {"uid": uid, "code": code, "name": name}
            i = raw.find(b"BWA1", i + 4)
    raise SystemExit("The Wii is not signed in")


def to_menu(wii: Any) -> None:
    """The main menu's top page with VERSUS highlighted, from wherever a game or a menu before this left it: back to the
    title, and in again."""
    for _ in range(12):
        scene = wii.scene()
        if scene == "scTitle":
            wii.steps("wait 60", "tap A 6", "until muMenuMain 1200", "wait 90")
            return
        if scene == "scMelee":                  # a queue's waiting room: the search ends
            wii.steps("hold START 150", "wait 120")
            continue
        wii.steps(*(("tap B 6", "wait 90") if scene == "muMenuMain" else ("hold B 70", "wait 60")))
    raise SystemExit(f"The Wii is in {wii.scene()}, not on a menu")


TRIAL = b"BORTRIAL"
COSTS = "n all worst restore pages agains again keeps keep".split()


def trial(wii: Any, text_: str) -> int:
    """Starts rb_match.inc's Trial: DEPTH[,EVERY]. Its place."""
    given = [int(x) for x in text_.split(",")]
    depth, every = (given + [30])[:2]
    at = int(wii.find(TRIAL))
    if not at:
        raise SystemExit("The plugin on the Wii has no trial in it")
    wii.c.write_mem(at + 20, b"\0" * (12 + 4 * len(COSTS)))
    wii.c.write_mem(at + 12, struct.pack(">2I", every, 0))
    wii.c.write_mem(at + 8, struct.pack(">I", depth))
    return at


def trial_text(wii: Any, at: int) -> str:
    raw = struct.unpack(">9I", wii.c.read_mem(at + 32, 36))
    wii.c.write_mem(at + 8, struct.pack(">I", 0))
    c = dict(zip(COSTS, raw))
    n = c["n"]
    if not n:
        return "It never went back"

    def ms(x: int, of: int) -> str:
        return f"{x / max(of, 1) / 60750:.2f}"
    return (f"{n} times back and forward again in {ms(c['all'], n)} ms (worst {ms(c['worst'], 1)}): back {ms(c['restore'], n)} "
            f"({c['pages'] / n:.0f} pages), a frame again {ms(c['again'], c['agains'])}, a save {ms(c['keep'], c['keeps'])}")


def ranked(wii: Any, pc: Any, who: dict[str, str], me: dict[str, Any], server: Any) -> str:
    """A whole set with the steps of harness/tests/test_wii_ranked.py, 2-1 for the Wii, as Ranked's rules have it."""
    import test_wii_ranked as R
    from ppharness.backend import OnlineBackend
    p = R.Pair.__new__(R.Pair)
    p.wii, p.pc, p.match_id = wii, pc, ""
    p.uw = SimpleNamespace(uid=who["uid"], display_name=who["name"], connect_code=who["code"])
    p.up = SimpleNamespace(uid=me["uid"], display_name=me["displayName"], connect_code=me["connectCode"])
    p.backend = SimpleNamespace(_http=lambda *x, **k: OnlineBackend._http(server, *x, **k))
    p.search()
    said = [f"found: {p.match_id}"]
    for game, wii_wins in ((1, True), (2, False), (3, True)):
        p.to_match(game)
        rep = p.play(game, wii_wins)
        said.append(f"game {game}, won by the {'Wii' if wii_wins else 'PC'}: {rep}")
    for name, user in (("Wii", p.uw), ("PC", p.up)):
        r = p.result(user)
        said.append(f"{name}: {r['status']}, winner {'the Wii' if r['winner'] == p.uw.uid else 'the PC'}, rating {r['rating']}")
    p.until(lambda: R.T.online_set.scene(wii.c) == R.T.online_set.CSS, 60, "the Wii's character select")
    time.sleep(6)
    wii.shot("90-after-the-set")
    return "\n".join(said)


def run(a: Any) -> None:
    cfg = bench.staging.load_config()
    address = bench.console_address(a.wii)
    dolphin = a.dolphin or bench.state().get("dolphin") or os.environ.get("PPHARNESS_DOLPHIN")
    if not dolphin:
        raise SystemExit("--dolphin: a DolphinNoGUI.exe with the netcode of this branch")
    M = tests(cfg, dolphin)
    T = M.T
    from ppharness.instance import DolphinInstance
    out = bench.DIR / "matches" / time.strftime("%m%d-%H%M%S")
    out.mkdir(parents=True)
    console = bench.link(a.wii)
    wii = M.WiiGame(SimpleNamespace(client=console, user_dir=out), SimpleNamespace(display_name="Wii"), out)
    who = account_on(wii)
    me = bench.user_json(cfg, a.account)
    if me["uid"] == who["uid"]:
        raise SystemExit(f"--account: the Wii itself is signed in as {a.account}")
    router = Router(cfg["lan_ip"], bench.state().get("mm", cfg["mm_port"]), address, profile_of(a.ping))
    bench.say(f"Wii {who['name']} ({who['code']}) against {me['displayName']} ({me['connectCode']}), connection: {a.ping}")
    made: list[Any] = []

    def factory(name: str, **kw: Any) -> Any:
        made.append(DolphinInstance(name, exe=dolphin, keep=False, **kw))
        return made[-1]
    user = SimpleNamespace(**{"uid": me["uid"], "connect_code": me["connectCode"], "display_name": me["displayName"], "user_json": me,
                              "write_user_json": lambda d: M.OnlineUser.write_user_json(SimpleNamespace(user_json=me), d)})
    server = SimpleNamespace(mm_port=router.mm_port, accounts_url=f"http://127.0.0.1:{cfg['accounts_port']}")
    ini = {"Online": {"ForceNetplayPort": True, "NetplayPort": router.port, "ForceLanIP": True, "LanIP": cfg["lan_ip"]}}
    rep: dict[str, Any] = {}
    try:
        pc = T._boot(factory, "wii-bench-pc", server, user, "D3D11", "bench", "gameplay", artifacts=out, dolphin_ini=ini)

        def ready() -> None:
            pc.to_main_menu()
            pc.to_online_page()
            pc.to_css("ranked" if a.ranked else "direct")
        if a.stay:
            ready()
            bench.say(f"The PC waits in Direct. On the Wii: Direct, and the code {me['connectCode']}")
        else:
            def there() -> None:
                for left in (2, 1, 0):      # a console takes its time over a menu, and a press before it is ready is lost
                    try:
                        to_menu(wii)
                        wii.steps("wait 90")
                        wii.to_online_page()
                        wii.to_css("ranked" if a.ranked else "direct")
                        if not a.ranked:
                            wii.open_keypad()
                        break
                    except (AssertionError, SystemExit):
                        if not left:
                            raise
                        bench.say("The Wii went another way in the menus. Again.")
                if not a.ranked:
                    wii.type_code(me["connectCode"])
            T._both(there, ready)
            time.sleep(2.2)                  # the server takes one ticket per account per 2 s
        if a.ranked:
            bench.say(ranked(wii, pc, who, me, server))
            return
        pc.open_keypad()
        pc.type_code(who["code"])
        def running() -> bool:
            return bool(T.online_set.gstatus(pc.c)["phase"] == "running")
        M._wait(lambda: T.online_set.scene(pc.c) == "scSelStage" or running(), 600 if a.stay else 90, "the PC's stage select")
        if not running():
            pc.steps("wait 60", "tap START 8")
        M._wait(lambda: T.online_set.gstatus(pc.c)["phase"] == "running" and wii.match()["frames"] > 30, 60, "the match")
        bench.say("The match runs.")
        looks: list[Any] = []
        at = trial(wii, a.trial) if a.trial else 0
        if a.profile:
            import bench_profile
            names = bench_profile.Names(console, bench.DIR)
            timer = threading.Thread(target=lambda: looks.append(bench_profile.take(console, max(5, a.seconds - 8), 1200)))
            timer.start()
        if a.stay:
            M.F._macro = T.online_set._gentle_macro()
            port = 0 if wii.local()["local_port"] == 1 else 1
            M.F.fight([M.F.Seat(pc.c, port, 0, "PC")], int(60 * a.seconds), mode="random", seed="PC")
            rep = {"wii": wii.match(), "pc": T.online_set.gstatus(pc.c)}
        else:
            rep = M.play(pc, wii, a.seconds)
        if at:
            rep["trial"] = trial_text(wii, at)
        if a.profile:
            timer.join()
            (out / "profile.txt").write_text(bench_profile.table(names, *looks[0], 80), encoding="utf-8")
            for again, name in ((True, "again.txt"), (False, "new.txt")):
                (out / name).write_text(bench_profile.tree(names, looks[0][0], again), encoding="utf-8")
        rep["link"] = router.sim.format_stats()
        wii.shot("end")
    except BaseException:
        try:
            wii.shot("stopped")
            bench.crashes(console)
        except Exception as e:
            bench.say(f"no picture of the Wii: {e}")
        bench.say(f"packets: {router.counts}; pictures in {out}")
        raise
    finally:
        for inst in made:
            inst.stop()
            inst.cleanup(True)
        router.close()
        console.close()
    (out / "report.json").write_text(json.dumps(rep, indent=1, default=str))
    bench.say(text(rep))
    if a.profile:
        bench.say((out / "profile.txt").read_text(encoding="utf-8"))
    bench.say(f"\n{out}")


def text(rep: dict[str, Any]) -> str:
    m = rep["wii"]
    n = max(m["frames"], 1)

    def ms(name: str) -> str:               # rb_stats.h: averages, in ticks of the console's clock
        return f"{m[name] / 60750:.2f}"
    return "\n".join([
        f"frames {m['frames']}" + (f", {rep['wii_fps']} a second at best" if "wii_fps" in rep else "") +
        f"; desyncs {m['desyncs']} of {m['checks']} checks",
        f"rollbacks {m['rollbacks']} ({100 * m['rollbacks'] / n:.0f} of 100 frames), {m['replayed']} frames played again, deepest {m['deepest']}",
        f"waited for the other's inputs {m['waits']} times ({m['waits17']} over 17 ms, {m['waits34']} over 34 ms), longest {m['longestMs']} ms",
        f"a frame takes the processor {ms('cpu')} ms of 16.7, one played again {ms('again')}, saving {ms('snapshot')}, "
        f"going back {ms('restore')}"] + ([rep["trial"]] if rep.get("trial") else []))
