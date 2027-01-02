#include "wii/lobby.h"
#include "wii/link.h"
namespace wii {
// Where the peer's input suggestions go in a 1v1 (staging.cpp: its guesses), null when they are off: then
// the state does not say "sg" and the peer sends none.
HintSink lobbyHints;
Lobby room;
bool Pick::valid(unsigned number) const {
    if(css>255 || costume>255 || asl>0x1fff || (asl&128 && asl>255)) return false;
    if((costume&63)>31 || (costume&192)==192) return false;
    if(kind>17 && !(kind>=19 && kind<=43) && kind!=50 && kind!=51 && kind!=53 &&
       !(kind==255 && !ready)) return false;
    if(stage!=65535 && stage!=65534 &&
       (!stage || stage>127 || (stage>=38 && stage<=40) ||
        (stage>=52 && stage<=54) || (stage>=56 && stage<=63))) return false;
    return number && number<=255 && (ready ? game==number : game<=number);
}
namespace {
struct Out {
#if defined(WII_STAGING) || defined(WII_PLAYER)
    static constexpr unsigned capacity=16386;
    char* data;
    bool bind() { data=roomScratch(capacity); return data!=nullptr; }
#else
    static constexpr unsigned capacity=1082;
    char data[capacity];
    bool bind() { return true; }
#endif
    unsigned n;
    void put(char c) { if(n<capacity) data[n++]=c; }
    void str(const char* s) { while(*s) put(*s++); }
    void num(unsigned v) {
        char digits[10]; unsigned i=0;
        do { digits[i++]=(char)('0'+v%10); v/=10; } while(v);
        while(i) put(digits[--i]);
    }
    void coord(int x) { if(x<0) put('-'); num(x<0?-x:x); }
    void hex(unsigned v,unsigned digits) {
        while(digits) put("0123456789abcdef"[(v>>(4*--digits))&15]);
    }
    void flag(bool b) { str(b?"true":"false"); }
    bool send(Transport& net) { return n<capacity && net.send(data,n); }
};
#if defined(WII_STAGING) || defined(WII_PLAYER)
bool startFields(Out& o,const StartData& s) {
    if(s.flags!=15 || s.used>sizeof s.names) return false;
    o.str(R"(,"ports":3,"sync":{"game_frame":")");
    for(unsigned x:s.frame) o.hex(x,8);
    o.str(R"(","app":)"); o.num(s.app);
    o.str(R"(,"serial":)"); o.num(s.serial);
    o.str(R"(,"rng":[)");
    for(unsigned i=0;i<3;++i) { if(i) o.put(','); o.num(s.rng[i]); }
    o.put(']');
    if(s.positions) {
        o.str(R"(,"start_pos":[)");
        for(unsigned i=0;i<4;++i) { if(i) o.put(','); o.num(s.points[i]); }
        o.put(']');
    }
    o.put('}');
    if(s.haveHolds) {
        o.str(R"(,"holds":[)");
        for(unsigned i=0;i<4;++i) { if(i) o.put(','); o.num(s.holds[i]); }
        o.put(']');
        if(s.holdsUntil) { o.str(R"(,"holds_until":)"); o.num(s.holdsUntil); }
    }
    o.str(R"(,"tasks":[)");
    unsigned cursor=0,count=0;
    for(unsigned list=0;list<71;++list) {
        if(list) o.put(',');
        o.put('[');
        bool first=true;
        while(true) {
            if(cursor>=s.used) return false;
            unsigned n=(unsigned char)s.names[cursor++];
            if(n==255) break;
            if(n>48 || cursor+n>s.used || ++count>768) return false;
            if(!first) o.put(',');
            first=false;
            o.put('"');
            while(n--) {
                unsigned char c=s.names[cursor++];
                if(c<32 || c>=127 || c=='"' || c=='\\') return false;
                o.put(c);
            }
            o.put('"');
        }
        o.put(']');
    }
    o.put(']');
    return count && count==s.count && cursor==s.used;
}
#endif
// Shared on the single game thread only.
static Out o;
// A host setup can exceed the whole TX ring when the peer asks for
// 548-byte packets. Keep the serialized message and its number stable across
// ticks. Restarting at piece zero on a full ring starves the last pieces.
bool flushPieces(Lobby& l,unsigned now) {
    const unsigned stride=l.pendingStride;
    // Strip C. F headers contain the little-endian message ID, index and count.
    const unsigned id=l.pace.id;
    unsigned char part[1200]={'F'};
    for(unsigned j=0;j<4;++j) part[1+j]=(unsigned char)(id>>(8*j));
    part[6]=(o.n-2)/stride+1;
    for(unsigned k=l.pendingPiece;k<part[6];++k) {
        const unsigned index=l.pace.piece(k,part[6]);
        part[5]=(unsigned char)index;
        unsigned len=o.n-1-index*stride;
        if(len>stride) len=stride;
        for(unsigned j=0;j<len;++j) part[7+j]=o.data[1+index*stride+j];
        if(!l.pace.room(now) || !l.net->send(part,len+7)) {
            l.pendingPiece=k;
            return false;
        }
        l.pace.went();
    }
    l.pendingPiece=l.pendingStride=0;
    return true;
}
bool announce(Lobby& l,unsigned now) {
    if(!o.bind()) return false;
    if(l.pendingStride) return flushPieces(l,now);
    o.n=0;
    o.str(R"(C{"t":"st","v":1,"sp":1,"slot":)"); o.num(l.match.localPort-1);
    o.str(R"(,"host":)"); o.flag(l.match.host); o.str(R"(,"behind":)"); o.flag(l.behind);
    o.str(R"(,"gb":1)");
    if(l.inputs.hint) o.str(R"(,"sg":1)");
    const Pointer& cursor=l.local.stagePointer;
    if(cursor.on && !l.inputsActive) {
        o.str(R"(,"sc":[)"); o.num(cursor.page);
        o.put(','); o.coord(cursor.x); o.put(','); o.coord(cursor.y);
        o.put(','); o.num(cursor.turns); o.put(']');
    }
    // The shipped desktop bridge transports pages 0..7. Project+ stage
    // tables use 0..4. Reserve (7,0) for a hand, outside the stage pages.
    const Pointer& hand=l.local.hand;
    if(hand.on && !cursor.on && !l.inputsActive) {
        o.str(R"(,"sc":[7,)"); o.coord(hand.x);
        o.put(','); o.coord(hand.y); o.str(",0]");
    }
    if(l.steps.game) {
        const GsMessage& g=l.steps;
        o.str(R"(,"x":{"gs":{"g":)"); o.num(g.game);
        if(g.asl) { o.str(R"(,"l":)"); o.num(g.asl); }
        if(g.aslHigh) { o.str(R"(,"lh":)"); o.num(g.aslHigh); }
        o.str(R"(,"a":[)");
        for(unsigned i=0;i<g.actions.count && i<sizeof g.actions.stage;++i) { if(i) o.put(','); o.num(g.actions.stage[i]); }
        o.str("]}");
        if(g.ping) {
            o.str(R"(,"pg":{"r":)"); o.num(g.ping-1u);
            o.str(R"(,"a":)"); o.num(g.pingAnswer); o.put('}');
        }
        o.put('}');
    }
    const Signals& sig=l.barrier.local;
    o.str(R"(,"game":"RSBE01","match":)"); o.num(l.index); o.str(R"(,"at_s":)"); o.flag(sig.atS);
    o.str(R"(,"applied":)"); o.flag(sig.applied);
    o.str(R"(,"at_start":)"); o.flag(sig.atStart);
    o.str(R"(,"go":)"); o.flag(sig.go);
    o.str(R"(,"setup":")"); o.hex(sig.hash[0],8); o.hex(sig.hash[1],8); o.put('"');
    if(sig.atS) { o.str(R"(,"hold":)"); o.num(sig.hold); o.str(R"(,"hold_after":true)"); }
    if(l.match.host && l.agreed.configured) {
#if defined(WII_STAGING) || defined(WII_PLAYER)
        if(sig.atS && l.haveStart && !l.startData.haveHolds && l.peerStatus.atS && l.peerStatus.holdKnown) {
            // The joiner applies our start state only with both players' held buttons in it.
            StartData& s=l.startData;
            for(unsigned& h:s.holds) h=0;
            s.holds[l.match.localPort-1]=sig.hold;
            s.holds[l.match.remotePort-1]=l.peerStatus.hold;
            s.holdsUntil=l.peerStatus.holdAfter?140:0;
            s.haveHolds=true;
        }
        if(sig.atS && !l.barrier.countdown && (!l.haveStart || !startFields(o,l.startData))) return false;
#endif
        if(l.haveInit) {
            o.str(R"(,"init_match":)"); o.num(l.index); o.str(R"(,"init":")");
            for(unsigned char b:l.init) o.hex(b,2);
            o.put('"');
        }
        const Setup& s=l.agreed.setup;
        o.str(R"(,"seed":)"); o.num(l.agreed.seed);
        o.str(R"(,"match_setup":{"game":)"); o.num(l.index+1); o.str(R"(,"stage":)"); o.num(s.stage);
        o.str(R"(,"asl":)"); o.num(s.asl&255);
        if(s.asl>>8) { o.str(R"(,"aslh":)"); o.num(s.asl>>8); }
        o.str(R"(,"players":[)");
        for(unsigned i=0;i<2;++i) {
            const Fighter& f=s.player[i];
            if(i) o.put(',');
            o.put('['); o.num(f.kind); o.put(','); o.num(f.costume); o.str(",\"");
            for(unsigned char b:f.controls) o.hex(b,2);
            o.str("\"]");
        }
        o.str("]}");
    }
    o.str(R"(,"lock":{"ready":)");
    const Pick& p=l.local;
    o.flag(p.ready);
    o.str(R"(,"css":)"); o.num(p.css);
    o.str(R"(,"kind":)"); o.num(p.kind);
    o.str(R"(,"costume":)"); o.num(p.costume);
    o.str(R"(,"stage":)"); o.num(p.stage);
    o.str(R"(,"asl":)"); o.num(p.asl&255);
    o.str(R"(,"aslh":)"); o.num(p.asl>>8);
    o.str(R"(,"game":)"); o.num(p.game);
    o.str(R"(,"team":255,"pv":")");
    const char* hex="0123456789abcdef";
    for(unsigned char b:p.controls) { o.put(hex[b>>4]); o.put(hex[b&15]); }
    o.str("\"}}");
    // Older desktop builds cannot reassemble 548-byte pieces.
    const unsigned stride=l.peerSmallPieces?541:1193;
    if(o.n>=Out::capacity) return false;
    if(!l.pace.due(o.data,o.n,now)) return true;
    if(o.n<=stride+7) {
        const bool out=o.send(*l.net);
        if(!out) l.pace.failed();
        return out;
    }
    l.pendingStride=stride;
    return flushPieces(l,now);
}
}

unsigned Lobby::Assembly::add(const unsigned char* b,unsigned n) {
    if(n<=7 || n>1200 || b[0]!='F') return 0;
    unsigned key=0;
    for(unsigned i=0;i<4;++i) key|=unsigned(b[1+i])<<(8*i);
    const unsigned index=b[5],total=b[6],len=n-7;
    if(total<2 || total>31 || index>=total) return 0;
    if(!mask || key!=id) { id=key; count=total; mask=stride=tail=0; }
    if(count!=total || (mask&(1u<<index))) return 0;
    if(index+1==total) {
        tail=len;
        for(unsigned i=0;i<len;++i) last[i]=b[7+i];
    } else {
        if((len!=1193 && len!=541) || (stride && stride!=len) ||
           (total-1)*len>=sizeof(text)) return 0;
        stride=len;
        for(unsigned i=0;i<len;++i) text[index*len+i]=b[7+i];
    }
    mask|=1u<<index;
    if(mask!=(1u<<total)-1) return 0;
    mask=0;
    unsigned offset=stride*(total-1);
    if(tail>stride || offset+tail>sizeof(text)) return 0;
    for(unsigned i=0;i<tail;++i) text[offset+i]=last[i];
    return offset+tail;
}

bool Lobby::start(Transport& udp,unsigned now) {
    const Match* m=ticketResult();
    if(!m || udp.state()!=Playing || !m->opponent.same(udp.peer) || pollTicket(now)!=RawReady) return false;
    net=&udp;
    inputs=InputLink{};
    inputs.hint=lobbyHints;
    match=*m;
    index=0;
    pendingPiece=pendingStride=0;
    agreed=Offer{};
    haveInit=peerSmallPieces=false;
    steps=peerSteps=GsMessage{};
    peerQuality=peerDesync=false;
    barrier=Barrier{};
#if defined(WII_STAGING) || defined(WII_PLAYER)
    haveStart=false;
    startPackets=0;
#endif
    peerStatus=Signals{};
    seeds[0]=seeds[1]=seeds[2]=0;
    local=Pick{};
    local.css=local.kind=255;
    local.stage=65535;
    remote=local;
    state=Waiting;
    taken=Taken{};
    taken.since=taken.lastAt=now;
    roomRefused[0]=0;
    inputsActive=behind=false; seen=false; cursor=0;
    for(auto& probe:probes) probe.pending=false;
    parts.mask=pongs=rtt=0;
    timing=InputDelay{};
    heard=now; sent=now-50; pingAt=now-200;
    return true;
}
// Leave the transport, ping history and session seed intact. Only local
// Game Set plus the CSS transition can advance this counter.
bool Lobby::nextGame(unsigned now) {
    if(!net || !inputsActive || !agreed.configured || !agreed.seeded ||
       !barrier.started || barrier.mismatch || state!=BothLocked || index>=254)
        return false;
    ++index;
    inputsActive=behind=false;
    pendingPiece=pendingStride=0;
    haveInit=false;
    unsigned seed=agreed.seed;
    agreed=Offer{};
    agreed.seeded=true;
    agreed.seed=seed;
    barrier=Barrier{};
    peerStatus=Signals{};
#if defined(WII_STAGING) || defined(WII_PLAYER)
    haveStart=false;
    startPackets=0;
#endif
    parts.mask=0;
    local=Pick{};
    local.css=local.kind=255;
    local.stage=65535;
    remote=local;
    state=Present;
    // The previous game's last input may precede the end banner by
    // several seconds. Give the next CSS its own bounded interval.
    heard=now;
    sent=now-50;
    return true;
}
bool Lobby::agrees(const Setup& s) const {
    if(!local.ready || !remote.ready || match.localPort>2 || match.remotePort>2 ||
       !match.localPort || !match.remotePort || s.stage>=65534) return false;
    for(unsigned i=0;i<2;++i) {
        const Pick& p=match.localPort==i+1 ? local : remote;
        const Fighter& f=s.player[i];
        if(f.kind!=p.kind || f.costume!=p.costume) return false;
        if(!sameControls(p.controls,f.controls)) return false;
    }
    Pick verify=local;
    verify.stage=s.stage; verify.asl=s.asl;
    return verify.valid(index+1);
}
// Called with the result of the game's stage decision, never invent a random stage.
bool Lobby::configure(unsigned seed,unsigned stage,unsigned asl) {
    if((index && seed!=agreed.seed) || !match.host || state!=BothLocked || agreed.configured) return false;
    Setup s={};
    s.stage=stage; s.asl=asl;
    for(unsigned i=0;i<2;++i) {
        const Pick& p=match.localPort==i+1 ? local : remote;
        Fighter& f=s.player[i];
        f.kind=p.kind; f.costume=p.costume;
        for(unsigned j=0;j<60;++j) f.controls[j]=p.controls[j];
    }
    if(!agrees(s)) return false;
    agreed.seeded=agreed.configured=true;
    agreed.seed=seed;
    agreed.setup=s;
    matchSeeds(seed,index,seeds);
    sent-=50;
    return true;
}
bool Lobby::select(const Pick& pick) {
    if(agreed.configured) return false;
    if(state==Silent || state==Left || !pick.valid(index+1)) return false;
    local=pick;
    sent-=50;
    return true;
}
bool Lobby::connectInputs(unsigned magic,unsigned now) {
    if(inputsActive || state!=BothLocked || !agreed.configured || barrier.mismatch) return false;
    inputsActive=link1v1.begin(magic,now);
    return inputsActive;
}
RoomState Lobby::step(unsigned now) {
    if(state==Left || state==Silent) return state;
    if(net->state()!=Playing) return state=Silent;
    for(unsigned i=0;i<Slots;++i) {
        const Packet* q=net->receive();
        if(!q) break;
        const unsigned char* b=q->bytes;
        unsigned n=q->size;
        ++taken.packets; taken.lastAt=now;
        if(n>taken.largest) taken.largest=n;
        if(inputsActive && n && b[0]=='G') {
            // During gameplay the other client can stop broadcasting lobby
            // state. Only actual input progress should renew the timeout.
            unsigned before=link1v1.received;
            if(link1v1.accept(b,n,*net) && link1v1.received>before) heard=now;
        } else if(n && b[0]=='S') {
            if(state==BothLocked && barrier.started && !barrier.mismatch)
                inputs.receive(b,n);
        } else if(Transport::pong(*q)) {
            for(auto& probe:probes) {
                if(!probe.pending) continue;
                bool same=true;
                for(unsigned j=1;j<9;++j) if(probe.bytes[j]!=b[j]) same=false;
                if(same) {
                    probe.pending=false;
                    if(over) heard=now;
                    const unsigned sample=Transport::took(*q,now-probe.when);
                    if(timing.pong(sample,probe.when+sample)) {     // when it came, not when we got to it
                        lastRtt=sample;
                        rtt=timing.measured?unsigned(timing.controlMs):sample;
                        ++pongs;
                    }
                    break;
                }
            }
        } else if(n>1 && (b[0]=='C' || b[0]=='F')) {
            bool frag=b[0]=='F';
            unsigned size=frag?parts.add(b,n):n-1;
            taken.pieces+=frag;
            if(size) {
                Offer incoming={};
                Pick candidate={};
                Control msg=parseRoom(frag?parts.text:(const char*)b+1,size,match,candidate,&incoming,index);
                if(msg==Ignore) ++taken.refused;
                if(msg==HandMessage && !inputsActive && !agreed.configured) {
                    remote.hand=candidate.hand;
                    handAt=now;
                }
                if(msg==StateMessage) {
                    Pick previous=remote;
                    remote=candidate;
                    bool ok=!agreed.configured || agrees(agreed.setup);
                    if(incoming.configured) {
                        ok=ok && !match.host && incoming.seeded && (!index || incoming.seed==agreed.seed) && agrees(incoming.setup);
                        if(agreed.configured)
                            ok=ok && agreed.seed==incoming.seed && agreed.setup.stage==incoming.setup.stage &&
                               agreed.setup.asl==incoming.setup.asl;
                        if(agreed.haveInit) {
                            if(!incoming.haveInit) ok=false;
                            for(unsigned j=0;j<32;++j) if(incoming.init[j]!=agreed.init[j]) ok=false;
                        }
                        if(ok) { agreed=incoming; matchSeeds(agreed.seed,index,seeds); }
                    }
                    if(ok) {
                        peerSmallPieces=incoming.smallPieces;
                        net->bundle({0,0},incoming.bundles);
                        inputs.peerAccepts=incoming.suggestions;
                        if(incoming.steps.game) peerSteps=incoming.steps;
                        peerStatus=incoming.status;
#if defined(WII_STAGING) || defined(WII_PLAYER)
                        if(!match.host && incoming.configured && peerStatus.atS &&
                           peerStatus.applied && barrier.local.atS && !haveStart &&
                           peerStatus.hash[0]==barrier.local.hash[0] &&
                           peerStatus.hash[1]==barrier.local.hash[1]) {
                            ++startPackets;
                            haveStart=readStart(frag?parts.text:(const char*)b+1,size,startData);
                        }
#endif
                        ++taken.states;
                        seen=true; handAt=stateAt=heard=now;
                    }
                    else { ++taken.differs; remote=previous; }
                }
                if(msg==LeaveMessage) { peerQuality=incoming.quality; state=Left; }
                if(msg==DesyncMessage) peerDesync=true;
            }
        }
        net->release();
        if(state==Left) return state;
    }
    if(now-heard>=7200) return state=Silent;
    if(inputsActive) {
        if(link1v1.stopped || link1v1.conflict) return state=Silent;
        link1v1.pump(*net,now);
    }
    // Once the fight runs nothing in it changes, and it is the biggest packet there is.
    const bool fighting=inputsActive && link1v1.next>120;
    if(now-sent>=(fighting && !pendingStride?250u:50u) && announce(*this,now)) sent=now;
    if(now-pingAt>=200) {
        Probe& probe=probes[cursor++%8];
        unsigned char* ping=probe.bytes;
        ping[0]='P';
        Transport::put4(ping+1,now*1000);
        Transport::put4(ping+5,0);                  // the worker's (udp.h)
        probe.when=now;
        probe.pending=net->send(ping,9);
        pingAt=now;
    }
    return state=(!seen || !pongs)?Waiting:(local.ready && remote.ready?BothLocked:Present);
}
void Lobby::leave() {
    pendingPiece=pendingStride=0;
    if(state==Left || state==Silent) return;
    if(!o.bind()) { state=Left; return; }
    o.n=0;
    o.str(R"(C{"t":"leave","v":1,"slot":)"); o.num(match.localPort-1); o.put('}');
    for(unsigned i=0;i<3;++i) if(!o.send(*net)) break;
    state=Left;
}
}
