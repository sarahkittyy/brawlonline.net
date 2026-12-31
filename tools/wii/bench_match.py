"""A match between the Wii and a player on this PC whose connection is as far away as asked: bench.py match.

The PC's player is a Dolphin driven by the tests' own steps (harness/tests/test_wii_online.py), signed in to a staging
account. It sits behind a router of its own (Router), as a player elsewhere does: the server and the Wii only ever see
the router's address, and everything between the two games crosses ppharness/netsim.py. The Wii needs nothing for this.
"""
from __future__ import annotations

import contextlib
import json
import os
import random
import re
import select
import shutil
import socket
import struct
import sys
import threading
import time
from pathlib import Path
from types import SimpleNamespace
from typing import Any, Callable

import bench
from ppharness import _platform  # noqa: F401  (the timer's resolution)
from ppharness.netsim import NetProfile, NetSim, get_profile

WII_PORT = 43323                          # dwc_udp.cpp


def same_length(host: str, which: int = 0) -> str:
    """An address of this PC's own with as many characters: the server's message keeps its size. `which`: one of several."""
    for a in ("1", "10", "100"):
        for b in ("2", "20", "200"):
            for c in ("3", "30", "130"):
                if len(alias := f"127.{a}.{b}.{c}") == len(host):
                    return alias[:-1] + str(int(alias[-1]) + which)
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

    here: dict[int, "Router"] = {}          # every router of this run by its port: in doubles the players on this PC play each other too

    def __init__(self, lan: str, mm_port: int, wii: str, profile: NetProfile) -> None:
        self.wii, self.mm = (wii, WII_PORT), (lan, mm_port)
        self.public = udp((lan, 0))
        self.port = self.public.getsockname()[1]
        self.game = ("127.0.0.1", self.port)
        self.to_mm = udp(("127.0.0.1", 0))      # the game's "server"
        self.mm_port = self.to_mm.getsockname()[1]
        self.alias = same_length(wii, len(Router.here))
        # Another player on this PC sees this one at an address like the public one that only this PC has.
        self.beside = udp((same_length(lan, 6), self.port))
        Router.here[self.port] = self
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
            for s in select.select([self.public, self.to_mm, self.near, self.beside, *others.values()], [], [], 0.2)[0]:
                for _ in range(64):
                    try:
                        data, who = s.recvfrom(65535)
                    except (BlockingIOError, ConnectionResetError):
                        break
                    if s is self.to_mm:
                        if who != self.game and who not in others:
                            others[who] = udp((self.mm[0], 0))
                        others.get(who, self.public).sendto(data, self.mm)
                    elif s is self.beside:
                        if who[1] in Router.here:
                            Router.here[who[1]].beside.sendto(data, self.game)
                    elif s is self.near:
                        self.counts["to the Wii"] += 1
                        self.public.sendto(data, self.wii)
                    elif who == self.wii:
                        self.counts["from the Wii"] += 1
                        self.near.sendto(data, self.entry)
                    elif s is not self.public:
                        self.to_mm.sendto(data, next(k for k, v in others.items() if v is s))
                    elif who[0] == self.mm[0]:           # (its look at the port comes from a port of its own)
                        data = data.replace(find, put)
                        for port, other in list(Router.here.items()):
                            if port != self.port:
                                data = data.replace(f"{self.mm[0]}:{port}".encode(), f"{other.beside.getsockname()[0]}:{port}".encode())
                        self.to_mm.sendto(data, self.game)

    def close(self) -> None:
        Router.here.pop(self.port, None)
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


def costs(wii: Any, at: int) -> dict[str, float]:
    """What the trial measured so far, in ms."""
    c = dict(zip(COSTS, struct.unpack(">9I", wii.c.read_mem(at + 32, 36))))
    return {"n": c["n"], "all": c["all"] / max(c["n"], 1) / 60750, "worst": c["worst"] / 60750, "back": c["restore"] / max(c["n"], 1) / 60750,
            "pages": c["pages"] / max(c["n"], 1), "again": c["again"] / max(c["agains"], 1) / 60750, "save": c["keep"] / max(c["keeps"], 1) / 60750}


