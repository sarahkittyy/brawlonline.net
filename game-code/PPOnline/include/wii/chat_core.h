#pragma once
#include "wii/json.h"
#include "wii/chat_jobs.h"
#include "wii/chat_text.h"
// Text chat with the players of a room or a match: the PC client's Chat.cpp. Everything here runs on the game's
// thread and returns at once; the cryptography is the worker's (chat_jobs.h).
namespace wii { namespace chat {
enum : unsigned { MaxLines=100,MaxMembers=4,MaxIgnored=128,MaxPending=8,InboxSize=8192,OutboxSize=8192,LineBytes=16*1024,
    MaxOut=4080,                              // one message out: what mmlink's ring takes
    MemoryBytes=InboxSize+OutboxSize+LineBytes };
enum class Sent : byte { Sent,Empty,NoGroup,NoReaders,TooFast };
enum class LineKind : byte { Message,Own,System };
struct Line64 {                               // a line and its texts, back to back in one buffer
    unsigned short size,textN,rawN;           // raw: as signed, only when the cleaner changed it
    LineKind kind; byte color,nameN; bool revealed;
    unsigned id,at;                           // at: ms
    unsigned long long seq;
    byte uid[16];
    const char* name() const { return (const char*)(this+1); }
    const char* text() const { return name()+nameN+1; }
    const char* raw() const { return rawN ? text()+textN+1 : text(); }
    unsigned rawSize() const { return rawN ? rawN : textN; }
    const byte* sig() const { return (const byte*)text()+textN+1+(rawN?rawN+1:0); }   // Message only
};
struct PastKey { byte kx[32]; unsigned long long seq; };
struct Member {
    char uid[37],name[65],code[33];
    byte idKey[32],kx[32],kxSig[64],pair[32];
    bool hasKx,hasPair,check;                 // check: `nextKx` waits for its signature to be checked
    byte nextKx[32],nextSig[64];
    unsigned long long lastSeq;
    unsigned pastCount;
    PastKey past[8];                          // keys seen before, so what they carried cannot be played again
    unsigned tokens,refilled;                 // 2000 a message; 3 come back each ms (1.5 a second)
};
// The big buffers: MemoryBytes, 32-byte aligned, kept for good. Nothing works before this.
void memory(void* block);
// --- the connection (one of these at a time, from the game's thread)
void begin(const char* uid,const byte seed[32]);   // once the account and this install's key are known; null seed: none
const char* chatKey();                        // hello's chatKey (64 hex digits), or null until it is worked out
bool receive(const Json& root,unsigned ms);   // true: it was a chat-* message
const char* next(unsigned& n);                // the next text to send, or null
void sent();                                  // ... it went out
void lost();                                  // the connection dropped
void leaveMatch();                            // the session is over, another search or room begins
void matchUp(bool connected);                 // the match's players reached each other: the window shows
void tick(unsigned ms,bool online);           // every frame
// --- the player
Sent send(const char* text,unsigned ms);
void notice(const char* text,unsigned ms);    // a grey line only this player sees
void setIgnored(unsigned member,bool ignored);
bool ignored(const byte uid[16]);
bool report(unsigned member,const char* reason,unsigned ms);
// --- the window
bool active();                                // in a room, or in a match whose players are connected
bool inRoom();
bool usable();                                // someone can read what is sent
unsigned group();                             // a number per group (0: none)
unsigned serial();                            // goes up with every change
unsigned members();
const Member& member(unsigned i);
bool isMe(unsigned i);
bool isIgnored(unsigned i);
bool allIgnored();
const char* code();                           // the room's code, or the opponent's
Line64* firstLine();
Line64* nextLine(Line64* line);
unsigned lineCount();
// --- the ignore list, for chat_store.cpp
unsigned ignoredCount();
const byte (*ignoredList())[16];
void setIgnoredList(const byte (*list)[16],unsigned n);
bool takeIgnoredChanged();
struct Counts { unsigned received,accepted,sent,groups,reports,dropJson,dropMember,dropBox,dropPlain,dropReplay,dropSignature,dropText,dropRate,
    badKeys,badGroups,dropFull; };
const Counts& counts();
} }
