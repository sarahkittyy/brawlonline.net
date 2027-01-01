#pragma once
#include "variant.h"

#include <sy_core.h>

// Gecko Codes > Disable Screen Shake (LOCAL.codes, CODE_NO_SCREEN_SHAKE): the picture does not shake with the camera's quakes, while
// the match's cameras shake the same on every machine (screen_shake.cpp).
namespace ScreenShake {
#if PPON_LAUNCHER_LOOKS
    void install(CoreApi* api);
#else
    inline void install(CoreApi*) {}
#endif
}
