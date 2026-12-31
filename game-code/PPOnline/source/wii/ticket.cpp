#include "wii/ticket.h"
#include "wii/rooms_api.h"
#include "wii/enet_context.h"
#include "wii/enet_answer.h"
namespace {
using namespace wii;
#if defined(WII_STAGING) || defined(WII_PLAYER) || defined(WII_TEST_ARENA)
// Post-ENet clients run concurrently. Keep the 17,284-byte journal
// (also used for task order during setup) disjoint from pending fragments.
constexpr unsigned journalLimit=18*1024;
alignas(8) unsigned char pool[journalLimit+16392];
#else
alignas(8) unsigned char pool[32768];
#endif
Transport* transport;
ENetHost* host;
ENetPeer* server;
unsigned since, requestLength;
TicketState state;
bool signingIn;
Request mode;
const GameTicket* big;            // the room block's: mode RoomGame, Ranked, Twos
bool bigTicket;
unsigned reached;                 // ports (bits) whose punch came through
char failure[201];
const char NoServer[]="Can't reach the server.\nA VPN or firewall can block it.";
char request[2400], account[128];
Match result;
#ifdef WII_STAGING
bool mixedRelay;
#endif
void copyBytes(void* dst, const void* src, unsigned n) {
    for(unsigned i=0;i<n;++i) ((unsigned char*)dst)[i]=((const unsigned char*)src)[i];
}
void wipe() {
    volatile char* p=request;
    for(unsigned i=0;i<sizeof(request);++i) p[i]=0;
    volatile unsigned char* q=pool;
    for(unsigned i=0;i<sizeof(pool);++i) q[i]=0;
}
TicketState finish(TicketState next) {
    if(host) {
        if(server && server->state == ENET_PEER_STATE_CONNECTED)
            enet_peer_disconnect_now(server,0);
        enet_host_destroy(host);
    }
    host=nullptr;
    server=nullptr;
    wipe();
    state=next;
    since=matchEnet.clock;
    return next;
}
}
namespace {
// Single ENet host on the game thread. Its datagrams go through Transport's rings.
int sendDatagram(unsigned ip,unsigned short port,const void* buffers,unsigned count) {
    const ENetBuffer* v=(const ENetBuffer*)buffers;
    const Phase phase=transport->state();
    if(phase!=Searching && phase!=Playing) return -1;
    const Endpoint dest={ip,port};
    if(phase==Playing ? !transport->knows(dest) : !transport->server.same(dest)) return -1;
    wii::Packet* packet=transport->tx.reserve();
    if(!packet) return 0; // ENet retries reliable messages
    unsigned n=0;
    for(unsigned i=0;i<count;++i) {
        if(v[i].dataLength>wii::MaxUdp-n) return -1;
        copyBytes(packet->bytes+n,v[i].data,(unsigned)v[i].dataLength);
        n+=(unsigned)v[i].dataLength;
    }
    packet->size=n;
    packet->source=phase==Playing ? dest : Endpoint{0,0};
    transport->tx.publish();
    return (int)n;
}
int receiveDatagram(unsigned& ip,unsigned short& port,void* data,unsigned capacity) {
    const wii::Packet* packet=transport->receive();
    while(packet && othersAnswer(host,packet->bytes,packet->size)) { transport->release(); packet=transport->receive(); }
    if(!packet) return 0;
    const unsigned n=packet->size;
    if(n>capacity) { transport->release(); return -1; }
    ip=packet->source.ip;
    port=packet->source.port;
    copyBytes(data,packet->bytes,n);
    transport->release();
    return (int)n;
}
}
namespace wii { EnetContext matchEnet={pool,sizeof(pool),0,0,false,sendDatagram,receiveDatagram}; }

