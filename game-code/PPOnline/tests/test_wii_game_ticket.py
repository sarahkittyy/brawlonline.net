"""mm's answer to a search (source/wii/game_ticket.cpp): players, addresses, tokens, rules, sets, refusals, hostile text."""
import ctypes as c,json,random,sys
from pathlib import Path
sys.path.insert(0,str(Path(__file__).parent/"host")); from build import dll
def lib(defs=()): return dll("ticket",r'''
#include "wii/game_ticket.h"
using namespace wii;
static GameTicket t;
EXPORT int read(const char* s,unsigned n,int mode,char* err) { int r=readGameTicket(s,n,(SearchMode)mode,"me",t); copyText(err,201,t.error); return r; }
EXPORT void basic(int* o) { int a[]={t.count,t.localPort,t.host,t.fromStages,t.alternates,t.anyonePicks,t.stages.count,t.starters.count,t.splitCount,t.set.on,t.rules.valid(),(int)t.localToken,t.set.firstGame,t.set.ports[0],t.set.ports[1],t.set.memberCount,t.set.state.wins[0],t.set.state.lastWinner,t.set.actions[1].count,t.set.format.bestOf}; for(int i=0;i<20;++i) o[i]=a[i]; }
EXPORT int player(int i,unsigned* o,char* name) { auto& p=t.player[i]; o[0]=p.address.ip; o[1]=p.address.port; o[2]=p.token; copyText(name,65,p.name); return p.present; }
EXPORT int size() { return sizeof t; }
EXPORT int endpoint(const char* s,unsigned* o) { Endpoint e={0,0}; int r=readEndpoint(s,e); o[0]=e.ip; o[1]=e.port; return r; }
''',["source/wii/game_ticket.cpp","source/wii/rules.cpp","source/wii/json.cpp"],defs)
L=lib(); err=c.create_string_buffer(201)
def read(o,mode=3,l=None): b=o if isinstance(o,bytes) else json.dumps(o).encode(); return (l or L).read(b,len(b),mode,err),err.value.decode()
def basic(l=None): o=(c.c_int*20)(); (l or L).basic(o); return dict(zip("count port host fromStages alternates anyone stages starters splits set rules token game p0 p1 members w0 last a1 bestOf".split(),o))
def player(i,l=None): o=(c.c_uint*3)(); n=c.create_string_buffer(65); return (l or L).player(i,o,n),tuple(o),n.value.decode()
def P(port,uid,ip,lan="",local=False,**k): return dict(dict(uid=uid,port=port,displayName="n%d"%port,connectCode="N#%d"%port,ipAddress=ip,ipAddressLan=lan,isLocalPlayer=local),**k)
def T(*p,**k): return dict(dict(type="get-ticket-resp",matchId="mode.room-KFQB-1",isHost=True,players=list(p),stages=[1,2,33,38,39,52,60,128,"x",1],rules=dict(stocks=3)),**k)
def token(m,port,ip):
    h=2166136261
    for ch in f"{m}|{port}|{ip}".encode(): h=((h^ch)*16777619)&0xffffffff
    return h or 1
me=P(3,"me","9.9.9.9:41000","192.168.1.5:41000",True); far=P(1,"a","8.8.8.8:5000","192.168.1.6:5000"); near=P(4,"b","9.9.9.9:6000","192.168.1.7:6000")
assert read(T(me,far,near,pickFromStages=True,alternateStages=True))==(2,""); b=basic(); assert (b["count"],b["port"],b["host"],b["fromStages"],b["alternates"],b["anyone"],b["stages"],b["rules"])==(3,2,1,1,1,0,3,1)
assert player(0)==(1,(0x08080808,5000,token("mode.room-KFQB-1",1,"8.8.8.8:5000")),"n1") and player(3)[1][:2]==(0xc0a80107,6000) and player(1)[0]==0 and b["token"]&0xffffffff==token("mode.room-KFQB-1",3,"9.9.9.9:41000")
BAD="Invalid response when getting mm status"
for t in (T(me),T(me,far,near,P(2,"c","7.7.7.7:1"),P(2,"d","7.7.7.7:1")),T(me,dict(far,port=3)),T(me,dict(far,port=5)),T(me,dict(far,port=0)),T(far,near),T(me,dict(far,isLocalPlayer=True)),T(dict(me,uid="x"),far),T(me,dict(far,uid="me")),T(me,dict(far,isBot=True)),
    T(me,dict(far,ipAddress="300.1.1.1:5")),T(me,dict(far,ipAddress="")),T(me,dict(far,ipAddress="8.8.8.8:0")),T(me,dict(far,ipAddress="8.8.8.8:70000")),T(me,dict(far,ipAddress="224.0.0.1:5")),T(me,far,matchId=""),T(me,far,players=5),dict(type="room-state"),b"nope",b""): assert read(t)==(0,BAD),t
