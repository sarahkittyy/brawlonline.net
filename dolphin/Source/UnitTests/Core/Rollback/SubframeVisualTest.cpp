// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include <gtest/gtest.h>

#include <array>
#include <chrono>
#include <cstdlib>
#include <cstring>
#include <deque>
#include <vector>

#include <gekkonet.h>

#include "BrawlOnline/Rollback/GameplaySession.h"
#include "Core/Rollback/PresentStats.h"

namespace
{
struct LoopbackNet
{
  struct Peer
  {
    std::deque<std::vector<u8>> inbox;
    std::vector<GekkoNetResult*> result_ptrs;
  };
  Peer peers[2];
  bool deliver = true;

  static LoopbackNet* s_active;

  static void Send(GekkoNetAddress* addr, const char* data, int len)
  {
    const int dst = *static_cast<const int*>(addr->data);
    if (!s_active->deliver)
      return;
    s_active->peers[dst].inbox.emplace_back(data, data + len);
  }

  static GekkoNetResult** Recv(int id, int* len)
  {
    auto& p = s_active->peers[id];
    p.result_ptrs.clear();
    while (!p.inbox.empty())
    {
      auto pkt = std::move(p.inbox.front());
      p.inbox.pop_front();
      auto* r = static_cast<GekkoNetResult*>(std::malloc(sizeof(GekkoNetResult)));
      r->data_len = static_cast<unsigned int>(pkt.size());
      r->data = std::malloc(pkt.size());
      std::memcpy(r->data, pkt.data(), pkt.size());
      auto* src = static_cast<int*>(std::malloc(sizeof(int)));
      *src = 1 - id;
      r->addr = GekkoNetAddress{src, sizeof(int)};
      p.result_ptrs.push_back(r);
    }
    *len = static_cast<int>(p.result_ptrs.size());
    return p.result_ptrs.empty() ? nullptr : p.result_ptrs.data();
  }

