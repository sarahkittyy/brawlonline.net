#pragma once
#include <sy_core.h>
#include <types.h>

// The player's own skins in online matches (docs/design/skins-library.md §8; PPOM SKINS in ppom.h).
namespace Skins {
#ifdef WII_PLAYER
    // A console's map is a file on its card, which the launcher's Make SD card writes with the slots
    // (docs/wii.md): read once, on the menu. Without it there are no extra slots.
    void readCard();
#endif
    // The costume the lock-in carries for this machine's CSS slot `slot` of `kind`: the stock
    // slot an extra slot stands in for, or that the others see for a costume a skin has the place of
    // (its skin noted for the next lock-in, takeOwn), else the slot itself (0 past the stock list, as before).
    int lockCostume(u8 kind, int slot);
    // Writes the noted skin of the last lockCostume (none when `ready` is false) into SKINS, before
    // the lock-in's seq is bumped (writeLockIn).
    void takeOwn(bool ready);
    // The CSS slot of this machine that has the skin locked in with, -1 none.
    int ownCssSlot();
    // The tag record name that gives this player's own port the skin locked in with (TAG_CHARS + 1
    // units, NUL-terminated), or false: none, or one that may not show online.
    bool tagName(u16* out);
    // The same for another player's port (every port's in a replay or a watched game): the skin they play in,
    // when this machine has it on too (SKINS ports).
    bool portTagName(int port, u16* out);
    // The CSS slot whose portrait stands for in-game port `port`'s pick on this machine: that of their skin if it is
    // on here too (SKINS panels), else `costume` (SESSION's, a stock one, | COSTUME_RANDOM / the alts).
    u8 panelCostume(int port, u8 costume);
    // The match setup's: port `port` plays fighter `kind` in the skin of tag record name `name`
    // (tagName's), or none (NULL). Asks Dolphin for that skin's pictures (SKINS picsWant), for the battle
    // portrait and stock icons (skins.cpp).
    void setPictures(int port, u8 kind, const u16* name);
    void install(CoreApi* api);
}
