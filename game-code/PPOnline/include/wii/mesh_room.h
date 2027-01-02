#pragma once
#include "wii/mesh.h"
#include "wii/lobby.h"
// The session of 3 or 4 players (or of 2 on other ports than 1 and 2): the PC client's
// GameplaySession.cpp for `ported` sessions. Every pair talks directly. The host of the room
// decides each game's setup; when it leaves, the lowest port still in does.
namespace wii {
struct MeshSetup {
    unsigned game,stage,asl;
    bool teams,colors;
    struct One { bool present; Byte team; Fighter f; } port[4];
};
struct MeshState {                            // a player's message; each part is checked on its own
    bool leave,desync,unheard,host,small,bundles,haveLock,haveSetup,haveSeed,haveInit;   // unheard: it left because it never heard someone
    Byte why;                                 // a 2v2 leave's reason: 1 not ready in time, 2 its group ended (GameplaySession.cpp)
    unsigned slot,match,seed,initMatch;
    Signals status;
    Pick lock; Byte team;
    Pointer cursor;                           // on the stage select
    MeshSetup setup;
    Byte init[32];
    GsMessage steps; TeamSteps team_;         // a set's stage steps, sides of one or of two
};
bool readMeshState(const char* text,unsigned n,MeshState& out);
struct MeshRoom {
    struct One {
        bool expected,left,seen,small;
        Endpoint at;
        Pick lock; Byte team;                 // this game's, not ready until it locked in
        Byte why;                             // left: MeshState::why
        Byte placedKind,placedCss,placedCostume,placedGame; bool placedReady;   // its last lock-in, also one not ready (a coin placed): 2v2's panels
        Pointer cursor;
        Signals status;
        GsMessage steps; TeamSteps team_;
        unsigned heard,rtt; bool measured;
        InputDelay timing;
        Lobby::Assembly* parts;               // one of `pieces`
    } one[4];                                 // by in-game port
    Lobby::Assembly pieces[3];                // a message may come in pieces from each of the others at once
    Transport* net;
    Mesh inputs;
    Byte local,host;                          // host: the decider
    unsigned index;                           // this session's game, from 0
    Pick mine; Byte team;
    GsMessage steps; TeamSteps team_;
    Pointer pointer;                          // ours on the stage select
    MeshSetup setup; bool configured,seeded,haveInit,haveStart,inputsActive;
    bool over;                                // Lobby::over
    bool behind;                              // Lobby::behind
    unsigned seed,seeds[3];
    Byte init[32];
    StartData* start;                         // lent by the owner before begin() (8.4 KB)
    Signals status;                           // ours at the barriers
    bool mismatch,countdown,started,hostGone; // hostGone: at the start barrier, nobody else has its state
    bool desynced;                            // another machine found that the games differ
    Byte setupError;
    Byte players,unheard;                     // of the session at its begin; ports (bits) never heard from
    char name[65];                            // ours, in every state message (a 2v2 notice names a player by it)
    bool aborted;                             // someone could not reach someone before the first game: nobody plays
    void begin(Transport& udp,const GameTicket& t,unsigned hostPort,unsigned now);
    void step(unsigned now);
    bool select(const Pick& p,Byte colour);
    bool allSeen() const;
    bool allLocked() const;                   // everyone still here, for this game
    unsigned here() const;                    // ports (bits) still in, ours too
    bool deciding() const { return host==local; }
    bool configure(unsigned stage,unsigned asl,bool teams,bool colors,unsigned random,const Byte* split=nullptr);   // split: 2v2's teams by port
    bool enter(unsigned hi,unsigned lo,unsigned hold=0);       // at the first simulated frame; hold: what we hold then
    void applied(unsigned now);               // a joiner wrote the host's state
    bool countdownMay(unsigned now);
    bool connectInputs(unsigned now);
    bool startMay(unsigned now);
    bool nextGame(unsigned now);
    void leave(const char* why=nullptr);
    void tellDesync(unsigned frame);
    const InputDelay& delay() const;          // of the slowest connection
    unsigned slowest() const;                 // the longest round trip, ms
private:
    void drop(unsigned port,unsigned now);
    void take(unsigned port,const char* text,unsigned n,unsigned now);
    bool announce(unsigned now);
    Pace pace;
    bool flush(unsigned now);
    void resetGame();
    void gatherHolds();
    unsigned sent,pingAt,appliedAt,goAt,startedAt,begunAt,length;
    int sendPort; unsigned sendPiece;
    struct Probe { unsigned when,waiting; Byte bytes[9]; } probes[8];
    unsigned cursor;
};
char* meshScratch(unsigned bytes);            // one message while it is sent (net_game.cpp, or a test)
}
