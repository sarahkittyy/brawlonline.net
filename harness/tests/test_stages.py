"""A stage skin of the player's in the game (docs/design/stages.md): from its file to the match, by the launcher's own steps.

Two of Project+'s own stages stand in for a mod's: the beach Smashville, under the plain one's name, and Dream Land's winter,
under Dream Land's.

- test_only_the_owner_sees_it_online: an Unranked game where one player has them. The two machines show different stages
  and the confirmed frames agree. Again with the owner in Potato Mode, which hides the skins' scenery (bug report #1058).
- test_one_that_plays_another_way: a narrower Battlefield under Final Destination's name is offline only: a game alone has
  it on the card, Play leaves it off.
- test_only_the_owner_has_them_on_a_mod: the first on another build (PPHARNESS_MOD_FOLDER): its own Battlefield and Final
  Destination painted black.

The launcher's example `stages_setup` (ppo-stages) does the launcher's part: PPHARNESS_STAGES_SETUP_TOOL, else cargo run.
"""

from __future__ import annotations

import json
import os
import struct
import subprocess
from pathlib import Path
from typing import Any, Callable, Iterator

import numpy as np
import pytest
from PIL import Image

from ppharness import brawl as B
from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance, InstanceConfig

from test_online_game import ROOT, _boot, _both, _peer_shown, online_set, ppom  # noqa: E402
from test_music import owner_and_other, two_stages  # noqa: E402,F401  (a fixture)
from test_online_unranked import _backend, _search_unranked  # noqa: E402
import fat32  # noqa: E402  (tools/sdcard)

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu]

MELEE = "/Project+/pf/stage/melee"
SKINS = {"STGSMASHVILLE.pac": "STGSMASHVILLE_R_SV_BEACH.PAC", "STGDREAMLAND.pac": "STGDREAMLAND_L_DL_WINTER.pac"}


def _stages_setup(user_data: Path, online: Path, use: str, card: Path, *files: Path) -> dict[str, Any]:
    tool = os.environ.get("PPHARNESS_STAGES_SETUP_TOOL")
    cmd = [tool] if tool else ["cargo", "run", "-q", "-p", "ppo-stages", "--example", "stages_setup", "--"]
    online.mkdir(parents=True, exist_ok=True)
    r = subprocess.run([*cmd, str(user_data), str(online), use, str(card), *map(str, files)],
                       cwd=ROOT / "launcher" / "src-tauri", capture_output=True, text=True, encoding="utf-8", timeout=900)
    assert r.returncode == 0, r.stderr + r.stdout
    return json.loads(r.stdout.strip().splitlines()[-1])


def _from_card(card: Path, files: dict[str, str], out: Path) -> list[Path]:
    """The card's stages `files` (value) under other names (key)."""
    out.mkdir(parents=True, exist_ok=True)
    with open(card, "rb") as f:
        vol = fat32.Fat32(f)
        for name, source in files.items():
            (out / name).write_bytes(vol.read_file(f"{MELEE}/{source}"))
    return [out / name for name in files]


def _unpacked(b: bytes) -> bytes:
    """A packed entry of an ARC: LZ77, with the long lengths (0x11), or without (0x10)."""
    if b[0] not in (0x10, 0x11):
        return b
    size, at, out = int.from_bytes(b[1:4], "little"), 4, bytearray()
    if size == 0:
        size, at = int.from_bytes(b[4:8], "little"), 8
    while len(out) < size:
        flags, at = b[at], at + 1
        for bit in range(7, -1, -1):
            if len(out) >= size:
                break
            if not flags >> bit & 1:
                out.append(b[at])
                at += 1
                continue
            if b[0] == 0x10:
                n, back, at = (b[at] >> 4) + 3, ((b[at] & 0xF) << 8 | b[at + 1]) + 1, at + 2
                for _ in range(n):
                    out.append(out[-back])
                continue
            kind, more = b[at] >> 4, {0: 1, 1: 2}.get(b[at] >> 4, 0)
            whole = int.from_bytes(b[at:at + 2 + more], "big")
            n = (whole >> 12 & (0xFFFF if kind == 1 else 0xFF if kind == 0 else 0xF)) + {0: 0x11, 1: 0x111}.get(kind, 1)
            back = (whole & 0xFFF) + 1
            at += 2 + more
            for _ in range(n):
                out.append(out[-back])
    return bytes(out)


