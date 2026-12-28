// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// Opening our router for a peer's block of ports (BrawlOnline/Online/PortBlock.h).

#include <gtest/gtest.h>

#include "BrawlOnline/Online/PortBlock.h"

using namespace Online;

TEST(PortBlock, HoldsThePortsOfOneCarrierNat)
{
  // Bug report #1095's ports, as the server saw them.
  for (const u16 port : {35876, 36004, 36273, 36803, 36842, 35840, 36863})
    EXPECT_EQ(PortBlockStart(port), 35840u);
  EXPECT_EQ(PortBlockStart(65535), 64512u);
  EXPECT_EQ(PortBlockStart(80), 0u);
}

TEST(PortBlock, SendsToTheWholeBlockAndPutsTheTtlBack)
{
  ASSERT_EQ(enet_initialize(), 0);
  ENetAddress any{};
  any.host = ENET_HOST_ANY;
  any.port = 0;
  const ENetSocket to = enet_socket_create(ENET_SOCKET_TYPE_DATAGRAM);
  const ENetSocket from = enet_socket_create(ENET_SOCKET_TYPE_DATAGRAM);
  ASSERT_EQ(enet_socket_bind(to, &any), 0);
  ASSERT_EQ(enet_socket_bind(from, &any), 0);
  enet_socket_set_option(to, ENET_SOCKOPT_NONBLOCK, 1);
  ENetAddress listening{};
  ASSERT_EQ(enet_socket_get_address(to, &listening), 0);
  int ttl_before = 0;
  ASSERT_EQ(enet_socket_get_option(from, ENET_SOCKOPT_TTL, &ttl_before), 0);

  // The server saw another port of the block than the one that listens.
  ENetAddress peer{};
  ASSERT_EQ(enet_address_set_host(&peer, "127.0.0.1"), 0);
  peer.port = static_cast<enet_uint16>(listening.port ^ 1);
  PortBlockOpener opener(peer);
  int parts = 0;
  while (!opener.Done() && parts < 100)
  {
    opener.SendPart(from);
    parts++;
  }
  EXPECT_EQ(parts, 8);

  int ttl_after = 0;
  EXPECT_EQ(enet_socket_get_option(from, ENET_SOCKOPT_TTL, &ttl_after), 0);
  EXPECT_EQ(ttl_after, ttl_before);

  enet_uint32 wait = ENET_SOCKET_WAIT_RECEIVE;
  ASSERT_EQ(enet_socket_wait(to, &wait, 1000), 0);
  EXPECT_NE(wait & ENET_SOCKET_WAIT_RECEIVE, 0u);
  u8 data[16]{};
  ENetBuffer buffer{};
  buffer.data = data;
  buffer.dataLength = sizeof(data);
  ENetAddress sender{};
  EXPECT_EQ(enet_socket_receive(to, &sender, &buffer, 1), 1);
  EXPECT_EQ(enet_socket_receive(to, &sender, &buffer, 1), 0);  // once, not once per part
  enet_socket_destroy(to);
  enet_socket_destroy(from);
  enet_deinitialize();
}
