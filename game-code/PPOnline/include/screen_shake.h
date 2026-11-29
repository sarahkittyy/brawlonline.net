#pragma once

#include <sy_core.h>

// Disable screen shake (LOCAL.noShake): the picture does not shake with the camera's quakes, while
// the match's cameras shake the same on every machine (screen_shake.cpp).
namespace ScreenShake {
    void install(CoreApi* api);
}
