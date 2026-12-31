"""The player's own music in the game (docs/design/music.md): the launcher's Music tab, from a sound file
to the match.

- test_an_own_song_plays_and_loops: a WAV of eight tones is imported and made Final Destination's one
  track, offline, after songs of 1.6 GB, which Project+'s card has no room for (bug #1100): the game reads a
  larger card than the file, and the song from past its first 3 GB. The match streams the song, its sound is the
  song's, and past the end of the file it goes on at its start. The card's file is not written.
- test_only_the_owner_hears_it_online: an Unranked game where one player has it, and a skin on as well: their
  game plays it and shows the skin, the other's plays the stage's own, and the confirmed frames agree.
- test_a_replay_plays_the_games_song: an Unranked game of one player with a song of their own, then its replay with
  another song set as the stage's one track since (bug #1127): the replay plays the song of the game, in sync.
- test_a_watched_game_has_the_watchers_music: the same game as its other player streamed it, with one of the
  build's songs, watched by the one whose own song is the stage's one track (bug #1185): their song plays. Any build.
- test_the_waiting_room_plays_the_players_songs: two songs for the online waiting room (bug #1021), whose stage keeps its own:
  the room draws one of the two, by the odds in the stage's file.
- test_a_list_too_long_leaves_the_fighters_commands_alone: more songs on Battlefield than the game has room for, as an
  older launcher let a player add (bug #1017): P+'s commands after the list are whole, and wavedashes over the edges end.
- test_only_the_owner_hears_it_on_a_mod: an Unranked game on another build (PPHARNESS_MOD_FOLDER) with one player's song.
- test_an_own_song_on_a_mod: one song for the menu and another for a match, heard in the sound of another build
  (PPHARNESS_MOD_FOLDER).

Either engine: with PPHARNESS_RECOMP the instances PPHARNESS_RECOMP_NAMES matches (music, mus-a, musmod) are
EmissaryRecomp's, whose sound is its own dump (WIICOMPILED_AUDIO_DUMP).

The launcher's examples `music_setup` (ppo-music) and `play_setup` (ppo-skins) do the launcher's part:
PPHARNESS_MUSIC_SETUP_TOOL and PPHARNESS_PLAY_SETUP_TOOL, else cargo run.
"""

from __future__ import annotations

import json
import os
import re
import subprocess
import time
import wave
from pathlib import Path
from typing import Any, Callable, Iterator

import numpy as np
import pytest

from ppharness import brawl as B
from ppharness import replay as R
from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance, InstanceConfig
from ppharness.recomp import RecompInstance, game_output

from test_online_game import ROOT, _boot, _both, _peer_shown, online_set, ppom  # noqa: E402
from test_replay import _comm_replay_plays, _comm_viewer  # noqa: E402
from test_online_unranked import _backend, _make_backend, _search_unranked  # noqa: E402
from test_skin_online import SKIN_SOURCE, _play_setup, pick_slot, tag_path  # noqa: E402
import mod_adapt  # noqa: E402
import fat32  # noqa: E402  (tools/sdcard)
import patch_sd  # noqa: E402  (tools/sdcard, on the path from test_online_game)

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu]

PLUGIN = Path(os.environ.get("PPHARNESS_PLUGIN") or ROOT / "game-code" / "PPOnline" / "PPOnline.rel")
RATE = 32000
TONES = [330, 440, 550, 660, 770, 880, 990, 1100]   # one second each; the whole song loops


