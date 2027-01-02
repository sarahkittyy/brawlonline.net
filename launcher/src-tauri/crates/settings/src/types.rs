//! The settings' shape (the page's are launcher/src/settings/types.ts).
//!
//! The settings' shape. The fields are in the order of the defaults (default_settings.rs): that is the
//! order of the object the page is given (`getAppSettingsSync`).
//!
//! The Settings file is the player's and can hold anything, so these structs are a **reading** of the
//! settings (`SettingsManager::get`), made field by field ([`Lenient`]): a stored value that is not
//! of the field's type does not fail the whole reading. What is stored, as it is, is
//! `SettingsManager::get_value`.

use ppo_common::input_display::InputDisplaySettings;
use ppo_common::manual_port::ManualPortSettings;
use ppo_common::waiting_room::WaitingRoomSettings;
use ppo_ipc::js;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Stored account information (for multi-account support)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredAccount {
    /// account uid from the accounts service
    pub id: String,
    pub email: String,
    pub display_name: String,
    pub display_picture: String,
    /// A `Date` while the launcher that stored it runs (`{"$ppo":"date","v":<ms>}`, `ppo_ipc::js::JsDate`),
    /// and its ISO text once it was read back from the Settings file.
    pub last_active: Value,
}

/// Account data structure
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountData {
    pub active_id: Option<String>,
    pub list: Vec<StoredAccount>,
}

/// "Play Project+ with": the netplay Dolphin, or EmissaryRecomp (dolphin/emissary, a native Brawl
/// with Brawl Online's rollback) once it is installed. Other Games always play in Dolphin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlayProjectPlusWith {
    Dolphin,
    Emissary,
}

impl PlayProjectPlusWith {
    pub fn as_str(self) -> &'static str {
        match self {
            PlayProjectPlusWith::Dolphin => "dolphin",
            PlayProjectPlusWith::Emissary => "emissary",
        }
    }
}

/// A field read from what is stored: `value` is the stored value (`None`: nothing there), `default`
/// the field's default. See the module's text.
pub trait Lenient: Sized {
    fn read(value: Option<&Value>, default: &Self) -> Self;
}

/// `Boolean(value)` of a stored value (most of the launcher's code tests a switch by its truth).
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(_) => true,
        // NaN and -0 are false, the infinities true; a Date and any other object are true.
        Value::Object(_) => js::number::from_value(value).is_none_or(|n| n != 0.0 && !n.is_nan()),
    }
}

impl Lenient for bool {
    fn read(value: Option<&Value>, default: &Self) -> Self {
        value.map_or(*default, truthy)
    }
}

impl Lenient for Option<bool> {
    fn read(value: Option<&Value>, _: &Self) -> Self {
        value.map(truthy)
    }
}

impl Lenient for f64 {
    fn read(value: Option<&Value>, default: &Self) -> Self {
        value.and_then(js::number::from_value).unwrap_or(*default)
    }
}

impl Lenient for Option<f64> {
    fn read(value: Option<&Value>, default: &Self) -> Self {
        match value {
            Some(Value::Null) => None,
            Some(other) => js::number::from_value(other).map(Some).unwrap_or(*default),
            None => *default,
        }
    }
}

impl Lenient for String {
    fn read(value: Option<&Value>, default: &Self) -> Self {
        value.and_then(Value::as_str).map_or_else(|| default.clone(), str::to_owned)
    }
}

impl Lenient for Option<String> {
    fn read(value: Option<&Value>, default: &Self) -> Self {
        match value {
            Some(Value::Null) => None,
            Some(Value::String(s)) => Some(s.clone()),
            _ => default.clone(),
        }
    }
}

/// A list's texts; what is not a text in it is left out.
impl Lenient for Vec<String> {
    fn read(value: Option<&Value>, default: &Self) -> Self {
        match value {
            Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
            _ => default.clone(),
        }
    }
}

impl Lenient for Vec<Value> {
    fn read(value: Option<&Value>, default: &Self) -> Self {
        value.and_then(Value::as_array).cloned().unwrap_or_else(|| default.clone())
    }
}

impl Lenient for Option<Vec<Value>> {
    fn read(value: Option<&Value>, _: &Self) -> Self {
        value.and_then(Value::as_array).cloned()
    }
}

impl Lenient for Option<Map<String, Value>> {
    fn read(value: Option<&Value>, _: &Self) -> Self {
        value.and_then(Value::as_object).cloned()
    }
}

impl Lenient for PlayProjectPlusWith {
    fn read(value: Option<&Value>, default: &Self) -> Self {
        value.and_then(|v| Self::deserialize(v).ok()).unwrap_or(*default)
    }
}

