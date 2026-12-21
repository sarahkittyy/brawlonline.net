"""The largest skins the checks pass, in online matches (card 2202, docs/design/skins-library.md §11).

skin_check's size limits come from what the game's memory holds (test_skin_memory.py): stored at most
MAX_STORED (the compressed file's copy in the Network heap), unpacked at most the fighter's
max_unpacked (its port's fighter resource heap). Here both players pick the same fighter, each with a
catalog skin of it at those limits that both machines have: every machine loads two of them, one per
port. The skins are the fighter's stock costume grown with a texture no model uses (the launcher's
example pad_costume: noise up to the stored limit, zeros up to the unpacked one), so the skeleton is
the stock one and they pass as safe.

- test_biggest_skins_online[fighter]: an Unranked game of that ditto, both ports on their skins on
  both machines (the marker tags show it): the game runs to its end with the confirmed checksums
  agreeing and no desync. PPHARNESS_BIG_FIGHTERS (names, commas) picks the fighters. Each machine's
  Network heap and fighter heaps in the match go to run/artifacts/skin_memory/big-online.jsonl.

The launcher's part (Online/skins.json, the files on Play's card) is played by hand, as in
test_skins_online.py. PPHARNESS_PAD_TOOL: a built pad_costume (else cargo runs it);
PPHARNESS_DISC_FOLDER: the extracted disc (for a fighter whose base costume the card leaves to it).
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
from pathlib import Path
from typing import Callable

import pytest

from ppharness import brawl as B
from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance

from test_online import _wait, backend  # noqa: F401  (the module fixture)
from test_online_game import ROOT, Game, _boot, _both, _peer_shown, online_set, ppom
from test_skin_memory import heap_report
from test_waiting_room import TAG_COSTUME_PATH, TAG_COSTUME_TAG, _search

import patch_sd  # noqa: E402  (tools/sdcard, on the path from test_online_game)

sys.path.insert(0, str(Path(patch_sd.__file__).resolve().parent))
import fat32  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu, pytest.mark.slow]

ART = ROOT / "run" / "artifacts" / "skin_memory"
LAUNCHER = ROOT / "launcher" / "src-tauri"
# CSS name: (gmCharacterKind, Masquerade cosmetic id, folder, file name), launcher fighters.rs.
FIGHTERS = {
    "marth": (0x13, 17, "marth", "Marth"),
    "mario": (0x00, 0, "mario", "Mario"),
    "game_and_watch": (0x14, 18, "gamewatch", "GameWatch"),
    "jigglypuff": (0x27, 35, "purin", "Purin"),
    "peach": (0x0D, 13, "peach", "Peach"),
    "ike": (0x25, 33, "ike", "Ike"),
    "kirby": (0x06, 6, "kirby", "Kirby"),
    "sonic": (0x2B, 39, "sonic", "Sonic"),
}
DEFAULT = "marth,mario,game_and_watch,jigglypuff,peach,ike"
IDS = (5, 6)   # A's skin, B's skin (catalog ids)
BASE = 1       # the stock slot both skins stand for (an own slot is another slot than its base)


def _chosen() -> list[str]:
    return [n for n in os.environ.get("PPHARNESS_BIG_FIGHTERS", DEFAULT).split(",") if n]


def _base_file(cosmetic: int) -> int:
    """The file number of the fighter's CSS slot BASE (its Masquerade list's pairs)."""
    with open(patch_sd.TEMPLATE_SD, "rb") as f:
        masq = fat32.Fat32(f).read_file(f"/Project+/pf/info/costumeslots/{cosmetic:02}.masq")
    return masq[2 * BASE + 1]


def _padded(fighter: str, seed: int, out: Path) -> bytes:
    _, cosmetic, _, _ = FIGHTERS[fighter]
    tool = os.environ.get("PPHARNESS_PAD_TOOL")
    cmd = [tool] if tool else ["cargo", "run", "-q", "--release", "-p", "ppo-skins", "--example", "pad_costume", "--"]
    disc = os.environ.get("PPHARNESS_DISC_FOLDER", str(ROOT / "game" / "rev1-extract"))
    r = subprocess.run([*cmd, str(patch_sd.TEMPLATE_SD), disc, str(cosmetic), str(_base_file(cosmetic)), str(seed),
                        str(out)], cwd=LAUNCHER, capture_output=True, text=True, timeout=600)
    assert r.returncode == 0, r.stderr + r.stdout
    print(r.stdout.strip())
    return out.read_bytes()


def _setup(fighter: str, files: dict[int, bytes], own: int) -> Callable[[Path], None]:
    """Before Play starts Dolphin: both skins' files on the card under their marker names; this
    player's CSS slot 0 of the fighter stands for stock slot BASE with skin `own`; both are ready."""
    kind, _, folder, name = FIGHTERS[fighter]

    def put(user_dir: Path) -> None:
        adds = [(data, f"/Project+/pf/fighter/{folder}/Fit{name}${ppom.skin_tag_hex(i)}.pac") for i, data in files.items()]
        patch_sd.patch_image(Path(user_dir) / "Wii" / "sd.raw", adds)
        doc = {"version": 1, "show": True,
               "own": [{"kind": kind, "slot": 0, "baseSlot": BASE, "catalogId": own, "online": True}],
               "ready": [{"catalogId": i, "kind": kind, "baseSlot": BASE} for i in files]}
        p = Path(user_dir) / "Online" / "skins.json"
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(json.dumps(doc), encoding="utf-8")

    return put


