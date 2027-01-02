#pragma once
#include "wii/ticket.h"
#include "wii/setup.h"
#include "wii/inputs.h"
#include "wii/delay.h"
#include "wii/delay_tuner.h"

namespace wii {
// Ordinary 1v1 only. Numbered games share one connection.
struct Pointer {
    short x,y;
    unsigned char page,turns;
    bool on;
};
struct Pick {
    Pointer stagePointer,hand;
    unsigned css,kind,costume,stage,asl,game;
    bool ready;
    unsigned char controls[60];
    bool valid(unsigned gameNumber=1) const;
};
// The state message goes out over and over, and before a match it is up to 16 KB (every task's name). Twenty of those a
// second clog the line and with it the ping the input delay comes from. So: what is new twice in a row, then the same
// again at 64 kbit/s at most, or after 150 ms.
// A large one goes in pieces, and a console's Wi-Fi loses some of a burst: a copy that had to arrive whole often never
// did within the seconds the start of a match takes. As on the PC (GameplaySession.cpp, SendState): a copy of the same
// text keeps its number and starts one piece further on, so the other side puts it together from several copies.
struct Pace {
    unsigned sum,at,copies,id,first,pieceAt,sentNow;
    bool due(const char* text,unsigned n,unsigned now) {
        unsigned hash=2166136261u;
        for(unsigned i=0;i<n;++i) hash=(hash^(unsigned char)text[i])*16777619u;
        const bool fresh=hash!=sum || !id;
        if(fresh) { sum=hash; copies=0; }
        else if(copies>=2 && now-at<(n<2400?n/8:150)) return false;
        if(fresh) { ++id; first=0; } else ++first;
        ++copies; at=now;
        return true;
    }
    // Which piece goes as the n-th of this copy.
    unsigned piece(unsigned n,unsigned count) const { return (first+n)%count; }
    // Two pieces every 5 ms, not all in one burst.
    bool room(unsigned now) {
        if(now-pieceAt>=5) { pieceAt=now; sentNow=0; }
        return sentNow<2;
    }
    void went() { ++sentNow; }
    void failed() { sum=0; }      // nothing went out: due again at once
};
enum RoomState { Waiting, Present, BothLocked, Left, Silent };
enum Control { Ignore, StateMessage, LeaveMessage, HandMessage, DesyncMessage };
Control parseRoom(const char*,unsigned,const Match&,Pick&,Offer* = nullptr,unsigned index=0);
// The message parseRoom last ignored, up to where it stopped reading: its last characters. For the log.
extern char roomRefused[64];
struct Lobby {
    Transport* net;
    Match match;
    InputLink inputs;
    bool suggest(int frame,const unsigned char* pad) {
        return net && state==BothLocked && barrier.started && !barrier.mismatch &&
               inputs.send(*net,frame,pad);
    }
    Pick local,remote;
    Offer agreed;
    bool haveInit,peerSmallPieces;
    unsigned char init[32];
    Signals peerStatus;
    GsMessage steps,peerSteps;                // a set's stage steps, ours and theirs (net_game.cpp)
    unsigned lastRtt;                         // the last pong's, not averaged
    bool peerQuality,peerDesync;              // they ended the match for its quality; their game differs from ours
#if defined(WII_STAGING) || defined(WII_PLAYER)
    StartData startData;
    bool haveStart;
    unsigned startPackets;
#endif
    Barrier barrier;
    unsigned seeds[3];
    unsigned pendingPiece,pendingStride;
    Pace pace;
    unsigned index;
    bool nextGame(unsigned now);
    bool configure(unsigned seed,unsigned stage,unsigned asl);
    bool agrees(const Setup&) const;
    RoomState state;
    unsigned handAt,stateAt,heard,sent,pingAt,rtt,pongs;
    InputDelay timing;
    bool seen,inputsActive;
    bool over;                                // the match is decided (staging.cpp desktopFinished): no more inputs come, and a player can
                                              // be on the results screen for half a minute. The other's pongs say it is still there
    bool behind;                              // said in every state message: this console can't keep full speed (DelayTuner::slow).
                                              // A PC that isn't told slows down with whoever seems slow, and then both wait for each other.
    bool connectInputs(unsigned magic,unsigned now);
    // What came since the players reached each other, for the log of a match lost before it began (menu.cpp).
    struct Taken {
        unsigned since,packets,lastAt,largest,pieces;
        unsigned states,refused,differs;          // taken, not understood, against what was agreed
    } taken;
    struct Probe { unsigned when; bool pending; unsigned char bytes[9]; } probes[8];
    unsigned cursor;
    // Accept either 1200-byte or 548-byte control datagrams, including tail first.
    struct Assembly {
        unsigned id,count,mask,stride,tail;
        char text[16384],last[1193];
        unsigned add(const unsigned char*,unsigned);
    } parts;
    bool start(Transport& udp,unsigned now);
    bool select(const Pick& pick);
    void moveHand(bool active,float x,float y) {
        local.hand={};
        if(active && !inputsActive && x>=-64 && x<=64 && y>=-64 && y<=64)
            local.hand={short(x*64),short(y*64),0,0,true};
    }
    bool visibleHand(unsigned now) const {
        return (state==Present || state==BothLocked) && !inputsActive &&
               remote.hand.on && now-handAt<1000 && match.remotePort>=1 &&
               match.remotePort<=2 && match.remotePort!=match.localPort;
    }
    RoomState step(unsigned now);
    void leave();
};
// Includes fragment storage. Keep this off Brawl's thread stack.
extern Lobby room;
}
