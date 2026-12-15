// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// Continuous fractional input delay: profile curves (GameplaySession.h: ProfileFractionalDelay)
// and GekkoNet's poll-anchored frame advantage (gekko_send_local_inputs_and_record_adv).

#include <cmath>
#include <cstdint>
#include <cstring>
#include <deque>
#include <functional>
#include <queue>
#include <vector>

#include <gtest/gtest.h>

#include "BrawlOnline/Rollback/GameplaySession.h"
#include "gekkonet.h"

namespace
{
using namespace Gprb::Session;

TEST(FractionalDelayProfile, AllProfilesAreOrderedAndMonotonic)
{
  const auto total_ms = [](DelayChoice c) { return c.frames * FRAC_FIELD_MS + c.frac_ms; };
  double prev_agg = 0.0, prev_norm = 0.0, prev_smooth = 0.0;
  for (int rtt = -1; rtt <= 400; ++rtt)
  {
    const double game_rtt = GameRoundTrip(rtt);
    for (int level : {-1, 0, 1})
    {
      const DelayChoice unsup = ProfileFractionalDelay(level, rtt, false);
      EXPECT_EQ(unsup.frames, ProfileInputDelay(level, game_rtt)) << "level=" << level << " rtt=" << rtt;
      EXPECT_DOUBLE_EQ(unsup.frac_ms, 0.0) << "level=" << level << " rtt=" << rtt;
    }
    const DelayChoice agg = ProfileFractionalDelay(-1, rtt, true);
    EXPECT_EQ(agg.frames, ProfileInputDelay(-1, game_rtt)) << "rtt=" << rtt;
    EXPECT_DOUBLE_EQ(agg.frac_ms, 0.0) << "rtt=" << rtt;
    if (rtt < 0)
      continue;

    const int normal_int = ProfileInputDelay(0, game_rtt);
    const int smooth_int = ProfileInputDelay(1, game_rtt);
    const DelayChoice norm = ProfileFractionalDelay(0, rtt, true);
    const DelayChoice sm = ProfileFractionalDelay(1, rtt, true);
    const double t_agg = total_ms(agg), t_norm = total_ms(norm), t_sm = total_ms(sm);

    EXPECT_TRUE(norm.frac_ms == 0.0 || norm.frac_ms == FRAC_HALF_FIELD_MS) << "rtt=" << rtt;
    EXPECT_TRUE(sm.frac_ms == 0.0 || sm.frac_ms == FRAC_HALF_FIELD_MS) << "rtt=" << rtt;
    EXPECT_EQ(norm.frames, normal_int) << "rtt=" << rtt;
    EXPECT_GE(sm.frames, normal_int) << "rtt=" << rtt;
    EXPECT_LE(sm.frames, smooth_int) << "rtt=" << rtt;
    EXPECT_LE(t_agg, t_norm + 1e-6) << "agg > norm at rtt=" << rtt;
    EXPECT_LE(t_norm, t_sm + 1e-6) << "norm > smooth at rtt=" << rtt;
    EXPECT_LE(t_sm, smooth_int * FRAC_FIELD_MS + 1e-6) << "smooth > old_smooth at rtt=" << rtt;
    EXPECT_GE(t_agg, prev_agg - 1e-6) << "agg non-monotonic at rtt=" << rtt;
    EXPECT_GE(t_norm, prev_norm - 1e-6) << "norm non-monotonic at rtt=" << rtt;
    EXPECT_GE(t_sm, prev_smooth - 1e-6) << "smooth non-monotonic at rtt=" << rtt;
    prev_agg = t_agg;
    prev_norm = t_norm;
    prev_smooth = t_sm;
  }
}

// --- Sub-frame discrete-event two-peer GekkoNet harness ---

constexpr unsigned TEST_INPUT_SIZE = 4;
constexpr double FIELD_MS = 1000.0 * 1001.0 / 60000.0;

struct InFlight
{
  double deliver_ms;
  int to;  // 0 = A, 1 = B
  std::vector<unsigned char> data;
  bool operator>(const InFlight& o) const { return deliver_ms > o.deliver_ms; }
};

struct NetHarness
{
  double now_ms = 0.0;
  double owd_ms = 22.0;
  std::deque<std::vector<unsigned char>> inbox[2];
  std::vector<GekkoNetResult*> results[2];
  std::priority_queue<InFlight, std::vector<InFlight>, std::greater<InFlight>> wire;

  void Reset(double owd)
  {
    now_ms = 0.0;
    owd_ms = owd;
    for (int i = 0; i < 2; ++i)
    {
      inbox[i].clear();
      ClearResults(i);
    }
    while (!wire.empty())
      wire.pop();
  }

  void ClearResults(int side)
  {
    for (auto* r : results[side])
    {
      delete[] static_cast<unsigned char*>(r->data);
      delete r;
    }
    results[side].clear();
  }

