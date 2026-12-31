// GameCube controllers on the Wii U's adapter: include/wii/gcadapter.h.
//
// The adapter is a HID device (057e:0337) with one interrupt endpoint in (0x81) and one out (0x02). The byte 0x13
// starts it; from then it answers every 8 ms with 0x21 and 9 bytes for each port: its kind (0x10 wired, 0x20
// WaveBird; 0x04 set: the grey plug is in, there is power for rumble), two bytes of buttons, two sticks, two
// triggers. 0x11 and a byte for each port sets the rumble.
//
// /dev/usb/hid is version 5 on IOS 57 to 59 (what the Homebrew Channel starts Brawl with) and 4 on 37 to 56 (some
// cIOS the game runs on from USB). Both answer "device change" only when one comes or goes: this thread sleeps in
// that call, so a console without an adapter spends nothing on it, in a match least of all.
//
// Everything it keeps is in the Sound heap, outside the rollback's state: which controller moved is this machine's
// own, and the frame's input comes from the game's pad pass as always (PADRead, hooked in online.cpp).
#ifdef WII_PLAYER
#include "wii/gcadapter.h"
#include "wii/block.h"
#include <gf/gf_heap_manager.h>
#include <OS/OSThread.h>
#include <IPC/ipcclt.h>
#include <memory.h>
#include <string.h>
namespace wii { namespace gca {
namespace {
using U=unsigned; using B=unsigned char;
enum : U { Id=0x057e0337,Report=37,Ms=60750,ListBytes=0x600,Stack=4096,
           Glitch=3,OriginReads=3,OriginWait=500*Ms,Keep=150*Ms,Recalibrate=3000*Ms,Silent=1500*Ms };
struct Port { bool here,haveOrigin; B empty,steady,origin[6],last[6]; U since,held,left; PadStatus pad; };
struct Mem {
    B list[ListBytes];                       // the devices; v4 wants this size, v5 takes 0x180
    B dev[64],par[96],inMsg[64],outMsg[64],in[64],out[32],vecIn[32],vecOut[32]; // each on lines of its own: IOS writes some
    B stack[Stack];
    OSThread thread;
    Port port[4];
};
alignas(32) char path[32]="/dev/usb/hid";
Mem* m;
int fd,version;
U device;
volatile U heard;
volatile B want[4],busy;
B sent[4],used;
bool tried;
typedef s32 (*IoctlvAsync)(s32,s32,s32,s32,IPCIOVector*,s32 (*)(s32,void*),void*);
typedef s32 (*IoctlAsync)(s32,s32,void*,s32,void*,s32,s32 (*)(s32,void*),void*);
const IoctlvAsync ioctlvAsync=(IoctlvAsync)0x80212FAC;   // RSBE01 rev 2, checked in tick()
const IoctlAsync ioctlAsync=(IoctlAsync)0x80212C08;

inline U now() { U t; asm volatile("mftb %0":"=r"(t)); return t; }
inline U off() { U s; asm volatile("mfmsr %0; rlwinm 0,%0,0,17,15; mtmsr 0":"=r"(s)::"0","memory"); return s; }
inline void on(U s) { asm volatile("mtmsr %0":: "r"(s):"memory"); }
inline U phys(const void* p) { return U(p)&0x3fffffff; }
s32 sentIt(s32,void*) { busy=0; return 0; }

void message(B* b,bool to,const void* data,U n) {
    U* w=(U*)b;
    memset(b,0,64);
    if(version==5) { w[0]=device; w[2]=to; }
    else { w[4]=device; w[5]=to?0x02:0x81; w[6]=n; w[7]=phys(data); }
}
int read() {
    message(m->inMsg,false,m->in,Report);
    if(version==4) {
        DCFlushRange(m->in,sizeof m->in);      // out of the cache; nothing looks at it until the answer
        return IOS_Ioctl(fd,3,m->inMsg,32,nullptr,0);
    }
    IPCIOVector* v=(IPCIOVector*)m->vecIn;   // (the call leaves physical addresses in it: made again each time)
    v[0].base=m->inMsg; v[0].length=64; v[1].base=m->in; v[1].length=Report;
    return IOS_Ioctlv(fd,19,1,1,v);
}
// Not waited for: the next read is asked for in time.
int write(U n) {
    message(m->outMsg,true,m->out,n);
    DCFlushRange(m->out,sizeof m->out);
    busy=1;
    int r;
    if(version==4) r=ioctlAsync(fd,4,m->outMsg,32,nullptr,0,sentIt,nullptr);
    else {
        IPCIOVector* v=(IPCIOVector*)m->vecOut;
        v[0].base=m->outMsg; v[0].length=64; v[1].base=m->out; v[1].length=n;
        r=ioctlvAsync(fd,19,2,0,v,sentIt,nullptr);
    }
    if(r<0) busy=0;
    return r;
}
bool wake() {
    if(version==5) {                         // resume it, then its parameters: IOS learns its endpoints there
        U* w=(U*)m->dev;
        memset(w,0,64); w[0]=device; w[2]=1;
        if(IOS_Ioctl(fd,16,w,32,nullptr,0)<0) return false;
        w[2]=0;
        if(IOS_Ioctl(fd,3,w,32,m->par,96)<0) return false;
    }
    m->out[0]=0x13;
    if(write(1)<0) return false;
    for(U i=0;busy && i<100;++i) OSSleepTicks(2*Ms);
    return !busy;
}
// The sticks and triggers at rest, which the SDK takes off a GameCube port's controller itself. The first readings
// of a real adapter can be far off with nobody touching the stick: three near each other, at rest.
bool origin(Port& p,const B* d,U t) {
    bool rest=true,near=p.since!=0 && p.steady;
    if(!p.since) { p.since=t|1; p.steady=0; }
    for(U i=0;i<6;++i) {
        const int step=int(d[i])-p.last[i];
        rest=rest && (i<4?d[i]>=96 && d[i]<=160:d[i]<=80);
        near=near && step>=-3 && step<=3;
        p.last[i]=d[i];
    }
    p.steady=!rest?0:near?p.steady+1:1;
    if(p.steady>=OriginReads) memcpy(p.origin,d,6);
    else if(t-p.since>=OriginWait) { memset(p.origin,128,4); p.origin[4]=p.origin[5]=32; }
    else return false;
    return p.haveOrigin=true;
}
void take(const B* r) {
    static const B First[8]={8,9,10,11,0,1,2,3};   // A B X Y left right down up: PAD's bits
    static const B Second[4]={12,4,5,6};           // Start Z R L
    const U t=now(),s=off();
    for(U n=0;n<4;++n) {
        const B* d=r+1+9*n;
        Port& p=m->port[n];
        if(!(d[0]&0x30)) {
            if(p.here && ++p.empty>Glitch) { p.here=false; p.left=t; want[n]=0; }
            p.since=p.held=0;
            continue;
        }
        if(!p.here && p.haveOrigin && t-p.left>=Keep) p.haveOrigin=false;
        if(!p.haveOrigin && !origin(p,d+3,t)) continue;
        U b=0;
        for(U i=0;i<8;++i) if(d[1]>>i&1) b|=1u<<First[i];
        for(U i=0;i<4;++i) if(d[2]>>i&1) b|=1u<<Second[i];
        if((b&0x1c00)!=0x1c00) p.held=0;           // X, Y and Start for 3 seconds: a new origin, as on the console's ports
        else if(!p.held) p.held=t|1;
        else if(t-p.held>=Recalibrate) { memcpy(p.origin,d+3,6); p.held=t|1; }
        p.pad.button=(unsigned short)b;
        for(U i=0;i<4;++i) { const int v=int(d[3+i])-p.origin[i]; p.pad.stick[i]=(signed char)(v<-128?-128:v>127?127:v); }
        for(U i=0;i<2;++i) p.pad.trigger[i]=d[7+i]>p.origin[4+i]?d[7+i]-p.origin[4+i]:0;
        if(!(d[0]&4)) want[n]=0;                   // (no power for it)
        p.here=true; p.empty=0;
    }
    heard=t;
    on(s);
}
void play() {
    U bad=0;
    memset(sent,0xff,4);                           // (not known: the first report's turn sends it)
    while(bad<5) {
        const int n=read();
        if(n<0 || (n && n<int(Report)) || m->in[0]!=0x21) { ++bad; OSSleepTicks(2*Ms); continue; }
        bad=0;
        take(m->in);
        m->in[0]=0;
        B w[4];
        for(U i=0;i<4;++i) w[i]=want[i];
        if(!busy && memcmp(w,sent,4)) { memcpy(sent,w,4); m->out[0]=0x11; memcpy(m->out+1,w,4); write(5); }
    }
    const U s=off();
    memset(m->port,0,sizeof m->port);
    for(U i=0;i<4;++i) want[i]=0;
    on(s);
}
bool find(int n) {
    const U* w=(const U*)m->list;
    if(version==5) {
        for(int i=0;i<n && i<32;++i) if(w[3*i+1]==Id) { device=w[3*i]; return true; }
        return false;
    }
    for(U i=0;i+5<=ListBytes/4;) {                 // an entry: its size, the device, its descriptors
        const U size=w[i];
        if(size<20 || (size&3) || size>ListBytes-4*i) break;
        if(w[i+4]==Id) { device=w[i+1]; return true; }
        i+=size/4;
    }
    return false;
}
void* worker(void*) {
    fd=IOS_Open(path,IPC_OPEN_NONE);
    if(fd<0) return nullptr;                       // (no USB controllers on this IOS)
    if(IOS_Ioctl(fd,6,nullptr,0,nullptr,0)==0x40001) version=4;
    else {
        memset(m->list,0,32);
        if(IOS_Ioctl(fd,0,nullptr,0,m->list,32)>=0 && *(const U*)m->list==0x50001) version=5;
    }
    for(U fails=0;version && fails<10;) {
        memset(m->list,0xff,ListBytes);
        const int n=IOS_Ioctl(fd,version==5?1:0,nullptr,0,m->list,version==5?0x180:ListBytes);   // until one comes or goes
        if(n<0) { ++fails; OSSleepTicks(500*Ms); continue; }
        fails=0;
        if(version==5) IOS_Ioctl(fd,6,nullptr,0,nullptr,0);
        if(!find(n)) continue;
        for(U i=0;i<3;++i) {                       // (one that stops and is still there is started again)
            OSSleepTicks(500*Ms);
            if(wake()) play();
        }
    }
    IOS_Close(fd);
    return nullptr;
}
}
void tick() {
    static U frames;
    if(tried || !*(void* volatile*)0x805A01D0 || ++frames<120) return;   // g_sndSystem: its heap is laid out
    if(block::freeIn(block::SoundHeap.heap)<sizeof(Mem)+block::SoundHeap.keep) return;
    tried=true;
    if(*(const volatile U*)0x80212FAC!=0x9421ffd0 || *(const volatile U*)0x80212C08!=0x9421ffc0) return;
    Mem* const p=(Mem*)gfHeapManager::alloc((Heaps::HeapType)block::SoundHeap.heap,sizeof(Mem)+32);
    if(!p) return;
    m=(Mem*)((U(p)+31)&~31u);
    memset(m,0,sizeof *m);
    if(OSCreateThread(&m->thread,worker,nullptr,m->stack+Stack,Stack,8,1)) OSResumeThread(&m->thread);
}
unsigned fill(PadStatus* status) {
    U bits=0;
    if(!heard) return 0;
    const U s=off();
    used=0;
    if(now()-heard<Silent) for(U n=0;n<4;++n) if(status[n].err==-1 && m->port[n].here) {
        status[n]=m->port[n].pad;
        used|=1u<<n; bits|=0x80000000u>>n;
    }
    on(s);
    return bits;
}
void rumble(int chan,bool go) { if(U(chan)<4 && (used>>chan&1)) want[chan]=go; }
} }
#endif
