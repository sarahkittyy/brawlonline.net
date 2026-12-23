"""EmissaryRecomp shows the launcher's texture packs, each game's own (docs/design/skins.md §4).

The launcher starts it with BRAWL_TEXTURE_FOLDERS, a file of "<card>\\t<folder>" lines, and
BRAWL_TEXTURE_CARD, the card the game starts on. Here every folder has the same textures, the portraits
both games show on the character select screen for the tests' pick (Fox), in one plain colour each.
"""

from __future__ import annotations

import os
import struct
import zlib
from pathlib import Path
from typing import Callable

import pytest

from ppharness.backend import OnlineBackend
from ppharness.instance import DolphinInstance

from test_online_game import _boot, backend  # noqa: F401  (the backend fixture)

pytestmark = [pytest.mark.dolphin, pytest.mark.server, pytest.mark.gpu]

GREEN, MAGENTA = (0, 255, 0), (255, 0, 255)
PPLUS_CARD = "X:/pplus/sd.raw"
# As EmissaryRecomp's own dumps name them ([video] texture_dumps): Project+ 3.2.1's, then Cobalt 1.35.2's.
PORTRAITS = ("d1641760e238621b_aaf83b926b8d4c83", "f25b9d777c967674_81b1da787a8e7ee9",
             "dba8f99729e60fa7_38311f3332eb161f", "dcd184db8e27eb6a_140bb62f14d901a1",
             "b5ba4f0e734b0630_9aaba41ffa2da101", "6906ac9ccf63d539_e3c3c70b0e039aa8")


def _png(path: Path, rgb: tuple[int, int, int], w: int = 128, h: int = 160) -> None:
    def chunk(kind: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    rows = (b"\0" + bytes((*rgb, 255)) * w) * h
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
                     + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))


def _portraits(folder: Path, rgb: tuple[int, int, int]) -> Path:
    for name in PORTRAITS:
        _png(folder / "Portraits" / f"tex1_128x160_{name}_9.png", rgb)
    return folder


def _share(picture: Path, rgb: tuple[int, int, int]) -> float:
    """How much of a screenshot is near `rgb` (the game tints and filters it a little)."""
    from PIL import Image
    img = Image.open(picture).convert("RGB")
    data = img.tobytes()
    near = sum(all(abs(data[i + c] - rgb[c]) < 60 for c in range(3)) for i in range(0, len(data), 3))
    return near / (len(data) // 3)


def _tell(monkeypatch: pytest.MonkeyPatch, tmp_path: Path, lines: list[tuple[str, Path]], name: str) -> None:
    if not os.environ.get("PPHARNESS_RECOMP"):
        pytest.skip("PPHARNESS_RECOMP is not set")
    listed = tmp_path / "textures.txt"
    listed.write_text("".join(f"{card}\t{folder}\n" for card, folder in lines), encoding="utf-8")
    monkeypatch.setenv("PPHARNESS_RECOMP_NAMES", name)
    # (On by default for players; the build under test may have its own Config.toml.)
    toml = os.environ.get("PPHARNESS_RECOMP_TOML", "")
    monkeypatch.setenv("PPHARNESS_RECOMP_TOML", f"video.texture_replacements=true;{toml}")
    monkeypatch.setenv("PPHARNESS_RECOMP_ENV",
                       f"BRAWL_TEXTURE_FOLDERS={listed};BRAWL_TEXTURE_CARD={PPLUS_CARD.replace('/', chr(92))}")


def test_a_pack_shows_in_its_own_game(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                      gpu_backend: str, monkeypatch: pytest.MonkeyPatch, tmp_path: Path) -> None:
    """The folder of the card that plays shows; another card's doesn't."""
    _tell(monkeypatch, tmp_path, [("X:/cobalt/sd.raw", _portraits(tmp_path / "cobalt", MAGENTA)),
                                  (PPLUS_CARD, _portraits(tmp_path / "pplus", GREEN))], "tex-a$")
    a = _boot(dolphin, "tex-a", backend, backend.create_user("texa", "TEXA"), gpu_backend, "recomp-textures", "gameplay")
    a.to_main_menu()
    a.to_css("unranked")
    a.steps("wait 60")
    shot = a.shot("pplus-css")
    green, magenta = _share(shot, GREEN), _share(shot, MAGENTA)
    print(f"green {green:.3f}, magenta {magenta:.3f}")
    assert green > 0.01 and magenta < 0.001


def test_a_game_switch_changes_the_packs(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance],
                                         gpu_backend: str, monkeypatch: pytest.MonkeyPatch, tmp_path: Path) -> None:
    """A switch to Cobalt in the same EmissaryRecomp: Project+'s pack goes, Cobalt's comes."""
    import test_search_games as sg
    cobalt, cobalt_boot = os.environ.get("PPHARNESS_SG_COBALT"), os.environ.get("PPHARNESS_SG_COBALT_BOOT")
    if not cobalt or not cobalt_boot:
        pytest.skip("PPHARNESS_SG_COBALT / PPHARNESS_SG_COBALT_BOOT not set")
    _tell(monkeypatch, tmp_path, [(PPLUS_CARD, _portraits(tmp_path / "pplus", GREEN)),
                                  (cobalt, _portraits(tmp_path / "cobalt", MAGENTA))], "sg-rt-(a|maker)$")
    a, b = sg._recomp_pair(backend, dolphin, gpu_backend, "t", cobalt, cobalt_boot)
    sg._make_recomp_snapshot(dolphin, "sg-rt-maker", cobalt, cobalt_boot, a)
    mark = a.mark()
    sg._recomp_search(a, b)
    a.inst.wait_for_log(sg.SWITCH_LOG + sg.COBALT_KEY + r" from its snapshot", timeout=60, since=mark)
    sg._recomp_match(a, b, "61")
    after = a.out / "61-cobalt-css.png"
    green, magenta = _share(after, GREEN), _share(after, MAGENTA)
    print(f"green {green:.3f}, magenta {magenta:.3f}")
    assert magenta > 0.01 and green < 0.001
