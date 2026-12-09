#pragma once

#include <sy_core.h>

// A stage that reads the clock (OSGetTime) in an online match or a replay is given the same time
// on every machine (stage_clock.cpp): REX Raturdays' Fancy Ruins builds its day or night version
// from the hour, so two players whose clocks were on either side of 6:00 or 18:00 played two
// different stages and desynced as the game began.
namespace StageClock {
    void install(CoreApi* api);
}
