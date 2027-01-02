#pragma once
#include "wii/rules.h"
#include "wii/mmlink.h"
// The online connection and the room this player is in: the PC client's Rooms.cpp and
// RoomMessages.cpp on the console. Texts, limits and timings are the PC's.
// One thread (the game's) calls everything here; the network is mmlink's.
namespace wii {
enum class Op : unsigned char { Poll=0,Create,Join,Leave,Slot,Teams,Public,Team,Rules,Set,Ruleset,BestOf,Stages,SitOut,Format,
    Rulesets=20,Ready,Back,Result,Step,Unreachable };
struct RoomRequest64 {                        // what the game or the session asks of mm
    Op op=Op::Poll;
    bool flag=false;                          // public, open, on, resume, sit out, ready, match started
    bool twos=false,colors=false,random=false,friends=false,invite=false,remembered=false,dsr=false,alternates=false;
    unsigned char slot=0,team=0,bestOf=0,bans=0,choice=0xff,pickers=0xff;     // pickers 0xff: not said
    short character=-1,costume=-1;
    unsigned char stocks=0; unsigned short hp=0;
    char code[7]={};                          // room (4 letters) or ruleset (6)
    MatchRules rules={};
    unsigned char starters[32]={},counterpicks[32]={};   // bit masks over stage ids
    unsigned char strikeCount=0,strikes[16]={};
    bool hasWins=false; unsigned char wins[4]={};
    unsigned char game=0,winnerSide=0,stage=0,ports=0;   // ports: slots (bits) of room-unreachable
    unsigned char actionCount[2]={},actions[2][64]={};
    char matchId[128]={};
};
struct RoomPlayer64 {
    bool present,ready,inGame,sittingOut,watching,pairRoom;
    unsigned char team,stocks;
    short character,costume;                  // -1: none
    unsigned short hp,wins;
    char name[65],code[33];
};
enum : unsigned char { ModeOneVsOne,ModeFfa,ModeTeams };
enum : unsigned char { RoomWaiting,RoomStarting,RoomInGame,RoomSearching };
enum : unsigned char { LoserPicks,StrikeEvery,RandomStage,LoserPicksList,AnyonePicks };
struct Ruleset64 {
    char code[7],name[65];
    unsigned char bestOf,choice,bans,strikeCount,strikes[16];
    bool dsr,alternates;
    unsigned char starters[32],counterpicks[32];
    bool loserPicks() const { return !bestOf && (choice==LoserPicks || choice==LoserPicksList); }
};
struct Set64 {
    bool on,paused,canResume,finished;
    unsigned char bestOf,game,score[2],sides[2],sideSlots[2],winner;   // sides: slots 1-4; winner 0xff none
};
struct RoomView64 {
    char code[5],status[201];
    bool isPublic,friends,invite,teams,teamColors,randomTeams,twos,pairRoom,sitOutKnown;
    unsigned char mode,state,you,host;        // you, host: slots 1-4
    unsigned char pickers;                    // 0xff: mm did not say
    bool open[4],hosts[4];
    RoomPlayer64 slot[4];
    MatchRules rules;
    Ruleset64 ruleset;
    Set64 set;
};
struct RulesetItem { char code[7],name[65]; };
// A message from mm, read into caller-owned storage. `why` is set (and false returned) for one that
// cannot be used.
bool readView(const Json& o,RoomView64& out,const char*& why);
// The message that asks for it, or 0 (nothing to send: a value out of range).
unsigned writeRequest(const RoomRequest64& r,char* out,unsigned cap);
unsigned writeHello(const struct Identity& id,char* out,unsigned cap);
bool roomCode(const char* typed,char* out,unsigned letters);          // the 20 letters, any case
bool roomCode(const unsigned short* typed,unsigned units,char* out,unsigned letters);   // full width too

// What the session layer reports while this player's room game runs (Gprb::Session's Lobby).
struct GameReport {
    bool failed;                              // before a session: `text` says why
    const char* text;
    unsigned char unreachable;                // failed: slots (bits) that could not be reached
    bool active,inMatch,afterMatch,setupReady,quitLeft;
    bool results;                             // on the results screen: the game is over for the room, nobody waits for it
    bool set,setDone;                         // the session plays a best-of set; it is decided
    unsigned char unheard;                    // the session ended with these ports never heard
    unsigned char wins[4],pickers;
};
struct RoomStart64 { char code[5],matchId[128]; unsigned char host,players,pickers; bool teams,teamColors; };
struct RoomsHost {                            // the layer below, implemented by the session (or a test)
    virtual bool startGame(const RoomStart64&)=0;
    virtual void endGame()=0;                 // leaves the session and its sockets
    virtual GameReport report()=0;
    virtual bool searching()=0;               // a 2v2 search or any session holds the ready state
    virtual bool rankedSet()=0;
    virtual void message(const Json& root,unsigned ms)=0;   // not a room message: chat, 2v2
    virtual void notice(const char* line)=0;  // a line for the chat window
    virtual void lost()=0;                    // the connection dropped
};
enum : unsigned char { PhaseNone,PhaseJoining,PhaseIn };
struct Rooms64 {
    // --- driven by the owner
    void begin(const Identity& id,RoomsHost& host);
    void tick(unsigned ms,bool gameRuns);
    void screen(unsigned char s,unsigned ms);
    void lock(bool ready,unsigned char game,unsigned char kind,unsigned char costume,unsigned char stocks,unsigned short hp,unsigned ms);
    void refuse(const char* why,unsigned ms);    // out of the room, if in one, and the line
    void submit(const RoomRequest64& r,unsigned ms);
    void resume(unsigned ms);                // the account plays here again: another game no longer keeps the connection
    bool send(const char* json,unsigned n);   // any other message, once online
    // --- for the game
    unsigned char phase;
    bool inRoom;                              // `view` is this player's room
    RoomView64 view;
    unsigned char game;                       // the room's next game number on this machine
    bool gameActive;                          // this player's room game is starting or runs
    unsigned char pickers() const;
    unsigned char unsettled[4];               // wins of the last game mm has not added yet
    unsigned serial;
    const char* line(bool& error,unsigned ms);      // the status line; "" is the game's own
    const char* connectionError() const { return connError; }
    bool online() const { return conn==Online; }
    unsigned char listState,listCount; unsigned short listSerial;
    RulesetItem list[15];
    void wantRulesets(unsigned ms);
    // --- state
    enum Conn : unsigned char { Down,Connecting,Hello,Online };
    Conn conn;
    char connError[201],error[201],shown[201];
    bool hold,errorTimed,errorShown,aliveOk,pending,pendingSent,rejoinTwos,rejoiningTwos,leaveBefore,busyBefore;   // busyBefore: a 2v2 search or any session ran
    unsigned attempts,nextAttempt,connSince,onlineSince,errorUntil,pendingSince,awaySince,nextReady,nextBack,pickChanged,listAsked;
    bool away;
    RoomRequest64 wanted;
    char rejoin[5],gameRoom[5];
    unsigned char lastPickers,screenNow;
    bool lockReady; unsigned char lockGame,lockKind,lockCostume,lockStocks; unsigned short lockHp;
    struct RoomGame {
        RoomStart64 start; unsigned since,matchEnded; unsigned char games,pickers; bool hasPickers,sawSession,sawMatch,ended,quitLeft,abort,hasWins;
        unsigned char wins[4];
    } rg;
    char lastMatchId[128];
    unsigned char unreachableCount,unreachablePairs[6];
    void sendRequest(const RoomRequest64& r);
private:
    const Identity* id; RoomsHost* below;
    void setError(const char* text,unsigned ms,unsigned shown=5000);
    void clearRoom(unsigned ms);
    void restartAway(unsigned ms);
    void dropped(const char* why,unsigned ms);
    void handle(const char* text,unsigned n,unsigned ms);
    void roomStart(const Json& o,unsigned ms);
    void unreachable(const Json& o,unsigned ms);
    void finishGame(bool played,const char* text,int pickers,bool back,unsigned ms,unsigned shown=5000);
    void supervise(unsigned ms);
    void ready(unsigned ms);
    const char* slotName(unsigned slot,char (&buffer)[8]) const;
};
extern Rooms64 rooms;
}
