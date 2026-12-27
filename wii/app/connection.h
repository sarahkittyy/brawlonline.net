#pragma once
// Whether this Wii reaches Brawl Online, for the badge at the top of every screen (ui.h), and every wait for the network
// in the app. A thread of its own starts the network, finds the server's address, and opens a connection to it every few
// seconds and closes it again: nothing is sent. Nothing else starts the network or looks up a name: without an address
// from the router, libogc's own calls wait for minutes, and nothing can end that wait.
#include <errno.h>
namespace online {
enum State : int { Connecting, Online, Offline };
static volatile int state=Connecting;
static volatile bool stop=false,over=false;
static lwp_t thread=LWP_THREAD_NULL;
static volatile uint32_t server=0;               // the server's address, 0 until it is known
static volatile bool up=false;                   // the network started and has an address
static volatile unsigned failures=0;             // starts and lookups that came to nothing
static volatile int why=0;                       // libogc's answer to the last start
// Set while the player may skip what is waiting: true ends every wait below.
static bool (*skip)()=nullptr;
static bool skipped() { return skip && skip(); }
static void rest(unsigned ms) { for(unsigned t=0;t<ms && !stop;t+=50) usleep(50*1000); }

static volatile bool finished=false;
static s32 startDone(s32 rc,void*) { why=rc; finished=true; return 0; }
// One start of the network. Not net_init: it sleeps for good when the start ends before it is asleep.
static bool started() {
    if(!net_get_status()) return true;
    finished=false;
    const int rc=net_init_async(startDone,nullptr);
    if(rc) { why=rc; return false; }
    for(unsigned t=0;!finished;t+=50) {
        if(stop) { net_deinit(); return false; } // gives up the start that is under way
        if(t>=12000) state=Offline;
        usleep(50*1000);
    }
    return why>=0;
}
static uint32_t lookup(const char* name) {
    auto* h=net_gethostbyname(name);
    uint32_t found=0;
    if(h && h->h_length==4 && h->h_addr_list && h->h_addr_list[0]) memcpy(&found,h->h_addr_list[0],4);
    return found;
}
// A connection to the server that never blocks, or -1. `giveUp`: asked every 20 ms.
template<class F> static int connect(uint32_t address,unsigned ms,F giveUp) {
    const int fd=net_socket(AF_INET,SOCK_STREAM,0);
    if(fd<0) return -1;
    unsigned nonBlocking=1;
    if(net_ioctl(fd,FIONBIO,&nonBlocking)>=0) for(unsigned t=0;t<ms && !giveUp();t+=20) {
        sockaddr_in dst{};
        dst.sin_len=sizeof dst; dst.sin_family=AF_INET; dst.sin_port=htons(443);
        dst.sin_addr.s_addr=address;
        const int rc=net_connect(fd,(sockaddr*)&dst,sizeof dst);
        if(!rc || rc==-EISCONN) return fd;
        if(rc!=-EINPROGRESS && rc!=-EALREADY) break;
        usleep(20*1000);
    }
    net_close(fd);
    return -1;
}
static void* work(void* host) {
    for(unsigned misses=0;!stop;) {
        up=started() && net_gethostip();
        if(up && !server && !stop) server=lookup((const char*)host);
        if(stop) break;
        bool ok=false;
        if(!up || !server) { ++failures; misses=2; }
        else {
            const int fd=connect(server,5000,[]{ return bool(stop); });
            if(fd>=0) { net_close(fd); ok=true; }
            else ++misses;
        }
        if(stop) break;
        if(ok) { misses=0; state=Online; }
        else if(misses>=2) { state=Offline; server=0; }   // one lost packet is not a lost connection
        rest(!ok && misses==1?1000:5000);
    }
    over=true;
    return nullptr;
}
static void begin(const char* host) {
    // Below the menu's own thread (64): it draws first.
    if(LWP_CreateThread(&thread,work,(void*)host,nullptr,16*1024,40)<0) thread=LWP_THREAD_NULL;
}
// Before the network closes for the game. False: the console is still at something that can't be ended, so closing the
// network would wait for it.
static bool end() {
    stop=true;
    if(thread==LWP_THREAD_NULL) return true;
    for(unsigned t=0;!over;t+=50) {
        if(t>=4000) return false;
        usleep(50*1000);
    }
    LWP_JoinThread(thread,nullptr);
    thread=LWP_THREAD_NULL;
    return true;
}

// ---- for what talks to the server (direct.h, signin.h)
// The server's address, or 0 after two failures or 15 seconds.
static uint32_t address() {
    const unsigned before=failures;
    for(unsigned t=0;t<15000 && !skipped();t+=20) {
        if(const uint32_t found=server) return found;
        if(thread==LWP_THREAD_NULL || failures-before>=2) break;
        usleep(20*1000);
    }
    return 0;
}
static int open(uint32_t address) { return connect(address,8000,skipped); }
// A read or write on a connection from `open`: at most `ms` without a byte. The console's sockets have no time limit of
// their own.
template<class F> static int patient(unsigned ms,F some) {
    for(const uint64_t from=gettime();;) {
        const int k=some();
        if(k>0) return k;
        if(k!=-EAGAIN || skipped() || ticks_to_millisecs(gettime()-from)>ms) return -1;
        usleep(5*1000);
    }
}
}
