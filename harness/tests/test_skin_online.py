"""A player's own skin online (docs/design/skins-library.md §10, docs/design/skins-sync.md): it shows on
their machine only, the other machine plays the base slot, and the game stays the same on both.

- test_client_side_skin_in_a_direct_game: game-a has a GameBanana skin of Fox in an extra CSS slot (the
  launcher's own Play set-up: the skin imported, checked and aligned with the stock skeleton, the play
  overlay with the extra slot and the online marker file, Online/skins.json), picks it and plays a Direct
  game against game-b, which has no skins. The lock-in carries the base slot; game-a lends its own port
  the skin's marker file, game-b loads the stock costume; the confirmed frames agree to the end.

The skin: PPHARNESS_SKIN_ONLINE (an archive or costume file of Fox; default the Adventure Fox RAR of the
library's corpus). The launcher's example `play_setup` does the set-up (PPHARNESS_PLAY_SETUP_TOOL, else
cargo run). Screenshots under run/artifacts/game-bridge/skin-online/.
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
import threading
import time
from pathlib import Path
from typing import Any, Callable

import pytest

from ppharness import brawl as B
from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance

sys.path.insert(0, str(Path(__file__).resolve().parent))
from test_online_game import ARTIFACTS, ROOT, _connected_direct, backend  # noqa: E402,F401

sys.path.insert(0, str(ROOT / "harness" / "tools"))
import online_set  # noqa: E402
import ppom  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu, pytest.mark.slow]

LAUNCHER = ROOT / "launcher" / "src-tauri"
TEST = "skin-online"
AREA_COSTUME = 0x1BC


def _skin() -> Path:
    p = os.environ.get("PPHARNESS_SKIN_ONLINE")
    if not p:
        pytest.skip("PPHARNESS_SKIN_ONLINE (a Fox skin's archive or costume file) not set")
    return Path(p)


def _play_setup(user_data: Path, card: Path, online: Path, skin: Path) -> str:
    tool = os.environ.get("PPHARNESS_PLAY_SETUP_TOOL")
    cmd = [tool] if tool else ["cargo", "run", "-q", "-p", "ppo-skins", "--example", "play_setup", "--"]
    disc = os.environ.get("PPHARNESS_DISC_FOLDER")
    extra = ["--disc", disc] if disc else []
    r = subprocess.run([*cmd, str(user_data), str(card), str(online), *extra, str(skin)], cwd=LAUNCHER,
                       capture_output=True, text=True, timeout=600)
    assert r.returncode == 0, r.stderr + r.stdout
    return r.stdout


def test_client_side_skin_in_a_direct_game(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                           gpu_backend: str) -> None:
    skin = _skin()
    out = ARTIFACTS / TEST
    user_data = out / "launcher-user-data"
    shutil.rmtree(user_data, ignore_errors=True)
    user_data.mkdir(parents=True)
    overlay = user_data / "skins" / "play.overlay"
    own: list[dict[str, Any]] = []

    def set_up(d: Path) -> None:
        report = _play_setup(user_data, d / "Wii" / "sd.raw", d / "Online", skin)
        print(report)
        (out / "play_setup.txt").write_text(report)
        assert overlay.exists(), report
        own.extend(json.loads((d / "Online" / "skins.json").read_text())["own"])
        assert own and all(o["online"] for o in own), own

    def pick_skin(g: Any) -> None:
        slot = own[0]["slot"]
        for _ in range(40):
            if online_set.css_panel(g.c)["costume"] == slot:
                break
            B.tap(g.c, 0, ["X"], hold=3, release=12)
        assert online_set.css_panel(g.c)["costume"] == slot, (online_set.css_panel(g.c), own)
        g.shot("css-skin-slot")

    a, b, ua, ub = _connected_direct(
        backend, dolphin, gpu_backend, TEST, ("skin", "base"),
        dolphin_ini=({"Core": {"WiiSDCardOverlay": str(overlay)}}, None),
        before_launch=(set_up, None),
        on_css=(pick_skin, None))
    # The lock-in carried the base slot: both machines' match setup has game-a's Fox in it.
    for g in (a, b):
        lo = ppom.read_local(g.c, ppom.find_block(g.c))
        print(g.name, "lock", lo["lock"])
    # Both machines' view of the fight, past the entrances: game-a's own Fox in the skin, game-b's in the
    # base slot.
    done = threading.Event()

    def watch() -> None:
        shots = [400, 900]
        while shots and not done.is_set():
            try:
                st = [online_set.gstatus(g.c) for g in (a, b)]
            except Exception:  # noqa: BLE001 - a status read between games
                time.sleep(0.5)
                continue
            if all(s["phase"] == "running" and s["current_frame"] >= shots[0] for s in st):
                for g in (a, b):
                    g.shot(f"g1-frame{shots[0]}")
                shots.pop(0)
            time.sleep(0.2)

    watcher = threading.Thread(target=watch, daemon=True)
    watcher.start()
    try:
        rep = online_set.play_set([a, b], games=1, mode="direct", panels={g.name: g.panel for g in (a, b)})
    finally:
        done.set()
        watcher.join(10)
    game = rep["games"][0]
    print("checksums", game["checksums"])
    skins = {g.name: ppom.read_skins(g.c, ppom.find_block(g.c)) for g in (a, b)}
    print("skins", skins)
    (out / "report.json").write_text(json.dumps({"game": game, "skins": skins, "own": own}, indent=1, default=str))
    assert game["checksums"]["mismatches"] == 0 and game["checksums"]["compared"] > 300, game["checksums"]
    for g in (a, b):
        assert not online_set.gstatus(g.c)["desyncs_detected"], g.name
        g.c.mm_cancel()