  void DeliverUpTo(double t_ms)
  {
    while (!wire.empty() && wire.top().deliver_ms <= t_ms)
    {
      auto pkt = wire.top();
      wire.pop();
      inbox[pkt.to].push_back(std::move(pkt.data));
    }
  }
};

NetHarness g_net;

void SendPacket(int from, const char* data, int len)
{
  const int to = 1 - from;
  std::vector<unsigned char> buf(reinterpret_cast<const unsigned char*>(data),
                                 reinterpret_cast<const unsigned char*>(data) + len);
  g_net.wire.push({g_net.now_ms + g_net.owd_ms, to, std::move(buf)});
}

GekkoNetResult** RecvPackets(int side, int* length)
{
  g_net.ClearResults(side);
  while (!g_net.inbox[side].empty())
  {
    auto v = std::move(g_net.inbox[side].front());
    g_net.inbox[side].pop_front();
    auto* r = new GekkoNetResult();
    auto* buf = new unsigned char[v.size()];
    std::memcpy(buf, v.data(), v.size());
    r->data = buf;
    r->data_len = static_cast<unsigned int>(v.size());
    r->addr.data = const_cast<char*>("peer");
    r->addr.size = 4;
    g_net.results[side].push_back(r);
  }
  *length = static_cast<int>(g_net.results[side].size());
  return g_net.results[side].empty() ? nullptr : g_net.results[side].data();
}

void SendA(GekkoNetAddress*, const char* d, int n) { SendPacket(0, d, n); }
void SendB(GekkoNetAddress*, const char* d, int n) { SendPacket(1, d, n); }
GekkoNetResult** RecvA(int* n) { return RecvPackets(0, n); }
GekkoNetResult** RecvB(int* n) { return RecvPackets(1, n); }
void FreeData(void*) {}

struct PeerSim
{
  GekkoSession* sess = nullptr;
  GekkoNetAdapter adapter{};
  int local_handle = -1;
  int delay = 1;
  int rollbacks = 0;
  std::vector<uint32_t> confirmed_inputs;  // XOR of both players' inputs per frame

  ~PeerSim() { Destroy(); }

  void Create(int id, int local_delay)
  {
    delay = local_delay;
    ASSERT_TRUE(gekko_create(&sess, GekkoSessionType::GekkoGameSession));
    GekkoConfig cfg{};
    cfg.num_players = 2;
    cfg.input_size = TEST_INPUT_SIZE;
    cfg.state_size = 8;
    cfg.max_spectators = 0;
    cfg.input_prediction_window = 8;
    cfg.check_distance = 0;
    cfg.desync_detection = false;
    cfg.limited_saving = false;
    gekko_start(sess, &cfg);

    adapter = {};
    adapter.send_data = id == 0 ? &SendA : &SendB;
    adapter.receive_data = id == 0 ? &RecvA : &RecvB;
    adapter.free_data = &FreeData;
    gekko_net_adapter_set(sess, &adapter);

    GekkoNetAddress addr{};
    addr.data = const_cast<char*>("peer");
    addr.size = 4;
    if (id == 0)
    {
      local_handle = gekko_add_actor(sess, GekkoLocalPlayer, nullptr);
      gekko_add_actor(sess, GekkoRemotePlayer, &addr);
    }
    else
    {
      gekko_add_actor(sess, GekkoRemotePlayer, &addr);
      local_handle = gekko_add_actor(sess, GekkoLocalPlayer, nullptr);
    }
    gekko_set_local_delay(sess, local_handle, static_cast<unsigned char>(delay));
  }

  void Destroy()
  {
    if (sess)
      gekko_destroy(&sess);
    sess = nullptr;
  }

