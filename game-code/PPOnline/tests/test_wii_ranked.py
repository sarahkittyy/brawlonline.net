"""Ranked around its set (source/wii/ranked_play.cpp): the ping check's texts and timers, the match quality's tiers and the
reports to the accounts service, against the PC client's rules (GameSetup.cpp, PeerData.cpp, Ranked.cpp)."""
import ctypes as c,json,sys
from pathlib import Path
sys.path.insert(0,str(Path(__file__).parent/"host")); from build import dll
L=dll("ranked",r'''
#include "wii/ranked_play.h"
using namespace wii;
static PingCheck p; static SetView v; static Quality q; static Reports r; static char out[Reports::MaxText];
EXPORT void ping(const char* who,unsigned now) { p.begin(who,now); }
EXPORT void pong(unsigned rtt) { p.pong(rtt); }
// bits: holds, myTurn; the ms, both answers and the seconds as the popup gets them
EXPORT const char* hold(unsigned now,int peer,int answer,int* bits,int* own) {
    v=SetView{}; const bool h=p.holds(now,peer,Byte(answer),v); *own=p.own;
    *bits=h|v.myTurn<<1|v.mayLock<<2|v.pingMine<<4|v.pingPeer<<6|v.type<<8|v.pingMs<<16; return v.text; }
EXPORT int answer(int what) { return p.act(Byte(what)); }
EXPORT int freeLeave(unsigned now,int heard) { return p.freeLeave(now,heard!=0); }
EXPORT const char* ended(unsigned now,int lost,int heard) { return p.ended(now,lost!=0,heard!=0)?p.text:nullptr; }
EXPORT int step(double ratio,double rtt,int lenient) { return Quality::step(ratio,rtt,lenient!=0); }
// A game of `frames` at `ms` a frame. Returns the frame it is stopped at, 0 never.
EXPORT int quality(int fresh,int first,int frames,double ms,unsigned rtt,int counts,double waited,int* why) {
    if(fresh) q=Quality{}; q.game(); int at=0;
    for(int f=0;f<=frames && !at;++f) if(q.tick(f,1000+unsigned(f*ms),rtt,counts!=0,waited<0?-1:int(f*waited),first!=0)) at=f;
    *why=q.cause|q.poorStart<<1; return at; }
EXPORT void reset() { r.reset(); r.wanted=true; }
EXPORT int game(const char* m,unsigned index,int winner,double damage) {
    const Reports::Player who[2]={{"aaaa",7,2,damage},{"bbbb",24,0,0}}; return r.game(m,index,winner,31,9000,who); }
EXPORT int leave(const char* m,const char* k,int before,int early,const char* cause) { return r.leave(m,k,before!=0,early,cause); }
EXPORT void result(const char* m) { r.result(m); }
EXPORT void search() { r.search(); }
EXPORT const char* next(unsigned now,int online) { return r.next(out,sizeof out,now,online!=0)?out:nullptr; }
EXPORT int answered(const char* s,int n,unsigned now) { Json j; if(!parseJson(s,n,j)) return 0; r.answered(j,now); return 1; }
EXPORT void rank(double* rating,double* change,int* rest) { *rating=r.rank.rating; *change=r.rank.change; rest[0]=r.rank.state; rest[1]=r.rank.hasChange; rest[2]=r.rank.badge; rest[3]=r.rank.sets; }
EXPORT int heard() { return r.heard; }
EXPORT int size() { return sizeof(Reports); }
''',["source/wii/ranked_play.cpp","source/wii/json.cpp"])
for f in("hold","ended","next"): getattr(L,f).restype=c.c_char_p
L.step.argtypes=[c.c_double,c.c_double,c.c_int]
L.quality.argtypes=[c.c_int,c.c_int,c.c_int,c.c_double,c.c_uint,c.c_int,c.c_double,c.c_void_p]
L.game.argtypes=[c.c_char_p,c.c_uint,c.c_int,c.c_double]

# --- the ping check
b,own=c.c_int(),c.c_int(); T0=4294967000                     # the clock wraps on the way
def hold(ms,peer=-1,answer=0): s=L.hold((T0+ms)&0xffffffff,peer,answer,c.byref(b),c.byref(own)).decode(); return s
def start(rtts,who=b"Bob"):
    L.ping(who,T0)
    for x in rtts: L.pong(x)
