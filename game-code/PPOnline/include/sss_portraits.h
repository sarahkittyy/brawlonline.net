#pragma once
#include <sy_core.h>
#include <types.h>

#include "ppom.h"

// Ranked's and a room 1v1 set's stage select show who plays whom: each player's CSS card (the CSS's own models, the
// port's colour, the portrait), the name on its plate as the CSS writes a tag (sss_portraits.cpp).
namespace SssPortraits {
    void install(CoreApi* api);
    // Whether BRRES `b` (`size` bytes) has a sub-file `name` in group `group` ("Textures(NW4R)").
    bool bresHas(const u8* b, u32 size, const char* group, const char* name);
    void tick();   // every frame
    // Ranked's or a room set's last step when it carries the players (GameStep pvCount), else NULL.
    const PPOM::GameStep* previewStep();
    // Ranked's Blind (card 2177): bit n set, in-game port n's name under its damage is "[Hidden]" (the last
    // Ranked stage select's GameStep hiddenNames; match_hud.cpp, Ranked sessions only).
    u8 hiddenNames();
}
