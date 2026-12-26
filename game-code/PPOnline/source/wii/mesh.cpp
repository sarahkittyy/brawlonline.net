#include "wii/mesh.h"
namespace wii {
namespace {
using Byte=unsigned char;
unsigned get32(const Byte* p) { return p[0]|unsigned(p[1])<<8|unsigned(p[2])<<16|unsigned(p[3])<<24; }
void put32(Byte* p,unsigned v) { for(unsigned i=0;i<4;++i) p[i]=Byte(v>>8*i); }
}
void Mesh::begin(unsigned matchPorts,unsigned localPort,const Endpoint (&at)[4],unsigned magic,unsigned now) {
    ports=matchPorts&15; local=Byte(localPort&3); failed=false; submitted=0; firstPeer=0;
    unsigned used=0;
    for(unsigned p=0;p<4;++p) {
        Peer& o=peer[p];
        o.present=p!=local && (ports>>p&1); o.left=false;
        o.link=&links[p==local?0:used++];
        o.raised=o.sent=now;
        for(unsigned i=0;i<4;++i) o.claim[i]=o.told[i]=-2;
        if(!o.present) continue;
#if defined(WII_ROOMS_BLOCK) || defined(WII_SHARED_LINK_TEST)
        o.link->own=localHistory;
#endif
        if(!o.link->begin((magic+p)&0xffff?(magic+p)&0xffff:1,now)) failed=true;
        o.link->to=at[p];
    }
}
unsigned Mesh::remaining() const {
    unsigned n=1;
    for(const Peer& o:peer) n+=o.present && !o.left;
    return n;
}
int Mesh::portOf(unsigned h) const {
    for(int p=0;p<4;++p) if((ports>>p&1) && !h--) return p;
    return -1;
}
bool Mesh::ready() const {
    for(const Peer& o:peer) if(o.present && !o.left && !o.link->ready()) return false;
    return !failed;
}
bool Mesh::room(unsigned frame) const {
    for(const Peer& o:peer) if(o.present && !o.left && (frame-o.link->acked>=Link::Window || frame-o.link->next>=Link::Window)) return false;
    return true;
}
bool Mesh::submit(unsigned frame,const Link::Pad& pad) {
    if(frame!=submitted || !ready() || !room(frame)) return false;
    for(Peer& o:peer) if(o.present && !o.left && !o.link->submit(frame,pad)) { failed=true; return false; }
    ++submitted;
    return true;
}
// A PC can still receive a last pad after a disconnect and advertise it
// on its next retry. Keep the PC's rollback hold open while those claims
// arrive. Both the first gone frame and our reply wait four claim intervals,
// enough for a lost retry and the next in-flight input on a slow link.
static constexpr unsigned ClaimGrace = 4 * Mesh::ClaimEvery;
bool Mesh::settled(unsigned port,unsigned now) const {
    if(now-peer[port].raised<ClaimGrace) return false;
    if(now-peer[port].raised>=ClaimHold) return true;
    const int last=int(peer[port].link->received)-1;
    for(const Peer& o:peer) if(o.present && !o.left && o.claim[port]!=last) return false;
    return true;
}
bool Mesh::consume(unsigned frame,Link::Pad (&pads)[4],unsigned& gone,unsigned now) {
    if(failed || frame>=submitted) return false;
    // Everyone first, then all at once: a half-taken frame cannot be asked for again.
    gone=0;
    const Link* mine=nullptr;
    for(unsigned p=0;p<4;++p) {
        const Peer& o=peer[p];
        if(!o.present) continue;
        if(frame<o.link->next) { gone|=o.left?1u<<p:0; continue; }
        if(frame<o.link->received) { if(!o.left) mine=o.link; continue; }
        if(!o.left || !settled(p,now)) return false;
        gone|=1u<<p;
    }
    for(Link::Pad& pad:pads) pad=Link::Pad{};
    for(unsigned p=0;p<4;++p) {
        Peer& o=peer[p];
        if(!o.present || (gone>>p&1)) continue;
        if(o.link->next!=frame) { failed=true; return false; }
        pads[p]=o.link->other[frame%Link::Window].pad;
        ++o.link->next;
    }
    if(!mine) for(const Peer& o:peer) if(o.present && !o.left) { mine=o.link; break; }
    if(!mine) { failed=true; return false; }                  // alone: the caller ends the session
    pads[local]=mine->own[frame%Link::Window].pad;
    return true;
}
void Mesh::leave(unsigned port,unsigned now) {
    if(port>3 || !peer[port].present || peer[port].left) return;
    peer[port].left=true;
    peer[port].raised=now; peer[port].sent=now-ClaimEvery;
}
bool Mesh::accept(unsigned port,const Byte* b,unsigned n,Transport& net,unsigned now) {
    if(port>3 || !peer[port].present) return false;
    Link& link=*peer[port].link;
    if(n>=2 && b[0]=='G' && b[1]==9) {
        // DisconnectClaim: {player, start, last, inputs} for another player of the match.
        if(n<21 || b[4]!=6 || (b[2]|unsigned(b[3])<<8)!=link.magic || peer[port].left) return false;
        const unsigned who=get32(b+5),start=get32(b+9),last=get32(b+13),bytes=get32(b+17);
        if(who>3 || start>last || last>=0x40000000u || bytes!=n-21 || bytes/64<last-start+1) return false;
        const int gone=portOf(who);
        if(gone<0 || unsigned(gone)==local || !peer[gone].present || unsigned(gone)==port) return false;
        leave(unsigned(gone),now);
        Peer& o=peer[gone];
        peer[port].claim[gone]=int(last);
        if(last<o.link->received) return true;
        // Higher than ours: their inputs are taken over, unless the frame was already played without them.
        if(now-o.raised>=ClaimHold || start>o.link->received) { failed=true; return false; }
        for(unsigned f=o.link->received;f<=last;++f) if(!o.link->give(f,b+21+(f-start)*64)) { failed=true; return false; }
        o.raised=now; o.sent=now-ClaimEvery;
        return true;
    }
    if(peer[port].left) return false;
    const bool ok=link.accept(b,n,net);
    if(link.conflict) failed=true;
    if(link.stopped) leave(port,now);
    return ok;
}
void Mesh::pump(Transport& net,unsigned now) {
    // Three peers can queue nine packets in one pass, but the ring has
    // eight slots. Rotate first service when a slot is actually available.
    if(net.tx.reserve()) {
        const unsigned start=firstPeer;
        bool served=false;
        for(unsigned i=0;i<4;++i) {
            const unsigned p=(start+i)&3;
            Peer& o=peer[p];
            if(!o.present || o.left) continue;
            if(!served) { firstPeer=Byte((p+1)&3); served=true; }
            o.link->pump(net,now);
        }
    }
    // A peer can advertise the same last input before it has received
    // ours. Its claim is not an acknowledgement. Repeat during the hold.
    for(unsigned g=0;g<4;++g) {
        Peer& o=peer[g];
        if(!o.present || !o.left || now-o.raised<ClaimGrace || now-o.raised>ClaimStop || now-o.sent<ClaimEvery || !o.link->received) continue;
        const unsigned last=o.link->received-1,count=o.link->received<ClaimInputs?o.link->received:unsigned(ClaimInputs),start=last+1-count;
        for(Peer& to:peer) {
            if(!to.present || to.left || !to.link->peer || (now-o.raised>=ClaimHold && to.claim[g]==int(last) && to.told[g]==int(last))) continue;
            Packet* q=net.state()==Playing?net.tx.reserve():nullptr;
            if(!q) return;                                    // the same claim again on the next pass
            Byte* b=q->bytes;
            b[0]='G'; b[1]=9; b[2]=Byte(to.link->peer); b[3]=Byte(to.link->peer>>8); b[4]=6;
            put32(b+5,handle(g)); put32(b+9,start); put32(b+13,last); put32(b+17,count*64);
            for(unsigned i=0;i<count;++i) for(unsigned j=0;j<64;++j) b[21+i*64+j]=o.link->other[(start+i)%Link::Window].pad.data[j];
            q->size=21+count*64; q->source=to.link->to;
            net.tx.publish();
            to.told[g]=int(last);
        }
        o.sent=now;
    }
}
}
