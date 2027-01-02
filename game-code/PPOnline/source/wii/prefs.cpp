// The player's own settings: include/wii/prefs.h
#ifdef WII_PLAYER
#include "wii/prefs.h"
#include "ppom.h"
#include <gf/gf_file_io_handle.h>
#include <memory.h>
namespace wii { namespace prefs {
Prefs on;
void read() {
    gfFileIOHandle file;
    file.read("plugins/bo-prefs.bin",Heaps::MenuInstance,0);
    if(void* p=file.getBuffer()) {
        unsigned n=file.getSize();
        if(n>sizeof on) n=sizeof on;
        if(n>=4 && *(const unsigned*)p==Prefs::Magic) memcpy(&on,p,n);
        free(p);
    }
    file.release();
    // On a PC Dolphin writes these every frame (ppom.h Local). Nobody else does here.
    PPOM::Local& local=PPOM::g_block.local;
    local.codes=(on.noShake?PPOM::CODE_NO_SCREEN_SHAKE:0)|(on.redFlash?PPOM::CODE_RED_FLASH_L_CANCEL:0)|(on.hold?PPOM::CODE_HOLD_TO_PAUSE:0)|
        (on.results?PPOM::CODE_RESULTS_SCREEN:0);
    local.potato=on.potato!=0;
    PPOM::Skins& skins=PPOM::g_block.skins;
    skins.roomCpu=on.cpu;
    skins.roomCpuKind=on.cpuKind==Prefs::RandomCpu?PPOM::ROOM_CPU_RANDOM:on.cpuKind==Prefs::OwnCpu?PPOM::ROOM_CPU_SAME:
        (unsigned char)(on.cpuKind-Prefs::FirstCpu);
}
// Project+'s "Hold Start to Pause" (0x801e6d24) is in the GameCube controllers' read alone. This is the same rule.
void holdStart(unsigned char* pad) {
    enum : unsigned { Frames=50,Start=0x1000 };
    static unsigned char held;
    const unsigned char mode=PPOM::g_block.session.mode;
    unsigned* const w=(unsigned*)pad;
    if(!on.hold || !(w[0]&Start)) { held=0; return; }
    // No pause there: START is for the quit, and its hint has the hold itself (online_match.cpp clientPause).
    if(mode==PPOM::MODE_RANKED || mode==PPOM::MODE_UNRANKED || mode==PPOM::MODE_TWOS || mode==PPOM::MODE_PAIR) return;
    const unsigned stage=*(const volatile unsigned*)0x805a00d0;
    const unsigned status=stage>=0x80000000?*(const volatile unsigned*)(stage+0x18):0;
    if(status>=0x80000000 && *(const volatile unsigned*)(status+0x3c)==1) { held=0; return; }   // paused: a press goes on
    if(held>=Frames) return;
    ++held;
    for(unsigned i=0;i<6;++i) w[i]&=~Start;   // held twice, then held, pressed, released, pressed again
}
} }
#endif
