// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// Gprb::ReadHostPad (bug report #70): a network session's reads of the local controllers stand
// for their instant on the throttle's schedule. The harness's pad_set is the controller here (the
// Wii U adapter source without an adapter reads only the harness).

#include <algorithm>
#include <chrono>
#include <iterator>
#include <string>
#include <thread>

#include <gtest/gtest.h>

#include "BrawlOnline/Config/OnlineSettings.h"
#include "Common/Config/Config.h"
#include "Common/FileUtil.h"
#include "Core/ConfigManager.h"
#include "Core/Core.h"
#include "Core/CoreTiming.h"
#include "Core/HW/Memmap.h"
#include "Core/Harness/HarnessInternal.h"
#include "Core/PowerPC/PowerPC.h"
#include "Core/Rollback/MachineSession.h"
#include "BrawlOnline/Rollback/GameplayRollback.h"
#include "Core/System.h"
#include "InputCommon/GCPadStatus.h"
#include "UICommon/UICommon.h"

using namespace std::chrono_literals;

namespace
{
class HostPadReadTest : public ::testing::Test
{
protected:
  void SetUp() override
  {
    m_profile_path = File::CreateTempDir();
    ASSERT_FALSE(m_profile_path.empty());
    Core::DeclareAsCPUThread();
    UICommon::SetUserDirectory(m_profile_path);
    Config::Init();
    SConfig::Init();
    m_system.GetPowerPC().Init(PowerPC::CPUCore::Interpreter);
    m_system.GetCoreTiming().Init();
    m_system.GetMemory().Init();
  }
  void TearDown() override
  {
    Gprb::SetHostPadsScheduled(false);
    Gprb::ClearHostPadPlaysPort();
    Harness::Internal::PadClear(0);
    m_system.GetMemory().Shutdown();
    m_system.GetCoreTiming().Shutdown();
    m_system.GetPowerPC().Shutdown();
    SConfig::Shutdown();
    Config::Shutdown();
    Core::UndeclareAsCPUThread();
    File::DeleteDirRecursively(m_profile_path);
  }

  static GCPadStatus Pad(u16 buttons)
  {
    GCPadStatus pad{};
    pad.button = buttons;
    pad.isConnected = true;
    return pad;
  }

  u16 Read() { return Gprb::ReadHostPad(m_system, 0, Gprb::HostPadSource::Adapter).button; }

  static void Spin(std::chrono::microseconds d)
  {
    const auto until = std::chrono::steady_clock::now() + d;
    while (std::chrono::steady_clock::now() < until)
    {
    }
  }

  Core::System& m_system = Core::System::GetInstance();
  std::string m_profile_path;
};
}  // namespace

TEST_F(HostPadReadTest, ReadsStandForTheirScheduledInstant)
{
  auto& ct = m_system.GetCoreTiming();
  Gprb::SetHostPadsScheduled(true);
  Gprb::TakeHostPadReadStats();

  // A held, then the schedule anchored: emulated time stands at an instant due now.
  Harness::Internal::PadSet(0, Pad(PAD_BUTTON_A));
  std::this_thread::sleep_for(2ms);
  ct.ResetThrottleToNow();
  ASSERT_TRUE(ct.ScheduledHostTime().has_value());
  EXPECT_EQ(Read(), PAD_BUTTON_A);

  // B pressed after the instant was due, and the read comes 10 ms late (a frame that ran long):
  // it gets what was held at the due time. (Waits that spin: a short sleep_for can take a
  // scheduler quantum on Windows, and a read more than a field late reads now.)
  Spin(4ms);
  Harness::Internal::PadSet(0, Pad(PAD_BUTTON_B));
  Spin(6ms);
  EXPECT_EQ(Read(), PAD_BUTTON_A);

  // A rollback's re-run: every read is the last one before it, whatever is held now.
  ct.SetRollbackResimulating(true);
  ASSERT_FALSE(ct.ScheduledHostTime().has_value());
  Harness::Internal::PadSet(0, Pad(PAD_BUTTON_X));
  EXPECT_EQ(Read(), PAD_BUTTON_A);
  EXPECT_EQ(Read(), PAD_BUTTON_A);

  // Presented again, on schedule (the throttle anchored now): read now.
  ct.SetRollbackResimulating(false);
  EXPECT_EQ(Read(), PAD_BUTTON_X);

  const Gprb::HostPadReadStats st = Gprb::TakeHostPadReadStats();
  EXPECT_EQ(st.on_time, 2u);
  EXPECT_EQ(st.late_history, 1u);
  EXPECT_EQ(st.late_live, 0u);
  EXPECT_EQ(st.latched, 2u);
  EXPECT_EQ(st.relatched, 0u);
  EXPECT_GE(st.late_max_ms, 9.0);
}

TEST_F(HostPadReadTest, ReadsFarBehindScheduleTakeTheControllerNow)
{
  auto& ct = m_system.GetCoreTiming();
  Gprb::SetHostPadsScheduled(true);
  Gprb::TakeHostPadReadStats();
  Harness::Internal::PadSet(0, Pad(PAD_BUTTON_A));
  ct.ResetThrottleToNow();
  EXPECT_EQ(Read(), PAD_BUTTON_A);

  // The reads come 40 ms (over a field) behind their due instant. The first ones are a frame
  // catching up after a hitch: the controller of then (A), from its past.
  std::this_thread::sleep_for(10ms);
  Harness::Internal::PadSet(0, Pad(PAD_BUTTON_B));
  std::this_thread::sleep_for(30ms);
  for (int i = 0; i < 24; ++i)
    EXPECT_EQ(Read(), PAD_BUTTON_A) << i;

  // Still that far behind 24 reads later: a PC that cannot keep full speed. Not the controller of
  // then (A) but the one now (B).
  EXPECT_EQ(Read(), PAD_BUTTON_B);

  // The re-run right after takes that read (it is fresh, whatever instant it stands for).
  ct.SetRollbackResimulating(true);
  Harness::Internal::PadSet(0, Pad(PAD_BUTTON_X));
  EXPECT_EQ(Read(), PAD_BUTTON_B);
  ct.SetRollbackResimulating(false);

  const Gprb::HostPadReadStats st = Gprb::TakeHostPadReadStats();
  EXPECT_EQ(st.on_time, 1u);
  EXPECT_EQ(st.catch_up, 24u);
  EXPECT_EQ(st.late_far, 1u);
  EXPECT_EQ(st.late_history, 0u);
  EXPECT_EQ(st.latched, 1u);
  EXPECT_EQ(st.relatched, 0u);
}

