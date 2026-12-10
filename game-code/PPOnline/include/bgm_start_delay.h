#pragma once

#include <sy_core.h>

// Cobalt X's codeset patches Brawl's song start delay (0x800791F0) twice, and the hook that wins
// read the delay 4 KiB below the song table, so a match's song waited as long as whatever lay
// there said: 0 on Dolphin, about 14 minutes on EmissaryRecomp (board card 1485). The hook is made
// to return the delay the other code meant, the tracklist's (bgm_start_delay.cpp).
namespace BgmStartDelay {
    void install(CoreApi* api);
}
