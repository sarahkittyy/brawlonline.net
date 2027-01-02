// The console's log: include/wii/game_log.h.
#ifdef WII_PLAYER
#include "wii/game_log.h"
#include "wii/block.h"
#include "wii/build_info.h"
#include "wii/mesh_game.h"
#include "wii/menu.h"
#include "wii/rb_stats.h"
#include "wii/replay.h"
#include "wii/rooms_api.h"
#include "online.h"
#include "ppom.h"
#include <gf/gf_heap_manager.h>
#include <OS/OSThread.h>
#include <memory.h>
#ifdef WII_LOCAL
#include <OS/OSError.h>
#endif
namespace wii {
extern const MatchPort matchPort;             // staging.cpp
namespace gamelog {
void (*crash)(unsigned,void*,unsigned,unsigned);
namespace {
using U=unsigned; using B=unsigned char;
enum : U {
    First=2048,Ring=6144,                     // the session's beginning stays, of the rest the newest
    Fault=2048,                               // a crash, or where a game that stands still stands
    Stack=8192,Ms=60750,
    Look=500,                                 // ms between two looks of the thread
    Still=30,                                 // looks without a new frame: 15 s. Loading a stage takes less
    Pause=8,                                  // looks between two files: 4 s
    Most=400,                                 // files a session
    // StockResource: 129 KB of it are free in Dolphin and 85 on a console, the same in every scene; not in the rollback's
    // state (rb_mem.cpp, heaps). Else the Network heap, where the match's replay gets less then. Not the Sound heap: chat's
    // block fits there with about 1 KB to spare (block.h).
    StockHeap=61,NetworkHeap=6,Spare=0x6000
};
struct Mem {
    OSThread thread;
    U context[0x2c8/4];                       // the crash's: the thread's own is written over while the file is
    B stack[Stack];
    alignas(16) B spare[Stack];               // goOn()'s
    char first[First],ring[Ring],fault[Fault],file[First+Ring+Fault+16];
};
Mem* m;
U firstN,ringN;                               // bytes ever put in each; the ring's place is ringN%Ring
volatile U changes,faultN,clockMs,beats;
volatile bool calm,atOnce,broken,saved;       // calm: no fight; broken: a crash; saved: its file is written
#ifndef WII_BENCH
U late[3];                                    // a crash with interrupts off: which, dsisr, dar
bool idle;                                    // and no thread was running
#endif
OSThread* game;
inline U off() { U s; asm volatile("mfmsr %0; rlwinm 0,%0,0,17,15; mtmsr 0":"=r"(s)::"0","memory"); return s; }
// The start of both, as far as `n`. Not strcmp: for a text it knows the compiler calls memcmp, which the game has not.
bool alike(const char* a,const char* b,U n) {
    for(U i=0;i<n;++i) { if(a[i]!=b[i]) return false; if(!a[i]) break; }
    return true;
}
inline void on(U s) { asm volatile("mtmsr %0":: "r"(s):"memory"); }
OSThread* current() { return *(OSThread* volatile*)0x800000e4; }
// RAM the CPU may read: not what IOS keeps at MEM2's end.
bool readable(U a) { return !(a&3) && ((a>=0x80000000u && a<0x817ffff0u) || (a>=0x90000000u && a<U(MEM2_END)-16)); }

// A text under way, by the game's own snprintf: formats take far less room here than calls do.
const auto print=(int(*)(char*,U,const char*,...))0x803f8924;
struct Text {
    char* s; U cap,n;
    void grew(int by) { n+=by; if(by<0 || n>=cap) n=cap-1; s[n]=0; }
};
#define ADD(t,...) (t).grew(print((t).s+(t).n,(t).cap-(t).n,__VA_ARGS__))
void put(const Text& l) {
#ifdef WII_LOCAL
    OSReport("[BO-Log] %s",l.s);
#endif
    if(!m) return;
    const U s=off();
    U i=0;
    // A line is whole in one of the two: the first that does not fit ends the beginning for good.
    if(!ringN && firstN+l.n<=First) { memcpy(m->first+firstN,l.s,l.n); firstN+=l.n; }
    else for(;i<l.n;++i) m->ring[ringN++%Ring]=l.s[i];
    changes=changes+1;
    on(s);
}
// The line's end is the caller's, or end()'s when a text of any length is in it.
void begin(Text& l) { const U ms=clockMs; ADD(l,"%u.%u ",ms/1000,ms/100%10); }
void end(Text& l) {
    if(l.n>l.cap-3) l.n=l.cap-3;
    ADD(l,"\r\n");
    put(l);
}

// ---- the file
U gather() {
    const U s=off();
    U n=firstN;
    memcpy(m->file,m->first,n);
    if(ringN) {
        U from=ringN>Ring?ringN-Ring:0;
        if(from) { memcpy(m->file+n,"...\r\n",5); n+=5; }
        for(;from<ringN;++from) m->file[n++]=m->ring[from%Ring];
    }
    memcpy(m->file+n,m->fault,faultN); n+=faultN;
    on(s);
    return n;
}
// ---- where a thread is: its registers as the OS keeps them, and who called
void callers(Text& l,const U* c) {
    ADD(l,"  pc %08x lr %08x\r\n  called from",c[0x198/4],c[0x84/4]);
    U sp=c[1];
    for(U i=0;i<16 && readable(sp);++i) {
        const U up=*(const U*)sp;
        if(up<=sp || !readable(up)) break;
        ADD(l," %08x",((const U*)up)[1]);
        sp=up;
    }
    // Where the modules are: an address in one of them says nothing without. The plugin's own code: `tick`.
    ADD(l,"\r\n  modules");
    U at=*(const volatile U*)0x800030c8;
    for(U i=0;i<40 && readable(at);++i,at=((const U*)at)[1]) ADD(l," %u:%08x",((const U*)at)[0],at);
    ADD(l,"\r\n  tick %08x rooms %08x rollback %08x\r\n",U(&tick),U(roomsCode::api),matchPort.rb?U(*matchPort.rb->api):0);
}
void* worker(void*) {
    U written=0,seen=0,still=0,pause=0,files=0;
    bool told=false;
    for(;;) {
        OSSleepTicks(Look*Ms);
        if(pause) --pause;
        if(beats!=seen || broken) {
            if(told) {
                char s[12];
                print(s,sizeof s,"%u s",still/2);
                note("went on after",s);
            }
            seen=beats; still=0; told=false;
        } else if(++still==Still) {
            told=true;
            // The game's thread waits for something, or this one took the processor from it: its registers are kept either way.
            Text l={m->fault,Fault,0};
            begin(l);
            ADD(l,"STANDS STILL: no new frame for 15 s\r\n");
            callers(l,(const U*)game);
            faultN=l.n; changes=changes+1;
            atOnce=true; pause=0;
        }
        if(broken && !saved) { writeCard("pf/plugins/bo-log.txt",m->file,gather()); saved=true;
#ifndef WII_BENCH
            if(idle) { off(); crash(late[0],m->context,late[1],late[2]); }
#endif
            continue;
        }
        if(broken || changes==written || files>=Most || (!atOnce && (!calm || pause))) continue;
        atOnce=false;
        written=changes;
        ++files; pause=Pause;
        writeCard("pf/plugins/bo-log.txt",m->file,gather());
    }
}
void open() {
    if(m) return;
    const U heap=block::freeIn(StockHeap)<sizeof(Mem)+32+Spare?NetworkHeap:StockHeap;
    void* const p=gfHeapManager::alloc((Heaps::HeapType)heap,sizeof(Mem)+32);
    if(!p) return;
    Mem* const at=(Mem*)((U(p)+31)&~31u);
    memset(at,0,sizeof *at);
    game=current();
    m=at;
    char b[160]; Text l={b,sizeof b,0};
    const Clock c=consoleTime();
    ADD(l,"Brawl Online " WII_VERSION " on a Wii, netcode " WII_NETCODE_TEXT ", IOS %08x, %u-%02u-%02u %02u:%02u by the console's clock\r\n",
        *(volatile U*)0x80003140,c.year,c.month,c.day,c.hour,c.minute);
    put(l);
    // Before the network's thread (20) and the game's (16), or a game that runs in circles is never seen.
    // It sleeps, or waits for the card.
    if(OSCreateThread(&m->thread,worker,nullptr,m->stack+Stack,Stack,11,1)) OSResumeThread(&m->thread);
}

// ---- what the game does, seen once a frame
const B* melee() {                            // gmGlobalModeMelee
    const U global=*(volatile U*)0x805a00e0;
    if(!readable(global)) return nullptr;
    const U at=((const U*)global)[2];
    return readable(at)?(const B*)at:nullptr;
}
void fight() {
    char b[240]; Text l={b,sizeof b,0};
    begin(l);
    const PPOM::Session& s=PPOM::g_block.session;
    if(const B* mm=melee()) {
        ADD(l,"fight on stage %u, characters",*(const u16*)(mm+0x1a));
        for(U p=0;p<4;++p) if(mm[0x98+0x5c*p]!=0x3e) ADD(l," %u/%u",mm[0x98+0x5c*p],mm[0x9d+0x5c*p]);
    }
    if(s.state!=PPOM::SS_NONE) {              // online. Not local.screen: it is not SCREEN_MATCH yet
        const GameTicket* const ticket=gameTicket();          // of a room, Ranked or 2v2 only
        ADD(l,", mode %u.%u game %u id %s port %u ping %u,",s.mode,ticket?ticket->mode:0,s.game,ticket?ticket->id:room.match.id,
            room.match.localPort,room.rtt);
        for(U p=0;p<4;++p) if(s.players[p].present) {
            ADD(l," ");
            for(U i=0;i<PPOM::CODE_LEN && s.players[p].code[i];++i) {      // the game's full width letters as plain ones
                U c=s.players[p].code[i];
                if(c>=0xff01) c-=0xfee0;
                ADD(l,"%c",c>32 && c<127?c:'?');
            }
        }
    }
    end(l);
}
void over() {
    if(!matchPort.rb) return;
    const rb::Match& r=*matchPort.rb->match;
    char b[840]; Text l={b,sizeof b,0};
    begin(l);
    ADD(l,"fight over: frames %u rollbacks %u deepest %u waits %u longest %u ms, desyncs %u first %d, failed %u, quit by %u, desynced %u",
        r.frames,r.rollbacks,r.deepest,r.waits,r.longestMs,r.desyncs,r.firstDesync,r.fail,PPOM::g_block.session.quitBy,PPOM::g_block.local.desynced);
    // What a PC's log has of a match too: what a frame costs this console, and whether the delay fits that and the ping.
    if(r.frames) {
        ADD(l,"\r\n  us of 16683: new frame %u again %u save %u restore %u; delay %u at ping %u, fits %u asks %u shift %u up %u down %u"
              "\r\n  late pictures %u hitches %u slips %u no rollback %u, rollbacks by depth",
            r.cpu*4/243,r.again*4/243,r.snapshot*4/243,r.restore*4/243,r.delay,room.rtt,r.fits,r.wants,r.shift,r.ups,r.downs,
            r.lates,r.hitches,r.slips,r.reason);
        for(U n:r.depth) ADD(l," %u",n);
    }
    // Both checksums and our state then: the match's replay played on a PC gives the PC's, and what differs is the cause.
    if(r.desyncs) {
        const rb::Fields& f=r.desynced;
        ADD(l,"\r\n  desync: ours %08x theirs %08x, random %x %x %x",r.mine,r.theirs,f.rng[0],f.rng[1],f.rng[2]);
        for(const auto& q:f.port) if(q[0]!=0xff)
            ADD(l,"\r\n  fighter %u damage %08x stocks %u x %08x y %08x action %x",q[0],q[1],q[2],q[3],q[4],q[5]);
    }
    end(l);
}
}

void note(const char* what,const char* text) {
    if(!m) return;
    char b[176]; Text l={b,sizeof b,0};
    begin(l);
    ADD(l,"%s %s",what,text);
    end(l);
}
void note(const char* what,const U* values,U count) {
    if(!m) return;
    char b[264]; Text l={b,sizeof b,0};
    begin(l);
    ADD(l,"%s",what);
    while(count--) ADD(l," %x",*values++);
    end(l);
}
void tick(U ms) {
    clockMs=ms;
    beats=beats+1;
    static char scene[24],told[96];
    static bool fighting;
    const char* const now=Online::currentSceneName();
    if(!m) { if(!Online::inScene("muMenuMain")) return; open(); if(!m) return; }
    if(!alike(scene,now,sizeof scene-1)) {
        const bool was=fighting,is=Online::inScene("scMelee");
        fighting=is;
        print(scene,sizeof scene,"%s",now);
        // The Sound and the Network heap, the plugins' and the log's own.
        char b[120]; Text l={b,sizeof b,0};
        begin(l);
        ADD(l,"scene %s, free KB %u %u %u %u",scene,block::freeIn(block::SoundHeap.heap)>>10,block::freeIn(6)>>10,
            block::freeIn(60)>>10,block::freeIn(StockHeap)>>10);
        end(l);
        if(was) over();
        if(is) { fight(); atOnce=true; }      // the file says which fight it was, should the console stop altogether
        calm=!is;
    }
    // What the ONLINE page says instead of its caption: why there is no connection.
    const char* const why=menu.loginNotice?menu.loginNotice:"";
    if(!alike(told,why,sizeof told-1)) { print(told,sizeof told,"%s",why); if(*why) note("says",told); }
}
// Up to 6 s for the file: the crash may have the card's lock. Interrupts are on meanwhile.
void waitForFile(U s) {
    broken=true;
    asm volatile("ori 0,%0,0xa002\n\tmtmsr 0\n\tisync"::"b"(s):"0","memory");
    for(U i=0;i<60 && !saved;++i) OSSleepTicks(100*Ms);
    off();
}
#ifndef WII_BENCH
[[noreturn]] void screen() {
    waitForFile(off());
    crash(late[0],m->context,late[1],late[2]);
    for(;;) ;
}
// A crash with interrupts off: in an interrupt's handler, or in rollback's own trap. Nobody may sleep there, so the log had
// nothing of it, and the console just stood still. The thread that was running goes on here instead, on a stack of its own:
// what it did is lost either way. With none running (all of them waited) the scheduler takes the log's, which then shows the
// screen. If the interrupt comes again and crashes again, `broken` sends it straight there.
[[noreturn]] void goOn() {
    U small; asm volatile("mr %0,13":"=r"(small));
    *(volatile int*)(small-0x3d30)=0;                                                // threads may change (OSEnableScheduler)
    OSThread* const t=current();
    *(volatile U*)0x800000d4=U(t); *(volatile U*)0x800000c0=U(t)&0x3fffffff;         // its context is the current one again
    if(!t) { idle=broken=true; }
    asm volatile("mr 1,%0\n\tli 0,0\n\tstw 0,0(1)\n\tli 3,0\n\tmtlr %1\n\tblr"                  // or SelectThread(no yield)
        ::"r"((U(m->spare+sizeof m->spare)-16)&~15u),"r"(t?U(&screen):0x801e0a80u):"r0","r3","memory");
    __builtin_unreachable();
}
#endif
// The game's handler for what nobody else handled (0x801d8a44) ends in a screen and a console to be switched off: the file
// is written first. That needs the other threads, as the test bench's does (bench.cpp).
void* keepCrash(U which,void* context,U dsisr,U dar) {
    const U* const c=(const U*)context;
    // 8: the decrementer, no crash. Not for the log's own thread, nor where interrupts were off: nobody may sleep there.
    if(which==8 || !m || !c || broken || current()==&m->thread) return context;
    const U s=off();
    memcpy(m->context,context,sizeof m->context);
    Text l={m->fault,Fault,0};
    begin(l);
    ADD(l,"CRASH %u address %08x dsisr %08x in %s thread, scene %s\r\n",which,dar,dsisr,current()==game?"the game's":"another",
        Online::currentSceneName());
    callers(l,c);
    ADD(l,"  registers");
    for(U i=0;i<32;++i) ADD(l," %x",c[i]);
    ADD(l,"\r\n");
    faultN=l.n;
#ifdef WII_LOCAL
    OSReport("[BO-Fault] %s",m->fault);
#endif
    if(c[0x19c/4]&0x8000) waitForFile(s);
#ifndef WII_BENCH
    else { late[0]=which; late[1]=dsisr; late[2]=dar; goOn(); }
#endif
    return m->context;
}
void crashed(U which,void* context,U dsisr,U dar) { crash(which,keepCrash(which,context,dsisr,dar),dsisr,dar); }
}
}
#endif