TEST_F(HostPadReadTest, AReRunAfterALongWaitReadsAnew)
{
  auto& ct = m_system.GetCoreTiming();
  Gprb::SetHostPadsScheduled(true);
  Gprb::TakeHostPadReadStats();
  Harness::Internal::PadSet(0, Pad(PAD_BUTTON_A));
  ct.ResetThrottleToNow();
  EXPECT_EQ(Read(), PAD_BUTTON_A);

  // Emulated time stood still for longer than the latch lasts (a wait for the peer).
  std::this_thread::sleep_for(120ms);
  Harness::Internal::PadSet(0, Pad(PAD_BUTTON_Y));
  ct.SetRollbackResimulating(true);
  EXPECT_EQ(Read(), PAD_BUTTON_Y);  // read anew, and that read stands for the rest of the re-run
  Harness::Internal::PadSet(0, Pad(PAD_BUTTON_B));
  EXPECT_EQ(Read(), PAD_BUTTON_Y);
  ct.SetRollbackResimulating(false);

  const Gprb::HostPadReadStats st = Gprb::TakeHostPadReadStats();
  EXPECT_EQ(st.relatched, 1u);
  EXPECT_EQ(st.latched, 1u);
}

TEST_F(HostPadReadTest, OutsideASessionEveryReadIsNow)
{
  auto& ct = m_system.GetCoreTiming();
  Gprb::SetHostPadsScheduled(false);
  Harness::Internal::PadSet(0, Pad(PAD_BUTTON_A));
  ct.ResetThrottleToNow();
  std::this_thread::sleep_for(5ms);
  Harness::Internal::PadSet(0, Pad(PAD_BUTTON_B));
  EXPECT_EQ(Read(), PAD_BUTTON_B);
  ct.SetRollbackResimulating(true);
  Harness::Internal::PadSet(0, Pad(PAD_BUTTON_X));
  EXPECT_EQ(Read(), PAD_BUTTON_X);
  ct.SetRollbackResimulating(false);

  // A new session starts without the last session's reads.
  Gprb::SetHostPadsScheduled(true);
  ct.SetRollbackResimulating(true);
  Harness::Internal::PadSet(0, Pad(PAD_BUTTON_Y));
  EXPECT_EQ(Read(), PAD_BUTTON_Y);
  ct.SetRollbackResimulating(false);
}

// Host decode (GitHub issue #1): a read made into the gfPadStatus the pad thread makes of it.
TEST(HostDecodePadSlot, ACentredControllerIsItsRawValuesLessTheCentre)
{
  GCPadStatus st{};
  st.button = PAD_BUTTON_A | PAD_TRIGGER_Z | PAD_BUTTON_START | PAD_USE_ORIGIN | PAD_GET_ORIGIN;
  st.stickX = 200;
  st.stickY = 30;
  st.substickX = 128;
  st.substickY = 255;
  st.triggerLeft = 90;
  st.triggerRight = 0;
  st.isConnected = true;
  std::array<u8, 0x40> pad{};
  Gprb::HostDecodePadSlot(st, {0x80, 0x80, 0x80, 0x80, 0, 0}, 0, pad.data());
  const u16 buttons = PAD_BUTTON_A | PAD_TRIGGER_Z | PAD_BUTTON_START;  // not the SI's origin bits
  EXPECT_EQ(pad[2], buttons >> 8);
  EXPECT_EQ(pad[3], buttons & 0xFF);
  EXPECT_EQ(pad[6], pad[2]);
  EXPECT_EQ(pad[7], pad[3]);
  EXPECT_EQ(static_cast<s8>(pad[0x30]), 72);
  EXPECT_EQ(static_cast<s8>(pad[0x31]), -98);
  EXPECT_EQ(static_cast<s8>(pad[0x32]), 0);
  EXPECT_EQ(static_cast<s8>(pad[0x33]), 127);
  EXPECT_EQ(pad[0x34], 90);
  EXPECT_EQ(pad[0x35], 0);
  EXPECT_EQ(pad[0x38], 0);
  for (const int i : {0, 1, 4, 5, 8, 0x10, 0x18, 0x2C, 0x36, 0x37, 0x39, 0x3C, 0x3F})
    EXPECT_EQ(pad[i], 0) << i;
}

TEST(HostDecodePadSlot, AnOffCentreOriginIsTakenOutAsTheSdkDoes)
{
  // A Wii U adapter's controller resting at stick 134,120, triggers 20/30 (PADRead's ClampS8 /
  // ClampU8): the rest reads 0, the far ends stay in range.
  const std::array<u8, 6> origin{134, 120, 128, 128, 20, 30};
  GCPadStatus st{};
  st.isConnected = true;
  std::array<u8, 0x40> pad{};
  st.stickX = 134;
  st.stickY = 120;
  st.substickX = 128;
  st.substickY = 128;
  st.triggerLeft = 20;
  st.triggerRight = 10;
  Gprb::HostDecodePadSlot(st, origin, 0, pad.data());
  EXPECT_EQ(static_cast<s8>(pad[0x30]), 0);
  EXPECT_EQ(static_cast<s8>(pad[0x31]), 0);
  EXPECT_EQ(pad[0x34], 0);
  EXPECT_EQ(pad[0x35], 0);  // below its origin: 0
  st.stickX = 0;    // -128 + 6: held at -122, then less the origin: -128
  st.stickY = 255;  // 127 - 8: held at 119, less the origin: 127
  st.triggerLeft = 255;
  Gprb::HostDecodePadSlot(st, origin, 0, pad.data());
  EXPECT_EQ(static_cast<s8>(pad[0x30]), -128);
  EXPECT_EQ(static_cast<s8>(pad[0x31]), 127);
  EXPECT_EQ(pad[0x34], 235);
}