  static GekkoNetResult** Recv0(int* len) { return Recv(0, len); }
  static GekkoNetResult** Recv1(int* len) { return Recv(1, len); }
  static void Free(void* p) { std::free(p); }
};

LoopbackNet* LoopbackNet::s_active = nullptr;

TEST(SubframeVisual, DisplayAndVsyncPolicy)
{
  using Rollback::PresentStats::SubframeCorrectionAllowedFor;

  // Known refresh rates: < 115 Hz (60/75/100 Hz) gated off to prevent FIFO stalls and tearing.
  EXPECT_FALSE(SubframeCorrectionAllowedFor(60.0, true, -1, false));
  EXPECT_FALSE(SubframeCorrectionAllowedFor(60.0, false, -1, false));
  EXPECT_FALSE(SubframeCorrectionAllowedFor(75.0, true, -1, false));
  EXPECT_FALSE(SubframeCorrectionAllowedFor(100.0, true, -1, false));

  // High-refresh panels (120-360 Hz): safe for both VSync on and off / VRR.
  EXPECT_TRUE(SubframeCorrectionAllowedFor(120.0, true, -1, false));
  EXPECT_TRUE(SubframeCorrectionAllowedFor(144.0, true, -1, false));
  EXPECT_TRUE(SubframeCorrectionAllowedFor(240.0, false, -1, false));
  EXPECT_TRUE(SubframeCorrectionAllowedFor(360.0, true, -1, false));

  // Unknown refresh rate (e.g. nogui): allow only when VSync is off (non-blocking swapchain).
  EXPECT_FALSE(SubframeCorrectionAllowedFor(0.0, true, -1, false));
  EXPECT_TRUE(SubframeCorrectionAllowedFor(0.0, false, -1, false));

  // Env killswitch and runtime backpressure always win.
  EXPECT_FALSE(SubframeCorrectionAllowedFor(240.0, false, 0, false));
  EXPECT_FALSE(SubframeCorrectionAllowedFor(240.0, false, -1, true));
  EXPECT_FALSE(SubframeCorrectionAllowedFor(240.0, false, 1, true));
  EXPECT_TRUE(SubframeCorrectionAllowedFor(60.0, true, 1, false));
}

TEST(SubframeVisual, BrakePausesOnlyForRepeatedLateCorrections)
{
  using Rollback::PresentStats::SubframeBrake;
  using namespace std::chrono_literals;
  const SubframeBrake::TimePoint t0{1h};
  SubframeBrake brake;

  // One long stall, however many corrections it holds up, and late ones now and then: no pause.
  for (int i = 0; i < 12; ++i)
    EXPECT_FALSE(brake.OnLate(t0 + i * 16ms).has_value());
  for (int i = 1; i < 100; ++i)
    EXPECT_FALSE(brake.OnLate(t0 + i * 1500ms).has_value()) << i;
  EXPECT_FALSE(brake.Paused(t0 + 150s));

  // Three stalls within two seconds: a pause, which nothing during it makes longer.
  brake.Reset();
  EXPECT_FALSE(brake.OnLate(t0).has_value());
  EXPECT_FALSE(brake.OnLate(t0 + 300ms).has_value());
  EXPECT_EQ(brake.OnLate(t0 + 600ms), 5s);
  EXPECT_TRUE(brake.Paused(t0 + 601ms));
  EXPECT_FALSE(brake.OnLate(t0 + 3s).has_value());
  EXPECT_FALSE(brake.Paused(t0 + 600ms + 5s));

  // A PC that stays too slow: each pause is twice the last, up to a minute, and never for good.
  auto now = t0 + 600ms + 5s;
  for (const auto pause : {10s, 20s, 40s, 60s, 60s})
  {
    EXPECT_FALSE(brake.OnLate(now).has_value());
    EXPECT_FALSE(brake.OnLate(now + 300ms).has_value());
    EXPECT_EQ(brake.OnLate(now + 600ms), pause);
    now += 600ms + pause;
    EXPECT_FALSE(brake.Paused(now));
  }
  // A minute without one, and it starts over; a new match does too.
  now += 61s;
  brake.OnLate(now);
  brake.OnLate(now + 300ms);
  EXPECT_EQ(brake.OnLate(now + 600ms), 5s);
  brake.Reset();
  EXPECT_FALSE(brake.Paused(now + 601ms));
}

TEST(SubframeVisual, WorthwhileSlackBudget)
{
  using Gprb::Session::SubframeCorrectionWorthwhile;

  EXPECT_FALSE(SubframeCorrectionWorthwhile(0, 14.0, 1.5));
  EXPECT_FALSE(SubframeCorrectionWorthwhile(-1, 14.0, 1.5));
  // 1-frame rollback at 1.5 ms/frame + 1.0 flush + 3.0 min early = 5.5 ms required.
  EXPECT_TRUE(SubframeCorrectionWorthwhile(1, 6.0, 1.5));
  EXPECT_FALSE(SubframeCorrectionWorthwhile(1, 5.0, 1.5));
  // Deep rollback on a slow CPU should not wake early if it would crowd F+1.
  EXPECT_FALSE(SubframeCorrectionWorthwhile(4, 12.0, 3.0));
  // 2-frame rollback at 1.5 ms/frame + 1.0 flush + 0.5 depth + 3.0 early = 7.5 ms required.
  EXPECT_TRUE(SubframeCorrectionWorthwhile(2, 8.0, 1.5));
  EXPECT_FALSE(SubframeCorrectionWorthwhile(2, 7.0, 1.5));
}

TEST(SubframeVisual, GekkoUpdateRollbackOnlyDoesNotAdvanceFrame)
{
  LoopbackNet net;
  LoopbackNet::s_active = &net;

  GekkoSession* s0 = nullptr;
  GekkoSession* s1 = nullptr;
  ASSERT_TRUE(gekko_create(&s0, GekkoSessionType::GekkoGameSession));
  ASSERT_TRUE(gekko_create(&s1, GekkoSessionType::GekkoGameSession));

  GekkoConfig cfg{};
  cfg.num_players = 2;
  cfg.input_size = 4;
  cfg.input_prediction_window = 8;
  cfg.max_spectators = 0;
  cfg.limited_saving = false;
  cfg.desync_detection = false;
  gekko_start(s0, &cfg);
  gekko_start(s1, &cfg);

  int id0 = 0, id1 = 1;
  GekkoNetAddress a0{&id0, sizeof(int)};
  GekkoNetAddress a1{&id1, sizeof(int)};
  GekkoNetAdapter ad0{LoopbackNet::Send, LoopbackNet::Recv0, LoopbackNet::Free};
  GekkoNetAdapter ad1{LoopbackNet::Send, LoopbackNet::Recv1, LoopbackNet::Free};
  gekko_net_adapter_set(s0, &ad0);
  gekko_net_adapter_set(s1, &ad1);

  const int p0_local = gekko_add_actor(s0, GekkoLocalPlayer, nullptr);
  gekko_add_actor(s0, GekkoRemotePlayer, &a1);
  gekko_add_actor(s1, GekkoRemotePlayer, &a0);
  const int p1_local = gekko_add_actor(s1, GekkoLocalPlayer, nullptr);
  gekko_set_local_delay(s0, p0_local, 0);
  gekko_set_local_delay(s1, p1_local, 0);

  // Handshake: run UpdateSession until both actors sync and start.
  for (int i = 0; i < 20; ++i)
  {
    int c0 = 0, c1 = 0;
    gekko_update_session(s0, &c0);
    gekko_update_session(s1, &c1);
  }

  // Advance both peers 3 frames with identical inputs so both have saved state.
  u32 in0 = 1, in1 = 2;
  for (int f = 0; f < 3; ++f)
  {
    int c0 = 0, c1 = 0;
    gekko_add_local_input(s0, p0_local, &in0);
    gekko_add_local_input(s1, p1_local, &in1);
    gekko_update_session(s0, &c0);
    gekko_update_session(s1, &c1);
  }
  const int frame_before = gekko_current_frame(s0);

  // Drop peer 1's packet for frame 3 so peer 0 predicts in1==2, then deliver real in1==99.
  net.deliver = false;
  u32 in1_changed = 99;
  {
    int c0 = 0;
    gekko_add_local_input(s0, p0_local, &in0);
    gekko_update_session(s0, &c0);
  }
  ASSERT_EQ(gekko_current_frame(s0), frame_before + 1);
  const int target_frame = gekko_current_frame(s0);

  net.deliver = true;
  {
    int c1 = 0;
    gekko_add_local_input(s1, p1_local, &in1_changed);
    gekko_update_session(s1, &c1);
  }

  // Peer 0 receives the late input mid-sleep: rollback is pending.
  gekko_receive(s0);
  ASSERT_GT(gekko_rollback_frames(s0), 0);

  int rb_count = 0;
  GekkoGameEvent** rb_events = gekko_update_rollback_only(s0, &rb_count);
  ASSERT_GT(rb_count, 0);
  // Must NOT advance GekkoNet's current frame!
  EXPECT_EQ(gekko_current_frame(s0), target_frame);
  // Must clear the pending rollback so F+1 needs no rollback.
  EXPECT_EQ(gekko_rollback_frames(s0), 0);

  bool saw_load = false;
  int last_adv_frame = -1;
  u32 corrected_p1 = 0;
  for (int i = 0; i < rb_count; ++i)
  {
    if (rb_events[i]->type == GekkoLoadEvent)
      saw_load = true;
    if (rb_events[i]->type == GekkoAdvanceEvent)
    {
      last_adv_frame = rb_events[i]->data.adv.frame;
      std::memcpy(&corrected_p1, rb_events[i]->data.adv.inputs + 4, 4);
    }
  }
  EXPECT_TRUE(saw_load);
  EXPECT_EQ(last_adv_frame, target_frame - 1);
  EXPECT_EQ(corrected_p1, in1_changed);

  // Calling UpdateSession next advances cleanly by 1 frame with NO load event.
  int next_count = 0;
  gekko_add_local_input(s0, p0_local, &in0);
  GekkoGameEvent** next_events = gekko_update_session(s0, &next_count);
  EXPECT_EQ(gekko_current_frame(s0), target_frame + 1);
  for (int i = 0; i < next_count; ++i)
    EXPECT_NE(next_events[i]->type, GekkoLoadEvent);

  gekko_destroy(&s0);
  gekko_destroy(&s1);
}
}  // namespace
