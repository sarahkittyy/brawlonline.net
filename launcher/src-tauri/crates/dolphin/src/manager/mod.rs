//! `DolphinManager`, in control of every Dolphin the launcher opens for actual use:
//! playing netplay, viewing replays and configuring Dolphin.
//!
//! Differences from Slippi: one Dolphin build (ours) serves both netplay and playback; it ships
//! inside the launcher package and is installed into userData/netplay from there (so it updates
//! with the launcher) instead of being downloaded; P+'s own files (SD card, launcher DOLs, Brawl
//! save template) are downloaded from P+'s official release at setup, with Slippi's Dolphin
//! download progress; and Play boots P+'s netplay launcher DOL with the Brawl disc as Dolphin's
//! default ISO, the way P+ does.
//!
//! The manager is one struct ([`DolphinManager`], a handle: clones are the same manager) whose
//! methods live in files by area: `closing.rs` (closing for quit, a switch, Brawlback, another
//! game, an update), `to_game.rs` (settings sent to a running game), `paths.rs` (folders,
//! installations, the set-up, the version checks), `bundled.rs` (the bundled Dolphin's install and
//! repair), `configure.rs` (Configure, reset, import, Dolphin.ini both ways), `moving.rs` (the game
//! files and the Brawl Online folder), `pplus_files.rs` (the share of Project+'s files the set-up
//! gets), `progress.rs` (the Play button's events), `playback.rs` (replays, renders, spectating),
//! `netplay.rs` (Play), `emissary_launch.rs`, `other_games.rs` (mods, Project Punch, mods of
//! Project+, the search's games), `cards.rs` (SD cards, the Brawl save, the plugin), `releases.rs`
//! (Project+'s card and its older releases), `snapshots.rs` and `card_migration.rs`.
//!
//! The state (README.md, "Design"): all of the manager's fields are in [`State`] behind one
//! `std::sync::Mutex`, taken for a run of synchronous code between two waits and never held
//! across an `await`, a listener, a callback or a call into another crate. Installs and probes
//! kept in fields (the bundled install, Project+'s install, ...) are [`Promise`]s: tasks that run
//! by themselves, shared by every caller.

// Fields and helpers parts B and C use (launching, cards, snapshot makers) are here already.
#![allow(dead_code)]

mod adapter_let_go;
mod bundled;
mod card_migration;
mod cards;
mod closing;
mod configure;
mod emissary_launch;
mod moving;
mod netplay;
mod other_games;
mod paths;
mod playback;
mod playback_graphics;
mod pplus_files;
mod progress;
mod releases;
mod snapshots;
mod to_game;

pub use cards::HookFuture;
pub use configure::ConfigureOptions;
pub use emissary_launch::OnClosed;
pub use other_games::{GameSwitchRequest, OnlineGameSetup, ProjectPunchLaunch};
pub use releases::{PPlusVersionStates, PrepareProgressFn, RenderReleaseDecision, ReplayReleaseDecision};
pub use moving::{GameFilesMoveAction, GameFilesMoveResult, MainFolderGameFiles, MainFolderMoveResult, MainFolderReplays};

use crate::instance::{start_now, DolphinInstance, PlaybackDolphinInstance};
use futures::future::{BoxFuture, Shared};
use futures::FutureExt;
use ppo_common::clip_resolution::{clip_resolution, ClipResolution};
use ppo_common::online_games::{online_game, PPLUS_ONLINE_GAME};
use ppo_core::{AppInfo, Scope};
use ppo_dolphin_base::error::DolphinError;
use ppo_dolphin_base::render_queue::{RenderQueue, RenderQueueDeps};
use ppo_dolphin_base::repeat_play::{NetplayStart, SharedStart};
use ppo_dolphin_base::room_watch_files::{RoomWatchFiles, RoomWatchFilesDeps};
use ppo_dolphin_base::setup_progress::{create_progress_throttle, ProgressThrottle};
use ppo_dolphin_base::snapshot_makers::SnapshotMakers;
use ppo_dolphin_base::types::{
    DolphinEvent, DolphinPlaybackStatusEvent, DolphinRenderProgressEvent, NetplayLaunchResult, PlaybackMark, PlaybackOverlayFile,
    PlusFamilyLaunchResult, RenderJobState, ROOM_WATCH_INSTANCE_ID,
};
use ppo_dolphin_install::main_folder::{same_path, FolderMove};
use ppo_dolphin_install::pplus_versions::PPlusVersions;
use ppo_dolphin_install::InstallError;
use ppo_emissary::emissary::EmissaryRecomp;
use ppo_settings::SettingsManager;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

pub(crate) const LOG: Scope = Scope::new("dolphin/manager");

/// Progress events are sent at most this often per launch type (a 2 GB step has thousands of chunks).
pub const PROGRESS_INTERVAL_MS: f64 = 100.0;
/// How often the open netplay game's room watch clips file is looked at (room_watch_files).
pub const ROOM_WATCH_POLL_MS: u64 = 1000;

/// What the manager's methods fail with: an `Error` of a kind (`GameFilesMoveError`,
/// `DiskSpaceError`, ...), with Node's `code` and `path` where a file call threw.
pub type ManagerResult<T> = Result<T, InstallError>;

/// A promise kept in a field: a task that runs by itself (started at once, as an
/// async function is), whose value every caller that awaits it gets.
pub type Promise<T> = Shared<BoxFuture<'static, T>>;

/// Starts `task` as a promise: it runs here up to its first wait, the rest by itself.
pub(crate) fn promise<T: Clone + Send + Sync + 'static>(task: impl Future<Output = T> + Send + 'static) -> Promise<T> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    start_now(async move {
        let _ = tx.send(task.await);
    });
    rx.map(|value| value.expect("a promise's task ends with its value")).boxed().shared()
}