def _entries(b: bytes) -> list[tuple[bytes, bytes]]:
    out, at = [], 0x40
    for _ in range(int.from_bytes(b[6:8], "big")):
        size = int.from_bytes(b[at + 4:at + 8], "big")
        out.append((b[at:at + 0x20], b[at + 0x20:at + 0x20 + size]))
        at = at + 0x20 + size + 31 & ~31
    return out


def _with(arc: bytes, index: int, change: Callable[[bytes], bytes]) -> bytes:
    """The ARC with its `MiscData[index]` changed."""
    out = bytearray(arc[:0x40])
    for head, data in _entries(arc):
        if head[:4] == struct.pack(">hh", 1, index):
            data = change(_unpacked(data))
            head = head[:4] + len(data).to_bytes(4, "big") + head[8:]
        out += head + data
        out += bytes(-len(out) % 32)
    return bytes(out)


def _narrower(collisions: bytes) -> bytes:
    """Every point of a stage's collisions a fifth nearer to its middle."""
    out = bytearray(collisions)
    points, at = int.from_bytes(out[:2], "big"), int.from_bytes(out[8:12], "big")
    for p in range(at, at + points * 8, 8):
        struct.pack_into(">f", out, p, struct.unpack_from(">f", out, p)[0] * 0.8)
    return bytes(out)


@pytest.fixture(scope="module")
def backend(tmp_path_factory: pytest.TempPathFactory) -> Iterator[OnlineBackend]:
    yield from _backend(tmp_path_factory)   # Unranked on Smashville and Dream Land


@pytest.mark.server
@pytest.mark.parametrize("potato", [False, True], ids=["whole", "potato"])
def test_only_the_owner_sees_it_online(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                       gpu_backend: str, tmp_path: Path, potato: bool) -> None:
    user_data = tmp_path / "launcher"
    got: dict[str, Any] = {}

    def own(d: Path) -> None:
        card = d / "Wii" / "sd.raw"
        got.update(_stages_setup(user_data, d / "Online", "play", card, *_from_card(card, SKINS, tmp_path / "mods")))
        print(json.dumps(got))

    ua, ub = backend.create_user("stga", "STGA"), backend.create_user("stgb", "STGB")
    cards = user_data / "skins" / "cards" / "play.json"
    a = _boot(dolphin, "stg-a", backend, ua, gpu_backend, "stages", "gameplay", tmp_path, before_launch=own,
              dolphin_ini={"Core": {"WiiSDCardList": str(cards)}, "Online": {"PotatoMode": potato}})
    b = _boot(dolphin, "stg-b", backend, ub, gpu_backend, "stages", "gameplay", tmp_path)
    # Every file of Smashville's (one for each time of day), and Dream Land's one.
    assert len([f for f in got["files"] if "SMASHVILLE" in f.upper()]) == 5 and len(got["files"]) == 6, got["files"]
    # The stage select has pictures of them, each an icon and a banner: on its owner's side alone.
    assert len(got["pictures"]) == 4, got["pictures"]
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("unranked"), lambda: b.to_css("unranked"))
    for g in (a, b):
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)
    _search_unranked(a)
    _search_unranked(b)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    rep = online_set.play_set([a, b], games=1, mode="unranked")
    assert rep["games"], rep
    checks = rep["games"][0]["checksums"]
    print("checksums", checks)
    for g in (a, b):
        g.c.mm_cancel()
    assert checks["mismatches"] == 0 and checks["compared"] > 300, checks
    # (The picture each took as the match began.)
    seen = [np.asarray(Image.open(next((tmp_path / "stages" / n).glob("*g1-match*.png"))).convert("RGB").resize((320, 240)), dtype=float)
            for n in ("stg-a", "stg-b")]
    apart = float(np.abs(seen[0] - seen[1]).mean())
    print("the two screens are", apart, "apart")
    assert apart > 25


