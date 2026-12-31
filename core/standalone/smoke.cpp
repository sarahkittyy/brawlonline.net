// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// The standalone core links and starts: Dolphin's Common (logging, config, files), the core's
// online settings, and a match-less session with an engine that only answers.
//
// --configtest <scratch folder>: a save writes only the settings the game changed, so what Dolphin's
// Controllers window wrote meanwhile stays (bug report #1206).

#include <cstdio>
#include <filesystem>
#include <fstream>
#include <string>

#include "BrawlOnline/Compat.h"
#include "BrawlOnline/Config/OnlineSettings.h"
#include "Common/Config/Config.h"
#include "Common/IniFile.h"
#include "Common/StringUtil.h"

namespace
{
int s_failures = 0;

void Expect(const std::string& file, const char* section, const char* key, const std::string& want,
            const char* what)
{
  Common::IniFile ini;
  ini.Load(file);
  std::string got;
  ini.GetOrCreateSection(section)->Get(key, &got, "(none)");
  const bool ok = got == want;
  std::printf("%s %s: [%s] %s = %s\n", ok ? "ok  " : "FAIL", what, section, key, got.c_str());
  if (!ok)
    ++s_failures;
}

void Write(const std::string& file, const char* text)
{
  std::ofstream(StringToPath(file), std::ios::trunc) << text;
}

int ConfigTest(const std::string& folder)
{
  std::filesystem::create_directories(StringToPath(folder) / "Config");
  const std::string file = folder + "/Config/Dolphin.ini";
  Write(file, "[Core]\nSIDevice0 = 6\n[Online]\nInputDelay = 2\n");
  BrawlOnline::InitCompat(folder);

  // Dolphin's Controllers window: port 1 is the GameCube adapter now.
  Write(file, "[Core]\nSIDevice0 = 12\n[Online]\nInputDelay = 2\n");
  Config::SetBase(Config::ONLINE_CHAT_WINDOW, std::string("2 1 2 3000 4000 0"));
  Config::Save();
  Expect(file, "Core", "SIDevice0", "12", "the window's port stays");
  Expect(file, "Online", "ChatWindow", "2 1 2 3000 4000 0", "the game's change is saved");
  Expect(file, "Online", "InputDelay", "2", "the rest stays");

  // A setting the game changes twice, the second time back to what it read at start.
  Config::SetBase(Config::ONLINE_INPUT_DELAY, 5);
  Config::Save();
  Expect(file, "Online", "InputDelay", "5", "changed");
  Config::SetBase(Config::ONLINE_INPUT_DELAY, 2);
  Config::Save();
  Expect(file, "Online", "InputDelay", "2", "changed back");
  Expect(file, "Core", "SIDevice0", "12", "the window's port still stays");

  // The file is gone: all of the game's settings are written.
  std::filesystem::remove(StringToPath(file));
  Config::SetBase(Config::ONLINE_INPUT_DELAY, 3);
  Config::Save();
  Expect(file, "Online", "InputDelay", "3", "a lost file is written again");
  Expect(file, "Online", "ChatWindow", "2 1 2 3000 4000 0", "a lost file is written again");

  BrawlOnline::ShutdownCompat();
  std::printf("%s\n", s_failures == 0 ? "all passed" : "FAILED");
  return s_failures == 0 ? 0 : 1;
}
}  // namespace

int main(int argc, char** argv)
{
  if (argc >= 3 && std::string(argv[1]) == "--configtest")
    return ConfigTest(argv[2]);
  std::printf("%s\n", std::string(StripWhitespace("  brawl online core: standalone smoke  ")).c_str());
  return 0;
}
