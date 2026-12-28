// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// Matchmaking client: a port of Slippi's SlippiMatchmaking (Slippi Dolphin
// Source/Core/Core/Slippi/SlippiMatchmaking.cpp) and of the connect phase of SlippiNetplayClient
// (SlippiNetplay.cpp, ThreadFunc up to "Slippi online connection successful"). It speaks Slippi's
// ENet + JSON ticket protocol byte for byte with our mm server (server/crates/mm):
//
// 1. INITIALIZING: bind UDP 41000 + rand % 10000 (or the manually forwarded port); this port is
//    kept for the P2P connection, which is the hole punch. ENet-connect to the mm server
//    (20 x 500 ms), send
//    create-ticket with the LAN address, wait 5 s for create-ticket-resp.
// 2. MATCHMAKING: wait for get-ticket-resp in 2 s windows, forever (the server owns expiry). Pick
//    each peer's address with Slippi's rule (LAN address when both share an external IP).
//    Disconnect from mm.
// 3. OPPONENT_CONNECTING: ENet-connect to every peer from the same port, from both sides at once,
//    for 8 s. Direct/unranked/ranked: on failure, back to 1 with a new ticket. Teams: error.
// 4. CONNECTION_SUCCESS: the Match and the live P2P link are handed to the callback (the online
//    session, OnlineSession.h), or kept for TakeLink().
//
// Errors (ERROR_ENCOUNTERED) carry Slippi's message strings, or the server's `error` verbatim.

#pragma once

#include <atomic>
#include <functional>
#include <memory>
#include <mutex>
#include <optional>
#include <random>
#include <string>
#include <thread>
#include <vector>

#include <picojson.h>

#include "Common/CommonTypes.h"
#include "BrawlOnline/Config/OnlineSettings.h"
#include "Common/NetworkAdapter.h"
#include "BrawlOnline/Online/OnlineSession.h"

namespace Online
{
class User;
namespace Ipv6
{
class Probe;
}

class Matchmaking
{
public:
  // SlippiMatchmaking::OnlinePlayMode
  enum class Mode : u8
  {
    Ranked = 0,
    Unranked = 1,
    Direct = 2,
    Teams = 3,
    Party = 4,
    // Ours (docs/design/2v2.md): the 2v2 queue, four players on two teams. The ticket's code is
    // the player's 2v2 party (its room code), or empty for a player outside one.
    Twos = 5,
  };

  // SlippiMatchmaking::ProcessState; the game reads these values (GET_MATCH_STATE).
  enum class State : u8
  {
    Idle = 0,
    Initializing = 1,
    Matchmaking = 2,
    OpponentConnecting = 3,
    ConnectionSuccess = 4,
    ErrorEncountered = 5,
  };

  // Where an error came from, so a UI can tell a server refusal from a local failure. The text
  // (GetErrorMessage) is what the game shows.
  enum class ErrorSource : u8
  {
    None,
    Client,        // local failure (socket, mm unreachable, no reply, bad reply)
    CreateTicket,  // create-ticket-resp.error from the server (bad key, unsupported mode, ...)
    GetTicket,     // get-ticket-resp.error from the server (expired, replaced, too many tries)
    Connection,    // lost the mm connection while waiting, or the P2P connect failed (teams)
  };

  struct SearchSettings
  {
    Mode mode = Mode::Direct;
    // The opponent's code as typed (e.g. "BOB#123"); sent as full-width Shift-JIS bytes like
    // Melee's name-entry screen produces. Empty for queue modes (2v2: the party's code).
    std::string connect_code;
    // 2v2: the search starts again by itself after its group broke up (it goes first in the
    // queue); and the players (uids) the last match could not connect to, and that match.
    bool requeue = false;
    std::vector<std::string> avoid;
    std::string after;
    // A 2v2 party's pair room (OnlineClient.h; mode Teams, the party's code): it connects beside
    // the party's 2v2 search, so it binds a random port of its own, a manually forwarded port or
    // not, and maps it in UPnP's second slot, leaving the search's alone.
    bool pair_room = false;
  };

  using ConnectedCallback = std::function<void(const Match&, P2PLink& link)>;

  // `on_connected` runs on the matchmaking thread once the P2P connection is up. It may move the
  // link out (to a session); if it leaves it open (or there is no callback) the link stays here
  // for TakeLink(), until this object is destroyed.
  explicit Matchmaking(User* user, ConnectedCallback on_connected = {});
  ~Matchmaking();

  Matchmaking(const Matchmaking&) = delete;
  Matchmaking& operator=(const Matchmaking&) = delete;

