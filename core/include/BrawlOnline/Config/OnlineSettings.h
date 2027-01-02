// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#pragma once

#include <optional>
#include <string>

#include "Common/CommonTypes.h"
#include "Common/Config/Config.h"

namespace Config
{
// [Online] in Dolphin.ini. The launcher syncs its own keys into the same section (ReplayDir,
// SaveReplays, ReplayMonthlyFolders, InputDelay; see launcher/src/common/product.ts). The key names of the
// port and LAN settings are Slippi's ([Slippi] ForceNetplayPort etc.).

// Matchmaking server. Slippi hard-codes mm.slippi.gg:43113 (mm2.slippi.gg for dev builds); ours
// comes from here so the dev and test setups can point at a local server.
extern const Info<std::string> ONLINE_MM_HOST;
extern const Info<int> ONLINE_MM_PORT;
// Dev override (Slippi's dev host): matchmaking on 127.0.0.1:MatchmakingPort and the accounts
// service at DevAccountsUrl.
extern const Info<bool> ONLINE_USE_DEV_SERVER;
// Accounts service base URL, for the users-rest lookup after a login (`GET /user/{uid}`).
extern const Info<std::string> ONLINE_ACCOUNTS_URL;
extern const Info<std::string> ONLINE_DEV_ACCOUNTS_URL;

// "Force Netplay Port", the launcher's "Manual Port Forward": bind this UDP port for matchmaking
// and the P2P connection instead of a random one in 41000-50999, if it is open from the outside
// (Online/PortCheck.h).
extern const Info<bool> ONLINE_FORCE_NETPLAY_PORT;
extern const Info<int> ONLINE_NETPLAY_PORT;
// "Force LAN IP": report this address as ipAddressLan instead of the detected one. The launcher's
// "Network for online games" sets it to an adapter's "a.b.c.d/prefix" (GetChosenNetwork).
extern const Info<bool> ONLINE_FORCE_LAN_IP;
extern const Info<std::string> ONLINE_LAN_IP;
// Ask the router (UPnP) to forward that port while searching, for routers that change the port
// for every destination (Matchmaking::StartMatchmaking). Not with a matchmaking server on this
// machine (the tests).
extern const Info<bool> ONLINE_UPNP;
// The router that loses its UPnP mappings (Common::UPnP::LosingRouter), written by the game.
extern const Info<std::string> ONLINE_UPNP_LOSING_ROUTER;
// IPv6 beside IPv4 for P2P connections (Online/Ipv6.h): on by default; IPv4 is still tried first
// and used whenever it connects. Off: nothing is sent over IPv6.
extern const Info<bool> ONLINE_IPV6;
// mm's IPv6 probe listener, a name or an IPv6 address. Empty (the default): GetMatchmakingHost6.
extern const Info<std::string> ONLINE_MM_HOST6;

// The session backend a connected match is handed to (Online::Session): "gameplay" (the
// gameplay-only, Slippi-style session, the default), "netplay" (whole-machine rollback netplay
// after a synchronized reboot, the fallback) or "none" (keep the P2P link; nothing starts).
extern const Info<std::string> ONLINE_SESSION_BACKEND;

// This player's input delay in online matches (the launcher's setting): a profile, picked per game
// from the round trip (Gprb::Session::ProfileInputDelay): 0 Normal, -1 Aggressive, -2 Smooth
// (Gprb::Session::DELAY_*); or 1-9 frames for this player's own inputs, as Slippi's delay frames,
// in every mode (until 2026-10-23 Direct and rooms only), and -3 for 0 frames.
extern const Info<int> ONLINE_INPUT_DELAY;
// The frames of delay offline play adds to every controller of this PC (the launcher's "Offline"
// choice under Input Delay; 0, the default: none, 1-9 frames): the menus, Training, Subspace, a
// Versus match, Project Punch and Other Games' Play offline, so practice feels like the player's
// online games. Never while anything online runs (Gprb::OfflineInputDelayFrames).
extern const Info<int> ONLINE_OFFLINE_INPUT_DELAY;

// The game's music (the launcher's setting). Off applies P+'s "[P+] Music Off" patch, which
// zeroes the music volume every frame (docs/gameplay-rollback-status.md, Phase 20), and on any
// build whose plugin is up the same float through g_sndSystem (GameBridge::ApplyMusicOff: REX).
extern const Info<bool> ONLINE_MUSIC;

// Brawl's Options > Screen as this player last chose it, on the main menu or in Dolphin's Config >
// Wii > Aspect Ratio: true = Standard (4:3).
// Matches are always played at 16:9 (PinScreenSetting); with Standard this machine draws a 4:3
// picture and Graphics > Aspect Ratio is the box it is shown in, as offline (GameBridge,
// WatchScreenSetting; docs/game-code.md, Any screen shape). Kept here because the game copies the
// Wii's aspect ratio (16:9 under the launcher) into its own setting at every boot.
extern const Info<bool> ONLINE_SCREEN_STANDARD;

// Potato mode (the launcher's setting): matches draw less (no shadows, no stage backgrounds), for a
// PC that can't hold 60 fps. GameBridge passes it to the game in LOCAL (v11); only this machine's
// drawing changes (docs/game-code.md, Potato mode).
extern const Info<bool> ONLINE_POTATO_MODE;

// Gecko Codes > Disable Screen Shake (the launcher's setting): the picture does not shake with the
// camera's quakes. GameBridge passes it to the game in LOCAL.codes; only this machine's picture
// changes (docs/game-code.md, Gecko Codes).
extern const Info<bool> ONLINE_DISABLE_SCREEN_SHAKE;
// Gecko Codes > Red Flash on L-Cancel Failure: this player's fighter flashes red on a missed
// L-cancel, in the games this machine plays (docs/game-code.md, Gecko Codes).
extern const Info<bool> ONLINE_RED_FLASH_L_CANCEL;
// Settings > Game > Pause Behavior: Hold. This player's START pauses only once held 50 frames,
// whatever the match's pause rule (Unranked and 2v2, with no pause: shows the quit hint), in the
// games this machine plays (docs/game-code.md, Pause Behavior: Hold).
extern const Info<bool> ONLINE_HOLD_TO_PAUSE;
// Settings > Game > Results Screen: Brawl's results screen after this player's online matches, before
// the character select; the other players are told (docs/game-code.md, Results screen).
extern const Info<bool> ONLINE_RESULTS_SCREEN;
// Settings > Game > Waiting Room: who this player fights while Unranked or Ranked searches. The
// level: -1 the Sandbag, 0 a CPU that stands still, 1-9 Brawl's CPU levels; its character: a
// gmCharacterKind, -1 random, -2 the player's own (docs/game-code.md, The waiting room).
extern const Info<int> ONLINE_ROOM_CPU_LEVEL;
extern const Info<int> ONLINE_ROOM_CPU_CHARACTER;

// A Brawl build's boot runs unthrottled until its first menu (Online/LoadFastForward.h).
extern const Info<bool> ONLINE_LOAD_FAST_FORWARD;

// The Project+ release on the card the launcher gives this Dolphin ("v3.2.1"; empty: not said).
// Replays record it (INFO build.pplus), so the launcher plays each on its own release's files.
extern const Info<std::string> ONLINE_PPLUS_RELEASE;

// The chat window (docs/chat-protocol.md §6): where it was put and whether it is folded to its
// title bar ("2 x y w h collapsed", the four as fractions of the window; empty: the default place).
// ChatInMatches: the old "Show during matches"; off is read once as folded, and the key deleted.
extern const Info<bool> ONLINE_CHAT_IN_MATCHES;
extern const Info<std::string> ONLINE_CHAT_WINDOW;
// The chat's text size, a percentage of its usual size (Options > Increase / Decrease font size).
extern const Info<int> ONLINE_CHAT_TEXT_SIZE;
// The key that opens the chat box (the launcher's setting): an input expression for the hotkeys'
// device, such as "`T`" (HotkeyManagerEmu::LoadConfig puts it on "Activate NetPlay Chat"). Empty:
// the hotkey keeps what Hotkeys.ini has (T by default).
extern const Info<std::string> ONLINE_CHAT_KEY;
// The launcher's "Disable Chat": no chat window anywhere (rooms, menus, matches), and the chat
// hotkey opens nothing.
extern const Info<bool> ONLINE_DISABLE_CHAT;
// The launcher's "Show Ranking" (Settings > Appearance): off, GET_RANK answers no rating, so the
// Ranked CSS shows none at the top (the launcher hides it on its home page too).
extern const Info<bool> ONLINE_SHOW_RANK;
// The launcher's Ranked Opponent (Settings > Game; card 2177): what a Ranked set shows of the
// opponent. "Full": their name and their rank badge on the stage select; "NameOnly": the name and
// no badge (neither theirs nor this player's); "Blind": no badge, their name "????" in the game's
// lines and on the stage select and "[Hidden]" under their damage. Ranked::GetOpponentView.
extern const Info<std::string> ONLINE_RANKED_OPPONENT;
// The launcher's Manual Clip Hotkey (Settings > Clips): its GameCube buttons (PAD_BUTTON_* bits,
// all held together), 0 when off. A recorded game says "Clip Saved" when the player presses them
// (ReplayRecorder.cpp ClipWatch); the clip itself is found by the launcher, after the game.
extern const Info<int> ONLINE_CLIP_HOTKEY;

// The input display (core/ui InputDisplayUI, the launcher's Settings > Game > Input Display): the
// controller drawn over the game with what it holds. Off by default. Where: the box's top-left
// corner and width in per mille of the game's picture (its height is half its width).
extern const Info<bool> ONLINE_INPUT_DISPLAY;
extern const Info<int> ONLINE_INPUT_DISPLAY_X;
extern const Info<int> ONLINE_INPUT_DISPLAY_Y;
extern const Info<int> ONLINE_INPUT_DISPLAY_WIDTH;
// Online games show every player's controller too (a replay or a spectated game always does).
extern const Info<bool> ONLINE_INPUT_DISPLAY_EVERYONE;
constexpr int INPUT_DISPLAY_MIN_WIDTH = 60;
constexpr int INPUT_DISPLAY_MAX_WIDTH = 600;

// Replays (docs/design/replays.md §4.5; the launcher's Settings > Replays writes them): every online
// game is saved into ReplayDir (empty: <User>/Replays), in a folder per month (YYYY-MM) when
// ReplayMonthlyFolders is on.
extern const Info<bool> ONLINE_SAVE_REPLAYS;
extern const Info<std::string> ONLINE_REPLAY_DIR;
// Spectating (docs/design/spectating.md): this player's game uploads its games' inputs to the
// server for spectators. The launcher's "Show my games on the Spectate tab". Off: the game sends
// nothing for spectating (the other players' games may still stream the match), except in Ranked,
// whose games are always streamed as the server's record and listed only when a player allows it.
extern const Info<bool> ONLINE_STREAM_GAMES;
extern const Info<bool> ONLINE_REPLAY_MONTHLY_FOLDERS;
// The seek bar of replays, highlights and spectated games (VideoCommon/ReplayOverlayUI) folded to a
// thin bar with a + (its - button): kept for every later replay and launch of that Dolphin.
extern const Info<bool> ONLINE_SEEK_BAR_COLLAPSED;

// The matchmaking host and port in effect (the dev override applied).
std::string GetMatchmakingHost();
int GetMatchmakingPort();
// The name or address of mm's IPv6 listener (on GetMatchmakingPort): MatchmakingHost6 if set;
// else ::1 with the dev server, mm6.brawlonline.net for our own server (a name of its own, so the
// IPv4 name stays IPv4 only), and the IPv4 name otherwise (its AAAA record, if it has one). ""
// with [Online] IPv6 off.
std::string GetMatchmakingHost6();
// The accounts base URL in effect, without a trailing slash.
std::string GetAccountsUrl();

// The network the player chose in the launcher ("Network for online games": a VPN adapter's,
// such as ZeroTier's, for players whose NAT lets no one in): with Force LAN IP on and LanIP
// "a.b.c.d/prefix", the address to report as ours and its network. Players picked by name
// (Direct, rooms, Brawl Mods rooms) whose reported LAN address is on that network are reached
// there. A plain "a.b.c.d" (a hand-set Force LAN IP, as Slippi's) has no network (mask 0).
struct ChosenNetwork
{
  std::string address;  // empty: not forced
  u32 network = 0;
  u32 mask = 0;
  // Whether "a.b.c.d" is on the network.
  bool Contains(const std::string& ip) const;
};
ChosenNetwork GetChosenNetwork();
// The same, with no network (mask 0) when its address is `internet_address`, this PC's address on
// the adapter toward the internet: that is the home LAN, numbered as many other homes' are
// (10.0.0.0/24, 192.168.1.0/24), and another home's LAN address on it would be dialled here, where
// nobody answers (bug report #133). The address is still the one to report.
ChosenNetwork GetChosenNetwork(const std::string& internet_address);
// The address of the adapter chosen in the launcher ("" for Automatic and for a hand-set Force LAN
// IP, which has no prefix), whatever its network: Online/ChosenAdapter.h sends from it.
std::string GetChosenAdapterAddress();
// "a.b.c.d" -> the address as a number (a in the top byte), nullopt for anything else.
std::optional<u32> ParseIpv4(const std::string& text);
}  // namespace Config