def _black(stage: bytes) -> bytes:
    """The stage's ARC with every texture of its models black."""
    out = bytearray(stage[:0x40])
    for head, data in _entries(stage):
        if int.from_bytes(head[:2], "big") in (2, 3):
            data = bytearray(_unpacked(data))
            at = data.find(b"TEX0")
            while at >= 0:
                size, start = int.from_bytes(data[at + 4:at + 8], "big"), int.from_bytes(data[at + 0x10:at + 0x14], "big")
                data[at + start:at + size] = bytes(size - start)
                at = data.find(b"TEX0", at + size)
            head = head[:4] + len(data).to_bytes(4, "big") + head[8:]
        out += head + data
        out += bytes(-len(out) % 32)
    return bytes(out)


@pytest.mark.server
@pytest.mark.mods_only
def test_only_the_owner_has_them_on_a_mod(two_stages: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                          gpu_backend: str, tmp_path: Path) -> None:
    folder, user_data = os.environ["PPHARNESS_MOD_FOLDER"], tmp_path / "launcher"
    got: dict[str, Any] = {}

    def own(d: Path) -> None:
        card, mods = d / "Wii" / "sd.raw", tmp_path / "mods"
        mods.mkdir()
        with open(card, "rb") as f:
            vol = fat32.Fat32(f)
            for name in ("STGBATTLEFIELD.pac", "STGFINAL.pac", "STGFINALDESTINATION.pac"):
                path = f"/{folder}/pf/stage/melee/{name}"
                if vol.lookup(path):
                    (mods / name).write_bytes(_with(_unpacked(vol.read_file(path)), 1, _black))
        got.update(_stages_setup(user_data, d / "Online", "play", Path(f"{folder.lower()}={folder}={card}"), *mods.iterdir()))
        print(json.dumps(got))

    checks, _ = owner_and_other(two_stages, dolphin, gpu_backend, tmp_path, user_data, own)
    assert len(got["files"]) == 2, got["files"]
    assert checks["mismatches"] == 0 and checks["compared"] > 300, checks
    seen = [np.asarray(Image.open(next((tmp_path / "shots" / n).glob("*g1-match*.png"))).convert("RGB").resize((320, 240)), dtype=float)
            for n in ("own-a", "own-b")]
    apart = float(np.abs(seen[0] - seen[1]).mean())
    print("the two screens are", apart, "apart")
    assert apart > 25


def test_one_that_plays_another_way(dolphin: Callable[..., DolphinInstance], gpu_backend: str, tmp_path: Path) -> None:
    user_data, online = tmp_path / "launcher", tmp_path / "Online"
    inst = dolphin("stg-off", config=InstanceConfig(cpu_thread=True, video_backend=gpu_backend, dolphin_ini={
        "Core": {"WiiSDCardList": str(user_data / "skins" / "cards" / "play.json")}}), client_timeout=60.0)
    card = inst.create() / "Wii" / "sd.raw"
    mod = _from_card(card, {"STGFINALDESTINATION.pac": "STGBATTLEFIELD.pac"}, tmp_path / "mods")
    mod[0].write_bytes(_with(_unpacked(mod[0].read_bytes()), 1, lambda stage: _with(stage, 2, _narrower)))
    play = _stages_setup(user_data, online, "play", card, *mod)
    assert [s["checks"]["fits"] for s in play["stages"]] == [[]] and play["stages"][0]["checks"]["offline"], play
    assert play["files"] == [], play
    alone = _stages_setup(user_data, online, "offline", card)
    assert [f.upper() for f in alone["files"]] == [f"{MELEE}/STGFINALDESTINATION.pac".upper()], alone
    inst.launch()
    inst.connect()
    c: Any = inst.client
    state = c.wait_state("running", timeout=120)
    c.wait_frame(state.frame + 300, timeout_ms=120000)
    B.boot_to_css(c, 0)
    B.start_match_local(c, {0: "mario", 1: "mario"}, stage="final_destination", stocks=4, minutes=3, force_rules=True)
    B.step(c, 240)
    c.screenshot(str(tmp_path / "match.png"))
    # Battlefield has other places to start at than Final Destination (which has the two at 54.6 and -54.6).
    at = [p.x for p in B.read_players(c.read_mem) if p.x is not None]
    print("fighters at", at)
    assert len(at) == 2 and all(38 < abs(x) < 49 for x in at), at