/// A promise that has not started yet ([`DeferredPromise::start`] starts it): kept in a field first,
/// started after the state's lock is let go.
pub(crate) struct DeferredPromise<T> {
    pub promise: Promise<T>,
    task: BoxFuture<'static, ()>,
}

impl<T> DeferredPromise<T> {
    pub fn start(self) {
        start_now(self.task);
    }
}

pub(crate) fn deferred<T: Clone + Send + Sync + 'static>(task: impl Future<Output = T> + Send + 'static) -> DeferredPromise<T> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    DeferredPromise {
        promise: rx.map(|value| value.expect("a promise's task ends with its value")).boxed().shared(),
        task: async move {
            let _ = tx.send(task.await);
        }
        .boxed(),
    }
}

/// `String(err)` of an error: `<name>: <message>`, as the log line has it (no stack under it).
pub(crate) fn error_text(err: &InstallError) -> String {
    format!("{}: {}", err.name(), err.message)
}

/// `err instanceof Error ? err.message : String(err)`.
pub(crate) fn error_message(err: &InstallError) -> String {
    err.message.clone()
}

/// A failed save of the Settings file, as the error it rejects with.
pub(crate) fn settings_error(err: ppo_settings::SettingsError) -> InstallError {
    let out = InstallError::new(err.message);
    if err.code.is_empty() {
        out
    } else {
        out.with_code(err.code)
    }
}

/// `dialog.showMessageBox`'s options, as `confirmAdoptGameFiles` gives them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageBoxOptions {
    /// "question".
    pub kind: String,
    pub buttons: Vec<String>,
    pub default_id: u32,
    pub cancel_id: u32,
    /// The replay question's "Replay"; none in confirmAdoptGameFiles.
    pub title: Option<String>,
    pub message: String,
    pub detail: String,
    /// Whether the box has a launcher window as its parent: true for
    /// `confirmAdoptGameFiles` (`showMessageBox(window, options)`, the focused window, else the first,
    /// free-floating only when there is none), false for the replay's play-anyway question
    /// (`showMessageBox(options)`, no window).
    pub on_window: bool,
}

/// What the manager needs of the app besides its values ([`AppInfo`]): message boxes, the
/// environment, a search game's picture. The app implements it.
pub trait DolphinHost: Send + Sync {
    /// `process.env[name]`.
    fn env(&self, name: &str) -> Option<String> {
        ppo_dolphin_install::paths::process_env(name)
    }

    /// `dialog.showMessageBox(window, options)` on the launcher's window (the focused one, else the
    /// first; free-floating when there is none, never over a game): the button pressed.
    fn show_message_box(&self, options: MessageBoxOptions) -> BoxFuture<'static, u32>;

    /// The download and the picture handling for a search game's picture (search_game_art). None: no picture is
    /// kept (the app gives one).
    fn search_game_art_host(&self) -> Option<Arc<dyn ppo_dolphin_base::search_game_art::SearchGameArtHost>> {
        None
    }
}

/// The playback instance's engine: EmissaryRecomp when Play plays with it, else the playback Dolphin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackEngine {
    Dolphin,
    Emissary,
}

/// `replayMarks`: a replay's stars on the seek bar (ppo-replays).
pub type ReplayMarksFn = Arc<dyn Fn(Vec<String>) -> BoxFuture<'static, ManagerResult<Vec<PlaybackMark>>> + Send + Sync>;
/// `modBuilds`: the configured Brawl Mods builds (ppo-dolphin-mods).
pub type ModBuildsFn = Arc<dyn Fn() -> Vec<ppo_dolphin_mods::types::ModBuild> + Send + Sync>;
/// `gameReleases`: older releases of catalog games kept for replays (ppo-dolphin-games).
pub type GameReleasesFn =
    Arc<dyn Fn() -> BoxFuture<'static, ManagerResult<Vec<ppo_dolphin_games::types::KeptRelease>>> + Send + Sync>;
/// `launchGate`: runs before a new Dolphin starts and throws to stop it.
pub type LaunchGateFn = Arc<dyn Fn() -> BoxFuture<'static, ManagerResult<()>> + Send + Sync>;
/// What a card list is for (ppo-skins card_list.rs `ListUse`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardListUse {
    /// Online. `running`: for the Dolphin that is open already.
    Play { running: bool },
    Offline,
    /// Training Mode's own card.
    Training,
    /// Replays and watched games. `running`: a playback Dolphin is open already.
    Replays { running: bool },
    /// Videos of replays.
    Renders,
    Snapshot,
    /// The builds' texture folders alone (skin previews, older releases' replays, Other Games rooms).
    Textures,
}
/// The player's skins on the cards of the Brawl builds, and each build's own textures (ppo-skins).
pub trait BuildCards: Send + Sync {
    /// Writes the list a Dolphin starts with; its file. `card`: the build (its id in the games
    /// catalog, "pplus") and the card it plays, when that isn't the installed game's own.
    fn list(&self, for_: CardListUse, card: Option<(String, String)>) -> BoxFuture<'static, Result<String, String>>;
    /// EmissaryRecomp's list (`BRAWL_SD_CARD_LIST`) beside the one `list` answered.
    fn recomp_list(&self, file: &str) -> String;
    /// The builds' folders of custom textures, as a file EmissaryRecomp reads (`BRAWL_TEXTURE_FOLDERS`); None without
    /// any. `card` as `list`'s.
    fn texture_folders(&self, card: Option<(String, String)>) -> BoxFuture<'static, Result<Option<String>, String>>;
    /// Puts what the game saved in the last Dolphin on its card. No Dolphin has a card open.
    fn keep_written(&self) -> BoxFuture<'static, ()>;
    /// Changes when the skins do (a file's size and time).
    fn stamp(&self) -> BoxFuture<'static, String>;
}
/// `replayPathRebaser`: points the replay database's rows at a moved folder.
pub type ReplayPathRebaserFn = Arc<dyn Fn(FolderMove) -> BoxFuture<'static, ManagerResult<()>> + Send + Sync>;
/// `emissary`: EmissaryRecomp (ppo-emissary).
pub type EmissaryFn = Arc<dyn Fn() -> EmissaryRecomp + Send + Sync>;
/// A listener of the manager's events (`events.subscribe`).
pub type EventListener = Arc<dyn Fn(&DolphinEvent) + Send + Sync>;

