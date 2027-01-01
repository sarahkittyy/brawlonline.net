//! Starting EmissaryRecomp for Play (docs/design/brawl-recompiled.md §8.2): the same game
//! the netplay Dolphin boots, set up in the recomp's own UserData before each start.
//!
//! - the online SD card (the game's one card, our plugin written into it) as `UserData/sd.raw`, a hard
//!   link (never a copy of 2 GB), opened read-only (BRAWL_SD_VOLATILE_WRITES: the game's writes stay
//!   in memory, as Dolphin's WiiSDCardAllowWrites=False);
//! - P+'s netplay codeset from that card (`/Project+/NETPLAY.GCT` + `gc.txt`) as
//!   `UserData/Codes/RSBE01.gct`: the recomp installs codes itself, there is no launcher DOL. A mod
//!   of P+ played online (ppo-dolphin-mods' plus_family) has its own card, and its codeset is its folder's
//!   (`/Cobalt/NETPLAY.GCT`, the one P+'s Netplay Launcher loads for it in Dolphin), or the first
//!   folder above it that has one (Combo Mode: files in `ComboMode+/rsbe`, codes in `ComboMode+`);
//! - Project Punch (ppo-project-punch) is P+ offline on a card of its own: the Offline
//!   Launcher's codeset (`/Project+/RSBE01.GCT`) and the card written to as Dolphin writes it (its
//!   settings). Its training menu is drawn after Brawl's frame-end token; the recomp shows such a
//!   picture at the XFB copy by itself since v0.7.23, as Dolphin does (docs/design/frame-end-present.md,
//!   "Overlays drawn after the token"), so Training Mode no longer asks for BRAWL_EARLY_PRESENT=0;
//! - BRAWL_ONLINE_BOOT_FILE: the file the netplay Dolphin would boot for the game (P+'s Netplay
//!   Launcher, or a mod's own), which the core names the game's build by (docs/design/pplus-mods.md
//!   §2), so a recomp and a Dolphin on the same build are the same build to mm;
//! - the Brawl save template (`<netplay>/pplus/NetplaySave`) as `UserData/NAND`, fresh each start,
//!   with the netplay Dolphin's own Brawl save in it: `title/00010000/52534245/data` is a link
//!   (a junction on Windows) to that folder of the netplay NAND, so the name tags, rules and records
//!   are the same in both engines and what either game writes is in the other's next start, so the
//!   name tags are on both. Dolphin plays online on that save too (only Other Games' whole-machine
//!   sessions run on a temporary NAND), and nothing online reads the save beyond what the session
//!   syncs (docs/game-code.md, "Online determinism"). Without a save P+ boots with there, the
//!   template's own copy plays, as before;
//! - Config.toml: the game (the extracted disc, or the disc image itself) and `widescreen = true`;
//!   the picture's shape (`aspect_mode`) is the player's, as chosen in F10 (the core boots the game
//!   at 16:9 whatever it is: Dolphin pins SYSCONF IPL.AR on; the game frames its camera, and screen
//!   KOs, by it);
//! - BRAWL_ONLINE_CORE: the netplay Dolphin's User folder (Config/Dolphin.ini with the [Online]
//!   settings, Online/ with the account and the room hand-off files, Logs/, the replays), which the
//!   recomp's in-process Brawl Online core reads as Dolphin does (docs/design/brawl-online-core.md
//!   §10). Without it the recomp plays no one online. Its Config/GCPadNew.ini is the recomp's
//!   controls too, and the launcher adds BRAWL_ONLINE_DOLPHIN (the netplay Dolphin's executable) for
//!   Dolphin's Controllers window over the game (the Dolphin manager).
//!
//! `codeFolders` (ppo-dolphin-mods' `plus_family::code_folders`) is taken as a parameter
//! ([`CodeFolders`]).
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Arc, OnceLock};

use ppo_brawl_assets::fat32::FatImage;
use ppo_common::js::{is_white_space, trim};
use ppo_common::node_error::NodeError;
use ppo_common::node_path;
use ppo_common::remove_tree::remove_tree_node as remove_tree;
use ppo_dolphin_install::brawl_save::{brawl_save_dir, is_usable_brawl_save, list_brawl_save_files};
use regex::Regex;

use crate::error::{EmissaryError, EmissaryResult};
use crate::fsx;

/// `codeFolders(folder)`: the folder and each folder above it, nearest first.
pub type CodeFolders = Arc<dyn Fn(&str) -> Vec<String> + Send + Sync>;

