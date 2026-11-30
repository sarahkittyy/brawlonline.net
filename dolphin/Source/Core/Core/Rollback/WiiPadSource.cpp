// Copyright 2026 brawlonline.net
// SPDX-License-Identifier: GPL-2.0-or-later

// Dolphin's emulated Wii Remotes for the host decode of Wii controllers (Gprb::WiiSource,
// BrawlOnline/Rollback/GameplayRollback.h): read now by the CPU thread, and their past, kept by a
// sampler thread.

#include "BrawlOnline/Rollback/GameplayRollback.h"

#include <algorithm>
#include <array>
#include <atomic>
#include <chrono>
#include <cstdlib>
#include <mutex>
#include <thread>

#include "Common/Thread.h"
#include "Core/Config/MainSettings.h"
#include "Core/Config/WiimoteSettings.h"
#include "Core/Core.h"
#include "Core/HW/Wiimote.h"
#include "Core/HW/WiimoteEmu/ExtensionPort.h"
#include "Core/HW/WiimoteEmu/WiimoteEmu.h"
#include "Core/Rollback/InputSuggest.h"
#include "InputCommon/ControllerInterface/ControllerInterface.h"
#include "InputCommon/InputConfig.h"

namespace Gprb::WiiSource
{
namespace
{
// Emulated Wii Remote `index` as its controls stand, the input devices updated first and the input
// gate set as before a report (BluetoothEmuDevice::Update). The calling thread's input channel.
std::optional<WiiPadRead> ReadControls(int index)
{
  if (index < 0 || index >= 4 || !g_controller_interface.IsInit())
    return std::nullopt;
  if (Config::Get(Config::GetInfoForWiimoteSource(index)) != WiimoteSource::Emulated)
    return std::nullopt;
  InputConfig* const config = ::Wiimote::GetConfig();
  if (!config || index >= config->GetControllerCount())
    return std::nullopt;
  auto* const wiimote = static_cast<WiimoteEmu::Wiimote*>(config->GetController(index));
  if (!wiimote)
    return std::nullopt;

  g_controller_interface.UpdateInput();
  Core::UpdateInputGate(!Config::Get(Config::MAIN_INPUT_BACKGROUND_INPUT),
                        Config::Get(Config::MAIN_LOCK_CURSOR));

  WiimoteEmu::Wiimote::PadControls c;
  if (!wiimote->ReadPadControls(&c))
    return std::nullopt;
  WiiPadRead r;
  r.connected = true;
  r.type = c.extension == WiimoteEmu::ExtensionNumber::CLASSIC ? 1 :
           c.extension == WiimoteEmu::ExtensionNumber::NUNCHUK ? 3 :
                                                                 2;
  r.buttons = c.buttons;
  r.ext_buttons = c.ext_buttons;
  r.lx = c.lx;
  r.ly = c.ly;
  r.rx = c.rx;
  r.ry = c.ry;
  r.lt = c.lt;
  r.rt = c.rt;
  return r;
}

// The sampler's samples of a Wii Remote, each stamped when its read ended (as
// Suggest::MappedHistory's of a mapped GameCube controller, with the same rule in At).
class Past
{
public:
  static constexpr std::size_t SIZE = 512;
  static constexpr auto MAX_GAP = std::chrono::milliseconds(16);

  void Clear() { m_size = 0; }
  void Push(Clock::time_point at, const WiiPadRead& read)
  {
    m_entries[m_next] = {at, read};
    m_next = (m_next + 1) % SIZE;
    m_size = std::min(m_size + 1, SIZE);
  }
  std::optional<WiiPadRead> At(Clock::time_point t) const
  {
    // From the newest back: `later` is the sample after the one looked at.
    const Entry* later = nullptr;
    for (std::size_t i = 0; i < m_size; ++i)
    {
      const Entry& e = m_entries[(m_next + SIZE - 1 - i) % SIZE];
      if (e.at <= t)
      {
        if (!later || later->at - e.at > MAX_GAP)
          return std::nullopt;
        return e.read;
      }
      later = &e;
    }
    return std::nullopt;
  }

private:
  struct Entry
  {
    Clock::time_point at{};
    WiiPadRead read{};
  };
  std::array<Entry, SIZE> m_entries{};
  std::size_t m_next = 0;
  std::size_t m_size = 0;
};

std::mutex s_past_mutex;
Past s_past;
int s_past_index = -1;

std::mutex s_thread_mutex;  // KeepPast's starts and stops
std::thread s_thread;
std::atomic<bool> s_run{false};

// A sample's share of the devices: the sampler leaves them alone this many times as long as a
// sample took (as Suggest's SAMPLE_IDLE_PER_BUSY).
constexpr int IDLE_PER_BUSY = 3;

void SamplerLoop(int index)
{
  Common::SetCurrentThreadName("GPRB Wii sampler");
  // Not the Bluetooth adapter's channel: a relative input (a mouse's motion) gives each channel
  // the motion since that channel's last update, so the reports' are left alone.
  g_controller_interface.SetCurrentInputChannel(ciface::InputChannel::Suggestions);
  const auto period = Suggest::SamplePeriod();
  Suggest::SamplerSleep waiter;
  auto next = Clock::now();
  Clock::time_point earliest{};
  while (s_run.load(std::memory_order_relaxed))
  {
    next += period;
    waiter.Until(std::max(next, earliest));
    const auto start = Clock::now();
    // Times that passed meanwhile are skipped, not sampled in a burst.
    if (start - next >= period)
      next += period * ((start - next) / period);
    const std::optional<WiiPadRead> read = ReadControls(index);
    const auto now = Clock::now();
    std::lock_guard lk(s_past_mutex);
    if (!read)
    {
      // Not seen from now on: no sample stands for that time.
      s_past.Clear();
      next = start + std::chrono::milliseconds(50);
      continue;
    }
    s_past.Push(now, *read);
    earliest = now + IDLE_PER_BUSY * (now - start);
  }
}

void StopSampler()
{
  s_run = false;
  if (s_thread.joinable())
    s_thread.join();
  std::lock_guard lk(s_past_mutex);
  s_past.Clear();
  s_past_index = -1;
}
}  // namespace

std::optional<WiiPadRead> Read(int index)
{
  // As the emulated Bluetooth adapter before its reports.
  g_controller_interface.SetCurrentInputChannel(ciface::InputChannel::Bluetooth);
  return ReadControls(index);
}

void KeepPast(int index)
{
  // PPR_GPRB_WII_PAST=0: no sampler (a read behind schedule takes the controller as it is).
  static const bool on = [] {
    const char* e = std::getenv("PPR_GPRB_WII_PAST");
    return !(e && *e == '0');
  }();
  std::lock_guard lk(s_thread_mutex);
  StopSampler();
  if (index < 0 || index >= 4 || !on)
    return;
  {
    std::lock_guard plk(s_past_mutex);
    s_past_index = index;
  }
  s_run = true;
  s_thread = std::thread(SamplerLoop, index);
}

std::optional<WiiPadRead> ReadAt(int index, Clock::time_point t)
{
  std::lock_guard lk(s_past_mutex);
  if (index < 0 || index != s_past_index)
    return std::nullopt;
  return s_past.At(t);
}
}  // namespace Gprb::WiiSource