def _wav(path: Path, sound: np.ndarray) -> Path:
    with wave.open(str(path), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes((sound * 32767).astype("<i2").tobytes())
    return path


def _tones(path: Path) -> Path:
    t = np.arange(RATE) / RATE
    return _wav(path, np.concatenate([0.4 * np.sin(2 * np.pi * hz * t) for hz in TONES]))


def music_setup(user_data: Path, online: Path, use: str, build: tuple[str, str], card: Path, *steps: Any) -> dict[str, Any]:
    """The launcher's part (ppo-music's example music_setup): its answer."""
    tool = os.environ.get("PPHARNESS_MUSIC_SETUP_TOOL")
    cmd = [tool] if tool else ["cargo", "run", "-q", "-p", "ppo-music", "--example", "music_setup", "--"]
    online.mkdir(parents=True, exist_ok=True)
    args = [s if isinstance(s, str) else json.dumps(s) for s in steps]
    r = subprocess.run([*cmd, str(user_data), str(online), use, *build, str(card), *args],
                       cwd=ROOT / "launcher" / "src-tauri", capture_output=True, text=True, encoding="utf-8", timeout=900)
    assert r.returncode == 0, r.stderr + r.stdout
    return json.loads(r.stdout.strip().splitlines()[-1])


def _one_track(*lists: str) -> list[Any]:
    names = list(lists)
    return [{"op": "one", "lists": names, "key": "c:$1"}]


def _fill_library(user_data: Path, count: int, size: int) -> list[str]:
    """Puts songs of `size` bytes in the player's library, in one file of zeros that takes no time to make: their ids."""
    songs = user_data / "music" / "songs"
    songs.mkdir(parents=True)
    with open(songs / "filler.brstm", "wb") as f:
        f.truncate(size)
    ids = [f"{i:06x}ffffff" for i in range(count)]
    about = {"on": True, "seconds": 60.0, "loop": None, "volume": 80, "file": "filler.brstm", "size": size, "outline": [], "addedAt": 0}
    (songs.parent / "library.json").write_text(json.dumps({"songs": [{"id": i, "name": f"Filler {i[:6]}", **about} for i in ids], "playlists": []}))
    return ids


def _places(overlay: bytes) -> dict[str, int]:
    """Where each file of the launcher's starts on the card an overlay (version 3) makes."""
    count, files = (int.from_bytes(overlay[at:at + 4], "little") for at in (8, 12))
    at, names, out = 24, [], {}
    for _ in range(files):
        n = int.from_bytes(overlay[at:at + 2], "little")
        names.append(Path(overlay[at + 2:at + 2 + n].decode()).name)
        at += 2 + n
    for _ in range(count):
        offset, length, file = (int.from_bytes(overlay[a:b], "little") for a, b in ((at, at + 8), (at + 8, at + 12), (at + 12, at + 16)))
        at += 16
        if file < files:
            out.setdefault(names[file], offset)
            at += 8
        elif file == 0xFFFFFFFF:
            at += length
    return out


def _streams(out: str) -> list[str]:
    return re.findall(r"SDStreamOpen[^\n]*/strm/([^\n]+)\.brstm", out)


def _heard(dump: Path, start: int, end: int) -> list[int]:
    """The strongest frequency of each 0.1 s between two byte offsets of a sound dump, where there is one."""
    with open(dump, "rb") as f:
        f.seek(start - start % 4)
        pcm = np.frombuffer(f.read((end - start) // 4 * 4), "<i2").reshape(-1, 2).sum(axis=1).astype(float)
    n = RATE // 10
    out = []
    for i in range(0, len(pcm) - n, n):
        spec = np.abs(np.fft.rfft(pcm[i:i + n] * np.hanning(n), RATE))
        if spec.max() > 1e5:
            out.append(int(spec[200:1300].argmax()) + 200)
    return out


def test_an_own_song_plays_and_loops(dolphin: Callable[..., DolphinInstance], gpu_backend: str, tmp_path: Path) -> None:
    user_data = tmp_path / "launcher"
    cards = user_data / "skins" / "cards" / "play.json"
    ini = {"DSP": {"DumpAudio": True, "DumpAudioSilent": True}, "Core": {"WiiSDCardList": str(cards)}}
    inst = dolphin("music", config=InstanceConfig(cpu_thread=True, video_backend=gpu_backend, dolphin_ini=ini),
                   client_timeout=60.0, boot="netplay")
    card = inst.create() / "Wii" / "sd.raw"
    if PLUGIN.exists():
        patch_sd.patch_image(card, [(PLUGIN.read_bytes(), patch_sd.plugin_sd_path(PLUGIN))])
    stamp, size = card.stat().st_mtime_ns, card.stat().st_size
    fillers = _fill_library(user_data, 4, 400 << 20)
    got = music_setup(user_data, inst.user_dir / "Online", "offline", ("pplus", "Project+"), card,
                      f"import:{_tones(tmp_path / 'tones.wav')}", *_one_track("Final_Destination"),
                      *({"op": "add", "lists": ["Smashville"], "key": f"c:{i}"} for i in fillers))
    song = got["songs"][0][0]
    overlay = json.loads(cards.read_text())["cards"][0]["overlay"]
    changes = Path(overlay).read_bytes()
    assert changes[:8] == b"BOSDOVL3" and int.from_bytes(changes[16:24], "little") > size + (1600 << 20)
    place = next(at for name, at in _places(changes).items() if name.startswith(song))
    print("the song is", place >> 20, "MB into the card")
    assert place > 3 << 30

    if isinstance(inst, RecompInstance):
        inst.env["WIICOMPILED_AUDIO_DUMP"] = str(tmp_path / "audio.raw")
    inst.launch()
    inst.connect()
    c: Any = inst.client
    c.wait_state("running", timeout=120)
    B.wait_scene(c, [B.Scene.MAIN_MENU], 60 * 90)
    B.step(c, 120)
    for buttons in (["B"], ["DUP"], ["A"], ["A"]):        # the ONLINE page -> main menu -> Versus
        B.tap(c, 0, buttons, hold=4, release=4)
        B.step(c, 60)
    B.wait_scene(c, [B.Scene.CSS], 60 * 20)
    B.step(c, 60)
    B.start_match_local(c, {0: "mario", 1: "mario"}, stage="final_destination", stocks=4, minutes=3, force_rules=True)
    dumps = [tmp_path / "audio.raw"] if isinstance(inst, RecompInstance) else sorted((inst.user_dir / "Dump" / "Audio").glob("*dspdump.wav"))
    dump = dumps[-1]
    a = dump.stat().st_size
    # (The song's 8 s nearly three times over.)
    while dump.stat().st_size < a + 22 * RATE * 4:
        B.step(c, 30)
    b = dump.stat().st_size
    log = game_output(inst)   # (all of it: only the match's stage has the song)
    c.screenshot(str(tmp_path / "match.png"))
    inst.stop()
    assert f"bo/{song[:6]}" in _streams(log), _streams(log)
    heard = _heard(dump, a, b)
    # Each tone by itself, in order; the fighters' few sounds between them don't count.
    near = [min(TONES, key=lambda t: abs(t - hz)) for hz in heard if min(abs(t - hz) for t in TONES) <= 6]
    order = [t for i, t in enumerate(near) if i == 0 or near[i - 1] != t]
    print("heard", order, len(near), "of", len(heard))
    assert len(near) > 0.8 * len(heard)
    past_the_end = [TONES[-1], TONES[0], TONES[1]]
    assert any(order[i:i + 3] == past_the_end for i in range(len(order))), order
    assert card.stat().st_mtime_ns == stamp and card.stat().st_size == size


EDGE_COMMANDS = (0x8053FF00, 0x100)   # P+ 3.2.1's Edge.asm: landing at an edge


def test_a_list_too_long_leaves_the_fighters_commands_alone(dolphin: Callable[..., DolphinInstance], gpu_backend: str,
                                                            tmp_path: Path) -> None:
    user_data = tmp_path / "launcher"
    cards = user_data / "skins" / "cards" / "play.json"
    inst = dolphin("muslong", config=InstanceConfig(cpu_thread=True, video_backend=gpu_backend,
                                                    dolphin_ini={"Core": {"WiiSDCardList": str(cards)}}), client_timeout=60.0, boot="netplay")
    card = inst.create() / "Wii" / "sd.raw"
    if PLUGIN.exists():
        patch_sd.patch_image(card, [(PLUGIN.read_bytes(), patch_sd.plugin_sd_path(PLUGIN))])
    t = np.arange(RATE) / RATE
    waves = [_wav(tmp_path / f"{i:03} A song with a name.wav", 0.4 * np.sin(2 * np.pi * (300 + 5 * i) * t)) for i in range(130)]
    setup = (user_data, inst.user_dir / "Online", "offline", ("pplus", "Project+"), card)
    got = music_setup(*setup, *(f"import:{w}" for w in waves), {"op": "add", "lists": ["Battlefield"], "key": "c:$1"})
    # As a launcher that let more on the list wrote it.
    changes = user_data / "music" / "pplus.json"
    now = json.loads(changes.read_text(encoding="utf-8"))
    now["lists"]["Battlefield"]["added"] = [f"c:{s[0]}" for s in got["songs"]]
    changes.write_text(json.dumps(now), encoding="utf-8")
    music_setup(*setup)

    inst.launch()
    inst.connect()
    c: Any = inst.client
    c.wait_state("running", timeout=120)
    B.wait_scene(c, [B.Scene.MAIN_MENU], 60 * 90)
    B.step(c, 120)
    for buttons in (["B"], ["DUP"], ["A"], ["A"]):        # the ONLINE page -> main menu -> Versus
        B.tap(c, 0, buttons, hold=4, release=4)
        B.step(c, 60)
    B.wait_scene(c, [B.Scene.CSS], 60 * 20)
    B.step(c, 60)
    before = c.read_mem(*EDGE_COMMANDS)
    assert any(before)
    B.start_match_local(c, {0: "mario", 1: "mario"}, stage="battlefield", stocks=4, minutes=3, force_rules=True)
    count = c.read_u32(0x8053F204)
    size = c.read_u16(0x8053F208)
    whole = c.read_mem(*EDGE_COMMANDS) == before
    print("list", count, "songs", size, "bytes; edge commands whole:", whole)
    B.step(c, 120)

    def me() -> Any:
        return next(p for p in B.read_match_state(c.read_mem).players if p.port == 0)

    # Wavedashes to the left until the stage's edge is behind: a landing (0x19) always ends.
    longest, seen = 0, []
    for _ in range(14):
        B.tap(c, 0, ["X"], hold=2, release=2)
        c.pad_set(0, buttons=["L"], main=(20, 75), l=255)
        B.step(c, 4)
        c.pad_clear(0)
        landing = 0
        for _ in range(40):
            B.step(c, 1)
            landing = landing + 1 if me().action == 0x19 else 0
            longest = max(longest, landing)
        p = me()
        seen.append((p.action, round(p.x or 0, 1), round(p.y or 0, 1)))
        if (p.y or 0) < -10:
            break
    print("wavedashes", seen, "longest landing", longest)
    c.screenshot(str(tmp_path / "match.png"))
    inst.stop()
    assert whole and count > 100   # (their titles cut, bug #1037)
    assert longest < 30, seen


@pytest.fixture(scope="module")
def backend(tmp_path_factory: pytest.TempPathFactory) -> Iterator[OnlineBackend]:
    yield from _backend(tmp_path_factory)   # Unranked on Smashville and Dream Land


@pytest.mark.server
def test_only_the_owner_hears_it_online(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                        gpu_backend: str, tmp_path: Path) -> None:
    user_data = tmp_path / "launcher"
    songs: list[str] = []
    noise = np.random.default_rng(1).normal(0, 0.05, 50 * 60 * RATE).clip(-0.9, 0.9)
    long = _wav(tmp_path / "long.wav", noise)

    skins: list[dict[str, Any]] = []

    def own(d: Path) -> None:
        with open(d / "Wii" / "sd.raw", "rb") as f:
            (tmp_path / "FitFox06.pac").write_bytes(fat32.Fat32(f).read_file(SKIN_SOURCE))
        print(_play_setup(user_data, d / "Wii" / "sd.raw", d / "Online", tmp_path / "FitFox06.pac"))
        got = music_setup(user_data, d / "Online", "play", ("pplus", "Project+"), d / "Wii" / "sd.raw",
                          f"import:{_tones(tmp_path / 'tones.wav')}", f"import:{long}",
                          *_one_track("Smashville", "Dream_Land"), {"op": "add", "lists": ["Menu"], "key": "c:$2"})
        songs.append(got["songs"][0][0])
        skins.extend(json.loads((d / "Online" / "skins.json").read_text())["own"])

    ua, ub = backend.create_user("musa", "MUSA"), backend.create_user("musb", "MUSB")
    cards = user_data / "skins" / "cards" / "play.json"
    a = _boot(dolphin, "mus-a", backend, ua, gpu_backend, "music", "gameplay", tmp_path, before_launch=own,
              dolphin_ini={"Core": {"WiiSDCardList": str(cards)}})
    b = _boot(dolphin, "mus-b", backend, ub, gpu_backend, "music", "gameplay", tmp_path)
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("unranked"), lambda: b.to_css("unranked"))
    for g in (a, b):
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)
    pick_slot(a, skins[0]["slot"])
    _search_unranked(a)
    _search_unranked(b)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    rep = online_set.play_set([a, b], games=1, mode="unranked")
    assert rep["games"], rep
    checks = rep["games"][0]["checksums"]
    print("checksums", checks)
    assert checks["mismatches"] == 0 and checks["compared"] > 300, checks
    assert tag_path(a).endswith(f"/fox/FitFox${ppom.own_skin_hex(skins[0]['slot'])}.pac"), tag_path(a)
    streams = [_streams(game_output(g.inst)) for g in (a, b)]
    for g in (a, b):
        g.c.mm_cancel()
    assert f"bo/{songs[0][:6]}" in streams[0] and not any(s.startswith("bo/") for s in streams[1]), streams


@pytest.mark.server
def test_the_waiting_room_plays_the_players_songs(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                                  gpu_backend: str, tmp_path: Path) -> None:
    user_data = tmp_path / "launcher"
    songs: list[str] = []
    room = ["Waiting_Room"]
    t = np.arange(4 * RATE) / RATE
    other = _wav(tmp_path / "other.wav", 0.4 * np.sin(2 * np.pi * 500 * t))

    def own(d: Path) -> None:
        got = music_setup(user_data, d / "Online", "play", ("pplus", "Project+"), d / "Wii" / "sd.raw",
                          f"import:{_tones(tmp_path / 'tones.wav')}", f"import:{other}",
                          {"op": "add", "lists": room, "key": "c:$1"}, {"op": "add", "lists": room, "key": "c:$2"},
                          {"op": "on", "lists": room, "key": "d:26ff", "on": False})
        songs.extend(s[0] for s in got["songs"])

    cards = user_data / "skins" / "cards" / "play.json"
    a = _boot(dolphin, "mus-a", backend, backend.create_user("musr", "MUSR"), gpu_backend, "music-room", "gameplay", tmp_path,
              before_launch=own, dolphin_ini={"Core": {"WiiSDCardList": str(cards)}})
    a.to_main_menu()
    a.to_online_page()
    a.to_css("unranked")
    _search_unranked(a)
    t0 = time.monotonic()
    while a.scene() != "scMelee" and time.monotonic() - t0 < 40:
        time.sleep(0.2)
    time.sleep(3)
    streams = _streams(game_output(a.inst))
    count = a.c.read_u32(0x8053F204)
    odds = [a.c.read_mem(0x8053F20C + 16 * i + 7, 1)[0] for i in range(count)]
    a.shot("waiting-room")
    scene = a.scene()   # (the cancel leaves the room)
    a.c.mm_cancel()
    print("room", streams[-3:], "odds", odds)
    assert scene == "scMelee" and streams[-1] in {f"bo/{s[:6]}" for s in songs}, streams
    assert odds == [40] * 7 + [0, 0]   # a match on Training Room has its own seven


@pytest.fixture(scope="module")
def two_stages(tmp_path_factory: pytest.TempPathFactory) -> Iterator[OnlineBackend]:
    """Unranked on Battlefield and Final Destination, which every build has under one id."""
    rules = json.loads((ROOT / "server" / "config" / "rulesets.json").read_text(encoding="utf-8"))
    rules["unranked"]["stages"] = [1, 2]
    path = tmp_path_factory.mktemp("rulesets") / "rulesets.json"
    path.write_text(json.dumps(rules), encoding="utf-8")
    be = _make_backend(rulesets_file=path)
    try:
        yield be
    finally:
        be.stop()


def owner_and_other(be: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str, tmp_path: Path,
                    user_data: Path, own: Callable[[Path], None], short: bool = True) -> tuple[dict[str, Any], list[list[str]]]:
    """An Unranked game of one whose card `own` changes (own-a) against one without (own-b): how the frames' checksums
    compare, and the songs each opened. `short`: one stock, by test rules, which no replay of it can be built with."""
    ua, ub = be.create_user("owna", "OWNA"), be.create_user("ownb", "OWNB")
    cards = user_data / "skins" / "cards" / "play.json"
    a = _boot(dolphin, "own-a", be, ua, gpu_backend, "shots", "gameplay", tmp_path, before_launch=own,
              dolphin_ini={"Core": {"WiiSDCardList": str(cards)}})
    b = _boot(dolphin, "own-b", be, ub, gpu_backend, "shots", "gameplay", tmp_path)
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("unranked"), lambda: b.to_css("unranked"))
    for g in (a, b) if short else ():
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)
    B.tap(b.c, 0, ["X"], release=30)   # (another costume: both have the same fighter)
    _search_unranked(a)
    _search_unranked(b)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    rep = online_set.play_set([a, b], games=1, mode="unranked")
    assert rep["games"], rep
    checks = rep["games"][0]["checksums"]
    print("checksums", checks)
    streams = [_streams(game_output(g.inst)) for g in (a, b)]
    for g in (a, b):
        g.c.mm_cancel()
    return checks, streams


