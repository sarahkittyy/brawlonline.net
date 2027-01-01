// Brawl's own Wi-Fi code without a login. The online character select and the search still call it, and it uses two
// objects that only a login to Nintendo's servers makes: the player data (0x805a03a8) and the connection (0x805a0434),
// about 200 loads of each in some 60 functions. Both stay null here. Dolphin answers a load through a null pointer with
// 0 and drops a store, so a PC never noticed; a console stops with the exception screen (a name tag and a character on
// Unranked's character select: 0x80145b88, address 0x3e).
//
// So a console does what a PC does: the OS's handler for a data fault (it runs with interrupts off, the registers of
// the stopped code saved, and goes on with them) does the one instruction that way and steps over it. Only for that
// code and only close to address 0. Any other fault still gets the exception screen.
#ifdef WII_NATIVE
#include <OS/OSError.h>
#include "wii/wifi_null.h"
#include "wii/game_log.h"
namespace wii {
namespace {
using U=unsigned;
struct Context { U gpr[32],cr,lr,ctr,xer; double fpr[32]; U pad,fpscr,srr0,srr1; };
static_assert(__builtin_offsetof(Context,srr0)==0x198,"OSContext");
using Handler=void(*)(unsigned short error,Context* c,U dsisr,U dar);
const U DataFault=2;                                    // OS_ERROR_DSI
Handler* const table=(Handler*)0x804dd190;              // OSSetErrorHandler's (0x801d87bc)
const U NullEnd=0x8000;                                 // the larger object is 0x47e0 bytes
const U code[][2]={{0x800c7324,0x800da0bc},             // muWifiInterfaceTask and what it calls
                   {0x8013d7cc,0x8014f000},             // Nt*: the session, the player data, the connection
                   {0x80334000,0x8033d000}};            // DWC
Handler before;
U seen[16],seenCount;

// The instruction at `at` with a load giving 0 and a store doing nothing. False: not one of these (the floating point
// registers aren't in the context, and that code has no such load through the two objects).
bool step(Context* c,U dar) {
    const U w=*(const U*)c->srr0,op=w>>26,d=(w>>21)&31,a=(w>>16)&31;
    bool load,update;
    if(op>=32 && op<=45) {                              // lwz(u) lbz(u) stw(u) stb(u) lhz(u) lha(u) sth(u)
        load=!(op>=36 && op<=39) && op<44; update=op&1;
    } else if(op==31) {
        const U x=(w>>1)&0x3ff;
        switch(x&~32u) {
        case 23: case 87: case 279: case 343: load=true; break;     // lwzx lbzx lhzx lhax, and with update (+32)
        case 151: case 215: case 407: load=false; break;            // stwx stbx sthx
        default: return false;
        }
        update=x&32;
    } else if(op==52 || op==54) { load=false; update=false; }       // stfs stfd
    else return false;
    if(load) c->gpr[d]=0;
    if(update) c->gpr[a]=dar;
    c->srr0+=4;
    return true;
}
void fault(unsigned short error,Context* c,U dsisr,U dar) {
    const U at=c->srr0;
    // Why it faulted differs: the harness's Dolphin says "no translation" (0x40000000), a console started through
    // Project+'s loader "direct-store segment" (0x04000000), as the loader sets T in all segment registers. So only a
    // protected page (the rollback's, 0x08000000) and a data breakpoint (0x00400000) are none of ours.
    if(!(dsisr&0x08400000) && dar<NullEnd)
        for(const auto& r:code) if(at>=r[0] && at<r[1] && step(c,dar)) {
            for(U i=0;i<seenCount;++i) if(seen[i]==at) return;
            if(seenCount<16) {
                seen[seenCount++]=at;
                OSReport("[BO-Wii] no Wi-Fi object at %08x, address %x, from %08x\n",at,dar,c->lr);
#ifdef WII_PLAYER
                const U where[]={at,dar,c->lr};
                gamelog::note("no Wi-Fi object",where,3);
#endif
            }
            return;
        }
    if(before) { before(error,c,dsisr,dar); return; }
    // The OS's own way: without a handler the same instruction stops again, now with its screen.
    table[DataFault]=nullptr;
}
}
void installWifiNull() {
    if(table[DataFault]==fault) return;
    before=table[DataFault];
    table[DataFault]=fault;
}
}
#endif
