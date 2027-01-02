"""Which names of a Brawl image Project+'s loader finds by itself (wii/app/media.h, layout), and what the app says of the rest.
The loader's answers were read from its own log (-debug=1) in Dolphin, 2027-01-02, bug report #1287.
python -m pytest tools/wii/test_brawl_names.py   Needs g++, on Windows WSL's (BENCH_WSL, as tools/wii/bench.py)."""
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SOURCE = r'''
#include <assert.h>
#include <string>
#include "media.h"
int main() {
    using media::layout;
    for(const std::string drive:{"usb:/","sd:/","card:/"}) {
        for(const char* name:{"wbfs/RSBE01/RSBE01.wbfs","wbfs/Super Smash Bros. Brawl [RSBE01]/RSBE01.wbfs","wbfs/RSBE01_Brawl/RSBE01.wbfs",
                              "wbfs/RSBE01.wbfs","wbfs/Brawl [RSBE01].wbfs"}) assert(layout((drive+name).c_str()));
        for(const char* name:{"wbfs/RSBE01/brawl.wbfs","wbfs/brawl.wbfs","wbfs/Brawl/RSBE01.wbfs","wbfs/Brawl [RSBE01]/Brawl [RSBE01].wbfs",
                              "games/RSBE01/RSBE01.wbfs","RSBE01.wbfs","wbfs/RSBE01/RSBE01.iso"}) assert(!layout((drive+name).c_str()));
        assert(layout((drive+"wbfs/RSBE01/RSBE01.iso").c_str(),false));
    }
    if(system("mkdir -p usb: && touch usb:/a.wbfs usb:/a.wbf1 usb:/b.wbfs")) return 1;
    assert(!strcmp(media::rename("usb:/a.wbfs",true,false),"Rename Brawl to wbfs/RSBE01/RSBE01.wbfs + .wbf1 on the USB drive."));
    assert(!strcmp(media::rename("usb:/b.wbfs",true,false),"Rename Brawl to wbfs/RSBE01/RSBE01.wbfs on the USB drive."));
    assert(!strcmp(media::rename("sd:/c.iso",false,true),"Rename Brawl to wbfs/RSBE01/RSBE01.iso on the SD card."));
    // An entry the drive lists and then says nothing about (bug #1298), here a link to nowhere: not "no Brawl".
    media::Scan scan;
    if(system("mkdir -p dead/wbfs good/wbfs/RSBE01 && ln -s nowhere dead/wbfs/RSBE01")) return 1;
    assert(media::find("dead",scan)==media::Unknown && !scan.copies && !strcmp(scan.lost,"dead/wbfs/RSBE01"));
    assert(!strcmp(scan.none(false),"Part of the USB drive can't be read. Try another USB drive."));
    char line[480];
    scan.about(line,sizeof line,media::Unknown);
    assert(strstr(line,", no answer about dead/wbfs/RSBE01"));
    assert(media::find("good",scan)==media::Missing && !scan.lost[0]);
    assert(!strcmp(scan.none(false),"No Brawl in the USB drive's wbfs folder."));
    // No drive at all is none that fails.
    media::find("absent",scan);
    assert(scan.unavailable && !scan.lost[0]);
}
'''


def test_names(tmp_path: Path) -> None:
    (tmp_path / "names.cpp").write_text(SOURCE)
    # In a folder of Linux's own: "usb:" is no name for one on Windows' drives.
    build = 'd=$(mktemp -d); cp "$2/names.cpp" $d; cd $d; g++ -std=gnu++17 -w -fsanitize=address,undefined -I"$1" names.cpp -o names'
    build += " && ./names; r=$?; rm -rf $d; exit $r"
    if sys.platform == "win32":
        def unix(p: Path) -> str:
            return "/mnt/" + p.drive[0].lower() + p.as_posix()[2:]
        command = ["wsl", "-d", os.environ.get("BENCH_WSL", "Arch"), "-e", "bash", "-c", build, "-", unix(ROOT / "wii/app"), unix(tmp_path)]
    else:
        command = ["bash", "-c", build, "-", str(ROOT / "wii/app"), str(tmp_path)]
    run = subprocess.run(command, capture_output=True)
    assert run.returncode == 0, run.stderr.decode(errors="replace")[-3000:]
