"""The joiner's match loads before the host's init block is there (staging.cpp takeInit, pponline_pinFile).

The block is taken where the stage first needs it: at the stage's file only if the variant chooses the file, else at the
stage's construction. The game changes its own block on the way there: the host's is held against the one the load began
with. And the memory a stage asks for is a whole number of cache lines, or the card is read 512 bytes at a time.
"""
from pathlib import Path
import os
import subprocess
import tempfile

root = Path(__file__).resolve().parents[1]
source = (root / "source/wii/staging.cpp").read_text(encoding="utf8")
start = source.index("static bool initDue;")
end = source.index("// Mirror the desktop's second seed at stMelee construction.", start)
body = source[start:end]
for a, b in (('asm volatile("mftb %0":"=r"(start));', "start=tick*60750;"), ('asm volatile("mftb %0":"=r"(now));', "now=tick*60750;"),
             ("(unsigned*)0x8053f024", "(unsigned*)(stex+0xa4)"), ("*(volatile unsigned*)0x8053f000", "*(volatile unsigned*)(stex+0x80)"),
             ("(volatile unsigned char*)0x8053ef80", "stex")):
    assert a in body, a
    body = body.replace(a, b)
program = r"""
#include <cassert>
#include <cstring>
#include <initializer_list>
#define WII_PLAYER 1
#define OSReport(...) ((void)0)
#define SAY(...) ((void)0)
#include "wii/setup.h"
#include "wii/substage.h"
using namespace wii;
enum RoomState { Left, BothLocked };
enum : unsigned { StartMs=60000 };
unsigned char stex[0x100];
struct { unsigned version=19; } cfg;
struct { bool needsClose,inRoom=true; } menu;
bool simulationFailed;
unsigned clockMs=1000,tick,arrives,leaves,steps;
unsigned char hosts[32];
struct {
    struct { bool configured,haveInit; unsigned char init[32]; struct { unsigned stage; } setup; } agreed;
    unsigned seeds[3],index;
    RoomState step(unsigned) {
        ++steps;
        if(tick>=arrives) { agreed.haveInit=true; memcpy(agreed.init,hosts,32); }
        return tick>=leaves?Left:BothLocked;
    }
} room;
namespace roomsCode { struct Api { RoomState (*meshStep)(unsigned); }; Api* api; bool meshOn() { return false; } }
void OSSleepTicks(unsigned) { ++tick; }
""" + body + r"""
unsigned char mm[72];
// flags, operation, range: the stage's STEX. `at`: when the host's block arrives (ms)
void begin(unsigned flags,unsigned operation,unsigned range,unsigned at,unsigned more=0) {
    memset(stex,0,sizeof stex); memset(mm,0,sizeof mm);
    memcpy(stex+0x80,"STEX",4); *(unsigned*)(stex+0xa4)=more;     // (the word as the console reads it)
    stex[1]=46; stex[2]=0xff; stex[0x95]=flags; stex[0x96]=operation; stex[0x97]=range;
    room.agreed={}; room.agreed.configured=true; room.agreed.setup.stage=46; room.seeds[0]=0x300;
    mm[8+19]=46; mm[8+20]=9; mm[8+4]=1;
    memcpy(hosts,mm+8,32); hosts[20]=5;
    tick=steps=0; arrives=at; leaves=~0u; simulationFailed=menu.needsClose=false;
    initDue=true; memcpy(initMine,mm+8,32); takeInit(mm+8,false);
    assert(initDue && !steps);
}
int main() {
    // One file whatever the variant: nothing is waited for at the file, the block at the construction.
    begin(0,0,0,2500);
    pponline_pinFile(mm); assert(!steps && initDue && mm[28]==9);
    mm[8+7]=0x33;                                  // the game's own change on the way
    takeInit(mm+8,true); assert(tick==2500 && !initDue && mm[28]==5 && mm[8+7]==0x33 && !simulationFailed);
    // The file hangs on the block's variant: waited for before it is read.
    for(unsigned flags: {0x20u,0x08u}) { begin(flags,1,4,700); pponline_pinFile(mm); assert(tick==700 && mm[28]==5 && !simulationFailed); }
    // Drawn from the seed both sides have: never waited for.
    begin(0,1,4,2500); pponline_pinFile(mm); assert(!steps && initDue && mm[28]==3);
    // It is there already: no wait at all.
    begin(0,0,0,0); room.step(0); steps=0; pponline_pinFile(mm); assert(!steps && !initDue && mm[28]==5);
    // Another match than the host's, the host gone, and a host that never sends it.
    begin(0,0,0,10); hosts[19]=1; takeInit(mm+8,true); assert(simulationFailed && menu.needsClose && mm[28]==9);
    begin(0,0,0,~0u); leaves=40; takeInit(mm+8,true); assert(simulationFailed && tick==40);
    begin(0,0,0,~0u); takeInit(mm+8,true); assert(simulationFailed && tick==StartMs+1);
    // The memory asked for: Pokemon Stadium 2's, one that is right, none.
    unsigned asks[][2]={{0x209767,0x209780},{0x334000,0x334000},{0,0}};
    for(auto& a:asks) { begin(0,0,0,0,a[0]); pponline_pinFile(mm); assert(*(unsigned*)(stex+0xa4)==a[1]); }
}
"""
# The STEX magic is a big-endian word on the console and letters to substage.h: the same bytes only there.
program = program.replace("==0x53544558", "==0x58455453")
with tempfile.TemporaryDirectory() as tmp:
    f = Path(tmp) / "take_init.cpp"
    f.write_text(program, encoding="utf8")
    exe = f.with_suffix(".exe")
    subprocess.run([os.environ.get("CXX", "g++"), "-std=c++17", "-O2", "-fpermissive", "-w", f"-I{root / 'include'}", f, "-o", exe], check=True)
    subprocess.run([exe], check=True)
print("PASS the host's init block: taken where the stage needs it, one refused, a host gone or silent; the stage's memory on a cache line")
