#pragma once
#include "wii/rules.h"
#include "wii/udp.h"
// mm's answer to a search, for every mode: the players, who decides, the rules, the stages and the
// set. The PC client's Matchmaking::HandleMatchmaking and SetFormat.cpp, with its checks and texts.
namespace wii {
using Byte=unsigned char;
enum SearchMode : Byte { SearchRanked=0,SearchUnranked=1,SearchDirect=2,SearchRoom=3,SearchTwos=5 };
struct StageList {
    Byte count,id[64];
    bool has(unsigned stage) const { for(unsigned i=0;i<count;++i) if(id[i]==stage) return true; return false; }
    void add(unsigned stage) { if(stage && stage<256 && count<64 && !has(stage)) id[count++]=Byte(stage); }
};
// How a set's stages are chosen: strikes in game 1 (or every game), then bans and a pick.
struct Format {
    Byte bestOf,bans,strikeCount,strikes[8];
    bool dsr,everyGame,mkClause,icsClause,mkIcsStrikes;
    unsigned firstStriker;                    // bit game-1: the side that strikes first
    StageList starters,counterpicks;
    const char* check() const;                // null, or what is wrong
};
struct SetState {
    Byte wins[2],lastWinner;                  // a side, 0xfe a draw, 0xff none yet
    unsigned short lastWinStage[2];           // 0xffff none
    bool over(const Format& f) const { const int need=f.bestOf/2+1; return f.bestOf && (wins[0]>=need || wins[1]>=need); }
};
struct Actions { Byte count,stage[64]; };     // what one side struck, banned and picked, in order
struct SetTicket {
    bool on;
    Format format;
    SetState state;
    Byte firstGame,ports[2],members[2][2],memberCount;   // in-game ports
    Actions actions[2];                       // firstGame's steps made so far
};
struct TicketPlayer {
    bool present,local;
    Endpoint address;                         // where to reach them (their LAN one behind our router)
    unsigned token;                           // their side of the punch
    char uid[48],name[65],code[33];
};
struct GameTicket {
    char id[128],error[201];                  // error: shown to the player, no game
    bool host,fromStages,alternates,anyonePicks;
    Byte mode,count,localPort;                // localPort: in-game, 0-3
    Byte bans;                                // Ranked: the winner's, if the game says another number (Brawl Minus); 0xff: not said
    unsigned localToken;
    TicketPlayer player[4];                   // by in-game port
    MatchRules rules;
    StageList stages,starters;
    Byte splitCount,splits[3][4];             // 2v2: each game's teams by port
    SetTicket set;
};
enum TicketAnswer { TicketBad, TicketRefused, TicketMatched };
// `text`: a whole get-ticket-resp. Refused and bad both leave `error` for the player.
TicketAnswer readGameTicket(const char* text,unsigned n,SearchMode mode,const char* uid,GameTicket& out);
// Slippi's punch token: the match, the port and the address mm saw.
unsigned punchToken(const char* match,unsigned port,const char* address);
bool readEndpoint(const char* text,Endpoint& out);
void rankedFormat(Format& f,const StageList& starters,const StageList& counterpicks,bool mkClause);
extern const Byte DefaultStages[15],DefaultStarters[5];
}
