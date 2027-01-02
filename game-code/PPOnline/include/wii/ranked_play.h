#pragma once
#include "wii/set_play.h"
#include "wii/json.h"
// Ranked around its set, as the PC client has it: the ping check before game 1 (GameSetup.cpp), the match quality
// (PeerData.cpp, UpdateMatchQuality) and the reports to the accounts service (Ranked.cpp), which go through mm
// (docs/rooms-protocol.md, "Accounts calls"). No game address and no network here.
namespace wii {
const char BlindName[]="????";                // Ranked Opponent: Blind (prefs.h), as the PC's Ranked.h
struct PingCheck {
    enum : unsigned { AskMs=180,Samples=8,MeasureMs=3000,GiveUpMs=8000,AnswerSeconds=15,WaitSeconds=15,LingerMs=1500,
        CancelMs=1000,StuckMs=15000 };
    enum Answer : Byte { None=0,Play=1,Cancel=2 };
    enum Result : Byte { Pending,Clear,Both,Declined };
    enum : Byte { ActPlay=0xf1,ActCancel=0xf2 };             // GP_COMPLETE_STEP's
    bool on,timedOut,taken; Byte result,answer,count;
    char lostFree;                            // the connection is gone: 0 not asked yet, 1 that ends the check, -1 it does not
    int own,ms;                               // round trips, -1 not known
    unsigned short sample[Samples];
    unsigned connectedAt,openAt,decidedAt;
    char who[65],text[201];
    void begin(const char* opponent,unsigned now);
    void pong(unsigned rtt);
    // True while it holds the set's steps back, with `v` filled in. `peerMs`: -1 not said yet.
    bool holds(unsigned now,int peerMs,Byte peerAnswer,SetView& v);
    bool act(Byte what);                      // the player's answer to the popup
    bool freeLeave(unsigned now,bool peerHeard) const;
    // The set ended here, once: `text` is the line to show. `lost`: the other player's connection is gone.
    bool ended(unsigned now,bool lost,bool peerHeard);
};
struct Quality {
    enum : int { First=120,Interval=150,Abort=30,Lenient=3600,Early=900,EarlyBad=3 };
    enum Cause : Byte { Link=0,Self=1 };
    bool poorStart,aborted; Byte cause; int debt,by[2],bad,from; unsigned startedAt,pingSum,pings; int waited;
    void game();                              // a new game of the set begins
    // Every tick of a match. `frame`: of the session's simulation; `waitedMs`: this game's time spent waiting for the other
    // player's inputs so far, -1 not known. True once: abort.
    bool tick(int frame,unsigned now,unsigned ping,bool pingCounts,int waitedMs,bool firstGame);
    static int step(double ratio,double ping,bool lenient);
};
struct Rating { Byte state,badge; bool hasChange; double rating,change; unsigned sets; };       // state: PPOM RankState
Byte rankBadge(const Json& rank);             // {"tier":"gold","division":2}
struct Reports {
    enum Call : Byte { Game,Leave };
    enum : unsigned { Cap=12,Attempts=5,AnswerMs=15000,PollMs=2000,Polls=150,MaxText=768 };
    struct Job { Byte call; unsigned short n; char body[640]; };
    struct Player { const char* uid; Byte kind; int stocks; double damage; };
    void reset();
    bool game(const char* match,unsigned index,int winner,unsigned stage,unsigned frames,const Player (&players)[2]);
    // kind: left, opponent_left, match_quality, ping_declined, desync.
    bool leave(const char* match,const char* kind,bool beforeStageSelect=false,int early=-1,const char* cause=nullptr);
    void result(const char* match);           // asked for until the server has decided the set
    void search();                            // a new search: the last set's change is not shown any more
    unsigned next(char* out,unsigned cap,unsigned now,bool online);      // the message to send now, 0 none
    void answered(const Json& root,unsigned now);
    bool pending() const { return count || asked[0]; }
    Rating rank; bool wanted;                 // wanted: the game asked for the rank
    bool heard;                               // the server has answered a call: it knows them
private:
    enum Out : Byte { Nothing,Report,Result,Rank };
    void again(unsigned now,bool failed);
    Job job[Cap]; Byte head,count,tries,out,rankTries; bool known; unsigned id,sentAt,notBefore,polls,pollAt,rankAt;
    char asked[128],dropped[128];
};
}
