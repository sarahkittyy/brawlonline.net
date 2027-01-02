"""Everything on one USB drive (wii/app/usb_only.h): the loader the app makes from Project+'s, and the way back to an SD
card. Project+'s own loader.dol isn't in this repo: a made-up file stands in for it, with the hashes to go with it.
python -m pytest tools/wii/test_usb_only.py   Needs g++, on Windows WSL's (BENCH_WSL, as tools/wii/bench.py)."""
import hashlib
import os
import random
import re
import shutil
import subprocess
import sys

import pytest

from test_app_update import ROOT, SOURCE, linux

# The card, the files and the checks of test_app_update.py; only its tests are others.
MAIN = SOURCE[:SOURCE.index('#include "install.h"')] + r'''
#include "install.h"
#include "game.h"
#include "usb_only.h"
#define GCT "sd:/Project+/RSBE01.GCT"
static std::string sha(const char* path) {
    Byte d[32]; if(!digestOf(path,d)) return "-";
    std::string s; char x[3]; for(Byte b:d) { snprintf(x,3,"%02x",b); s+=x; } return s;
}
static void copy(const char* a,const char* b) { if(system((std::string("cp '")+a+"' '"+b+"'").c_str())) abort(); }
static void fresh() {
    renames=-1; cut=false; known::forget();
    if(system("rm -rf ./* && mkdir -p sd:/Project+/pf/plugins sd:/Project+/pf/system sd:/apps/project+ sd:/apps/brawl-wii-check")) abort();
    copy("../loader.dol",usbonly::source); copy("../stock.gct",GCT); writeExact(usbonly::pack,(const Byte*)"x",1);
}
int main() {
    const std::string stock=sha("../loader.dol"),usb=sha("../usb.dol"),codes=sha("../stock.gct");
    fresh(); usbAsSd=true;
    assert(!usbonly::setUp(false) && !exists(usbonly::own));           // SD was picked
    assert(usbonly::setUp(true) && sha(usbonly::own)==usb && sha(usbonly::source)==stock && !exists(usbonly::fresh));
    assert(restoreUsbGct() && same(GCT,usbGctSha) && sha("sd:/Project+/RSBE01.lab")==codes);
    assert(!usbonly::setUp(true) && !restoreUsbGct() && compatible());  // once
    copy("../stock.gct",GCT); known::forget();                          // Make SD card once more: Project+'s codes are back
    assert(!usbonly::setUp(true) && restoreUsbGct() && compatible());
    writeExact(usbonly::own,(const Byte*)"half",4); known::forget();    // a damaged one
    assert(usbonly::setUp(true) && sha(usbonly::own)==usb);

    usbAsSd=false;                                                      // the same files on an SD card
    known::forget(); assert(!usbonly::setUp(true));
    renames=0; assert(!usbonly::leave() && exists(usbonly::own)); renames=-1; known::forget();   // later it can
    assert(usbonly::leave() && !exists(usbonly::own) && sha(GCT)==codes && !usbonly::leave());
    fresh(); usbAsSd=true; assert(usbonly::setUp(true) && restoreUsbGct()); usbAsSd=false; known::forget();
    assert(usbonly::leave() && !exists(usbonly::own) && sha(GCT)==codes);
    copy("../loader.dol",usbonly::own); known::forget();                // Project+'s own there: not touched
    assert(!usbonly::leave() && sha(usbonly::own)==stock);

    fresh(); usbAsSd=true; remove(usbonly::pack); assert(!usbonly::setUp(true) && !usbonly::issue);   // Brawl alone
    fresh(); writeExact(usbonly::source,(const Byte*)"other",5);
    assert(!usbonly::setUp(true) && strstr(usbonly::issue,"v3.2.1") && !exists(usbonly::own));
    fresh(); renames=0;
    assert(!usbonly::setUp(true) && strstr(usbonly::issue,"free space") && !exists(usbonly::own) && !exists(usbonly::fresh));
    puts("ok");
}
'''


def numbers(text, name):
    body = re.search(name + r"\[\]=\{(.*?)\};", text, re.S)[1]
    return bytes(int(n, 0) for n in re.findall(r"0x[0-9a-f]+|\d+", body))


def test_usb_only(tmp_path):
    shell = ["wsl", "-d", os.environ.get("BENCH_WSL", "Arch"), "bash"] if sys.platform == "win32" else ["bash"]
    if not shutil.which(shell[0]) or subprocess.run([*shell, "-c", "command -v g++"], capture_output=True).returncode:
        pytest.skip("no g++")
    app = ROOT / "wii/app"
    usb_only, game = (app / "usb_only.h").read_text(encoding="utf-8"), (app / "game.h").read_text(encoding="utf-8")
    stock = random.Random(1).randbytes(2460032)
    usb = bytearray(stock)
    parts = re.findall(r"\{0x([0-9a-f]+),sizeof", usb_only)
    for at in parts:
        part = numbers(usb_only, "at" + at)
        usb[int(at, 16):int(at, 16) + len(part)] = part
    assert len(parts) == 9 and len(usb) == len(stock)
    for name, data in (("loader321", stock), ("loaderUsb", usb)):
        digest = ",".join(str(b) for b in hashlib.sha256(data).digest())
        game, n = re.subn(name + r"\[\]=\{.*?\};", f"{name}[]={{{digest}}};", game, flags=re.S)
        assert n == 1
    (tmp_path / "game.h").write_text(game, encoding="utf-8", newline="\n")
    (tmp_path / "loader.dol").write_bytes(stock)
    (tmp_path / "usb.dol").write_bytes(usb)
    prefix = numbers((app / "usb_gct_prefix.h").read_text(), "usbGctCodes")
    codes = bytearray(prefix + bytes([0xF0]) + bytes(7))
    for at, four in re.findall(r"\{(\d+),\{((?:0x[0-9a-f]{2},?){4})\}\}", usb_only):
        codes[int(at):int(at) + 4] = bytes(int(b, 16) for b in four.split(","))
    (tmp_path / "stock.gct").write_bytes(codes)      # (the app has the real one's hash)
    (tmp_path / "t.cpp").write_text(MAIN, newline="\n")
    tls = linux(ROOT / "dolphin/Externals/mbedtls")
    (tmp_path / "run.sh").write_text(f'''set -e; d=$(mktemp -d); trap 'rm -rf "$d"' EXIT; mkdir "$d/card"
cp "{linux(tmp_path)}"/{{loader.dol,usb.dol,stock.gct}} "$d/"
g++ -std=gnu++17 -O1 -g -fsanitize=address,undefined -fpermissive -w -I"{linux(tmp_path)}" -I"{linux(app)}" -I"{tls}/include" \\
  "{linux(tmp_path)}/t.cpp" "{tls}/library/sha256.c" "{tls}/library/platform_util.c" -o "$d/t"
cd "$d/card"; mkdir sd:; "$d/t"
''', newline="\n")
    done = subprocess.run([*shell, linux(tmp_path / "run.sh")], capture_output=True, text=True)
    assert done.returncode == 0 and "ok" in done.stdout, done.stdout + done.stderr
