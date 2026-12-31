"""The app's updates on the card (wii/app/install.h, game.h): whatever an earlier try left there, the next one works, and
one that fails leaves the app and the plugin as they were. python -m pytest tools/wii/test_app_update.py
Needs g++, on Windows WSL's (BENCH_WSL, as tools/wii/bench.py)."""
import os
import shutil
import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
SOURCE = r'''
#include <assert.h>
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <string>
#include <sys/stat.h>
#include <unistd.h>
#include <mbedtls/sha256.h>
using Byte=unsigned char;
static bool cut=false;                           // the card: writes past 100 bytes don't arrive
static int renames=-1;                           // how many renames still work (-1: all)
static int failingRename(const char* a,const char* b) { if(renames==0) return -1; if(renames>0) --renames; return ::rename(a,b); }
#define rename failingRename
static bool readExact(const char* path,Byte* out,unsigned n) {
    FILE* f=fopen(path,"rb"); if(!f) return false;
    bool ok=fread(out,1,n,f)==n && fgetc(f)==EOF; fclose(f); return ok;
}
static bool writeExact(const char* path,const Byte* data,unsigned n) {
    FILE* f=fopen(path,"wb"); if(!f) return false;
    const unsigned part=cut && n>100?100:n;
    fwrite(data,1,part,f); fclose(f); return part==n;
}
namespace wire {
constexpr unsigned Max=4096;
inline void store(Byte* p,uint32_t x) { p[0]=x>>24; p[1]=x>>16; p[2]=x>>8; p[3]=x; }
inline uint32_t load(const Byte* p) { return uint32_t(p[0])<<24|uint32_t(p[1])<<16|uint32_t(p[2])<<8|p[3]; }
// The signature stands in as the bytes' sum.
inline uint32_t total(const Byte* p,unsigned n) { uint32_t t=7; while(n--) t=t*31+*p++; return t; }
inline bool signedBuild(const Byte* r,unsigned n,unsigned current,bool=false) {
    return n>=64+256 && load(r+16)==n && load(r+4)>current && load(r+20)==total(r+84,n-64);
}
}
alignas(32) static Byte reply[wire::Max+52];
static const unsigned Build=5;
static bool usbAsSd=false;
#include "install.h"
#include "game.h"
static std::string text(const char* path) {
    FILE* f=fopen(path,"rb"); if(!f) return "-"; char b[600]; size_t n=fread(b,1,sizeof b,f); fclose(f);
    return std::string(b,n?1:0)+std::to_string(n);
}
static void put(const char* path,char c,unsigned n) { FILE* f=fopen(path,"wb"); while(n--) fputc(c,f); fclose(f); }
static void fresh() {
    renames=-1; cut=false;
    if(system("rm -rf ./* && mkdir -p sd:/Project+/pf/plugins")) abort();
    put("boot.dol",'o',300);
}
static const char* update(char c,unsigned number) {
    Byte data[400]; memset(data,c,sizeof data);
    return install::app(data,sizeof data,number,[&](const char* p) { Byte b[400]; return readExact(p,b,400) && !memcmp(b,data,400); },
        [](unsigned)->const char* { return cut?"Not enough SD space":nullptr; });
}
static unsigned package(char c,unsigned number,unsigned size=300) {
    memset(reply,0,sizeof reply); memcpy(reply,"BWR1",4); wire::store(reply+4,number); wire::store(reply+16,size+64);
    memset(reply+84,c,size); wire::store(reply+20,wire::total(reply+84,size));
    return size+64;
}
int main() {
    fresh();                                     // one after another
    assert(!update('a',6) && text("boot.dol")=="a400" && text("previous.dol")=="o300");
    assert(!update('b',7) && text("boot.dol")=="b400" && text("previous.dol")=="a400" && text("check-6.bak")=="-");
    Byte is[4]; assert(readExact("installed.bin",is,4) && wire::load(is)==7);
    assert(update('a',6) && text("boot.dol")=="b400");          // never back to an older one

    // What stopped every later update before: a backup of this build, half a download, a damaged number.
    fresh();
    put("previous.dol",'p',300); put("check-5.bak",'x',300); put("check-6.tmp",'x',17); put("installed.bin",'x',2);
    put("check-mine.txt",'m',5); put("check-4.bak.txt",'m',5);
    for(int i=0;i<40;++i) put(("check-"+std::to_string(100+i)+".bak").c_str(),'x',9);
    assert(!update('a',6) && text("boot.dol")=="a400" && text("previous.dol")=="o300");
    assert(text("check-5.bak")=="-" && text("check-6.tmp")=="-" && text("check-139.bak")=="-");
    assert(text("check-mine.txt")=="m5" && text("check-4.bak.txt")=="m5");

    fresh(); cut=true;                           // a full card
    assert(!strcmp(update('a',6),"Not enough SD space") && text("boot.dol")=="o300" && text("check-6.tmp")=="-");
    cut=false; assert(!update('a',6));
    fresh(); renames=0;                          // the app can't be moved aside
    assert(update('a',6) && text("boot.dol")=="o300" && text("check-6.tmp")=="-");
    renames=-1; assert(!update('a',6));
    fresh(); remove("boot.dol");                 // a power cut between the two renames
    assert(!update('a',6) && text("boot.dol")=="a400");

    // Not again and again: once a run, in two runs, and at once when asked for.
    fresh(); tried::load();
    assert(tried::allowed(false,9)); tried::installing(false,9); assert(!tried::allowed(false,9));
    assert(tried::allowed(false,10) && tried::allowed(true,9));
    auto start=[] { memset(tried::here,0,8); memset(tried::times,0,8); tried::load(); };
    start(); assert(tried::allowed(false,9)); tried::installing(false,9);
    start(); assert(!tried::allowed(false,9)); assert(tried::allowed(false,10));
    tried::forget(); assert(tried::allowed(false,9)); start(); assert(tried::allowed(false,9));
    for(int i=0;i<3;++i) { assert(tried::allowed(true,4)); tried::download(true,4); }
    assert(!tried::allowed(true,4)); start(); assert(tried::allowed(true,4));

    tried::installing(false,9); start(); tried::installing(false,9); start();
    tried::done(false,8); assert(!tried::allowed(false,9)); tried::done(false,9); start(); assert(tried::allowed(false,9));

    // The plugin.
    fresh(); known::forget();
    assert(gameVersion()==0 && installGame(package('1',1),0) && gameVersion()==1 && text(live)=="1300");
    assert(installGame(package('2',2,310),1) && gameVersion()==2 && text(live)=="2310" && text("prior.bin")=="1300");
    put("prior.bin",'x',9); put("bad.bin",'x',9); put("game.tmp",'x',9); put(pending,'x',9);
    assert(gameVersion()==2);
    assert(installGame(package('3',3,320),2) && gameVersion()==3 && text(live)=="3320");
    renames=1;                                   // the new one can't take its place, nor the old one go back; later it can
    assert(!installGame(package('4',4,330),3)); renames=-1;
    assert(gameVersion()==3 && text(live)=="3320");
    puts("ok");
}
'''


