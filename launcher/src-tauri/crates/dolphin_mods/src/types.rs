//! Other Games (docs/design/brawl-mods.md): rooms for whole-machine rollback sessions of any Wii or
//! GameCube game and any Brawl mod (vanilla Brawl, Brawl Minus, REX...). The launcher keeps the
//! player's games ("builds": a disc, maybe a mod's launcher and SD card), hashes them, starts our
//! Dolphin with one and the room to open or join (`--mods-room`), and shows the room from the
//! file Dolphin writes (`mods-room.json`).
//!
//! Field names are those of the page's types (launcher/src/dolphin/mods/types.ts); an optional field
//! (`x?: T`) is left out when `None`; one that may also be `null` (`x?: T | null`) is `Option<Option<T>>`
//! (`None` absent, `Some(None)` null). Fields are declared in the type's order: the manager writes
//! its objects in its own literals' order (README.md, "Values").
//! `ModsService` (the manager's interface) is the manager package's.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub use ppo_dolphin_base::types::{OnlineGameLaunchResult, PlusFamilyLaunchResult};

/// What a player plays with (design §6.2): a GameCube controller or a Wii Remote. Dolphin plays
/// the first one of the kind plugged in, of the ones set up in its Controllers settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModsController {
    #[serde(rename = "gc")]
    Gc,
    #[serde(rename = "wiimote")]
    Wiimote,
}

impl ModsController {
    pub fn as_str(self) -> &'static str {
        match self {
            ModsController::Gc => "gc",
            ModsController::Wiimote => "wiimote",
        }
    }
}

/// An emulated Wii Remote's extension (`[WiimoteN] Extension`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WiimoteExtension {
    Nunchuk,
    Classic,
}

/// A GameCube port or Wii Remote set up in Dolphin's Controllers settings (`controllers.rs`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetUpController {
    /// The port or Wii Remote number (1-4).
    pub index: u32,
    /// Dolphin's device ("XInput/0/Gamepad"); "" for a real Wii Remote.
    pub device: String,
    /// What a player calls it ("Xbox controller", "Real Wii Remote", "Keyboard + Nunchuk").
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub real: Option<bool>,
    /// An emulated Wii Remote's extension, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extension: Option<WiimoteExtension>,
}

/// The controllers set up in Dolphin, folded by kind.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DolphinControllers {
    pub gc: Vec<SetUpController>,
    pub wiimote: Vec<SetUpController>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiscPlatform {
    Wii,
    Gamecube,
}

impl DiscPlatform {
    pub fn as_str(self) -> &'static str {
        match self {
            DiscPlatform::Wii => "wii",
            DiscPlatform::Gamecube => "gamecube",
        }
    }
}

/// Each part's hash (`build_hash.rs`): the disc's contents' SHA-1, the launcher's SHA-256, and
/// whether there is an SD card (its contents are the room host's: not part of the build hash).
/// `sdCard` is the card's root (DolphinTool sdhash: BLAKE2b-256 of its manifest), which rooms
/// compare (docs/design/brawl-mods.md §6.5); null for no card, absent until it was hashed.
/// `codes`: the card's codeset the build boots with (card_codes.rs cardCodesKey), absent for none.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModBuildParts {
    pub disc: String,
    pub launcher: Option<String>,
    pub sd: bool,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::nullable")]
    pub sd_card: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::nullable")]
    pub codes: Option<Option<String>>,
}

/// A Gecko codeset on a game's SD card (card_codes.rs, docs/design/sd-only-mods.md): its .gct and
/// its gc.txt / gameconfig.txt, as paths in the card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardCodeset {
    pub gct: String,
    pub config: Option<String>,
}

/// Which built-in game (`builtInGame`; absent: P+).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BuiltInGame {
    Brawl,
}

