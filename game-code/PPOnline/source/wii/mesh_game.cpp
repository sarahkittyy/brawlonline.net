#include "wii/mesh_game.h"
#ifdef WII_ROOMS_BLOCK
#include "wii/rooms_api.h"
#endif
namespace wii {
MeshGame mesh;
#ifdef WII_ROOMS_BLOCK
namespace roomsCode { extern const Host* host; }   // rooms_module.cpp
#endif
// The replay's (replay.h); the host tests have none.
static void replayPads(unsigned f,const Link::Pad* four,unsigned gone) {
#ifdef WII_ROOMS_BLOCK
    roomsCode::host->replayFrame(f,four,gone);
#endif
}
static void replaySum(unsigned after,unsigned sum) {
#ifdef WII_ROOMS_BLOCK
    roomsCode::host->replaySum(after,sum);
#endif
}
unsigned MeshGame::ports() const {
    unsigned b=0;
    for(unsigned i=0;i<4;++i) b|=unsigned(s.setup.port[i].present)<<i;
    return b;
}
int MeshGame::begin(Transport& net,const GameTicket* t,unsigned hostPort,unsigned ms) {
    on=false; out=In;
    if(!t) return 0;
    unsigned bits=0,n=0;
    for(unsigned i=0;i<4;++i) if(t->player[i].present) { bits|=1u<<i; ++n; }
    if(bits==3) return 0;
    if(n<2 || t->localPort>3 || !(bits>>t->localPort&1)) return -1;
    s.start=&lobby->startData;
    if(!rbs) rbs=&meshRb;
    s.begin(net,*t,hostPort,ms);
    *port->quitLeft=*port->desynced=0;
    quitAt=-1; anyGone=false;
    on=true;
    face();
    return 1;
}
void MeshGame::face() {
    Lobby& l=*lobby;
    const unsigned here=s.here();
    const bool alone=!(here&(here-1)),running=s.started && !*port->finished;
    l.state=s.aborted || (alone && !(running && mayEnd()))?Left:s.configured?BothLocked:!s.allSeen()?Waiting:s.allLocked()?BothLocked:Present;
    l.index=s.index;
    l.match.host=s.deciding();
    l.inputsActive=s.inputsActive;
    l.local.ready=s.mine.ready;
    l.remote=Pick{};
    l.remote.ready=true;
    const MeshRoom::One* other=nullptr;
    for(const MeshRoom::One& o:s.one) if(o.expected && !o.left) {
        other=&o;
        if(!o.lock.ready || o.lock.game!=s.index+1) l.remote.ready=false;
    }
    l.agreed.seeded=s.seeded; l.agreed.seed=s.seed;
    l.agreed.configured=s.configured;
    l.agreed.setup.stage=s.setup.stage; l.agreed.setup.asl=s.setup.asl;
    for(unsigned i=0;i<3;++i) l.seeds[i]=s.seeds[i];
    // The stage's first block: the host's comes from its own loading, everyone else's from the host.
    if(s.deciding()) {
        if(s.configured && l.haveInit && !s.haveInit) { for(unsigned i=0;i<32;++i) s.init[i]=l.init[i]; s.haveInit=true; }
    } else {
        l.agreed.haveInit=s.haveInit;
        for(unsigned i=0;i<32;++i) l.agreed.init[i]=s.init[i];
    }
    l.barrier.local.atS=s.status.atS;
    l.barrier.countdown=s.countdown; l.barrier.started=s.started; l.barrier.mismatch=s.mismatch;
    // A set between two players: their stage steps.
    s.steps=l.steps;
    if(s.players==2 && other) l.peerSteps=other->steps;
}
RoomState MeshGame::step(unsigned ms) {
    if(out) return lobby->state=BothLocked;   // until the game has left its match
    if(!s.net || s.net->state()!=Playing) return lobby->state=Silent;
    s.over=*port->finished;
    s.step(ms);
    face();
    return lobby->state;
}
void MeshGame::leave() {
    if(on && !out) s.leave();
    on=false; out=In;
    lobby->state=Left;
}
// This player stops here, the others go on without it (GameplaySession.cpp, the local quit).
void MeshGame::finish(Out why) {
    s.leave();
    out=why;
    *port->finished=true;
    *(why==Quit?port->quitLeft:port->desynced)=1;
}
bool MeshGame::barrier(unsigned hi,unsigned lo) {
    const unsigned since=port->ms();
    if(s.deciding()) {
        if(!port->capture()) return false;
        s.haveStart=true;
    }
    if(!s.enter(hi,lo,port->held())) return false;
    for(;;) {
        const unsigned now=port->ms();
        if(step(now)!=BothLocked || s.hostGone) return false;
        if(!s.status.applied && s.haveStart) {
            if(!port->apply()) return false;
            s.applied(now);
        }
        if(s.countdownMay(now)) break;
        if(s.mismatch || now-since>BarrierMs) { face(); return false; }
        port->sleep();
    }
    // Resource pools belong to ports, including when someone sits out.
    // Reserve only above the highest active port. A P1/P3/P4 room
    // needs the same snapshot layout as a full four-player match.
    {
        const unsigned m=ports();
        const unsigned layout=(m&8)?4:(m&4)?3:2;
        rollback=port->rb && port->rb->load(layout);
    }
    // The inputs' handshake has the countdown to finish in.
    if(!s.connectInputs(port->ms())) return false;
    const unsigned match=ports();
    for(unsigned p=0;p<4;++p) {
        pads[0][p]=Link::Pad{};
        if(match>>p&1) port->hold(pads[0][p].data,p,0); else pads[0][p].data[0x38]=255;
    }
    port->countdown(pads[0]);
    face();
    return true;
}
bool MeshGame::go() {
    const unsigned since=port->ms();
    for(;;) {
        const unsigned now=port->ms();
        if(step(now)!=BothLocked || s.hostGone || s.inputs.failed || now-since>BarrierMs) return false;
        if(s.startMay(now)) break;
        port->sleep();
    }
    face();
    return true;
}
// The state before frame f is that after f-1: to everyone, and compared with everyone's (staging.cpp checkFrame).
bool MeshGame::compare(unsigned f) {
    unsigned* c=port->counts;
    if(!f) { c[0]=c[1]=c[2]=0; for(Sum& x:sums) x.frame=~0u; return true; }
    --f;
    const unsigned sum=port->checksum();
    sums[f%Link::Window]={f,sum};
    replaySum(f,sum);
    bool same=true;
    for(Mesh::Peer& o:s.inputs.peer) {
        if(!o.present || o.left) continue;
        Link& k=*o.link;
        k.healthFrame=f; k.healthSum=sum; k.healthPending=true;
        for(Link::Health& h:k.health) {
            if(!h.tag || h.frame>f) continue;
            h.tag=0;
            const Sum& mine=sums[h.frame%Link::Window];
            if(mine.frame!=h.frame) continue;
            ++c[0];
            if(mine.sum!=h.sum) { same=false; if(!c[1]++) c[2]=h.frame; }
        }
    }
    return same;
}
bool MeshGame::mayEnd() const { return port->setSeen() && !anyGone; }
int MeshGame::frame(unsigned f) {
    if(out) return 1;
    MeshRb& meshRb=*rbs;
    const unsigned since=port->ms(),match=ports(),some=match&(match-1);
    const bool many=some&(some-1);            // 3 or 4 fighters: one who leaves is taken out, the match goes on
    if(!f) {
        // A previous game's mismatch cannot decide this rematch.
        port->counts[0]=port->counts[1]=port->counts[2]=0;
        quitAt=-1; anyGone=false;
        if(rollback && !meshRb.open(*this,0)) rollback=false;
        meshRb.lead=lead=port->lead(s.delay(),tuner,rollback);
    }
    if(!rollback && !compare(f)) s.tellDesync(port->counts[2]);
    if(s.desynced || port->counts[1]) { if(port->counts[1]) s.tellDesync(port->counts[2]); meshRb.close(*this); finish(Desync); return 1; }
    // A quit of 3 or 4 players takes this one out only, once everyone has the frames that show it.
    if(many && (*port->quitPorts&~*port->quitStays)>>s.local&1) {
        if(quitAt<0) quitAt=int(f)-1;
        if(int(f)>=quitAt+int(QuitAfter) && !port->setSeen() && (!rollback || int(meshRb.confirmed)>quitAt+int(QuitAfter))) { meshRb.close(*this); finish(Quit); return 1; }
    } else if(quitAt>=0 && rollback) quitAt=-1;      // a rollback took the quit back
    if(rollback) {
        // top() can close the module while unwinding an unsuccessful
        // replay. Never use its freed history or consume a guessed input.
        if(!meshRb.on || !port->rb || !*port->rb->api) return -1;
        const int r=meshRb.frame(*this,f);
        if(r==0) { s.tellDesync(port->counts[2]); meshRb.close(*this); finish(Desync); return 1; }
        return r;
    }
    Mesh& in=s.inputs;
    Link::Pad now[4];
    unsigned gone=0;
    for(;;) {
        while(in.sent()<=f+lead && in.room(in.sent())) {
            Link::Pad p={};
            port->sample(p);
            if(!in.submit(in.sent(),p)) break;
        }
        const unsigned ms=port->ms();
        if(step(ms)!=BothLocked || in.failed) return -1;
        if(s.desynced) { finish(Desync); return 1; }
        if(in.consume(f,now,gone,ms)) break;
        if(in.failed || ms-since>StuckMs) return -1;
        port->sleep();
    }
    Link::Pad* shown=pads[f&1];
    for(unsigned p=0;p<4;++p) {
        shown[p]=now[p];
        if(!(match>>p&1)) { shown[p].data[0x38]=255; continue; }
        Link::sanitize(shown[p]);
        port->hold(shown[p].data,p,120+f);
        if(many) { const bool g=gone>>p&1; port->gone[p]=g; anyGone=anyGone || g; }
    }
    replayPads(f,shown,gone);
    return port->play(shown)?1:-1;
}
bool MeshGame::neutral() {
    Mesh& in=s.inputs;
    if(out || in.remaining()<2) return true;
    return in.room(in.sent()) && in.submit(in.sent(),Link::Pad{});
}
bool MeshGame::next(unsigned ms) {
    if(out || !s.nextGame(ms)) return false;
    lobby->haveInit=lobby->haveStart=lobby->agreed.haveInit=false;
    lobby->local=Pick{}; lobby->local.css=lobby->local.kind=255; lobby->local.stage=65535;
    anyGone=false;
    face();
    return true;
}
}
// ---- rollback with three fighters: rb_match.inc's rules for N players
namespace wii {
MeshRb meshRb;
namespace {
#ifdef WII_HOST_TEST
inline unsigned tb() { return hostTicks(); }
inline unsigned woken() { return hostTicks()/1013513*1013513; }
inline unsigned refreshes() { return hostTicks()/1013513; }
#else
inline unsigned tb() { unsigned t; asm volatile("mftb %0":"=r"(t)::"memory"); return t; }
inline unsigned woken() { return *(volatile unsigned*)0x805b5094; }      // the last refresh's start (fn_80023AE4)
inline unsigned refreshes() { return *(volatile unsigned*)0x805a084c; }   // VIGetRetraceCount's
#endif
enum : unsigned { Field=1013513 };            // time base ticks of one refresh
inline void average(unsigned& a,unsigned v) { if(v>Field) v=Field; a=a?a+(int(v-a)>>3):v; }
const rb::Api& A(const MeshGame& g) { return **g.port->rb->api; }
void markRender() { meshRb.rendered=tb(); }   // rb_replay.cpp: only when a new frame starts to draw
// Everyone's pads for frame x as this machine plays it now. False: a guess that cannot be made yet.
bool build(MeshGame& g,MeshRb& d,unsigned x,Link::Pad* out,unsigned char& gb) {
    const unsigned match=g.ports(); Mesh& in=g.s.inputs; gb=0;
    const Link* own=nullptr;
    for(const Mesh::Peer& o:in.peer) if(o.present && !o.left) { own=o.link; break; }
    if(!own || own->own[x%Link::Window].tag!=x+1) return false;
    for(unsigned p=0;p<4;++p) {
        out[p]=Link::Pad{};
        if(!(match>>p&1)) { out[p].data[0x38]=255; continue; }
        if(p==g.s.local) out[p]=own->own[x%Link::Window].pad;
        else if(x<d.confirmed) { out[p]=d.real[x%MeshRb::Kept][p]; gb|=d.realGone[x%MeshRb::Kept]&(1u<<p); }
        else {
            const unsigned char* guess=d.guess[p].predict(int(x));       // always: the guesses go frame by frame
            const Mesh::Peer& o=in.peer[p];
            if(!o.left && x<o.link->received) out[p]=o.link->other[x%Link::Window].pad;
            else if(guess) for(unsigned i=0;i<64;++i) out[p].data[i]=guess[i];
            else return false;
        }
        if(gb>>p&1) continue;
        Link::sanitize(out[p]);
        g.port->hold(out[p].data,p,120+x);
    }
    return true;
}
// The snapshot before frame x, unless the last one is so near that a wrong guess can go back to that (rb_match.inc
// rollbackPlay). False: there is none to be had.
bool keep(MeshGame& g,MeshRb& d,unsigned x,bool always=false) {
    const rb::Api& a=A(g);
    const unsigned last=always?~0u:a.base(x);
    if(d.early==x+1 || (last!=~0u && x-last<MeshRb::Gap)) return true;
    if(!a.begin(x)) return false;
    g.port->rb->rolledBack(d.plugin[x%MeshRb::Kept],false); average(d.snap,a.stats->beginTicks);
    return true;
}
bool play(MeshGame& g,MeshRb& d,unsigned x,bool again) {
    const rb::Api& a=A(g);
    if(again && x>=d.confirmed && !keep(g,d,x)) return false;
    *a.rerun=again;
    d.sim=x; d.passing=true;
    a.soundsBegin(x);
    if(again && (x+1<d.cur || a.lessLag())) a.hideScene(true);
    const unsigned match=g.ports(),some=match&(match-1);
    if(some&(some-1)) for(unsigned p=0;p<4;++p) if(match>>p&1) g.port->gone[p]=d.gone[x%MeshRb::Kept]>>p&1;
    d.begun=d.rendered=tb();
    return g.port->play(d.pads[x%MeshRb::Kept]);
}
bool again(MeshGame& g,MeshRb& d,unsigned x) {
    unsigned char gb;
    if(!build(g,d,x,d.pads[x%MeshRb::Kept],gb)) return false;
    d.gone[x%MeshRb::Kept]=gb;
    ++g.port->rb->match->replayed;
    return play(g,d,x,true);
}
// Confirmed frames' checksums to everyone, and everyone's compared with ours (staging.cpp checkFrame, per peer).
bool checks(MeshGame& g,MeshRb& d) {
    unsigned* c=g.port->counts; bool same=true;
    const unsigned done=d.confirmed&~(d.checked-1);
    if(g.port->rb->audit) for(;d.audited<=done && d.audited<=d.sim && d.sums[d.audited%64].frame==d.audited;++d.audited) g.port->rb->audit(d.audited,d.sums[d.audited%64].sum);
    if(done && d.sim>=done && d.sums[done%64].frame==done) replaySum(done-1,d.sums[done%64].sum);
    for(Mesh::Peer& o:g.s.inputs.peer) {
        if(!o.present || o.left) continue;
        Link& k=*o.link;
        if(done && d.sim>=done && d.sums[done%64].frame==done && !k.healthPending && k.healthFrame!=done-1) { k.healthFrame=done-1; k.healthSum=d.sums[done%64].sum; k.healthPending=true; }
        for(Link::Health& h:k.health) {
            if(!h.tag || h.frame+1>done || h.frame+1>d.sim) continue;
            h.tag=0;
            const MeshRb::Sum& mine=d.sums[(h.frame+1)%64];
            if(mine.frame!=h.frame+1) continue;
            ++c[0];
            if(mine.sum==h.sum) continue;
            same=false;
            if(c[1]++) continue;
            c[2]=h.frame;
            rb::Match& m=*g.port->rb->match;
            m.firstDesync=h.frame; m.mine=mine.sum; m.theirs=h.sum;
            if(const rb::Fields* ours=A(g).states().at(mine.frame)) m.desynced=*ours;
        }
    }
    return same;
}
// How far ahead: rb_match.inc rollbackLimit, the same costs and the same reserve for a fighter that changes.
void depth(MeshGame& g,MeshRb& d) {
    const rb::Api& a=A(g); rb::Match& m=*g.port->rb->match;
    const int field=int(Field),cost=int(d.cpu?d.cpu:Field/3),snap=int(d.snap?d.snap:cost/4),again=int(d.again?d.again:cost);
    const int spare=field-cost-snap; unsigned l=0;
    if(spare>0) { const int n=(spare+2*field-int(d.back)-snap)/(again+snap/int(MeshRb::Gap)+1); l=n<1?1:n>int(MeshRb::Ahead)?unsigned(MeshRb::Ahead):unsigned(n); }
    const bool packed=a.stats->packed!=0;
    unsigned need=a.stats->most+150,plain=500; bool changer=false,changing=false;
    rb::Fields now;
    for(unsigned i=0;i<4;++i) if(g.s.setup.port[i].present && g.s.setup.port[i].f.kind-13u<3) {
        if(!changer) a.checksum(&now);
        changer=true;
        const unsigned act=now.port[i][5];
        if(act>0x110 || act==0x103) changing=true;
    }
    if(packed) {
        // Four fighters: the ring must hold one more frame as big as the biggest so far, and half again. Nothing is
        // guessed while Zelda or Sheik changes (4 MB of files: no ring holds that).
        need=a.stats->most+a.stats->most/2+4;
        if(need<64) need=64;
        // A single four-player frame can consume over half of the ring.
        // Keep the uncompressed tail until that frame is resolved.
        if(l>1) l=1;
        if(changing) l=0;
    } else {
        if(changing) plain=1650;
        if(need<plain || (changer && !changing)) need=plain;
        if(need+350>a.stats->images) need=a.stats->images>350?a.stats->images-350:0;
    }
    if(g.ports()&8) {
        if(l>1) l=1;
        if(changing || a.room()<480) l=0;
    }
    if(m.force) l=m.force-1>unsigned(MeshRb::Ahead)?unsigned(MeshRb::Ahead):m.force-1;       // tests
    if(g.port->rb->held->pending || a.room()<need) l=0;
    m.cpu=d.cpu; m.again=d.again; m.snapshot=d.snap; m.restore=d.back;
    m.checks=g.port->counts[0];
    d.limit=m.limit=l;
}
}
bool MeshRb::open(MeshGame& g,unsigned players) {
    const RbPort* r=g.port->rb;
    on=false;
    if(!r || !*r->api) return false;
    const rb::Api& a=**r->api;
    a.waitForLoads();
    *a.atRender=markRender;
    if(!a.start()) { r->match->reason=a.stats->error; return false; }
    if(!tested) { const unsigned bad=a.selfTest(); if(bad) { r->match->reason=400+bad; a.stop(); return false; } tested=true; }
    struct History {
        unsigned char plugin[Kept][64];
        Prediction guesses[4];
        Sum checksums[64];
        Link::Pad pads[Kept][4], real[Kept][4];
    };
    static_assert(sizeof(History)+sizeof(rb::States)<=rb::Api::MeshStoreBytes, "mesh history exceeds match storage");
    History& h=*static_cast<History*>(a.store());
    plugin=h.plugin; guess=h.guesses; pads=h.pads; real=h.real;
    for(Prediction& p:h.guesses) p.reset();
    sums=h.checksums;
    for(Sum& s:h.checksums) s.frame=~0u;
    cur=sim=confirmed=audited=entered=early=woke=lag=0; cause=late=false; before=r->match->rollbacks+r->match->waits; passing=false; cpu=again=snap=back=0; newAt=tb();
    r->match->on=1; r->match->reason=0;
    checked=r->audit?1:8; // as rb_match.inc: a quarter of a millisecond each
    (void)players;
    return on=true;
}
void MeshRb::close(MeshGame& g) {
    if(!on) return;
    on=false; passing=false;
    const rb::Api& a=A(g);
    *a.rerun=false;
    *a.atRender=nullptr;
    a.hideScene(false);
    a.stop();
    g.port->rb->unload();
    g.port->rb->match->on=0;
}
// rb_match.inc rollbackTake: every input that came for a frame before the next new one. `wrong`: the first of the frames
// before `played` that was played with others. False: the match can't go on.
static bool take(MeshGame& g,MeshRb& d,unsigned played,unsigned ms,unsigned& wrong) {
    const rb::Api& a=A(g); Mesh& in=g.s.inputs;
    Link::Pad raw[4]; unsigned gb;
    wrong=~0u;
    while(d.confirmed<d.cur && in.consume(d.confirmed,raw,gb,ms)) {
        const unsigned c=d.confirmed;
        for(unsigned p=0;p<4;++p) if(p!=g.s.local && g.s.setup.port[p].present) {
            if(d.guess[p].confirm(int(c),raw[p].data)==-2) return false;
            d.real[c%MeshRb::Kept][p]=raw[p];
        }
        d.realGone[c%MeshRb::Kept]=(unsigned char)gb;
        ++d.confirmed;
        Link::Pad now[4]; unsigned char ng;
        if(!build(g,d,c,now,ng)) return false;
        if(c<played && wrong==~0u) {
            bool same=ng==d.gone[c%MeshRb::Kept];
            for(unsigned p=0;same && p<4;++p) same=a.same(d.pads[c%MeshRb::Kept][p].data,now[p].data,p); // rb_match.inc
            if(!same) wrong=c;
        }
        replayPads(c,now,ng);
    }
    return true;
}
// rollbackCorrect: back to the last snapshot before the frame `wrong`.
static bool back(MeshGame& g,MeshRb& d,unsigned wrong) {
    const rb::Api& a=A(g);
    const unsigned from=a.base(wrong);
    if(from==~0u || !a.restore(from)) return false;
    g.port->rb->rolledBack(d.plugin[from%MeshRb::Kept],true); d.early=0;
    if(g.port->rb->held->pending && g.port->rb->held->sim>=from) g.port->rb->held->pending=false;
    average(d.back,a.stats->restoreTicks);
    a.confirm(wrong);
    d.sim=from;
    return true;
}
bool MeshRb::top(MeshGame& g,unsigned game) {
    if(!on) return false;
    const rb::Api& a=A(g);
    if(passing) {
        const unsigned t=tb();
        a.waitForLoads(); a.soundsEnd(); a.hideScene(false);
        passing=false;
        if(*a.rerun) average(again,t-begun);
        else {
            // Not the wait for the screen in the middle of the pass (as rb_match.inc rollbackTop). Counted as work it
            // made a frame look as long as a refresh, and depth() then guessed nothing for the rest of the match.
            const unsigned woke=woken(); unsigned wait=0;
            if(int(woke-rendered)>0 && int(t-woke)>0) wait=woke-rendered;
            if(a.lessLag()) wait=t-rendered;   // rb_match.inc
            average(cpu,t-begun-wait);
        }
        *a.rerun=false;
        ++sim;
        if(game!=119+sim) {
            g.port->rb->match->failFrame=game;
#if defined(WII_LOCAL) && !defined(WII_HOST_TEST)
            ((void(*)(const char*,...))0x801d8600)("[BO-MeshRb] counter %u expected %u cur %u confirmed %u\n",game,119+sim,cur,confirmed);
#endif
            close(g); return false;
        }
        if(!(sim&(checked-1))) sums[sim%64]={sim,a.checksum(a.states().at(sim))};
        rb::Match& m=*g.port->rb->match; const rb::Stats& st=*a.stats;
        m.frames=cur;
        m.packed=st.packed; m.rawCap=st.rawCap; m.ringPages=st.packed?st.images:0; m.checkpoints=st.checkpoints; m.records=st.records;
        m.lastBytes=st.lastBytes; m.mostBytes=st.mostBytes; m.packTicks=st.packTicks; m.peakRaw=st.peakImages; m.beginTicks=st.beginTicks;
        m.traps=st.traps; m.pages=st.most;
    }
    if(sim>=cur) return false;
    // What came during a correction counts from here on (rb_match.inc rollbackTop).
    const unsigned ms=g.port->ms();
    g.step(ms);               // rb_match.inc rollbackTop
    unsigned wrong;
    bool ok=take(g,*this,sim,ms,wrong);
    if(ok && wrong!=~0u) { ++g.port->rb->match->rollbacks; ok=::wii::back(g,*this,wrong); }
    if(!ok || !::wii::again(g,*this,sim)) { close(g); return false; }
    return true;
}
// The delay from here on, and how many of the last player's inputs are missing as frame f is played (delay_tuner.h).
void MeshRb::began(MeshGame& g,unsigned f) {
    entered=f+1; lead=g.tuner.now;
    const unsigned all=g.port->rb->match->rollbacks+g.port->rb->match->waits,at=woken(),behind=refreshes()-f;   // rb_match.inc latePicture
    cause|=all!=before; before=all; late=false;
    if(at==woke) return;
    late=cause && int(behind-lag)>0;
    woke=at; lag=behind; cause=false;
}
static int behind(const MeshGame& g,unsigned f) {
    int most=-99;
    for(const Mesh::Peer& o:g.s.inputs.peer) if(o.present && !o.left) { const int n=int(f)-int(o.link->received)+1; if(n>most) most=n; }
    return most;
}
int MeshRb::frame(MeshGame& g,unsigned f) {
    const rb::Api& a=A(g); rb::Match& m=*g.port->rb->match; Mesh& in=g.s.inputs;
    const unsigned since=g.port->ms();
    cur=f;
    if(entered!=f+1) began(g,f);
    if(!f) sums[0]={0,a.checksum(nullptr)};
#if defined(WII_LOCAL) && !defined(WII_HOST_TEST)
    if(!(f%60)) ((void(*)(const char*,...))0x801d8600)("[BO-MeshRb] tick %u confirmed %u rollbacks %u spared %u traps %u room %u\n",f,confirmed,m.rollbacks,a.stats->spared,a.stats->traps,a.room());
#endif
    for(;;) {
        while(in.sent()<=f+lead && in.room(in.sent())) {
            Link::Pad p={};
            g.port->sample(p);
            if(!in.submit(in.sent(),p)) break;
        }
        const unsigned ms=g.port->ms(),t=tb();
        if(g.step(ms)!=BothLocked || in.failed) return -1;
        if(g.s.desynced) return 0;
        // Every input that came for a frame already played.
        unsigned wrong;
        Link::Pad raw[4]; unsigned gb;
        if(!take(g,*this,f,ms,wrong)) return -1;
        m.confirmed=confirmed;
        for(Mesh::Peer& o:in.peer) if(o.present && !o.left) {
            // They run a frame ahead of a console that would need more than one of delay (delay_tuner.h).
            const int told=int(f)-int(o.link->received)+1+int(in.sent())-1-int(f)+(g.tuner.shift?DelayTuner::Shift:0);
            o.link->advantage=(signed char)(told>100?100:told<-100?-100:told);
        }
        if(wrong!=~0u) {
            if(!::wii::back(g,*this,wrong)) return -1;
            const unsigned depth=f-wrong;
            ++m.rollbacks; ++m.depth[depth&7]; if(depth>m.deepest) m.deepest=depth;
            return ::wii::again(g,*this,sim)?2:-1;
        }
        { const unsigned last=a.base(confirmed); if(last!=~0u && last) a.confirm(last-1); }
        if(!checks(g,*this)) { m.desyncs++; return 0; }
        depth(g,*this);
        if(g.port->rb->held->pending && confirmed==f && g.port->rb->held->sim<f) { g.port->rb->deliver(); return 1; }
        // Everyone's input for f is here: it is played as it is, no snapshot (rb_match.inc `known`).
        bool known=false;
        if(confirmed==f && in.consume(f,raw,gb,ms)) {
            for(unsigned p=0;p<4;++p) if(p!=g.s.local && g.s.setup.port[p].present) {
                if(guess[p].confirm(int(f),raw[p].data)==-2) return -1;
                real[f%MeshRb::Kept][p]=raw[p];
            }
            realGone[f%MeshRb::Kept]=(unsigned char)gb;
            ++confirmed; known=true;
            a.confirm(f);                // nothing to go back to: no page is kept in this frame
        }
        if(!known) {
            const unsigned woke=woken(),into=(t-woke)%Field,need=(a.lessLag()?cpu:cpu/2)+(early==f+1?0:snap)+Field/8;
            const bool late=into+need>=Field || t-newAt>=Field;
            // The snapshot for a guess while there is nothing else to do.
            if(!late && f>=120 && early!=f+1 && f-confirmed<limit && keep(g,*this,f,true)) { early=f+1; continue; }
            // No speculative copies while the scene is still initializing:
            // these frames wait for everyone's input.
            // The input lead and normal prediction window stay unchanged.
            if(f<120 || f-confirmed>=limit || !late) {
                if(ms-since>MeshGame::StuckMs) return -1;
#if defined(WII_LOCAL) && !defined(WII_HOST_TEST)
                { static unsigned said; // tests: what a frame that waits long waits for
                  if(ms-since>=1000 && ms-said>=1000) { said=ms;
                    ((void(*)(const char*,...))0x801d8600)("[BO-MeshRb] f %u confirmed %u limit %u room %u sent %u\n",f,confirmed,limit,a.room(),in.sent());
                    for(unsigned p=0;p<4;++p) if(in.peer[p].present) { const Link& k=*in.peer[p].link;
                      ((void(*)(const char*,...))0x801d8600)("[BO-MeshRb]  P%u left %d next %u received %u acked %u submitted %u\n",p+1,in.peer[p].left,k.next,k.received,k.acked,k.submitted); } } }
#endif
                if(f-confirmed>=limit && late) ++m.waits;
                // Packing can dirty another tracked page each pass. Always
                // yield to the UDP worker when waiting for a confirmation.
                // A confirmed snapshot can discard its raw pages for free.
                g.port->sleep(); continue;
            }
        }
        unsigned char ng;
        if(!build(g,*this,f,pads[f%MeshRb::Kept],ng)) { g.port->sleep(); continue; }
        gone[f%MeshRb::Kept]=ng;
        if(known) replayPads(f,pads[f%MeshRb::Kept],ng);
        // No snapshot to be had (the images ran out, rb.h begin): no guess either, the frame waits for its inputs.
        // Only a correction that needed the lost one can fail now; right guesses free the images again.
        if(!known && !keep(g,*this,f)) {
            if(ms-since>MeshGame::StuckMs) return -1;
            g.port->sleep(); continue;
        }
        if(!known) ++m.guessed;
        // Four fighters' snapshots hold one guessed frame (depth above).
        g.tuner.cost(Field,cpu,again,snap,back,g.ports()&8 || a.stats->packed?1:Ahead);
        g.tuner.step(f,late,behind(g,f));
        m.delay=g.tuner.now; m.shift=g.tuner.shift; m.fits=g.tuner.fits; m.wants=unsigned(g.tuner.wanted()); m.ups=g.tuner.ups; m.downs=g.tuner.downs; m.lates=g.tuner.lates; g.s.behind=g.tuner.slow;
        cur=f+1; newAt=t;
        return play(g,*this,f,false)?1:-1;
    }
}
}
