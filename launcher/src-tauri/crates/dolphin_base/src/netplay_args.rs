//! The command lines Dolphin is started with.

use crate::error::{DolphinError, DolphinResult};
use crate::from_others::ClipResolution;
use crate::node_path;
use crate::playback_textures::PlaybackTextures;

/// What of test mode reaches the command line: whether it is on, the harness port, the extra
/// arguments.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NetplayTestMode {
    /// True when the switches below apply.
    pub active: bool,
    pub harness_port: Option<u32>,
    pub dolphin_extra_args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NetplayArgsInput {
    /// Arguments selecting the User folder (`-u <User>`).
    pub user_args: Vec<String>,
    /// The launcher-managed SD card image with our plugin, or `None` to keep Dolphin's own setting.
    pub sd_card_image: Option<String>,
    /// What to boot (`-e`), or `None` to just open Dolphin.
    pub boot_file: Option<String>,
    pub test_mode: NetplayTestMode,
}

/// Logger.ini settings for every run, so a player always has a log to send ("Download logs"):
/// Logs/dolphin.log at info level (4) for the online code (`Brawlback`, `NETPLAY`), alerts and
/// errors (`MASTER`), boot and the game's own OSReport lines. Not the console: on Windows that is
/// OutputDebugString on every line, and the file has it all.
pub const LOGGING_CONFIG_ARGS: [&str; 18] = [
    "-C",
    "Logger.Options.WriteToFile=True",
    "-C",
    "Logger.Options.WriteToConsole=False",
    "-C",
    "Logger.Options.Verbosity=4",
    "-C",
    "Logger.Logs.Brawlback=True",
    "-C",
    "Logger.Logs.NETPLAY=True",
    "-C",
    "Logger.Logs.MASTER=True",
    "-C",
    "Logger.Logs.BOOT=True",
    "-C",
    "Logger.Logs.CORE=True",
    "-C",
    "Logger.Logs.OSREPORT=True",
];

/// Wii system settings every player's game must share. The Wii's aspect ratio (Config > Wii >
/// Aspect Ratio, SYSCONF `IPL.AR`) frames Brawl's camera, and a screen KO places the fighter from
/// the camera: two players with different values desynced on every screen KO (prod 2026-10-12).
/// Pinned to a fresh install's 16:9; Dolphin writes it into the Wii's settings at boot. Brawl's own
/// Options > Screen is pinned at every match start: the setting by Dolphin, the camera by the plugin.
/// How the picture is shown (Graphics > Aspect Ratio, window size, resolution) is not game state and
/// stays the player's.
pub const WII_SETTINGS_CONFIG_ARGS: [&str; 2] = ["-C", "SYSCONF.IPL.AR=True"];

fn push(args: &mut Vec<String>, more: &[&str]) {
    args.extend(more.iter().map(|a| a.to_string()));
}

/// The netplay Dolphin's command line on Play.
///
/// Settings are made with `-C System.Section.Key=Value`, which sets Dolphin's command-line config
/// layer for this run: logging (`LOGGING_CONFIG_ARGS`), the Wii settings players share
/// (`WII_SETTINGS_CONFIG_ARGS`) and the SD card. `[General] WiiSDCardPath`
/// is `MAIN_WII_SD_CARD_IMAGE_PATH`. The card is also forced in (`[Core] WiiSDCard`) and folder sync
/// off (`[Core] WiiSDCardEnableFolderSync`), which would otherwise rebuild the image from a folder.
/// Test-mode switches (harness port, extra arguments) go last.
pub fn build_netplay_dolphin_args(input: &NetplayArgsInput) -> DolphinResult<Vec<String>> {
    let mut args = input.user_args.clone();
    push(&mut args, &LOGGING_CONFIG_ARGS);
    push(&mut args, &WII_SETTINGS_CONFIG_ARGS);
    if let Some(sd_card_image) = input.sd_card_image.as_deref().filter(|s| !s.is_empty()) {
        let sd = node_path::resolve(&[sd_card_image]);
        if sd.contains('=') {
            // Dolphin splits `-C` values at '=': such a path would be cut short.
            return Err(DolphinError::new(format!("The SD card path cannot contain \"=\": {sd}")));
        }
        args.push("-C".into());
        args.push(format!("Dolphin.General.WiiSDCardPath={sd}"));
        push(&mut args, &["-C", "Dolphin.Core.WiiSDCard=True", "-C", "Dolphin.Core.WiiSDCardEnableFolderSync=False"]);
    }
    if let Some(boot_file) = input.boot_file.as_deref().filter(|s| !s.is_empty()) {
        args.push("-e".into());
        args.push(boot_file.to_string());
    }
    if input.test_mode.active {
        if let Some(harness_port) = input.test_mode.harness_port {
            args.push("--harness-port".into());
            args.push(harness_port.to_string());
        }
        args.extend(input.test_mode.dolphin_extra_args.iter().cloned());
    }
    Ok(args)
}

