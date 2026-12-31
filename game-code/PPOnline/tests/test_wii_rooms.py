"""The room state machine (source/wii/rooms.cpp) with a fake link: connection, texts, requests, starts, results, hostile text."""
import ctypes as c,json,random,sys
from pathlib import Path
sys.path.insert(0,str(Path(__file__).parent/"host")); from build import dll
L=dll("rooms",r'''
#include "wii/rooms.h"
#include "wii/mm.h"
using namespace wii;
static Link64 link; static int opens,closes; static char sent[1<<17]; static unsigned sentN; static const char* msg; static unsigned msgN; static bool canOpen=true;
namespace wii { namespace mmlink {
bool open() { if(!canOpen) return false; ++opens; link=Link64::Opening; return true; }
void close() { ++closes; link=Link64::Closed; }
Link64 state() { return link; }
bool send(const char* j,unsigned n) { for(unsigned i=0;i<n && sentN<sizeof sent-2;++i) sent[sentN++]=j[i]; sent[sentN++]='\n'; sent[sentN]=0; return true; }
const char* receive(unsigned& n) { n=msgN; return msg; }
void release() { msg=nullptr; }
void beat(bool,bool) {}
} }
static GameReport rep; static int starts,ends,lostN; static bool busy,okStart=true; static char note[300]; static RoomStart64 last; static char other[40];
struct Host : RoomsHost {
    bool startGame(const RoomStart64& s) override { last=s; ++starts; return okStart; }
    void endGame() override { ++ends; rep=GameReport{}; }
    GameReport report() override { return rep; }
    bool searching() override { return busy; }
    bool rankedSet() override { return false; }
    void message(const Json& r,unsigned) override { r.at("type").text(other,sizeof other); }
    void notice(const char* l) override { copyText(note,sizeof note,l); }
    void lost() override { ++lostN; }
};
static Host host; static Identity id={"u-1","k\"1","MRLW#1","Marlow","0.2.75","0.1.0-wii","Project+:00"};
EXPORT void init() { link=Link64::Closed; opens=closes=starts=ends=lostN=0; busy=false; okStart=canOpen=true; rep=GameReport{}; msg=nullptr; sentN=0; sent[0]=0; note[0]=other[0]=0; rooms.begin(id,host); }
EXPORT void tick(unsigned ms) { rooms.tick(ms,true); }
EXPORT void feed(const char* s,unsigned n,unsigned ms) { msg=s; msgN=n; rooms.tick(ms,true); }
EXPORT void setLink(int s) { link=(Link64)s; }
EXPORT void allow(int o,int s,int b) { canOpen=o; okStart=s; busy=b; }
EXPORT const char* out() { sentN=0; return sent; }
EXPORT void clear() { sentN=0; sent[0]=0; }
EXPORT int count(int k) { return k==0?opens:k==1?closes:k==2?starts:k==3?ends:lostN; }
EXPORT int line(char* t,unsigned ms) { bool e; copyText(t,201,rooms.line(e,ms)); return e; }
EXPORT int get(int k) { const RoomView64& v=rooms.view; int a[]={rooms.phase,rooms.inRoom,rooms.game,rooms.gameActive,rooms.pickers(),rooms.conn,v.you,v.host,v.state,v.mode,rooms.hold,(int)rooms.serial,rooms.listState,rooms.listCount,v.set.on,v.set.winner,rooms.unsettled[0],rooms.unsettled[1],last.host,last.players,last.pickers,last.teams}; return a[k]; }
EXPORT void slot(int i,int* o,char* name) { const RoomPlayer64& p=rooms.view.slot[i]; int a[]={p.present,p.ready,p.inGame,p.team,p.character,p.costume,p.stocks,p.hp,p.wins,p.sittingOut,p.watching,rooms.view.open[i]}; for(int k=0;k<12;++k) o[k]=a[k]; copyText(name,65,p.name); }
EXPORT const char* noted() { return note; }
EXPORT const char* unknown() { return other; }
EXPORT void lock(int r,int g,int k,int cst,int st,int hp,unsigned ms) { rooms.lock(r,g,k,cst,st,hp,ms); }
EXPORT void resume(unsigned ms) { rooms.resume(ms); }
EXPORT void screen(int s,unsigned ms) { rooms.screen(s,ms); }
EXPORT void game(const int* v,const char* t) { rep.failed=v[0]; rep.unreachable=v[1]; rep.active=v[2]; rep.inMatch=v[3]; rep.afterMatch=v[4]; rep.setupReady=v[5]; rep.quitLeft=v[6]; rep.set=v[7]; rep.setDone=v[8]; rep.unheard=v[9]; rep.pickers=v[10]; rep.wins[0]=v[11]; rep.wins[1]=v[12]; rep.text=t; }
EXPORT void request(int op,const int* v,const char* code,unsigned ms) { RoomRequest64 r; r.op=(Op)op; r.flag=v[0]; r.slot=v[1]; r.team=v[2]; r.bestOf=v[3]; r.colors=v[4]; r.random=v[5]; r.friends=v[6]; r.invite=v[7]; r.remembered=v[8]; r.twos=v[9]; r.choice=v[10]; copyText(r.code,7,code); rooms.submit(r,ms); }
EXPORT unsigned encode(int op,const int* v,const char* text,char* o,unsigned cap) { RoomRequest64 r; r.op=(Op)op; r.flag=v[0]; r.slot=v[1]; r.team=v[2]; r.bestOf=v[3]; r.colors=v[4]; r.random=v[5]; r.friends=v[6]; r.invite=v[7]; r.remembered=v[8]; r.twos=v[9]; r.choice=v[10];
    r.bans=v[11]; r.dsr=v[12]; r.alternates=v[13]; r.strikeCount=v[14]; for(int i=0;i<16;++i) r.strikes[i]=v[15]; r.game=v[16]; r.winnerSide=v[17]; r.stage=v[18]; r.ports=v[19]; r.actionCount[0]=v[20]; r.actionCount[1]=v[21]; for(int s=0;s<2;++s) for(int i=0;i<64;++i) r.actions[s][i]=200+s; r.character=v[22]; r.costume=v[23]; r.stocks=v[24]; r.hp=v[25]; r.pickers=v[26]; r.hasWins=v[27]; r.wins[1]=3;
    r.starters[0]=2; r.starters[4]=2; r.counterpicks[0]=6; r.counterpicks[31]=128; copyText(op==25?r.matchId:r.code,op==25?128:7,text); return writeRequest(r,o,cap); }
EXPORT int typed(const unsigned short* t,unsigned n,unsigned letters,char* o) { return roomCode(t,n,o,letters); }
EXPORT int viewSize() { return sizeof(Rooms64); }
''',["source/wii/rooms.cpp","source/wii/rules.cpp","source/wii/json.cpp"])
for f in ("out","noted","unknown"): getattr(L,f).restype=c.c_char_p
KEYS="phase inRoom game active pickers conn you host state mode hold serial listState listCount set winner u0 u1 shost splayers spickers steams".split()
g=lambda k:L.get(KEYS.index(k))
def sent(): s=L.out().decode(); L.clear(); return [json.loads(x) for x in s.splitlines()]
def feed(o,ms): b=o if isinstance(o,bytes) else json.dumps(o).encode(); feed.keep=b; L.feed(b,len(b),ms)
def line(ms): t=c.create_string_buffer(201); e=L.line(t,ms); return t.value.decode(),bool(e)
def slot(i): o=(c.c_int*12)(); n=c.create_string_buffer(65); L.slot(i,o,n); return dict(zip("present ready inGame team character costume stocks hp wins out watching open".split(),o),name=n.value.decode())
def report(text="",**k): f="failed unreachable active inMatch afterMatch setupReady quitLeft set setDone unheard pickers w0 w1".split(); report.t=text.encode(); L.game((c.c_int*13)(*[int(k.get(x,0)) for x in f]),report.t)
REQ="flag slot team bestOf colors random friends invite remembered twos choice".split()
def ask(op,ms,code="",**k): L.request(op,(c.c_int*11)(*[int(k.get(x,255 if x=="choice" else 0)) for x in REQ]),code.encode(),ms)
def player(name="alice",**k): return dict(dict(displayName=name,connectCode="ALIC#4",ready=False,team=0,character=None,costume=None,inGame=False,sittingOut=False),**k)
def state(you=1,host=1,players=(0,),code="KFQB",**k):
    s=[dict(slot=i+1,open=i<2,host=host==i+1,player=None) for i in range(4)]
    for i,p in enumerate(players):
        if p==0: p=player(["alice","bob","carol","dave"][i],team=i%3)
        if p: s[i]["player"]=p; s[i]["open"]=True
    o=dict(type="room-state",code=code,public=True,teams=False,mode="1v1",status="waiting",you=you,host=host,slots=s,statusText="Waiting for players",ruleset=dict(code=None,name="P+ default",bestOf=0,stageChoice="loser-picks",stages=dict(starters=[1,2],counterpicks=[3])),rules=dict(stocks=4)); o.update(k); return o
