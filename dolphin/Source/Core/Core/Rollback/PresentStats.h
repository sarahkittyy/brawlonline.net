// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#pragma once

#include <array>
#include <chrono>
#include <cstddef>
#include <optional>
#include <string_view>

#include "Common/CommonTypes.h"

// Presentation of resimulated frames during rollback netplay.
//
// A rollback reruns several frames in one burst before the newest frame is shown. Each rerun frame
// still renders and copies an XFB, and Dolphin used to present every one of them, so a rollback of
// N frames put N+1 frames on screen within one real frame (a visible flash or stutter on a real
// video backend; the Null backend hides it). The guest still runs every resimulated frame in full,
// including its rendering (skipping guest code changes the simulation), but frames of resimulated
// iterations are no longer sent to the presenter.
//
// Frames reach the presenter in one of two ways:
// - Immediate XFB (this fork's default): when the GPU executes the XFB copy. The decision is made
//   where the CPU thread processes the copy command: in single core when it runs, in deterministic
//   dual core when the CPU thread preprocesses the FIFO; the GPU thread then takes the decisions in
//   command order.
// - Otherwise at the VI field (VideoInterface::OutputField, CPU thread).
// Both use CoreTiming's "rollback resimulating" flag, the one that also keeps their audio out.
namespace Rollback::PresentStats
{
static constexpr int HISTOGRAM_SIZE = 8;  // the last bucket counts HISTOGRAM_SIZE - 1 or more

// CPU thread, VideoInterface::OutputField, for a field with an XFB. Returns whether the field may
// be presented.
bool OnXFBField(bool resimulating);

// CPU thread, deterministic dual core: the FIFO preprocessor saw an EFB copy trigger.
void OnEFBCopyPreprocess(bool to_xfb);

// CPU thread, deterministic dual core (video thread idle during a rollback load abort): drops any
// preprocessed copy decisions and trace stamps for commands that the rollback discarded before the
// video thread executed them.
void ClearPendingCopyDecisions();

// The EFB copy trigger is executed (GPU thread in dual core, CPU thread in single core).
// `preprocessed`: the decision was made by OnEFBCopyPreprocess. Returns whether an immediate-XFB
// present of this copy may happen.
// `redraw` (optional): set when an XFB copy that isn't presented should show the last frame
// again instead (a replay's seek running unseen: Gprb::Session::RedrawUnshownFrameDue, decided on
// the CPU thread with the copy's present).
bool OnEFBCopy(bool to_xfb, bool preprocessed, bool* redraw = nullptr);

// The frame-end present (CoreTiming::SetFrameEndPresent, docs/design/frame-end-present.md): while
// Brawl's loop tops pace (CoreTiming::LoopTopPacing; Brawl only: its end-of-render token is the
// frame's end) and the backend can copy the EFB to VRAM, a frame's picture is shown at its own
// end-of-render token, not at the game's XFB copy of it during the next frame. Each XFB copy then
// decides whether its pass's picture is shown (not a re-run), and the token after it shows it; the
// copy itself is not shown, unless no token came since the copy before it (a scene without one).
// The decisions are made where the copies' are (OnEFBCopyPreprocess / OnEFBCopy) and taken by the
// GPU thread in command order.
// Not while the game draws after its end-of-render token (OnGuestDraw: a mod's overlay drawn after
// Brawl's frame, as Project Punch's menu): the token's picture lacks it, so the XFB copies are
// shown until FRAME_END_OVERLAY_COPIES of them came without such a draw.
bool FrameEndShows();
// The GPU runs a draw (a primitive; GPU thread in dual core, CPU thread in single core): one after
// an end-of-render token and before the XFB copy is an overlay the token's picture doesn't have.
void OnGuestDraw();
// The GPU runs an XFB copy (as OnGuestDraw's thread).
void OnXFBCopyRun();
// PPR_FRAME_END_TRACE=<file> ("{pid}" in it: the process ID), measurements: a line per event, steady
// clock in us: "S <us> <0 poll|1 relatch>" for each host read of the SI's port 1, "T <us>" each loop
// top outside a session (after its pacing), "Z <us> <us slept>" each loop-top pacing wait, "K <us>"
// each end-of-render token the GPU runs, "P <us> <1 frame end|0 XFB copy>" each present, and with
// PPR_FRAME_END_VERIFY=1 "V <us> <1 the same|0 differ|2 not compared>" for each XFB copy against the
// picture the frame-end present showed of it (BPStructs). Any thread.
void FrameEndTrace(char kind, int arg = 0);
bool IsFrameEndToken(u16 token);
// CPU thread, deterministic dual core: the FIFO preprocessor saw the end-of-render token.
void OnFrameEndTokenPreprocess();
// The end-of-render token is executed (GPU thread in dual core, CPU thread in single core). Returns
// whether the EFB is to be shown now, made into the last XFB copy's picture
// (TextureCacheBase::CopyEFBForPresent, Presenter::ImmediateSwapEntry).
bool OnFrameEndToken(bool preprocessed);

// CPU thread, at the start of every displayed (not resimulated) frame of the rollback game loop.
// `after_resimulation` is true when frames were resimulated just before it.
void OnDisplayedFrameStart(bool after_resimulation);
// CPU thread, right after OnDisplayedFrameStart (input trace: Rollback::InputTrace's P lines):
// the game frame this displayed pass produces, and the picture its XFB copy will hold, the one
// the pass before it drew (`picture_frame`, when GekkoNet's confirmed frame was
// `picture_confirmed`).
void TagDisplayedFrame(s64 pass_frame, s64 picture_frame, s64 picture_confirmed,
                       bool after_resimulation);

// Subframe visual corrections: mid-sleep rollback-only pass of frame F presented immediately on
// high-refresh / non-blocking displays without waiting for frame F+1.
// Display refresh rate of the render window (0 = unknown; updated from Qt on Show/Move/Resize).
void SetDisplayRefreshHz(double hz);
// Pure display/VSync/backpressure policy (unit-testable). `env_override`: -1 auto, 0 off, 1 on.
bool SubframeCorrectionAllowedFor(double display_hz, bool vsync_active, int env_override,
                                  bool backpressure_active);
// Pauses the corrections on a PC that cannot show them in time (a swap that blocks, a GPU without
// the headroom). Pictures come late now and then on any PC, so one is not a reason:
// STRIKES of them within WINDOW are, those within GAP of each other being one stall. A pause that
// comes soon after the last one is twice as long, up to PAUSE_MAX. Not thread safe.
class SubframeBrake
{
public:
  using TimePoint = std::chrono::steady_clock::time_point;
  static constexpr int STRIKES = 3;
  static constexpr auto WINDOW = std::chrono::seconds(2);
  static constexpr auto GAP = std::chrono::milliseconds(250);
  static constexpr auto PAUSE_FIRST = std::chrono::seconds(5);
  static constexpr auto PAUSE_MAX = std::chrono::seconds(60);
  static constexpr auto PAUSE_FORGET = std::chrono::seconds(60);