/// The card folder whose netplay codeset the recomp installs: P+'s, or a mod's own.
pub const PPLUS_FOLDER: &str = "Project+";
/// P+'s codeset the Netplay Launcher loads (Play, and a mod of P+ online), and the one its Offline Launcher loads.
pub const NETPLAY_CODESET: &str = "NETPLAY.GCT";
pub const OFFLINE_CODESET: &str = "RSBE01.GCT";

/// The codeset a boot file loads: `RSBE01.GCT` for P+'s Offline Launcher (a mod on its normal codes, `offlineBoot`),
/// else `NETPLAY.GCT`.
pub fn boot_codeset(boot_file: Option<&str>) -> &'static str {
    match boot_file {
        Some(boot) if node_path::basename(boot) == ppo_common::product::PPLUS_OFFLINE_LAUNCHER_DOL => OFFLINE_CODESET,
        _ => NETPLAY_CODESET,
    }
}

pub fn netplay_codeset(folder: &str, codeset: &str) -> String {
    format!("/{folder}/{codeset}")
}

pub fn netplay_gecko_config(folder: &str) -> String {
    format!("/{folder}/gc.txt")
}

/// The card-wide Gecko loader settings a loader reads when its folder has none (vBrawl's: `sd:/gameconfig.txt`).
pub const CARD_GAME_CONFIG: &str = "/gameconfig.txt";

/// A byte read as latin1 is one of JavaScript's `\s` (the latin1 part of it).
const LATIN1_SPACE: &str = r"[\t\n\x0B\x0C\r \xA0]";

/// The loader settings a boot file uses when the card has none: USB Loader GX's built-in
/// `gameconfig.txt` text in the file (`RSBE??:` or `RSB?01:`, then `codeliststart = ...`, the
/// hook type and the pokes). vBrawl V4's launchers have it (list at 0x80566528-0x80597800,
/// hooktype 7) and its card has no gc.txt; REX's and P+'s carry one too. None when there is none.
pub fn boot_file_game_config(boot: &[u8]) -> Option<Vec<u8>> {
    static RE: OnceLock<regex::bytes::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        regex::bytes::Regex::new(&format!(
            r"(?-u)RSB[A-Z?][0-9?]{{2}}:\r?\ncodeliststart{s}*={s}*[0-9A-Fa-f]{{8}}[\r\n\x20-\x7e]*",
            s = LATIN1_SPACE
        ))
        .unwrap()
    });
    let m = re.find(boot)?;
    let mut text = m.as_bytes().to_vec();
    // trimEnd(): the match ends in printable ASCII, "\r" or "\n".
    while text.last().is_some_and(|b| matches!(b, b'\t' | b'\n' | 0x0B | 0x0C | b'\r' | b' ')) {
        text.pop();
    }
    text.extend_from_slice(b"\r\n");
    Some(text)
}

/// The Gecko loader settings (gc.txt: where the code list goes, the hook, the pokes) for the
/// folder's codeset, as the game's own launcher finds them: the folder's `gc.txt` (P+, its mods,
/// REX), else the card's `/gameconfig.txt`, else the boot file's built-in text (vBrawl V4). The
/// recomp has no launcher to run: without these it would put the codes at its own default list
/// (0x800022A8, 3.4 KB) where a mod's do not fit, and start the game without them.
pub fn netplay_gecko_config_of(card: &mut FatImage, folder: &str, boot_file: Option<&str>, code_folders: &CodeFolders) -> EmissaryResult<Vec<u8>> {
    let mut files: Vec<String> = code_folders(folder).iter().map(|f| netplay_gecko_config(f)).collect();
    files.push(CARD_GAME_CONFIG.to_owned());
    for file in &files {
        if card.exists(file)? {
            return Ok(card.read_file(file)?);
        }
    }
    // (`bootFile ?` is false for an empty text.)
    let boot_file = boot_file.filter(|b| !b.is_empty());
    let boot = boot_file.and_then(|b| std::fs::read(b).ok());
    if let Some(built_in) = boot.as_deref().and_then(boot_file_game_config) {
        return Ok(built_in);
    }
    Err(EmissaryError::plain(format!(
        "{folder}'s codes can't be loaded in EmissaryRecomp: the card has no {} or {CARD_GAME_CONFIG}{}.",
        netplay_gecko_config(folder),
        boot_file.map_or(String::new(), |b| format!(", and {} names no code list", node_path::basename(b)))
    )))
}

