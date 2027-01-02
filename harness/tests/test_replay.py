"""Replays (docs/design/replays.md): every player records the online games they play, and a
fresh Dolphin plays a recording back as the game that was played.

The playback Dolphin boots P+ with the plugin, no account and its own menus; `replay_play` arms
the file, Dolphin asks the game for the playback (PPOM v8, LOCAL's Direct-invite counter with the
number 3), the plugin opens the recorded mode's CSS and starts the match from the recorded
SESSION, and the session rebuilds the match as a joiner rebuilds its host's: the setup the live
peers compared must be the same, then the recorded host's sync block and task order, the
countdown, and the recorded inputs, every frame once. Each frame's checksum is compared with the
file's.

Screenshots and replays: run/artifacts/replays/.
"""

from __future__ import annotations

import concurrent.futures
import json
import re
import shutil
import struct
import subprocess
import sys
import time
import types
import zlib
from pathlib import Path
from typing import Any, Callable

import pytest

from ppharness.backend import OnlineBackend
from ppharness.client import HarnessCommandError, HarnessConnectionError
from ppharness.instance import DolphinInstance, InstanceConfig
from ppharness.recomp import RecompInstance

sys.path.insert(0, str(Path(__file__).resolve().parent))
from test_online_game import (  # noqa: E402
    PLUGIN, ROOT, Game, _boot, _connected_direct, _wait, backend)  # noqa: F401
import online_set  # noqa: E402
import patch_sd  # noqa: E402
import ppom  # noqa: E402
from ppharness import brawl as B  # noqa: E402
from ppharness import replay as R  # noqa: E402

ARTIFACTS = ROOT / "run" / "artifacts" / "replays"

# P+'s record of a port's fighter variables (Memory.asm, "LA Variables Expansion"), and how much of it the port's
# first fighter has: nothing writes the rest in a 2-player match, and scripts read it.
FIGHTER_VARIABLES, PORT_RECORD, FIRST_FIGHTER = 0x935F0000, 0x880, 0x2D4

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu]


def _viewer(dolphin: Callable[..., DolphinInstance], be: OnlineBackend, gpu_backend: str,
            test: str, name: str = "viewer") -> Game:
    """A playback Dolphin: P+ with the plugin and the test servers (never prod), on the Direct
    CSS with the live games' test rules.

    The live games played the harness's short rules (CFG_TEST_RULES keeps the set rule's stocks
    and times, written on their CSS), which are part of the match setup: the viewer must have
    them too, or playback refuses the match (the setup differs). So it goes to the Direct CSS
    (logged in, as the CSS is locked otherwise) and gets them there; playback then starts from
    that idle CSS (the plugin takes a replay on an idle CSS of the replay's mode). The launcher's
    playback Dolphin has no account and starts from the menus, with real rules from SESSION."""
    user = be.create_user(name, name[:4].upper())
    v = _boot(dolphin, name, be, user, gpu_backend, test, "gameplay", artifacts=ARTIFACTS)
    v.to_main_menu()
    v.to_online_page()
    v.to_css("direct", 0)
    B.write_rules(v.c, stocks=1, minutes=2, items_off=True)
    ppom.allow_test_rules(v.c)
    return v


def _recording(g: Game) -> R.Replay:
    st = g.c.call("replay_recording", flush=True)
    path = Path(st["path"])
    assert path.exists(), st
    return R.read(path)


def _play(v: Game, path: Path, timeout: float = 900) -> dict[str, Any]:
    """Plays `path` on the viewer to its end; returns playback's status."""
    v.c.call("replay_play", path=str(path))
    _wait(lambda: v.c.call("replay_status")["started"], 240, "the replay's match to start")
    # (started is the barrier, in the match's loading; the shot waits for frames on screen.)
    _wait(lambda: (lambda s: s["finished"] or s.get("shown", -1) >= s.get("first_frame", 0) + 60)(v.c.call("replay_status")), 120,
          "the replay's first second")
    v.shot(f"{path.stem[:40]}-started")
    st = _wait(lambda: (lambda s: s if s["finished"] or s["phase"] == "error" else None)(
        v.c.call("replay_status")), timeout, "the replay's last frame", )
    v.shot(f"{path.stem[:40]}-ended")
    return st


def _status(v: Game) -> dict[str, Any]:
    return v.c.call("replay_status")


def _shown(v: Game, frame: int, what: str, timeout: float = 120) -> dict[str, Any]:
    """Paused, not seeking, with `frame` on screen."""
    return _wait(lambda: (lambda s: s if s["paused"] and not s["seeking"] and s["shown"] == frame else None)(
        _status(v)), timeout, what)


def _song(v: Game) -> int:
    """The id of the song sndSystem plays, 0 for none (its handle empty, or stopBGM called)."""
    snd = v.c.read_u32(0x805A01D0)
    handle, song = struct.unpack(">Ii", v.c.read_mem(snd + 0x6E0, 8))
    return song if handle and song != -1 else 0


def _rule_state(v: Game) -> int:
    """stOperatorRuleMelee's state: 2 while a game set's "GAME!" plays, 5 once it is over."""
    scene = v.c.read_u32(v.c.read_u32(0x805A0060) + 4)
    return v.c.read_mem(v.c.read_u32(scene + 0x54) + 0x40, 1)[0]


def _seek_around(v: Game, path: Path) -> dict[str, Any]:
    """Plays `path` holding at its end, and on the way: pause, steps forward and back, jumps of
    5 s back and 10 s forward, a seek to the start, on to the end, and back from it. Every frame run again
    after a keyframe was put back is checked against the file's checksum like the others."""
    def ctl(action: str, arg: float | None = None) -> None:
        v.c.call("replay_control", action=action, **({"arg": arg} if arg is not None else {}))

    rest = [(FIGHTER_VARIABLES + PORT_RECORD * port + FIRST_FIGHTER, PORT_RECORD - FIRST_FIGHTER) for port in range(4)]
    for addr, size in rest:   # what earlier games leave there
        v.c.write_mem(addr, b"\xff" * size)
    v.c.call("replay_play", path=str(path), hold_at_end=True)
    _wait(lambda: _status(v)["started"], 240, "the replay's match to start")
    # (A leftover flag had REX's Zero land in half the time: a desync with a player who had none.)
    assert not any(any(v.c.read_mem(addr, size)) for addr, size in rest), "fighter variables left over from before the match"
    # (Past the 5 s jumped back below, and before the end of a 1-stock game, ~470 frames.)
    st = _wait(lambda: (lambda s: s if s["shown"] >= 400 else None)(_status(v)), 240, "frame 400")
    last = st["last_frame"]
    ctl("pause")
    st = _wait(lambda: (lambda s: s if s["paused"] and not s["seeking"] else None)(_status(v)), 30, "the pause")
    f = st["shown"]
    song = _song(v)
    assert song, "the match has no song"
    time.sleep(1)
    assert _status(v)["shown"] == f, "paused, the frame must not move"
    # Paused, the picture stays (the engine shows the last frame again: EmissaryRecomp from the
    # core's Engine::WhileStandingStill, its window answering meanwhile).
    if isinstance(v.inst, RecompInstance):
        time.sleep(6)
        assert v.inst.window_hung() is False, "the recomp's window stopped answering while paused"
    assert _picture(v.shot(f"{path.stem[:30]}-paused")), "paused, the picture is gone"
    ctl("step")
    _shown(v, f + 1, "one step forward")
    for k in range(3):
        ctl("back")
        _shown(v, f - k, f"step back {k + 1}")
    v.shot(f"{path.stem[:30]}-stepped-back")
    ctl("jump", -5)
    _shown(v, f - 2 - 300, "a jump back of 5 s")
    ctl("jump", 10)
    _shown(v, min(f - 2 + 300, last), "a jump forward of 10 s")
    ctl("seek", 30)
    _shown(v, 30, "a seek near the start")
    st = _status(v)
    assert st["keyframes"] >= 3, st
    ctl("play")
    st = _wait(lambda: (lambda s: s if s["at_end"] else None)(_status(v)), 600, "the end, held")
    v.shot(f"{path.stem[:30]}-end")
    # Held once "GAME!" has played, past the file's last frame, with the match still there.
    assert st["shown"] == st["last_frame"], st
    assert v.scene() == "scMelee" and _rule_state(v) == 5, (v.scene(), _rule_state(v))
    # The game stopped its song as the match ended (~17 frames before the last): back from there the
    # replay has it again (bug report #1124).
    assert not _song(v), "the song plays on at the end"
    ctl("jump", -5)
    _shown(v, st["last_frame"] - 300, "a jump back from the end")
    ctl("play")
    _wait(lambda: _song(v) == song, 3, "the song to play again after a jump back from the end")
    _wait(lambda: (lambda s: s if s["at_end"] else None)(_status(v)), 60, "the end, held again")
    ctl("back")
    _shown(v, st["last_frame"] - 1, "a step back from the end")
    ctl("play")
    _wait(lambda: (lambda s: s if s["at_end"] and s["shown"] == st["last_frame"] else None)(_status(v)),
          60, "the end again")
    ctl("play")   # at the end: the match ends as it did for its player
    return _wait(lambda: (lambda s: s if s["finished"] else None)(_status(v)), 120, "the replay to end")


def _picture(shot: Path) -> bool:
    """A screenshot with a picture in it, not a black (or one-colour) frame. Without Pillow, or
    without a file (an engine that takes none), nothing is checked."""
    try:
        from PIL import Image, ImageStat
    except ImportError:
        return True
    if not shot.exists():
        return True
    stat = ImageStat.Stat(Image.open(shot).convert("L"))
    return stat.mean[0] > 8 and stat.stddev[0] > 4


def _check_pair(fa: R.Replay, fb: R.Replay) -> None:
    """Both players' files of one game: the same game id, inputs and (confirmed) checksums."""
    assert fa.uid == fb.uid
    assert fa.trailer and fb.trailer, (fa.truncated, fb.truncated)
    assert fa.endg and fb.endg and fa.endg["endMethod"] == fb.endg["endMethod"] == "game", (fa.endg, fb.endg)
    assert fa.first_frame == fb.first_frame and fa.ports == fb.ports == 0x3
    final = min(fa.endg["finalFrame"], fb.endg["finalFrame"])
    n = final - fa.first_frame + 1
    # (A 1-stock game of the scripted players: since the frame-end present reads the controller again
    # after the loop top's wait, the scripts' presses land a poll later and the game ends ~580 frames in.)
    assert n > 300, n
    assert fa.slots[:n] == fb.slots[:n]
    assert fa.checksums[:n] == fb.checksums[:n]
    assert {p["displayName"] for p in fa.info["players"]} == {p["displayName"] for p in fb.info["players"]}
    assert fa.info["mode"] == "direct" and fa.info["matchId"] == fb.info["matchId"] != ""
    # Raw fighter memory: every frame of both ports (FTSP says what the blocks are).
    assert fa.fighter_block == fa.fighter_spec["bytes"] and len(fa.fighters) == 2
    assert all(len(d) == len(fa.slots) * fa.fighter_block for d in fa.fighters)
    # The posture block's position (x at +0xC, a big-endian float) moves during the game.
    xs = {R.fighter_block(fa, 0, f, "posture")[0xC:0x10] for f in range(fa.first_frame, fa.last_frame, 60)}
    assert len(xs) > 3, xs


