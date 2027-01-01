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
// __fill_mem, r0 times 32 bytes behind r3 + 4 with r7: whole lines of zeros are made in the cache instead of being
// fetched first. Cached memory only (0x8 and 0x9), as dcbz asks for.
NAKED fillLines() { asm volatile(
    "bne 1f\n\t" SKIP "1: srwi 4,3,29\n\txori 4,4,4\n\tor. 4,4,7\n\tbne 9f\n\t"
    "slwi 6,0,5\n\tadd 6,3,6\n\t"
    "2: addi 4,3,4\n\tandi. 4,4,31\n\tbeq 3f\n\tstwu 7,4(3)\n\tb 2b\n\t"
    "3: addi 4,3,32\n\tcmplw 4,6\n\tbgt 4f\n\taddi 3,3,4\n\tdcbz 0,3\n\tmr 3,4\n\tb 3b\n\t"
    "4: cmplw 3,6\n\tbeq 5f\n\tstwu 7,4(3)\n\tb 4b\n\t"
    "5: " SKIP "9: nop"); }
// process__6gfTask, asked some thousand times a frame: the sixteen kinds go to the function their number says, without
// the two tables of jumps. Any other kind as ever (Project+ has its own sixteenth).
NAKED oneTask() { asm volatile(
    "cmplwi 4,15\n\tbgt 1f\n\tslwi 4,4,2\n\tlwz 12,60(3)\n\taddi 4,4,8\n\tlwzx 12,12,4\n\tmtctr 12\n\tbctr\n\t"
    "1: cmpwi 4,8\n\tnop"); }
struct Graft { U at,was; void (*code)(); U skip,now; };
const Graft grafts[]={
    {0x8004729c,0x41820060,nullptr,0,0x48000060}, // fn_800471A4: a skeleton is worked out in its own place, as the game does
    {0x80047598,0x40810058,nullptr,0,0x48000058}, // for a part of one, not in the locked cache; fn_80047560: its mixed matrices
    {0x80046bc8,0x88b30003,nextBone,0,0},
    {0x801a5474,0x887d0001,nextMix,0,0},
    {0x800043dc,0x4182002c,fillLines,0x80004408u,0}, // its beq, done again in front
    {0x8002dc74,0x2c040008,oneTask,0,0}};
enum : U { Count=sizeof grafts/sizeof *grafts };
#if defined(WII_RB_TEST) || defined(WII_BENCH)
// Which of them, so that old and new take turns in one match.
volatile struct { char magic[8]; U want,is; } turns={{'B','O','S','P','E','E','D','1'},~0u,~0u};
#endif
bool there; // the code is in low memory, where it stays for the session: a thread may be stopped in it
inline U word(U a) { return *(const volatile U*)a; }
inline U branch(U at,U to) { return 0x48000000u|((to-at)&0x3fffffcu); }
void put(U at,U w) { *(volatile U*)at=w; DCFlushRange((const void*)at,4); ICInvalidateRange((const void*)at,4); }
// The sixteen functions' places are what oneTask takes them for.
bool tasksKnown() {
    for(U k=0;k<16;++k) {
        const U at=0x8002dc9cu+16*k+(k>7?0x24u:0);
        if(word(at)!=0x8183003cu || word(at+4)!=0x818c0008u+4*k || word(at+8)!=0x7d8903a6u || word(at+12)!=0x4e800420u ||
           word((k>7?0x80422ec8u:0x80422ee8u)+4*(k&7))!=at) return false;
    }
    return true;
}
}
// Interrupts off. Code that is not the game's own is left alone.
void fastLogic(unsigned want) {
    if(!tasksKnown()) want&=~(1u<<(Count-1));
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
