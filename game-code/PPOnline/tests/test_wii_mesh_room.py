"""Whole sessions of 2 to 4 simulated machines (source/wii/mesh_room.cpp over mesh.cpp): meeting, lock-ins, the host's setup with teams,
the start barriers, inputs, next games, leavers, a host who leaves, and a machine whose match differs. Then hostile messages."""
import ctypes as c,json,random,sys
from pathlib import Path
sys.path.insert(0,str(Path(__file__).parent/"host")); from build import dll
L=dll("mesh_room",r'''
#include "wii/mesh_room.h"
#include "wii/json.h"
using namespace wii;
static MeshRoom r[4]; static StartData states[4]; static Transport t[4]; static char scratch[4][16386]; static int turn;
namespace wii { char* meshScratch(unsigned n) { return n<=sizeof scratch[0]?scratch[turn]:nullptr; }
const Match* ticketResult() { return nullptr; } TicketState pollTicket(unsigned) { return Off; } }
static unsigned long long s64_; static unsigned rnd(unsigned n) { s64_=s64_*6364136223846793005ull+1442695040888963407ull; return unsigned(s64_>>33)%n; }
struct Fly { unsigned at,to; Packet p; bool used; }; static Fly fly[900]; static const char* why=""; static int info;
EXPORT const char* reason() { return why; }
EXPORT int detail() { return info; }
static void fakeStart(StartData& s,unsigned seed) {
    s=StartData{}; s.frame[1]=1; s.frame[5]=9+seed; s.app=seed*3; s.serial=seed*7; for(unsigned& v:s.rng) v=seed*11+1;
    unsigned at=0;
    for(unsigned l=0;l<71;++l) { for(unsigned k=0;k<(l%9==0?12u:1u);++k) { s.names[at++]=14; for(unsigned i=0;i<14;++i) s.names[at++]=char('a'+(l+k+i)%26); ++s.count; } s.names[at++]=char(255); }
    s.used=at; s.flags=15;
}
// The network worker's part of the pings (udp.h, timed), and a console whose game's thread stands still now and then, as while it loads.
static unsigned rtt_,loss_,stall_; EXPORT void stalls(unsigned ms) { stall_=ms; }
// A host from before PV_SHOWN_RED: its setup has everyone's controls without it. And without a tag's rumble, as every PC's.
static bool oldHost_; EXPORT void oldHost(int on) { oldHost_=on!=0; }
static void fling(unsigned p,unsigned to,const Packet& q,unsigned now) { if(rnd(100)>=loss_) for(Fly& f:fly) if(!f.used) { f.used=true; f.at=now+rtt_/2+rnd(rtt_/5+1); f.to=to; f.p=q; f.p.source={100+p,(unsigned short)(5000+p)}; break; } }
struct Worker { unsigned p,now; unsigned clock() { return now*60750u; }
    int write(Endpoint e,const unsigned char* b,unsigned n) { Packet q; q.size=n; for(unsigned i=0;i<n;++i) q.bytes[i]=b[i]; fling(p,e.ip-100,q,now); return int(n); } };
static void sendAll(unsigned p,unsigned now,unsigned rtt,unsigned loss) {
    rtt_=rtt; loss_=loss;
    while(Packet* q=t[p].tx.front()) {
        if(q->size==9 && q->bytes[0]=='P') Transport::put4(q->bytes+5,now*60750u);
        const unsigned to=q->source.ip-100;
        if(to>3) { why="sent nowhere"; info=-1; }
        else fling(p,to,*q,now);
        q->source={0,0}; t[p].tx.pop();
    }
}
// 0: played alike to the end; 1: a difference found before the start; 2: the host left at the start; below 0: wrong.
EXPORT int session(unsigned seed,unsigned ports,unsigned host,unsigned games,int leaver,unsigned leaveGame,unsigned leaveWhen,unsigned rtt,unsigned loss,int teams,int wrong) {
    s64_=seed*2654435761ull+9; why=""; info=0; unsigned now=rnd(0xffffffff); bool off[4]={}; unsigned n=0; for(unsigned p=0;p<4;++p) n+=ports>>p&1;
    for(Fly& f:fly) f.used=false;
    GameTicket k={}; k.count=Byte(n);
    for(unsigned p=0;p<4;++p) if(ports>>p&1) { k.player[p].present=true; k.player[p].address={100+p,(unsigned short)(5000+p)}; }
    for(unsigned p=0;p<4;++p) if(ports>>p&1) { t[p]=Transport{}; t[p].phase=Playing; k.localPort=Byte(p);
        // As Transport::handoff after the punch: anyone else's datagrams are dropped.
        Endpoint to[3]; unsigned c=0; for(unsigned q=0;q<4;++q) if(q!=p && (ports>>q&1)) to[c++]=k.player[q].address;
        t[p].peer=to[0]; t[p].otherCount=c-1; for(unsigned q=1;q<c;++q) t[p].others[q-1]=to[q];
        r[p].start=&states[p]; r[p].begin(t[p],k,host,now); }
    unsigned next[4]={},ahead[4]={},game[4]={},hash[4]={},done[4]={},results[4][8]={},ms=0; bool at[4]={},locked[4]={},ended[4]={}; const unsigned length=150;
    for(;ms<150000;++ms) {
        ++now; bool all=true;
        for(unsigned p=0;p<4;++p) {
            if(!(ports>>p&1) || off[p]) continue;
            turn=int(p); MeshRoom& m=r[p];
            if(stall_ && !m.status.atS && (now+p*300)%1000<stall_) { all=false; continue; }
            if(int(p)==leaver && game[p]==leaveGame && (leaveWhen==0?m.allSeen() && now%97==0:leaveWhen==1?m.configured:leaveWhen==2?m.status.atS:leaveWhen==4?m.status.atS && [&]{ for(unsigned q=0;q<4;++q) if(q!=p && (ports>>q&1) && r[q].status.atS && !r[q].started) return true; return false; }():next[p]>=70)) {
                while(t[p].tx.front()) t[p].tx.pop();
                if(rnd(3)) m.leave();                                  // else only silence tells the others
                sendAll(p,now,rtt,0); off[p]=true; continue;
            }
            m.step(now);
            if(game[p]<games) all=false;
            if(game[p]<games && !m.configured) {
                if(!locked[p] && m.allSeen() && rnd(200)==0) {
                    Pick q={}; q.ready=true; q.game=m.index+1; q.css=3; q.kind=p+1; q.costume=p; q.stage=65535; for(unsigned i=0;i<60;++i) q.controls[i]=Byte(p*7+i+m.index);
                    locked[p]=m.select(q,teams?Byte(p&1):Byte(p%3)); if(!locked[p]) { why="lock refused"; return -1; }
                }
                if(m.deciding() && m.allLocked()) { m.configure(1+(seed+m.index)%9,0,teams!=0,teams==2,seed*77); if(oldHost_) for(auto& o:m.setup.port) { o.f.controls[0]&=253; o.f.controls[1]=0; } }
            }
            if(m.configured && game[p]<games && !m.started) {
                if(m.mismatch) { why="mismatch"; return 1; }
                if(m.hostGone) { why="host gone"; return 2; }
                if(m.deciding() && !at[p]) { at[p]=true; for(unsigned i=0;i<32;++i) m.init[i]=Byte(i%16); m.haveInit=true; fakeStart(*m.start,seed+m.index); m.haveStart=true; }
                if(!m.status.atS) { if(m.deciding() || m.haveInit) m.enter(0x1234+m.index,wrong>=0 && unsigned(wrong)==p?77:99,0x100u<<p|(p==2?0x1000u:0)); }
                else if(!m.status.applied && m.haveStart) {
                    static StartData want; fakeStart(want,seed+m.index);
                    bool ok=m.start->count==want.count && m.start->used==want.used && m.start->frame[5]==want.frame[5] && m.start->serial==want.serial;
                    for(unsigned i=0;i<want.used && ok;++i) ok=m.start->names[i]==want.names[i];
                    if(!ok) { why="start state"; return -2; }
                    m.applied(now);
                }
                if(m.countdownMay(now)) { if(!m.inputsActive && !m.connectInputs(now)) { why="inputs"; return -3; } m.startMay(now); }
            }
            if(m.started && game[p]<games) {
                Mesh& i=m.inputs; if(i.failed) { why="inputs failed"; return -4; }
                while(ahead[p]<length && ahead[p]<next[p]+3 && i.room(ahead[p])) { Link::Pad pad={}; for(unsigned j=0;j<50;++j) pad.data[j]=Byte(ahead[p]*3+p*5+j+m.index); if(!i.submit(ahead[p],pad)) { why="submit"; return -5; } ++ahead[p]; }
                Link::Pad pads[4]; unsigned gone;
                while(next[p]<length && i.consume(next[p],pads,gone,now)) { for(unsigned q=0;q<4;++q) for(Byte b:pads[q].data) hash[p]=(hash[p]^b)*16777619u; hash[p]=(hash[p]^gone)*16777619u; ++next[p]; }
                if(next[p]==length) {
                    if(!ended[p]) {
                        ended[p]=true; done[p]=now;
                        unsigned h=hash[p]; h=(h^m.setup.stage)*16777619u; h=(h^unsigned(m.setup.teams))*16777619u; h=(h^m.seeds[0])*16777619u; h=(h^m.seeds[2])*16777619u;
                        for(unsigned v:m.start->holds) h=(h^v)*16777619u; h=(h^m.start->holdsUntil)*16777619u;
                        if(leaver<0) for(unsigned q=0;q<4;++q) if(m.start->holds[q]!=(ports>>q&1?0x100u<<q|(q==2?0x1000u:0):0) || m.start->holdsUntil!=140) { why="held buttons"; info=int(m.start->holds[q]); return -11; }
                        for(const auto& o:m.setup.port) h=(h^(unsigned(o.present)|unsigned(o.team)<<1|o.f.kind<<9|unsigned(o.f.controls[59])<<17))*16777619u;
                        results[p][game[p]]=h;
                    }
                    bool heard=true; for(const auto& o:i.peer) if(o.present && !o.left && o.link->acked<length) heard=false;
                    if(heard || now-done[p]>3000) {                     // a match's end screen lasts longer than this
                        ++game[p]; next[p]=ahead[p]=hash[p]=0; at[p]=locked[p]=ended[p]=false;
                        if(game[p]<games && !m.nextGame(now)) { why="next game"; return -6; }
                    }
                }
            }
            sendAll(p,now,rtt,loss); if(info==-1) return -7;
        }
        for(Fly& f:fly) if(f.used && int(now-f.at)>=0) { f.used=false; Worker io={f.to,now}; if(!off[f.to] && t[f.to].timed(io,f.p)) if(Packet* q=t[f.to].rx.reserve()) { *q=f.p; t[f.to].rx.publish(); } }
        if(all) break;
    }
    int first=-1; info=int(ms);
    // What the input delay is picked from is the line's round trip, however late the games get to their packets.
    for(unsigned p=0;p<4;++p) if((ports>>p&1) && !off[p]) for(const auto& o:r[p].one) if(o.expected && !o.left && (o.rtt+1<rtt/2*2 || o.rtt>rtt/2*2+2*(rtt/5)+2)) { why="round trip"; info=int(o.rtt); return -12; }
    for(unsigned p=0;p<4;++p) if((ports>>p&1) && !off[p]) {
        if(game[p]!=games) {
            static char text[900]; Line l(text,sizeof text);          // what every machine knows of the others
            for(unsigned q=0;q<4;++q) if(ports>>q&1) {
                const MeshRoom& m=r[q]; l.add(" | P").num(q).add(off[q]?" gone":"").add(" game ").num(game[q]).add(" frame ").num(next[q]).add(" host ").num(m.host).add(" mine ").num(m.mine.ready).add(" setup ").num(m.configured).add(" atS ").num(m.status.atS).add(" applied ").num(m.status.applied).add(" state ").num(m.haveStart).add(" down ").num(m.countdown).add(" go ").num(m.started).add(":");
                for(unsigned z=0;z<4;++z) if(m.one[z].expected) l.add(" p").num(z).add(m.one[z].left?" left":"").add(m.one[z].seen?" seen":" UNSEEN").add(m.one[z].measured?"":" NOPING").add(m.one[z].lock.ready?" lock":"").add(m.one[z].status.atS?" atS":"");
            }
            why=text; info=int(p); return -8; }
        if(first<0) first=int(p);
        for(unsigned g=0;g<games;++g) if(results[p][g]!=results[first][g]) { why="games differ"; info=int(g); return -9; }
        if(r[p].host!=r[first].host) { why="two hosts"; return -10; }
    }
    return 0;
}
static MeshState st;
EXPORT int parse(const char* b,unsigned n,unsigned* out) {
    if(!readMeshState(b,n,st)) return 0;
    out[0]=st.leave; out[1]=st.slot; out[2]=st.haveLock; out[3]=st.haveSetup; out[4]=st.setup.stage; out[5]=st.haveInit; out[6]=st.steps.actions.count;
    unsigned k=0; for(auto& p:st.setup.port) k+=p.present; out[7]=k; out[8]=st.setup.teams; return 1;
}
EXPORT int teamSteps(const char* b,unsigned n,unsigned char* o) { if(!readMeshState(b,n,st)) return -1; const TeamSteps& s=st.team_; for(unsigned i=0;i<sizeof s;++i) o[i]=((const unsigned char*)&s)[i]; return int(sizeof s); }
EXPORT int size() { return sizeof(MeshRoom); }
''',["source/wii/"+f+".cpp" for f in("mesh_room","mesh","lobby","inputs","link","udp","response","setup","json","set_steps","game_ticket","rules")])
L.reason.restype=c.c_char_p; n=0; kinds={}
def go(seed,ports,host,games=2,leaver=-1,lg=0,lw=0,rtt=40,loss=0,teams=0,wrong=-1,want=(0,)):
    global n
    v=L.session(seed,ports,host,games,leaver,lg,lw,rtt,loss,teams,wrong)
    assert v in want,(v,dict(seed=seed,ports=bin(ports),host=host,leaver=leaver,game=lg,when=lw,rtt=rtt,loss=loss,teams=teams,wrong=wrong),L.reason(),L.detail()); n+=1; return v
