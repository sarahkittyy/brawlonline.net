// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#pragma once

#include <cstdint>
#include <optional>
#include <string>

#include "Common/CommonTypes.h"

// One of this machine's network adapters, and sockets that send from it whatever the system's
// routes say: with a VPN up, the routes take everything into the VPN's adapter.
namespace Common::NetworkAdapter
{
#ifdef _WIN32
using NativeSocket = std::uintptr_t;  // SOCKET
#else
using NativeSocket = int;
#endif

struct Adapter
{
  std::string address;  // the IPv4 address it was found by, "a.b.c.d"
  std::string name;     // for logs, and Linux's SO_BINDTODEVICE
  u32 index = 0;        // the system's interface index
  u32 index6 = 0;       // its IPv6 one (Windows can number them apart; 0: no IPv6 on it)
  bool operator==(const Adapter&) const = default;
};

// The adapter that has this IPv4 address and is up, if any.
std::optional<Adapter> Find(const std::string& address);

// What `socket` sends goes out of `adapter`. Set it before the socket sends or connects. What
// comes in is not limited (but on Linux, where only the adapter's packets are taken). False: the
// system refused, and the socket is as it was.
bool SendFrom(NativeSocket socket, const Adapter& adapter, bool ipv6 = false);
}  // namespace Common::NetworkAdapter
