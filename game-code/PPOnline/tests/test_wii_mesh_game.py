"""The match of 3 and 4 players as the plugin drives it (source/wii/mesh_game.cpp over mesh_room.cpp, mesh.cpp, link.cpp and the real
Transport::step): every simulated console is a fiber, so the blocking waits (start state, start barrier, every frame) really wait on each
other. A toy game takes the pads, the gone flags and the quits; its state must be the same everywhere, on every frame."""
import ctypes as c,sys
from pathlib import Path
sys.path.insert(0,str(Path(__file__).parent/"host")); from build import dll
L=dll("mesh_game",r'''
#include "wii/mesh_game.h"
using namespace wii;
extern "C" { typedef void* (__stdcall *ToFiber)(void*); typedef void* (__stdcall *Create)(__SIZE_TYPE__,void (__stdcall *)(void*),void*); typedef void (__stdcall *Switch)(void*); }
static ToFiber toFiber; static Create create; static Switch go; static void *root,*fibers[4];
static MeshGame g[4]; static Lobby lobby[4]; static Transport t[4]; static char scratch[4][16386]; static int turn; static unsigned now_;
namespace wii { char* meshScratch(unsigned n) { return n<=sizeof scratch[0]?scratch[turn]:nullptr; } char* roomScratch(unsigned) { return nullptr; }
const Match* ticketResult() { return nullptr; } TicketState pollTicket(unsigned) { return Off; } }
static unsigned long long s64_; static unsigned rnd(unsigned n) { s64_=s64_*6364136223846793005ull+1442695040888963407ull; return unsigned(s64_>>33)%n; }
struct Fly { unsigned at,to,from,size; unsigned char b[1473]; bool used; }; static Fly fly[1500]; static unsigned rtt_,jitter_,loss_,overflow; static bool dark[4]; static int cutA=-1,cutB=-1;   // nobody takes packets there any more
struct Net { unsigned me;
    int write(Endpoint e,const unsigned char* b,unsigned n) { const unsigned to=e.ip-100; if(to>3 || to==me || e.port!=5000+to) return -1; if(dark[to] || (int(me)==cutA && int(to)==cutB) || (int(me)==cutB && int(to)==cutA) || rnd(100)<loss_) return int(n);
        for(Fly& f:fly) if(!f.used) { f.used=true; f.at=now_+rtt_/2+(jitter_?rnd(jitter_):0); f.to=to; f.from=me; f.size=n; for(unsigned i=0;i<n;++i) f.b[i]=b[i]; return int(n); } ++overflow; return int(n); }
    int read(Endpoint& e,unsigned char* b,unsigned cap) { Fly* o=nullptr; for(Fly& f:fly) if(f.used && f.to==me && int(now_-f.at)>=0 && (!o || int(f.at-o->at)<0)) o=&f;
        if(!o) return 0; o->used=false; e={100+o->from,(unsigned short)(5000+o->from)}; for(unsigned i=0;i<o->size && i<cap;++i) b[i]=o->b[i]; return int(o->size); }
    bool bindPort(unsigned short) { return true; } void closePort() {} unsigned clock() { return now_*60750u; } };
// ---- one console
enum End : int { Going=0,Played,QuitOut,DesyncOut,LostIt,Killed,NoStart };
struct Console { bool finished; unsigned counts[3]; unsigned char gone[4],quitLeft,desynced,quitPorts,quitStays; unsigned state; int set; unsigned char out; unsigned alive; End end; unsigned games,frames,trace[4][900],pads[4][900],waited; int goneAt[4]; bool ok; const char* why; };
static Console k[4];
static struct Plan { unsigned ports,host,games,length; int quitter,killer,leaver,desyncer; unsigned when,teams; int late,teller; } plan;
static Console& me() { return k[turn]; }
static unsigned ms() { return now_+unsigned(turn)*777; }
static void sleep_() { const int p=turn; go(root); turn=p; }
static bool capture() { StartData& s=lobby[turn].startData; s.flags=15; s.haveHolds=false; s.holdsUntil=0; s.positions=false; for(unsigned& h:s.holds) h=0; s.frame[1]=1; s.frame[5]=9; s.app=77; s.serial=turn*1000+5; unsigned at=0; s.count=0;
    for(unsigned l=0;l<71;++l) { for(unsigned n=0;n<(l%3==0?9u:2u);++n) { s.names[at++]=20; for(unsigned i=0;i<20;++i) s.names[at++]=char('a'+(l+n+i)%26); ++s.count; } s.names[at++]=char(255); } s.used=at; return true; }
static unsigned serial[4];
static bool apply() { const StartData& s=lobby[turn].startData; serial[turn]=s.serial; return s.flags==15; }
static unsigned held() { return 0x100u<<turn|(turn==2?0x1000u:0); }
// Three frames in four only the trigger's light press moves, which this game reads as nothing (seen): a late one is no
// mistake (rb_same.h). fSame says so to the rollback as the module does, and every state below has to stay equal.
static Link::Pad last[4];
static unsigned char seen(const unsigned char* d,unsigned i) { return i==0x34 && d[i]<45?0:d[i]; }
static void sample(Link::Pad& p) {
    p=last[turn];
    if(!rnd(4)) for(unsigned i=0;i<48;++i) p.data[i]=(unsigned char)rnd(97);
    p.data[0x34]=(unsigned char)(rnd(20)?rnd(45):45+rnd(99)); last[turn]=p; p.data[0x38]=0; p.data[63]=turn==2?1:0; p.data[40]=me().frames>=plan.when && turn==plan.quitter?0xAA:0; }
static void hold(unsigned char* pad,unsigned port,unsigned frame) { const StartData& s=lobby[turn].startData; const unsigned type=s.holds[port]>>12&3; if(type && pad[63]!=type) { pad[60]=pad[61]=pad[62]=0; pad[63]=(unsigned char)type; } if(frame<120 || frame<s.holdsUntil) pad[2]|=(unsigned char)(s.holds[port]>>8&15); }
static unsigned char countdown_[4];
static void countdown(Link::Pad* four) { countdown_[turn]=1; for(unsigned p=0;p<4;++p) { const bool in=plan.ports>>p&1; if(!in && four[p].data[0x38]!=255) { me().why="absent port"; me().ok=false; } if(in && !lobby[turn].startData.holds[p] && g[turn].s.here()>>p&1) { me().why="no held buttons"; me().ok=false; } } }
static void mix(unsigned& h,unsigned v) { h=(h^v)*16777619u; }
static bool play(Link::Pad* four) {                                   // the game's frame
    Console& c=me(); const unsigned match=g[turn].ports();
    for(unsigned p=0;p<4;++p) {
        if(!(match>>p&1)) { if(four[p].data[0x38]!=255) { c.why="absent port plays"; c.ok=false; } continue; }
        for(unsigned i=0;i<64;++i) mix(c.state,seen(four[p].data,i));
        if(c.gone[p]) { if(c.goneAt[p]<0) c.goneAt[p]=int(c.frames); c.alive&=~(1u<<p); }
        if(four[p].data[40]==0xAA && !c.quitPorts && (c.alive>>p&1)) { c.quitPorts|=1u<<p; c.alive&=~(1u<<p); if(!(c.alive&(c.alive-1))) c.quitStays|=1u<<p; }
    }
    { unsigned h=1; for(unsigned p=0;p<4;++p) for(unsigned i=0;i<64;++i) mix(h,four[p].data[i]); if(c.games<4 && c.frames<900) c.pads[c.games][c.frames]=h; }
    mix(c.state,c.alive); if(turn==plan.desyncer && c.frames==plan.when) c.state^=1;
    if(c.games<4 && c.frames<900) c.trace[c.games][c.frames]=c.state;
    const unsigned f=c.frames++;
    if(c.set<0 && (f>=plan.length || !(c.alive&(c.alive-1)))) c.set=int(f);
    return true;
}
static unsigned checksum() { return me().state; }
static unsigned lead(const InputDelay& d,DelayTuner& t,bool) { t.begin(d.asked(),0,true); return t.now; }
static bool setSeen() { return me().set>=0; }
static MatchPort ports[4];
struct Toy { unsigned state,alive,frames; int set; unsigned char gone[4],quitPorts,quitStays; };
static Toy saved[4][64]; static unsigned savedFrame[4][64]; static rb::Stats rstats[4]; static volatile bool rerun[4]; static void (*render[4])(); alignas(32) static unsigned char tables[4][rb::Api::MeshStoreBytes];
static rb::Match rmatch[4]; static RbPort::Held heldR[4]; static MeshRb rbs[4]; static bool useRb; static unsigned slow; static unsigned rbFrames[4],restores[4];
static Toy toyNow() { Console& c=me(); Toy x={c.state,c.alive,c.frames,c.set,{c.gone[0],c.gone[1],c.gone[2],c.gone[3]},c.quitPorts,c.quitStays}; return x; }
struct Held8 { unsigned at[8],n; void drop() { for(unsigned i=1;i<n;++i) at[i-1]=at[i]; --n; } }; static Held8 kept[4];     // oldest first, as rb_mem.cpp has them
static bool fBegin(unsigned f) { auto& k=kept[turn]; if(k.n && k.at[k.n-1]>=f) __builtin_trap(); if(k.n==rb::Span) k.drop(); k.at[k.n++]=f; saved[turn][f%64]=toyNow(); savedFrame[turn][f%64]=f; return true; }
static bool fRestore(unsigned f) { auto& k=kept[turn]; unsigned i=0; while(i<k.n && k.at[i]!=f) ++i; if(i==k.n || savedFrame[turn][f%64]!=f) return false; k.n=i; const Toy& x=saved[turn][f%64]; Console& c=me(); c.state=x.state; c.alive=x.alive; c.frames=x.frames; c.set=x.set; for(int i=0;i<4;++i) c.gone[i]=x.gone[i]; c.quitPorts=x.quitPorts; c.quitStays=x.quitStays; ++restores[turn]; rstats[turn].restoreTicks=100; return true; }
static bool fTrue() { return true; } static bool fStart() { kept[turn].n=0; return true; } static bool fFalse() { return false; } static void fNone() {} static bool fHas(unsigned) { return true; } static void fConfirm(unsigned f) { auto& k=kept[turn]; while(k.n && k.at[0]<=f) k.drop(); }
static unsigned fBase(unsigned f) { unsigned b=~0u; for(unsigned i=0;i<kept[turn].n;++i) if(kept[turn].at[i]<=f) b=kept[turn].at[i]; return b; }
 static bool fSame(const unsigned char* a,const unsigned char* b,unsigned) { bool differs=false; for(unsigned i=0;i<64;++i) { if(seen(a,i)!=seen(b,i)) return false; differs|=a[i]!=b[i]; } rstats[turn].spared+=differs; return true; }
 static unsigned fRoom() { return plan.ports==15?512:100000; }
static unsigned fIdle(unsigned) {
    // Any return of nonzero would previously starve the network worker.
    // This deliberately busy worker must never be called by a blocking wait.
    __builtin_trap();
}
static void* fStore() { return tables[turn]; } static void fSounds(unsigned) {} static void fHide(bool) {} static unsigned fLoads() { return 0; }
static unsigned fSum(rb::Fields* out) { if(out) *out=rb::Fields{}; return me().state; } static void fReport(const rb::Match&,bool) {} static unsigned fZero() { return 0; } static bool fPlayers(unsigned) { return true; }
static rb::Api fake[4]; static const rb::Api* fakeApi[4];
static bool rbLoad(unsigned n) { return useRb && n<=4; } static void rbUnload() {} static unsigned rbBack(unsigned char*,bool) { return 0; } static void rbDeliver() {}
static RbPort rbport[4];
static unsigned auditNext[4], auditTotal[4];
static void audit(unsigned f,unsigned sum) {
    if(f!=auditNext[turn]++) __builtin_trap();
    ++auditTotal[turn];
}
namespace wii { unsigned hostTicks() { return unsigned(ms()*60750ull); } }
// A frame played again takes its time, and the match reads what comes meanwhile (menu.cpp tick, once a pass).
static void replayed(MeshGame& m) { if(slow) { for(unsigned j=0;j<slow;++j) sleep_(); m.step(ms()); } }
static void refresh(unsigned n) { const int p=turn; for(unsigned i=0;i<n;++i) { g[p].step(ms()); for(unsigned j=0;j<16;++j) sleep_(); } }
static bool kill(unsigned at) { return turn==plan.killer && me().games==0 && me().frames>=at; }
static End run() {
    const int p=turn; MeshGame& m=g[p]; Lobby& l=lobby[p]; Console& c=me();
    for(;c.games<plan.games;) {
        bool locked=false; const unsigned since=now_;
        while(!(l.agreed.configured && (l.match.host || l.agreed.haveInit))) {
            if(now_-since>60000) { c.why="no setup"; return NoStart; }
            refresh(1);
            if(l.state==Left || l.state==Silent) return LostIt;
            if(p==plan.leaver && c.games==plan.when && l.state==Present && rnd(4)==0) { m.leave(); return Killed; }
            if(l.state==Waiting) continue;
            if(!locked && rnd(30)==0) { Pick q={}; q.ready=true; q.game=l.index+1; q.css=3; q.kind=p+1; q.costume=p; q.stage=65535; locked=m.s.select(q,(unsigned char)(p&1)); if(!locked) { c.why="lock refused"; return NoStart; } }
            if(l.match.host && l.state==BothLocked && !l.agreed.configured) m.s.configure(1+c.games,0,plan.teams!=0,false,now_);
        }
        // The loading: the host's first block comes from here.
        if(l.match.host) { for(unsigned i=0;i<32;++i) l.init[i]=(unsigned char)(i%13); l.haveInit=true; }
        refresh(2+rnd(120)); if(l.state!=BothLocked) return LostIt;
        if(useRb && c.games) c.counts[1]=1; // stale mismatch from a prior match
        auditNext[p]=0; c.finished=false; c.state=l.seeds[0]^l.agreed.setup.stage; c.set=-1; c.alive=m.ports(); c.frames=0; c.quitPorts=c.quitStays=0; for(unsigned i=0;i<4;++i) { c.gone[i]=0; c.goneAt[i]=-1; } countdown_[p]=0;
        if(!m.barrier(0x1000+c.games,0x77)) { c.why="barrier"; return NoStart; }
        if(!countdown_[p] || !l.barrier.countdown) { c.why="no countdown"; return NoStart; }
        mix(c.state,l.startData.serial); for(unsigned h:l.startData.holds) mix(c.state,h); mix(c.state,l.startData.holdsUntil);
        refresh(60+rnd(6)); if(l.state!=BothLocked) return LostIt;
        if(!m.go()) { c.why="start barrier"; return NoStart; }
        c.alive=m.ports();
        for(unsigned f=0;;++f) {
            if(kill(plan.when)) { if(m.rollback && c.games<4) for(unsigned x=m.rbs->confirmed;x<900;++x) c.trace[c.games][x]=0; return Killed; }
            if(p==plan.late && c.set>=0 && int(f)==c.set+5) { m.leave(); return Killed; }        // the game set is seen, its last frames are not played
            if(p==plan.teller && f==plan.when) m.s.tellDesync(f);
            if(m.rollback && m.rbs->on && m.rbs->top(m,119+m.rbs->played())) { --f; replayed(m); continue; }      // the loop top: a frame played again
            if(c.set>=0 && int(f)>=c.set+19 && (!m.rollback || !m.rbs->on || m.rbs->confirmed>unsigned(c.set+19))) {     // boLoopTick: matchEnded, reportEnd (with rollback: held until the game set's frames are final)
                if(c.games<4) for(unsigned x=c.set+20;x<900;++x) c.trace[c.games][x]=0;      // later frames may still be guesses
                break;
            }
            const unsigned at=now_; const int got=m.frame(f); const bool ok=got>0;
            if(got==2) { --f; replayed(m); continue; }
            if(m.rollback) ++rbFrames[p];
            if(now_-at>c.waited) c.waited=now_-at;
            if(c.finished) { m.step(ms()); if(m.rollback && c.games<4) for(unsigned x=m.rbs->confirmed;x<900;++x) c.trace[c.games][x]=0; return m.out==MeshGame::Quit?QuitOut:DesyncOut; }
            if(!ok) { if(c.set>=0 && m.mayEnd()) break; return LostIt; }
            refresh(1);
            if(l.state!=BothLocked) { if(c.set>=0 && m.mayEnd()) break; return LostIt; }
        }
        c.finished=true; ++c.games;
        for(unsigned n=32,tries=0;n && tries<400;++tries) { if(m.neutral()) --n; refresh(1); }
        refresh(200);
        if(c.games<plan.games && !m.next(ms())) { c.why="next game"; return l.state==Left?LostIt:NoStart; }
    }
    return Played;
}
static void __stdcall body(void* a) { turn=int((__SIZE_TYPE__)a); for(;;) { const End e=run(); turn=int((__SIZE_TYPE__)a); me().end=e; dark[turn]=e==Killed; if(e!=Killed) g[turn].leave(); for(;;) sleep_(); } }
static char text[400];
EXPORT const char* say() { Line l(text,sizeof text); for(unsigned p=0;p<4;++p) if(plan.ports>>p&1) l.add(" | P").num(p+1).add(" end ").num(k[p].end).add(" games ").num(k[p].games).add(" frames ").num(k[p].frames).add(" waited ").num(k[p].waited).add(" equal ").num(k[p].counts[0]).add("/").num(k[p].counts[1]).add(" ").add(k[p].why); return text; }
EXPORT void setup(void* a,void* b,void* d) { toFiber=(ToFiber)a; create=(Create)b; go=(Switch)d; }
EXPORT int ending(unsigned p) { return k[p].end; }
EXPORT int goneFrom(unsigned p,unsigned who) { return k[p].goneAt[who]; }
EXPORT unsigned frames(unsigned p) { return k[p].frames; }
EXPORT unsigned compared(unsigned p) { return k[p].counts[0]; }
EXPORT unsigned dropped() { return overflow; }
EXPORT void more(int late,int teller,int a,int b) { plan.late=late; plan.teller=teller; cutA=a; cutB=b; }
static int keepLate=-1,keepTeller=-1;
EXPORT int size() { return sizeof(MeshGame); }
EXPORT void rollback(int on,unsigned again) { useRb=on!=0; slow=again; }
EXPORT unsigned audited(unsigned p) { return auditTotal[p]; }
EXPORT unsigned rolled(unsigned p) { return rmatch[p].rollbacks; }
EXPORT unsigned rbPlayed(unsigned p) { return rbFrames[p]; }
EXPORT unsigned spared(unsigned p) { return rstats[p].spared; }
EXPORT unsigned deepest(unsigned p) { return rmatch[p].deepest; }
EXPORT unsigned traceAt(unsigned p,unsigned n,unsigned f) { return k[p].trace[n][f]; }
EXPORT unsigned padsAt(unsigned p,unsigned n,unsigned f) { return k[p].pads[n][f]; }
EXPORT unsigned confirmedOf(unsigned p) { return rbs[p].confirmed; }
EXPORT int setOf(unsigned p) { return k[p].set; }
EXPORT unsigned guessed(unsigned p) { return rmatch[p].guessed; }
EXPORT unsigned limitOf(unsigned p) { return rmatch[p].limit; }
EXPORT unsigned waitsOf(unsigned p) { return rmatch[p].waits; }
// 0, or below 0 for a fault.
EXPORT int session(unsigned seed,unsigned mask,unsigned host,unsigned games,unsigned length,unsigned rtt,unsigned jitter,unsigned loss,int quitter,int killer,int leaver,int desyncer,unsigned when,unsigned teams) {
    if(!root) root=toFiber(nullptr);
    s64_=seed*2654435761ull+3; now_=rnd(0xffffffff); rtt_=rtt; jitter_=jitter; loss_=loss; overflow=0; { const int l=plan.late,w=plan.teller; plan={mask,host,games,length,quitter,killer,leaver,desyncer,when,teams,l,w}; }
    for(Fly& f:fly) f.used=false;
    GameTicket q={}; for(unsigned p=0;p<4;++p) if(mask>>p&1) { ++q.count; q.player[p].present=true; q.player[p].address={100+p,(unsigned short)(5000+p)}; }
    for(unsigned p=0;p<4;++p) { k[p]=Console{}; k[p].why=""; k[p].ok=true; g[p].on=false; dark[p]=false; }
    for(unsigned p=0;p<4;++p) if(mask>>p&1) {
        turn=int(p); Console& c=k[p]; t[p]=Transport{}; t[p].phase=Playing; q.localPort=(unsigned char)p; Endpoint to[3]; unsigned n=0; for(unsigned o=0;o<4;++o) if(o!=p && (mask>>o&1)) to[n++]=q.player[o].address;
        t[p].peer=to[0]; t[p].otherCount=n-1; for(unsigned o=1;o<n;++o) t[p].others[o-1]=to[o];
        fake[p]=rb::Api{rb::Api::Version,&rstats[p],&rerun[p],&render[p],fStart,fNone,fBegin,fHas,fConfirm,fRestore,fRoom,fStore,fSounds,fNone,fHide,fLoads,fSum,fReport,fZero,nullptr,fPlayers,fIdle,p&1?fTrue:fFalse,nullptr,fBase,fSame}; kept[p].n=0;   // every other console has the less-lag codes
        rstats[p]=rb::Stats{}; rstats[p].images=100000; fakeApi[p]=&fake[p]; rmatch[p]=rb::Match{}; rstats[p].packed=0; rmatch[p].force=mask==15?2:8; heldR[p]=RbPort::Held{}; auditTotal[p]=rbFrames[p]=restores[p]=0;
        rbport[p]=RbPort{&fakeApi[p],rbLoad,rbUnload,rbBack,play,&heldR[p],rbDeliver,&rmatch[p],audit};
        ports[p]={ms,sleep_,capture,apply,held,sample,hold,countdown,play,checksum,lead,setSeen,&c.finished,c.counts,c.gone,&c.quitLeft,&c.desynced,&c.quitPorts,&c.quitStays,&rbport[p]};
        { static const MeshGame zero{}; g[p]=zero; } g[p].rbs=&rbs[p];
        lobby[p]=Lobby{}; lobby[p].net=&t[p]; lobby[p].local.css=lobby[p].local.kind=255; g[p].lobby=&lobby[p]; g[p].port=&ports[p];
        if(g[p].begin(t[p],&q,host,ms())!=1) return -1;
        fibers[p]=create(1<<20,body,(void*)(__SIZE_TYPE__)p);
    }
    unsigned ms_=0; for(;ms_<600000;++ms_) {
        ++now_; bool all=true;
        for(unsigned p=0;p<4;++p) if(mask>>p&1) { if(k[p].end!=Killed || t[p].tx.front()) { Net net={p}; t[p].step(net); } if(k[p].end==Going) { all=false; turn=int(p); go(fibers[p]); } else if(k[p].end!=Killed) { turn=int(p); while(t[p].rx.front()) t[p].rx.pop(); } }
        if(all) break;
    }
    if(ms_==600000) return -2;
    for(unsigned p=0;p<4;++p) if((mask>>p&1) && !k[p].ok) return -3;
    // The same games on every console, as far as each played them.
    for(unsigned a=0;a<4;++a) for(unsigned b=a+1;b<4;++b) if((mask>>a&1) && (mask>>b&1)) for(unsigned n=0;n<4;++n) for(unsigned f=0;f<900;++f) { const unsigned x=k[a].trace[n][f],y=k[b].trace[n][f]; if(x && y && x!=y && !(desyncer>=0 && f>=when)) { why_at: text[0]=0; return -100-int(n*1000+f); } }
    return 0;
}
static Transport* unusedTransport;
''',["source/wii/"+f+".cpp" for f in("mesh_game","mesh_room","mesh","lobby","inputs","link","udp","response","setup","json","set_steps","game_ticket","rules","prediction")],defs=("WII_PLAYER","WII_SHARED_LINK_TEST"))
K=c.WinDLL("kernel32"); L.setup(*[c.cast(getattr(K,n),c.c_void_p) for n in("ConvertThreadToFiber","CreateFiber","SwitchToFiber")])
L.say.restype=c.c_char_p
Played,QuitOut,DesyncOut,LostIt,Killed=1,2,3,4,5
seed=0; total=0
def go(mask,host,games=1,length=400,rtt=40,jitter=4,loss=0,quitter=-1,killer=-1,leaver=-1,desyncer=-1,when=0,teams=0,late=-1,teller=-1,cut=(-1,-1)):
    global seed,total
    L.more(late,teller,*cut)
    seed+=1; a=dict(seed=seed,mask=bin(mask),host=host,rtt=rtt,loss=loss,quitter=quitter,killer=killer,leaver=leaver,desyncer=desyncer,when=when,late=late,teller=teller,cut=cut)
    v=L.session(seed,mask,host,games,length,rtt,jitter,loss,quitter,killer,leaver,desyncer,when,teams)
    if v<=-100: g,f=divmod(-v-100,1000); print('    DIFF game',g,'frame',f,{p:[hex(L.traceAt(p,g,x)) for x in range(f-2,f+2)] for p in range(4) if mask>>p&1},'pads',{p:[hex(L.padsAt(p,g,x)) for x in range(f-2,f+1)] for p in range(4) if mask>>p&1},'confirmed',[L.confirmedOf(p) for p in range(4)],'set',[L.setOf(p) for p in range(4)])
    ends={p:L.ending(p) for p in range(4) if mask>>p&1}
    assert v==0,(v,a,ends,L.say()); assert not L.dropped(),a
    total+=max(L.frames(p) for p in ends); return ends,a
