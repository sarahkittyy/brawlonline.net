#include "wii/inputs.h"
#include "wii/udp.h"

namespace wii {
namespace {
unsigned read32(const unsigned char* p) {
    unsigned v=0;
    for(unsigned i=0;i<4;++i) v|=unsigned(p[i])<<(8*i);
    return v;
}
void copyPad(unsigned char* out,const unsigned char* in,bool clear) {
    for(unsigned i=0;i<64;++i) out[i]=clear && i>=0x39 && i<0x3c ? 0 : in[i];
}
}
bool InputLink::receive(const unsigned char* b,unsigned n) {
    if(!hint || !b || n!=74 || b[0]!='S' || b[1]!=1) return false;
    unsigned f=read32(b+2);
    if(f>0x7fffffffu) return false;
    unsigned char pad[64];
    copyPad(pad,b+10,clearGone);
    hint(int(f),read32(b+6),pad);
    ++received;
    return true;
}
#ifndef WII_PLAYER                    // the test fixture's (Lobby::suggest); a player's go through suggest.cpp
bool InputLink::send(Transport& net,int frame,const unsigned char* pad,bool padThread) {
    if(!peerAccepts || !pad || frame<0 || net.state()!=Playing) return false;
    // Do not take the last transmit slot from authoritative game traffic.
    if(!padThread && net.tx.head-__atomic_load_n(&net.tx.tail,__ATOMIC_ACQUIRE)>=Slots-1) return false;
    unsigned char d[74]={'S',1};
    for(unsigned i=0;i<4;++i) {
        d[2+i]=unsigned(frame)>>(8*i);
        d[6+i]=sequence>>(8*i);
    }
    copyPad(d+10,pad,clearGone);
    if(!(padThread ? net.queueHint(d) : net.send(d,sizeof d))) return false;
    ++sequence;
    ++sent;
    return true;
}
#endif
int earlyTarget(int loopFrame,int last,int delay,int elapsed,unsigned field) {
    if(loopFrame<0 || last< -1 || delay<0 || elapsed<=0 || !field) return -1;
    unsigned k=1+(unsigned(elapsed)-1)/field;
    if(k>2) return -1;
    unsigned target=unsigned(loopFrame)+k+(delay>0?delay-1:0);
    return target<=0x7fffffffu && target==unsigned(last)+1 ? int(target) : -1;
}
}