/// A game or mod the player added in the tab (design §4).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModBuild {
    pub id: String,
    /// The player's name for it, or the known game's or mod's.
    pub name: String,
    /// The player gave no name: `name` follows what the build turns out to be (a known mod).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_name: Option<bool>,
    /// The game's disc image (any format Dolphin reads).
    pub disc_path: String,
    /// A `.dol` or `.elf` booted instead of the disc (Minus Launcher, REX, P+ launchers), or null.
    pub launcher_path: Option<String>,
    /// The SD card image the build reads, or null.
    pub sd_path: Option<String>,
    /// Without a launcher, the card's codes Dolphin installs at boot (card_codes.rs): null for none
    /// on the card, absent until the card was looked at.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::nullable")]
    pub card_codes: Option<Option<CardCodeset>>,
    /// From the disc's header (DolphinTool), null until read.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::nullable")]
    pub game_id: Option<Option<String>>,
    /// The disc's revision (Brawl: 0, 1 or 2), from its header; absent from older settings.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::nullable")]
    pub revision: Option<Option<i64>>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::nullable")]
    pub game_title: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::nullable")]
    pub platform: Option<Option<DiscPlatform>>,
    /// A Wii game's title ID (16 hex digits, a disc's or a WAD's), which names its save; absent
    /// from older settings.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::nullable")]
    pub title_id: Option<Option<String>>,
    /// SHA-256 (64 hex digits) of the parts, null until hashed.
    pub hash: Option<String>,
    /// The parts' hashes, with `hash`.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::nullable")]
    pub parts: Option<Option<ModBuildParts>>,
    /// The parts' sizes and modification times when hashed: a change hashes them again.
    pub hash_key: Option<String>,
    /// The SD card's size and modification time when its root (`parts.sdCard`) was taken.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::nullable")]
    pub sd_hash_key: Option<Option<String>>,
    /// Brawl Online's own Project+ (ModsManager.refreshBuiltIn), or with `builtInGame` "brawl"
    /// Brawl itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub built_in: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub built_in_game: Option<BuiltInGame>,
    /// A game of the catalog the launcher downloaded (dolphin/games): its id there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog_id: Option<String>,
    /// The catalog's release its files are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog_release: Option<String>,
    /// The build of mm's games table its card and boot file are (plus_family.rs
    /// identifyPlusFamilyCard, `rex-0.5`). Null: none; absent: not checked yet.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::nullable")]
    pub plus_family: Option<Option<String>>,
    /// A catalog game whose files were on this computer and are gone: Play downloads it again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing: Option<bool>,
    /// The codes the player's rooms of this game run (docs/design/room-codes.md); absent until
    /// the launcher first looked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codes: Option<ModBuildCodes>,
}

/// A code's kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModCodeKind {
    Gecko,
    Ar,
}

impl ModCodeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ModCodeKind::Gecko => "gecko",
            ModCodeKind::Ar => "ar",
        }
    }
}

/// A Gecko or Action Replay code (docs/design/room-codes.md). `lines`: "XXXXXXXX YYYYYYYY", or
/// an encrypted Action Replay code's "XXXX-XXXX-XXXXX".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModCode {
    pub name: String,
    pub kind: ModCodeKind,
    pub lines: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

/// Where a code in the Codes dialog comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModCodeSource {
    Yours,
    Own,
    Recommended,
    Dolphin,
    Database,
}

/// A code a room runs, with its own copy of the lines (`ModCode & { source }`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModOnCode {
    pub name: String,
    pub kind: ModCodeKind,
    pub lines: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    pub source: ModCodeSource,
}

impl ModOnCode {
    /// The code without its source.
    pub fn code(&self) -> ModCode {
        ModCode {
            name: self.name.clone(),
            kind: self.kind,
            lines: self.lines.clone(),
            author: self.author.clone(),
            notes: self.notes.clone(),
        }
    }
}

/// A game's codes: the ones on, and the ones the player added.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ModBuildCodes {
    pub on: Vec<ModOnCode>,
    pub yours: Vec<ModCode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended: Option<String>,
}

/// The Codes dialog's lists of a game.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModCodeLists {
    pub own: Vec<ModCode>,
    pub own_files: Vec<String>,
    pub recommended: Vec<ModCode>,
    pub dolphin: Vec<ModCode>,
    /// The recommended codes (their names) that are never on with one that patches the same place.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclusive: Vec<String>,
}

/// `Pick<ModBuild, "name" | "discPath" | "launcherPath" | "sdPath"> & { cardCodes? }`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModBuildInput {
    pub name: String,
    pub disc_path: String,
    pub launcher_path: Option<String>,
    pub sd_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::nullable")]
    pub card_codes: Option<Option<CardCodeset>>,
}