n=0
for mask,host in ((7,0),(15,0),(15,2),(0b1101,2),(0b1011,3),(0b0101,0),(0b1010,3)):
    for rtt,jitter,loss in ((16,2,0),(60,8,1),(150,20,3)):
        ends,a=go(mask,host,2,rtt=rtt,jitter=jitter,loss=loss,teams=n&1 if bin(mask).count("1")==4 else 0); n+=1
        assert set(ends.values())=={Played},(a,ends,L.say()); m=bin(mask).count("1")
        assert all(L.compared(p)>=(m-1)*250 for p in ends),(a,L.say())
print("PASS",n,"sessions of 2 games, 2 to 4 consoles, gaps, up to 150 ms and 3 % loss: the same state on every frame, checksums to and from everyone equal")
n=0
for mask in (7,15,0b1101):
    for q in [p for p in range(4) if mask>>p&1]:
        ends,a=go(mask,[p for p in range(4) if mask>>p&1][n%2],quitter=q,when=150,rtt=(30,90)[n&1],loss=n%3); n+=1
        assert ends.pop(q)==QuitOut and set(ends.values())=={Played},(a,ends,L.say())
print("PASS",n,"quits (also the host's): the one who quits is out alone, the others play to the end alike")
n=0; froze=0
for mask in (7,15,0b1101):
    for q in [p for p in range(4) if mask>>p&1]:
        ends,a=go(mask,min(p for p in range(4) if mask>>p&1),killer=q,when=200,rtt=(30,90)[n&1],loss=n%2); n+=1
        assert ends.pop(q)==Killed and set(ends.values())=={Played},(a,ends,L.say())
        assert len({L.goneFrom(p,q) for p in ends})==1 and L.goneFrom(min(ends),q)>0,(a,[L.goneFrom(p,q) for p in ends])
