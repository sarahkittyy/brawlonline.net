// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// Which of two players lets the other's packets out first when their P2P connect is tried again
// after it failed (Matchmaking::HandleConnecting; docs/backend-design.md 1.4, bug report #990).

#pragma once

#include <string>

#include "BrawlOnline/Online/OnlineSession.h"
#include "Common/CommonTypes.h"

namespace Online
{
// The server saw the player's packets leave from another port than its own (a NAT that keeps the
// port, or a UPnP mapping, has the same one). False without both addresses.
inline bool PortChangedOnTheWay(const PlayerInfo& p)
{
  const auto seen = p.ip_address.rfind(':');
  const auto own = p.ip_address_lan.rfind(':');
  return seen != std::string::npos && own != std::string::npos &&
         p.ip_address.substr(seen) != p.ip_address_lan.substr(own);
}

// Whether `self` keeps its connect to `peer` until the peer's packets reach it. `failures`: this
// pair's failed connects in a row, as this game counted them. Both games work it out from what
// both have, so exactly one waits as long as their counts agree; from the third failure on the
// count no longer matters (one of them may have been restarted).
inline bool LetsPeerSendFirst(const std::string& match_id, const PlayerInfo& self,
                              const PlayerInfo& peer, u32 failures)
{
  if (failures == 0)
    return false;
  // First the one whose port was kept: the other's changes in a NAT past its home router, which
  // our router opener does not reach.
  const bool self_changed = PortChangedOnTheWay(self);
  const bool self_first = self_changed != PortChangedOnTheWay(peer) ?
                              !self_changed :
                              self.connect_code < peer.connect_code;
  if (failures == 1)
    return self_first;
  if (failures == 2)
    return !self_first;
  u32 h = 2166136261u;  // FNV-1a
  for (const char c : match_id)
  {
    h ^= static_cast<u8>(c);
    h *= 16777619u;
  }
  return (((h >> 16) & 1) != 0) == self_first;
}
}  // namespace Online