/// The folder's codeset as the game's launcher loads it: from the first of `codeFolders(folder)`
/// that has it (Combo Mode's files are in `ComboMode+/rsbe`, its codesets one folder up). A mod with
/// no netplay codeset boots its one, `RSBE01.GCT`, online too (Brawl Minus).
pub fn read_netplay_codeset(card: &mut FatImage, folder: &str, codeset: &str, code_folders: &CodeFolders) -> EmissaryResult<Vec<u8>> {
    for name in [codeset, OFFLINE_CODESET] {
        for codes in code_folders(folder) {
            if card.exists(&netplay_codeset(&codes, name))? {
                return Ok(card.read_file(&netplay_codeset(&codes, name))?);
            }
        }
    }
    Ok(card.read_file(&netplay_codeset(folder, codeset))?)
}

#[derive(Clone)]
pub struct EmissaryLaunchInput {
    /// The recomp's UserData (`<emissary-recomp>/UserData`).
    pub user_data: String,
    /// The game: the extracted disc (`.../game/DATA`), or the disc image the program reads in place.
    pub game_folder: String,
    /// The online card the netplay Dolphin would boot (the game's one card, with our plugin).
    pub sd_card_image: String,
    /// The Brawl save template folder (`<netplay>/pplus/NetplaySave`), holding `title/...`.
    pub netplay_save: String,
    /// The netplay Dolphin's NAND root (`<User>/Wii`, or its NANDRootPath): its Brawl save is the recomp's.
    pub netplay_nand: String,
    /// The netplay Dolphin's User folder: the core's (BRAWL_ONLINE_CORE).
    pub online_user_folder: String,
    /// The game's folder on the card, whose netplay codeset the recomp installs (P+'s when absent).
    pub folder: Option<String>,
    /// The file the netplay Dolphin would boot for the game (BRAWL_ONLINE_BOOT_FILE), if known.
    pub boot_file: Option<String>,
    /// The codeset in `folder` that file loads, which the recomp installs. Absent: `boot_codeset`'s.
    pub codeset: Option<String>,
    /// The game writes to its card (Project Punch's own card, as Dolphin lets it); otherwise its writes stay in memory.
    pub card_writes: bool,
    /// Each picture shown at the game's XFB copy, not at Brawl's frame-end token (BRAWL_EARLY_PRESENT=0):
    /// for a game that draws after the token on a recomp without the overlay fallback (before v0.7.23).
    pub present_at_copy: bool,
    /// The release opens the card and the Brawl save where they are (EmissaryFeatures.card_in_place) when the
    /// drive has no links to them.
    pub card_in_place: bool,
}

/// The User folder's Config/ files of the `-C` systems the core reads (its config layer: Dolphin.ini, GFX.ini, Logger.ini).
fn config_file(system: &str) -> Option<&'static str> {
    match system {
        "Dolphin" => Some("Dolphin.ini"),
        "GFX" => Some("GFX.ini"),
        "Logger" => Some("Logger.ini"),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ConfigIniOverride {
    pub file: String,
    pub section: String,
    pub key: String,
    pub value: String,
}

/// The `-C <System>.<Section>.<Key>=<Value>` settings of a Dolphin command line, which the recomp's
/// core can't be given (it reads the User folder's Config/*.ini only): the launcher writes them into
/// those files before a recomp starts: the logging Dolphin gets on every Play (LOGGING_CONFIG_ARGS,
/// so the core writes Logs/dolphin.log), and in test mode the extra arguments (the staging servers,
/// PPO_DOLPHIN_EXTRA_ARGS). Other systems (SYSCONF.) are left out.
pub fn config_ini_overrides(args: &[String]) -> Vec<ConfigIniOverride> {
    static RE: OnceLock<Regex> = OnceLock::new();
    // /^([^.=]+)\.([^.=]+)\.([^=]+)=(.*)$/: JavaScript's `.` stops at any line terminator.
    let re = RE.get_or_init(|| Regex::new(r"^([^.=]+)\.([^.=]+)\.([^=]+)=([^\n\r  ]*)$").unwrap());
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < args.len() {
        if args[i] != "-C" && args[i] != "--config" {
            i += 1;
            continue;
        }
        if let Some(m) = re.captures(&args[i + 1]) {
            if let Some(file) = config_file(&m[1]) {
                out.push(ConfigIniOverride { file: file.into(), section: m[2].into(), key: m[3].into(), value: m[4].into() });
            }
        }
        i += 2;
    }
    out
}

/// `text.split(/\r?\n/)`.
fn split_lines(text: &str) -> Vec<String> {
    text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l).to_owned()).collect()
}

