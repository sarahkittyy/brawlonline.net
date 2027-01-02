#pragma once
// Brawl on USB needs a cIOS, a changed IOS a player puts on the Wii (d2x, in slot 249 as a rule). Project+'s loader hands it
// the drive as if it were the disc, which no IOS of Nintendo's can do. Without one the loader says nothing: the screen goes
// black and the game doesn't start (bug #1281). Slots 200 to 255 are where they go; those with version 65280 are Nintendo's
// empty ones, 236 and 254 are other programs' (a copy of IOS 36, and BootMii).
namespace usbios {
static constexpr int Empty=65280;
static int version(unsigned slot) { return wiichannel::installed(0x0000000100000000ULL|slot); }
// For a problem report: "249 v65535, 250 v65280", or "none".
static void list(char* out,unsigned size) {
    unsigned n=0;
    out[0]=0;
    for(unsigned slot=200;slot<256;++slot) {
        const int v=version(slot);
        if(v>=0 && n+16<size) n+=snprintf(out+n,size-n,"%s%u v%d",n?", ":"",slot,v);
    }
    if(!n) snprintf(out,size,"none");
}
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
static constexpr const char* hint="Brawl on USB needs cIOS 249 (d2x) on this Wii.";
}
