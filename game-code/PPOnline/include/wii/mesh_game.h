#pragma once
#include "wii/mesh_room.h"
// A session of 3 or 4 players (or of 2 on other ports than 1 and 2) as the match code sees it: MeshRoom, with the two-player
// lobby as its face (`lobby`: state, index, host, the agreed stage, seeds and barriers), so that everything which only asks
// "is the match up, which stage, who decides" reads the same fields for both. Lives in the room block. The game itself is
// reached only through MatchPort, which staging.cpp lends (a test lends its own).
namespace wii {
struct RbPort;
struct MatchPort {
    unsigned (*ms)();                         // the clock the network runs on
    void (*sleep)();                          // about a millisecond for the other threads
    bool (*capture)();                        // the host's start state into the lobby's startData
    bool (*apply)();                          // a joiner: the host's, from there into the game
    unsigned (*held)();                       // what this player holds as the match starts
    void (*sample)(Link::Pad& pad,bool live); // this player's newest input; not live: nothing pressed yet
    void (*hold)(unsigned char* pad,unsigned port,unsigned frame);   // the buttons held since the loading, the port's type
    void (*countdown)(Link::Pad* four);       // the countdown's pads; the game paces itself from here on
    bool (*play)(Link::Pad* four);            // the next frame's pads. False: not the pad system it should be
    unsigned (*checksum)();                   // of the state now, as the PC client's
    unsigned (*lead)(const InputDelay&,DelayTuner&);   // frames from an input to its use, and how they may change
    bool (*setSeen)();                        // the game set has been seen
    bool* finished;                           // the match is over for this console
    unsigned* counts;                         // frames compared, mismatched, the first such
    unsigned char *gone,*quitLeft,*desynced;  // SESSION's four flags; LOCAL's two
    const unsigned char *quitPorts,*quitStays;
    const struct RbPort* rb;                  // null: waiting mode only
    unsigned (*played)();                     // frames of the match under way, from its frame 120 on
};
struct MeshGame {
    enum : unsigned { BarrierMs=60000,StuckMs=12000,QuitAfter=19 };     // QuitAfter: END_AFTER_GAME_SET
    enum Out : unsigned char { In,Quit,Desync };
    bool on;                                  // this session is one of these
    Out out;                                  // this player's part is over, the others play on
    MeshRoom s;
    Lobby* lobby; const MatchPort* port;      // set once, before begin()
    // From the connected ticket: 1 it is ours, 0 a 1v1 on ports 1 and 2 (the lobby's), -1 impossible.
    int begin(Transport& net,const GameTicket* t,unsigned hostPort,unsigned ms);
    RoomState step(unsigned ms);
    void leave();
    bool barrier(unsigned hi,unsigned lo);    // at the first simulated frame. False: no match
    bool go();                                // at game frame 120
    int frame(unsigned f);                    // frame f from 120 on. 1 played, 2 an earlier frame is played again (rollback), -1 the session is lost
    bool rollback;                            // this match guesses (3 fighters, the module loaded)
    struct MeshRb* rbs;                       // its rollback state: meshRb, or a test's own
    DelayTuner tuner;                         // with rollback `lead` follows it
    bool neutral();                           // after the end: one more empty input for those who are behind
    bool mayEnd() const;                      // a session lost now still has its result: the game set was everyone's
    bool next(unsigned ms);
    unsigned ports() const;                   // of the match being set up or played, bits
private:
    void face();
    void finish(Out why);
    bool compare(unsigned f);
    struct Sum { unsigned frame,sum; } sums[Link::Window];
    unsigned lead; int quitAt; bool anyGone;
    alignas(4) Link::Pad pads[2][4];          // the pad thread reads the one last shown
};
extern MeshGame mesh;
}
#include "wii/prediction.h"
#include "wii/rb_api.h"
namespace wii {
// Rollback with 3 fighters (rb_match.inc's rules, for N players): MatchPort's `rb` part, lent by staging.cpp.
struct RbPort {
    const rb::Api* const* api;                 // the module, once loaded
    bool (*load)(unsigned players);            // rb::load
    void (*unload)();
    unsigned (*rolledBack)(unsigned char* at,bool restore);   // OnlineMatch::rolledBack
    bool (*show)(Link::Pad* four);             // the pads of the pass about to run (as MatchPort::play)
    struct Held { bool pending; unsigned sim,frame,stage,da,db; int a,b; }* held;  // a game set seen in a guessed frame
    void (*deliver)();                         // ... that is final now: close and report it as staging.cpp does
    rb::Match* match;                          // rb_stats.h counters, for the bench
    void (*audit)(unsigned frame,unsigned sum); // test builds: every confirmed frame for the bench (frame_audit.h), else null
};
struct MeshRb {
    enum { Ahead=7 }; enum : unsigned { Kept=16,Gap=3 };  // rb_match.inc, Drive
    bool on,passing,tested; unsigned cur,sim,confirmed,limit,lead;
    Prediction* guess;
    Link::Pad (*pads)[4]; unsigned char gone[Kept];        // what each of the last frames was played with
    Link::Pad (*real)[4]; unsigned char realGone[Kept];     // the confirmed ones
    struct Sum { unsigned frame,sum; } *sums;
    unsigned char (*plugin)[64];
    unsigned early;                            // one more than the new frame whose snapshot was taken while it waited
    unsigned entered,before; int inHand;       // the frame that began last: how many of everyone's inputs were there beyond it
    unsigned checked;                                        // every how many frames a checksum: 1 with an audit, else 8
    unsigned begun,rendered,cpu,again,snap,newAt,audited;     // rendered: the new frame's render began (time base)
    bool open(MeshGame& g,unsigned players);   // at the first frame
    void close(MeshGame& g);
    void began(MeshGame& g,unsigned f);        // once for each new frame, before anything of it
    int frame(MeshGame& g,unsigned f);         // 1 the new frame runs, 2 an earlier one, -1 lost
    bool top(MeshGame& g,unsigned game);       // true: a frame is being played again
    unsigned played() const { return sim+(passing?1:0); }
};
extern MeshRb meshRb;
#ifdef WII_HOST_TEST
unsigned hostTicks();                         // a test's clock, as the time base runs
#endif
}