/// `projectPlusLook`: the launcher's look (ppo-game-assets).
#[derive(Clone)]
pub struct ProjectPlusLook {
    /// Copies what of the look comes from Project+'s card before the card is removed.
    pub keep: Arc<dyn Fn(String) -> BoxFuture<'static, ManagerResult<()>> + Send + Sync>,
    /// Extracts it again after.
    pub refresh: Arc<dyn Fn() -> BoxFuture<'static, ManagerResult<()>> + Send + Sync>,
}

/// One entry of `plusFamilySdCardJobs` (part B's `_cardJob`).
#[derive(Clone)]
pub struct CardJob {
    /// Settles when the job does (`running.done.catch(() => undefined)`).
    pub done: Promise<()>,
    pub watchers: Arc<Mutex<Vec<(u64, Arc<dyn Fn(f64, f64) + Send + Sync>)>>>,
}

/// Stand-ins for methods the tests replace: every caller,
/// the manager's own included, gets the stand-in.
#[derive(Clone, Default)]
pub struct TestHooks {
    pub bundled_dolphin_ready: Option<Arc<dyn Fn() -> BoxFuture<'static, ()> + Send + Sync>>,
    /// Given the `dolphinType` as it came (any value the page sent).
    pub install_dolphin: Option<Arc<dyn Fn(ppo_dolphin_base::types::DolphinTypeValue) -> BoxFuture<'static, ManagerResult<()>> + Send + Sync>>,
    /// Stands in for dolphin_install's `sd_card::load_plugin`.
    pub load_plugin: Option<Arc<dyn Fn() -> cards::HookFuture<ppo_dolphin_install::sd_card::PluginBinary> + Send + Sync>>,
    /// Stands in for dolphin_install's `sd_card_in_place::card_online_files` (given the card).
    pub card_online_files: Option<Arc<dyn Fn(String) -> cards::HookFuture<Vec<ppo_dolphin_install::sd_card::SdFile>> + Send + Sync>>,
    /// Stands in for dolphin_install's `sd_card_in_place::prepare_card_in_place` (given the card).
    pub prepare_card_in_place:
        Option<Arc<dyn Fn(String) -> cards::HookFuture<ppo_dolphin_install::sd_card_in_place::InPlaceResult> + Send + Sync>>,
    /// The Project+ releases Play knows a card by (dolphin_install's `pplus_builds`): a test's card has made-up codes.
    pub pplus_builds: Option<Arc<[ppo_dolphin_install::pplus_builds::PPlusBuild]>>,
    /// The fetch of the Project+ versions store (pplus_versions), so that no test reads the hosted index.
    pub pplus_versions_fetch: Option<Arc<dyn ppo_dolphin_install::fetch::Fetch>>,
    /// Waited for by Play's close listener between taking the instance out and logging its exit
    /// lines (a test makes the listener slow there, as another thread can be).
    pub netplay_exit_lines: Option<Arc<dyn Fn() -> BoxFuture<'static, ()> + Send + Sync>>,
}

