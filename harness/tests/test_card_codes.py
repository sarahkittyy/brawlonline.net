"""A mod that is only an SD card boots from the plain disc with the card's own Gecko codes
(Dolphin's CardCodes, docs/design/sd-only-mods.md): no launcher, no Gecko OS.

The cards are big and not in the repo: PPHARNESS_CARD_CODES_SD names one (default: the "Super
Smash Bros. Universe 3.0" card, Gecko OS's layout, /codes/rsbe01.gct + /gameconfig.txt, 8 GB), and
REX Raturdays' card from the launcher's catalog (its own launcher left out: /rex_/NETPLAY.GCT +
gc.txt). Either is skipped when it is not on this computer. The cards are opened with writes off.
"""
from __future__ import annotations

import os
import struct
import sys
import time
from pathlib import Path
from typing import Callable

import pytest

from ppharness.instance import DolphinInstance, InstanceConfig

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "sdcard"))
import card_codes  # noqa: E402
from fat32 import open_image  # noqa: E402

pytestmark = [pytest.mark.dolphin, pytest.mark.gpu]

APPDATA = Path(os.environ.get("APPDATA", ""))
CARDS = {
    "gecko-os-layout": Path(os.environ.get("PPHARNESS_CARD_CODES_SD", Path.home() / "Downloads" / "sd.raw")),
    "rex-no-launcher": APPDATA / "Brawl Online" / "netplay" / "games" / "rex-raturdays-te" / "sd.raw",
}
ISO = Path(os.environ.get("PPHARNESS_ISO", ROOT / "game" / "SSBB_NTSC.iso"))
ART = ROOT / "run" / "artifacts" / "card-codes"
SDHC_REFUSED = "SD card type is not memory"


MARKER_ADDRESS = 0x80002F00  # after the handler: Dolphin's own code list would be here, the card's is elsewhere
MARKER = 0xC0DEC0DE


@pytest.mark.parametrize("card,room_code", [(c, False) for c in sorted(CARDS)] + [("rex-no-launcher", True)])
def test_card_codes_boot(dolphin: Callable[..., DolphinInstance], tmp_path: Path, card: str, room_code: bool) -> None:
    """With `room_code`, Dolphin's own codes (a room's) on as well: they run after the card's, from its list."""
    sd = CARDS[card]
    if not sd.is_file() or sd.stat().st_size <= 2_097_152_000:
        pytest.skip(f"no big SD card at {sd}")
    if not ISO.is_file():
        pytest.skip(f"no Brawl disc at {ISO}")
    img = open_image(sd)
    sets = card_codes.find_codesets(img)
    if not sets:
        pytest.skip(f"{sd} has no codes")
    gct, config = card_codes.extract(img, sets[0], tmp_path)
    cfg = [f"Dolphin.General.WiiSDCardPath={sd}", "Dolphin.Core.WiiSDCard=True",
           "Dolphin.Core.WiiSDCardEnableFolderSync=False", "Dolphin.Core.WiiSDCardAllowWrites=False",
           *card_codes.dolphin_config_args(gct, config)]
    if room_code:
        cfg.append("Dolphin.Core.EnableCheats=True")
    config = InstanceConfig(cpu_thread=True, video_backend="D3D11", config_args=cfg)
    inst = dolphin(f"cardcodes-{card}{'-code' if room_code else ''}", config=config,
                   boot=str(ISO), connect_timeout=180, client_timeout=60.0, platform="win32")
    user = Path(inst.create())
    if room_code:
        (user / "GameSettings").mkdir(parents=True, exist_ok=True)
        code = f"{0x04000000 | (MARKER_ADDRESS & 0x01FFFFFF):08X} {MARKER:08X}"
        (user / "GameSettings" / "RSBE01.ini").write_text(
            "\n".join(["[Gecko]", "$Marker", code, "[Gecko_Enabled]", "$Marker", ""]))
    inst.launch()
    c = inst.connect()
    c.wait_state("running", timeout=120)
    c.wait_frame(c.status().frame + 900, timeout_ms=180000)
    ART.mkdir(parents=True, exist_ok=True)
    c.screenshot(ART / f"{card}.png")

    # The game was told its own IOS as the loaders tell it (36, revision 0xFFFF), on IOS 58's SDHC.
    version, revision = struct.unpack(">HH", c.read_mem(0x80003140, 4))
    assert (version, revision) == (36, 0xFFFF)
    # The handler is the card's, at 0x80001800, reading the config's list (lis/ori r15 at +0x104).
    lis, ori = struct.unpack(">II", c.read_mem(0x80001904, 8))
    list_start = (lis & 0xFFFF) << 16 | (ori & 0xFFFF)
    assert lis >> 16 == 0x3DE0 and ori >> 16 == 0x61EF
    assert c.read_mem(list_start, 8) == bytes.fromhex("00D0C0DE00D0C0DE")
    assert c.read_mem(list_start + 8, 8) == gct.read_bytes()[8:16]

    log = (Path(inst.user_dir) / "Logs" / "dolphin.log").read_text(encoding="utf-8", errors="replace")
    sd_reads = [ln for ln in log.splitlines() if "File Read  (SD): " in ln and "Open failed" not in ln]
    print(f"{card}: {sets[0]}, list at {list_start:08x}, {len(sd_reads)} files read from the card", flush=True)
    assert SDHC_REFUSED not in log
    marker = struct.unpack(">I", c.read_mem(MARKER_ADDRESS, 4))[0]
    assert marker == (MARKER if room_code else 0), hex(marker)
    assert len(sd_reads) > 20, "the mod's files were not read from the card"