def online(ms=1000,alive=True):
    L.init(); L.screen(3,ms); L.tick(ms); L.setLink(2); L.tick(ms+10); h,=sent(); feed(dict(type="hello-resp",gameAlive=alive),ms+20); return h
# --- connection
h=online(); assert h["type"]=="hello" and h["user"]==dict(uid="u-1",playKey='k"1') and h["platform"]=="wii" and h["engine"]=="wii-native" and h["netcode"]==2 and h["appVersion"]=="0.2.75" and h["gameAlive"] and "pairRoom" not in h and "chatKey" not in h
assert g("conn")==3 and g("phase")==0 and not sent()
L.setLink(3); L.tick(2000); assert g("conn")==0 and L.count(4)==1; n=L.count(0)
for t in range(2010,3000,10): L.tick(t)
assert L.count(0)==n                                   # at least a second
for t in range(3000,4100,10): L.tick(t)
assert L.count(0)==n+1
delays=[]
for k in range(8):                                    # backoff: 2, 4, 8, 16, 30, 30 seconds, up to a second more
    L.setLink(4); t0=t=t+10; L.tick(t); m=L.count(0)
    while L.count(0)==m: t+=20; L.tick(t)
    delays.append((t-t0)/1000)
assert all(w<=d<=w+1.06 for d,w in zip(delays,(2,4,8,16,30,30,30,30))),delays
L.init(); L.tick(100); L.setLink(2); L.tick(110); sent(); ask(1,120,flag=1,remembered=1); assert line(130)==("Connecting to the server",False)
feed(dict(type="hello-resp",error="Close Dolphin and update to 0.2.64",latestVersion="0.2.64"),140); assert line(150)==("Close Dolphin and update to 0.2.64",True) and g("phase")==0 and L.count(1)==1
L.init(); L.allow(0,1,0); L.tick(100); ask(2,200,"KFQB"); assert line(210)==("Connecting to room KFQB",False)
L.tick(20100); assert g("phase")==1; L.tick(20250); assert line(20260)==("Can't reach the server.",True) and g("phase")==0
online(); feed(dict(type="error",error="Signed in from another game."),2000); assert line(2010)==("Signed in from another game.",True); L.tick(2020); n=L.count(0)
for t in range(2030,60000,100): L.tick(t)
assert L.count(0)==n and g("hold"); ask(1,60000,flag=1); L.tick(60010); assert L.count(0)==n+1     # only what the player asks for
online(); L.resume(1500); assert g("conn")==3 and L.count(0)==1                                    # nothing to take back
feed(dict(type="error",error="Signed in from another game."),2000); L.tick(2020); L.tick(9000); assert L.count(0)==1
L.resume(9010); L.tick(9020); assert L.count(0)==2 and not g("hold") and line(9030)==("",False)     # a search or a Ranked report
online(); feed(dict(type="error",error="This account is banned."),2000); L.tick(2020); L.resume(3000); L.tick(9000); assert L.count(0)==1 and g("hold")
L.init(); L.tick(100); L.setLink(2); L.tick(110); L.tick(5200); assert g("conn")==0                # no hello-resp in 5 s
# --- create, state, text
online(); ask(1,1100,flag=1,remembered=1); L.tick(1110); assert sent()==[dict(type="room-create",public=True,remembered=True)] and line(1115)==("Creating a room",False) and g("phase")==1
feed(state(),1120); assert g("phase")==2 and g("you")==1 and g("game")==1 and line(1130)==("Waiting for players",False); p=slot(0); assert p["name"]=="alice" and p["character"]==-1 and p["open"]==1 and slot(2)["open"]==0
s=g("serial"); line(1140); assert g("serial")==s
feed(state(players=(0,player("b\u00f6b",character=12,costume=70,ready=True,stocks=3,wins=2,team=1)),statusText="Waiting on: alice",pickers=2),1150); p=slot(1); assert (p["ready"],p["character"],p["costume"],p["stocks"],p["wins"],p["name"])==(1,12,70,3,2,"b\u00f6b") and g("pickers")==2 and line(1160)[0]=="Waiting on: alice"
# --- the coin, ready, refused ready
sent(); L.lock(0,1,7,2,0,0,1200); L.tick(1300); assert not sent(); L.tick(1460); assert sent()==[dict(type="room-ready",ready=False,character=7,costume=2)]
L.tick(2000); assert not sent(); L.tick(2470); assert len(sent())==1        # asked again after a second without an answer
L.lock(1,1,7,2,3,0,2500); L.tick(3480); assert sent()==[dict(type="room-ready",ready=True,character=7,costume=2)]    # no stock control: no stocks
feed(dict(type="room-error",op="room-ready",error="The game is starting."),3500); assert line(3510)==("The game is starting.",True); L.tick(6000); assert not sent(); L.tick(6510); assert len(sent())==1 and line(8520)[0]=="Waiting on: alice"
L.lock(1,2,7,2,0,0,6600); L.tick(7600); assert not sent()     # a lock-in for another game is none, and mm never showed us ready
feed(state(players=(player(ready=True,character=7,costume=2),0)),7700); L.tick(7900); assert sent()==[dict(type="room-ready",ready=False)]
L.lock(0,1,0xFF,0xFF,0,0,7950); feed(state(players=(0,0),statusText="Waiting on: alice"),7960); sent()
# --- every request
for op,k,want in ((3,{},None),(4,dict(slot=3,flag=1),dict(type="room-slot",slot=3,open=True)),(5,dict(flag=1,colors=1,random=1),dict(type="room-teams",on=True,colors=True,random=True)),(5,{},dict(type="room-teams",on=False,colors=False)),
    (6,dict(flag=1),dict(type="room-public",public=True)),(6,dict(friends=1),dict(type="room-public",public=False,friends=True)),(6,dict(invite=1,friends=1),dict(type="room-public",public=False,invite=True)),(7,dict(team=2),dict(type="room-team",team=2)),
    (9,dict(flag=1),dict(type="room-set",action="resume")),(9,{},dict(type="room-set",action="restart")),(11,dict(bestOf=5),dict(type="room-best-of",bestOf=5)),(13,dict(slot=2,flag=1),dict(type="room-sit-out",slot=2,sitOut=True))):
    if want: ask(op,8000,**k); assert sent()==[want],op