/// A Virtual Console title's game ID starts with its console's letter: C Commodore 64, E arcade and
/// Neo Geo, F NES, J SNES, L Master System, M Mega Drive, N Nintendo 64, P TurboGrafx-16, Q its CD.
const VIRTUAL_CONSOLE_LETTERS: &str = "CEFJLMNPQ";

fn present(value: &Option<Option<String>>) -> Option<&str> {
    value.as_ref().and_then(|v| v.as_deref()).filter(|v| !v.is_empty())
}

/// A Virtual Console WAD (a channel, title type 00010001, of a console's letter): it plays with a
/// GameCube controller, and a Wii Remote alone plays few of them (a Nintendo 64 game asks for a
/// Classic Controller).
pub fn is_virtual_console(game_id: Option<&str>, title_id: Option<&str>) -> bool {
    let title = title_id.filter(|t| !t.is_empty());
    let game = game_id.filter(|g| !g.is_empty());
    match (title, game) {
        (Some(title), Some(game)) => {
            title.to_lowercase().starts_with("00010001")
                && game.chars().next().is_some_and(|c| VIRTUAL_CONSOLE_LETTERS.contains(c))
        }
        _ => false,
    }
}

/// What a game is made for: a Wii game a Wii Remote (Brawl and its mods take either: a GameCube
/// controller first; a Virtual Console game a GameCube controller), a GameCube game a GameCube
/// controller.
pub fn default_controller(game_id: Option<&str>, platform: Option<DiscPlatform>, title_id: Option<&str>) -> ModsController {
    let brawl = game_id.is_some_and(|g| !g.is_empty() && g.starts_with("RSB"));
    if platform == Some(DiscPlatform::Wii) && !brawl && !is_virtual_console(game_id, title_id) {
        return ModsController::Wiimote;
    }
    ModsController::Gc
}

impl ModBuild {
    /// `isVirtualConsole(build)`.
    pub fn is_virtual_console(&self) -> bool {
        is_virtual_console(present(&self.game_id), present(&self.title_id))
    }

    /// `defaultController(build)`.
    pub fn default_controller(&self) -> ModsController {
        default_controller(present(&self.game_id), self.platform.flatten(), present(&self.title_id))
    }
}

/// What "Add a mod folder" found (`folder_import.rs`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModFolderParts {
    pub name: String,
    pub launcher_path: Option<String>,
    pub sd_path: Option<String>,
}

/// A slot's player as Dolphin's `mods-room.json` shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModRoomPlayer {
    pub display_name: String,
    pub connect_code: String,
    /// `ModsController | string`.
    pub controller: String,
    pub connected: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starter: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModRoomSlot {
    pub slot: i64,
    pub open: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player: Option<ModRoomPlayer>,
}

/// A room's build as the server says it (docs/design/brawl-mods.md §6.5).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModRoomBuild {
    pub hash: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disc_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codes: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_keys: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModRoom {
    pub code: String,
    pub public: bool,
    pub build: ModRoomBuild,
    pub host: i64,
    pub you: i64,
    pub slots: Vec<ModRoomSlot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lobby: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModSessionPeer {
    pub slot: i64,
    pub connected: bool,
    #[serde(with = "crate::serde_js::number")]
    pub rtt_ms: f64,
}

/// What this player plays with right now, as Dolphin picked it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModLocalInput {
    pub controller: ModsController,
    pub index: i64,
    pub device: String,
    pub plugged: bool,
    pub real: bool,
}

/// A joiner's SD card before its join (Dolphin's SDSyncStep).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModSdSync {
    /// "checking" | "ask" | "downloading" | "writing" | "ready" | "failed".
    pub step: String,
    #[serde(with = "crate::serde_js::number")]
    pub checked: f64,
    #[serde(with = "crate::serde_js::number")]
    pub bytes: f64,
    #[serde(with = "crate::serde_js::number")]
    pub files: f64,
    pub names: Vec<String>,
    #[serde(with = "crate::serde_js::number")]
    pub eta_s: f64,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::opt_number")]
    pub done: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::opt_number")]
    pub total: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::opt_number")]
    pub rate: Option<f64>,
}

