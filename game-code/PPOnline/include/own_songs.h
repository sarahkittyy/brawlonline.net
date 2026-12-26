#pragma once

#include <sy_core.h>

// The songs a player added in the launcher's Music tab, on a build that plays only the disc's songs
// (vBrawl): own_songs.cpp.
namespace OwnSongs {
#ifdef WII_PLAYER
    inline void install(CoreApi*) {}   // vBrawl only; a console plays Project+
#else
    void install(CoreApi* api);
#endif
}