namespace wii {
#if defined(WII_STAGING) || defined(WII_PLAYER) || defined(WII_TEST_ARENA)
// finish(RawReady) has destroyed ENet and zeroed the allocator. It stays
// idle for the lifetime of the raw peer. Never lend it to an active host.
unsigned char* journalStorage(unsigned bytes) {
    return !host && state==RawReady && bytes<=journalLimit ? pool : nullptr;
}
#endif
TicketState beginTicket(Transport& net,unsigned now,const Identity& user,Request wanted,
                        const char* lan,const unsigned char* code,unsigned count,const SearchAgain* again) {
    if(host || state==Draining) return state;
    matchEnet.clock=since=now;
    mode=wanted;
    failure[0]=0;
    if(net.state()!=Searching || mode>Twos) return finish(IoError);
    signingIn=mode==Hello;
    bigTicket=mode==RoomGame || mode==Ranked || mode==Twos;
    reached=0; big=nullptr;
    transport=&net;
#ifdef WII_STAGING
    {
    const char* fixture="127.0.0.1:43331";
    unsigned i=0;
    if(lan) while(fixture[i] && lan[i]==fixture[i]) ++i;
    mixedRelay=lan && !fixture[i] && !lan[i];
    }
#endif
    requestLength=encode(request,sizeof(request),user,mode,lan,code,count,again);
    if(!requestLength) return finish(IoError);
    unsigned i=0;
    while(user.uid[i] && i+1<sizeof(account)) { account[i]=user.uid[i]; ++i; }
    if(user.uid[i]) return finish(IoError);
    account[i]=0;
    matchEnet.port=net.port;
    matchEnet.reset();
    ENetAddress local={ENET_HOST_ANY,net.port};
    host=enet_host_create(&local,1,3,0,0);
    if(!host) return finish(matchEnet.exhausted?NoMemory:IoError);
    host->maximumPacketSize=8192;
    host->maximumWaitingData=12288;
    ENetAddress remote={ENET_HOST_TO_NET_32(net.server.ip),net.server.port};
    server=enet_host_connect(host,&remote,3,0);
    if(!server || matchEnet.exhausted) return finish(NoMemory);
    state=Connecting;
    return state;
}
TicketState beginPeer(unsigned now) {
    if(state!=Matched || host) return state;
    if(transport->state()!=Playing) return finish(IoError);
    since=matchEnet.clock=now;
    matchEnet.port=transport->port;
    matchEnet.reset();
    ENetAddress local={ENET_HOST_ANY,transport->port};
    // The simultaneous incoming and outgoing connects need two peer slots each.
    const unsigned others=bigTicket ? big->count-1u : 1u;
    host=enet_host_create(&local,2*others,3,0,0);
    if(!host) return finish(matchEnet.exhausted?NoMemory:IoError);
    host->maximumPacketSize=2048;
    host->maximumWaitingData=4096;
    for(unsigned i=0;i<4;++i) {
        if(bigTicket ? !big->player[i].present || big->player[i].local : i!=0) continue;
        const Endpoint to=bigTicket ? big->player[i].address : result.opponent;
        ENetAddress remote={ENET_HOST_TO_NET_32(to.ip),to.port};
        if(!enet_host_connect(host,&remote,3,bigTicket?big->localToken:result.localToken) || matchEnet.exhausted) return finish(NoMemory);
    }
    state=Punching;
    return state;
}
unsigned unreachablePorts() {
    unsigned missing=0;
    if(bigTicket && big) for(unsigned i=0;i<4;++i)
        if(big->player[i].present && !big->player[i].local && !(reached>>i&1)) missing|=1u<<i;
    return missing;
}
static TicketState servicePeer(unsigned now) {
    if(transport->state()!=Playing) return finish(IoError);
    if(state==Punching && now-since>=8000) {
        copyText(failure,sizeof failure,"Timed out waiting for other players to connect");
        if(mode==RoomGame && roomsCode::api) roomsCode::api->unreached(unreachablePorts(),failure,sizeof failure);
        return finish(Timeout);
    }
    for(unsigned i=0;i<8;++i) {
        ENetEvent event;
        int rc=enet_host_service(host,&event,0);
        if(matchEnet.exhausted) return finish(NoMemory);
        if(rc<0) return finish(IoError);
        if(!rc) break;
        if(event.type==ENET_EVENT_TYPE_CONNECT) {
            // The receive queue already requires the exact IP and UDP port.
            // Outbound connects and older clients report zero.
            if(!bigTicket) {
                if(event.data && event.data!=result.remoteToken) return finish(InvalidReply);
                if(state==Punching) { since=now; state=Settling; }
            } else {
                const Endpoint from={ENET_NET_TO_HOST_32(event.peer->address.host),event.peer->address.port};
                for(unsigned i=0;i<4;++i) {
                    const TicketPlayer& p=big->player[i];
                    if(p.present && !p.local && p.address.same(from) && (!event.data || event.data==p.token)) reached|=1u<<i;
                }
                if(state==Punching && !unreachablePorts()) { since=now; state=Settling; }
            }
        } else if(event.type==ENET_EVENT_TYPE_RECEIVE) {
#ifdef WII_TEST_MMCLIENT
            // Rust mmclient --punch only. The PC gameplay core never sends pp-hello.
            const char hello[]="pp-hello";
            bool probe=event.packet->dataLength==8 && event.channelID==0;
            for(unsigned j=0;j<8 && probe;++j) probe=event.packet->data[j]==hello[j];
            if(probe && !enet_peer_send(event.peer,0,event.packet)) continue;
#endif
            enet_packet_destroy(event.packet);
        }
    }
    if(state==Settling && now-since>=500) {
        enet_host_flush(host);
        // The borrowed socket remains open. Do not emit an ENet disconnect.
        return finish(RawReady);
    }
    return state;
}
static TicketState readBig(const char* reply,unsigned size) {
    return roomsCode::api?roomsCode::api->readTicket(reply,size,mode,account,big,result,failure,sizeof failure):InvalidReply;
}
TicketState pollTicket(unsigned now) {
    matchEnet.clock=now;
    if(state==Punching || state==Settling) return servicePeer(now);
    if(state==Draining) {
        if(transport->state()==Playing) state=Matched;
        else if(transport->state()!=Switching || now-since>=5000) state=IoError;
        return state;
    }
    if(!host) return state;
    if(transport->state()!=Searching) return finish(IoError);
    if((state==Connecting && now-since>=10000) ||
       ((state==AwaitingAck || state==AwaitingLogin) && now-since>=5000)) {
        copyText(failure,sizeof failure,state==Connecting?NoServer:"Failed to join mm queue");
        return finish(Timeout);
    }
    for(unsigned budget=0;budget<8;++budget) {
        ENetEvent ev;
        int rc=enet_host_service(host,&ev,0);
        if(matchEnet.exhausted) return finish(NoMemory);
        if(rc<0) return finish(IoError);
        if(!rc) break;
        if(ev.type==ENET_EVENT_TYPE_DISCONNECT) {
            copyText(failure,sizeof failure,state==Connecting?NoServer:state==AwaitingAck?"Failed to join mm queue":"Lost connection to the mm server");
            return finish(Disconnected);
        }
        if(ev.type==ENET_EVENT_TYPE_CONNECT && state==Connecting) {
            ENetPacket* pkt=enet_packet_create(request,requestLength,ENET_PACKET_FLAG_RELIABLE);
            if(!pkt || enet_peer_send(server,0,pkt)<0) {
                if(pkt) enet_packet_destroy(pkt);
                return finish(NoMemory);
            }
            since=now;
            state=signingIn?AwaitingLogin:AwaitingAck;
        } else if(ev.type==ENET_EVENT_TYPE_RECEIVE) {
            const char* reply=(const char*)ev.packet->data;
            const unsigned size=(unsigned)ev.packet->dataLength;
            TicketState next=InvalidReply;
            if(ev.channelID==0 && bigTicket && state==InQueue) next=readBig(reply,size);
            else if(ev.channelID==0) next=parseReply(reply,size,state,account,result);
            if(next==Rejected || next==InvalidReply) {
                if(!failure[0] && roomsCode::api) roomsCode::api->errorText(reply,size,failure,sizeof failure);
                if(!failure[0]) copyText(failure,sizeof failure,state==AwaitingAck?"Invalid response when joining mm queue":"Invalid response when getting mm status");
            }
            enet_packet_destroy(ev.packet);
            if(next==Matched) {
                enet_host_flush(host);
                finish(Draining);
#ifdef WII_STAGING
                // Only the disposable loopback relay fixture advertises
                // port 43331 from a local port 43321. Keep production and
                // non-loopback peer addresses untouched.
                if(mixedRelay && transport->port==43323 && transport->server.port==43314) {
                    // Pin the data path to the same companion as matchmaking.
                    if(result.opponent.ip!=0x7f000001) return finish(IoError);
                    result.opponent={transport->server.ip,43332};
                } else if(transport->server.same({0x7f000001,43314}) &&
                          transport->port==43321 && mixedRelay && result.opponent.ip==0x7f000001)
                    result.opponent.port=43332;
#endif
                Endpoint to[3]={result.opponent};
                unsigned n=1;
                if(bigTicket) {
                    n=0;
                    for(const TicketPlayer& p:big->player) if(p.present && !p.local && n<3) to[n++]=p.address;
                }
                if(!transport->handoff(to,n)) state=IoError;
                return state;
            }
            if(next!=InQueue) return finish(next);
            state=next;
        }
    }
    return state;
}
void cancelTicket() { finish(Cancelled); }
#if defined(WII_STAGING) || defined(WII_PLAYER) || defined(WII_TEST_ARENA)
char* roomScratch(unsigned bytes) {
    // finish(RawReady) has destroyed the ENet host and wiped its arena.
    if(host || state!=RawReady || bytes>sizeof(pool)-journalLimit) return nullptr;
    return reinterpret_cast<char*>(pool+journalLimit);
}
#endif
const char* ticketError() { return failure; }
const GameTicket* gameTicket() { return bigTicket && ticketResult() ? big : nullptr; }
const Match* ticketResult() { return state==Matched || state==Punching || state==Settling || state==RawReady ? &result : nullptr; }
}
