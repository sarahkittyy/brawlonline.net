#pragma once

#include <sy_core.h>

// P+'s stage soundbanks (pf/sfx/<bank>_<stage>.sawnd) patch the sound archive's group tables and
// never put them back, so the next stage that plays the same bank from the disc read it with the
// other stage's lengths (Smashville's crash, bug reports #24, #190, #191, #481). Each stage bank's
// tables are put back as the disc has them before it loads again (sound_groups.cpp).
namespace SoundGroups {
    void install(CoreApi* api);
}