def _as_a_wii_keeps_it(rep: R.Replay, out: Path) -> Path:
    """The same game with a checksum of every eighth frame only, 0 for the others, and "sums_every" in its setup."""
    data = rep.path.read_bytes()
    new, off = bytearray(data[:32]), 32
    while data[off:off + 4] != b"ENDG":
        typ, flags, stored, _, _ = struct.unpack_from("<4sIIII", data, off)
        raw = bytearray(data[off + 20:off + 20 + stored])
        if flags & R.FLAG_DEFLATE:
            raw = bytearray(zlib.decompress(raw))
        off += 20 + stored
        if typ == b"SETP":
            raw = bytearray(json.dumps({**json.loads(raw), "sums_every": 8}).encode())
        elif typ == b"FRMS":
            first, count, ports = struct.unpack_from("<IHB", raw, 0)
            for f in range(count):
                if (first + f + 1) % 8:
                    struct.pack_into("<I", raw, 8 + count * 64 * ports.bit_count() + 4 * f, 0)
        elif typ in (b"FTSP", b"FTRM"):
            continue
        new += struct.pack("<4sIIII", typ, flags & ~R.FLAG_DEFLATE, len(raw), len(raw), zlib.crc32(raw)) + raw
    tail = struct.pack("<4sII", b"BRPT", len(new), rep.last_frame)
    new += data[off:-16] + tail + struct.pack("<I", zlib.crc32(tail))
    out.write_bytes(new)
    return out


@pytest.mark.slow
def test_direct_game_records_on_both_and_plays_back(backend: OnlineBackend,
                                                   dolphin: Callable[..., DolphinInstance],
                                                   gpu_backend: str) -> None:
    """A Direct game under the gameplay session: both players' Dolphins write a replay of it
    (the same game id, inputs and checksums in both), and a fresh Dolphin plays each one back to
    the end with every frame's checksum equal to the recorded one."""
    test = "direct"
    a, b, ua, ub = _connected_direct(backend, dolphin, gpu_backend, "replay-direct", ("mona", "nick"),
                                     stocks=1)
    online_set.play_set([a, b], games=1, mode="direct", panels={g.name: g.panel for g in (a, b)})
    online_set.wait(lambda: not any(g.c.call("replay_recording")["recording"] for g in (a, b)), 60,
                    "both recordings to end")
    fa, fb = _recording(a), _recording(b)
    _check_pair(fa, fb)
    out = ARTIFACTS / test
    out.mkdir(parents=True, exist_ok=True)
    for f in (fa, fb):
        shutil.copy2(f.path, out / f.path.name)
    for g in (a, b):
        g.c.mm_cancel()

    v = _viewer(dolphin, backend, gpu_backend, test)
    st = _play(v, fa.path)
    assert st["phase"] != "error", st
    assert st["desync_frame"] == -1, st
    assert st["frames_checked"] >= fa.endg["finalFrame"] - fa.first_frame, st
    # Back on the CSS for the next one.
    _wait(lambda: v.scene() == "scSelctCharacter", 120, "the CSS after the replay")
    # The match's memory starts the same on every machine, live and in playback (FillFreeMatchMemory).
    for g in (a, b, v):
        cleared = [(int(n), int(kb)) for n, kb in re.findall(
            r"match memory cleared: (\d+) heaps, (\d+) KB free", g.inst.log_path.read_text(errors="replace"))]
        assert cleared and all(n == 9 and kb > 3000 for n, kb in cleared), (g.name, cleared)
    # As a Wii keeps it (game-code, wii/replay.cpp).
    path = _as_a_wii_keeps_it(fa, out / "as-a-wii.brep")
    assert R.read(path).slots == fa.slots
    st = _play(v, path)
    assert st["phase"] != "error" and st["desync_frame"] == -1, st
    assert 0 < st["frames_checked"] <= len(fa.slots) // 8 + 1, st
    _wait(lambda: v.scene() == "scSelctCharacter", 120, "the CSS after the replay")
    # The other player's file, with the controls.
    st = _seek_around(v, fb.path)
    assert st["phase"] != "error", st
    assert st["desync_frame"] == -1, st
    _wait(lambda: v.scene() == "scSelctCharacter", 120, "the CSS after the replay")


@pytest.mark.slow
def test_three_player_room_game_plays_back(backend: OnlineBackend,
                                           dolphin: Callable[..., DolphinInstance],
                                           gpu_backend: str) -> None:
    """A room's free-for-all of three (P1, P2, P3): every player records it, and a fresh Dolphin
    plays one of the files back from a CSS of another mode (the plugin goes to the room mode's
    CSS for it), with no checksum differing. Rooms' SESSION (the room's view, its rules) and the
    3-4 player match (gone flags, the elimination order) come out of the file as they went in."""
    import contextlib
    import threading

    from test_rooms_game import CSS, create_room, pick, to_join_room, type_room_code, until_view
    from ppharness import flows as F

    test = "room3"
    ports = (0, 1, 2)
    users = [backend.create_user(n, f"RP{'ABC'[k]}X") for k, n in enumerate(["ria", "rib", "ric"])]
    gs = [_boot(dolphin, f"room-{x}", backend, u, gpu_backend, test, "gameplay", artifacts=ARTIFACTS)
          for x, u in zip("abc", users)]
    with concurrent.futures.ThreadPoolExecutor(3) as ex:
        list(ex.map(lambda g: g.to_main_menu(), gs))
        list(ex.map(lambda g: g.to_online_page(), gs))
    a = gs[0]
    code = create_room(a)
    pick(a)
    from test_rooms_game import PANEL_X, hand_to
    hand_to(a, PANEL_X[2], -10.0)
    a.steps("tap A 8", "wait 30")
    until_view(a, lambda v: v["slots"][2]["bits"] & ppom.SLOT_OPEN, "slot 3 open")
    hand_to(a, -23.0, 10.5)
    with concurrent.futures.ThreadPoolExecutor(2) as ex:
        list(ex.map(to_join_room, gs[1:]))
    for k, g in enumerate(gs[1:], 1):
        pick(g, right=2 * k)
    for g in gs:
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)
    for k, g in enumerate(gs[1:], 1):
        type_room_code(g, code)
        until_view(g, lambda v: v["flags"] & ppom.RF_IN, f"player {k + 1} in the room")
    until_view(a, lambda v: all(v["slots"][p]["bits"] & ppom.SLOT_TAKEN for p in ports), "all players")
    for g in gs:
        g.steps("wait 60")
    for g in gs:
        g.steps("tap START 8", "wait 10")
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] in ("running", "error", "ended") for g in gs),
                    240, "the room's game running on all")
    assert all(online_set.gstatus(g.c)["phase"] == "running" for g in gs)

    def off(g: Game, port: int) -> None:
        with contextlib.suppress(Exception):
            F.fight([F.Seat(g.c, port, 0, g.name)], 60 * 60, mode="selfdestruct", seed=f"r{port}",
                    stop=lambda: online_set.gstatus(g.c)["phase"] != "running")
    th = [threading.Thread(target=off, args=(g, ports[k])) for k, g in enumerate(gs) if k > 0]
    for t in th:
        t.start()
    for t in th:
        t.join(300)
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] != "running" for g in gs), 240, "the game to end")
    _wait(lambda: all(g.scene() == CSS for g in gs), 180, "all back on the room's CSS")
    online_set.wait(lambda: not any(g.c.call("replay_recording")["recording"] for g in gs), 60,
                    "the recordings to end")
    files = [_recording(g) for g in gs]
    assert len({f.uid for f in files}) == 1
    for f in files:
        assert f.trailer and f.endg["endMethod"] == "game", (f.truncated, f.endg)
        assert f.ports == 0x7 and f.info["mode"] == "room" and len(f.info["players"]) == 3
    out = ARTIFACTS / test
    out.mkdir(parents=True, exist_ok=True)
    shutil.copy2(files[1].path, out / files[1].path.name)

    v = _viewer(dolphin, backend, gpu_backend, test)
    st = _play(v, files[1].path)
    assert st["phase"] != "error", st
    assert st["desync_frame"] == -1, st
    assert st["frames_checked"] >= files[1].endg["finalFrame"] - files[1].first_frame, st


def _recorded_direct_game(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                          gpu_backend: str, test: str, names: tuple[str, str],
                          env: dict[str, str] | None = None) -> tuple[R.Replay, Path]:
    """A Direct game on the server's rules, played to its end; A's file, copied to the test's
    artifacts, and that folder. `env`: both players' Dolphins' extra environment."""
    a, b, _, _ = _connected_direct(backend, dolphin, gpu_backend, f"replay-{test}", names,
                                   test_rules=False, env=(env, env))
    online_set.play_set([a, b], games=1, mode="direct", panels={g.name: g.panel for g in (a, b)})
    online_set.wait(lambda: not any(g.c.call("replay_recording")["recording"] for g in (a, b)), 60,
                    "both recordings to end")
    fa = _recording(a)
    assert fa.trailer and fa.endg["endMethod"] == "game", (fa.truncated, fa.endg)
    out = ARTIFACTS / test
    out.mkdir(parents=True, exist_ok=True)
    shutil.copy2(fa.path, out / fa.path.name)
    for g in (a, b):
        g.c.mm_cancel()
    return fa, out


def _comm_viewer(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str,
                 fa: R.Replay, out: Path, gcpad_ini: dict[str, dict[str, Any]] | None = None,
                 core_ini: dict[str, Any] | None = None, before_launch: Callable[[Path], Any] | None = None,
                 live: bool = False) -> tuple[Game, DolphinInstance, Callable[[], dict[str, Any]]]:
    """The launcher's playback Dolphin: started with `-i <comm.json>` (written before it starts,
    as PlaybackDolphinInstance does), no account, nothing driving it. Returns it, its instance
    and a reader of the status file next to the comm file. `live`: the file is a watched game's,
    all of which has come (docs/design/spectating.md §6.2)."""
    comm = out / "playback-comms.json"
    status = Path(str(comm) + ".status.json")
    status.unlink(missing_ok=True)
    what = ({"mode": "mirror", "queue": [{"path": str(fa.path), "cut": False}], "streamOver": True, "closeOnEnd": False}
            if live else {"mode": "normal", "replay": str(fa.path)})
    comm.write_text(json.dumps({**what, "commandId": "c1"}))
    cfg = InstanceConfig(cpu_thread=True, video_backend=gpu_backend, extra_args=("-i", str(comm)),
                         dolphin_ini={"Online": {"UseDevServer": True, "MatchmakingPort": backend.mm_port,
                                                 "DevAccountsUrl": backend.accounts_url},
                                      "Core": core_ini or {}},
                         gcpad_ini=gcpad_ini or {})
    inst = dolphin("viewer", config=cfg, client_timeout=60.0)
    d = inst.create()
    patch_sd.patch_image(d / "Wii" / "sd.raw", [(PLUGIN.read_bytes(), patch_sd.plugin_sd_path(PLUGIN))])
    if before_launch:
        before_launch(d)
    inst.launch()
    inst.connect()
    v = Game(inst, types.SimpleNamespace(display_name="viewer"), out / "viewer")  # no account

    def file_status() -> dict[str, Any]:
        try:
            return json.loads(status.read_text())
        except (OSError, ValueError):
            return {}
    return v, inst, file_status


