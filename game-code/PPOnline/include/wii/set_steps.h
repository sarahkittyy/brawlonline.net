#pragma once
#include "wii/game_ticket.h"
// The stage steps of a set's game and the placings of a match: the pure rules of the PC client's
// SetFormat.cpp and GameSetup.cpp, the same answer on every machine from the same inputs.
namespace wii {
enum StepType : Byte { StepNone=0,StepStrike=1,StepPick=2,StepChar=3,StepDone=4,StepResume=5,StepPing=6 };
struct StepInfo { Byte player,type,count,seconds; };
struct Steps {
    bool striking;
    Byte stepCount,left;
    signed char step;                         // the one being made, -1: all made
    StepInfo steps[8];
    StageList remaining;
    unsigned short stage;                     // 0xffff until decided
};
// An MK free pick and an automatic Final Destination strike are mutually exclusive.
struct Clauses {
    int freePicker,fdSide;
    Clauses(int pick=-1,int fd=-1) : freePicker(pick),fdSide(fd) {}
};
void evaluateSteps(const Format& f,const SetState& set,unsigned game,const Actions (&actions)[2],Clauses clauses,Steps& out);
Clauses characterClauses(const Format& f,const Byte (&kinds)[2][2],unsigned members);
// 2v2: either teammate presses, the session's host decides between them.
struct Press { Byte step,stage; };
struct Presses { Byte count; Press press[64]; };
struct SharedSteps { Actions actions[2]; Byte taken[4]; };
// Takes every new press; returns the ports (bits) with one that came too late.
unsigned takePresses(const Format& f,const SetState& set,unsigned game,const signed char (&sideOfPort)[4],
                     const Presses (&presses)[4],SharedSteps& host,Clauses clauses);
bool applyPress(const Format& f,const SetState& set,unsigned game,unsigned side,Press p,Actions (&lists)[2],Clauses clauses);

enum : Byte { NoTeam=0xff };
enum SetupError : Byte { SetupOk=0,SetupSameTeam=1,SetupNoTeam=2,SetupFewPlayers=3 };
struct Seat { bool present; Byte team; };
struct TeamSetup { bool teams; Byte error,team[4]; };
TeamSetup decideTeams(bool on,const Seat (&seats)[4]);
struct PortEnd { bool present; Byte team,out,scorePlace; int stocks; float damage; bool overLimit; };
struct Outcome { Byte winner,pickers,place[4]; };    // winner: a port, 0xfe shared
Outcome decideDuel(unsigned a,unsigned b,const PortEnd (&ports)[4]);
Outcome decideOutcome(bool teams,const PortEnd (&ports)[4]);
int stagePickPort(unsigned pickers,const unsigned short (&picks)[4]);   // -1: nobody's
}
