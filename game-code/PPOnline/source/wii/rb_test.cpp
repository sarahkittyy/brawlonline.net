// Test builds only (WII_RB_TEST): an offline match of two, driven by the test program on the PC
// through this mailbox. It stops the game at the loop top, takes snapshots, goes back and plays the
// same frames again with the same controllers. Never in a player build's source list of features.
#if defined(WII_ROLLBACK) && defined(WII_RB_TEST)
#include "wii/rb_api.h"
#include "wii/rb_check.h"
#include "wii/rb_replay.h"
#include <OS/OSError.h>
#include <OS/OSThread.h>
#include <memory.h>
#include <IPC/ipcclt.h>
namespace wii { namespace rb { extern bool freeModule; } }
extern "C" unsigned boDriveGame;
namespace wii {
namespace {
using U=unsigned;
enum { Slots=512, Log=16 };
struct Mail {
    char magic[8];
    volatile U command,argument,done,parked,frame,fail;
    volatile U runs,reruns,mismatch,firstBad,badGame,ticksNormal,ticksRerun,sumTraps,sumHot,sumBegin,sumRestore,restores;
    U lastA[32],lastB[32];
    rb::Stats* stats;
    U copies,copy[24];
} mail={{'R','B','T','E','S','T','0','1'}};
U live,left,depth,period,target,begun;
bool snaps,automatic,rerunning,holding,again; // again: frames played one by one as if they were played again
unsigned char fresh[Slots],held[Slots];
unsigned char logPads[Log][Slots];
rb::Fields first[Log];
U digest[Log],logFrame[Log],padFrame[Log],top;
void words(void* to,const void* from,U n) {
    for(U i=0;i<n/4;++i) { ((volatile U*)to)[i]=((const volatile U*)from)[i]; }
}
U now() { U t; asm volatile("mftb %0":"=r"(t)::"memory"); return t; }
void pads(const unsigned char* p) {
    words(held,p,Slots); holding=true;
    words((void*)0x805bad00,held,Slots);
    *(volatile unsigned char*)0x805bacf4&=~8u;
}
}
// The pad thread's pass: keep the new sample, put the frame's own back.
bool rbTestPads() {
    words(fresh,(void*)0x805bad00,Slots);
    if(holding) words((void*)0x805bad00,held,Slots);
    return holding;
}
extern "C" __attribute__((used)) void rbTestCopy(U to) {
    for(U i=0;i<mail.copies;++i) if(mail.copy[i]==to) return;
    if(mail.copies<24) mail.copy[mail.copies++]=to;
}
__attribute__((naked)) static void copyEntry() {
    asm volatile("stwu 1,-32(1)\n\tmflr 0\n\tstw 0,36(1)\n\tstw 3,8(1)\n\tstw 4,12(1)\n\tbl rbTestCopy\n\t"
        "lwz 3,8(1)\n\tlwz 4,12(1)\n\tlwz 0,36(1)\n\tmtlr 0\n\taddi 1,1,32\n\t"
        // the four instructions the jump replaced; the second is a branch to 0x801f1e94
        "cmpwi 4,0\n\tbeq 2f\n\tlwz 7,-0x5b70(2)\n\tlis 5,-0x33ff\n\t"
        "lis 12,0x801f\n\tori 12,12,0x1e70\n\tmtctr 12\n\tbctr\n\t"
        "2: lis 12,0x801f\n\tori 12,12,0x1e94\n\tmtctr 12\n\tbctr\n\t");
}
extern "C" { void DCFlushRange(const void*,u32); void ICInvalidateRange(const void*,u32); }
static void hookCopies() {
    static bool done; if(done) return; done=true;
    volatile U* at=(volatile U*)0x801f1e60;
    if(at[0]!=0x2c040000 || at[1]!=0x41820030 || at[2]!=0x80e2a490 || at[3]!=0x3ca0cc01) return;
    U to=U(&copyEntry); const U code[4]={0x3d800000|(to>>16),0x618c0000|(to&65535),0x7d8903a6,0x4e800420};
    for(U i=0;i<4;++i) at[i]=code[i];
    DCFlushRange((const void*)at,16); ICInvalidateRange((const void*)at,16);
}
// Is a store that hits a read-only page exact? The trap must leave every register as it was and the store must
// happen once. Each kind that the game uses, again and again, with whatever interrupts come in between.
// Project+'s own sequence for the shield's colours is the first one (lmw, lwz, stmw, stw at 8056b670).
extern "C" void ICInvalidateRange(const void*,u32);
static U exactErrors,exactFirst[4];
static void exactFail(U kind,U at,U got,U want) {
    if(!exactErrors++) { exactFirst[0]=kind; exactFirst[1]=at; exactFirst[2]=got; exactFirst[3]=want; }
}
static void exact(U rounds) {
    const U at=0x80f5a9e0; // in CommonResource, which a match hardly writes
    U was[16]; words(was,(const void*)at,64);
    U frame=0x10000000;
    for(U r=0;r<rounds;++r) {
        const U kind=r%6; volatile U* p=(volatile U*)at;
        for(U i=0;i<16;++i) p[i]=0x11110000u+i+(r<<8);
        for(U k=0;k<3;++k) { rb::api->begin(frame); rb::api->confirm(frame-1); ++frame; } // twice unwritten: locked again
        const U before=(*rb::api->stats).traps;
        U out[2]={};
        if(r&8) ICInvalidateRange((const void*)&exact,0x600); // an emulator then meets these stores for the first time
        if(kind==0) asm volatile(
            "mr 11,%0\n\tlis 28,-1\n\tlis 29,-1\n\tlis 30,-1\n\tlis 31,-1\n\t"
            "lmw 28,24(11)\n\tlwz 12,20(11)\n\tstmw 28,20(11)\n\tstw 12,36(11)\n\tli 12,3\n\tstw 12,8(11)"
            ::"r"(p):"r11","r12","r28","r29","r30","r31","memory");
        else if(kind==1) asm volatile("mr 11,%1\n\tli 12,77\n\tstwu 12,16(11)\n\tmr %0,11":"=r"(out[0]):"r"(p):"r11","r12","memory");
        else if(kind==2) asm volatile("lfd 0,8(%0)\n\tlfd 1,16(%0)\n\tstfd 0,32(%0)\n\tstfd 1,40(%0)"::"b"(p):"fr0","fr1","memory");
        else if(kind==3) asm volatile("li 11,0x12\n\tli 12,5\n\tsthx 12,%0,11\n\tstb 12,21(%0)"::"b"(p):"r11","r12","memory");
        else if(kind==4) asm volatile("li 11,0\n\tcmpwi 1,11,1\n\tli 12,123\n\tmtctr 12\n\tdcbz 0,%2\n\tmfctr %0\n\tmfcr %1":"=&r"(out[0]),"=&r"(out[1]):"r"(p):"r11","r12","ctr","cr1","memory");
        else asm volatile("li 12,9\n\tlwarx 11,0,%1\n\tstwcx. 12,0,%1\n\tmfcr %0":"=&r"(out[0]):"r"(p):"r11","r12","cr0","memory");
        if((*rb::api->stats).traps==before && kind!=5) exactFail(100+kind,r,0,1);
        for(U i=0;i<16;++i) {
            auto base=[&](U k) { return 0x11110000u+k+(r<<8); };
            U want=base(i);
            if(kind==0) want=i>=5 && i<9?base(i+1):i==9?base(5):i==2?3:want;
            else if(kind==1) want=i==4?77:want;
            else if(kind==2) want=i>=8 && i<12?base(i-6):want;
            else if(kind==3) want=i==4?(want&0xffff0000u)|5:i==5?(want&0xff00ffffu)|0x50000:want;
            else if(kind==4) want=i<8?0:want;
            else if(i==0) continue;
            if(p[i]!=want) exactFail(kind,i,p[i],want);
        }
        if(kind==1 && out[0]!=at+16) exactFail(11,r,out[0],at+16);
        if(kind==4 && (out[0]!=123 || (out[1]>>24&14)!=8)) exactFail(14,r,out[0],out[1]);
    }
    words((void*)at,was,64);
    rb::api->confirm(frame);
}
// Another thread that asks IOS for something all the time, as the network's and the card's do.
alignas(32) static unsigned char hammerStack[4096];
static OSThread hammer;
static volatile U hammered,hammerRun;
static void* hammerLoop(void*) {
    alignas(32) static char path[32]="/dev/es";
    while(hammerRun) { int d=IOS_Open(path,IPC_OPEN_NONE); if(d>=0) IOS_Close(d); ++hammered; OSSleepTicks(6075); }
    return nullptr;
}
// Rollback on and off again `n` times, with the other threads stopped inside the hooks for `delay` ticks.
static void cycles(U n,U delay) {
    if(!hammerRun) { hammerRun=1; OSCreateThread(&hammer,hammerLoop,nullptr,hammerStack+sizeof hammerStack,sizeof hammerStack,10,1); OSResumeThread(&hammer); }
    for(U i=0;i<n;++i) {
        if(!rb::load()) { mail.fail=rb::loadError; break; }
        *rb::api->testDelay=delay;
        if(!rb::api->start()) { mail.fail=1000+(*rb::api->stats).error; break; }
        for(U k=0;k<3;++k) { if(!rb::api->begin(k)) mail.fail=20; OSSleepTicks(3000+i%11*7000); }
        rb::api->stop(); rb::unload();
        ++mail.runs;
        OSSleepTicks(i%5*9000);
    }
    mail.reruns=hammered;
}
bool rbTestLive() { return live!=0; }
bool rbTestTick() {
    if(!live && !mail.command) return false;
    // Frames played, as boLoopTick counts them: the game's own counter moves every fourth frame after a game set.
    static U count;
    U game=live?++count:*(volatile U*)0x901812a4;
    U t=now();
    if(live && top) {
        if(rerunning || again) { mail.ticksRerun+=t-top; ++mail.reruns; } else { mail.ticksNormal+=t-top; ++mail.runs; }
    }
    if(live) { mail.frame=game; boDriveGame=1; }
    if(live) { rb::api->waitForLoads(); rb::api->soundsEnd(); rb::api->hideScene(false); *rb::api->rerun=false; }
    // frames done: is this state the first run's?
    if(automatic) {
        rb::Fields f; U d=rb::api->checksum(&f),i=game%Log;
        if(logFrame[i]==game && digest[i] && digest[i]!=d) {
            if(!mail.mismatch++) { mail.firstBad=game; words(mail.lastB,&f,sizeof f); words(mail.lastA,&first[i],sizeof f); }
        }
        if(logFrame[i]!=game) { digest[i]=d; logFrame[i]=game; first[i]=f; } // the first run's stays the reference
        static U mostSeen;
        if((*rb::api->stats).most>mostSeen) {
            mostSeen=(*rb::api->stats).most;
            // Every frame's actions before it, oldest first: [game]<<... as the first run had them.
            if(mostSeen>700) { mail.badGame=game; for(U k=0;k<14;++k) { const rb::Fields& f=first[(game-13+k)%Log]; mail.lastA[k]=f.port[0][5]<<16|f.port[1][5]; mail.lastA[k+14]=f.game; } }
        }
        if(rerunning && game==target) rerunning=false;
        if(!rerunning && period && game!=target && game>begun+depth && game%period==0) {
            // A full pool drops the oldest snapshots (a match waits before that): go back as far as there is one.
            U back=depth;
            while(back && !rb::api->has(game-back)) --back;
            if(!back) { mail.fail=10; automatic=false; }
            else if(!rb::api->restore(game-back)) { mail.fail=11; automatic=false; }
            else {
                ++mail.restores; mail.sumRestore+=(*rb::api->stats).restoreTicks;
                target=game; rerunning=true; game-=back;
            }
        }
    }
    while(!automatic || mail.command) {
        if(left && !mail.command) { --left; break; }
        mail.parked=1;
        while(!mail.command) OSSleepTicks(60750/2);
        mail.parked=0;
        U c=mail.command,a=mail.argument;
        mail.fail=0;
        if(c==1 && !rb::load()) mail.fail=rb::loadError;
        else if(c==1) { hookCopies(); mail.copies=0; mail.stats=rb::api->stats; for(U i=0;i<Log;++i) padFrame[i]=0; boDriveGame=1; live=1; snaps=false; left=0; holding=false; if(!rb::api->start()) mail.fail=(*rb::api->stats).error?(*rb::api->stats).error:99; else if(U bad=rb::api->selfTest()) mail.fail=400+bad; }
        else if(c==3 || c==14) { snaps=true; left=a; again=c==14; }
        else if(c==4) { snaps=again=false; left=a; }
        else if(c==5) { if(!rb::api->restore(a)) mail.fail=5; game=a; mail.frame=game; }
        else if(c==6) { rb::api->stop(); rb::unload(); live=0; boDriveGame=0; automatic=rerunning=holding=false; mail.done=mail.done+1; mail.command=0; top=0; return false; }
        else if(c==7) { automatic=true; snaps=true; again=false; target=0; rerunning=false; depth=a&255; period=a>>8; begun=game; left=0;
            for(U i=0;i<Log;++i) digest[i]=logFrame[i]=0; }
        else if(c==8) { automatic=rerunning=false; }
        else if(c==9) { exactErrors=0; exact(a); mail.mismatch=exactErrors; words(mail.lastA,exactFirst,16); }
        else if(c==11) { mail.runs=0; cycles(a&0xffff,(a>>16&0x7fff)*1000); }
        else if(c==12) rb::freeModule=a!=0;
        else if(c==10) { // the self test again and again, other threads in between
            mail.mismatch=0; const U was=(*rb::api->stats).retries;
            for(U i=0;i<a;++i) { OSSleepTicks(60750/4+i%7*9000); if(U bad=rb::api->selfTest()) { ++mail.mismatch; mail.firstBad=bad; } }
            mail.badGame=(*rb::api->stats).retries-was;
        }
        mail.command=0; mail.done=mail.done+1;
        if(c==7) break;
    }
    if(mail.fail) automatic=false;
    U i=game%Log;
    if(padFrame[i]!=game) { words(logPads[i],fresh,Slots); padFrame[i]=game; }
    pads(logPads[i]);
    if(snaps) {
        U traps=(*rb::api->stats).traps,hot=(*rb::api->stats).hot;
        if(automatic) rb::api->confirm(game-depth-1);
        if(!rb::api->begin(game)) { mail.fail=20; automatic=false; }
        mail.sumBegin+=(*rb::api->stats).beginTicks; mail.sumHot+=(*rb::api->stats).hot-hot; mail.sumTraps=(*rb::api->stats).traps;
        (void)traps;
    }
    // As a match against an opponent runs it (rb_match.inc): only the last frame played again is drawn.
    *rb::api->rerun=(automatic && rerunning) || again;
    count=game;
    if(live) rb::api->soundsBegin(game);
    if(*rb::api->rerun && (again || game+1<target)) rb::api->hideScene(true);
    top=now();
    return true;
}
}
#endif