def _comm_replay_plays(v: Game, fa: R.Replay, file_status: Callable[[], dict[str, Any]]) -> None:
    """The comm file's replay starts by itself and plays to its end, no checksum differing."""
    seen: set[str] = set()

    def started() -> dict[str, Any] | None:
        fs = file_status()
        seen.add(fs.get("state", ""))
        assert fs.get("state") != "error", fs
        st = v.c.call("replay_status")
        return st if st["started"] else None
    _wait(started, 300, "the replay's match to start by itself")
    assert "loading" in seen or "waiting" in seen, seen
    v.shot("started")
    st = _wait(lambda: (lambda s: s if s["at_end"] or s["finished"] else None)(_status(v)), 900,
               "the replay's last frame")
    v.shot("end")
    assert st["phase"] != "error", st
    assert st["desync_frame"] == -1, st
    assert st["frames_checked"] >= fa.endg["finalFrame"] - fa.first_frame, st
    fs = file_status()
    assert fs.get("commandId") == "c1" and fs.get("state") in ("playing", "ended"), fs


@pytest.mark.slow
def test_launcher_comm_file_plays_from_a_fresh_boot(backend: OnlineBackend,
                                                   dolphin: Callable[..., DolphinInstance],
                                                   gpu_backend: str) -> None:
    """The launcher's way (docs/design/replays.md §6.2): a Direct game on the server's rules,
    then a Dolphin started with `-i <comm.json>` (written before it starts, as
    PlaybackDolphinInstance does) and no account. Nothing drives it: the game boots to the ONLINE
    page by itself, Dolphin arms the replay once the plugin runs (not at the boot DOL, whose game
    ID is not the disc's), the plugin opens the CSS and starts the match, and the replay plays to
    its end with no checksum differing. The status file next to the comm file says so."""
    fa, out = _recorded_direct_game(backend, dolphin, gpu_backend, "comm", ("lena", "otto"))
    v, _, file_status = _comm_viewer(backend, dolphin, gpu_backend, fa, out)
    _comm_replay_plays(v, fa, file_status)


@pytest.mark.slow
def test_a_replay_keeps_what_the_last_match_left_for_the_items(backend: OnlineBackend,
                                                               dolphin: Callable[..., DolphinInstance],
                                                               gpu_backend: str) -> None:
    """Bug report #1211: a match after one with the Dragoon does not get it, and Brawl's note of
    that (gmGlobalModeMelee +0x62, 0x40) was in no replay: the playback's match got one, and was
    another match from the first item on. The host's game says so here
    (PPR_GPRB_TEST_ITEM_MARKS): the joiner takes it, both files have it, and the playback's match
    starts with it, on vBrawl its item manager without the Dragoon (Project+ always gives it)."""
    env = {"PPR_GPRB_TEST_ITEM_MARKS": "0x40"}  # only the host's game takes it
    a, b, _, _ = _connected_direct(backend, dolphin, gpu_backend, "replay-item-marks", ("ines", "milo"),
                                   test_rules=False, env=(env, env))
    online_set.play_set([a, b], games=1, mode="direct", panels={g.name: g.panel for g in (a, b)})
    online_set.wait(lambda: not any(g.c.call("replay_recording")["recording"] for g in (a, b)), 60,
                    "both recordings to end")
    fa, fb = _recording(a), _recording(b)
    assert {fa.info["recorder"]["role"], fb.info["recorder"]["role"]} == {"host", "joiner"}
    assert fa.setup["item_marks"] == fb.setup["item_marks"] == 0x40, (fa.setup, fb.setup)
    out = ARTIFACTS / "item-marks"
    out.mkdir(parents=True, exist_ok=True)
    for g in (a, b):
        g.c.mm_cancel()
    v, _, file_status = _comm_viewer(backend, dolphin, gpu_backend, fa, out)
    _wait(lambda: v.c.call("replay_status")["started"], 300, "the replay's match to start by itself")
    mode = _mem_u32(v, _mem_u32(v, 0x805A00E0) + 8)
    assert _mem_u32(v, mode + 0x60) >> 8 & 0xC0 == 0x40
    if _mem_u32(v, 0x809AE498) == 0x38800000:  # the game reads the note (li r4, 0)
        assert _mem_u32(v, _mem_u32(v, 0x80B8B7F4) + 0x1494) == 0  # itManager: no Dragoon due
    _wait(lambda: _status(v)["at_end"], 900, "the replay's last frame")
    assert _status(v)["desync_frame"] == -1, _status(v)
    assert file_status().get("state") in ("playing", "ended"), file_status()


@pytest.mark.slow
def test_launcher_comm_file_ignores_the_players_controller(backend: OnlineBackend,
                                                          dolphin: Callable[..., DolphinInstance],
                                                          gpu_backend: str) -> None:
    """Bug report #59 (BEAN#66, launcher 0.1.87: "spectating ... sends me to training mode CSS"):
    the player's playback controller had `Triggers/Threshold = 0.`, which holds L and R on every
    frame, and P+'s boot (Boot Directly to CSS) took them for "boot to Training": the viewer sat on
    the Training CSS and never asked for the replay. The playback Dolphin's GameCube controllers
    now read neutral (only the replay plays it), so the same setting on port 1 boots through the
    title and menus as usual and the replay plays to its end. (Always Connected: the harness's pads
    have no device, so without it the pad reads unplugged and its triggers are never read; no
    pad_set, whose override would replace the setting's L and R.) Since bug #441 a threshold of 0
    no longer holds them (MixedTriggers.cpp), so port 1 binds L and R to the literal 1 instead."""
    fa, out = _recorded_direct_game(backend, dolphin, gpu_backend, "comm-pad", ("rhea", "theo"))
    v, inst, file_status = _comm_viewer(backend, dolphin, gpu_backend, fa, out,
                                        gcpad_ini={"GCPad1": {"Triggers/L": "1", "Triggers/R": "1",
                                                              "Options/Always Connected": True}})
    _comm_replay_plays(v, fa, file_status)
    log = inst.log.read()
    assert "sqBoot -> sqTraining" not in log, "the viewer booted to Training"
    assert "sqBoot -> sqPrizeCheck" in log, "the viewer's boot was not seen"
    # Nor does it open the GameCube adapter, which one program at a time can have: a game started while a replay, a
    # render or a stage's live preview ran had no controller (bug report #1174).
    assert "GC adapter: left to other programs" in log, "the viewer would open the GameCube adapter"


@pytest.mark.slow
def test_launcher_comm_file_plays_highlights(backend: OnlineBackend,
                                             dolphin: Callable[..., DolphinInstance],
                                             gpu_backend: str) -> None:
    """The stats page's highlights (docs/design/replays.md §6.2, ReplayPlayback.h `highlights`):
    the launcher's playback Dolphin gets a queue of clips of one replay, each from its startFrame to
    its endFrame. The first fast-forwards from the match's start (its progress in the status file:
    state `seeking`, `seekFrom`, the frame), plays the clip and pauses at its end; the next one of
    the same replay goes on in the same match: back (a keyframe put back) or forward (a
    fast-forward). A new request for the replay already playing does too. The last clip past the
    replay's end holds at its last frame. No checksum differs."""
    fa, out = _recorded_direct_game(backend, dolphin, gpu_backend, "highlights", ("hana", "ivan"))
    last = fa.last_frame
    assert last > 1200, last
    mid, early, late = last // 2, last // 5, (last * 4) // 5
    clips = [(mid, mid + 120), (early, early + 90), (late, late + 60)]
    v, inst, file_status = _comm_viewer(backend, dolphin, gpu_backend, fa, out)
    comm = out / "playback-comms.json"

    def request(command: str, cs: list[tuple[int, int]]) -> None:
        comm.write_text(json.dumps({"mode": "highlights", "commandId": command, "queue": [
            {"path": str(fa.path), "startFrame": a, "endFrame": b} for a, b in cs]}))

    request("h1", clips)
    states: list[tuple[int, str]] = []
    seek_progress: list[tuple[int, int, int]] = []
    shot_seeking = False
    serial = None

    def follow(index: int, state: str, timeout: float, command: str = "h1") -> dict[str, Any]:
        """Polls until the status file has request `command`'s `index` in `state`; records what it saw."""
        nonlocal shot_seeking, serial
        end = time.time() + timeout
        while time.time() < end:
            fs = file_status()
            assert fs.get("state") != "error", fs
            if fs.get("commandId", "").startswith("h"):
                key = (fs.get("index", -1), fs.get("state", ""))
                if not states or states[-1] != key:
                    states.append(key)
                if fs.get("state") == "seeking" and fs.get("seekFrom", -1) >= 0:
                    seek_progress.append((fs["index"], fs["seekFrom"], fs.get("frame", -1)))
                    if not shot_seeking and fs.get("frame", 0) > fs["seekFrom"] + 300:
                        v.shot("seeking")
                        shot_seeking = True
                if fs.get("commandId") == command and fs.get("index") == index and fs.get("state") == state:
                    st = _status(v)
                    if serial is None:
                        serial = st["serial"]
                    assert st["serial"] == serial, ("a new match was armed", st)
                    return fs
            time.sleep(0.05)
        raise AssertionError(f"no {state} for clip {index}: {states[-8:]}")

    follow(0, "playing", 600)
    st = _wait(lambda: (lambda s: s if s["clip_done"] or s["clip_start"] != clips[0][0] else None)(_status(v)),
               60, "the first clip to end")
    v.shot("clip1-end")
    # The first one fast-forwarded from the match's first frames to its start.
    assert any(i == 0 and f > a for i, a, f in seek_progress), seek_progress[:5]
    t0 = time.time()
    follow(1, "playing", 120)
    back = time.time() - t0
    follow(2, "playing", 300)
    fs = follow(2, "ended", 60)
    st = _status(v)
    assert st["paused"] and st["clip_done"] and st["shown"] == clips[2][1], st
    assert fs["clipStart"] == clips[2][0] and fs["clipEnd"] == clips[2][1], fs
    v.shot("clip3-end")
    # The seek bar's marks (a star and a line for each clip of this replay, in the queue's order):
    # after a seek away from the highlights (the replay just plays), a click on the second one
    # plays it again in the same match, and the queue goes on from there to its end.
    assert st["highlight_picks"] == 0, st
    v.c.call("replay_control", action="seek", arg=early - 300)
    v.c.call("replay_control", action="play")
    _wait(lambda: (lambda s: s if not s["seeking"] and s["shown"] > early - 300 else None)(_status(v)),
          60, "the replay to play on from the seek")
    st = v.c.call("replay_control", action="highlight", arg=1)
    assert st["highlight_picks"] == 1 and st["highlight_pick"] == 1, st
    assert st["clip_start"] == clips[1][0] and st["clip_end"] == clips[1][1], st
    follow(1, "playing", 120)
    follow(2, "ended", 300)
    st = _status(v)
    assert st["paused"] and st["clip_done"] and st["shown"] == clips[2][1], st
    # (No such mark: nothing happens.)
    st = v.c.call("replay_control", action="highlight", arg=3)
    assert st["highlight_picks"] == 1 and st["paused"], st
    # A new request for the replay already playing: the same match seeks back, plays, pauses.
    request("h2", [(early + 30, early + 60)])
    follow(0, "ended", 60, "h2")
    st = _status(v)
    assert st["shown"] == early + 60 and st["paused"], st
    # A clip past the replay's last frame holds at it.
    request("h3", [(last - 90, last + 600)])
    follow(0, "ended", 120, "h3")
    st = _status(v)
    assert st["at_end"] and st["shown"] == last, st
    assert st["desync_frame"] == -1, st
    log = inst.log.read()
    assert log.count("replay: 1 of ") == 1, "one match armed for all of them"
    print(f"states {states}; back to clip 2 in {back:.2f} s")