TEST(HostDecodePadSlot, NoControllerIsTheErrorByte)
{
  GCPadStatus st{};
  st.isConnected = false;
  std::array<u8, 0x40> pad{};
  pad.fill(0x55);
  Gprb::HostDecodePadSlot(st, {0x80, 0x80, 0x80, 0x80, 0, 0}, 0, pad.data());
  EXPECT_EQ(pad[0x38], 0xFF);
}

// Bug report #143: P+ presses L (R) for a trigger at 45 or more, after the origin, when the
// controller's layout has it on another action than Shield; the decode must too.
TEST(HostDecodePadSlot, ALightTriggerPressesItsButtonOffShieldAsPPlusDoes)
{
  const std::array<u8, 6> origin{0x80, 0x80, 0x80, 0x80, 6, 0};
  GCPadStatus st{};
  st.isConnected = true;
  st.button = PAD_BUTTON_A;
  st.triggerLeft = 6 + 45;
  st.triggerRight = 44;
  std::array<u8, 0x40> pad{};
  // L on another action: L's press at 45; R at 44 stays off.
  Gprb::HostDecodePadSlot(st, origin, PAD_TRIGGER_L | PAD_TRIGGER_R, pad.data());
  EXPECT_EQ(pad[2], PAD_BUTTON_A >> 8);
  EXPECT_EQ(pad[3], PAD_TRIGGER_L);
  EXPECT_EQ(pad[6], pad[2]);
  EXPECT_EQ(pad[7], pad[3]);
  EXPECT_EQ(pad[0x34], 45);
  EXPECT_EQ(pad[0x35], 44);
  // At 44 after the origin, no press.
  st.triggerLeft = 6 + 44;
  Gprb::HostDecodePadSlot(st, origin, PAD_TRIGGER_L | PAD_TRIGGER_R, pad.data());
  EXPECT_EQ(pad[3], 0);
  // R at 45 on another action presses R.
  st.triggerRight = 45;
  Gprb::HostDecodePadSlot(st, origin, PAD_TRIGGER_R, pad.data());
  EXPECT_EQ(pad[3], PAD_TRIGGER_R);
  EXPECT_EQ(pad[7], PAD_TRIGGER_R);
  // Both on Shield (or no P+): the analog values only.
  st.triggerLeft = 255;
  Gprb::HostDecodePadSlot(st, origin, 0, pad.data());
  EXPECT_EQ(pad[3], 0);
  EXPECT_EQ(pad[0x34], 249);
  // A digital press stays a press either way.
  st.button = PAD_TRIGGER_L;
  Gprb::HostDecodePadSlot(st, origin, 0, pad.data());
  EXPECT_EQ(pad[3], PAD_TRIGGER_L);
}

// Bug report #283: a P2 on controller port 1 with R on Jump. The pad thread's pass had P1's
// layout's light presses (R on Shield: none); the pass gets the player's own.
TEST(FixLightPresses, APadPlayingAnotherPortTakesThatPortsLightPresses)
{
  const auto pass = [](u8 buttons, u8 l, u8 r) {
    std::array<u8, 0x40> pad{};
    pad[2] = PAD_BUTTON_A >> 8;
    pad[3] = buttons;
    pad[6] = pad[2];
    pad[7] = pad[3];
    pad[0x34] = l;
    pad[0x35] = r;
    return pad;
  };
  // R at 45 on the wanted layout's Jump: pressed, at +3 and +7.
  auto pad = pass(0, 0, 45);
  Gprb::FixLightPresses(pad.data(), 0, PAD_TRIGGER_R, std::nullopt);
  EXPECT_EQ(pad[3], PAD_TRIGGER_R);
  EXPECT_EQ(pad[7], PAD_TRIGGER_R);
  EXPECT_EQ(pad[2], PAD_BUTTON_A >> 8);
  // At 44: not.
  pad = pass(0, 0, 44);
  Gprb::FixLightPresses(pad.data(), 0, PAD_TRIGGER_R, std::nullopt);
  EXPECT_EQ(pad[3], 0);
  // The other way: P1's layout pressed L lightly, ours has it on Shield. The read did not press L
  // digitally: the press goes.
  pad = pass(PAD_TRIGGER_L, 120, 0);
  Gprb::FixLightPresses(pad.data(), PAD_TRIGGER_L, 0, u16{PAD_BUTTON_A});
  EXPECT_EQ(pad[3], 0);
  EXPECT_EQ(pad[7], 0);
  // A digital L stays.
  pad = pass(PAD_TRIGGER_L, 255, 0);
  Gprb::FixLightPresses(pad.data(), PAD_TRIGGER_L, 0, u16{PAD_TRIGGER_L});
  EXPECT_EQ(pad[3], PAD_TRIGGER_L);
  // Without the read, it stays too (it may have been one).
  pad = pass(PAD_TRIGGER_L, 120, 0);
  Gprb::FixLightPresses(pad.data(), PAD_TRIGGER_L, 0, std::nullopt);
  EXPECT_EQ(pad[3], PAD_TRIGGER_L);
  // The same layouts, or a pad with no controller: nothing changes.
  pad = pass(0, 120, 120);
  Gprb::FixLightPresses(pad.data(), PAD_TRIGGER_R, PAD_TRIGGER_R, std::nullopt);
  EXPECT_EQ(pad[3], 0);
  pad = pass(0, 120, 120);
  pad[0x38] = 0xFF;
  Gprb::FixLightPresses(pad.data(), 0, PAD_TRIGGER_L | PAD_TRIGGER_R, std::nullopt);
  EXPECT_EQ(pad[3], 0);
}

