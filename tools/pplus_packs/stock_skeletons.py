"""Writes the launcher's file of Project+'s own costumes and their bones (docs/design/pplus-versions.md §5,
skins-library.md §4.3): costumes another tool changed on a card are put right with it for online play.

    python tools/pplus_packs/stock_skeletons.py <releases/vX.Y.Z.json of make_packs.py> <that release's stock card>
"""

import json
import lzma
import subprocess
import sys
import tempfile
from pathlib import Path

TAURI = Path(__file__).parents[2] / "launcher/src-tauri"
OUT = TAURI / "crates/skins/src/stock_skeletons.lzma"

manifest = json.loads(Path(sys.argv[1]).read_text("utf-8"))
shas = {f["path"].lower(): f["sha256"][:16] for f in manifest["files"]}
with tempfile.TemporaryDirectory() as tmp:
    raw_file = Path(tmp) / "tables"
    card = str(Path(sys.argv[2]).resolve())
    subprocess.run(["cargo", "run", "--release", "-p", "ppo-skins", "--example", "stock_skeletons", "--", card, str(raw_file)],
                   cwd=TAURI, check=True)
    raw = raw_file.read_bytes()
index = json.loads(raw[4:4 + int.from_bytes(raw[:4], "big")])
assert index["codeset"] == shas["/project+/netplay.gct"], "another release's card"
changed = [name for name, (sha, _) in index["costumes"].items() if shas.get(f"/project+/pf/fighter/{name}") != sha]
assert not changed, f"not the release's: {changed[:10]}"
OUT.write_bytes(lzma.compress(raw, format=lzma.FORMAT_ALONE, preset=9 | lzma.PRESET_EXTREME))
print(f"{manifest['release']}: {len(index['costumes'])} costumes, {len(index['skeletons'])} skeletons, {OUT.stat().st_size} bytes")
