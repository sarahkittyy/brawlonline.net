// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "Common/NetworkAdapter.h"

#include <vector>

#ifdef _WIN32
#include <winsock2.h>
#include <ws2tcpip.h>
// After winsock2.h.
#include <iphlpapi.h>

#include "Common/StringUtil.h"
#else
#include <arpa/inet.h>
#include <ifaddrs.h>
#include <net/if.h>
#include <netinet/in.h>
#include <sys/socket.h>
#endif

namespace Common::NetworkAdapter
{
std::optional<Adapter> Find(const std::string& address)
{
  in_addr want{};
  if (inet_pton(AF_INET, address.c_str(), &want) != 1)
    return std::nullopt;
#ifdef _WIN32
  constexpr ULONG FLAGS =
      GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
  ULONG size = 32 * 1024;
  std::vector<u8> buffer;
  ULONG result = ERROR_BUFFER_OVERFLOW;
  // The list can grow between the two calls.
  for (int i = 0; i < 4 && result == ERROR_BUFFER_OVERFLOW; ++i)
  {
    buffer.resize(size);
    result = GetAdaptersAddresses(AF_UNSPEC, FLAGS, nullptr,
                                  reinterpret_cast<IP_ADAPTER_ADDRESSES*>(buffer.data()), &size);
  }
  if (result != NO_ERROR)
    return std::nullopt;
  for (const auto* a = reinterpret_cast<const IP_ADAPTER_ADDRESSES*>(buffer.data()); a; a = a->Next)
  {
    if (a->OperStatus != IfOperStatusUp)
      continue;
    for (const auto* u = a->FirstUnicastAddress; u; u = u->Next)
    {
      const sockaddr* const sa = u->Address.lpSockaddr;
      if (sa->sa_family == AF_INET &&
          reinterpret_cast<const sockaddr_in*>(sa)->sin_addr.s_addr == want.s_addr)
      {
        return Adapter{address, WStringToUTF8(a->FriendlyName), a->IfIndex, a->Ipv6IfIndex};
      }
    }
  }
  return std::nullopt;
#else
  ifaddrs* list = nullptr;
  if (getifaddrs(&list) != 0)
    return std::nullopt;
  std::optional<Adapter> found;
  for (const ifaddrs* a = list; a && !found; a = a->ifa_next)
  {
    if (!a->ifa_addr || a->ifa_addr->sa_family != AF_INET || !(a->ifa_flags & IFF_UP) ||
        reinterpret_cast<const sockaddr_in*>(a->ifa_addr)->sin_addr.s_addr != want.s_addr)
    {
      continue;
    }
    const u32 index = if_nametoindex(a->ifa_name);
    if (index != 0)
      found = Adapter{address, a->ifa_name, index, index};
  }
  freeifaddrs(list);
  return found;
#endif
}

bool SendFrom(NativeSocket socket, const Adapter& adapter, bool ipv6)
{
  const u32 index = ipv6 ? adapter.index6 : adapter.index;
  if (index == 0)
    return false;
#if defined(_WIN32)
  // IPv4's in network byte order, IPv6's in the host's.
  const DWORD value = ipv6 ? index : htonl(index);
  return setsockopt(static_cast<SOCKET>(socket), ipv6 ? IPPROTO_IPV6 : IPPROTO_IP,
                    ipv6 ? IPV6_UNICAST_IF : IP_UNICAST_IF, reinterpret_cast<const char*>(&value),
                    sizeof(value)) == 0;
#elif defined(__APPLE__)
  const unsigned value = index;
  return setsockopt(socket, ipv6 ? IPPROTO_IPV6 : IPPROTO_IP, ipv6 ? IPV6_BOUND_IF : IP_BOUND_IF,
                    &value, sizeof(value)) == 0;
#elif defined(__linux__)
  // Without root since Linux 5.7.
  if (setsockopt(socket, SOL_SOCKET, SO_BINDTODEVICE, adapter.name.c_str(),
                 static_cast<socklen_t>(adapter.name.size() + 1)) == 0)
  {
    return true;
  }
  const u32 value = htonl(index);
  return setsockopt(socket, ipv6 ? IPPROTO_IPV6 : IPPROTO_IP, ipv6 ? IPV6_UNICAST_IF : IP_UNICAST_IF,
                    &value, sizeof(value)) == 0;
#else
  (void)socket;
  return false;
#endif
}
}  // namespace Common::NetworkAdapter
