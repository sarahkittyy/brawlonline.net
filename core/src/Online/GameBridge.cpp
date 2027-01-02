// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "BrawlOnline/Online/GameBridge.h"
#include "BrawlOnline/Online/Skins.h"
#include "BrawlOnline/Online/GameBuild.h"
#include "BrawlOnline/Online/GameSwitchKept.h"
#include "BrawlOnline/Online/SearchGames.h"

#include <algorithm>
#include <array>
#include <atomic>
#include <bit>
#include <cstdlib>
#include <map>
#include <mutex>
#include <optional>
#include <random>
#include <string>
#include <thread>
#include <tuple>
#include <vector>

#include <fmt/format.h>

#include "Common/CommonPaths.h"
#include "Common/FileUtil.h"
#include "Common/IniFile.h"
#include "Common/Logging/Log.h"
#include "Common/ScopeGuard.h"
#include "Common/StringUtil.h"
#include "Common/Thread.h"
#include "Common/UPnP.h"
#include "BrawlOnline/Config/OnlineSettings.h"
#include "Core/Config/GraphicsSettings.h"
#include "Core/Config/MainSettings.h"
#include "Core/Core.h"
#include "Core/HW/Memmap.h"
#include "Core/System.h"
#include "Core/NetPlayClient.h"
#include "BrawlOnline/Online/Chat.h"
#include "BrawlOnline/Online/ChosenAdapter.h"
#include "BrawlOnline/Online/GameSetup.h"
#include "BrawlOnline/Online/InputView.h"
#include "BrawlOnline/Online/QuickChat.h"
#include "BrawlOnline/Online/Ipv6.h"
#include "BrawlOnline/Online/MatchRules.h"
#include "BrawlOnline/Online/OnlineClient.h"
#include "BrawlOnline/Online/Ranked.h"
#include "BrawlOnline/Online/RecentCodes.h"
#include "BrawlOnline/Online/Rooms.h"
#include "BrawlOnline/Online/TagCheck.h"
#include "Core/Online/SpecialAssets.h"
#include "BrawlOnline/Online/User.h"
#include "Core/PowerPC/MMU.h"
#include "BrawlOnline/Rollback/GameplayRollback.h"
#include "BrawlOnline/Rollback/GameplaySession.h"
#include "Core/Rollback/ClipRecorder.h"
#include "Core/Rollback/MachineSession.h"
#include "Core/Rollback/ReplayPlayback.h"
#include "BrawlOnline/Rollback/PeerData.h"
#include "BrawlOnline/Engine.h"
#include "VideoCommon/OnScreenDisplay.h"
#include "VideoCommon/Present.h"
#include "VideoCommon/VideoConfig.h"