ask(10,8000,"bcdfgh"); assert sent()==[dict(type="room-ruleset",code="BCDFGH")]; ask(10,8000); assert sent()==[dict(type="room-ruleset",code=None)]
for op,k in ((4,dict(slot=5)),(4,{}),(7,dict(team=3)),(11,dict(bestOf=4)),(13,dict(slot=9))): ask(op,8000,**k); assert not sent()
feed(dict(type="room-error",op="room-slot",error="Only the host can do that."),8100); assert line(8200)==("Only the host can do that.",True) and line(13200)[1] is False
ask(2,8300,"a1"); assert line(8310)==("Room not found.",True) and g("phase")==2
F="flag slot team bestOf colors random friends invite remembered twos choice bans dsr alternates strikeCount strike game side stage ports n0 n1 character costume stocks hp pickers hasWins".split()
def enc(op,text="",cap=2600,**k): v=(c.c_int*28)(*[int(k.get(x,-1 if x in("character","costume") else 255 if x in("choice","pickers") else 0)) for x in F]); b=c.create_string_buffer(cap or 1); n=L.encode(op,v,text.encode(),b,cap); return json.loads(b.value) if n else None
assert enc(12,choice=3)==dict(type="room-stages",stages=dict(starters=[1,33],counterpicks=[2,255]),stageChoice="loser-picks-list") and "stageChoice" not in enc(12) and enc(12,choice=1) is None
assert enc(14,choice=1,bans=2,dsr=1,strikeCount=3,strike=2)==dict(type="room-format",stageChoice="strike",strikes=[2,2,2],bans=2,dsr=True,alternateStages=False) and enc(14,choice=5) is None and enc(14,choice=1,bans=4) is None and enc(14,choice=1,strikeCount=2) is None
assert enc(21,flag=1,character=12,costume=0,stocks=3,hp=150)==dict(type="room-ready",ready=True,character=12,costume=0,stocks=3,hp=150) and enc(21,flag=1,stocks=100) is None
assert enc(22,pickers=2,hasWins=1)==dict(type="room-back",pickers=2,wins=[0,3,0,0]) and enc(22)==dict(type="room-back")
assert enc(23,game=2,side=253,stage=33)==dict(type="room-result",game=2,winnerSide=253,stage=33) and enc(23,game=0) is None and enc(23,game=1,side=2) is None
y=enc(24,game=1,n0=64,n1=64,flag=1); assert y==dict(type="room-step",game=1,actions=[[200]*64,[201]*64],matchStarted=True); full=len(json.dumps(y,separators=(",",":")))
assert all(enc(24,cap=cap,game=1,n0=64,n1=64,flag=1) is None for cap in range(0,full+1,7)) and enc(24,cap=full+1,game=1,n0=64,n1=64,flag=1)==y and enc(24,game=1,n0=65) is None and enc(24,game=0) is None
assert enc(25,"mode.room-1",ports=5)==dict(type="room-unreachable",matchId="mode.room-1",slots=[1,3]) and enc(25,"m",ports=0) is None and enc(25,"m",ports=15) is None and enc(25,"",ports=1) is None
assert enc(20)==dict(type="room-rulesets") and enc(19) is None and enc(0) is None
# --- typed codes
def typed(s,n=4): u=(c.c_ushort*12)(*[ord(x) for x in s]); o=c.create_string_buffer(8); return (o.value.decode() if L.typed(u,12,n,o) else None)
assert typed("kfqb")=="KFQB" and typed("\uff2b\uff26\uff31\uff42")=="KFQB" and typed("KFQA") is None and typed("KFQ") is None and typed("KFQBB") is None and typed("KF\u3042B") is None and typed("bcdfgh",6)=="BCDFGH" and typed("") is None
# --- a start, its game, the way back
def in_room(ms=1000,**k): online(ms); ask(1,ms+30,flag=1); L.tick(ms+40); feed(state(players=(0,0),**k),ms+50); sent()
START=dict(type="room-start",code="KFQB",matchId="mode.room-KFQB-1",timeoutSecs=15,players=[1,2],host=2,pickers=1)
in_room(); feed(START,2000); assert L.count(2)==1 and g("active") and (g("shost"),g("splayers"),g("spickers"))==(2,3,1)
feed(START,2010); assert L.count(2)==1                 # one at a time
feed(state(players=(player(inGame=True),0),status="in-game"),2020); report(active=1); L.tick(2100); L.screen(5,2200); report(active=1,inMatch=1,w0=1); L.tick(2300); report(active=1,pickers=2,w0=1); L.tick(3000); assert L.count(3)==0; sent(); L.screen(3,3100); L.tick(3110)
assert sent()==[dict(type="room-back",pickers=2,wins=[1,0,0,0])] and g("game")==2 and not g("active") and L.count(3)==1 and g("u0")==1
feed(state(players=(player(wins=1),0)),3200); assert g("u0")==0 and slot(0)["wins"]==1 and g("pickers")==2
for s in (dict(START,players=[2,3]),dict(START,code="BBBB"),dict(START,players=[1,1]),dict(START,players=[1,5]),dict(START,host=3),dict(START,players=7)): n=L.count(2); feed(s,3300); assert L.count(2)==n,s
in_room(); feed(START,2000); report("Could not connect to players: bob",failed=1,unreachable=2); L.tick(2100); assert sent()==[dict(type="room-unreachable",matchId=START["matchId"],slots=[2]),dict(type="room-back",pickers=0)] and line(2110)==("Could not connect to players: bob",True) and line(17000)[1] and not line(17200)[1] and g("game")==2
feed(dict(type="room-unreachable",code="KFQB",matchId=START["matchId"],pairs=[[1,2]]),2200); assert line(2210)==("No connection between alice and bob.",True) and L.noted()==b"alice and bob couldn't connect to each other. A VPN or firewall can block it."
in_room(); feed(START,2000); feed(dict(type="room-unreachable",code="KFQB",matchId=START["matchId"],pairs=[[2,1],[1,2],[1,4]]),2050); assert not g("active") and line(2060)[0]=="No connection between alice and bob." and L.noted().startswith(b"alice and P4")
in_room(); feed(START,2000); feed(dict(type="room-error",op="room-start",error="BO#77 didn't connect in time."),2100); assert not g("active") and line(2110)==("BO#77 didn't connect in time.",True) and not sent()
in_room(); feed(START,2000); report(active=1); L.tick(2100); report(unheard=2); L.tick(2200); assert line(2210)==("Could not connect to players: bob",True); assert sent()[-1]["type"]=="room-back"
in_room(); feed(START,2000); report(active=1); L.tick(2100); report(); L.tick(2200); assert line(2210)==("Lost the connection to the other players.",True)
in_room(); L.allow(1,0,0); feed(START,2000); assert line(2010)==("Could not start the game.",True) and not g("active"); L.allow(1,1,0)
in_room(); feed(START,2000); ask(3,2050); L.tick(2060); assert not g("active") and g("phase")==0 and L.count(3)==1 and sent()==[dict(type="room-leave")]
in_room(); feed(START,2000); L.tick(91900); assert g("active"); L.tick(92100); assert line(92110)==("Could not connect to players.",True)
# a set goes on in one session; the run back too; the host's end of a set
SET=dict(bestOf=3,game=1,score=[0,0],sides=[1,2],members=[[1],[2]],paused=False,waitingFor=None,canResume=False,finished=False)
in_room(set=SET); assert g("set"); feed(START,2000)
for k in range(2):
    L.screen(5,3000); report(active=1,inMatch=1,set=1); L.tick(3000); report(active=1,set=1,pickers=1); L.tick(3100); L.screen(3,3200); L.tick(3210); assert g("active") and g("game")==1
