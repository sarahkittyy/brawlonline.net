import type { ClipHotkey } from "@common/clip_hotkey";
import type { InputDisplaySettings } from "@common/input_display";
import type { ModBuild, ModsController } from "@dolphin/mods/types";
import type { ManualClip } from "@replays/highlights/types";

/**
 * Stored account information (for multi-account support)
 */
export interface StoredAccount {
  id: string; // account uid from the accounts service
  email: string;
  displayName: string;
  displayPicture: string;
  lastActive: Date;
}

/**
 * Account data structure
 */
export interface AccountData {
  activeId: string | null;
  list: StoredAccount[];
}

/**
 * The theme picker's font (Settings > Appearance > Theme Color): Brawl's own, the system's, TF2 Build (carried by the
 * launcher), or "family:<name>", an installed font the player picked (Pick Your Own).
 */
export type LauncherFont = "game" | "system" | "tf2" | `family:${string}`;

/** Game > "Ranked Opponent" (card 2177): what a Ranked match shows of the opponent. */
export type RankedOpponentView = "full" | "nameOnly" | "blind";

/**
 * Settings Schema
 * This is the single source of truth for all application settings
 */
/** A UDP port the player forwarded (src-tauri/crates/common/src/manual_port.rs). */
export type ManualPortSettings = { enabled: boolean; port: number };

/**
 * Who the player fights while Unranked or Ranked searches: the Sandbag, or a CPU of a level (0 stands still) and a
 * character (gmCharacterKind, WAITING_ROOM_RANDOM or WAITING_ROOM_SAME). src-tauri/crates/common/src/waiting_room.rs.
 */
export type WaitingRoomSettings = { cpu: boolean; level: number; character: number };
export const WAITING_ROOM_RANDOM = -1;
export const WAITING_ROOM_SAME = -2;

export interface SettingsSchema {
  // Path settings
  isoPath: string | null;
  rootSlpPath: string;
  extraSlpPaths: string[];

  // Behavior settings
  enableNetplayReplays: boolean;
  useMonthlySubfolders: boolean;
  launchGameOnPlay: boolean;
  // "Play Project+ with": the netplay Dolphin, or EmissaryRecomp (dolphin/emissary, a native Brawl
  // with Brawl Online's rollback) once it is installed. Other Games always play in Dolphin.
  playProjectPlusWith: "dolphin" | "emissary";
  // The game the whole client is switched to (the logo's menu; common/online_games.ts): mm's id
  // of it, "pplus" for Project+. Play, the queues and the Ranked views are that game's.
  onlineGame: string;
  // Settings > Add-ons > EmissaryRecomp: "Update automatically".
  emissaryAutoUpdate: boolean;
  // Settings > Add-ons > Brawlback: Unranked also searches Brawlback's matchmaking (dolphin/brawlback),
  // once a Brawlback account is connected and its Dolphin is downloaded.
  brawlbackCrossplay: boolean;
  // Settings > Add-ons > Brawlback: "Hide Brawlback on homepage": Home's Brawlback button (and the lines under
  // Unranked's row) are not shown. Unranked's search is the switch above's alone.
  hideBrawlbackOnHome: boolean;
  /**
   * The player answered "How do you want to play?" (docs/design/every-game.md §4): once, on the first start and once
   * for everyone after the update that brought it.
   */
  howToPlayAsked: boolean;
  // Settings > Add-ons > Brawlback, as Brawlback's own client has them (its "Advanced settings"): the input delay of
  // its matches (null = its Dolphin's own, from the ping; else 0-10 frames, the ticket's `input_delay_override`),
  // the buffer frames (null = its Dolphin's own; else 1-10, proposed as `rollback_window_override` with each search
  // and room join) and the highest ping its connection check accepts (ms).
  brawlbackDelay: number | null;
  brawlbackBuffer: number | null;
  brawlbackMaxPing: number;
  autoUpdateLauncher: boolean;

