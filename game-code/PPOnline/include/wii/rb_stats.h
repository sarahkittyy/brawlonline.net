#pragma once
#include "wii/rb_check.h"
namespace wii { namespace rb {
// What rollback did in the running match. A test program finds it by its name; a log can show it.
// 1 the opponent's input is more than the prediction depth away, 2 the same with a depth cut for the cost,
// 3 no room for a snapshot, 4 a load, 5 none of them: our own frame was slow, 6 the game's deciding frame.
enum Why : unsigned { NoInput=1,Cost,Room,Load,Slow,Decided };
struct Match {
    char name[8];            // "BORBST01"
    unsigned size;
    unsigned force;          // tests: 1 + the frames it may be ahead, 0 = decided by the cost,
                             // 99 = as if the idle heaps were not free
    unsigned on,limit,frames,confirmed;
    unsigned rollbacks,replayed,deepest,guessed;      // corrections, frames played again, guessed frames
    unsigned waits,waits17,waits34,waitMs,longestMs;  // waits for the opponent's input
    unsigned checks,desyncs,firstDesync,mine,theirs;  // confirmed frames compared with the opponent
    unsigned cpu,again,snapshot,restore;              // measured costs, time base ticks (60.75 MHz)
    unsigned traps,pages,loads,reason;                // of the last frame; loads waited for; why it is off
    int ahead;                                        // sixteenths of a frame ahead of the opponent
    unsigned depth[8];                                // rollbacks by their depth
    // Every heap's smallest largest-free-block of this match in KB, by its number in the game's table:
    // one heap looked at per frame, with and without rollback. 65535: not seen.
    unsigned short least[0x48];
    unsigned fail,failFrame; // what ended the match early (rb_match.inc, enum Fail), and where
    unsigned burn;           // private test builds: time base ticks every pass takes longer, as a slow console
    // New frames that came more than two refreshes after the one before: what the player sees as a hitch.
    struct Hitch {
        unsigned short frame,ms;
        unsigned char why,limit,guessed,loads; // why: Why; frames past the opponent's last input; retraces waited for loads
        unsigned short status[2];              // both fighters' action then
        unsigned short longest,passes;         // since the frame before: the longest pass in ms, passes
    } hitch[16];
    unsigned hitches;
    unsigned slips;          // refreshes given away on purpose, one at a time, because we ran ahead of the opponent
    unsigned line;           // private test builds: staging.cpp's line that gave up
    // Four fighters (packed images, rb.h Stats): on, raw copies, ring pages, packed in the trap, records, the last and
    // the most bytes of one frame, ticks packing while waiting, the most raw copies at once, the last snapshot's ticks.
    unsigned packed,rawCap,ringPages,checkpoints,records,lastBytes,mostBytes,packTicks,peakRaw,beginTicks;
    Fields desynced;         // our state at firstDesync
    // delay_tuner.h: the input delay, whether the others run a frame ahead for it, the frames that fit, and what the
    // match's inputs ask for (delay and shift). The last seven words: the bench reads them from the end.
    unsigned delay,shift,fits,wants,ups,downs,lates;
};
extern Match match;
} }
