"""The zip of a bug report from the Wii's app (wii/app/report_zip.h) opens, with every file whole.
python -m pytest tools/wii/test_bug_report.py   Needs g++, on Windows WSL's (BENCH_WSL, as tools/wii/bench.py)."""
import io
import os
import subprocess
import sys
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SOURCE = r'''
#include <assert.h>
#include <stdlib.h>
#include "report_zip.h"
int main() {
    static unsigned char out[6000];
    memset(out,0xee,sizeof out);
    report::Zip zip(out,5000);
    unsigned room;
    unsigned char* to=zip.space(room);                                   // read straight to its place, as from the card
    for(unsigned i=0;i<1000;++i) to[i]=(unsigned char)(i*7);
    assert(zip.add("a.bin",to,1000) && zip.add("card.txt",(const unsigned char*)"hello\r\n",7));
    to=zip.space(room);
    assert(room>3000 && room<4000 && !zip.add("big.bin",to,room+1));     // what does not fit is left out, the rest stays whole
    memset(to,'x',room);
    assert(zip.add("full.bin",to,room) && !zip.add("more.bin",to,1));
    const unsigned n=zip.finish();
    assert(n<=5000);
    for(unsigned i=5000;i<sizeof out;++i) assert(out[i]==0xee);
    fwrite(out,1,n,stdout);
}
'''


def test_zip(tmp_path: Path) -> None:
    (tmp_path / "zip.cpp").write_text(SOURCE)
    build = 'g++ -std=gnu++17 -Wall -fsanitize=address,undefined -I"$1" zip.cpp -o "$2" && "$2"'
    if sys.platform == "win32":
        def unix(p: Path) -> str:
            return "/mnt/" + p.drive[0].lower() + p.as_posix()[2:]
        command = ["wsl", "-d", os.environ.get("BENCH_WSL", "Arch"), "--cd", unix(tmp_path), "-e", "bash", "-c", build, "-",
                   unix(ROOT / "wii/app"), f"/tmp/bo-zip-{os.getpid()}"]
    else:
        command = ["bash", "-c", build, "-", str(ROOT / "wii/app"), str(tmp_path / "zip")]
    run = subprocess.run(command, cwd=tmp_path, capture_output=True)
    assert run.returncode == 0, run.stderr.decode(errors="replace")[-3000:]
    with zipfile.ZipFile(io.BytesIO(run.stdout)) as z:
        assert z.testzip() is None
        assert z.namelist() == ["a.bin", "card.txt", "full.bin"]
        assert z.read("a.bin") == bytes(i * 7 & 255 for i in range(1000)) and z.read("card.txt") == b"hello\r\n"
        assert set(z.read("full.bin")) == {ord("x")}
