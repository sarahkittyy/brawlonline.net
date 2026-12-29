// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// "Manual Port Forward" (the launcher's setting, [Online] ForceNetplayPort and NetplayPort): the
// player forwarded a UDP port on their router to this PC. Before a search or an Other Games room
// uses it, the matchmaking server is asked to send a packet to it (server/crates/common/src/
// port_check.rs): only if that arrives is the port used. Otherwise the search goes as if the
// setting were off (a random port, UPnP), so a wrong or stale forward never costs a connection.

#pragma once

#include <functional>
#include <optional>

#include <enet/enet.h>

#include "BrawlOnline/Online/ChosenAdapter.h"
#include "Common/CommonTypes.h"

namespace Online::PortCheck
{
enum class Result
{
  Open,     // the server's packet arrived
  Closed,   // the server answered, and its packet did not arrive
  InUse,    // another program (or another game) has the port
  Unknown,  // the server did not answer, or the search ended
};

// The port of the setting, if it is on and a port a game can use.
std::optional<u16> ManualPort();

// Listens on `port` (sending nothing from it) while `server` is asked from another port. Takes a
// round trip if the port is open, about a second if it is not. `cancelled` ends it early.
// `adapter`: asked from it, for the port on it (Online/ChosenAdapter.h).
Result Check(u16 port, const ENetAddress& server, const std::function<bool()>& cancelled,
             const std::optional<ChosenAdapter::Adapter>& adapter = std::nullopt);

// The setting's port if it is on and the check got through to it, else nullopt; says so in the
// log, and on the screen if the port is in use.
std::optional<u16> OpenManualPort(const std::function<bool()>& cancelled);
}  // namespace Online::PortCheck