/// `NetplayArgsInput & { textures? }`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PlaybackArgsInput {
    pub input: NetplayArgsInput,
    /// The netplay User folder's HD textures (playback_textures.rs), or `None` for its own User folder's.
    pub textures: Option<PlaybackTextures>,
}

/// The playback Dolphin's command line (docs/design/replays.md §6.2): its own User folder (its own
/// graphics, hotkeys and window), but the game from the netplay install: P+'s netplay launcher DOL
/// and the same patched SD card, never a second copy. The card is shared with a Play Dolphin that
/// may run at the same time, so this run may not write to it (`[Core] WiiSDCardAllowWrites`), and
/// a replay is never recorded again (`[Online] SaveReplays`). With `textures`, the netplay User
/// folder's `Load` (`[General] LoadPath`) and custom textures on (`[Settings] HiresTextures`), so a
/// replay shows the texture pack the game was played with, not prefetched when Play doesn't
/// prefetch it (`[Settings] CacheHiresTextures`); a path with "=" leaves them out. The comm file
/// (`-i`) says what to play; PlaybackDolphinInstance adds it.
pub fn build_playback_dolphin_args(playback: &PlaybackArgsInput) -> DolphinResult<Vec<String>> {
    let mut input = playback.input.clone();
    input.test_mode.harness_port = None;
    let mut args = build_netplay_dolphin_args(&input)?;
    push(&mut args, &["-C", "Dolphin.Core.WiiSDCardAllowWrites=False", "-C", "Dolphin.Online.SaveReplays=False"]);
    let load = playback.textures.as_ref().map(|t| node_path::resolve(&[&t.load_path]));
    if let Some(load) = load.filter(|l| !l.is_empty() && !l.contains('=')) {
        args.push("-C".into());
        args.push(format!("Dolphin.General.LoadPath={load}"));
        push(&mut args, &["-C", "Graphics.Settings.HiresTextures=True"]);
        if playback.textures.as_ref().and_then(|t| t.prefetch) == Some(false) {
            push(&mut args, &["-C", "Graphics.Settings.CacheHiresTextures=False"]);
        }
    }
    Ok(args)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderDolphinSettings {
    pub music: bool,
    pub resolution: ClipResolution,
}

/// What a render Dolphin adds for the input display (Settings > Game > Input Display's Show in
/// replays, ppo_common::input_display `for_replays`): a video shows it as replays do, drawn into
/// each frame (core/ui InputDisplayUI.h DrawOnFrame), at the setting's place and size. On the
/// command line, as the rest of a render's settings.
pub fn build_render_input_display_args(input_display: ppo_common::input_display::InputDisplaySettings) -> Vec<String> {
    let d = input_display.for_replays();
    vec![
        "-C".to_string(),
        format!("Dolphin.Online.InputDisplay={}", if d.enabled { "True" } else { "False" }),
        "-C".to_string(),
        format!("Dolphin.Online.InputDisplayX={}", d.x),
        "-C".to_string(),
        format!("Dolphin.Online.InputDisplayY={}", d.y),
        "-C".to_string(),
        format!("Dolphin.Online.InputDisplayWidth={}", d.width),
    ]
}

/// Changes to the SD card a render Dolphin reads, kept in a file beside it, never written into the
/// card (Dolphin's `[Core] WiiSDCardOverlay`, SDCardOverlayStorage): the Skins tab's costume being
/// tried (ppo-skins). `write` gets the card the Dolphin boots and answers the overlay file it wrote.
#[derive(Clone)]
pub struct CardOverlay {
    /// What the overlay holds: a Dolphin started with another key (or none) starts again.
    pub key: String,
    pub write: std::sync::Arc<dyn Fn(String) -> futures::future::BoxFuture<'static, Result<String, String>> + Send + Sync>,
}

impl std::fmt::Debug for CardOverlay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CardOverlay").field("key", &self.key).finish()
    }
}

