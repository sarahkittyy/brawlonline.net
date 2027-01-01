#pragma once
// Savestates of the running match for rollback (source/wii/rb_mem.cpp).
//
// The state is the desktop's region set gp-v29 (heaps by name, the modules' data, DOL globals). While
// active, MEM1 and MEM2 are mapped page by page instead of by BAT. A page of the set that has not been
// written since the last snapshot is read only: its first store traps, the trap keeps the page's 4 KB
// as they were and lets the store go on. Restoring copies those pages back.
namespace wii { namespace rb {
enum { Span=8 };            // snapshots kept at most (the PC predicts 7 frames)
struct Stats {
    unsigned traps,hot,spurious,touched,dropped; // since start()
    unsigned peakImages;      // most 4 KB images held at once
    unsigned images;          // capacity
    unsigned beginTicks,restoreTicks,restorePages; // the last ones
    unsigned setBytes,ranges,error;
    unsigned most;            // most 4 KB images one snapshot's frame took
    unsigned retries;         // the self test's failed tries
    // Four fighters, packed images (rb_mem.cpp): 1 when on; raw copies and ring pages; raw copies packed in the trap
    // because all were taken; records; the last and the most bytes one frame's records took; ticks spent in idle().
    unsigned packed,rawCap,checkpoints,records,lastBytes,mostBytes,packTicks;
    unsigned spared;          // wrong guesses the game read as it would have the real input (rb_same.h)
    unsigned quick;           // of restorePages: those read from the first memory (rb_mem.cpp gather)
#ifdef WII_RB_TEST
    unsigned wrong,wrongAt,proven,junked,wrongIs,wrongWas,wrongNow,viewTraps,viewPc[4],viewAt; // rb_mem.cpp checkRestored
#endif
};
extern Stats stats;
// What this machine's memory does (rb_mem.cpp), once a session; for the card's notes (docs/wii.md).
struct Speed {
    unsigned mem1,mem2;       // MB/s of reading, before (high half) and after the L2 cache's features came on
    unsigned cpu,dma;         // tenths of a microsecond a page: kept (high half), put back
    unsigned wrong,byDma;     // why not by DMA: 1 no locked cache, else what came out wrong; which one is used
};
extern Speed speed;
void l2Features();            // once, when the module is loaded
extern volatile bool rerun;   // the pass now running plays a frame again
bool setPlayers(unsigned n);  // before start(): 2 (the default), 3 or 4 fighters, which decides where the images live
bool start();                 // at a loop top after the stage's loading. false: no rollback in this game
void stop();                  // on every way out of a match. Safe to call twice
unsigned selfTest();          // after start(), before the first snapshot. 0: the trap is exact here
bool active();
bool begin(unsigned frame);   // keep the state before `frame`
bool has(unsigned frame);     // is there a snapshot of that frame
unsigned base(unsigned frame); // the newest snapshot's frame that is not after `frame`. ~0: none
void confirm(unsigned frame); // the snapshots up to `frame` are not needed any more
bool restore(unsigned frame); // back to the state before `frame`; its snapshot and newer ones are used up
void* store();                // 16 KB for the match's own tables while active, zeroed at the start
unsigned room();              // 4 KB images free now (packed: 4 KB of the ring)
unsigned idle(unsigned ticks); // packed: pack raw copies for up to that long while the game waits; how many
void touch(unsigned address,unsigned bytes); // a device is about to write there
} }
