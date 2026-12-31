#include "wii/game_ticket.h"
namespace wii {
const Byte DefaultStages[15]={1,2,3,4,5,6,9,12,13,28,31,33,35,45,46};
const Byte DefaultStarters[5]={1,2,33,45,46};
namespace {
const char BadAnswer[]="Invalid response when getting mm status";
const char BadRules[]="Invalid rules from the server.";
void wipe(void* p,unsigned n) { for(unsigned i=0;i<n;++i) ((volatile Byte*)p)[i]=0; }
// srStageKind as the PC client takes it from a server (PeerData::ValidStageKind).
bool stage(long long s) { return s>0 && s<=127 && !(s>=38 && s<=40) && !(s>=52 && s<=54) && !(s>=56 && s<=63); }
void stages(const Json& list,StageList& out,unsigned most) {
    for(Json e=list.first();e && out.count<most;e=list.next(e)) {
        const int id=e.integer(0,65535,0);
        if(stage(id)) out.add(unsigned(id));
    }
}
bool ids(const Json& list,StageList& out,unsigned most) {     // a set's list: whole or refused
    if(!list.array() || list.size()>most) return false;
    for(Json e=list.first();e;e=list.next(e)) {
        const int id=e.integer(1,255,0);
        if(!id) return false;
        out.add(unsigned(id));
    }
    return true;
}
template<unsigned N> bool numbers(const Json& list,int lo,int hi,int (&out)[N]) {
    if(!list.array() || list.size()!=N) return false;
    unsigned i=0;
    for(Json e=list.first();e;e=list.next(e)) {
        long long v;
        if(!e.number(lo,hi,v)) return false;
        out[i++]=int(v);
    }
    return true;
}
bool readSet(const Json& o,SetTicket& t) {
    const Json every=o.at("strikeEveryGame"),dsr=o.at("dsr"),strikes=o.at("strikes");
    long long bestOf,bans,bits,game,last;
    if(!o.object() || !every.isFlag() || !dsr.isFlag() || !o.at("bestOf").number(0,255,bestOf) || !o.at("bans").number(0,255,bans) ||
       !o.at("firstStrikerBits").number(0,0xffffffffll,bits) || !o.at("game").number(1,99,game) ||
       !o.at("lastWinner").number(0,255,last) || (last>1 && last<254)) return false;
    int sides[2],wins[2],winStage[2];
    Format& f=t.format;
    if(!ids(o.at("starters"),f.starters,32) || !ids(o.at("counterpicks"),f.counterpicks,64) || !strikes.array() || strikes.size()>8 ||
       !numbers(o.at("sides"),0,3,sides) || sides[0]==sides[1] || !numbers(o.at("wins"),0,4,wins) ||
       !numbers(o.at("lastWinStage"),1,65535,winStage)) return false;
    for(Json e=strikes.first();e;e=strikes.next(e)) {
        const int n=e.integer(1,8,0);
        if(!n) return false;
        f.strikes[f.strikeCount++]=Byte(n);
    }
    f.bestOf=Byte(bestOf); f.bans=Byte(bans); f.dsr=dsr.flag(); f.everyGame=every.flag(); f.firstStriker=unsigned(bits);
    if((!f.bestOf && !f.everyGame) || f.check()) return false;
    t.firstGame=Byte(game);
    t.state.lastWinner=Byte(last);
    t.memberCount=1;
    for(unsigned i=0;i<2;++i) {
        if(winStage[i]!=65535 && winStage[i]>255) return false;
        t.state.wins[i]=Byte(wins[i]);
        t.state.lastWinStage[i]=(unsigned short)winStage[i];
        t.ports[i]=t.members[i][0]=Byte(sides[i]);
    }
    if(t.state.over(f)) return false;
    const Json members=o.at("members"),actions=o.at("actions");
    if(members && !members.null()) {
        if(members.size()!=2) return false;
        unsigned seen=0,side=0,size=0;
        for(Json list=members.first();list;list=members.next(list),++side) {
            const unsigned n=list.size();
            if(!list.array() || n<1 || n>2 || (side && n!=size)) return false;
            size=n;
            unsigned i=0;
            for(Json e=list.first();e;e=list.next(e)) {
                const int port=e.integer(0,3,-1);
                if(port<0 || (seen>>port&1)) return false;
                seen|=1u<<port;
                t.members[side][i++]=Byte(port);
            }
            if(t.members[side][0]!=t.ports[side]) return false;
        }
        t.memberCount=Byte(size);
    }
    if(actions && !actions.null()) {
        if(actions.size()!=2) return false;
        unsigned side=0;
        for(Json list=actions.first();list;list=actions.next(list),++side) {
            if(!list.array() || list.size()>64) return false;
            Actions& a=t.actions[side];
            for(Json e=list.first();e;e=list.next(e)) {
                const int id=e.integer(1,255,0);
                if(!id) return false;
                a.stage[a.count++]=Byte(id);
            }
        }
    }
    t.on=true;
    return true;
}
}
const char* Format::check() const {
    if(bestOf!=0 && bestOf!=1 && bestOf!=3 && bestOf!=5 && bestOf!=7) return "best of";
    if(bans>3) return "bans";
    if(!strikeCount || strikeCount>8) return "strikes";
    unsigned struck=0;
    for(unsigned i=0;i<strikeCount;++i) { if(!strikes[i] || strikes[i]>8) return "strikes"; struck+=strikes[i]; }
    if(starters.count!=struck+1) return "starters";
    if(bestOf>1 && counterpicks.count<unsigned(bans)+1+dsr) return "counterpicks";
    return nullptr;
}
void rankedFormat(Format& f,const StageList& starters,const StageList& counterpicks,bool mkClause) {
    wipe(&f,sizeof f);
    f.bestOf=3; f.bans=2; f.dsr=true; f.mkClause=mkClause;
    f.strikeCount=3; f.strikes[0]=1; f.strikes[1]=2; f.strikes[2]=1;
    if(starters.count==5) f.starters=starters;
    else for(Byte s:DefaultStarters) f.starters.add(s);
    if(counterpicks.count>=4) f.counterpicks=counterpicks;
    else for(Byte s:DefaultStages) f.counterpicks.add(s);
}
bool readEndpoint(const char* s,Endpoint& out) {
    unsigned ip=0;
    for(int part=0;part<4;++part) {
        unsigned v=0,n=0;
        while(*s>='0' && *s<='9' && n<4) { v=v*10+(*s++-'0'); ++n; }
        if(!n || v>255 || *s!=(part==3?':':'.')) return false;
        ++s;
        ip=ip<<8|v;
    }
    unsigned port=0,n=0;
    while(*s>='0' && *s<='9' && n<6) { port=port*10+(*s++-'0'); ++n; }
    if(!n || *s || port>65535) return false;
    out.ip=ip; out.port=(unsigned short)port;
    return out.valid();
}
unsigned punchToken(const char* match,unsigned port,const char* address) {
    unsigned h=2166136261u;
    for(;*match;++match) h=(h^Byte(*match))*16777619u;
    h=(h^'|')*16777619u;
    h=(h^('0'+port))*16777619u;
    h=(h^'|')*16777619u;
    for(;*address;++address) h=(h^Byte(*address))*16777619u;
    return h?h:1;
}
TicketAnswer readGameTicket(const char* bytes,unsigned n,SearchMode mode,const char* uid,GameTicket& t) {
    wipe(&t,sizeof t);
    t.mode=mode;
    Json o;
    const auto bad=[&](const char* why) { copyText(t.error,sizeof t.error,why); return TicketBad; };
    if(!parseJson(bytes,n,o) || !o.at("type").is("get-ticket-resp")) return bad(BadAnswer);
    o.at("error").text(t.error,sizeof t.error,true);
    if(t.error[0]) return TicketRefused;
    if(const Json other=o.at("playIn")) if(other.object()) {
        char name[65];
        other.at("name").text(name,sizeof name);
        Line(t.error,sizeof t.error).add("Opponent found in ").add(name[0]?name:"another game");
        return TicketRefused;
    }
    o.at("matchId").text(t.id,sizeof t.id);
    const Json players=o.at("players");
    if(!t.id[0] || players.size()<2 || players.size()>4) return bad(BadAnswer);
    char internet[4][64],lan[4][64];
    int local=-1;
    for(Json e=players.first();e;e=players.next(e)) {
        const int port=e.at("port").integer(1,4,0)-1;
        if(port<0 || t.player[port].present || e.at("isBot").flag()) return bad(BadAnswer);
        TicketPlayer& p=t.player[port];
        p.present=true;
        p.local=e.at("isLocalPlayer").flag();
        e.at("uid").text(p.uid,sizeof p.uid);
        e.at("displayName").text(p.name,sizeof p.name);
        e.at("connectCode").text(p.code,sizeof p.code);
        e.at("ipAddress").text(internet[port],sizeof internet[port]);
        e.at("ipAddressLan").text(lan[port],sizeof lan[port]);
        if(p.local) { if(local>=0) return bad(BadAnswer); local=port; }
        p.token=punchToken(t.id,unsigned(port)+1,internet[port]);
        ++t.count;
    }
    if(local<0 || !same(t.player[local].uid,uid)) return bad(BadAnswer);
    t.localPort=Byte(local);
    t.localToken=t.player[local].token;
    Endpoint ours={0,0};
    readEndpoint(internet[local],ours);
    for(unsigned i=0;i<4;++i) {
        TicketPlayer& p=t.player[i];
        if(!p.present || p.local) continue;
        if(same(p.uid,uid)) return bad(BadAnswer);
        // Two players behind one router reach each other inside it (Slippi's rule).
        Endpoint out={0,0},in={0,0};
        const bool outside=readEndpoint(internet[i],out),inside=lan[i][0] && readEndpoint(lan[i],in);
        if(outside && out.ip==ours.ip && inside) p.address=in;
        else if(outside) p.address=out;
        else return bad(BadAnswer);
#ifdef WII_LOCAL
        // Every instance is on this PC: a PC client names its network card's address as its LAN one.
        if(out.ip==0x7f000001 && !(inside && in.ip>>24==127)) p.address=out;    // 127.x as the LAN one: the bench's link simulator
#endif
    }
    t.host=o.at("isHost").flag();
    stages(o.at("stages"),t.stages,64);
    stages(o.at("starters"),t.starters,16);
    if(mode==SearchTwos) {
        const Json splits=o.at("splits");
        for(Json e=splits.first();e && t.splitCount<3;e=splits.next(e)) {
            int team[4];
            if(!numbers(e,0,1,team) || team[0]+team[1]+team[2]+team[3]!=2) continue;
            for(unsigned i=0;i<4;++i) t.splits[t.splitCount][i]=Byte(team[i]);
            ++t.splitCount;
        }
        if(!t.splitCount || t.count!=4) return bad(BadAnswer);
    }
    t.fromStages=o.at("pickFromStages").flag();
    t.alternates=o.at("alternateStages").flag();
    t.bans=Byte(o.at("bans").integer(0,3,0xff));
    t.anyonePicks=o.at("anyonePicks").flag();
    if(const char* why=readRules(o,t.rules)) return bad(why);
    const Json set=o.at("set");
    if(set && !set.null() && !readSet(set,t.set)) return bad(BadRules);
    t.set.format.mkClause=t.rules.brawl[2]!=0;
    t.set.format.icsClause=t.rules.icsFdClause!=0;
    t.set.format.mkIcsStrikes=o.at("mkIcsStrikes").flag();
    if(t.set.on) for(const auto& side:t.set.members)
        for(unsigned i=0;i<t.set.memberCount;++i) if(!t.player[side[i]].present) return bad(BadRules);
    return TicketMatched;
}
}