/// As stored when it is whole; else as `getInputDisplay` would give it (`normalizeInputDisplay`).
impl Lenient for InputDisplaySettings {
    fn read(value: Option<&Value>, default: &Self) -> Self {
        match value {
            Some(v) => Self::deserialize(v).unwrap_or_else(|_| ppo_common::input_display::normalize_input_display(v)),
            None => *default,
        }
    }
}

/// As the game gets it (`normalize_manual_port`).
impl Lenient for ManualPortSettings {
    fn read(value: Option<&Value>, default: &Self) -> Self {
        value.map_or(*default, ppo_common::manual_port::normalize_manual_port)
    }
}

/// As the game gets it (`normalize_waiting_room`).
impl Lenient for WaitingRoomSettings {
    fn read(value: Option<&Value>, default: &Self) -> Self {
        value.map_or(*default, ppo_common::waiting_room::normalize_waiting_room)
    }
}

/// The accounts that read as one; `activeId` null unless it is a text.
impl Lenient for AccountData {
    fn read(value: Option<&Value>, default: &Self) -> Self {
        let Some(object) = value.and_then(Value::as_object) else {
            return default.clone();
        };
        AccountData {
            active_id: object.get("activeId").and_then(Value::as_str).map(str::to_owned),
            list: match object.get("list") {
                Some(Value::Array(items)) => items.iter().filter_map(|item| StoredAccount::deserialize(item).ok()).collect(),
                _ => Vec::new(),
            },
        }
    }
}

/// `number | null` written as JavaScript writes it (a whole number without ".0").
mod number_or_null {
    use super::*;
    use serde::{Deserializer, Serializer};

