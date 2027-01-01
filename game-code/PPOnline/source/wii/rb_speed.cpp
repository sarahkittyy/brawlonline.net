// The game's own logic with less waiting for memory, which is half of what a frame costs. No arithmetic is touched: the
// same instructions run on the same numbers, so every result is the same to the bit. What changes is where a skeleton's
// matrices lie while they are worked on.
#ifdef WII_ROLLBACK_MODULE
#include "wii/rb_replay.h"
#include "wii/rb_game.h"
namespace wii { namespace rb {
using U=unsigned;
namespace {
enum : U { Room=0x80000a80u, RoomEnd=0x80000c00u }; // behind rb_reverb.cpp's stubs: vectors this processor has not
struct Graft { U at,was; void (*code)(); U skip,now; };
const Graft grafts[]={
    {0x8004729c,0x41820060,nullptr,0,0x48000060}, // fn_800471A4: a skeleton is worked out in its own place, as the game does
    {0x80047598,0x40810058,nullptr,0,0x48000058}}; // for a part of one, not in the locked cache; fn_80047560: its mixed matrices
enum : U { Count=sizeof grafts/sizeof *grafts };
#if defined(WII_RB_TEST) || defined(WII_BENCH)
// Which of them, so that old and new take turns in one match.
volatile struct { char magic[8]; U want,is; } turns={{'B','O','S','P','E','E','D','1'},~0u,~0u};
#endif
bool there; // the code is in low memory, where it stays for the session: a thread may be stopped in it
inline U word(U a) { return *(const volatile U*)a; }
inline U branch(U at,U to) { return 0x48000000u|((to-at)&0x3fffffcu); }
void put(U at,U w) { *(volatile U*)at=w; DCFlushRange((const void*)at,4); ICInvalidateRange((const void*)at,4); }
}
// Interrupts off. Code that is not the game's own is left alone.
void fastLogic(unsigned want) {
    U room=Room;
    for(U i=0;i<Count;++i) {
        const Graft& g=grafts[i]; U code=g.now;
        if(g.code) {
            const U* w=(const U*)g.code;
            code=branch(g.at,room);
            for(bool last=false;!last;++w,room+=4) {
                last=*w==0x60000000u;
                if(!there) put(room,last?branch(room,g.at+4):*w==0x60000001u?branch(room,g.skip):*w);
            }
        }
        const U now=word(g.at);
        if((want>>i&1) && now==g.was) put(g.at,code);
        else if(!(want>>i&1) && now==code) put(g.at,g.was);
    }
    there=true;
}
#if defined(WII_RB_TEST) || defined(WII_BENCH)
void fastTurn() { if(turns.is!=turns.want) { fastLogic(turns.want); turns.is=turns.want; } }
#endif
} }
#endif