/// A render Dolphin making the Skins tab's previews (ppo-skins): never the input display, and the
/// card read through `overlay` when a costume is tried.
#[derive(Debug, Clone, Default)]
pub struct SkinPreview {
    pub overlay: Option<CardOverlay>,
}

/// The command line's part for an overlay file.
pub fn card_overlay_args(file: &str) -> Vec<String> {
    vec!["-C".to_string(), format!("Dolphin.Core.WiiSDCardOverlay={file}")]
}

/// The command line's part for the list of cards with the player's skins and each build's textures
/// (`[Core] WiiSDCardList`, ppo-skins card_list.rs). Dolphin splits `-C` values at '=': a path with one
/// is left out.
pub fn card_list_args(file: &str) -> Vec<String> {
    if file.contains('=') {
        return Vec::new();
    }
    vec!["-C".to_string(), format!("Dolphin.Core.WiiSDCardList={file}")]
}

/// The internal resolution a video's height needs: the game's 528 lines scaled to at least it.
pub fn render_internal_resolution(resolution: ClipResolution) -> u32 {
    resolution.div_ceil(528)
}

/// What a render Dolphin adds to the playback Dolphin's command line (render_queue.rs): no window at
/// all (`-b --render`: the comm file's `render` mode writes the video), as fast as the PC goes
/// (`[Core] EmulationSpeed` 0: frames are never dropped, the video is timed by the game), silent
/// (`[DSP] Volume`: the video gets the game's samples before the volume), not fullscreen, at the
/// internal resolution the video's height needs (480: 1x, 720 and 1080: 2x and 3x... ), the
/// job's music (`[Online] Music`: off applies P+'s Music Off code), never potato mode (`[Online]
/// PotatoMode`: a video shows the whole stage whatever this PC plays with), the screen shake as it
/// was played (`[Online] DisableScreenShake`: likewise), and shaders compiled before the
/// draw that needs them (`ShaderCompilationMode` 0, synchronous): the default skip-drawing mode
/// leaves out every draw whose shader is still compiling, which a render, running faster than real
/// time from its own shader cache, put in its videos as fighters, HUD and stage parts missing from
/// the first second of a clip.
pub fn build_render_dolphin_args(settings: RenderDolphinSettings) -> Vec<String> {
    vec![
        "-b".to_string(),
        "--render".to_string(),
        "-C".to_string(),
        "Dolphin.Core.EmulationSpeed=0".to_string(),
        "-C".to_string(),
        "Dolphin.DSP.Volume=0".to_string(),
        "-C".to_string(),
        "Dolphin.Display.Fullscreen=False".to_string(),
        "-C".to_string(),
        format!("Graphics.Settings.InternalResolution={}", render_internal_resolution(settings.resolution)),
        "-C".to_string(),
        format!("Dolphin.Online.Music={}", if settings.music { "True" } else { "False" }),
        "-C".to_string(),
        "Dolphin.Online.PotatoMode=False".to_string(),
        "-C".to_string(),
        "Dolphin.Online.DisableScreenShake=False".to_string(),
        "-C".to_string(),
        "Graphics.Settings.ShaderCompilationMode=0".to_string(),
    ]
}