@pytest.mark.slow
def test_launcher_comm_file_clip_mode_over_a_highlight(backend: OnlineBackend,
                                                       dolphin: Callable[..., DolphinInstance],
                                                       gpu_backend: str) -> None:
    """Clip mode while a highlight plays (GitHub #41: "the recording will stop mid way at the point
    where the automatic highlight would stop"): only the clip's end pauses; the highlight's end is
    passed without a pause and the launcher's queue stays on it. Clip mode ended before the
    highlight's end, that end pauses again and the queue goes on to the next one."""
    fa, out = _recorded_direct_game(backend, dolphin, gpu_backend, "clip-over-hl", ("olga", "piet"))
    first, last = fa.first_frame, fa.last_frame
    assert last - first > 1500, (first, last)
    v, inst, file_status = _comm_viewer(backend, dolphin, gpu_backend, fa, out)
    comm = out / "playback-comms.json"
    h0 = (first + 600, first + 1000)
    h1 = (first + 1400, first + 1460)
    comm.write_text(json.dumps({"mode": "highlights", "commandId": "h1", "queue": [
        {"path": str(fa.path), "startFrame": a, "endFrame": b} for a, b in (h0, h1)]}))
    _wait(lambda: (lambda fs: fs if fs.get("commandId") == "h1" and fs.get("index") == 0 and
                   fs.get("state") == "playing" else None)(file_status()), 600, "the first highlight to play")

    def wait_paused_at(frame: int, what: str) -> dict[str, Any]:
        return _wait(lambda: (lambda s: s if s["paused"] and not s["seeking"] and s["shown"] == frame else None)(
            _status(v)), 120, what)

    # Clip mode as the overlay's Clip sets it: paused at the clip's start, its end past the
    # highlight's.
    stop = h0[1] + 180
    v.c.call("replay_control", action="pause")
    v.c.call("replay_control", action="stop", arg=stop)
    v.c.call("replay_control", action="seek", arg=h0[0] - 60)
    wait_paused_at(h0[0] - 60, "the clip's start")
    v.c.call("replay_control", action="play")
    st = wait_paused_at(stop, "the clip's end, past the highlight's")
    assert not st["clip_done"] and not st["clip_armed"], st
    fs = file_status()
    assert fs.get("index") == 0 and fs.get("state") == "playing", fs
    v.shot("clip-end")
    # Clip mode ended before the highlight's end: that end pauses, and the queue goes on.
    v.c.call("replay_control", action="seek", arg=h0[0])
    wait_paused_at(h0[0], "back at the highlight's start")
    v.c.call("replay_control", action="stop", arg=-1)
    v.c.call("replay_control", action="play")
    _wait(lambda: (lambda fs: fs if fs.get("index") == 1 and fs.get("state") in ("playing", "ended") else None)(
        file_status()), 120, "the next highlight")
    fs = _wait(lambda: (lambda fs: fs if fs.get("index") == 1 and fs.get("state") == "ended" else None)(
        file_status()), 120, "the next highlight's end")
    st = _status(v)
    assert st["paused"] and st["clip_done"] and st["shown"] == h1[1], st
    assert st["desync_frame"] == -1, st


