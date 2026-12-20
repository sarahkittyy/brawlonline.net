// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "BrawlOnline/Online/InputView.h"

#include <algorithm>
#include <cstdlib>
#include <mutex>
#include <optional>

#include <picojson.h>

#include "BrawlOnline/Config/OnlineSettings.h"
#include "BrawlOnline/Engine.h"
#include "BrawlOnline/Rollback/GameplayRollback.h"
#include "Common/Config/Config.h"
#include "Common/FileUtil.h"
#include "Common/Logging/Log.h"
#include "Core/HW/Memmap.h"
#include "Core/System.h"

namespace Online::InputView
{
namespace
{
std::mutex s_mutex;
View s_view;
// The pad this machine's player last pressed (shown outside a gameplay session); -1: none yet.
int s_active_pad = -1;
// Fields counted by OnHardwareField; the pads the hardware gave the game (SetHardwarePad) and the
// field each was last given in (0: never).
u64 s_fields = 1;
std::array<Pad, PADS> s_hardware{};
std::array<u64, PADS> s_hardware_field{};
// Fields left for which the game's own pads (OnFrameEnd) stand over the hardware's.
u32 s_guest_fields = 0;
// The last views with the emulated time each was published at, oldest first (GetAt: a rendered
// video's frame, read back well after the CPU thread went on).
struct Stamped
{
  u64 ticks = 0;
  View view;
};
constexpr size_t HISTORY = 64;
std::array<Stamped, HISTORY> s_history{};
size_t s_history_count = 0;
size_t s_history_next = 0;
constexpr u32 GUEST_HOLD_FIELDS = 30;
// A pad the game has not read for this long has no controller (a GameCube port nothing reads, a
// Wii Remote that disconnected): a game polls its controllers at least once a frame.
constexpr u64 HARDWARE_STALE_FIELDS = 120;

// A stick this far from the middle counts as a press (both kinds' units: GameCube -128..127, Wii
// -100..100), so a resting stick's drift does not take the display to its controller.
constexpr int STICK_PRESS = 24;
constexpr int TRIGGER_PRESS = 60;
constexpr size_t MAX_FILE = 4096;

u32 BE32(const u8* p)
{
  return (u32{p[0]} << 24) | (u32{p[1]} << 16) | (u32{p[2]} << 8) | u32{p[3]};
}

bool Pressed(const Pad& p)
{
  return p.buttons != 0 || std::abs(p.stick_x) > STICK_PRESS || std::abs(p.stick_y) > STICK_PRESS ||
         std::abs(p.sub_x) > STICK_PRESS || std::abs(p.sub_y) > STICK_PRESS ||
         p.trigger_l > TRIGGER_PRESS || p.trigger_r > TRIGGER_PRESS;
}
}  // namespace

bool Decode(const u8* r, Pad* out)
{
  // gfPadStatus +0x38: the error (s8; 0 NONE); +0x3C: the type, a u32 0-3.
  if (r[0x38] != 0 || r[0x3C] != 0 || r[0x3D] != 0 || r[0x3E] != 0 || r[0x3F] > 3)
    return false;
  out->type = static_cast<Type>(r[0x3F]);
  out->buttons = BE32(r);
  out->stick_x = static_cast<s8>(r[0x30]);
  out->stick_y = static_cast<s8>(r[0x31]);
  out->sub_x = static_cast<s8>(r[0x32]);
  out->sub_y = static_cast<s8>(r[0x33]);
  out->trigger_l = r[0x34];
  out->trigger_r = r[0x35];
  return true;
}

namespace
{
// The view of the frame published at `ticks` (under s_mutex). An emulated time not after the
// newest kept one (a seek's savestate, a new game) ends the timeline those were of.
void Store(const View& v, u64 ticks)
{
  s_view = v;
  while (s_history_count > 0)
  {
    const size_t last = (s_history_next + HISTORY - 1) % HISTORY;
    if (s_history[last].ticks < ticks)
      break;
    s_history_next = last;
    --s_history_count;
  }
  s_history[s_history_next] = Stamped{ticks, v};
  s_history_next = (s_history_next + 1) % HISTORY;
  s_history_count = std::min(s_history_count + 1, HISTORY);
}

// The pads of a frame (GameCube 0-3, Wii Remotes 4-7) into the view: `show` a bit for each pad to
// show (as its in-game port: pad % 4), 0: this machine's controller, the pad pressed last.
// Under s_mutex.
void Publish(std::array<Pad, PADS>& decoded, const std::array<bool, PADS>& has, u32 show, u64 ticks)
{
  View v;
  for (u32 i = 0; i < PADS; ++i)
    decoded[i].pad = static_cast<int>(i);
  if (show != 0)
  {
    // In port order, a port's GameCube controller before its Wii Remote.
    for (u32 port = 0; port < MAX_SHOWN; ++port)
    {
      for (const u32 i : {port, port + 4})
      {
        if (!(show & (1u << i)) || !has[i] || v.count >= MAX_SHOWN)
          continue;
        Pad p = decoded[i];
        p.port = static_cast<int>(port);
        v.pads[v.count++] = p;
      }
    }
  }
  else
  {
    // This machine's controllers: the one pressed last (a press on another takes the display
    // there). While it has no controller (a Wii Remote reconnecting, its extension plugged in)
    // the first that has one is shown, and it comes back with its controller.
    for (u32 i = 0; i < PADS; ++i)
    {
      if (has[i] && Pressed(decoded[i]) &&
          (s_active_pad < 0 || !has[s_active_pad] || !Pressed(decoded[s_active_pad])))
      {
        s_active_pad = static_cast<int>(i);
        break;
      }
    }
    int shown = s_active_pad;
    if (shown < 0 || !has[shown])
    {
      shown = -1;
      for (u32 i = 0; i < PADS && shown < 0; ++i)
      {
        if (has[i])
          shown = static_cast<int>(i);
      }
      if (s_active_pad < 0)
        s_active_pad = shown;
    }
    if (shown >= 0)
      v.pads[v.count++] = decoded[shown];
  }
  v.frames = s_view.frames + 1;
  Store(v, ticks);
}
}  // namespace

void OnFrameEnd(const u8* pads, u32 ports, u64 ticks)
{
  std::array<Pad, PADS> decoded{};
  std::array<bool, PADS> has{};
  for (u32 i = 0; i < PADS; ++i)
    has[i] = Decode(pads + i * PAD_SIZE, &decoded[i]);
  // Each port's record is in its GameCube or its Wii Remote pad (the other has no controller).
  u32 show = 0;
  for (u32 port = 0; port < MAX_SHOWN; ++port)
  {
    if (ports & (1u << port))
      show |= has[port] ? 1u << port : has[port + 4] ? 1u << (port + 4) : 0;
  }
  std::lock_guard lk(s_mutex);
  s_guest_fields = GUEST_HOLD_FIELDS;
  if (ports != 0 && show == 0)
  {
    // None of the ports has a controller this frame: nothing to show.
    View none;
    none.frames = s_view.frames + 1;
    Store(none, ticks);
    return;
  }
  Publish(decoded, has, show, ticks);
}

void SetHardwarePad(u32 pad, const Pad& p)
{
  if (pad >= PADS)
    return;
  std::lock_guard lk(s_mutex);
  s_hardware[pad] = p;
  s_hardware_field[pad] = s_fields;
}

void OnHardwareField(u32 pads, u64 ticks)
{
  std::lock_guard lk(s_mutex);
  ++s_fields;
  // The game's own pads were read lately (Brawl): those, not the hardware's.
  if (s_guest_fields > 0)
  {
    --s_guest_fields;
    return;
  }
  std::array<Pad, PADS> decoded = s_hardware;
  std::array<bool, PADS> has{};
  for (u32 i = 0; i < PADS; ++i)
    has[i] = s_hardware_field[i] != 0 && s_fields - s_hardware_field[i] <= HARDWARE_STALE_FIELDS;
  Publish(decoded, has, pads, ticks);
}

void SampleGuest(u32 ports)
{
  auto& memory = Core::System::GetInstance().GetMemory();
  const Gprb::Guest g(memory);
  // gfPadSystem made (its pointer set): the pads are its, not whatever the boot left there.
  if (g.Ptr32(Gprb::Addr::PAD_SYSTEM_PTR) != Gprb::Addr::PAD_STATUS - 0x40)
    return;
  const u8* pads = g.Ptr(Gprb::Addr::PAD_STATUS, PADS * PAD_SIZE);
  if (pads)
    OnFrameEnd(pads, ports, BrawlOnline::GetEngine().GetTicks());
}

View Get()
{
  std::lock_guard lk(s_mutex);
  return s_view;
}

View GetAt(u64 ticks)
{
  std::lock_guard lk(s_mutex);
  if (s_history_count == 0)
    return View{};
  const size_t first = (s_history_next + HISTORY - s_history_count) % HISTORY;
  // Newest first: the last view published at or before `ticks`, else the oldest kept.
  for (size_t n = s_history_count; n-- > 0;)
  {
    const Stamped& e = s_history[(first + n) % HISTORY];
    if (e.ticks <= ticks)
      return e.view;
  }
  return s_history[first].view;
}

void Reset()
{
  std::lock_guard lk(s_mutex);
  s_view = View{};
  s_history_count = 0;
  s_history_next = 0;
  s_active_pad = -1;
  s_hardware_field.fill(0);
  s_guest_fields = 0;
}

void PollLauncherFile(const std::string& online_dir)
{
  const std::string path = online_dir + "input-display.json";
  if (!File::Exists(path))
    return;
  std::string text;
  const bool read = File::GetSize(path) <= MAX_FILE && File::ReadFileToString(path, text);
  File::Delete(path, File::IfAbsentBehavior::NoConsoleWarning);
  picojson::value v;
  if (!read || !picojson::parse(v, text).empty() || !v.is<picojson::object>())
  {
    WARN_LOG_FMT(BRAWLBACK, "input-display.json unreadable or not a JSON object: ignored");
    return;
  }
  const auto& o = v.get<picojson::object>();
  const auto number = [&](const char* k, int lo, int hi) -> std::optional<int> {
    const auto it = o.find(k);
    if (it == o.end() || !it->second.is<double>())
      return std::nullopt;
    const double d = it->second.get<double>();
    if (!(d >= lo && d <= hi))
      return std::nullopt;
    return static_cast<int>(d);
  };
  const auto version = number("version", 1, 1);
  const auto enabled = o.find("enabled");
  const auto x = number("x", 0, 1000);
  const auto y = number("y", 0, 1000);
  const auto width = number("width", Config::INPUT_DISPLAY_MIN_WIDTH, Config::INPUT_DISPLAY_MAX_WIDTH);
  if (!version || enabled == o.end() || !enabled->second.is<bool>() || !x || !y || !width)
  {
    WARN_LOG_FMT(BRAWLBACK, "input-display.json: not version 1 with enabled, x, y and width: ignored");
    return;
  }
  INFO_LOG_FMT(BRAWLBACK, "launcher: input display {} at {},{} width {}",
               enabled->second.get<bool>() ? "on" : "off", *x, *y, *width);
  Config::SetBaseOrCurrent(Config::ONLINE_INPUT_DISPLAY, enabled->second.get<bool>());
  Config::SetBaseOrCurrent(Config::ONLINE_INPUT_DISPLAY_X, *x);
  Config::SetBaseOrCurrent(Config::ONLINE_INPUT_DISPLAY_Y, *y);
  Config::SetBaseOrCurrent(Config::ONLINE_INPUT_DISPLAY_WIDTH, *width);
  if (const auto everyone = o.find("everyone"); everyone != o.end() && everyone->second.is<bool>())
    Config::SetBaseOrCurrent(Config::ONLINE_INPUT_DISPLAY_EVERYONE, everyone->second.get<bool>());
}
}  // namespace Online::InputView