TEST_F(HostPadReadTest, TheNewestScheduledReadIsDecoded)
{
  auto& ct = m_system.GetCoreTiming();
  Gprb::SetHostPadsScheduled(true);
  Gprb::TakeHostPadReadStats();
  Gprb::HostPadOriginReported(0, 0x80, 0x80, 0x80, 0x80, 0, 0);
  std::array<u8, 0x40> pad{};
  std::chrono::steady_clock::time_point at{};
  // B held (stick right), then the schedule anchored: the read is on time.
  GCPadStatus st = Pad(PAD_BUTTON_B);
  st.stickX = 160;
  Harness::Internal::PadSet(0, st);
  std::this_thread::sleep_for(2ms);
  ct.ResetThrottleToNow();
  EXPECT_EQ(Read(), PAD_BUTTON_B);
  ASSERT_TRUE(Gprb::PadsHostDecoded(0, &pad, &at));
  EXPECT_EQ(pad[2], PAD_BUTTON_B >> 8);
  EXPECT_EQ(static_cast<s8>(pad[0x30]), 32);
  EXPECT_NE(at, std::chrono::steady_clock::time_point{});
  // A re-run's latched read is the same read: the same decode.
  ct.SetRollbackResimulating(true);
  Harness::Internal::PadSet(0, Pad(PAD_BUTTON_X));
  EXPECT_EQ(Read(), PAD_BUTTON_B);
  ct.SetRollbackResimulating(false);
  std::chrono::steady_clock::time_point at2{};
  ASSERT_TRUE(Gprb::PadsHostDecoded(0, &pad, &at2));
  EXPECT_EQ(at2, at);
  EXPECT_EQ(pad[2], PAD_BUTTON_B >> 8);
  // Outside a session nothing is decoded.
  Gprb::SetHostPadsScheduled(false);
  EXPECT_FALSE(Gprb::PadsHostDecoded(0, &pad, &at));
}

// A Wii U adapter's port whose controller dropped out reads as a connected controller with the
// SI's error bit and every axis 0. Decoded, that was both sticks fully down and left, and the loop
// top took it as the frame's local input (the game's own pass says "no controller" a field later).
TEST_F(HostPadReadTest, AnAdapterPortWithNoControllerIsNotDecoded)
{
  auto& ct = m_system.GetCoreTiming();
  Gprb::SetHostPadsScheduled(true);
  Gprb::TakeHostPadReadStats();
  Gprb::HostPadOriginReported(0, 0x80, 0x80, 0x80, 0x80, 0, 0);
  std::array<u8, 0x40> pad{};
  std::chrono::steady_clock::time_point at{};
  GCPadStatus st = Pad(PAD_BUTTON_A);
  st.stickX = st.stickY = st.substickX = st.substickY = 0x80;
  Harness::Internal::PadSet(0, st);
  std::this_thread::sleep_for(2ms);
  ct.ResetThrottleToNow();
  EXPECT_EQ(Read(), PAD_BUTTON_A);
  ASSERT_TRUE(Gprb::PadsHostDecoded(0, &pad, &at));
  EXPECT_EQ(static_cast<s8>(pad[0x30]), 0);
  // The controller drops out: GCAdapter's state of a port with none.
  GCPadStatus gone{};
  gone.button = PAD_ERR_STATUS;
  ASSERT_TRUE(gone.isConnected);
  Harness::Internal::PadSet(0, gone);
  std::this_thread::sleep_for(2ms);
  ct.ResetThrottleToNow();
  EXPECT_EQ(Read(), PAD_ERR_STATUS);  // the SI still gets it as the adapter gave it
  EXPECT_FALSE(Gprb::PadsHostDecoded(0, &pad, &at));
  EXPECT_FALSE(Gprb::HostDecodeReadAt(m_system, 0, &pad, &at));
  // Back in: decoded again.
  Harness::Internal::PadSet(0, st);
  std::this_thread::sleep_for(2ms);
  ct.ResetThrottleToNow();
  EXPECT_EQ(Read(), PAD_BUTTON_A);
  EXPECT_TRUE(Gprb::PadsHostDecoded(0, &pad, &at));
}

// GitHub issue #53: the read after a rollback (HostDecodeReadAt) stands for the due instant of the
// loop top's read. Coming in under a ms after it, it took the controller as it was then, so a press
// in that sliver went into the frame before its own.
TEST_F(HostPadReadTest, TheReadAfterARollbackJustPastItsDueTakesTheDueInstant)
{
  auto& ct = m_system.GetCoreTiming();
  Gprb::SetHostPadsScheduled(true);
  Gprb::TakeHostPadReadStats();
  Gprb::HostPadOriginReported(0, 0x80, 0x80, 0x80, 0x80, 0, 0);
  Harness::Internal::PadSet(0, Pad(PAD_BUTTON_A));
  std::this_thread::sleep_for(2ms);
  ct.ResetThrottleToNow();
  const auto due = std::chrono::steady_clock::now();
  EXPECT_EQ(Read(), PAD_BUTTON_A);
  // B pressed 200 us after the due instant; the read after the re-runs comes 600 us after it.
  Spin(std::chrono::duration_cast<std::chrono::microseconds>(due + 200us -
                                                             std::chrono::steady_clock::now()));
  Harness::Internal::PadSet(0, Pad(PAD_BUTTON_B));
  Spin(std::chrono::duration_cast<std::chrono::microseconds>(due + 600us -
                                                             std::chrono::steady_clock::now()));
  std::array<u8, 0x40> pad{};
  std::chrono::steady_clock::time_point at{};
  ASSERT_TRUE(Gprb::HostDecodeReadAt(m_system, 0, &pad, &at));
  EXPECT_EQ(pad[2], PAD_BUTTON_A >> 8);
  EXPECT_LE(at, due + 200us);
  // Taken in a re-run pass (Session's DeferredReadDueInRerun), the same.
  ct.SetRollbackResimulating(true);
  ASSERT_TRUE(Gprb::HostDecodeReadAt(m_system, 0, &pad, &at));
  EXPECT_EQ(pad[2], PAD_BUTTON_A >> 8);
  ct.SetRollbackResimulating(false);
  EXPECT_EQ(Gprb::TakeHostPadReadStats().deferred_read, 2u);
}

