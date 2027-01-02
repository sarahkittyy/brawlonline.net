"""A real Wii's Brawl Online against the PC's, on this PC.

One Dolphin plays the Wii: MMU on (its rollback traps stores with page protection), Project+'s Wii code list with the
launcher's online codes, and the Wii plugin of ``game-code`` built with ``WII_NATIVE=1 WII_PLAYER=1 WII_LOCAL=1``. That
build talks to mm on 127.0.0.1:43314 by itself, as a Wii does; Dolphin's own online code sees no plugin (ppom.h MAGIC).
The other is an ordinary PC client. They meet in Direct, play, and both compare every confirmed frame.

What it shows: the network code, the rollback and the pictures' order. Not a console's speed: Dolphin counts the CPU's
cycles without its cache misses (``burn``: every frame takes that much longer).

PPR_PLAIN_WII (HLE.cpp): without Dolphin's own hooks for Brawl, which sit where the plugin's do.

Needs what ``test_online_game.py`` needs, and
  PPHARNESS_WII_PLUGIN  the Wii plugin (the build above; on Linux or in WSL)
  PPHARNESS_WII_CARD    a folder with RSBE01.GCT and BOOST.GCT of Project+ 3.2.1 for the Wii
and takes PPHARNESS_WII_SECONDS, _BURN_MS, _WAITING and _LINK (below).
"""
from __future__ import annotations

import contextlib
import json
import os
import re
import shutil
import socket
import struct
import sys
import threading
import time
import zlib
from pathlib import Path
from typing import Any, Callable, Iterator

import pytest

from ppharness import brawl as B
from ppharness import flows as F
from ppharness import paths
from ppharness import replay as R
from ppharness.backend import BackendError, OnlineBackend, OnlineUser
from ppharness.client import HarnessError
from ppharness.instance import DolphinInstance, InstanceConfig, find_free_port
from ppharness.netsim import NetSim

from test_online import _make_backend, _wait
import test_online_game as T

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools" / "wii"))
import fat32  # noqa: E402  (tools/sdcard, test_online_game's path)
import ppom  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu, pytest.mark.slow]

PLUGIN = os.environ.get("PPHARNESS_WII_PLUGIN")
CARD = os.environ.get("PPHARNESS_WII_CARD")
if not PLUGIN or not CARD:
    pytest.skip("PPHARNESS_WII_PLUGIN and PPHARNESS_WII_CARD are not set", allow_module_level=True)

# Built in (dwc_udp.cpp, mmlink.cpp, ticket.cpp); a build with others of its own runs beside another test.
MM_PORT, WII_PORT = map(int, os.environ.get("PPHARNESS_WII_PORTS", "43314 43323").split())
FIELD_MS = 1001 / 60
GO = 214 - 120                            # a 1v1 reads input from the game's frame 214, the match's first is its 120
MATCH = b"BORBST01"                       # rb_stats.h Match
MATCH_FIELDS = ("size force on limit frames confirmed rollbacks replayed deepest guessed waits waits17 waits34 waitMs "
                "longestMs checks desyncs firstDesync mine theirs cpu again snapshot restore traps pages loads reason "
                "ahead").split()
BURN = 8 + 4 * 37 + 2 * 0x48 + 8          # Match::burn
DELAY_FIELDS = "delay shift fits wants ups downs lates".split()   # its last words (delay_tuner.h)


PROFILE = "/Project+/pf/plugins/bo-player.bin"


def online_codes(low_lag: bool) -> bytes:
    """What the Wii launcher adds to Project+'s list (wii/app/online_codes.h), without the terminator."""
    codes = bytes.fromhex("046f5eb048000010")                   # no prize notices on the way to the menus
    if low_lag:
        import lag_codes
        codes += b"".join(lag_codes.codes(True).values())
    return codes


def profile(user: OnlineUser) -> bytes:
    """bo-player.bin (player_profile.h)."""
    u = user.user_json
    body = struct.pack(">4s64s256s9s61s42s", b"BWA1", u["uid"].encode(), u["playKey"].encode(),
                       u["connectCode"].encode(), u["displayName"].encode(), b"Project+:" + b"0" * 32)
    return body + struct.pack(">I", zlib.crc32(body))


