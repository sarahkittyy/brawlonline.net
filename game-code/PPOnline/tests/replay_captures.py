"""Run from PPOnline. Pass one or more local mixed-game evidence directories."""
from pathlib import Path
import subprocess
import sys
import tempfile
from mixed_trace import pad_checks

if __name__=="__main__":
    if len(sys.argv)<2:
        raise SystemExit("supply at least one evidence directory")
    with tempfile.TemporaryDirectory() as root:
        exe=Path(root)/"replay.exe"
        data=Path(root)/"pads"
        subprocess.run(["g++","-std=c++17","-O2","-Iinclude","tests/rollback_capture.cpp",
                        "source/wii/rollback.cpp","source/wii/prediction.cpp","-o",exe],check=True)
        for path in sys.argv[1:]:
            result=pad_checks(Path(path),data)
            if result["firstMismatch"] is not None or result["compared"]<360:
                raise ValueError("unverified controller capture")
            subprocess.run([exe,data],check=True)