// Bug report #173: an SI poll between updateLowGC and the end of the pad thread's pass (the poll's
// interrupt, the Wii controllers, P+'s post-processing). The pass is made of the read updateLowGC
// took: it is checked against that read's decode and stands for that read's instant, not the
// newer one's (the check paired it with the newer read, counted the stick's movement as a
// mismatch and turned the decode off for the session after 10).
TEST_F(HostPadReadTest, APassIsCheckedAgainstTheReadItsUpdateLowGCTook)
{
  auto& memory = m_system.GetMemory();
  auto& ct = m_system.GetCoreTiming();
  Gprb::SetHostPadsScheduled(true);
  Gprb::TakeHostPadReadStats();
  Gprb::HostPadOriginReported(0, 0x80, 0x80, 0x80, 0x80, 0, 0);
  const auto read_at = [&](const GCPadStatus& st) {
    Harness::Internal::PadSet(0, st);
    std::this_thread::sleep_for(2ms);
    ct.ResetThrottleToNow();
    Read();
    std::array<u8, Gprb::Addr::PAD_STRIDE> pad{};
    std::chrono::steady_clock::time_point at{};
    EXPECT_TRUE(Gprb::PadsHostDecoded(0, &pad, &at));
    return at;
  };
  // The pass: the game's pad (its slot) is what updateLowGC made of `st`.
  const auto pass = [&](const GCPadStatus& st) {
    std::array<u8, Gprb::Addr::PAD_STRIDE> slot{};
    Gprb::HostDecodePadSlot(st, {0x80, 0x80, 0x80, 0x80, 0, 0}, 0, slot.data());
    memory.CopyToEmu(Gprb::Addr::PAD_STATUS, slot.data(), slot.size());
    Gprb::PadsOnPadThreadUpdated(m_system);
  };
  GCPadStatus st = Pad(PAD_BUTTON_B);
  st.stickX = 160;
  GCPadStatus moved = st;
  moved.stickX = 200;

  // A poll after updateLowGC: the pass is the older read's.
  const auto first = read_at(st);
  Gprb::PadsOnPadRead();
  const auto second = read_at(moved);
  ASSERT_NE(first, second);
  pass(st);
  Gprb::HostPadReadStats stats = Gprb::TakeHostPadReadStats();
  EXPECT_EQ(stats.decode_checked, 1u);
  EXPECT_EQ(stats.decode_mismatched, 0u);
  EXPECT_EQ(stats.pass_older, 1u);
  std::chrono::steady_clock::time_point sampled{};
  Gprb::PadsSampledBefore(0, std::chrono::steady_clock::time_point::max(), &sampled);
  EXPECT_EQ(sampled, first);
  // The decode is still in use: the next read's.
  std::array<u8, Gprb::Addr::PAD_STRIDE> pad{};
  std::chrono::steady_clock::time_point at{};
  ASSERT_TRUE(Gprb::PadsHostDecoded(0, &pad, &at));
  EXPECT_EQ(at, second);

  // No poll in between: the newest read's.
  const auto third = read_at(st);
  Gprb::PadsOnPadRead();
  pass(st);
  stats = Gprb::TakeHostPadReadStats();
  EXPECT_EQ(stats.decode_checked, 1u);
  EXPECT_EQ(stats.decode_mismatched, 0u);
  EXPECT_EQ(stats.pass_older, 0u);
  Gprb::PadsSampledBefore(0, std::chrono::steady_clock::time_point::max(), &sampled);
  EXPECT_EQ(sampled, third);

  // A pass that is not the decode of its read still differs.
  read_at(st);
  Gprb::PadsOnPadRead();
  pass(moved);
  stats = Gprb::TakeHostPadReadStats();
  EXPECT_EQ(stats.decode_mismatched, 1u);
}

// Bug report #986: the poll can also come inside updateLowGC, after PADRead took the port's read
// from the SI (the other ports, updateLowGC's own work). The pad alarm and the polls run at the
// same rate, so once they meet there they do for many frames: the player's stick moved for 10 of
// them and the decode was off, two frames more input delay for the rest of the match.
TEST_F(HostPadReadTest, APollInsideUpdateLowGCIsNotThePass)
{
  auto& memory = m_system.GetMemory();
  auto& ct = m_system.GetCoreTiming();
  Gprb::SetHostPadsScheduled(true);
  Gprb::TakeHostPadReadStats();
  Gprb::HostPadOriginReported(0, 0x80, 0x80, 0x80, 0x80, 0, 0);
  const auto poll = [&](u8 stick_x) {
    GCPadStatus st = Pad(PAD_BUTTON_B);
    st.stickX = stick_x;
    Harness::Internal::PadSet(0, st);
    std::this_thread::sleep_for(2ms);
    ct.ResetThrottleToNow();
    Read();
    return st;
  };
  const auto pass = [&](const GCPadStatus& st) {
    std::array<u8, Gprb::Addr::PAD_STRIDE> slot{};
    Gprb::HostDecodePadSlot(st, {0x80, 0x80, 0x80, 0x80, 0, 0}, 0, slot.data());
    memory.CopyToEmu(Gprb::Addr::PAD_STATUS, slot.data(), slot.size());
    Gprb::PadsOnPadThreadUpdated(m_system);
  };
  // More frames than turn the decode off (10), the stick moving at every poll.
  for (int i = 0; i < 20; ++i)
  {
    const GCPadStatus taken = poll(static_cast<u8>(130 + 4 * i));
    Gprb::HostPadTaken(0);                    // PADRead: the port's input register
    poll(static_cast<u8>(132 + 4 * i));       // the poll, still in updateLowGC
    Gprb::PadsOnPadRead();                    // updateLowGC returns
    pass(taken);
  }
  const Gprb::HostPadReadStats stats = Gprb::TakeHostPadReadStats();
  EXPECT_EQ(stats.decode_checked, 20u);
  EXPECT_EQ(stats.decode_mismatched, 0u);
  EXPECT_EQ(stats.pass_older, 20u);
  std::array<u8, Gprb::Addr::PAD_STRIDE> pad{};
  std::chrono::steady_clock::time_point at{};
  EXPECT_TRUE(Gprb::PadsHostDecoded(0, &pad, &at));
}