class WiiGame(T.Game):
    """The Wii's side: the plugin's block is found in memory, nothing of Dolphin's online code answers."""
    _block: ppom.Block | None = None
    _match = _match_size = 0

    def sections(self) -> list[tuple[int, int]]:
        """The data of the plugin's module, by the game's module list."""
        m = self.c.read_u32(ppom.OS_MODULE_LIST)
        for _ in range(64):
            if not m:
                break
            mid, m_next, _prev, n, at = struct.unpack(">5I", self.c.read_mem(m, 20))
            if mid == ppom.PPOM_MODULE_ID:
                table = struct.iter_unpack(">II", self.c.read_mem(at, 8 * n))
                return [(a, size) for a, size in table if a and size and not a & 1]
            m = m_next
        return []

    def block(self) -> ppom.Block:
        if self._block is None:
            for start, size in self.sections():
                mem = self.c.read_mem(start, size)
                i = mem.find(b"PPOW")
                while i >= 0 and self._block is None:
                    ver, size, mb, mbs, so, ss, lo, ls, db, dbs = struct.unpack_from(">10H", mem, i + 4)
                    if i % 4 == 0 and 1 <= ver <= 20 and 0x100 < size < 0x4000:   # ppom.py _parse_block
                        at = start + i
                        self._block = ppom.Block(at, ver, size, at + mb, mbs, at + db, dbs, at + so, ss, at + lo, ls)
                    i = mem.find(b"PPOW", i + 4)
        assert self._block, "the Wii plugin is not loaded"
        return self._block

    def bridge(self) -> dict[str, Any]:
        b = self.block()
        raw = self.c.read_mem(b.addr, 24)
        return {"found": True, "block": b.addr, "mailbox": b.addr + struct.unpack_from(">H", raw, 8)[0]}

    def local(self) -> dict[str, Any]:
        return ppom.read_local(self.c, self.block())

    def session(self) -> dict[str, Any]:
        return ppom.read_session(self.c, self.block())

    def to_main_menu(self) -> None:
        """A console boots to the main menu's top page with VERSUS highlighted, not to the ONLINE page (boot_menu.cpp)."""
        self.c.wait_state("running", timeout=120)
        self.steps("until muMenuMain 7200", "wait 60")
        self.shot("00-boot-main-menu")
        assert self.debug_scratch()[T.SCR_BOOT] & 0xFF0009 == 1, hex(self.debug_scratch()[T.SCR_BOOT])

    def to_online_page(self) -> None:
        self.steps("tap DDOWN 4", "wait 40")
        self.shot("01-main-play-online")
        self.steps("tap A", "wait 90")
        self.shot("02-online-page")

    def to_versus(self) -> None:
        """From the main menu: VERSUS, its first button, the offline character select; and back."""
        self.steps("tap A", "wait 60")
        self.shot("01-versus-page")
        self.steps("tap A", "until scSelctCharacter 900", "wait 90")
        self.shot("02-versus-css")
        self.steps("hold B 60", "until muMenuMain 900", "wait 60", "tap B", "wait 60")
        self.shot("03-main-menu-again")

    def open_keypad(self) -> None:
        try:
            super().open_keypad()
        except AssertionError:
            self.shot("04-no-keypad")
            raise

    def finds(self) -> int:
        return self.asked

    asked = 0

    def type_code(self, code: str, settle: bool = True) -> None:
        self.steps(*T.keypad_steps(code))
        self.shot("04-code-typed")
        self.steps("tap START 8", "wait 40")

    def find(self, text: bytes) -> int:
        for start, size in self.sections():
            i = self.c.read_mem(start, size).find(text)
            if i >= 0:
                return start + i
        return 0

    def match(self) -> dict[str, Any]:
        """The rollback's counters (rb_stats.h)."""
        self._match = self._match or self.find(MATCH)
        assert self._match, "no rollback counters in the plugin"
        # In one question: each one takes a console's network from the match for a moment.
        raw = self.c.read_mem(self._match, self._match_size) if self._match_size else b""
        if raw[:8] != MATCH:
            self._match_size = self.c.read_u32(self._match + 8)
            raw = self.c.read_mem(self._match, self._match_size)
        m = dict(zip(MATCH_FIELDS, struct.unpack_from(f">{len(MATCH_FIELDS) - 1}Ii", raw, 8)))
        m["depth"] = list(struct.unpack_from(">8I", raw, 8 + 4 * len(MATCH_FIELDS)))
        m["hitches"], m["slips"] = struct.unpack_from(">2I", raw, BURN + 4 + 16 * 16)
        m.update(zip(DELAY_FIELDS, struct.unpack_from(f">{len(DELAY_FIELDS)}I", raw, len(raw) - 4 * len(DELAY_FIELDS))))
        return m

    def log(self) -> str:
        p = self.inst.user_dir / "Logs" / "dolphin.log"
        return p.read_text(errors="replace") if p.exists() else ""


# PPHARNESS_WII_WAITING=1: a console that can't do rollback, whose game waits for both inputs.
WAITING = os.environ.get("PPHARNESS_WII_WAITING") == "1"
# PPHARNESS_WII_LINK=typical: the two games' packets go through netsim with that preset (netsim.PRESETS).
LINK = os.environ.get("PPHARNESS_WII_LINK")
# The address a local build says it has (dwc_udp.cpp), and the relay's that takes its place.
WII_LAN, WII_ALIAS, PC_ALIAS = b"127.0.0.1:%d" % WII_PORT, b"127.0.0.2:%d" % WII_PORT, "127.0.0.3"


def link() -> tuple[NetSim | None, dict[str, dict[str, Any]]]:
    """The relay between the two games, and the settings that give the PC its address (test_online_game.py's
    _p2p_through_netsim, for a console)."""
    if not LINK:
        return None, {}
    port = find_free_port(kind=socket.SOCK_DGRAM)
    sim = NetSim(("127.0.0.1", port), (PC_ALIAS, port), LINK, seed="wii",
                 upstream_bind=("127.0.0.2", WII_PORT), client=("127.0.0.1", WII_PORT)).start()
    return sim, {"Online": {"ForceNetplayPort": True, "NetplayPort": port, "ForceLanIP": True, "LanIP": PC_ALIAS}}


def boot_wii(dolphin: Callable[..., DolphinInstance], name: str, user: OnlineUser, video: str, test: str,
             low_lag: bool = True, signed_in: bool = True, env: dict[str, str] | None = None,
             wide: bool = True, files: dict[str, bytes] | None = None, extension: str = "",
             ports: tuple[int, ...] = (0,), clock: float = 1) -> WiiGame:
    """`extension`: a Wii Remote with that plugged in beside the GameCube controller (wiimote_input). `ports`: the GameCube
    controllers. `clock`: the CPU's speed, below 1 for a console that is late."""
    cfg = InstanceConfig(cpu_thread=False, video_backend=video, standard_controllers=ports,
                         wiimote_ini={"Wiimote1": {"Source": 1, "Extension": extension}} if extension else {},
                         # Debugging turns the JIT's call/return shortcut off: a protection fault inside a function
                         # leaves its stack uneven, and Dolphin then crashed in the console's self-test.
                         config_args=["Dolphin.Interface.UsePanicHandlers=False",
                                      "Dolphin.Interface.DebugModeEnabled=True",
                                      *([] if wide else ["SYSCONF.IPL.AR=0"])],
                         dolphin_ini={"Online": {"UseDevServer": True, "MatchmakingPort": 1, "LoadFastForward": False},
                                      **({"Core": {"OverclockEnable": True, "Overclock": clock}} if clock != 1 else {})})
    inst = dolphin(name, config=cfg, boot="offline", client_timeout=60.0,
                   env={"PPR_PLAIN_WII": "1", **(env or {})})
    d = inst.create()
    for ini in (d / "GameSettings").glob("*.ini"):      # a game's own settings win over config_args
        ini.write_text(re.sub(r"(?m)^MMU *=.*$", "MMU = True", ini.read_text()))
    gct = (Path(CARD) / "RSBE01.GCT").read_bytes()
    card = fat32.open_image(str(d / "Wii" / "sd.raw"), writable=True)
    card.write_file("/Project+/RSBE01.GCT", gct[:-8] + online_codes(low_lag) + gct[-8:])
    card.write_file("/Project+/BOOST.GCT", (Path(CARD) / "BOOST.GCT").read_bytes())
    plugin = Path(PLUGIN).read_bytes()
    if LINK:
        assert plugin.count(WII_LAN) == 1, "the plugin is no local build (WII_LOCAL=1)"
        plugin = plugin.replace(WII_LAN, WII_ALIAS)
    card.write_file("/Project+/pf/plugins/PPOnline.rel", plugin)
    if signed_in:
        card.write_file(PROFILE, profile(user))
    if WAITING:
        card.write_file("/Project+/pf/plugins/bo-norb.bin", b"\0")
    for path, data in (files or {}).items():
        card.write_file(path, data)
    card.flush()
    getattr(card, "f", None) and card.f.close()
    inst.launch()
    inst.connect()
    return WiiGame(inst, user, T.ARTIFACTS / test / name)