report(active=1,set=1,setDone=1,w0=2); L.screen(5,4000); report(active=1,inMatch=1,set=1,w0=2); L.tick(4000); report(active=1,set=1,setDone=1,w0=2); L.tick(4100); L.screen(3,4200); L.tick(4210); assert not g("active") and g("game")==4
in_room(set=SET); feed(START,2000); report(active=1,set=1); L.tick(2100); feed(state(players=(0,0),set=None),2200); assert not g("active") and line(2210)==("The host ended the set.",True)
in_room(); feed(START,2000); L.screen(5,3000); report(active=1,inMatch=1); L.tick(3000); report(active=1,setupReady=1); L.tick(3100); L.screen(3,3200); L.tick(3210); assert g("active")
in_room(); feed(START,2000); L.screen(5,3000); report(active=1,inMatch=1,w0=1); L.tick(3000); sent(); report(active=1,quitLeft=1); L.tick(3100); L.screen(3,3200); L.tick(3210); assert sent()==[dict(type="room-back",pickers=0)]
# --- away, kicked, dropped and back
in_room(); L.screen(1,2000); L.tick(6900); assert not sent(); L.tick(7100); assert sent()==[dict(type="room-leave")]
in_room(); L.screen(4,2000); L.tick(31000); assert not sent(); L.tick(32100); assert sent()==[dict(type="room-leave")]
in_room(); feed(dict(type="room-left",code="KFQB",reason="Removed from the room."),2000); assert g("phase")==0 and not g("inRoom") and line(2010)==("Removed from the room.",True) and line(90000)[1]
in_room(); feed(dict(type="room-left",code="BBBB"),2000); assert g("inRoom")
in_room(); L.setLink(3); L.tick(2000); assert line(2010)==("Lost the connection to the server.",True) and not g("inRoom")
t=2010
while g("conn")==0: t+=50; L.tick(t)
L.setLink(2); L.tick(t+10); sent(); feed(dict(type="hello-resp",gameAlive=True),t+20); L.tick(t+30); assert sent()==[dict(type="room-join",code="KFQB")]
feed(state(players=(0,0)),t+40); assert g("inRoom") and g("game")==1 and line(t+50)==("Waiting for players",False)
# --- rulesets, other messages
L.clear(); feed(dict(type="ruleset-list",rulesets=[dict(code="BCDFGH",name="NorCal",bestOf=3),dict(code="nope",name="x")]+[dict(code="ZZZZZZ",name="n%d"%i) for i in range(30)]),t+60); assert g("listState")==2 and g("listCount")==15
feed(dict(type="chat-message",text="hi"),t+70); assert L.unknown()==b"chat-message"
# --- hostile text: nothing may change the room's shape or run past a buffer
text=json.dumps(state(players=(0,player(hp=3,stocks=4,ready=True),0,0),set=SET,teams=True,mode="teams",friends=True,statusText="x"*400)).encode(); in_room(); feed(text,2000); assert len(line(2010)[0])==200
bad=0; rng=random.Random(5)
for change in (dict(code="KFQA"),dict(code=5),dict(you=0),dict(you=5),dict(host=3),dict(mode="4v4"),dict(status="paused"),dict(slots=[]),dict(slots=[1,2,3,4]),dict(public=None),dict(statusText=None)):
    s=g("serial"); feed(state(players=(0,0),**change),2100); assert g("serial")==s,change; bad+=1
