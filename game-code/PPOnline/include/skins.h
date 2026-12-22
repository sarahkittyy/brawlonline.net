#pragma once
#include <sy_core.h>
#include <types.h>

// The player's own skins in online matches (docs/design/skins-library.md §8; PPOM SKINS in ppom.h).
namespace Skins {
    // The costume the lock-in carries for this machine's CSS slot `slot` of `kind`: the stock
    // slot an extra slot stands in for (its skin noted for the next lock-in, takeOwn), else the
    // slot itself (0 past the stock list, as before).
    int lockCostume(u8 kind, int slot);
    // Writes the noted skin of the last lockCostume (none when `ready` is false) into SKINS, before
    // the lock-in's seq is bumped (writeLockIn).
    void takeOwn(bool ready);
    // The tag record name that gives this player's own port the skin locked in with (TAG_CHARS + 1
    // units, NUL-terminated), or false: none, or one that may not show online.
    bool tagName(u16* out);
    // The match setup's: port `port` plays fighter `kind` in the skin of tag record name `name`
    // (tagName's), or none (NULL). Asks Dolphin for that skin's pictures (SKINS picsWant), for the battle
    // portrait and stock icons (skins.cpp).
    void setPictures(int port, u8 kind, const u16* name);
    void install(CoreApi* api);
}