@pytest.mark.server
@pytest.mark.mods_only
def test_only_the_owner_hears_it_on_a_mod(two_stages: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                          gpu_backend: str, tmp_path: Path) -> None:
    folder, user_data = os.environ["PPHARNESS_MOD_FOLDER"], tmp_path / "launcher"
    songs: list[str] = []

    def own(d: Path) -> None:
        got = music_setup(user_data, d / "Online", "play", (folder.lower(), folder), d / "Wii" / "sd.raw",
                          f"import:{_tones(tmp_path / 'tones.wav')}", *_one_track("Battlefield", "Final_Destination"))
        songs.append(f"bo/{got['songs'][0][0][:6]}")

    checks, streams = owner_and_other(two_stages, dolphin, gpu_backend, tmp_path, user_data, own)
    assert checks["mismatches"] == 0 and checks["compared"] > 300, checks
    assert songs[0] in streams[0] and songs[0] not in streams[1], streams


@pytest.mark.server
def test_a_replay_plays_the_games_song(two_stages: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                       gpu_backend: str, tmp_path: Path) -> None:
    user_data, stages, pplus = tmp_path / "launcher", ["Battlefield", "Final_Destination"], ("pplus", "Project+")
    t = np.arange(4 * RATE) / RATE
    other = _wav(tmp_path / "other.wav", 0.4 * np.sin(2 * np.pi * 500 * t))
    songs: list[str] = []
    folder: list[Path] = []

    def own(d: Path) -> None:
        got = music_setup(user_data, d / "Online", "play", pplus, d / "Wii" / "sd.raw",
                          f"import:{_tones(tmp_path / 'tones.wav')}", f"import:{other}", *_one_track(*stages))
        songs.extend(s[0] for s in got["songs"])
        folder.append(d)

    checks, streams = owner_and_other(two_stages, dolphin, gpu_backend, tmp_path, user_data, own, short=False)
    mine, since = (f"bo/{s[:6]}" for s in songs)
    assert checks["mismatches"] == 0 and mine in streams[0] and mine not in streams[1], (checks, streams)
    recorded = next(iter(folder[0].rglob("*.brep")))
    fa = R.read(recorded)
    print("recorded", recorded.name, "song", hex(int(fa.setup.get("song", 0))))
    assert fa.setup.get("song", 0) > 0x80000000, fa.setup.keys()

    def another(d: Path) -> None:
        music_setup(user_data, d / "Online", "replays", pplus, d / "Wii" / "sd.raw",
                    {"op": "one", "lists": stages, "key": f"c:{songs[1]}"})

    cards = str(user_data / "skins" / "cards" / "replays.json")
    v, inst, status = _comm_viewer(two_stages, dolphin, gpu_backend, fa, tmp_path, core_ini={"WiiSDCardList": cards},
                                   before_launch=another)
    _comm_replay_plays(v, fa, status)
    played = _streams(game_output(inst))
    print("the replay played", played)
    assert played[-1] == mine and since not in played, played


