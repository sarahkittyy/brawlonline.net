// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "BrawlOnline/Online/SearchGames.h"

#include <chrono>
#include <mutex>

#include <picojson.h>

#include "Common/CommonPaths.h"
#include "Common/FileUtil.h"
#include "Common/Logging/Log.h"

namespace Online::SearchGames
{
namespace
{
using Clock = std::chrono::steady_clock;
constexpr auto REREAD = std::chrono::seconds(1);
constexpr size_t MAX_GAMES = 9;        // the running one and mm's 8 others
constexpr size_t MAX_KEY = 96;         // as mm's games::MAX_KEY_LEN
constexpr size_t MAX_NAME = 32;
constexpr size_t MAX_PATH_LEN = 1024;

std::mutex s_mutex;
List s_list;                    // (under s_mutex)
Clock::time_point s_read_at{};  // (under s_mutex) when the file was read last
bool s_read = false;

std::string_view Folder(std::string_view key)
{
  const size_t colon = key.find(':');
  return colon == std::string_view::npos ? key : key.substr(0, colon);
}

// Whether the list's game `g` is the running one: its key, when the list has the running key; else
// its folder (a list made for another boot file of the same build). Not the folder alone: REX 0.5
// and REX Raturdays share theirs (rex_), and each is a game of its own in a search.
bool IsRunning(const List& list, const Game& g, std::string_view running)
{
  for (const Game& other : list.games)
  {
    if (other.key == running)
      return g.key == running;
  }
  return Folder(g.key) == Folder(running);
}

// Printable ASCII and UTF-8 only, no control characters, at most `max` bytes (cut at a character).
std::string Clean(const std::string& s, size_t max)
{
  std::string out;
  for (size_t i = 0; i < s.size() && out.size() < max; ++i)
  {
    const unsigned char c = static_cast<unsigned char>(s[i]);
    if (c >= 0x20 && c != 0x7F)
      out += static_cast<char>(c);
  }
  while (!out.empty() && (static_cast<unsigned char>(out.back()) & 0xC0) == 0x80)
    out.pop_back();
  if (!out.empty() && (static_cast<unsigned char>(out.back()) & 0xC0) == 0xC0)
    out.pop_back();
  return out;
}

List Read()
{
  List list;
  std::string text;
  if (!File::ReadFileToString(FilePath(), text))
    return list;
  picojson::value v;
  if (!picojson::parse(v, text).empty() || !v.is<picojson::object>())
  {
    WARN_LOG_FMT(NETPLAY, "SearchGames: {} is not a JSON object", FilePath());
    return list;
  }
  const auto& o = v.get<picojson::object>();
  if (const auto it = o.find("onlyThis"); it != o.end() && it->second.is<bool>())
    list.only_this = it->second.get<bool>();
  const auto games = o.find("games");
  if (games == o.end() || !games->second.is<picojson::array>())
    return list;
  for (const auto& g : games->second.get<picojson::array>())
  {
    if (list.games.size() >= MAX_GAMES || !g.is<picojson::object>())
      continue;
    const auto& go = g.get<picojson::object>();
    const auto key = go.find("key");
    const auto name = go.find("name");
    if (key == go.end() || !key->second.is<std::string>())
      continue;
    Game game{Clean(key->second.get<std::string>(), MAX_KEY), ""};
    if (name != go.end() && name->second.is<std::string>())
      game.name = Clean(name->second.get<std::string>(), MAX_NAME);
    for (const auto& [field, out] : {std::pair{"card", &game.card}, std::pair{"boot", &game.boot},
                                     std::pair{"art", &game.art}})
    {
      const auto it = go.find(field);
      if (it != go.end() && it->second.is<std::string>())
        *out = Clean(it->second.get<std::string>(), MAX_PATH_LEN);
    }
    if (const auto color = go.find("color"); color != go.end() && color->second.is<std::string>())
    {
      const std::string& c = color->second.get<std::string>();
      if (c.size() == 7 && c[0] == '#' && c.find_first_not_of("0123456789abcdefABCDEF", 1) == std::string::npos)
        game.color = c;
    }
    if (game.key.empty() || game.key.find(':') == std::string::npos)
      continue;
    if (game.name.empty())
      game.name = std::string(Folder(game.key));
    list.games.push_back(std::move(game));
  }
  return list;
}

void Write(const List& list)
{
  picojson::array games;
  for (const Game& g : list.games)
  {
    picojson::object o;
    o["key"] = picojson::value(g.key);
    o["name"] = picojson::value(g.name);
    if (!g.card.empty())
      o["card"] = picojson::value(g.card);
    if (!g.boot.empty())
      o["boot"] = picojson::value(g.boot);
    if (!g.art.empty())
      o["art"] = picojson::value(g.art);
    if (!g.color.empty())
      o["color"] = picojson::value(g.color);
    games.emplace_back(std::move(o));
  }
  picojson::object root;
  root["version"] = picojson::value(1.0);
  root["games"] = picojson::value(std::move(games));
  root["onlyThis"] = picojson::value(list.only_this);
  const std::string path = FilePath();
  const std::string tmp = path + ".dolphin.tmp";
  if (!File::WriteStringToFile(tmp, picojson::value(root).serialize()) || !File::Rename(tmp, path))
    WARN_LOG_FMT(NETPLAY, "SearchGames: could not write {}", path);
}
}  // namespace

std::string FilePath()
{
  return File::GetUserPath(D_ONLINE_IDX) + "search-games.json";
}

List Get()
{
  std::lock_guard lk(s_mutex);
  const auto now = Clock::now();
  if (!s_read || now - s_read_at >= REREAD)
  {
    s_list = Read();
    s_read_at = now;
    s_read = true;
  }
  return s_list;
}

std::vector<std::string> TicketGames(std::string_view running)
{
  const List list = Get();
  std::vector<std::string> keys;
  if (list.only_this)
    return keys;
  for (const Game& g : list.games)
  {
    if (!IsRunning(list, g, running))
      keys.push_back(g.key);
  }
  return keys;
}

std::string Names(std::string_view running, size_t* count, std::string* own)
{
  const List list = Get();
  std::string mine(Folder(running));
  for (const Game& g : list.games)
  {
    if (IsRunning(list, g, running))
      mine = g.name;
  }
  std::string out = mine;
  size_t n = 1;
  for (const Game& g : list.games)
  {
    if (IsRunning(list, g, running))
      continue;
    out += ", " + g.name;
    ++n;
  }
  if (count)
    *count = n;
  if (own)
    *own = mine;
  return out;
}

std::optional<Game> FindByName(std::string_view name)
{
  for (const Game& g : Get().games)
  {
    if (g.name == name)
      return g;
  }
  return std::nullopt;
}

std::optional<Game> Find(std::string_view key)
{
  for (const Game& g : Get().games)
  {
    if (g.key == key)
      return g;
  }
  return std::nullopt;
}

void SetOnlyThis(bool only_this)
{
  std::lock_guard lk(s_mutex);
  List list = Read();
  list.only_this = only_this;
  Write(list);
  s_list = std::move(list);
  s_read_at = Clock::now();
  s_read = true;
  NOTICE_LOG_FMT(NETPLAY, "SearchGames: {}", only_this ? "this game only" : "the list's games");
}
}  // namespace Online::SearchGames