s0=state(players=(0,0));
for k,v in (("slot",1),("open",1),("player",4),("player",player(team=3)),("player",player(stocks=100)),("player",player(character=300)),("player",player(hp=0)),("player",dict(displayName="x"))):
    s=json.loads(json.dumps(s0)); s["slots"][1][k]=v; n=g("serial"); feed(s,2200); assert g("serial")==n,(k,v); bad+=1
for cut in range(0,len(text),3): feed(text[:cut],2300)
for _ in range(60000):
    x=bytearray(text)
    for _ in range(rng.randint(1,4)): x[rng.randrange(len(x))]=rng.choice(b'{}[]",:0123456789abtrue\\ \xff')
    feed(bytes(x),2400); assert g("you") in range(5) and g("host") in range(5)
for t in ("room-start","room-left","room-error","room-unreachable","error","hello-resp","ruleset-list"):
    for _ in range(3000): feed({"type":t,**{k:rng.choice([None,1,-1,"","x"*500,[],{},[[1,2]],[[9,9]],True,"KFQB"]) for k in ("code","op","error","reason","matchId","pairs","players","host","pickers","rulesets","gameAlive")}},rng.randrange(1<<32))
print(f"PASS rooms: connection, backoff {delays[:5]}, texts, every request, starts, sets, results, rejoin; {bad} bad states refused, 81000 hostile messages; state {L.viewSize()} bytes")