@pytest.mark.server
def test_a_watched_game_has_the_watchers_music(two_stages: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                               gpu_backend: str, tmp_path: Path) -> None:
    folder, user_data = os.environ.get("PPHARNESS_MOD_FOLDER") or "Project+", tmp_path / "launcher"
    build = ("pplus" if folder == "Project+" else folder.lower(), folder)
    songs: list[str] = []

    def own(d: Path) -> None:
        got = music_setup(user_data, d / "Online", "play", build, d / "Wii" / "sd.raw",
                          f"import:{_tones(tmp_path / 'tones.wav')}", *_one_track("Battlefield", "Final_Destination"))
        songs.append(f"bo/{got['songs'][0][0][:6]}")

    made: list[DolphinInstance] = []

    def kept(*args: Any, **kw: Any) -> DolphinInstance:
        made.append(dolphin(*args, **kw))
        return made[-1]

    _, streams = owner_and_other(two_stages, kept, gpu_backend, tmp_path, user_data, own, short=False)
    assert songs[0] in streams[0] and songs[0] not in streams[1], streams
    fb = R.read(next(iter(made[1].user_dir.rglob("*.brep"))))
    print("the other player's song", hex(int(fb.setup.get("song", 0))))
    assert fb.setup.get("song", 0) != 0, fb.setup.keys()

    def watcher(d: Path) -> None:
        music_setup(user_data, d / "Online", "replays", build, d / "Wii" / "sd.raw")

    cards = str(user_data / "skins" / "cards" / "replays.json")
    v, inst, _ = _comm_viewer(two_stages, dolphin, gpu_backend, fb, tmp_path, core_ini={"WiiSDCardList": cards},
                              before_launch=watcher, live=True)
    end = time.monotonic() + 300
    while (st := v.c.call("replay_status")).get("frames_checked", 0) < 600:
        assert st["phase"] != "error" and time.monotonic() < end, st
        time.sleep(1)
    played = _streams(game_output(inst))
    print("the watched game played", played)
    assert st["desync_frame"] == -1 and played and played[-1] == songs[0], (played, st)


