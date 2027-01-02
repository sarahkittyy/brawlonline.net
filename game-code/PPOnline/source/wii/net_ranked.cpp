#ifdef WII_PLAYER
#include "wii/net_game.h"
#include "wii/chat_api.h"
#ifdef WII_ROOMS_BLOCK
#include "wii/rooms_host.h"
#endif
#ifdef WII_LOCAL
#include <OS/OSError.h>
#define localLog(...) OSReport("[BO-Net] " __VA_ARGS__)
#else
#define localLog(...) ((void)0)
#endif
// Ranked on the console: the search, the set's ping check, its end and what the servers are told of it. What GameBridge.cpp
// (FindOpponent, GET_MATCH_STATE), Ranked.cpp and GameplaySession.cpp (UpdateMatchQuality) do on the PC. The set's games
// are a two-player session's on the ports 1 and 2, as Direct's.
namespace wii {
namespace {
// The PC's texts (GameplaySession.h).
const char QualityText[]="Match quality low, aborted.",DesyncText[]="Game cancelled";
const MatchPort& match() { return *roomsCode::host->match; }
}
// The players are connected: the set the ticket stands for (GameSetup.cpp Begin).
void NetGame::rankedBegin(unsigned ms) {
    const unsigned other=1u-(ticket.localPort&1u);
    SetTicket& s=ticket.set;
    const bool ics=s.format.icsClause,strikes=s.format.mkIcsStrikes;
    s=SetTicket{};
    rankedFormat(s.format,ticket.starters,ticket.stages,ticket.rules.brawl[2]!=0);
    s.format.icsClause=ics; s.format.mkIcsStrikes=strikes;
    if(ticket.bans<=3) s.format.bans=ticket.bans;
    s.state.lastWinner=0xff; s.state.lastWinStage[0]=s.state.lastWinStage[1]=0xffff;
    s.firstGame=1; s.memberCount=1;
    s.ports[1]=s.members[1][0]=1;
    s.on=ticket.localPort<2;
    ping.begin(id->blind?BlindName:ticket.player[other].name,ms);
    quality=Quality{};
    ranked.pongs=room.pongs;
    ranked.inSet=true;
    ranked.over=ranked.shown=ranked.pastEarly=ranked.cancelled=false;
    *match().desynced=0;
    localLog("ranked: set %s, P%u against %s\n",ticket.id,ticket.localPort+1,ticket.player[other].name);
}
// The set ends here, for `kind` (report-leave's); the session closes once the game is off the match's screen.
void NetGame::rankedOver(const char* why,Byte endKind,const char* text,int early,const char* cause) {
    if(ranked.over) return;
    localLog("ranked: %s: %s\n",why?why:"set over",text);
    ranked.over=true;
    ranked.endKind=endKind; ranked.endText=text;
    if(!why || !ranked.inSet) return;
    ranked.inSet=false;
    reports.leave(ticket.id,why,false,early,cause);
    reports.result(ticket.id);
}
// This player leaves (Ranked.cpp OnCleanup): a set that is not decided is abandoned; before its first step it is not played.
void NetGame::rankedLeft(unsigned ms) {
    if(kind!=NetRanked || !ticket.id[0]) return;
    if(!connected) reports.leave(ticket.id,"left",true);
    else if(ranked.inSet) {
        reports.leave(ticket.id,"left",!ranked.shown && ping.freeLeave(ms,room.seen));
        reports.result(ticket.id);
    }
    ranked.inSet=false;
    ticket.id[0]=0;
}
void NetGame::rankedResult(Byte game) {
    if(!ranked.inSet) return;
    Reports::Player p[2];
    for(unsigned i=0;i<2;++i) p[i]={ticket.player[i].uid,last.kind[i],last.stocks[i],last.damage[i]};
    reports.game(ticket.id,game,last.winner<2?last.winner:-1,last.stage,last.frames,p);
    if(!set.over()) return;
    ranked.inSet=false;
    reports.result(ticket.id);
}
bool NetGame::rankedPing(SetView& v,unsigned ms) {
    if(kind!=NetRanked || room.index || armed || finished) return false;
    const GsMessage& p=room.peerSteps;
    return ping.holds(ms,p.ping?p.ping-1:-1,p.pingAnswer,v);
}
// After menu.tick: the search's ticket failed before the players were connected.
void NetGame::rankedFailed(unsigned ms) {
    if(connected || failed || !begun || !menu.needsClose) return;
    if(!ticket.id[0] || !unreachablePorts()) { fail(ticketError()); return; }
    // Matchmaking.cpp: "Connection attempt failed, looking for someone else."
    localLog("ranked: connect failed, searching again\n");
    rankedLeft(ms);
    begun=false; ranked.wanted=true; ranked.wantedAt=ms;
}
void NetGame::rankedTick(unsigned ms) {
    // The reports go out whatever is on the screen, a set's last ones after it too.
    static char text[Reports::MaxText];
    if(const unsigned n=reports.next(text,sizeof text,ms,rooms.online())) rooms.send(text,n);
    if(kind!=NetRanked) return;
    const unsigned screen=PPOM::g_block.local.screen;
    if(ranked.over) {
        if(screen==PPOM::SCREEN_MATCH) return;
        endGame();
        *match().desynced=0;
        return;
    }
    // (Matchmaking.cpp: a search started again at once waits for mm's interval instead of failing.)
    // A server that doesn't know the reports leaves them unanswered: no set is searched for that nobody could be told of.
    if(ranked.wanted && !begun && !failed) {
        if(!reports.heard && rooms.online()) {
            if(ms-ranked.wantedAt>8000) fail("Ranked is not on the Wii yet.");
        } else if(menu.net && menu.account && menu.ticket==Off && !menu.needsClose && !menu.opening && (!ranked.ticketAt || ms-ranked.ticketAt>=2100)) {
            begun=true; ranked.wanted=false; ranked.ticketAt=ms|1;
            menu.requestedMode=Ranked;
            const SearchAgain* again=ranked.again.requeue?&ranked.again:nullptr;
            menu.ticket=beginTicket(*menu.net,ms,*menu.account,Ranked,menu.lan,nullptr,0,again);
            localLog("ranked: searching%s\n",again?", first in the queue":"");
            ranked.again=SearchAgain{};
            if(menu.ticket!=Connecting) { menu.needsClose=true; fail(ticketError()); }
        } else if(ms-ranked.wantedAt>20000) fail(menu.loginNotice?menu.loginNotice:"Network unavailable.");
        return;
    }
    if(!connected) {
        if(!begun || failed) return;
        if(const GameTicket* t=gameTicket()) if(!same(t->id,ticket.id)) {
            ticket=*t;
            start=RoomStart64{};
            start.host=Byte((t->host?t->localPort:1u-(t->localPort&1u))+1);
            start.players=3;
        }
        return;
    }
    if(room.pongs!=ranked.pongs) { ranked.pongs=room.pongs; ping.pong(room.lastRtt); }
    const bool inMatch=armed==room.index+1 && room.barrier.started && !finished && screen==PPOM::SCREEN_MATCH;
    const unsigned played=inMatch?match().played():0;
    if(room.index || played>unsigned(Quality::Early)) ranked.pastEarly=true;
    const bool lost=menu.needsClose || !menu.inRoom || room.state==Left || room.state==Silent;
    if(set.over()) {                          // decided; its reports are on their way
        if(screen!=PPOM::SCREEN_MATCH) rankedOver(nullptr,Ranked64::EndIdle,"");
        return;
    }
    const int early=!ranked.pastEarly || quality.poorStart;
    const char* const cause=quality.by[Quality::Self]>quality.by[Quality::Link]?"self":"link";
    if(!armed && ping.ended(ms,lost,room.seen)) {
        // Declined, or left while that was free: nobody's fault. The game searches again by itself, without this opponent.
        chat::notice(ping.text,ms);
        rankedOver("ping_declined",Ranked64::EndSearch,ping.text);
        ranked.again=SearchAgain{};
        ranked.again.requeue=true;
        copyText(ranked.again.after,sizeof ranked.again.after,ticket.id);
        copyText(ranked.again.avoid[ranked.again.avoidCount++],sizeof ranked.again.avoid[0],ticket.player[1-(ticket.localPort&1)].uid);
        ranked.againAt=ms|1;
        return;
    }
    // The two games differ: the set is cancelled, as a PC's at its last desync allowed. A game that desynced is not played
    // again on a Wii (mesh_room.cpp).
    const rb::Match& stats=*match().rb->match;
    if(inMatch && (room.peerDesync || (stats.on && stats.desyncs))) {
        finished=true;
        ranked.cancelled=true;
        *match().desynced=2;
        rankedOver("desync",Ranked64::EndError,DesyncText);
        room.leave();
        return;
    }
    if(lost) {
        if(room.peerQuality) rankedOver("match_quality",Ranked64::EndError,QualityText,early,cause);
        else rankedOver("opponent_left",Ranked64::EndIdle,"",early);
        return;
    }
    if(set.stalled && !inMatch) { rankedOver("opponent_left",Ranked64::EndIdle,"",early); return; }
    if(!inMatch) { quality.game(); return; }
    // Once the game set is seen nothing is measured: the slow motion after it is the game's own.
    const unsigned frameMs=17;                // in a game packets are read once a frame (GameRoundTrip)
    if(match().setSeen() || !quality.tick(int(played),ms,room.pongs?room.rtt+frameMs:0,ping.result!=PingCheck::Both,stats.on?int(stats.waitMs):-1,!room.index)) return;
    char leave[128];
    Line l(leave,sizeof leave);
    l.add(R"(C{"t":"leave","v":1,"slot":)").num(ticket.localPort).add(R"(,"why":"match quality low","abort":"quality"})");
    for(unsigned i=0;i<3;++i) menu.net->send(leave,l.n,menu.net->peer);
    room.state=Left;                          // the game shows DISCONNECTED and ends, as when the other player leaves
    rankedOver("match_quality",Ranked64::EndError,QualityText,!ranked.pastEarly || quality.poorStart,quality.cause==Quality::Self?"self":"link");
}
// FIND_OPPONENT in Ranked, GET_MATCH_STATE while it runs or has just ended, GET_RANK; CLEANUP_CONNECTION is heard too
// (menu.cpp answers nothing).
bool NetGame::rankedCommand(const PPOM::Request& q,PPOM::Response& r,unsigned ms) {
    if(q.cmd==PPOM::CMD_CLEANUP_CONNECTION) {
        rankedLeft(ms);
        if(kind==NetRanked) reset();          // menu.cpp leaves the session and ends the ticket
        ranked.wanted=false; ranked.endKind=0;
        return false;
    }
    if(q.cmd==PPOM::CMD_GET_RANK) {
        reports.wanted=true;
        PPOM::RankInfo& i=*(PPOM::RankInfo*)r.payload;
        const Rating& k=reports.rank;
        i.state=k.state; i.hasChange=k.hasChange; i.rank=k.badge;
        i.rating=float(k.rating); i.setsPlayed=k.sets; i.change=k.hasChange?float(k.change):0;
        return true;
    }
    const bool find=q.cmd==PPOM::CMD_FIND_OPPONENT;
    if(find && ((const PPOM::FindOpponent*)q.payload)->mode!=PPOM::MODE_RANKED) { ranked.endKind=0; return false; }
    if(!find && (q.cmd!=PPOM::CMD_GET_MATCH_STATE || (kind!=NetRanked && !ranked.endKind))) return false;
    r.cmd=PPOM::CMD_GET_MATCH_STATE;
    PPOM::MatchState& m=*(PPOM::MatchState*)r.payload;
    if(find) {
        // Slippi's FIND_OPPONENT starts over: whatever ran before ends first.
        rankedLeft(ms);
        kind=NetRanked;
        endGame();
        kind=NetRanked;
        ranked.endKind=0; ranked.over=ranked.inSet=false;
        ranked.wanted=true; ranked.wantedAt=ms;
        reports.wanted=true;
        ticket.id[0]=0;
        start=RoomStart64{};
        if(!ranked.againAt || ms-ranked.againAt>=Ranked64::RequeueMs) ranked.again=SearchAgain{};
        ranked.againAt=0;
        reports.search();
    }
    if(kind!=NetRanked || ranked.over) {
        // The set ended: IDLE with `percent` 1 when the game searches again by itself, or the reason in red.
        m.mmState=ranked.endKind==Ranked64::EndError?PPOM::MM_ERROR:PPOM::MM_IDLE;
        m.percent=ranked.endKind==Ranked64::EndSearch;
        toUnits(m.errorText,PPOM::ERROR_LEN,ranked.endText);
        ranked.endKind=Ranked64::EndIdle; ranked.endText="";
        return true;
    }
    const TicketState t=menu.ticket;
    if(failed) { m.mmState=PPOM::MM_ERROR; toUnits(m.errorText,PPOM::ERROR_LEN,errorText,true); return true; }
    if(connected) {
        m.mmState=PPOM::MM_CONNECTION_SUCCESS; m.role=room.match.host?1:2; m.sessionPhase=3;
        const TicketPlayer& p=ticket.player[1-(ticket.localPort&1)];
        toUnits(m.peerName,PPOM::NAME_LEN,id->blind?BlindName:p.name); toUnits(m.peerCode,PPOM::CODE_LEN,p.code);
    } else if(begun && !menu.needsClose && (t==Draining || t==Matched || t==Punching || t==Settling || t==RawReady)) m.mmState=PPOM::MM_OPPONENT_CONNECTING;
    else m.mmState=PPOM::MM_MATCHMAKING;
    return true;
}
}
#endif
