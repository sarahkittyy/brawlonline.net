"""A player's own skins as extra CSS slots (docs/design/skins-library.md §3): the card stays as it
is, and the Dolphin reads it through an SD card overlay (`[Core] WiiSDCardOverlay`) holding the
longer Masquerade list, the skin's Fit file at a free file number, and the CSS portrait, battle
portrait and stock icon of the new slots. The launcher's ppo-skins writes the overlay
(`cargo run -p ppo-skins --example library_overlay`).

- test_extra_slots_on_the_css: a fighter's costumes scroll on past P+'s own to the skins (the CSS
  shows their portraits), and a match started on the last one loads the skin's file number and
  shows its battle portrait and stock icon. Mario, and Fox: the portraits and icons go by the CSS
  portrait's CharNo, which only Mario to Samus and a few more share with Masquerade's id. Ness: a skin
  of a player's that did not show in EmissaryRecomp (board card 2351). With PPHARNESS_RECOMP set
  (and PPHARNESS_RECOMP_NAMES=skinlib) the same in EmissaryRecomp, through BRAWL_SD_CARD_LIST.

The skins: PPHARNESS_SKIN_PACK (a .zip or .pac of the fighter's skins, e.g. a GameBanana download;
pick its test with -k), else two made from the card itself (two costumes of P+'s under new names,
with plain pictures), so the test needs nothing from outside. Screenshots under
``run/artifacts/skin_library/``.
"""

from __future__ import annotations

import os
import struct
import subprocess
import sys
import zlib
from pathlib import Path
from typing import Callable

import pytest

from ppharness import brawl as B, paths
from ppharness._platform import exe_name
from ppharness.instance import DolphinInstance, InstanceConfig
from ppharness.recomp import RecompInstance

sys.path.insert(0, str(Path(__file__).resolve().parent))
from test_online_game import ROOT  # noqa: E402

sys.path.insert(0, str(ROOT / "tools" / "sdcard"))
from fat32 import open_image  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu, pytest.mark.slow]

ART = ROOT / "run" / "artifacts" / "skin_library"
LAUNCHER = ROOT / "launcher" / "src-tauri"
AREA_COSTUME = 0x1BC    # muSelCharPlayerArea's costume (CSS slot)
MM_PLAYERS = 0x98       # gmGlobalModeMelee players; +0x05 the costume's file number


def _png(w: int, h: int, rgba: tuple[int, int, int, int]) -> bytes:
    raw = b"".join(b"\0" + bytes(rgba) * w for _ in range(h))

    def chunk(t: bytes, d: bytes) -> bytes:
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))


# name on the CSS: folder, file name, Masquerade's id, who it plays.
FIGHTERS = {"mario": ("mario", "Mario", 0, "fox"), "fox": ("fox", "Fox", 7, "mario"),
            "ness": ("ness", "Ness", 11, "mario")}
# Kirby's hats of these go by Kirby's own costume, so a Kirby skin needs its own of each. Three a match.
HATS = {"dk-falco-mewtwo": ("kirby", ("donkey_kong", "falco", "mewtwo")),
        "olimar-puff-snake": ("kirby", ("olimar", "jigglypuff", "snake")),
        # The other way round nothing more is needed: a skin of the fighter copied, against a plain Kirby.
        "dk-skin": ("donkey_kong", ("kirby",))}
COPIED = {"kirby": ("kirby", "Kirby", 6), "donkey_kong": ("donkey", "Donkey", 1)}
BP, STC = (230, 0, 230), (0, 230, 230)


def _skins_from_card(card: Path, out: Path, fighter: str) -> list[Path]:
    """Two skins made of P+'s own costumes, with plain pictures."""
    import zipfile
    img = open_image(card)
    folder, name = {**FIGHTERS, **COPIED}[fighter][:2]
    at = f"/Project+/pf/fighter/{folder}"
    own = [n for n in range(1, 60) if img.lookup(f"{at}/Fit{name}{n:02d}.pac")][-2:]
    pack = out / f"card-skins-{fighter}.zip"
    with zipfile.ZipFile(pack, "w") as z:
        for skin, no, colour in (("Green", own[0], (40, 200, 60, 255)), ("Blue", own[1], (40, 80, 220, 255))):
            z.writestr(f"Fit{name}{skin}.pac", img.read_file(f"{at}/Fit{name}{no:02d}.pac"))
            z.writestr(f"{skin}_CSP.png", _png(128, 160, colour))
            z.writestr(f"{skin}_BP.png", _png(96, 112, (*BP, 255)))
            z.writestr(f"{skin}_STC.png", _png(32, 32, (*STC, 255)))
    return [pack]


