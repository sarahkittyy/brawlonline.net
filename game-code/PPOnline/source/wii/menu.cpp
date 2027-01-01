#include "wii/menu.h"
#include "wii/stage_session.h"
#ifdef WII_PLAYER
#include "wii/game_log.h"
#include "wii/rooms_api.h"
#endif
#ifdef WII_LOCAL
#include <OS/OSError.h>
#endif
namespace wii {
Menu menu;
#ifndef WII_PLAYER
// The test fixture's invitation (staging.cpp stagingTick); a player's comes from the menu itself.
bool queueInvite(PPOM::Local& seat,Request mode,const char* code) {
    char prefix[4]={};
    unsigned number=PPOM::QUEUE_UNRANKED;
    if(mode==Direct) {
        if(!code) return false;
        unsigned n=0;
        while(n<4 && code[n]>='A' && code[n]<='Z') {
            prefix[n]=code[n]; ++n;
        }
        if(n<2 || code[n++]!='#' || code[n]<'1' || code[n]>'9') return false;
        number=0;
        while(code[n]) {
            if(n>=8 || code[n]<'0' || code[n]>'9') return false;
            number=number*10+unsigned(code[n++]-'0');
            if(number>9999) return false;
        }
    } else if(mode!=Unranked || (code && *code)) return false;
    for(unsigned i=0;i<4;++i) seat.directPrefix[i]=prefix[i];
    seat.directNumber=number;
    ++seat.directJoin; ++seat.seq;
    return true;
}
#endif
namespace {
void text(unsigned short* dst,const char* src,unsigned max) {
    unsigned bytes=0;
    while(src && bytes<max*4 && src[bytes]) ++bytes;
    displayText(dst,max,src,bytes,false);
}
static_assert(sizeof(Match::peerName)==sizeof(PPOM::MatchState::peerName),"name layout");
static_assert(sizeof(Match::peerCode)==sizeof(PPOM::MatchState::peerCode),"code layout");
template<unsigned N>
void copyText(unsigned short (&dst)[N],const unsigned short* src) {
    for(unsigned i=0;i<N;i++) dst[i]=src?src[i]:0;
}
}
// Names belong to network seats, independent of the local controller.
void Menu::fillPlayers(PPOM::Session& session) const {
    unsigned local=room.match.localPort-1, remote=room.match.remotePort-1;
    if(!inRoom || !account || session.numPlayers!=2 ||
       local>=2 || remote>=2 || local==remote) return;
    auto& me=session.players[local];
    auto& peer=session.players[remote];
    text(me.name,account->displayName,PPOM::NAME_LEN);
    text(me.code,account->connectCode,PPOM::CODE_LEN);
    copyText(peer.name,room.match.peerName);
    copyText(peer.code,room.match.peerCode);
}
static bool profileReady(const Identity& id,const char* endpoint) {
    unsigned char code[16];
    return id.uid && *id.uid && id.playKey && *id.playKey &&
           id.version && *id.version && id.engineVersion && *id.engineVersion &&
           id.game && *id.game && id.displayName && *id.displayName &&
           id.connectCode && lookupBytes(id.connectCode,code,sizeof(code)) &&
           endpoint && *endpoint;
}
bool Menu::connect(Transport& t,const Identity& id,const char* endpoint,unsigned ms) {
    if(net || opening || needsClose || !profileReady(id,endpoint)) return false;
    Phase phase=t.state();
    if(phase==Searching) return attach(t,id,endpoint);
    if(phase!=Opening) return false;
    opening=&t; openedAt=ms; account=&id; lan=endpoint;
    return true;
}
bool Menu::attach(Transport& t,const Identity& id,const char* endpoint) {
    if(net || opening || needsClose || t.state()!=Searching || !profileReady(id,endpoint)) return false;
    lockSeen=0;
    net=&t; account=&id; lan=endpoint;
    ticket=Off; inRoom=needsClose=false;
    return true;
}
static void leaveRoom() {
#ifdef WII_PLAYER
    if(roomsCode::meshOn()) { roomsCode::api->meshLeave(); return; }
#endif
    if(room.state!=Left && room.state!=Silent) room.leave();
}
void Menu::detach() {
    if(net) {
        if(inRoom) leaveRoom();
        cancelTicket();
    }
    inRoom=false; needsClose=false;
    ticket=Off; opening=net=nullptr; account=nullptr; lan=nullptr;
}
// Match GameBridge v10. Only publish the remote slot, and expire it
// using the last valid state message, independently of pings or inputs.
static short clampPos(int v) {
    return v < -4096 ? -4096 : v > 4096 ? 4096 : v;
}
static void pointers(PPOM::Local& loc,unsigned ms,bool active) {
    for(auto& c:loc.cursors) c={};
    auto& src=loc.ownCursor;
    auto& dst=room.local.stagePointer;
    dst={};
    if(!active || room.inputsActive || loc.screen==PPOM::SCREEN_MATCH) return;
    if(src.state==PPOM::CURSOR_ON && src.page<PPOM::SSS_PAGES)
        dst={clampPos(src.x),clampPos(src.y),src.page,src.turns,true};
    unsigned slot=room.match.remotePort-1;
    const auto& p=room.remote.stagePointer;
    if(slot<PPOM::SESSION_PLAYERS_LOCAL && slot+1!=room.match.localPort &&
       p.on && ms-room.stateAt<1000)
        loc.cursors[slot]={PPOM::CURSOR_ON,p.page,p.turns,0,p.x,p.y};
}
// Publish only the bridge-owned fields. Never clear the game's lock,
// controller settings or tag when the peer disconnects.
static void publishLocal(PPOM::Local& local,unsigned ms,bool active,bool disconnected) {
    bool connected=active && (room.state==Present || room.state==BothLocked);
    local.state=!active?PPOM::LS_NONE:!connected?PPOM::LS_CONNECTING:
        room.barrier.started && local.screen==PPOM::SCREEN_MATCH?PPOM::LS_IN_MATCH:PPOM::LS_CONNECTED;
    local.localPort=active?room.match.localPort-1:255;
    local.remoteReady=connected && room.remote.ready;
    local.disconnected=disconnected;
    copyText(local.peerName,active?room.match.peerName:nullptr);
    pointers(local,ms,active);
    ++local.seq;
}
#ifdef WII_PLAYER
// A 1v1 that ends before its fight leaves nothing else in the log. In hex: how it ended (RoomState: 3 they left, 4 silence), the
// milliseconds since the two reached each other, since their last good state and since their last packet; packets, the largest
// one's bytes, pieces; states taken, not understood, against what was agreed on (their setup is not our pick); pongs.
static void noteLost(RoomState why,unsigned ms) {
    const Lobby::Taken& t=room.taken;
    const unsigned came[]={why,ms-t.since,ms-room.heard,ms-t.lastAt,t.packets,t.largest,t.pieces,
        t.states,t.refused,t.differs,room.pongs};
    gamelog::note("lost before the fight",came,sizeof came/4);
    if(t.refused) gamelog::note("refused after",roomRefused);
}
#endif
void Menu::tick(PPOM::Mailbox& mb,unsigned ms,PPOM::Local* local) {
    now=ms;
    if(opening) {
        Phase phase=opening->state();
        if(phase==Searching && ms-openedAt<10000) {
            auto* bound=opening;
            opening=nullptr;
            if(!attach(*bound,*account,lan)) needsClose=true;
        } else if(phase!=Opening || ms-openedAt>=10000) needsClose=true;
        if(needsClose) { opening=nullptr; account=nullptr; lan=nullptr; }
    }
    if(net && !needsClose && ticket!=Off) {
        if(!inRoom) {
            ticket=pollTicket(ms);
            if(ticket==Matched) ticket=beginPeer(ms);
            if(ticket==RawReady) {
                inRoom=room.start(*net,ms);
#ifdef WII_PLAYER
                // 3 or 4 players, or 2 on other ports: the room block's session, behind the same lobby.
                if(inRoom && roomsCode::api && roomsCode::api->meshBegin(*net,ms)<0) inRoom=false;
#endif
                if(!inRoom) needsClose=true;
            } else if(ticket>=Cancelled && ticket<=IoError) {
                needsClose=true;
#ifdef WII_PLAYER
                gamelog::note("no link:",ticketError());
#endif
            }
        }
        if(inRoom) {
#ifdef WII_PLAYER
            RoomState s=roomsCode::meshOn()?roomsCode::api->meshStep(ms):room.step(ms);
#else
            RoomState s=room.step(ms);
#endif
            if(s==Silent || s==Left) {
#ifdef WII_PLAYER
                if(!room.inputsActive && !roomsCode::meshOn()) noteLost(s,ms);
#endif
                needsClose=true;
            }
        }
    }
    if(local) {
        if(inRoom && !needsClose && !room.inputsActive && !room.agreed.configured &&
#ifdef WII_PLAYER
           !roomsCode::meshOn() &&
#endif
           (room.state==Present || room.state==BothLocked))
            selectFromGame(room,*local,lockSeen);
        publishLocal(*local,ms,inRoom && !needsClose,inRoom && needsClose);
    }
    // GameBridge::Service: in order, one answer at a time, never over an unread one. The game's
    // ring has four slots: requests it wrote over are lost, the others still count.
    if(mb.reqWrite<mb.reqRead) mb.reqRead=mb.reqWrite;
    if(mb.reqWrite-mb.reqRead>unsigned(PPOM::REQ_SLOTS)) {
#ifdef WII_LOCAL
        OSReport("[BO-Local] mailbox lost %u requests\n",mb.reqWrite-mb.reqRead-PPOM::REQ_SLOTS);
#endif
        mb.reqRead=mb.reqWrite-PPOM::REQ_SLOTS;
    }
    while(mb.reqRead!=mb.reqWrite && mb.req[mb.reqRead%PPOM::REQ_SLOTS].seq!=mb.reqRead+1) {
        ++mb.reqRead;
    }
    if(mb.reqRead==mb.reqWrite) return;
    const PPOM::Request& req=mb.req[mb.reqRead%PPOM::REQ_SLOTS];
    if(req.cmd!=PPOM::CMD_CLEANUP_CONNECTION && mb.respCount!=mb.respSeen) return;
    ++mb.reqRead;
    if(req.cmd==PPOM::CMD_CLEANUP_CONNECTION) {
#ifdef WII_PLAYER
        roomsCode::command(req,mb.resp,ms);   // a 2v2 search hears it too (it answers nothing)
#endif
        if(local) {
            lockSeen=local->lockIn.seq;
            publishLocal(*local,ms,false,false);
        }
        if(net && ticket!=Off) {
            if(inRoom) leaveRoom();
            cancelTicket(); needsClose=true; inRoom=false;
        }
        return;
    }
    PPOM::Response& r=mb.resp;
    r.seq=req.seq; r.cmd=req.cmd; r.status=0;
    for(auto& b:r.payload) b=0;
#ifdef WII_PLAYER
    if(roomsCode::command(req,r,ms)) { ++mb.respCount; return; }
#endif
    if(req.cmd==PPOM::CMD_GET_ONLINE_STATUS) {
        auto& status=*(PPOM::OnlineStatus*)r.payload;
        if(net && account && !needsClose) {
            status.state=1;
            text(status.name,account->displayName,PPOM::NAME_LEN);
            text(status.code,account->connectCode,PPOM::CODE_LEN);
        }
    } else if(req.cmd==PPOM::CMD_SEARCH_GAMES) {
        auto& games=*(PPOM::SearchGamesInfo*)r.payload;
        games.only=games.count=1;
    } else if(req.cmd==PPOM::CMD_FIND_OPPONENT || req.cmd==PPOM::CMD_GET_MATCH_STATE) {
        r.cmd=PPOM::CMD_GET_MATCH_STATE;
        auto& status=*(PPOM::MatchState*)r.payload;
        const char* error=nullptr;
        if(req.cmd==PPOM::CMD_FIND_OPPONENT) {
            const auto& q=*(const PPOM::FindOpponent*)req.payload;
            unsigned char encoded[32];
            unsigned count=0;
            if(q.mode!=PPOM::MODE_DIRECT && q.mode!=PPOM::MODE_UNRANKED)
                error="Rooms could not be loaded.";        // Ranked and 2v2 are in their block (rooms_load.cpp)
            else if(opening) error="Network starting. Try again.";
            else if(!net && needsClose) error="Network unavailable.";
            else if(!account || !net) error=loginNotice ? loginNotice : "Wii sign-in required.";
            else if(ticket!=Off || needsClose) error="Close the previous session first.";
            else {
                if(q.mode==PPOM::MODE_DIRECT) {
                    char code[PPOM::CODE_LEN+1]={};
                    // As GameBridge::ReadCode: accept the game's full-width keypad.
                    for(int i=0;i<PPOM::CODE_LEN && q.code[i];++i) {
                        unsigned ch=q.code[i];
                        if(ch>=0xff01 && ch<=0xff5e) ch-=0xfee0;
                        if(ch>='a' && ch<='z') ch-='a'-'A';
                        code[i]=ch<128?char(ch):'?';
                    }
                    count=lookupBytes(code,encoded,sizeof(encoded));
                    if(!count || code[PPOM::CODE_LEN-1]) error="Invalid connect code.";
                }
                if(!error) {
                    requestedMode=q.mode==PPOM::MODE_DIRECT?Direct:Unranked;
                    ticket=beginTicket(*net,ms,*account,requestedMode,
                                       lan,encoded,count);
                    if(ticket!=Connecting) needsClose=true;
                }
            }
        }
        if(!error && needsClose) error=*ticketError()?ticketError():"Connection ended.";
        if(!error && ticket!=Off) {
            if(const Match* match=ticketResult()) {
                copyText(status.peerName,match->peerName);
                copyText(status.peerCode,match->peerCode);
                status.role=match->host?1:2;
            }
        }
        if(error) {
            status.mmState=PPOM::MM_ERROR;
            text(status.errorText,error,PPOM::ERROR_LEN);
        } else if(inRoom && (room.state==Present || room.state==BothLocked)) {
            status.mmState=PPOM::MM_CONNECTION_SUCCESS;
            status.role=room.match.host?1:2;
            status.sessionPhase=3;
        } else if(ticket>=Matched) status.mmState=PPOM::MM_OPPONENT_CONNECTING;
        else if(ticket!=Off) status.mmState=PPOM::MM_MATCHMAKING;
    } else r.status=1;
    ++mb.respCount;
}
}
