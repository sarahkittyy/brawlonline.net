// The PC client's checksum of a frame (GameplaySession.cpp FrameChecksum, GameplayRollback.cpp
// ReadFighterFields), over the same fields and bytes: the frame counter, the three random number
// states and per port the active fighter, damage, stocks, position and action.
#if defined(WII_ROLLBACK) || defined(WII_ROLLBACK_MODULE)
#include "wii/rb_check.h"
#ifdef WII_ROLLBACK_MODULE
#include "wii/rb_game.h"
#endif
namespace wii { namespace rb {
namespace {
using U=unsigned;
#ifdef WII_ROLLBACK_MODULE
bool ram(U a,U n) { return gameMemory(a,n); }
#else
bool ram(U a,U n) { return (a>=0x80000000u && a<=0x81800000u-n) || (a>=0x90000000u && a<=0x93400000u-n); }
#endif
U word(U a) { return ram(a,4) && !(a&3)?*(const volatile U*)a:0; }
U pointer(U a) { U p=word(a); return ram(p,4)?p:0; }
U byte(U a) { return ram(a,1)?*(const volatile unsigned char*)a:0xff; }
// zlib's CRC-32, the value's bytes in the PC's order (low first).
U feed(U crc,U value) {
    for(U i=0;i<32;++i,value>>=1) crc=((crc^value)&1)?(crc>>1)^0xedb88320u:crc>>1;
    return crc;
}
}
unsigned checksum(Fields* out) {
    U f[4][6]={};
    for(U i=0;i<4;++i) f[i][0]=0xff;
    U entries=pointer(0x80624780),ports=0,players=0;
    if(U gg=pointer(0x805a00e0)) if(U mm=pointer(gg+8)) {
        for(U i=0;i<4;++i) if(byte(mm+0x98+i*0x5c+1)<2) { ports|=1u<<i; ++players; }
    }
    if(entries) {
        U count=word(0x80624784),seen=0;
        if(count>9) count=9;
        if(count>players) count=players;
        for(U k=0;k<count;++k) {
            U e=entries+k*0x244,port=word(e+0x58);
            if(word(e+4)==0xffffffffu || port>3 || !(ports&(1u<<port)) || (seen&(1u<<port))) continue;
            seen|=1u<<port;
            U* q=f[port];
            q[0]=byte(e+10);
            if(U owner=pointer(e+0x28)) if(U data=pointer(owner)) { q[1]=word(data+0x24); q[2]=word(data+0x34); }
            if(q[0]<4) if(U fighter=pointer(e+0x34+8*q[0])) if(U acc=pointer(fighter+0x60)) if(U en=pointer(acc+0xd8)) {
                if(U posture=pointer(en+0x0c)) { q[3]=word(posture+0x0c); q[4]=word(posture+0x10); }
                if(U status=pointer(en+0x70)) q[5]=word(status+0x34);
            }
        }
    }
    U fighters=~0u;
    for(U i=0;i<4;++i) for(U k=0;k<6;++k) fighters=feed(fighters,f[i][k]);
    fighters=~fighters;
    U crc=~0u;
    const U head[4]={word(0x901812a4),word(0x805a00bc),word(0x805a0424),word(0x8059ff58)};
    for(U i=0;i<4;++i) crc=feed(crc,head[i]);
    crc=~feed(crc,fighters);
    if(out) {
        out->game=head[0]; out->fighters=fighters;
        for(U i=0;i<3;++i) out->rng[i]=head[i+1];
        for(U i=0;i<4;++i) for(U k=0;k<6;++k) out->port[i][k]=f[i][k];
    }
    return crc;
}
} }
#endif
