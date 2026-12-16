"""The Gecko codesets on a game's SD card (docs/design/sd-only-mods.md), as the launcher finds them
(launcher/src-tauri/crates/dolphin_mods/src/card_codes.rs): what Dolphin's CardCodes installs at boot when a game
has no launcher.

    python tools/sdcard/card_codes.py <sd.raw> [--game RSBE01] [--extract DIR [--pick N]]

prints the codesets found (JSON); --extract copies one's .gct and config out of the card, the files
Dolphin's `Dolphin.Core.CardCodes` / `Dolphin.Core.CardCodesConfig` take.
"""
from __future__ import annotations

import argparse
import json
import sys
from dataclasses import asdict, dataclass
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from fat32 import Fat32, open_image  # noqa: E402

# Folders a mod's codes are never in (homebrew, Gecko OS's own, the Wii's).
NOT_MOD_FOLDERS = {"apps", "codes", "config", "private", "wad", "wads", "riivolution"}
CONFIG_NAMES = ("gc.txt", "gameconfig.txt")
ROOT_CONFIGS = ("/gameconfig.txt", "/codes/gameconfig.txt", "/config/gameconfig.txt")


@dataclass
class Codeset:
    gct: str
    config: str | None


def _files(img: Fat32, folder: str) -> dict[str, tuple[str, bool]]:
    """A folder's entries by lower-case name: (path, is a folder)."""
    if folder == "/":
        first = img.root_cluster
    else:
        entry = img.lookup(folder)
        if entry is None or not entry.is_dir:
            return {}
        first = entry.first_cluster
    out = {}
    for e in img.list_dir(first):
        if e.name in (".", ".."):
            continue
        out[e.name.lower()] = (folder.rstrip("/") + "/" + e.name, e.is_dir)
    return out


def find_codesets(img: Fat32, game_id: str = "RSBE01") -> list[Codeset]:
    """A mod folder's netplay codes first (NETPLAY.GCT, else <ID>.GCT, with its gc.txt), folders in
    name order; then Gecko OS's /codes/<ID>.gct with the card's gameconfig.txt."""
    root = _files(img, "/")
    root_config = next((p for p in ROOT_CONFIGS if img.lookup(p) is not None), None)
    out: list[Codeset] = []
    for name in sorted(root):
        path, is_dir = root[name]
        if not is_dir or name in NOT_MOD_FOLDERS:
            continue
        files = _files(img, path)
        gct = files.get("netplay.gct") or files.get(f"{game_id.lower()}.gct")
        if not gct or gct[1]:
            continue
        config = next((files[c][0] for c in CONFIG_NAMES if c in files and not files[c][1]), root_config)
        out.append(Codeset(gct[0], config))
    codes = _files(img, "/codes")
    gct = codes.get(f"{game_id.lower()}.gct")
    if gct and not gct[1]:
        out.append(Codeset(gct[0], root_config))
    return out


def extract(img: Fat32, codeset: Codeset, out_dir: Path) -> tuple[Path, Path | None]:
    """The codeset's files, as Dolphin reads them: <out>/card.gct and <out>/card-config.txt."""
    out_dir.mkdir(parents=True, exist_ok=True)
    gct = out_dir / "card.gct"
    gct.write_bytes(img.read_file(codeset.gct))
    config = None
    if codeset.config:
        config = out_dir / "card-config.txt"
        config.write_bytes(img.read_file(codeset.config))
    return gct, config


HOMEBREW = ("apps", "boot.elf", "boot.dol")


def _erase(img: Fat32, entry) -> int:
    """Frees an entry's clusters (a folder's contents first) with zeros written over them; its bytes freed."""
    freed = 0
    if entry.is_dir:
        for child in img.list_dir(entry.first_cluster):
            if child.name not in (".", ".."):
                freed += _erase(img, child)
    if entry.first_cluster >= 2:
        zero = bytes(img.cluster_size)
        for c in img.chain(entry.first_cluster):
            img._write(img.cluster_offset(c), zero)
            freed += img.cluster_size
        img._free_chain(entry.first_cluster)
    for off in entry.slot_offsets:
        img._write(off, b"\xe5")
    return freed


def strip_homebrew(img: Fat32) -> list[str]:
    """Takes the Homebrew Channel's apps (`/apps`: Gecko OS, USB Loader GX, a launcher's boot.elf) and a root
    boot.elf / boot.dol (Gecko OS's) off a card the catalog publishes (docs/design/sd-only-mods.md): the game runs
    without them, and we don't redistribute them. Their clusters are zeroed, so the pack holds none of their bytes."""
    gone = []
    for e in img.list_dir(img.root_cluster):
        if e.name.lower() in HOMEBREW:
            freed = _erase(img, e)
            gone.append(f"/{e.name} ({freed / 1e6:.1f} MB)")
    img.flush()
    return gone


def dolphin_config_args(gct: Path, config: Path | None) -> list[str]:
    out = [f"Dolphin.Core.CardCodes={gct}"]
    if config:
        out.append(f"Dolphin.Core.CardCodesConfig={config}")
    return out


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("card")
    ap.add_argument("--game", default="RSBE01")
    ap.add_argument("--extract", type=Path)
    ap.add_argument("--pick", type=int, default=0)
    a = ap.parse_args()
    img = open_image(a.card)
    sets = find_codesets(img, a.game)
    print(json.dumps([asdict(s) for s in sets], indent=1))
    if a.extract:
        if not sets:
            print("no codes on the card", file=sys.stderr)
            return 1
        gct, config = extract(img, sets[a.pick], a.extract)
        print(json.dumps(dolphin_config_args(gct, config)))
    return 0


if __name__ == "__main__":
    sys.exit(main())