seed=0
for ports,host in ((7,0),(7,2),(15,0),(15,3),(0b1011,1),(0b1101,2),(0b0101,0),(0b0101,2),(0b1010,3)):
    for rtt,loss in ((20,0),(100,1),(200,3)):
        for teams in ((0,1,2) if bin(ports).count("1")>2 else (0,)): seed+=1; go(seed,ports,host,3,rtt=rtt,loss=loss,teams=teams)
print("PASS",n,"whole sessions of 3 games: the same setup, stage, seeds, teams and pads everywhere")
for stall in (300,600):
    L.stalls(stall)
    for ports,host in ((7,0),(15,3),(0b0101,2)):
        for rtt in (20,60,150): seed+=1; go(seed,ports,host,2,rtt=rtt)
L.stalls(0)
L.oldHost(1); a=n
for ports,host in ((7,0),(7,2),(15,3),(0b0101,2)): seed+=1; go(seed,ports,host,3,rtt=60,loss=1)
L.oldHost(0); print("PASS",n-a,"sessions with a host that clears PV_SHOWN_RED and the tags' rumble: its setup is taken")
print("PASS the round trip is the line's with games that stand still for 0.6 s of every second until they are loaded")
a=n
for ports in (7,15,0b1101):
    mine=[p for p in range(4) if ports>>p&1]
    for leaver in mine:
        for game in (0,1):
            for when in (0,1,2,3):      # between games, after the setup, at the barrier, in the match; also the host
                seed+=1; v=go(seed,ports,mine[0],3,leaver,game,when,rtt=(20,100,200)[seed%3],loss=seed%3,want=(0,2)); kinds[v]=kinds.get(v,0)+1
                assert v==0 or leaver==mine[0] and when in (1,2),(leaver,when)
