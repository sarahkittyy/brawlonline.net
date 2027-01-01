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
static volatile bool abandon=false;              // the same, for the update check behind the menu (updates.h)
static bool skipped() { return abandon || (skip && skip()); }
static volatile unsigned linkAt=0,upAt=0,foundAt=0;   // when each was there (trace.h)
static void rest(unsigned ms) { for(unsigned t=0;t<ms && !stop;t+=50) usleep(50*1000); }

static volatile bool finished=false;
static s32 startDone(s32 rc,void*) { why=rc; finished=true; return 0; }
// How the link of the Wii's settings is: 1 still coming up, 2 none, 3 wired, 4 Wi-Fi down, 5 Wi-Fi. Below 0: IOS's answer.
static int link() {
    alignas(32) static char manage[]="/dev/net/ncd/manage";
    alignas(32) static int answer[8];
    alignas(32) static ioctlv out[4];
    const int fd=IOS_Open(manage,0);
    if(fd<0) return fd;
    answer[0]=answer[1]=0;
    out[0].data=answer; out[0].len=sizeof answer;
    const int rc=IOS_Ioctlv(fd,7,0,1,out);
    IOS_Close(fd);
    return rc<0?rc:answer[0]?answer[0]:answer[1];
}
// One start of the network. libogc asks for the link too but goes on while it is still coming up, waits ten seconds for
// an address that can't come, and has to start over: so not before the link is there (as wii/network.cpp in the game).
// Not net_init: it sleeps for good when the start ends before it is asleep.
static bool started() {
    if(!net_get_status()) return true;
    for(unsigned t=0;t<20000;t+=100) {
        const int now=link();
        if(now!=1 && now!=-6) break;             // -6: IOS has only just started, the device isn't there yet
        if(stop) return false;
        if(t>=12000) state=Offline;
        usleep(100*1000);
    }
    if(!linkAt) linkAt=trace::now();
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
#ifdef BENCH
// The staging server on this network (tools/wii/bench.py). The name stays the one its certificate has.
constexpr unsigned short Port=BENCH_TLS_PORT;
static uint32_t lookup(const char*) { return BENCH_ADDRESS; }
#else
constexpr unsigned short Port=443;
static uint32_t lookup(const char* name) {
    auto* h=net_gethostbyname(name);
    uint32_t found=0;
    if(h && h->h_length==4 && h->h_addr_list && h->h_addr_list[0]) memcpy(&found,h->h_addr_list[0],4);
    return found;
}
#endif
// A connection to the server that never blocks, or -1. `giveUp`: asked every 20 ms.
template<class F> static int connect(uint32_t address,unsigned ms,F giveUp,unsigned short port=Port) {
    const int fd=net_socket(AF_INET,SOCK_STREAM,0);
    if(fd<0) return -1;
    unsigned nonBlocking=1;
    if(net_ioctl(fd,FIONBIO,&nonBlocking)>=0) for(unsigned t=0;t<ms && !giveUp();t+=20) {
        sockaddr_in dst{};
        dst.sin_len=sizeof dst; dst.sin_family=AF_INET; dst.sin_port=htons(port);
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
        if(up && !upAt) upAt=trace::now();
        if(up && !server && !stop) server=lookup((const char*)host);
        if(server && !foundAt) foundAt=trace::now();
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
        rest(ok || failures>10 || (server && misses>1)?5000:1000);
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
// The server's address, or 0 after four failures or 15 seconds.
static uint32_t address() {
    const unsigned before=failures;
    for(unsigned t=0;t<15000 && !skipped();t+=20) {
        if(const uint32_t found=server) return found;
        if(thread==LWP_THREAD_NULL || failures-before>=4) break;
        usleep(20*1000);
    }
    return 0;
}
static int open(uint32_t address,unsigned short port=Port) { return connect(address,8000,skipped,port); }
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
// Sends some of `n` bytes on a connection from `open`, the rest is for the next call. Not net_write on a connection that
// never blocks: it goes on until all of it is out, and when there is no room for the rest it says -EAGAIN without a word of
// the part that went, which would then go twice (bug reports 1225-1227: every log bigger than the console's buffer was lost).
// So: wait until there is room, then a small piece that may block, which always goes whole.
static int give(int fd,const void* p,unsigned n,unsigned ms) {
    return patient(ms,[=]{
        pollsd room{fd,8,0};                     // 8: POLLWRNORM, which libogc has no name for
        const int ready=net_poll(&room,1,0);
        if(ready<=0) return ready?ready:-EAGAIN;
        unsigned nonBlocking=0;
        const int rc=net_ioctl(fd,FIONBIO,&nonBlocking);
        if(rc<0) return rc;
        const int sent=net_write(fd,p,n<1024?n:1024);
        nonBlocking=1;
        const int back=net_ioctl(fd,FIONBIO,&nonBlocking);
        return back<0?back:sent;
    });
}
}