def stage_names() -> dict[int, str]:
    text_ = (bench.ROOT / "launcher/src-tauri/crates/common/src/stages.rs").read_text(encoding="utf-8")
    table = text_[text_.index("PPLUS_STAGES"):]
    return {int(k, 16): n for k, n in re.findall(r'\((0x[0-9a-f]+), "([^"]+)"', table[:table.index("];")])}


def delay_text(m: dict[str, Any], seen: list[int]) -> str:
    """What the console did with its input delay (delay_tuner.h). `seen`: the delay at each look."""
    mean = sum(seen) / max(len(seen), 1)
    return (f"delay {mean:.2f} (now {m['delay']}{' and a frame ahead' if m['shift'] else ''}, {m['fits']} fit, {m['wants']} asked, "
            f"{m['ups']} up {m['downs']} down)  late {m['lates']}  hitches {m['hitches']}  slips {m['slips']}")


def mash(wii: Any, seed: str, stop: Callable[[], bool]) -> None:
    """Somebody pressing things on the Wii, ten seconds of it in one packet. A fighter steered from here asks the console
    a hundred things a second, and the match's own packets wait behind each of them (3 ms a send instead of 0.3)."""
    dice = random.Random(seed)
    while not stop():
        frames, long = [], 0
        while len(frames) < 64 and long < 600:
            hold = dice.randint(3, 18)
            x = dice.choice((0, 0, 60, 128, 128, 196, 255, 255))
            frames.append({"buttons": dice.choice(([], [], ["A"], ["A"], ["B"], ["B"], ["X"], ["Y"], ["Z"])), "main": (x, dice.choice((0, 128, 128, 128, 255))),
                           "c": dice.choice(((128, 128),) * 6 + ((0, 128), (255, 128), (128, 255))), "l": dice.choice((0,) * 7 + (255,)), "r": 0, "hold": hold})
            long += hold
        wii.c.call("pad_script", port=0, frames=frames)
        end = time.monotonic() + long / 60
        while time.monotonic() < end and not stop():
            time.sleep(0.1)
    # The rest of the script would go on in the character select, and B leaves it.
    wii.c.call("pad_script", port=0, frames=[{"buttons": [], "main": (128, 128), "c": (128, 128), "l": 0, "r": 0, "hold": 2}])


def quiet(M: Any, wii: Any, pcs: list[tuple[Any, int]], seconds: float, seed: str = "") -> dict[str, Any]:
    """Everybody fights for `seconds` of a match that runs, and the console is looked at once a second only. `pcs`: the
    others with their ports. What it measured."""
    G = M.T.online_set.gstatus
    stop = threading.Event()
    th = [threading.Thread(target=lambda g=g, p=p: M.F.fight([M.F.Seat(g.c, p, 0, g.name)], 60 * 60 * 8, mode="random", seed=f"{seed}{p}", stop=stop.is_set))
          for g, p in pcs] + [threading.Thread(target=mash, args=(wii, seed, stop.is_set))]
    for t in th:
        t.start()
    m, looks, t0 = wii.match(), [], time.monotonic()   # type: dict[str, Any], list[dict[str, Any]], float
    first, at = m, t0
    while time.monotonic() - t0 < seconds and all(G(g.c)["phase"] == "running" for g, _p in pcs):
        time.sleep(1)
        now = wii.match()
        if (not now["on"] or now["frames"] < m["frames"]) and now["force"] != 1:
            break
        m, at = now, time.monotonic()
        looks.append(m)
    others = [G(g.c) for g, _p in pcs]
    stop.set()
    for t in th:
        t.join()
    cpu = sorted(x["cpu"] / 60750 for x in looks if x["frames"] > 150) or [0.0]
    fps = [(b["frames"] - a["frames"]) for a, b in zip(looks, looks[1:])]
    return {"wii": m, "mean_fps": round((m["frames"] - first["frames"]) / max(at - t0, .01), 2), "wii_fps": max(fps, default=0),
            "delays": [x["delay"] for x in looks], "cpu": sum(cpu) / len(cpu), "cpu95": cpu[int(len(cpu) * .95)], "pcs": others,
            "looks": [[x[k] for k in ("frames", "delay", "shift", "fits", "wants", "lates", "hitches", "waits", "rollbacks", "cpu", "again")] for x in looks]}