/// Every field of the manager, behind its one lock.
pub(crate) struct State {
    pub playback_dolphin_instances: Vec<(String, PlaybackDolphinInstance)>,
    /// The Project+ release each playback Dolphin's card is on (`None`: the launcher's own).
    pub playback_releases: Vec<(String, Option<String>)>,
    /// The card each playback Dolphin boots (and, from a shared games folder, the card its copy was made from): a
    /// card another of them changes must be one none of them has open.
    pub playback_cards: Vec<(String, Vec<String>)>,
    /// What each playback instance was started to play with: EmissaryRecomp when Play plays with it
    /// (replays, highlights, spectating; never a render or Configure), else the playback Dolphin. An
    /// instance that fell back to Dolphin still says EmissaryRecomp, so it isn't started again for each request.
    pub playback_engines: Vec<(String, PlaybackEngine)>,
    /// A render Dolphin's music and video height (set on its command line).
    pub render_settings: Vec<(String, String)>,
    /// Where a playback instance's window sits (`<comm>.window.json`): a Multiview cell's, kept for the
    /// instance started later as well. None for the rest.
    pub playback_windows: Vec<(String, serde_json::Value)>,
    /// The seek bar's launcher side (`<comm>.overlay.json`): the page's (use_playback_overlay.ts), for every playback Dolphin.
    pub playback_overlay: Option<PlaybackOverlayFile>,
    /// setPlaybackOverlay was given no `overlay`: `undefined` is kept, which a playback Dolphin's
    /// overlay write refuses ([`OVERLAY_OF_UNDEFINED`](playback::OVERLAY_OF_UNDEFINED)).
    pub playback_overlay_undefined: bool,
    /// A replay's stars on the seek bar (its highlights, hotkey clips and manual clips: ppo-replays), given
    /// to every replay played (`normal` / `queue`) once they are known; none without it.
    pub replay_marks: Option<ReplayMarksFn>,
    /// Configured Brawl Mods builds (ppo-dolphin-mods), for finding a mod's card when playing its replays.
    pub mod_builds: Option<ModBuildsFn>,
    /// Older releases of catalog games kept for replays (ppo-dolphin-games): a replay of one plays on it.
    pub game_releases: Option<GameReleasesFn>,
    /// The launcher's look (ppo-game-assets): `keep` copies what of it comes from Project+'s card before the card is
    /// removed (removeProjectPlus), `refresh` extracts it again after.
    pub project_plus_look: Option<ProjectPlusLook>,
    pub pplus_version_store: Option<PPlusVersions>,
    /// Cards put aside whose files were already taken for their release this run (pplusVersionStates).
    pub aside_cards_read: HashSet<String>,
    pub netplay_dolphin_instance: Option<DolphinInstance>,
    /// The netplay instance a close listener has just taken out of `netplay_dolphin_instance`, until
    /// it has logged its exit lines. The listener clears the field and logs those lines, and a
    /// close-if-idle wait (quit_if_idle) must not see it gone before them; the wait runs on another
    /// thread and counts this
    /// instance as still open (see [`DolphinManager::is_current_netplay`]).
    pub netplay_closing: Option<DolphinInstance>,
    pub emissary: Option<EmissaryFn>,
    /// A Brawlback match is on, in Brawlback's own Dolphin (ppo-brawlback).
    pub brawlback_match: Arc<dyn Fn() -> bool + Send + Sync>,
    /// The netplay game the launcher is closing for a Brawlback match: however it exits, it did not crash.
    pub netplay_closed_on_purpose: Option<DolphinInstance>,
    /// The open netplay instance is EmissaryRecomp (not Dolphin): it is always in its game.
    pub netplay_is_emissary: bool,
    /// When Play started the open netplay Dolphin, and whether it boots P+ (`None`: Configure's, or none).
    pub netplay_start: Option<NetplayStart>,
    /// The game the open netplay Dolphin plays when it is not Project+: a Brawl Mods build's name, or
    /// "Training Mode" (the training pack). `None` for Play's P+, Configure's, or none. That game has no P+ online plugin,
    /// so a room click is not handed to it (bug report #281).
    pub netplay_other_game: Option<String>,
    /// The mod of Project+ the netplay instance plays in P+'s online flow (launchPlusFamilyDolphin, in Dolphin
    /// or EmissaryRecomp): mm's id; `None` for P+ itself or another game. It takes P+'s hand-offs.
    pub netplay_plus_family: Option<String>,
    /// The catalog game id (`ModBuild.catalogId`) the open netplay instance plays online, if any.
    pub netplay_catalog_id: Option<String>,
    pub version_cache: HashMap<String, String>,
    /// The `--version` runs the set-up started, per executable, while they run (versionCache after).
    pub version_probes: HashMap<String, Promise<Option<String>>>,
    pub bundled_install: Option<Promise<Result<(), InstallError>>>,
    /// Whether bundledInstall finished: one that did is redone when the executable has gone since.
    pub bundled_install_done: bool,
    /// Whether an install of the bundled Dolphin has failed since the launcher started.
    pub bundled_install_failed: bool,
    /// Whether the page was told that the bundled Dolphin installs (see `bundled_dolphin_ready`).
    pub bundled_install_shown: bool,
    /// Whether the bundled Dolphin of another release (_otherReleaseBundledDolphin) was logged.
    pub other_release_logged: bool,
    pub project_plus_install: Option<Promise<Result<(), InstallError>>>,
    /// Switched to a mod: the share of P+'s files a mod needs, while it comes down (_ensureModBootFiles).
    pub mod_boot_install: Option<Promise<Result<(), InstallError>>>,
    /// True while Settings moves the game files (moveGameFiles): nothing may start Dolphin.
    pub moving_game_files: bool,
    /// Points the replay database's rows at moved folders (setReplayPathRebaser).
    pub replay_path_rebaser: Option<ReplayPathRebaserFn>,
    /// Start-up's move of game files out of the launcher's install folder, while it runs.
    pub install_folder_rescue: Option<Promise<bool>>,
    /// Runs before a new Dolphin starts and throws to stop it (the launcher's update check). `None`: only
    /// the default's snapshot makers' stop (any launch stops a snapshot maker first, snapshot_makers).
    pub launch_gate: Option<LaunchGateFn>,
    /// The player's skins and each build's textures (set_build_cards).
    pub build_cards: Option<Arc<dyn BuildCards>>,
    /// Room watch's clips in the open netplay game (followRoomWatchClips).
    pub room_watch_files: Option<Arc<RoomWatchFiles>>,
    pub render_queue: Option<RenderQueue>,
    pub snapshot_makers: Option<Arc<SnapshotMakers>>,
    /// The start's move to one card per game (`startCardMigration`): a game's card waits for it.
    pub card_migration: Option<Promise<()>>,
    pub snapshot_request_at: Option<String>,
    pub snapshot_request_running: bool,
    /// The last look for snapshots to make could not set up a game (an error, or EmissaryRecomp's maker refused): the
    /// next look is a whole one whatever its fingerprint (snapshot_fingerprint).
    pub snapshot_setup_trouble: bool,
    /// Each downloaded game's card being made ready or checked now (by its path), and who shows its progress: one at a
    /// time per card.
    pub plus_family_sd_card_jobs: HashMap<String, CardJob>,
}

impl State {
    fn new() -> Self {
        State {
            playback_dolphin_instances: Vec::new(),
            playback_releases: Vec::new(),
            playback_cards: Vec::new(),
            playback_engines: Vec::new(),
            render_settings: Vec::new(),
            playback_windows: Vec::new(),
            playback_overlay: None,
            playback_overlay_undefined: false,
            replay_marks: None,
            mod_builds: None,
            game_releases: None,
            project_plus_look: None,
            pplus_version_store: None,
            aside_cards_read: HashSet::new(),
            netplay_dolphin_instance: None,
            emissary: None,
            brawlback_match: Arc::new(|| false),
            netplay_closed_on_purpose: None,
            netplay_closing: None,
            netplay_is_emissary: false,
            netplay_start: None,
            netplay_other_game: None,
            netplay_plus_family: None,
            netplay_catalog_id: None,
            version_cache: HashMap::new(),
            version_probes: HashMap::new(),
            bundled_install: None,
            bundled_install_done: false,
            bundled_install_failed: false,
            bundled_install_shown: false,
            other_release_logged: false,
            project_plus_install: None,
            mod_boot_install: None,
            moving_game_files: false,
            replay_path_rebaser: None,
            install_folder_rescue: None,
            launch_gate: None,
            build_cards: None,
            room_watch_files: None,
            render_queue: None,
            snapshot_makers: None,
            card_migration: None,
            snapshot_request_at: None,
            snapshot_request_running: false,
            snapshot_setup_trouble: false,
            plus_family_sd_card_jobs: HashMap::new(),
        }
    }

