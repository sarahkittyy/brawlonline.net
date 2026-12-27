// Starts the console's network, as Brawl's SOStartupEx (0x803a6104) and libogc's net_init do: IOS brings the connection
// of the Wii's settings up (/dev/net/kd/request, NWC24iStartupSocket), then its sockets (/dev/net/ip/top, 0x1f), and
// the router gives an address. Some consoles have an address already; then nothing is started.
//
// Dolphin's network is always there. The harness's stand-in has none until this ran (Top.h, PlainWiiNetwork).
#if defined(WII_PLAYER)
#include "wii/network.h"
#include <OS/OSError.h>
namespace wii {
namespace {
alignas(32) char top[32]="/dev/net/ip/top",request[32]="/dev/net/kd/request";
alignas(32) int answer[8];
alignas(32) unsigned char stack[3072];
alignas(32) OSThread thread;
bool begun;
int error;
void pause(unsigned ms) { OSSleepTicks(60750ll*ms); }
int start(int device) {
    if(addressOf(device)) return 0;
    const int kd=IOS_Open(request,IPC_OPEN_NONE);
    if(kd<0) return kd;
    int rc=0;
    for(unsigned i=0;i<50;++i) {
        answer[0]=0;
        rc=IOS_Ioctl(kd,6,nullptr,0,answer,32);
        if(rc>=0) rc=answer[0];
        if(rc!=-29) break;                       // IOS is still busy with it
        pause(100);
    }
    IOS_Close(kd);
    if(rc<0 && rc!=-15) return rc;               // -15: started already
    rc=IOS_Ioctl(device,0x1f,nullptr,0,nullptr,0);
    // What it says when it ran before is not known: the address decides.
    return waitForAddress(device,[]{ return false; })?0:rc<0?rc:1;
}
void* work(void*) {
    int device=-1;
    for(;;) {
        if(device<0) device=IOS_Open(top,IPC_OPEN_NONE);
        const int rc=device<0?device:start(device);
        __atomic_store_n(&error,rc,__ATOMIC_RELEASE);
        OSReport("[BO-Wii] network %d, address %08x\n",rc,device<0?0:addressOf(device));
        // The device stays open: the network is this handle's as long as the game runs.
        if(!rc) return nullptr;
        pause(5000);
    }
}
}
void startNetwork() {
    if(begun) return;
    begun=true;
    if(!OSCreateThread(&thread,work,nullptr,stack+sizeof stack,sizeof stack,20,1)) { error=2; return; }
    OSResumeThread(&thread);
}
int networkError() { return __atomic_load_n(&error,__ATOMIC_ACQUIRE); }
}
#endif
