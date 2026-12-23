"""Writes the launcher's list of Project+'s own costume files (docs/design/pplus-versions.md §5):
the skin library checks skins against these, and another tool may have replaced one on the card.

    python tools/pplus_packs/stock_costumes.py <releases/vX.Y.Z.json of make_packs.py>
"""

import json
import re
import sys
from pathlib import Path

OUT = Path(__file__).parents[2] / "launcher/src-tauri/crates/skins/src/stock_costumes.txt"

manifest = json.loads(Path(sys.argv[1]).read_text("utf-8"))
lines = []
for f in manifest["files"]:
    m = re.fullmatch(r"/Project\+/pf/fighter/([^/]+/Fit[^/]+\d\d\.pac)", f["path"], re.I)
    if m:
        lines.append(f"{m[1].lower()} {f['sha256'][:16]}")
OUT.write_text("\n".join([manifest["release"], *sorted(lines)]) + "\n", "utf-8", newline="\n")
print(f"{manifest['release']}: {len(lines)} costumes in {OUT}")