@pytest.fixture(scope="module")
def backend() -> Iterator[OnlineBackend]:
    be = _make_backend(keep=True, mm_port=MM_PORT)
    try:
        yield be
    finally:
        be.stop()


def stands(wii: Any, pc: Any) -> None:
    """Where the Wii's program is, when its picture can't say it any more."""
    print("Wii:", wii.match(), "\nPC:", T.online_set.gstatus(pc.c))
    for _ in range(12):
        s = wii.c.call("cpu_state")
        print({k: hex(v) if isinstance(v, int) else [hex(x) for x in v] for k, v in s.items()
               if k in ("pc", "lr", "srr0", "srr1", "msr", "exceptions", "current_thread", "gpr")})
        time.sleep(0.05)
    print("frame buffers:", wii.c.read_mem(0x805B5030, 0x78).hex(), "\nthen:", wii.match()["frames"])


def play(pc: T.Game, wii: WiiGame, seconds: float, burn_ms: float = 0) -> dict[str, Any]:
    """Both fight for `seconds` of a match that has begun; what each measured of it."""
    G = T.online_set.gstatus
    if burn_ms:
        wii.match()
        wii.c.write_mem(wii._match + BURN, struct.pack(">I", int(burn_ms * 60750)))
    host = pc.c.mm_status()["is_host"] if "is_host" in pc.c.mm_status() else wii.local()["local_port"] == 1
    F._macro = T.online_set._gentle_macro()
    stop = threading.Event()
    seats = [(F.Seat(pc.c, 0 if host else 1, 0, "PC"), "random"), (F.Seat(wii.c, 1 if host else 0, 0, "Wii"), "random")]

    def run(seat: Any, mode: str) -> None:
        try:
            F.fight([seat], 60 * 60 * 8, mode=mode, seed=seat.name, stop=stop.is_set)
        except HarnessError:
            pass
    th = [threading.Thread(target=run, args=s) for s in seats]
    for t in th:
        t.start()
    t0 = time.monotonic()
    pictures, samples, delays, fps, first = [], [], [], 0.0, wii.match()["frames"]
    while time.monotonic() - t0 < seconds and G(pc.c)["phase"] == "running":
        t1, f1 = time.monotonic(), wii.match()["frames"]
        time.sleep(4)
        if G(pc.c)["phase"] == "running":
            w, g = wii.match(), G(pc.c)
            fps = max(fps, (w["frames"] - f1) / (time.monotonic() - t1))
            samples.append([w[k] for k in ("frames", "confirmed", "ahead", "limit", "rollbacks", "waits", "slips")] +
                           [g["current_frame"], g["rollbacks"]])
            delays.append(w["delay"])
        try:
            wii.shot("05-moving")
        except HarnessError:                # no picture for 15 s: the console stands still
            stands(wii, pc)
            stop.set()
            raise
        pictures.append(zlib.crc32((wii.out / "05-moving.png").read_bytes()))
    m, g = wii.match(), G(pc.c)
    mean = (m["frames"] - first) / (time.monotonic() - t0)
    states = [B.read_match_state(side.c.read_mem) for side in (wii, pc)]
    stop.set()
    for t in th:
        t.join()
    return {"wii": m, "pc": {k: g.get(k) for k in ("phase", "error", "current_frame", "rollbacks", "max_rollback_frames",
                                                   "desync", "end_reason", "checksums_compared")},
            "wii_fps": round(fps, 2), "mean_fps": round(mean, 2), "delays": delays, "elapsed": [st.frames_elapsed for st in states],
            "started": [st.started for st in states], "pictures": [len(set(pictures)), len(pictures)],
            "samples": samples}


def remote_pools(wii: WiiGame) -> dict[int, tuple[int, int]]:
    """The Wii Remote driver's two pools in the WiiPad heap: how many buffers are free by its count, and in its list
    (rb_mem.cpp, cutRemotePools). Bug #1300: a rollback put the buffers back without the list, and the console stopped."""
    heap, size = struct.unpack(">2I", wii.c.read_mem(0x80494958 + 7 * 16 + 4, 8))
    wii.c.pause()                       # a list read while the game runs has no end now and then
    try:
        table, mem = wii.c.read_mem(0x80525E28, 16 * 9), wii.c.read_mem(heap, size)
    finally:
        wii.c.resume()
    out = {}
    for k in (5, 6):
        at, _last, _size, total, taken = struct.unpack_from(">2I3H", table, 16 * k)
        n = 0
        while heap <= at < heap + size and n <= total:
            n, at = n + 1, struct.unpack_from(">I", mem, at - heap)[0]
        assert total, "the driver's pools are not where they were"
        out[k] = (total - taken, n)
    return out