namespace Online::GameBridge
{
namespace
{
// ---- The contract: game-code/PPOnline/include/ppom.h (docs/game-code.md, "PPOM block"). ----
constexpr u32 MAGIC = 0x50504F4D;  // "PPOM"
// 4: 3-4 player matches (docs/nplayer/setup.md): SESSION 0x220 with each player's team, the
// stage pickers, the elimination order, the gone flags and the teams switch; LOCAL's lock team.
// 5: rooms (docs/rooms-game-interface.md): CMD_ROOM, LOCAL screen/roomJoin/room and the room view
// in SESSION's spare bytes; no size or offset of v4 changed, so a v4 plugin still works (no rooms).
// 6: the match's rules (docs/design/room-rules.md §3): SESSION grows to 0x280 with ppom.h Rules at
// +0x220 (MatchRules.h) and RoomPlay (the room's ruleset and set) at +0x240; a v4 or v5 plugin
// still works (its built-in rules).
// 7: the room's stages (docs/design/room-rules.md §2, the stage switch): SESSION grows to 0x2C0 with
// ppom.h RoomStages at +0x280 (a starter and a counterpick bit per stage id), and RoomPlay's stage
// choice 3, loser picks from the list; a v4-v6 plugin still works (any stage).
// 8: replays (docs/design/replays.md §6): LOCAL's Direct-invite counter with a zero prefix and the
// number 3 asks the game to play the replay SESSION holds; no layout changed.
// 9: P+'s special modes (docs/design/special-rules.md): SESSION grows to 0x420 with ppom.h Special
// at +0x2C0 (the Special Versus rows and stamina type, the room's MATCH SETUP values and the others'
// picked HP) and PortExtra per player at +0x300 (the player's picked HP and All-Star roster);
// LOCAL grows to 0xC8 with the player's own PortExtra at +0x80, written with the lock-in.
// ROOM_RULES carries the special rows, ROOM_FORMAT (14) the MATCH SETUP page. A v4-v8 plugin
// still works (no special modes).
// 10: the stage select's cursors (Sarah's board, 2026-10-29): LOCAL grows to 0xF0 with the player's
// own cursor at +0xC8 (game-written, every frame of an online stage select) and the other players'
// at +0xD0 (by in-game port), and RoomPlay's stage choice 4, anyone picks. A v4-v9 plugin still
// works (no cursors; anyone picks shows as loser picks).
// 11: potato mode (docs/game-code.md, Potato mode): LOCAL grows to 0xF4 with the launcher's potato
// switch at +0xF0 ([Online] PotatoMode, Dolphin-written every frame). A v4-v10 plugin still works (it
// draws everything).
// 12: any screen shape (docs/game-code.md, Any screen shape): LOCAL grows to 0xF8 with the shape
// this machine shows the picture at (width / height, f32) at +0xF4, Dolphin-written every frame. A
// v4-v11 plugin still works (it draws for 16:9, as before).
// 13: All-Star rosters of up to 50, P+'s own limit (bug #351: 16 went online, and a 42-stock
// All-Star of the whole cast came back to the first character after the 16th): LOCAL grows to
// 0x180 with the player's roster entries 16-49 (ppom.h RosterMore) at +0xF8, SESSION to 0x640 with
// every player's at +0x420. A v4-v12 plugin still works (16 a player, as before).
// 14: LOCAL also carries the last placed CSS coin and its appearance for each physical pad.
constexpr u16 VERSION = 15;
constexpr u16 MIN_VERSION = 4;
constexpr u32 HEADER_SIZE = 0x24;

// Header fields (u16 unless noted)
constexpr u32 H_VERSION = 0x04, H_SIZE = 0x06, H_MAILBOX_OFF = 0x08, H_MAILBOX_SIZE = 0x0A;
constexpr u32 H_SESSION_OFF = 0x0C, H_SESSION_SIZE = 0x0E, H_LOCAL_OFF = 0x10,
              H_LOCAL_SIZE = 0x12;
// BUILD (ppom.h Build; the header words were reserved, and are 0 in a plugin from before
// 2026-11-14, whatever its version): what the build of the game can produce, game-written. +0 a
// counter bumped with each write (0: not written yet), +4 a bit per gmCharacterKind its character
// select can lock in. Dolphin's character checks take it (PeerData::ValidCharKind): a mod of P+
// has characters P+ v3.2 has not. +0x28 (a BUILD of 0x48 bytes or more, 2026-11-16) a bit per
// srStageKind its stage select offers, for the stage checks (PeerData::ValidStageKind): REX's
// reach 0x8A.
constexpr u32 H_BUILD_OFF = 0x18, H_BUILD_SIZE = 0x1A;
constexpr u32 BUILD_SEQ = 0x00, BUILD_CHAR_KINDS = 0x04, BUILD_STAGE_KINDS = 0x28;
// The build's profile (the plugin's build.h Build::profileWord), from a BUILD of 0x4C bytes or
// more: what the game has of P+'s codes and what the plugin's contract misses.
constexpr u32 BUILD_PROFILE = 0x48;
// What this build does not play online (GameBuild::GetBannedKinds, from mm), written by Dolphin
// into a BUILD of 0x6C bytes or more (2026-12-09): a bit per gmCharacterKind, as charKinds.
constexpr u32 BUILD_BANNED_KINDS = 0x4C;
constexpr u32 BUILD_MIN_SIZE = BUILD_CHAR_KINDS + Gprb::PeerData::BUILD_CHAR_KINDS_SIZE;
// The File Patch Code's path of the build's folder on the SD card (P+ and its mods).
constexpr u32 FILE_PATCH_PATH = 0x80406920, FILE_PATCH_PATH_MAX = 48;

// Mailbox
constexpr u32 MB_REQ_WRITE = 0x00, MB_REQ_READ = 0x04, MB_RESP_COUNT = 0x08, MB_RESP_SEEN = 0x0C;
constexpr u32 MB_REQ = 0x10;
constexpr u32 REQ_SLOTS = 4, REQ_SIZE = 0x80, REQ_PAYLOAD_OFF = 8, REQ_PAYLOAD = 0x78;
constexpr u32 MB_RESP = MB_REQ + REQ_SLOTS * REQ_SIZE;  // 0x210
constexpr u32 RESP_PAYLOAD_OFF = 8, RESP_PAYLOAD = 0x1F8;
constexpr u32 MAILBOX_SIZE = MB_RESP + RESP_PAYLOAD_OFF + RESP_PAYLOAD;  // 0x410

// LOCAL (per machine, excluded from rollback; follows the mailbox): Dolphin's view of this
// player's session, and the game's lock-in.
constexpr u32 LOCAL_SIZE_V8 = 0x80;
constexpr u32 LOCAL_SIZE_V9 = 0xC8;
constexpr u32 LOCAL_SIZE_V10 = 0xF0;
constexpr u32 LOCAL_SIZE_V11 = 0xF4;
constexpr u32 LOCAL_SIZE_V12 = 0xF8;
constexpr u32 LOCAL_SIZE_V13 = 0x180;
constexpr u32 LOCAL_SIZE_V14 = 0x1A0;
constexpr u32 LOCAL_SIZE = 0x1A4;
// v9: the player's special-mode picks (ppom.h PortExtra), game-written with the lock-in.
constexpr u32 L_OWN_EXTRA = 0x80;
// v10: ppom.h SssCursor {state, page, pad[2], x s16, y s16}: the player's own (game) and the
// others' by in-game port (Dolphin), out of the rolled-back state as all of LOCAL.
constexpr u32 L_OWN_CURSOR = 0xC8, L_CURSORS = 0xD0, CURSOR_SIZE = 8;
constexpr u32 CUR_STATE = 0, CUR_PAGE = 1, CUR_TURNS = 2, CUR_X = 4, CUR_Y = 6;
// v11: 1 = potato mode (Config::ONLINE_POTATO_MODE): the game draws less in matches (ppom.h Local.potato).
constexpr u32 L_POTATO = 0xF0;
// Still v11 (it was padding): where the build's stage select has room for the turn line and
// where its cards' name plates are, from mm (Online/GameBuild.h Places; ppom.h Local.places).
// LAYOUT (the plugin's ppom.h Layout): named by two header words that were reserved, 0xD0 bytes
// (the first four groups); 0xE4 with Ranked's stage select cards (2026-12-07), 0xF8 with the
// room's lines' colour and column (2026-12-08), 0xFC with the build's hazards (2026-12-08), 0x108
// with the stage select's "(X) STRIKE" place (2026-12-09), 0x10C with the build's auto L-cancel
// before a match's rules (2026-12-10), 0x13C with the hand's rects on a room's own-placed cards
// (2026-12-12). A group is written only into a LAYOUT that holds it.
constexpr u32 H_LAYOUT_OFF = 0x1C, H_LAYOUT_SIZE = 0x1E;
// SKINS (ppom.h Skins; the header words were reserved, 0 in a plugin without it): the player's own
// skins in the match (Online/Skins.h). +0 a counter bumped with each write of the map, +0x15 the
// game's own extra slot of its lock-in, +0x16 the map's entries, +0x20 the map (kind, slot, base
// slot, flags, a reserved word); the rest is reserved.
constexpr u32 H_SKINS_OFF = 0x20, H_SKINS_SIZE = 0x22;
// Reserved before 2026-12-23 (a plugin from before ignores them): +0x04 panels (per in-game port the CSS slot of this machine that
// has the portrait of the skin that player has picked, 0 none) and +0x08 ports (per port the marker
// slot of the skin that player plays the match in, 0 none; this machine's own player's is +0x15), and
// +0x0C looks (per port, this player's too, the skin it shows on this machine, 0 none: Shown::look).
constexpr u32 SK_PANELS = 0x04, SK_PORTS = 0x08, SK_LOOKS = 0x0C, SK_OWN_SLOT = 0x15;
// The extra slot of the lock-in whose skin may not show online (ppom.h offlineSlot; 0 in a plugin from before).
constexpr u32 SK_OFFLINE_SLOT = 0x14;
// A replay's song (ppom.h songWanted, songPicked; reserved before 2026-12-29, a plugin from before
// ignores the one and leaves the other 0).
constexpr u32 SK_SONG_WANTED = 0x10, SK_SONG_PICKED = 0x18;
// The CPU of this player's waiting room (ppom.h Skins.roomCpu / roomCpuKind): 1 + its level, 0 the
// Sandbag; its gmCharacterKind, 0xFF random, 0xFE the player's own. They were reserved.
constexpr u32 SK_ROOM_CPU = 0x1C;
constexpr u32 SK_SEQ = 0x00, SK_COUNT = 0x16, SK_MAP = 0x20, SK_ENTRY = 8, SK_MAP_SIZE = 64;
constexpr u32 SKINS_SIZE = SK_MAP + SK_ENTRY * SK_MAP_SIZE;  // 0x220
// SKINS' pictures (a plugin with them has the larger section): picsBase (the plugin's: where its
// four 64 KB buffers are, 0 none this boot), picsWant[4] (the plugin's: each port's skin key,
// Online::Skins::PicturesFor), picsHave[4] (ours: the key whose pictures are in that port's buffer).
constexpr u32 SK_PICS_BASE = 0x220, SK_PICS_WANT = 0x224, SK_PICS_HAVE = 0x234, SKINS_SIZE_PICS = 0x244;
// The stage's clock (ppom.h stageTimeWanted, stageTime; a plugin with them plays offline replays).
constexpr u32 SK_STAGE_TIME_WANTED = 0x244, SK_STAGE_TIME = 0x24C, SKINS_SIZE_OFFLINE = 0x254;
constexpr u32 PICS_SIZE = 0x10000;
constexpr u32 LAYOUT_SEQ = 0x00, LAYOUT_SET = 0x04, LAYOUT_VALUES = 0x08;
constexpr u32 LAYOUT_MIN_SIZE = LAYOUT_VALUES + 4 * static_cast<u32>(GameBuild::Layout::SSS_CARDS_AT);
static_assert(LAYOUT_MIN_SIZE == 0xD0);
// Still v11 (they were padding): a 2v2 session between games (docs/design/2v2.md), the seconds
// left to ready up for the next game (0: none running) and the ports locked in for it (bits, this
// player's included); 0 outside one (ppom.h Local.readySeconds / readyPorts).
constexpr u32 L_READY_SECONDS = 0xF1, L_READY_PORTS = 0xF2;
// Still v13 (it was padding): the launcher's Gecko Codes that are on, one bit each (ppom.h
// Local.codes, CODE_*). A plugin without it ignores the byte.
constexpr u32 L_CODES = 0xF3;
constexpr u8 CODE_NO_SCREEN_SHAKE = 1 << 0, CODE_RED_FLASH_L_CANCEL = 1 << 1, CODE_HOLD_TO_PAUSE = 1 << 2,
             CODE_RESULTS_SCREEN = 1 << 3;
// v12: the shape this machine shows the picture at, width / height (f32, big-endian): 0 = as the
// game draws it (ppom.h Local.aspect).
constexpr u32 L_ASPECT = 0xF4;
// v13: ppom.h RosterMore, the player's All-Star roster entries 16-49 (Gprb::Session::PortExtra's
// bytes from PORT_EXTRA_V9_SIZE on), game-written with the lock-in as L_OWN_EXTRA.
constexpr u32 L_OWN_MORE = 0xF8;
constexpr u32 L_CSS_PICKS = 0x180, CSS_PADS = 8;
// v15, game-written with the lock-in: the alternate-stage buttons above its asl byte (ppom.h
// lockAslHigh; Gprb::Session::AslWord).
constexpr u32 L_LOCK_ASL_HIGH = 0x1A0;
// (still v15) 1: L_ASPECT is Options > Screen > Standard's picture, so a match is drawn as Brawl's
// own 4:3 looks (ppom.h Local.standard).
constexpr u32 L_STANDARD = 0x1A1;
// (still v15) The results screen after an online match (ppom.h Local.results / resultsPorts): game,
// 1 while this player is on it; Dolphin, the other players on theirs (bits).
constexpr u32 L_RESULTS = 0x1A2, L_RESULTS_PORTS = 0x1A3;
using CssPick = std::array<u8, 4>;  // present, CSS id, costume (including alt), slot colour
constexpr u32 PX_V9 = static_cast<u32>(Gprb::Session::PORT_EXTRA_V9_SIZE);
constexpr u32 PX_MORE = static_cast<u32>(Gprb::Session::PORT_EXTRA_SIZE) - PX_V9;
constexpr u32 LocalSize(u16 version)
{
  return version >= 15 ? LOCAL_SIZE :
         version >= 14 ? LOCAL_SIZE_V14 :
         version >= 13 ? LOCAL_SIZE_V13 :
         version >= 12 ? LOCAL_SIZE_V12 :
         version >= 11 ? LOCAL_SIZE_V11 :
         version >= 10 ? LOCAL_SIZE_V10 :
         version >= 9  ? LOCAL_SIZE_V9 :
                         LOCAL_SIZE_V8;
}
constexpr u32 L_SEQ = 0x00, L_STATE = 0x04, L_LOCAL_PORT = 0x05, L_REMOTE_READY = 0x06,
              L_DISCONNECTED = 0x07, L_PEER_NAME = 0x08, L_LOCK = 0x28;
// The player's port values (name tag and controls, ppom.h PortValues), game-written with the
// lock-in.
constexpr u32 L_OWN = 0x40;
// Game: the controller whose START locked in, written with the lock-in: its pad, GameCube ports
// 0-3, Wii Remotes 4-7.
constexpr u32 L_LOCK_PAD = 0x35;
// Game: 1 once it draws DISCONNECTED in the match HUD.
constexpr u32 L_HUD_DISCONNECTED = 0x7C;
// Dolphin: 1 once the session ended the match on a desync (the game shows DESYNC DETECTED), 2 when
// that cancelled the set (Ranked's last desync allowed: the game shows "Game cancelled").
constexpr u32 L_DESYNCED = 0x7D;
// How long the game gets to show DISCONNECTED (it does so on the frame it sees `disconnected`).
constexpr int HUD_WAIT_FRAMES = 30;
// LockIn (game-written): seq u32, ready, cssChar, charKind, costume, stagePick u16, asl, game
constexpr u32 LK_SEQ = 0x00, LK_READY = 0x04, LK_CSS = 0x05, LK_KIND = 0x06, LK_COSTUME = 0x07,
              LK_STAGE = 0x08, LK_ASL = 0x0A, LK_GAME = 0x0B;
// The lock-in's team colour (game-written with the lock-in; 0xFF none).
constexpr u32 L_LOCK_TEAM = 0x34;
// SESSION (the same on every machine of a session; written only outside a match, except the
// gone flags and the elimination order, which are rolled-back match state).
constexpr u32 SESSION_SIZE_V5 = SESSION_MIN_SIZE;
constexpr u32 SESSION_SIZE_V6 = 0x280;
constexpr u32 SESSION_SIZE_V7 = 0x2C0;
constexpr u32 SESSION_SIZE_V9 = 0x420;
constexpr u32 SESSION_SIZE = SESSION_MAX_SIZE;
constexpr u32 S_RULES = 0x220;  // v6: ppom.h Rules
// v6: ppom.h RoomPlay: valid, bestOf, stageChoice, custom, code[8], name[32], setOn, setGame,
// score[2], sides[2], setFlags.
constexpr u32 S_PLAY = 0x240, RP_VALID = 0, RP_BEST_OF = 1, RP_CHOICE = 2, RP_CUSTOM = 3, RP_CODE = 4,
              RP_NAME = 0x0C, RP_NAME_LEN = 32, RP_SET_ON = 0x2C, RP_SET_GAME = 0x2D, RP_SCORE = 0x2E,
              RP_SIDES = 0x30, RP_SET_FLAGS = 0x32, RP_SIDE_SLOTS = 0x33, RP_WINNER = 0x35;
// v10, outside a room too: 1 = every player picks every game's stage at once (Direct's session,
// NetOptions anyone_picks; a room says it with its stage choice instead).
constexpr u32 RP_ANYONE_PICKS = 0x36;
// RoomPlay's stage choice: 0 loser picks (any stage), 1 strike, 2 random, 3 loser picks from the list,
// 4 (v10) anyone picks.
constexpr u8 CHOICE_LOSER_PICKS = 0, CHOICE_STRIKE = 1, CHOICE_RANDOM = 2, CHOICE_LOSER_PICKS_LIST = 3,
             CHOICE_ANYONE_PICKS = 4;
// v7: ppom.h RoomStages: the room's stages as bit masks over stage ids 0-255 (id k: byte k / 8,
// mask 1 << k % 8), the starters and the counterpicks.
constexpr u32 S_STAGES = 0x280, RS_STARTERS = 0, RS_COUNTERPICKS = 0x20, STAGE_MASK_BYTES = 0x20;
static_assert(S_RULES == SESSION_SIZE_V5 && S_RULES + RULES_SIZE == S_PLAY && S_PLAY + 0x40 == SESSION_SIZE_V6);
static_assert(S_STAGES == SESSION_SIZE_V6 && S_STAGES + 2 * STAGE_MASK_BYTES == SESSION_SIZE_V7);
// v9: ppom.h Special: the Special Versus rows and stamina type (MatchRules SpecialBytes), the
// room's MATCH SETUP values (bans, DSR, the strike pattern's turn count and turns, alternate
// stages) and per in-game port the HP a ready room member picked (u16, shown on their panel).
constexpr u32 S_SPECIAL = 0x2C0, SPX_ROWS = 0, SPX_BANS = 0x09, SPX_DSR = 0x0A,
              SPX_STRIKE_COUNT = 0x0B, SPX_STRIKES = 0x0C, SPX_MAX_STRIKES = 16, SPX_ROOM_HP = 0x1C,
              SPX_ALTERNATES = 0x24, SPECIAL_SIZE = 0x40;
// v15 (Special's first reserved byte): SESSION asl's buttons above its byte (ppom.h
// Special.aslHigh; Gprb::Session::AslWord). Not by the byte: SESSION has no room there.
constexpr u32 SPX_ASL_HIGH = 0x25, S_ASL_HIGH = S_SPECIAL + SPX_ASL_HIGH;
// Special's next reserved bytes (0 from a core without them): Brawl's score display and damage
// gauge (MatchRules BrawlRulesBytes; ppom.h Special.scoreDisplay, hideDamage).
constexpr u32 SPX_BRAWL_RULES = 0x26;
// The next: the rules' ledge grab limit (MatchRules::ledge_grab_limit; ppom.h
// Special.ledgeGrabLimit; SESSION_LEDGE_GRAB_LIMIT).
constexpr u32 SPX_LEDGE_GRAB_LIMIT = 0x29;
// The next: Lucario's 999% taunt is off (MatchInfo::no_max_aura; ppom.h Special.noMaxAura).
constexpr u32 SPX_NO_MAX_AURA = 0x2A;
static_assert(0x2C0 + SPX_NO_MAX_AURA == SESSION_NO_MAX_AURA);
// The next: an offline replay's match was framed for a 4:3 screen (ppom.h Special.standardCamera).
constexpr u32 SPX_STANDARD_CAMERA = 0x2B;
static_assert(SPX_BRAWL_RULES + BRAWL_RULES_SIZE <= SPX_LEDGE_GRAB_LIMIT &&
              0x2C0 + SPX_LEDGE_GRAB_LIMIT == SESSION_LEDGE_GRAB_LIMIT);
// v9: ppom.h PortExtra per in-game port (Gprb::Session::PortExtra's first PX_V9 bytes).
constexpr u32 S_EXTRA = 0x300;
// v13: ppom.h RosterMore per in-game port (the rest of Gprb::Session::PortExtra).
constexpr u32 S_MORE = 0x420;
static_assert(SPX_ROWS + SPECIAL_RULES_SIZE <= SPX_BANS && SPX_STRIKES + SPX_MAX_STRIKES == SPX_ROOM_HP &&
              SPX_ROOM_HP + 8 <= SPX_ALTERNATES && SPX_ALTERNATES < SPX_ASL_HIGH &&
              SPX_ASL_HIGH < SPX_BRAWL_RULES && SPX_BRAWL_RULES + BRAWL_RULES_SIZE <= SPECIAL_SIZE);
static_assert(S_SPECIAL == SESSION_SIZE_V7 && S_SPECIAL + SPECIAL_SIZE == S_EXTRA &&
              S_EXTRA + 4 * PX_V9 == SESSION_SIZE_V9 && S_MORE == SESSION_SIZE_V9 &&
              S_MORE + 4 * PX_MORE == SESSION_SIZE);
static_assert(PX_V9 == Gprb::PeerData::PX_V9_SIZE &&
              PX_V9 + PX_MORE == Gprb::PeerData::PX_ROSTER + Gprb::PeerData::ROSTER_MAX * Gprb::PeerData::PX_ENTRY);
constexpr u32 SessionSize(u16 version)
{
  return version >= 13 ? SESSION_SIZE :
         version >= 9  ? SESSION_SIZE_V9 :
         version >= 7 ? SESSION_SIZE_V7 :
         version >= 6 ? SESSION_SIZE_V6 :
                        SESSION_SIZE_V5;
}
constexpr u32 S_SEQ = 0x00, S_STATE = 0x04, S_MODE = 0x05, S_GAME = 0x06, S_LAST_WINNER = 0x07,
              S_STAGE = 0x08, S_ASL = 0x0A, S_NUM_PLAYERS = 0x0B, S_PLAYERS = 0x0C,
              S_TEAMS = 0x210, S_SETUP_ERROR = 0x211;
constexpr u32 SP_SIZE = 0x80, SP_PRESENT = 0, SP_KIND = 1, SP_COSTUME = 2, SP_TEAM = 3,
              SP_NAME = 4, SP_CODE = 0x24, SP_PICKS_STAGE = 0x36, SP_PORT_VALUES = 0x40;
// v5, rooms (docs/rooms-game-interface.md). LOCAL: the game's screen, the launcher-join counter,
// the room phase. SESSION: the room's flags, code, host, status and mode; per player its slot bits,
// colour, and the character and costume of its lock-in while ready.
constexpr u32 L_SCREEN = 0x36, L_ROOM_JOIN = 0x37, L_ROOM = 0x38;
// The launcher's Direct invite (still v5: bytes reserved in v5's LOCAL; a plugin without it
// ignores them): the counter Dolphin bumps on an accepted one and the other player's connect
// code as its letters (ASCII, upper case, NUL-padded) and its number (u16, 1-9999).
constexpr u32 L_DIRECT_JOIN = 0x39, L_DIRECT_PREFIX = 0x3A, L_DIRECT_NUMBER = 0x3E;
constexpr u32 DIRECT_PREFIX_LEN = 4;
// The launcher's create (still v5, a reserved byte): bumped when Dolphin accepted one and sent
// room-create; the game goes to the room CSS as WITH FRIENDS > Create Room, without a create.
constexpr u32 L_ROOM_CREATE = 0x7E;
// This player left a 3-4 player match with the pause screen's quit and its session ended (the
// last reserved byte): the game ends its match without DISCONNECTED.
constexpr u32 L_QUIT_LEFT = 0x7F;
constexpr u32 S_ROOM_FLAGS = 0x213, S_ROOM_CODE = 0x214, S_ROOM_HOST = 0x218, S_ROOM_STATUS = 0x219,
              S_ROOM_MODE = 0x21A;
constexpr u32 SP_ROOM_SLOT = 0x38, SP_ROOM_TEAM = 0x39, SP_ROOM_CHAR = 0x3A, SP_ROOM_COSTUME = 0x3B;
// The stock count the player picked on their panel (the rules' stock control), shown with their
// lock-in as SP_ROOM_CHAR is (0 none; still v8, a padding byte after restoreStocks).
constexpr u32 SP_ROOM_STOCKS = 0x3D;
// The games the player won in the room since they joined it (room-state `wins`, bug report #196),
// with those of the room's game this machine plays or just played that mm has not added yet; up to
// 255 (still v14, a padding byte after roomStocks).
constexpr u32 SP_ROOM_WINS = 0x3E;
// SLOT_WATCHING (2026-10-19): the player watches the room's game from the room CSS (room-state
// `watching`): the next game does not wait for them.
// SLOT_PAIR_ROOM (2026-11-03): a 2v2 party's player whose game plays the pair room
// (docs/design/2v2.md, "The pair room"): its partner waits for it on the CSS, not in the room alone.
constexpr u8 SLOT_PAIR_ROOM = 0x80;
constexpr u8 SLOT_OPEN = 1, SLOT_TAKEN = 2, SLOT_READY = 4, SLOT_HOST = 8, SLOT_IN_GAME = 0x10,
             SLOT_SITTING_OUT = 0x20, SLOT_WATCHING = 0x40;
constexpr u8 SCREEN_ROOM_CSS = static_cast<u8>(Rooms::Screen::Room);
// RF_WATCH (2026-10-19): SESSION holds a room game this player watches from the room CSS
// (Online/RoomWatch.h); the room CSS leaves for its match once it is SS_MATCH_READY.
// RF_TEAM_COLORS (2026-10-21): with RF_TEAMS, P+'s plain team battle (the teams' costumes); without
// it the rainbow team battle (any costume, a team glow).
// RF_TWOS (2026-11-02): the room is the player's 2v2 party (room-state kind "twos",
// docs/design/2v2.md): the 2V2 character select's two panels; ROOM_STATUS 3 while it searches.
// RF_FRIENDS (2026-11-14): without RF_PUBLIC, a friends-only room (docs/design/friends.md): the
// host's button says FRIENDS. With RF_PUBLIC (2026-12-17): invite only (docs/design/rooms.md §1.5,
// room-state `invite`): the button says INVITE and the game shows no room code.
// RF_RANDOM_TEAMS (2026-11-30): with RF_TEAMS, RANDOM: teams mm deals, in the rainbow team battle or,
// with RF_TEAM_COLORS (2026-12-01), in the teams' costumes; the host's button says RANDOM.
constexpr u8 RF_IN = 1, RF_PUBLIC = 2, RF_TEAMS = 4, RF_WATCH = 8, RF_TEAM_COLORS = 0x10, RF_TWOS = 0x20,
             RF_FRIENDS = 0x40, RF_RANDOM_TEAMS = 0x80;
// The 2v2 queue's mode (Matchmaking::Mode::Twos; ppom.h MODE_TWOS).
constexpr u8 MODE_TWOS = 5;
// SESSION's mode while a 2v2 party's pair room is the session (Client::TickPairRoom; ppom.h
// MODE_PAIR, docs/design/2v2.md "The pair room"): its match is the two partners in the waiting
// room.
constexpr u8 MODE_PAIR = 6;
// An offline match's replay (ppom.h MODE_OFFLINE): the plugin sets its match up and leaves it alone.
constexpr u8 MODE_OFFLINE = 7;
// S_TEAMS: 0 a free-for-all; a team battle: 1 as recorded before 2026-10-21 (the players' own
// costumes, no glow), 2 P+'s rainbow team battle (the players' own costumes and the team glow),
// 3 its plain one (every player in their team's costume).
constexpr u8 TEAMS_LEGACY = 1, TEAMS_RAINBOW = 2, TEAMS_COLORS = 3;
static_assert(L_ROOM_CREATE == L_DESYNCED + 1 && L_QUIT_LEFT == L_ROOM_CREATE + 1 &&
              L_QUIT_LEFT < LOCAL_SIZE_V8 && L_OWN_EXTRA == LOCAL_SIZE_V8 &&
              L_OWN_EXTRA + PX_V9 == LOCAL_SIZE_V9 &&
              L_OWN_CURSOR == LOCAL_SIZE_V9 && L_CURSORS == L_OWN_CURSOR + CURSOR_SIZE &&
              L_CURSORS + 4 * CURSOR_SIZE == LOCAL_SIZE_V10 && L_POTATO == LOCAL_SIZE_V10 &&
              L_POTATO + 4 == LOCAL_SIZE_V11 && L_ASPECT == LOCAL_SIZE_V11 &&
              L_ASPECT + 4 == LOCAL_SIZE_V12 && L_OWN_MORE == LOCAL_SIZE_V12 &&
              L_OWN_MORE + PX_MORE == LOCAL_SIZE_V13 && L_CSS_PICKS == LOCAL_SIZE_V13 &&
              L_CSS_PICKS + CSS_PADS * sizeof(CssPick) == LOCAL_SIZE_V14 &&
              L_LOCK_ASL_HIGH == LOCAL_SIZE_V14 && L_LOCK_ASL_HIGH + 4 == LOCAL_SIZE);
static_assert(L_ROOM < L_DIRECT_JOIN && L_DIRECT_NUMBER + 2 == L_OWN &&
              L_DIRECT_PREFIX + DIRECT_PREFIX_LEN == L_DIRECT_NUMBER);
static_assert(L_ROOM < L_OWN && S_ROOM_MODE < SESSION_SIZE && SP_ROOM_COSTUME < SP_PORT_VALUES &&
              SESSION_PLAYER_OUT < SP_ROOM_SLOT && S_ROOM_FLAGS == S_SETUP_ERROR + 2);
static_assert(SESSION_GONE + 4 <= S_TEAMS && SESSION_PLAYER_OUT == SP_PICKS_STAGE + 1);
constexpr int SESSION_PLAYERS = 4;

constexpr u8 CMD_GET_MATCH_STATE = 0xB3;
constexpr u8 CMD_FIND_OPPONENT = 0xB4;
constexpr u8 CMD_GET_ONLINE_STATUS = 0xB9;
constexpr u8 CMD_CLEANUP_CONNECTION = 0xBA;
constexpr u8 CMD_FETCH_CODE_SUGGESTION = 0xBE;
constexpr u8 CMD_GET_RANK = 0xE3;
constexpr u8 CMD_GP_COMPLETE_STEP = 0xC0;
constexpr u8 CMD_GP_FETCH_STEP = 0xC1;
constexpr u8 CMD_ROOM = 0xD0;
// v6: the Ruleset line's list (ppom.h RulesetList): state, count, serial u16, then per ruleset its
// code (8, NUL padded) and name (24, NUL ended).
constexpr u8 CMD_RULESETS = 0xD1;
// v9: the Special Versus box's models for the room's rules menu (Online/SpecialAssets.h): the game
// asks with its buffer {addr u32, capacity u32, nonce u32}, whose first 8 bytes it set to "SPBX"
// and the nonce; Dolphin answers {state, pad[3], size u32} and, once the bundle is ready and fits,
// copies it into the buffer first, only while those 8 bytes are still there (a buffer the game
// freed in between is never written).
constexpr u8 CMD_SPECIAL_ASSETS = 0xD2;
// The rules menu's archive for a character select that has none (SpecialAssets::MenuArchive):
// SpecialAssetsRequest, answered as CMD_SPECIAL_ASSETS ({state, written, pad[2], size}); a buffer
// smaller than the archive is not written, and the size tells the game what to allocate.
constexpr u8 CMD_MENU_ARCHIVE = 0xD3;
// The games an Unranked / Ranked search plays (Online/SearchGames.h; docs/design/game-switch.md
// §4.6), for the character select's games line and button. Request {action u8}: 0 ask, 1 this game
// only, 2 the list's games. Answered {count u8 (the list's games, the running one included), only
// u8, pad[2], own name[SG_NAME] (UTF-8, NUL ended), names[SG_NAMES] (all of them, ", " between)}.
// A Dolphin before it answers STATUS_UNSUPPORTED: the game shows no list.
constexpr u8 CMD_SEARCH_GAMES = 0xD4;
constexpr u32 SG_OWN = 4, SG_NAME = 32, SG_NAMES_AT = SG_OWN + SG_NAME, SG_NAMES = 200;
constexpr u32 RL_ENTRIES = 4, RL_ENTRY = 32, RL_CODE = 0, RL_NAME = 8, RL_NAME_LEN = 24;
// RoomRequest payload: op, arg, arg2, pad, code u16[9]. RoomStatus: phase, error, localPort, pad,
// serial u32, text u16[64].
constexpr u32 RR_CODE = 4, RS_SERIAL = 4, RS_TEXT = 8, RS_TEXT_LEN = 64;
// v6: RoomRulesRequest (op 8): op, pad[3], Rules.
constexpr u32 RR_RULES = 4;
// v7, ppom.h RoomStagesRequest: op, choice (0 any stage / 3 from the list / 0xFF as it is), pad[2],
// then the starters and the counterpicks as RoomStages' 32-byte masks.
constexpr u32 RSQ_CHOICE = 1, RSQ_STARTERS = 4, RSQ_COUNTERPICKS = 0x24;

constexpr u8 STATUS_OK = 0;
constexpr u8 STATUS_UNSUPPORTED = 0xFF;

constexpr int CODE_LEN = 9, NAME_LEN = 16, ERROR_LEN = 120;

// FindOpponent request payload: mode, lockedChar, costume, team, code u16[9]
constexpr u32 FO_CODE = 4;
// MatchState response payload
constexpr u32 MS_PEER_NAME = 4, MS_PEER_CODE = 0x24, MS_ERROR = 0x38;
// OnlineStatus response payload (OS_LAST_TAG: still v5, after v5's fields; a plugin without it
// ignores it)
constexpr u32 OS_NAME = 2, OS_CODE = 0x22, OS_LAST_TAG = 0x34;
// A name tag's characters (ppom.h TAG_CHARS); PortValues: flags, rumble, tag u16[5]
constexpr int TAG_CHARS = 5;
constexpr u32 PV_TAG_NAME = 2;
// PortValues' stock count picked on the STOCKS box (stock control; 0 none; still v8, was padding)
constexpr u32 PV_STOCKS = 0x39;
// PortValues.controller: PV_WII when the player locked in with a Wii Remote (alone, Nunchuk or
// Classic Controller); every machine's match setup then gives their port that controller.
constexpr u32 PV_CONTROLLER = 0x3B;
constexpr u8 PV_WII = 0x01;
// CodeSuggestionRequest payload: mode, scroll, inputLen, pad, index u32, input u16[9]
constexpr u32 CSQ_INDEX = 4, CSQ_INPUT = 8;
// CodeSuggestion response payload: found, len, pad[2], index u32, code u16[9]
constexpr u32 CS_INDEX = 4, CS_CODE = 8;
// RankInfo response payload: state, hasChange, rank (the badge), pad, rating f32, setsPlayed u32, change f32
constexpr u32 RK_RATING = 4, RK_SETS = 8, RK_CHANGE = 12;
// GameStep response payload: active, type, myTurn, count, toSss, mayLock, nKinds, seconds,
// kinds[40], text u16[64]
constexpr u32 GS_KINDS = 8, GS_MAX_KINDS = 40, GS_TEXT = 0x30, GS_TEXT_LEN = 64, GS_TIME_UP = 0xB0;
// ... then the stage select players' badges (ppom.h GameStep pvBadge, by entry: User.h RankBadge,
// 0 none) and the ports whose name the HUD shows as "[Hidden]" (hiddenNames, bit n = in-game port
// n; Ranked's Blind). Card 2177; padding before it, so an older Dolphin sends zeros.
constexpr u32 GS_PREVIEW_BADGES = 0xB1, GS_HIDDEN_NAMES = 0xB3;
// ... then the stage select players of a 1v1 set (ppom.h GameStep pvCount / pvPort / pv): the
// count at 0xB4, each entry's in-game port + 1 at 0xB5 (0: the entry's index, an older Dolphin),
// and per player {present, charKind, costume, local, name u16[16]} from 0xB8.
constexpr u32 GS_PREVIEW = 0xB4, GS_PREVIEW_PORTS = 0xB5, GS_PREVIEW_PLAYERS = 2,
              GS_PREVIEW_SIZE = 0x24;
// ... then the stage select's page (ppom.h GameStep nPage / page): its count at 0x100, then
// u8[39] (srStageKind) from 0x104.
constexpr u32 GS_PAGE = 0x100, GS_PAGE_STAGES = 0x104;
constexpr size_t GS_MAX_PAGE = 39;  // P+'s most stages on a page
// ... then Ranked's ping check (ppom.h GameStep pingMs / pingMine / pingPeer): the set's round
// trip (u16), this player's answer and the other's (GameSetup::PingAnswer).
constexpr u32 GS_PING = 0x12C;
static_assert(GS_PAGE == GS_PREVIEW + 4 + GS_PREVIEW_PLAYERS * GS_PREVIEW_SIZE);
static_assert(GS_PAGE_STAGES + GS_MAX_PAGE <= GS_PING);
static_assert(GS_PING + 4 <= RESP_PAYLOAD);
constexpr u8 MODE_TEAMS = 3;

// The game's OSModuleInfo list (first, last).
constexpr u32 OS_MODULE_LIST_HEAD = 0x800030C8;
constexpr int LOCATE_RETRY_FRAMES = 30;

// ---- State. The CPU thread owns everything except what Status() reads under s_mutex. ----
std::atomic<bool> s_enabled{true};
std::atomic<bool> s_hand_off{true};

struct Located
{
  u32 block = 0;
  u32 mailbox = 0;
  u32 local = 0;
  u32 session = 0;
  u32 module = 0;
  u16 version = 0;
  u32 build = 0;  // BUILD, 0 when the plugin has none
  u32 build_size = 0;
  u32 layout = 0;  // LAYOUT, 0 when the plugin has none
  u32 layout_size = 0;
  u32 skins = 0;  // SKINS, 0 when the plugin has none
  u32 skins_size = 0;
};

std::mutex s_mutex;
std::optional<Located> s_located;
// CPU thread: BUILD's counter as last taken (0: the game's list is not in use).
u32 s_build_seq = 0;
u32 s_banned_serial = 0;  // GameBuild's banned kinds serial last written into the plugin's BUILD
u32 s_layout_serial = 0;  // GameBuild's layout serial last written into the plugin's LAYOUT
u32 s_skins_serial = ~0u;  // Online::Skins' serial last written into the plugin's SKINS map
u64 s_frames = 0;
u64 s_locate_attempts = 0;
int s_locate_wait = 0;
u64 s_requests = 0;
u64 s_responses = 0;
u64 s_lost = 0;
u64 s_deferred_frames = 0;  // frames a response waited for the game to take the previous one
std::map<u8, u64> s_by_cmd;
picojson::object s_last_request;
picojson::object s_last_response;
bool s_netplay_paused = false;
// Session blocks (CPU thread).
u8 s_search_mode = 0;
// 2v2 (docs/design/2v2.md): the search the game starts after its group broke up (a GET_MATCH_STATE
// answered with the group's end, `Search`) goes first in the queue, with the players this one
// could not connect to; taken by that FIND_OPPONENT if it comes within TWOS_REQUEUE_WINDOW.
struct TwosRequeue
{
  std::chrono::steady_clock::time_point at;
  std::vector<std::string> avoid;
  std::string after;
};
std::optional<TwosRequeue> s_twos_requeue;
constexpr auto TWOS_REQUEUE_WINDOW = std::chrono::seconds(30);
// Ranked: the search the game starts by itself after a set ended in its ping check
// (GameSetup::TakePingCheckEnd), taken by that FIND_OPPONENT within TWOS_REQUEUE_WINDOW: that
// opponent is kept apart from this player for a while (mm), as 2v2's `avoid`.
std::optional<TwosRequeue> s_ranked_requeue;
std::vector<u8> s_session_written;
std::vector<u8> s_local_written;
u32 s_session_seq = 0;
u32 s_local_seq = 0;
u32 s_lock_seq = 0;
picojson::object s_lock_seen;
u8 s_last_lock_kind = 0xFF;   // the character of the last lock-in (LastLockKind), 0xFF none
// The running session's players' names by in-game port, as SESSION orders them: Ranked's stage
// select players (GameStepResponse).
std::array<std::string, 4> s_port_names;
// ... and as this player sees them (Ranked's Ranked Opponent, Ranked::OpponentView): the stage
// select's badges by in-game port (0 none) and the ports whose name the HUD hides (bits).
std::array<u8, 4> s_port_badges{};
u8 s_hidden_ports = 0;
bool s_was_disconnected = false;
// Rooms: this player's colour in the room (kept for a room game whose connection to mm dropped).
u8 s_room_team = 0xFF;
bool s_was_in_match = false;
// A 2v2 party's pair room: SESSION had its match set up, so the game may be in it (until it is back
// on the menus). Once its session is gone the game ends that match itself (LOCAL quitLeft).
bool s_pair_game = false;
// A 2v2 game that SESSION has set up and whose match has not started: the game loads it once it has
// left the CSS, and a group that ends then (a player left) leaves it a match of four with no session.
// The game leaves that match as it comes up (LOCAL quitLeft), and only then hears of the group's end
// (GET_MATCH_STATE), as after a match the group ended in.
bool s_twos_loading = false;
bool s_twos_left = false;  // ... and the game is in that match now, leaving it
// Frames left for the game to show DISCONNECTED itself before the OSD stands in (-1: none).
int s_hud_wait = -1;
std::atomic<u64> s_osd_disconnects{0};

bool IsRam(const Core::CPUThreadGuard& guard, u32 addr, u32 size = 4)
{
  return PowerPC::MMU::HostIsRAMAddress(guard, addr) &&
         PowerPC::MMU::HostIsRAMAddress(guard, addr + size - 1);
}

u32 R32(const Core::CPUThreadGuard& guard, u32 addr)
{
  return PowerPC::MMU::HostRead<u32>(guard, addr);
}
u16 R16(const Core::CPUThreadGuard& guard, u32 addr)
{
  return PowerPC::MMU::HostRead<u16>(guard, addr);
}
u8 R8(const Core::CPUThreadGuard& guard, u32 addr)
{
  return PowerPC::MMU::HostRead<u8>(guard, addr);
}

// The path the game loads its files from: the File Patch Code's (P+ and its mods keep it at
// 0x80406920: "/Project+/", "/Cobalt/./").
std::string GamePath(const Core::CPUThreadGuard& guard)
{
  std::string path;
  for (u32 i = 0; i < FILE_PATCH_PATH_MAX && IsRam(guard, FILE_PATCH_PATH + i, 1); ++i)
  {
    const u8 ch = R8(guard, FILE_PATCH_PATH + i);
    if (ch == 0)
      break;
    path += static_cast<char>(ch);
  }
  return path;
}
void W32(const Core::CPUThreadGuard& guard, u32 v, u32 addr)
{
  PowerPC::MMU::HostWrite<u32>(guard, v, addr);
}

// Text: the game uses UTF-16BE. Names come as UTF-8 (BMP only; anything else becomes '?').
std::vector<u16> ToUtf16(const std::string& s, size_t max_units)
{
  std::vector<u16> out;
  for (size_t i = 0; i < s.size() && out.size() + 1 < max_units;)
  {
    const u8 c = static_cast<u8>(s[i]);
    u32 cp = '?';
    size_t n = 1;
    if (c < 0x80)
      cp = c;
    else if ((c & 0xE0) == 0xC0 && i + 1 < s.size())
      cp = ((c & 0x1F) << 6) | (s[i + 1] & 0x3F), n = 2;
    else if ((c & 0xF0) == 0xE0 && i + 2 < s.size())
      cp = ((c & 0x0F) << 12) | ((s[i + 1] & 0x3F) << 6) | (s[i + 2] & 0x3F), n = 3;
    else if ((c & 0xF8) == 0xF0)
      n = 4;
    out.push_back(cp > 0xFFFF ? u16('?') : static_cast<u16>(cp));
    i += n;
  }
  return out;
}

// A ruleset's name for the game's byte fields (RoomPlay, RulesetList): UTF-8, as the game prints
// it (the server allows printable ASCII, Hiragana and Katakana, which the game's font has), with no
// control or bidi characters, at most max_bytes - 1 bytes and no character cut off.
void WriteUtf8Name(u8* out, const std::string& s, size_t max_bytes)
{
  size_t o = 0;
  for (u16 c : ToUtf16(s, max_bytes))
  {
    if (c < 0x20 || c == 0x7F || (c >= 0x80 && c < 0xA0) || (c >= 0xD800 && c < 0xE000) ||
        (c >= 0x202A && c <= 0x202E) || (c >= 0x2066 && c <= 0x2069) || c == 0xFEFF)
    {
      c = '?';
    }
    const size_t n = c < 0x80 ? 1 : c < 0x800 ? 2 : 3;
    if (o + n >= max_bytes)
      break;
    if (n == 1)
    {
      out[o] = static_cast<u8>(c);
    }
    else if (n == 2)
    {
      out[o] = static_cast<u8>(0xC0 | (c >> 6));
      out[o + 1] = static_cast<u8>(0x80 | (c & 0x3F));
    }
    else
    {
      out[o] = static_cast<u8>(0xE0 | (c >> 12));
      out[o + 1] = static_cast<u8>(0x80 | ((c >> 6) & 0x3F));
      out[o + 2] = static_cast<u8>(0x80 | (c & 0x3F));
    }
    o += n;
  }
  for (; o < max_bytes; ++o)
    out[o] = 0;
}

void WriteU16Text(std::vector<u8>& buf, u32 off, const std::string& s, size_t max_units)
{
  const auto units = ToUtf16(s, max_units);
  for (size_t k = 0; k < units.size(); ++k)
  {
    buf[off + 2 * k] = static_cast<u8>(units[k] >> 8);
    buf[off + 2 * k + 1] = static_cast<u8>(units[k]);
  }
}

// A typed connect code: ASCII, full-width forms (what Brawl's keypad produces) or Slippi's
// full-width number sign, all to upper-case ASCII.
std::string ReadCode(const Core::CPUThreadGuard& guard, u32 addr)
{
  std::string code;
  for (int i = 0; i < CODE_LEN; ++i)
  {
    u16 c = R16(guard, addr + 2 * i);
    if (c == 0)
      break;
    if (c >= 0xFF01 && c <= 0xFF5E)
      c = static_cast<u16>(c - 0xFF01 + 0x21);
    if (c >= 'a' && c <= 'z')
      c = static_cast<u16>(c - 'a' + 'A');
    code.push_back(c < 0x80 ? static_cast<char>(c) : '?');
  }
  return code;
}

// The name tag of the player's last lock-in, kept for the next boot in Online/last-tag.json
// ({"tag": "<name>"}, "" for none). GET_ONLINE_STATUS gives it to the game, which picks that tag
// on the online CSS until the player picks one there. Tags are the Brawl save's, not the
// account's, so there is one file for every account.
std::optional<std::u16string> s_last_tag;  // loaded on first use

std::string LastTagPath()
{
  return File::GetUserPath(D_ONLINE_IDX) + "last-tag.json";
}

const std::u16string& LastTag()
{
  if (s_last_tag)
    return *s_last_tag;
  s_last_tag.emplace();
  std::string contents;
  picojson::value root;
  if (File::ReadFileToString(LastTagPath(), contents) &&
      picojson::parse(root, contents).empty() && root.is<picojson::object>())
  {
    const auto& o = root.get<picojson::object>();
    if (const auto it = o.find("tag"); it != o.end() && it->second.is<std::string>())
      *s_last_tag = UTF8ToUTF16(it->second.get<std::string>()).substr(0, TAG_CHARS);
  }
  return *s_last_tag;
}

void SetLastTag(const std::u16string& tag)
{
  if (LastTag() == tag)
    return;
  s_last_tag = tag;
  picojson::object o;
  o["tag"] = picojson::value(UTF16ToUTF8(tag));
  const std::string path = LastTagPath();
  File::CreateFullPath(path);
  if (!File::WriteStringToFile(path, picojson::value(o).serialize()))
    ERROR_LOG_FMT(NETPLAY, "Online: unable to write {}", path);
}

// Each controller has its own file so simultaneous instances using different pads can save
// independently. Only the local CSS writes these records, even when a room shows other players.
// A CSS id is a slot of the build's own table, and the mods' slots from 0x40 are their own
// characters (REX's 0x73 is not Cobalt's), so each game folder on the card has its own files:
// P+ (and a game of no folder) the first ones, Online/css-picks/<pad>.ini, any other game
// Online/css-picks/<folder>/<pad>.ini (bug report #531: the P+ pick came back on every Cobalt CSS).
std::optional<std::array<CssPick, CSS_PADS>> s_css_picks;
std::string s_css_picks_dir;  // the folder of the files s_css_picks was read from

std::string CssPickDir()
{
  const std::string key = GameBuild::Key();
  const std::string folder = key.substr(0, key.find(':'));
  std::string dir = File::GetUserPath(D_ONLINE_IDX) + "css-picks/";
  if (folder.empty() || folder == "Project+")
    return dir;
  for (const char c : folder)
  {
    const bool plain = (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') ||
                       c == '+' || c == '-' || c == '.' || c == '_' || c == ' ';
    dir += plain ? c : '_';
  }
  return dir + "/";
}

std::string CssPickPath(const std::string& dir, size_t pad)
{
  return dir + fmt::format("{}.ini", pad + 1);
}

bool ValidCssPick(u32 css, u32 costume, u32 slot_colour)
{
  return css <= Gprb::PeerData::MAX_CSS_ID && css != 0x28 &&
         Gprb::PeerData::ValidCostume(costume) && slot_colour <= Gprb::PeerData::MAX_SLOT_COLOUR;
}

void SyncCssPicks(std::vector<u8>& local)
{
  const std::string dir = CssPickDir();
  // Read once a game (a boot, or another game's folder): its files decide LOCAL's picks, so a
  // pick the game holds from before (another game's, a kept snapshot's) is not saved as this one's.
  const bool loaded = !s_css_picks || s_css_picks_dir != dir;
  if (loaded)
  {
    auto& picks = s_css_picks.emplace();
    s_css_picks_dir = dir;
    for (size_t pad = 0; pad < picks.size(); ++pad)
    {
      Common::IniFile ini;
      if (!ini.Load(CssPickPath(dir, pad)))
        continue;
      const auto* section = ini.GetSection("Selection");
      u32 css, costume, colour;
      if (section && section->Get("Character", &css) && section->Get("Costume", &costume) &&
          section->Get("SlotColour", &colour) && ValidCssPick(css, costume, colour))
        picks[pad] = {1, static_cast<u8>(css), static_cast<u8>(costume), static_cast<u8>(colour)};
    }
  }
  for (size_t pad = 0; pad < CSS_PADS; ++pad)
  {
    auto it = local.begin() + L_CSS_PICKS + pad * sizeof(CssPick);
    CssPick& last = (*s_css_picks)[pad];
    if (std::equal(last.begin(), last.end(), it))
      continue;
    if (loaded || it[0] != 1 || !ValidCssPick(it[1], it[2], it[3]))
    {
      std::copy(last.begin(), last.end(), it);
      // WriteBlock compares against its last output. The guest may have lost that value since.
      s_local_written.clear();
      continue;
    }
    std::copy_n(it, last.size(), last.begin());
    Common::IniFile ini;
    auto* section = ini.GetOrCreateSection("Selection");
    section->Set("Character", unsigned(last[1]));
    section->Set("Costume", unsigned(last[2]));
    section->Set("SlotColour", unsigned(last[3]));
    const std::string path = CssPickPath(dir, pad);
    File::CreateFullPath(path);
    if (!ini.Save(path))
      ERROR_LOG_FMT(NETPLAY, "Online: unable to save character selection to {}", path);
  }
}

std::optional<Located> Locate(const Core::CPUThreadGuard& guard)
{
  if (!IsRam(guard, OS_MODULE_LIST_HEAD))
    return std::nullopt;
  u32 module = R32(guard, OS_MODULE_LIST_HEAD);
  for (int n = 0; module != 0 && n < 64; ++n)
  {
    if (!IsRam(guard, module, 0x40))
      return std::nullopt;
    const u32 next = R32(guard, module + 0x04);
    if (R32(guard, module) == PPOM_MODULE_ID)
    {
      const u32 num_sections = R32(guard, module + 0x0C);
      const u32 sections = R32(guard, module + 0x10);
      if (num_sections == 0 || num_sections > 32 || !IsRam(guard, sections, num_sections * 8))
        return std::nullopt;
      for (u32 s = 0; s < num_sections; ++s)
      {
        const u32 offset = R32(guard, sections + 8 * s);
        const u32 size = R32(guard, sections + 8 * s + 4);
        // Linked modules hold absolute section addresses; bit 0 marks executable sections.
        if (offset == 0 || (offset & 1) || size < HEADER_SIZE + MAILBOX_SIZE ||
            !IsRam(guard, offset, size))
        {
          continue;
        }
        for (u32 a = offset; a + HEADER_SIZE <= offset + size; a += 4)
        {
          const u16 version = R16(guard, a + H_VERSION);
          if (R32(guard, a) != MAGIC || version < MIN_VERSION || version > VERSION)
            continue;
          const u32 block_size = R16(guard, a + H_SIZE);
          const u32 mb_off = R16(guard, a + H_MAILBOX_OFF);
          const u32 mb_size = R16(guard, a + H_MAILBOX_SIZE);
          const u32 se_off = R16(guard, a + H_SESSION_OFF);
          const u32 se_size = R16(guard, a + H_SESSION_SIZE);
          const u32 lo_off = R16(guard, a + H_LOCAL_OFF);
          const u32 lo_size = R16(guard, a + H_LOCAL_SIZE);
          // The mailbox and LOCAL are contiguous: one range excluded from rollback.
          if (mb_off < HEADER_SIZE || mb_size != MAILBOX_SIZE || lo_off != mb_off + mb_size ||
              lo_size != LocalSize(version) || se_size != SessionSize(version) || se_off < HEADER_SIZE ||
              se_off + se_size > block_size || lo_off + lo_size > block_size ||
              a + block_size > offset + size)
          {
            continue;
          }
          // BUILD, if the plugin has it: inside the block, after the header.
          const u32 bu_off = R16(guard, a + H_BUILD_OFF);
          const u32 bu_size = R16(guard, a + H_BUILD_SIZE);
          const bool has_build = bu_off >= HEADER_SIZE && bu_size >= BUILD_MIN_SIZE &&
                                 bu_off + bu_size <= block_size;
          // LAYOUT, likewise.
          const u32 la_off = R16(guard, a + H_LAYOUT_OFF);
          const u32 la_size = R16(guard, a + H_LAYOUT_SIZE);
          const bool has_layout = la_off >= HEADER_SIZE && la_size >= LAYOUT_MIN_SIZE &&
                                  la_off + la_size <= block_size;
          // SKINS, likewise.
          const u32 sk_off = R16(guard, a + H_SKINS_OFF);
          const u32 sk_size = R16(guard, a + H_SKINS_SIZE);
          const bool has_skins = sk_off >= HEADER_SIZE && sk_size >= SKINS_SIZE &&
                                 sk_off + sk_size <= block_size;
          return Located{a, a + mb_off, a + lo_off, a + se_off, module, version,
                         has_build ? a + bu_off : 0, has_build ? bu_size : 0,
                         has_layout ? a + la_off : 0, has_layout ? la_size : 0,
                         has_skins ? a + sk_off : 0, has_skins ? sk_size : 0};
        }
      }
      return std::nullopt;
    }
    module = next;
  }
  return std::nullopt;
}

struct Response
{
  u8 cmd = 0;
  u8 status = STATUS_OK;
  std::vector<u8> payload = std::vector<u8>(RESP_PAYLOAD, 0);
  std::string summary;
};

void WriteResponse(const Core::CPUThreadGuard& guard, u32 mailbox, u32 seq, const Response& r)
{
  const u32 resp = mailbox + MB_RESP;
  for (u32 i = 0; i < RESP_PAYLOAD; i += 4)
  {
    const u32 v = (u32(r.payload[i]) << 24) | (u32(r.payload[i + 1]) << 16) |
                  (u32(r.payload[i + 2]) << 8) | u32(r.payload[i + 3]);
    W32(guard, v, resp + RESP_PAYLOAD_OFF + i);
  }
  W32(guard, seq, resp);
  W32(guard, (u32(r.cmd) << 24) | (u32(r.status) << 16), resp + 4);
  // Published last: the game acts on a response once respCount changes.
  W32(guard, R32(guard, mailbox + MB_RESP_COUNT) + 1, mailbox + MB_RESP_COUNT);
}

u8 SessionPhase(const Client::MatchState& ms)
{
  // 0 none, 1 connecting, 2 transferring, 3 plugged (ppom.h MatchState.sessionPhase)
  if (ms.handoff != "started")
    return 0;
  const std::string& p = ms.session.phase;
  if (p == "running" || p == "held")
    return 3;
  if (p == "error" || p == "ended" || p.empty())
    return 0;
  return 1;
}

Response MatchStateResponse(const Client::MatchState& ms, bool just_started)
{
  Response r;
  r.cmd = CMD_GET_MATCH_STATE;
  Matchmaking::State state = ms.state;
  // The game counts a fresh search as running from the moment it asked.
  if (just_started && state == Matchmaking::State::Idle)
    state = Matchmaking::State::Initializing;
  // Connected, but the session did not start (dolphin.log: "session start failed", e.g. a
  // missing Sys/Rollback file): the CSS would sit at "Press START to lock in" with nothing to
  // lock into. Rooms end their game for it (Rooms.cpp); Direct, Unranked and Ranked show it here.
  std::string error = ms.error;
  if (state == Matchmaking::State::ConnectionSuccess && ms.handoff == "failed")
  {
    state = Matchmaking::State::ErrorEncountered;
    error = "Could not start the game. Restart the launcher and try again.";
  }
  r.payload[0] = static_cast<u8>(state);
  std::string peer_name, peer_code;
  if (ms.match)
  {
    r.payload[1] = ms.match->is_host ? 1 : 2;
    for (const auto& p : ms.match->players)
    {
      if (!p.is_local)
      {
        peer_name = Ranked::ShownName(*ms.match, p);
        peer_code = Ranked::NameHidden(*ms.match, p) ? std::string() : p.connect_code;
        break;
      }
    }
  }
  r.payload[2] = SessionPhase(ms);
  r.payload[3] = 0;
  WriteU16Text(r.payload, MS_PEER_NAME, peer_name, NAME_LEN);
  WriteU16Text(r.payload, MS_PEER_CODE, peer_code, CODE_LEN);
  if (state == Matchmaking::State::ErrorEncountered)
    WriteU16Text(r.payload, MS_ERROR, error, ERROR_LEN);
  r.summary = fmt::format("GET_MATCH_STATE mmState={} ({}) peer='{}' '{}'{}", u8(state),
                          Matchmaking::StateName(state), peer_name, peer_code,
                          state == Matchmaking::State::ErrorEncountered ?
                              fmt::format(" error='{}'", error) :
                              std::string());
  return r;
}

Response OnlineStatusResponse()
{
  Response r;
  r.cmd = CMD_GET_ONLINE_STATUS;
  User& user = Client::GetUser();
  const UserInfo info = user.GetUserInfo();
  const AppState state = user.GetAppState();
  r.payload[0] = static_cast<u8>(state);
  if (state != AppState::LoggedOut)
  {
    WriteU16Text(r.payload, OS_NAME, info.display_name, NAME_LEN);
    WriteU16Text(r.payload, OS_CODE, info.connect_code, CODE_LEN);
  }
  const std::u16string& tag = LastTag();
  TagCheck::Check(tag);  // asked ahead: the CSS picks this tag, and the lock-in needs the answer
  for (size_t k = 0; k < tag.size(); ++k)
  {
    r.payload[OS_LAST_TAG + 2 * k] = static_cast<u8>(tag[k] >> 8);
    r.payload[OS_LAST_TAG + 2 * k + 1] = static_cast<u8>(tag[k]);
  }
  r.summary = fmt::format("GET_ONLINE_STATUS state={} name='{}' code='{}' tag='{}'", u8(state),
                          info.display_name, info.connect_code, UTF16ToUTF8(tag));
  return r;
}

Response FindOpponent(const Core::CPUThreadGuard& guard, u32 payload, std::string* request)
{
  const u8 mode = R8(guard, payload);
  s_search_mode = mode;
  const u8 locked_char = R8(guard, payload + 1);
  const u8 costume = R8(guard, payload + 2);
  const u8 team = R8(guard, payload + 3);
  const std::string code = ReadCode(guard, payload + FO_CODE);
  *request = fmt::format("FIND_OPPONENT mode={} code='{}' char={:#x} costume={} team={}", mode,
                         code, locked_char, costume, team);

  Client::SearchOptions options;
  options.settings.mode = static_cast<Matchmaking::Mode>(mode);
  // 2v2 (docs/design/2v2.md): the code is the player's party's (a room code), or none.
  if (mode == u8(Matchmaking::Mode::Direct) || mode == u8(Matchmaking::Mode::Teams) ||
      mode == u8(Matchmaking::Mode::Twos))
    options.settings.connect_code = code;
  if (mode == u8(Matchmaking::Mode::Twos) && s_twos_requeue &&
      std::chrono::steady_clock::now() - s_twos_requeue->at < TWOS_REQUEUE_WINDOW)
  {
    // The search after its group broke up goes first; the players it could not reach are kept
    // out of the next groups.
    options.settings.requeue = true;
    options.settings.avoid = s_twos_requeue->avoid;
    options.settings.after = s_twos_requeue->after;
  }
  s_twos_requeue.reset();
  if (mode == u8(Matchmaking::Mode::Ranked) && s_ranked_requeue &&
      std::chrono::steady_clock::now() - s_ranked_requeue->at < TWOS_REQUEUE_WINDOW)
  {
    options.settings.avoid = s_ranked_requeue->avoid;
    options.settings.after = s_ranked_requeue->after;
  }
  s_ranked_requeue.reset();
  options.hand_off = s_hand_off.load();
  options.cancel_on_stop = true;
  options.selections["character"] = picojson::value(static_cast<double>(locked_char));
  options.selections["costume"] = picojson::value(static_cast<double>(costume));
  options.selections["team"] = picojson::value(static_cast<double>(team));

  // Slippi logs the code to direct-codes.json / teams-codes.json when the search starts
  // (EXI_DeviceSlippi.cpp startFindMatch), before anything can fail.
  if (!code.empty() &&
      (mode == u8(Matchmaking::Mode::Direct) || mode == u8(Matchmaking::Mode::Teams)))
  {
    RecentCodes::Add(mode == u8(Matchmaking::Mode::Teams) ? RecentCodes::Kind::Teams :
                                                             RecentCodes::Kind::Direct,
                     Client::GetUser().GetUserInfo().uid, code);
  }

  std::optional<std::string> error;
  if (mode > u8(Matchmaking::Mode::Teams) && mode != u8(Matchmaking::Mode::Twos))
  {
    error = "Unknown online mode";
  }
  else
  {
    error = Client::FindMatch(options);
    if (error)
    {
      // Slippi's FIND_OPPONENT always starts over: drop the old search or connection first.
      Client::Cleanup();
      error = Client::FindMatch(options);
    }
  }
  if (error)
  {
    Client::MatchState ms;
    ms.state = Matchmaking::State::ErrorEncountered;
    ms.error = *error;
    return MatchStateResponse(ms, false);
  }
  return MatchStateResponse(Client::GetMatchState(), true);
}

void PutU32(std::vector<u8>& buf, u32 off, u32 v)
{
  buf[off] = static_cast<u8>(v >> 24);
  buf[off + 1] = static_cast<u8>(v >> 16);
  buf[off + 2] = static_cast<u8>(v >> 8);
  buf[off + 3] = static_cast<u8>(v);
}

// Slippi's GET_RANK (the CSS rank box, RankInfo.c): this player's Elo rating, the change of the
// last ranked set, and the rank badge beside the rating (payload byte 2, ppom.h RankInfo.rank; bug
// report #884).
// The launcher's Show Ranking off: no rating (state Unknown), so the CSS shows none.
Response RankResponse()
{
  const Ranked::RankInfo info =
      Config::Get(Config::ONLINE_SHOW_RANK) ? Ranked::GetRankInfo() : Ranked::RankInfo{};
  Response r;
  r.cmd = CMD_GET_RANK;
  r.payload[0] = static_cast<u8>(info.state);
  r.payload[1] = info.change ? 1 : 0;
  r.payload[2] = info.rank;
  PutU32(r.payload, RK_RATING, std::bit_cast<u32>(info.rating));
  PutU32(r.payload, RK_SETS, info.sets_played);
  PutU32(r.payload, RK_CHANGE, std::bit_cast<u32>(info.change.value_or(0.0f)));
  r.summary = fmt::format("GET_RANK state={} rating={:.1f} sets={}{}{}", u8(info.state), info.rating,
                          info.sets_played,
                          info.change ? fmt::format(" change={:+.1f}", *info.change) : std::string(),
                          info.rank ? fmt::format(" rank={}", info.rank) : std::string());
  return r;
}

// A lock-in's costume as the game shows it of a player: with COSTUME_RANDOM when it was made on
// RANDOM, whose drawn character that player does not see before the match (PeerData.h).
u8 RandomShown(const Gprb::Session::LockIn& l)
{
  return static_cast<u8>(l.css == Gprb::PeerData::CSS_RANDOM ? l.costume | Gprb::PeerData::COSTUME_RANDOM :
                                                             l.costume);
}

// Ranked's game setup for the CSS and the stage select (Online/GameSetup.h; Slippi's
// GP_FETCH_STEP): the step, whose turn it is, the selectable stages and the line to show.
Response GameStepResponse()
{
  const GameSetup::View v = GameSetup::Current();
  // The game shows the opponent's name (game 1's character step) or goes to the stage select on a
  // stage step: from here leaving a ranked set counts (the user's, 2026-10-19: no free dodge once
  // the name is shown).
  if (v.active && (v.to_sss || v.type == GameSetup::StepType::Char))
    Ranked::OnStageSelect();
  Response r;
  r.cmd = CMD_GP_FETCH_STEP;
  r.payload[0] = v.active ? 1 : 0;
  r.payload[1] = static_cast<u8>(v.type);
  r.payload[2] = v.my_turn ? 1 : 0;
  r.payload[3] = v.count;
  r.payload[4] = v.to_sss ? 1 : 0;
  r.payload[5] = v.may_lock ? 1 : 0;
  const size_t n = std::min<size_t>(v.selectable.size(), GS_MAX_KINDS);
  r.payload[6] = static_cast<u8>(n);
  r.payload[7] = v.seconds;
  for (size_t i = 0; i < n; ++i)
    r.payload[GS_KINDS + i] = v.selectable[i];
  WriteU16Text(r.payload, GS_TEXT, v.text, GS_TEXT_LEN);
  r.payload[GS_TIME_UP] = v.time_up ? 1 : 0;
  // The stage select players of a 1v1 set (Ranked, a room's): each player's last lock-in (game
  // 1: the characters locked in before the search; later games: the last game's until the
  // character step, so on the stage select this game's) and name, in port order with the port.
  // A room's players sit on their slots' ports, so a 1v1 there can be P1 and P3 (bug report
  // #668: a room set's winner never saw the loser's pick before striking). A set of more
  // players gets none. The peer's bytes are its own; the game checks them before use.
  int previewed = 0;
  if (v.active)
  {
    const Gprb::Session::Lobby lobby = Gprb::Session::GetLobby();
    std::vector<std::pair<int, Gprb::Session::LockIn>> players;
    for (int port = 0; port < Gprb::Session::MAX_LOBBY_PLAYERS; ++port)
    {
      const auto lock = Gprb::Session::GetPlayerLock(port);
      if (lock && lock->char_kind != 0xFF)
        players.emplace_back(port, *lock);
    }
    if (players.size() <= GS_PREVIEW_PLAYERS)
    {
      for (size_t k = 0; k < players.size(); ++k)
      {
        const auto& [port, lock] = players[k];
        const u32 p = GS_PREVIEW + 4 + static_cast<u32>(k) * GS_PREVIEW_SIZE;
        r.payload[p + 0] = 1;
        r.payload[p + 1] = lock.char_kind;
        r.payload[p + 2] = RandomShown(lock);
        r.payload[p + 3] = port == lobby.local_port ? 1 : 0;
        WriteU16Text(r.payload, p + 4, s_port_names[port], NAME_LEN);
        r.payload[GS_PREVIEW_PORTS + k] = static_cast<u8>(port + 1);
        r.payload[GS_PREVIEW_BADGES + k] = port < 4 ? s_port_badges[port] : 0;
        previewed = static_cast<int>(k) + 1;
      }
    }
  }
  r.payload[GS_PREVIEW] = static_cast<u8>(previewed);
  r.payload[GS_HIDDEN_NAMES] = v.active ? s_hidden_ports : 0;
  r.payload[GS_PING] = static_cast<u8>(v.ping_ms >> 8);
  r.payload[GS_PING + 1] = static_cast<u8>(v.ping_ms);
  r.payload[GS_PING + 2] = v.my_answer;
  r.payload[GS_PING + 3] = v.peer_answer;
  // The stage select's page: a set with more stages than a page holds sends none (P+'s own
  // page, the rest struck).
  if (v.page.size() <= GS_MAX_PAGE)
  {
    r.payload[GS_PAGE] = static_cast<u8>(v.page.size());
    std::copy(v.page.begin(), v.page.end(), r.payload.begin() + GS_PAGE_STAGES);
  }
  r.summary = fmt::format("GP_FETCH_STEP active={} type={} turn={} count={} sss={} lock={} "
                          "time_up={} stages={} text='{}'{}",
                          v.active, u8(v.type), v.my_turn, v.count, v.to_sss, v.may_lock,
                          v.time_up, n, v.text,
                          v.type == GameSetup::StepType::PingCheck ?
                              fmt::format(" ping={} answers={}/{}", v.ping_ms, v.my_answer, v.peer_answer) :
                              std::string());
  return r;
}

// Slippi's FETCH_CODE_SUGGESTION (handleNameEntryLoad): the recent code that starts with what
// was typed. Not found: the input comes back with the request's index (Slippi echoes it too).
Response CodeSuggestion(const Core::CPUThreadGuard& guard, u32 payload, std::string* request)
{
  const u8 mode = R8(guard, payload);
  const u8 scroll = R8(guard, payload + 1);
  const u8 input_len = std::min<u8>(R8(guard, payload + 2), CODE_LEN - 1);
  const u32 index = R32(guard, payload + CSQ_INDEX);
  std::string input = ReadCode(guard, payload + CSQ_INPUT);
  if (input.size() > input_len)
    input.resize(input_len);
  const auto kind = mode == MODE_TEAMS ? RecentCodes::Kind::Teams : RecentCodes::Kind::Direct;
  const RecentCodes::Scroll dir =
      scroll <= 3 ? static_cast<RecentCodes::Scroll>(scroll) : RecentCodes::Scroll::None;
  const auto s =
      RecentCodes::Suggest(kind, Client::GetUser().GetUserInfo().uid, input, index, dir);
  *request = fmt::format("FETCH_CODE_SUGGESTION mode={} scroll={} input='{}' index={}", mode,
                         scroll, input, index);

  Response r;
  r.cmd = CMD_FETCH_CODE_SUGGESTION;
  const std::string& text = s.found ? s.code : input;
  r.payload[0] = s.found ? 1 : 0;
  r.payload[1] = static_cast<u8>(std::min<size_t>(text.size(), CODE_LEN - 1));
  const u32 new_index = s.index;
  r.payload[CS_INDEX] = static_cast<u8>(new_index >> 24);
  r.payload[CS_INDEX + 1] = static_cast<u8>(new_index >> 16);
  r.payload[CS_INDEX + 2] = static_cast<u8>(new_index >> 8);
  r.payload[CS_INDEX + 3] = static_cast<u8>(new_index);
  WriteU16Text(r.payload, CS_CODE, text, CODE_LEN);
  r.summary = s.found ? fmt::format("suggestion '{}' index={}", s.code, s.index) :
                        fmt::format("no suggestion index={}", index);
  return r;
}

// Rooms (docs/rooms-game-interface.md): one op of the room CSS, answered with the status line.
Response RoomResponse(const Core::CPUThreadGuard& guard, u32 payload, u16 version, std::string* request)
{
  const u8 op = R8(guard, payload);
  const u8 arg = R8(guard, payload + 1);
  const u8 arg2 = R8(guard, payload + 2);
  std::u16string typed;
  for (int i = 0; i < CODE_LEN; ++i)
  {
    const u16 c = R16(guard, payload + RR_CODE + 2 * i);
    if (c == 0)
      break;
    typed.push_back(static_cast<char16_t>(c));
  }
  Rooms::Request r;
  bool ok = true;
  switch (op)
  {
  case 0:
    r.op = Rooms::Op::Poll;
    break;
  case 1:
    r.op = Rooms::Op::Create;
    // arg 2 (2026-11-02): the 2V2 character select's own 2v2 party (docs/design/2v2.md).
    r.twos = arg == 2;
    r.flag = arg == 1;
    r.remembered = !r.twos;  // the game's own Create Room: the account's remembered ruleset (#11)
    break;
  case 2:
    r.op = Rooms::Op::Join;
    // Not a room code: Rooms answers "Room not found." (what mm would say) without asking it.
    r.code = Rooms::NormalizeRoomCode(typed).value_or(typed.empty() ? "" : "?");
    break;
  case 3:
    r.op = Rooms::Op::Leave;
    break;
  case 4:
    r.op = Rooms::Op::Slot;
    r.slot = arg + 1;
    r.flag = arg2 != 0;
    ok = arg < SESSION_PLAYERS;
    break;
  case 5:
    // arg 0 off, 1 the rainbow team battle, 2 the teams' costumes (2026-10-21), 3 RANDOM
    // (2026-11-30: the rainbow one), 4 RANDOM in the teams' costumes (2026-12-01).
    r.op = Rooms::Op::Teams;
    r.flag = arg != 0;
    r.colors = arg == 2 || arg == 4;
    r.random = arg == 3 || arg == 4;
    ok = arg <= 4;
    break;
  case 6:
    // arg 0 private, 1 public, 2 friends only (2026-11-14), 3 invite only (2026-12-17).
    r.op = Rooms::Op::Public;
    r.flag = arg == 1;
    r.friends = arg == 2;
    r.invite = arg == 3;
    ok = arg <= 3;
    break;
  case 7:
    r.op = Rooms::Op::Team;
    r.team = arg;
    ok = arg < Rooms::NUM_TEAMS;
    break;
  case 9:
    r.op = Rooms::Op::SetAction;
    r.flag = arg != 0;
    break;
  case 11:
    // v6, the host's set length on P+'s RULES page (ROOM_BEST_OF: arg 0 / 3 / 5 / 7).
    r.op = Rooms::Op::BestOf;
    r.best_of = arg;
    ok = arg == 0 || arg == 3 || arg == 5 || arg == 7;
    break;
  case 13:
    // v8, SIT OUT (the user's, 2026-10-18): arg = the in-game port 0-3, arg2 = 1 sits out / 0
    // plays (the player themselves, or the host anyone; mm decides).
    r.op = Rooms::Op::SitOut;
    r.slot = arg + 1;
    r.flag = arg2 != 0;
    ok = arg < SESSION_PLAYERS;
    break;
  case 12:
  {
    // v7, the host's STAGE SWITCH: the room's stages and the loser's choice.
    r.op = Rooms::Op::Stages;
    const auto ids = [&](u32 off) {
      std::vector<u16> out;
      for (u32 k = 1; k < 0x100; ++k)
      {
        if (R8(guard, payload + off + k / 8) & (1u << (k % 8)))
          out.push_back(static_cast<u16>(k));
      }
      return out;
    };
    r.starters = ids(RSQ_STARTERS);
    r.counterpicks = ids(RSQ_COUNTERPICKS);
    for (const u16 k : r.starters)
    {
      // A stage on both lists is a starter.
      r.counterpicks.erase(std::remove(r.counterpicks.begin(), r.counterpicks.end(), k),
                           r.counterpicks.end());
    }
    const u8 choice = R8(guard, payload + RSQ_CHOICE);
    r.stage_choice = choice == CHOICE_LOSER_PICKS      ? "loser-picks" :
                     choice == CHOICE_LOSER_PICKS_LIST ? "loser-picks-list" :
                                                         "";
    ok = (choice == CHOICE_LOSER_PICKS || choice == CHOICE_LOSER_PICKS_LIST || choice == 0xFF) &&
         (!r.starters.empty() || !r.counterpicks.empty());
    break;
  }
  case 10:
  {
    // The host's ruleset: a code typed or picked in the game, or none (P+'s default).
    r.op = Rooms::Op::Ruleset;
    if (!typed.empty())
    {
      const auto code = Rooms::NormalizeRulesetCode(typed);
      ok = code.has_value();
      r.ruleset = code.value_or("");
    }
    break;
  }
  case 8:
  {
    // ppom.h RoomRulesRequest: op, pad[3], Rules (the host's edits, SESSION's layout).
    r.op = Rooms::Op::Rules;
    std::array<u8, RULES_SIZE> b{};
    for (u32 i = 0; i < RULES_SIZE; ++i)
      b[i] = R8(guard, payload + RR_RULES + i);
    // v9: the Special Versus rows and the stamina type follow the rules (SpecialBytes' layout).
    std::array<u8, SPECIAL_RULES_SIZE> sp{};
    for (u32 i = 0; i < SPECIAL_RULES_SIZE; ++i)
      sp[i] = R8(guard, payload + RR_RULES + RULES_SIZE + i);
    // Then Brawl's score display and damage gauge, and the MK stage clause (BrawlRulesBytes'
    // layout; 0 from a plugin without them, which zeroed the request's unused bytes: Brawl's
    // defaults, no clause).
    std::array<u8, BRAWL_RULES_SIZE> brawl{};
    for (u32 i = 0; i < BRAWL_RULES_SIZE; ++i)
      brawl[i] = R8(guard, payload + RR_RULES + RULES_SIZE + SPECIAL_RULES_SIZE + i);
    r.rules = FromSessionBytes(b, version >= 9 ? &sp : nullptr, version >= 9 ? &brawl : nullptr);
    ok = r.rules.has_value();
    break;
  }
  case 14:
  {
    // v9, the MATCH SETUP page (ppom.h RoomFormatRequest): op, stage choice, bans, dsr,
    // alternate stages, the strike pattern's turn count, pad[2], then its turns.
    r.op = Rooms::Op::Format;
    const u8 choice = R8(guard, payload + 1);
    r.stage_choice = choice == CHOICE_LOSER_PICKS      ? "loser-picks" :
                     choice == CHOICE_LOSER_PICKS_LIST ? "loser-picks-list" :
                     choice == CHOICE_STRIKE           ? "strike" :
                     choice == CHOICE_RANDOM           ? "random" :
                     choice == CHOICE_ANYONE_PICKS     ? "anyone-picks" :
                                                         "";
    r.bans = R8(guard, payload + 2);
    r.dsr = R8(guard, payload + 3) != 0;
    r.alternate_stages = R8(guard, payload + 4) != 0;
    const u8 turns = R8(guard, payload + 5);
    ok = !r.stage_choice.empty() && r.bans <= Rooms::MAX_BANS && turns <= SPX_MAX_STRIKES;
    for (u32 i = 0; ok && i < turns; ++i)
    {
      const u8 n = R8(guard, payload + 8 + i);
      ok = n != 0;
      r.strikes.push_back(n);
    }
    break;
  }
  default:
    ok = false;
    break;
  }
  if (ok)
    Rooms::Submit(r);
  *request = fmt::format("ROOM {} {} {}{}{}", ok ? Rooms::OpName(r.op) : "invalid", arg, arg2,
                         r.code.empty() ? "" : " " + r.code, ok ? "" : " (refused)");
  const Rooms::Snapshot snap = Rooms::GetSnapshot();
  Response resp;
  resp.cmd = CMD_ROOM;
  resp.status = ok ? STATUS_OK : STATUS_UNSUPPORTED;
  resp.payload[0] = static_cast<u8>(snap.phase);
  resp.payload[1] = snap.error ? 1 : 0;
  resp.payload[2] = snap.view ? static_cast<u8>(snap.view->you - 1) : 0xFF;
  PutU32(resp.payload, RS_SERIAL, snap.serial);
  WriteU16Text(resp.payload, RS_TEXT, snap.text, RS_TEXT_LEN);
  resp.summary = fmt::format("ROOM phase={} serial={} {}'{}'", static_cast<u8>(snap.phase),
                             snap.serial, snap.error ? "error " : "", snap.text);
  return resp;
}

const char* CmdName(u8 cmd)
{
  switch (cmd)
  {
  case CMD_GET_MATCH_STATE:
    return "GET_MATCH_STATE";
  case CMD_FIND_OPPONENT:
    return "FIND_OPPONENT";
  case CMD_GET_ONLINE_STATUS:
    return "GET_ONLINE_STATUS";
  case CMD_CLEANUP_CONNECTION:
    return "CLEANUP_CONNECTION";
  case 0xB6:
    return "OPEN_LOGIN";
  case 0xB8:
    return "UPDATE";
  case CMD_FETCH_CODE_SUGGESTION:
    return "FETCH_CODE_SUGGESTION";
  case CMD_GET_RANK:
    return "GET_RANK";
  case CMD_GP_COMPLETE_STEP:
    return "GP_COMPLETE_STEP";
  case CMD_GP_FETCH_STEP:
    return "GP_FETCH_STEP";
  case CMD_ROOM:
    return "ROOM";
  case CMD_RULESETS:
    return "RULESETS";
  case CMD_SPECIAL_ASSETS:
    return "SPECIAL_ASSETS";
  case CMD_MENU_ARCHIVE:
    return "MENU_ARCHIVE";
  case CMD_SEARCH_GAMES:
    return "SEARCH_GAMES";
  default:
    return "?";
  }
}

void Record(u32 seq, u8 cmd, const std::string& request, const Response* response)
{
  std::lock_guard lk(s_mutex);
  ++s_requests;
  ++s_by_cmd[cmd];
  s_last_request.clear();
  s_last_request["seq"] = picojson::value(static_cast<double>(seq));
  s_last_request["cmd"] = picojson::value(static_cast<double>(cmd));
  s_last_request["name"] = picojson::value(CmdName(cmd));
  s_last_request["text"] = picojson::value(request);
  s_last_request["frame"] = picojson::value(static_cast<double>(s_frames));
  if (response)
  {
    ++s_responses;
    s_last_response.clear();
    s_last_response["seq"] = picojson::value(static_cast<double>(seq));
    s_last_response["cmd"] = picojson::value(static_cast<double>(response->cmd));
    s_last_response["status"] = picojson::value(static_cast<double>(response->status));
    s_last_response["text"] = picojson::value(response->summary);
    s_last_response["frame"] = picojson::value(static_cast<double>(s_frames));
  }
}

// The session is over because the other player is gone, as `ms` reads it.
bool PeerGone(const Client::MatchState& ms)
{
  const auto d = ms.session.detail.find("disconnected");
  return ms.handoff == "started" && d != ms.session.detail.end() && d->second.is<bool>() &&
         d->second.get<bool>();
}

// The game is loading, or in, a 2v2 match that never started (s_twos_loading).
bool InUnstartedTwosMatch(const Core::CPUThreadGuard& guard)
{
  if (!s_twos_loading)
    return false;
  const std::string scene = Gprb::CurrentSceneName(Gprb::Guest(guard.GetSystem().GetMemory()));
  return scene == "scMemoryChange" || scene == "scMelee";
}

// Tells Ranked how the session ended without this player leaving: aborted for its match quality,
// or the opponent gone. Before every Client::Cleanup of a session that ended so: Ranked takes a
// cleanup of a set nobody left yet as this player's own leave. The network thread can end the
// session between a frame's SyncSession and its Service, and then the GET_MATCH_STATE cleanup came
// first and reported "left" for the player who had stayed (bug report #983). Ranked takes the
// first end of a set and ignores the rest.
void TellRankedPeerGone(const Gprb::Session::Lobby& lobby)
{
  if (lobby.quality_aborted)
    Ranked::OnQualityAbort(lobby.quality_cause, lobby.early);
  else if (!GameSetup::LostLinkEndsPingCheck())
    // (Ranked's ping check can end the set as declined instead: GET_MATCH_STATE.)
    Ranked::OnPeerGone(lobby.early);
}

void Service(const Core::CPUThreadGuard& guard, u32 mailbox, u16 version)
{
  const u32 wr = R32(guard, mailbox + MB_REQ_WRITE);
  u32 rd = R32(guard, mailbox + MB_REQ_READ);
  if (wr == rd)
    return;
  if (wr < rd)
  {
    // The game's sequence started over (it never does within one boot): resync.
    W32(guard, wr, mailbox + MB_REQ_READ);
    return;
  }
  if (wr - rd > REQ_SLOTS)
  {
    // The ring wrapped while nobody serviced it: the oldest requests are gone.
    const u32 lost = wr - rd - REQ_SLOTS;
    WARN_LOG_FMT(NETPLAY, "GameBridge: {} request(s) overwritten before they were read", lost);
    std::lock_guard lk(s_mutex);
    s_lost += lost;
    rd = wr - REQ_SLOTS;
  }

  bool responded = false;
  while (rd < wr)
  {
    const u32 seq = rd + 1;
    const u32 slot = mailbox + MB_REQ + ((seq - 1) % REQ_SLOTS) * REQ_SIZE;
    if (R32(guard, slot) != seq)
    {
      // Overwritten by a newer request, or not fully written: skip it.
      rd = seq;
      continue;
    }
    const u8 cmd = R8(guard, slot + 4);
    const bool needs_response = cmd != CMD_CLEANUP_CONNECTION;
    if (needs_response)
    {
      // One response per frame, and never over one the game has not taken yet.
      if (responded ||
          R32(guard, mailbox + MB_RESP_COUNT) != R32(guard, mailbox + MB_RESP_SEEN))
      {
        std::lock_guard lk(s_mutex);
        ++s_deferred_frames;
        break;
      }
    }

    const u32 payload = slot + REQ_PAYLOAD_OFF;
    std::string request = CmdName(cmd);
    std::optional<Response> response;
    switch (cmd)
    {
    case CMD_GET_ONLINE_STATUS:
      response = OnlineStatusResponse();
      break;
    case CMD_FIND_OPPONENT:
      response = FindOpponent(guard, payload, &request);
      break;
    case CMD_GET_MATCH_STATE:
    {
      Client::MatchState ms = Client::GetMatchState();
      // A 2v2 session that ended (docs/design/2v2.md): the connection closes and the game reads
      // IDLE with the group's end in the error text (the line to show) and in `percent` (1: it
      // searches again by itself, 2: back to the party's CSS).
      // Not while the game still loads that group's match: it would forget the session, play the
      // match alone with this player's pad on P1, and never come back (bug report #1237).
      if (s_search_mode == MODE_TWOS && ms.handoff == "started" && !InUnstartedTwosMatch(guard))
      {
        std::optional<Gprb::Session::TwosEnd> end = Gprb::Session::TakeTwosEnd();
        const auto d = ms.session.detail.find("disconnected");
        if (!end && d != ms.session.detail.end() && d->second.is<bool>() && d->second.get<bool>())
          end = Gprb::Session::TwosEnd{Gprb::Session::TwosEndKind::Search, "The other players left", 0};
        if (end)
        {
          NOTICE_LOG_FMT(NETPLAY, "GameBridge: the 2v2 group ended: {} ({})", end->text,
                         end->kind == Gprb::Session::TwosEndKind::Search ? "searching again" :
                                                                           "back to the party");
          if (end->kind == Gprb::Session::TwosEndKind::Search)
          {
            TwosRequeue rq;
            rq.at = std::chrono::steady_clock::now();
            if (ms.match)
            {
              rq.after = ms.match->match_id;
              for (const auto& p : ms.match->players)
              {
                if (p.port >= 1 && p.port <= SESSION_PLAYERS && ((end->avoid_ports >> (p.port - 1)) & 1) &&
                    !p.is_local)
                {
                  rq.avoid.push_back(p.uid);
                }
              }
            }
            s_twos_requeue = std::move(rq);
          }
          Client::Cleanup();
          Response r = MatchStateResponse(Client::GetMatchState(), false);
          r.payload[0] = static_cast<u8>(Matchmaking::State::Idle);
          r.payload[3] = static_cast<u8>(end->kind);
          WriteU16Text(r.payload, MS_ERROR, end->text, ERROR_LEN);
          r.summary += fmt::format(" 2v2 end={} '{}'", static_cast<int>(end->kind), end->text);
          response = r;
          break;
        }
      }
      // Ranked's ping check ended the set (GameSetup.h: a player cancelled at a high round trip,
      // or left while leaving was free: LostLinkEndsPingCheck): void, nobody's fault. The
      // connection closes and the game reads IDLE with the line in the error text and `percent` 1,
      // as a 2v2 group's end: it searches again by itself, and that search keeps away from this
      // opponent for a while.
      if (s_search_mode == u8(Matchmaking::Mode::Ranked) && ms.handoff == "started")
      {
        const auto d = ms.session.detail.find("disconnected");
        const bool lost = d != ms.session.detail.end() && d->second.is<bool>() && d->second.get<bool>();
        if (const std::optional<std::string> line = GameSetup::TakePingCheckEnd(lost))
        {
          NOTICE_LOG_FMT(NETPLAY, "GameBridge: the ranked set ended in its ping check: {}; searching "
                                  "again",
                         *line);
          TwosRequeue rq;
          rq.at = std::chrono::steady_clock::now();
          if (ms.match)
          {
            rq.after = ms.match->match_id;
            for (const auto& p : ms.match->players)
            {
              if (!p.is_local && !p.uid.empty())
                rq.avoid.push_back(p.uid);
            }
          }
          s_ranked_requeue = std::move(rq);
          Ranked::OnPingDeclined();
          Chat::AddNotice(*line);
          Client::Cleanup();
          Response r = MatchStateResponse(Client::GetMatchState(), false);
          r.payload[0] = static_cast<u8>(Matchmaking::State::Idle);
          r.payload[3] = 1;
          WriteU16Text(r.payload, MS_ERROR, *line, ERROR_LEN);
          r.summary += fmt::format(" ping check end '{}'", *line);
          response = r;
          break;
        }
      }
      // A ranked set ends after the game that decides it, once the game is back on the character
      // select: the connection closes and the CSS reads as idle (Slippi's ranked set end). The
      // rating change is fetched meanwhile (GET_RANK).
      if (ms.handoff == "started" && Ranked::IsSetOver())
      {
        NOTICE_LOG_FMT(NETPLAY, "GameBridge: the ranked set is over; closing the connection");
        Client::Cleanup();
        ms = Client::GetMatchState();
      }
      // Slippi: the next GET_MATCH_STATE after the peer left or timed out cleans up and reads
      // as IDLE (EXI_DeviceSlippi.cpp handleConnectionCleanup); the CSS goes back to its idle
      // prompt without an error (docs/backend-design.md 5.6).
      if (PeerGone(ms))
      {
        NOTICE_LOG_FMT(NETPLAY, "GameBridge: the opponent is gone ({}); cleaning up",
                       ms.session.error);
        TellRankedPeerGone(Gprb::Session::GetLobby());
        Client::Cleanup();
        ms = Client::GetMatchState();
      }
      // A ranked game aborted for its match quality (Ranked::OnQualityAbort), or a set cancelled
      // at its last desync: the CSS shows why on its status line, in red, as an error it clears
      // with B or Z (Slippi shows its own on the screen alone).
      if (ms.state == Matchmaking::State::Idle)
      {
        if (const char* notice = Ranked::TakeEndNotice())
        {
          ms.state = Matchmaking::State::ErrorEncountered;
          ms.error = notice;
        }
      }
      response = MatchStateResponse(ms, false);
      break;
    }
    case CMD_CLEANUP_CONNECTION:
      // The game left the online CSS (or cancelled): the match's chat ends too. Not on the other
      // Cleanups: after a ranked set, the players can still say gg (docs/chat-protocol.md §2).
      Chat::LeaveMatchGroup();
      // (The opponent left first, this frame: their leave, not this player's.)
      if (PeerGone(Client::GetMatchState()))
        TellRankedPeerGone(Gprb::Session::GetLobby());
      Client::Cleanup();
      break;
    case CMD_FETCH_CODE_SUGGESTION:
      response = CodeSuggestion(guard, payload, &request);
      break;
    case CMD_GET_RANK:
      response = RankResponse();
      break;
    case CMD_GP_FETCH_STEP:
      response = GameStepResponse();
      // Slippi's game setup: an opponent whose step ran out long ago without their game
      // completing it is gone; the connection closes and the set ends as if they had left.
      if (GameSetup::OpponentStalled())
      {
        NOTICE_LOG_FMT(NETPLAY, "GameBridge: the opponent stopped answering the game setup; "
                                "cleaning up");
        Ranked::OnPeerGone(Gprb::Session::GetLobby().early);
        Client::Cleanup();
      }
      break;
    case CMD_ROOM:
      response = RoomResponse(guard, payload, version, &request);
      break;
    case CMD_RULESETS:
    {
      const Rooms::RulesetListSnapshot list = Rooms::RulesetList();
      Response r;
      r.cmd = CMD_RULESETS;
      r.status = STATUS_OK;
      const size_t n = std::min<size_t>(list.rulesets.size(),
                                        (RESP_PAYLOAD - RL_ENTRIES) / RL_ENTRY);
      r.payload[0] = static_cast<u8>(list.state);
      r.payload[1] = static_cast<u8>(n);
      r.payload[2] = static_cast<u8>(list.serial >> 8);
      r.payload[3] = static_cast<u8>(list.serial);
      for (size_t i = 0; i < n; ++i)
      {
        const auto& e = list.rulesets[i];
        const u32 at = RL_ENTRIES + static_cast<u32>(i) * RL_ENTRY;
        for (size_t k = 0; k < e.code.size() && k < 6; ++k)
          r.payload[at + RL_CODE + k] = static_cast<u8>(e.code[k]);
        WriteUtf8Name(&r.payload[at + RL_NAME], e.name, RL_NAME_LEN);
      }
      r.summary = fmt::format("RULESETS state={} n={}", static_cast<int>(list.state), n);
      request = "RULESETS";
      response = r;
      break;
    }
    case CMD_SPECIAL_ASSETS:
    {
      const u32 addr = R32(guard, payload);
      const u32 capacity = R32(guard, payload + 4);
      const u32 nonce = R32(guard, payload + 8);
      SpecialAssets::State state = SpecialAssets::Request(
          File::GetUserPath(F_WIISDCARDIMAGE_IDX), SpecialAssets::CardFolder(GamePath(guard)));
      u32 size = 0;
      bool wrote = false;
      if (state == SpecialAssets::State::Ready)
      {
        const std::vector<u8> bundle = SpecialAssets::Bundle();
        size = static_cast<u32>(bundle.size());
        const bool fits = capacity <= SpecialAssets::MAX_BUNDLE && size <= capacity &&
                          (addr & 0x1F) == 0 && IsRam(guard, addr, std::max<u32>(capacity, 8));
        if (fits && R32(guard, addr) == SpecialAssets::MAGIC && R32(guard, addr + 4) == nonce)
        {
          guard.GetSystem().GetMemory().CopyToEmu(addr, bundle.data(), bundle.size());
          wrote = true;
        }
      }
      Response r;
      r.cmd = CMD_SPECIAL_ASSETS;
      r.status = STATUS_OK;
      r.payload[0] = static_cast<u8>(state);
      r.payload[1] = wrote ? 1 : 0;
      r.payload[4] = static_cast<u8>(size >> 24);
      r.payload[5] = static_cast<u8>(size >> 16);
      r.payload[6] = static_cast<u8>(size >> 8);
      r.payload[7] = static_cast<u8>(size);
      r.summary = fmt::format("SPECIAL_ASSETS state={} size={}{}", static_cast<int>(state), size,
                              wrote ? " written" : "");
      request = fmt::format("SPECIAL_ASSETS {:08x} {}", addr, capacity);
      response = r;
      break;
    }
    case CMD_SEARCH_GAMES:
    {
      const u8 action = R8(guard, payload);
      if (action == 1 || action == 2)
        SearchGames::SetOnlyThis(action == 1);
      size_t count = 0;
      std::string own;
      const std::string names = SearchGames::Names(GameBuild::Key(), &count, &own);
      const bool only = SearchGames::Get().only_this;
      Response r;
      r.cmd = CMD_SEARCH_GAMES;
      r.status = STATUS_OK;
      r.payload[0] = static_cast<u8>(std::min<size_t>(count, 255));
      r.payload[1] = only ? 1 : 0;
      for (size_t i = 0; i < own.size() && i + 1 < SG_NAME; ++i)
        r.payload[SG_OWN + i] = static_cast<u8>(own[i]);
      // Cut at a whole character: the game prints it as UTF-8.
      size_t n = std::min<size_t>(names.size(), SG_NAMES - 1);
      while (n > 0 && n < names.size() && (static_cast<u8>(names[n]) & 0xC0) == 0x80)
        --n;
      for (size_t i = 0; i < n; ++i)
        r.payload[SG_NAMES_AT + i] = static_cast<u8>(names[i]);
      r.summary = fmt::format("SEARCH_GAMES {} ({}){}", names, count, only ? " this game only" : "");
      request = fmt::format("SEARCH_GAMES {}", action);
      response = r;
      break;
    }
    case CMD_MENU_ARCHIVE:
    {
      const u32 addr = R32(guard, payload);
      const u32 capacity = R32(guard, payload + 4);
      const u32 nonce = R32(guard, payload + 8);
      const SpecialAssets::State state = SpecialAssets::RequestMenuArchive(
          File::GetUserPath(F_WIISDCARDIMAGE_IDX), SpecialAssets::CardFolder(GamePath(guard)));
      u32 size = 0;
      bool wrote = false;
      if (state == SpecialAssets::State::Ready)
      {
        const std::vector<u8> arc = SpecialAssets::MenuArchive();
        size = static_cast<u32>(arc.size());
        const bool fits = capacity <= SpecialAssets::MAX_MENU_ARCHIVE && size <= capacity && capacity >= 8 &&
                          (addr & 0x1F) == 0 && IsRam(guard, addr, capacity);
        if (fits && R32(guard, addr) == SpecialAssets::MENU_MAGIC && R32(guard, addr + 4) == nonce)
        {
          guard.GetSystem().GetMemory().CopyToEmu(addr, arc.data(), arc.size());
          wrote = true;
        }
      }
      Response r;
      r.cmd = CMD_MENU_ARCHIVE;
      r.status = STATUS_OK;
      r.payload[0] = static_cast<u8>(state);
      r.payload[1] = wrote ? 1 : 0;
      r.payload[4] = static_cast<u8>(size >> 24);
      r.payload[5] = static_cast<u8>(size >> 16);
      r.payload[6] = static_cast<u8>(size >> 8);
      r.payload[7] = static_cast<u8>(size);
      r.summary = fmt::format("MENU_ARCHIVE state={} size={}{}", static_cast<int>(state), size,
                              wrote ? " written" : "");
      request = fmt::format("MENU_ARCHIVE {:08x} {}", addr, capacity);
      response = r;
      break;
    }
    case CMD_GP_COMPLETE_STEP:
    {
      // {kind, asl, aslHigh}: a game before the alternate stage sent only the kind, one before
      // v15 no aslHigh (the rest is zeroed).
      const u8 kind = R8(guard, payload);
      const u16 asl = Gprb::Session::AslWord(R8(guard, payload + 1), R8(guard, payload + 2));
      const bool ok = GameSetup::Act(kind, asl);
      request = fmt::format("GP_COMPLETE_STEP stage={:#x}{}{}", kind,
                            asl ? fmt::format(" asl={:#x}", asl) : "", ok ? "" : " (refused)");
      break;
    }
    default:
      response = Response{};
      response->cmd = cmd;
      response->status = STATUS_UNSUPPORTED;
      response->summary = fmt::format("{:#x} unsupported", cmd);
      break;
    }
    if (response)
    {
      WriteResponse(guard, mailbox, seq, *response);
      responded = true;
    }
    // Polls (the match state and the ranked step every frame, the rank every second) stay out
    // of the log unless their answer changes.
    const bool poll = cmd == CMD_GET_MATCH_STATE || cmd == CMD_GP_FETCH_STEP || cmd == CMD_GET_RANK ||
                      (cmd == CMD_ROOM && R8(guard, payload) == 0);
    if (!poll)
    {
      NOTICE_LOG_FMT(NETPLAY, "GameBridge: request {} {}{}", seq, request,
                     response ? " -> " + response->summary : std::string());
    }
    else
    {
      static std::map<u8, std::string> s_last_poll;
      if (response && response->summary != s_last_poll[cmd])
      {
        s_last_poll[cmd] = response->summary;
        NOTICE_LOG_FMT(NETPLAY, "GameBridge: request {} {} -> {}", seq, request,
                       response->summary);
      }
    }
    Record(seq, cmd, request, response ? &*response : nullptr);
    rd = seq;
  }
  W32(guard, rd, mailbox + MB_REQ_READ);
}

void PutU16Text(std::vector<u8>& buf, u32 off, const std::string& s, size_t max_units)
{
  WriteU16Text(buf, off, s, max_units);
}

// Writes `bytes` at `addr` when they differ from what was written last, then bumps the u32
// sequence word at `addr` (the first four bytes) so the game sees a consistent update.
void WriteBlock(const Core::CPUThreadGuard& guard, u32 addr, std::vector<u8> bytes,
                std::vector<u8>* last, u32* seq)
{
  // Compare without the sequence word.
  std::fill(bytes.begin(), bytes.begin() + 4, u8(0));
  if (*last == bytes)
    return;
  *last = bytes;
  for (size_t i = 4; i < bytes.size(); i += 4)
  {
    W32(guard, (u32(bytes[i]) << 24) | (u32(bytes[i + 1]) << 16) | (u32(bytes[i + 2]) << 8) |
                   u32(bytes[i + 3]),
        addr + static_cast<u32>(i));
  }
  W32(guard, ++*seq, addr);
}

// The room into SESSION (v5, docs/rooms-game-interface.md): its flags, code, host, status and
// mode, and per slot (= in-game port) the slot bits, the member's name, code and colour, and the
// character of a ready member. The values were validated by Rooms (RoomMessages.cpp). Without a
// room game's session, `game` is the room's next game number and the stage pickers are the last
// room game's; with one, its game 1 is the room's game.
void PutRoom(std::vector<u8>& session, const Rooms::Snapshot& room, const Gprb::Session::Lobby& lobby)
{
  const Rooms::View& v = *room.view;
  session[S_MODE] = v.twos ? MODE_TWOS : MODE_TEAMS;
  const u32 game = lobby.active && room.game_active ? room.game + (lobby.game - 1) : room.game;
  session[S_GAME] = static_cast<u8>(game);
  // A set's session between its games: its players are back on the CSS (the room says in game
  // for the whole session). Their panels show them choosing, or ready with the character they
  // locked in for the next game, not "Brawling".
  const bool session_css = lobby.active && room.game_active && !lobby.in_match;
  for (int i = 0; i < SESSION_PLAYERS; ++i)
  {
    const u32 p = S_PLAYERS + i * SP_SIZE;
    if (!lobby.active)
      session[p + SP_PICKS_STAGE] = (room.pickers >> i) & 1;
    const Rooms::Slot& sl = v.slots[i];
    u8 bits = 0;
    if (sl.open)
      bits |= SLOT_OPEN;
    if (sl.host || v.host == i + 1)
      bits |= SLOT_HOST;
    // An empty slot kept for one side of a doubles tournament set: its panel shows that team.
    session[p + SP_ROOM_TEAM] =
        !sl.player && sl.team < Rooms::NUM_TEAMS ? sl.team : GameSetup::NO_TEAM;
    session[p + SP_ROOM_CHAR] = 0xFF;
    session[p + SP_ROOM_COSTUME] = 0;
    session[p + SP_ROOM_STOCKS] = 0;
    session[p + SP_ROOM_WINS] = 0;
    if (sl.player)
    {
      const Rooms::Player& pl = *sl.player;
      // A set's session between its games: the games it played so far count at once.
      const u32 unsettled = lobby.active && room.game_active ? lobby.session_wins[i] :
                                                               room.unsettled_wins[i];
      session[p + SP_ROOM_WINS] = static_cast<u8>(std::min<u32>(pl.wins + unsettled, 255));
      bits |= SLOT_TAKEN;
      if (pl.ready)
        bits |= SLOT_READY;
      // (A session player's lock-in, as last heard; none for a player not in it or gone.)
      const auto lock = session_css ? Gprb::Session::GetPlayerLock(i) : std::nullopt;
      const bool in_session = lock.has_value();
      if (pl.in_game && !in_session)
        bits |= SLOT_IN_GAME;
      if (pl.sitting_out)
        bits |= SLOT_SITTING_OUT;
      if (pl.watching)
        bits |= SLOT_WATCHING;
      if (pl.pair_room)
        bits |= SLOT_PAIR_ROOM;
      session[p + SP_ROOM_TEAM] = pl.team < Rooms::NUM_TEAMS ? pl.team : GameSetup::NO_TEAM;
      if (in_session)
      {
        if (lock->ready && lock->game == lobby.game && lock->char_kind != 0xFF)
        {
          bits |= SLOT_READY;
          session[p + SP_ROOM_CHAR] = lock->char_kind;
          session[p + SP_ROOM_COSTUME] = RandomShown(*lock);
          session[p + SP_ROOM_STOCKS] = lock->port_values[PV_STOCKS];
        }
      }
      else if (pl.character)
      {
        // Ready (the lock-in), or not yet: the coin placed on their CSS.
        session[p + SP_ROOM_CHAR] = *pl.character;
        session[p + SP_ROOM_COSTUME] = pl.costume.value_or(0);
        session[p + SP_ROOM_STOCKS] = pl.ready ? pl.stocks.value_or(0) : 0;
      }
      // A session's names (the match's players) stay; the room fills in the rest.
      if (session[p + SP_NAME] == 0 && session[p + SP_NAME + 1] == 0)
      {
        WriteU16Text(session, p + SP_NAME, pl.name, NAME_LEN);
        WriteU16Text(session, p + SP_CODE, pl.code, CODE_LEN);
      }
    }
    session[p + SP_ROOM_SLOT] = bits;
  }
  // Invite only is RF_PUBLIC | RF_FRIENDS (no room flag was left).
  const bool invite = !v.is_public && v.invite;
  session[S_ROOM_FLAGS] = RF_IN | (v.is_public || invite ? RF_PUBLIC : 0) | (v.teams ? RF_TEAMS : 0) |
                          (v.teams && v.team_colors ? RF_TEAM_COLORS : 0) | (v.twos ? RF_TWOS : 0) |
                          (!v.is_public && (v.friends || invite) ? RF_FRIENDS : 0) |
                          (v.teams && v.random_teams ? RF_RANDOM_TEAMS : 0);
  for (size_t k = 0; k < 4; ++k)
    session[S_ROOM_CODE + k] = k < v.code.size() ? static_cast<u8>(v.code[k]) : 0;
  session[S_ROOM_HOST] = static_cast<u8>(v.host - 1);
  session[S_ROOM_STATUS] = static_cast<u8>(v.status);
  session[S_ROOM_MODE] = static_cast<u8>(v.mode);
}

// A 2v2 session's lobby (docs/design/2v2.md): every player in it as a room member would be, their
// character (locked in for the next game, or the coin they have placed: the game sends it as a
// lock-in that is not ready) and their team in the next game.
void PutTwosLobby(std::vector<u8>& session, const Gprb::Session::Lobby& lobby)
{
  for (int i = 0; i < SESSION_PLAYERS; ++i)
  {
    const u32 p = S_PLAYERS + i * SP_SIZE;
    session[p + SP_ROOM_SLOT] = 0;
    session[p + SP_ROOM_TEAM] = GameSetup::NO_TEAM;
    session[p + SP_ROOM_CHAR] = 0xFF;
    session[p + SP_ROOM_COSTUME] = 0;
    session[p + SP_ROOM_STOCKS] = 0;
    const auto lock = Gprb::Session::GetPlayerLock(i);
    if (!lock)
      continue;   // not in the session, or gone
    u8 bits = SLOT_OPEN | SLOT_TAKEN;
    if (Gprb::PeerData::ValidCharKind(lock->char_kind))
    {
      if (lock->ready && lock->game == lobby.game)
        bits |= SLOT_READY;
      session[p + SP_ROOM_CHAR] = lock->char_kind;
      session[p + SP_ROOM_COSTUME] = RandomShown(*lock);
    }
    const u8 team = lobby.twos_teams[i];
    session[p + SP_ROOM_TEAM] = team < Rooms::NUM_TEAMS ? team : GameSetup::NO_TEAM;
    session[p + SP_ROOM_SLOT] = bits;
  }
  session[S_ROOM_FLAGS] = RF_TWOS;
}

// A session outside a room (Direct): each player locked in for the next game, for the player strip
// on the stage select (the plugin's sssRecords). SESSION's own players are empty until the game is
// set up, and in Direct the stage is picked before that (bug report #1111: the strip had no icons).
void PutLockedPlayers(std::vector<u8>& session, const Gprb::Session::Lobby& lobby)
{
  for (int i = 0; i < SESSION_PLAYERS; ++i)
  {
    const auto lock = Gprb::Session::GetPlayerLock(i);
    if (!lock || !lock->ready || lock->game != lobby.game || !Gprb::PeerData::ValidCharKind(lock->char_kind))
      continue;
    const u32 p = S_PLAYERS + i * SP_SIZE;
    session[p + SP_ROOM_SLOT] = SLOT_READY;
    session[p + SP_ROOM_CHAR] = lock->char_kind;
    session[p + SP_ROOM_COSTUME] = RandomShown(*lock);
  }
}

// v9, the room CSS (docs/design/special-rules.md): the MATCH SETUP page's values (the room's
// ruleset's bans, DSR, strike pattern and alternate stages) and each ready member's picked HP
// (a stamina match), as SP_ROOM_STOCKS shows their stock count.
void PutRoomSpecial(std::vector<u8>& session, const Rooms::Snapshot& room, const Gprb::Session::Lobby& lobby)
{
  const Rooms::View& v = *room.view;
  const u32 sp = S_SPECIAL;
  session[sp + SPX_BANS] = std::min<u8>(v.ruleset.bans, Rooms::MAX_BANS);
  session[sp + SPX_DSR] = v.ruleset.dsr ? 1 : 0;
  session[sp + SPX_ALTERNATES] = v.ruleset.alternate_stages ? 1 : 0;
  if (v.ruleset.strikes.size() <= SPX_MAX_STRIKES)
  {
    session[sp + SPX_STRIKE_COUNT] = static_cast<u8>(v.ruleset.strikes.size());
    for (size_t k = 0; k < v.ruleset.strikes.size(); ++k)
      session[sp + SPX_STRIKES + k] = v.ruleset.strikes[k];
  }
  const bool session_css = lobby.active && room.game_active && !lobby.in_match;
  for (int i = 0; i < SESSION_PLAYERS; ++i)
  {
    u16 hp = 0;
    const Rooms::Slot& sl = v.slots[i];
    const auto lock = session_css ? Gprb::Session::GetPlayerLock(i) : std::nullopt;
    if (lock && lock->ready && lock->game == lobby.game)
    {
      hp = static_cast<u16>(lock->port_extra[Gprb::PeerData::PX_HP] << 8 |
                            lock->port_extra[Gprb::PeerData::PX_HP + 1]);
    }
    else if (!lock && sl.player && sl.player->ready && sl.player->hp)
    {
      hp = *sl.player->hp;
    }
    hp = std::min<u16>(hp, Rooms::MAX_PICKED_HP);
    session[sp + SPX_ROOM_HP + 2 * i] = static_cast<u8>(hp >> 8);
    session[sp + SPX_ROOM_HP + 2 * i + 1] = static_cast<u8>(hp);
  }
}

// v12: the shape this machine shows the picture at (Graphics > Aspect Ratio: the window's with
// Stretch to Window, a forced or custom one, else the game's own 16:9), in every LOCAL write. The
// plugin draws for that shape (local_aspect.cpp): Dolphin only says how it shows the picture, and
// with the game's own 16:9 the plugin changes nothing. The match is played with the same 16:9
// cameras on every machine whatever this says (docs/game-code.md, Any screen shape). 0, as the
// game draws it: under a whole-machine session, as potato mode below; with stereoscopy (two
// pictures in one); and without a presenter.
//
// The picture is also saved: a screenshot, a frame dump, a clip or highlight's video. Those are
// given the shape of Graphics > Aspect Ratio too, but never the window's (Presenter::
// ProcessFrameDumping: Stretch to Window counts as Auto there). So while a clip is rendered the
// game is told that shape, the one its video's frames have; and while the game draws for the
// window's shape, DrawsForWindow() says so and a screenshot or frame dump gets the window's.
//
// Graphics > Enhancements > Widescreen Hack widens every perspective projection on the GPU by the
// same window-over-game shape: on top of the plugin's it would widen the picture twice (squeezed
// sideways). While the game draws for the screen's shape, DrawsForScreen() says so and the
// presenter leaves the hack out (Presenter::UpdateDrawRectangle); everywhere else (a pre-v12
// plugin, a whole-machine session, stereoscopy, another game) it works as before.
//
// Brawl's Options > Screen > Standard (this player's, WatchScreenSetting): as offline, the game
// draws a 4:3 picture and Graphics > Aspect Ratio is only the box it is shown in. So the plugin is
// told Force 4:3's shape (Presenter::CalculateStandardAspectRatio) whatever the box: Stretch to
// Window stretches that 4:3 picture across the window (the "4:3 stretched" look), P+'s 69:40 and
// Force 16:9 across a 16:9 box, Custom across its shape, and Force 4:3 and Auto show it as it is
// with bars at the sides (DrawsStandard(): Auto's box is 4:3 then). Not while a clip is rendered:
// its video gets the box's own shape, unstretched, as with Wide. The picture then never has the
// window's shape, so a screenshot is the 4:3 picture as drawn.
static std::atomic<bool> s_draws_for_window{false};
static std::atomic<bool> s_draws_for_screen{false};
static std::atomic<bool> s_draws_standard{false};
static bool s_told_window = false;  // CPU thread: this frame's PutAspect
static bool s_told_screen = false;
static bool s_told_standard = false;

// Brawl's screen setting (Options > Screen) and this player's choice of it (Config::
// ONLINE_SCREEN_STANDARD). The byte (GameSetup's PinScreenSetting: gmGlobalRecord, GameGlobal
// +0x24, +0x810 + 0x28; bit 0x80 16:9) is the game's: the camera is framed with it, so
// every match is played at 16:9 (PinScreenSetting at its start) and the game copies the Wii's
// aspect ratio into it at boot (16:9: the launcher's SYSCONF.IPL.AR). A player picks it only on
// the main menu (muMenuMain's Options > Screen). So a change seen there between two frames of
// that scene is the player's choice, and is kept; and when the main menu comes up (after the boot,
// a match, anything else) the byte is set back to the kept choice, so Options > Screen shows it.
// Setting the byte does not reframe the camera (only the menu's own change does, through
// gfCameraManager's aspect setter), and outside the menu the game reads the byte with the camera
// (a stage's camera is made with it; the plugin's match_hud squeezes its text by it): a Standard
// byte with the 16:9 camera drew Final Destination's backdrop for 4:3 twice over. So as the main
// menu closes the byte is put back to the camera's shape (gfCameraManager +0x738): after a restart
// it was 16:9. Since bug report #1108 the plugin makes the camera the byte's shape on the main menu
// (LocalAspect::frame), so a kept Standard is a 4:3 camera from the first main menu on and the game
// draws its menus and offline matches itself, as offline; the byte then stays as it is here. Not
// while a session runs (its start pins the byte). Never under a whole-machine session.
//
// Wide is bit 0x80 alone (m_isWidescreen: every read of the byte in the DOL is
// `rlwinm rX, rX, 25, 31, 31`); 0x40 is another flag, which the boot sets with it and Options >
// Screen leaves as it is. So only 0x80 is read here, and Standard is put back by clearing 0x80
// alone. Wide is written as the boot and PinScreenSetting write it, 0xC0: the plugin's match_hud
// reads both bits for its text's squeeze. Until bug report #896 both bits were read and cleared:
// once Standard was put back (c0 -> 00), the menu's Wide (00 -> 80) still read as Standard, so it
// was never kept, the 4:3 picture stayed, and the next main menu showed Standard again.
//
// The game also keeps Options > Screen in its save (gmGlobalRecord is the saved record) and
// starts with it, over the Wii's 16:9, and the camera is made from it at boot (fn_80019FEC). So a
// Standard picked in an earlier run of a build (on a build of ours without this watcher, in the
// recomp before its core, or offline) came back at every start with a 4:3 camera, and Options >
// Screen showed Standard, but it was never kept: picking Standard again changed nothing, and the
// plugin drew for the box, a 16:9 picture (bug report #866, REX on EmissaryRecomp: the byte 0x40,
// the menu's own Standard, and a 4:3 camera on the first main menu after the start). The main
// menu coming up with a 4:3 camera is that: our writes never change the camera, a match's setup
// makes it 16:9 (OnlineMatch::setupMatch), and the menu's own change this run is seen anyway. It
// is kept as Standard; the player gets Wide back by picking Wide on the menu, which the game
// saves too. ONLINE_SCREEN_STANDARD is one choice for every build, each build has its own save.
//
// Dolphin's Config > Wii > Aspect Ratio is the same choice (WiiPane; bug report #1108: it was the
// Wii's own, which the launcher sets to 16:9 at every start), picked while no game runs. So the
// choice is read again at every boot, and one the player has made (the key is in Dolphin.ini) wins
// over the save both ways: a kept Wide is written over a save at Standard. Only a player who never
// chose gets the save's.
constexpr u32 GG_RECORD = 0x24;
constexpr u32 RECORD_SCREEN = 0x810 + 0x28;
constexpr u8 SCREEN_WIDE = 0x80;        // the bit the game reads
constexpr u8 SCREEN_WIDE_BOOT = 0xC0;   // 16:9 as the boot writes it
constexpr u32 CAMERA_MANAGER_PTR = 0x8059FFC0;  // gfCameraManager*
constexpr u32 CAMERA_ASPECT = 0x738;            // 16/9 or 4/3 (fn_8001A108)
static std::atomic<bool> s_screen_standard{false};
static bool s_screen_loaded = false;      // CPU thread
static bool s_screen_chosen = false;      // the player has picked Standard or Wide (Dolphin.ini has it)
static bool s_screen_on_menu = false;     // the last frame was on the main menu
static u8 s_screen_seen = SCREEN_WIDE;    // the byte as that frame left it

void WatchScreenSetting(const Core::CPUThreadGuard& guard)
{
  if (!s_screen_loaded)
  {
    s_screen_loaded = true;
    s_screen_standard.store(Config::Get(Config::ONLINE_SCREEN_STANDARD), std::memory_order_relaxed);
    const auto base = Config::GetLayer(Config::LayerType::Base);
    s_screen_chosen = base && base->Exists(Config::ONLINE_SCREEN_STANDARD.GetLocation());
  }
  const Gprb::Guest g(guard.GetSystem().GetMemory());
  const bool on_menu = !Machine::IsArmed() && Gprb::CurrentSceneName(g) == "muMenuMain";
  const bool was_on_menu = s_screen_on_menu;
  s_screen_on_menu = false;
  if (!on_menu && !was_on_menu)
    return;
  const auto gg = g.Ptr32(Gprb::Addr::GAME_GLOBAL_PTR);
  const auto record = gg ? g.Ptr32(*gg + GG_RECORD) : std::nullopt;
  if (!record || !g.Ptr(*record + RECORD_SCREEN, 1))
    return;
  const u32 addr = *record + RECORD_SCREEN;
  u8 screen = R8(guard, addr);
  if (!on_menu)
  {
    // The main menu closed: the byte as the camera is, for the rest of the game to read.
    const auto manager = g.Ptr32(CAMERA_MANAGER_PTR);
    if (!manager || Machine::IsArmed() || Gprb::Session::IsRunning())
      return;
    const float aspect = std::bit_cast<float>(R32(guard, *manager + CAMERA_ASPECT));
    const u8 now = aspect > 1.5f ? static_cast<u8>(screen | SCREEN_WIDE_BOOT) :
                                   static_cast<u8>(screen & ~SCREEN_WIDE);
    if (now != screen)
    {
      PowerPC::MMU::HostWrite<u8>(guard, now, addr);
      INFO_LOG_FMT(NETPLAY, "GameBridge: Options > Screen as the camera is ({:02x} -> {:02x})",
                   screen, now);
    }
    return;
  }
  s_screen_on_menu = true;
  bool standard = s_screen_standard.load(std::memory_order_relaxed);
  if (!was_on_menu)
  {
    // The main menu came up with a 4:3 camera: the game is at Standard on its own, from its save
    // (bug report #866). Kept as this player's choice, as a pick on the menu would be, if they
    // have not made one.
    const auto manager = g.Ptr32(CAMERA_MANAGER_PTR);
    if (!standard && !s_screen_chosen && manager &&
        std::bit_cast<float>(R32(guard, *manager + CAMERA_ASPECT)) < 1.5f)
    {
      standard = true;
      s_screen_chosen = true;
      s_screen_standard.store(true, std::memory_order_relaxed);
      Config::SetBase(Config::ONLINE_SCREEN_STANDARD, true);
      Config::Save();
      NOTICE_LOG_FMT(NETPLAY, "GameBridge: Options > Screen is Standard in the game's save (kept)");
    }
    // Options > Screen as this player chose it. The plugin makes the camera follow.
    if (standard == ((screen & SCREEN_WIDE) != 0))
    {
      const u8 now = standard ? static_cast<u8>(screen & ~SCREEN_WIDE) :
                                static_cast<u8>(screen | SCREEN_WIDE_BOOT);
      PowerPC::MMU::HostWrite<u8>(guard, now, addr);
      INFO_LOG_FMT(NETPLAY, "GameBridge: Options > Screen back to {} ({:02x} -> {:02x})",
                   standard ? "Standard" : "Wide", screen, now);
      screen = now;
    }
    s_screen_seen = screen;
    return;
  }
  if (screen == s_screen_seen)
    return;
  s_screen_seen = screen;
  const bool now_standard = (screen & SCREEN_WIDE) == 0;
  if (now_standard == standard)
    return;
  s_screen_chosen = true;
  s_screen_standard.store(now_standard, std::memory_order_relaxed);
  Config::SetBase(Config::ONLINE_SCREEN_STANDARD, now_standard);
  Config::Save();
  NOTICE_LOG_FMT(NETPLAY, "GameBridge: Options > Screen is now {} (kept)",
                 now_standard ? "Standard" : "Wide");
}

void PutAspect(std::vector<u8>& local)
{
  if (local.size() < L_ASPECT + 4)
    return;
  float aspect = 0.0f;
  bool window = false;
  bool standard = false;
  if (g_presenter && !Machine::IsArmed() &&
      Config::Get(Config::GFX_STEREO_MODE) == StereoMode::Off)
  {
    window = !Gprb::Clip::IsOpen();
    aspect = g_presenter->CalculateDrawAspectRatio(window);
    if (window && s_screen_standard.load(std::memory_order_relaxed))
    {
      standard = true;
      window = false;
      aspect = g_presenter->CalculateStandardAspectRatio();
    }
    if (!(aspect >= 0.25f && aspect <= 8.0f))
      aspect = 0.0f;
  }
  s_told_window = window && aspect != 0.0f;
  s_told_screen = aspect != 0.0f;
  s_told_standard = standard && aspect != 0.0f;
  PutU32(local, L_ASPECT, std::bit_cast<u32>(aspect));
  if (local.size() >= L_STANDARD + 1)
    local[L_STANDARD] = s_told_standard ? 1 : 0;
}

// v11: the launcher's potato mode ([Online] PotatoMode), in the LOCAL writes of the games this
// PC plays or spectates (from its room, the Spectate tab, Multiview). A replay and a highlight or
// clip render always draw the whole stage: `on` false writes 0. Never under a whole-machine session
// (an Other Games room, or the netplay backend): its machines compare all of guest RAM, and what
// potato mode leaves undrawn differs there. (GameBridge does not run under NetPlay at all; that
// hand-off boots the game again, LOCAL zeroed.)
void PutPotato(std::vector<u8>& local, bool on)
{
  if (local.size() >= L_POTATO + 1)
  {
    local[L_POTATO] =
        on && Config::Get(Config::ONLINE_POTATO_MODE) && !Machine::IsArmed() ? 1 : 0;
  }
}

// The launcher's Gecko Codes (Settings > Game), in every LOCAL write. Each changes only what this
// machine draws. None under a whole-machine session, which compares all of guest RAM. Disable
// Screen Shake also in playbacks (clip renders get it off on their command line); the red flash
// only in the games this machine plays (`playing`): it flashes this player's own fighter. Pause
// Behavior: Hold (not a Gecko Code, but the same kind of switch: this player's own START held
// before it pauses) also only there.
void PutCodes(std::vector<u8>& local, bool playing)
{
  if (local.size() < L_CODES + 1)
    return;
  u8 codes = 0;
  if (!Machine::IsArmed())
  {
    if (Config::Get(Config::ONLINE_DISABLE_SCREEN_SHAKE))
      codes |= CODE_NO_SCREEN_SHAKE;
    if (playing && Config::Get(Config::ONLINE_RED_FLASH_L_CANCEL))
      codes |= CODE_RED_FLASH_L_CANCEL;
    if (playing && Config::Get(Config::ONLINE_HOLD_TO_PAUSE))
      codes |= CODE_HOLD_TO_PAUSE;
    if (playing && Config::Get(Config::ONLINE_RESULTS_SCREEN))
      codes |= CODE_RESULTS_SCREEN;
  }
  local[L_CODES] = codes;
}

// The build's places on its screens (GameBuild::Layout, from mm's hello-resp) into the plugin's
// LAYOUT, over the plugin's own (P+'s), when they changed. LAYOUT is in the plugin's own data, which a gameplay session saves
// and restores with the game's, so it is written only on the menus that read it (never in a
// match or on the way into one); both machines of a match are of one build and have the same.
void PutLayout(const Core::CPUThreadGuard& guard, const Located& loc)
{
  if (loc.layout == 0)
    return;
  u32 serial = 0;
  const GameBuild::Layout layout = GameBuild::GetLayout(&serial);
  if (serial == s_layout_serial)
    return;
  const std::string scene = Gprb::CurrentSceneName(Gprb::Guest(guard.GetSystem().GetMemory()));
  if (scene != "muMenuMain" && scene != "scSelctCharacter" && scene != "scSelStage")
    return;
  // Only the groups the build's entry has: the plugin put P+'s places there when it was loaded,
  // and a group without numbers of the build's own stays P+'s.
  using L = GameBuild::Layout;
  // A group past the end of an older plugin's LAYOUT stays its own.
  u32 written = 0;
  for (const auto& [bit, at, count] :
       {std::tuple<u32, size_t, size_t>{L::SSS_LINE, L::SSS_LINE_AT, 5}, {L::CARD_PLATES, L::CARD_PLATES_AT, 3},
        {L::CSS_BAR, L::CSS_BAR_AT, 14}, {L::CSS_BUTTONS, L::CSS_BUTTONS_AT, 28},
        {L::SSS_CARDS, L::SSS_CARDS_AT, 5}, {L::CSS_TEXT, L::CSS_TEXT_AT, 5}, {L::HAZARDS, L::HAZARDS_AT, 1},
        {L::SSS_HINT, L::SSS_HINT_AT, 3}, {L::AUTO_L_CANCEL, L::AUTO_L_CANCEL_AT, 1},
        {L::CARD_RECTS, L::CARD_RECTS_AT, 12}, {L::MK_CLAUSE, L::MK_CLAUSE_AT, 1},
        {L::FINAL_SMASH_GUARD, L::FINAL_SMASH_GUARD_AT, 1}})
  {
    if (!(layout.set & bit) || LAYOUT_VALUES + 4 * (at + count) > loc.layout_size)
      continue;
    for (size_t i = at; i < at + count; ++i)
      W32(guard, std::bit_cast<u32>(layout.values[i]), loc.layout + LAYOUT_VALUES + static_cast<u32>(4 * i));
    written |= bit;
  }
  if (written != 0)
  {
    W32(guard, R32(guard, loc.layout + LAYOUT_SET) | written, loc.layout + LAYOUT_SET);
    W32(guard, serial, loc.layout + LAYOUT_SEQ);
  }
  s_layout_serial = serial;
}

// The build's banned characters into the plugin's BUILD (one of 0x6C bytes or more), on the menus
// (as LAYOUT): the plugin's character select plays the slot's own character for such an L-load,
// and its list of what it locks in (charKinds, which Dolphin's own checks take) leaves them out.
void PutBannedKinds(const Core::CPUThreadGuard& guard, const Located& loc)
{
  if (loc.build == 0 || loc.build_size < BUILD_BANNED_KINDS + 32)
    return;
  u32 serial = 0;
  const GameBuild::BannedKinds kinds = GameBuild::GetBannedKinds(&serial);
  if (serial == s_banned_serial)
    return;
  const std::string scene = Gprb::CurrentSceneName(Gprb::Guest(guard.GetSystem().GetMemory()));
  if (scene != "muMenuMain" && scene != "scSelctCharacter" && scene != "scSelStage")
    return;
  for (u32 i = 0; i < kinds.size(); i += 4)
  {
    const u32 word = (u32{kinds[i]} << 24) | (u32{kinds[i + 1]} << 16) | (u32{kinds[i + 2]} << 8) | kinds[i + 3];
    W32(guard, word, loc.build + BUILD_BANNED_KINDS + i);
  }
  s_banned_serial = serial;
}

// LOCAL's Direct invite bytes. The code is Rooms' canonical one (NormalizeConnectCode: 2-4
// letters, '#', 1-9999); it is checked again here, and anything else leaves the bytes zero (the
// counter still moves, so the game goes to a plain Direct CSS). The launcher's Play unranked /
// Play ranked (`queue` 1 / 2) is a zero prefix with the number 1 / 2: that mode's CSS (a plugin
// without it reads a zero prefix as a plain Direct CSS).
void PutDirectInvite(std::vector<u8>& local, u8 seq, const std::string& code, u8 queue, u8 kind)
{
  local[L_DIRECT_JOIN] = seq;
  for (u32 i = L_DIRECT_PREFIX; i < L_DIRECT_NUMBER + 2; ++i)
    local[i] = 0;
  if (queue != 0)
  {
    // The high byte: a game switch's paired queue (Rooms::QueueSelf), the character to place + 1.
    local[L_DIRECT_NUMBER] = kind;
    local[L_DIRECT_NUMBER + 1] = queue;
    return;
  }
  const auto canon = Rooms::NormalizeConnectCode(code);
  if (!canon || *canon != code)
    return;
  const size_t hash = code.find('#');
  if (hash == std::string::npos || hash > DIRECT_PREFIX_LEN)
    return;
  const int number = std::stoi(code.substr(hash + 1));
  for (size_t i = 0; i < hash; ++i)
    local[L_DIRECT_PREFIX + i] = static_cast<u8>(code[i]);
  local[L_DIRECT_NUMBER] = static_cast<u8>(number >> 8);
  local[L_DIRECT_NUMBER + 1] = static_cast<u8>(number);
}

// ---- Playback (docs/design/replays.md §6, PPOM v8) ----
// The game starts a replay's match as it starts an online one, from SESSION: Dolphin writes the
// recorded SESSION block and asks for the playback with LOCAL's Direct-invite counter (a zero
// prefix and the number 3; a plugin before v8 would open a plain Direct CSS, so it is not asked).
// The plugin then opens the recorded mode's online CSS and leaves it for the match at once.
constexpr u8 PLAYBACK_QUEUE = 3;
constexpr u16 PLAYBACK_MIN_VERSION = 8;
u32 s_playback_serial = 0;  // the replay last asked for
u8 s_playback_bumps = 0;    // LOCAL.directJoin's value since then
bool s_playback_warned = false;
// Frames on the menus that the game's lists lacked an offline replay's stage or fighter, and how many of
// them mean it is not in this game: the plugin looks at its tables again every 64 frames.
u32 s_playback_unlisted = 0;
constexpr u32 PLAYBACK_UNLISTED_FRAMES = 180;

// A desynced game played again (Gprb::Session::Restore) into SESSION: the flag, every present
// player's stocks and damage, and the time limit. Values out of range are clamped (0% for a
// damage that is not a number).
void PutRestore(std::vector<u8>& session, const Gprb::Session::Restore& r)
{
  if (!r.valid || session.size() < SESSION_SIZE_V6)
    return;
  session[SESSION_RESTORE] = 1;
  for (int i = 0; i < SESSION_PLAYERS; ++i)
  {
    const u32 p = S_PLAYERS + i * SP_SIZE;
    if (!session[p + SP_PRESENT])
      continue;
    session[p + SESSION_PLAYER_RESTORE_STOCKS] = std::min(r.stocks[i], Gprb::Session::MAX_RESTORE_STOCKS);
    const float d = r.damage[i] >= 0.0f ? std::min(r.damage[i], Gprb::Session::MAX_RESTORE_DAMAGE) : 0.0f;
    PutU32(session, p + SESSION_PLAYER_RESTORE_DAMAGE, std::bit_cast<u32>(d));
  }
  PutU32(session, SESSION_RESTORE_FRAMES, std::min(r.frames_left, Gprb::Session::MAX_RESTORE_FRAMES));
}

// A player's special-mode picks into SESSION (`out`, SessionSize(version) bytes) at in-game port
// `i`: v9's PortExtra and, for a v13 plugin, the roster's entries 16-49 in RosterMore. A v9-v12
// plugin's PortExtra holds 16: a longer roster is cut there, as that plugin's lock-ins are.
void PutPortExtra(std::vector<u8>& out, int i, Gprb::Session::PortExtra px, u16 version)
{
  if (version < 13)
  {
    px[Gprb::PeerData::PX_ROSTER_COUNT] =
        std::min<u8>(px[Gprb::PeerData::PX_ROSTER_COUNT], Gprb::PeerData::ROSTER_V9);
  }
  std::copy_n(px.begin(), PX_V9, out.begin() + S_EXTRA + i * PX_V9);
  if (version >= 13)
    std::copy_n(px.begin() + PX_V9, PX_MORE, out.begin() + S_MORE + i * PX_MORE);
}

// The recorded SESSION, rebuilt from its fields: a replay is a stranger's file, so every field
// the game reads is range-checked as GameBridge's own writes are, text is cleaned, and everything
// else (the reserved bytes, the elimination order and quits of the match) is zero.
std::vector<u8> PlaybackSession(const std::vector<u8>& rec, u16 version)
{
  std::vector<u8> out(SessionSize(version), 0);
  if (rec.size() < SESSION_SIZE_V5)
    return out;
  const auto text = [&](u32 off, u32 units) {
    for (u32 k = 0; k + 1 < units; ++k)
    {
      const u16 c = static_cast<u16>(rec[off + 2 * k] << 8 | rec[off + 2 * k + 1]);
      if (c == 0)
        break;
      const u16 clean = c < 0x20 || c == 0x7F || (c >= 0x80 && c < 0xA0) ||
                                (c >= 0x202A && c <= 0x202E) || (c >= 0x2066 && c <= 0x2069) ?
                            u16('?') :
                            c;
      out[off + 2 * k] = static_cast<u8>(clean >> 8);
      out[off + 2 * k + 1] = static_cast<u8>(clean);
    }
  };
  const auto team = [](u8 t) { return t < Rooms::NUM_TEAMS ? t : GameSetup::NO_TEAM; };
  out[S_STATE] = 2;  // SS_MATCH_READY
  // (2v2 kept: its match differs from Unranked's, as L+R+A+START takes only the quitter out; a 2v2
  // replay with a quit played back as Unranked ended the game there for everyone and desynced,
  // the user's, 2026-11-03.)
  out[S_MODE] = rec[S_MODE] <= MODE_TEAMS || rec[S_MODE] == MODE_TWOS || rec[S_MODE] == MODE_OFFLINE ?
                    rec[S_MODE] :
                    1;
  out[S_GAME] = rec[S_GAME] ? rec[S_GAME] : 1;
  out[S_LAST_WINNER] = rec[S_LAST_WINNER] < SESSION_PLAYERS || rec[S_LAST_WINNER] >= 0xFE ?
                           rec[S_LAST_WINNER] :
                           0xFF;
  const u16 stage = static_cast<u16>(rec[S_STAGE] << 8 | rec[S_STAGE + 1]);
  if (Gprb::PeerData::ValidStageKind(stage))
  {
    out[S_STAGE] = rec[S_STAGE];
    out[S_STAGE + 1] = rec[S_STAGE + 1];
  }
  out[S_ASL] = rec[S_ASL];
  // (v15's buttons above it; 0 in a replay from before, whose Special had the byte reserved)
  if (version >= 9 && rec.size() >= SESSION_SIZE_V9)
    out[S_ASL_HIGH] = Gprb::Session::AslHigh(Gprb::Session::AslWord(rec[S_ASL], rec[S_ASL_HIGH]));
  out[S_NUM_PLAYERS] = std::min<u8>(rec[S_NUM_PLAYERS], SESSION_PLAYERS);
  for (int i = 0; i < SESSION_PLAYERS; ++i)
  {
    const u32 p = S_PLAYERS + i * SP_SIZE;
    const bool present = rec[p + SP_PRESENT] == 1 && Gprb::PeerData::ValidCharKind(rec[p + SP_KIND]) &&
                         Gprb::PeerData::ValidCostume(rec[p + SP_COSTUME]);
    out[p + SP_PRESENT] = present ? 1 : 0;
    out[p + SP_KIND] = present ? rec[p + SP_KIND] : 0xFF;
    out[p + SP_COSTUME] = present ? rec[p + SP_COSTUME] : 0;
    out[p + SP_TEAM] = team(rec[p + SP_TEAM]);
    text(p + SP_NAME, NAME_LEN);
    text(p + SP_CODE, CODE_LEN);
    out[p + SP_PICKS_STAGE] = rec[p + SP_PICKS_STAGE] ? 1 : 0;
    out[p + SP_ROOM_SLOT] = rec[p + SP_ROOM_SLOT] & 0x1F;
    out[p + SP_ROOM_TEAM] = team(rec[p + SP_ROOM_TEAM]);
    out[p + SP_ROOM_CHAR] = Gprb::PeerData::ValidCharKind(rec[p + SP_ROOM_CHAR]) ? rec[p + SP_ROOM_CHAR] : 0xFF;
    out[p + SP_ROOM_COSTUME] = Gprb::PeerData::ValidCostume(rec[p + SP_ROOM_COSTUME]) ? rec[p + SP_ROOM_COSTUME] : 0;
    if (present)
    {
      std::array<u8, Gprb::Session::PORT_VALUES_SIZE> pv;
      std::copy(rec.begin() + p + SP_PORT_VALUES, rec.begin() + p + SP_PORT_VALUES + pv.size(), pv.begin());
      Gprb::PeerData::SanitizePortValues(pv);
      std::copy(pv.begin(), pv.end(), out.begin() + p + SP_PORT_VALUES);
    }
  }
  out[S_TEAMS] = rec[S_TEAMS] <= TEAMS_COLORS ? rec[S_TEAMS] : TEAMS_LEGACY;
  out[S_ROOM_FLAGS] = rec[S_ROOM_FLAGS] & (RF_IN | RF_PUBLIC | RF_TEAMS | RF_TEAM_COLORS | RF_FRIENDS);
  for (u32 k = 0; k < 4; ++k)
  {
    const u8 c = rec[S_ROOM_CODE + k];
    out[S_ROOM_CODE + k] = (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') ? c : 0;
  }
  out[S_ROOM_HOST] = rec[S_ROOM_HOST] < SESSION_PLAYERS ? rec[S_ROOM_HOST] : 0xFF;
  out[S_ROOM_STATUS] = std::min<u8>(rec[S_ROOM_STATUS], 2);
  out[S_ROOM_MODE] = std::min<u8>(rec[S_ROOM_MODE], 2);
  if (version >= 6 && rec.size() >= SESSION_SIZE_V6)
  {
    std::array<u8, RULES_SIZE> rules;
    std::copy(rec.begin() + S_RULES, rec.begin() + S_RULES + RULES_SIZE, rules.begin());
    const auto bytes = SessionBytes(FromSessionBytes(rules));
    std::copy(bytes.begin(), bytes.end(), out.begin() + S_RULES);
    const u32 rp = S_PLAY;
    if (rec[rp + RP_VALID] == 1)
    {
      out[rp + RP_VALID] = 1;
      const u8 best_of = rec[rp + RP_BEST_OF];
      out[rp + RP_BEST_OF] = best_of == 3 || best_of == 5 || best_of == 7 ? best_of : 0;
      out[rp + RP_CHOICE] = rec[rp + RP_CHOICE] <= (version >= 10 ? CHOICE_ANYONE_PICKS : CHOICE_LOSER_PICKS_LIST) ?
                                rec[rp + RP_CHOICE] :
                                0;
      out[rp + RP_CUSTOM] = rec[rp + RP_CUSTOM] ? 1 : 0;
      for (u32 k = 0; k < 6; ++k)
      {
        const u8 c = rec[rp + RP_CODE + k];
        out[rp + RP_CODE + k] = (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') ? c : 0;
      }
      std::string name;
      for (u32 k = 0; k + 1 < RP_NAME_LEN && rec[rp + RP_NAME + k]; ++k)
        name.push_back(static_cast<char>(rec[rp + RP_NAME + k]));
      WriteUtf8Name(&out[rp + RP_NAME], name, RP_NAME_LEN);
      out[rp + RP_SET_ON] = rec[rp + RP_SET_ON] ? 1 : 0;
      out[rp + RP_SET_GAME] = rec[rp + RP_SET_GAME];
      out[rp + RP_SCORE] = rec[rp + RP_SCORE];
      out[rp + RP_SCORE + 1] = rec[rp + RP_SCORE + 1];
      out[rp + RP_SIDES] = rec[rp + RP_SIDES] & 3;
      out[rp + RP_SIDES + 1] = rec[rp + RP_SIDES + 1] & 3;
      out[rp + RP_SET_FLAGS] = rec[rp + RP_SET_FLAGS] & 7;
      out[rp + RP_SIDE_SLOTS] = rec[rp + RP_SIDE_SLOTS] & 0xF;
      out[rp + RP_SIDE_SLOTS + 1] = rec[rp + RP_SIDE_SLOTS + 1] & 0xF;
      out[rp + RP_WINNER] = rec[rp + RP_WINNER] <= 1 ? rec[rp + RP_WINNER] : 0xFF;
    }
    else
    {
      out[rp + RP_WINNER] = 0xFF;
    }
  }
  if (version >= 7 && rec.size() >= SESSION_SIZE_V7)
    std::copy(rec.begin() + S_STAGES, rec.begin() + SESSION_SIZE_V7, out.begin() + S_STAGES);
  // v9: the special rows (each 0-2) and stamina type (1-5), and every present player's picks.
  if (version >= 9 && rec.size() >= SESSION_SIZE_V9)
  {
    for (u32 k = 0; k < 8; ++k)
      out[S_SPECIAL + SPX_ROWS + k] = rec[S_SPECIAL + SPX_ROWS + k] <= 2 ? rec[S_SPECIAL + SPX_ROWS + k] : 0;
    const u8 type = rec[S_SPECIAL + SPX_ROWS + 8];
    out[S_SPECIAL + SPX_ROWS + 8] = type >= 1 && type <= STAMINA_TYPES ? type : 1;
    for (u32 k = 0; k < BRAWL_RULES_SIZE; ++k)
      out[S_SPECIAL + SPX_BRAWL_RULES + k] = rec[S_SPECIAL + SPX_BRAWL_RULES + k] == 1 ? 1 : 0;
    out[S_SPECIAL + SPX_LEDGE_GRAB_LIMIT] = rec[S_SPECIAL + SPX_LEDGE_GRAB_LIMIT];
    out[S_SPECIAL + SPX_NO_MAX_AURA] = rec[S_SPECIAL + SPX_NO_MAX_AURA] == 1 ? 1 : 0;
    out[S_SPECIAL + SPX_STANDARD_CAMERA] =
        rec[S_MODE] == MODE_OFFLINE && rec[S_SPECIAL + SPX_STANDARD_CAMERA] == 1 ? 1 : 0;
    for (int i = 0; i < SESSION_PLAYERS; ++i)
    {
      if (!out[S_PLAYERS + i * SP_SIZE + SP_PRESENT])
        continue;
      Gprb::Session::PortExtra px{};
      const u32 at = S_EXTRA + i * PX_V9;
      std::copy(rec.begin() + at, rec.begin() + at + PX_V9, px.begin());
      // (A replay recorded with a v9-v12 plugin has 16 at most.)
      if (rec.size() >= SESSION_SIZE)
        std::copy_n(rec.begin() + S_MORE + i * PX_MORE, PX_MORE, px.begin() + PX_V9);
      else
        px[Gprb::PeerData::PX_ROSTER_COUNT] = std::min<u8>(px[Gprb::PeerData::PX_ROSTER_COUNT], Gprb::PeerData::ROSTER_V9);
      Gprb::PeerData::SanitizePortExtra(px);
      PutPortExtra(out, i, px, version);
    }
  }
  // A desynced game played again: the restored values, in the ranges the session takes from a
  // host (Gprb::Session::Restore).
  if (version >= 6 && rec.size() >= SESSION_SIZE_V6 && rec[SESSION_RESTORE] == 1)
  {
    Gprb::Session::Restore r;
    r.valid = true;
    for (int i = 0; i < SESSION_PLAYERS; ++i)
    {
      const u32 p = S_PLAYERS + i * SP_SIZE;
      if (!out[p + SP_PRESENT])
        continue;
      r.stocks[i] = std::min(rec[p + SESSION_PLAYER_RESTORE_STOCKS], Gprb::Session::MAX_RESTORE_STOCKS);
      const u32 d = static_cast<u32>(rec[p + SESSION_PLAYER_RESTORE_DAMAGE]) << 24 |
                    static_cast<u32>(rec[p + SESSION_PLAYER_RESTORE_DAMAGE + 1]) << 16 |
                    static_cast<u32>(rec[p + SESSION_PLAYER_RESTORE_DAMAGE + 2]) << 8 |
                    rec[p + SESSION_PLAYER_RESTORE_DAMAGE + 3];
      r.damage[i] = std::bit_cast<float>(d);
    }
    r.frames_left = static_cast<u32>(rec[SESSION_RESTORE_FRAMES]) << 24 |
                    static_cast<u32>(rec[SESSION_RESTORE_FRAMES + 1]) << 16 |
                    static_cast<u32>(rec[SESSION_RESTORE_FRAMES + 2]) << 8 |
                    rec[SESSION_RESTORE_FRAMES + 3];
    PutRestore(out, r);
  }
  return out;
}

// SKINS' panels and ports (docs/design/skins-library.md §8.1): the other players' skins that this machine
// has on too, as SESSION's players are written. Written when they are not what is there.
using PortSkins = std::array<Online::Skins::Shown, SESSION_PLAYERS>;

void PutPortSkins(const Core::CPUThreadGuard& guard, const Located& loc, const PortSkins& panels,
                  const PortSkins& ports)
{
  if (loc.skins == 0)
    return;
  u32 panel_word = 0, port_word = 0, look_word = 0;
  for (int i = 0; i < SESSION_PLAYERS; ++i)
  {
    panel_word = panel_word << 8 | static_cast<u8>(panels[i].css_slot + 1);
    port_word = port_word << 8 | ports[i].marker;
    look_word = look_word << 8 | ports[i].look;
  }
  if (R32(guard, loc.skins + SK_PANELS) != panel_word)
    W32(guard, panel_word, loc.skins + SK_PANELS);
  if (R32(guard, loc.skins + SK_LOOKS) != look_word)
    W32(guard, look_word, loc.skins + SK_LOOKS);
  if (R32(guard, loc.skins + SK_PORTS) == port_word)
    return;
  W32(guard, port_word, loc.skins + SK_PORTS);
  INFO_LOG_FMT(NETPLAY, "Skins: the players' skins this machine has on: {:08x}", port_word);
}

Online::Skins::Shown ShownSkin(u8 kind, u32 costume, const std::string& ids)
{
  if (costume > Gprb::PeerData::MAX_COSTUME)   // (RANDOM, or an alt costume)
    return {};
  const u8 stock = static_cast<u8>(costume);
  auto shown = Online::Skins::Find(kind, stock, ids).value_or(Online::Skins::Shown{});
  if (shown.look == 0)
    shown.look = Online::Skins::LookOfCostume(kind, stock);
  return shown;
}

// Each player's pick for the CSS and the stage select: a session's lock-ins (Ranked, Direct, 2v2, a set
// between its games), else the room's.
PortSkins PanelSkins(const Gprb::Session::Lobby& lobby, const Rooms::Snapshot& room, bool in_room)
{
  PortSkins out{};
  const bool session = lobby.active && !lobby.pair_room;
  for (int i = 0; i < SESSION_PLAYERS; ++i)
  {
    if (const auto lock = session ? Gprb::Session::GetPlayerLock(i) : std::nullopt)
      out[i] = ShownSkin(lock->char_kind, RandomShown(*lock), lock->skin);
    else if (const auto& pl = in_room ? room.view->slots[i].player : std::nullopt; pl && pl->character)
      out[i] = ShownSkin(*pl->character, pl->costume.value_or(0), pl->skin);
  }
  return out;
}

// The match's.
PortSkins MatchSkins(const Gprb::Session::Lobby& lobby)
{
  PortSkins out{};
  for (int i = 0; lobby.active && lobby.setup_ready && i < SESSION_PLAYERS; ++i)
  {
    const auto& pl = lobby.players[i];
    if (!pl.present)
      continue;
    std::string ids = pl.skin;
    // (A host from before leaves them out of its setup: that player's own lock-in for this game.)
    if (const auto lock = ids.empty() ? Gprb::Session::GetPlayerLock(i) : std::nullopt;
        lock && lock->game == lobby.game && lock->char_kind == pl.char_kind && lock->costume == pl.costume)
      ids = lock->skin;
    out[i] = ShownSkin(pl.char_kind, pl.costume, ids);
    // (This player's own port has its skin from ownSlot: only what it looks like.)
    if (i == lobby.local_port)
      out[i].marker = 0;
  }
  return out;
}

// A recorded match's (a replay, a watched game).
PortSkins PlaybackSkins(const Gprb::Session::PlaybackView& pv, const std::vector<u8>& session)
{
  PortSkins out{};
  for (int i = 0; i < SESSION_PLAYERS; ++i)
  {
    const u32 p = S_PLAYERS + i * SP_SIZE;
    if (session[p + SP_PRESENT])
      out[i] = ShownSkin(session[p + SP_KIND], session[p + SP_COSTUME], pv.skins[i]);
  }
  return out;
}

// The song the next match has to play (a replay's: PlaybackView::song), 0 for none.
void PutSongWanted(const Core::CPUThreadGuard& guard, const Located& loc, u32 song)
{
  if (loc.skins != 0 && R32(guard, loc.skins + SK_SONG_WANTED) != song)
    W32(guard, song, loc.skins + SK_SONG_WANTED);
}

// The time the stage of an offline game's replay is told, the recording's (0: the game's own clock).
void PutStageClock(const Core::CPUThreadGuard& guard, const Located& loc, u64 clock)
{
  if (loc.skins == 0 || loc.skins_size < SKINS_SIZE_OFFLINE)
    return;
  const u32 at = loc.skins + SK_STAGE_TIME_WANTED;
  if (R32(guard, at) != static_cast<u32>(clock >> 32) || R32(guard, at + 4) != static_cast<u32>(clock))
  {
    W32(guard, static_cast<u32>(clock >> 32), at);
    W32(guard, static_cast<u32>(clock), at + 4);
  }
}

void SyncPlayback(const Core::CPUThreadGuard& guard, const Located& loc,
                  const Gprb::Session::PlaybackView& pv)
{
  // Wait for the plugin's first BUILD publish so PeerData holds this build's characters and stages
  // before PlaybackSession checks the recorded SESSION against ValidCharKind / ValidStageKind.
  if (loc.build != 0 && s_build_seq == 0)
    return;
  if (loc.version < PLAYBACK_MIN_VERSION)
  {
    if (!s_playback_warned)
    {
      s_playback_warned = true;
      ERROR_LOG_FMT(NETPLAY, "GameBridge: the game plugin (PPOM v{}) cannot play replays (v{} can)",
                    loc.version, PLAYBACK_MIN_VERSION);
      OSD::AddMessage("This game plugin cannot play replays. Update Brawl Online.",
                      OSD::Duration::VERY_LONG, OSD::Color::RED);
    }
    return;
  }
  if (pv.offline && loc.skins_size < SKINS_SIZE_OFFLINE)
  {
    if (!s_playback_warned)
    {
      s_playback_warned = true;
      ERROR_LOG_FMT(NETPLAY, "GameBridge: the game plugin cannot play an offline game's replay");
      OSD::AddMessage("This game plugin cannot play replays of offline games. Update Brawl Online.",
                      OSD::Duration::VERY_LONG, OSD::Color::RED);
    }
    return;
  }
  // A new replay is asked for once the game can take it: on a menu page or an idle online CSS.
  const u8 screen = R8(guard, loc.local + L_SCREEN);
  if (pv.serial != s_playback_serial && !pv.in_match && (screen == 1 || screen == 2))
  {
    if (pv.in_this_game)
    {
      s_playback_serial = pv.serial;
      ++s_playback_bumps;
      s_playback_unlisted = 0;
      NOTICE_LOG_FMT(NETPLAY, "GameBridge: asking the game to play replay {}", pv.serial);
    }
    else if (++s_playback_unlisted >= PLAYBACK_UNLISTED_FRAMES)
    {
      s_playback_serial = pv.serial;
      s_playback_unlisted = 0;
      const std::string why = "this game does not have the replay's stage or one of its characters";
      Gprb::Session::RefusePlayback(pv.serial, why);
      OSD::AddMessage(fmt::format("This replay cannot be played: {}", why), OSD::Duration::VERY_LONG, OSD::Color::RED);
    }
  }
  std::vector<u8> local(LocalSize(loc.version), 0);
  local[L_STATE] = pv.in_match ? 3 : 2;
  local[L_LOCAL_PORT] = static_cast<u8>(pv.local_port);
  local[L_REMOTE_READY] = 1;
  local[L_DISCONNECTED] = pv.disconnected ? 1 : 0;
  for (u32 i = L_LOCK; i < local.size(); ++i)
    local[i] = R8(guard, loc.local + i);
  PutPotato(local, pv.live);
  PutAspect(local);
  PutCodes(local, false);
  local[L_DESYNCED] = pv.desynced ? 1 : 0;
  local[L_QUIT_LEFT] = pv.quit_left ? 1 : 0;
  local[L_ROOM_JOIN] = 0;
  local[L_ROOM] = 0;
  local[L_ROOM_CREATE] = 0;
  local[L_DIRECT_JOIN] = s_playback_bumps;
  for (u32 i = L_DIRECT_PREFIX; i < L_DIRECT_NUMBER + 2; ++i)
    local[i] = 0;
  local[L_DIRECT_NUMBER + 1] = PLAYBACK_QUEUE;
  WriteBlock(guard, loc.local, local, &s_local_written, &s_local_seq);
  if (pv.in_match)
  {
    s_session_written.clear();
    return;
  }
  const std::vector<u8> session = PlaybackSession(pv.session, loc.version);
  PutPortSkins(guard, loc, {}, PlaybackSkins(pv, session));
  PutSongWanted(guard, loc, pv.song);
  PutStageClock(guard, loc, pv.stage_clock);
  WriteBlock(guard, loc.session, session, &s_session_written, &s_session_seq);
}

// A room's game watched from the room CSS (Online/RoomWatch.h, docs/rooms-game-interface.md
// "Watching the room's game"): the game is still in its room, so LOCAL keeps the room (its phase,
// the launcher's counters) and nothing asks for a playback. Until its match starts SESSION is the
// watched game's, rebuilt as for any replay, with RF_WATCH: the room CSS leaves for it as for the
// room's own game. During the match nothing is written; after it, until the game is back on the
// room CSS, SESSION is the same without RF_WATCH and SS_NONE (no second match starts from it), and
// LOCAL says connected, as after a playback. Back on the room CSS, the room is written as usual.
// Returns false when the room is to be written as usual.
bool SyncRoomWatch(const Core::CPUThreadGuard& guard, const Located& loc,
                   const Gprb::Session::PlaybackView& pv)
{
  const u8 screen = R8(guard, loc.local + L_SCREEN);
  const bool on_css = screen == SCREEN_ROOM_CSS;
  if (!pv.starting && !pv.in_match && !pv.stopping && on_css)
    return false;
  if (loc.version >= 5)
    Rooms::SetScreen(screen);
  const Rooms::Snapshot room = Rooms::GetSnapshot();
  const bool in_room = room.phase == Rooms::Phase::In && room.view.has_value();
  std::vector<u8> local(LocalSize(loc.version), 0);
  local[L_STATE] = pv.in_match ? 3 : on_css ? 0 : 2;
  local[L_LOCAL_PORT] = on_css && in_room ? static_cast<u8>(room.view->you - 1) :
                                            static_cast<u8>(pv.local_port);
  local[L_REMOTE_READY] = on_css ? 0 : 1;
  local[L_DISCONNECTED] = pv.disconnected ? 1 : 0;
  for (u32 i = L_LOCK; i < local.size(); ++i)
    local[i] = R8(guard, loc.local + i);
  PutPotato(local, true);
  PutAspect(local);
  PutCodes(local, false);
  local[L_DESYNCED] = pv.desynced ? 1 : 0;
  local[L_QUIT_LEFT] = pv.quit_left ? 1 : 0;
  local[L_ROOM_JOIN] = room.join_seq;
  local[L_ROOM] = static_cast<u8>(room.phase);
  PutDirectInvite(local, room.direct_seq, room.direct_code, room.direct_queue, room.direct_kind);
  local[L_ROOM_CREATE] = room.create_seq;
  WriteBlock(guard, loc.local, local, &s_local_written, &s_local_seq);
  if (pv.in_match || pv.stopping)
  {
    s_session_written.clear();
    return true;
  }
  std::vector<u8> session = PlaybackSession(pv.session, loc.version);
  if (pv.starting)
  {
    session[S_ROOM_FLAGS] |= RF_IN | RF_WATCH;
  }
  else
  {
    session[S_STATE] = 0;  // SS_NONE
    session[S_ROOM_FLAGS] &= ~RF_WATCH;
  }
  PutPortSkins(guard, loc, {}, pv.starting ? PlaybackSkins(pv, session) : PortSkins{});
  PutSongWanted(guard, loc, pv.starting ? pv.song : 0);
  WriteBlock(guard, loc.session, session, &s_session_written, &s_session_seq);
  return true;
}

// SKINS (Online/Skins.h): this machine's CSS slots that stand for another (the map, whenever the launcher's file
// changed and no match runs).
void PutSkinMap(const Core::CPUThreadGuard& guard, const Located& loc)
{
  if (loc.skins == 0)
    return;
  u32 serial = 0;
  const auto own = Online::Skins::SlotMap(&serial);
  if (serial == s_skins_serial)
    return;
  s_skins_serial = serial;
  const u32 n = static_cast<u32>(std::min<size_t>(own.size(), SK_MAP_SIZE));
  for (u32 i = 0; i < SK_MAP_SIZE; ++i)
  {
    const Online::Skins::Own o = i < n ? own[i] : Online::Skins::Own{};
    W32(guard, u32(o.kind) << 24 | u32(o.slot) << 16 | u32(o.base_slot) << 8 | (o.online ? 1u : 0u),
        loc.skins + SK_MAP + SK_ENTRY * i);
    W32(guard, u32(o.marker) << 24, loc.skins + SK_MAP + SK_ENTRY * i + 4);
  }
  PowerPC::MMU::HostWrite<u8>(guard, static_cast<u8>(n), loc.skins + SK_COUNT);
  W32(guard, R32(guard, loc.skins + SK_SEQ) + 1, loc.skins + SK_SEQ);
}

// Settings > Game > Waiting Room, on the menus of the games this machine plays.
void PutRoomCpu(const Core::CPUThreadGuard& guard, const Located& loc)
{
  if (loc.skins == 0)
    return;
  const int level = Config::Get(Config::ONLINE_ROOM_CPU_LEVEL);
  const int character = Config::Get(Config::ONLINE_ROOM_CPU_CHARACTER);
  const u32 cpu = level >= 0 && level <= 9 ? static_cast<u32>(level + 1) : 0;
  const u32 kind = character == -2 ? 0xFE : character >= 0 && character < 0xFE ? static_cast<u32>(character) : 0xFF;
  const u32 word = cpu << 24 | kind << 16;
  if (R32(guard, loc.skins + SK_ROOM_CPU) != word)
    W32(guard, word, loc.skins + SK_ROOM_CPU);
}

// A skin's pictures (docs/design/skins-library.md §8): when the plugin asks for a port's (picsWant,
// at the match's setup), the skin's pictures file goes into that port's buffer and picsHave says
// so. Only drawing reads them (the plugin's HUD hook), outside every saved region, so a machine
// without the file only shows the stock pictures. A file not there yet is tried again when the
// launcher's skins.json changes (each second at most).
std::array<u32, SESSION_PLAYERS> s_pics_done{};
std::array<u32, SESSION_PLAYERS> s_pics_have{};  // what we wrote to picsHave (a new boot has 0)
std::array<std::string, SESSION_PLAYERS> s_pics_path{};

void SyncSkinPictures(const Core::CPUThreadGuard& guard, const Located& loc)
{
  if (loc.skins == 0 || loc.skins_size < SKINS_SIZE_PICS)
    return;
  const u32 base = R32(guard, loc.skins + SK_PICS_BASE);
  if (base == 0 || (base & 0x1F) != 0 || !IsRam(guard, base, PICS_SIZE * SESSION_PLAYERS))
    return;
  for (u32 p = 0; p < SESSION_PLAYERS; ++p)
  {
    const u32 want = R32(guard, loc.skins + SK_PICS_WANT + 4 * p);
    const std::string path = want ? Online::Skins::PicturesFor(want) : std::string();
    if (want == s_pics_done[p] && path == s_pics_path[p] &&
        R32(guard, loc.skins + SK_PICS_HAVE + 4 * p) == s_pics_have[p])
      continue;
    s_pics_done[p] = want;
    s_pics_path[p] = path;
    std::string bytes;
    bool ok = !path.empty() && File::ReadFileToString(path, bytes) && bytes.size() >= 0x40 &&
              bytes.size() <= PICS_SIZE && bytes.compare(0, 4, "bres") == 0;
    const u32 at = base + p * PICS_SIZE;
    if (ok)
      guard.GetSystem().GetMemory().CopyToEmu(at, bytes.data(), bytes.size());
    else
      W32(guard, 0, at);
    s_pics_have[p] = ok ? want : 0;
    W32(guard, s_pics_have[p], loc.skins + SK_PICS_HAVE + 4 * p);
    if (want)
      INFO_LOG_FMT(NETPLAY, "Skins: port {} plays {}, pictures {} ({} bytes)", p + 1,
                   Online::Skins::Describe((want >> 8) & 0xFF, want & 0xFF, 0), ok ? "in" : "none", ok ? bytes.size() : 0);
  }
}

// The skin of this player's lock-in in the log, once a pick (its fighter, slot and costume).
u32 s_skin_logged = 0;

// A ready lock-in whose name tag the server has not answered about yet (TagCheck.h) is not given to
// the session: not ready, no character, until the answer. It used to go out at once without the
// name and again with it, and where the other player was ready the host set the game up in between:
// a new tag and a quick START played without the tag over the fighter (bug report #1173).
bool s_tag_held = false;

bool HoldForTag(const Gprb::Session::LockIn& l, TagCheck::Answer answer)
{
  bool hold = l.ready && answer == TagCheck::Answer::Wait;
  if (hold)
  {
    // 2v2: a player not ready when the countdown ends is out of the group. Not for a tag.
    const Gprb::Session::Lobby lobby = Gprb::Session::GetLobby();
    hold = !(lobby.twos && lobby.ready_seconds > 0 && lobby.ready_seconds <= 6);
  }
  if (hold != s_tag_held)
  {
    s_tag_held = hold;
    INFO_LOG_FMT(NETPLAY, "GameBridge: {}", hold ? "the lock-in waits for the name tag's check" :
                                                   "the name tag's check is over");
  }
  return hold;
}

void LogPickedSkin(const Core::CPUThreadGuard& guard, const Located& loc, const Gprb::Session::LockIn& l)
{
  if (loc.skins == 0 || !l.ready)
    return;
  const u8 own = R8(guard, loc.skins + SK_OWN_SLOT);
  const u8 offline = own != 0 ? 0 : R8(guard, loc.skins + SK_OFFLINE_SLOT);
  const u8 slot = own != 0 ? own : offline;
  const u32 pick = slot != 0 || !l.skin.empty() ? 1u << 24 | u32(l.char_kind) << 16 | u32(slot) << 8 | l.costume : 0;
  if (pick == s_skin_logged)
    return;
  s_skin_logged = pick;
  if (pick == 0)
    return;
  INFO_LOG_FMT(NETPLAY, "Skins: locked in {}", Online::Skins::Describe(l.char_kind, slot, l.costume));
}

// The SESSION and LOCAL blocks (design 5.2): the game's lock-in to the gameplay session, the
// session's lobby and match setup back to the game.
void SyncSession(const Core::CPUThreadGuard& guard, const Located& loc)
{
  if (const auto pv = Gprb::Session::GetPlaybackView(); pv.active)
  {
    if (!pv.room_watch)
    {
      SyncPlayback(guard, loc, pv);
      return;
    }
    if (SyncRoomWatch(guard, loc, pv))
      return;
  }
  PutSongWanted(guard, loc, 0);
  // Rooms (v5): the game's screen in, the room out (LOCAL and SESSION's spare bytes).
  const bool v5 = loc.version >= 5;
  const Rooms::Snapshot room = Rooms::GetSnapshot();
  const bool in_room = room.phase == Rooms::Phase::In && room.view.has_value();
  const Rooms::Player* me = nullptr;
  if (in_room && room.view->slots[room.view->you - 1].player)
    me = &*room.view->slots[room.view->you - 1].player;
  if (me)
    s_room_team = me->team;
  if (v5)
    Rooms::SetScreen(R8(guard, loc.local + L_SCREEN));

  // The lock-in the game wrote (only the character select writes it).
  const u32 lock = loc.local + L_LOCK;
  const u32 lock_seq = R32(guard, lock + LK_SEQ);
  if (lock_seq != 0)
  {
    Gprb::Session::LockIn l;
    l.ready = R8(guard, lock + LK_READY) != 0;
    l.css = R8(guard, lock + LK_CSS);
    l.char_kind = R8(guard, lock + LK_KIND);
    l.costume = R8(guard, lock + LK_COSTUME);
    l.stage_pick = R16(guard, lock + LK_STAGE);
    // (v15: and the buttons above its byte, which this machine then plays: LockIn::asl_high)
    l.asl_high = loc.version >= 15;
    l.asl = Gprb::Session::AslWord(R8(guard, lock + LK_ASL),
                                   l.asl_high ? R8(guard, loc.local + L_LOCK_ASL_HIGH) : 0);
    l.game = R8(guard, lock + LK_GAME);
    l.team = R8(guard, loc.local + L_LOCK_TEAM);
    for (u32 i = 0; i < l.port_values.size(); ++i)
      l.port_values[i] = R8(guard, loc.local + L_OWN + i);
    l.local_pad = R8(guard, loc.local + L_LOCK_PAD);
    // Set from the controller itself, whatever the game wrote there.
    l.port_values[PV_CONTROLLER] = l.local_pad >= 4 && l.local_pad < 8 ? PV_WII : 0;
    // The tag's name, which goes out only once the server has seen it is no slur (TagCheck.h;
    // HoldForTag below); its controls always do.
    std::u16string tag;
    for (int i = 0; (l.port_values[0] & 1) && i < TAG_CHARS; ++i)
    {
      const u16 c = static_cast<u16>(l.port_values[PV_TAG_NAME + 2 * i] << 8 |
                                     l.port_values[PV_TAG_NAME + 2 * i + 1]);
      if (c == 0)
        break;
      tag.push_back(static_cast<char16_t>(c));
    }
    const TagCheck::Answer tag_answer = TagCheck::Check(tag);
    if (tag_answer != TagCheck::Answer::Show)
      std::fill_n(l.port_values.begin() + PV_TAG_NAME, 2 * TAG_CHARS, u8{0});
    // v9: the special-mode picks (the stamina HP, the All-Star roster), checked as a peer's are.
    if (loc.version >= 9)
    {
      for (u32 i = 0; i < PX_V9; ++i)
        l.port_extra[i] = R8(guard, loc.local + L_OWN_EXTRA + i);
      // v13: the roster's entries 16-49 (a v9-v12 plugin has 16 at most).
      for (u32 i = 0; loc.version >= 13 && i < PX_MORE; ++i)
        l.port_extra[PX_V9 + i] = R8(guard, loc.local + L_OWN_MORE + i);
      Gprb::PeerData::SanitizePortExtra(l.port_extra);
    }
    const u16 hp = static_cast<u16>(l.port_extra[Gprb::PeerData::PX_HP] << 8 |
                                    l.port_extra[Gprb::PeerData::PX_HP + 1]);
    // The skin picked (its slot is this machine's alone; `costume` is the stock one it stands for).
    if (loc.skins != 0 && (l.costume & ~Gprb::PeerData::MAX_COSTUME) == 0)
      l.skin = Online::Skins::IdsForPick(l.char_kind, l.costume, R8(guard, loc.skins + SK_OWN_SLOT));
    LogPickedSkin(guard, loc, l);
    // (On RANDOM the others are not shown the character drawn, so nor its skin.)
    Rooms::SetLocalLock(l.ready, l.game, l.char_kind, RandomShown(l), l.port_values[PV_STOCKS], hp,
                        l.css == Gprb::PeerData::CSS_RANDOM ? std::string() : l.skin);
    if (room.game_active)
    {
      // A room's game is a session of its own: the room's game N (SESSION `game`) is the
      // session's game 1, and the player's colour is the room's.
      // (A set's session plays several games: the room's game N + k is the session's 1 + k.)
      const u8 k = static_cast<u8>(l.game - (room.game & 0xFF));
      l.game = l.game != 0 && k < 32 ? k + 1 : 0;
      l.team = s_room_team;
    }
    // A 2v2 party's pair room: the search's lock-in (for no game, as 2v2's game 1 is readied on
    // the CSS) is the pair room's one match, the session's game 1.
    if (Client::PairRoomSession() && l.ready)
      l.game = 1;
    if (HoldForTag(l, tag_answer))
    {
      Gprb::Session::LockIn none;
      none.port_values[PV_CONTROLLER] = l.port_values[PV_CONTROLLER];
      none.team = l.team;
      none.local_pad = l.local_pad;
      Gprb::Session::SetLocalLock(none);
    }
    else
    {
      Gprb::Session::SetLocalLock(l);
    }
    if (lock_seq != s_lock_seq)
    {
      s_lock_seq = lock_seq;
      if (l.ready)
        SetLastTag(tag);
      std::lock_guard lk(s_mutex);
      if (l.ready && Gprb::PeerData::ValidCharKind(l.char_kind))
        s_last_lock_kind = l.char_kind;
      s_lock_seen.clear();
      s_lock_seen["seq"] = picojson::value(static_cast<double>(lock_seq));
      s_lock_seen["ready"] = picojson::value(l.ready);
      s_lock_seen["char_kind"] = picojson::value(static_cast<double>(l.char_kind));
      s_lock_seen["costume"] = picojson::value(static_cast<double>(l.costume));
      s_lock_seen["stage_pick"] = picojson::value(static_cast<double>(l.stage_pick));
      s_lock_seen["game"] = picojson::value(static_cast<double>(l.game));
      s_lock_seen["pad"] = picojson::value(static_cast<double>(l.local_pad));
      s_lock_seen["team"] = picojson::value(static_cast<double>(l.team));
      s_lock_seen["tag"] = picojson::value((l.port_values[0] & 1) != 0);
    }
  }

  Gprb::Session::Lobby lobby = Gprb::Session::GetLobby();
  // Tests (PPR_TEST_LATE_PEER_GONE=1): the opponent's leave is seen here a frame late, as when it
  // arrives between this read and the frame's Service (bug report #983).
  static const bool s_test_late_gone = std::getenv("PPR_TEST_LATE_PEER_GONE") != nullptr;
  static bool s_test_gone_before = false;
  if (s_test_late_gone)
  {
    const bool gone = lobby.disconnected;
    lobby.disconnected = gone && s_test_gone_before;
    if (gone && !s_test_gone_before)
      WARN_LOG_FMT(NETPLAY, "GameBridge: PPR_TEST_LATE_PEER_GONE: the leave is seen next frame");
    s_test_gone_before = gone;
  }
  std::vector<std::string> names(SESSION_PLAYERS), codes(SESSION_PLAYERS);
  std::string peer_name;
  s_port_names = {};
  s_port_badges = {};
  s_hidden_ports = 0;
  // SESSION's rules: the running session's (its ticket's), else on the room CSS the room's
  // (what the RULES screens show and the next game will play).
  std::optional<MatchRules> rules = in_room ? room.view->rules : std::nullopt;
  bool no_max_aura = false;  // the running session's (MatchInfo::no_max_aura)
  // A 2v2 party's pair room (Client::TickPairRoom): started beside the party's 2v2 search, over
  // once its session ended by itself (a hold START, the partner gone, a desync), when the search
  // ends with it.
  // Its own end first: the partner's search ending with theirs (the same hold START) must not read
  // as their cancel here.
  const std::optional<Match> pair_match = lobby.pair_room ? Client::PairRoomMatch() : std::nullopt;
  // (A session that ended on the partner's leave is not active any more, and still the pair
  // room's. Both machines' matches mark the hold START's quit on the same frame, SESSION's quitBy,
  // and the machine whose session ended first leaves the other's: a quit too, not a lost
  // connection. SESSION is read before this call writes it again.)
  if (lobby.pair_room && (lobby.disconnected || lobby.desynced || lobby.game > 1))
  {
    const bool quit = R8(guard, loc.session + SESSION_QUIT_BY) != 0;
    std::string partner = "your partner";
    for (const auto& p : pair_match ? pair_match->players : std::vector<PlayerInfo>{})
    {
      if (!p.is_local)
        partner = p.display_name;
    }
    const bool gone = !lobby.desynced && (lobby.unheard || (lobby.disconnected && !quit));
    Client::PairRoomOver(lobby.desynced ? fmt::format("Out of sync with {}.", partner) :
                         lobby.unheard  ? fmt::format("Couldn't connect to {}.", partner) :
                         gone           ? fmt::format("Lost the connection to {}.", partner) :
                                          std::string(),
                         gone);
  }
  const bool party_view = in_room && room.view->twos;
  Client::TickPairRoom(party_view && room.view->pair_room,
                       party_view ? room.view->code : std::string());
  if (lobby.active)
  {
    Client::MatchState ms = Client::GetMatchState();
    if (pair_match)
    {
      ms.match = pair_match;
      ms.handoff = "started";
    }
    if (ms.match && ms.handoff == "started")
    {
      rules = ms.match->rules;
      no_max_aura = ms.match->no_max_aura;
      // In-game ports: a 1v1's decider (host) is P1, as in the gameplay session; with more
      // players, and in every room game (ports = slots, the room host deciding from any slot),
      // each sits on its server port (GameplayOnlineBackend). A room's 2-player game once took
      // the decider-first order: after the host left and came back to slot 1, the new host's
      // name was under P1 and theirs under P2 (staging, 2026-10-10).
      std::vector<const PlayerInfo*> order;
      if (ms.match->players.size() > 2 || room.game_active || ms.match->pair_room)
      {
        order.assign(SESSION_PLAYERS, nullptr);
        for (const auto& p : ms.match->players)
        {
          if (p.port >= 1 && p.port <= SESSION_PLAYERS)
            order[p.port - 1] = &p;
        }
      }
      else
      {
        for (const auto& p : ms.match->players)
        {
          if (p.is_local == ms.match->is_host)
            order.insert(order.begin(), &p);
          else
            order.push_back(&p);
        }
      }
      for (size_t i = 0; i < order.size() && i < names.size(); ++i)
      {
        if (!order[i])
          continue;
        // SESSION keeps every name, the same on both machines (the HUD hides a Blind opponent's
        // itself, GameStep hiddenNames); the stage select and the lines get them as this player
        // sees them (Ranked::ShownName: "????").
        names[i] = order[i]->display_name;
        codes[i] = order[i]->connect_code;
        if (i < s_port_names.size())
        {
          s_port_names[i] = Ranked::ShownName(*ms.match, *order[i]);
          s_port_badges[i] = Ranked::ShownBadge(*ms.match, *order[i]);
          if (Ranked::NameHidden(*ms.match, *order[i]))
            s_hidden_ports |= static_cast<u8>(1 << i);
        }
        if (!order[i]->is_local && peer_name.empty())
          peer_name = Ranked::ShownName(*ms.match, *order[i]);
      }
    }
  }

  // The opponent is gone (design 5.6). In a match the game plays the error sound, draws
  // DISCONNECTED in red at the top of its HUD (Slippi's in-game text) and ends the game; on the
  // character select it goes back to its idle prompt without any text, as Slippi does. Dolphin's
  // red OSD message only stands in when the game was in a match and did not show the text itself
  // (an older plugin, or a scene where it cannot draw).
  if (lobby.disconnected && !s_was_disconnected && !lobby.pair_room)
  {
    NOTICE_LOG_FMT(NETPLAY, "GameBridge: the opponent disconnected{}{}",
                   s_was_in_match ? " in a match" : "",
                   lobby.quality_aborted ? " (aborted, the match quality is low)" : "");
    if (lobby.quality_aborted)
    {
      // Ranked's quality abort (Gprb::Session::SetQualityAbort), here or by the opponent: both
      // screens say why under the game's DISCONNECTED, on the OSD and in chat (Slippi's red
      // message); the set is void, or the loss of the player whose own PC or connection it was.
      OSD::AddMessage(Gprb::Session::QUALITY_ABORT_TEXT, 15000, OSD::Color::RED);
      Chat::AddNotice(Gprb::Session::QUALITY_ABORT_TEXT);
    }
    TellRankedPeerGone(lobby);
    s_hud_wait = s_was_in_match ? HUD_WAIT_FRAMES : -1;
  }
  if (s_hud_wait >= 0)
  {
    if (R8(guard, loc.local + L_HUD_DISCONNECTED) != 0)
    {
      s_hud_wait = -1;
    }
    else if (s_hud_wait-- == 0)
    {
      OSD::AddMessage("DISCONNECTED", 5000, OSD::Color::RED);
      ++s_osd_disconnects;
      NOTICE_LOG_FMT(NETPLAY, "GameBridge: the game did not show DISCONNECTED; OSD instead");
    }
  }
  s_was_in_match = lobby.in_match;
  s_was_disconnected = lobby.disconnected;

  // LOCAL: always (it is not part of the rolled-back state).
  std::vector<u8> local(LocalSize(loc.version), 0);
  local[L_STATE] = !lobby.active ? 0 : lobby.in_match ? 3 : lobby.connected ? 2 : 1;
  local[L_LOCAL_PORT] = lobby.active ? static_cast<u8>(lobby.local_port) :
                        in_room      ? static_cast<u8>(room.view->you - 1) :
                                       0xFF;
  local[L_REMOTE_READY] = lobby.remote_ready ? 1 : 0;
  local[L_DISCONNECTED] = lobby.disconnected ? 1 : 0;
  PutU16Text(local, L_PEER_NAME, peer_name, NAME_LEN);
  // Keep the game's lock-in as it is.
  for (u32 i = L_LOCK; i < local.size(); ++i)
    local[i] = R8(guard, loc.local + i);
  if (loc.version >= 14 && !lobby.in_match && !Machine::IsArmed())
    SyncCssPicks(local);
  PutPotato(local, true);
  PutAspect(local);
  PutCodes(local, true);
  PutLayout(guard, loc);
  PutBannedKinds(guard, loc);
  if (!lobby.in_match)
  {
    PutSkinMap(guard, loc);
    PutRoomCpu(guard, loc);
  }
  if (local.size() >= L_READY_PORTS + 1)
  {
    local[L_READY_SECONDS] = lobby.twos ? lobby.ready_seconds : 0;
    local[L_READY_PORTS] = lobby.twos ? lobby.ready_ports : 0;
  }
  // 2: the set's last desync allowed (Gprb::Session::SetDesyncLimit): the game shows "Game
  // cancelled" instead of DESYNC DETECTED (an older plugin shows DESYNC DETECTED).
  local[L_DESYNCED] = lobby.desync_cancelled ? 2 : lobby.desynced ? 1 : 0;
  local[L_QUIT_LEFT] = lobby.quit_left ? 1 : 0;
  // A 2v2 party's pair room whose session is gone (the 2v2 match found, the search ended) while the
  // game may be in its match: the game ends it as a quit's, without DISCONNECTED.
  {
    const bool pair_on = lobby.active && lobby.pair_room;
    const std::string scene = Gprb::CurrentSceneName(Gprb::Guest(guard.GetSystem().GetMemory()));
    if (pair_on && lobby.setup_ready)
      s_pair_game = true;
    else if (!pair_on && scene != "scMelee" && scene != "scMemoryChange")
      s_pair_game = false;
    if (s_pair_game && !pair_on && scene == "scMelee")
      local[L_QUIT_LEFT] = 1;

    // The same for a 2v2 game whose group ended while it loaded (s_twos_loading).
    const bool loading = scene == "scMelee" || scene == "scMemoryChange";
    if (lobby.twos && lobby.active && lobby.setup_ready && !lobby.in_match && !lobby.after_match)
      s_twos_loading = true;
    else if (lobby.in_match || !loading || (s_twos_left && scene != "scMelee"))
      s_twos_loading = false;
    const bool twos_left = s_twos_loading && !lobby.active && scene == "scMelee";
    if (twos_left && !s_twos_left)
      NOTICE_LOG_FMT(NETPLAY, "GameBridge: the 2v2 group ended while its match loaded: leaving the match");
    s_twos_left = twos_left;
    if (twos_left)
      local[L_QUIT_LEFT] = 1;
  }
  // v10: the stage select's cursors: this player's in, the others' out.
  if (loc.version >= 10)
  {
    Gprb::Session::SssCursor own;
    own.on = local[L_OWN_CURSOR + CUR_STATE] == 1 && local[L_OWN_CURSOR + CUR_PAGE] < Gprb::Session::SSS_PAGES;
    if (own.on)
    {
      own.page = local[L_OWN_CURSOR + CUR_PAGE];
      own.turns = local[L_OWN_CURSOR + CUR_TURNS];
      own.x = std::clamp<s16>(static_cast<s16>(local[L_OWN_CURSOR + CUR_X] << 8 | local[L_OWN_CURSOR + CUR_X + 1]),
                              -Gprb::Session::SSS_CURSOR_RANGE, Gprb::Session::SSS_CURSOR_RANGE);
      own.y = std::clamp<s16>(static_cast<s16>(local[L_OWN_CURSOR + CUR_Y] << 8 | local[L_OWN_CURSOR + CUR_Y + 1]),
                              -Gprb::Session::SSS_CURSOR_RANGE, Gprb::Session::SSS_CURSOR_RANGE);
    }
    Gprb::Session::SetLocalSssCursor(own);
    for (int i = 0; i < SESSION_PLAYERS; ++i)
    {
      const auto& c = lobby.sss_cursors[i];
      u8* out = &local[L_CURSORS + i * CURSOR_SIZE];
      std::fill(out, out + CURSOR_SIZE, u8{0});
      if (!c.on || i == lobby.local_port)
        continue;
      out[CUR_STATE] = 1;
      out[CUR_PAGE] = c.page;
      out[CUR_TURNS] = c.turns;
      out[CUR_X] = static_cast<u8>(static_cast<u16>(c.x) >> 8);
      out[CUR_X + 1] = static_cast<u8>(c.x);
      out[CUR_Y] = static_cast<u8>(static_cast<u16>(c.y) >> 8);
      out[CUR_Y + 1] = static_cast<u8>(c.y);
    }
  }
  // The results screen: this player on it, told to the others (the session's players; a room's
  // members through mm, whose session is over by then), and theirs.
  if (local.size() >= L_RESULTS_PORTS + 1)
  {
    const bool results = local[L_RESULTS] == 1;
    Gprb::Session::SetLocalResults(results);
    Rooms::SetResults(results);
    u8 ports = lobby.results_ports;
    for (int i = 0; in_room && i < SESSION_PLAYERS; ++i)
    {
      const auto& pl = room.view->slots[i].player;
      if (pl && pl->results && i != room.view->you - 1)
        ports |= static_cast<u8>(1u << i);
    }
    local[L_RESULTS_PORTS] = ports;
  }
  if (v5)
  {
    local[L_ROOM_JOIN] = room.join_seq;
    local[L_ROOM] = static_cast<u8>(room.phase);
    PutDirectInvite(local, room.direct_seq, room.direct_code, room.direct_queue, room.direct_kind);
    local[L_ROOM_CREATE] = room.create_seq;
  }
  WriteBlock(guard, loc.local, local, &s_local_written, &s_local_seq);

  // SESSION: never while a match runs, so it is the same on every machine for the whole match.
  // (In a 3-4 player match the gone flags and the elimination order change in it.) After a match
  // it is written again in full, which also clears them.
  if (lobby.in_match)
  {
    s_session_written.clear();
    return;
  }
  std::vector<u8> session(SessionSize(loc.version), 0);
  if (lobby.active)
  {
    // The match starts loading only once this player has heard every other one: a joiner that has
    // the host's setup but never heard another player (its connect to them failed) went into the
    // match with its session still connecting, and played it alone, unsynced, when the session gave
    // up (prod 2026-12-07, room WZBV: one player stayed in the match after the others left).
    session[S_STATE] = lobby.setup_ready && lobby.connected ? 2 : 1;
    session[S_MODE] = lobby.pair_room ? MODE_PAIR : s_search_mode;
    session[S_GAME] = static_cast<u8>(lobby.game);
    session[S_LAST_WINNER] = lobby.last_winner;
    session[S_STAGE] = static_cast<u8>(lobby.stage >> 8);
    session[S_STAGE + 1] = static_cast<u8>(lobby.stage);
    session[S_ASL] = Gprb::Session::AslLow(lobby.asl);
    if (loc.version >= 9)
      session[S_ASL_HIGH] = Gprb::Session::AslHigh(lobby.asl);
    // ppom.h: the highest present port + 1, not the number of players. With a gap (a room's P1
    // and P3) the count (2) made the game build its match from P1 and P2 only: one fighter, and
    // the barrier ended the session ("fewer than two players"). Before the setup is decided no
    // player is present: the count, as before.
    int highest = 0;
    for (int i = 0; i < SESSION_PLAYERS; ++i)
    {
      if (lobby.players[i].present)
        highest = i + 1;
    }
    session[S_NUM_PLAYERS] = static_cast<u8>(highest ? highest : lobby.num_players);
    session[S_TEAMS] = !lobby.teams ? 0 : lobby.team_colors ? TEAMS_COLORS : TEAMS_RAINBOW;
    session[S_SETUP_ERROR] = lobby.setup_error;
    for (int i = 0; i < SESSION_PLAYERS; ++i)
    {
      const u32 p = S_PLAYERS + i * SP_SIZE;
      const auto& pl = lobby.players[i];
      session[p + SP_PRESENT] = pl.present ? 1 : 0;
      session[p + SP_KIND] = pl.present ? pl.char_kind : 0xFF;
      session[p + SP_COSTUME] = pl.costume;
      session[p + SP_TEAM] = pl.present && lobby.teams ? pl.team : GameSetup::NO_TEAM;
      session[p + SP_PICKS_STAGE] = (lobby.stage_pickers >> i) & 1;
      PutU16Text(session, p + SP_NAME, names[i], NAME_LEN);
      PutU16Text(session, p + SP_CODE, codes[i], CODE_LEN);
      if (pl.present)
        std::copy(pl.port_values.begin(), pl.port_values.end(), session.begin() + p + SP_PORT_VALUES);
      // v9: their special-mode picks (sanitised on receipt, PeerData::SanitizePortExtra).
      if (pl.present && loc.version >= 9)
        PutPortExtra(session, i, pl.port_extra, loc.version);
    }
  }
  else
  {
    session[S_STAGE] = session[S_STAGE + 1] = 0xFF;
    session[S_LAST_WINNER] = 0xFF;
    for (int i = 0; i < SESSION_PLAYERS; ++i)
      session[S_PLAYERS + i * SP_SIZE + SP_TEAM] = GameSetup::NO_TEAM;
  }
  // A 2v2 party while its 2v2 session runs (docs/design/2v2.md): SESSION is the session's (its four
  // players on their ports), not the party's two panels.
  // (A pair room's session keeps the party's view, with its own mode and game.)
  const bool party_session = in_room && room.view->twos && lobby.active && !lobby.pair_room;
  if (v5 && in_room && !party_session)
    PutRoom(session, room, lobby);
  if (lobby.active && lobby.pair_room)
  {
    session[S_MODE] = MODE_PAIR;
    session[S_GAME] = static_cast<u8>(lobby.game);
  }
  // A 2v2 session outside its matches (Sarah's board, 2026-11-03): the four players' panels on the
  // CSS, as a room's (SESSION's room fields by in-game port), and their next game's teams, read
  // only. RF_TWOS without RF_IN: no room of the game's takes it for its own.
  if (v5 && lobby.active && lobby.twos)
    PutTwosLobby(session, lobby);
  else if (v5 && lobby.active && !in_room && !lobby.setup_ready)
    PutLockedPlayers(session, lobby);
  if (loc.version >= 6 && in_room && !party_session)
  {
    // What the room plays and its set (RoomPlay), for the room CSS.
    const Rooms::View& v = *room.view;
    const u32 p = S_PLAY;
    session[p + RP_VALID] = 1;
    session[p + RP_BEST_OF] = v.ruleset.best_of;
    session[p + RP_CHOICE] = v.ruleset.stage_choice == "strike"           ? CHOICE_STRIKE :
                             v.ruleset.stage_choice == "random"           ? CHOICE_RANDOM :
                             v.ruleset.stage_choice == "loser-picks-list" ? CHOICE_LOSER_PICKS_LIST :
                             v.ruleset.stage_choice == "anyone-picks"     ? CHOICE_ANYONE_PICKS :
                                                                            CHOICE_LOSER_PICKS;
    // A v6 plugin knows choices 0-2 only: loser picks (from the list) shows as loser picks; one
    // before v10 knows no anyone picks.
    if (loc.version < 7 && session[p + RP_CHOICE] == CHOICE_LOSER_PICKS_LIST)
      session[p + RP_CHOICE] = CHOICE_LOSER_PICKS;
    if (loc.version < 10 && session[p + RP_CHOICE] == CHOICE_ANYONE_PICKS)
      session[p + RP_CHOICE] = CHOICE_LOSER_PICKS;
    session[p + RP_CUSTOM] = v.ruleset.code.empty() && v.ruleset.name != "P+ default" ? 1 : 0;
    for (size_t i = 0; i < 6 && i < v.ruleset.code.size(); ++i)
      session[p + RP_CODE + i] = static_cast<u8>(v.ruleset.code[i]);
    WriteUtf8Name(&session[p + RP_NAME], v.ruleset.name, RP_NAME_LEN);
    session[p + RP_WINNER] = 0xFF;
    if (const auto& st = v.set)
    {
      session[p + RP_SET_ON] = 1;
      session[p + RP_SET_GAME] = static_cast<u8>(std::min<u32>(st->game, 0xFF));
      session[p + RP_SCORE] = st->score[0];
      session[p + RP_SCORE + 1] = st->score[1];
      session[p + RP_SIDES] = static_cast<u8>(st->sides[0] - 1);
      session[p + RP_SIDES + 1] = static_cast<u8>(st->sides[1] - 1);
      session[p + RP_SET_FLAGS] = (st->paused ? 1 : 0) | (st->can_resume ? 2 : 0) | (st->finished ? 4 : 0);
      session[p + RP_SIDE_SLOTS] = st->side_slots[0];
      session[p + RP_SIDE_SLOTS + 1] = st->side_slots[1];
      session[p + RP_WINNER] = st->finished ? st->winner : 0xFF;
    }
  }
  // v7: the room's stages (RoomStages), for the loser's stage select and the stage switch.
  if (loc.version >= 7 && in_room && !party_session)
  {
    const Rooms::View& v = *room.view;
    const auto put = [&](u32 off, const std::vector<u16>& ids) {
      for (const u16 id : ids)
      {
        if (id < 0x100)
          session[S_STAGES + off + id / 8] |= static_cast<u8>(1u << (id % 8));
      }
    };
    put(RS_STARTERS, v.ruleset.starters);
    put(RS_COUNTERPICKS, v.ruleset.counterpicks);
  }
  // v10: a session where anyone picks (Direct): the game's flag, and the match's stages as the
  // starters, which START's random stage draws from (as a room's).
  if (loc.version >= 10 && lobby.active && lobby.anyone_picks && !in_room)
  {
    session[S_PLAY + RP_ANYONE_PICKS] = 1;
    for (const u16 id : lobby.stages)
    {
      if (id < 0x100)
        session[S_STAGES + RS_STARTERS + id / 8] |= static_cast<u8>(1u << (id % 8));
    }
  }
  // v6: the session's rules, the same on every machine (each got them from the server with its
  // ticket; the gameplay session compares what the game applied before every match).
  if (loc.version >= 6)
  {
    const auto bytes = SessionBytes(rules);
    std::copy(bytes.begin(), bytes.end(), session.begin() + S_RULES);
  }
  // v9: the special rows and stamina type (the rules'), and on the room CSS the MATCH SETUP page's
  // values and every ready member's picked HP.
  if (loc.version >= 9)
  {
    const auto special = SpecialBytes(rules);
    std::copy(special.begin(), special.end(), session.begin() + S_SPECIAL + SPX_ROWS);
    const auto brawl = BrawlRulesBytes(rules);
    std::copy(brawl.begin(), brawl.end(), session.begin() + S_SPECIAL + SPX_BRAWL_RULES);
    session[S_SPECIAL + SPX_LEDGE_GRAB_LIMIT] = rules ? rules->ledge_grab_limit : 0;
    session[S_SPECIAL + SPX_NO_MAX_AURA] = no_max_aura ? 1 : 0;
    if (in_room && !party_session)
      PutRoomSpecial(session, room, lobby);
  }
  // The next game plays a desynced one again from the state every machine agreed on.
  if (lobby.active && lobby.setup_ready)
    PutRestore(session, lobby.restore);
  PutPortSkins(guard, loc, PanelSkins(lobby, room, in_room), MatchSkins(lobby));
  WriteBlock(guard, loc.session, session, &s_session_written, &s_session_seq);
}
}  // namespace

bool DrawsForWindow()
{
  return s_draws_for_window.load(std::memory_order_relaxed);
}

bool DrawsForScreen()
{
  return s_draws_for_screen.load(std::memory_order_relaxed);
}

bool DrawsStandard()
{
  return s_draws_standard.load(std::memory_order_relaxed);
}

// Quick chat works on the CSS of a room or of a Direct / Unranked / Ranked set, not on the room's
// rules menu (its pages are moved with the D-pad): muSelCharTask (the CSS scene's +0x400) +0x630
// is not 0 while that menu is open (game-code room_play.cpp TASK_RULES_OPEN).
static bool QuickChatCss(const Core::CPUThreadGuard& guard)
{
  // OnlineCss too (the search idle): after a Direct, Unranked or Ranked set the connection is
  // closed but the match's chat stays for gg (Chat.cpp), and quick chat with it. Without a chat
  // the window isn't shown, so the D-pad stays the hand's (QuickChat::SetChatShown).
  const Rooms::Screen screen = Rooms::GetScreen();
  if (screen != Rooms::Screen::Room && screen != Rooms::Screen::OnlineBusy &&
      screen != Rooms::Screen::OnlineCss)
  {
    return false;
  }
  const Gprb::Guest g(guard.GetSystem().GetMemory());
  if (Gprb::CurrentSceneName(g) != "scSelctCharacter")
    return false;
  const auto manager = g.Ptr32(Gprb::Addr::SCENE_MANAGER_PTR);
  const auto scene = manager ? g.Ptr32(*manager + 4) : std::nullopt;
  const auto task = scene ? g.Ptr32(*scene + 0x400) : std::nullopt;
  const auto rules_open = task ? g.U32(*task + 0x630) : std::nullopt;
  return rules_open && *rules_open == 0;
}

// ---- Fresh random seeds outside sessions ----------------------------------------------------------
// Brawl seeds its random generators (g_mtRand, g_mtRandOther, the C library's rand) from the
// console's clock, at boot and when some scenes start, and the character select does not move
// them: the first RANDOM drawn on a character select (a player's, a CPU's, the plugin's lock-in
// draw) follows from that clock. EmissaryRecomp's guest clock is a virtual timeline that starts at
// the same instant at every launch, and a game switch brings back the snapshot's generators as they
// were, so there the same menus drew the same fighter every time (board card, 2026-12-09: a RANDOM
// CPU was always Sheik). So when a character select starts outside every session, the three get
// fresh values from this PC. A match's are the session's (MatchSeeds, at the match's start and its
// barrier, the same on every machine), so this changes nothing a session compares; a whole-machine
// session, a replay or a spectated game keep the game's own. A clock fixed on purpose (Dolphin's
// custom RTC: determinism tests) or the recomp's test seeds (BRAWL_TEST_SEED) keep theirs, and
// PPR_FIXED_SEEDS (any value) turns it off. CPU thread.
static std::string s_seed_scene;              // the scene the last frame ended in
static std::atomic<bool> s_seed_scene_forget{false};  // a boot or a game switch: any scene is new
static void FreshSeedsOutsideSessions(const Core::CPUThreadGuard& guard)
{
  if (s_seed_scene_forget.exchange(false))
    s_seed_scene.clear();
  const std::string scene = Gprb::CurrentSceneName(Gprb::Guest(guard.GetSystem().GetMemory()));
  if (scene == s_seed_scene)
    return;
  s_seed_scene = scene;
  if (scene != "scSelctCharacter")
    return;
  if (Gprb::Session::IsRunning() || Gprb::Session::InMatchSimulation() || Gprb::Session::IsPlayback() ||
      Machine::IsArmed() || Machine::KeepsSessionClock() || NetPlay::IsNetPlayRunning() ||
      Config::Get(Config::MAIN_CUSTOM_RTC_ENABLE) || std::getenv("BRAWL_TEST_SEED") ||
      std::getenv("PPR_FIXED_SEEDS"))
  {
    return;
  }
  std::random_device rd;
  const std::array<u32, 3> seeds = {rd() & 0x7fffffff, rd() & 0x7fffffff, rd()};
  W32(guard, seeds[0], Gprb::Addr::MTRAND_DEFAULT_SEED);
  W32(guard, seeds[1], Gprb::Addr::MTRAND_OTHER_SEED);
  W32(guard, seeds[2], Gprb::Addr::LIBC_RAND_NEXT);
  NOTICE_LOG_FMT(NETPLAY, "GameBridge: fresh random seeds on the character select");
}

namespace
{
// The build's own character list (BUILD) into the character checks, whenever the game wrote it
// anew. CPU thread.
// The build as the plugin found it, once per change, for the log a player sends: which of P+'s
// codes it has, and, when the plugin's contract is not met, what is missing (the game then keeps
// its online modes locked: docs/design/pplus-mods.md section 0).
void LogBuildProfile(const Core::CPUThreadGuard& guard, const Located& located)
{
  if (located.build_size < BUILD_PROFILE + 4)
    return;
  const u32 word = R32(guard, located.build + BUILD_PROFILE);
  static constexpr std::array<const char*, 4> STAGES = {"none known", "P+'s older design",
                                                        "P+ v3.2's", "Project M's"};
  static constexpr std::array<const char*, 4> ALTS = {"none", "P+'s", "hidden alt sets", "?"};
  std::string missing;
  for (const auto& [bit, what] : {std::pair<u32, const char*>{0x100, "the character slot table"},
                                  {0x200, "a stage select it knows"},
                                  {0x400, "the File Patch Code's folder"},
                                  {0x800, "a plugin with this kind of build's code (a test build of "
                                          "PPOnline.rel without one of its switches)"}})
  {
    if (word & bit)
      missing += (missing.empty() ? "" : ", ") + std::string(what);
  }
  // (the plugin's variant: game-code/PPOnline/include/variant.h)
  static constexpr std::array<const char*, 4> PLUGINS = {"pplus", "pex", "rex", "?"};
  NOTICE_LOG_FMT(NETPLAY,
                 "GameBridge: the game's build: stage select {}, alt costumes {}, Code Menu {}, "
                 "alternate stages {}, plugin {}; {}",
                 STAGES[word & 3], ALTS[(word >> 2) & 3], (word & 0x10) ? "yes" : "no",
                 (word & 0x20) ? "yes" : "no", PLUGINS[(word >> 16) & 3],
                 missing.empty() ? "it meets the plugin's contract" :
                                   "online modes locked, missing: " + missing);
}

// scStrap: Brawl's strap screen, and the opening screen of a mod that puts its own there (Brawl
// Minus's). The scene (sora_scene .text+0xF6D0) is a state machine on its +0x28; in state 5 it
// waits for its screen (+0xC, sora_menu_title .text+0x204), whose own state at +0x1D4 stays 6 for
// 1200 frames, counted at +0x1D8, or until a button is pressed from frame 60 on: 7 fades it out.
constexpr u32 STRAP_STATE = 0x28;
constexpr u32 STRAP_WAITS = 5;
constexpr u32 STRAP_SCREEN = 0xC;
constexpr u32 SCREEN_STATE = 0x1D4;
constexpr u32 SCREEN_FRAMES = 0x1D8;
constexpr u32 SCREEN_SHOWN = 6;
constexpr u32 SCREEN_FADES_OUT = 7;
constexpr u32 SCREEN_TAKES_BUTTONS = 60;

// The launcher's playback (a replay, a highlight, a watched game) takes no buttons: the opening
// screen goes as if one was pressed, as soon as the game would take it. Not sooner: sending the
// scene to its clean-up (0x13) as it came up hung the game, Brawl Minus and Project+ alike.
void SkipOpeningScreen(const Core::CPUThreadGuard& guard)
{
  if (!Gprb::Replay::Playback::Following())
    return;
  const Gprb::Guest g(guard.GetSystem().GetMemory());
  if (Gprb::CurrentSceneName(g) != "scStrap")
    return;
  const auto manager = g.Ptr32(Gprb::Addr::SCENE_MANAGER_PTR);
  const auto scene = manager ? g.Ptr32(*manager + 4) : std::nullopt;
  if (!scene || g.U32(*scene + STRAP_STATE) != STRAP_WAITS)
    return;
  const auto screen = g.Ptr32(*scene + STRAP_SCREEN);
  if (!screen || g.U32(*screen + SCREEN_STATE) != SCREEN_SHOWN ||
      g.U32(*screen + SCREEN_FRAMES).value_or(0) < SCREEN_TAKES_BUTTONS)
  {
    return;
  }
  W32(guard, SCREEN_FADES_OUT, *screen + SCREEN_STATE);
  INFO_LOG_FMT(NETPLAY, "GameBridge: playback: past the opening screen");
}

void TakeBuild(const Core::CPUThreadGuard& guard, const Located& located)
{
  if (located.build == 0)
    return;
  const u32 seq = R32(guard, located.build + BUILD_SEQ);
  if (seq == 0 || seq == s_build_seq)
    return;
  std::array<u8, Gprb::PeerData::BUILD_CHAR_KINDS_SIZE> kinds{};
  for (size_t i = 0; i < kinds.size(); ++i)
    kinds[i] = R8(guard, located.build + BUILD_CHAR_KINDS + static_cast<u32>(i));
  std::array<u8, Gprb::PeerData::BUILD_STAGE_KINDS_SIZE> stages{};
  bool any_stage = false;
  if (located.build_size >= BUILD_STAGE_KINDS + stages.size())
  {
    for (size_t i = 0; i < stages.size(); ++i)
    {
      stages[i] = R8(guard, located.build + BUILD_STAGE_KINDS + static_cast<u32>(i));
      any_stage |= stages[i] != 0;
    }
  }
  // The game overwrites the list in place: taken again next frame if it changed meanwhile.
  if (R32(guard, located.build + BUILD_SEQ) != seq)
    return;
  s_build_seq = seq;
  s_session_written.clear();
  LogBuildProfile(guard, located);
  int listed = 0;
  for (const u8 b : kinds)
    listed += std::popcount(b);
  // No character (the game found no slot table: its profile says so): the check stays P+ v3.2's.
  if (listed == 0)
  {
    Gprb::PeerData::ClearBuildCharKinds();
    Gprb::PeerData::ClearBuildStageKinds();
    return;
  }
  Gprb::PeerData::SetBuildCharKinds(kinds);
  // No stage on any page (no tables found): the stage checks keep their own range.
  if (any_stage)
    Gprb::PeerData::SetBuildStageKinds(stages);
  else
    Gprb::PeerData::ClearBuildStageKinds();
  int count = 0, highest = -1;
  for (int k = 0; k < 0x100; ++k)
  {
    if (kinds[static_cast<size_t>(k) >> 3] & (1 << (k & 7)))
    {
      ++count;
      highest = k;
    }
  }
  int stage_count = 0;
  for (const u8 b : stages)
    stage_count += std::popcount(b);
  NOTICE_LOG_FMT(NETPLAY, "GameBridge: the game's build locks in {} characters (kinds up to {:#04x}), {} stages",
                 count, highest, stage_count);
}

void ForgetBuild()
{
  s_build_seq = 0;
  s_layout_serial = 0;  // (another game's block: its LAYOUT is written again)
  s_banned_serial = 0;  // (and its BUILD's banned kinds)
  Gprb::PeerData::ClearBuildCharKinds();
  Gprb::PeerData::ClearBuildStageKinds();
}
}  // namespace

void OnFrameEnd(const Core::CPUThreadGuard& guard)
{
  // The input display (a session's countdown comes here too: its ports then).
  InputView::SampleGuest(Gprb::Session::InputDisplayPorts());
  // (Before the plugin is looked for: the screen is up by then.)
  SkipOpeningScreen(guard);
  // What this frame's LOCAL write told the game (PutAspect); none (no plugin, a pre-v12 one, a
  // netplay session): not for the window.
  s_told_window = false;
  s_told_screen = false;
  s_told_standard = false;
  Common::ScopeGuard told([] {
    s_draws_for_window.store(s_told_window, std::memory_order_relaxed);
    s_draws_for_screen.store(s_told_screen, std::memory_order_relaxed);
    s_draws_standard.store(s_told_standard, std::memory_order_relaxed);
  });
  std::optional<Located> located;
  u64 frame = 0;
  {
    std::lock_guard lk(s_mutex);
    frame = ++s_frames;
    located = s_located;
  }

  // Still valid? One word per frame.
  if (located && (!IsRam(guard, located->block) || R32(guard, located->block) != MAGIC))
  {
    WARN_LOG_FMT(NETPLAY, "GameBridge: PPOM block at {:08x} is gone", located->block);
    located.reset();
    std::lock_guard lk(s_mutex);
    s_located.reset();
    BrawlOnline::GetEngine().SetMailboxRegion(0, 0);
    ForgetBuild();
  }
  if (!located)
  {
    {
      std::lock_guard lk(s_mutex);
      if (s_locate_wait > 0)
      {
        --s_locate_wait;
        return;
      }
      s_locate_wait = LOCATE_RETRY_FRAMES;
      ++s_locate_attempts;
    }
    located = Locate(guard);
    if (!located)
      return;
    NOTICE_LOG_FMT(NETPLAY,
                   "GameBridge: PPOM block at {:08x} (mailbox {:08x}, local {:08x}, session "
                   "{:08x}, module {:08x})",
                   located->block, located->mailbox, located->local, located->session,
                   located->module);
    // Out of rollback state (design 5.2): the mailbox (the game reads it only outside matches)
    // and LOCAL (what differs between the machines), which follows it.
    BrawlOnline::GetEngine().SetMailboxRegion(located->mailbox,
                                              MAILBOX_SIZE + LocalSize(located->version));
    s_session_written.clear();
    s_local_written.clear();
    s_css_picks.reset();
    // The build this game is, for mm (once a boot; before anything the game asks of mm).
    GameBuild::Resolve(GamePath(guard), File::GetUserPath(F_WIISDCARDIMAGE_IDX));
    std::lock_guard lk(s_mutex);
    s_located = located;
  }
  TakeBuild(guard, *located);
  // Options > Screen, this player's own choice of it (before this frame's LOCAL write).
  WatchScreenSetting(guard);

  // The scene, twice a second, for the launcher's Discord activity (Rooms::SetScene): only with
  // the plugin's block found, so only in P+ (another game's memory has no Brawl scene).
  if (frame % 30 == 0)
    Rooms::SetScene(Gprb::CurrentSceneName(Gprb::Guest(guard.GetSystem().GetMemory())));

  // The game idle at its menus (docs/design/game-switch.md §4.3): the engine may keep a snapshot
  // of this build for a later switch to it. Twice a second; never in a session.
  if (frame % 30 == 15 && Rooms::GetScreen() == Rooms::Screen::Menus && !Gprb::Session::IsRunning() &&
      !Machine::IsArmed())
  {
    if (const std::string key = GameBuild::Key(); !key.empty())
      BrawlOnline::GetEngine().AtMenus(key);
  }

  // Quick chat's CSS (Online/QuickChat.h): a room's or a set's CSS with the rules menu closed.
  if (frame % 4 == 0)
    QuickChat::SetOnCss(QuickChatCss(guard));

  // Never during a netplay session: what Dolphin would answer differs between the machines.
  const bool netplay = NetPlay::IsNetPlayRunning();
  {
    std::lock_guard lk(s_mutex);
    if (netplay != s_netplay_paused)
    {
      s_netplay_paused = netplay;
      NOTICE_LOG_FMT(NETPLAY, "GameBridge: servicing {} (netplay {})",
                     netplay ? "paused" : "resumed", netplay ? "running" : "stopped");
    }
  }
  if (netplay || !s_enabled.load())
    return;
  FreshSeedsOutsideSessions(guard);
  SyncSession(guard, *located);
  SyncSkinPictures(guard, *located);
  Service(guard, located->mailbox, located->version);
}

void ApplyMusicOff(const Core::CPUThreadGuard& guard)
{
  // g_sndSystem (the DOL's .sbss, every build) and the music's share of the Sound Balance in it
  // (sndSystem::setBGMVol 0x80077064 multiplies a song's volume by it).
  constexpr u32 G_SND_SYSTEM = 0x805A01D0;
  constexpr u32 SND_MUSIC_SHARE = 0x714;
  if (Config::Get(Config::ONLINE_MUSIC) || Machine::IsArmed())
    return;
  {
    std::lock_guard lk(s_mutex);
    if (!s_located)
      return;
  }
  // The object is in MEM2's sound heap (0x90E60820 on P+ and REX); anything else is not it yet.
  const u32 snd = R32(guard, G_SND_SYSTEM);
  if (snd < 0x90000000 || snd >= 0x94000000 || (snd & 3) != 0 || !IsRam(guard, snd + SND_MUSIC_SHARE))
    return;
  if (R32(guard, snd + SND_MUSIC_SHARE) != 0)
    W32(guard, 0, snd + SND_MUSIC_SHARE);
}

void Reset()
{
  InputView::Reset();
  QuickChat::SetOnCss(false);
  s_draws_for_window.store(false, std::memory_order_relaxed);
  s_draws_for_screen.store(false, std::memory_order_relaxed);
  s_draws_standard.store(false, std::memory_order_relaxed);
  s_screen_on_menu = false;
  s_screen_loaded = false;  // Config > Wii > Aspect Ratio may have changed since the last boot
  // Start watching for user.json at boot, as Slippi does when its EXI device is created: the
  // main menu's first GET_ONLINE_STATUS must already see the login (it comes ~10 s later).
  Client::GetUser();
  // The online connection (hello) and the launcher hand-off (docs/rooms-protocol.md §5).
  Rooms::Start();
  Rooms::OnBoot();
#ifdef USE_UPNP
  // The router's UPnP service, for the searches' port mapping (Matchmaking::StartMatchmaking).
  if (Config::Get(Config::ONLINE_UPNP) && Config::GetChosenAdapterAddress().empty())
    Common::UPnP::StartDiscovery();
#endif
  // An adapter chosen in the launcher: whether it leads to the server (up to 3 s) decides which
  // router that is.
  if (!Config::GetChosenAdapterAddress().empty())
  {
    std::thread([] {
      Common::SetCurrentThreadName("Chosen adapter");
      ChosenAdapter::Current();
#ifdef USE_UPNP
      if (Config::Get(Config::ONLINE_UPNP))
        Common::UPnP::StartDiscovery();
#endif
    }).detach();
  }
  // The matchmaking server's IPv6 address (Online/Ipv6.h), looked up off the searches' path.
  Ipv6::StartDiscovery();
  {
    std::lock_guard lk(s_mutex);
    s_located.reset();
    s_locate_wait = 0;
  }
  BrawlOnline::GetEngine().SetMailboxRegion(0, 0);
  ForgetBuild();
  s_seed_scene_forget = true;
}

void OnGameSwitched()
{
  // The snapshot's random generators are the same at every switch to this game: its character
  // select gets fresh ones, even if the snapshot was made on it.
  s_seed_scene_forget = true;
  // The launcher-Play counter the game in the snapshot has seen (GameSwitchKept::BeforeLoad): put
  // back before this game's first frame writes LOCAL, so only the switch's own paired Play is new.
  if (const std::optional<u8> seq = GameSwitchKept::TakeDirectSeq())
    Rooms::SetDirectSeq(*seq);
  InputView::Reset();
  QuickChat::SetOnCss(false);
  s_draws_for_window.store(false, std::memory_order_relaxed);
  s_draws_for_screen.store(false, std::memory_order_relaxed);
  s_draws_standard.store(false, std::memory_order_relaxed);
  s_screen_on_menu = false;
  Rooms::OnBoot();
  {
    std::lock_guard lk(s_mutex);
    s_located.reset();
    s_locate_wait = 0;
  }
  BrawlOnline::GetEngine().SetMailboxRegion(0, 0);
  ForgetBuild();
}

void SetEnabled(bool enabled)
{
  s_enabled = enabled;
}

u32 SessionAddress()
{
  std::lock_guard lk(s_mutex);
  return s_located ? s_located->session : 0;
}

u32 SessionSize()
{
  std::lock_guard lk(s_mutex);
  return s_located ? SessionSize(s_located->version) : 0;
}

u32 SongPickedAddress()
{
  std::lock_guard lk(s_mutex);
  return s_located && s_located->skins ? s_located->skins + SK_SONG_PICKED : 0;
}

u32 StageTimeAddress()
{
  std::lock_guard lk(s_mutex);
  return s_located && s_located->skins && s_located->skins_size >= SKINS_SIZE_OFFLINE ?
             s_located->skins + SK_STAGE_TIME :
             0;
}

std::vector<u8> OfflineSession(const Gprb::OfflineMatch::Setup& setup, bool special)
{
  namespace OM = Gprb::OfflineMatch;
  u16 version = 0;
  {
    std::lock_guard lk(s_mutex);
    if (!s_located)
      return {};
    version = s_located->version;
  }
  std::vector<u8> out(SessionSize(version), 0);
  const auto& mm = setup.mode_melee;
  const auto& rule = setup.set_rule;
  if (mm.size() < OM::MODE_MELEE_SIZE || rule.size() < OM::SET_RULE_SIZE || version < 9)
    return out;
  const bool teams = mm[0x13] != 0;
  out[S_STATE] = 2;  // SS_MATCH_READY
  out[S_MODE] = MODE_OFFLINE;
  out[S_GAME] = 1;
  out[S_LAST_WINNER] = 0xFF;
  out[S_STAGE] = mm[0x1A];
  out[S_STAGE + 1] = mm[0x1B];
  out[S_NUM_PLAYERS] = SESSION_PLAYERS;
  out[S_TEAMS] = teams ? TEAMS_LEGACY : 0;
  out[S_ROOM_HOST] = 0xFF;
  for (int i = 0; i < SESSION_PLAYERS; ++i)
  {
    const u8* pl = mm.data() + OM::MM_PLAYERS + i * OM::MM_PLAYER_SIZE;
    const u32 p = S_PLAYERS + i * SP_SIZE;
    const bool present = pl[OM::PI_STATE] <= OM::STATE_CPU;
    out[p + SP_PRESENT] = present ? 1 : 0;
    out[p + SP_KIND] = present ? pl[OM::PI_KIND] : 0xFF;
    out[p + SP_COSTUME] =
        present ? static_cast<u8>((pl[OM::PI_COLOR_NO] <= Gprb::PeerData::MAX_COSTUME ? pl[OM::PI_COLOR_NO] : 0) |
                                  (setup.alts[i] == 1 ? 0x40 : setup.alts[i] == 2 ? 0x80 : 0)) :
                  0;
    // (A team byte the game has no colour for is the first's: the plugin takes the three there are.)
    out[p + SP_TEAM] = !teams || !present ? GameSetup::NO_TEAM : pl[OM::PI_TEAM] < Rooms::NUM_TEAMS ? pl[OM::PI_TEAM] : 0;
    out[p + SP_ROOM_TEAM] = GameSetup::NO_TEAM;
    out[p + SP_ROOM_CHAR] = 0xFF;
    if (present && !setup.rosters[i].empty())
    {
      Gprb::Session::PortExtra px{};
      const size_t n = std::min(setup.rosters[i].size(), Gprb::PeerData::ROSTER_MAX);
      px[Gprb::PeerData::PX_ROSTER_COUNT] = static_cast<u8>(n);
      for (size_t k = 0; k < n; ++k)
        std::copy_n(setup.rosters[i][k].begin(), 4, px.begin() + Gprb::PeerData::PX_ROSTER + 4 * k);
      PutPortExtra(out, i, px, version);
    }
  }
  MatchRules rules{};
  rules.style = std::min<u8>(rule[2] & 7, MatchRules::STYLE_COIN);
  rules.stocks = std::clamp<u8>(rule[4], 1, 99);
  rules.time_minutes = std::min<u8>(rule[8], 99);
  if (rules.style == MatchRules::STYLE_COIN)
    rules.time_minutes = std::max<u8>(rules.time_minutes, 1);
  rules.damage_ratio = std::clamp<u8>(rule[6], 5, 20);
  rules.team_attack = rule[9] != 0;
  rules.pause_normal = true;
  rules.item_frequency = std::min<u8>(mm[0x16], 3);
  rules.hazards = (mm[0x29] & 0x20) == 0;
  const auto bytes = SessionBytes(rules);
  std::copy(bytes.begin(), bytes.end(), out.begin() + S_RULES);
  for (u32 k = 0; k < 8 && special; ++k)
    out[S_SPECIAL + SPX_ROWS + k] = rule[0x18 + k] <= 2 ? rule[0x18 + k] : 0;
  out[S_SPECIAL + SPX_ROWS + 8] = rule[7] < STAMINA_TYPES ? static_cast<u8>(rule[7] + 1) : 1;
  out[S_SPECIAL + SPX_STANDARD_CAMERA] = setup.standard_camera ? 1 : 0;
  return out;
}

void SetHandOff(bool hand_off)
{
  s_hand_off = hand_off;
}

u8 LastLockKind()
{
  std::lock_guard lk(s_mutex);
  return s_last_lock_kind;
}

void PollLauncherFile(const std::string& online_dir)
{
  const std::string path = online_dir + "waiting-room.json";
  if (!File::Exists(path))
    return;
  std::string text;
  const bool read = File::GetSize(path) <= 4096 && File::ReadFileToString(path, text);
  File::Delete(path, File::IfAbsentBehavior::NoConsoleWarning);
  picojson::value v;
  if (!read || !picojson::parse(v, text).empty() || !v.is<picojson::object>())
  {
    WARN_LOG_FMT(BRAWLBACK, "waiting-room.json unreadable or not a JSON object: ignored");
    return;
  }
  const auto& o = v.get<picojson::object>();
  const auto number = [&](const char* key) -> std::optional<double> {
    const auto it = o.find(key);
    return it != o.end() && it->second.is<double>() ? std::optional(it->second.get<double>()) : std::nullopt;
  };
  const auto level = number("cpuLevel"), character = number("cpuCharacter");
  if (number("version") != 1.0 || !level || *level < -1 || *level > 9 || !character || *character < -2 ||
      *character > 0xFD)
  {
    WARN_LOG_FMT(BRAWLBACK, "waiting-room.json: not version 1 with cpuLevel and cpuCharacter: ignored");
    return;
  }
  INFO_LOG_FMT(BRAWLBACK, "launcher: waiting room cpu level {} character {}", *level, *character);
  Config::SetBaseOrCurrent(Config::ONLINE_ROOM_CPU_LEVEL, static_cast<int>(*level));
  Config::SetBaseOrCurrent(Config::ONLINE_ROOM_CPU_CHARACTER, static_cast<int>(*character));
}

picojson::object Status()
{
  std::lock_guard lk(s_mutex);
  picojson::object o;
  o["enabled"] = picojson::value(s_enabled.load());
  o["hand_off"] = picojson::value(s_hand_off.load());
  o["found"] = picojson::value(s_located.has_value());
  // The build's key for mm (GameBuild), once the block was found and the build resolved.
  o["build"] = picojson::value(GameBuild::Key());
  if (s_located)
  {
    o["block"] = picojson::value(static_cast<double>(s_located->block));
    o["mailbox"] = picojson::value(static_cast<double>(s_located->mailbox));
    o["mailbox_size"] = picojson::value(static_cast<double>(MAILBOX_SIZE));
    o["local"] = picojson::value(static_cast<double>(s_located->local));
    o["session"] = picojson::value(static_cast<double>(s_located->session));
    o["session_seq"] = picojson::value(static_cast<double>(s_session_seq));
    o["local_seq"] = picojson::value(static_cast<double>(s_local_seq));
    o["lock_in"] = picojson::value(s_lock_seen);
    o["module"] = picojson::value(static_cast<double>(s_located->module));
  }
  o["module_id"] = picojson::value(static_cast<double>(PPOM_MODULE_ID));
  o["frames"] = picojson::value(static_cast<double>(s_frames));
  o["locate_attempts"] = picojson::value(static_cast<double>(s_locate_attempts));
  o["netplay_paused"] = picojson::value(s_netplay_paused);
  o["requests"] = picojson::value(static_cast<double>(s_requests));
  o["responses"] = picojson::value(static_cast<double>(s_responses));
  o["lost"] = picojson::value(static_cast<double>(s_lost));
  o["deferred_frames"] = picojson::value(static_cast<double>(s_deferred_frames));
  o["osd_disconnects"] = picojson::value(static_cast<double>(s_osd_disconnects.load()));
  picojson::object by_cmd;
  for (const auto& [cmd, n] : s_by_cmd)
    by_cmd[CmdName(cmd)] = picojson::value(static_cast<double>(n));
  o["by_cmd"] = picojson::value(by_cmd);
  o["last_request"] = picojson::value(s_last_request);
  o["last_response"] = picojson::value(s_last_response);
  return o;
}
}  // namespace Online::GameBridge