    pub fn serialize<S: Serializer>(value: &Option<f64>, serializer: S) -> Result<S::Ok, S::Error> {
        match value {
            Some(n) => js::number::serialize(n, serializer),
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<f64>, D::Error> {
        let value = Value::deserialize(deserializer)?;
        if value.is_null() {
            return Ok(None);
        }
        js::number::from_value(&value).map(Some).ok_or_else(|| serde::de::Error::custom("not a number"))
    }
}

/// Settings Schema
/// This is the single source of truth for all application settings
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsSchema {
    // Path settings
    pub iso_path: Option<String>,
    pub root_slp_path: String,

    // Behavior settings
    pub enable_netplay_replays: bool,
    pub use_monthly_subfolders: bool,
    pub extra_slp_paths: Vec<String>,
    pub launch_game_on_play: bool,
    /// "Play Project+ with": the netplay Dolphin, or EmissaryRecomp (dolphin/emissary, a native Brawl
    /// with Brawl Online's rollback) once it is installed. Other Games always play in Dolphin.
    pub play_project_plus_with: PlayProjectPlusWith,
    /// The game the whole client is switched to (the logo's menu; common/online_games.ts): mm's id
    /// of it, "pplus" for Project+. Play, the queues and the Ranked views are that game's.
    pub online_game: String,
    /// Settings > Add-ons > EmissaryRecomp: "Update automatically".
    pub emissary_auto_update: bool,
    /// Settings > Add-ons > Brawlback: Unranked also searches Brawlback's matchmaking (dolphin/brawlback),
    /// once a Brawlback account is connected and its Dolphin is downloaded.
    pub brawlback_crossplay: bool,
    /// Settings > Add-ons > Brawlback: "Hide Brawlback on homepage": Home's Brawlback button (and the lines under
    /// Unranked's row) are not shown. Unranked's search is the switch above's alone.
    pub hide_brawlback_on_home: bool,
    /// The player answered "How do you want to play?" (docs/design/every-game.md §4): once, on the first start and once
    /// for everyone after the update that brought it.
    pub how_to_play_asked: bool,
    /// Settings > Add-ons > Brawlback, as Brawlback's own client has them (its "Advanced settings"): the input delay of
    /// its matches (null = its Dolphin's own, from the ping; else 0-10 frames, the ticket's `input_delay_override`),
    /// the buffer frames (null = its Dolphin's own; else 1-10, proposed as `rollback_window_override` with each search
    /// and room join) and the highest ping its connection check accepts (ms).
    #[serde(with = "number_or_null")]
    pub brawlback_delay: Option<f64>,
    #[serde(with = "number_or_null")]
    pub brawlback_buffer: Option<f64>,
    #[serde(with = "js::number")]
    pub brawlback_max_ping: f64,

    /// Online: the input delay of the player's own inputs (common/input_delay.ts): a profile (0 Normal, -1 Aggressive,
    /// -2 Smooth), 1-8 frames, -3 for 0 frames, or -4 Match Offline. Synced to Dolphin.ini `[Online] InputDelay` as the
    /// game takes it (Match Offline as its frames).
    #[serde(with = "js::number")]
    pub input_delay: f64,
    /// Settings > Game > Input Delay's "Offline" switch (common/input_delay.ts): offline play gets a delay that makes it
    /// feel like the player's online games. On by default. Dolphin.ini `[Online] OfflineInputDelay` has the frames.
    pub offline_input_delay: bool,
    /// The delay the player's last online game played, in frames (game-status.json `inputDelay.current`), null before
    /// the first: what offline matches on Automatic.
    #[serde(with = "number_or_null")]
    pub last_online_input_delay: Option<f64>,
    /// A stored 2 frames became Match Offline (SettingsManager.splitMatchOffline): done once, on the first start of a
    /// launcher with Match Offline as its own setting.
    pub match_offline_split: bool,

    /// Online: the game's music in matches and menus. Synced to Dolphin.ini `[Online] Music`.
    pub enable_music: bool,

    /// "Background Audio": the game heard while its window is not in focus (off: silent then). Dolphin.ini
    /// `[DSP] BackgroundAudio` of both Dolphins, and EmissaryRecomp's Config.toml `[audio] background_audio`.
    /// A Multiview cell is silent then whatever it says (docs/design/multiview.md §5).
    pub background_audio: bool,

    /// Online: "Disable Chat": no chat window in the game at all (rooms, menus, matches). Synced to
    /// Dolphin.ini `[Online] DisableChat`.
    pub disable_chat: bool,

    /// Settings > Social > Quick Chat (common/quick_chat.ts): the 16 D-pad messages, group then direction,
    /// "" for none (DEFAULT_QUICK_CHAT until the player changes one). Written to the netplay online folder's quick-chat.json, which a running game re-reads.
    pub quick_chat: Vec<String>,

    /// "Potato mode": matches draw less (no shadows, no stage backgrounds) for a PC that can't hold
    /// 60 fps; what each player's game simulates is unchanged, so it plays online against anyone
    /// (docs/game-code.md, Potato mode). Synced to Dolphin.ini `[Online] PotatoMode`.
    pub potato_mode: bool,

    /// Gecko Codes > "Disable Screen Shake": the picture does not shake with the camera's quakes (not
    /// in rendered clips); only this player's picture changes (docs/game-code.md, Gecko Codes). Synced
    /// to Dolphin.ini `[Online] DisableScreenShake` of both Dolphins.
    pub disable_screen_shake: bool,

    /// Gecko Codes > "Red Flash on L-Cancel Failure": this player's fighter flashes red on a missed
    /// L-cancel, in the games this PC plays (docs/game-code.md, Gecko Codes). Synced to the netplay
    /// Dolphin.ini `[Online] RedFlashLCancel`.
    pub red_flash_l_cancel: bool,

    /// Game > "Pause Behavior": Hold (true) or Press (false, the default). With Hold this player's START
    /// pauses only once held 50 frames (P+'s Hold START), whatever the room's or mode's pause rule; the
    /// others pause as the rule says. Unranked and 2v2 have no pause, only the quit hint on this
    /// player's screen, which Hold shows the same way (docs/game-code.md, Pause Behavior: Hold).
    /// Synced to the netplay Dolphin.ini `[Online] HoldToPause`.
    pub hold_to_pause: bool,

    /// Game > "Results Screen" (off by default): Brawl's results screen after this player's online matches, before
    /// the character select. Only theirs: the others go on, and see that they are in results. Synced to the netplay
    /// Dolphin.ini `[Online] ResultsScreen` (docs/game-code.md, Results screen).
    pub results_screen: bool,

    /// Game > "Waiting Room" (ppo_common::waiting_room): who the player fights while Unranked or Ranked
    /// searches, the Sandbag or a CPU of a level and a character. Synced to the netplay Dolphin.ini
    /// `[Online] WaitingRoomCpuLevel` and `WaitingRoomCpuCharacter`; a running game takes it from its next room.
    pub waiting_room: WaitingRoomSettings,

    /// Game > "Ranked Opponent": what a Ranked match shows of the opponent (card 2177): "full" (the
    /// default: their name and their rank badge on the stage select), "nameOnly" (their name, no
    /// badges, this player's own neither) or "blind" (no badges, the opponent named ????, "[Hidden]"
    /// under their damage). Room sets always show names. Synced to the netplay Dolphin.ini
    /// `[Online] RankedOpponent` (Full / NameOnly / Blind); a running game takes it within a second.
    pub ranked_opponent: String,

    /// Online: "Show my games on the Spectate tab" (docs/design/spectating.md): this player's game
    /// uploads its games' inputs for spectators (Ranked's always, listed only when a player allows
    /// it). Synced to Dolphin.ini `[Online] StreamGames`.
    pub enable_stream_games: bool,

    /// Online: "Network for online games": "" = automatic (the way to the internet), else one of the
    /// PC's addresses as "a.b.c.d/prefix", a VPN adapter's such as ZeroTier's, which friends in
    /// Direct and rooms on the same network reach this PC by. Synced to Dolphin.ini `[Online]
    /// ForceLanIP` and `LanIP` (Config::GetChosenNetwork).
    pub netplay_network: String,

    /// Online: "Manual Port Forward" (common/manual_port.rs): the UDP port the player forwarded on their router to
    /// this PC, used while it is open from the outside. Synced to Dolphin.ini `[Online] ForceNetplayPort` and
    /// `NetplayPort`.
    pub manual_port_forward: ManualPortSettings,

    /// Spectating: "Close Dolphin after a spectated game ends" (docs/design/spectating.md §6.2): at a stream's end the
    /// playback Dolphin holds the last frame for 5 s, then closes. Auto play overrides it.
    pub close_dolphin_after_spectating: bool,

    /// "Save Spectated Games" (docs/design/spectating.md §6.1): a spectated game watched to its end is copied to
    /// `<Root Replay Folder>/Spectated`.
    pub save_spectated_games: bool,

    /// "Input Display" (common/input_display.ts, card 775): the player's controller drawn over the
    /// game, where the preview put it. Synced to Dolphin.ini `[Online] InputDisplay*` (netplay and
    /// playback: replays and spectated games show every player's), and to a running game at once.
    pub input_display: InputDisplaySettings,

    /// Clips (DESIGN.md, the user 2026-10-20): "Manual Clip Hotkey" (Project Clippi's button-input
    /// highlights, found after the game in the replay's recorded pads; L+R+Z until 2026-11-03's
    /// Configure): on or off, and every hotkey set with when (@common/clip_hotkey, empty = L+R+Z);
    /// the hotkey now goes to Dolphin.ini `[Online] ClipHotkey` (0 when off) for the game's "Clip Saved";
    /// "Disable automatic highlight detection"; where rendered videos go (null = <rootSlpPath>/Highlights).
    pub clip_on_lrz: bool,
    /// Each a `ppo_common::clip_hotkey::ClipHotkey` as it is stored (that module's functions take them so).
    pub clip_hotkeys: Vec<Value>,
    pub disable_highlight_detection: bool,
    pub clips_folder: Option<String>,
    /// The rendered videos' height: 480, 720 (the default), 1080 or 1440 (@common/clip_resolution).
    #[serde(with = "js::number")]
    pub clip_resolution: f64,
    /// Replays > Highlights' starred rows, by favoriteKey (src/renderer/.../highlights/favorites.ts): replay path, kind, start frame.
    pub favorite_highlights: Vec<String>,
    /// Replays' starred games, by path (src/renderer/pages/match_history/favorite_replays.tsx).
    pub favorite_replays: Vec<String>,
    /// Replays > Highlights > Manual Clips: the seek bar's clips, oldest first.
    /// Each a `ManualClip` of `@replays/highlights/types` as it is stored.
    pub manual_clips: Vec<Value>,
    /// The hotkey clips removed from the lists, by replay path, start frame and end frame
    /// (src/renderer/.../highlights/hotkey_clips.ts): each is found in its replay again.
    pub removed_hotkey_clips: Vec<String>,

    pub auto_update_launcher: bool,

    /// "Hardware Acceleration": the launcher draws with the graphics card. Read once at start.
    pub hardware_acceleration: bool,

    /// Dolphin settings: the executable of our Dolphin build (null = the default place)
    pub netplay_dolphin_path: Option<String>,
    pub playback_dolphin_path: Option<String>,

    /// Where the game files are (the netplay folder: Dolphin, its User folder, P+'s files, the patched
    /// SD card; null = <userData>/netplay). Only DolphinManager.moveGameFiles changes it, after moving them.
    pub game_files_folder: Option<String>,

    /// The Brawl Online folder: the folder the player chose to keep
    /// the game files and the replays in, null until they choose one (everything where it was). Only
    /// DolphinManager.moveMainFolder changes it, after moving them.
    pub main_folder: Option<String>,

    // Appearance settings
    pub enable_rank_display: bool,

    /// Sounds for chat messages and invites (the bell next to the settings gear) and their volume, 0-100.
    pub notification_sounds: bool,
    #[serde(with = "js::number")]
    pub notification_volume: f64,

    /// The launcher's interface size in percent (one of common/interface_zoom.ts's levels); Ctrl +/-/0 and Ctrl + wheel change it.
    #[serde(with = "js::number")]
    pub interface_zoom: f64,

    /// The player's theme colour (Settings > Appearance > Theme Color), "#rrggbb"; null = the default look (grey,
    /// or P+'s own menu colours once the disc and card are set up). renderer/styles/theme_color.ts derives the rest.
    pub theme_color: Option<String>,

    /// The launcher's font, chosen in the theme picker (Settings > Appearance > Theme Color): "game" = Brawl's menu
    /// font from the player's disc and card (the system font until they are set up), "system" = the system font,
    /// "tf2" = TF2 Build (carried by the launcher), "family:<name>" = an installed font the player picked; for the body text only: titles keep Brawl's title font
    /// (renderer/styles/game_theme.tsx).
    pub launcher_font: String,

    /// Settings > Appearance > Disable Animations: the launcher draws every change at once, with no fades, slides,
    /// pulses or glows (renderer/lib/motion/animations_off.ts; loading spinners still turn).
    pub disable_animations: bool,

    /// Settings > Social: the player's Discord activity (social/discord): shown at all, with the other players'
    /// names, with the Join their room / Watch their game buttons.
    pub discord_activity: bool,
    pub discord_show_players: bool,
    pub discord_buttons: bool,
}

/// Every key of [`SettingsSchema`] as the page names it, in the defaults' order (default_settings.rs): the
/// settings nested under "settings" in the stored object.
pub const SETTINGS_KEYS: [&str; 61] = [
    "isoPath",
    "rootSlpPath",
    "enableNetplayReplays",
    "useMonthlySubfolders",
    "extraSlpPaths",
    "launchGameOnPlay",
    "playProjectPlusWith",
    "onlineGame",
    "emissaryAutoUpdate",
    "brawlbackCrossplay",
    "hideBrawlbackOnHome",
    "howToPlayAsked",
    "brawlbackDelay",
    "brawlbackBuffer",
    "brawlbackMaxPing",
    "inputDelay",
    "offlineInputDelay",
    "lastOnlineInputDelay",
    "matchOfflineSplit",
    "enableMusic",
    "backgroundAudio",
    "disableChat",
    "quickChat",
    "potatoMode",
    "disableScreenShake",
    "redFlashLCancel",
    "holdToPause",
    "resultsScreen",
    "waitingRoom",
    "rankedOpponent",
    "enableStreamGames",
    "netplayNetwork",
    "manualPortForward",
    "closeDolphinAfterSpectating",
    "saveSpectatedGames",
    "inputDisplay",
    "clipOnLrz",
    "clipHotkeys",
    "disableHighlightDetection",
    "clipsFolder",
    "clipResolution",
    "favoriteHighlights",
    "favoriteReplays",
    "manualClips",
    "removedHotkeyClips",
    "autoUpdateLauncher",
    "hardwareAcceleration",
    "netplayDolphinPath",
    "playbackDolphinPath",
    "gameFilesFolder",
    "mainFolder",
    "enableRankDisplay",
    "notificationSounds",
    "notificationVolume",
    "interfaceZoom",
    "themeColor",
    "launcherFont",
    "disableAnimations",
    "discordActivity",
    "discordShowPlayers",
    "discordButtons",
];

impl SettingsSchema {
    /// The settings read from the stored object's "settings" (see [`Lenient`]).
    pub fn read(stored: &Map<String, Value>, d: &SettingsSchema) -> Self {
        fn f<T: Lenient>(stored: &Map<String, Value>, key: &str, default: &T) -> T {
            T::read(stored.get(key), default)
        }
        let s = stored;
        SettingsSchema {
            iso_path: f(s, "isoPath", &d.iso_path),
            root_slp_path: f(s, "rootSlpPath", &d.root_slp_path),
            enable_netplay_replays: f(s, "enableNetplayReplays", &d.enable_netplay_replays),
            use_monthly_subfolders: f(s, "useMonthlySubfolders", &d.use_monthly_subfolders),
            extra_slp_paths: f(s, "extraSlpPaths", &d.extra_slp_paths),
            launch_game_on_play: f(s, "launchGameOnPlay", &d.launch_game_on_play),
            play_project_plus_with: f(s, "playProjectPlusWith", &d.play_project_plus_with),
            online_game: f(s, "onlineGame", &d.online_game),
            emissary_auto_update: f(s, "emissaryAutoUpdate", &d.emissary_auto_update),
            brawlback_crossplay: f(s, "brawlbackCrossplay", &d.brawlback_crossplay),
            hide_brawlback_on_home: f(s, "hideBrawlbackOnHome", &d.hide_brawlback_on_home),
            how_to_play_asked: f(s, "howToPlayAsked", &d.how_to_play_asked),
            brawlback_delay: f(s, "brawlbackDelay", &d.brawlback_delay),
            brawlback_buffer: f(s, "brawlbackBuffer", &d.brawlback_buffer),
            brawlback_max_ping: f(s, "brawlbackMaxPing", &d.brawlback_max_ping),
            input_delay: f(s, "inputDelay", &d.input_delay),
            offline_input_delay: f(s, "offlineInputDelay", &d.offline_input_delay),
            last_online_input_delay: f(s, "lastOnlineInputDelay", &d.last_online_input_delay),
            match_offline_split: f(s, "matchOfflineSplit", &d.match_offline_split),
            enable_music: f(s, "enableMusic", &d.enable_music),
            background_audio: f(s, "backgroundAudio", &d.background_audio),
            disable_chat: f(s, "disableChat", &d.disable_chat),
            quick_chat: f(s, "quickChat", &d.quick_chat),
            potato_mode: f(s, "potatoMode", &d.potato_mode),
            disable_screen_shake: f(s, "disableScreenShake", &d.disable_screen_shake),
            red_flash_l_cancel: f(s, "redFlashLCancel", &d.red_flash_l_cancel),
            hold_to_pause: f(s, "holdToPause", &d.hold_to_pause),
            results_screen: f(s, "resultsScreen", &d.results_screen),
            waiting_room: f(s, "waitingRoom", &d.waiting_room),
            ranked_opponent: f(s, "rankedOpponent", &d.ranked_opponent),
            enable_stream_games: f(s, "enableStreamGames", &d.enable_stream_games),
            netplay_network: f(s, "netplayNetwork", &d.netplay_network),
            manual_port_forward: f(s, "manualPortForward", &d.manual_port_forward),
            close_dolphin_after_spectating: f(s, "closeDolphinAfterSpectating", &d.close_dolphin_after_spectating),
            save_spectated_games: f(s, "saveSpectatedGames", &d.save_spectated_games),
            input_display: f(s, "inputDisplay", &d.input_display),
            clip_on_lrz: f(s, "clipOnLrz", &d.clip_on_lrz),
            clip_hotkeys: f(s, "clipHotkeys", &d.clip_hotkeys),
            disable_highlight_detection: f(s, "disableHighlightDetection", &d.disable_highlight_detection),
            clips_folder: f(s, "clipsFolder", &d.clips_folder),
            clip_resolution: f(s, "clipResolution", &d.clip_resolution),
            favorite_highlights: f(s, "favoriteHighlights", &d.favorite_highlights),
            favorite_replays: f(s, "favoriteReplays", &d.favorite_replays),
            manual_clips: f(s, "manualClips", &d.manual_clips),
            removed_hotkey_clips: f(s, "removedHotkeyClips", &d.removed_hotkey_clips),
            auto_update_launcher: f(s, "autoUpdateLauncher", &d.auto_update_launcher),
            hardware_acceleration: f(s, "hardwareAcceleration", &d.hardware_acceleration),
            netplay_dolphin_path: f(s, "netplayDolphinPath", &d.netplay_dolphin_path),
            playback_dolphin_path: f(s, "playbackDolphinPath", &d.playback_dolphin_path),
            game_files_folder: f(s, "gameFilesFolder", &d.game_files_folder),
            main_folder: f(s, "mainFolder", &d.main_folder),
            enable_rank_display: f(s, "enableRankDisplay", &d.enable_rank_display),
            notification_sounds: f(s, "notificationSounds", &d.notification_sounds),
            notification_volume: f(s, "notificationVolume", &d.notification_volume),
            interface_zoom: f(s, "interfaceZoom", &d.interface_zoom),
            theme_color: f(s, "themeColor", &d.theme_color),
            launcher_font: f(s, "launcherFont", &d.launcher_font),
            disable_animations: f(s, "disableAnimations", &d.disable_animations),
            discord_activity: f(s, "discordActivity", &d.discord_activity),
            discord_show_players: f(s, "discordShowPlayers", &d.discord_show_players),
            discord_buttons: f(s, "discordButtons", &d.discord_buttons),
        }
    }
}

/// Application settings structure: the nested settings (`settings`) and the root-level ones
/// (`RootSettingsSchema`: `accounts` and what is absent until it is first stored).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub accounts: AccountData,
    pub settings: SettingsSchema,
    /// The Brawl Mods tab's builds (docs/design/brawl-mods.md §4); absent until one is added.
    /// Each a `ModBuild` of `@dolphin/mods/types` as it is stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mod_builds: Option<Vec<Value>>,
    /// Other Games: what the player plays with ("gc" or "wiimote"); absent until they pick (then by what is set up).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mods_controller: Option<String>,
    /// Other Games: the game the player joins a room's mod with (the room list's "Joins with"), by
    /// the room's build hash; absent until they pick one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mod_room_games: Option<Map<String, Value>>,
    /// The build hash version (`BUILD_HASH_VERSION`) whose one pass over the games hashed
    /// by an older launcher has run (ModsManager.rehashChanged); absent before the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mods_hash_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_update_version: Option<String>,
    /// The launcher version that ran last (`ppo_platform::changelog_version`); absent before the release with changelogs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run_version: Option<String>,
    /// This start is the first since an update: the page shows the newest changelog once, if it has one
    /// it hasn't shown (lib/changelog); cleared once it has looked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changelog_pending: Option<bool>,
    /// The publish time (ISO) of the last changelog shown and closed: only newer ones show.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changelog_seen_at: Option<String>,
    /// The page's localStorage was moved from file:// to app://launcher; absent before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renderer_storage_moved: Option<bool>,
}

/// The root-level keys of [`AppSettings`] other than "settings" (`keyof RootSettingsSchema`).
pub const ROOT_KEYS: [&str; 11] = [
    "accounts",
    "modBuilds",
    "modsController",
    "modRoomGames",
    "modsHashVersion",
    "previousVersion",
    "pendingUpdateVersion",
    "lastRunVersion",
    "changelogPending",
    "changelogSeenAt",
    "rendererStorageMoved",
];

impl AppSettings {
    /// The settings read from the stored object joined with the defaults (`SettingsManager.get()`'s),
    /// as the page would be given it but without its `undefined` fields (`ppo_ipc::js::plain`).
    pub fn read(merged: &Value, defaults: &AppSettings) -> Self {
        let empty = Map::new();
        let root = merged.as_object().unwrap_or(&empty);
        fn optional<T>(root: &Map<String, Value>, key: &str) -> Option<T>
        where
            Option<T>: Lenient,
        {
            <Option<T>>::read(root.get(key).filter(|v| !v.is_null()), &None)
        }
        AppSettings {
            accounts: AccountData::read(root.get("accounts"), &defaults.accounts),
            settings: match root.get("settings").and_then(Value::as_object) {
                Some(settings) => SettingsSchema::read(settings, &defaults.settings),
                None => defaults.settings.clone(),
            },
            mod_builds: optional(root, "modBuilds"),
            mods_controller: optional(root, "modsController"),
            mod_room_games: optional(root, "modRoomGames"),
            mods_hash_version: optional(root, "modsHashVersion"),
            previous_version: optional(root, "previousVersion"),
            pending_update_version: optional(root, "pendingUpdateVersion"),
            last_run_version: optional(root, "lastRunVersion"),
            changelog_pending: optional(root, "changelogPending"),
            changelog_seen_at: optional(root, "changelogSeenAt"),
            renderer_storage_moved: optional(root, "rendererStorageMoved"),
        }
    }
}

/// Payload for a single setting update: `value` as the page sent it (`{"$ppo":"undefined"}` for
/// `undefined`, `ppo_ipc::js`), `key` one of [`SETTINGS_KEYS`] or [`ROOT_KEYS`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingUpdate {
    pub key: String,
    /// (A payload's `undefined` arrives as no field at all.)
    #[serde(default = "js::undefined")]
    pub value: Value,
}