start([90]*7); assert hold(100)=="Checking the connection..." and b.value==1|6<<8 and own.value==-1
L.pong(20); hold(200); assert own.value==107,own.value       # the median and a frame
assert hold(300,60)=="" and b.value==0                       # 107 ms: no question
start([50,300]); hold(2999); assert own.value==-1; hold(3000); assert own.value==192
start([]); hold(7999); assert own.value==-1; hold(8000); assert own.value==0      # ours unknown: theirs decides
assert hold(8000,150)=="" and not b.value
start([10]*8); assert hold(100,200)=="High ping: 200 ms - Play anyway? (15)" and b.value==3|6<<8|200<<16
assert not L.answer(31) and L.answer(0xf1) and not L.answer(0xf2)
assert hold(2100,200)=="Waiting for Bob (13)" and b.value&2==0
assert hold(2200,200,1)=="" and not b.value and not L.freeLeave(T0,1)            # both play
start([10]*8); hold(0,200); L.answer(0xf2); assert hold(100,200)=="You cancelled (200 ms ping)"
assert L.ended((T0+1599)&0xffffffff,0,1) is None and L.ended((T0+1600)&0xffffffff,0,1)==b"You cancelled (200 ms ping)" and L.ended((T0+1700)&0xffffffff,0,1) is None
start([10]*8); hold(0,200); assert hold(100,200,2)=="Bob chose not to play at 200 ms"; assert L.ended((T0+101)&0xffffffff,1,1)
start([10]*8); hold(0,200); assert hold(14999,200)=="High ping: 200 ms - Play anyway? (1)"; assert hold(15000,200)=="No answer: not played at 200 ms"
start([10]*8,b""); hold(0,200); L.answer(0xf1); assert hold(29999,200)=="Waiting for opponent (0)"; assert hold(30000,200)=="Opponent did not answer"
# leaving while it is undecided: free only at a high round trip, unheard, within 1 s or after 15 s
start([10]*8); free=[L.freeLeave((T0+t)&0xffffffff,h) for t,h in((999,1),(1000,1),(1000,0),(14999,1),(15000,1))]; assert free==[1,0,1,0,1],free
start([400]*8); hold(0); assert L.freeLeave((T0+5000)&0xffffffff,1)
start([10]*8); assert L.ended((T0+500)&0xffffffff,1,1)==b"Bob left"
start([10]*8); assert L.ended((T0+5000)&0xffffffff,1,1) is None and L.ended((T0+16000)&0xffffffff,1,1) is None    # as it was when the link went
print("PASS the ping check")

# --- the match quality
for ratio,rtt,lenient,want in((1,0,0,-1),(1.09,179,0,-1),(1.1,0,0,4),(1,180,0,4),(1.5,0,0,8),(1,220,0,8),(1.75,0,0,15),(1,300,0,15),
    (1.1,180,1,-1),(1.116,0,1,4),(1,207,1,4),(1.2,300,0,15),(1.8,180,0,15)): assert L.step(ratio,rtt,lenient)==want,(ratio,rtt,lenient)
F=1001/60; why=c.c_int()
def quality(fresh,first,frames,ms,rtt=60,counts=1,waited=0): return L.quality(fresh,first,frames,ms*F,rtt,counts,waited*F,c.byref(why)),why.value
assert quality(1,1,20000,1)[0]==0 and quality(1,1,20000,1.05,170)[0]==0
assert quality(1,0,20000,60/52)==(120+150*8,1)               # 52 frames a second: about 20 s, this console's own
assert quality(1,0,20000,60/52,60,1,0.1)==(120+150*8,0)      # ... unless the time went into waiting
assert quality(1,0,20000,60/52,60,1,-1/F)[1]==0              # ... or nobody knows
assert quality(1,1,20000,1,190)==(1320,2) and quality(1,0,20000,1,190,0)[0]==0       # both chose that round trip
assert quality(1,1,20000,2)==(420,1) and quality(1,1,700,60/52)==(0,2)               # two severe ones; three mild ones: poor from the start
assert quality(0,0,20000,2)==(420,3)                         # a later game keeps that
print("PASS the match quality")

