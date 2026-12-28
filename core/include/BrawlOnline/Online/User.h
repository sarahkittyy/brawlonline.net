// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// The logged-in online user, read from <User>/Online/user.json.
//
// A port of Slippi's user handling (slippi-rust-extensions user/src/lib.rs and watcher.rs, wrapped
// by SlippiUser.cpp in Slippi's Dolphin):
// - the launcher writes user.json {uid, playKey, connectCode, displayName, latestVersion} (it is
//   Slippi-identical, see launcher/PPLUS_PORTING.md);
// - Dolphin polls for the file every 500 ms until it parses (ListenForLogIn), then stops watching;
// - after reading the file it asks the accounts service for the user's public data
//   (GET <accounts>/user/{uid}?additionalFields=chatMessages,rank, Slippi's users-rest) and takes
//   the display name, code, latest version and chat messages from there; a failed lookup keeps
//   the file's values;
// - logging out (in-game) clears the user and deletes user.json; the launcher never deletes it.

#pragma once

#include <atomic>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

#include "Common/CommonTypes.h"

namespace Online
{
// The version this build reports as appVersion in matchmaking tickets and compares with
// user.json's latestVersion. The launcher's PlusOnline 0.1.0 writes latestVersion 0.1.0.
// It is the Brawl Online release the core belongs to, whatever engine runs it: CI stamps it into
// this line (.github/scripts/stamp-version.sh); EmissaryRecomp, which builds a pinned core outside
// our CI, defines BRAWL_ONLINE_APP_VERSION to the release of that core (docs/design/
// brawl-online-core.md §10, "Which engine"), so mm holds it to an update as it holds that Dolphin.
#ifdef BRAWL_ONLINE_APP_VERSION
constexpr char APP_VERSION[] = BRAWL_ONLINE_APP_VERSION;
#else
constexpr char APP_VERSION[] = "0.1.0";
#endif

// The platform this build is published for, sent as `platform` with APP_VERSION: the mm server
// holds each platform to its own update feed's newest build (the macOS one goes live later, and
// so can the Intel macOS and arm64 Linux ones: their own builds and feeds, latest-mac-x64.yml and
// latest-linux-arm64.yml).
#if defined(_WIN32)
constexpr char APP_PLATFORM[] = "win";
#elif defined(__APPLE__) && defined(__x86_64__)
constexpr char APP_PLATFORM[] = "mac-x64";
#elif defined(__APPLE__)
constexpr char APP_PLATFORM[] = "mac";
#elif defined(__aarch64__)
constexpr char APP_PLATFORM[] = "linux-arm64";
#else
constexpr char APP_PLATFORM[] = "linux";
#endif

// Compares two "major.minor.patch[-pre]" versions like Slippi's semver check: -1, 0 or 1.
// Missing or non-numeric parts count as 0; a pre-release sorts before the release.
int CompareVersions(const std::string& a, const std::string& b);

struct UserInfo
{
  std::string uid;
  std::string play_key;
  std::string display_name;
  std::string connect_code;
  std::string latest_version;
  std::string file_contents;

  // Filled for players in a get-ticket-resp (Slippi's UserInfo doubles as player info).
  int port = 0;
  bool is_bot = false;
  std::vector<std::string> chat_messages;

  float ranked_rating = 0;
  int ranked_update_count = 0;
  // The rank badge (RankBadge): 0 none (placing, or not known), else 1 (Bronze 3) .. 19 (Legendary).
  u8 ranked_rank = 0;
  int ranked_global_placement = 0;
  int ranked_regional_placement = 0;
};

// The rank badge of a rank as the accounts service writes it (`{"tier": "gold", "division": 2}`,
// docs/design/ranked-tiers.md): 1 (Bronze 3) .. 19 (Legendary), common::ranked's rank index + 1;
// 0 for none or anything else. GET_RANK passes it to the game, which draws that badge (bug report
// #884).
u8 RankBadge(const std::string& tier, int division);

// The online status the game shows (Slippi's GET_ONLINE_STATUS app state).
enum class AppState : u8
{
  LoggedOut = 0,
  LoggedIn = 1,
  UpdateRequired = 2,
};

enum class UserFetchStatus : u8
{
  NotFetched,
  Fetching,
  Fetched,
  Error,
};

class User
{
public:
  // user_json_path: usually <User>/Online/user.json. accounts_url: the accounts service base URL
  // (empty to skip the users-rest lookup).
  User(std::string user_json_path, std::string accounts_url);
  ~User();

  User(const User&) = delete;
  User& operator=(const User&) = delete;

  // Reads user.json now (and does the users-rest lookup). True if the file parsed.
  bool AttemptLogin();
  // Starts the background watcher: AttemptLogin every 500 ms until it succeeds. No-op while one
  // runs.
  void ListenForLogIn();
  // Clears the user, deletes user.json and stops the watcher.
  void LogOut();
  // The mm server sends latestVersion with "out of date" errors.
  void OverwriteLatestVersion(const std::string& version);
  // A ranked set's result carries the new rating and rank badge (Online/Ranked.h).
  void SetRankedRating(float rating, int sets_played, u8 rank);
  // The game whose Ranked the rank is of: mm's id of the running build (hello-resp `game`;
  // docs/design/pplus-mods.md section 8), "" for P+. A change fetches the rank again (in the
  // background), as `/user/{uid}?game=`.
  void SetRankedGame(const std::string& game);

  UserInfo GetUserInfo() const;
  bool IsLoggedIn() const;
  AppState GetAppState() const;
  UserFetchStatus GetFetchStatus() const { return m_fetch_status.load(); }
  bool IsWatching() const { return m_watching.load(); }
  const std::string& GetUserJsonPath() const { return m_user_json_path; }

  static std::vector<std::string> GetDefaultChatMessages();

private:
  void FetchFromServer(const std::string& uid);
  void StopWatcher();

  const std::string m_user_json_path;
  const std::string m_accounts_url;

  mutable std::mutex m_mutex;
  UserInfo m_info;

  std::atomic<UserFetchStatus> m_fetch_status{UserFetchStatus::NotFetched};
  std::atomic<bool> m_watching{false};
  std::thread m_watcher;
  std::string m_ranked_game;  // (under m_mutex) SetRankedGame
  std::thread m_refetch;      // SetRankedGame's fetch
};
}  // namespace Online
