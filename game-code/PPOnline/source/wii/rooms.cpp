#include "wii/build_info.h"
#include "wii/rooms.h"
#include "wii/mm.h"
namespace wii {
Rooms64 rooms;
namespace {
using Byte=unsigned char;
const char Alphabet[]="BCDFGHJKLMNPQRSTVWXZ";
const char TextNoServer[]="Can't reach the server.";
const char TextLost[]="Lost the connection to the server.";
const char TextElsewhere[]="Signed in from another game.";      // mm: SIGNED_IN_ELSEWHERE
const char TextPlayersLost[]="Lost the connection to the other players.";
const char* const choices[]={"loser-picks","strike","random","loser-picks-list","anyone-picks"};
void wipe(void* p,unsigned n) { for(unsigned i=0;i<n;++i) ((volatile Byte*)p)[i]=0; }
bool due(unsigned ms,unsigned at) { return int(ms-at)>=0; }
bool letters(const char* s,unsigned n,char* out) {
    unsigned i=0;
    for(;s[i];++i) {
        char c=s[i];
        if(c>='a' && c<='z') c=char(c-32);
        const char* a=Alphabet;
        while(*a && *a!=c) ++a;
        if(i>=n || !*a) { out[0]=0; return false; }
        out[i]=c;
    }
    out[i]=0;
    return i==n;
}
// A member that must be there as text.
bool text(const Json& o,const char* key,char* out,unsigned cap) {
    const Json v=o.at(key);
    if(!v.string()) { out[0]=0; return false; }
    v.text(out,cap);
    return true;
}
bool code(const Json& o,const char* key,char* out,unsigned n) {
    char raw[33];
    out[0]=0;
    return text(o,key,raw,sizeof raw) && letters(raw,n,out);
}
void stageMask(const Json& list,Byte* mask) {
    for(Json e=list.first();e;e=list.next(e)) {
        const int id=e.integer(1,255,0);
        if(id) mask[id>>3]|=Byte(1u<<(id&7));
    }
}
bool optional(const Json& o,const char* key,int lo,int hi,int& out) {   // absent or null is fine
    const Json v=o.at(key);
    if(!v || v.null()) return true;
    long long n;
    if(!v.number(lo,hi,n)) return false;
    out=int(n);
    return true;
}
bool readPlayer(const Json& o,RoomPlayer64& p,bool& sitOutKnown) {
    int kind=-1,costume=-1,stocks=0,hp=0;
    const Json ready=o.at("ready"),playing=o.at("inGame");
    const int team=o.at("team").integer(0,2,-1);
    if(!text(o,"displayName",p.name,sizeof p.name) || !text(o,"connectCode",p.code,sizeof p.code) ||
       !ready.isFlag() || !playing.isFlag() || team<0 || !optional(o,"character",0,255,kind) ||
       !optional(o,"costume",0,255,costume) || !optional(o,"stocks",1,99,stocks) || !optional(o,"hp",1,999,hp)) return false;
    p.present=true;
    p.ready=ready.flag(); p.inGame=playing.flag(); p.team=Byte(team);
    const Json out=o.at("sittingOut");
    if(out) sitOutKnown=true;
    p.sittingOut=out.flag(); p.watching=o.at("watching").flag(); p.pairRoom=o.at("pairRoom").flag();
    p.wins=(unsigned short)o.at("wins").integer(0,65535,0);
    p.character=short(kind); p.costume=short(kind<0?-1:costume);
    if(p.ready) { p.stocks=Byte(stocks); p.hp=(unsigned short)hp; }
    return true;
}
void readRuleset(const Json& o,Ruleset64& r) {
    code(o,"code",r.code,6);
    text(o,"name",r.name,sizeof r.name);
    r.bestOf=Byte(o.at("bestOf").integer(0,7,0));
    const Json choice=o.at("stageChoice");
    for(unsigned i=0;i<5;++i) if(choice.is(choices[i])) r.choice=Byte(i);
    const Json stages=o.at("stages");
    stageMask(stages.at("starters"),r.starters);
    stageMask(stages.at("counterpicks"),r.counterpicks);
    const Json strikes=o.at("strikes");
    for(Json e=strikes.first();e;e=strikes.next(e)) {
        const int n=e.integer(1,255,0);
        if(!n || r.strikeCount>=16) { r.strikeCount=0; break; }
        r.strikes[r.strikeCount++]=Byte(n);
    }
    r.bans=Byte(o.at("bans").integer(0,3,0));
    r.dsr=o.at("dsr").flag();
    r.alternates=o.at("alternateStages").flag();
}
bool readSet(const Json& o,Set64& s) {
    const Json score=o.at("score"),sides=o.at("sides"),members=o.at("members");
    const int bestOf=o.at("bestOf").integer(1,7,0),game=o.at("game").integer(1,99,0);
    if(!bestOf || !game || score.size()!=2 || sides.size()!=2) return false;
    Json a=score.first(),b=sides.first(),m=members.size()==2?members.first():Json{};
    for(unsigned i=0;i<2;++i) {
        const int wins=a.integer(0,4,-1),slot=b.integer(1,4,0);
        if(wins<0 || !slot) return false;
        s.score[i]=Byte(wins); s.sides[i]=Byte(slot);
        unsigned bits=0;
        for(Json e=m.first();e;e=m.next(e)) { const int n=e.integer(1,4,0); if(n) bits|=1u<<(n-1); }
        s.sideSlots[i]=Byte(bits?bits:1u<<(slot-1));
        a=score.next(a); b=sides.next(b); m=members.next(m);
    }
    s.on=true;
    s.bestOf=Byte(bestOf); s.game=Byte(game);
    s.winner=Byte(o.at("winner").integer(0,1,255));
    s.paused=o.at("paused").flag(); s.canResume=o.at("canResume").flag(); s.finished=o.at("finished").flag();
    return true;
}
void maskList(JsonOut& o,const Byte* mask,const Byte* without) {
    o.open('[');
    for(unsigned id=1;id<256;++id)
        if((mask[id>>3]>>(id&7)&1) && !(without && (without[id>>3]>>(id&7)&1))) o.num(id);
    o.close(']');
}
}
bool roomCode(const char* typed,char* out,unsigned n) { return letters(typed,n,out); }
bool roomCode(const unsigned short* typed,unsigned units,char* out,unsigned n) {
    char raw[12];
    unsigned i=0;
    out[0]=0;
    for(;i<units && typed[i];++i) {
        unsigned c=typed[i];
        if(c>=0xff01 && c<=0xff5e) c-=0xfee0;
        if(c>=128 || i+1>=sizeof raw) return false;
        raw[i]=char(c);
    }
    raw[i]=0;
    return letters(raw,n,out);
}
bool readView(const Json& o,RoomView64& v,const char*& why) {
    wipe(&v,sizeof v);
    v.pickers=0xff; v.set.winner=0xff;
    why="no room code of 4 of the 20 letters";
    if(!code(o,"code",v.code,4)) return false;
    const Json pub=o.at("public"),teams=o.at("teams"),mode=o.at("mode"),state=o.at("status");
    v.you=Byte(o.at("you").integer(1,4,0)); v.host=Byte(o.at("host").integer(1,4,0));
    why="public, teams, mode, status, you, host or statusText";
    if(!pub.isFlag() || !teams.isFlag() || !v.you || !v.host || !text(o,"statusText",v.status,sizeof v.status)) return false;
    static const char* const modes[]={"1v1","ffa","teams"};
    static const char* const states[]={"waiting","starting","in-game","searching"};
    v.mode=v.state=0xff;
    for(unsigned i=0;i<3;++i) if(mode.is(modes[i])) v.mode=Byte(i);
    for(unsigned i=0;i<4;++i) if(state.is(states[i])) v.state=Byte(i);
    if(v.mode==0xff || v.state==0xff) return false;
    v.isPublic=pub.flag(); v.teams=teams.flag();
    v.invite=!v.isPublic && o.at("invite").flag();
    v.friends=!v.isPublic && !v.invite && o.at("friends").flag();
    v.teamColors=v.teams && o.at("teamColors").flag();
    v.randomTeams=v.teams && o.at("randomTeams").flag();
    v.twos=o.at("kind").is("twos");
    v.pairRoom=v.twos && o.at("pairRoom").flag();
    v.pickers=Byte(o.at("pickers").integer(0,15,255));
    readRules(o,v.rules);
    readRuleset(o.at("ruleset"),v.ruleset);
    if(!readSet(o.at("set"),v.set)) { wipe(&v.set,sizeof v.set); v.set.winner=0xff; }
    const Json slots=o.at("slots");
    why="slots";
    if(slots.size()!=4) return false;
    unsigned seen=0;
    for(Json e=slots.first();e;e=slots.next(e)) {
        const int n=e.at("slot").integer(1,4,0);
        const Json open=e.at("open"),host=e.at("host"),player=e.at("player");
        if(!n || (seen>>n&1) || !open.isFlag() || !host.isFlag() || (player && !player.null() && !player.object())) return false;
        seen|=1u<<n;
        v.open[n-1]=open.flag(); v.hosts[n-1]=host.flag();
        if(player.object() && !readPlayer(player,v.slot[n-1],v.sitOutKnown)) return false;
    }
    if(!v.slot[v.you-1].present || !v.slot[v.host-1].present) return false;
    why=nullptr;
    return true;
}
unsigned writeHello(const Identity& id,char* out,unsigned cap) {
    JsonOut o(out,cap);
    o.open('{').key("type").text("hello").key("user").open('{').key("uid").text(id.uid).key("playKey").text(id.playKey).close('}');
    o.key("platform").text("wii").key("engine").text("wii-native").key("netcode").num(WII_NETCODE);
    o.key("appVersion").text(id.version).key("engineVersion").text(id.engineVersion).key("game").text(id.game);
    if(id.chatKey) o.key("chatKey").text(id.chatKey);
    // No "pairRoom": a Wii does not play a 2v2 party's pair room (a second socket and a second match beside the search's),
    // so mm lets a party with a Wii wait in each player's own waiting room (docs/rooms-protocol.md, The pair room).
    o.key("gameAlive").flag(true).close('}');
    return o.ok()?o.n:0;
}
unsigned writeRequest(const RoomRequest64& r,char* out,unsigned cap) {
    JsonOut o(out,cap);
    char c[7];
    o.open('{').key("type");
    switch(r.op) {
    case Op::Create:
        o.text("room-create");
        if(r.twos) { o.key("kind").text("twos"); break; }
        o.key("public").flag(r.flag);
        if(r.code[0]) { if(!letters(r.code,6,c)) return 0; o.key("ruleset").text(c); }
        else if(r.remembered) o.key("remembered").flag(true);
        break;
    case Op::Join: if(!letters(r.code,4,c)) return 0; o.text("room-join").key("code").text(c); break;
    case Op::Leave: o.text("room-leave"); break;
    case Op::Slot: if(r.slot<1 || r.slot>4) return 0; o.text("room-slot").key("slot").num(r.slot).key("open").flag(r.flag); break;
    case Op::Teams:
        o.text("room-teams").key("on").flag(r.flag).key("colors").flag(r.flag && r.colors);
        if(r.flag && r.random) o.key("random").flag(true);
        break;
    case Op::Public:
        o.text("room-public").key("public").flag(r.flag);
        if(!r.flag && r.invite) o.key("invite").flag(true);
        else if(!r.flag && r.friends) o.key("friends").flag(true);
        break;
    case Op::Team: if(r.team>2) return 0; o.text("room-team").key("team").num(r.team); break;
    case Op::Rules: if(!r.rules.valid()) return 0; o.text("room-rules").key("rules"); writeRules(o,r.rules); break;
    case Op::Set: o.text("room-set").key("action").text(r.flag?"resume":"restart"); break;
    case Op::Ruleset:
        o.text("room-ruleset").key("code");
        if(!r.code[0]) o.null(); else { if(!letters(r.code,6,c)) return 0; o.text(c); }
        break;
    case Op::BestOf:
        if(r.bestOf && r.bestOf!=3 && r.bestOf!=5 && r.bestOf!=7) return 0;
        o.text("room-best-of").key("bestOf").num(r.bestOf);
        break;
    case Op::Stages: {
        unsigned any=0;
        for(unsigned i=0;i<32;++i) any|=r.starters[i]|r.counterpicks[i];
        if(!any || (r.choice!=0xff && r.choice!=LoserPicks && r.choice!=LoserPicksList)) return 0;
        o.text("room-stages").key("stages").open('{').key("starters"); maskList(o,r.starters,nullptr);
        o.key("counterpicks"); maskList(o,r.counterpicks,r.starters); o.close('}');
        if(r.choice!=0xff) o.key("stageChoice").text(choices[r.choice]);
        break;
    }
    case Op::SitOut: if(r.slot<1 || r.slot>4) return 0; o.text("room-sit-out").key("slot").num(r.slot).key("sitOut").flag(r.flag); break;
    case Op::Format:
        if(r.choice>4 || r.strikeCount>16 || r.bans>3) return 0;
        o.text("room-format").key("stageChoice").text(choices[r.choice]).key("strikes").open('[');
        for(unsigned i=0;i<r.strikeCount;++i) { if(!r.strikes[i]) return 0; o.num(r.strikes[i]); }
        o.close(']').key("bans").num(r.bans).key("dsr").flag(r.dsr).key("alternateStages").flag(r.alternates);
        break;
    case Op::Rulesets: o.text("room-rulesets"); break;
    case Op::Ready:
        o.text("room-ready").key("ready").flag(r.flag);
        if(r.character>=0) { o.key("character").num(r.character); if(r.costume>=0) o.key("costume").num(r.costume); }
        if(r.flag && r.stocks) { if(r.stocks>99) return 0; o.key("stocks").num(r.stocks); }
        if(r.flag && r.hp) { if(r.hp>999) return 0; o.key("hp").num(r.hp); }
        break;
    case Op::Back:
        o.text("room-back");
        if(r.pickers!=0xff) { if(r.pickers>15) return 0; o.key("pickers").num(r.pickers); }
        if(r.hasWins) { o.key("wins").open('['); for(Byte w:r.wins) o.num(w); o.close(']'); }
        break;
    case Op::Result:
        if(r.game<1 || r.game>99 || (r.winnerSide>1 && r.winnerSide!=254 && r.winnerSide!=253)) return 0;
        o.text("room-result").key("game").num(r.game).key("winnerSide").num(r.winnerSide).key("stage").num(r.stage);
        break;
    case Op::Step:
        if(r.game<1 || r.game>99 || r.actionCount[0]>64 || r.actionCount[1]>64) return 0;
        o.text("room-step").key("game").num(r.game).key("actions").open('[');
        for(unsigned s=0;s<2;++s) {
            o.open('[');
            for(unsigned i=0;i<r.actionCount[s];++i) { if(!r.actions[s][i]) return 0; o.num(r.actions[s][i]); }
            o.close(']');
        }
        o.close(']').key("matchStarted").flag(r.flag);
        break;
    case Op::Unreachable:
        if(!r.matchId[0] || !(r.ports&15) || (r.ports&15)==15) return 0;
        o.text("room-unreachable").key("matchId").text(r.matchId).key("slots").open('[');
        for(unsigned p=0;p<4;++p) if(r.ports>>p&1) o.num(p+1);
        o.close(']');
        break;
    default: return 0;
    }
    o.close('}');
    return o.ok()?o.n:0;
}

// ---- the connection
void Rooms64::begin(const Identity& who,RoomsHost& host) {
    wipe(this,sizeof *this);
    id=&who; below=&host;
    game=1; serial=1;
    lockKind=0xff;
}
bool Rooms64::send(const char* json,unsigned n) { return conn==Online && mmlink::send(json,n); }
void Rooms64::sendRequest(const RoomRequest64& r) {
    // The longest (room-step with both lists full, room-stages) stays under this.
    static char out[2600];
    if(const unsigned n=writeRequest(r,out,sizeof out)) send(out,n);
}
void Rooms64::restartAway(unsigned ms) {
    // The menus, an online character select or single player: not this room's.
    away=screenNow==1 || screenNow==2 || screenNow==4 || screenNow==6;
    awaySince=ms;
}
void Rooms64::setError(const char* t,unsigned ms,unsigned shownFor) {
    copyText(error,sizeof error,t);
    errorTimed=phase==PhaseIn;
    errorUntil=ms+shownFor;
    ++serial;
}
void Rooms64::clearRoom(unsigned ms) {
    inRoom=false;
    wipe(unsettled,4);
    phase=pending?PhaseJoining:PhaseNone;
    restartAway(ms);
    ++serial;
}
void Rooms64::dropped(const char* why,unsigned ms) {
    const bool was=conn==Online;
    if(was && ms-onlineSince>60000) attempts=0;
    conn=Down;
    if(why!=connError) copyText(connError,sizeof connError,why);
    const unsigned shift=attempts<5?attempts:5;
    unsigned delay=1000u<<shift;
    if(delay>30000) delay=30000;
    nextAttempt=ms+delay+(ms*2654435761u>>22);          // up to 1023 ms more
    ++attempts;
    if(inRoom) {
        copyText(rejoin,sizeof rejoin,view.code);
        rejoinTwos=view.twos;
        clearRoom(ms);
        if(was && !error[0]) setError(TextLost,ms);
    }
    pendingSent=leaveBefore=false;
    below->lost();
    ++serial;
}
void Rooms64::tick(unsigned ms,bool gameRuns) {
    if(!id) return;
    if(gameRuns) mmlink::beat(conn==Online && aliveOk,below->rankedSet());
    // Every message first: mm says why before it disconnects.
    unsigned n;
    for(unsigned budget=0;budget<6;++budget) {
        const char* m=mmlink::receive(n);
        if(!m) break;
        handle(m,n,ms);
        mmlink::release();
    }
    const Link64 link=mmlink::state();
    if(conn==Connecting && link==Link64::Up) {
        static char hello[1100];
        n=writeHello(*id,hello,sizeof hello);
        if(n) mmlink::send(hello,n);
        wipe(hello,sizeof hello);
        conn=Hello; connSince=ms;
    } else if(conn!=Down && (link==Link64::Lost || link==Link64::Unreachable || link==Link64::Closed)) {
        dropped(connError[0]?connError:conn==Online?TextLost:TextNoServer,ms);
    } else if(conn==Hello && ms-connSince>5000) {
        mmlink::close();
        dropped(TextNoServer,ms);
    } else if(conn==Down && !hold && due(ms,nextAttempt) && mmlink::open()) {
        conn=Connecting; connSince=ms;
        connError[0]=0;
    }
    if(pending && ms-pendingSince>20000) {
        char why[201];
        copyText(why,sizeof why,connError[0] && conn!=Online?connError:TextNoServer);
        pending=false;
        phase=inRoom?PhaseIn:PhaseNone;
        setError(why,ms);
    }
    // The time away from a 2v2 party's CSS counts from the search's or the group's end (Rooms.cpp was_twos_busy).
    const bool busy=below->searching();
    if(busyBefore && !busy) restartAway(ms);
    busyBefore=busy;
    if(conn==Online) {
        if(pending && !pendingSent) {
            if(leaveBefore) { RoomRequest64 leave; leave.op=Op::Leave; sendRequest(leave); leaveBefore=false; }
            sendRequest(wanted);
            pendingSent=true; pendingSince=ms;
            ++serial;
        }
        ready(ms);
    }
    supervise(ms);
}
void Rooms64::ready(unsigned ms) {
    if(phase!=PhaseIn || !inRoom) return;
    const RoomView64& v=view;
    const RoomPlayer64& me=v.slot[v.you-1];
    const bool busy=v.twos && below->searching();
    if(!rg.start.code[0] && due(ms,nextReady) && !busy) {
        const bool may=v.state==RoomWaiting || (v.twos && v.state==RoomSearching) || (v.state==RoomInGame && !me.inGame);
        const bool locked=lockGame==game && lockKind!=0xff;
        const bool want=lockReady && locked && !me.sittingOut;
        const bool placed=locked && (want || v.sitOutKnown);
        const int kind=placed?lockKind:-1,costume=placed?lockCostume:-1;
        const bool differs=me.character!=kind || (kind>=0 && me.costume!=costume);
        const unsigned stocks=v.rules.valid() && v.rules.stockControl() && lockStocks<=99?lockStocks:0;
        const unsigned hp=v.rules.valid() && v.rules.stamina() && lockHp<=999?lockHp:0;
        if(may && (want!=me.ready || (want && (me.stocks!=stocks || me.hp!=hp)) ||
                   (differs && (want || (v.sitOutKnown && ms-pickChanged>=250))))) {
            RoomRequest64 r;
            r.op=Op::Ready; r.flag=want;
            r.character=short(kind); r.costume=short(costume);
            if(want) { r.stocks=Byte(stocks); r.hp=(unsigned short)hp; }
            sendRequest(r);
            nextReady=ms+1000;
        }
    }
    if(v.twos && !busy && screenNow==3 && me.inGame && due(ms,nextBack)) {
        RoomRequest64 r; r.op=Op::Back;
        sendRequest(r);
        nextBack=ms+1000;
    }
    if(!rg.start.code[0] && v.state==RoomWaiting && !busy && away && ms-awaySince>(screenNow==4?30000u:5000u)) {
        RoomRequest64 r; r.op=Op::Leave;
        sendRequest(r);
        restartAway(ms);
    }
}

// ---- messages
void Rooms64::handle(const char* bytes,unsigned n,unsigned ms) {
    Json o;
    if(!parseJson(bytes,n,o,24) || !o.object()) return;
    const Json type=o.at("type");
    char t[201];
    if(type.is("hello-resp")) {
        text(o,"error",t,sizeof t);
        if(t[0]) {
            copyText(connError,sizeof connError,t);
            if(pending) { pending=false; phase=inRoom?PhaseIn:PhaseNone; setError(t,ms); }
            mmlink::close();
            return;
        }
        conn=Online; onlineSince=ms;
        aliveOk=o.at("gameAlive").flag();
        connError[0]=0;
        ++serial;
        if(rejoin[0] && !pending && phase==PhaseNone) {
            wanted=RoomRequest64{};
            wanted.op=Op::Join;
            copyText(wanted.code,sizeof wanted.code,rejoin);
            pending=true; pendingSent=false; pendingSince=ms;
            phase=PhaseJoining;
            rejoiningTwos=rejoinTwos;
        }
        rejoin[0]=0; rejoinTwos=false;
    } else if(type.is("room-state")) {
        static RoomView64 next;                          // off the game thread's stack
        const char* why;
        if(!readView(o,next,why)) return;
        rejoiningTwos=false;
        const bool fresh=!inRoom || !same(view.code,next.code);
        view=next;
        inRoom=true;
        if(fresh || view.state!=RoomInGame) wipe(unsettled,4);
        phase=PhaseIn;
        if(pending) { pending=false; error[0]=0; }
        if(fresh) {
            lastPickers=0;
            if(!same(view.code,gameRoom)) { game=1; copyText(gameRoom,sizeof gameRoom,view.code); }
            restartAway(ms);
        }
        if(int(nextReady-(ms+100))>0) nextReady=ms+100;
        ++serial;
    } else if(type.is("ruleset-list")) {
        listCount=0;
        const Json all=o.at("rulesets");
        for(Json e=all.first();e && listCount<15;e=all.next(e)) {
            RulesetItem& item=list[listCount];
            if(!code(e,"code",item.code,6)) continue;
            text(e,"name",item.name,sizeof item.name);
            ++listCount;
        }
        listState=2; ++listSerial;
    } else if(type.is("room-error")) {
        const Json op=o.at("op");
        if(!op.string() || !text(o,"error",t,sizeof t) || !t[0]) return;
        if(op.is("room-rulesets")) { listState=3; ++listSerial; return; }
        if(op.is("room-join") && rejoiningTwos && pending && wanted.op==Op::Join && !inRoom) {
            // The 2v2 party is gone with the connection: a new one.
            rejoiningTwos=false;
            wanted=RoomRequest64{};
            wanted.op=Op::Create; wanted.twos=true;
            pendingSent=false; pendingSince=ms;
            phase=PhaseJoining;
            return;
        }
        rejoiningTwos=false;
        if(op.is("room-create") || op.is("room-join")) { pending=false; phase=inRoom?PhaseIn:PhaseNone; }
        if(op.is("room-ready")) nextReady=ms+3000;
        if(op.is("room-start") && rg.start.code[0] && !rg.sawMatch) finishGame(false,"",-1,false,ms);
        setError(t,ms);
    } else if(type.is("room-left")) {
        char c[5];
        code(o,"code",c,4);
        if(!inRoom || (c[0] && !same(c,view.code))) return;
        clearRoom(ms);
        text(o,"reason",t,sizeof t);
        if(t[0]) setError(t,ms);
    } else if(type.is("room-start")) roomStart(o,ms);
    else if(type.is("room-unreachable")) unreachable(o,ms);
    else if(type.is("error")) {
        text(o,"error",t,sizeof t);
        copyText(connError,sizeof connError,t);
        if(same(t,TextElsewhere) || same(t,"This account is banned.")) hold=true;
        setError(t[0]?t:TextLost,ms);
        mmlink::close();
    } else below->message(o,ms);
}
void Rooms64::roomStart(const Json& o,unsigned ms) {
    RoomStart64 s={};
    if(!code(o,"code",s.code,4) || !text(o,"matchId",s.matchId,sizeof s.matchId)) return;
    if(!inRoom || phase!=PhaseIn || !same(s.code,view.code) || rg.start.code[0]) return;
    const Json players=o.at("players");
    if(players && !players.null() && !players.array()) return;
    for(Json e=players.first();e;e=players.next(e)) {
        const int slot=e.integer(1,4,0);
        if(!slot || (s.players>>(slot-1)&1)) return;
        s.players|=Byte(1u<<(slot-1));
    }
    s.host=Byte(o.at("host").integer(1,4,0));
    if(s.players) {
        if(s.host && !(s.players>>(s.host-1)&1)) return;
        if(!(s.players>>(view.you-1)&1)) return;         // sitting this one out
    }
    if(!s.host) s.host=view.host;
    const int said=o.at("pickers").integer(0,15,-1);
    s.pickers=Byte(said>=0?said:view.ruleset.loserPicks()?lastPickers:0);
    s.teams=view.teams; s.teamColors=view.teamColors;
    wipe(&rg,sizeof rg);
    rg.start=s; rg.since=ms;
    gameActive=true;
    unreachableCount=0;
    ++serial;
    if(!below->startGame(s)) finishGame(false,"Could not start the game.",-1,true,ms);
}
const char* Rooms64::slotName(unsigned slot,char (&buffer)[8]) const {
    if(inRoom && view.slot[slot-1].present && view.slot[slot-1].name[0]) return view.slot[slot-1].name;
    buffer[0]='P'; buffer[1]=char('0'+slot); buffer[2]=0;
    return buffer;
}
void Rooms64::unreachable(const Json& o,unsigned ms) {
    char match[128],first[201]={};
    const Json pairs=o.at("pairs");
    if(!text(o,"matchId",match,sizeof match) || !match[0] || !pairs.array()) return;
    const bool mine=rg.start.code[0] && same(rg.start.matchId,match);
    if(!mine && !same(lastMatchId,match)) return;
    unsigned count=0;
    for(Json e=pairs.first();e && count<6;e=pairs.next(e),++count) {
        const int a=e.size()==2?e.first().integer(1,4,0):0,b=e.size()==2?e.next(e.first()).integer(1,4,0):0;
        if(!a || !b || a==b) return;
        const Byte pair=Byte((a<b?a:b)<<4|(a<b?b:a));
        bool known=false;
        for(unsigned i=0;i<unreachableCount;++i) known=known || unreachablePairs[i]==pair;
        if(known || unreachableCount>=6) continue;
        unreachablePairs[unreachableCount++]=pair;
        char p[8],q[8],note[201];
        const char *x=slotName(pair>>4,p),*y=slotName(pair&15,q);
        Line(note,sizeof note).add(x).add(" and ").add(y).add(" couldn't connect to each other. A VPN or firewall can block it.");
        below->notice(note);
        if(!first[0]) Line(first,sizeof first).add("No connection between ").add(x).add(" and ").add(y).add(".");
    }
    if(!first[0]) return;
    if(mine && !rg.sawMatch) finishGame(false,first,-1,true,ms,15000);
    else if(!rg.start.code[0]) setError(first,ms,15000);
}

// ---- this player's room game
void Rooms64::finishGame(bool played,const char* why,int picks,bool back,unsigned ms,unsigned shownFor) {
    below->endGame();
    if(!rg.start.code[0]) return;
    const unsigned games=rg.games?rg.games:1;
    const bool wins=played && rg.hasWins;
    for(unsigned i=0;i<4;++i) unsettled[i]=wins?rg.wins[i]:0;
    copyText(lastMatchId,sizeof lastMatchId,rg.start.matchId);
    wipe(&rg,sizeof rg);
    gameActive=false;
    restartAway(ms);
    game=Byte(game+games);
    if(!game) ++game;
    if(picks>=0) lastPickers=Byte(picks&15);
    if(inRoom && !view.ruleset.loserPicks()) lastPickers=0;
    if(back) {
        RoomRequest64 r;
        r.op=Op::Back; r.pickers=lastPickers; r.hasWins=wins;
        for(unsigned i=0;i<4;++i) r.wins[i]=unsettled[i];
        sendRequest(r);
    }
    if(why && *why) setError(why,ms,shownFor);
    ++serial;
}
void Rooms64::supervise(unsigned ms) {
    if(!rg.start.code[0]) return;
    if(rg.abort) { finishGame(false,"",-1,false,ms); return; }
    const GameReport g=below->report();
    if(!rg.sawSession && g.failed) {
        if(g.unreachable) {
            RoomRequest64 r;
            r.op=Op::Unreachable; r.ports=g.unreachable;
            copyText(r.matchId,sizeof r.matchId,rg.start.matchId);
            sendRequest(r);
        }
        char why[201];
        copyText(why,sizeof why,g.text && *g.text?g.text:"Could not connect to players.");
        finishGame(false,why,-1,true,ms,15000);
        return;
    }
    if(g.active) rg.sawSession=true;
    if(g.inMatch) rg.sawMatch=true;
    if(g.active && g.quitLeft) rg.quitLeft=true;
    if(rg.quitLeft) rg.hasWins=false;
    else if(g.active) { rg.hasWins=true; for(unsigned i=0;i<4;++i) rg.wins[i]=g.wins[i]; }
    // The host ended the set between its games: this session ends with it.
    if(g.set && inRoom && !view.set.on && !g.inMatch) { finishGame(true,"The host ended the set.",-1,true,ms); return; }
    const bool over=rg.sawMatch && !g.inMatch && !(g.active && g.afterMatch);
    if(over && !rg.ended) { rg.ended=true; rg.matchEnded=ms; }
    if(rg.sawMatch && !g.inMatch && g.active && !rg.hasPickers) { rg.hasPickers=true; rg.pickers=g.pickers; }
    if(g.quitLeft && !rg.hasPickers) { rg.hasPickers=true; rg.pickers=0; }
    const bool sceneLeft=g.results || (screenNow==0?rg.ended && ms-rg.matchEnded>5000:screenNow!=5);
    if(over && sceneLeft && g.active && (g.set?!g.setDone:g.setupReady)) {
        // The set goes on in this session, or the same game is run back at once.
        ++rg.games;
        rg.sawMatch=rg.ended=rg.hasPickers=false;
        return;
    }
    if(over && sceneLeft) { ++rg.games; finishGame(true,"",rg.hasPickers?rg.pickers:-1,true,ms); return; }
    if(rg.sawSession && !rg.sawMatch && !g.active) {
        char why[201];
        copyText(why,sizeof why,TextPlayersLost);
        if(g.unheard&15) {
            Line names(why,sizeof why);
            names.add("Could not connect to players: ");
            bool any=false;
            for(unsigned p=0;p<4;++p) if(g.unheard>>p&1) {
                char b[8];
                if(any) names.add(", ");
                names.add(slotName(p+1,b)); any=true;
            }
        }
        finishGame(false,why,-1,true,ms,g.unheard&15?15000:5000);
        return;
    }
    if((!rg.sawSession && ms-rg.since>90000) || ms-rg.since>1800000) finishGame(false,"Could not connect to players.",-1,true,ms);
}

// ---- the game's side
void Rooms64::screen(unsigned char s,unsigned ms) {
    if(s>7) s=7;
    if(s==screenNow) return;
    screenNow=s;
    restartAway(ms);
}
void Rooms64::lock(bool isReady,unsigned char number,unsigned char kind,unsigned char costume,unsigned char stocks,unsigned short hp,unsigned ms) {
    if(kind!=lockKind || costume!=lockCostume) pickChanged=ms;
    lockReady=isReady; lockGame=number; lockKind=kind; lockCostume=costume; lockStocks=stocks; lockHp=hp;
}
void Rooms64::refuse(const char* why,unsigned ms) {
    if(inRoom) { RoomRequest64 r; r.op=Op::Leave; submit(r,ms); }
    setError(why,ms);
}
// The account's newest game has the connection, and an older one waits until its player does something online (hold), or
// two games would take it from each other for good. A room asked for ends that in submit(); this is for everything else.
void Rooms64::resume(unsigned ms) {
    if(!hold || !same(connError,TextElsewhere)) return;       // a ban holds too, and stays
    hold=false; error[0]=0; attempts=0; nextAttempt=ms;
    ++serial;
}
void Rooms64::submit(const RoomRequest64& r,unsigned ms) {
    if(r.op==Op::Poll) return;
    error[0]=0;
    ++serial;
    if(r.op==Op::Create || r.op==Op::Join) {
        leaveBefore=false;
        char c[7];
        if(r.op==Op::Join && !letters(r.code,4,c)) { setError("Room not found.",ms); return; }
        wanted=r;
        if(r.op==Op::Join) copyText(wanted.code,sizeof wanted.code,c);
        pending=true; pendingSent=false; pendingSince=ms;
        hold=false;
        rejoin[0]=0;
        if(phase!=PhaseIn) phase=PhaseJoining;
    } else if(r.op==Op::Leave) {
        leaveBefore=false;
        if(rg.start.code[0]) rg.abort=true;
        pending=false;
        rejoin[0]=0;
        if(inRoom) sendRequest(r);
        clearRoom(ms);
    } else if(!inRoom || conn!=Online) setError("You are not in a room.",ms);
    else sendRequest(r);
}
unsigned char Rooms64::pickers() const {
    if(inRoom && view.pickers!=0xff) return view.pickers;
    return inRoom && !view.ruleset.loserPicks()?0:lastPickers;
}
void Rooms64::wantRulesets(unsigned ms) {
    if(!inRoom || conn!=Online || (listAsked && ms-listAsked<=5000)) return;
    RoomRequest64 r; r.op=Op::Rulesets;
    sendRequest(r);
    listAsked=ms?ms:1;
    if(listState!=2) listState=1;
}
const char* Rooms64::line(bool& isError,unsigned ms) {
    static char now[201];
    isError=false;
    now[0]=0;
    if(error[0] && (!(errorTimed && phase==PhaseIn) || !due(ms,errorUntil))) { copyText(now,sizeof now,error); isError=true; }
    else if(phase==PhaseJoining && pending) {
        const bool up=conn==Online && pendingSent;
        if(wanted.op==Op::Create) copyText(now,sizeof now,up?"Creating a room":"Connecting to the server");
        else Line(now,sizeof now).add(up?"Joining room ":"Connecting to room ").add(wanted.code);
    } else if(phase==PhaseIn && inRoom) copyText(now,sizeof now,view.status);
    if(isError!=errorShown || !same(now,shown)) { errorShown=isError; copyText(shown,sizeof shown,now); ++serial; }
    return now;
}
}
