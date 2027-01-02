#include "wii/set_play.h"
#include "wii/json.h"
namespace wii {
namespace {
enum : unsigned { Grace=3,Stalled=15,CharSeconds=45,TimerWinner=100,TimerLoser=101,TimerBoth=103,OverruledMs=2000 };
void wipe(void* p,unsigned n) { for(unsigned i=0;i<n;++i) ((volatile Byte*)p)[i]=0; }
bool sameActions(const Actions& a,const Actions& b) {
    if(a.count!=b.count) return false;
    for(unsigned i=0;i<a.count;++i) if(a.stage[i]!=b.stage[i]) return false;
    return true;
}
const char* const characters[]={"Mario","Donkey Kong","Link","Samus","Zero Suit Samus","Yoshi","Kirby","Fox","Pikachu","Luigi",
    "Captain Falcon","Ness","Bowser","Peach","Zelda","Sheik","Ice Climbers","Ice Climbers",nullptr,"Marth","Mr. Game & Watch","Falco",
    "Ganondorf","Wario","Meta Knight","Pit","Olimar","Lucas","Diddy Kong","Pokemon Trainer","Charizard","Pokemon Trainer","Squirtle",
    "Pokemon Trainer","Ivysaur","King Dedede","Lucario","Ike","R.O.B.","Jigglypuff","Toon Link","Wolf","Snake","Sonic"};
}
const char* characterName(unsigned kind) {
    if(kind==0x32) return "Roy";
    if(kind==0x33) return "Mewtwo";
    if(kind==0x35) return "Knuckles";
    const char* n=kind<sizeof characters/sizeof *characters?characters[kind]:nullptr;
    return n?n:"a character";
}
void SetPlay::callOther(const char* name) { copyText(names[1-local][0],sizeof names[0][0],name); }
void SetPlay::begin(const GameTicket& t,unsigned host) {
    wipe(this,sizeof *this);
    if(!t.set.on || t.set.memberCount<1 || t.set.memberCount>2 || t.localPort>3) return;
    count=t.set.memberCount; port=t.localPort; hostPort=Byte(host);
    unsigned bits=0;
    for(unsigned i=0;i<2;++i) for(unsigned k=0;k<count;++k) {
        const Byte p=k?t.set.members[i][k]:t.set.ports[i];
        if(p>3 || (bits>>p&1)) return;
        bits|=1u<<p; members[i][k]=p;
    }
    if(!(bits>>port&1)) return;
    format=t.set.format; state=t.set.state; firstGame=t.set.firstGame?t.set.firstGame:1;
    alternates=t.alternates;
    local=Byte(sideOf(port));
    for(unsigned i=0;i<2;++i) {
        ports[i]=t.set.ports[i]; seed[i]=t.set.actions[i];
        for(unsigned k=0;k<count;++k) copyText(names[i][k],sizeof names[i][k],t.player[members[i][k]].name);
    }
    on=true;
}
unsigned SetPlay::sideOf(unsigned p) const {
    for(unsigned k=0;k<count;++k) if(members[1][k]==p) return 1;
    return 0;
}
void SetPlay::sideNames(unsigned side,char (&out)[140]) const {
    Line l(out,sizeof out);
    for(unsigned k=0;k<count;++k) if(!names[side][k][0]) return;
    l.add(names[side][0]);
    if(count>1) l.add(" & ").add(names[side][1]);
}
void SetPlay::enter(Byte game) {
    if(actGame==game) return;
    actGame=game;
    mine=game==1 && count<2?seed[local]:Actions{};
    pickAsl=0;
    presses.count=0; answered=0; overruled=false;
}
// Sides of two: the session's host decides between the teammates (SetFormat.h TakePresses).
void SetPlay::take(const SetWorld& w,Clauses clauses) {
    if(count<2 || port!=hostPort) return;
    if(hostGame!=w.game) {
        hostGame=w.game;
        shared=SharedSteps{};
        if(w.game==1) for(unsigned i=0;i<2;++i) shared.actions[i]=seed[i];
    }
    if(clauses.freePicker==-2) return;
    static Presses all[4];                    // off the game thread's stack
    signed char side[4]={-1,-1,-1,-1};
    for(unsigned p=0;p<4;++p) {
        all[p].count=0;
        const TeamSteps* t=w.team[p];
        if(p==port) { if(actGame==w.game) all[p]=presses; }
        else if(t && t->game==w.game) all[p]=t->presses;
    }
    for(unsigned i=0;i<2;++i) for(unsigned k=0;k<count;++k) side[members[i][k]]=(signed char)i;
    if(takePresses(format,state,unsigned(firstGame-1+w.game),side,all,shared,clauses)>>port&1) { overruled=true; overruledAt=w.ms; }
}
void SetPlay::shown(const SetWorld& w,Clauses clauses,Actions (&out)[2]) {
    take(w,clauses);
    lists(w,out);
    if(count<2 || port==hostPort || actGame!=w.game) return;
    const TeamSteps* h=w.team[hostPort&3];
    unsigned taken=h && h->fromHost && h->game==w.game?h->host.taken[port]:0;
    if(taken>presses.count) taken=presses.count;
    for(;answered<taken;++answered) {
        bool played=false;
        for(unsigned i=0;i<out[local].count;++i) played=played || out[local].stage[i]==presses.press[answered].stage;
        if(!played) { overruled=true; overruledAt=w.ms; }
    }
    for(unsigned i=taken;i<presses.count;++i) applyPress(format,state,unsigned(firstGame-1+w.game),local,presses.press[i],out,clauses);
}
void SetPlay::lists(const SetWorld& w,Actions (&out)[2]) const {
    if(count>1) {
        const TeamSteps* h=w.team[hostPort&3];
        const bool own=port==hostPort;
        for(unsigned side=0;side<2;++side) {
            out[side]=own?(hostGame==w.game?shared.actions[side]:Actions{}):h && h->fromHost && h->game==w.game?h->host.actions[side]:Actions{};
            if(w.game==1 && seed[side].count>out[side].count) out[side]=seed[side];
        }
        return;
    }
    for(unsigned side=0;side<2;++side) {
        out[side]=side==local?(actGame==w.game?mine:Actions{}):(w.peer.game==w.game?w.peer.actions:Actions{});
        if(w.game==1 && seed[side].count>out[side].count) out[side]=seed[side];
    }
}
Clauses SetPlay::gameClauses(const SetWorld& w) const {
    if(!format.mkClause && !format.icsClause) return -1;
    Byte kinds[2][2]={};
    for(unsigned side=0;side<2;++side) for(unsigned k=0;k<count;++k) {
        const SetLock& l=w.lock[members[side][k]];
        const bool now=l.ready && l.game==w.game,kept=state.lastWinner==0xfe && l.game+1==w.game;
        if(l.kind==0xff || (!now && !kept)) return -2;
        kinds[side][k]=l.kind;
    }
    return characterClauses(format,kinds,count);
}
bool SetPlay::locked(unsigned side,const SetWorld& w) const {
    for(unsigned k=0;k<count;++k) {
        const SetLock& l=w.lock[members[side][k]];
        if(!l.ready || l.game!=w.game || l.kind==0xff) return false;
    }
    return true;
}
bool SetPlay::charsPending(const SetWorld& w) const {
    if(locked(0,w) && locked(1,w)) return false;
    if(together && firstGame-1+w.game==1) return true;
    // After a game with a winner: the winner's character first, then the loser's.
    return !format.everyGame && firstGame-1+w.game>1 && state.lastWinner<=1;
}
unsigned SetPlay::elapsed(const SetWorld& w,unsigned step) {
    if(timerGame!=w.game || timerStep!=step) { timerGame=w.game; timerStep=Byte(step); timerStart=w.ms; }
    return (w.ms-timerStart)/1000;
}
unsigned SetPlay::shownSeconds(unsigned seconds,unsigned gone,bool own) {
    if(!own && gone>seconds+Grace+Stalled) stalled=true;
    return gone>=seconds?0:seconds-gone;
}
void SetPlay::view(const SetWorld& w,SetView& v) {
    v=SetView{};
    v.mayLock=true;
    if(!on || w.playing) return;
    enter(w.game);
    v.active=true;
    const auto left=[&](unsigned seconds,unsigned gone) { v.seconds=Byte(shownSeconds(seconds,gone,v.myTurn)); };
    const auto line=[&](const char* a,const char* b="",const char* c="",const char* d="") {
        Line(v.text,sizeof v.text).add(a).add(b).add(c).add(d).add(" (").num(v.seconds).add(")");
    };
    if(state.over(format)) { v.type=StepDone; v.mayLock=false; copyText(v.text,sizeof v.text,"Set complete"); return; }
    if(charsPending(w) && firstGame-1+w.game==1) {
        // Ranked's game 1: the opponent's name, never their character; both choose at once.
        const bool turn=!locked(local,w);
        const unsigned gone=elapsed(w,TimerBoth);
        v.type=StepChar; v.myTurn=v.mayLock=turn;
        left(CharSeconds,gone);
        v.timeUp=turn && gone>=CharSeconds+Grace;
        char who[140];
        sideNames(1-local,who);
        line(*who?"Opponent: ":"Opponent found",who,turn?" - Press START":" - Waiting");
        return;
    }
    if(charsPending(w)) {
        const unsigned winner=state.lastWinner;
        const bool first=locked(winner,w),turn=(winner==local)!=first;
        const unsigned gone=elapsed(w,first?TimerLoser:TimerWinner);
        v.type=StepChar; v.myTurn=v.mayLock=turn;
        left(CharSeconds,gone);
        v.timeUp=turn && gone>=CharSeconds+Grace;
        char who[140];
        sideNames(turn?winner:first?1-winner:winner,who);
        const SetLock& l=w.lock[ports[winner]];
        if(turn && winner==local) line("Press START to lock in");
        else if(turn && count>1) line("Your turn: they locked in");
        else if(turn) line("Your turn: ",*who?who:"they"," picked ",l.css==0x29?"Random":characterName(l.kind));
        else line(*who?who:count>1?"Opponents":"Opponent",count>1?" are picking":" is picking",first?"":", then you");
        return;
    }
    const Clauses clauses=gameClauses(w);
    if(clauses.freePicker==-2) {
        const SetLock& own=w.lock[port];
        v.type=StepChar; v.myTurn=v.mayLock=!(own.ready && own.game==w.game && own.kind!=0xff);
        copyText(v.text,sizeof v.text,v.myTurn?"Press START to lock in":count>1?"Waiting on opponents":"Waiting on opponent");
        return;
    }
    Actions made[2];
    Steps e;
    shown(w,clauses,made);
    evaluateSteps(format,state,unsigned(firstGame-1+w.game),made,clauses,e);
    const bool decides=e.step>=0 && (count>1?port==hostPort:e.steps[e.step].player==local);
    Actions& list=count>1?shared.actions[decides?e.steps[e.step].player&1:0]:mine;
    if(decides && elapsed(w,unsigned(e.step))>=unsigned(e.steps[e.step].seconds)+Grace &&
       e.remaining.count && list.count<sizeof list.stage) {
        // Out of time: one of the stages left, drawn here and told to the other player as ours (sides of two: by the host).
        list.stage[list.count++]=e.remaining.id[w.random%e.remaining.count];
        shown(w,clauses,made);
        evaluateSteps(format,state,unsigned(firstGame-1+w.game),made,clauses,e);
    }
    v.selectable=e.remaining;
    for(unsigned i=0;i<format.counterpicks.count;++i) v.page.add(format.counterpicks.id[i]);
    for(unsigned i=0;i<format.starters.count;++i) v.page.add(format.starters.id[i]);
    if(e.step<0) { v.type=StepDone; v.timeUp=true; return; }
    const StepInfo& s=e.steps[e.step];
    v.type=s.type; v.myTurn=s.player==local; v.count=e.left; v.toSss=true; v.mayLock=false;
    left(s.seconds,elapsed(w,unsigned(e.step)));
    if(overruled && w.ms-overruledAt<OverruledMs) line("Partner was first");
    else if(s.type==StepPick) line(v.myTurn?"Pick a stage":count>1?"Opponents are picking":"Opponent is picking");
    else if(!v.myTurn) line(count>1?"Opponents are ":"Opponent is ",e.striking?"striking":"banning");
    else {
        char n[8];
        Line(n,sizeof n).num(e.left);
        line(e.striking?"Strike ":"Ban ",n,e.left==1?" stage":" stages");
    }
}
bool SetPlay::act(Byte stage,unsigned asl,const SetWorld& w) {
    if(!on || w.playing || state.over(format) || charsPending(w)) return false;
    const Clauses clauses=gameClauses(w);
    if(clauses.freePicker==-2) return false;
    enter(w.game);
    Actions made[2];
    Steps e;
    shown(w,clauses,made);
    evaluateSteps(format,state,unsigned(firstGame-1+w.game),made,clauses,e);
    if(e.step<0 || e.steps[e.step].player!=local || !e.remaining.has(stage) || (count>1?presses.count:mine.count)>=sizeof mine.stage) return false;
    if(e.steps[e.step].type==StepPick) pickAsl=asl&128?asl&255:asl&0x1fff;
    if(count>1) {
        presses.press[presses.count++]={Byte(e.step),stage};    // counts once the host's machine takes it, the host's own now
        take(w,clauses);
    } else mine.stage[mine.count++]=stage;
    return true;
}
bool SetPlay::decide(const SetWorld& w,unsigned& stage,unsigned& asl) {
    if(!on || state.over(format)) return false;
    const Clauses clauses=gameClauses(w);
    if(clauses.freePicker==-2) return false;
    Actions made[2];
    Steps e;
    take(w,clauses);
    lists(w,made);
    evaluateSteps(format,state,unsigned(firstGame-1+w.game),made,clauses,e);
    if(e.step>=0 || e.stage==0xffff) return false;
    stage=e.stage; asl=0;
    if(count>1) { if(alternates) asl=pickAlternate(w,e); return true; }
    if(alternates) for(int i=e.stepCount-1;i>=0;--i) if(e.steps[i].type==StepPick) {
        if(e.steps[i].player==local) asl=actGame==w.game?pickAsl:0;
        else if(w.peer.game==w.game) asl=w.peer.asl&128?w.peer.asl:unsigned(w.peer.asl)|unsigned(w.peer.aslHigh&31)<<8;
        break;
    }
    return true;
}
// The buttons of the teammate whose press of the pick the host took.
unsigned SetPlay::pickAlternate(const SetWorld& w,const Steps& e) const {
    for(int i=e.stepCount-1;i>=0;--i) if(e.steps[i].type==StepPick) {
        for(unsigned k=0;k<count;++k) {
            const unsigned p=members[e.steps[i].player&1][k];
            const TeamSteps* t=p==port?nullptr:w.team[p];
            const Presses* made=p==port?(actGame==w.game?&presses:nullptr):t && t->game==w.game?&t->presses:nullptr;
            for(unsigned j=0;made && j<made->count;++j) if(made->press[j].step==i && made->press[j].stage==e.stage)
                return p==port?pickAsl:t->asl&128?t->asl:unsigned(t->asl)|unsigned(t->aslHigh&31)<<8;
        }
        break;
    }
    return 0;
}
void SetPlay::publish(Byte game,TeamSteps& m) const {
    m=TeamSteps{};
    if(!teams()) return;
    m.game=game;
    if(actGame==game) { m.presses=presses; m.asl=Byte(pickAsl); m.aslHigh=pickAsl&128?0:Byte(pickAsl>>8); }
    m.fromHost=port==hostPort && hostGame==game;
    if(m.fromHost) m.host=shared;
}
void SetPlay::publish(Byte game,GsMessage& m) const {
    m=GsMessage{};
    if(!on || count>1) return;
    m.game=game;
    if(actGame!=game) return;
    m.actions=mine; m.asl=Byte(pickAsl); m.aslHigh=pickAsl&128?0:Byte(pickAsl>>8);
}
int SetPlay::result(Byte winner,unsigned stage) {
    if(!on) return -1;
    int side=winner==0xfe?0xfe:-1;
    for(unsigned i=0;i<2;++i) for(unsigned k=0;k<count;++k) if(winner==members[i][k]) side=int(i);
    state.lastWinner=side<0?0xff:Byte(side);
    if(side==0 || side==1) { ++state.wins[side]; state.lastWinStage[side]=(unsigned short)stage; }
    return side;
}
bool SetPlay::takeReport(const SetWorld& w,StepReport64& r) {
    if(!on || state.over(format)) return false;
    r=StepReport64{};
    r.game=setGame(w.game); r.started=w.playing;
    take(w,gameClauses(w));
    lists(w,r.actions);
    if(reported && last.game==r.game && last.started==r.started && sameActions(last.actions[0],r.actions[0]) &&
       sameActions(last.actions[1],r.actions[1])) return false;
    last=r; reported=true;
    return true;
}
}