/// `^\s*<key>\s*=` (JavaScript's `\s`).
fn is_key_line(line: &str, key: &str) -> bool {
    line.trim_start_matches(is_white_space).strip_prefix(key).is_some_and(|rest| rest.trim_start_matches(is_white_space).starts_with('='))
}

/// Sets `key = value` in `[section]` of the Config.toml in `user_data` (made when there is none): the launcher's
/// settings the recomp reads at its start (Background Audio).
pub async fn set_config_value(user_data: &str, section: &str, key: &str, value: &str) -> EmissaryResult<()> {
    let config = node_path::join(&[user_data, "Config.toml"]);
    let existing = tokio::fs::read(&config).await.map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let text = set_toml_value(&existing, section, key, value);
    if text == existing {
        return Ok(());
    }
    tokio::fs::write(&config, &text).await.map_err(|e| EmissaryError::io(&e, "open", &config))
}

/// A Multiview cell's Config.toml (docs/design/multiview.md §2.5): its game opens as a window, at the cell's
/// rectangle when it is known (`<comm>.window.json`'s x, y, width, height), not in the display mode of the
/// player's Config.toml copied in (fullscreen by default), which showed the game over the whole screen until it
/// placed itself in the cell.
/// It renders at its window's size (`resolution_multiplier = 0`, which follows the window when its cell is
/// zoomed) and without frame interpolation, not at the player's own settings: four cells at 1080 lines with
/// 240 fps interpolation, each shown in about 640x360, loaded the PC heavily (board card, 2026-12-16; §2.7).
pub fn multiview_window_config(text: &str, rect: Option<(i64, i64, u64, u64)>) -> String {
    let mut text = set_toml_value(text, "video", "display_mode", &toml_string("windowed"));
    text = set_toml_value(&text, "video", "resolution_multiplier", "0");
    text = set_toml_value(&text, "video", "frame_interpolation_fps", "0");
    if let Some((x, y, width, height)) = rect.filter(|r| r.2 > 0 && r.3 > 0) {
        text = set_toml_value(&text, "video", "window_x", &x.to_string());
        text = set_toml_value(&text, "video", "window_y", &y.to_string());
        text = set_toml_value(&text, "video", "window_width", &width.to_string());
        text = set_toml_value(&text, "video", "window_height", &height.to_string());
    }
    text
}

/// Sets `key = value` in `[section]` of a TOML text (adding either), leaving every other line as it was.
pub fn set_toml_value(text: &str, section: &str, key: &str, value: &str) -> String {
    let mut lines = if text.is_empty() { Vec::new() } else { split_lines(text) };
    let header = format!("[{section}]");
    let start = lines.iter().position(|l| trim(l) == header);
    let entry = format!("{key} = {value}");
    let Some(start) = start else {
        while lines.last().is_some_and(|l| trim(l).is_empty()) {
            lines.pop();
        }
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.extend([header, entry, String::new()]);
        return lines.join("\n");
    };
    let end = (start + 1..lines.len()).find(|&i| lines[i].trim_start_matches(is_white_space).starts_with('[')).unwrap_or(lines.len());
    for line in lines.iter_mut().take(end).skip(start + 1) {
        if is_key_line(line, key) {
            *line = entry;
            return lines.join("\n");
        }
    }
    let mut at = end;
    while at > start + 1 && trim(&lines[at - 1]).is_empty() {
        at -= 1;
    }
    lines.insert(at, entry);
    lines.join("\n")
}

/// A TOML basic string (`JSON.stringify(s)`).
pub fn toml_string(s: &str) -> String {
    ppo_common::js::json_string(s)
}

fn is_line_terminator(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// `/^"((?:[^"\\]|\\.)*)"/` of `raw`: what is between the quotes.
fn quoted_prefix(raw: &str) -> Option<&str> {
    let rest = raw.strip_prefix('"')?;
    let mut chars = rest.char_indices();
    // A backslash is only ever an item with the character after it, so backtracking finds no other
    // end than the first quote no backslash takes; a backslash without a character after it fails.
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return Some(&rest[..i]),
            '\\' => match chars.next() {
                Some((_, n)) if !is_line_terminator(n) => {}
                _ => return None,
            },
            _ => {}
        }
    }
    None
}