  // A correction was slow to show, or the picture after one was late. Returns the pause this one starts, if any.
  std::optional<std::chrono::seconds> OnLate(TimePoint now);
  bool Paused(TimePoint now) const { return m_paused_until && now < *m_paused_until; }
  void Reset() { *this = {}; }

private:
  int m_strikes = 0;
  TimePoint m_first_strike{}, m_last_strike{};
  std::optional<TimePoint> m_paused_until;
  std::chrono::seconds m_pause{};
};
// CPU thread, as a match starts: the brake released, and whether corrections are on is logged.
void StartSubframeCorrections();
// Whether a subframe visual correction may present now (FrameEndShows, display/VSync gate,
// no active clip render, no present hold in progress, and the brake released).
bool SubframeCorrectionAllowed();
// CPU thread: mark the final pass of a subframe correction burst so its frame-end token presents
// immediately without present-hold or 59.94 Hz cadence accounting.
void SetSubframeCorrectionPass(bool on);
void TagSubframeCorrection(s64 pass_frame, s64 confirmed);
// GPU thread: whether the present in progress is a subframe visual correction.
bool IsCurrentPresentSubframeCorrection();

// Video thread: the presenter showed a frame (`duplicate`: the same XFB as the previous one).
void OnPresent(bool duplicate);

// Present hold, with CoreTiming's present pacing (deterministic dual core). The pacing makes every
// frame run from its input to its XFB copy in one go, one field after the previous one, but a
// frame that rolls back runs the re-run in between (~4 ms a frame), and its present comes that much
// late. So the presenter holds each paced frame until its copy's due time on the throttle's clock
// plus the 95th percentile of the recent frames' arrivals after theirs: the presents stay one field
// apart and only the rare slower frame is shown late, at the cost of a few milliseconds.
// Video thread, before the present: the time to present at, or `now` when not held. A
// whole-machine session holds nothing: its rollbacks run in the frame's boundary sleep, and the
// copy's own time is the one to keep (Machine::PacedAtBoundary).
TimePoint PresentHoldUntil(TimePoint now);

// Video thread, before Present()'s hold sleep: publishes when it ends. CPU thread: whether the video
// thread is still in it, so the rollback lead does not wake early into a LoadFrame wait behind it.
void SetGpuPresentHoldUntil(TimePoint until);
bool IsGpuInPresentHold();

// The hold's window and its longest hold.
static constexpr size_t HOLD_WINDOW = 120;
static constexpr int HOLD_MAX_MS = 8;
// An arrival a whole field (59.94 Hz) or more after the window's median arrival is a stall (the
// GPU, its driver or the CPU thread held up), not the lateness the hold evens out: a hold moves
// the other frames at most HOLD_MAX_MS, so that frame is a repeated field on screen whatever they
// do. Counted, a few stalls a second (a PC whose GPU or driver hitched for minutes, bug report
// #314) kept the percentile past the cap, so every frame was held the whole 8 ms: frames came that
// much later and the rollbacks' re-runs waited for the held GPU thread. Frames up to a field
// behind the median still count, as a slow PC's rollbacks every few frames. From the median, not
// the due time: where a PC's frames come against their due times depends on its slack.
static constexpr double HOLD_STALL_MS = 1000.0 * 1001.0 / 60000.0;
// The hold's offset after the due time from the window's arrivals (ms after their due times, `n`
// of them): their 95th percentile, of those less than `stall_ms` after their median (every one
// with 0). None with fewer than 20 of them: no hold.
std::optional<double> HoldOffsetMs(const double* arrivals_ms, size_t n,
                                   double stall_ms = HOLD_STALL_MS);

// Tests: PPR_TEST_GPU_STALL=<stalls a second>,<min ms>,<max ms>[,<ms every frame>[,<seed>]] makes
// the video thread sleep before a present, as a GPU or driver that hitches does (bug report #314):
// at random, that many times a second (at 60 presents a second) for a uniform min..max ms, and
// every present for the fixed ms. Video thread, before PresentHoldUntil.
void TestGpuStall();
// Tests: PPR_TEST_PRESENT_HZ=<hz>[,<queue>] makes the swap act as a screen at that refresh shows
// it, one picture a refresh with `queue` (2) pictures waiting at most: a swap waits while the
// queue is full, as a driver's VSync, or the compositor of a window that is not shown on its own,
// holds the swap. Video thread, just before the swap.
void TestPresentVblank();
// Tests: PPR_TEST_GPU_DRAW=<ms>[,<on s>,<off s>] makes every picture cost the video thread that
// many ms before the skip decision, as a GPU slow to draw the game's pictures does (bug report
// #482): a skip does not save it. With on/off, only during <on s> of every <on s + off s>.
void TestGpuDraw();

// Video thread, as Present() starts: whether to skip this picture, drawing and swapping nothing.
// A paced picture (CoreTiming's present pacing) the video thread comes to BACKLOG_SKIP_MS or more
// after the CPU thread made it, while a newer one it is to show is already queued. A swap the
// screen holds (a driver's VSync, a compositor) takes the screen's refresh, so a video thread that
// fell behind can only catch up at the difference between the refresh and the game's 59.94 frames
// a second, 1 ms a second on a 60 Hz screen: after a 0.3-0.7 s stall (the player tabbing out of
// the game, bug report #469; #314's 2.5 minutes as well) the rollbacks' re-runs waited up to 140
// ms for it and the controller was read that far in the past (the frames came that late against
// the throttle's schedule) for the rest of the game, 1.5-2 minutes. Such a picture would be shown
// a field or more late, a repeated field either way; skipped, the video thread is back with the
// game within a few pictures. Only while skipping catches it up: a GPU slower than a field a
// picture keeps the video thread behind however many are skipped, and skipping them all froze the
// screen for up to half a second (bug report #482). When the picture after a skip takes half a
// field or more to reach, skips pause for 2 s and every picture is shown, late (the .cpp).
// PPR_PRESENT_SKIP_PAUSE=0 (A/B): never pause, as 0.2.32.
bool SkipBackloggedPresent();
static constexpr double BACKLOG_SKIP_MS = HOLD_STALL_MS;

// Present cadence as a 59.94 Hz screen without VSync would show it: a hitch is a present that does
// not land in the refresh right after the previous present's (a repeated or a skipped frame),
// averaged over four refresh phases. Taken (and reset) by the online session's telemetry.
struct Cadence
{
  u64 presents = 0;
  double hitches = 0;
  double interval_ms_max = 0;
  double interval_ms_sum = 0, interval_ms_sq = 0;
  u64 holds = 0;  // presents PresentHoldUntil held
  double hold_ms_sum = 0, hold_ms_max = 0;
};
Cadence TakeCadence();

struct Stats
{
  bool present_resimulated = false;  // PPR_ROLLBACK_PRESENT_RESIM=1: old behaviour, for A/B runs
  u64 xfb_fields = 0;                // VI fields with an XFB
  u64 xfb_fields_skipped = 0;        // of those, of resimulated frames
  u64 xfb_copies = 0;                // XFB copies
  u64 xfb_copies_skipped = 0;        // of those, of resimulated frames
  u64 copy_decision_misses = 0;      // dual core: a copy ran without a preprocessed decision
  u64 presents = 0;                  // frames the presenter actually showed
  u64 duplicate_presents = 0;        // of those, the same XFB as the previous present
  u64 frame_end_presents = 0;        // of those, at the frame's end (FrameEndShows)
  u64 frame_end_fallbacks = 0;       // XFB copies shown at the copy: no frame end since the last
  u64 subframe_presents = 0;         // mid-sleep subframe visual correction presents
  u64 subframe_skipped = 0;          // subframe corrections skipped due to GPU backlog
  u64 subframe_backoffs = 0;         // pauses of the corrections (SubframeBrake)
  u64 backlog_skipped = 0;           // paced pictures not shown: SkipBackloggedPresent
  u64 displayed_frames = 0;          // displayed frames of the rollback loop
  u64 displayed_frames_after_resim = 0;
  // Frames sent to the presenter between the starts of two displayed frames, i.e. per displayed
  // frame (index = count). The second histogram only counts displayed frames that followed a
  // resimulation.
  std::array<u64, HISTOGRAM_SIZE> outputs_per_frame{};
  std::array<u64, HISTOGRAM_SIZE> outputs_per_frame_after_resim{};
};

Stats Get();
void Reset();

// Writes the video thread makes to guest RAM: EFB copies encoded to RAM (immediately, or later when
// a deferred copy is flushed), XFB copies, and the fill pattern Dolphin writes when a copy is kept
// in VRAM only. In dual core they land at a host-dependent time relative to the emulated CPU.
// PPR_LOG_GPU_RAM_WRITES=<file> also appends one line per write (debugging).
enum class GpuRamWriteKind
{
  EFBCopy,
  EFBCopyDeferred,  // encoded now, written to RAM by a later flush (counted again as a flush)
  EFBCopyFlush,  // a deferred EFB (texture) copy written now; XFB copies count as XFBCopy
  XFBCopy,
  Fill,
};
void OnGpuRamWrite(GpuRamWriteKind kind, u32 address, u32 size);
// A whole-machine session (Machine::Arm to Stop): EFB and XFB copies never write guest RAM. A copy
// kept in VRAM otherwise has its destination filled (zeros; fuchsia for an XFB), and a backend that
// cannot keep it in VRAM (Null) writes the copy itself, both from the video thread whenever it gets
// to the copy: in dual core a game that read that memory found the write on one machine and not
// yet on the other, and the two machines ran apart (docs/design/brawl-mods.md §6.6).
void SetCopiesLeaveGuestRAM(bool on);
bool CopiesLeaveGuestRAM();
// A whole-machine session of a game that needs its EFB copies in guest RAM (bug report #328, Mario
// Party 5's Pushy Penguins: each penguin is an EFB copy the game reads back as another texture;
// from VRAM alone they came out as black squares and noise). Set before the boot, for the session's
// game (Machine::GameNeedsEFBCopiesInRAM); cleared with SetCopiesLeaveGuestRAM(false). Then an EFB
// copy to a texture (XFB copies stay in VRAM) is written to guest RAM at once, and the CPU thread
// waits for the video thread right after it preprocesses the copy (FifoManager::RunGpuOnCpu), so
// the bytes land at the same emulated time on every machine. What they hold depends on the host GPU
// and resolution: the CPU thread marks them in GPUWrittenBitmap (journaled), and the checksums and
// the machine image's digest leave them out.
void SetSessionEFBCopiesToRAM(bool on);
bool SessionEFBCopiesToRAM();
// The games upstream Dolphin's GameSettings mark EFBToTextureEnable = False (copies to RAM), by
// game ID as Dolphin matches its INIs: the ID's first letter, its first three, or all of it.
bool GameNeedsEFBCopiesInRAM(std::string_view game_id);
// A rollback's re-run whose picture nobody sees draws nothing on the host GPU (CPU thread, at the
// pass's start): the video thread loads no vertices, clears nothing and makes no EFB or XFB copy
// that stays in VRAM. The guest runs exactly as it would: its GX commands are read, timed and
// answered (tokens, draw done) the same, and a copy that writes guest RAM still runs. Off while
// anything rendered can reach the guest (EFB access, bounding box, performance queries, a session
// game's EFB copies in RAM). The video thread catches up before it switches (SyncGPU), so the flag
// covers the pass's own commands.
void SetResimRenderSkip(bool on);
bool ResimRenderSkip();  // video thread (and CPU thread in single core)
// Video thread: an EFB copy readback (host GPU -> guest RAM) took `us` microseconds.
void OnGpuReadback(u64 us);

struct GpuRamWriteStats
{
  u64 efb_copies = 0;           // written to RAM at once
  u64 efb_copies_deferred = 0;  // written to RAM by a later flush
  u64 efb_copy_flushes = 0;
  u64 xfb_copies = 0;
  u64 fills = 0;
  u64 bytes = 0;  // all kinds
  u64 readback_us_total = 0;
  u64 readback_us_max = 0;
};
GpuRamWriteStats GetGpuRamWrites();

// PPR_PRESENT_LOG=<file>: one line per present with its timeline, for the present cadence
// (deterministic dual core): when the CPU thread preprocessed the frame's XFB copy, how long it
// waited for the GPU thread and how many rollback bursts it ran since the previous copy, when the
// GPU thread started the swap, the presenter's target time and when the present returned. Also
// when the last throttle that slept began, and the last end-of-render token (Brawl's draw sync
// 0xFFE0, right after renderNormal) before the copy: where the frame's one sleep falls against
// the end of the render whose picture the next copy holds.
bool PresentTraceEnabled();
void TraceCpuWaitForGpu(double ms);            // CPU thread
void TraceRollbackBurstEnd(double behind_ms);  // CPU thread: the presented frame resumed this late
// CPU thread: a throttle that slept from `start`
void TraceThrottle(TimePoint start, TimePoint target, TimePoint woke);
void TraceToken(u16 token);                    // CPU thread (FIFO preprocessor): a PE token
void TraceSwapStart();                         // GPU thread
void TracePresentTarget(TimePoint intended, TimePoint target);  // GPU thread, before the sleep
}  // namespace Rollback::PresentStats
