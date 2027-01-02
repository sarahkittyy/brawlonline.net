#pragma once
// Brawl on USB, or on the SD card, needs a cIOS, a changed IOS a player puts on the Wii (d2x, in slot 249 as a rule).
// Project+'s loader hands it the image as if it were the disc, which no IOS of Nintendo's can do. Without one the loader says
// nothing: the screen goes black and the game doesn't start (bug #1281). Slots 200 to 255 are where they go; those with version
// 65280 are Nintendo's empty ones, 236 and 254 are other programs' (a copy of IOS 36, and BootMii).
namespace usbios {
static constexpr int Empty=65280;
static int version(unsigned slot) { return wiichannel::installed(0x0000000100000000ULL|slot); }
// Whether this Wii has none for sure: one that doesn't tell of IOS 58 either, which this app runs on, tells nothing.
static bool missing() {
    static int known=-1;
    if(known<0) {
        known=version(58)>=0;
        for(unsigned slot=200;slot<256 && known;++slot) {
            if(slot==236 || slot==254) continue;
            const int v=version(slot);
            if(v>=0 && v!=Empty) known=0;
        }
    }
    return known;
}
// It says what happens, and what works without one: with "needs cIOS 249 (d2x) on this Wii" a player went on pressing Play (bug #1294).
static constexpr const char* hint="Brawl can't start from USB without cIOS 249 (d2x). Use the disc.",
    *const hintSd="Brawl can't start from SD without cIOS 249 (d2x). Use the disc.";
}
