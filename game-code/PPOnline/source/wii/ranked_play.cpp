#include "wii/ranked_play.h"
namespace wii {
namespace {
void wipe(void* p,unsigned n) { for(unsigned i=0;i<n;++i) ((volatile Byte*)p)[i]=0; }
}
// ---- the ping check
void PingCheck::begin(const char* opponent,unsigned now) {
    wipe(this,sizeof *this);
    on=true; own=ms=-1; connectedAt=now;
    copyText(who,sizeof who,opponent);
}
void PingCheck::pong(unsigned rtt) { if(on && own<0 && count<Samples) sample[count++]=(unsigned short)(rtt<9999?rtt:9999); }
bool PingCheck::holds(unsigned now,int peerMs,Byte peer,SetView& v) {
    if(!on || result==Clear || result==Both) return false;
    if(own<0) {
        const unsigned waited=now-connectedAt;
        if(count>=Samples || (count && waited>=MeasureMs) || waited>=GiveUpMs) {
            own=0;                            // none measured: the other machine's decides
            if(count) {
                unsigned short s[Samples];
                for(unsigned i=0;i<count;++i) { unsigned k=i; for(;k && s[k-1]>sample[i];--k) s[k]=s[k-1]; s[k]=sample[i]; }
                const double median=count&1?s[count/2]:(s[count/2-1]+s[count/2])/2.0;
                own=int(median+1000.0*1001.0/60000.0+0.5);        // in a game packets are read once a frame (GameRoundTrip)
                if(own>9999) own=9999;
            }
        }
    }
    if(ms<0 && own>=0 && peerMs>=0) {
        ms=own>peerMs?own:peerMs;
        if(ms<int(AskMs)) { result=Clear; return false; }
        openAt=now;
    }
    v=SetView{};
    v.active=true; v.type=StepPing;
    if(ms<0) { copyText(v.text,sizeof v.text,"Checking the connection..."); return true; }
    const unsigned gone=(now-openAt)/1000;
    if(answer==None && gone>=AnswerSeconds) { answer=Cancel; timedOut=true; }
    const char* name=*who?who:"Opponent";
    if(result==Pending) {
        Line l(text,sizeof text);
        if(answer==Cancel && timedOut) l.add("No answer: not played at ").num(ms).add(" ms");
        else if(answer==Cancel) l.add("You cancelled (").num(ms).add(" ms ping)");
        else if(peer==Cancel) l.add(name).add(" chose not to play at ").num(ms).add(" ms");
        else if(peer==None && gone>=AnswerSeconds+WaitSeconds) l.add(name).add(" did not answer");
        if(l.n) { result=Declined; decidedAt=now; }
        else if(answer==Play && peer==Play) { result=Both; v=SetView{}; return false; }
    }
    v.pingMs=(unsigned short)ms; v.pingMine=answer; v.pingPeer=peer;
    v.myTurn=answer==None && result==Pending;
    v.seconds=Byte(gone>=AnswerSeconds?0:AnswerSeconds-gone);
    Line l(v.text,sizeof v.text);
    if(result==Declined) l.add(text);
    else if(v.myTurn) l.add("High ping: ").num(ms).add(" ms - Play anyway? (").num(v.seconds).add(")");
    else l.add("Waiting for ").add(*who?who:"opponent").add(" (").num(v.seconds).add(")");
    return true;
}
bool PingCheck::act(Byte what) {
    if(!on || ms<0 || result!=Pending || answer!=None || (what!=ActPlay && what!=ActCancel)) return false;
    answer=what==ActPlay?Play:Cancel;
    return true;
}
bool PingCheck::freeLeave(unsigned now,bool peerHeard) const {
    if(!on || result==Declined) return true;
    if(result!=Pending) return false;
    return !peerHeard || (own>ms?own:ms)>=int(AskMs) || now-connectedAt<CancelMs || now-connectedAt>=StuckMs;
}
bool PingCheck::ended(unsigned now,bool lost,bool peerHeard) {
    if(!on || taken) return false;
    if(result==Declined) return taken=lost || now-decidedAt>=LingerMs;
    if(result!=Pending || !lost) return false;
    if(!lostFree) lostFree=freeLeave(now,peerHeard)?1:-1;
    if(lostFree<0) return false;
    result=Declined;
    Line(text,sizeof text).add(*who?who:"Opponent").add(" left");
    return taken=true;
}

// ---- the match quality
int Quality::step(double ratio,double ping,bool lenient) {
    const double m=lenient?1.15:1.0;
    const int speed=ratio>=1+0.75*m?15:ratio>=1+0.5*m?8:ratio>=1+0.1*m?4:-1,
        far=ping>=300*m?15:ping>=220*m?8:ping>=180*m?4:-1;
    return speed>far?speed:far;
}
void Quality::game() { debt=by[0]=by[1]=0; from=-1; pingSum=pings=0; }
bool Quality::tick(int frame,unsigned now,unsigned ping,bool pingCounts,int waitedMs,bool firstGame) {
    if(aborted || frame<First) return false;
    if(from<0 || frame<from) { from=frame; startedAt=now; waited=waitedMs; pingSum=pings=0; return false; }
    if(ping) { pingSum+=ping; ++pings; }
    const int frames=frame-from;
    if(frames<Interval) return false;
    const double own=frames*1001.0/60.0,wall=now-startedAt,ratio=wall/own,rtt=pingCounts && pings?double(pingSum)/pings:0;
    const bool lenient=frame>Lenient;
    const int more=step(ratio,rtt,lenient);
    debt+=more;
    if(debt<=0) debt=by[0]=by[1]=0;
    // Whose end: the round trip's as much as the speed's is the link's; else this console's own unless half of the lost time
    // went into waiting for the other player.
    else if(more>0) by[step(1,rtt,lenient)<step(ratio,0,lenient) && waitedMs>=0 && waited>=0 && (waitedMs-waited)*2<wall-own?Self:Link]+=more;
    if(firstGame && frame<=Early && more>0 && ++bad>=EarlyBad) poorStart=true;
    from=frame; startedAt=now; waited=waitedMs; pingSum=pings=0;
    if(debt<Abort) return false;
    cause=by[Self]>by[Link]?Self:Link;
    return aborted=true;
}

// ---- the reports
Byte rankBadge(const Json& rank) {
    static const char* const tiers[]={"bronze","silver","gold","emerald","diamond","master"};
    if(rank.at("tier").is("legendary")) return 19;
    const int division=rank.at("division").integer(1,3,0);
    for(unsigned i=0;division && i<6;++i) if(rank.at("tier").is(tiers[i])) return Byte(i*3+4-division);
    return 0;
}
void Reports::reset() { wipe(this,sizeof *this); }
bool Reports::game(const char* match,unsigned index,int winner,unsigned stage,unsigned frames,const Player (&players)[2]) {
    if(count>=Cap) return false;
    Job& j=job[(head+count)%Cap];
    JsonOut o(j.body,sizeof j.body);
    o.open('{').key("matchId").text(match).key("gameIndex").num(index).key("winner");
    if(winner==0 || winner==1) o.text(players[winner].uid); else o.null();
    if(stage && stage<256) o.key("stageId").num(stage);
    o.key("durationFrames").num(frames).key("players").open('[');
    for(const Player& p:players) {
        const double d=p.damage>=0 && p.damage<10000?p.damage:0;
        const unsigned tenths=unsigned(d*10+0.5);
        o.open('{').key("uid").text(p.uid).key("characterId").num(p.kind).key("stocksRemaining").num(p.stocks).key("damage").num(tenths/10);
        o.put('.'); o.put(char('0'+tenths%10));
        o.close('}');
    }
    o.close(']').close('}');
    if(!o.ok()) return false;
    j.call=Game; j.n=(unsigned short)o.n; ++count;
    return true;
}
bool Reports::leave(const char* match,const char* kind,bool before,int early,const char* cause) {
    if(count>=Cap) return false;
    Job& j=job[(head+count)%Cap];
    JsonOut o(j.body,sizeof j.body);
    o.open('{').key("matchId").text(match).key("kind").text(kind);
    if(before) o.key("beforeStageSelect").flag(true);
    if(early>=0) o.key("early").flag(early!=0);
    if(cause) o.key("cause").text(cause);
    o.close('}');
    if(!o.ok()) return false;
    j.call=Leave; j.n=(unsigned short)o.n; ++count;
    return true;
}
void Reports::result(const char* match) {
    if(out==Result) out=Nothing;              // the answer to an older set's is not this one's
    copyText(asked,sizeof asked,match); polls=0; pollAt=0;
}
void Reports::search() { rank.hasChange=false; copyText(dropped,sizeof dropped,asked); }
unsigned Reports::next(char* at,unsigned cap,unsigned now,bool online) {
    rank.state=asked[0]?1:known?2:rankTries>=Attempts?0:1;
    if(!online) {
        // What was sent and not answered goes again over the next connection.
        if(out!=Nothing) { out=Nothing; notBefore=now; }
        return 0;
    }
    if(out!=Nothing) {
        if(now-sentAt<AnswerMs) return 0;
        again(now,true);
    }
    Byte what=Nothing;
    if(count) { if(int(now-notBefore)>=0) what=Report; }
    else if(asked[0]) { if(!polls || now-pollAt>=PollMs) what=Result; }
    else if(wanted && !known && rankTries<Attempts && (!rankTries || now-rankAt>=1000u<<rankTries)) what=Rank;
    if(what==Nothing) return 0;
    JsonOut o(at,cap);
    o.open('{').key("type").text("account-call").key("id").num(++id).key("call");
    if(what==Report) { const Job& j=job[head]; o.text(j.call==Game?"report-game":"report-leave").key("body"); o.raw(j.body); }
    else if(what==Result) o.text("result").key("body").open('{').key("matchId").text(asked).close('}');
    else o.text("rank");
    o.close('}');
    if(!o.ok()) { if(what==Report) { head=Byte((head+1)%Cap); --count; } return 0; }
    out=what; sentAt=now;
    return o.n;
}
void Reports::again(unsigned now,bool failed) {
    const Byte what=out;
    out=Nothing;
    if(what==Report) {
        if(failed && ++tries<Attempts) { notBefore=now+(1000u<<(tries-1)); return; }
        head=Byte((head+1)%Cap); --count; tries=0; notBefore=now;
    } else if(what==Result) {
        pollAt=now;
        if(++polls>=Polls) asked[0]=0;
    } else if(what==Rank) { ++rankTries; rankAt=now; }
}
void Reports::answered(const Json& root,unsigned now) {
    long long n,code;
    if(out==Nothing || !root.at("id").number(0,0xffffffffLL,n) || unsigned(n)!=id || !root.at("code").number(0,999,code)) return;
    heard=true;
    const Json body=root.at("body");
    const bool ok=code>=200 && code<300,retry=!code || code==429 || code>=500;
    double v;
    long long sets;
    if(out==Report) { again(now,retry); return; }
    if(out==Rank) {
        if(ok && body.at("ratingOrdinal").decimal(v)) {
            rank.rating=v; known=true; rank.badge=rankBadge(body.at("tier"));
            rank.sets=body.at("ratingUpdateCount").number(0,1000000,sets)?unsigned(sets):0;
        }
        again(now,true);
        return;
    }
    if(!ok || !body.object() || body.at("status").is("ASSIGNED")) {
        if(!ok && !retry) polls=Polls-1;      // the request itself is refused
        again(now,true);
        return;
    }
    const Json rating=body.at("rating");
    rank.change=rating.at("change").decimal(v)?v:0;
    rank.hasChange=!same(dropped,asked);
    if(rating.at("after").decimal(v)) { rank.rating=v; rank.badge=rankBadge(rating.at("rank")); known=true; }
    if(rating.at("setsPlayed").number(0,1000000,sets)) rank.sets=unsigned(sets);
    out=Nothing; asked[0]=0;
}
}
