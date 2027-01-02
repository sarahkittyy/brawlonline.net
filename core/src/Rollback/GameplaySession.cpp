// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "BrawlOnline/Rollback/GameplaySession.h"
#include "BrawlOnline/Engine.h"

#include <algorithm>
#include <array>
#include <atomic>
#include <bit>
#include <cctype>
#include <chrono>
#include <cmath>
#include <condition_variable>
#include <cstdlib>
#include <cstring>
#include <deque>
#include <limits>
#include <map>
#include <memory>
#include <mutex>
#include <numeric>
#include <optional>
#include <random>
#include <set>
#include <span>
#include <string_view>
#include <thread>
#include <utility>
#include <vector>

#include <SFML/Network/IpAddress.hpp>
#include <SFML/Network/SocketSelector.hpp>
#include <SFML/Network/UdpSocket.hpp>

#include "Core/Rollback/UdpSocket6.h"
#include <fmt/format.h>
#include <fmt/ranges.h>
#include "BrawlOnline/Config/OnlineSettings.h"
#include "BrawlOnline/Online/InputView.h"
#include "BrawlOnline/Online/Timeouts.h"
#include <xxhash.h>

#include "Common/FileUtil.h"
#include "Common/Hash.h"
#include "Common/Logging/Log.h"
#include "Common/StringUtil.h"
#include "Common/Swap.h"
#include "Common/Thread.h"
#include "Common/Timer.h"
#include "Core/Brawlback/include/brawlback-common/BrawlbackConstants.h"
#include "Core/Brawlback/include/gekkonet/GekkoLib/include/gekkonet.h"
#include "Core/Config/GraphicsSettings.h"
#include "Core/Config/MainSettings.h"
#include "Core/ConfigManager.h"
#include "Core/Core.h"
#include "Core/HW/CPU.h"
#include "Core/HW/Memmap.h"
#include "BrawlOnline/Online/Chat.h"
#include "BrawlOnline/Online/ChatText.h"
#include "BrawlOnline/Online/GameAlive.h"
#include "BrawlOnline/Online/GameBridge.h"
#include "BrawlOnline/Online/GameBuild.h"
#include "BrawlOnline/Online/GameSetup.h"
#include "Core/PowerPC/MMU.h"
#include "Core/PowerPC/PowerPC.h"
#include "Core/Rollback/ClipRecorder.h"
#include "Core/Rollback/FrameProfile.h"
#include "Core/Online/MatchQoS.h"
#include "BrawlOnline/Rollback/GameplayRollback.h"
#include "Core/Rollback/InputSuggest.h"
#include "Core/Rollback/InputTrace.h"
#include "BrawlOnline/Rollback/InputEquivalence.h"
#include "BrawlOnline/Rollback/LoopWatch.h"
#include "BrawlOnline/Rollback/OfflineMatch.h"
#include "BrawlOnline/Rollback/PeerData.h"
#include "Core/Rollback/PresentStats.h"
#include "Core/Rollback/ReplayKeyframes.h"
#include "BrawlOnline/Rollback/ReplayRecorder.h"
#include "Core/System.h"
#include "VideoCommon/AsyncRequests.h"
#include "VideoCommon/Fifo.h"
#include "VideoCommon/LiveView.h"
#include "VideoCommon/Present.h"
#include "VideoCommon/OnScreenDisplay.h"

namespace Gprb::Session
{
namespace
{
using Clock = std::chrono::steady_clock;

// RedrawUnshownFrameDue: a playback's seek runs unseen now (CPU thread), and when the last frame
// was last shown again for it.
std::atomic<bool> s_redraw_unshown{false};
Clock::time_point s_unshown_redrawn{};
std::atomic<u64> s_unshown_redraws{0};  // how many (PlaybackStatus "seek_redraws")

// Brawl's game loop (gfApplication::mainLoop), see HLE_Misc.cpp.
constexpr u32 LOOP_TOP = 0x800171b4;       // li r25,1 (BrawlbackGekkoNetUnconditionalFrame)
constexpr u32 FRAME_END = 0x80017504;      // stw r0,0x100(r23)
constexpr u32 LOOP_END = 0x80017508;       // b mainLoop top
constexpr u32 TASK_SCHEDULER_PTR = 0x805A0068;
constexpr u32 SERIAL_COUNTER_START = 0x10000;  // object serial numbers for the match (both peers)
constexpr int MAX_ADVANCE = 16;
constexpr u32 INPUT_SIZE = Addr::PAD_STRIDE;  // one gfPadStatus per player
// Snapshots no rollback could load skipped in a row at most (NeedsSnapshot): a second's worth.
// What Brawl writes is nearly the same every frame, so the snapshot after the longest run copies
// about as much as any other (GitHub issue #15).
constexpr int MAX_SKIPPED_SNAPSHOTS = 60;
constexpr int CHECKSUM_HISTORY = 1 << 15;
constexpr s64 PING_DISPLAY_INTERVAL = 60;  // frames (Slippi's SLIPPI_PING_DISPLAY_INTERVAL)
// The session ends this many frames after the first frame showing game set (or a pause-screen
// quit): past the deepest rollback (prediction window) plus the input delay, so the end itself can
// no longer be rolled back. That frame is the same on both peers, so both end on the same frame.
// Brawl tears the match down 4 frames after its own pause-screen quit; online the plugin keeps the
// game paused until the session has ended (docs/game-code.md, the pause-screen quit), so no
// rollback crosses the teardown.
constexpr s64 END_AFTER_GAME_SET = MAX_ROLLBACK_FRAMES + 12;
// A playback that holds at its end plays the game's ending on until it is over, at most this many
// frames after the game set (PlaybackPlaysEnding). It is over about 2 s after a stock game set or a
// time-out, some 40 frames: in its slow motion they are four times as long.
constexpr s64 ENDING_FRAMES = 240;
constexpr u32 REGION_CHUNK = 4096;
// While a barrier waits, what each player still lacks is logged this often.
constexpr auto WAIT_LOG_INTERVAL = std::chrono::seconds(5);
// The throttle's paced sleep ends early for a rollback (PacedSleepLead) by its frames times a
// rollback's load and re-runs per frame back (State::burst_ms_per_frame) and a margin. The
// estimate before the session has measured one, and the weight of each new rollback in the
// average: MachineSession's (its BoundarySleep, bug report #152).
constexpr double BURST_MS_PER_FRAME_START = 5.0;
constexpr double BURST_AVERAGE_WEIGHT = 0.25;
constexpr double PACED_LEAD_MARGIN_MS = 1.0;

enum class Mode
{
  None,
  SyncTest,
  Network,
  // A replay (docs/design/replays.md §6): a joiner whose host is the file. Armed: waiting for the
  // game to start the replay's match (the plugin does, from SESSION); then the barrier with the
  // file's values, the countdown, and the recorded inputs, every frame once, without rollback.
  Playback,
};

enum class Phase
{
  Idle,
  Connecting,  // network: joiner says hello / host waits for one
  Connected,   // network: peers know each other; menus, waiting for the match
  Armed,       // sync test: waiting for the match
  Barrier,     // network: at the first simulation frame, waiting for the peer
  Countdown,   // neutral input, no rollback, until start_frame
  StartBarrier,  // network: at start_frame, waiting for GekkoNet's handshake and the peer
  Running,
  Ended,
  Error,
};

const char* PhaseName(Phase p)
{
  switch (p)
  {
  case Phase::Idle:
    return "idle";
  case Phase::Connecting:
    return "connecting";
  case Phase::Connected:
    return "connected";
  case Phase::Armed:
    return "armed";
  case Phase::Barrier:
    return "barrier";
  case Phase::Countdown:
    return "countdown";
  case Phase::StartBarrier:
    return "start_barrier";
  case Phase::Running:
    return "running";
  case Phase::Ended:
    return "ended";
  case Phase::Error:
    return "error";
  }
  return "?";
}

struct SyncBlock
{
  std::array<u8, Addr::GAME_FRAME_SIZE> game_frame{};
  u32 app_counter = 0;
  std::array<u32, 3> rng{};
  u32 serial = 0;
  // The stage's fighter start points (stMelee +0x1B4, 4 words): the stage's constructor shuffles
  // them with g_mtRand during the load, before the barrier.
  std::array<u32, 4> start_pos{};
  bool has_start_pos = false;
  bool valid = false;
};

// The setup of one game, decided by the host (lobby, see GameplaySession.h).
struct MatchSetup
{
  u32 game = 0;  // 0: none
  u16 stage = NO_STAGE;
  u16 asl = 0;  // AslWord
  int num_players = 0;
  std::array<LobbyPlayer, MAX_LOBBY_PLAYERS> players{};
  bool teams = false;  // a team battle (players[i].team)
  bool team_colors = false;  // ... in the teams' costumes (NetOptions::team_colors)
  Restore restore;     // a desynced game played again from the agreed state (SetDesyncRecovery)
};

// A desync where the game starts again (SetDesyncRecovery, docs/game-code.md desync recovery):
// each machine's checksums of the last RECOVERY_WINDOW confirmed frames, which the players
// exchange (the state message's "dsr") so that the host finds the last frame all of them agree
// on. Frames past the prediction window may still be predictions, so the list ends there.
constexpr s64 RECOVERY_WINDOW = 240;
struct RecoveryList
{
  u32 match = 0;  // the desynced match's index
  s64 from = 0;   // the session frame of crcs[0]
  std::vector<u32> crcs;  // 0: no record of that frame
};

// An IPv4 socket of the session: its handle is needed for the voice mark and the network picked.
class MarkableUdpSocket : public sf::UdpSocket
{
public:
  using sf::Socket::getNativeHandle;
};

// One other player of the session, by in-game port (State::peers). Everything here that came
// from the network was checked on receipt (HandleControl, PeerData.h).
struct PeerView
{
  // The player is part of this session (configured, or the 2-player host's joiner).
  bool expected = false;
  // Where its packets come from. Until `confirmed`, the address is a guess (or unknown): the
  // first control message claiming this port from a matching address confirms it, and from then
  // on only that address counts.
  std::optional<sf::IpAddress> ip;
  u16 port = 0;
  bool confirmed = false;
  bool exact = false;  // only ip:port may claim it (the 2-player joiner's host, as before)
  // IPv6 (Rollback/UdpSocket6.h): its IPv6 address (a handle) and port when both players have
  // one; only exactly that counts (there is no NAT on IPv6). `via6`: its packets go over IPv6
  // (UpdatePaths). When a datagram last came from it over each, what its last path note ('K')
  // said it hears from us, since when IPv4 works both ways, and how often its path switched.
  std::optional<sf::IpAddress> ip6;
  u16 port6 = 0;
  bool via6 = false;
  Clock::time_point rx4{}, rx6{}, path_note_at{}, good4_since{};
  bool hears4 = false, hears6 = false;
  u32 path_switches = 0;
  // GekkoNet's packets to it go over both paths until then, since when nothing came from it over
  // IPv4 (unset: it does), and how often that was (UpdateBothPaths).
  Clock::time_point both_until{}, quiet4_since{};
  u32 both_paths = 0;
  // A spare port (UpdateSpare). Ours for this player: its port (0: none open), when it was opened,
  // when we last asked the player to send there, whether its packets come there (ours leave from
  // there then), and how many were opened. And the player's own: the port it asked us to send to
  // (0: none), since when, whether its packets from us come there (nothing goes to `port` then),
  // and the last one that did not work.
  u16 spare_port = 0;
  Clock::time_point spare_since{}, spare_asked{};
  bool on_spare = false;
  u32 spares = 0;
  u16 moved_port = 0, moved_failed = 0;
  Clock::time_point moved_since{};
  bool moved = false;
  // It left the session (a "leave" message, silence, or GekkoNet dropped it). In a match of 3-4
  // players the others play on (it is gone from the agreed frame on); otherwise the session ends.
  bool left = false;
  std::string left_reason;
  bool claims_host = false;  // its messages say it is the decider
  // In a match: its GekkoNet handle; it must still be disconnected in GekkoNet (CPU thread); the
  // first session frame its input carried the gone marker (-1: none).
  int handle = -1;
  bool drop_requested = false;
  bool gekko_dropped = false;
  s64 gone_frame = -1;
  bool seen = false;
  picojson::object extra;  // SetLocalExtra of the peer
  LockIn lock;
  // Its cursor on an online stage select (its state's "sc"; off without one), and when heard.
  SssCursor sss_cursor;
  Clock::time_point sss_cursor_at{};
  bool results = false;  // it is on its results screen (its state's "rs")
  MatchSetup setup;  // the host's setup (joiner)
  std::optional<RecoveryList> recovery;  // its checksums after a desync (the state's "dsr")
  u8 last_winner = 0xFF;
  picojson::object selections;
  std::string name;
  bool at_s = false;
  bool applied = false;
  bool at_start = false;
  bool go = false;
  u64 setup_hash = 0;
  // The bytes of its setup hash and what else the hash covers (its state's "setup_key",
  // "setup_start", "setup_cv" at the barrier; older builds send none): for the log when they differ.
  std::vector<u8> setup_key;
  std::optional<u32> setup_start;
  std::optional<u32> setup_cv;
  SyncBlock sync;
  u32 match_ports = 0;  // the host's match ports at the barrier (with its sync block)
  std::vector<std::vector<std::string>> task_order;
  bool task_order_valid = false;
  // Its held buttons when it reached the barrier (its state's "hold", with at_s), and the host's
  // countdown buttons for every port (the host's "holds", with its sync block). See CountdownSlots.
  u16 hold = 0;
  bool hold_valid = false;
  std::array<u16, MAX_LOBBY_PLAYERS> holds{};
  bool holds_valid = false;
  // Its build keeps the holds into the first game frames after the countdown (its state's
  // "hold_after", with "hold"), and the host's last game frame for them ("holds_until", with
  // "holds"; 0 = none: an older build somewhere in the session). See HoldsAfterCountdown.
  bool hold_after = false;
  u32 holds_until = 0;
  // Countdown input (CountdownInput below): its build takes every player's buttons during the
  // countdown (its state's "cdl", with "hold"); the host's frames ahead for them ("cd_ahead", with
  // "holds"; 0 = off); its own buttons for game frames from cd_from on (its "cd" messages); and,
  // from the host, every port's buttons as the host fixed them.
  bool cd_ok = false;
  u32 cd_ahead = 0;
  std::vector<u16> cd_own;
  std::vector<std::array<u16, MAX_LOBBY_PLAYERS>> cd_agreed;
  u32 session_seed = 0;
  u32 match_index = 0;
  // The host's gmGlobalModeMelee init block (stage, rules, stage variant) for match init_match.
  std::vector<u8> init_block;
  s64 init_match = -1;
  // The host's MatchMarks for that match (none: an older build).
  std::optional<u8> init_marks;
  Clock::time_point last_heard{};
  // Its last datagram of any kind (control, ping or GekkoNet's, these about every frame in a
  // match): a long wait for the other players' inputs logs how long each was silent.
  Clock::time_point last_packet{};
  // Its datagrams so far: GekkoNet's ('G', 'B') and the rest (control, pings). A long wait for
  // the other players' inputs logs how many of each came in it (bug reports #233-#237: the
  // peer's state messages every 50 ms, but GekkoNet heard nothing from it for 0.8 to 7 s).
  u64 rx_gekko = 0, rx_other = 0;
  // What came from it since its last whole control message (last_heard), for the line that drops
  // it for silence: its datagrams, the pieces of split messages among them, the largest one, and
  // the session's foreign packets then (bug report #574: a joiner dropped the host 7.2 s after
  // the host's barrier, and only the joiner's log can tell a dead link from a path that loses
  // the host's 1200-byte pieces, or a host whose packets now come from another address).
  u64 rx_pieces = 0;
  u64 rx_other_at_heard = 0, rx_pieces_at_heard = 0, foreign_at_heard = 0;
  size_t rx_max_since_heard = 0;
  // Its datagrams kept it in the session though none of its messages came whole for the silence
  // timeout (logged once until one does; bug report #731).
  bool kept_by_datagrams = false;
  double rtt_ms = -1;
  // Its pongs, of which those held up together do not count toward rtt_ms (bug report #295).
  PeerData::PongFilter pongs;
  // Its first round trips as measured (ms), for Ranked's ping check before the set
  // (GetLinkRoundTrip): the first PING_CHECK_SAMPLES only.
  std::array<float, PING_CHECK_SAMPLES> first_rtts{};
  u32 rtt_samples = 0;
  u32 pongs_in = 0;  // its answers to our pings, each one (rtt_samples leaves some out)
  bool oversize_logged = false;  // a control message over MAX_CONTROL_SIZE came from it
  // Its PC is falling behind (its own check, UpdateSlowNotice): its frame rate, 0 if not; and
  // whether this match showed the notice.
  double slow_fps = 0;
  bool slow_shown = false;
  // Its PC missed its own schedule on most frames of its last time sync (its state's "behind",
  // UpdatePeerFollow); unset from builds before 2026-10-22, which do not say.
  std::optional<bool> behind;
  // Its state says it takes GekkoNet's messages bundled ('B', PeerData::AppendGekkoBundle);
  // builds before 2026-10-13 do not.
  bool gekko_bundles = false;
  // Its state says it takes input suggestions ('S', Gprb::Suggest); older builds do not.
  bool suggestions = false;
  // Its state says it takes control messages in datagrams of PeerData::SMALL_DATAGRAM ("sp",
  // bug report #574); older builds take only MAX_DATAGRAM's pieces.
  bool small_pieces = false;
};

struct FrameRecord
{
  s64 frame = -1;
  u32 checksum = 0;
  std::array<u32, 3> rng{};
  u32 fighters_crc = 0;
  // The values fighters_crc is over (ReadFighterFields), for the desync message's parts.
  FighterFields fighters{};
  u64 region_hash = 0;
  u32 game_set = 0;
  u32 game_frame = 0;
  // What a game restarted after a desync takes from the last frame every machine agreed on
  // (Restore): per port the stocks and damage (raw, as the checksum has them) and the match timer.
  std::array<u32, MAX_LOBBY_PLAYERS> stocks{};
  std::array<u32, MAX_LOBBY_PLAYERS> damage{};
  u32 frames_left = 0;
};

struct PendingOps
{
  int adv_count = 0;
  std::array<int, MAX_ADVANCE> adv_frame{};
  std::array<bool, MAX_ADVANCE> save_after{};
  std::array<unsigned int*, MAX_ADVANCE> checksum_ptr{};
  std::array<PadSlots, MAX_ADVANCE> slots{};
  void Clear()
  {
    adv_count = 0;
    save_after.fill(false);
    checksum_ptr.fill(nullptr);
  }
};

struct State
{
  std::recursive_timed_mutex mutex;
  // Where the CPU thread is (lock-free, for Status() when the mutex is busy).
  std::atomic<const char*> cpu_where{""};
  std::atomic<s64> cpu_frame{-1};
  // The loop watch (WatchLoop, on the network thread), lock-free from the CPU thread: when the
  // session frame last moved (a presented pass began) and cpu_where last changed (steady clock
  // ns), the loop tops, passes and skipped passes so far, why the last pass was skipped, and the
  // CPU thread's last GekkoNet update or network poll.
  std::atomic<bool> watch_armed{false};
  std::atomic<s64> watch_moved_ns{0};
  std::atomic<s64> watch_where_ns{0};
  std::atomic<u32> watch_loop_tops{0};
  std::atomic<u32> watch_passes{0};
  std::atomic<u32> watch_skips{0};
  std::atomic<const char*> watch_skip_why{""};
  std::atomic<s64> watch_gekko_ns{0};
  Mode mode = Mode::None;
  Phase phase = Phase::Idle;
  std::string error;
  SyncTestOptions st_opts;
  ConnectOptions net_opts;

  // Network.
  std::unique_ptr<sf::UdpSocket> socket;
  // IPv6 beside it (ConnectOptions::local_ip6), if this match has IPv6.
  std::unique_ptr<UdpSocket6> socket6;
  // The spare ports, by player (PeerView::spare_port, UpdateSpare). Bound and closed by the
  // network thread, under the mutex.
  std::array<MarkableUdpSocket, MAX_LOBBY_PLAYERS> spare;
  // The IPv4 socket's voice mark (UdpSocket6 marks itself) and Windows' Wi-Fi media streaming
  // mode, from Connect to CloseNetwork (Online/MatchQoS.h).
  std::optional<Online::MatchQoS::Marking> qos4;
  std::optional<Online::MatchQoS::StreamingMode> streaming;
  // This player's in-game port, the deciding player's (-1: not known yet), and whether the
  // session was configured with ports (ConnectOptions::local_slot) rather than as a 1v1.
  int local_slot = 0;
  int host_slot = -1;
  bool ported = false;
  // Packets from an address that is not a peer's, dropped (status: foreign_packets), and where
  // the first came from (the line that gives up on a player never heard from).
  u64 foreign_packets = 0;
  std::string first_foreign;
  // UNMARK_AFTER into the session, a player not heard yet or not answering our pings turns the
  // voice mark (qos4, socket6) off for the rest of the session (CheckMarking).
  bool marking_checked = false;
  std::atomic<bool> unmarked{false};
  // Our state message is large (SetStateBulk): the session's packets go without the voice mark
  // until it is small again.
  std::atomic<bool> state_bulk{false};
  // Control messages too large for one datagram go as 'F' pieces (PeerData::ControlDatagrams):
  // the next message id (random at the session's start, so a peer's restarted session cannot
  // mix its pieces with an older message's), and the others' pieces (network thread only).
  std::atomic<u32> control_id{0};
  PeerData::ControlReassembler reassembler;
  bool split_logged = false;  // our state message went as 'F' pieces (logged once)
  // The session ends (fewer than two players left): handled on the CPU thread for a match.
  bool peer_left = false;
  std::string peer_left_reason;
  // The match was aborted for its quality (UpdateMatchQuality), here or by the other player (its
  // leave's "abort"): the session ended as a disconnect; Ranked reports it, with whose end this
  // machine saw the poor quality on (Lobby.quality_cause).
  bool quality_aborted = false;
  PeerData::QualityCause quality_cause = PeerData::QualityCause::Link;
  // The set's first seconds are over (PeerData::QUALITY_EARLY_FRAMES of its first match), and its
  // first match was poor from its start (QUALITY_EARLY_BAD bad intervals by then): Lobby.early.
  bool past_early = false;
  bool poor_start = false;
  int early_bad = 0;  // bad intervals of the first match by QUALITY_EARLY_FRAMES
  // This player told the others it left: Stop, or the session gave up (Phase::Error), so they
  // do not wait for it at a barrier until their own timeout.
  bool leave_sent = false;
  // When the session began connecting, and the players (in-game ports as bits) it gave up on
  // because none of them was ever heard (Online::PEER_NEVER_HEARD_TIMEOUT_MS; Lobby::unheard).
  Clock::time_point connecting_since{};
  u8 unheard_ports = 0;
  // Another player's session gave up on a player it never heard from before the first game
  // started (OnPeerLeft): why this session ends too ("" while it does not).
  std::string start_abort;
  // 2v2 (ConnectOptions::twos_splits): the end of the ready-up for the next game (from the
  // connection for game 1, from the last game's end for the others), and how the session ended
  // (TakeTwosEnd; kept until taken or the next session).
  std::optional<Clock::time_point> twos_ready_until;
  TwosEnd twos_end;
  // "Still waiting" lines logged at the current barrier (every WAIT_LOG_INTERVAL).
  int wait_logs = 0;
  bool state_size_logged = false;  // our state message was over MAX_CONTROL_SIZE (logged once)
  bool disconnected = false;  // reported to the game (Slippi's ONLINE_INPUTS result 3)
  // The two machines' game states differ (GekkoNet's checksums, or the peer's "desync"): the
  // CPU thread ends the match at its next loop top, as Slippi ends a game on a hard desync.
  bool desync_end = false;
  // The first frame whose checksums differ, ours or the one in the peer's "desync" (-1: not known,
  // an older peer's message): the frame of the desync's rng log (LogRngCalls).
  s64 desync_frame = -1;
  // The last match ended on a desync: reported to the game (LOCAL `desynced`, DESYNC DETECTED
  // and the end without "GAME!") until it has left the match scene.
  bool desynced = false;
  // Desyncs in this session, and whether the last one was its last allowed (SetDesyncLimit): the
  // game shows DESYNC_CANCEL_TEXT, and nothing plays it again.
  u32 session_desyncs = 0;
  bool desync_cancelled = false;
  // The last match ended on a desync and the next game plays it again (SetDesyncRecovery): this
  // machine's checksums, sent to the others until that game starts, and the desynced game's
  // setup, which the next one repeats.
  struct Recovery
  {
    bool pending = false;
    RecoveryList list;
    MatchSetup setup;
  } recovery;
  std::thread net_thread;
  std::atomic<bool> net_run{false};
  std::mutex gekko_rx_mutex;
  std::deque<std::pair<int, std::vector<u8>>> gekko_rx;  // (sender's port, packet)
  std::vector<GekkoNetResult*> gekko_rx_ptrs;
  // Open GekkoBatch scopes and, per peer, the GekkoNet messages they hold (under s.mutex).
  int gekko_batch = 0;
  std::array<std::vector<u8>, MAX_LOBBY_PLAYERS> gekko_bundle;
  // Per peer, GekkoNet's datagrams sent and received before this match's session was made
  // (CreateGekko): a wait for its handshake logs those since (WaitText).
  std::array<u64, MAX_LOBBY_PLAYERS> gekko_tx_at_create{}, gekko_rx_at_create{};
  // The last state message sent, when, and how many more copies of it the 50 ms tick sends in a
  // running match (SendState).
  std::string state_sent;
  Clock::time_point state_sent_at{};
  // The 'F' id of state_sent and the piece its last copy started at (SendState).
  u32 state_id = 0;
  u32 state_first = 0;
  int state_repeats = 0;
  std::array<PeerView, MAX_LOBBY_PLAYERS> peers;  // by in-game port (this player's unused)
  picojson::object local_selections;
  u32 session_seed = 0;  // host's, used to seed the RNG at the start of every match
  bool have_seed = false;
  u32 match_index = 0;
  // Lobby (GameplaySession.h): this player's lock-in, the setup of the next game, the last game.
  LockIn local_lock;
  MatchSetup setup;
  u8 last_winner = 0xFF;
  // The games each in-game port won in this session (WinnerPorts): a room's win stars (bug report
  // #196), which Online/Rooms.cpp reports with room-back.
  std::array<u8, MAX_LOBBY_PLAYERS> session_wins{};
  // This player's cursor on an online stage select (the game's, SetLocalSssCursor).
  SssCursor local_sss_cursor;
  bool local_results = false;  // SetLocalResults
  // Ports (bits) that pick the next game's stage (GameSetup::DecideOutcome; a 1v1: the loser,
  // both after a draw), and why the next game cannot be set up (GameSetup::SetupError).
  u8 last_pickers = 0;
  u8 setup_error = 0;
  u16 last_stage = NO_STAGE;
  // The ports of the running match (a bit per in-game port), from the game's own match setup at
  // the barrier, which every peer compares; GekkoNet's handles follow them in port order.
  u32 match_ports = 0;
  // 3-4 player matches: the gone flags' guest address (0: the game's PPOM block was not found),
  // and the flags last written.
  bool gone_enabled = false;
  u32 gone_addr = 0;
  std::array<u8, MAX_LOBBY_PLAYERS> gone_written{};
  // The pause screen's quit in a 3-4 player match (the game's SESSION quitPorts/quitStays, rolled
  // back with the match; 0: the PPOM block was not found). local_quit_frame: the first session
  // frame whose state shows this player's quit (-1: none); quit_left: the session ended because
  // of it (LOCAL.quitLeft), until the next match or session.
  u32 quit_addr = 0;
  s64 local_quit_frame = -1;
  bool quit_left = false;
  // SESSION during a match (any size; 0: not found), for a quit that ended it for everyone
  // (SESSION_QUIT_BY, SESSION_QUIT_RUNBACK), read when the session ends on it.
  u32 session_addr = 0;
  // Host: the stages not drawn yet (Slippi's stage_pool, refilled from the match's list when empty).
  std::vector<u16> stage_pool;

  // Local barrier view (broadcast).
  bool at_s = false;
  bool applied = false;
  bool at_start = false;
  bool go = false;
  u64 setup_hash = 0;
  std::vector<u8> setup_key;  // the bytes of setup_hash (SetupKey), for the replay
  u32 setup_start = 0;        // the start frame setup_hash covers (StartFrame)
  // Start-of-match hotkeys (CountdownSlots): this player's held buttons when it reached the
  // barrier, and every port's countdown buttons (host: fixed once every player's is in; joiner:
  // the host's, copied with its sync block; replay: the file's).
  u16 hold = 0;
  std::array<u16, MAX_LOBBY_PLAYERS> holds{};
  bool holds_valid = false;
  // The game frames up to which the holds still count after the countdown (HoldsAfterCountdown;
  // 0 = they end with it), fixed by the host with them.
  u32 holds_until = 0;
  // Countdown input (CountdownInput below; bug report #696): the countdown also takes every
  // player's buttons as they press them, `cd_ahead` frames after they are sampled, from game
  // frame `cd_from` on. `cd_own`: this player's samples for frames cd_from..; `cd_agreed`: every
  // port's, as the host fixed them (host: from everyone's samples; joiner: the host's; replay: the
  // file's). Off (cd_on false) when a player's build lacks it, in sync tests, and in replays
  // without them.
  bool cd_on = false;
  u32 cd_ahead = 0;
  u32 cd_from = 0;
  std::vector<u16> cd_own;
  std::vector<std::array<u16, MAX_LOBBY_PLAYERS>> cd_agreed;
  Clock::time_point cd_sent_at{};
  size_t cd_sent_own = 0, cd_sent_agreed = 0;
  // Its waits on the host this match (CountdownWait), for the start barrier's log line.
  u32 cd_waits = 0;
  double cd_wait_ms = 0, cd_wait_ms_max = 0;
  // This player's input delay for the current game, picked when its GekkoNet session is created
  // and changed mid-game by the player's setting (ApplyLiveDelay).
  int input_delay = DEFAULT_INPUT_DELAY;
  // The round trip this player's delay was picked from when the game's GekkoNet session was
  // created: a change of profile mid-game picks it again from the same round trip.
  double delay_rtt = -1;
  // The last change of the setting this session took (s_live_delay's sequence number).
  u32 live_delay_seq = 0;
  SyncBlock sync;  // host: the values the joiner copies
  std::vector<std::vector<std::string>> task_order;
  bool did_frame0 = false;
  int barrier_host = -1;  // the host's port when the barrier started
  Clock::time_point barrier_since{};
  std::optional<Clock::time_point> start_at;
  // Joiner: when it leaves the barrier for the countdown (RTT/2 after it applied the host's
  // values, when the host hears that it did), so both countdowns start together.
  std::optional<Clock::time_point> countdown_at;

  // GekkoNet.
  GekkoSession* gekko = nullptr;
  GekkoNetAdapter adapter{};
  bool gekko_started = false;
  // The GekkoNet update that saw the peer synced (during the countdown or at the start barrier)
  // may already return frame 0's events; they are kept here for the first RunFrame.
  bool ops_prefetched = false;
  PendingOps prefetched_ops;
  // During the countdown the handshake's frame 0 save is held back until the start barrier,
  // where the region set is in place: ProcessGekkoUpdate only records it.
  bool defer_initial_save = false;
  bool initial_save_deferred = false;
  unsigned int* deferred_initial_checksum = nullptr;
  int deferred_initial_frame = -1;
  // Start-of-match time sync (HardTimeSync): the last session frame it checked; the last frame
  // StartTelemetry logged.
  s64 last_hard_sync_frame = -1;
  s64 last_start_log_frame = -1;
  int num_players = 0;
  std::array<int, 4> handle_port{-1, -1, -1, -1};  // gekko handle -> in-game port
  std::vector<int> local_handles;
  int remote_handle = -1;  // the first remote player's (the ping line)
  // The local controller port the local player uses this game (fixed in CreateGekko).
  int local_pad = 0;
  Clock::time_point local_sampled_at{};  // the local input's controller read (CaptureLocalInputs)
  bool local_decoded = false;  // ... the host decode of that read (else the pad thread's pass)
  // Input trace (Rollback::InputTrace): GekkoNet's confirmed frame at the last update, and the
  // last pass run (its frame and that confirmed frame): the picture the next displayed pass shows.
  s64 trace_confirmed = -1;
  s64 trace_last_pass_frame = -1;
  s64 trace_last_pass_confirmed = -1;
  s64 test_hitch_frame = -1;  // PPR_GPRB_TEST_HITCH's last hitch
  // Early local input for a Wii controller (a GameCube controller has the host decode). The pass of
  // the pad thread that the next loop top's CaptureLocalInputs would take is made on most frames
  // just after the loop top before it, so its pad waited a field for nothing. It is handed to
  // GekkoNet as soon as it is made (OnPadPass), for the frame that loop top would give it, and
  // sent at once; GekkoNet's delay is one less (GekkoDelayFor), so the loop top's own add, kept as
  // the fallback and the check, gives the same frame. The loop top's GekkoBatch is held open until
  // that send, so a frame stays one datagram. PPR_GPRB_EARLY_INPUT=0: never.
  bool early_input = false;
  // The local player's Wii controller is decoded on the host at the loop top (WiiHostDecodeRead),
  // as a GameCube controller is: no early input then, and the read after a rollback is its own.
  bool wii_decode = false;
  bool ei_batch_held = false;
  std::optional<Clock::time_point> ei_loop_due;  // the last loop top's due time
  int ei_loop_frame = -1;                        // the GekkoNet frame that loop top advanced
  struct EiFrame
  {
    int frame = -1;
    Clock::time_point read{};  // the pass that made the pad
    Clock::time_point sent{};
    bool early = false;
    bool checked = false;
    std::array<u8, INPUT_SIZE> in{};
  };
  std::array<EiFrame, 64> ei_frames{};
  struct EiStats
  {
    u64 early = 0, fallback = 0, mismatch = 0, dup = 0, skipped = 0, used = 0;
    double lat_sum = 0, lead_sum = 0;
  } ei, ei_window;
  std::vector<double> ei_lat, ei_lead;  // this window's
  // A frame whose paced sleep ended early for a rollback (PacedSleepLead) came to its loop top that
  // much early, and so did the SI read its local input would be made of: a frame with a rollback
  // read its controller up to ~15 ms before its due time, the next frame on time, so a held button
  // was seen a frame longer or shorter (test_diag_bug70 rtt130: 84.5% of the frames one sample
  // after the last, 99.6% without the early wake). Such a frame's local GameCube controller is read
  // again after the re-runs, at that SI read's due time (TakeDeferredLocalInput, 99.4-99.6%), and
  // goes to GekkoNet then, for the frame the loop top would have given it; the loop top's
  // GekkoBatch is held open until then. The loop top's own read stays for when that cannot be
  // made. PPR_GPRB_DEFERRED_LOCAL_READ=0: never.
  bool local_deferred = false;
  int local_deferred_target = -1;                  // its GekkoNet frame
  std::array<u8, INPUT_SIZE> local_deferred_in{};  // the loop top's read

  // Per-frame CPU-thread state.
  PendingOps ops;
  // Pads and controller code seen by the game on each unconfirmed frame.
  struct PlayedInput
  {
    s64 frame = -1;
    PadSlots slots{};
    InputEquivalence::Reader reader;
  };
  std::array<PlayedInput, MAX_ROLLBACK_FRAMES + 1> played{};
  bool check_inputs = false;
  u64 frames_skipped = 0;
  int iteration = 0;
  bool resim_pass = false;
  // The running game presents at the frame's end and paces at the loop top (FrameEndPresent).
  bool frame_end = false;
  // This loop top's pacing wait was the engine's (Engine::PaceLoopTop): the local controller is read
  // again after it.
  bool paced_at_loop_top = false;
  bool spinning = false;  // this pass through the loop runs no game logic
  // The main loop watchdog (OnField): the emulated time of the game's last loop top, and the
  // reports since then.
  u64 loop_top_ticks = 0;
  int loop_stall_reports = 0;
  struct QueuedSave
  {
    bool pending = false;
    s64 frame = 0;
    unsigned int* checksum = nullptr;
  } queued_save;
  s64 current_frame = -1;
  std::array<u8, 4 * INPUT_SIZE> local_inputs{};
  double speed_factor = 1.0;
  u32 last_timesync_frame = UINT32_MAX;
  // Following a peer that cannot keep full speed (UpdatePeerFollow): whether it is on, this peer's
  // speed while it is, the gap, frame and time at the last time sync, and the peer's frame rate.
  bool following = false;
  double follow_speed = 1.0;
  double follow_prev_gap = 0;
  s64 follow_prev_frame = -1;
  u64 follow_prev_own_late = 0;
  int follow_release = 0;  // time syncs in a row that saw the peer at full speed
  Clock::time_point follow_t{};
  double peer_fps = 0;
  u64 own_late = 0;  // displayed frames late without a rollback before them (this PC's own speed)
  // This PC missed its own schedule on most frames of the last time sync (sent to the peers).
  bool behind = false;
  // "Falling behind" (UpdateSlowNotice): the last check of this PC's own speed, the checks in a
  // row that found it slow, its frame rate once it is (0: not; sent to the peers), and whether
  // this match showed the notice.
  s64 slow_check_frame = -1;
  u64 slow_check_own_late = 0;
  Clock::time_point slow_check_t{};
  int slow_checks = 0;
  double slow_fps = 0;
  bool slow_shown = false;
  // Ranked's match quality (UpdateMatchQuality, SetQualityAbort): the current interval's first
  // frame and its time, the round trips sampled in it, and the game's debt so far.
  s64 quality_frame = -1;
  Clock::time_point quality_t{};
  double quality_ping_sum = 0;
  int quality_pings = 0;
  int quality_debt = 0;
  // Where the debt since it was last 0 came from (PeerData::IntervalCause), and this PC's own late
  // frames at the interval's start (its "behind" test over the interval).
  std::array<int, PeerData::QUALITY_CAUSES> quality_cause_debt{};
  u64 quality_own_late = 0;
  // Slippi's frame advance (UpdateTimeSync): catch-up frames left in this batch, whether a batch
  // runs, and whether the frame running now / the previous displayed frame was one (its throttle
  // point is a frame early on purpose, not late).
  int frames_to_advance = 0;
  bool advancing = false;
  s64 last_advance_frame = -1;
  bool advanced_this_frame = false, prev_frame_advanced = false;
  s64 next_ping_display_frame = PING_DISPLAY_INTERVAL;
  u32 last_game_frame = 0;

  // Region set of the running match.
  std::vector<Range> ranges;
  u64 region_bytes = 0;

  // Stats.
  u64 rollbacks = 0, max_rollback = 0, frames_resimulated = 0, stall_polls = 0, desyncs = 0;
  // Saves whose snapshot was skipped: no rollback could load them (NeedsSnapshot); the ones skipped
  // since the last snapshot; whether the newest frame's was skipped; the skipped snapshots a load
  // took after all (expected 0); loads that found no slot for their frame.
  u64 snapshots_skipped = 0;
  int snapshots_skipped_in_row = 0;
  bool newest_snapshot_skipped = false;
  u64 snapshots_taken_late = 0;
  u64 loads_without_slot = 0;
  s64 last_desync_frame = -1;
  u64 region_mismatches = 0;
  std::vector<std::string> region_mismatch_log;
  u64 frames = 0;
  float frames_ahead = 0;
  Clock::time_point running_since{};
  // Network telemetry (NetStatsOnDisplayedFrame): one window of NET_STATS_WINDOW displayed frames,
  // logged and folded into the session totals.
  struct NetStats
  {
    u64 frames = 0, rollbacks = 0, resim = 0, max_depth = 0;
    u64 bursts = 0;  // rollback bursts (a load and its re-run)
    double burst_ms = 0, burst_ms_max = 0;
    // Displayed frames that ran over their schedule by more than LATE_MS (the screen sees them
    // late), and those of them that followed a rollback.
    u64 late = 0, late_after_rollback = 0;
    double late_ms_max = 0;
    u64 stalls = 0;  // updates with no frame to run (waited for the peer)
    // Paced sleeps that ended early (PacedSleepLead): before a rollback, and their lead; and
    // those after which the loop top did not roll back.
    u64 prepaid = 0, lead_unused = 0;
    double prepaid_lead_ms = 0;
    u64 advances = 0;  // catch-up frames (UpdateTimeSync)
    u64 followed = 0;  // frames run at the speed of a peer that cannot keep full speed
    double peer_fps_sum = 0;  // the peer's frame rate over the followed frames
    double wall_ms = 0;  // wall-clock time of the window (its frames per second: the game's speed)
    double stall_ms = 0, stall_ms_max = 0;
    double ahead_sum = 0, ahead_min = 1e9, ahead_max = -1e9;
    double speed_min = 1e9, speed_max = -1e9;
    double pad_age_sum = 0, pad_age_max = 0;
    u64 pad_age_n = 0;
    u64 loop_top_reads = 0;  // a frame-end game's local reads after the loop top's wait
    HostPadReadStats pad_reads;  // the SI's reads of the host controllers (ReadHostPad)
    Rollback::PresentStats::Cadence cadence;  // presents, and hitches on a 59.94 Hz screen
  };
  NetStats net_window, net_total;
  // GekkoNet's average ping and jitter of each closed window (its worst link), summed over the
  // game: the game's speed report (EndReplay's perf).
  double ping_sum = 0, jitter_sum = 0;
  u32 ping_windows = 0;
  s64 net_window_first = -1;
  Clock::time_point net_window_t0{};
  bool prev_frame_rolled_back = false;
  Clock::time_point burst_t0{};
  bool burst_open = false;
  double burst_ms_per_frame = BURST_MS_PER_FRAME_START;  // PacedSleepLead's estimate
  double paced_lead_ms = 0;  // the lead of the paced sleep before the next displayed frame
  // Frame cost profile (Rollback::FrameProfile, docs/gameplay-rollback-status.md "Frame cost
  // profile"): where re-run and presented passes spend their wall-clock time. A pass runs from
  // the end of its loop top (RunFrame) to the next loop top.
  struct PassCost
  {
    u64 passes = 0;
    u64 guest_ns = 0;     // the pass: the game's frame
    u64 save_ns = 0;      // the snapshot after it, with its checksum (the next loop top)
    u64 loop_top_ns = 0;  // the loop top before it, without loads and saves (presented passes:
                          // GekkoNet, the network, waits for the peer, time sync)
    Rollback::FrameProfile::Counters c;  // during the pass
    u64 event_passes = 0;  // passes whose CoreTiming events were timed (c.event_ns, c.events)
  };
  struct FrameCost
  {
    PassCost resim, shown;
    u64 loads = 0, load_ns = 0;
  };
  FrameCost cost_window, cost_total;
  s64 cost_window_first = -1;
  bool cost_pass_open = false;
  bool cost_pass_resim = false;  // the pass open, or the last one closed
  bool cost_pass_events = false;  // the pass open times its CoreTiming events
  u64 cost_pass_serial = 0;
  Clock::time_point cost_pass_t0{};
  Clock::time_point cost_loop_top_t0{};
  u64 cost_loop_top_excl_ns = 0;  // loads and saves in the current loop top
  Rollback::FrameProfile::Counters cost_pass_c0;
  std::vector<FrameRecord> history = std::vector<FrameRecord>(CHECKSUM_HISTORY);
  std::vector<FrameRecord> first_runs = std::vector<FrameRecord>(64);
  std::vector<std::string> desync_log;
  // Sync test: per-frame region chunk hashes of the first run (ring) for localizing mismatches.
  std::map<s64, std::vector<u64>> region_chunks;
  u32 end_game_frame = 0;
  std::string end_reason;
  s64 game_set_frame = -1;  // first session frame that showed game set or a quit (-1: none)
  bool game_set_quit = false;  // that frame showed a pause-screen quit (no winner)
  // That frame's inputs from every player were final (GekkoNet confirmed them) while everyone was
  // still in: no rollback can undo the game set, so a peer that leaves before the session's end
  // frame no longer takes the result away (bug report #267).
  bool game_set_final = false;
  // A tie at game set goes on to sudden death in the same match (SuddenDeathFollows). sd_tie_frame:
  // the tie's game set (-1: none; a rollback can undo it). sd_stage, once that frame is final
  // (END_AFTER_GAME_SET after it, as a game set's end): 1 while the scene still shows the tie's
  // game set (Brawl rebuilds the stage and the fighters after ~2 s), 2 once the frame where it no
  // longer does (sd_clear_frame) is final too: the sudden death runs, and its own game set ends
  // the match (Brawl plays one sudden death, it does not ask again).
  s64 sd_tie_frame = -1;
  s64 sd_clear_frame = -1;
  // The time-out game set the session decided without a sudden death (logged once).
  s64 timeout_decided_frame = -1;
  int sd_stage = 0;
  // Set when a network session ends inside the match scene (game set): the next match is armed
  // only after the scene was left, so the old match's last frames are not taken for a new one.
  bool await_scene_exit = false;
  // Host: its init block for this match, sent until the next match (see InitBlock).
  std::vector<u8> init_block;
  s64 init_match = -1;
  std::optional<u8> init_marks;  // and its MatchMarks
  u64 sound_allocs = 0, resim_sound_allocs = 0, suppressed_sound_allocs = 0;
  // Sound bookkeeping (dedupe_resim_sounds, Slippi-style). Every sound a pass starts is recorded
  // with the game's SoundHandle it was attached to. A frame's list is the one of its newest run,
  // indexed by frame % size (snd_tag says which frame a slot holds). When a frame runs again:
  // - a sound the earlier run started (same id) and that is still playing is not started again;
  //   the game's handle is attached to it (re-attach), so the game can still stop or change it;
  // - a sound only the corrected run starts plays;
  // - a sound the earlier run started and the corrected run does not is stopped (at the next
  //   loop top, through a guest call of its Stop).
  struct SndEntry
  {
    u32 id = 0;
    u32 sound = 0;   // nw4r::snd::detail::BasicSound*
    u32 handle = 0;  // nw4r::snd::SoundHandle* of the game object
    u64 gen = 0;     // which allocation of that sound object (pool objects are reused)
    bool stream = false;  // a song (SoundIsStream): never stopped as mispredicted
  };
  std::array<std::vector<SndEntry>, 64> snd_played;
  std::array<s64, 64> snd_tag{};
  std::vector<SndEntry> snd_remaining;  // this pass: earlier runs' sounds not yet matched
  std::vector<SndEntry> snd_new;        // this pass: the sounds it started or re-attached
  bool snd_pass_open = false;
  s64 snd_frame = -1;                   // the frame this pass simulates
  s64 snd_max_frame = -1;               // the newest frame simulated so far
  bool snd_first_run = true;
  // The pass that runs now, for the audio clock's pause (CoreTimingManager::SetRollbackAudioWaits).
  s64 audio_pass_start = 0;
  bool audio_pass_resim = false;
  std::map<u32, u64> snd_gen;  // sound object -> allocation count
  // A replay's keyframes: the sounds allocated when each was taken ({sound object, sound id}). A
  // seek stops the sounds playing that the state it puts back does not have (bug report #225).
  std::map<s64, std::vector<std::pair<u32, u32>>> snd_at_key;
  // The item tunes (Hammer, Golden Hammer, Super Star) and the Final Smash songs, as sndSystem
  // keeps them, before each recent frame's newest run (ReadTunes) and at each keyframe.
  struct TuneState
  {
    s64 frame = -1;
    std::array<u32, 9> globals{};  // TUNE_GLOBALS
    std::array<std::array<u32, 7>, 32> entries{};  // the handle table, without the handles
  };
  std::array<TuneState, 64> tunes;
  std::map<s64, TuneState> tunes_at_key;
  bool tune_restored = false;  // RestoreTunes changed something: SettleTunes has to look
  u32 tune_undone = 0xFFFFFFFF;  // the tune whose stop (or pause for another tune) it undid
  u32 tune_restarting = 0;     // the table handle a guest call starts a tune on (SettleTunes)
  u64 tune_restores = 0, tune_restarts = 0;
  // A replay's keyframes: the song that played when each was taken (CurrentSong), and the one a
  // seek has to start again (RunSoundStops).
  std::map<s64, u32> song_at_key;
  u32 song_to_start = 0xFFFFFFFF;
  u32 snd_reattach = 0;        // the sound the current detail_SetupSound re-attaches
  u64 snd_reattach_gen = 0;
  u32 snd_player = 0;          // SoundArchivePlayer (from detail_SetupSound)
  std::deque<SndEntry> snd_to_stop;
  u64 sound_reattached = 0, sound_reattach_gone = 0, sound_stopped = 0, sound_stop_gone = 0;
  std::array<u64, 3> snd_gone_why{};  // diagnostics: reallocated, other id, not allocated
  u64 sound_moved = 0;               // re-attached from another handle (playSE table slots)
  u64 sound_stops_ignored = 0;       // stops of sounds the resimulated timeline has not started
  u64 sound_stops_for_slot = 0;      // of those, let through: the allocator needed the slot
  // The mtRand calls of each recent frame's newest pass (OnRngCall), written to the log when a
  // desync is seen (LogRngCalls): which code drew how many numbers, so that the diverging
  // machine's own log names the call that one machine made and the other did not.
  struct RngCall
  {
    u32 rng = 0;    // the generator (g_mtRand, g_mtRandOther, ...)
    u32 state = 0;  // its seed before the call
    std::array<u32, 6> callers{};  // [0] is randi/randf's (mtRand::generate's LR), then up the stack
  };
  struct RngFrame
  {
    s64 frame = -1;
    u64 pass = 0;
    bool first_run = false;
    u32 count = 0;  // calls in the pass (more than the array holds: the rest are counted only)
    std::array<RngCall, 48> calls{};
  };
  std::array<RngFrame, 64> rng_frames{};
  bool rng_logged = false;  // the calls were logged for this match's first desync
  // This machine's parts and rng calls of the desync frame went to the peers (SendDesync), and a
  // peer's were logged beside ours (LogPeerDesync): once a match each. Each machine logs only its
  // own calls, so without them the log of the machine that kept to the inputs could not tell what
  // the other one computed (bug report #192).
  bool desync_parts_sent = false;
  bool peer_desync_logged = false;
  // A guest call (BasicSound::Stop) made from the loop top: the registers to restore when it
  // returns there.
  bool gcall_active = false;
  using GuestRegs = BrawlOnline::GuestRegs;
  GuestRegs gcall_saved;
  // Waiting for the file IO and sound loader threads at the loop top (RunIoWait): the registers
  // to restore, and counters (loop tops that waited, of them for a sound load, retraces waited).
  bool io_wait_active = false;
  bool io_wait_update = false;  // the next guest call is the manager's update (else a retrace)
  bool io_wait_sound = false;   // this wait saw a sound group load pending
  bool io_wait_strm = false;    // this wait saw a music stream being prepared
  bool strm_wait_off = false;   // a stream never got prepared: no more waits for streams
  int io_wait_n = 0;
  GuestRegs io_saved;
  u64 io_waits = 0, sound_waits = 0, io_wait_retraces = 0, io_wait_timeouts = 0;
  // The waits' wall-clock time (unthrottled, CoreTimingManager::SetRollbackLoadWait).
  Clock::time_point io_wait_t0{};
  double io_wait_ms = 0, io_wait_ms_max = 0;
  // Diagnostics (PPR_GPRB_FORCE_FINAL): ports still to be given their Final Smash before the match
  // starts under rollback, and whether a guest call for it is running.
  u32 force_final_todo = 0;
  bool force_final_inited = false;  // read for the coming match (reset when a match starts)
  bool force_final_active = false;
  GuestRegs force_final_saved;
  // Diagnostics (PPR_GPRB_FORCE_FINAL_AT): Final Smashes given in the match, before a session
  // frame's pass, in every pass of that frame or only in its first run.
  struct ForceFinalAt
  {
    s64 frame;
    u32 port;
    bool first_only;
  };
  std::vector<ForceFinalAt> force_final_at;
  bool force_final_at_active = false;  // a guest call for the coming pass is running
  bool force_final_at_reenter = false;  // RunFrame comes back for the same pass after the call
  GuestRegs force_final_at_saved;
  u64 pass_serial = 0;  // counts session passes (diagnostics)
  u64 mispredicted_passes = 0;  // misprediction sync test: first runs given a wrong input
  // Network sessions (input suggestions' measurements): each frame's first re-run against its first run, the
  // one the screen showed: frames compared, frames whose fighters' action differed, whose position
  // moved more than half a unit, and the position moves (sum, largest), in stage units.
  struct Pops
  {
    u64 compared = 0;
    u64 action = 0;
    u64 moved = 0;
    double move_sum = 0;
    double move_max = 0;
  } pops;
  // Pass log (PPR_GPRB_PASS_LOG=path): every GekkoNet update's load and passes, for replays.
  FILE* pass_log = nullptr;
  int last_load_back = 0;
  bool last_initial_save = false;
  // Replay (SyncTestOptions::replay_path).
  FILE* replay = nullptr;
  bool replay_started = false;

  // Playback (Mode::Playback): the replay, the next frame to play, the first frame whose
  // checksum differed from the file's (-1: none), and how the recorded game ended.
  struct Playback
  {
    std::shared_ptr<const Replay::File> file;
    u32 start_frame = DEFAULT_START_FRAME;
    u32 match_index = 0;
    u32 seed = 0;
    std::vector<u8> init;
    std::optional<u8> item_marks;  // MatchMarks (SETP "item_marks"); none before 2026-12-31
    // A file without them whose match may have the Dragoon here (ItemMarksDiffer): not yet known
    // whether it had it for its players. The frames of a clip rendered to video checked up to
    // before it is recorded (CheckItemMarks; -1 not now, or none).
    bool marks_unknown = false;
    s64 marks_check_to = -1, marks_checked = -1;
    s64 clip_lead = 0;  // that clip is recorded from this many frames after its start
    // Played again without it from the first frame: due at the next loop top, done, and the frame
    // the first try came apart at.
    bool marks_restart = false, marks_without = false;
    s64 marks_frame = -1;
    u32 dragoon_flags = 0, dragoon_time = 0;  // the item manager's, as the match started with them
    std::vector<u8> setup_key;
    u32 ports = 0;
    int local_slot = 0;
    SyncBlock sync;
    std::vector<std::vector<std::string>> tasks;
    bool sync_task_order = true;
    // The file's Replay::SIM_VERSION: one before SIM_VERSION_FRAME_END plays as it was recorded,
    // without the frame-end present (FrameEndPresent).
    u32 sim = Replay::SIM_VERSION;
    std::vector<u8> session;
    std::array<u16, MAX_LOBBY_PLAYERS> holds{};  // the countdown's buttons (SETP "holds")
    std::array<std::string, MAX_LOBBY_PLAYERS> skins{};  // the players' skins (the setup's "sk")
    u32 song = 0;                // the song of the player who recorded it (SETP "song"), 0 unknown
    std::optional<OfflineMatch::Setup> offline;  // an offline game's own match setup (SETP "offline")
    // The countdown's live buttons per port from game frame cd_from on (SETP "cd"; none: off).
    u32 cd_from = 0;
    std::vector<std::array<u16, MAX_LOBBY_PLAYERS>> cd;
    std::string end_method;
    s64 final_frame = -1;
    // The file has a checksum only for the frames f with (f + 1) divisible by this (SETP "sums_every": a Wii
    // makes no others, a quarter of a millisecond each).
    s64 sums_every = 1;
    bool play_anyway = false;
    // A made-up match (ArmPlayback's `preview`): nothing compared with or taken from a recording.
    bool preview = false;
    // ArmPlayback's `preview_loop` (-1: none): the file's inputs go on again from that index.
    s64 loop_from = -1;
    // At the console's speed / its first frame shown (PreviewLoopTop).
    bool preview_paced = false;
    bool preview_shown = false;
    // A pick being swapped in while the picture is held (PreviewSwapStart): 1 unthrottled until the
    // new fighter stands, 2 at the console's speed until it shows; and the frame that began it.
    int preview_swap = 0;
    s64 preview_swap_at = 0;
    s64 preview_swap_paced = 0;  // (its frames at the console's speed)
    // A room's game watched from the room CSS (ArmPlayback's `room_watch`, Online/RoomWatch.h):
    // the game leaves the room CSS for its match and comes back to it.
    bool room_watch = false;
    u32 serial = 0;  // bumped for every replay armed (the game starts each one once)
    size_t next = 0;
    s64 desync_frame = -1;
    std::string desync_text;
    u64 frames_checked = 0;
    bool started = false;   // its match started (the barrier passed)
    bool finished = false;  // its last frame ran
    // After its last frame, the end the live game showed: DISCONNECTED, DESYNC DETECTED, or the
    // end of a 3-4 player match this player quit (LOCAL).
    bool end_disconnected = false;
    bool end_desynced = false;
    bool end_quit_left = false;
    // StopPlayback with the game in (or on its way into) its match: the session ends at the next
    // loop top and the game leaves the match as after this player's quit of a 3-4 player match
    // (end_quit_left), straight to the CSS; the next replay arms once it is out (PlaybackStopping).
    bool stopped = false;
    std::string error;
    // Controls (PlaybackControl): paused at the loop top, frames to run before pausing again, a
    // seek's target (the frame to show; -1 none), the frames before which passes run unpresented
    // (a seek's fast-forward), the speed, and whether to hold at the last frame (the last replay
    // of what was asked) instead of ending the match.
    bool paused = false;
    int step = 0;
    s64 seek_to = -1;
    s64 ff_until = -1;
    double speed = 1.0;
    bool hold_at_end = false;
    bool at_end = false;
    // A highlight's frames (SetPlaybackClip): paused once frame clip_end has run (-1: none);
    // clip_ff while the fast-forward to its start runs. clip_record: rendered to video
    // (ClipRecorder.h), its segment open while clip_recording.
    s64 clip_start = -1;
    s64 clip_end = -1;
    bool clip_done = false;
    // Its end pauses when playing gets there: set by StartClip and a seek within the clip, cleared
    // once it is passed (paused there, stepped past) or a seek goes outside it.
    bool clip_armed = false;
    // The overlay's clip mode (SetPlaybackStop): its end, set by any seek to before it (-1: none).
    s64 stop_end = -1;
    bool stop_armed = false;
    bool clip_ff = false;
    // A replay's long seek forward (past the frames played, so no keyframe near it): its
    // fast-forward is shown and muted as a highlight's is (2026-10-24: skimming through a
    // replay had frozen until the seek was done, with no fast-forward shown).
    bool seek_ff = false;
    bool clip_record = false;
    bool clip_recording = false;
    // The game never came back from a frame while clips were rendered (RenderedGameHung): nothing
    // more of this match can be played.
    bool hung = false;
    // The highlights marked on the seek bar (SetPlaybackMarks), and the clicks on them: how many,
    // and the queue item of the last one.
    std::vector<PlaybackMark> marks;
    u64 mark_picks = 0;
    size_t mark_pick = 0;
    // For the overlay: who played (INFO), the mode and game.
    std::array<std::string, MAX_LOBBY_PLAYERS> names{};
    std::array<u8, MAX_LOBBY_PLAYERS> chars{};
    std::string title;
    // Spectating (ArmPlayback's `live`, docs/design/spectating.md §6.2): the file grows
    // (`live_file` is `file`, writable under s.mutex: ExtendPlayback); the catch-up to the live
    // edge, its rate (frames run, since when), the wait for frames, the speed nudge that keeps the
    // buffer, and the overlay's banner.
    std::shared_ptr<Replay::File> live_file;
    bool live = false;
    bool catch_up_at_start = false;  // ArmPlayback's `catch_up`
    bool join_catch_up = false;      // ... and the barrier started that catch-up
    bool catch_up = false;
    // The catch-up a spectator starts with runs muted, as does a seek's fast-forward made during
    // it, until normal play (a click on the game plays at once): the game's sound is silenced
    // meanwhile and comes back from the user's settings after (PlaybackMute). Any other
    // forward run of a live playback is muted while it runs (bug report #309).
    bool joining = false;
    bool muted = false;
    s64 catch_frames = 0;
    Clock::time_point catch_since{};
    double catch_rate = 0;
    s64 catch_from = -1;  // the frame it started from (the overlay's percentage)
    bool buffering = false;
    double nudge = 1.0;
    std::string banner;
    bool cut = false;  // the rest of the live game won't come
    // PlaybackControl calls (any of them cancels a spectated game's close countdown).
    u32 controls = 0;
  } pb;
  // Keyframes for seeking (ReplayKeyframes.h), from the replay's first frame on.
  std::unique_ptr<Replay::Keyframes> pb_keys = std::make_unique<Replay::Keyframes>();

  // Diagnostics: region-set samples (ConfigureSamples).
  u32 sample_every = 0;
  std::vector<std::pair<u32, u32>> sample_watch;
  std::map<s64, std::vector<u64>> sample_chunks;
  std::map<s64, std::vector<u8>> sample_bytes;
  std::vector<Range> sample_ranges;  // the region set the samples were taken over
};

State s;

s64 SteadyNs()
{
  return std::chrono::duration_cast<std::chrono::nanoseconds>(Clock::now().time_since_epoch())
      .count();
}

// Where the CPU thread is, for Status() and the loop watch.
void SetWhere(const char* where)
{
  s.cpu_where = where;
  s.watch_where_ns.store(SteadyNs(), std::memory_order_relaxed);
}

// The CPU thread polled or updated GekkoNet (the loop watch says how long ago).
void NoteGekkoPoll()
{
  s.watch_gekko_ns.store(SteadyNs(), std::memory_order_relaxed);
}

// LinkHealth (GetLinkHealth): written on the CPU thread, read by the spectate uploader.
std::atomic<bool> s_health_running{false};
// An offline match being recorded (OfflineLoopTop). Apart from State: to everything else no session
// runs, and the match plays as it does without a recording. Under s.mutex.
enum class OfflinePhase
{
  Idle,       // no match
  Seeded,     // the match loads, its RNGs seeded
  Countdown,  // its first frames, up to the recording's first
  Running,    // recorded
  Over,       // ended, or not one to record: until the game leaves the match
};
struct OfflineRun
{
  std::atomic<OfflinePhase> phase{OfflinePhase::Idle};
  bool special = false;  // Special Versus (sqSpMelee)
  u32 seed = 0;
  std::vector<u8> init;
  std::optional<u8> marks;
  std::vector<u8> setup_key;
  SyncBlock sync;
  std::vector<std::vector<std::string>> tasks;
  OfflineMatch::Setup setup;
  u32 ports = 0;  // every fighter's, and the players' among them
  u32 humans = 0;
  u32 row_frame = 0;  // the game frame of the countdown's last row
  s64 next = 0;       // the frame that runs next
  s64 game_set_frame = -1;
  bool game_set_quit = false;
  // A sudden death, as RunFrame follows one.
  s64 tie_frame = -1, clear_frame = -1;
  int sd_stage = 0;
};
OfflineRun s_off;

// A 2v2 party's pair room's match was set up and the game may still be in its scene
// (ConnectOptions::pair_room): set by its match start, cleared once the game is out of the match
// scene. A session connecting meanwhile waits for that (await_scene_exit).
std::atomic<bool> s_pair_scene{false};
std::atomic<u64> s_health_late{0};
std::atomic<double> s_health_rollback{0};
std::atomic<double> s_health_ping{-1};
// The rollback depth's running average (CPU thread only): about 2 s at 60 frames a second.
double s_rollback_ema = 0;
constexpr double ROLLBACK_EMA_ALPHA = 1.0 / 120;

std::string NetStatsLine(const State::NetStats& w);
void LogEarlyInputWindow();
void CloseNetWindowClock();
void NetStatsFold(State::NetStats& t, const State::NetStats& w);
void LogPerfVerdict(const State::NetStats& t);
void LogSuggestStats();
}  // namespace

bool InMatchPhase();
void EndReplay(Core::System& system, const std::string& reason, const GameResult* result);

namespace
{
bool Twos();
void KeepPortType(u8* rec, int port);  // below, with the countdown's holds
void HoldsAfterCountdown(u8* rec, int port, s64 frame);
void CountdownInputAfter(PadSlots* slots, s64 frame);
bool HandleCountdownInput(int slot, const picojson::object& o);
void CountdownInputReset();
// Sound bookkeeping (defined with OnSoundAlloc below).
bool RunSoundStops(const Core::CPUThreadGuard& guard);
u32 CurrentSong(const Core::CPUThreadGuard& guard);
bool DedupeSounds();
std::optional<State::TuneState> ReadTunes(Core::System& system, s64 frame);
void RestoreTunes(Core::System& system, const State::TuneState& then);
void StopOtherTunes(Core::System& system, const State::TuneState& then);
void CommitSoundPass();
std::vector<std::pair<u32, u32>> AllocatedSounds(const Core::CPUThreadGuard& guard);
bool PauseResimAudio();
// File loads in a match (defined with RunSoundStops below).
bool RunIoWait(const Core::CPUThreadGuard& guard);
bool LoadWaitUnthrottled();
bool RunForceFinal(const Core::CPUThreadGuard& guard);
bool RunForceFinalAt(const Core::CPUThreadGuard& guard, s64 frame, bool first_run);
void SaveGuestRegs(State::GuestRegs* out);
void RestoreGuestRegs(const State::GuestRegs& in);

// ---------------------------------------------------------------------------------------------
// Guest helpers

Guest GuestOf(Core::System& system)
{
  return Guest(system.GetMemory());
}

void WriteU32(Core::System& system, u32 addr, u32 value)
{
  const u32 be = Common::swap32(value);
  system.GetMemory().CopyToEmu(addr, &be, 4);
}

// Brawl's screen setting (Options > Screen; at boot the game copies the Wii's aspect ratio, SYSCONF
// IPL.AR, into it): gmGlobalRecord (GameGlobal+0x24) menu data +0x810, byte +0x28 (0x9017BE78 on
// P+), 0xC0 with 16:9 and 0x00 with 4:3. The game frames its camera with it, and a screen KO places
// the fighter from the camera: peers with different settings desynced on every screen KO (prod
// 2026-10-12, docs/gameplay-rollback-status.md Phase 25). Every match is played with the value a
// fresh install has (16:9); how the picture is shown (Dolphin's aspect ratio, window, resolution)
// stays each player's. The camera itself (gfCameraManager, made at boot, which Options > Screen
// also sets at once) is set to 16:9 by the plugin's match setup (OnlineMatch::setupMatch).
constexpr u32 GG_RECORD = 0x24;
constexpr u32 RECORD_SCREEN = 0x810 + 0x28;
constexpr u8 SCREEN_BITS = 0xC0, SCREEN_WIDE = 0xC0;

void PinScreenSetting(Core::System& system)
{
  const Guest g(system.GetMemory());
  const auto gg = g.Ptr32(Addr::GAME_GLOBAL_PTR);
  const auto record = gg ? g.Ptr32(*gg + GG_RECORD) : std::nullopt;
  const u8* p = record ? g.Ptr(*record + RECORD_SCREEN, 1) : nullptr;
  if (!p)
  {
    WARN_LOG_FMT(BRAWLBACK, "gprb: no game record: the screen setting is left as it is");
    return;
  }
  const u8 was = *p;
  const u8 now = static_cast<u8>((was & ~SCREEN_BITS) | SCREEN_WIDE);
  if (now == was)
    return;
  system.GetMemory().CopyToEmu(*record + RECORD_SCREEN, &now, 1);
  INFO_LOG_FMT(BRAWLBACK, "gprb: screen setting {:02x} -> {:02x} (16:9) for the match", was, now);
}

constexpr u32 PAD_CONFIG_KEY_SIZE = 0xB9;

// The match's rules as the game applied them (OnlineMenu::applyRules, from SESSION's Rules):
// Brawl's set rule (GameGlobal+0x1C, the 16 bytes the plugin writes), and the rest of the match
// setup the rules reach: P+'s hazard switch (gmMeleeInitData+0x21 bit 0x20, gmGlobalModeMelee
// +0x29) and the item switch (gmMeleeInitData::m_itSwitch, +0x30..+0x40).
constexpr u32 GG_SET_RULE = 0x1C;
constexpr u32 SET_RULE_KEY_SIZE = 0x10;
// gmSetRule::m_handicap (P+'s STOCK CONTROL: 2 on) and gmPlayerInitData +0x26 (the handicap,
// u16; P+ reads it in tenths of a stock).
constexpr u32 SET_RULE_HANDICAP = 5;
constexpr u8 HANDICAP_STOCK_CONTROL = 2;
// gmSetRule +0xC: Brawl's DAMAGE GAUGE, P+'s INPUT ASSIST (SetupKey).
constexpr u32 SET_RULE_DAMAGE_GAUGE = 0xC;
constexpr u32 MM_PLAYER_HANDICAP = 0x26;
constexpr u32 MM_HAZARD = 0x29, MM_HAZARD_OFF = 0x20;
constexpr u32 MM_ITEM_SWITCH = 0x30, ITEM_SWITCH_SIZE = 0x10;

// P+'s Code Menu (pf/menu3/dnet.cmnu, loaded to 0x804E0000): its gameplay settings (auto
// L-cancelling, the hitstun and shield modifiers, Special Modes...) are read straight from its
// lines by P+'s codes, so every machine must have the same. Online the plugin writes every value
// line (its defaults, the session's auto L-cancel; online_menu.cpp codeMenuLines). The lines are
// found the way the plugin finds them (online_menu.cpp codeMenuNext): from the main page (the
// header's +4) the pages follow one another, a page is 0x14 bytes (its +0 a u32 under 0x10000)
// and then its lines, each as long as its +0 says (fudgepop's layout: +0 size u16, +2 type, +5
// text offset u16, +8 value, a selection's options pointer at +0x18; types 0-2 are the value
// lines). The walk ends at what is neither a page nor a line. A mod's menu is longer than P+'s
// (P+ 0x2520 bytes and 85 value lines; Cobalt and P+Ex 158), so nothing here goes by P+'s size;
// on P+ the walk gives the 85 lines a scan of those 0x2520 bytes gave, in the same order. The
// per-player Character Select lines are left out: P+ keeps the fighter being played in them.
constexpr u32 CODE_MENU = 0x804E0000, CODE_MENU_MAX = 0x10000, CODE_MENU_VALUE = 8,
              CODE_MENU_DEFAULT = 0x10;
constexpr u32 CODE_MENU_MAIN_PAGE = 4, CODE_MENU_PAGE_HEADER = 0x14;

struct CodeMenuLine
{
  u32 addr;
  std::string text;
};

// The value lines in the setup key's order.
std::vector<CodeMenuLine> CodeMenuValueLines(const Guest& g)
{
  std::vector<CodeMenuLine> out;
  const u8* m = g.Ptr(CODE_MENU, CODE_MENU_MAX);
  if (!m)
    return out;
  const auto u16_at = [m](u32 o) { return u32(m[o]) << 8 | m[o + 1]; };
  const auto u32_at = [m](u32 o) {
    return u32(m[o]) << 24 | u32(m[o + 1]) << 16 | u32(m[o + 2]) << 8 | m[o + 3];
  };
  const u32 end = CODE_MENU_MAX - 0x20;
  const u32 main_page = u32_at(CODE_MENU_MAIN_PAGE);
  if (main_page < CODE_MENU + 0x40 || main_page >= CODE_MENU + end || (main_page & 3))
    return out;
  u32 o = main_page - CODE_MENU;
  if (u16_at(o) != 0)
    return out;
  while (o < end)
  {
    if (u16_at(o) == 0)
      o += CODE_MENU_PAGE_HEADER;
    if (o >= end)
      break;
    const u8* l = m + o;
    const u32 size = u16_at(o);
    const u32 type = l[2], text = u32(l[5]) << 8 | l[6];
    if (size < 8 || (size & 3) || type > 8)
      break;
    const u32 at = o;
    o += size;
    if (type > 2 || size < 0x20 || size > 0x1000 || at + size > CODE_MENU_MAX)
      continue;
    if (text < 0x1C || text >= size)
      continue;
    const u32 options = u32_at(at + 0x18);
    if (type == 0 ? (options < CODE_MENU || options >= CODE_MENU + CODE_MENU_MAX) : text != 0x20)
      continue;
    const std::string_view t(reinterpret_cast<const char*>(l) + text, size - text);
    if (!std::isalpha(static_cast<unsigned char>(t[0])))
      continue;
    const size_t percent = t.find('%');
    if (percent == std::string_view::npos ||
        std::any_of(t.begin(), t.begin() + percent, [](char c) {
          return static_cast<unsigned char>(c) < 0x20 || static_cast<unsigned char>(c) >= 0x7F;
        }))
    {
      continue;
    }
    if (t.substr(0, percent).find("Character Select") != std::string_view::npos)
      continue;
    out.push_back({CODE_MENU + at, std::string(t.substr(0, percent))});
  }
  return out;
}

void AppendCodeMenuValues(const Guest& g, std::vector<u8>& key)
{
  for (const auto& line : CodeMenuValueLines(g))
  {
    // A line the game fills from this machine's own save (vBrawl's and Cobalt's Volume Ratio):
    // its place in the key kept, its value not compared.
    if (PeerData::CodeMenuLineIsLocal(line.text))
    {
      constexpr u32 v = PeerData::LOCAL_CODE_MENU_KEY_VALUE;
      for (int shift = 24; shift >= 0; shift -= 8)
        key.push_back(static_cast<u8>((v >> shift) & 0xFF));
    }
    // A line that only decides what follows the match (Autoskip Results Screen): its default.
    else if (PeerData::CodeMenuLineKeysDefault(line.text))
    {
      if (const u8* v = g.Ptr(line.addr + CODE_MENU_DEFAULT, 4))
        key.insert(key.end(), v, v + 4);
    }
    else if (const u8* v = g.Ptr(line.addr + CODE_MENU_VALUE, 4))
      key.insert(key.end(), v, v + 4);
  }
}

// P+'s slot colour lines (QuickLava's PlayerSlotColorChangers): one pointer per port to its line
// (online_menu.cpp slotColourLine).
constexpr u32 SLOT_COLOUR_LINES = 0x804E02F4;

// What playback does with each value line that differs from the recording's (PeerData).
std::vector<PeerData::ReplayCodeMenuLine> ReplayCodeMenuLines(const Guest& g,
                                                             const std::vector<CodeMenuLine>& lines)
{
  std::array<u32, MAX_LOBBY_PLAYERS> slot_colours{};
  for (u32 port = 0; port < MAX_LOBBY_PLAYERS; ++port)
    slot_colours[port] = g.Ptr32(SLOT_COLOUR_LINES + 4 * port).value_or(0);
  std::vector<PeerData::ReplayCodeMenuLine> out;
  for (const auto& line : lines)
  {
    const bool slot_colour =
        std::find(slot_colours.begin(), slot_colours.end(), line.addr) != slot_colours.end();
    out.push_back(PeerData::ClassifyReplayCodeMenuLine(line.text, slot_colour));
  }
  return out;
}

// P+'s special modes (docs/design/special-rules.md): with any of the set rule's Special Versus
// rows (+0x18..+0x1F) on, the rows, what Brawl's Special setup made of them for each player
// (start damage +0x22, HP +0x24, the flower / bunny / metal / clear flags +0x1B (but its rumble
// bit, 0x40, which is each machine's own setting) and +0x1C, size +0x3C, scale +0x40, gravity
// +0x48) and the match's speed (+0x50), and with All-Star P+'s roster tables. Only then, so
// that every other game's key is as before (replays compare it).
constexpr u32 SPECIAL_ROWS_AT = 0x18, SPECIAL_ROWS = 8, SPECIAL_OTHER = 7, OTHER_ALL_STAR = 2;
constexpr u32 ALL_STAR_TABLE = 0x80588000, ALL_STAR_SIZE = 4 * 0xA0;
constexpr u32 ALL_STAR_TABLE2 = 0x80588300, ALL_STAR_SIZE2 = 4 * 0x70;
// P+'s special codes ("Reflect is Bunny", a branch in sqSpMelee; the plugin's Build::pplusSpecial):
// a build without them (vBrawl) plays Brawl's own Special Brawl, whose OTHER 2 is the Angled camera.
constexpr u32 PPLUS_SPECIAL_HOOK = 0x806DF23C;
void AppendSpecialModes(const Guest& g, u32 game_global, const u8* mm, std::vector<u8>& key)
{
  const auto rule = g.Ptr32(game_global + GG_SET_RULE);
  const u8* r = rule ? g.Ptr(*rule + SPECIAL_ROWS_AT, SPECIAL_ROWS) : nullptr;
  if (!r || std::all_of(r, r + SPECIAL_ROWS, [](u8 b) { return b == 0; }))
    return;
  key.insert(key.end(), r, r + SPECIAL_ROWS);
  for (u32 i = 0; i < 4; ++i)
  {
    const u8* pl = mm + 0x98 + i * 0x5C;
    key.push_back(static_cast<u8>(pl[0x1B] & ~0x40));
    key.insert(key.end(), pl + 0x1C, pl + 0x1D);
    key.insert(key.end(), pl + 0x22, pl + 0x26);
    key.insert(key.end(), pl + 0x3C, pl + 0x44);
    key.insert(key.end(), pl + 0x48, pl + 0x4C);
  }
  key.insert(key.end(), mm + 0x50, mm + 0x54);
  const auto hook = g.Ptr32(PPLUS_SPECIAL_HOOK);
  if (r[SPECIAL_OTHER] == OTHER_ALL_STAR && hook && (*hook >> 26) == 18)
  {
    if (const u8* t = g.Ptr(ALL_STAR_TABLE, ALL_STAR_SIZE))
      key.insert(key.end(), t, t + ALL_STAR_SIZE);
    if (const u8* t = g.Ptr(ALL_STAR_TABLE2, ALL_STAR_SIZE2))
      key.insert(key.end(), t, t + ALL_STAR_SIZE2);
  }
}

// gmGlobalModeMelee's flags byte and its damage gauge bit.
constexpr u32 MM_FLAGS = 0x0B;
constexpr u8 MM_DAMAGE_HIDDEN = 0x02;

// gmGlobalModeMelee fields both peers must agree on: rules/stage block and per player the
// character, state, stocks and costume.
std::vector<u8> SetupKey(const Guest& g)
{
  std::vector<u8> key;
  const auto gg = g.Ptr32(Addr::GAME_GLOBAL_PTR);
  if (!gg)
    return key;
  const auto mm = g.Ptr32(*gg + Addr::GG_MODE_MELEE);
  if (!mm)
    return key;
  const u8* p = g.Ptr(*mm, Addr::MODE_MELEE_SIZE);
  if (!p)
    return key;
  key.insert(key.end(), p + 0x08, p + 0x08 + 0x20);  // init block: stage kind, rules, time limit
  // Brawl's DAMAGE GAUGE: the set rule's +0xC, and from it the init block's flags (+0x0B, 0x02: the
  // damage hidden). The key holds the rule at 0 and the flag set on every build
  // (PeerData::DamageGaugeSetupKey): on vBrawl, which lacks P+'s "Ignore Damage Gauge Setting"
  // (`li r3, 1` at 0x8005063C), the plugin turns the gauge on since bug report #528, and its key
  // stays the one every build before had online. The same change meant to keep the game's own
  // values in P+'s key, but its read of that instruction went through Ptr32, which takes only a
  // pointer, so launcher 0.2.36 and EmissaryRecomp 0.7.15 hold the rule at 0 and the flag set on P+
  // and its mods too. They compare it so, and this build keeps it: P+'s input assist is the
  // session's on every machine (the plugin writes it). A replay recorded before that is compared in
  // this form (bug report #573).
  key[MM_FLAGS - 0x08] |= MM_DAMAGE_HIDDEN;
  for (u32 i = 0; i < 4; ++i)
  {
    const u8* pl = p + 0x98 + i * 0x5C;
    key.push_back(pl[0]);  // character
    key.push_back(pl[1]);  // state (human/cpu/none)
    key.push_back(pl[4]);  // stocks
    key.push_back(pl[5]);  // costume
    // The team, in team battles only (gmMeleeInitData::m_isTeams, init +0x0B): outside them the
    // byte may hold whatever the character select last left there.
    if (p[0x08 + 0x0B] != 0)
      key.push_back(pl[0x0B]);
  }
  // Each controller's layout (ipPadConfig, g_PadConfig 0x805B7480: GameCube pads 12 bytes each,
  // Wii Remote pads 0x21 bytes each from +0x30, then player -> pad at +0xB5). Every player plays
  // with their own name tag's controls, which the game applies from SESSION at the match start
  // (docs/game-code.md, per-player controls). A port whose player plays its Wii Remote pad has
  // their Wii layouts here instead, folded into the port's 12 bytes (XXH3): the port's GameCube
  // layout is then nobody's and may differ between the machines. The key keeps its size, and a
  // match on GameCube controllers alone has the key it always had (replays compare it).
  if (const u8* cfg = g.Ptr(Addr::PAD_CONFIG, PAD_CONFIG_KEY_SIZE))
  {
    for (u32 pad = 0; pad < 4; ++pad)
    {
      const u8* layout = cfg + pad * 12;
      std::array<u8, 12> folded{};
      if (std::any_of(cfg + 0xB5, cfg + 0xB9, [pad](u8 p) { return p == Addr::WII_PADS + pad; }))
      {
        const XXH128_hash_t h = XXH3_128bits(cfg + 0x30 + pad * 0x21, 0x21);
        for (int k = 0; k < 8; ++k)
          folded[k] = static_cast<u8>(h.high64 >> (56 - 8 * k));
        for (int k = 0; k < 4; ++k)
          folded[8 + k] = static_cast<u8>(h.low64 >> (56 - 8 * k));
        layout = folded.data();
      }
      key.insert(key.end(), layout, layout + 12);
    }
    key.insert(key.end(), cfg + 0xB5, cfg + 0xB9);
  }
  // The rules as applied (docs/design/room-rules.md §1 #5): a machine that applied other rules
  // (an older plugin, a rule it could not write) refuses the match instead of playing it.
  if (const auto rule = g.Ptr32(*gg + GG_SET_RULE))
  {
    if (const u8* r = g.Ptr(*rule, SET_RULE_KEY_SIZE))
    {
      key.insert(key.end(), r, r + SET_RULE_KEY_SIZE);
      key[key.size() - SET_RULE_KEY_SIZE + SET_RULE_DAMAGE_GAUGE] = 0;  // (above)
      // Stock control (set rule +5 = 2, P+'s "on"): each player's picked count, the match
      // player's +0x26 halfword (tenths of a stock), which P+'s "Handicap = Stock Count" makes
      // that player's stocks when the fighter is made. Only then, so that every other game's key
      // is as before (replays compare it).
      if (r[SET_RULE_HANDICAP] == HANDICAP_STOCK_CONTROL)
      {
        for (u32 i = 0; i < 4; ++i)
        {
          const u8* pl = p + 0x98 + i * 0x5C;
          key.push_back(pl[MM_PLAYER_HANDICAP]);
          key.push_back(pl[MM_PLAYER_HANDICAP + 1]);
        }
      }
    }
  }
  key.push_back(p[MM_HAZARD] & MM_HAZARD_OFF);
  key.insert(key.end(), p + MM_ITEM_SWITCH, p + MM_ITEM_SWITCH + ITEM_SWITCH_SIZE);
  AppendCodeMenuValues(g, key);
  // A desynced game played again: the restored stocks, damage and time limit the game applies from
  // SESSION (the stocks and the time are in the setup above too). Only then, so that every other
  // game's key is as before (replays compare it).
  namespace GB = Online::GameBridge;
  const u32 session = GB::SessionAddress();
  const u8* restore = session ? g.Ptr(session + GB::SESSION_RESTORE, 1) : nullptr;
  if (restore && *restore)
  {
    for (u32 port = 0; port < MAX_LOBBY_PLAYERS; ++port)
    {
      const u32 pl = session + GB::SESSION_PLAYERS_OFF + port * GB::SESSION_PLAYER_SIZE;
      if (const u8* st = g.Ptr(pl + GB::SESSION_PLAYER_RESTORE_STOCKS, 1))
        key.push_back(*st);
      if (const u8* d = g.Ptr(pl + GB::SESSION_PLAYER_RESTORE_DAMAGE, 4))
        key.insert(key.end(), d, d + 4);
    }
    if (const u8* t = g.Ptr(session + GB::SESSION_RESTORE_FRAMES, 4))
      key.insert(key.end(), t, t + 4);
  }
  AppendSpecialModes(g, *gg, p, key);
  return key;
}

// gmGlobalModeMelee+0x08..+0x28: stage kind, rules, time limit and the stage variant. The stage
// select fills the variant from things that differ between machines (Smashville's lighting
// follows the console clock), so the joiner takes the host's block before the match loads.
constexpr u32 INIT_BLOCK_OFFSET = 0x08;
constexpr u32 INIT_BLOCK_SIZE = 0x20;

std::optional<u32> ModeMeleeAddr(const Guest& g)
{
  const auto gg = g.Ptr32(Addr::GAME_GLOBAL_PTR);
  if (!gg)
    return std::nullopt;
  return g.Ptr32(*gg + Addr::GG_MODE_MELEE);
}

std::vector<u8> InitBlock(const Guest& g)
{
  const auto mm = ModeMeleeAddr(g);
  if (!mm)
    return {};
  const u8* p = g.Ptr(*mm + INIT_BLOCK_OFFSET, INIT_BLOCK_SIZE);
  return p ? std::vector<u8>(p, p + INIT_BLOCK_SIZE) : std::vector<u8>{};
}

// What Brawl remembers from one match to the next, in gmGlobalModeMelee+0x62: bit 0x40, the last
// match had the Dragoon (then the item manager leaves it out of this one, 809B41B8), and bit 0x80,
// a like mark the item conditions read (809C882C). The scene's match setup puts them there from
// GameGlobal. A replay played back starts from a fresh game, without them: the Dragoon then came in
// a match that had none, and from the first item on the playback was another match (bug report
// #1211). Players who come from different last matches could have different ones too. So the
// joiners take the host's, and the replay file keeps them.
constexpr u32 MM_MARKS = 0x62;
constexpr u8 MARK_BITS = 0xC0;

std::optional<u8> MatchMarks(const Guest& g)
{
  const auto mm = ModeMeleeAddr(g);
  const u8* p = mm ? g.Ptr(*mm + MM_MARKS, 1) : nullptr;
  if (!p)
    return std::nullopt;
  return static_cast<u8>(*p & MARK_BITS);
}

void WriteMatchMarks(Core::System& system, u8 marks, std::string_view whose)
{
  const Guest g(system.GetMemory());
  const auto mine = MatchMarks(g);
  marks &= MARK_BITS;
  if (!mine || *mine == marks)
    return;
  const u32 at = *ModeMeleeAddr(g) + MM_MARKS;
  const u8 now = static_cast<u8>((*g.Ptr(at, 1) & ~MARK_BITS) | marks);
  system.GetMemory().CopyToEmu(at, &now, 1);
  INFO_LOG_FMT(BRAWLBACK, "gprb: the last match's item marks {:02x} -> {:02x} ({})", *mine, marks, whose);
}

// The item manager (itManager): whether this match gets the Dragoon (bit 1; 2, 4 and 8 its parts
// that came) and by when, both decided as the match loads (809B41B8).
constexpr u32 ITEM_MANAGER_PTR = 0x80B8B7F4;
constexpr u32 IT_DRAGOON_FLAGS = 0x1494, IT_DRAGOON_TIME = 0x1498;
// The call's "whatever the last match had" (li r4, 0): 1 in Project+ and the builds made from it,
// whose matches never read the mark.
constexpr u32 DRAGOON_ALWAYS_ARG = 0x809AE498, LI_R4_0 = 0x38800000;
constexpr u32 MM_ITEM_FREQUENCY = INIT_BLOCK_OFFSET + 0x0E;  // u8, 0 none

// Whether this match gets the Dragoon because the last one is not known to have had it.
bool DragoonDue(const Guest& g)
{
  const auto mm = ModeMeleeAddr(g);
  const u8* frequency = mm ? g.Ptr(*mm + MM_ITEM_FREQUENCY, 1) : nullptr;
  if (!frequency || *frequency == 0 || g.U32(DRAGOON_ALWAYS_ARG).value_or(0) != LI_R4_0)
    return false;
  const auto it = g.Ptr32(ITEM_MANAGER_PTR);
  return it && (g.U32(*it + IT_DRAGOON_FLAGS).value_or(0) & 1);
}

// The ports the match's setup (gmGlobalModeMelee) gives a human player (gmPlayerInitData state 0;
// 1 is a CPU, 3 none), and per port its team when the match is a team battle (else NO_TEAM).
// Every peer builds the same setup (the barrier compares it), so these are the same everywhere.
constexpr u32 MM_PLAYERS = 0x98;
constexpr u32 MM_PLAYER_SIZE = 0x5C;
constexpr u32 MM_IS_TEAMS = 0x08 + 0x0B;  // gmMeleeInitData::m_isTeams
constexpr u32 PI_STATE = 0x01;
constexpr u32 PI_TEAM = 0x0B;  // gmPlayerInitData::m_teamNo

u32 HumanPorts(const Guest& g)
{
  const auto mm = ModeMeleeAddr(g);
  const u8* p = mm ? g.Ptr(*mm, Addr::MODE_MELEE_SIZE) : nullptr;
  if (!p)
    return 0;
  u32 ports = 0;
  for (u32 port = 0; port < MAX_LOBBY_PLAYERS; ++port)
  {
    if (p[MM_PLAYERS + port * MM_PLAYER_SIZE + PI_STATE] == 0)
      ports |= 1u << port;
  }
  return ports;
}

std::array<u8, MAX_LOBBY_PLAYERS> MatchTeams(const Guest& g)
{
  std::array<u8, MAX_LOBBY_PLAYERS> teams;
  teams.fill(NO_TEAM);
  const auto mm = ModeMeleeAddr(g);
  const u8* p = mm ? g.Ptr(*mm, Addr::MODE_MELEE_SIZE) : nullptr;
  if (!p || p[MM_IS_TEAMS] == 0)
    return teams;
  for (u32 port = 0; port < MAX_LOBBY_PLAYERS; ++port)
    teams[port] = p[MM_PLAYERS + port * MM_PLAYER_SIZE + PI_TEAM];
  return teams;
}

// How the countdown's input is made (CountdownSlots), in the setup hash: 1 = each player's
// buttons held at the barrier (2026-10-14; builds before ran it neutral and hash without it).
// 2 = the frame-end present (Replay::SIM_VERSION_FRAME_END, 2026-11-30): Dolphin feeds its GPU at
// every loop top, which moves when the game's GPU interrupts come; builds of 1 and 2 cannot play
// each other, and fail the barrier instead of desyncing. Bump BrawlOnline::NETCODE_VERSION
// (Engine.h) with it, so mm keeps such builds apart instead of pairing them for that failure.
constexpr u8 COUNTDOWN_INPUT_VERSION = 2;

// The setup key, the session's start frame and how the countdown's input is made: peers that
// would start the rollback on different frames (builds with different start frames) or run the
// countdown with different input fail the barrier instead of desyncing.
u64 HashSetupKey(std::vector<u8> key, u32 start_frame, u8 countdown_version)
{
  if (key.empty())
    return 0;
  for (int shift = 24; shift >= 0; shift -= 8)
    key.push_back(static_cast<u8>(start_frame >> shift));
  key.push_back(countdown_version);
  return XXH3_64bits(key.data(), key.size());
}

u64 SetupHash(const Guest& g, u32 start_frame)
{
  return HashSetupKey(SetupKey(g), start_frame, COUNTDOWN_INPUT_VERSION);
}

std::string Hex(const std::vector<u8>& v)
{
  std::string out;
  for (u8 c : v)
    out += fmt::format("{:02x}", c);
  return out;
}

// A player's special-mode picks as sent (PeerData::PortExtraSentSize: a roster of up to 16 as
// before bug #351).
std::string PortExtraHex(const PortExtra& px)
{
  return Hex({px.begin(), px.begin() + PeerData::PortExtraSentSize(px)});
}

// gfTaskScheduler lists (see docs: category lists +0x14 next +8 prev +4; group lists +0x58 next
// +0x10 prev +0xC; priority lists +0xF8 next +0x18 prev +0x14). Task name pointer at +0.
struct TaskListKind
{
  u32 head_base, prev_off, next_off, count;
};
constexpr std::array<TaskListKind, 3> TASK_LISTS{{{0x14, 4, 8, 17}, {0x58, 0xC, 0x10, 40},
                                                  {0xF8, 0x14, 0x18, 14}}};

std::vector<std::vector<std::pair<u32, std::string>>> ReadTaskLists(const Guest& g)
{
  std::vector<std::vector<std::pair<u32, std::string>>> out;
  const auto sched = g.Ptr32(TASK_SCHEDULER_PTR);
  for (const auto& kind : TASK_LISTS)
  {
    for (u32 i = 0; i < kind.count; ++i)
    {
      std::vector<std::pair<u32, std::string>> seq;
      if (sched)
      {
        auto t = g.Ptr32(*sched + kind.head_base + 4 * i);
        while (t && seq.size() < 4096)
        {
          std::string name;
          if (const auto np = g.Ptr32(*t))
            name = g.CStr(*np, 48).value_or("?");
          seq.emplace_back(*t, name);
          t = g.Ptr32(*t + kind.next_off);
        }
      }
      out.push_back(std::move(seq));
    }
  }
  return out;
}

std::vector<std::vector<std::string>> TaskOrderNames(const Guest& g)
{
  std::vector<std::vector<std::string>> out;
  for (const auto& seq : ReadTaskLists(g))
  {
    std::vector<std::string> names;
    for (const auto& [addr, name] : seq)
      names.push_back(name);
    out.push_back(std::move(names));
  }
  return out;
}

// Relinks the scheduler lists so their name order matches `want` (same-name tasks keep their
// relative order). Returns the number of lists changed, or -1 if the task sets differ.
int ApplyTaskOrder(Core::System& system, const std::vector<std::vector<std::string>>& want)
{
  const Guest g(system.GetMemory());
  const auto sched = g.Ptr32(TASK_SCHEDULER_PTR);
  if (!sched)
    return -1;
  const auto lists = ReadTaskLists(g);
  if (lists.size() != want.size())
    return -1;
  int changed = 0;
  size_t li = 0;
  for (const auto& kind : TASK_LISTS)
  {
    for (u32 i = 0; i < kind.count; ++i, ++li)
    {
      const auto& seq = lists[li];
      std::vector<std::string> names;
      for (const auto& e : seq)
        names.push_back(e.second);
      if (names == want[li])
        continue;
      std::vector<std::string> a = names, b = want[li];
      std::sort(a.begin(), a.end());
      std::sort(b.begin(), b.end());
      if (a != b)
        return -1;
      std::map<std::string, std::deque<u32>> pools;
      for (const auto& [addr, name] : seq)
        pools[name].push_back(addr);
      std::vector<u32> order;
      for (const auto& name : want[li])
      {
        order.push_back(pools[name].front());
        pools[name].pop_front();
      }
      WriteU32(system, *sched + kind.head_base + 4 * i, order.front());
      for (size_t k = 0; k < order.size(); ++k)
      {
        WriteU32(system, order[k] + kind.prev_off, k ? order[k - 1] : 0);
        WriteU32(system, order[k] + kind.next_off, k + 1 < order.size() ? order[k + 1] : 0);
      }
      ++changed;
    }
  }
  return changed;
}

// gfTask ids (bug #627). Every gfTask takes its id from OBJECT_SERIAL_COUNTER (gfTask::gfTask:
// TaskIdCounter++, the id at +0x28), and gfTask::getTask(id) returns the first task with that id
// in the scheduler's lists at +0x14 (17 lists, next at +8). Writing the counter back (to
// SERIAL_COUNTER_START at every match start) hands out ids again that a live task may still hold:
// a task made in an earlier match that is never freed (stAreaManager is made in the first match and
// kept) keeps its id from that match's range, and in a later match the object given the same id is
// found as that task.
// When the object hits someone, the game's team check (sora_melee fn_27_10F4E0) casts what
// getTask returned to StageObject&, the cast throws std::bad_cast, and nothing catches it: abort,
// exit, PPCHalt, the game frozen for good on that one machine. So every live task whose id the
// counter will hand out again moves to an id of its own, above anything the counter reaches
// (KEPT_TASK_ID_BASE + n, the lowest n free) and below gfTask::updateId's ids (0x8000xxxx).
//
// Only for the tasks of earlier matches: an object that can hit someone keeps a copy of its id in
// its attack, and a hit whose attacker the game cannot find by that copy does nothing. The tasks of
// the match being loaded keep theirs at the barrier too (WriteSyncBlock, TaskIdCounterFrom).
constexpr u32 TASK_ID_OFF = 0x28;
constexpr u32 TASK_NEXT_OFF = 8;
constexpr u32 SCHED_LISTS = 0x14;
constexpr u32 SCHED_LIST_COUNT = 17;
constexpr u32 SCHED_SUSPEND_LIST = 0x130;  // tasks not linked yet (same next link)

std::vector<u32> LiveTasks(const Guest& g)
{
  std::vector<u32> tasks;
  const auto sched = g.Ptr32(TASK_SCHEDULER_PTR);
  if (!sched)
    return tasks;
  std::set<u32> seen;
  for (u32 i = 0; i <= SCHED_LIST_COUNT; ++i)
  {
    const u32 head = i < SCHED_LIST_COUNT ? SCHED_LISTS + 4 * i : SCHED_SUSPEND_LIST;
    auto t = g.Ptr32(*sched + head);
    for (int n = 0; t && n < 4096 && seen.insert(*t).second; ++n)
    {
      tasks.push_back(*t);
      t = g.Ptr32(*t + TASK_NEXT_OFF);
    }
  }
  return tasks;
}

int MoveTaskIdsOutOf(Core::System& system, u32 counter, std::string_view when)
{
  const Guest g(system.GetMemory());
  const std::vector<u32> tasks = LiveTasks(g);
  std::set<u32> kept;
  std::vector<u32> move;
  for (u32 t : tasks)
  {
    const auto id = g.U32(t + TASK_ID_OFF);
    if (!id)
      continue;
    if (*id >= KEPT_TASK_ID_BASE && *id < 0x80000000u)
      kept.insert(*id);
    else if (*id >= counter && *id < KEPT_TASK_ID_BASE)
      move.push_back(t);
  }
  std::string names;
  u32 next = KEPT_TASK_ID_BASE;
  for (u32 t : move)
  {
    while (kept.contains(next))
      ++next;
    const u32 old = g.U32(t + TASK_ID_OFF).value_or(0);
    WriteU32(system, t + TASK_ID_OFF, next);
    kept.insert(next);
    std::string name = "?";
    if (const auto np = g.Ptr32(t))
      name = g.CStr(*np, 48).value_or("?");
    if (names.size() < 400)
      names += fmt::format("{}{} {:#x} -> {:#x}", names.empty() ? "" : ", ", name, old, next);
  }
  if (!move.empty())
  {
    INFO_LOG_FMT(BRAWLBACK, "gprb: {} live task(s) held ids the task id counter ({:#x}) gives out "
                            "again, moved {}: {}",
                 move.size(), counter, when, names);
  }
  return static_cast<int>(move.size());
}

// Stage* of the match (sora_melee .bss), and the fighter start point table in it (stMelee).
constexpr u32 STAGE_PTR = 0x80B8A428;
constexpr u32 STAGE_START_POS = 0x1B4;

std::optional<u32> StageStartPosAddr(const Guest& g)
{
  const auto stage = g.Ptr32(STAGE_PTR);
  if (!stage || !g.Ptr(*stage + STAGE_START_POS, 16))
    return std::nullopt;
  return *stage + STAGE_START_POS;
}

SyncBlock ReadSyncBlock(Core::System& system)
{
  const Guest g(system.GetMemory());
  SyncBlock b;
  if (const u8* p = g.Ptr(Addr::GAME_FRAME, Addr::GAME_FRAME_SIZE))
    std::memcpy(b.game_frame.data(), p, b.game_frame.size());
  if (const auto app = g.Ptr32(Addr::APPLICATION_PTR))
    b.app_counter = g.U32(*app + Addr::APP_FRAME_COUNTER_OFF).value_or(0);
  b.rng = {g.U32(Addr::MTRAND_DEFAULT_SEED).value_or(0), g.U32(Addr::MTRAND_OTHER_SEED).value_or(0),
           g.U32(Addr::LIBC_RAND_NEXT).value_or(0)};
  b.serial = g.U32(Addr::OBJECT_SERIAL_COUNTER).value_or(0);
  if (const auto sp = StageStartPosAddr(g))
  {
    for (u32 i = 0; i < 4; ++i)
      b.start_pos[i] = g.U32(*sp + 4 * i).value_or(0);
    b.has_start_pos = true;
  }
  b.valid = true;
  return b;
}

void WriteSyncBlock(Core::System& system, const SyncBlock& b)
{
  auto& memory = system.GetMemory();
  const Guest g(memory);
  // g_GameFrame: only its counters (+0x04 frameCounter, +0x14 persistentFrameCounter) and, when
  // it is a finite number, the frame delta (+0x0C) are taken from the host. The other words are
  // never the host's (they are not known to differ between machines).
  if (const u8* mine = g.Ptr(Addr::GAME_FRAME, Addr::GAME_FRAME_SIZE))
  {
    std::array<u8, Addr::GAME_FRAME_SIZE> frame;
    std::memcpy(frame.data(), mine, frame.size());
    for (u32 off : {0x04u, 0x14u})
      std::memcpy(frame.data() + off, b.game_frame.data() + off, 4);
    u32 delta_be;
    std::memcpy(&delta_be, b.game_frame.data() + 0x0C, 4);
    if (std::isfinite(std::bit_cast<float>(Common::swap32(delta_be))))
      std::memcpy(frame.data() + 0x0C, b.game_frame.data() + 0x0C, 4);
    for (u32 off : {0x00u, 0x08u, 0x10u})
    {
      if (std::memcmp(frame.data() + off, b.game_frame.data() + off, 4) != 0)
      {
        WARN_LOG_FMT(BRAWLBACK, "gprb: g_GameFrame+{:#x} differs from the host's (kept ours)",
                     off);
      }
    }
    memory.CopyToEmu(Addr::GAME_FRAME, frame.data(), frame.size());
  }
  if (const auto app = g.Ptr32(Addr::APPLICATION_PTR))
    WriteU32(system, *app + Addr::APP_FRAME_COUNTER_OFF, b.app_counter);
  WriteU32(system, Addr::MTRAND_DEFAULT_SEED, b.rng[0]);
  WriteU32(system, Addr::MTRAND_OTHER_SEED, b.rng[1]);
  WriteU32(system, Addr::LIBC_RAND_NEXT, b.rng[2]);
  // The host's task id counter, unless objects of this match have ids from there up here: Brawl
  // makes stAreaManager in the first match after the game's boot and keeps it, so the match's later
  // objects have an id one higher in a first match than in every other one (a player who just
  // started the game against one who did not, or a set's later game played back). Moving the last of
  // them out of the way (MoveTaskIdsOutOf) made it an attacker nobody finds: Halberd's claw hit both
  // players live and nobody in the replay (bug report #1064). The counter goes on above them.
  std::vector<u32> ids;
  for (const u32 t : LiveTasks(g))
    ids.push_back(g.U32(t + TASK_ID_OFF).value_or(0));
  const u32 counter = TaskIdCounterFrom(b.serial, ids);
  if (counter != b.serial)
  {
    INFO_LOG_FMT(BRAWLBACK, "gprb: the task id counter goes on from {:#x}, not from the host's "
                            "{:#x}: this match's objects have the ids up to there",
                 counter, b.serial);
  }
  WriteU32(system, Addr::OBJECT_SERIAL_COUNTER, counter);
  // The fighters enter after the barrier (game frames 2 and 92), at the start points of this
  // table: if the peers' loads shuffled it differently, P1 would start on the other side.
  if (const auto sp = StageStartPosAddr(g); sp && b.has_start_pos)
  {
    std::array<u32, 4> mine{};
    for (u32 i = 0; i < 4; ++i)
      mine[i] = g.U32(*sp + 4 * i).value_or(0);
    // The host's table must be a shuffle of ours (the stage indexes its start points with it).
    if (mine != b.start_pos && !PeerData::IsPermutation(mine, b.start_pos))
    {
      WARN_LOG_FMT(BRAWLBACK, "gprb: the host's fighter start points are not ours shuffled; kept "
                              "ours ({} {} {} {} against {} {} {} {})",
                   mine[0], mine[1], mine[2], mine[3], b.start_pos[0], b.start_pos[1],
                   b.start_pos[2], b.start_pos[3]);
    }
    else if (mine != b.start_pos)
    {
      for (u32 i = 0; i < 4; ++i)
        WriteU32(system, *sp + 4 * i, b.start_pos[i]);
      WARN_LOG_FMT(BRAWLBACK, "gprb: joiner took the host's fighter start points ({} {} {} {} -> {} {} {} {})",
                   mine[0], mine[1], mine[2], mine[3], b.start_pos[0], b.start_pos[1],
                   b.start_pos[2], b.start_pos[3]);
    }
  }
}

// The RNG state every match starts from: derived from the host's session seed and the match index.
std::array<u32, 3> MatchSeeds(u32 session_seed, u32 match_index)
{
  std::seed_seq seq{session_seed, match_index, 0x50502b31u};
  std::array<u32, 3> out;
  seq.generate(out.begin(), out.end());
  out[0] &= 0x7fffffff;
  out[1] &= 0x7fffffff;
  return out;
}

u32 FrameChecksum(const Guest& g, FrameRecord* rec)
{
  const auto fighters = ReadFighterFields(g);
  const u32 game_frame = g.U32(Addr::GAME_FRAME + 4).value_or(0);
  rec->rng = {g.U32(Addr::MTRAND_DEFAULT_SEED).value_or(0), g.U32(Addr::MTRAND_OTHER_SEED).value_or(0),
              g.U32(Addr::LIBC_RAND_NEXT).value_or(0)};
  rec->fighters_crc = FightersCrc(fighters);
  rec->fighters = fighters;
  rec->game_set = IsGameSet(g) ? 1 : 0;
  for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
  {
    rec->damage[port] = fighters[port][1];
    rec->stocks[port] = fighters[port][2];
  }
  rec->frames_left = RemainingFrames(g);
  u32 crc = Common::StartCRC32();
  crc = Common::UpdateCRC32(crc, reinterpret_cast<const u8*>(&game_frame), 4);
  crc = Common::UpdateCRC32(crc, reinterpret_cast<const u8*>(rec->rng.data()), 12);
  crc = Common::UpdateCRC32(crc, reinterpret_cast<const u8*>(&rec->fighters_crc), 4);
  return crc;
}

// ---------------------------------------------------------------------------------------------
// Network

// ---- Peers (under s.mutex) ----

// Every other player of the session, by in-game port.
template <typename F>
void ForEachPeer(F&& f)
{
  for (int slot = 0; slot < MAX_LOBBY_PLAYERS; ++slot)
  {
    if (slot != s.local_slot && s.peers[slot].expected)
      f(slot, s.peers[slot]);
  }
}

// Players still in the session, this one included.
int ActivePlayers()
{
  int n = 1;
  ForEachPeer([&](int, const PeerView& p) { n += p.left ? 0 : 1; });
  return n;
}

// The other player with the lowest in-game port (the 1v1 peer), or -1.
int FirstPeer()
{
  int first = -1;
  ForEachPeer([&](int slot, const PeerView&) {
    if (first < 0)
      first = slot;
  });
  return first;
}

// The deciding player's port: the configured or announced host, or, once it has left, the player
// with the lowest port still in the session (every peer agrees once it has seen the leave). -1
// while a joiner has not heard who the host is.
int HostSlot()
{
  const int h = s.net_opts.host ? s.local_slot : s.host_slot;
  if (h < 0 || h == s.local_slot || !s.peers[h].left)
    return h;
  int lowest = s.local_slot;
  ForEachPeer([&](int slot, const PeerView& p) {
    if (!p.left && slot < lowest)
      lowest = slot;
  });
  return lowest;
}

bool IsHost()
{
  return s.mode == Mode::Network && HostSlot() == s.local_slot;
}

// The host's view (nullptr when this player is the host or the host is not known).
PeerView* HostPeer()
{
  const int h = HostSlot();
  return h >= 0 && h != s.local_slot ? &s.peers[h] : nullptr;
}

// The port whose confirmed address `from:from_port` is, or -1.
int SlotOf(const sf::IpAddress& from, u16 from_port)
{
  int found = -1;
  ForEachPeer([&](int slot, const PeerView& p) {
    if (p.confirmed && p.ip && *p.ip == from &&
        (p.port == from_port || (p.moved_port != 0 && p.moved_port == from_port)))
    {
      found = slot;
    }
    if (p.ip6 && *p.ip6 == from && p.port6 == from_port)
      found = slot;
  });
  return found;
}

// Tests: every IPv4 datagram of the session is dropped, both ways, as a carrier NAT that stops
// passing a pair's packets: PPR_GPRB_TEST_DROP_IPV4_AFTER_MS=<ms> from that long after the
// session began, PPR_GPRB_TEST_DROP_IPV4_FILE=<path> while that file exists (looked at every
// 100 ms).
bool TestIpv4Dropped()
{
  static const long after = [] {
    const char* v = std::getenv("PPR_GPRB_TEST_DROP_IPV4_AFTER_MS");
    return v ? std::strtol(v, nullptr, 10) : -1L;
  }();
  static const char* file = std::getenv("PPR_GPRB_TEST_DROP_IPV4_FILE");
  if (after >= 0 && Clock::now() - s.connecting_since >= std::chrono::milliseconds(after))
    return true;
  if (!file)
    return false;
  static std::atomic<s64> checked_ms{0};
  static std::atomic<bool> exists{false};
  const s64 now_ms = std::chrono::duration_cast<std::chrono::milliseconds>(
                         Clock::now().time_since_epoch())
                         .count();
  if (now_ms - checked_ms.load() >= 100)
  {
    checked_ms = now_ms;
    exists = File::Exists(file);
  }
  return exists.load();
}

// Tests: PPR_GPRB_TEST_DROP_IN4_FILE=<path>: while that file exists, nothing that comes to the
// session's IPv4 port is taken, and what it sends still goes out (UpdateSpare). Network thread.
bool TestIn4Dropped()
{
  static const char* file = std::getenv("PPR_GPRB_TEST_DROP_IN4_FILE");
  if (!file)
    return false;
  static Clock::time_point checked{};
  static bool exists = false;
  if (const auto now = Clock::now(); now - checked >= std::chrono::milliseconds(100))
  {
    checked = now;
    exists = File::Exists(file);
  }
  return exists;
}

// Tests: PPR_GPRB_TEST_BLOCK_PORTS=<in-game ports 1-4, e.g. "4" or "2,4">: nothing the session
// sends reaches those players, though the matchmaking connect before it did (set on both of a
// pair: their sessions never hear each other, as P2 and P4 of room WZBV on prod, 2026-12-07).
bool TestPortBlocked(const sf::IpAddress& to, u16 port)
{
  static const u8 blocked = [] {
    u8 bits = 0;
    if (const char* v = std::getenv("PPR_GPRB_TEST_BLOCK_PORTS"))
    {
      for (const char* c = v; *c; ++c)
      {
        if (*c >= '1' && *c < '1' + MAX_LOBBY_PLAYERS)
          bits |= static_cast<u8>(1u << (*c - '1'));
      }
    }
    return bits;
  }();
  if (blocked == 0)
    return false;
  bool hit = false;
  ForEachPeer([&](int slot, const PeerView& p) {
    if (((blocked >> slot) & 1) && ((p.ip && *p.ip == to && p.port == port) ||
                                    (p.ip6 && *p.ip6 == to && p.port6 == port)))
    {
      hit = true;
    }
  });
  return hit;
}

// Tests: PPR_GPRB_TEST_DROP_MARKED=1: nothing the session sends goes out while its packets are
// marked as voice (CheckMarking), as on a network that drops marked packets (bug report #578).
// =2: only from the countdown on, as on a network that passes a trickle of marked packets (the
// lobby's) and not the match's (bug report #770, UnmarkDue).
bool TestMarkedDropped()
{
  static const char mode = [] {
    const char* v = std::getenv("PPR_GPRB_TEST_DROP_MARKED");
    return v && (v[0] == '1' || v[0] == '2') ? v[0] : '\0';
  }();
  if (mode == '\0' || s.unmarked || s.state_bulk)
    return false;
  return mode == '1' || s.phase == Phase::Countdown || s.phase == Phase::StartBarrier ||
         s.phase == Phase::Running;
}

// A datagram to `to:port` from the socket of its family.
sf::Socket::Status SendTo(const void* data, std::size_t size, const sf::IpAddress& to, u16 port)
{
  if (TestPortBlocked(to, port) || TestMarkedDropped())
    return sf::Socket::Status::Done;
  if (IsIpv6Handle(to))
    return s.socket6 ? s.socket6->Send(data, size, to, port) : sf::Socket::Status::Error;
  if (!s.socket)
    return sf::Socket::Status::Error;
  if (TestIpv4Dropped())
    return sf::Socket::Status::Done;
  if (s.qos4)
    s.qos4->Track(to.toInteger(), port);
  return s.socket->send(data, size, to, port);
}

// A datagram to player `slot` over IPv4 (under s.mutex): from our spare port once its packets come
// there, to the port it asked for, and to its first one too until it says ours come (UpdateSpare).
sf::Socket::Status SendTo4(int slot, const void* data, std::size_t size)
{
  const PeerView& p = s.peers[slot];
  const auto send = [&](u16 port) {
    if (!p.on_spare || p.spare_port == 0)
      return SendTo(data, size, *p.ip, port);
    if (TestPortBlocked(*p.ip, port) || TestIpv4Dropped())
      return sf::Socket::Status::Done;
    return s.spare[slot].send(data, size, *p.ip, port);
  };
  if (p.moved_port == 0)
    return send(p.port);
  const sf::Socket::Status st = send(p.moved_port);
  if (!p.moved)
    (void)send(p.port);
  return st;
}

// Datagrams sent to each player (GekkoNet's 'G' and 'B', the rest), those the socket did not
// take, and the last such status (sf::Socket::Status): a long wait logs them (LogPeerWait). Any
// thread sends.
struct TxCounts
{
  std::atomic<u64> gekko{0}, other{0}, failed{0};
  std::atomic<int> last_status{0};
};
std::array<TxCounts, MAX_LOBBY_PLAYERS> s_tx;

void SendRaw(int slot, const std::vector<u8>& data)
{
  if (!s.socket || slot < 0 || slot >= MAX_LOBBY_PLAYERS)
    return;
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  const PeerView& p = s.peers[slot];
  const bool six = p.via6 && p.ip6 && s.socket6;
  if (!p.expected || (!six && (!p.ip || p.port == 0)))
    return;
  const sf::Socket::Status st = six ? s.socket6->Send(data.data(), data.size(), *p.ip6, p.port6) :
                                      SendTo4(slot, data.data(), data.size());
  TxCounts& tx = s_tx[slot];
  const bool gekko = !data.empty() && (data[0] == 'G' || data[0] == 'B');
  ++(gekko ? tx.gekko : tx.other);
  // IPv4 is quiet and may be back any moment: over IPv6 as well (UpdateBothPaths).
  if (gekko && !six && p.ip6 && s.socket6 && Clock::now() < p.both_until)
    (void)s.socket6->Send(data.data(), data.size(), *p.ip6, p.port6);
  if (st != sf::Socket::Status::Done)
  {
    ++tx.failed;
    tx.last_status = static_cast<int>(st);
  }
}

// The peers input suggestions go to (Gprb::Suggest): those whose state says they take them and
// that have not left (under s.mutex).
void UpdateSuggestPeers()
{
  std::vector<Suggest::Peer> to;
  ForEachPeer([&](int, const PeerView& p) {
    if (p.suggestions && !p.left && p.expected && p.ip && p.port != 0)
      to.push_back({*p.ip, p.moved_port != 0 ? p.moved_port : p.port});
  });
  Suggest::SetPeers(std::move(to));
}

// A peer's suggestion datagram (net thread): to GekkoNet for that player's predictions.
void OnSuggestDatagram(int slot, const u8* data, std::size_t size)
{
  s32 frame;
  u32 seq;
  const u8* input;
  if (!Suggest::Enabled() || !Suggest::Decode(data, size, &frame, &seq, &input))
    return;
  // Tests (PPR_GPRB_SUGGEST_USE=0): the peers' suggestions come and are not used (their traffic
  // without their predictions).
  static const bool use = [] {
    const char* e = std::getenv("PPR_GPRB_SUGGEST_USE");
    return !(e && *e == '0');
  }();
  if (!use)
    return;
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  const PeerView& p = s.peers[slot];
  if (!s.gekko || !s.gekko_started || s.mode != Mode::Network || p.handle < 0 || p.left)
    return;
  std::array<u8, INPUT_SIZE> in;
  std::memcpy(in.data(), input, INPUT_SIZE);
  // Real input never carries the gone marker; nor may a guess at it.
  if (s.gone_enabled)
    PeerData::ClearGoneMarkerBytes(in.data());
  gekko_add_input_suggestion(s.gekko, p.handle, frame, seq, in.data());
}

void SendToAll(const std::vector<u8>& data)
{
  ForEachPeer([&](int slot, const PeerView& p) {
    if (!p.left)
      SendRaw(slot, data);
  });
}

// A control message to every other player, `copies` times: one 'C' packet, or 'F' pieces when
// one datagram would be fragmented on the way (PeerData::ControlDatagrams). Returns the number
// of datagrams one copy took.
// One copy of control message `text` (id `id`, from piece `first` on) to every other player, in
// the datagrams it takes: small ones to a player whose state says it takes them, else
// MAX_DATAGRAM's (PeerData::SMALL_DATAGRAM). The number of datagrams the copy took (the most).
size_t SendControlCopy(std::string_view text, u32 id, size_t first = 0)
{
  std::optional<std::vector<std::vector<u8>>> big, small;
  size_t sent = 0;
  ForEachPeer([&](int slot, const PeerView& p) {
    if (p.left)
      return;
    auto& d = p.small_pieces ? small : big;
    if (!d)
    {
      d = PeerData::ControlDatagrams(text, id, first,
                                     p.small_pieces ? PeerData::SMALL_DATAGRAM :
                                                      PeerData::MAX_DATAGRAM);
    }
    for (const auto& pkt : *d)
      SendRaw(slot, pkt);
    sent = std::max(sent, d->size());
  });
  return sent;
}

size_t SendControlToAll(std::string_view text, int copies = 1)
{
  size_t sent = 0;
  for (int i = 0; i < copies; ++i)
    sent = SendControlCopy(text, s.control_id.fetch_add(1));
  return sent;
}

// Why a session ended when its match was aborted for its quality (UpdateMatchQuality): the log's,
// the leave's "why" and the status's error.
constexpr const char* QUALITY_ABORT_REASON = "match quality low";

// Tells the other players that this one has left the session (under s.mutex), with why when the
// session gave up (they log it). Slippi's graceful ENet disconnect: the others go on without it
// (3-4 players) or end the session at once, instead of waiting at a barrier for their timeout or
// for the 7.2 s silence. UDP: sent a few times. `quality_abort`: the match is aborted for its
// quality (UpdateMatchQuality; "abort": "quality"), and the others end it the same way.
void SendLeave(std::string_view why, bool quality_abort = false)
{
  if (s.mode != Mode::Network || !s.socket)
    return;
  picojson::object o;
  o["t"] = picojson::value("leave");
  o["v"] = picojson::value(1.0);
  o["slot"] = picojson::value(static_cast<double>(s.local_slot));
  if (!why.empty())
    o["why"] = picojson::value(PeerData::LeaveReason(why));
  if (quality_abort)
    o["abort"] = picojson::value("quality");
  const std::string text = picojson::value(o).serialize();
  SendControlToAll(text, 3);
  s.leave_sent = true;
}

// GekkoNet addresses are the peers' in-game ports: "p0" .. "p3".
std::array<char[2], MAX_LOBBY_PLAYERS> s_gekko_addr{{{'p', '0'}, {'p', '1'}, {'p', '2'}, {'p', '3'}}};

int GekkoAddrSlot(const GekkoNetAddress* addr)
{
  if (!addr || addr->size != 2 || !addr->data)
    return -1;
  const char* d = static_cast<const char*>(addr->data);
  return d[0] == 'p' && d[1] >= '0' && d[1] < '0' + MAX_LOBBY_PLAYERS ? d[1] - '0' : -1;
}

// Tells the other players that this machine found the game states differ, so they end the match
// too even if their own check has not (yet) seen it. UDP: sent a few times; `m` keeps a late copy
// from ending the next match.
void SendDesync(s64 frame)
{
  if (!s.socket)
    return;
  s.desync_parts_sent = true;
  // "f": the first frame whose checksums differ (older builds ignore it).
  SendControlToAll(fmt::format(R"({{"t":"desync","v":1,"m":{},"f":{}}})", s.match_index, frame), 3);
  // Then the same with "p": what this machine's checksum of that frame is over, and its rng calls
  // of the frame and the 3 before it (LogRngCalls), for the peer's log (LogPeerDesync; older
  // builds ignore it). A few KB, so 'F' pieces: on its own, so that a lost piece cannot lose the
  // message that ends the game.
  picojson::object o;
  o["t"] = picojson::value("desync");
  o["v"] = picojson::value(1.0);
  o["m"] = picojson::value(static_cast<double>(s.match_index));
  o["f"] = picojson::value(static_cast<double>(frame));
  auto num = [](u32 v) { return picojson::value(static_cast<double>(v)); };
  picojson::object p;
  const FrameRecord& rec = s.history[static_cast<size_t>(std::max<s64>(frame, 0)) % s.history.size()];
  if (frame >= 0 && rec.frame == frame)
  {
    p["r"] = picojson::value(picojson::array{num(rec.rng[0]), num(rec.rng[1]), num(rec.rng[2])});
    p["fc"] = num(rec.fighters_crc);
    picojson::array fs;
    for (const auto& port : rec.fighters)
    {
      picojson::array fields;
      for (const u32 v : port)
        fields.push_back(num(v));
      fs.push_back(picojson::value(fields));
    }
    p["fs"] = picojson::value(fs);
  }
  picojson::array rc;
  for (s64 f = std::max<s64>(frame - 3, 0); frame >= 0 && f <= frame; ++f)
  {
    const State::RngFrame& rf = s.rng_frames[static_cast<size_t>(f) % s.rng_frames.size()];
    if (rf.frame != f)
      continue;
    // At most 16 calls a frame (the count says how many there were): the message stays well
    // under MAX_CONTROL_SIZE.
    picojson::array calls;
    for (u32 i = 0; i < std::min<u32>(rf.count, 16); ++i)
    {
      const State::RngCall& c = rf.calls[i];
      calls.push_back(picojson::value(picojson::array{num(c.rng), num(c.state), num(c.callers[0]),
                                                      num(c.callers[1]), num(c.callers[2]),
                                                      num(c.callers[3]), num(c.callers[4]),
                                                      num(c.callers[5])}));
    }
    rc.push_back(picojson::value(picojson::array{picojson::value(static_cast<double>(f)),
                                                 num(rf.count), picojson::value(rf.first_run),
                                                 picojson::value(calls)}));
  }
  p["rc"] = picojson::value(rc);
  o["p"] = picojson::value(p);
  SendControlToAll(picojson::value(o).serialize(), 2);
}

// The messages GekkoSend holds for one peer while a GekkoBatch is open (a 'B' datagram,
// PeerData::AppendGekkoBundle), sent when it closes (under s.mutex).
void FlushGekkoBundle(int slot)
{
  auto& b = s.gekko_bundle[slot];
  if (b.empty())
    return;
  const auto msgs = PeerData::SplitGekkoBundle(b.data(), b.size());
  if (msgs && msgs->size() == 1)
  {
    // One message: as a 'G' packet, 2 bytes smaller.
    std::vector<u8> pkt((*msgs)[0].size() + 1);
    pkt[0] = 'G';
    std::memcpy(pkt.data() + 1, (*msgs)[0].data(), (*msgs)[0].size());
    SendRaw(slot, pkt);
  }
  else
  {
    SendRaw(slot, b);
  }
  b.clear();
}

void GekkoSend(GekkoNetAddress* addr, const char* data, int length)
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  const int slot = GekkoAddrSlot(addr);
  if (s.gekko_batch > 0 && slot >= 0 && s.peers[slot].gekko_bundles)
  {
    const auto* msg = reinterpret_cast<const u8*>(data);
    auto& b = s.gekko_bundle[slot];
    if (PeerData::AppendGekkoBundle(b, msg, static_cast<size_t>(length)))
      return;
    FlushGekkoBundle(slot);
    if (PeerData::AppendGekkoBundle(b, msg, static_cast<size_t>(length)))
      return;
  }
  std::vector<u8> pkt(static_cast<size_t>(length) + 1);
  pkt[0] = 'G';
  std::memcpy(pkt.data() + 1, data, static_cast<size_t>(length));
  SendRaw(slot, pkt);
}

// While one is open, what GekkoNet sends to a peer that takes 'B' datagrams waits and goes out as
// one datagram when the last one closes. Open around the GekkoNet calls of one frame (the network
// poll, the local input and the session update, microseconds apart): the frame's inputs, the ack
// of the peer's inputs that poll received and the checksum the previous update queued then
// travel together, one datagram a frame instead of about four. Never open one across emulation:
// the messages would wait for it.
struct GekkoBatch
{
  GekkoBatch()
  {
    std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
    ++s.gekko_batch;
  }
  ~GekkoBatch()
  {
    std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
    if (--s.gekko_batch == 0)
    {
      for (int slot = 0; slot < MAX_LOBBY_PLAYERS; ++slot)
        FlushGekkoBundle(slot);
    }
  }
  GekkoBatch(const GekkoBatch&) = delete;
  GekkoBatch& operator=(const GekkoBatch&) = delete;
};

// The loop top's held GekkoBatch (State::ei_batch_held) goes now.
void EiReleaseBatch()
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  if (!s.ei_batch_held)
    return;
  s.ei_batch_held = false;
  if (--s.gekko_batch == 0)
  {
    for (int slot = 0; slot < MAX_LOBBY_PLAYERS; ++slot)
      FlushGekkoBundle(slot);
  }
}

GekkoNetResult** GekkoReceive(int* length)
{
  std::lock_guard lk(s.gekko_rx_mutex);
  s.gekko_rx_ptrs.clear();
  while (!s.gekko_rx.empty())
  {
    auto& [slot, pkt] = s.gekko_rx.front();
    auto* r = static_cast<GekkoNetResult*>(std::malloc(sizeof(GekkoNetResult)));
    r->data_len = static_cast<unsigned int>(pkt.size());
    r->data = std::malloc(pkt.size());
    std::memcpy(r->data, pkt.data(), pkt.size());
    r->addr.data = std::malloc(2);
    std::memcpy(r->addr.data, s_gekko_addr[slot], 2);
    r->addr.size = 2;
    s.gekko_rx_ptrs.push_back(r);
    s.gekko_rx.pop_front();
  }
  *length = static_cast<int>(s.gekko_rx_ptrs.size());
  return s.gekko_rx_ptrs.data();
}

void GekkoFree(void* p)
{
  std::free(p);
}

picojson::value SyncBlockJson(const SyncBlock& b)
{
  picojson::object o;
  std::string hex;
  for (u8 c : b.game_frame)
    hex += fmt::format("{:02x}", c);
  o["game_frame"] = picojson::value(hex);
  o["app"] = picojson::value(static_cast<double>(b.app_counter));
  picojson::array rng;
  for (u32 v : b.rng)
    rng.emplace_back(static_cast<double>(v));
  o["rng"] = picojson::value(rng);
  o["serial"] = picojson::value(static_cast<double>(b.serial));
  if (b.has_start_pos)
  {
    picojson::array sp;
    for (u32 v : b.start_pos)
      sp.emplace_back(static_cast<double>(v));
    o["start_pos"] = picojson::value(sp);
  }
  return picojson::value(o);
}

std::optional<SyncBlock> SyncBlockFromJson(const picojson::value& v)
{
  // From the host: every field is checked before use (PeerData.h). A malformed block is ignored
  // as a whole; the joiner then waits at the barrier until the session times out.
  if (!v.is<picojson::object>())
    return std::nullopt;
  const auto& o = v.get<picojson::object>();
  SyncBlock b;
  const auto gf = o.find("game_frame");
  if (gf == o.end() || !gf->second.is<std::string>())
    return std::nullopt;
  const auto frame = PeerData::ParseHex(gf->second.get<std::string>(), b.game_frame.size());
  if (!frame)
    return std::nullopt;
  std::copy(frame->begin(), frame->end(), b.game_frame.begin());
  auto num = [&](const char* k) -> std::optional<u32> {
    const auto it = o.find(k);
    if (it == o.end())
      return 0u;
    const auto n = PeerData::JsonUInt(&it->second, 0xFFFFFFFF);
    return n ? std::optional<u32>(static_cast<u32>(*n)) : std::nullopt;
  };
  auto words = [&](const char* k, auto& out) -> std::optional<bool> {
    const auto it = o.find(k);
    if (it == o.end())
      return false;
    if (!it->second.is<picojson::array>() ||
        it->second.get<picojson::array>().size() != out.size())
    {
      return std::nullopt;
    }
    const auto& a = it->second.get<picojson::array>();
    for (size_t i = 0; i < out.size(); ++i)
    {
      const auto n = PeerData::JsonUInt(&a[i], 0xFFFFFFFF);
      if (!n)
        return std::nullopt;
      out[i] = static_cast<u32>(*n);
    }
    return true;
  };
  const auto app = num("app");
  const auto serial = num("serial");
  const auto rng = words("rng", b.rng);
  const auto sp = words("start_pos", b.start_pos);
  if (!app || !serial || !rng || !sp)
    return std::nullopt;
  b.app_counter = *app;
  b.serial = *serial;
  b.has_start_pos = *sp;
  b.valid = true;
  return b;
}

// ---- Lobby ----

// A whole number in [0, max] under key `k`, else `def` (a missing or malformed field).
u64 JsonNum(const picojson::object& o, const char* k, u64 max, u64 def)
{
  const auto it = o.find(k);
  if (it == o.end())
    return def;
  return PeerData::JsonUInt(&it->second, max).value_or(def);
}

// The alternate-stage word (GameplaySession.h): X with L is 0x440, sent as 0x40 and 4; a secret
// list's entry has nothing above its byte, whatever came with it.
static_assert(AslWord(0x40, 0x04) == 0x440 && AslLow(0x440) == 0x40 && AslHigh(0x440) == 0x04 &&
              AslWord(0xC1, 0x04) == 0xC1 && AslHigh(0xC1) == 0 && AslWord(0x10, 0xFF) == 0x1F10);

picojson::value LockJson(const LockIn& l)
{
  picojson::object o;
  o["ready"] = picojson::value(l.ready);
  o["css"] = picojson::value(static_cast<double>(l.css));
  o["kind"] = picojson::value(static_cast<double>(l.char_kind));
  o["costume"] = picojson::value(static_cast<double>(l.costume));
  o["stage"] = picojson::value(static_cast<double>(l.stage_pick));
  o["asl"] = picojson::value(static_cast<double>(AslLow(l.asl)));
  // Present (0 too) when this machine plays the buttons above the byte: the host then may set a
  // game up with them (SetupJson).
  if (l.asl_high)
    o["aslh"] = picojson::value(static_cast<double>(AslHigh(l.asl)));
  o["game"] = picojson::value(static_cast<double>(l.game));
  o["pv"] = picojson::value(Hex({l.port_values.begin(), l.port_values.end()}));
  o["team"] = picojson::value(static_cast<double>(l.team));
  // The special-mode picks (docs/design/special-rules.md), only when there are any: every other
  // lock-in is as before.
  if (std::any_of(l.port_extra.begin(), l.port_extra.end(), [](u8 b) { return b != 0; }))
    o["px"] = picojson::value(PortExtraHex(l.port_extra));
  if (!l.skin.empty())
    o["sk"] = picojson::value(l.skin);
  return picojson::value(o);
}

// A skin's ids from the peer (or a replay), "" when they are none.
std::string SkinFromJson(const picojson::object& o, const std::string& k)
{
  const auto it = o.find(k);
  return it != o.end() && it->second.is<std::string>() ? PeerData::SkinIds(it->second.get<std::string>()) :
                                                         std::string();
}

// The setup's skins by port ("sk").
std::array<std::string, MAX_LOBBY_PLAYERS> SetupSkins(const picojson::object& o)
{
  std::array<std::string, MAX_LOBBY_PLAYERS> out;
  if (const auto sk = o.find("sk"); sk != o.end() && sk->second.is<picojson::object>())
  {
    for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
      out[port] = SkinFromJson(sk->second.get<picojson::object>(), std::to_string(port));
  }
  return out;
}

// Special-mode picks from the peer: PeerData::PortExtraSentSize's bytes as hex (v9's 0x48, an
// older build's always, or up to the roster's last entry), zero after them; else none.
PortExtra PortExtraFromHex(const picojson::value* v)
{
  PortExtra px{};
  if (!v || !v->is<std::string>())
    return px;
  const std::string& hex = v->get<std::string>();
  if (hex.size() % 2 != 0 || !PeerData::PortExtraSizeOk(hex.size() / 2))
    return px;
  const auto bytes = PeerData::ParseHex(hex, hex.size() / 2);
  if (!bytes)
    return px;
  std::copy(bytes->begin(), bytes->end(), px.begin());
  // (A count past the entries sent would play the zero bytes after them: Mario.)
  const size_t sent = (bytes->size() - PeerData::PX_ROSTER) / PeerData::PX_ENTRY;
  if (px[PeerData::PX_ROSTER_COUNT] > sent)
    px[PeerData::PX_ROSTER_COUNT] = static_cast<u8>(sent);
  PeerData::SanitizePortExtra(px);
  return px;
}

// A team from the peer: 0-3 or none.
u8 TeamFromJson(const picojson::value* v)
{
  const auto t = PeerData::JsonUInt(v, 0xFF);
  return t && PeerData::ValidTeam(static_cast<u32>(*t)) ? static_cast<u8>(*t) : NO_TEAM;
}

// Port values from the peer: exactly PORT_VALUES_SIZE bytes of hex, else none (the defaults).
PortValues PortValuesFromHex(const picojson::value* v)
{
  PortValues pv{};
  if (!v || !v->is<std::string>())
    return pv;
  const auto bytes = PeerData::ParseHex(v->get<std::string>(), pv.size());
  if (!bytes)
    return pv;
  std::copy(bytes->begin(), bytes->end(), pv.begin());
  PeerData::SanitizePortValues(pv);
  return pv;
}

LockIn LockFromJson(const picojson::object& o)
{
  LockIn l;
  const auto r = o.find("ready");
  l.ready = r != o.end() && r->second.is<bool>() && r->second.get<bool>();
  l.css = static_cast<u8>(JsonNum(o, "css", 0xFF, 0xFF));
  l.char_kind = static_cast<u8>(JsonNum(o, "kind", 0xFF, 0xFF));
  l.costume = static_cast<u8>(JsonNum(o, "costume", 0xFF, 0));
  l.stage_pick = static_cast<u16>(JsonNum(o, "stage", 0xFFFF, NO_STAGE));
  const u8 asl_low = static_cast<u8>(JsonNum(o, "asl", 0xFF, 0));
  const auto aslh = o.find("aslh");
  const auto asl_high = aslh != o.end() ? PeerData::JsonUInt(&aslh->second, 0xFF) : std::nullopt;
  l.asl_high = asl_high.has_value();
  l.asl = AslWord(asl_low, static_cast<u8>(asl_high.value_or(0)));
  l.game = static_cast<u32>(JsonNum(o, "game", 0xFFFFFFFF, 0));
  const auto pv = o.find("pv");
  l.port_values = PortValuesFromHex(pv != o.end() ? &pv->second : nullptr);
  const auto team = o.find("team");
  l.team = TeamFromJson(team != o.end() ? &team->second : nullptr);
  const auto px = o.find("px");
  l.port_extra = PortExtraFromHex(px != o.end() ? &px->second : nullptr);
  l.skin = SkinFromJson(o, "sk");
  // A character, costume or stage the game cannot produce is not a lock-in: the peer is not
  // ready, and nothing of it reaches SESSION (the game would index its tables with it).
  if (!PeerData::ValidCharKind(l.char_kind) || !PeerData::ValidCostume(l.costume))
  {
    if (l.ready)
    {
      WARN_LOG_FMT(BRAWLBACK, "gprb lobby: peer lock-in refused (char {:#x}, costume {})",
                   l.char_kind, l.costume);
    }
    l.ready = false;
    l.char_kind = 0xFF;
    l.costume = 0;
  }
  if (l.stage_pick != NO_STAGE && l.stage_pick != STAGE_PENDING &&
      !PeerData::ValidStageKind(l.stage_pick))
  {
    WARN_LOG_FMT(BRAWLBACK, "gprb lobby: peer stage pick {:#x} refused", l.stage_pick);
    l.stage_pick = NO_STAGE;
    l.asl = 0;
  }
  return l;
}

picojson::value SetupJson(const MatchSetup& st)
{
  picojson::object o;
  o["game"] = picojson::value(static_cast<double>(st.game));
  o["stage"] = picojson::value(static_cast<double>(st.stage));
  o["asl"] = picojson::value(static_cast<double>(AslLow(st.asl)));
  if (AslHigh(st.asl))
    o["aslh"] = picojson::value(static_cast<double>(AslHigh(st.asl)));
  // Per present player, by port: [char kind, costume, port values] when the players sit on ports
  // 0..n-1 without teams (a 1v1, as before), else [char kind, costume, port values, team, port].
  bool short_form = true;
  for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
  {
    const auto& pl = st.players[port];
    if (pl.present && (port >= st.num_players || pl.team != NO_TEAM))
      short_form = false;
  }
  picojson::array players;
  for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
  {
    const auto& pl = st.players[port];
    if (!pl.present)
      continue;
    picojson::array p;
    p.emplace_back(static_cast<double>(pl.char_kind));
    p.emplace_back(static_cast<double>(pl.costume));
    p.emplace_back(Hex({pl.port_values.begin(), pl.port_values.end()}));
    if (!short_form)
    {
      p.emplace_back(static_cast<double>(pl.team));
      p.emplace_back(static_cast<double>(port));
    }
    players.emplace_back(p);
  }
  o["players"] = picojson::value(players);
  // The players' special-mode picks, by port, only for those who have any.
  picojson::object extra;
  for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
  {
    const auto& pl = st.players[port];
    if (pl.present && std::any_of(pl.port_extra.begin(), pl.port_extra.end(), [](u8 b) { return b != 0; }))
      extra[std::to_string(port)] = picojson::value(PortExtraHex(pl.port_extra));
  }
  if (!extra.empty())
    o["px"] = picojson::value(extra);
  // The players' skins, by port: for drawing only, so a machine from before leaves them out.
  picojson::object skins;
  for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
  {
    if (st.players[port].present && !st.players[port].skin.empty())
      skins[std::to_string(port)] = picojson::value(st.players[port].skin);
  }
  if (!skins.empty())
    o["sk"] = picojson::value(skins);
  if (st.teams)
    o["teams"] = picojson::value(true);
  if (st.teams && st.team_colors)
    o["teamColors"] = picojson::value(true);
  if (st.restore.valid)
  {
    // The agreed frame, its checksum, per port the stocks and the damage (the float's bits, so
    // every machine has the same value), and the timer.
    const Restore& r = st.restore;
    picojson::array stocks;
    std::vector<u8> damage;
    for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
    {
      stocks.emplace_back(static_cast<double>(r.stocks[port]));
      const u32 bits = std::bit_cast<u32>(r.damage[port]);
      for (int shift = 24; shift >= 0; shift -= 8)
        damage.push_back(static_cast<u8>(bits >> shift));
    }
    picojson::object rs;
    rs["f"] = picojson::value(static_cast<double>(r.frame));
    rs["c"] = picojson::value(static_cast<double>(r.checksum));
    rs["s"] = picojson::value(stocks);
    rs["d"] = picojson::value(Hex(damage));
    rs["t"] = picojson::value(static_cast<double>(r.frames_left));
    o["rs"] = picojson::value(rs);
  }
  return picojson::value(o);
}

// The host's restore values (SetupJson's "rs"): every value in the range the game can play, else
// none (the setup is then refused as a whole).
std::optional<Restore> RestoreFromJson(const picojson::value& v)
{
  if (!v.is<picojson::object>())
    return std::nullopt;
  const auto& o = v.get<picojson::object>();
  const auto field = [&](const char* k) -> const picojson::value* {
    const auto it = o.find(k);
    return it == o.end() ? nullptr : &it->second;
  };
  const auto frame = PeerData::JsonUInt(field("f"), 0x7FFFFFFF);
  const auto crc = PeerData::JsonUInt(field("c"), 0xFFFFFFFF);
  const auto left = PeerData::JsonUInt(field("t"), MAX_RESTORE_FRAMES);
  const picojson::value* stocks = field("s");
  const picojson::value* damage = field("d");
  if (!frame || !crc || !left || !stocks || !stocks->is<picojson::array>() ||
      stocks->get<picojson::array>().size() != MAX_LOBBY_PLAYERS || !damage ||
      !damage->is<std::string>())
  {
    return std::nullopt;
  }
  const auto bytes = PeerData::ParseHex(damage->get<std::string>(), 4 * MAX_LOBBY_PLAYERS);
  if (!bytes)
    return std::nullopt;
  Restore r;
  r.valid = true;
  r.frame = static_cast<s64>(*frame);
  r.checksum = static_cast<u32>(*crc);
  r.frames_left = static_cast<u32>(*left);
  for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
  {
    const auto n = PeerData::JsonUInt(&stocks->get<picojson::array>()[port], MAX_RESTORE_STOCKS);
    if (!n)
      return std::nullopt;
    r.stocks[port] = static_cast<u8>(*n);
    u32 bits = 0;
    for (int i = 0; i < 4; ++i)
      bits = (bits << 8) | (*bytes)[port * 4 + i];
    const float d = std::bit_cast<float>(bits);
    if (!(d >= 0.0f && d <= MAX_RESTORE_DAMAGE))
      return std::nullopt;
    r.damage[port] = d;
  }
  return r;
}

// The host's setup of a game. Every field is checked: a malformed setup is ignored as a whole
// (the joiner then waits for a valid one; nothing of it reaches SESSION).
std::optional<MatchSetup> SetupFromJson(const picojson::object& o)
{
  MatchSetup st;
  st.game = static_cast<u32>(JsonNum(o, "game", 0xFFFFFFFF, 0));
  st.stage = static_cast<u16>(JsonNum(o, "stage", 0xFFFF, NO_STAGE));
  st.asl = AslWord(static_cast<u8>(JsonNum(o, "asl", 0xFF, 0)),
                   static_cast<u8>(JsonNum(o, "aslh", 0xFF, 0)));
  const auto it = o.find("players");
  if (st.game == 0 || !PeerData::ValidStageKind(st.stage) || it == o.end() ||
      !it->second.is<picojson::array>() ||
      it->second.get<picojson::array>().size() > static_cast<size_t>(MAX_LOBBY_PLAYERS))
  {
    return std::nullopt;
  }
  // A team battle ("teams"): every player carries a team colour (0-2), and the host's DecideTeams
  // allowed the split; the joiner checks it the same way.
  const auto teams_it = o.find("teams");
  st.teams = teams_it != o.end() && teams_it->second.is<bool>() && teams_it->second.get<bool>();
  const auto colors_it = o.find("teamColors");
  st.team_colors = st.teams && colors_it != o.end() && colors_it->second.is<bool>() &&
                   colors_it->second.get<bool>();
  std::array<Online::GameSetup::Seat, Online::GameSetup::MAX_PORTS> seats{};
  u64 index = 0;
  for (const auto& p : it->second.get<picojson::array>())
  {
    // [kind, costume, pv] (port = index, no team), [kind, costume, pv, team] (port = index) or
    // [kind, costume, pv, team, port].
    const size_t n = p.is<picojson::array>() ? p.get<picojson::array>().size() : 0;
    if (n < 3 || n > 5)
      return std::nullopt;
    const auto& a = p.get<picojson::array>();
    const auto kind = PeerData::JsonUInt(&a[0], 0xFF);
    const auto costume = PeerData::JsonUInt(&a[1], 0xFF);
    const auto team = n >= 4 ? PeerData::JsonUInt(&a[3], 0xFF) : std::optional<u64>(NO_TEAM);
    const auto port = n == 5 ? PeerData::JsonUInt(&a[4], 0xFF) : std::optional<u64>(index);
    ++index;
    if (!kind || !costume || !team || !port || !PeerData::ValidCharKind(static_cast<u32>(*kind)) ||
        !PeerData::ValidCostume(static_cast<u32>(*costume)) ||
        !PeerData::ValidTeam(static_cast<u32>(*team)) || !PeerData::ValidPort(*port) ||
        st.players[*port].present)
    {
      return std::nullopt;
    }
    auto& pl = st.players[*port];
    pl.present = true;
    pl.char_kind = static_cast<u8>(*kind);
    pl.costume = static_cast<u8>(*costume);
    pl.port_values = PortValuesFromHex(&a[2]);
    pl.team = st.teams ? static_cast<u8>(*team) : NO_TEAM;
    if (st.teams && pl.team == NO_TEAM)
      return std::nullopt;
    seats[*port] = {true, pl.team};
    ++st.num_players;
  }
  if (st.teams && !Online::GameSetup::DecideTeams(true, seats).teams)
    return std::nullopt;
  if (st.num_players < 2)
    return std::nullopt;
  if (const auto rs = o.find("rs"); rs != o.end())
  {
    const auto r = RestoreFromJson(rs->second);
    if (!r)
      return std::nullopt;
    st.restore = *r;
  }
  if (const auto px = o.find("px"); px != o.end() && px->second.is<picojson::object>())
  {
    for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
    {
      const auto& xo = px->second.get<picojson::object>();
      const auto x = xo.find(std::to_string(port));
      if (x != xo.end() && st.players[port].present)
        st.players[port].port_extra = PortExtraFromHex(&x->second);
    }
  }
  const auto skins = SetupSkins(o);
  for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
  {
    if (st.players[port].present)
      st.players[port].skin = skins[port];
  }
  return st;
}

u32 NextGame()
{
  return s.match_index + 1;
}

// 2v2: which of the server's splits (most even first) the teams of `game` are: game 1 the most
// even, every later game the most even one that is not the last game's (the teams shuffle). A
// function of the game alone: every machine knows the next game's teams before it is set up.
size_t TwosSplitFor(u32 game)
{
  const size_t n = s.net_opts.twos_splits.size();
  return n > 1 && game >= 1 ? (game - 1) % 2 : 0;
}

bool LockedFor(const LockIn& l, u32 game)
{
  return l.ready && l.game == game && l.char_kind != 0xFF;
}

// The stages a match may be played on: the server's `stages` list for the mode (Slippi's
// allowed_stages, from get-ticket-resp), else P+'s legal list (Slippi also falls back to a default
// list when the server sends none).
const std::vector<u16>& AllowedStages()
{
  return s.net_opts.stages.empty() ? DefaultStages() : s.net_opts.stages;
}

// A room's games are sessions of their own (one match each), so a session's pool alone forgot
// every earlier game of the room: each drew from the whole list again, and a stage came back right
// after itself one game in N (bug report #584). The room's pool and last stage carry on here from
// one of its sessions to the next (ConnectOptions::stage_pool_key, the room's code), while its
// stage list stays the same. Every machine keeps it, the joiners from the host's setups, so a new
// room host goes on with the same pool. Under s.mutex.
struct RoomStagePool
{
  std::string key;
  std::vector<u16> allowed;
  std::vector<u16> pool;
  u16 last = NO_STAGE;
};
RoomStagePool s_room_pool;

// Slippi's getRandomStage (EXI_DeviceSlippi.cpp): a random stage from the pool, which is refilled
// from the allowed list when it runs out, and a stage played leaves the pool (NoteGameStage), so a
// set does not repeat a stage until every allowed stage has been played. Unlike Slippi's, the draw
// is never the last game's stage while the pool has another (else a refill could play the stage
// the last pool ended on again at once). Host only, under s.mutex.
u16 DrawRandomStage(u32 game)
{
  if (s.stage_pool.empty())
    s.stage_pool = AllowedStages();
  std::vector<u16> candidates;
  for (const u16 stage : s.stage_pool)
  {
    if (stage != s.last_stage)
      candidates.push_back(stage);
  }
  if (candidates.empty())
    candidates = s.stage_pool;
  std::mt19937 rng(s.session_seed ^ (game * 0x9E3779B9u));
  return candidates[std::uniform_int_distribution<size_t>(0, candidates.size() - 1)(rng)];
}

// A game's stage is set (drawn, picked, decided, received from the host, a runback), on every
// machine: it is the last stage, and it leaves the pool (refilled first if it ran out), so every
// machine's pool is the host's (a joiner cannot tell a draw from a pick). In a room's game
// (stage_pool_key) the room keeps both for its next game. Under s.mutex.
void NoteGameStage(u16 stage)
{
  s.last_stage = stage;
  if (s.stage_pool.empty())
    s.stage_pool = AllowedStages();
  if (const auto it = std::find(s.stage_pool.begin(), s.stage_pool.end(), stage);
      it != s.stage_pool.end())
  {
    s.stage_pool.erase(it);
  }
  if (!s.net_opts.stage_pool_key.empty())
    s_room_pool = {s.net_opts.stage_pool_key, AllowedStages(), s.stage_pool, stage};
}

std::mutex s_result_callback_mutex;
std::function<void(const GameResult&)> s_result_callback;
std::atomic<bool> s_quit_loses{false};  // SetQuitLoses
std::atomic<bool> s_quality_abort{false};  // SetQualityAbort
std::atomic<bool> s_quality_ignore_ping{false};  // SetQualityIgnorePing
std::atomic<bool> s_peer_answered{false};        // PeerAnswered
// The player's setting as it changed while Dolphin runs (SetInputDelay): a sequence number (0:
// never changed) << 8 | the setting - MIN_DELAY_SETTING (a profile or a number of frames).
std::atomic<u32> s_live_delay{0};
// The running game's input delay for other threads (CurrentInputDelay), -1 without one.
std::atomic<int> s_current_delay{-1};
std::atomic<bool> s_desync_recovery{false};  // SetDesyncRecovery
std::atomic<u32> s_desync_limit{0};  // SetDesyncLimit
std::function<StageDecision(u32)> s_stage_decider;  // under s_result_callback_mutex
picojson::object s_local_extra;                      // under s.mutex

StageDecision DecideStage(u32 game)
{
  std::function<StageDecision(u32)> d;
  {
    std::lock_guard lk(s_result_callback_mutex);
    d = s_stage_decider;
  }
  return d ? d(game) : StageDecision{};
}

// The values a game restarted after a desync takes from frame record `rec` (Restore), for the
// players of `st`. Under s.mutex.
Restore RestoreOf(const FrameRecord& rec, const MatchSetup& st)
{
  Restore r;
  r.valid = true;
  r.frame = rec.frame;
  r.checksum = rec.checksum;
  for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
  {
    if (!st.players[port].present)
      continue;
    const s32 stocks = static_cast<s32>(rec.stocks[port]);
    r.stocks[port] = static_cast<u8>(std::clamp<s32>(stocks, 0, MAX_RESTORE_STOCKS));
    const float d = std::bit_cast<float>(rec.damage[port]);
    r.damage[port] = d >= 0.0f ? std::min(d, MAX_RESTORE_DAMAGE) : 0.0f;  // NaN: 0
  }
  r.frames_left = std::min(rec.frames_left, MAX_RESTORE_FRAMES);
  return r;
}

// Host, under s.mutex, every player locked in for `game` after a desync where the game starts
// again (s.recovery): the desynced game's setup again (players, characters, stage), from the last
// session frame whose checksum is the same on every machine, in a row from the first frame all
// their lists have (s.recovery.list and the others' "dsr"; a frame no machine recorded ends the
// row). No such frame: the game starts from the beginning. False when the restart does not apply
// (the players changed): the usual setup then.
bool DecideRestart(u32 game, const std::array<const LockIn*, MAX_LOBBY_PLAYERS>& locks)
{
  const MatchSetup& prev = s.recovery.setup;
  for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
  {
    if ((locks[port] != nullptr) != prev.players[port].present)
    {
      WARN_LOG_FMT(BRAWLBACK, "gprb lobby: game {}: the players are not the desynced game's; "
                              "a new game instead",
                   game);
      s.recovery.pending = false;
      return false;
    }
  }
  const RecoveryList& own = s.recovery.list;
  std::vector<const RecoveryList*> lists{&own};
  bool all = true;
  ForEachPeer([&](int, const PeerView& p) {
    if (p.left)
      return;
    if (p.recovery && p.recovery->match == own.match)
      lists.push_back(&*p.recovery);
    else
      all = false;
  });
  if (!all)
    return true;  // a player's checksums have not come yet (they come with every state message)
  s64 lo = 0, hi = std::numeric_limits<s64>::max();
  for (const RecoveryList* l : lists)
  {
    lo = std::max(lo, l->from);
    hi = std::min(hi, l->from + static_cast<s64>(l->crcs.size()) - 1);
  }
  s64 agreed = -1;
  for (s64 f = lo; f <= hi; ++f)
  {
    const u32 c = own.crcs[static_cast<size_t>(f - own.from)];
    const bool same = c != 0 && std::all_of(lists.begin(), lists.end(), [&](const RecoveryList* l) {
                        return l->crcs[static_cast<size_t>(f - l->from)] == c;
                      });
    if (!same)
      break;
    agreed = f;
  }
  MatchSetup st = prev;
  st.game = game;
  // No agreed frame: the game's own start, which for a game that was itself restarted is its
  // restored values (frame 0, checksum 0: no frame record to compare).
  if (st.restore.valid)
  {
    st.restore.frame = 0;
    st.restore.checksum = 0;
  }
  const FrameRecord* rec =
      agreed >= 0 ? &s.history[static_cast<size_t>(agreed) % s.history.size()] : nullptr;
  if (rec && rec->frame == agreed)
    st.restore = RestoreOf(*rec, st);
  s.setup = st;
  NoteGameStage(st.stage);
  std::string what;
  for (int port = 0; port < MAX_LOBBY_PLAYERS && st.restore.valid; ++port)
  {
    if (st.players[port].present)
      what += fmt::format(", P{} {} stocks {:.2f}%", port + 1, st.restore.stocks[port], st.restore.damage[port]);
  }
  if (agreed >= 0)
  {
    INFO_LOG_FMT(BRAWLBACK, "gprb lobby: game {} setup: the desynced game again from frame {} "
                            "(checksum {:08x}, frames {}-{} compared on {} machines){}, {} frames left",
                 game, agreed, st.restore.checksum, lo, hi, lists.size(), what, st.restore.frames_left);
  }
  else
  {
    WARN_LOG_FMT(BRAWLBACK, "gprb lobby: game {} setup: the desynced game again from its start{} "
                            "(no frame of {}-{} is the same on all {} machines)",
                 game, st.restore.valid ? " (its restored values)" : "", lo, hi, lists.size());
  }
  return true;
}

// Under s.mutex: the ports that pick the next game's stage. Where anyone picks (Direct), every
// player still in the session, whatever the last game left (a loser, nobody after a quit).
u8 StagePickers()
{
  if (!s.net_opts.anyone_picks || s.mode != Mode::Network || s.local_slot < 0)
    return s.last_pickers;
  u8 ports = static_cast<u8>(1u << s.local_slot);
  ForEachPeer([&](int slot, const PeerView& p) {
    if (!p.left)
      ports |= static_cast<u8>(1u << slot);
  });
  return ports;
}

// Host, under s.mutex: once every player is locked in for the next game, decide its setup. The
// stage: the pick of the player who lost the last game (waited for), else random from the
// match's stage list (DrawRandomStage). Slippi: Unranked random (every game), Direct random for
// game 1 and then the loser's pick. A pick is taken as it is: Slippi does not restrict Direct's
// stage select, so the server's list only feeds the random stages.
void MaybeDecideSetup()
{
  const u32 game = NextGame();
  if (s.mode != Mode::Network || !IsHost() || s.phase != Phase::Connected ||
      s.setup.game == game || s.await_scene_exit)
  {
    return;
  }
  // By in-game port: this player and every other player still in the session.
  std::array<const LockIn*, MAX_LOBBY_PLAYERS> locks{};
  locks[s.local_slot] = &s.local_lock;
  bool all_seen = true;
  ForEachPeer([&](int slot, const PeerView& p) {
    if (p.left)
      return;
    all_seen = all_seen && p.seen;
    locks[slot] = &p.lock;
  });
  int count = 0;
  for (const LockIn* l : locks)
  {
    if (!l)
      continue;
    if (!LockedFor(*l, game))
      return;
    ++count;
  }
  if (!all_seen || count < 2)
    return;
  // After a desync where the game starts again: the same game, whatever the lock-ins say (the
  // characters stay locked on the CSS).
  if (s.recovery.pending && s.recovery.list.match + 1 == s.match_index && DecideRestart(game, locks))
    return;
  // Free-for-all or a team battle (the room's Teams switch, each player's lock-in team).
  std::array<Online::GameSetup::Seat, Online::GameSetup::MAX_PORTS> seats{};
  for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
  {
    if (locks[port])
      seats[port] = {true, locks[port]->team};
  }
  // 2v2 (docs/design/2v2.md): the server's splits, not the lock-ins (TwosSplitFor: every machine
  // shows the next game's teams on the CSS before it is set up).
  if (Twos())
  {
    const auto& split = s.net_opts.twos_splits[TwosSplitFor(game)];
    for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
    {
      if (locks[port])
        seats[port].team = split[port];
    }
  }
  const Online::GameSetup::TeamSetup teams = Online::GameSetup::DecideTeams(s.net_opts.teams, seats);
  if (teams.error != Online::GameSetup::SetupError::None)
  {
    if (s.setup_error != static_cast<u8>(teams.error))
    {
      NOTICE_LOG_FMT(BRAWLBACK, "gprb lobby: game {} not set up: {}", game,
                     Online::GameSetup::SetupErrorText(teams.error));
    }
    s.setup_error = static_cast<u8>(teams.error);
    return;
  }
  s.setup_error = 0;
  const StageDecision decided = DecideStage(game);
  if (decided.applies && decided.wait)
    return;
  // The stage pick: the last game's loser's (s.last_pickers: a 1v1's loser, both after a draw;
  // the game sends the lower port's), no one else's. A picker locks in with the character first
  // (STAGE_PENDING) and goes to the stage select once everyone is locked in: wait for that pick.
  // Where anyone picks (a room's ruleset, Direct: StagePickers) every player is a picker, all on
  // the stage select at once: the first pick this machine sees is played (this runs on every
  // lock-in heard and on our own, so the order is the order they arrive here; of picks that
  // arrive together, the lowest port's), and the setup, once decided, stays.
  const u8 pickers = StagePickers();
  std::array<u16, Online::GameSetup::MAX_PORTS> picks{NO_STAGE, NO_STAGE, NO_STAGE, NO_STAGE};
  bool pick_pending = false;
  for (size_t i = 0; i < locks.size(); ++i)
  {
    if (!locks[i])
      continue;
    // (Direct where anyone picks: game 1's lock-in is the search's, made before the session knew
    // the player picks; their game locks in again with the pick to come, so a lock-in without a
    // pick is waited for too.)
    if (locks[i]->stage_pick == STAGE_PENDING || (s.net_opts.anyone_picks && locks[i]->stage_pick == NO_STAGE))
      pick_pending = pick_pending || ((pickers >> i) & 1);
    else
      picks[i] = locks[i]->stage_pick;
  }
  const int pick_port = Online::GameSetup::StagePickPort(pickers, picks);
  if (!decided.applies && pick_pending && pick_port < 0)
    return;
  MatchSetup st;
  st.game = game;
  st.num_players = count;
  st.teams = teams.teams;
  st.team_colors = teams.teams && s.net_opts.team_colors;
  for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
  {
    if (const LockIn* l = locks[port])
      st.players[port] = {true, l->char_kind, l->costume, l->port_values, teams.team[port], l->port_extra, l->skin};
  }
  const LockIn* pick = pick_port >= 0 ? locks[pick_port] : nullptr;
  if (pick && s.net_opts.pick_from_stages)
  {
    // A room whose loser picks from the list: the game's stage select offers only those stages;
    // a pick that is not one of them (a game without that check) is drawn as without a pick.
    const auto& allowed = AllowedStages();
    if (std::find(allowed.begin(), allowed.end(), pick->stage_pick) == allowed.end())
    {
      WARN_LOG_FMT(BRAWLBACK, "gprb lobby: P{}'s stage pick {:#x} is not on the room's list; drawn instead",
                   pick_port + 1, pick->stage_pick);
      pick = nullptr;
    }
  }
  if (decided.applies)
  {
    st.stage = decided.stage;
    st.asl = decided.asl;
  }
  else if (pick)
  {
    st.stage = pick->stage_pick;
    // The alternate stage the held buttons select only where the match plays them; else the
    // stage's normal layout, whatever was held.
    st.asl = s.net_opts.alternate_stages ? pick->asl : 0;
  }
  else
  {
    st.stage = DrawRandomStage(game);
    st.asl = 0;
  }
  // The buttons above the asl byte (X, Y, START: the mods' alternates) only when every player's
  // machine plays them; else the byte, as a machine from before plays it (GameplaySession.h).
  if (AslHigh(st.asl) &&
      std::any_of(locks.begin(), locks.end(), [](const LockIn* l) { return l && !l->asl_high; }))
  {
    INFO_LOG_FMT(BRAWLBACK, "gprb lobby: game {}: alternate-stage buttons {:#x} played as {:#x} "
                            "(a player's game or Dolphin takes only the low byte)",
                 game, st.asl, AslLow(st.asl));
    st.asl = AslLow(st.asl);
  }
  s.setup = st;
  NoteGameStage(st.stage);
  std::string who;
  for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
  {
    const auto& pl = st.players[port];
    if (!pl.present)
      continue;
    who += fmt::format(", P{} {:#x}/{}", port + 1, pl.char_kind, pl.costume);
    if (pl.team != NO_TEAM)
      who += fmt::format(" team {}", pl.team);
  }
  INFO_LOG_FMT(BRAWLBACK, "gprb lobby: game {} setup: stage {:#x}{}{}", game, st.stage,
               decided.applies ? " (decided by the ranked game setup)" :
               pick            ? fmt::format(" (picked by P{})", pick_port + 1) :
                      fmt::format(" (random from {} stages, {})", AllowedStages().size(),
                                  s.net_opts.stages.empty() ? "P+ legal list" : "server list"),
               who);
}

// In a running match the 50 ms tick sends the state message only when it changed (then the next
// STATE_REPEATS ticks send it again, as a lost copy was replaced within 50 ms before) or after
// STATE_KEEPALIVE: it holds the menus' and barriers' steps, which do not change in a match, and
// GekkoNet carries the match itself. Before 2026-10-13 it went every 50 ms throughout (a joiner's
// about 430 bytes: 71 kbit/s, nearly half of its upload). The countdown and the start barrier
// send it the same way (their steps, at_start and go, are changes; the countdown's buttons go in
// "cd" messages): until bug report #817 the host's 822 bytes went as 2 datagrams every 50 ms
// there, beside the countdown's resends, about 143 datagrams a second to the other player in a
// countdown wait, and on a line that queues above some 100 a second (AT&T: #770, #797, #817) the
// wait grew to seconds and the round trip to 3 s.
constexpr int STATE_REPEATS = 2;
constexpr auto STATE_KEEPALIVE = std::chrono::milliseconds(500);

// A state message over this size goes without the voice mark (SetStateBulk): the host's at the
// barrier, with its sync block and task order (about 6 KB: a dozen pieces of
// PeerData::SMALL_DATAGRAM 20 times a second, over 1 Mbit/s). The character select's (about 800
// bytes, two pieces), a joiner's at the barrier (with its setup key, under 2 KB) and the match's
// stay marked.
constexpr size_t BULK_STATE_SIZE = 4 * PeerData::SMALL_FRAGMENT_PIECE;

// Our state message is large, or no longer (under s.mutex): the session's packets go unmarked
// while it is (Online/MatchQoS.h), as a whole-machine session's do while it sends a machine
// image: routers that queue by DSCP give voice a small share, and a burst over it is dropped.
// Bug report #731 (launcher 0.2.48, a Linux host, so DSCP 46, on a 4G router in Australia; a
// Windows joiner on a UK mobile network; 380 ms): after game 1 most of a room's games ended 7 s
// after the barrier, the joiner having dropped the host, as in bug reports #336 and #574 between
// the same two players and after both of their fixes. The character select's messages and the
// match's came through; the host's barrier message came whole after 2.6-4.7 s when it did, where
// a round trip would do: most of its pieces were lost. On prod, Linux hosts' two-player matches
// that never started a game went from 7.4 % (2026-10-25 to 11-18) to 11.0 % (11-19 to 12-14)
// once the mark was on, Windows hosts' from 6.3 % to 5.8 % (macOS: 10.8 % and 10.4 %). That the
// mark is what loses them is likely, not proven. CheckMarking's "for good" stays.
void SetStateBulk(bool bulk)
{
  if (s.state_bulk == bulk)
    return;
  s.state_bulk = bulk;
  if (s.unmarked)
    return;
  if (s.qos4)
    s.qos4->SetBulk(bulk);
  if (s.socket6)
    s.socket6->SetBulk(bulk);
}

// `tick`: from the network thread's 50 ms tick (else: a step a peer waits for, sent at once).
void SendState(bool tick = false)
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  picojson::object o;
  {
    const bool host = IsHost();
    o["t"] = picojson::value("st");
    o["v"] = picojson::value(1.0);
    // Takes GekkoNet's messages bundled ('B', GekkoBatch).
    o["gb"] = picojson::value(1.0);
    // Takes control messages in small datagrams (PeerData::SMALL_DATAGRAM).
    o["sp"] = picojson::value(1.0);
    // Takes input suggestions ('S', Gprb::Suggest).
    if (Suggest::Enabled())
      o["sg"] = picojson::value(1.0);
    o["host"] = picojson::value(host);
    o["slot"] = picojson::value(static_cast<double>(s.local_slot));
    o["name"] = picojson::value(s.net_opts.name);
    o["game"] = picojson::value(SConfig::GetInstance().GetGameID());
    o["sel"] = picojson::value(s.local_selections);
    o["match"] = picojson::value(static_cast<double>(s.match_index));
    if (host && s.have_seed)
      o["seed"] = picojson::value(static_cast<double>(s.session_seed));
    o["at_s"] = picojson::value(s.at_s);
    o["applied"] = picojson::value(s.applied);
    o["at_start"] = picojson::value(s.at_start);
    o["go"] = picojson::value(s.go);
    o["setup"] = picojson::value(fmt::format("{:016x}", s.setup_hash));
    if (s.at_s)
    {
      o["hold"] = picojson::value(static_cast<double>(s.hold));
      o["hold_after"] = picojson::value(true);
      // Takes every player's buttons during the countdown (CountdownInput).
      o["cdl"] = picojson::value(1.0);
    }
    // The setup hash's bytes while at the barrier (about 0.9 KB), so that a peer whose hash
    // differs logs which fields do (bug report #40: only the hashes were known).
    if (s.at_s && s.phase == Phase::Barrier && !s.setup_key.empty())
    {
      o["setup_key"] = picojson::value(Hex(s.setup_key));
      o["setup_start"] = picojson::value(static_cast<double>(s.setup_start));
      o["setup_cv"] = picojson::value(static_cast<double>(COUNTDOWN_INPUT_VERSION));
    }
    o["lock"] = LockJson(s.local_lock);
    if (host && s.setup.game != 0)
      o["match_setup"] = SetupJson(s.setup);
    o["winner"] = picojson::value(static_cast<double>(s.last_winner));
    if (s.slow_fps > 0)
      o["slow"] = picojson::value(std::round(s.slow_fps * 10) / 10);
    o["behind"] = picojson::value(s.behind);
    if (!s_local_extra.empty())
      o["x"] = picojson::value(s_local_extra);
    if (s.local_results && !InMatchPhase())
      o["rs"] = picojson::value(true);
    // The stage select's cursor (20 a second with the tick), for the others to draw.
    if (s.local_sss_cursor.on && !InMatchPhase())
    {
      const SssCursor& c = s.local_sss_cursor;
      o["sc"] = picojson::value(picojson::array{picojson::value(static_cast<double>(c.page)),
                                                picojson::value(static_cast<double>(c.x)),
                                                picojson::value(static_cast<double>(c.y)),
                                                picojson::value(static_cast<double>(c.turns))});
    }
    if (s.recovery.pending)
    {
      // After a desync where the game starts again: our checksums of the last confirmed frames
      // (8 hex digits each), for the host to find the last frame every machine agrees on.
      const RecoveryList& l = s.recovery.list;
      std::string crcs;
      crcs.reserve(l.crcs.size() * 8);
      for (const u32 c : l.crcs)
        crcs += fmt::format("{:08x}", c);
      picojson::object dsr;
      dsr["m"] = picojson::value(static_cast<double>(l.match));
      dsr["from"] = picojson::value(static_cast<double>(l.from));
      dsr["crc"] = picojson::value(crcs);
      o["dsr"] = picojson::value(dsr);
    }
    if (host && !s.init_block.empty())
    {
      o["init"] = picojson::value(Hex(s.init_block));
      o["init_match"] = picojson::value(static_cast<double>(s.init_match));
      if (s.init_marks)
        o["item_marks"] = picojson::value(static_cast<double>(*s.init_marks));
    }
    // The sync block and task order (about 5.5 KB, 5 datagrams) only until every joiner has
    // applied them: the host goes on into the countdown only then (all_applied), so from the
    // countdown on nobody reads them (a joiner keeps the copy it has until the match ends).
    // Before 2026-10-13 the host sent them with every state message of the match, 20 a second:
    // about 650 kbit/s, nearly all of the host's upload.
    const bool past_barrier = s.phase == Phase::Countdown || s.phase == Phase::StartBarrier ||
                              s.phase == Phase::Running;
    if (host && s.at_s && s.sync.valid && !past_barrier)
    {
      o["sync"] = SyncBlockJson(s.sync);
      o["ports"] = picojson::value(static_cast<double>(s.match_ports));
      picojson::array lists;
      for (const auto& l : s.task_order)
      {
        picojson::array names;
        for (const auto& n : l)
          names.emplace_back(n);
        lists.emplace_back(names);
      }
      o["tasks"] = picojson::value(lists);
      // Every port's countdown buttons, once every player's hold is in (joiners wait for them).
      if (s.holds_valid)
      {
        picojson::array holds;
        for (const u16 h : s.holds)
          holds.emplace_back(static_cast<double>(h));
        o["holds"] = picojson::value(holds);
        if (s.holds_until)
          o["holds_until"] = picojson::value(static_cast<double>(s.holds_until));
        if (s.cd_on)
          o["cd_ahead"] = picojson::value(static_cast<double>(s.cd_ahead));
      }
    }
  }
  std::string text = picojson::value(o).serialize();
  const auto now = Clock::now();
  if (text != s.state_sent)
    s.state_repeats = STATE_REPEATS;
  else if (tick &&
           (s.phase == Phase::Running || s.phase == Phase::Countdown ||
            s.phase == Phase::StartBarrier) &&
           s.state_repeats <= 0 && now - s.state_sent_at < STATE_KEEPALIVE)
    return;
  else if (tick && s.state_repeats > 0)
    --s.state_repeats;
  s.state_sent_at = now;
  if (text.size() > PeerData::MAX_CONTROL_SIZE && !s.state_size_logged)
  {
    // The others refuse a control message this large (PeerData::ParseControl).
    s.state_size_logged = true;
    const auto tasks = o.find("tasks");
    ERROR_LOG_FMT(BRAWLBACK,
                  "gprb: our state message is {} bytes, over the {} the other players accept "
                  "(task order {} bytes)",
                  text.size(), PeerData::MAX_CONTROL_SIZE,
                  tasks != o.end() ? tasks->second.serialize().size() : 0);
  }
  // A copy of the same text keeps its 'F' id and starts one piece further on (PeerData.h), so the
  // others put it together from the pieces of several copies: a path that passes only the first
  // pieces of a burst no longer loses every copy of the host's 4-6 piece state at the barrier.
  if (text != s.state_sent)
  {
    s.state_id = s.control_id.fetch_add(1);
    s.state_first = 0;
  }
  else
  {
    ++s.state_first;
  }
  SetStateBulk(text.size() > BULK_STATE_SIZE);
  const size_t datagrams = SendControlCopy(text, s.state_id, s.state_first);
  s.state_sent = std::move(text);
  if (datagrams > 1 && !s.split_logged)
  {
    s.split_logged = true;
    bool small = false;
    ForEachPeer([&](int, const PeerView& p) { small |= !p.left && p.small_pieces; });
    INFO_LOG_FMT(BRAWLBACK, "gprb: our state message is {} bytes: sent as {} datagrams of at most {}",
                 s.state_sent.size(), datagrams,
                 small ? PeerData::SMALL_DATAGRAM : PeerData::MAX_DATAGRAM);
  }
}

// The port a control packet from `from:from_port` belongs to (under s.mutex), or -1. Once a
// peer's address is confirmed only that address counts. Before that, the first message that
// claims the peer's port (its "slot"; a 1v1 has only one peer to claim) from a matching address
// confirms it: with matchmaking only from the peer's IP (its port may differ behind a NAT),
// without (harness sessions, `gprb_connect` with no address) from anywhere.
int ControlSender(const picojson::object& o, const sf::IpAddress& from, u16 from_port)
{
  if (const int slot = SlotOf(from, from_port); slot >= 0)
    return slot;
  int claim = -1;
  if (s.ported)
  {
    const auto it = o.find("slot");
    const auto n = PeerData::JsonUInt(it != o.end() ? &it->second : nullptr, 0xFF);
    if (!n || !PeerData::ValidPort(*n))
      return -1;
    claim = static_cast<int>(*n);
  }
  else
  {
    claim = FirstPeer();
  }
  if (claim < 0 || claim == s.local_slot || !s.peers[claim].expected)
    return -1;
  PeerView& p = s.peers[claim];
  if (p.confirmed || (p.ip && *p.ip != from))
    return -1;
  p.ip = from;
  p.port = from_port;
  p.confirmed = true;
  return claim;
}

// `slot` has left the session (under s.mutex). Fewer than two players left: the session ends
// (in a match on the CPU thread, at the next loop top). Otherwise a match of 3-4 players goes on
// without it: GekkoNet is told on the CPU thread, and the remaining peers agree on the frame its
// input ends (GekkoNet's disconnect claims); the next game is set up without it.
// A 2v2 session (ConnectOptions::twos_splits, docs/design/2v2.md).
bool Twos()
{
  return s.mode == Mode::Network && !s.net_opts.twos_splits.empty();
}

// The leave reasons a 2v2 session sends: this player did not ready up in time, and its group
// broke up (it ends because another player left: the others hear it from that player too).
constexpr char TWOS_READY_TIMEOUT[] = "2v2 ready timeout";
constexpr char TWOS_GROUP_ENDED[] = "2v2 group ended";
// The error (and so the leave reason) of a session that gave up on players it never heard from:
// its connect to them failed. Another session ending on it passes the words on in its own.
constexpr char NEVER_HEARD_FROM[] = "never heard from ";

// A player as a 2v2 notice names them: their display name (their state messages'), else "P<n>".
std::string PeerName(int slot)
{
  const std::string& n = s.peers[slot].name;
  return n.empty() ? fmt::format("P{}", slot + 1) : n;
}

// 2v2: the session ends for this player (the first end's notice is kept), and the others are told.
void EndTwos(TwosEndKind kind, std::string text, u8 avoid = 0)
{
  if (s.twos_end.kind == TwosEndKind::None)
  {
    s.twos_end = {kind, std::move(text), avoid};
    INFO_LOG_FMT(BRAWLBACK, "gprb 2v2: the group ended: {} ({})", s.twos_end.text,
                 kind == TwosEndKind::Search ? "searching again" : "back to the party");
  }
  if (!s.leave_sent)
    SendLeave(TWOS_GROUP_ENDED);
  s.phase = Phase::Ended;
  s.twos_ready_until.reset();
}

void OnPeerLeft(int slot, const std::string& reason)
{
  PeerView& p = s.peers[slot];
  if (!p.expected || p.left)
    return;
  p.left = true;
  p.left_reason = reason;
  p.drop_requested = true;
  UpdateSuggestPeers();
  const int active = ActivePlayers();
  INFO_LOG_FMT(BRAWLBACK, "gprb: P{} left the session ({}); {} player(s) left", slot + 1, reason,
               active);
  {
    picojson::object ev;
    ev["type"] = picojson::value("left");
    ev["port"] = picojson::value(static_cast<double>(slot + 1));
    ev["reason"] = picojson::value(reason);
    Replay::AddEvent(s.current_frame, ev);
  }
  if (active < 2 && !s.peer_left)
  {
    s.peer_left = true;
    s.peer_left_reason = reason;
  }
  // 2v2: the four play together or not at all. Between games (and before the first) the group
  // breaks up at once: whoever is ready for the next game searches again, the others are back on
  // their party's CSS. In a match the others play it out (the leaver's fighter leaves at the agreed
  // frame) and the group breaks up when it ends (EndRunning).
  if (Twos() && !InMatchPhase() && s.phase != Phase::Ended && s.phase != Phase::Error &&
      s.phase != Phase::Idle)
  {
    const bool timeout = reason.find(TWOS_READY_TIMEOUT) != std::string::npos;
    const bool relay = reason.find(TWOS_GROUP_ENDED) != std::string::npos;
    std::string text = relay   ? std::string("The group broke up") :
                       timeout ? PeerName(slot) + " didn't ready" :
                                 PeerName(slot) + " left";
    // Before game 1 every player has searched to get here: they all search again (not only the
    // ones ready, as between games).
    const bool search = NextGame() <= 1 || LockedFor(s.local_lock, NextGame());
    EndTwos(search ? TwosEndKind::Search : TwosEndKind::Idle, std::move(text));
  }
  // A match of 3-4 whose first game has not started: the player left because its connect to
  // another one failed (its session never heard from that player). The players who heard
  // everyone played on without the two (prod 2026-12-07, room WZBV: P2 and P4 never heard each
  // other and were back on the room's CSS, "Could not connect", while P1 and P3 played the 2v2 as
  // a 1v1). They play together or not at all, as when the connect fails before the session
  // (Rooms' room-unreachable): this session ends too, and tells the others. A player who quits
  // while the match loads still leaves the others to play (test_room_player_quits_while_the_match_loads).
  int session_players = 1;
  ForEachPeer([&](int, const PeerView&) { ++session_players; });
  if (!Twos() && session_players >= 3 && s.match_index == 0 && s.start_abort.empty() &&
      reason.find(NEVER_HEARD_FROM) != std::string::npos &&
      (s.phase == Phase::Connecting || s.phase == Phase::Connected || s.phase == Phase::Barrier))
  {
    s.start_abort = PeerData::LeaveReason(
        fmt::format("P{} left before the match: {}", slot + 1, reason));
    WARN_LOG_FMT(BRAWLBACK, "gprb: {}: the match does not start without them", s.start_abort);
    // At the barrier the game's thread ends it (OnLoopTop); before, the network thread does.
    if (s.phase != Phase::Barrier)
    {
      s.error = s.start_abort;
      s.phase = Phase::Error;
    }
  }
}

// The host's task order (a peer's control message, or a replay's setup): lists of names, sizes
// capped; a name too long reads "?" (ApplyTaskOrder then finds the sets differ).
std::optional<std::vector<std::vector<std::string>>> TaskListsFromJson(const picojson::value& v)
{
  if (!v.is<picojson::array>() || v.get<picojson::array>().size() > PeerData::MAX_TASK_LISTS)
    return std::nullopt;
  std::vector<std::vector<std::string>> lists;
  for (const auto& l : v.get<picojson::array>())
  {
    if (!l.is<picojson::array>() || l.get<picojson::array>().size() > PeerData::MAX_TASKS_PER_LIST)
      return std::nullopt;
    std::vector<std::string> names;
    for (const auto& n : l.get<picojson::array>())
    {
      if (n.is<std::string>() && n.get<std::string>().size() <= PeerData::MAX_TASK_NAME_LEN)
        names.push_back(n.get<std::string>());
      else
        names.push_back("?");
    }
    lists.push_back(std::move(names));
  }
  return lists;
}

// The generator of an rng call (State::RngCall::rng) as the log names it.
std::string RngGenName(u32 rng)
{
  if (rng == Addr::MTRAND_DEFAULT_SEED - 4)
    return "mtRand";
  if (rng == Addr::MTRAND_OTHER_SEED - 4)
    return "mtRandOther";
  return fmt::format("{:08x}", rng);
}

// How many draws of the game's LCG (mtRand: s * 0x41C64E6D + 0x3039 mod 2^31) take seed `from`
// to `to`, either way: + ahead, - behind; nullopt: not within `max` draws.
std::optional<s64> RngDraws(u32 from, u32 to, s64 max = 100000)
{
  u32 a = from & 0x7fffffff, b = to & 0x7fffffff;
  for (s64 n = 0; n <= max; ++n)
  {
    if (a == (to & 0x7fffffff))
      return n;
    if (b == (from & 0x7fffffff))
      return -n;
    a = (a * 0x41C64E6Du + 0x3039u) & 0x7fffffff;
    b = (b * 0x41C64E6Du + 0x3039u) & 0x7fffffff;
  }
  return std::nullopt;
}

// A peer's parts of the desync frame (SendDesync's "p") beside this machine's own record of that
// frame: the rng seeds (and how many draws apart), each fighter whose values differ, and the
// peer's rng calls of the frame and the 3 before it, as LogRngCalls logs ours. Once a match.
// Everything in `p` comes from the network: what does not parse is left out.
void LogPeerDesync(int slot, s64 frame, const picojson::object& p)
{
  if (s.peer_desync_logged)
    return;
  s.peer_desync_logged = true;
  auto u32_of = [](const picojson::value& v) -> std::optional<u32> {
    const auto n = PeerData::JsonUInt(&v, 0xFFFFFFFF);
    return n ? std::optional<u32>(static_cast<u32>(*n)) : std::nullopt;
  };
  auto u32s = [&](const picojson::value* v, size_t n) -> std::optional<std::vector<u32>> {
    if (!v || !v->is<picojson::array>() || v->get<picojson::array>().size() != n)
      return std::nullopt;
    std::vector<u32> out;
    for (const auto& x : v->get<picojson::array>())
    {
      const auto u = u32_of(x);
      if (!u)
        return std::nullopt;
      out.push_back(*u);
    }
    return out;
  };
  auto get = [&](const char* k) -> const picojson::value* {
    const auto it = p.find(k);
    return it == p.end() ? nullptr : &it->second;
  };
  const FrameRecord& ours = s.history[static_cast<size_t>(frame) % s.history.size()];
  const bool have_ours = ours.frame == frame;
  const auto rng = u32s(get("r"), 3);
  const auto fc = get("fc") ? u32_of(*get("fc")) : std::nullopt;
  if (rng && fc)
  {
    WARN_LOG_FMT(BRAWLBACK, "gprb: P{}'s parts of frame {}: rng {:08x} {:08x} {:08x}, fighters {:08x}",
                 slot + 1, frame, (*rng)[0], (*rng)[1], (*rng)[2], *fc);
    if (have_ours)
    {
      WARN_LOG_FMT(BRAWLBACK, "gprb: our parts of frame {}: rng {:08x} {:08x} {:08x}, fighters {:08x}",
                   frame, ours.rng[0], ours.rng[1], ours.rng[2], ours.fighters_crc);
      for (int k = 0; k < 2; ++k)
      {
        if ((*rng)[k] == ours.rng[k])
          continue;
        const auto d = RngDraws(ours.rng[k], (*rng)[k]);
        WARN_LOG_FMT(BRAWLBACK, "gprb: P{}'s {} is {}", slot + 1, k == 0 ? "mtRand" : "mtRandOther",
                     !d       ? std::string("not within 100000 draws of ours") :
                     *d > 0   ? fmt::format("{} draws ahead of ours", *d) :
                                fmt::format("{} draws behind ours", -*d));
      }
    }
    else
    {
      WARN_LOG_FMT(BRAWLBACK, "gprb: our parts of frame {}: not kept", frame);
    }
  }
  if (const auto* fs = get("fs"); fs && fs->is<picojson::array>() &&
                                  fs->get<picojson::array>().size() == ours.fighters.size())
  {
    const auto& arr = fs->get<picojson::array>();
    auto text = [](const auto& f) {
      return fmt::format("instance {} damage {} stocks {} x {} y {} status {}", f[0],
                         std::bit_cast<float>(f[1]), f[2], std::bit_cast<float>(f[3]),
                         std::bit_cast<float>(f[4]), f[5]);
    };
    for (size_t port = 0; port < arr.size(); ++port)
    {
      const auto theirs = u32s(&arr[port], ours.fighters[port].size());
      if (!theirs || (have_ours && std::equal(theirs->begin(), theirs->end(),
                                              ours.fighters[port].begin())))
      {
        continue;
      }
      WARN_LOG_FMT(BRAWLBACK, "gprb: fighter P{} at frame {}: P{}'s {}; ours {}", port + 1, frame,
                   slot + 1, text(*theirs),
                   have_ours ? text(ours.fighters[port]) : std::string("not kept"));
    }
  }
  if (const auto* rc = get("rc"); rc && rc->is<picojson::array>())
  {
    WARN_LOG_FMT(BRAWLBACK, "gprb: P{}'s rng calls before the desync at frame {}:", slot + 1, frame);
    const auto& frames = rc->get<picojson::array>();
    for (size_t i = 0; i < std::min<size_t>(frames.size(), 4); ++i)
    {
      if (!frames[i].is<picojson::array>() || frames[i].get<picojson::array>().size() != 4)
        continue;
      const auto& fr = frames[i].get<picojson::array>();
      const auto f = PeerData::JsonUInt(&fr[0], 1u << 30);
      const auto count = u32_of(fr[1]);
      if (!f || !count || !fr[2].is<bool>() || !fr[3].is<picojson::array>())
        continue;
      WARN_LOG_FMT(BRAWLBACK, "gprb: P{}'s rng frame {}: {} calls ({} pass)", slot + 1, *f, *count,
                   fr[2].get<bool>() ? "first" : "again");
      const auto& calls = fr[3].get<picojson::array>();
      for (size_t j = 0; j < std::min<size_t>(calls.size(), 16); ++j)
      {
        const auto c = u32s(&calls[j], 8);
        if (!c)
          continue;
        WARN_LOG_FMT(BRAWLBACK,
                     "gprb: P{}'s rng frame {} #{}: {} state {:08x} lr {:08x} < {:08x} < {:08x} < "
                     "{:08x} < {:08x} < {:08x}",
                     slot + 1, *f, j, RngGenName((*c)[0]), (*c)[1], (*c)[2], (*c)[3], (*c)[4],
                     (*c)[5], (*c)[6], (*c)[7]);
      }
      if (*count > calls.size())
        WARN_LOG_FMT(BRAWLBACK, "gprb: P{}'s rng frame {}: {} more calls not sent", slot + 1, *f,
                     *count - calls.size());
    }
  }
}

// The voice mark (Online/MatchQoS.h) goes off for the rest of the session when, this long into
// it, a player has not been heard or has answered none of our pings (bug report #578: two
// players who each played others had every session between them end on "nothing from P2",
// right after their matchmaking connect had worked both ways in 80 ms; DSCP 56, Windows' voice
// mark, is network control's class, and a router or network that drops it on the way in would
// do exactly that). A session's players hear each other within a round trip, so this costs
// nothing when the mark is harmless.
constexpr std::chrono::milliseconds UNMARK_AFTER{3000};

// The voice mark goes off for the rest of the session also when a wait for the other players'
// countdown buttons or match inputs lasts this long (UnmarkDue). Bug report #770 (Windows 10,
// wired, launcher 0.2.49): every Unranked game, against opponents who played everyone else,
// crawled through the countdown at a few frames a second (waits of 0.3 to 5.6 s for the host's
// countdown buttons; GekkoNet's handshake took 2 s and 13 s where it takes about 0.3) until the
// player closed the window, and on EmissaryRecomp too. The lobby's messages and pings came
// through at once (the peer heard 40-80 ms into the session), so CheckMarking kept the mark; the
// round trip went from about 100 ms at the connect to 1.4 s once the session's traffic grew. A
// queue or policer for DSCP 56 (network control's class) that passes a trickle and holds back or
// drops the rest would do that, and other peer-to-peer games played fine on that line. Not proven
// to be the mark; the countdown's wait line says which way the buttons stalled. In 261
// countdowns of 15 other players' logs (bug reports #738-#768), 2 waits reached 0.5 s.
constexpr double UNMARK_WAIT_MS = 500;

// Our packets go without the voice mark for the rest of the session (under s.mutex).
void Unmark(std::string_view why)
{
  if (s.unmarked)
    return;
  s.unmarked = true;
  if (s.qos4)
    s.qos4->SetBulk(true);
  if (s.socket6)
    s.socket6->SetBulk(true);
  WARN_LOG_FMT(BRAWLBACK,
               "gprb: {}: our packets go unmarked from now on (no voice priority mark; some "
               "routers drop marked packets)",
               why);
}

// A wait for the other players, `ms` long so far, turns the mark off (under s.mutex): see
// UNMARK_WAIT_MS.
bool UnmarkDue(double ms)
{
  return !s.unmarked && s.mode == Mode::Network && ms >= UNMARK_WAIT_MS;
}

void CheckMarking(Clock::time_point now)
{
  if (s.marking_checked || s.mode != Mode::Network || now - s.connecting_since < UNMARK_AFTER ||
      (s.phase != Phase::Connecting && s.phase != Phase::Connected))
  {
    return;
  }
  s.marking_checked = true;
  std::string list;
  ForEachPeer([&](int slot, const PeerView& p) {
    if (p.left || (p.seen && p.pongs_in > 0))
      return;
    list += fmt::format("{}P{} ({})", list.empty() ? "" : ", ", slot + 1,
                        !p.seen ? "not heard" : "none of our pings answered");
  });
  if (list.empty())
    return;
  Unmark(fmt::format("{} ms into the session, {}", UNMARK_AFTER.count(), list));
}

// A packet from an address that is not a player's, dropped (under s.mutex).
void NoteForeign(const sf::IpAddress& from, u16 from_port)
{
  ++s.foreign_packets;
  if (s.first_foreign.empty())
    s.first_foreign = EndpointText(from, from_port);
}

void HandleControl(std::string_view text, const sf::IpAddress& from, u16 from_port)
{
  // Everything here comes from the other players' machines (or anyone who can send UDP to this
  // port): sizes, depth and every value are checked before use (PeerData.h).
  const auto parsed = PeerData::ParseControl(text);
  if (!parsed)
    return;
  const auto& o = *parsed;
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  const int slot = ControlSender(o, from, from_port);
  if (slot < 0)
  {
    NoteForeign(from, from_port);
    return;
  }
  if (const auto t = o.find("t"); t != o.end() && t->second.is<std::string>() &&
                                  t->second.get<std::string>() == "leave")
  {
    // "abort": "quality": the peer aborted the match for its quality (UpdateMatchQuality), and
    // this machine ends it the same way. Only where it is checked (Ranked) and in a match.
    if (const auto a = o.find("abort"); a != o.end() && a->second.is<std::string>() &&
                                        a->second.get<std::string>() == "quality" &&
                                        s_quality_abort && ActivePlayers() == 2 &&
                                        InMatchPhase() && !s.peer_left)
    {
      s.quality_cause = PeerData::RunCause(s.quality_cause_debt);
      INFO_LOG_FMT(BRAWLBACK, "gprb: P{} aborted the match: its quality is low (here: {})",
                   slot + 1, PeerData::QualityCauseName(s.quality_cause));
      s.quality_aborted = true;
      OnPeerLeft(slot, QUALITY_ABORT_REASON);
      return;
    }
    // "why": its session gave up (older builds send no reason).
    const auto why = o.find("why");
    OnPeerLeft(slot, why != o.end() && why->second.is<std::string>() ?
                         "peer gave up: " + PeerData::LeaveReason(why->second.get<std::string>()) :
                         std::string("peer left"));
    return;
  }
  if (const auto t = o.find("t"); t != o.end() && t->second.is<std::string>() &&
                                  t->second.get<std::string>() == "desync")
  {
    const auto m = o.find("m");
    // Its parts (SendDesync's second message), this match's or, when ours already ended on it,
    // the last one's: logged beside ours.
    if (const auto f = o.find("f"), pp = o.find("p");
        m != o.end() && m->second.is<double>() && f != o.end() && pp != o.end() &&
        pp->second.is<picojson::object>())
    {
      const auto mi = PeerData::JsonUInt(&m->second, 0xFFFFFFFF);
      const auto fi = PeerData::JsonUInt(&f->second, 1u << 30);
      if (mi && fi &&
          (*mi == s.match_index || (*mi + 1 == s.match_index && s.phase != Phase::Running)))
        LogPeerDesync(slot, static_cast<s64>(*fi), pp->second.get<picojson::object>());
    }
    if (s.phase == Phase::Running && !s.desync_end && m != o.end() && m->second.is<double>() &&
        m->second.get<double>() == static_cast<double>(s.match_index))
    {
      const auto f = o.find("f");
      if (f != o.end() && f->second.is<double>() && f->second.get<double>() >= 0 &&
          f->second.get<double>() < 1e9)
      {
        s.desync_frame = static_cast<s64>(f->second.get<double>());
      }
      s.desync_end = true;
      WARN_LOG_FMT(BRAWLBACK, "gprb: the peer found the game states differ from frame {}: the game ends",
                   s.desync_frame);
    }
    return;
  }
  if (const auto t = o.find("t"); t != o.end() && t->second.is<std::string>() &&
                                  t->second.get<std::string>() == "cd")
  {
    HandleCountdownInput(slot, o);
    return;
  }
  auto& p = s.peers[slot];
  if (p.left)
    return;  // a peer that left stays gone (its last packets may still arrive)
  const bool first = !p.seen;
  p.seen = true;
  p.last_heard = Clock::now();
  p.rx_other_at_heard = p.rx_other;
  p.rx_pieces_at_heard = p.rx_pieces;
  p.foreign_at_heard = s.foreign_packets;
  p.rx_max_since_heard = 0;
  if (p.kept_by_datagrams)
  {
    p.kept_by_datagrams = false;
    INFO_LOG_FMT(BRAWLBACK, "gprb: P{}'s messages come whole again", slot + 1);
  }
  auto get = [&](const char* k) -> const picojson::value* {
    const auto it = o.find(k);
    return it == o.end() ? nullptr : &it->second;
  };
  if (const auto* x = get("name"); x && x->is<std::string>())
    p.name = PeerData::TruncateName(x->get<std::string>());
  // Its PC is falling behind (UpdateSlowNotice): its frame rate; absent when it is not, and from
  // builds before 2026-10-12.
  {
    const auto* x = get("slow");
    p.slow_fps = x && x->is<double>() && x->get<double>() > 0 && x->get<double>() < 60 ?
                     x->get<double>() :
                     0;
  }
  if (const auto* x = get("behind"); x && x->is<bool>())
    p.behind = x->get<bool>();
  if (const auto* x = get("gb"); x && x->is<double>())
    p.gekko_bundles = x->get<double>() >= 1;
  if (const auto* x = get("sp"); x && x->is<double>())
    p.small_pieces = x->get<double>() >= 1;
  if (const auto* x = get("sg"); x && x->is<double>() && (x->get<double>() >= 1) != p.suggestions)
  {
    p.suggestions = x->get<double>() >= 1;
    UpdateSuggestPeers();
  }
  // The decider: the first peer that says it is, unless the host was configured.
  if (const auto* x = get("host"); x && x->is<bool>())
    p.claims_host = x->get<bool>();
  if (p.claims_host && s.host_slot < 0 && !s.net_opts.host)
  {
    s.host_slot = slot;
    INFO_LOG_FMT(BRAWLBACK, "gprb: P{} is the host", slot + 1);
  }
  const bool from_host = slot == HostSlot() && !IsHost();
  if (const auto* x = get("sel"); x && x->is<picojson::object>())
    p.selections = x->get<picojson::object>();
  // The barriers' steps, logged as each player reaches them (once per match each).
  const bool was_at_s = p.at_s, was_applied = p.applied, was_at_start = p.at_start;
  if (const auto* x = get("at_s"); x && x->is<bool>())
    p.at_s = x->get<bool>();
  if (const auto* x = get("applied"); x && x->is<bool>())
    p.applied = x->get<bool>();
  if (const auto* x = get("at_start"); x && x->is<bool>())
    p.at_start = x->get<bool>();
  if (p.at_s && !was_at_s)
    INFO_LOG_FMT(BRAWLBACK, "gprb: P{} is at the barrier", slot + 1);
  if (p.applied && !was_applied && slot != HostSlot())
    INFO_LOG_FMT(BRAWLBACK, "gprb: P{} applied the host's sync block", slot + 1);
  if (p.at_start && !was_at_start)
    INFO_LOG_FMT(BRAWLBACK, "gprb: P{} is at the start barrier", slot + 1);
  if (const auto* x = get("go"); x && x->is<bool>())
    p.go = x->get<bool>();
  if (const auto n = PeerData::JsonUInt(get("match"), 0xFFFFFFFF))
    p.match_index = static_cast<u32>(*n);
  // Its held buttons at the barrier (start-of-match hotkeys, CountdownSlots).
  if (const auto n = PeerData::JsonUInt(get("hold"), 0xFFFF);
      n && p.at_s && p.match_index == s.match_index)
  {
    p.hold = static_cast<u16>(*n);
    p.hold_valid = true;
    const auto* after = get("hold_after");
    p.hold_after = after && after->is<bool>() && after->get<bool>();
    const auto cdl = PeerData::JsonUInt(get("cdl"), 0xFF);
    p.cd_ok = cdl && *cdl >= 1;
  }
  if (const auto* x = get("init"); x && x->is<std::string>())
  {
    // Exactly the block's size, or nothing (the joiner then waits for a valid one).
    const auto b = PeerData::ParseHex(x->get<std::string>(), PeerData::INIT_BLOCK_SIZE);
    const auto m = PeerData::JsonUInt(get("init_match"), 0xFFFFFFFF);
    if (b && m)
    {
      p.init_block = *b;
      p.init_match = static_cast<s64>(*m);
      const auto marks = PeerData::JsonUInt(get("item_marks"), 0xFF);
      p.init_marks = marks ? std::optional<u8>(static_cast<u8>(*marks)) : std::nullopt;
    }
  }
  if (const auto* x = get("setup"); x && x->is<std::string>())
  {
    if (const auto h = PeerData::ParseHex(x->get<std::string>(), 8))
    {
      u64 v = 0;
      for (u8 c : *h)
        v = (v << 8) | c;
      p.setup_hash = v;
    }
  }
  // Kept until the next one: our barrier may fail after the peer has moved on from it.
  if (const auto* x = get("setup_key"); x && x->is<std::string>())
  {
    const std::string& hex = x->get<std::string>();
    if (const auto k = PeerData::ParseHex(hex, std::min<size_t>(hex.size() / 2, 4096)))
    {
      p.setup_key = *k;
      const auto sf = PeerData::JsonUInt(get("setup_start"), 0xFFFFFFFF);
      const auto cv = PeerData::JsonUInt(get("setup_cv"), 0xFF);
      p.setup_start = sf ? std::optional<u32>(static_cast<u32>(*sf)) : std::nullopt;
      p.setup_cv = cv ? std::optional<u32>(static_cast<u32>(*cv)) : std::nullopt;
    }
  }
  if (const auto* x = get("lock"); x && x->is<picojson::object>())
    p.lock = LockFromJson(x->get<picojson::object>());
  {
    const auto* x = get("rs");
    p.results = x && x->is<bool>() && x->get<bool>();
  }
  // Its stage select cursor: a page and position the stage select can have, else none.
  if (const auto c = PeerData::ParseSssCursor(get("sc"), SSS_PAGES, SSS_CURSOR_RANGE))
  {
    p.sss_cursor = {true, c->page, c->x, c->y, c->turns};
    p.sss_cursor_at = p.last_heard;
  }
  else
  {
    p.sss_cursor = {};
  }
  if (const auto n = PeerData::JsonUInt(get("winner"), 0xFF))
    p.last_winner = static_cast<u8>(*n);
  // Another module's state (GameSetup's strikes): only a small object is kept.
  if (const auto* x = get("x"); x && x->is<picojson::object>() && x->serialize().size() <= 1024)
    p.extra = x->get<picojson::object>();
  // Its checksums after a desync where the game starts again: at most RECOVERY_WINDOW of them, of
  // the match that just ended here (or ends here soon: its list may come before our own end).
  if (const auto* x = get("dsr"); x && x->is<picojson::object>())
  {
    const auto& d = x->get<picojson::object>();
    const auto field = [&](const char* k) -> const picojson::value* {
      const auto it = d.find(k);
      return it == d.end() ? nullptr : &it->second;
    };
    const auto m = PeerData::JsonUInt(field("m"), 0xFFFFFFFF);
    const auto first_frame = PeerData::JsonUInt(field("from"), 0x7FFFFFFF);
    const auto* crc = field("crc");
    if (m && first_frame && crc && crc->is<std::string>() && crc->get<std::string>().size() % 8 == 0 &&
        crc->get<std::string>().size() <= 8 * RECOVERY_WINDOW &&
        (*m == s.match_index || *m + 1 == s.match_index))
    {
      const std::string& hex = crc->get<std::string>();
      if (const auto bytes = PeerData::ParseHex(hex, hex.size() / 2))
      {
        RecoveryList l;
        l.match = static_cast<u32>(*m);
        l.from = static_cast<s64>(*first_frame);
        for (size_t i = 0; i + 4 <= bytes->size(); i += 4)
        {
          l.crcs.push_back(static_cast<u32>((*bytes)[i]) << 24 | static_cast<u32>((*bytes)[i + 1]) << 16 |
                           static_cast<u32>((*bytes)[i + 2]) << 8 | (*bytes)[i + 3]);
        }
        p.recovery = std::move(l);
      }
    }
  }
  if (const auto* x = get("match_setup"); x && x->is<picojson::object>() && from_host)
  {
    auto st = SetupFromJson(x->get<picojson::object>());
    if (st && !st->players[s.local_slot].present)
    {
      WARN_LOG_FMT(BRAWLBACK, "gprb lobby: the host's setup of game {} has no player on P{}; ignored",
                   st->game, s.local_slot + 1);
      st.reset();
    }
    if (st)
    {
      if (st->game == NextGame() && s.setup.game != st->game)
      {
        if (const StageDecision d = DecideStage(st->game);
            d.applies && !d.wait &&
            (d.stage != st->stage ||
             (d.asl != st->asl && !(AslHigh(st->asl) == 0 && AslLow(d.asl) == st->asl))))
        {
          WARN_LOG_FMT(BRAWLBACK, "gprb lobby: game {}: the host set up stage {:#x} (alternate {:#x}), "
                                  "the stage strikes decided {:#x} ({:#x})",
                       st->game, st->stage, st->asl, d.stage, d.asl);
        }
        s.setup = *st;
        NoteGameStage(st->stage);
        INFO_LOG_FMT(BRAWLBACK, "gprb lobby: game {} setup from the host: stage {:#x}", st->game,
                     st->stage);
        if (st->restore.valid && st->restore.checksum == 0)
        {
          INFO_LOG_FMT(BRAWLBACK, "gprb lobby: game {}: the desynced game again from its start "
                                  "(the values it was restarted with)",
                       st->game);
        }
        else if (st->restore.valid)
        {
          // The host's restart of a desynced game: from a frame our own record has, with the
          // same checksum and values (every machine's checksums of it were the same).
          const Restore& r = st->restore;
          const FrameRecord& rec = s.history[static_cast<size_t>(r.frame) % s.history.size()];
          if (rec.frame != r.frame || rec.checksum != r.checksum || RestoreOf(rec, *st) != r)
          {
            WARN_LOG_FMT(BRAWLBACK, "gprb lobby: game {}: the host restarts it from frame {} "
                                    "(checksum {:08x}), which our record of it does not match "
                                    "(frame {}, checksum {:08x})",
                         st->game, r.frame, r.checksum, rec.frame, rec.checksum);
          }
          else
          {
            INFO_LOG_FMT(BRAWLBACK, "gprb lobby: game {}: the desynced game again from frame {} "
                                    "(checksum {:08x}, the same here)",
                         st->game, r.frame, r.checksum);
          }
        }
      }
      p.setup = *st;
    }
  }
  if (const auto n = PeerData::JsonUInt(get("seed"), 0xFFFFFFFF); n && from_host)
  {
    p.session_seed = static_cast<u32>(*n);
    s.session_seed = p.session_seed;
    s.have_seed = true;
  }
  if (const auto n = PeerData::JsonUInt(get("ports"), 0xF))
    p.match_ports = static_cast<u32>(*n);
  if (const auto* x = get("sync"))
  {
    if (auto b = SyncBlockFromJson(*x))
      p.sync = *b;
  }
  // Task order: names only. ApplyTaskOrder only reorders this machine's own tasks, and only
  // when the host's lists hold exactly the same names.
  if (const auto* x = get("tasks"))
  {
    if (auto lists = TaskListsFromJson(*x))
    {
      p.task_order = std::move(*lists);
      p.task_order_valid = true;
    }
  }
  // The host's countdown buttons, only with its sync block of this match (a late copy from the
  // last match must not stand in for them).
  if (const auto* x = get("holds"); x && x->is<picojson::array>() && p.at_s &&
                                     p.match_index == s.match_index)
  {
    const auto& a = x->get<picojson::array>();
    std::array<u16, MAX_LOBBY_PLAYERS> holds{};
    bool ok = a.size() == holds.size();
    for (size_t i = 0; ok && i < a.size(); ++i)
    {
      const auto n = PeerData::JsonUInt(&a[i], 0xFFFF);
      ok = n.has_value();
      holds[i] = static_cast<u16>(n.value_or(0));
    }
    if (ok)
    {
      p.holds = holds;
      p.holds_valid = true;
      // An older host sends none: the holds end with the countdown, as on its machine.
      p.holds_until = static_cast<u32>(PeerData::JsonUInt(get("holds_until"), 0xFFFF).value_or(0));
      // An older host sends none: no countdown input.
      p.cd_ahead = static_cast<u32>(PeerData::JsonUInt(get("cd_ahead"), 0xFFFF).value_or(0));
    }
  }
  if (first)
  {
    INFO_LOG_FMT(BRAWLBACK, "gprb: peer {} ({}, P{}) heard, {} ms into the session{}",
                 EndpointText(from, from_port), p.name, slot + 1,
                 std::chrono::duration_cast<std::chrono::milliseconds>(Clock::now() -
                                                                       s.connecting_since)
                     .count(),
                 s.unmarked ? " (our packets unmarked)" : "");
  }
  if (s.phase == Phase::Connecting)
  {
    // Connected once every other player has been heard.
    bool all = true;
    ForEachPeer([&](int, const PeerView& q) { all = all && (q.seen || q.left); });
    if (all)
    {
      s.phase = Phase::Connected;
      // 2v2: game 1 is readied on the CSS, as every later game (the four see each other and the
      // teams there first; Sarah's board, 2026-11-03): the same ready-up.
      if (Twos() && NextGame() <= 1 && !s.twos_ready_until)
        s.twos_ready_until = Clock::now() + std::chrono::seconds(TWOS_READY_SECONDS);
    }
  }
  MaybeDecideSetup();
}

// IPv6 beside IPv4 (Rollback/UdpSocket6.h). A player with both is sent to over one at a time:
// IPv4 whenever it works both ways, IPv6 while it does not. Every PATH_NOTE_EVERY each side sends
// a 'K' note over both ("I hear your IPv4 / your IPv6"), so each knows which of its paths reach
// the other and both pick the same. IPv4 counts as working both ways when something came over it
// within PATH_QUIET and the player's last note (within PATH_QUIET) says it hears ours; IPv4
// going quiet moves the player's packets to IPv6 if IPv6 works so, and IPv4 working again for
// PATH_BACK (doubled for every switch, at most PATH_BACK_MAX) moves them back. A carrier NAT that
// stops passing the pair's IPv4 mid-match costs a second of waiting instead of the match.
// Players without IPv6 get no notes, and nothing changes for them.
constexpr auto PATH_NOTE_EVERY = std::chrono::milliseconds(250);
constexpr auto PATH_QUIET = std::chrono::milliseconds(1000);
constexpr auto PATH_BACK = std::chrono::milliseconds(3000);
constexpr auto PATH_BACK_MAX = std::chrono::seconds(60);

// IPv4 that stops for less than that second, again and again (bug report #1283: 0.5-1.1 s every 62 s
// on one player's line, against every opponent, while the notes kept coming over IPv6): each stop
// was a freeze of its whole length, over before the packets had moved. In a match GekkoNet's packets
// come every frame, so nothing over IPv4 for BOTH_QUIET already says it stopped: both players then
// send those over both paths (GekkoNet takes whichever comes first), until BOTH_HOLD after IPv4
// works again. The player's note says so at once (PATH_NOTE_QUIET), for an IPv4 that is dead one
// way only. Nothing moves: a line with jitter stays on IPv4, with some packets sent twice.
constexpr auto BOTH_QUIET = std::chrono::milliseconds(60);
constexpr auto BOTH_HOLD = std::chrono::milliseconds(1000);
constexpr auto BOTH_LOG = std::chrono::milliseconds(250);  // a stop this long is logged
// A path note's bits: what its sender hears (within PATH_QUIET), and that IPv4 is quiet right now
// (older builds send and read only the first two).
constexpr u8 PATH_NOTE_HEARS4 = 1, PATH_NOTE_HEARS6 = 2, PATH_NOTE_QUIET = 4;

void SendPathNote(const PeerView& p, Clock::time_point now)
{
  const bool in4 = p.rx4 != Clock::time_point{} && now - p.rx4 < PATH_QUIET;
  const bool in6 = p.rx6 != Clock::time_point{} && now - p.rx6 < PATH_QUIET;
  const u8 note[2] = {'K', static_cast<u8>(
                               (in4 ? PATH_NOTE_HEARS4 : 0) | (in6 ? PATH_NOTE_HEARS6 : 0) |
                               (p.quiet4_since != Clock::time_point{} ? PATH_NOTE_QUIET : 0))};
  if (p.ip && p.port != 0)
    (void)SendTo(note, sizeof(note), *p.ip, p.port);
  (void)s.socket6->Send(note, sizeof(note), *p.ip6, p.port6);
}

// Network thread, under s.mutex, every few ms.
void UpdateBothPaths(Clock::time_point now)
{
  const bool match = s.gekko && s.gekko_started && s.phase == Phase::Running;
  ForEachPeer([&](int slot, PeerView& p) {
    const bool quiet = match && p.ip6 && !p.left && !p.via6 && p.rx4 != Clock::time_point{} &&
                       now - p.rx4 >= BOTH_QUIET;
    if (!quiet)
    {
      if (p.quiet4_since != Clock::time_point{} && p.rx4 - p.quiet4_since >= BOTH_LOG)
      {
        INFO_LOG_FMT(BRAWLBACK,
                     "gprb: nothing over IPv4 from P{} for {} ms; the inputs went over IPv6 as well",
                     slot + 1,
                     std::chrono::duration_cast<std::chrono::milliseconds>(p.rx4 - p.quiet4_since)
                         .count());
      }
      p.quiet4_since = {};
      return;
    }
    p.both_until = now + BOTH_HOLD;
    if (p.quiet4_since != Clock::time_point{})
      return;
    p.quiet4_since = p.rx4;
    ++p.both_paths;
    SendPathNote(p, now);
  });
}

// Under s.mutex.
void UpdatePaths(Clock::time_point now)
{
  ForEachPeer([&](int slot, PeerView& p) {
    if (!p.ip6 || p.left)
      return;
    const bool in4 = p.rx4 != Clock::time_point{} && now - p.rx4 < PATH_QUIET;
    const bool in6 = p.rx6 != Clock::time_point{} && now - p.rx6 < PATH_QUIET;
    const bool noted = p.path_note_at != Clock::time_point{} && now - p.path_note_at < PATH_QUIET;
    const bool good4 = in4 && noted && p.hears4;
    const bool good6 = in6 && noted && p.hears6;
    if (!good4)
      p.good4_since = {};
    else if (p.good4_since == Clock::time_point{})
      p.good4_since = now;
    const auto back = std::min<Clock::duration>(
        PATH_BACK * (1u << std::min<u32>(p.path_switches / 2, 5)), PATH_BACK_MAX);
    if (!p.via6 && !good4 && good6)
    {
      p.via6 = true;
      ++p.path_switches;
      WARN_LOG_FMT(BRAWLBACK, "gprb: IPv4 to P{} ({}) went quiet; its packets go over IPv6 ({})",
                   slot + 1, p.ip ? EndpointText(*p.ip, p.port) : std::string("?"),
                   EndpointText(*p.ip6, p.port6));
    }
    else if (p.via6 && good4 && now - p.good4_since >= back)
    {
      p.via6 = false;
      ++p.path_switches;
      INFO_LOG_FMT(BRAWLBACK, "gprb: IPv4 to P{} ({}) works both ways again; its packets go over "
                              "IPv4",
                   slot + 1, p.ip ? EndpointText(*p.ip, p.port) : std::string("?"));
    }
    SendPathNote(p, now);
  });
}

// ---- A spare port -------------------------------------------------------------------------------
// A router can stop passing what comes to the game's port in the middle of a match while what the
// game sends still goes out (bug reports #1215 and #1244: 10-24 s into a match, the server and the
// next match fine; in two weeks of speed reports a third of the matches that ended in 7 s of
// silence were silent one way only). The router's entry for the port is what broke, so a new port
// works. A player not heard from for SPARE_QUIET is asked, over the way that still works, to send
// to another port of ours: an 'N' message with its number, every SPARE_ASK_EVERY, from our port,
// and from the new one, which opens our router for the player. The player sends to both ports
// until our 'N' says its packets come on the new one, and to that alone from then on; ours leave
// from there too. Both keep their address, and only an address that is the player's already can
// ask, so nobody else can move a match.
// A new port that brings nothing within SPARE_TRY (a router that changes ports, both ways dead, an
// older build, which ignores 'N') is given up, and both are as before. The player is gone after
// GekkoNet's 7.2 s as ever, so a second port is tried at most.
constexpr u8 SPARE_DATAGRAM = 'N';
constexpr std::size_t SPARE_SIZE = 4;  // 'N', the port (big endian), 1: yours come there
constexpr auto SPARE_QUIET = std::chrono::milliseconds(1000);
constexpr auto SPARE_ASK_EVERY = std::chrono::milliseconds(100);
constexpr auto SPARE_KEEP_EVERY = std::chrono::milliseconds(1000);  // once its packets come there
constexpr auto SPARE_TRY = std::chrono::milliseconds(3000);
constexpr u32 SPARES_MAX = 20;  // a session

void CloseSpare(int slot, sf::SocketSelector& selector)
{
  PeerView& p = s.peers[slot];
  if (p.spare_port == 0)
    return;
  selector.remove(s.spare[slot]);
  s.spare[slot].unbind();
  p.spare_port = 0;
  p.on_spare = false;
}

// 'N' from our port and the spare one.
void AskForSpare(int slot, Clock::time_point now)
{
  PeerView& p = s.peers[slot];
  p.spare_asked = now;
  const u8 ask[SPARE_SIZE] = {SPARE_DATAGRAM, static_cast<u8>(p.spare_port >> 8),
                              static_cast<u8>(p.spare_port & 0xFF),
                              static_cast<u8>(p.on_spare ? 1 : 0)};
  const u16 to = p.moved_port != 0 ? p.moved_port : p.port;
  (void)SendTo(ask, sizeof(ask), *p.ip, to);
  if (!TestPortBlocked(*p.ip, to) && !TestIpv4Dropped())
    (void)s.spare[slot].send(ask, sizeof(ask), *p.ip, to);
}

// Network thread, under s.mutex.
void UpdateSpare(Clock::time_point now, sf::SocketSelector& selector)
{
  if (s.peer_left || s.phase == Phase::Ended || s.phase == Phase::Error)
    return;  // the session is over: nothing to save
  ForEachPeer([&](int slot, PeerView& p) {
    if (p.left)
    {
      CloseSpare(slot, selector);
      return;
    }
    if (!p.seen || !p.confirmed || !p.ip || p.port == 0 || p.via6)
      return;
    if (p.moved_port != 0 && !p.moved && now - p.moved_since >= SPARE_TRY)
    {
      INFO_LOG_FMT(BRAWLBACK, "gprb: P{} does not hear us on its port {}; only its first one again",
                   slot + 1, p.moved_port);
      p.moved_failed = p.moved_port;
      p.moved_port = 0;
      UpdateSuggestPeers();
    }
    const bool quiet = now - p.last_packet >= SPARE_QUIET;
    if (p.spare_port != 0 && !p.on_spare && now - p.spare_since >= SPARE_TRY)
    {
      INFO_LOG_FMT(BRAWLBACK, "gprb: nothing from P{} on our port {}: closed", slot + 1,
                   p.spare_port);
      CloseSpare(slot, selector);
    }
    // The spare port went quiet as the first one did: another.
    if (p.on_spare && quiet)
      CloseSpare(slot, selector);
    if (p.spare_port == 0)
    {
      if (!quiet || p.spares >= SPARES_MAX)
        return;
      MarkableUdpSocket& sock = s.spare[slot];
      sock.setBlocking(false);
      ++p.spares;
      if (sock.bind(sf::Socket::AnyPort) != sf::Socket::Status::Done)
        return;
      if (s.net_opts.adapter)
      {
        (void)Common::NetworkAdapter::SendFrom(
            static_cast<Common::NetworkAdapter::NativeSocket>(sock.getNativeHandle()),
            *s.net_opts.adapter);
      }
      selector.add(sock);
      p.spare_port = sock.getLocalPort();
      p.spare_since = now;
      WARN_LOG_FMT(BRAWLBACK, "gprb: nothing from P{} for {} ms: asking it to send to our port {}",
                   slot + 1,
                   std::chrono::duration_cast<std::chrono::milliseconds>(now - p.last_packet).count(),
                   p.spare_port);
      AskForSpare(slot, now);
      return;
    }
    if (now - p.spare_asked >= (p.on_spare && now - p.spare_since >= SPARE_TRY ? SPARE_KEEP_EVERY :
                                                                                 SPARE_ASK_EVERY))
      AskForSpare(slot, now);
  });
}

// A datagram of player `slot` came to our spare port (network thread, under s.mutex).
void OnSparePacket(int slot, Clock::time_point now)
{
  PeerView& p = s.peers[slot];
  if (p.on_spare)
    return;
  p.on_spare = true;
  INFO_LOG_FMT(BRAWLBACK, "gprb: P{}'s packets come on our port {}, {} ms after it was opened",
               slot + 1, p.spare_port,
               std::chrono::duration_cast<std::chrono::milliseconds>(now - p.spare_since).count());
  AskForSpare(slot, now);
}

// Player `slot` asks for its packets on another port of its own (under s.mutex).
void OnSpareAsked(int slot, const u8* data)
{
  PeerView& p = s.peers[slot];
  const u16 port = static_cast<u16>((data[1] << 8) | data[2]);
  if (port < 1024 || port == p.port || port == p.moved_failed)
    return;
  if (port != p.moved_port)
  {
    WARN_LOG_FMT(BRAWLBACK, "gprb: P{} does not hear us on its port {}: our packets go to its port "
                            "{} too",
                 slot + 1, p.moved_port != 0 ? p.moved_port : p.port, port);
    p.moved_port = port;
    p.moved = false;
    p.moved_since = Clock::now();
    UpdateSuggestPeers();
  }
  if ((data[3] & 1) && !p.moved)
  {
    p.moved = true;
    INFO_LOG_FMT(BRAWLBACK, "gprb: P{} hears us on its port {}", slot + 1, port);
  }
}

// ---- The loop watch -----------------------------------------------------------------------------
// A network session whose frames stop coming. EmissaryRecomp against Dolphin, 2026-11-18: after the
// start barrier the recomp ran one frame in 10.3 s, its GekkoNet sent nothing (the peer dropped it
// after 8 s), and neither log said where its game was meanwhile. The network thread (this one,
// which keeps running whatever the game does) watches the CPU thread's lock-free marks, and once
// the session frame has not moved for 1 s (then 3 s, 8 s and every 10 s) logs where the CPU
// thread is and since when, what the main loop did meanwhile (loop tops, passes, skipped passes
// and why), how much processor time the game's thread got against how busy the PC was (starved,
// running the whole time, or waiting), GekkoNet's last poll and traffic, and what the engine adds
// (Engine::StallReport); then how long it was once the frames come again.
struct WatchBase
{
  s64 moved_ns = 0;  // the watch_moved_ns this base belongs to
  s64 cpu_at_ns = 0;
  s64 cpu_ns = -1;
  std::pair<s64, s64> sys{-1, -1};
  u32 loop_tops = 0, passes = 0, skips = 0;
  std::array<u64, MAX_LOBBY_PLAYERS> rx_gekko{}, rx_other{}, tx_gekko{}, tx_other{};
};

struct Watch
{
  WatchBase base;
  int reports = 0;
};
Watch s_watch;  // network thread only

constexpr std::array<s64, 3> WATCH_FIRST_MS{1000, 3000, 8000};
constexpr s64 WATCH_EVERY_MS = 10000;
// The processor times are read at most this often (a frame moves 60 times a second).
constexpr s64 WATCH_CPU_EVERY_NS = 200'000'000;

const char* WhereText(std::string_view where)
{
  if (where == "guest")
    return "in the game's code, running the pass it was given";
  if (where == "frameend")
    return "in the game's code after the frame's end (drawing, the wait for the retrace)";
  if (where == "loopend")
    return "after the loop's end";
  if (where == "loopend skipped")
    return "after a skipped pass's loop end (the engine's wait for the retrace)";
  if (where == "skipped")
    return "skipping a pass";
  if (where == "looptop lock")
    return "at the loop top, waiting for the session's lock";
  if (where == "looptop" || where == "runframe")
    return "in the session's code at the loop top";
  if (where == "hostwait")
    return "waiting on the host (the other players' inputs, time sync)";
  if (where == "iowait")
    return "waiting at the loop top for file and sound loads (guest calls)";
  if (where == "startbarrier")
    return "at the start barrier";
  return "";
}

// Under s.mutex, or on the network thread for the counters it alone writes.
void TakeWatchCounters(WatchBase* b)
{
  ForEachPeer([&](int slot, const PeerView& p) {
    b->rx_gekko[slot] = p.rx_gekko;
    b->rx_other[slot] = p.rx_other;
    b->tx_gekko[slot] = s_tx[slot].gekko;
    b->tx_other[slot] = s_tx[slot].other;
  });
}

void LogLoopStall(s64 now)
{
  const WatchBase& b = s_watch.base;
  const std::string_view where = s.cpu_where.load();
  const char* where_text = WhereText(where);
  const double where_s =
      static_cast<double>(now - s.watch_where_ns.load(std::memory_order_relaxed)) / 1e9;
  const u32 tops = s.watch_loop_tops.load(std::memory_order_relaxed) - b.loop_tops;
  const u32 passes = s.watch_passes.load(std::memory_order_relaxed) - b.passes;
  const u32 skips = s.watch_skips.load(std::memory_order_relaxed) - b.skips;
  std::string loop = fmt::format("{} loop tops, {} passes, {} skipped", tops, passes, skips);
  if (skips > 0)
    loop += fmt::format(" (the last: {})", s.watch_skip_why.load(std::memory_order_relaxed));

  const s64 cpu = LoopWatch::GameThreadCpuNs();
  const auto sys = LoopWatch::SystemCpuNs();
  const double span_s = static_cast<double>(now - b.cpu_at_ns) / 1e9;
  std::string cpu_text = "its processor time is not known";
  if (cpu >= 0 && b.cpu_ns >= 0 && span_s > 0)
  {
    const double ms = static_cast<double>(cpu - b.cpu_ns) / 1e6;
    cpu_text = fmt::format("the game's thread got {:.0f} ms of processor time in the last {:.1f} s "
                           "({:.0f}% of one processor)",
                           ms, span_s, ms / (span_s * 10.0));
  }
  if (sys.second > 0 && b.sys.second > 0 && sys.second > b.sys.second)
  {
    cpu_text += fmt::format(", the PC's processors {:.0f}% busy",
                            100.0 * static_cast<double>(sys.first - b.sys.first) /
                                static_cast<double>(sys.second - b.sys.second));
  }

  const s64 gekko_ns = s.watch_gekko_ns.load(std::memory_order_relaxed);
  std::string net = gekko_ns > 0 ? fmt::format("; GekkoNet last polled {:.0f} ms ago",
                                               static_cast<double>(now - gekko_ns) / 1e6) :
                                   std::string("; GekkoNet not polled yet");
  std::unique_lock<std::recursive_timed_mutex> lk(s.mutex, std::chrono::milliseconds(50));
  if (!lk.owns_lock())
  {
    net += ", the session's lock busy (50 ms)";
  }
  else
  {
    if (s.gekko && !s.local_handles.empty())
    {
      net += fmt::format(", at frame {}, our inputs to {}", gekko_current_frame(s.gekko),
                         gekko_local_input_frame(s.gekko, s.local_handles[0]));
    }
    ForEachPeer([&](int slot, const PeerView& p) {
      if (p.left)
        return;
      net += fmt::format("; P{}: from it {} GekkoNet datagrams and {} others, to it {} and {}",
                         slot + 1, p.rx_gekko - b.rx_gekko[slot], p.rx_other - b.rx_other[slot],
                         s_tx[slot].gekko - b.tx_gekko[slot], s_tx[slot].other - b.tx_other[slot]);
      if (s.gekko && p.handle >= 0 && !p.gekko_dropped)
      {
        GekkoNetworkStats st{};
        gekko_network_stats(s.gekko, p.handle, &st);
        net += fmt::format(", its inputs to frame {}, ours acked to {}", st.received_frame,
                           st.acked_frame);
      }
    });
  }
  if (lk.owns_lock())
    lk.unlock();
  const std::string engine = BrawlOnline::GetEngine().StallReport();
  WARN_LOG_FMT(BRAWLBACK,
               "gprb: loop watch: session frame {} has not moved for {:.1f} s; the CPU thread is at "
               "'{}'{}{}{} for {:.1f} s; meanwhile {}; {}{}{}{}",
               s.cpu_frame.load(), static_cast<double>(now - b.moved_ns) / 1e9, where,
               *where_text ? " (" : "", where_text, *where_text ? ")" : "", where_s, loop, cpu_text,
               net, engine.empty() ? "" : "; ", engine);
}

// Every pass of the network thread.
void WatchLoop()
{
  if (!s.watch_armed.load())
  {
    s_watch = {};
    return;
  }
  const s64 now = SteadyNs();
  const s64 moved = s.watch_moved_ns.load(std::memory_order_relaxed);
  if (moved != s_watch.base.moved_ns)
  {
    if (s_watch.reports > 0)
    {
      WARN_LOG_FMT(BRAWLBACK,
                   "gprb: loop watch: the session frame moves again (frame {}), after {:.1f} s",
                   s.cpu_frame.load(), static_cast<double>(moved - s_watch.base.moved_ns) / 1e9);
    }
    WatchBase& b = s_watch.base;
    b.moved_ns = moved;
    b.loop_tops = s.watch_loop_tops.load(std::memory_order_relaxed);
    b.passes = s.watch_passes.load(std::memory_order_relaxed);
    b.skips = s.watch_skips.load(std::memory_order_relaxed);
    if (b.cpu_ns < 0 || now - b.cpu_at_ns >= WATCH_CPU_EVERY_NS)
    {
      b.cpu_at_ns = now;
      b.cpu_ns = LoopWatch::GameThreadCpuNs();
      b.sys = LoopWatch::SystemCpuNs();
    }
    std::unique_lock<std::recursive_timed_mutex> lk(s.mutex, std::try_to_lock);
    if (lk.owns_lock())
      TakeWatchCounters(&b);
    s_watch.reports = 0;
    return;
  }
  const size_t n = static_cast<size_t>(s_watch.reports);
  const s64 due = n < WATCH_FIRST_MS.size() ?
                      WATCH_FIRST_MS[n] :
                      WATCH_FIRST_MS.back() + static_cast<s64>(n + 1 - WATCH_FIRST_MS.size()) *
                                                 WATCH_EVERY_MS;
  if ((now - moved) / 1'000'000 < due)
    return;
  ++s_watch.reports;
  LogLoopStall(now);
}

void NetThread()
{
  Common::SetCurrentThreadName("GPRB net");
  sf::SocketSelector selector;
  selector.add(*s.socket);
  if (s.socket6)
    selector.add(*s.socket6);
  std::vector<u8> buf(64 * 1024);
  auto last_path_note = Clock::now();
  auto last_state = Clock::now() - std::chrono::seconds(1);
  // Round trip: we time our state packets by sequence and the peer's echo of the newest
  // "ms" it saw; simpler: ping/pong control messages.
  auto last_ping = Clock::now() - std::chrono::seconds(1);
  while (s.net_run.load())
  {
    WatchLoop();
    if (selector.wait(sf::milliseconds(5)))
    {
      // IPv4's datagrams, then IPv6's (Rollback/UdpSocket6.h), then the spare ports' (UpdateSpare;
      // only this thread opens and closes them).
      bool six = false;
      int spare = -1;
      const auto next_spare = [&spare] {
        for (++spare; spare < MAX_LOBBY_PLAYERS; ++spare)
        {
          if (s.peers[spare].spare_port != 0)
            return true;
        }
        return false;
      };
      while (true)
      {
        std::size_t received = 0;
        std::optional<sf::IpAddress> from;
        unsigned short from_port = 0;
        if ((spare >= 0 ?
                 s.spare[spare].receive(buf.data(), buf.size(), received, from, from_port) :
             six ? s.socket6->Receive(buf.data(), buf.size(), received, from, from_port) :
                   s.socket->receive(buf.data(), buf.size(), received, from, from_port)) !=
                sf::Socket::Status::Done ||
            !from)
        {
          if (!six && spare < 0 && s.socket6)
          {
            six = true;
            continue;
          }
          six = false;
          if (next_spare())
            continue;
          break;
        }
        if (received == 0)
          continue;
        if (!six && (TestIpv4Dropped() || (spare < 0 && TestIn4Dropped())))
          continue;
        // Only control packets may come from an address that is not a peer's yet
        // (HandleControl decides); everything else must come from a peer.
        int slot;
        {
          std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
          slot = SlotOf(*from, from_port);
          if (slot >= 0 && s.peers[slot].left)
            slot = -1;
          if (slot >= 0)
          {
            PeerView& from_peer = s.peers[slot];
            from_peer.last_packet = Clock::now();
            (six ? from_peer.rx6 : from_peer.rx4) = from_peer.last_packet;
            if (spare == slot)
              OnSparePacket(slot, from_peer.last_packet);
            ++(buf[0] == 'G' || buf[0] == 'B' ? from_peer.rx_gekko : from_peer.rx_other);
            if (buf[0] == 'F')
              ++from_peer.rx_pieces;
            from_peer.rx_max_since_heard = std::max(from_peer.rx_max_since_heard, received);
          }
          if (slot < 0 && buf[0] != 'C' && buf[0] != 'F')
            NoteForeign(*from, from_port);
        }
        const bool known = slot >= 0;
        if (buf[0] == 'G' && known)
        {
          std::lock_guard lk(s.gekko_rx_mutex);
          // GekkoNet drains this only while a match runs; on the character select a peer could
          // otherwise grow it without bound.
          if (s.gekko_rx.size() < PeerData::MAX_QUEUED_GEKKO_PACKETS)
            s.gekko_rx.emplace_back(slot, std::vector<u8>(buf.begin() + 1, buf.begin() + received));
        }
        else if (buf[0] == 'B' && known)
        {
          // Several GekkoNet messages in one datagram (GekkoBatch); a malformed one is dropped
          // whole, as GekkoNet drops a malformed message.
          if (auto msgs = PeerData::SplitGekkoBundle(buf.data(), received))
          {
            std::lock_guard lk(s.gekko_rx_mutex);
            for (auto& m : *msgs)
            {
              if (s.gekko_rx.size() < PeerData::MAX_QUEUED_GEKKO_PACKETS)
                s.gekko_rx.emplace_back(slot, std::move(m));
            }
          }
          else
          {
            std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
            ++s.foreign_packets;
          }
        }
        else if (buf[0] == 'C')
        {
          if (received - 1 <= PeerData::MAX_CONTROL_SIZE)
          {
            HandleControl(std::string_view(reinterpret_cast<const char*>(buf.data()) + 1,
                                           received - 1),
                          *from, from_port);
          }
          else if (known)
          {
            std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
            if (!s.peers[slot].oversize_logged)
            {
              s.peers[slot].oversize_logged = true;
              ERROR_LOG_FMT(BRAWLBACK, "gprb: refused a {} byte control message from P{} (limit {})",
                            received - 1, slot + 1, PeerData::MAX_CONTROL_SIZE);
            }
          }
        }
        else if (buf[0] == 'F')
        {
          // A piece of a control message (PeerData::ControlDatagrams); like a 'C' packet it may
          // come from an address that is not a peer's yet (HandleControl decides).
          const u64 source = (static_cast<u64>(from->toInteger()) << 16) | from_port;
          if (auto text = s.reassembler.Add(source, buf.data(), received))
            HandleControl(*text, *from, from_port);
        }
        else if (buf[0] == Suggest::DATAGRAM && known)
        {
          OnSuggestDatagram(slot, buf.data(), received);
        }
        else if (buf[0] == 'P' && received == 9 && known)
        {
          // ping: answer with the same payload
          buf[0] = 'Q';
          std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
          if (six)
            (void)SendTo(buf.data(), received, *from, from_port);
          else
            (void)SendTo4(slot, buf.data(), received);
        }
        else if (buf[0] == SPARE_DATAGRAM && received == SPARE_SIZE && known)
        {
          std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
          OnSpareAsked(slot, buf.data());
        }
        else if (buf[0] == 'K' && received == 2 && known)
        {
          // Its path note (UpdatePaths): which of our paths it hears.
          std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
          PeerView& p = s.peers[slot];
          p.path_note_at = Clock::now();
          p.hears4 = (buf[1] & PATH_NOTE_HEARS4) != 0;
          p.hears6 = (buf[1] & PATH_NOTE_HEARS6) != 0;
          if (buf[1] & PATH_NOTE_QUIET)
            p.both_until = p.path_note_at + BOTH_HOLD;
        }
        else if (buf[0] == 'Q' && received == 9 && known)
        {
          // Our own ping's timestamp, echoed. A pong from the future or older than a few seconds
          // is not a measurement (the host waits RTT/2 before it starts the match).
          u64 sent_us;
          std::memcpy(&sent_us, buf.data() + 1, 8);
          const u64 now_us = static_cast<u64>(
              std::chrono::duration_cast<std::chrono::microseconds>(Clock::now().time_since_epoch())
                  .count());
          if (sent_us <= now_us && (now_us - sent_us) / 1000.0 <= PeerData::MAX_RTT_MS)
          {
            std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
            auto& p = s.peers[slot];
            ++p.pongs_in;
            // Pongs held up together by a stopped machine are left out (PeerData::PongFilter).
            if (const auto rtt = p.pongs.Add((now_us - sent_us) / 1000.0, now_us / 1000.0))
            {
              p.rtt_ms = p.rtt_ms < 0 ? *rtt : 0.8 * p.rtt_ms + 0.2 * *rtt;
              if (p.rtt_samples < PING_CHECK_SAMPLES)
                p.first_rtts[p.rtt_samples] = static_cast<float>(*rtt);
              ++p.rtt_samples;
              s_peer_answered = true;
            }
          }
        }
      }
    }
    const auto now = Clock::now();
    {
      // Outside a match GekkoNet is not running: a peer silent for Slippi's 7.2 s is gone. In a
      // match GekkoNet's disconnect timeout (the same value) reports it.
      std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
      const auto silence = std::chrono::milliseconds(Online::PeerSilenceTimeoutMs(s.input_delay));
      ForEachPeer([&](int slot, PeerView& p) {
        if (p.seen && !p.left && !s.gekko && now - p.last_heard > silence &&
            p.last_packet != Clock::time_point{} && now - p.last_packet <= silence)
        {
          // None of its messages came whole, but its datagrams still come (the pieces of one,
          // its pings): it is there, its message is only slow to come whole, as the host's large
          // one at the barrier on a path that loses most of a burst. Until 2026-12-15 this
          // dropped it (bug report #731: the joiner dropped a host whose pieces kept coming,
          // 7 s after the barrier). It goes once nothing at all comes for as long; the barrier
          // and the joiner's wait for the host's setup give up after 60 s.
          if (!p.kept_by_datagrams)
          {
            p.kept_by_datagrams = true;
            std::string partial;
            if (p.ip)
            {
              partial = s.reassembler.ProgressText((static_cast<u64>(p.ip->toInteger()) << 16) |
                                                   p.port);
            }
            WARN_LOG_FMT(BRAWLBACK,
                         "gprb: no whole message from P{} for {} ms, but {} datagrams from it, {} "
                         "of them pieces of split messages{}{}: still waiting on it",
                         slot + 1, silence.count(), p.rx_other - p.rx_other_at_heard,
                         p.rx_pieces - p.rx_pieces_at_heard,
                         partial.empty() ? "" : "; unfinished: ", partial);
          }
          return;
        }
        if (p.seen && !p.left && !s.gekko && now - p.last_heard > silence)
        {
          // What did come meanwhile: nothing at all (the link or the peer is gone), its pings and
          // the pieces of messages that never came whole (a path that loses large datagrams), or
          // packets from an address that is not its own (its NAT moved it to another port).
          std::string partial;
          if (p.ip)
          {
            partial = s.reassembler.ProgressText((static_cast<u64>(p.ip->toInteger()) << 16) |
                                                 p.port);
          }
          WARN_LOG_FMT(BRAWLBACK,
                       "gprb: nothing from P{} for {} ms (no whole message; since then {} other "
                       "datagrams from it, {} of them pieces of split messages, the largest {} "
                       "bytes, the last {:.0f} ms ago{}{}; {} packets from addresses no player's)",
                       slot + 1, silence.count(), p.rx_other - p.rx_other_at_heard,
                       p.rx_pieces - p.rx_pieces_at_heard, p.rx_max_since_heard,
                       p.last_packet == Clock::time_point{} ?
                           -1.0 :
                           std::chrono::duration<double, std::milli>(now - p.last_packet).count(),
                       partial.empty() ? "" : "; unfinished: ", partial,
                       s.foreign_packets - p.foreign_at_heard);
          OnPeerLeft(slot, "peer timed out");
        }
      });
      CheckMarking(now);
      UpdateSpare(now, selector);
      // A player never heard from at all: its own connect to another player failed, so it never
      // started a session. Everyone gives up (the leave below tells the others at once) rather
      // than waiting on the CSS for good.
      if (s.phase == Phase::Connecting &&
          now - s.connecting_since > std::chrono::milliseconds(Online::PEER_NEVER_HEARD_TIMEOUT_MS))
      {
        u8 unheard = 0;
        std::string list, came;
        ForEachPeer([&](int slot, const PeerView& p) {
          if (p.seen || p.left)
            return;
          unheard |= static_cast<u8>(1 << slot);
          list += fmt::format("{}P{}", list.empty() ? "" : ", ", slot + 1);
          // What did come from its address: nothing (it never started, or every packet of its
          // session is dropped on the way), its pings but no whole control message (a path that
          // loses larger datagrams), and whether our pings came back (bug report #578).
          came += fmt::format("; from P{} at {}: {} datagrams, {} of them pieces, the largest {} "
                              "bytes, {} answers to our pings",
                              slot + 1, p.ip ? EndpointText(*p.ip, p.port) : std::string("?"),
                              p.rx_other + p.rx_gekko, p.rx_pieces, p.rx_max_since_heard,
                              p.pongs_in);
        });
        if (unheard != 0)
        {
          WARN_LOG_FMT(BRAWLBACK,
                       "gprb: nothing from {} in {} ms since the session began{}; {} packets from "
                       "addresses no player's{}{}; our packets {}",
                       list, Online::PEER_NEVER_HEARD_TIMEOUT_MS, came, s.foreign_packets,
                       s.first_foreign.empty() ? "" : ", the first from ", s.first_foreign,
                       s.unmarked ? "unmarked since " + std::to_string(UNMARK_AFTER.count()) +
                                        " ms in" :
                                    std::string("marked as voice throughout"));
          s.unheard_ports = unheard;
          s.error = NEVER_HEARD_FROM + list;
          s.phase = Phase::Error;
          // The others hear why at once: a room's game of 3-4 ends on it (OnPeerLeft). Waiting for
          // the tick below, the room had often stopped the session first (Stop's leave: no reason),
          // and the others played on (prod 2026-12-07: P2's leave came without one).
          SendLeave(s.error);
        }
      }
      if (s.peer_left && (s.phase == Phase::Connected || s.phase == Phase::Connecting))
      {
        s.phase = Phase::Ended;
        s.disconnected = true;
        s.error = s.peer_left_reason;
      }
      // 2v2: not ready for the next game within TWOS_READY_SECONDS of the last one's end: this
      // player is out of the group (back on the party's CSS); the others hear it and search again.
      if (Twos() && s.phase == Phase::Connected && s.twos_ready_until && now >= *s.twos_ready_until &&
          !LockedFor(s.local_lock, NextGame()))
      {
        INFO_LOG_FMT(BRAWLBACK, "gprb 2v2: not ready for game {} within {} s: leaving the group",
                     NextGame(), TWOS_READY_SECONDS);
        SendLeave(TWOS_READY_TIMEOUT);
        EndTwos(TwosEndKind::Idle, "Removed - didn't ready in time");
      }
    }
    if (now - last_state >= std::chrono::milliseconds(50))
    {
      last_state = now;
      SendState(true);
      // The session gave up (a barrier's check or timeout, a failed start): the others are told
      // at once, so they do not wait for this player until their own timeout. The game is told
      // as of a disconnect (LOCAL `disconnected`): it ends the match it has started loading and
      // goes back to the CSS, and a ranked set reports the opponent gone (both sides: no one
      // rated). Before 2026-10-12 it was not told and played the match on alone, unsynced, with
      // this player's pad on P1 (a joiner drove the host's fighter).
      std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
      if (s.mode == Mode::Network && s.phase == Phase::Error)
      {
        if (!s.leave_sent)
        {
          WARN_LOG_FMT(BRAWLBACK, "gprb: leaving the session ({})", s.error);
          SendLeave(s.error);
        }
        s.disconnected = true;
        // 2v2: a match that could not start (a player never heard from, a failed barrier) is
        // searched again, without the players never heard from.
        if (Twos() && s.twos_end.kind == TwosEndKind::None)
          s.twos_end = {TwosEndKind::Search, "Couldn't connect", s.unheard_ports};
      }
    }
    // The pings' round trip picks the input delay and times the start; in a running match
    // GekkoNet measures its own (the ping line), so one a second is enough there.
    const bool running = [] {
      std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
      return s.phase == Phase::Running;
    }();
    if (now - last_ping >= std::chrono::milliseconds(running ? 1000 : 200))
    {
      last_ping = now;
      std::vector<u8> ping(9);
      ping[0] = 'P';
      const u64 us = static_cast<u64>(
          std::chrono::duration_cast<std::chrono::microseconds>(now.time_since_epoch()).count());
      std::memcpy(ping.data() + 1, &us, 8);
      std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
      SendToAll(ping);
    }
    if (s.socket6)
    {
      std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
      UpdateBothPaths(now);
    }
    if (s.socket6 && now - last_path_note >= PATH_NOTE_EVERY)
    {
      last_path_note = now;
      std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
      UpdatePaths(now);
    }
  }
}

void CloseNetwork()
{
  s.net_run = false;
  if (s.net_thread.joinable())
    s.net_thread.join();
  {
    // GekkoNet sends from the CPU thread under s.mutex.
    std::lock_guard<std::recursive_timed_mutex> slk(s.mutex);
    Suggest::Disarm();
    s.qos4.reset();
    s.streaming.reset();
    if (s.socket)
      s.socket->unbind();
    s.socket.reset();
    s.socket6.reset();
    for (MarkableUdpSocket& sock : s.spare)
      sock.unbind();
    for (PeerView& p : s.peers)
    {
      p.spare_port = 0;
      p.on_spare = false;
    }
  }
  std::lock_guard lk(s.gekko_rx_mutex);
  s.gekko_rx.clear();
}

// ---------------------------------------------------------------------------------------------
// Session start / end (CPU thread)

// The round trip to the furthest player still in the session, as this machine measured it (-1:
// none).
double OwnRoundTrip()
{
  double rtt = -1;
  ForEachPeer([&](int, const PeerView& p) {
    if (!p.left && p.rtt_ms >= 0)
      rtt = std::max(rtt, p.rtt_ms);
  });
  return rtt;
}

// The profile this player plays (-1 Aggressive, 0 Normal, 1 Smooth): Normal while it plays a
// number of frames. Each player plays their own and the others' need not be known: a player's
// delay smooths their own screen only (5be14305; the user's call, 2026-10-22).
int OwnDelayLevel()
{
  return s.net_opts.delay ? 0 : std::clamp(s.net_opts.delay_level, -1, 1);
}

// This player's input delay for a game: the set number (or the harness's), else
// their profile's from the round trip (`rtt_ms`, -1 for none), as GekkoNet will see it in the
// game (ProfileInputDelay).
// GekkoNet's local delay for an input delay: one less with early local input (the pass that
// carries the sample comes a frame before the loop top that took it).
int GekkoDelayFor(int delay)
{
  return s.early_input ? std::max(delay - 1, 0) : delay;
}

// The delay this player's setting gives at a round trip: a number of frames as set, or the
// profile's pick plus what the engine adds to profiles (Engine::ProfileDelayFrames).
// The engine's frames for the profiles (Engine::ProfileDelayFrames), for a controller read after
// the frame-end present's loop-top wait: a GameCube controller (HostDecodeReadAt), and a Wii
// controller the host decodes (Dolphin's emulated ones: WiiHostDecodeRead in CaptureLocalInputs,
// after PaceAtLoopTop, at the same due time). A Wii controller the host cannot read (a real Wii
// Remote; EmissaryRecomp's) is the pad thread's pass, before that wait: its pictures come little
// sooner, and it keeps the profile's own delay.
int LocalPad();

int EngineProfileFrames()
{
  const int pad = LocalPad();
  const bool read_after_wait = pad < 4 || WiiHostDecodable(pad - 4);
  return read_after_wait ? BrawlOnline::GetEngine().ProfileDelayFrames() : 0;
}

int SettingInputDelay(double rtt_ms)
{
  if (s.net_opts.delay)
    return std::clamp(*s.net_opts.delay, 0, MAX_INPUT_DELAY);
  return std::clamp(ProfileInputDelay(OwnDelayLevel(), GameRoundTrip(rtt_ms)) +
                        EngineProfileFrames(),
                    0, MAX_INPUT_DELAY);
}

int PickInputDelay(double* rtt_ms)
{
  *rtt_ms = OwnRoundTrip();
  return SettingInputDelay(*rtt_ms);
}

// A change of the player's setting since this session last looked (SetInputDelay) becomes the
// session's: this game's from its next frame, and every later game's. False when none.
bool TakeLiveDelay()
{
  const u32 live = s_live_delay.load();
  if (live >> 8 == s.live_delay_seq)
    return false;
  s.live_delay_seq = live >> 8;
  const int setting = static_cast<int>(live & 0xFF) + MIN_DELAY_SETTING;
  s.net_opts.delay = DelayFramesFromSetting(setting);
  s.net_opts.delay_level = DelayLevel(setting);
  return true;
}

// CPU thread, before the frame's local input: a running game takes a new delay at once, after the
// player's setting changed. GekkoNet repeats this player's last input for the frames a higher
// delay adds, and drops its next inputs for the frames a lower one takes away (they already went
// out); every machine gets the same inputs either way. Only this player's own inputs are delayed, so the others need not know.
void ApplyLiveDelay()
{
  const bool changed = TakeLiveDelay();
  if (s.mode != Mode::Network || !s.gekko || s.local_handles.empty())
    return;
  if (!changed)
    return;
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  const int level = OwnDelayLevel();
  if (s.delay_rtt < 0)
    s.delay_rtt = OwnRoundTrip();
  const int delay = SettingInputDelay(s.delay_rtt);
  if (delay == s.input_delay)
    return;
  INFO_LOG_FMT(BRAWLBACK,
               "gprb: input delay {} -> {} at frame {} ({}, round trip {:.0f} ms), profile {}",
               s.input_delay, delay, s.current_frame, s.net_opts.delay ? "set" : "auto",
               s.delay_rtt, DelayLevelName(level));
  s.input_delay = delay;
  s_current_delay = delay;
  gekko_set_local_delay(s.gekko, s.local_handles[0], static_cast<unsigned char>(GekkoDelayFor(delay)));
  gekko_set_disconnect_timeout(s.gekko, Online::PeerSilenceTimeoutMs(delay));
}

// GekkoNet's input suggestion stats of the last session it ran (kept past gekko_destroy).
GekkoSuggestionStats s_last_sugg_stats{};

GekkoSuggestionStats SuggestGekkoStats()
{
  if (!s.gekko || s.mode != Mode::Network)
    return s_last_sugg_stats;
  GekkoSuggestionStats st{};
  gekko_suggestion_stats(s.gekko, &st);
  return st;
}

void DestroyGekko()
{
  Suggest::Disarm();
  SetWiiHostDecode(-1);
  s.wii_decode = false;
  if (s.gekko && s.mode == Mode::Network)
    gekko_suggestion_stats(s.gekko, &s_last_sugg_stats);
  if (s.gekko)
    gekko_destroy(&s.gekko);
  s.gekko = nullptr;
  s_current_delay = -1;
  s.gekko_started = false;
  s.ops_prefetched = false;
  s.defer_initial_save = false;
  s.initial_save_deferred = false;
  s.deferred_initial_checksum = nullptr;
  for (auto* r : s.gekko_rx_ptrs)
    (void)r;  // owned and freed by GekkoNet
  s.gekko_rx_ptrs.clear();
  for (auto& p : s.peers)
  {
    p.handle = -1;
    p.drop_requested = false;
  }
}

// A local controller by its pad (GameCube ports 0-3, Wii Remotes 4-7), for the log.
std::string PadName(int pad)
{
  if (pad < 0 || pad >= 8)
    return "none";
  return pad >= 4 ? fmt::format("Wii Remote {}", pad - 3) : fmt::format("port {}", pad + 1);
}

// The controller that pressed START to lock in plays this game (Slippi-style: any port): its pad,
// GameCube ports 0-3, Wii Remotes 4-7 (Addr::WII_PADS).
int LocalPad()
{
  return s.local_lock.local_pad < 8 ? s.local_lock.local_pad :
                                      std::clamp(s.net_opts.local_pad, 0, 3);
}

bool CreateGekko(bool stress, int num_players)
{
  DestroyGekko();
  if (!gekko_create(&s.gekko, stress ? GekkoStressSession : GekkoGameSession))
    return false;
  GekkoConfig cfg{};
  cfg.num_players = static_cast<unsigned char>(num_players);
  cfg.max_spectators = 0;
  cfg.input_prediction_window = MAX_ROLLBACK_FRAMES;
  cfg.input_size = INPUT_SIZE;
  cfg.state_size = sizeof(u32);
  cfg.limited_saving = false;
  // A misprediction sync test changes the first run's input on purpose: its checksums cannot match.
  cfg.desync_detection = !(stress && (s.st_opts.mispredict_ports || s.st_opts.no_rollback));
  cfg.check_distance = stress ? static_cast<unsigned int>(s.st_opts.distance) : 0;
  gekko_start(s.gekko, &cfg);
  s.num_players = num_players;
  s.local_handles.clear();
  s.handle_port.fill(-1);
  s.remote_handle = -1;
  if (stress)
  {
    for (int port = 0; port < 4; ++port)
    {
      if (!(s.st_opts.ports & (1u << port)))
        continue;
      const int h = gekko_add_actor(s.gekko, GekkoLocalPlayer, nullptr);
      s.local_handles.push_back(h);
      s.handle_port[h] = port;
    }
    s.gekko_started = true;
  }
  else
  {
    {
      std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
      for (int slot = 0; slot < MAX_LOBBY_PLAYERS; ++slot)
      {
        s.gekko_tx_at_create[slot] = s_tx[slot].gekko;
        s.gekko_rx_at_create[slot] = s.peers[slot].rx_gekko;
      }
    }
    s.adapter.send_data = GekkoSend;
    s.adapter.receive_data = GekkoReceive;
    s.adapter.free_data = GekkoFree;
    gekko_net_adapter_set(s.gekko, &s.adapter);
    // Handles follow the match's in-game ports in order (a 1v1: the host P1, the joiner P2), the
    // same on every peer. A remote player's address is its port ("p0".."p3", GekkoSend).
    for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
    {
      if (!(s.match_ports & (1u << port)))
        continue;
      int h;
      if (port == s.local_slot)
      {
        h = gekko_add_actor(s.gekko, GekkoLocalPlayer, nullptr);
        s.local_handles = {h};
      }
      else
      {
        GekkoNetAddress addr{s_gekko_addr[port], 2};
        h = gekko_add_actor(s.gekko, GekkoRemotePlayer, &addr);
        s.peers[port].handle = h;
        s.peers[port].gekko_dropped = false;
        s.peers[port].gone_frame = -1;
        if (s.remote_handle < 0)
          s.remote_handle = h;
      }
      if (h < 0 || h >= static_cast<int>(s.handle_port.size()))
      {
        DestroyGekko();
        return false;
      }
      s.handle_port[h] = port;
    }
    if (s.local_handles.empty())
    {
      DestroyGekko();
      return false;
    }
    // Each player sets the delay of their own inputs (Slippi): the set number, else their own
    // profile's, from this machine's round trip now to the furthest player still in the session,
    // as GekkoNet will see it in the game (GameRoundTrip). The player's setting may change it
    // mid-game (ApplyLiveDelay).
    TakeLiveDelay();
    double rtt = -1;
    s.input_delay = PickInputDelay(&rtt);
    s.delay_rtt = rtt;
    s_current_delay = s.input_delay;
    gekko_set_local_delay(s.gekko, s.local_handles[0], static_cast<unsigned char>(s.input_delay));
    gekko_set_disconnect_timeout(s.gekko, Online::PeerSilenceTimeoutMs(s.input_delay));
    s.local_pad = LocalPad();
    // P+'s light trigger presses of this controller by this player's own controls (bug #283).
    ClearHostPadPlaysPort();
    if (s.mode == Mode::Network && s.local_pad < 4)
      SetHostPadPlaysPort(s.local_pad, s.local_slot);
    // Rumble: only this player's in-game port, on their controller (bug report #536).
    if (s.mode == Mode::Network)
      SetMotorRoute(s.local_slot, s.local_pad);
    // Input suggestions (Gprb::Suggest): the peers' predict this player's GameCube controller
    // with them; this machine predicts the peers' with theirs, and stops following a peer whose
    // suggestions keep doing worse than its last input.
    gekko_set_suggestion_judge(Suggest::Enabled() ? Suggest::WorseCost : nullptr);
    if (s.local_pad < 4)
    {
      Suggest::Arm(s.socket.get(), s.local_pad);
      UpdateSuggestPeers();
    }
    {
      // A Wii controller's pad goes to GekkoNet early (a GameCube one's read is decoded at the loop
      // top instead: PadsHostDecoded).
      const char* env = std::getenv("PPR_GPRB_EARLY_INPUT");
      // A Wii controller the engine can read itself (Dolphin's emulated ones) is decoded at the
      // loop top, as a GameCube controller: its input goes to GekkoNet there, with the whole delay.
      s.wii_decode = SetWiiHostDecode(s.mode == Mode::Network && s.local_pad >= 4 ? s.local_pad - 4 : -1);
      s.early_input = s.local_pad >= 4 && !s.wii_decode && !(env && env[0] == '0');
      s.ei_batch_held = false;
      s.local_deferred = false;
      s.ei_loop_due.reset();
      s.ei_loop_frame = -1;
      s.ei_frames = {};
      s.ei = {};
      s.ei_window = {};
      s.ei_lat.clear();
      s.ei_lead.clear();
      gekko_set_local_delay(s.gekko, s.local_handles[0],
                            static_cast<unsigned char>(GekkoDelayFor(s.input_delay)));
      // The frame advantage counts the delay as without early input (its lead is the same).
      gekko_set_advantage_delay_bias(s.gekko, s.early_input ? 1 : 0);
      INFO_LOG_FMT(BRAWLBACK, "gprb: early local input {}{}", s.early_input ? "on" : "off",
                   s.wii_decode ? " (the Wii controller is decoded on the host)" : "");
    }
    u32 held = 0;
    ForEachPeer([&](int, const PeerView& p) { held += p.pongs.Held(); });
    const int engine_frames = EngineProfileFrames();
    const std::string how = s.net_opts.delay ? "set" :
                            engine_frames    ? fmt::format("auto, {:+} for this engine", engine_frames) :
                                               "auto";
    INFO_LOG_FMT(BRAWLBACK,
                 "gprb: input delay {} ({}, round trip {:.0f} ms, in game {:.0f} ms), controller "
                 "{}, profile {}{}",
                 s.input_delay, how, rtt, GameRoundTrip(rtt),
                 PadName(s.local_pad), DelayLevelName(OwnDelayLevel()),
                 held ? fmt::format("; {} pongs held up together left out", held) : "");
    if (s.gone_enabled)
    {
      // A player who leaves a 3-4 player match gets the gone marker as its input from the frame
      // the remaining peers agree on (docs/nplayer/session.md).
      std::array<u8, INPUT_SIZE> gone{};
      PeerData::SetGoneMarker(gone.data());
      gekko_set_disconnected_input(s.gekko, gone.data());
      // A player who left before GekkoNet started is gone from frame 0 on.
      ForEachPeer([&](int, PeerView& p) {
        if (p.left && p.handle >= 0)
          p.drop_requested = true;
      });
    }
  }
  return true;
}

// CPU thread, under s.mutex: players that left a 3-4 player match are disconnected in GekkoNet,
// which then agrees with the other peers on the last frame of their input (disconnect claims).
void ApplyPeerDrops()
{
  if (!s.gekko || s.mode != Mode::Network)
    return;
  ForEachPeer([&](int slot, PeerView& p) {
    if (!p.drop_requested || p.handle < 0)
      return;
    p.drop_requested = false;
    if (!p.gekko_dropped)
    {
      gekko_disconnect_actor(s.gekko, p.handle);
      INFO_LOG_FMT(BRAWLBACK, "gprb: P{} disconnected from GekkoNet ({})", slot + 1, p.left_reason);
    }
  });
}

std::optional<std::string> PrepareRegionSet(Core::System& system, const std::string& set_name)
{
  if (set_name == "whole")
  {
    // Whole-machine snapshots (device and timing state included) through the same session, for
    // comparing costs and behaviour with the gameplay region set.
    s.ranges.clear();
    s.region_bytes = 0;
    auto& rbm = BrawlOnline::GetEngine();
    rbm.EndRegionMode();
    rbm.ToggleFrameSave();
    return std::nullopt;
  }
  RegionSetSpec spec;
  if (auto err = LoadRegionSet(set_name, &spec))
    return err;
  const Guest g(system.GetMemory());
  s.ranges = ResolveRegionSet(g, spec);
  std::vector<std::pair<u32, u32>> rs;
  s.region_bytes = 0;
  for (const auto& r : s.ranges)
  {
    rs.emplace_back(r.addr, r.size);
    s.region_bytes += r.size;
  }
  std::vector<std::pair<u32, u32>> excl;
  for (const auto& r : ResolveExclusions(g, spec, s.ranges))
    excl.emplace_back(r.addr, r.size);
  // The game<->Dolphin mailbox (Online/GameBridge.h) lives in our game plugin's REL .data, which
  // rel_data takes in: never restore it.
  auto& rbm = BrawlOnline::GetEngine();
  if (const auto mb = rbm.MailboxRegion())
    excl.emplace_back(mb->phys_start | 0x80000000u, mb->phys_end - mb->phys_start);
  rbm.BeginRegionMode(rs, excl);
  INFO_LOG_FMT(BRAWLBACK, "gprb: region set {} resolved to {} ranges, {} bytes", spec.name,
               s.ranges.size(), s.region_bytes);
  return std::nullopt;
}

void ResetRunStats()
{
  const char* check = std::getenv("PPR_GPRB_INPUT_EQUIVALENCE");
  s.check_inputs = s.mode == Mode::Network && !s.net_opts.hash_regions &&
                   InputEquivalence::TestedBuild(Online::GameBuild::Key()) &&
                   (!check || std::string_view(check) != "0") &&
                   !std::getenv("PPR_GPRB_DUMP_FRAMES") && !std::getenv("PPR_GPRB_PASS_LOG");
  s.frames_skipped = 0;
  s.played.fill({});
  s.ops.Clear();
  s.iteration = 0;
  s.resim_pass = false;
  s.spinning = false;
  s.queued_save = {};
  s.current_frame = -1;
  s.speed_factor = 1.0;
  s.last_timesync_frame = UINT32_MAX;
  s.following = false;
  s.follow_speed = 1.0;
  s.follow_prev_gap = 0;
  s.follow_prev_frame = -1;
  s.follow_prev_own_late = 0;
  s.follow_release = 0;
  s.follow_t = {};
  s.peer_fps = 0;
  s.own_late = 0;
  s.behind = false;
  s.slow_check_frame = -1;
  s.slow_check_own_late = 0;
  s.slow_check_t = {};
  s.slow_checks = 0;
  s.slow_fps = 0;
  s.slow_shown = false;
  ForEachPeer([](int, PeerView& p) { p.slow_shown = false; });
  s.quality_frame = -1;
  s.quality_t = {};
  s.quality_ping_sum = 0;
  s.quality_pings = 0;
  s.quality_debt = 0;
  s.quality_cause_debt = {};
  s.quality_own_late = 0;
  s.frames_to_advance = 0;
  s.advancing = s.advanced_this_frame = s.prev_frame_advanced = false;
  s.last_advance_frame = -1;
  s.last_hard_sync_frame = -1;
  s.last_start_log_frame = -1;
  s.next_ping_display_frame = PING_DISPLAY_INTERVAL;
  s.rollbacks = s.max_rollback = s.frames_resimulated = s.stall_polls = s.desyncs = 0;
  s.snapshots_skipped = 0;
  s.snapshots_skipped_in_row = 0;
  s.newest_snapshot_skipped = false;
  s.snapshots_taken_late = 0;
  s.loads_without_slot = 0;
  s.net_window = s.net_total = {};
  s.ping_sum = s.jitter_sum = 0;
  s.ping_windows = 0;
  s.net_window_first = -1;
  s.net_window_t0 = {};
  s.prev_frame_rolled_back = false;
  TakeHostPadReadStats();
  BrawlOnline::GetEngine().TakeMaxBehindSchedule();
  Rollback::PresentStats::TakeCadence();
  s.burst_open = false;
  s.burst_ms_per_frame = BURST_MS_PER_FRAME_START;
  s.paced_lead_ms = 0;
  s.cost_window = s.cost_total = {};
  s.cost_window_first = -1;
  s.cost_pass_open = false;
  s.cost_pass_resim = false;
  s.cost_pass_events = false;
  s.cost_pass_serial = 0;
  s.cost_loop_top_t0 = {};
  s.cost_loop_top_excl_ns = 0;
  s.last_desync_frame = -1;
  s.region_mismatches = 0;
  s.region_mismatch_log.clear();
  s.frames = 0;
  s.region_chunks.clear();
  std::fill(s.history.begin(), s.history.end(), FrameRecord{});
  std::fill(s.first_runs.begin(), s.first_runs.end(), FrameRecord{});
  s.desync_log.clear();
  s.running_since = Clock::now();
  s.end_reason.clear();
  s.game_set_frame = -1;
  s.game_set_quit = false;
  s.game_set_final = false;
  s.sd_tie_frame = -1;
  s.sd_clear_frame = -1;
  s.sd_stage = 0;
  s.timeout_decided_frame = -1;
  s.local_quit_frame = -1;
  s.sound_allocs = s.resim_sound_allocs = s.suppressed_sound_allocs = 0;
  for (auto& v : s.snd_played)
    v.clear();
  s.snd_tag.fill(-1);
  s.snd_remaining.clear();
  s.snd_new.clear();
  s.snd_pass_open = false;
  s.snd_frame = s.snd_max_frame = -1;
  s.snd_first_run = true;
  s.audio_pass_resim = false;
  s.snd_gen.clear();
  s.snd_at_key.clear();
  for (auto& t : s.tunes)
    t.frame = -1;
  s.tunes_at_key.clear();
  s.song_at_key.clear();
  s.song_to_start = 0xFFFFFFFF;
  s.tune_restored = false;
  s.tune_undone = 0xFFFFFFFF;
  s.tune_restarting = 0;
  s.tune_restores = s.tune_restarts = 0;
  s.snd_reattach = 0;
  s.snd_to_stop.clear();
  s.sound_reattached = s.sound_reattach_gone = s.sound_stopped = s.sound_stop_gone = 0;
  s.snd_gone_why.fill(0);
  s.sound_moved = 0;
  s.sound_stops_ignored = 0;
  s.sound_stops_for_slot = 0;
  for (auto& r : s.rng_frames)
    r.frame = -1;
  s.rng_logged = false;
  s.desync_parts_sent = false;
  s.peer_desync_logged = false;
  s.io_wait_active = false;
  s.io_wait_sound = false;
  s.io_wait_strm = false;
  s.strm_wait_off = false;
  s.io_wait_n = 0;
  s.io_waits = s.sound_waits = s.io_wait_retraces = s.io_wait_timeouts = 0;
  s.io_wait_ms = s.io_wait_ms_max = 0;
  s.force_final_inited = false;  // the next match's countdown reads PPR_GPRB_FORCE_FINAL again
  s.force_final_at.clear();
  s.force_final_at_active = s.force_final_at_reenter = false;
  if (const char* v = std::getenv("PPR_GPRB_FORCE_FINAL_AT"))
  {
    // <session frame>:<port>[:first], comma separated.
    for (const auto& item : SplitString(v, ','))
    {
      const auto f = SplitString(item, ':');
      if (f.size() < 2)
        continue;
      s.force_final_at.push_back({std::strtoll(f[0].c_str(), nullptr, 0),
                                  static_cast<u32>(std::strtoul(f[1].c_str(), nullptr, 0)) & 3,
                                  f.size() > 2 && f[2] == "first"});
      INFO_LOG_FMT(BRAWLBACK, "gprb: force final at session frame {}, port {}{}",
                   s.force_final_at.back().frame, s.force_final_at.back().port,
                   s.force_final_at.back().first_only ? ", first run only" : "");
    }
  }
  s.mispredicted_passes = 0;
  s.pops = {};
  s.sample_chunks.clear();
  s.sample_bytes.clear();
  s.sample_ranges = s.ranges;
}

void PassLogClose();


void ReportGameResult(const GameResult& r)
{
  // A 2v2 party's pair room is no game (ConnectOptions::pair_room).
  if (s.net_opts.pair_room)
    return;
  std::function<void(const GameResult&)> cb;
  {
    std::lock_guard lk(s_result_callback_mutex);
    cb = s_result_callback;
  }
  if (cb)
    cb(r);
}

// A byte of the game's pause-screen quit state in SESSION (SESSION_QUIT_PORTS or
// SESSION_QUIT_STAYS; 3-4 player matches only, else 0).
u8 ReadQuitByte(const Guest& g, u32 session_off)
{
  if (!s.quit_addr)
    return 0;
  const u8* p = g.Ptr(s.quit_addr - Online::GameBridge::SESSION_QUIT_PORTS + session_off, 1);
  return p ? *p : 0;
}

// A byte of SESSION during the match (0 when the block was not found).
u8 ReadSessionByte(const Guest& g, u32 session_off)
{
  const u8* p = s.session_addr ? g.Ptr(s.session_addr + session_off, 1) : nullptr;
  return p ? *p : 0;
}

// The ports that won a game (bug report #196, a room's win stars): a 1v1's winner, else every port
// placed first (a team battle: the winning team's players still in it); none after a draw or a
// game not counted.
u8 WinnerPorts(const GameResult& r)
{
  if (r.winner >= MAX_LOBBY_PLAYERS)
    return 0;
  u8 bits = 0;
  for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
  {
    if (r.place[port] == 1)
      bits |= static_cast<u8>(1u << port);
  }
  return bits ? bits : static_cast<u8>(1u << r.winner);
}

void CountWins(const GameResult& r)
{
  const u8 won = WinnerPorts(r);
  for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
  {
    if ((won >> port) & 1)
      s.session_wins[port] = static_cast<u8>(std::min(s.session_wins[port] + 1, 255));
  }
}

// The result of a game that ended with game set, from the state every peer ended on: per port of
// the match its stocks and damage (ReadFighterFields, by player number), its team and its place in
// the game's elimination order (SESSION `out`, rolled back with the match), the winner and who
// picks the next stage. A 1v1 keeps its rule: more stocks, then less damage (P+'s time-out rule),
// the loser picks (both after a draw). 3-4 players: Online::GameSetup::DecideOutcome. A player who
// left the match (its gone flag, or its pause-screen quit: both the same on every peer) is not
// placed.
// A match on the clock (time, coin; bug report #599): each port's place by the game's own score,
// 1 = first, from Brawl's gmResultInfo ([GameGlobal +0x18], players[port] at +0x24 + port *
// 0x2AC: +0 the character, +0xE the place from 0), which the game keeps up to date during the
// match (as on its results screen: KOs - falls in time, coins in coin). All 0 in a stock match
// (gmGlobalModeMelee +0x09, its top 3 bits: 0 time, 1 stock, 2 coin), or for a port whose entry
// is not that port's fighter (its character is not the setup's). A sudden death after a tie
// leaves the places tied; its fighters have stocks, which tell them apart.
static std::array<u8, MAX_LOBBY_PLAYERS> ReadScorePlaces(const Guest& g)
{
  std::array<u8, MAX_LOBBY_PLAYERS> place{};
  const auto gg = g.Ptr32(Addr::GAME_GLOBAL_PTR);
  const auto mm = gg ? g.Ptr32(*gg + Addr::GG_MODE_MELEE) : std::nullopt;
  const u8* m = mm ? g.Ptr(*mm, Addr::MODE_MELEE_SIZE) : nullptr;
  if (!m || (m[0x09] >> 5) == 1)
    return place;
  constexpr u32 RESULT_PLAYERS = 0x24, RESULT_PLAYER_SIZE = 0x2AC, RESULT_PLACE = 0x0E;
  const auto info = g.Ptr32(*gg + 0x18);
  const u8* r = info ? g.Ptr(*info, RESULT_PLAYERS + 4 * RESULT_PLAYER_SIZE) : nullptr;
  if (!r)
    return place;
  for (int port = 0; port < 4 && port < MAX_LOBBY_PLAYERS; ++port)
  {
    const u8* pr = r + RESULT_PLAYERS + port * RESULT_PLAYER_SIZE;
    const u8 setup_char = m[0x98 + port * 0x5C];
    if (pr[0] == setup_char && pr[RESULT_PLACE] < 4)
      place[port] = static_cast<u8>(pr[RESULT_PLACE] + 1);
  }
  return place;
}

// A stock match's time-out under the rules' ledge grab limit (SESSION_LEDGE_GRAB_LIMIT, the
// match's own copy, so a replay and a spectator read the same; board card, 2026-12-22): the
// limit, each port's ledge grabs (the game's count, ReadLedgeGrabs) and the ports over it. A side
// with a player over it loses the time-out, whatever its stocks and damage, unless every side
// still in has one (then as without the limit). Only at a time-out (the tournament rule): not at
// the game set of a sudden death after one (sd_stage), where Brawl's timer still reads 0 but a KO
// ended the game, and the grabs went on counting in it.
struct LedgeGrabCheck
{
  u8 limit = 0;
  std::array<u32, 4> grabs{};
  u8 over = 0;
};
LedgeGrabCheck CheckLedgeGrabs(const Guest& g)
{
  LedgeGrabCheck c;
  const u8 limit = ReadSessionByte(g, Online::GameBridge::SESSION_LEDGE_GRAB_LIMIT);
  if (limit == 0 || s.sd_stage != 0 || !StockTimeOut(g))
    return c;
  c.limit = limit;
  c.grabs = ReadLedgeGrabs(g);
  for (int port = 0; port < 4; ++port)
  {
    if ((s.match_ports & (1u << port)) && c.grabs[port] > limit)
      c.over |= static_cast<u8>(1u << port);
  }
  return c;
}

GameResult ReadGameResult(Core::System& system)
{
  const Guest g = GuestOf(system);
  const u8 quit = ReadQuitByte(g, Online::GameBridge::SESSION_QUIT_PORTS);
  GameResult r;
  r.game = NextGame();
  r.stage = s.setup.stage;
  r.asl = s.setup.asl;
  r.frames = s.end_game_frame;
  const auto f = ReadFighterFields(g);
  const auto teams = MatchTeams(g);
  const auto score_place = ReadScorePlaces(g);
  const LedgeGrabCheck lgl = CheckLedgeGrabs(g);
  r.ledge_grab_limit = lgl.limit;
  r.ledge_grab_over = lgl.over;
  for (int port = 0; port < 4 && port < MAX_LOBBY_PLAYERS; ++port)
    r.ledge_grabs[port] = lgl.grabs[port];
  const u32 session = Online::GameBridge::SessionAddress();
  std::array<Online::GameSetup::PortEnd, Online::GameSetup::MAX_PORTS> ends{};
  bool team_battle = false;
  for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
  {
    // The team of every player of the match, also one who left (a 2v2 game reports theirs).
    if (s.match_ports & (1u << port))
      r.team[port] = teams[port];
    if (!(s.match_ports & (1u << port)) || (s.gone_enabled && s.gone_written[port]) ||
        ((quit >> port) & 1))
    {
      continue;
    }
    r.present[port] = true;
    r.stocks[port] = static_cast<s32>(f[port][2]);
    std::memcpy(&r.damage[port], &f[port][1], 4);
    r.char_kind[port] = s.setup.players[port].char_kind;
    r.team[port] = teams[port];
    team_battle = team_battle || teams[port] != NO_TEAM;
    ++r.num_players;
    auto& e = ends[port];
    e.present = true;
    e.team = teams[port];
    e.stocks = r.stocks[port];
    e.damage = r.damage[port];
    e.score_place = score_place[port];
    e.over_ledge_grabs = (lgl.over >> port) & 1;
    if (const u8* out = session ? g.Ptr(session + Online::GameBridge::SESSION_PLAYERS_OFF +
                                            port * Online::GameBridge::SESSION_PLAYER_SIZE +
                                            Online::GameBridge::SESSION_PLAYER_OUT,
                                        1) :
                                  nullptr)
    {
      e.out = *out;
    }
    // A player who was out and has stocks again played on in the sudden death after a tie
    // (SuddenDeathFollows): in the game, not placed by that elimination.
    if (e.stocks > 0)
      e.out = 0;
  }
  if (std::popcount(s.match_ports) == 2)
  {
    const int a = std::countr_zero(s.match_ports);
    const int b = 31 - std::countl_zero(s.match_ports);
    const s32 sa = r.stocks[a], sb = r.stocks[b];
    const float da = r.damage[a], db = r.damage[b];
    const u8 pa = score_place[a], pb = score_place[b];
    const bool oa = (lgl.over >> a) & 1, ob = (lgl.over >> b) & 1;
    // A time-out under a ledge grab limit with one player over it: the other wins. On the clock
    // the score first (bug report #599: the fighters have no stocks, -1, and the less damaged
    // player won). Both out of stocks (a double KO where the game has no sudden death; both -1 in
    // a tie on the clock): a draw, whatever the damage the fighters were left with.
    r.winner = static_cast<u8>(oa != ob                 ? (oa ? b : a) :
                               pa && pb && pa != pb ? (pa < pb ? a : b) :
                               sa != sb       ? (sa > sb ? a : b) :
                               sa <= 0        ? 0xFE :
                               da != db       ? (da < db ? a : b) :
                                                0xFE);
    r.pickers = r.winner == 0xFE ? static_cast<u8>(s.match_ports) :
                                   static_cast<u8>(s.match_ports & ~(1u << r.winner));
    return r;
  }
  r.left_with_stocks = static_cast<u8>(ReadSessionByte(g, Online::GameBridge::SESSION_LEFT_WITH_STOCKS) &
                                      s.match_ports);
  const auto outcome = Online::GameSetup::DecideOutcome(team_battle, ends);
  r.winner = outcome.winner;
  r.pickers = outcome.pickers;
  r.place = outcome.place;
  return r;
}
void CostSessionEnd();

// The game's sound silenced, or back to the user's settings (never their saved settings): the
// engine's (Engine::SetPlaybackMuted).
void PlaybackMute(bool mute)
{
  if (s.pb.muted == mute)
    return;
  s.pb.muted = mute;
  BrawlOnline::GetEngine().SetPlaybackMuted(mute);
}

// The throttle's paced sleep before the next loop top (CoreTimingManager::SetPacedSleepLead). A
// rollback's load and re-runs come between that sleep and the frame's XFB copy, and the frame
// after them keeps its schedule (BeginRollbackBurst), so their time made that frame's copy late:
// the present hold covered at most 8 ms and the CPU's slack, and 13-28% of presents were screen
// hitches at 80-100 ms with half the frames rolled back (Phases 23 and 28). The remote inputs
// that cause it come in during the sleep, but GekkoNet took them only at the loop top. Now the
// sleep looks at them (gekko_receive, every slice) and, when GekkoNet will roll back
// (gekko_rollback_frames), ends early by the frames it re-runs times the session's average per
// frame back, plus a margin: the rollback runs in the sleep, as in MachineSession's BoundarySleep
// (bug report #152). The SI read of such a frame's local controller comes that much earlier, so
// it is read again after the re-runs (State::local_deferred); frames without a rollback are
// unchanged, and a PC with no slack never sleeps. CPU thread.
// PPR_GPRB_RERUN_IN_SLEEP=0: the whole sleep always (A/B).
bool RerunInSleep()
{
  static const bool on = [] {
    const char* e = std::getenv("PPR_GPRB_RERUN_IN_SLEEP");
    return !(e && *e == '0');
  }();
  return on;
}

DT PacedSleepLead()
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  if (s.mode != Mode::Network || s.phase != Phase::Running || !s.gekko || !s.gekko_started)
    return {};
  gekko_receive(s.gekko);
  const int frames = gekko_rollback_frames(s.gekko);
  if (frames <= 0)
    return {};
  const double ms = frames * s.burst_ms_per_frame + PACED_LEAD_MARGIN_MS;
  s.paced_lead_ms = std::max(s.paced_lead_ms, ms);
  return std::chrono::duration_cast<DT>(DT_ms(ms));
}

// Re-run passes that another re-run pass follows draw nothing anyone sees. A pass's picture is
// copied to the screen at the start of the next pass's render (Phase 28), so the passes of an
// update before its last re-run are copied only by re-run passes, which are never shown. In those
// passes the scene root's layers (stage, fighters, items, tags: gfSceneRoot+0x399 + 0x18 * layer,
// bit 0x80, which inserts, calculates and draws the layer's models) and the shadow pass (+0x464 bit
// 0x40) are switched off with the game's own bits. The layers' effects (bit 0x20) are still drawn:
// nw4r::ef frees dead effects as it draws them, which is why skipping the whole render was not
// deterministic (Phase 28). The bits are put back at the next loop top, before any save or load,
// and in EndRunning, so no snapshot holds them cleared; a bit the game itself changed in the pass
// keeps the game's value. PPR_GPRB_RESIM_HIDE=0 turns this off (A/B runs).
// The scene root also copies the EFB to a gfCopyEFBMgr texture after some layers, every frame on
// every stage (+0x4F8 + 2 * layer: on, then the slot or -1; P+ arms slot 1 after layer 3 and slot 0
// after layer 7), and the next frame draws that copy: Pokemon Stadium 2's big screen shows slot 1
// (bug report #269: "Screen on the back of PS2 was flickering when the camera was focused on a
// character"). A hidden pass would copy a scene with no layers drawn, and the pass after it, the
// one players see, would show that. So hidden passes also make no copies (slot -1): the texture
// keeps the last drawn pass's picture. The copy only writes the texture (CopyFB heap) and GX state.
namespace ResimHide
{
constexpr u32 SCENE_ROOT = 0x8059FF80;  // g_gfSceneRoot (.sbss)
constexpr u32 LAYER_FLAGS = 0x399;
constexpr u32 LAYER_STRIDE = 0x18;
constexpr int LAYERS = 9;
constexpr u8 LAYER_DRAW = 0x80;
constexpr u32 ROOT_SHADOW = 0x464;
constexpr u8 SHADOW_ON = 0x40;
constexpr u32 LAYER_COPY = 0x4F8;  // per layer {u8 on, s8 gfCopyEFBMgr slot}
constexpr u8 NO_COPY = 0xFF;

struct Cleared
{
  u32 addr = 0;
  u8 before = 0;
  u8 written = 0;
};
std::array<Cleared, 2 * LAYERS + 1> s_cleared;
int s_count = 0;
u64 s_passes = 0;  // gprb_status resim_hidden_passes

bool Enabled()
{
  static const bool enabled = [] {
    const char* v = std::getenv("PPR_GPRB_RESIM_HIDE");
    return !v || std::strcmp(v, "0") != 0;
  }();
  return enabled;
}

void Restore(Core::System& system)
{
  if (s_count == 0)
    return;
  auto& memory = system.GetMemory();
  for (int n = 0; n < s_count; ++n)
  {
    const Cleared& c = s_cleared[n];
    if (memory.Read_U8(c.addr) == c.written)
      memory.Write_U8(c.before, c.addr);
  }
  s_count = 0;
}

void Hide(Core::System& system)
{
  auto& memory = system.GetMemory();
  const u32 root = memory.Read_U32(SCENE_ROOT);
  if (!IsMemAddr(root + LAYER_FLAGS, LAYER_STRIDE * LAYERS) || !IsMemAddr(root + ROOT_SHADOW) ||
      !IsMemAddr(root + LAYER_COPY, 2 * LAYERS))
    return;
  const auto clear = [&](u32 addr, u8 bit) {
    const u8 b = memory.Read_U8(addr);
    if (!(b & bit))
      return;
    s_cleared[s_count++] = {addr, b, static_cast<u8>(b & ~bit)};
    memory.Write_U8(static_cast<u8>(b & ~bit), addr);
  };
  for (int k = 0; k < LAYERS; ++k)
  {
    clear(root + LAYER_FLAGS + LAYER_STRIDE * k, LAYER_DRAW);
    const u32 copy = root + LAYER_COPY + 2 * k;
    const u8 slot = memory.Read_U8(copy + 1);
    if (memory.Read_U8(copy) != 0 && static_cast<s8>(slot) >= 0)
    {
      s_cleared[s_count++] = {copy + 1, slot, NO_COPY};
      memory.Write_U8(NO_COPY, copy + 1);
    }
  }
  clear(root + ROOT_SHADOW, SHADOW_ON);
  ++s_passes;
}
}  // namespace ResimHide

void EndRunning(Core::System& system, const std::string& reason)
{
  s.watch_armed.store(false);
  Rollback::InputTrace::Flush();
  ResimHide::Restore(system);
  BrawlOnline::GetEngine().SetResimRenderSkip(false);
  EiReleaseBatch();
  CostSessionEnd();
  PassLogClose();
  DestroyGekko();
  BrawlOnline::GetEngine().EndRegionMode();
  PadsClearCurrent();
  // A game set ends the session while "GAME!" still plays in slow motion, and the fighters still
  // take input there: this player's controller keeps playing this player's fighter, not the
  // fighter of the port its controller is plugged into (bug report #487: "cant hit during slomo",
  // a joiner on controller port 1 drove P1 on their own screen). From here each machine shows
  // only its own player moving; the result is already final.
  if (s.mode == Mode::Network && reason == "game set" && s.local_slot >= 0 && s.local_slot < 4)
    PadsKeepLocalAfterEnd(s.local_pad, s.local_slot);
  ClearHostPadPlaysPort();
  MotorRouteEnding();
  SetHostPadsScheduled(false);
  auto& ct = BrawlOnline::GetEngine();
  ct.ResetThrottleToNow();  // drops a rollback burst still pending
  ct.SetRollbackResimulating(false);
  ct.SetRollbackLoadWait(false);
  ct.SetRollbackAudioWaits(false);
  ct.SetRollbackSpeedAdjustment(1.0);
  if (s.io_waits)
  {
    INFO_LOG_FMT(BRAWLBACK,
                 "gprb: load waits: {} ({} for sounds), {} retraces, {:.0f} ms (max {:.0f} ms){}",
                 s.io_waits, s.sound_waits, s.io_wait_retraces, s.io_wait_ms, s.io_wait_ms_max,
                 LoadWaitUnthrottled() ? "" : ", throttled");
  }
  system.GetFifo().SetRollbackSessionDeterminism(false);
  BrawlOnline::GetEngine().SetPresentPacing(false);
  BrawlOnline::GetEngine().SetPacedSleepLead(nullptr);
  // The menus and offline play present at the frame's end (an older replay's way ends here).
  s.frame_end = false;
  BrawlOnline::GetEngine().SetFrameEndPresent(true);
  s.resim_pass = false;
  s.end_reason = reason;
  s_health_running.store(false, std::memory_order_relaxed);
  s.slow_fps = 0;  // the peers stop showing this PC as falling behind
  s.behind = false;
  if (s.mode == Mode::Network)
  {
    s.net_window.cadence = Rollback::PresentStats::TakeCadence();
    s.net_window.pad_reads = TakeHostPadReadStats();
    if (s.net_window.frames)
      CloseNetWindowClock();
    NetStatsFold(s.net_total, s.net_window);
    s.net_window = {};
    if (s.net_total.frames)
    {
      INFO_LOG_FMT(BRAWLBACK, "gprb net: session: {}", NetStatsLine(s.net_total));
      LogPerfVerdict(s.net_total);
      LogSuggestStats();
    }
  }
  s.end_game_frame = GuestOf(system).U32(Addr::GAME_FRAME + 4).value_or(0);
  INFO_LOG_FMT(BRAWLBACK, "gprb: session ended at game frame {} ({}), {} rollbacks, {} desyncs",
               s.end_game_frame, reason, s.rollbacks, s.desyncs);
  if (s.mode == Mode::SyncTest)
  {
    s.phase = Phase::Ended;
  }
  else if (s.mode == Mode::Playback)
  {
    // The replay's last frame ran: the game ends its match as it did for the player who recorded
    // it (GameBridge's LOCAL): GAME! and a quit by themselves, a disconnect with DISCONNECTED, a
    // desync with DESYNC DETECTED, a quit of a 3-4 player match as that player's own.
    s.phase = Phase::Ended;
    s.pb.finished = true;
    PlaybackMute(false);
    if (reason == "replay ended")
    {
      const std::string& m = s.pb.end_method;
      s.pb.end_desynced = m == "desync";
      s.pb.end_quit_left = m == "quit-left";
      s.pb.end_disconnected = !s.pb.end_desynced && !s.pb.end_quit_left && m != "game" &&
                              m != "quit" && m != "runback";
    }
    if (s.pb.stopped)
      s.pb.end_quit_left = true;
    s.await_scene_exit = true;
    INFO_LOG_FMT(BRAWLBACK, "replay: playback ended ({}; recorded end: {}), {} frames checked, {}",
                 reason, s.pb.end_method.empty() ? "incomplete" : s.pb.end_method,
                 s.pb.frames_checked,
                 s.pb.desync_frame < 0 ? std::string("no desync") :
                                         fmt::format("desynced at frame {}", s.pb.desync_frame));
    if (!s.pb.stopped && (!s.pb.live || s.pb.room_watch))
      OSD::AddMessage("Replay finished", OSD::Duration::NORMAL);
  }
  else
  {
    // A pause-screen quit that ended the match for everyone (docs/game-code.md §11, the quit
    // per mode): who quit and whether with L+R+Y, from the state both peers ended on. Ranked
    // (SetQuitLoses): the quitter lost the game. Otherwise it does not count (a room's set plays
    // it again, Online/Ranked.cpp), and a runback sets the next game up as this one again.
    std::optional<MatchSetup> runback;
    std::optional<GameResult> replay_result;
    if (reason == "quit")
    {
      const Guest g = GuestOf(system);
      const u8 by = ReadSessionByte(g, Online::GameBridge::SESSION_QUIT_BY);
      if (by >= 1 && by <= MAX_LOBBY_PLAYERS && (s.match_ports & (1u << (by - 1))))
      {
        GameResult r = ReadGameResult(system);
        r.quitter = static_cast<u8>(by - 1);
        const bool rb = ReadSessionByte(g, Online::GameBridge::SESSION_QUIT_RUNBACK) != 0;
        r.end = rb ? GameEnd::Runback : GameEnd::Quit;
        if (s_quit_loses && std::popcount(s.match_ports) == 2)
        {
          r.end = GameEnd::Quit;
          r.winner = static_cast<u8>(std::countr_zero(s.match_ports & ~(1u << r.quitter)));
          r.pickers = static_cast<u8>(1u << r.quitter);
          s.last_winner = r.winner;
          s.last_pickers = r.pickers;
          CountWins(r);
        }
        else
        {
          r.winner = 0xFF;
          r.pickers = 0;
          if (rb && s.setup.game != 0)
            runback = s.setup;
        }
        INFO_LOG_FMT(BRAWLBACK, "gprb lobby: game {} quit by P{}{}{}", r.game, r.quitter + 1,
                     rb ? " with L+R+Y (runback)" : "",
                     r.winner < MAX_LOBBY_PLAYERS ? fmt::format(": P{} wins it", r.winner + 1) :
                     runback ? ": the same match again" : ": not counted");
        replay_result = r;
        ReportGameResult(r);
      }
    }
    // The winner (lobby: the loser picks the next stage in Direct), from the state both peers
    // ended on: more stocks, then less damage (P+'s time-out rule); equal is a draw.
    if (reason == "game set")
    {
      const GameResult r = ReadGameResult(system);
      s.last_winner = r.winner;
      s.last_pickers = r.pickers;
      CountWins(r);
      std::string who;
      for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
      {
        if (r.present[port])
        {
          who += fmt::format(" P{} {}/{}", port + 1, r.stocks[port], r.damage[port]);
          if (r.num_players > 2)
            who += fmt::format(" place {}", r.place[port]);
        }
      }
      if (r.ledge_grab_limit != 0)
      {
        who += fmt::format("; time-out, ledge grabs (limit {}):", r.ledge_grab_limit);
        for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
        {
          if (r.present[port])
            who += fmt::format(" P{} {}{}", port + 1, r.ledge_grabs[port],
                               (r.ledge_grab_over >> port) & 1 ? " over" : "");
        }
      }
      INFO_LOG_FMT(BRAWLBACK, "gprb lobby: game {} winner {} stage pickers {:#x} (stocks/damage:{})",
                   r.game, r.winner, r.pickers, who);
      replay_result = r;
      ReportGameResult(r);
    }
    // A desync where the game starts again (SetDesyncRecovery; docs/game-code.md, desync
    // recovery): this machine's checksums of its last confirmed frames, which the others get with
    // every state message until the next game starts, and the setup the next game repeats. The
    // game has no result: Online/Ranked.cpp plays its set game again.
    s.recovery.pending = false;
    if (reason == "desync")
      ++s.session_desyncs;
    const u32 desync_limit = s_desync_limit;
    s.desync_cancelled = reason == "desync" && desync_limit != 0 && s.session_desyncs >= desync_limit;
    if (s.desync_cancelled)
    {
      // The session's last desync allowed (SetDesyncLimit; Ranked, card 1012): the game is
      // cancelled, not played again. Online/Ranked.cpp ends the set.
      INFO_LOG_FMT(BRAWLBACK, "gprb lobby: game {} desynced, the session's desync {} of {}: cancelled",
                   NextGame(), s.session_desyncs, desync_limit);
      GameResult r;
      r.end = GameEnd::Desync;
      r.cancelled = true;
      r.game = NextGame();
      r.stage = s.setup.stage;
      r.asl = s.setup.asl;
      r.frames = s.end_game_frame;
      ReportGameResult(r);
    }
    else if (reason == "desync" && s_desync_recovery)
    {
      RecoveryList& l = s.recovery.list;
      l = {};
      l.match = s.match_index;
      const s64 last = s.current_frame - MAX_ROLLBACK_FRAMES - 1;
      l.from = std::max<s64>(0, last - RECOVERY_WINDOW + 1);
      for (s64 f = l.from; f <= last; ++f)
      {
        const FrameRecord& rec = s.history[static_cast<size_t>(f) % s.history.size()];
        l.crcs.push_back(rec.frame == f ? rec.checksum : 0);
      }
      s.recovery.setup = s.setup;
      s.recovery.pending = true;
      INFO_LOG_FMT(BRAWLBACK, "gprb lobby: game {} desynced: it starts again from the last frame "
                              "every machine agrees on (ours: frames {}-{})",
                   NextGame(), l.from, last);
      GameResult r;
      r.end = GameEnd::Desync;
      r.game = NextGame();
      r.stage = s.setup.stage;
      r.asl = s.setup.asl;
      r.frames = s.end_game_frame;
      ReportGameResult(r);
    }
    EndReplay(system, reason, replay_result ? &*replay_result : nullptr);
    // Ready for the next match on the same connection.
    bool seen = false;
    ForEachPeer([&](int, PeerView& p) {
      seen = seen || (p.seen && !p.left);
      p.at_s = p.applied = p.at_start = p.go = false;
      p.sync = {};
      p.task_order_valid = false;
      p.match_ports = 0;
      p.hold_valid = p.holds_valid = false;
      p.hold_after = false;
      p.holds_until = 0;
      p.cd_ok = false;
      p.cd_ahead = 0;
      p.cd_own.clear();
      p.cd_agreed.clear();
    });
    s.phase = seen && !s.peer_left ? Phase::Connected : Phase::Ended;
    // 2v2 (docs/design/2v2.md): a player who left during the match broke the group up: the others
    // search again. This player's own quit: back to the party's CSS (it left). Otherwise the next
    // game's ready-up starts now.
    if (Twos())
    {
      std::string left;
      ForEachPeer([&](int slot, PeerView& p) {
        if (p.left)
          left += (left.empty() ? "" : " & ") + PeerName(slot);
      });
      if (reason == "quit left")
        EndTwos(TwosEndKind::Idle, "");
      else if (!left.empty() || s.phase == Phase::Ended)
        EndTwos(TwosEndKind::Search, left.empty() ? std::string("The group broke up") : left + " left");
      else
        s.twos_ready_until = Clock::now() + std::chrono::seconds(TWOS_READY_SECONDS);
    }
    s.at_s = s.applied = s.at_start = s.go = false;
    s.holds_valid = false;
    s.holds_until = 0;
    CountdownInputReset();
    s.did_frame0 = false;
    s.sync = {};
    s.start_at.reset();
    s.countdown_at.reset();
    ++s.match_index;
    s.await_scene_exit = true;
    if (runback)
    {
      // Every machine sets it up itself from the same setup (the host's copy is then the same and
      // is not taken again): the game goes from the match straight into this one.
      runback->game = NextGame();
      runback->restore = {};  // a runback of a restarted game starts from the beginning
      s.setup = *runback;
      NoteGameStage(runback->stage);
      INFO_LOG_FMT(BRAWLBACK, "gprb lobby: game {} setup: the last game again (runback), stage {:#x}",
                   runback->game, runback->stage);
    }
  }
  s.match_ports = 0;
  s.gone_enabled = false;
  s.gone_addr = 0;
  s.quit_addr = 0;
  s.session_addr = 0;
}

// ---------------------------------------------------------------------------------------------
// Per-frame (CPU thread)

void RecordFrame(s64 frame, u32 checksum, const FrameRecord& r)
{
  FrameRecord rec = r;
  rec.frame = frame;
  rec.checksum = checksum;
  s.history[static_cast<size_t>(frame) % s.history.size()] = rec;
}

std::vector<u64> RegionChunkHashes(Core::System& system, u64* total)
{
  const Guest g(system.GetMemory());
  std::vector<u64> out;
  XXH3_state_t* st = XXH3_createState();
  XXH3_64bits_reset(st);
  for (const auto& r : s.ranges)
  {
    for (u32 off = 0; off < r.size; off += REGION_CHUNK)
    {
      const u32 n = std::min(REGION_CHUNK, r.size - off);
      if (const u8* p = g.Ptr(r.addr + off, n))
      {
        out.push_back(XXH3_64bits(p, n));
        XXH3_64bits_update(st, p, n);
      }
      else
      {
        out.push_back(0);
      }
    }
  }
  *total = XXH3_64bits_digest(st);
  XXH3_freeState(st);
  return out;
}

// Diagnostics (PPR_GPRB_DIFF_FRAME=N): copy the region set at frame N's first save, and at its
// next save (the resimulation) log every differing 32-byte span with both values.
void RegionByteDiff(Core::System& system, s64 frame)
{
  static const char* env = std::getenv("PPR_GPRB_DIFF_FRAME");
  if (!env || frame != static_cast<s64>(strtoll(env, nullptr, 10)))
    return;
  static std::vector<u8> first;
  static int done = 0;
  if (done >= 2)
    return;
  const Guest g(system.GetMemory());
  std::vector<u8> now;

  for (const auto& r : s.ranges)
  {
    if (const u8* p = g.Ptr(r.addr, r.size))
    {
      now.insert(now.end(), p, p + r.size);
    }
  }
  if (done++ == 0)
  {
    first = std::move(now);
    return;
  }
  int shown = 0;
  size_t base = 0;
  for (const auto& r : s.ranges)
  {
    if (!g.Ptr(r.addr, r.size))
      continue;
    for (u32 off = 0; off < r.size && shown < 400; off += 32)
    {
      const u32 n = std::min<u32>(32, r.size - off);
      if (base + off + n <= first.size() && base + off + n <= now.size() &&
          std::memcmp(first.data() + base + off, now.data() + base + off, n) != 0)
      {
        std::string a, b;
        for (u32 k = 0; k < n; ++k)
        {
          a += fmt::format("{:02x}", first[base + off + k]);
          b += fmt::format("{:02x}", now[base + off + k]);
        }
        WARN_LOG_FMT(BRAWLBACK, "gprb diff {:08x}: {} | {}", r.addr + off, a, b);
        ++shown;
      }
    }
    base += r.size;
  }
  WARN_LOG_FMT(BRAWLBACK, "gprb diff: frame {} done ({} spans shown)", frame, shown);
}

// Diagnostics (PPR_GPRB_DUMP_FRAMES=f1,f2,... and PPR_GPRB_DUMP_DIR): every save of those session
// frames writes the region set's bytes to <dir>/f<frame>-<n>.bin (n counts that frame's saves:
// the last one is the confirmed state), and the ranges once to <dir>/ranges.txt.
void RegionDump(Core::System& system, s64 frame)
{
  static const char* frames_env = std::getenv("PPR_GPRB_DUMP_FRAMES");
  static const char* dir = std::getenv("PPR_GPRB_DUMP_DIR");
  if (!frames_env || !dir)
    return;
  static std::vector<s64> frames = [] {
    std::vector<s64> out;
    std::string v = frames_env;
    size_t pos = 0;
    while (pos < v.size())
    {
      const size_t comma = v.find(',', pos);
      out.push_back(std::strtoll(v.substr(pos, comma - pos).c_str(), nullptr, 10));
      if (comma == std::string::npos)
        break;
      pos = comma + 1;
    }
    return out;
  }();
  if (std::find(frames.begin(), frames.end(), frame) == frames.end())
    return;
  static std::map<s64, int> count;
  static bool wrote_ranges = false;
  if (!wrote_ranges)
  {
    wrote_ranges = true;
    if (FILE* f = std::fopen(fmt::format("{}/ranges.txt", dir).c_str(), "w"))
    {
      for (const auto& r : s.ranges)
        std::fprintf(f, "%08x %08x %s\n", r.addr, r.size, r.label.c_str());
      std::fclose(f);
    }
  }
  const int n = count[frame]++;
  if (std::getenv("PPR_GPRB_DUMP_FULL"))
  {
    // Whole MEM1 and MEM2, for finding state outside the region set.
    auto& mem = system.GetMemory();
    if (FILE* f = std::fopen(fmt::format("{}/m1-f{}-{}.bin", dir, frame, n).c_str(), "wb"))
    {
      std::fwrite(mem.GetRAM(), 1, mem.GetRamSizeReal(), f);
      std::fclose(f);
    }
    if (FILE* f = std::fopen(fmt::format("{}/m2-f{}-{}.bin", dir, frame, n).c_str(), "wb"))
    {
      std::fwrite(mem.GetEXRAM(), 1, mem.GetExRamSizeReal(), f);
      std::fclose(f);
    }
  }
  const Guest g(system.GetMemory());
  if (FILE* f = std::fopen(fmt::format("{}/f{}-{}.bin", dir, frame, n).c_str(), "wb"))
  {
    for (const auto& r : s.ranges)
    {
      if (const u8* p = g.Ptr(r.addr, r.size))
        std::fwrite(p, 1, r.size, f);
      else
      {
        std::vector<u8> zeros(r.size);
        std::fwrite(zeros.data(), 1, zeros.size(), f);
      }
    }
    std::fclose(f);
  }
}

u32 ChunkAddress(size_t index)
{
  for (const auto& r : s.ranges)
  {
    const size_t n = (r.size + REGION_CHUNK - 1) / REGION_CHUNK;
    if (index < n)
      return r.addr + static_cast<u32>(index) * REGION_CHUNK;
    index -= n;
  }
  return 0;
}

void LogRngCalls(s64 frame, std::string_view why);

// Whether a rollback could still load the end state of `frame` (the pass that just ended). A
// rollback loads the frame before the first mispredicted one, and only frames after GekkoNet's
// confirmed frame (every player's input in) can be mispredicted: once frame + 1 is confirmed, the
// snapshot is never loaded and is skipped; the checksum is still taken. At the loop top, what
// arrived since the last poll is taken in first (gekko_receive). A snapshot copies what was
// written since the one before it, so at most MAX_SKIPPED_SNAPSHOTS go by in a row. Network
// sessions only, and none once a player has left (a disconnected player's inputs may still be
// rewritten by GekkoNet's claims). PPR_GPRB_SAVE_EVERY_FRAME=1 saves every frame,
// PPR_GPRB_MAX_SKIPPED_SNAPSHOTS=n sets the cap (GitHub issue #15).
bool NeedsSnapshot(s64 frame)
{
  static const bool every_frame = [] {
    const char* e = std::getenv("PPR_GPRB_SAVE_EVERY_FRAME");
    return e && *e == '1';
  }();
  static const int max_skipped = [] {
    const char* e = std::getenv("PPR_GPRB_MAX_SKIPPED_SNAPSHOTS");
    return e ? std::max(0, std::atoi(e)) : MAX_SKIPPED_SNAPSHOTS;
  }();
  if (every_frame || s.mode != Mode::Network || !s.gekko || !s.gekko_started || s.replay)
    return true;
  if (s.snapshots_skipped_in_row >= max_skipped)
    return true;
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  bool anyone_left = false;
  ForEachPeer([&](int, const PeerView& p) {
    anyone_left |= p.left || p.drop_requested || p.gekko_dropped;
  });
  if (anyone_left)
    return true;
  if (s.iteration == 0)
    gekko_receive(s.gekko);
  // A rollback the inputs in hand already call for loads a frame before this one: snapshot as
  // before (ProcessGekkoUpdate would take it late otherwise). Inputs that arrive later cannot
  // call for one that reaches this frame: frame + 1 and all before it are in.
  return !(gekko_confirmed_frame(s.gekko) >= frame + 1 && gekko_rollback_frames(s.gekko) == 0);
}

// Playback came apart from the file at `frame`. A file from before the item marks were kept
// (MatchMarks) does not say whether the match before it had the Dragoon, so its players may have
// played without the one that is due here: the match is played again from its first frame without
// it (RestartWithItemMarks), once, and if that comes apart sooner, as it was. True: it will be.
bool ItemMarksDiffer(s64 frame)
{
  auto& pb = s.pb;
  if (pb.marks_restart)
    return true;
  if (pb.clip_recording || !s.pb_keys->Has(pb.file->first_frame))
    return false;
  if (pb.marks_unknown)
  {
    pb.marks_unknown = false;
    pb.marks_without = true;
    pb.marks_frame = frame;
  }
  else if (pb.marks_without && frame < pb.marks_frame)
  {
    pb.marks_without = false;
  }
  else
  {
    return false;
  }
  pb.marks_restart = true;
  return true;
}

void PerformQueuedSave(Core::System& system)
{
  if (!s.queued_save.pending)
    return;
  s.queued_save.pending = false;
  if (s.mode == Mode::Playback)
  {
    // Nothing is rolled back: no snapshot. The frame's checksum against the file's (the
    // recorder's machine computed it after the same frame).
    const Guest g(system.GetMemory());
    FrameRecord rec;
    const s64 f = s.queued_save.frame;
    const u32 crc = FrameChecksum(g, &rec);
    RecordFrame(f, crc, rec);
    const auto& file = *s.pb.file;
    if (!s.pb.preview && f >= file.first_frame &&
        f - file.first_frame < static_cast<s64>(file.checksums.size()) &&
        (s.pb.final_frame < 0 || f <= s.pb.final_frame) && (f + 1) % s.pb.sums_every == 0)
    {
      const u32 want = file.checksums[static_cast<size_t>(f - file.first_frame)];
      // (An offline game on a Wii runs several frames in one go when it is late: no checksum of those before the last.)
      const bool none = want == 0 && s.pb.sums_every > 1 && s.pb.offline;
      if (!none)
        ++s.pb.frames_checked;
      if (!none && want != crc && s.pb.desync_frame < 0 && !ItemMarksDiffer(f))
      {
        s.pb.desync_frame = f;
        std::string parts;
        for (const auto& p : file.parts)
        {
          if (p.frame == f)
          {
            parts = fmt::format(" (rng {:08x} {:08x} {:08x} fighters {:08x} recorded)", p.rng[0],
                                p.rng[1], p.rng[2], p.fighters_crc);
          }
        }
        s.pb.desync_text = fmt::format(
            "frame {} (game frame {}): checksum {:08x}, recorded {:08x}; rng {:08x} {:08x} {:08x} "
            "fighters {:08x}{}",
            f, g.U32(Addr::GAME_FRAME + 4).value_or(0), crc, want, rec.rng[0], rec.rng[1],
            rec.rng[2], rec.fighters_crc, parts);
        WARN_LOG_FMT(BRAWLBACK, "replay: playback differs from the recording from {}",
                     s.pb.desync_text);
        LogRngCalls(f, "difference from the recording");
        const s64 seconds = std::max<s64>(f, 0) / 60;
        OSD::AddMessage(fmt::format("The replay desynced at {}:{:02} (frame {}). From here the game "
                                    "may differ from what was played.",
                                    seconds / 60, seconds % 60, f),
                        OSD::Duration::VERY_LONG, OSD::Color::YELLOW);
      }
    }
    return;
  }
  if (NeedsSnapshot(s.queued_save.frame))
  {
    BrawlOnline::GetEngine().SaveFrame(s.queued_save.frame);
    s.snapshots_skipped_in_row = 0;
    s.newest_snapshot_skipped = false;
  }
  else
  {
    ++s.snapshots_skipped;
    ++s.snapshots_skipped_in_row;
    s.newest_snapshot_skipped = true;
  }
  const Guest g(system.GetMemory());
  FrameRecord rec;
  const u32 crc = FrameChecksum(g, &rec);
  if (s.queued_save.checksum)
    *s.queued_save.checksum = crc;
  RegionDump(system, s.queued_save.frame);
  if (s.sample_every && s.queued_save.frame % s.sample_every == 0)
  {
    u64 total = 0;
    s.sample_chunks[s.queued_save.frame] = RegionChunkHashes(system, &total);
    if (!s.sample_watch.empty())
    {
      std::vector<u8> bytes;
      for (const auto& [addr, size] : s.sample_watch)
      {
        if (const u8* p = g.Ptr(addr, size))
          bytes.insert(bytes.end(), p, p + size);
        else
          bytes.insert(bytes.end(), size, 0);
      }
      s.sample_bytes[s.queued_save.frame] = std::move(bytes);
    }
  }
  const bool hash = s.mode == Mode::SyncTest ? s.st_opts.hash_regions : s.net_opts.hash_regions;
  if (hash)
  {
    u64 total = 0;
    auto chunks = RegionChunkHashes(system, &total);
    RegionByteDiff(system, s.queued_save.frame);
    rec.region_hash = total;
    const s64 f = s.queued_save.frame;
    auto it = s.region_chunks.find(f);
    if (it != s.region_chunks.end())
    {
      if (it->second != chunks)
      {
        ++s.region_mismatches;
        if (s.region_mismatch_log.size() < 200)
        {
          std::string addrs;
          int shown = 0;
          for (size_t i = 0; i < chunks.size() && i < it->second.size(); ++i)
          {
            if (chunks[i] != it->second[i] && shown++ < 24)
              addrs += fmt::format(" {:08x}", ChunkAddress(i));
          }
          s.region_mismatch_log.push_back(fmt::format("frame {}:{}", f, addrs));
          WARN_LOG_FMT(BRAWLBACK, "gprb synctest: frame {} region differs from its first run:{}", f,
                       addrs);
        }
      }
    }
    else
    {
      s.region_chunks.emplace(f, std::move(chunks));
      while (s.region_chunks.size() > 16)
        s.region_chunks.erase(s.region_chunks.begin());
    }
  }
  if (s.mode == Mode::Network)
  {
    // What a rollback changed on screen: a frame's first re-run against its first run.
    auto& first = s.first_runs[static_cast<size_t>(s.queued_save.frame) % s.first_runs.size()];
    if (first.frame != s.queued_save.frame)
    {
      first = rec;
      first.frame = s.queued_save.frame;
      first.checksum = 0;  // not compared yet
    }
    else if (first.checksum == 0)
    {
      first.checksum = 1;
      ++s.pops.compared;
      bool action = false;
      double move = 0;
      for (size_t port = 0; port < rec.fighters.size(); ++port)
      {
        const auto& a = first.fighters[port];
        const auto& b = rec.fighters[port];
        if (a[0] == 0xff || b[0] == 0xff)
          continue;
        action |= a[5] != b[5];
        const auto f = [](u32 v) { return std::bit_cast<float>(v); };
        move = std::max<double>(move, std::hypot(f(a[3]) - f(b[3]), f(a[4]) - f(b[4])));
      }
      s.pops.action += action;
      if (move > 0.5)
      {
        ++s.pops.moved;
        s.pops.move_sum += move;
        s.pops.move_max = std::max(s.pops.move_max, move);
      }
    }
  }
  if (s.mode == Mode::SyncTest)
  {
    // Sync test diagnostics: compare each part with the frame's first run. In a network session a
    // re-run differs from the first run whenever the prediction was wrong: only noise there.
    auto& first = s.first_runs[static_cast<size_t>(s.queued_save.frame) % s.first_runs.size()];
    if (first.frame == s.queued_save.frame)
    {
      if (first.checksum != crc && s.desync_log.size() < 200)
      {
        const Guest g2(system.GetMemory());
        const u32 gf = g2.U32(Addr::GAME_FRAME + 4).value_or(0);
        std::string what = fmt::format("frame {} (game frame {}):", s.queued_save.frame, gf);
        if (first.rng != rec.rng)
          what += fmt::format(" rng {:08x} {:08x} {:08x} -> {:08x} {:08x} {:08x}", first.rng[0], first.rng[1],
                              first.rng[2], rec.rng[0], rec.rng[1], rec.rng[2]);
        if (first.fighters_crc != rec.fighters_crc)
          what += fmt::format(" fighters {:08x} -> {:08x}", first.fighters_crc, rec.fighters_crc);
        if (first.game_frame != gf)
          what += fmt::format(" game frame {} -> {}", first.game_frame, gf);
        s.desync_log.push_back(what);
        WARN_LOG_FMT(BRAWLBACK, "gprb synctest: checksum differs from the first run, {}", what);
      }
    }
    else
    {
      first = rec;
      first.frame = s.queued_save.frame;
      first.checksum = crc;
      first.game_frame = GuestOf(system).U32(Addr::GAME_FRAME + 4).value_or(0);
    }
  }
  RecordFrame(s.queued_save.frame, crc, rec);
  if (Replay::Active())
  {
    Replay::Parts parts;
    parts.rng = rec.rng;
    parts.fighters_crc = rec.fighters_crc;
    Replay::OnSave(system, s.queued_save.frame, crc, parts);
  }
}

// GekkoNet's save of frame 0 (the session's first state): the first snapshot of the region set.
void InitialSave(Core::System& system, unsigned int* checksum, int frame)
{
  BrawlOnline::GetEngine().SaveFrame(frame);
  s.snapshots_skipped_in_row = 0;
  s.newest_snapshot_skipped = false;
  FrameRecord rec;
  const u32 crc = FrameChecksum(GuestOf(system), &rec);
  if (checksum)
    *checksum = crc;
}

bool ProcessGekkoUpdate(Core::System& system, GekkoGameEvent** events, int count);

// A rollback is about to load: the frames it re-runs must not push the presented frame after them
// back in wall-clock time (CoreTimingManager::BeginRollbackBurst). PPR_GPRB_OLD_THROTTLE=1 keeps
// the old behaviour (the throttle re-anchored at the presented frame), for comparisons.
void BeginBurst(Core::System& system)
{
  static const bool old_throttle = std::getenv("PPR_GPRB_OLD_THROTTLE") != nullptr;
  if (!old_throttle)
    BrawlOnline::GetEngine().BeginRollbackBurst();
  if (!s.burst_open)
  {
    s.burst_open = true;
    s.burst_t0 = Clock::now();
  }
}

// The link to the remote player with the highest ping (a 1v1: the peer); false without one.
bool WorstLink(GekkoNetworkStats* out)
{
  if (!s.gekko)
    return false;
  bool any = false;
  ForEachPeer([&](int, const PeerView& p) {
    if (p.handle < 0 || p.gekko_dropped)
      return;
    GekkoNetworkStats st{};
    gekko_network_stats(s.gekko, p.handle, &st);
    if (!any || st.avg_ping > out->avg_ping)
      *out = st;
    any = true;
  });
  return any;
}

constexpr u64 NET_STATS_WINDOW = 600;  // displayed frames (10 s)
constexpr double FRAME_US = 1e6 * 1001.0 / 60000.0;

// GekkoNet took the local input of `frame`, read at `read` (input suggestions: what the peers know
// of this player's controller from now on). Under s.mutex.
void SuggestNoteLocalInput(int frame, Clock::time_point read, const u8* in)
{
  Suggest::NoteLocalInput(frame, read, in, FRAME_US / std::max(s.speed_factor, 0.25));
}

constexpr double LATE_MS = 2.0;

std::string NetStatsLine(const State::NetStats& w)
{
  const double n = static_cast<double>(std::max<u64>(w.frames, 1));
  std::string line = fmt::format("{} frames", w.frames);
  if (w.wall_ms > 0)
    line += fmt::format(" in {:.1f} s ({:.1f}/s)", w.wall_ms / 1000, w.frames * 1000.0 / w.wall_ms);
  line += fmt::format(
      ", rollbacks {} ({:.1f}%), resimulated {} (avg depth {:.2f}, max {}), "
      "rollback cost avg {:.2f} ms max {:.2f} ms, late frames {} ({} after a rollback, max {:.1f} ms), "
      "waits for the peer {} ({:.0f} ms, max {:.1f} ms), frames ahead avg {:.2f} [{:.2f}, {:.2f}], "
      "speed [{:.4f}, {:.4f}], catch-up frames {}",
      w.rollbacks, 100.0 * w.rollbacks / n, w.resim,
      w.rollbacks ? static_cast<double>(w.resim) / w.rollbacks : 0.0, w.max_depth,
      w.bursts ? w.burst_ms / w.bursts : 0.0, w.burst_ms_max, w.late, w.late_after_rollback,
      w.late_ms_max, w.stalls,
      w.stall_ms, w.stall_ms_max, w.ahead_sum / n, w.frames ? w.ahead_min : 0.0,
      w.frames ? w.ahead_max : 0.0, w.frames ? w.speed_min : 1.0, w.frames ? w.speed_max : 1.0,
      w.advances);
  if (w.prepaid || w.lead_unused)
  {
    line += fmt::format(", rollbacks run in the sleep {} (lead avg {:.2f} ms), early wakes without "
                        "one {}",
                        w.prepaid, w.prepaid ? w.prepaid_lead_ms / w.prepaid : 0.0, w.lead_unused);
  }
  if (w.followed)
  {
    line += fmt::format(", frames at the peer's speed {} (the peer at {:.1f}/s)", w.followed,
                        w.peer_fps_sum / static_cast<double>(w.followed));
  }
  if (const auto& c = w.cadence; c.presents)
  {
    const double mean = c.interval_ms_sum / c.presents;
    const double sd = std::sqrt(std::max(0.0, c.interval_ms_sq / c.presents - mean * mean));
    line += fmt::format(", presents {} (interval sd {:.2f} ms, max {:.1f} ms), screen hitches {:.1f}",
                        c.presents, sd, c.interval_ms_max, c.hitches);
    if (c.holds)
    {
      line += fmt::format(", held {} (avg {:.2f} ms, max {:.1f} ms)", c.holds,
                          c.hold_ms_sum / c.holds, c.hold_ms_max);
    }
  }
  if (w.pad_age_n)
  {
    line += fmt::format(", pad sample age avg {:.1f} ms max {:.1f} ms", w.pad_age_sum / w.pad_age_n,
                        w.pad_age_max);
  }
  if (w.loop_top_reads)
    line += fmt::format(", {} read after the loop top's wait", w.loop_top_reads);
  if (const HostPadReadStats& r = w.pad_reads;
      r.on_time + r.latched + r.relatched + r.late_history + r.late_live + r.late_far)
  {
    line += fmt::format(", pad reads {} on time, {} in re-runs ({} read anew), late {} from history "
                        "{} live, {} far behind read now (max {:.1f} ms); host decode used {}, "
                        "declined {}, checked {}, differed {}; passes of an older read {}; read "
                        "after a rollback {} (declined {}); catching up {}, held {}",
                        r.on_time, r.latched + r.relatched, r.relatched, r.late_history,
                        r.late_live, r.late_far, r.late_max_ms, r.decode_used, r.decode_declined,
                        r.decode_checked, r.decode_mismatched, r.pass_older, r.deferred_read,
                        r.deferred_declined, r.catch_up, r.held);
  }
  return line;
}

// The window's wall-clock time ends here and the next window's starts.
void CloseNetWindowClock()
{
  const auto now = Clock::now();
  if (s.net_window_t0 != Clock::time_point{})
    s.net_window.wall_ms = std::chrono::duration<double, std::milli>(now - s.net_window_t0).count();
  s.net_window_t0 = now;
}

void NetStatsFold(State::NetStats& t, const State::NetStats& w)
{
  t.frames += w.frames;
  t.rollbacks += w.rollbacks;
  t.resim += w.resim;
  t.max_depth = std::max(t.max_depth, w.max_depth);
  t.bursts += w.bursts;
  t.followed += w.followed;
  t.peer_fps_sum += w.peer_fps_sum;
  t.late += w.late;
  t.late_after_rollback += w.late_after_rollback;
  t.burst_ms += w.burst_ms;
  t.burst_ms_max = std::max(t.burst_ms_max, w.burst_ms_max);
  t.late_ms_max = std::max(t.late_ms_max, w.late_ms_max);
  t.stalls += w.stalls;
  t.prepaid += w.prepaid;
  t.lead_unused += w.lead_unused;
  t.prepaid_lead_ms += w.prepaid_lead_ms;
  t.advances += w.advances;
  t.wall_ms += w.wall_ms;
  t.stall_ms += w.stall_ms;
  t.stall_ms_max = std::max(t.stall_ms_max, w.stall_ms_max);
  t.ahead_sum += w.ahead_sum;
  t.ahead_min = std::min(t.ahead_min, w.ahead_min);
  t.ahead_max = std::max(t.ahead_max, w.ahead_max);
  t.speed_min = std::min(t.speed_min, w.speed_min);
  t.speed_max = std::max(t.speed_max, w.speed_max);
  t.pad_age_sum += w.pad_age_sum;
  t.pad_age_max = std::max(t.pad_age_max, w.pad_age_max);
  t.pad_age_n += w.pad_age_n;
  t.pad_reads.on_time += w.pad_reads.on_time;
  t.pad_reads.late_history += w.pad_reads.late_history;
  t.pad_reads.late_live += w.pad_reads.late_live;
  t.pad_reads.late_far += w.pad_reads.late_far;
  t.pad_reads.decode_used += w.pad_reads.decode_used;
  t.pad_reads.decode_declined += w.pad_reads.decode_declined;
  t.pad_reads.decode_checked += w.pad_reads.decode_checked;
  t.pad_reads.decode_mismatched += w.pad_reads.decode_mismatched;
  t.pad_reads.pass_older += w.pad_reads.pass_older;
  t.pad_reads.latched += w.pad_reads.latched;
  t.pad_reads.relatched += w.pad_reads.relatched;
  t.pad_reads.deferred_read += w.pad_reads.deferred_read;
  t.pad_reads.deferred_declined += w.pad_reads.deferred_declined;
  t.pad_reads.catch_up += w.pad_reads.catch_up;
  t.pad_reads.held += w.pad_reads.held;
  t.pad_reads.late_max_ms = std::max(t.pad_reads.late_max_ms, w.pad_reads.late_max_ms);
  t.cadence.presents += w.cadence.presents;
  t.cadence.hitches += w.cadence.hitches;
  t.cadence.holds += w.cadence.holds;
  t.cadence.hold_ms_sum += w.cadence.hold_ms_sum;
  t.cadence.hold_ms_max = std::max(t.cadence.hold_ms_max, w.cadence.hold_ms_max);
  t.cadence.interval_ms_sum += w.cadence.interval_ms_sum;
  t.cadence.interval_ms_sq += w.cadence.interval_ms_sq;
  t.cadence.interval_ms_max = std::max(t.cadence.interval_ms_max, w.cadence.interval_ms_max);
}

// Input suggestions (Gprb::Suggest): what this machine sent, and what the peers' did to its
// predictions of them.
void LogSuggestStats()
{
  const Suggest::SenderStats tx = Suggest::Stats();
  const GekkoSuggestionStats rx = SuggestGekkoStats();
  INFO_LOG_FMT(BRAWLBACK,
               "gprb suggest: {}, sent {} for {} input changes ({} crossings, {} follow-ups; {} "
               "reports, {} held back, {} too late, {} undecoded; {} mapped samples, {:.0f} us "
               "each, at most {}, {:.0f} Hz, a change waited {:.2f} ms to be sampled, gaps at "
               "most {:.1f} ms); received {} ({} stale), {} predictions changed; predictions "
               "checked {}, wrong {} ({} right only by a suggestion, {} wrong only by one); first "
               "predictions (shown) wrong {}; judged worse {}, players ignored {}",
               Suggest::Enabled() ? "on" : "off", tx.sent, tx.local_changes, tx.crossings,
               tx.follow_ups, tx.reports, tx.held_back, tx.too_late, tx.undecoded, tx.samples,
               static_cast<double>(tx.sample_us) / std::max<u64>(tx.samples, 1), tx.sample_us_max,
               tx.sample_gaps * 1e6 / std::max<u64>(tx.sample_gap_us, 1),
               tx.sample_gap_us_sq / 2e3 / std::max<u64>(tx.sample_gap_us, 1),
               tx.sample_gap_us_max / 1e3, rx.received, rx.stale, rx.changed, rx.checked,
               rx.wrong, rx.helped, rx.hurt, rx.shown_wrong, rx.worse, rx.ignored);
}

picojson::value SuggestStatsJson()
{
  const Suggest::SenderStats tx = Suggest::Stats();
  const GekkoSuggestionStats rx = SuggestGekkoStats();
  picojson::object o;
  o["enabled"] = picojson::value(Suggest::Enabled());
  for (const auto& [k, v] :
       {std::pair<const char*, u64>{"local_changes", tx.local_changes}, {"reports", tx.reports},
        {"sent", tx.sent}, {"held_back", tx.held_back}, {"too_late", tx.too_late},
        {"crossings", tx.crossings}, {"follow_ups", tx.follow_ups}, {"worse", rx.worse},
        {"ignored", rx.ignored},
        {"undecoded", tx.undecoded}, {"samples", tx.samples}, {"sample_us", tx.sample_us},
        {"sample_us_max", tx.sample_us_max}, {"sample_gaps", tx.sample_gaps},
        {"sample_gap_us", tx.sample_gap_us}, {"sample_gap_us_sq", tx.sample_gap_us_sq},
        {"sample_gap_us_max", tx.sample_gap_us_max}, {"received", rx.received}, {"stale", rx.stale},
        {"changed", rx.changed}, {"checked", rx.checked}, {"wrong", rx.wrong},
        {"helped", rx.helped}, {"hurt", rx.hurt}, {"shown_wrong", rx.shown_wrong}})
  {
    o[k] = picojson::value(static_cast<double>(v));
  }
  return picojson::value(o);
}

// At the end of a network session, one line on whether a PC held the match back, for the logs
// players send in. A frame late without a rollback before it is this PC's own speed (CPU or GPU);
// frames at the peer's speed are the peer's (UpdatePeerFollow).
void LogPerfVerdict(const State::NetStats& t)
{
  if (t.frames < NET_STATS_WINDOW)
    return;
  const double n = static_cast<double>(t.frames);
  const double fps = t.wall_ms > 0 ? t.frames * 1000.0 / t.wall_ms : 0.0;
  const double own_late = static_cast<double>(t.late - t.late_after_rollback) / n;
  if (own_late > 0.5)
  {
    WARN_LOG_FMT(BRAWLBACK,
                 "gprb perf: this PC could not keep full speed: {:.0f}% of frames ran late "
                 "without a rollback before them, {:.1f} frames a second; the match ran at this "
                 "PC's speed",
                 100 * own_late, fps);
  }
  else if (t.followed * 4 > t.frames)
  {
    WARN_LOG_FMT(
        BRAWLBACK,
        "gprb perf: the peer could not keep full speed: this PC ran at its speed on {:.0f}% "
        "of frames, the peer at {:.1f} frames a second",
        100 * t.followed / n, t.peer_fps_sum / static_cast<double>(t.followed));
  }
  else
  {
    INFO_LOG_FMT(BRAWLBACK,
                 "gprb perf: {:.1f} frames a second, {:.0f}% of frames late ({:.0f}% after a "
                 "rollback), at the peer's speed on {:.0f}%",
                 fps, 100 * t.late / n, 100 * t.late_after_rollback / n, 100 * t.followed / n);
  }
}

// ---- Frame cost profile (Rollback::FrameProfile) ----

double NsToMs(u64 ns)
{
  return static_cast<double>(ns) / 1e6;
}

u64 SinceNs(Clock::time_point t0, Clock::time_point t1)
{
  return static_cast<u64>(std::chrono::duration_cast<std::chrono::nanoseconds>(t1 - t0).count());
}

void CostFold(State::PassCost& t, const State::PassCost& w)
{
  t.passes += w.passes;
  t.guest_ns += w.guest_ns;
  t.save_ns += w.save_ns;
  t.loop_top_ns += w.loop_top_ns;
  t.event_passes += w.event_passes;
  Rollback::FrameProfile::Accumulate(&t.c, w.c);
}

void CostFold(State::FrameCost& t, const State::FrameCost& w)
{
  CostFold(t.resim, w.resim);
  CostFold(t.shown, w.shown);
  t.loads += w.loads;
  t.load_ns += w.load_ns;
}

u64 CostWaitNs(const Rollback::FrameProfile::Counters& c)
{
  u64 n = 0;
  for (const u64 v : c.gpu_wait_ns)
    n += v;
  return n;
}

// The events of one category over all passes, estimated from the passes that timed them
// (CostPassStart: one in EVENT_SAMPLE_EVERY).
u64 CostEventNs(const State::PassCost& p, size_t cat)
{
  if (!p.event_passes)
    return 0;
  return static_cast<u64>(static_cast<double>(p.c.event_ns[cat]) * static_cast<double>(p.passes) /
                          static_cast<double>(p.event_passes));
}

u64 CostEventNs(const State::PassCost& p)
{
  u64 n = 0;
  for (size_t i = 0; i < Rollback::FrameProfile::EVENT_CATS; ++i)
    n += CostEventNs(p, i);
  return n;
}

// The pass's time in the game's own code: the JIT outside CoreTiming events, waits for the GPU
// thread and the throttle's sleep.
u64 CostGameNs(const State::PassCost& p)
{
  const u64 other = CostEventNs(p) + CostWaitNs(p.c) + p.c.throttle_ns;
  return p.guest_ns > other ? p.guest_ns - other : 0;
}

std::string PassCostText(const State::PassCost& p)
{
  using namespace Rollback::FrameProfile;
  const double n = static_cast<double>(std::max<u64>(p.passes, 1));
  const auto avg = [n](u64 ns) { return NsToMs(ns) / n; };
  const auto ev = [&](EventCat c) { return avg(CostEventNs(p, static_cast<size_t>(c))); };
  std::string waits;
  for (size_t i = 0; i < WAIT_REASONS; ++i)
  {
    if (p.c.gpu_wait_ns[i])
    {
      waits += fmt::format("{}{} {:.2f}", waits.empty() ? "" : ", ", WAIT_REASON_NAMES[i],
                           avg(p.c.gpu_wait_ns[i]));
    }
  }
  std::string line = fmt::format(
      "{} avg {:.2f} ms: game code {:.2f}, waiting for the GPU thread {:.2f}{}, events {:.2f} "
      "(gpu {:.2f}, vi {:.2f}, audio {:.2f}, ios {:.2f}, devices {:.2f})",
      p.passes, avg(p.guest_ns + p.save_ns + p.loop_top_ns), avg(CostGameNs(p)),
      avg(CostWaitNs(p.c)), waits.empty() ? "" : " (" + waits + ")", avg(CostEventNs(p)),
      ev(EventCat::Gpu), ev(EventCat::Vi), ev(EventCat::Audio), ev(EventCat::Ios),
      ev(EventCat::Devices));
  if (p.c.throttle_ns)
    line += fmt::format(", throttle sleep {:.2f}", avg(p.c.throttle_ns));
  line += fmt::format(", save {:.2f}, loop top {:.2f}; GPU thread busy {:.2f} (presenting {:.2f})",
                      avg(p.save_ns), avg(p.loop_top_ns), avg(p.c.gpu_busy_ns),
                      avg(p.c.gpu_present_ns));
  return line;
}

std::string FrameCostLine(const State::FrameCost& w)
{
  return fmt::format("re-run frames {}; loads {} avg {:.2f} ms; presented frames {}",
                     PassCostText(w.resim), w.loads,
                     w.loads ? NsToMs(w.load_ns) / static_cast<double>(w.loads) : 0.0,
                     PassCostText(w.shown));
}

picojson::value PassCostJson(const State::PassCost& p)
{
  using namespace Rollback::FrameProfile;
  const auto num = [](u64 v) { return picojson::value(static_cast<double>(v)); };
  picojson::object o;
  o["passes"] = num(p.passes);
  o["guest_ns"] = num(p.guest_ns);
  o["game_ns"] = num(CostGameNs(p));
  o["save_ns"] = num(p.save_ns);
  o["loop_top_ns"] = num(p.loop_top_ns);
  o["throttle_ns"] = num(p.c.throttle_ns);
  o["gpu_wait_ns"] = num(CostWaitNs(p.c));
  o["gpu_waits"] = num(p.c.gpu_waits);
  picojson::object waits;
  for (size_t i = 0; i < WAIT_REASONS; ++i)
    waits[std::string(WAIT_REASON_NAMES[i])] = num(p.c.gpu_wait_ns[i]);
  o["gpu_wait_ns_by_reason"] = picojson::value(waits);
  constexpr std::array<const char*, EVENT_CATS> EVENT_NAMES = {"gpu", "vi", "audio", "ios",
                                                               "devices"};
  // Estimated over all passes from those that timed their events.
  picojson::object events;
  for (size_t i = 0; i < EVENT_CATS; ++i)
    events[EVENT_NAMES[i]] = num(CostEventNs(p, i));
  o["event_ns"] = picojson::value(events);
  o["events"] = num(p.c.events);
  o["event_passes"] = num(p.event_passes);
  o["gpu_busy_ns"] = num(p.c.gpu_busy_ns);
  o["gpu_present_ns"] = num(p.c.gpu_present_ns);
  return picojson::value(o);
}

picojson::value FrameCostJson()
{
  State::FrameCost t = s.cost_total;
  CostFold(t, s.cost_window);
  picojson::object o;
  o["resim"] = PassCostJson(t.resim);
  o["shown"] = PassCostJson(t.shown);
  o["loads"] = picojson::value(static_cast<double>(t.loads));
  o["load_ns"] = picojson::value(static_cast<double>(t.load_ns));
  return picojson::value(o);
}

// RunFrame's entry: the pass that ran since the last loop top ends.
void CostPassEnd()
{
  const auto now = Clock::now();
  s.cost_loop_top_t0 = now;
  s.cost_loop_top_excl_ns = 0;
  if (!s.cost_pass_open)
    return;
  s.cost_pass_open = false;
  Rollback::FrameProfile::SetTimeEvents(false);
  auto& b = s.cost_pass_resim ? s.cost_window.resim : s.cost_window.shown;
  ++b.passes;
  if (s.cost_pass_events)
    ++b.event_passes;
  b.guest_ns += SinceNs(s.cost_pass_t0, now);
  Rollback::FrameProfile::Accumulate(
      &b.c, Rollback::FrameProfile::Delta(Rollback::FrameProfile::Snapshot(), s.cost_pass_c0));
}

// The snapshot after the pass that just ended.
void CostAddSave(u64 ns)
{
  (s.cost_pass_resim ? s.cost_window.resim : s.cost_window.shown).save_ns += ns;
  s.cost_loop_top_excl_ns += ns;
}

void CostAddLoad(u64 ns)
{
  ++s.cost_window.loads;
  s.cost_window.load_ns += ns;
  s.cost_loop_top_excl_ns += ns;
}

// RunFrame hands the CPU to the game: a pass starts. Every NET_STATS_WINDOW presented passes,
// a log line (not for replays: their seeks are not rollbacks).
void CostPassStart(bool resim)
{
  if (!resim && s.mode != Mode::Playback && s.cost_window.shown.passes >= NET_STATS_WINDOW)
  {
    INFO_LOG_FMT(BRAWLBACK, "gprb frame cost: frames {}-{}: {}", s.cost_window_first,
                 s.current_frame - 1, FrameCostLine(s.cost_window));
    CostFold(s.cost_total, s.cost_window);
    s.cost_window = {};
    s.cost_window_first = -1;
  }
  if (s.cost_window_first < 0)
    s.cost_window_first = s.current_frame;
  const auto now = Clock::now();
  auto& b = resim ? s.cost_window.resim : s.cost_window.shown;
  if (s.cost_loop_top_t0 != Clock::time_point{})
  {
    const u64 loop_top = SinceNs(s.cost_loop_top_t0, now);
    b.loop_top_ns += loop_top > s.cost_loop_top_excl_ns ? loop_top - s.cost_loop_top_excl_ns : 0;
  }
  // One pass in EVENT_SAMPLE_EVERY times its CoreTiming events (a prime, so that it does not
  // follow a pattern of re-run and presented passes).
  constexpr u64 EVENT_SAMPLE_EVERY = 7;
  s.cost_pass_events =
      Rollback::FrameProfile::Enabled() && ++s.cost_pass_serial % EVENT_SAMPLE_EVERY == 0;
  Rollback::FrameProfile::SetTimeEvents(s.cost_pass_events);
  s.cost_pass_open = true;
  s.cost_pass_resim = resim;
  s.cost_pass_t0 = now;
  s.cost_pass_c0 = Rollback::FrameProfile::Snapshot();
}

// The session ends: its totals.
void CostSessionEnd()
{
  Rollback::FrameProfile::SetEnabled(false);
  s.cost_pass_open = false;
  CostFold(s.cost_total, s.cost_window);
  s.cost_window = {};
  if (s.mode != Mode::Playback && (s.cost_total.shown.passes || s.cost_total.resim.passes))
    INFO_LOG_FMT(BRAWLBACK, "gprb frame cost: session: {}", FrameCostLine(s.cost_total));
}

// Rolls back: RollbackManager::LoadFrame, timed for the profile.
void LoadForRollback(Core::System& system, int frames_back)
{
  const auto t0 = Clock::now();
  BrawlOnline::GetEngine().LoadFrame(frames_back);
  CostAddLoad(SinceNs(t0, Clock::now()));
}

// Network sessions: every NET_STATS_WINDOW displayed frames, one log line of what the netcode did,
// with the link's numbers from GekkoNet.
void NetStatsOnDisplayedFrame(Core::System& system)
{
  if (s.mode != Mode::Network)
    return;
  auto& w = s.net_window;
  if (s.net_window_first < 0)
  {
    s.net_window_first = s.current_frame;
    if (s.net_window_t0 == Clock::time_point{})
      s.net_window_t0 = Clock::now();
  }
  ++w.frames;
  if (s.ops.adv_count > 1)
  {
    ++w.rollbacks;
    w.resim += static_cast<u64>(s.ops.adv_count - 1);
    w.max_depth = std::max<u64>(w.max_depth, static_cast<u64>(std::max(s.last_load_back, 0)));
  }
  if (s.burst_open)
  {
    s.burst_open = false;
    const double ms = std::chrono::duration<double, std::milli>(Clock::now() - s.burst_t0).count();
    ++w.bursts;
    w.burst_ms += ms;
    w.burst_ms_max = std::max(w.burst_ms_max, ms);
    if (s.ops.adv_count > 1)
    {
      s.burst_ms_per_frame +=
          (ms / (s.ops.adv_count - 1) - s.burst_ms_per_frame) * BURST_AVERAGE_WEIGHT;
    }
  }
  // The paced sleep before this frame ended early for a rollback (PacedSleepLead).
  if (const double lead = std::exchange(s.paced_lead_ms, 0.0); lead > 0)
  {
    if (s.ops.adv_count > 1)
    {
      ++w.prepaid;
      w.prepaid_lead_ms += lead;
    }
    else
    {
      ++w.lead_unused;
    }
  }
  {
    // The throttle points since the previous displayed frame started: that frame's own.
    // A catch-up frame's throttle point is a frame early on purpose.
    const bool advanced = std::exchange(s.prev_frame_advanced, s.advanced_this_frame);
    s.advanced_this_frame = false;
    const double ms = std::chrono::duration<double, std::milli>(
                          BrawlOnline::GetEngine().TakeMaxBehindSchedule())
                          .count() -
                      (advanced ? FRAME_US / 1000 : 0.0);
    if (ms > LATE_MS)
    {
      s_health_late.fetch_add(1, std::memory_order_relaxed);
      ++w.late;
      if (s.prev_frame_rolled_back)
        ++w.late_after_rollback;
      else
        ++s.own_late;
      w.late_ms_max = std::max(w.late_ms_max, ms);
    }
    s.prev_frame_rolled_back = s.ops.adv_count > 1;
  }
  {
    const double depth = s.ops.adv_count > 1 ? std::max(s.last_load_back, 0) : 0;
    s_rollback_ema += ROLLBACK_EMA_ALPHA * (depth - s_rollback_ema);
    s_health_rollback.store(s_rollback_ema, std::memory_order_relaxed);
    if (w.frames % 60 == 0)
    {
      if (GekkoNetworkStats st{}; WorstLink(&st) && st.avg_ping > 0)
        s_health_ping.store(st.avg_ping, std::memory_order_relaxed);
    }
  }
  w.ahead_sum += s.frames_ahead;
  w.ahead_min = std::min<double>(w.ahead_min, s.frames_ahead);
  w.ahead_max = std::max<double>(w.ahead_max, s.frames_ahead);
  w.speed_min = std::min(w.speed_min, s.speed_factor);
  w.speed_max = std::max(w.speed_max, s.speed_factor);
  if (s.following)
  {
    ++w.followed;
    w.peer_fps_sum += s.peer_fps;
  }
  if (w.frames < NET_STATS_WINDOW)
    return;
  w.cadence = Rollback::PresentStats::TakeCadence();
  w.pad_reads = TakeHostPadReadStats();
  CloseNetWindowClock();

  std::string link;
  if (GekkoNetworkStats st{}; WorstLink(&st))
  {
    link = fmt::format("; ping {} ms (avg {:.1f}, jitter {:.1f}), {:.1f}/{:.1f} kB/s out/in",
                       st.last_ping, st.avg_ping, st.jitter, st.kb_sent, st.kb_received);
    s.ping_sum += st.avg_ping;
    s.jitter_sum += st.jitter;
    ++s.ping_windows;
  }
  INFO_LOG_FMT(BRAWLBACK, "gprb net: frames {}-{}: {}{}", s.net_window_first, s.current_frame,
               NetStatsLine(w), link);
  LogEarlyInputWindow();
  NetStatsFold(s.net_total, w);
  w = {};
  s.net_window_first = -1;
}

u32 StartFrame();

// Input trace (Rollback::InputTrace): a local input went to GekkoNet for its frame `frame`, made
// of the controller read that stands for `instant` (`decoded`: the host decode of it).
void TraceLocalInput(int frame, const u8* in, Clock::time_point instant, const char* how,
                     bool decoded)
{
  if (s.mode != Mode::Network || !Rollback::InputTrace::Enabled())
    return;
  Clock::time_point data_at = instant;
  const char* kind = "?";
  HostPadReadNote(s.local_pad, instant, &data_at, &kind);
  using Rollback::InputTrace::Us;
  // "@catchup": the frame after a time sync catch-up frame (UpdateTimeSync's AdvanceThrottle put
  // the schedule a frame earlier, so its read stands for the instant of the frame before).
  Rollback::InputTrace::Write(fmt::format(
      "L {} {} {} {} {}{} {} {:02x}{:02x}{:02x}{:02x} {:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
      static_cast<s64>(StartFrame()) + frame, instant == Clock::time_point{} ? 0 : Us(instant),
      instant == Clock::time_point{} ? 0 : Us(data_at), kind, how,
      s.prev_frame_advanced ? "@catchup" : "", decoded ? "decode" : "pass",
      in[0], in[1], in[2], in[3], in[0x30], in[0x31], in[0x32], in[0x33], in[0x34], in[0x35]));
}

// Network: the loop top's local input (CaptureLocalInputs) for GekkoNet, unless the pass that
// carries it was handed over early (OnPadPass): then it is compared with that one.
void AddLocalInputAtLoopTop(int h, u8* in, const char* how = "looptop")
{
  const int before = gekko_local_input_frame(s.gekko, h);
  const int target = gekko_current_frame(s.gekko) + GekkoDelayFor(s.input_delay);
  if (s.early_input && before >= target)
  {
    State::EiFrame& f = s.ei_frames[static_cast<size_t>(target) % s.ei_frames.size()];
    if (f.frame == target && f.early && !f.checked)
    {
      f.checked = true;
      if (std::memcmp(f.in.data(), in, INPUT_SIZE) != 0)
      {
        ++s.ei.mismatch;
        ++s.ei_window.mismatch;
      }
    }
    return;
  }
  gekko_add_local_input(s.gekko, h, in);
  const int after = gekko_local_input_frame(s.gekko, h);
  if (after > before)
  {
    SuggestNoteLocalInput(after, s.local_sampled_at, in);
    TraceLocalInput(after, in, s.local_sampled_at, how, s.local_decoded);
    State::EiFrame& f = s.ei_frames[static_cast<size_t>(after) % s.ei_frames.size()];
    f.frame = after;
    f.read = s.local_sampled_at;
    f.sent = Clock::now();
    f.early = false;
    f.checked = true;
    std::memcpy(f.in.data(), in, INPUT_SIZE);
    if (s.early_input)
    {
      ++s.ei.fallback;
      ++s.ei_window.fallback;
    }
  }
}

// GekkoNet advanced `frame` (forward) at this loop top: how long ago the local input it used was
// read and sent (PPR_GPRB_INPUT_LAT_LOG: a line a frame).
void NoteLocalInputUsed(int frame)
{
  if (frame < 0)
    return;
  const State::EiFrame& f = s.ei_frames[static_cast<size_t>(frame) % s.ei_frames.size()];
  if (f.frame != frame || f.read == Clock::time_point{})
    return;
  const auto now = Clock::now();
  const double lat = std::chrono::duration<double, std::milli>(now - f.read).count();
  const double lead = std::chrono::duration<double, std::milli>(now - f.sent).count();
  ++s.ei.used;
  s.ei.lat_sum += lat;
  s.ei.lead_sum += lead;
  s.ei_lat.push_back(lat);
  s.ei_lead.push_back(lead);
  static std::FILE* const log = [] {
    const char* env = std::getenv("PPR_GPRB_INPUT_LAT_LOG");
    if (!env || !*env)
      return static_cast<std::FILE*>(nullptr);
    std::string path = env;
    if (const size_t at = path.find("%p"); at != std::string::npos)
      path.replace(at, 2, std::to_string(Clock::now().time_since_epoch().count()));
    return std::fopen(path.c_str(), "w");
  }();
  if (log)
  {
    // frame, read->use ms, send->use ms, early, the input's first 4 bytes
    std::fprintf(log, "U %d %.3f %.3f %d %02x%02x%02x%02x\n", frame, lat, lead, f.early ? 1 : 0,
                 f.in[0], f.in[1], f.in[2], f.in[3]);
    std::fflush(log);
  }
}

double Median(std::vector<double> v)
{
  if (v.empty())
    return -1;
  std::nth_element(v.begin(), v.begin() + v.size() / 2, v.end());
  return v[v.size() / 2];
}

void LogEarlyInputWindow()
{
  if (s.mode != Mode::Network)
    return;
  INFO_LOG_FMT(BRAWLBACK,
               "gprb input: early {} ({}), fallback {}, mismatch {}, dup {}, skipped {}; read->use "
               "median {:.2f} ms, send->use median {:.2f} ms ({} frames)",
               s.early_input ? "on" : "off", s.ei_window.early, s.ei_window.fallback,
               s.ei_window.mismatch, s.ei_window.dup, s.ei_window.skipped, Median(s.ei_lat),
               Median(s.ei_lead), s.ei_lat.size());
  if (s.wii_decode)
  {
    const WiiDecodeStats w = TakeWiiDecodeStats();
    INFO_LOG_FMT(BRAWLBACK,
                 "gprb input: Wii controller decoded on the host: {} reads, {} from the pass "
                 "instead; behind schedule {} from its past, {} as it was then; {} passes checked, "
                 "{} differed{}",
                 w.used, w.declined, w.late_past, w.late_now, w.checked, w.mismatched,
                 w.off ? " (off)" : "");
  }
  s.ei_window = {};
  s.ei_lat.clear();
  s.ei_lead.clear();
}

bool HandleGekkoFrame(Core::System& system)
{
  s.ops.Clear();
  if (!s.gekko)
    return false;
  int count = 0;
  GekkoGameEvent** events;
  {
    // An earlier loop top's batch still held (no pass came): it goes first.
    EiReleaseBatch();
    // This frame's messages to each peer in one datagram (GekkoBatch).
    GekkoBatch batch;
    if (s.mode == Mode::Network)
    {
      gekko_network_poll(s.gekko);
      NoteGekkoPoll();
    }
    ApplyLiveDelay();
    if (s.local_deferred &&
        (gekko_current_frame(s.gekko) + GekkoDelayFor(s.input_delay) != s.local_deferred_target ||
         gekko_local_input_frame(s.gekko, s.local_handles[0]) != s.local_deferred_target - 1))
    {
      s.local_deferred = false;  // the delay changed: the loop top's read goes now
    }
    for (int h : s.local_handles)
    {
      u8* in = s.local_inputs.data() + s.handle_port[h] * INPUT_SIZE;
      if (s.mode == Mode::Network)
      {
        if (!s.local_deferred)
          AddLocalInputAtLoopTop(h, in);
      }
      else
      {
        gekko_add_local_input(s.gekko, h, in);
      }
    }
    const int frame_before = s.mode == Mode::Network ? gekko_current_frame(s.gekko) : -1;
    events = gekko_update_session(s.gekko, &count);
    NoteGekkoPoll();
    if (s.local_deferred && gekko_current_frame(s.gekko) == frame_before)
    {
      // No frame to run (a wait for the peer follows): the loop top's read goes now, as without.
      s.local_deferred = false;
      AddLocalInputAtLoopTop(s.local_handles[0], s.local_deferred_in.data(), "deferred-now");
    }
    if (s.mode == Mode::Network && gekko_current_frame(s.gekko) > frame_before)
    {
      NoteLocalInputUsed(frame_before);
      if (s.early_input || s.local_deferred)
      {
        // Held until the early input goes with it (OnPadPass), at the latest the next loop top.
        std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
        ++s.gekko_batch;
        s.ei_batch_held = true;
      }
    }
  }
  return ProcessGekkoUpdate(system, events, count);
}

// The mtRand calls of `frame` and the 3 frames before it, from each frame's newest pass (State::
// rng_frames), to the log: once per match, at its first desync. Both machines log them, so a
// player's log shows which code drew how many numbers where the game states parted; a replay of
// the game played back with PPR_GPRB_RNG_LOG shows what a fresh machine draws there.
void LogRngCalls(s64 frame, std::string_view why)
{
  if (s.rng_logged)
    return;
  s.rng_logged = true;
  WARN_LOG_FMT(BRAWLBACK, "gprb rng calls before the {} at frame {} (each frame's newest pass):", why,
               frame);
  for (s64 f = std::max<s64>(frame - 3, 0); f <= frame; ++f)
  {
    const State::RngFrame& rf = s.rng_frames[static_cast<size_t>(f) % s.rng_frames.size()];
    if (rf.frame != f)
    {
      WARN_LOG_FMT(BRAWLBACK, "gprb rng frame {}: not kept", f);
      continue;
    }
    WARN_LOG_FMT(BRAWLBACK, "gprb rng frame {}: {} calls ({} pass {})", f, rf.count,
                 rf.first_run ? "first" : "again", rf.pass);
    const u32 n = std::min<u32>(rf.count, static_cast<u32>(rf.calls.size()));
    for (u32 i = 0; i < n; ++i)
    {
      const State::RngCall& c = rf.calls[i];
      WARN_LOG_FMT(BRAWLBACK,
                   "gprb rng frame {} #{}: {} state {:08x} lr {:08x} < {:08x} < {:08x} < {:08x} < "
                   "{:08x} < {:08x}",
                   f, i, RngGenName(c.rng), c.state, c.callers[0], c.callers[1], c.callers[2],
                   c.callers[3], c.callers[4], c.callers[5]);
    }
    if (rf.count > n)
      WARN_LOG_FMT(BRAWLBACK, "gprb rng frame {}: {} more calls not kept", f, rf.count - n);
  }
}

// Keep the longest prefix of a correction that the game read just as it would read the
// corrected pads. If all of it agrees, the live state is already right. Otherwise load the
// last matching frame, but only if the engine still has its snapshot (NeedsSnapshot).
void ShortenRollback(GekkoGameEvent** events, int count, int& advances, int& load_frame,
                     int& load_before)
{
  if (s.phase != Phase::Running || s.sample_every || s.newest_snapshot_skipped ||
      load_before != 0 || load_frame < 0 || advances < 2 || advances > MAX_ROLLBACK_FRAMES + 1 ||
      count != 1 + 2 * advances || events[0]->type != GekkoLoadEvent ||
      s.ops.adv_frame[advances - 1] != s.current_frame + 1)
    return;

  // A single load, one advance and save per old frame, then one new frame. When a peer
  // stalls there may be no new frame. Leave that case to the normal event loop.
  for (int i = 0; i < advances; ++i)
  {
    const auto& advance = *events[1 + 2 * i];
    const auto& save = *events[2 + 2 * i];
    if (advance.type != GekkoAdvanceEvent || save.type != GekkoSaveEvent ||
        !advance.data.adv.inputs || advance.data.adv.running_ahead ||
        advance.data.adv.rolling_back != (i + 1 < advances) ||
        s.ops.adv_frame[i] != static_cast<s64>(load_frame) + 1 + i ||
        save.data.save.frame != s.ops.adv_frame[i])
      return;
  }

  int skip = 0;
  for (int i = 0; i < advances - 1; ++i)
  {
    const int frame = s.ops.adv_frame[i];
    const auto& played = s.played[frame % s.played.size()];
    if (played.frame != frame || s.history[frame % s.history.size()].frame != frame)
      break;
    PadSlots actual = s.ops.slots[i];
    CountdownInputAfter(&actual, frame);
    if (!InputEquivalence::Same(played.reader, played.slots, actual))
      break;
    if (frame == s.current_frame || BrawlOnline::GetEngine().SlotsBackForTag(frame) >= 1)
      skip = i + 1;
  }
  if (skip == 0)
    return;

  // GekkoNet still needs the checksum for each save, and the replay needs the real inputs.
  for (int i = 0; i < skip; ++i)
  {
    const int frame = s.ops.adv_frame[i];
    if (s.ops.checksum_ptr[i])
      *s.ops.checksum_ptr[i] = s.history[frame % s.history.size()].checksum;
    CountdownInputAfter(&s.ops.slots[i], frame);
    Replay::OnPass(frame, s.ops.slots[i]);
  }
  load_frame = s.ops.adv_frame[skip - 1];
  if (load_frame == s.current_frame)
    load_before = -1;
  advances -= skip;
  s.frames_skipped += skip;
  for (int i = 0; i < advances; ++i)
  {
    s.ops.adv_frame[i] = s.ops.adv_frame[i + skip];
    s.ops.save_after[i] = s.ops.save_after[i + skip];
    s.ops.checksum_ptr[i] = s.ops.checksum_ptr[i + skip];
    s.ops.slots[i] = s.ops.slots[i + skip];
  }
}

// The session events and game events of one gekko_update_session: fills s.ops, performs the
// load and the initial save.
bool ProcessGekkoUpdate(Core::System& system, GekkoGameEvent** events, int count)
{
  s.ops.Clear();
  int scount = 0;
  GekkoSessionEvent** sev = gekko_session_events(s.gekko, &scount);
  for (int i = 0; i < scount; ++i)
  {
    switch (sev[i]->type)
    {
    case GekkoSessionStarted:
      s.gekko_started = true;
      break;
    case GekkoPlayerDisconnected:
      if (s.mode == Mode::Network && s.num_players >= 3)
      {
        // A 3-4 player match goes on without the player (GekkoNet's disconnect claims agree on
        // the frame its input ends; from then on it carries the gone marker) as long as two
        // players remain.
        const int h = sev[i]->data.disconnected.handle;
        const int port = h >= 0 && h < static_cast<int>(s.handle_port.size()) ? s.handle_port[h] : -1;
        if (port >= 0 && port != s.local_slot)
        {
          PeerView& p = s.peers[port];
          p.gekko_dropped = true;
          WARN_LOG_FMT(BRAWLBACK, "gprb: GekkoNet dropped P{} at session frame {}", port + 1,
                       s.current_frame);
          OnPeerLeft(port, "peer timed out");
          p.drop_requested = false;
          if (!s.peer_left)
            break;
        }
        else if (port == s.local_slot)
        {
          // GekkoNet dropped every peer (it could not stay in agreement): the session ends.
          if (!s.peer_left)
          {
            s.peer_left = true;
            s.peer_left_reason = "peer timed out";
          }
        }
        else
        {
          break;
        }
      }
      // GekkoNet's silence timeout (Online::PeerSilenceTimeoutMs). Reported once: remember it,
      // the next loop top ends the session even if this update ran inside HostWait.
      s.error = "peer disconnected";
      if (s.mode == Mode::Network && !s.peer_left)
      {
        s.peer_left = true;
        s.peer_left_reason = "peer timed out";
        WARN_LOG_FMT(BRAWLBACK, "gprb: GekkoNet dropped the silent peer");
      }
      return false;
    case GekkoDesyncDetected:
      ++s.desyncs;
      s.last_desync_frame = sev[i]->data.desynced.frame;
      WARN_LOG_FMT(BRAWLBACK, "gprb: desync at frame {} (local {:08x}, remote {:08x})",
                   sev[i]->data.desynced.frame, sev[i]->data.desynced.local_checksum,
                   sev[i]->data.desynced.remote_checksum);
      {
        picojson::object ev;
        ev["type"] = picojson::value("desync");
        ev["local"] = picojson::value(static_cast<double>(sev[i]->data.desynced.local_checksum));
        ev["remote"] = picojson::value(static_cast<double>(sev[i]->data.desynced.remote_checksum));
        Replay::AddEvent(sev[i]->data.desynced.frame, ev);
      }
      LogRngCalls(sev[i]->data.desynced.frame, "desync");
      if (s.mode == Mode::Network && !s.desync_end)
      {
        // A desync does not heal: the machines play different games from here on, and one
        // of them may reach game set while the other plays on and waits for inputs that never
        // come. End the game on both (the peer detects it too; the message makes sure).
        s.desync_frame = sev[i]->data.desynced.frame;
        s.desync_end = true;
        WARN_LOG_FMT(BRAWLBACK, "gprb: the game states differ from frame {}: the game ends",
                     sev[i]->data.desynced.frame);
        SendDesync(sev[i]->data.desynced.frame);
      }
      else if (s.mode == Mode::Network && !s.desync_parts_sent)
      {
        // The peer said so first: our parts still go, for its log.
        SendDesync(sev[i]->data.desynced.frame);
      }
      break;
    default:
      break;
    }
  }

  int num_adv = 0;
  bool pending_load = false;
  int load_frame = 0;
  int load_before = -1;
  bool initial_save = false;
  unsigned int* initial_checksum = nullptr;
  int initial_frame = -1;
  for (int i = 0; i < count; ++i)
  {
    auto& e = *events[i];
    switch (e.type)
    {
    case GekkoSaveEvent:
      if (e.data.save.state_len)
        *e.data.save.state_len = sizeof(u32);
      if (num_adv > 0)
      {
        s.ops.save_after[num_adv - 1] = true;
        s.ops.checksum_ptr[num_adv - 1] = e.data.save.checksum;
      }
      else
      {
        initial_save = true;
        initial_checksum = e.data.save.checksum;
        initial_frame = e.data.save.frame;
      }
      break;
    case GekkoLoadEvent:
      pending_load = true;
      load_frame = e.data.load.frame;
      break;
    case GekkoAdvanceEvent:
      if (num_adv >= MAX_ADVANCE)
        break;
      if (pending_load && load_before < 0)
        load_before = num_adv;
      pending_load = false;
      s.ops.adv_frame[num_adv] = e.data.adv.frame;
      {
        // Ports nobody plays read as "no controller" on both machines, whatever is plugged in.
        PadSlots slots{};
        for (u32 port = 0; port < 4; ++port)
          slots[port * INPUT_SIZE + 0x38] = 0xFF;  // gfPadError NO_CONTROLLER
        if (e.data.adv.inputs)
        {
          for (int h = 0; h < s.num_players; ++h)
          {
            const int port = s.handle_port[h];
            if (port >= 0)
            {
              std::memcpy(slots.data() + port * INPUT_SIZE, e.data.adv.inputs + h * INPUT_SIZE,
                          INPUT_SIZE);
              // The remote player's bytes come straight from the network: every player's input
              // is sanitised the same way on both machines before it reaches the pad slots.
              PeerData::SanitizePad(slots.data() + port * INPUT_SIZE);
              KeepPortType(slots.data() + port * INPUT_SIZE, port);
              HoldsAfterCountdown(slots.data() + port * INPUT_SIZE, port, e.data.adv.frame);
            }
          }
        }
        s.ops.slots[num_adv] = slots;
      }
      ++num_adv;
      break;
    default:
      break;
    }
  }

  if (s.check_inputs && load_before >= 0)
    ShortenRollback(events, count, num_adv, load_frame, load_before);
  if (s.mode == Mode::SyncTest && s.st_opts.no_rollback && num_adv > 1)
  {
    // Ground truth: only the newest frame runs, from the state the previous update left.
    s.ops.adv_frame[0] = s.ops.adv_frame[num_adv - 1];
    s.ops.save_after[0] = s.ops.save_after[num_adv - 1];
    s.ops.slots[0] = s.ops.slots[num_adv - 1];
    num_adv = 1;
  }
  if (s.mode == Mode::SyncTest && s.st_opts.no_rollback)
    load_before = -1;
  s.last_load_back = 0;
  s.last_initial_save = initial_save;
  if (load_before >= 0 && num_adv > 0)
  {
    // The load names the frame whose end state to restore; our newest slot holds the end of the
    // last frame run (s.current_frame, the previous update's last advance). Not the frame before
    // this update's last advance: while GekkoNet cannot advance (a player's input is missing), a
    // rollback brings only the resimulated frames, up to the last frame run, and no new frame
    // (3-4 players: one peer's input corrects a prediction while another's is still missing).
    // Counted from the last advance, that load went one frame short and the game ran a frame
    // ahead of the session from then on (2026-10-10, a 3-player room: "desync at frame 1572",
    // the peer's checksum of frame 1573 was ours of 1572).
    const int frames_back = static_cast<int>(s.current_frame - load_frame);
    auto& rbm = BrawlOnline::GetEngine();
    if (frames_back >= 1 && s.newest_snapshot_skipped)
    {
      // The newest frame's snapshot was skipped (NeedsSnapshot) and a rollback came anyway: the
      // machine still holds that frame's end (no guest code ran since the loop top), so take it
      // now; a load restores only what the slots after its target hold. Not expected to happen.
      rbm.SaveFrame(s.current_frame);
      s.snapshots_skipped_in_row = 0;
      s.newest_snapshot_skipped = false;
      --s.snapshots_skipped;
      ++s.snapshots_taken_late;
      WARN_LOG_FMT(BRAWLBACK, "gprb: rollback to frame {} after frame {}'s snapshot was skipped",
                   load_frame, s.current_frame);
    }
    // The slot that holds the end of load_frame: frames_back slots back while every frame is
    // saved, fewer once frames no rollback could load were skipped (NeedsSnapshot).
    const int slots_back = rbm.SlotsBackForTag(load_frame);
    if (frames_back >= 1 && frames_back <= MAX_ROLLBACK_FRAMES && slots_back >= 1)
    {
      BeginBurst(system);
      LoadForRollback(system, slots_back);
      ++s.rollbacks;
      s.max_rollback = std::max<u64>(s.max_rollback, static_cast<u64>(frames_back));
      s.iteration = 0;
      s.last_load_back = frames_back;
    }
    else if (frames_back != 0)
    {
      ++s.loads_without_slot;
      WARN_LOG_FMT(BRAWLBACK, "gprb: cannot roll back {} frames to frame {} (ring {}, slot {})",
                   frames_back, load_frame, rbm.RingCount(), slots_back);
    }
  }
  if (initial_save && s.defer_initial_save)
  {
    // The countdown's handshake (PumpGekkoInCountdown): frame 0 is saved at the start barrier.
    s.initial_save_deferred = true;
    s.deferred_initial_checksum = initial_checksum;
    s.deferred_initial_frame = initial_frame;
  }
  else if (initial_save)
  {
    InitialSave(system, initial_checksum, initial_frame);
  }
  s.ops.adv_count = num_adv;
  if (num_adv == 0)
    ++s.stall_polls;
  if (num_adv > 1)
    s.frames_resimulated += static_cast<u64>(num_adv - 1);
  if (num_adv > 0)
    s.current_frame = s.ops.adv_frame[num_adv - 1];
  if (s.mode == Mode::Network)
    s.frames_ahead = gekko_frames_ahead(s.gekko);
  if (num_adv > 0 && s.mode == Mode::Network && s.gekko)
  {
    const int confirmed = gekko_confirmed_frame(s.gekko);
    s.trace_confirmed = confirmed >= 0 ? static_cast<s64>(StartFrame()) + confirmed : -1;
    if (Rollback::InputTrace::Enabled())
    {
      Rollback::InputTrace::Write(fmt::format(
          "U {} {} {} {} {}", Rollback::InputTrace::Us(Clock::now()),
          static_cast<s64>(StartFrame()) + s.ops.adv_frame[0], num_adv, s.last_load_back,
          s.trace_confirmed));
    }
  }
  return true;
}

// Online time sync, as Slippi's (CEXISlippi::shouldAdvanceOnlineFrame). The gap to the peers is
// GekkoNet's frames ahead, which is Slippi's CalcTimeOffsetUs in frames (positive: ahead). Every
// TIME_SYNC_INTERVAL frames:
// - the speed: a peer more than 8 ms ahead runs up to 0.5% slower, a peer behind up to 1% faster,
//   all of it from 3 frames on (the fast PC is slowed down less, so its performance comes first);
// - after HARD_SYNC_UNTIL, a peer more than a frame and 10 ms behind runs up to 3 catch-up frames,
//   one every ADVANCE_EVERY frames. Slippi's game loops twice in such a frame; here the frame
//   skips its wait (CoreTimingManager::AdvanceThrottle), which comes to the same.
// After HARD_SYNC_UNTIL the peer that is ahead never waits: Slippi took that out (2023) because a
// halted frame can drop an input, and a speed nudge on the fast PC does little once it is behind
// its own schedule (until 0.1.47 it was up to 2% slower and nothing caught up: a peer that fell
// behind stayed behind, and the other rolled back deeper for the rest of the game).
constexpr u32 TIME_SYNC_INTERVAL = 30;
constexpr double SYNC_T1_US = 10000;  // Slippi's t1
constexpr double MAX_SLOW_DOWN = 0.005, MAX_SPEED_UP = 0.01;
constexpr double SPEED_WINDOW_FRAMES = 3;
constexpr int MAX_ADVANCE_FRAMES = 3;
constexpr u32 ADVANCE_EVERY = 5;
constexpr s64 HARD_SYNC_UNTIL = 120;

// Following a peer that cannot keep full speed. Slippi's sync leaves the gap to the peer behind,
// which closes it with its spare time; a PC without any never does, and this peer runs on ahead,
// rolling back deeper on every frame. Prod (2026-10-12, a 9800X3D against an i3-7100U laptop that
// missed its schedule on every frame, even without rollbacks, at 110 ms): the fast PC 4-6 frames
// ahead for whole 10 s windows, at its 0.995 speed floor, rolling back 6 frames deep at 14-16 ms a
// frame, so it ran at 54 frames a second with 190 screen hitches per window, while the laptop ran
// at its own 55-58 with almost no rollbacks. The match can only run at the slow PC's speed either
// way; following it, the fast PC runs at it evenly instead of in bursts of rollbacks.
//
// Every TIME_SYNC_INTERVAL frames after HARD_SYNC_UNTIL, the peer's frame rate is the frames this
// peer ran minus the change of the gap, over the wall time. When the gap is more than FOLLOW_ENGAGE
// frames over its target and not closing, and this PC kept its own schedule on most of the
// interval's frames (a PC that cannot keep full speed never slows itself down further), this
// peer's speed follows the peer's frame rate, slower by FOLLOW_CLOSE_RATE per frame over the
// target (faster below it), at most FOLLOW_MAX_STEP per interval. Following ends when the peer runs
// at full speed again with the gap at its target, FOLLOW_RELEASE time syncs in a row; a gap below
// it alone does not end it (a harness peer at 56-58 frames a second otherwise had it end and start
// again every few seconds, the gap swinging between 0 and 3-5 frames), nor one estimate of the
// peer's frame rate (GekkoNet averages the gap over 26 frames, so the estimate trails a change of
// this peer's speed, by up to 2-3 frames a second).
//
// Only a peer that says it misses its own schedule is followed (its state's "behind": more than
// half of its last time sync's frames late without a rollback before them, the test this PC makes
// of itself here), and following ends once no peer says so for FOLLOW_RELEASE time syncs. The gap
// alone cannot tell a slow peer from a slow link, nor from this PC's own following: a followed peer
// can run no faster than GekkoNet's prediction window ahead of this PC, so its frame rate read here
// comes to this PC's own, and a peer at full speed never shows. Bug report #101 (2026-10-22,
// SOUP#886 on a 5G home connection, round trip 160-370 ms, jitter 70-190 ms): in all 4 Unranked
// games of its logs both PCs followed each other while each kept its own schedule (0-12% of frames
// late), down to 32-37 frames a second for 2.5 minutes of one game, at the 0.5 floor; each opponent
// ran at 59.8-59.9 against everyone else. Builds before 2026-10-22 send no "behind": such a peer is
// followed on the gap alone, as before.
//
// The target gap: the peer behind rolls back about (one-way latency - this peer's input delay -
// gap) frames, so a gap of that much, and the link's jitter on top, spares the slow PC its
// rollbacks (19 ms each on the laptop; without the jitter a harness peer still rolled back on 2.6%
// of its frames, at 20-27 ms each); more only deepens this peer's, which has time to spare.
constexpr double FOLLOW_ENGAGE = 1.0;
constexpr double FOLLOW_CLOSING = 0.25;  // the gap closes this much per interval: left to the peer
constexpr double FOLLOW_CLOSE_RATE = 0.02;
constexpr double FOLLOW_MAX_STEP = 0.05;
// A harness peer at 43 frames a second (72%) kept a floor of 0.8 at GekkoNet's prediction window.
constexpr double FOLLOW_MIN = 0.5;
constexpr double FOLLOW_TARGET_MIN = 0.5, FOLLOW_TARGET_MAX = 2.5;
constexpr int FOLLOW_RELEASE = 4;

double FollowTargetGap()
{
  GekkoNetworkStats st{};
  if (!WorstLink(&st) || st.avg_ping <= 0)
    return 1.0;
  // GekkoNet's ping is the round trip in game, a frame of polling included (GameRoundTrip). Since
  // bug report #195 this side reads the peer's answer during the throttle's sleep (PacedSleepLead),
  // so its ping is about half a frame lower: that half frame is added back, as the gap was tuned
  // with it (this PC is the one that sleeps; the peer it follows cannot keep full speed).
  const double ping = st.avg_ping + (RerunInSleep() ? GAME_POLL_RTT_MS / 2.0 : 0.0);
  const double one_way_frames = (ping / 2.0 + st.jitter) / (FRAME_US / 1000.0);
  return std::clamp(one_way_frames - s.input_delay, FOLLOW_TARGET_MIN, FOLLOW_TARGET_MAX);
}

// A peer in the match says its PC misses its own schedule, or does not say (an older build).
bool PeerBehind()
{
  bool any = false;
  ForEachPeer([&](int, const PeerView& p) { any |= !p.left && p.behind.value_or(true); });
  return any;
}

void UpdatePeerFollow()
{
  // Test (PPR_GPRB_TEST_NO_FOLLOW=1): Slippi's sync alone, for A/B runs (still saying "behind").
  static const bool off = std::getenv("PPR_GPRB_TEST_NO_FOLLOW") != nullptr;
  const auto now = Clock::now();
  const double gap = s.frames_ahead;
  const double change = gap - s.follow_prev_gap;
  const double frames = static_cast<double>(s.current_frame - s.follow_prev_frame);
  const double own_late = static_cast<double>(s.own_late - s.follow_prev_own_late);
  const double dt = s.follow_t == Clock::time_point{} ?
                        0.0 :
                        std::chrono::duration<double>(now - s.follow_t).count();
  s.follow_prev_gap = gap;
  s.follow_prev_frame = s.current_frame;
  s.follow_prev_own_late = s.own_late;
  s.follow_t = now;
  if (dt <= 0 || frames <= 0 || s.current_frame <= HARD_SYNC_UNTIL)
    return;
  s.behind = own_late * 2 > frames;
  if (off)
    return;
  const double peer_fps = std::max(0.0, (frames - change) / dt);
  s.peer_fps = s.peer_fps > 0 ? (s.peer_fps + peer_fps) / 2 : peer_fps;

  const double target = FollowTargetGap();
  const double over = gap - target;
  const bool peer_behind = PeerBehind();
  if (!s.following)
  {
    if (!peer_behind || over <= FOLLOW_ENGAGE || change < -FOLLOW_CLOSING || s.behind)
      return;
    s.following = true;
    s.follow_speed = 1.0;
    s.follow_release = 0;
    INFO_LOG_FMT(
        BRAWLBACK,
        "gprb: following the peer's speed from frame {}: {:.2f} frames ahead (target {:.2f}) and "
        "not closing, the peer at {:.1f} frames a second",
        s.current_frame, gap, target, s.peer_fps);
  }
  const double peer_speed = s.peer_fps * FRAME_US / 1e6;
  const double want = peer_speed - std::clamp(over, -1.0, 4.0) * FOLLOW_CLOSE_RATE;
  s.follow_speed = std::clamp(
      std::clamp(want, s.follow_speed - FOLLOW_MAX_STEP, s.follow_speed + FOLLOW_MAX_STEP),
      FOLLOW_MIN, 1.0);
  s.follow_release =
      !peer_behind || (peer_speed >= 1.0 && s.follow_speed >= 1.0 && over <= 0) ?
          s.follow_release + 1 :
          0;
  if (s.follow_release >= FOLLOW_RELEASE)
  {
    s.following = false;
    INFO_LOG_FMT(BRAWLBACK,
                 "gprb: following the peer's speed ends at frame {}: {:.2f} frames ahead (target "
                 "{:.2f}), the peer at {:.1f} frames a second{}",
                 s.current_frame, gap, target, s.peer_fps,
                 peer_behind ? "" : ", keeping its own schedule");
  }
}

void UpdateTimeSync(Core::System& system)
{
  if (s.mode != Mode::Network || s.current_frame < 0)
    return;
  const u32 frame = static_cast<u32>(s.current_frame);
  if (frame % TIME_SYNC_INTERVAL == 0 && frame != s.last_timesync_frame)
  {
    s.last_timesync_frame = frame;
    const double offset_us = s.frames_ahead * FRAME_US;
    double deviation = 0;
    if (offset_us > -250 && offset_us < 8000)
      deviation = 0;
    else if (offset_us < 0)
      deviation = std::min(-offset_us / (SPEED_WINDOW_FRAMES * FRAME_US), 1.0) * MAX_SPEED_UP;
    else
      deviation = -std::min(offset_us / (SPEED_WINDOW_FRAMES * FRAME_US), 1.0) * MAX_SLOW_DOWN;
    UpdatePeerFollow();
    s.speed_factor = s.following ? s.follow_speed : 1.0 + deviation;

    if (offset_us < -(FRAME_US + SYNC_T1_US) && !s.advancing)
    {
      s.advancing = true;
      const int max_frames = s.current_frame > HARD_SYNC_UNTIL ? MAX_ADVANCE_FRAMES : 0;
      s.frames_to_advance =
          std::min(static_cast<int>((-offset_us - SYNC_T1_US) / FRAME_US) + 1, max_frames);
    }
  }
  if (s.frames_to_advance > 0)
  {
    // (A pass whose wait for the peer timed out comes here again with the same frame.)
    if (frame % ADVANCE_EVERY != 0 || s.current_frame == s.last_advance_frame)
      return;
    s.last_advance_frame = s.current_frame;
    --s.frames_to_advance;
    BrawlOnline::GetEngine().AdvanceThrottle(std::chrono::duration_cast<DT>(
        std::chrono::duration<double, std::micro>(FRAME_US)));
    s.advanced_this_frame = true;
    ++s.net_window.advances;
    return;
  }
  s.advancing = false;
}

// Slippi's ping line (SlippiNetplayClient, ack packets): the last round trip to the opponent in ms,
// cyan, under the FPS box. Refreshed every PING_DISPLAY_INTERVAL frames and left up for
// Duration::NORMAL, so it stays on screen through the match and fades out after it.
void UpdatePingDisplay()
{
  if (s.mode != Mode::Network || s.remote_handle < 0 || s.current_frame < s.next_ping_display_frame)
    return;
  s.next_ping_display_frame = s.current_frame + PING_DISPLAY_INTERVAL;
  if (!Config::Get(Config::GFX_SHOW_NETPLAY_PING))
    return;

  GekkoNetworkStats stats{};
  if (!WorstLink(&stats))
    return;
  OSD::AddTypedMessage(OSD::MessageType::NetPlayPing, fmt::format("Ping: {}", stats.last_ping),
                       OSD::Duration::NORMAL, OSD::Color::CYAN);
}

// "Falling behind": a PC that cannot keep full speed slows the whole match down (UpdatePeerFollow),
// and players blamed the netcode or the other player (prod 2026-10-12). Every SLOW_CHECK_FRAMES
// after HARD_SYNC_UNTIL this PC checks its own speed: more than half of the frames late without a
// rollback before them (LogPerfVerdict's test) and under SLOW_FPS frames a second. Two checks in a
// row (10 s; one hitch, e.g. a shader compiling, is not enough) and it is falling behind: its
// state messages carry its frame rate ("slow"), and every screen shows it once per match, on the
// screen (OSD, which hidden chat does not hide) and in chat: "Your PC can't keep up. Expect
// slowdowns." here, "<name>'s PC can't keep up. Expect slowdowns." on the others'; the log has its
// frame rate. A peer's notice is shown no earlier than this
// PC could have found one, so a late state message of the previous match shows nothing.
constexpr s64 SLOW_CHECK_FRAMES = 300;
constexpr int SLOW_CHECKS = 2;
constexpr double SLOW_FPS = 58.0;

void ShowSlowNotice(const std::string& who, double fps)
{
  const std::string text = fmt::format("{} can't keep up. Expect slowdowns.", who);
  WARN_LOG_FMT(BRAWLBACK, "gprb: notice: {} ({:.1f} frames a second)", text, fps);
  OSD::AddMessage(text, OSD::Duration::VERY_LONG, OSD::Color::YELLOW);
  Online::Chat::AddNotice(text);
}

void UpdateSlowNotice()
{
  if (s.mode != Mode::Network || s.current_frame <= HARD_SYNC_UNTIL)
    return;
  const auto now = Clock::now();
  if (s.slow_check_frame < 0)
  {
    s.slow_check_frame = s.current_frame;
    s.slow_check_own_late = s.own_late;
    s.slow_check_t = now;
  }
  else if (s.current_frame - s.slow_check_frame >= SLOW_CHECK_FRAMES)
  {
    const double frames = static_cast<double>(s.current_frame - s.slow_check_frame);
    const double late = static_cast<double>(s.own_late - s.slow_check_own_late);
    const double dt = std::chrono::duration<double>(now - s.slow_check_t).count();
    const double fps = dt > 0 ? frames / dt : 0.0;
    s.slow_check_frame = s.current_frame;
    s.slow_check_own_late = s.own_late;
    s.slow_check_t = now;
    s.slow_checks = late * 2 > frames && fps > 0 && fps < SLOW_FPS ? s.slow_checks + 1 : 0;
    s.slow_fps = s.slow_checks >= SLOW_CHECKS ? fps : 0.0;
    if (s.slow_fps > 0 && !s.slow_shown)
    {
      s.slow_shown = true;
      ShowSlowNotice("Your PC", s.slow_fps);
    }
  }
  if (s.current_frame <= HARD_SYNC_UNTIL + SLOW_CHECK_FRAMES * SLOW_CHECKS)
    return;
  ForEachPeer([](int, PeerView& p) {
    if (p.left || p.slow_fps <= 0 || p.slow_shown)
      return;
    p.slow_shown = true;
    const auto name = Online::ChatText::Clean(p.name, Online::ChatText::MAX_NAME_CODE_POINTS);
    ShowSlowNotice(name ? *name + "'s PC" : std::string("The other player's PC"), p.slow_fps);
  });
}

// Ranked's match quality (SetQualityAbort; PeerData::QualityDebt, Slippi's poor-performance
// termination): from QUALITY_FIRST_FRAME, every QUALITY_INTERVAL_FRAMES displayed frames add the
// interval's debt: its wall time against the frames' own, and the round trips sampled at each
// loop top in it. At QUALITY_ABORT_DEBT this machine aborts the match: it tells the other player
// (a leave with "abort": "quality", which ends the match there the same way) and ends its own as
// a disconnect (the game shows DISCONNECTED). Both screens say why (QUALITY_ABORT_TEXT, also the
// CSS's status line after, GameBridge), and Ranked reports the set as aborted, which the server
// voids: nobody is rated (Online/Ranked.cpp). Either machine may find it first; the other's leave
// is then ignored (it is already ending). Test (PPR_GPRB_TEST_POOR_QUALITY=1): every interval
// counts as severe, so a game aborts at its second check (about 5 s in).
constexpr s64 QUALITY_FIRST_FRAME = HARD_SYNC_UNTIL;

void UpdateMatchQuality()
{
  if (s.mode != Mode::Network || s.phase != Phase::Running)
    return;
  // The set's first seconds (PeerData::QUALITY_EARLY_FRAMES of the session's first match).
  if (!s.past_early && (s.match_index > 0 || s.current_frame > PeerData::QUALITY_EARLY_FRAMES))
    s.past_early = true;
  if (!s_quality_abort || s.current_frame < QUALITY_FIRST_FRAME)
    return;
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  if (s.quality_aborted || s.peer_left || ActivePlayers() != 2)
    return;
  const auto now = Clock::now();
  if (s.quality_frame < 0)
  {
    s.quality_frame = s.current_frame;
    s.quality_t = now;
    s.quality_ping_sum = 0;
    s.quality_pings = 0;
    s.quality_own_late = s.own_late;
    return;
  }
  if (GekkoNetworkStats stats{}; WorstLink(&stats) && stats.last_ping > 0)
  {
    s.quality_ping_sum += stats.last_ping;
    ++s.quality_pings;
  }
  const s64 frames = s.current_frame - s.quality_frame;
  if (frames < PeerData::QUALITY_INTERVAL_FRAMES)
    return;
  // Tests: PPR_GPRB_TEST_POOR_QUALITY=1 counts every interval as severe; with
  // PPR_GPRB_TEST_POOR_QUALITY_AFTER=<frame> only those from that frame of each match on, and as
  // this PC's own (behind its schedule): a PC that slows down in the middle of a set.
  static const bool poor_all = std::getenv("PPR_GPRB_TEST_POOR_QUALITY") != nullptr;
  static const s64 poor_after = [] {
    const char* v = std::getenv("PPR_GPRB_TEST_POOR_QUALITY_AFTER");
    return v ? std::strtoll(v, nullptr, 10) : -1;
  }();
  const bool poor_late = poor_after >= 0 && s.current_frame >= poor_after;
  const bool poor = poor_all || poor_late;
  const double wall_us = std::chrono::duration<double, std::micro>(now - s.quality_t).count();
  const double ratio = poor ? 2.0 : wall_us / (static_cast<double>(frames) * FRAME_US);
  const double ping = s.quality_pings ? s.quality_ping_sum / s.quality_pings : 0.0;
  // Both players chose to play the set at its round trip (SetQualityIgnorePing): only its speed
  // counts, as with no round trip measured.
  const double rated_ping = s_quality_ignore_ping ? 0.0 : ping;
  const bool lenient = s.current_frame > PeerData::QUALITY_LENIENT_AFTER_FRAMES;
  const int debt = PeerData::QualityDebt(ratio, rated_ping, lenient);
  const bool own_behind =
      poor_late || static_cast<double>(s.own_late - s.quality_own_late) * 2 > frames;
  const auto cause = PeerData::IntervalCause(ratio, rated_ping, lenient, own_behind, PeerBehind());
  s.quality_debt = std::max(0, s.quality_debt + debt);
  if (s.quality_debt == 0)
    s.quality_cause_debt = {};
  else if (debt > 0)
    s.quality_cause_debt[static_cast<int>(cause)] += debt;
  // The set's first match poor from its start: an abort or a lost link later is reported early.
  if (s.match_index == 0 && s.current_frame <= PeerData::QUALITY_EARLY_FRAMES && debt > 0 &&
      ++s.early_bad == PeerData::QUALITY_EARLY_BAD)
  {
    s.poor_start = true;
    INFO_LOG_FMT(BRAWLBACK, "gprb: match quality poor from the set's start ({} bad intervals by "
                 "frame {})", s.early_bad, s.current_frame);
  }
  s.quality_frame = s.current_frame;
  s.quality_t = now;
  s.quality_ping_sum = 0;
  s.quality_pings = 0;
  s.quality_own_late = s.own_late;
  if (debt > 0 || s.quality_debt > 0)
  {
    INFO_LOG_FMT(BRAWLBACK,
                 "gprb: match quality at frame {}: {} frames in {:.2f} s ({:.1f}/s), round trip "
                 "{:.0f} ms{}: debt {:+d} ({}), now {}/{}",
                 s.current_frame, frames, wall_us / 1e6,
                 wall_us > 0 ? frames * 1e6 / wall_us : 0.0, ping,
                 s_quality_ignore_ping ? " (not counted)" : "", debt,
                 PeerData::QualityCauseName(cause), s.quality_debt, PeerData::QUALITY_ABORT_DEBT);
  }
  if (s.quality_debt < PeerData::QUALITY_ABORT_DEBT)
    return;
  s.quality_cause = PeerData::RunCause(s.quality_cause_debt);
  WARN_LOG_FMT(BRAWLBACK,
               "gprb: match quality low at frame {}: aborting the match (link {}, this PC {}, "
               "the other PC {}: {})",
               s.current_frame, s.quality_cause_debt[0], s.quality_cause_debt[1],
               s.quality_cause_debt[2], PeerData::QualityCauseName(s.quality_cause));
  SendLeave(QUALITY_ABORT_REASON, true);
  s.quality_aborted = true;
  s.peer_left = true;
  s.peer_left_reason = QUALITY_ABORT_REASON;
  picojson::object ev;
  ev["type"] = picojson::value("quality-abort");
  ev["debt"] = picojson::value(static_cast<double>(s.quality_debt));
  Replay::AddEvent(s.current_frame, ev);
}

// Half a VI field (59.94 Hz).
constexpr auto HALF_FIELD = std::chrono::microseconds(8342);

// A frame-end game's pacing wait (Engine::PaceLoopTop), without s.mutex: the network thread takes
// it for every datagram, and PacedSleepLead for the remote inputs that end the wait early for a
// rollback. CPU thread, at a loop top outside re-runs.
void PaceAtLoopTop()
{
  s.paced_at_loop_top = false;
  if (!s.frame_end)
    return;
  s.mutex.unlock();
  const bool paced = BrawlOnline::GetEngine().PaceLoopTop();
  s.mutex.lock();
  s.paced_at_loop_top = paced;
}

void CaptureLocalInputs(Core::System& system)
{
  RawPads latest;
  if (s.mode == Mode::Network)
  {
    // The pad thread's pass and this loop top come at nearly the same emulated time, in either
    // order: a region load puts the guest's alarm times back, not the ticks, so the order changes
    // with rollbacks. The newest pass was then made from the SI poll just before this loop top on
    // some frames and from the one a field before on others, and the local input took the same
    // sample twice or skipped one, a frame apart (bug report #70). Always the pass made from the
    // poll a field before this loop top: each frame's sample a field after the last, as old as
    // on a frame without a rollback. (At an unlimited speed there is no schedule: the newest.)
    const auto due = BrawlOnline::GetEngine().ScheduledHostTime();
    if (due)
      latest = PadsSampledBefore(s.local_pad, *due - HALF_FIELD, &s.local_sampled_at);
    else
      latest = PadsSampledBefore(s.local_pad, Clock::time_point::max(), &s.local_sampled_at);
    s.ei_loop_due = due;
    s.ei_loop_frame = s.gekko ? gekko_current_frame(s.gekko) : -1;
    s.local_decoded = false;
    // A GameCube controller: the read the SI made just before this loop top, made into the pad
    // the pad thread will make of it after the loop top (host decode): a field fresher than that
    // pass. Only a read newer than the pass's and at most a field and a half old by the schedule
    // (else after a wait the decode is no fresher).
    std::array<u8, Addr::PAD_STRIDE> decoded;
    Clock::time_point decoded_at{};
    if (s.local_pad < 4 && PadsHostDecoded(s.local_pad, &decoded, &decoded_at) &&
        decoded_at > s.local_sampled_at &&
        (!due || decoded_at > *due - 3 * HALF_FIELD))
    {
      std::memcpy(latest.data() + s.local_pad * INPUT_SIZE, decoded.data(), INPUT_SIZE);
      s.local_sampled_at = decoded_at;
      s.local_decoded = true;
    }
    // A Wii controller: its buttons, sticks and triggers read now, over that pass's pad.
    if (s.local_pad >= 4 && s.wii_decode &&
        WiiHostDecodeRead(s.local_pad - 4, latest.data() + s.local_pad * INPUT_SIZE, &decoded,
                          &decoded_at))
    {
      std::memcpy(latest.data() + s.local_pad * INPUT_SIZE, decoded.data(), INPUT_SIZE);
      s.local_sampled_at = decoded_at;
      s.local_decoded = true;
    }
    // A frame-end game paced here (PaceAtLoopTop): the SI read above came before the pacing wait,
    // a wait (up to a field) before this frame is due. The GameCube controller again, at that
    // read's due instant (HostDecodeReadAt: the state then, or now), once it has come; a wait cut
    // short for a rollback is read after the re-runs instead (ArmDeferredLocalInput).
    if (s.paced_at_loop_top && s.local_pad < 4)
    {
      const auto last_due = HostPadLastDue(s.local_pad);
      if (last_due && Clock::now() >= *last_due &&
          HostDecodeReadAt(system, s.local_pad, &decoded, &decoded_at, /*loop_top=*/true))
      {
        std::memcpy(latest.data() + s.local_pad * INPUT_SIZE, decoded.data(), INPUT_SIZE);
        s.local_sampled_at = decoded_at;
        s.local_decoded = true;
        ++s.net_window.loop_top_reads;
      }
    }
  }
  else
  {
    latest = PadsLatestRaw();
  }
  if (s.mode == Mode::SyncTest)
  {
    std::memcpy(s.local_inputs.data(), latest.data(), s.local_inputs.size());
  }
  else
  {
    // The local player's controller (local port `local_pad`) plays the in-game port of this peer.
    const int port = s.local_slot;
    std::memcpy(s.local_inputs.data() + port * INPUT_SIZE, latest.data() + s.local_pad * INPUT_SIZE,
                INPUT_SIZE);
    // Real input never carries the gone marker.
    if (s.gone_enabled)
      PeerData::ClearGoneMarkerBytes(s.local_inputs.data() + port * INPUT_SIZE);
    const u8* in = s.local_inputs.data() + port * INPUT_SIZE;
    HostPadLogLine("C", s.current_frame, (in[0] << 24) | (in[1] << 16) | (in[2] << 8) | in[3],
                   std::chrono::duration_cast<std::chrono::microseconds>(Clock::now() -
                                                                         s.local_sampled_at)
                       .count());
  }
}

// Early local input (a Wii controller): a pass of the pad thread outside a re-run carries the pad
// the next loop top's CaptureLocalInputs takes (the newest pass made at least half a field before
// that loop top's due time), on most frames a field before that loop top. It goes to GekkoNet
// now, for the frame that loop top would give it (its GekkoNet frame + GekkoDelayFor), and is
// sent at once. Which loop top takes it follows from the pass's time and the schedule alone, not
// from the order of the pass and the loop top (bug report #70). Not from a re-run's pass: a Wii
// controller's pad is the game's own processing of the Bluetooth reports (KPAD, with its
// smoothing), which a re-run does from an earlier frame's state.
void OnPadPassLocked(Core::System& system, const RawPads& pads, Clock::time_point at)
{
  if (!s.early_input || s.mode != Mode::Network || s.phase != Phase::Running || !s.gekko ||
      !s.gekko_started || s.local_handles.empty() || !s.ei_loop_due || s.ei_loop_frame < 0 ||
      s.local_pad < 4 || BrawlOnline::GetEngine().IsRollbackResimulating())
  {
    return;
  }
  const double field_us = FRAME_US / std::max(s.speed_factor, 0.25);
  const double rel_us =
      std::chrono::duration<double, std::micro>(at - (*s.ei_loop_due - HALF_FIELD)).count();
  if (rel_us <= 0)
    return;  // the last loop top's own pad (or older)
  const int k = static_cast<int>(std::ceil(rel_us / field_us));
  const int h = s.local_handles[0];
  if (k > 2)
  {
    ++s.ei.skipped;
    ++s.ei_window.skipped;
    return;
  }
  const int target = s.ei_loop_frame + k + GekkoDelayFor(s.input_delay);
  const int last = gekko_local_input_frame(s.gekko, h);
  if (target <= last)
  {
    ++s.ei.dup;
    ++s.ei_window.dup;
    return;
  }
  std::array<u8, INPUT_SIZE> in;
  std::memcpy(in.data(), pads.data() + s.local_pad * INPUT_SIZE, INPUT_SIZE);
  if (s.gone_enabled)
    PeerData::ClearGoneMarkerBytes(in.data());
  if (target != last + 1 || !gekko_add_local_input_at(s.gekko, h, target, in.data()))
  {
    ++s.ei.skipped;
    ++s.ei_window.skipped;
    return;
  }
  gekko_send_local_inputs(s.gekko);
  EiReleaseBatch();
  State::EiFrame& f = s.ei_frames[static_cast<size_t>(target) % s.ei_frames.size()];
  f.frame = target;
  f.read = at;
  f.sent = Clock::now();
  f.early = true;
  f.checked = false;
  f.in = in;
  ++s.ei.early;
  ++s.ei_window.early;
}

// PPR_GPRB_DEFERRED_LOCAL_READ=0: never. (Launcher 0.1.124 had it off, 4b07d510: bug reports
// #233-#237's waits for the peer were blamed on it; they went on the same in 0.1.124, and without
// the three players whose links made them, prod's waits, hitches and late frames on 0.1.123 were
// 0.1.122's.)
bool DeferredLocalReadOn()
{
  static const bool on = [] {
    const char* e = std::getenv("PPR_GPRB_DEFERRED_LOCAL_READ");
    return !(e && *e == '0');
  }();
  return on;
}

// The loop top, after CaptureLocalInputs: a frame whose paced sleep ended early for a rollback
// reads its local GameCube controller after the re-runs (State::local_deferred).
void ArmDeferredLocalInput()
{
  s.local_deferred = false;
  if (s.mode != Mode::Network || !DeferredLocalReadOn() || !s.gekko || !s.gekko_started ||
      s.local_handles.size() != 1 || s.early_input || (s.local_pad >= 4 && !s.wii_decode) ||
      s.paced_lead_ms <= 0 ||
      !s.ei_loop_due)
  {
    return;
  }
  const int delay = GekkoDelayFor(s.input_delay);
  const int h = s.local_handles[0];
  const int target = gekko_current_frame(s.gekko) + delay;
  // With no delay this frame runs on it; the input must also be the next one GekkoNet takes.
  if (delay < 1 || gekko_local_input_frame(s.gekko, h) != target - 1)
    return;
  s.local_deferred = true;
  s.local_deferred_target = target;
  std::memcpy(s.local_deferred_in.data(), s.local_inputs.data() + s.handle_port[h] * INPUT_SIZE,
              INPUT_SIZE);
}

// The deferred local input to GekkoNet (under s.mutex): `in`, read at `read`.
void AddDeferredLocalInput(const u8* in, Clock::time_point read, const char* how, bool decoded)
{
  s.local_deferred = false;
  if (!s.gekko || s.local_handles.empty())
    return;
  const int h = s.local_handles[0];
  const int target = s.local_deferred_target;
  std::array<u8, INPUT_SIZE> copy;
  std::memcpy(copy.data(), in, INPUT_SIZE);
  if (gekko_local_input_frame(s.gekko, h) != target - 1 ||
      !gekko_add_local_input_at(s.gekko, h, target, copy.data()))
  {
    WARN_LOG_FMT(BRAWLBACK, "gprb: the deferred local input for frame {} was not taken (last {})",
                 target, gekko_local_input_frame(s.gekko, h));
    return;
  }
  SuggestNoteLocalInput(target, read, copy.data());
  TraceLocalInput(target, in, read, how, decoded);
  State::EiFrame& f = s.ei_frames[static_cast<size_t>(target) % s.ei_frames.size()];
  f.frame = target;
  f.read = read;
  f.sent = Clock::now();
  f.early = false;
  f.checked = true;
  f.in = copy;
  HostPadLogLine("D", target, (in[0] << 24) | (in[1] << 16) | (in[2] << 8) | in[3],
                 std::chrono::duration_cast<std::chrono::microseconds>(Clock::now() - read)
                     .count());
}

// The presented pass of a frame whose local input was deferred (ArmDeferredLocalInput): its
// controller now, at the due time of the read the loop top took, to GekkoNet and out with the
// frame's datagram.
void TakeDeferredLocalInput(Core::System& system)
{
  if (!s.local_deferred)
    return;
  std::array<u8, INPUT_SIZE> in = s.local_deferred_in;
  Clock::time_point read = s.local_sampled_at;
  std::array<u8, Addr::PAD_STRIDE> pad;
  Clock::time_point at{};
  // The read waits for its due time (up to 17 ms after a short rollback): without s.mutex, which
  // the net thread takes for every datagram, and not as the rollback's cost. The burst's time is
  // PacedSleepLead's estimate per frame back (NetStatsOnDisplayedFrame); with this wait in it the
  // lead grew towards the wait's limit (test_diag_bug70 rtt130, B: 4.3 ms without the deferred
  // read, 12.6-15.8 ms with it).
  const auto read_t0 = Clock::now();
  s.mutex.unlock();
  const bool decoded = s.local_pad < 4 ? HostDecodeReadAt(system, s.local_pad, &pad, &at) :
                                         WiiHostDecodeReadAt(s.local_pad - 4, in.data(), &pad, &at);
  s.mutex.lock();
  if (s.burst_open)
    s.burst_t0 += Clock::now() - read_t0;
  if (decoded)
  {
    std::memcpy(in.data(), pad.data(), INPUT_SIZE);
    if (s.gone_enabled)
      PeerData::ClearGoneMarkerBytes(in.data());
    read = at;
  }
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  AddDeferredLocalInput(in.data(), read, decoded ? "deferred" : "deferred-declined",
                        decoded || s.local_decoded);
  if (s.gekko)
    gekko_send_local_inputs(s.gekko);
  EiReleaseBatch();
}

// A rollback's re-run pass: the deferred local input's read is due (HostDecodeReadAt's instant,
// the loop top's SI read's), so it is taken now rather than after the rest of the re-runs
// (Gprb::DeferredReadDueOn). A pad mapped in Dolphin has no past: read after re-runs that ended
// past that instant, it came that much late (harness/tools/input_fidelity.py: up to 7.7 ms, on
// 0.8-7% of reads on links that roll back), and is now late by one re-run pass at most.
bool DeferredReadDueInRerun()
{
  if (!s.local_deferred || !DeferredReadDueOn())
    return false;
  const std::optional<Clock::time_point> due =
      s.local_pad < 4 ? HostPadLastDue(s.local_pad) : WiiHostDecodeLastDue();
  return due && Clock::now() >= *due;
}

// The next loop top: a deferred input the presented pass did not take goes as the loop top read
// it.
void FlushDeferredLocalInput()
{
  if (!s.local_deferred)
    return;
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  AddDeferredLocalInput(s.local_deferred_in.data(), s.local_sampled_at, "flush", s.local_decoded);
}

void SetLoopDefault()
{
  BrawlOnline::GetEngine().ContinueFrame();  // the replaced li r25,1, then the frame
}

// `why`: for the loop watch's log line (WatchLoop), when passes are skipped for a second or more.
void Spin(const char* why)
{
  // Skip this pass through the loop without running any game logic.
  BrawlOnline::GetEngine().SkipFrame();
  s.spinning = true;
  s.watch_skips.fetch_add(1, std::memory_order_relaxed);
  s.watch_skip_why.store(why, std::memory_order_relaxed);
  SetWhere("skipped");
}

bool CpuRunning(Core::System&)
{
  return BrawlOnline::GetEngine().CpuRunning();
}

// Wakes a playback waiting at its loop top (PlaybackWait): frames came, a control, a stop.
std::condition_variable_any s_pb_wake;

// A playback that stands still at its loop top (paused, held at the end, buffering a live game)
// sleeps until what it waits for may have changed: ExtendPlayback, PlaybackControl and
// StopPlayback wake it, and `max` bounds it so a Dolphin pause or stop is seen. HostWait polls
// every 100 us, which is a spin: a spectator buffering a live game kept a core busy (bug report
// #17, 2026-10-15). Called with s.mutex held once, as HostWait.
template <typename Pred>
bool PlaybackWait(Core::System& system, Pred pred, std::chrono::milliseconds max)
{
  const auto deadline = Clock::now() + max;
  while (!pred())
  {
    if (!CpuRunning(system) || Clock::now() >= deadline)
      return false;
    s_pb_wake.wait_until(s.mutex, deadline);
  }
  return true;
}

// A playback standing still at its loop top: the engine shows the last frame again and keeps its
// window answering (Engine::WhileStandingStill), without the session's lock (held once here, as in
// HostWait): what the engine draws reads the playback's state.
void StandStill()
{
  s.mutex.unlock();
  BrawlOnline::GetEngine().WhileStandingStill();
  s.mutex.lock();
}

// Waits on the host (not in guest code, so emulated time stands still) until `pred` holds.
template <typename Pred>
bool HostWait(Core::System& system, Pred pred, std::chrono::milliseconds max)
{
  SetWhere("hostwait");
  const auto deadline = Clock::now() + max;
  while (!pred())
  {
    Online::GameAlive::Beat();
    if (!CpuRunning(system) || Clock::now() > deadline)
      return false;
    s.mutex.unlock();
    // A sub-millisecond sleep_for can take a whole scheduler quantum (1-2 ms or more on Windows);
    // the precision timer keeps the poll at about 100 us.
    static Common::PrecisionTimer timer;
    timer.SleepUntil(Clock::now() + std::chrono::microseconds(100));
    s.mutex.lock();
  }
  return true;
}

// Slippi's start-of-match time sync (CEXISlippi::shouldSkipOnlineFrame): in the first
// HARD_SYNC_UNTIL session frames, every HARD_SYNC_INTERVAL, a peer more than 10 ms ahead of the
// other waits on the host for the frames it is ahead, rounded up (at most HARD_SYNC_MAX_FRAMES).
// The speed nudge alone (UpdateTimeSync) takes seconds to close a gap of a few frames, and the
// peer that is ahead rolls back on nearly every frame meanwhile. Later, the peer behind catches up
// instead (UpdateTimeSync's catch-up frames).
constexpr s64 HARD_SYNC_INTERVAL = 30;
constexpr int HARD_SYNC_MAX_FRAMES = 5;

void HardTimeSync(Core::System& system)
{
  if (s.mode != Mode::Network || !s.gekko || s.current_frame <= 0 ||
      s.current_frame > HARD_SYNC_UNTIL || s.current_frame % HARD_SYNC_INTERVAL != 0 ||
      s.current_frame == s.last_hard_sync_frame)
  {
    return;
  }
  s.last_hard_sync_frame = s.current_frame;
  const float ahead = s.frames_ahead;
  const double offset_us = ahead * FRAME_US;
  if (offset_us <= SYNC_T1_US)
    return;
  const int frames =
      std::min(static_cast<int>((offset_us - SYNC_T1_US) / FRAME_US) + 1, HARD_SYNC_MAX_FRAMES);
  const auto t0 = Clock::now();
  const auto until = t0 + std::chrono::microseconds(static_cast<s64>(frames * FRAME_US));
  HostWait(
      system,
      [&] {
        gekko_network_poll(s.gekko);
        NoteGekkoPoll();
        return Clock::now() >= until;
      },
      std::chrono::milliseconds(frames * 17 + 100));
  BrawlOnline::GetEngine().ResetThrottleToNow();
  if (Rollback::InputTrace::Enabled())
  {
    Rollback::InputTrace::Write(fmt::format("W {} {} sync", Rollback::InputTrace::Us(t0),
                                            Rollback::InputTrace::Us(Clock::now())));
  }
  const double ms = std::chrono::duration<double, std::milli>(Clock::now() - t0).count();
  ++s.net_window.stalls;
  s.net_window.stall_ms += ms;
  s.net_window.stall_ms_max = std::max(s.net_window.stall_ms_max, ms);
  INFO_LOG_FMT(BRAWLBACK, "gprb: time sync at frame {}: {:.2f} frames ahead, held {} frames ({:.1f} ms)",
               s.current_frame, ahead, frames, ms);
}

// The first seconds of a network session in more detail than the NET_STATS_WINDOW lines: the
// totals so far at these session frames.
void StartTelemetry()
{
  static constexpr std::array<s64, 7> AT{30, 60, 120, 180, 300, 600, 900};
  if (s.mode != Mode::Network || std::find(AT.begin(), AT.end(), s.current_frame) == AT.end() ||
      s.current_frame == s.last_start_log_frame)
  {
    return;
  }
  s.last_start_log_frame = s.current_frame;
  std::string link;
  if (GekkoNetworkStats st{}; WorstLink(&st))
  {
    link = fmt::format(", ping {} ms (avg {:.1f}, jitter {:.1f})", st.last_ping, st.avg_ping,
                       st.jitter);
  }
  INFO_LOG_FMT(BRAWLBACK,
               "gprb net start: frame {}: {:.2f} frames ahead, speed {:.4f}, rollbacks {} "
               "(resimulated {}, max depth {}), waits for the peer {}{}",
               s.current_frame, s.frames_ahead, s.speed_factor, s.rollbacks, s.frames_resimulated,
               s.max_rollback, s.stall_polls, link);
}

// Countdown (network): GekkoNet's handshake (a sync request and NUM_TO_SYNC responses, about five
// round trips) runs here, while the countdown plays, instead of at the start barrier, where the
// game stood still for it right after GO. The update that sees the peer synced may return frame
// 0's save (held back for the start barrier, see defer_initial_save) and advance events (kept for
// the first RunFrame); after that only the network is polled. False: the session failed.
bool PumpGekkoInCountdown(Core::System& system)
{
  if (!s.gekko)
    return true;
  if (s.gekko_started)
  {
    gekko_network_poll(s.gekko);
    NoteGekkoPoll();
    return true;
  }
  int count = 0;
  GekkoGameEvent** events = gekko_update_session(s.gekko, &count);
  NoteGekkoPoll();
  if (!ProcessGekkoUpdate(system, events, count))
    return false;
  if (s.ops.adv_count > 0)
  {
    s.prefetched_ops = s.ops;
    s.ops_prefetched = true;
  }
  if (s.gekko_started)
  {
    INFO_LOG_FMT(BRAWLBACK, "gprb: GekkoNet handshake done in the countdown ({:.0f} ms)",
                 std::chrono::duration<double, std::milli>(Clock::now() - s.barrier_since).count());
  }
  return true;
}

bool IsSimStart(const Guest& g, u32* frame)
{
  const u32 fc = g.U32(Addr::GAME_FRAME + 4).value_or(0);
  const u32 pc = g.U32(Addr::GAME_FRAME + 0x14).value_or(0);
  *frame = fc;
  return fc == 1 && pc > fc;
}

u32 StartFrame()
{
  return s.mode == Mode::SyncTest ? s.st_opts.start_frame :
         s.mode == Mode::Playback ? s.pb.start_frame :
                                    s.net_opts.start_frame;
}

// Start-of-match hotkeys (Samus's ice mode: the side taunt held on entry; PM 3.6): the game reads
// them while the fighters enter, game frames ~2-122, all before start_frame, when no input of the
// match can be taken (see DEFAULT_START_FRAME). So each player's digital buttons are sampled once,
// when its machine reaches the barrier (the match appears after the load), and every machine
// gives each port its player's sample for the whole countdown: the hold must already be down
// when the match appears. Only the digital buttons (gfPadStatus +0x0/+0x4), without START; the
// sticks and analog triggers stay neutral (an analog shield or a tilted stick in the countdown
// would only show an entry's wobble, and a stick at rest is never exactly centred).
// gfPadButtons (as the game reads them; D-pad left 0x1, right 0x2, down 0x4, up 0x8): the D-pad,
// Z, R, L, A, B, X, Y; not START (0x1000) nor 0x80.
constexpr u16 HOLD_BUTTONS = 0x0F7F;
// The hold's bits 12-13 (never a held button: START and 0x2000 are not in HOLD_BUTTONS) carry the
// player's controller type (gfPadType 0-3: GameCube, Classic, Wii Remote, Nunchuk), so that the
// countdown gives every player's port the controller they play on. A hold without it (a build
// before Wii Remotes, a replay before them) is a GameCube controller's.
constexpr u32 HOLD_TYPE_SHIFT = 12;
constexpr u16 HOLD_TYPE_MASK = 0x3000;
// What a hold may carry (a peer's, the host's, a replay's): the held buttons and the type.
constexpr u16 HOLD_MASK = HOLD_BUTTONS | HOLD_TYPE_MASK;

u16 SampleHold()
{
  const RawPads latest = PadsLatestRaw();
  const u8* pad = latest.data() + LocalPad() * INPUT_SIZE;
  const u16 type = IsWiiPad(pad) ? static_cast<u16>(pad[Addr::PAD_TYPE_OFF] << HOLD_TYPE_SHIFT) : 0;
  if (pad[0x38] != 0)  // gfPadError: no controller (or not ready)
    return type;
  return static_cast<u16>(((pad[2] << 8 | pad[3]) & HOLD_BUTTONS) | type);
}

// The holds after the countdown (bug report #486: "i cant change to ice mode at start of game
// during ranked"). The fighters enter one after another, and in a 1v1 the second one's entry
// reads its hotkeys at about game frame 117-124 (Samus's ice mode, P+ v3.2.1, offline: held only
// in frames 101-116 fire, 117-124 ice; in a 4-player game the last one reads them before 120).
// Online that is the countdown's last frames and the first ones of the match, and from
// start_frame on each port has its player's GekkoNet input, whose first frames (the input delay's,
// nobody sent them) are neutral: P2 never got ice mode, whatever was held. So each port's hold is
// still held, with whatever its player presses, up to game frame HOLDS_AFTER_UNTIL, well before
// GO (game frame 214 in a 1v1), so no taunt comes out of it. Every machine does the same on the
// inputs GekkoNet gives it, the replay records the result, and the host fixes the frame with the
// holds only when every player's build does this ("hold_after"): an older build in the session
// keeps 0, the countdown's end, as before.
constexpr u32 HOLDS_AFTER_UNTIL = 140;
constexpr u32 HOLDS_AFTER_MAX = 180;  // a host's "holds_until" is taken up to here

std::string HoldsUntilText()
{
  return s.holds_until ? fmt::format(", kept until game frame {}", s.holds_until) : std::string();
}

// `frame`: the GekkoNet frame of the input (game frame StartFrame() + frame).
void HoldsAfterCountdown(u8* rec, int port, s64 frame)
{
  if (!s.holds_valid || !s.holds_until || port < 0 || port >= MAX_LOBBY_PLAYERS ||
      static_cast<s64>(StartFrame()) + frame >= static_cast<s64>(s.holds_until))
  {
    return;
  }
  const u16 hold = static_cast<u16>(s.holds[port] & HOLD_BUTTONS);
  for (u32 off : {0x0u, 0x4u})  // as CountdownSlots: current buttons, and its copy
  {
    rec[off + 2] |= static_cast<u8>(hold >> 8);
    rec[off + 3] |= static_cast<u8>(hold);
  }
}

// A Wii Remote player's input is a Wii Remote's on every frame: the input GekkoNet has for frames
// nobody sent (the input delay's first frames, a prediction before the first input came) is all
// zero, a GameCube controller's, which would leave their Wii Remote pad with no controller for
// those frames. The type is the one the barrier agreed on (the holds), the same on every machine.
void KeepPortType(u8* rec, int port)
{
  if (!s.holds_valid || port < 0 || port >= MAX_LOBBY_PLAYERS)
    return;
  const u8 type = static_cast<u8>((s.holds[port] & HOLD_TYPE_MASK) >> HOLD_TYPE_SHIFT);
  if (type == 0 || IsWiiPad(rec))
    return;
  std::memset(rec + 0x3C, 0, 4);
  rec[Addr::PAD_TYPE_OFF] = type;
}

// Countdown: every port reads as a connected controller of its player's type holding their
// sampled buttons (else neutral; ports nobody plays as unplugged), identically on every machine,
// and nothing is rolled back.
// ---- Countdown input (bug report #696) ------------------------------------------------------
// Measured offline (P+ v3.2.1, Samus on Final Destination, D-pad right held on a single game
// frame, harness frame stepping from a savestate): each fighter's entrance reads its start-of-match
// hotkey on one game frame only, 28 after it enters: frames 30, 60, 90 and 120 for P1-P4 of a
// 4-player game, 30 and 120 for a 1v1's P1 and P2. The countdown's "3" shows from about frame 40,
// "2" from about 95, "1" from about 155, GO at 214. So offline a held side taunt counts from the
// stage select on, and once the match is on screen for every entrance but the first (whose read
// comes before the "3"). Online the countdown ran with the buttons held when the match appeared
// (the barrier's holds), and in Unranked the match appears the moment the opponent locks in or the
// search finds someone, so nobody could know to hold then (bug report #696: Samus never started
// in ice mode in Unranked).
// The countdown cannot be rolled back (DEFAULT_START_FRAME), so its input is agreed frame by frame
// before it is used, as in delay-based netplay. Every machine samples its player's buttons at
// each countdown frame for the frame `cd_ahead` later (the slowest round trip at the barrier in
// frames, and CD_MARGIN more) and sends its samples to everyone ("cd" messages). The host fixes
// every port's buttons of a frame once it has every player's (one who left: none) and sends the
// fixed list with its samples; every machine runs a frame only with the host's buttons for it,
// waiting on the host when they are late (CountdownWait). A port's countdown buttons are its
// barrier hold ORed with them, so a hold through the load counts as before. The last countdown
// frame's buttons are also kept into the first frames of the match with the holds
// (CountdownInputAfter): a 1v1's P2 reads at frame 120, the session's first, whose input nobody
// sent (the input delay's frames).
// Only when every player's build does this (its state's "cdl"); the host says so with the holds
// ("cd_ahead"), so an older build anywhere keeps the countdown as before and nothing else changes.
// Replays: SETP "cd" (BeginReplay is at the start barrier, when the countdown is over);
// SIM_VERSION 5 when anyone pressed anything in it, else 4 as before.
constexpr u32 CD_MARGIN = 2;
constexpr u32 CD_AHEAD_MIN = 3;
constexpr u32 CD_AHEAD_MAX = 30;
constexpr double CD_UNKNOWN_RTT_MS = 150;
// The first frame with live buttons is this many frames after cd_ahead: the barrier's own frame
// and the frame after it are run before a machine's first countdown loop top can sample.
constexpr u32 CD_FROM_AFTER_AHEAD = 3;
// A "cd" message goes at once when this player's samples or the host's fixed list grew (each
// countdown frame), else again after CD_RESEND to replace a lost one. Until bug report #817 that
// was 10 ms: 100 resends a second in every wait, the most of what filled a slow line's queue.
// Each carries cd_ahead frames (50 ms or more) of samples before they are needed.
constexpr auto CD_RESEND = std::chrono::milliseconds(50);
constexpr auto CD_WAIT_MAX = std::chrono::seconds(10);
constexpr size_t CD_MAX_FRAMES = 600;  // as a replay's start_frame

u32 CountdownAhead(double rtt_ms)
{
  if (!(rtt_ms > 0))
    rtt_ms = CD_UNKNOWN_RTT_MS;
  const u32 frames = static_cast<u32>(std::ceil(rtt_ms * 1000.0 / FRAME_US)) + CD_MARGIN;
  return std::clamp(frames, CD_AHEAD_MIN, CD_AHEAD_MAX);
}

void CountdownInputReset()
{
  s.cd_on = false;
  s.cd_ahead = 0;
  s.cd_from = 0;
  s.cd_own.clear();
  s.cd_agreed.clear();
  s.cd_sent_at = {};
  s.cd_sent_own = s.cd_sent_agreed = 0;
  s.cd_waits = 0;
  s.cd_wait_ms = s.cd_wait_ms_max = 0;
}

// `ahead` 0: off.
void CountdownInputStart(u32 ahead)
{
  CountdownInputReset();
  if (ahead == 0 || ahead + CD_FROM_AFTER_AHEAD >= StartFrame())
    return;
  s.cd_on = true;
  s.cd_ahead = ahead;
  s.cd_from = ahead + CD_FROM_AFTER_AHEAD;
}

std::string CountdownInputStartText()
{
  return s.cd_on ? fmt::format(", live from game frame {} ({} frames ahead)", s.cd_from, s.cd_ahead) :
                   std::string();
}

// The frames from cd_from that can have live buttons (to the countdown's last).
size_t CountdownFrames()
{
  return s.cd_on && StartFrame() > s.cd_from ? StartFrame() - s.cd_from : 0;
}

// Port `port`'s live buttons on game frame `frame` (0 before cd_from, or not yet agreed).
u16 CountdownLive(u32 frame, int port)
{
  if (!s.cd_on || frame < s.cd_from || port < 0 || port >= MAX_LOBBY_PLAYERS)
    return 0;
  const size_t i = frame - s.cd_from;
  return i < s.cd_agreed.size() ? static_cast<u16>(s.cd_agreed[i][port] & HOLD_BUTTONS) : 0;
}

// Runs of equal values, flat: [value, count, value, count, ...].
template <typename Get>
picojson::array CountdownRuns(size_t n, Get get)
{
  picojson::array a;
  size_t i = 0;
  while (i < n)
  {
    const u16 v = get(i);
    size_t k = i + 1;
    while (k < n && get(k) == v)
      ++k;
    a.emplace_back(static_cast<double>(v));
    a.emplace_back(static_cast<double>(k - i));
    i = k;
  }
  return a;
}

std::optional<std::vector<u16>> CountdownRunsFrom(const picojson::value* x, size_t max)
{
  if (!x || !x->is<picojson::array>())
    return std::nullopt;
  const auto& a = x->get<picojson::array>();
  if (a.size() % 2 != 0 || a.size() > 2 * max)
    return std::nullopt;
  std::vector<u16> out;
  for (size_t i = 0; i < a.size(); i += 2)
  {
    const auto v = PeerData::JsonUInt(&a[i], 0xFFFF);
    const auto n = PeerData::JsonUInt(&a[i + 1], static_cast<u32>(max));
    if (!v || !n || *n == 0 || out.size() + *n > max)
      return std::nullopt;
    out.insert(out.end(), *n, static_cast<u16>(*v & HOLD_BUTTONS));
  }
  return out;
}

picojson::array CountdownAgreedJson(const std::vector<std::array<u16, MAX_LOBBY_PLAYERS>>& rows)
{
  picojson::array ports;
  for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
    ports.emplace_back(CountdownRuns(rows.size(), [&](size_t i) { return rows[i][port]; }));
  return ports;
}

std::optional<std::vector<std::array<u16, MAX_LOBBY_PLAYERS>>>
CountdownAgreedFrom(const picojson::value* x, size_t max)
{
  if (!x || !x->is<picojson::array>() || x->get<picojson::array>().size() != MAX_LOBBY_PLAYERS)
    return std::nullopt;
  const auto& a = x->get<picojson::array>();
  std::vector<std::array<u16, MAX_LOBBY_PLAYERS>> rows;
  for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
  {
    const auto runs = CountdownRunsFrom(&a[port], max);
    if (!runs || (port > 0 && runs->size() != rows.size()))
      return std::nullopt;
    rows.resize(runs->size());
    for (size_t i = 0; i < runs->size(); ++i)
      rows[i][port] = (*runs)[i];
  }
  return rows;
}

// This player's samples (and the host's fixed list) to everyone: at once when either grew, else
// every CD_RESEND while the countdown and the start barrier last (a lost message is replaced:
// each carries everything from cd_from on).
void SendCountdownInput()
{
  if (!s.cd_on || s.mode != Mode::Network || !s.socket ||
      (s.phase != Phase::Countdown && s.phase != Phase::StartBarrier))
  {
    return;
  }
  const auto now = Clock::now();
  const bool grew = s.cd_own.size() != s.cd_sent_own || s.cd_agreed.size() != s.cd_sent_agreed;
  if (!grew && now - s.cd_sent_at < CD_RESEND)
    return;
  picojson::object o;
  o["t"] = picojson::value("cd");
  o["v"] = picojson::value(1.0);
  o["m"] = picojson::value(static_cast<double>(s.match_index));
  o["f"] = picojson::value(static_cast<double>(s.cd_from));
  o["o"] = picojson::value(CountdownRuns(s.cd_own.size(), [](size_t i) { return s.cd_own[i]; }));
  if (IsHost())
    o["a"] = picojson::value(CountdownAgreedJson(s.cd_agreed));
  SendControlCopy(picojson::value(o).serialize(), s.control_id.fetch_add(1));
  s.cd_sent_at = now;
  s.cd_sent_own = s.cd_own.size();
  s.cd_sent_agreed = s.cd_agreed.size();
}

// A "cd" message from P(slot + 1) (under s.mutex). Each carries everything from cd_from on, so
// only a longer list than the one kept replaces it.
bool HandleCountdownInput(int slot, const picojson::object& o)
{
  PeerView& p = s.peers[slot];
  if (p.left || !s.cd_on)
    return false;
  auto get = [&](const char* k) -> const picojson::value* {
    const auto it = o.find(k);
    return it == o.end() ? nullptr : &it->second;
  };
  const auto m = PeerData::JsonUInt(get("m"), 0xFFFFFFFF);
  const auto f = PeerData::JsonUInt(get("f"), 0xFFFF);
  if (!m || *m != s.match_index || !f || *f != s.cd_from)
    return false;
  const size_t max = CountdownFrames();
  if (const auto own = CountdownRunsFrom(get("o"), max); own && own->size() > p.cd_own.size())
    p.cd_own = *own;
  if (slot == HostSlot() && !IsHost())
  {
    if (const auto rows = CountdownAgreedFrom(get("a"), max);
        rows && rows->size() > p.cd_agreed.size())
    {
      p.cd_agreed = *rows;
    }
  }
  return true;
}

// The host fixes every port's buttons for the frames every player still in the session has sent
// (a player who left: what it sent, then none); a joiner takes the host's list (under s.mutex).
void CountdownAgree()
{
  if (!s.cd_on)
    return;
  if (!IsHost())
  {
    if (const PeerView* hp = HostPeer(); hp && hp->cd_agreed.size() > s.cd_agreed.size())
      s.cd_agreed = hp->cd_agreed;
    return;
  }
  size_t n = s.cd_own.size();
  ForEachPeer([&](int slot, const PeerView& p) {
    if (!p.left && ((s.match_ports >> slot) & 1))
      n = std::min(n, p.cd_own.size());
  });
  while (s.cd_agreed.size() < n)
  {
    const size_t i = s.cd_agreed.size();
    std::array<u16, MAX_LOBBY_PLAYERS> row{};
    for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
    {
      if (!((s.match_ports >> port) & 1))
        continue;
      if (port == s.local_slot)
        row[port] = s.cd_own[i];
      else if (i < s.peers[port].cd_own.size())
        row[port] = s.peers[port].cd_own[i];
    }
    s.cd_agreed.push_back(row);
  }
}

// At the countdown's loop top before game frame fc + 1: this player's buttons now, for every
// frame up to fc + 1 + cd_ahead not sampled yet.
void CountdownSample(u32 fc)
{
  if (!s.cd_on || s.mode != Mode::Network)
    return;
  const u32 last = std::min(fc + 1 + s.cd_ahead, StartFrame() - 1);
  if (last < s.cd_from)
    return;
  const size_t want = last - s.cd_from + 1;
  if (s.cd_own.size() >= want)
    return;
  const u16 b = static_cast<u16>(SampleHold() & HOLD_BUTTONS);
  s.cd_own.resize(want, b);
}

// Waits on the host until the host's buttons for game frame `frame` are in. Went: they came, or
// a player left (the session ends at the next loop top). Paused: the emulation paused or is
// stopping; the loop top skips this pass and waits again on the next. NeverCame: CD_WAIT_MAX
// passed; the session ends.
enum class CountdownWaitResult { Went, Paused, NeverCame };

CountdownWaitResult CountdownWait(Core::System& system, u32 frame)
{
  if (!s.cd_on || frame < s.cd_from || frame >= StartFrame())
    return CountdownWaitResult::Went;
  const size_t need = frame - s.cd_from + 1;
  CountdownAgree();
  if (s.cd_agreed.size() >= need)
    return CountdownWaitResult::Went;
  const auto t0 = Clock::now();
  bool gone = false;
  // Each other player's datagrams both ways when the wait began, and its longest silence in it:
  // a long wait logs them (bug report #770), so the line says which way the buttons stalled.
  std::array<u64, MAX_LOBBY_PLAYERS> rx_gekko0{}, rx_other0{}, tx_gekko0{}, tx_other0{};
  std::array<double, MAX_LOBBY_PLAYERS> silent_ms{};
  ForEachPeer([&](int slot, const PeerView& p) {
    rx_gekko0[slot] = p.rx_gekko;
    rx_other0[slot] = p.rx_other;
    tx_gekko0[slot] = s_tx[slot].gekko;
    tx_other0[slot] = s_tx[slot].other;
  });
  const bool came = HostWait(
      system,
      [&] {
        CountdownAgree();
        if (s.cd_agreed.size() >= need)
          return true;
        // Everyone else left, or the host did: the session ends at the next loop top.
        if (s.peer_left || HostSlot() != s.barrier_host || (!IsHost() && !HostPeer()))
        {
          gone = true;
          return true;
        }
        const auto now = Clock::now();
        ForEachPeer([&](int slot, const PeerView& p) {
          if (p.last_packet != Clock::time_point{})
          {
            silent_ms[slot] = std::max(
                silent_ms[slot],
                std::chrono::duration<double, std::milli>(now - p.last_packet).count());
          }
        });
        if (const double waited = std::chrono::duration<double, std::milli>(now - t0).count();
            UnmarkDue(waited))
        {
          Unmark(fmt::format("waited {:.0f} ms for the countdown's buttons for game frame {}",
                             waited, frame));
        }
        if (s.gekko && s.gekko_started)
        {
          gekko_network_poll(s.gekko);
          NoteGekkoPoll();
        }
        SendCountdownInput();
        return false;
      },
      std::chrono::duration_cast<std::chrono::milliseconds>(CD_WAIT_MAX));
  const double ms = std::chrono::duration<double, std::milli>(Clock::now() - t0).count();
  BrawlOnline::GetEngine().ResetThrottleToNow();
  // HostWait also gives up when the CPU is not running (a pause, a harness memory read, a stop):
  // that is no reason to end the session, nor a wait on the network.
  const bool paused = !came && !CpuRunning(system) &&
                      ms < std::chrono::duration<double, std::milli>(CD_WAIT_MAX).count();
  if (!paused)
  {
    ++s.cd_waits;
    s.cd_wait_ms += ms;
    s.cd_wait_ms_max = std::max(s.cd_wait_ms_max, ms);
  }
  if ((!came && !paused) || ms >= 50)
  {
    // A long one: the frames each list reaches (the host fixes a frame once every player's own
    // buttons for it are in, so a host's own list ahead of the agreed one while ours is too means
    // ours do not reach it) and each player's datagrams in the wait.
    std::string detail;
    if (!paused && ms >= UNMARK_WAIT_MS)
    {
      const auto upto = [](size_t n) {
        return n == 0 ? std::string("none") : std::to_string(s.cd_from + n - 1);
      };
      detail = fmt::format("; agreed to frame {}, ours to {}", upto(s.cd_agreed.size()),
                           upto(s.cd_own.size()));
      const int host = HostSlot();
      ForEachPeer([&](int slot, const PeerView& p) {
        if (p.left)
          return;
        detail += fmt::format(
            "; P{} {}{}: its own to {}, nothing came for up to {:.0f} ms, from it {} GekkoNet "
            "datagrams and {} others, to it {} and {}, round trip {:.0f} ms",
            slot + 1, p.name, slot == host ? " (host)" : "", upto(p.cd_own.size()),
            silent_ms[slot], p.rx_gekko - rx_gekko0[slot], p.rx_other - rx_other0[slot],
            s_tx[slot].gekko.load() - tx_gekko0[slot], s_tx[slot].other.load() - tx_other0[slot],
            p.rtt_ms);
      });
    }
    INFO_LOG_FMT(BRAWLBACK, "gprb: countdown input for game frame {} waited {:.1f} ms{}{}", frame,
                 ms,
                 came ? (gone ? " (a player left)" : "") :
                        paused ? " (the emulation paused)" : " and never came",
                 detail);
  }
  return came ? CountdownWaitResult::Went :
                paused ? CountdownWaitResult::Paused : CountdownWaitResult::NeverCame;
}

// The countdown's buttons for game frame `frame` (0: the barrier's, before any live ones): every
// port reads as a connected controller of its player's type holding its barrier hold and, from
// cd_from, the buttons the host fixed for it (else neutral; ports nobody plays unplugged),
// identically on every machine, and nothing is rolled back.
PadSlots CountdownSlots(u32 frame = 0)
{
  PadSlots slots{};
  // An offline game's countdown took the players' whole pads, which its file has.
  if (s.mode == Mode::Playback && s.pb.offline && !s.pb.offline->countdown.empty())
  {
    const auto& rows = s.pb.offline->countdown;
    const u32 row = frame > OfflineMatch::COUNTDOWN_FROM ? frame - OfflineMatch::COUNTDOWN_FROM : 0;
    slots = rows[std::min<size_t>(row, rows.size() - 1)];
    for (u32 port = 0; port < 4; ++port)
      PeerData::SanitizePad(slots.data() + port * INPUT_SIZE);
    return slots;
  }
  const u32 ports = s.mode == Mode::SyncTest ? s.st_opts.ports : s.match_ports ? s.match_ports : 0x3u;
  for (u32 port = 0; port < 4; ++port)
  {
    u8* pad = slots.data() + port * INPUT_SIZE;
    if (!(ports & (1u << port)))
    {
      pad[0x38] = 0xFF;  // gfPadError NO_CONTROLLER
      continue;
    }
    const u16 hold = static_cast<u16>((s.holds_valid ? s.holds[port] & HOLD_BUTTONS : 0) |
                                      CountdownLive(frame, static_cast<int>(port)));
    for (u32 off : {0x0u, 0x4u})  // current buttons, and its copy (both big-endian u32)
    {
      pad[off + 2] = static_cast<u8>(hold >> 8);
      pad[off + 3] = static_cast<u8>(hold);
    }
    if (s.holds_valid)
      pad[Addr::PAD_TYPE_OFF] = static_cast<u8>((s.holds[port] & HOLD_TYPE_MASK) >> HOLD_TYPE_SHIFT);
  }
  return slots;
}

// The last countdown frame's live buttons stay held into the match up to holds_until, as the
// barrier's holds do (HoldsAfterCountdown): applied to a pass's input before it runs and is
// recorded, once the countdown is over (the start barrier), so every machine has them all.
void CountdownInputAfter(PadSlots* slots, s64 frame)
{
  if (!s.cd_on || !s.holds_valid || !s.holds_until || s.mode != Mode::Network ||
      static_cast<s64>(StartFrame()) + frame >= static_cast<s64>(s.holds_until))
  {
    return;
  }
  for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
  {
    if (!((s.match_ports >> port) & 1))
      continue;
    const u16 b = CountdownLive(StartFrame() - 1, port);
    u8* rec = slots->data() + port * INPUT_SIZE;
    for (u32 off : {0x0u, 0x4u})
    {
      rec[off + 2] |= static_cast<u8>(b >> 8);
      rec[off + 3] |= static_cast<u8>(b);
    }
  }
}

// Whether any live countdown button was pressed (the replay's version), and the presses as a log
// line: per port, the frames where its buttons changed.
bool CountdownInputPressed()
{
  for (const auto& row : s.cd_agreed)
  {
    for (const u16 b : row)
    {
      if (b & HOLD_BUTTONS)
        return true;
    }
  }
  return false;
}

std::string CountdownInputText()
{
  std::string out;
  for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
  {
    if (!((s.match_ports >> port) & 1))
      continue;
    std::string changes;
    u16 prev = 0;
    for (size_t i = 0; i < s.cd_agreed.size(); ++i)
    {
      const u16 b = s.cd_agreed[i][port];
      if (b != prev)
        changes += fmt::format(" {:#06x}@{}", b, s.cd_from + i);
      prev = b;
    }
    out += fmt::format("{}P{}{}", out.empty() ? "" : ", ", port + 1,
                       changes.empty() ? std::string(" none") : changes);
  }
  return out;
}

// Pass log / replay format (little-endian host order): a header
//   u32 'GPRH', u8 game_frame[0x18], u32 rng[3], u32 serial
// then per GekkoNet update with at least one advance
//   u32 'GPRU', i32 load_back, u8 initial_save, u8 adv_count, then adv_count times
//   i32 frame, u8 save_after, u8 slots[0x100]
constexpr u32 PASS_LOG_HEADER = 0x48525047;  // "GPRH"
constexpr u32 PASS_LOG_UPDATE = 0x55525047;  // "GPRU"

void PassLogOpen(Core::System& system)
{
  static const char* path = std::getenv("PPR_GPRB_PASS_LOG");
  // Network sessions and sync tests (not replays): a sync test's passes replay the same way.
  if (!path || (s.mode != Mode::Network && s.mode != Mode::SyncTest) ||
      (s.mode == Mode::SyncTest && !s.st_opts.replay_path.empty()))
  {
    return;
  }
  const std::string role = s.mode == Mode::SyncTest ? "synctest" :
                           IsHost()                 ? "host" :
                           s.ported                 ? fmt::format("p{}", s.local_slot + 1) :
                                                      "join";
  s.pass_log = std::fopen(fmt::format("{}.{}.m{}", path, role, s.match_index).c_str(), "wb");
  if (!s.pass_log)
    return;
  const SyncBlock b = ReadSyncBlock(system);
  std::fwrite(&PASS_LOG_HEADER, 4, 1, s.pass_log);
  std::fwrite(b.game_frame.data(), 1, b.game_frame.size(), s.pass_log);
  std::fwrite(b.rng.data(), 4, 3, s.pass_log);
  std::fwrite(&b.serial, 4, 1, s.pass_log);
}

void PassLogWrite()
{
  if (!s.pass_log || s.ops.adv_count <= 0)
    return;
  const s32 load_back = s.last_load_back;
  const u8 initial = s.last_initial_save ? 1 : 0;
  const u8 n = static_cast<u8>(s.ops.adv_count);
  std::fwrite(&PASS_LOG_UPDATE, 4, 1, s.pass_log);
  std::fwrite(&load_back, 4, 1, s.pass_log);
  std::fwrite(&initial, 1, 1, s.pass_log);
  std::fwrite(&n, 1, 1, s.pass_log);
  for (int i = 0; i < s.ops.adv_count; ++i)
  {
    const s32 frame = s.ops.adv_frame[i];
    const u8 save = s.ops.save_after[i] ? 1 : 0;
    std::fwrite(&frame, 4, 1, s.pass_log);
    std::fwrite(&save, 1, 1, s.pass_log);
    std::fwrite(s.ops.slots[i].data(), 1, s.ops.slots[i].size(), s.pass_log);
  }
}

void PassLogClose()
{
  if (s.pass_log)
    std::fclose(s.pass_log);
  s.pass_log = nullptr;
  if (s.replay)
    std::fclose(s.replay);
  s.replay = nullptr;
}

// Replay: the next recorded update. The first call also applies the header's RNG and frame
// counters (the recording session's values at its start barrier).
bool ReplayNextUpdate(Core::System& system)
{
  s.ops.Clear();
  if (!s.replay_started)
  {
    s.replay_started = true;
    u32 magic = 0;
    SyncBlock b;
    if (std::fread(&magic, 4, 1, s.replay) != 1 || magic != PASS_LOG_HEADER ||
        std::fread(b.game_frame.data(), 1, b.game_frame.size(), s.replay) != b.game_frame.size() ||
        std::fread(b.rng.data(), 4, 3, s.replay) != 3 || std::fread(&b.serial, 4, 1, s.replay) != 1)
    {
      return false;
    }
    const Guest g(system.GetMemory());
    b.app_counter = g.Ptr32(Addr::APPLICATION_PTR) ?
                        g.U32(*g.Ptr32(Addr::APPLICATION_PTR) + Addr::APP_FRAME_COUNTER_OFF).value_or(0) :
                        0;
    WriteSyncBlock(system, b);
  }
  u32 magic = 0;
  s32 load_back = 0;
  u8 initial = 0, n = 0;
  if (std::fread(&magic, 4, 1, s.replay) != 1 || magic != PASS_LOG_UPDATE ||
      std::fread(&load_back, 4, 1, s.replay) != 1 || std::fread(&initial, 1, 1, s.replay) != 1 ||
      std::fread(&n, 1, 1, s.replay) != 1 || n > MAX_ADVANCE)
  {
    return false;
  }
  for (int i = 0; i < n; ++i)
  {
    s32 frame = 0;
    u8 save = 0;
    if (std::fread(&frame, 4, 1, s.replay) != 1 || std::fread(&save, 1, 1, s.replay) != 1 ||
        std::fread(s.ops.slots[i].data(), 1, s.ops.slots[i].size(), s.replay) != s.ops.slots[i].size())
    {
      return false;
    }
    s.ops.adv_frame[i] = frame;
    s.ops.save_after[i] = save != 0;
  }
  auto& rbm = BrawlOnline::GetEngine();
  if (load_back > 0)
  {
    if (load_back < rbm.RingCount())
    {
      BeginBurst(system);
      LoadForRollback(system, load_back);
      ++s.rollbacks;
      s.max_rollback = std::max<u64>(s.max_rollback, static_cast<u64>(load_back));
    }
    else
    {
      WARN_LOG_FMT(BRAWLBACK, "gprb replay: cannot roll back {} frames (ring {})", load_back,
                   rbm.RingCount());
    }
  }
  if (initial)
    rbm.SaveFrame(BrawlOnline::Engine::NO_TAG);
  s.ops.adv_count = n;
  if (n > 1)
    s.frames_resimulated += static_cast<u64>(n - 1);
  if (n > 0)
    s.current_frame = s.ops.adv_frame[n - 1];
  return true;
}

// Playback's keyframes hold what a rollback restores: the region set, without its excluded
// bytes (the game<->Dolphin mailbox and LOCAL, which Dolphin writes, and the set's own excludes).
void PreparePlaybackKeyframes(Core::System& system)
{
  s.pb_keys->Clear();
  s.snd_at_key.clear();
  s.song_at_key.clear();
  RegionSetSpec spec;
  if (auto err = LoadRegionSet(s.net_opts.region_set, &spec))
  {
    WARN_LOG_FMT(BRAWLBACK, "replay: no seeking ({})", *err);
    return;
  }
  const Guest g(system.GetMemory());
  std::vector<std::pair<u32, u32>> ranges;
  for (const auto& r : ResolveRegionSet(g, spec))
    ranges.emplace_back(r.addr, r.size);
  std::vector<std::pair<u32, u32>> holes;
  for (const auto& r : spec.exclude)
    holes.emplace_back(r.addr, r.size);
  if (const auto mb = BrawlOnline::GetEngine().MailboxRegion())
    holes.emplace_back(mb->phys_start | 0x80000000u, mb->phys_end - mb->phys_start);
  for (const auto& [hole, hole_size] : holes)
  {
    std::vector<std::pair<u32, u32>> out;
    for (const auto& [addr, size] : ranges)
    {
      const u64 a = addr, e = u64(addr) + size, h = hole, he = u64(hole) + hole_size;
      if (he <= a || h >= e)
      {
        out.emplace_back(addr, size);
        continue;
      }
      if (h > a)
        out.emplace_back(addr, static_cast<u32>(h - a));
      if (he < e)
        out.emplace_back(static_cast<u32>(he), static_cast<u32>(e - he));
    }
    ranges = std::move(out);
  }
  u64 bytes = 0;
  for (const auto& [a, size] : ranges)
    bytes += size;
  INFO_LOG_FMT(BRAWLBACK, "replay: keyframes hold {} ranges, {} bytes", ranges.size(), bytes);
  s.pb_keys->Reset(std::move(ranges));
}

// The frame-end present for the game starting (Engine::SetFrameEndPresent): every live game, and
// a replay of Replay::SIM_VERSION_FRAME_END or later; an older replay plays as it was recorded.
// PPR_GPRB_FRAME_END=0 (A/B runs, never in a release): the old way, =1 on for every replay. It changes the simulation
// (Engine::FlushGpuAtLoopTop), so every player of a game must set it alike.
bool FrameEndPresent()
{
  // PPR_GPRB_FRAME_END=1 (tests): on for every replay too, an older one included.
  static const int forced = [] {
    const char* e = std::getenv("PPR_GPRB_FRAME_END");
    return e && *e == '0' ? 0 : e && *e == '1' ? 1 : -1;
  }();
  if (forced >= 0)
    return forced == 1;
  return s.mode != Mode::Playback || Replay::SimVersionFrameEnd(s.pb.sim);
}

void StartRunning(Core::System& system)
{
  // Before the first frame: GPUDeterminismMode "auto" turns the deterministic GPU thread on for
  // the session; the menus run without it. A network session's base snapshot came before this
  // (InitialSave at the start barrier), with the GPU thread possibly behind: gp-v29 leaves the
  // frame buffer's slots, which it left waiting for a draw done, out of the set.
  system.GetFifo().SetRollbackSessionDeterminism(true);
  BrawlOnline::GetEngine().SetPresentPacing(true);
  s.frame_end = FrameEndPresent();
  BrawlOnline::GetEngine().SetFrameEndPresent(s.frame_end);
  INFO_LOG_FMT(BRAWLBACK, "gprb: frame-end present: {}",
               s.frame_end ? "on" :
               s.mode == Mode::Playback ? fmt::format("off (a replay of version {})", s.pb.sim) :
                                          std::string("off (PPR_GPRB_FRAME_END=0)"));
  if (s.mode == Mode::Network)
  {
    BrawlOnline::GetEngine().SetPacedSleepLead(RerunInSleep() ? &PacedSleepLead : nullptr);
    INFO_LOG_FMT(BRAWLBACK, "gprb: rollbacks run in the throttle's sleep: {}",
                 RerunInSleep() ? "on" : "off (PPR_GPRB_RERUN_IN_SLEEP=0)");
  }
  // The local controllers are read on the throttle's schedule (bug report #70).
  SetHostPadsScheduled(s.mode == Mode::Network);
  ResetRunStats();
  // PPR_GPRB_NO_FRAME_COST=1: no frame cost profile (to measure what it costs).
  static const bool no_frame_cost = std::getenv("PPR_GPRB_NO_FRAME_COST") != nullptr;
  Rollback::FrameProfile::SetEnabled(!no_frame_cost);
  PassLogOpen(system);
  if (s.mode == Mode::SyncTest && !s.st_opts.replay_path.empty())
  {
    s.replay = std::fopen(s.st_opts.replay_path.c_str(), "rb");
    s.replay_started = false;
    if (!s.replay)
      ERROR_LOG_FMT(BRAWLBACK, "gprb replay: cannot open {}", s.st_opts.replay_path);
  }
  if (s.ops_prefetched)
  {
    s.ops = s.prefetched_ops;
    if (s.ops.adv_count > 0)
      s.current_frame = s.ops.adv_frame[s.ops.adv_count - 1];
  }
  s.phase = Phase::Running;
  s.frames = 0;
  if (s.mode == Mode::Network)
  {
    // The loop watch (WatchLoop) from here: this is the game's thread.
    LoopWatch::MarkGameThread();
    s.watch_moved_ns.store(SteadyNs(), std::memory_order_relaxed);
    s.watch_armed.store(true);
    s_rollback_ema = 0;
    s_health_rollback.store(0, std::memory_order_relaxed);
    s_health_ping.store(-1, std::memory_order_relaxed);
    s_health_running.store(true, std::memory_order_relaxed);
  }
  INFO_LOG_FMT(BRAWLBACK, "gprb: session running ({}; dual core {}, deterministic GPU thread {})",
               s.mode == Mode::SyncTest ? "sync test" :
               !s.ported ? std::string(IsHost() ? "host" : "joiner") :
                                          fmt::format("{} P{} of {} players", IsHost() ? "host" : "joiner",
                                                      s.local_slot + 1, s.num_players),
               system.IsDualCoreMode(),
               system.GetFifo().UseDeterministicGPUThread());
  if (system.IsDualCoreMode() && !system.GetFifo().UseDeterministicGPUThread())
  {
    ERROR_LOG_FMT(BRAWLBACK, "gprb: dual core without the deterministic GPU thread (GPUDeterminismMode "
                             "\"{}\"): rollbacks can desync the GPU FIFO and hang. Use fake-completion.",
                  Config::Get(Config::MAIN_GPU_DETERMINISM_MODE));
  }
}

// 3-4 player matches, at the loop top of every pass (first runs and resimulations), before the
// frame's game logic: the ports whose input carries the gone marker (GekkoNet's input for a player
// who left, from the frame the remaining peers agreed on) get a neutral controller, and the game's
// gone flags (SESSION + GONE_FLAG_OFFSET, inside the region set) say which ports are gone in
// this frame. Every peer computes them from the same confirmed input, so they agree; a rollback
// that moves the agreed frame resimulates the frames in between with the corrected flags.
void WriteGoneFlags(Core::System& system, PadSlots* slots, s64 frame)
{
  std::array<u8, MAX_LOBBY_PLAYERS> gone{};
  for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
  {
    if (!(s.match_ports & (1u << port)) || port == s.local_slot)
      continue;
    gone[port] = PeerData::TakeGoneMarker(slots->data() + port * INPUT_SIZE) ? 1 : 0;
    PeerView& p = s.peers[port];
    if (gone[port] && (p.gone_frame < 0 || frame < p.gone_frame))
    {
      // TakeGoneMarker turns the pad neutral and writes a separate flag into the game.
      // From here on the pads alone cannot tell us what a correction would change.
      s.check_inputs = false;
      p.gone_frame = frame;
      INFO_LOG_FMT(BRAWLBACK, "gprb: P{} gone from session frame {} (game frame {})", port + 1,
                   frame, frame + StartFrame());
    }
    else if (!gone[port] && p.gone_frame >= 0 && frame >= p.gone_frame)
    {
      // GekkoNet raised the agreed frame (a peer held more of its input): rolled back and
      // simulated again with its real input.
      INFO_LOG_FMT(BRAWLBACK, "gprb: P{} plays at session frame {} after all (was gone from {})",
                   port + 1, frame, p.gone_frame);
      p.gone_frame = -1;
    }
  }
  if (s.gone_addr)
    system.GetMemory().CopyToEmu(s.gone_addr, gone.data(), gone.size());
  s.gone_written = gone;
}

// ---- Playback controls (docs/design/replays.md §6.4) ----

// A keyframe every KEYFRAME_EVERY frames (5 s; Slippi's are 15 s apart), and while a seek runs to
// its target, every DENSE_EVERY frames of the last KEYFRAME_EVERY before it, so stepping back
// from there is quick.
constexpr s64 KEYFRAME_EVERY = 300;
constexpr s64 DENSE_EVERY = 60;

// A live preview's pick (SetPreviewFighter), taken at the next loop top:
// PREVIEW_PICKED | port << 16 | kind << 8 | costume (0: none).
constexpr u32 PREVIEW_PICKED = 0x80000000;
std::atomic<u32> s_preview_pick{0};

// The index of the file's inputs frame `pb.next` runs: past the last, a live preview's go on again
// from its loop_from (ArmPlayback's `preview_loop`).
size_t PadIndex(const State::Playback& pb)
{
  const size_t n = pb.file->pads.size();
  if (pb.loop_from < 0 || pb.next < n)
    return pb.next;
  const size_t from = static_cast<size_t>(pb.loop_from);
  return from + (pb.next - from) % (n - from);
}

// A live preview's walk (docs/design/skins.md §3.5): P1's stick, steered by where the fighter is,
// so it walks left about WALK_SPAN from where it stood and back there, then turns to face left
// again, for as long as it is watched. A tape played over and over (the video preview's) drifts a
// few units each time (the turn on the way back costs some), and walked off the stage within a
// minute. The other ports keep the file's inputs (their gone marker).
constexpr float WALK_SPAN = 60.0f;
struct PreviewWalk
{
  enum class Step
  {
    Settle,     // waiting for the fighter to stand (the match's start, a swap)
    StandHome,
    Left,
    StandAway,
    Right,
    StandBack,
    Turn,
  };
  Step step = Step::Settle;
  int frames = 0;  // in this step
  float home = 0;
};
PreviewWalk s_walk;
// SetPreviewStill: the walk's steps go on (a swap waits for its stand) with the stick at rest but
// for a turn at home (the fighter starts on the right facing left, its back half to the camera).
std::atomic<bool> s_preview_still{false};

s8 PreviewStick(const Guest& g)
{
  using Step = PreviewWalk::Step;
  auto& w = s_walk;
  const auto f = ReadFighterFields(g)[0];
  const float x = std::bit_cast<float>(f[3]);
  const bool standing_by = f[0] < 4 && std::isfinite(x);
  if (!standing_by)
  {
    w = {};
    return 0;
  }
  const auto next = [&](Step step) {
    w.step = step;
    w.frames = 0;
  };
  // A walk's stick tilts a little more each frame, as a thumb does: all at once is a dash.
  const auto walk = [&](int dir) { return static_cast<s8>(dir * std::min(0x50, (w.frames + 1) * 0x10)); };
  ++w.frames;
  switch (w.step)
  {
  case Step::Settle:
    // Standing (status 0, Wait) for a moment: home is here.
    if (f[5] != 0)
      w.frames = 0;
    else if (w.frames >= 20)
    {
      w.home = x;
      next(Step::StandHome);
    }
    return 0;
  case Step::StandHome:
    if (w.frames >= 40)
      next(Step::Left);
    return 0;
  case Step::Left:
    if (x <= w.home - WALK_SPAN || w.frames > 150)
    {
      next(Step::StandAway);
      return 0;
    }
    return walk(-1);
  case Step::StandAway:
    if (w.frames >= 30)
      next(Step::Right);
    return 0;
  case Step::Right:
    if (x >= w.home || w.frames > 200)
    {
      next(Step::StandBack);
      return 0;
    }
    return walk(1);
  case Step::StandBack:
    if (w.frames >= 25)
      next(Step::Turn);
    return 0;
  case Step::Turn:
    // A short light tap turns it around without a step.
    if (w.frames > 3)
      next(Step::StandHome);
    return -0x30;
  }
  return 0;
}

// A live preview's frames before its first shown one that run at the console's speed: after the
// unseen frames, and after unthrottled ones (late frames are skipped on their way to the screen),
// the stage and the fighters are black for some 16 frames, the HUD alone drawn.
constexpr s64 PREVIEW_DRAWN_BEFORE = 30;

// A live preview (its loop_from set) at frame f, at the loop top: the launcher starts its Dolphin
// unthrottled, so the boot, the countdown and the unseen frames go by as fast as the PC runs them;
// PREVIEW_DRAWN_BEFORE frames before the loop's first frame it goes to the console's speed, and at
// that frame its picture starts (PreviewShown, Dolphin's LiveView).
// A swap (PreviewSwapStart) shows the new fighter once it has stood this many frames past the
// walk's Settle (the camera on it again), plus PREVIEW_DRAWN_BEFORE at the console's speed; at most
// PREVIEW_SWAP_LIMIT frames unthrottled (a fighter that never stands).
constexpr s64 PREVIEW_SWAP_SETTLE = 20;
constexpr s64 PREVIEW_SWAP_LIMIT = 600;

// A pick while the picture shows, at frame f: the game takes the fighter out and puts the new one
// in at the match's start (about 25 frames with no fighter, the camera pulling back to the stage
// and in again: a jump). The picture is held (LiveView::SetHeld) and the match runs unthrottled
// until the new fighter stands and the camera is on it, then PREVIEW_DRAWN_BEFORE frames at the
// console's speed, and the picture goes on from there: a cut from the old fighter to the new.
void PreviewSwapStart(State::Playback& pb, s64 f)
{
  pb.preview_swap = 1;
  pb.preview_swap_at = f;
  LiveView::SetHeld(true);
  if (Config::Get(Config::MAIN_EMULATION_SPEED) != 0.0f)
    Config::SetCurrent(Config::MAIN_EMULATION_SPEED, 0.0f);
}

void PreviewLoopTop(State::Playback& pb, s64 first, s64 f)
{
  if (pb.preview_shown)
  {
    using Step = PreviewWalk::Step;
    const bool stood = s_walk.step != Step::Settle &&
                       (s_walk.step != Step::StandHome || s_walk.frames >= PREVIEW_SWAP_SETTLE);
    if (pb.preview_swap == 1 && (stood || f - pb.preview_swap_at > PREVIEW_SWAP_LIMIT))
    {
      pb.preview_swap = 2;
      Config::SetCurrent(Config::MAIN_EMULATION_SPEED, 1.0f);
      BrawlOnline::GetEngine().ResetThrottleToNow();
    }
    if (pb.preview_swap == 2 && ++pb.preview_swap_paced >= PREVIEW_DRAWN_BEFORE)
    {
      INFO_LOG_FMT(BRAWLBACK, "replay: preview swap shown after {} frames", f - pb.preview_swap_at);
      pb.preview_swap = 0;
      pb.preview_swap_paced = 0;
      LiveView::SetHeld(false);
    }
    return;
  }
  if (!pb.preview_paced && f >= first + pb.loop_from - PREVIEW_DRAWN_BEFORE)
  {
    pb.preview_paced = true;
    if (Config::Get(Config::MAIN_EMULATION_SPEED) != 1.0f)
      Config::SetCurrent(Config::MAIN_EMULATION_SPEED, 1.0f);
    BrawlOnline::GetEngine().ResetThrottleToNow();
  }
  if (f >= first + pb.loop_from)
  {
    pb.preview_shown = true;
    INFO_LOG_FMT(BRAWLBACK, "replay: preview shown from frame {}", f);
  }
}

// The pick written into the match's setup (gmPlayerInitData: +0x00 the kind, +0x05 the costume,
// +0x06 cleared as P+'s switcher does); the game swaps the fighter from there.
void WritePreviewFighter(Core::System& system, u32 pick)
{
  const u32 port = (pick >> 16) & 3;
  const u8 kind = static_cast<u8>(pick >> 8);
  const u8 costume[2] = {static_cast<u8>(pick), 0};
  const auto mm = ModeMeleeAddr(Guest(system.GetMemory()));
  if (!mm)
    return;
  const u32 player = *mm + MM_PLAYERS + port * MM_PLAYER_SIZE;
  system.GetMemory().CopyToEmu(player, &kind, 1);
  system.GetMemory().CopyToEmu(player + 5, costume, 2);
  s_walk = {};
  INFO_LOG_FMT(BRAWLBACK, "replay: preview P{} now kind {:#x}, costume {}", port + 1, kind, costume[0]);
}

// Spectating (docs/design/spectating.md §6.2): the live edge is the newest frame less 3 s. Live
// play keeps 2-4 s of frames by nudging the speed 2 %; out of frames, it holds ("Buffering") until
// 2 s are there again. Catching up to the edge shows one frame in 15, so the game visibly runs.
constexpr s64 LIVE_BUFFER = 180;
constexpr s64 LIVE_LOW = 120;
constexpr s64 LIVE_HIGH = 240;
constexpr s64 LIVE_NEAR = 60;
constexpr s64 CATCH_UP_SHOW_EVERY = 15;
// A highlight's fast-forward (SetPlaybackClip) shows one frame in 30: about 20 a second at the
// ~650 frames a second it runs.
constexpr s64 CLIP_SHOW_EVERY = 30;

// Whether a playback runs frame f unseen (a resimulation pass): before its fast-forward's end
// (pb.ff_until), and not one of the frames a catch-up, a highlight's fast-forward or a long seek
// shows on the way.
bool PlaybackFrameUnseen(s64 f)
{
  return f < s.pb.ff_until && !(s.pb.live && f % CATCH_UP_SHOW_EVERY == 0) &&
         !((s.pb.clip_ff || s.pb.seek_ff) && f % CLIP_SHOW_EVERY == 0);
}

// The file's last frame (a live one's grows).
s64 PlaybackLast()
{
  return static_cast<s64>(s.pb.file->first_frame + s.pb.file->pads.size()) - 1;
}

// The frame on screen (the last one run; the file's last while the game's ending plays after it).
s64 PlaybackShown()
{
  const s64 shown = static_cast<s64>(s.pb.file->first_frame + s.pb.next) - 1;
  return s.pb.loop_from < 0 ? std::min(shown, PlaybackLast()) : shown;
}

// Whether a playback about to hold at the file's end first runs frame `f`, past the last recorded
// one: the recording stops 18 frames after the game set (END_AFTER_GAME_SET), as "GAME!" starts,
// so held there the end was a freeze in mid-animation (board card, 2026-12-30). The game plays its
// ending on without inputs and holds as it is over, before the match scene goes. Not after a quit,
// a disconnect or a cut game (nothing ends on screen), nor for a clip that ends with the file (a
// highlight's, clip mode's, a render's: its last frame is where it stops).
bool PlaybackPlaysEnding(const Guest& g, s64 f)
{
  const auto& pb = s.pb;
  const s64 last = PlaybackLast();
  return f > last && pb.hold_at_end && !pb.at_end && pb.loop_from < 0 && !pb.clip_record &&
         (pb.clip_end < 0 || pb.clip_end < last) && (pb.stop_end < 0 || pb.stop_end < last) &&
         s.game_set_frame >= 0 && !s.game_set_quit && f <= s.game_set_frame + ENDING_FRAMES &&
         !GameSetEndingOver(g);
}

// Whether the whole game is there: always for a replay, once its ENDG came for a live one.
bool PlaybackComplete()
{
  return !s.pb.live || s.pb.cut || !s.pb.file->endg.empty();
}

s64 LiveEdge()
{
  const s64 last = PlaybackLast();
  return PlaybackComplete() ? last :
                              std::max<s64>(last - LIVE_BUFFER, s.pb.file->first_frame);
}

// Whether a live playback waits for frames before frame `f`: out of frames it holds until
// LIVE_LOW are there (or the game's end came).
bool LiveWaiting(s64 f)
{
  auto& pb = s.pb;
  if (!pb.live || PlaybackComplete())
  {
    pb.buffering = false;
    return false;
  }
  const s64 last = PlaybackLast();
  if (f > last)
    pb.buffering = true;
  else if (pb.buffering && last - f >= LIVE_LOW)
    pb.buffering = false;
  return pb.buffering;
}

// At a live playback's loop top, before frame `f`: the catch-up follows the moving edge and ends
// there (or when paused), fast-forward stops there, and live play nudges its speed to keep the
// buffer.
void LiveLoopTop(s64 f)
{
  auto& pb = s.pb;
  const s64 edge = LiveEdge();
  if (pb.catch_up)
  {
    if (f >= edge || pb.paused)
    {
      pb.catch_up = false;
      pb.ff_until = -1;
      if (f >= edge)
      {
        INFO_LOG_FMT(BRAWLBACK, "replay: live at frame {} ({:.1f}x while catching up)", f,
                     pb.catch_rate);
        OSD::AddMessage("Live", OSD::Duration::SHORT);
      }
    }
    else
    {
      pb.ff_until = edge;
      const auto now = Clock::now();
      if (pb.catch_frames++ == 0)
      {
        pb.catch_since = now;
        pb.catch_from = f;
      }
      const double secs = std::chrono::duration<double>(now - pb.catch_since).count();
      if (secs >= 1.0)
        pb.catch_rate = static_cast<double>(pb.catch_frames) / (secs * 60.0);
    }
  }
  if (pb.speed > 1.0 && f >= edge && !PlaybackComplete())
  {
    pb.speed = 1.0;
    OSD::AddMessage("Live", OSD::Duration::SHORT);
  }
  pb.nudge = 1.0;
  if (!PlaybackComplete() && !pb.paused && !pb.catch_up && f >= edge - LIVE_NEAR)
  {
    const s64 buffer = PlaybackLast() - f;
    pb.nudge = buffer > LIVE_HIGH ? 1.02 : buffer < LIVE_LOW ? 0.98 : 1.0;
  }
}

// Starts a seek to s.pb.seek_to (under s.mutex, at the loop top): the newest keyframe at or before
// it is put back, unless the target is ahead with no keyframe in between, and the frames up to the
// target run unpresented. Paused, the target frame is run and shown, then it pauses again.
void PlaybackSeek(Core::System& system)
{
  auto& pb = s.pb;
  const auto& file = *pb.file;
  const s64 first = file.first_frame;
  const s64 last = first + static_cast<s64>(file.pads.size()) - 1;
  const s64 target = std::clamp(pb.seek_to, first, last);
  pb.seek_to = -1;
  pb.at_end = false;
  // A seek within a highlight (its start, as a star's click, or back a little while it plays)
  // pauses at its end again; anywhere else on the bar leaves it for the replay, which plays on
  // through its end (board card 2026-12-18: after a star had been clicked, a seek back to before
  // it paused at its end again, which looked like every highlight's end pausing unasked).
  pb.clip_armed = pb.clip_end >= 0 && target >= pb.clip_start && target <= pb.clip_end;
  pb.stop_armed = pb.stop_end >= 0 && target <= pb.stop_end;
  const s64 next = first + static_cast<s64>(pb.next);
  const auto key = s.pb_keys->AtOrBefore(target);
  const Core::CPUThreadGuard guard(system);
  // The sound system is not in the keyframes (nor in what a rollback restores): what plays now
  // plays on after one is put back.
  const auto playing = AllocatedSounds(guard);
  if (target >= next && (!key || *key <= next))
  {
    pb.ff_until = target;  // straight on
    // (A short one, as a jump's 5 s, runs unseen: about half a second.)
    pb.seek_ff = !pb.live && target - next > KEYFRAME_EVERY;
  }
  else if (key && s.pb_keys->Restore(system, *key))
  {
    pb.next = static_cast<size_t>(*key - first);
    pb.ff_until = target;
    pb.seek_ff = false;  // at most KEYFRAME_EVERY frames from the keyframe
    // What the session keeps about frames that ran: as if they had not yet.
    s.current_frame = *key - 1;
    s.game_set_frame = -1;
    s.game_set_quit = false;
    s.game_set_final = false;
    // A sudden death is found again from the keyframe's state (its tie, then its stage).
    s.sd_tie_frame = -1;
    s.sd_clear_frame = -1;
    s.sd_stage = 0;
    s.timeout_decided_frame = -1;
    s.snd_max_frame = *key - 1;
    for (auto& v : s.snd_played)
      v.clear();
    s.snd_tag.fill(-1);
    s.snd_remaining.clear();
    s.snd_to_stop.clear();
    // The sounds playing now that were not when the keyframe was taken are stopped (at the next
    // loop top, as a mispredicted run's). The game state put back does not hold them, so the game
    // would never stop them: a fighter's off-screen magnifier sound, a loop, went on for the rest
    // of the replay after a seek back to before it started (bug report #225), or after a jump
    // ahead to after it ended. Sounds that were playing then too are its own and play on.
    if (const auto at = s.snd_at_key.find(*key); at != s.snd_at_key.end())
    {
      for (const auto& p : playing)
      {
        const auto gen = s.snd_gen.find(p.first);
        if (gen != s.snd_gen.end() &&
            std::find(at->second.begin(), at->second.end(), p) == at->second.end())
        {
          s.snd_to_stop.push_back({p.second, p.first, 0, gen->second});
        }
      }
    }
    // The item tunes go back with the game state, as in a rollback; the frame that "ran last" is
    // the one before the keyframe, so the next loop top settles them.
    for (auto& t : s.tunes)
      t.frame = -1;
    if (const auto at = s.tunes_at_key.find(*key); at != s.tunes_at_key.end())
    {
      // (A tune playing now that is another than the one then can have the same sound object and
      // id, which the check above takes for the same sound.)
      StopOtherTunes(system, at->second);
      RestoreTunes(system, at->second);
    }
    // The song plays on through a seek, but once the match is over the game has stopped it, and
    // nothing in the state put back starts it again: back from the end, the rest of the replay had
    // no music (bug report #1124). Started again at the next loop top, from its beginning.
    const auto song = s.song_at_key.find(*key);
    s.song_to_start = song != s.song_at_key.end() ? song->second : 0xFFFFFFFF;
    s.snd_frame = *key - 1;
    s.queued_save = {};
    INFO_LOG_FMT(BRAWLBACK, "replay: seek to frame {}: keyframe {}, {} frames to run", target, *key,
                 target - *key);
  }
  else
  {
    WARN_LOG_FMT(BRAWLBACK, "replay: cannot seek to frame {} (no keyframe at or before it)", target);
    return;
  }
  if (pb.paused)
    pb.step = std::max(pb.step, 1);
}

// ItemMarksDiffer: back to the first frame, with or without the Dragoon, and unseen to where
// playback was going. The keyframes taken so far are of the other match.
void RestartWithItemMarks(Core::System& system)
{
  auto& pb = s.pb;
  pb.marks_restart = false;
  const s64 first = pb.file->first_frame;
  const s64 target = std::max({first + static_cast<s64>(pb.next) - 1, pb.ff_until, pb.seek_to});
  const bool clip_armed = pb.clip_armed, stop_armed = pb.stop_armed;
  pb.seek_to = first;
  PlaybackSeek(system);
  pb.clip_armed = clip_armed;
  pb.stop_armed = stop_armed;
  const Guest g(system.GetMemory());
  if (const auto it = g.Ptr32(ITEM_MANAGER_PTR))
  {
    if (pb.marks_without)
    {
      pb.dragoon_flags = g.U32(*it + IT_DRAGOON_FLAGS).value_or(0);
      pb.dragoon_time = g.U32(*it + IT_DRAGOON_TIME).value_or(0);
    }
    WriteU32(system, *it + IT_DRAGOON_FLAGS, pb.marks_without ? 0 : pb.dragoon_flags);
    WriteU32(system, *it + IT_DRAGOON_TIME, pb.marks_without ? 0 : pb.dragoon_time);
  }
  PreparePlaybackKeyframes(system);
  pb.ff_until = target;
  pb.seek_ff = true;
  INFO_LOG_FMT(BRAWLBACK, "replay: differs from the recording from frame {}: played again {} the Dragoon "
                          "(the file is from before it said whether the last match had it)",
               pb.marks_frame, pb.marks_without ? "without" : "with");
}

// A clip of such a file rendered to video: its frames cannot be taken back once recorded, so they
// run unseen first, up to its last. True when the loop top is to be looked at again.
bool CheckItemMarks(Core::System& system, s64 f)
{
  auto& pb = s.pb;
  if (pb.marks_check_to >= 0)
  {
    if (f < pb.marks_check_to)
      return false;
    pb.marks_checked = pb.clip_end;
    pb.marks_check_to = -1;
    pb.seek_to = pb.clip_start;
    // (The picture is still the last one of the check until the clip's first frames are drawn.)
    pb.clip_lead = std::clamp<s64>(pb.clip_end - pb.clip_start, 0, 2);
    return true;
  }
  if (!pb.marks_unknown || !pb.clip_record || pb.clip_recording || pb.clip_end < 0 ||
      pb.clip_end <= pb.marks_checked || f < pb.clip_start || f < pb.ff_until)
  {
    return false;
  }
  // (The file's last frame is not run: the match may end, or the game crash, in it.)
  const s64 to = std::min(pb.clip_end, PlaybackLast());
  if (f >= to)
    return false;
  pb.marks_check_to = to;
  pb.ff_until = to;
  pb.seek_ff = true;
  return false;
}

enum class PlaybackStep
{
  Run,   // s.ops holds the next frame
  Wait,  // paused: spin this pass (the emulation is stopping or pausing)
  End,   // the last frame has run
};

// A clip rendered to video (SetPlaybackClip's `record`): its segment ends here, in emulated time
// (the frames presented up to now are its last).
void EndClipSegment(Core::System& system)
{
  if (!s.pb.clip_recording)
    return;
  s.pb.clip_recording = false;
  Gprb::Clip::MarkSegmentEnd(BrawlOnline::GetEngine().GetTicks());
}

PlaybackStep PlaybackLoopTopControls(Core::System& system)
{
  auto& pb = s.pb;
  const auto& file = *pb.file;
  const s64 first = file.first_frame;
  for (;;)
  {
    // Stopped while paused, held at the end or waiting for frames: OnLoopTop ends it.
    if (pb.stopped)
      return PlaybackStep::Wait;
    if (pb.marks_restart)
      RestartWithItemMarks(system);
    if (pb.seek_to >= 0)
      PlaybackSeek(system);
    // A live file grows while this waits.
    const s64 last = PlaybackLast();
    const s64 f = first + static_cast<s64>(pb.next);
    if (CheckItemMarks(system, f))
      continue;
    if (pb.live)
      LiveLoopTop(f);
    // Muted while the spectator's first catch-up runs (the user, 2026-10-14), and through the
    // fast-forward of a seek or jump made during it (a click on the bar stops the catch-up: bug
    // report #103, the skipped frames' sound effects played in bursts), until normal play.
    // Any other forward run of a live playback (Go Live's catch-up, a seek or jump made after the
    // first catch-up stopped) is muted the same way while it runs: it too shows one frame in
    // CATCH_UP_SHOW_EVERY, and its skipped frames' sound effects came out in bursts (bug report
    // #309: paused during the catch-up, played, then a click ahead on the bar).
    const bool ff = f < pb.ff_until;
    if (!pb.catch_up && !ff)
      pb.joining = false;
    if (!ff)
    {
      pb.clip_ff = false;
      pb.seek_ff = false;
    }
    PlaybackMute(pb.joining || pb.clip_ff || pb.seek_ff || (pb.live && (ff || pb.catch_up)));
    const bool waiting = !ff && LiveWaiting(f);
    // A highlight's end, or clip mode's: paused there (the launcher plays the next one, or it
    // stays). Stepped past while paused, it is passed all the same.
    // In clip mode only the clip's end pauses: a highlight's end it passes is passed quietly, as a
    // seek past it is (GitHub #41: a clip made over a highlight stopped at the highlight's end,
    // or the launcher went on to the next highlight).
    const bool clip_passed = pb.clip_armed && pb.clip_end >= 0 && !ff && f > pb.clip_end;
    if (clip_passed && pb.stop_end >= 0)
      pb.clip_armed = false;
    const bool clip_reached = clip_passed && pb.stop_end < 0;
    const bool stop_reached = pb.stop_armed && pb.stop_end >= 0 && !ff && f > pb.stop_end;
    if (clip_reached || stop_reached)
    {
      if (clip_reached)
      {
        pb.clip_armed = false;
        pb.clip_done = true;
        EndClipSegment(system);
      }
      if (stop_reached)
        pb.stop_armed = false;
      if (!pb.paused)
      {
        pb.paused = true;
        pb.step = 0;
      }
    }
    if (f > last && !ff && !waiting && pb.loop_from < 0 &&
        !PlaybackPlaysEnding(GuestOf(system), f))
    {
      EndClipSegment(system);
      if (pb.live && pb.cut && pb.file->endg.empty() && !pb.at_end)
        OSD::AddMessage("The rest of this game wasn't streamed.", OSD::Duration::NORMAL, OSD::Color::YELLOW);
      // The last frame has run: the match ends as it did for its player, unless this is the last
      // replay asked for, which holds there (paused) so that it can still be sought back.
      if (!pb.hold_at_end)
        return PlaybackStep::End;
      if (!pb.at_end)
      {
        pb.at_end = true;
        pb.paused = true;
        pb.step = 0;
        // (A spectated game's end has its own: the next game's splash, or the countdown.)
        if (!pb.live)
          OSD::AddMessage("Replay finished", OSD::Duration::NORMAL);
      }
      if (!pb.paused)
        return PlaybackStep::End;
    }
    else if (!waiting && (!pb.paused || pb.step > 0 || ff))
    {
      break;
    }
    // Paused at the loop top (or a live playback waiting for frames): the game stands still
    // between two frames (emulated time too). The video thread shows the last frame again about
    // 30 times a second, so the overlay draws and a screenshot or a capture of the window still
    // gets the paused frame. Commands (PlaybackControl) and frames arriving (ExtendPlayback) wake
    // it.
    SetWhere(waiting ? "replay buffering" : "replay paused");
    AsyncRequests::GetInstance()->PushEventWhileStopped([] {
      if (g_presenter)
        g_presenter->RedrawLastFrame();
    });
    // The event wakes the GPU thread, which then sleeps again only once GpuMaySleep is called. That
    // is a CoreTiming event (1000 a second of emulated time), and emulated time stands still here:
    // without this the GPU thread spun until the playback went on (bug report #17).
    system.GetFifo().GpuMaySleep();
    StandStill();
    const bool woke = PlaybackWait(
        system,
        [] {
          const s64 next = static_cast<s64>(s.pb.file->first_frame + s.pb.next);
          return s.pb.stopped || s.pb.seek_to >= 0 ||
                 (!LiveWaiting(next) && (!s.pb.paused || s.pb.step > 0));
        },
        std::chrono::milliseconds(33));
    if (!woke && !CpuRunning(system))
      return PlaybackStep::Wait;  // Dolphin pauses or stops: let it, and come back here
    BrawlOnline::GetEngine().ResetThrottleToNow();
  }
  const s64 f = first + static_cast<s64>(pb.next);
  const bool ff = f < pb.ff_until;
  // A clip rendered to video: its segment starts with its first frame, in emulated time.
  if (pb.clip_record && !pb.clip_recording && pb.clip_end >= 0 && !ff && f >= pb.clip_start + pb.clip_lead)
  {
    pb.clip_lead = 0;
    Gprb::Clip::BeginSegment(BrawlOnline::GetEngine().GetTicks());
    pb.clip_recording = true;
  }
  // A preview's fighter picked (SetPreviewFighter), between two frames.
  if (const u32 pick = s_preview_pick.exchange(0); pick != 0)
  {
    WritePreviewFighter(system, pick);
    if (pb.preview_shown)
    {
      pb.preview_swap_paced = 0;
      PreviewSwapStart(pb, f);
    }
  }
  // Keyframes: the state before frame f (none in a live preview: it is never sought, and it plays
  // on for as long as it is watched).
  // Nor past the file's last frame (its ending): no seek goes there.
  const bool ending = pb.loop_from < 0 && f > PlaybackLast();
  if (pb.loop_from < 0 && !ending && ((f - first) % KEYFRAME_EVERY == 0 ||
      (ff && pb.ff_until - f <= KEYFRAME_EVERY && (f - first) % DENSE_EVERY == 0)))
  {
    if (!s.pb_keys->Has(f))
    {
      s.pb_keys->Capture(system, f);
      s.snd_at_key[f] = AllocatedSounds(Core::CPUThreadGuard(system));
      s.song_at_key[f] = CurrentSong(Core::CPUThreadGuard(system));
      if (const auto tunes = ReadTunes(system, f))
        s.tunes_at_key[f] = *tunes;
    }
  }
  PadSlots slots{};  // (its ending: nobody presses anything)
  if (!ending)
    slots = file.pads[PadIndex(pb)];
  // A live preview's P1 walks where it stands (PreviewWalk).
  if (pb.loop_from >= 0)
  {
    const s8 stick = PreviewStick(Guest(system.GetMemory()));
    // Still: once home, a light tap to the right turns it to face the camera's way, then rest.
    const bool turn = s_walk.step == PreviewWalk::Step::StandHome && s_walk.frames >= 1 && s_walk.frames <= 3;
    slots[0x30] = static_cast<u8>(s_preview_still ? (turn ? 0x30 : 0) : stick);
  }
  for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
  {
    if ((pb.ports >> port) & 1)
    {
      PeerData::SanitizePad(slots.data() + port * INPUT_SIZE);
    }
    else
    {
      std::fill(slots.begin() + port * INPUT_SIZE, slots.begin() + (port + 1) * INPUT_SIZE, u8(0));
      slots[port * INPUT_SIZE + 0x38] = 0xFF;  // gfPadError NO_CONTROLLER
    }
  }
  s.ops.adv_count = 1;
  s.ops.adv_frame[0] = static_cast<int>(f);
  s.ops.save_after[0] = true;
  s.ops.slots[0] = slots;
  s.current_frame = f;
  ++pb.next;
  if (!ff && pb.step > 0)
    --pb.step;
  if (!ff && pb.ff_until >= 0 && f >= pb.ff_until)
    pb.ff_until = -1;
  if (pb.loop_from >= 0)
    PreviewLoopTop(pb, first, f);
  return PlaybackStep::Run;
}

// A wait for the other players' inputs this long is logged with how long each was silent (bug
// report #126: three players froze 5.5 s together, each waiting, and no log said whose packets
// had stopped). A player whose own link drops sees every other player silent; the others see
// only that one. A player whose game stopped while its link did not still sends its state
// messages (at least every STATE_KEEPALIVE, from its network thread): silent up to about that.
constexpr double LOGGED_PEER_WAIT_MS = 500;

// Each other player's longest time without a datagram so far in a wait.
void NotePeerSilence(std::array<double, MAX_LOBBY_PLAYERS>* silent_ms)
{
  const auto now = Clock::now();
  ForEachPeer([&](int slot, const PeerView& p) {
    if (p.last_packet == Clock::time_point{})
      return;
    auto& m = (*silent_ms)[slot];
    m = std::max(m, std::chrono::duration<double, std::milli>(now - p.last_packet).count());
  });
}

// GekkoNet's frames and each player's datagrams when a wait for the other players' inputs began
// (under s.mutex): LogPeerWait says what changed in it. Bug reports #233-#237 (SKI#549): waits of
// 0.8-1 s where both machines waited, and GekkoNet heard nothing from the peer while its state
// messages came every 50 ms; these tell whose input was missing, whether the peer's GekkoNet
// datagrams came at all, and whether this machine's went out.
struct WaitSnapshot
{
  int frame = -1;        // GekkoNet's current frame
  int local_frame = -1;  // the newest local input GekkoNet has
  std::array<GekkoNetworkStats, MAX_LOBBY_PLAYERS> gekko{};
  std::array<u64, MAX_LOBBY_PLAYERS> rx_gekko{}, rx_other{}, tx_gekko{}, tx_other{}, tx_failed{};
};

WaitSnapshot TakeWaitSnapshot()
{
  WaitSnapshot w;
  if (!s.gekko)
    return w;
  w.frame = gekko_current_frame(s.gekko);
  if (!s.local_handles.empty())
    w.local_frame = gekko_local_input_frame(s.gekko, s.local_handles[0]);
  ForEachPeer([&](int slot, const PeerView& p) {
    if (p.handle >= 0 && !p.gekko_dropped)
      gekko_network_stats(s.gekko, p.handle, &w.gekko[slot]);
    w.rx_gekko[slot] = p.rx_gekko;
    w.rx_other[slot] = p.rx_other;
    w.tx_gekko[slot] = s_tx[slot].gekko;
    w.tx_other[slot] = s_tx[slot].other;
    w.tx_failed[slot] = s_tx[slot].failed;
  });
  return w;
}

void LogPeerWait(double ms, const std::array<double, MAX_LOBBY_PLAYERS>& silent_ms,
                 const WaitSnapshot& start)
{
  const WaitSnapshot end = TakeWaitSnapshot();
  std::string peers, detail;
  ForEachPeer([&](int slot, const PeerView& p) {
    if (p.left)
      return;
    peers += fmt::format("{}P{} {} {:.0f} ms", peers.empty() ? "" : ", ", slot + 1, p.name,
                         silent_ms[slot]);
    const GekkoNetworkStats& a = start.gekko[slot];
    const GekkoNetworkStats& b = end.gekko[slot];
    const int failed = static_cast<int>(end.tx_failed[slot] - start.tx_failed[slot]);
    detail += fmt::format(
        "; P{}: its inputs to frame {} at the start, {} at the end, ours acked to {} then {}; "
        "from it {} GekkoNet datagrams and {} others, to it {} and {}{}",
        slot + 1, a.received_frame, b.received_frame, a.acked_frame, b.acked_frame,
        end.rx_gekko[slot] - start.rx_gekko[slot], end.rx_other[slot] - start.rx_other[slot],
        end.tx_gekko[slot] - start.tx_gekko[slot], end.tx_other[slot] - start.tx_other[slot],
        failed ? fmt::format(" ({} not sent, status {})", failed, s_tx[slot].last_status.load()) :
                 "");
  });
  // GekkoNet's count is the session's (any peer's stats carry it).
  const unsigned dropped = [&] {
    unsigned before = 0, after = 0;
    for (int slot = 0; slot < MAX_LOBBY_PLAYERS; ++slot)
    {
      before = std::max(before, start.gekko[slot].dropped_packets);
      after = std::max(after, end.gekko[slot].dropped_packets);
    }
    return after > before ? after - before : 0u;
  }();
  WARN_LOG_FMT(BRAWLBACK,
               "gprb: waited {:.0f} ms at frame {} for the other players' inputs; nothing came "
               "for up to: {}. GekkoNet at frame {} (then {}), our inputs to {} (then {}){}{}",
               ms, s.current_frame, peers, start.frame, end.frame, start.local_frame,
               end.local_frame, detail,
               dropped ? fmt::format("; GekkoNet dropped {} malformed packets in it", dropped) :
                         "");
}

bool RunFrame(const Core::CPUThreadGuard& guard)
{
  CostPassEnd();
  SetWhere("runframe");
  s.cpu_frame = s.current_frame;
  auto& system = guard.GetSystem();
  auto& ct = BrawlOnline::GetEngine();
  const Guest g(system.GetMemory());
  // The frame that just ended (any pass's: re-runs too, as every machine and every playback of a
  // frame-end game does it) goes to the GPU before anything else here, so its picture can be shown
  // during the loop top's pacing wait (Engine::FlushGpuAtLoopTop).
  if (s.frame_end)
    ct.FlushGpuAtLoopTop();

  if (!IsSceneMelee(g))
  {
    EndRunning(system, "left the match scene");
    SetLoopDefault();
    return true;
  }

  {
    const auto save_t0 = Clock::now();
    PerformQueuedSave(system);
    CostAddSave(SinceNs(save_t0, Clock::now()));
  }

  // Diagnostics (PPR_GPRB_SYNC_GPU=1): in dual core, wait at every loop top until the video thread
  // has executed everything the CPU thread has sent, so the GPU thread never lags behind a frame.
  static const bool sync_gpu = std::getenv("PPR_GPRB_SYNC_GPU") != nullptr;
  if (sync_gpu && system.IsDualCoreMode())
    system.GetFifo().SyncGPU(Fifo::SyncGPUReason::Other, true);

  if (s.force_final_at_reenter)
  {
    // Back from PPR_GPRB_FORCE_FINAL_AT's guest call: the same pass, already fetched.
  }
  else if (s.iteration == 0 && s.replay)
  {
    if (!ReplayNextUpdate(system))
    {
      EndRunning(system, "replay ended");
      SetLoopDefault();
      return true;
    }
  }
  else if (s.iteration == 0 && s.ops_prefetched)
  {
    s.ops_prefetched = false;  // StartRunning installed the start barrier's events
    PassLogWrite();
  }
  else if (s.iteration == 0 && s.mode == Mode::Playback)
  {
    // The next recorded frame: one advance, saved (for its checksum), never a load. Pauses, steps
    // and seeks happen here, at the loop top, where a keyframe can be taken or put back.
    s.ops.Clear();
    switch (PlaybackLoopTopControls(system))
    {
    case PlaybackStep::Wait:
      Spin("the replay waits (paused or buffering)");
      return true;
    case PlaybackStep::End:
      s.pb.finished = true;
      EndRunning(system, "replay ended");
      SetLoopDefault();
      return true;
    case PlaybackStep::Run:
      PaceAtLoopTop();
      break;
    }
  }
  else if (s.iteration == 0)
  {
    EiReleaseBatch();
    ApplyPeerDrops();
    HardTimeSync(system);
    FlushDeferredLocalInput();
    PaceAtLoopTop();
    CaptureLocalInputs(system);
    ArmDeferredLocalInput();
    if (s.mode == Mode::Network)
    {
      // The age of the instant the controller read behind the local input stands for.
      if (const double age = s.local_sampled_at == Clock::time_point{} ?
                                 -1.0 :
                                 std::chrono::duration<double, std::milli>(Clock::now() -
                                                                           s.local_sampled_at)
                                     .count();
          age >= 0)
      {
        s.net_window.pad_age_sum += age;
        s.net_window.pad_age_max = std::max(s.net_window.pad_age_max, age);
        ++s.net_window.pad_age_n;
      }
    }
    if (!HandleGekkoFrame(system))
    {
      EndRunning(system, s.error.empty() ? "gekko session failed" : s.error);
      if (s.mode == Mode::Network && s.error == "peer disconnected")
      {
        s.phase = Phase::Ended;
        s.disconnected = true;
      }
      SetLoopDefault();
      return true;
    }
    if (s.ops.adv_count == 0)
    {
      // The peer is behind: wait on the host, polling GekkoNet, instead of spinning guest code.
      const auto wait_t0 = Clock::now();
      std::array<double, MAX_LOBBY_PLAYERS> silent_ms{};
      const WaitSnapshot wait_start = TakeWaitSnapshot();
      HostWait(
          system,
          [&] {
            NotePeerSilence(&silent_ms);
            if (!HandleGekkoFrame(system))
              return true;
            if (s.ops.adv_count > 0)
              return true;
            if (const double waited =
                    std::chrono::duration<double, std::milli>(Clock::now() - wait_t0).count();
                UnmarkDue(waited))
            {
              Unmark(fmt::format("waited {:.0f} ms at frame {} for the other players' inputs",
                                 waited, s.current_frame));
            }
            return false;
          },
          std::chrono::milliseconds(2000));
      ct.ResetThrottleToNow();
      if (Rollback::InputTrace::Enabled())
      {
        Rollback::InputTrace::Write(fmt::format("W {} {} peer", Rollback::InputTrace::Us(wait_t0),
                                                Rollback::InputTrace::Us(Clock::now())));
      }
      const double ms = std::chrono::duration<double, std::milli>(Clock::now() - wait_t0).count();
      ++s.net_window.stalls;
      s.net_window.stall_ms += ms;
      s.net_window.stall_ms_max = std::max(s.net_window.stall_ms_max, ms);
      if (ms >= LOGGED_PEER_WAIT_MS)
        LogPeerWait(ms, silent_ms, wait_start);
    }
    UpdateTimeSync(system);
    UpdateSlowNotice();
    UpdateMatchQuality();
    StartTelemetry();
    UpdatePingDisplay();
    PassLogWrite();
  }

  if (s.ops.adv_count == 0 || s.iteration >= s.ops.adv_count)
  {
    ct.SetRollbackResimulating(false);
    const bool none = s.ops.adv_count == 0;
    s_redraw_unshown.store(false, std::memory_order_relaxed);
    s.iteration = 0;
    Spin(none ? "GekkoNet had no frame to run (the other players' inputs had not come)" :
                "the update's frames were all run");
    return true;
  }

  const int i = s.iteration;
  // A replay's seek runs the frames before its target unpresented (as a rollback's resimulation).
  // A live playback running ahead (catching up, a seek, a jump) shows a frame in
  // CATCH_UP_SHOW_EVERY, so the game visibly moves instead of freezing until its target.
  // A highlight's fast-forward, and a replay's long seek forward, show a frame in CLIP_SHOW_EVERY
  // the same way.
  s.resim_pass = s.mode == Mode::Playback ? PlaybackFrameUnseen(s.ops.adv_frame[i]) :
                                            s.ops.adv_count > 1 && i != s.ops.adv_count - 1;
  // A replay's seek running unseen: the last frame is shown again with the overlay meanwhile
  // (RedrawUnshownFrameDue), so the seek bar follows the mouse and says "Seeking...". Not a
  // render's (its frames go to the video file).
  s_redraw_unshown.store(s.mode == Mode::Playback && s.resim_pass && !Gprb::Clip::WantsFrames(),
                         std::memory_order_relaxed);
  if (!s.resim_pass || DeferredReadDueInRerun())
    TakeDeferredLocalInput(system);

  if (s.force_final_at_active)
  {
    RestoreGuestRegs(s.force_final_at_saved);
    s.force_final_at_active = false;
  }
  else if (!s.force_final_at.empty() &&
           RunForceFinalAt(guard, static_cast<s64>(s.ops.adv_frame[i]),
                           static_cast<s64>(s.ops.adv_frame[i]) > s.snd_max_frame))
  {
    s.force_final_at_reenter = true;
    return true;
  }
  s.force_final_at_reenter = false;

  // Match end: the state at this loop top is the end of the previous frame.
  {
    const s64 prev_frame = static_cast<s64>(s.ops.adv_frame[i]) - 1;
    // A tie at game set (a double KO on the last stocks) is not the end: Brawl goes on to sudden
    // death in the same match, rebuilding the stage and the tied fighters, and the session plays
    // on through it (its loads wait at the loop top as any mid-match load), so the replay, the
    // spectators and the result take the sudden death in (bug report #215: the session ended at
    // the tie, and each machine played the sudden death alone, with only its own player's
    // inputs). The rule's game set byte stays set through the sudden death (Brawl reuses the
    // match's operators), so there the scene's own game set flag says when it ends.
    const s64 frame = static_cast<s64>(s.ops.adv_frame[i]);
    const bool rule_set = IsGameSet(g);
    bool game_set = false;
    if (s.sd_stage == 0)
    {
      bool tie = rule_set && SuddenDeathFollows(g);
      // A time-out the game calls a tie (Brawl: the same stocks, whatever the damage, as vBrawl
      // plays it) that our rule decides (a ledge grab limit with one side over it, then the
      // stocks, then the damage: ReadGameResult) ends there, as tournaments decide a time-out:
      // the game is told one is ranked first, so it ends the match without a sudden death (it
      // reads that about 2 s after the game set). A function of this frame's state, so every
      // machine, re-run, replay and spectator does the same. Only an exact tie plays it.
      // (Not an offline game, which goes by the game's own rules alone.)
      if (tie && StockTimeOut(g) && !(s.mode == Mode::Playback && s.pb.offline))
      {
        const GameResult decided = ReadGameResult(system);
        const auto at = RankedFirstAddr(g);
        if (decided.winner < MAX_LOBBY_PLAYERS && at)
        {
          PowerPC::MMU::HostWrite<u8>(guard, 1, *at);
          tie = false;
          if (s.timeout_decided_frame != prev_frame && !s.resim_pass)
          {
            s.timeout_decided_frame = prev_frame;
            INFO_LOG_FMT(BRAWLBACK, "gprb: time-out at frame {} decided without sudden death: P{} wins{}",
                         prev_frame, decided.winner + 1,
                         decided.ledge_grab_over ? " (ledge grab limit)" : "");
          }
        }
      }
      if (!tie)
        s.sd_tie_frame = -1;
      else if (s.sd_tie_frame < 0 || prev_frame < s.sd_tie_frame)
        s.sd_tie_frame = prev_frame;
      if (s.sd_tie_frame >= 0 && !s.resim_pass && frame >= s.sd_tie_frame + END_AFTER_GAME_SET)
      {
        s.sd_stage = 1;
        INFO_LOG_FMT(BRAWLBACK, "gprb: game set at frame {} is a tie: the match goes on to sudden "
                     "death", s.sd_tie_frame);
      }
      game_set = rule_set && !tie;
    }
    else if (s.sd_stage == 1)
    {
      if (SceneShowsGameSet(g))
        s.sd_clear_frame = -1;
      else if (s.sd_clear_frame < 0 || prev_frame < s.sd_clear_frame)
        s.sd_clear_frame = prev_frame;
      if (s.sd_clear_frame >= 0 && !s.resim_pass && frame >= s.sd_clear_frame + END_AFTER_GAME_SET)
      {
        s.sd_stage = 2;
        INFO_LOG_FMT(BRAWLBACK, "gprb: sudden death from frame {}", s.sd_clear_frame);
      }
    }
    else
    {
      game_set = rule_set && SceneShowsGameSet(g);
    }
    const bool quit = !game_set && IsQuitRequested(g);
    if (game_set || quit)
    {
      if (s.game_set_frame < 0 || prev_frame < s.game_set_frame)
      {
        s.game_set_frame = prev_frame;
        s.game_set_quit = quit;
      }
    }
    else if (s.game_set_frame >= 0 && prev_frame <= s.game_set_frame)
    {
      s.game_set_frame = -1;  // a rollback undid the game set
    }
    if (s.game_set_frame < 0)
    {
      s.game_set_final = false;
    }
    else if (!s.game_set_final && s.mode == Mode::Network && s.gekko && !s.peer_left)
    {
      // Only while every peer is in: after a leave GekkoNet confirms frames with the leaver's
      // disconnected input.
      bool anyone_left = false;
      ForEachPeer([&](int, const PeerView& p) {
        anyone_left |= p.left || p.drop_requested || p.gekko_dropped;
      });
      if (!anyone_left && gekko_confirmed_frame(s.gekko) >= s.game_set_frame)
        s.game_set_final = true;
    }
    if (s.game_set_frame >= 0 && !s.resim_pass &&
        static_cast<s64>(s.ops.adv_frame[i]) >= s.game_set_frame + END_AFTER_GAME_SET &&
        !(s.mode == Mode::Playback && s.pb.loop_from < 0 && frame > PlaybackLast()))
    {
      EndRunning(system, s.game_set_quit ? "quit" : "game set");
      SetLoopDefault();
      return true;
    }
    // This player quit a 3-4 player match with the pause screen's quit (the game took its fighter
    // out; docs/game-code.md). Once that frame is final (as a game set's), this machine alone
    // leaves the session: the others hear the leave and play on without it, as after any player
    // who leaves, and the game ends its match (LOCAL.quitLeft). A quit that left one player or
    // team in (quitStays), or a game set by then, ends the session for everyone instead.
    if (s.quit_addr && s.mode == Mode::Network && s.local_slot >= 0 &&
        s.local_slot < MAX_LOBBY_PLAYERS)
    {
      const u8 mine = static_cast<u8>(1u << s.local_slot);
      const u8 leaving = ReadQuitByte(g, Online::GameBridge::SESSION_QUIT_PORTS) &
                         ~ReadQuitByte(g, Online::GameBridge::SESSION_QUIT_STAYS);
      if (leaving & mine)
      {
        if (s.local_quit_frame < 0 || prev_frame < s.local_quit_frame)
          s.local_quit_frame = prev_frame;
      }
      else if (s.local_quit_frame >= 0 && prev_frame <= s.local_quit_frame)
      {
        s.local_quit_frame = -1;  // a rollback undid the quit
      }
      if (s.local_quit_frame >= 0 && s.game_set_frame < 0 && !s.resim_pass &&
          static_cast<s64>(s.ops.adv_frame[i]) >= s.local_quit_frame + END_AFTER_GAME_SET)
      {
        INFO_LOG_FMT(BRAWLBACK, "gprb: P{} quit the match at session frame {}: leaving the session",
                     s.local_slot + 1, s.local_quit_frame);
        SendLeave("");
        EndRunning(system, "quit left");
        s.phase = Phase::Ended;
        s.quit_left = true;
        SetLoopDefault();
        return true;
      }
    }
  }
  {
    // Sound bookkeeping: is this the first run of this frame?
    const s64 f = static_cast<s64>(s.ops.adv_frame[i]);
    const size_t slot = static_cast<size_t>(f) % s.snd_played.size();
    if (DedupeSounds())
    {
      // The first frame after a load: the tunes as they were before it ran the last time.
      State::TuneState& tunes = s.tunes[static_cast<size_t>(f) % s.tunes.size()];
      if (f <= s.snd_frame && tunes.frame == f)
        RestoreTunes(system, tunes);
      if (const auto now = ReadTunes(system, f))
        tunes = *now;
      else
        tunes.frame = -1;
    }
    s.snd_frame = f;
    ++s.pass_serial;
    s.snd_first_run = f > s.snd_max_frame;
    if (s.snd_first_run)
    {
      s.snd_max_frame = f;
      s.snd_remaining.clear();
    }
    else
    {
      s.snd_remaining =
          s.snd_tag[slot] == f ? s.snd_played[slot] : std::vector<State::SndEntry>{};
    }
    s.snd_new.clear();
    s.snd_pass_open = true;
    // This pass's mtRand calls replace the frame's earlier pass's.
    State::RngFrame& rf = s.rng_frames[static_cast<size_t>(f) % s.rng_frames.size()];
    rf.frame = f;
    rf.pass = s.pass_serial;
    rf.first_run = s.snd_first_run;
    rf.count = 0;
  }
  ct.SetRollbackResimulating(s.resim_pass);
  HostPadLogLine("L", i, s.ops.adv_count, s.resim_pass ? 1 : 0);
  ct.SetRollbackAudioWaits(PauseResimAudio());
  {
    // The audio clock waits as long as the resimulated frames took when they were presented: a
    // field per pass when it starts (so the pause lines up with the passes), corrected once the
    // pass's length is known if it was not a field long (a lag frame is nearly two, the frames
    // that catch up after it shorter). Smaller differences are not frame lengths: the first pass
    // after a load is about 0.5% short and the presented pass after it as much longer, which a
    // pause by measured lengths would turn into a drift of the audio against the picture.
    const s64 now = static_cast<s64>(ct.GetTicks());
    const s64 field = static_cast<s64>(BrawlOnline::GetEngine().GetTicksPerField());
    if (s.audio_pass_resim)
    {
      const s64 length = now - s.audio_pass_start;
      if (std::abs(length - field) > field / 10)
        ct.AddRollbackAudioPause(length - field);
    }
    if (s.resim_pass)
      ct.AddRollbackAudioPause(field);
    s.audio_pass_start = now;
    s.audio_pass_resim = s.resim_pass;
  }
  ct.SetRollbackSpeedAdjustment(s.mode == Mode::Playback ? s.pb.speed * s.pb.nudge : s.speed_factor);
  if (!s.resim_pass)
  {
    Rollback::PresentStats::OnDisplayedFrameStart(s.ops.adv_count > 1);
    Rollback::PresentStats::TagDisplayedFrame(
        static_cast<s64>(StartFrame()) + s.ops.adv_frame[i], s.trace_last_pass_frame,
        s.trace_last_pass_confirmed, s.ops.adv_count > 1);
    ++s.frames;
    NetStatsOnDisplayedFrame(system);
  }
  // The picture this pass draws is the one the next displayed pass copies.
  s.trace_last_pass_frame = static_cast<s64>(StartFrame()) + s.ops.adv_frame[i];
  s.trace_last_pass_confirmed = s.trace_confirmed;
  // The last countdown frame's live buttons, kept into the match's first frames (every machine,
  // before the pass is recorded).
  CountdownInputAfter(&s.ops.slots[i], static_cast<s64>(s.ops.adv_frame[i]));
  // The replay: this pass's input (a later pass of the frame overwrites it), once per update the
  // frames no rollback can reach any more.
  if (i == 0)
    Replay::Advance(s.current_frame);
  Replay::OnPass(static_cast<s64>(s.ops.adv_frame[i]), s.ops.slots[i]);
  PadSlots slots = s.ops.slots[i];
  if (s.gone_enabled)
    WriteGoneFlags(system, &slots, static_cast<s64>(s.ops.adv_frame[i]));
  if (s.mode == Mode::SyncTest && s.st_opts.inject_input)
  {
    // The frame this pass produces (a load above may have rewound the counter).
    const u32 gf = g.U32(Addr::GAME_FRAME + 4).value_or(0) + 1;
    const auto take = [&](u32 frame, u32 ports) {
      const auto inj = PadsInjectedFor(frame);
      if (!inj)
        return false;
      for (u32 port = 0; port < 4; ++port)
      {
        if (ports & (1u << port))
          std::memcpy(slots.data() + port * INPUT_SIZE, inj->data() + port * INPUT_SIZE, INPUT_SIZE);
      }
      return true;
    };
    take(gf, s.st_opts.ports);
    const u32 mp = s.st_opts.mispredict_ports & s.st_opts.ports;
    if (mp && s.snd_first_run && s.st_opts.mispredict_every > 0 &&
        gf % static_cast<u32>(s.st_opts.mispredict_every) == 0 &&
        take(static_cast<u32>(static_cast<s64>(gf) + s.st_opts.mispredict_offset), mp))
    {
      ++s.mispredicted_passes;
    }
  }
  // A confirmed frame cannot need correction. Avoid checking the pad code on those passes.
  if (s.check_inputs && s.trace_last_pass_frame > s.trace_confirmed)
  {
    const int frame = s.ops.adv_frame[i];
    auto& played = s.played[frame % s.played.size()];
    played.frame = -1;
    if (s.ops.save_after[i])
      played = {frame, slots, InputEquivalence::Read(g)};
  }
  PadsSetCurrent(0xF, slots);
  PadsOnLoopTop(system);
  if (s.mode == Mode::SyncTest && std::getenv("PPR_GPRB_INPUT_LOG"))
  {
    u32 b0, b1;
    std::memcpy(&b0, s.ops.slots[i].data(), 4);
    std::memcpy(&b1, s.ops.slots[i].data() + INPUT_SIZE, 4);
    INFO_LOG_FMT(BRAWLBACK, "gprb input: frame {} iter {}/{} resim {} game frame {} p0 {:08x} p1 {:08x}",
                 s.ops.adv_frame[i], i, s.ops.adv_count, s.resim_pass,
                 g.U32(Addr::GAME_FRAME + 4).value_or(0), Common::swap32(b0), Common::swap32(b1));
  }
  // A load above may have rewound the frame counter: let an armed trace see the frame this pass
  // really produces.
  CpuTraceOnLoopTop(system);
  // Test (PPR_GPRB_TEST_FRAME_COST_US): every pass, a rollback's too, costs this much more CPU
  // time, as on a slower PC, so that a harness peer can be one that cannot keep full speed.
  static const long test_frame_cost_us = [] {
    const char* v = std::getenv("PPR_GPRB_TEST_FRAME_COST_US");
    return v ? std::atol(v) : 0L;
  }();
  if (test_frame_cost_us > 0)
  {
    const auto until = Clock::now() + std::chrono::microseconds(test_frame_cost_us);
    s.mutex.unlock();
    while (Clock::now() < until)
    {
    }
    s.mutex.lock();
  }
  // Test (PPR_GPRB_TEST_HITCH=<frames>:<ms>): every <frames>th displayed pass stops the CPU
  // thread <ms> (a shader compile, the OS, a disk that holds a write), so a harness peer hitches.
  static const std::pair<long, long> test_hitch = [] {
    const char* v = std::getenv("PPR_GPRB_TEST_HITCH");
    long every = 0, ms = 0;
    if (v && std::sscanf(v, "%ld:%ld", &every, &ms) != 2)
      every = ms = 0;
    return std::pair<long, long>{every, ms};
  }();
  if (test_hitch.first > 0 && test_hitch.second > 0 && !s.resim_pass && s.mode == Mode::Network &&
      s.ops.adv_frame[i] > 0 && s.ops.adv_frame[i] % test_hitch.first == 0 &&
      static_cast<s64>(s.ops.adv_frame[i]) > s.test_hitch_frame)
  {
    s.test_hitch_frame = s.ops.adv_frame[i];
    s.mutex.unlock();
    std::this_thread::sleep_for(std::chrono::milliseconds(test_hitch.second));
    s.mutex.lock();
  }
  // Only another re-run pass follows this one: nobody sees its picture (ResimHide). A playback
  // runs one frame an update, so there it is the next frame being unseen too: a catch-up to live,
  // a seek or a highlight's fast-forward drew every frame it ran, so EmissaryRecomp ran it at its
  // GX thread's pace (a 4.5-min replay's seek to its end: 2.7x -> 10x at 2.25x resolution, 4x
  // MSAA and outlines; 9.9x -> 14x at its default settings). The two after that must be unseen
  // as well: the first picture on screen in a seen frame is from two frames before it, or three
  // when the frame starts right on a field. With only the last unseen frame drawn, every clip of a
  // rendered video began with a black picture (bug report #1155).
  const s64 pass_frame = static_cast<s64>(s.ops.adv_frame[i]);
  const bool next_unseen =
      s.mode == Mode::Playback ?
          PlaybackFrameUnseen(pass_frame + 1) && PlaybackFrameUnseen(pass_frame + 2) &&
              PlaybackFrameUnseen(pass_frame + 3) :
          i + 2 < s.ops.adv_count;
  if (s.resim_pass && next_unseen && ResimHide::Enabled())
    ResimHide::Hide(system);
  {
    // PPR_GPRB_RESIM_SKIP_RENDER=1: the same passes draw nothing on the host GPU either
    // (Engine::SetResimRenderSkip); copies the game writes to RAM still run. Off: measured
    // 2026-12-02 (bbvs bench, 120/180 ms, delay 1), rollbacks cost 0.5-0.7 ms more with it (these
    // passes draw little once ResimHide is on, and switching waits for the GPU thread) and a
    // one-core PC's presents were less even; 0 desyncs either way.
    static const bool skip_on = [] {
      const char* e = std::getenv("PPR_GPRB_RESIM_SKIP_RENDER");
      return e && *e == '1';
    }();
    BrawlOnline::GetEngine().SetResimRenderSkip(skip_on && s.mode != Mode::Playback &&
                                                s.resim_pass && i + 2 < s.ops.adv_count);
  }
  SetLoopDefault();
  SetWhere("guest");
  s.watch_passes.fetch_add(1, std::memory_order_relaxed);
  if (!s.resim_pass)
    s.watch_moved_ns.store(SteadyNs(), std::memory_order_relaxed);
  CostPassStart(s.resim_pass);
  // Test (PPR_GPRB_TEST_STALL_AT=<session frame>:<ms>): that frame's first presented pass holds
  // the game's thread this long, as the game's code would if it stalled (the loop watch, and what
  // the session does meanwhile). Sleeping: the PC's processors stay free.
  static const std::pair<s64, long> test_stall = [] {
    const char* v = std::getenv("PPR_GPRB_TEST_STALL_AT");
    const char* colon = v ? std::strchr(v, ':') : nullptr;
    if (!colon)
      return std::pair<s64, long>{-1, 0};
    return std::pair<s64, long>{std::strtoll(v, nullptr, 10), std::strtol(colon + 1, nullptr, 10)};
  }();
  if (!s.resim_pass && test_stall.second > 0 && s.mode == Mode::Network &&
      static_cast<s64>(s.ops.adv_frame[i]) == test_stall.first && s.snd_first_run)
  {
    WARN_LOG_FMT(BRAWLBACK,
                 "gprb: test: frame {} holds the game's thread {} ms (PPR_GPRB_TEST_STALL_AT)",
                 test_stall.first, test_stall.second);
    s.mutex.unlock();
    std::this_thread::sleep_for(std::chrono::milliseconds(test_stall.second));
    s.mutex.lock();
  }
  return true;
}
}  // namespace

// ---------------------------------------------------------------------------------------------
// Control API

std::optional<std::string> ArmSyncTest(const SyncTestOptions& options)
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  if (s.phase == Phase::Running || s.phase == Phase::Barrier || s.phase == Phase::Countdown ||
      s.phase == Phase::StartBarrier)
    return "a session is running";
  if (options.distance < 1 || options.distance > MAX_ROLLBACK_FRAMES)
    return fmt::format("distance must be 1..{}", MAX_ROLLBACK_FRAMES);
  RegionSetSpec spec;
  if (options.region_set != "whole")
  {
    if (auto err = LoadRegionSet(options.region_set, &spec))
      return err;
  }
  CloseNetwork();
  s.mode = Mode::SyncTest;
  s.st_opts = options;
  s.phase = Phase::Armed;
  s.error.clear();
  return std::nullopt;
}

// SFML keeps a socket's handle protected; the match's IPv4 socket is marked by it.
std::optional<std::string> Connect(const ConnectOptions& options)
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  if (s.phase == Phase::Running || s.phase == Phase::Barrier || s.phase == Phase::Countdown ||
      s.phase == Phase::StartBarrier)
    return "a session is running";
  RegionSetSpec spec;
  if (options.region_set != "whole")
  {
    if (auto err = LoadRegionSet(options.region_set, &spec))
      return err;
  }
  // The players: a 1v1 (local_slot -1: the host P1, the joiner P2), or this player's port and
  // every other player's (2-4 players, gaps allowed).
  std::array<PeerView, MAX_LOBBY_PLAYERS> peers{};
  int local_slot = options.host ? 0 : 1;
  int host_slot = options.host ? 0 : -1;
  const bool ported = options.local_slot >= 0;
  if (!ported)
  {
    PeerView& p = peers[options.host ? 1 : 0];
    p.expected = true;
    if (options.host)
    {
      // With a known joiner address (matchmaking), send from the start, as Slippi connects from
      // both sides: it keeps the NAT mapping toward the joiner open.
      if (!options.remote_host.empty() && options.remote_port != 0)
      {
        if (const auto ip = ResolvePeerAddress(options.remote_host))
        {
          p.ip = *ip;
          p.port = options.remote_port;
        }
      }
    }
    else
    {
      const auto ip = ResolvePeerAddress(options.remote_host);
      if (!ip || options.remote_port == 0)
        return "joiner needs remote_host and remote_port";
      p.ip = *ip;
      p.port = options.remote_port;
      p.exact = true;
      p.confirmed = true;
      host_slot = 0;
    }
    if (!options.local_ip6.empty() && !options.remote_host6.empty() && options.remote_port6 != 0)
    {
      if (const auto ip6 = ResolvePeerAddress(options.remote_host6); ip6 && IsIpv6Handle(*ip6))
      {
        p.ip6 = *ip6;
        p.port6 = options.remote_port6;
        p.via6 = options.remote_via6;
      }
    }
  }
  else
  {
    if (!PeerData::ValidPort(static_cast<u64>(options.local_slot)))
      return "local_slot must be 0-3";
    local_slot = options.local_slot;
    host_slot = options.host ? local_slot : -1;
    if (options.peers.empty() || options.peers.size() >= static_cast<size_t>(MAX_LOBBY_PLAYERS))
      return "a session has 2-4 players";
    for (const auto& c : options.peers)
    {
      if (c.slot < 0 || c.slot >= MAX_LOBBY_PLAYERS ||
          c.slot == local_slot || peers[c.slot].expected)
      {
        return fmt::format("bad peer port {}", c.slot);
      }
      PeerView& p = peers[c.slot];
      p.expected = true;
      if (!c.host.empty())
      {
        const auto ip = ResolvePeerAddress(c.host);
        if (!ip)
          return fmt::format("cannot resolve P{}'s address {}", c.slot + 1, c.host);
        p.ip = *ip;
        p.port = c.port;
      }
      if (!options.local_ip6.empty() && !c.host6.empty() && c.port6 != 0)
      {
        if (const auto ip6 = ResolvePeerAddress(c.host6); ip6 && IsIpv6Handle(*ip6))
        {
          p.ip6 = *ip6;
          p.port6 = c.port6;
          p.via6 = c.via6;
        }
      }
    }
    if (!options.host && options.host_slot >= 0)
    {
      if (options.host_slot >= MAX_LOBBY_PLAYERS || !peers[options.host_slot].expected)
        return "host_slot is not one of the peers";
      host_slot = options.host_slot;
    }
  }
  CloseNetwork();
  s.mode = Mode::Network;
  s.net_opts = options;
  // A setting changed before this session is in `options` already (the backend reads it).
  s.live_delay_seq = s_live_delay.load() >> 8;
  s.peers = peers;
  s.local_slot = local_slot;
  s.host_slot = host_slot;
  s.ported = ported;
  s.have_seed = options.host;
  s.match_ports = 0;
  s.gone_enabled = false;
  s.gone_addr = 0;
  s.error.clear();
  s.at_s = s.applied = s.at_start = s.go = false;
  s.countdown_at.reset();
  s.did_frame0 = false;
  s.match_index = 0;
  // The host's init block is tagged with its match index, which starts at 0 again: one kept
  // from the last session (a set that ended in its first game) read as this session's match 0
  // to a joiner that reached the match first, and its stage variant failed the barrier.
  s.init_block.clear();
  s.init_match = -1;
  s.init_marks.reset();
  s.setup = {};
  s.input_delay = DEFAULT_INPUT_DELAY;
  s.delay_rtt = -1;
  s.last_winner = 0xFF;
  s.session_wins = {};
  s.last_pickers = options.initial_pickers & 0x0F;
  s.setup_error = 0;
  s.last_stage = NO_STAGE;
  s.stage_pool.clear();
  if (!options.stage_pool_key.empty() && s_room_pool.key == options.stage_pool_key &&
      s_room_pool.allowed == AllowedStages())
  {
    s.stage_pool = s_room_pool.pool;
    s.last_stage = s_room_pool.last;
    INFO_LOG_FMT(BRAWLBACK, "gprb lobby: room {}'s random stages go on: {} of {} not played yet, "
                            "the last {:#x}",
                 options.stage_pool_key, s.stage_pool.size(), s_room_pool.allowed.size(),
                 s.last_stage);
  }
  // A 2v2 party's pair room's match may still be on the screen (its session was stopped as the 2v2
  // match was found): it is no match of this session's, which waits for the game to leave it.
  s.await_scene_exit = s_pair_scene.load();
  if (s.await_scene_exit)
    INFO_LOG_FMT(BRAWLBACK,
                 "gprb: the pair room's match is still on; this session waits for it to end");
  s.foreign_packets = 0;
  s.first_foreign.clear();
  s.marking_checked = false;
  s.unmarked = false;
  s.state_bulk = false;
  s.control_id = std::random_device{}();
  s.reassembler.Clear();
  s.split_logged = false;
  s.state_sent.clear();
  s.state_repeats = 0;
  for (auto& b : s.gekko_bundle)
    b.clear();
  s.peer_left = false;
  s.peer_left_reason.clear();
  s.quality_aborted = false;
  s.quality_cause = PeerData::QualityCause::Link;
  s.past_early = false;
  s.poor_start = false;
  s.early_bad = 0;
  s.leave_sent = false;
  s.wait_logs = 0;
  s.state_size_logged = false;
  s.disconnected = false;
  s.desync_end = false;
  s.desync_frame = -1;
  s.desynced = false;
  s.session_desyncs = 0;
  s.desync_cancelled = false;
  s.recovery = {};
  s.quit_left = false;
  s.unheard_ports = 0;
  s.start_abort.clear();
  s.twos_ready_until.reset();
  s.twos_end = {};
  auto socket4 = std::make_unique<MarkableUdpSocket>();
  socket4->setBlocking(false);
  if (socket4->bind(options.local_port) != sf::Socket::Status::Done)
    return fmt::format("cannot bind UDP port {}", options.local_port);
  if (options.adapter &&
      !Common::NetworkAdapter::SendFrom(
          static_cast<Common::NetworkAdapter::NativeSocket>(socket4->getNativeHandle()),
          *options.adapter))
  {
    WARN_LOG_FMT(BRAWLBACK, "gprb: the system refused to send from {} ({})",
                 options.adapter->address, options.adapter->name);
  }
  s.qos4.emplace(static_cast<Online::MatchQoS::NativeSocket>(socket4->getNativeHandle()), false);
  s.socket = std::move(socket4);
  s.socket6.reset();
  bool any6 = false;
  ForEachPeer([&](int, const PeerView& p) { any6 |= p.ip6.has_value(); });
  if (any6)
  {
    auto six = std::make_unique<UdpSocket6>();
    if (six->Bind(options.local_ip6, options.local_port, options.adapter))
    {
      s.socket6 = std::move(six);
      INFO_LOG_FMT(BRAWLBACK, "gprb: IPv6 on [{}]:{} beside IPv4", options.local_ip6,
                   options.local_port);
    }
    else
    {
      WARN_LOG_FMT(BRAWLBACK, "gprb: cannot bind IPv6 [{}]:{}; IPv4 only", options.local_ip6,
                   options.local_port);
    }
    ForEachPeer([&](int slot, PeerView& p) {
      if (!s.socket6)
      {
        p.ip6.reset();
        p.via6 = false;
      }
      else if (p.ip6)
      {
        INFO_LOG_FMT(BRAWLBACK, "gprb: P{} at {} and {}; its packets go over {}", slot + 1,
                     p.ip ? EndpointText(*p.ip, p.port) : std::string("?"),
                     EndpointText(*p.ip6, p.port6), p.via6 ? "IPv6" : "IPv4");
      }
    });
  }
  if (options.host)
  {
    std::random_device rd;
    s.session_seed = rd();
  }
  INFO_LOG_FMT(BRAWLBACK, "gprb: session as {} on P{} with {} other player(s)",
               options.host ? "host" : "joiner", s.local_slot + 1, ActivePlayers() - 1);
  s.phase = Phase::Connecting;
  s.connecting_since = Clock::now();
  s.streaming.emplace();
  s_peer_answered = false;
  s.net_run = true;
  s.net_thread = std::thread(NetThread);
  return std::nullopt;
}

std::optional<std::string> SetSelections(const picojson::object& selections)
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  s.local_selections = selections;
  return std::nullopt;
}

void SetLocalLock(const LockIn& lock_in)
{
  // The same port value bytes on both machines: the peer's are sanitised on receipt.
  LockIn lock = lock_in;
  PeerData::SanitizePortValues(lock.port_values);
  PeerData::SanitizePortExtra(lock.port_extra);
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  const bool changed = lock.ready != s.local_lock.ready || lock.game != s.local_lock.game ||
                       lock.char_kind != s.local_lock.char_kind ||
                       lock.stage_pick != s.local_lock.stage_pick ||
                       lock.port_values != s.local_lock.port_values || lock.team != s.local_lock.team ||
                       lock.port_extra != s.local_lock.port_extra || lock.skin != s.local_lock.skin;
  s.local_lock = lock;
  if (changed)
  {
    INFO_LOG_FMT(BRAWLBACK,
                 "gprb lobby: local lock-in {} for game {} (char {:#x}/{}, stage {:#x}, tag {}, "
                 "controller {}{})",
                 lock.ready ? "ready" : "not ready", lock.game, lock.char_kind, lock.costume,
                 lock.stage_pick, (lock.port_values[0] & 1) ? "yes" : "no",
                 PadName(lock.local_pad), lock.skin.empty() ? "" : ", a skin");
  }
  MaybeDecideSetup();
}

void SetQuitLoses(bool loses)
{
  s_quit_loses = loses;
}

void SetDesyncRecovery(bool on)
{
  s_desync_recovery = on;
}

void SetDesyncLimit(u32 limit)
{
  s_desync_limit = limit;
}

void SetQualityAbort(bool on)
{
  s_quality_abort = on;
  s_quality_ignore_ping = false;
}

void SetQualityIgnorePing(bool ignore)
{
  if (s_quality_ignore_ping.exchange(ignore) != ignore)
  {
    INFO_LOG_FMT(BRAWLBACK, "gprb: the match quality {} the round trip", ignore ? "ignores" : "counts");
  }
}

LinkRoundTrip GetLinkRoundTrip()
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  LinkRoundTrip out;
  if (s.mode != Mode::Network)
    return out;
  bool any = false;
  ForEachPeer([&](int, const PeerView& p) {
    if (p.left)
      return;
    const u32 n = std::min<u32>(p.rtt_samples, PING_CHECK_SAMPLES);
    std::array<float, PING_CHECK_SAMPLES> v = p.first_rtts;
    std::sort(v.begin(), v.begin() + n);
    const double median = n == 0 ? -1.0 : n % 2 ? v[n / 2] : (v[n / 2 - 1] + v[n / 2]) / 2.0;
    // The furthest player, and the fewest samples of any.
    out.median_ms = std::max(out.median_ms, median);
    out.samples = any ? std::min(out.samples, p.rtt_samples) : p.rtt_samples;
    any = true;
  });
  return out;
}

bool PeerAnswered()
{
  return s_peer_answered;
}

void SetInputDelay(int setting)
{
  const u32 value =
      static_cast<u32>(std::clamp(setting, MIN_DELAY_SETTING, MAX_INPUT_DELAY) - MIN_DELAY_SETTING);
  u32 live = s_live_delay.load();
  while (!s_live_delay.compare_exchange_weak(live, (((live >> 8) + 1) << 8) | value))
  {
  }
}

int CurrentInputDelay()
{
  return s_current_delay.load();
}

void SetGameResultCallback(std::function<void(const GameResult&)> callback)
{
  std::lock_guard lk(s_result_callback_mutex);
  s_result_callback = std::move(callback);
}

void SetStageDecider(std::function<StageDecision(u32 game)> decider)
{
  std::lock_guard lk(s_result_callback_mutex);
  s_stage_decider = std::move(decider);
}

void SetLocalSssCursor(const SssCursor& cursor)
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  s.local_sss_cursor = cursor;
}

void SetLocalResults(bool on)
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  s.local_results = on;
}

void SetLocalExtra(const picojson::object& extra)
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  s_local_extra = extra;
}

picojson::object GetPeerExtra()
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  const int slot = FirstPeer();
  return slot >= 0 ? s.peers[slot].extra : picojson::object{};
}

picojson::object GetPlayerExtra(int port)
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  if (s.mode != Mode::Network || port < 0 || port >= MAX_LOBBY_PLAYERS || port == s.local_slot ||
      !s.peers[port].expected || s.peers[port].left)
  {
    return {};
  }
  return s.peers[port].extra;
}

LockIn GetPeerLock()
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  const int slot = FirstPeer();
  return slot >= 0 ? s.peers[slot].lock : LockIn{};
}

std::optional<LockIn> GetPlayerLock(int port)
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  if (s.mode != Mode::Network || port < 0 || port >= MAX_LOBBY_PLAYERS)
    return std::nullopt;
  if (port == s.local_slot)
    return s.local_lock;
  if (!s.peers[port].expected || s.peers[port].left)
    return std::nullopt;
  return s.peers[port].lock;
}

LockIn GetLocalLock()
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  return s.local_lock;
}

Lobby GetLobby()
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  Lobby l;
  l.active = s.mode == Mode::Network && s.phase != Phase::Idle && s.phase != Phase::Ended &&
             s.phase != Phase::Error;
  bool all_seen = true, all_ready = true;
  ForEachPeer([&](int, const PeerView& p) {
    if (p.left)
      return;
    all_seen = all_seen && p.seen;
    all_ready = all_ready && LockedFor(p.lock, NextGame());
  });
  l.connected = l.active && all_seen && !s.peer_left;
  l.in_match = InMatchPhase();
  l.disconnected = s.disconnected;
  l.desynced = s.desynced;
  l.desync_cancelled = s.desynced && s.desync_cancelled;
  l.quit_left = s.quit_left;
  l.quality_aborted = s.quality_aborted;
  l.quality_cause = s.quality_cause;
  l.early = !s.past_early || s.poor_start;
  l.local_port = s.mode == Mode::Network ? s.local_slot : -1;
  l.num_players = s.mode == Mode::Network ? ActivePlayers() : 0;
  l.game = NextGame();
  l.remote_ready = s.mode == Mode::Network && all_ready;
  l.setup_ready = s.setup.game != 0 && s.setup.game == l.game;
  if (l.setup_ready)
  {
    l.stage = s.setup.stage;
    l.asl = s.setup.asl;
    l.players = s.setup.players;
    l.teams = s.setup.teams;
    l.team_colors = s.setup.team_colors;
    l.restore = s.setup.restore;
  }
  l.last_winner = s.last_winner;
  l.session_wins = s.session_wins;
  l.stage_pickers = StagePickers();
  l.anyone_picks = s.net_opts.anyone_picks;
  if (l.anyone_picks)
    l.stages = AllowedStages();
  l.setup_error = s.setup_error;
  l.after_match = s.await_scene_exit;
  l.unheard = s.unheard_ports;
  l.pair_room = s.mode == Mode::Network && s.net_opts.pair_room;
  l.twos = Twos();
  if (l.twos && l.active && !l.in_match)
  {
    if (s.twos_ready_until && s.phase == Phase::Connected)
    {
      const auto left = std::chrono::duration_cast<std::chrono::milliseconds>(*s.twos_ready_until -
                                                                             Clock::now());
      l.ready_seconds = static_cast<u8>(std::clamp<s64>((left.count() + 999) / 1000, 0, 99));
    }
    if (s.local_slot >= 0 && s.local_slot < MAX_LOBBY_PLAYERS && LockedFor(s.local_lock, NextGame()))
      l.ready_ports |= static_cast<u8>(1u << s.local_slot);
    const auto& split = s.net_opts.twos_splits[TwosSplitFor(NextGame())];
    for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
      l.twos_teams[port] = split[port];
    ForEachPeer([&](int slot, const PeerView& p) {
      if (!p.left && LockedFor(p.lock, NextGame()))
        l.ready_ports |= static_cast<u8>(1u << slot);
    });
  }
  // The others' stage select cursors: heard in the last second (a state message comes every 50 ms).
  if (l.active && !l.in_match)
  {
    const auto now = Clock::now();
    ForEachPeer([&](int slot, const PeerView& p) {
      if (!p.left && p.results && slot < MAX_LOBBY_PLAYERS)
        l.results_ports |= static_cast<u8>(1u << slot);
      if (!p.left && p.sss_cursor.on && now - p.sss_cursor_at < std::chrono::seconds(1))
        l.sss_cursors[slot] = p.sss_cursor;
    });
  }
  return l;
}

std::optional<TwosEnd> TakeTwosEnd()
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  if (s.twos_end.kind == TwosEndKind::None)
    return std::nullopt;
  TwosEnd end = std::move(s.twos_end);
  s.twos_end = {};
  return end;
}

void TwosMatchOff(const std::string& match_id)
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  if (!Twos() || match_id.empty() || s.net_opts.replay_meta.match_id != match_id || s.match_index != 0 ||
      InMatchPhase() || s.phase == Phase::Ended || s.phase == Phase::Error || s.phase == Phase::Idle)
  {
    return;
  }
  INFO_LOG_FMT(BRAWLBACK, "gprb 2v2: match {} is off (another player's connect failed)", match_id);
  EndTwos(TwosEndKind::Search, "Couldn't connect");
}

const std::vector<u16>& DefaultStages()
{
  // Page 0 of Switch00.rss with the random bit set, slot -> srStageKind through its slot table:
  // Battlefield, Final Destination, Delfino's Secret, Luigi's Mansion, Metal Cavern, Bowser's
  // Castle, Temple of Time, Frigate Husk, Yoshi's Island, Wario Land, Fountain of Dreams,
  // Smashville, Green Hill Zone, Dream Land, Pokemon Stadium 2.
  static const std::vector<u16> stages{0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x09, 0x0C,
                                       0x0D, 0x1C, 0x1F, 0x21, 0x23, 0x2D, 0x2E};
  return stages;
}

bool InMatchPhase()
{
  return s.phase == Phase::Running || s.phase == Phase::Barrier || s.phase == Phase::Countdown ||
         s.phase == Phase::StartBarrier;
}

// A replay stopped in its match whose game has not left it yet (StopPlayback).
bool PlaybackStoppingLocked()
{
  return s.mode == Mode::Playback && s.pb.stopped && (InMatchPhase() || s.await_scene_exit);
}

void Stop()
{
  {
    std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
    // A replay is no online connection: the game's CLEANUP_CONNECTION (sent whenever it is on the
    // menus, e.g. on its way from the boot to the CSS a replay starts from) and the online
    // backend's stops leave it. StopPlayback ends it.
    if (s.mode == Mode::Playback)
      return;
    // Leaving tells the peer at once, so it does not wait for the 7.2 s silence timeout; a session
    // that gave up says why (OnPeerLeft reads it).
    SendLeave(s.phase == Phase::Error ? std::string_view(s.error) : std::string_view());
    s.quit_left = false;
    if (InMatchPhase())
    {
      // Ends on the CPU thread at the next loop top.
      s.end_reason = "stopped";
      s.mode = Mode::None;
    }
  }
  CloseNetwork();
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  if (!InMatchPhase())
  {
    s.mode = Mode::None;
    s.phase = Phase::Idle;
  }
}

// How the recorded game ended (ENDG): its end method and final frame.
void ReadPlaybackEnd(const std::string& endg, std::string* method, s64* final_frame)
{
  picojson::value e;
  if (endg.empty() || !picojson::parse(e, endg).empty() || !e.is<picojson::object>())
    return;
  const auto& eo = e.get<picojson::object>();
  if (const auto it = eo.find("endMethod"); it != eo.end() && it->second.is<std::string>())
    *method = it->second.get<std::string>().substr(0, 32);
  if (const auto it = eo.find("finalFrame"); it != eo.end())
  {
    if (const auto f = PeerData::JsonUInt(&it->second, Replay::MAX_FRAMES))
      *final_frame = static_cast<s64>(*f);
  }
}

std::optional<std::string> ArmPlayback(std::shared_ptr<const Replay::File> file, bool play_anyway,
                                       bool hold_at_end, bool live, bool catch_up, bool room_watch,
                                       bool preview, s64 preview_loop)
{
  if (!file)
    return "no replay";
  // Everything here comes from a file a stranger may have made: the setup is checked as the
  // host's control message is (PeerData.h), and only what a joiner takes from its host is used.
  picojson::value v;
  if (!PeerData::JsonSafeToParse(file->setup, 12) || !picojson::parse(v, file->setup).empty() ||
      !v.is<picojson::object>())
  {
    return "the replay has no match setup";
  }
  const auto& o = v.get<picojson::object>();
  const auto get = [&](const char* k) -> const picojson::value* {
    const auto it = o.find(k);
    return it == o.end() ? nullptr : &it->second;
  };
  State::Playback pb;
  pb.preview = preview && !live && !room_watch;
  pb.play_anyway = play_anyway || pb.preview;
  if (pb.preview && preview_loop >= 0 && static_cast<size_t>(preview_loop) < file->pads.size())
  {
    pb.loop_from = preview_loop;
    // A live preview is shown from its loop's first frame (after GO!, the camera on the fighter):
    // the frames before it run unseen, as a seek's, but for the last PREVIEW_DRAWN_BEFORE, drawn
    // at the console's speed so the picture is whole at that frame (PreviewLoopTop).
    pb.ff_until = file->first_frame + std::max<s64>(0, preview_loop - PREVIEW_DRAWN_BEFORE);
  }
  pb.hold_at_end = hold_at_end;
  // Who played and what, for the overlay (display only: cleaned and cut to length).
  {
    picojson::value info;
    if (PeerData::JsonSafeToParse(file->info, 12) && picojson::parse(info, file->info).empty() &&
        info.is<picojson::object>())
    {
      const auto& io = info.get<picojson::object>();
      const auto str = [&](const picojson::object& o, const char* k) {
        const auto it = o.find(k);
        return it != o.end() && it->second.is<std::string>() ? it->second.get<std::string>() : std::string();
      };
      if (const auto it = io.find("players"); it != io.end() && it->second.is<picojson::array>())
      {
        for (const auto& p : it->second.get<picojson::array>())
        {
          if (!p.is<picojson::object>())
            continue;
          const auto& po = p.get<picojson::object>();
          const auto port = po.find("port");
          const auto n = PeerData::JsonUInt(port != po.end() ? &port->second : nullptr, MAX_LOBBY_PLAYERS);
          if (!n || *n < 1)
            continue;
          const auto name = Online::ChatText::Clean(str(po, "displayName"), 16);
          pb.names[*n - 1] = name ? *name : fmt::format("P{}", *n);
          const auto ch = po.find("characterId");
          pb.chars[*n - 1] =
              static_cast<u8>(PeerData::JsonUInt(ch != po.end() ? &ch->second : nullptr, 0xFF).value_or(0xFF));
        }
      }
      const std::string mode = str(io, "mode");
      const auto game = io.find("gameIndex");
      const auto g = PeerData::JsonUInt(game != io.end() ? &game->second : nullptr, 255);
      const char* label = mode == "ranked"   ? "Ranked" :
                          mode == "unranked" ? "Unranked" :
                          mode == "direct"   ? "Direct" :
                          mode == "room"     ? "Room" :
                          mode == "teams"    ? "Teams" :
                          mode == "twos"     ? "2v2" :
                          mode == "offline"  ? "Offline" :
                                               "Replay";
      pb.title = g && *g && mode != "offline" ? fmt::format("{} - Game {}", label, *g) : std::string(label);
    }
  }
  const auto sim = pb.preview ? std::optional<u64>(Replay::SIM_VERSION) : PeerData::JsonUInt(get("sim"), 0xFFFFFFFF);
  if (!sim || (!Replay::SimVersionPlays(*sim) && !play_anyway))
  {
    return fmt::format("the replay was recorded with another version of the game's netcode ({}, "
                       "this one plays {})",
                       sim ? std::to_string(*sim) : std::string("unknown"), Replay::SIM_VERSION);
  }
  pb.sim = static_cast<u32>(*sim);
  const auto start = PeerData::JsonUInt(get("start_frame"), 600);
  const auto index = PeerData::JsonUInt(get("match_index"), 0xFFFFFFFF);
  const auto seed = PeerData::JsonUInt(get("seed"), 0xFFFFFFFF);
  const auto ports = PeerData::JsonUInt(get("ports"), 0xF);
  const auto local = PeerData::JsonUInt(get("local_slot"), MAX_LOBBY_PLAYERS - 1);
  // An offline game's own match setup: one player may have played alone (stamina, a CPU).
  if (const auto* x = get("offline"); x && !pb.preview && !live)
  {
    pb.offline = OfflineMatch::FromJson(x);
    if (!pb.offline || !ports || OfflineMatch::FighterPorts(pb.offline->mode_melee) != *ports)
      return "the replay's match setup is damaged";
  }
  if (!start || *start < 60 || !index || !seed || !ports || std::popcount(*ports) < (pb.offline ? 1 : 2) ||
      !local || !((*ports >> *local) & 1))
  {
    return "the replay's match setup is damaged";
  }
  pb.start_frame = static_cast<u32>(*start);
  pb.match_index = static_cast<u32>(*index);
  pb.seed = static_cast<u32>(*seed);
  pb.ports = static_cast<u32>(*ports);
  pb.local_slot = static_cast<int>(*local);
  const auto hex = [&](const char* k, size_t min, size_t max) -> std::optional<std::vector<u8>> {
    const auto* x = get(k);
    if (!x || !x->is<std::string>())
      return std::nullopt;
    const size_t n = x->get<std::string>().size() / 2;
    if (n < min || n > max)
      return std::nullopt;
    return PeerData::ParseHex(x->get<std::string>(), n);
  };
  auto init = hex("init", PeerData::INIT_BLOCK_SIZE, PeerData::INIT_BLOCK_SIZE);
  auto key = hex("setup_key", 1, 16 * 1024);
  // (Any plugin's SESSION: v9's 0x420 bytes since 2026-10-27, v13's 0x640 since bug #351,
  // PlaybackSession takes each size.)
  auto session = hex("session", Online::GameBridge::SESSION_MIN_SIZE, Online::GameBridge::SESSION_MAX_SIZE);
  // (A Wii's file of an offline game leaves it out: it all comes from "offline".)
  if (!session && !get("session") && pb.offline)
  {
    const auto& rule = pb.offline->set_rule;
    auto made = Online::GameBridge::OfflineSession(
        *pb.offline, std::any_of(rule.begin() + SPECIAL_ROWS_AT, rule.begin() + SPECIAL_ROWS_AT + SPECIAL_ROWS,
                                 [](u8 b) { return b != 0; }));
    if (made.size() >= Online::GameBridge::SESSION_MIN_SIZE)
      session = std::move(made);
  }
  auto sync = get("sync") ? SyncBlockFromJson(*get("sync")) : std::nullopt;
  auto tasks = get("tasks") ? TaskListsFromJson(*get("tasks")) : std::nullopt;
  if (pb.preview)
  {
    // Nothing of a recording: the game's own state plays (the barrier applies none of these).
    if (!init)
      init = std::vector<u8>(PeerData::INIT_BLOCK_SIZE, 0);
    if (!key)
      key = std::vector<u8>(1, 0);
    if (!sync)
      sync.emplace();
    if (!tasks)
      tasks.emplace();
  }
  if (!init || !key || !session || !sync || !tasks)
    return "the replay's match setup is damaged";
  pb.init = *init;
  if (const auto marks = PeerData::JsonUInt(get("item_marks"), 0xFF))
    pb.item_marks = static_cast<u8>(*marks);
  pb.setup_key = *key;
  pb.session = *session;
  pb.sync = *sync;
  pb.tasks = *tasks;
  pb.skins = {};
  if (const auto* x = get("match_setup"); x && x->is<picojson::object>())
    pb.skins = SetupSkins(x->get<picojson::object>());
  pb.song = static_cast<u32>(PeerData::JsonUInt(get("song"), 0xFFFFFFFF).value_or(0));
  if (const auto* x = get("sync_task_order"); x && x->is<bool>())
    pb.sync_task_order = x->get<bool>();
  if (pb.preview)
    pb.sync_task_order = false;
  pb.sums_every = static_cast<s64>(std::max<u64>(1, PeerData::JsonUInt(get("sums_every"), 60).value_or(1)));
  // The countdown's buttons (SIM_VERSION 2); a SIM_VERSION 1 file has none: its countdown ran
  // neutral.
  if (const auto* x = get("holds"); x && x->is<picojson::array>())
  {
    const auto& a = x->get<picojson::array>();
    if (a.size() != pb.holds.size())
      return "the replay's match setup is damaged";
    for (size_t i = 0; i < a.size(); ++i)
    {
      const auto n = PeerData::JsonUInt(&a[i], 0xFFFF);
      if (!n)
        return "the replay's match setup is damaged";
      pb.holds[i] = static_cast<u16>(*n & HOLD_MASK);
    }
  }
  // The countdown's live buttons (SIM_VERSION 5); none: its countdown ran with the holds alone.
  pb.cd_from = 0;
  pb.cd.clear();
  if (const auto* x = get("cd"); x && x->is<picojson::object>())
  {
    const auto& cd = x->get<picojson::object>();
    const auto from_it = cd.find("from");
    const auto a_it = cd.find("a");
    const auto from = PeerData::JsonUInt(from_it != cd.end() ? &from_it->second : nullptr, 0xFFFF);
    if (!from || *from < 1 || *from >= pb.start_frame || a_it == cd.end())
      return "the replay's match setup is damaged";
    const auto rows = CountdownAgreedFrom(&a_it->second, pb.start_frame - *from);
    if (!rows)
      return "the replay's match setup is damaged";
    pb.cd_from = static_cast<u32>(*from);
    pb.cd = *rows;
  }
  // A live game may be armed from its setup alone: its match loads while its first frames come,
  // and the barrier waits for them (PlaybackLoopTop).
  if (file->pads.empty() && !live)
    return "the replay has no frames";
  if (!file->pads.empty() && file->ports != pb.ports)
    return "the replay's frames do not match its players";
  ReadPlaybackEnd(file->endg, &pb.end_method, &pb.final_frame);
  pb.live = live;
  pb.catch_up_at_start = live && catch_up;
  pb.room_watch = room_watch;
  if (live)
  {
    // Its own copy, which ExtendPlayback grows; it starts by waiting for a buffer's frames.
    pb.live_file = std::make_shared<Replay::File>(*file);
    pb.file = pb.live_file;
    pb.buffering = true;
  }
  else
  {
    pb.file = std::move(file);
  }

  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  if (s.mode == Mode::Network && s.phase != Phase::Idle && s.phase != Phase::Ended &&
      s.phase != Phase::Error)
  {
    return "an online session is running";
  }
  if (s.mode == Mode::Playback && InMatchPhase())
    return "a replay is playing";
  if (PlaybackStoppingLocked())
    return "the last replay's match is still ending";
  CloseNetwork();
  pb.serial = s.pb.serial + 1;
  s.pb = std::move(pb);
  s_preview_pick = 0;  // (a pick for the replay before)
  s_walk = {};
  s.mode = Mode::Playback;
  s.phase = Phase::Armed;
  s.error.clear();
  s.did_frame0 = false;
  s.match_index = s.pb.match_index;
  s.session_seed = s.pb.seed;
  s.end_reason.clear();
  INFO_LOG_FMT(BRAWLBACK, "replay: armed ({} frames from frame {}, ports {:#x}, P{}'s file, end {}{}{})",
               s.pb.file->pads.size(), s.pb.file->first_frame, s.pb.ports, s.pb.local_slot + 1,
               s.pb.end_method.empty() ? "incomplete" : s.pb.end_method,
               s.pb.play_anyway ? ", played anyway" : "", s.pb.live ? ", live" : "");
  return std::nullopt;
}

// What a live file read again has past `have` (under s.mutex).
void ExtendLiveFile(Replay::File& have, const Replay::File& file)
{
  auto& pb = s.pb;
  const size_t n = have.pads.size();
  if (file.pads.size() > n)
  {
    have.pads.insert(have.pads.end(), file.pads.begin() + n, file.pads.end());
    have.checksums.insert(have.checksums.end(), file.checksums.begin() + n, file.checksums.end());
    for (const auto& p : file.parts)
    {
      if (have.parts.empty() || p.frame > have.parts.back().frame)
        have.parts.push_back(p);
    }
  }
  for (size_t i = have.events.size(); i < file.events.size(); ++i)
    have.events.push_back(file.events[i]);
  if (have.endg.empty() && !file.endg.empty())
  {
    have.endg = file.endg;
    ReadPlaybackEnd(have.endg, &pb.end_method, &pb.final_frame);
    INFO_LOG_FMT(BRAWLBACK, "replay: the live game ended ({}, {} frames)",
                 pb.end_method.empty() ? "no end method" : pb.end_method, have.pads.size());
  }
}

void ExtendPlayback(std::shared_ptr<const Replay::File> file, bool hold_at_end, bool cut)
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  auto& pb = s.pb;
  if (s.mode != Mode::Playback || !pb.live || !pb.live_file)
    return;
  Replay::File& have = *pb.live_file;
  // A game armed from its setup alone: its first frames say where its frames start.
  if (file && have.pads.empty() && !file->pads.empty() && file->uid == have.uid &&
      file->ports == pb.ports)
  {
    have.first_frame = file->first_frame;
    have.ports = file->ports;
  }
  if (file && (file->uid != have.uid || file->first_frame != have.first_frame ||
               file->ports != have.ports || file->checksums.size() != file->pads.size()))
  {
    WARN_LOG_FMT(BRAWLBACK, "replay: the live file changed under playback; not followed");
    file = nullptr;
  }
  if (file)
    ExtendLiveFile(have, *file);
  if (cut && !pb.cut)
  {
    pb.cut = true;
    INFO_LOG_FMT(BRAWLBACK, "replay: the live game was cut after {} frames", have.pads.size());
  }
  if (pb.hold_at_end != hold_at_end)
  {
    pb.hold_at_end = hold_at_end;
    // Held at the end for the set's next game, which has come: the match ends and it plays.
    if (!hold_at_end && pb.at_end)
      pb.paused = false;
  }
  s_pb_wake.notify_all();
}

void SetPlaybackBanner(std::string text)
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  s.pb.banner = std::move(text);
}

// Under s.mutex: a highlight's clip (SetPlaybackClip, a mark's click).
void StartClip(s64 start, s64 end, bool record)
{
  auto& pb = s.pb;
  const s64 first = pb.file->first_frame;
  start = std::clamp<s64>(start, first, Replay::MAX_FRAMES);
  pb.clip_start = start;
  pb.clip_end = std::max(end, start);
  pb.clip_done = false;
  pb.clip_armed = true;
  pb.clip_ff = true;
  pb.clip_record = record;
  pb.clip_recording = false;
  pb.paused = false;
  pb.step = 0;
  pb.seek_to = start;
  ++pb.controls;
  INFO_LOG_FMT(BRAWLBACK, "replay: clip {}-{}{}", start, pb.clip_end, record ? " (rendered)" : "");
}

bool SetPlaybackClip(s64 start, s64 end, bool record)
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  auto& pb = s.pb;
  if (s.mode != Mode::Playback || !pb.file || pb.stopped || pb.live)
    return false;
  StartClip(start, end, record);
  s_pb_wake.notify_all();
  return true;
}

void SetPlaybackMarks(std::vector<PlaybackMark> marks)
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  if (s.mode == Mode::Playback && s.pb.file)
    s.pb.marks = std::move(marks);
}

bool PreviewShown()
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  return s.mode == Mode::Playback && s.pb.file && s.pb.preview && s.pb.preview_shown;
}

void SetPreviewFighter(int port, u8 kind, u8 costume)
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  if (s.mode != Mode::Playback || !s.pb.file || !s.pb.preview || port < 0 || port >= MAX_LOBBY_PLAYERS)
    return;
  s_preview_pick = PREVIEW_PICKED | static_cast<u32>(port) << 16 | static_cast<u32>(kind) << 8 | costume;
  s_pb_wake.notify_all();
}

void SetPreviewStill(bool still)
{
  s_preview_still = still;
}

void SetPlaybackStop(s64 end)
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  auto& pb = s.pb;
  if (s.mode != Mode::Playback || !pb.file)
    return;
  pb.stop_end = end;
  // (Set from where it is shown: a line ahead of it pauses there.)
  const s64 shown = s.phase == Phase::Running ? PlaybackShown() : static_cast<s64>(pb.file->first_frame);
  const s64 from = pb.seek_to >= 0 ? pb.seek_to : shown;
  pb.stop_armed = end >= 0 && from <= end;
  s_pb_wake.notify_all();
}

void PlaybackControl(PlaybackCommand command, double arg)
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  auto& pb = s.pb;
  if (s.mode != Mode::Playback || !pb.file || (s.phase != Phase::Running && s.phase != Phase::Countdown))
    return;
  const s64 shown = s.phase == Phase::Running ? PlaybackShown() : static_cast<s64>(pb.file->first_frame);
  static constexpr std::array<double, 6> SPEEDS{0.25, 0.5, 0.75, 1.0, 1.5, 2.0};
  ++pb.controls;
  // Any other control stops a catch-up to the live edge where it is (GoLive starts it again), Go
  // Live's seek to the edge too when the loop has not taken it yet.
  if (command != PlaybackCommand::GoLive && pb.catch_up)
  {
    pb.catch_up = false;
    pb.ff_until = -1;
    pb.seek_to = -1;
  }
  switch (command)
  {
  case PlaybackCommand::PlayHighlight:
  {
    // (A clip being rendered is never one of them: the render Dolphin has no marks. Spectating,
    // the marks are clips saved while watching, behind the live edge.)
    const double i = std::isfinite(arg) ? arg : -1.0;
    if (i < 0 || i >= static_cast<double>(pb.marks.size()) || pb.clip_record)
      break;
    const PlaybackMark mark = pb.marks[static_cast<size_t>(i)];
    StartClip(mark.start, mark.end, false);
    pb.mark_pick = mark.item;
    ++pb.mark_picks;
    break;
  }
  case PlaybackCommand::GoLive:
    if (!pb.live)
      break;
    pb.paused = false;
    pb.step = 0;
    pb.speed = 1.0;
    if (PlaybackComplete())
    {
      pb.seek_to = PlaybackLast();
      break;
    }
    // A seek to the edge (from a keyframe when one is nearer), which the catch-up then follows.
    pb.seek_to = LiveEdge();
    pb.catch_up = true;
    pb.catch_frames = 0;
    pb.catch_rate = 0;
    break;
  case PlaybackCommand::TogglePause:
    pb.paused = !pb.paused;
    pb.step = 0;
    break;
  case PlaybackCommand::Pause:
    pb.paused = true;
    pb.step = 0;
    break;
  case PlaybackCommand::Play:
    pb.paused = false;
    break;
  case PlaybackCommand::StepForward:
    pb.paused = true;
    ++pb.step;
    break;
  case PlaybackCommand::StepBack:
    pb.paused = true;
    pb.step = 0;
    pb.seek_to = std::max<s64>((pb.seek_to >= 0 ? pb.seek_to : shown) - 1, pb.file->first_frame);
    break;
  case PlaybackCommand::Jump:
    if (std::isfinite(arg))
    {
      pb.seek_to = std::max<s64>((pb.seek_to >= 0 ? pb.seek_to : shown) +
                                     static_cast<s64>(std::clamp(arg, -3600.0, 3600.0) * 60),
                                 pb.file->first_frame);
    }
    break;
  case PlaybackCommand::Seek:
    if (std::isfinite(arg))
      pb.seek_to = static_cast<s64>(std::clamp(arg, 0.0, static_cast<double>(Replay::MAX_FRAMES)));
    break;
  case PlaybackCommand::Speed:
    if (std::isfinite(arg))
      pb.speed = std::clamp(arg, 0.25, 2.0);
    break;
  case PlaybackCommand::Faster:
  case PlaybackCommand::Slower:
  {
    size_t i = 0;
    while (i + 1 < SPEEDS.size() && SPEEDS[i] < pb.speed - 1e-6)
      ++i;
    if (command == PlaybackCommand::Faster && i + 1 < SPEEDS.size() && SPEEDS[i] <= pb.speed + 1e-6)
      ++i;
    else if (command == PlaybackCommand::Slower && i > 0)
      --i;
    pb.speed = SPEEDS[i];
    OSD::AddMessage(fmt::format("Speed {}x", pb.speed), OSD::Duration::SHORT);
    break;
  }
  }
  // A live playback seeks no further than the live edge (past it there is nothing to play yet but
  // the buffer): a seek or jump that gets there is Go Live, which then follows the moving edge.
  if ((command == PlaybackCommand::Seek || command == PlaybackCommand::Jump) && pb.live &&
      !PlaybackComplete() && pb.seek_to >= LiveEdge() - LIVE_NEAR)
  {
    pb.seek_to = LiveEdge();
    pb.paused = false;
    pb.step = 0;
    pb.speed = 1.0;
    pb.catch_up = true;
    pb.catch_frames = 0;
    pb.catch_rate = 0;
  }
  s_pb_wake.notify_all();
}

PlaybackInfo GetPlaybackInfo()
{
  PlaybackInfo info;
  std::unique_lock<std::recursive_timed_mutex> lk(s.mutex, std::chrono::milliseconds(5));
  if (!lk.owns_lock())
  {
    info.busy = true;
    return info;
  }
  if (s.mode != Mode::Playback || !s.pb.file || !s.pb.started ||
      (s.phase != Phase::Running && s.phase != Phase::Countdown))
  {
    return info;
  }
  const auto& file = *s.pb.file;
  info.active = true;
  info.first = file.first_frame;
  info.last = file.first_frame + static_cast<s64>(file.pads.size()) - 1;
  info.shown = s.phase == Phase::Running ? std::max<s64>(PlaybackShown(), info.first) : info.first;
  info.paused = s.pb.paused;
  info.at_end = s.pb.at_end;
  info.seeking = s.pb.seek_to >= 0 || s.pb.ff_until >= 0;
  info.speed = s.pb.speed;
  info.desync_frame = s.pb.desync_frame;
  info.title = s.pb.title;
  info.names = s.pb.names;
  info.chars = s.pb.chars;
  info.keyframes = s.pb_keys->Count();
  info.live = s.pb.live;
  if (s.pb.live)
  {
    info.ended = PlaybackComplete();
    info.live_edge = LiveEdge();
    info.buffering = s.pb.buffering;
    info.catching_up = s.pb.catch_up;
    info.catch_rate = s.pb.catch_rate;
    info.catch_from = s.pb.catch_frames > 0 ? s.pb.catch_from : -1;
    info.at_live = !info.ended && !s.pb.paused && !s.pb.catch_up && s.pb.seek_to < 0 &&
                   info.shown >= info.live_edge - LIVE_NEAR;
  }
  info.banner = s.pb.banner;
  info.marks = s.pb.marks;
  info.clip_start = s.pb.clip_end >= 0 ? s.pb.clip_start : -1;
  info.clip_end = s.pb.clip_end;
  info.clip_armed = s.pb.clip_armed && s.pb.clip_end >= 0;
  info.stop_end = s.pb.stop_end;
  return info;
}

void StopPlayback()
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  if (s.mode != Mode::Playback)
    return;
  // The game must leave a match it is in, or on its way into, before another replay can start
  // (spectating, the user 2026-10-14: another game picked while one played was armed into the
  // match still running, never passed its barrier, and the first game's match stayed on screen).
  // Left to itself (no session, nothing DISCONNECTED or quit) the game plays such a match on.
  if (InMatchPhase())
  {
    // Ends on the CPU thread at the next loop top (OnLoopTop).
    s.pb.stopped = true;
    s_pb_wake.notify_all();
    return;
  }
  if (s.phase == Phase::Armed && s.did_frame0)
  {
    // Seeded, its match on the way: nothing runs yet; the game quits it once in it.
    s.pb.stopped = true;
    s.pb.end_quit_left = true;
    s.phase = Phase::Ended;
    s.await_scene_exit = true;
    INFO_LOG_FMT(BRAWLBACK, "replay: stopped on the way into its match");
    return;
  }
  s.mode = Mode::None;
  s.phase = Phase::Idle;
}

bool PlaybackStopping()
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  return PlaybackStoppingLocked();
}

PlaybackView GetPlaybackView()
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  PlaybackView v;
  if (s.mode != Mode::Playback)
    return v;
  v.active = true;
  v.serial = s.pb.serial;
  v.session = s.pb.session;
  v.local_port = s.pb.local_slot;
  v.in_match = InMatchPhase();
  v.disconnected = s.pb.end_disconnected;
  v.desynced = s.pb.end_desynced;
  v.quit_left = s.pb.end_quit_left;
  v.room_watch = s.pb.room_watch;
  v.starting = s.phase == Phase::Armed && !s.pb.stopped && !s.await_scene_exit;
  v.stopping = PlaybackStoppingLocked();
  v.live = s.pb.live;
  v.buffering = s.pb.buffering;
  v.skins = s.pb.skins;
  v.offline = s.pb.offline.has_value();
  v.stage_clock = s.pb.offline ? s.pb.offline->clock : 0;
  // A game being watched has the watcher's own music, by their own odds (bug report #1185): the
  // players' song is nearly always one of the game's, which the watcher's list has too, switched off.
  v.song = s.pb.live || s.pb.room_watch ? 0 : s.pb.song;
  return v;
}

picojson::object PlaybackStatus()
{
  std::unique_lock<std::recursive_timed_mutex> lk(s.mutex, std::chrono::milliseconds(1000));
  picojson::object o;
  if (!lk.owns_lock())
  {
    o["busy"] = picojson::value(true);
    return o;
  }
  const bool playback = s.mode == Mode::Playback;
  o["active"] = picojson::value(playback);
  o["phase"] = picojson::value(PhaseName(s.phase));
  o["serial"] = picojson::value(static_cast<double>(s.pb.serial));
  o["started"] = picojson::value(s.pb.started);
  o["finished"] = picojson::value(s.pb.finished);
  o["error"] = picojson::value(s.pb.error);
  // (No further than the file's last frame, as "shown": its ending plays after that.)
  o["frame"] = picojson::value(static_cast<double>(
      !playback ? -1 : s.pb.file && !s.pb.file->pads.empty() && s.pb.loop_from < 0 ?
                  std::min<s64>(s.current_frame, PlaybackLast()) : s.current_frame));
  if (s.pb.file)
  {
    o["first_frame"] = picojson::value(static_cast<double>(s.pb.file->first_frame));
    // (first_frame - 1 while a live game armed from its setup has no frames yet)
    o["last_frame"] = picojson::value(static_cast<double>(PlaybackLast()));
  }
  o["final_frame"] = picojson::value(static_cast<double>(s.pb.final_frame));
  o["frames_checked"] = picojson::value(static_cast<double>(s.pb.frames_checked));
  o["desync_frame"] = picojson::value(static_cast<double>(s.pb.desync_frame));
  o["desync"] = picojson::value(s.pb.desync_text);
  o["end_method"] = picojson::value(s.pb.end_method);
  o["play_anyway"] = picojson::value(s.pb.play_anyway);
  o["paused"] = picojson::value(s.pb.paused);
  o["speed"] = picojson::value(s.pb.speed);
  o["at_end"] = picojson::value(s.pb.at_end);
  o["seeking"] = picojson::value(s.pb.seek_to >= 0 || s.pb.ff_until >= 0);
  o["clip_start"] = picojson::value(static_cast<double>(s.pb.clip_start));
  o["clip_end"] = picojson::value(static_cast<double>(s.pb.clip_end));
  o["clip_done"] = picojson::value(s.pb.clip_done);
  o["hung"] = picojson::value(s.pb.hung);
  o["clip_armed"] = picojson::value(s.pb.clip_armed);
  o["stop_end"] = picojson::value(static_cast<double>(s.pb.stop_end));
  o["seek_redraws"] =
      picojson::value(static_cast<double>(s_unshown_redraws.load(std::memory_order_relaxed)));
  o["stop_armed"] = picojson::value(s.pb.stop_armed);
  o["highlight_picks"] = picojson::value(static_cast<double>(s.pb.mark_picks));
  o["highlight_pick"] = picojson::value(static_cast<double>(s.pb.mark_pick));
  o["shown"] = picojson::value(static_cast<double>(
      playback && s.pb.file && s.phase == Phase::Running ? PlaybackShown() : -1));
  o["keyframes"] = picojson::value(static_cast<double>(s.pb_keys->Count()));
  o["keyframe_bytes"] = picojson::value(static_cast<double>(s.pb_keys->Bytes()));
  o["live"] = picojson::value(s.pb.live);
  o["controls"] = picojson::value(static_cast<double>(s.pb.controls));
  if (playback && s.pb.live && s.pb.file)
  {
    o["complete"] = picojson::value(PlaybackComplete());
    o["live_edge"] = picojson::value(static_cast<double>(LiveEdge()));
    o["buffering"] = picojson::value(s.pb.buffering);
    o["catching_up"] = picojson::value(s.pb.catch_up);
    o["join_catch_up"] = picojson::value(s.pb.join_catch_up);
    o["catch_rate"] = picojson::value(s.pb.catch_rate);
  }
  return o;
}

picojson::value Status()
{
  std::unique_lock<std::recursive_timed_mutex> lk(s.mutex, std::chrono::milliseconds(1000));
  picojson::object o;
  o["cpu_where"] = picojson::value(std::string(s.cpu_where.load()));
  o["cpu_frame"] = picojson::value(static_cast<double>(s.cpu_frame.load()));
  if (!lk.owns_lock())
  {
    o["busy"] = picojson::value(true);
    o["phase"] = picojson::value(PhaseName(s.phase));
    o["current_frame"] = picojson::value(static_cast<double>(s.cpu_frame.load()));
    o["desync_log"] = picojson::value(picojson::array());
    return picojson::value(o);
  }
  o["mode"] = picojson::value(s.mode == Mode::SyncTest ? "synctest" :
                              s.mode == Mode::Network  ? "network" :
                              s.mode == Mode::Playback ? "playback" :
                                                         "none");
  o["phase"] = picojson::value(PhaseName(s.phase));
  o["error"] = picojson::value(s.error);
  o["disconnected"] = picojson::value(s.disconnected);
  o["desynced"] = picojson::value(s.desynced);
  o["session_desyncs"] = picojson::value(static_cast<double>(s.session_desyncs));
  o["desync_cancelled"] = picojson::value(s.desync_cancelled);
  o["peer_left"] = picojson::value(s.peer_left);
  o["quality_aborted"] = picojson::value(s.quality_aborted);
  o["quality_debt"] = picojson::value(static_cast<double>(s.quality_debt));
  o["role"] = picojson::value(s.mode == Mode::Network ? (IsHost() ? "host" : "joiner") : "");
  o["match_index"] = picojson::value(static_cast<double>(s.match_index));
  o["current_frame"] = picojson::value(static_cast<double>(s.current_frame));
  o["frames"] = picojson::value(static_cast<double>(s.frames));
  o["rollbacks"] = picojson::value(static_cast<double>(s.rollbacks));
  o["max_rollback_frames"] = picojson::value(static_cast<double>(s.max_rollback));
  o["frames_resimulated"] = picojson::value(static_cast<double>(s.frames_resimulated));
  o["resimulations_skipped"] = picojson::value(static_cast<double>(s.frames_skipped));
  o["resim_hidden_passes"] = picojson::value(static_cast<double>(ResimHide::s_passes));
  o["snapshots_skipped"] = picojson::value(static_cast<double>(s.snapshots_skipped));
  o["snapshots_taken_late"] = picojson::value(static_cast<double>(s.snapshots_taken_late));
  o["loads_without_slot"] = picojson::value(static_cast<double>(s.loads_without_slot));
  o["stall_polls"] = picojson::value(static_cast<double>(s.stall_polls));
  o["desyncs_detected"] = picojson::value(static_cast<double>(s.desyncs));
  o["last_desync_frame"] = picojson::value(static_cast<double>(s.last_desync_frame));
  o["region_mismatches"] = picojson::value(static_cast<double>(s.region_mismatches));
  picojson::array log;
  for (const auto& l : s.region_mismatch_log)
    log.emplace_back(l);
  o["region_mismatch_log"] = picojson::value(log);
  picojson::array dlog;
  for (const auto& l : s.desync_log)
    dlog.emplace_back(l);
  o["desync_log"] = picojson::value(dlog);
  o["frames_ahead"] = picojson::value(static_cast<double>(s.frames_ahead));
  o["time_sync_speed"] = picojson::value(s.speed_factor);
  o["following_peer"] = picojson::value(s.following);
  o["peer_fps"] = picojson::value(s.peer_fps);
  o["behind"] = picojson::value(s.behind);
  o["peer_behind"] = picojson::value(PeerBehind());
  o["region_bytes"] = picojson::value(static_cast<double>(s.region_bytes));
  o["region_ranges"] = picojson::value(static_cast<double>(s.ranges.size()));
  o["end_reason"] = picojson::value(s.end_reason);
  o["end_game_frame"] = picojson::value(static_cast<double>(s.end_game_frame));
  o["game_set_frame"] = picojson::value(static_cast<double>(s.game_set_frame));
  o["local_quit_frame"] = picojson::value(static_cast<double>(s.local_quit_frame));
  o["quit_left"] = picojson::value(s.quit_left);
  // A desync where the game starts again: our checksums wait for the restart's setup, and the
  // restart's values once it is set up (the setup's game, "restore").
  o["recovery_pending"] = picojson::value(s.recovery.pending);
  if (s.setup.restore.valid)
  {
    const Restore& r = s.setup.restore;
    picojson::object ro;
    ro["game"] = picojson::value(static_cast<double>(s.setup.game));
    ro["frame"] = picojson::value(static_cast<double>(r.frame));
    ro["checksum"] = picojson::value(static_cast<double>(r.checksum));
    picojson::array stocks, damage;
    for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
    {
      stocks.emplace_back(static_cast<double>(r.stocks[port]));
      damage.emplace_back(static_cast<double>(r.damage[port]));
    }
    ro["stocks"] = picojson::value(stocks);
    ro["damage"] = picojson::value(damage);
    ro["frames_left"] = picojson::value(static_cast<double>(r.frames_left));
    o["restore"] = picojson::value(ro);
  }
  o["sound_allocs"] = picojson::value(static_cast<double>(s.sound_allocs));
  o["resim_sound_allocs"] = picojson::value(static_cast<double>(s.resim_sound_allocs));
  o["suppressed_sound_allocs"] = picojson::value(static_cast<double>(s.suppressed_sound_allocs));
  o["sound_reattached"] = picojson::value(static_cast<double>(s.sound_reattached));
  o["sound_reattach_gone"] = picojson::value(static_cast<double>(s.sound_reattach_gone));
  o["sound_stopped"] = picojson::value(static_cast<double>(s.sound_stopped));
  o["sound_stop_gone"] = picojson::value(static_cast<double>(s.sound_stop_gone));
  o["sound_moved"] = picojson::value(static_cast<double>(s.sound_moved));
  o["tune_restores"] = picojson::value(static_cast<double>(s.tune_restores));
  o["tune_restarts"] = picojson::value(static_cast<double>(s.tune_restarts));
  o["sound_stops_ignored"] = picojson::value(static_cast<double>(s.sound_stops_ignored));
  o["sound_stops_for_slot"] = picojson::value(static_cast<double>(s.sound_stops_for_slot));
  o["io_waits"] = picojson::value(static_cast<double>(s.io_waits));
  o["sound_waits"] = picojson::value(static_cast<double>(s.sound_waits));
  o["io_wait_retraces"] = picojson::value(static_cast<double>(s.io_wait_retraces));
  o["io_wait_timeouts"] = picojson::value(static_cast<double>(s.io_wait_timeouts));
  o["io_wait_ms"] = picojson::value(s.io_wait_ms);
  o["io_wait_ms_max"] = picojson::value(s.io_wait_ms_max);
  o["sound_gone_why"] = picojson::value(picojson::array{
      picojson::value(static_cast<double>(s.snd_gone_why[0])),
      picojson::value(static_cast<double>(s.snd_gone_why[1])),
      picojson::value(static_cast<double>(s.snd_gone_why[2]))});
  o["await_scene_exit"] = picojson::value(s.await_scene_exit);
  o["mispredicted_passes"] = picojson::value(static_cast<double>(s.mispredicted_passes));
  {
    picojson::object pops;
    pops["compared"] = picojson::value(static_cast<double>(s.pops.compared));
    pops["action"] = picojson::value(static_cast<double>(s.pops.action));
    pops["moved"] = picojson::value(static_cast<double>(s.pops.moved));
    pops["move_sum"] = picojson::value(s.pops.move_sum);
    pops["move_max"] = picojson::value(s.pops.move_max);
    o["pops"] = picojson::value(pops);
  }
  o["suggest"] = SuggestStatsJson();
  {
    picojson::object skipped;
    for (const auto& [phys, n] : BrawlOnline::GetEngine().PartialGranuleSkips())
      skipped[fmt::format("{:08x}", phys | 0x80000000u)] = picojson::value(static_cast<double>(n));
    o["partial_granule_skips"] = picojson::value(skipped);
  }
  for (const auto& [key, value] : BrawlOnline::GetEngine().SnapshotStats())
    o[key] = picojson::value(value);
  o["frame_cost"] = FrameCostJson();
  if (s.mode == Mode::Network)
  {
    // Every other player ("peers", by port), and the first of them as "peer" (a 1v1's peer).
    picojson::array peers;
    picojson::object first;
    ForEachPeer([&](int slot, const PeerView& q) {
      picojson::object p;
      p["slot"] = picojson::value(static_cast<double>(slot));
      p["seen"] = picojson::value(q.seen);
      p["name"] = picojson::value(q.name);
      p["selections"] = picojson::value(q.selections);
      p["at_s"] = picojson::value(q.at_s);
      p["rtt_ms"] = picojson::value(q.rtt_ms);
      p["setup_hash"] = picojson::value(fmt::format("{:016x}", q.setup_hash));
      p["left"] = picojson::value(q.left);
      p["left_reason"] = picojson::value(q.left_reason);
      p["confirmed"] = picojson::value(q.confirmed);
      p["address"] = picojson::value(q.ip ? EndpointText(*q.ip, q.port) : std::string());
      p["address6"] = picojson::value(q.ip6 ? EndpointText(*q.ip6, q.port6) : std::string());
      p["path"] = picojson::value(q.via6 && q.ip6 ? "ipv6" : "ipv4");
      p["spare_port"] = picojson::value(static_cast<double>(q.on_spare ? q.spare_port : 0));
      p["moved_port"] = picojson::value(static_cast<double>(q.moved ? q.moved_port : 0));
      p["path_switches"] = picojson::value(static_cast<double>(q.path_switches));
      p["both_paths"] = picojson::value(static_cast<double>(q.both_paths));
      p["handle"] = picojson::value(static_cast<double>(q.handle));
      p["gekko_dropped"] = picojson::value(q.gekko_dropped);
      p["gone_frame"] = picojson::value(static_cast<double>(q.gone_frame));
      p["lock"] = LockJson(q.lock);
      if (q.seen)
      {
        p["last_heard_ms"] = picojson::value(static_cast<double>(
            std::chrono::duration_cast<std::chrono::milliseconds>(Clock::now() - q.last_heard)
                .count()));
      }
      if (first.empty())
        first = p;
      peers.emplace_back(p);
    });
    o["peer"] = picojson::value(first);
    o["peers"] = picojson::value(peers);
    o["local_slot"] = picojson::value(static_cast<double>(s.local_slot));
    o["host_slot"] = picojson::value(static_cast<double>(HostSlot()));
    o["players"] = picojson::value(static_cast<double>(ActivePlayers()));
    o["match_ports"] = picojson::value(static_cast<double>(s.match_ports));
    o["num_players"] = picojson::value(static_cast<double>(s.num_players));
    o["gone_flag_addr"] = picojson::value(static_cast<double>(s.gone_addr));
    picojson::array gone;
    for (const u8 g : s.gone_written)
      gone.emplace_back(static_cast<double>(g));
    o["gone_flags"] = picojson::value(gone);
    o["foreign_packets"] = picojson::value(static_cast<double>(s.foreign_packets));
    o["selections"] = picojson::value(s.local_selections);
    o["setup_hash"] = picojson::value(fmt::format("{:016x}", s.setup_hash));
    o["input_delay"] = picojson::value(static_cast<double>(s.input_delay));
    o["delay_profile"] = picojson::value(DelayLevelName(OwnDelayLevel()));
    picojson::object lobby;
    lobby["game"] = picojson::value(static_cast<double>(NextGame()));
    lobby["lock"] = LockJson(s.local_lock);
    const int fp = FirstPeer();
    lobby["peer_lock"] = LockJson(fp >= 0 ? s.peers[fp].lock : LockIn{});
    lobby["setup"] = SetupJson(s.setup);
    lobby["last_winner"] = picojson::value(static_cast<double>(s.last_winner));
    lobby["stage_pickers"] = picojson::value(static_cast<double>(StagePickers()));
    lobby["anyone_picks"] = picojson::value(s.net_opts.anyone_picks);
    lobby["setup_error"] = picojson::value(static_cast<double>(s.setup_error));
    lobby["teams"] = picojson::value(s.net_opts.teams);
    lobby["team_colors"] = picojson::value(s.net_opts.team_colors);
    lobby["last_stage"] = picojson::value(static_cast<double>(s.last_stage));
    picojson::array stages;
    for (const u16 st : AllowedStages())
      stages.emplace_back(static_cast<double>(st));
    lobby["stages"] = picojson::value(stages);
    lobby["stages_from_server"] = picojson::value(!s.net_opts.stages.empty());
    lobby["pick_from_stages"] = picojson::value(s.net_opts.pick_from_stages);
    lobby["alternate_stages"] = picojson::value(s.net_opts.alternate_stages);
    o["lobby"] = picojson::value(lobby);
    o["local_port"] = picojson::value(
        static_cast<double>(s.socket ? s.socket->getLocalPort() : 0));
    o["ipv6"] = picojson::value(s.socket6 != nullptr);
  }
  return picojson::value(o);
}

picojson::value Checksums(s64 since)
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  std::vector<FrameRecord> rows;
  for (const auto& r : s.history)
  {
    if (r.frame >= since && r.frame >= 0)
      rows.push_back(r);
  }
  std::sort(rows.begin(), rows.end(),
            [](const FrameRecord& a, const FrameRecord& b) { return a.frame < b.frame; });
  picojson::array out;
  for (const auto& r : rows)
  {
    picojson::array row;
    row.emplace_back(static_cast<double>(r.frame));
    row.emplace_back(static_cast<double>(r.checksum));
    for (u32 v : r.rng)
      row.emplace_back(static_cast<double>(v));
    row.emplace_back(static_cast<double>(r.fighters_crc));
    row.emplace_back(fmt::format("{:016x}", r.region_hash));
    row.emplace_back(static_cast<double>(r.game_set));
    out.emplace_back(row);
  }
  picojson::object o;
  o["rows"] = picojson::value(out);
  o["current_frame"] = picojson::value(static_cast<double>(s.current_frame));
  return picojson::value(o);
}

// ---------------------------------------------------------------------------------------------
// CPU-thread hooks


enum class MatchStart
{
  Done,
  Stopped,  // the emulation is stopping (the joiner was waiting for the host's setup)
  Error,
};

// What every other player has told us, for the logs while a barrier waits (under s.mutex).
std::string WaitText()
{
  std::string out;
  const auto now = Clock::now();
  const int host = HostSlot();
  ForEachPeer([&](int slot, const PeerView& p) {
    if (!out.empty())
      out += "; ";
    out += fmt::format("P{} ({}{})", slot + 1, p.name, slot == host ? ", host" : "");
    if (p.left)
    {
      out += fmt::format(" left: {}", p.left_reason);
      return;
    }
    if (!p.seen)
    {
      out += " never heard";
      return;
    }
    out += fmt::format(" heard {:.0f} ms ago, at_s {}, applied {}, at_start {}, go {}, "
                       "setup {:016x}, hold {}",
                       std::chrono::duration<double, std::milli>(now - p.last_heard).count(),
                       p.at_s, p.applied, p.at_start, p.go, p.setup_hash, p.hold_valid);
    if (slot == host)
    {
      out += fmt::format(", init for match {}, sync {}, ports {:#x}, task order {}, holds {}",
                         p.init_match, p.sync.valid, p.match_ports, p.task_order_valid,
                         p.holds_valid);
    }
    // GekkoNet's handshake not done (bug reports #763/#764: a pair whose every Direct and room
    // game stood at the start barrier, each hearing the other's state messages every 20 ms):
    // whether its datagrams leave and arrive, so the next report shows which way they are lost.
    if (s.gekko && !s.gekko_started && slot >= 0 && slot < MAX_LOBBY_PLAYERS)
    {
      out += fmt::format(", GekkoNet datagrams since its session was made: sent {}, received {} "
                         "(sends the socket refused, all along: {})",
                         s_tx[slot].gekko.load() - s.gekko_tx_at_create[slot],
                         p.rx_gekko - s.gekko_rx_at_create[slot], s_tx[slot].failed.load());
      if (p.handle >= 0)
      {
        GekkoNetworkStats st{};
        gekko_network_stats(s.gekko, p.handle, &st);
        out += fmt::format(", GekkoNet received {:.1f} KB, dropped {}", st.kb_received,
                           st.dropped_packets);
      }
    }
  });
  if (s.gekko && !s.gekko_started && s.foreign_packets > 0)
  {
    out += fmt::format("; {} datagrams from elsewhere (the first from {})", s.foreign_packets,
                       s.first_foreign);
  }
  return out;
}

// Every WAIT_LOG_INTERVAL of a barrier's wait: what it still waits for (under s.mutex).
void LogWait(std::string_view where, Clock::time_point since)
{
  // Every round of the waits that block in one loop top call (the barriers, the host's setup):
  // waiting on the peer, the game still runs (Online/GameAlive.h).
  Online::GameAlive::Beat();
  const auto waited = Clock::now() - since;
  if (waited < WAIT_LOG_INTERVAL * (s.wait_logs + 1))
    return;
  ++s.wait_logs;
  WARN_LOG_FMT(BRAWLBACK, "gprb: {:.0f} s {} (P{}{}, match {}); {}",
               std::chrono::duration<double>(waited).count(), where, s.local_slot + 1,
               IsHost() ? ", host" : fmt::format(", applied {}", s.applied), s.match_index,
               WaitText());
}

// Which players a wait on the way into a match stands still on.
enum class WaitOn
{
  Host,          // the joiner's wait for the host's setup
  Barrier,       // the players not at the barrier yet
  StartBarrier,  // the players not at the start barrier yet
};

// Every round of a wait the game stands still in on the way into a match (the joiner's for the
// host's setup, the barrier, the start barrier; under s.mutex, held once), once it has lasted a
// second: "Waiting for <players> (<seconds left of `limit`>)" on the screen, counting down, as a
// room session's start wait (MachineSession.cpp ShowStartWait). With `redraw` (the wait is at the
// loop top, between two frames) the last frame is shown again about 30 times a second, so the
// message draws while nothing else moves: Dolphin's video thread redraws, EmissaryRecomp presents
// on its game thread (Engine::WhileStandingStill), which also keeps its window answering. Before,
// the picture just froze until the limit's error, and a player whose opponent's game never got to
// the match took it for a crash and closed theirs 21 s into the 60 (bug report #567, launcher
// 0.2.36: the host's setup for an Unranked REX set's game 5 never came).
void ShowWait(Core::System& system, WaitOn on, Clock::duration waited, Clock::duration limit,
              bool redraw)
{
  if (waited < std::chrono::seconds(1))
    return;
  static Clock::time_point shown_at, drawn_at;
  const auto now = Clock::now();
  if (now - shown_at >= std::chrono::milliseconds(250))
  {
    shown_at = now;
    std::vector<std::string> names, others;
    const int host = HostSlot();
    ForEachPeer([&](int slot, const PeerView& p) {
      if (p.left)
        return;
      const std::string name = p.name.empty() ? fmt::format("P{}", slot + 1) : p.name;
      others.push_back(name);
      if (on == WaitOn::Host ? slot == host : on == WaitOn::Barrier ? !p.at_s : !p.at_start)
        names.push_back(name);
    });
    if (names.empty())
      names = std::move(others);
    if (!names.empty())
    {
      const auto left =
          std::max<s64>(0, std::chrono::ceil<std::chrono::seconds>(limit - waited).count());
      // Refreshed while the wait lasts, gone a second after it ends.
      OSD::AddTypedMessage(OSD::MessageType::MatchStartWait,
                           fmt::format("Waiting for {} ({})", fmt::join(names, ", "), left), 1000,
                           OSD::Color::YELLOW);
    }
  }
  if (!redraw || now - drawn_at < std::chrono::milliseconds(33))
    return;
  drawn_at = now;
  AsyncRequests::GetInstance()->PushEventWhileStopped([] {
    if (g_presenter)
      g_presenter->RedrawLastFrame();
  });
  // The event wakes the GPU thread, which then sleeps again only once GpuMaySleep is called (a
  // CoreTiming event, and emulated time stands still here): without this it spun for the whole
  // wait (bug report #567's "gpu thread: 7938 ms CPU since the field").
  system.GetFifo().GpuMaySleep();
  StandStill();
}

// P+'s stage files (Project+/StageFiles.asm, "Stage Roster Expansion System" and "Custom Stage SD
// File Loader"): the stage's STEX parameter file at 0x8053F000, with the stage it was loaded for at
// -0x80 and the substage P+ picked for that stage at -0x7E (0xFF: none yet; a STEX loaded again
// for the same stage keeps it). Its hook at the stage file's load (sora_melee 0x80949C20) takes the
// substage from the STEX: kept from the setup (flag 0x20: Smashville's clock-derived lighting), none
// (flag 0x08, operation 0xFF), fixed (operation 0: the range byte is the substage), or else the one
// picked for the stage, or randi(range) once (Mushroomy Kingdom: World 1-1 or 1-2). It writes it
// into the init block (+0x14) and loads that substage's file.
constexpr u32 STEX = 0x8053F000;
constexpr u32 STEX_MAGIC = 0x53544558;  // "STEX"
constexpr u32 STEX_STAGE = STEX - 0x80, STEX_PICKED = STEX - 0x7E;
constexpr u32 STEX_FLAGS = 0x14, STEX_OPERATION = 0x16, STEX_RANGE = 0x17;
constexpr u16 STEX_KEEP_SUBSTAGE = 0x20, STEX_DUAL_LOAD = 0x08;
constexpr u8 STEX_NO_SUBSTAGE = 0xFF, STEX_NONE_PICKED = 0xFF;
constexpr u32 MM_STAGE_KIND = INIT_BLOCK_OFFSET + 0x12;

// The substage of a stage P+ picks at random, the same on every machine: from the session seed and
// the match index, or a replay's recorded one. That load can run before the match start seeds the
// RNGs, on one machine and not the other, so each drew its own, and P+'s next load of the stage
// wrote the joiner's own back over the host's it had taken: the barrier's setup check failed
// ("init block +0x14 01, peer 00", bug report #252: Unranked games on Mushroomy Kingdom). nullopt
// where P+ does not pick at random, or before the session knows its seed.
std::optional<u8> AgreedSubstage(const Guest& g)
{
  const u8* stex = g.Ptr(STEX_STAGE, 0x80 + STEX_RANGE + 1);
  const auto mm = ModeMeleeAddr(g);
  const u8* stage = mm ? g.Ptr(*mm + MM_STAGE_KIND, 2) : nullptr;
  if (!stex || !stage || g.U32(STEX) != STEX_MAGIC || IsWaitingRoom(g))
    return std::nullopt;
  const u8* file = stex + 0x80;
  const u16 flags = static_cast<u16>(file[STEX_FLAGS] << 8 | file[STEX_FLAGS + 1]);
  const u8 operation = file[STEX_OPERATION], range = file[STEX_RANGE];
  // The STEX is the match stage's (P+ loads it when the stage is loaded), and P+ picks at random.
  if (stex[0] != stage[0] || stex[1] != stage[1] || (flags & (STEX_KEEP_SUBSTAGE | STEX_DUAL_LOAD)) ||
      operation == 0 || operation == STEX_NO_SUBSTAGE || range == 0)
  {
    return std::nullopt;
  }
  if (s.mode == Mode::Playback)
  {
    if (s.phase != Phase::Armed || s.await_scene_exit ||
        s.pb.init.size() <= PeerData::INIT_BLOCK_VARIANT || s.pb.init[PeerData::INIT_BLOCK_VARIANT] >= range)
    {
      return std::nullopt;
    }
    return s.pb.init[PeerData::INIT_BLOCK_VARIANT];
  }
  if (s.mode == Mode::None)
  {
    if (s_off.phase != OfflinePhase::Seeded)
      return std::nullopt;
    return static_cast<u8>((MatchSeeds(s_off.seed, 0)[0] >> 8) % range);
  }
  if (s.mode != Mode::Network || s.phase != Phase::Connected || s.await_scene_exit ||
      !(IsHost() || s.have_seed))
  {
    return std::nullopt;
  }
  return static_cast<u8>((MatchSeeds(s.session_seed, s.match_index)[0] >> 8) % range);
}

// Before P+'s hook at the stage file's load (when) runs, or later at the match start and the
// stage's construction: P+ picks the agreed substage (it takes the one picked for the stage), and
// once the file is loaded, the init block says the substage that was loaded.
void PinSubstage(Core::System& system, bool file_load, std::string_view when)
{
  const Guest g(system.GetMemory());
  const auto agreed = AgreedSubstage(g);
  const auto mm = ModeMeleeAddr(g);
  const u8* picked = g.Ptr(STEX_PICKED, 1);
  const u8* variant = mm ? g.Ptr(*mm + INIT_BLOCK_OFFSET + PeerData::INIT_BLOCK_VARIANT, 1) : nullptr;
  if (!agreed || !picked || !variant)
    return;
  const u8 was_picked = *picked, was = *variant;
  // A file loaded already has its substage: what P+ picked for it (the agreed one, unless that load
  // ran before the session could agree; the barrier then tells).
  const u8 now = file_load || was_picked == STEX_NONE_PICKED ? *agreed : was_picked;
  if (now != was_picked)
    system.GetMemory().CopyToEmu(STEX_PICKED, &now, 1);
  if (now != was)
    system.GetMemory().CopyToEmu(*mm + INIT_BLOCK_OFFSET + PeerData::INIT_BLOCK_VARIANT, &now, 1);
  if (now != *agreed)
  {
    WARN_LOG_FMT(BRAWLBACK, "gprb: stage substage {:02x} was picked before the session agreed on {:02x} ({})",
                 now, *agreed, when);
  }
  else if (now != was_picked || now != was)
  {
    INFO_LOG_FMT(BRAWLBACK, "gprb: stage substage {:02x} (picked {:02x}, init block {:02x}) {}", now,
                 was_picked, was, when);
  }
}

// The start of a match on this connection, before the match scene loads anything: the joiner
// takes the host's gmGlobalModeMelee init block (stage, rules, the clock-derived stage variant),
// both seed the three RNGs from the session seed and the match index, and the object serial
// counter starts from the same value. Runs at the first of: the loop top that sees the change to
// scMelee pending or the first one in scMelee, or the stage's constructor (OnStageCreate; some paths
// into the match construct the stage within the pass that switches the scene, and the
// constructor shuffles the fighters' start points with g_mtRand).
// `at_loop_top`: between two frames (the loop top), where a wait may show the last frame again
// (ShowWait); else inside one (the stage's constructor).
MatchStart ApplyMatchStart(Core::System& system, std::string_view when, bool at_loop_top)
{
  const Guest g(system.GetMemory());
  if (s.net_opts.pair_room)
    s_pair_scene = true;
  const auto host_block_ready = [] {
    const PeerView* hp = HostPeer();
    return hp && hp->init_match == static_cast<s64>(s.match_index) && !hp->init_block.empty();
  };
  if (!IsHost())
  {
    const auto since = Clock::now();
    s.wait_logs = 0;
    // (The host may leave meanwhile: the next host is then this player or another peer.)
    while (!IsHost() && !host_block_ready())
    {
      LogWait("waiting for the host's match setup", since);
      ShowWait(system, WaitOn::Host, Clock::now() - since, std::chrono::seconds(60), at_loop_top);
      if (Clock::now() - since > std::chrono::seconds(60))
      {
        s.error = "the host's match setup never arrived";
        s.phase = Phase::Error;
        return MatchStart::Error;
      }
      if (!CpuRunning(system))
        return MatchStart::Stopped;
      s.mutex.unlock();
      std::this_thread::sleep_for(std::chrono::milliseconds(1));
      s.mutex.lock();
    }
  }
  if (IsHost())
  {
    // Tests (PPR_GPRB_TEST_HOST_START_DELAY_MS=<ms>): the host reaches the match start that much
    // later, so its joiner gets there first and must wait for this match's init block (a slower
    // host's machine on 2026-10-12 took the last session's).
    if (const char* delay = std::getenv("PPR_GPRB_TEST_HOST_START_DELAY_MS"); delay && *delay)
    {
      WARN_LOG_FMT(BRAWLBACK, "gprb: PPR_GPRB_TEST_HOST_START_DELAY_MS: {} ms", delay);
      s.mutex.unlock();
      std::this_thread::sleep_for(std::chrono::milliseconds(std::atoi(delay)));
      s.mutex.lock();
    }
    PinSubstage(system, false, "at the match start");
    s.init_block = InitBlock(g);
    s.init_match = s.match_index;
    // Tests (PPR_GPRB_TEST_ITEM_MARKS=0x40): the host comes from a match with the Dragoon.
    if (const char* marks = std::getenv("PPR_GPRB_TEST_ITEM_MARKS"); marks && *marks)
      WriteMatchMarks(system, static_cast<u8>(std::strtoul(marks, nullptr, 0)), "the test's");
    s.init_marks = MatchMarks(g);
  }
  else
  {
    const PeerView& host = *HostPeer();
    const auto mine = InitBlock(g);
    const auto mm = ModeMeleeAddr(g);
    // Only the stage variant may differ (PeerData::MergeInitBlock): the joiner never writes the
    // host's stage kind, rules or time limit into its game.
    bool rejected = false;
    const auto merged = PeerData::MergeInitBlock(mine, host.init_block, &rejected);
    if (rejected)
    {
      WARN_LOG_FMT(BRAWLBACK,
                   "gprb: the host's match init block differs beyond the stage variant; kept "
                   "ours ({} against the host's {})",
                   Hex(mine), Hex(host.init_block));
    }
    if (mm && merged != mine)
    {
      system.GetMemory().CopyToEmu(*mm + INIT_BLOCK_OFFSET, merged.data(), merged.size());
      INFO_LOG_FMT(BRAWLBACK, "gprb: joiner took the host's match init block ({} -> {})", Hex(mine),
                   Hex(merged));
    }
    if (host.init_marks)
      WriteMatchMarks(system, *host.init_marks, "the host's");
    // A substage P+ picks at random is the agreed one, not the host's block's (the host's file may
    // not have been loaded yet when it took its block).
    PinSubstage(system, false, "at the match start");
  }
  // Tests only (PPR_GPRB_TEST_TEAMS=t1,t2,t3,t4, a team per port or '-'): every machine makes the
  // match a team battle before it loads, as a team setup on the character select would. (The
  // online character select's teams are the game's, docs/nplayer/setup.md.)
  if (const char* teams = std::getenv("PPR_GPRB_TEST_TEAMS"); teams && *teams)
  {
    if (const auto mm = ModeMeleeAddr(g))
    {
      const u8 on = 1;
      system.GetMemory().CopyToEmu(*mm + MM_IS_TEAMS, &on, 1);
      std::string_view rest(teams);
      for (u32 port = 0; port < MAX_LOBBY_PLAYERS && !rest.empty(); ++port)
      {
        const size_t comma = rest.find(',');
        const std::string_view item = rest.substr(0, comma);
        rest = comma == std::string_view::npos ? std::string_view() : rest.substr(comma + 1);
        if (item.size() == 1 && item[0] >= '0' && item[0] <= '2')
        {
          const u8 team = static_cast<u8>(item[0] - '0');
          system.GetMemory().CopyToEmu(*mm + MM_PLAYERS + port * MM_PLAYER_SIZE + PI_TEAM, &team, 1);
        }
      }
      WARN_LOG_FMT(BRAWLBACK, "gprb: PPR_GPRB_TEST_TEAMS: a team battle ({})", teams);
    }
  }
  PinScreenSetting(system);
  const auto seeds = MatchSeeds(s.session_seed, s.match_index);
  WriteU32(system, Addr::MTRAND_DEFAULT_SEED, seeds[0]);
  WriteU32(system, Addr::MTRAND_OTHER_SEED, seeds[1]);
  WriteU32(system, Addr::LIBC_RAND_NEXT, seeds[2]);
  WriteU32(system, Addr::OBJECT_SERIAL_COUNTER, SERIAL_COUNTER_START);
  MoveTaskIdsOutOf(system, SERIAL_COUNTER_START, "at the match start");
  s.did_frame0 = true;
  INFO_LOG_FMT(BRAWLBACK, "gprb: match {} RNG seeded ({:08x} {:08x} {:08x}){}{}", s.match_index,
               seeds[0], seeds[1], seeds[2], when.empty() ? "" : " ", when);
  // Tests (PPR_GPRB_TEST_RNG_SKEW): the joiner's g_mtRand moves on after the seeding, as a song
  // that P+ picks again on one machine only moves it (OnStageCreate).
  if (!IsHost() && std::getenv("PPR_GPRB_TEST_RNG_SKEW"))
  {
    WriteU32(system, Addr::MTRAND_DEFAULT_SEED, (seeds[0] * 0x5D588B65u + 0x269EC3u) & 0x7fffffff);
    WARN_LOG_FMT(BRAWLBACK, "gprb: PPR_GPRB_TEST_RNG_SKEW: joiner's g_mtRand moved on");
  }
  return MatchStart::Done;
}

// The replay of this game (ReplayRecorder.h), at the barrier once every joiner has applied the
// host's values: everything a fresh boot needs to rebuild the match as this machine played it
// (SETP; playback applies it as a joiner applies its host's, GameplayPlayback), and the metadata.
void BeginReplay(Core::System& system)
{
  if (s.mode != Mode::Network || s.net_opts.pair_room || !Replay::Enabled(s.net_opts.replay_meta))
    return;
  const Guest g(system.GetMemory());
  const PeerView* hp = HostPeer();
  const bool host = IsHost() || !hp;
  const SyncBlock& sync = host ? s.sync : hp->sync;
  const auto& tasks = host ? s.task_order : hp->task_order;
  const std::vector<u8>& init = host ? s.init_block : hp->init_block;

  // Every game since the frame-end present is a version 4 file (before it, a Wii Remote in the
  // game made a 3 and GameCube controllers alone a 2); one where a live countdown button was
  // pressed is a 5 (CountdownInput), which older builds refuse: they would run its countdown
  // without them.
  const u32 sim = CountdownInputPressed() ? Replay::SIM_VERSION : Replay::SIM_VERSION_FRAME_END;
  picojson::object o;
  o["v"] = picojson::value(1.0);
  o["sim"] = picojson::value(static_cast<double>(sim));
  o["start_frame"] = picojson::value(static_cast<double>(StartFrame()));
  o["match_index"] = picojson::value(static_cast<double>(s.match_index));
  o["seed"] = picojson::value(static_cast<double>(s.session_seed));
  o["init"] = picojson::value(Hex(init));
  if (const auto marks = MatchMarks(g))
    o["item_marks"] = picojson::value(static_cast<double>(*marks));
  o["setup_key"] = picojson::value(Hex(s.setup_key));
  o["setup_hash"] = picojson::value(fmt::format("{:016x}", s.setup_hash));
  o["ports"] = picojson::value(static_cast<double>(s.match_ports));
  o["local_slot"] = picojson::value(static_cast<double>(s.local_slot));
  o["host_slot"] = picojson::value(static_cast<double>(HostSlot()));
  o["sync"] = SyncBlockJson(sync);
  picojson::array lists;
  for (const auto& l : tasks)
  {
    picojson::array names;
    for (const auto& n : l)
      names.emplace_back(n);
    lists.emplace_back(names);
  }
  o["tasks"] = picojson::value(lists);
  o["sync_task_order"] = picojson::value(s.net_opts.sync_task_order);
  if (s.setup.game != 0)
    o["match_setup"] = SetupJson(s.setup);
  o["gone"] = picojson::value(s.gone_enabled);
  // The countdown's buttons per port (CountdownSlots; SIM_VERSION 2).
  {
    picojson::array holds;
    for (const u16 h : s.holds)
      holds.emplace_back(static_cast<double>(s.holds_valid ? h : 0));
    o["holds"] = picojson::value(holds);
  }
  // The countdown's live buttons per port from game frame "from" on (CountdownInput; SIM_VERSION 5).
  if (s.cd_on)
  {
    picojson::object cd;
    cd["from"] = picojson::value(static_cast<double>(s.cd_from));
    cd["a"] = picojson::value(CountdownAgreedJson(s.cd_agreed));
    o["cd"] = picojson::value(cd);
  }
  // SESSION as the game built this match from it (the same on every machine).
  std::vector<u8> session;
  if (const u32 sa = Online::GameBridge::SessionAddress())
  {
    const u32 size = Online::GameBridge::SessionSize();
    if (const u8* p = size ? g.Ptr(sa, size) : nullptr)
      session.assign(p, p + size);
  }
  o["session"] = picojson::value(Hex(session));
  // The song this player heard (ppom.h songPicked): each player's is their own. Sound alone, so a
  // Dolphin from before leaves it out.
  if (const u32 at = Online::GameBridge::SongPickedAddress())
  {
    if (const u8* p = g.Ptr(at, 4))
    {
      const u32 song = u32(p[0]) << 24 | u32(p[1]) << 16 | u32(p[2]) << 8 | p[3];
      if (song != 0)
        o["song"] = picojson::value(static_cast<double>(song));
    }
  }

  Replay::BeginInfo info;
  info.meta = s.net_opts.replay_meta;
  info.local_port = s.local_slot;
  info.local_pad = LocalPad();
  info.host = IsHost();
  info.match_ports = s.match_ports;
  info.session_game = NextGame();
  info.game = session.size() > 6 && session[6] ? session[6] : NextGame();
  info.start_frame = StartFrame();
  info.input_delay = s.input_delay;
  info.region_set = s.net_opts.region_set;
  // Who plays what, from the match setup the game built (the same on every machine).
  if (const auto mm = ModeMeleeAddr(g))
  {
    if (const u8* p = g.Ptr(*mm, Addr::MODE_MELEE_SIZE))
    {
      info.teams = p[MM_IS_TEAMS] != 0;
      info.stage = static_cast<u16>(p[0x1A] << 8 | p[0x1B]);
      for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
      {
        const u8* pl = p + MM_PLAYERS + port * MM_PLAYER_SIZE;
        info.char_kind[port] = pl[0];
        info.costume[port] = pl[5];
        info.team[port] = info.teams ? pl[PI_TEAM] : NO_TEAM;
      }
    }
  }
  if (s.setup.game != 0)
  {
    info.stage = s.setup.stage;
    info.asl = s.setup.asl;
  }
  // The game's id, the same in every player's file of it. A room's game number is each machine's
  // own count of the room's games (Rooms.cpp), which a player who joined after the room's first
  // game counts differently; the session's own game is the same on every machine. (mm pairs the
  // players' uploads by match too: builds up to 0.1.72 put the room's count here.)
  {
    std::vector<u8> id(info.meta.match_id.begin(), info.meta.match_id.end());
    const u32 id_game = info.meta.room ? info.session_game : info.game;
    for (u32 v : {id_game, s.session_seed, s.match_index})
    {
      for (int shift = 0; shift < 32; shift += 8)
        id.push_back(static_cast<u8>(v >> shift));
    }
    id.insert(id.end(), s.setup_key.begin(), s.setup_key.end());
    const XXH128_hash_t h = XXH3_128bits(id.data(), id.size());
    for (int k = 0; k < 8; ++k)
    {
      info.uid[k] = static_cast<u8>(h.high64 >> (56 - 8 * k));
      info.uid[8 + k] = static_cast<u8>(h.low64 >> (56 - 8 * k));
    }
  }
  info.setup_json = picojson::value(o).serialize();
  info.sim_version = sim;
  Replay::Begin(system, info);
}

// The replay's end method (ENDG endMethod) for a session end reason.
std::string ReplayEndMethod(const std::string& reason)
{
  return reason == "game set"                                     ? "game" :
         reason == "quit"                                         ? "quit" :
         reason == "quit left"                                    ? "quit-left" :
         reason == "desync"                                       ? "desync" :
         reason == "stopped" || reason == "left the match scene"  ? "stopped" :
         reason.find("peer") != std::string::npos                 ? "disconnect" :
                                                                    "error";
}

// The end of this game's replay (EndRunning): how and with what result it ended.
void EndReplay(Core::System& system, const std::string& reason, const GameResult* result)
{
  if (!Replay::Active())
    return;
  Replay::EndInfo e;
  e.method = ReplayEndMethod(reason);
  if (result && result->end == GameEnd::Runback)
    e.method = "runback";
  e.game_set_frame = s.game_set_frame;
  e.rollbacks = s.rollbacks;
  e.max_rollback = s.max_rollback;
  e.desyncs = s.desyncs;
  // EndRunning folded the last window into net_total before this. The tests are LogPerfVerdict's.
  if (const State::NetStats& t = s.net_total; s.mode == Mode::Network && t.frames)
  {
    const double n = static_cast<double>(t.frames);
    e.perf.frames = t.frames;
    e.perf.fps = t.wall_ms > 0 ? n * 1000.0 / t.wall_ms : 0.0;
    e.perf.own_late = static_cast<double>(t.late - t.late_after_rollback) / n;
    e.perf.followed = static_cast<double>(t.followed) / n;
    e.perf.peer_fps = t.followed ? t.peer_fps_sum / static_cast<double>(t.followed) : 0.0;
    e.perf.slow = s.slow_shown;
    ForEachPeer([&](int, const PeerView& p) { e.perf.peer_slow |= p.slow_shown; });
    // The delay and what it cost on this screen, for tuning the profiles from every player's
    // games (2026-10-22: before, only bug reports' logs had them).
    e.perf.delay = s.input_delay;
    // delayAsked dates from when the players agreed on a profile: now the same, each plays their own.
    e.perf.delay_profile = DelayLevelName(OwnDelayLevel());
    e.perf.delay_asked = e.perf.delay_profile;
    e.perf.delay_fixed = s.net_opts.delay.has_value();
    e.perf.rtt_start = s.delay_rtt < 0 ? -1 : GameRoundTrip(s.delay_rtt);
    if (s.ping_windows)
    {
      e.perf.ping = s.ping_sum / s.ping_windows;
      e.perf.jitter = s.jitter_sum / s.ping_windows;
    }
    e.perf.rollbacks = static_cast<double>(t.rollbacks) / n;
    e.perf.depth =
        t.rollbacks ? static_cast<double>(t.resim) / static_cast<double>(t.rollbacks) : 0;
    e.perf.rollback_ms = t.bursts ? t.burst_ms / static_cast<double>(t.bursts) : 0;
    e.perf.late_after_rollback = static_cast<double>(t.late_after_rollback) / n;
    e.perf.hitches = t.cadence.presents ? std::min(1.0, t.cadence.hitches / t.cadence.presents) : 0;
    e.perf.waits = t.stalls;
    e.perf.wait_ms = t.stall_ms;
    State::PassCost resim = s.cost_total.resim;
    resim.passes += s.cost_window.resim.passes;
    const u64 resim_ns = resim.guest_ns + resim.save_ns + resim.loop_top_ns +
                         s.cost_window.resim.guest_ns + s.cost_window.resim.save_ns +
                         s.cost_window.resim.loop_top_ns;
    e.perf.resim_ms = resim.passes ? NsToMs(resim_ns) / resim.passes : 0;
  }
  const GameResult r = result ? *result : ReadGameResult(system);
  e.winner = result ? r.winner : 0xFF;
  e.quitter = r.quitter;
  e.present = r.present;
  e.stocks = r.stocks;
  e.damage = r.damage;
  e.place = r.place;
  Replay::End(e);
}

void FinishRecordingAfterStop()
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  Replay::EndAfter();
  if (!Replay::Active())
    return;
  // The game never got back to its loop top, where EndRunning ends the replay: it crashed or hung
  // (bug #190: P+ crashed on both machines at once, and the frames since the last whole chunk,
  // the ones that led to the crash, were never written). The frames that ran and the end, from
  // what the recorder holds; the result is not read (the game's memory may be garbage).
  WARN_LOG_FMT(BRAWLBACK, "replay: the emulation stopped at session frame {} before the game "
                          "ended; saving the frames that ran",
               s_off.phase == OfflinePhase::Running ? s_off.next - 1 : s.current_frame);
  if (s_off.phase == OfflinePhase::Running)
  {
    s_off.phase = OfflinePhase::Over;
    Replay::EndInfo off;
    off.method = "stopped";
    off.game_set_frame = s_off.game_set_frame;
    Replay::End(off);
    return;
  }
  Replay::EndInfo e;
  e.method = ReplayEndMethod(s.end_reason.empty() ? "stopped" : s.end_reason);
  e.game_set_frame = s.game_set_frame;
  e.rollbacks = s.rollbacks;
  e.max_rollback = s.max_rollback;
  e.desyncs = s.desyncs;
  Replay::End(e);
}

// ---- Playback (docs/design/replays.md §6): a joiner whose host is the replay ----

// P+'s CSS slot table (0x39 slots: docs/brawl-memory-map.md, harness brawl.py CSS_TO_CHAR_KIND):
// per slot +0 its gmCharacterKind and +8 its costume list; the team colours (red, blue, green).
constexpr u32 CSS_SLOT_TABLE = 0x80585B00, CSS_SLOT_SIZE = 0x10, CSS_SLOT_COSTUMES = 0x08,
              CSS_SLOTS = 0x39;
constexpr u32 TEAM_COLOURS = 0x805A21F0;
constexpr u32 PI_COLOR_FILE = 0x05, PI_COLOR_NO = 0x06;  // m_colorFileNo, m_colorNo
// The setup key (SetupKey): the init block, then per player character, state, stocks, costume
// (m_colorFileNo) and, in a team battle, the team.
constexpr size_t KEY_PLAYERS = 0x20, KEY_TEAMS_PLAYER = 5, KEY_COSTUME = 3;

std::vector<PeerData::CostumeEntry> CostumeList(const Guest& g, u32 list)
{
  std::vector<PeerData::CostumeEntry> out;
  const u8* l = g.Ptr(list, 2 * PeerData::MAX_COSTUME_LIST);
  for (size_t i = 0; l && i < PeerData::MAX_COSTUME_LIST && l[2 * i] != PeerData::COSTUME_LIST_END; ++i)
    out.push_back({l[2 * i], l[2 * i + 1]});
  return out;
}

// A team battle recorded before 2026-10-12 (PeerData::LegacyTeamCostumes): its players played
// their team's costume, the rebuilt match the recorded SESSION's (the costume they locked in). The
// match gets the recorded costumes before it loads, when the old rule gives every one of them from
// this game's own costume lists; else it is left as built and the barrier's setup check decides.
void RestoreLegacyTeamCostumes(Core::System& system, const Guest& g)
{
  namespace GB = Online::GameBridge;
  const auto& key = s.pb.setup_key;
  const auto& se = s.pb.session;
  const auto mm = ModeMeleeAddr(g);
  const u8* p = mm ? g.Ptr(*mm, Addr::MODE_MELEE_SIZE) : nullptr;
  if (!p || p[MM_IS_TEAMS] == 0 || key.size() < KEY_PLAYERS + MAX_LOBBY_PLAYERS * KEY_TEAMS_PLAYER ||
      key[MM_IS_TEAMS - INIT_BLOCK_OFFSET] == 0 ||
      se.size() < GB::SESSION_PLAYERS_OFF + MAX_LOBBY_PLAYERS * GB::SESSION_PLAYER_SIZE)
  {
    return;
  }
  const u8* colours = g.Ptr(TEAM_COLOURS, 3);
  const u8* slots = g.Ptr(CSS_SLOT_TABLE, CSS_SLOTS * CSS_SLOT_SIZE);
  if (!colours || !slots)
    return;
  std::array<PeerData::LegacyCostumePlayer, MAX_LOBBY_PLAYERS> players;
  bool differs = false;
  for (u32 port = 0; port < MAX_LOBBY_PLAYERS; ++port)
  {
    const u8* pl = p + MM_PLAYERS + port * MM_PLAYER_SIZE;
    const u8* rec = key.data() + KEY_PLAYERS + port * KEY_TEAMS_PLAYER;
    if (pl[PI_STATE] != 0)
      continue;
    // Only the costume may differ: the character, state, stocks and team are the recording's.
    if (rec[0] != pl[0] || rec[1] != pl[PI_STATE] || rec[2] != pl[4] || rec[4] != pl[PI_TEAM])
      return;
    const u32 sp = GB::SESSION_PLAYERS_OFF + port * GB::SESSION_PLAYER_SIZE;
    auto& lp = players[port];
    lp.present = true;
    lp.costume = se[sp + 2];  // SessionPlayer::costume
    lp.team = pl[PI_TEAM];
    lp.recorded_file = rec[KEY_COSTUME];
    differs |= lp.recorded_file != pl[PI_COLOR_FILE];
    for (u32 slot = 0; slot < CSS_SLOTS; ++slot)
    {
      const u8* e = slots + slot * CSS_SLOT_SIZE;
      if (e[0] != pl[0])
        continue;
      const auto list = g.Ptr32(CSS_SLOT_TABLE + slot * CSS_SLOT_SIZE + CSS_SLOT_COSTUMES);
      if (list)
        lp.lists.push_back(CostumeList(g, *list));
    }
  }
  if (!differs)
    return;
  const auto picks = PeerData::LegacyTeamCostumes(players, {colours[0], colours[1], colours[2]});
  if (!picks)
  {
    WARN_LOG_FMT(BRAWLBACK, "replay: the recorded team costumes are not the pre-2026-10-12 team "
                            "costumes; kept the rebuilt ones");
    return;
  }
  for (u32 port = 0; port < MAX_LOBBY_PLAYERS; ++port)
  {
    const auto& pick = (*picks)[port];
    const u8* pl = p + MM_PLAYERS + port * MM_PLAYER_SIZE;
    if (!pick || (pl[PI_COLOR_FILE] == pick->file && pl[PI_COLOR_NO] == pick->color_no))
      continue;
    INFO_LOG_FMT(BRAWLBACK, "replay: P{} plays its team's costume as recorded ({} file {}, was {} file {})",
                 port + 1, pick->color_no, pick->file, pl[PI_COLOR_NO], pl[PI_COLOR_FILE]);
    const u32 at = *mm + MM_PLAYERS + port * MM_PLAYER_SIZE;
    system.GetMemory().CopyToEmu(at + PI_COLOR_FILE, &pick->file, 1);
    system.GetMemory().CopyToEmu(at + PI_COLOR_NO, &pick->color_no, 1);
  }
}

// ---- Offline games (docs/design/replays.md, "Offline games") ----
//
// A match of the game's own Versus and Special Versus is recorded as it is played: nothing of its
// input is touched, each frame's pads are read back from where the game took them
// (gfPadSystem::updateGame's pads) once the frame has run. What playback needs on top is what an
// online match has too: the RNGs seeded and the free memory cleared before the match is built, one
// step of the game a pass (DrivesLoop), and the loop waiting for a file load in the match.

void FillMatchMemory(Core::System& system, std::string_view who);

// gfPadSystem's pads as the last updateGame took them from the slots: 4 GameCube, 4 Wii Remote. (Its game
// pads, at +0x444, are these one frame later; the fighters act on a press with these.)
constexpr u32 PAD_TAKEN_OFF = 0x244;
constexpr u32 SCENE_MANAGER_SEQUENCE = 0x10;
constexpr u32 PI_CONTROLLER = 0x07;

// The Versus sequence the game is in: 1 Versus, 2 Special Versus, 0 any other (training, events...).
static int OfflineSequence(const Guest& g)
{
  const auto manager = g.Ptr32(Addr::SCENE_MANAGER_PTR);
  const auto sequence = manager ? g.Ptr32(*manager + SCENE_MANAGER_SEQUENCE) : std::nullopt;
  const auto name = sequence ? g.Ptr32(*sequence) : std::nullopt;
  const std::string n = name ? g.CStr(*name, 32).value_or("") : "";
  return n == "sqVsMelee" ? 1 : n == "sqSpMelee" ? 2 : 0;
}

static std::span<const u8> ModeMelee(const Guest& g)
{
  const auto mm = ModeMeleeAddr(g);
  const u8* p = mm ? g.Ptr(*mm, Addr::MODE_MELEE_SIZE) : nullptr;
  return p ? std::span<const u8>(p, Addr::MODE_MELEE_SIZE) : std::span<const u8>{};
}

static std::optional<u32> SetRuleAddr(const Guest& g)
{
  const auto gg = g.Ptr32(Addr::GAME_GLOBAL_PTR);
  return gg ? g.Ptr32(*gg + GG_SET_RULE) : std::nullopt;
}

// Whether the match the game is on its way to, or loads, is one to record.
static bool OfflineWanted(const Guest& g)
{
  if (s_pair_scene || OfflineSequence(g) == 0 || !Replay::Saving() || !Online::GameBridge::SessionAddress())
    return false;
  const auto mm = ModeMelee(g);
  return !mm.empty() && (mm[0x08] >> 2) == 0 && OfflineMatch::FighterPorts(mm) != 0 &&
         PeerData::ValidStageKind(static_cast<u32>(mm[0x1A] << 8 | mm[0x1B]));
}

// P+'s alternate costumes as its character select left them (the plugin's Build::setAltCostumes).
constexpr u8 ALT_Z_FILE = 62, ALT_R_FILE = 61;
static std::array<u8, 4> OfflineAlts(const Guest& g)
{
  std::array<u8, 4> alts{};
  const auto mm = ModeMelee(g);
  const u32 hidden = g.U32(0x8084CE34).value_or(0) == 0x4800001C ? g.Ptr32(0x8084CE38).value_or(0) : 0;
  for (u32 i = 0; i < 4; ++i)
  {
    u32 v = 0;
    if (hidden)
    {
      const u8* p = g.Ptr(hidden + i, 1);
      v = p ? *p : 0;
    }
    else if (!mm.empty())
    {
      // P+ makes its four words the costume itself, every frame (the code that wrote them has left
      // the memory with the character select by now).
      const u8 file = mm[MM_PLAYERS + i * MM_PLAYER_SIZE + PI_COLOR_FILE];
      v = file == ALT_Z_FILE ? 1 : file == ALT_R_FILE ? 2 : 0;
    }
    alts[i] = v <= 2 ? static_cast<u8>(v) : 0;
  }
  return alts;
}

constexpr u32 ASL_HOOK = 0x800B99FC, ASL_BUTTONS = 0x800B9EA2;
static bool StageAlternates(const Guest& g)
{
  return (g.U32(ASL_HOOK).value_or(0) >> 26) == 18;
}

static bool StandardScreen(const Guest& g)
{
  const auto gg = g.Ptr32(Addr::GAME_GLOBAL_PTR);
  const auto record = gg ? g.Ptr32(*gg + GG_RECORD) : std::nullopt;
  const u8* p = record ? g.Ptr(*record + RECORD_SCREEN, 1) : nullptr;
  return p && (*p & SCREEN_BITS) != SCREEN_WIDE;
}

// Whether P+'s All-Star is on, whose setup key ends in its tables.
static bool OfflineAllStar(const Guest& g)
{
  const auto at = SetRuleAddr(g);
  const u8* r = at ? g.Ptr(*at + SPECIAL_ROWS_AT, SPECIAL_ROWS) : nullptr;
  return r && r[SPECIAL_OTHER] == OTHER_ALL_STAR && (g.U32(PPLUS_SPECIAL_HOOK).value_or(0) >> 26) == 18;
}

// All-Star's tables as the character select left them (all_star.cpp): three bytes a fighter up to an
// 0xCC, and the twin's two.
static std::array<std::vector<std::array<u8, 4>>, 4> OfflineRosters(const Guest& g)
{
  std::array<std::vector<std::array<u8, 4>>, 4> out;
  const u8* a = OfflineAllStar(g) ? g.Ptr(ALL_STAR_TABLE, ALL_STAR_SIZE) : nullptr;
  const u8* b = a ? g.Ptr(ALL_STAR_TABLE2, ALL_STAR_SIZE2) : nullptr;
  for (u32 i = 0; i < 4 && b; ++i)
  {
    const u8* t = a + i * (ALL_STAR_SIZE / 4);
    const u8* css = b + i * (ALL_STAR_SIZE2 / 4);
    for (size_t k = 0; k < PeerData::ROSTER_MAX && PeerData::ValidCharKind(t[3 * k]); ++k)
      out[i].push_back({t[3 * k], t[3 * k + 1], t[3 * k + 2], css[2 * k]});
  }
  return out;
}

static void OfflineSeed(Core::System& system)
{
  const auto seeds = MatchSeeds(s_off.seed, 0);
  WriteU32(system, Addr::MTRAND_DEFAULT_SEED, seeds[0]);
  WriteU32(system, Addr::MTRAND_OTHER_SEED, seeds[1]);
  WriteU32(system, Addr::LIBC_RAND_NEXT, seeds[2]);
}

static void OfflineStart(Core::System& system, std::string_view when)
{
  const Guest g(system.GetMemory());
  auto& o = s_off;
  std::random_device rd;
  o.special = OfflineSequence(g) == 2;
  o.seed = rd();
  o.phase = OfflinePhase::Seeded;
  o.setup = {};
  o.setup.alts = OfflineAlts(g);
  if (const u8* asl = StageAlternates(g) ? g.Ptr(ASL_BUTTONS, 2) : nullptr)
    o.setup.asl = static_cast<u16>(asl[0] << 8 | asl[1]);
  if (o.special)
    o.setup.rosters = OfflineRosters(g);
  PinSubstage(system, false, "at the match start");
  o.marks = MatchMarks(g);
  OfflineSeed(system);
  WriteU32(system, Addr::OBJECT_SERIAL_COUNTER, SERIAL_COUNTER_START);
  MoveTaskIdsOutOf(system, SERIAL_COUNTER_START, "at the offline match's start");
  INFO_LOG_FMT(BRAWLBACK, "replay: an offline match starts{}{}, its RNG seeded from {:08x}",
               when.empty() ? "" : " ", when, o.seed);
}

// The match's players and how they ended it, as ReadGameResult without a session.
static void OfflineResult(const Guest& g, Replay::EndInfo* e)
{
  const auto f = ReadFighterFields(g);
  const auto teams = MatchTeams(g);
  const auto score_place = ReadScorePlaces(g);
  std::array<Online::GameSetup::PortEnd, Online::GameSetup::MAX_PORTS> ends{};
  bool team_battle = false;
  for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
  {
    if (!((s_off.ports >> port) & 1))
      continue;
    e->present[port] = true;
    e->stocks[port] = static_cast<s32>(f[port][2]);
    std::memcpy(&e->damage[port], &f[port][1], 4);
    auto& end = ends[port];
    end.present = true;
    end.team = teams[port];
    end.stocks = e->stocks[port];
    end.damage = e->damage[port];
    end.score_place = score_place[port];
    team_battle = team_battle || teams[port] != NO_TEAM;
  }
  const auto outcome = Online::GameSetup::DecideOutcome(team_battle, ends);
  e->winner = outcome.winner;
  e->place = outcome.place;
}

static void OfflineEnd(Core::System& system, const std::string& reason)
{
  auto& o = s_off;
  o.phase = OfflinePhase::Over;
  Replay::EndInfo e;
  e.method = ReplayEndMethod(reason);
  e.game_set_frame = o.game_set_frame;
  const Guest g(system.GetMemory());
  if (reason != "stopped")
    OfflineResult(g, &e);
  // (A match given up has no winner.)
  if (reason != "game set")
  {
    e.winner = 0xFF;
    e.place = {};
  }
  INFO_LOG_FMT(BRAWLBACK, "replay: the offline match ended ({}) after {} frames", reason, o.next);
  Replay::End(e);
}

// The match left the screen: after a quit at once, without the frames a game set is followed for.
static void OfflineGone(Core::System& system)
{
  const auto& o = s_off;
  OfflineEnd(system, o.game_set_frame < 0 ? "stopped" : o.game_set_quit ? "quit" : "game set");
}

static void OfflineStop(Core::System& system)
{
  if (s_off.phase == OfflinePhase::Running)
    OfflineGone(system);
  s_off.phase = OfflinePhase::Idle;
}

// The pads the frame that just ran read, each port's player's from their own controller. A pad nobody
// plays (a CPU's) is unplugged.
static PadSlots OfflinePads(const Guest& g)
{
  PadSlots out{};
  const auto mm = ModeMelee(g);
  const auto system = g.Ptr32(Addr::PAD_SYSTEM_PTR);
  const u8* pads = system ? g.Ptr(*system + PAD_TAKEN_OFF, RAW_PADS_SIZE) : nullptr;
  for (u32 port = 0; port < 4; ++port)
  {
    u8* rec = out.data() + port * INPUT_SIZE;
    rec[Addr::PAD_ERROR_OFF] = 0xFF;
    const u8 c = mm.empty() ? 0 : mm[MM_PLAYERS + port * MM_PLAYER_SIZE + PI_CONTROLLER];
    if (!pads || !((s_off.humans >> port) & 1) || c < 1 || c > 8)
      continue;
    std::memcpy(rec, pads + (c - 1) * Addr::PAD_STRIDE, INPUT_SIZE);
    // (WriteSlots tells the port's two pads apart by the type.)
    if (const bool wii = c > 4; wii != IsWiiPad(rec))
    {
      std::memset(rec + Addr::PAD_TYPE_OFF - 3, 0, 4);
      rec[Addr::PAD_TYPE_OFF] = wii ? 2 : 0;
    }
  }
  return out;
}

// SetupKey of an offline match: the controls are the players' own, each from the controller they play on
// (the key has each pad's, and a pad nobody plays keeps what this machine last had on it).
static std::vector<u8> OfflineSetupKey(const Guest& g)
{
  std::vector<u8> key = SetupKey(g);
  const auto mm = ModeMelee(g);
  const u8* cfg = g.Ptr(Addr::PAD_CONFIG, PAD_CONFIG_KEY_SIZE);
  if (mm.empty() || !cfg)
    return key;
  // All-Star's tables, whose unused bytes are whatever was there: the file's SESSION has the rosters.
  if (OfflineAllStar(g) && key.size() > ALL_STAR_SIZE + ALL_STAR_SIZE2)
    key.resize(key.size() - ALL_STAR_SIZE - ALL_STAR_SIZE2);
  constexpr size_t LAYOUT = 12, PADS_SIZE = 4 * LAYOUT + 4;
  const size_t at = INIT_BLOCK_SIZE + 4 * (mm[MM_IS_TEAMS] != 0 ? 5 : 4);
  if (key.size() < at + PADS_SIZE)
    return key;
  std::fill_n(key.begin() + at, PADS_SIZE, u8(0));
  std::iota(key.begin() + at + 4 * LAYOUT, key.begin() + at + PADS_SIZE, u8(0));
  for (u32 port = 0; port < 4; ++port)
  {
    const u8* pl = mm.data() + MM_PLAYERS + port * MM_PLAYER_SIZE;
    const u8 c = pl[PI_CONTROLLER];
    if (pl[PI_STATE] != 0 || c < 1 || c > 8)
      continue;
    u8* to = key.data() + at + port * LAYOUT;
    key[at + 4 * LAYOUT + port] = static_cast<u8>(c > 4 ? 4 + port : port);  // as an online match's
    if (c <= 4)
    {
      std::copy_n(cfg + (c - 1) * LAYOUT, LAYOUT, to);
      continue;
    }
    const XXH128_hash_t h = XXH3_128bits(cfg + 4 * LAYOUT + (c - 5) * 0x21, 0x21);
    for (int k = 0; k < 8; ++k)
      to[k] = static_cast<u8>(h.high64 >> (56 - 8 * k));
    for (int k = 0; k < 4; ++k)
      to[8 + k] = static_cast<u8>(h.low64 >> (56 - 8 * k));
  }
  return key;
}

// The first frame of the match: its setup, as the game made it, and what the barrier of an online
// match compares and shares.
static bool OfflineSimStart(Core::System& system)
{
  const Guest g(system.GetMemory());
  auto& o = s_off;
  const auto mm = ModeMelee(g);
  const auto rule_at = SetRuleAddr(g);
  const u8* rule = rule_at ? g.Ptr(*rule_at, OfflineMatch::SET_RULE_SIZE) : nullptr;
  const u8* pads = g.Ptr(Addr::PAD_CONFIG, OfflineMatch::PAD_CONFIG_SIZE);
  if (mm.size() != OfflineMatch::MODE_MELEE_SIZE || !rule || !pads)
    return false;
  o.setup.mode_melee.assign(mm.begin(), mm.end());
  o.setup.set_rule.assign(rule, rule + OfflineMatch::SET_RULE_SIZE);
  o.setup.pad_config.assign(pads, pads + OfflineMatch::PAD_CONFIG_SIZE);
  o.setup.standard_camera = StandardScreen(g);
  if (const u32 at = Online::GameBridge::StageTimeAddress())
    o.setup.clock = u64{g.U32(at).value_or(0)} << 32 | g.U32(at + 4).value_or(0);
  // Its file must be one that plays: a fighter or a stage no menu of the game's has is not recorded.
  const picojson::value as_json = OfflineMatch::ToJson(o.setup);
  if (!OfflineMatch::FromJson(&as_json))
    return false;
  o.ports = OfflineMatch::FighterPorts(mm);
  o.humans = OfflineMatch::HumanPorts(mm);
  o.init = InitBlock(g);
  o.sync = ReadSyncBlock(system);
  o.tasks = TaskOrderNames(g);
  o.row_frame = 0;
  o.next = 0;
  o.game_set_frame = o.tie_frame = o.clear_frame = -1;
  o.game_set_quit = false;
  o.sd_stage = 0;
  o.setup_key = OfflineSetupKey(g);
  s.io_wait_active = s.io_wait_sound = s.io_wait_strm = s.strm_wait_off = false;
  s.io_wait_n = 0;
  return true;
}

static void OfflineBegin(Core::System& system)
{
  const Guest g(system.GetMemory());
  auto& o = s_off;
  const auto& mm = o.setup.mode_melee;
  const int local = std::countr_zero(o.humans ? o.humans : o.ports);
  const auto session = Online::GameBridge::OfflineSession(o.setup, o.special);

  picojson::object j;
  j["v"] = picojson::value(1.0);
  j["sim"] = picojson::value(static_cast<double>(Replay::SIM_VERSION_FRAME_END));
  j["start_frame"] = picojson::value(static_cast<double>(DEFAULT_START_FRAME));
  j["match_index"] = picojson::value(0.0);
  j["seed"] = picojson::value(static_cast<double>(o.seed));
  j["init"] = picojson::value(Hex(o.init));
  if (o.marks)
    j["item_marks"] = picojson::value(static_cast<double>(*o.marks));
  j["setup_key"] = picojson::value(Hex(o.setup_key));
  j["setup_hash"] = picojson::value(
      fmt::format("{:016x}", HashSetupKey(o.setup_key, DEFAULT_START_FRAME, COUNTDOWN_INPUT_VERSION)));
  j["ports"] = picojson::value(static_cast<double>(o.ports));
  j["local_slot"] = picojson::value(static_cast<double>(local));
  j["host_slot"] = picojson::value(static_cast<double>(local));
  j["sync"] = SyncBlockJson(o.sync);
  picojson::array lists;
  for (const auto& l : o.tasks)
  {
    picojson::array names;
    for (const auto& n : l)
      names.emplace_back(n);
    lists.emplace_back(names);
  }
  j["tasks"] = picojson::value(lists);
  j["sync_task_order"] = picojson::value(true);
  j["gone"] = picojson::value(false);
  j["holds"] = picojson::value(picojson::array(4, picojson::value(0.0)));
  {
    // (The countdown's buttons as an online game's file has them too, for the Training Mode; playback
    // plays "offline"'s, which have the sticks.)
    std::vector<std::array<u16, MAX_LOBBY_PLAYERS>> rows;
    for (const auto& row : o.setup.countdown)
    {
      auto& buttons = rows.emplace_back();
      for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
      {
        const u8* pad = row.data() + port * INPUT_SIZE;
        buttons[port] = static_cast<u16>((pad[2] << 8 | pad[3]) & HOLD_BUTTONS);
      }
    }
    picojson::object cd;
    cd["from"] = picojson::value(static_cast<double>(OfflineMatch::COUNTDOWN_FROM));
    cd["a"] = picojson::value(CountdownAgreedJson(rows));
    j["cd"] = picojson::value(cd);
  }
  j["session"] = picojson::value(Hex(session));
  j["offline"] = OfflineMatch::ToJson(o.setup);
  if (const u32 at = Online::GameBridge::SongPickedAddress())
  {
    if (const u32 song = g.U32(at).value_or(0))
      j["song"] = picojson::value(static_cast<double>(song));
  }

  Replay::BeginInfo info;
  info.meta.offline = true;
  info.local_port = local;
  const u8 c = mm[MM_PLAYERS + local * MM_PLAYER_SIZE + PI_CONTROLLER];
  info.local_pad = o.humans && c >= 1 && c <= 8 ? c - 1 : -1;
  info.host = true;
  info.match_ports = o.ports;
  info.game = info.session_game = 1;
  info.start_frame = DEFAULT_START_FRAME;
  info.teams = mm[MM_IS_TEAMS] != 0;
  info.stage = static_cast<u16>(mm[0x1A] << 8 | mm[0x1B]);
  info.asl = o.setup.asl;
  for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
  {
    const u8* pl = mm.data() + MM_PLAYERS + port * MM_PLAYER_SIZE;
    info.char_kind[port] = pl[0];
    info.costume[port] = pl[PI_COLOR_FILE];
    info.team[port] = info.teams ? pl[PI_TEAM] : NO_TEAM;
    if (((o.ports & ~o.humans) >> port) & 1)
      info.meta.cpu[port] = pl[OfflineMatch::PI_CPU_RANK];
  }
  std::random_device rd;
  for (size_t i = 0; i < info.uid.size(); i += 4)
  {
    const u32 v = rd();
    std::memcpy(info.uid.data() + i, &v, 4);
  }
  info.setup_json = picojson::value(j).serialize();
  info.sim_version = Replay::SIM_VERSION_FRAME_END;
  INFO_LOG_FMT(BRAWLBACK, "replay: an offline match is recorded (ports {:#x}, players {:#x}{}), setup {}", o.ports,
               o.humans, o.special ? ", Special Versus" : "", Hex(o.setup_key));
  Replay::Begin(system, info);
}

// A frame has run: recorded, and whether the match ends with it (as RunFrame follows a session's).
static void OfflineFrame(Core::System& system)
{
  const Guest g(system.GetMemory());
  auto& o = s_off;
  const s64 f = o.next++;
  Replay::OnPass(f, OfflinePads(g));
  FrameRecord rec;
  const u32 crc = FrameChecksum(g, &rec);
  Replay::Parts parts;
  parts.rng = rec.rng;
  parts.fighters_crc = rec.fighters_crc;
  Replay::OnSave(system, f, crc, parts);
  Replay::Advance(f);

  const bool rule_set = IsGameSet(g);
  bool game_set = false;
  if (o.sd_stage == 0)
  {
    const bool tie = rule_set && SuddenDeathFollows(g);
    if (!tie)
      o.tie_frame = -1;
    else if (o.tie_frame < 0)
      o.tie_frame = f;
    if (o.tie_frame >= 0 && o.next >= o.tie_frame + END_AFTER_GAME_SET)
    {
      o.sd_stage = 1;
      INFO_LOG_FMT(BRAWLBACK, "replay: game set at frame {} is a tie: the match goes on to sudden death",
                   o.tie_frame);
    }
    game_set = rule_set && !tie;
  }
  else if (o.sd_stage == 1)
  {
    if (SceneShowsGameSet(g))
      o.clear_frame = -1;
    else if (o.clear_frame < 0)
      o.clear_frame = f;
    if (o.clear_frame >= 0 && o.next >= o.clear_frame + END_AFTER_GAME_SET)
      o.sd_stage = 2;
  }
  else
  {
    game_set = rule_set && SceneShowsGameSet(g);
  }
  const bool quit = !game_set && IsQuitRequested(g);
  if ((game_set || quit) && o.game_set_frame < 0)
  {
    o.game_set_frame = f;
    o.game_set_quit = quit;
  }
  if (o.game_set_frame >= 0 && o.next >= o.game_set_frame + END_AFTER_GAME_SET)
    OfflineEnd(system, o.game_set_quit ? "quit" : "game set");
  else if (o.next >= Replay::MAX_FRAMES - 1)
    OfflineEnd(system, "stopped");
}

// The loop top without a session. True: this pass is a wait for a file load.
static bool OfflineLoopTop(const Core::CPUThreadGuard& guard)
{
  auto& system = guard.GetSystem();
  const Guest g(system.GetMemory());
  auto& o = s_off;
  const bool melee = IsSceneMelee(g);
  if (!melee && !IsNextSceneMelee(g))
  {
    if (o.phase != OfflinePhase::Idle)
      OfflineStop(system);
    return false;
  }
  switch (o.phase)
  {
  case OfflinePhase::Idle:
    if (!melee && OfflineWanted(g))
      OfflineStart(system, "before the scene change");
    return false;
  case OfflinePhase::Seeded:
  {
    u32 fc;
    if (!melee || !IsSimStart(g, &fc))
      return false;
    o.phase = OfflineSimStart(system) ? OfflinePhase::Countdown : OfflinePhase::Over;
    if (o.phase == OfflinePhase::Over)
      INFO_LOG_FMT(BRAWLBACK, "replay: this offline match is not recorded (a fighter or stage of no menu)");
    return false;
  }
  case OfflinePhase::Countdown:
  {
    const u32 fc = g.U32(Addr::GAME_FRAME + 4).value_or(0);
    if (fc < OfflineMatch::COUNTDOWN_FROM)
      return false;
    auto& rows = o.setup.countdown;
    const size_t row = fc - OfflineMatch::COUNTDOWN_FROM;
    if (row > rows.size())
    {
      WARN_LOG_FMT(BRAWLBACK, "replay: the offline match's countdown jumped to game frame {}: not recorded", fc);
      o.phase = OfflinePhase::Over;
      return false;
    }
    if (row == rows.size())
      rows.emplace_back();
    rows[row] = OfflinePads(g);
    // (No pause before GO: a START here would only ever be read as one.)
    for (u32 port = 0; port < 4; ++port)
    {
      for (u32 off = 0; off < 0x18; off += 4)
        rows[row][port * INPUT_SIZE + off + 2] &= 0xEF;
    }
    if (fc + 1 < DEFAULT_START_FRAME)
      return false;
    if (RunIoWait(guard))
      return true;
    OfflineBegin(system);
    o.phase = Replay::Active() ? OfflinePhase::Running : OfflinePhase::Over;
    return false;
  }
  case OfflinePhase::Running:
    if (!melee)
    {
      OfflineGone(system);
      return false;
    }
    if (RunIoWait(guard))
      return true;
    OfflineFrame(system);
    return false;
  case OfflinePhase::Over:
    return false;
  }
  return false;
}

static void OfflineStageCreate(Core::System& system)
{
  const Guest g(system.GetMemory());
  auto& o = s_off;
  // (A sudden death builds the stage again in the same match.)
  if (o.phase == OfflinePhase::Running && (o.tie_frame >= 0 || o.sd_stage != 0))
    return;
  if (o.phase != OfflinePhase::Seeded)
  {
    // Not seen on its way: a match straight from another one (P+'s salty runback).
    if (o.phase == OfflinePhase::Running)
      OfflineEnd(system, "stopped");
    o.phase = OfflinePhase::Idle;
    if (!OfflineWanted(g))
      return;
    FillMatchMemory(system, "replay");
    OfflineStart(system, "at the stage's construction");
    return;
  }
  FillMatchMemory(system, "replay");
  OfflineSeed(system);
  PinSubstage(system, false, "at the stage's construction");
}

// Playback starts its match from the character select of the game's Wi-Fi menus, whose task lives on in
// the match: the order a match of the Versus menu has, with that task where it is here.
static std::vector<std::vector<std::string>> OfflineTaskOrder(const Guest& g, std::vector<std::vector<std::string>> order)
{
  const std::string wifi = "muWifiIterface";  // (the game's own spelling)
  const auto here = TaskOrderNames(g);
  for (size_t i = 0; i < here.size() && i < order.size(); ++i)
  {
    std::erase(order[i], wifi);
    for (size_t k = 0; k < here[i].size(); ++k)
    {
      if (here[i][k] == wifi)
        order[i].insert(order[i].begin() + std::min(k, order[i].size()), wifi);
    }
  }
  return order;
}

// Playback: the recorded match setup over the one the plugin made from the file's SESSION, before the
// match loads, so that the CPUs, handicaps, items and every rule are the recorded ones.
static void ApplyOfflineSetup(Core::System& system, const Guest& g, const OfflineMatch::Setup& setup)
{
  auto& memory = system.GetMemory();
  if (const auto mine = ModeMelee(g); !mine.empty())
  {
    std::string kept;
    const auto merged = OfflineMatch::MergeModeMelee(mine, setup, &kept);
    memory.CopyToEmu(*ModeMeleeAddr(g), merged.data(), merged.size());
    if (!kept.empty())
      INFO_LOG_FMT(BRAWLBACK, "replay: of the offline match's setup, kept as it is here (here/file):{}", kept);
  }
  if (const auto at = SetRuleAddr(g))
  {
    if (const u8* mine = g.Ptr(*at, OfflineMatch::SET_RULE_SIZE))
    {
      const auto merged = OfflineMatch::MergeSetRule({mine, OfflineMatch::SET_RULE_SIZE}, setup);
      memory.CopyToEmu(*at, merged.data(), merged.size());
    }
  }
  if (StageAlternates(g))
  {
    const u8 asl[2] = {static_cast<u8>(setup.asl >> 8), static_cast<u8>(setup.asl)};
    memory.CopyToEmu(ASL_BUTTONS, asl, 2);
  }
}

static void ApplyOfflinePadConfig(Core::System& system, const Guest& g, const OfflineMatch::Setup& setup)
{
  const u8* mine = g.Ptr(Addr::PAD_CONFIG, OfflineMatch::PAD_CONFIG_SIZE);
  if (!mine)
    return;
  const auto merged = OfflineMatch::MergePadConfig({mine, OfflineMatch::PAD_CONFIG_SIZE}, setup);
  system.GetMemory().CopyToEmu(Addr::PAD_CONFIG, merged.data(), merged.size());
}

// Every Code Menu line as the recording's player had it: offline the whole menu is theirs to set. A
// selection's value is one of the line's own options here, a number one the game can hold.
constexpr u32 CODE_MENU_TYPE = 2, CODE_MENU_MAX_VALUE = 0x14;
static std::vector<std::optional<u32>> OfflineCodeMenuValues(const Guest& g,
                                                             const std::vector<CodeMenuLine>& lines)
{
  std::vector<std::optional<u32>> out(lines.size());
  const auto& key = s.pb.setup_key;
  const auto at = PeerData::SetupKeyCodeMenuAt(key);
  if (!at || key.size() < *at + 4 * lines.size())
    return out;
  for (size_t i = 0; i < lines.size(); ++i)
  {
    if (PeerData::CodeMenuLineIsLocal(lines[i].text) || PeerData::CodeMenuLineKeysDefault(lines[i].text))
      continue;
    const u8* v = key.data() + *at + 4 * i;
    const u32 value = u32(v[0]) << 24 | u32(v[1]) << 16 | u32(v[2]) << 8 | v[3];
    const u8* type = g.Ptr(lines[i].addr + CODE_MENU_TYPE, 1);
    if (!type)
      continue;
    const bool ok = *type == 0 ? value <= g.U32(lines[i].addr + CODE_MENU_MAX_VALUE).value_or(0) :
                    *type == 1 ? std::abs(static_cast<s64>(static_cast<s32>(value))) <= 1'000'000 :
                                 std::isfinite(std::bit_cast<float>(value)) &&
                                     std::fabs(std::bit_cast<float>(value)) <= 1e6f;
    if (ok)
      out[i] = value;
    else
      WARN_LOG_FMT(BRAWLBACK, "replay: Code Menu line \"{}\" cannot be {:08x} here", lines[i].text, value);
  }
  return out;
}

// The Code Menu lines a replay takes from its recording (PeerData::ReplayCodeMenuLine::Recorded:
// the slot colours, only drawn), written before the match loads: the players' colours as the
// recorder saw them, whatever this plugin made of the recorded SESSION.
void ApplyRecordedCodeMenu(Core::System& system, const Guest& g)
{
  const auto lines = CodeMenuValueLines(g);
  const auto values = s.pb.offline ?
                          OfflineCodeMenuValues(g, lines) :
                          PeerData::RecordedCodeMenuValues(s.pb.setup_key, ReplayCodeMenuLines(g, lines));
  for (size_t i = 0; i < lines.size(); ++i)
  {
    const auto mine = g.U32(lines[i].addr + CODE_MENU_VALUE);
    if (!values[i] || !mine || *mine == *values[i])
      continue;
    INFO_LOG_FMT(BRAWLBACK, "replay: Code Menu line \"{}\" {} as recorded (was {})", lines[i].text,
                 *values[i], *mine);
    WriteU32(system, lines[i].addr + CODE_MENU_VALUE, *values[i]);
  }
}

// Tests (PPR_GPRB_TEST_CODE_MENU="Autosave Replays=1;Player 1=7"): at the live barrier, before the
// setup is compared and recorded, the first value line whose text starts with each name gets that
// value, as a machine with another plugin (or other settings) would have had. Every peer of the
// match needs the same, or the barrier refuses it.
void WriteTestCodeMenuValues(Core::System& system, const Guest& g)
{
  const char* env = std::getenv("PPR_GPRB_TEST_CODE_MENU");
  if (!env)
    return;
  const auto lines = CodeMenuValueLines(g);
  for (const auto& item : SplitString(env, ';'))
  {
    const size_t eq = item.find('=');
    if (eq == std::string::npos)
      continue;
    const std::string name = item.substr(0, eq);
    const auto line = std::find_if(lines.begin(), lines.end(),
                                   [&](const CodeMenuLine& l) { return l.text.starts_with(name); });
    if (line == lines.end())
      continue;
    const u32 value = static_cast<u32>(std::strtoul(item.c_str() + eq + 1, nullptr, 0));
    WriteU32(system, line->addr + CODE_MENU_VALUE, value);
    WARN_LOG_FMT(BRAWLBACK, "gprb: PPR_GPRB_TEST_CODE_MENU: \"{}\" = {}", line->text, value);
  }
}

// The match start (ApplyMatchStart's joiner side): the recorded host's stage variant, the costumes
// of a team battle recorded before 2026-10-12, the recorded slot colours, the seeds of the recorded
// session seed and match index, the serial counter.
void ApplyPlaybackStart(Core::System& system, std::string_view when)
{
  const Guest g(system.GetMemory());
  if (s.pb.offline)
    ApplyOfflineSetup(system, g, *s.pb.offline);
  const auto mine = InitBlock(g);
  bool rejected = false;
  // (A preview keeps the game's own init block: it has no recorded one.)
  const auto merged = s.pb.preview ? mine : PeerData::MergeInitBlock(mine, s.pb.init, &rejected);
  // (An offline game's own setup is over the game's already, its bytes the game changes while loading left out.)
  if (rejected && !s.pb.offline)
  {
    WARN_LOG_FMT(BRAWLBACK, "replay: the recorded match init block differs beyond the stage variant; "
                            "kept ours ({} against {})",
                 Hex(mine), Hex(s.pb.init));
  }
  if (const auto mm = ModeMeleeAddr(g); mm && merged != mine)
    system.GetMemory().CopyToEmu(*mm + INIT_BLOCK_OFFSET, merged.data(), merged.size());
  PinSubstage(system, false, "at the match start");
  if (!s.pb.preview)
  {
    if (!s.pb.offline)
      RestoreLegacyTeamCostumes(system, g);
    ApplyRecordedCodeMenu(system, g);
    // (A file from before they were kept: as a fresh game has them, not as the last replay
    // played in this Dolphin left them.)
    WriteMatchMarks(system, s.pb.item_marks.value_or(0), "the recording's");
  }
  // (An offline game framed for a 4:3 screen plays so: the plugin has set its camera.)
  if (!s.pb.offline || !s.pb.offline->standard_camera)
    PinScreenSetting(system);
  const auto seeds = MatchSeeds(s.pb.seed, s.pb.match_index);
  WriteU32(system, Addr::MTRAND_DEFAULT_SEED, seeds[0]);
  WriteU32(system, Addr::MTRAND_OTHER_SEED, seeds[1]);
  WriteU32(system, Addr::LIBC_RAND_NEXT, seeds[2]);
  WriteU32(system, Addr::OBJECT_SERIAL_COUNTER, SERIAL_COUNTER_START);
  MoveTaskIdsOutOf(system, SERIAL_COUNTER_START, "at the replay's match start");
  s.did_frame0 = true;
  INFO_LOG_FMT(BRAWLBACK, "replay: match RNG seeded ({:08x} {:08x} {:08x}){}{}", seeds[0], seeds[1],
               seeds[2], when.empty() ? "" : " ", when);
}

bool PlaybackLoopTop(const Core::CPUThreadGuard& guard)
{
  auto& system = guard.GetSystem();
  const Guest g(system.GetMemory());
  if (s.phase != Phase::Armed)
  {
    if (!IsSceneMelee(g) && !IsNextSceneMelee(g))
      s.await_scene_exit = false;
    return false;
  }
  const bool melee_pending = !IsSceneMelee(g) && IsNextSceneMelee(g) && !s.await_scene_exit;
  if (!IsSceneMelee(g) && !melee_pending)
  {
    s.did_frame0 = false;
    s.await_scene_exit = false;
    return false;
  }
  if (s.await_scene_exit)
    return false;
  if (!s.did_frame0)
    ApplyPlaybackStart(system, melee_pending ? "before the scene change" : "");
  if (melee_pending)
    return false;
  u32 fc;
  if (!IsSimStart(g, &fc))
    return false;

  // A live game armed from its setup alone (spectating): its stage loaded while the players'
  // first frames were on their way, and its countdown starts once they are here. The stream comes
  // at the speed of play, so by the countdown's end the live buffer's 2 s are too, and GO does not
  // stop for "Buffering".
  if (s.pb.live && s.pb.file->pads.empty())
  {
    if (s.pb.cut || s.pb.stopped)
    {
      // Cut before any frames came: the game leaves the match as after a stop on the way in.
      if (s.pb.cut)
      {
        INFO_LOG_FMT(BRAWLBACK, "replay: the live game was cut before its first frames");
        OSD::AddMessage("This game wasn't streamed.", OSD::Duration::NORMAL, OSD::Color::YELLOW);
      }
      s.pb.stopped = true;
      s.pb.finished = true;
      s.pb.end_quit_left = true;
      s.phase = Phase::Ended;
      s.await_scene_exit = true;
      return false;
    }
    SetWhere("replay waiting for frames");
    OSD::AddTypedMessage(OSD::MessageType::SpectateWaiting, "Game found, waiting for data...",
                         1000, OSD::Color::CYAN);
    AsyncRequests::GetInstance()->PushEventWhileStopped([] {
      if (g_presenter)
        g_presenter->RedrawLastFrame();
    });
    system.GetFifo().GpuMaySleep();
    StandStill();
    PlaybackWait(
        system,
        [] {
          return s.phase != Phase::Armed || s.pb.stopped || s.pb.cut || !s.pb.file->pads.empty();
        },
        std::chrono::milliseconds(33));
    if (s.phase != Phase::Armed)
      return false;
    Spin("the replay waits for its first frames");
    return true;
  }

  // The barrier: the match must be the recorded one (the setup the live peers compared), then the
  // recorded host's sync block and task order, as a joiner applies its host's.
  const auto fail = [&](std::string why) {
    s.pb.error = std::move(why);
    s.error = s.pb.error;
    ERROR_LOG_FMT(BRAWLBACK, "replay: {}", s.pb.error);
    OSD::AddMessage(fmt::format("This replay cannot be played: {}", s.pb.error),
                    OSD::Duration::VERY_LONG, OSD::Color::RED);
    s.phase = Phase::Error;
    s.await_scene_exit = true;
    // The game ends the match it started (as after a disconnect) instead of playing it on.
    s.pb.end_disconnected = true;
    return false;
  };
  // The players' controls: the game gave each port its own as the match loaded.
  if (s.pb.offline)
    ApplyOfflinePadConfig(system, g, *s.pb.offline);
  // The Code Menu lines the match never reads (PeerData::ReplayCodeMenuLine) are not compared:
  // the recorder's plugin may have written other values in them (Autosave Replays was ON before
  // 2026-10-18). Live peers still compare every line.
  // A recording from before launcher 0.2.36 has the game's own damage gauge rule and flag in its
  // key, which SetupKey no longer holds (bug report #573: every older P+ replay was refused).
  const auto key = s.pb.offline ? OfflineSetupKey(g) : SetupKey(g);
  const auto recorded = PeerData::ReplaySetupKey(key, PeerData::DamageGaugeSetupKey(s.pb.setup_key),
                                                 ReplayCodeMenuLines(g, CodeMenuValueLines(g)));
  if (s.pb.preview)
  {
    INFO_LOG_FMT(BRAWLBACK, "replay: a preview (made up by the launcher): its setup is not compared");
  }
  else if (key != recorded)
  {
    WARN_LOG_FMT(BRAWLBACK, "replay: the match's setup differs from the recording's:\n  here {}\n  file {}",
                 Hex(key), Hex(s.pb.setup_key));
    WARN_LOG_FMT(BRAWLBACK, "replay: it differs in (file as the peer): {}",
                 fmt::join(PeerData::SetupKeyDiff(key, recorded), "; "));
    if (!s.pb.play_anyway)
      return fail("its match could not be rebuilt here (the setup differs)");
  }
  else if (key != s.pb.setup_key)
  {
    INFO_LOG_FMT(BRAWLBACK, "replay: what the match does not read (Code Menu lines, the damage "
                            "gauge from before 0.2.36) differs from the recording's (not compared): {}",
                 fmt::join(PeerData::SetupKeyDiff(key, s.pb.setup_key), "; "));
  }
  const u8* now = s.pb.offline ? g.Ptr(ModeMeleeAddr(g).value_or(0), Addr::MODE_MELEE_SIZE) : nullptr;
  const u32 human = now ? OfflineMatch::FighterPorts({now, Addr::MODE_MELEE_SIZE}) : HumanPorts(g);
  if (human != s.pb.ports)
    return fail(fmt::format("its players could not be rebuilt here (ports {:#x}, recorded {:#x})",
                            human, s.pb.ports));
  s.match_ports = s.pb.ports;
  s.local_slot = s.pb.local_slot;
  s.peers = {};
  for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
    s.peers[port].expected = port != s.local_slot && ((s.match_ports >> port) & 1);
  s.gone_enabled = std::popcount(s.match_ports) >= 3 && !s.pb.offline;
  s.gone_addr = s.quit_addr = 0;
  s.session_addr = Online::GameBridge::SessionAddress();
  s.gone_written.fill(0);
  if (s.gone_enabled && s.session_addr)
  {
    s.gone_addr = s.session_addr + GONE_FLAG_OFFSET;
    s.quit_addr = s.session_addr + Online::GameBridge::SESSION_QUIT_PORTS;
  }
  // (A preview plays its own boot's state: no recorded host to take it from.)
  if (!s.pb.preview)
    WriteSyncBlock(system, s.pb.sync);
  s.holds = s.pb.holds;
  s.holds_valid = true;
  CountdownInputReset();
  if (s.pb.cd_from)
  {
    s.cd_on = true;
    s.cd_from = s.pb.cd_from;
    s.cd_agreed = s.pb.cd;
  }
  int relinked = 0;
  if (s.pb.sync_task_order)
  {
    relinked = ApplyTaskOrder(system, s.pb.offline ? OfflineTaskOrder(g, s.pb.tasks) : s.pb.tasks);
    if (relinked < 0)
      WARN_LOG_FMT(BRAWLBACK, "replay: the recorded task lists differ from this game's; not relinked");
  }
  INFO_LOG_FMT(BRAWLBACK, "replay: barrier passed (ports {:#x}, task lists relinked: {}), "
                          "countdown until game frame {}",
               s.match_ports, relinked, StartFrame());
  s.pb.started = true;
  s.pb.marks_unknown = !s.pb.item_marks && !s.pb.preview && !s.pb.live && DragoonDue(g);
  // A spectator who joined a game well under way catches up to the live edge at once; one there
  // from its start watches it from the start (docs/design/spectating.md §6.2).
  if (s.pb.live && s.pb.catch_up_at_start && s.pb.file->pads.size() > LIVE_JOIN_CATCH_UP_FRAMES)
  {
    s.pb.join_catch_up = true;
    s.pb.catch_up = true;
    s.pb.joining = true;
    s.pb.catch_frames = 0;
  }
  s.phase = Phase::Countdown;
  BrawlOnline::GetEngine().ResetThrottleToNow();
  PadsSetCurrent(0xF, CountdownSlots());
  PadsOnLoopTop(system);
  SetLoopDefault();
  return true;
}

// The barrier's setup hashes differ: which fields, from the key the peer sent with its hash (bug
// report #40, where only the two hashes were logged and the other machine's logs were not to be
// had). Both machines log it, each against the other's key.
static void LogSetupDifference(int slot, const PeerView& p)
{
  if (p.setup_key.empty())
  {
    ERROR_LOG_FMT(BRAWLBACK, "gprb: P{} sent no setup key (an older build): our setup {}", slot + 1,
                  Hex(s.setup_key));
    return;
  }
  const u64 theirs = HashSetupKey(p.setup_key, p.setup_start.value_or(0),
                                  static_cast<u8>(p.setup_cv.value_or(0)));
  if (theirs != p.setup_hash)
  {
    ERROR_LOG_FMT(BRAWLBACK, "gprb: P{}'s setup key is not the one of its hash {:016x} (an older "
                  "message): ours {}, P{}'s {}",
                  slot + 1, p.setup_hash, Hex(s.setup_key), slot + 1, Hex(p.setup_key));
    return;
  }
  const auto lines = PeerData::SetupKeyDiff(s.setup_key, p.setup_key);
  if (lines.empty())
  {
    ERROR_LOG_FMT(BRAWLBACK,
                  "gprb: P{}'s setup is the same as ours, but its hash covers start frame {} and "
                  "countdown input v{} (ours {}, v{})",
                  slot + 1, p.setup_start.value_or(0), p.setup_cv.value_or(0), s.setup_start,
                  COUNTDOWN_INPUT_VERSION);
    return;
  }
  ERROR_LOG_FMT(BRAWLBACK, "gprb: P{}'s setup differs from ours in: {}", slot + 1,
                fmt::join(lines, "; "));
  INFO_LOG_FMT(BRAWLBACK, "gprb: P{}'s setup: {}", slot + 1, Hex(p.setup_key));
}

void OnPadPass(Core::System& system, const RawPads& pads, Clock::time_point at)
{
  if (!s.early_input)
    return;
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  OnPadPassLocked(system, pads, at);
  // The forward pass's pass: whatever happened, the loop top's batch goes now.
  if (!BrawlOnline::GetEngine().IsRollbackResimulating())
    EiReleaseBatch();
}

// Main loop watchdog. The stall tracer (Core/StallTracer.cpp) reports a CPU thread that stops
// making VI fields; a game whose main thread loops forever in its own code, interrupts and the
// other threads running, still makes them, and the session just never sees its loop top again
// (bug report #218, ZOC#684, launcher 0.1.120, and #201/#202: a GameCube player against a
// Classic Controller player froze at session frame 2 in most games, the music racing on; the
// logs end there). Once a session that drives the loop has not had a loop top for
// LOOP_STALL_FIRST_S of emulated time, and again at LOOP_STALL_SECOND_S, OnField logs where the
// game is: the pass, the main thread's PC, LR, interrupts and stack, and every guest thread. Emulated
// time: the waits at the loop top (the peer, the barriers, a paused Dolphin) let none pass.
constexpr double LOOP_STALL_FIRST_S = 1.0;
constexpr double LOOP_STALL_SECOND_S = 3.0;

void NoteLoopTop(Core::System& system)
{
  const u64 now = BrawlOnline::GetEngine().GetTicks();
  if (s.loop_stall_reports > 0)
  {
    WARN_LOG_FMT(BRAWLBACK, "gprb: the game is back at its loop top after {:.1f} s of emulated time",
                 static_cast<double>(now - s.loop_top_ticks) /
                     BrawlOnline::GetEngine().GetTicksPerSecond());
  }
  s.loop_top_ticks = now;
  s.loop_stall_reports = 0;
}

// A replay being rendered whose game does not come back from a frame. A game that crashed for its
// players crashes again in the last frame they recorded, and a clip only ended at the loop top after
// its last frame: the video stood at 99% until the launcher gave it up and deleted it (bug report
// #1212). The clip ends here instead, with the crash's stopped picture as its last. After the first
// report's time when no frame was left to come, else after the second's (a long load may still end).
void RenderedGameHung(Core::System& system)
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  auto& pb = s.pb;
  if (s.mode != Mode::Playback || s.phase != Phase::Running || !pb.file || !pb.clip_record || pb.hung)
    return;
  const bool last_frame = s.current_frame >= PlaybackLast() ||
                          (pb.clip_end >= 0 && s.current_frame >= pb.clip_end);
  if (!last_frame && s.loop_stall_reports < 2)
    return;
  pb.hung = true;
  if (pb.clip_recording)
  {
    pb.clip_armed = false;
    pb.clip_done = true;
    EndClipSegment(system);
  }
  WARN_LOG_FMT(BRAWLBACK, "replay: the game crashed at frame {} of {} while rendered: {}",
               s.current_frame, PlaybackLast(),
               pb.clip_done ? "the clip ends there" : "its clip was not reached");
}

void OnField(Core::System& system)
{
  if (s.mode == Mode::None || !DrivesLoop() || s.loop_top_ticks == 0 || s.loop_stall_reports >= 2)
    return;
  auto& ct = BrawlOnline::GetEngine();
  const u64 now = ct.GetTicks();
  if (now < s.loop_top_ticks)
    return;
  const double seconds =
      static_cast<double>(now - s.loop_top_ticks) / BrawlOnline::GetEngine().GetTicksPerSecond();
  if (seconds < (s.loop_stall_reports == 0 ? LOOP_STALL_FIRST_S : LOOP_STALL_SECOND_S))
    return;
  ++s.loop_stall_reports;
  const Core::CPUThreadGuard guard(system);
  const auto& ppc = system.GetPPCState();
  const auto rd = [&](u32 a) {
    return PowerPC::MMU::HostIsRAMAddress(guard, a) ? PowerPC::MMU::HostRead<u32>(guard, a) : 0u;
  };
  const int i = s.iteration;
  WARN_LOG_FMT(BRAWLBACK,
               "gprb: the game has not been back at its loop top for {:.1f} s of emulated time "
               "(phase {}, session frame {}, pass {} of {} for frame {}, {}, at {}): main thread at "
               "{:08x}, lr {:08x}, interrupts {}, current thread {:08x}, stack{}",
               seconds, PhaseName(s.phase), s.current_frame, i + 1, s.ops.adv_count,
               i < s.ops.adv_count ? s.ops.adv_frame[i] : -1,
               ct.IsRollbackResimulating() ? "re-run" : "presented", s.cpu_where.load(), ppc.pc,
               ppc.spr[SPR_LR], ppc.msr.EE ? "on" : "off", rd(0x800000E4),
               GuestBacktrace(guard, ppc.gpr[1], 16));
  for (const auto& t : system.GetPowerPC().GetDebugInterface().GetThreads(guard))
    WARN_LOG_FMT(BRAWLBACK, "gprb:   thread {}", ThreadReport(guard, t->GetAddress()));
  RenderedGameHung(system);
}

// After a recorded game's end, while the game still shows it (GAME!; online it then goes straight
// back to the CSS): the recording player's buttons as the game reads them, for a Manual Clip
// Hotkey pressed there (Replay::OnAfterEnd; Sarah's board, 2026-11-14). The window closes once the
// game leaves the match scene.
void KeepButtonsAfterEnd(Core::System& system, int pad)
{
  const Guest g(system.GetMemory());
  if (!IsSceneMelee(g) || pad < 0 || pad >= 8)
  {
    Replay::EndAfter();
    return;
  }
  // The controller's own pad (the pad thread's newest): the game's pad of that port is another
  // player's after a game set (PadsKeepLocalAfterEnd puts this controller in this player's port).
  const auto counter = g.U32(Addr::GAME_FRAME + 0x14);
  const RawPads raw = PadsLatestRaw();
  const u8* p = raw.data() + static_cast<size_t>(pad) * Addr::PAD_STRIDE;
  const u32 buttons = (u32{p[0]} << 24) | (u32{p[1]} << 16) | (u32{p[2]} << 8) | p[3];
  if (counter)
    Replay::OnAfterEnd(*counter, static_cast<u16>(buttons & 0xFFFF));
}

bool OnLoopTop(const Core::CPUThreadGuard& guard)
{
  s.watch_loop_tops.fetch_add(1, std::memory_order_relaxed);
  SetWhere("looptop lock");
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  SetWhere("looptop");
  auto& system = guard.GetSystem();
  NoteLoopTop(system);
  ResimHide::Restore(system);
  if (const int pad = Replay::AfterEndPad(); pad >= 0)
    KeepButtonsAfterEnd(system, pad);

  // Sounds of mispredicted runs are stopped here, between passes (guest calls that return here).
  if (s.gcall_active ||
      (s.phase == Phase::Running && (!s.snd_to_stop.empty() || s.tune_restored ||
                                     s.song_to_start != 0xFFFFFFFF)))
  {
    if (RunSoundStops(guard))
      return true;
  }

  if (s.mode == Mode::None)
  {
    if (s.phase == Phase::Running || s.phase == Phase::Barrier || s.phase == Phase::Countdown ||
        s.phase == Phase::StartBarrier)
    {
      EndRunning(system, s.end_reason.empty() ? "stopped" : s.end_reason);
      s.phase = Phase::Idle;
      SetLoopDefault();
      return true;
    }
    if (s_pair_scene)
    {
      const Guest pg(system.GetMemory());
      if (!IsSceneMelee(pg) && !IsNextSceneMelee(pg))
        s_pair_scene = false;
    }
    return OfflineLoopTop(guard);
  }
  if (s_off.phase != OfflinePhase::Idle)
    OfflineStop(system);

  // A replay stopped in its match (StopPlayback): the session ends here; the game then leaves the
  // match (end_quit_left).
  if (s.mode == Mode::Playback && s.pb.stopped && InMatchPhase())
  {
    EndRunning(system, "stopped");
    SetLoopDefault();
    return true;
  }

  if (s.mode == Mode::Network && s.peer_left && InMatchPhase())
  {
    // The game was already over: its game set (or quit) was final before the peer left, only the
    // session's end frame (END_AFTER_GAME_SET later) had not come yet. It ends with its result,
    // as the peer's game ended it, and the game still shows DISCONNECTED (bug report #267: the
    // loser's PC stalled 20 s around that end frame; the winner's game had ended the set and
    // closed the connection by then, the loser's game ended the decisive game as a disconnect
    // with no winner, and mm, with one game's result only, never rated the set).
    // 3-4 players: not once a leaver is gone in the game (ReadGameResult would leave them out,
    // unlike the others' results).
    const bool gone_in_game =
        s.gone_enabled && std::any_of(s.gone_written.begin(), s.gone_written.end(),
                                      [](u8 g) { return g != 0; });
    if (s.game_set_final && s.phase == Phase::Running && !gone_in_game)
    {
      INFO_LOG_FMT(BRAWLBACK, "gprb: the peer left ({}) after the {} at frame {} was final: the "
                              "game ends with its result",
                   s.peer_left_reason, s.game_set_quit ? "quit" : "game set", s.game_set_frame);
      EndRunning(system, s.game_set_quit ? "quit" : "game set");
    }
    else
    {
      EndRunning(system, s.peer_left_reason);
    }
    s.phase = Phase::Ended;
    s.disconnected = true;
    s.error = s.peer_left_reason;
    SetLoopDefault();
    return true;
  }

  // A desync ends the game with no winner (no game result), still connected: the game shows
  // DESYNC DETECTED and goes back to the character select for the next game.
  if (s.mode == Mode::Network && s.desync_end && s.phase == Phase::Running)
  {
    // The peer found it first (our own detection logged the calls already): the frame it named,
    // or, from an older peer, the newest frames.
    if (s.desync_frame >= 0)
      LogRngCalls(s.desync_frame, "desync");
    else
      LogRngCalls(s.snd_max_frame, "desync the peer found (frame not known; the newest frames)");
    // Our own check has not seen it yet: our parts of the frame the peer named, for its log.
    if (s.desync_frame >= 0 && !s.desync_parts_sent)
      SendDesync(s.desync_frame);
    EndRunning(system, "desync");
    s.desync_end = false;
    s.desynced = true;
    SetLoopDefault();
    return true;
  }

  if (s.phase == Phase::Running)
  {
    if (RunIoWait(guard))
      return true;
    return RunFrame(guard);
  }

  const Guest g(system.GetMemory());

  if (s.phase == Phase::Countdown || s.phase == Phase::StartBarrier)
  {
    if (!IsSceneMelee(g))
    {
      EndRunning(system, "left the match scene during the countdown");
      return false;
    }
    const u32 fc = g.U32(Addr::GAME_FRAME + 4).value_or(0);
    // Live countdown buttons: this player's, then the host's for the frame about to run.
    if (s.mode == Mode::Network && s.cd_on)
    {
      if (s.phase == Phase::Countdown)
        CountdownSample(fc);
      CountdownAgree();
      SendCountdownInput();
      const CountdownWaitResult waited =
          s.phase == Phase::Countdown ? CountdownWait(system, fc + 1) : CountdownWaitResult::Went;
      if (waited == CountdownWaitResult::Paused)
      {
        Spin("the emulation is paused or stopping (countdown input)");
        return true;
      }
      if (waited == CountdownWaitResult::NeverCame)
      {
        s.error = "the countdown's input never came";
        EndRunning(system, s.error);
        s.phase = Phase::Error;
        SetLoopDefault();
        return true;
      }
    }
    PadsSetCurrent(0xF, CountdownSlots(fc + 1));
    PadsOnLoopTop(system);
    ApplyPeerDrops();
    if (s.mode == Mode::Network && s.phase == Phase::Countdown && !PumpGekkoInCountdown(system))
    {
      s.error = s.error.empty() ? "gekko session failed in the countdown" : s.error;
      EndRunning(system, s.error);
      s.phase = Phase::Error;
      SetLoopDefault();
      return true;
    }
    if (s.phase == Phase::Countdown && fc + 1 < StartFrame())
      return false;  // run the frame normally (the HLE hook's default)
    // No file read may be in flight when the base snapshot is taken (countdown preloads).
    if (s.phase == Phase::Countdown && RunIoWait(guard))
      return true;
    if (s.phase == Phase::Countdown && RunForceFinal(guard))
      return true;
    if (s.mode == Mode::Playback)
    {
      // The recorded frames from here: no rollback, no GekkoNet, nobody to wait for. The region
      // set is only resolved, for the keyframes of seeking.
      PreparePlaybackKeyframes(system);
      StartRunning(system);
      BrawlOnline::GetEngine().ResetThrottleToNow();
      return RunFrame(guard);
    }
    if (s.mode == Mode::SyncTest)
    {
      if (auto err = PrepareRegionSet(system, s.st_opts.region_set))
      {
        s.phase = Phase::Error;
        s.error = *err;
        return false;
      }
      if (!CreateGekko(true, static_cast<int>(std::popcount(s.st_opts.ports & 0xF))))
      {
        s.phase = Phase::Error;
        s.error = "gekko_create failed";
        return false;
      }
      StartRunning(system);
      return RunFrame(guard);
    }
    if (s.phase == Phase::Countdown)
    {
      if (auto err = PrepareRegionSet(system, s.net_opts.region_set))
      {
        s.phase = Phase::Error;
        s.error = *err;
        return false;
      }
      // Normally created when the countdown started (PumpGekkoInCountdown).
      if (!s.gekko && !CreateGekko(false, std::popcount(s.match_ports)))
      {
        s.phase = Phase::Error;
        s.error = "gekko_create failed";
        return false;
      }
      if (s.cd_on)
      {
        INFO_LOG_FMT(BRAWLBACK, "gprb: countdown input: {} (waited {} times, {:.1f} ms, at most {:.1f})",
                     CountdownInputText(), s.cd_waits, s.cd_wait_ms, s.cd_wait_ms_max);
      }
      // The replay, now that the countdown's input is all known (its SETP has it).
      BeginReplay(system);
      // The region set is in place now: the save of frame 0 the countdown's handshake returned.
      s.defer_initial_save = false;
      if (s.initial_save_deferred)
      {
        s.initial_save_deferred = false;
        InitialSave(system, s.deferred_initial_checksum, s.deferred_initial_frame);
        s.deferred_initial_checksum = nullptr;
      }
      s.at_start = true;
      s.barrier_since = Clock::now();
      s.wait_logs = 0;
      s.phase = Phase::StartBarrier;
      SendState();  // the peer's barrier waits for at_start: not until the next 50 ms tick
      INFO_LOG_FMT(BRAWLBACK, "gprb: at the start barrier (game frame {}, GekkoNet synced {})",
                   fc + 1, s.gekko_started);
    }
    // StartBarrier: wait on the host for GekkoNet's handshake and the peer.
    SetWhere("startbarrier");
    auto& ct = BrawlOnline::GetEngine();
    for (;;)
    {
      if (!s.gekko_started)
      {
        // GekkoNet sends its sync requests from gekko_update_session (not from the network
        // poll), so update without adding local input until the session has started. The update
        // that first sees the peer synced may return frame 0's save and advance events (inputs
        // from the local delay): keep them for the first RunFrame.
        int count = 0;
        GekkoGameEvent** events = gekko_update_session(s.gekko, &count);
        NoteGekkoPoll();
        if (!ProcessGekkoUpdate(system, events, count))
        {
          s.error = s.error.empty() ? "gekko session failed at the start barrier" : s.error;
          EndRunning(system, s.error);
          s.phase = Phase::Error;
          SetLoopDefault();
          return true;
        }
        if (s.ops.adv_count > 0)
        {
          s.prefetched_ops = s.ops;
          s.ops_prefetched = true;
        }
      }
      else
      {
        gekko_network_poll(s.gekko);
        NoteGekkoPoll();
      }
      // The host's last countdown buttons again, for a joiner whose copy of them was lost.
      SendCountdownInput();
      ApplyPeerDrops();
      // Every player still in the match is at the start barrier; the host waits for the slowest
      // round trip's half (a 1v1: the peer's).
      bool all_at_start = true;
      double rtt = 0;
      ForEachPeer([&](int, const PeerView& p) {
        if (p.left)
          return;
        all_at_start = all_at_start && p.at_start;
        rtt = std::max(rtt, std::clamp(p.rtt_ms, 0.0, PeerData::MAX_RTT_MS));
      });
      const bool host = IsHost();
      if (host && !s.go && all_at_start && s.gekko_started)
      {
        s.go = true;
        // Sent now: each joiner starts when "go" arrives, the host RTT/2 after sending it. On the
        // 50 ms state tick the joiner started up to 50 ms (3 frames) after the host, and time
        // sync then needed seconds to close that gap.
        SendState();
        s.start_at = Clock::now() + std::chrono::microseconds(static_cast<s64>(rtt * 500.0));
      }
      const PeerView* hp = HostPeer();
      const bool start = host ? (s.go && s.start_at && Clock::now() >= *s.start_at) :
                                (hp && hp->go && s.gekko_started);
      if (start)
      {
        INFO_LOG_FMT(BRAWLBACK, "gprb: start barrier passed after {:.0f} ms",
                     std::chrono::duration<double, std::milli>(Clock::now() - s.barrier_since)
                         .count());
        StartRunning(system);
        ct.ResetThrottleToNow();
        return RunFrame(guard);
      }
      if (s.peer_left)
        return OnLoopTop(guard);  // ends the session (peer gone)
      if (Clock::now() - s.barrier_since > std::chrono::seconds(60))
      {
        s.error = "start barrier timed out";
        EndRunning(system, s.error);
        s.phase = Phase::Error;
        SetLoopDefault();
        return true;
      }
      if (!CpuRunning(system))
      {
        Spin("the emulation is paused or stopping (at the start barrier)");
        return true;
      }
      LogWait("at the start barrier", s.barrier_since);
      ShowWait(system, WaitOn::StartBarrier, Clock::now() - s.barrier_since,
               std::chrono::seconds(60), true);
      s.mutex.unlock();
      std::this_thread::sleep_for(std::chrono::microseconds(500));
      s.mutex.lock();
    }
  }

  if (s.mode == Mode::SyncTest && s.phase == Phase::Armed)
  {
    // Normally the first simulation frame; any countdown frame before start_frame also works
    // (e.g. after loading a savestate taken in the countdown).
    u32 fc;
    if (!IsSceneMelee(g))
      return false;
    IsSimStart(g, &fc);
    const u32 pc = g.U32(Addr::GAME_FRAME + 0x14).value_or(0);
    if (fc < 1 || pc <= fc || fc + 1 >= s.st_opts.start_frame)
      return false;
    s.holds_valid = false;  // neutral countdown
    s.holds_until = 0;
    CountdownInputReset();
    s.phase = Phase::Countdown;
    PadsSetCurrent(0xF, CountdownSlots());
    PadsOnLoopTop(system);
    return false;
  }

  if (s.mode == Mode::Playback)
    return PlaybackLoopTop(guard);

  if (s.mode != Mode::Network)
    return false;

  if (s.phase == Phase::Connected || s.phase == Phase::Connecting)
  {
    // The match setup and seeds are applied at the first loop top that sees the scene change to
    // scMelee pending, or else the first one in scMelee: before the match scene starts loading.
    // (Some paths into the match, e.g. the online CSS's Versus setup, construct the stage within
    // the pass that switches the scene; the stage's constructor shuffles the fighters' start
    // points with g_mtRand and reads the stage variant from the init block.)
    const bool melee_pending = !IsSceneMelee(g) && IsNextSceneMelee(g) && !s.await_scene_exit;
    if (!IsSceneMelee(g) && !melee_pending)
    {
      s.did_frame0 = false;
      s.await_scene_exit = false;
      s.desynced = false;
      if (!IsNextSceneMelee(g))
        s_pair_scene = false;
      return false;
    }
    if (s.await_scene_exit)
      return false;
    if (!s.did_frame0 && s.phase == Phase::Connected && (IsHost() || s.have_seed))
    {
      switch (ApplyMatchStart(system, melee_pending ? "before the scene change" : "", true))
      {
      case MatchStart::Error:
        return false;
      case MatchStart::Stopped:
        Spin("the match start stopped the loop");
        return true;
      case MatchStart::Done:
        break;
      }
    }
    if (melee_pending)
      return false;
    u32 fc;
    if (s.phase != Phase::Connected || !IsSimStart(g, &fc))
      return false;
    // The first frame of the match simulation: the barrier.
    WriteTestCodeMenuValues(system, g);
    s.setup_hash = SetupHash(g, StartFrame());
    s.setup_key = SetupKey(g);
    s.setup_start = StartFrame();
    // Tests (PPR_GPRB_TEST_SETUP_DIFF=<port 1-4>): that player's key has its last byte changed (a
    // Code Menu value), as a machine that built another setup would have.
    if (const char* diff = std::getenv("PPR_GPRB_TEST_SETUP_DIFF");
        diff && std::atoi(diff) == s.local_slot + 1 && !s.setup_key.empty())
    {
      s.setup_key.back() ^= 0xFF;
      s.setup_hash = HashSetupKey(s.setup_key, s.setup_start, COUNTDOWN_INPUT_VERSION);
      WARN_LOG_FMT(BRAWLBACK, "gprb: PPR_GPRB_TEST_SETUP_DIFF: our setup key's last byte changed");
    }
    s.task_order = TaskOrderNames(g);
    // The match's ports: a 1v1 is P1 and P2. With ports, the human ports of the game's own match
    // setup, which the peers compare (the setup hash): each must be this player or a peer of the
    // session, and every peer still in the session must have one.
    if (!s.ported)
    {
      s.match_ports = 0x3;
    }
    else
    {
      s.match_ports = HumanPorts(g);
      std::string problem;
      if (!(s.match_ports & (1u << s.local_slot)))
        problem = fmt::format("no player on this player's P{}", s.local_slot + 1);
      for (int port = 0; port < MAX_LOBBY_PLAYERS && problem.empty(); ++port)
      {
        const bool in_match = s.match_ports & (1u << port);
        if (port == s.local_slot)
          continue;
        const PeerView& p = s.peers[port];
        if (in_match && !p.expected)
          problem = fmt::format("P{} plays but is not in the session", port + 1);
        else if (!in_match && p.expected && !p.left)
          problem = fmt::format("P{} is in the session but has no fighter", port + 1);
      }
      if (std::popcount(s.match_ports) < 2)
        problem = "fewer than two players";
      if (!problem.empty())
      {
        s.error = fmt::format("the match's players differ from the session's: {}", problem);
        ERROR_LOG_FMT(BRAWLBACK, "gprb: {}", s.error);
        EndRunning(system, s.error);
        s.phase = Phase::Error;
        return false;
      }
    }
    // 3-4 players: a player who leaves is gone from an agreed frame on (WriteGoneFlags), and the
    // game reads the gone flags in its PPOM SESSION block.
    s.gone_enabled = std::popcount(s.match_ports) >= 3;
    s.gone_addr = 0;
    s.quit_addr = 0;
    s.session_addr = Online::GameBridge::SessionAddress();
    s.quit_left = false;
    s.gone_written.fill(0);
    if (s.gone_enabled)
    {
      if (const u32 session = Online::GameBridge::SessionAddress())
      {
        s.gone_addr = session + GONE_FLAG_OFFSET;
        s.quit_addr = session + Online::GameBridge::SESSION_QUIT_PORTS;
      }
      else
        WARN_LOG_FMT(BRAWLBACK, "gprb: the game's PPOM block was not found: no gone flags");
    }
    if (IsHost())
      s.sync = ReadSyncBlock(system);
    s.hold = SampleHold();
    s.holds_valid = false;
    s.holds_until = 0;
    CountdownInputReset();
    s.at_s = true;
    s.applied = IsHost();
    s.barrier_host = HostSlot();
    s.barrier_since = Clock::now();
    s.wait_logs = 0;
    // A desynced game played again has started: its checksums are no longer needed.
    s.recovery.pending = false;
    ForEachPeer([](int, PeerView& p) { p.recovery.reset(); });
    s.phase = Phase::Barrier;
    SendState();
    INFO_LOG_FMT(BRAWLBACK,
                 "gprb: at the barrier (P{} of ports {:#x}, holding {:#06x}, setup {:016x}: {})",
                 s.local_slot + 1, s.match_ports, s.hold, s.setup_hash, Hex(SetupKey(g)));
  }

  if (s.phase != Phase::Barrier)
    return false;

  // Barrier: wait on the host for the peer, without running guest code.
  auto& ct = BrawlOnline::GetEngine();
  for (;;)
  {
    std::string differs;
    bool all_applied = true;
    ForEachPeer([&](int slot, const PeerView& p) {
      if (p.left)
        return;
      if (p.at_s && p.setup_hash != 0 && s.setup_hash != 0 && p.setup_hash != s.setup_hash &&
          differs.empty())
      {
        LogSetupDifference(slot, p);
        differs = s.ported ? fmt::format("match setup differs (local {:016x}, P{} {:016x})",
                                         s.setup_hash, slot + 1, p.setup_hash) :
                             fmt::format("match setup differs (local {:016x}, peer {:016x})",
                                         s.setup_hash, p.setup_hash);
      }
      all_applied = all_applied && p.at_s && p.applied;
    });
    PeerView* hp = HostPeer();
    if (differs.empty() && HostSlot() != s.barrier_host)
      differs = "the host left before the match started";
    // A player could not connect to another (OnPeerLeft): no one plays this match.
    if (differs.empty() && !s.start_abort.empty())
      differs = s.start_abort;
    // Tests (PPR_GPRB_TEST_GIVE_UP=<port 1-4>): that player's barrier gives up as a failed check
    // would, so the others' reaction can be seen: once every other player is at the barrier too,
    // as a setup check can only fail then (the others wait there when it does).
    bool all_at_s = true;
    ForEachPeer([&](int, const PeerView& p) { all_at_s = all_at_s && (p.left || p.at_s); });
    if (const char* give_up = std::getenv("PPR_GPRB_TEST_GIVE_UP");
        differs.empty() && give_up && std::atoi(give_up) == s.local_slot + 1 && all_at_s)
    {
      differs = "PPR_GPRB_TEST_GIVE_UP";
    }
    if (differs.empty() && hp && !s.applied && hp->at_s && hp->sync.valid &&
        hp->match_ports != s.match_ports)
    {
      differs = fmt::format("the match's ports differ (local {:#x}, host {:#x})", s.match_ports,
                            hp->match_ports);
    }
    if (!differs.empty())
    {
      s.error = differs;
      ERROR_LOG_FMT(BRAWLBACK, "gprb: {}", s.error);
      EndRunning(system, s.error);
      s.phase = Phase::Error;
      SetLoopDefault();
      return true;
    }
    // Host: every port's countdown buttons, fixed once every player still in the session has
    // sent its hold (a player who left before: neutral). The joiners take these with the sync
    // block, so every machine runs the countdown with the same ones whoever leaves meanwhile.
    if (IsHost() && !s.holds_valid)
    {
      bool all_holds = true;
      bool all_after = true;
      bool all_cd = true;
      double rtt = 0;
      std::array<u16, MAX_LOBBY_PLAYERS> holds{};
      holds[s.local_slot] = s.hold;
      ForEachPeer([&](int slot, const PeerView& p) {
        if (p.left)
          return;
        all_holds = all_holds && p.at_s && p.hold_valid;
        all_after = all_after && p.hold_after;
        all_cd = all_cd && p.cd_ok;
        rtt = std::max(rtt, p.rtt_ms > 0 ? std::min(p.rtt_ms, PeerData::MAX_RTT_MS) :
                                           CD_UNKNOWN_RTT_MS);
        holds[slot] = p.hold;
      });
      if (all_holds)
      {
        for (int port = 0; port < MAX_LOBBY_PLAYERS; ++port)
          s.holds[port] = (s.match_ports >> port) & 1 ? holds[port] & HOLD_MASK : 0;
        s.holds_valid = true;
        // Only if every player's build keeps them too (an older one would desync).
        s.holds_until = all_after ? HOLDS_AFTER_UNTIL : 0;
        // Live countdown buttons only if every player's build takes them (and keeps the holds).
        CountdownInputStart(all_cd && all_after ? CountdownAhead(rtt) : 0);
        INFO_LOG_FMT(BRAWLBACK, "gprb: countdown buttons {:#06x} {:#06x} {:#06x} {:#06x}{}{}",
                     s.holds[0], s.holds[1], s.holds[2], s.holds[3], HoldsUntilText(),
                     CountdownInputStartText());
        SendState();
      }
    }
    if (hp && !s.applied && hp->at_s && hp->sync.valid && hp->holds_valid &&
        (!s.net_opts.sync_task_order || hp->task_order_valid))
    {
      s.holds = hp->holds;
      for (u16& h : s.holds)
        h &= HOLD_MASK;
      s.holds_valid = true;
      s.holds_until = std::min(hp->holds_until, HOLDS_AFTER_MAX);
      CountdownInputStart(s.holds_until ? std::min(hp->cd_ahead, CD_AHEAD_MAX) : 0);
      INFO_LOG_FMT(BRAWLBACK,
                   "gprb: countdown buttons {:#06x} {:#06x} {:#06x} {:#06x}{}{} (the host's)",
                   s.holds[0], s.holds[1], s.holds[2], s.holds[3], HoldsUntilText(),
                   CountdownInputStartText());
      WriteSyncBlock(system, hp->sync);
      int relinked = 0;
      if (s.net_opts.sync_task_order)
        relinked = ApplyTaskOrder(system, hp->task_order);
      INFO_LOG_FMT(BRAWLBACK, "gprb: joiner applied the host's sync block (task lists relinked: {})",
                   relinked);
      s.applied = true;
      SendState();
      double rtt = 0;
      ForEachPeer([&](int, const PeerView& p) {
        if (!p.left)
          rtt = std::max(rtt, std::clamp(p.rtt_ms, 0.0, PeerData::MAX_RTT_MS));
      });
      s.countdown_at = Clock::now() + std::chrono::microseconds(static_cast<s64>(rtt * 500.0));
    }
    // Everyone proceeds into the countdown once every joiner has copied the host's values: the
    // host when it hears so from all; a joiner once it has heard so from every other joiner too
    // (state goes to every peer), and not before the slowest round trip's half after its own
    // apply (the last joiner to apply: the others hear of it about then). So the countdowns
    // (which run without rollback) start about together and the peers reach the start barrier
    // together. Before, a joiner went on RTT/2 after its own apply: with 3-4 players, one that
    // reached the match first ran its countdown ahead of the others and stood at the start
    // barrier for as long (1-2 s in the harness's 4-player sessions).
    if (s.peer_left)
      return OnLoopTop(guard);  // ends the session (everyone else left)
    const bool proceed =
        IsHost() ? all_applied :
                   (s.applied && all_applied && s.countdown_at && Clock::now() >= *s.countdown_at);
    if (proceed)
    {
      s.phase = Phase::Countdown;
      ct.ResetThrottleToNow();
      // GekkoNet's handshake runs during the countdown (PumpGekkoInCountdown).
      if (CreateGekko(false, std::popcount(s.match_ports)))
        s.defer_initial_save = true;
      else
        WARN_LOG_FMT(BRAWLBACK, "gprb: gekko_create failed; retried at the start barrier");
      PadsSetCurrent(0xF, CountdownSlots());
      PadsOnLoopTop(system);
      INFO_LOG_FMT(BRAWLBACK, "gprb: barrier passed, countdown until game frame {}", StartFrame());
      SetLoopDefault();
      return true;
    }
    if (Clock::now() - s.barrier_since > std::chrono::seconds(60))
    {
      s.error = "barrier timed out";
      EndRunning(system, s.error);
      s.phase = Phase::Error;
      SetLoopDefault();
      return true;
    }
    if (!CpuRunning(system))
    {
      Spin("the emulation is paused or stopping (at the barrier)");
      return true;
    }
    LogWait("at the barrier", s.barrier_since);
    ShowWait(system, WaitOn::Barrier, Clock::now() - s.barrier_since, std::chrono::seconds(60),
             true);
    // GekkoNet's handshake runs in its network poll above. Never call gekko_update_session here:
    // the update that first sees the peer synced returns frame 0's save and advance events.
    s.mutex.unlock();
    std::this_thread::sleep_for(std::chrono::microseconds(500));
    s.mutex.lock();
  }
}

bool OnFrameEnd(const Core::CPUThreadGuard& guard)
{
  if (s.phase != Phase::Running)
    return false;
  SetWhere("frameend");
  auto& system = guard.GetSystem();
  auto& engine = BrawlOnline::GetEngine();
  // The replaced instruction: stw r0,0x100(r23).
  engine.FinishFrameEnd();
  FrameTraceOnFrameEnd(system, engine.Gpr(24), s.resim_pass);
  CpuTraceOnFrameEnd(system);
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  // The input display (Online/InputView.h), at the frames that are shown: online this player's own
  // port; a replay or a spectated game every player's.
  if (!s.resim_pass)
    Online::InputView::SampleGuest(InputDisplayPorts());
  const int i = s.iteration;
  if (i >= 0 && i < s.ops.adv_count && s.ops.save_after[i])
  {
    s.queued_save.pending = true;
    s.queued_save.frame = s.ops.adv_frame[i];
    s.queued_save.checksum = s.ops.checksum_ptr[i];
  }
  CommitSoundPass();
  return true;
}

bool OnLoopEnd(const Core::CPUThreadGuard& guard)
{
  if (s.phase != Phase::Running)
    return false;
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  SetWhere(s.spinning ? "loopend skipped" : "loopend");
  if (s.spinning)
  {
    s.spinning = false;
  }
  else if (s.ops.adv_count > 0)
  {
    ++s.iteration;
    if (s.iteration >= s.ops.adv_count)
      s.iteration = 0;
  }
  BrawlOnline::GetEngine().BackToLoopTop();
  return true;
}

// The match's heaps are made by now and its objects are not: their free memory gets the same
// bytes on every machine, and in every playback (FillFreeMatchMemory).
void FillMatchMemory(Core::System& system, std::string_view who)
{
  const auto since = Clock::now();
  const FreeMemoryFill fill = FillFreeMatchMemory(system.GetMemory());
  INFO_LOG_FMT(BRAWLBACK, "{}: match memory cleared: {} heaps, {} KB free, {} KB of it left over "
                          "from before, {} bytes of fighter variables ({:.1f} ms)",
               who, fill.heaps, fill.bytes / 1024, fill.stale / 1024, fill.fighter_variables,
               std::chrono::duration<double, std::milli>(Clock::now() - since).count());
}

void OnStageCreate(const Core::CPUThreadGuard& guard)
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  if (s.mode == Mode::Playback)
  {
    // As below, with the recorded session's seeds.
    if (s.phase != Phase::Armed || s.await_scene_exit)
      return;
    auto& system = guard.GetSystem();
    FillMatchMemory(system, "replay");
    if (!s.did_frame0)
    {
      ApplyPlaybackStart(system, "at the stage's construction");
      return;
    }
    const auto seeds = MatchSeeds(s.pb.seed, s.pb.match_index);
    WriteU32(system, Addr::MTRAND_DEFAULT_SEED, seeds[0]);
    WriteU32(system, Addr::MTRAND_OTHER_SEED, seeds[1]);
    WriteU32(system, Addr::LIBC_RAND_NEXT, seeds[2]);
    INFO_LOG_FMT(BRAWLBACK, "replay: match RNG seeded again at the stage's construction");
    PinSubstage(system, false, "at the stage's construction");
    return;
  }
  if (s.mode == Mode::None)
    OfflineStageCreate(guard.GetSystem());
  if (s.mode != Mode::Network)
    return;
  auto& system = guard.GetSystem();
  // The online waiting room's stage (the player waits there while matchmaking connects): not
  // the match's. Its init block must not be taken as the match's, nor its RNG seeded.
  if (IsWaitingRoom(Guest(system.GetMemory())))
  {
    INFO_LOG_FMT(BRAWLBACK, "gprb: the waiting room's stage constructed (not a match)");
    return;
  }
  INFO_LOG_FMT(BRAWLBACK, "gprb: stage constructed (match {}, seeded {})", s.match_index, s.did_frame0);
  if (s.phase != Phase::Connected || s.await_scene_exit || !(IsHost() || s.have_seed))
    return;
  FillMatchMemory(system, "gprb");
  if (!s.did_frame0)
  {
    ApplyMatchStart(system, "at the stage's construction", false);
    return;
  }
  // Seeded at the loop top already: seed the RNGs again here, so that the stage and everything
  // built after it start from the same RNG state on both machines, whatever ran in between. The
  // stage music is picked when the match scene starts, and P+ picks it again (with g_mtRand) when
  // the first pick read a stale tracklist, which depends on what this machine played before: on
  // one peer only (open issue 7, docs/gameplay-rollback-status.md). The object serial counter is
  // left alone: objects made since the loop top keep their serials.
  const Guest g(system.GetMemory());
  const std::array<u32, 3> before = {g.U32(Addr::MTRAND_DEFAULT_SEED).value_or(0),
                                     g.U32(Addr::MTRAND_OTHER_SEED).value_or(0),
                                     g.U32(Addr::LIBC_RAND_NEXT).value_or(0)};
  const auto seeds = MatchSeeds(s.session_seed, s.match_index);
  WriteU32(system, Addr::MTRAND_DEFAULT_SEED, seeds[0]);
  WriteU32(system, Addr::MTRAND_OTHER_SEED, seeds[1]);
  WriteU32(system, Addr::LIBC_RAND_NEXT, seeds[2]);
  INFO_LOG_FMT(BRAWLBACK, "gprb: match {} RNG seeded again at the stage's construction (was {:08x} "
               "{:08x} {:08x})", s.match_index, before[0], before[1], before[2]);
  PinSubstage(system, false, "at the stage's construction");
}

void OnStageFileLoad(const Core::CPUThreadGuard& guard)
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  PinSubstage(guard.GetSystem(), true, "at the stage file's load");
}

bool IsResimulationPass()
{
  return s.phase == Phase::Running && s.resim_pass;
}

bool IsRunning()
{
  return s.phase == Phase::Running;
}

bool InMatchSimulation()
{
  return s.phase == Phase::Barrier || s.phase == Phase::Countdown ||
         s.phase == Phase::StartBarrier || s.phase == Phase::Running;
}

u32 InputDisplayPorts()
{
  if (s.phase != Phase::Countdown && s.phase != Phase::StartBarrier && s.phase != Phase::Running)
    return 0;
  if (s.mode == Mode::Network)
  {
    return Config::Get(Config::ONLINE_INPUT_DISPLAY_EVERYONE) && s.match_ports != 0 ? s.match_ports :
                                                                                      1u << s.local_slot;
  }
  if (s.mode == Mode::Playback)
    return s.match_ports != 0 ? s.match_ports : 0xFu;
  return 0;
}

bool IsPlayback()
{
  return s.mode == Mode::Playback;
}

bool RedrawUnshownFrameDue()
{
  if (!s_redraw_unshown.load(std::memory_order_relaxed))
    return false;
  const auto now = Clock::now();
  if (now - s_unshown_redrawn < std::chrono::milliseconds(33))
    return false;
  s_unshown_redrawn = now;
  s_unshown_redraws.fetch_add(1, std::memory_order_relaxed);
  return true;
}

LinkHealth GetLinkHealth()
{
  LinkHealth h;
  h.running = s_health_running.load(std::memory_order_relaxed);
  h.late_frames = s_health_late.load(std::memory_order_relaxed);
  h.rollback_avg = s_health_rollback.load(std::memory_order_relaxed);
  h.ping_ms = s_health_ping.load(std::memory_order_relaxed);
  return h;
}

namespace
{
// nw4r::snd::detail::BasicSound (Brawl's build): general handle +0x08, temporary general handle
// +0x0C, sound id +0x78, priority-list link +0xB8; vtable +0x18 Stop(int fade_frames).
// SoundArchivePlayer: its three SoundInstanceManagers (seq +0x38, strm +0x60, wave +0x88) keep the
// allocated sounds in a list {+0x4 count, +0x8 first node} (see detail_AllocWaveSound).
constexpr u32 SND_GENERAL_HANDLE = 0x08;
constexpr u32 SND_TEMP_HANDLE = 0x0C;
constexpr u32 SND_ID = 0x78;
constexpr u32 SND_PRIORITY_LINK = 0xB8;
constexpr u32 SND_VT_STOP = 0x18;
// A mispredicted run's sound fades out over this many sound frames (game frames) when it is
// stopped: Stop(0) cut it off mid-waveform, which clicks.
constexpr u32 SND_STOP_FADE_FRAMES = 3;
constexpr u32 SND_STRM_MANAGER = 0x60;  // SND_MANAGERS' stream instances
constexpr std::array<u32, 3> SND_MANAGERS{0x38, SND_STRM_MANAGER, 0x88};

u32 ReadGuest(const Core::CPUThreadGuard& guard, u32 addr)
{
  return PowerPC::MMU::HostIsRAMAddress(guard, addr) ? PowerPC::MMU::HostRead<u32>(guard, addr) : 0;
}

// The sound object is a stream: a song (Brawl streams only its music). The music is the sound
// system's, which no rollback or keyframe puts back: sndSystem's current song (+0x6E0/+0x6E4)
// and the stage song object that starts it (*0x805A01D8, in the Sound heap) run on through every
// pass. A song one run starts is therefore not started again by a re-run of its frame, and the
// bookkeeping never stops one as mispredicted (bug report #505: P+'s last-stock song,
// <song>_b.brstm, started in a frame's first run and was faded out when a rollback re-ran that
// frame, after P+ had stopped the stage's song for it: no music for the rest of the match).
// SoundInManager: the sound object is in that instance manager's list of allocated sounds.
bool SoundInManager(const Core::CPUThreadGuard& guard, u32 sound, u32 manager)
{
  if (!s.snd_player)
    return false;
  const u32 sentinel = s.snd_player + manager + 8;
  u32 node = ReadGuest(guard, sentinel);
  for (int n = 0; node && node != sentinel && n < 256; ++n)
  {
    if (node - SND_PRIORITY_LINK == sound)
      return true;
    node = ReadGuest(guard, node);
  }
  return false;
}

bool SoundIsStream(const Core::CPUThreadGuard& guard, u32 sound)
{
  return SoundInManager(guard, sound, SND_STRM_MANAGER);
}

// The sound object is allocated (in one of the player's instance lists).
bool SoundIsAllocated(const Core::CPUThreadGuard& guard, u32 sound)
{
  return std::any_of(SND_MANAGERS.begin(), SND_MANAGERS.end(),
                     [&](u32 manager) { return SoundInManager(guard, sound, manager); });
}

// The allocated sounds, {sound object, sound id} each, but the music (streams, SoundIsStream): what
// a replay seek may stop.
std::vector<std::pair<u32, u32>> AllocatedSounds(const Core::CPUThreadGuard& guard)
{
  std::vector<std::pair<u32, u32>> out;
  if (!s.snd_player)
    return out;
  for (u32 off : SND_MANAGERS)
  {
    if (off == SND_STRM_MANAGER)
      continue;
    const u32 sentinel = s.snd_player + off + 8;
    u32 node = ReadGuest(guard, sentinel);
    for (int n = 0; node && node != sentinel && n < 256; ++n)
    {
      const u32 sound = node - SND_PRIORITY_LINK;
      out.emplace_back(sound, ReadGuest(guard, sound + SND_ID));
      node = ReadGuest(guard, node);
    }
  }
  return out;
}

// `e` still describes a live sound: the same allocation of that pool object, still allocated, the
// same sound id.
bool SoundEntryAlive(const Core::CPUThreadGuard& guard, const State::SndEntry& e)
{
  const auto it = s.snd_gen.find(e.sound);
  if (it == s.snd_gen.end() || it->second != e.gen)
  {
    ++s.snd_gone_why[0];  // the pool object was allocated again since
    return false;
  }
  if (ReadGuest(guard, e.sound + SND_ID) != e.id)
  {
    ++s.snd_gone_why[1];
    return false;
  }
  if (!SoundIsAllocated(guard, e.sound))
  {
    ++s.snd_gone_why[2];  // freed (finished or stopped)
    return false;
  }
  return true;
}

// The sound system is outside the set, so it is not rolled back: a resimulated pass pauses it
// (CoreTimingManager::SetRollbackAudioWaits). PPR_GPRB_RESIM_AUDIO=advance lets it run through the
// pass as before (its samples are dropped, so every rollback cut the re-run's span out of every
// playing sound and the music).
bool PauseResimAudio()
{
  static const bool advance = [] {
    const char* env = std::getenv("PPR_GPRB_RESIM_AUDIO");
    return env && std::strcmp(env, "advance") == 0;
  }();
  return !advance;
}

bool DedupeSounds()
{
  return s.mode == Mode::SyncTest ? s.st_opts.dedupe_resim_sounds : s.net_opts.dedupe_resim_sounds;
}

// End of a pass (frame end): the frame's sound list becomes this run's; with dedupe, sounds the
// earlier run started and this one did not are queued to stop.
void CommitSoundPass()
{
  if (!s.snd_pass_open)
    return;
  s.snd_pass_open = false;
  const size_t slot = static_cast<size_t>(std::max<s64>(s.snd_frame, 0)) % s.snd_played.size();
  if (!s.snd_first_run && DedupeSounds())
  {
    for (const auto& e : s.snd_remaining)
    {
      if (!e.stream)  // the music plays on (SoundIsStream)
        s.snd_to_stop.push_back(e);
    }
  }
  s.snd_remaining.clear();
  s.snd_played[slot] = s.snd_new;
  s.snd_tag[slot] = s.snd_frame;
}

void SaveGuestRegs(State::GuestRegs* out)
{
  BrawlOnline::GetEngine().SaveGuestRegs(out);
}

void RestoreGuestRegs(const State::GuestRegs& in)
{
  BrawlOnline::GetEngine().RestoreGuestRegs(in);
}

// Mid-match file loads (gfFileIOManager): a Zelda/Sheik transformation reads the other form's
// motion and model files into the fighter's resource heap, items preload Pokemon and Assist Trophy
// resources. The IO thread reads while the main thread waits for the retrace, so the number of
// game frames a load takes depended on emulated time, which region mode does not rewind (every
// resimulated pass spends some): peers (and the passes of one instance) saw a load complete on
// different frames, and a rollback restored the destination buffer under a read that was still
// in flight or already reported done. Now, at every loop top of the match, while a request is
// queued or being read, the main thread runs the manager's update (which the game loop calls once
// per pass; it hands queued requests to the IO thread and retires finished ones) and waits one
// more retrace, both as guest calls that return to the loop top, before the frame runs. A load requested in a frame is complete
// before the next frame, on every peer and in every pass, and no read is in flight at a save or
// a load; the IO manager's queues and requests are in the region set (gp-v15), so a rollback also
// rolls back which requests the game holds. Returns true while waiting (the hook must not do
// anything else).
constexpr u32 FILE_IO_MANAGER_PTR = 0x8059FFF4;  // g_gfFileIOManager (.sbss)
constexpr u32 FILE_IO_UPDATE = 0x80022F84;  // gfFileIOManager::update (mainLoop 0x8001725C, fn_80017618)
constexpr u32 VI_WAIT_FOR_RETRACE = 0x801E892C;
constexpr int IO_WAIT_MAX = 600;  // retraces (10 s of emulated time)

u32 FileIoPending(const Core::CPUThreadGuard& guard)
{
  // gfFileIOManager: +0x8 / +0xC the two request queues; a queue holds its utQueue at +0x18,
  // whose count is the low half of the first word.
  const u32 mgr = ReadGuest(guard, FILE_IO_MANAGER_PTR);
  if (!mgr)
    return 0;
  u32 n = 0;
  for (const u32 off : {0x8u, 0xCu})
  {
    const u32 q = ReadGuest(guard, mgr + off);
    const u32 uq = q ? ReadGuest(guard, q + 0x18) : 0;
    if (uq)
      n += ReadGuest(guard, uq) & 0xFFFF;
  }
  return n;
}

// Sound groups load the same way, on the sound loader's own thread: a fighter's sounds when
// All-Star brings the next fighter in (P+), and the match waits for them before the fighter
// enters (sora_melee 0x8084E728). The loader (sndSystem +0xB98) queues requests at +0x368, 0x10
// bytes each; +0xCC8 counts the queued ones, +0xCCC the one being loaded (fn_80079CD4: none of
// either = idle). As for the file IO, the main thread waits at the loop top until it is idle, so
// a fighter comes in on the same frame in every pass and on every peer, and no load writes the
// sound heaps (in the region set, gp-v25) under a save or a load.
u32 SoundLoadPending(const Core::CPUThreadGuard& guard)
{
  const u32 snd = ReadGuest(guard, Addr::SND_SYSTEM_PTR);
  const u32 loader = snd ? ReadGuest(guard, snd + Addr::SND_LOADER) : 0;
  if (!loader)
    return 0;
  const u32 queued = ReadGuest(guard, loader + 0xCC8);
  const u32 loading = ReadGuest(guard, loader + 0xCCC);
  // (At most 0x95 queue entries: anything else is not the loader.)
  return queued <= 0x95 && loading <= 0x95 ? queued + loading : 0;
}

// The match's music is a stream (StrmSound, in the sound archive player's stream instances, not
// in the region set), prepared on nw4r's task thread from the file P+ or the disc gives it: its
// header and first blocks. A sudden death starts the music again, and Brawl rebuilds the stage
// once it is prepared, which took one frame more on one machine than on the other (with the same
// song too: the reads end when the host's do), so the two games came apart there (bug report
// #215). As for the file IO, the main thread waits at the loop top while a stream is set up and
// active but not prepared (nor failed). StrmPlayer's flags at StrmSound +0x190: setup, active,
// started, prepared; +0x194 the task error flag.
constexpr u32 STRM_PLAYER_FLAGS = 0x190;
constexpr u32 STRM_PLAYER_TASK_ERROR = 0x194;

u32 StreamPreparePending(const Core::CPUThreadGuard& guard)
{
  if (!s.snd_player)
    return 0;
  const u32 sentinel = s.snd_player + SND_STRM_MANAGER + 8;
  u32 node = ReadGuest(guard, sentinel);
  u32 n = 0;
  for (int k = 0; node && node != sentinel && k < 16; ++k)
  {
    const u32 sound = node - SND_PRIORITY_LINK;
    const u32 flags = ReadGuest(guard, sound + STRM_PLAYER_FLAGS);
    const bool setup = (flags >> 24) != 0, active = ((flags >> 16) & 0xFF) != 0;
    const bool prepared = (flags & 0xFF) != 0;
    const bool failed = (ReadGuest(guard, sound + STRM_PLAYER_TASK_ERROR) >> 24) != 0;
    if (setup && active && !prepared && !failed)
      ++n;
    node = ReadGuest(guard, node);
  }
  return n;
}

// The wait runs unthrottled (CoreTimingManager::SetRollbackLoadWait): no game frame runs during
// it and the loads finish between the same two frames whatever the host's speed, so only its
// wall-clock length changes (2026-10-29, All-Star: a long stall between stocks at each change of
// character, 0.3-0.7 s a change at the console's speed). The audio holds
// during it (SystemTimers' AudioDMACallback). A file the host reads slowly (the SD image, a cold
// disk cache) still takes its time. PPR_GPRB_LOAD_WAIT=throttled keeps the console's speed
// (comparisons).
bool LoadWaitUnthrottled()
{
  static const bool throttled = [] {
    const char* env = std::getenv("PPR_GPRB_LOAD_WAIT");
    return env && std::strcmp(env, "throttled") == 0;
  }();
  return !throttled;
}

bool RunIoWait(const Core::CPUThreadGuard& guard)
{
  const u32 file_io = FileIoPending(guard);
  const u32 strm = s.strm_wait_off ? 0 : StreamPreparePending(guard);
  const u32 sound = SoundLoadPending(guard) + strm;
  if ((file_io != 0 || sound != 0) && s.io_wait_n < IO_WAIT_MAX)
  {
    s.io_wait_sound |= sound != 0;
    s.io_wait_strm = strm != 0;
    if (!s.io_wait_active)
    {
      SaveGuestRegs(&s.io_saved);
      s.io_wait_active = true;
      s.io_wait_update = true;
      s.io_wait_n = 0;
      ++s.io_waits;
      s.io_wait_t0 = Clock::now();
      if (LoadWaitUnthrottled())
        BrawlOnline::GetEngine().SetRollbackLoadWait(true);
    }
    if (s.io_wait_update)
    {
      BrawlOnline::GetEngine().CallFromLoopTop(FILE_IO_UPDATE,
                                               {ReadGuest(guard, FILE_IO_MANAGER_PTR)});
    }
    else
    {
      BrawlOnline::GetEngine().CallFromLoopTop(VI_WAIT_FOR_RETRACE, {});
      ++s.io_wait_n;
      ++s.io_wait_retraces;
    }
    s.io_wait_update = !s.io_wait_update;
    SetWhere("iowait");
    return true;
  }
  if (s.io_wait_active)
  {
    if (s.io_wait_n >= IO_WAIT_MAX)
    {
      ++s.io_wait_timeouts;
      WARN_LOG_FMT(BRAWLBACK,
                   "gprb: file IO or sound loader still busy after {} retraces, going on{}",
                   s.io_wait_n, s.io_wait_strm ? " (a music stream: no more waits for it)" : "");
      s.strm_wait_off = s.strm_wait_off || s.io_wait_strm;
    }
    RestoreGuestRegs(s.io_saved);
    BrawlOnline::GetEngine().SetRollbackLoadWait(false);
    const double ms =
        std::chrono::duration<double, std::milli>(Clock::now() - s.io_wait_t0).count();
    s.io_wait_ms += ms;
    s.io_wait_ms_max = std::max(s.io_wait_ms_max, ms);
    if (s.io_wait_n >= 10 || ms >= 50)
    {
      INFO_LOG_FMT(BRAWLBACK, "gprb: waited {} retraces ({:.0f} ms) at frame {}{} for {}", s.io_wait_n,
                   ms, s.current_frame, s.phase == Phase::Running ? "" : " (countdown)",
                   s.io_wait_sound ? "file IO and sounds" : "file IO");
    }
    s.io_wait_active = false;
    s.io_wait_n = 0;
    if (s.io_wait_sound)
      ++s.sound_waits;
    s.io_wait_sound = false;
  }
  return false;
}

// Diagnostics (PPR_GPRB_FORCE_FINAL=<port mask>): at the last countdown frame, before the base
// snapshot, give those ports their Final Smash as breaking a Smash Ball does: a guest call of
// ftManager::setFinal(entry id, false) per port, returning to the loop top. Both a rolled-back run
// and its ground truth (the same session machinery without rollback) do it at the same point, so a
// sync test can check that a Final Smash executes under rollback. Returns true while calling.
constexpr u32 FT_MANAGER = 0x80629A00;          // g_ftManager (System heap, every boot)
constexpr u32 FT_ENTRY_MANAGER = 0x80624780;    // {ftEntry* entries, count}
constexpr u32 FT_MANAGER_SET_FINAL = 0x8081828C;  // ftManager::setFinal(int, bool), sora_melee .text+0x10D878
constexpr u32 FT_ENTRY_SIZE = 0x244;

bool RunForceFinal(const Core::CPUThreadGuard& guard)
{
  if (!s.force_final_inited)
  {
    const char* ff = std::getenv("PPR_GPRB_FORCE_FINAL");
    s.force_final_todo = ff ? static_cast<u32>(std::strtoul(ff, nullptr, 0)) & 0xF : 0;
    s.force_final_inited = true;
  }
  if (s.force_final_active && s.force_final_todo == 0)
  {
    RestoreGuestRegs(s.force_final_saved);
    s.force_final_active = false;
    return false;
  }
  while (s.force_final_todo)
  {
    const u32 port = static_cast<u32>(std::countr_zero(s.force_final_todo));
    s.force_final_todo &= s.force_final_todo - 1;
    // The REL must be where P+ loads it (stwu r1,-0x20(r1) at the function's entry).
    if (ReadGuest(guard, FT_MANAGER_SET_FINAL) != 0x9421FFE0)
    {
      WARN_LOG_FMT(BRAWLBACK, "gprb: force final: ftManager::setFinal not found");
      s.force_final_todo = 0;
      break;
    }
    const u32 entries = ReadGuest(guard, FT_ENTRY_MANAGER);
    const u32 count = std::min<u32>(ReadGuest(guard, FT_ENTRY_MANAGER + 4), 16);
    u32 entry_id = 0xFFFFFFFF;
    for (u32 i = 0; i < count; ++i)
    {
      const u32 e = entries + i * FT_ENTRY_SIZE;
      if (ReadGuest(guard, e + 0x28) != 0 && ReadGuest(guard, e + 0x58) == port)
        entry_id = ReadGuest(guard, e + 4);
    }
    if (entry_id == 0xFFFFFFFF)
      continue;
    if (!s.force_final_active)
    {
      SaveGuestRegs(&s.force_final_saved);
      s.force_final_active = true;
    }
    INFO_LOG_FMT(BRAWLBACK, "gprb: force final: port {} entry {:#x}", port, entry_id);
    BrawlOnline::GetEngine().CallFromLoopTop(FT_MANAGER_SET_FINAL, {FT_MANAGER, entry_id, 0});
    return true;
  }
  if (s.force_final_active)
  {
    RestoreGuestRegs(s.force_final_saved);
    s.force_final_active = false;
  }
  return false;
}

// Diagnostics (PPR_GPRB_FORCE_FINAL_AT=<session frame>:<port>[:first],...): before a pass of that
// session frame (after its load, with the previous frame saved), give the port its Final Smash as
// breaking a Smash Ball does (ftManager::setFinal, as RunForceFinal). With "first", only in the
// frame's first run: a rollback then discards it, as a Smash Ball broken by a mispredicted run.
// The call returns to the loop top, and RunFrame comes back for the same pass. Returns true while
// calling.
bool RunForceFinalAt(const Core::CPUThreadGuard& guard, s64 frame, bool first_run)
{
  for (const auto& e : s.force_final_at)
  {
    if (e.frame != frame || (e.first_only && !first_run))
      continue;
    if (ReadGuest(guard, FT_MANAGER_SET_FINAL) != 0x9421FFE0)
    {
      WARN_LOG_FMT(BRAWLBACK, "gprb: force final at: ftManager::setFinal not found");
      return false;
    }
    const u32 entries = ReadGuest(guard, FT_ENTRY_MANAGER);
    const u32 count = std::min<u32>(ReadGuest(guard, FT_ENTRY_MANAGER + 4), 16);
    u32 entry_id = 0xFFFFFFFF;
    for (u32 i = 0; i < count; ++i)
    {
      const u32 en = entries + i * FT_ENTRY_SIZE;
      if (ReadGuest(guard, en + 0x28) != 0 && ReadGuest(guard, en + 0x58) == e.port)
        entry_id = ReadGuest(guard, en + 4);
    }
    if (entry_id == 0xFFFFFFFF)
      return false;
    INFO_LOG_FMT(BRAWLBACK, "gprb: force final at session frame {} ({} run): port {} entry {:#x}",
                 frame, first_run ? "first" : "a later", e.port, entry_id);
    SaveGuestRegs(&s.force_final_at_saved);
    s.force_final_at_active = true;
    BrawlOnline::GetEngine().CallFromLoopTop(FT_MANAGER_SET_FINAL, {FT_MANAGER, entry_id, 0});
    return true;
  }
  return false;
}

// The handles `sound` still points to may have been rolled back and refer to something else now:
// cut those links, so that Stop does not detach the game's handles from their sounds.
void CutStaleHandles(const Core::CPUThreadGuard& guard, u32 sound)
{
  for (const u32 off : {SND_GENERAL_HANDLE, SND_TEMP_HANDLE})
  {
    const u32 h = ReadGuest(guard, sound + off);
    if (h && ReadGuest(guard, h) != sound)
      PowerPC::MMU::HostWrite<u32>(guard, 0, sound + off);
  }
}

// The item tunes (Hammer, Golden Hammer, Super Star: snd_seq_item_*) and the Final Smash songs
// (snd_bgm_seq_*). sndSystem::playSE starts them as sequence sounds with a kind (2 and 1) and
// keeps count of who plays each: a tune that plays already is not started again, its table entry
// only counts one user more, and stopping it takes one off; the last one stops the sound. While
// one plays, the stage song is down to a share of its volume (20 %, or silent for kind 1).
//
// All of that is the sound system's, outside the set, while the fighter's work variable that says
// it started a tune is in it. So a re-run of the frame where a hammer was picked up found the tune
// playing and only counted one user more: the bookkeeping saw a sound the re-run did not start and
// faded it out, and the one stop at the hammer's end left the count above 0. No tune, and the
// stage song at 20 % for the rest of the match (bug report #967).
//
// Now what sndSystem knows about the tunes goes back with the frame: read before each frame runs,
// put back before a re-run's first frame. The re-run then starts and stops them as the first run
// did, and the bookkeeping matches their sounds like any other's. The handles are not put back
// (they follow the live sounds), and what the restore cannot undo, a tune faded out and the song's
// volume, is set right once the re-runs are through (SettleTunes).
constexpr u32 SND_TABLE = 0x2D4;  // sndSystem: 32 entries: the SoundHandle, then the 7 words below
constexpr u32 SND_TABLE_ENTRY = 0x20;
constexpr size_t TUNE_SERIAL = 0, TUNE_ID = 2, TUNE_KIND = 3, TUNE_USERS = 6;  // users: high half
// The song's share, the current tune's kind and serial, the serials of the tunes under it.
constexpr std::array<u32, 9> TUNE_GLOBALS{0x704, 0xBAC, 0xBB0, 0xBB4, 0xBB8,
                                            0xBBC, 0xBC0, 0xBC4, 0xBC8};
constexpr size_t TUNE_CURRENT = 2;  // of TUNE_GLOBALS
constexpr u32 SND_SONG_HANDLE = 0x6E0;
constexpr u32 SND_SONG_ID = 0x6E4;        // -1: none (stopBGM sets it as the song's fade starts)
constexpr u32 SND_PLAY_BGM = 0x80073DB0;  // sndSystem::playBGM(id, fade in, stop the one before)
constexpr std::array<u32, 4> SND_SONG_VOLUMES{0x700, 0x704, 0x708, 0x714};
constexpr std::array<u32, 2> SND_SE_VOLUMES{0x70C, 0x718};
constexpr u32 SND_MUSIC_ON = 0x6EF;       // u8; 0: sndSystem leaves the song's volume alone
constexpr u32 SND_STARTABLE = 0x198;      // sndSystem: nw4r::snd::SoundStartable
constexpr u32 SND_START_SOUND = 0x801CBFB0;  // (startable, handle, id, 0, 0, 0): 0 started
constexpr u32 SND_FADING_OUT = 0x69;      // BasicSound, u8: Stop with a fade was called
constexpr u32 SND_VOLUME = 0x7C;          // BasicSound: from, to (f32), frames, frames done (s32)
constexpr u32 SONG_FADE_FRAMES = 45;      // sndSystem's own when a tune ends
constexpr u32 NO_TUNE = 0xFFFFFFFF;

// The id of the song sndSystem plays, NO_TUNE for none.
u32 CurrentSong(const Core::CPUThreadGuard& guard)
{
  const u32 snd = ReadGuest(guard, Addr::SND_SYSTEM_PTR);
  return snd ? ReadGuest(guard, snd + SND_SONG_ID) : NO_TUNE;
}

bool IsTune(const std::array<u32, 7>& e)
{
  return e[TUNE_ID] != NO_TUNE && (e[TUNE_KIND] == 1 || e[TUNE_KIND] == 2) &&
         (e[TUNE_USERS] >> 16) != 0;
}

std::optional<State::TuneState> ReadTunes(Core::System& system, s64 frame)
{
  const Guest g = GuestOf(system);
  const auto snd = g.Ptr32(Addr::SND_SYSTEM_PTR);
  const u8* p = snd ? g.Ptr(*snd, TUNE_GLOBALS.back() + 4) : nullptr;
  if (!p)
    return std::nullopt;
  State::TuneState out;
  out.frame = frame;
  for (size_t i = 0; i < TUNE_GLOBALS.size(); ++i)
    out.globals[i] = Common::swap32(p + TUNE_GLOBALS[i]);
  for (size_t i = 0; i < out.entries.size(); ++i)
  {
    for (size_t w = 0; w < out.entries[i].size(); ++w)
      out.entries[i][w] = Common::swap32(p + SND_TABLE + i * SND_TABLE_ENTRY + 4 + w * 4);
  }
  return out;
}

// Unlinks a table handle and its sound from each other; the sound plays on.
void DetachTableHandle(Core::System& system, u32 handle)
{
  const Guest g = GuestOf(system);
  const auto sound = g.Ptr32(handle);
  if (sound && g.U32(*sound + SND_GENERAL_HANDLE) == handle)
    WriteU32(system, *sound + SND_GENERAL_HANDLE, 0);
  WriteU32(system, handle, 0);
}

void RestoreTunes(Core::System& system, const State::TuneState& then)
{
  const auto now = ReadTunes(system, then.frame);
  if (!now)
    return;
  const u32 snd = *GuestOf(system).Ptr32(Addr::SND_SYSTEM_PTR);
  bool changed = false;
  for (size_t i = 0; i < then.entries.size(); ++i)
  {
    auto e = then.entries[i];
    const auto& live = now->entries[i];
    if (e == live || (!IsTune(e) && !IsTune(live)))
      continue;
    const u32 entry = snd + SND_TABLE + static_cast<u32>(i) * SND_TABLE_ENTRY;
    if (!IsTune(e))
    {
      // The tune took a free slot since: free again. (Not what a sound before it left there.)
      e = {NO_TUNE, NO_TUNE, NO_TUNE, 0, 0x40, 0, live[TUNE_USERS] & 0xFFFF};
    }
    // Another sound than the entry's: the re-run links it to a handle of its own when it starts
    // it (OnSoundAlloc), or it is stopped as mispredicted.
    if (!IsTune(e) || !IsTune(live) || e[TUNE_SERIAL] != live[TUNE_SERIAL])
      DetachTableHandle(system, entry);
    for (size_t w = 0; w < e.size(); ++w)
      WriteU32(system, entry + 4 + static_cast<u32>(w) * 4, e[w]);
    changed = true;
  }
  for (size_t i = 0; i < TUNE_GLOBALS.size(); ++i)
  {
    if (then.globals[i] == now->globals[i])
      continue;
    WriteU32(system, snd + TUNE_GLOBALS[i], then.globals[i]);
    changed = true;
  }
  if (!changed)
    return;
  if (then.globals[TUNE_CURRENT] != now->globals[TUNE_CURRENT])
    s.tune_undone = then.globals[TUNE_CURRENT];
  s.tune_restored = true;
  ++s.tune_restores;
}

// A replay seek: the tunes playing now that are not the ones of `then` are stopped at the next loop
// top. (In a rollback their start is in a re-run frame, and the bookkeeping sees to them.)
void StopOtherTunes(Core::System& system, const State::TuneState& then)
{
  const auto now = ReadTunes(system, then.frame);
  if (!now)
    return;
  const Guest g = GuestOf(system);
  const u32 snd = *g.Ptr32(Addr::SND_SYSTEM_PTR);
  for (size_t i = 0; i < now->entries.size(); ++i)
  {
    const auto& live = now->entries[i];
    if (!IsTune(live) || (IsTune(then.entries[i]) &&
                          then.entries[i][TUNE_SERIAL] == live[TUNE_SERIAL]))
    {
      continue;
    }
    const auto sound = g.Ptr32(snd + SND_TABLE + static_cast<u32>(i) * SND_TABLE_ENTRY);
    if (const auto gen = sound ? s.snd_gen.find(*sound) : s.snd_gen.end(); gen != s.snd_gen.end())
      s.snd_to_stop.push_back({live[TUNE_ID], *sound, 0, gen->second});
  }
}

// Sets a sound's volume as BasicSound::SetVolume(volume, frames) does.
void SetSoundVolume(Core::System& system, u32 sound, float volume, u32 frames)
{
  const Guest g = GuestOf(system);
  std::array<u32, 4> v{};
  for (u32 i = 0; i < v.size(); ++i)
    v[i] = g.U32(sound + SND_VOLUME + i * 4).value_or(0);
  float from = std::bit_cast<float>(v[1]);
  if (const s32 length = static_cast<s32>(v[2]), done = static_cast<s32>(v[3]); done < length)
  {
    const float start = std::bit_cast<float>(v[0]);
    from = start + (from - start) * static_cast<float>(done) / static_cast<float>(length);
  }
  WriteU32(system, sound + SND_VOLUME, std::bit_cast<u32>(from));
  WriteU32(system, sound + SND_VOLUME + 4, std::bit_cast<u32>(std::clamp(volume, 0.0f, 1.0f)));
  WriteU32(system, sound + SND_VOLUME + 8, frames);
  WriteU32(system, sound + SND_VOLUME + 12, 0);
}

float SoundVolumeProduct(const Guest& g, u32 snd, std::span<const u32> factors)
{
  float v = 1.0f;
  for (const u32 off : factors)
    v *= std::bit_cast<float>(g.U32(snd + off).value_or(0));
  return v;
}

// Loop top, once the newest frame has run again after a restore: the song's volume is the one the
// tunes' state asks for, and the current tune sounds: started again if a run that was undone had
// stopped it. Returns true while the guest call that starts it is made (as RunSoundStops).
bool SettleTunes(const Core::CPUThreadGuard& guard)
{
  auto& system = guard.GetSystem();
  s.tune_restored = false;
  const u32 undone = std::exchange(s.tune_undone, NO_TUNE);
  const auto now = ReadTunes(system, s.snd_frame);
  if (!now)
    return false;
  const Guest g = GuestOf(system);
  const u32 snd = *g.Ptr32(Addr::SND_SYSTEM_PTR);
  const u8* music = g.Ptr(snd + SND_MUSIC_ON, 1);
  if (const auto song = g.Ptr32(snd + SND_SONG_HANDLE); song && music && *music)
  {
    const float want = SoundVolumeProduct(g, snd, SND_SONG_VOLUMES);
    const float target = std::bit_cast<float>(g.U32(*song + SND_VOLUME + 4).value_or(0));
    if (std::isfinite(want) && std::abs(std::clamp(want, 0.0f, 1.0f) - target) > 0.001f)
      SetSoundVolume(system, *song, want, SONG_FADE_FRAMES);
  }
  const u32 current = now->globals[TUNE_CURRENT];
  const u32 slot = current & 0xFF;
  if (current == NO_TUNE || slot >= now->entries.size() || !IsTune(now->entries[slot]) ||
      now->entries[slot][TUNE_SERIAL] != current)
  {
    return false;
  }
  const u32 handle = snd + SND_TABLE + slot * SND_TABLE_ENTRY;
  const auto sound = g.Ptr32(handle);
  const u8* fading = sound ? g.Ptr(*sound + SND_FADING_OUT, 1) : nullptr;
  if (sound ? !fading || !*fading : current != undone)
    return false;
  DetachTableHandle(system, handle);
  SaveGuestRegs(&s.gcall_saved);
  BrawlOnline::GetEngine().CallFromLoopTop(
      SND_START_SOUND, {snd + SND_STARTABLE, handle, now->entries[slot][TUNE_ID], 0, 0, 0});
  s.gcall_active = true;
  s.tune_restarting = handle;
  ++s.tune_restarts;
  return true;
}

// The guest call returned: the tune's volume, and its new sound in place of the old one in the
// recent frames' lists, so that a re-run of the frame that started it finds the one that plays.
void TuneRestarted(Core::System& system, u32 handle)
{
  const Guest g = GuestOf(system);
  const auto snd = g.Ptr32(Addr::SND_SYSTEM_PTR);
  const auto sound = g.Ptr32(handle);
  if (!snd || !sound)
    return;
  SetSoundVolume(system, *sound, SoundVolumeProduct(g, *snd, SND_SE_VOLUMES), 0);
  const u64 gen = ++s.snd_gen[*sound];
  const u32 id = g.U32(*sound + SND_ID).value_or(0);
  for (auto& played : s.snd_played)
  {
    for (auto& e : played)
    {
      if (e.id == id)
        e = {id, *sound, handle, gen};
    }
  }
}

// Loop top: stop the queued sounds of mispredicted runs, one guest call of
// BasicSound::Stop(SND_STOP_FADE_FRAMES) each. The call returns to the loop top, where this runs
// again, restores the registers and goes on. Returns true while a call is being made (the hook
// must not do anything else).
bool RunSoundStops(const Core::CPUThreadGuard& guard)
{
  if (s.gcall_active)
  {
    RestoreGuestRegs(s.gcall_saved);
    s.gcall_active = false;
    if (const u32 handle = std::exchange(s.tune_restarting, 0))
      TuneRestarted(guard.GetSystem(), handle);
  }
  while (!s.snd_to_stop.empty())
  {
    const State::SndEntry e = s.snd_to_stop.front();
    s.snd_to_stop.pop_front();
    if (!SoundEntryAlive(guard, e))
    {
      ++s.sound_stop_gone;
      continue;
    }
    CutStaleHandles(guard, e.sound);
    const u32 stop = ReadGuest(guard, ReadGuest(guard, e.sound) + SND_VT_STOP);
    if (!PowerPC::MMU::HostIsRAMAddress(guard, stop))
      continue;
    SaveGuestRegs(&s.gcall_saved);
    BrawlOnline::GetEngine().CallFromLoopTop(stop, {e.sound, SND_STOP_FADE_FRAMES});
    s.gcall_active = true;
    ++s.sound_stopped;
    return true;
  }
  // A replay seek back from after the match's end: its song again. (One that still plays is left
  // alone, also another than then: the stage or P+'s last-stock switch started it.)
  if (const u32 song = std::exchange(s.song_to_start, NO_TUNE);
      song != NO_TUNE && CurrentSong(guard) == NO_TUNE)
  {
    INFO_LOG_FMT(BRAWLBACK, "replay: the song {:#x} starts again after a seek", song);
    SaveGuestRegs(&s.gcall_saved);
    BrawlOnline::GetEngine().CallFromLoopTop(
        SND_PLAY_BGM, {ReadGuest(guard, Addr::SND_SYSTEM_PTR), song, 0, 1});
    s.gcall_active = true;
    return true;
  }
  // The newest frame has run (again): no re-run is left that starts or stops a tune.
  if (s.tune_restored && s.snd_frame == s.snd_max_frame)
    return SettleTunes(guard);
  return false;
}
}  // namespace

picojson::value SoundState(const Core::CPUThreadGuard& guard)
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  picojson::object o;
  picojson::array sounds;
  u32 active = 0, orphans = 0;
  std::map<u32, u32> per_id;
  if (s.snd_player)
  {
    for (u32 off : SND_MANAGERS)
    {
      const u32 sentinel = s.snd_player + off + 8;
      u32 node = ReadGuest(guard, sentinel);
      for (int n = 0; node && node != sentinel && n < 256; ++n)
      {
        const u32 sound = node - SND_PRIORITY_LINK;
        const u32 id = ReadGuest(guard, sound + SND_ID);
        const u32 handle = ReadGuest(guard, sound + SND_GENERAL_HANDLE);
        const u32 temp = ReadGuest(guard, sound + SND_TEMP_HANDLE);
        // Owned: a handle that points back at it. An orphan plays on with nobody able to stop it.
        const bool owned = (handle && ReadGuest(guard, handle) == sound) ||
                           (temp && ReadGuest(guard, temp) == sound);
        ++active;
        ++per_id[id];
        if (!owned)
          ++orphans;
        picojson::object e;
        e["sound"] = picojson::value(static_cast<double>(sound));
        e["id"] = picojson::value(static_cast<double>(id));
        e["handle"] = picojson::value(static_cast<double>(handle));
        e["owned"] = picojson::value(owned);
        sounds.emplace_back(e);
        node = ReadGuest(guard, node);
      }
    }
  }
  u32 duplicates = 0;
  for (const auto& [id, n] : per_id)
    duplicates += n > 1 ? n - 1 : 0;
  o["player"] = picojson::value(static_cast<double>(s.snd_player));
  o["active"] = picojson::value(static_cast<double>(active));
  o["orphans"] = picojson::value(static_cast<double>(orphans));
  o["duplicate_ids"] = picojson::value(static_cast<double>(duplicates));
  o["sounds"] = picojson::value(sounds);
  return picojson::value(o);
}

SoundAllocDecision OnSoundAlloc(const Core::CPUThreadGuard& guard, u32 sound_id, u32 handle)
{
  if (s.phase != Phase::Running)
    return {};
  s.snd_player = BrawlOnline::GetEngine().Gpr(27);  // detail_SetupSound's this
  ++s.sound_allocs;
  if (s.snd_first_run)
    return {};
  ++s.resim_sound_allocs;
  const bool suppress_all =
      s.mode == Mode::SyncTest ? s.st_opts.suppress_resim_sounds : s.net_opts.suppress_resim_sounds;
  if (suppress_all)
  {
    ++s.suppressed_sound_allocs;
    return {SoundAllocAction::NoChannel};
  }
  if (!DedupeSounds())
    return {};
  const auto it = std::find_if(s.snd_remaining.begin(), s.snd_remaining.end(),
                               [&](const State::SndEntry& e) { return e.id == sound_id; });
  if (it == s.snd_remaining.end())
    return {};  // new in this run (the corrected input changed what happens): play it
  const State::SndEntry e = *it;
  s.snd_remaining.erase(it);
  ++s.suppressed_sound_allocs;
  if (!SoundEntryAlive(guard, e))
  {
    // The earlier run's sound has already finished: do not play it a second time.
    ++s.sound_reattach_gone;
    return {SoundAllocAction::NoChannel};
  }
  const u32 back = ReadGuest(guard, e.sound + SND_GENERAL_HANDLE);
  if (back && back != handle && ReadGuest(guard, back) == e.sound)
  {
    // The earlier run's handle still holds it. Sounds started through sndSystem::playSE use a
    // free slot of sndSystem's own handle table (outside the set), so the resimulation asks with
    // the next free slot while the first slot still plays the sound: move the sound to the handle
    // this run asks with (the slot the game now keeps the id of), and free the old one.
    PowerPC::MMU::HostWrite<u32>(guard, 0, back);
    ++s.sound_moved;
  }
  // detail_AttachSound would detach the sound from its current general handle first, which is
  // this handle (or a rolled-back one); clear the link so that the attach only links the two.
  PowerPC::MMU::HostWrite<u32>(guard, 0, e.sound + SND_GENERAL_HANDLE);
  s.snd_reattach = e.sound;
  s.snd_reattach_gen = e.gen;
  ++s.sound_reattached;
  return {SoundAllocAction::Reattach, e.sound};
}

void OnSoundAttached(const Core::CPUThreadGuard& guard, u32 handle, u32 sound, u32 sound_id)
{
  if (s.phase != Phase::Running || !s.snd_pass_open)
    return;
  u64 gen;
  if (s.snd_reattach == sound)
  {
    gen = s.snd_reattach_gen;
    s.snd_reattach = 0;
  }
  else
  {
    gen = ++s.snd_gen[sound];  // a new allocation of this pool object
  }
  s.snd_new.push_back({sound_id, sound, handle, gen, SoundIsStream(guard, sound)});
}

// At BasicSound::Stop: the call is detail_Alloc{Seq,Strm,Wave}Sound's. With every slot of the pool
// in use they Stop(0) the lowest-priority sound and look for a free slot again, until there is one.
// Told by their registers, the same in all three: r21 the sound, r26 the instance manager
// (SaveGuestRegs' lr is no use here: the recomp keeps the registers itself and leaves it 0).
static bool IsAllocatorsStop(u32 sound)
{
  const auto& engine = BrawlOnline::GetEngine();
  return engine.Gpr(4) == 0 && engine.Gpr(21) == sound &&
         std::any_of(SND_MANAGERS.begin(), SND_MANAGERS.end(),
                     [&](u32 off) { return engine.Gpr(26) == s.snd_player + off; });
}

bool OnSoundStop(const Core::CPUThreadGuard& guard, u32 sound)
{
  // Not for the bookkeeping's own stops (RunSoundStops, between passes).
  if (s.phase != Phase::Running || !s.snd_pass_open || s.snd_first_run || s.gcall_active ||
      !DedupeSounds())
  {
    return false;
  }
  const auto it = s.snd_gen.find(sound);
  if (it == s.snd_gen.end())
    return false;
  const auto same = [&](const State::SndEntry& e) { return e.sound == sound && e.gen == it->second; };
  bool ahead = std::any_of(s.snd_remaining.begin(), s.snd_remaining.end(), same);
  for (size_t slot = 0; !ahead && slot < s.snd_played.size(); ++slot)
  {
    if (s.snd_tag[slot] > s.snd_frame && s.snd_tag[slot] <= s.snd_max_frame)
      ahead = std::any_of(s.snd_played[slot].begin(), s.snd_played[slot].end(), same);
  }
  if (!ahead)
    return false;
  // A full pool: the allocator asks again until this sound's slot is free, so ignoring its Stop
  // would hang the game (bug report #961). The sound goes, as it would in a first run; its own
  // start in the re-run then finds it gone (SoundEntryAlive).
  if (IsAllocatorsStop(sound))
  {
    CutStaleHandles(guard, sound);
    ++s.sound_stops_for_slot;
    return false;
  }
  ++s.sound_stops_ignored;
  return true;
}

void ConfigureSamples(u32 every, std::vector<std::pair<u32, u32>> watch)
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  s.sample_every = every;
  s.sample_watch = std::move(watch);
}

picojson::value Samples(const std::vector<s64>& frames_full)
{
  std::lock_guard<std::recursive_timed_mutex> lk(s.mutex);
  picojson::object o;
  picojson::array ranges, frames, digests, watch;
  for (const auto& r : s.sample_ranges)
    ranges.emplace_back(picojson::array{picojson::value(static_cast<double>(r.addr)),
                                        picojson::value(static_cast<double>(r.size))});
  for (const auto& [addr, size] : s.sample_watch)
    watch.emplace_back(picojson::array{picojson::value(static_cast<double>(addr)),
                                       picojson::value(static_cast<double>(size))});
  for (const auto& [f, chunks] : s.sample_chunks)
  {
    frames.emplace_back(static_cast<double>(f));
    digests.emplace_back(fmt::format("{:016x}", XXH3_64bits(chunks.data(), chunks.size() * 8)));
  }
  o["chunk_size"] = picojson::value(static_cast<double>(REGION_CHUNK));
  o["ranges"] = picojson::value(ranges);
  o["watch"] = picojson::value(watch);
  o["frames"] = picojson::value(frames);
  o["digests"] = picojson::value(digests);
  picojson::object full;
  for (s64 f : frames_full)
  {
    picojson::object e;
    if (const auto it = s.sample_chunks.find(f); it != s.sample_chunks.end())
    {
      std::string hex;
      hex.reserve(it->second.size() * 16);
      for (u64 h : it->second)
        hex += fmt::format("{:016x}", h);
      e["chunks"] = picojson::value(hex);
    }
    if (const auto it = s.sample_bytes.find(f); it != s.sample_bytes.end())
      e["watch"] = picojson::value(Hex(it->second));
    full[std::to_string(f)] = picojson::value(e);
  }
  o["full"] = picojson::value(full);
  return picojson::value(o);
}

void OnProbe(u32 pc, const std::array<u32, 7>& r)
{
  // Every phase of a match (the countdown and the load included): probes are diagnostics.
  if (s.phase == Phase::Idle)
    return;
  INFO_LOG_FMT(BRAWLBACK,
               "gprb probe: frame {} {} pass {} pc {:08x} r3 {:08x} r4 {:08x} r5 {:08x} r6 {:08x} "
               "r12 {:08x} ctr {:08x} lr {:08x}",
               s.snd_frame, s.snd_first_run ? "first" : "again", s.pass_serial, pc, r[0], r[1], r[2],
               r[3], r[4], r[5], r[6]);
}

void OnRngCall(u32 rng, const std::array<u32, 8>& callers, u32 state)
{
  if (s.phase == Phase::Idle)
    return;
  if (s.phase == Phase::Running && s.snd_pass_open && s.snd_frame >= 0)
  {
    State::RngFrame& rf = s.rng_frames[static_cast<size_t>(s.snd_frame) % s.rng_frames.size()];
    if (rf.frame == s.snd_frame)
    {
      if (rf.count < rf.calls.size())
        rf.calls[rf.count] = {rng, state,
                              {callers[0], callers[1], callers[2], callers[3], callers[4], callers[5]}};
      ++rf.count;
    }
  }
  // PPR_GPRB_RNG_LOG (diagnostics): every call of every phase of a match (the load and the
  // countdown included).
  static const bool verbose = std::getenv("PPR_GPRB_RNG_LOG") != nullptr;
  if (!verbose)
    return;
  INFO_LOG_FMT(BRAWLBACK,
               "gprb rng: frame {} {} pass {} rng {:08x} lr {:08x} state {:08x} up {:08x} {:08x} "
               "{:08x} {:08x} {:08x} {:08x} {:08x}",
               s.snd_frame, s.snd_first_run ? "first" : "again", s.pass_serial, rng, callers[0],
               state, callers[1], callers[2], callers[3], callers[4], callers[5], callers[6],
               callers[7]);
}

bool DrivesLoop()
{
  const Phase p = s.phase;
  // An offline match being recorded: one step of the game a pass, as its playback runs it.
  const OfflinePhase off = s_off.phase;
  return p == Phase::Running || p == Phase::Countdown || p == Phase::StartBarrier ||
         off == OfflinePhase::Countdown || off == OfflinePhase::Running;
}
}  // namespace Gprb::Session
