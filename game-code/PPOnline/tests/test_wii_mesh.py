"""The inputs of 3 and 4 players (source/wii/mesh.cpp): simulated machines over a network that loses, delays, repeats and reorders
datagrams. Every machine must play the same pads on every frame; a leaver must be gone from the same frame everywhere. Then hostile packets."""
import ctypes as c,sys
from pathlib import Path
sys.path.insert(0,str(Path(__file__).parent/"host")); from build import dll
L=dll("mesh",r'''
#include "wii/mesh.h"
using namespace wii;
static unsigned long long s64_=1; static unsigned rnd(unsigned n) { s64_=s64_*6364136223846793005ull+1442695040888963407ull; return unsigned(s64_>>33)%n; }
static Mesh m[4]; static Transport t[4]; struct Fly { unsigned at; unsigned to; Packet p; bool used; }; static Fly fly[600];
static unsigned hash[4][1200],goneAt[4][4]; static const char* why=""; static int frames;
static int who(Endpoint e) { return e.ip>=100 && e.ip<104?int(e.ip-100):-1; }
EXPORT const char* reason() { return why; }
// Leave one transmit slot free on each pass. All three peers must
// get a turn even when earlier peers always have another ACK pending.
EXPORT int fair() {
    Endpoint at[4]={{100,1},{101,2},{102,3},{103,4}};
    Mesh& a=m[0]; Transport& b=t[0];
    b=Transport{}; b.phase=Playing; a.begin(15,0,at,21,1);
    unsigned mask=0;
    for(unsigned i=0;i<3;++i) {
        b.tx.tail=0; b.tx.head=Slots-1;
        for(unsigned p=1;p<=3;++p) {
            Link& k=*a.peer[p].link;
            k.syncs=4; k.received=1; k.ackPending=true;
        }
        a.pump(b,2+i);
        if(b.tx.head!=Slots) return 0;
        int p=who(b.tx.data[Slots-1].source);
        if(p<1) return 0;
        mask|=1u<<p;
    }
    return mask==14;
}
EXPORT int played() { return frames; }
// Returns the leaver's first gone frame, 0 without a leaver, or below 0 for a failure.
EXPORT int play(unsigned seed,unsigned ports,int leaver,unsigned rtt,unsigned jitter,unsigned loss,unsigned length) {
    s64_=seed*2654435761ull+1; why=""; frames=0; unsigned now=rnd(0xffffffff),next[4]={},heard[4]={}; bool off[4]={}; int told[4]={-1,-1,-1,-1};
    Endpoint at[4]; for(unsigned p=0;p<4;++p) { at[p]={100+p,(unsigned short)(5000+p)}; t[p]=Transport{}; t[p].phase=Playing; for(auto& g:goneAt[p]) g=0; for(auto& h:hash[p]) h=0; }
    for(Fly& f:fly) f.used=false;
    for(unsigned p=0;p<4;++p) if(ports>>p&1) m[p].begin(ports,p,at,1000+p*37,now);
    const unsigned leaveAt=leaver<0?~0u:60+rnd(length-200); unsigned left=0;
    for(unsigned ms=0;ms<400000;++ms) {
        ++now; bool all=true;
        for(unsigned p=0;p<4;++p) {
            if(!(ports>>p&1) || off[p]) continue;
            if(int(p)==leaver && next[p]>=leaveAt) { off[p]=true; left=now; for(unsigned o=0;o<4;++o) told[o]=int(rnd(3)?rnd(400):7200); continue; }   // "leave" arrives, or only silence tells
            if(left && told[p]>=0 && now-left>=unsigned(told[p])) { m[p].leave(unsigned(leaver),now); told[p]=-1; }
            while(const Packet* q=t[p].rx.front()) { const int from=who(q->source); if(from>=0) m[p].accept(unsigned(from),q->bytes,q->size,t[p],now); t[p].rx.pop(); }
            m[p].pump(t[p],now);
            if(m[p].failed) { why="failed"; return -1; }
            if(m[p].ready() && now%16==p) { static unsigned sub[4]; if(!next[p] && !m[p].handle(0)) {} (void)sub; }
            while(Packet* q=t[p].tx.front()) { const int to=who(q->source); if(to>=0 && rnd(100)>=loss) for(unsigned copies=rnd(50)?1:2;copies--;) for(Fly& f:fly) if(!f.used) { f.used=true; f.at=now+rtt/2+(jitter?rnd(jitter):0); f.to=unsigned(to); f.p=*q; f.p.source=at[p]; break; } q->source={0,0}; t[p].tx.pop(); }
            if(!m[p].ready()) { all=false; continue; }
            // submit two frames ahead of the one to play, then play whatever is complete
            static unsigned ahead[4]; if(!next[p] && !heard[p]) { ahead[p]=0; heard[p]=1; }
            while(ahead[p]<next[p]+3 && ahead[p]<length && m[p].room(ahead[p])) { Link::Pad pad={}; for(unsigned j=0;j<57;++j) pad.data[j]=(unsigned char)((ahead[p]*31+p*17+j*seed)>>(j&3)); if(!m[p].submit(ahead[p],pad)) { why="submit"; return -2; } ++ahead[p]; }
            Link::Pad pads[4]; unsigned gone;
            if(next[p]<length && m[p].consume(next[p],pads,gone,now)) {
                unsigned h=2166136261u; for(unsigned q=0;q<4;++q) for(unsigned char b:pads[q].data) h=(h^b)*16777619u; h=(h^gone)*16777619u;
                for(unsigned q=0;q<4;++q) if((gone>>q&1) && !goneAt[p][q]) goneAt[p][q]=next[p];
                hash[p][next[p]++]=h;
            }
            if(next[p]<length) all=false;
        }
        for(Fly& f:fly) if(f.used && int(now-f.at)>=0) { f.used=false; if(off[f.to]) continue; if(Packet* q=t[f.to].rx.reserve()) { *q=f.p; t[f.to].rx.publish(); } }
        if(all) break;
    }
    int first=-1;
    for(unsigned p=0;p<4;++p) if((ports>>p&1) && int(p)!=leaver) {
        if(next[p]!=length) { why="stuck"; frames=int(next[p]); return -3; }
        if(first<0) first=int(p);
        for(unsigned f=0;f<length;++f) if(hash[p][f]!=hash[first][f]) { why="different pads"; frames=int(f); return -4; }
        if(leaver>=0 && (!goneAt[p][leaver] || goneAt[p][leaver]!=goneAt[first][leaver])) { why="gone frame"; return -5; }
        for(unsigned q=0;q<4;++q) if(int(q)!=leaver && goneAt[p][q]) { why="someone else gone"; return -6; }
    }
    // Up to the leave the leaver played the same too.
    if(leaver>=0) for(unsigned f=0;f<next[leaver] && f<goneAt[first][leaver];++f) if(hash[leaver][f]!=hash[first][f]) { why="leaver differs"; return -7; }
    frames=int(length); return leaver<0?0:int(goneAt[first][leaver]);
}
EXPORT int hostile(const unsigned char* b,unsigned n,unsigned port) {     // into a running 4-player match; returns 1 while still bounded
    for(unsigned p=0;p<4;++p) if(p!=m[0].local && m[0].peer[p].present) { const Link& l=*m[0].peer[p].link; if(l.received>l.next+Link::Window) return 0; }
    m[0].accept(port,b,n,t[0],12345); t[0].tx.head=t[0].tx.tail=0; return 1;
}
EXPORT void calm(unsigned left) { Endpoint at[4]={{100,1},{101,1},{102,1},{103,1}}; m[0].begin(15,0,at,77,12000); t[0].phase=Playing; for(unsigned p=1;p<4;++p) { m[0].peer[p].link->peer=9; m[0].peer[p].link->syncs=4; if(left>>p&1) m[0].leave(p,12000); } }
EXPORT int state(unsigned p) { return int(m[0].peer[p].link->received)|(m[0].failed?1<<30:0); }
EXPORT unsigned magic(unsigned p) { return m[0].peer[p].link->magic; }
EXPORT int receiveClaim(const unsigned char* b,unsigned n,unsigned ms) { return m[0].accept(1,b,n,t[0],ms); }
EXPORT unsigned claims(unsigned ms,unsigned port) {
    Mesh& a=m[0]; Transport& b=t[0];
    a.pump(b,ms); unsigned n=0;
    while(auto q=b.tx.front()) {
        if(q->size>=21 && q->bytes[0]=='G' && q->bytes[1]==9 && who(q->source)==int(port)) ++n;
        b.tx.pop();
    }
    return n;
}
EXPORT int size() { return sizeof(Mesh); }
''',["source/wii/mesh.cpp","source/wii/link.cpp","source/wii/udp.cpp"],defs=("WII_SHARED_LINK_TEST",))
L.reason.restype=c.c_char_p
assert L.fair(), "a controller slot was starved"
import itertools,random,struct
links=[(20,0,0),(60,20,1),(100,30,1),(200,40,3),(200,80,8)]; n=frames=0
for seed,(ports,(rtt,jit,loss)) in enumerate(itertools.product((7,15,0b1011,0b1101,0b0101,0b1010),links),1):
    for k in range(6):
        mine=[p for p in range(4) if ports>>p&1]; leaver=-1 if k%3==0 or len(mine)<3 else mine[(seed+k)%len(mine)]
        r=L.play(seed*100+k,ports,leaver,rtt,jit,loss,600); assert r>=0,(bin(ports),leaver,rtt,jit,loss,seed*100+k,r,L.reason(),L.played()); n+=1; frames+=L.played()