for ports in (7,15,0b1101):
    for k in range(4): seed+=1; first=min(p for p in range(4) if ports>>p&1); v=go(seed,ports,first,3,first,k&1,4,rtt=(100,200)[k&1],loss=k%3,want=(0,2)); kinds[v]=kinds.get(v,0)+1
assert kinds.get(2,0),"no session had the host leave while others stood at the start barrier"
print("PASS",n-a,"sessions with a leaver:",kinds.get(0,0),"played on alike,",kinds.get(2,0),"ended because the host left at the start barrier")
for p in range(3): seed+=1; go(seed,7,0,1,wrong=p,want=(1,))
print("PASS a machine whose match differs is found before the start")
pick=dict(ready=True,css=3,kind=3,costume=2,stage=65535,asl=4,aslh=0,game=1,team=1,pv="00"*60)
msg=dict(t="st",v=1,slot=2,host=True,game="RSBE01",match=0,at_s=False,applied=False,at_start=False,go=False,setup="0"*16,lock=pick,seed=5,init_match=0,init="01"*32,
    match_setup=dict(game=1,stage=33,asl=0,players=[[3,2,"00"*60,0,0],[4,0,"11"*60,1,2],[5,1,"22"*60,1,3]],teams=True),x=dict(gs=dict(g=1,a=[1,2])))