@pytest.mark.slow
def test_launcher_comm_file_saves_manual_clips(backend: OnlineBackend,
                                              dolphin: Callable[..., DolphinInstance],
                                              gpu_backend: str) -> None:
    """Manual clips (docs/design/highlights.md section 9, ReplayPlayback.h): the seek bar's Clip,
    then "Save as highlight", in the launcher's playback Dolphin. Once the comm file's replay is
    armed a clip can be saved (the overlay shows Clip); each one saved is listed in the status file's
    `savedClips` with the replay's path and its frames, the same frames saved again are one, and an
    empty clip is refused; each is a star on the seek bar at once.

    End lines (2026-10-24): clip mode's end pauses playing there, and Play then goes past it; a
    highlight's end pauses again after a seek back within the highlight, never after a seek past
    it, nor (2026-12-18) after a seek to before its start.

    The launcher's list (section 3): a highlights request with `marks` and `nav` marks the list's
    stars with their places (a saved clip among them is the list's), shows "2/5" and both replay
    buttons; a star played here and a button that needs the launcher are in the status file
    (`highlightPick`, `navRequest`); the same request written again with another count and stars
    changes them without starting the clip again, and a new request starts both counts again.
    The Replays tab's list (a `queue` request with "nav" "clips": false) shows its count and the
    replay buttons only, asked of the launcher the same way. The replay plays on to its end with no
    checksum differing.

    2026-11-20: a replay played gets its stars once the launcher has them (its
    highlights, hotkey and manual clips: `marks` with each one's `path`, the same request written
    again), only its own path's, a saved clip among them one star, and a star plays there and pauses
    at its end; clip mode's Render (w/ Music) / Render (No Music) saves the clip and asks the
    launcher to render it (`renderRequests`); the launcher's <comm>.overlay.json (its colour, the
    renders' progress) is read as it changes; and Auto play at a spectated stream's end (a `mirror`
    request of the finished game) counts down, held while in clip mode, then says `next`, and its X
    keeps the game ("ended", no countdown)."""
    fa, out = _recorded_direct_game(backend, dolphin, gpu_backend, "manual-clips", ("mona", "nils"))
    first, last = fa.first_frame, fa.last_frame
    assert last - first > 1500, (first, last)
    v, inst, file_status = _comm_viewer(backend, dolphin, gpu_backend, fa, out)
    a = (first + 300, first + 1500)
    b = (last - 600, last - 60)

    def save(clip: tuple[int, int]) -> dict[str, Any]:
        return v.c.call("replay_save_clip", start=clip[0], end=clip[1])

    # (One can be saved just after it was found not saveable yet: saved, and tried again.)
    early: list[bool] = []

    def saveable() -> dict[str, Any] | None:
        r = save(a)
        if r["can_save"]:
            return r
        early.append(r["saved"])
        return None
    r = _wait(saveable, 300, "a clip to be saveable")
    assert r["saved"], r
    v.shot("clip-saved")
    want_a = {"path": str(fa.path), "startFrame": a[0], "endFrame": a[1]}
    assert r["comm"]["savedClips"] == [want_a], r["comm"]
    assert save(a)["saved"], "the same frames again"
    r = save(b)
    assert r["saved"], r
    want_b = {"path": str(fa.path), "startFrame": b[0], "endFrame": b[1]}
    assert r["comm"]["savedClips"] == [want_a, want_b], r["comm"]
    r = save((b[1], b[1]))
    assert not r["saved"] and len(r["comm"]["savedClips"]) == 2, r
    # The launcher reads them from the status file.
    _wait(lambda: file_status().get("savedClips") == [want_a, want_b] or None, 10, "the status file's clips")
    # Each a star (the overlay's view: once the match runs).
    want_marks = [(*a, True), (*b, True)]
    st = _wait(lambda: (lambda s: s if [(m["start"], m["end"], m["saved"]) for m in s["marks"]] == want_marks
                        else None)(_status(v)), 300, "the saved clips' stars")
    assert not st["nav"]["shown"], st["nav"]

    def wait_paused_at(frame: int, what: str) -> dict[str, Any]:
        return _wait(lambda: (lambda s: s if s["paused"] and not s["seeking"] and s["shown"] == frame else None)(
            _status(v)), 120, what)

    def wait_past(frame: int, what: str) -> dict[str, Any]:
        st = _wait(lambda: (lambda s: s if not s["seeking"] and s["shown"] > frame else None)(_status(v)), 120, what)
        assert not st["paused"], st
        return st

    # Clip mode's end: paused there; Play goes past it.
    stop = a[0] + 120
    v.c.call("replay_control", action="seek", arg=a[0])
    v.c.call("replay_control", action="stop", arg=stop)
    v.c.call("replay_control", action="play")
    wait_paused_at(stop, "clip mode's end")
    v.c.call("replay_control", action="play")
    wait_past(stop + 60, "playing on past clip mode's end")
    v.c.call("replay_control", action="stop", arg=-1)
    # A star: its highlight plays and pauses at its end; again after a seek back within it; not
    # after a seek to before its start, nor after a seek past it.
    v.c.call("replay_control", action="highlight", arg=0)
    st = wait_paused_at(a[1], "the star's end")
    assert st["clip_done"] and not st["clip_armed"], st
    v.c.call("replay_control", action="seek", arg=a[1] - 120)
    v.c.call("replay_control", action="play")
    wait_paused_at(a[1], "the star's end, after a seek back within it")
    v.c.call("replay_control", action="seek", arg=a[0] - 60)
    v.c.call("replay_control", action="play")
    wait_past(a[1] + 60, "playing on through the star's end after a seek to before it")
    v.c.call("replay_control", action="pause")
    v.c.call("replay_control", action="seek", arg=a[1] + 120)
    v.c.call("replay_control", action="play")
    wait_past(a[1] + 240, "playing on after a seek past the star's end")

    # The launcher's list: one highlight a request, its stars and count.
    comm = out / "playback-comms.json"
    # (Within the game: the bots can end one before frame 2300.)
    c = (min(first + 2000, last - 500), min(first + 2300, last - 200))
    serial = _status(v)["serial"]

    def request(command: str, marks: list[tuple[int, int, int]], position: int, total: int) -> None:
        comm.write_text(json.dumps({
            "mode": "highlights", "commandId": command,
            "queue": [{"path": str(fa.path), "startFrame": c[0], "endFrame": c[1]}],
            "marks": [{"startFrame": s0, "endFrame": e0, "position": p} for s0, e0, p in marks],
            "nav": {"position": position, "total": total, "hasPrevReplay": True, "hasNextReplay": True}}))

    request("L1", [(*c, 2), (*a, 3)], 2, 5)
    _wait(lambda: (lambda fs: fs if fs.get("commandId") == "L1" and fs.get("state") == "playing" else None)(
        file_status()), 120, "the list's highlight to play")
    st = _status(v)
    assert st["serial"] == serial, "the same match"
    assert [(m["start"], m["position"], m["saved"]) for m in st["marks"]] == [
        (c[0], 2, False), (a[0], 3, False), (b[0], 0, True)], st["marks"]
    assert st["nav"] == {"shown": True, "position": 2, "total": 5, "prev_replay": True, "next_replay": True,
                         "clips": True}, st["nav"]
    fs = file_status()
    assert "navRequest" not in fs and "highlightPick" not in fs, fs
    # A star of the list, played here: the launcher is told which.
    v.c.call("replay_control", action="highlight", arg=1)
    fs = _wait(lambda: (lambda fs: fs if "highlightPick" in fs else None)(file_status()), 10, "the pick")
    assert fs["highlightPick"] == {"seq": 1, "startFrame": a[0], "endFrame": a[1]}, fs
    _wait(lambda: file_status().get("clipStart") == a[0] or None, 10, "the status' clip to follow the pick")
    # A button that needs another replay: asked of the launcher.
    v.c.call("replay_nav", action="nextReplay")
    fs = _wait(lambda: (lambda fs: fs if "navRequest" in fs else None)(file_status()), 10, "the list button")
    assert fs["navRequest"]["seq"] == 1 and fs["navRequest"]["action"] == "nextReplay", fs
    # The same request again, the list changed: the count and stars follow, the clip goes on.
    shown = _status(v)["shown"]
    request("L1", [(*a, 4)], 4, 7)
    st = _wait(lambda: (lambda s: s if s["nav"]["total"] == 7 else None)(_status(v)), 10, "the list's update")
    assert [(m["start"], m["position"]) for m in st["marks"]] == [(a[0], 4), (b[0], 0)], st["marks"]
    assert st["shown"] >= shown and st["serial"] == serial and st["clip_start"] == a[0], st
    fs = file_status()
    assert fs["highlightPick"]["seq"] == 1 and fs["navRequest"]["seq"] == 1, fs
    # A new request: both counts start again.
    request("L2", [(*c, 1)], 1, 1)
    _wait(lambda: (lambda fs: fs if fs.get("commandId") == "L2" and "navRequest" not in fs and
                   "highlightPick" not in fs else None)(file_status()), 30, "a new request's counts")
    # The Replays tab's list: the replay with "12/340  << >>" (no clip buttons).
    comm.write_text(json.dumps({"mode": "queue", "commandId": "R1", "queue": [{"path": str(fa.path)}],
                                "nav": {"position": 12, "total": 340, "hasPrevReplay": True,
                                        "hasNextReplay": True, "clips": False}}))
    st = _wait(lambda: (lambda s: s if s["started"] and s["nav"]["shown"] and s["serial"] != serial else None)(
        _status(v)), 300, "the replay list's replay")
    serial = st["serial"]
    assert st["nav"] == {"shown": True, "position": 12, "total": 340, "prev_replay": True, "next_replay": True,
                         "clips": False}, st["nav"]
    assert "navRequest" not in v.c.call("replay_nav", action="nextClip"), "no clips in a replay list"
    v.c.call("replay_nav", action="prevReplay")
    fs = _wait(lambda: (lambda fs: fs if fs.get("commandId") == "R1" and "navRequest" in fs else None)(file_status()),
               10, "the replay list's button")
    assert fs["navRequest"]["seq"] == 1 and fs["navRequest"]["action"] == "prevReplay", fs
    # Its stars, once the launcher has them: the same request again with `marks`. Another replay's
    # aren't shown; one that is a clip saved here is one star.
    comm.write_text(json.dumps({
        "mode": "queue", "commandId": "R1", "queue": [{"path": str(fa.path)}],
        "nav": {"position": 12, "total": 340, "hasPrevReplay": True, "hasNextReplay": True, "clips": False},
        "marks": [{"path": str(fa.path), "startFrame": c[0], "endFrame": c[1], "position": 0},
                  {"path": str(fa.path), "startFrame": a[0], "endFrame": a[1], "position": 0},
                  {"path": str(out / "another.brep"), "startFrame": first + 10, "endFrame": first + 70,
                   "position": 0}]}))
    want = [(c[0], False), (a[0], False), (b[0], True)]
    st = _wait(lambda: (lambda s: s if [(m["start"], m["saved"]) for m in s["marks"]] == want else None)(
        _status(v)), 30, "the replay's stars")
    assert st["serial"] == serial and st["nav"]["total"] == 340, st
    # A star plays its clip in this match and pauses at its end.
    v.c.call("replay_control", action="highlight", arg=0)
    st = wait_paused_at(c[1], "the replay's star's end")
    assert st["serial"] == serial, st
    # A seek back runs its frames unseen: meanwhile the last frame is shown again with the overlay
    # (2026-11-20: the seek bar froze until the seek was done).
    redraws = st["seek_redraws"]
    v.c.call("replay_control", action="seek", arg=first + 200)
    wait_paused_at(first + 200, "the seek back")
    # (Counted by Dolphin's presenter, PresentStats.cpp: EmissaryRecomp has its own.)
    if not isinstance(inst, RecompInstance):
        assert _status(v)["seek_redraws"] > redraws, "no redraw while the seek ran"
    v.c.call("replay_control", action="highlight", arg=0)
    wait_paused_at(c[1], "the replay's star's end again")
    # Clip mode's Render: saved as a clip and asked of the launcher, with or without music.
    r = v.c.call("replay_save_clip", start=c[0], end=c[1], render="music")
    assert r["saved"], r
    r = v.c.call("replay_save_clip", start=a[0], end=a[1], render="nomusic")
    assert r["saved"], r
    want_c = {"path": str(fa.path), "startFrame": c[0], "endFrame": c[1]}
    assert r["comm"]["savedClips"] == [want_a, want_b, want_c], r["comm"]
    want_renders = [{**want_c, "seq": 1, "music": True, "clip": True},
                    {**want_a, "seq": 2, "music": False, "clip": True}]
    assert r["comm"]["renderRequests"] == want_renders, r["comm"]
    # A star's highlight playing has Render too (2026-11-20), not saved again as a clip.
    r = v.c.call("replay_save_clip", start=c[0], end=c[1], render="music", star=True)
    assert r["saved"], r
    assert r["comm"]["savedClips"] == [want_a, want_b, want_c], r["comm"]
    want_renders.append({**want_c, "seq": 3, "music": True, "clip": False})
    assert r["comm"]["renderRequests"] == want_renders, r["comm"]
    _wait(lambda: file_status().get("renderRequests") == want_renders or None, 10, "the status file's renders")
    # The launcher's side of the overlay: its colour and the renders' progress, as the file changes.
    overlay = Path(str(comm) + ".overlay.json")
    overlay.write_text(json.dumps({"accent": "#3366CC", "toasts": [
        {"label": "Clip (0:05)", "text": "Rendering 42%", "progress": 0.42, "state": "rendering"}]}))
    st = _wait(lambda: (lambda s: s if s["overlay"]["accent"] else None)(_status(v)), 10, "the overlay file")
    assert st["overlay"]["accent"] == "#3366cc", st["overlay"]
    [t] = st["overlay"]["toasts"]
    assert (t["label"], t["text"], t["state"]) == ("Clip (0:05)", "Rendering 42%", "rendering"), t
    assert abs(t["progress"] - 0.42) < 1e-4, t
    # Play from here: the launcher says whether Training Mode plays the replay armed (`training`, by its build); a
    # click asks for its frame (from the first) and player.
    armed = file_status()["armedReplay"]
    assert armed["path"] == str(fa.path) and armed["gameBuild"].startswith("Project+"), armed
    for bad in ({"frame": -1, "port": 1}, {"frame": 5, "port": 0}, {"frame": 5, "port": 5}):
        assert not v.c.call("replay_training", **bad)["asked"], bad
    assert "trainingRequest" not in file_status()
    for seq, (frame, port) in enumerate(((900, 2), (30, 1)), 1):
        assert v.c.call("replay_training", frame=frame, port=port)["asked"]
        _wait(lambda: file_status().get("trainingRequest") ==
              {"seq": seq, "path": str(fa.path), "frame": frame, "port": port} or None, 10, "the status file's ask")
    overlay.write_text("{not json")
    _wait(lambda: not _status(v)["overlay"]["accent"] or None, 10, "a broken overlay file to be nothing")
    overlay.unlink()
    # On to the replay's end (past every end line).
    v.c.call("replay_control", action="seek", arg=last - 120)
    v.c.call("replay_control", action="play")
    st = _wait(lambda: (lambda s: s if s["at_end"] or s["finished"] else None)(_status(v)), 900,
               "the replay's last frame")
    assert st["phase"] != "error" and st["desync_frame"] == -1, st
    log = inst.log.read()
    assert log.count("replay: clip saved") == 5 + sum(early) and log.count("render 3 asked for") == 1

    # Auto play at a spectated stream's end (the finished game as a stream that is over).
    def mirror(command: str) -> None:
        comm.write_text(json.dumps({"mode": "mirror", "commandId": command, "queue": [{"path": str(fa.path)}],
                                    "streamOver": True, "closeOnEnd": False, "autoPlay": True}))

    def at_the_end(command: str, after: int) -> int:
        st = _wait(lambda: (lambda s: s if s["started"] and s["serial"] != after else None)(_status(v)), 300,
                   f"{command} to play")
        v.c.call("replay_control", action="seek", arg=last - 60)
        v.c.call("replay_control", action="play")
        _wait(lambda: _status(v)["at_end"] or None, 120, f"{command}'s end")
        return st["serial"]

    mirror("M1")
    serial = at_the_end("M1", serial)
    fs = _wait(lambda: (lambda fs: fs if "nextIn" in fs else None)(file_status()), 10, "the countdown")
    assert fs["state"] == "ended" and 0 < fs["nextIn"] <= 5, fs
    assert _status(v)["next"] == {"shown": True, "waiting": False}
    # Clip mode holds it; out of it, it counts again from 5 s.
    # (Not on EmissaryRecomp, whose overlay is drawn here and says its own clip mode each frame, off.)
    if not isinstance(inst, RecompInstance):
        v.c.call("replay_next", action="clip_mode")
        _wait(lambda: "nextIn" not in file_status() or None, 10, "clip mode to hold the countdown")
        time.sleep(6)
        fs = file_status()
        assert fs["state"] == "ended" and "nextIn" not in fs and not _status(v)["next"]["shown"], fs
        v.c.call("replay_next", action="clip_mode_off")
        fs = _wait(lambda: (lambda fs: fs if "nextIn" in fs else None)(file_status()), 10, "the countdown again")
        assert fs["nextIn"] > 3.5, fs
    _wait(lambda: file_status().get("state") == "next" or None, 15, "the countdown to run out")
    assert _status(v)["next"] == {"shown": True, "waiting": True}
    # The next game's splash, from then until it plays.
    _wait(lambda: file_status().get("splash") or None, 10, "the splash")
    # Its X: the game stays, for good.
    mirror("M2")
    at_the_end("M2", serial)
    _wait(lambda: "nextIn" in file_status() or None, 10, "M2's countdown")
    v.c.call("replay_next", action="cancel")
    time.sleep(7)
    fs = file_status()
    assert fs["commandId"] == "M2" and fs["state"] == "ended" and "nextIn" not in fs and not fs["splash"], fs
    assert not _status(v)["next"]["shown"]


