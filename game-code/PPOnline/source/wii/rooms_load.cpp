// The plugin's side of rooms: loads the block (PPOnlineRooms), lends it what it needs, answers without it.
#ifdef WII_PLAYER
#include "wii/rooms_api.h"
#include "wii/network.h"
#include "wii/rooms_enet.h"
#include "wii/enet_context.h"
#include "wii/block.h"
#include "wii/chat_api.h"
#include "wii/rooms_pictures.h"
#include "wii/replay.h"
#include <OS/OSError.h>
namespace wii {
extern const MatchPort matchPort;             // staging.cpp
void copyText(char* d,unsigned cap,const char* s) { if(!cap) return; while(cap>1 && s && *s) { *d++=*s++; --cap; } *d=0; }
namespace roomsCode {
const Api* api;
bool refused;
unsigned char* pictures;
namespace {
block::Code loaded;
bool select(Lobby& l,const Pick& p) { return l.select(p); }
bool configure(Lobby& l,unsigned seed,unsigned stage,unsigned asl) { return l.configure(seed,stage,asl); }
void leave(Lobby& l) { l.leave(); }
bool transportSend(Transport& t,const void* b,unsigned n,Endpoint to) { return t.send(b,n,to); }
const Packet* transportReceive(Transport& t) { return t.receive(); }
bool validPick(const Pick& p,unsigned game) { return p.valid(game); }
unsigned piece(Lobby::Assembly& a,const unsigned char* b,unsigned n) { return a.add(b,n); }
void seeds(unsigned session,unsigned index,unsigned* out) { matchSeeds(session,index,*(unsigned (*)[3])out); }
const EnetCalls calls={enet_host_create,enet_host_destroy,enet_host_connect,enet_host_service,enet_packet_create,enet_packet_destroy,
    enet_peer_send,enet_peer_timeout,enet_peer_disconnect};
void replayFrame(unsigned f,const void* pads,unsigned gone) { replays.frame(f,pads,gone); }
void replaySum(unsigned after,unsigned v) { replays.sum(after,v); }
const Host host={Api::Version,&menu,&room,&PPOM::g_block,beginTicket,cancelTicket,gameTicket,ticketError,unreachablePorts,roomBytes,
    select,configure,leave,setEnetThread,&calls,&chat::api,
    &matchPort,transportSend,transportReceive,validPick,piece,readStart,seeds,roomScratch,netNote,networkUp,replayFrame,replaySum};
}
void load() {
    static unsigned tries;
    if(api || refused) return;
    block::File file;
    block::open(file);
    static const block::Home homes[]={block::SoundHeap};
    if(block::load(loaded,file,block::Rooms,homes,1,Pictures,&host)) { api=(const Api*)loaded.api; pictures=loaded.extra; }
    block::close(file);
    OSReport("[Block] rooms: error %d, %d bytes at %08x\n",loaded.error,loaded.bytes,loaded.base);
    refused=!api && ++tries==3;               // each try reads the card
}
bool command(const PPOM::Request& q,PPOM::Response& r,unsigned ms) {
    if(api) return api->command(q,r,ms);
    if(q.cmd!=PPOM::CMD_ROOM) return false;
    PPOM::RoomStatus& s=*(PPOM::RoomStatus*)r.payload;
    s.error=1; s.localPort=0xff; s.serial=1;
    const char* line="Rooms could not be loaded.";
    for(unsigned i=0;line[i];++i) s.text[i]=line[i];
    return true;
}
} }
#endif