/// The value of `key` in `[section]` of a TOML text, a basic string unquoted; None when it isn't there.
pub fn get_toml_value(text: &str, section: &str, key: &str) -> Option<String> {
    static KEY: OnceLock<Regex> = OnceLock::new();
    let key_re = KEY.get_or_init(|| Regex::new(r"^([A-Za-z0-9_-]+)").unwrap());
    let mut in_section = false;
    let header = format!("[{section}]");
    for line in split_lines(text) {
        let trimmed = trim(&line);
        if trimmed.starts_with('[') {
            in_section = trimmed == header;
            continue;
        }
        if !in_section {
            continue;
        }
        // /^([A-Za-z0-9_-]+)\s*=\s*(.*)$/
        let Some(m) = key_re.find(trimmed) else { continue };
        let after = trimmed[m.end()..].trim_start_matches(is_white_space);
        let Some(raw) = after.strip_prefix('=') else { continue };
        let raw = raw.trim_start_matches(is_white_space);
        if raw.chars().any(is_line_terminator) || m.as_str() != key {
            continue;
        }
        if let Some(quoted) = quoted_prefix(raw) {
            return Some(serde_json::from_str::<String>(&format!("\"{quoted}\"")).unwrap_or_else(|_| quoted.to_owned()));
        }
        // raw.replace(/\s*#.*$/, "").trim()
        let cut = raw.find('#').map_or(raw, |at| &raw[..at]);
        return Some(trim(cut).to_owned());
    }
    None
}

/// The recomp's Config.toml makes its frames above 60 FPS by interpolating (`[video] frame_interpolation_fps` above 0
/// and `frame_interpolation_mode = "interpolate"`; left out, the mode is Predict): each frame is shown a frame late,
/// which Match Offline's input delay makes up for (common/input_delay.ts `matchOfflineFrames`).
pub fn config_interpolates(config_toml: &str) -> bool {
    let fps = ppo_common::js::string_to_number(&get_toml_value(config_toml, "video", "frame_interpolation_fps").unwrap_or_else(|| "0".into()));
    fps.is_finite() && fps > 0.0 && get_toml_value(config_toml, "video", "frame_interpolation_mode").as_deref() == Some("interpolate")
}

/// The Config.toml the recomp starts with: the player's own, with what online play needs set.
pub fn emissary_config(existing: &str, game_folder: &str) -> String {
    // NUL bytes are never TOML. A write cut short (the PC went off mid-save) can leave hundreds at the top, and the
    // recomp then read none of the file: every start lost the player's settings and asked for the game again, and
    // so did each hidden snapshot maker seeded from it (bug report #592). Left out, the settings after them count.
    let without_nul = existing.replace('\0', "");
    let mut text = without_nul.trim_start_matches(is_white_space).to_owned();
    text = set_toml_value(&text, "paths", "dvd_root", &toml_string(&game_folder.replace('\\', "/")));
    text = set_toml_value(&text, "video", "widescreen", "true");
    // `aspect_mode` is the player's own (F10), 4:3 (0) included: the recomp's core boots the game widescreen
    // whatever it says (EmissaryRecomp v0.7.0+, DisplaySettings::Initialize), so 4:3 is only the box the picture
    // is drawn for, as Dolphin's Graphics > Aspect Ratio. Until bug report #896 a 0 was rewritten to 1 at every
    // start, from before the core drew any screen shape, and a player's 4:3 never lasted past one run.
    if text.ends_with('\n') {
        text
    } else {
        text + "\n"
    }
}

/// Makes `link` a hard link to `target`; `Some` of the drive's answer when it makes none (exFAT has no links).
async fn link_or_replace(target: &str, link: &str) -> EmissaryResult<Option<NodeError>> {
    // Held by a program that lets nobody delete it: the game itself, started outside the launcher (from its own
    // file or a taskbar pin), which the launcher can't see running (bug report #979).
    if let Err(err) = ppo_common::node_fs::unlink_path(link).await {
        if err.code == "EBUSY" {
            return Err(EmissaryError::plain("Emissary is already open. Close it first."));
        }
    }
    Ok(tokio::fs::hard_link(target, link).await.err().map(|err| NodeError::from_io_dest(&err, "link", target, link)))
}

