// Copyright 2026 Brawl Online
// SPDX-License-Identifier: GPL-2.0-or-later

#pragma once

#include <string_view>

#include "Common/CommonTypes.h"

namespace Core
{
class CPUThreadGuard;
}

namespace HLE_RidersSkin
{
// Sonic Riders Tournament Edition's disc.
constexpr std::string_view GAME_ID = "GXSRTE";

// The vertex loop of its CPU skinning function (main.dol 0x80022444) in C++ (see the .cpp).
void SkinLoopHook(const Core::CPUThreadGuard& guard);
// The loop's end: PPR_RIDERS_SKIN=check compares there.
void SkinLoopEndHook(const Core::CPUThreadGuard& guard);
u32 LoopAddress();
u32 LoopEndAddress();
bool CheckMode();
}  // namespace HLE_RidersSkin