  // "Hardware Acceleration": the launcher draws with the graphics card. Read once at start
  // (src-tauri/app/src/adapters.rs).
  hardwareAcceleration: boolean;

  // Online: the input delay of the player's own inputs (common/input_delay.ts): a profile (0 Normal, -1 Aggressive,
  // -2 Smooth), 1-8 frames, -3 for 0 frames, or -4 Match Offline. Synced to Dolphin.ini `[Online] InputDelay` as the
  // game takes it (Match Offline as its frames).
  inputDelay: number;
  // A stored 2 frames became Match Offline (SettingsManager.splitMatchOffline): done once, on the first start of a
  // launcher with Match Offline as its own setting.
  matchOfflineSplit: boolean;

  // Settings > Game > Input Delay's "Offline" switch (common/input_delay.ts): offline play gets a delay that makes it
  // feel like the player's online games. On by default. Dolphin.ini `[Online] OfflineInputDelay` has the frames.
  offlineInputDelay: boolean;
  // The delay the player's last online game played, in frames (game-status.json `inputDelay.current`), null before
  // the first: what offline matches on Automatic.
  lastOnlineInputDelay: number | null;

  // Online: the game's music in matches and menus. Synced to Dolphin.ini `[Online] Music`.
  enableMusic: boolean;

  // "Background Audio": the game heard while its window is not in focus (off: silent then). Dolphin.ini `[DSP]
  // BackgroundAudio` of both Dolphins and EmissaryRecomp's Config.toml `[audio] background_audio`.
  backgroundAudio: boolean;

  // Online: "Disable Chat": no chat window in the game at all (rooms, menus, matches). Synced to
  // Dolphin.ini `[Online] DisableChat`.
  disableChat: boolean;

  // Settings > Social > Quick Chat (common/quick_chat.ts): the 16 D-pad messages, group then direction,
  // "" for none (DEFAULT_QUICK_CHAT until the player changes one). Written to the netplay online folder's quick-chat.json, which a running game re-reads.
  quickChat: string[];

  // "Potato mode": matches draw less (no shadows, no stage backgrounds) for a PC that can't hold
  // 60 fps; what each player's game simulates is unchanged, so it plays online against anyone
  // (docs/game-code.md, Potato mode). Synced to Dolphin.ini `[Online] PotatoMode`.
  potatoMode: boolean;

  // Gecko Codes > "Disable Screen Shake": the picture does not shake with the camera's quakes (not
  // in rendered clips); only this player's picture changes (docs/game-code.md, Gecko Codes). Synced
  // to Dolphin.ini `[Online] DisableScreenShake` of both Dolphins.
  disableScreenShake: boolean;

  // Gecko Codes > "Red Flash on L-Cancel Failure": this player's fighter flashes red on a missed
  // L-cancel, in the games this PC plays (docs/game-code.md, Gecko Codes). Synced to the netplay
  // Dolphin.ini `[Online] RedFlashLCancel`.
  redFlashLCancel: boolean;

  // Game > "Pause Behavior": Hold (true) or Press (false, the default). With Hold this player's START
  // pauses only once held 50 frames (P+'s Hold START), whatever the room's or mode's pause rule; the
  // others pause as the rule says. Unranked and 2v2 have no pause, only the quit hint on this
  // player's screen, which Hold shows the same way (docs/game-code.md, Pause Behavior: Hold).
  // Synced to the netplay Dolphin.ini `[Online] HoldToPause`.
  holdToPause: boolean;

  // Game > "Results Screen" (off by default): Brawl's results screen after this player's online matches, before the
  // character select. Synced to the netplay Dolphin.ini `[Online] ResultsScreen`.
  resultsScreen: boolean;

  // Game > "Waiting Room". Synced to the netplay Dolphin.ini `[Online] WaitingRoomCpuLevel` and
  // `WaitingRoomCpuCharacter`; a running game takes it from its next waiting room.
  waitingRoom: WaitingRoomSettings;