print("PASS",n,"consoles that went dark in a match: gone from the same frame everywhere, the others play on")
for mask,q in ((0b101,2),(0b1010,1)):
    ends,a=go(mask,min(p for p in range(4) if mask>>p&1),killer=q,when=200); assert ends.pop(q)==Killed and set(ends.values())=={LostIt},(a,ends,L.say())
print("PASS of two players on ports 1+3 and 2+4 the one left is told that the match is lost")
n=0
for mask in (7,15):
    for q in range(bin(mask).count("1")):
        ends,a=go(mask,0,2,leaver=q,when=n%2); n+=1
        assert ends.pop(q)==Killed and set(ends.values())=={Played},(a,ends,L.say())
print("PASS",n,"players who leave between games: the others' next game is set up without them, by a new host when it was the host")
for d in range(3):
    ends,a=go(7,0,desyncer=d,when=120); assert set(ends.values())=={DesyncOut},(a,ends,L.say())
print("PASS a console whose game differs ends the match for everyone at once, as a desync")
n=0
for mask in (0b101,7,15):
    for q in [p for p in range(4) if mask>>p&1]:
        ends,a=go(mask,min(p for p in range(4) if mask>>p&1),late=q,rtt=(30,90)[n&1]); n+=1
        assert ends.pop(q)==Killed and set(ends.values())=={Played},(a,ends,L.say())