def levels(wii: Any) -> str:
    """Of this match's frames, how many asked for each level of delay (DelayTuner::seen), and the same with the clocks' difference."""
    import bench_profile
    at = struct.unpack(">I", wii.c.read_mem(bench_profile.Names(wii.c, bench.DIR).variable("tuning__"), 4))[0]
    n = struct.unpack(">32I", wii.c.read_mem(at, 128))
    return "asked for, frames of each level from 0: " + "  ".join(" ".join(str(x) for x in part[:12]) for part in (n[:16], n[16:]))


def network(wii: Any) -> str:
    """What the match's packets cost the console (network.h, NetCost)."""
    import bench_profile
    at = bench_profile.Names(wii.c, bench.DIR).variable("netCost__")
    if not at:
        return ""
    sends, ticks, most, _bytes, got, got_ticks, passes, behind, longest = struct.unpack(">9I", wii.c.read_mem(at, 36))
    return (f"network: {sends} sent, {ticks / max(sends, 1) / 60750:.2f} ms each (worst {most / 60750:.0f}); {got} received, "
            f"{got_ticks / max(got, 1) / 60750:.2f} ms each; {behind} of {passes} looks left some, longest {longest / 60750:.0f} ms")


def sweep(M: Any, wii: Any, pc: Any, stages: list[int], seconds: float, trial_: str) -> list[dict[str, Any]]:
    """One Direct game on each stage in the same session, left by the PC's quit: what a frame costs the console there."""
    from ppharness import brawl as B
    T, names, out = M.T, stage_names(), []  # type: Any, dict[int, str], list[dict[str, Any]]
    G, scene = T.online_set.gstatus, T.online_set.scene
    M.F._macro = T.online_set._gentle_macro()
    import bench_profile
    # The Wii picks, by the plugin's own function: a cursor steered over the network takes longer than the pick's time.
    pick = next(e[0] for e in bench_profile.Names(wii.c, bench.DIR).entries if e[3] == "anyonePick")

    def again() -> None:
        """The game ends by the PC's quit, and both are ready for the next."""
        time.sleep(3)
        if G(pc.c)["phase"] == "running":
            pc.steps("hold L+R+A+START 20")
        T._both(*[lambda g=g: M._wait(lambda: scene(g.c) == "scSelctCharacter", 40, "the character select") for g in (wii, pc)])
        T._both(lambda: wii.steps("wait 100", "tap START 8"), lambda: pc.steps("wait 100", "tap START 8"))
    for i, kind in enumerate(stages):
        seen: list[str] = []

        def at_stages() -> bool:
            now = f"{scene(pc.c)}/{wii.scene()}/{G(pc.c)['phase']}"
            if not seen or seen[-1] != now:
                seen.append(now)
            return now.startswith("scSelStage/scSelStage") or now.endswith("/running")
        try:
            M._wait(at_stages, 90, "both stage selects")
            if seen[-1].endswith("/running"):   # a first game's stage is drawn
                again()
                M._wait(at_stages, 90, "both stage selects")
        except AssertionError as e:
            raise SystemExit(f"{e}: {seen}") from e
        if seen[-1].endswith("/running"):
            raise SystemExit(f"No stage select before {names.get(kind)}: {seen}")
        before = wii.match()["frames"]
        M._wait(lambda: wii.c.run(pick, kind, 0), 20, f"the pick of {names.get(kind)}")
        M._wait(lambda: G(pc.c)["phase"] == "running" and 30 < wii.match()["frames"] < (before if before > 30 else 1 << 30), 60, "the match")
        kind = B.read_match_setup(pc.c.read_mem).stage_kind
        host = wii.local()["local_port"] == 1
        rep = quiet(M, wii, [(pc, 0 if host else 1)], seconds, str(i))
        m = rep["wii"]
        row = {"stage": kind, "name": names.get(kind, hex(kind)), "frames": m["frames"], "fps": rep["mean_fps"], "cpu": rep["cpu"], "cpu95": rep["cpu95"],
               **{k: m[k] / 60750 for k in ("again", "snapshot", "restore")}, "rollbacks": m["rollbacks"], "deepest": m["deepest"],
               "waits": m["waits"], "longest": m["longestMs"], "desyncs": m["desyncs"], "checks": m["checks"], "delay": delay_text(m, rep["delays"])}
        if trial_:                              # after the measured part: each of its corrections may cost a picture
            at = trial(wii, trial_)
            quiet(M, wii, [(pc, 0 if host else 1)], 5, f"{i}t")
            row["trial"] = costs(wii, at)
            wii.c.write_mem(at + 8, struct.pack(">I", 0))
        out.append(row)
        t_ = row.get("trial") or {}
        bench.say(f"{row['name'][:22]:22} {row['fps']:5.2f} fps  new {row['cpu']:5.2f} (95 %: {row['cpu95']:5.2f})  again {t_.get('again', row['again']):5.2f}  save {t_.get('save', row['snapshot']):5.2f}  "
                  f"back {t_.get('back', row['restore']):5.2f}  all {t_.get('all', 0):5.1f} worst {t_.get('worst', 0):5.1f}  "
                  f"n {t_.get('n', 0)}  desyncs {m['desyncs']}/{m['checks']}  {row['delay']}")
        if i + 1 < len(stages):
            again()
    return out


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