@contextlib.contextmanager
def busy_remote(wii: WiiGame) -> Iterator[None]:
    """The Classic Controller out of the Wii Remote and in again all the time: the game writes to it, as for rumble."""
    stop = threading.Event()

    def run() -> None:
        k = 0
        while not stop.wait(0.25):
            k += 1
            try:
                wii.c.wiimote_input(0, extension="none" if k & 1 else "classic")
            except HarnessError:
                return
    t = threading.Thread(target=run)
    t.start()
    try:
        yield
    finally:
        stop.set()
        t.join()


@pytest.mark.parametrize("low_lag", [True, False], ids=["low-lag", "stock"])
def test_wii_direct(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str,
                    low_lag: bool) -> None:
    """A Wii and a PC in Direct: they meet by connect code, play the same match, every confirmed frame is the same."""
    test = f"wii-direct-{'low-lag' if low_lag else 'stock'}"
    ua, ub = backend.create_user("Wendy", "WEND"), backend.create_user("Percy", "PERC")
    wii = boot_wii(dolphin, "wii", ua, gpu_backend, test, low_lag, extension="Classic")
    sim, ini = link()
    pc = T._boot(dolphin, "wii-pc", backend, ub, gpu_backend, test, "gameplay", dolphin_ini=ini)
    T._both(wii.to_main_menu, pc.to_main_menu)
    T._both(wii.to_online_page, pc.to_online_page)
    T._both(lambda: wii.to_css("direct"), lambda: pc.to_css("direct"))
    wii.open_keypad()
    wii.type_code(ub.connect_code)
    time.sleep(2.2)
    pc.open_keypad()
    pc.type_code(ua.connect_code)
    T._peer_shown(pc, ua)
    # Anyone picks, whichever of the two hosts: both stay there until someone has.
    _wait(lambda: T.online_set.scene(pc.c) == "scSelStage" and T.online_set.scene(wii.c) == "scSelStage", 90, "both stage selects")
    pc.steps("wait 180")
    assert T.online_set.scene(pc.c) == "scSelStage", "the stage was decided without a pick"
    pc.steps("tap START 8")
    try:
        _wait(lambda: T.online_set.gstatus(pc.c)["phase"] == "running" and
              (T.online_set.gstatus(pc.c)["current_frame"] > 300 if WAITING else wii.match()["frames"] > 30), 40, "the match")
    except BaseException:
        stands(wii, pc)
        wii.shot("05-no-match")
        raise
    with busy_remote(wii):
        rep = play(pc, wii, float(os.environ.get("PPHARNESS_WII_SECONDS", "60")),
                   float(os.environ.get("PPHARNESS_WII_BURN_MS", "0")))
    rep["remote pools"] = pools = remote_pools(wii)
    wii.shot("05-match")
    pc.shot("05-match")
    if sim:
        rep["link"] = sim.format_stats()
        sim.stop()
    rep["said"] = [line.split("N[OSREPORT]: ")[-1] for line in wii.log().splitlines() if "[BO-Wii]" in line][-20:]
    (wii.out / "report.json").write_text(json.dumps(rep, indent=1))
    print(json.dumps(rep, indent=1))
    m, (at, pc_at) = rep["wii"], rep["elapsed"]
    assert all(free == listed for free, listed in pools.values()), ("the Wii Remote driver's buffers", pools)
    if rep["pc"]["phase"] == "running":
        assert at > 600 and abs(at - pc_at) < 120, rep["elapsed"]
    else:                                   # the match is over: both ended it at the same frame
        assert WAITING or m["frames"] == rep["pc"]["current_frame"], (m, rep["pc"])
    # What the Wii shows, not only what it computes: it once played a whole match behind one picture.
    assert rep["pictures"][0] == rep["pictures"][1], "the Wii's picture stood still"
    if WAITING:
        assert not m["on"] and rep["pc"]["phase"] == "running", (m, rep["pc"])
        return
    # Off again once the match is over.
    assert m["on"] == 1 or rep["pc"]["end_reason"] == "game set", ("the Wii played without rollback", m["reason"])
    assert m["reason"] == 0, m
    assert m["frames"] > 600 and m["checks"] > 100 and m["desyncs"] == 0, m
    assert rep["pc"]["phase"] == "running" or rep["pc"]["end_reason"], rep["pc"]


def skin_files(out: Path) -> dict[str, bytes]:
    """A Fox skin with pictures of its own, as the launcher's Make SD card puts it on a card: a costume of Project+'s own
    (so its bones are right) that the others see as costume 10, with a magenta battle portrait and stock icon."""
    import io
    import zipfile

    import test_skin_online as S
    from PIL import Image

    template = Path(S.patch_sd.TEMPLATE_SD)
    with open(template, "rb") as f:
        pac = fat32.Fat32(f).read_file(S.SKIN_SOURCE)
    out.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(out / "fox-skin.zip", "w") as z:
        z.writestr("FitFox06.pac", pac)
        for name, size in {"csp": (128, 160), "bp": (48, 56), "stc": (32, 32)}.items():
            png = io.BytesIO()
            Image.new("RGBA", size, (255, 0, 255, 255)).save(png, "PNG")
            z.writestr(f"{name}.png", png.getvalue())
    user, card = out / "user-data", out / "card"
    for d in (user, card):
        shutil.rmtree(d, ignore_errors=True)
        d.mkdir(parents=True)
    print(S._play_setup(user, template, out / "online", out / "fox-skin.zip", "--wii", str(card), "--others", "10"))
    return {"/" + p.relative_to(card).as_posix(): p.read_bytes() for p in card.rglob("*") if p.is_file()}


