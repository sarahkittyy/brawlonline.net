#pragma once
#include "wii/rooms.h"
#include "wii/menu.h"
#include "wii/ranked_play.h"
#include "ppom.h"
// Room games, Ranked and 2v2 on the console: what the PC client's GameBridge.cpp, OnlineClient.cpp
// and the lobby half of GameplaySession.cpp do between the game, the rooms and a match.
// Direct and Unranked stay with Menu and gameTick.
namespace wii {
enum NetKind : Byte { NetNone=0,NetRoom,NetRanked,NetTwos };
// How a game of this session ended, by in-game port.
struct GameEnd64 {
    Byte winner,pickers,place[4],team[4],kind[4],leftWithStocks;    // winner: a port, 0xfe a draw, 0xff not counted
    bool present[4],quit,runback;
    Byte quitter;                                                   // a port, 0xff none
    short stocks[4];
    float damage[4];
    unsigned short stage;
    unsigned frames;
};
// A 2v2 search and its group (docs/design/2v2.md; GameBridge.cpp, GameplaySession.cpp Twos()).
struct Twos64 {
    enum : Byte { EndNone=0,EndSearch=1,EndIdle=2 };             // MatchState.percent
    enum : unsigned { ReadyMs=45000,RequeueMs=30000 };           // TWOS_READY_SECONDS, TWOS_REQUEUE_WINDOW
    bool wanted,played,leaveSent;             // a search to start once the socket is free; a game of the group ended; our leave went out
    Byte codeN,code[8];                       // the party's code as the keypad's bytes, 0: alone
    unsigned wantedAt,readyUntil,againAt;     // readyUntil 0: no ready-up runs
    unsigned ticketAt;                        // the last 2v2 ticket: mm takes one an account every 2 s
    SearchAgain again;                        // taken by a 2v2 search within RequeueMs of againAt
    Byte leftSeen;                            // ports seen gone
    Byte endKind; char endText[200];          // the group's end, until GET_MATCH_STATE has said it
};
// A Ranked search and its set (Ranked.cpp, GameBridge.cpp). The set itself is SetPlay's, as a room's.
struct Ranked64 {
    enum : Byte { EndNone=0,EndSearch,EndIdle,EndError };
    enum : unsigned { RequeueMs=30000 };
    bool wanted,over,inSet;                   // a search to start once the socket is free; the session is over; the set is not decided and nobody has left it
    bool shown,pastEarly,cancelled;           // the other player's name or the stage select was seen; the set's first seconds are over; by a desync
    unsigned wantedAt,ticketAt,againAt,pongs;
    SearchAgain again;                        // taken by a search within RequeueMs of againAt
    Byte endKind; const char* endText;        // until GET_MATCH_STATE has said it
};
struct NetGame : RoomsHost {
    // Once per frame, around the match code's own tick (online.cpp).
    void begin(const Identity& id);
    void tick(unsigned ms);                   // the connection, the rooms, a search to start
    bool matchTick(unsigned ms);              // true: the next game is agreed, a fresh round starts
    void publish(unsigned ms);                // LOCAL's room fields and SESSION, after Menu::tick
    bool command(const PPOM::Request& q,PPOM::Response& r,unsigned ms);   // true: answered here
    bool owns() const { return kind!=NetNone; }
    bool goesOn() const;                      // after a game: another one in the same session
    static bool timeoutDecided();
    static void readResult(GameEnd64& e,bool timedOut);   // how the game stands now, from its own memory
    void gameOver(bool quit,unsigned frames,bool timedOut); // Game Set, or the quit that ends the match
    const char* account(bool name) const;
    // --- RoomsHost
    bool startGame(const RoomStart64&) override;
    void endGame() override;
    GameReport report() override;
    bool searching() override;
    bool rankedSet() override;
    void message(const Json& root,unsigned ms) override;
    void notice(const char* line) override;
    void lost() override;

    NetKind kind;
    bool begun,failed,finished;               // the ticket is out; no session came of it; this game's end is known
    Byte armed;                               // the session game (from 1) SESSION says is ready
    char errorText[201];
    RoomStart64 start;
    GameTicket ticket;                        // the session's, from the moment the players connect
    bool connected;                           // `ticket` is valid: a session
    unsigned lockSeen;
    Byte pickers,wins[4],lastWinner,setupError;
    GameEnd64 last;
    SetPlay set;                              // the session plays a best-of set
    const Identity* id;
    Twos64 twos;
    Ranked64 ranked;
    Reports reports;
private:
    // net_ranked.cpp
    bool rankedCommand(const PPOM::Request& q,PPOM::Response& r,unsigned ms);
    void rankedTick(unsigned ms);
    void rankedBegin(unsigned ms);
    void rankedFailed(unsigned ms);
    void rankedOver(const char* kind,Byte endKind,const char* text,int early=-1,const char* cause=nullptr);
    void rankedLeft(unsigned ms);
    void rankedResult(Byte game);
    bool rankedPing(SetView& v,unsigned ms);
    PingCheck ping;
    Quality quality;
    bool twosCommand(const PPOM::Request& q,PPOM::Response& r,unsigned ms);
    void twosTick(unsigned ms);
    void twosEnd(Byte kind,const char* text,Byte avoid,unsigned ms);
    void twosFailed(unsigned ms);
    void twosOver();
    void twosLobby(PPOM::Session& s,const PPOM::Local& local) const;
    void twosLocal(PPOM::Local& local,unsigned ms) const;
    bool twosInMatch() const;
    bool twosLocked() const;
    const Byte* twosSplit(unsigned game) const;
    void fail(const char* why);
    void chatTick(unsigned ms);
    bool chatUp,searched; unsigned nowMs;
    void reset();
    bool decide(unsigned ms);
    bool setup(unsigned stage,unsigned asl);
    void noteStage(unsigned stage);
    unsigned randomStage();
    void takeLock(const PPOM::Local& local);
    const Pick* lockOf(unsigned port) const;
    void setWorld(SetWorld& w,unsigned ms) const;
    void stepAnswer(PPOM::Response& r,unsigned ms);
    void setTick(unsigned ms);
    void reportSetGame(Byte game,Byte side,unsigned stage);
    struct Held { SetLock lock; Byte costume; } held[4];      // each player's last lock-in, also the last game's
    void sessionBytes(PPOM::Session& s,const PPOM::Local& local,unsigned ms) const;
    void roomView(PPOM::Session& s) const;
    StageList pool;
    char poolKey[5];
    Byte poolLast;
    StageList poolStages;
    unsigned short lastTag[PPOM::TAG_CHARS];
    bool published;
    Byte roomTeam=NoTeam;                     // this player's colour in the room, kept while in it
};
extern NetGame netGame;
}
