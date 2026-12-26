"""A skin on a mod's fighter online (docs/design/skins-library.md §7.2): it takes the place of one of the build's own
costumes, on the machine of the player who has it alone.

An Unranked game of two of one fighter (PPHARNESS_MOD_FOLDER). The skin is the fighter's own costume with magenta
textures, in its own place, and comes with plain green pictures. The owner's game reads it, the other's doesn't, and the
confirmed frames agree. The screenshots have the magenta fighter, and the green portrait at the bottom, in own-a's match only.

Which: PPHARNESS_MOD_SKIN, `<fighter folder>/<file>` on the build's card or the disc (`fox/FitFox00.pac`), and
PPHARNESS_DISC_FOLDER (`DATA/files` of an extracted disc) for a costume and pictures of the disc's (vBrawl's are).
"""

from __future__ import annotations

import io
import json
import os
import threading
import time
import zipfile
from pathlib import Path
from typing import Any, Callable

import numpy as np
import pytest
from PIL import Image

from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance

from test_online_game import ROOT, online_set  # noqa: E402
from test_music import owner_and_other, two_stages  # noqa: E402,F401  (a fixture)
from test_skin_online import _play_setup  # noqa: E402
from test_stages import _unpacked  # noqa: E402
import mod_adapt  # noqa: E402
import fat32  # noqa: E402  (tools/sdcard)

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu, pytest.mark.server, pytest.mark.mods_only]

#: (The list needs a card of Project+'s own: with the build's twice in it, Dolphin takes the first, without the skin.)
PPLUS_CARD = ROOT / "run" / "template-user" / "Wii" / "sd.raw"
SKIN = os.environ.get("PPHARNESS_MOD_SKIN", "fox/FitFox00.pac")


def _magenta(costume: bytes) -> bytes:
    """The costume with every texture magenta (as CMPR, what most of them are)."""
    out, at = bytearray(costume), costume.find(b"TEX0")
    while at >= 0:
        size, start = (int.from_bytes(out[at + o:at + o + 4], "big") for o in (4, 0x10))
        out[at + start:at + size] = (b"\xf8\x1f\xf8\x1f\0\0\0\0" * (size // 8))[:size - start]
        at = costume.find(b"TEX0", at + size)
    return bytes(out)


def _pack(at: Path, name: str, costume: bytes) -> Path:
    """The skin as a mod has it: the costume `name` (FitFox00.pac), and its pictures by its number, all green."""
    with zipfile.ZipFile(at, "w") as z:
        z.writestr(name, costume)
        for kind, size in (("CSP", (128, 160)), ("Stock", (32, 32)), ("BP", (48, 56))):
            png = io.BytesIO()
            Image.new("RGBA", size, (0, 255, 0, 255)).save(png, "PNG")
            z.writestr(f"{name[3:-6]}_{name[-6:-4]}_{kind}.png", png.getvalue())
    return at


def test_only_the_owner_sees_a_skin_on_a_mod(two_stages: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                             gpu_backend: str, tmp_path: Path) -> None:
    user_data = tmp_path / "launcher"
    folder, name = mod_adapt.MOD_FOLDER, SKIN.rsplit("/", 1)[1]
    said: list[str] = []

    def own(d: Path) -> None:
        card = d / "Wii" / "sd.raw"
        with open(card, "rb") as f:
            vol, path = fat32.Fat32(f), f"/{folder}/pf/fighter/{SKIN}"
            stock = vol.read_file(path) if vol.lookup(path) else None
        disc = os.environ.get("PPHARNESS_DISC_FOLDER")
        if stock is None and disc:
            stock = (Path(disc) / "fighter" / SKIN).read_bytes()
        if stock is None:
            pytest.skip(f"{SKIN} is the disc's (PPHARNESS_DISC_FOLDER)")
        skin = _pack(tmp_path / f"{name[:-4]}.zip", name, _magenta(_unpacked(stock)))
        said.append(_play_setup(user_data, PPLUS_CARD, d / "Online", skin, "--build", mod_adapt.game_id(), folder, str(card),
                                "--no", name[-6:-4]))
        print(said[0])

    # Both screens once the entrances are over (Fox is inside his Arwing at first).
    games: dict[str, DolphinInstance] = {}
    done = threading.Event()

    def boot(name: str, *args: Any, **more: Any) -> DolphinInstance:
        games[name] = dolphin(name, *args, **more)
        return games[name]

    def watch() -> None:
        while not done.is_set():
            try:
                at = [online_set.gstatus(g.client) for g in games.values()]
                if len(at) == 2 and all(s["phase"] == "running" and s["current_frame"] >= 240 for s in at):
                    for n, g in games.items():
                        g.client.screenshot(str((tmp_path / f"{n}.png").resolve()))
                    return
            except Exception:  # noqa: BLE001 - (a game that is still starting, or between two)
                pass
            time.sleep(0.2)

    watcher = threading.Thread(target=watch, daemon=True)
    watcher.start()
    try:
        checks, _ = owner_and_other(two_stages, boot, gpu_backend, tmp_path, user_data, own)
    finally:
        done.set()
        watcher.join(10)
    lists = json.loads((user_data / "skins" / "cards" / "play.json").read_text())["cards"]
    assert len({c["card"] for c in lists}) == len(lists) and any(c.get("overlay") for c in lists), said
    assert checks["mismatches"] == 0 and checks["compared"] > 200, checks
    shown, portraits = [], []
    for n in ("own-a", "own-b"):
        shot = tmp_path / f"{n}.png"
        red, green, blue = np.moveaxis(np.asarray(Image.open(shot).convert("RGB").resize((640, 360)), dtype=int), 2, 0)
        magenta, plain_green = (red > 110) & (blue > 110) & (green < 0.5 * np.minimum(red, blue)), (green > 200) & (red < 60) & (blue < 60)
        shown.append(float(magenta[:270].mean()))
        portraits.append(float(plain_green[270:].mean()))
        print(n, "magenta:", shown[-1], "green portrait:", portraits[-1], shot)
    assert shown[0] > shown[1] + 0.001, shown
    assert portraits[0] > portraits[1] + 0.005, portraits
