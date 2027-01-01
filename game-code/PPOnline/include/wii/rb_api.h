#pragma once
#include "wii/rb.h"
#include "wii/rb_check.h"
#include "wii/rb_stats.h"
// The rollback module (PPOnlineRollback) as the plugin sees it.
namespace wii { namespace rb {
// The states behind the last checksums, one each eighth frame, at the end of the match's store: what ours was, when
// the opponent's differs (Match::desynced). As many frames as the checksums are kept.
struct States {
    enum : unsigned { Kept=8 };
    Fields of[Kept];
    Fields* at(unsigned frame) { return frame&7?nullptr:&of[frame/8%Kept]; }
};
struct Api {
    enum : unsigned { Version=11 }; enum : unsigned { MeshStoreBytes=16384 };
    unsigned version;
    Stats* stats; volatile bool* rerun; void (**atRender)();
    bool (*start)(); void (*stop)(); bool (*begin)(unsigned); bool (*has)(unsigned); void (*confirm)(unsigned);
    bool (*restore)(unsigned); unsigned (*room)(); void* (*store)();
    void (*soundsBegin)(unsigned); void (*soundsEnd)(); void (*hideScene)(bool); unsigned (*waitForLoads)();
    unsigned (*checksum)(Fields*);
    void (*report)(const Match&,bool on);
    unsigned (*selfTest)();
    volatile unsigned* testDelay;             // test builds, else null
    bool (*setPlayers)(unsigned);             // version 5
    unsigned (*idle)(unsigned);               // version 6: four fighters' packing while the game waits
    bool (*lessLag)();                        // version 8: rb_replay.h
    const Speed* speed;                       // version 9
    unsigned (*base)(unsigned);               // version 10
    bool (*same)(const unsigned char*,const unsigned char*,unsigned); // version 11: rb_same.h samePads
    States& states() const { return *(States*)((char*)store()+MeshStoreBytes-sizeof(States)); }
};
#ifdef WII_ROLLBACK_MODULE
void report(const Match&,bool on);
#else
// Null until load() worked, and again after unload(). Everything else may be called only in between. The module's
// code stays loaded from the session's first main menu on: another thread may still be inside one of its hooks.
extern const Api* api;
extern bool banned; // no rollback in this session: the owner's switch on the card, or the self test failed
void readSwitch(); // on the main menu: is there plugins/bo-norb.bin; if not, loads the module (WII_PLAYER)
unsigned moduleBytes(); // what it takes of the Sound heap; 0: not loaded
void waitForFiles(bool first); // a match without rollback, at the loop top; first: of this match
bool load(unsigned players=2);     // once, at the start of a match (2 to 4 fighters). false: no room or no module, and the match waits for inputs
void unload();   // after stop()
extern unsigned loadError;
#endif
} }