class _ClipHold:
    """Clip mode at a spectated game's end (bug report #1288), on a viewer that follows `comm`: each
    case is a request of its own, so they can also run one by one."""

    def __init__(self, v: Game, file_status: Callable[[], dict[str, Any]], comm: Path, game: Path) -> None:
        self.v, self.file_status, self.comm, self.game = v, file_status, comm, game

    def request(self, command: str, games: int, over: bool = True, close: bool = False) -> None:
        tmp = self.comm.with_suffix(".tmp")
        tmp.write_text(json.dumps({"mode": "mirror", "commandId": command, "streamOver": over, "closeOnEnd": close,
                                   "queue": [{"path": str(self.game), "cut": False}] * games}))
        tmp.replace(self.comm)

    def control(self, action: str, **kw: Any) -> None:
        self.v.c.call("replay_control", action=action, **kw)

    def clip_at_the_end(self, command: str, games: int, **kw: Any) -> tuple[int, int]:
        """The request's first game, held at its end with clip mode on: its serial, its last frame."""
        before = _status(self.v).get("serial", 0) if self.file_status().get("commandId") != command else 0
        self.request(command, games, **kw)
        st = _wait(lambda: (lambda s: s if self.file_status().get("commandId") == command and s["started"] and
                            s["serial"] != before else None)(_status(self.v)), 300, f"{command} to play")
        last = st["last_frame"]
        self.v.c.call("replay_next", action="clip_mode")
        self.control("stop", arg=last, start=last - 120)
        self.control("seek", arg=last - 120)
        self.control("play")
        self.held(st["serial"], f"{command}'s end")
        return st["serial"], last

    def held(self, serial: int, what: str) -> None:
        """At its end, and still there two seconds later (the next game was armed within 0.3 s)."""
        _wait(lambda: (lambda s: s["at_end"] or s["serial"] != serial)(_status(self.v)) or None, 180, what)
        time.sleep(2)
        st = _status(self.v)
        assert st["serial"] == serial and st["at_end"] and st["paused"], (what, st)

    def leave_clip_mode(self) -> None:
        self.v.c.call("replay_next", action="clip_mode_off")
        self.control("stop", arg=-1)

    def countdown(self) -> None:
        fs = _wait(lambda: (lambda fs: fs if "nextIn" in fs else None)(self.file_status()), 10, "the countdown")
        assert fs["index"] == 0 and fs["state"] == "between" and 3 < fs["nextIn"] <= 5 and not fs["splash"], fs
        assert _status(self.v)["next"] == {"shown": True, "waiting": False}

    def next_game(self, serial: int, timeout: float) -> None:
        _wait(lambda: self.file_status().get("index") == 1 or None, timeout, "the next game")
        _wait(lambda: (lambda s: s["started"] and s["serial"] != serial)(_status(self.v)) or None, 120,
              "the next game to play")

    def counts_down(self) -> None:
        serial, last = self.clip_at_the_end("H1", 2)
        fs = self.file_status()
        assert fs["index"] == 0 and "nextIn" not in fs and not fs["splash"], fs
        # Play there plays the clip again; it does not go on to the next game.
        self.control("toggle")
        _wait(lambda: (lambda s: not s["at_end"] and s["shown"] < last - 30)(_status(self.v)) or None, 20,
              "the clip to play again")
        self.held(serial, "the clip's end again")
        # Out of clip mode: "Next game in 5 s.", then the next game.
        self.leave_clip_mode()
        self.countdown()
        assert _status(self.v)["serial"] == serial
        self.next_game(serial, 10)

    def stays(self) -> None:
        # The countdown's X: this game stays, sought and played to its end again too, until Play.
        serial, last = self.clip_at_the_end("H2", 2)
        self.leave_clip_mode()
        self.countdown()
        self.v.c.call("replay_next", action="cancel")
        time.sleep(6)
        fs = self.file_status()
        assert fs["index"] == 0 and "nextIn" not in fs and not fs["splash"], fs
        assert not _status(self.v)["next"]["shown"]
        self.control("seek", arg=last - 60)
        self.control("play")
        _wait(lambda: not _status(self.v)["at_end"] or None, 20, "the seek back")
        self.held(serial, "its end again")
        self.control("play")
        self.next_game(serial, 10)

    def comes_while_clipping(self) -> None:
        # The set's next game is queued while the clip is made; clip mode left before the end, the
        # game plays on to its end and the next one follows with no countdown.
        serial, last = self.clip_at_the_end("H3", 1, over=False)
        self.request("H3", 2)
        self.held(serial, "the next game queued")
        self.control("seek", arg=last - 120)
        _wait(lambda: not _status(self.v)["at_end"] or None, 20, "the seek back")
        self.leave_clip_mode()
        self.control("play")
        self.next_game(serial, 10)
        assert "nextIn" not in self.file_status()

    def does_not_close(self) -> None:
        # "Close Dolphin after a spectated game ends" waits for clip mode too.
        serial, _ = self.clip_at_the_end("H4", 1, close=True)
        time.sleep(5)
        fs = self.file_status()
        assert fs["state"] == "ended" and "closeIn" not in fs, fs
        self.leave_clip_mode()
        fs = _wait(lambda: (lambda fs: fs if "closeIn" in fs else None)(self.file_status()), 10, "the close's countdown")
        assert fs["closeIn"] > 3 and _status(self.v)["serial"] == serial, fs


@pytest.mark.slow
def test_clip_mode_holds_a_spectated_game(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                          gpu_backend: str) -> None:
    """Bug report #1288: a clip of a spectated game's last seconds, in a set whose next game was
    there: played to its end in clip mode, the viewer went on to the next game with the clip
    unsaved. Clip mode holds the game at its end; left there, the next game counts down first, with
    an X that stays."""
    fa, out = _recorded_direct_game(backend, dolphin, gpu_backend, "clip-hold", ("uma", "vito"))
    v, inst, file_status = _comm_viewer(backend, dolphin, gpu_backend, fa, out, live=True)
    if isinstance(inst, RecompInstance):
        pytest.skip("EmissaryRecomp's overlay is drawn here and says its own clip mode each frame, off")
    hold = _ClipHold(v, file_status, out / "playback-comms.json", Path(fa.path))
    hold.counts_down()
    hold.stays()
    hold.comes_while_clipping()
    hold.does_not_close()


@pytest.mark.slow
def test_launcher_comm_file_renders_highlights(backend: OnlineBackend,
                                              dolphin: Callable[..., DolphinInstance],
                                              gpu_backend: str) -> None:
    """Rendering highlights to video (docs/design/highlights.md §5, ReplayPlayback.h `render`): the
    render Dolphin gets clips of one replay and an output file; each clip is fast-forwarded to and
    played as for highlights, and its frames and samples, timed in emulated time, are written one
    clip after another to one MP4 (Rollback/ClipRecorder.h). The status counts the clips written
    and ends once the file is complete. A second request for the same replay goes on in the running
    match into a new file. With ffprobe on PATH, the file is H.264 1280x720 at 59.94 with AAC at
    48 kHz, as long as its clips; frames as many as the clips have; its picture and its sound both
    start at 0, and no clip begins with a black picture (bug report #1155: the fast-forward's last
    frames were not drawn)."""
    fa, out = _recorded_direct_game(backend, dolphin, gpu_backend, "render", ("rhea", "sven"))
    last = fa.last_frame
    assert last > 1200, last
    clips = [(last // 2, last // 2 + 180), (last // 5, last // 5 + 120)]
    v, inst, file_status = _comm_viewer(backend, dolphin, gpu_backend, fa, out)
    comm = out / "playback-comms.json"
    files = [out / "render-1.mp4", out / "render-2.mp4"]
    for f in files:
        f.unlink(missing_ok=True)

    def render(command: str, output: Path, cs: list[tuple[int, int]]) -> dict[str, Any]:
        comm.write_text(json.dumps({"mode": "render", "commandId": command, "output": str(output), "queue": [
            {"path": str(fa.path), "startFrame": a, "endFrame": b} for a, b in cs]}))

        def done() -> dict[str, Any] | None:
            fs = file_status()
            if fs.get("commandId") != command:
                return None
            assert fs.get("state") != "error", fs
            return fs if fs.get("state") == "ended" else None
        return _wait(done, 600, f"render {command} to finish")

    fs = render("r1", files[0], clips)
    assert fs["render"] and fs["rendered"] == len(clips), fs
    fs2 = render("r2", files[1], clips[:1])
    assert fs2["rendered"] == 1, fs2
    log = inst.log.read()
    assert log.count("replay: 1 of ") <= 2, "the second render went on in the running match"
    frames = [int(m) for m in re.findall(r"clip: written \((\d+) frames\)", log)]
    expected = sum(b - a + 1 for a, b in clips)
    assert frames and abs(frames[0] - expected) <= 2 * len(clips), (frames, expected)
    for f in files:
        assert f.stat().st_size > 100_000, f
    ffprobe = shutil.which("ffprobe")
    if not ffprobe:
        print("no ffprobe: file contents not checked")
        return
    probe = json.loads(subprocess.run(
        [ffprobe, "-v", "error", "-show_entries", "stream=codec_type,codec_name,width,height,r_frame_rate,"
         "sample_rate,nb_frames,duration,start_time", "-of", "json", str(files[0])],
        check=True, capture_output=True, text=True).stdout)
    streams = {st["codec_type"]: st for st in probe["streams"]}
    video, audio = streams["video"], streams["audio"]
    assert (video["codec_name"], video["width"], video["height"]) == ("h264", 1280, 720), video
    assert audio["codec_name"] == "aac" and int(audio["sample_rate"]) == 48000, audio
    seconds = expected * 1001 / 60000
    assert abs(float(video["duration"]) - seconds) < 0.25, (video, seconds)
    assert abs(float(audio["duration"]) - float(video["duration"])) < 0.1, (audio, video)
    assert abs(int(video["nb_frames"]) - frames[0]) <= 2, (video, frames)
    assert abs(float(video["start_time"])) < 0.002 and abs(float(audio["start_time"])) < 0.002, (video, audio)
    if ffmpeg := shutil.which("ffmpeg"):
        gray = subprocess.run([ffmpeg, "-v", "error", "-i", str(files[0]), "-map", "0:v", "-fps_mode", "passthrough",
                               "-vf", "scale=16:9,format=gray", "-f", "rawvideo", "-"],
                              check=True, capture_output=True).stdout
        light = [sum(gray[n:n + 144]) / 144 for n in range(0, len(gray), 144)]
        cut = clips[0][1] - clips[0][0] + 1  # the second clip's first picture
        for n in (0, cut):
            assert light[n] > light[n + 2] / 2, (n, light[n:n + 4])
    print(f"rendered {frames} frames, {video['duration']} s")


@pytest.mark.slow
def test_launcher_comm_file_renders_whole_match(backend: OnlineBackend,
                                               dolphin: Callable[..., DolphinInstance],
                                               gpu_backend: str) -> None:
    """The replays list's Render to video: the whole match as one clip, from ENDG's firstFrame to
    its lastFrame (the launcher's match_frames.ts), which are the frames recorded. The render runs
    from the first frame (no fast-forward) to the last and ends (not "the replay ended before its
    clip"), every frame in the file."""
    fa, out = _recorded_direct_game(backend, dolphin, gpu_backend, "render-match", ("tess", "ugo"))
    assert fa.endg is not None
    first, last = int(fa.endg["firstFrame"]), int(fa.endg["lastFrame"])
    assert (first, last) == (fa.first_frame, fa.last_frame), (fa.endg, fa.first_frame, fa.last_frame)
    v, inst, file_status = _comm_viewer(backend, dolphin, gpu_backend, fa, out)
    comm = out / "playback-comms.json"
    video = out / "match.mp4"
    video.unlink(missing_ok=True)
    started = time.monotonic()
    comm.write_text(json.dumps({"mode": "render", "commandId": "m1", "output": str(video), "queue": [
        {"path": str(fa.path), "startFrame": first, "endFrame": last}]}))

    def done() -> dict[str, Any] | None:
        fs = file_status()
        if fs.get("commandId") != "m1":
            return None
        assert fs.get("state") != "error", fs
        return fs if fs.get("state") == "ended" else None
    fs = _wait(done, 900, "the match's render to finish")
    took = time.monotonic() - started
    assert fs["render"] and fs["rendered"] == 1, fs
    frames = [int(m) for m in re.findall(r"clip: written \((\d+) frames\)", inst.log.read())]
    expected = last - first + 1
    assert frames and abs(frames[0] - expected) <= 2, (frames, expected)
    assert video.stat().st_size > 1_000_000, video
    ffprobe = shutil.which("ffprobe")
    if ffprobe:
        probe = json.loads(subprocess.run(
            [ffprobe, "-v", "error", "-show_entries", "stream=codec_type,nb_frames,duration", "-of", "json",
             str(video)], check=True, capture_output=True, text=True).stdout)
        streams = {st["codec_type"]: st for st in probe["streams"]}
        seconds = expected * 1001 / 60000
        assert abs(float(streams["video"]["duration"]) - seconds) < 0.25, (streams, seconds)
        assert abs(float(streams["audio"]["duration"]) - seconds) < 0.25, (streams, seconds)
    print(f"rendered {frames} of frames {first}-{last} in {took:.1f} s")


@pytest.mark.slow
def test_recording_keeps_its_frames_when_the_game_stops_running(backend: OnlineBackend,
                                                                dolphin: Callable[..., DolphinInstance],
                                                                gpu_backend: str) -> None:
    """Bug report #190 (BAAD#643 and NIJA#200, launcher 0.1.115): P+ crashed on both machines in
    the middle of a game. The recorders write whole chunks of 60 frames, and the rest only when the
    session ends at the game's loop top, which a crashed game never reaches again: both files
    stopped at the last whole chunk, 20 frames before the crash, with no end. Here a game is
    paused mid-game (its loop top is never reached again either) and its Dolphin closed: the file
    has every frame that ran and an end, "stopped"."""
    a, b, _, _ = _connected_direct(backend, dolphin, gpu_backend, "replay-crash", ("nora", "omar"),
                                   test_rules=False)
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)), 240,
                    "the match to run on both")
    path = Path(a.c.call("replay_recording")["path"])
    # Past two whole chunks and well into the third.
    online_set.wait(lambda: (lambda f: f >= 140 and 20 <= f % 60 <= 45)(online_set.gstatus(a.c)["current_frame"]),
                    60, "a frame in the middle of a chunk")
    a.c.pause()
    ran = online_set.gstatus(a.c)["current_frame"]
    assert ran % 60 >= 20, ran
    a.inst.stop()
    fa = R.read(path)
    assert fa.trailer and fa.endg, (fa.truncated, fa.endg)
    assert fa.endg["endMethod"] == "stopped", fa.endg
    assert fa.last_frame >= ran - 1 and fa.endg["lastFrame"] == fa.last_frame, (ran, fa.last_frame, fa.endg)
    assert fa.endg["finalFrame"] <= fa.last_frame
    print(f"paused at session frame {ran}; the file has frames {fa.first_frame}-{fa.last_frame}, "
          f"final {fa.endg['finalFrame']}")


