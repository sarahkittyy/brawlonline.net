#include "wii/set_steps.h"
namespace wii {
namespace {
bool has(const Actions& a,unsigned stage) { for(unsigned i=0;i<a.count;++i) if(a.stage[i]==stage) return true; return false; }
void remove(StageList& l,unsigned stage) {
    unsigned n=0;
    for(unsigned i=0;i<l.count;++i) if(l.id[i]!=stage) l.id[n++]=l.id[i];
    l.count=Byte(n);
}
}
void evaluateSteps(const Format& f,const SetState& set,unsigned game,const Actions (&actions)[2],Clauses clauses,Steps& e) {
    e=Steps{};
    e.step=-1; e.stage=0xffff;
    const int freePicker=clauses.freePicker;
    const bool free=freePicker==0 || freePicker==1;
    e.striking=!free && (game<=1 || set.lastWinner>1 || f.everyGame);
    const auto step=[&](unsigned player,StepType type,unsigned count,unsigned seconds) {
        if(e.stepCount<8) e.steps[e.stepCount++]={Byte(player),type,Byte(count),Byte(seconds)};
    };
    unsigned loser=0;
    if(free) step(unsigned(freePicker),StepPick,1,30);
    else if(!e.striking) {
        loser=1-set.lastWinner;
        if(f.bans) step(set.lastWinner,StepStrike,f.bans,30);
        step(loser,StepPick,1,30);
    } else {
        const unsigned first=f.firstStriker>>((game?game-1:0)%32)&1;
        for(unsigned i=0;i<f.strikeCount;++i)
            step(i%2?1-first:first,StepStrike,f.strikes[i],i+1u==f.strikeCount && f.strikes[i]==1?10:30);
    }
    const bool dsr=!e.striking && !free && f.dsr && set.wins[loser];
    const auto offer=[&](const StageList& l) {
        for(unsigned i=0;i<l.count;++i) if(!(dsr && l.id[i]==set.lastWinStage[loser])) e.remaining.add(l.id[i]);
    };
    if(free) { offer(f.counterpicks); offer(f.starters); }
    else offer(e.striking?f.starters:f.counterpicks);
    // Charge FD to this side's first strike or ban only if still offered after DSR.
    constexpr Byte FinalDestination=0x02;
    if(!free && clauses.fdSide>=0 && e.remaining.has(FinalDestination)) {
        remove(e.remaining,FinalDestination);
        for(unsigned i=0;i<e.stepCount;++i) {
            StepInfo& s=e.steps[i];
            if(s.player!=clauses.fdSide || s.type!=StepStrike) continue;
            if(!--s.count) {
                --e.stepCount;
                for(;i<e.stepCount;++i) e.steps[i]=e.steps[i+1];
            }
            break;
        }
    }
    unsigned at[2]={0,0};
    for(unsigned i=0;i<e.stepCount;++i) {
        const StepInfo& s=e.steps[i];
        const Actions& list=actions[s.player];
        unsigned need=s.count;
        while(need && at[s.player]<list.count) {
            const unsigned stage=list.stage[at[s.player]++];
            if(!e.remaining.has(stage)) continue;
            if(s.type==StepPick) e.stage=(unsigned short)stage;
            else remove(e.remaining,stage);
            --need;
        }
        if(need) { e.step=(signed char)i; e.left=Byte(need); return; }
    }
    if(e.striking && e.remaining.count) e.stage=e.remaining.id[0];
}
Clauses characterClauses(const Format& f,const Byte (&kinds)[2][2],unsigned members) {
    bool mk[2]={},ics[2]={};
    for(unsigned s=0;s<2;++s) for(unsigned i=0;i<members && i<2;++i) {
        mk[s]|=kinds[s][i]==0x18;
        ics[s]|=kinds[s][i]==0x10;
    }
    if(mk[0]!=mk[1]) {
        const int picker=mk[0]?1:0;
        if(f.icsClause && ics[picker]) {
            if(f.mkIcsStrikes) return {};
        } else if(f.mkClause) return Clauses(picker);
    }
    if(f.icsClause && ics[0]!=ics[1]) return Clauses(-1,ics[0]?0:1);
    return {};
}
bool applyPress(const Format& f,const SetState& set,unsigned game,unsigned side,Press p,Actions (&lists)[2],Clauses clauses) {
    Steps e;
    evaluateSteps(f,set,game,lists,clauses,e);
    if(e.step<0 || e.step!=p.step || e.steps[e.step].player!=side || !e.remaining.has(p.stage) || lists[side].count>=64) return false;
    lists[side].stage[lists[side].count++]=p.stage;
    return true;
}
unsigned takePresses(const Format& f,const SetState& set,unsigned game,const signed char (&sideOfPort)[4],
                     const Presses (&presses)[4],SharedSteps& host,Clauses clauses) {
    unsigned late=0;
    for(bool any=true;any;) {
        any=false;
        for(unsigned port=0;port<4;++port) {
            if(host.taken[port]>=presses[port].count) continue;
            const Press p=presses[port].press[host.taken[port]++];
            any=true;
            const int side=sideOfPort[port];
            if(side<0 || side>1 || !applyPress(f,set,game,unsigned(side),p,host.actions,clauses)) late|=1u<<port;
        }
    }
    return late;
}
TeamSetup decideTeams(bool on,const Seat (&seats)[4]) {
    TeamSetup t={false,SetupOk,{NoTeam,NoTeam,NoTeam,NoTeam}};
    unsigned present=0;
    for(const Seat& s:seats) present+=s.present;
    if(present<2) { t.error=SetupFewPlayers; return t; }
    if(!on || present==2) return t;
    Byte first=NoTeam;
    bool two=false;
    for(unsigned i=0;i<4;++i) {
        if(!seats[i].present) continue;
        if(seats[i].team>2) { t.error=SetupNoTeam; return t; }
        if(first==NoTeam) first=seats[i].team;
        else if(seats[i].team!=first) two=true;
        t.team[i]=seats[i].team;
    }
    if(!two) { t.error=SetupSameTeam; for(Byte& x:t.team) x=NoTeam; return t; }
    t.teams=true;
    return t;
}
Outcome decideDuel(unsigned a,unsigned b,const PortEnd (&ports)[4]) {
    const PortEnd &x=ports[a],&y=ports[b];
    const bool limit=x.overLimit!=y.overLimit;
    const bool score=x.scorePlace && y.scorePlace && x.scorePlace!=y.scorePlace;
    const bool first=limit?!x.overLimit:score?x.scorePlace<y.scorePlace:
        x.stocks!=y.stocks?x.stocks>y.stocks:x.damage<y.damage;
    const bool draw=!limit && !score && x.stocks==y.stocks && (x.stocks<=0 || x.damage==y.damage);
    Outcome o={};
    o.winner=draw?0xfe:Byte(first?a:b);
    o.pickers=Byte(draw?(1u<<a|1u<<b):1u<<(first?b:a));
    o.place[a]=o.place[b]=1;
    if(!draw) o.place[first?b:a]=2;
    return o;
}
Outcome decideOutcome(bool teams,const PortEnd (&ports)[4]) {
    struct Side { unsigned ports; bool in,over; int stocks; double damage; Byte lastOut,score; } sides[4]={};
    int sideOf[4]={-1,-1,-1,-1},n=0;
    for(int i=0;i<4;++i) {
        const PortEnd& p=ports[i];
        if(!p.present) continue;
        int s=-1;
        if(teams && p.team<3) for(int j=0;j<i;++j) if(ports[j].present && sideOf[j]>=0 && ports[j].team==p.team) s=sideOf[j];
        if(s<0) s=n++;
        sideOf[i]=s;
        Side& side=sides[s];
        side.ports|=1u<<i;
        side.over|=p.overLimit;
        if(!p.out) {
            side.in=true;
            side.stocks+=p.stocks>0?p.stocks:0;
            side.damage+=p.damage>=0 && p.damage<100000.f?double(p.damage):100000.0;
            if(p.scorePlace && (!side.score || p.scorePlace<side.score)) side.score=p.scorePlace;
        }
        if(p.out>side.lastOut) side.lastOut=p.out;
    }
    Outcome o={};
    if(!n) { o.winner=0xfe; return o; }
    const auto compare=[](const Side& a,const Side& b) {       // below 0: a is the better one
        if(a.in!=b.in) return a.in?-1:1;
        if(!a.in) return a.lastOut==b.lastOut?0:a.lastOut>b.lastOut?-1:1;
        if(a.over!=b.over) return a.over?1:-1;
        if(a.score && b.score) {
            if(a.score!=b.score) return a.score<b.score?-1:1;
            return a.stocks==b.stocks?0:a.stocks>b.stocks?-1:1;
        }
        if(a.stocks!=b.stocks) return a.stocks>b.stocks?-1:1;
        return a.damage==b.damage?0:a.damage<b.damage?-1:1;
    };
    Byte place[4]={},worst=0;
    int firsts=0,first=0;
    for(int s=0;s<n;++s) {
        int better=0;
        for(int t=0;t<n;++t) better+=compare(sides[t],sides[s])<0;
        place[s]=Byte(better+1);
        if(place[s]>worst) worst=place[s];
        if(place[s]==1) { ++firsts; first=s; }
    }
    const auto lowest=[](unsigned bits) { unsigned i=0; while(i<3 && !(bits>>i&1)) ++i; return i; };
    o.winner=firsts==1?Byte(lowest(sides[first].ports)):0xfe;
    for(int i=0;i<4;++i) o.place[i]=sideOf[i]>=0?place[sideOf[i]]:0;
    unsigned losers=0;
    for(int s=0;s<n;++s) {
        if(worst==1) o.pickers|=Byte(1u<<lowest(sides[s].ports));
        else if(place[s]==worst) losers|=sides[s].ports;
    }
    if(worst!=1) o.pickers=Byte(1u<<lowest(losers));
    return o;
}
int stagePickPort(unsigned pickers,const unsigned short (&picks)[4]) {
    for(int i=0;i<4;++i) if((pickers>>i&1) && picks[i]!=0xffff) return i;
    return -1;
}
}