fn card_not_linked(err: &NodeError) -> EmissaryError {
    // Windows' "Incorrect function" (Node's EISDIR) is exFAT's answer to a link.
    let why = match err.code.as_str() {
        "EXDEV" => " It must be on the same drive as the game files.",
        "EISDIR" | "ENOTSUP" => " The game files must be on an NTFS drive, not exFAT.",
        _ => "",
    };
    EmissaryError::plain(format!("Could not link the SD card into EmissaryRecomp's folder ({}).{why}", err.message))
}

/// Takes away the link `link_brawl_save` made in `nand` (never the folder it points to). Node's
/// recursive rm doesn't follow a link either; this keeps the player's save out of every delete of
/// the recomp's folder whatever does it.
pub async fn unlink_brawl_save(nand: &str) -> EmissaryResult<()> {
    let link = brawl_save_dir(nand);
    if fsx::is_symlink(&link).await {
        fsx::unlink(&link).await?;
    }
    Ok(())
}

/// The Brawl save folder in `netplay_nand` when it holds a save P+ boots with (the launcher seeds it before Play).
async fn usable_brawl_save(netplay_nand: &str) -> Option<String> {
    let own = node_path::resolve(&[&brawl_save_dir(netplay_nand)]);
    let files = list_brawl_save_files(&own).await?;
    is_usable_brawl_save(&files).then_some(own)
}

/// Makes `nand`'s Brawl save folder a link to the one in `netplay_nand` when that one is a save P+
/// boots with; returns whether it did. Otherwise `nand` keeps what it has (the template's copy).
pub async fn link_brawl_save(nand: &str, netplay_nand: &str) -> EmissaryResult<bool> {
    let Some(own) = usable_brawl_save(netplay_nand).await else { return Ok(false) };
    unlink_brawl_save(nand).await?;
    let link = brawl_save_dir(nand);
    remove_tree(&link).await?;
    let parent = node_path::dirname(&link);
    ppo_common::fs_stat::create_dir_all_async(&parent).await.map_err(|e| EmissaryError::io(&e, "mkdir", &parent))?;
    fsx::symlink_junction(&own, &link).await?;
    Ok(true)
}

/// What the playback program's UserData links to in Play's (seed_playback_user_data): HD texture packs.
const SHARED_FOLDERS: [&str; 1] = ["texture_replacements"];

/// Takes away seed_playback_user_data's links in `user_data` (never what they point to).
pub async fn unlink_shared(user_data: &str) -> EmissaryResult<()> {
    for name in SHARED_FOLDERS {
        let link = node_path::join(&[user_data, name]);
        if fsx::is_symlink(&link).await {
            fsx::unlink(&link).await?;
        }
    }
    Ok(())
}

/// Play's Config.toml as the playback program last took it, beside its own (keep_replay_sound).
const PLAY_SETTINGS_TAKEN_FILE: &str = "Config.play.toml";
/// What the recomp notes of its volume in Windows' mixer, in Play's UserData, and Play's as the playback program is told it.
const MIXER_VOLUME_FILE: &str = "mixer-volume.txt";
const PLAY_MIXER_VOLUME_FILE: &str = "mixer-volume-play.txt";

/// Play's settings for the next replay, with the volume and mute set in a replay's window (`own`, the playback
/// program's Config.toml) unless Play's were changed since it took them (`taken`): the last change counts. Before,
/// a replay turned down was back at Play's volume at the next one (board card).
fn keep_replay_sound(play: &str, own: &str, taken: &str) -> String {
    let mut text = play.to_owned();
    for key in ["volume", "muted"] {
        let of = |toml: &str| get_toml_value(toml, "audio", key);
        if let Some(value) = of(own).filter(|_| of(play) == of(taken)) {
            if of(play).as_ref() != Some(&value) {
                text = set_toml_value(&text, "audio", key, &value);
            }
        }
    }
    text
}