out=(c.c_uint*9)()
def parse(o): b=o if isinstance(o,bytes) else json.dumps(o).encode(); return list(out) if L.parse(b,len(b),out) else None
assert parse(msg)==[0,2,1,1,33,1,2,3,1],list(out); assert parse(dict(t="leave",v=1,slot=3))[:2]==[1,3]
S=msg["match_setup"]; P=S["players"]
for bad in (dict(players=P[:1]),dict(players=[P[0],P[0]]),dict(players=P+P),dict(stage=38),dict(stage=0),dict(stage=200),dict(game=0),dict(players=[[3,2,"00"*59,0,0],P[1]]),dict(players=[[3,2,"00"*60,3,0],P[1]]),
            dict(players=[[3,2,"00"*60,0,4],P[1]]),dict(players=[[300,2,"00"*60,0,0],P[1]]),dict(players=[[3,2,"00"*60,1,0],P[1]]),dict(rs={}),dict(players="x")): assert parse(dict(msg,match_setup=dict(S,**bad)))[3]==0,bad
for bad in (dict(slot=4),dict(slot=-1),dict(t="xx"),dict(v=2),dict(game="RSBJ01"),dict(match=-1),dict(match="0")): assert parse(dict(msg,**bad)) is None,bad
def team(x):
    b=json.dumps(dict(msg,x=x)).encode(); o=(c.c_ubyte*400)(); n=L.teamSteps(b,len(b),o); assert n>0; o=bytes(o[:n]); assert n==4+1+128+130+4,n
    k=o[4]; pr=[(o[5+2*i],o[6+2*i]) for i in range(k)]; h=o[4+129:]; return o[0],o[1],o[2],bool(o[3]),pr,[list(h[65*s+1:65*s+1+h[65*s]]) for s in range(2)],list(h[130:134])