  // Game > "Ranked Opponent" (card 2177): what a Ranked match shows of the opponent. "full" (the
  // default): their name and their rank badge on the stage select; "nameOnly": their name, no badges
  // (this player's own neither); "blind": no badges, the opponent named ????, "[Hidden]" under their
  // damage. Room sets always show names. Synced to the netplay Dolphin.ini `[Online] RankedOpponent`.
  rankedOpponent: RankedOpponentView;

  // Online: "Show my games on the Spectate tab" (docs/design/spectating.md): this player's game
  // uploads its games' inputs for spectators (Ranked's always, listed only when a player allows
  // it). Synced to Dolphin.ini `[Online] StreamGames`.
  enableStreamGames: boolean;

  // Online: "Network for online games": "" = automatic (the way to the internet), else one of the
  // PC's addresses as "a.b.c.d/prefix", a VPN adapter's such as ZeroTier's, which friends in
  // Direct and rooms on the same network reach this PC by. Synced to Dolphin.ini `[Online]
  // ForceLanIP` and `LanIP` (Config::GetChosenNetwork).
  netplayNetwork: string;

  // Online: "Manual Port Forward": the UDP port the player forwarded on their router to this PC. The game uses it while
  // it is open from the outside, and plays as with this off when it is not. Synced to Dolphin.ini `[Online]
  // ForceNetplayPort` and `NetplayPort`.
  manualPortForward: ManualPortSettings;

  // Spectating: "Close Dolphin after a spectated game ends" (docs/design/spectating.md §6.2): at a stream's end the
  // playback Dolphin holds the last frame for 5 s, then closes. Auto play overrides it.
  closeDolphinAfterSpectating: boolean;

  // Spectating: "Save Spectated Games" (docs/design/spectating.md §6.1): a spectated game watched to its end is copied
  // to <Root Replay Folder>/Spectated.
  saveSpectatedGames: boolean;

  // "Input Display" (common/input_display.ts, card 775): the player's controller drawn over the
  // game, where the preview put it. Synced to Dolphin.ini `[Online] InputDisplay*` (netplay and
  // playback: replays and spectated games show every player's), and to a running game at once.
  inputDisplay: InputDisplaySettings;

  // Clips (DESIGN.md, the user 2026-10-20): "Manual Clip Hotkey" (Project Clippi's button-input
  // highlights, found after the game in the replay's recorded pads; L+R+Z until 2026-11-03's
  // Configure): on or off, and every hotkey set with when (@common/clip_hotkey, empty = L+R+Z);
  // the hotkey now goes to Dolphin.ini `[Online] ClipHotkey` (0 when off) for the game's "Clip Saved";
  // "Disable automatic highlight detection"; where rendered videos go (null = <rootSlpPath>/Highlights).
  clipOnLrz: boolean;
  clipHotkeys: ClipHotkey[];
  disableHighlightDetection: boolean;
  clipsFolder: string | null;
  /** The rendered videos' height: 480, 720 (the default), 1080 or 1440 (@common/clip_resolution). */
  clipResolution: number;
  /** Replays > Highlights' starred rows, by favoriteKey (src/renderer/.../highlights/favorites.ts): replay path, kind, start frame. */
  favoriteHighlights: string[];
  /** Replays' starred games, by path (src/renderer/pages/match_history/favorite_replays.tsx). */
  favoriteReplays: string[];
  /** Replays > Highlights > Manual Clips: the seek bar's clips (replays/highlights/manual_clips.ts), oldest first. */
  manualClips: ManualClip[];
  /** The hotkey clips removed from the lists: replay path, start frame, end frame (src/renderer/.../highlights/hotkey_clips.ts). */
  removedHotkeyClips: string[];

  // Dolphin settings: the executable of our Dolphin build (null = default, see dolphin/install/paths.ts)
  netplayDolphinPath: string | null;
  playbackDolphinPath: string | null;

  // Where the game files are (the netplay folder: Dolphin, its User folder, P+'s files, the patched
  // SD card; null = <userData>/netplay). Only DolphinManager.moveGameFiles changes it, after moving them.
  gameFilesFolder: string | null;