print("PASS",n,"players gone between the game set and its last frame: the others have their result")
ends,a=go(7,0,killer=1,when=200,late=2); assert ends=={0:LostIt,1:Killed,2:Killed},(a,ends,L.say())
print("PASS alone after one fighter had left before: no result of its own, as on the PC")
for q in range(3):
    ends,a=go(7,0,teller=q,when=100); ends.pop(q); assert set(ends.values())=={DesyncOut},(a,ends,L.say())
print("PASS a desync only another machine found ends the match here too")
n=0
for mask,cut in ((7,(0,1)),(7,(1,2)),(15,(1,3)),(15,(0,2))):
    ends,a=go(mask,0,cut=cut); n+=1
    assert set(ends.values())=={LostIt},(a,ends,L.say())
print("PASS",n,"sessions where two could not reach each other: nobody plays (not two against nobody)")
n=0; rolls=0; deep=0; spared=0
for i,(mask,host) in enumerate(((15,0),(15,2),(7,0),(7,2),(0b1101,2),(0b1011,3),(0b0101,0),(0b1010,3))):
    L.rollback(1,(0,4)[i&1])        # every other one: a frame played again takes 4 ms, and inputs come in the middle of a correction
    for rtt,jitter,loss in ((16,2,0),(60,8,1),(150,20,3)):
        ends,a=go(mask,host,2,rtt=rtt,jitter=jitter,loss=loss); n+=1
        assert set(ends.values())=={Played},(a,ends,L.say())
        if mask==15:
            assert all(L.deepest(p)<=1 for p in ends)
            if rtt>=60: assert sum(L.rolled(p) for p in ends)>0, "four-player corrections never exercised"
        assert all(L.audited(p)>=490 for p in ends),[L.audited(p) for p in ends]
        assert all(L.rbPlayed(p)>=500 for p in ends),[L.rbPlayed(p) for p in ends]
        print('   ',bin(mask),rtt,loss,'guessed',[L.guessed(p) for p in ends],'rollbacks',[L.rolled(p) for p in ends],'deepest',[L.deepest(p) for p in ends],'limit',[L.limitOf(p) for p in ends],'waits',[L.waitsOf(p) for p in ends],flush=True)
        spared+=sum(L.spared(p) for p in ends); rolls+=sum(L.rolled(p) for p in ends); deep=max([deep]+[L.deepest(p) for p in ends])
