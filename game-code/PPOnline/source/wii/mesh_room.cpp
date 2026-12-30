#include "wii/mesh_room.h"
#include "wii/json.h"
namespace wii {
namespace {
enum : unsigned { Capacity=16386,Silence=7200,NeverHeard=20000 };     // Online/Timeouts.h
const char NeverHeardFrom[]="never heard from ";
// A 2v2 session's leave reasons (GameplaySession.cpp TWOS_READY_TIMEOUT, TWOS_GROUP_ENDED).
const char* const TwosWhy[]={"2v2 ready timeout","2v2 group ended"};
bool has(const char* text,const char* part) {
    for(unsigned i=0;text[i];++i) {
        unsigned k=0;
        while(part[k] && text[i+k]==part[k]) ++k;
        if(!part[k]) return true;
    }
    return false;
}
int nibble(char c) { return c>='0' && c<='9'?c-'0':c>='a' && c<='f'?c-'a'+10:c>='A' && c<='F'?c-'A'+10:-1; }
// A string of exactly n bytes in hex.
bool hex(const Json& v,Byte* out,unsigned n) {
    if(!v.string() || unsigned(v.end-v.p)<2*n+2 || v.p[2*n+1]!='"') return false;
    for(unsigned i=0;i<n;++i) {
        const int a=nibble(v.p[1+2*i]),b=nibble(v.p[2+2*i]);
        if(a<0 || b<0) return false;
        out[i]=Byte(a*16+b);
    }
    return true;
}
bool word(const Json& v,unsigned& out) { long long n; if(!v.number(0,0xffffffffll,n)) return false; out=unsigned(n); return true; }
unsigned aslWord(int low,int high) { return low&128?unsigned(low):unsigned(low)|unsigned(high&31)<<8; }
bool readLock(const Json& o,Pick& p,Byte& team) {
    p=Pick{};
    const Json ready=o.at("ready");
    const int css=o.at("css").integer(0,255,-1),kind=o.at("kind").integer(0,255,-1),costume=o.at("costume").integer(0,255,-1),
        stage=o.at("stage").integer(0,65535,-1),asl=o.at("asl").integer(0,255,0),high=o.at("aslh").integer(0,31,0),game=o.at("game").integer(0,255,-1);
    if(!o.object() || !ready.isFlag() || css<0 || kind<0 || costume<0 || stage<0 || game<0) return false;
    const int colour=o.at("team").integer(0,255,255);
    team=colour<3?Byte(colour):Byte(NoTeam);
    p.ready=ready.flag(); p.css=unsigned(css); p.kind=unsigned(kind); p.costume=unsigned(costume); p.stage=unsigned(stage); p.game=unsigned(game);
    p.asl=aslWord(asl,high);
    if(!hex(o.at("pv"),p.controls,60)) return false;
    return p.valid(p.ready?p.game:255);
}
bool readSetup(const Json& o,MeshSetup& s) {
    s=MeshSetup{};
    const int game=o.at("game").integer(1,255,0),stage=o.at("stage").integer(1,127,0);
    const Json players=o.at("players");
    if(!game || !stage || !players.array() || players.size()<2 || players.size()>4) return false;
    s.game=unsigned(game); s.stage=unsigned(stage); s.asl=aslWord(o.at("asl").integer(0,255,0),o.at("aslh").integer(0,31,0));
    s.teams=o.at("teams").flag(); s.colors=s.teams && o.at("teamColors").flag();
    if(o.at("rs")) return false;              // a desynced game played again: not offered to a Wii
    unsigned index=0;
    Seat seats[4]={};
    for(Json e=players.first();e;e=players.next(e),++index) {
        const unsigned n=e.size();
        if(!e.array() || n<3 || n>5) return false;
        Json f=e.first();
        const int kind=f.integer(0,255,-1); f=e.next(f);
        const int costume=f.integer(0,255,-1); f=e.next(f);
        const Json controls=f;
        int colour=255,port=int(index);
        if(n>3) { f=e.next(f); colour=f.integer(0,255,-1); }
        if(n>4) { f=e.next(f); port=f.integer(0,3,-1); }
        if(kind<0 || costume<0 || port<0 || colour<0 || (colour>2 && colour!=255) || s.port[port].present) return false;
        MeshSetup::One& one=s.port[port];
        one.present=true; one.team=s.teams?Byte(colour):Byte(NoTeam);
        one.f.kind=unsigned(kind); one.f.costume=unsigned(costume);
        if(!hex(controls,one.f.controls,60)) return false;
        Pick check={};
        check.ready=true; check.game=1; check.kind=one.f.kind; check.costume=one.f.costume; check.stage=s.stage; check.asl=s.asl;
        if(!check.valid(1)) return false;
        seats[port]={true,one.team};
    }
    return !s.teams || decideTeams(true,seats).teams;
}
bool readSteps(const Json& o,GsMessage& g) {
    g=GsMessage{};
    const Json gs=o.at("gs"),list=gs.at("a");
    const int game=gs.at("g").integer(1,255,0);
    if(!game || !list.array() || list.size()>64) return false;
    for(Json e=list.first();e;e=list.next(e)) {
        const int id=e.integer(1,255,0);
        if(!id) { g=GsMessage{}; return false; }
        g.actions.stage[g.actions.count++]=Byte(id);
    }
    g.game=Byte(game); g.asl=Byte(gs.at("l").integer(0,255,0)); g.aslHigh=Byte(gs.at("lh").integer(0,255,0));
    return true;
}
// Sides of two: {"gs":{"g","p":[step,stage,...],"l","lh"}}, from the host also "h":[[...],[...]] and "n":[four counts].
bool readTeamSteps(const Json& o,TeamSteps& s) {
    s=TeamSteps{};
    const Json gs=o.at("gs"),list=gs.at("p"),h=gs.at("h"),n=gs.at("n");
    const int game=gs.at("g").integer(1,255,0);
    if(!game || !list.array()) return false;
    for(Json e=list.first();e && s.presses.count<64;e=list.next(e)) {
        const int step=e.integer(0,63,-1);
        e=list.next(e);
        const int stage=e?e.integer(1,255,0):0;
        if(step<0 || !stage) break;
        s.presses.press[s.presses.count++]={Byte(step),Byte(stage)};
    }
    s.game=Byte(game); s.asl=Byte(gs.at("l").integer(0,255,0)); s.aslHigh=Byte(gs.at("lh").integer(0,255,0));
    if(!h.array() || h.size()!=2 || !n.array() || n.size()!=4) return true;
    unsigned side=0,port=0;
    for(Json e=h.first();e && side<2;e=h.next(e),++side) {
        Actions& a=s.host.actions[side];
        if(e.array()) for(Json x=e.first();x && a.count<64;x=e.next(x)) { const int id=x.integer(1,255,0); if(!id) break; a.stage[a.count++]=Byte(id); }
    }
    for(Json e=n.first();e && port<4;e=n.next(e),++port) s.host.taken[port]=Byte(e.integer(0,64,0));
    return s.fromHost=true;
}
void quote(JsonOut& o,const Byte* b,unsigned n) {
    o.sep(); o.put('"');
    for(unsigned i=0;i<n;++i) { o.put("0123456789abcdef"[b[i]>>4]); o.put("0123456789abcdef"[b[i]&15]); }
    o.put('"');
}
}
bool readMeshState(const char* text,unsigned n,MeshState& m) {
    m=MeshState{};
    Json o;
    if(!text || !n || n>16384 || !parseJson(text,n,o,12) || !o.object()) return false;
    // The one message without its sender's port (GameplaySession.cpp, SendDesync): the address says who.
    if(o.at("t").is("desync")) return m.desync=word(o.at("m"),m.match);
    const int slot=o.at("slot").integer(0,3,-1);
    if(slot<0) return false;
    m.slot=unsigned(slot);
    if(o.at("t").is("leave")) {
        char why[161];
        o.at("why").text(why,sizeof why);
        m.unheard=has(why,NeverHeardFrom);
        m.why=has(why,TwosWhy[0])?1:has(why,TwosWhy[1])?2:0;
        return m.leave=true;
    }
    if(!o.at("t").is("st") || o.at("v").integer(1,1,0)!=1 || !o.at("game").is("RSBE01")) return false;
    if(!word(o.at("match"),m.match)) return false;
    m.host=o.at("host").flag(); m.small=o.at("sp").integer(1,1000,0)>0; m.bundles=o.at("gb").integer(1,1000,0)>0;
    m.status.atS=o.at("at_s").flag(); m.status.applied=o.at("applied").flag(); m.status.atStart=o.at("at_start").flag(); m.status.go=o.at("go").flag();
    Byte hash[8];
    if(hex(o.at("setup"),hash,8)) for(unsigned i=0;i<8;++i) m.status.hash[i/4]=m.status.hash[i/4]<<8|hash[i];
    long long held;
    if(o.at("hold").number(0,65535,held)) { m.status.hold=unsigned(held)&0x3f7f; m.status.holdKnown=true; }
    m.status.holdAfter=o.at("hold_after").flag();
    m.haveLock=readLock(o.at("lock"),m.lock,m.team);
    if(const Json c=o.at("sc")) if(c.array() && (c.size()==3 || c.size()==4)) {
        Json e=c.first();
        const int page=e.integer(0,7,-1); e=c.next(e);
        const int x=e.integer(-4096,4096,9999); e=c.next(e);
        const int y=e.integer(-4096,4096,9999); e=c.next(e);
        const int turns=e?e.integer(0,255,-1):0;
        if(page>=0 && page<7 && x<9999 && y<9999 && turns>=0) m.cursor={short(x),short(y),Byte(page),Byte(turns),true};
    }
    m.haveSetup=o.at("match_setup").object() && readSetup(o.at("match_setup"),m.setup);
    m.haveSeed=word(o.at("seed"),m.seed);
    m.haveInit=hex(o.at("init"),m.init,32) && m.init[20]<16 && word(o.at("init_match"),m.initMatch);
    readSteps(o.at("x"),m.steps);
    readTeamSteps(o.at("x"),m.team_);
    return true;
}

// ---- the session
void MeshRoom::resetGame() {
    behind=configured=haveInit=haveStart=inputsActive=mismatch=countdown=started=hostGone=desynced=false;
    pointer=Pointer{};
    setup=MeshSetup{}; status=Signals{}; setupError=SetupOk;
    mine=Pick{}; mine.css=mine.kind=255; mine.stage=65535;
    appliedAt=goAt=0;
    for(One& o:one) { o.lock=mine; o.status=Signals{}; o.cursor=Pointer{}; if(o.parts) o.parts->mask=0; }
    sendPort=-1; sendPiece=0;
}
void MeshRoom::begin(Transport& udp,const GameTicket& t,unsigned hostPort,unsigned now) {
    net=&udp; local=t.localPort; host=Byte(hostPort<4 && t.player[hostPort].present?hostPort:local);
    copyText(name,sizeof name,t.player[local].name);
    begunAt=now; players=unheard=0; aborted=false;
    unsigned used=0;
    index=0; seeded=false; seed=0; team=NoTeam; steps=GsMessage{}; team_=TeamSteps{};
    for(unsigned i=0;i<4;++i) {
        One& o=one[i];
        o.parts=&pieces[i==local?0:used++];
        players+=t.player[i].present;
        o.expected=t.player[i].present && i!=local; o.left=o.seen=o.small=o.measured=false;
        o.at=t.player[i].address; o.team=NoTeam; o.steps=GsMessage{}; o.team_=TeamSteps{};
        o.why=0; o.placedKind=o.placedCss=0xff; o.placedCostume=o.placedGame=0; o.placedReady=false;
        o.heard=now; o.rtt=0; o.timing=InputDelay{};
    }
    resetGame();
    for(Probe& p:probes) p.waiting=0;
    cursor=0; length=0;
    sent=now-50; pingAt=now-200;
}
unsigned MeshRoom::here() const {
    unsigned b=1u<<local;
    for(unsigned i=0;i<4;++i) if(one[i].expected && !one[i].left) b|=1u<<i;
    return b;
}
unsigned MeshRoom::slowest() const {
    unsigned r=0;
    for(const One& o:one) if(o.expected && !o.left && o.rtt>r) r=o.rtt;
    return r<5000?r:5000;
}
bool MeshRoom::allSeen() const {
    for(const One& o:one) if(o.expected && !o.left && !(o.seen && o.measured)) return false;
    return true;
}
bool MeshRoom::allLocked() const {
    if(!mine.ready || mine.game!=index+1 || !allSeen()) return false;
    for(const One& o:one) if(o.expected && !o.left && !(o.lock.ready && o.lock.game==index+1)) return false;
    return true;
}
bool MeshRoom::select(const Pick& p,Byte colour) {
    if(configured || !p.valid(index+1)) return false;
    mine=p; team=colour<3?colour:Byte(NoTeam);
    sent-=50;
    return true;
}
void MeshRoom::drop(unsigned port,unsigned now) {
    One& o=one[port];
    if(!o.expected || o.left) return;
    o.left=true;
    if(inputsActive) inputs.leave(port,now);
    // Never heard at all before the first game: its own connection to someone failed. They play together or not at
    // all (OnPeerLeft, NEVER_HEARD_FROM), and the others hear why at once.
    if(!o.seen && !index && !started) {
        unheard|=Byte(1u<<port);
        if(players>=3) aborted=true;
        char why[40];
        Line(why,sizeof why).add(NeverHeardFrom).add("P").num(port+1);
        leave(why);
    }
    if(port==host) {
        if(status.atS && !started) hostGone=true;
        for(unsigned i=0;i<4;++i) if(here()>>i&1) { host=Byte(i); break; }
    }
}
void MeshRoom::take(unsigned port,const char* text,unsigned n,unsigned now) {
    static MeshState m;                       // off the game thread's stack
    if(!readMeshState(text,n,m) || (!m.desync && m.slot!=port)) return;
    One& o=one[port];
    if(m.leave) {
        if(m.unheard && players>=3 && !index && !countdown) aborted=true;
        o.seen=true;                          // it was there: nobody's connection failed here
        o.why=m.why;
        drop(port,now);
        return;
    }
    if(m.desync) { if(m.match==index && started) desynced=true; return; }
    o.cursor=m.cursor;
    o.seen=true; o.heard=now; o.small=m.small;
    net->bundle(o.at,m.bundles);
    // A player still in the last game, or already in the next one, says nothing about this one.
    o.status=m.match==index?m.status:Signals{};
    if(m.haveLock) {
        o.placedKind=Byte(m.lock.kind); o.placedCss=Byte(m.lock.css); o.placedCostume=Byte(m.lock.costume);
        o.placedGame=Byte(m.lock.game); o.placedReady=m.lock.ready;
        if(m.lock.ready && m.lock.game==index+1) { o.lock=m.lock; o.team=m.team; }
        else if(!configured) o.lock.ready=false;
    }
    if(m.steps.game) o.steps=m.steps;
    if(m.team_.game) o.team_=m.team_;
    if(port!=host || deciding()) return;
    if(m.haveSeed && !started) { seed=m.seed; seeded=true; }
    if(m.haveInit && m.initMatch==index && !haveInit) { for(unsigned i=0;i<32;++i) init[i]=m.init[i]; haveInit=true; }
    if(m.haveSetup && m.setup.game==index+1 && !configured && seeded && mine.ready) {
        const MeshSetup::One& me=m.setup.port[local];
        bool ok=me.present && me.f.kind==mine.kind && me.f.costume==mine.costume;
        for(unsigned i=0;ok && i<60;++i) ok=me.f.controls[i]==mine.controls[i];
        for(unsigned i=0;i<4;++i) if(m.setup.port[i].present && i!=local && !one[i].expected) ok=false;
        if(ok) { setup=m.setup; configured=true; matchSeeds(seed,index,seeds); }
    }
    if(status.atS && !haveStart && configured && o.status.atS && o.status.applied && o.status.hash[0]==status.hash[0] && o.status.hash[1]==status.hash[1]) {
        unsigned ports=0;
        for(unsigned i=0;i<4;++i) ports|=unsigned(setup.port[i].present)<<i;
        haveStart=readStart(text,n,*start,ports);
    }
}
void MeshRoom::step(unsigned now) {
    if(!net || net->state()!=Playing) return;
    for(unsigned budget=0;budget<2*Slots;++budget) {
        const Packet* q=net->receive();
        if(!q) break;
        const Byte* b=q->bytes; const unsigned n=q->size;
        int port=-1;
        for(unsigned i=0;i<4;++i) if(one[i].expected && one[i].at.same(q->source)) port=int(i);
        if(port>=0 && n) {
            One& o=one[port];
            if(b[0]=='G') { if(inputsActive && inputs.accept(unsigned(port),b,n,*net,now)) o.heard=now; }
            else if(n==9 && b[0]=='P') { Byte pong[9]; for(unsigned i=0;i<9;++i) pong[i]=b[i]; pong[0]='Q'; net->send(pong,9,o.at); }
            else if(n==9 && b[0]=='Q') {
                for(Probe& p:probes) {
                    bool equal=p.waiting>>port&1;
                    for(unsigned i=1;equal && i<9;++i) equal=p.bytes[i]==b[i];
                    if(!equal) continue;
                    p.waiting&=~(1u<<port);
                    const unsigned sample=now-p.when;
                    if(o.timing.pong(sample,now)) { o.rtt=o.timing.measured?unsigned(o.timing.controlMs):sample; o.measured=true; }
                    break;
                }
            } else if(!o.left && n>1 && (b[0]=='C' || b[0]=='F')) {
                const bool whole=b[0]=='C';
                const unsigned size=whole?n-1:o.parts->add(b,n);
                if(size) take(unsigned(port),whole?(const char*)b+1:o.parts->text,size,now);
            }
        }
        net->release();
    }
    for(unsigned i=0;i<4;++i) if(one[i].expected && !one[i].left && now-one[i].heard>=(one[i].seen?Silence:NeverHeard)) drop(i,now);
    if(inputsActive) {
        inputs.pump(*net,now);
        for(unsigned i=0;i<4;++i) if(inputs.peer[i].present && inputs.peer[i].left) drop(i,now);
    }
    // Pings first: the state message continues piece by piece when the send ring is full, a ping does not.
    if(now-pingAt>=200) {
        Probe& p=probes[cursor++%8];
        unsigned long long us=(unsigned long long)now*1000;
        p.bytes[0]='P';
        for(unsigned i=1;i<9;++i) { p.bytes[i]=Byte(us); us>>=8; }
        p.when=now; p.waiting=0;
        for(unsigned i=0;i<4;++i) if(one[i].expected && !one[i].left && net->send(p.bytes,9,one[i].at)) p.waiting|=1u<<i;
        pingAt=now;
    }
    // Nothing in it changes once the match runs: the copies that were lost go for a moment, then only a sign of life
    // (GameplaySession.cpp, STATE_REPEATS and STATE_KEEPALIVE). The inputs need the line.
    const unsigned every=started && now-startedAt>=300?500:50;
    if((sendPort>=0 && flush(now)) || (sendPort<0 && now-sent>=every && announce(now))) sent=now;
}
bool MeshRoom::flush(unsigned now) {
    const char* text=meshScratch(Capacity);
    if(!text) { sendPort=-1; return false; }
    for(;sendPort<4;++sendPort,sendPiece=0) {
        const One& o=one[sendPort];
        if(!o.expected || o.left) continue;
        const unsigned stride=o.small?541:1193;
        if(length<=stride+7) { if(!net->send(text,length,o.at)) return false; continue; }
        // The leading C is not part of the pieces.
        const unsigned count=(length-2)/stride+1;
        const unsigned id=pace.id;
        Byte part[1200]={'F',Byte(id),Byte(id>>8),Byte(id>>16),Byte(id>>24),0,Byte(count)};
        for(;sendPiece<count;++sendPiece) {
            const unsigned piece=pace.piece(sendPiece,count);
            part[5]=Byte(piece);
            unsigned n=length-1-piece*stride;
            if(n>stride) n=stride;
            for(unsigned i=0;i<n;++i) part[7+i]=Byte(text[1+piece*stride+i]);
            if(!pace.room(now) || !net->send(part,n+7,o.at)) return false;   // enough for now, or the ring is full: from this piece on next time
            pace.went();
        }
    }
    sendPort=-1; sendPiece=0;
    return true;
}
// The host: every port's held buttons, once everyone still here has said theirs. Without them in
// the message nobody applies the start state yet (GameplaySession.cpp, all_holds).
void MeshRoom::gatherHolds() {
    if(start->haveHolds) return;
    bool after=true;
    for(const One& o:one) if(o.expected && !o.left) {
        if(!o.status.atS || !o.status.holdKnown) return;
        after=after && o.status.holdAfter;
    }
    for(unsigned i=0;i<4;++i) start->holds[i]=!setup.port[i].present?0:i==local?status.hold:one[i].left?0:one[i].status.hold;
    start->holdsUntil=after?140:0;
    start->haveHolds=true;
}
bool MeshRoom::announce(unsigned now) {
    char* text=meshScratch(Capacity);
    if(!text) return false;
    text[0]='C';
    JsonOut o(text+1,Capacity-2);
    o.open('{').key("t").text("st").key("v").num(1).key("sp").num(1).key("slot").num(local).key("host").flag(deciding()).key("name").text(name).key("behind").flag(behind).key("gb").num(1);
    o.key("game").text("RSBE01").key("match").num(index);
    if(pointer.on && !inputsActive) o.key("sc").open('[').num(pointer.page).num(pointer.x).num(pointer.y).num(pointer.turns).close(']');
    if(team_.game) {
        const TeamSteps& s=team_;
        o.key("x").open('{').key("gs").open('{').key("g").num(s.game);
        if(s.asl) o.key("l").num(s.asl);
        if(s.aslHigh) o.key("lh").num(s.aslHigh);
        o.key("p").open('[');
        for(unsigned i=0;i<s.presses.count && i<64;++i) o.num(s.presses.press[i].step).num(s.presses.press[i].stage);
        o.close(']');
        if(s.fromHost) {
            o.key("h").open('[');
            for(const Actions& a:s.host.actions) { o.open('['); for(unsigned i=0;i<a.count && i<64;++i) o.num(a.stage[i]); o.close(']'); }
            o.close(']').key("n").open('[');
            for(Byte n:s.host.taken) o.num(n);
            o.close(']');
        }
        o.close('}').close('}');
    } else if(steps.game) {
        o.key("x").open('{').key("gs").open('{').key("g").num(steps.game);
        if(steps.asl) o.key("l").num(steps.asl);
        if(steps.aslHigh) o.key("lh").num(steps.aslHigh);
        o.key("a").open('[');
        for(unsigned i=0;i<steps.actions.count && i<64;++i) o.num(steps.actions.stage[i]);
        o.close(']').close('}').close('}');
    }
    o.key("at_s").flag(status.atS).key("applied").flag(status.applied).key("at_start").flag(status.atStart).key("go").flag(status.go);
    Byte hash[8];
    for(unsigned i=0;i<8;++i) hash[i]=Byte(status.hash[i/4]>>(24-8*(i%4)));
    o.key("setup"); quote(o,hash,8);
    if(status.atS) o.key("hold").num(status.hold).key("hold_after").flag(true);
    if(deciding() && seeded) o.key("seed").num(seed);
    if(deciding() && configured) {
        if(haveInit) { o.key("init_match").num(index).key("init"); quote(o,init,32); }
        unsigned count=0,ports=0;
        bool shortForm=true;
        for(unsigned i=0;i<4;++i) if(setup.port[i].present) { ++count; ports|=1u<<i; }
        for(unsigned i=0;i<4;++i) if(setup.port[i].present && (i>=count || setup.port[i].team!=NoTeam)) shortForm=false;
        o.key("match_setup").open('{').key("game").num(setup.game).key("stage").num(setup.stage).key("asl").num(setup.asl&255);
        if(setup.asl>>8) o.key("aslh").num(setup.asl>>8);
        o.key("players").open('[');
        for(unsigned i=0;i<4;++i) {
            const MeshSetup::One& p=setup.port[i];
            if(!p.present) continue;
            o.open('[').num(p.f.kind).num(p.f.costume);
            quote(o,p.f.controls,60);
            if(!shortForm) o.num(p.team).num(i);
            o.close(']');
        }
        o.close(']');
        if(setup.teams) { o.key("teams").flag(true); if(setup.colors) o.key("teamColors").flag(true); }
        o.close('}');
        if(status.atS && !countdown) {
            if(!haveStart) return false;
            gatherHolds();
            char frame[49];
            for(unsigned i=0;i<48;++i) frame[i]="0123456789abcdef"[start->frame[i/8]>>(28-4*(i%8))&15];
            frame[48]=0;
            o.key("ports").num(ports).key("sync").open('{').key("game_frame").text(frame).key("app").num(start->app).key("serial").num(start->serial).key("rng").open('[');
            for(unsigned v:start->rng) o.num(v);
            o.close(']');
            if(start->positions) { o.key("start_pos").open('['); for(unsigned v:start->points) o.num(v); o.close(']'); }
            o.close('}');
            if(start->haveHolds) {
                o.key("holds").open('[');
                for(unsigned v:start->holds) o.num(v);
                o.close(']');
                if(start->holdsUntil) o.key("holds_until").num(start->holdsUntil);
            }
            o.key("tasks").open('[');
            unsigned at=0;
            for(unsigned list=0;list<71;++list) {
                o.open('[');
                while(at<start->used) {
                    const unsigned n=Byte(start->names[at++]);
                    if(n==255) break;
                    char name[49];
                    if(n>48 || at+n>start->used) return false;
                    for(unsigned i=0;i<n;++i) name[i]=start->names[at++];
                    name[n]=0;
                    o.text(name);
                }
                o.close(']');
            }
            o.close(']');
        }
    }
    o.key("lock").open('{').key("ready").flag(mine.ready).key("css").num(mine.css).key("kind").num(mine.kind).key("costume").num(mine.costume)
        .key("stage").num(mine.stage).key("asl").num(mine.asl&255).key("aslh").num(mine.asl>>8).key("game").num(mine.game).key("team").num(team).key("pv");
    quote(o,mine.controls,60);
    o.close('}').close('}');
    if(!o.ok()) return false;
    length=o.n+1;
    if(!pace.due(meshScratch(Capacity),length,now)) return true;
    sendPort=0; sendPiece=0;
    return flush(now);
}
bool MeshRoom::configure(unsigned stage,unsigned asl,bool teams,bool colors,unsigned random,const Byte* split) {
    if(!deciding() || configured || !allLocked()) return false;
    Seat seats[4]={};
    for(unsigned i=0;i<4;++i) if(here()>>i&1) seats[i]={true,split?split[i]:i==local?team:one[i].team};
    const TeamSetup t=decideTeams(teams,seats);
    setupError=t.error;
    if(t.error) return false;
    Pick check=mine;
    check.stage=stage; check.asl=asl;
    if(!stage || stage>=65534 || !check.valid(index+1)) return false;
    MeshSetup s={};
    s.game=index+1; s.stage=stage; s.asl=asl; s.teams=t.teams; s.colors=t.teams && colors;
    for(unsigned i=0;i<4;++i) if(here()>>i&1) {
        const Pick& p=i==local?mine:one[i].lock;
        s.port[i].present=true; s.port[i].team=t.team[i];
        s.port[i].f.kind=p.kind; s.port[i].f.costume=p.costume;
        for(unsigned k=0;k<60;++k) s.port[i].f.controls[k]=p.controls[k];
    }
    if(!seeded) { seed=random; seeded=true; }
    setup=s; configured=true;
    matchSeeds(seed,index,seeds);
    sent-=50;
    return true;
}
bool MeshRoom::enter(unsigned hi,unsigned lo,unsigned hold) {
    if(!(hi|lo) || status.atS || !configured) return false;
    status.hash[0]=hi; status.hash[1]=lo; status.atS=true; status.applied=deciding();
    status.hold=hold&0x3f7f;
    sent-=50;
    return true;
}
void MeshRoom::applied(unsigned now) { status.applied=true; appliedAt=now; sent-=50; }
bool MeshRoom::countdownMay(unsigned now) {
    if(countdown) return true;
    if(mismatch || hostGone || !status.atS) return false;
    bool all=status.applied;
    for(const One& o:one) {
        if(!o.expected || o.left) continue;
        if(o.status.atS && (o.status.hash[0]|o.status.hash[1]) && (o.status.hash[0]!=status.hash[0] || o.status.hash[1]!=status.hash[1])) {
            mismatch=true;
            return false;
        }
        all=all && o.status.atS && o.status.applied;
    }
    if(!all || (!deciding() && now-appliedAt<slowest()/2)) return false;
    return countdown=true;
}
bool MeshRoom::connectInputs(unsigned now) {
    if(inputsActive || !configured || !countdown) return false;
    unsigned ports=0;
    Endpoint at[4];
    for(unsigned i=0;i<4;++i) { ports|=unsigned(setup.port[i].present)<<i; at[i]=one[i].at; }
    inputs.begin(ports,local,at,55+16*index,now);
    for(unsigned i=0;i<4;++i) if((ports>>i&1) && i!=local && one[i].left) inputs.leave(i,now);
    return inputsActive=!inputs.failed;
}
bool MeshRoom::startMay(unsigned now) {
    if(started) return true;
    if(!countdown || !inputsActive || hostGone || inputs.failed) return false;
    if(!status.atStart) { status.atStart=true; sent-=50; }
    if(!inputs.ready()) return false;
    if(!deciding()) { started=one[host].status.go; startedAt=now; return started; }
    for(const One& o:one) if(o.expected && !o.left && !o.status.atStart) return false;
    if(!status.go) { status.go=true; goAt=now+slowest()/2; sent-=50; }
    startedAt=now;
    return started=int(now-goAt)>=0;
}
// Only once the others have our last inputs, or long after (staging.cpp pendingEnd).
bool MeshRoom::nextGame(unsigned now) {
    if(!started || inputs.failed || index>=254) return false;
    ++index;
    resetGame();
    for(One& o:one) o.heard=now;
    sent=now-50;
    return true;
}
const InputDelay& MeshRoom::delay() const {
    const InputDelay* worst=nullptr;
    for(const One& o:one) if(o.expected && !o.left && o.timing.measured && (!worst || o.timing.controlMs>worst->controlMs)) worst=&o.timing;
    return worst?*worst:one[local].timing;
}
void MeshRoom::tellDesync(unsigned frame) {
    char text[64];
    Line line(text,sizeof text);
    line.add(R"(C{"t":"desync","v":1,"m":)").num(index).add(",\"f\":").num(frame).add("}");
    for(unsigned k=0;k<3;++k) for(const One& o:one) if(o.expected && !o.left) net->send(text,line.n,o.at);
}
void MeshRoom::leave(const char* why) {
    if(!net) return;
    char text[112];
    Line line(text,sizeof text);
    line.add(R"(C{"t":"leave","v":1,"slot":)").num(local);
    if(why) line.add(",\"why\":\"").add(why).add("\"");
    line.add("}");
    for(unsigned k=0;k<3;++k) for(const One& o:one) if(o.expected && !o.left) net->send(text,line.n,o.at);
}
}
