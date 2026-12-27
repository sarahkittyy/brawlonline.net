"""Best-of sets (source/wii/set_play.cpp): two machines play random sets against each other over a link that loses and repeats
messages; both must agree on every stage, the score and the end. Texts and timers are checked against the PC client's."""
import ctypes as c,sys
from pathlib import Path
sys.path.insert(0,str(Path(__file__).parent/"host")); from build import dll
L=dll("set_play",r'''
#include "wii/set_play.h"
#include "wii/json.h"
using namespace wii;
static unsigned seed=1;
static unsigned rnd(unsigned n) { seed=seed*1664525u+1013904223u; return (seed>>8)%n; }
static SetPlay a[2]; static SetView v; static char out[256];
static GameTicket ticket(unsigned me,unsigned p0,unsigned p1,unsigned bestOf,unsigned bans,bool dsr,bool mk,bool every) {
    GameTicket t={}; t.localPort=Byte(me?p1:p0); t.count=2; t.alternates=true;
    t.player[p0].present=t.player[p1].present=true; copyText(t.player[p0].name,65,"Ann"); copyText(t.player[p1].name,65,"Bob");
    SetTicket& s=t.set; s.on=true; s.memberCount=1; s.firstGame=1; s.ports[0]=s.members[0][0]=Byte(p0); s.ports[1]=s.members[1][0]=Byte(p1);
    StageList st={},all={}; for(Byte x:DefaultStarters) st.add(x); for(Byte x:DefaultStages) all.add(x);
    rankedFormat(s.format,st,all,mk); s.format.bestOf=Byte(bestOf); s.format.bans=Byte(bans); s.format.dsr=dsr; s.format.everyGame=every;
    s.state.lastWinner=0xff; s.state.lastWinStage[0]=s.state.lastWinStage[1]=0xffff; return t;
}
// Returns games played, or -line on a disagreement.
EXPORT int playSet(unsigned s,int quits) {
    seed=s; const unsigned p0=rnd(4); unsigned p1=rnd(4); if(p1==p0) p1=(p0+1)%4;
    const unsigned port[2]={p0,p1},best=3+2*rnd(3),bans=rnd(4); const bool dsr=rnd(2),mk=rnd(2),every=rnd(5)==0;
    for(unsigned i=0;i<2;++i) { a[i].begin(ticket(i,p0,p1,best,bans,dsr,mk,every)); if(!a[i].on) return -1; }
    unsigned ms=rnd(0xffffffff),games=0,gone=0; GsMessage heard[2]={}; SetLock locks[2]={{false,0,0xff,0xff},{false,0,0xff,0xff}},seen[2]={{false,0,0xff,0xff},{false,0,0xff,0xff}};
    for(Byte game=1;game<60;++game) {
        if(a[0].over()!=a[1].over()) return -2;
        if(a[0].over()) return int(games);
        unsigned stage[2]={},asl[2]={}; bool done[2]={};
        for(unsigned turn=0;;++turn) {
            if(turn>6000) return -3;
            ms+=200;
            for(unsigned i=0;i<2;++i) {
                SetWorld w={}; w.ms=ms; w.random=rnd(1<<20); w.game=game; w.peer=heard[i];
                for(SetLock& l:w.lock) l={false,0,0xff,0xff};
                w.lock[port[i]]=locks[i]; w.lock[port[1-i]]=seen[i];
                a[i].view(w,v); if(!v.active) return -4;
                if(v.myTurn && v.toSss && rnd(4)==0) { const Byte k=rnd(6)?(v.selectable.count?v.selectable.id[rnd(v.selectable.count)]:0):Byte(rnd(256));
                    const bool ok=v.selectable.has(k); if(a[i].act(k,rnd(0x2000),w)!=ok) return -5; }
                else if(!v.myTurn && v.toSss && rnd(9)==0 && v.selectable.count && a[i].act(v.selectable.id[0],0,w)) return -6;
                if(v.mayLock && !(locks[i].ready && locks[i].game==game) && (v.timeUp || rnd(5)==0)) locks[i]={true,game,Byte(rnd(3)?rnd(0x10):0x18),0};
                if(rnd(3)) { a[i].publish(game,heard[1-i]); seen[1-i]=locks[i]; }
                w.lock[port[i]]=locks[i];            // the game always asks with its current lock-in
                done[i]=locks[i].ready && locks[i].game==game && seen[i].ready && seen[i].game==game && a[i].decide(w,stage[i],asl[i]);
            }
            if(done[0] && done[1]) break;
        }
        if(stage[0]!=stage[1]) return -7;
        if(asl[0]!=asl[1]) return -8;
        if(quits && rnd(5)==0 && gone<3) { ++gone; a[0].notCounted(); a[1].notCounted(); continue; }
        ++games;
        const Byte win=rnd(9)==0?0xfe:Byte(port[rnd(2)]);
        const int r0=a[0].result(win,stage[0]),r1=a[1].result(win,stage[1]);
        if(r0!=r1 || (win==0xfe?r0!=0xfe:r0!=(win==port[1]))) return -9;
        if(a[0].state.wins[0]!=a[1].state.wins[0] || a[0].state.wins[1]!=a[1].state.wins[1]) return -10;
        if(a[0].setGame(Byte(game+1))!=games+1) return -11;
    }
    return -12;
}
// One view for the texts: the set's game, the last winner (side), who locked in, the seconds gone.
static SetPlay one; static unsigned base;
EXPORT void begin(unsigned me,unsigned bestOf,unsigned bans,int mk) { one.begin(ticket(me,0,2,bestOf,bans,false,mk!=0,false)); base=1000; }
EXPORT void beginRanked() { begin(0,3,2,0); one.together=true; }
EXPORT int isStalled() { return one.stalled; }
EXPORT int won(unsigned port,unsigned stage) { return one.result(Byte(port),stage); }
EXPORT const char* text(unsigned game,int lock0,int kind0,int lock2,unsigned seconds,int peerCount,int* bits) {
    SetWorld w={}; w.ms=base+seconds*1000; w.game=Byte(game); for(SetLock& l:w.lock) l={false,0,0xff,0xff};
    if(lock0) w.lock[0]={true,Byte(game),Byte(kind0),Byte(kind0==0x29?0x29:1)};
    if(lock2) w.lock[2]={true,Byte(game),7,1};
    w.peer.game=Byte(game); w.peer.actions.count=Byte(peerCount); for(int i=0;i<peerCount;++i) w.peer.actions.stage[i]=DefaultStarters[i];
    one.view(w,v); *bits=v.active|v.myTurn<<1|v.toSss<<2|v.mayLock<<3|v.timeUp<<4|v.type<<8|v.count<<16|v.page.count<<24; return v.text; }
EXPORT int press(unsigned game,unsigned stage) { SetWorld w={}; w.ms=base; w.game=Byte(game); for(SetLock& l:w.lock) l={false,0,0xff,0xff}; w.lock[0]=w.lock[2]={true,Byte(game),7,1}; return one.act(Byte(stage),0,w); }
EXPORT const char* character(unsigned k) { return characterName(k); }
EXPORT int size() { return sizeof(SetPlay); }
''',["source/wii/set_play.cpp","source/wii/set_steps.cpp","source/wii/game_ticket.cpp","source/wii/rules.cpp","source/wii/json.cpp"])
L.text.restype=L.character.restype=c.c_char_p
n=40000; games=0
for s in range(1,n+1):
    r=L.playSet(s,s&1); assert r>0,(s,r); games+=r
