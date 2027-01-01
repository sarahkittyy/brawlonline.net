#pragma once
// The console's log, for bug reports (docs/wii.md, "Bug reports"): what the game did since its start, in memory, and on the
// SD card as Project+/pf/plugins/bo-log.txt. Nothing is written while a fight runs, only from the menus and as one
// starts; a crash and a game that stands still are written then and there. The app sends the file
// (wii/app/report.h). Lives in the StockResource heap, outside the rollback's state.
#ifdef WII_PLAYER
#include <revolution/types.h>
namespace wii {
// A file under Project+/ on the SD card, whole. False: not written (a game on USB never is).
bool writeCard(const char* name,const void* data,unsigned size);                   // player.cpp
namespace gamelog {
void tick(unsigned ms);                                // every frame of the game, before whatever may have something to say
// A line of its own, with the time in front. From any thread; before the main menu nothing is kept. Texts are copied.
void note(const char* what,const char* text="");
void note(const char* what,const unsigned* values,unsigned count);                 // in hex
void crashed(unsigned which,void* context,unsigned dsisr,unsigned dar);            // before the game's crash screen
// The crash into the file, which takes up to 6 s. The context to go on with: the thread's own is another by then.
void* keepCrash(unsigned which,void* context,unsigned dsisr,unsigned dar);
extern void (*crash)(unsigned,void*,unsigned,unsigned);                            // the game's own
}
}
#endif
