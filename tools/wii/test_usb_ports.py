"""What a Wii's problem report says of its USB ports (wii/app/usb_ports.h), from made-up registers in both byte orders.
python -m pytest tools/wii/test_usb_ports.py   Needs g++, on Windows WSL's (BENCH_WSL, as tools/wii/bench.py)."""
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SOURCE = r'''
#include <assert.h>
#include <string.h>
#include <map>
#include "usb_ports.h"
int main() {
    using Map=std::map<uint32_t,uint32_t>;
    auto is=[](const Map& m,bool turned,const char* want) {
        char out[200];
        usbports::say([&](uint32_t at) { auto i=m.find(at); const uint32_t v=i==m.end()?0:i->second; return turned?__builtin_bswap32(v):v; },out,sizeof out);
        if(strcmp(out,want)) { fprintf(stderr,"%s\n",out); assert(0); }
    };
    // A drive in port 1, a GameCube adapter in port 0.
    const Map both{{0,0x01000010},{4,2},{0x54,0x3000},{0x58,0x1005},{0x10000,0x10},{0x10048,2},{0x10054,0x103},{0x10058,0x100}};
    for(bool turned:{false,true}) {
        is(both,turned,"port 0 slow (3000 103), port 1 fast (1005 100)");
        is({{0,0x01000010},{4,2},{0x54,0x1005}},turned,"port 0 fast (1005 0), port 1 empty (0 0)");
        is({{0x10000,0x10},{0x10048,2},{0x10058,0x101}},turned,"port 0 empty (0 0), port 1 slow (0 101)");
    }
    is({},false,"can't be read (00000000 00000000)");
    is({{0,0xffffffff},{0x10000,0xffffffff}},false,"can't be read (ffffffff ffffffff)");
    char small[20];
    usbports::say([&](uint32_t at) { auto i=both.find(at); return i==both.end()?0u:i->second; },small,sizeof small);
    assert(strlen(small)==19);
}
'''


def test_ports(tmp_path: Path) -> None:
    (tmp_path / "ports.cpp").write_text(SOURCE)
    build = 'g++ -std=gnu++17 -Wall -fsanitize=address,undefined -I"$1" ports.cpp -o "$2" && "$2"'
    if sys.platform == "win32":
        def unix(p: Path) -> str:
            return "/mnt/" + p.drive[0].lower() + p.as_posix()[2:]
        command = ["wsl", "-d", os.environ.get("BENCH_WSL", "Arch"), "--cd", unix(tmp_path), "-e", "bash", "-c", build, "-",
                   unix(ROOT / "wii/app"), f"/tmp/bo-ports-{os.getpid()}"]
    else:
        command = ["bash", "-c", build, "-", str(ROOT / "wii/app"), str(tmp_path / "ports")]
    run = subprocess.run(command, cwd=tmp_path, capture_output=True)
    assert run.returncode == 0, run.stderr.decode(errors="replace")[-3000:]