assert read(dict(type="get-ticket-resp",error="No opponent\nin range\t"))==(1,"No opponent\nin range")
assert read(dict(type="get-ticket-resp",error="Room not found."))==(1,"Room not found.") and read(dict(type="get-ticket-resp",playIn=dict(game="x",name="Cobalt X")))==(1,"Opponent found in Cobalt X")
assert read(T(me,far,rules=dict(stocks=0)))==(0,"Invalid rules from the server.") and read(T(me,far,rules=dict(zoom=1)))==(0,"Update to play with these rules.")
SET=dict(bestOf=3,bans=2,firstStrikerBits=4000000000,game=2,lastWinner=1,strikeEveryGame=False,dsr=True,starters=[1,2,33,45,46],counterpicks=[3,4,5,6,9],strikes=[1,2,1],sides=[0,2],wins=[0,1],lastWinStage=[65535,33],members=[[0],[2]],actions=[[3],[4,5]])
assert read(T(me,far,set=SET))==(2,""); b=basic(); assert (b["set"],b["game"],b["p0"],b["p1"],b["members"],b["last"],b["a1"],b["bestOf"])==(1,2,0,2,1,1,2,3)
four=[far,P(2,"c","7.7.7.7:1"),me,near]; assert read(T(*four,set=dict(SET,members=[[0,1],[2,3]])))==(2,"") and basic()["members"]==2
for k,v in dict(bestOf=4,bans=4,game=0,lastWinner=7,strikeEveryGame=1,dsr=None,starters=[1,2,3],counterpicks=[3,4],strikes=[],sides=[0,0],wins=[2,1],lastWinStage=[0,1],members=[[2],[0]],actions=[[0],[]],firstStrikerBits=-1).items(): assert read(T(me,far,set=dict(SET,**{k:v})))==(0,"Invalid rules from the server."),(k,v)
for m in ([[0],[2,3]],[[0,0],[2,3]],[[0,1],[2,3]],[[0]],[[],[]],[[0,1,2],[3]]): assert read(T(me,far,set=dict(SET,members=m)))[0]==0,m      # port 1 and 3 are not in the two-player match
assert read(T(*four,splits=[[0,0,1,1],[0,1,0,1],[0,1,1,1],[1,0,0,1],[0,1,1,0]]),5)==(2,"") and basic()["splits"]==3 and read(T(*four,splits=[[0,0,0,1]]),5)==(0,BAD) and read(T(me,far,splits=[[0,0,1,1]]),5)==(0,BAD)
o=(c.c_uint*2)()
for s,ok in (("1.2.3.4:5",1),("1.2.3.4",0),("1.2.3:5",0),("1.2.3.4:5x",0),("01.2.3.4:5",1),("0.0.0.0:5",0),("1.2.3.4:",0),("1.2.3.99999:1",0),("",0)): assert bool(L.endpoint(s.encode(),o))==bool(ok),s
L2=lib(("WII_LOCAL=1",)); assert read(T(P(1,"me","127.0.0.1:43323","127.0.0.1:43323",True),P(2,"b","127.0.0.1:41000","192.168.0.9:41000")),3,L2)[0]==2 and player(1,L2)[1][:2]==(0x7f000001,41000)
text=json.dumps(T(*four,set=dict(SET,members=[[0,1],[2,3]]),splits=[[0,0,1,1]])).encode(); rng=random.Random(9)
for cut in range(len(text)): assert read(text[:cut])[0]==0
for _ in range(60000):
    x=bytearray(text)
    for _ in range(rng.randint(1,4)): x[rng.randrange(len(x))]=rng.choice(b'{}[]",:0123456789.abtrue\\ \xff')
    read(bytes(x),rng.choice((0,1,2,3,5))); b=basic(); assert b["count"]<=4 and b["stages"]<=64 and 0<=b["port"]<4
print("PASS ticket: 2-4 players, LAN rule, tokens, sets, 2v2 splits, refusals; truncated and 60000 mutated answers;",L.size(),"bytes")