// Bug report #182: in a match whose pause is off (Ranked, Teams) P+'s "Hold Start to Pause v3"
// (a hook at 0x801E6D24 on the pad read's store of the buttons) takes a held START out of the
// read until the channel's hold timer reaches 50, and the plugin sets the timers back to 0 every
// Ranked frame. The decode kept START, so a START held in Ranked made every pass differ and
// turned the decode off for the rest of the game after 10.
TEST_F(HostPadReadTest, AHeldStartIsTakenOutWhilePPlusHoldsIt)
{
  auto& memory = m_system.GetMemory();
  auto& ct = m_system.GetCoreTiming();
  Gprb::SetHostPadsScheduled(true);
  Gprb::TakeHostPadReadStats();
  Gprb::HostPadOriginReported(0, 0x80, 0x80, 0x80, 0x80, 0, 0);
  constexpr u32 HOOK = 0x801E6D24, HOLD = 0x80584080, PAUSE_OFF = 0x80584084;
  // The pause status chain: *(*(*(r13 - 0x4350) + 0x18) + 0x3C), r13 = 0x805A4420.
  constexpr u32 PAUSE_PTR = 0x805A4420 - 0x4350, PAUSE_A = 0x80F00000, PAUSE_B = 0x80F00100;
  memory.Write_U32(0x48000000 | 0x100, HOOK);  // b (P+'s hook)
  memory.Write_U32(2, PAUSE_OFF);
  memory.Write_U32(PAUSE_A, PAUSE_PTR);
  memory.Write_U32(PAUSE_B, PAUSE_A + 0x18);
  memory.Write_U32(0, PAUSE_B + 0x3C);
  const auto decoded_buttons = [&](u16 buttons) {
    Harness::Internal::PadSet(0, Pad(buttons));
    std::this_thread::sleep_for(2ms);
    ct.ResetThrottleToNow();
    Read();
    std::array<u8, Gprb::Addr::PAD_STRIDE> pad{};
    std::chrono::steady_clock::time_point at{};
    EXPECT_TRUE(Gprb::PadsHostDecoded(0, &pad, &at));
    EXPECT_EQ(pad[6], pad[2]);
    return static_cast<u16>((pad[2] << 8) | pad[3]);
  };
  const u16 held = PAD_BUTTON_START | PAD_BUTTON_A;

  // The timer under 50: START out, the other buttons kept.
  memory.Write_U32(3, HOLD);
  EXPECT_EQ(decoded_buttons(held), PAD_BUTTON_A);
  // The pass P+ made of it (START out) is its decode.
  Gprb::PadsOnPadRead();
  {
    std::array<u8, Gprb::Addr::PAD_STRIDE> slot{};
    Gprb::HostDecodePadSlot(Pad(PAD_BUTTON_A), {0x80, 0x80, 0x80, 0x80, 0, 0}, 0, slot.data());
    memory.CopyToEmu(Gprb::Addr::PAD_STATUS, slot.data(), slot.size());
    Gprb::PadsOnPadThreadUpdated(m_system);
  }
  Gprb::HostPadReadStats stats = Gprb::TakeHostPadReadStats();
  EXPECT_EQ(stats.decode_checked, 1u);
  EXPECT_EQ(stats.decode_mismatched, 0u);
  // Held 50 frames: it comes through (P+ pauses).
  memory.Write_U32(50, HOLD);
  EXPECT_EQ(decoded_buttons(held), held);
  // Another channel's timer is its own.
  memory.Write_U32(0, HOLD + 8);
  EXPECT_EQ(decoded_buttons(held), held);
  memory.Write_U32(0, HOLD);
  EXPECT_EQ(decoded_buttons(held), PAD_BUTTON_A);
  // Paused: START comes through (to unpause).
  memory.Write_U32(1, PAUSE_B + 0x3C);
  EXPECT_EQ(decoded_buttons(held), held);
  memory.Write_U32(0, PAUSE_B + 0x3C);
  // Pause on (the word not 2, as in Unranked, whose plugin clears it): START comes through.
  memory.Write_U32(0, PAUSE_OFF);
  EXPECT_EQ(decoded_buttons(held), held);
  memory.Write_U32(2, PAUSE_OFF);
  // No P+ (Brawl's own store there): START comes through.
  memory.Write_U32(0x901E0000, HOOK);  // stw r0,0(r30)
  EXPECT_EQ(decoded_buttons(held), held);
}

// Bug report #283: a P2 on controller port 1 (pad 0) with R on Jump, P1 with R on Shield. P+'s
// light presses went by pad 0's layout, P1's: a light R press never jumped. The decode and the
// pass of pad 0 take port 2's layout (pad 1's) once the session says pad 0 plays port 2.
TEST_F(HostPadReadTest, ALocalPadPlayingAnotherPortGetsThatPortsLightPresses)
{
  auto& memory = m_system.GetMemory();
  auto& ct = m_system.GetCoreTiming();
  Gprb::SetHostPadsScheduled(true);
  Gprb::TakeHostPadReadStats();
  Gprb::HostPadOriginReported(0, 0x80, 0x80, 0x80, 0x80, 0, 0);
  memory.Write_U32(0x48000000 | 0x100, 0x80029700);  // b (P+'s hooks)
  memory.Write_U32(0x48000000 | 0x100, 0x80029708);
  // g_PadConfig: pad 0 (P1) L and R on Shield; pad 1 (P2) L on Shield, R on Jump (0).
  const u8 p1[2] = {Gprb::Addr::PAD_ACTION_SHIELD, Gprb::Addr::PAD_ACTION_SHIELD};
  const u8 p2[2] = {Gprb::Addr::PAD_ACTION_SHIELD, 0};
  memory.CopyToEmu(Gprb::Addr::PAD_CONFIG, p1, 2);
  memory.CopyToEmu(Gprb::Addr::PAD_CONFIG + 0xC, p2, 2);
  GCPadStatus light = Pad(0);
  light.triggerRight = 100;
  // The pad thread's pass of pad 0, made with pad 0's layout (no light presses).
  const auto pass_and_decode = [&](const GCPadStatus& st) {
    Harness::Internal::PadSet(0, st);
    std::this_thread::sleep_for(2ms);
    ct.ResetThrottleToNow();
    Read();
    std::array<u8, Gprb::Addr::PAD_STRIDE> decoded{};
    std::chrono::steady_clock::time_point at{};
    EXPECT_TRUE(Gprb::PadsHostDecoded(0, &decoded, &at));
    Gprb::PadsOnPadRead();
    std::array<u8, Gprb::Addr::PAD_STRIDE> slot{};
    Gprb::HostDecodePadSlot(st, {0x80, 0x80, 0x80, 0x80, 0, 0}, 0, slot.data());
    memory.CopyToEmu(Gprb::Addr::PAD_STATUS, slot.data(), slot.size());
    Gprb::PadsOnPadThreadUpdated(m_system);
    return std::pair{decoded[3], Gprb::PadsLatestRaw()[3]};
  };

  // Its own port (offline, or P1): no light press on Shield.
  EXPECT_EQ(pass_and_decode(light), std::pair(u8{0}, u8{0}));
  // Playing port 2: R pressed in the decode and the pass, which still match.
  Gprb::SetHostPadPlaysPort(0, 1);
  Gprb::TakeHostPadReadStats();
  EXPECT_EQ(pass_and_decode(light), std::pair(u8{PAD_TRIGGER_R}, u8{PAD_TRIGGER_R}));
  Gprb::HostPadReadStats stats = Gprb::TakeHostPadReadStats();
  EXPECT_EQ(stats.decode_checked, 1u);
  EXPECT_EQ(stats.decode_mismatched, 0u);
  // The other way round (P1 R on Jump, P2 on Shield): pad 0's light R press goes, a digital one
  // stays.
  memory.CopyToEmu(Gprb::Addr::PAD_CONFIG, p2, 2);
  memory.CopyToEmu(Gprb::Addr::PAD_CONFIG + 0xC, p1, 2);
  {
    Harness::Internal::PadSet(0, light);
    std::this_thread::sleep_for(2ms);
    ct.ResetThrottleToNow();
    Read();
    Gprb::PadsOnPadRead();
    std::array<u8, Gprb::Addr::PAD_STRIDE> slot{};
    Gprb::HostDecodePadSlot(light, {0x80, 0x80, 0x80, 0x80, 0, 0}, PAD_TRIGGER_R, slot.data());
    memory.CopyToEmu(Gprb::Addr::PAD_STATUS, slot.data(), slot.size());
    Gprb::PadsOnPadThreadUpdated(m_system);
    EXPECT_EQ(Gprb::PadsLatestRaw()[3], 0);
  }
  GCPadStatus hard = Pad(PAD_TRIGGER_R);
  hard.triggerRight = 255;
  {
    Harness::Internal::PadSet(0, hard);
    std::this_thread::sleep_for(2ms);
    ct.ResetThrottleToNow();
    Read();
    Gprb::PadsOnPadRead();
    std::array<u8, Gprb::Addr::PAD_STRIDE> slot{};
    Gprb::HostDecodePadSlot(hard, {0x80, 0x80, 0x80, 0x80, 0, 0}, PAD_TRIGGER_R, slot.data());
    memory.CopyToEmu(Gprb::Addr::PAD_STATUS, slot.data(), slot.size());
    Gprb::PadsOnPadThreadUpdated(m_system);
    EXPECT_EQ(Gprb::PadsLatestRaw()[3], PAD_TRIGGER_R);
  }
  stats = Gprb::TakeHostPadReadStats();
  EXPECT_EQ(stats.decode_mismatched, 0u);
  Gprb::ClearHostPadPlaysPort();
}