def _plain(shot: Path, colour: tuple[int, int, int]) -> float:
    """How much of the match's HUD (the bottom third of the picture) is of `colour`, about."""
    from PIL import Image
    im = Image.open(shot).convert("RGB")
    px = list(im.crop((0, im.height * 2 // 3, im.width, im.height)).getdata())
    return sum(all(abs(a - b) < 45 for a, b in zip(p, colour)) for p in px) / len(px)


def _overlay(card: Path, out: Path, skins: list[Path]) -> str:
    """Runs the launcher's overlay writer; its report."""
    tool = os.environ.get("PPHARNESS_SKIN_OVERLAY_TOOL")
    cmd = ([tool] if tool else ["cargo", "run", "-q", "-p", "ppo-skins", "--example", "library_overlay", "--"])
    disc = [] if tool else ["--disc", str(paths.game_iso() or paths.fallback_iso()),
                               "--dolphin-tool", str(paths.binaries_dir() / exe_name("DolphinTool"))]
    r = subprocess.run([*cmd, str(card), str(out), *map(str, skins), *disc], cwd=LAUNCHER, capture_output=True, text=True,
                       timeout=600)
    assert r.returncode == 0, r.stderr + r.stdout
    return r.stdout


def _give(inst: DolphinInstance, card: Path, overlay: Path) -> None:
    """The instance reads `card` through `overlay`."""
    if isinstance(inst, RecompInstance):
        listed, at = overlay.with_suffix(".cards.txt"), card.stat()
        listed.write_text(f"{card}\t{at.st_size}\t{int(at.st_mtime)}\t{overlay}\t\n", encoding="utf-8")
        inst.env.update({"BRAWL_SD_CARD_LIST": str(listed), "BRAWL_SD_CARD": str(card)})
    else:
        inst.config.extra_args = ("-C", f"Dolphin.Core.WiiSDCardOverlay={overlay}")


def _masq_count(card: Path, masq: int) -> int:
    data = open_image(card).read_file(f"/Project+/pf/info/costumeslots/{masq:02d}.masq")
    n = 0
    while n * 2 < len(data) and data[n * 2] != 0x0C:
        n += 1
    return n


@pytest.mark.parametrize("fighter", list(FIGHTERS))
def test_extra_slots_on_the_css(dolphin: Callable[..., DolphinInstance], gpu_backend: str, fighter: str) -> None:
    ART.mkdir(parents=True, exist_ok=True)
    cfg = InstanceConfig(cpu_thread=True, video_backend=gpu_backend, dolphin_ini={"DSP": {"Volume": 0}})
    inst = dolphin(f"skinlib-{fighter}", config=cfg, client_timeout=60.0)
    d = inst.create()
    card = d / "Wii" / "sd.raw"
    stock = _masq_count(card, FIGHTERS[fighter][2])
    pack = os.environ.get("PPHARNESS_SKIN_PACK")
    skins = [Path(pack)] if pack else _skins_from_card(card, ART, fighter)
    overlay = ART / f"{fighter}.overlay"
    report = _overlay(card, overlay, skins)
    print(report)
    (ART / f"overlay-{fighter}.txt").write_text(report)
    placed = [line for line in report.splitlines() if " -> slot " in line]
    assert placed, report
    last_slot = stock + len(placed) - 1
    last_file = int(placed[-1].split(" file ")[1].split()[0])
    _give(inst, card, overlay)
    inst.launch()
    c = inst.connect()
    st = c.wait_state("running", timeout=120)
    c.wait_frame(st.frame + 300, timeout_ms=120000)
    B.boot_to_css(c, 0)
    B.wait_css_ready(c, [0, 1])
    B.css_pick_character(c, 0, B.CSS_ID[fighter])

    def costume() -> int:
        area = B.read_css_area(c.read_mem, 0)
        assert area is not None
        return struct.unpack(">I", c.read_mem(area.area + AREA_COSTUME, 4))[0]

    seen = [costume()]
    # X goes on through the costumes: past P+'s own to the skins, then back to the first.
    for _ in range(stock + len(placed) + 1):
        B.tap(c, 0, ["X"], hold=3, release=12)
        seen.append(costume())
        if seen[-1] >= stock:
            c.screenshot(str(ART / f"{fighter}-css-slot-{seen[-1]:02d}.png"))
    print("CSS costumes seen:", seen)
    assert set(range(stock, last_slot + 1)) <= set(seen), seen
    assert seen[-1] < stock, f"the CSS did not wrap around after the last skin: {seen}"
    # On round to the last skin.
    for _ in range(last_slot + 1):
        if costume() == last_slot:
            break
        B.tap(c, 0, ["X"], hold=3, release=12)
    assert costume() == last_slot, (costume(), last_slot)
    B.css_pick_character(c, 1, B.CSS_ID[FIGHTERS[fighter][3]])
    B.css_start(c, 0)
    B.sss_pick_stage(c, B.STAGE_KIND["battlefield"], 0)
    B.wait_match_start(c)
    c.wait_frame(c.status().frame + 120, timeout_ms=60000)
    shot = ART / f"{fighter}-match.png"
    c.screenshot(str(shot))
    mm = struct.unpack(">I", c.read_mem(struct.unpack(">I", c.read_mem(0x805A00E0, 4))[0] + 0x08, 4))[0]
    file_no = c.read_mem(mm + MM_PLAYERS + 5, 1)[0]
    print("port 1's costume file number in the match:", file_no)
    assert file_no == last_file, (file_no, last_file)
    players = B.read_players(c.read_mem)
    assert any(p.port == 0 and p.x is not None for p in players), players
    if not pack:
        plain = (_plain(shot, BP), _plain(shot, STC))
        print("of the HUD in the skin's battle portrait's and stock icon's colours:", plain)
        assert plain[0] > 0.004 and plain[1] > 0.0005, plain


@pytest.mark.parametrize("case", list(HATS))
def test_a_skin_and_kirbys_hats(dolphin: Callable[..., DolphinInstance], gpu_backend: str, case: str) -> None:
    """A match loads with a Kirby skin and the fighters whose hats go by Kirby's costume (bug report #1077: it
    waited for good on FitKirbyDonkey50.pac), and with a skin of one of them and a plain Kirby."""
    fighter, others = HATS[case]
    ART.mkdir(parents=True, exist_ok=True)
    cfg = InstanceConfig(cpu_thread=True, video_backend=gpu_backend, standard_controllers=(0, 1, 2, 3),
                         dolphin_ini={"DSP": {"Volume": 0}})
    inst = dolphin(f"skinhats-{case}", config=cfg, client_timeout=60.0)
    card = inst.create() / "Wii" / "sd.raw"
    stock = _masq_count(card, COPIED[fighter][2])
    overlay = ART / f"hats-{case}.overlay"
    print(_overlay(card, overlay, _skins_from_card(card, ART, fighter)))
    _give(inst, card, overlay)
    inst.launch()
    c = inst.connect()
    st = c.wait_state("running", timeout=120)
    c.wait_frame(st.frame + 300, timeout_ms=120000)
    B.boot_to_css(c, 0)
    B.wait_css_ready(c, [0, 1])
    B.css_pick_character(c, 0, B.CSS_ID[fighter])

    def costume() -> int:
        area = B.read_css_area(c.read_mem, 0)
        assert area is not None
        return struct.unpack(">I", c.read_mem(area.area + AREA_COSTUME, 4))[0]

    for _ in range(stock + 2):
        if costume() == stock:
            break
        B.tap(c, 0, ["X"], hold=3, release=12)
    assert costume() == stock
    for port, other in enumerate(others, 1):
        B.css_pick_character(c, port, B.CSS_ID[other])
    B.css_start(c, 0)
    B.sss_pick_stage(c, B.STAGE_KIND["battlefield"], 0)
    B.wait_match_start(c)
    c.wait_frame(c.status().frame + 120, timeout_ms=60000)
    c.screenshot(str(ART / f"hats-{case}.png"))
    assert sum(p.x is not None for p in B.read_players(c.read_mem)) == 1 + len(others)