/// Every field is optional: Dolphin's session as it reported it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ModSession {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sd_sync: Option<ModSdSync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::opt_number")]
    pub players: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::opt_number")]
    pub epoch: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::opt_number")]
    pub frame: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::opt_number")]
    pub slot: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peers: Option<Vec<ModSessionPeer>>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::opt_number")]
    pub stall_polls: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::opt_number")]
    pub frames_ahead: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::opt_number")]
    pub speed: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::opt_number")]
    pub rollbacks: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::opt_number")]
    pub frames_resimulated: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::opt_number")]
    pub desyncs: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModLastRequest {
    pub id: String,
    /// "ok" | "failed".
    pub result: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// `<User>/Online/mods-room.json`, written by Dolphin (design §3). Room status files are read
/// whole as JSON (`room_files.rs`): the manager keeps what Dolphin wrote as a `serde_json::Value`
/// where its key order or unknown fields reach the page; this type is for reading fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModRoomStatus {
    #[serde(with = "crate::serde_js::number")]
    pub version: f64,
    /// "host" | "join" | "none".
    pub kind: String,
    /// "joining" | "in" | "left".
    pub state: String,
    pub error: String,
    pub room: Option<ModRoom>,
    pub session: ModSession,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<ModLocalInput>,
    pub last_request: Option<ModLastRequest>,
    #[serde(with = "crate::serde_js::number")]
    pub pid: f64,
    pub updated_at: String,
}

/// A request to the running Dolphin's room (`mods-request.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op")]
pub enum ModRoomRequest {
    #[serde(rename = "leave")]
    Leave,
    #[serde(rename = "kick")]
    Kick { slot: i64 },
    #[serde(rename = "slot")]
    Slot { slot: i64, open: bool },
    #[serde(rename = "public")]
    Public { public: bool },
    /// The host: two slots (1-4) swap players, mid-game too.
    #[serde(rename = "move")]
    Move { from: i64, to: i64 },
    /// This player's own controller, mid-game too.
    #[serde(rename = "controller")]
    Controller { controller: ModsController },
    /// Opens Dolphin's Controllers settings over the game.
    #[serde(rename = "configure")]
    Configure,
    /// A joiner's answer to the SD card's dialog: "yes" | "overwrite" | "no".
    #[serde(rename = "sd-sync")]
    SdSync { choice: String },
    /// The host: the lobby's game starts.
    #[serde(rename = "start")]
    Start,
}

/// Hashing a build: the share done (0-1), or null while the step running reports none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModsHashProgress {
    pub id: String,
    #[serde(with = "crate::serde_js::opt_number")]
    pub fraction: Option<f64>,
}

/// What `ModsManager.getState()` answers, its keys in the order of the method's literal. `builds` are
/// the stored objects as they are (their keys in the order the manager wrote them; a value the
/// manager set to `undefined` is the bridge's undefined tag); `roomGames` is the stored setting as it
/// is (`{}` when there is none).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModsState {
    pub builds: Vec<Value>,
    pub running: bool,
    /// The room Dolphin last reported (as Dolphin wrote it).
    pub status: Option<Value>,
    pub last_error: Option<String>,
    /// The stored `modsController` as it is (the page's value, in the bridge's form), else the default's text.
    pub controller: Value,
    pub controllers: DolphinControllers,
    /// By build id, in insertion order: `Record<string, number | null>`.
    pub hashing: Map<String, Value>,
    pub running_build_id: Option<String>,
    pub offline: bool,
    pub disc_alone: Map<String, Value>,
    pub room_games: Value,
    pub search: bool,
    /// The tournament set the running room was opened for, by its key (`ModsHostOptions.tournament`);
    /// null for any other room. While that set is played the room is the set's: its host has no
    /// slot, remove, public or move controls (mm answers "Disabled in a set.").
    pub tournament: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ModsEvent {
    #[serde(rename = "state")]
    State { state: Box<ModsState> },
    #[serde(rename = "hashProgress")]
    HashProgress { progress: ModsHashProgress },
    /// A game added twice: it was taken out again.
    #[serde(rename = "duplicate")]
    Duplicate { name: String },
    /// The check started when a game was added failed (Host checks it again).
    #[serde(rename = "hashFailed")]
    HashFailed { name: String, error: String },
}

/// A file the player picked for a game: its disc, its launcher, its SD card image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModBuildFile {
    Disc,
    Launcher,
    Sd,
}

/// A game as it is now (the stored object as it is), and its files that are gone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModBuildFiles {
    pub build: Value,
    pub missing: Vec<ModBuildFile>,
}