def test_wii_own_skin(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """A skin of the launcher's on a Wii's card is a costume slot of its own after Project+'s, as on a PC. Online the other
    player gets the costume it stands for, the Wii plays and shows the skin, and every confirmed frame is the same."""
    import test_skin_online as S

    test = "wii-own-skin"
    files = skin_files(T.ARTIFACTS / test)
    slots = files["/Project+/pf/plugins/bo-skins.bin"]
    assert slots[:8] == b"BOSK" + struct.pack(">I", 1), slots.hex()
    kind, slot, base, shown = slots[8:12]
    assert kind == S.FOX_KIND and slot >= 15 and base == 10 and shown == 1, slots.hex()
    ua, ub = backend.create_user("Wendy", "WEND"), backend.create_user("Percy", "PERC")
    wii = boot_wii(dolphin, "wii", ua, gpu_backend, test, files=files)
    sim, ini = link()
    pc = T._boot(dolphin, "wii-pc", backend, ub, gpu_backend, test, "gameplay", dolphin_ini=ini)
    T._both(wii.to_main_menu, pc.to_main_menu)
    T._both(wii.to_online_page, pc.to_online_page)
    T._both(lambda: wii.to_css("direct"), lambda: pc.to_css("direct"))
    S.pick_slot(wii, slot)
    wii.steps("wait 60")
    wii.shot("03-css-skin")
    wii.open_keypad()
    wii.type_code(ub.connect_code)
    time.sleep(2.2)
    pc.open_keypad()
    pc.type_code(ua.connect_code)
    T._peer_shown(pc, ua)
    _wait(lambda: T.online_set.scene(pc.c) == "scSelStage" and T.online_set.scene(wii.c) == "scSelStage", 90, "both stage selects")
    assert wii.local()["lock"]["costume"] == base, wii.local()["lock"]
    wii.steps("wait 180")
    wii.shot("04-stage-select")
    pc.steps("tap START 8")
    _wait(lambda: T.online_set.gstatus(pc.c)["phase"] == "running" and wii.match()["frames"] > 30, 60, "the match")
    costumes = [[p["costume"] for p in side["players"][:2]] for side in (wii.session(), ppom.read_session(pc.c, ppom.find_block(pc.c)))]
    assert costumes[0] == costumes[1] and max(costumes[0]) < 15, costumes
    assert S.tag_path(wii).endswith(f"/fox/FitFox${ppom.own_skin_hex(slot)}.pac"), S.tag_path(wii)
    assert all(t >= 0x78 for t in pc.c.read_mem(S.TAG_COSTUME_TAG, 4)), "the PC has a skin"
    wii.steps("wait 240")
    wii.shot("05-match-start")
    pc.shot("05-match-start")
    rep = play(pc, wii, float(os.environ.get("PPHARNESS_WII_SECONDS", "40")))
    if sim:
        rep["link"] = sim.format_stats()
        sim.stop()
    print(json.dumps(rep, indent=1))
    m = rep["wii"]
    assert m["frames"] > 600 and m["checks"] > 100 and m["desyncs"] == 0, m
    assert rep["pc"]["phase"] == "running" or rep["pc"]["end_reason"], rep["pc"]


def stopped(wii: WiiGame) -> str:
    """The game's exception screen, as the console prints it; "" while it runs."""
    text = wii.log()
    i = max(text.find("Unhandled Exception"), text.find("attempted to access invalid address"))
    return text[max(0, i - 400):i + 1500] if i >= 0 else ""


def test_wii_unranked(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """A Wii in the Unranked queue: it searches, stops searching, searches again, is paired with a PC by the server, and
    the set starts by itself. It has a name tag: picking a character with one stopped the console, as Brawl puts the
    name into its own Wi-Fi player data, and that object only exists after a real login."""
    test = "wii-unranked"
    ua, ub = backend.create_user("Wilma", "WILM"), backend.create_user("Petra", "PETR")
    wii = boot_wii(dolphin, "wii", ua, gpu_backend, test)
    pc = T._boot(dolphin, "wii-pc", backend, ub, gpu_backend, test, "gameplay")

    def until(cond: Callable[[], Any], seconds: float, what: str) -> Any:
        def check() -> Any:
            assert not stopped(wii), stopped(wii)
            return cond()
        try:
            return _wait(check, seconds, what)
        except BaseException:
            print("the console:", stopped(wii) or "no exception")
            wii.shot("05-stopped")
            raise
    try:
        T._both(wii.to_main_menu, pc.to_main_menu)
        T._both(wii.to_online_page, pc.to_online_page)
        T._both(lambda: wii.to_css("unranked", tag=1), lambda: pc.to_css("unranked"))
        assert not stopped(wii), stopped(wii)
        assert wii.tag() >= 0, "no tag was picked"
        wii.steps("tap START 8", "wait 180")
        wii.shot("04-searching")
        wii.steps("tap B 8", "wait 120")
        wii.shot("04-search-ended")
        time.sleep(2.2)                     # the server takes one ticket per account per 2 s
        wii.steps("tap START 8", "wait 120")
        wii.shot("04-searching-again")
        n = pc.finds()
        pc.press_until("START", lambda: pc.finds() > n, "FIND_OPPONENT")
        T._peer_shown(pc, ua)
        until(lambda: T.online_set.gstatus(pc.c)["phase"] == "running" and wii.match()["frames"] > 30, 60, "the match")
    except BaseException:
        print("the console:", stopped(wii) or "no exception")
        raise
    rep = play(pc, wii, 40)
    wii.shot("05-match")
    print(json.dumps(rep, indent=1))
    assert not stopped(wii), stopped(wii)
    assert rep["wii"]["frames"] > 600 and rep["wii"]["desyncs"] == 0, rep["wii"]
    assert rep["pc"]["phase"] == "running" or rep["pc"]["end_reason"], rep["pc"]


@pytest.mark.parametrize("who", ["wii", "pc"])
def test_wii_quit_in_unranked(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str,
                              who: str) -> None:
    """L+R+A+START in an Unranked match, on either side: both games end at once, both players are on the character
    select, still together, without an error, and the next game starts from there. The Wii once played on alone until
    the opponent's inputs had been missing for 4 seconds, and then said "Connection ended."."""
    test = f"wii-quit-{who}"
    ua, ub = backend.create_user("Wilma", "WILM"), backend.create_user("Petra", "PETR")
    wii = boot_wii(dolphin, "wii", ua, gpu_backend, test)
    sim, ini = link()
    pc = T._boot(dolphin, "wii-pc", backend, ub, gpu_backend, test, "gameplay", dolphin_ini=ini)
    G = T.online_set.gstatus
    try:
        T._both(wii.to_main_menu, pc.to_main_menu)
        T._both(wii.to_online_page, pc.to_online_page)
        T._both(lambda: wii.to_css("unranked"), lambda: pc.to_css("unranked"))
        wii.steps("tap START 8", "wait 60")
        n = pc.finds()
        pc.press_until("START", lambda: pc.finds() > n, "FIND_OPPONENT")
        _wait(lambda: G(pc.c)["phase"] == "running" and wii.match()["frames"] > 200, 90, "the match")
        first = G(pc.c)["session_id"] if "session_id" in G(pc.c) else None
        (wii if who == "wii" else pc).steps("hold L+R+A+START 20")
        t0 = time.monotonic()
        _wait(lambda: wii.scene() == "scSelctCharacter", 20, "the Wii's character select", 0.1)
        took = time.monotonic() - t0
        _wait(lambda: pc.scene() == "scSelctCharacter", 20, "the PC's character select", 0.1)
        wii.steps("wait 90")
        wii.shot("06-after-the-quit")
        pc.shot("06-after-the-quit")
        said = [line.split("N[OSREPORT]: ")[-1] for line in wii.log().splitlines() if "[BO-" in line][-25:]
        print("the Wii was back after", round(took, 1), "s; it said:", *said, sep="\n  ")
        assert G(pc.c)["end_reason"] == "quit", G(pc.c)
        assert not any("simulation aborted" in line for line in said), said
        assert took < 8, took
        # The same two again, without a new search.
        frames = wii.match()["frames"]
        T._both(lambda: wii.steps("wait 30", "tap A 8", "wait 40", "tap START 8"),
                lambda: pc.steps("wait 30", "tap A 8", "wait 40", "tap START 8"))
        _wait(lambda: G(pc.c)["phase"] == "running" and 30 < wii.match()["frames"] < max(frames, 200), 90, "the next match")
        print("next match", wii.match(), first)
        assert not stopped(wii), stopped(wii)
    except BaseException:
        print("the console:", stopped(wii) or "no exception", wii.log()[-3000:])
        wii.shot("06-failed")
        pc.shot("06-failed")
        raise
    finally:
        if sim:
            sim.stop()


def test_wii_replay(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """The console keeps its games as .brep files on its card (source/wii/replay.cpp): the first game's has the id, the
    setup and every pad of the PC's own file of it, and each checksum it has is the PC's. The second game's other player
    vanishes: that file is whole too, up to the last frame both had."""
    test = "wii-replay"
    ua, ub = backend.create_user("Wilma", "WILM"), backend.create_user("Petra", "PETR")
    wii = boot_wii(dolphin, "wii", ua, gpu_backend, test)
    sim, ini = link()
    pc = T._boot(dolphin, "wii-pc", backend, ub, gpu_backend, test, "gameplay", dolphin_ini=ini)
    G = T.online_set.gstatus

    def written(n: int) -> str:
        """The console's own line on its n-th file."""
        def lines() -> list[str]:
            return [ln.split("[BO-Replay] ")[1] for ln in wii.log().splitlines() if "[BO-Replay] " in ln]
        _wait(lambda: len(lines()) >= n, 30, f"the console's file {n}")
        print(lines()[n - 1])
        assert lines()[n - 1].startswith("error 0,"), lines()
        return lines()[n - 1].split(" ms: ", 1)[1].strip()
    try:
        T._both(wii.to_main_menu, pc.to_main_menu)
        T._both(wii.to_online_page, pc.to_online_page)
        T._both(lambda: wii.to_css("unranked"), lambda: pc.to_css("unranked"))
        wii.steps("tap START 8", "wait 60")
        # What the console keeps in memory for this must not cost it chat or rooms (it did: one block's room for both).
        assert "[Block] chat: error 0" in wii.log() and "[Block] rooms: error 0" in wii.log()
        wii.shot("04-searching")
        n = pc.finds()
        pc.press_until("START", lambda: pc.finds() > n, "FIND_OPPONENT")
        # The stick is held from before GO: the fight's first frame must have it (below).
        _wait(lambda: G(pc.c)["phase"] == "running" and 0 < wii.match()["frames"] < GO, 90, "the match")
        wii.c.pad_set(0, main=(255, 128))
        _wait(lambda: wii.match()["frames"] > GO + 40, 30, "GO")
        wii.c.pad_clear(0)
        rep = play(pc, wii, float(os.environ.get("PPHARNESS_WII_SECONDS", "30")))
        assert rep["wii"]["desyncs"] == 0, rep
        print("rollbacks", rep["wii"]["rollbacks"], "heap", wii.match())
        ended = G(pc.c)["phase"] != "running"
        if not ended:
            pc.steps("hold L+R+A+START 20")
        path = pc.c.call("replay_recording", flush=True)["path"]
        T._both(lambda: _wait(lambda: wii.scene() == "scSelctCharacter", 30, "the Wii's character select"),
                lambda: _wait(lambda: pc.scene() == "scSelctCharacter", 30, "the PC's character select"))
        first = written(1)
        wii.steps("wait 90")
        T._both(lambda: wii.steps("wait 30", "tap A 8", "wait 40", "tap START 8"),
                lambda: pc.steps("wait 30", "tap A 8", "wait 40", "tap START 8"))
        _wait(lambda: G(pc.c)["phase"] == "running" and 200 < wii.match()["frames"] < 1200, 90, "the next match")
        pc.inst.stop()
        second = written(2)
        assert not stopped(wii), stopped(wii)
    except BaseException:
        print("the console:", stopped(wii) or "no exception", wii.log()[-3000:])
        wii.shot("06-failed")
        raise
    finally:
        if sim:
            sim.stop()
    wii.inst.stop()
    card = fat32.open_image(str(wii.inst.user_dir / "Wii" / "sd.raw"))
    assert not card.check()
    kept = []
    for name in (first, second):
        at = wii.out / name.rsplit("/", 1)[1]
        at.write_bytes(card.read_file(name))
        kept.append(R.read(at))
    ours, cut = kept
    theirs = R.read(path)
    for r in kept:
        print(r.path.name, r.path.stat().st_size, "bytes,", len(r.slots), "frames", json.dumps(r.endg), json.dumps(r.info))
    print("the PC's:", Path(path).name, len(theirs.slots), "frames", json.dumps(theirs.endg), json.dumps(theirs.info))
    assert ours.uid == theirs.uid
    # Their own: which slot is this machine's, and what a console says about its checksums. Only the PC's file has the song
    # its player heard and the item marks the match before left (since 2026-12-29 and 12-31; Project+ never reads the marks).
    mine = {"local_slot", "sums_every", "song", "item_marks"}
    a, b = ({k: v for k, v in r.setup.items() if k not in mine | {"match_setup", "session"}} for r in (ours, theirs))
    assert a == b, [(k, a.get(k), b.get(k)) for k in a.keys() | b.keys() if a.get(k) != b.get(k)]
    sa, sb = (bytes.fromhex(r.setup["session"]) for r in (ours, theirs))
    print("SESSION differs at", [hex(i) for i in range(min(len(sa), len(sb))) if sa[i] != sb[i]], len(sa), len(sb))
    n = min(len(ours.slots), len(theirs.slots))
    assert n > 600 and abs(len(ours.slots) - len(theirs.slots)) < 40, (len(ours.slots), len(theirs.slots))
    for f in range(n):
        assert ours.slots[f] == theirs.slots[f], f"frame {f}: {ours.slots[f].hex()} {theirs.slots[f].hex()}"
    # What the console's player holds counts from GO on. Until 2027-01-01 it was sent from the game's frame 240 only.
    at = 64 * ours.setup["local_slot"] + 0x30
    held = next(f for f in range(n) if ours.slots[f][at])
    print("the Wii's stick: from frame", held)
    assert held < GO, f"the Wii's input begins {held - GO} frames after GO"
    every = ours.setup["sums_every"]
    have = [f for f in range(n) if (f + 1) % every == 0 and ours.checksums[f]]
    assert len(have) > n // every - 4 and all(ours.checksums[f] == theirs.checksums[f] for f in have)
    assert ours.endg["endMethod"] == theirs.endg["endMethod"] == ("game" if ended else "quit")
    assert cut.endg["endMethod"] == "disconnect" and len(cut.slots) > 150 and cut.trailer and cut.uid != ours.uid


def test_wii_name_tag(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """Direct's character select with a name tag: tag, character, another character, START."""
    user = backend.create_user("Tagan", "TAGA")
    wii = boot_wii(dolphin, "wii", user, gpu_backend, "wii-tag")
    try:
        wii.to_main_menu()
        wii.to_online_page()
        wii.to_css("direct", tag=1)
        assert wii.tag() >= 0, "no tag was picked"
        wii.steps("tap B 8", "wait 30", "stick right 12", "wait 5", "tap A 8", "wait 30", "tap START 8", "wait 120")
        wii.shot("04-start")
    except BaseException:
        print("the console:", stopped(wii) or "no exception")
        raise
    assert not stopped(wii), stopped(wii)


def shown_code(backend: OnlineBackend) -> str:
    """The digits a Wii shows now; "" none."""
    for left in range(7, -1, -1):
        try:
            rows = backend.query("SELECT code FROM wii_signins WHERE uid IS NULL AND expires_at > now()")
            return rows[0][0] if rows else ""
        except BackendError:                    # Windows now and then drops a new local connection
            if not left:
                raise
            time.sleep(1)
    return ""


def test_wii_signs_in_inside_the_game(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                      gpu_backend: str) -> None:
    """A Wii with no account: A on an online mode shows a code (the box's QR code is the same link), the player approves
    it on the website, the modes open without a restart, and the card has the profile the app would have written."""
    user = backend.create_user("Knuckles", "KNUX")
    wii = boot_wii(dolphin, "wii", user, gpu_backend, "wii-sign-in", signed_in=False)

    def code() -> str:
        return shown_code(backend)
    wii.to_main_menu()
    wii.to_online_page()
    assert not code()
    wii.steps("tap A")
    first = _wait(code, 15, "the code", 1)
    wii.steps("wait 30")
    wii.shot("03-code")
    # B closes it and ends its code, and the page behind it stays; A opens it again on another one.
    wii.steps("tap B 12", "wait 20")
    wii.shot("03-closed")
    _wait(lambda: not code(), 10, "the end of the closed box's code", 1)
    wii.steps("tap A")
    second = _wait(code, 15, "the second code", 1)
    assert second != first
    backend._http("POST", "/v1/auth/wii/approve", {"code": second}, token=user.session_token)
    wii.steps("wait 240")
    wii.shot("04-signed-in")
    wii.steps("tap A", "wait 30")
    wii.to_css("direct")
    assert wii.scene() == "scSelctCharacter"
    assert "profile saved" in wii.log()
    wii.inst.stop()
    card = fat32.open_image(str(wii.inst.user_dir / "Wii" / "sd.raw"))
    assert card.read_file(PROFILE) == profile(user)
    assert not card.check()


def test_wii_and_a_pc_with_one_account(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                       gpu_backend: str) -> None:
    """The same account in a PC's game too: the newest has the server's connection and the Wii waits, signed in and
    without asking for it again. A search on the Wii takes it back without a restart, and the PC's game waits then."""
    user = backend.create_user("Wilma", "WILM")
    said = "online connection ended: Signed in from another game."

    def taken() -> int:
        return backend.log_text("mm").count(said)
    before = taken()
    wii = boot_wii(dolphin, "wii", user, gpu_backend, "wii-one-account")
    wii.to_main_menu()
    pc = T._boot(dolphin, "wii-pc", backend, user, gpu_backend, "wii-one-account", "gameplay")
    pc.to_main_menu()
    _wait(lambda: taken() == before + 1, 30, "the PC's game to take the connection")
    wii.to_online_page()
    wii.shot("03-taken")
    time.sleep(10)
    assert taken() == before + 1, "the two games take it from each other"
    wii.to_css("unranked")
    wii.steps("tap START 8", "wait 120")
    wii.shot("04-searching")
    _wait(lambda: taken() == before + 2, 15, "the Wii to take it back")
    time.sleep(10)
    assert taken() == before + 2, "the two games take it from each other"
    assert not stopped(wii), stopped(wii)


def test_wii_wifi_slow_to_join(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                               gpu_backend: str) -> None:
    """IOS gives up on the Wi-Fi three times (-33, 27 seconds each), as a real console did. The first time nothing is
    said, the second the reason is; the server is reached the moment the network is there, not a pause and a failed try
    later. The stand-in's link is a LAN adapter's, and there the reason says to try the other USB port."""
    wii = boot_wii(dolphin, "wii", backend.create_user("Toad", "TOAD"), gpu_backend, "wii-slow-wifi",
                   env={"PPR_PLAIN_WII_TIMEOUTS": "3"})
    wii.to_main_menu()
    wii.to_online_page()
    told = b"Try the LAN adapter in the other USB port (error -33)."
    wii.steps("wait 1200")                              # 20 of the first 27 seconds, and past the old limit of 10
    assert not wii.find(told)
    wii.steps("wait 1000")                              # into the second start
    assert not wii.find(told), "the first time-out was told"
    _wait(lambda: wii.steps("wait 20") or wii.find(told), 60, "the reason, after the second time-out", 0.1)
    wii.steps("wait 10")
    wii.shot("03-told")                                 # the page's line changed with nothing pressed
    wii.steps("tap B", "wait 60")
    wii.shot("04-main-menu")
    wii.steps("wait 2400")                              # the fourth start works; its notes are written every 4 seconds
    wii.shot("04-main-menu-online")                     # still the main menu's own line
    wii.steps("tap A", "wait 90")
    wii.shot("05-online")
    wii.to_css("direct")
    assert wii.scene() == "scSelctCharacter"
    wii.inst.stop()
    notes = fat32.open_image(str(wii.inst.user_dir / "Wii" / "sd.raw")).read_file("/Project+/pf/plugins/bo-net.txt")
    lines = [ln.split() for ln in notes.decode().splitlines()]
    print(notes.decode())
    steps = [(ln[-2], int(ln[-1], 16), int(ln[0])) for ln in lines if ln[0].isdigit()]
    there = next(t for what, v, t in steps if (what, v) == ("start", 0))
    up = next(t for what, v, t in steps if (what, v) == ("mm", 2))
    assert ("mm", 4) not in [s[:2] for s in steps], "gave the server up while the network was starting"
    assert up - there <= 2, f"online {up - there} s after the network"


def test_wii_boots_to_the_main_menu(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                    gpu_backend: str) -> None:
    """The first screen has VERSUS, SOLO and PLAY ONLINE; Versus works from it, and so does Direct afterwards."""
    wii = boot_wii(dolphin, "wii", backend.create_user("Boo", "BOOT"), gpu_backend, "wii-boot")
    try:
        wii.to_main_menu()
        wii.to_versus()
        wii.to_online_page()
        wii.to_css("direct")
    except BaseException:
        print("the console:", stopped(wii) or "no exception")
        raise
    assert wii.scene() == "scSelctCharacter"
    assert not stopped(wii), stopped(wii)


def test_wii_doubles(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """2V2: a Wii and three PCs find each other and play. No desync, and the PCs don't slow down for the console."""
    G, scene, local, test = T.online_set.gstatus, T.online_set.scene, T.online_set.local, "wii-doubles"
    users = [backend.create_user(*n) for n in (("Wendy", "WEND"), ("Cyrus", "CYRU"), ("Pip", "PIPP"), ("Paula", "PAUL"))]
    wii = boot_wii(dolphin, "wii", users[0], gpu_backend, test)
    pcs: list[Any] = [None] * 3

    def boot(i: int) -> None:
        pcs[i] = T._boot(dolphin, f"wii-pc{i}", backend, users[i + 1], gpu_backend, test, "gameplay")
        pcs[i].to_main_menu()
        pcs[i].to_online_page()
        pcs[i].to_css("twos")
    try:
        T.online_set.both(*[lambda i=i: boot(i) for i in range(3)])
        wii.to_main_menu()
        wii.to_online_page()
        wii.to_css("twos")
        for g in pcs:
            n = g.finds()
            g.press_until("START", lambda g=g, n=n: g.finds() > n, "FIND_OPPONENT")
        wii.steps("wait 120", "tap START 8")
        _wait(lambda: all(scene(g.c) == "scSelctCharacter" and local(g.c)["state"] == 2 for g in pcs) and wii.local()["state"] == 2,
              240, "all four together")
        time.sleep(3)

        def ready(g: Any) -> None:
            for _ in range(6):
                if (g.local() if g is wii else local(g.c))["lock"]["ready"]:
                    return
                g.steps("tap START 8", "wait 40")
        T.online_set.both(*[lambda g=g: ready(g) for g in (wii, *pcs)])
        _wait(lambda: all(G(g.c)["phase"] == "running" for g in pcs) and wii.match()["frames"] > 30, 180, "the match")
        F._macro = T.online_set._gentle_macro()
        stop = threading.Event()
        th = [threading.Thread(target=lambda g=g, i=i: F.fight([F.Seat(g.c, local(g.c)["local_port"], 0, str(i))], 60 * 60 * 3,
                                                               mode="random", seed=str(i), stop=stop.is_set)) for i, g in enumerate(pcs)]
        for t in th:
            t.start()
        first, at = wii.match()["frames"], time.time()
        time.sleep(40)
        m, took = wii.match(), time.time() - at
        stop.set()
        for t in th:
            t.join()
        print((m["frames"] - first) / took, "frames a second", m)
        assert m["desyncs"] == 0 and m["checks"] > 20 and m["reason"] == 0, m
        assert not any(G(g.c)["following_peer"] for g in pcs)
        wii.shot("doubles")
    finally:
        wii.shot("99-end")
        stopped(wii)