# --- the reports
def nxt(now,online=1): s=L.next(now,online); return json.loads(s) if s else None
def ans(m,code,body,now): s=json.dumps({"type":"account-call-resp","id":m["id"],"code":code,"body":body}).encode(); assert L.answered(s,len(s),now)
def rank():
    a,d,i=c.c_double(),c.c_double(),(c.c_int*4)(); L.rank(c.byref(a),c.byref(d),i); return round(a.value,3),round(d.value,3),*i
L.reset(); m=nxt(10); assert not L.heard(); ans(m,503,None,50); assert L.heard()      # accounts is away, the server knows the calls
L.reset(); assert nxt(0,0) is None and rank()[2]==1 and not L.heard()
m=nxt(10); assert (m["type"],m["call"])==("account-call","rank"); assert nxt(11) is None and not L.heard()
ans(m,200,{"ratingOrdinal":1523.5,"ratingUpdateCount":12,"tier":{"tier":"gold","division":2}},50); assert L.heard(); assert nxt(60) is None and rank()==(1523.5,0,2,0,8,12)
assert L.game(b"m-1",1,0,45.27) and L.game(b"m-1",2,-1,0) and L.leave(b"m-1",b"match_quality",0,1,b"link"); L.result(b"m-1")
m=nxt(100); assert m["call"]=="report-game" and m["body"]=={"matchId":"m-1","gameIndex":1,"winner":"aaaa","stageId":31,"durationFrames":9000,
    "players":[{"uid":"aaaa","characterId":7,"stocksRemaining":2,"damage":45.3},{"uid":"bbbb","characterId":24,"stocksRemaining":0,"damage":0.0}]},m
assert nxt(200) is None and rank()[2]==1; first=m["id"]
ans(m,503,None,300); assert nxt(1299) is None; m=nxt(1300); assert m["body"]["gameIndex"]==1 and m["id"]!=first
ans({"id":first},200,{},1310); assert nxt(1311) is None      # an old answer is nobody's
assert nxt(1400,0) is None; m=nxt(1500); assert m["body"]["gameIndex"]==1             # the connection was lost: again
ans(m,200,{"status":"ASSIGNED"},1600); m=nxt(1601); assert m["body"]["gameIndex"]==2 and m["body"]["winner"] is None
assert nxt(16600) is None and nxt(16601) is None; m=nxt(17601); assert m["body"]["gameIndex"]==2                         # 15 s without an answer
ans(m,400,None,17700); m=nxt(17701); assert (m["call"],m["body"])==("report-leave",{"matchId":"m-1","kind":"match_quality","early":True,"cause":"link"})
ans(m,200,{},17800); m=nxt(17801); assert (m["call"],m["body"])==("result",{"matchId":"m-1"})
ans(m,200,{"status":"ASSIGNED"},18000); assert nxt(19999) is None; m=nxt(20000); assert m["call"]=="result"
ans(m,200,{"status":"COMPLETE","rating":{"before":1523.5,"after":1539.5,"change":16.0,"setsPlayed":13,"rank":{"tier":"legendary","division":None}}},20100)
assert rank()[:2]==(1539.5,16) and nxt(20200) is None and rank()[2:]==(2,1,19,13)
# five tries, then the next; a search hides the change of a set still on its way; a void set has none
assert L.leave(b"m-2",b"left",1,-1,None); L.result(b"m-2"); L.search(); at=30000; tries=0
while (m:=nxt(at)) is None or m["call"]=="report-leave":
    if m: tries+=1; assert m["body"]=={"matchId":"m-2","kind":"left","beforeStageSelect":True}; ans(m,500,None,at)
    at+=100
assert tries==5 and 30000+15000<=at<=30000+15600,(tries,at)
ans(m,200,{"status":"CANCELLED","rating":None},at); assert nxt(at+1) is None and rank()==(1539.5,0,2,0,19,13)
for i in range(12): assert L.game(b"m-3",i+1,1,0)
assert not L.game(b"m-3",13,1,0)
L.reset()
for i in range(5): m=nxt(at:=at+40000); ans(m,503,None,at)
assert nxt(at+90000) is None and rank()[2]==0                # no rank to be had: said so
print("PASS the reports; state",L.size(),"bytes")