/// A save in the player's own Dolphin (`ModSaveInfo.ownDolphin`): a `SaveSummary` (its `bytes`
/// too, which the page's type leaves out but the object has), `near` for one in the folder
/// of the game's launcher or SD card.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModOwnDolphinSave {
    pub folder: String,
    #[serde(with = "crate::serde_js::number")]
    pub files: f64,
    #[serde(with = "crate::serde_js::number")]
    pub bytes: f64,
    pub modified: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub near: Option<bool>,
}

/// A Wii game's save in its build's store (`save_import.rs`), which the game plays in rooms.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModSaveInfo {
    pub folder: String,
    #[serde(with = "crate::serde_js::number")]
    pub files: f64,
    #[serde(with = "crate::serde_js::number")]
    pub bytes: f64,
    pub modified: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::nullable")]
    pub own_dolphin: Option<Option<ModOwnDolphinSave>>,
}

/// The save imported, and where the one it replaced went (null: there was none).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModSaveImportResult {
    pub save: ModSaveInfo,
    pub backup: Option<String>,
}

/// A uid in JSON: an empty text is falsy, so none.
fn truthy_uid<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    Ok(Option::<String>::deserialize(deserializer)?.filter(|uid| !uid.is_empty()))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModsHostOptions {
    pub build_id: String,
    pub public: bool,
    /// The signed-in player: `None` where the page's `uid` is falsy, else its `String()`, which
    /// is empty for a truthy value with no text (`[]`) as setup.rs reads the page's. An empty text
    /// in JSON is none.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "truthy_uid")]
    pub uid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<bool>,
    /// The room is a tournament set's (docs/design/tournaments.md §19.5): mm opens it under the
    /// set's key (`<tournament's code>/<event>/<set>`), private, for the set's players and the
    /// tournament's staff, and it runs the event's codes, whatever the game's own are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tournament: Option<ModsHostSet>,
    /// The room plays `build_id`'s disc alone, no launcher and no SD card (an event of the plain
    /// disc, hosted by a player who has that disc only in a mod: room_match.rs `disc_only`, as a
    /// join).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disc_only: Option<bool>,
}

/// `ModsHostOptions.tournament`: the set's key and the event's codes as the tournament keeps them
/// (from its server: checked as typed-in codes are, [`crate::mods_manager::event_codes`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModsHostSet {
    pub key: String,
    #[serde(default)]
    pub codes: Value,
}

/// What an Other Games event plays (an event's `settings.game`): one of the TO's games as rooms
/// name it, and the codes its sets' rooms run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModEventGame {
    pub build: ModRoomBuild,
    pub codes: Vec<crate::code_keys::RoomCode>,
}

/// `hostSet`'s answer: hosting, or the player has no game that plays the event's (as `joinByCode`
/// says it, without a room).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "outcome")]
pub enum ModsHostSetResult {
    #[serde(rename = "hosting")]
    Hosting,
    #[serde(rename = "no-game", rename_all = "camelCase")]
    NoGame {
        name: String,
        hash: String,
        #[serde(serialize_with = "ppo_ipc::js::undefined_if_none")]
        disc_label: Option<String>,
        #[serde(serialize_with = "ppo_ipc::js::undefined_if_none")]
        closest: Option<ModsClosestGame>,
    },
}

/// What a joiner would download of a room's SD card.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum ModSdCardCheck {
    #[serde(rename = "same")]
    Same,
    #[serde(rename = "differs", rename_all = "camelCase")]
    Differs {
        #[serde(with = "crate::serde_js::number")]
        bytes: f64,
        #[serde(with = "crate::serde_js::number")]
        files: f64,
        names: Vec<String>,
        files_known: bool,
    },
    #[serde(rename = "unknown")]
    Unknown,
}

/// The player's answer to the SD card question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModsSdChoice {
    Yes,
    Overwrite,
    /// Another truthy value the page sent as `sdSync` (in the bridge's form): passed on as it is,
    /// into the room's file (`JSON.stringify`, which throws there for a BigInt or a
    /// value that contains itself).
    Other(Value),
}

impl ModsSdChoice {
    /// The answer's text (`Other`: none).
    pub fn as_str(&self) -> &'static str {
        match self {
            ModsSdChoice::Yes => "yes",
            ModsSdChoice::Overwrite => "overwrite",
            ModsSdChoice::Other(_) => "",
        }
    }
}