def _tones_heard(dump: Path, part: tuple[int, int], tones: list[int]) -> float:
    """How much of the sound between two byte offsets is these tones."""
    heard = _heard(dump, *part)
    return sum(min(abs(t - hz) for t in tones) <= 6 for hz in heard) / max(1, len(heard))


@pytest.mark.mods_only
def test_an_own_song_on_a_mod(dolphin: Callable[..., DolphinInstance], gpu_backend: str, tmp_path: Path) -> None:
    folder = os.environ["PPHARNESS_MOD_FOLDER"]
    user_data = tmp_path / "launcher"
    cards = user_data / "skins" / "cards" / "play.json"
    ini = {"DSP": {"DumpAudio": True, "DumpAudioSilent": True}, "Core": {"WiiSDCardList": str(cards)}}
    inst = dolphin("musmod", config=InstanceConfig(cpu_thread=True, video_backend=gpu_backend, dolphin_ini=ini), client_timeout=60.0)
    card = inst.create() / "Wii" / "sd.raw"
    if PLUGIN.exists():
        patch_sd.patch_image(card, [(PLUGIN.read_bytes(), patch_sd.plugin_sd_path(PLUGIN))])
    # (One for the menu, another for the match: the second starts while the first still plays.)
    match_tones = [hz + 55 for hz in TONES]
    t = np.arange(RATE) / RATE
    second = _wav(tmp_path / "match.wav", np.concatenate([0.4 * np.sin(2 * np.pi * hz * t) for hz in match_tones]))
    music_setup(user_data, inst.user_dir / "Online", "play", (folder.lower(), folder), card,
                f"import:{_tones(tmp_path / 'tones.wav')}", f"import:{second}", *_one_track("Menu"),
                {"op": "one", "lists": ["Final_Destination"], "key": "c:$2"})
    if isinstance(inst, RecompInstance):
        inst.env["WIICOMPILED_AUDIO_DUMP"] = str(tmp_path / "audio.raw")
    inst.launch()
    inst.connect()
    c: Any = inst.client
    c.wait_state("running", timeout=120)

    def sound() -> Path:
        dumps = [tmp_path / "audio.raw"] if isinstance(inst, RecompInstance) else sorted((inst.user_dir / "Dump" / "Audio").glob("*dspdump.wav"))
        return dumps[-1]

    def listen() -> tuple[int, int]:
        """The next 8 s of sound."""
        a = sound().stat().st_size
        while sound().stat().st_size < a + 8 * RATE * 4:
            B.step(c, 30)
        return a, sound().stat().st_size

    B.wait_scene(c, [B.Scene.MAIN_MENU, B.Scene.CSS], 60 * 90)
    B.step(c, 120)
    in_menu = listen()
    if B.read_scene(c.read_mem).scene != B.Scene.CSS:
        for buttons in (["B"], ["DUP"], ["A"], ["A"]):        # the ONLINE page -> main menu -> Versus
            B.tap(c, 0, buttons, hold=4, release=4)
            B.step(c, 60)
        B.wait_scene(c, [B.Scene.CSS], 60 * 20)
    B.step(c, 60)
    # (vBrawl has 3 stocks whatever the rules say, Brawl Minus 4.)
    stocks = mod_adapt.stocks()
    B.start_match_local(c, {0: "mario", 1: "mario"}, stage="final_destination", stocks=stocks, minutes=3, force_rules=True)
    B.step(c, 240)
    in_match = listen()
    c.screenshot(str(tmp_path / "match.png"))
    streams, dump = _streams(game_output(inst)), sound()
    inst.stop()   # (the sound can be read once the game is closed)
    menu, match = _tones_heard(dump, in_menu, TONES), _tones_heard(dump, in_match, match_tones)
    print("menu", menu, "match", match, streams)
    assert menu > 0.7 and match > 0.7, (menu, match)