@pytest.mark.slow
def test_recording_keeps_the_buttons_pressed_on_game_set(backend: OnlineBackend,
                                                         dolphin: Callable[..., DolphinInstance],
                                                         gpu_backend: str) -> None:
    """2026-11-14: the Manual Clip Hotkey did nothing once the game had ended, as inputs were no
    longer recorded. The session (and its replay) ends 20 frames after game set, while the game
    still shows GAME! before going back to the CSS; a press there is in no recorded frame. Now the
    recorder keeps the recording player's buttons through that until the game leaves the match and
    puts them in the file (an AFTR chunk before ENDG), and the launcher makes a press there a clip
    of the match's end (lrz_clips.ts). Here player A holds L+R+Z from the session's end until the
    CSS: A's file has the press after its last frame and still ends ENDG-then-trailer. A's Dolphin
    has the hotkey (ClipHotkey, as the launcher writes it): the press there says "Clip Saved" once
    (2026-12-04)."""
    a, b, _, _ = _connected_direct(backend, dolphin, gpu_backend, "replay-after", ("rita", "seth"),
                                   stocks=1, dolphin_ini=({"Online": {"ClipHotkey": 0x70}}, None))
    held: dict[str, Any] = {}

    def press_on_game_set() -> None:
        online_set.wait(lambda: online_set.gstatus(a.c)["phase"] == "running", 300, "the match to run")
        online_set.wait(lambda: online_set.gstatus(a.c)["phase"] != "running", 900, "the session's end",
                        every=0.05)
        held["scene"] = a.scene()
        until = time.monotonic() + 6
        # Again and again: the fight's own inputs may still come for a moment.
        while time.monotonic() < until and a.scene() == "scMelee":
            a.c.pad_set(0, buttons=["L", "R", "Z"], l=255, r=255)
            held["sets"] = held.get("sets", 0) + 1
            time.sleep(0.05)
        a.c.pad_clear(0)

    with concurrent.futures.ThreadPoolExecutor(1) as ex:
        presser = ex.submit(press_on_game_set)
        online_set.play_set([a, b], games=1, mode="direct", panels={g.name: g.panel for g in (a, b)})
        presser.result(timeout=60)
    assert held.get("scene") == "scMelee" and held.get("sets", 0) > 3, held
    online_set.wait(lambda: not any(g.c.call("replay_recording")["recording"] for g in (a, b)), 60,
                    "both recordings to end")
    fa = _recording(a)
    out = ARTIFACTS / "after-end"
    out.mkdir(parents=True, exist_ok=True)
    shutil.copy2(fa.path, out / fa.path.name)
    assert fa.trailer and fa.endg and fa.endg["endMethod"] == "game", (fa.truncated, fa.endg)
    assert fa.chunk_types[-2:] == ["AFTR", "ENDG"], fa.chunk_types
    after = fa.after
    assert after and after["port"] == fa.info["recorder"]["port"], after
    assert 0 < after["frames"] <= 30 * 60, after
    lrz = 0x70
    pressed = [f for f, v in after["buttons"] if v & lrz == lrz]
    assert pressed, after
    print(f"A's file: frames {fa.first_frame}-{fa.last_frame}, then {after['frames']} frames after the "
          f"end, L+R+Z from frame {pressed[0]} of them; chunks end {fa.chunk_types[-3:]}")
    toasts = re.findall(r"replay: clip hotkey at frame (\d+) \(after the end\)", a.inst.log.read())
    assert len(toasts) == 1 and int(toasts[0]) == fa.last_frame + 1 + pressed[0], (toasts, fa.last_frame, pressed)


@pytest.mark.slow
def test_clip_hotkey_says_clip_saved(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                     gpu_backend: str) -> None:
    """2026-12-04: the clip hotkey shows a Dolphin toast, "Clip Saved", at the top left. A's Dolphin
    has the Manual Clip Hotkey (ClipHotkey, L+R+Z, as the launcher writes it); B's has none. A press
    mid-game says "Clip Saved" (an OSD message, top left), a second press within 5 s doesn't
    (lrz_clips.ts makes no clip of it either), and B shows nothing. The file has A's buttons down on
    the frame the toast names."""
    a, b, _, _ = _connected_direct(backend, dolphin, gpu_backend, "replay-clip-toast", ("tova", "umar"),
                                   test_rules=False, dolphin_ini=({"Online": {"ClipHotkey": 0x70}}, None))
    online_set.wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)), 240,
                    "the match to run on both")
    path = Path(a.c.call("replay_recording")["path"])
    online_set.wait(lambda: online_set.gstatus(a.c)["current_frame"] >= 180, 60, "3 s of the match")

    def saved(g: Game) -> int:
        return sum(m == "Clip Saved" for m in g.c.call("osd_messages")["messages"])

    def press() -> None:
        a.c.pad_set(0, buttons=["L", "R", "Z"], l=255, r=255)
        time.sleep(0.25)
        a.c.pad_clear(0)

    assert saved(a) == 0
    press()
    online_set.wait(lambda: saved(a) == 1, 5, "A's Clip Saved", every=0.05)
    time.sleep(0.5)
    press()
    time.sleep(1.0)
    assert saved(a) == 1 and saved(b) == 0, (a.c.call("osd_messages"), b.c.call("osd_messages"))
    a.c.pause()
    a.inst.stop()
    frames = [int(f) for f in re.findall(r"replay: clip hotkey at frame (\d+)", a.inst.log.read())]
    assert len(frames) == 1, frames
    fa = R.read(path)
    assert fa.first_frame < frames[0] <= fa.last_frame, (frames, fa.first_frame, fa.last_frame)
    # As lrz_clips.ts reads it: gfPadStatus' low two bytes, all three down there and not the frame before.
    port = fa.info["recorder"]["port"] - 1
    held = [int.from_bytes(fa.pad(f, port)[2:4], "big") & 0x70 == 0x70 for f in (frames[0] - 1, frames[0])]
    assert held == [False, True], (frames, held)
    print(f"Clip Saved at session frame {frames[0]} (the file: {fa.first_frame}-{fa.last_frame})")


@pytest.mark.slow
def test_recording_names_its_pplus_release(backend: OnlineBackend,
                                           dolphin: Callable[..., DolphinInstance],
                                           gpu_backend: str) -> None:
    """docs/design/pplus-versions.md: the launcher tells its Dolphin the Project+ release on its card
    (`[Online] PPlusRelease`), and every replay records it in INFO's build (`pplus`), so the launcher
    plays it on that release's files later. Without the setting there is none (the launcher then
    goes by the build number)."""
    ini = {"Online": {"PPlusRelease": "v3.2.1"}}
    a, b, _, _ = _connected_direct(backend, dolphin, gpu_backend, "replay-pplus", ("pia", "quin"),
                                   stocks=1, dolphin_ini=(ini, None))
    online_set.play_set([a, b], games=1, mode="direct", panels={g.name: g.panel for g in (a, b)})
    online_set.wait(lambda: not any(g.c.call("replay_recording")["recording"] for g in (a, b)), 60,
                    "both recordings to end")
    fa, fb = _recording(a), _recording(b)
    assert fa.info["build"]["pplus"] == "v3.2.1", fa.info["build"]
    assert "pplus" not in fb.info["build"], fb.info["build"]


def _key_code_menu_values(key: bytes) -> list[int]:
    """The Code Menu values of a setup key (PeerData::SetupKeyCodeMenuAt's layout), in key order
    (a desync restart's restore after them, if any, read as more values)."""
    at = 0x20 + 4 * (5 if key[0x0B] else 4) + 0x34
    at += 0x10 + (8 if key[at + 5] == 2 else 0) + 1 + 0x10
    return [struct.unpack_from(">I", key, o)[0] for o in range(at, len(key) - 3, 4)]