  void FindMatch(const SearchSettings& settings);
  State GetState() const { return m_state.load(); }
  bool IsSearching() const;
  std::string GetErrorMessage() const;
  ErrorSource GetErrorSource() const { return m_error_source.load(); }
  const SearchSettings& GetSearchSettings() const { return m_search_settings; }

  // The last get-ticket-resp result (valid from OPPONENT_CONNECTING on).
  std::optional<Match> GetMatch() const;
  int LocalPlayerIndex() const;
  u8 RemotePlayerCount() const;
  P2PLink TakeLink();

  // Diagnostics.
  u16 GetLocalPort() const { return m_host_port.load(); }
  std::string GetLanAddress() const;
  std::string GetServerAddress() const;
  int GetTicketCount() const { return m_ticket_count.load(); }
  int GetConnectAttempts() const { return m_connect_attempts.load(); }
  picojson::value GetLastTicketResponse() const;

  static const char* ModeName(Mode mode);
  static const char* StateName(State state);
  static const char* ErrorSourceName(ErrorSource source);
  static bool IsFixedRulesMode(Mode mode);
  // Full-width Shift-JIS bytes of an ASCII code (what Melee's code entry puts in FIND_OPPONENT).
  static std::vector<u8> EncodeConnectCode(const std::string& code);

private:
  void MatchmakeThread();
  void StartMatchmaking();
  void HandleMatchmaking();
  void HandleConnecting();
  // The search's IPv6 probe (Online/Ipv6.h), if this machine has IPv6 the internet can reach.
  void StartIpv6();

  void SetError(ErrorSource source, std::string message);
  void SendMmMessage(const picojson::value& msg);
  // 0 = message, -1 = timeout, -2 = lost the server.
  int ReceiveMmMessage(picojson::value& msg, int timeout_ms);
  // `wait`: for mm's answer to our disconnect (up to 3 s). A found match doesn't: mm ends that
  // connection itself, and the wait held back our P2P connect by a round trip to mm.
  void DisconnectFromServer(bool wait = true);
  void TerminateMmConnection(bool wait = true);

  User* m_user;
  ConnectedCallback m_on_connected;

  std::default_random_engine m_generator;

  _ENetHost* m_client = nullptr;
  _ENetPeer* m_server = nullptr;
  bool m_is_mm_connected = false;
  std::atomic<bool> m_is_mm_terminated{false};

  std::thread m_matchmake_thread;
  SearchSettings m_search_settings;

  std::atomic<State> m_state{State::Idle};
  std::atomic<ErrorSource> m_error_source{ErrorSource::None};

  std::atomic<u16> m_host_port{0};
  // IPv6 (Online/Ipv6.h, matchmaking thread only): the probe socket on this machine's IPv6
  // address and m_host_port, open from the search's start to its P2P connect, and the probe's
  // token (create-ticket's ipv6Token; empty: no IPv6 this search). When the probe was last sent.
  std::unique_ptr<Ipv6::Probe> m_probe6;
  std::string m_ipv6_token;
  u64 m_probe6_sent_ms = 0;
  bool m_probe6_answered = false;  // a reply came this search (for the log)
  bool m_upnp_mapped = false;  // the router forwards m_host_port (matchmaking thread only)
  // m_host_port is the player's own forwarded port, and the server's packet got through to it
  // (Online/PortCheck.h; matchmaking thread only).
  bool m_manual_port = false;
  // The server saw us at another port than m_host_port: our router picks a port per
  // destination (matchmaking thread only; for the log of a failed connect).
  bool m_router_changed_port = false;
  // That port was changed past our router, by a DS-Lite line's carrier NAT (the router answered
  // UPnP without an IPv4 address of its own): the P2P connect waits for the peers' packets first
  // (PEER_FIRST_MS; matchmaking thread only).
  bool m_carrier_changed_port = false;
  // The network chosen in the launcher (Config::GetChosenNetwork): Direct and room players whose
  // LAN address is on it are reached there (matchmaking thread only).
  Config::ChosenNetwork m_chosen_network;
  // The adapter this search and its match go out of (Online/ChosenAdapter.h).
  std::optional<Common::NetworkAdapter::Adapter> m_adapter;
  u64 m_ticket_sent_ms = 0;  // when the last create-ticket was sent (matchmaking thread only)
  // When HandleMatchmaking sent its router openers (0: none); the P2P connect's first packets
  // wait OPEN_LEAD_MS after it (matchmaking thread only).
  u64 m_opened_ms = 0;
  std::atomic<int> m_ticket_count{0};
  std::atomic<int> m_connect_attempts{0};

  mutable std::mutex m_mutex;  // guards the fields below
  std::string m_error_msg;
  std::string m_lan_address;
  std::string m_server_address;
  picojson::value m_last_ticket_response;
  std::optional<Match> m_match;
  P2PLink m_link;
};
}  // namespace Online