assert team(dict(gs=dict(g=2,p=[0,33,1,5],l=4,lh=1,h=[[33],[5,6]],n=[1,0,2,0])))==(2,4,1,True,[(0,33),(1,5)],[[33],[5,6]],[1,0,2,0])
assert team(dict(gs=dict(g=2,p=[0,33])))[3:]==(False,[(0,33)],[[],[]],[0]*4)
assert team(dict(gs=dict(g=2,p=[0,33,64,5,1,1])))[4]==[(0,33)] and team(dict(gs=dict(g=2,p=[0,33,1])))[4]==[(0,33)]       # broken from there on
assert len(team(dict(gs=dict(g=2,p=[1,1]*500)))[4])==64 and len(team(dict(gs=dict(g=2,p=[],h=[[1]*500,[]],n=[0]*4)))[5][0])==64
assert team(dict(gs=dict(g=2,p=[],h=[[1]],n=[0]*4)))[3] is False and team(dict(gs=dict(g=2,p=[],h=[[1],[2]],n=[0]*5)))[3] is False
assert team(dict(gs=dict(g=2,p=[],h=[[1],[2]],n=[65,-1,"1",3])))[6]==[0,0,0,3] and team(dict(gs=dict(g=0,p=[1,1])))[0]==0
print("PASS a team's stage steps on the wire, broken and endless lists bounded")
msg["x"]=dict(gs=dict(g=1,a=[1,2],p=[0,3],h=[[3],[]],n=[1,0,0,0])); raw=json.dumps(msg).encode(); assert all(L.parse(raw[:k],k,out)==0 for k in range(len(raw)))
rng=random.Random(5); ok=0
for _ in range(80000):
    b=bytearray(raw)
    for _ in range(rng.randint(1,5)): b[rng.randrange(len(b))]=rng.choice(b'{}[]",:0123456789-.e\\ tf') if rng.random()<.8 else rng.randrange(256)
    v=parse(bytes(b))
    if v: ok+=1; assert v[1]<4 and v[6]<=64 and v[7]<=4 and (not v[3] or (2<=v[7] and 0<v[4]<128)),bytes(b)
print("PASS messages: 14 broken setups and 7 broken messages refused, every truncation refused, 80000 mutated bounded (%d readable); state"%ok,L.size(),"bytes")