print(f"PASS {n} matches of 2 to 4 players, {frames} frames: the same pads everywhere, a leaver gone from the same frame, up to 200 ms, 80 ms jitter, 8 % loss")
def claim(to,who,start,last,pads,size=None,variant=6): d=b"".join(pads); return b"G\x09"+struct.pack("<HBiiiI",to,variant,who,start,last,len(d) if size is None else size)+d
pad=[bytes([i])*64 for i in range(30)]
L.calm(0); g=L.magic(1); b=claim(g,2,0,9,pad[:10]); assert L.hostile(b,len(b),1) and L.state(2)==10                                   # a good one
# The PC offers a last frame, then advertises a late pad on a retry. Drop our
# first identical reply. No older agreement or dropped packet can end the exchange.
assert L.claims(12345,1)==0 and L.claims(12544,1)==0
late=claim(g,2,0,10,pad[:11])
assert L.receiveClaim(late,len(late),12545) and L.state(2)==11
assert L.claims(13344,1)==0 and L.claims(13345,1)==1
assert L.claims(13544,1)==0 and L.claims(13545,1)==1 and L.claims(14545,1)==0
for bad in (claim(g,2,0,12,pad[:10]),claim(g,2,-1,9,pad[:11]),claim(g,2,9,3,pad[:10]),claim(g,9,0,9,pad[:10]),claim(g,-1,0,9,pad[:10]),claim(g,0,0,9,pad[:10]),
            claim(g,1,0,9,pad[:10]),claim(g,2,0,2**31-1,pad[:10]),claim(g,2,0,9,pad[:10],size=2**32-1),claim(g,2,0,9,pad[:10],size=0),claim(g+1,2,0,9,pad[:10]),claim(g,2,0,9,pad[:10],variant=5)):
    L.calm(0); L.hostile(bad,len(bad),1); assert [L.state(p) for p in(1,2,3)]==[0,0,0],bad[:24]
L.calm(0); [L.hostile(b[:k],k,1) for k in range(len(b))]; assert L.state(2)==0
rng=random.Random(3)
for i in range(120000):
    if i%40==0: L.calm(rng.choice((0,0,2,4,8)))
    x=bytearray(claim(rng.choice((g,L.magic(2),L.magic(3),rng.getrandbits(16))),rng.randint(-1,4),rng.randint(-1,3),rng.randint(-1,40),pad[:rng.randint(0,22)]) if rng.random()<.6 else bytes(rng.getrandbits(8) for _ in range(rng.randint(0,200))))
    for _ in range(rng.randint(0,4)):
        if x: x[rng.randrange(min(len(x),40))]=rng.getrandbits(8)
    assert L.hostile(bytes(x),len(x),rng.randint(0,5)),bytes(x[:24])
print("PASS claims: 12 broken ones change nothing, truncated and 120000 hostile packets stay bounded; state",L.size(),"bytes")
