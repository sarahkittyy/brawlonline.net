#pragma once
#include <types.h>

// The main menu's ONLINE button says BRAWL ONLINE over the emissary's Meta Knight emblem (board
// card on the in-game UI, 2026-12-18; its mockups, round 1 and 2: the light disc of the button
// kept). online_button.cpp.
namespace OnlineButton {
    // Every frame of the top page (netmenu.cpp topUpdate, muProcTop's update).
    void tick(u8* page);
}
