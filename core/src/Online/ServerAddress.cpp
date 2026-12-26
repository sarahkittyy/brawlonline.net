// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "BrawlOnline/Online/ServerAddress.h"

#include <mutex>
#include <utility>

#include <picojson.h>

#include "Common/CommonPaths.h"
#include "Common/FileUtil.h"
#include "Common/Logging/Log.h"

namespace Online::ServerAddress
{
namespace
{
std::mutex s_mutex;
Lookup s_lookup;             // the tests'
std::string s_kept_host;     // the name s_kept_address is of
std::string s_kept_address;  // "15.204.242.219"; empty: none is kept
bool s_loaded = false;       // the file was read
bool s_failing = false;      // the last lookup of s_kept_host failed

std::string KeptPath()
{
  return File::GetUserPath(D_ONLINE_IDX) + "server-address.json";
}

std::string AddressText(const ENetAddress& address)
{
  char text[64]{};
  if (enet_address_get_host_ip(&address, text, sizeof(text) - 1) != 0)
    return {};
  return text;
}

void LoadLocked()
{
  if (s_loaded)
    return;
  s_loaded = true;
  const std::string path = KeptPath();
  std::string contents;
  picojson::value root;
  if (!File::Exists(path) || File::GetSize(path) > 4096 ||
      !File::ReadFileToString(path, contents) || !picojson::parse(root, contents).empty() ||
      !root.is<picojson::object>())
  {
    return;
  }
  const auto& o = root.get<picojson::object>();
  const auto host = o.find("host");
  const auto address = o.find("address");
  ENetAddress parsed{};
  if (host == o.end() || !host->second.is<std::string>() || address == o.end() ||
      !address->second.is<std::string>() ||
      enet_address_set_host_ip(&parsed, address->second.get<std::string>().c_str()) != 0 ||
      parsed.host == ENET_HOST_ANY)
  {
    return;
  }
  s_kept_host = host->second.get<std::string>();
  s_kept_address = address->second.get<std::string>();
}

void SaveLocked()
{
  picojson::object o;
  o["host"] = picojson::value(s_kept_host);
  o["address"] = picojson::value(s_kept_address);
  const std::string path = KeptPath();
  const std::string tmp = path + ".dolphin.tmp";
  if (!File::CreateFullPath(path) ||
      !File::WriteStringToFile(tmp, picojson::value(o).serialize()) || !File::Rename(tmp, path))
  {
    WARN_LOG_FMT(NETPLAY, "Online: unable to write {}", path);
  }
}
}  // namespace

bool Resolve(const std::string& host, ENetAddress* address)
{
  // An address needs no DNS and is not worth keeping (staging, the tests).
  if (enet_address_set_host_ip(address, host.c_str()) == 0)
    return true;

  Lookup lookup;
  {
    std::lock_guard lk(s_mutex);
    lookup = s_lookup;
  }
  ENetAddress found{};
  const bool ok =
      lookup ? lookup(host, &found) : enet_address_set_host(&found, host.c_str()) == 0;

  std::lock_guard lk(s_mutex);
  LoadLocked();
  if (ok)
  {
    address->host = found.host;
    const std::string text = AddressText(found);
    if (s_failing && s_kept_host == host)
      NOTICE_LOG_FMT(NETPLAY, "Online: {} is looked up again: {}", host, text);
    s_failing = false;
    if (!text.empty() && (s_kept_host != host || s_kept_address != text))
    {
      s_kept_host = host;
      s_kept_address = text;
      SaveLocked();
    }
    return true;
  }
  if (s_kept_host != host || s_kept_address.empty() ||
      enet_address_set_host_ip(address, s_kept_address.c_str()) != 0)
  {
    WARN_LOG_FMT(NETPLAY, "Online: the lookup of {} failed, and no earlier address is kept", host);
    return false;
  }
  if (!s_failing)
  {
    WARN_LOG_FMT(NETPLAY, "Online: the lookup of {} failed (this PC's DNS); using {} from before",
                 host, s_kept_address);
  }
  s_failing = true;
  return true;
}

std::string TextFor(const std::string& host)
{
  std::lock_guard lk(s_mutex);
  return s_failing && s_kept_host == host && !s_kept_address.empty() ? s_kept_address : host;
}

void SetLookupForTesting(Lookup lookup)
{
  std::lock_guard lk(s_mutex);
  s_lookup = std::move(lookup);
  s_kept_host.clear();
  s_kept_address.clear();
  s_loaded = false;
  s_failing = false;
}
}  // namespace Online::ServerAddress
