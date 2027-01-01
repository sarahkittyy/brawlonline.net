// Starts the console's network, as Brawl's SOStartupEx (0x803a6104) and libogc's net_init do: IOS says how the link of
// the Wii's settings is (/dev/net/ncd/manage) and is asked again while it is still coming up, as a USB Ethernet adapter's
// is after the game's start; then /dev/net/kd/request (NWC24iStartupSocket), then the sockets (/dev/net/ip/top, 0x1f),
// and the router gives an address. Some consoles have an address already; then nothing is started.
//
// Dolphin's network is always there. The harness's stand-in has none until this ran (Top.h, PlainWiiNetwork).
#if defined(WII_PLAYER)
#include "wii/network.h"
#include "wii/game_log.h"
#include <OS/OSError.h>
#include <string.h>
namespace wii {
namespace {
alignas(32) char top[32]="/dev/net/ip/top",request[32]="/dev/net/kd/request",manage[32]="/dev/net/ncd/manage";
alignas(32) int answer[8];
alignas(32) IPCIOVector vector[4];
alignas(32) unsigned char stack[3072];
alignas(32) OSThread thread;
bool begun;
int error;
unsigned up;
struct Note { const char* what; int value; unsigned at; } notes[32];
unsigned noteCount;
unsigned matches[2][MatchFigures+SpeedFigures],matchCount;    // the game's thread
void pause(unsigned ms) { OSSleepTicks(60750ll*ms); }
// In steps of 1.1 seconds (2^26 ticks).
unsigned seconds() {
    unsigned high,low,again;
    do asm volatile("mftbu %0\n\tmftb %1\n\tmftbu %2":"=r"(high),"=r"(low),"=r"(again)); while(high!=again);
    return high<<6|low>>26;
}
// 1: still coming up, 2: none, 3: wired, 4: Wi-Fi down, 5: Wi-Fi. Below 0: IOS's answer.
int linkStatus() {
    const int fd=IOS_Open(manage,IPC_OPEN_NONE);
    if(fd<0) return fd;
    vector[0]={answer,32};
    answer[0]=answer[1]=0;
    const int rc=IOS_Ioctlv(fd,7,0,1,vector);
    IOS_Close(fd);
    return rc<0?rc:answer[0]?answer[0]:answer[1];
}
int kd(int command) {
    const int fd=IOS_Open(request,IPC_OPEN_NONE);
    if(fd<0) return fd;
    int rc=0;
    for(unsigned i=0;i<50;++i) {
        answer[0]=0;
        rc=IOS_Ioctl(fd,command,nullptr,0,answer,32);
        if(rc>=0) rc=answer[0];
        if(rc!=-29) break;                       // IOS is still busy with it
        pause(100);
    }
    IOS_Close(fd);
    return rc;
}
int start(int device) {
    netNote("before",IOS_Ioctl(device,16,nullptr,0,nullptr,0));
    if(addressOf(device)) return 0;
    int link=0;
    for(unsigned i=0;i<200;++i) {
        link=linkStatus();
        netNote("link",link);
        if(link!=1 && link!=-6) break;           // -6: IOS has only just started, the device isn't there yet
        pause(100);
    }
    int rc=kd(6);
    netNote("kd",rc);
    if(rc<0 && rc!=-15) return rc;               // -15: started already
    rc=IOS_Ioctl(device,0x1f,nullptr,0,nullptr,0);
    netNote("sockets",rc);
    // What it says when it ran before is not known: the address decides.
    for(unsigned i=0;i<2;++i) if(waitForAddress(device,[]{ return false; })) return 0;
    return rc<0?rc:link==2?-45:1;                // -45: Brawl's own number for "no link"
}
void* work(void*) {
    netNote("IOS",*(volatile unsigned*)0x80003140);
    for(unsigned timeouts=0;;) {
        const int device=IOS_Open(top,IPC_OPEN_NONE);
        const int rc=device<0?device:start(device);
        const bool late=rc==-33;                 // IOS stopped waiting for the Wi-Fi, after some 27 seconds
        if(!late || timeouts++) __atomic_store_n(&error,rc,__ATOMIC_RELEASE);
        if(!rc) __atomic_store_n(&up,1u,__ATOMIC_RELEASE);
        const unsigned address=device<0?0:addressOf(device);
        netNote("address",address);
        netNote("start",rc);
        OSReport("[BO-Wii] network %d, address %08x\n",rc,address);
        // The device stays open: the network is this handle's as long as the game runs.
        if(!rc) return nullptr;
        // From the start again, not on top of half a one.
        if(device>=0) { IOS_Ioctl(device,0x20,nullptr,0,nullptr,0); IOS_Close(device); kd(7); }
        pause(late?1000:5000);
    }
}
char hex(unsigned v) { return char(v<10?'0'+v:'a'+v-10); }
}
void netNote(const char* what,int value) {
    const unsigned n=__atomic_load_n(&noteCount,__ATOMIC_ACQUIRE);
    for(unsigned i=n;i--;) if(notes[i].what==what) { if(notes[i].value==value) return; break; }
    gamelog::note(what,(const unsigned*)&value,1);
    const unsigned at=__atomic_fetch_add(&noteCount,1,__ATOMIC_ACQ_REL);
    if(at<32) notes[at]={what,value,seconds()};
    else __atomic_store_n(&noteCount,32,__ATOMIC_RELEASE);
}
int netNoted(const char* what,int none) {
    for(unsigned i=__atomic_load_n(&noteCount,__ATOMIC_ACQUIRE);i--;) if(i<32 && notes[i].what && !strcmp(notes[i].what,what)) return notes[i].value;
    return none;
}
void matchNote(const unsigned (&figures)[MatchFigures],const unsigned* speed) {
    unsigned* m=matches[matchCount++&1];
    memcpy(m,figures,sizeof figures);
    if(speed) memcpy(m+MatchFigures,speed,4*SpeedFigures);
    gamelog::note("match",m,MatchFigures+SpeedFigures);
}
unsigned netNotes(char* out,unsigned room) {
    static unsigned written,writtenMatches;
    const unsigned count=__atomic_load_n(&noteCount,__ATOMIC_ACQUIRE);
    if(count==written && matchCount==writtenMatches) return 0;
    written=count; writtenMatches=matchCount;
    unsigned n=0;
    for(unsigned m=matchCount<2?0:matchCount-2;m!=matchCount;++m) {
        for(const char* c="match";*c;) out[n++]=*c++;
        for(unsigned v:matches[m&1]) { out[n++]=' '; for(int shift=28;shift>=0;shift-=4) out[n++]=hex(v>>shift&15); }
        out[n++]='\r'; out[n++]='\n';
    }
    const unsigned from=notes[0].at;
    for(unsigned i=0;i<count && i<32 && n+32<room;++i) {
        const Note& e=notes[i];
        unsigned t=e.at-from;
        if(t>9999) t=9999;
        for(unsigned d=1000;d;d/=10) out[n++]=char('0'+t/d%10);
        out[n++]=' ';
        for(const char* c=e.what;*c;) out[n++]=*c++;
        out[n++]=' ';
        for(int shift=28;shift>=0;shift-=4) out[n++]=hex(unsigned(e.value)>>shift&15);
        out[n++]='\r'; out[n++]='\n';
    }
    return n;
}
void startNetwork() {
    if(begun) return;
    begun=true;
    if(!OSCreateThread(&thread,work,nullptr,stack+sizeof stack,sizeof stack,20,1)) { error=2; up=1; return; }   // nothing to wait for
    OSResumeThread(&thread);
}
bool networkUp() { return __atomic_load_n(&up,__ATOMIC_ACQUIRE)!=0; }
int networkError() { return __atomic_load_n(&error,__ATOMIC_ACQUIRE); }
}
#endif