// pad_tape (harness/tools/input_fidelity.py): a port's state as a function of host time, with the
// device model's past.
TEST_F(HostPadReadTest, TapeIsTheStateAtEachInstantAsTheDeviceShowsIt)
{
  using Harness::Internal::PadTapeModel;
  using Harness::Internal::PadTapeRow;
  using Harness::Internal::PadTapeSpec;
  Harness::Internal::PadSet(0, Pad(PAD_BUTTON_Y));
  const auto t0 = std::chrono::steady_clock::now() + 100ms;
  const auto tape = [&](PadTapeModel model) {
    PadTapeSpec spec;
    spec.model = model;
    spec.rows = {{t0, Pad(PAD_BUTTON_A)}, {t0 + 3ms, Pad(PAD_BUTTON_B)}, {t0 + 20ms, Pad(0)}};
    return spec;
  };
  const auto at = [](Clock::time_point t) {
    const auto pad = Harness::PadOverrideAt(0, t);
    return pad ? std::optional<u16>(pad->button) : std::nullopt;
  };

  // Ideal: the row in force at any instant; before the first, what the port presented.
  Harness::Internal::PadTape(0, tape(PadTapeModel::Ideal));
  EXPECT_EQ(at(t0 - 1ms), std::optional<u16>(PAD_BUTTON_Y));
  EXPECT_EQ(at(t0), std::optional<u16>(PAD_BUTTON_A));
  EXPECT_EQ(at(t0 + 2999us), std::optional<u16>(PAD_BUTTON_A));
  EXPECT_EQ(at(t0 + 3ms), std::optional<u16>(PAD_BUTTON_B));
  EXPECT_EQ(at(t0 + 1s), std::optional<u16>(0));
  GCPadStatus now{};
  Harness::ApplyPadOverride(0, &now);
  EXPECT_EQ(now.button, PAD_BUTTON_Y);  // the first row is 100 ms away

  // Mapped: no past at all (ReadHostPad then reads it now).
  Harness::Internal::PadTape(0, tape(PadTapeModel::Mapped));
  EXPECT_EQ(at(t0 + 4ms), std::nullopt);

  // Adapter at 125 Hz, reports read at t0 - 2 ms + k * 8 ms and in Dolphin 1 ms later: the last
  // report by then.
  PadTapeSpec adapter = tape(PadTapeModel::Adapter);
  adapter.period = 8ms;
  adapter.phase = t0 - 2ms;
  adapter.latency = 1ms;
  Harness::Internal::PadTape(0, adapter);
  EXPECT_EQ(at(t0 + 5ms), std::optional<u16>(PAD_BUTTON_Y));     // the report read at t0 - 2 ms
  EXPECT_EQ(at(t0 + 6999us), std::optional<u16>(PAD_BUTTON_Y));  // still that one
  EXPECT_EQ(at(t0 + 7ms), std::optional<u16>(PAD_BUTTON_B));     // read at t0 + 6 ms (A not seen)
  EXPECT_EQ(at(t0 + 22ms), std::optional<u16>(PAD_BUTTON_B));    // read at t0 + 14 ms
  EXPECT_EQ(at(t0 + 23ms), std::optional<u16>(0));               // read at t0 + 22 ms
  // It keeps its last `history` reports: before the oldest there is no past (read it now).
  adapter.history = 2;
  Harness::Internal::PadTape(0, adapter);
  EXPECT_EQ(at(std::chrono::steady_clock::now() - 50ms), std::nullopt);
  EXPECT_EQ(at(t0 + 23ms), std::optional<u16>(0));

  // More rows at the end; none before its last row.
  EXPECT_FALSE(Harness::Internal::PadTapeAppend(0, {{t0 + 30ms, Pad(PAD_BUTTON_X)}}).has_value());
  EXPECT_EQ(at(t0 + 40ms), std::optional<u16>(PAD_BUTTON_X));
  EXPECT_TRUE(Harness::Internal::PadTapeAppend(0, {{t0 + 25ms, Pad(PAD_TRIGGER_Z)}}).has_value());

  // pad_set ends the tape.
  Harness::Internal::PadSet(0, Pad(PAD_TRIGGER_Z));
  EXPECT_EQ(at(t0 + 40ms), std::optional<u16>(PAD_TRIGGER_Z));
}

