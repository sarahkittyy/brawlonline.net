#pragma once
// A console on the test bench (WII_BENCH, tools/wii/bench.py): the PC at that address reads and writes its memory,
// presses its buttons, times its code and sends it back to the Homebrew Channel. bench.cpp; never in a release.
#ifdef WII_BENCH
#include "wii/gcadapter.h"
namespace wii { namespace bench {
void tick();                                           // the game's frame: starts it once
unsigned pads(gca::PadStatus* status,unsigned motors); // after every PADRead: the PC's buttons take a port over
void crashed(unsigned which,void* context,unsigned dsisr,unsigned dar); // the game's crash screen, but nothing ends there
extern void (*crash)(unsigned,void*,unsigned,unsigned);                 // the game's own
} }
#endif