  void ConsumeEvents()
  {
    int count = 0;
    GekkoGameEvent** evs = gekko_update_session(sess, &count);
    for (int i = 0; i < count; ++i)
    {
      if (evs[i]->type == GekkoLoadEvent)
        ++rollbacks;
      if (evs[i]->type == GekkoAdvanceEvent)
      {
        const int f = evs[i]->data.adv.frame;
        uint32_t a = 0, b = 0;
        std::memcpy(&a, evs[i]->data.adv.inputs, 4);
        std::memcpy(&b, evs[i]->data.adv.inputs + 4, 4);
        if (f >= static_cast<int>(confirmed_inputs.size()))
          confirmed_inputs.resize(f + 1, 0);
        confirmed_inputs[f] = a ^ b;
      }
    }
  }
};

struct Event
{
  double t_ms;
  int side;  // 0 = A, 1 = B
  int kind;  // 0 = poll, 1 = sim
  int frame;
  bool operator>(const Event& o) const
  {
    if (t_ms != o.t_ms)
      return t_ms > o.t_ms;
    return kind > o.kind;
  }
};

void RunTwoPeerSim(double owd_ms, int total_frames, std::function<double(int side, int frame)> frac,
                   PeerSim* out_a, PeerSim* out_b,
                   std::function<void(int side, int frame, int rb_delta)> on_sim = nullptr)
{
  g_net.Reset(owd_ms);
  out_a->Create(0, 1);
  out_b->Create(1, 1);

  // Handshake before frame 0 (sync requests go out from UpdateSession; 5 sync roundtrips).
  bool a_conn = false, b_conn = false;
  for (int step = 0; step < 60 && !(a_conn && b_conn); ++step)
  {
    g_net.now_ms = step * 10.0;
    g_net.DeliverUpTo(g_net.now_ms);
    int c = 0;
    if (!a_conn)
      gekko_update_session(out_a->sess, &c);
    if (!b_conn)
      gekko_update_session(out_b->sess, &c);
    int sa = 0, sb = 0;
    auto** ea = gekko_session_events(out_a->sess, &sa);
    auto** eb = gekko_session_events(out_b->sess, &sb);
    for (int i = 0; i < sa; ++i)
      a_conn |= (ea[i]->type == GekkoPlayerConnected);
    for (int i = 0; i < sb; ++i)
      b_conn |= (eb[i]->type == GekkoPlayerConnected);
  }
  ASSERT_TRUE(a_conn && b_conn);
  out_a->rollbacks = out_b->rollbacks = 0;

  const double base_ms = g_net.now_ms + 50.0;
  std::priority_queue<Event, std::vector<Event>, std::greater<Event>> evq;
  for (int f = 0; f < total_frames; ++f)
  {
    const double t_poll = base_ms + f * FIELD_MS;
    for (int side = 0; side < 2; ++side)
    {
      const double fms = frac(side, f);
      if (fms > 0.0)
        evq.push({t_poll, side, 0, f});
      evq.push({t_poll + fms, side, 1, f});
    }
  }

  PeerSim* peers[2] = {out_a, out_b};
  while (!evq.empty())
  {
    const Event e = evq.top();
    evq.pop();
    g_net.now_ms = e.t_ms;
    g_net.DeliverUpTo(g_net.now_ms);
    PeerSim* p = peers[e.side];

    // Changing input every frame so every late packet forces a rollback.
    uint32_t inp = static_cast<uint32_t>((e.frame + 1) * (e.side == 0 ? 17 : 31));
    if (e.kind == 0)
    {
      gekko_receive(p->sess);
      const int target = gekko_current_frame(p->sess) + p->delay;
      if (gekko_local_input_frame(p->sess, p->local_handle) == target - 1)
      {
        ASSERT_TRUE(gekko_add_local_input_at(p->sess, p->local_handle, target, &inp));
        gekko_send_local_inputs_and_record_adv(p->sess);
      }
    }
    else
    {
      gekko_network_poll(p->sess);
      const int target = gekko_current_frame(p->sess) + p->delay;
      if (gekko_local_input_frame(p->sess, p->local_handle) < target)
        gekko_add_local_input(p->sess, p->local_handle, &inp);
      const int prev_rb = p->rollbacks;
      p->ConsumeEvents();
      if (on_sim)
        on_sim(e.side, e.frame, p->rollbacks - prev_rb);
    }
  }
  g_net.ClearResults(0);
  g_net.ClearResults(1);
}

void ExpectSyncedInputsAndZeroAdvantage(const PeerSim& a, const PeerSim& b, size_t min_frames)
{
  EXPECT_NEAR(gekko_frames_ahead(a.sess), 0.0f, 0.05f);
  EXPECT_NEAR(gekko_frames_ahead(b.sess), 0.0f, 0.05f);
  const size_t common = std::min(a.confirmed_inputs.size(), b.confirmed_inputs.size());
  ASSERT_GT(common, min_frames);
  for (size_t f = 0; f + 10 < common; ++f)
    EXPECT_EQ(a.confirmed_inputs[f], b.confirmed_inputs[f]) << "mismatch at frame " << f;
}

TEST(GekkoFractionalAdv, UnilateralEliminatesRollbacksWithZeroAdvantageDrift)
{
  PeerSim a, b;
  // 22 ms OWD (44 ms RTT), delay 1 (16.68 ms): A adds +6.5 ms; B stays unmodified at 0 ms.
  RunTwoPeerSim(22.0, 200, [](int side, int) { return side == 0 ? 6.5 : 0.0; }, &a, &b);
  EXPECT_EQ(a.rollbacks, 0);
  EXPECT_GT(b.rollbacks, 150);
  ExpectSyncedInputsAndZeroAdvantage(a, b, 180u);
}

TEST(GekkoFractionalAdv, LiveFractionalDelayChangeKeepsAdvantageAndInputsConsistent)
{
  // Frames 0..79: 0 ms; frames 80..159: +6.5 ms on A; frames 160..219: 0 ms on A.
  PeerSim a, b;
  int a_rollbacks_during_frac = 0;
  RunTwoPeerSim(
      22.0, 220, [](int side, int f) { return (side == 0 && f >= 80 && f < 160) ? 6.5 : 0.0; }, &a,
      &b,
      [&](int side, int f, int rb_delta) {
        if (side == 0 && f >= 82 && f < 160)
          a_rollbacks_during_frac += rb_delta;
      });
  EXPECT_EQ(a_rollbacks_during_frac, 0);
  ExpectSyncedInputsAndZeroAdvantage(a, b, 200u);
}
}  // namespace
