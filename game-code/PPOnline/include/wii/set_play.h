#pragma once
#include "wii/set_steps.h"
// A best-of set inside one session: whose turn it is, the timers, the texts, the stage and the score.
// The PC client's GameSetup.cpp (View Current, Act, Decide, OnGameResult), for sides of one player
// and, in a room of four, of two. No game address and no network here.
namespace wii {
struct SetLock { bool ready; Byte game,kind,css; };                 // kind 0xff: nothing locked in yet
// "x":{"gs":...,"pg":...}; game 0: nothing said. ping: Ranked's ping check, the sender's round trip in ms + 1, 0 not said.
struct GsMessage { Byte game,asl,aslHigh; Actions actions; unsigned short ping; Byte pingAnswer; };
// The same of one player of a side of two ("p", "h", "n"): their presses; the host's also the lists that count.
struct TeamSteps { Byte game,asl,aslHigh; bool fromHost; Presses presses; SharedSteps host; };
struct SetWorld {
    unsigned ms,random;
    Byte game;                                // the session's next game, from 1
    bool playing;                             // in the match, or its setup is agreed
    SetLock lock[4];                          // by in-game port
    GsMessage peer;
    const TeamSteps* team[4];                 // sides of two: the others', by port
};
struct SetView {
    bool active,myTurn,toSss,mayLock,timeUp;
    Byte type,count,seconds,pingMine,pingPeer;
    unsigned short pingMs;                    // Ranked's ping check (ranked_play.h), 0: no popup
    StageList selectable,page;
    char text[201];
};
struct StepReport64 { Byte game; bool started; Actions actions[2]; };
struct SetPlay {
    bool on;
    void begin(const GameTicket& t,unsigned hostPort=0);
    void view(const SetWorld& w,SetView& v);
    bool act(Byte stage,unsigned asl,const SetWorld& w);
    bool decide(const SetWorld& w,unsigned& stage,unsigned& asl);   // false: not yet
    void publish(Byte game,GsMessage& m) const;
    void publish(Byte game,TeamSteps& m) const;
    bool teams() const { return on && count>1; }
    void callOther(const char* name);                               // the lines' name for the other player
    int result(Byte winnerPort,unsigned stage);                     // a side, 0xfe a draw, -1 neither
    void notCounted() { if(on) { --firstGame; reported=false; } }   // a quit game is played again
    bool takeReport(const SetWorld& w,StepReport64& r);             // true: something new for mm
    bool over() const { return !on || state.over(format); }
    Byte setGame(Byte game) const { return Byte(firstGame-1+game); }

    Format format;
    SetState state;
    bool together;                            // Ranked: game 1's characters are chosen by both at once
    bool stalled;                             // the other player's step ran out long ago (OpponentStalled)
private:
    void enter(Byte game);
    void lists(const SetWorld& w,Actions (&out)[2]) const;
    void shown(const SetWorld& w,Clauses clauses,Actions (&out)[2]);       // with our presses the host has not answered yet
    void take(const SetWorld& w,Clauses clauses);                          // the host: every player's new presses
    unsigned sideOf(unsigned port) const;
    void sideNames(unsigned side,char (&out)[140]) const;
    unsigned pickAlternate(const SetWorld& w,const Steps& e) const;
    Clauses gameClauses(const SetWorld& w) const;                        // -1 none, -2 not known yet
    bool locked(unsigned side,const SetWorld& w) const;
    bool charsPending(const SetWorld& w) const;
    unsigned elapsed(const SetWorld& w,unsigned step);
    unsigned shownSeconds(unsigned seconds,unsigned gone,bool mine);
    int firstGame;
    Byte ports[2],local,actGame;
    Byte members[2][2],count,port,hostPort,hostGame,answered;       // count: players of a side; port: ours
    Presses presses; SharedSteps shared; unsigned overruledAt; bool overruled;
    Actions seed[2],mine;
    unsigned pickAsl,timerStart;
    Byte timerGame,timerStep;
    bool alternates,reported;
    char names[2][2][65];
    StepReport64 last;
};
const char* characterName(unsigned kind);
}
