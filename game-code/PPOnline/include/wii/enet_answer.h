#pragma once
// A server that heard a connection request answers again and again until that connection is confirmed or its time is up
// (up to 30 seconds), also when whoever asked has given up. The console asks from the same UDP port every time, so an old
// request's answer arrives at the next one, and ENet takes an answer with another number (connectID) for the server's
// refusal: the search ended with "Can't reach the server.", left an answer of its own behind, and so did every search after
// it. An answer to somebody else's request is dropped before ENet sees it.
#include <enet/enet.h>
namespace wii {
inline bool othersAnswer(const ENetHost* host,const unsigned char* d,unsigned n) {
    if(!host || n<2) return false;
    const unsigned head=unsigned(d[0])<<8|d[1],at=head&ENET_PROTOCOL_HEADER_FLAG_SENT_TIME?4:2,peer=head&ENET_PROTOCOL_MAXIMUM_PEER_ID;
    if(n<at+sizeof(ENetProtocolVerifyConnect) || (d[at]&ENET_PROTOCOL_COMMAND_MASK)!=ENET_PROTOCOL_COMMAND_VERIFY_CONNECT || peer>=host->peerCount) return false;
    const unsigned char* id=d+at+sizeof(ENetProtocolVerifyConnect)-4;      // its last field
    const unsigned char* ours=(const unsigned char*)&host->peers[peer].connectID;
    for(unsigned i=0;i<4;++i) if(id[i]!=ours[i]) return true;
    return false;
}
}