impl Serialize for ModsSdChoice {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            ModsSdChoice::Other(value) => value.serialize(serializer),
            answer => serializer.serialize_str(answer.as_str()),
        }
    }
}

impl<'de> Deserialize<'de> for ModsSdChoice {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match Value::deserialize(deserializer)? {
            Value::String(s) if s == "yes" => ModsSdChoice::Yes,
            Value::String(s) if s == "overwrite" => ModsSdChoice::Overwrite,
            other => ModsSdChoice::Other(other),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModsJoinOptions {
    pub build_id: String,
    pub code: String,
    /// As [`ModsHostOptions::uid`].
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "truthy_uid")]
    pub uid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sd_sync: Option<ModsSdChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disc_only: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trust_host: Option<bool>,
}

/// `closest` of a `no-game` answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModsClosestGame {
    pub build_id: String,
    /// "disc" | "sd".
    pub part: String,
    pub room_has_card: bool,
}

/// `ModsJoinResult` and `ModsJoinByCodeResult` (the second adds `no-game`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "outcome")]
pub enum ModsJoinResult {
    #[serde(rename = "joining")]
    Joining,
    #[serde(rename = "warning", rename_all = "camelCase")]
    Warning {
        build_id: String,
        code: String,
        host_name: String,
        codes: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        room_name: Option<String>,
        game_name: String,
    },
    #[serde(rename = "sd-card", rename_all = "camelCase")]
    SdCard {
        build_id: String,
        code: String,
        check: ModSdCardCheck,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        room_name: Option<String>,
    },
    /// Only from `joinByCode`: the code is a P+ room's, not an Other Games room's (bug report #767:
    /// a player typed their opponents' P+ room codes here), for the page to join it as a P+ room.
    #[serde(rename = "pplus-room")]
    PplusRoom { code: String },
    /// Only from `joinByCode`. `room` is `@accounts/types`' `PublicModRoom`, passed along as JSON.
    /// `discLabel` and `closest` are written `undefined` when the room has no label or no game is
    /// close (the bridge's undefined tag).
    #[serde(rename = "no-game", rename_all = "camelCase")]
    NoGame {
        name: String,
        hash: String,
        #[serde(default, serialize_with = "ppo_ipc::js::undefined_if_none")]
        disc_label: Option<String>,
        #[serde(default, serialize_with = "ppo_ipc::js::undefined_if_none")]
        closest: Option<ModsClosestGame>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        room: Option<Value>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModsRoomCardsOptions {
    pub uid: String,
    pub room_root: String,
    pub build_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModsJoinByCodeOptions {
    pub uid: String,
    pub code: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_reads_and_writes_absent_null_and_values() {
        let text = r#"{"id":"a","name":"n","discPath":"d","launcherPath":null,"sdPath":null,"cardCodes":null,"hash":null,"hashKey":null,"parts":{"disc":"x","launcher":null,"sd":false,"sdCard":null}}"#;
        let build: ModBuild = serde_json::from_str(text).unwrap();
        assert_eq!(build.card_codes, Some(None));
        assert_eq!(build.game_id, None);
        let back = serde_json::to_string(&build).unwrap();
        assert_eq!(
            back,
            r#"{"id":"a","name":"n","discPath":"d","launcherPath":null,"sdPath":null,"cardCodes":null,"hash":null,"parts":{"disc":"x","launcher":null,"sd":false,"sdCard":null},"hashKey":null}"#
        );
    }

    #[test]
    fn virtual_console_and_default_controller() {
        assert!(is_virtual_console(Some("NAAE"), Some("00010001414c4545")));
        assert!(!is_virtual_console(Some("RSBE"), Some("00010001414c4545")));
        assert!(!is_virtual_console(Some("NAAE"), Some("00010000414c4545")));
        assert_eq!(default_controller(Some("RSBE01"), Some(DiscPlatform::Wii), None), ModsController::Gc);
        assert_eq!(default_controller(Some("RMGE01"), Some(DiscPlatform::Wii), None), ModsController::Wiimote);
        assert_eq!(default_controller(Some("GALE01"), Some(DiscPlatform::Gamecube), None), ModsController::Gc);
        assert_eq!(default_controller(None, None, None), ModsController::Gc);
    }
}
