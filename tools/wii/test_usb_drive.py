"""The USB drive that stops answering after it was mounted (wii/app/usb_drive.h, anew; bug report #1298), on a made-up console.
python -m pytest tools/wii/test_usb_drive.py   Needs g++, on Windows WSL's (BENCH_WSL, as tools/wii/bench.py)."""
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SOURCE = r'''
#include <cassert>
#include <cstdint>
#include <cstdio>
#include <cstring>
typedef uint8_t u8; typedef uint16_t u16; typedef uint32_t u32; typedef uint64_t u64; typedef int32_t s32;
struct usb_device_entry { s32 device_id; u16 vid,pid; u32 token; };
// What is plugged in, whether it is stuck until it is let go of, whether it is broken for good.
static u16 plugged=0;
static bool stuck=false,broken=false,there=false;
static int opens=0;
static u64 now=100000;
static u64 gettime() { return now; }
static u64 ticks_to_millisecs(u64 t) { return t; }
static int FindDevice(const char*) { return there?3:-1; }
static s32 USB_GetDeviceList(usb_device_entry* list,u8,u8,u8* n) { *n=0; if(plugged) list[(*n)++]={2,plugged,7,0}; return 0; }
static struct {
    bool shutdown() { stuck=false; return true; }
    bool isInserted() { return plugged && !stuck && !broken; }
    bool readSectors(unsigned,int,void* to) { if(!isInserted()) return false; memset(to,0,512); return true; }
} __io_usbstorage;
static u32 __io_usbstorage_sector_size=512;
// As libfat: a name that is mounted already stays as it is.
static bool fatMountSimple(const char*,void*) { if(there) return true; ++opens; return there=__io_usbstorage.isInserted(); }
static void fatUnmount(const char*) { there=false; }
#include "usb_drive.h"
int main() {
    using namespace usbdrive;
    assert(!anew() && !opens);                       // no drive: nothing to open
    plugged=0x0951; look();
    assert(state==Mounted && opens==1);
    stuck=true;
    assert(anew() && opens==2 && !stuck);            // let go of, and there again
    stuck=true;
    assert(!anew() && opens==2);                     // once for a set of devices
    plugged=0x1058; broken=true;
    assert(!anew() && state==Waiting && issue());    // another drive, dead: said so
    assert(!mounted());
}
'''


def test_drive_opened_anew(tmp_path: Path) -> None:
    (tmp_path / "drive.cpp").write_text(SOURCE)
    for name in ("ogc/usb.h", "sys/iosupport.h"):
        (tmp_path / name).parent.mkdir(exist_ok=True)
        (tmp_path / name).write_text("")
    build = 'd=$(mktemp -d); g++ -std=gnu++20 -w -fsanitize=address,undefined -I"$2" -I"$1" "$2/drive.cpp" -o $d/t'
    build += " && $d/t; r=$?; rm -rf $d; exit $r"
    if sys.platform == "win32":
        def unix(p: Path) -> str:
            return "/mnt/" + p.drive[0].lower() + p.as_posix()[2:]
        command = ["wsl", "-d", os.environ.get("BENCH_WSL", "Arch"), "-e", "bash", "-c", build, "-", unix(ROOT / "wii/app"), unix(tmp_path)]
    else:
        command = ["bash", "-c", build, "-", str(ROOT / "wii/app"), str(tmp_path)]
    run = subprocess.run(command, capture_output=True)
    assert run.returncode == 0, run.stderr.decode(errors="replace")[-3000:]