/// The playback program's UserData (EmissaryRecomp.prepare_for_playback) before a start, from Play's:
/// the player's settings (Config.toml, copied each time: a change made in a replay's window is not
/// kept, but for its sound: keep_replay_sound), the volume Play has in Windows' mixer
/// (PLAY_MIXER_VOLUME_FILE), the shader caches when Play's are newer (no pipelines compiled again), and
/// Play's HD texture packs (a link). prepare_emissary_launch then does the rest, as for Play.
pub async fn seed_playback_user_data(play_user_data: &str, user_data: &str) -> EmissaryResult<()> {
    ppo_common::fs_stat::create_dir_all_async(user_data).await.map_err(|e| EmissaryError::io(&e, "mkdir", user_data))?;
    if let Ok(config) = tokio::fs::read(node_path::join(&[play_user_data, "Config.toml"])).await {
        // (Read as UTF-8 text and written back: an invalid byte becomes U+FFFD.)
        let play = String::from_utf8_lossy(&config).into_owned();
        let to = node_path::join(&[user_data, "Config.toml"]);
        let taken = node_path::join(&[user_data, PLAY_SETTINGS_TAKEN_FILE]);
        let before = match (tokio::fs::read(&to).await, tokio::fs::read(&taken).await) {
            (Ok(own), Ok(taken)) => Some((String::from_utf8_lossy(&own).into_owned(), String::from_utf8_lossy(&taken).into_owned())),
            _ => None,
        };
        let text = match &before {
            Some((own, taken)) => keep_replay_sound(&play, own, taken),
            None => play.clone(),
        };
        tokio::fs::write(&to, &text).await.map_err(|e| EmissaryError::io(&e, "open", &to))?;
        // Without it the next start takes Play's volume, as the first one does.
        let _ = tokio::fs::write(&taken, &play).await;
    }
    // Windows keeps a mixer volume for each program file, so the playback program has its own, 100% until it is moved.
    // The recomp sets it from Play's (the recomp's mixer_volume.h); a release before that leaves both files alone.
    let mixer = node_path::join(&[user_data, PLAY_MIXER_VOLUME_FILE]);
    match tokio::fs::read(node_path::join(&[play_user_data, MIXER_VOLUME_FILE])).await {
        Ok(volume) => {
            let _ = tokio::fs::write(&mixer, volume).await;
        }
        Err(_) => {
            let _ = tokio::fs::remove_file(&mixer).await;
        }
    }
    let cache = node_path::join(&[play_user_data, "Cache"]);
    let mut names = Vec::new();
    if let Ok(mut dir) = tokio::fs::read_dir(&cache).await {
        while let Ok(Some(e)) = dir.next_entry().await {
            names.push(e.file_name().to_string_lossy().into_owned());
        }
    }
    ppo_common::node_fs::sort_as_readdir(&mut names, |n| n);
    for name in names {
        let from = node_path::join(&[&cache, &name]);
        let to = node_path::join(&[user_data, "Cache", &name]);
        let a = ppo_common::fs_stat::metadata_async(&from).await.ok();
        let b = ppo_common::fs_stat::metadata_async(&to).await.ok();
        if let Some(a) = a.filter(|a| a.is_file()) {
            if b.as_ref().is_none_or(|b| fsx::mtime_ms(&a) > fsx::mtime_ms(b)) {
                let parent = node_path::dirname(&to);
                ppo_common::fs_stat::create_dir_all_async(&parent).await.map_err(|e| EmissaryError::io(&e, "mkdir", &parent))?;
                let _ = ppo_common::node_fs::copy_file(&from, &to, 0).await;
            }
        }
    }
    for name in SHARED_FOLDERS {
        let target = node_path::resolve(&[play_user_data, name]);
        let link = node_path::join(&[user_data, name]);
        if ppo_common::fs_stat::symlink_metadata_async(&link).await.is_err() && ppo_common::fs_stat::metadata_async(&target).await.is_ok() {
            // A drive without links (exFAT, bug report #1208): it plays without the texture packs.
            let _ = fsx::symlink_junction(&target, &link).await;
        }
    }
    Ok(())
}

