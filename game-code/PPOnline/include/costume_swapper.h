#pragma once

// Cobalt X's netplay codes (NETBOOST.GCT) turn Robin's costumes 4-7 into the female Robin fighter,
// whose sound bank is not on the card, so that Robin played without a sound (bug report #820).
// Its offline codes have no such swap. The swap is switched off in the loaded codeset, so online
// plays the fighter offline does (costume_swapper.cpp).
namespace CostumeSwapper {
    // Called on each setNextSequence (boot_menu.cpp): from sqBoot's on, the codes are loaded.
    void apply();
}
