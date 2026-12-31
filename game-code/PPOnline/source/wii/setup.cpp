#include "wii/setup.h"
namespace wii {
// std::seed_seq::generate specialized for three input and three output words.
// All arithmetic wraps at 32 bits. The match index starts at zero.
void matchSeeds(unsigned session,unsigned index,unsigned out[3]) {
    static_assert(sizeof(unsigned)==4,"32-bit words required");
    unsigned keys[3]={session,index,0x50502b31u};
    for(unsigned i=0;i<3;++i) out[i]=0x8b8b8b8bu;
    for(unsigned k=0;k<7;++k) {
        unsigned a=k%3,b=(k+1)%3,c=(k+2)%3;
        if(k<4) {
            unsigned x=out[a]^out[b]^out[c];
            unsigned r=1664525u*(x^(x>>27));
            unsigned s=r+(k ? a+keys[k-1] : 3u);
            out[b]+=r; out[c]+=s; out[a]=s;
        } else {
            unsigned x=out[a]+out[b]+out[c];
            unsigned r=1566083941u*(x^(x>>27)),s=r-a;
            out[b]^=r; out[c]^=s; out[a]=s;
        }
    }
    out[0]&=0x7fffffffu;
    out[1]&=0x7fffffffu;
}
bool Barrier::enter(unsigned hi,unsigned lo,bool host) {
    if(!(hi|lo) || local.atS || mismatch) return false;
    local.hash[0]=hi; local.hash[1]=lo;
    local.atS=true; local.applied=host;
    return true;
}
bool Barrier::observe(const Signals& peer,bool host,unsigned now,unsigned rtt,bool gekkoReady) {
    if(mismatch || !local.atS || !peer.atS || !(peer.hash[0]|peer.hash[1])) return false;
    if(local.hash[0]!=peer.hash[0] || local.hash[1]!=peer.hash[1]) {
        mismatch=true;
        local.go=false;
        return false;
    }
    if(!local.applied || !peer.applied) return false;
    if(!countdown) {
        if(!host && !scheduled) { releaseAt=now+rtt/2; scheduled=true; }
        if(!host && int(now-releaseAt)<0) return false;
        countdown=true; scheduled=false;
    }
    if(!local.atStart || !peer.atStart || !gekkoReady) return false;
    if(host && !local.go) { local.go=true; releaseAt=now+rtt/2; }
    started=host ? int(now-releaseAt)>=0 : peer.go;
    return started;
}
}