    /// A rendering job is not over (`!["done", "error", "cancelled"].includes(job.state)`).
    pub fn rendering(&self) -> bool {
        self.render_queue.as_ref().is_some_and(|queue| {
            queue.jobs().iter().any(|job| !matches!(job.state, RenderJobState::Done | RenderJobState::Error | RenderJobState::Cancelled))
        })
    }

    pub fn playback_count(&self) -> usize {
        self.playback_dolphin_instances.len()
    }

    /// Whether a playback Dolphin that runs may have `card` open: one booted with it, or one whose card is not
    /// known (Configure's). Not one on another game's card (board card, 2026-12-17: after a launcher update, a
    /// Multiview cell could not spectate a REX game while the other cells played other games).
    pub fn playback_has_card(&self, card: &str) -> bool {
        self.playback_dolphin_instances.iter().any(|(id, _)| match map_get(&self.playback_cards, id) {
            Some(cards) => cards.iter().any(|open| same_path(open, card)),
            None => true,
        })
    }

    /// [`State::playback_has_card`], or the Play Dolphin booted with `card` (EmissaryRecomp's, or one without a card
    /// on its command line, may have any open).
    pub fn card_open(&self, card: &str) -> bool {
        let netplay = self.netplay_dolphin_instance.as_ref().is_some_and(|instance| {
            self.netplay_is_emissary || booted_card(instance).is_none_or(|open| same_path(open, card))
        });
        netplay || self.playback_has_card(card)
    }
}

/// The SD card a Dolphin was started with (`-C Dolphin.General.WiiSDCardPath=`, build_netplay_dolphin_args).
fn booted_card(instance: &DolphinInstance) -> Option<&str> {
    instance.base_params().iter().find_map(|param| param.strip_prefix("Dolphin.General.WiiSDCardPath="))
}

/// `Map.set`: a key set again keeps its place.
pub(crate) fn map_set<V>(map: &mut Vec<(String, V)>, key: &str, value: V) {
    match map.iter_mut().find(|(k, _)| k == key) {
        Some(entry) => entry.1 = value,
        None => map.push((key.to_owned(), value)),
    }
}

/// `Map.get`.
pub(crate) fn map_get<'a, V>(map: &'a [(String, V)], key: &str) -> Option<&'a V> {
    map.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// `Map.delete`.
pub(crate) fn map_delete<V>(map: &mut Vec<(String, V)>, key: &str) -> bool {
    let before = map.len();
    map.retain(|(k, _)| k != key);
    map.len() != before
}

pub(crate) struct Inner {
    pub settings: SettingsManager,
    pub app: AppInfo,
    pub host: Arc<dyn DolphinHost>,
    pub state: Mutex<State>,
    listeners: Mutex<(u64, Vec<(u64, EventListener)>)>,
    pub progress: Mutex<ProgressThrottle>,
    /// Play and the playback Dolphin start one at a time: both may write the plugin into P+'s card
    /// (sd_card_in_place). Bug report #19 (2026-10-15): Spectate clicked again during the
    /// first start's 2 GB copy (before one card per game) started a second copy, which deleted the first
    /// one's `.partial`; both failed, every time.
    pub sd_card_starts: tokio::sync::Mutex<()>,
    /// The Play start that is running, per boot choice: Play pressed again waits for it (repeat_play).
    pub netplay_starts: SharedStart<bool, Result<NetplayLaunchResult, InstallError>>,
    /// A mod of Project+ started for online play (launchPlusFamilyDolphin), by the game's id.
    pub plus_family_starts: SharedStart<String, Result<PlusFamilyLaunchResult, InstallError>>,
    pub test_hooks: Mutex<TestHooks>,
}

/// The Dolphin manager. Cheap to clone: every clone is the same manager.
#[derive(Clone)]
pub struct DolphinManager(pub(crate) Arc<Inner>);

/// `events.subscribe(listener)`'s subscription.
pub struct EventSubscription {
    manager: Weak<Inner>,
    id: u64,
}

impl EventSubscription {
    pub fn unsubscribe(self) {
        if let Some(inner) = self.manager.upgrade() {
            inner.listeners.lock().unwrap().1.retain(|(id, _)| *id != self.id);
        }
    }
}

impl DolphinManager {
    /// A manager of `settings`; `app` is the app's values (paths, packaged, version, platform),
    /// `host` the rest of what it needs of the app (dialogs, the environment).
    pub fn new(settings: SettingsManager, app: AppInfo, host: Arc<dyn DolphinHost>) -> Self {
        DolphinManager(Arc::new(Inner {
            settings,
            app,
            host,
            state: Mutex::new(State::new()),
            listeners: Mutex::new((0, Vec::new())),
            progress: Mutex::new(create_progress_throttle(PROGRESS_INTERVAL_MS, None)),
            sd_card_starts: tokio::sync::Mutex::new(()),
            netplay_starts: SharedStart::new(),
            plus_family_starts: SharedStart::new(),
            test_hooks: Mutex::new(TestHooks::default()),
        }))
    }

    pub(crate) fn weak(&self) -> Weak<Inner> {
        Arc::downgrade(&self.0)
    }

    pub(crate) fn from_weak(weak: &Weak<Inner>) -> Option<DolphinManager> {
        weak.upgrade().map(DolphinManager)
    }

