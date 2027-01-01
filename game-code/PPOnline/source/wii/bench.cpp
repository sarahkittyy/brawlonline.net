// The console's end of the test bench: include/wii/bench.h. One thread with a UDP socket of its own; every datagram is a
// question of the PC's and gets one answer, so a lost one is asked again. All of it is in the Sound heap, outside the
// rollback's state. Everything the PC works out itself (frames, scenes, pictures, names of functions) it does from memory.
#ifdef WII_BENCH
#include "wii/bench.h"
#include "wii/block.h"
#include "wii/network.h"
#include "wii/game_log.h"
#include "wii/so_nowait.h"
#include "wii/rb_api.h"
#include <gf/gf_heap_manager.h>
#include <OS/OSThread.h>
#include <OS/OSCache.h>
#include <IPC/ipcclt.h>
#include <memory.h>
namespace wii { namespace bench {
namespace {
using U=unsigned; using B=unsigned char;
enum : U { Magic=0x424f4231 /* "BOB1" */,Port=43326,Ms=60750,Data=1408,Samples=1024,Look=24,Steps=64,Stack=6144,Forget=10000 };
enum Op : B { Hello,Read,Write,Pad,Script,Release,Profile,Leave,Call };   // Call: a function written there before (tools/wii/bench_try.py)
struct Head { U magic,id; B op,port; unsigned short size; U address; };
// What Hello answers. The PC reads the samples from memory: `taken` counts them, the ring has the last 1024.
struct State { U version,polls,ticks,samples,taken,period,module,running,refused; int error; U result,faults,fault[16]; };   // refused: answers IOS did not send, and its last word
struct Step { gca::PadStatus pad; unsigned short hold,free; };
struct PortState { bool on; B step,steps; unsigned short left; gca::PadStatus steady; Step script[Steps]; };
struct Alarm { U words[12]; };
struct Mem {
    B in[1536],out[1536];                    // each buffer on cache lines of its own: IOS writes some
    U arg[16],addr[8];
    IPCIOVector vec[4];
    B es[0x240];
    B stack[Stack];
    OSThread thread;
    Alarm alarm;
    PortState port[4];
    U done[8];                               // the last questions that pressed something, by their number
    U sample[Samples][Look];
    alignas(16) B spare[1024];               // forget()'s
};
alignas(32) char top[32]="/dev/net/ip/top",esPath[32]="/dev/es";
Mem* m;
volatile U polls,taken;
U refused,result;
U faults,fault[16];                        // crashes, and the last: which, pc, lr, dar, dsisr, r1, r3, r4, r31, up to seven callers
int device=-1,fd=-1;
int error;
U period;
volatile bool leaving;
typedef void (*Handler)(void*,void*);
const auto createAlarm=(void(*)(void*))0x801D6698;
const auto periodicAlarm=(void(*)(void*,s64,s64,Handler))0x801D6968;
const auto cancelAlarm=(void(*)(void*))0x801D69EC;
inline U now() { U t; asm volatile("mftb %0":"=r"(t)); return t; }
inline U off() { U s; asm volatile("mfmsr %0; rlwinm 0,%0,0,17,15; mtmsr 0":"=r"(s)::"0","memory"); return s; }
inline void on(U s) { asm volatile("mtmsr %0":: "r"(s):"memory"); }
inline bool inStack(U a) { return !(a&3) && ((a>=0x80004000u && a<0x81800000u) || (a>=0x90000000u && a<0x93400000u)); }
// In the timer's interrupt: where the console was, and who called. The first one's lowest bit: in a frame played again.
void sampled(void*,void* context) {
    const U* c=(const U*)context;
    U* to=m->sample[taken%Samples];
    to[0]=c[0x198/4]|(rb::api && *rb::api->rerun?1:0);
    to[1]=c[0x84/4];
    U sp=c[1],n=2;
    while(n<Look && inStack(sp)) {
        const U up=*(const U*)sp;
        if(up<=sp || !inStack(up)) break;
        to[n++]=((const U*)up)[1]; sp=up;
    }
    while(n<Look) to[n++]=0;
    taken=taken+1;
}
void profile(U ticks) {
    if(period) cancelAlarm(&m->alarm);
    period=0;
    if(!ticks) return;
    period=ticks<6000?6000:ticks;            // 10,000 a second at most
    createAlarm(&m->alarm);
    U high,low,again;
    do asm volatile("mftbu %0\n\tmftb %1\n\tmftbu %2":"=r"(high),"=r"(low),"=r"(again)); while(high!=again);
    periodicAlarm(&m->alarm,s64((unsigned long long)high<<32|low)+period,period,sampled);
}
bool readable(U a,U n) {
    if(a>>16==0xcc00 || a>>16==0xcd00) return n<=64;                    // the hardware's registers
    const U p=a&0x3fffffff,bank=a>>28;
    if(bank!=8 && bank!=9 && bank!=0xc && bank!=0xd) return false;
    return p<0x10000000?p+n<=0x01800000:p>=0x10000000 && p+n<=(U(MEM2_END)&0x3fffffff);
}
void copyWords(void* to,U from,U n) {
    if(!((from|n)&3)) { for(U i=0;i<n;i+=4) *(U*)((B*)to+i)=*(volatile U*)(from+i); return; }
    for(U i=0;i<n;++i) ((B*)to)[i]=*(volatile B*)(from+i);
}
void press(PortState& p,const B* data,U n,bool script) {
    const U s=off();
    if(script) {
        p.steps=B(n/sizeof(Step)<Steps?n/sizeof(Step):Steps);
        memcpy(p.script,data,p.steps*sizeof(Step));
        p.step=0; p.left=p.script[0].hold;
        memset(&p.steady,0,sizeof p.steady);
    } else { p.steps=0; memcpy(&p.steady,data,sizeof p.steady); }
    p.on=true;
    on(s);
}
void release() { const U s=off(); for(auto& p:m->port) p.on=false; on(s); }
// The Homebrew Channel, whichever version is there: as Brawl's own way to the Wii Menu (ES), with another title.
int toHomebrew() {
    static const U low[]={0x4f484243,0x4c554c5a,0xaf1bf516,0x4a4f4449,0x48415858};   // OHBC, LULZ, 1.0.7, JODI, HAXX
    const int fd=IOS_Open(esPath,IPC_OPEN_NONE);
    if(fd<0) return fd;
    int rc=-1;
    U* const id=(U*)m->es; U* const count=(U*)(m->es+32); B* const view=m->es+64;
    for(U title:low) {
        id[0]=0x00010001; id[1]=title; *count=0;
        m->vec[0]={id,8}; m->vec[1]={count,4};
        rc=IOS_Ioctlv(fd,0x12,1,1,m->vec);
        if(rc<0 || !*count) continue;
        *count=1;
        m->vec[0]={id,8}; m->vec[1]={count,4}; m->vec[2]={view,0xd8};
        rc=IOS_Ioctlv(fd,0x13,2,1,m->vec);
        if(rc<0) continue;
        m->vec[0]={id,8}; m->vec[1]={view,0xd8};
        rc=IOS_Ioctlv(fd,0x08,2,0,m->vec);   // the console starts anew: no answer when it works
    }
    IOS_Close(fd);
    return rc;
}
U answer(const Head& h,const B* data,B* out) {
    // Asked again because the answer was late: a script must not start over (over Wi-Fi one in fifty is).
    bool again=false;
    if(h.op>=Pad && h.op!=Profile) { again=m->done[h.id%8]==h.id; m->done[h.id%8]=h.id; }
    switch(again?B(Hello):h.op) {
    case Read:
        if(h.size>Data || !readable(h.address,h.size)) return ~0u;
        copyWords(out,h.address,h.size);
        return h.size;
    case Write: {
        if(h.size>Data || h.address>>28<8 || h.address>>28>9 || !readable(h.address,h.size)) return ~0u;
        if(!((h.address|h.size)&3)) for(U i=0;i<h.size;i+=4) *(volatile U*)(h.address+i)=*(const U*)(data+i);
        else for(U i=0;i<h.size;++i) *(volatile B*)(h.address+i)=data[i];
        DCFlushRange((void*)h.address,h.size); ICInvalidateRange((void*)h.address,h.size);
        return 0;
    }
    case Pad: if(h.port>3 || h.size!=sizeof(gca::PadStatus)) return ~0u; press(m->port[h.port],data,h.size,false); break;
    case Script: if(h.port>3 || h.size<sizeof(Step)) return ~0u; press(m->port[h.port],data,h.size,true); break;
    case Release: release(); break;
    case Profile: if(h.address!=period) profile(h.address); break;
    case Leave: leaving=true; break;
    case Call: {
        if(h.size!=16 || (h.address&3) || !readable(h.address,4)) return ~0u;
        const U* a=(const U*)data;
        result=((U(*)(U,U,U,U))h.address)(a[0],a[1],a[2],a[3]);
        break;
    }
    default: break;
    }
    const State s={2,polls,now(),U(m->sample),taken,period,U(rb::api),
        U(m->port[0].steps)|U(m->port[1].steps)<<8|U(m->port[2].steps)<<16|U(m->port[3].steps)<<24,refused,error,result,faults,{}};
    memcpy(out,&s,sizeof s);
    memcpy(out+sizeof s-sizeof fault,fault,sizeof fault);
    return sizeof s;
}
void* worker(void*) {
    if(fd<0) waitForNetwork([]{ return false; });
    U flags=0,heard=now(),quiet=0;
    for(;;) {
        if(fd<0) {
            device=IOS_Open(top,IPC_OPEN_NONE);
            U* a=m->arg;
            a[0]=2; a[1]=2; a[2]=0;
            fd=device<0?-1:IOS_Ioctl(device,15,a,12,nullptr,0);
            if(fd>=0) {
                flags=neverWait(device,fd,a);
                a[0]=fd; a[1]=1; a[2]=0x08020000|Port; a[3]=0;
                if(IOS_Ioctl(device,2,a,16,nullptr,0)) { a[0]=fd; IOS_Ioctl(device,3,a,4,nullptr,0); fd=-1; }
            }
            if(fd<0) { if(device>=0) IOS_Close(device); OSSleepTicks(1000*Ms); continue; }
            netNote("bench",fd);
        }
        m->arg[0]=fd; m->arg[1]=flags;
        m->addr[0]=0x08020000; m->addr[1]=0;
        m->vec[0]={m->arg,8}; m->vec[1]={m->in,1500}; m->vec[2]={m->addr,8};
        const int n=IOS_Ioctlv(device,12,1,2,m->vec);
        if(n<=0) {
            // Asked a moment ago: again in half a millisecond. Else a look every 10 ms, which a match does not notice.
            if(quiet<200) ++quiet;
            if(now()-heard>Forget*Ms) release();         // the PC went away with a button held
            OSSleepTicks(quiet<200?Ms/2:10*Ms);
            continue;
        }
        const Head h=*(const Head*)m->in;            // a copy: a question that crashes this thread is not answered again
        if(m->addr[1]!=WII_BENCH || U(n)<sizeof h || h.magic!=Magic || (h.op!=Read && U(n)<sizeof h+h.size)) continue;
        heard=now(); quiet=0;
        Head* r=(Head*)m->out;
        *r=h;
        const U size=answer(h,m->in+sizeof h,m->out+sizeof h);
        r->port=size==~0u; r->size=size==~0u?0:(unsigned short)size;
        const U port=m->addr[0]&0xffff;
        m->arg[0]=fd; m->arg[1]=0; m->arg[2]=1; m->arg[3]=0x08020000|port; m->arg[4]=WII_BENCH;
        m->vec[0]={m->out,sizeof h+r->size}; m->vec[1]={m->arg,SendArguments};
        const int sent=IOS_Ioctlv(device,13,2,0,m->vec);
        if(sent<0) { ++refused; error=sent; }
        if(leaving) { leaving=false; OSSleepTicks(100*Ms); profile(0); netNote("homebrew",toHomebrew()); }
    }
}
}
// For a crash with interrupts off: in an interrupt's handler, or in rollback's own trap, whose small stack is used again at
// the next store. The thread that ran then, if one did, is left behind, and the scheduler takes the next one as if there
// had been none. Without this the sleep below came where nobody may sleep, and the whole console stood still without a word.
[[noreturn]] void forget() {
    U small; asm volatile("mr %0,13":"=r"(small));
    *(volatile int*)(small-0x3d30)=0;                                                // threads may change (OSEnableScheduler)
    *(volatile U*)0x800000e4=*(volatile U*)0x800000d4=*(volatile U*)0x800000c0=0;    // no thread, no context
    asm volatile("mr 1,%0\n\tli 0,0\n\tstw 0,0(1)\n\tli 3,0\n\tmtlr %1\n\tblr"            // SelectThread(no yield)
        ::"r"((U(m->spare+sizeof m->spare)-16)&~15u),"r"(0x801e0a80u):"r0","r3","memory");
    __builtin_unreachable();
}
// Instead of the game's crash screen, which ends in a console that has to be switched off by hand: the thread that
// crashed stays where it is, the others go on, and the PC reads what happened and calls the console home. This thread
// itself starts over.
void (*crash)(U,void*,U,U);
void crashed(U which,void* context,U dsisr,U dar) {
    const U* c=(const U*)context;
    if(which==8 || !m || !c) { crash(which,context,dsisr,dar); return; }
    const U s=off();
    ++faults;
    const U at[]={which,c[0x198/4],c[0x84/4],dar,dsisr,c[1],c[3],c[4],c[31]};
    memset(fault,0,sizeof fault); memcpy(fault,at,sizeof at);
    U sp=c[1];
    for(U i=9;i<16 && !(sp&3) && readable(sp,8);++i) {
        const U up=*(const U*)sp;
        if((up&3) || up<=sp || !readable(up,8)) break;
        fault[i]=((const U*)up)[1]; sp=up;
    }
    if(*(OSThread* volatile*)0x800000e4==&m->thread)
        asm volatile("mr 1,%0\n\tli 0,0\n\tstw 0,0(1)\n\tmtlr %1\n\tori 3,%2,0xa002\n\tmtmsr 3\n\tisync\n\tblr"
            ::"r"((U(m->stack+Stack)-16)&~15u),"r"(U(&worker)),"b"(s):"r3","memory");
    gamelog::keepCrash(which,context,dsisr,dar);
    if(!(c[0x19c/4]&0x8000)) forget();
    asm volatile("ori 0,%0,0xa002\n\tmtmsr 0\n\tisync"::"b"(s):"0","memory");
    for(;;) OSSleepTicks(1000*Ms);
}
void tick() {
    static U frames;
    if(m || !*(void* volatile*)0x805A01D0 || ++frames<150) return;       // after the adapter's (gcadapter.cpp)
    frames=0;
    if(block::freeIn(block::SoundHeap.heap)<sizeof(Mem)+block::SoundHeap.keep) return;
    Mem* const p=(Mem*)gfHeapManager::alloc((Heaps::HeapType)block::SoundHeap.heap,sizeof(Mem)+32);
    if(!p) return;
    Mem* const at=(Mem*)((U(p)+31)&~31u);
    memset(at,0,sizeof *at);
    m=at;
    if(OSCreateThread(&m->thread,worker,nullptr,m->stack+Stack,Stack,13,1)) OSResumeThread(&m->thread);
}
unsigned pads(gca::PadStatus* status,unsigned motors) {
    polls=polls+1;
    if(!m) return motors;
    const U s=off();
    for(U n=0;n<4;++n) {
        PortState& p=m->port[n];
        if(!p.on) continue;
        status[n]=p.steady;
        if(p.steps) {
            status[n]=p.script[p.step].pad;
            if(p.left<2) { if(++p.step>=p.steps) p.steps=0; else p.left=p.script[p.step].hold; }
            else --p.left;
        }
        status[n].err=0;
        motors|=0x80000000u>>n;
    }
    on(s);
    return motors;
}
} }
#endif
