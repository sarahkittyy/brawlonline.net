#pragma once
#include "wii/ticket.h"
#include "wii/setup.h"
#include "wii/inputs.h"
#include "wii/delay.h"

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
enum RoomState { Waiting, Present, BothLocked, Left, Silent };
enum Control { Ignore, StateMessage, LeaveMessage, HandMessage };
Control parseRoom(const char*,unsigned,const Match&,Pick&,Offer* = nullptr,unsigned index=0);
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
#if defined(WII_STAGING) || defined(WII_PLAYER)
    StartData startData;
    bool haveStart;
    unsigned startPackets;
#endif
    Barrier barrier;
    unsigned seeds[3],sequence;
    unsigned pendingPiece,pendingStride;
    unsigned index;
    bool nextGame(unsigned now);
    bool configure(unsigned seed,unsigned stage,unsigned asl);
    bool agrees(const Setup&) const;
    RoomState state;
    unsigned handAt,stateAt,heard,sent,pingAt,rtt,pongs;
    InputDelay timing;
    bool seen,inputsActive;
    bool connectInputs(unsigned magic,unsigned now);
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
