#ifdef WII_PLAYER
#include "wii/net_game.h"
#include "wii/chat_api.h"
// Before rooms_host.h, whose `room` is the lobby: LOCAL has a field of that name.
static void localPhase(PPOM::Local& local,unsigned char phase) { local.room=phase; }
#ifdef WII_ROOMS_BLOCK
#include "wii/rooms_host.h"
#endif
#include <memory.h>
#ifdef WII_LOCAL
#include <OS/OSError.h>
#define localLog(...) OSReport("[BO-Net] " __VA_ARGS__)
#else
#define localLog(...) ((void)0)
#endif
namespace wii {
NetGame netGame;
namespace {
constexpr Byte RandomCoin=0x29;
bool pointer(unsigned a,unsigned n=4) {
    return !(a&3) && ((a>=0x80004000 && a<=0x81800000-n) || (a>=0x90000000 && a<=0x93400000-n));
}
unsigned word(unsigned a) { return *(volatile unsigned*)a; }
unsigned ticks() { unsigned t; asm volatile("mftb %0":"=r"(t)); return t; }
// What everyone is shown of a player who locked in on RANDOM (PPOM COSTUME_RANDOM).
Byte shownCostume(unsigned css,unsigned costume) { return Byte(css==RandomCoin?costume|PPOM::COSTUME_RANDOM:costume); }
const RoomPlayer64* member(unsigned port) { return rooms.inRoom && rooms.view.slot[port].present?&rooms.view.slot[port]:nullptr; }
void number(Byte* at,unsigned v) { at[0]=Byte(v>>8); at[1]=Byte(v); }
// UTF-8 for the game's byte texts: the basic plane only, whole characters, NUL-filled.
void plainName(char* out,unsigned cap,const char* s) {
    unsigned n=0;
    while(*s) {
        unsigned k=1;
        while((s[k]&0xc0)==0x80) ++k;
        const bool big=k>3;
        if(n+(big?1:k)>=cap) break;
        if(big) out[n++]='?'; else for(unsigned i=0;i<k;++i) out[n++]=s[i];
        s+=k;
    }
    while(n<cap) out[n++]=0;
}
}

// ---- life of a session
void NetGame::begin(const Identity& who) {
    id=&who;
    rooms.begin(who,*this);
}
const char* NetGame::account(bool name) const { return !id?"":name?id->displayName:id->connectCode; }
void NetGame::reset() {
    kind=NetNone;
    begun=failed=finished=connected=false;
    armed=pickers=setupError=0;
    lastWinner=0xff;
    lockSeen=0;
    errorText[0]=0;
    for(Byte& w:wins) w=0;
    set.on=false;
    for(Held& h:held) h={{false,0,0xff,0xff},0};
}
void NetGame::fail(const char* why) {
    failed=true;
    copyText(errorText,sizeof errorText,why && *why?why:"Could not connect to players.");
    localLog("failed: %s\n",errorText);
}
bool NetGame::startGame(const RoomStart64& s) {
    if(!menu.account || !menu.lan) return false;
    reset();
    kind=NetRoom;
    start=s;
    pickers=s.pickers;
    localLog("room game: host P%u players %x pickers %x\n",s.host,s.players,s.pickers);
    return true;
}
void NetGame::endGame() {
    if(kind==NetNone) return;
    localLog("session over\n");
    // As the game's own CLEANUP: the peers are told, the socket is bound again outside the match.
    if(menu.net && menu.ticket!=Off) {
        if(mesh.on) mesh.leave();
        else if(menu.inRoom && room.state!=Left && room.state!=Silent) room.leave();
        cancelTicket();
        menu.needsClose=true;
        menu.inRoom=false;
    }
    reset();
}
bool NetGame::searching() { return (kind==NetTwos && !failed) || connected; }
bool NetGame::rankedSet() { return kind==NetRanked && connected; }
void NetGame::message(const Json& root,unsigned ms) {
    if(root.at("type").is("account-call-resp")) { reports.answered(root,ms); return; }
    // A 2v2 match is off: another player's connect failed (Rooms.cpp TwosOff, GameplaySession.cpp TwosMatchOff).
    if(root.at("type").is("twos-off")) {
        char match[128];
        root.at("matchId").text(match,sizeof match);
        if(kind==NetTwos && connected && match[0] && same(match,ticket.id) && !room.index && !twos.played && !twosInMatch())
            twosEnd(Twos64::EndSearch,"Couldn't connect",0,ms);
        return;
    }
    chat::receive(root,ms);
}
void NetGame::notice(const char* line) { chat::notice(line,nowMs); }
void NetGame::lost() { chat::lost(); }
// Every frame: chat goes over this connection, for rooms and for Direct and Unranked alike.
void NetGame::chatTick(unsigned ms) {
    // Another game signed in with this account (a PC's) took the connection. A search started here takes it back, and so
    // do a Ranked set's reports: they have no other way out.
    const bool searches=menu.ticket!=Off;
    if((searches && !searched) || reports.pending()) rooms.resume(ms);
    searched=searches;
    const unsigned screen=PPOM::g_block.local.screen;
    const bool up=menu.inRoom && !menu.needsClose && (room.state==Present || room.state==BothLocked);
    if(up!=chatUp) { chatUp=up; chat::matchUp(up); if(!up) chat::leaveMatch(); }
    chat::where(screen==PPOM::SCREEN_ONLINE_CSS || screen==PPOM::SCREEN_ROOM || screen==PPOM::SCREEN_ONLINE_BUSY,screen==PPOM::SCREEN_MATCH);
    chat::tick(ms,rooms.online());
    unsigned n;
    while(const char* text=chat::next(n)) { if(!rooms.send(text,n)) break; chat::sent(); }
}
GameReport NetGame::report() {
    GameReport g={};
    if(kind!=NetRoom) return g;
    const unsigned screen=PPOM::g_block.local.screen;
    g.failed=failed; g.text=errorText; g.unreachable=failed?Byte(unreachablePorts()):0;
    g.active=connected && menu.inRoom && !menu.needsClose;
    g.inMatch=g.active && armed==room.index+1 && room.barrier.local.atS && !finished;
    g.results=PPOM::g_block.local.results!=0;
    g.afterMatch=finished && screen==PPOM::SCREEN_MATCH && !g.results;
    g.setupReady=armed==room.index+1 && !finished;
    g.pickers=pickers;
    for(unsigned i=0;i<4;++i) g.wins[i]=wins[i];
    g.set=set.on; g.setDone=set.on && set.over();
    if(mesh.on) {
        g.quitLeft=mesh.out==MeshGame::Quit; g.unheard=mesh.s.unheard;
        // Out of it (a quit, a desync) and off the match's screen: this session is over here, in the middle of a set too.
        if(mesh.out && screen!=PPOM::SCREEN_MATCH) g.active=false;
    }
    return g;
}
bool NetGame::goesOn() const { return kind==NetNone || (kind==NetTwos && !twos.endKind) || (set.on && !set.over()); }
void NetGame::tick(unsigned ms) {
    if(!id) return;
    nowMs=ms;
    if(const RoomPlayer64* me=rooms.inRoom && rooms.view.you>=1 && rooms.view.you<=4?member(rooms.view.you-1):nullptr) roomTeam=me->team;
    if(mesh.on) {
        mesh.s.pointer=room.local.stagePointer;
        // This player left a match the others play on: no result here (GameBridge, quit_left).
        if(mesh.out && connected && !finished) { finished=true; pickers=0; last=GameEnd64{}; last.winner=0xff; }
    }
    chatTick(ms);
    rooms.screen(PPOM::g_block.local.screen,ms);
    rooms.tick(ms,true);
    twosTick(ms);
    rankedTick(ms);
    if(kind==NetRoom && !begun && !failed && menu.net && menu.account && menu.ticket==Off && !menu.needsClose && !menu.opening) {
        Byte code[8];
        const unsigned n=roomBytes(start.code,code,sizeof code);
        begun=true;
        menu.requestedMode=RoomGame;
        menu.ticket=beginTicket(*menu.net,ms,*menu.account,RoomGame,menu.lan,code,n);
        if(menu.ticket!=Connecting) { menu.needsClose=true; fail(ticketError()); }
    }
}

// ---- the next game's setup (GameplaySession MaybeDecideSetup)
const Pick* NetGame::lockOf(unsigned port) const {
    if(!connected) return nullptr;
    if(mesh.on) {
        if(port>3) return nullptr;
        if(port==mesh.s.local) return &mesh.s.mine;
        const MeshRoom::One& o=mesh.s.one[port];
        return o.expected && !o.left && o.seen?&o.lock:nullptr;
    }
    if(port+1==room.match.localPort) return &room.local;
    if(port+1==room.match.remotePort && room.seen) return &room.remote;
    return nullptr;
}
void NetGame::takeLock(const PPOM::Local& local) {
    const PPOM::LockIn& l=local.lockIn;
    if(!l.seq || l.seq==lockSeen || room.agreed.configured || l.ready>1 || (l.ready && local.lockPad>=PPOM::CSS_PADS)) return;
    Pick p={};
    p.stagePointer=room.local.stagePointer;
    p.kind=p.css=255; p.stage=65535;
    // The room counts its games, this session its own from 1.
    const Byte game=kind==NetRoom && l.game?Byte(l.game-rooms.game+1):l.game;
    if(l.ready && game==room.index+1) {
        p.ready=true; p.game=game;
        p.css=l.cssChar; p.kind=l.charKind; p.costume=l.costume; p.stage=l.stagePick;
        p.asl=unsigned(l.asl)|(l.asl&128?0u:unsigned(local.lockAslHigh)<<8);
        memcpy(p.controls,&local.own,sizeof p.controls);
        p.controls[1]=0;        // the tag's rumble stays here, as on a PC
        p.controls[59]=local.lockPad>=4?PPOM::PV_WII:0;
    } else if(kind==NetTwos && game==room.index+1 && l.charKind!=0xff) {
        // 2v2: the coin placed on the CSS goes to the others as a lock-in that is not ready (their panels show it).
        p.game=game; p.css=l.cssChar; p.kind=l.charKind; p.costume=l.costume;
    }
    // A room's game: the player's colour is the room's slot's (GameBridge.cpp, s_room_team), the CSS has no team control.
    if(mesh.on?mesh.s.select(p,roomTeam):room.select(p)) { lockSeen=l.seq; localLog("lock ready=%u game=%u stage=%u\n",unsigned(p.ready),p.game,p.stage); }
}
unsigned NetGame::randomStage() {
    if(!pool.count) pool=poolStages;
    unsigned fresh=0;
    for(unsigned i=0;i<pool.count;++i) fresh+=pool.id[i]!=poolLast;
    const unsigned choose=(ticks()*2654435761u>>8)%(fresh?fresh:pool.count);
    unsigned k=0;
    for(unsigned i=0;i<pool.count;++i) if((!fresh || pool.id[i]!=poolLast) && k++==choose) return pool.id[i];
    return DefaultStages[0];
}
void NetGame::noteStage(unsigned stage) {
    poolLast=Byte(stage);
    if(!pool.count) pool=poolStages;
    unsigned n=0;
    for(unsigned i=0;i<pool.count;++i) if(pool.id[i]!=stage) pool.id[n++]=pool.id[i];
    pool.count=Byte(n);
}
void NetGame::setWorld(SetWorld& w,unsigned ms) const {
    w=SetWorld{};
    w.ms=ms; w.random=ticks()*2654435761u>>8;
    w.game=Byte(room.index+1);
    w.playing=!connected || finished || room.agreed.configured;
    for(unsigned i=0;i<4;++i) w.lock[i]=held[i].lock;
    w.peer=room.peerSteps;
    if(set.teams()) for(unsigned i=0;i<4;++i) if(mesh.on && mesh.s.one[i].expected) w.team[i]=&mesh.s.one[i].team_;
}
void NetGame::setTick(unsigned ms) {
    for(unsigned i=0;i<4;++i) {
        const Pick* p=lockOf(i);
        if(!p || finished) continue;
        Held& h=held[i];
        h.lock.ready=p->ready;                // a lock taken back, or a new game: the character stays known
        if(p->ready) h={{true,Byte(p->game),Byte(p->kind),Byte(p->css)},Byte(p->costume)};
    }
    if(!set.on || finished) return;
    SetWorld w;
    setWorld(w,ms);
    if(mesh.on && set.teams()) set.publish(w.game,mesh.s.team_);      // goes out with the next state, every 50 ms
    GsMessage mine;
    set.publish(w.game,mine);
    if(kind==NetRanked && ping.on && ping.own>=0) { mine.ping=(unsigned short)(ping.own+1); mine.pingAnswer=ping.answer; }
    bool changed=mine.game!=room.steps.game || mine.ping!=room.steps.ping || mine.pingAnswer!=room.steps.pingAnswer || mine.asl!=room.steps.asl || mine.aslHigh!=room.steps.aslHigh ||
        mine.actions.count!=room.steps.actions.count;
    for(unsigned i=0;!changed && i<mine.actions.count;++i) changed=mine.actions.stage[i]!=room.steps.actions.stage[i];
    if(changed) { room.steps=mine; room.sent-=50; }
    if(kind!=NetRoom) return;
    w.playing=armed==room.index+1 && room.barrier.local.atS;
    StepReport64 report;
    if(set.takeReport(w,report)) {
        RoomRequest64 r;
        r.op=Op::Step; r.game=report.game; r.flag=report.started;
        for(unsigned s=0;s<2;++s) {
            r.actionCount[s]=report.actions[s].count;
            for(unsigned i=0;i<report.actions[s].count;++i) r.actions[s][i]=report.actions[s].stage[i];
        }
        rooms.sendRequest(r);
    }
}
void NetGame::reportSetGame(Byte game,Byte side,unsigned stage) {
    RoomRequest64 r;
    r.op=Op::Result; r.game=game; r.winnerSide=side; r.stage=Byte(stage<256?stage:0);
    rooms.sendRequest(r);
    localLog("set game %u: side %u on %u, score %u-%u\n",game,side,stage,set.state.wins[0],set.state.wins[1]);
}
// GP_FETCH_STEP (GameBridge.cpp GameStepResponse).
void NetGame::stepAnswer(PPOM::Response& r,unsigned ms) {
    static_assert(sizeof(PPOM::GameStep)<=sizeof r.payload,"mailbox");
    PPOM::GameStep& g=*(PPOM::GameStep*)r.payload;
    memset(&g,0,sizeof g);
    if(kind==NetNone || !set.on) return;
    SetWorld w;
    static SetView v;                         // off the game thread's stack
    setWorld(w,ms);
    if(!rankedPing(v,ms)) set.view(w,v);
    if(v.active && (v.toSss || v.type==StepChar)) ranked.shown=true;        // from here a leave counts
    g.pingMs=v.pingMs; g.pingMine=v.pingMine; g.pingPeer=v.pingPeer;
    g.active=v.active; g.type=v.type; g.myTurn=v.myTurn; g.count=v.count; g.toSss=v.toSss; g.mayLock=v.mayLock;
    g.seconds=v.seconds; g.timeUp=v.timeUp;
    if(!v.active) return;
    g.nKinds=Byte(v.selectable.count<sizeof g.kinds?v.selectable.count:sizeof g.kinds);
    for(unsigned i=0;i<g.nKinds;++i) g.kinds[i]=v.selectable.id[i];
    toUnits(g.text,64,v.text);
    if(!set.teams()) for(unsigned i=0;i<4 && g.pvCount<2;++i) {        // the stage select shows the players of a 1v1 set only
        if(held[i].lock.kind==0xff) continue;
        auto& p=g.pv[g.pvCount];
        p.present=1; p.charKind=held[i].lock.kind; p.costume=shownCostume(held[i].lock.css,held[i].costume);
        p.local=i==ticket.localPort;
        const bool hide=kind==NetRanked && id->blind && !p.local;
        toUnits(p.name,PPOM::NAME_LEN,hide?BlindName:ticket.player[i].name);
        if(hide) g.hiddenNames|=Byte(1u<<i);  // "[Hidden]" under their damage (match_hud.cpp)
        g.pvPort[g.pvCount++]=Byte(i+1);
    }
    if(v.page.count<=sizeof g.page) { g.nPage=v.page.count; for(unsigned i=0;i<v.page.count;++i) g.page[i]=v.page.id[i]; }
}
// The decided stage to everyone. Teams are the room's, each player's colour is in their lock-in.
bool NetGame::setup(unsigned stage,unsigned asl) {
    const unsigned random=ticks()*2654435761u^ticks()>>7;
    if(!mesh.on) return room.configure(room.index?room.agreed.seed:random,stage,asl);
    const bool ok=mesh.s.configure(stage,asl,start.teams,start.teamColors,random,kind==NetTwos?twosSplit(room.index+1):nullptr);
    setupError=mesh.s.setupError;
    return ok;
}
bool NetGame::decide(unsigned ms) {
    if(set.on) {
        SetWorld w;
        unsigned stage,asl;
        setWorld(w,ms);
        if(!set.decide(w,stage,asl) || !setup(stage,asl)) return false;
        localLog("setup: set game %u stage %u\n",set.setGame(w.game),stage);
        return true;
    }
    const unsigned choosers=!ticket.anyonePicks?pickers:mesh.on?mesh.s.here():1u<<(room.match.localPort-1)|1u<<(room.match.remotePort-1);
    unsigned short picks[4]={0xffff,0xffff,0xffff,0xffff};
    bool pending=false;
    for(unsigned i=0;i<4;++i) {
        const Pick* p=lockOf(i);
        if(!p) continue;
        if(p->stage==PPOM::STAGE_PENDING || (ticket.anyonePicks && p->stage==0xffff)) pending=pending || (choosers>>i&1);
        else picks[i]=(unsigned short)p->stage;
    }
    int port=stagePickPort(choosers,picks);
    if(pending && port<0) return false;
    unsigned stage,asl=0;
    if(port>=0 && ticket.fromStages && !poolStages.has(picks[port])) port=-1;
    if(port>=0) { stage=picks[port]; if(ticket.alternates) asl=lockOf(unsigned(port))->asl; }
    else stage=randomStage();
    if(!setup(stage,asl)) return false;
    localLog("setup: game %u stage %u (%s)\n",room.index+1,stage,port>=0?"picked":"random");
    return true;
}
bool NetGame::matchTick(unsigned ms) {
    if(kind==NetNone || !menu.inRoom || (room.state!=Present && room.state!=BothLocked)) return false;
    if(!connected) {
        // The players are connected: from here the ticket is the session's.
        if(!gameTicket()) return false;
        ticket=*gameTicket();
        ticket.host=ticket.player[ticket.localPort].present && start.host==ticket.localPort+1;
        connected=true;
        lockSeen=0;
        if(!same(poolKey,start.code) || poolStages.count!=ticket.stages.count) pool.count=poolLast=0;
        copyText(poolKey,sizeof poolKey,start.code);
        poolStages=ticket.stages;
        if(!poolStages.count) for(Byte s:DefaultStages) poolStages.add(s);
        if(kind==NetRanked) rankedBegin(ms);
        set.begin(ticket,start.host-1u);
        if(kind==NetRanked && id->blind) set.callOther(BlindName);
        set.together=kind==NetRanked;
        if(set.on) localLog("set: best of %u from game %u\n",set.format.bestOf,set.setGame(1));
        localLog("connected: P%u of %u, host %u\n",ticket.localPort+1,ticket.count,unsigned(ticket.host));
    }
    // staging.cpp has moved on to the set's next game.
    if(finished && armed==room.index) finished=false;
    takeLock(PPOM::g_block.local);
    setTick(ms);
    if(armed==room.index+1 || finished) return false;
    if(room.state==BothLocked && room.match.host && !room.agreed.configured && !decide(ms)) return false;
    if(room.state!=BothLocked || !room.agreed.configured) return false;   // (the host's init block may come later: staging.cpp takeInit)
    setupError=0;
    noteStage(room.agreed.setup.stage);
    armed=Byte(room.index+1);
    return true;
}

// ---- the end of a game (GameplaySession ReadGameResult)
// Pure read for the loop-top timeout check and the later confirmed result.
void NetGame::readResult(GameEnd64& e,bool timedOut) {
    const PPOM::Session& s=PPOM::g_block.session;
    const unsigned limit=timedOut?s.special.ledgeGrabLimit:0;
    const unsigned global=word(0x805a00e0),mode=pointer(global,0x20)?word(global+8):0,info=pointer(global,0x20)?word(global+0x18):0;
    const Byte* mm=pointer(mode,0x208)?(const Byte*)mode:nullptr;
    const bool clock=mm && (mm[9]>>5)!=1;
    PortEnd ends[4]={};
    unsigned ports=0;
    const unsigned entries=word(0x80624780),count=word(0x80624784);
    if(pointer(entries) && count<=9) for(unsigned k=0;k<count;++k) {
        const unsigned at=entries+k*0x244,port=word(at+0x58),owner=word(at+0x28);
        if(port>3 || word(at+4)==~0u || !pointer(owner)) continue;
        const unsigned data=word(owner);
        if(!pointer(data,0x38) || !s.players[port].present || (ports>>port&1)) continue;
        ports|=1u<<port;
        e.kind[port]=s.players[port].charKind;
        e.team[port]=s.teams?s.players[port].team:NoTeam;
        e.stocks[port]=short(word(data+0x34));
        e.damage[port]=*(float*)(data+0x24);
        if(s.gone[port] || (s.quitPorts>>port&1)) continue;
        e.present[port]=true;
        PortEnd& p=ends[port];
        p.present=true; p.team=e.team[port]; p.stocks=e.stocks[port]; p.damage=e.damage[port];
        p.overLimit=limit && pointer(data,0x8f4) && word(data+0x8f0)>limit;
        p.out=p.stocks>0?0:s.players[port].out;
        if(clock && mm && pointer(info,0x24+4*0x2ac)) {
            const Byte* r=(const Byte*)(info+0x24+port*0x2ac);
            if(r[0]==mm[0x98+port*0x5c] && r[0x0e]<4) p.scorePlace=Byte(r[0x0e]+1);
        }
    }
    e.leftWithStocks=s.play.leftWithStocks;
    unsigned n=0,a=0,b=0;
    for(unsigned i=0;i<4;++i) if(ports>>i&1) { if(!n++) a=i; b=i; }
    const Outcome o=n==2?decideDuel(a,b,ends):decideOutcome(s.teams!=0,ends);
    e.winner=o.winner; e.pickers=o.pickers;
    for(unsigned i=0;i<4;++i) e.place[i]=o.place[i];
}
bool NetGame::timeoutDecided() {
    GameEnd64 e={};
    readResult(e,true);
    return e.winner<4;
}
void NetGame::gameOver(bool quit,unsigned frames,bool timedOut) {
    if(kind==NetNone || finished || !connected) return;
    finished=true;
    const PPOM::Session& s=PPOM::g_block.session;
    GameEnd64& e=last;
    e=GameEnd64{};
    e.stage=(unsigned short)room.agreed.setup.stage;
    e.frames=frames;
    e.quitter=0xff;
    readResult(e,timedOut);
    if(quit && kind==NetRanked && (s.quitBy==1 || s.quitBy==2)) {      // a quit in Ranked loses that game
        e.quit=true; e.quitter=Byte(s.quitBy-1);
        e.winner=Byte(2-s.quitBy); e.pickers=Byte(1u<<e.quitter);
    } else if(quit && s.quitBy>=1 && s.quitBy<=4) {
        e.quit=true; e.quitter=Byte(s.quitBy-1); e.runback=s.quitRunback!=0;
        e.winner=0xff;
        localLog("quit by P%u runback %u\n",s.quitBy,unsigned(e.runback));
        pickers=0;
        if(set.on) {                          // the game did not happen: it is played again
            const Byte game=set.setGame(Byte(room.index+1));
            set.notCounted();
            if(!e.runback) reportSetGame(game,253,e.stage);
        }
        if(kind==NetTwos) twosOver();
        return;
    }
    lastWinner=e.winner;
    pickers=e.pickers;
    if(e.winner<4) for(unsigned i=0;i<4;++i) if(e.place[i]==1 && wins[i]<255) ++wins[i];
    if(set.on) {
        const Byte game=set.setGame(Byte(room.index+1));
        const int side=set.result(e.winner,e.stage);
        if(kind==NetRanked) rankedResult(game);
        else if(side>=0) reportSetGame(game,Byte(side),e.stage);
    }
    localLog("game %u over: winner %x pickers %x stocks %d %d\n",room.index+1,e.winner,e.pickers,e.stocks[0],e.stocks[1]);
    if(kind==NetTwos) twosOver();
}

// ---- SESSION and LOCAL (GameBridge SyncSession)
void NetGame::roomView(PPOM::Session& s) const {
    const RoomView64& v=rooms.view;
    const bool active=connected && kind==NetRoom;
    s.mode=v.twos?PPOM::MODE_TWOS:PPOM::MODE_TEAMS;
    s.game=Byte(rooms.game+(active?room.index+(finished?1:0):0));
    for(unsigned i=0;i<4;++i) {
        PPOM::SessionPlayer& p=s.players[i];
        if(!active) p.picksStage=rooms.pickers()>>i&1;
        unsigned bits=0;
        if(v.open[i]) bits|=PPOM::SLOT_OPEN;
        if(v.hosts[i] || v.host==i+1) bits|=PPOM::SLOT_HOST;
        p.roomTeam=PPOM::TEAM_NONE; p.roomChar=0xff;
        if(const RoomPlayer64* m=member(i)) {
            const unsigned won=m->wins+(active?wins[i]:rooms.unsettled[i]);
            p.roomWins=Byte(won<255?won:255);
            const Pick* lock=active?lockOf(i):nullptr;
            bits|=PPOM::SLOT_TAKEN;
            if(m->ready) bits|=PPOM::SLOT_READY;
            if(m->inGame && !lock) bits|=PPOM::SLOT_IN_GAME;
            if(m->sittingOut) bits|=PPOM::SLOT_SITTING_OUT;
            if(m->watching) bits|=PPOM::SLOT_WATCHING;
            // (never SLOT_PAIR_ROOM: this game plays no pair room, so its partner never plays one with it; rooms.cpp writeHello)
            p.roomTeam=m->team;
            if(lock) {
                if(lock->ready && !finished) {
                    bits|=PPOM::SLOT_READY;
                    p.roomChar=Byte(lock->kind); p.roomCostume=shownCostume(lock->css,lock->costume); p.roomStocks=lock->controls[57];
                }
            } else if(m->character>=0) {
                p.roomChar=Byte(m->character); p.roomCostume=Byte(m->costume<0?0:m->costume); p.roomStocks=m->ready?m->stocks:0;
            }
            if(!p.name[0]) { toUnits(p.name,PPOM::NAME_LEN,m->name); toUnits(p.code,PPOM::CODE_LEN,m->code); }
            if(!lock && m->ready) s.special.roomHp[i]=m->hp;
        }
        p.roomSlot=Byte(bits);
    }
    s.roomFlags=Byte(PPOM::RF_IN|(v.isPublic||v.invite?PPOM::RF_PUBLIC:0)|(v.teams?PPOM::RF_TEAMS:0)|(v.teamColors?PPOM::RF_TEAM_COLORS:0)|
        (v.twos?PPOM::RF_TWOS:0)|(v.friends||v.invite?PPOM::RF_FRIENDS:0)|(v.randomTeams?PPOM::RF_RANDOM_TEAMS:0));
    for(unsigned i=0;i<4;++i) s.roomCode[i]=v.code[i];
    s.roomHost=Byte(v.host-1); s.roomStatus=v.state; s.roomMode=v.mode;
    PPOM::RoomPlay& r=s.play;
    r.valid=1; r.bestOf=v.ruleset.bestOf; r.stageChoice=v.ruleset.choice;
    r.custom=!v.ruleset.code[0] && !same(v.ruleset.name,"P+ default");
    for(unsigned i=0;i<6;++i) r.code[i]=v.ruleset.code[i];
    plainName(r.name,sizeof r.name,v.ruleset.name);
    r.winner=0xff;
    if(v.set.on) {
        r.setOn=1; r.setGame=v.set.game;
        for(unsigned i=0;i<2;++i) { r.score[i]=v.set.score[i]; r.sides[i]=Byte(v.set.sides[i]-1); r.sideSlots[i]=v.set.sideSlots[i]; }
        r.setFlags=Byte((v.set.paused?PPOM::SET_PAUSED:0)|(v.set.canResume?PPOM::SET_CAN_RESUME:0)|(v.set.finished?PPOM::SET_FINISHED:0));
        r.winner=v.set.finished?v.set.winner:0xff;
    }
    memcpy(s.stages.starters,v.ruleset.starters,32);
    memcpy(s.stages.counterpicks,v.ruleset.counterpicks,32);
    s.special.bans=v.ruleset.bans; s.special.dsr=v.ruleset.dsr; s.special.alternates=v.ruleset.alternates;
    s.special.strikeCount=v.ruleset.strikeCount;
    for(unsigned i=0;i<v.ruleset.strikeCount;++i) s.special.strikes[i]=v.ruleset.strikes[i];
}
void NetGame::sessionBytes(PPOM::Session& s,const PPOM::Local& local,unsigned) const {
    memset(&s,0,sizeof s);
    s.stageKind=0xffff; s.lastWinner=0xff;
    for(PPOM::SessionPlayer& p:s.players) { p.team=PPOM::TEAM_NONE; p.charKind=0; }
    const MatchRules* rules=rooms.inRoom?&rooms.view.rules:nullptr;
    if(connected) {
        rules=&ticket.rules;
        const bool ready=armed==room.index+1 && !finished && room.agreed.configured;
        s.state=ready?PPOM::SS_MATCH_READY:PPOM::SS_LOBBY;
        s.game=Byte(room.index+1+(finished?1:0));
        s.lastWinner=lastWinner;
        s.setupError=setupError;
        s.numPlayers=ticket.count;
        if(ready && mesh.on && mesh.s.setup.teams) s.teams=mesh.s.setup.colors?PPOM::TEAMS_COLORS:PPOM::TEAMS_RAINBOW;
        for(unsigned i=0;i<4;++i) {
            PPOM::SessionPlayer& p=s.players[i];
            p.charKind=0xff;
            p.picksStage=(ticket.anyonePicks?ticket.player[i].present:pickers>>i&1)?1:0;
            if(!ticket.player[i].present) continue;
            toUnits(p.name,PPOM::NAME_LEN,ticket.player[i].name);
            toUnits(p.code,PPOM::CODE_LEN,ticket.player[i].code);
            if(!ready || (mesh.on?!mesh.s.setup.port[i].present:i>1)) continue;
            const Fighter& f=mesh.on?mesh.s.setup.port[i].f:room.agreed.setup.player[i];
            if(s.teams) p.team=mesh.s.setup.port[i].team;
            p.present=1; p.charKind=Byte(f.kind); p.costume=Byte(f.costume);
            memcpy(&p.pv,f.controls,sizeof f.controls);
            s.numPlayers=Byte(i+1);           // the highest port, not the count: the game builds the match up to it
        }
        if(ready) {
            const unsigned asl=room.agreed.setup.asl;
            s.stageKind=(unsigned short)room.agreed.setup.stage;
            s.asl=Byte(asl); s.special.aslHigh=asl&128?0:Byte(asl>>8);
        }
    }
    // A 2v2 party while its group plays: SESSION is the group's four, not the party's two (GameBridge PutTwosLobby).
    const bool group=kind==NetTwos && connected;
    if(rooms.inRoom && !group) roomView(s);
    if(group) twosLobby(s,local);
    if(rules && rules->valid()) {
        memcpy(&s.rules,rules->main,32);
        memcpy(s.special.rows,rules->special,8);
        s.special.staminaType=rules->special[8];
        s.special.scoreDisplay=rules->brawl[0]; s.special.hideDamage=rules->brawl[1]; s.special.mkClause=rules->brawl[2];
        s.special.ledgeGrabLimit=rules->ledgeGrabLimit;
    }
}
void NetGame::publish(unsigned ms) {
    if(!id) return;
    PPOM::Block& block=PPOM::g_block;
    PPOM::Local& local=block.local;
    // A failure Menu::tick just saw, before the socket is taken down for it.
    if(kind==NetTwos) twosFailed(ms);
    else if(kind==NetRanked) rankedFailed(ms);
    else if(kind!=NetNone && begun && !connected && !failed && menu.needsClose) fail(ticketError());
    const PPOM::LockIn& l=local.lockIn;
    if(l.seq) {
        const Byte* extra=(const Byte*)&local.ownExtra;
        rooms.lock(l.ready!=0,l.game,l.charKind,shownCostume(l.cssChar,l.costume),local.own.stocks,(unsigned short)(extra[0]<<8|extra[1]),ms);
        if(l.ready) for(unsigned i=0;i<PPOM::TAG_CHARS;++i) lastTag[i]=local.own.flags&PPOM::PV_TAG?local.own.tag[i]:0;
    }
    localPhase(local,rooms.phase);
    twosLocal(local,ms);
    if(!menu.inRoom && rooms.inRoom) local.localPort=Byte(rooms.view.you-1);
    if(finished) local.disconnected=0;        // the others leaving after the result is no disconnect
    if(mesh.on && local.screen!=PPOM::SCREEN_MATCH) for(unsigned i=0;i<4;++i) {
        const MeshRoom::One& o=mesh.s.one[i];
        if(i<PPOM::SESSION_PLAYERS_LOCAL && o.expected && !o.left && o.cursor.on && ms-o.heard<1000)
            local.cursors[i]={PPOM::CURSOR_ON,o.cursor.page,o.cursor.turns,0,o.cursor.x,o.cursor.y};
    }
    // Direct and Unranked write SESSION themselves, and nobody does while a match runs.
    const bool other=kind==NetNone && menu.ticket!=Off && menu.requestedMode<=Direct;
    const bool ours=!other && (rooms.inRoom || kind!=NetNone || published);
    if(!ours || (local.screen==PPOM::SCREEN_MATCH && connected && !finished)) return;
    static PPOM::Session next;
    sessionBytes(next,local,ms);
    published=rooms.inRoom || kind!=NetNone;
    next.seq=block.session.seq;
    const unsigned *a=(const unsigned*)&next,*b=(const unsigned*)&block.session;
    unsigned i=0;
    while(i<sizeof next/4 && a[i]==b[i]) ++i;
    if(i==sizeof next/4) return;
    ++next.seq;
    memcpy(&block.session,&next,sizeof next);
}

// ---- the game's requests
bool NetGame::command(const PPOM::Request& q,PPOM::Response& r,unsigned ms) {
    if(!id) return false;
    if(twosCommand(q,r,ms) || rankedCommand(q,r,ms)) return true;
    if(q.cmd==PPOM::CMD_GET_ONLINE_STATUS) {
        PPOM::OnlineStatus& s=*(PPOM::OnlineStatus*)r.payload;
        s.state=1;
        toUnits(s.name,PPOM::NAME_LEN,id->displayName);
        toUnits(s.code,PPOM::CODE_LEN,id->connectCode);
        for(unsigned i=0;i<PPOM::TAG_CHARS;++i) s.lastTag[i]=lastTag[i];
        return true;
    }
    if(q.cmd==PPOM::CMD_RULESETS) {
        rooms.wantRulesets(ms);
        PPOM::RulesetList& l=*(PPOM::RulesetList*)r.payload;
        l.state=rooms.listState; l.count=rooms.listCount; l.serial=rooms.listSerial;
        for(unsigned i=0;i<rooms.listCount && i<15;++i) {
            for(unsigned k=0;k<6;++k) l.entries[i].code[k]=rooms.list[i].code[k];
            plainName(l.entries[i].name,sizeof l.entries[i].name,rooms.list[i].name);
        }
        return true;
    }
    if(q.cmd==PPOM::CMD_GP_FETCH_STEP) { stepAnswer(r,ms); return true; }
    if(q.cmd==PPOM::CMD_GP_COMPLETE_STEP) {
        const Byte* p=(const Byte*)q.payload;
        SetWorld w;
        setWorld(w,ms);
        const bool ok=set.on && (p[0]>=PingCheck::ActPlay?kind==NetRanked && ping.act(p[0]):set.act(p[0],p[1]|unsigned(p[2])<<8,w));
        localLog("step: stage %u %s\n",p[0],ok?"taken":"refused");
        r.status=ok?0:0xff;
        return true;
    }
    if(q.cmd!=PPOM::CMD_ROOM) return false;
    const PPOM::RoomRequest& in=*(const PPOM::RoomRequest*)q.payload;
    RoomRequest64 ask;
    const Byte arg=in.arg,arg2=in.arg2;
    bool ok=true;
    switch(in.op) {
    case PPOM::ROOM_POLL: break;
    case PPOM::ROOM_CREATE:
        ask.op=Op::Create; ask.twos=arg==2; ask.flag=arg==1; ask.remembered=!ask.twos; break;
    case PPOM::ROOM_JOIN:
        ask.op=Op::Join;
        if(!roomCode(in.code,PPOM::CODE_LEN,ask.code,4)) { ask.code[0]='?'; ask.code[1]=0; }
        break;
    case PPOM::ROOM_LEAVE: ask.op=Op::Leave; break;
    case PPOM::ROOM_SLOT: ask.op=Op::Slot; ask.slot=Byte(arg+1); ask.flag=arg2!=0; ok=arg<4; break;
    case PPOM::ROOM_TEAMS: ask.op=Op::Teams; ask.flag=arg!=0; ask.colors=arg==2 || arg==4; ask.random=arg==3 || arg==4; ok=arg<=4; break;
    case PPOM::ROOM_PUBLIC: ask.op=Op::Public; ask.flag=arg==1; ask.friends=arg==2; ask.invite=arg==3; ok=arg<=3; break;
    case PPOM::ROOM_TEAM: ask.op=Op::Team; ask.team=arg; ok=arg<3; break;
    case PPOM::ROOM_RULES: {
        const PPOM::RoomRulesRequest& p=*(const PPOM::RoomRulesRequest*)q.payload;
        ask.op=Op::Rules;
        memcpy(ask.rules.main,&p.rules,32);
        memset(ask.rules.main+20,0,4);        // restoreFrames is no rule
        memcpy(ask.rules.special,p.special,8);
        ask.rules.special[8]=p.staminaType;
        ask.rules.brawl[0]=p.scoreDisplay; ask.rules.brawl[1]=p.hideDamage; ask.rules.brawl[2]=p.mkClause;
        // The console rules menu has no controls for these PC launcher settings.
        ask.rules.icsFdClause=rooms.view.rules.icsFdClause;
        ask.rules.ledgeGrabLimit=rooms.view.rules.ledgeGrabLimit;
        ok=checkRules(ask.rules);
        break;
    }
    case PPOM::ROOM_SET: ask.op=Op::Set; ask.flag=arg!=0; break;
    case PPOM::ROOM_RULESET: ask.op=Op::Ruleset; if(in.code[0]) ok=roomCode(in.code,PPOM::CODE_LEN,ask.code,6); break;
    case PPOM::ROOM_BEST_OF: ask.op=Op::BestOf; ask.bestOf=arg; ok=!arg || arg==3 || arg==5 || arg==7; break;
    case PPOM::ROOM_STAGES: {
        const PPOM::RoomStagesRequest& p=*(const PPOM::RoomStagesRequest*)q.payload;
        ask.op=Op::Stages; ask.choice=p.choice;
        memcpy(ask.starters,p.stages.starters,32); memcpy(ask.counterpicks,p.stages.counterpicks,32);
        ok=p.choice==LoserPicks || p.choice==LoserPicksList || p.choice==0xff;
        break;
    }
    case PPOM::ROOM_SIT_OUT: ask.op=Op::SitOut; ask.slot=Byte(arg+1); ask.flag=arg2!=0; ok=arg<4; break;
    case PPOM::ROOM_FORMAT: {
        const PPOM::RoomFormatRequest& p=*(const PPOM::RoomFormatRequest*)q.payload;
        ask.op=Op::Format; ask.choice=p.choice; ask.bans=p.bans; ask.dsr=p.dsr!=0; ask.alternates=p.alternates!=0; ask.strikeCount=p.strikeCount;
        ok=p.choice<=AnyonePicks && p.bans<=3 && p.strikeCount<=PPOM::MAX_STRIKE_TURNS;
        for(unsigned i=0;ok && i<p.strikeCount;++i) { ask.strikes[i]=p.strikes[i]; ok=p.strikes[i]!=0; }
        break;
    }
    default: ok=false;
    }
    if(ok) rooms.submit(ask,ms);
    PPOM::RoomStatus& s=*(PPOM::RoomStatus*)r.payload;
    bool red;
    const char* line=rooms.line(red,ms);
    r.status=ok?0:0xff;
    s.phase=rooms.phase; s.error=red;
    s.localPort=rooms.inRoom?Byte(rooms.view.you-1):0xff;
    s.serial=rooms.serial;
    toUnits(s.text,64,line);
    return true;
}

// ---- 2v2 (docs/design/2v2.md): the search, the group's ready-up between its games, its end. What GameBridge.cpp
// (FindOpponent, GET_MATCH_STATE, PutTwosLobby), Matchmaking.cpp (a failed connect) and GameplaySession.cpp (Twos())
// do on the PC. The match itself is the session of four (mesh_game.h).
bool NetGame::twosInMatch() const { return connected && mesh.on && armed==room.index+1 && mesh.s.status.atS && !finished; }
bool NetGame::twosLocked() const { return connected && mesh.on && !finished && mesh.s.mine.ready && mesh.s.mine.game==room.index+1; }
// TwosSplitFor: game 1 the most even split, every later game the most even one that is not the last game's.
const Byte* NetGame::twosSplit(unsigned game) const { return ticket.splits[ticket.splitCount>1 && game>=1?(game-1)%2:0]; }
void NetGame::twosEnd(Byte endKind,const char* text,Byte avoid,unsigned ms) {
    if(twos.endKind) return;
    twos.endKind=endKind;
    copyText(twos.endText,sizeof twos.endText,text);
    localLog("2v2: the group ended: %s (%s)\n",text,endKind==Twos64::EndSearch?"searching again":"back to the party");
    if(mesh.on && !mesh.out && !twos.leaveSent) mesh.s.leave("2v2 group ended");
    twos.leaveSent=true;
    twos.readyUntil=0;
    if(endKind!=Twos64::EndSearch) return;
    // The search after it goes first in the queue, without the players it could not connect to.
    SearchAgain& a=twos.again;
    a=SearchAgain{};
    a.requeue=true;
    copyText(a.after,sizeof a.after,ticket.id);
    for(unsigned i=0;i<4 && a.avoidCount<3;++i)
        if((avoid>>i&1) && ticket.player[i].present && !ticket.player[i].local) copyText(a.avoid[a.avoidCount++],sizeof a.avoid[0],ticket.player[i].uid);
    twos.againAt=ms|1;
}
// After menu.tick: the search's ticket failed before the four were connected.
void NetGame::twosFailed(unsigned ms) {
    if(connected || failed) return;
    if(begun && menu.needsClose) {
        // Matchmaking.cpp: "Connection attempt failed, looking for someone else." The players it could not reach are
        // kept out of the next groups (and that match is off for the others, mm's twos-off), the search goes first.
        const unsigned missing=unreachablePorts();
        if(missing && ticket.id[0]) {
            SearchAgain& a=twos.again;
            a=SearchAgain{};
            a.requeue=true;
            copyText(a.after,sizeof a.after,ticket.id);
            for(unsigned i=0;i<4 && a.avoidCount<3;++i)
                if((missing>>i&1) && ticket.player[i].present) copyText(a.avoid[a.avoidCount++],sizeof a.avoid[0],ticket.player[i].uid);
            localLog("2v2: connect failed (ports %x), searching again\n",missing);
            ticket.id[0]=0;
            begun=false; twos.wanted=true; twos.wantedAt=ms;
            return;
        }
        fail(ticketError());
        return;
    }
    if(twos.wanted && ms-twos.wantedAt>20000) fail(menu.loginNotice?menu.loginNotice:"Network unavailable.");
}
// The match is over for this player (GameplaySession EndRunning): the next game's ready-up, or the group's end.
void NetGame::twosOver() {
    twos.played=true;
    if(mesh.on && mesh.out==MeshGame::Quit) { twosEnd(Twos64::EndIdle,"",0,nowMs); return; }
    char text[200];
    Line line(text,sizeof text);
    bool any=false,ended=false;
    for(unsigned i=0;i<4;++i) {
        const MeshRoom::One& o=mesh.s.one[i];
        if(!o.expected || !o.left) continue;
        twos.leftSeen|=Byte(1u<<i);
        // Surviving peers send the group-end notice as they return
        // to their parties. They did not abandon the match.
        if(o.why==2) { ended=true; continue; }
        if(any) line.add(" & ");
        if(ticket.player[i].name[0]) line.add(ticket.player[i].name); else line.add("P").num(i+1);
        any=true;
    }
    if(any) { line.add(" left"); twosEnd(Twos64::EndSearch,text,0,nowMs); }
    else if(ended) twosEnd(Twos64::EndSearch,"The group broke up",0,nowMs);
    else twos.readyUntil=(nowMs+Twos64::ReadyMs)|1;
}
void NetGame::twosTick(unsigned ms) {
    if(kind!=NetTwos) return;
    // The group is over: its session closes once the game is off the match's screen (GameBridge's Cleanup).
    if(twos.endKind) { if(PPOM::g_block.local.screen!=PPOM::SCREEN_MATCH) endGame(); return; }
    // (Matchmaking.cpp: a search started again at once waits for mm's interval, TICKET_INTERVAL_MS, instead of failing.)
    if(twos.wanted && !begun && !failed && menu.net && menu.account && menu.ticket==Off && !menu.needsClose && !menu.opening &&
       (!twos.ticketAt || ms-twos.ticketAt>=2100)) {
        begun=true; twos.wanted=false; twos.ticketAt=ms|1;
        menu.requestedMode=Twos;
        const SearchAgain* again=twos.again.requeue || twos.again.avoidCount?&twos.again:nullptr;
        menu.ticket=beginTicket(*menu.net,ms,*menu.account,Twos,menu.lan,twos.code,twos.codeN,again);
        localLog("2v2: searching%s%s, %u avoided\n",twos.codeN?" with the party":"",again && again->requeue?", first in the queue":"",again?again->avoidCount:0u);
        twos.again=SearchAgain{};
        if(menu.ticket!=Connecting) { menu.needsClose=true; fail(ticketError()); }
        return;
    }
    if(begun && !connected) {
        // The four are being connected: the ticket is kept for a failed connect, the decider is P1 (mm's isHost, port 1).
        if(const GameTicket* t=gameTicket()) if(!same(t->id,ticket.id)) {
            ticket=*t;
            start=RoomStart64{};
            start.host=Byte((t->host?t->localPort:0)+1);
            start.teams=true;
            for(unsigned i=0;i<4;++i) if(t->player[i].present) start.players|=Byte(1u<<i);
        }
        return;
    }
    if(!connected || !mesh.on) return;
    // This player left its match (the quit of 3 or 4) or its game desynced: back to the party.
    if(mesh.out) { twosEnd(Twos64::EndIdle,"",0,ms); return; }
    const bool inMatch=twosInMatch();
    Byte left=0;
    for(unsigned i=0;i<4;++i) if(mesh.s.one[i].expected && mesh.s.one[i].left) left|=Byte(1u<<i);
    const Byte fresh=Byte(left&~twos.leftSeen);
    twos.leftSeen=left;
    // Between games the four play together or not at all (OnPeerLeft); in a match they play it out (twosOver).
    if(fresh && !inMatch) {
        // The first end's notice counts (EndTwos): a player who left or did not ready, before the others who left for it.
        unsigned port=4;
        for(unsigned why=0;why<3 && port>3;++why) {
            const Byte order[3]={1,0,2};
            for(unsigned i=0;i<4 && port>3;++i) if((fresh>>i&1) && mesh.s.one[i].why==order[why]) port=i;
        }
        if(port>3) { port=0; while(!(fresh>>port&1)) ++port; }
        const MeshRoom::One& o=mesh.s.one[port];
        char text[200];
        Line line(text,sizeof text);
        if(o.why==2) line.add("The group broke up");
        else {
            if(ticket.player[port].name[0]) line.add(ticket.player[port].name); else line.add("P").num(port+1);
            line.add(o.why==1?" didn't ready":" left");
        }
        // Before game 1 everyone searched to get here: all search again. Later only who is ready for the next game.
        twosEnd((!room.index && !twos.played) || twosLocked()?Twos64::EndSearch:Twos64::EndIdle,text,0,ms);
        return;
    }
    // The session is lost: a match that could not start is searched again without those never heard from.
    if(menu.needsClose || !menu.inRoom) {
        const bool alone=mesh.s.here()==1u<<mesh.s.local && !mesh.s.aborted;
        twosEnd(Twos64::EndSearch,alone?"The other players left":"Couldn't connect",alone?0:mesh.s.unheard,ms);
        return;
    }
    // Game 1 is readied on the CSS too, from the moment everyone is heard.
    if(!twos.readyUntil && !twos.played && mesh.s.allSeen()) twos.readyUntil=(ms+Twos64::ReadyMs)|1;
    if(!inMatch && twos.readyUntil && int(ms-twos.readyUntil)>=0 && !twosLocked() && armed!=room.index+1) {
        localLog("2v2: not ready for game %u within 45 s: leaving the group\n",room.index+1+(finished?1:0));
        mesh.s.leave("2v2 ready timeout");
        twos.leaveSent=true;
        twosEnd(Twos64::EndIdle,"Removed - didn't ready in time",0,ms);
    }
}
// LOCAL between games: the seconds left to ready up, and who is ready (GameBridge L_READY_SECONDS, L_READY_PORTS).
void NetGame::twosLocal(PPOM::Local& local,unsigned ms) const {
    local.readySeconds=local.readyPorts=0;
    if(kind!=NetTwos || !connected || !mesh.on || twos.endKind || twosInMatch()) return;
    if(twos.readyUntil) {
        const int left=int(twos.readyUntil-ms),secs=left<=0?0:(left+999)/1000;
        local.readySeconds=Byte(secs>99?99:secs);
    }
    const unsigned next=room.index+1+(finished?1:0);
    unsigned ports=twosLocked()?1u<<mesh.s.local:0;
    for(unsigned i=0;i<4;++i) {
        const MeshRoom::One& o=mesh.s.one[i];
        if(o.expected && !o.left && o.placedReady && o.placedKind!=0xff && o.placedGame==next) ports|=1u<<i;
    }
    local.readyPorts=Byte(ports);
}
// SESSION's room fields while the group plays: the four as a room's members, their characters and the next game's
// teams, RF_TWOS without RF_IN (GameBridge PutTwosLobby).
void NetGame::twosLobby(PPOM::Session& s,const PPOM::Local& local) const {
    s.mode=PPOM::MODE_TWOS;
    const unsigned next=room.index+1+(finished?1:0);
    const Byte* split=twosSplit(next);
    for(unsigned i=0;i<4;++i) {
        PPOM::SessionPlayer& p=s.players[i];
        p.roomSlot=0; p.roomTeam=PPOM::TEAM_NONE; p.roomChar=0xff; p.roomCostume=0; p.roomStocks=0;
        if(!ticket.player[i].present) continue;
        unsigned k,css,costume,game;
        bool ready;
        if(i==ticket.localPort) {
            const PPOM::LockIn& l=local.lockIn;
            k=l.seq?l.charKind:0xff; css=l.cssChar; costume=l.costume; game=l.game; ready=l.ready!=0;
        } else {
            const MeshRoom::One& o=mesh.s.one[i];
            if(!o.expected || o.left) continue;
            k=o.placedKind; css=o.placedCss; costume=o.placedCostume; game=o.placedGame; ready=o.placedReady;
        }
        unsigned bits=PPOM::SLOT_OPEN|PPOM::SLOT_TAKEN;
        if(k!=0xff) {
            if(ready && game==next) bits|=PPOM::SLOT_READY;
            p.roomChar=Byte(k); p.roomCostume=shownCostume(css,costume);
        }
        p.roomTeam=split[i]<PPOM::TEAM_COUNT?split[i]:Byte(PPOM::TEAM_NONE);
        p.roomSlot=Byte(bits);
    }
    s.roomFlags=PPOM::RF_TWOS;
}
// FIND_OPPONENT in the 2v2 queue and GET_MATCH_STATE while it runs; CLEANUP_CONNECTION is heard too (menu.cpp answers nothing).
bool NetGame::twosCommand(const PPOM::Request& q,PPOM::Response& r,unsigned ms) {
    if(q.cmd==PPOM::CMD_CLEANUP_CONNECTION) {
        if(kind==NetTwos) reset();             // menu.cpp leaves the session and ends the ticket
        twos.wanted=false; twos.endKind=0;
        return false;
    }
    const bool find=q.cmd==PPOM::CMD_FIND_OPPONENT && ((const PPOM::FindOpponent*)q.payload)->mode==PPOM::MODE_TWOS;
    if(!find && (q.cmd!=PPOM::CMD_GET_MATCH_STATE || (kind!=NetTwos && !twos.endKind))) return false;
    r.cmd=PPOM::CMD_GET_MATCH_STATE;
    PPOM::MatchState& m=*(PPOM::MatchState*)r.payload;
    if(find) {
        // Slippi's FIND_OPPONENT starts over: whatever ran before ends first (Client::Cleanup), then the search,
        // once the socket is free again (twosTick).
        kind=NetTwos;
        endGame();
        kind=NetTwos;
        twos.endKind=0;
        twos.wanted=true; twos.wantedAt=ms;
        twos.played=twos.leaveSent=false;
        twos.readyUntil=0; twos.leftSeen=0;
        ticket.id[0]=0;
        start=RoomStart64{};
        // The party's code (a room code): its players search together. None: alone.
        const PPOM::FindOpponent& f=*(const PPOM::FindOpponent*)q.payload;
        char code[5];
        twos.codeN=roomCode(f.code,PPOM::CODE_LEN,code,4)?Byte(roomBytes(code,twos.code,sizeof twos.code)):0;
        // The search after a group broke up, within 30 s of it: first in the queue, without those it could not reach.
        if(!twos.againAt || ms-twos.againAt>=Twos64::RequeueMs) twos.again=SearchAgain{};
        twos.againAt=0;
    }
    if(kind!=NetTwos) {
        // The group ended: IDLE, `percent` says what comes next, the error text the line to show. Once.
        m.mmState=PPOM::MM_IDLE; m.percent=twos.endKind;
        toUnits(m.errorText,PPOM::ERROR_LEN,twos.endText);
        twos.endKind=0;
        return true;
    }
    const TicketState t=menu.ticket;
    if(failed) { m.mmState=PPOM::MM_ERROR; toUnits(m.errorText,PPOM::ERROR_LEN,errorText,true); }
    else if(connected) { m.mmState=PPOM::MM_CONNECTION_SUCCESS; m.role=room.match.host?1:2; m.sessionPhase=3; }
    else if(begun && !menu.needsClose && (t==Draining || t==Matched || t==Punching || t==Settling || t==RawReady)) m.mmState=PPOM::MM_OPPONENT_CONNECTING;
    else m.mmState=PPOM::MM_MATCHMAKING;
    return true;
}
}
#endif