@pytest.mark.parametrize("fighter", _chosen())
def test_biggest_skins_online(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance], gpu_backend: str,
                              fighter: str) -> None:
    test = f"skins-big-{fighter}"
    out = ART / test
    out.mkdir(parents=True, exist_ok=True)
    files = {i: _padded(fighter, i, out / f"skin{i}.pac") for i in IDS}
    ua, ub = backend.create_user("biga", "BIGA"), backend.create_user("bigb", "BIGB")
    a = _boot(dolphin, "big-a", backend, ua, gpu_backend, test, "gameplay", before_launch=_setup(fighter, files, IDS[0]))
    b = _boot(dolphin, "big-b", backend, ub, gpu_backend, test, "gameplay", before_launch=_setup(fighter, files, IDS[1]))
    _both(a.to_main_menu, b.to_main_menu)
    _both(a.to_online_page, b.to_online_page)
    _both(lambda: a.to_css("unranked"), lambda: b.to_css("unranked"))
    css = B.CSS_ID[fighter]
    for g in (a, b):
        B.css_pick_character(g.c, 0, css)
        assert online_set.css_panel(g.c)["costume"] == 0, online_set.css_panel(g.c)
        B.write_rules(g.c, stocks=1, minutes=2, items_off=True)
        ppom.allow_test_rules(g.c)
    _search(a, 1)
    _search(b, 1)
    _peer_shown(a, ub)
    _peer_shown(b, ua)
    _wait(lambda: all(online_set.gstatus(g.c)["phase"] == "running" for g in (a, b)), 240, "game 1 running")
    host, _ = online_set.roles([a, b])
    aport, bport = (0, 1) if host is a else (1, 0)
    # Every machine lends both ports their skin: P+'s loader opened the marker files.
    for g in (a, b):
        s = ppom.read_skins(g.c, ppom.find_block(g.c))
        assert s is not None and s["port_skin"][aport] == IDS[0] and s["port_skin"][bport] == IDS[1], (g.inst.name, s)
        tags = g.c.read_mem(TAG_COSTUME_TAG, 4)
        assert tags[aport] < 0x78 and tags[bport] < 0x78, (g.inst.name, tags.hex())
        path = g.c.read_mem(TAG_COSTUME_PATH, 0x80).split(b"\0")[0].decode("latin-1")
        assert "$E000" in path, (g.inst.name, path)
    B.step(a.c, 60)
    heaps = {g.inst.name: heap_report(g.c) for g in (a, b)}
    with (ART / "big-online.jsonl").open("a") as fh:
        fh.write(json.dumps({"fighter": fighter, "sizes": {i: len(d) for i, d in files.items()}, "heaps": heaps}) + "\n")
    for g in (a, b):
        h = heaps[g.inst.name]
        print(g.inst.name, "Network largest free", h["Network"]["largest_free"],
              "fighter heaps free", [h[f"Fighter{p}Resoruce"]["largest_free"] for p in (1, 2)])
    a.shot("01-a-sees")
    b.shot("01-b-sees")
    rep = online_set.play_set([a, b], games=1, mode="unranked")
    game = rep["games"][0]
    print("checksums", game["checksums"])
    assert game["checksums"]["mismatches"] == 0 and game["checksums"]["compared"] > 300, game["checksums"]
    for g in (a, b):
        assert not online_set.gstatus(g.c)["desyncs_detected"], g.inst.name
        g.c.mm_cancel()
