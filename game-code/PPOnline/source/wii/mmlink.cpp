#ifdef WII_PLAYER
#include "wii/mmlink.h"
#include "wii/enet_context.h"
#include "wii/network.h"
#include "wii/so_nowait.h"
#include "wii/enet_answer.h"
#include <revolution/types.h>
#include <OS/OSThread.h>
#include <IPC/ipcclt.h>
namespace wii {
namespace {
enum { Bind=2,CloseSocket=3,Recv=12,Send=13,Socket=15,Resolve=17 };
enum : unsigned { None, Open, Shut };
constexpr unsigned ServerPort=
#ifdef WII_LOCAL
    43314;
#elif defined(WII_BENCH)
    WII_BENCH_MM;
#else
    43113;
#endif
// IOS reads and writes whole cache lines: nothing else lives in these.
alignas(32) char path[32]="/dev/net/ip/top";
#if !defined(WII_LOCAL) && !defined(WII_BENCH)
alignas(32) char host[32]="mm.brawlonline.net";
alignas(32) unsigned dns[0x460/4];
#endif
alignas(32) IPCIOVector vec[4];
alignas(32) unsigned arg[16];
alignas(32) unsigned addr[8];
alignas(32) unsigned char datagram[1504];
alignas(32) unsigned char stack[8192];
alignas(32) OSThread thread;
// A full room-state is under 4 KB, a list of 15 rulesets about 3 KB: one message may be 8 KB.
// ENet keeps about 11 KiB for the host and peer. Room updates can arrive together
// when four players finish. Leave space for the 12 KiB receive queue, reliable
// sends in flight and packet headers, even before the game takes its messages.
alignas(8) unsigned char pool[40*1024];
MessageRing<16*1024> inbox;
MessageRing<8*1024> outbox;
unsigned command,status;                      // game -> thread, thread -> game
unsigned beats,beatFlags;                     // game -> thread
bool running;
int device=-1,fd=-1;
unsigned receiveFlags;
unsigned server;
ENetHost* enet;
ENetPeer* peer;
ENetPacket* held;                             // a message the inbox had no room for yet
unsigned ms,lastTick,rest,since,sentBeats,nextAlive,wasRanked;

void set(Link64 s) { netNote("mm",int(s)); __atomic_store_n(&status,unsigned(s),__ATOMIC_RELEASE); }
void clockTick() {
    unsigned t;
    asm volatile("mftb %0":"=r"(t));
    const unsigned d=t-lastTick+rest;
    lastTick=t;
    ms+=d/60750; rest=d%60750;
}
int sendTo(unsigned ip,unsigned short port,const void* buffers,unsigned count) {
    const ENetBuffer* v=(const ENetBuffer*)buffers;
    unsigned n=0;
    for(unsigned i=0;i<count;++i) {
        if(v[i].dataLength>1472-n) return -1;
        for(unsigned k=0;k<v[i].dataLength;++k) datagram[n++]=((const unsigned char*)v[i].data)[k];
    }
    arg[0]=fd; arg[1]=0; arg[2]=1; arg[3]=0x08020000|port; arg[4]=ip;
    vec[0]={datagram,n}; vec[1]={arg,SendArguments};
    // A full or unroutable moment is a lost datagram: ENet sends it again.
    const int rc=IOS_Ioctlv(device,Send,2,0,vec);
    netNote("mm send",rc<0?rc:0);
    return int(n);
}
int receiveFrom(unsigned& ip,unsigned short& port,void* data,unsigned capacity) {
    arg[0]=fd; arg[1]=receiveFlags;
    addr[0]=0x08020000; addr[1]=0;
    vec[0]={arg,8}; vec[1]={datagram,1473}; vec[2]={addr,8};
    const int n=IOS_Ioctlv(device,Recv,1,2,vec);
    if(n!=-6) netNote("mm receive",n<0?n:0);     // -6: nothing there
    if(n<=0 || n>1472 || unsigned(n)>capacity) return 0;
    ip=addr[1]; port=(unsigned short)addr[0];
    // Only the server may speak here. Anyone else's datagram is dropped, not an error, and so is its answer to an earlier request.
    if(ip!=server || port!=ServerPort || othersAnswer(enet,datagram,unsigned(n))) { ip=0; port=0; return 0; }
    for(int i=0;i<n;++i) ((unsigned char*)data)[i]=datagram[i];
    return n;
}
EnetContext context={pool,sizeof(pool),0,0,false,sendTo,receiveFrom};
void closeSocket() {
    if(fd>=0) { arg[0]=fd; IOS_Ioctl(device,CloseSocket,arg,4,nullptr,0); fd=-1; }
    if(device>=0) { IOS_Close(device); device=-1; }
}
bool openSocket() {
    if(!waitForNetwork([]{ return __atomic_load_n(&command,__ATOMIC_ACQUIRE)==Shut; })) return false;
    device=IOS_Open(path,IPC_OPEN_NONE);
    if(device<0) { netNote("mm device",device); return false; }
#ifdef WII_LOCAL
    server=0x7f000001;
#elif defined(WII_BENCH)
    server=WII_BENCH;
#else
    const int rc=IOS_Ioctl(device,Resolve,host,sizeof(host),dns,sizeof(dns));
    netNote("mm name",rc);
    if(rc || !dns[0x340/4]) return false;
    server=dns[0x110/4];
    netNote("mm server",server);
    if(!server || server>=0xe0000000u || server>>24==127) return false;
#endif
    arg[0]=2; arg[1]=2; arg[2]=0;
    fd=IOS_Ioctl(device,Socket,arg,12,nullptr,0);
    netNote("mm socket",fd);
    if(fd<0) return false;
    receiveFlags=neverWait(device,fd,arg);
    netNote("mm flags",receiveFlags);
    // Not the match's port (43323). IOS gives no port back for 0, and ENet only compares it.
    arg[0]=fd; arg[1]=1; arg[2]=0x08020000|43324; arg[3]=0;
    return IOS_Ioctl(device,Bind,arg,16,nullptr,0)==0;
}
void drop(Link64 next) {
    if(enet) enet_host_destroy(enet);         // the pool goes with it, a held message too
    enet=nullptr; peer=nullptr; held=nullptr;
    closeSocket();
    set(next);
}
void connect() {
    set(Link64::Opening);
    if(!openSocket()) { drop(Link64::Unreachable); return; }
    // The network and the name can have taken a minute: the server's 5 seconds (service) count from here.
    clockTick();
    context.clock=ms;
    context.port=43324;
    context.reset();
    ENetAddress local={ENET_HOST_ANY,43324},to={ENET_HOST_TO_NET_32(server),ServerPort};
    enet=enet_host_create(&local,1,3,0,0);
    if(enet) {
        enet->maximumPacketSize=MessageRing<16*1024>::Most;
        enet->maximumWaitingData=12*1024;
        peer=enet_host_connect(enet,&to,3,0);
    }
    if(!peer || context.exhausted) { drop(Link64::Unreachable); return; }
    enet_peer_timeout(peer,32,5000,10000);
    since=ms;
}
void sendText(const void* data,unsigned n) {
    ENetPacket* p=enet_packet_create(data,n,ENET_PACKET_FLAG_RELIABLE);
    if(p && enet_peer_send(peer,0,p)<0) enet_packet_destroy(p);
}
void service() {
    const bool up=status==unsigned(Link64::Up);
    if(up) {
        // At most a few at a time, so a burst cannot fill ENet's memory.
        unsigned n;
        while(const unsigned char* m=outbox.front(n)) {
            if(peer->reliableDataInTransit>12*1024) break;
            sendText(m,n);
            outbox.pop();
        }
        const unsigned flags=__atomic_load_n(&beatFlags,__ATOMIC_ACQUIRE),now=__atomic_load_n(&beats,__ATOMIC_ACQUIRE);
        if((flags&2)!=wasRanked) { wasRanked=flags&2; nextAlive=ms; }
        if((flags&1) && now!=sentBeats && int(ms-nextAlive)>=0) {
            static const char plain[]=R"({"type":"game-alive"})",ranked[]=R"({"type":"game-alive","ranked":true})";
            sentBeats=now;
            if(wasRanked) { sendText(ranked,sizeof(ranked)-1); nextAlive=ms+500; }
            else { sendText(plain,sizeof(plain)-1); nextAlive=ms+2000; }
        }
    }
    if(held && inbox.push(held->data,(unsigned)held->dataLength)) { enet_packet_destroy(held); held=nullptr; }
    for(unsigned budget=0;budget<16;++budget) {
        ENetEvent e;
        // Nothing more is taken while a message waits for room, but the connection is kept.
        const int rc=enet_host_service(enet,held?nullptr:&e,0);
        if(context.exhausted || rc<0) { drop(Link64::Lost); return; }
        if(rc==0 || held) break;
        if(e.type==ENET_EVENT_TYPE_DISCONNECT) { drop(up?Link64::Lost:Link64::Unreachable); return; }
        if(e.type==ENET_EVENT_TYPE_CONNECT) { sentBeats=beats-1; nextAlive=ms; set(Link64::Up); }
        else if(e.type==ENET_EVENT_TYPE_RECEIVE) {
            if(e.channelID==0 && !inbox.push(e.packet->data,(unsigned)e.packet->dataLength)) held=e.packet;
            else enet_packet_destroy(e.packet);
        }
    }
    if(!up && status==unsigned(Link64::Opening) && ms-since>5000) drop(Link64::Unreachable);
}
void goodbye() {
    if(enet && status==unsigned(Link64::Up)) {
        enet_peer_disconnect(peer,0);
        for(const unsigned until=ms+300;int(until-ms)>0;) {
            ENetEvent e;
            const int rc=enet_host_service(enet,&e,0);
            if(rc<0 || context.exhausted) break;
            if(rc>0 && e.type==ENET_EVENT_TYPE_DISCONNECT) break;
            if(rc>0 && e.type==ENET_EVENT_TYPE_RECEIVE) enet_packet_destroy(e.packet);
            OSSleepTicks(60750*5);
            clockTick(); context.clock=ms;
        }
    }
    drop(Link64::Closed);
}
void* run(void*) {
    asm volatile("mftb %0":"=r"(lastTick));
    while(true) {
        clockTick();
        context.clock=ms;
        const unsigned c=__atomic_load_n(&command,__ATOMIC_ACQUIRE);
        if(c==Open) { if(enet) drop(Link64::Closed); connect(); }
        else if(c==Shut) goodbye();
        // A close asked for while this one ran stays asked for.
        unsigned done=c;
        if(c) __atomic_compare_exchange_n(&command,&done,unsigned(None),false,__ATOMIC_ACQ_REL,__ATOMIC_ACQUIRE);
        if(enet) service();
        OSSleepTicks(enet?60750*6:60750*50);
    }
    return nullptr;
}
}
namespace mmlink {
Link64 state() { return Link64(__atomic_load_n(&status,__ATOMIC_ACQUIRE)); }
bool open() {
    if(__atomic_load_n(&command,__ATOMIC_ACQUIRE) || state()==Link64::Up || state()==Link64::Opening) return false;
    if(!running) {
        if(!OSCreateThread(&thread,run,nullptr,stack+sizeof(stack),sizeof(stack),19,0)) return false;
        setEnetThread(&thread,&context);
        running=true;
        OSResumeThread(&thread);
    }
    // Nothing of the last connection may reach the next: its messages are gone with it. The thread
    // holds no connection here, so both rings are this thread's alone.
    unsigned n;
    while(inbox.front(n)) inbox.pop();
    outbox.head=outbox.tail=0;
    set(Link64::Opening);
    __atomic_store_n(&command,unsigned(Open),__ATOMIC_RELEASE);
    return true;
}
void close() {
    if(running) __atomic_store_n(&command,unsigned(Shut),__ATOMIC_RELEASE);
}
bool send(const char* json,unsigned n) { return state()==Link64::Up && n && outbox.push(json,n); }
const char* receive(unsigned& n) { return (const char*)inbox.front(n); }
void release() { inbox.pop(); }
void beat(bool alive,bool ranked) {
    __atomic_store_n(&beatFlags,unsigned(alive)|unsigned(ranked)<<1,__ATOMIC_RELEASE);
    __atomic_store_n(&beats,beats+1,__ATOMIC_RELEASE);
}
}
}
#endif