def _key_lines(v: Game) -> list[tuple[str, int]]:
    """The viewer's Code Menu value lines in setup key order (GameplaySession CodeMenuValueLines:
    no per-player Character Select lines)."""
    from test_online_css import _code_menu_lines
    return [(t, a) for t, a in _code_menu_lines(v) if "Character Select" not in t.split("%")[0]]


SLOT_COLOUR_LINES = 0x804E02F4   # P+'s per-port pointers to the slot colour lines


def _with_setup_key(src: Path, dst: Path, key: bytes) -> None:
    """A copy of the replay `src` whose SETP chunk has `key` as the setup key (its CRC, and the
    trailer's offset of ENDG, written again)."""
    _with_setp(src, dst, lambda setp: setp.update(setup_key=key.hex()))


def _with_setp(src: Path, dst: Path, edit: Callable[[dict[str, Any]], None]) -> None:
    """A copy of the replay `src` whose SETP chunk `edit` changed (its CRC, and the trailer's
    offset of ENDG, written again)."""
    data = src.read_bytes()
    _, _, header_size = struct.unpack_from("<HHI", data, 8)
    trailer = data[-16:]
    magic, endg_off, last, crc = struct.unpack("<4sIII", trailer)
    assert magic == b"BRPT" and crc == zlib.crc32(trailer[:12])
    out = bytearray(data[:header_size])
    off, new_endg = header_size, 0
    while off < len(data) - 16:
        typ, flags, stored_len, _, _ = struct.unpack_from("<4sIIII", data, off)
        stored = data[off + 20:off + 20 + stored_len]
        if off == endg_off:
            new_endg = len(out)
        if typ == b"SETP":
            raw = zlib.decompress(stored) if flags & R.FLAG_DEFLATE else stored
            setp = json.loads(raw)
            edit(setp)
            raw = json.dumps(setp, separators=(",", ":")).encode()
            stored = zlib.compress(raw) if flags & R.FLAG_DEFLATE else raw
            out += struct.pack("<4sIIII", typ, flags, len(stored), len(raw), zlib.crc32(stored))
        else:
            out += data[off:off + 20]
        out += stored
        off += 20 + stored_len
    t = struct.pack("<4sII", b"BRPT", new_endg, last)
    out += t + struct.pack("<I", zlib.crc32(t))
    dst.write_bytes(bytes(out))


def _call(v: Game, cmd: str, **kw: Any) -> dict[str, Any]:
    """v.c.call, connecting again once when the loopback connection was reset (WinError 10054
    every so often on this machine, not by Dolphin)."""
    try:
        return v.c.call(cmd, **kw)
    except HarnessConnectionError:
        v.c = v.inst.connect()
        return v.c.call(cmd, **kw)


def _mem_u32(v: Game, addr: int) -> int:
    try:
        data = v.c.read_mem(addr, 4)
    except HarnessConnectionError:
        v.c = v.inst.connect()
        data = v.c.read_mem(addr, 4)
    return struct.unpack(">I", data)[0]


@pytest.mark.slow
def test_replay_keeps_the_viewers_code_menu_lines_the_match_does_not_read(
        backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str) -> None:
    """A replay whose recorders' Code Menus had other values in lines the match never reads plays
    without "Play anyway" (docs/design/replays.md §6.1 step 7). Players' replays from before 2026-10-18
    were refused for "code menu value 4": their plugin had P+'s Autosave Replays ON, today's writes
    it OFF. Both players here have it ON and P1's slot colour 7 at the barrier (as another plugin
    would have had: PPR_GPRB_TEST_CODE_MENU; the SESSION says no colour). The launcher's playback
    Dolphin keeps its own Autosave Replays (OFF: P+ writes no replay of its own to its card),
    shows P1 in the recorded colour, and plays the game to its end with no checksum differing. A
    copy of the file with another Hitstun Multiplier (a line P+'s codes read in the match) is
    still refused."""
    env = {"PPR_GPRB_TEST_CODE_MENU": "Autosave Replays=1;Player 1=7"}
    fa, out = _recorded_direct_game(backend, dolphin, gpu_backend, "code-menu", ("cora", "mena"), env=env)
    v, inst, file_status = _comm_viewer(backend, dolphin, gpu_backend, fa, out)

    def started() -> dict[str, Any] | None:
        fs = file_status()
        assert fs.get("state") != "error", fs
        st = _call(v, "replay_status")
        assert st["phase"] != "error", st
        return st if st["started"] else None
    _wait(started, 300, "the replay's match to start by itself")

    # The recording has the recorders' values; the match here the viewer's Autosave Replays and
    # the recorded slot colour.
    lines = _key_lines(v)
    names = [t for t, _ in lines]
    autosave = next(k for k, t in enumerate(names) if t.startswith("Autosave Replays"))
    slot_line = _mem_u32(v, SLOT_COLOUR_LINES)
    p1_colour = next(k for k, (_, a) in enumerate(lines) if a == slot_line)
    key = bytes.fromhex(fa.setup["setup_key"])
    recorded = _key_code_menu_values(key)
    assert len(recorded) == len(lines), (len(recorded), len(lines))
    assert recorded[autosave] == 1 and recorded[p1_colour] == 7, (recorded[autosave], recorded[p1_colour])
    here = [_mem_u32(v, a + 8) for _, a in lines]
    assert here[autosave] == 0, here[autosave]
    assert here[p1_colour] == 7, here[p1_colour]
    assert [h for k, h in enumerate(here) if k not in (autosave, p1_colour)] == \
        [r for k, r in enumerate(recorded) if k not in (autosave, p1_colour)]
    v.shot("started")
    st = _wait(lambda: (lambda s: s if s["at_end"] or s["finished"] else None)(_call(v, "replay_status")), 900,
               "the replay's last frame")
    v.shot("end")
    assert st["phase"] != "error" and not st.get("play_anyway"), st
    assert st["desync_frame"] == -1, st
    assert st["frames_checked"] >= fa.endg["finalFrame"] - fa.first_frame, st
    assert "setup differs" not in inst.log.read()

    # A gameplay line still has to be the recording's.
    hitstun = next(k for k, t in enumerate(names) if t.startswith("Hitstun Multiplier"))
    at = len(key) - 4 * len(lines)
    bad = bytearray(key)
    bad[at + 4 * hitstun:at + 4 * hitstun + 4] = struct.pack(">f", 0.5)
    bad_path = out / f"hitstun-{fa.path.name}"
    _with_setup_key(fa.path, bad_path, bytes(bad))
    assert R.read(bad_path).trailer
    if not st["finished"]:
        _call(v, "replay_control", action="play")   # held at its end: the match ends
    _wait(lambda: _call(v, "replay_status")["finished"], 120, "the replay to end")

    def armed() -> bool:
        try:
            _call(v, "replay_play", path=str(bad_path))
            return True
        except HarnessCommandError as e:   # the last replay's match is still ending
            assert "ending" in str(e) or "playing" in str(e), e
            return False
    _wait(armed, 120, "the hitstun copy armed")
    st = _wait(lambda: (lambda s: s if s["phase"] == "error" or (s["started"] and s.get("shown", -1) > 0)
                        else None)(_call(v, "replay_status")), 300, "the hitstun copy refused or played")
    assert st["phase"] == "error" and "setup differs" in st.get("error", ""), st


TAG_COSTUME_TAG = 0x804E0774     # P+'s Tag Based Costumes: the save tag index per match slot
TAG_COSTUME_PATH = 0x804E0648    # the path its fighter loader built for the last tagged fighter
SAVE_TAGS = 0x90172E20           # the save's tag records (0x124 bytes each), as P+'s loader reads them
VERA = "ＶＥＲＡ"                 # not in run/template-user's save


@pytest.mark.slow
def test_replay_gives_its_player_their_tag_costume(backend: OnlineBackend,
                                                   dolphin: Callable[..., DolphinInstance],
                                                   gpu_backend: str) -> None:
    """Bug report #398 (2026-11-29, "Replays also do not use tag-based textures"): the launcher's
    playback Dolphin (and the recomp's) boots a Brawl save of its own, without the player's tags,
    and the plugin gave nobody a tag costume in a replay. Now the file's own player (the recorder,
    LOCAL's port) gets the costume of the tag recorded for them, by its name: here one the
    viewer's save does not have, so an empty record is given the name for the match. The other
    player gets none, the costume path is the tag's (Fit<Char>$<name in hex>.pac), and the replay
    still plays to its end with every frame's checksum the recorded one."""
    fa, out = _recorded_direct_game(backend, dolphin, gpu_backend, "tag-costume", ("vera", "fear"))
    slot = int(fa.setup["local_slot"])
    key = bytes.fromhex(fa.setup["setup_key"])
    # The recorder had a tag with the default controls (the key's layout of their pad), so the
    # match the replay builds is the recorded one.
    layout = key[0x30 + 12 * slot:0x30 + 12 * slot + 12]

    def tag(setp: dict[str, Any]) -> None:
        se = bytearray.fromhex(setp["session"])
        pv = 0x0C + 0x80 * slot + 0x40
        se[pv] = 1                                       # PV_TAG
        se[pv + 2:pv + 0x0C] = VERA.encode("utf-16-be").ljust(10, b"\0")
        se[pv + 0x0C:pv + 0x0C + 12] = layout
        setp["session"] = se.hex()
    tagged = out / f"tagged-{fa.path.name}"
    _with_setp(fa.path, tagged, tag)
    assert R.read(tagged).trailer
    fa = R.read(tagged)

    v, inst, file_status = _comm_viewer(backend, dolphin, gpu_backend, fa, out)

    def started() -> dict[str, Any] | None:
        fs = file_status()
        assert fs.get("state") != "error", fs
        st = _call(v, "replay_status")
        assert st["phase"] != "error", st
        return st if st["started"] and st.get("shown", -1) > fa.first_frame + 60 else None
    _wait(started, 300, "the replay's match to start by itself")
    slots = v.c.read_mem(TAG_COSTUME_TAG, 4)
    path = v.c.read_mem(TAG_COSTUME_PATH, 0x80).split(b"\0")[0].decode("latin-1")
    assert slots[slot] < 0x78 and all(t >= 0x78 for i, t in enumerate(slots) if i != slot), slots.hex()
    name = v.c.read_mem(SAVE_TAGS + 0x124 * slots[slot], 12)
    assert name == VERA.encode("utf-16-be").ljust(12, b"\0"), name.hex()
    hexname = "".join(f"{ord(c):04X}" for c in VERA)
    assert "/fighter/" in path and path.endswith(f"${hexname}.pac"), path
    v.shot("tag-costume")
    st = _wait(lambda: (lambda s: s if s["at_end"] or s["finished"] else None)(_call(v, "replay_status")), 900,
               "the replay's last frame")
    assert st["phase"] != "error" and not st.get("play_anyway"), st
    assert st["desync_frame"] == -1, st
    assert st["frames_checked"] >= fa.endg["finalFrame"] - fa.first_frame, st
