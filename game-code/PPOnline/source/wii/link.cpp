#include "wii/link.h"
namespace wii {
#ifndef WII_ROOMS_BLOCK                       // the block has the mesh's links only
Link link1v1;
#endif
namespace {
using Byte=Link::Byte;
unsigned read16(const Byte* p) { return p[0]|unsigned(p[1])<<8; }
unsigned read32(const Byte* p) { return read16(p)|(read16(p+2)<<16); }
void put16(Byte* p,unsigned x) { p[0]=Byte(x); p[1]=Byte(x>>8); }
void put32(Byte* p,unsigned x) { put16(p,x); put16(p+2,x>>16); }
// zpp::bits little endian header followed by the MsgBody variant index.
void header(Byte* p,unsigned type,unsigned magic,unsigned variant) {
    p[0]='G'; p[1]=Byte(type); put16(p+2,magic); p[4]=Byte(variant);
}
}
bool Link::begin(unsigned id,unsigned now) {
    if(!id || id>65535) return false;
    magic=id;
    peer=syncs=next=submitted=acked=received=0;
    __atomic_store_n(&earlyLimit,0u,__ATOMIC_RELEASE);
    earlyAcks=0;
    stopped=conflict=sendSync=ackPending=false;
    to={0,0};
    advantage=theirAdvantage=0; healthPending=false; healthSeen=0; healthFrame=~0u;
    lastSync=now-200; lastInput=now-Retry; lastAck=now-AckEvery; sentTo=0;
    for(unsigned i=0;i<Window;++i) own[i].tag=other[i].tag=health[i].tag=0; // a game's checksums are not the next one's
    return true;
}
bool Link::submit(unsigned frame,const Pad& pad) {
    if(!ready() || frame!=submitted || frame>=0x40000000 ||
       frame-acked>=Window || frame-next>=Window) return false;
    Cell& s=own[frame%Window];
    s.pad=pad; s.tag=++submitted;
    return true;
}
bool Link::consume(unsigned frame,Pad& local,Pad& remote) {
    if(!ready() || frame!=next || frame>=received || frame>=submitted) return false;
    local=own[frame%Window].pad;
    remote=other[frame%Window].pad;
    ++next;
    return true;
}
#if !defined(WII_PLAYER) || defined(WII_ROOMS_BLOCK) || defined(WII_HOST_TEST)   // the mesh's (the block's copy)
bool Link::give(unsigned frame,const Byte* pad) {
    if(frame!=received || frame>=0x40000000u || frame>=next+Window) return false;
    Cell& cell=other[frame%Window];
    for(unsigned j=0;j<64;++j) cell.pad.data[j]=pad[j];
    cell.tag=frame+1;
    ++received;
    return true;
}
#endif
bool Link::accept(const Byte* wire,unsigned n,Transport& net) {
    if(!magic || stopped || conflict || !wire || n<5 || n>1200 || wire[0]!='G') return false;
    const unsigned type=wire[1],dest=read16(wire+2),variant=wire[4];
    const Byte* p=wire+5;
    if(type==4 || type==5) {
        if(n!=7 || variant!=2 || dest!=(type==4?0:magic)) return false;
        unsigned id=read16(p);
        if(!id || (peer && peer!=id)) return false;
        peer=id;
        if(type==4 || syncs<4) sendSync=true;
        if(type==5 && syncs<4) ++syncs;
        return true;
    }
    if(dest!=magic || !peer) return false;
    if(type==8 && variant==5 && n==5) { stopped=true; return true; }
    if(type==7 && variant==4 && n==14 && p[8]<=1) {
        if(!p[8]) {
            Byte reply[14];
            header(reply,7,peer,4);
            for(unsigned i=0;i<8;++i) reply[5+i]=p[i];
            reply[13]=1;
            net.send(reply,sizeof(reply),to);
        }
        return true;
    }
    if(type==6 && variant==3 && n==13) {
        // SessionHealth: the opponent's checksum of a frame both sides have confirmed.
        unsigned frame=read32(p);
        if(frame<0x40000000u && frame<next+Window) {
            Health& h=health[frame%Window];
            h.frame=frame; h.sum=read32(p+4); h.tag=frame+1;
            ++healthSeen;
        }
        return true;
    }
    if(type==3 && variant==1 && n==10) {
        unsigned last=read32(p);
        if(last>=0x40000000u) return false;
        theirAdvantage=(signed char)p[4];
        unsigned end=last+1;
        if(end>submitted) {
            // The peer may already have consumed the next one or two
            // early commits. Its cumulative ACK covers our entire submitted
            // prefix. Never retire a frame before submit() records it.
            if(end-submitted>2 || end>__atomic_load_n(&earlyLimit,__ATOMIC_ACQUIRE))
                return false;
            ++earlyAcks;
            end=submitted;
        }
        if(end>acked) acked=end;
        return true;
    }
    if(type!=1 || variant!=0 || n<18) return false;
    unsigned frame=read32(p),count=read16(p+4),bytes=read16(p+6);
    // The session accepts controller bytes only. Validate the entire
    // envelope before expanding any runs or updating the receive ring.
    constexpr unsigned padBytes=sizeof(Pad);
    static_assert(padBytes==64 && sizeof(scratch)==16*padBytes,"wire layout");
    if(!count || count>sizeof(scratch)/padBytes || bytes!=n-18 ||
       bytes!=read32(p+9) || p[8]>1 || frame>0x40000000u-count ||
       frame>next+Window-count) return false;
    const Byte* raw=p+13;
    if(p[8]) {
        if(bytes&1) return false;
        unsigned used=0;
        for(unsigned i=0;i<bytes;i+=2) {
            unsigned run=raw[i];
            if(!run || run>count*padBytes-used) return false;
            while(run--) {
                scratch[used]=raw[i+1]^(used>=64?scratch[used-64]:0);
                ++used;
            }
        }
        if(used!=count*64) return false;
        raw=scratch;
    } else if(bytes!=count*64) return false;
    for(unsigned i=0;i<count;++i) {
        unsigned f=frame+i;
        Cell& cell=other[f%Window];
        if(cell.tag==f+1) {
            for(unsigned j=0;j<64;++j)
                if(cell.pad.data[j]!=raw[i*64+j]) { conflict=true; return false; }
        } else if(f>=next) {
            for(unsigned j=0;j<64;++j) cell.pad.data[j]=raw[i*64+j];
            cell.tag=f+1;
        }
    }
    while(other[received%Window].tag==received+1) ++received;
    // An out-of-order first packet leaves a hole at frame zero. Never
    // acknowledge UINT32_MAX as if a contiguous prefix existed.
    ackPending=received!=0;
    return true;
}
void Link::pump(Transport& net,unsigned now) {
    if(!magic || stopped || conflict) return;
    Byte small[10];
    // Four replies prove local readiness only. The peer may still be
    // waiting for a lost reply. GekkoLib ignores requests after its
    // first response, so retry responses once the exchange has begun.
    // Stop periodic retries on proof the peer has entered gameplay.
    if(sendSync || ((!ready() || (!received && !acked)) && now-lastSync>=200)) {
        bool reply=sendSync || syncs;
        header(small,reply?5:4,reply?peer:0,2);
        put16(small+5,magic);
        if(net.send(small,7,to)) { sendSync=false; lastSync=now; }
    }
    if(!ready()) return;
    // To a player who takes bundles it goes along with the next input, in the same datagram.
    const bool fresh=acked!=submitted && sentTo!=submitted;
    if(ackPending && (now-lastAck>=AckEvery || (fresh && net.bundled(to)))) {
        header(small,3,peer,1);
        put32(small+5,received-1);
        small[9]=Byte(advantage);
        if(net.send(small,10,to)) { ackPending=false; lastAck=now; }
    }
    if(healthPending) {
        header(small,6,peer,3);
        Byte more[13];
        for(unsigned i=0;i<5;++i) more[i]=small[i];
        put32(more+5,healthFrame); put32(more+9,healthSum);
        if(net.send(more,13,to)) healthPending=false;
    }
    // Each new input once, with all the unanswered ones before it; the same again only when nothing came back for a
    // while. As the PC does (GekkoLib, SendInputsToPeer).
    if(acked==submitted || (sentTo==submitted && now-lastInput<Retry)) return;
    Packet* q=net.tx.reserve();
    if(!q || net.state()!=Playing) return;
    Byte* p=q->bytes;
    unsigned count=submitted-acked;
    if(count>16) count=16;
    header(p,1,peer,0);
    const unsigned raw=count*sizeof(Pad);
    // What changed since the frame before, as runs (accept() above is the other way): some 20 bytes a frame, not 64.
    unsigned bytes=0,i=0;
    const auto at=[&](unsigned n) {
        const Byte* pad=own[(acked+n/64)%Window].pad.data;
        return Byte(n<64?pad[n]:pad[n%64]^own[(acked+n/64-1)%Window].pad.data[n%64]);
    };
    while(i<raw && bytes+2<raw) {
        const Byte value=at(i);
        unsigned run=1;
        while(run<255 && i+run<raw && at(i+run)==value) ++run;
        p[18+bytes]=Byte(run); p[19+bytes]=value;
        bytes+=2; i+=run;
    }
    const bool packed=i==raw;
    if(!packed) {
        bytes=raw;
        for(i=0;i<raw;++i) p[18+i]=own[(acked+i/64)%Window].pad.data[i%64];
    }
    put32(p+5,acked); put16(p+9,count); put16(p+11,bytes);
    p[13]=packed; put32(p+14,bytes);
    q->size=18+bytes;
    q->source=to;
    net.tx.publish();
    lastInput=now; sentTo=submitted;
}
}
