#pragma once
// Whether this Wii reaches Brawl Online, for the badge at the top of every screen (ui.h). A thread of its own opens a
// connection to the server every few seconds and closes it again: nothing is sent.
#include <errno.h>
namespace online {
enum State : int { Connecting, Online, Offline };
static volatile int state=Connecting;
static volatile bool stop=false;
static lwp_t thread=LWP_THREAD_NULL;
// libogc: a second net_init during the first never returns, and every lookup answers in the same buffer.
static mutex_t lock=LWP_MUTEX_NULL;
struct Hold { Hold() { LWP_MutexLock(lock); } ~Hold() { LWP_MutexUnlock(lock); } };
// For everything else that uses the network.
static bool ready() {
    Hold hold;
    char ip[16]={};
    return if_config(ip,nullptr,nullptr,true,3)>=0;
}
static bool lookup(const char* name,void* address) {
    Hold hold;
    auto* h=net_gethostbyname(name);
    if(!h || h->h_length!=4 || !h->h_addr_list || !h->h_addr_list[0]) return false;
    memcpy(address,h->h_addr_list[0],4);
    return true;
}
static void rest(unsigned ms) { for(unsigned t=0;t<ms && !stop;t+=50) usleep(50*1000); }
static bool started() {
    Hold hold;
    for(int i=0;i<20 && !stop;++i) {
        const int rc=net_init();
        if(rc>=0) return true;
        if(rc!=-EAGAIN && rc!=-ETIMEDOUT) return false;
        usleep(50*1000);
    }
    return false;
}
static bool reach(const sockaddr_in& to) {
    const int fd=net_socket(AF_INET,SOCK_STREAM,0);
    if(fd<0) return false;
    // Never blocking, so that Play does not wait for a dead connection.
    unsigned nonBlocking=1;
    bool ok=false;
    if(net_ioctl(fd,FIONBIO,&nonBlocking)>=0) for(unsigned t=0;t<5000 && !stop;t+=50) {
        sockaddr_in dst=to;
        const int rc=net_connect(fd,(sockaddr*)&dst,sizeof dst);
        ok=!rc || rc==-EISCONN;
        if(ok || (rc!=-EINPROGRESS && rc!=-EALREADY)) break;
        usleep(50*1000);
    }
    net_close(fd);
    return ok;
}
static void* work(void* host) {
    sockaddr_in to{};
    to.sin_len=sizeof to; to.sin_family=AF_INET; to.sin_port=htons(443);
    bool known=false;
    for(unsigned misses=0;!stop;) {
        const bool up=started() && net_gethostip();
        if(up && !known && !stop) known=lookup((const char*)host,&to.sin_addr.s_addr);
        const bool ok=up && known && reach(to);
        if(stop) break;
        if(ok) { misses=0; state=Online; }
        else if(!up || ++misses>=2) state=Offline;   // one lost packet is not a lost connection
        rest(!ok && misses==1?1000:5000);
    }
    return nullptr;
}
static void begin(const char* host) {
    LWP_MutexInit(&lock,false);
    // Below the menu's own thread (64): it draws first.
    if(LWP_CreateThread(&thread,work,(void*)host,nullptr,16*1024,40)<0) thread=LWP_THREAD_NULL;
}
// Before the network closes for the game.
static void end() {
    stop=true;
    if(thread==LWP_THREAD_NULL) return;
    if(net_get_status()==-EBUSY) net_deinit();       // gives up a start of the network that is under way
    LWP_JoinThread(thread,nullptr);
    thread=LWP_THREAD_NULL;
}
}