assert rolls>0,"no rollback happened"
assert spared>rolls,("wrong guesses that change nothing were corrected",spared,rolls)
print("PASS",n,"sessions of 2 to 4 consoles WITH ROLLBACK: the same final state on every frame,",rolls,"rollbacks, deepest",deep,"and",spared,"wrong guesses left as they were")
n=0
for mask in (7,0b1101,15):
    for q in [p for p in range(4) if mask>>p&1]:
        ends,a=go(mask,min(p for p in range(4) if mask>>p&1),killer=q,when=200,rtt=(30,90)[n&1],loss=n%2); n+=1
        assert ends.pop(q)==Killed and set(ends.values())=={Played},(a,ends,L.say())
        assert len({L.goneFrom(p,q) for p in ends})==1,(a,[L.goneFrom(p,q) for p in ends])
    for q in [p for p in range(4) if mask>>p&1]:
        ends,a=go(mask,min(p for p in range(4) if mask>>p&1),quitter=q,when=150,rtt=60); n+=1
        assert ends.pop(q)==QuitOut and set(ends.values())=={Played},(a,ends,L.say())
for d in range(3):
    ends,a=go(7,0,desyncer=d,when=120); assert set(ends.values())=={DesyncOut},(a,ends,L.say())
print("PASS with rollback:",n,"sessions with a leaver or a quit, gone from the same frame; 3 desyncs found")
L.rollback(0,0)
print("frames played:",total,"state of the session",L.size(),"bytes (with 8-byte pointers)")
