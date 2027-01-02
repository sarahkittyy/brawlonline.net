"""The zip of a bug report from the Wii's app (wii/app/report_zip.h) opens, with every file whole, and the report's text has
the game log's lines that matter.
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


EXCERPT = r'''
#include <assert.h>
#include "report_zip.h"
int main() {
    char out[400];
    const auto is=[&](const char* log,const char* want) { return report::excerpt(log,out,sizeof out) && !strcmp(out,want); };
    assert(is("Brawl Online 1\r\n5.0 fight on stage 1\r\n9.0 scene x\r\n9.5 CRASH 2 address 0\r\n  pc 1 lr 2\r\n",
              "Brawl Online 1\n9.5 CRASH 2 address 0\n  pc 1 lr 2"));
    assert(is("Brawl Online 1\r\n5.0 STANDS STILL: no\r\n  pc 1\r\n","Brawl Online 1\n5.0 STANDS STILL: no\n  pc 1"));
    assert(is("Brawl Online 1\r\n5.0 fight on stage 1\r\n6.0 fight over\r\n7.0 fight on stage 46, a\r\n",  // stopped altogether
              "Brawl Online 1\n7.0 fight on stage 46, a"));
    assert(is("CRASH at once","CRASH at once") && is("only","only"));
    assert(!report::excerpt("",out,sizeof out) && !report::excerpt("\r\n",out,sizeof out));
    static char big[5000];                                               // never more than fits, and its end without a fight
    strcpy(big,"first\r\n");
    for(unsigned i=7;i<4990;i+=10) memcpy(big+i,"2345678\r\n0",11);
    assert(report::excerpt(big,out,300) && strlen(out)==299 && !strncmp(out,"first\n02345678\n",15));
}
'''


def compiled(tmp_path: Path, source: str) -> bytes:
    """What the program says; it has to end well."""
    (tmp_path / "zip.cpp").write_text(source)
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
    return run.stdout


def test_log_lines(tmp_path: Path) -> None:
    compiled(tmp_path, EXCERPT)


def test_zip(tmp_path: Path) -> None:
    with zipfile.ZipFile(io.BytesIO(compiled(tmp_path, SOURCE))) as z:
        assert z.testzip() is None
        assert z.namelist() == ["a.bin", "card.txt", "full.bin"]
        assert z.read("a.bin") == bytes(i * 7 & 255 for i in range(1000)) and z.read("card.txt") == b"hello\r\n"
        assert set(z.read("full.bin")) == {ord("x")}
