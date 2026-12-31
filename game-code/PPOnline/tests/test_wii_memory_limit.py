"""A Wii game reads MEM2 only up to 0x93400000; above it is the system's and a read stops the game. Upstream's pointer checks allow
0x94000000, which the PC client's emulator can always read (crash in the rules menu, RulesPages::chrOf, 2026-12-20). After taking a new
upstream version this fails until the limit is lowered again."""
import re
from pathlib import Path
# unpack.cpp is left alone: it only tests the addresses in the game's own heap table (limit 0x93600000).
root=Path(__file__).resolve().parents[1]
# Only skip sources explicitly filtered out of the native Wii build.
make=(root/"Makefile").read_text()
pc_only=set(re.search(r"^PC_ONLY\s*:=\s*\$\(if \$\(filter 1,\$\(WII_NATIVE\)\),([^)]*)\)",make,re.M)[1].split())
assert "$(PC_ONLY)" in next(line for line in make.splitlines() if line.startswith("CPPFILES") and "filter-out" in line)
bad=[f"{f.relative_to(root)}:{i}" for f in [*root.glob("source/**/*.cpp"),*root.glob("include/**/*.h")] for i,l in enumerate(f.read_text(encoding="utf8",errors="replace").splitlines(),1)
     if not (f.parent==root/"source" and f.name in pc_only) and f.name!="unpack.cpp" and re.search(r"<=?\s*0x9(?:3[4-9a-fA-F]|[4-9a-fA-F])[0-9a-fA-F]{5}",l) and not re.search(r"<=?\s*0x93400000",l)]
assert not bad,"above the game's memory: "+", ".join(bad)
print("PASS no pointer check reaches past 0x93400000")
