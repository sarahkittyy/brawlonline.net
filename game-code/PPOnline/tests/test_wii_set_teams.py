"""Best-of sets of two against two (source/wii/set_play.cpp): four machines, either teammate presses, the host's machine decides. The state
messages are lost and late; at the end of the steps all four must show the same stage, and the score and reports must agree."""
import ctypes as c,sys
from pathlib import Path
sys.path.insert(0,str(Path(__file__).parent/"host")); from build import dll
L=dll("set_teams",r"""
#include "wii/set_play.h"
#include "wii/json.h"
using namespace wii;
static unsigned seed=1; static unsigned rnd(unsigned n) { seed=seed*1664525u+1013904223u; return (seed>>8)%n; }
static SetPlay a[4]; static TeamSteps heard[4][4],sent; static SetView v; static unsigned first_,auto_,both; static StepReport64 rep[4];
EXPORT unsigned overruledSeen() { return first_; } EXPORT unsigned pressedBoth() { return both; }
EXPORT int playSet(unsigned s) {
    seed=s; Byte order[4]={0,1,2,3}; for(unsigned i=3;i;--i) { const unsigned j=rnd(i+1); const Byte x=order[i]; order[i]=order[j]; order[j]=x; }
    GameTicket t={}; t.count=4; t.alternates=true; const char* const n[]={"Ann","Bob","Cid","Dee"}; for(unsigned i=0;i<4;++i) { t.player[i].present=true; copyText(t.player[i].name,65,n[i]); }
    SetTicket& k=t.set; k.on=true; k.memberCount=2; k.firstGame=1; for(unsigned side=0;side<2;++side) for(unsigned m=0;m<2;++m) k.members[side][m]=order[2*side+m]; for(unsigned side=0;side<2;++side) k.ports[side]=k.members[side][0];
    StageList st={},all={}; for(Byte x:DefaultStarters) st.add(x); for(Byte x:DefaultStages) all.add(x);
    rankedFormat(k.format,st,all,rnd(2)); k.format.bestOf=Byte(3+2*rnd(3)); k.format.bans=Byte(rnd(4)); k.format.dsr=rnd(2); k.format.everyGame=rnd(5)==0;
    k.state.lastWinner=0xff; k.state.lastWinStage[0]=k.state.lastWinStage[1]=0xffff;
    const unsigned host=rnd(4),loss=rnd(4),slow=rnd(40)==0; for(unsigned i=0;i<4;++i) { t.localPort=Byte(i); a[i].begin(t,host); if(!a[i].on || !a[i].teams()) return -1; }
    for(auto& r:heard) for(auto& h:r) h=TeamSteps{}; unsigned ms=rnd(0xffffffff),games=0; SetLock lock[4]; for(auto& l:lock) l={false,0,0xff,0xff};
    for(Byte game=1;game<60;++game) {
        for(unsigned i=1;i<4;++i) if(a[i].over()!=a[0].over()) return -2;
        if(a[0].over()) return int(games);
        unsigned stage[4]={},asl[4]={},settled=0;
        for(unsigned turn=0;;++turn) {
            if(turn>60000) return -3;
            ms+=slow?1000:50; unsigned done=0;
            for(unsigned i=0;i<4;++i) {
                SetWorld w={}; w.ms=ms; w.random=rnd(1<<20); w.game=game; for(unsigned p=0;p<4;++p) { w.lock[p]=lock[p]; if(p!=i) w.team[p]=&heard[i][p]; }
                a[i].view(w,v); if(!v.active) return -4; if(same(v.text,"Partner was first (0)") || (v.text[0]=='P' && v.text[1]=='a')) ++first_;
                if(v.myTurn && v.toSss && !slow && rnd(9)==0 && v.selectable.count) { const Byte x=v.selectable.id[rnd(v.selectable.count)]; if(!a[i].act(x,rnd(0x2000),w)) return -5; }
                else if(!v.myTurn && v.toSss && rnd(30)==0 && v.selectable.count && a[i].act(v.selectable.id[0],0,w)) return -6;
                if(v.mayLock && !(lock[i].ready && lock[i].game==game) && rnd(5)==0) lock[i]={true,game,Byte(rnd(3)?rnd(0x10):0x18),0};
                a[i].publish(game,sent); for(unsigned p=0;p<4;++p) if(p!=i && rnd(10)>=loss) heard[p][i]=sent;
                w.lock[i]=lock[i]; bool ready=true; for(auto& l:lock) ready=ready && l.ready && l.game==game;
                if(ready && a[i].decide(w,stage[i],asl[i])) ++done;
            }
            settled=done==4?settled+1:0; if(settled>=40) break;           // everyone has heard everything by now
        }
        for(unsigned i=1;i<4;++i) { if(stage[i]!=stage[0]) return -7; if(asl[i]!=asl[0]) return -8; }
        for(unsigned i=0;i<4;++i) { SetWorld w={}; w.ms=ms; w.game=game; w.playing=true; for(unsigned p=0;p<4;++p) { w.lock[p]=lock[p]; if(p!=i) w.team[p]=&heard[i][p]; } if(!a[i].takeReport(w,rep[i])) return -9;
            for(unsigned x=0;x<2;++x) { if(rep[i].actions[x].count!=rep[0].actions[x].count) return -10; for(unsigned y=0;y<rep[0].actions[x].count;++y) if(rep[i].actions[x].stage[y]!=rep[0].actions[x].stage[y]) return -10; } if(a[i].takeReport(w,rep[i])) return -11; }
        ++games; const Byte win=rnd(9)==0?0xfe:Byte(rnd(4)); int want=0xfe; if(win<4) want=win==order[2] || win==order[3];
        for(unsigned i=0;i<4;++i) if(a[i].result(win,stage[0])!=want) return -12;
    }
    return -13;
}
""",["source/wii/"+f+".cpp" for f in("set_play","set_steps","json","game_ticket","rules")])
games=0
for s in range(1,6001):
    v=L.playSet(s); assert v>0,(v,s); games+=v
assert L.overruledSeen()>0
print("PASS 6000 random sets of two teams,",games,"games: the same stage, alternate, reports and score on four machines;",L.overruledSeen(),"views said Partner was first")
