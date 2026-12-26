"""Differential test: the PC client's own step, team and placing rules (compiled from UPSTREAM, unchanged) against
source/wii/set_steps.cpp on random input. Needs WSL's g++ and upstream's core sources (BO_UPSTREAM_CORE)."""
import os,subprocess,tempfile
from pathlib import Path
core=Path(os.environ.get("BO_UPSTREAM_CORE","C:/BrawlLab/o64ref/core")); here=Path(__file__).parent
prefix=["wsl","--"] if os.name=="nt" else []
def w(p):
    p=Path(p).resolve()
    return "/mnt/"+p.drive[0].lower()+p.as_posix()[2:] if prefix else str(p)
src=(core/"src/Online/GameSetup.cpp").read_text(encoding="utf8"); i=src.index("const char* SetupErrorText(SetupError error)")
with tempfile.TemporaryDirectory() as d:
    d=Path(d); (d/"tail.cpp").write_text('#include <algorithm>\n#include "BrawlOnline/Online/GameSetup.h"\nnamespace Online::GameSetup\n{\n'+src[i:],encoding="utf8")
    cmd=["g++","-std=c++20","-O1","-w","-fsanitize=address,undefined","-fno-sanitize-recover=all","-include","algorithm","-include","array","-I"+w(here/"host/shim"),"-I"+w(core/"include"),"-I"+w(here/"../include"),w(here/"host/diff_steps.cpp"),w(d/"tail.cpp"),w(core/"src/Online/SetFormat.cpp"),
        *[w(here/"../source/wii"/f) for f in ("set_steps.cpp","game_ticket.cpp","rules.cpp","json.cpp")],"-o",w(d/"t")]
    subprocess.run(prefix+cmd,check=True); subprocess.run(prefix+[w(d/"t")],check=True)
