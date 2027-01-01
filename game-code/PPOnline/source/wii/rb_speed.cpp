// The game's own logic with less waiting for memory, which is half of what a frame costs. No arithmetic is touched: the
// same instructions run on the same numbers, so every result is the same to the bit. What changes is where a skeleton's
// matrices lie while they are worked on, and that what comes next is asked for while this one is worked on. Measured and
// left out, since they cost as much as they brought: the same for animation curves, the scheduler's list and the
// matrices of a single bone.
#ifdef WII_ROLLBACK_MODULE
#include "wii/rb_replay.h"
#include "wii/rb_game.h"
namespace wii { namespace rb {
using U=unsigned;
namespace {
enum : U { Room=0x80000a80u, RoomEnd=0x80000c00u }; // behind rb_reverb.cpp's stubs: vectors this processor has not
#define NAKED __attribute__((naked,noinline,used)) void
#define SKIP ".long 0x60000001\n\t" // on at the graft's other place
// Each is copied to low memory up to its nop, and goes back to the game there.
// fn_80046A64, a bone that will be worked out: the next one that will be, its data and the place in the model of the one
// after. r19 the list, r14 what is done, r20 the model. r0 and r3 to r12 are free there.
NAKED nextBone() { asm volatile(
    "addi 9,19,5\n\tli 10,6\n\tmtctr 10\n\tlwz 11,0(20)\n\t"
    "1: lbz 0,0(9)\n\tcmplwi 0,2\n\tbne 2f\n\t"
    "lbz 7,1(9)\n\tlbz 8,2(9)\n\trlwimi 8,7,8,16,23\n\tlbzx 0,14,8\n\taddi 9,9,5\n\textsb 0,0\n\tcmpwi 0,2\n\tbge 3f\n\tbdnz 1b\n\t"
    "b 2f\n\t"
    "3: lwz 10,20(11)\n\tadd 10,11,10\n\tslwi 8,8,4\n\tadd 8,8,10\n\tlwz 7,36(8)\n\tadd 7,7,10\n\t"
    "li 9,92\n\tdcbt 9,7\n\tli 9,16\n\tdcbt 9,7\n\taddi 8,8,68\n\tdcbt 0,8\n\t"
    "2: lbz 5,3(19)\n\tnop"); }
// fn_801A5414, a matrix mixed from several bones: the list further on, and where the next matrices and their flags go.
// Not for the locked cache (0xe): an address behind its end must never be asked for.
NAKED nextMix() { asm volatile(
    "li 0,64\n\tdcbt 29,0\n\tlbz 3,1(29)\n\tlbz 10,2(29)\n\trlwimi 10,3,8,16,23\n\tmulli 0,10,48\n\tadd 11,26,0\n\t"
    "slwi 10,10,2\n\tadd 10,10,27\n\tli 0,32\n\tdcbt 10,0\n\tandis. 0,26,0x4000\n\tbne 1f\n\t"
    "li 0,96\n\tdcbt 11,0\n\tli 0,128\n\tdcbt 11,0\n\t1: nop"); }
struct Graft { U at,was; void (*code)(); U skip,now; };
const Graft grafts[]={
    {0x8004729c,0x41820060,nullptr,0,0x48000060}, // fn_800471A4: a skeleton is worked out in its own place, as the game does
    {0x80047598,0x40810058,nullptr,0,0x48000058}, // for a part of one, not in the locked cache; fn_80047560: its mixed matrices
    {0x80046bc8,0x88b30003,nextBone,0,0},
    {0x801a5474,0x887d0001,nextMix,0,0}};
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
