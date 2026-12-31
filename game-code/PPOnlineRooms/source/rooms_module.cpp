// Rooms as a block of their own, packed inside PPOnline.rel and loaded by PPOnline/source/wii/rooms_load.cpp. Its sources are
// PPOnline's (part_*.cpp); this file is its border: wii/rooms_api.h.
#include "wii/net_game.h"
#include "wii/rooms_api.h"
#include "wii/rooms_enet.h"
#include "wii/enet_context.h"
#include "wii/chat_api.h"
#include "wii/mmlink.h"
namespace wii { namespace roomsCode { const Host* host; }
namespace chat { const Api* api; }            // the plugin's, as it is this frame
using roomsCode::host;
// What the sources call of the plugin.
void netNote(const char* what,int value) { roomsCode::host->note(what,value); }
bool networkUp() { return roomsCode::host->networkUp(); }
TicketState beginTicket(Transport& n,unsigned now,const Identity& u,Request m,const char* lan,const unsigned char* c,unsigned k,const SearchAgain* a) { return host->beginTicket(n,now,u,m,lan,c,k,a); }
void cancelTicket() { host->cancelTicket(); }
const GameTicket* gameTicket() { return host->gameTicket(); }
const char* ticketError() { return host->ticketError(); }
unsigned unreachablePorts() { return host->unreachablePorts(); }
unsigned roomBytes(const char* c,unsigned char* o,unsigned n) { return host->roomBytes(c,o,n); }
bool Lobby::select(const Pick& p) { return host->select(*this,p); }
bool Lobby::configure(unsigned a,unsigned b,unsigned c) { return host->configure(*this,a,b,c); }
void Lobby::leave() { host->leave(*this); }
bool Transport::send(const void* b,unsigned n,Endpoint to) { return host->send(*this,b,n,to); }
const Packet* Transport::receive() { return host->receive(*this); }
bool Pick::valid(unsigned game) const { return host->validPick(*this,game); }
unsigned Lobby::Assembly::add(const unsigned char* b,unsigned n) { return host->piece(*this,b,n); }
bool readStart(const char* b,unsigned n,StartData& s,unsigned ports) { return host->readStart(b,n,s,ports); }
void matchSeeds(unsigned session,unsigned index,unsigned out[3]) { host->seeds(session,index,out); }
char* meshScratch(unsigned n) { return host->scratch(n); }
void setEnetThread(const void* t,EnetContext* c) { host->setEnetThread(t,c); }
namespace roomsCode { namespace {
GameTicket ticket;
void begin(const Identity& i) { netGame.begin(i); }
void tick(unsigned ms) { chat::api=*host->chat; netGame.tick(ms); }
void publish(unsigned ms) { netGame.publish(ms); }
bool command(const PPOM::Request& q,PPOM::Response& r,unsigned ms) { return netGame.command(q,r,ms); }
bool owns() { return netGame.owns(); }
bool goesOn() { return netGame.goesOn(); }
bool matchTick(unsigned ms) { return netGame.matchTick(ms); }
void gameOver(bool quit,unsigned frames,bool timedOut) { netGame.gameOver(quit,frames,timedOut); }
bool online() { return rooms.online(); }
const char* error() { return rooms.connectionError(); }
bool inRoom() { return rooms.inRoom; }
// ticket.cpp readBig: a two-player game runs on the same lobby as Direct, so the same facts in its form.
TicketState readTicket(const char* reply,unsigned size,Request mode,const char* account,const GameTicket*& out,Match& result,char* failure,unsigned cap) {
    static const SearchMode modes[]={SearchUnranked,SearchUnranked,SearchDirect,SearchRoom,SearchRanked,SearchTwos};
    const TicketAnswer a=readGameTicket(reply,size,modes[mode],account,ticket);
    if(a!=TicketMatched) { copyText(failure,cap,ticket.error); return a==TicketRefused?Rejected:InvalidReply; }
    out=&ticket;
    result=Match{};
    for(unsigned i=0;i<4;++i) {
        const TicketPlayer& p=ticket.player[i];
        if(!p.present) continue;
        if(p.local) { result.localPort=i+1; result.localToken=p.token; }
        else if(!result.remotePort) {
            result.remotePort=i+1; result.remoteToken=p.token; result.opponent=p.address;
            toUnits(result.peerName,16,p.name); toUnits(result.peerCode,9,p.code);
        }
    }
    result.host=ticket.host;
    copyText(result.id,sizeof result.id,ticket.id);
    return Matched;
}
void unreached(unsigned ports,char* out,unsigned cap) {
    Line names(out,cap);
    names.add("Could not connect to players: ");
    bool any=false;
    for(unsigned i=0;i<4;++i) if(ports>>i&1) { if(any) names.add(", "); names.add(ticket.player[i].name); any=true; }
}
void errorText(const char* reply,unsigned n,char* out,unsigned cap) { Json o; if(parseJson(reply,n,o)) o.at("error").text(out,cap,true); }
int meshBegin(Transport& n,unsigned ms) { mesh.lobby=host->room; mesh.port=host->match; return mesh.begin(n,host->gameTicket(),netGame.start.host-1u,ms); }
RoomState meshStep(unsigned ms) { return mesh.step(ms); }
void meshLeave() { mesh.leave(); }
bool meshBarrier(unsigned hi,unsigned lo) { return mesh.barrier(hi,lo); }
bool meshGo() { return mesh.go(); }
int meshFrame(unsigned f) { return mesh.frame(f); }
bool meshTop(unsigned g) { return mesh.rbs->top(mesh,g); }
unsigned meshPlayed() { return mesh.rbs->played(); }
unsigned meshSim() { return mesh.rbs->sim; }
void meshRbClose() { mesh.rbs->close(mesh); }
bool meshAgain() { const MeshRb& r=*mesh.rbs; return r.on && r.passing && *(*host->match->rb->api)->rerun && r.sim+1<r.cur; }
bool meshNeutral() { return mesh.neutral(); }
bool meshMayEnd() { return mesh.mayEnd(); }
bool meshNext(unsigned ms) { return mesh.next(ms); }
const mmlink::Calls link={mmlink::open,mmlink::close,mmlink::state,mmlink::send,mmlink::receive,mmlink::release};
const Api table={Api::Version,begin,tick,publish,command,owns,goesOn,matchTick,gameOver,NetGame::timeoutDecided,online,error,inRoom,readTicket,unreached,errorText,
    &mesh.on,meshBegin,meshStep,meshLeave,meshBarrier,meshGo,meshFrame,meshNeutral,meshMayEnd,meshNext,
    &meshRb.on,meshTop,meshPlayed,meshSim,meshRbClose,meshAgain,&link,&mesh,NetGame::readResult,characterName};
} } }
static const wii::roomsCode::EnetCalls& net() { return *(const wii::roomsCode::EnetCalls*)wii::roomsCode::host->enet; }
extern "C" {
ENetHost* enet_host_create(const ENetAddress* a,size_t b,size_t c,enet_uint32 d,enet_uint32 e) { return net().hostCreate(a,b,c,d,e); }
void enet_host_destroy(ENetHost* h) { net().hostDestroy(h); }
ENetPeer* enet_host_connect(ENetHost* h,const ENetAddress* a,size_t c,enet_uint32 d) { return net().hostConnect(h,a,c,d); }
int enet_host_service(ENetHost* h,ENetEvent* e,enet_uint32 t) { return net().hostService(h,e,t); }
ENetPacket* enet_packet_create(const void* d,size_t n,enet_uint32 f) { return net().packetCreate(d,n,f); }
void enet_packet_destroy(ENetPacket* p) { net().packetDestroy(p); }
int enet_peer_send(ENetPeer* p,enet_uint8 c,ENetPacket* k) { return net().peerSend(p,c,k); }
void enet_peer_timeout(ENetPeer* p,enet_uint32 a,enet_uint32 b,enet_uint32 c) { net().peerTimeout(p,a,b,c); }
void enet_peer_disconnect(ENetPeer* p,enet_uint32 d) { net().peerDisconnect(p,d); }
typedef void (*Ctor)();
extern const Ctor _ctors[];
const void* _prolog(const wii::roomsCode::Host* h,unsigned char*) {
    if(h->version!=wii::roomsCode::Api::Version) return nullptr;
    wii::roomsCode::host=h;
    for(const Ctor* c=_ctors;*c;++c) (*c)();
    return &wii::roomsCode::table;
}
void _epilog() {}
void _unresolved() {}
}