/// Prepares `input.user_data` for a start; returns the environment the program needs (in the
/// order the page has always been given its keys in).
pub async fn prepare_emissary_launch(
    input: &EmissaryLaunchInput,
    code_folders: &CodeFolders,
    log: Option<&(dyn Fn(&str) + Send + Sync)>,
) -> EmissaryResult<Vec<(String, String)>> {
    let user_data = input.user_data.as_str();
    let codes = node_path::join(&[user_data, "Codes"]);
    ppo_common::fs_stat::create_dir_all_async(&codes).await.map_err(|e| EmissaryError::io(&e, "mkdir", &codes))?;

    let config = node_path::join(&[user_data, "Config.toml"]);
    let existing = tokio::fs::read(&config).await.map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    // Through a temporary file: a write cut short leaves the old file or the new one, never NUL bytes (#592).
    let text = emissary_config(&existing, &input.game_folder);
    let tmp = format!("{config}.tmp");
    let written = match tokio::fs::write(&tmp, &text).await {
        Ok(()) => ppo_common::node_fs::rename(&tmp, &config).await.is_ok(),
        Err(_) => false,
    };
    if !written {
        let _ = ppo_common::node_fs::unlink_path(&tmp).await;
        tokio::fs::write(&config, &text).await.map_err(|e| EmissaryError::io(&e, "open", &config))?;
    }

    let unlinked = link_or_replace(&input.sd_card_image, &node_path::join(&[user_data, "sd.raw"])).await?;
    if let Some(err) = unlinked.as_ref().filter(|_| !input.card_in_place) {
        return Err(card_not_linked(err));
    }

    let (image, folder) = (input.sd_card_image.clone(), input.folder.clone().unwrap_or_else(|| PPLUS_FOLDER.into()));
    let (codeset, boot) = (input.codeset.clone().unwrap_or_else(|| boot_codeset(input.boot_file.as_deref()).into()), input.boot_file.clone());
    let folders = code_folders.clone();
    // The codeset is written before gc.txt is looked for (a card without gc.txt
    // still leaves RSBE01.gct); the card is closed whatever happens.
    let card = tokio::task::spawn_blocking(move || FatImage::open(&image)).await.expect("the card's thread")?;
    let card = Arc::new(std::sync::Mutex::new(card));
    let read_codes = {
        let (card, folders) = (card.clone(), folders.clone());
        let (folder, codeset) = (folder.clone(), codeset.clone());
        tokio::task::spawn_blocking(move || read_netplay_codeset(&mut card.lock().unwrap(), &folder, &codeset, &folders)).await.expect("the card's thread")
    };
    let written: EmissaryResult<()> = async {
        let gct_file = node_path::join(&[&codes, "RSBE01.gct"]);
        tokio::fs::write(&gct_file, read_codes?).await.map_err(|e| EmissaryError::io(&e, "open", &gct_file))?;
        let gc = {
            let card = card.clone();
            tokio::task::spawn_blocking(move || netplay_gecko_config_of(&mut card.lock().unwrap(), &folder, boot.as_deref(), &folders)).await.expect("the card's thread")?
        };
        let gc_file = node_path::join(&[&codes, "gc.txt"]);
        tokio::fs::write(&gc_file, gc).await.map_err(|e| EmissaryError::io(&e, "open", &gc_file))?;
        Ok(())
    }
    .await;
    let closed = card.lock().unwrap().close();
    written?;
    closed?;

    let nand = node_path::join(&[user_data, "NAND"]);
    unlink_brawl_save(&nand).await?;
    remove_tree(&nand).await?;
    ppo_common::node_fs::cp_recursive(&input.netplay_save, &nand).await?;
    // Without a link the recomp opens the netplay Dolphin's save folder itself (BRAWL_SAVE_DIR).
    let mut save_dir = None;
    let shared = match link_brawl_save(&nand, &input.netplay_nand).await {
        Ok(shared) => shared,
        Err(_) if input.card_in_place => {
            save_dir = usable_brawl_save(&input.netplay_nand).await;
            save_dir.is_some()
        }
        Err(err) => return Err(err),
    };
    if let Some(log) = log {
        if let Some(err) = &unlinked {
            log(&format!("EmissaryRecomp opens the card where it is: {}", err.message));
        }
        log(&if shared {
            format!("EmissaryRecomp plays with the netplay Dolphin's Brawl save ({})", brawl_save_dir(&input.netplay_nand))
        } else {
            format!("EmissaryRecomp: no Brawl save in {}; it plays with P+'s template", brawl_save_dir(&input.netplay_nand))
        });
    }

    let mut env = vec![("BRAWL_ONLINE_CORE".to_owned(), node_path::resolve(&[&input.online_user_folder]))];
    if unlinked.is_some() {
        env.push(("BRAWL_SD_IMAGE".into(), node_path::resolve(&[&input.sd_card_image])));
    }
    if let Some(dir) = save_dir {
        env.push(("BRAWL_SAVE_DIR".into(), dir));
    }
    if !input.card_writes {
        env.push(("BRAWL_SD_VOLATILE_WRITES".into(), "1".into()));
    }
    if input.present_at_copy {
        env.push(("BRAWL_EARLY_PRESENT".into(), "0".into()));
    }
    if let Some(boot) = input.boot_file.as_deref().filter(|b| !b.is_empty()) {
        env.push(("BRAWL_ONLINE_BOOT_FILE".into(), node_path::resolve(&[boot])));
    }
    Ok(env)
}
