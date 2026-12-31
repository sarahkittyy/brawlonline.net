// Copyright 2017 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#pragma once

#ifdef USE_UPNP

#include <chrono>
#include <optional>
#include <string>

#include "Common/CommonTypes.h"
#include "Common/NetworkAdapter.h"

namespace Common::UPnP
{
void TryPortmapping(u16 port);
void StopPortmapping();

// Online play's mapping (Core/Online/Matchmaking.cpp), separate from the netplay host's above.
// Looking for the router's UPnP service takes about 2 s (8 s when nothing answers), and asking it
// over NAT-PMP up to 1.75 s, so both start in the background (once per process; later calls do
// nothing).
void StartDiscovery();
// The adapter whose router is asked (Online/ChosenAdapter.h); nullopt, as it starts: the one the
// system sends the internet's traffic from. Another one than before starts the search for the
// router again, and drops the mappings the other router made.
void SetAdapter(const std::optional<NetworkAdapter::Adapter>& adapter);
// Asks the router to forward UDP `port` on its internet side to `port` on this machine, over UPnP
// or else NAT-PMP (Common/NatPmp.h), waiting up to `wait` for the discovery. Replaces the mapping
// this made before in the same `slot`: 0 the search's, 1 a 2v2 party's pair room's, which
// connects beside the search on a port of its own (Core/Online/OnlineClient.h). Logs what
// happened; returns whether the router took the mapping.
constexpr int MAP_SLOTS = 2;
bool MapUdpPort(u16 port, std::chrono::milliseconds wait, int slot = 0);
// Removes the mappings MapUdpPort made, if any (with `only_port`, only that port's: an Other Games
// room's session leaves a later search's mapping alone).
void UnmapUdpPort(u16 only_port = 0);
// The router's internet address as it reported it over UPnP (or NAT-PMP, without UPnP), once the
// discovery is done ("" before that, or with no router found).
std::string ExternalAddress();
// Whether the router answered UPnP without an IPv4 internet address of its own: a DS-Lite line,
// whose IPv4 leaves through a tunnel to the ISP's carrier NAT (the AFTR), which picks the ports.
bool RouterHasNoIPv4Address();
// The UPnP control URL of a router that keeps losing the mappings it took ("" if none is known):
// MapUdpPort makes none on it. Found out here (two losses in a row), kept by the caller, who sets
// it again after a start; "" lets the router have mappings again.
std::string LosingRouter();
void SetLosingRouter(const std::string& control_url);
}  // namespace Common::UPnP

#endif
