// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// The gameplay-only session (Gprb::Session) as an Online::SessionBackend: matchmaking hands a
// connected peer over (Online::Session::Start), and this backend turns it into a Gprb::Session
// network session on the punched port (docs/backend-design.md 5.5).

#pragma once

#include <memory>
#include <optional>
#include <string>

#include "BrawlOnline/Online/OnlineSession.h"

namespace Gprb
{
struct OnlineBackendOptions
{
  std::optional<int> delay;          // input delay; unset: picked per game (AutoInputDelay)
  std::string region_set = "gp-v29";  // Data/Sys/Rollback/<name>.json
  bool dedupe_resim_sounds = true;
};

void SetOnlineBackendOptions(const OnlineBackendOptions& options);
std::unique_ptr<Online::SessionBackend> MakeOnlineBackend();
// Online::Session::RegisterFactory("gameplay", MakeOnlineBackend). The frontends (DolphinQt and
// DolphinNoGUI) call it at start-up, before Online::Session::SelectConfigured(); "gameplay" is the
// default [Online] SessionBackend. It also makes emulation stopping (the game window closed)
// leave a network session at once.
void RegisterOnlineBackend();

// Other players' games run with this one: a Brawl session (connecting to the end of its set, menus
// included) or a whole-machine one. Dolphin's own pause, frame advance and slower speed are refused
// then: they stop this machine only, and the others wait for its inputs (bug report #929: F10 as a
// lag switch).
bool InOnlineSession();
}  // namespace Gprb