  // The Brawl Online folder (dolphin_install's main_folder.rs): the folder the player chose to keep
  // the game files and the replays in, null until they choose one (everything where it was). Only
  // DolphinManager.moveMainFolder changes it, after moving them.
  mainFolder: string | null;

  // Appearance settings
  enableRankDisplay: boolean;

  // Sounds for chat messages and invites (the bell next to the settings gear) and their volume, 0-100.
  notificationSounds: boolean;
  notificationVolume: number;

  // The launcher's interface size in percent (one of common/interface_zoom.ts's levels); Ctrl +/-/0 and Ctrl + wheel change it.
  interfaceZoom: number;

  // The player's theme colour (Settings > Appearance > Theme Color), "#rrggbb"; null = the default look (grey,
  // or P+'s own menu colours once the disc and card are set up). renderer/styles/theme_color.ts derives the rest.
  themeColor: string | null;

  // The launcher's font, chosen in the theme picker (Settings > Appearance > Theme Color): "game" = Brawl's menu
  // font from the player's disc and card (the system font until they are set up), "system" = the system font,
  // "family:<name>" = an installed font the player picked; for the body text only: titles keep Brawl's title font
  // (renderer/styles/game_theme.tsx).
  launcherFont: LauncherFont;

  // Settings > Appearance > Disable Animations: the launcher draws every change at once, with no fades, slides,
  // pulses or glows (renderer/lib/motion/animations_off.ts; loading spinners still turn).
  disableAnimations: boolean;

  // Settings > Social: the player's Discord activity (social/discord): shown at all, with the other players'
  // names, with the Join their room / Watch their game buttons.
  discordActivity: boolean;
  discordShowPlayers: boolean;
  discordButtons: boolean;
}

/**
 * Root-level app settings that aren't nested under "settings"
 */
export interface RootSettingsSchema {
  accounts: AccountData;
  // The Brawl Mods tab's builds (docs/design/brawl-mods.md §4); absent until one is added.
  modBuilds?: ModBuild[];
  // Other Games: what the player plays with; absent until they pick (then by what is set up).
  modsController?: ModsController;
  // Other Games: the game the player joins a room's mod with (the room list's "Joins with"), by
  // the room's build hash; absent until they pick one.
  modRoomGames?: Record<string, string>;
  // The build hash version (dolphin_mods' build_hash.rs BUILD_HASH_VERSION) whose one pass over the games hashed
  // by an older launcher has run (ModsManager.rehashChanged); absent before the first.
  modsHashVersion?: string;
  previousVersion?: string;
  pendingUpdateVersion?: string;
  // The launcher version that ran last (the platform crate's changelog_version.rs); absent before the release with changelogs.
  lastRunVersion?: string;
  // This start is the first since an update: the page shows the newest changelog once, if it has one
  // it hasn't shown (lib/changelog); cleared once it has looked.
  changelogPending?: boolean;
  // The publish time (ISO) of the last changelog shown and closed: only newer ones show.
  changelogSeenAt?: string;
  // The page's localStorage was moved from file:// to app://launcher (src-tauri/app/src/legacy_storage.rs);
  // absent before.
  rendererStorageMoved?: boolean;
}

/**
 * Application settings structure
 * Combines nested settings and root-level settings
 */
export type AppSettings = {
  settings: SettingsSchema;
} & RootSettingsSchema;

/**
 * Helper type for all possible setting keys (both nested and root level)
 */
export type SettingKey = keyof SettingsSchema | keyof RootSettingsSchema;

/**
 * Helper type to get the value type for a given setting key
 */
export type SettingValue<K extends SettingKey> = K extends keyof SettingsSchema
  ? SettingsSchema[K]
  : K extends keyof RootSettingsSchema
  ? RootSettingsSchema[K]
  : never;

/**
 * Payload for a single setting update
 */
export interface SettingUpdate<K extends SettingKey = SettingKey> {
  key: K;
  value: SettingValue<K>;
}