    pub(crate) fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.state.lock().unwrap()
    }

    pub fn settings(&self) -> &SettingsManager {
        &self.0.settings
    }

    pub fn app(&self) -> &AppInfo {
        &self.0.app
    }

    /// `app.getPath("userData")`.
    pub(crate) fn user_data(&self) -> String {
        self.0.app.paths.user_data.to_string_lossy().into_owned()
    }

    /// `process.env[name]`.
    pub(crate) fn env(&self, name: &str) -> Option<String> {
        self.0.host.env(name)
    }

    /// See [`TestHooks`].
    #[doc(hidden)]
    pub fn set_test_hooks(&self, hooks: TestHooks) {
        *self.0.test_hooks.lock().unwrap() = hooks;
    }

    pub(crate) fn hooks(&self) -> TestHooks {
        self.0.test_hooks.lock().unwrap().clone()
    }

    /// `events.subscribe(listener)`: every event from now on, called with no lock of the manager held.
    pub fn subscribe(&self, listener: impl Fn(&DolphinEvent) + Send + Sync + 'static) -> EventSubscription {
        let mut listeners = self.0.listeners.lock().unwrap();
        listeners.0 += 1;
        let id = listeners.0;
        listeners.1.push((id, Arc::new(listener)));
        EventSubscription { manager: self.weak(), id }
    }

    /// `eventSubject.next(event)`: the subscribers there are now, in order.
    pub(crate) fn emit(&self, event: DolphinEvent) {
        let listeners: Vec<EventListener> = self.0.listeners.lock().unwrap().1.iter().map(|(_, l)| l.clone()).collect();
        for listener in listeners {
            listener(&event);
        }
    }

    /// `replayMarks = hook`.
    pub fn set_replay_marks(&self, hook: Option<ReplayMarksFn>) {
        self.state().replay_marks = hook;
    }

    /// `modBuilds = hook`.
    pub fn set_mod_builds(&self, hook: Option<ModBuildsFn>) {
        self.state().mod_builds = hook;
    }

    /// `gameReleases = hook`.
    pub fn set_game_releases(&self, hook: Option<GameReleasesFn>) {
        self.state().game_releases = hook;
    }

    /// `projectPlusLook = look`.
    pub fn set_project_plus_look(&self, look: Option<ProjectPlusLook>) {
        self.state().project_plus_look = look;
    }

    /// Room watch's clips in the open netplay game (room_watch_files): its clips file as playback statuses of
    /// ROOM_WATCH_INSTANCE_ID (the page's manual_clips.ts, use_playback_overlay.ts), and the seek bar's launcher side
    /// (setPlaybackOverlay's) written for it. Once, at the start.
    pub fn follow_room_watch_clips(&self) {
        let mut state = self.state();
        if state.room_watch_files.is_some() {
            return;
        }
        let (dir_of, overlay_of, status_of) = (self.weak(), self.weak(), self.weak());
        let files = Arc::new(RoomWatchFiles::new(RoomWatchFilesDeps {
            online_dir: Box::new(move || {
                let manager = DolphinManager::from_weak(&dir_of)?;
                if manager.state().netplay_dolphin_instance.is_none() {
                    return None;
                }
                Some(manager.netplay_online_dir())
            }),
            overlay: Box::new(move || DolphinManager::from_weak(&overlay_of)?.state().playback_overlay.clone()),
            on_status: Box::new(move |status| {
                if let Some(manager) = DolphinManager::from_weak(&status_of) {
                    manager.emit(DolphinEvent::PlaybackStatus(DolphinPlaybackStatusEvent {
                        instance_id: ROOM_WATCH_INSTANCE_ID.to_owned(),
                        status,
                    }));
                }
            }),
        }));
        state.room_watch_files = Some(files.clone());
        drop(state);
        // (`timer.unref()`: it holds nothing open; it ends with the runtime.)
        tokio::spawn(async move {
            let period = Duration::from_millis(ROOM_WATCH_POLL_MS);
            let mut timer = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
            loop {
                timer.tick().await;
                let files = files.clone();
                tokio::spawn(async move { files.tick().await });
            }
        });
    }

    /// The rendered videos' height (Settings > Clips).
    pub fn clip_resolution(&self) -> ClipResolution {
        let value = self.0.settings.get_value();
        clip_resolution(value.get("settings").and_then(|s| s.get("clipResolution")).unwrap_or(&serde_json::Value::Null))
    }

    /// Highlights rendered to video (render_queue), into the Clips folder (Settings > Clips).
    pub fn renders(&self) -> RenderQueue {
        let mut state = self.state();
        if let Some(queue) = &state.render_queue {
            return queue.clone();
        }
        let (launch_of, emit_of) = (self.weak(), self.weak());
        let settings = self.0.settings.clone();
        let queue = RenderQueue::new(RenderQueueDeps {
            launch: Box::new(move |key| {
                let manager = DolphinManager::from_weak(&launch_of);
                async move {
                    let manager = manager.ok_or_else(|| DolphinError::new("The Dolphin manager is gone"))?;
                    Ok(manager.launch_render_dolphin(key))
                }
                .boxed()
            }),
            folder: Box::new(move || settings.get_clips_folder()),
            emit: Box::new(move |job| {
                if let Some(manager) = DolphinManager::from_weak(&emit_of) {
                    manager.emit(DolphinEvent::RenderProgress(DolphinRenderProgressEvent { job }));
                }
            }),
            now: None,
            sleep: None,
            concat: None,
        });
        state.render_queue = Some(queue.clone());
        queue
    }

    /// No new Dolphin (Play, replays, Configure) starts while `gate` throws. A running one is left alone.
    pub fn set_launch_gate(&self, gate: LaunchGateFn) {
        self.state().launch_gate = Some(gate);
    }

    /// The Brawl builds read their cards through the overlays `cards` writes (the player's skins). The
    /// cards themselves only get what the game saves.
    pub fn set_build_cards(&self, cards: Arc<dyn BuildCards>) {
        self.state().build_cards = Some(cards);
    }

    /// The command line's part for a Dolphin that plays Brawl builds: nothing when the list can't be
    /// made (the game then plays as it is).
    pub(crate) async fn build_cards_args(&self, for_: CardListUse, card: Option<(String, String)>) -> Vec<String> {
        let Some(cards) = self.state().build_cards.clone() else { return Vec::new() };
        match cards.list(for_, card).await {
            Ok(file) => ppo_dolphin_base::netplay_args::card_list_args(&file),
            Err(e) => {
                LOG.error(format!("The skins were left out: {e}"));
                Vec::new()
            }
        }
    }

    /// [`BuildCards::stamp`]: empty without skins.
    pub(crate) async fn build_cards_stamp(&self) -> String {
        let cards = self.state().build_cards.clone();
        match cards {
            Some(cards) => cards.stamp().await,
            None => String::new(),
        }
    }

    /// What the game saved in the last netplay Dolphin goes on its card (with skins on, it was kept
    /// beside): when it closes, and before the next one's card is made ready, for a launcher that was
    /// closed first.
    pub async fn keep_card_writes(&self) {
        let cards = {
            let state = self.state();
            state.build_cards.clone().filter(|_| state.netplay_dolphin_instance.is_none())
        };
        if let Some(cards) = cards {
            cards.keep_written().await;
        }
    }

    /// A Play press has begun: no snapshot maker runs or starts from here on, not only from its launch (the steps
    /// before it prepare the same cards, and a maker that started meanwhile held the launch up).
    pub(crate) fn hold_snapshot_makers(&self) {
        // (The lock is let go first: a look asks for it.)
        let makers = self.state().snapshot_makers.clone();
        if let Some(makers) = makers {
            makers.hold();
        }
    }

    /// `this.launchGate()`: a running snapshot maker stops first, then the gate set (if any).
    pub(crate) async fn launch_gate(&self) -> ManagerResult<()> {
        let (makers, gate) = {
            let state = self.state();
            (state.snapshot_makers.clone(), state.launch_gate.clone())
        };
        if let Some(makers) = makers {
            makers.stop().await;
        }
        if let Some(gate) = gate {
            gate().await?;
        }
        Ok(())
    }

    /// Brawlback crossplay (ppo-brawlback): while `in_match`, Brawlback's own Dolphin plays a
    /// match. It has the controller adapter, so no game of ours starts beside it, and the launcher
    /// counts as busy.
    pub fn set_brawlback_match(&self, in_match: Arc<dyn Fn() -> bool + Send + Sync>) {
        self.state().brawlback_match = in_match;
    }

    pub(crate) fn brawlback_match(&self) -> bool {
        let in_match = self.state().brawlback_match.clone();
        in_match()
    }

    /// Play, a room, Other Games or Project Punch while a Brawlback match is on: its Dolphin is the open game.
    pub(crate) fn assert_no_brawlback_match(&self) -> ManagerResult<()> {
        if self.brawlback_match() {
            return Err(InstallError::new("Dolphin is already open with a game. Close it first."));
        }
        Ok(())
    }

    /// EmissaryRecomp (ppo-emissary): Play starts it instead of Dolphin when Settings > Game says so.
    pub fn set_emissary(&self, emissary: EmissaryFn) {
        self.state().emissary = Some(emissary);
    }

    /// `this.emissary?.()`.
    pub(crate) fn emissary(&self) -> Option<EmissaryRecomp> {
        let emissary = self.state().emissary.clone();
        emissary.map(|make| make())
    }

    /// True while the netplay Dolphin the launcher started (Play, or Configure) is running.
    pub fn is_netplay_running(&self) -> bool {
        self.state().netplay_dolphin_instance.is_some()
    }

    /// What the open netplay Dolphin plays instead of Project+ (a Brawl Mods build's name, or
    /// "Training Mode"), or `None` (P+, Configure's, or none open). P+'s rooms, Direct and queues can't
    /// be handed to that game: it has no P+ online plugin, so it would hold the request without ever
    /// going there (bug report #281).
    pub fn running_other_game(&self) -> Option<String> {
        let state = self.state();
        state.netplay_dolphin_instance.as_ref().and(state.netplay_other_game.clone())
    }

    /// The mod of Project+ the open netplay instance plays in P+'s online flow (mm's id), or `None` (Project+, none).
    pub fn running_plus_family(&self) -> Option<String> {
        let state = self.state();
        state.netplay_dolphin_instance.as_ref().and(state.netplay_plus_family.clone())
    }

    /// The game that keeps a room, Direct or queue from being handed to the open netplay instance, by its name, or
    /// `None`: a game without P+'s online plugin (runningOtherGame), or a game of P+'s online flow other than the one
    /// the client is switched to (Settings `onlineGame`, the logo's menu: a Cobalt game would search Cobalt's
    /// queue for a click made in Project+'s client).
    pub fn hand_off_refused_by(&self) -> Option<String> {
        let (running, plus_family, other_game) = {
            let state = self.state();
            (state.netplay_dolphin_instance.is_some(), state.netplay_plus_family.clone(), state.netplay_other_game.clone())
        };
        if !running {
            return None;
        }
        let want = online_game(Some(&self.0.settings.get().settings.online_game));
        if let Some(plus_family) = plus_family {
            return if plus_family == want.id { None } else { Some(online_game(Some(&plus_family)).name.to_owned()) };
        }
        if let Some(other_game) = other_game {
            return Some(other_game);
        }
        if want.id == PPLUS_ONLINE_GAME {
            None
        } else {
            Some(online_game(Some(PPLUS_ONLINE_GAME)).name.to_owned())
        }
    }

    /// The catalog game id the open netplay instance plays in P+'s online flow, or `None`.
    pub fn running_catalog_id(&self) -> Option<String> {
        let state = self.state();
        state.netplay_dolphin_instance.as_ref().and(state.netplay_catalog_id.clone())
    }

    /// True while quitting the launcher would cut something off: a Dolphin it started is open (a game,
    /// a replay, Configure, a render), a render waits for its turn, or Dolphin, Project+ or the game
    /// files are being installed or moved. A downloaded launcher update waits for this to clear before
    /// it installs itself (AppUpdater.installWhenIdle).
    pub fn is_busy(&self) -> bool {
        let (netplay, brawlback_match) = {
            let state = self.state();
            (state.netplay_dolphin_instance.is_some(), state.brawlback_match.clone())
        };
        // (The Brawlback check is Brawlback's callback: called with no lock held.)
        if netplay || brawlback_match() {
            return true;
        }
        let state = self.state();
        state.playback_count() > 0
            || (state.bundled_install.is_some() && !state.bundled_install_done)
            || state.project_plus_install.is_some()
            || state.mod_boot_install.is_some()
            || state.moving_game_files
            || state.install_folder_rescue.is_some()
            || state.rendering()
    }

    /// True while EmissaryRecomp is the open netplay game.
    pub fn is_emissary_running(&self) -> bool {
        let state = self.state();
        state.netplay_dolphin_instance.is_some() && state.netplay_is_emissary
    }

    /// Why another game can't start while the netplay game stays open: it names EmissaryRecomp when
    /// that is what is open (Sarah's board: Play pressed with the recomp open said "Dolphin is already
    /// open"). The recomp has no window without its game, so it is just "open".
    pub fn netplay_open_message(&self) -> String {
        if self.is_emissary_running() {
            "Emissary is already open. Close it first.".to_owned()
        } else {
            "Dolphin is already open with a game. Close it first.".to_owned()
        }
    }

    /// The input delay and offline frames as a game takes them (`interpolates`: EmissaryRecomp interpolating).
    pub(crate) fn input_delay_for_game(&self, interpolates: bool) -> ppo_settings::InputDelayForGame {
        ppo_settings::InputDelayForGame {
            input_delay: self.0.settings.get_game_input_delay(interpolates),
            offline_input_delay: self.0.settings.get_offline_delay_frames(interpolates),
        }
    }

    /// The input delay and offline frames for the netplay game open now, or the next Dolphin when none is
    /// (ppo_common::input_delay: Match Offline plays a frame less in an EmissaryRecomp that
    /// interpolates).
    pub async fn input_delay_for_running_game(&self) -> ppo_settings::InputDelayForGame {
        let emissary_open = {
            let state = self.state();
            state.netplay_dolphin_instance.is_some() && state.netplay_is_emissary
        };
        let emissary = if emissary_open { self.emissary() } else { None };
        let interpolates = match emissary {
            Some(emissary) => emissary.interpolates().await,
            None => false,
        };
        self.input_delay_for_game(interpolates)
    }
}

