// Random sets, steps, presses, teams and endings through the desktop's SetFormat.cpp / GameSetup.cpp and through ours.
#include <cstdio>
#include <cstring>
#include <random>
#include "BrawlOnline/Online/SetFormat.h"
#include "BrawlOnline/Online/GameSetup.h"
namespace hers=Online::GameSetup;
#include "wii/set_steps.h"
std::mt19937 rng(11); int R(int a,int b) { return std::uniform_int_distribution<int>(a,b)(rng); }
#define CHECK(x) do { if(!(x)) { printf("MISMATCH %s line %d case %ld\n",#x,__LINE__,n); return 1; } } while(0)
static void lists(const std::vector<unsigned short>& a,wii::StageList& b) { b=wii::StageList{}; for(auto s:a) b.add(s); }
int main() {
    long n=0,decided=0,taken=0;
    for(;n<400000;++n) {
        hers::Format f; wii::Format g={};
        f.best_of=(int[]){0,1,3,5,7}[R(0,4)]; f.bans=R(0,3); f.dsr=R(0,1); f.strike_every_game=R(0,2)==0; f.first_striker_bits=rng(); f.mk_clause=R(0,3)==0;
        f.strikes.clear(); int struck=0; for(int i=R(1,5);i--;) { f.strikes.push_back(R(1,3)); struck+=f.strikes.back(); }
        while((int)f.starters.size()<struck+1+(R(0,9)==0)) { int s=R(1,40); if(R(0,20) && std::find(f.starters.begin(),f.starters.end(),s)!=f.starters.end()) continue; f.starters.push_back(s); }
        for(int i=R(0,9);i--;) f.counterpicks.push_back(R(1,40));
        g.bestOf=f.best_of; g.bans=f.bans; g.dsr=f.dsr; g.everyGame=f.strike_every_game; g.firstStriker=f.first_striker_bits; g.mkClause=f.mk_clause; for(auto s:f.strikes) g.strikes[g.strikeCount++]=s; lists(f.starters,g.starters); lists(f.counterpicks,g.counterpicks);
        CHECK(hers::CheckFormat(f).has_value()==(g.check()!=nullptr));
        hers::SetState a; wii::SetState b={}; for(int i=0;i<2;++i) { a.wins[i]=b.wins[i]=R(0,3); a.last_win_stage[i]=b.lastWinStage[i]=R(0,1)?R(1,40):0xffff; } a.last_winner=b.lastWinner=(int[]){0,1,0xfe,0xff}[R(0,3)];
        CHECK(hers::SetOver(f,a)==b.over(g));
        unsigned game=R(0,12); std::vector<u8> act[2]; wii::Actions mine[2]={}; for(int s=0;s<2;++s) for(int i=R(0,7);i--;) { int k=R(0,3)?(f.starters.size()&&R(0,1)?f.starters[R(0,f.starters.size()-1)]:f.counterpicks.empty()?R(1,40):f.counterpicks[R(0,f.counterpicks.size()-1)]):R(1,40); act[s].push_back(k); mine[s].stage[mine[s].count++]=k; }
        f.ics_clause=g.icsClause=R(0,1); f.mk_ics_strikes=g.mkIcsStrikes=R(0,1);
        std::array<std::vector<u8>,2> kinds; wii::Byte k2[2][2]; int members=R(1,2); for(int s=0;s<2;++s) for(int i=0;i<members;++i) { k2[s][i]=R(0,3)?R(0,40):R(0,1)?0x18:0x10; kinds[s].push_back(k2[s][i]); }
        auto pc=hers::CharacterClauses(f,kinds); auto wiiClauses=wii::characterClauses(g,k2,members);
        CHECK(pc.free_picker==wiiClauses.freePicker && pc.fd_side==wiiClauses.fdSide);
        auto e=hers::EvaluateSteps(f,a,game,{&act[0],&act[1]},pc); wii::Steps m; wii::evaluateSteps(g,b,game,mine,wiiClauses,m);
        CHECK(e.step_idx==m.step && e.stage==m.stage && e.striking==m.striking && e.steps.size()==m.stepCount && e.remaining.size()==m.remaining.count && (e.step_idx<0 || e.left==m.left));
        for(size_t i=0;i<e.remaining.size();++i) CHECK(e.remaining[i]==m.remaining.id[i]);
        for(size_t i=0;i<e.steps.size();++i) CHECK(e.steps[i].player==m.steps[i].player && (int)e.steps[i].type==m.steps[i].type && e.steps[i].count==m.steps[i].count && e.steps[i].seconds==m.steps[i].seconds);
        decided+=m.stage!=0xffff;
        std::array<int,4> side; signed char side2[4]; std::array<std::vector<hers::Press>,4> pr; wii::Presses pr2[4]={}; hers::SharedSteps h; wii::SharedSteps h2={};
        for(int p=0;p<4;++p) { side2[p]=side[p]=R(-1,1); for(int i=R(0,4);i--;) { u8 st=R(0,4),k=f.starters[R(0,f.starters.size()-1)]; pr[p].push_back({st,k}); pr2[p].press[pr2[p].count++]={st,k}; } }
        for(int round=0;round<2;++round) { auto d=hers::TakePresses(f,a,game,side,pr,h,pc); unsigned late=0; for(auto& x:d) late|=1u<<x.first; CHECK(late==wii::takePresses(g,b,game,side2,pr2,h2,wiiClauses));
            for(int s=0;s<2;++s) { CHECK(h.actions[s].size()==h2.actions[s].count); for(size_t i=0;i<h.actions[s].size();++i) CHECK(h.actions[s][i]==h2.actions[s].stage[i]); taken+=h2.actions[s].count; } for(int p=0;p<4;++p) CHECK(h.taken[p]==h2.taken[p]); }
        std::array<hers::Seat,4> seats{}; wii::Seat seats2[4]; for(int p=0;p<4;++p) { seats[p].present=seats2[p].present=R(0,3); seats[p].team=seats2[p].team=R(0,9)?R(0,2):R(0,1)?0xff:7; }
        bool on=R(0,3); auto t=hers::DecideTeams(on,seats); auto t2=wii::decideTeams(on,seats2); CHECK(t.teams==t2.teams && (int)t.error==t2.error); if(t2.error==0) for(int p=0;p<4;++p) CHECK(t.team[p]==t2.team[p]);
        std::array<hers::PortEnd,4> ends{}; wii::PortEnd ends2[4]={}; bool teams=R(0,1),score=R(0,2)==0; for(int p=0;p<4;++p) { auto& x=ends[p]; auto& y=ends2[p]; x.present=y.present=R(0,4); x.team=y.team=teams?R(0,2):0xff; x.stocks=y.stocks=R(-1,4); x.damage=y.damage=R(0,20)?R(0,3)*10.5f:R(0,1)?-1.f:1e9f; x.over_ledge_grabs=y.overLimit=R(0,3)==0; x.out=y.out=R(0,1)?0:R(1,4); x.score_place=y.scorePlace=score?R(1,4):0; }
        auto o=hers::DecideOutcome(teams,ends); auto o2=wii::decideOutcome(teams,ends2); CHECK(o.pickers==o2.pickers); if(o2.pickers) CHECK(o.winner==o2.winner); for(int p=0;p<4;++p) CHECK(o.place[p]==o2.place[p]);
        std::array<u16,4> picks; unsigned short picks2[4]; for(int p=0;p<4;++p) picks[p]=picks2[p]=R(0,1)?0xffff:R(1,40); unsigned bits=R(0,15); CHECK(hers::StagePickPort(bits,picks)==wii::stagePickPort(bits,picks2));
    }
    printf("PASS steps: %ld random sets agree with the PC client's code (%ld stages decided, %ld presses taken)\n",n,decided,taken);
}