print(f"PASS {n} random sets, {games} games: both machines agree on every stage, alternate, score and end")
b=c.c_int()
def t(*a): s=L.text(*a,c.byref(b)).decode(); return s,b.value
L.begin(0,3,1,0)
first,bits=t(1,0,0,0,0,0); assert first in("Strike 1 stage (30)","Opponent is striking (30)"),first; assert bits&1 and bits&4 and not bits&8 and bits>>24==15
assert L.won(0,1)==0                                     # Ann (P1, here) won game 1
assert t(2,0,0,0,0,0)[0]=="Press START to lock in (45)"; assert b.value&0xff==0b01011
assert t(2,1,7,0,5,0)[0]=="Bob is picking (45)"; assert not b.value&8
assert t(2,1,7,0,17,0)[0]=="Bob is picking (33)"
assert t(2,1,7,1,17,0)[0]=="Ban 1 stage (30)"; assert b.value&0xff==0b00111
assert L.press(2,200)==0 and L.press(2,1)==1; assert t(2,1,7,1,18,0)[0]=="Opponent is picking (30)"
L.begin(1,3,2,0); L.won(0,1)                             # Bob (P3, here) lost it
assert t(2,0,0,0,0,0)[0]=="Ann is picking, then you (45)"
assert t(2,1,0x18,0,0,0)[0]=="Your turn: Ann picked Meta Knight (45)"; assert b.value&0xff==0b01011
assert t(2,1,0x29,0,0,0)[0]=="Your turn: Ann picked Random (45)"
assert t(2,1,7,0,47,0)[0].endswith("(0)") and not b.value&16; t(2,1,7,0,48,0); assert b.value&16      # 45 s and 3 s of grace
assert t(2,1,7,1,48,0)[0]=="Opponent is banning (30)"; assert t(2,1,7,1,48,2)[0]=="Pick a stage (30)"
# Ranked's game 1: both choose at once, the opponent by name only
L.beginRanked(); assert t(1,0,0,0,0,0)[0]=="Opponent: Bob - Press START (45)" and b.value&0xff==0b01011 and b.value>>8&255==3
assert t(1,0,0,1,5,0)[0]=="Opponent: Bob - Press START (40)" and not b.value&16; t(1,0,0,1,48,0); assert b.value&16
assert t(1,1,7,0,50,0)[0]=="Opponent: Bob - Waiting (0)" and not b.value&8 and not L.isStalled()
t(1,1,7,0,64,0); assert L.isStalled()
L.beginRanked(); assert t(1,1,7,1,9,0)[0] in("Strike 1 stage (30)","Opponent is striking (30)")
L.won(0,1); assert t(2,0,0,0,9,0)[0]=="Press START to lock in (45)"          # later games as in any set
L.beginRanked(); t(1,1,7,1,0,0); L.won(0xfe,1); assert t(2,0,0,0,0,0)[0] in("Strike 1 stage (30)","Opponent is striking (30)")   # after a draw the characters stay
L.begin(0,3,1,0); L.won(0,1); L.won(0,2); assert t(3,0,0,0,0,0)==("Set complete",1|4<<8)
assert [L.character(k) for k in(0,0x10,0x12,0x18,0x2b,0x2c,0x32,0x35,255)]==[b"Mario",b"Ice Climbers",b"a character",b"Meta Knight",b"Sonic",b"a character",b"Roy",b"Knuckles",b"a character"]
print("PASS the PC client's texts, turns and timers; state",L.size(),"bytes")