#[cfg(test)]
mod card_open_tests {
    use super::*;
    use crate::instance::SpawnOptions;

    fn playback(state: &mut State, user_data: &str, id: &str, cards: Option<&[&str]>) {
        let instance = PlaybackDolphinInstance::new(user_data, "Dolphin.exe", Vec::new(), SpawnOptions::default(), None);
        map_set(&mut state.playback_dolphin_instances, id, instance);
        if let Some(cards) = cards {
            map_set(&mut state.playback_cards, id, cards.iter().map(|c| (*c).to_owned()).collect());
        }
    }

    #[test]
    fn only_a_dolphin_on_that_card_has_it_open() {
        let dir = tempfile::tempdir().unwrap();
        let user_data = dir.path().to_string_lossy().into_owned();
        let (pplus, rex) = ("C:/bo/netplay/User/Wii/sd.raw", "C:/bo/netplay/games/rex/sd.raw");
        let mut state = State::new();
        assert!(!state.card_open(rex));
        // Three Multiview cells on Project+'s card: REX's card can still change.
        for id in ["multiview-1", "multiview-2", "multiview-3"] {
            playback(&mut state, &user_data, id, Some(&[pplus]));
        }
        assert!(state.playback_has_card(pplus));
        assert!(!state.playback_has_card(rex));
        assert!(!state.card_open(rex));
        // A cell on REX's card (or its shared games folder's copy) has it.
        playback(&mut state, &user_data, "multiview-4", Some(&[rex, "C:/bo/netplay/pponline-sd-rex"]));
        assert!(state.card_open(rex));
        map_delete(&mut state.playback_dolphin_instances, "multiview-4");
        assert!(!state.card_open(rex));
        // Configure's playback Dolphin: its card is not known.
        playback(&mut state, &user_data, "configure", None);
        assert!(state.card_open(rex));
    }

    #[test]
    fn the_play_dolphin_has_the_card_on_its_command_line() {
        let (pplus, rex) = ("C:/bo/netplay/User/Wii/sd.raw", "C:/bo/netplay/games/rex/sd.raw");
        let mut state = State::new();
        let params = vec!["-C".to_owned(), format!("Dolphin.General.WiiSDCardPath={pplus}")];
        state.netplay_dolphin_instance = Some(DolphinInstance::new("Dolphin.exe", params, SpawnOptions::default()));
        assert!(state.card_open(pplus));
        assert!(!state.card_open(rex));
        // EmissaryRecomp's links its card into its own folder.
        state.netplay_is_emissary = true;
        assert!(state.card_open(rex));
        // Configure's (no card on its command line).
        state.netplay_is_emissary = false;
        state.netplay_dolphin_instance = Some(DolphinInstance::new("Dolphin.exe", Vec::new(), SpawnOptions::default()));
        assert!(state.card_open(rex));
    }
}
