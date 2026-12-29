// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// The adapter the player chose in the launcher ("Network for online games", [Online] LanIP
// "a.b.c.d/prefix"), when it is a way to the internet of its own beside the one the system uses:
// their Ethernet or Wi-Fi while a VPN is up. Matchmaking, the P2P connection, the match and the
// router's port mapping then all go out of it (bug report #1096: a VPN app's adapter took the
// game's packets even with Dolphin excluded from the VPN, changed their port, and hid the router
// from UPnP).
//
// A network of friends (ZeroTier, Tailscale, Hamachi) is chosen in the same setting and does not
// lead to our server, though some of those adapters have a default route that leads nowhere. So
// the adapter counts only once our server answered through it; until then, and for those, the
// system's routes stay in use, and players on that network are reached there
// (Config::GetChosenNetwork).

#pragma once

#include <functional>
#include <optional>

#include <enet/enet.h>

#include "Common/NetworkAdapter.h"

namespace Online::ChosenAdapter
{
using Adapter = Common::NetworkAdapter::Adapter;

// The adapter to send from; nullopt: as the system routes. The first call for an adapter asks the
// server through it, up to CHECK_MS (GameBridge does at boot, off the searches' path); after that
// the answer is known, and an adapter that led nowhere is asked again in the background now and
// then. Also gives the port mapping's search for the router the same adapter. `cancelled` ends a
// wait early.
constexpr int CHECK_MS = 3000;
std::optional<Adapter> Current(const std::function<bool()>& cancelled = {});

// The server did not answer through the adapter Current() gave: the next call asks again.
void Forget();

// Whether the server answers a connect from `adapter` within CHECK_MS.
bool Reaches(const Adapter& adapter, const ENetAddress& server,
             const std::function<bool()>& cancelled = {});

// `socket` sends from `adapter`, if there is one; logs a refusal.
void Use(ENetSocket socket, const std::optional<Adapter>& adapter, bool ipv6 = false);
}  // namespace Online::ChosenAdapter