// The offline input delay ([Online] OfflineInputDelay): each read gets the controller as it was
// that long before, in emulated time.
TEST(InputDelayLine, EachReadGetsTheNewestReadMadeTheDelayBeforeIt)
{
  Gprb::InputDelayLine<int, 8> line;
  constexpr u64 STALE = 1000;
  // 2 frames of 10 ticks, a read every 5 ticks: until a read 20 ticks old exists, the oldest.
  EXPECT_EQ(line.Take(100, 20, STALE, 1), 1);
  EXPECT_EQ(line.Take(105, 20, STALE, 2), 1);
  EXPECT_EQ(line.Take(110, 20, STALE, 3), 1);
  EXPECT_EQ(line.Take(115, 20, STALE, 4), 1);
  EXPECT_EQ(line.Take(120, 20, STALE, 5), 1);  // 100 is exactly 20 before
  EXPECT_EQ(line.Take(125, 20, STALE, 6), 2);
  EXPECT_EQ(line.Take(131, 20, STALE, 7), 3);  // 111 and before: 110's
  EXPECT_EQ(line.Take(140, 20, STALE, 8), 5);
  EXPECT_LE(line.Count(), 8u);
}

// Reads a field apart, each a little late by a varying amount (the SI poll's event firing after
// its half-line): a delay of one field gives every read exactly once, one frame on, none skipped
// or given twice (bug report #638: "at or before" gave the read two frames back whenever the gap
// was a little under a field, then skipped one).
TEST(InputDelayLine, LateReadsAFieldApartAreEachGivenOnceAFrameOn)
{
  Gprb::InputDelayLine<int, 64> line;
  constexpr u64 FIELD = 1000;
  constexpr u64 LATE[] = {0, 37, 3, 90, 0, 51, 120, 2, 64, 0, 9, 110};
  for (int i = 0; i < 48; ++i)
  {
    const u64 now = 100000 + i * FIELD + LATE[i % std::size(LATE)];
    EXPECT_EQ(line.Take(now, FIELD, 100000, i), std::max(i - 1, 0)) << "read " << i;
  }
  // Two polls a field (one at a quarter field in, one at three quarters): two fields back, the same
  // poll.
  Gprb::InputDelayLine<int, 64> two;
  for (int i = 0; i < 48; ++i)
  {
    const u64 now = 100000 + (i / 2) * FIELD + (i % 2 ? 750 : 250) + LATE[i % std::size(LATE)];
    EXPECT_EQ(two.Take(now, 2 * FIELD, 100000, i), std::max(i - 4, 0)) << "read " << i;
  }
}

TEST(InputDelayLine, NoDelayHandsEachReadBackAndForgets)
{
  Gprb::InputDelayLine<int, 8> line;
  EXPECT_EQ(line.Take(100, 20, 1000, 1), 1);
  EXPECT_EQ(line.Take(110, 20, 1000, 2), 1);
  EXPECT_EQ(line.Take(120, 0, 1000, 3), 3);
  EXPECT_EQ(line.Count(), 0u);
  // On again: held still for the delay's length once, from the first read.
  EXPECT_EQ(line.Take(130, 20, 1000, 4), 4);
  EXPECT_EQ(line.Take(140, 20, 1000, 5), 4);
  EXPECT_EQ(line.Take(150, 20, 1000, 6), 4);
  EXPECT_EQ(line.Take(160, 20, 1000, 7), 5);
}

TEST(InputDelayLine, TimeGoingBackOrAGapStartsOver)
{
  Gprb::InputDelayLine<int, 8> line;
  EXPECT_EQ(line.Take(100, 20, 50, 1), 1);
  EXPECT_EQ(line.Take(130, 20, 50, 2), 1);
  // A state loaded: emulated time went back. Nothing from after it.
  EXPECT_EQ(line.Take(90, 20, 50, 3), 3);
  EXPECT_EQ(line.Take(100, 20, 50, 4), 3);
  // The game stopped reading for longer than `stale`: nothing from before.
  EXPECT_EQ(line.Take(200, 20, 50, 5), 5);
  EXPECT_EQ(line.Count(), 1u);
}

TEST(InputDelayLine, AFullRingKeepsTheNewestReads)
{
  // More reads within the delay than the ring holds: the oldest kept stands in (less delay).
  Gprb::InputDelayLine<int, 4> line;
  for (int i = 0; i < 10; ++i)
    line.Take(100 + i, 50, 1000, i);
  EXPECT_EQ(line.Count(), 4u);
  EXPECT_EQ(line.Take(110, 50, 1000, 10), 7);
}

TEST_F(HostPadReadTest, TheOfflineDelayIsOffWhileANetworkSessionRuns)
{
  EXPECT_EQ(Gprb::OfflineInputDelayFrames(), 0);
  Config::SetCurrent(Config::ONLINE_OFFLINE_INPUT_DELAY, 2);
  EXPECT_EQ(Gprb::OfflineInputDelayFrames(), 2);
  Config::SetCurrent(Config::ONLINE_OFFLINE_INPUT_DELAY, 99);
  EXPECT_EQ(Gprb::OfflineInputDelayFrames(), 9);
  Gprb::SetHostPadsScheduled(true);
  EXPECT_EQ(Gprb::OfflineInputDelayFrames(), 0);
  Gprb::SetHostPadsScheduled(false);
  EXPECT_EQ(Gprb::OfflineInputDelayFrames(), 9);
  Config::SetCurrent(Config::ONLINE_OFFLINE_INPUT_DELAY, 0);
  EXPECT_EQ(Gprb::OfflineInputDelayFrames(), 0);
}
