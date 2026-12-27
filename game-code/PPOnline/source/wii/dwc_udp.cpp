#include "wii/udp.h"
#include "wii/so_nowait.h"
#include "wii/suggest.h"
#ifdef WII_PLAYER
#include "wii/network.h"
#endif
#include <revolution/types.h>
#include <OS/OSThread.h>
#include <OS/OSError.h>
#include <IPC/ipcclt.h>
namespace wii {
#ifdef WII_PLAYER
NetCost netCost;
#endif
#ifndef WII_STAGING
bool takeLive(unsigned&,void*);
#endif
namespace {
// Brawl's DWC wrappers are inactive on the offline P+ boot path. Open
// the IOS UDP device on our sole network thread. IPC buffers own their
// cache lines and never alias the game-side rings.
enum { Bind=2,Close=3,Recv=12,Send=13,Socket=15 };
alignas(32) char path[32]="/dev/net/ip/top";
alignas(32) IPCIOVector vec[4];
alignas(32) unsigned arg[16];
alignas(32) unsigned addr[8];
alignas(32) unsigned char payload[1504];
unsigned ticks() { unsigned t; asm volatile("mftb %0":"=r"(t)); return t; }
struct IosUdp {
    int device,fd;
    unsigned receiveFlags;
    bool bindPort(unsigned short port) {
        device=IOS_Open(path,IPC_OPEN_NONE);
        if(device<0) { OSReport("[BO-Wii] net open %d\n",device); return false; }
        arg[0]=2; arg[1]=2; arg[2]=0;
        fd=IOS_Ioctl(device,Socket,arg,12,nullptr,0);
        if(fd<0) { OSReport("[BO-Wii] socket %d\n",fd); return false; }
        receiveFlags=neverWait(device,fd,arg);
        arg[0]=fd; arg[1]=1; arg[2]=0x08020000|port; arg[3]=0;
        int rc=IOS_Ioctl(device,Bind,arg,16,nullptr,0);
        OSReport("[BO-Wii] UDP bind result=%d port=%u\n",rc,unsigned(port));
        return rc==0;
    }
    int write(Endpoint to,const void* bytes,unsigned n) {
        if(n>MaxUdp) return -1;
        for(unsigned i=0;i<n;++i) payload[i]=((const unsigned char*)bytes)[i];
        arg[0]=fd; arg[1]=0; arg[2]=1;
        arg[3]=0x08020000|to.port; arg[4]=to.ip;
        vec[0]={payload,n}; vec[1]={arg,SendArguments};
        const unsigned at=ticks();
        const int rc=IOS_Ioctlv(device,Send,2,0,vec);
#ifdef WII_PLAYER
        const unsigned took=ticks()-at;
        ++netCost.sends; netCost.ticks+=took; netCost.bytes+=n;
        if(took>netCost.most) netCost.most=took;
#endif
        return rc;
    }
    int read(Endpoint& from,void* bytes,unsigned n) {
        if(n>sizeof(payload)) return -1;
        arg[0]=fd; arg[1]=receiveFlags;
        addr[0]=0x08020000; addr[1]=0;
        vec[0]={arg,8}; vec[1]={payload,n}; vec[2]={addr,8};
        const unsigned at=ticks();
        int got=IOS_Ioctlv(device,Recv,1,2,vec);
        if(got==-6) return 0;
#ifdef WII_PLAYER
        ++netCost.got; netCost.gotTicks+=ticks()-at;
#endif
        if(got<=0 || unsigned(got)>n || ((addr[0]>>16)&255)!=2) return -1;
        from={addr[1],(unsigned short)addr[0]};
        for(int i=0;i<got;++i) ((unsigned char*)bytes)[i]=payload[i];
        return got;
    }
    void closePort() {
        if(fd>=0) { arg[0]=fd; IOS_Ioctl(device,Close,arg,4,nullptr,0); fd=-1; }
        if(device>=0) { IOS_Close(device); device=-1; }
    }
};
// The network worker's stack: 1,320 bytes was its deepest in a bench set with input suggestions (e64b-r40-sg1,
// filled with 0xA5 first in test builds); 4 KB leaves three times that (8 KB until 2026-12-20).
alignas(32) unsigned char stack[4096];
#ifdef WII_LOCAL
}
// The bench: the worker's stack, filled with 0xA5 before the thread starts (how deep it went).
extern "C" { unsigned char* boWorkerStack; unsigned boWorkerStackSize; }
namespace {
#endif
alignas(32) OSThread thread;
Transport session;
bool active;
#ifndef WII_STAGING
// Only the IOS worker resolves the service. No network destination is
// accepted from a card profile. Publish LAN text before Searching.
static char* localAddress;
#ifdef WII_LOCAL
static bool resolvePlayer(Endpoint& server) {
    server={0x7f000001,43314};
    unsigned i=0;
    for(char c:"127.0.0.1:43323") localAddress[i++]=c;
    return true;
}
#else
alignas(32) char officialHost[32]="mm.brawlonline.net";
alignas(32) unsigned dns[0x460/4];
static bool resolvePlayer(Endpoint& server) {
    int device=IOS_Open(path,IPC_OPEN_NONE);
    if(device<0) return false;
    int rc=IOS_Ioctl(device,17,officialHost,sizeof(officialHost),dns,sizeof(dns));
    unsigned local=IOS_Ioctl(device,16,nullptr,0,nullptr,0);
    IOS_Close(device);
    if(rc || !local || local>=0xe0000000u || !dns[0x340/4]) return false;
    server={dns[0x110/4],43113};
    if(!server.valid() || server.ip>>24==127) return false;
    char* p=localAddress;
    for(int shift=24;shift>=0;shift-=8) {
        unsigned n=(local>>shift)&255;
        if(n>=100) *p++='0'+n/100;
        if(n>=10) *p++='0'+n/10%10;
        *p++='0'+n%10;
        if(shift) *p++='.';
    }
    for(char c:":43323") *p++=c;
    return true;
}
#endif
#endif
#ifndef WII_STAGING
// Separate ephemeral socket. Never redirect a match packet to the log listener.
static void pumpLog(IosUdp& out) {
    unsigned ip;
    unsigned char packet[64];
    if(!takeLive(ip,packet)) return;
    if(out.fd<0 && !out.bindPort(0)) { out.closePort(); return; }
    out.write({ip,43282},packet,sizeof packet);
}
#endif
void* worker(void* logOnly) {
#ifndef WII_STAGING
    IosUdp log={-1,-1};
    if(logOnly) {
        while(!__atomic_load_n(&session.stop,__ATOMIC_ACQUIRE)) {
            pumpLog(log);
            OSSleepTicks(3037500);
        }
        log.closePort();
        return nullptr;
    }
#ifdef WII_PLAYER
    if(localAddress) {                          // network.cpp starts it; the first search is often sooner
        const int device=IOS_Open(path,IPC_OPEN_NONE);
        if(device>=0) {
            waitForAddress(device,[]{ return __atomic_load_n(&session.stop,__ATOMIC_ACQUIRE)!=0; });
            IOS_Close(device);
        }
    }
#endif
    if(localAddress && !resolvePlayer(session.server)) {
        session.set(Failed);
        return nullptr;
    }
#endif
    IosUdp io = {-1,-1};
#ifdef WII_LOCAL
    unsigned loops=0, last=0;
#endif
#ifdef WII_PLAYER
    unsigned began=ticks(),had=0;
#endif
    while (suggest::pump(), session.step(io)) {
#ifdef WII_PLAYER
        const unsigned passed=ticks()-began;
        began+=passed;
        ++netCost.passes;
        if(passed>netCost.pass) netCost.pass=passed;
        if(netCost.got-had>=4) ++netCost.behind;
        had=netCost.got;
#endif
#ifdef WII_LOCAL
        unsigned now; asm volatile("mftb %0":"=r"(now));
        ++loops;
        if(now-last>=60750000u) {
            OSReport("[BO-Udp] %u rx %u/%u tx %u/%u dropped %u errors %u\n",loops,session.rx.head,session.rx.tail,session.tx.head,session.tx.tail,session.dropped,session.sendErrors);
            last=now;
        }
#endif
#ifndef WII_STAGING
        if(!session.tx.front() && !__atomic_load_n(&session.earlyReady,__ATOMIC_ACQUIRE))
            pumpLog(log);
#endif
        OSSleepTicks(60750);
    }
#ifndef WII_STAGING
    log.closePort();
#endif
    return nullptr;
}
}

static Transport* startWorker(Endpoint server, unsigned short port) {
    if (active || !port) return nullptr;
    session.tx.head = session.tx.tail = session.rx.head = session.rx.tail = 0;
    session.dropped = session.sendErrors = session.stop = 0;
    session.earlyReady=session.hintReady=0;
    session.otherCount=0;
    for(auto& p : session.tx.data) p.source={0,0};
    session.port = port;
#ifdef WII_LOCAL
    for(unsigned i=0;i<sizeof stack;++i) stack[i]=0xA5;
    boWorkerStack=stack; boWorkerStackSize=sizeof stack;
#endif
    session.server = server;
    session.set(Opening);
    // Before the game's thread (16): it only hands packets to IOS and waits for the answers. Behind it, it had what the game
    // left of a frame, and on a console that is little or nothing.
    if (!OSCreateThread(&thread, worker, nullptr, stack + sizeof(stack), sizeof(stack), 12, 0)) {
        session.set(Failed);
        return nullptr;
    }
    active = true;
    OSResumeThread(&thread);
    return &session;
}

#ifndef WII_PLAYER
Transport* startUdp(Endpoint server, unsigned short port) {
    if(active || !server.valid()) return nullptr;
#ifndef WII_STAGING
    localAddress=nullptr;
#endif
    return startWorker(server,port);
}
#endif
#ifndef WII_STAGING
void startOfflineLog() {
    if(active) return;
    session.stop=0;
    if(!OSCreateThread(&thread,worker,&session,stack+sizeof(stack),sizeof(stack),24,0)) return;
    active=true;
    OSResumeThread(&thread);
}
Transport* startPlayerUdp(char* endpoint) {
    if(active || !endpoint) return nullptr;
    localAddress=endpoint;
    return startWorker({},43323);
}
#endif
bool stopUdp() {
    if (!active) return true;
    __atomic_store_n(&session.stop, 1u, __ATOMIC_RELEASE);
    if (!OSJoinThread(&thread, nullptr)) return false;
    active = false;
    return true;
}
}