def linux(p: Path) -> str:
    p = p.resolve()
    return f"/mnt/{p.drive[0].lower()}{p.as_posix()[2:]}" if p.drive else str(p)


def test_app_update(tmp_path):
    shell = ["wsl", "-d", os.environ.get("BENCH_WSL", "Arch"), "bash"] if sys.platform == "win32" else ["bash"]
    if not shutil.which(shell[0]) or subprocess.run([*shell, "-c", "command -v g++"], capture_output=True).returncode:
        pytest.skip("no g++")
    (tmp_path / "t.cpp").write_text(SOURCE, newline="\n")
    tls = linux(ROOT / "dolphin/Externals/mbedtls")
    # (a file: wsl gives a command line to a shell of its own first)
    (tmp_path / "run.sh").write_text(f'''set -e; d=$(mktemp -d); trap 'rm -rf "$d"' EXIT; mkdir "$d/card"
g++ -std=gnu++17 -g -fsanitize=address,undefined -fpermissive -w -I"{linux(ROOT / 'wii/app')}" -I"{tls}/include" "{linux(tmp_path)}/t.cpp" \\
    -x c "{tls}/library/sha256.c" "{tls}/library/platform_util.c" -o "$d/t"
cd "$d/card" && ../t
''', newline="\n")
    out = subprocess.run([*shell, linux(tmp_path / "run.sh")], capture_output=True, text=True, encoding="utf-8", errors="replace")
    assert out.returncode == 0 and "ok" in out.stdout, out.stdout[-2000:] + out.stderr[-4000:]
