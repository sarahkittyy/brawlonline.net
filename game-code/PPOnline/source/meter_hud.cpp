// The Final Smash meter on a HUD without its bar (bug report #984: R+ froze every time a Training
// match loaded on Rival Arena).
//
// P+'s FSMeter.asm shows each player's meter on their HUD portrait (IfPlayer +0xB8, a MuObject):
// every frame of a match it sets the frame of the portrait's texture-SRT animation (InfFace_TopN's
// SRT0, whose length is the meter) with MuObject::setFrameTexSrt (0x800B798C), and never looks
// whether the portrait has one. P+'s info.pac and info_training.pac both have the SRT0; REX's and
// R+'s info_training.pac does not, so there the function called through a null animation (MuObject
// +0x14, its animations; +0x14 of those, the SRT's) in the first frames of a Training match with the
// meter on. The meter is the set rule's OTHER row (0x9017F37F = 1), and R+'s Rival Arena turns it on
// itself as it loads (st_rival.rel, "RivalArenaFSMeter"), whatever the player's rules are.
//
// Without that animation there is no frame to set: the call returns. The meter still fills and gives
// its Final Smash, with no bar.
//
// In assembly because FSMeter.asm keeps r7 (the portrait) and f0 (its int-to-float constant) across
// the call, which the game's own code happens to leave alone: only r12 and ctr are used here.
#include <sy_core.h>

#include "meter_hud.h"

extern "C" {
    void* pponline_origSetFrameTexSrt = NULL;
}

namespace MeterHud {

    __attribute__((naked)) static void hkSetFrameTexSrt()
    {
        asm volatile(
            "lwz 12, 0x14(3)\n\t"
            "cmpwi 12, 0\n\t"
            "beqlr\n\t"
            "lwz 12, 0x14(12)\n\t"
            "cmpwi 12, 0\n\t"
            "beqlr\n\t"
            "lis 12, pponline_origSetFrameTexSrt@ha\n\t"
            "lwz 12, pponline_origSetFrameTexSrt@l(12)\n\t"
            "mtctr 12\n\t"
            "bctr\n\t");
    }

    void install(CoreApi* api)
    {
        api->syReplaceFunc(0x800B798C, reinterpret_cast<void*>(hkSetFrameTexSrt), &pponline_origSetFrameTexSrt);
    }
}