impl SettingUpdate {
    pub fn new(key: impl Into<String>, value: impl Serialize) -> Self {
        Self { key: key.into(), value: serde_json::to_value(value).expect("a setting's value is JSON") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn defaults() -> AppSettings {
        crate::default_settings::default_app_settings_at("C:\\Users\\p\\Documents\\Brawl Online".into())
    }

    #[test]
    fn the_keys_are_the_fields_in_order() {
        let value = serde_json::to_value(defaults()).unwrap();
        let keys: Vec<&String> = value["settings"].as_object().unwrap().keys().collect();
        assert_eq!(keys, SETTINGS_KEYS.iter().collect::<Vec<_>>());
        assert_eq!(value.as_object().unwrap().keys().collect::<Vec<_>>(), ["accounts", "settings"]);
        // The defaults read back as themselves, field by field and as a whole. (Also as JSON, key
        // order included: AppSettings' == compares its JSON fields as serde_json's == does, objects
        // as maps.)
        let read = AppSettings::read(&value, &defaults());
        assert_eq!(read, defaults());
        ppo_common::assert_json_eq!(serde_json::to_value(&read).unwrap(), value);
        let parsed = serde_json::from_value::<AppSettings>(value.clone()).unwrap();
        assert_eq!(parsed, defaults());
        ppo_common::assert_json_eq!(serde_json::to_value(&parsed).unwrap(), value);
    }

    #[test]
    fn a_stored_value_of_another_type_does_not_fail_the_reading() {
        let mut value = serde_json::to_value(defaults()).unwrap();
        let settings = value["settings"].as_object_mut().unwrap();
        settings.insert("isoPath".into(), json!(5));
        settings.insert("rootSlpPath".into(), json!(null));
        settings.insert("enableMusic".into(), json!(0));
        settings.insert("potatoMode".into(), json!("yes"));
        settings.insert("inputDelay".into(), json!("3"));
        settings.insert("brawlbackDelay".into(), json!(4));
        settings.insert("lastOnlineInputDelay".into(), json!({ "$ppo": "number", "v": "NaN" }));
        settings.insert("extraSlpPaths".into(), json!(["a", 5, "b"]));
        settings.insert("quickChat".into(), json!("hello"));
        settings.insert("playProjectPlusWith".into(), json!("emissary"));
        settings.insert("inputDisplay".into(), json!({ "enabled": true, "x": 1.4, "width": 9999 }));
        settings.insert("clipHotkeys".into(), json!([{ "buttons": 16, "since": 5 }, "x"]));
        settings.insert("unknownToThisVersion".into(), json!(true));
        value["accounts"] = json!({ "activeId": 7, "list": [
            { "id": "u1", "email": "a@b.c", "displayName": "A", "displayPicture": "", "lastActive": "2026-12-01T10:00:00.000Z" },
            { "id": "u2" },
        ] });
        value["modRoomGames"] = json!({ "abc": "pplus" });
        value["changelogPending"] = json!(true);
        value["lastRunVersion"] = json!(12);
        value["modBuilds"] = json!(null);

        let d = defaults();
        let read = AppSettings::read(&value, &d);
        assert_eq!(read.settings.iso_path, None);
        assert_eq!(read.settings.root_slp_path, d.settings.root_slp_path);
        assert!(!read.settings.enable_music);
        assert!(read.settings.potato_mode);
        assert_eq!(read.settings.input_delay, 0.0);
        assert_eq!(read.settings.brawlback_delay, Some(4.0));
        assert!(read.settings.last_online_input_delay.unwrap().is_nan());
        assert_eq!(read.settings.extra_slp_paths, ["a", "b"]);
        assert_eq!(read.settings.quick_chat, d.settings.quick_chat);
        assert_eq!(read.settings.play_project_plus_with, PlayProjectPlusWith::Emissary);
        assert_eq!(read.settings.input_display, InputDisplaySettings { enabled: true, x: 1, y: 467, width: 600, replays: None });
        ppo_common::assert_json_eq!(read.settings.clip_hotkeys, vec![json!({ "buttons": 16, "since": 5 }), json!("x")]);
        assert_eq!(read.accounts.active_id, None);
        assert_eq!(read.accounts.list.len(), 1);
        ppo_common::assert_json_eq!(read.accounts.list[0].last_active, json!("2026-12-01T10:00:00.000Z"));
        ppo_common::assert_json_eq!(read.mod_room_games.unwrap().get("abc"), Some(&json!("pplus")));
        assert_eq!(read.changelog_pending, Some(true));
        assert_eq!(read.last_run_version, None);
        assert_eq!(read.mod_builds, None);
    }

    #[test]
    fn numbers_are_written_as_javascript_writes_them() {
        let text = serde_json::to_string(&defaults().settings).unwrap();
        assert!(text.contains(r#""brawlbackDelay":null,"brawlbackBuffer":null,"brawlbackMaxPing":150,"inputDelay":0,"#), "{text}");
        assert!(text.contains(r#""notificationVolume":15,"interfaceZoom":100,"#), "{text}");
    }
}
