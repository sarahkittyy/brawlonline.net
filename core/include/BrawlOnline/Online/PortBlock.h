// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// Opens our own router for every port a peer's carrier NAT may send from
// (Matchmaking::HandleConnecting; docs/backend-design.md 1.4, bug report #1095).

#pragma once

#include <algorithm>

#include <enet/enet.h>

#include "Common/CommonTypes.h"

namespace Online
{
// Many carrier NATs give a player one block of ports and send to each destination from another
// port of it: JURG#716's were 36004, 36273, 36803, 35973, ... toward the server, all 28 of a day
// in 35840-36863. The peer then hears them from a port it never sent to, which its router drops.
// A datagram to each port of the block opens the peer's own router for whichever one it is, and
// the player's next connect resend gets in, as with Common::ENet::PunchLowPorts.
constexpr u32 PORT_BLOCK_SIZE = 1024;

inline u32 PortBlockStart(u16 seen_port)
{
  return seen_port / PORT_BLOCK_SIZE * PORT_BLOCK_SIZE;
}

// One peer's block, sent a part at a time so that a home router's queue holds it.
class PortBlockOpener
{
public:
  explicit PortBlockOpener(const ENetAddress& peer) : m_peer(peer) {}

  bool Done() const { return m_sent >= PORT_BLOCK_SIZE; }

  void SendPart(ENetSocket socket)
  {
    // Past our router and a modem that is a router too, and no further: the datagrams never reach
    // the peer. The TTL is put back after.
    constexpr int TTL = 3;
    constexpr u32 PART = 128;
    const u32 end = std::min(m_sent + PART, PORT_BLOCK_SIZE);
    int old_ttl = 0;
    if (enet_socket_get_option(socket, ENET_SOCKOPT_TTL, &old_ttl) != 0 || old_ttl <= 0 ||
        enet_socket_set_option(socket, ENET_SOCKOPT_TTL, TTL) != 0)
    {
      m_sent = PORT_BLOCK_SIZE;
      return;
    }
    // One byte: ENet drops anything shorter than its header.
    u8 byte = 0;
    ENetBuffer buffer{};
    buffer.data = &byte;
    buffer.dataLength = 1;
    for (; m_sent < end; m_sent++)
    {
      ENetAddress to = m_peer;
      to.port = static_cast<enet_uint16>(PortBlockStart(m_peer.port) + m_sent);
      if (to.port != 0)
        enet_socket_send(socket, &to, &buffer, 1);
    }
    enet_socket_set_option(socket, ENET_SOCKOPT_TTL, old_ttl);
  }

private:
  ENetAddress m_peer;
  u32 m_sent = 0;
};
}  // namespace Online