def player(M: Any, cfg: dict[str, Any], account: str, address: str, ping: str) -> tuple[Router, Any, Any, dict[str, Any]]:
    """A player on this PC: what it is behind, its account, its servers and its Dolphin's settings."""
    me = bench.user_json(cfg, account)
    router = Router(cfg["lan_ip"], bench.state().get("mm", cfg["mm_port"]), address, profile_of(ping))
    user = SimpleNamespace(**{"uid": me["uid"], "connect_code": me["connectCode"], "display_name": me["displayName"], "user_json": me,
                              "write_user_json": lambda d: M.OnlineUser.write_user_json(SimpleNamespace(user_json=me), d)})
    server = SimpleNamespace(mm_port=router.mm_port, accounts_url=f"http://127.0.0.1:{cfg['accounts_port']}")
    return router, user, server, {"Online": {"ForceNetplayPort": True, "NetplayPort": router.port, "ForceLanIP": True, "LanIP": cfg["lan_ip"]}}


def doubles(a: Any, M: Any, cfg: dict[str, Any], wii: Any, address: str, factory: Any, out: Path, routers: list[Router]) -> list[dict[str, Any]]:
    """The Wii and three players on this PC find each other in 2V2 and play --games games together."""
    T = M.T
    from ppharness import brawl as B
    G, scene, both = T.online_set.gstatus, T.online_set.scene, T.online_set.both
    only = [int(x, 0) for x in a.stages.split(",")] if a.stages else None   # each once, in any order
    if bench.state().get("mm") != bench.MM_PORT:            # this starts it again: never staging's, others play there
        raise SystemExit("--twos needs the bench's own matchmaker: bench.py publish --own-mm (and publish again afterwards)")
    bench.twos_stages(only)
    bench.fresh_matchmaker()
    bench.twos_stages()
    who = [player(M, cfg, name, address, a.ping) for name in ("Cyan", "Pink", "Purple")]
    routers += [w[0] for w in who]
    pcs: list[Any] = [None] * 3

    def boot(i: int) -> None:
        router, user, server, ini = who[i]
        pcs[i] = T._boot(factory, f"wii-bench-pc{i}", server, user, "D3D11", "bench", "gameplay", artifacts=out, dolphin_ini=ini)
        pcs[i].to_main_menu()
        pcs[i].to_online_page()
        pcs[i].to_css("twos")

    def there() -> None:
        to_menu(wii)
        wii.steps("wait 90")
        wii.to_online_page()
        wii.to_css("twos")
    both(there, *[lambda i=i: boot(i) for i in range(3)])
    everyone = [wii, *pcs]
    for g in pcs:
        n = g.finds()
        g.press_until("START", lambda g=g, n=n: g.finds() > n, "FIND_OPPONENT")
    wii.steps("wait 120", "tap START 8")
    names, rows = stage_names(), []             # type: dict[int, str], list[dict[str, Any]]
    M.F._macro = T.online_set._gentle_macro()
    for game in range(1, (len(only) if only else a.games) + 1):
        M._wait(lambda: all(scene(g.c) == "scSelctCharacter" and T.online_set.local(g.c)["state"] == 2 for g in pcs) and wii.local()["state"] == 2 and
                wii.scene() == "scSelctCharacter", 180, f"all four together before game {game}")
        before = wii.match()["frames"]
        time.sleep(1.5)
        wii.shot(f"g{game}-lobby")

        def ready(g: Any) -> None:
            for _ in range(5):
                if g.local()["lock"]["ready"] if g is wii else T.online_set.local(g.c)["lock"]["ready"]:
                    return
                g.steps("tap START 8", "wait 40")
        both(*[lambda g=g: ready(g) for g in everyone])
        def runs() -> bool:
            m = wii.match()
            if all(G(g.c)["phase"] == "running" for g in pcs) and m["reason"] and not m["on"]:
                raise SystemExit(f"Game {game} runs without rollback on the Wii: reason {m['reason']} (rb_load.cpp, rb_mem.cpp)")
            return all(G(g.c)["phase"] == "running" for g in pcs) and 30 < m["frames"] < (before if game > 1 else 1 << 30)
        M._wait(runs, 120, f"game {game}")
        kind = B.read_match_setup(pcs[0].c.read_mem).stage_kind
        ports = [wii.local()["local_port"], *[T.online_set.local(g.c)["local_port"] for g in pcs]]
        teams = {i: p["team"] for i, p in enumerate(T.online_set.session(pcs[0].c)["players"]) if p["present"]}
        lost = min(teams.values())

        pads = list(zip(pcs, ports[1:]))
        looking = None
        if a.profile:
            import bench_profile
            table = bench_profile.Names(wii.c, bench.DIR)

            def measure() -> None:
                time.sleep(4)
                took = bench_profile.take(wii.c, max(5, a.seconds - 8), 1200)
                (out / f"g{game}-profile.txt").write_text(bench_profile.table(table, *took, 80), encoding="utf-8")
                for again, name in ((True, "again"), (False, "new")):
                    (out / f"g{game}-{name}.txt").write_text(bench_profile.tree(table, took[0], again), encoding="utf-8")
            looking = threading.Thread(target=measure)
            looking.start()
        rep = quiet(M, wii, pads, a.seconds, str(game))
        if looking:
            looking.join()
        m, net = rep["wii"], network(wii) + "\n    " + levels(wii)
        wii.shot(f"g{game}-match")
        # One team walks off until the game is over; what is measured is measured.
        stop = threading.Event()
        th = [threading.Thread(target=lambda c=c, p=p: M.F.fight([M.F.Seat(c, p, 0, str(p))], 60 * 60 * 3, mode="selfdestruct", seed=str(p), stop=stop.is_set))
              for c, p in ((wii.c, ports[0]), *((g.c, p) for g, p in pads)) if teams[p] == lost]
        for t in th:
            t.start()
        with contextlib.suppress(AssertionError):
            M._wait(lambda: not all(G(g.c)["phase"] == "running" for g in pcs), 170, "the end of the game")
        stop.set()
        for t in th:
            t.join()
        if all(G(g.c)["phase"] == "running" for g in pcs):
            raise SystemExit("The game doesn't end")
        rows.append({**rep, "stage": kind, "name": names.get(kind, hex(kind)), "fps": rep["mean_fps"], "ends": [G(g.c) for g in pcs], "wii": m})
        r = {**m, **rows[-1]}
        bench.say(f"{r['name'][:22]:22} {r['fps']:5.2f} fps  new {r['cpu']:5.2f} (95 %: {r['cpu95']:5.2f})  again {r['again'] / 60750:5.2f}  save {r['snapshot'] / 60750:5.2f}  "
                  f"rollbacks {r['rollbacks']} deepest {r['deepest']} waits {r['waits']} limit {r['limit']}  frames {r['frames']}  desyncs {r['desyncs']}/{r['checks']}  {r['ends'][0]['end_reason']}\n    {delay_text(m, rep['delays'])}\n    {net}")
    return rows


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
    wii.match()
    console.write_mem(wii._match + 12, struct.pack(">I", a.force))
    if a.twos:
        four: list[Any] = []
        routers: list[Router] = []

        def one(name: str, **kw: Any) -> Any:
            four.append(DolphinInstance(name, exe=dolphin, keep=False, **kw))
            return four[-1]
        try:
            rows = doubles(a, M, cfg, wii, address, one, out, routers)
            (out / "doubles.json").write_text(json.dumps(rows, indent=1, default=str))
        except BaseException:
            with contextlib.suppress(Exception):
                wii.shot("stopped")
                bench.crashes(console)
            raise
        finally:
            for inst in four:
                inst.stop()
                with contextlib.suppress(OSError):
                    shutil.copyfile(inst.log_path, out / f"{inst.name}.log")
                inst.cleanup(True)
            for r in routers:
                r.close()
            console.close()
            bench.say(f"\n{out}")
        return
    me = bench.user_json(cfg, a.account)
    if me["uid"] == who["uid"]:
        raise SystemExit(f"--account: the Wii itself is signed in as {a.account}")
    router, user, server, ini = player(M, cfg, a.account, address, a.ping)
    bench.say(f"Wii {who['name']} ({who['code']}) against {me['displayName']} ({me['connectCode']}), connection: {a.ping}")
    made: list[Any] = []

    def factory(name: str, **kw: Any) -> Any:
        made.append(DolphinInstance(name, exe=dolphin, keep=False, **kw))
        return made[-1]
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
        if a.stages:
            rows = sweep(M, wii, pc, [int(x, 0) for x in a.stages.split(",")], a.seconds, a.trial)
            (out / "stages.json").write_text(json.dumps(rows, indent=1))
            return

        def running() -> bool:
            return bool(T.online_set.gstatus(pc.c)["phase"] == "running")
        M._wait(lambda: T.online_set.scene(pc.c) == "scSelStage" or running(), 600 if a.stay else 90, "the PC's stage select")
        if not running():
            pc.steps("wait 60", "tap START 8")
        # Without rollback the console counts nothing of the match.
        M._wait(lambda: T.online_set.gstatus(pc.c)["phase"] == "running" and (a.force == 1 or wii.match()["frames"] > 30), 60, "the match")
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
            M.F._macro = T.online_set._gentle_macro()
            rep = quiet(M, wii, [(pc, 0 if wii.local()["local_port"] == 1 else 1)], a.seconds)
            rep["network"] = network(wii) + "\n" + levels(wii)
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
            with contextlib.suppress(OSError):
                shutil.copyfile(inst.log_path, out / f"{inst.name}.log")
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
        f"frames {m['frames']}" + (f", {rep['wii_fps']} a second at best, {rep['mean_fps']} over all of it" if "wii_fps" in rep else "") +
        f"; desyncs {m['desyncs']} of {m['checks']} checks",
        f"rollbacks {m['rollbacks']} ({100 * m['rollbacks'] / n:.0f} of 100 frames), {m['replayed']} frames played again, deepest {m['deepest']}",
        f"waited for the other's inputs {m['waits']} times ({m['waits17']} over 17 ms, {m['waits34']} over 34 ms), longest {m['longestMs']} ms",
        f"a frame takes the processor {ms('cpu')} ms of 16.7, one played again {ms('again')}, saving {ms('snapshot')}, "
        f"going back {ms('restore')}", delay_text(m, rep.get("delays", []))] + ([rep["network"]] if rep.get("network") else []) + ([rep["trial"]] if rep.get("trial") else []))
